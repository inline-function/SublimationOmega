//! File-level parse cache, project signatures and analysis instrumentation.
//!
//! The compiler frontend exposes lowering for a whole *project*, so the LSP
//! cannot re-lower a single file in isolation.  It can however avoid re-lexing
//! and re-parsing files whose contents did not change.  This module stores the
//! lexer/parser product keyed by `(file id, content hash)` and deep-clones the
//! (non-`Clone`) frontend AST when a cached entry is reused.  Lowering still
//! runs over the whole unit, but only when the unit's content signature (all
//! file hashes plus `.settings`/mount metadata) actually changed.

use std::collections::HashMap;
use std::time::Instant;

use subl_frontend::{lexer, parser};
use subl_ir::{CstNode, Diagnostic, FileId, NodeId, Span, Token};

/// Instrumentation counters for the analysis pipeline.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnalysisStats {
    /// Files lexed+parsed (cache misses).
    pub parses: u64,
    /// Files served from the parse cache.
    pub parse_hits: u64,
    /// Whole-unit lowering invocations.
    pub lowerings: u64,
    /// Units whose content signature matched the previous compile.
    pub signature_reuses: u64,
    /// Units that actually ran the compile pipeline.
    pub units_compiled: u64,
    /// Time of the last parse batch, in microseconds.
    pub last_parse_micros: u128,
    /// Time of the last lowering, in microseconds.
    pub last_lower_micros: u128,
    /// Total time of the last ensure/compile call, in microseconds.
    pub last_compile_micros: u128,
    /// Cumulative time spent lowering, in microseconds.
    pub total_lower_micros: u128,
    /// Diagnostic batches computed from scratch.
    pub diagnostic_computes: u64,
    /// Diagnostic batches served from the per-file cache.
    pub diagnostic_hits: u64,
}

impl AnalysisStats {
    pub fn report(&self) -> String {
        format!(
            "parses={} parse_hits={} lowerings={} signature_reuses={} units_compiled={} last_parse={}us last_lower={}us last_compile={}us total_lower={}ms diag_computes={} diag_hits={}",
            self.parses,
            self.parse_hits,
            self.lowerings,
            self.signature_reuses,
            self.units_compiled,
            self.last_parse_micros,
            self.last_lower_micros,
            self.last_compile_micros,
            self.total_lower_micros / 1000,
            self.diagnostic_computes,
            self.diagnostic_hits,
        )
    }

    pub fn parse_reuse_ratio(&self) -> f64 {
        let total = self.parses + self.parse_hits;
        if total == 0 {
            0.0
        } else {
            self.parse_hits as f64 / total as f64
        }
    }
}

/// Result of lexing+parsing one file.
pub struct ParsedFile {
    pub tokens: Vec<Token>,
    pub nodes: Vec<CstNode>,
    pub root: NodeId,
    pub ast: parser::Ast,
    pub diags: Vec<Diagnostic>,
}

struct CachedParse {
    tokens: Vec<Token>,
    nodes: Vec<CstNode>,
    root: NodeId,
    ast: parser::Ast,
    diags: Vec<Diagnostic>,
    last_used: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ParseKey {
    file: u32,
    hash: [u8; 32],
    script: bool,
}

/// Bounded LRU-ish cache of per-file parse products.
pub struct ParseCache {
    entries: HashMap<ParseKey, CachedParse>,
    clock: u64,
    capacity: usize,
    pub stats: AnalysisStats,
    pub timing: bool,
}

impl Default for ParseCache {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            clock: 0,
            capacity: 256,
            stats: AnalysisStats::default(),
            timing: std::env::var_os("SUBL_TIMING").is_some(),
        }
    }
}

impl ParseCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            capacity,
            ..Self::default()
        }
    }

    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Lex and parse `text`, reusing a cached product when the content hash and
    /// file id match.
    pub fn parse_file(&mut self, file: FileId, text: &str, script: bool) -> ParsedFile {
        let hash = *blake3::hash(text.as_bytes()).as_bytes();
        let key = ParseKey {
            file: file.0,
            hash,
            script,
        };
        let now = self.tick();

        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used = now;
            self.stats.parse_hits += 1;
            return ParsedFile {
                tokens: entry.tokens.clone(),
                nodes: entry.nodes.clone(),
                root: entry.root,
                ast: clone_ast(&entry.ast),
                diags: entry.diags.clone(),
            };
        }

        let start = Instant::now();
        let lexed = lexer::lex(file, text);
        let parsed = if script {
            parser::parse_script(file, lexed.tokens, lexed.diags)
        } else {
            parser::parse(file, lexed.tokens, lexed.diags)
        };
        self.stats.parses += 1;
        self.stats.last_parse_micros = start.elapsed().as_micros();

        let result = ParsedFile {
            tokens: parsed.tokens,
            nodes: parsed.nodes,
            root: parsed.root,
            ast: parsed.ast,
            diags: parsed.diags,
        };
        self.insert(key, &result, now);
        ParsedFile {
            tokens: result.tokens.clone(),
            nodes: result.nodes.clone(),
            root: result.root,
            ast: clone_ast(&result.ast),
            diags: result.diags.clone(),
        }
    }

    fn insert(&mut self, key: ParseKey, parsed: &ParsedFile, now: u64) {
        if self.entries.len() >= self.capacity {
            self.evict();
        }
        self.entries.insert(
            key,
            CachedParse {
                tokens: parsed.tokens.clone(),
                nodes: parsed.nodes.clone(),
                root: parsed.root,
                ast: clone_ast(&parsed.ast),
                diags: parsed.diags.clone(),
                last_used: now,
            },
        );
    }

    fn evict(&mut self) {
        let target = self.capacity.saturating_mul(3) / 4;
        while self.entries.len() > target {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| *key)
            else {
                break;
            };
            self.entries.remove(&oldest);
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

// ---------------------------------------------------------------------------
// Deep clone of the frontend AST
// ---------------------------------------------------------------------------
//
// The frontend AST intentionally does not derive `Clone` (it is owned by the
// lowering pass).  The LSP caches parse products and needs an independent AST
// for every lowering, so these helpers mirror the public AST shape exactly.

pub fn clone_ast(ast: &parser::Ast) -> parser::Ast {
    parser::Ast {
        funs: ast.funs.iter().map(clone_fun).collect(),
        structs: ast.structs.iter().map(clone_struct).collect(),
        unions: ast.unions.iter().map(clone_union).collect(),
        aliases: ast.aliases.iter().map(clone_alias).collect(),
        traits: ast.traits.iter().map(clone_trait).collect(),
        axioms: ast.axioms.iter().map(clone_axiom).collect(),
        defs: ast.defs.iter().map(clone_def).collect(),
        set_defs: ast.set_defs.iter().map(clone_set_def).collect(),
    }
}

fn clone_def(ast: &parser::DefAst) -> parser::DefAst {
    parser::DefAst {
        module: ast.module.clone(),
        name: ast.name.clone(),
        params: ast.params.iter().map(clone_param).collect(),
        body: ast.body.as_ref().map(clone_prop),
        span: ast.span,
    }
}

fn clone_set_def(ast: &parser::SetDefAst) -> parser::SetDefAst {
    parser::SetDefAst {
        module: ast.module.clone(),
        name: ast.name.clone(),
        params: ast.params.iter().map(clone_param).collect(),
        elem: ast.elem.clone(),
        set: clone_expr(&ast.set),
        body: clone_prop(&ast.body),
        span: ast.span,
    }
}

fn clone_axiom(ast: &parser::AxiomAst) -> parser::AxiomAst {
    parser::AxiomAst {
        module: ast.module.clone(),
        prop: clone_prop(&ast.prop),
        span: ast.span,
    }
}

fn clone_struct(ast: &parser::StructAst) -> parser::StructAst {
    parser::StructAst {
        module: ast.module.clone(),
        name: ast.name.clone(),
        type_params: ast.type_params.iter().map(clone_type_param).collect(),
        fields: ast
            .fields
            .iter()
            .map(|field| parser::FieldAst {
                name: field.name.clone(),
                ty: clone_type(&field.ty),
            })
            .collect(),
        pre: ast.pre.as_ref().map(clone_prop),
        opaque: ast.opaque,
        span: ast.span,
    }
}

fn clone_union(ast: &parser::UnionAst) -> parser::UnionAst {
    parser::UnionAst {
        module: ast.module.clone(),
        name: ast.name.clone(),
        type_params: ast.type_params.iter().map(clone_type_param).collect(),
        members: ast.members.iter().map(clone_type).collect(),
        span: ast.span,
    }
}

fn clone_alias(ast: &parser::AliasAst) -> parser::AliasAst {
    parser::AliasAst {
        module: ast.module.clone(),
        name: ast.name.clone(),
        type_params: ast.type_params.iter().map(clone_type_param).collect(),
        target: clone_type(&ast.target),
        span: ast.span,
    }
}

fn clone_trait(ast: &parser::TraitAst) -> parser::TraitAst {
    parser::TraitAst {
        module: ast.module.clone(),
        name: ast.name.clone(),
        type_params: ast.type_params.iter().map(clone_type_param).collect(),
        parents: ast.parents.iter().map(clone_type).collect(),
        members: ast.members.iter().map(clone_fun_sig).collect(),
        span: ast.span,
    }
}

fn clone_fun_sig(ast: &parser::FunSigAst) -> parser::FunSigAst {
    parser::FunSigAst {
        name: ast.name.clone(),
        type_params: ast.type_params.iter().map(clone_type_param).collect(),
        params: ast.params.iter().map(clone_param).collect(),
        ret: clone_type(&ast.ret),
        pre: ast.pre.as_ref().map(clone_prop),
        post: ast.post.as_ref().map(clone_prop),
        span: ast.span,
    }
}

fn clone_fun(ast: &parser::FunAst) -> parser::FunAst {
    parser::FunAst {
        module: ast.module.clone(),
        is_root: ast.is_root,
        is_theorem: ast.is_theorem,
        is_opaque: ast.is_opaque,
        is_diverges: ast.is_diverges,
        has_errors: ast.has_errors,
        type_params: ast.type_params.iter().map(clone_type_param).collect(),
        receiver: ast.receiver.iter().map(clone_type).collect(),
        name: ast.name.clone(),
        params: ast.params.iter().map(clone_param).collect(),
        ret: clone_type(&ast.ret),
        pre: ast.pre.as_ref().map(clone_prop),
        post: ast.post.as_ref().map(clone_prop),
        body: clone_expr(&ast.body),
        span: ast.span,
    }
}

fn clone_type_param(ast: &parser::TypeParamAst) -> parser::TypeParamAst {
    parser::TypeParamAst {
        name: ast.name.clone(),
        kind: ast.kind,
        constraint: ast
            .constraint
            .as_ref()
            .map(|constraint| parser::ConstraintAst {
                name: constraint.name.clone(),
                args: constraint.args.iter().map(clone_type).collect(),
            }),
    }
}

fn clone_param(ast: &parser::ParamAst) -> parser::ParamAst {
    parser::ParamAst {
        name: ast.name.clone(),
        ty: clone_type(&ast.ty),
        inferred: ast.inferred,
    }
}

fn clone_bind(ast: &parser::BindPatternAst) -> parser::BindPatternAst {
    match ast {
        parser::BindPatternAst::Name { name, ty } => parser::BindPatternAst::Name {
            name: name.clone(),
            ty: ty.as_ref().map(clone_type),
        },
        parser::BindPatternAst::Tuple { parts, ty } => parser::BindPatternAst::Tuple {
            parts: parts.iter().map(clone_bind).collect(),
            ty: ty.as_ref().map(clone_type),
        },
    }
}

fn clone_is_target(ast: &parser::IsTargetAst) -> parser::IsTargetAst {
    match ast {
        parser::IsTargetAst::Named { name, parts } => parser::IsTargetAst::Named {
            name: name.clone(),
            parts: parts.iter().map(clone_bind).collect(),
        },
        parser::IsTargetAst::Tuple(parts) => {
            parser::IsTargetAst::Tuple(parts.iter().map(clone_bind).collect())
        }
        parser::IsTargetAst::Bool(value) => parser::IsTargetAst::Bool(*value),
    }
}

fn clone_type(ast: &parser::TypeAst) -> parser::TypeAst {
    parser::TypeAst {
        kind: match &ast.kind {
            parser::TypeKindAst::Prim(prim) => parser::TypeKindAst::Prim(*prim),
            parser::TypeKindAst::Io(inner) => parser::TypeKindAst::Io(Box::new(clone_type(inner))),
            parser::TypeKindAst::Named(name, args) => {
                parser::TypeKindAst::Named(name.clone(), args.iter().map(clone_type).collect())
            }
            parser::TypeKindAst::Tuple(items) => {
                parser::TypeKindAst::Tuple(items.iter().map(clone_type).collect())
            }
            parser::TypeKindAst::Fun {
                params,
                ret,
                pre,
                post,
            } => parser::TypeKindAst::Fun {
                params: params.iter().map(clone_type).collect(),
                ret: Box::new(clone_type(ret)),
                pre: pre.as_ref().map(|prop| Box::new(clone_prop(prop))),
                post: post.as_ref().map(|prop| Box::new(clone_prop(prop))),
            },
            parser::TypeKindAst::Union(members) => {
                parser::TypeKindAst::Union(members.iter().map(clone_type).collect())
            }
            parser::TypeKindAst::Forall { params, body } => parser::TypeKindAst::Forall {
                params: params.iter().map(clone_type_param).collect(),
                body: Box::new(clone_type(body)),
            },
        },
        span: ast.span,
    }
}

fn clone_prop(ast: &parser::PropAst) -> parser::PropAst {
    match ast {
        parser::PropAst::Atom(name) => parser::PropAst::Atom(name.clone()),
        parser::PropAst::True => parser::PropAst::True,
        parser::PropAst::False => parser::PropAst::False,
        parser::PropAst::Rel { op, lhs, rhs } => parser::PropAst::Rel {
            op: *op,
            lhs: clone_expr(lhs),
            rhs: clone_expr(rhs),
        },
        parser::PropAst::In { elem, set } => parser::PropAst::In {
            elem: clone_expr(elem),
            set: clone_expr(set),
        },
        parser::PropAst::TypeOf { expr, ty } => parser::PropAst::TypeOf {
            expr: clone_expr(expr),
            ty: clone_type(ty),
        },
        parser::PropAst::HasCode { expr, ty } => parser::PropAst::HasCode {
            expr: clone_expr(expr),
            ty: clone_type(ty),
        },
        parser::PropAst::Custom { name, args } => parser::PropAst::Custom {
            name: name.clone(),
            args: args.iter().map(clone_expr).collect(),
        },
        parser::PropAst::And(left, right) => {
            parser::PropAst::And(Box::new(clone_prop(left)), Box::new(clone_prop(right)))
        }
        parser::PropAst::Or(left, right) => {
            parser::PropAst::Or(Box::new(clone_prop(left)), Box::new(clone_prop(right)))
        }
        parser::PropAst::Implies(left, right) => {
            parser::PropAst::Implies(Box::new(clone_prop(left)), Box::new(clone_prop(right)))
        }
        parser::PropAst::Iff(left, right) => {
            parser::PropAst::Iff(Box::new(clone_prop(left)), Box::new(clone_prop(right)))
        }
        parser::PropAst::Not(inner) => parser::PropAst::Not(Box::new(clone_prop(inner))),
        parser::PropAst::Forall { name, body } => parser::PropAst::Forall {
            name: name.clone(),
            body: Box::new(clone_prop(body)),
        },
        parser::PropAst::Exists { name, body } => parser::PropAst::Exists {
            name: name.clone(),
            body: Box::new(clone_prop(body)),
        },
        parser::PropAst::ExistsUnique { name, body } => parser::PropAst::ExistsUnique {
            name: name.clone(),
            body: Box::new(clone_prop(body)),
        },
        parser::PropAst::ForallProp { name, body } => parser::PropAst::ForallProp {
            name: name.clone(),
            body: Box::new(clone_prop(body)),
        },
        parser::PropAst::ExistsProp { name, body } => parser::PropAst::ExistsProp {
            name: name.clone(),
            body: Box::new(clone_prop(body)),
        },
    }
}

fn clone_expr(ast: &parser::ExprAst) -> parser::ExprAst {
    parser::ExprAst {
        kind: match &ast.kind {
            parser::ExprKindAst::Str(text) => parser::ExprKindAst::Str(text.clone()),
            parser::ExprKindAst::Nat(value) => parser::ExprKindAst::Nat(*value),
            parser::ExprKindAst::Rat(text) => parser::ExprKindAst::Rat(text.clone()),
            parser::ExprKindAst::Bool(value) => parser::ExprKindAst::Bool(*value),
            parser::ExprKindAst::Wildcard => parser::ExprKindAst::Wildcard,
            parser::ExprKindAst::Null => parser::ExprKindAst::Null,
            parser::ExprKindAst::Dollar => parser::ExprKindAst::Dollar,
            parser::ExprKindAst::ParamRef(index) => parser::ExprKindAst::ParamRef(*index),
            parser::ExprKindAst::Var(name) => parser::ExprKindAst::Var(name.clone()),
            parser::ExprKindAst::Tuple(items) => {
                parser::ExprKindAst::Tuple(items.iter().map(clone_expr).collect())
            }
            parser::ExprKindAst::Range { start, end } => parser::ExprKindAst::Range {
                start: Box::new(clone_expr(start)),
                end: Box::new(clone_expr(end)),
            },
            parser::ExprKindAst::Is { value, target } => parser::ExprKindAst::Is {
                value: Box::new(clone_expr(value)),
                target: clone_is_target(target),
            },
            parser::ExprKindAst::Call {
                callee,
                type_args,
                args,
            } => parser::ExprKindAst::Call {
                callee: callee.clone(),
                type_args: type_args.iter().map(clone_type).collect(),
                args: args.iter().map(clone_expr).collect(),
            },
            parser::ExprKindAst::FunRef { callee, type_args } => parser::ExprKindAst::FunRef {
                callee: callee.clone(),
                type_args: type_args.iter().map(clone_type).collect(),
            },
            parser::ExprKindAst::If {
                cond,
                then_branch,
                else_branch,
            } => parser::ExprKindAst::If {
                cond: Box::new(clone_expr(cond)),
                then_branch: Box::new(clone_expr(then_branch)),
                else_branch: else_branch
                    .as_ref()
                    .map(|branch| Box::new(clone_expr(branch))),
            },
            parser::ExprKindAst::BinOp { op, lhs, rhs } => parser::ExprKindAst::BinOp {
                op: *op,
                lhs: Box::new(clone_expr(lhs)),
                rhs: Box::new(clone_expr(rhs)),
            },
            parser::ExprKindAst::Unary { op, value } => parser::ExprKindAst::Unary {
                op: *op,
                value: Box::new(clone_expr(value)),
            },
            parser::ExprKindAst::Index { receiver, index } => parser::ExprKindAst::Index {
                receiver: Box::new(clone_expr(receiver)),
                index: Box::new(clone_expr(index)),
            },
            parser::ExprKindAst::Block(stmts) => {
                parser::ExprKindAst::Block(stmts.iter().map(clone_stmt).collect())
            }
            parser::ExprKindAst::When { scrutinee, arms } => parser::ExprKindAst::When {
                scrutinee: Box::new(clone_expr(scrutinee)),
                arms: arms.iter().map(clone_arm).collect(),
            },
            parser::ExprKindAst::Field { receiver, name } => parser::ExprKindAst::Field {
                receiver: Box::new(clone_expr(receiver)),
                name: name.clone(),
            },
            parser::ExprKindAst::MethodCall {
                receiver,
                method,
                args,
            } => parser::ExprKindAst::MethodCall {
                receiver: Box::new(clone_expr(receiver)),
                method: method.clone(),
                args: args.iter().map(clone_expr).collect(),
            },
            parser::ExprKindAst::Lambda {
                type_params,
                params,
                body,
            } => parser::ExprKindAst::Lambda {
                type_params: type_params.iter().map(clone_type_param).collect(),
                params: params
                    .as_ref()
                    .map(|params| params.iter().map(clone_bind).collect()),
                body: Box::new(clone_expr(body)),
            },
            parser::ExprKindAst::With {
                receiver,
                body,
                returns_receiver,
            } => parser::ExprKindAst::With {
                receiver: Box::new(clone_expr(receiver)),
                body: Box::new(clone_expr(body)),
                returns_receiver: *returns_receiver,
            },
            parser::ExprKindAst::Do(inner) => parser::ExprKindAst::Do(Box::new(clone_expr(inner))),
            parser::ExprKindAst::BindBlock { bindings, body } => parser::ExprKindAst::BindBlock {
                bindings: bindings.iter().map(clone_var_decl).collect(),
                body: Box::new(clone_expr(body)),
            },
            parser::ExprKindAst::ByBlock { prop, proof, body } => parser::ExprKindAst::ByBlock {
                prop: Box::new(clone_prop(prop)),
                proof: Box::new(clone_expr(proof)),
                body: Box::new(clone_expr(body)),
            },
            parser::ExprKindAst::ExistsElim {
                names,
                source,
                target,
            } => parser::ExprKindAst::ExistsElim {
                names: names.clone(),
                source: Box::new(clone_prop(source)),
                target: Box::new(clone_prop(target)),
            },
        },
        span: ast.span,
    }
}

fn clone_var_decl(decl: &parser::VarDeclAst) -> parser::VarDeclAst {
    parser::VarDeclAst {
        name: decl.name.clone(),
        pattern: decl.pattern.as_ref().map(clone_bind),
        ty: decl.ty.as_ref().map(clone_type),
        bind: decl.bind,
        value: clone_expr(&decl.value),
        span: decl.span,
    }
}

fn clone_stmt(ast: &parser::StmtAst) -> parser::StmtAst {
    match ast {
        parser::StmtAst::Var(decl) => parser::StmtAst::Var(parser::VarDeclAst {
            name: decl.name.clone(),
            pattern: decl.pattern.as_ref().map(clone_bind),
            ty: decl.ty.as_ref().map(clone_type),
            bind: decl.bind,
            value: clone_expr(&decl.value),
            span: decl.span,
        }),
        parser::StmtAst::Expr(expr) => parser::StmtAst::Expr(clone_expr(expr)),
        parser::StmtAst::Fun(fun) => parser::StmtAst::Fun(clone_fun(fun)),
        parser::StmtAst::Axiom { prop, span } => parser::StmtAst::Axiom {
            prop: clone_prop(prop),
            span: *span,
        },
        parser::StmtAst::Prove {
            form,
            premises,
            conclusion,
            span,
        } => parser::StmtAst::Prove {
            form: form.as_ref().map(clone_prop),
            premises: premises.iter().map(clone_prop).collect(),
            conclusion: clone_prop(conclusion),
            span: *span,
        },
        parser::StmtAst::Assert { conclusion, span } => parser::StmtAst::Assert {
            conclusion: clone_prop(conclusion),
            span: *span,
        },
        parser::StmtAst::IfProof {
            cond,
            then_block,
            else_block,
            span,
        } => parser::StmtAst::IfProof {
            cond: clone_prop(cond),
            then_block: then_block.iter().map(clone_stmt).collect(),
            else_block: else_block
                .as_ref()
                .map(|block| block.iter().map(clone_stmt).collect()),
            span: *span,
        },
        parser::StmtAst::WhenProof {
            scrutinee,
            arms,
            span,
        } => parser::StmtAst::WhenProof {
            scrutinee: clone_prop(scrutinee),
            arms: arms.iter().map(clone_proof_arm).collect(),
            span: *span,
        },
        parser::StmtAst::Strategy {
            name,
            prop,
            occurrence,
            span,
        } => parser::StmtAst::Strategy {
            name: name.clone(),
            prop: clone_prop(prop),
            occurrence: *occurrence,
            span: *span,
        },
        parser::StmtAst::Witness {
            bindings,
            body,
            span,
        } => parser::StmtAst::Witness {
            bindings: bindings
                .iter()
                .map(|(name, expr)| (name.clone(), clone_expr(expr)))
                .collect(),
            body: clone_prop(body),
            span: *span,
        },
        parser::StmtAst::Obtain {
            name,
            from,
            target,
            body,
            span,
        } => parser::StmtAst::Obtain {
            name: name.clone(),
            from: clone_prop(from),
            target: clone_prop(target),
            body: body.iter().map(clone_stmt).collect(),
            span: *span,
        },
    }
}

fn clone_proof_arm(ast: &parser::ProofArmAst) -> parser::ProofArmAst {
    parser::ProofArmAst {
        condition: clone_prop(&ast.condition),
        body: ast.body.iter().map(clone_stmt).collect(),
        span: ast.span,
    }
}

fn clone_arm(ast: &parser::ArmAst) -> parser::ArmAst {
    parser::ArmAst {
        pattern: clone_pattern(&ast.pattern),
        guard: ast.guard.as_ref().map(clone_expr),
        body: clone_expr(&ast.body),
        span: ast.span,
    }
}

fn clone_pattern(ast: &parser::PatternAst) -> parser::PatternAst {
    match ast {
        parser::PatternAst::Wild => parser::PatternAst::Wild,
        parser::PatternAst::Name(name) => parser::PatternAst::Name(name.clone()),
        parser::PatternAst::Is { name, bindings } => parser::PatternAst::Is {
            name: name.clone(),
            bindings: bindings.iter().map(clone_bind).collect(),
        },
        parser::PatternAst::IsTuple { parts } => parser::PatternAst::IsTuple {
            parts: parts.iter().map(clone_bind).collect(),
        },
        parser::PatternAst::Nat(value) => parser::PatternAst::Nat(*value),
        parser::PatternAst::Str(text) => parser::PatternAst::Str(text.clone()),
        parser::PatternAst::Bool(value) => parser::PatternAst::Bool(*value),
    }
}

// ---------------------------------------------------------------------------
// Token helpers shared by the incremental feature handlers.
// ---------------------------------------------------------------------------

/// Byte range of the first identifier token named `name` within `span`.
pub fn find_ident_in(tokens: &[Token], span: Span, name: &str) -> Option<Span> {
    tokens
        .iter()
        .filter(|token| {
            token.span.file == span.file
                && token.span.start >= span.start
                && token.span.end <= span.end
        })
        .find(|token| matches!(&token.kind, subl_ir::TokenKind::Ident(text) if text == name))
        .map(|token| token.span)
}

/// Byte range of the last identifier token named `name` within `span`.
pub fn rfind_ident_in(tokens: &[Token], span: Span, name: &str) -> Option<Span> {
    tokens
        .iter()
        .rev()
        .filter(|token| {
            token.span.file == span.file
                && token.span.start >= span.start
                && token.span.end <= span.end
        })
        .find(|token| matches!(&token.kind, subl_ir::TokenKind::Ident(text) if text == name))
        .map(|token| token.span)
}

/// Locate the token at a byte offset.
pub fn token_at(tokens: &[Token], file: FileId, offset: u32) -> Option<&Token> {
    tokens.iter().find(|token| {
        token.span.file == file && token.span.start <= offset && offset <= token.span.end
    })
}

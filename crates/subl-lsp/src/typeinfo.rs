//! Best-effort type information for completion, signature help and hints.
//!
//! All data comes from the public IR (`TypeTable`, `Hir`, symbol table).  Where
//! the compiler does not record an expected type the LSP derives one from the
//! AST context and resolves it against the same public tables.

use std::path::Path;

use subl_frontend::parser;
use subl_ir::{FileId, IrFile, Prim, SymbolKind, Type, TypeId};

use crate::analysis::{format_fun_signature, format_type, fun_def, parse_text};

#[derive(Clone, Debug)]
pub struct FieldInfo {
    pub name: String,
    pub detail: String,
    pub ty: TypeId,
}

#[derive(Clone, Debug)]
pub struct MethodInfo {
    pub name: String,
    pub detail: String,
    pub ty: TypeId,
    pub trait_member: bool,
}

#[derive(Clone, Debug)]
pub struct ConstructorInfo {
    pub name: String,
    pub detail: String,
    pub fields: Vec<FieldInfo>,
}

/// Display label of a type head, used to match extension methods.
pub fn type_head_label(ir: &IrFile, ty: TypeId) -> Option<String> {
    match ir.types.get(ty) {
        Type::Prim(prim) => Some(prim.name().to_string()),
        Type::Named { def, .. } => ir
            .symbols
            .defs
            .get(def.index())
            .map(|info| info.name.clone()),
        Type::Io(inner) => type_head_label(ir, *inner),
        _ => None,
    }
}

pub fn fields_of(ir: &IrFile, ty: TypeId) -> Vec<FieldInfo> {
    let Type::Named { def, args } = ir.types.get(ty) else {
        return Vec::new();
    };
    let def = *def;
    let Some(decl) = ir.types.struct_def(def) else {
        return Vec::new();
    };
    let params = decl.type_params.clone();
    decl.fields
        .iter()
        .map(|field| {
            let display = substitute_type_args(ir, field.ty, &params, args);
            FieldInfo {
                name: field.name.clone(),
                detail: format!("{}: {}", field.name, display),
                ty: field.ty,
            }
        })
        .collect()
}

fn substitute_type_args(ir: &IrFile, ty: TypeId, params: &[String], args: &[TypeId]) -> String {
    // A lightweight substitution: render parameter names as their arguments.
    let display = format_type(ir, ty, params);
    let mut result = display;
    for (index, param) in params.iter().enumerate() {
        if let Some(arg) = args.get(index) {
            let rendered = format_type(ir, *arg, &[]);
            result = replace_word(&result, param, &rendered);
        }
    }
    result
}

fn replace_word(text: &str, word: &str, replacement: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(position) = rest.find(word) {
        let before = &rest[..position];
        let after = &rest[position + word.len()..];
        let boundary_before = before
            .chars()
            .last()
            .map(|ch| !(ch.is_alphanumeric() || ch == '_'))
            .unwrap_or(true);
        let boundary_after = after
            .chars()
            .next()
            .map(|ch| !(ch.is_alphanumeric() || ch == '_'))
            .unwrap_or(true);
        out.push_str(before);
        if boundary_before && boundary_after {
            out.push_str(replacement);
        } else {
            out.push_str(word);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Extension methods and trait members available on a value of `ty`.
pub fn methods_of(ir: &IrFile, ty: TypeId) -> Vec<MethodInfo> {
    let labels = label_candidates(ir, ty);
    let mut methods = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for def in &ir.hir.defs {
        let subl_ir::Def::Fun(fun) = def;
        let Some(info) = ir.symbols.defs.get(fun.id.index()) else {
            continue;
        };
        if fun.params.first().map(|param| param.name.as_str()) != Some("self") {
            continue;
        }
        let Some((head, method)) = info.name.rsplit_once('.') else {
            continue;
        };
        if !labels.iter().any(|label| label == head) {
            continue;
        }
        let name = method.to_string();
        if !seen.insert(name.clone()) {
            continue;
        }
        methods.push(MethodInfo {
            detail: format_fun_signature(ir, fun),
            name,
            ty: fun.ret,
            trait_member: false,
        });
    }

    if let Some(trait_def) = ir.types.trait_of_type(ty) {
        for member in &trait_def.members {
            if !seen.insert(member.name.clone()) {
                continue;
            }
            let params = member
                .param_names
                .iter()
                .skip(1)
                .zip(member.params.iter())
                .map(|(name, ty)| format!("{name}: {}", format_type(ir, *ty, &[])))
                .collect::<Vec<_>>()
                .join(", ");
            methods.push(MethodInfo {
                name: member.name.clone(),
                detail: format!(
                    "fun {}({}): {}",
                    member.name,
                    params,
                    format_type(ir, member.ret, &[])
                ),
                ty: member.ret,
                trait_member: true,
            });
        }
    }

    methods.sort_by(|left, right| left.name.cmp(&right.name));
    methods
}

fn label_candidates(ir: &IrFile, ty: TypeId) -> Vec<String> {
    let mut labels = Vec::new();
    if let Some(label) = type_head_label(ir, ty) {
        labels.push(label.clone());
        if let Some((_, simple)) = label.rsplit_once('.') {
            labels.push(simple.to_string());
        }
    }
    labels
}

/// Resolve a source-level type name against the IR symbol/type tables.
pub fn resolve_type_name(ir: &IrFile, name: &str) -> Option<TypeId> {
    let name = name.trim();
    if let Some(prim) = prim_from_name(name) {
        return ir.types.prim_id(prim);
    }
    let simple = name.rsplit("::").next().unwrap_or(name);
    let simple = simple.rsplit('.').next().unwrap_or(simple);
    let mut candidates: Vec<&subl_ir::DefInfo> = ir
        .symbols
        .defs
        .iter()
        .filter(|info| {
            matches!(
                info.kind,
                SymbolKind::Struct | SymbolKind::Union | SymbolKind::Alias | SymbolKind::Trait
            ) && (info.name == name
                || info.name.rsplit('.').next() == Some(simple)
                || info.name.rsplit("::").next() == Some(simple))
        })
        .collect();
    candidates.sort_by_key(|info| {
        (
            if info.name == name {
                0
            } else if info.name.ends_with(&format!(".{simple}")) {
                1
            } else {
                2
            },
            info.name.clone(),
        )
    });
    candidates
        .first()
        .and_then(|info| ir.types.type_of_def(info.id))
}

pub fn prim_from_name(name: &str) -> Option<Prim> {
    Some(match name {
        "Nat" => Prim::Nat,
        "Int" => Prim::Int,
        "Rat" => Prim::Rat,
        "Str" => Prim::Str,
        "Bool" => Prim::Bool,
        "Null" => Prim::Null,
        "Any" => Prim::Any,
        "Nothing" => Prim::Nothing,
        _ => return None,
    })
}

/// Constructors (struct definitions) that inhabit `ty`.
pub fn constructors_of(ir: &IrFile, ty: TypeId) -> Vec<ConstructorInfo> {
    let mut constructors = Vec::new();
    match ir.types.get(ty) {
        Type::Named { def, args } => {
            let def = *def;
            if let Some(decl) = ir.types.struct_def(def) {
                constructors.push(constructor_info(ir, decl, args));
            } else if let Some(decl) = ir.types.union_def(def) {
                for member in &decl.members {
                    if let Type::Named { def, .. } = ir.types.get(*member) {
                        if let Some(struct_def) = ir.types.struct_def(*def) {
                            constructors.push(constructor_info(ir, struct_def, args));
                        }
                    }
                }
            }
        }
        Type::Union(members) => {
            for member in members {
                constructors.extend(constructors_of(ir, *member));
            }
        }
        Type::Io(inner) => constructors.extend(constructors_of(ir, *inner)),
        _ => {}
    }
    constructors.sort_by(|left, right| left.name.cmp(&right.name));
    constructors.dedup_by(|left, right| left.name == right.name);
    constructors
}

fn constructor_info(ir: &IrFile, decl: &subl_ir::StructDef, args: &[TypeId]) -> ConstructorInfo {
    let params = decl.type_params.clone();
    let fields = decl
        .fields
        .iter()
        .map(|field| FieldInfo {
            name: field.name.clone(),
            detail: format!(
                "{}: {}",
                field.name,
                substitute_type_args(ir, field.ty, &params, args)
            ),
            ty: field.ty,
        })
        .collect::<Vec<_>>();
    let signature = fields
        .iter()
        .map(|field| field.detail.clone())
        .collect::<Vec<_>>()
        .join(", ");
    ConstructorInfo {
        name: decl.name.clone(),
        detail: format!("struct {}({signature})", decl.name),
        fields,
    }
}

/// The type of the expression ending at `offset` (inclusive search at -1).
pub fn type_of_expression_at(ir: &IrFile, file: FileId, offset: usize) -> Option<TypeId> {
    if offset == 0 {
        return None;
    }
    crate::analysis::expr_type_at(ir, file, offset.saturating_sub(1)).map(|(ty, _)| ty)
}

/// A conservative expected-type computation from the AST around `offset`.
pub fn expected_type(ir: &IrFile, path: &Path, text: &str, offset: usize) -> Option<TypeId> {
    let parsed = parse_text(path, text);
    let ast = parsed.ast;
    let mut best: Option<(u32, TypeId)> = None;
    for fun in &ast.funs {
        visit_expr(ir, &fun.body, offset as u32, &mut best);
    }
    for axiom in &ast.axioms {
        visit_prop(ir, &axiom.prop, offset as u32, &mut best);
    }
    best.map(|(_, ty)| ty)
}

fn consider(
    ir: &IrFile,
    ty: &parser::TypeAst,
    span: subl_ir::Span,
    offset: u32,
    best: &mut Option<(u32, TypeId)>,
) {
    if span.start <= offset && offset <= span.end {
        if let Some(ty) = type_from_ast(ir, ty) {
            let width = span.end - span.start;
            if best
                .map(|(best_width, _)| width < best_width)
                .unwrap_or(true)
            {
                *best = Some((width, ty));
            }
        }
    }
}

fn visit_expr(ir: &IrFile, expr: &parser::ExprAst, offset: u32, best: &mut Option<(u32, TypeId)>) {
    match &expr.kind {
        parser::ExprKindAst::Block(stmts) => {
            for stmt in stmts {
                visit_stmt(ir, stmt, offset, best);
            }
        }
        parser::ExprKindAst::Var(_) => {}
        parser::ExprKindAst::If {
            cond,
            then_branch,
            else_branch,
        } => {
            visit_expr(ir, cond, offset, best);
            visit_expr(ir, then_branch, offset, best);
            if let Some(branch) = else_branch {
                visit_expr(ir, branch, offset, best);
            }
        }
        parser::ExprKindAst::When { scrutinee, arms } => {
            visit_expr(ir, scrutinee, offset, best);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    visit_expr(ir, guard, offset, best);
                }
                visit_expr(ir, &arm.body, offset, best);
            }
        }
        parser::ExprKindAst::Lambda { body, .. } => visit_expr(ir, body, offset, best),
        parser::ExprKindAst::Do(inner) => visit_expr(ir, inner, offset, best),
        parser::ExprKindAst::With { receiver, body, .. } => {
            visit_expr(ir, receiver, offset, best);
            visit_expr(ir, body, offset, best);
        }
        parser::ExprKindAst::Call { callee, args, .. } => {
            if let Some(symbol) = ir
                .symbols
                .defs
                .iter()
                .find(|info| info.name == *callee || info.name.ends_with(&format!(".{callee}")))
            {
                if let Some(fun) = fun_def(ir, symbol.id) {
                    for (index, arg) in args.iter().enumerate() {
                        if arg.span.start <= offset && offset <= arg.span.end {
                            let param_index =
                                if fun.params.first().map(|p| p.name.as_str()) == Some("self") {
                                    index + 1
                                } else {
                                    index
                                };
                            if let Some(param) = fun.params.get(param_index) {
                                consider_param(ir, param.ty, arg.span, offset, best);
                            }
                        }
                    }
                }
            }
            for arg in args {
                visit_expr(ir, arg, offset, best);
            }
        }
        parser::ExprKindAst::Tuple(items) => {
            for item in items {
                visit_expr(ir, item, offset, best);
            }
        }
        parser::ExprKindAst::BinOp { lhs, rhs, .. } => {
            visit_expr(ir, lhs, offset, best);
            visit_expr(ir, rhs, offset, best);
        }
        parser::ExprKindAst::Field { receiver, .. } => visit_expr(ir, receiver, offset, best),
        parser::ExprKindAst::MethodCall { receiver, args, .. } => {
            visit_expr(ir, receiver, offset, best);
            for arg in args {
                visit_expr(ir, arg, offset, best);
            }
        }
        parser::ExprKindAst::Is { value, .. } => visit_expr(ir, value, offset, best),
        _ => {}
    }
}

fn consider_param(
    ir: &IrFile,
    ty: TypeId,
    span: subl_ir::Span,
    offset: u32,
    best: &mut Option<(u32, TypeId)>,
) {
    if span.start <= offset && offset <= span.end {
        let width = span.end - span.start;
        if best
            .map(|(best_width, _)| width < best_width)
            .unwrap_or(true)
        {
            let _ = ir;
            *best = Some((width, ty));
        }
    }
}

fn visit_stmt(ir: &IrFile, stmt: &parser::StmtAst, offset: u32, best: &mut Option<(u32, TypeId)>) {
    match stmt {
        parser::StmtAst::Var(decl) => {
            if let Some(ty) = &decl.ty {
                consider(ir, ty, decl.value.span, offset, best);
            }
            visit_expr(ir, &decl.value, offset, best);
        }
        parser::StmtAst::Expr(expr) => visit_expr(ir, expr, offset, best),
        parser::StmtAst::Fun(fun) => {
            if let Some(ty) = type_from_ast(ir, &fun.ret) {
                let span = fun.body.span;
                if span.start <= offset && offset <= span.end {
                    let width = span.end - span.start;
                    if best
                        .map(|(best_width, _)| width < best_width)
                        .unwrap_or(true)
                    {
                        *best = Some((width, ty));
                    }
                }
            }
            visit_expr(ir, &fun.body, offset, best);
        }
        parser::StmtAst::IfProof {
            then_block,
            else_block,
            ..
        } => {
            for stmt in then_block {
                visit_stmt(ir, stmt, offset, best);
            }
            if let Some(block) = else_block {
                for stmt in block {
                    visit_stmt(ir, stmt, offset, best);
                }
            }
        }
        parser::StmtAst::WhenProof { arms, .. } => {
            for arm in arms {
                for stmt in &arm.body {
                    visit_stmt(ir, stmt, offset, best);
                }
            }
        }
        parser::StmtAst::Obtain { body, .. } => {
            for stmt in body {
                visit_stmt(ir, stmt, offset, best);
            }
        }
        parser::StmtAst::Witness { bindings, .. } => {
            for (_, expr) in bindings {
                visit_expr(ir, expr, offset, best);
            }
        }
        parser::StmtAst::Axiom { .. }
        | parser::StmtAst::Prove { .. }
        | parser::StmtAst::Assert { .. }
        | parser::StmtAst::Strategy { .. } => {}
    }
}

fn visit_prop(
    _ir: &IrFile,
    _prop: &parser::PropAst,
    _offset: u32,
    _best: &mut Option<(u32, TypeId)>,
) {
}

/// Convert a syntactic type into an IR type when possible.
pub fn type_from_ast(ir: &IrFile, ty: &parser::TypeAst) -> Option<TypeId> {
    match &ty.kind {
        parser::TypeKindAst::Prim(prim) => ir.types.prim_id(*prim),
        parser::TypeKindAst::Io(inner) => {
            let inner = type_from_ast(ir, inner)?;
            ir.types
                .types
                .iter()
                .position(|candidate| matches!(candidate, Type::Io(existing) if *existing == inner))
                .map(|index| TypeId(index as u32))
        }
        parser::TypeKindAst::Named(name, args) => {
            let base = resolve_type_name(ir, name)?;
            if args.is_empty() {
                return Some(base);
            }
            let resolved_args: Option<Vec<TypeId>> =
                args.iter().map(|arg| type_from_ast(ir, arg)).collect();
            let resolved_args = resolved_args?;
            let def = match ir.types.get(base) {
                Type::Named { def, .. } => *def,
                _ => return Some(base),
            };
            ir.types
                .types
                .iter()
                .position(|candidate| {
                    matches!(candidate, Type::Named { def: candidate_def, args: existing }
                        if *candidate_def == def && *existing == resolved_args)
                })
                .map(|index| TypeId(index as u32))
                .or(Some(base))
        }
        parser::TypeKindAst::Tuple(items) => {
            let resolved: Option<Vec<TypeId>> =
                items.iter().map(|item| type_from_ast(ir, item)).collect();
            let resolved = resolved?;
            ir.types
                .types
                .iter()
                .position(
                    |candidate| matches!(candidate, Type::Tuple(existing) if *existing == resolved),
                )
                .map(|index| TypeId(index as u32))
        }
        parser::TypeKindAst::Fun { params, ret, .. } => {
            let params: Option<Vec<TypeId>> = params
                .iter()
                .map(|param| type_from_ast(ir, param))
                .collect();
            let ret = type_from_ast(ir, ret)?;
            let params = params?;
            ir.types
                .types
                .iter()
                .position(|candidate| {
                    matches!(candidate, Type::Fun { params: existing, ret: existing_ret }
                        if *existing == params && *existing_ret == ret)
                })
                .map(|index| TypeId(index as u32))
        }
        parser::TypeKindAst::Union(members) => {
            let resolved: Option<Vec<TypeId>> =
                members.iter().map(|m| type_from_ast(ir, m)).collect();
            let resolved = resolved?;
            match resolved.as_slice() {
                [] => ir.types.prim_id(subl_ir::Prim::Nothing),
                [single] => Some(*single),
                _ => ir
                    .types
                    .types
                    .iter()
                    .position(|c| matches!(c, Type::Union(existing) if *existing == resolved))
                    .map(|index| TypeId(index as u32)),
            }
        }
        parser::TypeKindAst::Forall { body, .. } => type_from_ast(ir, body),
    }
}

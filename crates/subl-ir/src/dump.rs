use std::fmt::Write as _;

use crate::{
    Callee, Def, ExprId, ExprKind, FarkasSource, IrFile, Kind, MethodResolution, Pattern, PropId,
    PropKind, RelOp, Span, SymbolTable, Term, TermPattern, Type, TypeId, TypeTable,
};

/// Deterministic, human-readable rendering of an IR file. This is the surface
/// used by golden tests; byte-level determinism is checked separately.
pub fn dump(ir: &IrFile) -> String {
    let mut out = String::new();

    writeln!(out, "Sublimation Omega IR").unwrap();
    writeln!(out, "format: {}", ir.header.format).unwrap();
    writeln!(out, "schema: 0x{:016x}", ir.header.schema).unwrap();
    writeln!(out, "compiler: {}", ir.header.compiler).unwrap();
    writeln!(out, "source_hash: {}", hex(&ir.header.source_hash)).unwrap();
    writeln!(out, "stdlib_trusted: {}", ir.header.stdlib_trusted).unwrap();

    match ir.header.entry {
        Some(id) => writeln!(out, "entry: {}", ir.symbols.get(id).name).unwrap(),
        None => writeln!(out, "entry: <none>").unwrap(),
    }

    writeln!(out).unwrap();
    writeln!(out, "sources:").unwrap();
    for (index, file) in ir.sources.files.iter().enumerate() {
        writeln!(out, "  [{index}] {} ({} bytes)", file.path, file.text.len()).unwrap();
    }

    writeln!(out).unwrap();
    writeln!(
        out,
        "syntax: {} nodes, {} tokens, root {:?}",
        ir.syntax.nodes.len(),
        ir.syntax.tokens.len(),
        ir.syntax.root
    )
    .unwrap();

    writeln!(out).unwrap();
    writeln!(out, "types:").unwrap();
    for index in 0..ir.types.types.len() {
        let mut rendered = String::new();
        write_type(&ir.types, &ir.symbols, TypeId(index as u32), &mut rendered);
        writeln!(out, "  [{index}] {rendered}").unwrap();
    }

    writeln!(out).unwrap();
    writeln!(out, "structs:").unwrap();
    for def in &ir.types.structs {
        let fields = def
            .fields
            .iter()
            .map(|field| {
                format!(
                    "{}: {}",
                    field.name,
                    type_name(&ir.types, &ir.symbols, field.ty)
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(out, "  [{}] {}({fields})", def.id.0, def.name).unwrap();
    }

    writeln!(out).unwrap();
    writeln!(out, "unions:").unwrap();
    for def in &ir.types.unions {
        let members = def
            .members
            .iter()
            .map(|member| {
                let mut text = String::new();
                write_type(&ir.types, &ir.symbols, *member, &mut text);
                text
            })
            .collect::<Vec<_>>()
            .join(" | ");
        let params = format_type_params(&def.type_params);
        writeln!(out, "  [{}] {}{} = {members}", def.id.0, def.name, params).unwrap();
    }

    writeln!(out).unwrap();
    writeln!(out, "aliases:").unwrap();
    for def in &ir.types.aliases {
        let mut target = String::new();
        write_type(&ir.types, &ir.symbols, def.target, &mut target);
        let params = format_type_params(&def.type_params);
        writeln!(out, "  [{}] {}{} = {target}", def.id.0, def.name, params).unwrap();
    }

    writeln!(out).unwrap();
    writeln!(out, "traits:").unwrap();
    for def in &ir.types.traits {
        let members = def
            .members
            .iter()
            .map(|member| {
                let mut text = if member.type_params.is_empty() {
                    member.name.clone()
                } else {
                    let params = member
                        .type_params
                        .iter()
                        .map(|(index, kind)| {
                            if *kind == Kind::Constructor {
                                format!("T{index}[_]")
                            } else {
                                format!("T{index}")
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("{}[{params}]", member.name)
                };
                if !member.pre.is_empty() {
                    let pre = member
                        .pre
                        .iter()
                        .map(|prop| prop_kind_text(ir, prop))
                        .collect::<Vec<_>>()
                        .join(" ∧ ");
                    text.push_str(&format!("<{pre}>"));
                }
                if !member.post.is_empty() {
                    let post = member
                        .post
                        .iter()
                        .map(|prop| prop_kind_text(ir, prop))
                        .collect::<Vec<_>>()
                        .join(" ∧ ");
                    text.push_str(&format!("<{post}>"));
                }
                text
            })
            .collect::<Vec<_>>()
            .join(", ");
        let params = def
            .type_params
            .iter()
            .map(|param| {
                if param.kind == Kind::Constructor {
                    format!("{}[_]", param.name)
                } else {
                    param.name.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        let params = if params.is_empty() {
            String::new()
        } else {
            format!("[{params}]")
        };
        writeln!(
            out,
            "  [{}] {}{} {{ {members} }}",
            def.id.0, def.name, params
        )
        .unwrap();
    }

    writeln!(out).unwrap();
    writeln!(out, "props:").unwrap();
    for (index, prop) in ir.proofs.props.iter().enumerate() {
        writeln!(
            out,
            "  [{index}] {} @ {}",
            prop_text(ir, PropId(index as u32)),
            fmt_span(prop.span)
        )
        .unwrap();
    }

    writeln!(out).unwrap();
    writeln!(out, "certificates:").unwrap();
    for (index, certificate) in ir.proofs.certificates.iter().enumerate() {
        let terms = if certificate.terms.is_empty() {
            "integer".to_string()
        } else {
            certificate
                .terms
                .iter()
                .map(|term| {
                    let source = match term.source {
                        FarkasSource::Fact(fact) => format!("fact{fact}"),
                        FarkasSource::GoalNegation => "goal".to_string(),
                    };
                    format!("{}{}", term.coefficient, source)
                })
                .collect::<Vec<_>>()
                .join(" + ")
        };
        let case = certificate
            .case
            .as_ref()
            .map(|case| format!(" case={case}"))
            .unwrap_or_default();
        writeln!(
            out,
            "  [{index}] {terms} => {} > 0{case} @ {}",
            certificate.contradiction,
            fmt_span(certificate.span)
        )
        .unwrap();
    }

    writeln!(out).unwrap();
    writeln!(out, "symbols:").unwrap();
    for def in &ir.symbols.defs {
        writeln!(
            out,
            "  [{}] {} ({:?}) -> {} @ {}",
            def.id.0,
            def.name,
            def.kind,
            def.mangled,
            fmt_span(def.span)
        )
        .unwrap();
    }

    writeln!(out).unwrap();
    writeln!(out, "defs:").unwrap();
    for (index, def) in ir.hir.defs.iter().enumerate() {
        match def {
            Def::Fun(fun) => {
                let ret = type_name(&ir.types, &ir.symbols, fun.ret);
                let params = fun
                    .params
                    .iter()
                    .map(|param| {
                        format!(
                            "{}: {}",
                            param.name,
                            type_name(&ir.types, &ir.symbols, param.ty)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let type_params = if fun.type_params.is_empty() {
                    String::new()
                } else {
                    let names = fun
                        .type_params
                        .iter()
                        .map(|param| match param.constraint {
                            Some(def) => {
                                format!("{}: {}", param.name, ir.symbols.get(def).name)
                            }
                            None => param.name.clone(),
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("[{names}]")
                };
                let pre = fun
                    .pre
                    .iter()
                    .map(|id| prop_text(ir, *id))
                    .collect::<Vec<_>>()
                    .join(", ");
                let post = fun
                    .post
                    .iter()
                    .map(|id| prop_text(ir, *id))
                    .collect::<Vec<_>>()
                    .join(", ");
                writeln!(
                    out,
                    "  [{index}] fun {}{type_params}({params}) ({:?}) : {ret} pre=[{pre}] post=[{post}] @ {}",
                    fun.name,
                    fun.kind,
                    fmt_span(fun.span)
                )
                .unwrap();
                dump_expr(ir, fun.body, 6, &mut out);
            }
        }
    }

    writeln!(out).unwrap();
    writeln!(out, "modules:").unwrap();
    for module in &ir.modules.modules {
        writeln!(
            out,
            "  [{}] {} files={:?}",
            module.id.0, module.name, module.files
        )
        .unwrap();
    }

    if !ir.diags.is_empty() {
        writeln!(out).unwrap();
        writeln!(out, "diagnostics:").unwrap();
        for diag in &ir.diags {
            writeln!(out, "  {:?} {}: {}", diag.severity, diag.code, diag.message).unwrap();
        }
    }

    out
}

fn dump_expr(ir: &IrFile, id: ExprId, indent: usize, out: &mut String) {
    let expr = ir.hir.expr(id);
    let pad = " ".repeat(indent);
    let ty = type_name(&ir.types, &ir.symbols, expr.ty);

    match &expr.kind {
        ExprKind::Str(value) => {
            writeln!(out, "{pad}str {value:?} : {ty}").unwrap();
        }
        ExprKind::Nat(value) => {
            writeln!(out, "{pad}nat {value} : {ty}").unwrap();
        }
        ExprKind::Rat(value) => {
            writeln!(out, "{pad}rat {value} : {ty}").unwrap();
        }
        ExprKind::Bool(value) => {
            writeln!(out, "{pad}bool {value} : {ty}").unwrap();
        }
        ExprKind::Null => {
            writeln!(out, "{pad}null : {ty}").unwrap();
        }
        ExprKind::Lambda { params, body } => {
            let params = params
                .iter()
                .map(|param| {
                    format!(
                        "{}: {}",
                        param.name,
                        type_name(&ir.types, &ir.symbols, param.ty)
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            writeln!(out, "{pad}lambda ({params}) : {ty}").unwrap();
            dump_expr(ir, *body, indent + 2, out);
        }
        ExprKind::Apply { func, args } => {
            writeln!(out, "{pad}apply : {ty}").unwrap();
            dump_expr(ir, *func, indent + 2, out);
            for arg in args {
                dump_expr(ir, *arg, indent + 2, out);
            }
        }
        ExprKind::Then { first, rest } => {
            writeln!(out, "{pad}then : {ty}").unwrap();
            dump_expr(ir, *first, indent + 2, out);
            dump_expr(ir, *rest, indent + 2, out);
        }
        ExprKind::Pure { value } => {
            writeln!(out, "{pad}pure : {ty}").unwrap();
            dump_expr(ir, *value, indent + 2, out);
        }
        ExprKind::Bind {
            action,
            param,
            rest,
        } => {
            writeln!(out, "{pad}bind {param} : {ty}").unwrap();
            dump_expr(ir, *action, indent + 2, out);
            writeln!(out, "{pad}  rest:").unwrap();
            dump_expr(ir, *rest, indent + 2, out);
        }
        ExprKind::Inst { value } => {
            writeln!(out, "{pad}inst : {ty}").unwrap();
            dump_expr(ir, *value, indent + 2, out);
        }
        ExprKind::With {
            receiver,
            body,
            returns_receiver,
        } => {
            writeln!(
                out,
                "{pad}with (returns_receiver={returns_receiver}) : {ty}"
            )
            .unwrap();
            dump_expr(ir, *receiver, indent + 2, out);
            dump_expr(ir, *body, indent + 2, out);
        }
        ExprKind::Axiom { prop } => {
            writeln!(out, "{pad}axiom {} : {ty}", prop_text(ir, *prop)).unwrap();
        }
        ExprKind::Prove {
            form,
            premises,
            conclusion,
            proven,
        } => {
            let form_text = form
                .map(|form| prop_text(ir, form))
                .unwrap_or_else(|| "-".to_string());
            let premise_text = premises
                .iter()
                .map(|premise| prop_text(ir, *premise))
                .collect::<Vec<_>>()
                .join(", ");
            writeln!(
                out,
                "{pad}prove [{form_text}] ({premise_text}) ∴ {} (proven={proven}) : {ty}",
                prop_text(ir, *conclusion)
            )
            .unwrap();
        }
        ExprKind::Assert { conclusion, proven } => {
            writeln!(
                out,
                "{pad}assert ∴ {} (proven={proven}) : {ty}",
                prop_text(ir, *conclusion)
            )
            .unwrap();
        }
        ExprKind::ProofIf {
            condition,
            then_branch,
            else_branch,
            proven,
        } => {
            writeln!(
                out,
                "{pad}proof-if {} (proven={proven}) : {ty}",
                prop_text(ir, *condition)
            )
            .unwrap();
            dump_expr(ir, *then_branch, indent + 2, out);
            if let Some(else_branch) = else_branch {
                dump_expr(ir, *else_branch, indent + 2, out);
            }
        }
        ExprKind::ProofWhen {
            condition,
            arms,
            proven,
        } => {
            writeln!(
                out,
                "{pad}proof-when {} (proven={proven}) : {ty}",
                prop_text(ir, *condition)
            )
            .unwrap();
            for (arm, body) in arms {
                writeln!(out, "{pad}  case {}:", prop_text(ir, *arm)).unwrap();
                dump_expr(ir, *body, indent + 4, out);
            }
        }
        ExprKind::Strategy { name, prop, proven } => {
            writeln!(
                out,
                "{pad}#{name}[{}] (proven={proven}) : {ty}",
                prop_text(ir, *prop)
            )
            .unwrap();
        }
        ExprKind::Var(name) => {
            writeln!(out, "{pad}var {name} : {ty}").unwrap();
        }
        ExprKind::Call { callee, args } => {
            writeln!(out, "{pad}call {} : {ty}", callee_name(callee, &ir.symbols)).unwrap();
            for arg in args {
                dump_expr(ir, *arg, indent + 2, out);
            }
        }
        ExprKind::FunRef { def, type_args } => {
            writeln!(
                out,
                "{pad}fun-ref {}<{}> : {ty}",
                ir.symbols.get(*def).name,
                type_args.len()
            )
            .unwrap();
        }
        ExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            writeln!(out, "{pad}if : {ty}").unwrap();
            dump_expr(ir, *cond, indent + 2, out);
            writeln!(out, "{pad}  then:").unwrap();
            dump_expr(ir, *then_branch, indent + 4, out);
            if let Some(branch) = else_branch {
                writeln!(out, "{pad}  else:").unwrap();
                dump_expr(ir, *branch, indent + 4, out);
            }
        }
        ExprKind::BinOp { op, lhs, rhs } => {
            writeln!(out, "{pad}binop {op:?} : {ty}").unwrap();
            dump_expr(ir, *lhs, indent + 2, out);
            dump_expr(ir, *rhs, indent + 2, out);
        }
        ExprKind::Struct { def, args } => {
            writeln!(out, "{pad}struct {} : {ty}", ir.symbols.get(*def).name).unwrap();
            for arg in args {
                dump_expr(ir, *arg, indent + 2, out);
            }
        }
        ExprKind::Tuple(items) => {
            writeln!(out, "{pad}tuple : {ty}").unwrap();
            for item in items {
                dump_expr(ir, *item, indent + 2, out);
            }
        }
        ExprKind::TupleIndex { value, index } => {
            writeln!(out, "{pad}tuple-index {index} : {ty}").unwrap();
            dump_expr(ir, *value, indent + 2, out);
        }
        ExprKind::IsType { value, ty: tested } => {
            writeln!(
                out,
                "{pad}is-type {} : {ty}",
                type_name(&ir.types, &ir.symbols, *tested)
            )
            .unwrap();
            dump_expr(ir, *value, indent + 2, out);
        }
        ExprKind::Field { receiver, name } => {
            writeln!(out, "{pad}field .{name} : {ty}").unwrap();
            dump_expr(ir, *receiver, indent + 2, out);
        }
        ExprKind::MethodCall {
            receiver,
            method,
            args,
            resolution,
        } => {
            let resolution = match resolution {
                MethodResolution::Extension(def) => {
                    format!("ext:{}", ir.symbols.get(*def).name)
                }
                MethodResolution::Trait(def) => {
                    format!("trait:{}", ir.symbols.get(*def).name)
                }
            };
            writeln!(out, "{pad}method .{method} ({resolution}) : {ty}").unwrap();
            dump_expr(ir, *receiver, indent + 2, out);
            for arg in args {
                dump_expr(ir, *arg, indent + 2, out);
            }
        }
        ExprKind::ToTrait {
            value,
            trait_def,
            extensions,
        } => {
            let extensions = extensions
                .iter()
                .map(|def| ir.symbols.get(*def).name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            writeln!(
                out,
                "{pad}to-trait {} [{extensions}] : {ty}",
                ir.symbols.get(*trait_def).name
            )
            .unwrap();
            dump_expr(ir, *value, indent + 2, out);
        }
        ExprKind::TraitDict { value } => {
            writeln!(out, "{pad}trait-dict : {ty}").unwrap();
            dump_expr(ir, *value, indent + 2, out);
        }
        ExprKind::DictLit {
            trait_def,
            extensions,
        } => {
            let extensions = extensions
                .iter()
                .map(|def| ir.symbols.get(*def).name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            writeln!(
                out,
                "{pad}dict {} [{extensions}] : {ty}",
                ir.symbols.get(*trait_def).name
            )
            .unwrap();
        }
        ExprKind::DictCall { dict, method, args } => {
            writeln!(out, "{pad}dict-call {dict}.{method} : {ty}").unwrap();
            for arg in args {
                dump_expr(ir, *arg, indent + 2, out);
            }
        }
        ExprKind::When { scrutinee, arms } => {
            writeln!(out, "{pad}when : {ty}").unwrap();
            dump_expr(ir, *scrutinee, indent + 2, out);
            for arm in arms {
                writeln!(
                    out,
                    "{pad}  case {}:",
                    pattern_name(&arm.pattern, &ir.symbols, &ir.types)
                )
                .unwrap();
                if let Some(guard) = arm.guard {
                    dump_expr(ir, guard, indent + 4, out);
                }
                dump_expr(ir, arm.body, indent + 4, out);
            }
        }
        ExprKind::VarDecl { name, value } => {
            writeln!(out, "{pad}var {name} : {ty}").unwrap();
            dump_expr(ir, *value, indent + 2, out);
        }
        ExprKind::Block { stmts, value } => {
            writeln!(out, "{pad}block : {ty}").unwrap();
            for stmt in stmts {
                dump_expr(ir, *stmt, indent + 2, out);
            }
            if let Some(value) = value {
                dump_expr(ir, *value, indent + 2, out);
            }
        }
    }
}

fn callee_name(callee: &Callee, symbols: &SymbolTable) -> String {
    match callee {
        Callee::Builtin(name) => format!("builtin:{name}"),
        Callee::Def(id) => format!("def:{}", symbols.get(*id).name),
        Callee::Root(name) => format!("root:{name}"),
    }
}

pub fn prop_text(ir: &IrFile, id: PropId) -> String {
    let Some(prop) = ir.proofs.props.get(id.index()) else {
        return "<?>".to_string();
    };
    prop_kind_text(ir, prop)
}

fn prop_kind_text(ir: &IrFile, prop: &crate::Prop) -> String {
    match &prop.kind {
        PropKind::Atom(name) => name.clone(),
        PropKind::True => "⊤".to_string(),
        PropKind::False => "⊥".to_string(),
        PropKind::Rel { op, lhs, rhs } => {
            format!("{} {} {}", term_text(lhs), rel_text(*op), term_text(rhs))
        }
        PropKind::TypeOf { term, ty } => format!(
            "{} : {}",
            term_text(term),
            type_name(&ir.types, &ir.symbols, *ty)
        ),
        PropKind::And(lhs, rhs) => {
            format!("{} ∧ {}", prop_kind_text(ir, lhs), prop_kind_text(ir, rhs))
        }
        PropKind::Or(lhs, rhs) => {
            format!("{} ∨ {}", prop_kind_text(ir, lhs), prop_kind_text(ir, rhs))
        }
        PropKind::Implies(premise, conclusion) => {
            format!(
                "{} → {}",
                prop_kind_text(ir, premise),
                prop_kind_text(ir, conclusion)
            )
        }
        PropKind::Iff(lhs, rhs) => {
            format!("{} ↔ {}", prop_kind_text(ir, lhs), prop_kind_text(ir, rhs))
        }
        PropKind::Not(inner) => format!("¬{}", prop_kind_text(ir, inner)),
        PropKind::Companion {
            name,
            type_args,
            args,
        } => {
            let types = type_args
                .iter()
                .map(|ty| type_name(&ir.types, &ir.symbols, *ty))
                .collect::<Vec<_>>()
                .join(",");
            format!(
                "{name}<[{types}]({})>",
                args.iter().map(term_text).collect::<Vec<_>>().join(",")
            )
        }
        PropKind::Custom { name, args } => format!(
            "{name}<{}>",
            args.iter().map(term_text).collect::<Vec<_>>().join(",")
        ),
        PropKind::Forall { name, ty, body } => format!(
            "∀ {} : {}. {}",
            name,
            type_name(&ir.types, &ir.symbols, *ty),
            prop_kind_text(ir, body)
        ),
        PropKind::Exists { name, ty, body } => format!(
            "∃ {} : {}. {}",
            name,
            type_name(&ir.types, &ir.symbols, *ty),
            prop_kind_text(ir, body)
        ),
        PropKind::ForallProp { name, body } => {
            format!("∀@ {}. {}", name, prop_kind_text(ir, body))
        }
        PropKind::ExistsProp { name, body } => {
            format!("∃@ {}. {}", name, prop_kind_text(ir, body))
        }
    }
}

fn rel_text(op: RelOp) -> &'static str {
    match op {
        RelOp::Eq => "=",
        RelOp::Ne => "≠",
        RelOp::Lt => "<",
        RelOp::Le => "≤",
        RelOp::Gt => ">",
        RelOp::Ge => "≥",
    }
}

pub fn term_text(term: &Term) -> String {
    match term {
        Term::Nat(value) => value.to_string(),
        Term::Rat(numerator, denominator) => {
            if *denominator == 1 {
                numerator.to_string()
            } else {
                format!("{numerator}/{denominator}")
            }
        }
        Term::Var(name) => name.clone(),
        Term::Str(value) => format!("{value:?}"),
        Term::Bool(value) => value.to_string(),
        Term::SelfValue => "$".to_string(),
        Term::Null => "null".to_string(),
        Term::App { func, args } => format!(
            "{}({})",
            term_text(func),
            args.iter().map(term_text).collect::<Vec<_>>().join(", ")
        ),
        Term::Field { receiver, name } => format!("{}.{}", term_text(receiver), name),
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => format!(
            "if ({}) {} else {}",
            term_text(cond),
            term_text(then_branch),
            term_text(else_branch)
        ),
        Term::Lambda { params, body } => {
            format!("{{ {} => {} }}", params.join(", "), term_text(body))
        }
        Term::Cmp { op, lhs, rhs } => {
            format!("({} {} {})", term_text(lhs), rel_text(*op), term_text(rhs))
        }
        Term::Match { scrutinee, arms } => {
            let arms = arms
                .iter()
                .map(|arm| {
                    let guard = arm
                        .guard
                        .as_ref()
                        .map(|guard| format!(" if {}", term_text(guard)))
                        .unwrap_or_default();
                    format!(
                        "{}{} => {}",
                        term_pattern_text(&arm.pattern),
                        guard,
                        term_text(&arm.body)
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("match {} {{ {} }}", term_text(scrutinee), arms)
        }
        Term::Add(lhs, rhs) => format!("({} + {})", term_text(lhs), term_text(rhs)),
        Term::Sub(lhs, rhs) => format!("({} - {})", term_text(lhs), term_text(rhs)),
        Term::Mul(lhs, rhs) => format!("({} * {})", term_text(lhs), term_text(rhs)),
        Term::Div(lhs, rhs) => format!("({} / {})", term_text(lhs), term_text(rhs)),
    }
}

fn term_pattern_text(pattern: &TermPattern) -> String {
    match pattern {
        TermPattern::Wild => "_".to_string(),
        TermPattern::Bind(name) => name.clone(),
        TermPattern::Ctor { name, bindings } => {
            if bindings.is_empty() {
                name.clone()
            } else {
                format!("is {name}({})", bindings.join(", "))
            }
        }
        TermPattern::Nat(value) => value.to_string(),
        TermPattern::Str(value) => format!("{value:?}"),
        TermPattern::Bool(value) => value.to_string(),
    }
}

fn pattern_name(pattern: &Pattern, symbols: &SymbolTable, types: &TypeTable) -> String {
    match pattern {
        Pattern::Wild => "else".to_string(),
        Pattern::Bind(name) => name.clone(),
        Pattern::Ctor(id) => symbols.get(*id).name.clone(),
        Pattern::Is { def, bindings } => {
            let names = bindings
                .iter()
                .map(|binding| binding.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            format!("is {}({names})", symbols.get(*def).name)
        }
        Pattern::LitNat(value) => value.to_string(),
        Pattern::LitStr(value) => format!("{value:?}"),
        Pattern::LitBool(value) => value.to_string(),
        Pattern::IsType(ty) => format!("is {}", type_name(types, symbols, *ty)),
        Pattern::Tuple { bindings } => {
            let names = bindings
                .iter()
                .map(|binding| binding.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            format!("is ({names})")
        }
    }
}

pub fn type_name(types: &TypeTable, symbols: &SymbolTable, id: TypeId) -> String {
    let mut out = String::new();
    write_type(types, symbols, id, &mut out);
    out
}

fn format_type_params(params: &[crate::TypeParamDef]) -> String {
    if params.is_empty() {
        return String::new();
    }
    let rendered = params
        .iter()
        .map(|param| {
            if param.kind == Kind::Constructor {
                format!("{}[_]", param.name)
            } else {
                param.name.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("[{rendered}]")
}

fn write_type(types: &TypeTable, symbols: &SymbolTable, id: TypeId, out: &mut String) {
    match types.get(id) {
        Type::Prim(prim) => out.push_str(prim.name()),
        Type::Io(inner) => {
            out.push_str("IO[");
            write_type(types, symbols, *inner, out);
            out.push(']');
        }
        Type::Named { def, args } => {
            out.push_str(&symbols.get(*def).name);
            if !args.is_empty() {
                out.push('[');
                for (index, arg) in args.iter().enumerate() {
                    if index > 0 {
                        out.push_str(", ");
                    }
                    write_type(types, symbols, *arg, out);
                }
                out.push(']');
            }
        }
        Type::Tuple(items) => {
            out.push('(');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                write_type(types, symbols, *item, out);
            }
            out.push(')');
        }
        Type::App { func, args } => {
            write_type(types, symbols, *func, out);
            out.push('[');
            for (index, arg) in args.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                write_type(types, symbols, *arg, out);
            }
            out.push(']');
        }
        Type::Union(members) => {
            out.push('(');
            for (index, member) in members.iter().enumerate() {
                if index > 0 {
                    out.push_str(" | ");
                }
                write_type(types, symbols, *member, out);
            }
            out.push(')');
        }
        Type::Fun { params, ret } => {
            out.push('(');
            for (index, param) in params.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                write_type(types, symbols, *param, out);
            }
            out.push_str(") => ");
            write_type(types, symbols, *ret, out);
        }
        Type::Contract { base, contract } => {
            write_type(types, symbols, *base, out);
            let _ = write!(out, " <contract:{contract}>");
        }
        Type::Forall { params, body } => {
            out.push_str("forall [");
            for (index, (param, kind)) in params.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                let _ = write!(out, "T{param}");
                if *kind == Kind::Constructor {
                    out.push_str("[_]");
                }
            }
            out.push_str("] ");
            write_type(types, symbols, *body, out);
        }
        Type::Param(index) => {
            let _ = write!(out, "T{index}");
        }
        Type::Dict(def) => {
            out.push_str("Dict[");
            out.push_str(&symbols.get(*def).name);
            out.push(']');
        }
    }
}

fn fmt_span(span: Span) -> String {
    format!("file {} {}..{}", span.file.0, span.start, span.end)
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

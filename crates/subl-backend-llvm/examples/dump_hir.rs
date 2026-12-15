//! Debug helper: compile a source file or project directory and dump the raw
//! HIR (expr ids, kinds, types) so the backend author can see exactly what the
//! frontend lowered.
//!
//! ```text
//! cargo run -p subl-backend-llvm --example dump_hir -- <file.subl | project-dir>
//! ```

use std::path::PathBuf;

use subl_ir::{Def, ExprKind, IrFile};

fn main() {
    let path: PathBuf = std::env::args()
        .nth(1)
        .expect("usage: dump_hir <file.subl | project-dir>")
        .into();
    let ir: IrFile = if path.is_dir() {
        subl_frontend::compile_project(&path).expect("compile project")
    } else {
        subl_frontend::compile_file(&path).expect("compile file")
    };
    println!("entry={:?} diags={:#?}", ir.header.entry, ir.diags.iter().map(|d| (&d.code, &d.message, d.severity)).collect::<Vec<_>>());
    for def in &ir.hir.defs {
        let Def::Fun(fun) = def;
        println!(
            "fun {} id={} kind={:?} params={:?} ret={} body={}",
            fun.name,
            fun.id.0,
            fun.kind,
            fun.params
                .iter()
                .map(|p| (p.name.clone(), p.ty.0))
                .collect::<Vec<_>>(),
            fun.ret.0,
            fun.body.0
        );
        let mut seen = std::collections::HashSet::new();
        let mut stack = vec![fun.body];
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            let e = ir.hir.expr(id);
            println!("  e{} ty={} {:?}", e.id.0, e.ty.0, e.kind);
            match &e.kind {
                ExprKind::Lambda { body, .. } => stack.push(*body),
                ExprKind::Apply { func, args } => {
                    stack.push(*func);
                    stack.extend(args.iter().copied());
                }
                ExprKind::Then { first, rest } => {
                    stack.push(*first);
                    stack.push(*rest);
                }
                ExprKind::Pure { value } => stack.push(*value),
                ExprKind::Bind { action, rest, .. } => {
                    stack.push(*action);
                    stack.push(*rest);
                }
                ExprKind::Inst { value } => stack.push(*value),
                ExprKind::With { receiver, body, .. } => {
                    stack.push(*receiver);
                    stack.push(*body);
                }
                ExprKind::ProofIf {
                    then_branch,
                    else_branch,
                    ..
                } => {
                    stack.push(*then_branch);
                    if let Some(e) = else_branch {
                        stack.push(*e);
                    }
                }
                ExprKind::ProofWhen { arms, .. } => {
                    for (_, b) in arms {
                        stack.push(*b);
                    }
                }
                ExprKind::Call { args, .. } => stack.extend(args.iter().copied()),
                ExprKind::If {
                    cond,
                    then_branch,
                    else_branch,
                } => {
                    stack.push(*cond);
                    stack.push(*then_branch);
                    if let Some(e) = else_branch {
                        stack.push(*e);
                    }
                }
                ExprKind::BinOp { lhs, rhs, .. } => {
                    stack.push(*lhs);
                    stack.push(*rhs);
                }
                ExprKind::Struct { args, .. } => stack.extend(args.iter().copied()),
                ExprKind::Tuple(items) => stack.extend(items.iter().copied()),
                ExprKind::TupleIndex { value, .. } => stack.push(*value),
                ExprKind::IsType { value, .. } => stack.push(*value),
                ExprKind::Field { receiver, .. } => stack.push(*receiver),
                ExprKind::MethodCall { receiver, args, .. } => {
                    stack.push(*receiver);
                    stack.extend(args.iter().copied());
                }
                ExprKind::ToTrait { value, .. } => stack.push(*value),
                ExprKind::TraitDict { value } => stack.push(*value),
                ExprKind::DictCall { args, .. } => stack.extend(args.iter().copied()),
                ExprKind::When { scrutinee, arms } => {
                    stack.push(*scrutinee);
                    for arm in arms {
                        if let Some(g) = arm.guard {
                            stack.push(g);
                        }
                        stack.push(arm.body);
                    }
                }
                ExprKind::VarDecl { value, .. } => stack.push(*value),
                ExprKind::Block { stmts, value } => {
                    stack.extend(stmts.iter().copied());
                    if let Some(v) = value {
                        stack.push(*v);
                    }
                }
                _ => {}
            }
        }
    }
}

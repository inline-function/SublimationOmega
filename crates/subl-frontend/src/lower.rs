use std::collections::BTreeMap;

use subl_ir::{
    Callee, Def, DefId, Diagnostic, ExprId, ExprKind, FileId, FunDef, FunKind, Header, Hir, IrFile,
    Modules, Param, Prim, Proofs, Resolutions, Scopes, Sources, SymbolKind, SymbolTable, Syntax,
    TypeId, TypeTable,
};

use crate::parser::{Ast, ExprAst, ExprKindAst, TypeAst, TypeKindAst};

pub fn lower(
    file: FileId,
    source_hash: [u8; 32],
    sources: Sources,
    syntax: Syntax,
    ast: Ast,
    mut diags: Vec<Diagnostic>,
) -> IrFile {
    let mut types = TypeTable::new();
    let mut symbols = SymbolTable::default();
    let mut hir = Hir::default();

    let str_ty = types.prim(Prim::Str);
    let nat_ty = types.prim(Prim::Nat);
    let bool_ty = types.prim(Prim::Bool);
    let null_ty = types.prim(Prim::Null);
    let io_null = types.io(null_ty);

    // Pass 1: declare signatures so calls can resolve before bodies are lowered.
    let mut sigs: BTreeMap<String, (DefId, TypeId)> = BTreeMap::new();
    for fun in &ast.funs {
        if sigs.contains_key(&fun.name) {
            diags.push(
                Diagnostic::error("E-DUPLICATE-DEF", format!("重复定义 `{}`", fun.name))
                    .with_span(fun.span),
            );
            continue;
        }
        let ret = lower_type(&mut types, &fun.ret, &mut diags);
        let id = symbols.add(&fun.name, mangle(&fun.name), SymbolKind::Fun, fun.span);
        sigs.insert(fun.name.clone(), (id, ret));
    }

    // Pass 2: bodies.
    let mut entry = None;
    for fun in &ast.funs {
        let Some((id, ret)) = sigs.get(&fun.name).copied() else {
            continue;
        };

        let params: Vec<Param> = fun
            .params
            .iter()
            .map(|param| Param {
                name: param.name.clone(),
                ty: lower_type(&mut types, &param.ty, &mut diags),
            })
            .collect();

        let locals = params
            .iter()
            .map(|param| (param.name.clone(), param.ty))
            .collect();

        let mut lowerer = Lowerer {
            types: &mut types,
            hir: &mut hir,
            sigs: &sigs,
            diags: &mut diags,
            str_ty,
            nat_ty,
            bool_ty,
            io_null,
            locals,
        };
        let body = lowerer.expr(&fun.body);

        let kind = if fun.name == "main" {
            entry = Some(id);
            FunKind::Main
        } else {
            FunKind::Normal
        };

        hir.defs.push(Def::Fun(FunDef {
            id,
            name: fun.name.clone(),
            params,
            ret,
            body,
            span: fun.span,
            kind,
        }));
    }

    let mut header = Header::new();
    header.source_hash = source_hash;
    header.entry = entry;

    let mut modules = Modules::single("");
    modules.entry = entry;
    modules.modules[0].files.push(file);

    IrFile {
        header,
        sources,
        syntax,
        hir,
        types,
        symbols,
        proofs: Proofs::default(),
        modules,
        scopes: Scopes::default(),
        resolutions: Resolutions::default(),
        diags,
    }
}

fn lower_type(types: &mut TypeTable, ast: &TypeAst, diags: &mut Vec<Diagnostic>) -> TypeId {
    match &ast.kind {
        TypeKindAst::Prim(prim) => types.prim(*prim),
        TypeKindAst::Io(inner) => {
            let inner = lower_type(types, inner, diags);
            types.io(inner)
        }
        TypeKindAst::Named(name, args) => {
            diags.push(
                Diagnostic::error(
                    "E-TYPE-UNSUPPORTED",
                    format!("M0 尚不支持命名类型 `{name}`"),
                )
                .with_span(ast.span),
            );
            let _ = args;
            types.prim(Prim::Null)
        }
    }
}

struct Lowerer<'a> {
    types: &'a mut TypeTable,
    hir: &'a mut Hir,
    sigs: &'a BTreeMap<String, (DefId, TypeId)>,
    diags: &'a mut Vec<Diagnostic>,
    str_ty: TypeId,
    nat_ty: TypeId,
    bool_ty: TypeId,
    io_null: TypeId,
    locals: BTreeMap<String, TypeId>,
}

impl<'a> Lowerer<'a> {
    fn expr(&mut self, ast: &ExprAst) -> ExprId {
        match &ast.kind {
            ExprKindAst::Str(value) => {
                self.hir
                    .add_expr(ExprKind::Str(value.clone()), self.str_ty, ast.span)
            }
            ExprKindAst::Nat(value) => {
                self.hir
                    .add_expr(ExprKind::Nat(*value), self.nat_ty, ast.span)
            }
            ExprKindAst::Bool(value) => {
                self.hir
                    .add_expr(ExprKind::Bool(*value), self.bool_ty, ast.span)
            }
            ExprKindAst::Var(name) => {
                let ty = match self.locals.get(name) {
                    Some(ty) => *ty,
                    None => {
                        self.diags.push(
                            Diagnostic::error("E-NAME-UNKNOWN", format!("未知名字 `{name}`"))
                                .with_span(ast.span),
                        );
                        self.types.prim(Prim::Null)
                    }
                };
                self.hir.add_expr(ExprKind::Var(name.clone()), ty, ast.span)
            }
            ExprKindAst::Call { callee, args } => {
                let arg_ids: Vec<ExprId> = args.iter().map(|arg| self.expr(arg)).collect();

                if callee == "print" {
                    if arg_ids.len() != 1 {
                        self.diags.push(
                            Diagnostic::error(
                                "E-ARITY",
                                format!("`print` 期望 1 个实参，实际 {}", arg_ids.len()),
                            )
                            .with_span(ast.span),
                        );
                    } else {
                        let arg_ty = self.hir.expr(arg_ids[0]).ty;
                        if arg_ty != self.str_ty {
                            self.diags.push(
                                Diagnostic::error("E-TYPE-MISMATCH", "`print` 的实参必须是 `Str`")
                                    .with_span(ast.span),
                            );
                        }
                    }
                    self.hir.add_expr(
                        ExprKind::Call {
                            callee: Callee::Builtin("print".to_string()),
                            args: arg_ids,
                        },
                        self.io_null,
                        ast.span,
                    )
                } else if let Some((def, ret)) = self.sigs.get(callee).copied() {
                    self.hir.add_expr(
                        ExprKind::Call {
                            callee: Callee::Def(def),
                            args: arg_ids,
                        },
                        ret,
                        ast.span,
                    )
                } else {
                    self.diags.push(
                        Diagnostic::error("E-NAME-UNKNOWN", format!("未知函数 `{callee}`"))
                            .with_span(ast.span),
                    );
                    self.hir.add_expr(
                        ExprKind::Call {
                            callee: Callee::Builtin(callee.clone()),
                            args: arg_ids,
                        },
                        self.io_null,
                        ast.span,
                    )
                }
            }
        }
    }
}

fn mangle(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else if !ch.is_ascii() {
            out.push('u');
            out.push_str(&format!("{:x}", ch as u32));
        } else {
            out.push('_');
        }
    }
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    out
}

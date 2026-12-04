use std::collections::BTreeMap;

use subl_ir::{
    BinOp, Callee, Def, DefId, Diagnostic, ExprId, ExprKind, FileId, FunDef, FunKind, Header, Hir,
    IrFile, Modules, Param, Prim, Proofs, Resolutions, Scopes, Sources, SymbolKind, SymbolTable,
    Syntax, Type, TypeId, TypeTable,
};

use crate::parser::{Ast, ExprAst, ExprKindAst, TypeAst, TypeKindAst};

#[derive(Clone)]
struct FunSig {
    id: DefId,
    params: Vec<TypeId>,
    ret: TypeId,
}

#[derive(Clone)]
struct BuiltinSig {
    params: Vec<TypeId>,
    ret: TypeId,
}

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

    let mut builtins: BTreeMap<String, BuiltinSig> = BTreeMap::new();
    builtins.insert(
        "print".to_string(),
        BuiltinSig {
            params: vec![str_ty],
            ret: io_null,
        },
    );
    builtins.insert(
        "toStr".to_string(),
        BuiltinSig {
            params: vec![nat_ty],
            ret: str_ty,
        },
    );

    // Pass 1: declare signatures so calls can resolve before bodies are lowered.
    let mut sigs: BTreeMap<String, FunSig> = BTreeMap::new();
    for fun in &ast.funs {
        if sigs.contains_key(&fun.name) {
            diags.push(
                Diagnostic::error("E-DUPLICATE-DEF", format!("重复定义 `{}`", fun.name))
                    .with_span(fun.span),
            );
            continue;
        }
        let params = fun
            .params
            .iter()
            .map(|param| lower_type(&mut types, &param.ty, &mut diags))
            .collect();
        let ret = lower_type(&mut types, &fun.ret, &mut diags);
        let id = symbols.add(&fun.name, mangle(&fun.name), SymbolKind::Fun, fun.span);
        sigs.insert(fun.name.clone(), FunSig { id, params, ret });
    }

    // Pass 2: bodies and type checking.
    let mut entry = None;
    for fun in &ast.funs {
        let Some(sig) = sigs.get(&fun.name).cloned() else {
            continue;
        };

        let params: Vec<Param> = fun
            .params
            .iter()
            .zip(sig.params.iter())
            .map(|(param, ty)| Param {
                name: param.name.clone(),
                ty: *ty,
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
            builtins: &builtins,
            diags: &mut diags,
            str_ty,
            nat_ty,
            bool_ty,
            null_ty,
            io_null,
            locals,
        };
        let body = lowerer.expr(&fun.body);
        let body_ty = hir.expr(body).ty;

        if !is_subtype(&types, body_ty, sig.ret) {
            diags.push(
                Diagnostic::error(
                    "E-TYPE-MISMATCH",
                    format!("函数 `{}` 的返回类型不匹配", fun.name),
                )
                .with_span(fun.body.span),
            );
        }

        let kind = if fun.name == "main" {
            entry = Some(sig.id);
            FunKind::Main
        } else {
            FunKind::Normal
        };

        hir.defs.push(Def::Fun(FunDef {
            id: sig.id,
            name: fun.name.clone(),
            params,
            ret: sig.ret,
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
                    format!("M1 尚不支持命名类型 `{name}`"),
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
    sigs: &'a BTreeMap<String, FunSig>,
    builtins: &'a BTreeMap<String, BuiltinSig>,
    diags: &'a mut Vec<Diagnostic>,
    str_ty: TypeId,
    nat_ty: TypeId,
    bool_ty: TypeId,
    null_ty: TypeId,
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
                let arg_tys: Vec<TypeId> = arg_ids.iter().map(|id| self.type_of(*id)).collect();

                if let Some(builtin) = self.builtins.get(callee).cloned() {
                    self.check_call(callee, &builtin.params, &arg_tys, ast.span);
                    self.hir.add_expr(
                        ExprKind::Call {
                            callee: Callee::Builtin(callee.clone()),
                            args: arg_ids,
                        },
                        builtin.ret,
                        ast.span,
                    )
                } else if let Some(sig) = self.sigs.get(callee).cloned() {
                    self.check_call(callee, &sig.params, &arg_tys, ast.span);
                    self.hir.add_expr(
                        ExprKind::Call {
                            callee: Callee::Def(sig.id),
                            args: arg_ids,
                        },
                        sig.ret,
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
            ExprKindAst::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let cond_id = self.expr(cond);
                self.expect_ty(
                    self.type_of(cond_id),
                    self.bool_ty,
                    cond.span,
                    "`if` 条件必须是 `Bool`",
                );

                let then_id = self.expr(then_branch);
                let then_ty = self.type_of(then_id);

                let (else_id, result_ty) = match else_branch {
                    Some(branch) => {
                        let else_id = self.expr(branch);
                        let else_ty = self.type_of(else_id);
                        let result_ty = match unify(self.types, then_ty, else_ty) {
                            Some(ty) => ty,
                            None => {
                                self.diags.push(
                                    Diagnostic::error("E-TYPE-MISMATCH", "`if` 两个分支类型不一致")
                                        .with_span(ast.span),
                                );
                                then_ty
                            }
                        };
                        (Some(else_id), result_ty)
                    }
                    None => {
                        if !is_subtype(self.types, then_ty, self.null_ty) {
                            self.diags.push(
                                Diagnostic::error(
                                    "E-TYPE-MISMATCH",
                                    "没有 `else` 的 `if` 分支必须是 `Null`",
                                )
                                .with_span(ast.span),
                            );
                        }
                        (None, self.null_ty)
                    }
                };

                self.hir.add_expr(
                    ExprKind::If {
                        cond: cond_id,
                        then_branch: then_id,
                        else_branch: else_id,
                    },
                    result_ty,
                    ast.span,
                )
            }
            ExprKindAst::BinOp { op, lhs, rhs } => {
                let lhs_id = self.expr(lhs);
                let rhs_id = self.expr(rhs);
                let lhs_ty = self.type_of(lhs_id);
                let rhs_ty = self.type_of(rhs_id);
                let result_ty = self.binop_type(*op, lhs_ty, rhs_ty, ast.span);

                self.hir.add_expr(
                    ExprKind::BinOp {
                        op: *op,
                        lhs: lhs_id,
                        rhs: rhs_id,
                    },
                    result_ty,
                    ast.span,
                )
            }
            ExprKindAst::Block(inner) => {
                let inner_id = self.expr(inner);
                let ty = self.type_of(inner_id);
                self.hir.add_expr(
                    ExprKind::Block {
                        stmts: Vec::new(),
                        value: Some(inner_id),
                    },
                    ty,
                    ast.span,
                )
            }
        }
    }

    fn binop_type(&mut self, op: BinOp, lhs: TypeId, rhs: TypeId, span: subl_ir::Span) -> TypeId {
        match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div => {
                if is_numeric(self.types, lhs) && is_numeric(self.types, rhs) {
                    match unify(self.types, lhs, rhs) {
                        Some(ty) => ty,
                        None => {
                            self.diags.push(
                                Diagnostic::error("E-TYPE-MISMATCH", "算术运算两侧类型不一致")
                                    .with_span(span),
                            );
                            lhs
                        }
                    }
                } else {
                    self.diags.push(
                        Diagnostic::error("E-TYPE-MISMATCH", "算术运算需要数值操作数")
                            .with_span(span),
                    );
                    lhs
                }
            }
            BinOp::Eq | BinOp::Ne => {
                if unify(self.types, lhs, rhs).is_none() {
                    self.diags.push(
                        Diagnostic::error("E-TYPE-MISMATCH", "比较两侧类型不一致").with_span(span),
                    );
                }
                self.bool_ty
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                if !(is_numeric(self.types, lhs) && is_numeric(self.types, rhs)) {
                    self.diags.push(
                        Diagnostic::error("E-TYPE-MISMATCH", "大小比较需要数值操作数")
                            .with_span(span),
                    );
                }
                self.bool_ty
            }
            BinOp::And | BinOp::Or => {
                self.expect_ty(lhs, self.bool_ty, span, "逻辑运算需要 `Bool`");
                self.expect_ty(rhs, self.bool_ty, span, "逻辑运算需要 `Bool`");
                self.bool_ty
            }
        }
    }

    fn check_call(&mut self, name: &str, params: &[TypeId], args: &[TypeId], span: subl_ir::Span) {
        if params.len() != args.len() {
            self.diags.push(
                Diagnostic::error(
                    "E-ARITY",
                    format!(
                        "`{name}` 期望 {} 个实参，实际 {} 个",
                        params.len(),
                        args.len()
                    ),
                )
                .with_span(span),
            );
        }

        for (index, (actual, expected)) in args.iter().zip(params.iter()).enumerate() {
            if !is_subtype(self.types, *actual, *expected) {
                self.diags.push(
                    Diagnostic::error(
                        "E-TYPE-MISMATCH",
                        format!("`{name}` 的第 {} 个实参类型不匹配", index + 1),
                    )
                    .with_span(span),
                );
            }
        }
    }

    fn expect_ty(&mut self, actual: TypeId, expected: TypeId, span: subl_ir::Span, message: &str) {
        if !is_subtype(self.types, actual, expected) {
            self.diags
                .push(Diagnostic::error("E-TYPE-MISMATCH", message).with_span(span));
        }
    }

    fn type_of(&self, id: ExprId) -> TypeId {
        self.hir.expr(id).ty
    }
}

fn is_numeric(types: &TypeTable, id: TypeId) -> bool {
    matches!(
        types.get(id),
        Type::Prim(Prim::Nat) | Type::Prim(Prim::Int) | Type::Prim(Prim::Rat)
    )
}

fn is_subtype(types: &TypeTable, actual: TypeId, expected: TypeId) -> bool {
    if actual == expected {
        return true;
    }
    matches!(
        (types.get(actual), types.get(expected)),
        (Type::Prim(Prim::Nat), Type::Prim(Prim::Int))
            | (Type::Prim(Prim::Nat), Type::Prim(Prim::Rat))
            | (Type::Prim(Prim::Int), Type::Prim(Prim::Rat))
    )
}

fn unify(types: &TypeTable, a: TypeId, b: TypeId) -> Option<TypeId> {
    if a == b {
        Some(a)
    } else if is_subtype(types, a, b) {
        Some(b)
    } else if is_subtype(types, b, a) {
        Some(a)
    } else {
        None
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

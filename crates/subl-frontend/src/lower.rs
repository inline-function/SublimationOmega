use std::collections::{BTreeMap, BTreeSet};

use subl_ir::{
    Arm, BinOp, Binding, Callee, Def, DefId, Diagnostic, ExprId, ExprKind, FieldDef, FileId,
    FunDef, FunKind, Header, Hir, IrFile, Modules, Param, Pattern, Prim, Proofs, Resolutions,
    Scopes, Sources, StructDef, SymbolKind, SymbolTable, Syntax, Type, TypeId, TypeTable,
};

use crate::parser::{
    ArmAst, Ast, ExprAst, ExprKindAst, PatternAst, StmtAst, TypeAst, TypeKindAst, VarDeclAst,
};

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

#[derive(Clone)]
struct StructInfo {
    def: DefId,
    ty: TypeId,
    fields: Vec<FieldDef>,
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

    // ── Pass 0: register all type names so forward references work ──
    let mut type_names: BTreeMap<String, TypeId> = BTreeMap::new();
    let mut struct_ids: BTreeMap<String, DefId> = BTreeMap::new();
    let mut union_ids: BTreeMap<String, DefId> = BTreeMap::new();

    for decl in &ast.structs {
        if struct_ids.contains_key(&decl.name) || union_ids.contains_key(&decl.name) {
            diags.push(
                Diagnostic::error("E-DUPLICATE-DEF", format!("重复定义类型 `{}`", decl.name))
                    .with_span(decl.span),
            );
            continue;
        }
        let id = symbols.add(
            &decl.name,
            mangle(&decl.name),
            SymbolKind::Struct,
            decl.span,
        );
        let ty = types.add_struct(id, &decl.name);
        type_names.insert(decl.name.clone(), ty);
        struct_ids.insert(decl.name.clone(), id);
    }

    for decl in &ast.unions {
        if struct_ids.contains_key(&decl.name) || union_ids.contains_key(&decl.name) {
            diags.push(
                Diagnostic::error("E-DUPLICATE-DEF", format!("重复定义类型 `{}`", decl.name))
                    .with_span(decl.span),
            );
            continue;
        }
        let id = symbols.add(&decl.name, mangle(&decl.name), SymbolKind::Union, decl.span);
        let ty = types.add_union(id, &decl.name);
        type_names.insert(decl.name.clone(), ty);
        union_ids.insert(decl.name.clone(), id);
    }

    // ── Pass 1: struct fields ──
    for decl in &ast.structs {
        let Some(id) = struct_ids.get(&decl.name).copied() else {
            continue;
        };
        let mut fields = Vec::new();
        for field in &decl.fields {
            let ty = resolve_type(&mut types, &type_names, &field.ty, &mut diags);
            fields.push(FieldDef {
                name: field.name.clone(),
                ty,
            });
        }
        if let Some(def) = types.struct_def_mut(id) {
            def.singleton = fields.is_empty();
            def.fields = fields;
        }
    }

    // ── Pass 2: union members ──
    for decl in &ast.unions {
        let Some(id) = union_ids.get(&decl.name).copied() else {
            continue;
        };
        let mut members = Vec::new();
        for member in &decl.members {
            match struct_ids.get(member) {
                Some(member_id) => members.push(*member_id),
                None => diags.push(
                    Diagnostic::error(
                        "E-TYPE-UNKNOWN",
                        format!("联合成员 `{member}` 必须是已声明的 struct"),
                    )
                    .with_span(decl.span),
                ),
            }
        }
        if let Some(def) = types.union_def_mut(id) {
            def.members = members;
        }
    }

    let structs: BTreeMap<String, StructInfo> = ast
        .structs
        .iter()
        .filter_map(|decl| {
            let def = *struct_ids.get(&decl.name)?;
            let ty = *type_names.get(&decl.name)?;
            let fields = types
                .struct_def(def)
                .map(|def: &StructDef| def.fields.clone())
                .unwrap_or_default();
            Some((decl.name.clone(), StructInfo { def, ty, fields }))
        })
        .collect();

    // ── Pass 3: function signatures ──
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
            .map(|param| resolve_type(&mut types, &type_names, &param.ty, &mut diags))
            .collect();
        let ret = resolve_type(&mut types, &type_names, &fun.ret, &mut diags);
        let id = symbols.add(&fun.name, mangle(&fun.name), SymbolKind::Fun, fun.span);
        sigs.insert(fun.name.clone(), FunSig { id, params, ret });
    }

    // ── Pass 4: bodies and type checking ──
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
            structs: &structs,
            type_names: &type_names,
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

fn resolve_type(
    types: &mut TypeTable,
    type_names: &BTreeMap<String, TypeId>,
    ast: &TypeAst,
    diags: &mut Vec<Diagnostic>,
) -> TypeId {
    match &ast.kind {
        TypeKindAst::Prim(prim) => types.prim(*prim),
        TypeKindAst::Io(inner) => {
            let inner = resolve_type(types, type_names, inner, diags);
            types.io(inner)
        }
        TypeKindAst::Named(name, args) => {
            if !args.is_empty() {
                diags.push(
                    Diagnostic::error("E-GENERICS-UNSUPPORTED", "M1 暂不支持泛型类型实参")
                        .with_span(ast.span),
                );
            }
            match type_names.get(name).copied() {
                Some(ty) => ty,
                None => {
                    diags.push(
                        Diagnostic::error("E-TYPE-UNKNOWN", format!("未知类型 `{name}`"))
                            .with_span(ast.span),
                    );
                    types.prim(Prim::Null)
                }
            }
        }
    }
}

struct Lowerer<'a> {
    types: &'a mut TypeTable,
    hir: &'a mut Hir,
    sigs: &'a BTreeMap<String, FunSig>,
    builtins: &'a BTreeMap<String, BuiltinSig>,
    structs: &'a BTreeMap<String, StructInfo>,
    type_names: &'a BTreeMap<String, TypeId>,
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
            ExprKindAst::Var(name) => self.lower_var_expr(name, ast.span),
            ExprKindAst::Call { callee, args } => self.lower_call(callee, args, ast.span),
            ExprKindAst::If {
                cond,
                then_branch,
                else_branch,
            } => self.lower_if(cond, then_branch, else_branch.as_deref(), ast.span),
            ExprKindAst::BinOp { op, lhs, rhs } => self.lower_binop(*op, lhs, rhs, ast.span),
            ExprKindAst::Block(stmts) => self.lower_block(stmts, ast.span),
            ExprKindAst::When { scrutinee, arms } => self.lower_when(scrutinee, arms, ast.span),
        }
    }

    fn lower_var_expr(&mut self, name: &str, span: subl_ir::Span) -> ExprId {
        if let Some(ty) = self.locals.get(name).copied() {
            return self.hir.add_expr(ExprKind::Var(name.to_string()), ty, span);
        }

        if let Some(info) = self.structs.get(name).cloned() {
            if !info.fields.is_empty() {
                self.diags.push(
                    Diagnostic::error(
                        "E-ARITY",
                        format!("构造子 `{name}` 需要 {} 个实参", info.fields.len()),
                    )
                    .with_span(span),
                );
            }
            return self.hir.add_expr(
                ExprKind::Struct {
                    def: info.def,
                    args: Vec::new(),
                },
                info.ty,
                span,
            );
        }

        self.diags.push(
            Diagnostic::error("E-NAME-UNKNOWN", format!("未知名字 `{name}`")).with_span(span),
        );
        let null = self.types.prim(Prim::Null);
        self.hir
            .add_expr(ExprKind::Var(name.to_string()), null, span)
    }

    fn lower_call(&mut self, callee: &str, args: &[ExprAst], span: subl_ir::Span) -> ExprId {
        let arg_ids: Vec<ExprId> = args.iter().map(|arg| self.expr(arg)).collect();
        let arg_tys: Vec<TypeId> = arg_ids.iter().map(|id| self.type_of(*id)).collect();

        if let Some(sig) = self.sigs.get(callee).cloned() {
            self.check_call(callee, &sig.params, &arg_tys, span);
            return self.hir.add_expr(
                ExprKind::Call {
                    callee: Callee::Def(sig.id),
                    args: arg_ids,
                },
                sig.ret,
                span,
            );
        }

        if let Some(info) = self.structs.get(callee).cloned() {
            let field_tys: Vec<TypeId> = info.fields.iter().map(|field| field.ty).collect();
            self.check_call(callee, &field_tys, &arg_tys, span);
            return self.hir.add_expr(
                ExprKind::Struct {
                    def: info.def,
                    args: arg_ids,
                },
                info.ty,
                span,
            );
        }

        if let Some(builtin) = self.builtins.get(callee).cloned() {
            self.check_call(callee, &builtin.params, &arg_tys, span);
            return self.hir.add_expr(
                ExprKind::Call {
                    callee: Callee::Builtin(callee.to_string()),
                    args: arg_ids,
                },
                builtin.ret,
                span,
            );
        }

        self.diags.push(
            Diagnostic::error("E-NAME-UNKNOWN", format!("未知函数 `{callee}`")).with_span(span),
        );
        self.hir.add_expr(
            ExprKind::Call {
                callee: Callee::Builtin(callee.to_string()),
                args: arg_ids,
            },
            self.io_null,
            span,
        )
    }

    fn lower_if(
        &mut self,
        cond: &ExprAst,
        then_branch: &ExprAst,
        else_branch: Option<&ExprAst>,
        span: subl_ir::Span,
    ) -> ExprId {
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
                                .with_span(span),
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
                        .with_span(span),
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
            span,
        )
    }

    fn lower_binop(
        &mut self,
        op: BinOp,
        lhs: &ExprAst,
        rhs: &ExprAst,
        span: subl_ir::Span,
    ) -> ExprId {
        let lhs_id = self.expr(lhs);
        let rhs_id = self.expr(rhs);
        let lhs_ty = self.type_of(lhs_id);
        let rhs_ty = self.type_of(rhs_id);
        let result_ty = self.binop_type(op, lhs_ty, rhs_ty, span);

        self.hir.add_expr(
            ExprKind::BinOp {
                op,
                lhs: lhs_id,
                rhs: rhs_id,
            },
            result_ty,
            span,
        )
    }

    fn lower_block(&mut self, stmts: &[StmtAst], span: subl_ir::Span) -> ExprId {
        let saved = self.locals.clone();
        let mut lowered = Vec::new();
        let mut value = None;
        let len = stmts.len();

        for (index, stmt) in stmts.iter().enumerate() {
            let last = index + 1 == len;
            match stmt {
                StmtAst::Var(decl) => {
                    let id = self.lower_var_decl(decl);
                    lowered.push(id);
                }
                StmtAst::Expr(expr) => {
                    let id = self.expr(expr);
                    if last {
                        value = Some(id);
                    } else {
                        lowered.push(id);
                    }
                }
            }
        }

        let ty = match value {
            Some(value) => self.type_of(value),
            None => self.null_ty,
        };
        self.locals = saved;
        self.hir.add_expr(
            ExprKind::Block {
                stmts: lowered,
                value,
            },
            ty,
            span,
        )
    }

    fn lower_var_decl(&mut self, decl: &VarDeclAst) -> ExprId {
        let value = self.expr(&decl.value);
        let value_ty = self.type_of(value);
        let ty = match &decl.ty {
            Some(annotation) => {
                let expected = resolve_type(self.types, self.type_names, annotation, self.diags);
                self.expect_ty(value_ty, expected, decl.span, "`var` 的类型注解不匹配");
                expected
            }
            None => value_ty,
        };
        self.locals.insert(decl.name.clone(), ty);
        self.hir.add_expr(
            ExprKind::VarDecl {
                name: decl.name.clone(),
                value,
            },
            ty,
            decl.span,
        )
    }

    fn lower_when(&mut self, scrutinee: &ExprAst, arms: &[ArmAst], span: subl_ir::Span) -> ExprId {
        let scrutinee_id = self.expr(scrutinee);
        let scrutinee_ty = self.type_of(scrutinee_id);

        let union_members = self
            .types
            .union_of_type(scrutinee_ty)
            .map(|union| union.members.clone());
        let scrutinee_struct = self.types.struct_of_type(scrutinee_ty).map(|def| def.id);

        let mut covered: BTreeSet<DefId> = BTreeSet::new();
        let mut has_wild = false;
        let mut lowered = Vec::new();
        let mut result_ty: Option<TypeId> = None;

        for arm in arms {
            let saved = self.locals.clone();
            let pattern = self.lower_pattern(
                &arm.pattern,
                scrutinee_ty,
                &mut covered,
                &mut has_wild,
                arm.span,
            );
            let body = self.expr(&arm.body);
            let body_ty = self.type_of(body);

            result_ty = Some(match result_ty {
                None => body_ty,
                Some(previous) => match unify(self.types, previous, body_ty) {
                    Some(ty) => ty,
                    None => {
                        self.diags.push(
                            Diagnostic::error("E-TYPE-MISMATCH", "`when` 分支的返回类型不一致")
                                .with_span(arm.span),
                        );
                        previous
                    }
                },
            });

            self.locals = saved;
            lowered.push(Arm {
                pattern,
                body,
                span: arm.span,
            });
        }

        if !has_wild {
            let exhaustive = match &union_members {
                Some(members) => members.iter().all(|member| covered.contains(member)),
                None => scrutinee_struct
                    .map(|def| covered.contains(&def))
                    .unwrap_or(false),
            };
            if !exhaustive {
                self.diags.push(
                    Diagnostic::error("E-NOT-EXHAUSTIVE", "`when` 没有覆盖所有可能分支")
                        .with_span(span),
                );
            }
        }

        let ty = result_ty.unwrap_or(self.null_ty);
        self.hir.add_expr(
            ExprKind::When {
                scrutinee: scrutinee_id,
                arms: lowered,
            },
            ty,
            span,
        )
    }

    fn lower_pattern(
        &mut self,
        pattern: &PatternAst,
        scrutinee_ty: TypeId,
        covered: &mut BTreeSet<DefId>,
        has_wild: &mut bool,
        span: subl_ir::Span,
    ) -> Pattern {
        match pattern {
            PatternAst::Wild => {
                *has_wild = true;
                Pattern::Wild
            }
            PatternAst::Name(name) => {
                if let Some(info) = self.structs.get(name).cloned() {
                    if !info.fields.is_empty() {
                        self.diags.push(
                            Diagnostic::error(
                                "E-PATTERN-ARITY",
                                format!("构造子 `{name}` 需要解构字段"),
                            )
                            .with_span(span),
                        );
                    }
                    self.check_pattern_member(info.def, scrutinee_ty);
                    covered.insert(info.def);
                    Pattern::Ctor(info.def)
                } else {
                    *has_wild = true;
                    self.locals.insert(name.clone(), scrutinee_ty);
                    Pattern::Bind(name.clone())
                }
            }
            PatternAst::Is { name, bindings } => {
                let Some(info) = self.structs.get(name).cloned() else {
                    self.diags.push(Diagnostic::error(
                        "E-TYPE-UNKNOWN",
                        format!("未知构造子 `{name}`"),
                    ));
                    return Pattern::Wild;
                };

                if bindings.len() != info.fields.len() {
                    self.diags.push(Diagnostic::error(
                        "E-PATTERN-ARITY",
                        format!(
                            "`{name}` 有 {} 个字段，模式绑定了 {} 个",
                            info.fields.len(),
                            bindings.len()
                        ),
                    ));
                }

                let mut lowered = Vec::new();
                for (binding, field) in bindings.iter().zip(info.fields.iter()) {
                    self.locals.insert(binding.clone(), field.ty);
                    lowered.push(Binding {
                        name: binding.clone(),
                        ty: field.ty,
                    });
                }

                self.check_pattern_member(info.def, scrutinee_ty);
                covered.insert(info.def);
                Pattern::Is {
                    def: info.def,
                    bindings: lowered,
                }
            }
            PatternAst::Nat(value) => {
                if !is_numeric(self.types, scrutinee_ty) {
                    self.diags.push(
                        Diagnostic::error("E-PATTERN-TYPE", "数值模式只能匹配数值类型")
                            .with_span(span),
                    );
                }
                Pattern::LitNat(*value)
            }
            PatternAst::Str(value) => {
                if scrutinee_ty != self.str_ty {
                    self.diags.push(
                        Diagnostic::error("E-PATTERN-TYPE", "字符串模式只能匹配 `Str`")
                            .with_span(span),
                    );
                }
                Pattern::LitStr(value.clone())
            }
            PatternAst::Bool(value) => {
                if scrutinee_ty != self.bool_ty {
                    self.diags.push(
                        Diagnostic::error("E-PATTERN-TYPE", "布尔模式只能匹配 `Bool`")
                            .with_span(span),
                    );
                }
                Pattern::LitBool(*value)
            }
        }
    }

    fn check_pattern_member(&mut self, def: DefId, scrutinee_ty: TypeId) {
        let Some(member_ty) = self.types.type_of_def(def) else {
            return;
        };
        if scrutinee_ty != member_ty && !is_subtype(self.types, member_ty, scrutinee_ty) {
            self.diags.push(Diagnostic::error(
                "E-PATTERN-TYPE",
                "该构造子不属于被匹配的类型",
            ));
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

    if let Type::Named { def, .. } = types.get(expected) {
        if let Some(union) = types.union_def(*def) {
            return union.members.iter().any(|member| {
                let Some(member_ty) = types.type_of_def(*member) else {
                    return false;
                };
                actual == member_ty || is_subtype(types, actual, member_ty)
            });
        }
    }

    if let Type::Named {
        def: actual_def, ..
    } = types.get(actual)
    {
        if let Some(actual_union) = types.union_def(*actual_def) {
            if let Type::Named {
                def: expected_def, ..
            } = types.get(expected)
            {
                if let Some(expected_union) = types.union_def(*expected_def) {
                    return actual_union.members.iter().all(|member| {
                        let Some(member_ty) = types.type_of_def(*member) else {
                            return false;
                        };
                        expected_union.members.iter().any(|other| {
                            let Some(other_ty) = types.type_of_def(*other) else {
                                return false;
                            };
                            member_ty == other_ty || is_subtype(types, member_ty, other_ty)
                        })
                    });
                }
            }
        }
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

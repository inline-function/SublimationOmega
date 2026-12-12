use std::collections::{BTreeMap, BTreeSet};

use subl_ir::{
    BinOp, Callee, Def, DefId, Diagnostic, ExprId, ExprKind, FunDef, Hir, MethodResolution, Param,
    Pattern, Prim, Term, Type, TypeId, TypeTable,
};

/// Structural-recursion termination checker.
///
/// The rule is deliberately small:
/// - every recursive call (self or mutual) must have a structurally smaller
///   argument than the corresponding parameter of the caller,
/// - calls through function parameters are ignored (they are not recursion).
pub fn check(
    hir: &Hir,
    types: &TypeTable,
    diags: &mut Vec<Diagnostic>,
    diverges: &BTreeSet<String>,
) {
    let defs: Vec<&FunDef> = hir
        .defs
        .iter()
        .map(|def| {
            let Def::Fun(fun) = def;
            fun
        })
        .collect();

    let mut def_index: BTreeMap<DefId, usize> = BTreeMap::new();
    for (index, fun) in defs.iter().enumerate() {
        def_index.insert(fun.id, index);
    }

    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); defs.len()];
    for (index, fun) in defs.iter().enumerate() {
        collect_edges(fun.body, hir, &def_index, None, &mut adj[index]);
    }

    // `@diverges`: the function may loop (pure recursion stays structural). A
    // pure function calling a diverging one is no longer total, so it must be
    // marked too.
    for (index, fun) in defs.iter().enumerate() {
        if diverges.contains(&fun.name) {
            continue;
        }
        for target in &adj[index] {
            let callee = defs[*target].name.as_str();
            if diverges.contains(callee) {
                diags.push(
                    Diagnostic::error(
                        "E-DIVERGES-CALLED-FROM-PURE",
                        format!("纯函数 `{}` 调用了 @diverges 函数 `{callee}`", fun.name),
                    )
                    .with_span(fun.span)
                    .note("请给调用方也加 `@diverges`，或把循环移到 IO 层。"),
                );
            }
        }
    }

    let sccs = tarjan(&adj);
    let def_map: BTreeMap<DefId, &FunDef> = defs.iter().map(|fun| (fun.id, *fun)).collect();
    let mut checker = Checker {
        hir,
        types,
        diags,
        defs: def_map,
    };

    for scc in sccs {
        if scc
            .iter()
            .any(|index| diverges.contains(&defs[*index].name))
        {
            continue;
        }
        let group: BTreeSet<DefId> = scc.iter().map(|index| defs[*index].id).collect();
        for index in &scc {
            checker.analyze(defs[*index], &group);
        }
    }
}

struct Checker<'a> {
    hir: &'a Hir,
    types: &'a TypeTable,
    diags: &'a mut Vec<Diagnostic>,
    defs: BTreeMap<DefId, &'a FunDef>,
}

#[derive(Clone, Copy)]
enum Target<'a> {
    Defs(&'a BTreeSet<DefId>),
    Local(&'a BTreeSet<String>),
}

impl<'a> Checker<'a> {
    fn analyze(&mut self, fun: &FunDef, group: &BTreeSet<DefId>) {
        let param_count = fun
            .params
            .iter()
            .take_while(|param| !matches!(self.types.get(param.ty), Type::Dict(_)))
            .count();
        let mut smaller: Vec<BTreeSet<Term>> = vec![BTreeSet::new(); param_count];
        self.walk(
            fun.body,
            &mut smaller,
            Target::Defs(group),
            &fun.params[..param_count],
        );
    }

    /// Accept a decrease either positionally or by the callee/caller parameter
    /// name. The name-based rule is what lets mutually recursive helpers move a
    /// `fuel` parameter to a different position (for example `eval` and
    /// `evalAdd`).
    fn check_decreasing(
        &self,
        callee: DefId,
        actuals: &[ExprId],
        smaller: &[BTreeSet<Term>],
        params: &[Param],
    ) -> Result<(), String> {
        let terms: Vec<Option<Term>> = actuals
            .iter()
            .map(|id| hir_term(self.hir, self.hir.expr(*id)))
            .collect();

        for (index, term) in terms.iter().enumerate() {
            if let (Some(term), Some(set)) = (term, smaller.get(index)) {
                if term_is_smaller(term, set) {
                    return Ok(());
                }
            }
        }

        if let Some(callee_fun) = self.defs.get(&callee) {
            for (index, callee_param) in callee_fun.params.iter().enumerate() {
                let Some(Some(term)) = terms.get(index) else {
                    continue;
                };
                for (caller_index, caller_param) in params.iter().enumerate() {
                    if caller_param.name == callee_param.name && caller_param.ty == callee_param.ty
                    {
                        if let Some(set) = smaller.get(caller_index) {
                            if term_is_smaller(term, set) {
                                return Ok(());
                            }
                        }
                    }
                }
            }
        }

        let callee_name = self
            .defs
            .get(&callee)
            .map(|fun| fun.name.clone())
            .unwrap_or_else(|| format!("def{}", callee.0));
        let actual_text = terms
            .iter()
            .map(|term| {
                term.as_ref()
                    .map(term_text)
                    .unwrap_or_else(|| "<expr>".to_string())
            })
            .collect::<Vec<_>>()
            .join(", ");
        let callee_params = self
            .defs
            .get(&callee)
            .map(|fun| {
                fun.params
                    .iter()
                    .map(|param| param.name.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        let shrinking = params
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                smaller
                    .get(*index)
                    .map(|set| !set.is_empty())
                    .unwrap_or(false)
            })
            .map(|(_, param)| param.name.clone())
            .collect::<Vec<_>>()
            .join(", ");
        Err(format!(
            "调用 `{callee_name}({actual_text})`；被调用者形参 [{callee_params}]；调用者当前可递减参数 [{shrinking}]"
        ))
    }

    fn walk(
        &mut self,
        id: ExprId,
        smaller: &mut [BTreeSet<Term>],
        target: Target<'_>,
        params: &[subl_ir::Param],
    ) {
        let kind = self.hir.expr(id).kind.clone();
        match kind {
            ExprKind::Call { callee, args } => {
                if let (Target::Defs(group), Callee::Def(def)) = (target, &callee) {
                    if group.contains(def) {
                        if let Err(detail) = self.check_decreasing(*def, &args, smaller, params) {
                            let message = if group.len() > 1 {
                                format!("递归调用没有在结构上递减的实参（互递归）：{detail}")
                            } else {
                                format!("递归调用没有在结构上递减的实参：{detail}")
                            };
                            self.diags.push(
                                Diagnostic::error("E-NOT-TERMINATING", message)
                                    .with_span(self.hir.expr(id).span),
                            );
                        }
                    }
                }
                for arg in args {
                    self.walk(arg, smaller, target, params);
                }
            }
            ExprKind::MethodCall {
                receiver,
                args,
                resolution,
                ..
            } => {
                if let (Target::Defs(group), MethodResolution::Extension(def)) =
                    (target, &resolution)
                {
                    if group.contains(def) {
                        let mut actuals = vec![receiver];
                        actuals.extend(args.iter().copied());
                        if let Err(detail) = self.check_decreasing(*def, &actuals, smaller, params)
                        {
                            let message =
                                format!("扩展函数递归调用没有在结构上递减的实参：{detail}");
                            self.diags.push(
                                Diagnostic::error("E-NOT-TERMINATING", message)
                                    .with_span(self.hir.expr(id).span),
                            );
                        }
                    }
                }
                self.walk(receiver, smaller, target, params);
                for arg in args {
                    self.walk(arg, smaller, target, params);
                }
            }
            ExprKind::Apply { func, args } => {
                if let Target::Local(names) = target {
                    if let ExprKind::Var(callee) = &self.hir.expr(func).kind {
                        if names.contains(callee) && !has_decreasing_arg(&args, smaller, self.hir) {
                            let actual_text = args
                                .iter()
                                .map(|arg| {
                                    hir_term(self.hir, self.hir.expr(*arg))
                                        .as_ref()
                                        .map(term_text)
                                        .unwrap_or_else(|| "<expr>".to_string())
                                })
                                .collect::<Vec<_>>()
                                .join(", ");
                            let shrinking = params
                                .iter()
                                .enumerate()
                                .filter(|(index, _)| {
                                    smaller
                                        .get(*index)
                                        .map(|set| !set.is_empty())
                                        .unwrap_or(false)
                                })
                                .map(|(_, param)| param.name.clone())
                                .collect::<Vec<_>>()
                                .join(", ");
                            let prefix = if names.len() > 1 {
                                "局部互递归调用"
                            } else {
                                "局部递归调用"
                            };
                            let message = format!(
                                "{prefix} `{callee}({actual_text})` 没有在结构上递减的实参；调用者当前可递减参数 [{shrinking}]"
                            );
                            self.diags.push(
                                Diagnostic::error("E-NOT-TERMINATING", message)
                                    .with_span(self.hir.expr(id).span),
                            );
                        }
                    }
                }
                self.walk(func, smaller, target, params);
                for arg in args {
                    self.walk(arg, smaller, target, params);
                }
            }
            ExprKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.walk(cond, smaller, target, params);
                let mut then_smaller = smaller.to_vec();
                augment_condition(cond, true, &mut then_smaller, params, self.hir, self.types);
                self.walk(then_branch, &mut then_smaller, target, params);

                if let Some(branch) = else_branch {
                    let mut else_smaller = smaller.to_vec();
                    augment_condition(cond, false, &mut else_smaller, params, self.hir, self.types);
                    self.walk(branch, &mut else_smaller, target, params);
                }
            }
            ExprKind::When { scrutinee, arms } => {
                self.walk(scrutinee, smaller, target, params);
                for arm in arms {
                    let mut arm_smaller = smaller.to_vec();
                    augment_pattern(scrutinee, &arm.pattern, &mut arm_smaller, params, self.hir);
                    if let Some(guard) = arm.guard {
                        self.walk(guard, &mut arm_smaller, target, params);
                    }
                    self.walk(arm.body, &mut arm_smaller, target, params);
                }
            }
            ExprKind::Block { stmts, value } => {
                let mut local_defs: Vec<(String, Vec<subl_ir::Param>, ExprId)> = Vec::new();
                for stmt in &stmts {
                    let var = match &self.hir.expr(*stmt).kind {
                        ExprKind::VarDecl { name, value } => Some((name.clone(), *value)),
                        _ => None,
                    };
                    if let Some((name, value)) = var {
                        self.walk(value, smaller, target, params);
                        if let Some(term) = hir_term(self.hir, self.hir.expr(value)) {
                            for set in smaller.iter_mut() {
                                if set.contains(&term) {
                                    set.insert(Term::Var(name.clone()));
                                }
                            }
                        }
                        if let ExprKind::Lambda {
                            params: local_params,
                            body,
                        } = &self.hir.expr(value).kind
                        {
                            local_defs.push((name, local_params.clone(), *body));
                        }
                    } else {
                        self.walk(*stmt, smaller, target, params);
                    }
                }
                if let Some(value) = value {
                    self.walk(value, smaller, target, params);
                }

                if !local_defs.is_empty() {
                    let local_index: BTreeMap<String, usize> = local_defs
                        .iter()
                        .enumerate()
                        .map(|(index, (name, _, _))| (name.clone(), index))
                        .collect();
                    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); local_defs.len()];
                    for (index, (_, _, body)) in local_defs.iter().enumerate() {
                        collect_edges(
                            *body,
                            self.hir,
                            &BTreeMap::new(),
                            Some(&local_index),
                            &mut adj[index],
                        );
                        adj[index].sort_unstable();
                        adj[index].dedup();
                    }
                    for scc in tarjan(&adj) {
                        let group: BTreeSet<String> = scc
                            .iter()
                            .map(|index| local_defs[*index].0.clone())
                            .collect();
                        for index in scc {
                            let (_, local_params, body) = &local_defs[index];
                            let mut local_smaller = vec![BTreeSet::new(); local_params.len()];
                            self.walk(
                                *body,
                                &mut local_smaller,
                                Target::Local(&group),
                                local_params,
                            );
                        }
                    }
                }
            }
            ExprKind::ProofIf {
                then_branch,
                else_branch,
                ..
            } => {
                self.walk(then_branch, smaller, target, params);
                if let Some(branch) = else_branch {
                    self.walk(branch, smaller, target, params);
                }
            }
            ExprKind::ProofWhen { arms, .. } => {
                for (_, body) in arms {
                    self.walk(body, smaller, target, params);
                }
            }
            ExprKind::With {
                receiver,
                body,
                returns_receiver: _,
            } => {
                self.walk(receiver, smaller, target, params);
                let mut body_smaller = smaller.to_vec();
                if let Some(term) = hir_term(self.hir, self.hir.expr(receiver)) {
                    for set in body_smaller.iter_mut() {
                        if set.contains(&term) {
                            set.insert(Term::Var("self".to_string()));
                        }
                    }
                }
                self.walk(body, &mut body_smaller, target, params);
            }
            ExprKind::Lambda { body, .. } => {
                self.walk(body, smaller, target, params);
            }
            ExprKind::BinOp { lhs, rhs, .. } => {
                self.walk(lhs, smaller, target, params);
                self.walk(rhs, smaller, target, params);
            }
            ExprKind::Struct { args, .. } => {
                for arg in args {
                    self.walk(arg, smaller, target, params);
                }
            }
            ExprKind::Tuple(items) => {
                for item in items {
                    self.walk(item, smaller, target, params);
                }
            }
            ExprKind::TupleIndex { value, .. } => {
                self.walk(value, smaller, target, params);
            }
            ExprKind::IsType { value, .. } => {
                self.walk(value, smaller, target, params);
            }
            ExprKind::Field { receiver, .. } => {
                self.walk(receiver, smaller, target, params);
            }
            ExprKind::Then { first, rest } => {
                self.walk(first, smaller, target, params);
                self.walk(rest, smaller, target, params);
            }
            ExprKind::Pure { value } | ExprKind::ToTrait { value, .. } => {
                self.walk(value, smaller, target, params);
            }
            ExprKind::TraitDict { value } => {
                self.walk(value, smaller, target, params);
            }
            ExprKind::Bind { action, rest, .. } => {
                self.walk(action, smaller, target, params);
                self.walk(rest, smaller, target, params);
            }
            ExprKind::Inst { value } => {
                self.walk(value, smaller, target, params);
            }
            ExprKind::DictCall { args, .. } => {
                for arg in args {
                    self.walk(arg, smaller, target, params);
                }
            }
            ExprKind::DictLit { .. }
            | ExprKind::Axiom { .. }
            | ExprKind::Prove { .. }
            | ExprKind::Assert { .. }
            | ExprKind::Strategy { .. }
            | ExprKind::FunRef { .. }
            | ExprKind::VarDecl { .. }
            | ExprKind::Str(_)
            | ExprKind::Nat(_)
            | ExprKind::Rat(_)
            | ExprKind::Bool(_)
            | ExprKind::Null
            | ExprKind::Var(_) => {}
        }
    }
}

fn has_decreasing_arg(actuals: &[ExprId], smaller: &[BTreeSet<Term>], hir: &Hir) -> bool {
    smaller.iter().enumerate().any(|(index, set)| {
        actuals
            .get(index)
            .and_then(|id| hir_term(hir, hir.expr(*id)))
            .is_some_and(|term| term_is_smaller(&term, set))
    })
}

/// A structural subterm of a known-smaller term is also smaller. Constructor
/// fields become `Field` terms, so `n.next` counts when `n` is smaller.
fn term_is_smaller(term: &Term, smaller: &BTreeSet<Term>) -> bool {
    if smaller.contains(term) {
        return true;
    }
    if let Term::Field { receiver, .. } = term {
        return term_is_smaller(receiver, smaller);
    }
    false
}

fn term_text(term: &Term) -> String {
    match term {
        Term::Var(name) => name.clone(),
        Term::Nat(value) => value.to_string(),
        Term::Sub(lhs, rhs) => format!("{} - {}", term_text(lhs), term_text(rhs)),
        Term::Add(lhs, rhs) => format!("{} + {}", term_text(lhs), term_text(rhs)),
        Term::Field { receiver, name } => format!("{}.{}", term_text(receiver), name),
        _ => format!("{term:?}"),
    }
}

fn augment_condition(
    cond: ExprId,
    then_branch: bool,
    smaller: &mut [BTreeSet<Term>],
    params: &[subl_ir::Param],
    hir: &Hir,
    types: &TypeTable,
) {
    let ExprKind::BinOp { op, lhs, rhs } = &hir.expr(cond).kind else {
        return;
    };

    let Some((name, constant, flipped)) = var_and_constant(hir.expr(*lhs), hir.expr(*rhs)) else {
        return;
    };
    let op = if flipped { flip_binop(*op) } else { *op };

    let count = match (op, then_branch) {
        (BinOp::Eq, false) if constant == 0 => 1,
        (BinOp::Ne, true) if constant == 0 => 1,
        (BinOp::Gt, true) => constant + 1,
        (BinOp::Ge, true) => constant,
        (BinOp::Lt, false) => constant,
        (BinOp::Le, false) => constant + 1,
        _ => 0,
    };

    if count > 0 {
        add_predecessors(&name, count, smaller, params, types);
    }
}

fn var_and_constant(lhs: &subl_ir::Expr, rhs: &subl_ir::Expr) -> Option<(String, u64, bool)> {
    match (&lhs.kind, &rhs.kind) {
        (ExprKind::Var(name), ExprKind::Nat(value)) => Some((name.clone(), *value, false)),
        (ExprKind::Nat(value), ExprKind::Var(name)) => Some((name.clone(), *value, true)),
        _ => None,
    }
}

fn flip_binop(op: BinOp) -> BinOp {
    match op {
        BinOp::Lt => BinOp::Gt,
        BinOp::Le => BinOp::Ge,
        BinOp::Gt => BinOp::Lt,
        BinOp::Ge => BinOp::Le,
        other => other,
    }
}

fn add_predecessors(
    name: &str,
    count: u64,
    smaller: &mut [BTreeSet<Term>],
    params: &[subl_ir::Param],
    types: &TypeTable,
) {
    let targets: Vec<usize> = (0..smaller.len())
        .filter(|index| {
            params
                .get(*index)
                .is_some_and(|param| param.name == name && is_numeric(types, param.ty))
                || smaller[*index].contains(&Term::Var(name.to_string()))
        })
        .collect();

    if targets.is_empty() {
        return;
    }

    for distance in 1..=count.min(64) {
        let term = Term::Sub(
            Box::new(Term::Var(name.to_string())),
            Box::new(Term::Nat(distance)),
        );
        for index in &targets {
            smaller[*index].insert(term.clone());
        }
    }
}

fn augment_pattern(
    scrutinee: ExprId,
    pattern: &Pattern,
    smaller: &mut [BTreeSet<Term>],
    params: &[subl_ir::Param],
    hir: &Hir,
) {
    let Some(Term::Var(name)) = hir_term(hir, hir.expr(scrutinee)) else {
        return;
    };

    let targets: Vec<usize> = (0..smaller.len())
        .filter(|index| {
            params.get(*index).is_some_and(|param| param.name == name)
                || smaller[*index].contains(&Term::Var(name.clone()))
        })
        .collect();

    if targets.is_empty() {
        return;
    }

    match pattern {
        Pattern::Is { bindings, .. } => {
            for binding in bindings {
                for index in &targets {
                    smaller[*index].insert(Term::Var(binding.name.clone()));
                }
            }
        }
        Pattern::Bind(binding) => {
            // A binding without a constructor does not imply a smaller value.
            let _ = binding;
        }
        _ => {}
    }
}

fn is_numeric(types: &TypeTable, ty: TypeId) -> bool {
    matches!(
        types.get(ty),
        Type::Prim(Prim::Nat) | Type::Prim(Prim::Int) | Type::Prim(Prim::Rat)
    )
}

fn hir_term(hir: &Hir, expr: &subl_ir::Expr) -> Option<Term> {
    match &expr.kind {
        ExprKind::Nat(value) => Some(Term::Nat(*value)),
        ExprKind::Var(name) => Some(Term::Var(name.clone())),
        ExprKind::BinOp { op, lhs, rhs } => {
            let lhs = hir_term(hir, hir.expr(*lhs))?;
            let rhs = hir_term(hir, hir.expr(*rhs))?;
            Some(match op {
                BinOp::Add => Term::Add(Box::new(lhs), Box::new(rhs)),
                BinOp::Sub => Term::Sub(Box::new(lhs), Box::new(rhs)),
                BinOp::Mul => Term::Mul(Box::new(lhs), Box::new(rhs)),
                BinOp::Div => Term::Div(Box::new(lhs), Box::new(rhs)),
                BinOp::Mod => Term::Sub(
                    Box::new(lhs.clone()),
                    Box::new(Term::Mul(
                        Box::new(Term::Div(Box::new(lhs), Box::new(rhs.clone()))),
                        Box::new(rhs),
                    )),
                ),
                _ => return None,
            })
        }
        ExprKind::Field { receiver, name } => Some(Term::Field {
            receiver: Box::new(hir_term(hir, hir.expr(*receiver))?),
            name: name.clone(),
        }),
        _ => None,
    }
}

fn collect_edges(
    id: ExprId,
    hir: &Hir,
    def_index: &BTreeMap<DefId, usize>,
    local_index: Option<&BTreeMap<String, usize>>,
    out: &mut Vec<usize>,
) {
    let kind = hir.expr(id).kind.clone();
    match kind {
        ExprKind::Call { callee, args } => {
            if let Callee::Def(def) = callee {
                if let Some(index) = def_index.get(&def) {
                    out.push(*index);
                }
            }
            for arg in args {
                collect_edges(arg, hir, def_index, local_index, out);
            }
        }
        ExprKind::MethodCall {
            receiver,
            args,
            resolution,
            ..
        } => {
            if let MethodResolution::Extension(def) = resolution {
                if let Some(index) = def_index.get(&def) {
                    out.push(*index);
                }
            }
            collect_edges(receiver, hir, def_index, local_index, out);
            for arg in args {
                collect_edges(arg, hir, def_index, local_index, out);
            }
        }
        ExprKind::Apply { func, args } => {
            if let Some(local_index) = local_index {
                if let ExprKind::Var(name) = &hir.expr(func).kind {
                    if let Some(index) = local_index.get(name) {
                        out.push(*index);
                    }
                }
            }
            collect_edges(func, hir, def_index, local_index, out);
            for arg in args {
                collect_edges(arg, hir, def_index, local_index, out);
            }
        }
        ExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_edges(cond, hir, def_index, local_index, out);
            collect_edges(then_branch, hir, def_index, local_index, out);
            if let Some(branch) = else_branch {
                collect_edges(branch, hir, def_index, local_index, out);
            }
        }
        ExprKind::When { scrutinee, arms } => {
            collect_edges(scrutinee, hir, def_index, local_index, out);
            for arm in arms {
                if let Some(guard) = arm.guard {
                    collect_edges(guard, hir, def_index, local_index, out);
                }
                collect_edges(arm.body, hir, def_index, local_index, out);
            }
        }
        ExprKind::Block { stmts, value } => {
            for stmt in stmts {
                collect_edges(stmt, hir, def_index, local_index, out);
            }
            if let Some(value) = value {
                collect_edges(value, hir, def_index, local_index, out);
            }
        }
        ExprKind::With { receiver, body, .. } => {
            collect_edges(receiver, hir, def_index, local_index, out);
            collect_edges(body, hir, def_index, local_index, out);
        }
        ExprKind::Lambda { body, .. } => collect_edges(body, hir, def_index, local_index, out),
        ExprKind::BinOp { lhs, rhs, .. } => {
            collect_edges(lhs, hir, def_index, local_index, out);
            collect_edges(rhs, hir, def_index, local_index, out);
        }
        ExprKind::Struct { args, .. } => {
            for arg in args {
                collect_edges(arg, hir, def_index, local_index, out);
            }
        }
        ExprKind::Tuple(items) => {
            for item in items {
                collect_edges(item, hir, def_index, local_index, out);
            }
        }
        ExprKind::TupleIndex { value, .. } | ExprKind::IsType { value, .. } => {
            collect_edges(value, hir, def_index, local_index, out)
        }
        ExprKind::VarDecl { value, .. } => collect_edges(value, hir, def_index, local_index, out),
        ExprKind::Field { receiver, .. } => {
            collect_edges(receiver, hir, def_index, local_index, out)
        }
        ExprKind::Then { first, rest } => {
            collect_edges(first, hir, def_index, local_index, out);
            collect_edges(rest, hir, def_index, local_index, out);
        }
        ExprKind::Pure { value } | ExprKind::ToTrait { value, .. } => {
            collect_edges(value, hir, def_index, local_index, out);
        }
        ExprKind::TraitDict { value } => {
            collect_edges(value, hir, def_index, local_index, out);
        }
        ExprKind::Bind { action, rest, .. } => {
            collect_edges(action, hir, def_index, local_index, out);
            collect_edges(rest, hir, def_index, local_index, out);
        }
        ExprKind::Inst { value } => collect_edges(value, hir, def_index, local_index, out),
        ExprKind::DictCall { args, .. } => {
            for arg in args {
                collect_edges(arg, hir, def_index, local_index, out);
            }
        }
        _ => {}
    }
}

fn tarjan(adj: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let mut index = vec![None; adj.len()];
    let mut low = vec![0usize; adj.len()];
    let mut on_stack = vec![false; adj.len()];
    let mut stack = Vec::new();
    let mut next = 0usize;
    let mut out = Vec::new();

    for node in 0..adj.len() {
        if index[node].is_none() {
            strongconnect(
                node,
                adj,
                &mut index,
                &mut low,
                &mut on_stack,
                &mut stack,
                &mut next,
                &mut out,
            );
        }
    }

    out
}

#[allow(clippy::too_many_arguments)]
fn strongconnect(
    node: usize,
    adj: &[Vec<usize>],
    index: &mut [Option<usize>],
    low: &mut [usize],
    on_stack: &mut [bool],
    stack: &mut Vec<usize>,
    next: &mut usize,
    out: &mut Vec<Vec<usize>>,
) {
    index[node] = Some(*next);
    low[node] = *next;
    *next += 1;
    stack.push(node);
    on_stack[node] = true;

    for &neighbor in &adj[node] {
        if index[neighbor].is_none() {
            strongconnect(neighbor, adj, index, low, on_stack, stack, next, out);
            low[node] = low[node].min(low[neighbor]);
        } else if on_stack[neighbor] {
            low[node] = low[node].min(index[neighbor].unwrap());
        }
    }

    if low[node] == index[node].unwrap() {
        let mut scc = Vec::new();
        loop {
            let member = stack.pop().unwrap();
            on_stack[member] = false;
            scc.push(member);
            if member == node {
                break;
            }
        }
        out.push(scc);
    }
}

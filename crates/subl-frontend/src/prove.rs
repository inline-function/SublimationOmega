use std::collections::{BTreeMap, BTreeSet};

use subl_ir::{
    FarkasSource, FarkasTerm, MatchArm, Prim, Prop, PropKind, RelOp, Term, TermPattern, Type,
    TypeId, TypeTable,
};

use crate::lower::is_subtype;

/// Structural equality that ignores source spans. `PropKind` contains nested
/// `Prop` values whose spans differ between the declaration and its use.
pub fn prop_eq_ignore_span(left: &Prop, right: &Prop) -> bool {
    match (&left.kind, &right.kind) {
        (PropKind::Atom(a), PropKind::Atom(b)) => a == b,
        (PropKind::True, PropKind::True) | (PropKind::False, PropKind::False) => true,
        (
            PropKind::Rel {
                op: left_op,
                lhs: left_lhs,
                rhs: left_rhs,
            },
            PropKind::Rel {
                op: right_op,
                lhs: right_lhs,
                rhs: right_rhs,
            },
        ) => left_op == right_op && left_lhs == right_lhs && left_rhs == right_rhs,
        (
            PropKind::TypeOf {
                term: left_term,
                ty: left_ty,
            },
            PropKind::TypeOf {
                term: right_term,
                ty: right_ty,
            },
        ) => left_term == right_term && left_ty == right_ty,
        (PropKind::And(left_a, left_b), PropKind::And(right_a, right_b))
        | (PropKind::Or(left_a, left_b), PropKind::Or(right_a, right_b))
        | (PropKind::Implies(left_a, left_b), PropKind::Implies(right_a, right_b))
        | (PropKind::Iff(left_a, left_b), PropKind::Iff(right_a, right_b)) => {
            prop_eq_ignore_span(left_a, right_a) && prop_eq_ignore_span(left_b, right_b)
        }
        (PropKind::Not(left), PropKind::Not(right)) => prop_eq_ignore_span(left, right),
        (
            PropKind::Companion {
                name: left_name,
                type_args: left_types,
                args: left_args,
            },
            PropKind::Companion {
                name: right_name,
                type_args: right_types,
                args: right_args,
            },
        ) => left_name == right_name && left_types == right_types && left_args == right_args,
        (
            PropKind::Custom {
                name: left_name,
                args: left_args,
            },
            PropKind::Custom {
                name: right_name,
                args: right_args,
            },
        ) => left_name == right_name && left_args == right_args,
        (
            PropKind::Forall {
                name: left_name,
                ty: left_ty,
                body: left_body,
            },
            PropKind::Forall {
                name: right_name,
                ty: right_ty,
                body: right_body,
            },
        )
        | (
            PropKind::Exists {
                name: left_name,
                ty: left_ty,
                body: left_body,
            },
            PropKind::Exists {
                name: right_name,
                ty: right_ty,
                body: right_body,
            },
        ) => {
            left_name == right_name
                && left_ty == right_ty
                && prop_eq_ignore_span(left_body, right_body)
        }
        (
            PropKind::ForallProp {
                name: left_name,
                body: left_body,
            },
            PropKind::ForallProp {
                name: right_name,
                body: right_body,
            },
        )
        | (
            PropKind::ExistsProp {
                name: left_name,
                body: left_body,
            },
            PropKind::ExistsProp {
                name: right_name,
                body: right_body,
            },
        ) => left_name == right_name && prop_eq_ignore_span(left_body, right_body),
        _ => false,
    }
}

/// Type-aware public entry point. The default path runs the v2 scheduler
/// (forward chaining, backward chaining, resolution). `SUBL_PROVER` selects a
/// single engine or the explicit legacy differential path.
pub fn prove(facts: &[Prop], goal: &Prop, self_term: Option<&Term>, nat_ty: TypeId) -> bool {
    crate::prove2::prove(facts, goal, self_term, nat_ty)
}

/// Type-aware public entry point.
pub fn prove_with_types(
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    match std::env::var("SUBL_PROVER").as_deref() {
        Ok("legacy") => legacy_prove_with_types(types, facts, goal, self_term, nat_ty),
        Ok("resolution") => {
            crate::prove2::prove_resolution_only(types, facts, goal, self_term, nat_ty)
        }
        Ok("forward") => crate::prove2::prove_forward_only(types, facts, goal, self_term, nat_ty),
        Ok("backward") => crate::prove2::prove_backward_only(types, facts, goal, self_term, nat_ty),
        _ => crate::prove2::prove_with_types(types, facts, goal, self_term, nat_ty),
    }
}

/// Legacy type-aware entry point.
pub(crate) fn legacy_prove_with_types(
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    prove_depth(facts, goal, self_term, nat_ty, Some(types), 0)
}

fn prove_depth(
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    types: Option<&TypeTable>,
    depth: usize,
) -> bool {
    if depth > 32 {
        return false;
    }

    if facts.iter().any(|fact| prop_eq_ignore_span(fact, goal)) {
        return true;
    }

    if !matches!(
        goal.kind,
        PropKind::Forall { .. }
            | PropKind::Exists { .. }
            | PropKind::ForallProp { .. }
            | PropKind::ExistsProp { .. }
            | PropKind::Iff(_, _)
    ) && quantified_conclusion_proves(facts, goal, self_term, nat_ty, types, depth + 1)
    {
        return true;
    }

    // A universally quantified implication can be instantiated directly against
    // the goal without adding every instance to the fact set (which explodes).
    if matches!(
        goal.kind,
        PropKind::Custom { .. } | PropKind::Companion { .. }
    ) && forall_implication_proves(facts, goal, self_term, nat_ty, types, depth + 1)
    {
        return true;
    }

    // Modus ponens over implication facts. Companion propositions rely on this:
    // after `f(args)` we add `f<args>` and `f<args> → post`.
    let mut derived = None;
    for fact in facts {
        if let PropKind::Implies(premise, conclusion) = &fact.kind {
            if facts
                .iter()
                .any(|existing| existing.kind == conclusion.kind)
            {
                continue;
            }
            let premise_proven = if matches!(premise.kind, PropKind::Companion { .. }) {
                facts.iter().any(|existing| existing.kind == premise.kind)
            } else {
                facts.iter().any(|existing| existing.kind == premise.kind)
                    || prove_depth(facts, premise, self_term, nat_ty, types, depth + 1)
            };
            if premise_proven {
                derived
                    .get_or_insert_with(|| facts.to_vec())
                    .push((**conclusion).clone());
            }
        }
    }
    if let Some(derived) = derived {
        return prove_depth(&derived, goal, self_term, nat_ty, types, depth + 1);
    }

    let mut expanded = facts.to_vec();
    let mut added = false;
    for fact in facts {
        let mut conjuncts = Vec::new();
        collect_conjuncts(fact, &mut conjuncts);
        for conjunct in conjuncts {
            if !expanded
                .iter()
                .any(|existing| existing.kind == conjunct.kind)
            {
                expanded.push(conjunct);
                added = true;
            }
        }
    }
    if added {
        return prove_depth(&expanded, goal, self_term, nat_ty, types, depth + 1);
    }

    // DNF normalization: turn the goal into a disjunction of conjunctive
    // clauses and prove any one clause. This makes conjunctions under
    // disjunctions (and negated conjunctions) explicit.
    if let Some(clauses) = dnf_clauses(goal) {
        let nontrivial =
            clauses.len() > 1 || clauses.first().is_some_and(|clause| clause.len() > 1);
        if nontrivial
            && clauses.iter().any(|clause| {
                clause
                    .iter()
                    .all(|literal| prove_depth(facts, literal, self_term, nat_ty, types, depth + 1))
            })
        {
            return true;
        }
    }

    // Disjunctive facts are used by case analysis: the goal must hold in both
    // branches. This is a small, sound form of disjunctive LP reasoning.
    for (index, fact) in facts.iter().enumerate() {
        if let PropKind::Or(lhs, rhs) = &fact.kind {
            let mut left = facts.to_vec();
            left[index] = (**lhs).clone();
            let mut right = facts.to_vec();
            right[index] = (**rhs).clone();
            if prove_depth(&left, goal, self_term, nat_ty, types, depth + 1)
                && prove_depth(&right, goal, self_term, nat_ty, types, depth + 1)
            {
                return true;
            }
        }
    }

    match &goal.kind {
        PropKind::True => true,
        PropKind::False => facts_inconsistent(facts, self_term),
        PropKind::Atom(name) => atom_proven(facts, name, self_term, nat_ty, types, depth),
        PropKind::Companion { .. } => facts.iter().any(|fact| fact.kind == goal.kind),
        PropKind::Custom { .. } => facts.iter().any(|fact| fact.kind == goal.kind),
        PropKind::And(lhs, rhs) => {
            prove_depth(facts, lhs, self_term, nat_ty, types, depth + 1)
                && prove_depth(facts, rhs, self_term, nat_ty, types, depth + 1)
        }
        PropKind::Or(lhs, rhs) => {
            prove_depth(facts, lhs, self_term, nat_ty, types, depth + 1)
                || prove_depth(facts, rhs, self_term, nat_ty, types, depth + 1)
        }
        PropKind::Implies(premise, conclusion) => {
            let mut extended = facts.to_vec();
            extended.push((**premise).clone());
            prove_depth(&extended, conclusion, self_term, nat_ty, types, depth + 1)
        }
        PropKind::Iff(lhs, rhs) => {
            let forward = Prop {
                kind: PropKind::Implies(lhs.clone(), rhs.clone()),
                span: goal.span,
            };
            let backward = Prop {
                kind: PropKind::Implies(rhs.clone(), lhs.clone()),
                span: goal.span,
            };
            prove_depth(facts, &forward, self_term, nat_ty, types, depth + 1)
                && prove_depth(facts, &backward, self_term, nat_ty, types, depth + 1)
        }
        PropKind::Not(inner) => prove_not(facts, inner, self_term, nat_ty, types, depth + 1),
        PropKind::Rel { .. } => prove_rel(facts, goal, self_term, nat_ty, types, depth + 1),
        PropKind::TypeOf { .. } => {
            let goal = subst_self(goal, self_term);
            let PropKind::TypeOf {
                term: goal_value,
                ty: goal_ty,
            } = &goal.kind
            else {
                return false;
            };
            let from_facts = facts.iter().any(|fact| {
                let fact = subst_self(fact, self_term);
                match &fact.kind {
                    PropKind::TypeOf {
                        term: fact_value,
                        ty: fact_ty,
                    } if fact_value == goal_value => {
                        fact_ty == goal_ty
                            || types.is_some_and(|table| is_subtype(table, *fact_ty, *goal_ty))
                    }
                    _ => false,
                }
            });
            if from_facts {
                return true;
            }
            let ground = match goal_value {
                Term::Nat(_) => Some(nat_ty),
                Term::Str(_) => types.and_then(|table| table.prim_id(Prim::Str)),
                Term::Bool(_) | Term::Cmp { .. } => {
                    types.and_then(|table| table.prim_id(Prim::Bool))
                }
                Term::Null => types.and_then(|table| table.prim_id(Prim::Null)),
                Term::Rat(_, _) => types.and_then(|table| table.prim_id(Prim::Rat)),
                _ => None,
            };
            let literal_ok = ground.is_some_and(|actual| {
                actual == *goal_ty || types.is_some_and(|table| is_subtype(table, actual, *goal_ty))
            });
            if literal_ok {
                return true;
            }
            let constructor = match goal_value {
                Term::Var(name) => Some(name.as_str()),
                Term::App { func, .. } => match func.as_ref() {
                    Term::Var(name) => Some(name.as_str()),
                    _ => None,
                },
                _ => None,
            };
            if let Some(name) = constructor {
                if let Some(table) = types {
                    if let Some(def) = table
                        .structs
                        .iter()
                        .find(|def| def.name == name && def.type_params.is_empty())
                    {
                        if let Some(constructor_ty) = table.type_of_def(def.id) {
                            if constructor_ty == *goal_ty
                                || is_subtype(table, constructor_ty, *goal_ty)
                            {
                                return true;
                            }
                        }
                    }
                }
            }
            false
        }
        PropKind::Forall { name, ty, body } => {
            if prove_depth(facts, body, self_term, nat_ty, types, depth + 1) {
                return true;
            }
            // Untyped quantifiers express their domain as a leading
            // `(x : T)` premise: `∀ x. (x : T) → P`.
            let (domain, inner) = quantified_domain(body, name).unwrap_or((*ty, body.as_ref()));
            if domain == nat_ty {
                return prove_by_induction(facts, name, inner, self_term, nat_ty, types, depth + 1);
            }
            if let Some(table) = types {
                return prove_by_adt_induction(
                    table,
                    facts,
                    name,
                    domain,
                    inner,
                    self_term,
                    nat_ty,
                    depth + 1,
                );
            }
            false
        }
        PropKind::Exists { name, body, .. } => {
            for witness in witness_candidates(facts, goal, name) {
                let instance = subst_named(body, name, &witness);
                if prove_depth(facts, &instance, self_term, nat_ty, types, depth + 1) {
                    return true;
                }
            }
            false
        }
        PropKind::ForallProp { body, .. } => {
            prove_depth(facts, body, self_term, nat_ty, types, depth + 1)
        }
        PropKind::ExistsProp { name, body } => {
            for witness in witness_candidates(facts, goal, name) {
                let instance = subst_named(body, name, &witness);
                if prove_depth(facts, &instance, self_term, nat_ty, types, depth + 1) {
                    return true;
                }
            }
            false
        }
    }
}

fn collect_conjuncts(prop: &Prop, out: &mut Vec<Prop>) {
    if let PropKind::And(lhs, rhs) = &prop.kind {
        collect_conjuncts(lhs, out);
        collect_conjuncts(rhs, out);
    } else {
        out.push(prop.clone());
    }
}

fn prove_by_induction(
    facts: &[Prop],
    name: &str,
    body: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    types: Option<&TypeTable>,
    depth: usize,
) -> bool {
    let base = subst_named(body, name, &Term::Nat(0));
    if !prove_depth(facts, &base, self_term, nat_ty, types, depth + 1) {
        return false;
    }

    let step = fresh_variable(name, facts, body);
    let hypothesis = subst_named(body, name, &Term::Var(step.clone()));
    let goal = subst_named(
        body,
        name,
        &Term::Add(Box::new(Term::Var(step)), Box::new(Term::Nat(1))),
    );
    let mut extended = facts.to_vec();
    extended.push(hypothesis);
    prove_depth(&extended, &goal, self_term, nat_ty, types, depth + 1)
}

#[allow(clippy::too_many_arguments)]
fn prove_by_adt_induction(
    table: &TypeTable,
    facts: &[Prop],
    name: &str,
    ty: TypeId,
    body: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    depth: usize,
) -> bool {
    let Type::Named { def, .. } = table.get(ty) else {
        return false;
    };
    let Some(union) = table.union_def(*def) else {
        return false;
    };
    if union.members.is_empty() {
        return true;
    }

    for (constructor_index, member) in union.members.iter().enumerate() {
        let Some(constructor_def) = type_head_def_of(table, *member) else {
            return false;
        };
        let Some(constructor) = table.struct_def(constructor_def) else {
            return false;
        };

        let mut case_facts = facts.to_vec();
        let mut args = Vec::new();
        for (field_index, field) in constructor.fields.iter().enumerate() {
            let variable = format!("__ind_{name}_{constructor_index}_{field_index}");
            let term = Term::Var(variable);
            if type_head_def_of(table, field.ty) == Some(*def) {
                case_facts.push(subst_named(body, name, &term));
            }
            args.push(term);
        }

        let constructor_term = if args.is_empty() {
            Term::Var(constructor.name.clone())
        } else {
            Term::App {
                func: Box::new(Term::Var(constructor.name.clone())),
                args,
            }
        };
        let instance = subst_named(body, name, &constructor_term);
        if !prove_depth(
            &case_facts,
            &instance,
            self_term,
            nat_ty,
            Some(table),
            depth + 1,
        ) {
            return false;
        }
    }
    true
}

fn type_head_def_of(table: &TypeTable, ty: TypeId) -> Option<subl_ir::DefId> {
    match table.get(ty) {
        Type::Named { def, .. } => Some(*def),
        Type::App { func, .. } => match table.get(*func) {
            Type::Named { def, .. } => Some(*def),
            _ => None,
        },
        _ => None,
    }
}

fn fresh_variable(base: &str, facts: &[Prop], body: &Prop) -> String {
    let mut used = terms_in_prop(body);
    for fact in facts {
        used.extend(terms_in_prop(fact));
    }
    let mut index = 0;
    loop {
        let candidate = format!("{base}__induct_{index}");
        if !used.contains(&Term::Var(candidate.clone())) {
            return candidate;
        }
        index += 1;
    }
}

fn witness_candidates(facts: &[Prop], goal: &Prop, name: &str) -> Vec<Term> {
    let mut candidates: Vec<Term> = Vec::new();
    for value in -8i64..=16 {
        candidates.push(if value >= 0 {
            Term::Nat(value as u64)
        } else {
            Term::Sub(Box::new(Term::Nat(0)), Box::new(Term::Nat((-value) as u64)))
        });
    }
    candidates.push(Term::Bool(true));
    candidates.push(Term::Bool(false));
    candidates.push(Term::Null);
    let mut terms = terms_in_prop(goal);
    for fact in facts {
        terms.extend(terms_in_prop(fact));
    }
    for term in terms {
        if !matches!(&term, Term::Var(variable) if variable == name) {
            candidates.push(term);
        }
    }
    candidates.sort_by(|left, right| {
        let rank = |term: &Term| match term {
            Term::Var(_) => 0u8,
            Term::App { .. } => 1,
            Term::Nat(_) | Term::Bool(_) | Term::Str(_) | Term::Null | Term::Rat(_, _) => 2,
            _ => 3,
        };
        rank(left).cmp(&rank(right)).then_with(|| left.cmp(right))
    });
    candidates.dedup();
    candidates.truncate(64);
    candidates
}

fn constructor_type(types: Option<&TypeTable>, term: &Term) -> Option<TypeId> {
    let table = types?;
    let name = match term {
        Term::Var(name) => name.as_str(),
        Term::App { func, .. } => match func.as_ref() {
            Term::Var(name) => name.as_str(),
            _ => return None,
        },
        _ => return None,
    };
    let def = table
        .structs
        .iter()
        .find(|def| def.name == name && def.type_params.is_empty())?;
    table.type_of_def(def.id)
}

fn ground_term_type(types: Option<&TypeTable>, term: &Term) -> Option<TypeId> {
    match term {
        Term::Nat(_) => types.and_then(|table| table.prim_id(Prim::Nat)),
        Term::Str(_) => types.and_then(|table| table.prim_id(Prim::Str)),
        Term::Bool(_) | Term::Cmp { .. } => types.and_then(|table| table.prim_id(Prim::Bool)),
        Term::Null => types.and_then(|table| table.prim_id(Prim::Null)),
        Term::Rat(_, _) => types.and_then(|table| table.prim_id(Prim::Rat)),
        Term::Var(_) | Term::App { .. } => constructor_type(types, term),
        _ => None,
    }
}

fn premise_holds(premise: &Prop, facts: &[Prop], types: Option<&TypeTable>) -> bool {
    if facts
        .iter()
        .any(|existing| prop_eq_ignore_span(existing, premise))
    {
        return true;
    }
    let PropKind::TypeOf { term, ty } = &premise.kind else {
        return false;
    };
    if facts.iter().any(|fact| match &fact.kind {
        PropKind::TypeOf {
            term: fact_term,
            ty: fact_ty,
        } => {
            fact_term == term
                && (fact_ty == ty || types.is_some_and(|table| is_subtype(table, *fact_ty, *ty)))
        }
        _ => false,
    }) {
        return true;
    }
    ground_term_type(types, term).is_some_and(|actual| {
        actual == *ty || types.is_some_and(|table| is_subtype(table, actual, *ty))
    })
}

fn if_conditions(prop: &Prop) -> Vec<Term> {
    let mut terms = Vec::new();
    collect_terms(prop, &mut terms);
    let mut conditions: Vec<Term> = Vec::new();
    for term in terms {
        if let Term::If { cond, .. } = term {
            if !conditions.iter().any(|existing| existing == &*cond) {
                conditions.push(*cond);
            }
        }
    }
    conditions
}

fn terms_in_prop(prop: &Prop) -> Vec<Term> {
    let mut out = Vec::new();
    collect_terms(prop, &mut out);
    out
}

fn collect_terms(prop: &Prop, out: &mut Vec<Term>) {
    match &prop.kind {
        PropKind::Rel { lhs, rhs, .. } => {
            collect_term(lhs, out);
            collect_term(rhs, out);
        }
        PropKind::TypeOf { term, .. } => collect_term(term, out),
        PropKind::And(lhs, rhs)
        | PropKind::Or(lhs, rhs)
        | PropKind::Implies(lhs, rhs)
        | PropKind::Iff(lhs, rhs) => {
            collect_terms(lhs, out);
            collect_terms(rhs, out);
        }
        PropKind::Not(inner) => collect_terms(inner, out),
        PropKind::Forall { name, body, .. } | PropKind::Exists { name, body, .. } => {
            let _ = name;
            collect_terms(body, out);
        }
        PropKind::ForallProp { body, .. } | PropKind::ExistsProp { body, .. } => {
            collect_terms(body, out);
        }
        PropKind::Companion { args, .. } => {
            for arg in args {
                collect_term(arg, out);
            }
        }
        PropKind::Custom { args, .. } => {
            for arg in args {
                collect_term(arg, out);
            }
        }
        PropKind::Atom(_) | PropKind::True | PropKind::False => {}
    }
}

fn collect_term(term: &Term, out: &mut Vec<Term>) {
    out.push(term.clone());
    match term {
        Term::Add(lhs, rhs) | Term::Sub(lhs, rhs) | Term::Mul(lhs, rhs) | Term::Div(lhs, rhs) => {
            collect_term(lhs, out);
            collect_term(rhs, out);
        }
        Term::App { func, args } => {
            collect_term(func, out);
            for arg in args {
                collect_term(arg, out);
            }
        }
        Term::Field { receiver, .. } => collect_term(receiver, out),
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_term(cond, out);
            collect_term(then_branch, out);
            collect_term(else_branch, out);
        }
        Term::Lambda { body, .. } => collect_term(body, out),
        Term::Cmp { lhs, rhs, .. } => {
            collect_term(lhs, out);
            collect_term(rhs, out);
        }
        Term::Match { scrutinee, arms } => {
            collect_term(scrutinee, out);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    collect_term(guard, out);
                }
                collect_term(&arm.body, out);
            }
        }
        Term::Nat(_)
        | Term::Rat(_, _)
        | Term::Str(_)
        | Term::Bool(_)
        | Term::Null
        | Term::Var(_)
        | Term::SelfValue => {}
    }
}

fn subst_named(prop: &Prop, name: &str, term: &Term) -> Prop {
    Prop {
        kind: match &prop.kind {
            PropKind::Atom(name) => PropKind::Atom(name.clone()),
            PropKind::True => PropKind::True,
            PropKind::False => PropKind::False,
            PropKind::Rel { op, lhs, rhs } => PropKind::Rel {
                op: *op,
                lhs: subst_named_term(lhs, name, term),
                rhs: subst_named_term(rhs, name, term),
            },
            PropKind::TypeOf { term: value, ty } => PropKind::TypeOf {
                term: subst_named_term(value, name, term),
                ty: *ty,
            },
            PropKind::And(lhs, rhs) => PropKind::And(
                Box::new(subst_named(lhs, name, term)),
                Box::new(subst_named(rhs, name, term)),
            ),
            PropKind::Or(lhs, rhs) => PropKind::Or(
                Box::new(subst_named(lhs, name, term)),
                Box::new(subst_named(rhs, name, term)),
            ),
            PropKind::Implies(lhs, rhs) => PropKind::Implies(
                Box::new(subst_named(lhs, name, term)),
                Box::new(subst_named(rhs, name, term)),
            ),
            PropKind::Iff(lhs, rhs) => PropKind::Iff(
                Box::new(subst_named(lhs, name, term)),
                Box::new(subst_named(rhs, name, term)),
            ),
            PropKind::Not(inner) => PropKind::Not(Box::new(subst_named(inner, name, term))),
            PropKind::Forall {
                name: bound,
                ty,
                body,
            } => {
                if bound == name {
                    return prop.clone();
                }
                PropKind::Forall {
                    name: bound.clone(),
                    ty: *ty,
                    body: Box::new(subst_named(body, name, term)),
                }
            }
            PropKind::Exists {
                name: bound,
                ty,
                body,
            } => {
                if bound == name {
                    return prop.clone();
                }
                PropKind::Exists {
                    name: bound.clone(),
                    ty: *ty,
                    body: Box::new(subst_named(body, name, term)),
                }
            }
            PropKind::ForallProp { name: bound, body } => {
                if bound == name {
                    return prop.clone();
                }
                PropKind::ForallProp {
                    name: bound.clone(),
                    body: Box::new(subst_named(body, name, term)),
                }
            }
            PropKind::ExistsProp { name: bound, body } => {
                if bound == name {
                    return prop.clone();
                }
                PropKind::ExistsProp {
                    name: bound.clone(),
                    body: Box::new(subst_named(body, name, term)),
                }
            }
            PropKind::Companion {
                name: callee,
                type_args,
                args,
            } => PropKind::Companion {
                name: callee.clone(),
                type_args: type_args.clone(),
                args: args
                    .iter()
                    .map(|arg| subst_named_term(arg, name, term))
                    .collect(),
            },
            PropKind::Custom { name: callee, args } => PropKind::Custom {
                name: callee.clone(),
                args: args
                    .iter()
                    .map(|arg| subst_named_term(arg, name, term))
                    .collect(),
            },
        },
        span: prop.span,
    }
}

fn subst_named_term(term: &Term, name: &str, replacement: &Term) -> Term {
    match term {
        Term::Var(variable) if variable == name => replacement.clone(),
        Term::Var(_)
        | Term::Nat(_)
        | Term::Rat(_, _)
        | Term::Str(_)
        | Term::Bool(_)
        | Term::Null
        | Term::SelfValue => term.clone(),
        Term::App { func, args } => Term::App {
            func: Box::new(subst_named_term(func, name, replacement)),
            args: args
                .iter()
                .map(|arg| subst_named_term(arg, name, replacement))
                .collect(),
        },
        Term::Field {
            receiver,
            name: field,
        } => Term::Field {
            receiver: Box::new(subst_named_term(receiver, name, replacement)),
            name: field.clone(),
        },
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => Term::If {
            cond: Box::new(subst_named_term(cond, name, replacement)),
            then_branch: Box::new(subst_named_term(then_branch, name, replacement)),
            else_branch: Box::new(subst_named_term(else_branch, name, replacement)),
        },
        Term::Lambda { params, body } => {
            if params.iter().any(|param| param == name) {
                term.clone()
            } else {
                Term::Lambda {
                    params: params.clone(),
                    body: Box::new(subst_named_term(body, name, replacement)),
                }
            }
        }
        Term::Cmp { op, lhs, rhs } => Term::Cmp {
            op: *op,
            lhs: Box::new(subst_named_term(lhs, name, replacement)),
            rhs: Box::new(subst_named_term(rhs, name, replacement)),
        },
        Term::Match { scrutinee, arms } => Term::Match {
            scrutinee: Box::new(subst_named_term(scrutinee, name, replacement)),
            arms: arms
                .iter()
                .map(|arm| {
                    let shadowed = term_pattern_bindings(&arm.pattern)
                        .iter()
                        .any(|binding| binding == name);
                    MatchArm {
                        pattern: arm.pattern.clone(),
                        guard: arm.guard.as_ref().map(|guard| {
                            if shadowed {
                                guard.clone()
                            } else {
                                subst_named_term(guard, name, replacement)
                            }
                        }),
                        body: if shadowed {
                            arm.body.clone()
                        } else {
                            subst_named_term(&arm.body, name, replacement)
                        },
                    }
                })
                .collect(),
        },
        Term::Add(lhs, rhs) => Term::Add(
            Box::new(subst_named_term(lhs, name, replacement)),
            Box::new(subst_named_term(rhs, name, replacement)),
        ),
        Term::Sub(lhs, rhs) => Term::Sub(
            Box::new(subst_named_term(lhs, name, replacement)),
            Box::new(subst_named_term(rhs, name, replacement)),
        ),
        Term::Mul(lhs, rhs) => Term::Mul(
            Box::new(subst_named_term(lhs, name, replacement)),
            Box::new(subst_named_term(rhs, name, replacement)),
        ),
        Term::Div(lhs, rhs) => Term::Div(
            Box::new(subst_named_term(lhs, name, replacement)),
            Box::new(subst_named_term(rhs, name, replacement)),
        ),
    }
}

fn atom_proven(
    facts: &[Prop],
    name: &str,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    types: Option<&TypeTable>,
    depth: usize,
) -> bool {
    for fact in facts {
        match &fact.kind {
            PropKind::Atom(other) if other == name => return true,
            PropKind::And(lhs, rhs) => {
                if atom_proven(
                    &[((**lhs).clone())],
                    name,
                    self_term,
                    nat_ty,
                    types,
                    depth + 1,
                ) || atom_proven(
                    &[((**rhs).clone())],
                    name,
                    self_term,
                    nat_ty,
                    types,
                    depth + 1,
                ) {
                    return true;
                }
            }
            PropKind::Implies(premise, conclusion) => {
                if contains_atom(conclusion, name)
                    && prove_depth(facts, premise, self_term, nat_ty, types, depth + 1)
                {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn contains_atom(prop: &Prop, name: &str) -> bool {
    match &prop.kind {
        PropKind::Atom(other) => other == name,
        PropKind::And(lhs, rhs) | PropKind::Or(lhs, rhs) => {
            contains_atom(lhs, name) || contains_atom(rhs, name)
        }
        _ => false,
    }
}

fn prove_not(
    facts: &[Prop],
    inner: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    types: Option<&TypeTable>,
    depth: usize,
) -> bool {
    match &inner.kind {
        PropKind::Rel { op, lhs, rhs } => {
            let negated = Prop {
                kind: PropKind::Rel {
                    op: negate(*op),
                    lhs: lhs.clone(),
                    rhs: rhs.clone(),
                },
                span: inner.span,
            };
            prove_depth(facts, &negated, self_term, nat_ty, types, depth + 1)
        }
        PropKind::Not(inner) => prove_depth(facts, inner, self_term, nat_ty, types, depth + 1),
        _ => facts.iter().any(
            |fact| matches!(&fact.kind, PropKind::Not(inner_fact) if inner_fact.kind == inner.kind),
        ),
    }
}

fn negate(op: RelOp) -> RelOp {
    match op {
        RelOp::Eq => RelOp::Ne,
        RelOp::Ne => RelOp::Eq,
        RelOp::Lt => RelOp::Ge,
        RelOp::Le => RelOp::Gt,
        RelOp::Gt => RelOp::Le,
        RelOp::Ge => RelOp::Lt,
    }
}

/// Negation normal form for propositional structure. Quantifiers, atoms and
/// other opaque goals return `None`, in which case DNF normalization is skipped.
fn negate_nnf(prop: &Prop) -> Option<Prop> {
    let kind = match &prop.kind {
        PropKind::Rel { op, lhs, rhs } => PropKind::Rel {
            op: negate(*op),
            lhs: lhs.clone(),
            rhs: rhs.clone(),
        },
        PropKind::Not(inner) => return Some((**inner).clone()),
        PropKind::And(lhs, rhs) => {
            PropKind::Or(Box::new(negate_nnf(lhs)?), Box::new(negate_nnf(rhs)?))
        }
        PropKind::Or(lhs, rhs) => {
            PropKind::And(Box::new(negate_nnf(lhs)?), Box::new(negate_nnf(rhs)?))
        }
        PropKind::Implies(premise, conclusion) => PropKind::And(
            Box::new((**premise).clone()),
            Box::new(negate_nnf(conclusion)?),
        ),
        PropKind::True => PropKind::False,
        PropKind::False => PropKind::True,
        PropKind::Atom(_)
        | PropKind::TypeOf { .. }
        | PropKind::Forall { .. }
        | PropKind::Exists { .. }
        | PropKind::ForallProp { .. }
        | PropKind::ExistsProp { .. }
        | PropKind::Iff(_, _)
        | PropKind::Companion { .. }
        | PropKind::Custom { .. } => return None,
    };
    Some(Prop {
        kind,
        span: prop.span,
    })
}

const DNF_CLAUSE_LIMIT: usize = 64;

/// Convert a proposition into disjunctive normal form. The result is a list of
/// clauses; each clause is a conjunction of literals. An empty clause list means
/// `false`, and a single empty clause means `true`.
fn dnf_clauses(prop: &Prop) -> Option<Vec<Vec<Prop>>> {
    match &prop.kind {
        PropKind::True => Some(vec![Vec::new()]),
        PropKind::False => Some(Vec::new()),
        PropKind::Rel { .. } | PropKind::Atom(_) => Some(vec![vec![prop.clone()]]),
        PropKind::And(lhs, rhs) => {
            let left = dnf_clauses(lhs)?;
            let right = dnf_clauses(rhs)?;
            if left.len().saturating_mul(right.len()) > DNF_CLAUSE_LIMIT {
                return None;
            }
            let mut clauses = Vec::new();
            for left_clause in &left {
                for right_clause in &right {
                    let mut clause = left_clause.clone();
                    clause.extend(right_clause.iter().cloned());
                    clauses.push(clause);
                }
            }
            Some(clauses)
        }
        PropKind::Or(lhs, rhs) => {
            let mut clauses = dnf_clauses(lhs)?;
            clauses.extend(dnf_clauses(rhs)?);
            if clauses.len() > DNF_CLAUSE_LIMIT {
                return None;
            }
            Some(clauses)
        }
        PropKind::Implies(premise, conclusion) => {
            let disjunction = Prop {
                kind: PropKind::Or(
                    Box::new(Prop {
                        kind: PropKind::Not(premise.clone()),
                        span: prop.span,
                    }),
                    conclusion.clone(),
                ),
                span: prop.span,
            };
            dnf_clauses(&disjunction)
        }
        PropKind::Not(inner) => {
            let negated = negate_nnf(inner)?;
            dnf_clauses(&negated)
        }
        PropKind::TypeOf { .. }
        | PropKind::Forall { .. }
        | PropKind::Exists { .. }
        | PropKind::ForallProp { .. }
        | PropKind::ExistsProp { .. }
        | PropKind::Companion { .. }
        | PropKind::Custom { .. }
        | PropKind::Iff(_, _) => None,
    }
}

/// Whether `name` occurs as a variable anywhere in `term`.
fn term_mentions_var(term: &Term, name: &str) -> bool {
    match term {
        Term::Var(other) => other == name,
        Term::SelfValue
        | Term::Nat(_)
        | Term::Str(_)
        | Term::Bool(_)
        | Term::Null
        | Term::Rat(_, _) => false,
        Term::Add(left, right)
        | Term::Sub(left, right)
        | Term::Mul(left, right)
        | Term::Div(left, right)
        | Term::Cmp {
            lhs: left,
            rhs: right,
            ..
        } => term_mentions_var(left, name) || term_mentions_var(right, name),
        Term::App { func, args } => {
            term_mentions_var(func, name)
                || args
                    .iter()
                    .any(|argument| term_mentions_var(argument, name))
        }
        Term::Field { receiver, .. } => term_mentions_var(receiver, name),
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            term_mentions_var(cond, name)
                || term_mentions_var(then_branch, name)
                || term_mentions_var(else_branch, name)
        }
        Term::Lambda { body, .. } => term_mentions_var(body, name),
        Term::Match { scrutinee, arms } => {
            term_mentions_var(scrutinee, name)
                || arms.iter().any(|arm| {
                    term_mentions_var(&arm.body, name)
                        || arm
                            .guard
                            .as_ref()
                            .is_some_and(|guard| term_mentions_var(guard, name))
                })
        }
    }
}

/// Rename the variables bound by a match pattern.
fn rename_pattern(pattern: &TermPattern, renames: &BTreeMap<String, String>) -> TermPattern {
    let renamed = |name: &String| renames.get(name).cloned().unwrap_or_else(|| name.clone());
    match pattern {
        TermPattern::Bind(name) => TermPattern::Bind(renamed(name)),
        TermPattern::Ctor { name, bindings } => TermPattern::Ctor {
            name: name.clone(),
            bindings: bindings.iter().map(renamed).collect(),
        },
        other => other.clone(),
    }
}

/// Rename free occurrences of variables, respecting inner binders.
fn rename_free_vars(term: &Term, renames: &BTreeMap<String, String>) -> Term {
    match term {
        Term::Var(name) => match renames.get(name) {
            Some(replacement) => Term::Var(replacement.clone()),
            None => term.clone(),
        },
        Term::SelfValue
        | Term::Nat(_)
        | Term::Str(_)
        | Term::Bool(_)
        | Term::Null
        | Term::Rat(_, _) => term.clone(),
        Term::Add(left, right)
        | Term::Sub(left, right)
        | Term::Mul(left, right)
        | Term::Div(left, right)
        | Term::Cmp {
            lhs: left,
            rhs: right,
            ..
        } => match term {
            Term::Cmp { op, .. } => Term::Cmp {
                op: *op,
                lhs: Box::new(rename_free_vars(left, renames)),
                rhs: Box::new(rename_free_vars(right, renames)),
            },
            Term::Add(_, _) => Term::Add(
                Box::new(rename_free_vars(left, renames)),
                Box::new(rename_free_vars(right, renames)),
            ),
            Term::Sub(_, _) => Term::Sub(
                Box::new(rename_free_vars(left, renames)),
                Box::new(rename_free_vars(right, renames)),
            ),
            Term::Mul(_, _) => Term::Mul(
                Box::new(rename_free_vars(left, renames)),
                Box::new(rename_free_vars(right, renames)),
            ),
            Term::Div(_, _) => Term::Div(
                Box::new(rename_free_vars(left, renames)),
                Box::new(rename_free_vars(right, renames)),
            ),
            _ => unreachable!(),
        },
        Term::App { func, args } => Term::App {
            func: Box::new(rename_free_vars(func, renames)),
            args: args
                .iter()
                .map(|argument| rename_free_vars(argument, renames))
                .collect(),
        },
        Term::Field { receiver, name } => Term::Field {
            receiver: Box::new(rename_free_vars(receiver, renames)),
            name: name.clone(),
        },
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => Term::If {
            cond: Box::new(rename_free_vars(cond, renames)),
            then_branch: Box::new(rename_free_vars(then_branch, renames)),
            else_branch: Box::new(rename_free_vars(else_branch, renames)),
        },
        Term::Lambda { params, body } => {
            let mut inner = renames.clone();
            for param in params {
                inner.remove(param);
            }
            Term::Lambda {
                params: params.clone(),
                body: Box::new(rename_free_vars(body, &inner)),
            }
        }
        Term::Match { scrutinee, arms } => Term::Match {
            scrutinee: Box::new(rename_free_vars(scrutinee, renames)),
            arms: arms
                .iter()
                .map(|arm| {
                    let mut inner = renames.clone();
                    for binding in term_pattern_bindings(&arm.pattern) {
                        inner.remove(&binding);
                    }
                    MatchArm {
                        pattern: rename_pattern(&arm.pattern, renames),
                        guard: arm
                            .guard
                            .as_ref()
                            .map(|guard| rename_free_vars(guard, &inner)),
                        body: rename_free_vars(&arm.body, &inner),
                    }
                })
                .collect(),
        },
    }
}

/// Pick a fresh name for a bound variable, avoiding names already used by the
/// substitution values or the term being rewritten.
fn fresh_rename_name(
    binding: &str,
    map: &BTreeMap<String, Term>,
    terms: impl IntoIterator<Item = Term>,
) -> String {
    let terms: Vec<Term> = terms.into_iter().collect();
    let mut index = 0usize;
    loop {
        let candidate = format!("{binding}__ren{index}");
        let collides = map.contains_key(&candidate)
            || map
                .values()
                .any(|value| term_mentions_var(value, &candidate))
            || terms.iter().any(|term| term_mentions_var(term, &candidate));
        if !collides {
            return candidate;
        }
        index += 1;
    }
}

/// Heuristic used by the rewriter: a capitalized head is a data constructor,
/// so a match on it will reduce.
fn constructor_shaped_name(name: &str) -> bool {
    let short = name.rsplit('.').next().unwrap_or(name);
    short
        .chars()
        .next()
        .is_some_and(|character| character.is_ascii_uppercase())
}

fn term_pattern_bindings(pattern: &TermPattern) -> Vec<String> {
    let mut out = Vec::new();
    match pattern {
        TermPattern::Bind(name) => {
            if name != "_" {
                out.push(name.clone());
            }
        }
        TermPattern::Ctor { bindings, .. } => {
            for binding in bindings {
                if binding != "_" {
                    out.push(binding.clone());
                }
            }
        }
        _ => {}
    }
    out
}

fn match_pattern_term(pattern: &TermPattern, value: &Term) -> Option<BTreeMap<String, Term>> {
    let mut bindings = BTreeMap::new();
    match pattern {
        TermPattern::Wild => Some(bindings),
        TermPattern::Bind(name) => {
            if name != "_" {
                bindings.insert(name.clone(), value.clone());
            }
            Some(bindings)
        }
        TermPattern::Ctor {
            name,
            bindings: names,
        } => {
            let args = match value {
                Term::App { func, args } => {
                    let Term::Var(callee) = func.as_ref() else {
                        return None;
                    };
                    if callee != name {
                        return None;
                    }
                    args
                }
                // Bare nullary constructors are represented as variables.
                Term::Var(callee) if names.is_empty() && callee == name => {
                    return Some(bindings);
                }
                _ => return None,
            };
            if args.len() != names.len() {
                return None;
            }
            for (name, arg) in names.iter().zip(args.iter()) {
                if name != "_" {
                    bindings.insert(name.clone(), arg.clone());
                }
            }
            Some(bindings)
        }
        TermPattern::Nat(expected) => {
            matches!(value, Term::Nat(actual) if actual == expected).then_some(bindings)
        }
        TermPattern::Str(expected) => {
            matches!(value, Term::Str(actual) if actual == expected).then_some(bindings)
        }
        TermPattern::Bool(expected) => {
            matches!(value, Term::Bool(actual) if actual == expected).then_some(bindings)
        }
    }
}

enum ArmOutcome {
    Match(BTreeMap<String, Term>),
    Skip,
    Stuck,
}

fn match_arm(arm: &MatchArm, scrutinee: &Term) -> ArmOutcome {
    let Some(bindings) = match_pattern_term(&arm.pattern, scrutinee) else {
        return ArmOutcome::Skip;
    };
    let Some(guard) = &arm.guard else {
        return ArmOutcome::Match(bindings);
    };
    let guard = normalize_term(&subst_term_with(guard, &bindings));
    match guard {
        Term::Bool(true) => ArmOutcome::Match(bindings),
        Term::Bool(false) => ArmOutcome::Skip,
        _ => ArmOutcome::Stuck,
    }
}

fn reduce_match(scrutinee: &Term, arms: &[MatchArm]) -> Option<Term> {
    for arm in arms {
        match match_arm(arm, scrutinee) {
            ArmOutcome::Match(bindings) => {
                return Some(subst_term_with(&arm.body, &bindings));
            }
            ArmOutcome::Skip => {}
            ArmOutcome::Stuck => return None,
        }
    }
    None
}

fn normalize_cmp(op: RelOp, lhs: &Term, rhs: &Term) -> Term {
    let empty = BTreeMap::new();
    if let (Some(left), Some(right)) = (eval_term(lhs, &empty), eval_term(rhs, &empty)) {
        let result = match op {
            RelOp::Eq => left == right,
            RelOp::Ne => left != right,
            RelOp::Lt => left < right,
            RelOp::Le => left <= right,
            RelOp::Gt => left > right,
            RelOp::Ge => left >= right,
        };
        return Term::Bool(result);
    }
    match (lhs, rhs) {
        (Term::Str(left), Term::Str(right)) if matches!(op, RelOp::Eq | RelOp::Ne) => {
            Term::Bool(if op == RelOp::Eq {
                left == right
            } else {
                left != right
            })
        }
        (Term::Bool(left), Term::Bool(right)) if matches!(op, RelOp::Eq | RelOp::Ne) => {
            Term::Bool(if op == RelOp::Eq {
                left == right
            } else {
                left != right
            })
        }
        _ => Term::Cmp {
            op,
            lhs: Box::new(lhs.clone()),
            rhs: Box::new(rhs.clone()),
        },
    }
}

fn normalize_term(term: &Term) -> Term {
    normalize_term_depth(term, 0)
}

fn normalize_term_depth(term: &Term, depth: usize) -> Term {
    if depth > 64 {
        return term.clone();
    }
    let depth = depth + 1;
    match term {
        Term::Add(lhs, rhs) => {
            let lhs = normalize_term_depth(lhs, depth);
            let rhs = normalize_term_depth(rhs, depth);
            normalize_add(&Term::Add(Box::new(lhs), Box::new(rhs)))
        }
        Term::Sub(lhs, rhs) => {
            let lhs = normalize_term_depth(lhs, depth);
            let rhs = normalize_term_depth(rhs, depth);
            fold_nat_binop(&lhs, &rhs, BinFold::Sub)
        }
        Term::Mul(lhs, rhs) => {
            let lhs = normalize_term_depth(lhs, depth);
            let rhs = normalize_term_depth(rhs, depth);
            fold_nat_binop(&lhs, &rhs, BinFold::Mul)
        }
        Term::Div(lhs, rhs) => {
            let lhs = normalize_term_depth(lhs, depth);
            let rhs = normalize_term_depth(rhs, depth);
            fold_nat_binop(&lhs, &rhs, BinFold::Div)
        }
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let cond = normalize_term_depth(cond, depth);
            match &cond {
                Term::Bool(true) => normalize_term_depth(then_branch, depth),
                Term::Bool(false) => normalize_term_depth(else_branch, depth),
                _ => Term::If {
                    cond: Box::new(cond),
                    then_branch: Box::new(normalize_term_depth(then_branch, depth)),
                    else_branch: Box::new(normalize_term_depth(else_branch, depth)),
                },
            }
        }
        Term::App { func, args } => Term::App {
            func: Box::new(normalize_term_depth(func, depth)),
            args: args
                .iter()
                .map(|t| normalize_term_depth(t, depth))
                .collect(),
        },
        Term::Field { receiver, name } => Term::Field {
            receiver: Box::new(normalize_term_depth(receiver, depth)),
            name: name.clone(),
        },
        Term::Lambda { params, body } => Term::Lambda {
            params: params.clone(),
            body: Box::new(normalize_term_depth(body, depth)),
        },
        Term::Cmp { op, lhs, rhs } => {
            let lhs = normalize_term_depth(lhs, depth);
            let rhs = normalize_term_depth(rhs, depth);
            normalize_cmp(*op, &lhs, &rhs)
        }
        Term::Match { scrutinee, arms } => {
            let scrutinee = normalize_term_depth(scrutinee, depth);
            if let Some(body) = reduce_match(&scrutinee, arms) {
                return normalize_term_depth(&body, depth);
            }
            Term::Match {
                scrutinee: Box::new(scrutinee),
                arms: arms
                    .iter()
                    .map(|arm| MatchArm {
                        pattern: arm.pattern.clone(),
                        guard: arm.guard.as_ref().map(|t| normalize_term_depth(t, depth)),
                        body: normalize_term(&arm.body),
                    })
                    .collect(),
            }
        }
        _ => term.clone(),
    }
}

enum BinFold {
    Sub,
    Mul,
    Div,
}

fn flatten_add(term: &Term, out: &mut Vec<Term>) {
    if let Term::Add(lhs, rhs) = term {
        flatten_add(lhs, out);
        flatten_add(rhs, out);
    } else {
        out.push(term.clone());
    }
}

fn normalize_add(term: &Term) -> Term {
    let mut parts = Vec::new();
    flatten_add(term, &mut parts);
    let mut constant: u64 = 0;
    let mut symbolic = Vec::new();
    for part in parts {
        match part {
            Term::Nat(value) => constant = constant.saturating_add(value),
            other => symbolic.push(other),
        }
    }
    symbolic.sort();
    let mut result = (constant != 0).then_some(Term::Nat(constant));
    for part in symbolic.into_iter().rev() {
        result = Some(match result {
            Some(acc) => Term::Add(Box::new(part), Box::new(acc)),
            None => part,
        });
    }
    result.unwrap_or(Term::Nat(0))
}

fn fold_nat_binop(lhs: &Term, rhs: &Term, fold: BinFold) -> Term {
    if let (Term::Nat(left), Term::Nat(right)) = (lhs, rhs) {
        let folded = match fold {
            BinFold::Sub => left.checked_sub(*right),
            BinFold::Mul => left.checked_mul(*right),
            BinFold::Div => {
                if *right != 0 && left % right == 0 {
                    Some(left / right)
                } else {
                    None
                }
            }
        };
        if let Some(value) = folded {
            return Term::Nat(value);
        }
    }
    match fold {
        BinFold::Sub => Term::Sub(Box::new(lhs.clone()), Box::new(rhs.clone())),
        BinFold::Mul => Term::Mul(Box::new(lhs.clone()), Box::new(rhs.clone())),
        BinFold::Div => Term::Div(Box::new(lhs.clone()), Box::new(rhs.clone())),
    }
}

fn normalize_prop(prop: &Prop) -> Prop {
    Prop {
        kind: match &prop.kind {
            PropKind::Atom(name) => PropKind::Atom(name.clone()),
            PropKind::True => PropKind::True,
            PropKind::False => PropKind::False,
            PropKind::Rel { op, lhs, rhs } => PropKind::Rel {
                op: *op,
                lhs: normalize_term(lhs),
                rhs: normalize_term(rhs),
            },
            PropKind::TypeOf { term, ty } => PropKind::TypeOf {
                term: normalize_term(term),
                ty: *ty,
            },
            PropKind::And(lhs, rhs) => {
                PropKind::And(Box::new(normalize_prop(lhs)), Box::new(normalize_prop(rhs)))
            }
            PropKind::Or(lhs, rhs) => {
                PropKind::Or(Box::new(normalize_prop(lhs)), Box::new(normalize_prop(rhs)))
            }
            PropKind::Implies(lhs, rhs) => {
                PropKind::Implies(Box::new(normalize_prop(lhs)), Box::new(normalize_prop(rhs)))
            }
            PropKind::Iff(lhs, rhs) => {
                PropKind::Iff(Box::new(normalize_prop(lhs)), Box::new(normalize_prop(rhs)))
            }
            PropKind::Not(inner) => PropKind::Not(Box::new(normalize_prop(inner))),
            PropKind::Forall { name, ty, body } => PropKind::Forall {
                name: name.clone(),
                ty: *ty,
                body: Box::new(normalize_prop(body)),
            },
            PropKind::Exists { name, ty, body } => PropKind::Exists {
                name: name.clone(),
                ty: *ty,
                body: Box::new(normalize_prop(body)),
            },
            PropKind::ForallProp { name, body } => PropKind::ForallProp {
                name: name.clone(),
                body: Box::new(normalize_prop(body)),
            },
            PropKind::ExistsProp { name, body } => PropKind::ExistsProp {
                name: name.clone(),
                body: Box::new(normalize_prop(body)),
            },
            PropKind::Companion {
                name,
                type_args,
                args,
            } => PropKind::Companion {
                name: name.clone(),
                type_args: type_args.clone(),
                args: args.iter().map(normalize_term).collect(),
            },
            PropKind::Custom { name, args } => PropKind::Custom {
                name: name.clone(),
                args: args.iter().map(normalize_term).collect(),
            },
        },
        span: prop.span,
    }
}

fn collect_equalities(facts: &[Prop]) -> Vec<(Term, Term)> {
    facts
        .iter()
        .filter_map(|fact| match &fact.kind {
            PropKind::Rel {
                op: RelOp::Eq,
                lhs,
                rhs,
            } => {
                let lhs = normalize_term(lhs);
                let rhs = normalize_term(rhs);
                if lhs == rhs {
                    None
                } else {
                    Some((lhs, rhs))
                }
            }
            _ => None,
        })
        .collect()
}

fn rewrite_term(term: &Term, eqs: &[(Term, Term)], fuel: &mut usize) -> Term {
    rewrite_term_depth(term, eqs, fuel, 0)
}

fn rewrite_term_depth(term: &Term, eqs: &[(Term, Term)], fuel: &mut usize, depth: usize) -> Term {
    if depth > 64 {
        return term.clone();
    }
    let depth = depth + 1;
    if *fuel == 0 {
        return term.clone();
    }
    let rebuilt = match term {
        Term::Add(lhs, rhs) => {
            let lhs = rewrite_term_depth(lhs, eqs, fuel, depth);
            let rhs = rewrite_term_depth(rhs, eqs, fuel, depth);
            normalize_add(&Term::Add(Box::new(lhs), Box::new(rhs)))
        }
        Term::Sub(lhs, rhs) => {
            let lhs = rewrite_term_depth(lhs, eqs, fuel, depth);
            let rhs = rewrite_term_depth(rhs, eqs, fuel, depth);
            fold_nat_binop(&lhs, &rhs, BinFold::Sub)
        }
        Term::Mul(lhs, rhs) => {
            let lhs = rewrite_term_depth(lhs, eqs, fuel, depth);
            let rhs = rewrite_term_depth(rhs, eqs, fuel, depth);
            fold_nat_binop(&lhs, &rhs, BinFold::Mul)
        }
        Term::Div(lhs, rhs) => {
            let lhs = rewrite_term_depth(lhs, eqs, fuel, depth);
            let rhs = rewrite_term_depth(rhs, eqs, fuel, depth);
            fold_nat_binop(&lhs, &rhs, BinFold::Div)
        }
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let cond = rewrite_term_depth(cond, eqs, fuel, depth);
            let then_branch = rewrite_term_depth(then_branch, eqs, fuel, depth);
            let else_branch = rewrite_term_depth(else_branch, eqs, fuel, depth);
            normalize_term_depth(
                &Term::If {
                    cond: Box::new(cond),
                    then_branch: Box::new(then_branch),
                    else_branch: Box::new(else_branch),
                },
                depth,
            )
        }
        Term::App { func, args } => Term::App {
            func: Box::new(rewrite_term_depth(func, eqs, fuel, depth)),
            args: args
                .iter()
                .map(|arg| rewrite_term_depth(arg, eqs, fuel, depth))
                .collect(),
        },
        Term::Field { receiver, name } => Term::Field {
            receiver: Box::new(rewrite_term_depth(receiver, eqs, fuel, depth)),
            name: name.clone(),
        },
        Term::Lambda { params, body } => Term::Lambda {
            params: params.clone(),
            body: Box::new(rewrite_term_depth(body, eqs, fuel, depth)),
        },
        Term::Cmp { op, lhs, rhs } => {
            let lhs = rewrite_term_depth(lhs, eqs, fuel, depth);
            let rhs = rewrite_term_depth(rhs, eqs, fuel, depth);
            normalize_cmp(*op, &lhs, &rhs)
        }
        Term::Match { scrutinee, arms } => {
            let scrutinee = rewrite_term_depth(scrutinee, eqs, fuel, depth);
            let arms: Vec<MatchArm> = arms
                .iter()
                .map(|arm| MatchArm {
                    pattern: arm.pattern.clone(),
                    guard: arm
                        .guard
                        .as_ref()
                        .map(|guard| rewrite_term_depth(guard, eqs, fuel, depth)),
                    body: rewrite_term_depth(&arm.body, eqs, fuel, depth),
                })
                .collect();
            normalize_term_depth(
                &Term::Match {
                    scrutinee: Box::new(scrutinee),
                    arms,
                },
                depth,
            )
        }
        _ => term.clone(),
    };
    for (lhs, rhs) in eqs {
        if rebuilt == *lhs && rebuilt != *rhs {
            if *fuel == 0 {
                break;
            }
            *fuel -= 1;
            return rewrite_term_depth(rhs, eqs, fuel, depth);
        }
    }
    rebuilt
}

#[allow(dead_code)]
fn term_symbols(term: &Term, out: &mut BTreeSet<String>) {
    match term {
        Term::App { func, args } => {
            if let Term::Var(name) = func.as_ref() {
                out.insert(name.clone());
            }
            term_symbols(func, out);
            for arg in args {
                term_symbols(arg, out);
            }
        }
        Term::Add(lhs, rhs)
        | Term::Sub(lhs, rhs)
        | Term::Mul(lhs, rhs)
        | Term::Div(lhs, rhs)
        | Term::Cmp { lhs, rhs, .. } => {
            term_symbols(lhs, out);
            term_symbols(rhs, out);
        }
        Term::Field { receiver, .. } => term_symbols(receiver, out),
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            term_symbols(cond, out);
            term_symbols(then_branch, out);
            term_symbols(else_branch, out);
        }
        Term::Lambda { body, .. } => term_symbols(body, out),
        Term::Match { scrutinee, arms } => {
            term_symbols(scrutinee, out);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    term_symbols(guard, out);
                }
                term_symbols(&arm.body, out);
            }
        }
        _ => {}
    }
}

#[allow(dead_code)]
fn prop_symbols(prop: &Prop, out: &mut BTreeSet<String>) {
    match &prop.kind {
        PropKind::Rel { lhs, rhs, .. } => {
            term_symbols(lhs, out);
            term_symbols(rhs, out);
        }
        PropKind::TypeOf { term, .. } => term_symbols(term, out),
        PropKind::And(lhs, rhs)
        | PropKind::Or(lhs, rhs)
        | PropKind::Implies(lhs, rhs)
        | PropKind::Iff(lhs, rhs) => {
            prop_symbols(lhs, out);
            prop_symbols(rhs, out);
        }
        PropKind::Not(inner) => prop_symbols(inner, out),
        PropKind::Forall { body, .. } | PropKind::Exists { body, .. } => prop_symbols(body, out),
        PropKind::ForallProp { body, .. } | PropKind::ExistsProp { body, .. } => {
            prop_symbols(body, out)
        }
        PropKind::Companion { args, .. } | PropKind::Custom { args, .. } => {
            for arg in args {
                term_symbols(arg, out);
            }
        }
        _ => {}
    }
}

fn equation_head(prop: &Prop) -> Option<String> {
    match &prop.kind {
        PropKind::Forall { body, .. } | PropKind::Exists { body, .. } => equation_head(body),
        PropKind::Implies(_, conclusion) => equation_head(conclusion),
        PropKind::Rel {
            op: RelOp::Eq,
            lhs: Term::App { func, .. },
            ..
        } => match func.as_ref() {
            Term::Var(name) => Some(name.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// Detects the domain premise of an untyped binder: `(x : T) → P` has
/// domain `T` and inner proposition `P`.
fn quantified_domain<'a>(body: &'a Prop, name: &str) -> Option<(TypeId, &'a Prop)> {
    let PropKind::Implies(premise, conclusion) = &body.kind else {
        return None;
    };
    let PropKind::TypeOf {
        term: Term::Var(variable),
        ty,
    } = &premise.kind
    else {
        return None;
    };
    (variable == name).then_some((*ty, conclusion.as_ref()))
}

/// Collects universal binders and the domain premises that accompany them.
/// The domains are returned separately so callers must re-attach them when
/// instantiating; this keeps quantified facts sound when instantiated on a
/// term outside the binder's domain.
fn collect_forall_binders(prop: &Prop) -> (Vec<String>, Vec<Prop>, &Prop) {
    let mut binders = Vec::new();
    let mut domains = Vec::new();
    let mut current = prop;
    loop {
        match &current.kind {
            PropKind::Forall { name, body, .. } => {
                binders.push(name.clone());
                current = body;
            }
            PropKind::Implies(premise, conclusion) => {
                let domain_binder = match &premise.kind {
                    PropKind::TypeOf {
                        term: Term::Var(variable),
                        ..
                    } if binders.iter().any(|binder| binder == variable) => Some(variable.clone()),
                    _ => None,
                };
                let Some(_) = domain_binder else {
                    break;
                };
                domains.push((**premise).clone());
                current = conclusion;
            }
            _ => break,
        }
    }
    (binders, domains, current)
}

fn match_term_pattern(
    pattern: &Term,
    actual: &Term,
    binders: &BTreeSet<String>,
    bindings: &mut BTreeMap<String, Term>,
) -> bool {
    match (pattern, actual) {
        (Term::Var(name), _) if binders.contains(name) => match bindings.get(name) {
            Some(existing) => existing == actual,
            None => {
                bindings.insert(name.clone(), actual.clone());
                true
            }
        },
        (Term::Var(left), Term::Var(right)) => left == right,
        (Term::Nat(left), Term::Nat(right)) => left == right,
        (Term::Rat(left_n, left_d), Term::Rat(right_n, right_d)) => {
            left_n == right_n && left_d == right_d
        }
        (Term::Str(left), Term::Str(right)) => left == right,
        (Term::Bool(left), Term::Bool(right)) => left == right,
        (Term::Null, Term::Null) => true,
        (Term::SelfValue, Term::SelfValue) => true,
        (Term::Add(left_a, left_b), Term::Add(right_a, right_b))
        | (Term::Sub(left_a, left_b), Term::Sub(right_a, right_b))
        | (Term::Mul(left_a, left_b), Term::Mul(right_a, right_b))
        | (Term::Div(left_a, left_b), Term::Div(right_a, right_b)) => {
            match_term_pattern(left_a, right_a, binders, bindings)
                && match_term_pattern(left_b, right_b, binders, bindings)
        }
        (
            Term::Cmp {
                op: left_op,
                lhs: left_lhs,
                rhs: left_rhs,
            },
            Term::Cmp {
                op: right_op,
                lhs: right_lhs,
                rhs: right_rhs,
            },
        ) => {
            left_op == right_op
                && match_term_pattern(left_lhs, right_lhs, binders, bindings)
                && match_term_pattern(left_rhs, right_rhs, binders, bindings)
        }
        (
            Term::Field {
                receiver: left_receiver,
                name: left_name,
            },
            Term::Field {
                receiver: right_receiver,
                name: right_name,
            },
        ) => {
            left_name == right_name
                && match_term_pattern(left_receiver, right_receiver, binders, bindings)
        }
        (
            Term::If {
                cond: left_cond,
                then_branch: left_then,
                else_branch: left_else,
            },
            Term::If {
                cond: right_cond,
                then_branch: right_then,
                else_branch: right_else,
            },
        ) => {
            match_term_pattern(left_cond, right_cond, binders, bindings)
                && match_term_pattern(left_then, right_then, binders, bindings)
                && match_term_pattern(left_else, right_else, binders, bindings)
        }
        (
            Term::App {
                func: left_func,
                args: left_args,
            },
            Term::App {
                func: right_func,
                args: right_args,
            },
        ) => {
            left_args.len() == right_args.len()
                && match_term_pattern(left_func, right_func, binders, bindings)
                && left_args
                    .iter()
                    .zip(right_args.iter())
                    .all(|(left, right)| match_term_pattern(left, right, binders, bindings))
        }
        (Term::Match { .. }, Term::Match { .. }) | (Term::Lambda { .. }, Term::Lambda { .. }) => {
            pattern == actual
        }
        _ => false,
    }
}

fn is_constructor_term(term: &Term) -> bool {
    let name = match term {
        Term::Nat(_) | Term::Rat(_, _) | Term::Str(_) | Term::Bool(_) => return true,
        Term::Var(name) => name,
        Term::App { func, .. } => match func.as_ref() {
            Term::Var(name) => name,
            _ => return false,
        },
        _ => return false,
    };
    name.rsplit('.')
        .next()
        .and_then(|segment| segment.chars().next())
        .is_some_and(|first| first.is_uppercase())
}

fn is_ground_value(term: &Term) -> bool {
    match term {
        Term::Nat(_) | Term::Rat(_, _) | Term::Str(_) | Term::Bool(_) => true,
        Term::Var(name) => name
            .rsplit('.')
            .next()
            .and_then(|segment| segment.chars().next())
            .is_some_and(|first| first.is_uppercase()),
        _ => false,
    }
}

fn is_reducible_condition(term: &Term) -> bool {
    match term {
        Term::Bool(_) => true,
        Term::Cmp { lhs, rhs, .. } => is_ground_value(lhs) && is_ground_value(rhs),
        _ => false,
    }
}

fn equation_body_reducible(inner: &Prop, bindings: &BTreeMap<String, Term>) -> bool {
    let PropKind::Rel {
        op: RelOp::Eq, rhs, ..
    } = &inner.kind
    else {
        return true;
    };
    match rhs {
        Term::Match { scrutinee, .. } => is_constructor_term(&subst_term_with(scrutinee, bindings)),
        Term::If { cond, .. } => is_reducible_condition(&subst_term_with(cond, bindings)),
        _ => true,
    }
}

fn equation_instances(fact: &Prop, goal: &Prop) -> Vec<Prop> {
    let (binders, domains, inner) = collect_forall_binders(fact);
    if binders.is_empty() {
        return Vec::new();
    }
    let PropKind::Rel {
        op: RelOp::Eq, lhs, ..
    } = &inner.kind
    else {
        return Vec::new();
    };
    let binder_set: BTreeSet<String> = binders.iter().cloned().collect();
    let mut terms = Vec::new();
    collect_terms(goal, &mut terms);
    let mut out = Vec::new();
    for term in terms {
        let mut bindings = BTreeMap::new();
        if match_term_pattern(lhs, &term, &binder_set, &mut bindings)
            && binders.iter().all(|binder| bindings.contains_key(binder))
            && equation_body_reducible(inner, &bindings)
        {
            let mut instance = subst_prop_with(inner, &bindings);
            for domain in domains.iter().rev() {
                instance = Prop {
                    kind: PropKind::Implies(
                        Box::new(subst_prop_with(domain, &bindings)),
                        Box::new(instance),
                    ),
                    span: fact.span,
                };
            }
            out.push(instance);
        }
    }
    out
}

fn prove_rel(
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    _nat_ty: TypeId,
    _types: Option<&TypeTable>,
    depth: usize,
) -> bool {
    let goal = normalize_prop(&subst_self(goal, self_term));
    let mut expanded: Vec<Prop> = facts
        .iter()
        .map(|fact| normalize_prop(&subst_self(fact, self_term)))
        .collect();
    if integer_contradiction(&expanded, self_term).is_some() {
        return true;
    }

    if !matches!(goal.kind, PropKind::Rel { .. }) {
        for _ in 0..3 {
            let before = expanded.len();
            for instance in instantiate_quantified_facts(&expanded, &goal) {
                let instance = normalize_prop(&instance);
                if !expanded.iter().any(|fact| fact.kind == instance.kind) {
                    expanded.push(instance);
                }
            }
            if expanded.len() == before {
                break;
            }
        }
        return expanded.iter().any(|fact| fact.kind == goal.kind);
    }

    let mut current = goal.clone();
    for _ in 0..32 {
        let before = expanded.len();
        let mut instances = Vec::new();
        for fact in &expanded {
            if equation_head(fact).is_some() {
                instances.extend(equation_instances(fact, &current));
            } else if matches!(
                &fact.kind,
                PropKind::Forall { body, .. }
                    if matches!(
                        &body.kind,
                        PropKind::Implies(premise, _)
                            if matches!(
                                premise.kind,
                                PropKind::TypeOf { .. } | PropKind::Companion { .. }
                            )
                    )
            ) {
                instances.extend(instantiate_quantified_facts(
                    std::slice::from_ref(fact),
                    &current,
                ));
            }
        }
        for instance in instances {
            let instance = normalize_prop(&instance);
            if let PropKind::Implies(premise, conclusion) = &instance.kind {
                if prop_eq_ignore_span(conclusion, &current)
                    && expanded
                        .iter()
                        .any(|fact| prop_eq_ignore_span(fact, premise))
                {
                    return true;
                }
            }
            if !expanded.iter().any(|fact| fact.kind == instance.kind) {
                expanded.push(instance);
            }
        }

        let PropKind::Rel { op, lhs, rhs } = &current.kind else {
            break;
        };
        let eqs = collect_equalities(&expanded);
        let mut fuel = 256;
        let lhs = rewrite_term(lhs, &eqs, &mut fuel);
        let rhs = rewrite_term(rhs, &eqs, &mut fuel);
        if *op == RelOp::Eq && lhs == rhs {
            return true;
        }
        let next = normalize_prop(&Prop {
            kind: PropKind::Rel { op: *op, lhs, rhs },
            span: current.span,
        });
        let changed = next.kind != current.kind || expanded.len() != before;
        current = next;
        if !changed || expanded.len() > 1024 {
            break;
        }
    }

    // Call-site postconditions form short implication chains:
    // call-companion → post, and lambda-companion → body. Close only that
    // bounded chain when checking a function body (self_term is present).
    let before_closure = expanded.len();
    {
        for _ in 0..8 {
            let mut added = Vec::new();
            for fact in &expanded {
                let PropKind::Implies(premise, conclusion) = &fact.kind else {
                    continue;
                };
                if premise_holds(premise, &expanded, _types)
                    && !expanded
                        .iter()
                        .any(|existing| prop_eq_ignore_span(existing, conclusion))
                    && !added
                        .iter()
                        .any(|existing| prop_eq_ignore_span(existing, conclusion))
                {
                    added.push((**conclusion).clone());
                }
            }
            if added.is_empty() {
                break;
            }
            expanded.extend(added);
        }
    }

    if expanded.len() > before_closure && depth < 32 {
        return prove_rel(&expanded, &current, self_term, _nat_ty, _types, depth + 1);
    }

    if expanded.iter().any(|fact| fact.kind == current.kind) {
        return true;
    }
    if integer_contradiction(&expanded, self_term).is_some() {
        return true;
    }
    if depth < 16 {
        for condition in if_conditions(&current) {
            let truth = Prop {
                kind: PropKind::Rel {
                    op: RelOp::Eq,
                    lhs: condition.clone(),
                    rhs: Term::Bool(true),
                },
                span: current.span,
            };
            let falsity = Prop {
                kind: PropKind::Rel {
                    op: RelOp::Eq,
                    lhs: condition,
                    rhs: Term::Bool(false),
                },
                span: current.span,
            };
            if expanded
                .iter()
                .any(|fact| prop_eq_ignore_span(fact, &truth))
                || expanded
                    .iter()
                    .any(|fact| prop_eq_ignore_span(fact, &falsity))
            {
                continue;
            }
            let mut with_true = expanded.clone();
            with_true.push(truth);
            let mut with_false = expanded.clone();
            with_false.push(falsity);
            return prove_rel(&with_true, &current, self_term, _nat_ty, _types, depth + 1)
                && prove_rel(&with_false, &current, self_term, _nat_ty, _types, depth + 1);
        }
    }

    let PropKind::Rel { op, lhs, rhs } = &current.kind else {
        return false;
    };
    let bounds = collect_bounds(&expanded, self_term);
    if check_relation(*op, lhs, rhs, &bounds) {
        return true;
    }
    prove_linear(*op, lhs, rhs, &expanded)
}

fn facts_inconsistent(facts: &[Prop], self_term: Option<&Term>) -> bool {
    if integer_contradiction(facts, self_term).is_some() {
        return true;
    }
    let mut system = Vec::new();
    for (index, fact) in facts.iter().enumerate() {
        collect_inequalities(
            &subst_self(fact, self_term),
            FarkasSource::Fact(index),
            &mut system,
        );
    }
    matches!(
        infeasible(
            system,
            Inequality {
                coeffs: BTreeMap::new(),
                constant: 0,
                terms: BTreeMap::new(),
            },
        ),
        Infeasibility::Infeasible(_)
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FarkasProof {
    pub terms: Vec<FarkasTerm>,
    pub contradiction: i128,
    pub integer: bool,
    pub case: Option<String>,
}

/// Build explicit certificates for a goal proved by arithmetic and case
/// analysis. Integer contradictions use divisibility rather than a linear
/// multiplier combination.
pub fn farkas_certificates(
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
) -> Option<Vec<FarkasProof>> {
    certificates_for(facts, goal, self_term, 0)
}

fn certificates_for(
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    depth: usize,
) -> Option<Vec<FarkasProof>> {
    if depth > 16 {
        return None;
    }

    if let Some(proofs) = integer_contradiction(facts, self_term) {
        return Some(proofs);
    }

    let direct = match &goal.kind {
        PropKind::True => Some(Vec::new()),
        PropKind::False => direct_farkas(facts, goal, self_term).map(|proof| vec![proof]),
        PropKind::Rel { op, lhs, rhs } => match op {
            RelOp::Eq => {
                let le = Prop {
                    kind: PropKind::Rel {
                        op: RelOp::Le,
                        lhs: lhs.clone(),
                        rhs: rhs.clone(),
                    },
                    span: goal.span,
                };
                let ge = Prop {
                    kind: PropKind::Rel {
                        op: RelOp::Ge,
                        lhs: lhs.clone(),
                        rhs: rhs.clone(),
                    },
                    span: goal.span,
                };
                let mut proofs = certificates_for(facts, &le, self_term, depth + 1)?;
                proofs.extend(certificates_for(facts, &ge, self_term, depth + 1)?);
                Some(proofs)
            }
            RelOp::Ne => {
                let lt = Prop {
                    kind: PropKind::Rel {
                        op: RelOp::Lt,
                        lhs: lhs.clone(),
                        rhs: rhs.clone(),
                    },
                    span: goal.span,
                };
                let gt = Prop {
                    kind: PropKind::Rel {
                        op: RelOp::Gt,
                        lhs: lhs.clone(),
                        rhs: rhs.clone(),
                    },
                    span: goal.span,
                };
                certificates_for(facts, &lt, self_term, depth + 1)
                    .or_else(|| certificates_for(facts, &gt, self_term, depth + 1))
            }
            _ => direct_farkas(facts, goal, self_term).map(|proof| vec![proof]),
        },
        PropKind::And(lhs, rhs) => {
            let mut proofs = certificates_for(facts, lhs, self_term, depth + 1)?;
            proofs.extend(certificates_for(facts, rhs, self_term, depth + 1)?);
            Some(proofs)
        }
        PropKind::Or(lhs, rhs) => certificates_for(facts, lhs, self_term, depth + 1)
            .map(|mut proofs| {
                label_case(&mut proofs, "left");
                proofs
            })
            .or_else(|| {
                certificates_for(facts, rhs, self_term, depth + 1).map(|mut proofs| {
                    label_case(&mut proofs, "right");
                    proofs
                })
            }),
        PropKind::Implies(premise, conclusion) => {
            let mut extended = facts.to_vec();
            extended.push((**premise).clone());
            certificates_for(&extended, conclusion, self_term, depth + 1)
        }
        PropKind::Not(inner) => match &inner.kind {
            PropKind::Rel { op, lhs, rhs } => {
                let negated = Prop {
                    kind: PropKind::Rel {
                        op: negate(*op),
                        lhs: lhs.clone(),
                        rhs: rhs.clone(),
                    },
                    span: goal.span,
                };
                certificates_for(facts, &negated, self_term, depth + 1)
            }
            PropKind::Not(inner) => certificates_for(facts, inner, self_term, depth + 1),
            _ => None,
        },
        PropKind::Atom(_)
        | PropKind::TypeOf { .. }
        | PropKind::Forall { .. }
        | PropKind::Exists { .. }
        | PropKind::ForallProp { .. }
        | PropKind::ExistsProp { .. }
        | PropKind::Companion { .. }
        | PropKind::Custom { .. }
        | PropKind::Iff(_, _) => None,
    };
    if direct.is_some() {
        return direct;
    }

    // Disjunctive case certificate: every branch must produce its own proof.
    for (index, fact) in facts.iter().enumerate() {
        if let PropKind::Or(lhs, rhs) = &fact.kind {
            let mut left = facts.to_vec();
            left[index] = (**lhs).clone();
            let mut right = facts.to_vec();
            right[index] = (**rhs).clone();
            let left_proof = certificates_for(&left, goal, self_term, depth + 1);
            let right_proof = certificates_for(&right, goal, self_term, depth + 1);
            if let (Some(mut left_proof), Some(mut right_proof)) = (left_proof, right_proof) {
                label_case(&mut left_proof, &format!("fact{index}.left"));
                label_case(&mut right_proof, &format!("fact{index}.right"));
                left_proof.extend(right_proof);
                return Some(left_proof);
            }
        }
    }

    None
}

fn label_case(proofs: &mut [FarkasProof], label: &str) {
    for proof in proofs {
        proof.case = Some(match proof.case.take() {
            Some(inner) => format!("{label}/{inner}"),
            None => label.to_string(),
        });
    }
}

fn direct_farkas(facts: &[Prop], goal: &Prop, self_term: Option<&Term>) -> Option<FarkasProof> {
    let goal = subst_self(goal, self_term);
    let extra = match &goal.kind {
        PropKind::False => Inequality {
            coeffs: BTreeMap::new(),
            constant: 0,
            terms: BTreeMap::new(),
        },
        PropKind::Rel { op, lhs, rhs } if !matches!(op, RelOp::Eq | RelOp::Ne) => {
            negated_inequality(*op, lhs, rhs, FarkasSource::GoalNegation)?
        }
        _ => return None,
    };
    let mut system = Vec::new();
    let mut atoms = Vec::new();
    for fact in facts {
        flatten_conjuncts(fact, &mut atoms);
    }
    for (index, atom) in atoms.iter().enumerate() {
        collect_inequalities(
            &subst_self(atom, self_term),
            FarkasSource::Fact(index),
            &mut system,
        );
    }
    match infeasible(system, extra) {
        Infeasibility::Infeasible(contradiction) => Some(FarkasProof {
            terms: contradiction
                .terms
                .into_iter()
                .map(|(source, coefficient)| FarkasTerm {
                    source,
                    coefficient,
                })
                .collect(),
            contradiction: contradiction.constant,
            integer: false,
            case: None,
        }),
        Infeasibility::Feasible | Infeasibility::Unknown => None,
    }
}

fn integer_contradiction(facts: &[Prop], self_term: Option<&Term>) -> Option<Vec<FarkasProof>> {
    let mut atoms = Vec::new();
    for fact in facts {
        flatten_conjuncts(fact, &mut atoms);
    }
    let atoms: Vec<Prop> = atoms
        .into_iter()
        .map(|atom| subst_self(&atom, self_term))
        .collect();

    // Complete criterion for one linear Diophantine equation: the gcd of the
    // coefficients must divide the constant term.
    for atom in &atoms {
        let PropKind::Rel {
            op: RelOp::Eq,
            lhs,
            rhs,
        } = &atom.kind
        else {
            continue;
        };
        let Some(diff) = to_linear(&Term::Sub(Box::new(lhs.clone()), Box::new(rhs.clone()))) else {
            continue;
        };
        if diff.coeffs.is_empty() {
            continue;
        }
        let gcd = diff
            .coeffs
            .values()
            .fold(0i128, |acc, coefficient| gcd_i128(acc, coefficient.abs()));
        if gcd > 1 {
            let target = -diff.constant;
            if target % gcd != 0 {
                return Some(vec![FarkasProof {
                    terms: Vec::new(),
                    contradiction: 1,
                    integer: true,
                    case: Some(format!("gcd={gcd}")),
                }]);
            }
        }
    }

    bounded_integer_contradiction(&atoms)
}

fn is_arithmetic_term(term: &Term) -> bool {
    match term {
        Term::Nat(_) | Term::Rat(_, _) | Term::Var(_) | Term::SelfValue => true,
        Term::Add(lhs, rhs) | Term::Sub(lhs, rhs) | Term::Mul(lhs, rhs) | Term::Div(lhs, rhs) => {
            is_arithmetic_term(lhs) && is_arithmetic_term(rhs)
        }
        Term::Str(_)
        | Term::Bool(_)
        | Term::Null
        | Term::App { .. }
        | Term::Field { .. }
        | Term::If { .. }
        | Term::Lambda { .. }
        | Term::Cmp { .. }
        | Term::Match { .. } => false,
    }
}

fn is_arithmetic_prop(prop: &Prop) -> bool {
    match &prop.kind {
        PropKind::True | PropKind::False => true,
        PropKind::Rel { lhs, rhs, .. } => is_arithmetic_term(lhs) && is_arithmetic_term(rhs),
        PropKind::And(lhs, rhs) | PropKind::Or(lhs, rhs) => {
            is_arithmetic_prop(lhs) && is_arithmetic_prop(rhs)
        }
        PropKind::Not(inner) => is_arithmetic_prop(inner),
        _ => false,
    }
}

fn floor_div(numerator: i128, denominator: i128) -> i128 {
    let quotient = numerator / denominator;
    let remainder = numerator % denominator;
    if remainder != 0 && ((remainder < 0) != (denominator < 0)) {
        quotient - 1
    } else {
        quotient
    }
}

fn ceil_div(numerator: i128, denominator: i128) -> i128 {
    let quotient = numerator / denominator;
    let remainder = numerator % denominator;
    if remainder != 0 && ((remainder < 0) == (denominator < 0)) {
        quotient + 1
    } else {
        quotient
    }
}

type BoundsPair = (Option<i128>, Option<i128>);

fn apply_le_bound(diff: &Linear, constant: i128, bounds: &mut BTreeMap<String, BoundsPair>) {
    if diff.coeffs.len() != 1 {
        return;
    }
    let Some((name, coefficient)) = diff.coeffs.iter().next() else {
        return;
    };
    let coefficient = *coefficient;
    if coefficient == 0 {
        return;
    }
    let entry = bounds.entry(name.clone()).or_insert((None, None));
    if coefficient > 0 {
        let upper = floor_div(-constant, coefficient);
        entry.1 = Some(entry.1.map_or(upper, |old| old.min(upper)));
    } else {
        let lower = ceil_div(constant, -coefficient);
        entry.0 = Some(entry.0.map_or(lower, |old| old.max(lower)));
    }
}

fn collect_bounds_from_facts(atoms: &[Prop]) -> BTreeMap<String, BoundsPair> {
    let mut bounds: BTreeMap<String, BoundsPair> = BTreeMap::new();
    for atom in atoms {
        let PropKind::Rel { op, lhs, rhs } = &atom.kind else {
            continue;
        };
        let Some(diff) = to_linear(&Term::Sub(Box::new(lhs.clone()), Box::new(rhs.clone()))) else {
            continue;
        };
        if diff.coeffs.is_empty() {
            continue;
        }
        match op {
            RelOp::Le => apply_le_bound(&diff, diff.constant, &mut bounds),
            RelOp::Lt => apply_le_bound(&diff, diff.constant + 1, &mut bounds),
            RelOp::Ge => {
                let negated = diff.scale(-1);
                apply_le_bound(&negated, negated.constant, &mut bounds);
            }
            RelOp::Gt => {
                let negated = diff.scale(-1);
                apply_le_bound(&negated, negated.constant + 1, &mut bounds);
            }
            RelOp::Eq => {
                apply_le_bound(&diff, diff.constant, &mut bounds);
                let negated = diff.scale(-1);
                apply_le_bound(&negated, negated.constant, &mut bounds);
            }
            RelOp::Ne => {}
        }
    }
    bounds
}

fn bounded_integer_contradiction(atoms: &[Prop]) -> Option<Vec<FarkasProof>> {
    let atoms: Vec<Prop> = atoms
        .iter()
        .filter(|atom| is_arithmetic_prop(atom))
        .cloned()
        .collect();
    let bounds = collect_bounds_from_facts(&atoms);
    let mut variables = Vec::new();
    let mut volume: i128 = 1;
    for (name, (lower, upper)) in &bounds {
        let lower = (*lower)?;
        let upper = (*upper)?;
        if lower > upper {
            return None;
        }
        let size = upper - lower + 1;
        volume = volume.saturating_mul(size);
        if volume > 4096 {
            return None;
        }
        variables.push((name.clone(), lower, upper));
    }
    if variables.is_empty() {
        return None;
    }

    let mut assignment = BTreeMap::new();
    let mut proofs = Vec::new();
    let all_violated = enumerate_assignments(&atoms, &variables, 0, &mut assignment, &mut proofs)?;
    if all_violated {
        Some(proofs)
    } else {
        None
    }
}

fn enumerate_assignments(
    atoms: &[Prop],
    variables: &[(String, i128, i128)],
    index: usize,
    assignment: &mut BTreeMap<String, i128>,
    proofs: &mut Vec<FarkasProof>,
) -> Option<bool> {
    if index == variables.len() {
        let mut holds = true;
        for atom in atoms {
            if !prop_holds(atom, assignment)? {
                holds = false;
                break;
            }
        }
        if holds {
            return Some(false);
        }
        let case = assignment
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join(",");
        proofs.push(FarkasProof {
            terms: Vec::new(),
            contradiction: 1,
            integer: true,
            case: Some(format!("bounds:{case}")),
        });
        return Some(true);
    }
    let (name, lower, upper) = &variables[index];
    for value in *lower..=*upper {
        assignment.insert(name.clone(), value);
        if !enumerate_assignments(atoms, variables, index + 1, assignment, proofs)? {
            return Some(false);
        }
    }
    assignment.remove(name);
    Some(true)
}

fn prop_holds(prop: &Prop, assignment: &BTreeMap<String, i128>) -> Option<bool> {
    match &prop.kind {
        PropKind::True => Some(true),
        PropKind::False => Some(false),
        PropKind::Rel { op, lhs, rhs } => {
            let left = eval_term(lhs, assignment)?;
            let right = eval_term(rhs, assignment)?;
            Some(match op {
                RelOp::Eq => left == right,
                RelOp::Ne => left != right,
                RelOp::Lt => left < right,
                RelOp::Le => left <= right,
                RelOp::Gt => left > right,
                RelOp::Ge => left >= right,
            })
        }
        PropKind::And(lhs, rhs) => {
            if !prop_holds(lhs, assignment)? {
                return Some(false);
            }
            prop_holds(rhs, assignment)
        }
        PropKind::Or(lhs, rhs) => {
            if prop_holds(lhs, assignment)? {
                return Some(true);
            }
            prop_holds(rhs, assignment)
        }
        PropKind::Not(inner) => Some(!prop_holds(inner, assignment)?),
        PropKind::Atom(_)
        | PropKind::TypeOf { .. }
        | PropKind::Implies(_, _)
        | PropKind::Forall { .. }
        | PropKind::Exists { .. }
        | PropKind::ForallProp { .. }
        | PropKind::ExistsProp { .. }
        | PropKind::Companion { .. }
        | PropKind::Custom { .. }
        | PropKind::Iff(_, _) => None,
    }
}

pub fn simp_prove(prop: &Prop) -> bool {
    prop_holds(prop, &BTreeMap::new()).unwrap_or(false)
}

/// Fast normalization-based check for semiring identities such as
/// `a + b = b + a` and `a * 1 = a`. It deliberately does not invoke the full
/// fact-based prover, so it stays cheap inside large stdlib contexts.
pub fn ring_prove(prop: &Prop) -> bool {
    let PropKind::Rel {
        op: RelOp::Eq,
        lhs,
        rhs,
    } = &prop.kind
    else {
        return false;
    };
    ring_normalize(lhs) == ring_normalize(rhs)
}

fn ring_normalize(term: &Term) -> Term {
    match term {
        Term::Add(lhs, rhs) => normalize_add(&Term::Add(
            Box::new(ring_normalize(lhs)),
            Box::new(ring_normalize(rhs)),
        )),
        Term::Sub(lhs, rhs) => {
            let lhs = ring_normalize(lhs);
            let rhs = ring_normalize(rhs);
            match (&lhs, &rhs) {
                (value, Term::Nat(0)) => value.clone(),
                (Term::Nat(left), Term::Nat(right)) if left >= right => Term::Nat(left - right),
                _ => Term::Sub(Box::new(lhs), Box::new(rhs)),
            }
        }
        Term::Mul(lhs, rhs) => {
            let lhs = ring_normalize(lhs);
            let rhs = ring_normalize(rhs);
            match (&lhs, &rhs) {
                (Term::Nat(0), _) | (_, Term::Nat(0)) => Term::Nat(0),
                (Term::Nat(1), value) | (value, Term::Nat(1)) => value.clone(),
                (Term::Nat(left), Term::Nat(right)) => Term::Nat(left * right),
                _ => Term::Mul(Box::new(lhs), Box::new(rhs)),
            }
        }
        Term::Div(lhs, rhs) => {
            let lhs = ring_normalize(lhs);
            let rhs = ring_normalize(rhs);
            match (&lhs, &rhs) {
                (Term::Nat(0), Term::Nat(value)) if *value != 0 => Term::Nat(0),
                (Term::Nat(left), Term::Nat(right)) if *right != 0 && left % right == 0 => {
                    Term::Nat(left / right)
                }
                _ => Term::Div(Box::new(lhs), Box::new(rhs)),
            }
        }
        _ => term.clone(),
    }
}

/// Collect terms appearing in a proposition (bounded).
fn collect_prop_terms_bounded(prop: &Prop, out: &mut Vec<Term>, depth: usize) {
    if depth > 6 || out.len() >= 96 {
        return;
    }
    fn walk(term: &Term, out: &mut Vec<Term>, depth: usize) {
        if depth > 6 || out.len() >= 96 {
            return;
        }
        out.push(term.clone());
        match term {
            Term::Add(l, r) | Term::Sub(l, r) | Term::Mul(l, r) | Term::Div(l, r) => {
                walk(l, out, depth + 1);
                walk(r, out, depth + 1);
            }
            Term::App { func, args } => {
                walk(func, out, depth + 1);
                for arg in args {
                    walk(arg, out, depth + 1);
                }
            }
            Term::Field { receiver, .. } => walk(receiver, out, depth + 1),
            Term::If {
                cond,
                then_branch,
                else_branch,
            } => {
                walk(cond, out, depth + 1);
                walk(then_branch, out, depth + 1);
                walk(else_branch, out, depth + 1);
            }
            Term::Cmp { lhs, rhs, .. } => {
                walk(lhs, out, depth + 1);
                walk(rhs, out, depth + 1);
            }
            Term::Lambda { body, .. } => walk(body, out, depth + 1),
            _ => {}
        }
    }
    match &prop.kind {
        PropKind::Rel { lhs, rhs, .. } => {
            walk(lhs, out, depth);
            walk(rhs, out, depth);
        }
        PropKind::Not(inner) => collect_prop_terms_bounded(inner, out, depth + 1),
        PropKind::And(l, r) | PropKind::Or(l, r) | PropKind::Implies(l, r) => {
            collect_prop_terms_bounded(l, out, depth + 1);
            collect_prop_terms_bounded(r, out, depth + 1);
        }
        PropKind::TypeOf { term, .. } => walk(term, out, depth),
        _ => {}
    }
}

pub fn linarith_prove(
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    // `Nat` is non-negative: every `(x : Nat)` fact contributes `0 ≤ x`, and
    // every application of a registered Nat-returning function (e.g. the
    // generic `listLength`) contributes `0 ≤ f(args)`. Without this,
    // `1 + n = 0` is satisfiable for the solver (`n = -1`), and induction steps
    // that refute such equations fail. Only `nat_ty` is extended, so
    // `Int`/`Rat` are untouched.
    let mut extended: Vec<Prop> = facts.to_vec();
    for fact in facts {
        if let PropKind::TypeOf { term, ty } = &fact.kind {
            if *ty == nat_ty && !matches!(term, Term::Nat(_)) {
                extended.push(Prop {
                    kind: PropKind::Rel {
                        op: RelOp::Le,
                        lhs: Term::Nat(0),
                        rhs: term.clone(),
                    },
                    span: fact.span,
                });
            }
        }
    }
    let mut terms = Vec::new();
    for fact in facts.iter().take(64) {
        collect_prop_terms_bounded(fact, &mut terms, 0);
    }
    collect_prop_terms_bounded(goal, &mut terms, 0);
    let mut seen = std::collections::BTreeSet::new();
    for term in terms.iter().take(96) {
        let nat_application = match term {
            Term::App { func, .. } => match func.as_ref() {
                Term::Var(name) => crate::config::is_nat_returning(name),
                _ => false,
            },
            _ => false,
        };
        if !nat_application {
            continue;
        }
        if seen.insert(format!("{term:?}")) {
            extended.push(Prop {
                kind: PropKind::Rel {
                    op: RelOp::Le,
                    lhs: Term::Nat(0),
                    rhs: term.clone(),
                },
                span: facts
                    .first()
                    .map(|fact| fact.span)
                    .unwrap_or_else(|| subl_ir::Span::new(subl_ir::FileId(0), 0, 0)),
            });
        }
    }
    prove(&extended, goal, self_term, nat_ty)
        && farkas_certificates(&extended, goal, self_term).is_some()
}

fn eval_term(term: &Term, assignment: &BTreeMap<String, i128>) -> Option<i128> {
    match term {
        Term::Nat(value) => Some(*value as i128),
        Term::Str(_) | Term::Bool(_) | Term::Null => None,
        Term::App { .. } | Term::Field { .. } | Term::Lambda { .. } => None,
        Term::Cmp { .. } | Term::Match { .. } => None,
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => match cond.as_ref() {
            Term::Bool(true) => eval_term(then_branch, assignment),
            Term::Bool(false) => eval_term(else_branch, assignment),
            _ => None,
        },
        Term::Rat(numerator, denominator) => {
            if *denominator != 0 && *numerator % *denominator == 0 {
                Some((*numerator / *denominator) as i128)
            } else {
                None
            }
        }
        Term::Var(name) => assignment.get(name).copied(),
        Term::SelfValue => None,
        Term::Add(lhs, rhs) => Some(eval_term(lhs, assignment)? + eval_term(rhs, assignment)?),
        Term::Sub(lhs, rhs) => Some(eval_term(lhs, assignment)? - eval_term(rhs, assignment)?),
        Term::Mul(lhs, rhs) => Some(eval_term(lhs, assignment)? * eval_term(rhs, assignment)?),
        Term::Div(lhs, rhs) => {
            let denominator = eval_term(rhs, assignment)?;
            if denominator == 0 {
                return None;
            }
            let numerator = eval_term(lhs, assignment)?;
            if numerator % denominator == 0 {
                Some(numerator / denominator)
            } else {
                None
            }
        }
    }
}

/// Compatibility helper: return the first certificate seed.
pub fn farkas_certificate(
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
) -> Option<(Vec<FarkasTerm>, i128)> {
    farkas_certificates(facts, goal, self_term).and_then(|proofs| {
        proofs
            .into_iter()
            .next()
            .map(|proof| (proof.terms, proof.contradiction))
    })
}

fn prop_mentions_callee(prop: &Prop, callee: &str) -> bool {
    match &prop.kind {
        PropKind::Custom { name, .. } | PropKind::Companion { name, .. } => name == callee,
        PropKind::And(lhs, rhs)
        | PropKind::Or(lhs, rhs)
        | PropKind::Implies(lhs, rhs)
        | PropKind::Iff(lhs, rhs) => {
            prop_mentions_callee(lhs, callee) || prop_mentions_callee(rhs, callee)
        }
        PropKind::Not(inner) => prop_mentions_callee(inner, callee),
        PropKind::Forall { body, .. }
        | PropKind::Exists { body, .. }
        | PropKind::ForallProp { body, .. }
        | PropKind::ExistsProp { body, .. } => prop_mentions_callee(body, callee),
        _ => false,
    }
}

fn forall_implication_proves(
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    types: Option<&TypeTable>,
    depth: usize,
) -> bool {
    let goal_callee = match &goal.kind {
        PropKind::Custom { name, .. } | PropKind::Companion { name, .. } => Some(name.as_str()),
        _ => None,
    };
    let mut candidates = terms_in_prop(goal);
    candidates.push(Term::Nat(0));
    candidates.push(Term::Nat(1));
    for fact in facts {
        if goal_callee.is_some_and(|callee| !prop_mentions_callee(fact, callee)) {
            continue;
        }
        candidates.extend(terms_in_prop(fact));
    }
    candidates.sort();
    candidates.dedup();
    // Bound the search; this is a targeted one-step instantiation.
    candidates.truncate(64);
    for fact in facts {
        if goal_callee.is_some_and(|callee| !prop_mentions_callee(fact, callee)) {
            continue;
        }
        let PropKind::Forall { name, body, .. } = &fact.kind else {
            continue;
        };
        for term in &candidates {
            let instance = subst_named(body, name, term);
            if instance.kind == goal.kind {
                return true;
            }
            if let PropKind::Implies(premise, conclusion) = &instance.kind {
                if conclusion.kind == goal.kind
                    && (facts.iter().any(|existing| existing.kind == premise.kind)
                        || prove_depth(facts, premise, self_term, nat_ty, types, depth))
                {
                    return true;
                }
                // Untyped quantifiers can introduce two premises, e.g.
                // `∀ x. (x : T) → ¬P(x) → Q(x)`. Check the bounded two-step
                // chain against facts already in context.
                if matches!(
                    goal.kind,
                    PropKind::Custom { .. } | PropKind::Companion { .. }
                ) {
                    let mut current = instance;
                    let mut local = facts.to_vec();
                    for _ in 0..16 {
                        if prop_eq_ignore_span(&current, goal) {
                            return true;
                        }
                        let PropKind::Implies(premise, conclusion) = &current.kind else {
                            break;
                        };
                        let premise = (**premise).clone();
                        let conclusion = (**conclusion).clone();
                        if !local
                            .iter()
                            .any(|existing| prop_eq_ignore_span(existing, &premise))
                        {
                            break;
                        }
                        local.push(premise);
                        current = conclusion;
                    }
                }
            }
        }
    }
    false
}

fn implication_conclusion(prop: &Prop) -> &Prop {
    let mut current = prop;
    while let PropKind::Implies(_, conclusion) = &current.kind {
        current = conclusion;
    }
    current
}

fn match_prop_pattern(
    pattern: &Prop,
    actual: &Prop,
    binders: &BTreeSet<String>,
    bindings: &mut BTreeMap<String, Term>,
) -> bool {
    match (&pattern.kind, &actual.kind) {
        (PropKind::Atom(a), PropKind::Atom(b)) => a == b,
        (PropKind::True, PropKind::True) | (PropKind::False, PropKind::False) => true,
        (
            PropKind::Rel {
                op: left_op,
                lhs: left_lhs,
                rhs: left_rhs,
            },
            PropKind::Rel {
                op: right_op,
                lhs: right_lhs,
                rhs: right_rhs,
            },
        ) => {
            left_op == right_op
                && match_term_pattern(left_lhs, right_lhs, binders, bindings)
                && match_term_pattern(left_rhs, right_rhs, binders, bindings)
        }
        (
            PropKind::TypeOf {
                term: left_term,
                ty: left_ty,
            },
            PropKind::TypeOf {
                term: right_term,
                ty: right_ty,
            },
        ) => left_ty == right_ty && match_term_pattern(left_term, right_term, binders, bindings),
        (
            PropKind::Custom {
                name: left_name,
                args: left_args,
            },
            PropKind::Custom {
                name: right_name,
                args: right_args,
            },
        ) => {
            left_name == right_name
                && left_args.len() == right_args.len()
                && left_args
                    .iter()
                    .zip(right_args.iter())
                    .all(|(left, right)| match_term_pattern(left, right, binders, bindings))
        }
        (
            PropKind::Companion {
                name: left_name,
                type_args: left_types,
                args: left_args,
            },
            PropKind::Companion {
                name: right_name,
                type_args: right_types,
                args: right_args,
            },
        ) => {
            left_name == right_name
                && left_types == right_types
                && left_args.len() == right_args.len()
                && left_args
                    .iter()
                    .zip(right_args.iter())
                    .all(|(left, right)| match_term_pattern(left, right, binders, bindings))
        }
        (PropKind::And(left_a, left_b), PropKind::And(right_a, right_b))
        | (PropKind::Or(left_a, left_b), PropKind::Or(right_a, right_b))
        | (PropKind::Implies(left_a, left_b), PropKind::Implies(right_a, right_b))
        | (PropKind::Iff(left_a, left_b), PropKind::Iff(right_a, right_b)) => {
            match_prop_pattern(left_a, right_a, binders, bindings)
                && match_prop_pattern(left_b, right_b, binders, bindings)
        }
        (PropKind::Not(left), PropKind::Not(right)) => {
            match_prop_pattern(left, right, binders, bindings)
        }
        _ => false,
    }
}

fn quantified_conclusion_proves(
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    _nat_ty: TypeId,
    types: Option<&TypeTable>,
    _depth: usize,
) -> bool {
    let goal = subst_self(goal, self_term);
    let base_facts: Vec<Prop> = facts
        .iter()
        .map(|fact| subst_self(fact, self_term))
        .collect();
    for fact in facts {
        if !matches!(fact.kind, PropKind::Forall { .. }) {
            continue;
        }
        let fact = subst_self(fact, self_term);
        let (binders, domains, inner) = collect_forall_binders(&fact);
        if binders.is_empty() {
            continue;
        }
        let conclusion = implication_conclusion(inner);
        let binder_set: BTreeSet<String> = binders.iter().cloned().collect();
        let mut bindings = BTreeMap::new();
        if !match_prop_pattern(conclusion, &goal, &binder_set, &mut bindings)
            || binders.iter().any(|binder| !bindings.contains_key(binder))
        {
            continue;
        }
        let mut instance = subst_prop_with(inner, &bindings);
        for domain in domains.iter().rev() {
            instance = Prop {
                kind: PropKind::Implies(
                    Box::new(subst_prop_with(domain, &bindings)),
                    Box::new(instance),
                ),
                span: fact.span,
            };
        }
        let mut local = base_facts.clone();
        local.push(instance);
        for _ in 0..8 {
            if local.iter().any(|prop| prop_eq_ignore_span(prop, &goal)) {
                return true;
            }
            let mut added = Vec::new();
            for fact in &local {
                let PropKind::Implies(premise, conclusion) = &fact.kind else {
                    continue;
                };
                if premise_holds(premise, &local, types)
                    && !local
                        .iter()
                        .any(|existing| prop_eq_ignore_span(existing, conclusion))
                    && !added
                        .iter()
                        .any(|existing| prop_eq_ignore_span(existing, conclusion))
                {
                    added.push((**conclusion).clone());
                }
            }
            if added.is_empty() {
                break;
            }
            local.extend(added);
        }
    }
    false
}

fn instantiate_quantified_facts(facts: &[Prop], goal: &Prop) -> Vec<Prop> {
    let mut candidates = terms_in_prop(goal);
    candidates.push(Term::Nat(0));
    candidates.push(Term::Nat(1));

    let mut used = terms_in_prop(goal);
    for fact in facts {
        used.extend(terms_in_prop(fact));
    }

    let mut out = Vec::new();
    for (index, fact) in facts.iter().enumerate() {
        match &fact.kind {
            PropKind::Forall { name, body, .. } => {
                // Companion bridges are implication facts. Instantiating
                // every bridge against every goal term bloats the fact set;
                // `forall_implication_proves` handles them on demand.
                if matches!(
                    &body.kind,
                    PropKind::Implies(premise, _)
                        if !matches!(
                            premise.kind,
                            PropKind::TypeOf { .. } | PropKind::Companion { .. }
                        )
                ) {
                    continue;
                }
                let mut instances = candidates.clone();
                instances.push(Term::Var(name.clone()));
                for term in instances {
                    out.push(subst_named(body, name, &term));
                }
            }
            PropKind::Exists { name, body, .. } => {
                let mut suffix = 0;
                let skolem = loop {
                    let candidate = format!("__skolem_{index}_{suffix}");
                    if !used.contains(&Term::Var(candidate.clone())) {
                        break candidate;
                    }
                    suffix += 1;
                };
                out.push(subst_named(body, name, &Term::Var(skolem)));
            }
            _ => {}
        }
    }
    out
}

fn prove_linear(op: RelOp, lhs: &Term, rhs: &Term, facts: &[Prop]) -> bool {
    match op {
        RelOp::Eq => {
            prove_linear(RelOp::Le, lhs, rhs, facts) && prove_linear(RelOp::Ge, lhs, rhs, facts)
        }
        RelOp::Ne => false,
        _ => {
            let Some(negated) = negated_inequality(op, lhs, rhs, FarkasSource::GoalNegation) else {
                return false;
            };
            let mut system = Vec::new();
            for (index, fact) in facts.iter().enumerate() {
                collect_inequalities(fact, FarkasSource::Fact(index), &mut system);
            }
            matches!(infeasible(system, negated), Infeasibility::Infeasible(_))
        }
    }
}

fn negated_inequality(
    op: RelOp,
    lhs: &Term,
    rhs: &Term,
    source: FarkasSource,
) -> Option<Inequality> {
    match op {
        RelOp::Le => encode_inequality(RelOp::Gt, lhs, rhs, source),
        RelOp::Lt => encode_inequality(RelOp::Ge, lhs, rhs, source),
        RelOp::Ge => encode_inequality(RelOp::Lt, lhs, rhs, source),
        RelOp::Gt => encode_inequality(RelOp::Le, lhs, rhs, source),
        RelOp::Eq | RelOp::Ne => None,
    }
}

fn flatten_conjuncts(prop: &Prop, out: &mut Vec<Prop>) {
    if let PropKind::And(lhs, rhs) = &prop.kind {
        flatten_conjuncts(lhs, out);
        flatten_conjuncts(rhs, out);
    } else {
        out.push(prop.clone());
    }
}

fn collect_inequalities(prop: &Prop, source: FarkasSource, out: &mut Vec<Inequality>) {
    match &prop.kind {
        PropKind::Rel { op, lhs, rhs } => match op {
            RelOp::Eq => {
                if let Some(ineq) = encode_inequality(RelOp::Le, lhs, rhs, source.clone()) {
                    out.push(ineq);
                }
                if let Some(ineq) = encode_inequality(RelOp::Ge, lhs, rhs, source) {
                    out.push(ineq);
                }
            }
            RelOp::Ne => {
                if let Some(diff) =
                    to_linear(&Term::Sub(Box::new(lhs.clone()), Box::new(rhs.clone())))
                {
                    if diff.coeffs.is_empty() && diff.constant == 0 {
                        out.push(Inequality {
                            coeffs: BTreeMap::new(),
                            constant: 1,
                            terms: BTreeMap::from([(source, 1)]),
                        });
                    }
                }
            }
            _ => {
                if let Some(ineq) = encode_inequality(*op, lhs, rhs, source) {
                    out.push(ineq);
                }
            }
        },
        PropKind::And(lhs, rhs) => {
            collect_inequalities(lhs, source.clone(), out);
            collect_inequalities(rhs, source, out);
        }
        PropKind::Not(inner) => {
            if let PropKind::Rel { op, lhs, rhs } = &inner.kind {
                if let Some(ineq) = encode_inequality(negate(*op), lhs, rhs, source) {
                    out.push(ineq);
                }
            }
        }
        _ => {}
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Inequality {
    coeffs: BTreeMap<String, i128>,
    constant: i128,
    terms: BTreeMap<FarkasSource, i128>,
}

impl Inequality {
    fn scale(&self, factor: i128) -> Self {
        Inequality {
            coeffs: self
                .coeffs
                .iter()
                .map(|(name, coefficient)| (name.clone(), coefficient * factor))
                .collect(),
            constant: self.constant * factor,
            terms: self
                .terms
                .iter()
                .map(|(source, coefficient)| (source.clone(), coefficient * factor))
                .collect(),
        }
    }

    fn add_scaled(&mut self, other: &Inequality, factor: i128) {
        self.constant += other.constant * factor;
        for (name, coefficient) in &other.coeffs {
            *self.coeffs.entry(name.clone()).or_insert(0) += coefficient * factor;
        }
        self.coeffs.retain(|_, coefficient| *coefficient != 0);
        for (source, coefficient) in &other.terms {
            *self.terms.entry(source.clone()).or_insert(0) += coefficient * factor;
        }
        self.terms.retain(|_, coefficient| *coefficient != 0);
    }
}

fn encode_inequality(
    op: RelOp,
    lhs: &Term,
    rhs: &Term,
    source: FarkasSource,
) -> Option<Inequality> {
    let diff = to_linear(&Term::Sub(Box::new(lhs.clone()), Box::new(rhs.clone())))?;
    let inequality = Inequality {
        coeffs: diff.coeffs,
        constant: diff.constant,
        terms: BTreeMap::new(),
    };
    let mut result = match op {
        RelOp::Le => Some(inequality),
        RelOp::Lt => {
            let mut strict = inequality;
            strict.constant += 1;
            Some(strict)
        }
        RelOp::Ge => Some(inequality.scale(-1)),
        RelOp::Gt => {
            let mut negated = inequality.scale(-1);
            negated.constant += 1;
            Some(negated)
        }
        RelOp::Eq | RelOp::Ne => None,
    }?;
    result.terms = BTreeMap::from([(source, 1)]);
    Some(result)
}

enum Infeasibility {
    Infeasible(Inequality),
    Feasible,
    Unknown,
}

/// Fourier–Motzkin elimination. Returns `Unknown` when the linear system grows
/// beyond the small budget; callers then treat the goal as unproven.
fn infeasible(mut system: Vec<Inequality>, extra: Inequality) -> Infeasibility {
    system.push(extra);
    loop {
        system.retain(|inequality| !(inequality.coeffs.is_empty() && inequality.constant <= 0));
        if let Some(contradiction) = system
            .iter()
            .find(|inequality| inequality.coeffs.is_empty() && inequality.constant > 0)
        {
            return Infeasibility::Infeasible(contradiction.clone());
        }
        if system.is_empty() {
            return Infeasibility::Feasible;
        }
        if system.len() > 512 {
            return Infeasibility::Unknown;
        }

        let mut variables: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for inequality in &system {
            variables.extend(inequality.coeffs.keys().cloned());
        }
        let Some(variable) = variables.into_iter().min_by_key(|variable| {
            let mut lower = 0usize;
            let mut upper = 0usize;
            for inequality in &system {
                match inequality.coeffs.get(variable) {
                    Some(coefficient) if *coefficient > 0 => lower += 1,
                    Some(_) => upper += 1,
                    None => {}
                }
            }
            lower * upper
        }) else {
            return Infeasibility::Unknown;
        };

        let mut lower = Vec::new();
        let mut upper = Vec::new();
        let mut zero = Vec::new();
        for inequality in system {
            match inequality.coeffs.get(&variable) {
                Some(coefficient) if *coefficient > 0 => lower.push(inequality),
                Some(_) => upper.push(inequality),
                None => zero.push(inequality),
            }
        }

        if lower.is_empty() || upper.is_empty() {
            system = zero;
            continue;
        }

        let mut next = zero;
        for low in &lower {
            for high in &upper {
                let low_coefficient = low.coeffs[&variable];
                let high_coefficient = high.coeffs[&variable];
                let mut combined = low.scale(-high_coefficient);
                combined.add_scaled(high, low_coefficient);
                combined.coeffs.remove(&variable);
                next.push(combined);
            }
        }
        next.sort();
        next.dedup();
        system = next;
    }
}

fn check_relation(op: RelOp, lhs: &Term, rhs: &Term, bounds: &BTreeMap<String, Bounds>) -> bool {
    let Some(diff) = to_linear(&Term::Sub(Box::new(lhs.clone()), Box::new(rhs.clone()))) else {
        return false;
    };

    if diff.coeffs.is_empty() {
        return compare_constant(op, diff.constant);
    }

    match op {
        RelOp::Le => diff.max(bounds).is_some_and(|max| max <= 0),
        RelOp::Lt => diff.max(bounds).is_some_and(|max| max < 0),
        RelOp::Ge => diff.min(bounds).is_some_and(|min| min >= 0),
        RelOp::Gt => diff.min(bounds).is_some_and(|min| min > 0),
        RelOp::Eq => match (diff.min(bounds), diff.max(bounds)) {
            (Some(min), Some(max)) => min == 0 && max == 0,
            _ => false,
        },
        RelOp::Ne => {
            diff.max(bounds).is_some_and(|max| max < 0)
                || diff.min(bounds).is_some_and(|min| min > 0)
        }
    }
}

fn compare_constant(op: RelOp, value: i128) -> bool {
    match op {
        RelOp::Eq => value == 0,
        RelOp::Ne => value != 0,
        RelOp::Lt => value < 0,
        RelOp::Le => value <= 0,
        RelOp::Gt => value > 0,
        RelOp::Ge => value >= 0,
    }
}

#[derive(Clone, Copy, Default)]
struct Bounds {
    lower: Option<i128>,
    upper: Option<i128>,
}

fn collect_bounds(facts: &[Prop], self_term: Option<&Term>) -> BTreeMap<String, Bounds> {
    let mut bounds: BTreeMap<String, Bounds> = BTreeMap::new();
    for fact in facts {
        collect_fact_bounds(&subst_self(fact, self_term), &mut bounds);
    }
    bounds
}

fn collect_fact_bounds(prop: &Prop, bounds: &mut BTreeMap<String, Bounds>) {
    match &prop.kind {
        PropKind::Rel { op, lhs, rhs } => derive_bound(*op, lhs, rhs, bounds),
        PropKind::And(lhs, rhs) => {
            collect_fact_bounds(lhs, bounds);
            collect_fact_bounds(rhs, bounds);
        }
        PropKind::Not(inner) => {
            if let PropKind::Rel { op, lhs, rhs } = &inner.kind {
                derive_bound(negate(*op), lhs, rhs, bounds);
            }
        }
        _ => {}
    }
}

fn derive_bound(op: RelOp, lhs: &Term, rhs: &Term, bounds: &mut BTreeMap<String, Bounds>) {
    let Some(diff) = to_linear(&Term::Sub(Box::new(lhs.clone()), Box::new(rhs.clone()))) else {
        return;
    };
    if diff.coeffs.len() != 1 {
        return;
    }
    let Some((variable, coefficient)) = diff.coeffs.iter().next() else {
        return;
    };
    let coefficient = *coefficient;
    if coefficient == 0 {
        return;
    }

    let (coefficient, constant, op) = if coefficient < 0 {
        (-coefficient, -diff.constant, flip(op))
    } else {
        (coefficient, diff.constant, op)
    };

    // coefficient * x + constant <op> 0
    let entry = bounds.entry(variable.clone()).or_default();
    match op {
        RelOp::Le => {
            entry.upper = Some(div_floor(-constant, coefficient));
        }
        RelOp::Lt => {
            entry.upper = Some(div_floor(-constant - 1, coefficient));
        }
        RelOp::Ge => {
            entry.lower = Some(div_ceil(-constant, coefficient));
        }
        RelOp::Gt => {
            entry.lower = Some(div_floor(-constant, coefficient) + 1);
        }
        RelOp::Eq => {
            if (-constant).rem_euclid(coefficient) == 0 {
                let value = (-constant) / coefficient;
                entry.lower = Some(value);
                entry.upper = Some(value);
            }
        }
        RelOp::Ne => {}
    }
}

fn flip(op: RelOp) -> RelOp {
    match op {
        RelOp::Lt => RelOp::Gt,
        RelOp::Le => RelOp::Ge,
        RelOp::Gt => RelOp::Lt,
        RelOp::Ge => RelOp::Le,
        other => other,
    }
}

fn div_floor(a: i128, b: i128) -> i128 {
    let q = a / b;
    let r = a % b;
    if r != 0 && (r < 0) != (b < 0) {
        q - 1
    } else {
        q
    }
}

fn div_ceil(a: i128, b: i128) -> i128 {
    -div_floor(-a, b)
}

#[derive(Clone, Debug)]
struct Linear {
    coeffs: BTreeMap<String, i128>,
    constant: i128,
}

impl Linear {
    fn constant(value: i128) -> Self {
        Linear {
            coeffs: BTreeMap::new(),
            constant: value,
        }
    }

    fn scale(&self, factor: i128) -> Self {
        Linear {
            coeffs: self
                .coeffs
                .iter()
                .map(|(name, coefficient)| (name.clone(), coefficient * factor))
                .collect(),
            constant: self.constant * factor,
        }
    }

    fn min(&self, bounds: &BTreeMap<String, Bounds>) -> Option<i128> {
        let mut value = self.constant;
        for (name, coefficient) in &self.coeffs {
            let bound = bounds.get(name).copied().unwrap_or_default();
            let endpoint = if *coefficient >= 0 {
                bound.lower?
            } else {
                bound.upper?
            };
            value += coefficient * endpoint;
        }
        Some(value)
    }

    fn max(&self, bounds: &BTreeMap<String, Bounds>) -> Option<i128> {
        let mut value = self.constant;
        for (name, coefficient) in &self.coeffs {
            let bound = bounds.get(name).copied().unwrap_or_default();
            let endpoint = if *coefficient >= 0 {
                bound.upper?
            } else {
                bound.lower?
            };
            value += coefficient * endpoint;
        }
        Some(value)
    }
}

#[derive(Clone, Copy, Debug)]
struct Fraction {
    numerator: i128,
    denominator: i128,
}

impl Fraction {
    fn new(numerator: i128, denominator: i128) -> Option<Self> {
        if denominator == 0 {
            return None;
        }
        let (mut numerator, mut denominator) = (numerator, denominator);
        if denominator < 0 {
            numerator = -numerator;
            denominator = -denominator;
        }
        let divisor = gcd_i128(numerator.abs(), denominator);
        Some(Fraction {
            numerator: numerator / divisor,
            denominator: denominator / divisor,
        })
    }

    fn from_integer(value: i128) -> Self {
        Fraction {
            numerator: value,
            denominator: 1,
        }
    }

    fn add(self, other: Self) -> Option<Self> {
        Fraction::new(
            self.numerator * other.denominator + other.numerator * self.denominator,
            self.denominator * other.denominator,
        )
    }

    fn mul(self, other: Self) -> Option<Self> {
        Fraction::new(
            self.numerator * other.numerator,
            self.denominator * other.denominator,
        )
    }

    fn div(self, other: Self) -> Option<Self> {
        if other.numerator == 0 {
            return None;
        }
        Fraction::new(
            self.numerator * other.denominator,
            self.denominator * other.numerator,
        )
    }
}

#[derive(Clone, Debug)]
struct RationalLinear {
    coeffs: BTreeMap<String, Fraction>,
    constant: Fraction,
}

impl RationalLinear {
    fn integer(value: i128) -> Self {
        RationalLinear {
            coeffs: BTreeMap::new(),
            constant: Fraction::from_integer(value),
        }
    }

    fn add(&mut self, other: &RationalLinear) {
        self.constant = self.constant.add(other.constant).unwrap_or(self.constant);
        for (name, coefficient) in &other.coeffs {
            let current = self
                .coeffs
                .get(name)
                .copied()
                .unwrap_or(Fraction::from_integer(0));
            self.coeffs
                .insert(name.clone(), current.add(*coefficient).unwrap_or(current));
        }
        self.coeffs
            .retain(|_, coefficient| coefficient.numerator != 0);
    }

    fn scale(&mut self, factor: Fraction) {
        self.constant = self.constant.mul(factor).unwrap_or(self.constant);
        for coefficient in self.coeffs.values_mut() {
            *coefficient = coefficient.mul(factor).unwrap_or(*coefficient);
        }
    }

    fn is_constant(&self) -> bool {
        self.coeffs.is_empty()
    }
}

fn to_rational(term: &Term) -> Option<RationalLinear> {
    match term {
        Term::Nat(value) => Some(RationalLinear::integer(i128::from(*value))),
        Term::Str(_) | Term::Bool(_) | Term::Null => None,
        Term::Lambda { .. } => None,
        Term::Cmp { .. } => None,
        Term::App { .. } | Term::Field { .. } | Term::Match { .. } => {
            let mut linear = RationalLinear::integer(0);
            linear
                .coeffs
                .insert(format!("{term:?}"), Fraction::from_integer(1));
            Some(linear)
        }
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => match cond.as_ref() {
            Term::Bool(true) => to_rational(then_branch),
            Term::Bool(false) => to_rational(else_branch),
            _ => {
                let mut linear = RationalLinear::integer(0);
                linear
                    .coeffs
                    .insert(format!("{term:?}"), Fraction::from_integer(1));
                Some(linear)
            }
        },
        Term::Rat(numerator, denominator) => Some(RationalLinear {
            coeffs: BTreeMap::new(),
            constant: Fraction::new(i128::from(*numerator), i128::from(*denominator))?,
        }),
        Term::Var(name) => {
            let mut linear = RationalLinear::integer(0);
            linear
                .coeffs
                .insert(name.clone(), Fraction::from_integer(1));
            Some(linear)
        }
        Term::SelfValue => None,
        Term::Add(lhs, rhs) => {
            let mut left = to_rational(lhs)?;
            left.add(&to_rational(rhs)?);
            Some(left)
        }
        Term::Sub(lhs, rhs) => {
            let mut left = to_rational(lhs)?;
            let mut right = to_rational(rhs)?;
            right.scale(Fraction::from_integer(-1));
            left.add(&right);
            Some(left)
        }
        Term::Mul(lhs, rhs) => {
            let left = to_rational(lhs)?;
            let right = to_rational(rhs)?;
            if left.is_constant() {
                let mut result = right;
                result.scale(left.constant);
                Some(result)
            } else if right.is_constant() {
                let mut result = left;
                result.scale(right.constant);
                Some(result)
            } else {
                None
            }
        }
        Term::Div(lhs, rhs) => {
            let left = to_rational(lhs)?;
            let right = to_rational(rhs)?;
            if !right.is_constant() {
                return None;
            }
            let reciprocal = Fraction::from_integer(1).div(right.constant)?;
            let mut result = left;
            result.scale(reciprocal);
            Some(result)
        }
    }
}

fn to_linear(term: &Term) -> Option<Linear> {
    let rational = to_rational(term)?;
    let mut denominator = rational.constant.denominator;
    for coefficient in rational.coeffs.values() {
        denominator = lcm_i128(denominator, coefficient.denominator)?;
    }
    let scale = denominator;
    let mut linear =
        Linear::constant(rational.constant.numerator * (scale / rational.constant.denominator));
    for (name, coefficient) in rational.coeffs {
        linear.coeffs.insert(
            name,
            coefficient.numerator * (scale / coefficient.denominator),
        );
    }
    Some(linear)
}

fn gcd_i128(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        let remainder = a % b;
        a = b;
        b = remainder;
    }
    if a == 0 {
        1
    } else {
        a.abs()
    }
}

fn lcm_i128(a: i128, b: i128) -> Option<i128> {
    if a == 0 || b == 0 {
        return Some(0);
    }
    let gcd = gcd_i128(a, b);
    a.checked_div(gcd)?.checked_mul(b)
}

pub fn subst_self(prop: &Prop, self_term: Option<&Term>) -> Prop {
    let Some(self_term) = self_term else {
        return prop.clone();
    };
    Prop {
        kind: match &prop.kind {
            PropKind::Atom(name) => PropKind::Atom(name.clone()),
            PropKind::True => PropKind::True,
            PropKind::False => PropKind::False,
            PropKind::Rel { op, lhs, rhs } => PropKind::Rel {
                op: *op,
                lhs: subst_term(lhs, self_term),
                rhs: subst_term(rhs, self_term),
            },
            PropKind::TypeOf { term, ty } => PropKind::TypeOf {
                term: subst_term(term, self_term),
                ty: *ty,
            },
            PropKind::And(lhs, rhs) => PropKind::And(
                Box::new(subst_self(lhs, Some(self_term))),
                Box::new(subst_self(rhs, Some(self_term))),
            ),
            PropKind::Or(lhs, rhs) => PropKind::Or(
                Box::new(subst_self(lhs, Some(self_term))),
                Box::new(subst_self(rhs, Some(self_term))),
            ),
            PropKind::Implies(lhs, rhs) => PropKind::Implies(
                Box::new(subst_self(lhs, Some(self_term))),
                Box::new(subst_self(rhs, Some(self_term))),
            ),
            PropKind::Iff(lhs, rhs) => PropKind::Iff(
                Box::new(subst_self(lhs, Some(self_term))),
                Box::new(subst_self(rhs, Some(self_term))),
            ),
            PropKind::Not(inner) => PropKind::Not(Box::new(subst_self(inner, Some(self_term)))),
            PropKind::Forall { name, ty, body } => PropKind::Forall {
                name: name.clone(),
                ty: *ty,
                body: Box::new(subst_self(body, Some(self_term))),
            },
            PropKind::Exists { name, ty, body } => PropKind::Exists {
                name: name.clone(),
                ty: *ty,
                body: Box::new(subst_self(body, Some(self_term))),
            },
            PropKind::ForallProp { name, body } => PropKind::ForallProp {
                name: name.clone(),
                body: Box::new(subst_self(body, Some(self_term))),
            },
            PropKind::ExistsProp { name, body } => PropKind::ExistsProp {
                name: name.clone(),
                body: Box::new(subst_self(body, Some(self_term))),
            },
            PropKind::Companion {
                name: callee,
                type_args,
                args,
            } => PropKind::Companion {
                name: callee.clone(),
                type_args: type_args.clone(),
                args: args.iter().map(|arg| subst_term(arg, self_term)).collect(),
            },
            PropKind::Custom { name: callee, args } => PropKind::Custom {
                name: callee.clone(),
                args: args.iter().map(|arg| subst_term(arg, self_term)).collect(),
            },
        },
        span: prop.span,
    }
}

/// Substitutes the result marker `$` without touching `$` inside lambda
/// bodies, where it denotes the lambda parameter rather than the function
/// result.
pub fn subst_result(prop: &Prop, result: &Term) -> Prop {
    Prop {
        kind: match &prop.kind {
            PropKind::Atom(name) => PropKind::Atom(name.clone()),
            PropKind::True => PropKind::True,
            PropKind::False => PropKind::False,
            PropKind::Rel { op, lhs, rhs } => PropKind::Rel {
                op: *op,
                lhs: subst_result_term(lhs, result),
                rhs: subst_result_term(rhs, result),
            },
            PropKind::TypeOf { term, ty } => PropKind::TypeOf {
                term: subst_result_term(term, result),
                ty: *ty,
            },
            PropKind::And(lhs, rhs) => PropKind::And(
                Box::new(subst_result(lhs, result)),
                Box::new(subst_result(rhs, result)),
            ),
            PropKind::Or(lhs, rhs) => PropKind::Or(
                Box::new(subst_result(lhs, result)),
                Box::new(subst_result(rhs, result)),
            ),
            PropKind::Implies(lhs, rhs) => PropKind::Implies(
                Box::new(subst_result(lhs, result)),
                Box::new(subst_result(rhs, result)),
            ),
            PropKind::Iff(lhs, rhs) => PropKind::Iff(
                Box::new(subst_result(lhs, result)),
                Box::new(subst_result(rhs, result)),
            ),
            PropKind::Not(inner) => PropKind::Not(Box::new(subst_result(inner, result))),
            PropKind::Forall { name, ty, body } => PropKind::Forall {
                name: name.clone(),
                ty: *ty,
                body: Box::new(subst_result(body, result)),
            },
            PropKind::Exists { name, ty, body } => PropKind::Exists {
                name: name.clone(),
                ty: *ty,
                body: Box::new(subst_result(body, result)),
            },
            PropKind::ForallProp { name, body } => PropKind::ForallProp {
                name: name.clone(),
                body: Box::new(subst_result(body, result)),
            },
            PropKind::ExistsProp { name, body } => PropKind::ExistsProp {
                name: name.clone(),
                body: Box::new(subst_result(body, result)),
            },
            PropKind::Companion {
                name,
                type_args,
                args,
            } => PropKind::Companion {
                name: name.clone(),
                type_args: type_args.clone(),
                args: args
                    .iter()
                    .map(|arg| subst_result_term(arg, result))
                    .collect(),
            },
            PropKind::Custom { name, args } => PropKind::Custom {
                name: name.clone(),
                args: args
                    .iter()
                    .map(|arg| subst_result_term(arg, result))
                    .collect(),
            },
        },
        span: prop.span,
    }
}

fn subst_result_term(term: &Term, result: &Term) -> Term {
    match term {
        Term::SelfValue => result.clone(),
        Term::Nat(value) => Term::Nat(*value),
        Term::Rat(numerator, denominator) => Term::Rat(*numerator, *denominator),
        Term::Str(value) => Term::Str(value.clone()),
        Term::Bool(value) => Term::Bool(*value),
        Term::Null => Term::Null,
        Term::Var(name) => Term::Var(name.clone()),
        Term::App { func, args } => Term::App {
            func: Box::new(subst_result_term(func, result)),
            args: args
                .iter()
                .map(|arg| subst_result_term(arg, result))
                .collect(),
        },
        Term::Field { receiver, name } => Term::Field {
            receiver: Box::new(subst_result_term(receiver, result)),
            name: name.clone(),
        },
        Term::Add(left, right)
        | Term::Sub(left, right)
        | Term::Mul(left, right)
        | Term::Div(left, right) => match term {
            Term::Add(_, _) => Term::Add(
                Box::new(subst_result_term(left, result)),
                Box::new(subst_result_term(right, result)),
            ),
            Term::Sub(_, _) => Term::Sub(
                Box::new(subst_result_term(left, result)),
                Box::new(subst_result_term(right, result)),
            ),
            Term::Mul(_, _) => Term::Mul(
                Box::new(subst_result_term(left, result)),
                Box::new(subst_result_term(right, result)),
            ),
            _ => Term::Div(
                Box::new(subst_result_term(left, result)),
                Box::new(subst_result_term(right, result)),
            ),
        },
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => Term::If {
            cond: Box::new(subst_result_term(cond, result)),
            then_branch: Box::new(subst_result_term(then_branch, result)),
            else_branch: Box::new(subst_result_term(else_branch, result)),
        },
        // `$` inside a lambda is the implicit lambda parameter, not the
        // function result.
        Term::Lambda { .. } => term.clone(),
        Term::Cmp { op, lhs, rhs } => Term::Cmp {
            op: *op,
            lhs: Box::new(subst_result_term(lhs, result)),
            rhs: Box::new(subst_result_term(rhs, result)),
        },
        Term::Match { scrutinee, arms } => Term::Match {
            scrutinee: Box::new(subst_result_term(scrutinee, result)),
            arms: arms
                .iter()
                .map(|arm| MatchArm {
                    pattern: arm.pattern.clone(),
                    guard: arm
                        .guard
                        .as_ref()
                        .map(|guard| subst_result_term(guard, result)),
                    body: subst_result_term(&arm.body, result),
                })
                .collect(),
        },
    }
}

pub fn subst_term(term: &Term, self_term: &Term) -> Term {
    match term {
        Term::SelfValue => self_term.clone(),
        Term::Nat(value) => Term::Nat(*value),
        Term::Str(value) => Term::Str(value.clone()),
        Term::Bool(value) => Term::Bool(*value),
        Term::Null => Term::Null,
        Term::Rat(numerator, denominator) => Term::Rat(*numerator, *denominator),
        Term::Var(name) => Term::Var(name.clone()),
        Term::App { func, args } => Term::App {
            func: Box::new(subst_term(func, self_term)),
            args: args.iter().map(|arg| subst_term(arg, self_term)).collect(),
        },
        Term::Field { receiver, name } => Term::Field {
            receiver: Box::new(subst_term(receiver, self_term)),
            name: name.clone(),
        },
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => Term::If {
            cond: Box::new(subst_term(cond, self_term)),
            then_branch: Box::new(subst_term(then_branch, self_term)),
            else_branch: Box::new(subst_term(else_branch, self_term)),
        },
        Term::Lambda { params, body } => Term::Lambda {
            params: params.clone(),
            body: Box::new(subst_term(body, self_term)),
        },
        Term::Cmp { op, lhs, rhs } => Term::Cmp {
            op: *op,
            lhs: Box::new(subst_term(lhs, self_term)),
            rhs: Box::new(subst_term(rhs, self_term)),
        },
        Term::Match { scrutinee, arms } => Term::Match {
            scrutinee: Box::new(subst_term(scrutinee, self_term)),
            arms: arms
                .iter()
                .map(|arm| MatchArm {
                    pattern: arm.pattern.clone(),
                    guard: arm.guard.as_ref().map(|guard| subst_term(guard, self_term)),
                    body: subst_term(&arm.body, self_term),
                })
                .collect(),
        },
        Term::Add(lhs, rhs) => Term::Add(
            Box::new(subst_term(lhs, self_term)),
            Box::new(subst_term(rhs, self_term)),
        ),
        Term::Sub(lhs, rhs) => Term::Sub(
            Box::new(subst_term(lhs, self_term)),
            Box::new(subst_term(rhs, self_term)),
        ),
        Term::Mul(lhs, rhs) => Term::Mul(
            Box::new(subst_term(lhs, self_term)),
            Box::new(subst_term(rhs, self_term)),
        ),
        Term::Div(lhs, rhs) => Term::Div(
            Box::new(subst_term(lhs, self_term)),
            Box::new(subst_term(rhs, self_term)),
        ),
    }
}

pub fn subst_term_with(term: &Term, map: &BTreeMap<String, Term>) -> Term {
    match term {
        Term::Var(name) => map.get(name).cloned().unwrap_or_else(|| term.clone()),
        Term::SelfValue => term.clone(),
        Term::Nat(value) => Term::Nat(*value),
        Term::Str(value) => Term::Str(value.clone()),
        Term::Bool(value) => Term::Bool(*value),
        Term::Null => Term::Null,
        Term::Rat(numerator, denominator) => Term::Rat(*numerator, *denominator),
        Term::App { func, args } => Term::App {
            func: Box::new(subst_term_with(func, map)),
            args: args.iter().map(|arg| subst_term_with(arg, map)).collect(),
        },
        Term::Field { receiver, name } => Term::Field {
            receiver: Box::new(subst_term_with(receiver, map)),
            name: name.clone(),
        },
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => Term::If {
            cond: Box::new(subst_term_with(cond, map)),
            then_branch: Box::new(subst_term_with(then_branch, map)),
            else_branch: Box::new(subst_term_with(else_branch, map)),
        },
        Term::Lambda { params, body } => {
            // Capture avoidance: if a replacement mentions a parameter, rename it.
            let mut renames = BTreeMap::new();
            for param in params {
                if map.values().any(|value| term_mentions_var(value, param)) {
                    renames.insert(
                        param.clone(),
                        fresh_rename_name(param, map, std::iter::once(body.as_ref().clone())),
                    );
                }
            }
            let body = if renames.is_empty() {
                body.as_ref().clone()
            } else {
                rename_free_vars(body, &renames)
            };
            let params: Vec<String> = params
                .iter()
                .map(|param| renames.get(param).cloned().unwrap_or_else(|| param.clone()))
                .collect();
            let mut inner = map.clone();
            for param in &params {
                inner.remove(param);
            }
            Term::Lambda {
                params,
                body: Box::new(subst_term_with(&body, &inner)),
            }
        }
        Term::Cmp { op, lhs, rhs } => Term::Cmp {
            op: *op,
            lhs: Box::new(subst_term_with(lhs, map)),
            rhs: Box::new(subst_term_with(rhs, map)),
        },
        Term::Match { scrutinee, arms } => {
            let scrutinee = Box::new(subst_term_with(scrutinee, map));
            // Renaming bound variables is only observable when the match gets
            // stuck (a reducing match drops the binder). Applying it to stuck
            // matches changes term shapes that other proofs match on, so limit
            // the capture-avoiding rename to matches whose scrutinee is a known
            // constructor and will therefore reduce.
            let reduces = match scrutinee.as_ref() {
                Term::Var(name) => constructor_shaped_name(name),
                Term::App {
                    func: constructor, ..
                } => matches!(
                    constructor.as_ref(),
                    Term::Var(name) if constructor_shaped_name(name)
                ),
                _ => false,
            };
            Term::Match {
                scrutinee,
                arms: arms
                    .iter()
                    .map(|arm| {
                        let bindings = term_pattern_bindings(&arm.pattern);
                        let mut renames = BTreeMap::new();
                        if reduces {
                            for binding in &bindings {
                                if map.values().any(|value| term_mentions_var(value, binding)) {
                                    let mut protect = vec![arm.body.clone()];
                                    if let Some(guard) = &arm.guard {
                                        protect.push(guard.clone());
                                    }
                                    renames.insert(
                                        binding.clone(),
                                        fresh_rename_name(binding, map, protect),
                                    );
                                }
                            }
                        }
                        let pattern = if renames.is_empty() {
                            arm.pattern.clone()
                        } else {
                            rename_pattern(&arm.pattern, &renames)
                        };
                        let body = if renames.is_empty() {
                            arm.body.clone()
                        } else {
                            rename_free_vars(&arm.body, &renames)
                        };
                        let guard = arm.guard.as_ref().map(|guard| {
                            if renames.is_empty() {
                                guard.clone()
                            } else {
                                rename_free_vars(guard, &renames)
                            }
                        });
                        let mut inner = map.clone();
                        for binding in term_pattern_bindings(&pattern) {
                            inner.remove(&binding);
                        }
                        MatchArm {
                            pattern,
                            guard: guard.as_ref().map(|guard| subst_term_with(guard, &inner)),
                            body: subst_term_with(&body, &inner),
                        }
                    })
                    .collect(),
            }
        }
        Term::Add(lhs, rhs) => Term::Add(
            Box::new(subst_term_with(lhs, map)),
            Box::new(subst_term_with(rhs, map)),
        ),
        Term::Sub(lhs, rhs) => Term::Sub(
            Box::new(subst_term_with(lhs, map)),
            Box::new(subst_term_with(rhs, map)),
        ),
        Term::Mul(lhs, rhs) => Term::Mul(
            Box::new(subst_term_with(lhs, map)),
            Box::new(subst_term_with(rhs, map)),
        ),
        Term::Div(lhs, rhs) => Term::Div(
            Box::new(subst_term_with(lhs, map)),
            Box::new(subst_term_with(rhs, map)),
        ),
    }
}

/// Truth reflection for Bool-valued terms.
///
/// `⟦e⟧` is the proposition "`e` is true":
///
/// ```text
/// ⟦a = b⟧ ↔ a = b      ⟦a ≠ b⟧ ↔ a ≠ b      … < ≤ > ≥
/// ⟦true⟧ ↔ True        ⟦false⟧ ↔ False
/// ⟦p == true⟧ ↔ ⟦p⟧    ⟦p == false⟧ ↔ ¬⟦p⟧
/// ⟦if c then t else f⟧ ↔ (⟦c⟧ → ⟦t⟧) ∧ (¬⟦c⟧ → ⟦f⟧)
/// ```
///
/// Other terms (function applications, variables) already have their own
/// propositional form (`e = True`), so they are left alone.
pub fn reflect_bool_term(term: &Term, span: subl_ir::Span) -> Option<Prop> {
    match term {
        Term::Bool(true) => Some(Prop {
            kind: PropKind::True,
            span,
        }),
        Term::Bool(false) => Some(Prop {
            kind: PropKind::False,
            span,
        }),
        Term::Cmp { op, lhs, rhs } => {
            if let Term::Bool(value) = rhs.as_ref() {
                if let Some(inner) = reflect_bool_term(lhs, span) {
                    return Some(if *value {
                        inner
                    } else {
                        Prop {
                            kind: PropKind::Not(Box::new(inner)),
                            span,
                        }
                    });
                }
            }
            if let Term::Bool(value) = lhs.as_ref() {
                if let Some(inner) = reflect_bool_term(rhs, span) {
                    return Some(if *value {
                        inner
                    } else {
                        Prop {
                            kind: PropKind::Not(Box::new(inner)),
                            span,
                        }
                    });
                }
            }
            Some(Prop {
                kind: PropKind::Rel {
                    op: *op,
                    lhs: lhs.as_ref().clone(),
                    rhs: rhs.as_ref().clone(),
                },
                span,
            })
        }
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            if let (Term::Bool(then_v), Term::Bool(else_v)) =
                (then_branch.as_ref(), else_branch.as_ref())
            {
                if let Some(cond_prop) = reflect_bool_term(cond, span) {
                    return Some(match (then_v, else_v) {
                        (true, true) => Prop {
                            kind: PropKind::True,
                            span,
                        },
                        (false, false) => Prop {
                            kind: PropKind::False,
                            span,
                        },
                        (true, false) => cond_prop,
                        (false, true) => Prop {
                            kind: PropKind::Not(Box::new(cond_prop)),
                            span,
                        },
                    });
                }
            }
            let cond_prop = reflect_bool_term(cond, span)?;
            let then_prop = reflect_bool_term(then_branch, span)?;
            let else_prop = reflect_bool_term(else_branch, span)?;
            Some(Prop {
                kind: PropKind::And(
                    Box::new(Prop {
                        kind: PropKind::Implies(Box::new(cond_prop.clone()), Box::new(then_prop)),
                        span,
                    }),
                    Box::new(Prop {
                        kind: PropKind::Implies(
                            Box::new(Prop {
                                kind: PropKind::Not(Box::new(cond_prop)),
                                span,
                            }),
                            Box::new(else_prop),
                        ),
                        span,
                    }),
                ),
                span,
            })
        }
        _ => None,
    }
}

/// If `prop` is `(t = True)` or `(t = False)` with a reflectable Bool term,
/// return the reflected proposition `⟦t⟧` / `¬⟦t⟧`. Purely additive: callers
/// may try the reflected form as an extra matching path, never replace the
/// original proposition.
pub fn reflect_bool_equality(prop: &Prop) -> Option<Prop> {
    let PropKind::Rel {
        op: RelOp::Eq,
        lhs,
        rhs,
    } = &prop.kind
    else {
        return None;
    };
    match rhs {
        Term::Bool(true) => reflect_bool_term(lhs, prop.span),
        Term::Bool(false) => reflect_bool_term(lhs, prop.span).map(|inner| Prop {
            kind: PropKind::Not(Box::new(inner)),
            span: prop.span,
        }),
        _ => None,
    }
}

/// Companion proposition of a *function-valued term*: `f<x>` where `f` is a
/// lambda reduces by beta, a named function keeps its companion name.
/// This is what makes "equal functions have equivalent companion propositions"
/// hold under substitution.
fn companion_of_term(term: &Term, args: Vec<Term>, span: subl_ir::Span) -> Prop {
    match term {
        Term::Var(name) => Prop {
            kind: PropKind::Companion {
                name: name.clone(),
                type_args: Vec::new(),
                args,
            },
            span,
        },
        Term::Lambda { params, body } if params.len() == args.len() && !params.is_empty() => {
            let map: BTreeMap<String, Term> = params.iter().cloned().zip(args).collect();
            let applied = subst_term_with(body, &map);
            let applied = reduce_beta(&applied);
            reflect_or_truth(applied, span)
        }
        Term::Lambda { params, body } if params.is_empty() => {
            // Implicit `$` lambda: the body mentions `Term::SelfValue`, which
            // this layer does not substitute. Keep the application form; the
            // prop-level companion (`register_lambda_companion`) already supplies
            // the substituted fact at call sites.
            let applied = Term::App {
                func: Box::new(Term::Lambda {
                    params: Vec::new(),
                    body: body.clone(),
                }),
                args,
            };
            reflect_or_truth(applied, span)
        }
        other => {
            let applied = Term::App {
                func: Box::new(other.clone()),
                args,
            };
            reflect_or_truth(reduce_beta(&applied), span)
        }
    }
}

/// `f(x) = True`, reflected to `⟦f(x)⟧` when possible.
fn reflect_or_truth(applied: Term, span: subl_ir::Span) -> Prop {
    let truth = Prop {
        kind: PropKind::Rel {
            op: RelOp::Eq,
            lhs: applied,
            rhs: Term::Bool(true),
        },
        span,
    };
    reflect_bool_equality(&truth).unwrap_or(truth)
}

/// Beta-reduce `App { func: Lambda, .. }` one level.
fn reduce_beta(term: &Term) -> Term {
    if let Term::App { func, args } = term {
        if let Term::Lambda { params, body } = func.as_ref() {
            if params.len() == args.len() && !params.is_empty() {
                let map: BTreeMap<String, Term> =
                    params.iter().cloned().zip(args.iter().cloned()).collect();
                return subst_term_with(body, &map);
            }
            if params.is_empty() {
                // Implicit lambdas keep their `SelfValue` body; no term-level
                // substitution here (see `companion_of_term`).
                return term.clone();
            }
        }
    }
    term.clone()
}

pub fn subst_prop_with(prop: &Prop, map: &BTreeMap<String, Term>) -> Prop {
    Prop {
        kind: match &prop.kind {
            PropKind::Atom(name) => PropKind::Atom(name.clone()),
            PropKind::True => PropKind::True,
            PropKind::False => PropKind::False,
            PropKind::Rel { op, lhs, rhs } => PropKind::Rel {
                op: *op,
                lhs: subst_term_with(lhs, map),
                rhs: subst_term_with(rhs, map),
            },
            PropKind::TypeOf { term, ty } => PropKind::TypeOf {
                term: subst_term_with(term, map),
                ty: *ty,
            },
            PropKind::And(lhs, rhs) => PropKind::And(
                Box::new(subst_prop_with(lhs, map)),
                Box::new(subst_prop_with(rhs, map)),
            ),
            PropKind::Or(lhs, rhs) => PropKind::Or(
                Box::new(subst_prop_with(lhs, map)),
                Box::new(subst_prop_with(rhs, map)),
            ),
            PropKind::Implies(lhs, rhs) => PropKind::Implies(
                Box::new(subst_prop_with(lhs, map)),
                Box::new(subst_prop_with(rhs, map)),
            ),
            PropKind::Iff(lhs, rhs) => PropKind::Iff(
                Box::new(subst_prop_with(lhs, map)),
                Box::new(subst_prop_with(rhs, map)),
            ),
            PropKind::Not(inner) => PropKind::Not(Box::new(subst_prop_with(inner, map))),
            PropKind::Forall { name, ty, body } => {
                let mut inner = map.clone();
                inner.remove(name);
                PropKind::Forall {
                    name: name.clone(),
                    ty: *ty,
                    body: Box::new(subst_prop_with(body, &inner)),
                }
            }
            PropKind::Exists { name, ty, body } => {
                let mut inner = map.clone();
                inner.remove(name);
                PropKind::Exists {
                    name: name.clone(),
                    ty: *ty,
                    body: Box::new(subst_prop_with(body, &inner)),
                }
            }
            PropKind::ForallProp { name, body } => {
                let mut inner = map.clone();
                inner.remove(name);
                PropKind::ForallProp {
                    name: name.clone(),
                    body: Box::new(subst_prop_with(body, &inner)),
                }
            }
            PropKind::ExistsProp { name, body } => {
                let mut inner = map.clone();
                inner.remove(name);
                PropKind::ExistsProp {
                    name: name.clone(),
                    body: Box::new(subst_prop_with(body, &inner)),
                }
            }
            PropKind::Companion {
                name: callee,
                type_args,
                args,
            } => {
                let args: Vec<Term> = args.iter().map(|arg| subst_term_with(arg, map)).collect();
                // A function-valued argument: the companion proposition belongs
                // to the *term*, not the parameter name. Equal function terms
                // therefore get equivalent companions.
                if let Some(term) = map.get(callee) {
                    // Only substitute when the companion is determined by the
                    // term itself: a named function (`Var`) or an explicit-param
                    // lambda (beta-reducible). An implicit `$` lambda keeps its
                    // parameter name so call-site companion renaming
                    // (`$filter`) still applies.
                    let substitutable = match term {
                        Term::Var(_) => true,
                        Term::Lambda { params, .. } => !params.is_empty(),
                        _ => false,
                    };
                    if substitutable {
                        return companion_of_term(term, args, prop.span);
                    }
                }
                PropKind::Companion {
                    name: callee.clone(),
                    type_args: type_args.clone(),
                    args,
                }
            }
            PropKind::Custom { name: callee, args } => PropKind::Custom {
                name: callee.clone(),
                args: args.iter().map(|arg| subst_term_with(arg, map)).collect(),
            },
        },
        span: prop.span,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use subl_ir::{FileId, Span, TypeId};

    fn rel(op: RelOp, lhs: Term, rhs: Term) -> Prop {
        Prop {
            kind: PropKind::Rel { op, lhs, rhs },
            span: Span::new(FileId(0), 0, 0),
        }
    }

    #[test]
    fn ring_does_not_truncate_division() {
        let bad = rel(
            RelOp::Eq,
            Term::Div(Box::new(Term::Nat(3)), Box::new(Term::Nat(2))),
            Term::Nat(1),
        );
        assert!(!ring_prove(&bad));

        let exact = rel(
            RelOp::Eq,
            Term::Div(Box::new(Term::Nat(4)), Box::new(Term::Nat(2))),
            Term::Nat(2),
        );
        assert!(ring_prove(&exact));
    }

    #[test]
    fn proves_negated_bound() {
        let facts = vec![rel(RelOp::Lt, Term::Var("n".into()), Term::Nat(0))];
        let goal = rel(RelOp::Ge, Term::SelfValue, Term::Nat(0));
        let body = Term::Sub(Box::new(Term::Nat(0)), Box::new(Term::Var("n".into())));
        assert!(prove(&facts, &goal, Some(&body), TypeId(0)));
    }

    #[test]
    fn proves_nonnegative_branch() {
        let negated = Prop {
            kind: PropKind::Not(Box::new(rel(
                RelOp::Lt,
                Term::Var("n".into()),
                Term::Nat(0),
            ))),
            span: Span::new(FileId(0), 0, 0),
        };
        let goal = rel(RelOp::Ge, Term::SelfValue, Term::Nat(0));
        assert!(prove(
            &[negated],
            &goal,
            Some(&Term::Var("n".into())),
            TypeId(0)
        ));
    }

    fn v(name: &str) -> Term {
        Term::Var(name.to_string())
    }

    fn add(lhs: Term, rhs: Term) -> Term {
        Term::Add(Box::new(lhs), Box::new(rhs))
    }

    fn mul(lhs: Term, rhs: Term) -> Term {
        Term::Mul(Box::new(lhs), Box::new(rhs))
    }

    #[test]
    fn proves_multivariable_linear_combination() {
        let facts = vec![rel(RelOp::Le, v("x"), v("y"))];
        let goal = rel(
            RelOp::Le,
            add(v("x"), Term::Nat(2)),
            add(v("y"), Term::Nat(2)),
        );
        assert!(prove(&facts, &goal, None, TypeId(0)));

        let scaled = rel(
            RelOp::Le,
            mul(Term::Nat(2), v("x")),
            mul(Term::Nat(2), v("y")),
        );
        assert!(prove(&facts, &scaled, None, TypeId(0)));
    }

    #[test]
    fn proves_exists_by_witness() {
        let goal = Prop {
            kind: PropKind::Exists {
                name: "n".to_string(),
                ty: TypeId(0),
                body: Box::new(rel(RelOp::Eq, add(v("n"), Term::Nat(1)), Term::Nat(2))),
            },
            span: Span::new(FileId(0), 0, 0),
        };
        assert!(prove(&[], &goal, None, TypeId(0)));
    }

    #[test]
    fn uses_forall_fact_by_instantiation() {
        let fact = Prop {
            kind: PropKind::Forall {
                name: "n".to_string(),
                ty: TypeId(0),
                body: Box::new(rel(RelOp::Ge, v("n"), Term::Nat(0))),
            },
            span: Span::new(FileId(0), 0, 0),
        };
        assert!(prove(
            &[fact],
            &rel(RelOp::Ge, v("x"), Term::Nat(0)),
            None,
            TypeId(0)
        ));
    }

    #[test]
    fn proves_nat_induction() {
        let goal = Prop {
            kind: PropKind::Forall {
                name: "n".to_string(),
                ty: TypeId(0),
                body: Box::new(rel(RelOp::Ge, mul(Term::Nat(2), v("n")), v("n"))),
            },
            span: Span::new(FileId(0), 0, 0),
        };
        assert!(prove(&[], &goal, None, TypeId(0)));
    }

    #[test]
    fn proves_rational_constants() {
        let goal = rel(
            RelOp::Eq,
            add(Term::Rat(3, 2), Term::Rat(1, 2)),
            Term::Nat(2),
        );
        assert!(prove(&[], &goal, None, TypeId(0)));
    }

    #[test]
    fn proves_rational_division() {
        let facts = vec![rel(RelOp::Le, v("x"), Term::Nat(2))];
        let goal = rel(
            RelOp::Le,
            Term::Div(Box::new(v("x")), Box::new(Term::Rat(2, 1))),
            Term::Nat(1),
        );
        assert!(prove(&facts, &goal, None, TypeId(0)));
    }

    #[test]
    fn rejects_unsound_goal() {
        let facts = vec![rel(RelOp::Ge, Term::Var("n".into()), Term::Nat(0))];
        let goal = rel(RelOp::Ge, Term::Var("n".into()), Term::Nat(1));
        assert!(!prove(&facts, &goal, None, TypeId(0)));
    }

    #[test]
    fn proves_dnf_goal_with_conjunction() {
        let facts = vec![rel(RelOp::Lt, v("x"), Term::Nat(0))];
        let goal = Prop {
            kind: PropKind::Or(
                Box::new(Prop {
                    kind: PropKind::And(
                        Box::new(rel(RelOp::Lt, v("x"), Term::Nat(0))),
                        Box::new(rel(RelOp::Ne, v("x"), Term::Nat(1))),
                    ),
                    span: Span::new(FileId(0), 0, 0),
                }),
                Box::new(rel(RelOp::Lt, v("x"), Term::Nat(1))),
            ),
            span: Span::new(FileId(0), 0, 0),
        };
        assert!(prove(&facts, &goal, None, TypeId(0)));

        let unprovable = Prop {
            kind: PropKind::Or(
                Box::new(Prop {
                    kind: PropKind::And(
                        Box::new(rel(RelOp::Lt, v("x"), Term::Nat(0))),
                        Box::new(rel(RelOp::Gt, v("x"), Term::Nat(0))),
                    ),
                    span: Span::new(FileId(0), 0, 0),
                }),
                Box::new(rel(RelOp::Gt, v("x"), Term::Nat(5))),
            ),
            span: Span::new(FileId(0), 0, 0),
        };
        assert!(!prove(&facts, &unprovable, None, TypeId(0)));
    }

    #[test]
    fn farkas_certificate_has_multipliers() {
        let facts = vec![
            rel(RelOp::Le, v("x"), v("y")),
            rel(RelOp::Le, v("y"), v("z")),
            rel(RelOp::Lt, v("z"), v("x")),
        ];
        let goal = Prop {
            kind: PropKind::False,
            span: Span::new(FileId(0), 0, 0),
        };
        assert!(prove(&facts, &goal, None, TypeId(0)));
        let (terms, contradiction) = farkas_certificate(&facts, &goal, None).expect("certificate");
        assert_eq!(contradiction, 1);
        assert_eq!(terms.len(), 3);
        assert!(terms.iter().all(|term| term.coefficient == 1));

        let facts = vec![rel(RelOp::Le, v("x"), v("y"))];
        let goal = rel(
            RelOp::Le,
            Term::Sub(Box::new(v("x")), Box::new(Term::Nat(1))),
            v("y"),
        );
        let (terms, contradiction) =
            farkas_certificate(&facts, &goal, None).expect("relational certificate");
        assert_eq!(contradiction, 2);
        assert_eq!(terms.len(), 2);
        assert!(terms.iter().all(|term| term.coefficient == 1));
        assert!(terms
            .iter()
            .any(|term| matches!(term.source, FarkasSource::GoalNegation)));
    }

    #[test]
    fn integer_parity_contradiction_has_certificate() {
        let facts = vec![rel(RelOp::Eq, mul(Term::Nat(2), v("n")), Term::Nat(1))];
        let goal = Prop {
            kind: PropKind::False,
            span: Span::new(FileId(0), 0, 0),
        };
        assert!(prove(&facts, &goal, None, TypeId(0)));
        let proofs = farkas_certificates(&facts, &goal, None).expect("integer certificate");
        assert!(proofs.iter().any(|proof| proof.integer));
    }

    #[test]
    fn companion_rule_derives_post() {
        let companion = Prop {
            kind: PropKind::Companion {
                name: "f".to_string(),
                type_args: Vec::new(),
                args: vec![Term::Nat(1)],
            },
            span: Span::new(FileId(0), 0, 0),
        };
        let post = rel(RelOp::Eq, v("n"), Term::Nat(7));
        let facts = vec![
            companion.clone(),
            Prop {
                kind: PropKind::Implies(Box::new(companion), Box::new(post.clone())),
                span: Span::new(FileId(0), 0, 0),
            },
        ];
        assert!(prove(&facts, &post, None, TypeId(0)));
        assert!(!prove(&[], &post, None, TypeId(0)));
    }

    #[test]
    fn strategy_helpers_distinguish_simp_and_linarith() {
        let closed = rel(
            RelOp::Eq,
            add(
                add(mul(Term::Nat(3), Term::Nat(2)), Term::Nat(6)),
                Term::Nat(0),
            ),
            Term::Nat(12),
        );
        assert!(simp_prove(&closed));

        let open = rel(RelOp::Eq, v("x"), Term::Nat(0));
        assert!(!simp_prove(&open));

        let facts = vec![rel(RelOp::Lt, Term::Nat(0), v("x"))];
        let goal = rel(RelOp::Gt, v("x"), Term::Nat(0));
        assert!(linarith_prove(&facts, &goal, None, TypeId(0)));

        let atom = Prop {
            kind: PropKind::Atom("p".to_string()),
            span: Span::new(FileId(0), 0, 0),
        };
        assert!(!linarith_prove(&[atom.clone()], &atom, None, TypeId(0)));
    }

    #[test]
    fn integer_parity_satisfiable_is_not_proven() {
        let facts = vec![rel(RelOp::Eq, mul(Term::Nat(2), v("n")), Term::Nat(2))];
        let goal = Prop {
            kind: PropKind::False,
            span: Span::new(FileId(0), 0, 0),
        };
        assert!(!prove(&facts, &goal, None, TypeId(0)));
    }

    #[test]
    fn disjunctive_case_has_branch_certificates() {
        let fact = Prop {
            kind: PropKind::Or(
                Box::new(rel(RelOp::Le, v("x"), Term::Nat(0))),
                Box::new(rel(RelOp::Ge, v("x"), Term::Nat(1))),
            ),
            span: Span::new(FileId(0), 0, 0),
        };
        let goal = Prop {
            kind: PropKind::Or(
                Box::new(rel(RelOp::Lt, v("x"), Term::Nat(1))),
                Box::new(rel(RelOp::Gt, v("x"), Term::Nat(0))),
            ),
            span: Span::new(FileId(0), 0, 0),
        };
        assert!(prove(&[fact.clone()], &goal, None, TypeId(0)));
        let proofs = farkas_certificates(&[fact], &goal, None).expect("case certificates");
        assert_eq!(proofs.len(), 2);
        assert!(proofs.iter().all(|proof| proof
            .case
            .as_deref()
            .is_some_and(|case| case.contains("fact0"))));
    }

    #[test]
    fn iff_is_proved_by_both_directions() {
        let same = Prop {
            kind: PropKind::Iff(
                Box::new(Prop {
                    kind: PropKind::True,
                    span: Span::new(FileId(0), 0, 0),
                }),
                Box::new(Prop {
                    kind: PropKind::True,
                    span: Span::new(FileId(0), 0, 0),
                }),
            ),
            span: Span::new(FileId(0), 0, 0),
        };
        assert!(prove(&[], &same, None, TypeId(0)));

        let different = Prop {
            kind: PropKind::Iff(
                Box::new(Prop {
                    kind: PropKind::True,
                    span: Span::new(FileId(0), 0, 0),
                }),
                Box::new(Prop {
                    kind: PropKind::False,
                    span: Span::new(FileId(0), 0, 0),
                }),
            ),
            span: Span::new(FileId(0), 0, 0),
        };
        assert!(!prove(&[], &different, None, TypeId(0)));
    }

    #[test]
    fn substitution_avoids_capturing_match_binders() {
        // Rewrite `f(Succ(w))` where the definition is
        //   `match arg { Zero -> Succ(q); Succ(q) -> q }`
        // The replacement value `Succ(q)` mentions `q`, which collides with the
        // arm binder. The arm binder must be renamed, not captured.
        let body = Term::Match {
            scrutinee: Box::new(Term::Var("arg".into())),
            arms: vec![
                MatchArm {
                    pattern: TermPattern::Ctor {
                        name: "Zero".into(),
                        bindings: Vec::new(),
                    },
                    guard: None,
                    body: Term::App {
                        func: Box::new(Term::Var("Succ".into())),
                        args: vec![Term::Var("q".into())],
                    },
                },
                MatchArm {
                    pattern: TermPattern::Ctor {
                        name: "Succ".into(),
                        bindings: vec!["q".into()],
                    },
                    guard: None,
                    body: Term::Var("q".into()),
                },
            ],
        };
        let mut map = BTreeMap::new();
        map.insert(
            "arg".to_string(),
            Term::App {
                func: Box::new(Term::Var("Succ".into())),
                args: vec![Term::Var("q".into())],
            },
        );
        let substituted = subst_term_with(&body, &map);
        let Term::Match { arms, .. } = substituted else {
            panic!("expected match");
        };
        // The arm's binder must no longer be `q`, and its body must refer to the
        // renamed binder, so the outer `q` in the Zero arm stays free.
        let TermPattern::Ctor { bindings, .. } = &arms[1].pattern else {
            panic!("expected constructor pattern");
        };
        assert_ne!(bindings[0], "q");
        assert_eq!(arms[1].body, Term::Var(bindings[0].clone()));
        // The Zero arm has no binder: the inserted `Succ(q)` keeps the outer q.
        let Term::App { args, .. } = &arms[0].body else {
            panic!("expected Succ application");
        };
        assert_eq!(args[0], Term::Var("q".into()));
    }
}

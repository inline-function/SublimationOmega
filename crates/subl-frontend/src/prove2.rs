//! Prover v2: a small typed first-order resolution engine.
//!
//! This is intentionally a separate module from the legacy `prove` engine.
//! The surface lowering still produces `Prop` values; this module clausifies
//! them and searches for a refutation with a typed unifier.

use std::collections::{BTreeMap, BTreeSet};

use subl_ir::{Prop, PropKind, RelOp, Span, Term, TypeId, TypeTable};

use crate::prove::{prop_eq_ignore_span, subst_prop_with, subst_result, subst_self};

#[derive(Clone, Debug)]
struct Literal {
    positive: bool,
    atom: Prop,
}

impl Literal {
    fn new(positive: bool, atom: Prop) -> Self {
        Self { positive, atom }
    }

    fn key(&self) -> String {
        format!("{}:{:?}", self.positive, self.atom.kind)
    }
}

#[derive(Clone, Debug)]
struct Clause {
    literals: Vec<Literal>,
    source: ClauseSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClauseSource {
    Fact,
    NegatedGoal,
    Derived,
}

impl Clause {
    fn new(literals: Vec<Literal>, source: ClauseSource) -> Option<Self> {
        let mut seen = BTreeSet::new();
        let mut normalized = Vec::new();
        for literal in literals {
            let key = literal.key();
            if seen.insert(key) {
                normalized.push(literal);
            }
        }
        // A clause containing both A and ¬A is tautological.
        for (index, left) in normalized.iter().enumerate() {
            for right in normalized.iter().skip(index + 1) {
                if left.positive != right.positive && prop_eq_ignore_span(&left.atom, &right.atom) {
                    return None;
                }
            }
        }
        normalized.sort_by_key(Literal::key);
        Some(Self {
            literals: normalized,
            source,
        })
    }

    fn is_empty(&self) -> bool {
        self.literals.is_empty()
    }

    fn key(&self) -> String {
        self.literals
            .iter()
            .map(Literal::key)
            .collect::<Vec<_>>()
            .join("|")
    }

    fn apply(&self, subst: &BTreeMap<String, Term>) -> Self {
        Self {
            literals: self
                .literals
                .iter()
                .map(|literal| Literal {
                    positive: literal.positive,
                    atom: subst_prop_with(&literal.atom, subst),
                })
                .collect(),
            source: self.source,
        }
    }
}

/// A small NNF tree used before Skolemization and CNF.
#[derive(Clone, Debug)]
enum Nnf {
    Atom(bool, Prop),
    And(Vec<Nnf>),
    Or(Vec<Nnf>),
    All(String, TypeId, Box<Nnf>),
    Ex(String, TypeId, Box<Nnf>),
    True,
    False,
}

fn atom(sign: bool, prop: &Prop) -> Nnf {
    Nnf::Atom(sign, prop.clone())
}

/// Convert a proposition to negation normal form.
///
/// Quantifier binders are alpha-renamed immediately. This keeps Skolemization
/// and unification from accidentally capturing source-level names.
fn nnf(prop: &Prop, negated: bool, fresh: &mut u32) -> Nnf {
    match &prop.kind {
        PropKind::True => {
            if negated {
                Nnf::False
            } else {
                Nnf::True
            }
        }
        PropKind::False => {
            if negated {
                Nnf::True
            } else {
                Nnf::False
            }
        }
        PropKind::Atom(_)
        | PropKind::Rel { .. }
        | PropKind::TypeOf { .. }
        | PropKind::Companion { .. }
        | PropKind::Custom { .. } => atom(!negated, prop),
        PropKind::Not(inner) => nnf(inner, !negated, fresh),
        PropKind::And(left, right) => {
            if negated {
                Nnf::Or(vec![nnf(left, true, fresh), nnf(right, true, fresh)])
            } else {
                Nnf::And(vec![nnf(left, false, fresh), nnf(right, false, fresh)])
            }
        }
        PropKind::Or(left, right) => {
            if negated {
                Nnf::And(vec![nnf(left, true, fresh), nnf(right, true, fresh)])
            } else {
                Nnf::Or(vec![nnf(left, false, fresh), nnf(right, false, fresh)])
            }
        }
        PropKind::Implies(left, right) => {
            if negated {
                Nnf::And(vec![nnf(left, false, fresh), nnf(right, true, fresh)])
            } else {
                Nnf::Or(vec![nnf(left, true, fresh), nnf(right, false, fresh)])
            }
        }
        PropKind::Iff(left, right) => {
            if negated {
                Nnf::Or(vec![
                    Nnf::And(vec![nnf(left, false, fresh), nnf(right, true, fresh)]),
                    Nnf::And(vec![nnf(right, false, fresh), nnf(left, true, fresh)]),
                ])
            } else {
                Nnf::And(vec![
                    Nnf::Or(vec![nnf(left, true, fresh), nnf(right, false, fresh)]),
                    Nnf::Or(vec![nnf(right, true, fresh), nnf(left, false, fresh)]),
                ])
            }
        }
        PropKind::Forall { name, ty, body } => {
            let fresh_name = format!("__u{}", *fresh);
            *fresh += 1;
            let mut renaming = BTreeMap::new();
            renaming.insert(name.clone(), Term::Var(fresh_name.clone()));
            let body = subst_prop_with(body, &renaming);
            let inner = nnf(&body, negated, fresh);
            if negated {
                Nnf::Ex(fresh_name, *ty, Box::new(inner))
            } else {
                Nnf::All(fresh_name, *ty, Box::new(inner))
            }
        }
        PropKind::Exists { name, ty, body } => {
            let fresh_name = format!("__u{}", *fresh);
            *fresh += 1;
            let mut renaming = BTreeMap::new();
            renaming.insert(name.clone(), Term::Var(fresh_name.clone()));
            let body = subst_prop_with(body, &renaming);
            let inner = nnf(&body, negated, fresh);
            if negated {
                Nnf::All(fresh_name, *ty, Box::new(inner))
            } else {
                Nnf::Ex(fresh_name, *ty, Box::new(inner))
            }
        }
        // Proposition quantifiers are outside the first-order fragment. Keep
        // them opaque; the caller can fall back to the legacy engine if the
        // resulting clauses are too weak.
        PropKind::ForallProp { .. } | PropKind::ExistsProp { .. } => atom(!negated, prop),
    }
}

fn subst_nnf(formula: &Nnf, name: &str, replacement: &Term) -> Nnf {
    let mut map = BTreeMap::new();
    map.insert(name.to_string(), replacement.clone());
    subst_nnf_with(formula, &map)
}

fn subst_nnf_with(formula: &Nnf, map: &BTreeMap<String, Term>) -> Nnf {
    match formula {
        Nnf::Atom(sign, prop) => Nnf::Atom(*sign, subst_prop_with(prop, map)),
        Nnf::And(items) => Nnf::And(items.iter().map(|item| subst_nnf_with(item, map)).collect()),
        Nnf::Or(items) => Nnf::Or(items.iter().map(|item| subst_nnf_with(item, map)).collect()),
        Nnf::All(name, ty, body) => {
            let mut inner = map.clone();
            inner.remove(name);
            Nnf::All(name.clone(), *ty, Box::new(subst_nnf_with(body, &inner)))
        }
        Nnf::Ex(name, ty, body) => {
            let mut inner = map.clone();
            inner.remove(name);
            Nnf::Ex(name.clone(), *ty, Box::new(subst_nnf_with(body, &inner)))
        }
        Nnf::True => Nnf::True,
        Nnf::False => Nnf::False,
    }
}

fn skolemize(
    formula: &Nnf,
    universals: &mut Vec<Term>,
    fresh: &mut u32,
    type_facts: &mut Vec<Prop>,
) -> Nnf {
    match formula {
        Nnf::All(name, _ty, body) => {
            universals.push(Term::Var(name.clone()));
            let body = skolemize(body, universals, fresh, type_facts);
            universals.pop();
            body
        }
        Nnf::Ex(name, ty, body) => {
            let skolem_name = format!("__sk{}", *fresh);
            *fresh += 1;
            let replacement = if universals.is_empty() {
                Term::Var(skolem_name)
            } else {
                Term::App {
                    func: Box::new(Term::Var(skolem_name)),
                    args: universals.clone(),
                }
            };
            type_facts.push(Prop {
                kind: PropKind::TypeOf {
                    term: replacement.clone(),
                    ty: *ty,
                },
                span: Span::new(subl_ir::FileId(0), 0, 0),
            });
            let body = subst_nnf(body, name, &replacement);
            skolemize(&body, universals, fresh, type_facts)
        }
        Nnf::And(items) => Nnf::And(
            items
                .iter()
                .map(|item| skolemize(item, universals, fresh, type_facts))
                .collect(),
        ),
        Nnf::Or(items) => Nnf::Or(
            items
                .iter()
                .map(|item| skolemize(item, universals, fresh, type_facts))
                .collect(),
        ),
        Nnf::Atom(..) | Nnf::True | Nnf::False => formula.clone(),
    }
}

/// Convert NNF to CNF. `True` contributes no clauses; `False` is the empty
/// clause.
fn cnf(formula: &Nnf) -> Vec<Vec<Literal>> {
    match formula {
        Nnf::True => Vec::new(),
        Nnf::False => vec![Vec::new()],
        Nnf::Atom(sign, prop) => vec![vec![Literal::new(*sign, prop.clone())]],
        Nnf::And(items) => {
            let mut out = Vec::new();
            for item in items {
                out.extend(cnf(item));
            }
            out
        }
        Nnf::Or(items) => {
            let mut out = vec![Vec::new()];
            for item in items {
                let right = cnf(item);
                let mut next = Vec::new();
                for left_clause in &out {
                    for right_clause in &right {
                        let mut merged = left_clause.clone();
                        merged.extend(right_clause.iter().cloned());
                        next.push(merged);
                    }
                }
                out = next;
            }
            out
        }
        Nnf::All(..) | Nnf::Ex(..) => Vec::new(),
    }
}

fn clausify_fact(prop: &Prop, fresh: &mut u32) -> Vec<Clause> {
    let formula = nnf(prop, false, fresh);
    let mut type_facts = Vec::new();
    let formula = skolemize(&formula, &mut Vec::new(), fresh, &mut type_facts);
    let mut clauses: Vec<Clause> = cnf(&formula)
        .into_iter()
        .filter_map(|literals| Clause::new(literals, ClauseSource::Fact))
        .collect();
    for fact in type_facts {
        if let Some(clause) = Clause::new(vec![Literal::new(true, fact)], ClauseSource::Fact) {
            clauses.push(clause);
        }
    }
    clauses
}

fn clausify_goal(prop: &Prop, fresh: &mut u32) -> Vec<Clause> {
    let formula = nnf(prop, true, fresh);
    let mut type_facts = Vec::new();
    let formula = skolemize(&formula, &mut Vec::new(), fresh, &mut type_facts);
    let mut clauses: Vec<Clause> = cnf(&formula)
        .into_iter()
        .filter_map(|literals| Clause::new(literals, ClauseSource::NegatedGoal))
        .collect();
    for fact in type_facts {
        if let Some(clause) = Clause::new(vec![Literal::new(true, fact)], ClauseSource::Fact) {
            clauses.push(clause);
        }
    }
    clauses
}

fn is_uvar(name: &str) -> bool {
    name.starts_with("__u")
}

fn deref_term(term: &Term, subst: &BTreeMap<String, Term>) -> Term {
    match term {
        Term::Var(name) if is_uvar(name) => match subst.get(name) {
            Some(value) => deref_term(value, subst),
            None => term.clone(),
        },
        _ => term.clone(),
    }
}

fn occurs(name: &str, term: &Term) -> bool {
    match term {
        Term::Var(other) => other == name,
        Term::Nat(_)
        | Term::Rat(_, _)
        | Term::Str(_)
        | Term::Bool(_)
        | Term::Null
        | Term::SelfValue => false,
        Term::Add(left, right)
        | Term::Sub(left, right)
        | Term::Mul(left, right)
        | Term::Div(left, right) => occurs(name, left) || occurs(name, right),
        Term::App { func, args } => occurs(name, func) || args.iter().any(|arg| occurs(name, arg)),
        Term::Field { receiver, .. } => occurs(name, receiver),
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => occurs(name, cond) || occurs(name, then_branch) || occurs(name, else_branch),
        Term::Lambda { body, .. } => occurs(name, body),
        Term::Cmp { lhs, rhs, .. } => occurs(name, lhs) || occurs(name, rhs),
        Term::Match { scrutinee, arms } => {
            occurs(name, scrutinee)
                || arms.iter().any(|arm| {
                    arm.guard.as_ref().is_some_and(|guard| occurs(name, guard))
                        || occurs(name, &arm.body)
                })
        }
    }
}

fn unify_term(left: &Term, right: &Term, subst: &mut BTreeMap<String, Term>) -> bool {
    let left = deref_term(left, subst);
    let right = deref_term(right, subst);
    if left == right {
        return true;
    }
    match (&left, &right) {
        (Term::Var(name), _) if is_uvar(name) => {
            if occurs(name, &right) {
                return false;
            }
            subst.insert(name.clone(), right);
            true
        }
        (_, Term::Var(name)) if is_uvar(name) => {
            if occurs(name, &left) {
                return false;
            }
            subst.insert(name.clone(), left);
            true
        }
        (Term::Nat(a), Term::Nat(b)) => a == b,
        (Term::Rat(an, ad), Term::Rat(bn, bd)) => an == bn && ad == bd,
        (Term::Str(a), Term::Str(b)) => a == b,
        (Term::Bool(a), Term::Bool(b)) => a == b,
        (Term::Null, Term::Null) => true,
        (Term::SelfValue, Term::SelfValue) => true,
        (Term::Add(al, ar), Term::Add(bl, br))
        | (Term::Sub(al, ar), Term::Sub(bl, br))
        | (Term::Mul(al, ar), Term::Mul(bl, br))
        | (Term::Div(al, ar), Term::Div(bl, br)) => {
            unify_term(al, bl, subst) && unify_term(ar, br, subst)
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
                && unify_term(left_lhs, right_lhs, subst)
                && unify_term(left_rhs, right_rhs, subst)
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
                && unify_term(left_func, right_func, subst)
                && left_args
                    .iter()
                    .zip(right_args)
                    .all(|(left, right)| unify_term(left, right, subst))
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
        ) => left_name == right_name && unify_term(left_receiver, right_receiver, subst),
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
            unify_term(left_cond, right_cond, subst)
                && unify_term(left_then, right_then, subst)
                && unify_term(left_else, right_else, subst)
        }
        (
            Term::Lambda {
                params: left_params,
                body: left_body,
            },
            Term::Lambda {
                params: right_params,
                body: right_body,
            },
        ) => left_params == right_params && unify_term(left_body, right_body, subst),
        (Term::Match { .. }, Term::Match { .. }) => left == right,
        _ => false,
    }
}

fn unify_prop(left: &Prop, right: &Prop, subst: &mut BTreeMap<String, Term>) -> bool {
    match (&left.kind, &right.kind) {
        (PropKind::Atom(a), PropKind::Atom(b)) => a == b,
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
                && unify_term(left_lhs, right_lhs, subst)
                && unify_term(left_rhs, right_rhs, subst)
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
        ) => left_ty == right_ty && unify_term(left_term, right_term, subst),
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
                    .zip(right_args)
                    .all(|(left, right)| unify_term(left, right, subst))
        }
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
                    .zip(right_args)
                    .all(|(left, right)| unify_term(left, right, subst))
        }
        (PropKind::True, PropKind::True) | (PropKind::False, PropKind::False) => true,
        _ => false,
    }
}

fn collect_term_vars(term: &Term, out: &mut BTreeSet<String>) {
    match term {
        Term::Var(name) if is_uvar(name) => {
            out.insert(name.clone());
        }
        Term::Nat(_)
        | Term::Rat(_, _)
        | Term::Str(_)
        | Term::Bool(_)
        | Term::Null
        | Term::SelfValue
        | Term::Var(_) => {}
        Term::Add(left, right)
        | Term::Sub(left, right)
        | Term::Mul(left, right)
        | Term::Div(left, right)
        | Term::Cmp {
            lhs: left,
            rhs: right,
            ..
        } => {
            collect_term_vars(left, out);
            collect_term_vars(right, out);
        }
        Term::App { func, args } => {
            collect_term_vars(func, out);
            for arg in args {
                collect_term_vars(arg, out);
            }
        }
        Term::Field { receiver, .. } => collect_term_vars(receiver, out),
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_term_vars(cond, out);
            collect_term_vars(then_branch, out);
            collect_term_vars(else_branch, out);
        }
        Term::Lambda { body, .. } => collect_term_vars(body, out),
        Term::Match { scrutinee, arms } => {
            collect_term_vars(scrutinee, out);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    collect_term_vars(guard, out);
                }
                collect_term_vars(&arm.body, out);
            }
        }
    }
}

fn collect_prop_vars(prop: &Prop, out: &mut BTreeSet<String>) {
    match &prop.kind {
        PropKind::Atom(_) | PropKind::True | PropKind::False => {}
        PropKind::Rel { lhs, rhs, .. } => {
            collect_term_vars(lhs, out);
            collect_term_vars(rhs, out);
        }
        PropKind::TypeOf { term, .. } => collect_term_vars(term, out),
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => {
            collect_prop_vars(left, out);
            collect_prop_vars(right, out);
        }
        PropKind::Not(inner) => collect_prop_vars(inner, out),
        PropKind::Companion { args, .. } | PropKind::Custom { args, .. } => {
            for arg in args {
                collect_term_vars(arg, out);
            }
        }
        PropKind::Forall { body, .. }
        | PropKind::Exists { body, .. }
        | PropKind::ForallProp { body, .. }
        | PropKind::ExistsProp { body, .. } => collect_prop_vars(body, out),
    }
}

fn rename_clause(clause: &Clause, fresh: &mut u32) -> Clause {
    let mut vars = BTreeSet::new();
    for literal in &clause.literals {
        collect_prop_vars(&literal.atom, &mut vars);
    }
    if vars.is_empty() {
        return clause.clone();
    }
    let mut renaming = BTreeMap::new();
    for var in vars {
        renaming.insert(var, Term::Var(format!("__u{}", *fresh)));
        *fresh += 1;
    }
    clause.apply(&renaming)
}

fn resolve(left: &Clause, right: &Clause, fresh: &mut u32) -> Vec<Clause> {
    let left = rename_clause(left, fresh);
    let right = rename_clause(right, fresh);
    let mut out = Vec::new();
    for (left_index, left_literal) in left.literals.iter().enumerate() {
        for (right_index, right_literal) in right.literals.iter().enumerate() {
            if left_literal.positive == right_literal.positive {
                continue;
            }
            let mut subst = BTreeMap::new();
            if !unify_prop(&left_literal.atom, &right_literal.atom, &mut subst) {
                continue;
            }
            let mut literals = Vec::new();
            for (index, literal) in left.literals.iter().enumerate() {
                if index != left_index {
                    literals.push(Literal {
                        positive: literal.positive,
                        atom: subst_prop_with(&literal.atom, &subst),
                    });
                }
            }
            for (index, literal) in right.literals.iter().enumerate() {
                if index != right_index {
                    literals.push(Literal {
                        positive: literal.positive,
                        atom: subst_prop_with(&literal.atom, &subst),
                    });
                }
            }
            if let Some(clause) = Clause::new(literals, ClauseSource::Derived) {
                out.push(clause);
            }
        }
    }
    out
}

fn factor(clause: &Clause, fresh: &mut u32) -> Vec<Clause> {
    let clause = rename_clause(clause, fresh);
    let mut out = Vec::new();
    for (index, left) in clause.literals.iter().enumerate() {
        for right in clause.literals.iter().skip(index + 1) {
            if left.positive != right.positive {
                continue;
            }
            let mut subst = BTreeMap::new();
            if !unify_prop(&left.atom, &right.atom, &mut subst) {
                continue;
            }
            let literals = clause
                .literals
                .iter()
                .enumerate()
                .filter(|(other, _)| *other != index)
                .map(|(_, literal)| Literal {
                    positive: literal.positive,
                    atom: subst_prop_with(&literal.atom, &subst),
                })
                .collect();
            if let Some(factored) = Clause::new(literals, ClauseSource::Derived) {
                out.push(factored);
            }
        }
    }
    out
}

fn collect_term_symbols(term: &Term, out: &mut BTreeSet<String>) {
    match term {
        Term::App { func, args } => {
            if let Term::Var(name) = func.as_ref() {
                out.insert(name.rsplit('.').next().unwrap_or(name).to_string());
            }
            collect_term_symbols(func, out);
            for arg in args {
                collect_term_symbols(arg, out);
            }
        }
        Term::Add(left, right)
        | Term::Sub(left, right)
        | Term::Mul(left, right)
        | Term::Div(left, right)
        | Term::Cmp {
            lhs: left,
            rhs: right,
            ..
        } => {
            collect_term_symbols(left, out);
            collect_term_symbols(right, out);
        }
        Term::Field { receiver, name } => {
            out.insert(name.clone());
            collect_term_symbols(receiver, out);
        }
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_term_symbols(cond, out);
            collect_term_symbols(then_branch, out);
            collect_term_symbols(else_branch, out);
        }
        Term::Lambda { body, .. } => collect_term_symbols(body, out),
        Term::Match { scrutinee, arms } => {
            collect_term_symbols(scrutinee, out);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    collect_term_symbols(guard, out);
                }
                collect_term_symbols(&arm.body, out);
            }
        }
        Term::Var(_)
        | Term::Nat(_)
        | Term::Rat(_, _)
        | Term::Str(_)
        | Term::Bool(_)
        | Term::Null
        | Term::SelfValue => {}
    }
}

fn collect_prop_symbols(prop: &Prop, out: &mut BTreeSet<String>) {
    match &prop.kind {
        PropKind::Atom(name) => {
            out.insert(name.rsplit('.').next().unwrap_or(name).to_string());
        }
        PropKind::True | PropKind::False => {}
        PropKind::Rel { lhs, rhs, .. } => {
            collect_term_symbols(lhs, out);
            collect_term_symbols(rhs, out);
        }
        PropKind::TypeOf { term, .. } => collect_term_symbols(term, out),
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => {
            collect_prop_symbols(left, out);
            collect_prop_symbols(right, out);
        }
        PropKind::Not(inner) => collect_prop_symbols(inner, out),
        PropKind::Companion { name, args, .. } => {
            out.insert(name.rsplit('.').next().unwrap_or(name).to_string());
            for arg in args {
                collect_term_symbols(arg, out);
            }
        }
        PropKind::Custom { name, args } => {
            out.insert(name.clone());
            for arg in args {
                collect_term_symbols(arg, out);
            }
        }
        PropKind::Forall { body, .. }
        | PropKind::Exists { body, .. }
        | PropKind::ForallProp { body, .. }
        | PropKind::ExistsProp { body, .. } => collect_prop_symbols(body, out),
    }
}

fn fact_symbols(prop: &Prop) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    collect_prop_symbols(prop, &mut out);
    out
}

fn select_relevant_facts(facts: &[Prop], goal: &Prop) -> Vec<Prop> {
    let mut wanted = fact_symbols(goal);
    let mut selected = Vec::new();
    let mut used = vec![false; facts.len()];
    loop {
        let mut changed = false;
        for (index, fact) in facts.iter().enumerate() {
            if used[index] {
                continue;
            }
            let unit_theory = matches!(fact.kind, PropKind::TypeOf { .. } | PropKind::Rel { .. });
            let symbols = fact_symbols(fact);
            let relevant = unit_theory
                || symbols.is_empty()
                || symbols.iter().any(|symbol| wanted.contains(symbol));
            if relevant {
                used[index] = true;
                selected.push(fact.clone());
                wanted.extend(symbols);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    selected
}

fn is_supported(prop: &Prop) -> bool {
    !matches!(
        &prop.kind,
        PropKind::ForallProp { .. } | PropKind::ExistsProp { .. }
    )
}

fn collect_var_equalities(facts: &[Prop]) -> BTreeMap<String, Term> {
    let mut out = BTreeMap::new();
    for fact in facts {
        if let PropKind::Rel {
            op: RelOp::Eq,
            lhs: Term::Var(name),
            rhs,
        } = &fact.kind
        {
            if !is_uvar(name) && !out.contains_key(name) {
                out.insert(name.clone(), rhs.clone());
            }
        }
    }
    out
}

fn rewrite_companion_results(facts: &[Prop]) -> Vec<Prop> {
    let mut out = Vec::with_capacity(facts.len());
    for fact in facts {
        match &fact.kind {
            PropKind::Implies(left, right) => {
                if let PropKind::Companion { name, args, .. } = &left.kind {
                    let function = if name.contains('[') {
                        name.rsplit('.').next().unwrap_or(name)
                    } else {
                        name
                    };
                    let result = Term::App {
                        func: Box::new(Term::Var(function.to_string())),
                        args: args.clone(),
                    };
                    out.push(Prop {
                        kind: PropKind::Implies(
                            left.clone(),
                            Box::new(subst_result(right, &result)),
                        ),
                        span: fact.span,
                    });
                    continue;
                }
                out.push(fact.clone());
            }
            _ => out.push(fact.clone()),
        }
    }
    out
}

fn is_pure_propositional(prop: &Prop) -> bool {
    match &prop.kind {
        PropKind::Atom(_) | PropKind::True | PropKind::False => true,
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => is_pure_propositional(left) && is_pure_propositional(right),
        PropKind::Not(inner) => is_pure_propositional(inner),
        _ => false,
    }
}

fn prove_theory(
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    // The migration boundary: pure propositional goals use the clause kernel;
    // arithmetic, types, quantifiers, companions, and membership go through the
    // existing theory implementations until they are ported clause-by-clause.
    // `False` goals need either a contradiction check or a theory certificate;
    // the legacy engine already owns both.
    if matches!(goal.kind, PropKind::False) {
        return crate::prove::legacy_prove_with_types(types, facts, goal, self_term, nat_ty);
    }
    if is_pure_propositional(goal) {
        return false;
    }
    crate::prove::legacy_prove_with_types(types, facts, goal, self_term, nat_ty)
}

fn prove_resolution(
    types: Option<&TypeTable>,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    if !is_supported(goal) || facts.iter().any(|fact| !is_supported(fact)) {
        return false;
    }
    if matches!(goal.kind, PropKind::False) {
        return match types {
            Some(types) => {
                crate::prove::legacy_prove_with_types(types, facts, goal, self_term, nat_ty)
            }
            None => crate::prove::legacy_prove(facts, goal, self_term, nat_ty),
        };
    }
    if let Some(types) = types {
        if prove_theory(types, facts, goal, self_term, nat_ty) {
            return true;
        }
    } else if !is_pure_propositional(goal)
        && crate::prove::legacy_prove(facts, goal, self_term, nat_ty)
    {
        return true;
    }

    let goal = subst_self(goal, self_term);
    let facts: Vec<Prop> = facts
        .iter()
        .map(|fact| subst_self(fact, self_term))
        .collect();
    if facts.iter().any(|fact| prop_eq_ignore_span(fact, &goal)) {
        return true;
    }
    let equalities = collect_var_equalities(&facts);
    let goal = subst_prop_with(&goal, &equalities);
    let facts: Vec<Prop> = facts
        .iter()
        .map(|fact| subst_prop_with(fact, &equalities))
        .collect();
    let facts = rewrite_companion_results(&facts);
    let facts = select_relevant_facts(&facts, &goal);

    if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
        eprintln!("[prover2] start goal={goal:?}");
        eprintln!("[prover2] start facts={}", facts.len());
    }

    let mut fresh = 0u32;
    let mut active: Vec<Clause> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();

    for fact in facts {
        for clause in clausify_fact(&fact, &mut fresh) {
            if clause.is_empty() {
                return true;
            }
            if seen.insert(clause.key()) {
                active.push(clause);
            }
        }
    }
    if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
        eprintln!("[prover2] clauses={}", active.len());
    }

    let mut queue: Vec<Clause> = Vec::new();
    for clause in clausify_goal(&goal, &mut fresh) {
        if clause.is_empty() {
            return true;
        }
        queue.push(clause);
    }
    if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
        eprintln!("[prover2] fact clauses: {}", active.len());
        eprintln!("[prover2] goal clauses: {}", queue.len());
    }

    let max_steps = 16usize;
    let max_clauses = 128usize;
    for step in 0..max_steps {
        if std::env::var_os("SUBL_PROOF_TRACE").is_some() && step % 8 == 0 {
            eprintln!(
                "[prover2] step {step} active={} queue={} seen={}",
                active.len(),
                queue.len(),
                seen.len()
            );
        }
        if active.len() + queue.len() > max_clauses {
            return false;
        }
        let Some(clause) = queue.pop() else {
            return false;
        };
        if clause.is_empty() {
            return true;
        }
        if !seen.insert(clause.key()) {
            continue;
        }

        for other in &active {
            for derived in resolve(&clause, other, &mut fresh) {
                if derived.is_empty() {
                    return true;
                }
                if !seen.contains(&derived.key()) {
                    queue.push(derived);
                }
            }
        }
        for derived in factor(&clause, &mut fresh) {
            if derived.is_empty() {
                return true;
            }
            if !seen.contains(&derived.key()) {
                queue.push(derived);
            }
        }
        active.push(clause);
    }
    false
}

/// Public entry point for the v2 engine.
pub fn prove_with_types(
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    prove_resolution(Some(types), facts, goal, self_term, nat_ty)
}

/// V2-only entry point, used by differential tests and the
/// `SUBL_PROVER=resolution` mode.
pub fn prove_resolution_only(
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    prove_resolution(Some(types), facts, goal, self_term, nat_ty)
}

pub fn prove(facts: &[Prop], goal: &Prop, self_term: Option<&Term>, nat_ty: TypeId) -> bool {
    prove_resolution(None, facts, goal, self_term, nat_ty)
}

#[cfg(test)]
mod tests {
    use super::*;
    use subl_ir::{FileId, Span};

    fn atom(name: &str) -> Prop {
        Prop {
            kind: PropKind::Atom(name.to_string()),
            span: Span::new(FileId(0), 0, 0),
        }
    }

    fn implies(left: Prop, right: Prop) -> Prop {
        Prop {
            kind: PropKind::Implies(Box::new(left), Box::new(right)),
            span: Span::new(FileId(0), 0, 0),
        }
    }

    #[test]
    fn resolution_proves_modus_ponens() {
        let p = atom("p");
        let q = atom("q");
        assert!(prove_resolution(
            None,
            &[p.clone(), implies(p, q.clone())],
            &q,
            None,
            TypeId(0)
        ));
    }

    #[test]
    fn resolution_proves_conjunction_goal() {
        let p = atom("p");
        let q = atom("q");
        let goal = Prop {
            kind: PropKind::And(Box::new(p.clone()), Box::new(q.clone())),
            span: Span::new(FileId(0), 0, 0),
        };
        assert!(prove_resolution(None, &[p, q], &goal, None, TypeId(0)));
    }

    #[test]
    fn resolution_rejects_unrelated_atom() {
        let p = atom("p");
        let q = atom("q");
        assert!(!prove_resolution(None, &[p], &q, None, TypeId(0)));
    }

    #[test]
    fn resolution_proves_disjunction_goal() {
        let p = atom("p");
        let q = atom("q");
        let goal = Prop {
            kind: PropKind::Or(Box::new(p.clone()), Box::new(q)),
            span: Span::new(FileId(0), 0, 0),
        };
        assert!(prove_resolution(None, &[p], &goal, None, TypeId(0)));
    }
}

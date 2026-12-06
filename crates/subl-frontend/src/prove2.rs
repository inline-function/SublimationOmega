//! Prover v2: typed first-order proof search with three independent engines.
//!
//! * [`engines::forward_engine`] — forward closure by unit propagation and
//!   hyperresolution.
//! * [`engines::backward_engine`] — goal-directed SLD-style backward chaining
//!   over the definite clause fragment.
//! * [`engines::resolution_engine`] — set-of-support binary resolution with
//!   factoring.
//!
//! `Strategy` selects an engine or composes all three in `Auto`. The surface
//! lowering still produces `Prop` values; this module clausifies them and
//! searches for a refutation with a typed unifier.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

use subl_ir::{Prim, Prop, PropKind, RelOp, Span, Term, Type, TypeId, TypeTable};

use crate::lower::is_subtype;
use crate::prove::{
    farkas_certificates, prop_eq_ignore_span, ring_prove, simp_prove, subst_prop_with,
    subst_result, subst_self, subst_term_with,
};

mod engines;

pub use engines::{EngineReport, Limits};

/// Which proof strategy an entry point runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strategy {
    /// Theory rules, then forward chaining, then backward chaining, then
    /// resolution. This is the default.
    Auto,
    /// Forward chaining engine only (plus auxiliary theory rules).
    Forward,
    /// Backward chaining engine only (plus auxiliary theory rules).
    Backward,
    /// Resolution engine only (plus auxiliary theory rules).
    Resolution,
}

#[derive(Clone, Copy, Debug)]
pub struct ProofTask<'a> {
    pub facts: &'a [Prop],
    pub goal: &'a Prop,
    pub strategy: Strategy,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailureInfo {
    pub strategy: Strategy,
    pub facts: usize,
    pub goal: String,
    pub reason: &'static str,
}

thread_local! {
    static PROTECTED_TERMS: RefCell<Vec<Term>> = const { RefCell::new(Vec::new()) };
    static REWRITE_STEP_LIMIT: Cell<usize> = const { Cell::new(128) };
    static REWRITE_SIZE_LIMIT: Cell<usize> = const { Cell::new(512) };
    static ACTIVE_STRATEGY: Cell<Strategy> = const { Cell::new(Strategy::Auto) };
    static PROOF_CACHE: RefCell<BTreeMap<String, bool>> = const { RefCell::new(BTreeMap::new()) };
    static PROOF_CACHE_HITS: Cell<usize> = const { Cell::new(0) };
    static PROOF_CACHE_MISSES: Cell<usize> = const { Cell::new(0) };
    static LAST_FAILURE: RefCell<Option<FailureInfo>> = const { RefCell::new(None) };
}

pub fn clear_proof_cache() {
    PROOF_CACHE.with(|cache| cache.borrow_mut().clear());
    PROOF_CACHE_HITS.with(|hits| hits.set(0));
    PROOF_CACHE_MISSES.with(|misses| misses.set(0));
    LAST_FAILURE.with(|failure| *failure.borrow_mut() = None);
}

pub fn proof_cache_stats() -> (usize, usize) {
    (
        PROOF_CACHE_HITS.with(Cell::get),
        PROOF_CACHE_MISSES.with(Cell::get),
    )
}

pub fn last_failure() -> Option<FailureInfo> {
    LAST_FAILURE.with(|failure| failure.borrow().clone())
}

fn record_failure(failure: FailureInfo) {
    LAST_FAILURE.with(|slot| *slot.borrow_mut() = Some(failure));
}

fn current_strategy() -> Strategy {
    ACTIVE_STRATEGY.with(Cell::get)
}

fn with_strategy<R>(strategy: Strategy, f: impl FnOnce() -> R) -> R {
    ACTIVE_STRATEGY.with(|slot| {
        let previous = slot.replace(strategy);
        let result = f();
        slot.replace(previous);
        result
    })
}

fn with_rewrite_limits<R>(steps: usize, size: usize, f: impl FnOnce() -> R) -> R {
    REWRITE_STEP_LIMIT.with(|slot| {
        REWRITE_SIZE_LIMIT.with(|size_slot| {
            let previous_steps = slot.replace(steps);
            let previous_size = size_slot.replace(size);
            let result = f();
            slot.replace(previous_steps);
            size_slot.replace(previous_size);
            result
        })
    })
}

fn with_protected_terms<R>(terms: &[Term], f: impl FnOnce() -> R) -> R {
    PROTECTED_TERMS.with(|slot| {
        let previous = slot.replace(terms.to_vec());
        let result = f();
        slot.replace(previous);
        result
    })
}

fn is_protected_term(term: &Term) -> bool {
    PROTECTED_TERMS.with(|slot| {
        slot.borrow().iter().any(|protected| {
            let mut subst = BTreeMap::new();
            unify_term(term, protected, &mut subst)
        })
    })
}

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
        // them opaque so the clausifier does not invent first-order meaning
        // for a higher-order statement.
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
        PropKind::Rel { op, lhs, rhs } => {
            out.insert(format!("rel:{op:?}"));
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
    if std::env::var_os("SUBL_NO_RELEVANCE").is_some() {
        return facts.to_vec();
    }
    let mut wanted = fact_symbols(goal);
    let mut selected = Vec::new();
    let mut used = vec![false; facts.len()];
    loop {
        let mut changed = false;
        for (index, fact) in facts.iter().enumerate() {
            if used[index] {
                continue;
            }
            let unit_theory = matches!(
                fact.kind,
                PropKind::TypeOf { .. } | PropKind::Rel { .. } | PropKind::Companion { .. }
            );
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

fn subst_value_equalities(prop: &Prop, map: &BTreeMap<String, Term>) -> Prop {
    if map.is_empty() {
        return prop.clone();
    }
    let kind = match &prop.kind {
        // Static type facts are not value substitutions: replacing `i` with a
        // narrower literal would make `i : Nat` provable for a declared `Int`.
        PropKind::TypeOf { .. } => return prop.clone(),
        PropKind::Rel { op, lhs, rhs } => PropKind::Rel {
            op: *op,
            lhs: subst_term_with(lhs, map),
            rhs: subst_term_with(rhs, map),
        },
        PropKind::And(left, right) => PropKind::And(
            Box::new(subst_value_equalities(left, map)),
            Box::new(subst_value_equalities(right, map)),
        ),
        PropKind::Or(left, right) => PropKind::Or(
            Box::new(subst_value_equalities(left, map)),
            Box::new(subst_value_equalities(right, map)),
        ),
        PropKind::Implies(left, right) => PropKind::Implies(
            Box::new(subst_value_equalities(left, map)),
            Box::new(subst_value_equalities(right, map)),
        ),
        PropKind::Iff(left, right) => PropKind::Iff(
            Box::new(subst_value_equalities(left, map)),
            Box::new(subst_value_equalities(right, map)),
        ),
        PropKind::Not(inner) => PropKind::Not(Box::new(subst_value_equalities(inner, map))),
        PropKind::Forall { name, ty, body } => PropKind::Forall {
            name: name.clone(),
            ty: *ty,
            body: Box::new(subst_value_equalities(body, map)),
        },
        PropKind::Exists { name, ty, body } => PropKind::Exists {
            name: name.clone(),
            ty: *ty,
            body: Box::new(subst_value_equalities(body, map)),
        },
        PropKind::ForallProp { name, body } => PropKind::ForallProp {
            name: name.clone(),
            body: Box::new(subst_value_equalities(body, map)),
        },
        PropKind::ExistsProp { name, body } => PropKind::ExistsProp {
            name: name.clone(),
            body: Box::new(subst_value_equalities(body, map)),
        },
        PropKind::Companion {
            name,
            type_args,
            args,
        } => PropKind::Companion {
            name: name.clone(),
            type_args: type_args.clone(),
            args: args.iter().map(|arg| subst_term_with(arg, map)).collect(),
        },
        PropKind::Custom { name, args } => PropKind::Custom {
            name: name.clone(),
            args: args.iter().map(|arg| subst_term_with(arg, map)).collect(),
        },
        PropKind::Atom(_) | PropKind::True | PropKind::False => return prop.clone(),
    };
    Prop {
        kind,
        span: prop.span,
    }
}

fn subst_value_equalities_fixpoint(prop: &Prop, map: &BTreeMap<String, Term>) -> Prop {
    let mut current = prop.clone();
    for _ in 0..4 {
        let next = subst_value_equalities(&current, map);
        if prop_eq_ignore_span(&next, &current) {
            break;
        }
        current = next;
    }
    current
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

fn arithmetic_prove(facts: &[Prop], goal: &Prop, self_term: Option<&Term>) -> bool {
    farkas_certificates(facts, goal, self_term).is_some() || ring_prove(goal) || simp_prove(goal)
}

#[derive(Clone)]
struct EqRule {
    lhs: Term,
    rhs: Term,
}

fn collect_eq_rules(prop: &Prop, rules: &mut Vec<EqRule>, fresh: &mut u32) {
    match &prop.kind {
        PropKind::Forall { name, body, .. } => {
            let marker = format!("__u{}", *fresh);
            *fresh += 1;
            let mut map = BTreeMap::new();
            map.insert(name.clone(), Term::Var(marker));
            let body = subst_prop_with(body, &map);
            collect_eq_rules(&body, rules, fresh);
        }
        PropKind::Rel {
            op: RelOp::Eq,
            lhs,
            rhs,
        } => {
            // Only function-headed equations are safe definitional rewrite
            // rules. A bare-variable equation would rewrite every term.
            if matches!(lhs, Term::App { func, .. } if matches!(func.as_ref(), Term::Var(name) if !is_uvar(name)))
            {
                rules.push(EqRule {
                    lhs: lhs.clone(),
                    rhs: rhs.clone(),
                });
            }
        }
        PropKind::And(left, right) => {
            collect_eq_rules(left, rules, fresh);
            collect_eq_rules(right, rules, fresh);
        }
        // Induction hypotheses arrive as `(x : T) → a = b`; the type premise
        // scopes the equation to the induction domain and can be dropped for
        // rewriting within that domain.
        PropKind::Implies(premise, conclusion)
            if matches!(
                &premise.kind,
                PropKind::TypeOf {
                    term: Term::Var(_),
                    ..
                }
            ) =>
        {
            collect_eq_rules(conclusion, rules, fresh);
        }
        _ => {}
    }
}

fn eval_nat(term: &Term) -> Option<u64> {
    match term {
        Term::Nat(value) => Some(*value),
        Term::Add(left, right) => Some(eval_nat(left)? + eval_nat(right)?),
        Term::Sub(left, right) => Some(eval_nat(left)?.saturating_sub(eval_nat(right)?)),
        Term::Mul(left, right) => Some(eval_nat(left)? * eval_nat(right)?),
        Term::Div(left, right) => {
            let divisor = eval_nat(right)?;
            (divisor != 0).then(|| eval_nat(left).unwrap_or(0) / divisor)
        }
        _ => None,
    }
}

fn eval_rat(term: &Term) -> Option<(i64, i64)> {
    match term {
        Term::Nat(value) => Some((*value as i64, 1)),
        Term::Rat(numerator, denominator) => {
            (*denominator != 0).then_some((*numerator, *denominator))
        }
        _ => None,
    }
}

fn eval_bool(term: &Term) -> Option<bool> {
    match term {
        Term::Bool(value) => Some(*value),
        Term::Cmp { op, lhs, rhs } => {
            if let (Some(left), Some(right)) = (eval_nat(lhs), eval_nat(rhs)) {
                return Some(match op {
                    RelOp::Eq => left == right,
                    RelOp::Ne => left != right,
                    RelOp::Lt => left < right,
                    RelOp::Le => left <= right,
                    RelOp::Gt => left > right,
                    RelOp::Ge => left >= right,
                });
            }
            if let (Some((ln, ld)), Some((rn, rd))) = (eval_rat(lhs), eval_rat(rhs)) {
                let left = (ln as i128) * (rd as i128);
                let right = (rn as i128) * (ld as i128);
                return Some(match op {
                    RelOp::Eq => left == right,
                    RelOp::Ne => left != right,
                    RelOp::Lt => left < right,
                    RelOp::Le => left <= right,
                    RelOp::Gt => left > right,
                    RelOp::Ge => left >= right,
                });
            }
            match (lhs.as_ref(), rhs.as_ref()) {
                (Term::Str(left), Term::Str(right)) => Some(match op {
                    RelOp::Eq => left == right,
                    RelOp::Ne => left != right,
                    _ => return None,
                }),
                (Term::Bool(left), Term::Bool(right)) => Some(match op {
                    RelOp::Eq => left == right,
                    RelOp::Ne => left != right,
                    _ => return None,
                }),
                _ => None,
            }
        }
        _ => None,
    }
}

fn match_ground_pattern(
    pattern: &subl_ir::TermPattern,
    scrutinee: &Term,
    bindings: &mut BTreeMap<String, Term>,
) -> bool {
    use subl_ir::TermPattern;
    match pattern {
        TermPattern::Wild => true,
        TermPattern::Bind(name) => {
            if name != "_" {
                bindings.insert(name.clone(), scrutinee.clone());
            }
            true
        }
        TermPattern::Ctor {
            name,
            bindings: bound,
        } => {
            let pattern_name = name.rsplit('.').next().unwrap_or(name);
            if let Term::Var(constructor) = scrutinee {
                return bound.is_empty()
                    && constructor.rsplit('.').next().unwrap_or(constructor) == pattern_name;
            }
            let Term::App { func, args } = scrutinee else {
                return false;
            };
            let Term::Var(constructor) = func.as_ref() else {
                return false;
            };
            if constructor.rsplit('.').next().unwrap_or(constructor) != pattern_name {
                return false;
            }
            if args.len() != bound.len() {
                return false;
            }
            for (binding, arg) in bound.iter().zip(args) {
                if binding != "_" {
                    bindings.insert(binding.clone(), arg.clone());
                }
            }
            true
        }
        TermPattern::Nat(value) => matches!(scrutinee, Term::Nat(actual) if actual == value),
        TermPattern::Str(value) => matches!(scrutinee, Term::Str(actual) if actual == value),
        TermPattern::Bool(value) => matches!(scrutinee, Term::Bool(actual) if actual == value),
    }
}

/// Reduce constructor matches, conditionals, comparisons, and literal
/// arithmetic. This is the evaluation half of definitional unfolding: rules
/// rewrite a call such as `describe(Pos(1))` to a `Match`, and this function
/// picks the arm.
fn reduce_term(term: &Term, depth: usize) -> Term {
    if depth > 256 {
        return term.clone();
    }
    match term {
        Term::Add(left, right) => {
            let left = reduce_term(left, depth + 1);
            let right = reduce_term(right, depth + 1);
            match (eval_nat(&left), eval_nat(&right)) {
                (Some(left), Some(right)) => Term::Nat(left + right),
                _ => Term::Add(Box::new(left), Box::new(right)),
            }
        }
        Term::Sub(left, right) => {
            let left = reduce_term(left, depth + 1);
            let right = reduce_term(right, depth + 1);
            match (eval_nat(&left), eval_nat(&right)) {
                (Some(left), Some(right)) => Term::Nat(left.saturating_sub(right)),
                _ => Term::Sub(Box::new(left), Box::new(right)),
            }
        }
        Term::Mul(left, right) => {
            let left = reduce_term(left, depth + 1);
            let right = reduce_term(right, depth + 1);
            match (eval_nat(&left), eval_nat(&right)) {
                (Some(left), Some(right)) => Term::Nat(left * right),
                _ => Term::Mul(Box::new(left), Box::new(right)),
            }
        }
        Term::Div(left, right) => {
            let left = reduce_term(left, depth + 1);
            let right = reduce_term(right, depth + 1);
            match (eval_nat(&left), eval_nat(&right)) {
                (Some(_), Some(0)) => Term::Div(Box::new(left), Box::new(right)),
                (Some(left), Some(right)) => Term::Nat(left / right),
                _ => Term::Div(Box::new(left), Box::new(right)),
            }
        }
        Term::App { func, args } => {
            let func = reduce_term(func, depth + 1);
            let args: Vec<Term> = args.iter().map(|arg| reduce_term(arg, depth + 1)).collect();
            // Lift a symbolic conditional out of the call so the prover can
            // case-split on it: `f(if c then a else b) = if c then f(a) else f(b)`.
            if let Some((index, cond, then_branch, else_branch)) =
                args.iter().enumerate().find_map(|(index, arg)| match arg {
                    Term::If {
                        cond,
                        then_branch,
                        else_branch,
                    } => Some((
                        index,
                        (**cond).clone(),
                        (**then_branch).clone(),
                        (**else_branch).clone(),
                    )),
                    _ => None,
                })
            {
                let apply = |branch: Term| {
                    let mut args = args.clone();
                    args[index] = branch;
                    reduce_term(
                        &Term::App {
                            func: Box::new(func.clone()),
                            args,
                        },
                        depth + 1,
                    )
                };
                return Term::If {
                    cond: Box::new(cond),
                    then_branch: Box::new(apply(then_branch)),
                    else_branch: Box::new(apply(else_branch)),
                };
            }
            Term::App {
                func: Box::new(func),
                args,
            }
        }
        Term::Field { receiver, name } => Term::Field {
            receiver: Box::new(reduce_term(receiver, depth + 1)),
            name: name.clone(),
        },
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let cond = reduce_term(cond, depth + 1);
            match eval_bool(&cond) {
                Some(true) => reduce_term(then_branch, depth + 1),
                Some(false) => reduce_term(else_branch, depth + 1),
                None => Term::If {
                    cond: Box::new(cond),
                    then_branch: Box::new(reduce_term(then_branch, depth + 1)),
                    else_branch: Box::new(reduce_term(else_branch, depth + 1)),
                },
            }
        }
        Term::Cmp { op, lhs, rhs } => {
            let lhs = reduce_term(lhs, depth + 1);
            let rhs = reduce_term(rhs, depth + 1);
            match eval_bool(&Term::Cmp {
                op: *op,
                lhs: Box::new(lhs.clone()),
                rhs: Box::new(rhs.clone()),
            }) {
                Some(value) => Term::Bool(value),
                None => Term::Cmp {
                    op: *op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
            }
        }
        Term::Lambda { params, body } => Term::Lambda {
            params: params.clone(),
            body: Box::new(reduce_term(body, depth + 1)),
        },
        Term::Match { scrutinee, arms } => {
            let scrutinee = reduce_term(scrutinee, depth + 1);
            for arm in arms {
                let mut bindings = BTreeMap::new();
                if !match_ground_pattern(&arm.pattern, &scrutinee, &mut bindings) {
                    continue;
                }
                if let Some(guard) = &arm.guard {
                    let guard = reduce_term(&subst_term_with(guard, &bindings), depth + 1);
                    if eval_bool(&guard) != Some(true) {
                        continue;
                    }
                }
                return reduce_term(&subst_term_with(&arm.body, &bindings), depth + 1);
            }
            Term::Match {
                scrutinee: Box::new(scrutinee),
                arms: arms.clone(),
            }
        }
        Term::Nat(_)
        | Term::Rat(_, _)
        | Term::Str(_)
        | Term::Bool(_)
        | Term::Null
        | Term::Var(_)
        | Term::SelfValue => term.clone(),
    }
}

fn term_size(term: &Term) -> usize {
    match term {
        Term::Add(left, right)
        | Term::Sub(left, right)
        | Term::Mul(left, right)
        | Term::Div(left, right)
        | Term::Cmp {
            lhs: left,
            rhs: right,
            ..
        } => 1 + term_size(left) + term_size(right),
        Term::App { func, args } => 1 + term_size(func) + args.iter().map(term_size).sum::<usize>(),
        Term::Field { receiver, .. } => 1 + term_size(receiver),
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => 1 + term_size(cond) + term_size(then_branch) + term_size(else_branch),
        Term::Lambda { body, .. } => 1 + term_size(body),
        Term::Match { scrutinee, arms } => {
            1 + term_size(scrutinee)
                + arms
                    .iter()
                    .map(|arm| {
                        term_size(&arm.body) + arm.guard.as_ref().map(term_size).unwrap_or(0)
                    })
                    .sum::<usize>()
        }
        _ => 1,
    }
}

fn is_constructor_name(name: &str) -> bool {
    let short = name.rsplit('.').next().unwrap_or(name);
    short
        .chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_uppercase())
}

fn rule_is_generic(rule: &EqRule) -> bool {
    matches!(
        &rule.lhs,
        Term::App { args, .. }
            if !args.is_empty()
                && args.iter().all(|arg| matches!(arg, Term::Var(name) if is_uvar(name)))
    )
}

fn generic_rule_should_wait(term: &Term) -> bool {
    match term {
        Term::App { args, .. } => args.iter().any(|arg| {
            matches!(
                arg,
                Term::App { func, .. }
                    if matches!(func.as_ref(), Term::Var(name) if !is_constructor_name(name))
            ) || matches!(arg, Term::Match { .. })
        }),
        _ => false,
    }
}

fn rewrite_root_once(term: &Term, rules: &[EqRule]) -> Option<Term> {
    if is_protected_term(term) {
        return None;
    }
    for rule in rules {
        if rule_is_generic(rule) && generic_rule_should_wait(term) {
            continue;
        }
        let mut subst = BTreeMap::new();
        if unify_term(term, &rule.lhs, &mut subst) {
            let next = subst_term_with(&rule.rhs, &subst);
            if next != *term && term_size(&next) <= REWRITE_SIZE_LIMIT.with(Cell::get) {
                return Some(next);
            }
        }
    }
    None
}

fn rewrite_once(term: &Term, rules: &[EqRule], depth: usize) -> Option<Term> {
    if depth > 256 || is_protected_term(term) {
        return None;
    }
    if let Some(next) = rewrite_root_once(term, rules) {
        return Some(next);
    }
    match term {
        Term::App { func, args } => {
            if matches!(
                func.as_ref(),
                Term::Var(name) if is_constructor_name(name)
            ) {
                return None;
            }
            if let Some(func) = rewrite_once(func, rules, depth + 1) {
                return Some(Term::App {
                    func: Box::new(func),
                    args: args.clone(),
                });
            }
            for (index, arg) in args.iter().enumerate() {
                if let Some(arg) = rewrite_once(arg, rules, depth + 1) {
                    let mut args = args.clone();
                    args[index] = arg;
                    return Some(Term::App {
                        func: func.clone(),
                        args,
                    });
                }
            }
            None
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
            if let Some(left) = rewrite_once(left, rules, depth + 1) {
                let rebuilt = match term {
                    Term::Add(_, right) => Term::Add(Box::new(left), right.clone()),
                    Term::Sub(_, right) => Term::Sub(Box::new(left), right.clone()),
                    Term::Mul(_, right) => Term::Mul(Box::new(left), right.clone()),
                    Term::Div(_, right) => Term::Div(Box::new(left), right.clone()),
                    Term::Cmp { op, rhs, .. } => Term::Cmp {
                        op: *op,
                        lhs: Box::new(left),
                        rhs: rhs.clone(),
                    },
                    _ => unreachable!(),
                };
                return Some(rebuilt);
            }
            if let Some(right) = rewrite_once(right, rules, depth + 1) {
                let rebuilt = match term {
                    Term::Add(left, _) => Term::Add(left.clone(), Box::new(right)),
                    Term::Sub(left, _) => Term::Sub(left.clone(), Box::new(right)),
                    Term::Mul(left, _) => Term::Mul(left.clone(), Box::new(right)),
                    Term::Div(left, _) => Term::Div(left.clone(), Box::new(right)),
                    Term::Cmp { op, lhs, .. } => Term::Cmp {
                        op: *op,
                        lhs: lhs.clone(),
                        rhs: Box::new(right),
                    },
                    _ => unreachable!(),
                };
                return Some(rebuilt);
            }
            None
        }
        Term::Field { receiver, name } => {
            rewrite_once(receiver, rules, depth + 1).map(|receiver| Term::Field {
                receiver: Box::new(receiver),
                name: name.clone(),
            })
        }
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            if let Some(cond) = rewrite_once(cond, rules, depth + 1) {
                return Some(Term::If {
                    cond: Box::new(cond),
                    then_branch: then_branch.clone(),
                    else_branch: else_branch.clone(),
                });
            }
            if let Some(then_branch) = rewrite_once(then_branch, rules, depth + 1) {
                return Some(Term::If {
                    cond: cond.clone(),
                    then_branch: Box::new(then_branch),
                    else_branch: else_branch.clone(),
                });
            }
            rewrite_once(else_branch, rules, depth + 1).map(|else_branch| Term::If {
                cond: cond.clone(),
                then_branch: then_branch.clone(),
                else_branch: Box::new(else_branch),
            })
        }
        Term::Match { scrutinee, arms } => {
            let scrutinee = rewrite_once(scrutinee, rules, depth + 1)?;
            let rebuilt = Term::Match {
                scrutinee: Box::new(scrutinee),
                arms: arms.clone(),
            };
            Some(reduce_term(&rebuilt, depth + 1))
        }
        Term::Lambda { .. }
        | Term::Nat(_)
        | Term::Rat(_, _)
        | Term::Str(_)
        | Term::Bool(_)
        | Term::Null
        | Term::Var(_)
        | Term::SelfValue => None,
    }
}

fn normalize_term(term: &Term, rules: &[EqRule]) -> Term {
    let mut current = reduce_term(term, 0);
    for _ in 0..REWRITE_STEP_LIMIT.with(Cell::get) {
        let Some(next) = rewrite_once(&current, rules, 0) else {
            break;
        };
        let next = reduce_term(&next, 0);
        if next == current {
            break;
        }
        current = next;
    }
    current
}

fn reduce_rel_terms(prop: &Prop) -> Prop {
    match &prop.kind {
        PropKind::Rel { op, lhs, rhs } => Prop {
            kind: PropKind::Rel {
                op: *op,
                lhs: reduce_term(lhs, 0),
                rhs: reduce_term(rhs, 0),
            },
            span: prop.span,
        },
        _ => prop.clone(),
    }
}

fn rewrite_rel_terms(prop: &Prop, rules: &[EqRule]) -> Prop {
    match &prop.kind {
        PropKind::Rel { op, lhs, rhs } => {
            let lhs = normalize_term(lhs, rules);
            let rhs = normalize_term(rhs, rules);
            Prop {
                kind: PropKind::Rel { op: *op, lhs, rhs },
                span: prop.span,
            }
        }
        _ => prop.clone(),
    }
}

fn replace_first_if(term: &Term, use_then: bool) -> Option<Term> {
    match term {
        Term::If {
            then_branch,
            else_branch,
            ..
        } => {
            let branch = if use_then { then_branch } else { else_branch };
            Some(reduce_term(branch, 0))
        }
        Term::App { func, args } => {
            if let Some(func) = replace_first_if(func, use_then) {
                return Some(Term::App {
                    func: Box::new(func),
                    args: args.clone(),
                });
            }
            for (index, arg) in args.iter().enumerate() {
                if let Some(arg) = replace_first_if(arg, use_then) {
                    let mut args = args.clone();
                    args[index] = arg;
                    return Some(Term::App {
                        func: func.clone(),
                        args,
                    });
                }
            }
            None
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
            if let Some(left) = replace_first_if(left, use_then) {
                return Some(match term {
                    Term::Add(_, right) => Term::Add(Box::new(left), right.clone()),
                    Term::Sub(_, right) => Term::Sub(Box::new(left), right.clone()),
                    Term::Mul(_, right) => Term::Mul(Box::new(left), right.clone()),
                    Term::Div(_, right) => Term::Div(Box::new(left), right.clone()),
                    Term::Cmp { op, rhs, .. } => Term::Cmp {
                        op: *op,
                        lhs: Box::new(left),
                        rhs: rhs.clone(),
                    },
                    _ => unreachable!(),
                });
            }
            if let Some(right) = replace_first_if(right, use_then) {
                return Some(match term {
                    Term::Add(left, _) => Term::Add(left.clone(), Box::new(right)),
                    Term::Sub(left, _) => Term::Sub(left.clone(), Box::new(right)),
                    Term::Mul(left, _) => Term::Mul(left.clone(), Box::new(right)),
                    Term::Div(left, _) => Term::Div(left.clone(), Box::new(right)),
                    Term::Cmp { op, lhs, .. } => Term::Cmp {
                        op: *op,
                        lhs: lhs.clone(),
                        rhs: Box::new(right),
                    },
                    _ => unreachable!(),
                });
            }
            None
        }
        Term::Field { receiver, name } => {
            replace_first_if(receiver, use_then).map(|receiver| Term::Field {
                receiver: Box::new(receiver),
                name: name.clone(),
            })
        }
        Term::Match { scrutinee, arms } => {
            if let Some(scrutinee) = replace_first_if(scrutinee, use_then) {
                return Some(Term::Match {
                    scrutinee: Box::new(scrutinee),
                    arms: arms.clone(),
                });
            }
            for (index, arm) in arms.iter().enumerate() {
                if let Some(guard) = &arm.guard {
                    if let Some(guard) = replace_first_if(guard, use_then) {
                        let mut arms = arms.clone();
                        arms[index].guard = Some(guard);
                        return Some(Term::Match {
                            scrutinee: scrutinee.clone(),
                            arms,
                        });
                    }
                }
                if let Some(body) = replace_first_if(&arm.body, use_then) {
                    let mut arms = arms.clone();
                    arms[index].body = body;
                    return Some(Term::Match {
                        scrutinee: scrutinee.clone(),
                        arms,
                    });
                }
            }
            None
        }
        Term::Lambda { params, body } => {
            replace_first_if(body, use_then).map(|body| Term::Lambda {
                params: params.clone(),
                body: Box::new(body),
            })
        }
        _ => None,
    }
}

fn split_first_if_prop(prop: &Prop) -> Option<(Prop, Prop)> {
    let PropKind::Rel { op, lhs, rhs } = &prop.kind else {
        return None;
    };
    let make = |lhs: Term, rhs: Term| Prop {
        kind: PropKind::Rel { op: *op, lhs, rhs },
        span: prop.span,
    };
    if let Some(lhs_then) = replace_first_if(lhs, true) {
        if let Some(lhs_else) = replace_first_if(lhs, false) {
            return Some((make(lhs_then, rhs.clone()), make(lhs_else, rhs.clone())));
        }
    }
    if let Some(rhs_then) = replace_first_if(rhs, true) {
        if let Some(rhs_else) = replace_first_if(rhs, false) {
            return Some((make(lhs.clone(), rhs_then), make(lhs.clone(), rhs_else)));
        }
    }
    None
}

fn collect_term_heads(term: &Term, out: &mut BTreeSet<String>) {
    match term {
        Term::App { func, args } => {
            if let Term::Var(name) = func.as_ref() {
                out.insert(name.rsplit('.').next().unwrap_or(name).to_string());
            }
            collect_term_heads(func, out);
            for arg in args {
                collect_term_heads(arg, out);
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
            collect_term_heads(left, out);
            collect_term_heads(right, out);
        }
        Term::Field { receiver, .. } => collect_term_heads(receiver, out),
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_term_heads(cond, out);
            collect_term_heads(then_branch, out);
            collect_term_heads(else_branch, out);
        }
        Term::Lambda { body, .. } => collect_term_heads(body, out),
        Term::Match { scrutinee, arms } => {
            collect_term_heads(scrutinee, out);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    collect_term_heads(guard, out);
                }
                collect_term_heads(&arm.body, out);
            }
        }
        _ => {}
    }
}

fn collect_prop_heads(prop: &Prop, out: &mut BTreeSet<String>) {
    match &prop.kind {
        PropKind::Rel { lhs, rhs, .. } => {
            collect_term_heads(lhs, out);
            collect_term_heads(rhs, out);
        }
        PropKind::TypeOf { term, .. } => collect_term_heads(term, out),
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => {
            collect_prop_heads(left, out);
            collect_prop_heads(right, out);
        }
        PropKind::Not(inner) => collect_prop_heads(inner, out),
        PropKind::Companion { args, .. } | PropKind::Custom { args, .. } => {
            for arg in args {
                collect_term_heads(arg, out);
            }
        }
        PropKind::Forall { body, .. }
        | PropKind::Exists { body, .. }
        | PropKind::ForallProp { body, .. }
        | PropKind::ExistsProp { body, .. } => collect_prop_heads(body, out),
        PropKind::Atom(_) | PropKind::True | PropKind::False => {}
    }
}

fn rule_head(rule: &EqRule) -> Option<String> {
    let Term::App { func, .. } = &rule.lhs else {
        return None;
    };
    let Term::Var(name) = func.as_ref() else {
        return None;
    };
    Some(name.rsplit('.').next().unwrap_or(name).to_string())
}

fn strip_type_premises(prop: &Prop) -> &Prop {
    let mut current = prop;
    while let PropKind::Implies(premise, conclusion) = &current.kind {
        if matches!(premise.kind, PropKind::TypeOf { .. }) {
            current = conclusion;
        } else {
            break;
        }
    }
    current
}

fn contains_non_eq_rel(prop: &Prop) -> bool {
    match &prop.kind {
        PropKind::Rel { op, .. } => !matches!(op, RelOp::Eq),
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => contains_non_eq_rel(left) || contains_non_eq_rel(right),
        PropKind::Not(inner) => contains_non_eq_rel(inner),
        PropKind::Forall { body, .. }
        | PropKind::Exists { body, .. }
        | PropKind::ForallProp { body, .. }
        | PropKind::ExistsProp { body, .. } => contains_non_eq_rel(body),
        _ => false,
    }
}

fn push_protected_term(term: &Term, out: &mut Vec<Term>) {
    if matches!(term, Term::App { .. }) {
        out.push(term.clone());
    }
}

fn collect_protected_terms(prop: &Prop, out: &mut Vec<Term>, fresh: &mut u32) {
    match &prop.kind {
        PropKind::Forall { name, body, .. } => {
            let marker = format!("__u{}", *fresh);
            *fresh += 1;
            let mut map = BTreeMap::new();
            map.insert(name.clone(), Term::Var(marker));
            let body = subst_prop_with(body, &map);
            collect_protected_terms(&body, out, fresh);
        }
        PropKind::Implies(premise, conclusion) => {
            if matches!(premise.kind, PropKind::TypeOf { .. }) {
                collect_protected_terms(conclusion, out, fresh);
            } else {
                collect_protected_terms(premise, out, fresh);
                collect_protected_terms(conclusion, out, fresh);
            }
        }
        PropKind::Rel { op, lhs, rhs } if !matches!(op, RelOp::Eq) => {
            push_protected_term(lhs, out);
            push_protected_term(rhs, out);
        }
        PropKind::And(left, right) => {
            collect_protected_terms(left, out, fresh);
            collect_protected_terms(right, out, fresh);
        }
        _ => {}
    }
}

fn instantiate_inequality_facts(facts: &[Prop], goal: &Prop) -> Vec<Prop> {
    let mut candidates = Vec::new();
    collect_prop_terms(goal, &mut candidates);
    for value in 0..=4u64 {
        candidates.push(Term::Nat(value));
    }
    candidates.push(Term::Bool(true));
    candidates.push(Term::Bool(false));
    candidates.push(Term::Null);
    candidates.sort();
    candidates.dedup();
    candidates.truncate(24);

    let mut goal_heads = BTreeSet::new();
    collect_prop_heads(goal, &mut goal_heads);

    let mut out = Vec::new();
    for fact in facts {
        let PropKind::Forall { name, body, .. } = &fact.kind else {
            continue;
        };
        let mut fact_heads = BTreeSet::new();
        collect_prop_heads(fact, &mut fact_heads);
        if goal_heads.is_disjoint(&fact_heads) {
            continue;
        }
        for candidate in &candidates {
            if term_mentions(candidate, name) {
                continue;
            }
            let mut map = BTreeMap::new();
            map.insert(name.clone(), candidate.clone());
            let instance = subst_prop_with(body, &map);
            let instance = strip_type_premises(&instance);
            if contains_non_eq_rel(instance) {
                out.push(instance.clone());
            }
            if out.len() >= 64 {
                return out;
            }
        }
    }
    out
}

fn collect_definitional_rules(facts: &[Prop], goal: &Prop) -> Vec<EqRule> {
    let mut rules = Vec::new();
    let mut fresh = 0u32;
    for fact in facts {
        collect_eq_rules(fact, &mut rules, &mut fresh);
    }
    if rules.is_empty() {
        return rules;
    }
    rules.sort_by_key(|rule| std::cmp::Reverse(term_size(&rule.lhs)));
    let mut wanted = BTreeSet::new();
    collect_prop_heads(goal, &mut wanted);
    for _ in 0..8 {
        let mut changed = false;
        for rule in &rules {
            let Some(head) = rule_head(rule) else {
                continue;
            };
            if !wanted.contains(&head) {
                continue;
            }
            let before = wanted.len();
            collect_term_heads(&rule.rhs, &mut wanted);
            changed |= wanted.len() != before;
        }
        if !changed {
            break;
        }
    }
    rules.retain(|rule| rule_head(rule).is_some_and(|head| wanted.contains(&head)));
    rules
}

fn prove_inequality_without_hypothesis(facts: &[Prop], goal: &Prop) -> bool {
    let rules = collect_definitional_rules(facts, goal);
    if rules.is_empty() {
        return false;
    }
    let rewritten = with_rewrite_limits(32, 256, || {
        let rewritten = rewrite_rel_terms(goal, &rules);
        reduce_rel_terms(&rewritten)
    });
    if prop_eq_ignore_span(goal, &rewritten) {
        return false;
    }
    arithmetic_prove(facts, &rewritten, None)
        || ring_prove(&rewritten)
        || simp_prove(&rewritten)
        || farkas_certificates(&[], &rewritten, None).is_some()
}

fn definitional_prove(facts: &[Prop], goal: &Prop) -> bool {
    definitional_prove_depth(facts, goal, 0)
}

fn definitional_prove_depth(facts: &[Prop], goal: &Prop, depth: usize) -> bool {
    if depth > 2 {
        return false;
    }
    let PropKind::Rel { op, .. } = goal.kind else {
        return false;
    };
    let non_eq = !matches!(op, RelOp::Eq);
    let inequality_instances = instantiate_inequality_facts(facts, goal);
    if non_eq && inequality_instances.is_empty() {
        // Without a quantified hypothesis, allow only a tightly bounded
        // unfolding pass. This proves ground base cases while preventing
        // divergence on recursive predicates such as `tri`.
        return prove_inequality_without_hypothesis(facts, goal);
    }
    let augmented: Vec<Prop> = facts
        .iter()
        .cloned()
        .chain(inequality_instances.iter().cloned())
        .collect();
    let rule_facts: &[Prop] = if non_eq { &augmented } else { facts };
    let rules = collect_definitional_rules(rule_facts, goal);
    if rules.is_empty() {
        return false;
    }
    let protected = if non_eq {
        let mut terms = Vec::new();
        let mut fresh = 0u32;
        for fact in &augmented {
            collect_protected_terms(fact, &mut terms, &mut fresh);
        }
        terms
    } else {
        Vec::new()
    };
    let rewritten = with_protected_terms(&protected, || {
        let rewritten = rewrite_rel_terms(goal, &rules);
        reduce_rel_terms(&rewritten)
    });
    if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
        eprintln!(
            "[prover2] definitional goal={goal:?} rewritten={rewritten:?} rules={}",
            rules.len()
        );
    }
    if let PropKind::Rel {
        op: RelOp::Eq,
        lhs,
        rhs,
    } = &rewritten.kind
    {
        if lhs == rhs {
            return true;
        }
    }
    let arithmetic_facts: &[Prop] = &augmented;
    let checked = arithmetic_prove(arithmetic_facts, &rewritten, None)
        || ring_prove(&rewritten)
        || simp_prove(&rewritten)
        || farkas_certificates(arithmetic_facts, &rewritten, None).is_some();
    if checked {
        return true;
    }
    if let Some((then_goal, else_goal)) = split_first_if_prop(&rewritten) {
        return definitional_prove_depth(facts, &then_goal, depth + 1)
            && definitional_prove_depth(facts, &else_goal, depth + 1);
    }
    false
}

fn type_prove(types: &TypeTable, facts: &[Prop], goal: &Prop) -> bool {
    let PropKind::TypeOf { term, ty } = &goal.kind else {
        return false;
    };
    if let Some(actual) = literal_type(types, term) {
        if is_subtype(types, actual, *ty) {
            return true;
        }
    }
    let matched = facts.iter().any(|fact| match &fact.kind {
        PropKind::TypeOf {
            term: fact_term,
            ty: fact_ty,
        } => term == fact_term && is_subtype(types, *fact_ty, *ty),
        _ => false,
    });
    matched
}

fn literal_type(types: &TypeTable, term: &Term) -> Option<TypeId> {
    match term {
        Term::Nat(_) => types.prim_id(Prim::Nat),
        Term::Rat(_, _) => types.prim_id(Prim::Rat),
        Term::Str(_) => types.prim_id(Prim::Str),
        Term::Bool(_) => types.prim_id(Prim::Bool),
        Term::Null => types.prim_id(Prim::Null),
        _ => None,
    }
}

/// Ground type facts for literals that occur in the task. Forward chaining and
/// resolution only consume unit clauses, so a rule like
/// `∀x. (x : Nat) → P(x) → Q(x)` needs `0 : Nat` as a unit before it can
/// instantiate `x := 0`. The backward engine can discharge `TypeOf` through
/// `type_prove`, but the other two engines cannot; synthesizing these units
/// keeps the three engines on the same task.
fn ground_equality_term(term: &Term) -> bool {
    match term {
        Term::Nat(_) | Term::Rat(_, _) | Term::Str(_) | Term::Bool(_) | Term::Null => true,
        Term::Var(_) | Term::SelfValue => false,
        Term::App { func, args } => {
            matches!(func.as_ref(), Term::Var(name) if !name.starts_with("__u"))
                && args.iter().all(ground_equality_term)
        }
        Term::Field { receiver, .. } => ground_equality_term(receiver),
        _ => false,
    }
}

fn collect_ground_equalities(facts: &[Prop]) -> Vec<(Term, Term)> {
    let mut equalities = Vec::new();
    for fact in facts {
        let PropKind::Rel {
            op: RelOp::Eq,
            lhs,
            rhs,
        } = &fact.kind
        else {
            continue;
        };
        if lhs != rhs && ground_equality_term(lhs) && ground_equality_term(rhs) {
            if equalities.len() >= 16 {
                break;
            }
            equalities.push((lhs.clone(), rhs.clone()));
        }
    }
    equalities
}

fn apply_ground_equalities(
    facts: &[Prop],
    goal: &Prop,
    equalities: &[(Term, Term)],
) -> (Vec<Prop>, Prop) {
    if equalities.is_empty() {
        return (facts.to_vec(), goal.clone());
    }
    let mut rewritten = facts.to_vec();
    for (from, to) in equalities {
        for fact in facts {
            if let Some(next) = engines::replace_prop_simple(fact, from, to) {
                rewritten.push(next);
            }
        }
    }
    let mut goal = goal.clone();
    for (from, to) in equalities {
        if let Some(next) = engines::replace_prop_simple(&goal, from, to) {
            goal = next;
        }
    }
    for (from, to) in equalities {
        rewritten.push(Prop {
            kind: PropKind::Rel {
                op: RelOp::Eq,
                lhs: from.clone(),
                rhs: to.clone(),
            },
            span: goal.span,
        });
    }
    (rewritten, goal)
}

fn has_quantified_type_premise(prop: &Prop) -> bool {
    match &prop.kind {
        PropKind::Forall { body, .. } => contains_typeof(body),
        PropKind::ForallProp { body, .. } | PropKind::ExistsProp { body, .. } => {
            has_quantified_type_premise(body)
        }
        PropKind::Exists { body, .. } => has_quantified_type_premise(body),
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => {
            has_quantified_type_premise(left) || has_quantified_type_premise(right)
        }
        PropKind::Not(inner) => has_quantified_type_premise(inner),
        _ => false,
    }
}

fn contains_typeof(prop: &Prop) -> bool {
    match &prop.kind {
        PropKind::TypeOf { .. } => true,
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => contains_typeof(left) || contains_typeof(right),
        PropKind::Not(inner)
        | PropKind::Forall { body: inner, .. }
        | PropKind::Exists { body: inner, .. }
        | PropKind::ForallProp { body: inner, .. }
        | PropKind::ExistsProp { body: inner, .. } => contains_typeof(inner),
        _ => false,
    }
}

fn synthesize_ground_type_facts(types: &TypeTable, facts: &[Prop], goal: &Prop) -> Vec<Prop> {
    let mut leaves = BTreeSet::new();
    for fact in facts {
        collect_literal_terms_prop(fact, &mut leaves);
    }
    collect_literal_terms_prop(goal, &mut leaves);
    leaves
        .into_iter()
        .filter_map(|term| {
            let ty = literal_type(types, &term)?;
            Some(Prop {
                kind: PropKind::TypeOf { term, ty },
                span: goal.span,
            })
        })
        .collect()
}

fn collect_literal_terms_prop(prop: &Prop, out: &mut BTreeSet<Term>) {
    match &prop.kind {
        PropKind::Atom(_) | PropKind::True | PropKind::False => {}
        PropKind::Rel { lhs, rhs, .. } => {
            collect_literal_terms_term(lhs, out);
            collect_literal_terms_term(rhs, out);
        }
        PropKind::TypeOf { term, .. } => collect_literal_terms_term(term, out),
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => {
            collect_literal_terms_prop(left, out);
            collect_literal_terms_prop(right, out);
        }
        PropKind::Not(inner) => collect_literal_terms_prop(inner, out),
        PropKind::Companion { args, .. } | PropKind::Custom { args, .. } => {
            for arg in args {
                collect_literal_terms_term(arg, out);
            }
        }
        PropKind::Forall { body, .. }
        | PropKind::Exists { body, .. }
        | PropKind::ForallProp { body, .. }
        | PropKind::ExistsProp { body, .. } => collect_literal_terms_prop(body, out),
    }
}

fn collect_literal_terms_term(term: &Term, out: &mut BTreeSet<Term>) {
    match term {
        Term::Nat(_) | Term::Rat(_, _) | Term::Str(_) | Term::Bool(_) | Term::Null => {
            out.insert(term.clone());
        }
        Term::Var(_) | Term::SelfValue => {}
        Term::Add(left, right)
        | Term::Sub(left, right)
        | Term::Mul(left, right)
        | Term::Div(left, right)
        | Term::Cmp {
            lhs: left,
            rhs: right,
            ..
        } => {
            collect_literal_terms_term(left, out);
            collect_literal_terms_term(right, out);
        }
        Term::App { func, args } => {
            collect_literal_terms_term(func, out);
            for arg in args {
                collect_literal_terms_term(arg, out);
            }
        }
        Term::Field { receiver, .. } => collect_literal_terms_term(receiver, out),
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_literal_terms_term(cond, out);
            collect_literal_terms_term(then_branch, out);
            collect_literal_terms_term(else_branch, out);
        }
        Term::Lambda { body, .. } => collect_literal_terms_term(body, out),
        Term::Match { scrutinee, arms } => {
            collect_literal_terms_term(scrutinee, out);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    collect_literal_terms_term(guard, out);
                }
                collect_literal_terms_term(&arm.body, out);
            }
        }
    }
}

fn theory_tag(prop: &Prop) -> &'static str {
    match prop.kind {
        PropKind::Atom(_) => "atom",
        PropKind::True => "true",
        PropKind::False => "false",
        PropKind::Rel { .. } => "rel",
        PropKind::TypeOf { .. } => "type",
        PropKind::And(_, _) => "and",
        PropKind::Or(_, _) => "or",
        PropKind::Implies(_, _) => "implies",
        PropKind::Iff(_, _) => "iff",
        PropKind::Not(_) => "not",
        PropKind::Companion { .. } => "companion",
        PropKind::Custom { .. } => "custom",
        PropKind::Forall { .. } => "forall",
        PropKind::Exists { .. } => "exists",
        PropKind::ForallProp { .. } => "forall-prop",
        PropKind::ExistsProp { .. } => "exists-prop",
    }
}

static QUANTIFIER_FRESH: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn fresh_quantifier_name() -> String {
    let id = QUANTIFIER_FRESH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("__qv2_{id}")
}

fn collect_terms(term: &Term, out: &mut Vec<Term>) {
    out.push(term.clone());
    match term {
        Term::Add(left, right)
        | Term::Sub(left, right)
        | Term::Mul(left, right)
        | Term::Div(left, right) => {
            collect_terms(left, out);
            collect_terms(right, out);
        }
        Term::App { func, args } => {
            collect_terms(func, out);
            for arg in args {
                collect_terms(arg, out);
            }
        }
        Term::Field { receiver, .. } => collect_terms(receiver, out),
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_terms(cond, out);
            collect_terms(then_branch, out);
            collect_terms(else_branch, out);
        }
        Term::Lambda { body, .. } => collect_terms(body, out),
        Term::Cmp { lhs, rhs, .. } => {
            collect_terms(lhs, out);
            collect_terms(rhs, out);
        }
        Term::Match { scrutinee, arms } => {
            collect_terms(scrutinee, out);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    collect_terms(guard, out);
                }
                collect_terms(&arm.body, out);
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

fn collect_prop_terms(prop: &Prop, out: &mut Vec<Term>) {
    match &prop.kind {
        PropKind::Rel { lhs, rhs, .. } => {
            collect_terms(lhs, out);
            collect_terms(rhs, out);
        }
        PropKind::TypeOf { term, .. } => collect_terms(term, out),
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => {
            collect_prop_terms(left, out);
            collect_prop_terms(right, out);
        }
        PropKind::Not(inner) => collect_prop_terms(inner, out),
        PropKind::Companion { args, .. } | PropKind::Custom { args, .. } => {
            for arg in args {
                collect_terms(arg, out);
            }
        }
        PropKind::Forall { body, .. }
        | PropKind::Exists { body, .. }
        | PropKind::ForallProp { body, .. }
        | PropKind::ExistsProp { body, .. } => collect_prop_terms(body, out),
        PropKind::Atom(_) | PropKind::True | PropKind::False => {}
    }
}

fn term_mentions(term: &Term, name: &str) -> bool {
    let mut terms = Vec::new();
    collect_terms(term, &mut terms);
    terms
        .iter()
        .any(|term| matches!(term, Term::Var(variable) if variable == name))
}

fn witness_candidates(facts: &[Prop], goal: &Prop, name: &str) -> Vec<Term> {
    let mut candidates = Vec::new();
    for value in 0..=16u64 {
        candidates.push(Term::Nat(value));
    }
    candidates.push(Term::Bool(true));
    candidates.push(Term::Bool(false));
    candidates.push(Term::Null);
    collect_prop_terms(goal, &mut candidates);
    for fact in facts {
        collect_prop_terms(fact, &mut candidates);
    }
    candidates.retain(|term| {
        !matches!(term, Term::Var(variable) if variable == name) && !term_mentions(term, name)
    });
    candidates.sort();
    candidates.dedup();
    candidates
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

fn type_fact(term: Term, ty: TypeId, span: Span) -> Prop {
    Prop {
        kind: PropKind::TypeOf { term, ty },
        span,
    }
}

#[allow(clippy::too_many_arguments)]
fn induction_prove(
    types: &TypeTable,
    facts: &[Prop],
    name: &str,
    domain: TypeId,
    body: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    depth: usize,
) -> bool {
    if domain == nat_ty {
        nat_induction(types, facts, name, body, self_term, nat_ty, depth)
    } else {
        adt_induction(types, facts, name, domain, body, self_term, nat_ty, depth)
    }
}

fn nat_induction(
    types: &TypeTable,
    facts: &[Prop],
    name: &str,
    body: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    depth: usize,
) -> bool {
    let span = body.span;
    let mut map = BTreeMap::new();
    map.insert(name.to_string(), Term::Nat(0));
    let base = subst_prop_with(body, &map);
    if !prove_resolution_depth(Some(types), facts, &base, self_term, nat_ty, depth + 1) {
        return false;
    }

    let step = fresh_quantifier_name();
    let step_term = Term::Var(step.clone());
    let mut hypothesis_map = BTreeMap::new();
    hypothesis_map.insert(name.to_string(), step_term.clone());
    let hypothesis = subst_prop_with(body, &hypothesis_map);
    let successor = Term::Add(Box::new(step_term.clone()), Box::new(Term::Nat(1)));
    let mut goal_map = BTreeMap::new();
    goal_map.insert(name.to_string(), successor.clone());
    let goal = subst_prop_with(body, &goal_map);

    let mut extended = facts.to_vec();
    extended.push(hypothesis);
    extended.push(type_fact(step_term.clone(), nat_ty, span));
    extended.push(Prop {
        kind: PropKind::Rel {
            op: RelOp::Ge,
            lhs: step_term,
            rhs: Term::Nat(0),
        },
        span,
    });
    extended.push(type_fact(successor, nat_ty, span));
    prove_resolution_depth(Some(types), &extended, &goal, self_term, nat_ty, depth + 1)
}

#[allow(clippy::too_many_arguments)]
fn adt_induction(
    types: &TypeTable,
    facts: &[Prop],
    name: &str,
    domain: TypeId,
    body: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    depth: usize,
) -> bool {
    let Some(def) = type_head_def_of(types, domain) else {
        return false;
    };
    let Some(union) = types.union_def(def) else {
        return false;
    };
    if union.members.is_empty() {
        return true;
    }

    for member in &union.members {
        let Some(constructor_def) = type_head_def_of(types, *member) else {
            return false;
        };
        let Some(constructor) = types.struct_def(constructor_def) else {
            return false;
        };
        let mut case_facts = facts.to_vec();
        let mut args = Vec::new();
        for field in &constructor.fields {
            let variable = fresh_quantifier_name();
            let term = Term::Var(variable);
            if type_head_def_of(types, field.ty) == Some(def) {
                let mut map = BTreeMap::new();
                map.insert(name.to_string(), term.clone());
                let hypothesis = subst_prop_with(body, &map);
                case_facts.push(hypothesis);
            }
            case_facts.push(type_fact(term.clone(), field.ty, body.span));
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
        case_facts.push(type_fact(constructor_term.clone(), domain, body.span));
        let mut map = BTreeMap::new();
        map.insert(name.to_string(), constructor_term);
        let instance = subst_prop_with(body, &map);
        let proved = prove_resolution_depth(
            Some(types),
            &case_facts,
            &instance,
            self_term,
            nat_ty,
            depth + 1,
        );
        if !proved {
            return false;
        }
    }
    true
}

/// Native quantifier rules: a universal goal is proved for a fresh constant,
/// and an existential goal searches for a witness among the terms in scope.
fn quantifier_prove(
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    depth: usize,
) -> bool {
    match &goal.kind {
        PropKind::Forall { name, ty, body } => {
            let (domain, inner) = quantified_domain(body, name).unwrap_or((*ty, body.as_ref()));
            // Prefer the direct arbitrary-constant proof. It is cheaper and it
            // lets an outer induction hypothesis apply to inner quantifiers
            // without restarting induction on them.
            let fresh = fresh_quantifier_name();
            let mut map = BTreeMap::new();
            map.insert(name.clone(), Term::Var(fresh.clone()));
            let fresh_body = subst_prop_with(body, &map);
            let mut local = facts.to_vec();
            local.push(Prop {
                kind: PropKind::TypeOf {
                    term: Term::Var(fresh),
                    ty: domain,
                },
                span: goal.span,
            });
            if prove_resolution_depth(
                Some(types),
                &local,
                &fresh_body,
                self_term,
                nat_ty,
                depth + 1,
            ) {
                return true;
            }
            induction_prove(types, facts, name, domain, inner, self_term, nat_ty, depth)
        }
        PropKind::Exists { name, body, .. } => {
            for witness in witness_candidates(facts, goal, name) {
                let mut map = BTreeMap::new();
                map.insert(name.clone(), witness);
                let instance = subst_prop_with(body, &map);
                if prove_resolution_depth(
                    Some(types),
                    facts,
                    &instance,
                    self_term,
                    nat_ty,
                    depth + 1,
                ) {
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

fn collect_function_value_definition(prop: &Prop, out: &mut BTreeMap<String, Term>) {
    let prop = strip_type_premises(prop);
    let PropKind::Implies(premise, conclusion) = &prop.kind else {
        return;
    };
    if let PropKind::Companion {
        name,
        args: companion_args,
        ..
    } = &conclusion.kind
    {
        if let [Term::Var(bound)] = companion_args.as_slice() {
            if let PropKind::Custom { name: member, args } = &premise.kind {
                if member == "∈" && args.len() == 2 {
                    if let (
                        Term::Var(value),
                        Term::App {
                            func,
                            args: call_args,
                        },
                    ) = (&args[0], &args[1])
                    {
                        if value == bound {
                            if let Term::Var(callee) = func.as_ref() {
                                let short = callee.rsplit('.').next().unwrap_or(callee);
                                if matches!(short, "filter" | "filterWith" | "listFilter") {
                                    if let Some(lambda) = call_args
                                        .iter()
                                        .rev()
                                        .find(|arg| matches!(arg, Term::Lambda { .. }))
                                    {
                                        let replace = out.get(name).is_none_or(|existing| {
                                            term_size(lambda) < term_size(existing)
                                        });
                                        if replace {
                                            out.insert(name.clone(), lambda.clone());
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn collect_function_value_definitions(facts: &[Prop]) -> BTreeMap<String, Term> {
    fn walk(prop: &Prop, out: &mut BTreeMap<String, Term>) {
        collect_function_value_definition(prop, out);
        match &prop.kind {
            PropKind::And(left, right)
            | PropKind::Or(left, right)
            | PropKind::Implies(left, right)
            | PropKind::Iff(left, right) => {
                walk(left, out);
                walk(right, out);
            }
            PropKind::Not(inner) => walk(inner, out),
            PropKind::Forall { body, .. }
            | PropKind::Exists { body, .. }
            | PropKind::ForallProp { body, .. }
            | PropKind::ExistsProp { body, .. } => walk(body, out),
            _ => {}
        }
    }
    let mut out = BTreeMap::new();
    for fact in facts {
        walk(fact, &mut out);
    }
    out
}

fn substitute_function_values(prop: &Prop, definitions: &BTreeMap<String, Term>) -> Prop {
    if definitions.is_empty() {
        prop.clone()
    } else {
        subst_prop_with(prop, definitions)
    }
}

fn filter_companion_fact(premise: &Prop, definitions: &BTreeMap<String, Term>) -> Option<Prop> {
    let PropKind::Custom { name, args } = &premise.kind else {
        return None;
    };
    if name != "∈" || args.len() != 2 {
        return None;
    }
    let Term::App {
        func,
        args: call_args,
    } = &args[1]
    else {
        return None;
    };
    let Term::Var(callee) = func.as_ref() else {
        return None;
    };
    let short = callee.rsplit('.').next().unwrap_or(callee);
    if !matches!(short, "filter" | "filterWith" | "listFilter") {
        return None;
    }
    let keep = call_args.last()?;
    let keep_name = match keep {
        Term::Var(keep_name) => keep_name.clone(),
        Term::Lambda { .. } => definitions
            .iter()
            .find(|(_, value)| *value == keep)
            .map(|(name, _)| name.clone())?,
        _ => return None,
    };
    Some(Prop {
        kind: PropKind::Companion {
            name: keep_name,
            type_args: Vec::new(),
            args: vec![args[0].clone()],
        },
        span: premise.span,
    })
}

/// Structural rules for compound goals whose leaves are theory atoms.
fn structural_prove(
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    depth: usize,
) -> bool {
    match &goal.kind {
        PropKind::And(left, right) => {
            prove_resolution_depth(Some(types), facts, left, self_term, nat_ty, depth + 1)
                && prove_resolution_depth(Some(types), facts, right, self_term, nat_ty, depth + 1)
        }
        PropKind::Or(left, right) => {
            prove_resolution_depth(Some(types), facts, left, self_term, nat_ty, depth + 1)
                || prove_resolution_depth(Some(types), facts, right, self_term, nat_ty, depth + 1)
        }
        PropKind::Implies(premise, conclusion) => {
            let mut local = facts.to_vec();
            let definitions = collect_function_value_definitions(facts);
            let premise_value = substitute_function_values(premise, &definitions);
            let conclusion_value = substitute_function_values(conclusion, &definitions);
            // Nat values are non-negative; expose that theory axiom to the
            // arithmetic backend when a type premise is introduced.
            if let PropKind::TypeOf {
                term: Term::Var(name),
                ty,
            } = &premise_value.kind
            {
                if types.prim_id(Prim::Nat) == Some(*ty) {
                    local.push(Prop {
                        kind: PropKind::Rel {
                            op: RelOp::Ge,
                            lhs: Term::Var(name.clone()),
                            rhs: Term::Nat(0),
                        },
                        span: premise.span,
                    });
                }
            }
            local.push(premise_value.clone());
            if let Some(companion) = filter_companion_fact(&premise_value, &definitions)
                .or_else(|| filter_companion_fact(premise, &definitions))
            {
                local.push(companion);
            }
            prove_resolution_depth(
                Some(types),
                &local,
                &conclusion_value,
                self_term,
                nat_ty,
                depth + 1,
            )
        }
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
    if matches!(goal.kind, PropKind::False) {
        if std::env::var_os("SUBL_THEORY_TRACE").is_some() {
            eprintln!("[theory] false");
        }
        return false;
    }
    if type_prove(types, facts, goal) {
        return true;
    }
    if quantifier_prove(types, facts, goal, self_term, nat_ty, 0) {
        return true;
    }
    if structural_prove(types, facts, goal, self_term, nat_ty, 0) {
        return true;
    }
    if std::env::var_os("SUBL_THEORY_TRACE").is_some() {
        eprintln!("[theory] {} goal={:?}", theory_tag(goal), goal);
    }
    false
}

#[cfg(test)]
fn prove_resolution(
    types: Option<&TypeTable>,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    prove_with_strategy(Strategy::Resolution, types, facts, goal, self_term, nat_ty)
}

fn prove_resolution_depth(
    types: Option<&TypeTable>,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    depth: usize,
) -> bool {
    if depth > 16 {
        return false;
    }
    if !is_supported(goal) || facts.iter().any(|fact| !is_supported(fact)) {
        if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
            eprintln!("[prover2] unsupported goal={goal:?}");
        }
        return false;
    }
    let goal = subst_self(goal, self_term);
    let facts: Vec<Prop> = facts
        .iter()
        .map(|fact| subst_self(fact, self_term))
        .collect();
    if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
        eprintln!("[prover2] enter goal={goal:?} facts={}", facts.len());
    }
    if facts.iter().any(|fact| prop_eq_ignore_span(fact, &goal)) {
        return true;
    }
    // Apply variable equalities from local bindings before theory rules and
    // definitional unfolding, so `xs = Cons(1, Nil)` is visible when proving
    // `myLength(xs) = 1`.
    let equalities = collect_var_equalities(&facts);
    let goal = subst_value_equalities_fixpoint(&goal, &equalities);
    let facts: Vec<Prop> = facts
        .iter()
        .map(|fact| subst_value_equalities_fixpoint(fact, &equalities))
        .collect();
    if facts.iter().any(|fact| prop_eq_ignore_span(fact, &goal)) {
        return true;
    }
    if matches!(goal.kind, PropKind::False) {
        if arithmetic_prove(&facts, &goal, self_term) {
            if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
                eprintln!("[prover2] arithmetic proved false");
            }
            return true;
        }
        return false;
    }
    if arithmetic_prove(&facts, &goal, self_term) {
        if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
            eprintln!("[prover2] arithmetic proved");
        }
        return true;
    }
    if definitional_prove(&facts, &goal) {
        if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
            eprintln!("[prover2] definitional proved");
        }
        return true;
    }
    let default_types;
    let theory_types = match types {
        Some(types) => types,
        None => {
            default_types = TypeTable::default();
            &default_types
        }
    };
    if prove_theory(theory_types, &facts, &goal, self_term, nat_ty) {
        if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
            eprintln!("[prover2] theory proved");
        }
        return true;
    }

    let mut facts = rewrite_companion_results(&facts);
    let strategy = current_strategy();
    let needs_ground_types =
        facts.iter().any(has_quantified_type_premise) || has_quantified_type_premise(&goal);
    if needs_ground_types {
        if let Some(types) = types {
            let type_facts = synthesize_ground_type_facts(types, &facts, &goal);
            if !type_facts.is_empty() {
                facts.extend(type_facts);
            }
        }
    }
    // Forward and backward chaining use the full rewritten fact set: relevance
    // filtering is a resolution-search optimisation and can drop the companion
    // bridge that a Horn engine needs. Resolution keeps the filtered set.
    let mut goal = goal;
    let equalities = collect_ground_equalities(&facts);
    if !equalities.is_empty() {
        let (new_facts, new_goal) = apply_ground_equalities(&facts, &goal, &equalities);
        facts = new_facts;
        goal = new_goal;
    }
    let all_facts = facts.clone();
    let facts = select_relevant_facts(&facts, &goal);

    if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
        eprintln!("[prover2] start goal={goal:?}");
        eprintln!("[prover2] start facts={}", facts.len());
    }

    let mut fresh = 0u32;
    let needs_fact_clauses = matches!(strategy, Strategy::Resolution | Strategy::Auto);
    let needs_all_fact_clauses = matches!(
        strategy,
        Strategy::Forward | Strategy::Backward | Strategy::Auto
    );
    let needs_goal_clauses = !matches!(strategy, Strategy::Backward);

    let mut fact_clauses: Vec<Clause> = Vec::new();
    if needs_fact_clauses {
        for fact in &facts {
            for clause in clausify_fact(fact, &mut fresh) {
                if clause.is_empty() {
                    return true;
                }
                fact_clauses.push(clause);
            }
        }
    }
    let mut all_fact_clauses: Vec<Clause> = Vec::new();
    if needs_all_fact_clauses {
        for fact in &all_facts {
            for clause in clausify_fact(fact, &mut fresh) {
                if clause.is_empty() {
                    return true;
                }
                all_fact_clauses.push(clause);
            }
        }
    }
    let mut goal_clauses: Vec<Clause> = Vec::new();
    if needs_goal_clauses {
        for clause in clausify_goal(&goal, &mut fresh) {
            if clause.is_empty() {
                return true;
            }
            goal_clauses.push(clause);
        }
    }

    if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
        eprintln!(
            "[prover2] strategy={strategy:?} fact clauses={} goal clauses={}",
            fact_clauses.len(),
            goal_clauses.len()
        );
    }

    let proved = match strategy {
        Strategy::Forward => {
            engines::forward_engine(
                &all_fact_clauses,
                &goal_clauses,
                engines::Limits::forward(),
                &mut fresh,
            )
            .proved
        }
        Strategy::Backward => {
            engines::backward_engine_with_clauses(
                theory_types,
                &all_facts,
                &all_fact_clauses,
                &goal,
                self_term,
                nat_ty,
                engines::Limits::backward(),
                &mut fresh,
            )
            .proved
        }
        Strategy::Resolution => {
            engines::resolution_engine(
                &fact_clauses,
                &goal_clauses,
                engines::Limits::resolution(),
                &mut fresh,
            )
            .proved
        }
        Strategy::Auto => {
            let forward = engines::forward_engine(
                &all_fact_clauses,
                &goal_clauses,
                engines::Limits::auto_forward(),
                &mut fresh,
            );
            if forward.proved {
                if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
                    eprintln!(
                        "[prover2] forward proved inferences={} steps={}",
                        forward.inferences, forward.steps
                    );
                }
                return true;
            }
            let backward = engines::backward_engine_with_clauses(
                theory_types,
                &all_facts,
                &all_fact_clauses,
                &goal,
                self_term,
                nat_ty,
                engines::Limits::auto_backward(),
                &mut fresh,
            );
            if backward.proved {
                if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
                    eprintln!(
                        "[prover2] backward proved inferences={} steps={}",
                        backward.inferences, backward.steps
                    );
                }
                return true;
            }
            engines::resolution_engine(
                &fact_clauses,
                &goal_clauses,
                engines::Limits::resolution(),
                &mut fresh,
            )
            .proved
        }
    };

    if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
        eprintln!("[prover2] strategy result proved={proved}");
    }
    proved
}

pub fn prove_with_strategy(
    strategy: Strategy,
    types: Option<&TypeTable>,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    let key = format!("{strategy:?}|{types:?}|{facts:?}|{:?}", goal.kind);
    if let Some(cached) = PROOF_CACHE.with(|cache| cache.borrow().get(&key).copied()) {
        PROOF_CACHE_HITS.with(|hits| hits.set(hits.get() + 1));
        if cached {
            LAST_FAILURE.with(|failure| *failure.borrow_mut() = None);
        } else {
            record_failure(FailureInfo {
                strategy,
                facts: facts.len(),
                goal: format!("{:?}", goal.kind),
                reason: "cached failure",
            });
        }
        return cached;
    }
    PROOF_CACHE_MISSES.with(|misses| misses.set(misses.get() + 1));
    LAST_FAILURE.with(|failure| *failure.borrow_mut() = None);
    let result = with_strategy(strategy, || {
        prove_resolution_depth(types, facts, goal, self_term, nat_ty, 0)
    });
    if result {
        LAST_FAILURE.with(|failure| *failure.borrow_mut() = None);
    } else {
        record_failure(FailureInfo {
            strategy,
            facts: facts.len(),
            goal: format!("{:?}", goal.kind),
            reason: "engines exhausted",
        });
    }
    PROOF_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= 256 {
            cache.clear();
        }
        cache.insert(key, result);
    });
    result
}

pub fn prove_task(
    task: ProofTask<'_>,
    types: Option<&TypeTable>,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    prove_with_strategy(
        task.strategy,
        types,
        task.facts,
        task.goal,
        self_term,
        nat_ty,
    )
}

/// Default v2 entry point: theory rules, then forward chaining, backward
/// chaining and finally resolution.
pub fn prove_with_types(
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    prove_with_strategy(Strategy::Auto, Some(types), facts, goal, self_term, nat_ty)
}

/// Resolution-only entry point, used by `SUBL_PROVER=resolution`.
pub fn prove_resolution_only(
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    prove_with_strategy(
        Strategy::Resolution,
        Some(types),
        facts,
        goal,
        self_term,
        nat_ty,
    )
}

/// Forward-chaining-only entry point, used by `SUBL_PROVER=forward`.
pub fn prove_forward_only(
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    prove_with_strategy(
        Strategy::Forward,
        Some(types),
        facts,
        goal,
        self_term,
        nat_ty,
    )
}

/// Backward-chaining-only entry point, used by `SUBL_PROVER=backward`.
pub fn prove_backward_only(
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    prove_with_strategy(
        Strategy::Backward,
        Some(types),
        facts,
        goal,
        self_term,
        nat_ty,
    )
}

pub fn prove(facts: &[Prop], goal: &Prop, self_term: Option<&Term>, nat_ty: TypeId) -> bool {
    prove_with_strategy(Strategy::Auto, None, facts, goal, self_term, nat_ty)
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

    #[test]
    fn reduces_nullary_constructor_match() {
        use subl_ir::{MatchArm, TermPattern};
        let term = Term::Match {
            scrutinee: Box::new(Term::Var("stdlib.Nil".into())),
            arms: vec![MatchArm {
                pattern: TermPattern::Ctor {
                    name: "stdlib.Nil".into(),
                    bindings: Vec::new(),
                },
                guard: None,
                body: Term::Nat(0),
            }],
        };
        assert_eq!(reduce_term(&term, 0), Term::Nat(0));
    }

    #[test]
    fn definitional_does_not_prove_unknown_function() {
        let goal = Prop {
            kind: PropKind::Rel {
                op: RelOp::Eq,
                lhs: Term::App {
                    func: Box::new(Term::Var("blocky".into())),
                    args: vec![Term::Nat(2)],
                },
                rhs: Term::Nat(3),
            },
            span: Span::new(FileId(0), 0, 0),
        };
        assert!(!ring_prove(&goal));
        assert!(!simp_prove(&goal));
        assert!(farkas_certificates(&[], &goal, None).is_none());
    }

    #[test]
    fn arithmetic_does_not_weaken_bounds() {
        let n = Term::Var("n".into());
        let fact = Prop {
            kind: PropKind::Rel {
                op: RelOp::Gt,
                lhs: n.clone(),
                rhs: Term::Nat(0),
            },
            span: Span::new(FileId(0), 0, 0),
        };
        let goal = Prop {
            kind: PropKind::Rel {
                op: RelOp::Gt,
                lhs: n,
                rhs: Term::Nat(1),
            },
            span: Span::new(FileId(0), 0, 0),
        };
        assert!(!arithmetic_prove(&[fact], &goal, None));
    }

    fn custom(name: &str, args: Vec<Term>) -> Prop {
        Prop {
            kind: PropKind::Custom {
                name: name.to_string(),
                args,
            },
            span: Span::new(FileId(0), 0, 0),
        }
    }

    fn forall(name: &str, body: Prop) -> Prop {
        Prop {
            kind: PropKind::Forall {
                name: name.to_string(),
                ty: TypeId(0),
                body: Box::new(body),
            },
            span: Span::new(FileId(0), 0, 0),
        }
    }

    fn conjunction(left: Prop, right: Prop) -> Prop {
        Prop {
            kind: PropKind::And(Box::new(left), Box::new(right)),
            span: Span::new(FileId(0), 0, 0),
        }
    }

    fn disjunction(left: Prop, right: Prop) -> Prop {
        Prop {
            kind: PropKind::Or(Box::new(left), Box::new(right)),
            span: Span::new(FileId(0), 0, 0),
        }
    }

    /// Clausify facts and the negated goal with one shared fresh counter.
    fn clause_inputs(facts: &[Prop], goal: &Prop) -> (Vec<Clause>, Vec<Clause>, u32) {
        let mut fresh = 0u32;
        let mut fact_clauses = Vec::new();
        for fact in facts {
            fact_clauses.extend(clausify_fact(fact, &mut fresh));
        }
        let goal_clauses = clausify_goal(goal, &mut fresh);
        (fact_clauses, goal_clauses, fresh)
    }

    #[test]
    fn forward_engine_propagates_unit_chain() {
        let p = atom("p");
        let q = atom("q");
        let r = atom("r");
        let facts = vec![
            p.clone(),
            implies(p.clone(), q.clone()),
            implies(q.clone(), r.clone()),
        ];
        let (fact_clauses, goal_clauses, mut fresh) = clause_inputs(&facts, &r);
        let report = engines::forward_engine(
            &fact_clauses,
            &goal_clauses,
            engines::Limits::forward(),
            &mut fresh,
        );
        assert!(report.proved, "forward chaining must prove the unit chain");
        assert!(
            report.inferences >= 2,
            "expected at least two forward inferences, got {}",
            report.inferences
        );
    }

    #[test]
    fn forward_engine_instantiates_universal_fact() {
        let universal = forall("x", custom("P", vec![Term::Var("x".into())]));
        let goal = custom("P", vec![Term::Nat(0)]);
        let (fact_clauses, goal_clauses, mut fresh) = clause_inputs(&[universal], &goal);
        let report = engines::forward_engine(
            &fact_clauses,
            &goal_clauses,
            engines::Limits::forward(),
            &mut fresh,
        );
        assert!(report.proved, "P(x) must forward-chain to P(0)");
    }

    #[test]
    fn forward_engine_rejects_unrelated_goal() {
        let p = atom("p");
        let q = atom("q");
        let (fact_clauses, goal_clauses, mut fresh) = clause_inputs(&[p], &q);
        let report = engines::forward_engine(
            &fact_clauses,
            &goal_clauses,
            engines::Limits::forward(),
            &mut fresh,
        );
        assert!(!report.proved);
    }

    #[test]
    fn backward_engine_decomposes_rule_body() {
        let p = atom("p");
        let q = atom("q");
        let r = atom("r");
        let facts = vec![
            p.clone(),
            implies(p.clone(), q.clone()),
            implies(q.clone(), r.clone()),
        ];
        let mut fresh = 0u32;
        let report = engines::backward_engine(
            &TypeTable::default(),
            &facts,
            &r,
            None,
            TypeId(0),
            engines::Limits::backward(),
            &mut fresh,
        );
        assert!(
            report.proved,
            "backward chaining must prove r from p -> q -> r"
        );
        assert!(
            report.inferences >= 2,
            "expected at least two rule firings, got {}",
            report.inferences
        );
    }

    #[test]
    fn backward_engine_proves_conjunction() {
        let p = atom("p");
        let q = atom("q");
        let facts = vec![p.clone(), q.clone()];
        let goal = conjunction(p, q);
        let mut fresh = 0u32;
        let report = engines::backward_engine(
            &TypeTable::default(),
            &facts,
            &goal,
            None,
            TypeId(0),
            engines::Limits::backward(),
            &mut fresh,
        );
        assert!(report.proved);
    }

    #[test]
    fn backward_engine_uses_universal_fact() {
        let universal = forall("x", custom("P", vec![Term::Var("x".into())]));
        let goal = custom("P", vec![Term::Nat(0)]);
        let mut fresh = 0u32;
        let report = engines::backward_engine(
            &TypeTable::default(),
            &[universal],
            &goal,
            None,
            TypeId(0),
            engines::Limits::backward(),
            &mut fresh,
        );
        assert!(report.proved);
    }

    #[test]
    fn backward_engine_does_not_prove_universal_from_ground_fact() {
        let ground = custom("P", vec![Term::Nat(0)]);
        let goal = forall("x", custom("P", vec![Term::Var("x".into())]));
        let mut fresh = 0u32;
        let report = engines::backward_engine(
            &TypeTable::default(),
            &[ground],
            &goal,
            None,
            TypeId(0),
            engines::Limits::backward(),
            &mut fresh,
        );
        assert!(
            !report.proved,
            "P(0) must not prove forall x. P(x); the forall constant must stay rigid"
        );
    }

    #[test]
    fn resolution_engine_reports_inferences() {
        let p = atom("p");
        let q = atom("q");
        let facts = vec![p.clone(), implies(p, q.clone())];
        let (fact_clauses, goal_clauses, mut fresh) = clause_inputs(&facts, &q);
        let report = engines::resolution_engine(
            &fact_clauses,
            &goal_clauses,
            engines::Limits::resolution(),
            &mut fresh,
        );
        assert!(report.proved);
        assert!(report.inferences > 0);
    }

    #[test]
    fn tight_resolution_budget_fails_where_forward_closure_succeeds() {
        let mut facts = vec![atom("p0")];
        for index in 0..6 {
            facts.push(implies(
                atom(&format!("p{index}")),
                atom(&format!("p{}", index + 1)),
            ));
        }
        let goal = atom("p6");
        let (fact_clauses, goal_clauses, mut fresh) = clause_inputs(&facts, &goal);

        let forward = engines::forward_engine(
            &fact_clauses,
            &goal_clauses,
            engines::Limits::forward(),
            &mut fresh,
        );
        assert!(forward.proved);

        let tight = engines::Limits {
            max_steps: 1,
            max_clauses: 512,
            max_depth: 1,
        };
        let resolution =
            engines::resolution_engine(&fact_clauses, &goal_clauses, tight, &mut fresh);
        assert!(
            !resolution.proved,
            "resolution with a one-step budget must not finish the six-link chain"
        );
    }

    #[test]
    fn strategies_exercise_distinct_engines_on_non_horn_case() {
        let p = atom("p");
        let q = atom("q");
        let r = atom("r");
        let facts = vec![
            disjunction(p.clone(), q.clone()),
            implies(p, r.clone()),
            implies(q, r.clone()),
        ];
        let forward = prove_with_strategy(Strategy::Forward, None, &facts, &r, None, TypeId(0));
        let backward = prove_with_strategy(Strategy::Backward, None, &facts, &r, None, TypeId(0));
        let resolution =
            prove_with_strategy(Strategy::Resolution, None, &facts, &r, None, TypeId(0));
        let auto = prove_with_strategy(Strategy::Auto, None, &facts, &r, None, TypeId(0));

        assert!(
            !forward,
            "forward closure must not claim the non-Horn case proved"
        );
        assert!(
            !backward,
            "Horn backward chaining must not claim the non-Horn case proved"
        );
        assert!(resolution, "resolution must prove the non-Horn case");
        assert!(auto, "the scheduler must fall through to resolution");
    }

    #[test]
    fn all_three_engines_prove_a_horn_chain() {
        let p = atom("p");
        let q = atom("q");
        let r = atom("r");
        let facts = vec![p.clone(), implies(p, q.clone()), implies(q, r.clone())];
        for strategy in [
            Strategy::Forward,
            Strategy::Backward,
            Strategy::Resolution,
            Strategy::Auto,
        ] {
            assert!(
                prove_with_strategy(strategy, None, &facts, &r, None, TypeId(0)),
                "strategy {strategy:?} failed on the Horn chain"
            );
        }
    }

    #[test]
    fn proof_cache_and_failure_info_are_observable() {
        clear_proof_cache();
        let p = atom("p");
        let q = atom("q");
        assert!(prove(&[p.clone()], &p, None, TypeId(0)));
        assert!(prove(&[p.clone()], &p, None, TypeId(0)));
        let (hits, misses) = proof_cache_stats();
        assert!(hits >= 1, "expected at least one cache hit");
        assert!(misses >= 1, "expected at least one cache miss");

        assert!(!prove(&[p.clone()], &q, None, TypeId(0)));
        let failure = last_failure().expect("failure info");
        assert_eq!(failure.strategy, Strategy::Auto);
    }

    #[test]
    fn prove_task_entry_point_runs_the_selected_strategy() {
        clear_proof_cache();
        let p = atom("p");
        let facts = [p.clone()];
        let task = ProofTask {
            facts: &facts,
            goal: &p,
            strategy: Strategy::Resolution,
        };
        assert!(prove_task(task, None, None, TypeId(0)));
    }

    #[test]
    fn backward_engine_accepts_preclausified_rules() {
        let p = atom("p");
        let q = atom("q");
        let r = atom("r");
        let facts = vec![p.clone(), implies(p, q.clone()), implies(q, r.clone())];
        let mut fresh = 0u32;
        let mut clauses = Vec::new();
        for fact in &facts {
            clauses.extend(clausify_fact(fact, &mut fresh));
        }
        let report = engines::backward_engine_with_clauses(
            &TypeTable::default(),
            &facts,
            &clauses,
            &r,
            None,
            TypeId(0),
            engines::Limits::backward(),
            &mut fresh,
        );
        assert!(report.proved);
    }
}

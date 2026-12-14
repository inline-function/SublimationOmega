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

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet};
use std::cell::Cell;
use std::hash::{Hash, Hasher};
use std::time::Instant;

use subl_ir::{Prim, Prop, PropKind, RelOp, Span, Term, TermPattern, Type, TypeId, TypeTable};

thread_local! {
    /// Nesting depth of premise case splits (see `structural_prove`'s
    /// Implies arm). Guards against unbounded fact-set growth.
    static PREMISE_SPLIT_DEPTH: Cell<u32> = Cell::new(0);

    /// Nesting depth of disjunction eliminations on hypothesis facts (the
    /// `Or` arm of `structural_prove`). Each elimination branches the fact
    /// set, so the nesting needs a small cap (measured blow-up otherwise).
    static OR_ELIM_DEPTH: Cell<u32> = Cell::new(0);
}

use crate::lower::is_subtype;
use crate::prove::{
    farkas_certificates, prop_eq_ignore_span, reflect_bool_equality, ring_prove, simp_prove,
    subst_prop_with, subst_result, subst_self, subst_term_with,
};
use crate::prover::context::ProofCtx;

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

// ── Session-backed compatibility layer ──────────────────────────────────
// The historical free functions below (`register_def`, `reset_proof_budget`,
// `prove_with_types`, …) are kept for the lowering pass and the existing
// tests. Each one snapshots the session inputs once and then runs the search
// against an explicit `ProofCtx`; the search itself reads no global state.

#[allow(clippy::type_complexity)]
struct Session {
    defs: std::sync::Mutex<std::sync::Arc<BTreeMap<String, (Vec<String>, Term)>>>,
    nat_returning: std::sync::Mutex<std::sync::Arc<BTreeSet<String>>>,
    budget: crate::prover::context::SharedBudget,
    hits: std::sync::atomic::AtomicUsize,
    misses: std::sync::atomic::AtomicUsize,
    last_failure: std::sync::Mutex<Option<FailureInfo>>,
    memo: crate::prover::context::SharedMemo,
}

static SESSION: std::sync::OnceLock<Session> = std::sync::OnceLock::new();
static PROVER_CONFIG: std::sync::OnceLock<crate::prover::ProverConfig> = std::sync::OnceLock::new();

fn prover_config() -> &'static crate::prover::ProverConfig {
    PROVER_CONFIG.get_or_init(crate::prover::ProverConfig::from_env)
}

fn session() -> &'static Session {
    SESSION.get_or_init(|| Session {
        defs: std::sync::Mutex::new(std::sync::Arc::new(BTreeMap::new())),
        nat_returning: std::sync::Mutex::new(std::sync::Arc::new(BTreeSet::new())),
        budget: std::sync::Arc::new(crate::prover::context::Budget::new(
            crate::config::budget_ms(),
            crate::config::budget_steps(),
        )),
        hits: std::sync::atomic::AtomicUsize::new(0),
        misses: std::sync::atomic::AtomicUsize::new(0),
        last_failure: std::sync::Mutex::new(None),
        memo: std::sync::Arc::new(std::sync::Mutex::new(BTreeMap::new())),
    })
}

fn compat_ctx<'a>(
    strategy: Strategy,
    types: Option<&'a TypeTable>,
    facts: &'a [Prop],
    goal: &'a Prop,
    self_term: Option<&'a Term>,
    nat_ty: TypeId,
) -> crate::prover::ProofCtx<'a> {
    let session = session();
    // In `--fast` mode the budget is armed once per function (see
    // `begin_function_budget`); resetting here would multiply it.
    if !crate::config::fast() {
        session.budget.reset(crate::config::budget_ms());
    }
    let defs = session.defs.lock().unwrap().clone();
    let nat_returning = {
        let mut set = session.nat_returning.lock().unwrap().as_ref().clone();
        set.extend(crate::config::nat_returning_snapshot());
        std::sync::Arc::new(set)
    };
    crate::prover::ProofCtx::shared(
        prover_config(),
        facts,
        goal,
        types,
        defs,
        nat_ty,
        nat_returning,
        self_term,
        strategy,
        session.budget.clone(),
    )
    .with_shared_memo(session.memo.clone())
}

/// `(e : T)` from the ground type facts plus the *quantified* signature facts
/// (`∀x. (x:T) → (f(x) : T)`) by instantiating the latter.
fn prove_typeof_with_facts(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
) -> bool {
    if type_prove(types, facts, goal) {
        return true;
    }
    // Only *applications* need signature instantiation (`(listLength(t) : Nat)`);
    // variable goals are fully handled by `type_prove`. Without this guard every
    // `(x : T)` premise pays a full fact scan, which is catastrophically slow on
    // large modules.
    if !matches!(
        &goal.kind,
        PropKind::TypeOf {
            term: Term::App { .. },
            ..
        }
    ) {
        return false;
    }
    for fact in facts.iter().take(64) {
        if !matches!(fact.kind, PropKind::Forall { .. }) {
            continue;
        }
        let mut fuel = 64usize;
        if match_fact_instantiation(ctx, types, facts, goal, fact, 0, &mut fuel) {
            return true;
        }
    }
    false
}

/// Goals that only an inconsistency can close (`False`, `true = false`).
fn goal_is_false_like(goal: &Prop) -> bool {
    match &goal.kind {
        PropKind::False => true,
        PropKind::Rel {
            op: RelOp::Eq,
            lhs,
            rhs,
        } => {
            matches!(
                (lhs, rhs),
                (Term::Bool(true), Term::Bool(false)) | (Term::Bool(false), Term::Bool(true))
            )
        }
        _ => false,
    }
}

/// Peel binders / premises and return the concluding proposition without
/// cloning. Used as a cheap shape guard before the expensive fact matcher.
fn peel_fact_conclusion(fact: &Prop) -> &Prop {
    let mut current = fact;
    loop {
        match &current.kind {
            PropKind::Forall { body, .. } => current = body,
            PropKind::Implies(_, conclusion) => current = conclusion,
            _ => return current,
        }
    }
}

/// Structural pattern matching on terms: `names` are metavariables.
#[allow(dead_code)]
fn match_term_pattern(
    template: &Term,
    target: &Term,
    names: &BTreeSet<String>,
    map: &mut BTreeMap<String, Term>,
) -> bool {
    match template {
        Term::Var(name) if names.contains(name) => match map.get(name) {
            Some(previous) => previous == target,
            None => {
                map.insert(name.clone(), target.clone());
                true
            }
        },
        Term::App {
            func: template_func,
            args: template_args,
        } => {
            let Term::App {
                func: target_func,
                args: target_args,
            } = target
            else {
                return false;
            };
            template_args.len() == target_args.len()
                && match_term_pattern(template_func, target_func, names, map)
                && template_args
                    .iter()
                    .zip(target_args)
                    .all(|(left, right)| match_term_pattern(left, right, names, map))
        }
        _ => template == target,
    }
}

/// Use a definitional equation fact (`∀…. f(params) = body`) to rewrite the
/// left-hand side of a goal `lhs = rhs`. Returns the rewritten goal together
/// with the fact's non-type premises, which the caller must prove.
#[allow(dead_code)]
fn rewrite_by_definition(fact: &Prop, lhs: &Term, rhs: &Term) -> Option<(Prop, Vec<Prop>)> {
    let Term::App { .. } = lhs else {
        return None;
    };
    let mut names: BTreeSet<String> = BTreeSet::new();
    let mut premises: Vec<Prop> = Vec::new();
    let mut current = fact.clone();
    loop {
        match current.kind {
            PropKind::Forall { name, body, .. } => {
                names.insert(name);
                current = *body;
            }
            PropKind::Implies(premise, conclusion)
                if matches!(premise.kind, PropKind::TypeOf { .. }) =>
            {
                premises.push(*premise);
                current = *conclusion;
            }
            _ => break,
        }
    }
    let (extra_premises, equation) = split_implications_owned(&current);
    let mut all_premises = premises;
    all_premises.extend(extra_premises);
    let PropKind::Rel {
        op: RelOp::Eq,
        lhs: template_lhs,
        rhs: template_rhs,
    } = &equation.kind
    else {
        return None;
    };
    let mut map = BTreeMap::new();
    if !match_term_pattern(template_lhs, lhs, &names, &mut map) {
        return None;
    }
    let rewritten = Prop {
        kind: PropKind::Rel {
            op: RelOp::Eq,
            lhs: subst_term_with(template_rhs, &map),
            rhs: rhs.clone(),
        },
        span: equation.span,
    };
    let premises = all_premises
        .iter()
        .map(|premise| subst_prop_with(premise, &map))
        .collect();
    Some((rewritten, premises))
}

/// Cheap syntactic gate: does the fact set contain arithmetic at all?
fn facts_have_arithmetic(facts: &[Prop]) -> bool {
    fn term_has_arithmetic(term: &Term) -> bool {
        match term {
            Term::Nat(_) | Term::Rat(..) => true,
            Term::Add(l, r) | Term::Sub(l, r) | Term::Mul(l, r) | Term::Div(l, r) => {
                term_has_arithmetic(l) || term_has_arithmetic(r)
            }
            Term::App { func, args } => {
                term_has_arithmetic(func) || args.iter().any(term_has_arithmetic)
            }
            Term::Field { receiver, .. } => term_has_arithmetic(receiver),
            Term::If {
                cond,
                then_branch,
                else_branch,
            } => {
                term_has_arithmetic(cond)
                    || term_has_arithmetic(then_branch)
                    || term_has_arithmetic(else_branch)
            }
            Term::Cmp { lhs, rhs, .. } => term_has_arithmetic(lhs) || term_has_arithmetic(rhs),
            Term::Lambda { body, .. } => term_has_arithmetic(body),
            _ => false,
        }
    }
    facts.iter().any(|fact| match &fact.kind {
        PropKind::Rel { lhs, rhs, .. } => term_has_arithmetic(lhs) || term_has_arithmetic(rhs),
        PropKind::Not(inner) => matches!(&inner.kind, PropKind::Rel { .. }),
        _ => false,
    })
}

/// Collect subterms of a term (bounded depth).
fn collect_subterms(term: &Term, out: &mut Vec<Term>, depth: usize) {
    if depth > 6 || out.len() >= 64 {
        return;
    }
    out.push(term.clone());
    match term {
        Term::Add(l, r) | Term::Sub(l, r) | Term::Mul(l, r) | Term::Div(l, r) => {
            collect_subterms(l, out, depth + 1);
            collect_subterms(r, out, depth + 1);
        }
        Term::App { func, args } => {
            collect_subterms(func, out, depth + 1);
            for arg in args {
                collect_subterms(arg, out, depth + 1);
            }
        }
        Term::Field { receiver, .. } => collect_subterms(receiver, out, depth + 1),
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_subterms(cond, out, depth + 1);
            collect_subterms(then_branch, out, depth + 1);
            collect_subterms(else_branch, out, depth + 1);
        }
        Term::Cmp { lhs, rhs, .. } => {
            collect_subterms(lhs, out, depth + 1);
            collect_subterms(rhs, out, depth + 1);
        }
        _ => {}
    }
}

/// Linear arithmetic contradiction: the facts prove `0 = 1`.
fn facts_linear_absurd(ctx: &ProofCtx<'_>, _types: &TypeTable, facts: &[Prop]) -> bool {
    let nat = ctx.nat_ty;
    let absurd = Prop {
        kind: PropKind::Rel {
            op: RelOp::Eq,
            lhs: Term::Nat(0),
            rhs: Term::Nat(1),
        },
        span: Span::new(subl_ir::FileId(0), 0, 0),
    };
    // Definitional unfolding first: `listLength(Cons(a, t)) = 0` becomes
    // `1 + listLength(t) = 0`, which is what the decision procedure needs to
    // see the contradiction.
    let reduced: Vec<Prop> = facts
        .iter()
        .take(64)
        .map(|f| reduce_rel_terms(ctx, f))
        .collect();
    let mut extended = reduced.clone();
    // `Nat` non-negativity for applications: `listLength(t) ≥ 0` follows from
    // the (quantified) return-type fact, so ask `type_prove` for each subterm.
    let mut terms = Vec::new();
    for fact in reduced.iter().take(64) {
        if let PropKind::Rel { lhs, rhs, .. } = &fact.kind {
            collect_subterms(lhs, &mut terms, 0);
            collect_subterms(rhs, &mut terms, 0);
        }
    }
    for term in terms.iter().take(48) {
        if matches!(term, Term::Nat(_) | Term::Var(_)) {
            continue;
        }
        // Applications of functions whose declared return type is exactly `Nat`
        // are non-negative. This is what makes `0 ≤ listLength(t)` available
        // (generic functions have no ground return-type fact).
        let nat_application = match term {
            Term::App { func, .. } => matches!(
                func.as_ref(),
                Term::Var(name) if ctx.nat_returning.contains(name)
            ),
            _ => false,
        };
        if nat_application {
            extended.push(Prop {
                kind: PropKind::Rel {
                    op: RelOp::Le,
                    lhs: Term::Nat(0),
                    rhs: term.clone(),
                },
                span: absurd.span,
            });
            continue;
        }
    }
    crate::prove::linarith_prove(&extended, &absurd, None, nat)
        || crate::prove::linarith_prove(facts, &absurd, None, nat)
}

pub fn reset_proof_budget() {
    session().budget.reset(crate::config::budget_ms());
}

/// Marks the start of one function's proof scope (`--fast` mode).
pub fn begin_function_budget() {
    session()
        .budget
        .begin_function(crate::config::budget_steps());
}

/// Marks the start of one obligation's proof scope. The wall-clock deadline
/// is cleared so the next `reset` re-arms it; nested `prove` entry points
/// inside the obligation then only tighten it (see `Budget::reset`).
pub fn begin_obligation_budget() {
    session().budget.begin_obligation();
}

fn reset_proof_budget_ms(millis: u64) {
    session().budget.reset(millis);
}

pub fn clear_proof_cache() {
    session().memo.lock().unwrap().clear();
    session()
        .hits
        .store(0, std::sync::atomic::Ordering::Relaxed);
    session()
        .misses
        .store(0, std::sync::atomic::Ordering::Relaxed);
    *session().last_failure.lock().unwrap() = None;
}

pub fn proof_cache_stats() -> (usize, usize) {
    (
        session().hits.load(std::sync::atomic::Ordering::Relaxed),
        session().misses.load(std::sync::atomic::Ordering::Relaxed),
    )
}

/// Register a δ-rule for a non-opaque function definition.
pub fn register_def(name: String, params: Vec<String>, body: Term) {
    let mut defs = session().defs.lock().unwrap();
    let mut map = (*defs).as_ref().clone();
    map.insert(name, (params, body));
    *defs = std::sync::Arc::new(map);
}

pub fn clear_defs() {
    *session().defs.lock().unwrap() = std::sync::Arc::new(BTreeMap::new());
}

fn unfold_def(defs: &BTreeMap<String, (Vec<String>, Term)>, term: &Term) -> Option<Term> {
    let Term::App { func, args } = term else {
        return None;
    };
    let Term::Var(name) = func.as_ref() else {
        return None;
    };
    let (params, body) = defs.get(name)?.clone();
    if params.len() != args.len() {
        return None;
    }
    let mut map = BTreeMap::new();
    for (param, arg) in params.iter().zip(args.iter()) {
        map.insert(param.clone(), arg.clone());
    }
    let unfolded = subst_term_with(&body, &map);
    if &unfolded == term {
        return None;
    }
    Some(unfolded)
}

/// Cheap structural fingerprint for the proof cache. We deliberately avoid
/// `Debug` here: a fact set can contain large recursive definition terms, and
/// formatting them made the cache key construction dominate (and sometimes
/// stall) proof search.
fn prop_fingerprint(prop: &Prop, hasher: &mut DefaultHasher) {
    std::mem::discriminant(&prop.kind).hash(hasher);
    match &prop.kind {
        PropKind::Atom(name) => name.hash(hasher),
        PropKind::True | PropKind::False => {}
        PropKind::Rel { op, lhs, rhs } => {
            std::mem::discriminant(op).hash(hasher);
            term_fingerprint(lhs, hasher);
            term_fingerprint(rhs, hasher);
        }
        PropKind::TypeOf { term, ty } => {
            term_fingerprint(term, hasher);
            ty.0.hash(hasher);
        }
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => {
            prop_fingerprint(left, hasher);
            prop_fingerprint(right, hasher);
        }
        PropKind::Not(inner) => prop_fingerprint(inner, hasher),
        PropKind::Companion {
            name,
            type_args,
            args,
        } => {
            name.hash(hasher);
            for ty in type_args {
                ty.0.hash(hasher);
            }
            for arg in args {
                term_fingerprint(arg, hasher);
            }
        }
        PropKind::Custom { name, args } => {
            name.hash(hasher);
            for arg in args {
                term_fingerprint(arg, hasher);
            }
        }
        PropKind::Forall { name, ty, body } | PropKind::Exists { name, ty, body } => {
            name.hash(hasher);
            ty.0.hash(hasher);
            prop_fingerprint(body, hasher);
        }
        PropKind::ForallProp { name, body } | PropKind::ExistsProp { name, body } => {
            name.hash(hasher);
            prop_fingerprint(body, hasher);
        }
    }
}

fn term_fingerprint(term: &Term, hasher: &mut DefaultHasher) {
    std::mem::discriminant(term).hash(hasher);
    match term {
        Term::Nat(value) => value.hash(hasher),
        Term::Rat(numerator, denominator) => {
            numerator.hash(hasher);
            denominator.hash(hasher);
        }
        Term::Str(value) => value.hash(hasher),
        Term::Bool(value) => value.hash(hasher),
        Term::Null | Term::SelfValue => {}
        Term::Var(name) => name.hash(hasher),
        Term::Add(left, right)
        | Term::Sub(left, right)
        | Term::Mul(left, right)
        | Term::Div(left, right) => {
            term_fingerprint(left, hasher);
            term_fingerprint(right, hasher);
        }
        Term::App { func, args } => {
            term_fingerprint(func, hasher);
            for arg in args {
                term_fingerprint(arg, hasher);
            }
        }
        Term::Field { receiver, name } => {
            term_fingerprint(receiver, hasher);
            name.hash(hasher);
        }
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            term_fingerprint(cond, hasher);
            term_fingerprint(then_branch, hasher);
            term_fingerprint(else_branch, hasher);
        }
        Term::Lambda { params, body } => {
            for param in params {
                param.hash(hasher);
            }
            term_fingerprint(body, hasher);
        }
        Term::Cmp { op, lhs, rhs } => {
            std::mem::discriminant(op).hash(hasher);
            term_fingerprint(lhs, hasher);
            term_fingerprint(rhs, hasher);
        }
        Term::Match { scrutinee, arms } => {
            term_fingerprint(scrutinee, hasher);
            for arm in arms {
                term_pattern_fingerprint(&arm.pattern, hasher);
                if let Some(guard) = &arm.guard {
                    term_fingerprint(guard, hasher);
                }
                term_fingerprint(&arm.body, hasher);
            }
        }
    }
}

fn term_pattern_fingerprint(pattern: &subl_ir::TermPattern, hasher: &mut DefaultHasher) {
    std::mem::discriminant(pattern).hash(hasher);
    match pattern {
        subl_ir::TermPattern::Wild => {}
        subl_ir::TermPattern::Bind(name) => name.hash(hasher),
        subl_ir::TermPattern::Ctor { name, bindings } => {
            name.hash(hasher);
            for binding in bindings {
                binding.hash(hasher);
            }
        }
        subl_ir::TermPattern::Nat(value) => value.hash(hasher),
        subl_ir::TermPattern::Str(value) => value.hash(hasher),
        subl_ir::TermPattern::Bool(value) => value.hash(hasher),
    }
}

fn facts_fingerprint(facts: &[Prop]) -> u64 {
    let mut hasher = DefaultHasher::new();
    facts.len().hash(&mut hasher);
    for fact in facts {
        prop_fingerprint(fact, &mut hasher);
    }
    hasher.finish()
}

pub fn last_failure() -> Option<FailureInfo> {
    session().last_failure.lock().unwrap().clone()
}

fn record_failure(failure: FailureInfo) {
    *session().last_failure.lock().unwrap() = Some(failure);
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

pub(crate) fn unify_term(left: &Term, right: &Term, subst: &mut BTreeMap<String, Term>) -> bool {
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
        (PropKind::And(left_a, left_b), PropKind::And(right_a, right_b))
        | (PropKind::Or(left_a, left_b), PropKind::Or(right_a, right_b))
        | (PropKind::Implies(left_a, left_b), PropKind::Implies(right_a, right_b))
        | (PropKind::Iff(left_a, left_b), PropKind::Iff(right_a, right_b)) => {
            unify_prop(left_a, right_a, subst) && unify_prop(left_b, right_b, subst)
        }
        (PropKind::Not(left), PropKind::Not(right)) => unify_prop(left, right, subst),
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
        ) if left_ty == right_ty => {
            // Alpha-rename both bodies before comparing so the binders line up.
            if std::env::var_os("SUBL_NO_FORALL_UNIFY").is_some() {
                return false;
            }
            let mut counter = 0u32;
            let left_body = freshen_bound_vars(left_body, &mut counter);
            let right_body = freshen_bound_vars(right_body, &mut counter);
            let mut map = BTreeMap::new();
            map.insert(right_name.clone(), Term::Var(left_name.clone()));
            let right_body = subst_prop_with(&right_body, &map);
            unify_prop(&left_body, &right_body, subst)
        }
        (PropKind::ForallProp { body: left, .. }, PropKind::ForallProp { body: right, .. })
        | (PropKind::ExistsProp { body: left, .. }, PropKind::ExistsProp { body: right, .. }) => {
            let mut counter = 0u32;
            let left = freshen_bound_vars(left, &mut counter);
            let right = freshen_bound_vars(right, &mut counter);
            unify_prop(&left, &right, subst)
        }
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

/// Cheap structural closure used before the full search engines:
///
/// * a goal that is a fact verbatim,
/// * a disjunction with a provable side,
/// * a conjunction with two provable sides,
/// * one step of modus ponens (`P → Q` where both `Q` is the goal and `P` is a
///   fact).
///
/// Function call postconditions are stored as `Companion → post` together with
/// the `Companion` unit, so this discharges a call's postcondition without
/// entering a search that may be swamped by a large fact set.
fn shallow_prove(facts: &[Prop], goal: &Prop) -> bool {
    if facts.iter().any(|fact| prop_eq_ignore_span(fact, goal)) {
        return true;
    }
    match &goal.kind {
        PropKind::Or(left, right) => shallow_prove(facts, left) || shallow_prove(facts, right),
        PropKind::And(left, right) => shallow_prove(facts, left) && shallow_prove(facts, right),
        _ => {
            if facts.len() > 512 {
                return false;
            }
            facts.iter().any(|fact| {
                let PropKind::Implies(premise, conclusion) = &fact.kind else {
                    return false;
                };
                prop_eq_ignore_span(conclusion, goal)
                    && facts
                        .iter()
                        .any(|candidate| prop_eq_ignore_span(candidate, premise))
            })
        }
    }
}

/// Indices (in selection order) of the facts relevant to `goal`.
/// Returning indices lets callers borrow the fact slice instead of cloning
/// the whole selected set.
fn select_relevant_indices(facts: &[Prop], goal: &Prop) -> Vec<usize> {
    if std::env::var_os("SUBL_NO_RELEVANCE").is_some() {
        return (0..facts.len()).collect();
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
                selected.push(index);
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

fn collect_eq_rules(ctx: &ProofCtx<'_>, prop: &Prop, rules: &mut Vec<EqRule>, fresh: &mut u32) {
    // Note: this collection deliberately does NOT abort on an expired
    // budget. The deep search (ADT induction, premise splits) runs after the
    // earlier strategies have consumed the step window, and aborting here
    // silently disables all definitional rewriting exactly where it is
    // needed most; the wall-clock deadline at each `prove_side` entry still
    // bounds the total time.
    match &prop.kind {
        PropKind::Forall { name, body, .. } => {
            let marker = format!("__u{}", *fresh);
            *fresh += 1;
            let mut map = BTreeMap::new();
            map.insert(name.clone(), Term::Var(marker));
            let body = subst_prop_with(body, &map);
            collect_eq_rules(ctx, &body, rules, fresh);
        }
        PropKind::Rel {
            op: RelOp::Eq,
            lhs,
            rhs,
        } => {
            // Only function- or field-headed equations are safe definitional rewrite
            // rules. A bare-variable equation would rewrite every term.
            if matches!(
                lhs,
                Term::App { func, .. } if matches!(func.as_ref(), Term::Var(name) if !is_uvar(name))
            ) || matches!(lhs, Term::Field { .. })
            {
                // Symmetric theorems such as `add(a,b) = add(b,a)` must not
                // become rewrite rules: they can loop. Keep them as facts for
                // the search engines, but not as definitional rewrites.
                // Same-size same-head equations are the symmetric/permutation
                // case (`add(a,b) = add(b,a)`). A same-head equation whose
                // right side is *larger* is a genuine one-way expansion such as
                // `even(d) = even(mul(d,d))`; excluding it loses the rewrite
                // that finishes a parity chain.
                let same_head_cycle = match (lhs, rhs) {
                    (Term::App { func: left, .. }, Term::App { func: right, .. }) => {
                        match (left.as_ref(), right.as_ref()) {
                            (Term::Var(left), Term::Var(right)) => {
                                left == right && term_size(rhs) == term_size(lhs)
                            }
                            _ => false,
                        }
                    }
                    _ => false,
                };
                if !same_head_cycle {
                    rules.push(EqRule {
                        lhs: lhs.clone(),
                        rhs: rhs.clone(),
                    });
                }
            }
        }
        PropKind::And(left, right) => {
            collect_eq_rules(ctx, left, rules, fresh);
            collect_eq_rules(ctx, right, rules, fresh);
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
            collect_eq_rules(ctx, conclusion, rules, fresh);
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
            // Reflexive comparison: `x == x` is true, `x < x` and `x != x`
            // are false. This matters for `if a.sign != b.sign` when both are
            // the same field term.
            if lhs == rhs {
                return Some(match op {
                    RelOp::Eq | RelOp::Le | RelOp::Ge => true,
                    RelOp::Ne | RelOp::Lt | RelOp::Gt => false,
                });
            }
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
            if let Some(equal) = constructor_terms_equal(lhs, rhs) {
                return Some(match op {
                    RelOp::Eq => equal,
                    RelOp::Ne => !equal,
                    _ => return None,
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

/// Component term pairs of `Ctor(a1..an) = Ctor(b1..bn)` for the same
/// constructor with at least one argument. `None` for anything else.
fn same_constructor_arguments(lhs: &Term, rhs: &Term) -> Option<Vec<(Term, Term)>> {
    if std::env::var_os("SUBL_NO_CTOR_GOAL").is_some() {
        return None;
    }
    let (
        Term::App {
            func: left_func,
            args: left_args,
        },
        Term::App {
            func: right_func,
            args: right_args,
        },
    ) = (lhs, rhs)
    else {
        return None;
    };
    let (Term::Var(left_name), Term::Var(right_name)) = (left_func.as_ref(), right_func.as_ref())
    else {
        return None;
    };
    if !is_constructor_name(left_name)
        || left_name.rsplit('.').next() != right_name.rsplit('.').next()
        || left_args.len() != right_args.len()
        || left_args.is_empty()
    {
        return None;
    }
    Some(
        left_args
            .iter()
            .cloned()
            .zip(right_args.iter().cloned())
            .collect(),
    )
}

/// A relation that is decided outright from ground constructor terms or
/// literals, e.g. `Zero != Succ(q)` or `True = True`.
fn rel_evaluates_true(prop: &Prop) -> bool {
    match &prop.kind {
        PropKind::Rel { op, lhs, rhs } => {
            let cmp = Term::Cmp {
                op: *op,
                lhs: Box::new(lhs.clone()),
                rhs: Box::new(rhs.clone()),
            };
            eval_bool(&cmp) == Some(true)
        }
        PropKind::Not(inner) => match &inner.kind {
            PropKind::Rel { op, lhs, rhs } => {
                let cmp = Term::Cmp {
                    op: *op,
                    lhs: Box::new(lhs.clone()),
                    rhs: Box::new(rhs.clone()),
                };
                eval_bool(&cmp) == Some(false)
            }
            _ => false,
        },
        _ => false,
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
                None => {
                    let then_branch = reduce_term(then_branch, depth + 1);
                    let else_branch = reduce_term(else_branch, depth + 1);
                    // `if c then x else x = x` is a tautology and is common in
                    // definitions that dispatch on a field but return the same
                    // branch (e.g. `myIntCmp` on equal signs).
                    if then_branch == else_branch {
                        return then_branch;
                    }
                    Term::If {
                        cond: Box::new(cond),
                        then_branch: Box::new(then_branch),
                        else_branch: Box::new(else_branch),
                    }
                }
            }
        }
        Term::Cmp { op, lhs, rhs } => {
            let lhs = reduce_term(lhs, depth + 1);
            let rhs = reduce_term(rhs, depth + 1);
            // `true == x` and `false != x` are `x`; `x == true` and `x != false`
            // likewise. `false == x` would need `!x`, which the term language
            // does not have as a primitive.
            match (*op, &lhs, &rhs) {
                (RelOp::Eq, Term::Bool(true), _) => return rhs,
                (RelOp::Eq, _, Term::Bool(true)) => return lhs,
                (RelOp::Ne, Term::Bool(false), _) => return rhs,
                (RelOp::Ne, _, Term::Bool(false)) => return lhs,
                _ => {}
            }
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
        // Unfolding `f(a, b)` while any argument is still an unreduced call or
        // field projection would copy it into the `Match` arms and lose the
        // chance to reduce it (e.g. `myNatEq(x.abs, Zero)` must project `x.abs`
        // before `myNatEq` unfolds into a `Match` on the field term). A
        // `Match` only blocks in the scrutinee position: once the head argument
        // is a constructor the resulting `Match` reduces at once.
        Term::App { args, .. } => {
            let scrutinee_is_match = matches!(args.first(), Some(Term::Match { .. }));
            scrutinee_is_match
                || args.iter().any(|arg| {
                    matches!(arg, Term::Field { .. })
                        || matches!(
                            arg,
                            Term::App { func, .. }
                                if matches!(func.as_ref(), Term::Var(name) if !is_constructor_name(name))
                        )
                })
        }
        _ => false,
    }
}

fn rewrite_root_once(ctx: &ProofCtx<'_>, term: &Term, rules: &[EqRule]) -> Option<Term> {
    if ctx.is_protected_term(term) || ctx.budget_expired() {
        return None;
    }
    for rule in rules {
        if rule_is_generic(rule) && generic_rule_should_wait(term) {
            continue;
        }
        let mut subst = BTreeMap::new();
        if unify_term(term, &rule.lhs, &mut subst) {
            let next = subst_term_with(&rule.rhs, &subst);
            if next != *term && term_size(&next) <= ctx.rewrite_size.get() {
                return Some(next);
            }
        }
    }
    None
}

fn rewrite_once(ctx: &ProofCtx<'_>, term: &Term, rules: &[EqRule], depth: usize) -> Option<Term> {
    if depth > 256 || ctx.is_protected_term(term) || ctx.budget_expired() {
        return None;
    }
    // Rewrite function arguments before the call itself. This exposes inner
    // constructors (e.g. `myNot(myNatEven(...))` -> `myNot(myNot(...))`) so a
    // specific rule can fire before a generic unfolding rule.  A specific rule
    // (a fact such as `add(n, Z) = n`) always wins over the generic function
    // unfolding rule, so the equation is used instead of blowing the call up
    // into an irreducible `Match`.
    if let Some(next) = rewrite_root_once(ctx, term, rules) {
        return Some(next);
    }
    match term {
        Term::App { func, args } => {
            if matches!(
                func.as_ref(),
                Term::Var(name) if is_constructor_name(name)
            ) {
                for (index, arg) in args.iter().enumerate() {
                    if let Some(arg) = rewrite_once(ctx, arg, rules, depth + 1) {
                        let mut args = args.clone();
                        args[index] = arg;
                        return Some(Term::App {
                            func: func.clone(),
                            args,
                        });
                    }
                }
                return None;
            }
            if let Some(func) = rewrite_once(ctx, func, rules, depth + 1) {
                return Some(Term::App {
                    func: Box::new(func),
                    args: args.clone(),
                });
            }
            for (index, arg) in args.iter().enumerate() {
                if let Some(arg) = rewrite_once(ctx, arg, rules, depth + 1) {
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
            if let Some(left) = rewrite_once(ctx, left, rules, depth + 1) {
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
            if let Some(right) = rewrite_once(ctx, right, rules, depth + 1) {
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
            rewrite_once(ctx, receiver, rules, depth + 1).map(|receiver| Term::Field {
                receiver: Box::new(receiver),
                name: name.clone(),
            })
        }
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            if let Some(cond) = rewrite_once(ctx, cond, rules, depth + 1) {
                return Some(Term::If {
                    cond: Box::new(cond),
                    then_branch: then_branch.clone(),
                    else_branch: else_branch.clone(),
                });
            }
            if let Some(then_branch) = rewrite_once(ctx, then_branch, rules, depth + 1) {
                return Some(Term::If {
                    cond: cond.clone(),
                    then_branch: Box::new(then_branch),
                    else_branch: else_branch.clone(),
                });
            }
            rewrite_once(ctx, else_branch, rules, depth + 1).map(|else_branch| Term::If {
                cond: cond.clone(),
                then_branch: then_branch.clone(),
                else_branch: Box::new(else_branch),
            })
        }
        Term::Match { scrutinee, arms } => {
            let scrutinee = rewrite_once(ctx, scrutinee, rules, depth + 1)?;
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

fn normalize_term(ctx: &ProofCtx<'_>, term: &Term, rules: &[EqRule]) -> Term {
    // Try a specific user rule at the root before definitional inlining.  A
    // theorem such as `add(n, 0) = n` matches `myNatAdd(b, Zero)`, but inlining
    // the definition turns that into a `Match` on `b` and the rule can no
    // longer fire.
    let mut current = match rewrite_root_once(ctx, term, rules) {
        Some(next) => reduce_term(&next, 0),
        None => reduce_term(term, 0),
    };
    for _ in 0..ctx.rewrite_steps.get() {
        let Some(next) = rewrite_once(ctx, &current, rules, 0) else {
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

fn reduce_rel_terms(_ctx: &ProofCtx<'_>, prop: &Prop) -> Prop {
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

fn rewrite_rel_terms(ctx: &ProofCtx<'_>, prop: &Prop, rules: &[EqRule]) -> Prop {
    match &prop.kind {
        PropKind::Rel { op, lhs, rhs } => {
            let lhs = normalize_term(ctx, lhs, rules);
            let rhs = normalize_term(ctx, rhs, rules);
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
    split_first_if_prop_cond(prop).map(|(_, then_goal, else_goal)| (then_goal, else_goal))
}

/// Split a goal mentioning `if c then a else b`: each branch must hold under
/// its guard. The caller gets the guard so it can assume `c` for the then
/// branch and `¬c` for the else branch — without the guard facts the split
/// demands both branches unconditionally, which is sound but far too weak
/// (`if (e == h) True else mem(e, t) = True` would need `mem(e, t)` outright).
fn split_first_if_prop_cond(prop: &Prop) -> Option<(Term, Prop, Prop)> {
    let PropKind::Rel { op, lhs, rhs } = &prop.kind else {
        return None;
    };
    let make = |lhs: Term, rhs: Term| Prop {
        kind: PropKind::Rel { op: *op, lhs, rhs },
        span: prop.span,
    };
    if let Some((cond, lhs_then)) = replace_first_if_cond(lhs, true) {
        if let Some((_, lhs_else)) = replace_first_if_cond(lhs, false) {
            return Some((cond, make(lhs_then, rhs.clone()), make(lhs_else, rhs.clone())));
        }
    }
    if let Some((cond, rhs_then)) = replace_first_if_cond(rhs, true) {
        if let Some((_, rhs_else)) = replace_first_if_cond(rhs, false) {
            return Some((cond, make(lhs.clone(), rhs_then), make(lhs.clone(), rhs_else)));
        }
    }
    None
}

/// Like `replace_first_if`, but also reports the guard of the branch it
/// replaced.
fn replace_first_if_cond(term: &Term, use_then: bool) -> Option<(Term, Term)> {
    match term {
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let branch = if use_then { then_branch } else { else_branch };
            Some(((**cond).clone(), reduce_term(branch, 0)))
        }
        Term::App { func, args } => {
            if let Some((cond, func)) = replace_first_if_cond(func, use_then) {
                return Some((
                    cond,
                    Term::App {
                        func: Box::new(func),
                        args: args.clone(),
                    },
                ));
            }
            for (index, arg) in args.iter().enumerate() {
                if let Some((cond, arg)) = replace_first_if_cond(arg, use_then) {
                    let mut args = args.clone();
                    args[index] = arg;
                    return Some((
                        cond,
                        Term::App {
                            func: func.clone(),
                            args,
                        },
                    ));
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
            if let Some((cond, left)) = replace_first_if_cond(left, use_then) {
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
                return Some((cond, rebuilt));
            }
            if let Some((cond, right)) = replace_first_if_cond(right, use_then) {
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
                return Some((cond, rebuilt));
            }
            None
        }
        Term::Match { scrutinee, arms } => {
            if let Some((cond, scrutinee)) = replace_first_if_cond(scrutinee, use_then) {
                return Some((
                    cond,
                    Term::Match {
                        scrutinee: Box::new(scrutinee),
                        arms: arms.clone(),
                    },
                ));
            }
            for (index, arm) in arms.iter().enumerate() {
                if let Some((cond, body)) = replace_first_if_cond(&arm.body, use_then) {
                    let mut arms = arms.clone();
                    arms[index].body = body;
                    return Some((
                        cond,
                        Term::Match {
                            scrutinee: scrutinee.clone(),
                            arms,
                        },
                    ));
                }
            }
            None
        }
        Term::Lambda {
            params,
            body,
            ..
        } => replace_first_if_cond(body, use_then).map(|(cond, body)| {
            (
                cond,
                Term::Lambda {
                    params: params.clone(),
                    body: Box::new(body),
                },
            )
        }),
        _ => None,
    }
}

/// Reflect a Boolean term into the proposition it asserts (`e == h` becomes
/// the relation, a general Boolean-valued term becomes `t = True`).
fn term_as_assertion(term: &Term, span: Span) -> Prop {
    match term {
        Term::Cmp { op, lhs, rhs } => Prop {
            kind: PropKind::Rel {
                op: *op,
                lhs: (**lhs).clone(),
                rhs: (**rhs).clone(),
            },
            span,
        },
        Term::Bool(true) => Prop {
            kind: PropKind::True,
            span,
        },
        Term::Bool(false) => Prop {
            kind: PropKind::False,
            span,
        },
        _ => Prop {
            kind: PropKind::Rel {
                op: RelOp::Eq,
                lhs: term.clone(),
                rhs: Term::Bool(true),
            },
            span,
        },
    }
}

fn negate_assertion(prop: &Prop) -> Prop {
    match &prop.kind {
        PropKind::True => Prop {
            kind: PropKind::False,
            span: prop.span,
        },
        PropKind::False => Prop {
            kind: PropKind::True,
            span: prop.span,
        },
        PropKind::Not(inner) => (**inner).clone(),
        _ => Prop {
            kind: PropKind::Not(Box::new(prop.clone())),
            span: prop.span,
        },
    }
}

fn collect_term_heads(ctx: &ProofCtx<'_>, term: &Term, out: &mut BTreeSet<String>) {
    if ctx.budget_expired() {
        return;
    }
    match term {
        Term::App { func, args } => {
            if let Term::Var(name) = func.as_ref() {
                out.insert(name.rsplit('.').next().unwrap_or(name).to_string());
            }
            collect_term_heads(ctx, func, out);
            for arg in args {
                collect_term_heads(ctx, arg, out);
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
            collect_term_heads(ctx, left, out);
            collect_term_heads(ctx, right, out);
        }
        Term::Field { receiver, .. } => collect_term_heads(ctx, receiver, out),
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_term_heads(ctx, cond, out);
            collect_term_heads(ctx, then_branch, out);
            collect_term_heads(ctx, else_branch, out);
        }
        Term::Lambda { body, .. } => collect_term_heads(ctx, body, out),
        Term::Match { scrutinee, arms } => {
            collect_term_heads(ctx, scrutinee, out);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    collect_term_heads(ctx, guard, out);
                }
                collect_term_heads(ctx, &arm.body, out);
            }
        }
        _ => {}
    }
}

fn collect_prop_heads(ctx: &ProofCtx<'_>, prop: &Prop, out: &mut BTreeSet<String>) {
    if ctx.budget_expired() {
        return;
    }
    match &prop.kind {
        PropKind::Rel { lhs, rhs, .. } => {
            collect_term_heads(ctx, lhs, out);
            collect_term_heads(ctx, rhs, out);
        }
        PropKind::TypeOf { term, .. } => collect_term_heads(ctx, term, out),
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => {
            collect_prop_heads(ctx, left, out);
            collect_prop_heads(ctx, right, out);
        }
        PropKind::Not(inner) => collect_prop_heads(ctx, inner, out),
        PropKind::Companion { args, .. } | PropKind::Custom { args, .. } => {
            for arg in args {
                collect_term_heads(ctx, arg, out);
            }
        }
        PropKind::Forall { body, .. }
        | PropKind::Exists { body, .. }
        | PropKind::ForallProp { body, .. }
        | PropKind::ExistsProp { body, .. } => collect_prop_heads(ctx, body, out),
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

fn instantiate_inequality_facts(ctx: &ProofCtx<'_>, facts: &[Prop], goal: &Prop) -> Vec<Prop> {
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
    collect_prop_heads(ctx, goal, &mut goal_heads);

    let mut out = Vec::new();
    for fact in facts {
        let PropKind::Forall { name, body, .. } = &fact.kind else {
            continue;
        };
        let mut fact_heads = BTreeSet::new();
        collect_prop_heads(ctx, fact, &mut fact_heads);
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
            // Peel leading `(x : T)` premises only when they hold for the
            // candidate: a `Nat` axiom must not be instantiated at an `Int`
            // term. Without `types` nothing can be checked, so skip the fact.
            let mut current = &instance;
            let mut type_ok = true;
            while let PropKind::Implies(premise, conclusion) = &current.kind {
                let PropKind::TypeOf { term, ty } = &premise.kind else {
                    break;
                };
                let holds = ctx
                    .types
                    .is_some_and(|types| type_prove(types, facts, premise))
                    || ctx.term_has_type_in_with(ctx.types, facts, term, *ty, ctx.facts);
                if !holds {
                    type_ok = false;
                    break;
                }
                current = conclusion;
            }
            if !type_ok {
                continue;
            }
            if contains_non_eq_rel(current) {
                out.push(current.clone());
            }
            if out.len() >= 64 {
                return out;
            }
        }
    }
    out
}

fn brief_term(term: &Term) -> String {
    match term {
        Term::Var(name) => name.clone(),
        Term::App { func, args } => format!(
            "{}({})",
            brief_term(func),
            args.iter().map(brief_term).collect::<Vec<_>>().join(",")
        ),
        Term::Match { scrutinee, arms } => format!(
            "match {} {{ {} }}",
            brief_term(scrutinee),
            arms.iter()
                .map(|arm| format!("{:?} -> {}", arm.pattern, brief_term(&arm.body)))
                .collect::<Vec<_>>()
                .join("; ")
        ),
        Term::Nat(value) => value.to_string(),
        other => format!("{other:?}"),
    }
}

fn generic_definition_rules(ctx: &ProofCtx<'_>, facts: &[Prop]) -> Vec<EqRule> {
    let mut rules = Vec::new();
    let mut fresh = 0u32;
    for fact in facts {
        collect_eq_rules(ctx, fact, &mut rules, &mut fresh);
    }
    rules.retain(rule_is_generic);
    rules
}

/// Evaluate a `Bool` equality after unfolding user definitions. Used to
/// recognise a definitionally false premise (`f(x) = True` where `f(x)`
/// computes to `False`).
fn bool_equality_value(ctx: &ProofCtx<'_>, lhs: &Term, rhs: &Term, facts: &[Prop]) -> Option<bool> {
    let computable = |term: &Term| {
        matches!(
            term,
            Term::App { .. } | Term::Match { .. } | Term::Bool(_) | Term::Cmp { .. }
        )
    };
    if !computable(lhs) && !computable(rhs) {
        return None;
    }
    let rules = generic_definition_rules(ctx, facts);
    let lhs = normalize_term(ctx, lhs, &rules);
    let rhs = normalize_term(ctx, rhs, &rules);
    eval_bool(&Term::Cmp {
        op: RelOp::Eq,
        lhs: Box::new(lhs),
        rhs: Box::new(rhs),
    })
}

fn collect_definitional_rules(ctx: &ProofCtx<'_>, facts: &[Prop], goal: &Prop) -> Vec<EqRule> {
    let mut rules = Vec::new();
    let mut fresh = 0u32;
    for fact in facts {
        collect_eq_rules(ctx, fact, &mut rules, &mut fresh);
    }
    // A call's postcondition is stored as `Companion → post` next to the
    // `Companion` unit. When the unit is present, the post holds and its
    // equations may rewrite. Keep this local to facts containing the unit so a
    // postcondition whose precondition was never assumed does not leak.
    let companions: Vec<&Prop> = facts
        .iter()
        .filter(|fact| matches!(fact.kind, PropKind::Companion { .. }))
        .collect();
    if !companions.is_empty() {
        for fact in facts {
            if let PropKind::Implies(premise, conclusion) = &fact.kind {
                if matches!(premise.kind, PropKind::Companion { .. })
                    && companions
                        .iter()
                        .any(|companion| prop_eq_ignore_span(companion, premise))
                {
                    collect_eq_rules(ctx, conclusion, &mut rules, &mut fresh);
                }
            }
        }
    }
    if rules.is_empty() {
        return rules;
    }
    rules.sort_by_key(|rule| {
        (
            rule_is_generic(rule),
            std::cmp::Reverse(term_size(&rule.lhs)),
        )
    });
    let mut wanted = BTreeSet::new();
    collect_prop_heads(ctx, goal, &mut wanted);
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
            collect_term_heads(ctx, &rule.rhs, &mut wanted);
            changed |= wanted.len() != before;
        }
        if !changed {
            break;
        }
    }
    rules.retain(|rule| {
        // Generic rules are function definitions. Keep them unconditionally:
        // whenever a fact is an application of a defined function, unfolding it
        // is what turns `f(Cons(x)) = c` into `f(x) = c` or `f(Zero) = False`.
        // For a small pruned fact set (e.g. one induction premise), keep every
        // rule: a goal such as `a = b` has only variable heads, so head-based
        // filtering would drop the lemmas that rewrite `add(a, Zero)`.
        facts.len() <= 32
            || wanted.is_empty()
            || rule_is_generic(rule)
            || matches!(rule.lhs, Term::Field { .. })
            || rule_head(rule).is_some_and(|head| wanted.contains(&head))
    });
    if std::env::var_os("SUBL_RULE_TRACE").is_some() {
        eprintln!("[rules] wanted={wanted:?} count={}", rules.len());
        for rule in &rules {
            eprintln!(
                "[rule] {} => {}",
                brief_term(&rule.lhs),
                brief_term(&rule.rhs)
            );
        }
    }
    rules
}

fn prove_inequality_without_hypothesis(ctx: &ProofCtx<'_>, facts: &[Prop], goal: &Prop) -> bool {
    let rules = collect_definitional_rules(ctx, facts, goal);
    if rules.is_empty() {
        return false;
    }
    let rewritten = ctx.with_rewrite_limits(32, 256, || {
        let rewritten = rewrite_rel_terms(ctx, goal, &rules);
        reduce_rel_terms(ctx, &rewritten)
    });
    if prop_eq_ignore_span(goal, &rewritten) {
        return false;
    }
    arithmetic_prove(facts, &rewritten, None)
        || ring_prove(&rewritten)
        || simp_prove(&rewritten)
        || farkas_certificates(&[], &rewritten, None).is_some()
}

/// True when `goal` is an instance of a universally quantified fact.
///
/// Facts like an induction hypothesis `∀ b. (b : T) → f(n,b) = f(b,n)` are
/// universal over `b`, so the search engines can use them, but the definitional
/// rewriter deliberately never turns a same-headed symmetric equation into a
/// rewrite rule (it would loop). Matching the goal against a fact's body with a
/// one-way substitution recovers those uses without looping: only the fact's
/// own binders are treated as metavariables.
fn fact_instance_prove(
    ctx: &ProofCtx<'_>,
    types: Option<&TypeTable>,
    facts: &[Prop],
    goal: &Prop,
    depth: usize,
) -> bool {
    if !ctx.enter_fact_instance() {
        return false;
    }
    let result = fact_instance_prove_inner(ctx, types, facts, goal, depth);
    ctx.exit_fact_instance();
    result
}

fn fact_instance_prove_inner(
    ctx: &ProofCtx<'_>,
    types: Option<&TypeTable>,
    facts: &[Prop],
    goal: &Prop,
    depth: usize,
) -> bool {
    if ctx.wall_budget_expired() {
        return false;
    }
    let Some(types) = types else {
        return false;
    };
    let mut counter = 0u32;
    if std::env::var_os("SUBL_FI_TRACE").is_some() {
        eprintln!("[fi] enter goal={} facts={}", brief_prop(goal), facts.len());
    }
    // Try the most recently added facts first: local lemmas and the premise just
    // assumed by `structural_prove` are appended last, and they are the most
    // likely to close the goal. Iterating the stdlib facts first makes deep
    // backward chaining blow the per-goal budget.
    let scan: Vec<Prop> = ctx
        .candidates_for(facts, goal)
        .unwrap_or_else(|| facts.to_vec());
    for fact in &scan {
        if fact_instance_matches(ctx, types, facts, fact, goal, &mut counter, depth) {
            if std::env::var_os("SUBL_FI_TRACE").is_some() {
                eprintln!("[fi] proved by {}", brief_prop(fact));
            }
            return true;
        }
        if ctx.budget_expired() {
            break;
        }
    }
    // Opt-in V2 pass, only after the historical matcher failed for every fact.
    // This keeps every existing success on the old path and pays the extra
    // cost only on goals that would otherwise be unprovable.
    if ctx.config.fact_apply_v2 && !matches!(goal.kind, PropKind::Implies(..)) {
        for fact in facts.iter().rev() {
            if ctx.budget_expired() {
                break;
            }
            if !fact_needs_v2(fact) {
                continue;
            }
            if std::env::var_os("SUBL_V2_TRACE").is_some() {
                eprintln!(
                    "[v2] try goal={} fact={}",
                    brief_prop(goal),
                    brief_prop(fact)
                );
            }
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(50);
            if fact_apply_v2_deadline(ctx, types, facts, fact, goal, &mut counter, deadline) {
                return true;
            }
        }
    }
    false
}

fn fact_instance_matches(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    fact: &Prop,
    goal: &Prop,
    counter: &mut u32,
    depth: usize,
) -> bool {
    // First reproduce the historical peeling (one leading `∀` group, then the
    // type premises). If that matches, behaviour is unchanged for all existing
    // proofs. Only if it cannot match do we retry with interleaved peeling,
    // which is what makes multi-parameter lemmas (`∀x.(x:T)→∀y.(y:T)→body`)
    // usable.
    if fact_instance_matches_with(ctx, types, facts, fact, goal, counter, depth, false, true) {
        return true;
    }
    let retry_reason = if std::env::var_os("SUBL_NO_INTERLEAVED").is_some() {
        Some("disabled")
    } else if fact.span.file != goal.span.file {
        Some("file")
    } else if !matches!(goal.kind, PropKind::Implies(..)) {
        Some("not-implies")
    } else if !fact_has_unpeeled_binders(fact) {
        Some("no-unpeeled")
    } else {
        None
    };
    if std::env::var_os("SUBL_FI_RETRY").is_some() {
        match retry_reason {
            Some(reason) => eprintln!(
                "[retry] skip {reason} goal={} fact={}",
                brief_prop(goal),
                brief_prop(fact)
            ),
            None => eprintln!(
                "[retry] try goal={} fact={}",
                brief_prop(goal),
                brief_prop(fact)
            ),
        }
    }
    if retry_reason.is_some() {
        return false;
    }
    fact_instance_matches_with(ctx, types, facts, fact, goal, counter, depth, true, true)
}

/// Opt-in, narrowly gated fact application (enabled by `ProverConfig::fact_apply_v2`).
///
/// The historical matcher peels one `∀` group and only retries interleaved
/// parameter/type premises for implication goals.  This path is used only for
/// non-implication goals against multi-parameter facts, so every proof that
/// succeeds today keeps using the old path first.
/// Only facts that the historical matcher cannot apply are routed to V2:
/// at least two parameter binders, and either a `∀` result after the premises
/// or a large (>= 5 conjunct) premise.
fn fact_needs_v2(fact: &Prop) -> bool {
    fn count_conjuncts(prop: &Prop) -> usize {
        match &prop.kind {
            PropKind::And(left, right) => count_conjuncts(left) + count_conjuncts(right),
            _ => 1,
        }
    }
    let mut binders = 0usize;
    let mut seen_implies = false;
    let mut big_premise = false;
    let mut custom_premise = false;
    let mut trailing_forall = false;
    let mut current = fact;
    loop {
        match &current.kind {
            PropKind::Forall { body, .. } => {
                binders += 1;
                if seen_implies {
                    trailing_forall = true;
                }
                current = body.as_ref();
            }
            PropKind::Implies(premise, conclusion)
                if matches!(premise.kind, PropKind::TypeOf { .. }) =>
            {
                current = conclusion.as_ref();
            }
            PropKind::Implies(premise, conclusion) => {
                seen_implies = true;
                if count_conjuncts(premise) >= 5 {
                    big_premise = true;
                }
                if matches!(premise.kind, PropKind::Custom { .. }) {
                    custom_premise = true;
                }
                current = conclusion.as_ref();
            }
            _ => break,
        }
    }
    binders >= 2 && trailing_forall && (big_premise || custom_premise)
}

fn fact_apply_v2_deadline(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    fact: &Prop,
    goal: &Prop,
    counter: &mut u32,
    deadline: std::time::Instant,
) -> bool {
    let mut binders = Vec::new();
    let mut type_premises = Vec::new();
    let mut premises = Vec::new();
    let mut current = fact.clone();
    loop {
        if std::time::Instant::now() >= deadline || ctx.budget_expired() {
            return false;
        }
        match &current.kind {
            PropKind::Forall { name, body, .. } => {
                binders.push(name.clone());
                current = body.as_ref().clone();
            }
            PropKind::Implies(premise, conclusion)
                if matches!(premise.kind, PropKind::TypeOf { .. }) =>
            {
                type_premises.push(premise.as_ref().clone());
                current = conclusion.as_ref().clone();
            }
            PropKind::Implies(premise, conclusion) => {
                premises.push(premise.as_ref().clone());
                current = conclusion.as_ref().clone();
            }
            _ => break,
        }
    }
    if binders.is_empty() {
        return false;
    }
    let mut map = BTreeMap::new();
    for name in &binders {
        let fresh = format!("__uifv2{}", *counter);
        *counter += 1;
        map.insert(name.clone(), Term::Var(fresh));
    }
    let result = subst_prop_with(&current, &map);
    let mut subst = BTreeMap::new();
    if !unify_prop(&result, goal, &mut subst) {
        return false;
    }
    // Some parameter metavariables do not occur in the goal (e.g. the `n` of
    // `myApproxTotal` when the goal only mentions `m` and `h`). Bind them from
    // facts by unifying the instantiated premise leaves, then check.
    for premise in &premises {
        bind_metavars_from_facts(ctx, types, facts, premise, &mut subst, deadline);
    }
    for premise in type_premises.iter().chain(premises.iter()) {
        if std::time::Instant::now() >= deadline || ctx.budget_expired() {
            return false;
        }
        let instantiated = subst_prop_with(premise, &subst);
        if !premise_holds_v2(ctx, types, facts, &instantiated, 0, deadline) {
            return false;
        }
    }
    true
}

#[allow(clippy::only_used_in_recursion)]
fn bind_metavars_from_facts(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    premise: &Prop,
    subst: &mut BTreeMap<String, Term>,
    deadline: std::time::Instant,
) {
    if std::time::Instant::now() >= deadline {
        return;
    }
    match &premise.kind {
        PropKind::And(left, right) => {
            bind_metavars_from_facts(ctx, types, facts, left, subst, deadline);
            bind_metavars_from_facts(ctx, types, facts, right, subst, deadline);
        }
        PropKind::TypeOf { .. } => {}
        _ => {
            let instantiated = subst_prop_with(premise, subst);
            if !contains_metavar(&instantiated) {
                return;
            }
            for fact in facts {
                if std::time::Instant::now() >= deadline {
                    return;
                }
                let mut extra = BTreeMap::new();
                if unify_prop(fact, &instantiated, &mut extra) {
                    for (name, term) in extra {
                        subst.entry(name).or_insert(term);
                    }
                    return;
                }
            }
        }
    }
}

fn contains_metavar(prop: &Prop) -> bool {
    // Walk the prop looking for V2 metavariables.
    fn term_has(term: &Term) -> bool {
        match term {
            Term::Var(name) => name.starts_with("__uifv2"),
            Term::App { func, args } => term_has(func) || args.iter().any(term_has),
            Term::Field { receiver, .. } => term_has(receiver),
            Term::Add(a, b) | Term::Sub(a, b) | Term::Mul(a, b) | Term::Div(a, b) => {
                term_has(a) || term_has(b)
            }
            Term::Cmp { lhs, rhs, .. } => term_has(lhs) || term_has(rhs),
            Term::If {
                cond,
                then_branch,
                else_branch,
            } => term_has(cond) || term_has(then_branch) || term_has(else_branch),
            Term::Lambda { params, body } => {
                params.iter().any(|p| p.starts_with("__uifv2")) || term_has(body)
            }
            Term::Match { scrutinee, arms } => {
                term_has(scrutinee)
                    || arms
                        .iter()
                        .any(|arm| arm.guard.as_ref().is_some_and(term_has) || term_has(&arm.body))
            }
            _ => false,
        }
    }
    fn prop_has(prop: &Prop) -> bool {
        match &prop.kind {
            PropKind::Rel { lhs, rhs, .. } => term_has(lhs) || term_has(rhs),
            PropKind::TypeOf { term, .. } => term_has(term),
            PropKind::And(l, r)
            | PropKind::Or(l, r)
            | PropKind::Implies(l, r)
            | PropKind::Iff(l, r) => prop_has(l) || prop_has(r),
            PropKind::Not(inner) => prop_has(inner),
            PropKind::Forall { name, body, .. } | PropKind::Exists { name, body, .. } => {
                name.starts_with("__uifv2") || prop_has(body)
            }
            PropKind::ForallProp { name, body } | PropKind::ExistsProp { name, body } => {
                name.starts_with("__uifv2") || prop_has(body)
            }
            PropKind::Custom { args, .. } | PropKind::Companion { args, .. } => {
                args.iter().any(term_has)
            }
            PropKind::Atom(_) | PropKind::True | PropKind::False => false,
        }
    }
    prop_has(prop)
}

fn exists_result_fact_applicable(fact: &Prop) -> bool {
    let mut binders = 0usize;
    let mut premises = 0usize;
    let mut current = fact;
    loop {
        match &current.kind {
            PropKind::Forall { body, .. } => {
                binders += 1;
                if binders > 8 {
                    return false;
                }
                current = body.as_ref();
            }
            PropKind::Implies(premise, conclusion)
                if matches!(premise.kind, PropKind::TypeOf { .. }) =>
            {
                current = conclusion.as_ref();
            }
            PropKind::Implies(_, conclusion) => {
                premises += 1;
                current = conclusion.as_ref();
            }
            _ => break,
        }
    }
    binders >= 1 && premises >= 1 && matches!(current.kind, PropKind::Exists { .. })
}

/// Short-budget applicator for relation goals: a local induction hypothesis
/// `A(m) → ∀… → v1 = v2` is instantiated at the goal's terms.
pub fn point_rel_prove(types: &TypeTable, facts: &[Prop], goal: &Prop) -> bool {
    let ctx = compat_ctx(Strategy::Auto, Some(types), facts, goal, None, TypeId(0));
    point_rel_prove_ctx(&ctx, types, facts, goal)
}

pub fn point_rel_prove_ctx(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
) -> bool {
    if !matches!(goal.kind, PropKind::Rel { .. }) {
        return false;
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(50);
    let mut counter = 0u32;
    for fact in facts.iter().rev() {
        if std::time::Instant::now() >= deadline || ctx.budget_expired() {
            break;
        }
        if !rel_result_fact_applicable(fact) {
            continue;
        }
        if fact_apply_v2_deadline(ctx, types, facts, fact, goal, &mut counter, deadline) {
            return true;
        }
    }
    false
}

fn rel_result_fact_applicable(fact: &Prop) -> bool {
    let mut binders = 0usize;
    let mut premises = 0usize;
    let mut seen_implies = false;
    let mut tail_forall = false;
    let mut current = fact;
    loop {
        match &current.kind {
            PropKind::Forall { body, .. } => {
                binders += 1;
                if binders > 8 {
                    return false;
                }
                if seen_implies {
                    tail_forall = true;
                }
                current = body.as_ref();
            }
            PropKind::Implies(premise, conclusion)
                if matches!(premise.kind, PropKind::TypeOf { .. }) =>
            {
                current = conclusion.as_ref();
            }
            PropKind::Implies(_, conclusion) => {
                seen_implies = true;
                premises += 1;
                current = conclusion.as_ref();
            }
            _ => break,
        }
    }
    binders >= 1 && premises >= 1 && tail_forall && matches!(current.kind, PropKind::Rel { .. })
}

fn conjunction_of_types(prop: &Prop) -> bool {
    match &prop.kind {
        PropKind::And(left, right) => conjunction_of_types(left) && conjunction_of_types(right),
        PropKind::TypeOf { .. } => true,
        _ => false,
    }
}

/// Like `fact_instance_prove`, but always peeled interleaved. Used only from
/// alias (Custom) introductions, where the goal can be an `∃` and the fact is a
/// multi-parameter theorem.
fn fact_instance_prove_interleaved(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    depth: usize,
) -> bool {
    if !ctx.enter_fact_instance() {
        return false;
    }
    let mut counter = 0u32;
    let result = facts.iter().any(|fact| {
        fact_instance_matches_with(
            ctx,
            types,
            facts,
            fact,
            goal,
            &mut counter,
            depth,
            true,
            true,
        )
    });
    ctx.exit_fact_instance();
    result
}

fn premise_holds_v2(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    premise: &Prop,
    depth: usize,
    deadline: std::time::Instant,
) -> bool {
    if depth > 12 || std::time::Instant::now() >= deadline {
        return false;
    }
    match &premise.kind {
        PropKind::And(left, right) => {
            premise_holds_v2(ctx, types, facts, left, depth + 1, deadline)
                && premise_holds_v2(ctx, types, facts, right, depth + 1, deadline)
        }
        // A `(x : T)` premise is a real obligation: instantiating a `Nat` axiom
        // at an `Int` term must fail. Discharge it only from ground type facts
        // (never from the quantified fact being applied).
        PropKind::TypeOf { term, ty } => {
            ctx.term_has_type_in_with(Some(types), facts, term, *ty, ctx.facts)
        }
        _ => {
            facts.iter().any(|fact| {
                prop_eq_ignore_span(fact, premise)
                    || unify_prop(fact, premise, &mut BTreeMap::new())
            }) || definitional_prove_depth(ctx, Some(types), facts, premise, 0)
                || fact_instance_prove_interleaved(ctx, types, facts, premise, depth + 1)
        }
    }
}

/// True when the historical peeling (one leading `∀` group, then type
/// premises) leaves another `∀` behind — i.e. the fact has more than one
/// parameter group and needs interleaved peeling to be usable.
fn fact_has_unpeeled_binders(fact: &Prop) -> bool {
    let mut current = fact;
    while let PropKind::Forall { body, .. } = &current.kind {
        current = body.as_ref();
    }
    loop {
        match &current.kind {
            PropKind::Implies(premise, conclusion)
                if matches!(premise.kind, PropKind::TypeOf { .. }) =>
            {
                current = conclusion.as_ref();
            }
            _ => break,
        }
    }
    matches!(current.kind, PropKind::Forall { .. })
}

#[allow(clippy::too_many_arguments)]
fn fact_instance_matches_with(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    fact: &Prop,
    goal: &Prop,
    counter: &mut u32,
    _depth: usize,
    interleaved: bool,
    recursive_premises: bool,
) -> bool {
    let mut binders: Vec<String> = Vec::new();
    let mut type_premise_props = Vec::new();
    let mut peeled: Prop = fact.clone();
    if interleaved {
        // The published form interleaves parameters and their `(x : T)`
        // premises: `∀x. (x:T) → ∀y. (y:T) → body`. Peel both in one loop so
        // every parameter becomes a metavariable.
        loop {
            match &peeled.kind {
                PropKind::Forall { name, body, .. } => {
                    binders.push(name.clone());
                    let next = body.as_ref().clone();
                    peeled = next;
                }
                PropKind::Implies(premise, conclusion)
                    if matches!(premise.kind, PropKind::TypeOf { .. }) =>
                {
                    type_premise_props.push(premise.as_ref().clone());
                    let next = conclusion.as_ref().clone();
                    peeled = next;
                }
                _ => break,
            }
        }
    } else {
        while let PropKind::Forall { name, body, .. } = &peeled.kind {
            binders.push(name.clone());
            peeled = body.as_ref().clone();
        }
        loop {
            match &peeled.kind {
                PropKind::Implies(premise, conclusion)
                    if matches!(premise.kind, PropKind::TypeOf { .. }) =>
                {
                    type_premise_props.push(premise.as_ref().clone());
                    let next = conclusion.as_ref().clone();
                    peeled = next;
                }
                _ => break,
            }
        }
    }
    if binders.is_empty() {
        return false;
    }
    // Cheap head filter before any substitution: an equation about `f` cannot
    // match a goal about an unrelated head.
    // The goal usually carries the same `(x : T)` premises as the fact; strip
    // them so an induction step lemma matches `(n : T) → P(n) → P(Succ n)`.
    let goal = strip_type_premises(goal);
    if !shares_head_symbol(&peeled, goal) {
        return false;
    }
    let mut map: BTreeMap<String, Term> = BTreeMap::new();
    for name in &binders {
        let fresh = format!("__uif{}", *counter);
        *counter += 1;
        map.insert(name.clone(), Term::Var(fresh));
    }
    let body = subst_prop_with(&peeled, &map);
    let type_premises: Vec<Prop> = type_premise_props
        .iter()
        .map(|premise| subst_prop_with(premise, &map))
        .collect();
    let mut subst = BTreeMap::new();
    let matched = if unify_prop(&body, goal, &mut subst) {
        true
    } else if let PropKind::Rel {
        op: RelOp::Eq,
        lhs,
        rhs,
    } = &body.kind
    {
        let flipped = Prop {
            kind: PropKind::Rel {
                op: RelOp::Eq,
                lhs: rhs.clone(),
                rhs: lhs.clone(),
            },
            span: body.span,
        };
        let mut swapped = BTreeMap::new();
        if unify_prop(&flipped, goal, &mut swapped) {
            subst = swapped;
            true
        } else {
            false
        }
    } else {
        false
    };
    if !matched {
        if std::env::var_os("SUBL_FI_TRACE").is_some() {
            eprintln!(
                "[fi] no-match body={} goal={} binders={:?}",
                brief_prop(&body),
                brief_prop(goal),
                binders
            );
        }
        // Backward chaining through an implication fact: match a suffix of the
        // fact's implication chain against the goal, then discharge the
        // instantiated antecedents before it. This is how an induction
        // hypothesis `myNatEq(n,b)=True → n=b` proves `n=q`, and how a lemma
        // `precond → (A → B → C)` proves the goal `A → B → C` by first proving
        // `precond`.
        if std::env::var_os("SUBL_NO_CHAIN").is_none() && matches!(body.kind, PropKind::Implies(..))
        {
            let mut premises = Vec::new();
            let mut current = &body;
            while let PropKind::Implies(premise, conclusion) = &current.kind {
                premises.push(premise.as_ref().clone());
                current = conclusion.as_ref();
            }
            if shares_head_symbol(current, goal)
                || premises
                    .iter()
                    .any(|premise| shares_head_symbol(premise, goal))
            {
                let reduced_goal = reduce_rel_terms(ctx, goal);
                for before in 1..=premises.len() {
                    let mut implied = BTreeMap::new();
                    let suffix = rebuild_implications(&premises[before..], current);
                    let unified = unify_prop(&suffix, &reduced_goal, &mut implied)
                        || unify_prop(&suffix, goal, &mut implied);
                    if !unified {
                        continue;
                    }
                    if premises[..before].iter().all(|premise| {
                        let instantiated = subst_prop_with(premise, &implied);
                        // A premise that is itself quantified (e.g. an induction
                        // hypothesis `∀x. ...`) is not handled by
                        // `definitional_prove_depth`, which only accepts `Rel`
                        // goals; accept it when it is already a fact verbatim.
                        let matched = facts.iter().any(|fact| {
                            prop_eq_ignore_span(fact, &instantiated)
                                || unify_prop(fact, &instantiated, &mut BTreeMap::new())
                        }) || (recursive_premises
                            && definitional_prove_depth(ctx, Some(types), facts, &instantiated, 0))
                            // Alias introductions have conjunctive premises
                            // (parameter type facts, helper posts).  Their goal
                            // is a `Custom`, which no earlier proof could reach,
                            // so splitting the conjunction here is safe.
                            || (matches!(goal.kind, PropKind::Custom { .. })
                                && premise_holds_v2(
                                    ctx,
                                    types,
                                    facts,
                                    &instantiated,
                                    0,
                                    std::time::Instant::now()
                                        + std::time::Duration::from_millis(100),
                                ))
                            // Type-premise conjunctions are unconditional; allow
                            // them to be discharged even outside alias goals so
                            // helper lemmas with several typed parameters can be
                            // applied to an `∃` premise.
                            || (conjunction_of_types(&instantiated)
                                && premise_holds_v2(
                                    ctx,
                                    types,
                                    facts,
                                    &instantiated,
                                    0,
                                    std::time::Instant::now()
                                        + std::time::Duration::from_millis(100),
                                ));
                        if !matched
                            && std::env::var_os("SUBL_CHAIN_TRACE").is_some()
                            && matches!(goal.kind, PropKind::Custom { .. })
                        {
                            eprintln!(
                                "[chain] miss before={} goal={} premise={}",
                                before,
                                brief_prop(goal),
                                brief_prop(&instantiated)
                            );
                        }
                        matched
                    }) {
                        return true;
                    }
                }
            }
        }
        return false;
    }
    // The fact's `(x : T)` premises must hold for the terms the goal fixes, or
    // instantiating a `Nat` axiom at an `Int` term would be unsound.
    type_premises.iter().all(|premise| {
        let instantiated = subst_prop_with(premise, &subst);
        type_prove(types, facts, &instantiated)
            || matches!(
                &instantiated.kind,
                PropKind::TypeOf { term, .. } if term_constructor_head(term).is_some()
            )
    })
}

fn term_head_name(term: &Term) -> Option<&str> {
    match term {
        Term::Var(name) => Some(name.as_str()),
        Term::App { func, .. } => match func.as_ref() {
            Term::Var(name) => Some(name.as_str()),
            _ => None,
        },
        _ => None,
    }
}

fn prop_head_symbols(prop: &Prop) -> Vec<&str> {
    match &prop.kind {
        PropKind::Rel { lhs, rhs, .. } => [term_head_name(lhs), term_head_name(rhs)]
            .into_iter()
            .flatten()
            .collect(),
        PropKind::Custom { name, .. } | PropKind::Companion { name, .. } => vec![name.as_str()],
        PropKind::Atom(name) => vec![name.as_str()],
        // Recurse into the logical structure. Treating `Implies`/`Forall` as
        // having no heads made the relevance gate accept every quantified
        // theorem, which is far more expensive in large contexts.
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => {
            let mut heads = prop_head_symbols(left);
            heads.extend(prop_head_symbols(right));
            heads
        }
        PropKind::Not(inner) => prop_head_symbols(inner),
        PropKind::Forall { body, .. }
        | PropKind::Exists { body, .. }
        | PropKind::ForallProp { body, .. }
        | PropKind::ExistsProp { body, .. } => prop_head_symbols(body),
        _ => Vec::new(),
    }
}

/// Rebuild `p1 → p2 → ... → conclusion` from a list of antecedents.
fn rebuild_implications(premises: &[Prop], conclusion: &Prop) -> Prop {
    let mut prop = conclusion.clone();
    for premise in premises.iter().rev() {
        prop = Prop {
            kind: PropKind::Implies(Box::new(premise.clone()), Box::new(prop)),
            span: conclusion.span,
        };
    }
    prop
}

fn shares_head_symbol(left: &Prop, right: &Prop) -> bool {
    fn last(path: &str) -> &str {
        path.rsplit('.').next().unwrap_or(path)
    }
    let left_heads = prop_head_symbols(left);
    let right_heads = prop_head_symbols(right);
    if left_heads.is_empty() || right_heads.is_empty() {
        return true;
    }
    left_heads
        .iter()
        .any(|left| right_heads.iter().any(|right| last(left) == last(right)))
}

/// Explicit fact application for the `#apply` strategy.
///
/// Tries, in order, without invoking the general search prover:
/// 1. an alpha-equal visible fact (modulo spans);
/// 2. modus ponens over visible facts: a (possibly universally quantified)
///    implication whose antecedents are all visible facts and whose
///    conclusion matches the goal;
/// 3. disjunction introduction: the goal is a disjunction and one side is a
///    visible fact.
///
/// Premises of a quantified implication are discharged by alpha-equal
/// visible facts (after binder instantiation), never by search. Facts are
/// compared after angle normalisation, so both spellings match.
pub fn prove_by_explicit_application(facts: &[Prop], goal: &Prop) -> bool {
    if facts
        .iter()
        .any(|fact| prop_eq_ignore_span(fact, goal) || prop_eq_shapes(fact, goal))
    {
        return true;
    }
    let sides: &[&Prop] = match &goal.kind {
        PropKind::Or(left, right) => &[left.as_ref(), right.as_ref()],
        _ => &[],
    };
    if sides
        .iter()
        .any(|side| facts.iter().any(|fact| prop_eq_shapes(fact, side)))
    {
        return true;
    }
    // Equality substitution: rewrite the goal by a visible equality fact
    // (either orientation) and check for an exact visible match.
    for fact in facts {
        let PropKind::Rel {
            op: RelOp::Eq,
            lhs,
            rhs,
        } = &fact.kind
        else {
            continue;
        };
        for (from, to) in [(lhs, rhs), (rhs, lhs)] {
            // Rewrite visible facts by the equality and compare to the goal.
            for visible in facts {
                let rewritten = subst_term_map_prop(visible, from, to);
                if prop_eq_shapes(&rewritten, goal) {
                    return true;
                }
            }
        }
    }
    for fact in facts {
        let mut current = fact;
        let mut binders: Vec<String> = Vec::new();
        while let PropKind::Forall { name, body, .. } = &current.kind {
            binders.push(name.clone());
            current = body;
        }
        let (antecedents, conclusion) = split_implications_owned(current);
        if antecedents.is_empty() {
            continue;
        }
        if !prop_eq_shapes(&conclusion, goal) && !unifiable_shapes(&conclusion, goal) {
            continue;
        }
        let mut subst: BTreeMap<String, Term> = BTreeMap::new();
        for (index, binder) in binders.iter().enumerate() {
            subst.insert(binder.clone(), Term::Var(format!("__apply{index}")));
        }
        let renamed_conclusion = subst_prop_with(&conclusion, &subst);
        let mut match_subst: BTreeMap<String, Term> = BTreeMap::new();
        if !unify_prop_shapes(&renamed_conclusion, goal, &mut match_subst) {
            continue;
        }
        let mut discharged = true;
        for antecedent in &antecedents {
            let renamed = subst_prop_with(antecedent, &subst);
            let instantiated = subst_prop_with(&renamed, &match_subst);
            if !facts
                .iter()
                .any(|visible| prop_eq_shapes(visible, &instantiated))
            {
                discharged = false;
                break;
            }
        }
        if discharged {
            return true;
        }
    }
    false
}

/// Replace every occurrence of `from` by `to` in `prop` (term level).
fn subst_term_map_prop(prop: &Prop, from: &Term, to: &Term) -> Prop {
    fn walk(term: &Term, from: &Term, to: &Term) -> Term {
        if term == from {
            return to.clone();
        }
        match term {
            Term::Add(l, r) => Term::Add(Box::new(walk(l, from, to)), Box::new(walk(r, from, to))),
            Term::Sub(l, r) => Term::Sub(Box::new(walk(l, from, to)), Box::new(walk(r, from, to))),
            Term::Mul(l, r) => Term::Mul(Box::new(walk(l, from, to)), Box::new(walk(r, from, to))),
            Term::Div(l, r) => Term::Div(Box::new(walk(l, from, to)), Box::new(walk(r, from, to))),
            Term::App { func, args } => Term::App {
                func: Box::new(walk(func, from, to)),
                args: args.iter().map(|a| walk(a, from, to)).collect(),
            },
            Term::Field { receiver, name } => Term::Field {
                receiver: Box::new(walk(receiver, from, to)),
                name: name.clone(),
            },
            Term::If {
                cond,
                then_branch,
                else_branch,
            } => Term::If {
                cond: Box::new(walk(cond, from, to)),
                then_branch: Box::new(walk(then_branch, from, to)),
                else_branch: Box::new(walk(else_branch, from, to)),
            },
            Term::Lambda { params, body } => Term::Lambda {
                params: params.clone(),
                body: Box::new(walk(body, from, to)),
            },
            Term::Cmp { op, lhs, rhs } => Term::Cmp {
                op: *op,
                lhs: Box::new(walk(lhs, from, to)),
                rhs: Box::new(walk(rhs, from, to)),
            },
            Term::Match { scrutinee, arms } => Term::Match {
                scrutinee: Box::new(walk(scrutinee, from, to)),
                arms: arms
                    .iter()
                    .map(|arm| subl_ir::MatchArm {
                        pattern: arm.pattern.clone(),
                        guard: arm.guard.as_ref().map(|g| walk(g, from, to)),
                        body: walk(&arm.body, from, to),
                    })
                    .collect(),
            },
            other => other.clone(),
        }
    }
    fn walk_prop(prop: &Prop, from: &Term, to: &Term) -> Prop {
        let kind = match &prop.kind {
            PropKind::Atom(name) => PropKind::Atom(name.clone()),
            PropKind::True => PropKind::True,
            PropKind::False => PropKind::False,
            PropKind::Rel { op, lhs, rhs } => PropKind::Rel {
                op: *op,
                lhs: walk(lhs, from, to),
                rhs: walk(rhs, from, to),
            },
            PropKind::TypeOf { term, ty } => PropKind::TypeOf {
                term: walk(term, from, to),
                ty: *ty,
            },
            PropKind::And(l, r) => PropKind::And(
                Box::new(walk_prop(l, from, to)),
                Box::new(walk_prop(r, from, to)),
            ),
            PropKind::Or(l, r) => PropKind::Or(
                Box::new(walk_prop(l, from, to)),
                Box::new(walk_prop(r, from, to)),
            ),
            PropKind::Implies(l, r) => PropKind::Implies(
                Box::new(walk_prop(l, from, to)),
                Box::new(walk_prop(r, from, to)),
            ),
            PropKind::Iff(l, r) => PropKind::Iff(
                Box::new(walk_prop(l, from, to)),
                Box::new(walk_prop(r, from, to)),
            ),
            PropKind::Not(inner) => PropKind::Not(Box::new(walk_prop(inner, from, to))),
            PropKind::Companion {
                name,
                type_args,
                args,
            } => PropKind::Companion {
                name: name.clone(),
                type_args: type_args.clone(),
                args: args.iter().map(|a| walk(a, from, to)).collect(),
            },
            PropKind::Custom { name, args } => PropKind::Custom {
                name: name.clone(),
                args: args.iter().map(|a| walk(a, from, to)).collect(),
            },
            PropKind::Forall { name, ty, body } => PropKind::Forall {
                name: name.clone(),
                ty: *ty,
                body: Box::new(walk_prop(body, from, to)),
            },
            PropKind::Exists { name, ty, body } => PropKind::Exists {
                name: name.clone(),
                ty: *ty,
                body: Box::new(walk_prop(body, from, to)),
            },
            PropKind::ForallProp { name, body } => PropKind::ForallProp {
                name: name.clone(),
                body: Box::new(walk_prop(body, from, to)),
            },
            PropKind::ExistsProp { name, body } => PropKind::ExistsProp {
                name: name.clone(),
                body: Box::new(walk_prop(body, from, to)),
            },
        };
        Prop {
            kind,
            span: prop.span,
        }
    }
    walk_prop(prop, from, to)
}

/// Shape equality tolerant of the angle (`Custom`) vs explicit
/// (`Rel(Eq, App, True)`) spellings of the same proposition.
fn prop_eq_shapes(left: &Prop, right: &Prop) -> bool {
    if prop_eq_ignore_span(left, right) {
        return true;
    }
    let (left, right) = (angle_normalise(left), angle_normalise(right));
    prop_eq_ignore_span(&left, &right)
}

fn unifiable_shapes(left: &Prop, right: &Prop) -> bool {
    let (left, right) = (angle_normalise(left), angle_normalise(right));
    let mut subst = BTreeMap::new();
    unify_prop(&left, &right, &mut subst)
}

fn unify_prop_shapes(left: &Prop, right: &Prop, subst: &mut BTreeMap<String, Term>) -> bool {
    let (left, right) = (angle_normalise(left), angle_normalise(right));
    unify_prop(&left, &right, subst)
}

/// `p<a, b>` (`Custom`) becomes `p(a, b) = True`; explicit form is unchanged.
/// Companions `f<args>` normalise the same way.
fn angle_normalise(prop: &Prop) -> Prop {
    match &prop.kind {
        PropKind::Custom { name, args } => Prop {
            kind: PropKind::Rel {
                op: RelOp::Eq,
                lhs: Term::App {
                    func: Box::new(Term::Var(name.clone())),
                    args: args.clone(),
                },
                rhs: Term::Bool(true),
            },
            span: prop.span,
        },
        PropKind::Companion { name, args, .. } => Prop {
            kind: PropKind::Rel {
                op: RelOp::Eq,
                lhs: Term::App {
                    func: Box::new(Term::Var(name.clone())),
                    args: args.clone(),
                },
                rhs: Term::Bool(true),
            },
            span: prop.span,
        },
        PropKind::And(left, right) => Prop {
            kind: PropKind::And(
                Box::new(angle_normalise(left)),
                Box::new(angle_normalise(right)),
            ),
            span: prop.span,
        },
        PropKind::Or(left, right) => Prop {
            kind: PropKind::Or(
                Box::new(angle_normalise(left)),
                Box::new(angle_normalise(right)),
            ),
            span: prop.span,
        },
        PropKind::Implies(left, right) => Prop {
            kind: PropKind::Implies(
                Box::new(angle_normalise(left)),
                Box::new(angle_normalise(right)),
            ),
            span: prop.span,
        },
        PropKind::Not(inner) => Prop {
            kind: PropKind::Not(Box::new(angle_normalise(inner))),
            span: prop.span,
        },
        PropKind::Forall { name, ty, body } => Prop {
            kind: PropKind::Forall {
                name: name.clone(),
                ty: *ty,
                body: Box::new(angle_normalise(body)),
            },
            span: prop.span,
        },
        PropKind::Exists { name, ty, body } => Prop {
            kind: PropKind::Exists {
                name: name.clone(),
                ty: *ty,
                body: Box::new(angle_normalise(body)),
            },
            span: prop.span,
        },
        _ => prop.clone(),
    }
}

/// Instantiate a universal fact directly from the premises spelled out in a
/// `∵ F, p1, ..., pk ∴ C` step.
///
/// The prover's general search over the full fact set can miss a simple
/// two-step Horn derivation once hundreds of rewrite facts are present. When
/// the premises already spell out exactly the antecedents of `F`, unification
/// alone is enough: bind the fact's binders by matching its antecedents against
/// the premises, then check the conclusion is the fact's consequent.
pub fn prove_by_universal_instantiation(fact: &Prop, premises: &[Prop], conclusion: &Prop) -> bool {
    let mut current = fact;
    let mut map: BTreeMap<String, Term> = BTreeMap::new();
    let mut counter = 0u32;
    while let PropKind::Forall { name, body, .. } = &current.kind {
        map.insert(name.clone(), Term::Var(format!("__uii{}", counter)));
        counter += 1;
        current = body;
    }
    if map.is_empty() {
        return false;
    }
    let body = subst_prop_with(current, &map);
    let mut antecedents = Vec::new();
    let mut tail = body;
    while let PropKind::Implies(premise, rest) = &tail.kind {
        antecedents.push(premise.as_ref().clone());
        tail = rest.as_ref().clone();
    }
    if antecedents.len() != premises.len() {
        return false;
    }
    let mut subst = BTreeMap::new();
    for (antecedent, premise) in antecedents.iter().zip(premises.iter()) {
        if !unify_prop(antecedent, premise, &mut subst) {
            return false;
        }
    }
    if !unify_prop(&tail, conclusion, &mut subst) {
        return false;
    }
    // Every binder must have been fixed by the premises or the conclusion.
    map.values().all(|value| match value {
        Term::Var(name) => subst.contains_key(name),
        _ => false,
    })
}

fn definitional_prove(
    ctx: &ProofCtx<'_>,
    types: Option<&TypeTable>,
    facts: &[Prop],
    goal: &Prop,
) -> bool {
    definitional_prove_depth(ctx, types, facts, goal, 0)
}

fn definitional_prove_depth(
    ctx: &ProofCtx<'_>,
    types: Option<&TypeTable>,
    facts: &[Prop],
    goal: &Prop,
    depth: usize,
) -> bool {
    if ctx.wall_budget_expired() {
        return false;
    }
    if depth > 8 {
        return false;
    }
    // Guard against fact-set explosion: nested implication peeling and
    // constructor case analysis multiply the fact set (measured growth
    // 320 → 2000 on unprovable membership goals), which starves every
    // later subgoal of wall-clock budget. The stdlib context is ~350 facts,
    // so this bound never binds ordinary obligations.
    if facts.len() > 1200 {
        return false;
    }
    let trace = std::env::var_os("SUBL_DEF_TRACE").is_some();
    let PropKind::Rel { op, .. } = goal.kind else {
        return false;
    };
    // A goal may be a fact verbatim, including a local induction hypothesis
    // that `relevant_facts_for` placed late in a large fact set. The bounded
    // fact scan below only inspects the first few facts, so check equality
    // directly first. Restricted to relations so a bare proposition fact (`p`)
    // does not make `#simp[p]` succeed.
    if facts.iter().any(|fact| prop_eq_ignore_span(fact, goal)) {
        if trace {
            eprintln!("[def] fact-exact");
        }
        return true;
    }
    // A relation over ground constructor terms can be decided outright
    // (`Zero != Succ(q)`, `Succ(Zero) = Succ(Zero)`). This is constructor
    // disjointness/injectivity and does not need a Peano axiom.
    if rel_evaluates_true(goal) {
        if trace {
            eprintln!("[def] constructor-decided");
        }
        if std::env::var_os("SUBL_DEF_GOAL_TRACE").is_some() {
            eprintln!("[def-goal] constructor-decided goal={:?}", goal.kind);
        }
        return true;
    }
    // Constructor injectivity on goals: `Succ(a) = Succ(b)` is proved by
    // proving `a = b`. This is the dual of `constructor_injectivity_facts`.
    if let PropKind::Rel {
        op: RelOp::Eq,
        lhs,
        rhs,
    } = &goal.kind
    {
        if let Some(pairs) = same_constructor_arguments(lhs, rhs) {
            if trace {
                eprintln!("[def] constructor-injective goal pairs={}", pairs.len());
            }
            if pairs.iter().all(|(left, right)| {
                definitional_prove_depth(
                    ctx,
                    types,
                    facts,
                    &Prop {
                        kind: PropKind::Rel {
                            op: RelOp::Eq,
                            lhs: left.clone(),
                            rhs: right.clone(),
                        },
                        span: goal.span,
                    },
                    0,
                )
            }) {
                return true;
            }
        }
    }
    if trace {
        eprintln!("[def] enter depth={depth} kind={}", theory_tag(goal));
    }
    if types.is_some()
        && !ctx.budget_expired()
        && fact_instance_prove(ctx, types, facts, goal, depth)
    {
        if trace {
            eprintln!("[def] fact-instance");
        }
        return true;
    }
    let non_eq = !matches!(op, RelOp::Eq);
    let inequality_instances = instantiate_inequality_facts(ctx, facts, goal);
    if non_eq && inequality_instances.is_empty() {
        // Without a quantified hypothesis, allow only a tightly bounded
        // unfolding pass. This proves ground base cases while preventing
        // divergence on recursive predicates such as `tri`. Fall through when
        // it fails: the unfolded goal may be a conditional whose branches are
        // separately provable (`listTake` dispatching on `count == 0`).
        if prove_inequality_without_hypothesis(ctx, facts, goal) {
            return true;
        }
    }
    let augmented: Vec<Prop> = facts
        .iter()
        .cloned()
        .chain(inequality_instances.iter().cloned())
        .collect();
    // Applications of `Nat`-returning functions are non-negative
    // (`0 <= listLength(t)`). Collect them from the goal and the instantiated
    // hypotheses — the induction hypothesis carries the `len(t)` atom the
    // arithmetic backend needs, and these facts feed arithmetic only, never
    // the rewriter (a protected term that unifies with the goal would block
    // the unfolding the guard split depends on).
    let arith_facts: Vec<Prop> = augmented
        .iter()
        .cloned()
        .chain(nat_app_nonneg_facts(
            ctx,
            &[goal.clone()]
                .into_iter()
                .chain(inequality_instances.iter().cloned())
                .collect::<Vec<_>>(),
        ))
        .collect();
    let arith_facts = arith_facts.as_slice();
    // A goal may already be an arithmetic consequence of an instantiated
    // quantified hypothesis — e.g. an induction hypothesis used at a
    // decremented argument, `1 + len(listTake(t, count - 1)) <= count` from
    // `∀n. len(listTake(t, n)) <= n`. The rewrite below unfolds the recursive
    // call one more level and hides the matching atom, so decide the goal
    // before rewriting it away.
    if non_eq && arithmetic_prove(arith_facts, goal, None) {
        if trace {
            eprintln!("[def] arithmetic pre-rewrite");
        }
        return true;
    }
    let rule_facts: &[Prop] = if non_eq { &augmented } else { facts };
    let rules = collect_definitional_rules(ctx, rule_facts, goal);
    let generic_rules: Vec<EqRule> = rules
        .iter()
        .filter(|rule| rule_is_generic(rule))
        .cloned()
        .collect();
    if trace {
        eprintln!("[def] rules={} facts={}", rules.len(), augmented.len());
    }
    if rules.is_empty() {
        return false;
    }
    let protected = if non_eq {
        let mut terms = Vec::new();
        let mut fresh = 0u32;
        for fact in facts {
            collect_protected_terms(fact, &mut terms, &mut fresh);
        }
        terms
    } else {
        Vec::new()
    };
    let rewritten = ctx.with_protected_terms(&protected, || {
        let rewritten = rewrite_rel_terms(ctx, goal, &rules);
        reduce_rel_terms(ctx, &rewritten)
    });
    if trace {
        eprintln!("[def] rewritten kind={}", theory_tag(&rewritten));
        if std::env::var_os("SUBL_DEF_TERM_TRACE").is_some() {
            eprintln!("[def] rewritten term={rewritten:?}");
        }
    }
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
        if let Some(pairs) = same_constructor_arguments(lhs, rhs) {
            if trace {
                eprintln!(
                    "[def] rewritten constructor-injective pairs={}",
                    pairs.len()
                );
            }
            if pairs.iter().all(|(left, right)| {
                definitional_prove_depth(
                    ctx,
                    types,
                    facts,
                    &Prop {
                        kind: PropKind::Rel {
                            op: RelOp::Eq,
                            lhs: left.clone(),
                            rhs: right.clone(),
                        },
                        span: goal.span,
                    },
                    0,
                )
            }) {
                return true;
            }
        }
        if fact_instance_prove(ctx, types, &augmented, &rewritten, depth)
            || fact_instance_prove(ctx, types, &augmented, goal, depth)
        {
            if trace {
                eprintln!("[def] fact-instance (rewritten)");
            }
            return true;
        }
        if congruent_terms(ctx, types, facts, &augmented, lhs, rhs, depth, goal.span) {
            return true;
        }
    }
    // The goal may have been unfolded into a form that is definitionally equal
    // to a fact, even when the fact's source syntax used different wrapper
    // names. Normalize the few facts whose heads overlap and compare.
    {
        let mut goal_heads = BTreeSet::new();
        collect_prop_heads(ctx, goal, &mut goal_heads);
        // A fact such as `myNatLe(x, y) = True` is relevant to a goal about
        // `myNatEq(...)` because `myNatLe` is defined by `myNatEq(...)`.
        // Expand the *goal* heads once (reverse one definitional step) instead
        // of expanding every fact's heads, which made the scan far more
        // expensive in large contexts.
        if !goal_heads.is_empty() {
            for _ in 0..2 {
                let mut added = BTreeSet::new();
                for rule in &rules {
                    let mut rhs_heads = BTreeSet::new();
                    collect_term_heads(ctx, &rule.rhs, &mut rhs_heads);
                    if !goal_heads.is_disjoint(&rhs_heads) {
                        if let Some(head) = rule_head(rule) {
                            if !goal_heads.contains(&head) {
                                added.insert(head);
                            }
                        }
                    }
                }
                if added.is_empty() {
                    break;
                }
                goal_heads.extend(added);
            }
        }
        if trace {
            eprintln!("[def] fact-scan start facts={}", augmented.len());
        }
        let mut scanned = 0usize;
        // A goal such as `a = b` has only variable heads; scan every fact then
        // so lemmas like `add(a, Zero) = a` can still rewrite it.
        let scan_all = goal_heads.is_empty();
        if scan_all || !goal_heads.is_empty() {
            // Scan newest facts first: the implication premise just assumed by
            // `structural_prove` is appended last, and is often the fact that
            // closes the goal (e.g. `add(a,0)=add(b,0)` rewriting to `a=b`).
            for fact in augmented.iter().rev() {
                if scanned >= 24 || ctx.budget_expired() {
                    break;
                }
                if !scan_all {
                    let mut fact_heads = BTreeSet::new();
                    collect_prop_heads(ctx, fact, &mut fact_heads);
                    if goal_heads.is_disjoint(&fact_heads) {
                        continue;
                    }
                }
                scanned += 1;
                if trace {
                    eprintln!("[def] fact-scan {scanned}");
                }
                let rewritten_fact = ctx.with_rewrite_limits(32, 256, || {
                    reduce_rel_terms(ctx, &rewrite_rel_terms(ctx, fact, &rules))
                });
                if is_false_equation(&rewritten_fact)
                    || prop_eq_ignore_span(&rewritten_fact, &rewritten)
                    // A fact pushed in already-unfolded form (e.g. a premise's
                    // if-split branch) may equal the goal's rewrite without
                    // further rewriting; rewriting it again unfolds inner
                    // calls the goal's rewrite left alone.
                    || prop_eq_ignore_span(fact, &rewritten)
                {
                    return true;
                }
                // Unfold the fact with only generic (definition) rules. A fact's
                // own specific rule would otherwise rewrite its head to `True`
                // and hide the reduced form (e.g. `myNatEq(Succ n, Succ q) =
                // True` should become `myNatEq(n, q) = True`).
                let generic_fact = ctx.with_rewrite_limits(32, 256, || {
                    reduce_rel_terms(ctx, &rewrite_rel_terms(ctx, fact, &generic_rules))
                });
                if is_false_equation(&generic_fact)
                    || prop_eq_ignore_span(&generic_fact, &rewritten)
                {
                    return true;
                }
            }
        }
        if trace {
            eprintln!("[def] fact-scan done scanned={scanned}");
        }
    }
    let checked = arithmetic_prove(arith_facts, &rewritten, None)
        || ring_prove(&rewritten)
        || simp_prove(&rewritten)
        || farkas_certificates(arith_facts, &rewritten, None).is_some();
    if checked {
        return true;
    }
    if let Some((cond, then_goal, else_goal)) = split_first_if_prop_cond(&rewritten) {
        // Assume the guard for the then branch and its negation for the else
        // branch: `if (e == h) True else mem(e, t) = True` holds when each
        // branch holds under its condition.
        let cond_prop = term_as_assertion(&cond, goal.span);
        let neg_cond = negate_assertion(&cond_prop);
        let mut then_facts = facts.to_vec();
        then_facts.push(cond_prop);
        let mut else_facts = facts.to_vec();
        else_facts.push(neg_cond);
        return definitional_prove_depth(ctx, types, &then_facts, &then_goal, depth + 1)
            && definitional_prove_depth(ctx, types, &else_facts, &else_goal, depth + 1);
    }
    false
}

/// Component equalities implied by an equality of constructor applications:
/// `Succ(n) = Succ(m)` yields `n = m`. Sound for algebraic datatypes.
fn constructor_injectivity_facts(facts: &[Prop]) -> Vec<Prop> {
    let mut out = Vec::new();
    for fact in facts {
        let PropKind::Rel {
            op: RelOp::Eq,
            lhs,
            rhs,
        } = &fact.kind
        else {
            continue;
        };
        let (
            Term::App {
                func: left_func,
                args: left_args,
            },
            Term::App {
                func: right_func,
                args: right_args,
            },
        ) = (lhs, rhs)
        else {
            continue;
        };
        let (Term::Var(left_name), Term::Var(right_name)) =
            (left_func.as_ref(), right_func.as_ref())
        else {
            continue;
        };
        if !is_constructor_name(left_name)
            || left_name.rsplit('.').next() != right_name.rsplit('.').next()
            || left_args.len() != right_args.len()
            || left_args.is_empty()
        {
            continue;
        }
        for (left, right) in left_args.iter().zip(right_args.iter()) {
            out.push(Prop {
                kind: PropKind::Rel {
                    op: RelOp::Eq,
                    lhs: left.clone(),
                    rhs: right.clone(),
                },
                span: fact.span,
            });
        }
    }
    out
}

fn is_false_equation(prop: &Prop) -> bool {
    match &prop.kind {
        PropKind::False => true,
        PropKind::Not(inner) => matches!(inner.kind, PropKind::True),
        PropKind::Rel {
            op: RelOp::Eq,
            lhs,
            rhs,
        } => {
            matches!((lhs, rhs), (Term::Bool(left), Term::Bool(right)) if left != right)
                || distinct_constructor_terms(lhs, rhs)
        }
        PropKind::Rel {
            op: RelOp::Ne,
            lhs,
            rhs,
        } => lhs == rhs || distinct_constructor_terms(lhs, rhs),
        _ => false,
    }
}

/// Head constructor name of a term, if it is headed by a constructor.
fn term_constructor_head(term: &Term) -> Option<&str> {
    match term {
        Term::Var(name) if is_constructor_name(name) => Some(name),
        Term::App { func, .. } => match func.as_ref() {
            Term::Var(name) if is_constructor_name(name) => Some(name),
            _ => None,
        },
        _ => None,
    }
}

/// True when both terms are constructor-headed and the heads are different
/// constructors. This is the ADT disjointness fact (`Zero` vs `Succ`), which
/// makes `Zero = Succ(n)` false without a Peano axiom.
fn distinct_constructor_terms(lhs: &Term, rhs: &Term) -> bool {
    match (term_constructor_head(lhs), term_constructor_head(rhs)) {
        (Some(left), Some(right)) => {
            left.rsplit('.').next().unwrap_or(left) != right.rsplit('.').next().unwrap_or(right)
        }
        _ => false,
    }
}

/// Structural comparison of two constructor-headed terms.
///
/// `Some(false)` means the constructors are provably different (different
/// heads, or a recursively different argument). `Some(true)` means both terms
/// are the same constructor applied to structurally identical arguments.
/// `None` means the terms may or may not be equal.
fn constructor_terms_equal(lhs: &Term, rhs: &Term) -> Option<bool> {
    let left = term_constructor_head(lhs)?;
    let right = term_constructor_head(rhs)?;
    if left.rsplit('.').next().unwrap_or(left) != right.rsplit('.').next().unwrap_or(right) {
        return Some(false);
    }
    match (lhs, rhs) {
        (Term::App { args: left, .. }, Term::App { args: right, .. })
            if left.len() == right.len() =>
        {
            let mut all_equal = true;
            for (left, right) in left.iter().zip(right.iter()) {
                match constructor_terms_equal(left, right) {
                    Some(false) => return Some(false),
                    Some(true) => {}
                    None => all_equal = false,
                }
            }
            all_equal.then_some(true)
        }
        (Term::Var(_), Term::Var(_)) => Some(true),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn congruent_terms(
    ctx: &ProofCtx<'_>,
    types: Option<&TypeTable>,
    base_facts: &[Prop],
    arithmetic_facts: &[Prop],
    lhs: &Term,
    rhs: &Term,
    depth: usize,
    span: Span,
) -> bool {
    let pairs: Vec<(Term, Term)> = match (lhs, rhs) {
        (
            Term::App {
                func: left_func,
                args: left_args,
            },
            Term::App {
                func: right_func,
                args: right_args,
            },
        ) if left_func == right_func
            && left_args.len() == right_args.len()
            && !left_args.is_empty() =>
        {
            left_args
                .iter()
                .cloned()
                .zip(right_args.iter().cloned())
                .collect()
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
        ) if left_name == right_name => vec![(
            left_receiver.as_ref().clone(),
            right_receiver.as_ref().clone(),
        )],
        _ => return false,
    };
    pairs.into_iter().all(|(left, right)| {
        if left == right {
            return true;
        }
        let sub = Prop {
            kind: PropKind::Rel {
                op: RelOp::Eq,
                lhs: left,
                rhs: right,
            },
            span,
        };
        base_facts
            .iter()
            .chain(arithmetic_facts.iter())
            .any(|fact| prop_eq_ignore_span(strip_type_premises(fact), &sub))
            || definitional_prove_depth(ctx, types, base_facts, &sub, depth + 1)
    })
}

fn congruence_prove(
    ctx: &ProofCtx<'_>,
    types: Option<&TypeTable>,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    depth: usize,
) -> bool {
    let PropKind::Rel {
        op: RelOp::Eq,
        lhs,
        rhs,
    } = &goal.kind
    else {
        return false;
    };
    let sub_goals: Vec<(Term, Term)> = match (lhs, rhs) {
        (
            Term::App {
                func: left_func,
                args: left_args,
            },
            Term::App {
                func: right_func,
                args: right_args,
            },
        ) if left_func == right_func
            && left_args.len() == right_args.len()
            && !left_args.is_empty() =>
        {
            left_args
                .iter()
                .cloned()
                .zip(right_args.iter().cloned())
                .collect()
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
        ) if left_name == right_name => vec![(
            left_receiver.as_ref().clone(),
            right_receiver.as_ref().clone(),
        )],
        _ => return false,
    };
    sub_goals.into_iter().all(|(left, right)| {
        if left == right {
            return true;
        }
        let sub = Prop {
            kind: PropKind::Rel {
                op: RelOp::Eq,
                lhs: left,
                rhs: right,
            },
            span: goal.span,
        };
        prove_resolution_depth(ctx, types, facts, &sub, self_term, nat_ty, depth + 1)
    })
}

/// `#simp` with the current facts: ground evaluation plus definitional
/// unfolding of user functions. Kept conservative: it never runs the general
/// resolution search, so a failing `#simp` is still a useful signal.
pub fn simp_prove_with_facts(facts: &[Prop], goal: &Prop) -> bool {
    let ctx = compat_ctx(Strategy::Auto, None, facts, goal, None, TypeId(0));
    simp_prove_with_facts_ctx(&ctx, facts, goal)
}

pub fn simp_prove_with_facts_ctx(ctx: &ProofCtx<'_>, facts: &[Prop], goal: &Prop) -> bool {
    simp_prove(goal) || definitional_prove(ctx, None, facts, goal)
}

/// Unfold one definitional `↔` fact at the goal: a fact of the shape
/// `∀ binders. (type premises) → (left ↔ right)` whose `left` unifies with
/// the goal is applied backwards, returning `right` with the binders
/// instantiated and the goal's metavariables substituted.
///
/// This is the missing direction for `defset` membership facts in the kernel
/// profile: `instantiate_prove` can only match equations, so a goal
/// `myMem(x, F(a)) = True` never reaches the fact's right-hand side.
/// Rename every term binder in `prop` to a fresh `__uifb*` name, preserving
/// references through a substitution map. Used before applying a definitional
/// `↔` fact backwards so predicate binders cannot shadow goal variables.
fn freshen_prop_binders(prop: &Prop, counter: &mut u32) -> Prop {
    match &prop.kind {
        PropKind::Forall { name, ty, body } => {
            let fresh = format!("__uifb{}", *counter);
            *counter += 1;
            let mut map = BTreeMap::new();
            map.insert(name.clone(), Term::Var(fresh.clone()));
            let body = subst_prop_with(body, &map);
            Prop {
                kind: PropKind::Forall {
                    name: fresh,
                    ty: *ty,
                    body: Box::new(freshen_prop_binders(&body, counter)),
                },
                span: prop.span,
            }
        }
        PropKind::Exists { name, ty, body } => {
            let fresh = format!("__uifb{}", *counter);
            *counter += 1;
            let mut map = BTreeMap::new();
            map.insert(name.clone(), Term::Var(fresh.clone()));
            let body = subst_prop_with(body, &map);
            Prop {
                kind: PropKind::Exists {
                    name: fresh,
                    ty: *ty,
                    body: Box::new(freshen_prop_binders(&body, counter)),
                },
                span: prop.span,
            }
        }
        PropKind::And(left, right) => Prop {
            kind: PropKind::And(
                Box::new(freshen_prop_binders(left, counter)),
                Box::new(freshen_prop_binders(right, counter)),
            ),
            span: prop.span,
        },
        PropKind::Or(left, right) => Prop {
            kind: PropKind::Or(
                Box::new(freshen_prop_binders(left, counter)),
                Box::new(freshen_prop_binders(right, counter)),
            ),
            span: prop.span,
        },
        PropKind::Implies(left, right) => Prop {
            kind: PropKind::Implies(
                Box::new(freshen_prop_binders(left, counter)),
                Box::new(freshen_prop_binders(right, counter)),
            ),
            span: prop.span,
        },
        PropKind::Iff(left, right) => Prop {
            kind: PropKind::Iff(
                Box::new(freshen_prop_binders(left, counter)),
                Box::new(freshen_prop_binders(right, counter)),
            ),
            span: prop.span,
        },
        PropKind::Not(inner) => Prop {
            kind: PropKind::Not(Box::new(freshen_prop_binders(inner, counter))),
            span: prop.span,
        },
        _ => prop.clone(),
    }
}

fn unfold_iff_goal(facts: &[Prop], goal: &Prop) -> Option<Prop> {
    for (left, right) in iff_instances(facts) {
        let mut subst = BTreeMap::new();
        let unified = unify_prop(&left, goal, &mut subst);
        if std::env::var_os("SUBL_DS_TRACE").is_some() {
            eprintln!(
                "[ds-unfold] left={:?} goal={:?} unified={unified}",
                left.kind, goal.kind
            );
        }
        if unified {
            let unfolded = subst_prop_with(&right, &subst);
            if !has_unbound_meta(&unfolded) && !prop_eq_ignore_span(&unfolded, goal) {
                return Some(unfolded);
            }
        }
    }
    None
}

/// Instantiate every definitional `↔` fact at fresh metavariables, returning
/// `(left, right)` pairs with the fact's own binders alpha-renamed.
fn iff_instances(facts: &[Prop]) -> Vec<(Prop, Prop)> {
    let mut counter = 0u32;
    let mut out = Vec::new();
    // Newest facts first: more specific rules (e.g. the pair-specialized
    // membership fact emitted right after a `defset`'s general fact) win over
    // broader ones.
    for fact in facts.iter().rev() {
        let mut binders: Vec<String> = Vec::new();
        let mut peeled = fact.clone();
        loop {
            match &peeled.kind {
                PropKind::Forall { name, body, .. } => {
                    binders.push(name.clone());
                    let next = body.as_ref().clone();
                    peeled = next;
                }
                PropKind::Implies(premise, conclusion)
                    if matches!(premise.kind, PropKind::TypeOf { .. }) =>
                {
                    let next = conclusion.as_ref().clone();
                    peeled = next;
                }
                _ => break,
            }
        }
        let PropKind::Iff(left, right) = &peeled.kind else {
            continue;
        };
        let mut map: BTreeMap<String, Term> = BTreeMap::new();
        for name in &binders {
            let fresh = format!("__uifds{}", counter);
            counter += 1;
            map.insert(name.clone(), Term::Var(fresh));
        }
        let left = subst_prop_with(left, &map);
        let right = subst_prop_with(right, &map);
        let right = freshen_prop_binders(&right, &mut counter);
        out.push((left, right));
    }
    out
}

fn has_unbound_meta(prop: &Prop) -> bool {
    fn term_has(term: &Term) -> bool {
        match term {
            Term::Var(name) => name.starts_with("__uif"),
            Term::App { func, args } => term_has(func) || args.iter().any(term_has),
            Term::Field { receiver, .. } => term_has(receiver),
            Term::Add(a, b) | Term::Sub(a, b) | Term::Mul(a, b) | Term::Div(a, b) => {
                term_has(a) || term_has(b)
            }
            Term::Cmp { lhs, rhs, .. } => term_has(lhs) || term_has(rhs),
            _ => false,
        }
    }
    fn prop_has(prop: &Prop) -> bool {
        match &prop.kind {
            PropKind::Rel { lhs, rhs, .. } => term_has(lhs) || term_has(rhs),
            PropKind::TypeOf { term, .. } => term_has(term),
            PropKind::Companion { args, .. } | PropKind::Custom { args, .. } => {
                args.iter().any(term_has)
            }
            PropKind::And(a, b)
            | PropKind::Or(a, b)
            | PropKind::Implies(a, b)
            | PropKind::Iff(a, b) => prop_has(a) || prop_has(b),
            PropKind::Not(inner)
            | PropKind::Forall { body: inner, .. }
            | PropKind::Exists { body: inner, .. }
            | PropKind::ForallProp { body: inner, .. }
            | PropKind::ExistsProp { body: inner, .. } => prop_has(inner),
            _ => false,
        }
    }
    prop_has(prop)
}

/// Forward direction of the definitional `↔` facts: instantiate the right-hand
/// side of any fact whose left-hand side matches an existing hypothesis.
/// Conjunctive expansions are pushed as separate facts so downstream engines
/// can use each component directly (with rewrites applied to hypotheses).
fn expand_iff_hypotheses(facts: &[Prop]) -> Vec<Prop> {
    fn flatten(prop: &Prop, out: &mut Vec<Prop>) {
        if let PropKind::And(left, right) = &prop.kind {
            flatten(left, out);
            flatten(right, out);
        } else {
            out.push(prop.clone());
        }
    }
    let mut out = Vec::new();
    for (left, right) in iff_instances(facts) {
        for hyp in facts {
            if !matches!(hyp.kind, PropKind::Rel { .. } | PropKind::TypeOf { .. }) {
                continue;
            }
            let mut subst = BTreeMap::new();
            if unify_prop(&left, hyp, &mut subst) {
                let expanded = subst_prop_with(&right, &subst);
                if has_unbound_meta(&expanded) {
                    continue;
                }
                let mut parts = Vec::new();
                flatten(&expanded, &mut parts);
                if std::env::var_os("SUBL_DS_TRACE").is_some() {
                    eprintln!("[ds-expand] parts={:?}", parts.len());
                    for part in &parts {
                        eprintln!("[ds-expand] part={:?}", part.kind);
                    }
                }
                for part in parts {
                    if !facts.iter().any(|f| prop_eq_ignore_span(f, &part))
                        && !out.iter().any(|f: &Prop| prop_eq_ignore_span(f, &part))
                    {
                        out.push(part);
                    }
                }
            }
        }
    }
    out
}

/// Kernel-safe `#decide` extension: after the usual engines fail, unfold
/// definitional `↔` facts (e.g. `defset` membership characterizations) and
/// keep deciding the resulting goal. Only simp / point / bounded instantiation
/// are used, so this stays inside the kernel profile's engine isolation.
pub fn decide_with_definitions(
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    nat_ty: TypeId,
) -> bool {
    let ctx = compat_ctx(Strategy::Auto, Some(types), facts, goal, None, nat_ty);
    ctx.reset_budget();
    decide_with_definitions_ctx(&ctx, types, facts, goal, nat_ty)
}

pub fn decide_with_definitions_ctx(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    nat_ty: TypeId,
) -> bool {
    fn go(
        ctx: &ProofCtx<'_>,
        types: &TypeTable,
        facts: &[Prop],
        goal: &Prop,
        nat_ty: TypeId,
        depth: usize,
    ) -> bool {
        if std::env::var_os("SUBL_DS_TRACE").is_some() {
            eprintln!("[ds] depth={depth} goal={:?}", goal.kind);
        }
        if depth > 3 {
            return false;
        }
        ctx.refill_budget();
        if ctx.budget_expired() {
            return false;
        }
        if let PropKind::And(left, right) = &goal.kind {
            let split = |part: &Prop| go(ctx, types, facts, part, nat_ty, depth);
            if split(left) && split(right) {
                return true;
            }
        }
        if simp_prove_with_facts_ctx(ctx, facts, goal) {
            return true;
        }
        if point_exists_prove(types, facts, goal)
            || point_rel_prove(types, facts, goal)
            || instantiate_prove_budgeted_ctx(ctx, types, facts, goal, nat_ty, 128)
        {
            return true;
        }
        let expanded = expand_iff_hypotheses(facts);
        if !expanded.is_empty() {
            let mut more: Vec<Prop> = facts.to_vec();
            more.extend(expanded);
            ctx.refill_budget();
            if go(ctx, types, &more, goal, nat_ty, depth + 1) {
                return true;
            }
        }
        ctx.refill_budget();
        if let Some(next) = unfold_iff_goal(facts, goal) {
            if go(ctx, types, facts, &next, nat_ty, depth + 1) {
                return true;
            }
        }
        false
    }
    go(ctx, types, facts, goal, nat_ty, 0)
}

/// Case analysis for a quantified goal over an algebraic datatype or struct.
///
/// `#cases[∀ a. (a : MyInt) → P(a)]` enumerates every constructor of `MyInt`,
/// splits `Bool` fields into `True` / `False`, and adds projection facts such
/// as `MyInt(s, m).sign = s`. Structs do not have structural induction, but
/// this is enough to evaluate definitions that pattern-match on fields.
pub fn cases_prove(types: &TypeTable, facts: &[Prop], goal: &Prop, nat_ty: TypeId) -> bool {
    let ctx = compat_ctx(Strategy::Auto, Some(types), facts, goal, None, nat_ty);
    cases_prove_ctx(&ctx, types, facts, goal, nat_ty)
}

pub fn cases_prove_ctx(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    nat_ty: TypeId,
) -> bool {
    let PropKind::Forall { name, ty, body } = &goal.kind else {
        return false;
    };
    let (domain, inner) = quantified_domain(body, name).unwrap_or((*ty, body.as_ref()));
    let mut seen = vec![domain];
    let Some(cases) = case_values(ctx, types, domain, &mut seen, goal.span) else {
        return false;
    };
    if cases.is_empty() {
        return false;
    }
    for (value, extra) in cases {
        ctx.refill_budget();
        let mut map = BTreeMap::new();
        map.insert(name.clone(), value);
        let instance = subst_prop_with(inner, &map);
        let mut local = extra;
        local.extend(relevant_facts_for_ctx(ctx, facts, &instance));
        let proved = if matches!(instance.kind, PropKind::Forall { .. }) {
            cases_prove(types, &local, &instance, nat_ty)
        } else {
            prove_with_types(types, &local, &instance, None, nat_ty)
                || cases_prove_free_variable(ctx, types, &local, &instance, nat_ty)
        };
        if std::env::var_os("SUBL_CASES_TRACE").is_some() {
            eprintln!("[cases] value={map:?} proved={proved} goal={instance:?}");
        }
        if !proved {
            return false;
        }
    }
    true
}

fn cases_prove_free_variable(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    nat_ty: TypeId,
) -> bool {
    let Some(bool_ty) = types.prim_id(Prim::Bool) else {
        return false;
    };
    let mut bound = BTreeSet::new();
    collect_quantifier_binders(goal, &mut bound);
    let mut terms = Vec::new();
    collect_prop_terms(goal, &mut terms);
    let mut vars = BTreeSet::new();
    for term in &terms {
        if let Term::Var(name) = term {
            vars.insert(name.clone());
        }
    }
    if std::env::var_os("SUBL_CASES_TRACE").is_some() {
        let bool_typed: Vec<&String> = vars
            .iter()
            .filter(|name| {
                facts.iter().any(|fact| {
                    matches!(
                        &fact.kind,
                        PropKind::TypeOf { term: Term::Var(variable), ty }
                            if variable == *name && *ty == bool_ty
                    )
                })
            })
            .collect();
        eprintln!(
            "[cases] free-candidates vars={vars:?} bound={bound:?} bool_typed={bool_typed:?}"
        );
    }
    for name in vars {
        if bound.contains(&name) {
            continue;
        }
        let typed_bool = facts.iter().any(|fact| {
            matches!(
                &fact.kind,
                PropKind::TypeOf { term: Term::Var(variable), ty }
                    if variable == &name && *ty == bool_ty
            )
        });
        if !typed_bool {
            continue;
        }
        let mut all = true;
        for value in [Term::Bool(true), Term::Bool(false)] {
            ctx.refill_budget();
            let mut map = BTreeMap::new();
            map.insert(name.clone(), value);
            let instance = subst_prop_with(goal, &map);
            let proved = prove_with_types(types, facts, &instance, None, nat_ty)
                || cases_prove_free_variable(ctx, types, facts, &instance, nat_ty);
            if std::env::var_os("SUBL_CASES_TRACE").is_some() {
                eprintln!("[cases] free {name}=true/false proved={proved}");
            }
            if !proved {
                all = false;
                break;
            }
        }
        if all {
            return true;
        }
    }
    false
}

#[allow(dead_code)]
pub(crate) fn relevant_facts_for(facts: &[Prop], goal: &Prop) -> Vec<Prop> {
    let ctx = compat_ctx(Strategy::Auto, None, facts, goal, None, TypeId(0));
    relevant_facts_for_ctx(&ctx, facts, goal)
}

pub(crate) fn relevant_facts_for_ctx(ctx: &ProofCtx<'_>, facts: &[Prop], goal: &Prop) -> Vec<Prop> {
    if std::env::var_os("SUBL_NO_RELEVANCE").is_some() {
        return facts.to_vec();
    }
    // Alias (Custom) goals need the component facts of their definition, whose
    // heads (membership, order, ...) do not share a symbol with the alias name.
    if matches!(goal.kind, PropKind::Custom { .. }) {
        return facts.to_vec();
    }
    let mut heads = BTreeSet::new();
    collect_prop_heads(ctx, goal, &mut heads);
    facts
        .iter()
        .filter(|fact| {
            if matches!(fact.kind, PropKind::TypeOf { .. }) {
                return true;
            }
            // Function definitions must survive pruning: they are how a term
            // like `myNatEq(Succ n, Zero)` unfolds to `False` while checking a
            // vacuous implication.
            let mut rules = Vec::new();
            let mut fresh = 0u32;
            collect_eq_rules(ctx, fact, &mut rules, &mut fresh);
            if rules.iter().any(rule_is_generic) {
                return true;
            }
            let mut fact_heads = BTreeSet::new();
            collect_prop_heads(ctx, fact, &mut fact_heads);
            !heads.is_disjoint(&fact_heads)
        })
        .cloned()
        .collect()
}

/// Apply a user-declared induction principle of the shape
/// `∀@P. base → step → ∀ n. P(n)`.
///
/// The schema is a normal axiom fact. We instantiate `P` with the goal's
/// predicate body (`P(t)` becomes `body[t/n]`), prove every premise, and then
/// accept the conclusion because it is the instantiated schema's conclusion.
fn induct_collect_prop_vars(prop: &Prop, out: &mut BTreeSet<String>) {
    match &prop.kind {
        PropKind::Rel { lhs, rhs, .. } => {
            induct_collect_term_vars(lhs, out);
            induct_collect_term_vars(rhs, out);
        }
        PropKind::TypeOf { term, .. } => induct_collect_term_vars(term, out),
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => {
            induct_collect_prop_vars(left, out);
            induct_collect_prop_vars(right, out);
        }
        PropKind::Not(inner) => induct_collect_prop_vars(inner, out),
        PropKind::Forall { name, body, .. } | PropKind::Exists { name, body, .. } => {
            out.insert(name.clone());
            induct_collect_prop_vars(body, out);
        }
        PropKind::ForallProp { name, body } | PropKind::ExistsProp { name, body } => {
            out.insert(name.clone());
            induct_collect_prop_vars(body, out);
        }
        PropKind::Custom { args, .. } | PropKind::Companion { args, .. } => {
            for arg in args {
                induct_collect_term_vars(arg, out);
            }
        }
        PropKind::Atom(_) | PropKind::True | PropKind::False => {}
    }
}

fn induct_collect_term_vars(term: &Term, out: &mut BTreeSet<String>) {
    match term {
        Term::Var(name) => {
            out.insert(name.clone());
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
            induct_collect_term_vars(left, out);
            induct_collect_term_vars(right, out);
        }
        Term::App { func, args } => {
            induct_collect_term_vars(func, out);
            for arg in args {
                induct_collect_term_vars(arg, out);
            }
        }
        Term::Field { receiver, .. } => induct_collect_term_vars(receiver, out),
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            induct_collect_term_vars(cond, out);
            induct_collect_term_vars(then_branch, out);
            induct_collect_term_vars(else_branch, out);
        }
        Term::Lambda { params, body } => {
            for param in params {
                out.insert(param.clone());
            }
            induct_collect_term_vars(body, out);
        }
        Term::Match { scrutinee, arms } => {
            induct_collect_term_vars(scrutinee, out);
            for arm in arms {
                match &arm.pattern {
                    subl_ir::TermPattern::Bind(name) => {
                        out.insert(name.clone());
                    }
                    subl_ir::TermPattern::Ctor { bindings, .. } => {
                        for binding in bindings {
                            out.insert(binding.clone());
                        }
                    }
                    _ => {}
                }
                if let Some(guard) = &arm.guard {
                    induct_collect_term_vars(guard, out);
                }
                induct_collect_term_vars(&arm.body, out);
            }
        }
        _ => {}
    }
}

fn fresh_schema_name(name: &str, avoid: &BTreeSet<String>) -> String {
    let mut index = 0u32;
    loop {
        let candidate = format!("__schema_{name}_{index}");
        if !avoid.contains(&candidate) {
            return candidate;
        }
        index += 1;
    }
}

fn freshen_schema_prop(prop: &Prop, avoid: &mut BTreeSet<String>) -> Prop {
    let kind = match &prop.kind {
        PropKind::Forall { name, ty, body } => {
            let body = freshen_schema_prop(body, avoid);
            let fresh = fresh_schema_name(name, avoid);
            avoid.insert(fresh.clone());
            let mut map = BTreeMap::new();
            map.insert(name.clone(), Term::Var(fresh.clone()));
            let body = subst_prop_with(&body, &map);
            PropKind::Forall {
                name: fresh,
                ty: *ty,
                body: Box::new(body),
            }
        }
        PropKind::Exists { name, ty, body } => {
            let body = freshen_schema_prop(body, avoid);
            let fresh = fresh_schema_name(name, avoid);
            avoid.insert(fresh.clone());
            let mut map = BTreeMap::new();
            map.insert(name.clone(), Term::Var(fresh.clone()));
            let body = subst_prop_with(&body, &map);
            PropKind::Exists {
                name: fresh,
                ty: *ty,
                body: Box::new(body),
            }
        }
        PropKind::And(left, right) => PropKind::And(
            Box::new(freshen_schema_prop(left, avoid)),
            Box::new(freshen_schema_prop(right, avoid)),
        ),
        PropKind::Or(left, right) => PropKind::Or(
            Box::new(freshen_schema_prop(left, avoid)),
            Box::new(freshen_schema_prop(right, avoid)),
        ),
        PropKind::Implies(left, right) => PropKind::Implies(
            Box::new(freshen_schema_prop(left, avoid)),
            Box::new(freshen_schema_prop(right, avoid)),
        ),
        PropKind::Iff(left, right) => PropKind::Iff(
            Box::new(freshen_schema_prop(left, avoid)),
            Box::new(freshen_schema_prop(right, avoid)),
        ),
        PropKind::Not(inner) => PropKind::Not(Box::new(freshen_schema_prop(inner, avoid))),
        PropKind::ForallProp { name, body } => PropKind::ForallProp {
            name: name.clone(),
            body: Box::new(freshen_schema_prop(body, avoid)),
        },
        PropKind::ExistsProp { name, body } => PropKind::ExistsProp {
            name: name.clone(),
            body: Box::new(freshen_schema_prop(body, avoid)),
        },
        _ => prop.kind.clone(),
    };
    Prop {
        kind,
        span: prop.span,
    }
}
pub fn induct_prove(types: &TypeTable, facts: &[Prop], goal: &Prop, nat_ty: TypeId) -> bool {
    let ctx = compat_ctx(Strategy::Auto, Some(types), facts, goal, None, nat_ty);
    induct_prove_ctx(&ctx, types, facts, goal, nat_ty)
}

pub fn induct_prove_ctx(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    nat_ty: TypeId,
) -> bool {
    let PropKind::Forall { name, body, .. } = &goal.kind else {
        return false;
    };
    // Candidate predicate bodies:
    // * the whole goal body after type premises (the standard case);
    // * the body after stripping one leading domain premise (`n ∈ ω → P(n)`),
    //   which keeps predicate-level implications (`n ∈ ω → (A → B)`);
    // * the body after stripping *all* leading implications, for goals whose
    //   only implications are domain premises.
    let stripped = strip_type_premises(body);
    let full_body = freshen_bound_vars(stripped, &mut 0);
    let domain_body = freshen_bound_vars(strip_one_implication(stripped), &mut 0);
    let tail_body = freshen_bound_vars(strip_all_implications(stripped), &mut 0);
    let mut base_avoid = BTreeSet::new();
    induct_collect_prop_vars(goal, &mut base_avoid);
    induct_collect_prop_vars(&full_body, &mut base_avoid);
    induct_collect_prop_vars(&domain_body, &mut base_avoid);
    induct_collect_prop_vars(&tail_body, &mut base_avoid);
    for fact in facts {
        let PropKind::ForallProp {
            name: predicate,
            body: schema,
        } = &fact.kind
        else {
            continue;
        };
        let mut avoid = base_avoid.clone();
        let schema = freshen_schema_prop(schema, &mut avoid);
        let trace = std::env::var_os("SUBL_INDUCT_TRACE").is_some();
        for predicate_body in [&full_body, &domain_body, &tail_body] {
            let mut found = false;
            let instantiated =
                instantiate_predicate(&schema, predicate, name, predicate_body, &mut found);
            if trace {
                eprintln!("[induct] predicate={predicate} found={found} schema={schema:?}");
                eprintln!("[induct] instantiated={instantiated:?}");
            }
            if !found {
                continue;
            }
            let (premises, conclusion) = split_implications(&instantiated);
            let matches = conclusion_matches_goal(ctx, conclusion, predicate_body, name);
            if trace {
                eprintln!(
                    "[induct] premises={} conclusion_match={}",
                    premises.len(),
                    matches
                );
            }
            if premises.is_empty() || !matches {
                continue;
            }
            let mut proved = true;
            for premise in premises {
                if trace {
                    eprintln!("[induct] try premise={:?}", premise);
                }
                reset_proof_budget_ms(crate::config::budget_ms());
                let local = relevant_facts_for_ctx(ctx, facts, premise);
                let premise_proved = prove_with_types(types, &local, premise, None, nat_ty)
                        || prove_with_types(types, facts, premise, None, nat_ty)
                        || simp_prove_with_facts(&local, premise)
                        || simp_prove_with_facts(facts, premise)
                        || instantiate_prove_budgeted_ctx(ctx, types, &local, premise, nat_ty, 512)
                        || instantiate_prove_budgeted_ctx(ctx, types, facts, premise, nat_ty, 512)
                        // Induction steps routinely reduce to a linear-arithmetic
                        // contradiction (`1 + len(t) = 0` over `Nat`); the search
                        // engines do not run the decision procedure, so try it here.
                        || crate::prove::linarith_prove(&local, premise, None, nat_ty)
                        || crate::prove::linarith_prove(facts, premise, None, nat_ty);
                if trace {
                    eprintln!("[induct] premise proved={premise_proved} {premise:?}");
                }
                if !premise_proved {
                    proved = false;
                    break;
                }
            }
            if proved {
                return true;
            }
        }
    }
    // No applicable `∀@P` schema fact: fall back to structural induction on
    // the goal's domain (the same step `quantifier_prove` performs). Without
    // this, `#induction` on a plain ADT goal could only succeed when a
    // schema axiom happened to be in scope.
    let _ = types;
    let (domain, inner) = quantified_domain(body, name).unwrap_or((goal_ty_of(goal), body));
    induction_prove(ctx, types, facts, name, domain, inner, None, nat_ty, 0)
}

fn goal_ty_of(goal: &Prop) -> TypeId {
    match &goal.kind {
        PropKind::Forall { ty, .. } => *ty,
        _ => TypeId(0),
    }
}

fn strip_one_implication(prop: &Prop) -> &Prop {
    if let PropKind::Implies(_, conclusion) = &prop.kind {
        conclusion
    } else {
        prop
    }
}

fn strip_all_implications(prop: &Prop) -> &Prop {
    let mut current = prop;
    while let PropKind::Implies(_, conclusion) = &current.kind {
        current = conclusion;
    }
    current
}

fn split_implications(prop: &Prop) -> (Vec<&Prop>, &Prop) {
    let mut premises = Vec::new();
    let mut current = prop;
    while let PropKind::Implies(premise, conclusion) = &current.kind {
        premises.push(premise.as_ref());
        current = conclusion.as_ref();
    }
    (premises, current)
}

fn conclusion_matches_goal(
    ctx: &ProofCtx<'_>,
    conclusion: &Prop,
    predicate_body: &Prop,
    variable: &str,
) -> bool {
    let PropKind::Forall {
        name: schema_name,
        body: schema_body,
        ..
    } = &conclusion.kind
    else {
        return false;
    };
    // The schema's conclusion is `∀ n. P(n)`. Rename its binder to a fresh
    // placeholder that cannot collide with the predicate's own binders.
    let marker = ctx.fresh_quantifier();
    let mut map = BTreeMap::new();
    map.insert(schema_name.clone(), Term::Var(marker.clone()));
    let renamed = subst_prop_with(schema_body, &map);
    let mut expected_map = BTreeMap::new();
    expected_map.insert(variable.to_string(), Term::Var(marker));
    let expected = subst_prop_with(predicate_body, &expected_map);
    if std::env::var_os("SUBL_INDUCT_TRACE").is_some() {
        eprintln!("[induct] conclusion_renamed={renamed:?}");
        eprintln!("[induct] predicate_body={predicate_body:?}");
    }
    // Compare after stripping type premises; both sides are already
    // capture-avoiding because `predicate_body` was freshened. The schema
    // conclusion repeats the domain premise (`n ∈ ω`) that the predicate body
    // may already carry, so also allow up to two extra leading implications.
    let expected = strip_type_premises(&expected).clone();
    let mut renamed = strip_type_premises(&renamed).clone();
    for _ in 0..=2 {
        if prop_eq_ignore_span(&renamed, &expected) {
            return true;
        }
        match &renamed.kind {
            PropKind::Implies(_, conclusion) => {
                renamed = conclusion.as_ref().clone();
            }
            _ => break,
        }
    }
    false
}

/// Rename all term binders to fresh names so later substitution cannot capture
/// an inner variable. Proposition binders (`∀@P`) are left alone.
fn freshen_bound_vars(prop: &Prop, counter: &mut u32) -> Prop {
    let kind = match &prop.kind {
        PropKind::Forall { name, ty, body } => {
            let fresh = format!("__fv{}", *counter);
            *counter += 1;
            let mut map = BTreeMap::new();
            map.insert(name.clone(), Term::Var(fresh.clone()));
            let body = subst_prop_with(body, &map);
            PropKind::Forall {
                name: fresh,
                ty: *ty,
                body: Box::new(freshen_bound_vars(&body, counter)),
            }
        }
        PropKind::Exists { name, ty, body } => {
            let fresh = format!("__fv{}", *counter);
            *counter += 1;
            let mut map = BTreeMap::new();
            map.insert(name.clone(), Term::Var(fresh.clone()));
            let body = subst_prop_with(body, &map);
            PropKind::Exists {
                name: fresh,
                ty: *ty,
                body: Box::new(freshen_bound_vars(&body, counter)),
            }
        }
        PropKind::And(left, right) => PropKind::And(
            Box::new(freshen_bound_vars(left, counter)),
            Box::new(freshen_bound_vars(right, counter)),
        ),
        PropKind::Or(left, right) => PropKind::Or(
            Box::new(freshen_bound_vars(left, counter)),
            Box::new(freshen_bound_vars(right, counter)),
        ),
        PropKind::Implies(left, right) => PropKind::Implies(
            Box::new(freshen_bound_vars(left, counter)),
            Box::new(freshen_bound_vars(right, counter)),
        ),
        PropKind::Iff(left, right) => PropKind::Iff(
            Box::new(freshen_bound_vars(left, counter)),
            Box::new(freshen_bound_vars(right, counter)),
        ),
        PropKind::Not(inner) => PropKind::Not(Box::new(freshen_bound_vars(inner, counter))),
        PropKind::ForallProp { name, body } => PropKind::ForallProp {
            name: name.clone(),
            body: Box::new(freshen_bound_vars(body, counter)),
        },
        PropKind::ExistsProp { name, body } => PropKind::ExistsProp {
            name: name.clone(),
            body: Box::new(freshen_bound_vars(body, counter)),
        },
        _ => return prop.clone(),
    };
    Prop {
        kind,
        span: prop.span,
    }
}

fn instantiate_predicate(
    prop: &Prop,
    predicate: &str,
    variable: &str,
    body: &Prop,
    found: &mut bool,
) -> Prop {
    let kind = match &prop.kind {
        PropKind::Custom { name, args } if name == predicate => {
            if let [arg] = args.as_slice() {
                *found = true;
                let mut map = BTreeMap::new();
                map.insert(variable.to_string(), arg.clone());
                return subst_prop_with(body, &map);
            }
            return prop.clone();
        }
        PropKind::Companion { name, args, .. } if name == predicate => {
            if let [arg] = args.as_slice() {
                *found = true;
                let mut map = BTreeMap::new();
                map.insert(variable.to_string(), arg.clone());
                return subst_prop_with(body, &map);
            }
            return prop.clone();
        }
        PropKind::Atom(name) if name == predicate => {
            *found = true;
            return body.clone();
        }
        PropKind::And(left, right) => PropKind::And(
            Box::new(instantiate_predicate(
                left, predicate, variable, body, found,
            )),
            Box::new(instantiate_predicate(
                right, predicate, variable, body, found,
            )),
        ),
        PropKind::Or(left, right) => PropKind::Or(
            Box::new(instantiate_predicate(
                left, predicate, variable, body, found,
            )),
            Box::new(instantiate_predicate(
                right, predicate, variable, body, found,
            )),
        ),
        PropKind::Implies(left, right) => PropKind::Implies(
            Box::new(instantiate_predicate(
                left, predicate, variable, body, found,
            )),
            Box::new(instantiate_predicate(
                right, predicate, variable, body, found,
            )),
        ),
        PropKind::Iff(left, right) => PropKind::Iff(
            Box::new(instantiate_predicate(
                left, predicate, variable, body, found,
            )),
            Box::new(instantiate_predicate(
                right, predicate, variable, body, found,
            )),
        ),
        PropKind::Not(inner) => PropKind::Not(Box::new(instantiate_predicate(
            inner, predicate, variable, body, found,
        ))),
        PropKind::Forall {
            name,
            ty,
            body: inner,
        } => PropKind::Forall {
            name: name.clone(),
            ty: *ty,
            body: Box::new(instantiate_predicate(
                inner, predicate, variable, body, found,
            )),
        },
        PropKind::Exists {
            name,
            ty,
            body: inner,
        } => PropKind::Exists {
            name: name.clone(),
            ty: *ty,
            body: Box::new(instantiate_predicate(
                inner, predicate, variable, body, found,
            )),
        },
        PropKind::ForallProp { name, body: inner } => PropKind::ForallProp {
            name: name.clone(),
            body: Box::new(instantiate_predicate(
                inner, predicate, variable, body, found,
            )),
        },
        PropKind::ExistsProp { name, body: inner } => PropKind::ExistsProp {
            name: name.clone(),
            body: Box::new(instantiate_predicate(
                inner, predicate, variable, body, found,
            )),
        },
        _ => return prop.clone(),
    };
    Prop {
        kind,
        span: prop.span,
    }
}

fn case_values(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    ty: TypeId,
    seen: &mut Vec<TypeId>,
    span: Span,
) -> Option<Vec<(Term, Vec<Prop>)>> {
    if let Some(bool_ty) = types.prim_id(Prim::Bool) {
        if ty == bool_ty {
            return Some(vec![
                (Term::Bool(true), Vec::new()),
                (Term::Bool(false), Vec::new()),
            ]);
        }
    }
    if let Some(nat_ty) = types.prim_id(Prim::Nat) {
        if ty == nat_ty {
            let variable = ctx.fresh_quantifier();
            let term = Term::Var(variable);
            return Some(vec![
                (Term::Nat(0), Vec::new()),
                (
                    term.clone(),
                    vec![
                        type_fact(term.clone(), nat_ty, span),
                        Prop {
                            kind: PropKind::Rel {
                                op: RelOp::Ge,
                                lhs: term,
                                rhs: Term::Nat(0),
                            },
                            span,
                        },
                    ],
                ),
            ]);
        }
    }
    let def = type_head_def_of(types, ty)?;
    if seen.contains(&ty) && seen.len() > 1 {
        let variable = ctx.fresh_quantifier();
        let term = Term::Var(variable);
        return Some(vec![(term.clone(), vec![type_fact(term, ty, span)])]);
    }
    let mut constructors: Vec<(String, Vec<(String, TypeId)>)> = Vec::new();
    if let Some(union) = types.union_def(def) {
        for member in &union.members {
            let member_def = type_head_def_of(types, *member)?;
            let constructor = types.struct_def(member_def)?;
            constructors.push((
                constructor.name.clone(),
                constructor
                    .fields
                    .iter()
                    .map(|field| (field.name.clone(), field.ty))
                    .collect(),
            ));
        }
    } else if let Some(constructor) = types.struct_def(def) {
        if constructor.opaque {
            return None;
        }
        constructors.push((
            constructor.name.clone(),
            constructor
                .fields
                .iter()
                .map(|field| (field.name.clone(), field.ty))
                .collect(),
        ));
    } else {
        return None;
    }
    if constructors.is_empty() {
        return None;
    }

    seen.push(ty);
    let mut out = Vec::new();
    for (name, fields) in constructors {
        let field_names: Vec<String> = fields.iter().map(|(name, _)| name.clone()).collect();
        let mut combinations: Vec<(Vec<Term>, Vec<Prop>)> = vec![(Vec::new(), Vec::new())];
        for (_, field_ty) in fields {
            let values = match case_values(ctx, types, field_ty, seen, span) {
                Some(values) => values,
                None => {
                    // Unknown field type: keep it abstract but typed.
                    let variable = ctx.fresh_quantifier();
                    let term = Term::Var(variable);
                    vec![(term.clone(), vec![type_fact(term, field_ty, span)])]
                }
            };
            let mut next = Vec::new();
            for (args, facts) in &combinations {
                for (value, value_facts) in &values {
                    let mut args = args.clone();
                    args.push(value.clone());
                    let mut facts = facts.clone();
                    facts.extend(value_facts.iter().cloned());
                    next.push((args, facts));
                }
            }
            combinations = next;
        }
        for (args, mut extra) in combinations {
            let term = if args.is_empty() {
                Term::Var(name.clone())
            } else {
                Term::App {
                    func: Box::new(Term::Var(name.clone())),
                    args: args.clone(),
                }
            };
            extra.push(type_fact(term.clone(), ty, span));
            for (field_name, value) in field_names.iter().zip(args.iter()) {
                extra.push(Prop {
                    kind: PropKind::Rel {
                        op: RelOp::Eq,
                        lhs: Term::Field {
                            receiver: Box::new(term.clone()),
                            name: field_name.clone(),
                        },
                        rhs: value.clone(),
                    },
                    span,
                });
            }
            out.push((term, extra));
        }
    }
    seen.pop();
    Some(out)
}

pub(crate) fn type_prove_pub(types: &TypeTable, facts: &[Prop], goal: &Prop) -> bool {
    type_prove(types, facts, goal)
}

fn type_prove(types: &TypeTable, facts: &[Prop], goal: &Prop) -> bool {
    let PropKind::TypeOf { term, ty } = &goal.kind else {
        return false;
    };
    if let Some(actual) = intrinsic_term_type(types, term) {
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

/// The declared type of a ground constructor term, e.g. `Zero : MyNat` or
/// `Succ(Zero) : MyNat`.  Struct instances are separate nominal types that the
/// union type includes as members, so this returns the struct's own type and
/// `is_subtype` widens it to the union.  A bare local variable never names a
/// struct, so it stays unresolved.
fn constructor_term_type(types: &TypeTable, term: &Term) -> Option<TypeId> {
    let name = match term {
        Term::Var(name) => name.as_str(),
        Term::App { func, .. } => match func.as_ref() {
            Term::Var(name) => name.as_str(),
            _ => return None,
        },
        _ => return None,
    };
    fn last_segment(path: &str) -> &str {
        path.rsplit('.').next().unwrap_or(path)
    }
    let def = types
        .structs
        .iter()
        .find(|def| def.type_params.is_empty() && def.name == name)
        .or_else(|| {
            types.structs.iter().find(|def| {
                def.type_params.is_empty()
                    && last_segment(&def.name) == last_segment(name)
                    && !last_segment(name).is_empty()
            })
        })?;
    types.type_of_def(def.id)
}

/// Any declaration-free type the prover can read straight off the term.
fn intrinsic_term_type(types: &TypeTable, term: &Term) -> Option<TypeId> {
    literal_type(types, term).or_else(|| constructor_term_type(types, term))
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

/// Frequency table: how many facts mention each term. Built once per
/// existential search instead of rescanning every fact for every comparison
/// (`sort_by_key` may evaluate the key O(candidates · log candidates) times,
/// which dominated the 650-fact foundations context).
fn term_fact_frequencies(facts: &[Prop]) -> BTreeMap<Term, usize> {
    let mut counts: BTreeMap<Term, usize> = BTreeMap::new();
    for fact in facts {
        let mut terms = Vec::new();
        collect_prop_terms(fact, &mut terms);
        terms.sort();
        terms.dedup();
        for term in terms {
            *counts.entry(term).or_insert(0) += 1;
        }
    }
    counts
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
        collect_ground_constants_prop(fact, &mut candidates);
    }
    candidates.retain(|term| {
        !matches!(term, Term::Var(variable) if variable == name) && !term_mentions(term, name)
    });
    candidates.sort_by(|left, right| {
        witness_rank(left)
            .cmp(&witness_rank(right))
            .then_with(|| left.cmp(right))
    });
    candidates.dedup();
    candidates.truncate(64);
    candidates
}

fn witness_rank(term: &Term) -> u8 {
    match term {
        Term::Var(_) => 0,
        Term::App { .. } => 1,
        Term::Nat(_) | Term::Bool(_) | Term::Str(_) | Term::Null | Term::Rat(_, _) => 2,
        _ => 3,
    }
}

/// Collect nullary constants that occur in a ground fact, e.g. `sqrt2` in
/// `Irrational<sqrt2>`. Bound variables under quantifiers are skipped.
fn collect_ground_constants_prop(prop: &Prop, out: &mut Vec<Term>) {
    match &prop.kind {
        PropKind::Rel { lhs, rhs, .. } => {
            collect_ground_constants_term(lhs, out);
            collect_ground_constants_term(rhs, out);
        }
        PropKind::TypeOf { term, .. } => collect_ground_constants_term(term, out),
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => {
            collect_ground_constants_prop(left, out);
            collect_ground_constants_prop(right, out);
        }
        PropKind::Not(inner) => collect_ground_constants_prop(inner, out),
        PropKind::Companion { args, .. } | PropKind::Custom { args, .. } => {
            for arg in args {
                collect_ground_constants_term(arg, out);
            }
        }
        PropKind::Forall { .. }
        | PropKind::Exists { .. }
        | PropKind::ForallProp { .. }
        | PropKind::ExistsProp { .. }
        | PropKind::Atom(_)
        | PropKind::True
        | PropKind::False => {}
    }
}

fn collect_ground_constants_term(term: &Term, out: &mut Vec<Term>) {
    match term {
        Term::Var(name) if !name.starts_with("__") && name != "self" && !name.starts_with('$') => {
            out.push(term.clone());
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
            collect_ground_constants_term(left, out);
            collect_ground_constants_term(right, out);
        }
        Term::App { func, args } => {
            collect_ground_constants_term(func, out);
            for arg in args {
                collect_ground_constants_term(arg, out);
            }
        }
        Term::Field { receiver, .. } => collect_ground_constants_term(receiver, out),
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_ground_constants_term(cond, out);
            collect_ground_constants_term(then_branch, out);
            collect_ground_constants_term(else_branch, out);
        }
        Term::Lambda { body, .. } => collect_ground_constants_term(body, out),
        Term::Match { scrutinee, arms } => {
            collect_ground_constants_term(scrutinee, out);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    collect_ground_constants_term(guard, out);
                }
                collect_ground_constants_term(&arm.body, out);
            }
        }
        _ => {}
    }
}

fn constructor_witnesses(types: &TypeTable, ty: TypeId, span: Span) -> Vec<(Term, Vec<Prop>)> {
    let mut out = Vec::new();
    let Some(def) = type_head_def_of(types, ty) else {
        return out;
    };
    let mut constructors: Vec<&subl_ir::StructDef> = Vec::new();
    if let Some(union) = types.union_def(def) {
        for member in &union.members {
            let Some(member_def) = type_head_def_of(types, *member) else {
                continue;
            };
            if let Some(constructor) = types.struct_def(member_def) {
                constructors.push(constructor);
            }
        }
    } else if let Some(constructor) = types.struct_def(def) {
        constructors.push(constructor);
    }
    for constructor in constructors {
        let mut combinations: Vec<Vec<Term>> = vec![Vec::new()];
        let mut supported = true;
        for field in &constructor.fields {
            let values = field_witness_values(types, field.ty, 0);
            if values.is_empty() {
                supported = false;
                break;
            }
            let mut next = Vec::new();
            for combination in &combinations {
                for value in &values {
                    let mut combination = combination.clone();
                    combination.push(value.clone());
                    next.push(combination);
                }
            }
            combinations = next;
            if combinations.len() > 64 {
                supported = false;
                break;
            }
        }
        if !supported {
            continue;
        }
        for args in combinations {
            let term = if args.is_empty() {
                Term::Var(constructor.name.clone())
            } else {
                Term::App {
                    func: Box::new(Term::Var(constructor.name.clone())),
                    args: args.clone(),
                }
            };
            let mut extra = vec![type_fact(term.clone(), ty, span)];
            for (field, value) in constructor.fields.iter().zip(args.iter()) {
                extra.push(Prop {
                    kind: PropKind::Rel {
                        op: RelOp::Eq,
                        lhs: Term::Field {
                            receiver: Box::new(term.clone()),
                            name: field.name.clone(),
                        },
                        rhs: value.clone(),
                    },
                    span,
                });
            }
            out.push((term, extra));
        }
    }
    out
}

fn field_witness_values(types: &TypeTable, ty: TypeId, depth: usize) -> Vec<Term> {
    if depth > 1 {
        return Vec::new();
    }
    if Some(ty) == types.prim_id(Prim::Bool) {
        return vec![Term::Bool(true), Term::Bool(false)];
    }
    if Some(ty) == types.prim_id(Prim::Nat) {
        return (0..=8).map(Term::Nat).collect();
    }
    if Some(ty) == types.prim_id(Prim::Null) {
        return vec![Term::Null];
    }
    // Nullary constructors of a nested ADT are safe, cheap witnesses.
    let Some(def) = type_head_def_of(types, ty) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(union) = types.union_def(def) {
        for member in &union.members {
            let Some(member_def) = type_head_def_of(types, *member) else {
                continue;
            };
            if let Some(constructor) = types.struct_def(member_def) {
                if constructor.fields.is_empty() {
                    out.push(Term::Var(constructor.name.clone()));
                }
            }
        }
    } else if let Some(constructor) = types.struct_def(def) {
        if constructor.fields.is_empty() {
            out.push(Term::Var(constructor.name.clone()));
        }
    }
    out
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

fn exists_domain(body: &Prop, name: &str) -> Option<TypeId> {
    fn walk(prop: &Prop, name: &str) -> Option<TypeId> {
        match &prop.kind {
            PropKind::TypeOf {
                term: Term::Var(variable),
                ty,
            } if variable == name => Some(*ty),
            PropKind::And(left, right) => walk(left, name).or_else(|| walk(right, name)),
            _ => None,
        }
    }
    walk(body, name)
}

fn quantified_domain<'a>(body: &'a Prop, name: &str) -> Option<(TypeId, &'a Prop)> {
    let mut current = body;
    loop {
        let PropKind::Implies(premise, conclusion) = &current.kind else {
            return None;
        };
        let PropKind::TypeOf {
            term: Term::Var(variable),
            ty,
        } = &premise.kind
        else {
            return None;
        };
        if variable == name {
            return Some((*ty, conclusion.as_ref()));
        }
        // Unrelated type premises (e.g. `(Zero : MyNat)`) are true and can be
        // skipped while looking for the binder's own domain.
        current = conclusion.as_ref();
    }
}

fn type_fact(term: Term, ty: TypeId, span: Span) -> Prop {
    Prop {
        kind: PropKind::TypeOf { term, ty },
        span,
    }
}

#[allow(clippy::too_many_arguments)]
fn induction_prove(
    ctx: &ProofCtx<'_>,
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
        nat_induction(ctx, types, facts, name, body, self_term, nat_ty, depth)
    } else {
        adt_induction(
            ctx, types, facts, name, domain, body, self_term, nat_ty, depth,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn nat_induction(
    ctx: &ProofCtx<'_>,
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
    if !prove_resolution_depth(ctx, Some(types), facts, &base, self_term, nat_ty, depth + 1) {
        return false;
    }

    let step = ctx.fresh_quantifier();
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
    prove_resolution_depth(
        ctx,
        Some(types),
        &extended,
        &goal,
        self_term,
        nat_ty,
        depth + 1,
    )
}

#[allow(clippy::too_many_arguments)]
fn adt_induction(
    ctx: &ProofCtx<'_>,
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
        // Same step-window refill as `adt_term_induction`: earlier
        // strategies may have exhausted the steps before this induction
        // is reached, and `prove_resolution_depth` refuses to run at all
        // on an expired step budget.
        ctx.refill_budget();
        let Some(constructor_def) = type_head_def_of(types, *member) else {
            return false;
        };
        let Some(constructor) = types.struct_def(constructor_def) else {
            return false;
        };
        let mut case_facts = facts.to_vec();
        let mut args = Vec::new();
        for field in &constructor.fields {
            let variable = ctx.fresh_quantifier();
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
            ctx,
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
/// Prove a subgoal with the structural rules (including further quantifier
/// witness search) and fall back to resolution.
fn prove_side(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    depth: usize,
) -> bool {
    if ctx.wall_budget_expired() {
        return false;
    }
    if depth > 64 {
        return false;
    }
    if bool_contradiction(facts) {
        return true;
    }
    if type_prove(types, facts, goal) {
        return true;
    }
    // A subgoal may be exactly an instance of a lemma (e.g. an induction step
    // lemma `P(n) → P(Succ n)`), including when the goal itself is an
    // implication. Try one step of backward chaining before decomposing.
    if depth <= 6
        && !ctx.budget_expired()
        && fact_instance_prove(ctx, Some(types), facts, goal, depth)
    {
        return true;
    }
    // Witness search for a nested existential is the reason this helper exists.
    // Do not recurse into `quantifier_prove` for a universal goal: its cut-free
    // search plus structural induction can consume the whole budget before the
    // caller's own induction gets a chance to run.
    if matches!(goal.kind, PropKind::Exists { .. })
        && quantifier_prove(ctx, types, facts, goal, self_term, nat_ty, depth + 1)
    {
        return true;
    }
    if structural_prove(ctx, types, facts, goal, self_term, nat_ty, depth + 1) {
        return true;
    }
    // The fact-instance and structural attempts above consumed the step
    // window; `prove_resolution_depth` refuses to run at all on an expired
    // step budget, which would silently skip its lemma-application entry
    // (the only route that rewrites the goal through later facts and tries
    // published theorems). Refill the step window here — the wall-clock
    // deadline still bounds total time, exactly as in the premise-split
    // leaves, which refill before each `prove_side`.
    ctx.refill_budget();
    // Quantifier/structural subgoals still benefit from definitional unfolding
    // and congruence (e.g. an induction step `P(Succ n)` is often just the
    // hypothesis `P(n)` under a constructor). The top-level `prove_with_types`
    // runs this first, but `quantifier_prove` bypasses it.
    if definitional_prove(ctx, Some(types), facts, goal) {
        return true;
    }
    let proved =
        prove_resolution_depth(ctx, Some(types), facts, goal, self_term, nat_ty, depth + 1);
    if !proved && std::env::var_os("SUBL_SIDE_TRACE").is_some() {
        eprintln!("[side] fail depth={depth} {}", brief_prop(goal));
    }
    proved
}

fn quantifier_prove(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    depth: usize,
) -> bool {
    if ctx.wall_budget_expired() {
        return false;
    }
    match &goal.kind {
        PropKind::Forall { name, ty, body } => {
            let (domain, inner) = quantified_domain(body, name).unwrap_or((*ty, body.as_ref()));
            // Prefer the direct arbitrary-constant proof. It is cheaper and it
            // lets an outer induction hypothesis apply to inner quantifiers
            // without restarting induction on them.
            let fresh = ctx.fresh_quantifier();
            let mut map = BTreeMap::new();
            map.insert(name.clone(), Term::Var(fresh.clone()));
            let fresh_body = subst_prop_with(body, &map);
            let mut local = facts.to_vec();
            local.push(Prop {
                kind: PropKind::TypeOf {
                    term: Term::Var(fresh.clone()),
                    ty: domain,
                },
                span: goal.span,
            });
            if prove_side(
                ctx,
                types,
                &local,
                &fresh_body,
                self_term,
                nat_ty,
                depth + 1,
            ) {
                return true;
            }
            induction_prove(
                ctx, types, facts, name, domain, inner, self_term, nat_ty, depth,
            )
        }
        PropKind::Exists { name, ty, body } => {
            let domain = exists_domain(body, name).unwrap_or(*ty);
            let mut witnesses: Vec<(Term, Vec<Prop>)> = witness_candidates(facts, goal, name)
                .into_iter()
                .map(|witness| (witness, Vec::new()))
                .collect();
            witnesses.extend(constructor_witnesses(types, domain, goal.span));
            // Keep only terms that actually inhabit the quantified domain. The
            // raw candidate list also contains function names, sibling bound
            // variables, and `Nat` literals; trying all of them multiplies the
            // nested witness search combinatorially and exhausts the budget.
            witnesses.retain(|(term, extra)| {
                !extra.is_empty()
                    || type_prove(
                        types,
                        facts,
                        &Prop {
                            kind: PropKind::TypeOf {
                                term: term.clone(),
                                ty: domain,
                            },
                            span: goal.span,
                        },
                    )
            });
            // Prefer witnesses that already occur in the facts: the useful
            // constants of a nested existential are almost always the ones the
            // hypotheses mention, and trying unrelated terms first multiplies
            // the search combinatorially.
            let frequencies = term_fact_frequencies(facts);
            witnesses.sort_by_key(|(term, _)| {
                std::cmp::Reverse(frequencies.get(term).copied().unwrap_or(0))
            });
            if std::env::var_os("SUBL_EXISTS_TRACE").is_some() {
                eprintln!(
                    "[exists] name={name} domain={domain:?} candidates={:?}",
                    witnesses
                        .iter()
                        .take(24)
                        .map(|(term, _)| term)
                        .collect::<Vec<_>>()
                );
            }
            let mut conjuncts = Vec::new();
            flatten_conjuncts(body, &mut conjuncts);
            let mut inner_binders = BTreeSet::new();
            collect_quantifier_binders(body, &mut inner_binders);
            if std::env::var_os("SUBL_EXISTS_TRACE").is_some() {
                eprintln!(
                    "[exists] entry {name} body={} conjuncts={:?} inner={:?}",
                    brief_prop(body),
                    conjuncts.iter().map(brief_prop).collect::<Vec<_>>(),
                    inner_binders
                );
            }
            for (witness, extra) in witnesses {
                let mut map = BTreeMap::new();
                map.insert(name.clone(), witness.clone());
                let mut local = facts.to_vec();
                local.extend(extra);
                // Prune combinations early: any conjunct that no longer mentions
                // an inner existential binder is fully determined by this
                // witness, so it must hold now. This keeps a nested search from
                // building the full Cartesian product of witnesses.
                let mut feasible = true;
                for conjunct in &conjuncts {
                    let instantiated = subst_prop_with(conjunct, &map);
                    if prop_mentions_name(&instantiated, &inner_binders) {
                        continue;
                    }
                    if !prove_side(
                        ctx,
                        types,
                        &local,
                        &instantiated,
                        self_term,
                        nat_ty,
                        depth + 1,
                    ) {
                        feasible = false;
                        break;
                    }
                }
                if !feasible {
                    if std::env::var_os("SUBL_EXISTS_TRACE").is_some() {
                        eprintln!("[exists] prune {name} = {witness:?}");
                    }
                    continue;
                }
                let instance = subst_prop_with(body, &map);
                let proved =
                    prove_side(ctx, types, &local, &instance, self_term, nat_ty, depth + 1);
                if std::env::var_os("SUBL_EXISTS_TRACE").is_some() {
                    eprintln!("[exists] try {name} = {witness:?} => {proved}");
                    if !proved {
                        eprintln!("[exists]   brief={}", brief_prop(&instance));
                    }
                }
                if proved {
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

fn flatten_conjuncts(prop: &Prop, out: &mut Vec<Prop>) {
    match &prop.kind {
        PropKind::And(left, right) => {
            flatten_conjuncts(left, out);
            flatten_conjuncts(right, out);
        }
        // A conjunct under an inner quantifier may still be independent of that
        // quantifier's binder, so surface it too; the caller skips conjuncts
        // that mention a still-unresolved binder.
        PropKind::Exists { body, .. } | PropKind::Forall { body, .. } => {
            flatten_conjuncts(body, out);
        }
        _ => out.push(prop.clone()),
    }
}

fn collect_quantifier_binders(prop: &Prop, out: &mut BTreeSet<String>) {
    match &prop.kind {
        PropKind::Forall { name, body, .. } | PropKind::Exists { name, body, .. } => {
            out.insert(name.clone());
            collect_quantifier_binders(body, out);
        }
        PropKind::ForallProp { .. } | PropKind::ExistsProp { .. } => {}
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => {
            collect_quantifier_binders(left, out);
            collect_quantifier_binders(right, out);
        }
        PropKind::Not(inner) => collect_quantifier_binders(inner, out),
        _ => {}
    }
}

fn prop_mentions_name(prop: &Prop, names: &BTreeSet<String>) -> bool {
    if names.is_empty() {
        return false;
    }
    let mut terms = Vec::new();
    collect_prop_terms(prop, &mut terms);
    terms
        .iter()
        .any(|term| matches!(term, Term::Var(name) if names.contains(name)))
}

fn brief_prop(prop: &Prop) -> String {
    match &prop.kind {
        PropKind::TypeOf { term, .. } => format!("{term:?}:T"),
        PropKind::Rel { lhs, rhs, .. } => format!("{lhs:?}={rhs:?}"),
        PropKind::Custom { name, args } => format!("{name}{args:?}"),
        PropKind::And(left, right) => format!("({} & {})", brief_prop(left), brief_prop(right)),
        PropKind::Or(left, right) => format!("({} | {})", brief_prop(left), brief_prop(right)),
        PropKind::Implies(left, right) => {
            format!("({} -> {})", brief_prop(left), brief_prop(right))
        }
        PropKind::Not(inner) => format!("!{}", brief_prop(inner)),
        PropKind::Exists { name, body, .. } => format!("E{name}.{}", brief_prop(body)),
        PropKind::Forall { name, body, .. } => format!("A{name}.{}", brief_prop(body)),
        PropKind::True => "True".to_string(),
        PropKind::False => "False".to_string(),
        other => format!("{other:?}"),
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

/// Candidate companion facts for a `e ∈ filter(xs, keep)` premise.
///
/// The companion registered for the lambda uses `$filter`, `$filterWith2`,
/// … depending on the parameter position of the lambda, while the inlined
/// lambda may also be recorded as a function-value definition. Emit every
/// plausible name so the membership premise can bridge to whichever
/// companion the lambda actually got.
fn filter_companion_fact(
    premise: &Prop,
    definitions: &BTreeMap<String, Term>,
    facts: &[Prop],
) -> Vec<Prop> {
    // Membership arrives in two shapes: the raw `Custom` atom (`e ∈ t`) and
    // the lowered equality (`listMem(e, t) = True`). Accept both so the bridge
    // keeps working after `∈` propositions are lowered to the membership
    // function.
    let args: Vec<Term> = match &premise.kind {
        PropKind::Custom { name, args } if name == "∈" && args.len() == 2 => args.clone(),
        PropKind::Rel {
            op: RelOp::Eq,
            lhs,
            rhs: Term::Bool(true),
        } => {
            let Term::App { func, args } = lhs else {
                return Vec::new();
            };
            let Term::Var(callee) = func.as_ref() else {
                return Vec::new();
            };
            let short = callee.rsplit('.').next().unwrap_or(callee);
            if !matches!(short, "listMem" | "myMem") || args.len() != 2 {
                return Vec::new();
            }
            args.clone()
        }
        _ => return Vec::new(),
    };
    let Term::App {
        func,
        args: call_args,
    } = &args[1]
    else {
        return Vec::new();
    };
    let Term::Var(callee) = func.as_ref() else {
        return Vec::new();
    };
    let short = callee.rsplit('.').next().unwrap_or(callee);
    if !matches!(short, "filter" | "filterWith" | "listFilter") {
        return Vec::new();
    }
    let keep = call_args.last().unwrap_or(&Term::Null);
    let mut names: Vec<String> = Vec::new();
    match keep {
        Term::Var(keep_name) => names.push(keep_name.clone()),
        Term::Lambda { .. } => {
            // The lambda may be recorded as a function-value definition
            // (companion named after the binder) or registered directly
            // (`$filter`, `$filterWith2`, … by parameter position).
            if let Some((name, _)) = definitions.iter().find(|(_, value)| *value == keep) {
                names.push(name.clone());
            }
            names.push(format!("${short}"));
            for index in 2..=4 {
                names.push(format!("${short}{index}"));
            }
            // Companion facts registered by `register_lambda_companion` for
            // this lambda: `∀b. $name(b) → body`.
            let prefix = format!("${short}");
            for fact in facts {
                let PropKind::Forall { body, .. } = &fact.kind else {
                    continue;
                };
                if let PropKind::Implies(companion_premise, _) = &body.kind {
                    if let PropKind::Companion { name, args, .. } = &companion_premise.kind {
                        if name.starts_with(&prefix) && args.len() == 1 && !names.contains(name) {
                            names.push(name.clone());
                        }
                    }
                }
            }
        }
        _ => {}
    }
    names
        .into_iter()
        .map(|name| Prop {
            kind: PropKind::Companion {
                name,
                type_args: Vec::new(),
                args: vec![args[0].clone()],
            },
            span: premise.span,
        })
        .collect()
}

/// Structural rules for compound goals whose leaves are theory atoms.
fn push_conjuncts(prop: &Prop, out: &mut Vec<Prop>) {
    if let PropKind::And(left, right) = &prop.kind {
        out.push(left.as_ref().clone());
        out.push(right.as_ref().clone());
        push_conjuncts(left, out);
        push_conjuncts(right, out);
    }
}

/// Flattened leaf conjuncts of a (possibly nested) `And`: `a ∧ (b ∧ c)` yields
/// `[a, b, c]`, a non-conjunction yields itself.
fn conjunct_leaves(prop: &Prop, out: &mut Vec<Prop>) {
    match &prop.kind {
        PropKind::And(left, right) => {
            conjunct_leaves(left, out);
            conjunct_leaves(right, out);
        }
        _ => out.push(prop.clone()),
    }
}

fn structural_prove(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    depth: usize,
) -> bool {
    match &goal.kind {
        PropKind::And(left, right) => {
            prove_side(ctx, types, facts, left, self_term, nat_ty, depth + 1)
                && prove_side(ctx, types, facts, right, self_term, nat_ty, depth + 1)
        }
        PropKind::Or(left, right) => {
            // Each disjunct gets a fresh step budget: a hard first branch
            // (searching facts that cannot close it) otherwise exhausts the
            // window before the second branch — which may be trivial — runs.
            ctx.refill_budget();
            if std::env::var_os("SUBL_PREMISE_IF_TRACE").is_some() {
                eprintln!("[or] try left depth={depth} {}", brief_prop(left));
            }
            let left_ok = prove_side(ctx, types, facts, left, self_term, nat_ty, depth + 1);
            if std::env::var_os("SUBL_PREMISE_IF_TRACE").is_some() {
                eprintln!("[or] left_ok={left_ok} try right {}", brief_prop(right));
            }
            if left_ok || prove_side(ctx, types, facts, right, self_term, nat_ty, depth + 1) {
                return true;
            }
            // Disjunction elimination on hypothesis facts: a fact `A ∨ B`
            // closes the goal when it follows from each disjunct separately.
            // The disjunction may be visible already (an `Or` fact, or one
            // derived by modus ponens), or hidden inside a fact `f(args) = True`
            // whose definition dispatches on a constructor: `listMem(e,
            // Cons(h, xs)) = True` is definitionally `e = h ∨ e ∈ xs`.
            let elim_depth = OR_ELIM_DEPTH.with(|cell| cell.get());
            if elim_depth >= 2 {
                return false;
            }
            // The direct disjunct attempts above consumed the step window;
            // the rule collection below aborts on an expired budget, so
            // re-arm the step counter before scanning the facts.
            ctx.refill_budget();
            // Collect the definitional rewrite rules once: the scan below
            // re-checks every fact, and re-collecting per fact is quadratic.
            let mut rules = Vec::new();
            let mut fresh = 0u32;
            for fact in facts {
                collect_eq_rules(ctx, fact, &mut rules, &mut fresh);
            }
            let mut disjunctions: Vec<Prop> = Vec::new();
            for fact in facts {
                match &fact.kind {
                    PropKind::Or(a, b) => {
                        let prop = Prop {
                            kind: PropKind::Or(a.clone(), b.clone()),
                            span: fact.span,
                        };
                        disjunctions.push(prop);
                    }
                    _ => {
                        if std::env::var_os("SUBL_PREMISE_IF_TRACE").is_some() {
                            eprintln!("[or] if-fact {}", brief_prop(fact));
                        }
                        if let Some(or_fact) = if_fact_to_or(ctx, &rules, fact) {
                            if std::env::var_os("SUBL_PREMISE_IF_TRACE").is_some() {
                                eprintln!("[or] if-fact => {}", brief_prop(&or_fact));
                            }
                            disjunctions.push(or_fact);
                        }
                    }
                }
            }
            for prop in disjunctions {
                let PropKind::Or(a, b) = &prop.kind else {
                    continue;
                };
                if std::env::var_os("SUBL_PREMISE_IF_TRACE").is_some() {
                    eprintln!("[or] elim split on {}", brief_prop(&prop));
                }
                let mut with_a = facts.to_vec();
                with_a.push((**a).clone());
                let mut with_b = facts.to_vec();
                with_b.push((**b).clone());
                OR_ELIM_DEPTH.with(|cell| cell.set(elim_depth + 1));
                let ok = prove_side(
                    ctx,
                    types,
                    &with_a,
                    goal,
                    self_term,
                    nat_ty,
                    depth + 1,
                ) && prove_side(
                    ctx,
                    types,
                    &with_b,
                    goal,
                    self_term,
                    nat_ty,
                    depth + 1,
                );
                OR_ELIM_DEPTH.with(|cell| cell.set(elim_depth));
                if ok {
                    return true;
                }
            }
            false
        }
        PropKind::Implies(premise, conclusion) => {
            if std::env::var_os("SUBL_FMP_TRACE").is_some() {
                eprintln!("[fmp] implies-arm premise={}", brief_prop(premise));
            }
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
            // A premise that is definitionally false makes the implication
            // vacuous. This is the common shape `f(x) = True` where `f(x)`
            // computes to `False` (e.g. `myCmpIsLt(Eq) = True`, or
            // `myBoolAnd(False, b) = True`).
            let mut conjuncts = Vec::new();
            conjunct_leaves(&premise_value, &mut conjuncts);
            for conjunct in &conjuncts {
                let PropKind::Rel {
                    op: RelOp::Eq,
                    lhs,
                    rhs,
                } = &conjunct.kind
                else {
                    continue;
                };
                let value = bool_equality_value(ctx, lhs, rhs, facts);
                if std::env::var_os("SUBL_INDUCT_TRACE").is_some() {
                    eprintln!("[induct]   vacuous-premise {lhs:?} = {rhs:?} => {value:?}");
                }
                if value == Some(false) {
                    return true;
                }
            }
            local.push(premise_value.clone());
            // Disjunctive premise: prove the conclusion under each disjunct.
            // This is the Prop-level `∨` elimination.
            if let PropKind::Or(left, right) = &premise_value.kind {
                let mut with_left = local.clone();
                with_left.push(left.as_ref().clone());
                let mut with_right = local.clone();
                with_right.push(right.as_ref().clone());
                return prove_side(
                    ctx,
                    types,
                    &with_left,
                    &conclusion_value,
                    self_term,
                    nat_ty,
                    depth + 1,
                ) && prove_side(
                    ctx,
                    types,
                    &with_right,
                    &conclusion_value,
                    self_term,
                    nat_ty,
                    depth + 1,
                );
            }
            // Conjunction elimination: a step hypothesis such as
            // `P(n) ∧ P(Succ n)` supplies both conjuncts as separate facts.
            push_conjuncts(&premise_value, &mut local);
            let mut premise_leaves = Vec::new();
            conjunct_leaves(&premise_value, &mut premise_leaves);
            // One step of forward modus ponens: a visible implication fact
            // (`IH: P(t, Cons(h, acc)) → Q`) discharges when the premise
            // rewrites to the implication's antecedent (the recursion's
            // accumulator shape). The derived conclusion is pushed as a fact;
            // when it is a disjunction, the conclusion is proved under each
            // disjunct (∨ elimination).
            for leaf in &premise_leaves {
                for derived in forward_modus_ponens(ctx, facts, leaf) {
                    if std::env::var_os("SUBL_PREMISE_IF_TRACE").is_some() {
                        eprintln!("[fmp] derived={:?}", derived.kind);
                    }
                    if let PropKind::Or(left, right) = &derived.kind {
                        let mut with_left = local.clone();
                        with_left.push((**left).clone());
                        let mut with_right = local.clone();
                        with_right.push((**right).clone());
                        if prove_side(
                            ctx,
                            types,
                            &with_left,
                            &conclusion_value,
                            self_term,
                            nat_ty,
                            depth + 2,
                        ) && prove_side(
                            ctx,
                            types,
                            &with_right,
                            &conclusion_value,
                            self_term,
                            nat_ty,
                            depth + 2,
                        ) {
                            return true;
                        }
                        // The disjunction still belongs in the fact set: the
                        // conclusion's own `Or` arm eliminates it by cases.
                        local.push(derived);
                    } else {
                        local.push(derived);
                    }
                }
            }
            // A premise conjunct that unfolds into `if c then a else b = True`
            // is a case split: the conclusion then holds under
            // `c ∧ a = True` and under `¬c ∧ b = True`. This is the
            // propositional branching the container postconditions need
            // (`listFilter` dispatches on `keep(h)`, `listMem` on `e == h`).
            // A vacuous branch (`a` computes to `False`) may still fail, so
            // fall back to the ordinary paths instead of forcing both cases.
            // Bound the nesting of premise case splits: each split adds guard
            // and branch facts, and nested splits grow the fact set without
            // bound (measured: thousands of facts, all budget consumed).
            let depth_now = PREMISE_SPLIT_DEPTH.with(|cell| cell.get());
            if depth_now < 2 {
                for leaf in &premise_leaves {
                    let Some((then_case, else_case)) = premise_if_split(ctx, facts, leaf) else {
                        continue;
                    };
                    let mut with_then = local.clone();
                    with_then.push(then_case.cond);
                    with_then.push(then_case.branch.clone());
                    let mut with_else = local.clone();
                    with_else.push(else_case.cond);
                    with_else.push(else_case.branch.clone());
                    // A branch that computes to `False` (`listMem(e, Nil) = True`
                    // under `count == 0`) makes the case definitionally vacuous.
                    let vacuous = |prop: &Prop| {
                        if let PropKind::Rel {
                            op: RelOp::Eq,
                            lhs,
                            rhs,
                        } = &prop.kind
                        {
                            bool_equality_value(ctx, lhs, rhs, facts) == Some(false)
                        } else {
                            false
                        }
                    };
                    PREMISE_SPLIT_DEPTH.with(|cell| cell.set(depth_now + 1));
                    ctx.refill_budget();
                    let then_ok = vacuous(&then_case.branch)
                        || prove_side(
                            ctx,
                            types,
                            &with_then,
                            &conclusion_value,
                            self_term,
                            nat_ty,
                            depth + 1,
                        );
                    let else_ok = vacuous(&else_case.branch)
                        || {
                            ctx.refill_budget();
                            prove_side(
                                ctx,
                                types,
                                &with_else,
                                &conclusion_value,
                                self_term,
                                nat_ty,
                                depth + 1,
                            )
                        };
                    PREMISE_SPLIT_DEPTH.with(|cell| cell.set(depth_now));
                    if std::env::var_os("SUBL_PREMISE_IF_TRACE").is_some() {
                        eprintln!(
                            "[premise-if] case then_ok={then_ok} else_ok={else_ok} conclusion={}",
                            theory_tag(&conclusion_value)
                        );
                        eprintln!("[premise-if] then-branch={:?}", then_case.branch.kind);
                        eprintln!("[premise-if] else-branch={:?}", else_case.branch.kind);
                        eprintln!("[premise-if] conclusion={:?}", conclusion_value.kind);
                    }
                    if then_ok && else_ok {
                        return true;
                    }
                }
                // Joint case split over two premise leaves. The leaves are
                // conjuncts, so the premise holds exactly in the Cartesian
                // product of each leaf's two cases; per-leaf splits alone
                // cannot close a goal that needs facts from both leaves at
                // once (`e = h` from the membership leaf together with
                // `keep(h)` from the filter-dispatch leaf).
                let mut leaf_cases: Vec<(IfCase, IfCase)> = Vec::new();
                // The per-leaf attempts above consumed the step window;
                // refill so the rewrite machinery can produce the splits.
                ctx.refill_budget();
                for leaf in &premise_leaves {
                    if std::env::var_os("SUBL_PREMISE_IF_TRACE").is_some() {
                        eprintln!("[premise-if] joint try leaf {}", brief_prop(leaf));
                    }
                    if let Some(cases) = premise_if_split(ctx, facts, leaf) {
                        leaf_cases.push(cases);
                        if leaf_cases.len() == 2 {
                            break;
                        }
                    }
                }
                if std::env::var_os("SUBL_PREMISE_IF_TRACE").is_some() {
                    eprintln!("[premise-if] joint leaves={}", leaf_cases.len());
                }
                if leaf_cases.len() == 2 {
                    let vacuous = |prop: &Prop| {                        if let PropKind::Rel {
                            op: RelOp::Eq,
                            lhs,
                            rhs,
                        } = &prop.kind
                        {
                            bool_equality_value(ctx, lhs, rhs, facts) == Some(false)
                        } else {
                            false
                        }
                    };
                    PREMISE_SPLIT_DEPTH.with(|cell| cell.set(depth_now + 1));
                    let mut all_ok = true;
                    'combos: for first in 0..2usize {
                        for second in 0..2usize {
                            let one = if first == 0 {
                                leaf_cases[0].0.clone()
                            } else {
                                leaf_cases[0].1.clone()
                            };
                            let two = if second == 0 {
                                leaf_cases[1].0.clone()
                            } else {
                                leaf_cases[1].1.clone()
                            };
                            // A definitionally vacuous branch makes the whole
                            // combination vacuous.
                            if vacuous(&one.branch) || vacuous(&two.branch) {
                                continue;
                            }
                            let mut combined = local.clone();
                            combined.push(one.cond);
                            combined.push(one.branch.clone());
                            combined.push(two.cond);
                            combined.push(two.branch.clone());
                            ctx.refill_budget();
                            let ok = prove_side(
                                ctx,
                                types,
                                &combined,
                                &conclusion_value,
                                self_term,
                                nat_ty,
                                depth + 2,
                            );
                            if std::env::var_os("SUBL_PREMISE_IF_TRACE").is_some() {
                                eprintln!(
                                    "[premise-if] joint case first={first} second={second} ok={ok}"
                                );
                            }
                            if !ok {
                                all_ok = false;
                                break 'combos;
                            }
                        }
                    }
                    PREMISE_SPLIT_DEPTH.with(|cell| cell.set(depth_now));
                    if all_ok {
                        return true;
                    }
                }
            }
            let mut candidates = filter_companion_fact(&premise_value, &definitions, facts);
            if candidates.is_empty() {
                candidates = filter_companion_fact(premise, &definitions, facts);
            }
            for companion in candidates {
                local.push(companion);
            }
            prove_side(
                ctx,
                types,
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

/// `t = True` together with `t = False` is an immediate contradiction.
fn bool_contradiction(facts: &[Prop]) -> bool {
    for (index, fact) in facts.iter().enumerate() {
        let PropKind::Rel {
            op: RelOp::Eq,
            lhs,
            rhs,
        } = &fact.kind
        else {
            continue;
        };
        let (term, value) = match (lhs, rhs) {
            (term, Term::Bool(value)) => (term, *value),
            (Term::Bool(value), term) => (term, *value),
            _ => continue,
        };
        for other in &facts[index + 1..] {
            let PropKind::Rel {
                op: RelOp::Eq,
                lhs: other_lhs,
                rhs: other_rhs,
            } = &other.kind
            else {
                continue;
            };
            let (other_term, other_value) = match (other_lhs, other_rhs) {
                (other_term, Term::Bool(other_value)) => (other_term, *other_value),
                (Term::Bool(other_value), other_term) => (other_term, *other_value),
                _ => continue,
            };
            if term == other_term && value != other_value {
                return true;
            }
        }
    }
    false
}
/// Copy `facts` extended with `v >= 0` for every `Nat`-typed variable in
/// scope, plus `0 <= f(args)` for every application of a function whose
/// declared return type is `Nat` that appears in the goal or the facts.
/// `Nat` cannot be negative, but the arithmetic backends only see that when
/// an implication premise introduces the name themselves.
fn nat_nonneg_facts(
    _ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
) -> Vec<Prop> {
    let Some(nat_ty) = types.prim_id(Prim::Nat) else {
        return facts.to_vec();
    };
    let mut out = facts.to_vec();
    for fact in facts {
        let PropKind::TypeOf {
            term: Term::Var(name),
            ty,
        } = &fact.kind
        else {
            continue;
        };
        if *ty != nat_ty {
            continue;
        }
        if out.iter().any(|existing| {
            matches!(
                &existing.kind,
                PropKind::Rel {
                    op: RelOp::Ge,
                    lhs,
                    rhs: Term::Nat(0),
                } if *lhs == Term::Var(name.clone())
            )
        }) {
            continue;
        }
        out.push(Prop {
            kind: PropKind::Rel {
                op: RelOp::Ge,
                lhs: Term::Var(name.clone()),
                rhs: Term::Nat(0),
            },
            span: goal.span,
        });
    }
    out
}

/// `0 <= f(args)` facts for every application, in the given props, of a
/// function whose declared return type is exactly `Nat`. Such an application
/// denotes a `Nat` value, and `Nat` cannot be negative.
fn nat_app_nonneg_facts(ctx: &ProofCtx<'_>, props: &[Prop]) -> Vec<Prop> {
    let mut terms = Vec::new();
    for prop in props {
        collect_prop_terms(prop, &mut terms);
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for term in terms {
        let Term::App { func, .. } = &term else {
            continue;
        };
        let Term::Var(name) = func.as_ref() else {
            continue;
        };
        if !ctx.nat_returning.contains(name) || !seen.insert(term.clone()) {
            continue;
        }
        out.push(Prop {
            kind: PropKind::Rel {
                op: RelOp::Le,
                lhs: Term::Nat(0),
                rhs: term,
            },
            span: props.first().map_or(goal_span_default(), |prop| prop.span),
        });
    }
    out
}

fn goal_span_default() -> Span {
    Span::new(subl_ir::FileId(0), 0, 0)
}

/// Names bound by the proposition's own quantifiers (`∀`/`∃`, including the
/// propositional variants).
fn collect_bound_names(prop: &Prop, out: &mut BTreeSet<String>) {
    match &prop.kind {
        PropKind::Forall { name, body, .. }
        | PropKind::Exists { name, body, .. }
        | PropKind::ForallProp { name, body }
        | PropKind::ExistsProp { name, body } => {
            out.insert(name.clone());
            collect_bound_names(body, out);
        }
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => {
            collect_bound_names(left, out);
            collect_bound_names(right, out);
        }
        PropKind::Not(inner) => collect_bound_names(inner, out),
        _ => {}
    }
}

/// The induction hypothesis with its free numeric parameters universally
/// quantified. A container method recurses with a decremented or otherwise
/// varied argument (`listTake(t, count - 1)`), so the hypothesis for the tail
/// must be reusable at those arguments; the fixed-parameter instance is only
/// strong enough when the recursive call passes the parameter through.
///
/// Only `Nat`/`Int`-typed variables with source names are generalized: prover
/// witnesses (`__qv*`, `__u*`) denote fixed constants for this goal, and
/// generalizing those would claim more than the induction principle gives.
fn generalized_hypothesis(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    hypothesis: &Prop,
) -> Option<Prop> {
    let numeric_ty =
        |ty: TypeId| types.prim_id(Prim::Nat) == Some(ty) || types.prim_id(Prim::Int) == Some(ty);
    let mut typed: BTreeMap<String, TypeId> = BTreeMap::new();
    for fact in facts {
        if let PropKind::TypeOf {
            term: Term::Var(name),
            ty,
        } = &fact.kind
        {
            if numeric_ty(*ty) && !name.starts_with("__") {
                typed.insert(name.clone(), *ty);
            }
        }
    }
    let mut bound = BTreeSet::new();
    collect_bound_names(hypothesis, &mut bound);
    let mut terms = Vec::new();
    collect_prop_terms(hypothesis, &mut terms);
    let mut free: Vec<String> = terms
        .into_iter()
        .filter_map(|term| match term {
            Term::Var(name) if !name.starts_with("__") => Some(name),
            _ => None,
        })
        .filter(|name| !bound.contains(name) && typed.contains_key(name))
        .collect();
    free.sort();
    free.dedup();
    if free.is_empty() {
        return None;
    }
    let mut current = hypothesis.clone();
    for name in free {
        let ty = typed[&name];
        // Bind under a generated name: an instantiation candidate such as
        // `count - 1` mentions the source name, and the candidate filter in
        // `instantiate_inequality_facts` rejects terms that mention the
        // binder (a capture guard). A fresh name lets the hypothesis be
        // instantiated at the decremented argument the recursion uses.
        let binder = ctx.fresh_quantifier();
        let mut map = BTreeMap::new();
        map.insert(name.clone(), Term::Var(binder.clone()));
        current = subst_prop_with(&current, &map);
        current = Prop {
            kind: PropKind::Forall {
                name: binder,
                ty,
                body: Box::new(current),
            },
            span: hypothesis.span,
        };
    }
    Some(current)
}

/// Structural induction over a container-typed variable appearing free in
/// the goal.
///
/// Container postconditions are quantified over the *element*
/// (`∀ e. (e : T) → …`), so the built-in `adt_induction` (keyed on the
/// quantifier's domain) sees the abstract element type and stops. The real
/// inductive variable is the container term (`self`), which the quantifier
/// machinery never touches. This rule finds a goal-mentioned variable whose
/// known type is a non-trivial union, case-splits it over the union's
/// constructors, and for recursive fields contributes the induction
/// hypothesis (the same goal under the recursive field).
///
/// The formal parameter names and right-hand side of a function's
/// definitional equation, when one is visible in the fact set
/// (`∀x. f(x) = body`). Used to tell recursion drivers from passive
/// arguments (the body of `listReverseOnto` matches on its first argument,
/// so that argument is the driver).
fn app_definition_equation(
    ctx: &ProofCtx<'_>,
    facts: &[Prop],
    callee: &str,
    arity: usize,
) -> Option<(Vec<String>, Term)> {
    let mut rules = Vec::new();
    let mut fresh = 0u32;
    for fact in facts {
        collect_eq_rules(ctx, fact, &mut rules, &mut fresh);
    }
    for rule in &rules {
        if let Term::App { func, args } = &rule.lhs {
            if matches!(func.as_ref(), Term::Var(name) if name == callee) && args.len() == arity {
                let formals = args
                    .iter()
                    .filter_map(|arg| match arg {
                        Term::Var(name) => Some(name.clone()),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                if formals.len() == args.len() {
                    return Some((formals, rule.rhs.clone()));
                }
            }
        }
    }
    None
}

fn app_definition_body(
    ctx: &ProofCtx<'_>,
    facts: &[Prop],
    callee: &str,
    arity: usize,
) -> Option<Term> {
    app_definition_equation(ctx, facts, callee, arity).map(|(_, body)| body)
}

/// Instantiate an induction hypothesis at the arguments the recursion
/// actually uses. Given a goal `P(xs, acc)` inducted as `xs → Cons(h, t)`,
/// the hypothesis is `P(t, acc)`. A recursion like
/// `listReverseOnto(Cons(h, t), acc) = listReverseOnto(t, Cons(h, acc))`
/// needs the hypothesis at `(t, Cons(h, acc))` instead: the accumulator
/// changed. This function unfolds the driver function's definition at the
/// constructor case, finds the recursive calls inside, and returns the
/// hypothesis substituted under each call's argument mapping.
fn hypothesis_at_recursive_calls(
    ctx: &ProofCtx<'_>,
    facts: &[Prop],
    expanded: &Prop,
    hypothesis: &Prop,
    name: &str,
    constructor_term: Term,
) -> Vec<Prop> {
    let trace = std::env::var_os("SUBL_INDUCT_TRACE").is_some();
    // Driver apps in the goal: `f(args)` where `f`'s definition matches on
    // the inducted variable and that argument position holds the variable.
    let mut goal_terms = Vec::new();
    collect_prop_terms(expanded, &mut goal_terms);
    let mut drivers: Vec<(&str, usize, Vec<Term>, Vec<String>, Term)> = Vec::new();
    for term in &goal_terms {
        let Term::App { func, args } = term else {
            continue;
        };
        let Term::Var(callee) = func.as_ref() else {
            continue;
        };
        let Some((formals, body)) = app_definition_equation(ctx, facts, callee, args.len()) else {
            continue;
        };
        let mut subjects = Vec::new();
        collect_match_scrutinees(&body, &mut subjects);
        // The match subject is one of the definition's formal parameters
        // (possibly renamed by the eq-rule collector); the driver position is
        // that formal's index, and the goal's argument there must be the
        // inducted variable.
        let mut driver_position = None;
        for subject in &subjects {
            let Term::Var(subject_name) = subject else {
                continue;
            };
            if let Some(position) = formals.iter().position(|formal| formal == subject_name) {
                if matches!(&args[position], Term::Var(arg_name) if arg_name == name) {
                    driver_position = Some(position);
                    break;
                }
            }
        }
        let Some(position) = driver_position else {
            continue;
        };
        drivers.push((callee, position, args.clone(), formals, body));
    }
    let mut out = Vec::new();
    // Names bound inside the hypothesis (`∀ e. …`) must never be remapped.
    let mut bound = BTreeSet::new();
    collect_bound_names(hypothesis, &mut bound);
    for (callee, position, args, formals, body) in drivers {
        // Instantiate the definition at this constructor case: non-driver
        // formals map to the call's actuals, the driver formal maps to the
        // constructor term `Cons(h, t)`.
        let mut formal_map = BTreeMap::new();
        for (index, formal) in formals.iter().enumerate() {
            if index == position {
                formal_map.insert(formal.clone(), constructor_term.clone());
            } else {
                formal_map.insert(formal.clone(), args[index].clone());
            }
        }
        let instantiated = subst_term_with(&body, &formal_map);
        // Reduce the outer `match driver { … }` at the constructor term so
        // the pattern-bound names become this case's fresh field variables.
        let unfolded = reduce_match_at(&instantiated, &constructor_term);
        let Some(unfolded) = unfolded else {
            continue;
        };
        // Collect the recursive calls inside the unfolded body and build the
        // argument mapping for positions where the hypothesis's driver call
        // uses a free variable but the recursive call uses another term.
        let mut call_terms: Vec<Vec<Term>> = Vec::new();
        collect_apps_of(&unfolded, callee, &mut call_terms);
        let mut seen_maps: Vec<BTreeMap<String, Term>> = Vec::new();
        for call_args in call_terms {
            if call_args.len() != args.len() || call_args[position] == args[position] {
                continue;
            }
            let mut map: BTreeMap<String, Term> = BTreeMap::new();
            for (index, call_arg) in call_args.iter().enumerate() {
                if index == position {
                    continue;
                }
                let Some(Term::Var(var)) = args.get(index) else {
                    continue;
                };
                if var == name || bound.contains(var) {
                    continue;
                }
                if call_arg == &args[index] {
                    continue;
                }
                // Accumulator shapes (`acc → Cons(h, acc)`) legitimately
                // mention the variable they refine; only forbid a mapping
                // that is exactly the variable itself (a no-op).
                if call_arg == &Term::Var(var.clone()) {
                    continue;
                }
                map.insert(var.clone(), call_arg.clone());
            }
            if map.is_empty() || seen_maps.contains(&map) {
                continue;
            }
            seen_maps.push(map.clone());
            if trace {
                eprintln!("[induct] recursive-call instance callee={callee} map={map:?}");
            }
            out.push(subst_prop_with(hypothesis, &map));
        }
    }
    out
}

/// Reduce a `match scrutinee { … }` whose scrutinee is the constructor term
/// (built from this case's fresh field variables), substituting each pattern
/// binding with the matching field. Only handles the outermost match, which
/// is what the driver definitions use.
fn reduce_match_at(term: &Term, scrutinee_expected: &Term) -> Option<Term> {
    let Term::Match { scrutinee, arms } = term else {
        return None;
    };
    if scrutinee.as_ref() != scrutinee_expected {
        return None;
    }
    let head_name = |term: &Term| match term {
        Term::App { func, .. } => match func.as_ref() {
            Term::Var(name) => Some(name.rsplit('.').next().unwrap_or(name).to_string()),
            _ => None,
        },
        Term::Var(name) => Some(name.rsplit('.').next().unwrap_or(name).to_string()),
        _ => None,
    };
    for arm in arms {
        match &arm.pattern {
            TermPattern::Ctor { name, bindings } => {
                let Term::App { args, .. } = scrutinee_expected else {
                    continue;
                };
                let same_head = head_name(scrutinee_expected)
                    .is_some_and(|head| head == name.rsplit('.').next().unwrap_or(name));
                if !same_head || args.len() != bindings.len() {
                    continue;
                }
                let mut map = BTreeMap::new();
                for (binding, field) in bindings.iter().zip(args.iter()) {
                    map.insert(binding.clone(), field.clone());
                }
                let body = subst_term_with(&arm.body, &map);
                if let Some(guard) = &arm.guard {
                    let guard = subst_term_with(guard, &map);
                    if eval_bool(&reduce_term(&guard, 0)) == Some(false) {
                        continue;
                    }
                }
                return Some(reduce_term(&body, 0));
            }
            TermPattern::Bind(binding) => {
                let mut map = BTreeMap::new();
                map.insert(binding.clone(), (**scrutinee).clone());
                return Some(reduce_term(&subst_term_with(&arm.body, &map), 0));
            }
            TermPattern::Wild => return Some(reduce_term(&arm.body, 0)),
            _ => {}
        }
    }
    None
}

fn collect_apps_of(term: &Term, callee: &str, out: &mut Vec<Vec<Term>>) {
    match term {
        Term::App { func, args } => {
            if matches!(func.as_ref(), Term::Var(name) if name == callee) {
                out.push(args.clone());
            }
            collect_apps_of(func, callee, out);
            for arg in args {
                collect_apps_of(arg, callee, out);
            }
        }
        Term::Match { scrutinee, arms } => {
            collect_apps_of(scrutinee, callee, out);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    collect_apps_of(guard, callee, out);
                }
                collect_apps_of(&arm.body, callee, out);
            }
        }
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_apps_of(cond, callee, out);
            collect_apps_of(then_branch, callee, out);
            collect_apps_of(else_branch, callee, out);
        }
        Term::Add(a, b) | Term::Sub(a, b) | Term::Mul(a, b) | Term::Div(a, b) => {
            collect_apps_of(a, callee, out);
            collect_apps_of(b, callee, out);
        }
        Term::Cmp { lhs, rhs, .. } => {
            collect_apps_of(lhs, callee, out);
            collect_apps_of(rhs, callee, out);
        }
        Term::Field { receiver, .. } => collect_apps_of(receiver, callee, out),
        Term::Lambda { body, .. } => collect_apps_of(body, callee, out),
        Term::Nat(_)
        | Term::Rat(_, _)
        | Term::Str(_)
        | Term::Bool(_)
        | Term::Null
        | Term::Var(_)
        | Term::SelfValue => {}
    }
}

/// A Boolean equality premise whose left side unfolds into
/// `if c then a else b`. Splitting it yields the two cases
/// (`c ∧ a = True`, `¬c ∧ b = True`), each of which must imply the
/// conclusion.
struct IfCase {
    cond: Prop,
    branch: Prop,
}

impl Clone for IfCase {
    fn clone(&self) -> Self {
        Self {
            cond: self.cond.clone(),
            branch: self.branch.clone(),
        }
    }
}

fn premise_if_split(
    ctx: &ProofCtx<'_>,
    facts: &[Prop],
    premise: &Prop,
) -> Option<(IfCase, IfCase)> {
    let PropKind::Rel {
        op: RelOp::Eq,
        lhs,
        rhs,
    } = &premise.kind
    else {
        return None;
    };
    if !matches!(rhs, Term::Bool(true)) {
        return None;
    }
    let mut rules = Vec::new();
    let mut fresh = 0u32;
    for fact in facts {
        collect_eq_rules(ctx, fact, &mut rules, &mut fresh);
    }
    let rewritten = reduce_rel_terms(ctx, &rewrite_rel_terms(ctx, premise, &rules));
    if std::env::var_os("SUBL_PREMISE_IF_TRACE").is_some() {
        eprintln!("[premise-if] premise={premise:?}\n[premise-if] rewritten={rewritten:?}");
    }
    let PropKind::Rel {
        op: RelOp::Eq,
        lhs,
        rhs,
    } = &rewritten.kind
    else {
        return None;
    };
    if !matches!(rhs, Term::Bool(true)) {
        return None;
    }
    let (cond, then_term, else_term) = split_bool_if_term(lhs)?;
    let cond_prop = term_as_assertion(&cond, premise.span);
    let neg_cond = negate_assertion(&cond_prop);
    let mk = |term: Term| Prop {
        kind: PropKind::Rel {
            op: RelOp::Eq,
            lhs: term,
            rhs: Term::Bool(true),
        },
        span: premise.span,
    };
    Some((
        IfCase {
            cond: cond_prop,
            branch: mk(then_term),
        },
        IfCase {
            cond: neg_cond,
            branch: mk(else_term),
        },
    ))
}

/// A fact `t = True` where `t` definitionally reduces to `if c then a else b`
/// hides a case analysis: the fact holds exactly when (`c` and `a = True`) or
/// (`¬c` and `b = True`). When a branch is the literal `True` this is a plain
/// disjunction — `listMem(e, Cons(h, xs)) = True` ⟺ `e = h ∨ e ∈ xs` — which
/// the `Or` arm of `structural_prove` can split on. Returns the fact as an
/// explicit `Or` proposition for that purpose. The rewrite rules are
/// collected once by the caller; re-collecting per fact is quadratic.
fn if_fact_to_or(ctx: &ProofCtx<'_>, rules: &[EqRule], fact: &Prop) -> Option<Prop> {
    let trace = std::env::var_os("SUBL_PREMISE_IF_TRACE").is_some();
    let PropKind::Rel {
        op: RelOp::Eq,
        lhs,
        rhs,
    } = &fact.kind
    else {
        return None;
    };
    if !matches!(rhs, Term::Bool(true)) {
        return None;
    }
    // Only facts mentioning a function application can hide a conditional;
    // skip the cheap atoms to keep the rewrite work bounded.
    if !term_has_app(lhs) {
        return None;
    }
    let rewritten = reduce_rel_terms(ctx, &rewrite_rel_terms(ctx, fact, rules));
    if trace {
        eprintln!("[or] if-fact rewritten={}", brief_prop(&rewritten));
    }
    let PropKind::Rel {
        op: RelOp::Eq,
        lhs,
        rhs,
    } = &rewritten.kind
    else {
        return None;
    };
    if !matches!(rhs, Term::Bool(true)) {
        return None;
    }
    let (cond, then_term, else_term) = split_bool_if_term(lhs)?;
    let cond_prop = term_as_assertion(&cond, fact.span);
    let neg_cond = negate_assertion(&cond_prop);
    let mk = |term: Term| Prop {
        kind: PropKind::Rel {
            op: RelOp::Eq,
            lhs: term,
            rhs: Term::Bool(true),
        },
        span: fact.span,
    };
    let or = |left: Prop, right: Prop| Prop {
        kind: PropKind::Or(Box::new(left), Box::new(right)),
        span: fact.span,
    };
    match (then_term, else_term) {
        (Term::Bool(true), else_term) => Some(or(cond_prop, mk(else_term))),
        (then_term, Term::Bool(true)) => Some(or(mk(then_term), neg_cond)),
        (then_term, else_term) => Some(or(
            Prop {
                kind: PropKind::And(Box::new(cond_prop), Box::new(mk(then_term))),
                span: fact.span,
            },
            Prop {
                kind: PropKind::And(Box::new(neg_cond), Box::new(mk(else_term))),
                span: fact.span,
            },
        )),
    }
}

fn term_has_app(term: &Term) -> bool {
    match term {
        // The node itself is a function application; nested structure does
        // not need to be inspected (`f(x, g(y))` already needs a def rule).
        Term::App { .. } => true,
        Term::Add(l, r) | Term::Sub(l, r) | Term::Mul(l, r) | Term::Div(l, r) => {
            term_has_app(l) || term_has_app(r)
        }
        Term::Cmp { lhs, rhs, .. } => term_has_app(lhs) || term_has_app(rhs),
        Term::Field { receiver, .. } => term_has_app(receiver),
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => term_has_app(cond) || term_has_app(then_branch) || term_has_app(else_branch),
        Term::Lambda { body, .. } => term_has_app(body),
        Term::Match { scrutinee, arms } => {
            term_has_app(scrutinee)
                || arms
                    .iter()
                    .any(|arm| {
                        term_has_app(&arm.body)
                            || arm.guard.as_ref().is_some_and(term_has_app)
                    })
        }
        _ => false,
    }
}

/// Reduce `if c then a else b` (possibly nested inside other terms) to the
/// three parts, evaluating each branch once.
fn split_bool_if_term(term: &Term) -> Option<(Term, Term, Term)> {
    match term {
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => Some((
            (**cond).clone(),
            reduce_term(then_branch, 0),
            reduce_term(else_branch, 0),
        )),
        Term::App { func, args } => {
            if let Some((cond, then_func, else_func)) = split_bool_if_term(func) {
                return Some((
                    cond,
                    Term::App {
                        func: Box::new(then_func),
                        args: args.clone(),
                    },
                    Term::App {
                        func: Box::new(else_func),
                        args: args.clone(),
                    },
                ));
            }
            for (index, arg) in args.iter().enumerate() {
                if let Some((cond, then_arg, else_arg)) = split_bool_if_term(arg) {
                    let mut then_args = args.clone();
                    then_args[index] = then_arg;
                    let mut else_args = args.clone();
                    else_args[index] = else_arg;
                    return Some((
                        cond,
                        Term::App {
                            func: func.clone(),
                            args: then_args,
                        },
                        Term::App {
                            func: func.clone(),
                            args: else_args,
                        },
                    ));
                }
            }
            None
        }
        Term::Match { scrutinee, arms } => {
            // A driver definition that dispatches on a constructor before
            // its conditional (`listFilter(Cons(h, t), keep)` unfolds to
            // `if keep(h) then … else …`) leaves the conditional as the
            // match scrutinee after the surrounding atom is rewritten:
            // `listMem(e, Match(if keep(h) then …, arms))`. Splitting that
            // scrutinee and reducing each match exposes the top-level
            // conditional of the enclosing atom.
            if let Term::If {
                cond,
                then_branch,
                else_branch,
            } = scrutinee.as_ref()
            {
                let split_match = |replacement: &Term| {
                    reduce_term(
                        &Term::Match {
                            scrutinee: Box::new(replacement.clone()),
                            arms: arms.clone(),
                        },
                        0,
                    )
                };
                return Some((
                    (**cond).clone(),
                    split_match(then_branch),
                    split_match(else_branch),
                ));
            }
            None
        }
        _ => None,
    }
}

/// One step of forward modus ponens over the visible implication facts: if
/// the premise (after definitional rewriting, so recursive calls unfold to
/// the accumulator shape) equals an implication's antecedent, the
/// implication's conclusion is derived. Only facts whose antecedent shares
/// the premise's proposition heads are considered, which keeps the scan
/// bounded in the ~350-fact stdlib context.
fn forward_modus_ponens(ctx: &ProofCtx<'_>, facts: &[Prop], premise: &Prop) -> Vec<Prop> {
    let mut out = Vec::new();
    let mut rules = Vec::new();
    let mut fresh = 0u32;
    for fact in facts {
        collect_eq_rules(ctx, fact, &mut rules, &mut fresh);
    }
    let mut premise_heads = BTreeSet::new();
    collect_prop_heads(ctx, premise, &mut premise_heads);
    if premise_heads.is_empty() {
        return out;
    }
    let rewritten_premise = reduce_rel_terms(ctx, &rewrite_rel_terms(ctx, premise, &rules));
    if std::env::var_os("SUBL_FMP_TRACE").is_some() {
        eprintln!("[fmp] premise={premise:?}\n[fmp] rewritten={rewritten_premise:?}");
    }
    // Scan the fact list from the newest end. The head-set filter is cheap,
    // so every fact can be considered; only the expensive term rewriting
    // needs a cap. This matters when the fact set is large (published
    // theorems): the hypothesis instance this premise needs may sit far back.
    let mut rewrites = 0usize;
    for fact in facts.iter().rev() {
        let PropKind::Implies(antecedent, conclusion) = &fact.kind else {
            continue;
        };
        let mut antecedent_heads = BTreeSet::new();
        collect_prop_heads(ctx, antecedent, &mut antecedent_heads);
        if antecedent_heads.is_disjoint(&premise_heads) {
            continue;
        }
        if rewrites >= 32 {
            break;
        }
        rewrites += 1;
        let rewritten_antecedent =
            reduce_rel_terms(ctx, &rewrite_rel_terms(ctx, antecedent, &rules));
        if std::env::var_os("SUBL_FMP_TRACE").is_some() {
            eprintln!("[fmp] antecedent={antecedent:?}\n[fmp] rewritten_ant={rewritten_antecedent:?}");
        }
        if prop_eq_ignore_span(&rewritten_antecedent, &rewritten_premise) {
            out.push((**conclusion).clone());
        }
        if out.len() >= 4 {
            break;
        }
    }
    out
}

fn collect_match_scrutinees(term: &Term, out: &mut Vec<Term>) {
    match term {
        Term::Match { scrutinee, arms } => {
            out.push((**scrutinee).clone());
            collect_match_scrutinees(scrutinee, out);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    collect_match_scrutinees(guard, out);
                }
                collect_match_scrutinees(&arm.body, out);
            }
        }
        Term::App { func, args } => {
            collect_match_scrutinees(func, out);
            for arg in args {
                collect_match_scrutinees(arg, out);
            }
        }
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_match_scrutinees(cond, out);
            collect_match_scrutinees(then_branch, out);
            collect_match_scrutinees(else_branch, out);
        }
        Term::Add(a, b) | Term::Sub(a, b) | Term::Mul(a, b) | Term::Div(a, b) => {
            collect_match_scrutinees(a, out);
            collect_match_scrutinees(b, out);
        }
        Term::Cmp { lhs, rhs, .. } => {
            collect_match_scrutinees(lhs, out);
            collect_match_scrutinees(rhs, out);
        }
        Term::Field { receiver, .. } => collect_match_scrutinees(receiver, out),
        Term::Lambda { body, .. } => collect_match_scrutinees(body, out),
        Term::Nat(_)
        | Term::Rat(_, _)
        | Term::Str(_)
        | Term::Bool(_)
        | Term::Null
        | Term::Var(_)
        | Term::SelfValue => {}
    }
}

/// Expand one level of "wrapper" applications in a proposition:
/// functions whose definitional equation is a single application
/// (`listReverse(xs) = listReverseOnto(xs, Nil)`). After expansion the
/// driver-detection and recursive-call instantiation in
/// `adt_term_induction` can see the function that actually matches on
/// the inducted variable. Rewriting by a definitional equation from the
/// fact set is sound.
fn expand_wrapper_apps(ctx: &ProofCtx<'_>, facts: &[Prop], prop: &Prop) -> Prop {
    let mut terms = Vec::new();
    collect_prop_terms(prop, &mut terms);
    let mut current = prop.clone();
    for term in &terms {
        let Term::App { func, args } = term else {
            continue;
        };
        let Term::Var(callee) = func.as_ref() else {
            continue;
        };
        if is_constructor_name(callee) {
            continue;
        }
        let Some((formals, body)) = app_definition_equation(ctx, facts, callee, args.len())
        else {
            continue;
        };
        if !matches!(body, Term::App { .. }) {
            continue;
        }
        let mut map = BTreeMap::new();
        for (formal, arg) in formals.iter().zip(args.iter()) {
            map.insert(formal.clone(), arg.clone());
        }
        let replacement = reduce_term(&subst_term_with(&body, &map), 0);
        if replacement != *term {
            current = rewrite_prop(&current, term, &replacement);
        }
    }
    current
}

fn adt_term_induction(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    depth: usize,
) -> bool {
    if depth > 2 || ctx.wall_budget_expired() {
        return false;
    }
    let trace = std::env::var_os("SUBL_INDUCT_TRACE").is_some();
    // Candidate variables: known to inhabit a non-trivial union.
    let mut candidates: Vec<(String, TypeId)> = Vec::new();
    // Constructor names of those unions: a constructor term pushed as a case
    // fact (`TypeOf(Var("stdlib.Nil"), List[T])` after the Nil case) is a
    // constant, not an inductable variable — splitting it regresses forever.
    let mut ctor_names: BTreeSet<String> = BTreeSet::new();
    for fact in facts {
        let PropKind::TypeOf {
            term: Term::Var(name),
            ty,
        } = &fact.kind
        else {
            continue;
        };
        let Some(def) = type_head_def_of(types, *ty) else {
            continue;
        };
        let Some(union) = types.union_def(def) else {
            continue;
        };
        for member in &union.members {
            if let Some(member_def) = type_head_def_of(types, *member) {
                if let Some(constructor) = types.struct_def(member_def) {
                    ctor_names.insert(constructor.name.clone());
                }
            }
        }
        if union.members.len() >= 2 {
            candidates.push((name.clone(), *ty));
        }
    }
    if candidates.is_empty() {
        return false;
    }
    // Only split a variable the goal actually mentions. Wrapper
    // applications are expanded first so driver detection (and the
    // goal terms used below) see the recursive callee.
    let expanded_goal = expand_wrapper_apps(ctx, facts, goal);
    let mut goal_terms: Vec<Term> = Vec::new();
    collect_prop_terms(&expanded_goal, &mut goal_terms);
    let goal_vars: BTreeSet<String> = goal_terms
        .iter()
        .filter_map(|term| match term {
            Term::Var(name) => Some(name.clone()),
            _ => None,
        })
        .collect();
    let mut mentioned: Vec<(String, TypeId)> = candidates
        .into_iter()
        .filter(|(name, _)| goal_vars.contains(name) && !ctor_names.contains(name))
        .collect();
    if mentioned.is_empty() {
        return false;
    }
    // Prefer the recursion driver: a variable that appears at the driver
    // position of a function application whose definition matches on that
    // position (`listReverseOnto(xs, acc)` matches on its first formal).
    // The comparison must be positional: the goal's argument is often a
    // fresh witness (`__qv2_0`) while the definition's match scrutinizes a
    // source-level formal name (`xs`), so a name-based test never fires and
    // a passive argument (`acc`) would be split instead.
    // Splitting a passive argument produces a case analysis the recursion
    // never shrinks, so the induction never terminates usefully.
    let is_driver = |name: &str| {
        goal_terms.iter().any(|term| match term {
            Term::App { func, args } => {
                let Term::Var(callee) = func.as_ref() else {
                    return false;
                };
                let Some((formals, body)) = app_definition_equation(ctx, facts, callee, args.len())
                else {
                    return false;
                };
                let mut match_subjects = Vec::new();
                collect_match_scrutinees(&body, &mut match_subjects);
                match_subjects.iter().any(|subject| {
                    let Term::Var(subject_name) = subject else {
                        return false;
                    };
                    formals
                        .iter()
                        .position(|formal| formal == subject_name)
                        .is_some_and(|position| {
                            matches!(
                                args.get(position),
                                Some(Term::Var(arg_name)) if arg_name == name
                            )
                        })
                }) && args.iter().any(|arg| matches!(arg, Term::Var(arg_name) if arg_name == name))
            }
            _ => false,
        })
    };
    // Stable order keeps the trace reproducible; drivers first.
    mentioned.sort_by_key(|(name, _)| !is_driver(name));
    let Some((name, ty)) = mentioned.into_iter().next() else {
        return false;
    };
    let Some(def) = type_head_def_of(types, ty) else {
        return false;
    };
    let Some(union) = types.union_def(def) else {
        return false;
    };
    if trace {
        eprintln!("[induct] term-split var={name} body={goal:?}");
    }
    // `$` must expand consistently before the variable is substituted, so
    // that `self → Cons(h, t)` also rewrites inside the return term.
    let expanded = expand_wrapper_apps(ctx, facts, &subst_self(goal, self_term));
    for member in &union.members {
        // Each constructor case gets a fresh step budget: the searches that
        // ran before this rule (quantifier unfolding, structural rules)
        // already consumed the window, and without steps the definitional
        // rules stay uncollected and even a vacuous premise cannot be
        // recognised.
        session().budget.refill();
        let Some(constructor_def) = type_head_def_of(types, *member) else {
            return false;
        };
        let Some(constructor) = types.struct_def(constructor_def) else {
            return false;
        };
        let mut case_facts = facts.to_vec();
        let mut args = Vec::new();
        let mut pending_recursive_hypotheses: Vec<Prop> = Vec::new();
        for field in &constructor.fields {
            let variable = ctx.fresh_quantifier();
            let term = Term::Var(variable);
            if type_head_def_of(types, field.ty) == Some(def) {
                let mut map = BTreeMap::new();
                map.insert(name.clone(), term.clone());
                let hypothesis = subst_prop_with(&expanded, &map);
                case_facts.push(hypothesis.clone());
                // The recursive call may vary a numeric parameter
                // (`listTake(t, count - 1)`), so the hypothesis must also be
                // available at those arguments, not only at the fixed `count`.
                if let Some(generalized) = generalized_hypothesis(ctx, types, facts, &hypothesis) {
                    case_facts.push(generalized);
                }
                pending_recursive_hypotheses.push(hypothesis);
            }
            case_facts.push(type_fact(term.clone(), field.ty, goal.span));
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
        case_facts.push(type_fact(constructor_term.clone(), ty, goal.span));
        // A recursion may vary a non-numeric argument
        // (`listReverseOnto(t, Cons(h, acc))` accumulates into `acc`), so the
        // hypothesis must also be usable at the accumulator shape: locate the
        // recursive call in the driver's unfolded definition and instantiate
        // the hypothesis under the argument mapping it implies.
        for hypothesis in &pending_recursive_hypotheses {
            for instance in hypothesis_at_recursive_calls(
                ctx,
                facts,
                &expanded,
                hypothesis,
                &name,
                constructor_term.clone(),
            ) {
                case_facts.push(instance);
            }
        }
        // Assumed premises (pushed by `structural_prove` when it split an
        // implication) still mention the variable; rewrite them to this
        // constructor so a premise that is definitionally false here (e.g.
        // `e ∈ Nil`) makes the whole case vacuous.
        let mut replacement = BTreeMap::new();
        replacement.insert(name.clone(), constructor_term.clone());
        let mut mentions = BTreeSet::new();
        mentions.insert(name.clone());
        for fact in facts {
            if prop_mentions_name(fact, &mentions) {
                case_facts.push(subst_prop_with(fact, &replacement));
            }
        }
        // A premise that evaluates to false under this constructor discharges
        // the case outright.
        let vacuous = case_facts.iter().any(|fact| {
            if let PropKind::Rel {
                op: RelOp::Eq,
                lhs,
                rhs,
            } = &fact.kind
            {
                bool_equality_value(ctx, lhs, rhs, &case_facts) == Some(false)
            } else {
                false
            }
        });
        if trace && vacuous {
            eprintln!("[induct] term-case {} vacuous", constructor.name);
        }
        if vacuous {
            continue;
        }
        let mut map = BTreeMap::new();
        map.insert(name.clone(), constructor_term.clone());
        let instance = subst_prop_with(&expanded, &map);
        if trace {
            eprintln!(
                "[induct] term-case {} => {}",
                constructor.name,
                brief_prop(&instance)
            );
            eprintln!(
                "[induct]   eq-rules={}",
                generic_definition_rules(ctx, &case_facts).len()
            );
            for (i, f) in case_facts.iter().enumerate() {
                let s = format!("{f:?}");
                if s.contains("\"stdlib.listMem\"") && s.contains("Match") {
                    eprintln!(
                        "[induct]   fact{i}: {}",
                        s.chars().take(260).collect::<String>()
                    );
                }
            }
            // Diagnose the vacuous-premise path for constructor cases.
            let mut cursor = &instance;
            while let PropKind::Forall { body, .. } = &cursor.kind {
                cursor = body;
            }
            while let PropKind::Implies(premise, conclusion) = &cursor.kind {
                if let PropKind::Rel {
                    op: RelOp::Eq,
                    lhs,
                    rhs,
                } = &premise.kind
                {
                    eprintln!(
                        "[induct]   outer-premise bool_equality={:?}",
                        bool_equality_value(ctx, lhs, rhs, &case_facts)
                    );
                }
                cursor = conclusion;
            }
        }
        if !prove_side(
            ctx,
            types,
            &case_facts,
            &instance,
            self_term,
            nat_ty,
            depth + 1,
        ) {
            if trace {
                eprintln!("[induct] term-case failed: {}", brief_prop(&instance));
            }
            return false;
        }
    }
    true
}

fn prove_theory(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    if matches!(goal.kind, PropKind::False) {
        if bool_contradiction(facts) {
            return true;
        }
        if std::env::var_os("SUBL_THEORY_TRACE").is_some() {
            eprintln!("[theory] false");
        }
        return false;
    }
    if bool_contradiction(facts) {
        return true;
    }
    if type_prove(types, facts, goal) {
        return true;
    }
    // `Nat` is non-negative by construction, but the arithmetic backends only
    // learn that when an implication premise happens to introduce the name.
    // Expose it once for every Nat-typed variable in scope so goals such as
    // `listLength(listTake(Nil, count)) <= count` close.
    let facts: Vec<Prop> = nat_nonneg_facts(ctx, types, facts, goal);
    let facts = facts.as_slice();
    if quantifier_prove(ctx, types, facts, goal, self_term, nat_ty, 0) {
        return true;
    }
    if structural_prove(ctx, types, facts, goal, self_term, nat_ty, 0) {
        return true;
    }
    if adt_term_induction(ctx, types, facts, goal, self_term, nat_ty, 0) {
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
    ctx: &ProofCtx<'_>,
    types: Option<&TypeTable>,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    depth: usize,
) -> bool {
    if ctx.wall_budget_expired() {
        return false;
    }
    if depth > 64 {
        return false;
    }
    if ctx.budget_expired() {
        return false;
    }
    if !is_supported(goal) {
        if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
            eprintln!("[prover2] unsupported goal={goal:?}");
        }
        return false;
    }
    let goal = subst_self(goal, self_term);
    if std::env::var_os("SUBL_STRATEGY_TRACE").is_some() {
        eprintln!("[prover2] filtering facts={}", facts.len());
    }
    let mut facts: Vec<Prop> = facts
        .iter()
        .filter(|fact| is_supported(fact))
        .map(|fact| subst_self(fact, self_term))
        .collect();
    // Constructor injectivity: from `Succ(n) = Succ(m)` a proof may use
    // `n = m`. The ADT constructors are injective, so expose the component
    // equalities as facts.
    let injected = if std::env::var_os("SUBL_NO_INJECT").is_some() {
        Vec::new()
    } else {
        constructor_injectivity_facts(&facts)
    };
    if !injected.is_empty() {
        facts.extend(injected);
    }
    if std::env::var_os("SUBL_STRATEGY_TRACE").is_some() {
        eprintln!("[prover2] facts filtered={}", facts.len());
    }
    if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
        eprintln!(
            "[prover2] enter kind={} facts={}",
            theory_tag(&goal),
            facts.len()
        );
    }
/// Direct lemma application: a quantified or implication fact whose
/// instantiated conclusion matches the goal — an ADT-split induction
/// hypothesis or a published helper theorem — reduces the goal to its
/// premises, which are then discharged per conjunct. Premises are proven
/// with `inst_prove` first, then recursively by lemma application, so a
/// chain `h ∈ filter(t)` → (listFilterMem) → `h ∈ t` can close even when a
/// single mechanism cannot. The nesting depth is capped; the wall-clock
/// deadline still bounds the total time.
fn lemma_application(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    depth: usize,
) -> bool {
    if depth >= 6 || ctx.wall_budget_expired() {
        return false;
    }
    let lemma_trace = std::env::var_os("SUBL_LEMMA_TRACE").is_some();
    if lemma_trace {
        eprintln!(
            "[lemma] goal={} depth={depth} facts={}",
            brief_prop(goal),
            facts.len()
        );
    }
    // Scan newest facts first: induction hypotheses and their accumulator
    // instances land at the end of the case fact set, published theorems
    // further back — the whole list is scanned, with a cheap conclusion-head
    // prefilter keeping the expensive matching bounded.
    let goal_head = match &goal.kind {
        PropKind::Rel { op: RelOp::Eq, lhs, rhs: Term::Bool(true) } => match lhs {
            Term::App { func, .. } => match func.as_ref() {
                Term::Var(name) => Some(name.clone()),
                _ => None,
            },
            _ => None,
        },
        PropKind::Companion { name, .. } => Some(name.clone()),
        _ => None,
    };

    // The fact set carries the definitional equations (`listReverseOnto(
    // Cons(h,t), acc) = listReverseOnto(t, Cons(h, acc))`). A goal that is a
    // few definitional steps away from a lemma's conclusion (e.g. the goal
    // `e in listReverseOnto(Cons(h,t), acc)` versus the conclusion
    // `e in listReverseOnto(t, Cons(h,acc))` of a published theorem) needs
    // the same rewriting on the goal side as well, otherwise the match
    // never fires. Unfold only inside the goal's arguments (2 steps),
    // keeping the outer application head intact: full normalization would
    // also unfold that head (`listMem`) into a `Match`/`If` and destroy
    // the match. Rewriting with equations derived from facts is sound.
    let mut rewritten_goals: Vec<Prop> = Vec::new();
    {
        let mut rules = Vec::new();
        let mut fresh = 0u32;
        for fact in facts {
            collect_eq_rules(ctx, fact, &mut rules, &mut fresh);
        }
        if !rules.is_empty() {
            if let PropKind::Rel { op, lhs, rhs } = &goal.kind {
                if let Term::App { func, args } = lhs {
                    let mut current_args = args.clone();
                    for _ in 0..2 {
                        let mut changed = false;
                        for arg in current_args.iter_mut() {
                            let mut next = arg.clone();
                            for _ in 0..2 {
                                match rewrite_once(ctx, &next, &rules, 0) {
                                    Some(n) => {
                                        next = reduce_term(&n, 0);
                                    }
                                    None => break,
                                }
                            }
                            if next != *arg {
                                *arg = next;
                                changed = true;
                            }
                        }
                        if !changed {
                            break;
                        }
                        rewritten_goals.push(Prop {
                            kind: PropKind::Rel {
                                op: *op,
                                lhs: Term::App {
                                    func: func.clone(),
                                    args: current_args.clone(),
                                },
                                rhs: rhs.clone(),
                            },
                            span: goal.span,
                        });
                    }
                }
            }
            // Full normalization as a last-resort variant (both sides of a
            // fact match may normalize to the same irreducible form).
            let rewritten = reduce_rel_terms(ctx, &rewrite_rel_terms(ctx, goal, &rules));
            if !prop_eq_ignore_span(&rewritten, goal)
                && !rewritten_goals
                    .iter()
                    .any(|g| prop_eq_ignore_span(g, &rewritten))
            {
                rewritten_goals.push(rewritten);
            }
        }
    }
    if lemma_scan(ctx, types, facts, goal, &goal_head, depth, lemma_trace) {
        return true;
    }
    for rg in &rewritten_goals {
        if lemma_trace {
            eprintln!("[lemma] rewritten goal={}", brief_prop(rg));
        }
        if lemma_scan(ctx, types, facts, rg, &goal_head, depth, lemma_trace) {
            return true;
        }
    }
    false
}
/// One pass of [`lemma_application`]'s fact scan, for a single goal shape.
fn lemma_scan(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    goal_head: &Option<String>,
    depth: usize,
    lemma_trace: bool,
) -> bool {
    for fact in facts.iter().rev() {
        if let Some(head) = &goal_head {
            if let Some(fact_head) = peeled_conclusion_head(fact) {
                if &fact_head != head
                    && fact_head.rsplit('.').next() != head.rsplit('.').next()
                {
                    continue;
                }
            }
        }
        // A binder-free implication fact (`P → Q`, the shape an ADT induction
        // hypothesis takes once the outer `∀` has been peeled) applies
        // directly when its conclusion matches the goal — the hypothesis's
        // free variable is instantiated by the match.
        if let PropKind::Implies(premise, conclusion) = &fact.kind {
            let mut vars = BTreeSet::new();
            collect_prop_vars(fact, &mut vars);
            let mut subst = BTreeMap::new();
            if !match_fact_prop(ctx, conclusion, goal, &vars, &mut subst) {
                if lemma_trace {
                    eprintln!(
                        "[lemma] implies-fact no match: {} vs goal {}",
                        brief_prop(conclusion),
                        brief_prop(goal)
                    );
                }
                continue;
            }
            if lemma_trace {
                eprintln!(
                    "[lemma] implies-fact MATCH: {} premises={}",
                    brief_prop(conclusion),
                    brief_prop(premise)
                );
            }
            let premise = subst_prop_with(premise, &subst);
            let mut conjuncts = Vec::new();
            fn flatten(prop: &Prop, out: &mut Vec<Prop>) {
                match &prop.kind {
                    PropKind::And(left, right) => {
                        flatten(left, out);
                        flatten(right, out);
                    }
                    _ => out.push(prop.clone()),
                }
            }
            flatten(&premise, &mut conjuncts);
            let mut fuel = 64usize;
            let mut all_ok = true;
            for conjunct in &conjuncts {
                if !inst_prove(ctx, types, facts, conjunct, depth + 1, &mut fuel)
                    && !lemma_application(ctx, types, facts, conjunct, depth + 1)
                {
                    if lemma_trace {
                        eprintln!("[lemma] conjunct FAIL: {}", brief_prop(conjunct));
                    }
                    all_ok = false;
                    break;
                }
            }
            if all_ok {
                return true;
            }
            continue;
        }
        if !matches!(fact.kind, PropKind::Forall { .. }) {
            continue;
        }
        let mut fuel = 32usize;
        if match_fact_instantiation(ctx, types, facts, goal, fact, depth, &mut fuel) {
            return true;
        }
    }
    false
}

/// Propositional equality with a shape bridge: `f<a>` written angle-bracket
/// stays a `Companion` when `f` is a generic function parameter, while
/// term-level rewrites (case splits, definitions) produce the equation
/// `f(a) = True`. The two denote the same proposition, so a fact of either
/// shape closes a goal of the other.
///
/// The bridge only applies to *post-less* functions. A function with a
/// contract gets a `Companion<args> → post` fact at each call, so its
/// companion means "the call returned (and the post holds)", not the raw
/// Boolean equation (`alwaysFalse<n>` with post `$ = False` must not match
/// `alwaysFalse(n) = True` — see prover-companion-bool-bridge-fail).
fn prop_eq_with_companion(facts: &[Prop], fact: &Prop, goal: &Prop) -> bool {
    if prop_eq_ignore_span(fact, goal) {
        return true;
    }
    let companion_vs_rel = |name: &str, args: &[Term], lhs: &Term, rhs: &Term| {
        let Term::App {
            func,
            args: app_args,
        } = lhs
        else {
            return false;
        };
        let Term::Var(func) = func.as_ref() else {
            return false;
        };
        matches!(rhs, Term::Bool(true))
            && func.rsplit('.').next().unwrap_or(func) == name.rsplit('.').next().unwrap_or(name)
            && app_args.len() == args.len()
            && app_args
                .iter()
                .zip(args.iter())
                .all(|(left, right)| prop_eq_term(left, right))
    };
    // A companion with a contract implication in view is not the raw
    // Boolean equation; do not bridge it.
    let contracted = |name: &str| {
        facts.iter().any(|probe| {
            if let PropKind::Implies(antecedent, _) = &probe.kind {
                if let PropKind::Companion {
                    name: antecedent_name,
                    ..
                } = &antecedent.kind
                {
                    return antecedent_name.rsplit('.').next()
                        == name.rsplit('.').next();
                }
            }
            false
        })
    };
    match (&goal.kind, &fact.kind) {
        (PropKind::Companion { name, args, .. }, PropKind::Rel {
            op: RelOp::Eq,
            lhs,
            rhs,
        }) => {
            !contracted(name) && companion_vs_rel(name, args, lhs, rhs)
        }
        (PropKind::Rel {
            op: RelOp::Eq,
            lhs,
            rhs,
        }, PropKind::Companion { name, args, .. }) => {
            !contracted(name) && companion_vs_rel(name, args, lhs, rhs)
        }
        _ => false,
    }
}

fn prop_eq_term(left: &Term, right: &Term) -> bool {
    left == right
}

    if facts.iter().any(|fact| prop_eq_with_companion(facts.as_slice(), fact, &goal)) {
        return true;
    }
    // Ex falso from a fact that is a definitional falsehood (e.g. an assumed
    // `Succ(q) = Zero`, or `True = False`). Distinct constructors are
    // disjoint in this ADT language, so such a premise proves anything.
    if facts.iter().any(is_false_equation) {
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
    if facts.iter().any(|fact| prop_eq_with_companion(facts.as_slice(), fact, &goal)) {
        return true;
    }
    // Direct lemma application (see `lemma_application`): the goal may match
    // the conclusion of an induction hypothesis or a helper theorem, atomic
    // goals of `Companion` shape never reach `structural_prove`'s Implies arm,
    // so this entry is their only route to modus ponens.
    if depth < 16 {
        if let Some(types_ref) = types {
            if lemma_application(ctx, types_ref, &facts, &goal, 0) {
                if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
                    eprintln!("[prover2] lemma application proved");
                }
                return true;
            }
        }
    }
    // Re-check for a definitional falsehood after substituting variable
    // equalities: `a = True` plus `a = False` becomes `True = False`.
    if std::env::var_os("SUBL_NO_POST_EXFALSO").is_none() && facts.iter().any(is_false_equation) {
        return true;
    }
    if shallow_prove(&facts, &goal) {
        return true;
    }
    if matches!(goal.kind, PropKind::False) {
        if bool_contradiction(&facts) {
            return true;
        }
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
    if definitional_prove(ctx, types, &facts, &goal) {
        if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
            eprintln!("[prover2] definitional proved");
        }
        return true;
    }
    if congruence_prove(ctx, types, &facts, &goal, self_term, nat_ty, depth) {
        if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
            eprintln!("[prover2] congruence proved");
        }
        return true;
    }
    let default_types;
    // The type-less entry points (`prove()`, reached e.g. via `linarith_prove`)
    // carry no table, but the facts/goals still hold `TypeId`s of the lowering
    // table. The default table shares the prim prefix (Nat..Nothing), so those
    // ids keep working; anything beyond the prefix is dangling and resolves to
    // `Any` via `TypeTable::get`, which disables the rule instead of panicking.
    let theory_types = match types {
        Some(types) => types,
        None => {
            default_types = TypeTable::default();
            &default_types
        }
    };
    if prove_theory(ctx, theory_types, &facts, &goal, self_term, nat_ty) {
        if std::env::var_os("SUBL_PROOF_TRACE").is_some() {
            eprintln!("[prover2] theory proved");
        }
        return true;
    }

    let mut facts = rewrite_companion_results(&facts);
    let strategy = ctx.current_strategy();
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
    let all_facts: &[Prop] = &facts;
    let relevant_idx = select_relevant_indices(all_facts, &goal);
    let facts_owned: Vec<Prop> = relevant_idx.iter().map(|&i| all_facts[i].clone()).collect();
    let facts: &[Prop] = &facts_owned;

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
        for fact in facts {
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
        for fact in all_facts {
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

    let deadline = ctx.active_budget().deadline();
    let proved = match strategy {
        Strategy::Forward => {
            engines::forward_engine(
                &all_fact_clauses,
                &goal_clauses,
                engines::Limits::forward().with_deadline(deadline),
                &mut fresh,
            )
            .proved
        }
        Strategy::Backward => {
            engines::backward_engine_with_clauses(
                theory_types,
                all_facts,
                &all_fact_clauses,
                &goal,
                self_term,
                nat_ty,
                engines::Limits::backward().with_deadline(deadline),
                &mut fresh,
            )
            .proved
        }
        Strategy::Resolution => {
            engines::resolution_engine(
                &fact_clauses,
                &goal_clauses,
                engines::Limits::resolution().with_deadline(deadline),
                &mut fresh,
            )
            .proved
        }
        Strategy::Auto => {
            let forward = engines::forward_engine(
                &all_fact_clauses,
                &goal_clauses,
                engines::Limits::auto_forward().with_deadline(deadline),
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
                all_facts,
                &all_fact_clauses,
                &goal,
                self_term,
                nat_ty,
                engines::Limits::auto_backward().with_deadline(deadline),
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
                engines::Limits::resolution().with_deadline(deadline),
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

/// Instantiate the classical excluded-middle schema `∀@P. P ∨ ¬P` at the goal.
///
/// This is a *schema* rule: it only fires when the context contains a
/// `ForallProp` fact whose body is `P ∨ ¬P`, and the goal is `G ∨ ¬G`. It
/// does not quantify over all semantic propositions, so it stays at the same
/// consistency level as the axiom schema.
fn lem_schema_proves(facts: &[Prop], goal: &Prop) -> bool {
    let PropKind::Or(left, right) = &goal.kind else {
        return false;
    };
    let complementary = |a: &Prop, b: &Prop| match &b.kind {
        PropKind::Not(inner) => prop_eq_ignore_span(a, inner),
        _ => false,
    };
    if !complementary(left, right) && !complementary(right, left) {
        return false;
    }
    facts.iter().any(|fact| match &fact.kind {
        PropKind::ForallProp { name, body } => schema_is_lem(body, name),
        _ => false,
    })
}

/// Restricted syntactic instantiation of a `∀@P` schema against the goal.
///
/// This is the generalisation of the LEM rule: walk the schema body and the
/// goal together, treating the schema's predicate variable as a second-order
/// pattern (`P(x)` matches a goal proposition) and the schema's free term
/// variables as first-order patterns. Type premises (`(x : T) →`) are assumed
/// and later checked against the fact set. If the walk succeeds, the goal is an
/// instance of the schema axiom and is proved.
fn schema_instance_proves(facts: &[Prop], goal: &Prop) -> bool {
    for fact in facts {
        let PropKind::ForallProp { name, body } = &fact.kind else {
            continue;
        };
        let mut preds = BTreeSet::new();
        preds.insert(name.clone());
        let mut matched = SchemaMatch::default();
        if !match_schema(body, goal, &preds, &mut matched) {
            continue;
        }
        let type_ok = matched.type_premises.iter().all(|premise| {
            let instantiated = subst_prop_with(premise, &matched.terms);
            facts
                .iter()
                .any(|fact| prop_eq_ignore_span(fact, &instantiated))
        });
        if type_ok {
            return true;
        }
    }
    false
}

#[derive(Default)]
struct SchemaMatch {
    terms: BTreeMap<String, Term>,
    preds: BTreeMap<String, (Option<Term>, Prop)>,
    type_premises: Vec<Prop>,
}

fn match_schema(schema: &Prop, goal: &Prop, preds: &BTreeSet<String>, m: &mut SchemaMatch) -> bool {
    match &schema.kind {
        PropKind::Forall { name, body, .. } => {
            if let PropKind::Forall {
                name: goal_name,
                body: goal_body,
                ..
            } = &goal.kind
            {
                m.terms.insert(name.clone(), Term::Var(goal_name.clone()));
                match_schema(body, goal_body, preds, m)
            } else {
                // Open binder (e.g. the `∀ a.` of Separation): leave `name`
                // unbound and let term unification instantiate it from the goal.
                match_schema(body, goal, preds, m)
            }
        }
        PropKind::Exists { name, body, .. } => {
            let PropKind::Exists {
                name: goal_name,
                body: goal_body,
                ..
            } = &goal.kind
            else {
                return false;
            };
            m.terms.insert(name.clone(), Term::Var(goal_name.clone()));
            match_schema(body, goal_body, preds, m)
        }
        PropKind::Implies(premise, rest) => {
            if let PropKind::TypeOf {
                term: Term::Var(v), ..
            } = &premise.kind
            {
                if !m.terms.contains_key(v) {
                    m.type_premises.push((**premise).clone());
                    return match_schema(rest, goal, preds, m);
                }
            }
            let PropKind::Implies(goal_premise, goal_rest) = &goal.kind else {
                return false;
            };
            match_schema(premise, goal_premise, preds, m) && match_schema(rest, goal_rest, preds, m)
        }
        PropKind::And(left, right) => {
            let PropKind::And(goal_left, goal_right) = &goal.kind else {
                return false;
            };
            match_schema(left, goal_left, preds, m) && match_schema(right, goal_right, preds, m)
        }
        PropKind::Or(left, right) => {
            let PropKind::Or(goal_left, goal_right) = &goal.kind else {
                return false;
            };
            match_schema(left, goal_left, preds, m) && match_schema(right, goal_right, preds, m)
        }
        PropKind::Iff(left, right) => {
            let PropKind::Iff(goal_left, goal_right) = &goal.kind else {
                return false;
            };
            match_schema(left, goal_left, preds, m) && match_schema(right, goal_right, preds, m)
        }
        PropKind::Not(inner) => {
            let PropKind::Not(goal_inner) = &goal.kind else {
                return false;
            };
            match_schema(inner, goal_inner, preds, m)
        }
        PropKind::Rel { op, lhs, rhs } => {
            let PropKind::Rel {
                op: goal_op,
                lhs: goal_lhs,
                rhs: goal_rhs,
            } = &goal.kind
            else {
                return false;
            };
            op == goal_op
                && unify_schema_term(lhs, goal_lhs, m)
                && unify_schema_term(rhs, goal_rhs, m)
        }
        PropKind::TypeOf { term, ty } => {
            let PropKind::TypeOf {
                term: goal_term,
                ty: goal_ty,
            } = &goal.kind
            else {
                return false;
            };
            ty == goal_ty && unify_schema_term(term, goal_term, m)
        }
        PropKind::Custom { name, args } | PropKind::Companion { name, args, .. } => {
            if preds.contains(name) {
                return record_schema_pred(name, args, goal, m);
            }
            match &goal.kind {
                PropKind::Custom {
                    name: goal_name,
                    args: goal_args,
                }
                | PropKind::Companion {
                    name: goal_name,
                    args: goal_args,
                    ..
                } => {
                    goal_name == name
                        && args.len() == goal_args.len()
                        && args
                            .iter()
                            .zip(goal_args.iter())
                            .all(|(left, right)| unify_schema_term(left, right, m))
                }
                _ => false,
            }
        }
        PropKind::Atom(name) => {
            if preds.contains(name) {
                return record_schema_pred(name, &[], goal, m);
            }
            matches!(&goal.kind, PropKind::Atom(goal_name) if goal_name == name)
        }
        PropKind::True => matches!(goal.kind, PropKind::True),
        PropKind::False => matches!(goal.kind, PropKind::False),
        PropKind::ForallProp { .. } | PropKind::ExistsProp { .. } => false,
    }
}

fn record_schema_pred(name: &str, args: &[Term], goal: &Prop, m: &mut SchemaMatch) -> bool {
    let arg = match args {
        [] => None,
        [arg] => Some(subst_term_with(arg, &m.terms)),
        _ => return false,
    };
    if let Some((old_arg, old_body)) = m.preds.get(name) {
        let mut map = BTreeMap::new();
        if let (Some(Term::Var(v)), Some(new)) = (old_arg, &arg) {
            map.insert(v.clone(), new.clone());
        }
        let instantiated = subst_prop_with(old_body, &map);
        return prop_eq_ignore_span(&instantiated, goal);
    }
    m.preds.insert(name.to_string(), (arg, goal.clone()));
    true
}

fn unify_schema_term(schema: &Term, goal: &Term, m: &mut SchemaMatch) -> bool {
    match schema {
        Term::Var(name) => {
            if let Some(bound) = m.terms.get(name) {
                return bound == goal;
            }
            m.terms.insert(name.clone(), goal.clone());
            true
        }
        Term::SelfValue => matches!(goal, Term::SelfValue),
        Term::Nat(left) => matches!(goal, Term::Nat(right) if left == right),
        Term::Rat(ln, ld) => matches!(goal, Term::Rat(gn, gd) if ln == gn && ld == gd),
        Term::Str(left) => matches!(goal, Term::Str(right) if left == right),
        Term::Bool(left) => matches!(goal, Term::Bool(right) if left == right),
        Term::Null => matches!(goal, Term::Null),
        Term::Add(left, right) => match goal {
            Term::Add(gl, gr) => unify_schema_term(left, gl, m) && unify_schema_term(right, gr, m),
            _ => false,
        },
        Term::Sub(left, right) => match goal {
            Term::Sub(gl, gr) => unify_schema_term(left, gl, m) && unify_schema_term(right, gr, m),
            _ => false,
        },
        Term::Mul(left, right) => match goal {
            Term::Mul(gl, gr) => unify_schema_term(left, gl, m) && unify_schema_term(right, gr, m),
            _ => false,
        },
        Term::Div(left, right) => match goal {
            Term::Div(gl, gr) => unify_schema_term(left, gl, m) && unify_schema_term(right, gr, m),
            _ => false,
        },
        Term::Cmp { op, lhs, rhs } => match goal {
            Term::Cmp {
                op: goal_op,
                lhs: goal_lhs,
                rhs: goal_rhs,
            } => {
                op == goal_op
                    && unify_schema_term(lhs, goal_lhs, m)
                    && unify_schema_term(rhs, goal_rhs, m)
            }
            _ => false,
        },
        Term::App { func, args } => match goal {
            Term::App {
                func: goal_func,
                args: goal_args,
            } => {
                unify_schema_term(func, goal_func, m)
                    && args.len() == goal_args.len()
                    && args
                        .iter()
                        .zip(goal_args.iter())
                        .all(|(left, right)| unify_schema_term(left, right, m))
            }
            _ => false,
        },
        Term::Field { receiver, name } => match goal {
            Term::Field {
                receiver: goal_receiver,
                name: goal_name,
            } => name == goal_name && unify_schema_term(receiver, goal_receiver, m),
            _ => false,
        },
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => match goal {
            Term::If {
                cond: goal_cond,
                then_branch: goal_then,
                else_branch: goal_else,
            } => {
                unify_schema_term(cond, goal_cond, m)
                    && unify_schema_term(then_branch, goal_then, m)
                    && unify_schema_term(else_branch, goal_else, m)
            }
            _ => false,
        },
        Term::Lambda { body, .. } => match goal {
            Term::Lambda {
                body: goal_body, ..
            } => unify_schema_term(body, goal_body, m),
            _ => false,
        },
        Term::Match { scrutinee, arms } => match goal {
            Term::Match {
                scrutinee: goal_scrutinee,
                arms: goal_arms,
            } => {
                unify_schema_term(scrutinee, goal_scrutinee, m)
                    && arms.len() == goal_arms.len()
                    && arms.iter().zip(goal_arms.iter()).all(|(left, right)| {
                        left.pattern == right.pattern
                            && match (&left.guard, &right.guard) {
                                (None, None) => true,
                                (Some(l), Some(r)) => unify_schema_term(l, r, m),
                                _ => false,
                            }
                            && unify_schema_term(&left.body, &right.body, m)
                    })
            }
            _ => false,
        },
    }
}

fn schema_is_lem(body: &Prop, name: &str) -> bool {
    let PropKind::Or(left, right) = &body.kind else {
        return false;
    };
    let (pred, negated) = match &right.kind {
        PropKind::Not(inner) => (left.as_ref(), inner.as_ref()),
        _ => match &left.kind {
            PropKind::Not(inner) => (right.as_ref(), inner.as_ref()),
            _ => return false,
        },
    };
    is_bare_pred(pred, name) && prop_eq_ignore_span(pred, negated)
}

fn is_bare_pred(prop: &Prop, name: &str) -> bool {
    match &prop.kind {
        PropKind::Atom(atom) => atom == name,
        PropKind::Custom { name: custom, args } => custom == name && args.is_empty(),
        _ => false,
    }
}

/// Focused, typed, budgeted instantiation of `∀` facts.
///
/// This is an opt-in strategy (`#inst`), not part of `#auto`. It walks the goal
/// backwards, instantiating single-binder `∀` facts at typed candidate terms
/// (from the goal and from `TypeOf` facts) and eliminating `Iff`/`Implies`.
/// Fuel and depth are explicit, so a bad instantiation fails instead of hanging.
pub(crate) fn rewrite_prop_occurrence(
    prop: &Prop,
    from: &Term,
    to: &Term,
    occurrence: Option<u32>,
) -> Prop {
    match occurrence {
        None => rewrite_prop(prop, from, to),
        Some(target) => {
            let mut seen = 0usize;
            rewrite_prop_nth(prop, from, to, &mut seen, target as usize)
        }
    }
}

fn rewrite_prop_nth(prop: &Prop, from: &Term, to: &Term, seen: &mut usize, target: usize) -> Prop {
    let kind = match &prop.kind {
        PropKind::Rel { op, lhs, rhs } => PropKind::Rel {
            op: *op,
            lhs: rewrite_term_nth(lhs, from, to, seen, target),
            rhs: rewrite_term_nth(rhs, from, to, seen, target),
        },
        PropKind::TypeOf { term, ty } => PropKind::TypeOf {
            term: rewrite_term_nth(term, from, to, seen, target),
            ty: *ty,
        },
        PropKind::And(left, right) => PropKind::And(
            Box::new(rewrite_prop_nth(left, from, to, seen, target)),
            Box::new(rewrite_prop_nth(right, from, to, seen, target)),
        ),
        PropKind::Or(left, right) => PropKind::Or(
            Box::new(rewrite_prop_nth(left, from, to, seen, target)),
            Box::new(rewrite_prop_nth(right, from, to, seen, target)),
        ),
        PropKind::Implies(left, right) => PropKind::Implies(
            Box::new(rewrite_prop_nth(left, from, to, seen, target)),
            Box::new(rewrite_prop_nth(right, from, to, seen, target)),
        ),
        PropKind::Iff(left, right) => PropKind::Iff(
            Box::new(rewrite_prop_nth(left, from, to, seen, target)),
            Box::new(rewrite_prop_nth(right, from, to, seen, target)),
        ),
        PropKind::Not(inner) => {
            PropKind::Not(Box::new(rewrite_prop_nth(inner, from, to, seen, target)))
        }
        PropKind::Forall { name, ty, body } => PropKind::Forall {
            name: name.clone(),
            ty: *ty,
            body: Box::new(rewrite_prop_nth(body, from, to, seen, target)),
        },
        PropKind::Exists { name, ty, body } => PropKind::Exists {
            name: name.clone(),
            ty: *ty,
            body: Box::new(rewrite_prop_nth(body, from, to, seen, target)),
        },
        PropKind::ForallProp { name, body } => PropKind::ForallProp {
            name: name.clone(),
            body: Box::new(rewrite_prop_nth(body, from, to, seen, target)),
        },
        PropKind::ExistsProp { name, body } => PropKind::ExistsProp {
            name: name.clone(),
            body: Box::new(rewrite_prop_nth(body, from, to, seen, target)),
        },
        PropKind::Custom { name, args } => PropKind::Custom {
            name: name.clone(),
            args: args
                .iter()
                .map(|arg| rewrite_term_nth(arg, from, to, seen, target))
                .collect(),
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
                .map(|arg| rewrite_term_nth(arg, from, to, seen, target))
                .collect(),
        },
        PropKind::Atom(_) | PropKind::True | PropKind::False => prop.kind.clone(),
    };
    Prop {
        kind,
        span: prop.span,
    }
}

fn rewrite_term_nth(term: &Term, from: &Term, to: &Term, seen: &mut usize, target: usize) -> Term {
    if term == from {
        *seen += 1;
        if *seen == target {
            return to.clone();
        }
        return term.clone();
    }
    match term {
        Term::Add(left, right) => Term::Add(
            Box::new(rewrite_term_nth(left, from, to, seen, target)),
            Box::new(rewrite_term_nth(right, from, to, seen, target)),
        ),
        Term::Sub(left, right) => Term::Sub(
            Box::new(rewrite_term_nth(left, from, to, seen, target)),
            Box::new(rewrite_term_nth(right, from, to, seen, target)),
        ),
        Term::Mul(left, right) => Term::Mul(
            Box::new(rewrite_term_nth(left, from, to, seen, target)),
            Box::new(rewrite_term_nth(right, from, to, seen, target)),
        ),
        Term::Div(left, right) => Term::Div(
            Box::new(rewrite_term_nth(left, from, to, seen, target)),
            Box::new(rewrite_term_nth(right, from, to, seen, target)),
        ),
        Term::Cmp { op, lhs, rhs } => Term::Cmp {
            op: *op,
            lhs: Box::new(rewrite_term_nth(lhs, from, to, seen, target)),
            rhs: Box::new(rewrite_term_nth(rhs, from, to, seen, target)),
        },
        Term::App { func, args } => Term::App {
            func: Box::new(rewrite_term_nth(func, from, to, seen, target)),
            args: args
                .iter()
                .map(|arg| rewrite_term_nth(arg, from, to, seen, target))
                .collect(),
        },
        Term::Field { receiver, name } => Term::Field {
            receiver: Box::new(rewrite_term_nth(receiver, from, to, seen, target)),
            name: name.clone(),
        },
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => Term::If {
            cond: Box::new(rewrite_term_nth(cond, from, to, seen, target)),
            then_branch: Box::new(rewrite_term_nth(then_branch, from, to, seen, target)),
            else_branch: Box::new(rewrite_term_nth(else_branch, from, to, seen, target)),
        },
        Term::Lambda { params, body } => Term::Lambda {
            params: params.clone(),
            body: Box::new(rewrite_term_nth(body, from, to, seen, target)),
        },
        Term::Match { scrutinee, arms } => Term::Match {
            scrutinee: Box::new(rewrite_term_nth(scrutinee, from, to, seen, target)),
            arms: arms
                .iter()
                .map(|arm| subl_ir::MatchArm {
                    pattern: arm.pattern.clone(),
                    guard: arm
                        .guard
                        .as_ref()
                        .map(|guard| rewrite_term_nth(guard, from, to, seen, target)),
                    body: rewrite_term_nth(&arm.body, from, to, seen, target),
                })
                .collect(),
        },
        _ => term.clone(),
    }
}
pub(crate) fn rewrite_prop(prop: &Prop, from: &Term, to: &Term) -> Prop {
    let kind = match &prop.kind {
        PropKind::Rel { op, lhs, rhs } => PropKind::Rel {
            op: *op,
            lhs: rewrite_term(lhs, from, to),
            rhs: rewrite_term(rhs, from, to),
        },
        PropKind::TypeOf { term, ty } => PropKind::TypeOf {
            term: rewrite_term(term, from, to),
            ty: *ty,
        },
        PropKind::And(left, right) => PropKind::And(
            Box::new(rewrite_prop(left, from, to)),
            Box::new(rewrite_prop(right, from, to)),
        ),
        PropKind::Or(left, right) => PropKind::Or(
            Box::new(rewrite_prop(left, from, to)),
            Box::new(rewrite_prop(right, from, to)),
        ),
        PropKind::Implies(left, right) => PropKind::Implies(
            Box::new(rewrite_prop(left, from, to)),
            Box::new(rewrite_prop(right, from, to)),
        ),
        PropKind::Iff(left, right) => PropKind::Iff(
            Box::new(rewrite_prop(left, from, to)),
            Box::new(rewrite_prop(right, from, to)),
        ),
        PropKind::Not(inner) => PropKind::Not(Box::new(rewrite_prop(inner, from, to))),
        PropKind::Forall { name, ty, body } => PropKind::Forall {
            name: name.clone(),
            ty: *ty,
            body: Box::new(rewrite_prop(body, from, to)),
        },
        PropKind::Exists { name, ty, body } => PropKind::Exists {
            name: name.clone(),
            ty: *ty,
            body: Box::new(rewrite_prop(body, from, to)),
        },
        PropKind::ForallProp { name, body } => PropKind::ForallProp {
            name: name.clone(),
            body: Box::new(rewrite_prop(body, from, to)),
        },
        PropKind::ExistsProp { name, body } => PropKind::ExistsProp {
            name: name.clone(),
            body: Box::new(rewrite_prop(body, from, to)),
        },
        PropKind::Custom { name, args } => PropKind::Custom {
            name: name.clone(),
            args: args.iter().map(|arg| rewrite_term(arg, from, to)).collect(),
        },
        PropKind::Companion {
            name,
            type_args,
            args,
        } => PropKind::Companion {
            name: name.clone(),
            type_args: type_args.clone(),
            args: args.iter().map(|arg| rewrite_term(arg, from, to)).collect(),
        },
        PropKind::Atom(_) | PropKind::True | PropKind::False => prop.kind.clone(),
    };
    Prop {
        kind,
        span: prop.span,
    }
}

fn rewrite_term(term: &Term, from: &Term, to: &Term) -> Term {
    if term == from {
        return to.clone();
    }
    match term {
        Term::Add(left, right) => Term::Add(
            Box::new(rewrite_term(left, from, to)),
            Box::new(rewrite_term(right, from, to)),
        ),
        Term::Sub(left, right) => Term::Sub(
            Box::new(rewrite_term(left, from, to)),
            Box::new(rewrite_term(right, from, to)),
        ),
        Term::Mul(left, right) => Term::Mul(
            Box::new(rewrite_term(left, from, to)),
            Box::new(rewrite_term(right, from, to)),
        ),
        Term::Div(left, right) => Term::Div(
            Box::new(rewrite_term(left, from, to)),
            Box::new(rewrite_term(right, from, to)),
        ),
        Term::Cmp { op, lhs, rhs } => Term::Cmp {
            op: *op,
            lhs: Box::new(rewrite_term(lhs, from, to)),
            rhs: Box::new(rewrite_term(rhs, from, to)),
        },
        Term::App { func, args } => Term::App {
            func: Box::new(rewrite_term(func, from, to)),
            args: args.iter().map(|arg| rewrite_term(arg, from, to)).collect(),
        },
        Term::Field { receiver, name } => Term::Field {
            receiver: Box::new(rewrite_term(receiver, from, to)),
            name: name.clone(),
        },
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => Term::If {
            cond: Box::new(rewrite_term(cond, from, to)),
            then_branch: Box::new(rewrite_term(then_branch, from, to)),
            else_branch: Box::new(rewrite_term(else_branch, from, to)),
        },
        Term::Lambda { params, body } => Term::Lambda {
            params: params.clone(),
            body: Box::new(rewrite_term(body, from, to)),
        },
        Term::Match { scrutinee, arms } => Term::Match {
            scrutinee: Box::new(rewrite_term(scrutinee, from, to)),
            arms: arms
                .iter()
                .map(|arm| subl_ir::MatchArm {
                    pattern: arm.pattern.clone(),
                    guard: arm
                        .guard
                        .as_ref()
                        .map(|guard| rewrite_term(guard, from, to)),
                    body: rewrite_term(&arm.body, from, to),
                })
                .collect(),
        },
        _ => term.clone(),
    }
}
pub fn instantiate_prove(types: &TypeTable, facts: &[Prop], goal: &Prop, nat_ty: TypeId) -> bool {
    instantiate_prove_budgeted(types, facts, goal, nat_ty, 128)
}
pub fn instantiate_prove_budgeted(
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    nat_ty: TypeId,
    fuel: usize,
) -> bool {
    let ctx = compat_ctx(Strategy::Auto, Some(types), facts, goal, None, nat_ty);
    instantiate_prove_budgeted_ctx(&ctx, types, facts, goal, nat_ty, fuel)
}

pub fn instantiate_prove_budgeted_ctx(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    _nat_ty: TypeId,
    fuel: usize,
) -> bool {
    // Split top-level conjunctions into separate facts. Function fronts and
    // hypothesis bundles are often a single `And` tree; a quantified fact
    // nested inside it (e.g. an induction hypothesis) is otherwise invisible
    // to `match_fact_instantiation`.
    fn split(prop: &Prop, out: &mut Vec<Prop>) {
        if let PropKind::And(left, right) = &prop.kind {
            split(left, out);
            split(right, out);
        } else {
            out.push(prop.clone());
        }
    }
    let mut flat = Vec::new();
    for fact in facts {
        split(fact, &mut flat);
    }
    // Bool reflection (additive): also expose `⟦t⟧` for every `(t = True)` /
    // `(t = False)` fact, so a goal like `x ≠ 0` can use the fact
    // `(x != 0) = True`. The original facts stay in place.
    let mut reflected = Vec::new();
    for fact in &flat {
        if let Some(prop) = reflect_bool_equality(fact) {
            reflected.push(prop);
        }
        // Canonical negation copies: `a ≠ b` also as `¬(a = b)`.
        if let PropKind::Rel {
            op: RelOp::Ne,
            lhs,
            rhs,
        } = &fact.kind
        {
            reflected.push(Prop {
                kind: PropKind::Not(Box::new(Prop {
                    kind: PropKind::Rel {
                        op: RelOp::Eq,
                        lhs: lhs.clone(),
                        rhs: rhs.clone(),
                    },
                    span: fact.span,
                })),
                span: fact.span,
            });
        }
    }
    flat.extend(reflected);

    let mut fuel = fuel;
    inst_prove(ctx, types, &flat, goal, 0, &mut fuel)
}

fn inst_prove(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    depth: usize,
    fuel: &mut usize,
) -> bool {
    if ctx.wall_budget_expired() {
        return false;
    }
    if depth > 24 || *fuel == 0 || ctx.budget_expired() {
        return false;
    }
    *fuel -= 1;
    if matches!(goal.kind, PropKind::True) {
        return true;
    }
    // Canonical negation form: `a ≠ b` is proved as `¬(a = b)`. One direction
    // only, so the two shapes cannot ping-pong.
    if let PropKind::Rel {
        op: RelOp::Ne,
        lhs,
        rhs,
    } = &goal.kind
    {
        let negated = Prop {
            kind: PropKind::Not(Box::new(Prop {
                kind: PropKind::Rel {
                    op: RelOp::Eq,
                    lhs: lhs.clone(),
                    rhs: rhs.clone(),
                },
                span: goal.span,
            })),
            span: goal.span,
        };
        return inst_prove(ctx, types, facts, &negated, depth + 1, fuel);
    }
    // Ex falso via linear arithmetic: `1 + len(t) = 0` over `Nat` is
    // unsatisfiable, so any goal follows. Syntactically guarded so the
    // decision procedure stays off the common path.
    if goal_is_false_like(goal)
        && facts_have_arithmetic(facts)
        && facts_linear_absurd(ctx, types, facts)
    {
        return true;
    }
    // Contradiction (ex falso): a fact and its negation in the context prove
    // any goal. This covers `p = True` together with `p = False`, and `p`
    // together with `¬p`. Terms are compared after δ-unfolding so that e.g.
    // `x ∈ myZero()` contradicts `x ∈ myEmpty() = False`.
    let delta_norm = |mut term: Term| -> Term {
        for _ in 0..4 {
            match unfold_def(ctx.defs, &term) {
                Some(next) => term = next,
                None => break,
            }
        }
        term
    };
    for fact in facts {
        match &fact.kind {
            PropKind::Rel {
                op: RelOp::Eq,
                lhs,
                rhs: Term::Bool(true),
            } => {
                let lhs = delta_norm(lhs.clone());
                // `e = True` where `e` reduces to `false` is a contradiction
                // outright: e.g. `listIsEmpty(Cons(a, t)) = True` unfolds to
                // `False = True`.
                if matches!(reduce_term(&lhs, 0), Term::Bool(false)) {
                    return true;
                }
                if facts.iter().any(|other| {
                    matches!(
                        &other.kind,
                        PropKind::Rel {
                            op: RelOp::Eq,
                            lhs: other_lhs,
                            rhs: Term::Bool(false),
                        } if delta_norm(other_lhs.clone()) == lhs
                    )
                }) {
                    return true;
                }
            }
            PropKind::Not(inner) => {
                if facts.iter().any(|other| prop_eq_ignore_span(other, inner)) {
                    return true;
                }
            }
            _ => {}
        }
    }
    if let PropKind::Rel {
        op: RelOp::Eq,
        lhs,
        rhs,
    } = &goal.kind
    {
        if lhs == rhs {
            return true;
        }
    }
    if facts.iter().any(|fact| prop_eq_ignore_span(fact, goal)) {
        return true;
    }
    // Bool reflection: `(e = True)` means `⟦e⟧` (comparisons, conditionals,
    // literals). Tried as an extra path — the original shape is untouched, so
    // already-provable goals keep their proof.
    if let Some(reflected) = reflect_bool_equality(goal) {
        if inst_prove(ctx, types, facts, &reflected, depth + 1, fuel) {
            return true;
        }
    }
    match &goal.kind {
        PropKind::And(left, right) => {
            inst_prove(ctx, types, facts, left, depth + 1, fuel)
                && inst_prove(ctx, types, facts, right, depth + 1, fuel)
        }
        PropKind::Or(left, right) => {
            if inst_prove(ctx, types, facts, left, depth + 1, fuel)
                || inst_prove(ctx, types, facts, right, depth + 1, fuel)
            {
                return true;
            }
            // A disjunction may also be the conclusion of a quantified fact
            // (e.g. pair elimination `x ∈ {a,b} → x = a ∨ x = b`). Try the
            // sound fact-instantiation path before giving up.
            for fact in facts {
                if matches!(fact.kind, PropKind::Forall { .. })
                    && match_fact_instantiation(ctx, types, facts, goal, fact, depth, fuel)
                {
                    return true;
                }
                if let PropKind::Implies(premise, conclusion) = &fact.kind {
                    if prop_eq_ignore_span(conclusion, goal)
                        && inst_prove(ctx, types, facts, premise, depth + 1, fuel)
                    {
                        return true;
                    }
                }
            }
            false
        }
        PropKind::Implies(premise, conclusion) => {
            let mut local = facts.to_vec();
            local.push((**premise).clone());
            // If the assumed premise is `p = True` and its negation is
            // derivable from the same context, the context is inconsistent and
            // any conclusion follows (ex falso). This handles vacuous base
            // cases such as `k ∈ 0 → …`.
            if let PropKind::Rel {
                op: RelOp::Eq,
                lhs,
                rhs: Term::Bool(true),
            } = &premise.kind
            {
                let neg = Prop {
                    kind: PropKind::Rel {
                        op: RelOp::Eq,
                        lhs: lhs.clone(),
                        rhs: Term::Bool(false),
                    },
                    span: premise.span,
                };
                let mut neg_fuel = 128usize;
                if inst_prove(ctx, types, &local, &neg, depth + 1, &mut neg_fuel) {
                    return true;
                }
            }
            inst_prove(ctx, types, &local, conclusion, depth + 1, fuel)
        }
        PropKind::Iff(left, right) => {
            let forward = Prop {
                kind: PropKind::Implies(left.clone(), right.clone()),
                span: goal.span,
            };
            let backward = Prop {
                kind: PropKind::Implies(right.clone(), left.clone()),
                span: goal.span,
            };
            inst_prove(ctx, types, facts, &forward, depth + 1, fuel)
                && inst_prove(ctx, types, facts, &backward, depth + 1, fuel)
        }
        PropKind::Forall { name, ty, body } => {
            let (domain, _) = quantified_domain(body, name).unwrap_or((*ty, body.as_ref()));
            let fresh = ctx.fresh_quantifier();
            let mut map = BTreeMap::new();
            map.insert(name.clone(), Term::Var(fresh.clone()));
            let fresh_body = subst_prop_with(body, &map);
            if std::env::var_os("SUBL_INST_TRACE").is_some() {
                eprintln!(
                    "[inst-forall-goal] name={} domain={:?} body={:?}",
                    name, domain, fresh_body.kind
                );
            }
            let mut local = facts.to_vec();
            local.push(Prop {
                kind: PropKind::TypeOf {
                    term: Term::Var(fresh),
                    ty: domain,
                },
                span: goal.span,
            });
            inst_prove(ctx, types, &local, &fresh_body, depth + 1, fuel)
        }
        // A negated goal can be discharged by an implication fact whose
        // conclusion is exactly that negation (e.g. the compiler-generated
        // `f(x) = True → x ≠ 0`). Each premise is proved.
        PropKind::Not(_) => {
            // A fact may state the negation either as `¬(a = b)` or as `a ≠ b`;
            // accept both when matching the conclusion.
            let ne_form = if let PropKind::Not(inner) = &goal.kind {
                if let PropKind::Rel {
                    op: RelOp::Eq,
                    lhs,
                    rhs,
                } = &inner.kind
                {
                    Some(Prop {
                        kind: PropKind::Rel {
                            op: RelOp::Ne,
                            lhs: lhs.clone(),
                            rhs: rhs.clone(),
                        },
                        span: goal.span,
                    })
                } else {
                    None
                }
            } else {
                None
            };
            for fact in facts {
                if matches!(fact.kind, PropKind::Forall { .. }) {
                    // Cheap shape guard: only facts whose conclusion is a
                    // negation/≠ can discharge a negated goal. Without it every
                    // `¬` goal instantiates every quantified fact.
                    let conclusion = peel_fact_conclusion(fact);
                    let shape_ok = matches!(conclusion.kind, PropKind::Not(_))
                        || matches!(conclusion.kind, PropKind::Rel { op: RelOp::Ne, .. });
                    if !shape_ok {
                        continue;
                    }
                    if match_fact_instantiation(ctx, types, facts, goal, fact, depth, fuel) {
                        return true;
                    }
                    if let Some(ne) = &ne_form {
                        if match_fact_instantiation(ctx, types, facts, ne, fact, depth, fuel) {
                            return true;
                        }
                    }
                }
                if let PropKind::Implies(premise, conclusion) = &fact.kind {
                    let matches = prop_eq_ignore_span(conclusion, goal)
                        || ne_form
                            .as_ref()
                            .is_some_and(|ne| prop_eq_ignore_span(conclusion, ne));
                    if matches && inst_prove(ctx, types, facts, premise, depth + 1, fuel) {
                        return true;
                    }
                }
            }
            false
        }
        PropKind::TypeOf { .. } => prove_typeof_with_facts(ctx, types, facts, goal),
        PropKind::Exists { name, ty, body } => {
            // Existential goal: try witnesses drawn from the context. Sound
            // because each instance is fully proved.
            let (domain, _) = quantified_domain(body, name).unwrap_or((*ty, body.as_ref()));
            for term in inst_candidates(types, facts, goal, domain) {
                let mut map = BTreeMap::new();
                map.insert(name.clone(), term);
                let instance = subst_prop_with(body, &map);
                if inst_prove(ctx, types, facts, &instance, depth + 1, fuel) {
                    return true;
                }
            }
            false
        }
        _ => {
            for fact in facts {
                match &fact.kind {
                    PropKind::Implies(premise, conclusion)
                        if prop_eq_ignore_span(conclusion, goal) =>
                    {
                        if inst_prove(ctx, types, facts, premise, depth + 1, fuel) {
                            return true;
                        }
                    }
                    PropKind::Iff(left, right) => {
                        if prop_eq_ignore_span(left, goal)
                            && inst_prove(ctx, types, facts, right, depth + 1, fuel)
                        {
                            return true;
                        }
                        if prop_eq_ignore_span(right, goal)
                            && inst_prove(ctx, types, facts, left, depth + 1, fuel)
                        {
                            return true;
                        }
                    }
                    PropKind::Forall { .. } => {
                        if match_fact_instantiation(ctx, types, facts, goal, fact, depth, fuel) {
                            if std::env::var_os("SUBL_INST_TRACE").is_some() {
                                eprintln!("[inst-match] goal={:?} fact={:?}", goal.kind, fact.kind);
                            }
                            return true;
                        }
                        continue;
                    }
                    PropKind::Rel {
                        op: RelOp::Eq,
                        lhs,
                        rhs,
                    } => {
                        for (from, to) in [(lhs, rhs), (rhs, lhs)] {
                            let rewritten = rewrite_prop(goal, from, to);
                            if std::env::var_os("SUBL_INST_EQ_TRACE").is_some() {
                                eprintln!(
                                    "[inst-eq] from={:?} to={:?} goal={:?} rewritten={:?}",
                                    from, to, goal.kind, rewritten.kind
                                );
                            }
                            if !prop_eq_ignore_span(&rewritten, goal)
                                && inst_prove(ctx, types, facts, &rewritten, depth + 1, fuel)
                            {
                                return true;
                            }
                        }
                    }
                    PropKind::Or(left, right) => {
                        let saved = *fuel;
                        let mut left_facts = facts.to_vec();
                        left_facts.push((**left).clone());
                        let left_ok = inst_prove(ctx, types, &left_facts, goal, depth + 1, fuel);
                        *fuel = saved;
                        let mut right_facts = facts.to_vec();
                        right_facts.push((**right).clone());
                        let right_ok = inst_prove(ctx, types, &right_facts, goal, depth + 1, fuel);
                        if left_ok && right_ok {
                            return true;
                        }
                    }
                    _ => {}
                }
            }
            false
        }
    }
}

fn leading_fact_binders(fact: &Prop) -> (Vec<(String, TypeId)>, Prop) {
    let mut binders = Vec::new();
    let mut current = fact.clone();
    while let PropKind::Forall { name, ty, body } = current.kind {
        let domain = binder_domain(&body, &name).unwrap_or(ty);
        binders.push((name, domain));
        current = *body;
    }
    (binders, current)
}

fn binder_domain(body: &Prop, name: &str) -> Option<TypeId> {
    match &body.kind {
        PropKind::Implies(premise, conclusion) => {
            if let PropKind::TypeOf {
                term: Term::Var(variable),
                ty,
            } = &premise.kind
            {
                if variable == name {
                    return Some(*ty);
                }
            }
            binder_domain(conclusion, name)
        }
        PropKind::Forall { body, .. }
        | PropKind::Exists { body, .. }
        | PropKind::ForallProp { body, .. }
        | PropKind::ExistsProp { body, .. } => binder_domain(body, name),
        _ => None,
    }
}

fn split_implications_owned(prop: &Prop) -> (Vec<Prop>, Prop) {
    let mut premises = Vec::new();
    let mut current = prop.clone();
    loop {
        match current.kind {
            PropKind::Implies(premise, conclusion) => {
                premises.push(*premise);
                current = *conclusion;
            }
            _ => return (premises, current),
        }
    }
}

fn match_fact_instantiation(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    fact: &Prop,
    depth: usize,
    fuel: &mut usize,
) -> bool {
    // Historical flat path first: every proof that worked before keeps working
    // without paying for any retry.
    if match_fact_instantiation_impl(ctx, types, facts, goal, fact, depth, fuel, false, true) {
        return true;
    }
    // Facts whose spine ends in an `↔` (Separation, Power set): the goal matches
    // one side and the other side becomes an obligation. Both directions are
    // sound consequences of the `↔`.
    if let Some((forward, backward)) = iff_directions(fact) {
        for variant in [forward, backward] {
            // Cheap guard: only chase a direction whose conclusion is about the
            // same relation symbol as the goal. Without it every `↔` axiom is
            // explored on every failing goal (measurably slow on `sprobe`).
            match (peeled_conclusion_head(&variant), rel_head(goal)) {
                (Some(lhs), Some(rhs)) if lhs == rhs => {}
                _ => continue,
            }
            let mut retry_fuel = 128usize;
            if match_fact_instantiation_impl(
                ctx,
                types,
                facts,
                goal,
                &variant,
                depth,
                &mut retry_fuel,
                false,
                true,
            ) {
                return true;
            }
        }
    }
    // Published theorem facts are stored interleaved as `∀x.(x:T)→∀y…`.
    fn interleaved_shape(fact: &Prop) -> bool {
        let PropKind::Forall { body, .. } = &fact.kind else {
            return false;
        };
        let PropKind::Implies(premise, conclusion) = &body.kind else {
            return false;
        };
        matches!(premise.kind, PropKind::TypeOf { .. })
            && matches!(conclusion.kind, PropKind::Forall { .. })
    }
    if interleaved_shape(fact) {
        let mut retry_fuel = 128usize;
        if match_fact_instantiation_impl(
            ctx,
            types,
            facts,
            goal,
            fact,
            depth,
            &mut retry_fuel,
            true,
            true,
        ) {
            return true;
        }
    }
    // Controlled subset-elimination shape:
    //   ∀…. (x:T)→… → P → ∀y. (y:T) → A → B
    // The conclusion `B` matches the goal, every binder must be fixed by the
    // goal match or by matching a premise against an existing fact (no
    // candidate enumeration), and every premise is proved afterwards. The whole
    // attempt uses its own small budget and never re-enters itself.
    if !ENABLE_TRAILING_FORALL || !has_trailing_forall(fact) {
        return false;
    }
    // Cheap syntactic prefilter: the peeled conclusion must be about the same
    // relation symbol as the goal, otherwise this attempt cannot match and
    // would only cost premise searches.
    fn head_key(prop: &Prop) -> Option<String> {
        let PropKind::Rel {
            op: RelOp::Eq,
            lhs,
            rhs: Term::Bool(true),
        } = &prop.kind
        else {
            return None;
        };
        let Term::App { func, .. } = lhs else {
            return None;
        };
        let Term::Var(name) = func.as_ref() else {
            return None;
        };
        Some(name.clone())
    }
    match (trailing_conclusion(fact), head_key(goal)) {
        (Some(conclusion), Some(goal_head)) => {
            if head_key(&conclusion).as_deref() != Some(goal_head.as_str()) {
                return false;
            }
        }
        _ => return false,
    }
    if ctx.trailing_active.get() || ctx.budget_expired() {
        return false;
    }
    ctx.trailing_active.set(true);
    let mut trailing_fuel = 48usize;
    let matched = match_fact_instantiation_impl(
        ctx,
        types,
        facts,
        goal,
        fact,
        depth,
        &mut trailing_fuel,
        true,
        false,
    );
    ctx.trailing_active.set(false);
    matched
}
/// Function symbol of an atomic `f(…) = True` proposition.
fn rel_head(prop: &Prop) -> Option<String> {
    let PropKind::Rel {
        op: RelOp::Eq,
        lhs,
        rhs: Term::Bool(true),
    } = &prop.kind
    else {
        return None;
    };
    match lhs {
        Term::App { func, .. } => match func.as_ref() {
            Term::Var(name) => Some(name.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// Peel binders / premises and return the function symbol of the conclusion.
fn peeled_conclusion_head(prop: &Prop) -> Option<String> {
    let mut current = prop.clone();
    loop {
        match &current.kind {
            PropKind::Forall { body, .. } => current = body.as_ref().clone(),
            PropKind::Implies(_, conclusion) => current = conclusion.as_ref().clone(),
            _ => break,
        }
    }
    let (_, conclusion) = split_implications_owned(&current);
    rel_head(&conclusion)
}

/// True when the fact's spine puts a `∀` *after* a non-type premise, e.g.
/// subset elimination `a ⊆ b → ∀x. (x : Set) → x ∈ a → x ∈ b`.
///
/// The matcher built on this shape is **experimental and disabled**: it is
/// correct in principle (every premise is re-proved) but currently costs ~5×
/// on projects whose proofs already succeed, without adding any theorem yet.
/// Enable it only together with a hard deadline inside the premise loop.
const ENABLE_TRAILING_FORALL: bool = false;

fn has_trailing_forall(fact: &Prop) -> bool {
    trailing_conclusion(fact).is_some()
}

/// Peel leading binders and premises (including those *before* a trailing `∀`)
/// and return the final body when a `∀` occurred after a non-type premise.
fn trailing_conclusion(fact: &Prop) -> Option<Prop> {
    let mut current = fact.clone();
    let mut seen_premise = false;
    let mut trailing = false;
    loop {
        match &current.kind {
            PropKind::Forall { body, .. } => {
                if seen_premise {
                    trailing = true;
                }
                current = body.as_ref().clone();
            }
            PropKind::Implies(premise, conclusion)
                if matches!(premise.kind, PropKind::TypeOf { .. }) =>
            {
                current = conclusion.as_ref().clone();
            }
            PropKind::Implies(_, conclusion) => {
                seen_premise = true;
                current = conclusion.as_ref().clone();
            }
            _ => break,
        }
    }
    trailing.then_some(current)
}
/// Rewrite `∀…. P → (A ↔ B)` into the two implications `∀…. P → (A → B)` and
/// `∀…. P → (B → A)`. Returns `None` unless the spine ends in an `↔`.
fn iff_directions(prop: &Prop) -> Option<(Prop, Prop)> {
    let rebuild = |f: Prop, b: Prop| {
        (
            Prop {
                kind: f.kind,
                span: prop.span,
            },
            Prop {
                kind: b.kind,
                span: prop.span,
            },
        )
    };
    match &prop.kind {
        PropKind::Forall { name, ty, body } => {
            let (f, b) = iff_directions(body)?;
            Some(rebuild(
                Prop {
                    kind: PropKind::Forall {
                        name: name.clone(),
                        ty: *ty,
                        body: Box::new(f),
                    },
                    span: prop.span,
                },
                Prop {
                    kind: PropKind::Forall {
                        name: name.clone(),
                        ty: *ty,
                        body: Box::new(b),
                    },
                    span: prop.span,
                },
            ))
        }
        PropKind::Implies(premise, conclusion) => {
            let (f, b) = iff_directions(conclusion)?;
            Some(rebuild(
                Prop {
                    kind: PropKind::Implies(premise.clone(), Box::new(f)),
                    span: prop.span,
                },
                Prop {
                    kind: PropKind::Implies(premise.clone(), Box::new(b)),
                    span: prop.span,
                },
            ))
        }
        PropKind::Iff(left, right) => Some(rebuild(
            Prop {
                kind: PropKind::Implies(left.clone(), right.clone()),
                span: prop.span,
            },
            Prop {
                kind: PropKind::Implies(right.clone(), left.clone()),
                span: prop.span,
            },
        )),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn match_fact_instantiation_impl(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    fact: &Prop,
    depth: usize,
    fuel: &mut usize,
    interleaved: bool,
    allow_candidates: bool,
) -> bool {
    if ctx.wall_budget_expired() {
        return false;
    }
    if !matches!(fact.kind, PropKind::Forall { .. }) {
        return false;
    }
    let mut type_premises: Vec<Prop> = Vec::new();
    let mut peeled_premises: Vec<Prop> = Vec::new();
    let (binders, body) = if interleaved {
        let mut binders: Vec<(String, TypeId)> = Vec::new();
        let mut current = fact.clone();
        loop {
            match &current.kind {
                PropKind::Forall { name, ty, body } => {
                    let domain = binder_domain(body, name).unwrap_or(*ty);
                    binders.push((name.clone(), domain));
                    current = body.as_ref().clone();
                }
                PropKind::Implies(premise, conclusion)
                    if matches!(premise.kind, PropKind::TypeOf { .. }) =>
                {
                    type_premises.push(premise.as_ref().clone());
                    current = conclusion.as_ref().clone();
                }
                // Cheap (trailing-`∀`) mode also peels ordinary premises so the
                // quantifier after them becomes peelable. Every such premise is
                // re-proved after instantiation, so this stays sound.
                PropKind::Implies(premise, conclusion) if !allow_candidates => {
                    peeled_premises.push(premise.as_ref().clone());
                    current = conclusion.as_ref().clone();
                }
                _ => break,
            }
        }
        (binders, strip_type_premises(&current).clone())
    } else {
        let (binders, body) = leading_fact_binders(fact);
        // Peel leading `(x : T)` premises, keeping each one as an obligation:
        // dropping them outright would instantiate a `Nat` axiom at any term.
        let mut current = body;
        loop {
            match &current.kind {
                PropKind::Implies(premise, conclusion)
                    if matches!(premise.kind, PropKind::TypeOf { .. }) =>
                {
                    type_premises.push(premise.as_ref().clone());
                    current = conclusion.as_ref().clone();
                }
                _ => break,
            }
        }
        (binders, current)
    };
    if binders.is_empty() {
        return false;
    }
    let (mut premises, conclusion) = split_implications_owned(&body);
    premises.extend(peeled_premises); // Flatten conjunctive premises (theorem fronts are stored as one `And`
                                      // tree); each conjunct is proved separately.
    fn flatten_and(prop: Prop, out: &mut Vec<Prop>) {
        match prop.kind {
            PropKind::And(left, right) => {
                flatten_and(*left, out);
                flatten_and(*right, out);
            }
            _ => out.push(prop),
        }
    }
    let mut flat_premises = Vec::new();
    for premise in premises {
        flatten_and(premise, &mut flat_premises);
    }
    let premises = flat_premises;
    if std::env::var_os("SUBL_INST_TRACE").is_some() {
        eprintln!(
            "[inst-fact] conclusion={:?} premises={:?}",
            conclusion.kind,
            premises.iter().map(theory_tag).collect::<Vec<_>>()
        );
    }
    // Soundness guard: an "extensionality-shaped" fact
    //   (∀ x. ...) → a = b
    // must not be used as a backward rule.
    if matches!(
        &conclusion.kind,
        PropKind::Rel {
            op: RelOp::Eq,
            lhs: Term::Var(a),
            rhs: Term::Var(b),
        } if a != b
    ) && premises.iter().any(|premise| {
        matches!(
            premise.kind,
            PropKind::Forall { .. } | PropKind::ForallProp { .. }
        )
    }) {
        return false;
    }
    let names: BTreeSet<String> = binders.iter().map(|(name, _)| name.clone()).collect();
    let mut subst = BTreeMap::new();
    if !match_fact_prop(ctx, &conclusion, goal, &names, &mut subst) {
        if std::env::var_os("SUBL_MFI_TRACE").is_some() {
            eprintln!(
                "[mfi] no-conclusion-match conclusion={:?} goal={:?} names={:?}",
                conclusion.kind, goal.kind, names
            );
        }
        return false;
    }
    // Bind still-free binders from the premises by matching them against
    // existing atomic facts. This avoids enumerating `inst_candidates` (and
    // burning the fuel budget) for the common induction-hypothesis shape
    // `k2 ∈ n → m ∈ k2 → m ∈ n` when `k ∈ n` is already a fact.
    for premise in &premises {
        let instance = subst_prop_with(premise, &subst);
        for fact in facts {
            if !matches!(fact.kind, PropKind::Rel { .. } | PropKind::TypeOf { .. }) {
                continue;
            }
            let mut extra = BTreeMap::new();
            if match_fact_prop(ctx, &instance, fact, &names, &mut extra) {
                for (name, term) in extra {
                    subst.entry(name).or_insert(term);
                }
            }
        }
    }
    if !allow_candidates && binders.iter().any(|(name, _)| !subst.contains_key(name)) {
        // Cheap mode: never enumerate candidate terms. Every binder must be
        // fixed by the goal match or by matching premises against existing
        // atomic facts. This keeps the trailing-`∀` path linear in the fact
        // count instead of exponential in the number of binders.
        return false;
    }
    let mut work = vec![subst];
    for (name, domain) in &binders {
        if work.is_empty() {
            return false;
        }
        let mut next = Vec::new();
        for partial in work {
            if partial.contains_key(name) {
                next.push(partial);
                continue;
            }
            for term in inst_candidates(types, facts, goal, *domain) {
                let mut candidate = partial.clone();
                candidate.insert(name.clone(), term);
                next.push(candidate);
                if next.len() >= 32 {
                    break;
                }
            }
        }
        next.truncate(32);
        work = next;
    }
    for partial in work {
        let mut proved = true;
        for tp in &type_premises {
            let instance = subst_prop_with(tp, &partial);
            if !type_prove(types, facts, &instance)
                && !inst_prove(ctx, types, facts, &instance, depth + 1, fuel)
            {
                proved = false;
                break;
            }
        }
        if !proved {
            continue;
        }
        for premise in &premises {
            let instance = subst_prop_with(premise, &partial);
            if !inst_prove(ctx, types, facts, &instance, depth + 1, fuel) {
                if std::env::var_os("SUBL_MFI_TRACE").is_some() {
                    eprintln!("[mfi] premise-fail {:?}", instance.kind);
                }
                proved = false;
                break;
            }
        }
        if proved {
            return true;
        }
    }
    false
}

fn match_fact_prop(
    ctx: &ProofCtx<'_>,
    pattern: &Prop,
    goal: &Prop,
    names: &BTreeSet<String>,
    subst: &mut BTreeMap<String, Term>,
) -> bool {
    match &pattern.kind {
        PropKind::Rel { op, lhs, rhs } => {
            let PropKind::Rel {
                op: goal_op,
                lhs: goal_lhs,
                rhs: goal_rhs,
            } = &goal.kind
            else {
                return false;
            };
            op == goal_op
                && match_fact_term(ctx, lhs, goal_lhs, names, subst)
                && match_fact_term(ctx, rhs, goal_rhs, names, subst)
        }
        PropKind::TypeOf { term, ty } => {
            let PropKind::TypeOf {
                term: goal_term,
                ty: goal_ty,
            } = &goal.kind
            else {
                return false;
            };
            ty == goal_ty && match_fact_term(ctx, term, goal_term, names, subst)
        }
        PropKind::And(left, right) => {
            let PropKind::And(goal_left, goal_right) = &goal.kind else {
                return false;
            };
            match_fact_prop(ctx, left, goal_left, names, subst)
                && match_fact_prop(ctx, right, goal_right, names, subst)
        }
        PropKind::Or(left, right) => {
            let PropKind::Or(goal_left, goal_right) = &goal.kind else {
                return false;
            };
            match_fact_prop(ctx, left, goal_left, names, subst)
                && match_fact_prop(ctx, right, goal_right, names, subst)
        }
        PropKind::Iff(left, right) => {
            let PropKind::Iff(goal_left, goal_right) = &goal.kind else {
                return false;
            };
            match_fact_prop(ctx, left, goal_left, names, subst)
                && match_fact_prop(ctx, right, goal_right, names, subst)
        }
        PropKind::Not(inner) => {
            let PropKind::Not(goal_inner) = &goal.kind else {
                return false;
            };
            match_fact_prop(ctx, inner, goal_inner, names, subst)
        }
        PropKind::True => matches!(goal.kind, PropKind::True),
        PropKind::False => matches!(goal.kind, PropKind::False),
        PropKind::Forall { name, body, .. } => {
            let PropKind::Forall {
                name: goal_name,
                body: goal_body,
                ..
            } = &goal.kind
            else {
                return false;
            };
            subst.insert(name.clone(), Term::Var(goal_name.clone()));
            match_fact_prop(ctx, body, goal_body, names, subst)
        }
        PropKind::Exists { name, body, .. } => {
            let PropKind::Exists {
                name: goal_name,
                body: goal_body,
                ..
            } = &goal.kind
            else {
                return false;
            };
            subst.insert(name.clone(), Term::Var(goal_name.clone()));
            match_fact_prop(ctx, body, goal_body, names, subst)
        }
        PropKind::Custom { name, args } | PropKind::Companion { name, args, .. } => {
            let (goal_name, goal_args) = match &goal.kind {
                PropKind::Custom { name, args } => (name, args),
                PropKind::Companion { name, args, .. } => (name, args),
                _ => return false,
            };
            name == goal_name
                && args.len() == goal_args.len()
                && args
                    .iter()
                    .zip(goal_args.iter())
                    .all(|(left, right)| match_fact_term(ctx, left, right, names, subst))
        }
        _ => false,
    }
}

fn match_fact_term(
    ctx: &ProofCtx<'_>,
    pattern: &Term,
    goal: &Term,
    names: &BTreeSet<String>,
    subst: &mut BTreeMap<String, Term>,
) -> bool {
    // δ-unfolding: compare definitions on either side before structural
    // matching. This is sound (definitional equality) and is needed to match
    // e.g. `k ∈ mySuccSet(n)` against `k ∈ myUnion(myPair(n, a))`.
    if let Some(unfolded) = unfold_def(ctx.defs, pattern) {
        if match_fact_term(ctx, &unfolded, goal, names, subst) {
            return true;
        }
    }
    if let Some(unfolded) = unfold_def(ctx.defs, goal) {
        if match_fact_term(ctx, pattern, &unfolded, names, subst) {
            return true;
        }
    }
    match pattern {
        Term::Var(name) => {
            if let Some(bound) = subst.get(name) {
                return bound == goal;
            }
            if names.contains(name) {
                subst.insert(name.clone(), goal.clone());
                return true;
            }
            pattern == goal
        }
        Term::SelfValue
        | Term::Nat(_)
        | Term::Rat(_, _)
        | Term::Str(_)
        | Term::Bool(_)
        | Term::Null => pattern == goal,
        Term::Add(left, right) => match goal {
            Term::Add(gl, gr) => {
                match_fact_term(ctx, left, gl, names, subst)
                    && match_fact_term(ctx, right, gr, names, subst)
            }
            _ => false,
        },
        Term::Sub(left, right) => match goal {
            Term::Sub(gl, gr) => {
                match_fact_term(ctx, left, gl, names, subst)
                    && match_fact_term(ctx, right, gr, names, subst)
            }
            _ => false,
        },
        Term::Mul(left, right) => match goal {
            Term::Mul(gl, gr) => {
                match_fact_term(ctx, left, gl, names, subst)
                    && match_fact_term(ctx, right, gr, names, subst)
            }
            _ => false,
        },
        Term::Div(left, right) => match goal {
            Term::Div(gl, gr) => {
                match_fact_term(ctx, left, gl, names, subst)
                    && match_fact_term(ctx, right, gr, names, subst)
            }
            _ => false,
        },
        Term::Cmp { op, lhs, rhs } => match goal {
            Term::Cmp {
                op: goal_op,
                lhs: goal_lhs,
                rhs: goal_rhs,
            } => {
                op == goal_op
                    && match_fact_term(ctx, lhs, goal_lhs, names, subst)
                    && match_fact_term(ctx, rhs, goal_rhs, names, subst)
            }
            _ => false,
        },
        Term::App { func, args } => match goal {
            Term::App {
                func: goal_func,
                args: goal_args,
            } => {
                match_fact_term(ctx, func, goal_func, names, subst)
                    && args.len() == goal_args.len()
                    && args
                        .iter()
                        .zip(goal_args.iter())
                        .all(|(left, right)| match_fact_term(ctx, left, right, names, subst))
            }
            _ => false,
        },
        Term::Field { receiver, name } => match goal {
            Term::Field {
                receiver: goal_receiver,
                name: goal_name,
            } => name == goal_name && match_fact_term(ctx, receiver, goal_receiver, names, subst),
            _ => false,
        },
        _ => {
            let instantiated = subst_term_with(pattern, subst);
            instantiated == *goal
        }
    }
}
fn inst_candidates(types: &TypeTable, facts: &[Prop], goal: &Prop, domain: TypeId) -> Vec<Term> {
    let mut terms = Vec::new();
    // Prefer variables that already have a type fact: they are cheap to
    // discharge and usually the intended instantiation (e.g. an induction
    // hypothesis' extra parameter named in the front).
    for fact in facts {
        if let PropKind::TypeOf {
            term: term @ Term::Var(_),
            ..
        } = &fact.kind
        {
            terms.push(term.clone());
        }
    }
    collect_inst_terms(goal, &mut terms);
    for fact in facts {
        if let PropKind::TypeOf { term, .. } = &fact.kind {
            collect_inst_term(term, &mut terms);
        }
    }
    if std::env::var_os("SUBL_CAND_TRACE").is_some() {
        eprintln!(
            "[cand] domain={:?} goal={:?} terms={:?}",
            domain, goal.kind, terms
        );
    }
    terms.retain(|term| {
        if matches!(types.get(domain), Type::Prim(Prim::Any)) {
            // Every value inhabits `Any`; in particular compound terms such as
            // `myPair(n, n)` must remain candidates. Requiring `type_prove` for
            // the top type used to drop them, which made `#inst` unable to
            // instantiate `∀ s. (s : Set) → ...` facts.
            return true;
        }
        type_prove(
            types,
            facts,
            &Prop {
                kind: PropKind::TypeOf {
                    term: term.clone(),
                    ty: domain,
                },
                span: goal.span,
            },
        )
    });
    terms.dedup();
    terms.truncate(16);
    terms
}

fn collect_inst_terms(prop: &Prop, out: &mut Vec<Term>) {
    match &prop.kind {
        PropKind::Rel { lhs, rhs, .. } => {
            collect_inst_term(lhs, out);
            collect_inst_term(rhs, out);
        }
        PropKind::TypeOf { term, .. } => collect_inst_term(term, out),
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => {
            collect_inst_terms(left, out);
            collect_inst_terms(right, out);
        }
        PropKind::Not(inner) => collect_inst_terms(inner, out),
        PropKind::Forall { body, .. }
        | PropKind::Exists { body, .. }
        | PropKind::ForallProp { body, .. }
        | PropKind::ExistsProp { body, .. } => collect_inst_terms(body, out),
        _ => {}
    }
}

fn collect_inst_term(term: &Term, out: &mut Vec<Term>) {
    if out.len() >= 16 {
        return;
    }
    match term {
        Term::Var(_) | Term::App { .. } | Term::Nat(_) | Term::Str(_) | Term::Bool(_) => {
            if !out.iter().any(|existing| existing == term) {
                out.push(term.clone());
            }
            if let Term::App { func, args } = term {
                collect_inst_term(func, out);
                for arg in args {
                    collect_inst_term(arg, out);
                }
            }
        }
        Term::Field { receiver, .. } => collect_inst_term(receiver, out),
        Term::Add(left, right)
        | Term::Sub(left, right)
        | Term::Mul(left, right)
        | Term::Div(left, right)
        | Term::Cmp {
            lhs: left,
            rhs: right,
            ..
        } => {
            collect_inst_term(left, out);
            collect_inst_term(right, out);
        }
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_inst_term(cond, out);
            collect_inst_term(then_branch, out);
            collect_inst_term(else_branch, out);
        }
        _ => {}
    }
}
pub fn prove_with_strategy(
    strategy: Strategy,
    types: Option<&TypeTable>,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    let ctx = compat_ctx(strategy, types, facts, goal, self_term, nat_ty);
    prove_with_strategy_ctx(&ctx, strategy, types, facts, goal, self_term, nat_ty)
}

pub fn prove_with_strategy_ctx(
    ctx: &ProofCtx<'_>,
    strategy: Strategy,
    types: Option<&TypeTable>,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    // Classical excluded middle as a schema: a `∀@P. P ∨ ¬P` fact licenses
    // `G ∨ ¬G` for any goal `G`. This is schema instantiation, not a semantic
    // second-order rule; the fact must be present in the context.
    if lem_schema_proves(facts, goal) {
        return true;
    }
    // Restricted syntactic instantiation of a `∀@P` axiom (Separation,
    // Replacement, induction schemas) against the goal.
    if schema_instance_proves(facts, goal) {
        return true;
    }
    // `def` aliases are opaque `Custom` propositions.  The deduction engines do
    // not apply implication facts to a `Custom` goal, so try the fact-instance
    // matcher explicitly: it handles a curried intro fact
    // `A1 → … → Ak → alias` by discharging each premise from separate facts.
    if matches!(goal.kind, PropKind::Custom { .. }) {
        if facts.iter().any(|fact| prop_eq_ignore_span(fact, goal)) {
            return true;
        }
        if let Some(types) = types {
            if !ctx.budget_expired() && fact_instance_prove(ctx, Some(types), facts, goal, 0) {
                return true;
            }
        }
    }
    // Point values: a theorem fact `… → ∀m. … → ∃v. P(m,v)` can prove an
    // `∃` goal by instantiating its result binder at the goal's terms and
    // discharging the premises.  Short, targeted budget so existing proofs are
    // not disturbed.
    if matches!(goal.kind, PropKind::Exists { .. }) {
        if let Some(types) = types {
            if !ctx.budget_expired() {
                let deadline = std::time::Instant::now() + std::time::Duration::from_millis(50);
                let mut counter = 0u32;
                for fact in facts.iter().rev() {
                    if std::time::Instant::now() >= deadline || ctx.budget_expired() {
                        break;
                    }
                    if !exists_result_fact_applicable(fact) {
                        continue;
                    }
                    if fact_apply_v2_deadline(ctx, types, facts, fact, goal, &mut counter, deadline)
                    {
                        return true;
                    }
                }
            }
        }
    }
    let trace_strategy = std::env::var_os("SUBL_STRATEGY_TRACE").is_some();
    if trace_strategy {
        eprintln!(
            "[strategy] enter {:?} facts={} kind={}",
            strategy,
            facts.len(),
            theory_tag(goal)
        );
    }
    if trace_strategy {
        eprintln!("[strategy] building key");
    }
    let key_u64 = {
        use std::hash::{Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        format!(
            "{strategy:?}|{types_id}|{nat_ty:?}",
            types_id = types
                .map(crate::prover::cache::types_fingerprint)
                .unwrap_or(0)
        )
        .hash(&mut hasher);
        facts_fingerprint(facts).hash(&mut hasher);
        {
            let mut gh = DefaultHasher::new();
            prop_fingerprint(goal, &mut gh);
            gh.finish().hash(&mut hasher);
        }
        hasher.finish()
    };
    if trace_strategy {
        eprintln!("[strategy] key done");
    }
    if let Some(cached) = ctx.memo_get(&key_u64) {
        session()
            .hits
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        ctx.stats.cache_hits.set(ctx.stats.cache_hits.get() + 1);
        if cached {
            *ctx.failure.borrow_mut() = None;
        } else {
            let failure = crate::prover::FailureInfo {
                strategy,
                facts: facts.len(),
                goal: theory_tag(goal).to_string(),
                reason: "cached failure",
            };
            ctx.record_failure(failure.clone());
            record_failure(FailureInfo {
                strategy: failure.strategy,
                facts: failure.facts,
                goal: failure.goal,
                reason: failure.reason,
            });
        }
        return cached;
    }
    session()
        .misses
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    ctx.stats.cache_misses.set(ctx.stats.cache_misses.get() + 1);
    *ctx.failure.borrow_mut() = None;
    if trace_strategy {
        eprintln!("[strategy] calling prove");
    }
    let result = ctx.with_strategy(strategy, || {
        prove_resolution_depth(ctx, types, facts, goal, self_term, nat_ty, 0)
    });
    if result {
        *ctx.failure.borrow_mut() = None;
    } else {
        let failure = crate::prover::FailureInfo {
            strategy,
            facts: facts.len(),
            goal: theory_tag(goal).to_string(),
            reason: "engines exhausted",
        };
        ctx.record_failure(failure.clone());
        record_failure(FailureInfo {
            strategy: failure.strategy,
            facts: failure.facts,
            goal: failure.goal,
            reason: failure.reason,
        });
    }
    if trace_strategy {
        eprintln!("[strategy] exit result={result}");
    }
    if result {
        ctx.memo_insert(key_u64, true);
    }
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

/// Entry point of the pure-function facade: run the search for one
/// [`crate::prover::ProofTask`] inside its [`crate::prover::ProofCtx`].
///
/// Transitional implementation (P0): it delegates to the historical scheduler
/// and wraps the boolean in an [`Outcome`]. P1 replaces the global session with
/// the explicit context.
pub fn prove_in_ctx(
    ctx: &crate::prover::ProofCtx<'_>,
    task: &crate::prover::ProofTask<'_>,
) -> crate::prover::Outcome {
    let started = Instant::now();
    let proved = prove_with_strategy_ctx(
        ctx,
        task.strategy,
        task.types,
        task.facts,
        task.goal,
        task.self_term,
        task.nat_ty,
    );
    let mut outcome = if proved {
        crate::prover::Outcome::proved()
    } else {
        crate::prover::Outcome::exhausted(
            task.strategy,
            task.facts.len(),
            theory_tag(task.goal).to_string(),
            "engines exhausted",
        )
    };
    if let Some(failure) = ctx.peek_failure() {
        outcome.failure = Some(failure);
    } else if let Some(failure) = last_failure() {
        outcome.failure = Some(crate::prover::FailureInfo {
            strategy: failure.strategy,
            facts: failure.facts,
            goal: failure.goal,
            reason: failure.reason,
        });
    }
    outcome.stats.steps = ctx.active_budget().steps();
    outcome.stats.elapsed_ms = started.elapsed().as_millis();
    outcome
}

/// Default v2 entry point: theory rules, then forward chaining, backward
/// chaining and finally resolution.
/// Dedicated entry point for opaque `def` alias goals. It uses the full fact
/// list (not a pruned local set) so the curried intro fact can discharge its
/// component premises.
pub fn custom_goal_prove(types: &TypeTable, facts: &[Prop], goal: &Prop) -> bool {
    let ctx = compat_ctx(Strategy::Auto, Some(types), facts, goal, None, TypeId(0));
    custom_goal_prove_ctx(&ctx, types, facts, goal)
}

pub fn custom_goal_prove_ctx(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
) -> bool {
    if !matches!(goal.kind, PropKind::Custom { .. }) {
        return false;
    }
    if facts.iter().any(|fact| prop_eq_ignore_span(fact, goal)) {
        return true;
    }
    fact_instance_prove(ctx, Some(types), facts, goal, 0)
}

/// Short-budget applicator for `∃` goals: a theorem fact
/// `… → ∀m. … → ∃v. P(m,v)` is instantiated at the goal's terms.
pub fn point_exists_prove(types: &TypeTable, facts: &[Prop], goal: &Prop) -> bool {
    let ctx = compat_ctx(Strategy::Auto, Some(types), facts, goal, None, TypeId(0));
    point_exists_prove_ctx(&ctx, types, facts, goal)
}

pub fn point_exists_prove_ctx(
    ctx: &ProofCtx<'_>,
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
) -> bool {
    if !matches!(goal.kind, PropKind::Exists { .. }) {
        return false;
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(50);
    let mut counter = 0u32;
    for fact in facts.iter().rev() {
        if std::time::Instant::now() >= deadline || ctx.budget_expired() {
            break;
        }
        if !exists_result_fact_applicable(fact) {
            continue;
        }
        if std::env::var_os("SUBL_POINT_TRACE").is_some() {
            eprintln!(
                "[point] try goal={} fact={}",
                brief_prop(goal),
                brief_prop(fact)
            );
        }
        let applied = fact_apply_v2_deadline(ctx, types, facts, fact, goal, &mut counter, deadline);
        if std::env::var_os("SUBL_POINT_TRACE").is_some() {
            eprintln!("[point] applied={applied}");
        }
        if applied {
            return true;
        }
    }
    false
}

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
    let ctx = compat_ctx(Strategy::Auto, None, facts, goal, self_term, nat_ty);
    prove_ctx(&ctx, facts, goal, self_term, nat_ty)
}

pub fn prove_ctx(
    ctx: &ProofCtx<'_>,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    prove_with_strategy_ctx(
        ctx,
        Strategy::Auto,
        ctx.types,
        facts,
        goal,
        self_term,
        nat_ty,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use subl_ir::{FileId, Span};

    fn compat_test_ctx() -> crate::prover::ProofCtx<'static> {
        let cfg: &'static crate::prover::ProverConfig =
            Box::leak(Box::new(crate::prover::ProverConfig::from_env()));
        let defs: &'static std::collections::BTreeMap<String, (Vec<String>, Term)> =
            Box::leak(Box::new(std::collections::BTreeMap::new()));
        let nat: &'static std::collections::BTreeSet<String> =
            Box::leak(Box::new(std::collections::BTreeSet::new()));
        let goal: &'static Prop = Box::leak(Box::new(atom("p")));
        crate::prover::ProofCtx::new(
            cfg,
            &crate::prover::ProofTask {
                facts: &[],
                goal,
                types: None,
                defs,
                nat_ty: TypeId(0),
                nat_returning: nat,
                self_term: None,
                strategy: Strategy::Auto,
            },
        )
    }

    fn atom(name: &str) -> Prop {
        Prop {
            kind: PropKind::Atom(name.to_string()),
            span: Span::new(FileId(0), 0, 0),
        }
    }

    #[test]
    fn nat_nonneg_facts_exposes_nat_variables() {
        // `count : Nat` in scope must yield the fact `count >= 0`, which the
        // arithmetic backends need to close goals such as
        // `listLength(listTake(Nil, count)) <= count`.
        let types = TypeTable::default();
        let nat_ty = types.prim_id(Prim::Nat).expect("default table has Nat");
        let facts = vec![Prop {
            kind: PropKind::TypeOf {
                term: Term::Var("count".to_string()),
                ty: nat_ty,
            },
            span: Span::new(FileId(0), 0, 0),
        }];
        let ctx = compat_test_ctx();
        let out = nat_nonneg_facts(&ctx, &types, &facts, &facts[0]);
        assert_eq!(out.len(), 2);
        assert!(matches!(
            &out[1].kind,
            PropKind::Rel {
                op: RelOp::Ge,
                lhs: Term::Var(name),
                rhs: Term::Nat(0),
            } if name == "count"
        ));
        // Idempotent: a second pass must not duplicate the fact.
        let again = nat_nonneg_facts(&ctx, &types, &out, &out[0]);
        assert_eq!(again.len(), 2);
    }

    #[test]
    fn generalized_hypothesis_quantifies_nat_parameters_under_a_fresh_name() {
        // `listLength(listTake(t, count)) <= count` generalizes to
        // `∀ fresh. ... count/fresh ...`: the binder must be a generated name
        // (the source `count` occurs in candidates such as `count - 1`, which
        // the instantiation filter rejects when the binder keeps that name).
        let types = TypeTable::default();
        let nat_ty = types.prim_id(Prim::Nat).expect("default table has Nat");
        let facts = vec![Prop {
            kind: PropKind::TypeOf {
                term: Term::Var("count".to_string()),
                ty: nat_ty,
            },
            span: Span::new(FileId(0), 0, 0),
        }];
        let hypothesis = Prop {
            kind: PropKind::Rel {
                op: RelOp::Le,
                lhs: Term::App {
                    func: Box::new(Term::Var("stdlib.listLength".to_string())),
                    args: vec![Term::Var("t".to_string())],
                },
                rhs: Term::Var("count".to_string()),
            },
            span: Span::new(FileId(0), 0, 0),
        };
        let ctx = compat_test_ctx();
        let generalized = generalized_hypothesis(&ctx, &types, &facts, &hypothesis)
            .expect("Nat parameter is generalized");
        let PropKind::Forall { name, ty, body } = &generalized.kind else {
            panic!("expected a universally quantified hypothesis");
        };
        assert!(name.starts_with("__"));
        assert_eq!(*ty, nat_ty);
        // The body no longer mentions the source name.
        let mut terms = Vec::new();
        collect_prop_terms(body, &mut terms);
        assert!(!terms.is_empty());
        assert!(!terms
            .iter()
            .any(|term| matches!(term, Term::Var(v) if v == "count")));
    }

    #[test]
    fn bool_equality_value_unfolds_list_mem_on_nil() {
        // `∀ x xs. listMem(x, xs) = match xs { Nil -> false; … }` as a fact,
        // then `listMem(e, Nil) = True` must be recognized as definitionally
        // false (the vacuous premise of the Nil case in container induction).
        use subl_ir::{MatchArm, TermPattern};
        let nil_arm = MatchArm {
            pattern: TermPattern::Ctor {
                name: "stdlib.Nil".to_string(),
                bindings: Vec::new(),
            },
            guard: None,
            body: Term::Bool(false),
        };
        let cons_arm = MatchArm {
            pattern: TermPattern::Ctor {
                name: "stdlib.Cons".to_string(),
                bindings: vec!["h".to_string(), "t".to_string()],
            },
            guard: None,
            body: Term::Var("h".to_string()),
        };
        let definition = Prop {
            kind: PropKind::Forall {
                name: "x".to_string(),
                ty: TypeId(0),
                body: Box::new(Prop {
                    kind: PropKind::Forall {
                        name: "xs".to_string(),
                        ty: TypeId(0),
                        body: Box::new(Prop {
                            kind: PropKind::Rel {
                                op: RelOp::Eq,
                                lhs: Term::App {
                                    func: Box::new(Term::Var("stdlib.listMem".to_string())),
                                    args: vec![
                                        Term::Var("x".to_string()),
                                        Term::Var("xs".to_string()),
                                    ],
                                },
                                rhs: Term::Match {
                                    scrutinee: Box::new(Term::Var("xs".to_string())),
                                    arms: vec![nil_arm, cons_arm],
                                },
                            },
                            span: Span::new(FileId(0), 0, 0),
                        }),
                    },
                    span: Span::new(FileId(0), 0, 0),
                }),
            },
            span: Span::new(FileId(0), 0, 0),
        };
        let facts = vec![definition];
        let lhs = Term::App {
            func: Box::new(Term::Var("stdlib.listMem".to_string())),
            args: vec![
                Term::Var("e".to_string()),
                Term::Var("stdlib.Nil".to_string()),
            ],
        };
        let ctx = compat_test_ctx();
        assert_eq!(
            bool_equality_value(&ctx, &lhs, &Term::Bool(true), &facts),
            Some(false)
        );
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
            deadline: None,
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

    fn ctor(name: &str) -> Term {
        Term::Var(name.to_string())
    }

    fn app(name: &str, args: Vec<Term>) -> Term {
        Term::App {
            func: Box::new(Term::Var(name.to_string())),
            args,
        }
    }

    #[test]
    fn distinct_constructors_are_not_equal() {
        let zero = ctor("Zero");
        let succ = app("Succ", vec![Term::Var("n".into())]);
        assert!(distinct_constructor_terms(&zero, &succ));
        let cmp = Term::Cmp {
            op: RelOp::Ne,
            lhs: Box::new(zero),
            rhs: Box::new(succ),
        };
        assert_eq!(eval_bool(&cmp), Some(true));
    }

    #[test]
    fn constructor_equality_is_structural() {
        let ground = app("Succ", vec![ctor("Zero")]);
        let same = app("Succ", vec![ctor("Zero")]);
        let different = app("Succ", vec![app("Succ", vec![ctor("Zero")])]);
        assert_eq!(constructor_terms_equal(&ground, &same), Some(true));
        assert_eq!(constructor_terms_equal(&ground, &different), Some(false));
        assert_eq!(
            constructor_terms_equal(&app("Succ", vec![Term::Var("n".into())]), &same),
            None
        );
    }

    #[test]
    fn constructor_equality_derives_component_facts() {
        let fact = Prop {
            kind: PropKind::Rel {
                op: RelOp::Eq,
                lhs: app("Succ", vec![Term::Var("n".into())]),
                rhs: app("Succ", vec![Term::Var("m".into())]),
            },
            span: Span::new(FileId(0), 0, 0),
        };
        let derived = constructor_injectivity_facts(&[fact]);
        assert_eq!(derived.len(), 1);
        assert!(matches!(
            &derived[0].kind,
            PropKind::Rel {
                op: RelOp::Eq,
                lhs: Term::Var(left),
                rhs: Term::Var(right),
            } if left == "n" && right == "m"
        ));
    }

    #[test]
    fn false_constructor_equation_is_contradiction() {
        let fact = Prop {
            kind: PropKind::Rel {
                op: RelOp::Eq,
                lhs: app("Succ", vec![Term::Var("q".into())]),
                rhs: ctor("Zero"),
            },
            span: Span::new(FileId(0), 0, 0),
        };
        assert!(is_false_equation(&fact));
    }

    #[test]
    fn unifies_forall_props_up_to_alpha_renaming() {
        let forall = |binder: &str| Prop {
            kind: PropKind::Forall {
                name: binder.to_string(),
                ty: TypeId(1),
                body: Box::new(Prop {
                    kind: PropKind::Rel {
                        op: RelOp::Eq,
                        lhs: Term::Var(binder.to_string()),
                        rhs: Term::Var("Zero".into()),
                    },
                    span: Span::new(FileId(0), 0, 0),
                }),
            },
            span: Span::new(FileId(0), 0, 0),
        };
        let mut subst = BTreeMap::new();
        assert!(unify_prop(&forall("x"), &forall("y"), &mut subst));
    }

    #[test]
    fn unifies_forall_implication_props_up_to_alpha_renaming() {
        let forall = |binder: &str| Prop {
            kind: PropKind::Forall {
                name: binder.to_string(),
                ty: TypeId(1),
                body: Box::new(Prop {
                    kind: PropKind::Implies(
                        Box::new(Prop {
                            kind: PropKind::Rel {
                                op: RelOp::Eq,
                                lhs: Term::Var(binder.to_string()),
                                rhs: Term::Var("Zero".into()),
                            },
                            span: Span::new(FileId(0), 0, 0),
                        }),
                        Box::new(Prop {
                            kind: PropKind::Rel {
                                op: RelOp::Eq,
                                lhs: Term::Var(binder.to_string()),
                                rhs: Term::Var("Zero".into()),
                            },
                            span: Span::new(FileId(0), 0, 0),
                        }),
                    ),
                    span: Span::new(FileId(0), 0, 0),
                }),
            },
            span: Span::new(FileId(0), 0, 0),
        };
        let mut subst = BTreeMap::new();
        assert!(unify_prop(&forall("x"), &forall("y"), &mut subst));
    }

    fn type_of_term(term: Term) -> Prop {
        // TypeId(0) is `Nat` in the default table; the v2 applicator must
        // discharge this premise from a ground fact, so callers provide one.
        Prop {
            kind: PropKind::TypeOf {
                term,
                ty: TypeId(0),
            },
            span: Span::new(FileId(0), 0, 0),
        }
    }

    fn type_fact(name: &str) -> Prop {
        Prop {
            kind: PropKind::TypeOf {
                term: Term::Var(name.to_string()),
                ty: TypeId(0),
            },
            span: Span::new(FileId(0), 0, 0),
        }
    }

    fn exists_prop(name: &str, body: Prop) -> Prop {
        Prop {
            kind: PropKind::Exists {
                name: name.to_string(),
                ty: TypeId(0),
                body: Box::new(body),
            },
            span: Span::new(FileId(0), 0, 0),
        }
    }

    fn eq_true(lhs: Term) -> Prop {
        Prop {
            kind: PropKind::Rel {
                op: RelOp::Eq,
                lhs,
                rhs: Term::Bool(true),
            },
            span: Span::new(FileId(0), 0, 0),
        }
    }

    fn r_app(m: Term, v: Term) -> Term {
        Term::App {
            func: Box::new(Term::Var("R".to_string())),
            args: vec![m, v],
        }
    }

    #[test]
    fn fact_apply_v2_instantiates_trailing_forall_for_exists_goal() {
        let a = Term::Var("a".to_string());
        let m = Term::Var("m".to_string());
        let v = Term::Var("v".to_string());
        // ∀a.(a:T) → ∀m.(m:T) → ∃v.(v:T) ∧ R(m,v)
        let fact = forall(
            "a",
            implies(
                type_of_term(a),
                forall(
                    "m",
                    implies(
                        type_of_term(m.clone()),
                        exists_prop(
                            "v",
                            conjunction(
                                type_of_term(v.clone()),
                                eq_true(r_app(m.clone(), v.clone())),
                            ),
                        ),
                    ),
                ),
            ),
        );
        let goal = exists_prop(
            "v",
            conjunction(type_of_term(v.clone()), eq_true(r_app(m.clone(), v))),
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        let mut counter = 0;
        assert!(fact_apply_v2_deadline(
            &compat_test_ctx(),
            &TypeTable::default(),
            &[type_fact("a"), type_fact("m")],
            &fact,
            &goal,
            &mut counter,
            deadline
        ));
    }

    #[test]
    fn fact_apply_v2_discharges_conjunctive_premise_from_facts() {
        let a = Term::Var("a".to_string());
        let m = Term::Var("m".to_string());
        let v = Term::Var("v".to_string());
        let p = custom("P", vec![m.clone()]);
        let q = custom("Q", vec![m.clone()]);
        // ∀a.(a:T) → ∀m.(m:T) → (P(m) ∧ Q(m)) → ∃v.(v:T) ∧ R(m,v)
        let fact = forall(
            "a",
            implies(
                type_of_term(a),
                forall(
                    "m",
                    implies(
                        type_of_term(m.clone()),
                        implies(
                            conjunction(p.clone(), q.clone()),
                            exists_prop(
                                "v",
                                conjunction(
                                    type_of_term(v.clone()),
                                    eq_true(r_app(m.clone(), v.clone())),
                                ),
                            ),
                        ),
                    ),
                ),
            ),
        );
        let goal = exists_prop(
            "v",
            conjunction(type_of_term(v.clone()), eq_true(r_app(m.clone(), v))),
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        let mut counter = 0;
        assert!(!fact_apply_v2_deadline(
            &compat_test_ctx(),
            &TypeTable::default(),
            &[],
            &fact,
            &goal,
            &mut counter,
            deadline
        ));
        let mut counter = 0;
        assert!(fact_apply_v2_deadline(
            &compat_test_ctx(),
            &TypeTable::default(),
            &[type_fact("a"), type_fact("m"), p, q],
            &fact,
            &goal,
            &mut counter,
            deadline
        ));
    }

    #[test]
    fn same_constructor_arguments_extracts_components() {
        let left = app("Succ", vec![Term::Var("a".into())]);
        let right = app("Succ", vec![Term::Var("b".into())]);
        let pairs = same_constructor_arguments(&left, &right).expect("same constructor");
        assert_eq!(pairs.len(), 1);
        assert!(same_constructor_arguments(&left, &ctor("Zero")).is_none());
        assert!(same_constructor_arguments(&left, &app("Pred", vec![ctor("Zero")])).is_none());
    }
}

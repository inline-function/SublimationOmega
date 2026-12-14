//! Independent proof engines for prover v2.
//!
//! Three engines live here, each with its own search strategy:
//!
//! * [`resolution_engine`] — refutation by binary resolution + factoring over
//!   the negated-goal set of support.
//! * [`forward_engine`] — forward closure of the fact clauses by unit
//!   propagation and hyperresolution, followed by a goal-side refutation check.
//! * [`backward_engine`] — goal-directed SLD-style backward chaining over the
//!   definite (Horn) clause subset of the facts, with backtracking, cycle
//!   detection, memoized successes and a depth/step budget.
//!
//! The scheduler in `prove2` composes them; each engine is also callable and
//! testable on its own. All three share the typed unifier and clause
//! representation from the parent module, but none of them delegates to
//! another engine.

use std::collections::{BTreeMap, BTreeSet};

use subl_ir::{Prop, PropKind, RelOp, Term, TypeId, TypeTable};

use crate::prove::{prop_eq_ignore_span, simp_prove, subst_prop_with};

use super::{
    arithmetic_prove, clausify_fact, factor, rename_clause, resolve, type_prove, unify_prop,
    Clause, ClauseSource, Literal,
};

/// Resource limits for an engine run. The scheduler picks different profiles
/// for the default path and for explicit `#forward` / `#backward` /
/// `#resolution` runs.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_steps: usize,
    pub max_clauses: usize,
    pub max_depth: usize,
    /// Wall-clock deadline of the enclosing proof window. Engines check this
    /// at loop heads so `--fast` / `--budget-ms` bounds them too, not just the
    /// step counters (which are per-call and reset by nested states).
    pub deadline: Option<std::time::Instant>,
}

impl Limits {
    /// True when the enclosing proof window has run out of wall-clock time.
    pub fn expired(&self) -> bool {
        self.deadline
            .is_some_and(|limit| std::time::Instant::now() >= limit)
    }

    /// Attach the deadline of a proof context.
    pub fn with_deadline(mut self, deadline: Option<std::time::Instant>) -> Self {
        self.deadline = deadline;
        self
    }

    pub const fn resolution() -> Self {
        Self {
            max_steps: 64,
            max_clauses: 1024,
            max_depth: 16,
            deadline: None,
        }
    }

    pub const fn forward() -> Self {
        Self {
            max_steps: 512,
            max_clauses: 512,
            max_depth: 16,
            deadline: None,
        }
    }

    pub const fn backward() -> Self {
        Self {
            max_steps: 512,
            max_clauses: 512,
            max_depth: 64,
            deadline: None,
        }
    }

    /// Cheap forward pass used inside the default scheduler before the full
    /// resolution search.
    pub const fn auto_forward() -> Self {
        Self {
            max_steps: 96,
            max_clauses: 128,
            max_depth: 12,
            deadline: None,
        }
    }

    /// Cheap backward pass used inside the default scheduler.
    pub const fn auto_backward() -> Self {
        Self {
            max_steps: 256,
            max_clauses: 256,
            max_depth: 12,
            deadline: None,
        }
    }
}

/// What an engine did. `proved` is the answer; `inferences` and `steps` make
/// the work observable to tests and traces instead of hiding it behind a bool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EngineReport {
    pub proved: bool,
    pub inferences: usize,
    pub steps: usize,
}

impl EngineReport {
    fn proved(inferences: usize, steps: usize) -> Self {
        Self {
            proved: true,
            inferences,
            steps,
        }
    }
}

fn trace_enabled() -> bool {
    std::env::var_os("SUBL_PROOF_TRACE").is_some()
}

/// Term nodes contained in a proposition. Clauses are compared with string
/// keys and unified structurally, so the search cost is linear in this size.
fn prop_size(prop: &Prop) -> usize {
    1 + match &prop.kind {
        PropKind::Atom(_) | PropKind::True | PropKind::False => 0,
        PropKind::Rel { lhs, rhs, .. } => super::term_size(lhs) + super::term_size(rhs),
        PropKind::TypeOf { term, .. } => super::term_size(term),
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => prop_size(left) + prop_size(right),
        PropKind::Not(inner) => prop_size(inner),
        PropKind::Companion { args, .. } | PropKind::Custom { args, .. } => {
            args.iter().map(super::term_size).sum::<usize>()
        }
        PropKind::Forall { body, .. }
        | PropKind::Exists { body, .. }
        | PropKind::ForallProp { body, .. }
        | PropKind::ExistsProp { body, .. } => prop_size(body),
    }
}

/// Upper bound on goal growth during one backward search. Unifying a goal
/// against a Skolemised axiom can embed the previous goal inside a fresh
/// Skolem application, so each recursion level doubles the goal size — an
/// exponential blowup that turns one obligation into hours of term cloning.
/// Real proofs keep subgoals close to the root goal's size, so a generous
/// multiple of the root with a hard cap prunes only the fractal growth.
fn goal_size_budget(root: &Prop) -> usize {
    const HARD_CAP: usize = 1 << 14;
    prop_size(root)
        .saturating_mul(16)
        .saturating_add(512)
        .min(HARD_CAP)
}

fn atom_head_key(prop: &Prop) -> String {
    match &prop.kind {
        PropKind::Atom(name) => format!("atom:{name}"),
        PropKind::Rel { op, .. } => format!("rel:{op:?}"),
        PropKind::TypeOf { .. } => "type".to_string(),
        PropKind::Companion { name, args, .. } => format!("comp:{name}/{}", args.len()),
        PropKind::Custom { name, args } => format!("custom:{name}/{}", args.len()),
        PropKind::True => "true".to_string(),
        PropKind::False => "false".to_string(),
        _ => "prop".to_string(),
    }
}

fn literal_head_key(literal: &Literal) -> String {
    atom_head_key(&literal.atom)
}

fn clause_has_custom_atom(clause: &Clause) -> bool {
    clause.literals.iter().any(|literal| {
        matches!(
            literal.atom.kind,
            PropKind::Custom { .. } | PropKind::Companion { .. }
        )
    })
}

fn take_best_clause(queue: &mut Vec<Clause>) -> Option<Clause> {
    let best = queue
        .iter()
        .enumerate()
        .min_by_key(|(index, clause)| (clause.literals.len(), clause.key(), *index))
        .map(|(index, _)| index)?;
    Some(queue.swap_remove(best))
}

fn is_subsumed_by_unit(candidate: &Clause, active: &[Clause], queue: &[Clause]) -> bool {
    if candidate.literals.len() < 2 {
        return false;
    }
    active
        .iter()
        .chain(queue.iter())
        .filter(|clause| clause.literals.len() == 1)
        .any(|unit| {
            let unit_literal = &unit.literals[0];
            candidate.literals.iter().any(|literal| {
                literal.positive == unit_literal.positive
                    && prop_eq_ignore_span(&literal.atom, &unit_literal.atom)
            })
        })
}

fn clause_is_ground(clause: &Clause) -> bool {
    let mut vars = BTreeSet::new();
    for literal in &clause.literals {
        super::collect_prop_vars(&literal.atom, &mut vars);
    }
    vars.is_empty()
}

fn clause_subsumes(general: &Clause, specific: &Clause) -> bool {
    general.literals.len() <= specific.literals.len()
        && general.literals.iter().all(|general_literal| {
            specific.literals.iter().any(|specific_literal| {
                general_literal.positive == specific_literal.positive
                    && prop_eq_ignore_span(&general_literal.atom, &specific_literal.atom)
            })
        })
}

fn is_subsumed_by_ground_clause(candidate: &Clause, active: &[Clause], queue: &[Clause]) -> bool {
    if candidate.literals.len() > 4 || !clause_is_ground(candidate) {
        return false;
    }
    active.iter().chain(queue.iter()).any(|existing| {
        existing.key() != candidate.key()
            && clause_is_ground(existing)
            && clause_subsumes(existing, candidate)
    })
}

fn term_has_uvar(term: &Term) -> bool {
    match term {
        Term::Var(name) => name.starts_with("__u"),
        Term::Nat(_)
        | Term::Rat(_, _)
        | Term::Str(_)
        | Term::Bool(_)
        | Term::Null
        | Term::SelfValue => false,
        Term::Add(left, right)
        | Term::Sub(left, right)
        | Term::Mul(left, right)
        | Term::Div(left, right)
        | Term::Cmp {
            lhs: left,
            rhs: right,
            ..
        } => term_has_uvar(left) || term_has_uvar(right),
        Term::App { func, args } => term_has_uvar(func) || args.iter().any(term_has_uvar),
        Term::Field { receiver, .. } => term_has_uvar(receiver),
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => term_has_uvar(cond) || term_has_uvar(then_branch) || term_has_uvar(else_branch),
        Term::Lambda { body, .. } => term_has_uvar(body),
        Term::Match { scrutinee, arms } => {
            term_has_uvar(scrutinee)
                || arms.iter().any(|arm| {
                    arm.guard.as_ref().is_some_and(term_has_uvar) || term_has_uvar(&arm.body)
                })
        }
    }
}

fn replace_term_simple(term: &Term, from: &Term, to: &Term) -> Option<Term> {
    if term == from {
        return Some(to.clone());
    }
    match term {
        Term::Nat(_)
        | Term::Rat(_, _)
        | Term::Str(_)
        | Term::Bool(_)
        | Term::Null
        | Term::Var(_)
        | Term::SelfValue => None,
        Term::Add(left, right)
        | Term::Sub(left, right)
        | Term::Mul(left, right)
        | Term::Div(left, right) => {
            let left = replace_term_simple(left, from, to);
            let right = replace_term_simple(right, from, to);
            if left.is_none() && right.is_none() {
                return None;
            }
            let left = left.unwrap_or_else(|| match term {
                Term::Add(l, _) | Term::Sub(l, _) | Term::Mul(l, _) | Term::Div(l, _) => {
                    l.as_ref().clone()
                }
                _ => unreachable!(),
            });
            let right = right.unwrap_or_else(|| match term {
                Term::Add(_, r) | Term::Sub(_, r) | Term::Mul(_, r) | Term::Div(_, r) => {
                    r.as_ref().clone()
                }
                _ => unreachable!(),
            });
            Some(match term {
                Term::Add(_, _) => Term::Add(Box::new(left), Box::new(right)),
                Term::Sub(_, _) => Term::Sub(Box::new(left), Box::new(right)),
                Term::Mul(_, _) => Term::Mul(Box::new(left), Box::new(right)),
                Term::Div(_, _) => Term::Div(Box::new(left), Box::new(right)),
                _ => unreachable!(),
            })
        }
        Term::Cmp { op, lhs, rhs } => {
            let lhs = replace_term_simple(lhs, from, to)?;
            let rhs = replace_term_simple(rhs, from, to)?;
            Some(Term::Cmp {
                op: *op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            })
        }
        Term::App { func, args } => {
            let func = replace_term_simple(func, from, to);
            let mut changed = func.is_some();
            let args: Vec<Term> = args
                .iter()
                .map(|arg| {
                    let replaced = replace_term_simple(arg, from, to);
                    changed |= replaced.is_some();
                    replaced.unwrap_or_else(|| arg.clone())
                })
                .collect();
            if !changed {
                return None;
            }
            Some(Term::App {
                func: Box::new(func.unwrap_or_else(|| match term {
                    Term::App { func, .. } => func.as_ref().clone(),
                    _ => unreachable!(),
                })),
                args,
            })
        }
        Term::Field { receiver, name } => {
            let receiver = replace_term_simple(receiver, from, to)?;
            Some(Term::Field {
                receiver: Box::new(receiver),
                name: name.clone(),
            })
        }
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => Some(Term::If {
            cond: Box::new(replace_term_simple(cond, from, to)?),
            then_branch: Box::new(replace_term_simple(then_branch, from, to)?),
            else_branch: Box::new(replace_term_simple(else_branch, from, to)?),
        }),
        Term::Lambda { .. } | Term::Match { .. } => None,
    }
}

pub(crate) fn replace_prop_simple(prop: &Prop, from: &Term, to: &Term) -> Option<Prop> {
    let kind = match &prop.kind {
        PropKind::Atom(_) | PropKind::True | PropKind::False => return None,
        PropKind::Rel { op, lhs, rhs } => {
            let lhs = replace_term_simple(lhs, from, to)?;
            let rhs = replace_term_simple(rhs, from, to)?;
            PropKind::Rel { op: *op, lhs, rhs }
        }
        PropKind::TypeOf { term, ty } => PropKind::TypeOf {
            term: replace_term_simple(term, from, to)?,
            ty: *ty,
        },
        PropKind::Custom { name, args } => {
            let mut changed = false;
            let args: Vec<Term> = args
                .iter()
                .map(|arg| {
                    let replaced = replace_term_simple(arg, from, to);
                    changed |= replaced.is_some();
                    replaced.unwrap_or_else(|| arg.clone())
                })
                .collect();
            if !changed {
                return None;
            }
            PropKind::Custom {
                name: name.clone(),
                args,
            }
        }
        PropKind::Companion {
            name,
            type_args,
            args,
        } => {
            let mut changed = false;
            let args: Vec<Term> = args
                .iter()
                .map(|arg| {
                    let replaced = replace_term_simple(arg, from, to);
                    changed |= replaced.is_some();
                    replaced.unwrap_or_else(|| arg.clone())
                })
                .collect();
            if !changed {
                return None;
            }
            PropKind::Companion {
                name: name.clone(),
                type_args: type_args.clone(),
                args,
            }
        }
        PropKind::And(left, right) => PropKind::And(
            Box::new(replace_prop_simple(left, from, to)?),
            Box::new(replace_prop_simple(right, from, to)?),
        ),
        PropKind::Or(left, right) => PropKind::Or(
            Box::new(replace_prop_simple(left, from, to)?),
            Box::new(replace_prop_simple(right, from, to)?),
        ),
        PropKind::Implies(left, right) => PropKind::Implies(
            Box::new(replace_prop_simple(left, from, to)?),
            Box::new(replace_prop_simple(right, from, to)?),
        ),
        PropKind::Iff(left, right) => PropKind::Iff(
            Box::new(replace_prop_simple(left, from, to)?),
            Box::new(replace_prop_simple(right, from, to)?),
        ),
        PropKind::Not(inner) => PropKind::Not(Box::new(replace_prop_simple(inner, from, to)?)),
        PropKind::Forall { name, ty, body } => PropKind::Forall {
            name: name.clone(),
            ty: *ty,
            body: Box::new(replace_prop_simple(body, from, to)?),
        },
        PropKind::Exists { name, ty, body } => PropKind::Exists {
            name: name.clone(),
            ty: *ty,
            body: Box::new(replace_prop_simple(body, from, to)?),
        },
        PropKind::ForallProp { name, body } => PropKind::ForallProp {
            name: name.clone(),
            body: Box::new(replace_prop_simple(body, from, to)?),
        },
        PropKind::ExistsProp { name, body } => PropKind::ExistsProp {
            name: name.clone(),
            body: Box::new(replace_prop_simple(body, from, to)?),
        },
    };
    Some(Prop {
        kind,
        span: prop.span,
    })
}

fn rewrite_clause_simple(clause: &Clause, from: &Term, to: &Term) -> Option<Clause> {
    let mut changed = false;
    let literals: Vec<Literal> = clause
        .literals
        .iter()
        .map(|literal| {
            let atom = replace_prop_simple(&literal.atom, from, to);
            changed |= atom.is_some();
            Literal {
                positive: literal.positive,
                atom: atom.unwrap_or_else(|| literal.atom.clone()),
            }
        })
        .collect();
    if changed {
        Clause::new(literals, clause.source)
    } else {
        None
    }
}

fn collect_simple_demodulators(closure: &[Clause]) -> Vec<(Term, Term)> {
    let mut demodulators = Vec::new();
    for clause in closure {
        if demodulators.len() >= 16 {
            break;
        }
        if clause.literals.len() != 1 || !clause.literals[0].positive {
            continue;
        }
        let PropKind::Rel {
            op: subl_ir::RelOp::Eq,
            lhs,
            rhs,
        } = &clause.literals[0].atom.kind
        else {
            continue;
        };
        if lhs != rhs && !term_has_uvar(lhs) && !term_has_uvar(rhs) {
            demodulators.push((lhs.clone(), rhs.clone()));
        }
    }
    demodulators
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

    #[test]
    fn ground_clause_subsumption_detects_subsets() {
        let p = atom("p");
        let q = atom("q");
        let general =
            Clause::new(vec![Literal::new(true, p.clone())], ClauseSource::Fact).expect("clause");
        let specific = Clause::new(
            vec![Literal::new(true, p), Literal::new(true, q)],
            ClauseSource::Fact,
        )
        .expect("clause");
        assert!(clause_subsumes(&general, &specific));
        assert!(!clause_subsumes(&specific, &general));
        assert!(is_subsumed_by_ground_clause(&specific, &[general], &[]));
    }
}

// ---------------------------------------------------------------------------
// Resolution engine
// ---------------------------------------------------------------------------

/// Set-of-support refutation: goal clauses drive the search, fact clauses are
/// the active set, and every derived clause is a binary resolvent or factor.
pub fn resolution_engine(
    fact_clauses: &[Clause],
    goal_clauses: &[Clause],
    limits: Limits,
    fresh: &mut u32,
) -> EngineReport {
    let mut report = EngineReport::default();
    let mut active: Vec<Clause> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();

    for clause in fact_clauses {
        if clause.is_empty() {
            return EngineReport::proved(0, 0);
        }
        if seen.insert(clause.key()) {
            active.push(clause.clone());
        }
    }

    let mut queue: Vec<Clause> = Vec::new();
    for clause in goal_clauses {
        if clause.is_empty() {
            return EngineReport::proved(0, 0);
        }
        queue.push(clause.clone());
    }

    let mut active_index: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, clause) in active.iter().enumerate() {
        for literal in &clause.literals {
            active_index
                .entry(literal_head_key(literal))
                .or_default()
                .push(index);
        }
    }

    for step in 0..limits.max_steps {
        report.steps = step + 1;
        if limits.expired() || active.len() + queue.len() > limits.max_clauses {
            break;
        }
        let Some(clause) = take_best_clause(&mut queue) else {
            break;
        };
        if clause.is_empty() {
            report.proved = true;
            return report;
        }
        if !seen.insert(clause.key()) {
            continue;
        }

        let mut candidates = BTreeSet::new();
        for literal in &clause.literals {
            if let Some(indices) = active_index.get(&literal_head_key(literal)) {
                candidates.extend(indices.iter().copied());
            }
        }
        for other_index in candidates {
            let other = &active[other_index];
            for derived in resolve(&clause, other, fresh) {
                report.inferences += 1;
                if derived.is_empty() {
                    report.proved = true;
                    return report;
                }
                if !seen.contains(&derived.key())
                    && !is_subsumed_by_unit(&derived, &active, &queue)
                    && !is_subsumed_by_ground_clause(&derived, &active, &queue)
                {
                    queue.push(derived);
                }
            }
        }
        for derived in factor(&clause, fresh) {
            report.inferences += 1;
            if derived.is_empty() {
                report.proved = true;
                return report;
            }
            if !seen.contains(&derived.key())
                && !is_subsumed_by_unit(&derived, &active, &queue)
                && !is_subsumed_by_ground_clause(&derived, &active, &queue)
            {
                queue.push(derived);
            }
        }
        let index = active.len();
        for literal in &clause.literals {
            active_index
                .entry(literal_head_key(literal))
                .or_default()
                .push(index);
        }
        active.push(clause);
    }

    if trace_enabled() {
        eprintln!(
            "[resolution] exhausted active={} queue={} inferences={} steps={}",
            active.len(),
            queue.len(),
            report.inferences,
            report.steps
        );
    }
    report
}

// ---------------------------------------------------------------------------
// Forward chaining engine
// ---------------------------------------------------------------------------

/// Forward closure of the fact clauses, then a goal-side refutation check
/// against the closure.
///
/// The closure uses two forward inferences:
/// * unit propagation — resolve a unit clause into a clause containing the
///   opposite literal;
/// * hyperresolution — resolve *all* negative literals of a nucleus against
///   positive units at once, yielding the positive remainder.
pub fn forward_engine(
    fact_clauses: &[Clause],
    goal_clauses: &[Clause],
    limits: Limits,
    fresh: &mut u32,
) -> EngineReport {
    let mut report = EngineReport::default();
    let mut closure: Vec<Clause> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut units: Vec<Clause> = Vec::new();
    let mut worklist: Vec<usize> = Vec::new();

    for clause in fact_clauses {
        if clause.is_empty() {
            return EngineReport::proved(0, 0);
        }
        if seen.insert(clause.key()) {
            if clause.literals.len() == 1 {
                units.push(clause.clone());
            }
            closure.push(clause.clone());
        }
    }
    worklist.extend(0..closure.len());

    while let Some(index) = worklist.pop() {
        if limits.expired()
            || report.steps >= limits.max_steps
            || closure.len() >= limits.max_clauses
        {
            break;
        }
        report.steps += 1;
        let current = closure[index].clone();

        // Unit propagation: each unit is a satellite against `current`.
        let unit_count = units.len();
        for i in 0..unit_count {
            let unit = units[i].clone();
            for resolvent in resolve(&current, &unit, fresh) {
                report.inferences += 1;
                if push_forward_clause(
                    resolvent,
                    &mut closure,
                    &mut seen,
                    &mut units,
                    &mut worklist,
                ) {
                    report.proved = true;
                    return report;
                }
            }
        }

        // Hyperresolution: `current` is the nucleus.
        if let Some(resolvent) = hyperresolve(&current, &units, fresh) {
            report.inferences += 1;
            if push_forward_clause(
                resolvent,
                &mut closure,
                &mut seen,
                &mut units,
                &mut worklist,
            ) {
                report.proved = true;
                return report;
            }
        }

        // A newly derived unit must also propagate into clauses that were
        // already in the closure. Scan them once here instead of replaying the
        // whole worklist every time a unit appears.
        if current.literals.len() == 1 {
            let existing = closure.clone();
            for other in &existing {
                if other.key() == current.key() {
                    continue;
                }
                for resolvent in resolve(&current, other, fresh) {
                    report.inferences += 1;
                    if push_forward_clause(
                        resolvent,
                        &mut closure,
                        &mut seen,
                        &mut units,
                        &mut worklist,
                    ) {
                        report.proved = true;
                        return report;
                    }
                }
            }
        }
    }

    // The goal is refuted if the closure (plus units) can derive the empty
    // clause from one of the negated-goal clauses. This check is deliberately
    // run even when the closure budget is exhausted: it only scans the
    // (bounded) closure once per goal clause and often finds short proofs that
    // the breadth-first closure has not reached yet.
    let demodulators = if goal_clauses.iter().any(clause_has_custom_atom) {
        collect_simple_demodulators(&closure)
    } else {
        Vec::new()
    };
    if !demodulators.is_empty() {
        let existing = units.clone();
        for unit in existing {
            for (from, to) in &demodulators {
                if let Some(rewritten) = rewrite_clause_simple(&unit, from, to) {
                    if seen.insert(rewritten.key()) {
                        units.push(rewritten.clone());
                        closure.push(rewritten);
                    }
                }
            }
        }
    }
    for goal in goal_clauses {
        let mut goal = goal.clone();
        for (from, to) in &demodulators {
            if let Some(rewritten) = rewrite_clause_simple(&goal, from, to) {
                goal = rewritten;
            }
        }
        if goal.is_empty() {
            report.proved = true;
            return report;
        }
        report.steps += 1;

        // All negative literals of the goal clause matched against units.
        if let Some(resolvent) = hyperresolve(&goal, &units, fresh) {
            report.inferences += 1;
            if resolvent.is_empty() {
                report.proved = true;
                return report;
            }
        }

        // A single unit propagation step, then hyperresolution.
        for unit in &units {
            for resolvent in resolve(&goal, unit, fresh) {
                report.inferences += 1;
                if resolvent.is_empty() {
                    report.proved = true;
                    return report;
                }
                if let Some(next) = hyperresolve(&resolvent, &units, fresh) {
                    report.inferences += 1;
                    if next.is_empty() {
                        report.proved = true;
                        return report;
                    }
                }
            }
        }

        // One binary step against the closure, then hyperresolution.
        for clause in &closure {
            for resolvent in resolve(&goal, clause, fresh) {
                report.inferences += 1;
                if resolvent.is_empty() {
                    report.proved = true;
                    return report;
                }
                if let Some(next) = hyperresolve(&resolvent, &units, fresh) {
                    report.inferences += 1;
                    if next.is_empty() {
                        report.proved = true;
                        return report;
                    }
                }
            }
        }
    }

    if trace_enabled() {
        eprintln!(
            "[forward] exhausted closure={} units={} inferences={} steps={}",
            closure.len(),
            units.len(),
            report.inferences,
            report.steps
        );
    }
    report
}

fn push_forward_clause(
    clause: Clause,
    closure: &mut Vec<Clause>,
    seen: &mut BTreeSet<String>,
    units: &mut Vec<Clause>,
    worklist: &mut Vec<usize>,
) -> bool {
    if clause.is_empty() {
        return true;
    }
    let key = clause.key();
    if !seen.insert(key) {
        return false;
    }
    let is_unit = clause.literals.len() == 1;
    if is_unit {
        units.push(clause.clone());
    }
    if trace_enabled() {
        eprintln!("[forward] derived literals={}", clause.literals.len());
    }
    closure.push(clause);
    worklist.push(closure.len() - 1);
    false
}

/// Resolve every negative literal of `nucleus` against a positive unit.
fn hyperresolve(nucleus: &Clause, units: &[Clause], fresh: &mut u32) -> Option<Clause> {
    if !nucleus.literals.iter().any(|literal| !literal.positive) {
        return None;
    }
    let nucleus = rename_clause(nucleus, fresh);
    let mut subst: BTreeMap<String, Term> = BTreeMap::new();
    let mut positive: Vec<Literal> = Vec::new();

    for literal in &nucleus.literals {
        if literal.positive {
            positive.push(literal.clone());
            continue;
        }
        let mut matched = false;
        for unit in units {
            if unit.literals.len() != 1 || !unit.literals[0].positive {
                continue;
            }
            let unit = rename_clause(unit, fresh);
            let mut trial = subst.clone();
            if unify_prop(&literal.atom, &unit.literals[0].atom, &mut trial) {
                subst = trial;
                matched = true;
                break;
            }
        }
        if !matched {
            return None;
        }
    }

    let literals = positive
        .iter()
        .map(|literal| Literal {
            positive: true,
            atom: subst_prop_with(&literal.atom, &subst),
        })
        .collect();
    Clause::new(literals, ClauseSource::Derived)
}

// ---------------------------------------------------------------------------
// Backward chaining engine
// ---------------------------------------------------------------------------

/// Goal-directed backward chaining over the definite (Horn) clause subset of
/// the facts.
///
/// Facts are compiled into Horn clauses: a clause with exactly one positive
/// literal becomes a rule `head :- body`, a single positive literal becomes a
/// unit fact, and a single negative literal is kept for `¬P` goals. Non-Horn
/// clauses are ignored (weakening only), so the engine is sound but not
/// complete outside the Horn fragment. That is why the default scheduler still
/// runs the resolution engine afterwards.
#[cfg(test)]
pub fn backward_engine(
    types: &TypeTable,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    limits: Limits,
    fresh: &mut u32,
) -> EngineReport {
    backward_engine_impl(types, facts, None, goal, self_term, nat_ty, limits, fresh)
}

#[allow(clippy::too_many_arguments)]
pub fn backward_engine_with_clauses(
    types: &TypeTable,
    facts: &[Prop],
    clauses: &[Clause],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
    limits: Limits,
    fresh: &mut u32,
) -> EngineReport {
    backward_engine_impl(
        types,
        facts,
        Some(clauses),
        goal,
        self_term,
        nat_ty,
        limits,
        fresh,
    )
}

#[allow(clippy::too_many_arguments)]
fn backward_engine_impl(
    types: &TypeTable,
    facts: &[Prop],
    precomputed: Option<&[Clause]>,
    goal: &Prop,
    self_term: Option<&Term>,
    _nat_ty: TypeId,
    limits: Limits,
    fresh: &mut u32,
) -> EngineReport {
    let mut state = BackwardState::new(types, facts, self_term, limits, *fresh, precomputed);
    state.max_goal_size = goal_size_budget(goal);
    let mut subst = BTreeMap::new();
    let proved = state.prove(goal, &mut subst, 0);
    *fresh = state.fresh;
    if trace_enabled() {
        eprintln!(
            "[backward] proved={} steps={} rules={} memo={}",
            proved,
            state.steps,
            state.rules.len(),
            state.memo.len()
        );
    }
    EngineReport {
        proved,
        inferences: state.rule_firings,
        steps: state.steps,
    }
}

#[derive(Clone, Debug)]
struct BodyLiteral {
    positive: bool,
    atom: Prop,
}

#[derive(Clone, Debug)]
struct BackwardRule {
    head: Prop,
    body: Vec<BodyLiteral>,
}

impl BackwardRule {
    fn key(&self) -> String {
        let mut key = format!("{:?}", self.head.kind);
        for literal in &self.body {
            key.push('|');
            key.push_str(if literal.positive { "+" } else { "-" });
            key.push_str(&format!("{:?}", literal.atom.kind));
        }
        key
    }
}

/// Extract backward rules from the *implication structure* of a fact, before
/// CNF flattening. This is what lets backward chaining use a fact such as
///
/// ```text
/// ∀x. (x : Real) → ¬Rational<x> → Irrational<x>
/// ```
///
/// as the rule `Irrational(x) :- TypeOf(x, Real), ¬Rational(x)`. The same fact
/// becomes the non-Horn clause `¬TypeOf ∨ Rational ∨ Irrational` under CNF,
/// which a definite-clause engine must ignore.
fn collect_structured_rules(prop: &Prop, fresh: &mut u32, out: &mut Vec<BackwardRule>) {
    match &prop.kind {
        PropKind::Forall { name, body, .. } => {
            let fresh_name = format!("__u{}", *fresh);
            *fresh += 1;
            let mut map = BTreeMap::new();
            map.insert(name.clone(), Term::Var(fresh_name));
            let renamed = subst_prop_with(body, &map);
            collect_structured_rules(&renamed, fresh, out);
        }
        PropKind::And(left, right) => {
            collect_structured_rules(left, fresh, out);
            collect_structured_rules(right, fresh, out);
        }
        PropKind::Implies(left, right) => {
            let mut rules = Vec::new();
            collect_consequent_rules(right, fresh, &mut rules);
            for mut rule in rules {
                antecedent_literals(left, &mut rule.body);
                push_rule(rule, out);
            }
        }
        PropKind::Iff(left, right) => {
            let forward = Prop {
                kind: PropKind::Implies(left.clone(), right.clone()),
                span: prop.span,
            };
            let backward = Prop {
                kind: PropKind::Implies(right.clone(), left.clone()),
                span: prop.span,
            };
            collect_structured_rules(&forward, fresh, out);
            collect_structured_rules(&backward, fresh, out);
        }
        _ => {}
    }
}

fn collect_consequent_rules(prop: &Prop, fresh: &mut u32, out: &mut Vec<BackwardRule>) {
    match &prop.kind {
        PropKind::Forall { name, body, .. } => {
            let fresh_name = format!("__u{}", *fresh);
            *fresh += 1;
            let mut map = BTreeMap::new();
            map.insert(name.clone(), Term::Var(fresh_name));
            let renamed = subst_prop_with(body, &map);
            collect_consequent_rules(&renamed, fresh, out);
        }
        PropKind::And(left, right) => {
            collect_consequent_rules(left, fresh, out);
            collect_consequent_rules(right, fresh, out);
        }
        PropKind::Implies(left, right) => {
            let mut rules = Vec::new();
            collect_consequent_rules(right, fresh, &mut rules);
            for mut rule in rules {
                antecedent_literals(left, &mut rule.body);
                push_rule(rule, out);
            }
        }
        PropKind::Iff(left, right) => {
            let forward = Prop {
                kind: PropKind::Implies(left.clone(), right.clone()),
                span: prop.span,
            };
            let backward = Prop {
                kind: PropKind::Implies(right.clone(), left.clone()),
                span: prop.span,
            };
            collect_structured_rules(&forward, fresh, out);
            collect_structured_rules(&backward, fresh, out);
        }
        PropKind::Not(_) | PropKind::Or(_, _) | PropKind::True | PropKind::False => {}
        _ => push_rule(
            BackwardRule {
                head: prop.clone(),
                body: Vec::new(),
            },
            out,
        ),
    }
}

fn antecedent_literals(prop: &Prop, out: &mut Vec<BodyLiteral>) {
    match &prop.kind {
        PropKind::And(left, right) => {
            antecedent_literals(left, out);
            antecedent_literals(right, out);
        }
        PropKind::Not(inner) => out.push(BodyLiteral {
            positive: false,
            atom: inner.as_ref().clone(),
        }),
        _ => out.push(BodyLiteral {
            positive: true,
            atom: prop.clone(),
        }),
    }
}

fn push_rule(rule: BackwardRule, out: &mut Vec<BackwardRule>) {
    let key = rule.key();
    if !out.iter().any(|existing| existing.key() == key) {
        out.push(rule);
    }
}

fn rename_rule(rule: &BackwardRule, fresh: &mut u32) -> BackwardRule {
    let mut vars = BTreeSet::new();
    super::collect_prop_vars(&rule.head, &mut vars);
    for literal in &rule.body {
        super::collect_prop_vars(&literal.atom, &mut vars);
    }
    if vars.is_empty() {
        return rule.clone();
    }
    let mut map = BTreeMap::new();
    for var in vars {
        map.insert(var, Term::Var(format!("__u{}", *fresh)));
        *fresh += 1;
    }
    BackwardRule {
        head: subst_prop_with(&rule.head, &map),
        body: rule
            .body
            .iter()
            .map(|literal| BodyLiteral {
                positive: literal.positive,
                atom: subst_prop_with(&literal.atom, &map),
            })
            .collect(),
    }
}

struct BackwardState<'a> {
    types: &'a TypeTable,
    facts: Vec<Prop>,
    rules: Vec<Clause>,
    rule_index: BTreeMap<String, Vec<usize>>,
    structured_rules: Vec<BackwardRule>,
    structured_rule_index: BTreeMap<String, Vec<usize>>,
    unit_facts: Vec<Clause>,
    negative_units: Vec<Clause>,
    limits: Limits,
    fresh: u32,
    steps: usize,
    rule_firings: usize,
    memo: BTreeMap<String, ()>,
    in_progress: BTreeSet<String>,
    self_term: Option<&'a Term>,
    max_goal_size: usize,
}

impl<'a> BackwardState<'a> {
    fn new(
        types: &'a TypeTable,
        facts: &[Prop],
        self_term: Option<&'a Term>,
        limits: Limits,
        fresh: u32,
        precomputed: Option<&[Clause]>,
    ) -> Self {
        let mut state = Self {
            types,
            facts: Vec::new(),
            rules: Vec::new(),
            rule_index: BTreeMap::new(),
            structured_rules: Vec::new(),
            structured_rule_index: BTreeMap::new(),
            unit_facts: Vec::new(),
            negative_units: Vec::new(),
            limits,
            fresh,
            steps: 0,
            rule_firings: 0,
            memo: BTreeMap::new(),
            in_progress: BTreeSet::new(),
            self_term,
            max_goal_size: 1 << 14,
        };
        state.add_props(facts);
        match precomputed {
            Some(clauses) => state.add_clauses(clauses),
            None => {
                for fact in facts {
                    for clause in clausify_fact(fact, &mut state.fresh) {
                        state.add_clause(clause);
                    }
                }
            }
        }
        state
    }

    fn add_props(&mut self, facts: &[Prop]) {
        for fact in facts {
            self.facts.push(fact.clone());
            let mut structured = Vec::new();
            collect_structured_rules(fact, &mut self.fresh, &mut structured);
            for rule in structured {
                let before = self.structured_rules.len();
                push_rule(rule, &mut self.structured_rules);
                if self.structured_rules.len() > before {
                    let index = self.structured_rules.len() - 1;
                    let key = atom_head_key(&self.structured_rules[index].head);
                    self.structured_rule_index
                        .entry(key)
                        .or_default()
                        .push(index);
                }
            }
        }
    }

    fn add_clauses(&mut self, clauses: &[Clause]) {
        for clause in clauses {
            self.add_clause(clause.clone());
        }
    }

    fn add_facts(&mut self, facts: &[Prop]) {
        self.add_props(facts);
        for fact in facts {
            for clause in clausify_fact(fact, &mut self.fresh) {
                self.add_clause(clause);
            }
        }
    }

    fn add_clause(&mut self, clause: Clause) {
        let positives = clause
            .literals
            .iter()
            .filter(|literal| literal.positive)
            .count();
        if clause.literals.len() == 1 {
            if clause.literals[0].positive {
                if !self
                    .unit_facts
                    .iter()
                    .any(|existing| existing.key() == clause.key())
                {
                    self.unit_facts.push(clause);
                }
            } else if !self
                .negative_units
                .iter()
                .any(|existing| existing.key() == clause.key())
            {
                self.negative_units.push(clause);
            }
        } else if positives == 1
            && !self
                .rules
                .iter()
                .any(|existing| existing.key() == clause.key())
        {
            self.rules.push(clause);
            let index = self.rules.len() - 1;
            if let Some(head) = self.rules[index]
                .literals
                .iter()
                .find(|literal| literal.positive)
            {
                let key = literal_head_key(head);
                self.rule_index.entry(key).or_default().push(index);
            }
        }
    }

    fn prove(&mut self, goal: &Prop, subst: &mut BTreeMap<String, Term>, depth: usize) -> bool {
        if self.limits.expired()
            || depth > self.limits.max_depth
            || self.steps > self.limits.max_steps
        {
            return false;
        }
        let goal = subst_prop_with(goal, subst);
        if prop_size(&goal) > self.max_goal_size {
            return false;
        }
        if trace_enabled() {
            eprintln!("[backward] goal={:?} depth={depth}", goal.kind);
        }
        match &goal.kind {
            PropKind::True => true,
            PropKind::False => false,
            PropKind::And(left, right) => {
                let mut left_subst = subst.clone();
                if !self.prove(left, &mut left_subst, depth + 1) {
                    return false;
                }
                *subst = left_subst;
                self.prove(right, subst, depth + 1)
            }
            PropKind::Or(left, right) => {
                let mut left_subst = subst.clone();
                if self.prove(left, &mut left_subst, depth + 1) {
                    *subst = left_subst;
                    return true;
                }
                let mut right_subst = subst.clone();
                if self.prove(right, &mut right_subst, depth + 1) {
                    *subst = right_subst;
                    return true;
                }
                false
            }
            PropKind::Implies(left, right) => {
                // Deduction theorem: assume the antecedent for this subproof.
                let mut child = BackwardState::new(
                    self.types,
                    &[],
                    self.self_term,
                    self.limits,
                    self.fresh,
                    None,
                );
                let mut extended = vec![left.as_ref().clone()];
                extended.extend(self.facts.iter().cloned());
                child.add_facts(&extended);
                child.max_goal_size = self.max_goal_size;
                let mut child_subst = subst.clone();
                let proved = child.prove(right, &mut child_subst, depth + 1);
                self.fresh = child.fresh;
                self.steps += child.steps;
                self.rule_firings += child.rule_firings;
                if proved {
                    *subst = child_subst;
                }
                proved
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
                let mut forward_subst = subst.clone();
                if !self.prove(&forward, &mut forward_subst, depth + 1) {
                    return false;
                }
                *subst = forward_subst;
                self.prove(&backward, subst, depth + 1)
            }
            PropKind::Not(inner) => self.prove_not(inner, subst),
            PropKind::Forall { name, body, .. } => {
                // Prove the body for a fresh *rigid* constant. Binding this
                // constant would be unsound (`P(0)` must not prove `∀x. P(x)`).
                let constant = format!("__bcconst{}", self.fresh);
                self.fresh += 1;
                let mut map = BTreeMap::new();
                map.insert(name.clone(), Term::Var(constant));
                let instance = subst_prop_with(body, &map);
                let mut instance_subst = subst.clone();
                let proved = self.prove(&instance, &mut instance_subst, depth + 1);
                if proved {
                    *subst = instance_subst;
                }
                proved
            }
            PropKind::Exists { name, body, .. } => {
                let candidates = collect_witnesses(&self.facts, &goal);
                for candidate in candidates.into_iter().take(16) {
                    let mut map = BTreeMap::new();
                    map.insert(name.clone(), candidate);
                    let instance = subst_prop_with(body, &map);
                    let mut instance_subst = subst.clone();
                    if self.prove(&instance, &mut instance_subst, depth + 1) {
                        *subst = instance_subst;
                        return true;
                    }
                }
                false
            }
            PropKind::ForallProp { .. } | PropKind::ExistsProp { .. } => false,
            _ => self.prove_atomic(&goal, subst, depth),
        }
    }

    fn prove_not(&mut self, inner: &Prop, subst: &mut BTreeMap<String, Term>) -> bool {
        let inner = subst_prop_with(inner, subst);
        for clause in self.negative_units.clone() {
            let clause = rename_clause(&clause, &mut self.fresh);
            let literal = &clause.literals[0];
            let mut trial = subst.clone();
            if unify_prop(&literal.atom, &inner, &mut trial) {
                *subst = trial;
                return true;
            }
        }
        false
    }

    fn prove_atomic(
        &mut self,
        goal: &Prop,
        subst: &mut BTreeMap<String, Term>,
        depth: usize,
    ) -> bool {
        self.steps += 1;
        if self.limits.expired() || self.steps > self.limits.max_steps {
            return false;
        }

        // Cheap direct fact check before indexing.
        if self
            .facts
            .iter()
            .any(|fact| prop_eq_ignore_span(fact, goal))
        {
            return true;
        }

        let ground = is_ground(goal);
        let memo_key = format!("{:?}", goal.kind);
        if ground {
            if self.memo.contains_key(&memo_key) {
                return true;
            }
            if !self.in_progress.insert(memo_key.clone()) {
                // A cycle in the ground dependency graph cannot produce a
                // finite derivation for the least fixed point.
                return false;
            }
        }

        let proved = self.prove_atomic_core(goal, subst, depth);

        if ground {
            self.in_progress.remove(&memo_key);
            if proved {
                self.memo.insert(memo_key, ());
            }
        }
        proved
    }

    fn prove_atomic_core(
        &mut self,
        goal: &Prop,
        subst: &mut BTreeMap<String, Term>,
        depth: usize,
    ) -> bool {
        // Unit facts.
        let unit_count = self.unit_facts.len();
        for i in 0..unit_count {
            let fact = rename_clause(&self.unit_facts[i], &mut self.fresh);
            let literal = &fact.literals[0];
            let mut trial = subst.clone();
            if unify_prop(&literal.atom, goal, &mut trial) {
                *subst = trial;
                return true;
            }
        }

        // Horn rules: unify the goal with the head, then prove the body.
        let goal_key = atom_head_key(goal);
        let rule_indices = self.rule_index.get(&goal_key).cloned().unwrap_or_default();
        for index in rule_indices {
            if self.steps > self.limits.max_steps {
                return false;
            }
            let rule = rename_clause(&self.rules[index], &mut self.fresh);
            let Some(head) = rule.literals.iter().find(|literal| literal.positive) else {
                continue;
            };
            let mut trial = subst.clone();
            if !unify_prop(&head.atom, goal, &mut trial) {
                continue;
            }
            self.rule_firings += 1;
            let mut body_subst = trial;
            let mut body_ok = true;
            for literal in rule.literals.iter().filter(|literal| !literal.positive) {
                let subgoal = Prop {
                    kind: literal.atom.kind.clone(),
                    span: literal.atom.span,
                };
                if !self.prove(&subgoal, &mut body_subst, depth + 1) {
                    body_ok = false;
                    break;
                }
            }
            if body_ok {
                *subst = body_subst;
                return true;
            }
        }

        // Structured Horn rules recovered from implication facts. These may
        // have negative body atoms (`¬Rational(x)`), which are proved as
        // negative subgoals against the current context.
        let structured_indices = self
            .structured_rule_index
            .get(&goal_key)
            .cloned()
            .unwrap_or_default();
        for index in structured_indices {
            if self.steps > self.limits.max_steps {
                return false;
            }
            let rule = rename_rule(&self.structured_rules[index], &mut self.fresh);
            let mut trial = subst.clone();
            if !unify_prop(&rule.head, goal, &mut trial) {
                continue;
            }
            self.rule_firings += 1;
            let mut body_subst = trial;
            let mut body_ok = true;
            for literal in &rule.body {
                let subgoal = if literal.positive {
                    literal.atom.clone()
                } else {
                    Prop {
                        kind: PropKind::Not(Box::new(literal.atom.clone())),
                        span: literal.atom.span,
                    }
                };
                if !self.prove(&subgoal, &mut body_subst, depth + 1) {
                    body_ok = false;
                    break;
                }
            }
            if body_ok {
                *subst = body_subst;
                return true;
            }
        }

        // Auxiliary leaf decision procedures.
        if type_prove(self.types, &self.facts, goal) {
            return true;
        }
        if is_ground(goal) {
            if arithmetic_prove(&self.facts, goal, self.self_term)
                || simp_prove(goal)
                || crate::prove::ring_prove(goal)
            {
                return true;
            }
            if let PropKind::Rel {
                op: RelOp::Lt | RelOp::Le | RelOp::Gt | RelOp::Ge | RelOp::Eq | RelOp::Ne,
                ..
            } = &goal.kind
            {
                if crate::prove::farkas_certificates(&self.facts, goal, self.self_term).is_some() {
                    return true;
                }
            }
        }
        false
    }
}

fn is_flexible_var(term: &Term) -> bool {
    matches!(term, Term::Var(name) if name.starts_with("__u"))
}

fn is_ground(prop: &Prop) -> bool {
    let mut vars = BTreeSet::new();
    super::collect_prop_vars(prop, &mut vars);
    vars.is_empty()
}

/// Collect candidate witness terms for existential goals. Only rigid terms are
/// used; flexible `__u` variables would turn witness search into unsound
/// unification against the goal.
fn collect_witnesses(facts: &[Prop], goal: &Prop) -> Vec<Term> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for fact in facts {
        collect_terms_from_prop(fact, &mut out, &mut seen);
    }
    collect_terms_from_prop(goal, &mut out, &mut seen);
    out
}

fn collect_terms_from_prop(prop: &Prop, out: &mut Vec<Term>, seen: &mut BTreeSet<String>) {
    match &prop.kind {
        PropKind::Atom(_) | PropKind::True | PropKind::False => {}
        PropKind::Rel { lhs, rhs, .. } => {
            collect_terms_from_term(lhs, out, seen);
            collect_terms_from_term(rhs, out, seen);
        }
        PropKind::TypeOf { term, .. } => collect_terms_from_term(term, out, seen),
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => {
            collect_terms_from_prop(left, out, seen);
            collect_terms_from_prop(right, out, seen);
        }
        PropKind::Not(inner) => collect_terms_from_prop(inner, out, seen),
        PropKind::Companion { args, .. } | PropKind::Custom { args, .. } => {
            for arg in args {
                collect_terms_from_term(arg, out, seen);
            }
        }
        PropKind::Forall { body, .. }
        | PropKind::Exists { body, .. }
        | PropKind::ForallProp { body, .. }
        | PropKind::ExistsProp { body, .. } => collect_terms_from_prop(body, out, seen),
    }
}

fn collect_terms_from_term(term: &Term, out: &mut Vec<Term>, seen: &mut BTreeSet<String>) {
    if !is_flexible_var(term) {
        let key = format!("{term:?}");
        if seen.insert(key) {
            out.push(term.clone());
        }
    }
    match term {
        Term::Add(left, right)
        | Term::Sub(left, right)
        | Term::Mul(left, right)
        | Term::Div(left, right)
        | Term::Cmp {
            lhs: left,
            rhs: right,
            ..
        } => {
            collect_terms_from_term(left, out, seen);
            collect_terms_from_term(right, out, seen);
        }
        Term::App { func, args } => {
            collect_terms_from_term(func, out, seen);
            for arg in args {
                collect_terms_from_term(arg, out, seen);
            }
        }
        Term::Field { receiver, .. } => collect_terms_from_term(receiver, out, seen),
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_terms_from_term(cond, out, seen);
            collect_terms_from_term(then_branch, out, seen);
            collect_terms_from_term(else_branch, out, seen);
        }
        Term::Lambda { body, .. } => collect_terms_from_term(body, out, seen),
        Term::Match { scrutinee, arms } => {
            collect_terms_from_term(scrutinee, out, seen);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    collect_terms_from_term(guard, out, seen);
                }
                collect_terms_from_term(&arm.body, out, seen);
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

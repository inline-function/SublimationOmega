//! Per-call proof context: everything one proof attempt may read or update.
//!
//! Construction happens once per [`Prover::prove`](super::Prover::prove) from
//! the immutable [`ProofTask`](super::ProofTask) and
//! [`ProverConfig`](super::ProverConfig); the search helpers receive `&ProofCtx`
//! and use interior mutability for the budget counters, statistics and the
//! local memo table. Nothing here outlives the call or escapes to another
//! thread.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use subl_ir::{Prop, PropKind, Term, TypeId, TypeTable};

use super::config::ProverConfig;
use super::fact_index::FactIndex;
use super::outcome::{FailureInfo, Status};
use super::ProofTask;
use crate::prove2::Strategy;

/// One budget window. `deadline` is the wall-clock limit and `steps` the
/// remaining step count.
#[derive(Debug)]
pub struct Budget {
    deadline: std::sync::Mutex<Option<Instant>>,
    steps: std::sync::Mutex<u64>,
    max_steps: std::sync::Mutex<u64>,
}

impl Budget {
    pub fn new(millis: u64, max_steps: u64) -> Self {
        Self {
            deadline: std::sync::Mutex::new(Some(Instant::now() + Duration::from_millis(millis))),
            steps: std::sync::Mutex::new(0),
            max_steps: std::sync::Mutex::new(max_steps),
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        *self.deadline.lock().unwrap()
    }

    pub fn steps(&self) -> u64 {
        *self.steps.lock().unwrap()
    }

    pub fn max_steps(&self) -> u64 {
        *self.max_steps.lock().unwrap()
    }

    /// Arm a fresh window with the given wall-clock budget. Later resets
    /// never extend an armed deadline: they take the earlier of the existing
    /// and the new one, so a chain of nested `prove` calls inside one
    /// obligation cannot slide the deadline and multiply the budget (the
    /// observed failure was one obligation running 167 s at a 1000 ms
    /// budget). Use `begin_obligation` to clear the deadline at an
    /// obligation boundary so the next reset re-arms it.
    pub fn reset(&self, millis: u64) {
        *self.steps.lock().unwrap() = 0;
        let mut deadline = self.deadline.lock().unwrap();
        let next = Instant::now() + Duration::from_millis(millis);
        *deadline = Some(match *deadline {
            Some(existing) => existing.min(next),
            None => next,
        });
    }

    /// Start a new function scope: the next `reset` always re-arms and the
    /// step counter is restored to the configured maximum.
    pub fn begin_function(&self, max_steps: u64) {
        *self.deadline.lock().unwrap() = None;
        *self.steps.lock().unwrap() = 0;
        *self.max_steps.lock().unwrap() = max_steps;
    }

    /// Start a new obligation scope: the next `reset` re-arms the wall-clock
    /// deadline. The step maximum is untouched (it is function-scoped).
    pub fn begin_obligation(&self) {
        *self.deadline.lock().unwrap() = None;
    }

    /// Refill only the step counter; the deadline is deliberately kept.
    /// In `--fast` mode refills are ignored: the function's step total must
    /// stay monotone so the small budget actually bounds the search.
    pub fn refill(&self) {
        if crate::config::fast() {
            return;
        }
        *self.steps.lock().unwrap() = 0;
    }

    /// Count one unit of work; true when the window is exhausted.
    pub fn expired(&self) -> bool {
        if self.deadline().is_some_and(|limit| Instant::now() >= limit) {
            return true;
        }
        let mut steps = self.steps.lock().unwrap();
        let next = steps.saturating_add(1);
        *steps = next;
        next > self.max_steps()
    }

    /// Non-counting check: true when the wall-clock deadline has passed.
    /// Used at loop heads where counting would distort the step budget.
    pub fn wall_expired(&self) -> bool {
        self.deadline().is_some_and(|limit| Instant::now() >= limit)
    }
}

/// A budget window shared between a compatibility session and the contexts
/// built from it. The historical API resets the budget explicitly
/// (`reset_proof_budget`), so a session must share one window across calls
/// instead of each context arming its own.
pub type SharedBudget = std::sync::Arc<Budget>;

/// Session memo shared by compatibility contexts.
pub type SharedMemo = std::sync::Arc<std::sync::Mutex<BTreeMap<u64, bool>>>;

/// Statistics accumulated during one proof.
#[derive(Debug, Default)]
pub struct Stats {
    pub inferences: Cell<usize>,
    pub cache_hits: Cell<usize>,
    pub cache_misses: Cell<usize>,
    pub engines: RefCell<Vec<&'static str>>,
}

/// Everything one proof may read or write.
pub struct ProofCtx<'a> {
    // ── immutable inputs ────────────────────────────────────────────────
    pub facts: &'a [Prop],
    pub goal: &'a Prop,
    pub types: Option<&'a TypeTable>,
    pub defs: &'a BTreeMap<String, (Vec<String>, Term)>,
    pub nat_ty: TypeId,
    pub nat_returning: &'a BTreeSet<String>,
    pub self_term: Option<&'a Term>,
    pub strategy: Strategy,
    /// Currently active strategy (interior mutability mirrors the historical
    /// `with_strategy` scoping: the scheduler installs the strategy for the
    /// duration of one attempt and restores the previous value afterwards).
    pub active_strategy: Cell<Strategy>,
    pub config: &'a ProverConfig,
    /// Predicate-head index over `facts`.
    pub fact_index: FactIndex,
    // ── mutable per-call state ──────────────────────────────────────────
    pub budget: Budget,
    /// Optional shared window (compatibility sessions only); when present the
    /// budget operations alias it.
    pub shared_budget: Option<SharedBudget>,
    /// Protected terms of the current rewrite frame (`with_protected_terms`).
    pub protected_terms: RefCell<Vec<Term>>,
    pub rewrite_steps: Cell<usize>,
    pub rewrite_size: Cell<usize>,
    /// Fresh quantifier counter (replaces the global `AtomicU32`).
    pub fresh_quantifiers: Cell<u32>,
    /// Re-entrancy depth of `fact_instance_prove`.
    pub fact_instance_depth: Cell<usize>,
    /// Re-entrancy flag of the trailing-`∀` matcher.
    pub trailing_active: Cell<bool>,
    /// The failure of the last attempt, surfaced in the outcome.
    pub failure: RefCell<Option<FailureInfo>>,
    pub stats: Stats,
    /// Local, call-scoped memoisation of successful subgoals.
    pub memo: RefCell<BTreeMap<u64, bool>>,
    /// Shared session memo (compatibility contexts only).
    pub shared_memo: Option<SharedMemo>,
    /// Owns the `defs`/`nat_returning` snapshots of a `shared` context.
    #[allow(clippy::type_complexity)]
    leak_guard: Option<(
        std::sync::Arc<BTreeMap<String, (Vec<String>, Term)>>,
        std::sync::Arc<BTreeSet<String>>,
    )>,
}

impl<'a> ProofCtx<'a> {
    pub fn new(config: &'a ProverConfig, task: &ProofTask<'a>) -> Self {
        Self {
            facts: task.facts,
            goal: task.goal,
            types: task.types,
            defs: task.defs,
            nat_ty: task.nat_ty,
            nat_returning: task.nat_returning,
            self_term: task.self_term,
            strategy: task.strategy,
            active_strategy: Cell::new(task.strategy),
            config,
            fact_index: FactIndex::build(task.facts),
            budget: Budget::new(config.budget_ms, config.budget_steps),
            shared_budget: None,
            protected_terms: RefCell::new(Vec::new()),
            rewrite_steps: Cell::new(config.rewrite_steps),
            rewrite_size: Cell::new(config.rewrite_size),
            fresh_quantifiers: Cell::new(0),
            fact_instance_depth: Cell::new(0),
            trailing_active: Cell::new(false),
            failure: RefCell::new(None),
            stats: Stats::default(),
            memo: RefCell::new(BTreeMap::new()),
            shared_memo: None,
            leak_guard: None,
        }
    }

    /// The budget window operations apply to: the shared session window when
    /// present, otherwise this call's own window.
    pub fn active_budget(&self) -> &Budget {
        self.shared_budget.as_deref().unwrap_or(&self.budget)
    }

    /// Memo lookup: shared session memo first, then the call-local memo.
    pub fn memo_get(&self, key: &u64) -> Option<bool> {
        if let Some(shared) = &self.shared_memo {
            if let Some(value) = shared.lock().unwrap().get(key).copied() {
                return Some(value);
            }
        }
        self.memo.borrow().get(key).copied()
    }

    /// Memo store: both the call-local memo and (when present) the shared one.
    pub fn memo_insert(&self, key: u64, value: bool) {
        self.memo.borrow_mut().insert(key, value);
        if let Some(shared) = &self.shared_memo {
            shared.lock().unwrap().insert(key, value);
        }
    }

    /// Attach a shared session memo (compatibility contexts).
    pub fn with_shared_memo(mut self, memo: SharedMemo) -> Self {
        self.shared_memo = Some(memo);
        self
    }

    /// Build a context that reads its budget from `shared` (compatibility
    /// sessions) instead of arming a fresh window.
    #[allow(clippy::too_many_arguments)]
    pub fn shared(
        config: &'a ProverConfig,
        facts: &'a [Prop],
        goal: &'a Prop,
        types: Option<&'a TypeTable>,
        defs: std::sync::Arc<BTreeMap<String, (Vec<String>, Term)>>,
        nat_ty: TypeId,
        nat_returning: std::sync::Arc<BTreeSet<String>>,
        self_term: Option<&'a Term>,
        strategy: Strategy,
        shared: SharedBudget,
    ) -> Self {
        let task = ProofTask {
            facts,
            goal,
            types,
            defs: unsafe { &*std::sync::Arc::as_ptr(&defs) },
            nat_ty,
            nat_returning: unsafe { &*std::sync::Arc::as_ptr(&nat_returning) },
            self_term,
            strategy,
        };
        let mut ctx = Self::new(config, &task);
        ctx.defs = unsafe { &*std::sync::Arc::as_ptr(&defs) };
        ctx.nat_returning = unsafe { &*std::sync::Arc::as_ptr(&nat_returning) };
        ctx.shared_budget = Some(shared);
        // Keep the snapshots alive for the context's lifetime.
        ctx.leak_guard = Some((defs, nat_returning));
        ctx
    }

    pub fn budget_expired(&self) -> bool {
        self.active_budget().expired()
    }

    pub fn wall_budget_expired(&self) -> bool {
        self.active_budget().wall_expired()
    }

    pub fn refill_budget(&self) {
        self.active_budget().refill();
    }

    pub fn reset_budget(&self) {
        self.active_budget().reset(self.config.budget_ms);
    }

    /// Candidate facts for `goal` from the task's own fact slice (same-head
    /// bucket + fallback). Returns `None` when `facts` is not the task slice,
    /// so callers fall back to a direct scan of the derived set.
    pub fn candidates_for(&self, facts: &[Prop], goal: &Prop) -> Option<Vec<Prop>> {
        let same = facts.as_ptr() == self.facts.as_ptr() && facts.len() == self.facts.len();
        if !same {
            return None;
        }
        let key = super::fact_index::head_key(goal);
        Some(
            self.fact_index
                .candidates(key.as_deref())
                .filter_map(|i| facts.get(i).cloned())
                .collect(),
        )
    }

    pub fn fresh_quantifier(&self) -> String {
        let id = self.fresh_quantifiers.get();
        self.fresh_quantifiers.set(id + 1);
        format!("__qv2_{id}")
    }

    pub fn record_failure(&self, failure: FailureInfo) {
        *self.failure.borrow_mut() = Some(failure);
    }

    pub fn take_failure(&self) -> Option<FailureInfo> {
        self.failure.borrow_mut().take()
    }

    pub fn peek_failure(&self) -> Option<FailureInfo> {
        self.failure.borrow().clone()
    }

    /// Enter a rewrite frame with the given limits, restoring the previous
    /// ones on exit.
    pub fn with_rewrite_limits<R>(&self, steps: usize, size: usize, f: impl FnOnce() -> R) -> R {
        let previous_steps = self.rewrite_steps.replace(steps);
        let previous_size = self.rewrite_size.replace(size);
        let result = f();
        self.rewrite_steps.set(previous_steps);
        self.rewrite_size.set(previous_size);
        result
    }

    /// Enter a rewrite frame with the given protected terms.
    pub fn with_protected_terms<R>(&self, terms: &[Term], f: impl FnOnce() -> R) -> R {
        let previous = self.protected_terms.replace(terms.to_vec());
        let result = f();
        *self.protected_terms.borrow_mut() = previous;
        result
    }

    pub fn is_protected_term(&self, term: &Term) -> bool {
        self.protected_terms.borrow().iter().any(|protected| {
            let mut subst = BTreeMap::new();
            crate::prove2::unify_term(term, protected, &mut subst)
        })
    }

    /// Enter `fact_instance_prove`; false when the re-entrancy limit is hit.
    pub fn enter_fact_instance(&self) -> bool {
        if self.fact_instance_depth.get() >= 2 {
            return false;
        }
        self.fact_instance_depth
            .set(self.fact_instance_depth.get() + 1);
        true
    }

    pub fn exit_fact_instance(&self) {
        self.fact_instance_depth
            .set(self.fact_instance_depth.get().saturating_sub(1));
    }

    /// Currently active strategy.
    pub fn current_strategy(&self) -> Strategy {
        self.active_strategy.get()
    }

    /// Run `f` with `strategy` active, restoring the previous value afterwards.
    pub fn with_strategy<R>(&self, strategy: Strategy, f: impl FnOnce() -> R) -> R {
        let previous = self.active_strategy.replace(strategy);
        let result = f();
        self.active_strategy.set(previous);
        result
    }

    /// Whether the experimental V2 fact applicator is enabled.
    pub fn fact_apply_v2_enabled(&self) -> bool {
        self.config.fact_apply_v2
    }

    /// Whether `term` has a type compatible with `ty` in this context. Only
    /// ground facts are consulted: a quantified fact such as
    /// `∀ x. (x : Nat) → …` must never be used to justify `(n : Nat)` for an
    /// `Int` variable during fact instantiation.
    pub fn term_has_type_in(&self, facts: &[Prop], term: &Term, ty: TypeId) -> bool {
        self.term_has_type_in_with(self.types, facts, term, ty, self.facts)
    }

    /// Type discharge with an explicit type table (unit tests pass a default
    /// table while `ctx.types` is `None`).
    pub fn term_has_type_in_with(
        &self,
        types: Option<&TypeTable>,
        facts: &[Prop],
        term: &Term,
        ty: TypeId,
        ctx_facts: &[Prop],
    ) -> bool {
        if types.is_some_and(|types| {
            crate::prove2::type_prove_pub(
                types,
                facts,
                &Prop {
                    kind: PropKind::TypeOf {
                        term: term.clone(),
                        ty,
                    },
                    span: self.goal.span,
                },
            )
        }) {
            return true;
        }
        facts.iter().chain(ctx_facts.iter()).any(|fact| {
            matches!(
                &fact.kind,
                PropKind::TypeOf { term: fact_term, ty: fact_ty }
                    if fact_term == term
                        && types.is_some_and(|types| crate::lower::is_subtype(types, *fact_ty, ty))
            )
        })
    }

    pub fn term_has_type(&self, term: &Term, ty: TypeId) -> bool {
        if self.types.is_some_and(|types| {
            crate::prove2::type_prove_pub(
                types,
                self.facts,
                &Prop {
                    kind: PropKind::TypeOf {
                        term: term.clone(),
                        ty,
                    },
                    span: self.goal.span,
                },
            )
        }) {
            return true;
        }
        self.facts.iter().any(|fact| {
            matches!(
                &fact.kind,
                PropKind::TypeOf { term: fact_term, ty: fact_ty }
                    if fact_term == term
                        && self.types.is_some_and(|types| crate::lower::is_subtype(types, *fact_ty, ty))
            )
        })
    }

    pub fn status_for(&self, proved: bool) -> Status {
        if proved {
            Status::Proved
        } else if self
            .active_budget()
            .deadline()
            .is_some_and(|limit| Instant::now() >= limit)
            || self.active_budget().steps() > self.active_budget().max_steps()
        {
            Status::BudgetExceeded
        } else {
            Status::Exhausted
        }
    }
}

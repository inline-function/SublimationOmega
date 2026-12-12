//! Pure-function prover facade.
//!
//! This module is the single entry point for proof search. Its contract:
//!
//! * **Input** is a [`ProofTask`]: the fact set, the goal, the (read-only) type
//!   table, δ-rules, the `Nat` type id, the `Nat`-returning function names, the
//!   `$` term and the [`Strategy`].
//! * **Output** is an [`Outcome`]: status, optional Farkas certificate, engine
//!   traces, statistics and the failure description.
//! * [`Prover::prove`] takes `&self` and never mutates observable state: its
//!   caches are memoisation only, so deleting them cannot change the result
//!   (see [`cache`]).
//!
//! Everything the search needs is passed down explicitly (see
//! [`context::ProofCtx`]); the prover reads no process-wide mutable state.

pub mod cache;
pub mod config;
pub mod context;
pub mod fact_index;
pub mod outcome;

use std::cell::RefCell;

use subl_ir::{Prop, Term, TypeId, TypeTable};

use crate::prove2::Strategy;

pub use config::{ProverConfig, TraceFlags};
pub use context::ProofCtx;
pub use fact_index::FactIndex;
pub use outcome::{EngineTrace, FailureInfo, FarkasCertificate, Outcome, ProofStats, Status};

/// Complete input of one proof. Every field is borrowed and immutable.
#[derive(Clone, Copy, Debug)]
pub struct ProofTask<'a> {
    pub facts: &'a [Prop],
    pub goal: &'a Prop,
    pub types: Option<&'a TypeTable>,
    /// δ-rules: non-opaque `fun` definitions, `name → (params, body)`.
    pub defs: &'a std::collections::BTreeMap<String, (Vec<String>, Term)>,
    pub nat_ty: TypeId,
    pub nat_returning: &'a std::collections::BTreeSet<String>,
    pub self_term: Option<&'a Term>,
    pub strategy: Strategy,
}

/// A prover instance: immutable configuration plus memoisation caches.
///
/// `prove` only reads `self`; the caches use interior mutability and are
/// guaranteed not to change results (they store successful outcomes only and
/// their keys are fingerprints of the complete input).
pub struct Prover {
    pub(crate) config: ProverConfig,
    pub(crate) cache: RefCell<cache::ProofCache>,
}

impl Prover {
    pub fn new(config: ProverConfig) -> Self {
        Self {
            config,
            cache: RefCell::new(cache::ProofCache::default()),
        }
    }

    pub fn config(&self) -> &ProverConfig {
        &self.config
    }

    /// Prove `task`. Pure with respect to the outside world: no global state is
    /// read or written, and the caches cannot change the answer.
    pub fn prove(&self, task: &ProofTask<'_>) -> Outcome {
        let key = cache::task_key(task);
        if let Some(hit) = self.cache.borrow().get(&key) {
            return hit.with_cache_hit();
        }
        let ctx = ProofCtx::new(&self.config, task);
        let mut outcome = crate::prove2::prove_in_ctx(&ctx, task);
        if outcome.status.is_proved() {
            self.cache.borrow_mut().insert(key, outcome.clone());
        }
        outcome.stats.cache_hits = 0;
        outcome.stats.cache_misses = 1;
        outcome
    }
}

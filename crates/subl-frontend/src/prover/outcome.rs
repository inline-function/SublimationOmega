//! Outcome of one proof attempt: the complete, explicit output of the prover.

use crate::prove2::Strategy;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// The goal was proved.
    Proved,
    /// Search finished without a proof (and without exhausting the budget).
    Exhausted,
    /// The per-obligation budget (wall clock or steps) ran out first.
    BudgetExceeded,
}

impl Status {
    pub fn is_proved(self) -> bool {
        self == Status::Proved
    }
}

/// Farkas certificate for a goal closed by linear arithmetic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FarkasCertificate {
    pub terms: Vec<subl_ir::FarkasTerm>,
    pub contradiction: i128,
    pub integer: bool,
    pub case: Option<String>,
    pub span: subl_ir::Span,
}

/// What one engine did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EngineTrace {
    pub engine: &'static str,
    pub proved: bool,
    pub inferences: usize,
    pub steps: usize,
}

/// Why a proof failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailureInfo {
    pub strategy: Strategy,
    pub facts: usize,
    pub goal: String,
    pub reason: &'static str,
}

/// Work performed by one proof attempt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProofStats {
    pub steps: u64,
    pub inferences: usize,
    pub cache_hits: usize,
    pub cache_misses: usize,
    pub elapsed_ms: u128,
}

/// Complete output of one proof attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub status: Status,
    pub certificate: Option<FarkasCertificate>,
    pub engine_traces: Vec<EngineTrace>,
    pub stats: ProofStats,
    pub failure: Option<FailureInfo>,
}

impl Outcome {
    pub fn proved() -> Self {
        Self {
            status: Status::Proved,
            certificate: None,
            engine_traces: Vec::new(),
            stats: ProofStats::default(),
            failure: None,
        }
    }

    pub fn exhausted(strategy: Strategy, facts: usize, goal: String, reason: &'static str) -> Self {
        Self {
            status: Status::Exhausted,
            certificate: None,
            engine_traces: Vec::new(),
            stats: ProofStats::default(),
            failure: Some(FailureInfo {
                strategy,
                facts,
                goal,
                reason,
            }),
        }
    }

    pub fn budget_exceeded(strategy: Strategy, facts: usize, goal: String) -> Self {
        let mut outcome = Self::exhausted(strategy, facts, goal, "budget exceeded");
        outcome.status = Status::BudgetExceeded;
        outcome
    }

    /// A memoised successful outcome, replayed with a cache hit recorded.
    pub fn with_cache_hit(mut self) -> Self {
        self.stats.cache_hits = 1;
        self.stats.cache_misses = 0;
        self
    }
}

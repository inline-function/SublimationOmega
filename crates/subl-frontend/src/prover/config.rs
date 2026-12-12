//! Pure data configuration of the prover. No environment is read here: the
//! [`ProverConfig::from_env`] constructor is the one place that turns the
//! process environment into configuration, and callers (lowering, CLI, tests)
//! may build a config directly instead.

/// Debug/trace switches. Defaults are all off, so enabling one can only add
/// output, never change a proof.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TraceFlags {
    pub strategy: bool,
    pub proof: bool,
    pub theory: bool,
    pub inst: bool,
    pub inst_match: bool,
    pub inst_eq: bool,
    pub inst_fact: bool,
    pub fact_instance: bool,
    pub fact_instance_retry: bool,
    pub fact_apply_v2: bool,
    pub point: bool,
    pub mfi: bool,
    pub ds: bool,
    pub verify: bool,
}

impl TraceFlags {
    pub fn from_env() -> Self {
        let on = |name: &str| std::env::var_os(name).is_some();
        Self {
            strategy: on("SUBL_STRATEGY_TRACE"),
            proof: on("SUBL_PROOF_TRACE"),
            theory: on("SUBL_THEORY_TRACE"),
            inst: on("SUBL_INST_TRACE"),
            inst_match: on("SUBL_INST_TRACE"),
            inst_eq: on("SUBL_INST_EQ_TRACE"),
            inst_fact: on("SUBL_INST_TRACE"),
            fact_instance: on("SUBL_FI_TRACE"),
            fact_instance_retry: on("SUBL_FI_RETRY"),
            fact_apply_v2: on("SUBL_V2_TRACE"),
            point: on("SUBL_POINT_TRACE"),
            mfi: on("SUBL_MFI_TRACE"),
            ds: on("SUBL_DS_TRACE"),
            verify: on("SUBL_VERIFY_TRACE"),
        }
    }
}

/// Immutable configuration of one prover instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProverConfig {
    /// Wall-clock budget for one obligation, in milliseconds.
    pub budget_ms: u64,
    /// Step budget for one obligation.
    pub budget_steps: u64,
    /// Rewrite step limit used by the definitional rewriter.
    pub rewrite_steps: usize,
    /// Rewrite term-size limit.
    pub rewrite_size: usize,
    /// Enable the experimental V2 fact applicator (sound: it only adds a
    /// fallback pass after the historical matcher failed).
    pub fact_apply_v2: bool,
    pub traces: TraceFlags,
}

impl Default for ProverConfig {
    fn default() -> Self {
        Self {
            budget_ms: 8_000,
            budget_steps: 200_000,
            rewrite_steps: 128,
            rewrite_size: 512,
            fact_apply_v2: false,
            traces: TraceFlags::default(),
        }
    }
}

impl ProverConfig {
    /// Build a configuration from the process environment (and the project
    /// settings already installed in [`crate::config`]).
    pub fn from_env() -> Self {
        Self {
            budget_ms: crate::config::budget_ms(),
            budget_steps: crate::config::budget_steps(),
            fact_apply_v2: std::env::var_os("SUBL_FACT_APPLY_V2").is_some(),
            traces: TraceFlags::from_env(),
            ..Self::default()
        }
    }
}

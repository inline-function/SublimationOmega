//! Strategy registry (S0).
//!
//! The surface names are fixed here so the migration phases S1–S4 can attach
//! wrappers, deprecation warnings, profile checks, and budgets without
//! scattering string literals through the lowerer.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrategyTier {
    Primitive,
    Decision,
    Search,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrategyProfile {
    /// Allowed in the `kernel` profile (foundation modules).
    Kernel,
    /// Only allowed in the `default` profile (application code).
    Default,
}

#[derive(Debug, Clone, Copy)]
pub struct StrategySpec {
    pub name: &'static str,
    pub tier: StrategyTier,
    pub profile: StrategyProfile,
    pub budget_ms: u64,
    /// Old engine-selection or alias names kept during S1–S3.
    pub legacy: bool,
}

pub const STRATEGIES: &[StrategySpec] = &[
    StrategySpec {
        name: "simp",
        tier: StrategyTier::Primitive,
        profile: StrategyProfile::Kernel,
        budget_ms: 8_000,
        legacy: false,
    },
    StrategySpec {
        name: "rw",
        tier: StrategyTier::Primitive,
        profile: StrategyProfile::Kernel,
        budget_ms: 4_000,
        legacy: false,
    },
    StrategySpec {
        name: "ring",
        tier: StrategyTier::Decision,
        profile: StrategyProfile::Kernel,
        budget_ms: 8_000,
        legacy: false,
    },
    StrategySpec {
        name: "linarith",
        tier: StrategyTier::Decision,
        profile: StrategyProfile::Kernel,
        budget_ms: 8_000,
        legacy: false,
    },
    StrategySpec {
        name: "omega",
        tier: StrategyTier::Decision,
        profile: StrategyProfile::Kernel,
        budget_ms: 8_000,
        legacy: false,
    },
    StrategySpec {
        name: "decide",
        tier: StrategyTier::Decision,
        profile: StrategyProfile::Kernel,
        budget_ms: 8_000,
        legacy: false,
    },
    StrategySpec {
        name: "cases",
        tier: StrategyTier::Primitive,
        profile: StrategyProfile::Kernel,
        budget_ms: 8_000,
        legacy: false,
    },
    StrategySpec {
        name: "induction",
        tier: StrategyTier::Primitive,
        profile: StrategyProfile::Kernel,
        budget_ms: 8_000,
        legacy: false,
    },
    StrategySpec {
        name: "inst",
        tier: StrategyTier::Search,
        profile: StrategyProfile::Kernel,
        budget_ms: 8_000,
        legacy: false,
    },
    StrategySpec {
        name: "apply",
        tier: StrategyTier::Search,
        profile: StrategyProfile::Kernel,
        budget_ms: 8_000,
        legacy: false,
    },
    StrategySpec {
        name: "auto",
        tier: StrategyTier::Search,
        profile: StrategyProfile::Default,
        budget_ms: 8_000,
        legacy: false,
    },
    StrategySpec {
        name: "blast",
        tier: StrategyTier::Search,
        profile: StrategyProfile::Default,
        budget_ms: 8_000,
        legacy: false,
    },
    // SINGLE-EXPR §9.1 additions: no-search primitives, kernel-allowed.
    StrategySpec {
        name: "contradiction",
        tier: StrategyTier::Decision,
        profile: StrategyProfile::Kernel,
        budget_ms: 8_000,
        legacy: false,
    },
    StrategySpec {
        name: "split",
        tier: StrategyTier::Primitive,
        profile: StrategyProfile::Kernel,
        budget_ms: 8_000,
        legacy: false,
    },
    StrategySpec {
        name: "intro",
        tier: StrategyTier::Primitive,
        profile: StrategyProfile::Kernel,
        budget_ms: 8_000,
        legacy: false,
    },
    StrategySpec {
        name: "exact",
        tier: StrategyTier::Primitive,
        profile: StrategyProfile::Kernel,
        budget_ms: 8_000,
        legacy: false,
    },
];

pub fn find_strategy(name: &str) -> Option<&'static StrategySpec> {
    STRATEGIES.iter().find(|spec| spec.name == name)
}

pub fn allowed_in_profile(name: &str, kernel: bool) -> bool {
    find_strategy(name)
        .is_some_and(|spec| !kernel || matches!(spec.profile, StrategyProfile::Kernel))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn names_are_unique_and_target_surface_is_present() {
        let mut seen = BTreeSet::new();
        for spec in STRATEGIES {
            assert!(seen.insert(spec.name), "duplicate strategy {}", spec.name);
            assert!(spec.budget_ms > 0, "zero budget for {}", spec.name);
        }
        for name in [
            "simp",
            "rw",
            "ring",
            "linarith",
            "omega",
            "decide",
            "cases",
            "induction",
            "inst",
            "apply",
            "auto",
            "blast",
            "contradiction",
            "split",
            "intro",
            "exact",
        ] {
            assert!(
                find_strategy(name).is_some(),
                "missing target strategy {name}"
            );
        }
    }

    #[test]
    fn kernel_profile_excludes_search_strategies() {
        assert!(allowed_in_profile("inst", true));
        assert!(allowed_in_profile("simp", true));
        assert!(!allowed_in_profile("auto", true));
        assert!(!allowed_in_profile("blast", true));
        assert!(allowed_in_profile("auto", false));
    }

    #[test]
    fn legacy_names_are_removed() {
        for name in ["peano", "forward", "backward", "resolution", "induct"] {
            assert!(
                find_strategy(name).is_none(),
                "legacy strategy {name} still registered"
            );
        }
    }

    #[test]
    fn dispatch_names_are_registered() {
        // Keep this list in sync with `StmtAst::Strategy` lowering.
        for name in [
            "simp",
            "rw",
            "inst",
            "apply",
            "ring",
            "linarith",
            "omega",
            "decide",
            "auto",
            "cases",
            "induction",
            "blast",
            "contradiction",
            "split",
            "intro",
            "exact",
        ] {
            assert!(
                find_strategy(name).is_some(),
                "unregistered dispatch name {name}"
            );
        }
    }
}

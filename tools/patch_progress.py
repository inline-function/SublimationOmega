"""Add proof-progress counters/events to the lowerer (SINGLE-EXPR progress)."""
import pathlib
import re

p = pathlib.Path("crates/subl-frontend/src/lower.rs")
s = p.read_text(encoding="utf-8")


def sub_once(old, new):
    global s
    assert old in s, old[:80]
    s = s.replace(old, new, 1)


# 1) Lowerer fields
sub_once(
    """    kernel_modules: &'a [String],
    module_names: &'a BTreeSet<String>,
    proof_cache_ns: u64,
}""",
    """    kernel_modules: &'a [String],
    module_names: &'a BTreeSet<String>,
    proof_cache_ns: u64,
    /// Live proof-progress counters (see `ProofProgress`).
    proof_progress: ProofProgress,
}

/// Proof progress: the denominator is estimated dynamically from the average
/// obligations per started function, since obligations are produced lazily.
#[derive(Clone, Copy, Debug, Default)]
struct ProofProgress {
    produced: u64,
    proved: u64,
    failed: u64,
    cached: u64,
    functions_started: u64,
    total_functions: u64,
    /// Highest estimate seen; the bar never moves backwards.
    peak_estimate: u64,
}

impl ProofProgress {
    fn started(&mut self) {
        self.functions_started += 1;
    }

    /// Record the completion of one obligation and return
    /// `(proved, failed, cached, estimate)`.
    fn record(&mut self, status: ObligationStatus) -> (u64, u64, u64, u64) {
        self.produced += 1;
        match status {
            ObligationStatus::Proved => self.proved += 1,
            ObligationStatus::Cached => {
                self.proved += 1;
                self.cached += 1;
            }
            ObligationStatus::Failed => self.failed += 1,
        }
        let avg = self.produced / self.functions_started.max(1);
        let remaining = self.total_functions.saturating_sub(self.functions_started);
        let estimate = (self.produced + remaining * avg).max(self.produced);
        self.peak_estimate = self.peak_estimate.max(estimate);
        (self.proved, self.failed, self.cached, self.peak_estimate)
    }

    fn done(&mut self) -> String {
        format!(
            "proved={} failed={} cached={} obligations={}/≈{} functions={}/{}",
            self.proved,
            self.failed,
            self.cached,
            self.produced,
            self.peak_estimate,
            self.functions_started,
            self.total_functions
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ObligationStatus {
    Proved,
    Failed,
    Cached,
}""",
)

# 2) constructor field
sub_once(
    """            kernel_modules: &kernel_modules,
            module_names: &module_names,
            proof_cache_ns,
        };""",
    """            kernel_modules: &kernel_modules,
            module_names: &module_names,
            proof_cache_ns,
            proof_progress: ProofProgress {
                total_functions: ast.funs.len() as u64,
                ..ProofProgress::default()
            },
        };""",
)

# 3) lower_function start counter
sub_once(
    """    fn lower_function(&mut self, fun: &FunAst, sig: &FunSig) {
        let progress_start = std::time::Instant::now();""",
    """    fn lower_function(&mut self, fun: &FunAst, sig: &FunSig) {
        self.proof_progress.started();
        let progress_start = std::time::Instant::now();""",
)

# 4) check_obligation: instrument all three return paths
sub_once(
    """        let goal = &self.desugar_angle_custom(goal);
        let key = self.obligation_key(kind, goal);
        if let Some((result, source)) = self.obligations.lookup(&key) {""",
    """        let goal = &self.desugar_angle_custom(goal);
        let key = self.obligation_key(kind, goal);
        crate::config::event(
            "obligation-start",
            format!("{kind:?} {}", prop_brief(goal)),
        );
        if let Some((result, source)) = self.obligations.lookup(&key) {""",
)
sub_once(
    """                result,
                key,
                Some(source),
            );
            return result;
        }""",
    """                result,
                key,
                Some(source),
            );
            let status = if result {
                ObligationStatus::Cached
            } else {
                ObligationStatus::Failed
            };
            self.proof_progress.record(status);
            crate::config::event("obligation-done", self.proof_progress.done());
            return result;
        }""",
)
sub_once(
    """        // Persistent cache: identical source + identical obligation key means
        // the previous successful proof is still valid.
        if proof_cache_lookup(self.proof_cache_ns, &key) == Some(true) {
            let dependencies = self.obligation_dependencies();
            self.obligations.record(
                kind,
                format!("{:?}", goal.kind),
                Some(span),
                dependencies,
                true,
                key,
                None,
            );
            return true;
        }""",
    """        // Persistent cache: identical source + identical obligation key means
        // the previous successful proof is still valid.
        if proof_cache_lookup(self.proof_cache_ns, &key) == Some(true) {
            let dependencies = self.obligation_dependencies();
            self.obligations.record(
                kind,
                format!("{:?}", goal.kind),
                Some(span),
                dependencies,
                true,
                key,
                None,
            );
            self.proof_progress.record(ObligationStatus::Cached);
            crate::config::event("obligation-done", self.proof_progress.done());
            return true;
        }""",
)
sub_once(
    """        crate::config::event(
            if result {
                "obligation-ok"
            } else {
                "obligation-fail"
            },
            format!(
                "{:?} {}ms {:?}",
                kind,
                crate::config::ms(progress_start),
                prop_brief(goal)
            ),
        );
        result
    }""",
    """        crate::config::event(
            if result {
                "obligation-ok"
            } else {
                "obligation-fail"
            },
            format!(
                "{:?} {}ms {:?}",
                kind,
                crate::config::ms(progress_start),
                prop_brief(goal)
            ),
        );
        self.proof_progress.record(if result {
            ObligationStatus::Proved
        } else {
            ObligationStatus::Failed
        });
        crate::config::event("obligation-done", self.proof_progress.done());
        result
    }""",
)

p.write_text(s, encoding="utf-8")
print("lower progress patch ok")

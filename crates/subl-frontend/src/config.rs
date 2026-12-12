//! Runtime knobs shared by the frontend: proof budget and progress reporting.
//!
//! Both are *opt-in*: the defaults here are exactly the historical behaviour
//! (8 s deadline, 200k steps, no progress output), so enabling them can never
//! change an existing proof.
//!
//! Sources, in decreasing priority:
//!   1. command-line flags (`check --budget-ms … --steps … --progress`)
//!   2. environment (`SUBL_PROOF_BUDGET_MS`, `SUBL_PROOF_STEPS`, `SUBL_PROGRESS`)
//!   3. project `.settings` (`budget <ms>`, `steps <n>`)
//!   4. defaults

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const DEFAULT_BUDGET_MS: u64 = 8_000;
const DEFAULT_BUDGET_STEPS: u64 = 200_000;

/// `--fast`: a proof that cannot be found within a very small budget is
/// reported as an error instead of consuming the default budget.
pub const FAST_BUDGET_MS: u64 = 100;
pub const FAST_BUDGET_STEPS: u64 = 5_000;

static BUDGET_MS: AtomicU64 = AtomicU64::new(DEFAULT_BUDGET_MS);
static BUDGET_STEPS: AtomicU64 = AtomicU64::new(DEFAULT_BUDGET_STEPS);
/// `--unlimited`: no wall-clock or step ceiling (only an explicit interrupt
/// stops the search).
static UNLIMITED: AtomicBool = AtomicBool::new(false);
/// `--fast`: true when the fast profile is active (for diagnostics).
static FAST: AtomicBool = AtomicBool::new(false);
static PROGRESS: AtomicBool = AtomicBool::new(false);

fn env_u64(name: &str) -> Option<u64> {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value > 0)
}

/// Wall-clock budget for one obligation / strategy statement, in milliseconds.
pub fn budget_ms() -> u64 {
    if unlimited() {
        return u64::MAX / 4;
    }
    env_u64("SUBL_PROOF_BUDGET_MS").unwrap_or_else(|| BUDGET_MS.load(Ordering::Relaxed))
}

/// Step budget for one obligation / strategy statement.
pub fn budget_steps() -> u64 {
    if unlimited() {
        return u64::MAX / 4;
    }
    env_u64("SUBL_PROOF_STEPS").unwrap_or_else(|| BUDGET_STEPS.load(Ordering::Relaxed))
}

pub fn unlimited() -> bool {
    UNLIMITED.load(Ordering::Relaxed)
}

pub fn fast() -> bool {
    FAST.load(Ordering::Relaxed)
}

/// Apply `--fast` / `--unlimited`. The two are mutually exclusive
/// (`--unlimited` wins if both are somehow set).
pub fn set_mode(fast: bool, unlimited: bool) {
    if unlimited {
        UNLIMITED.store(true, Ordering::Relaxed);
        FAST.store(false, Ordering::Relaxed);
    } else if fast {
        FAST.store(true, Ordering::Relaxed);
        UNLIMITED.store(false, Ordering::Relaxed);
        BUDGET_MS.store(FAST_BUDGET_MS, Ordering::Relaxed);
        BUDGET_STEPS.store(FAST_BUDGET_STEPS, Ordering::Relaxed);
        CLI_MS.store(true, Ordering::Relaxed);
        CLI_STEPS.store(true, Ordering::Relaxed);
    }
}

static CLI_MS: AtomicBool = AtomicBool::new(false);
static CLI_STEPS: AtomicBool = AtomicBool::new(false);

// ── Nat-returning functions ───────────────────────────────────────────────
// Applications of these are non-negative (`0 ≤ f(args)`), which the linear
// arithmetic engine needs and cannot derive from ground type facts when `f` is
// generic (`listLength`). Registration happens during lowering from the
// declared return type, so it is sound: the function really returns `Nat`.

thread_local! {
    static NAT_RETURNING: std::cell::RefCell<std::collections::BTreeSet<String>> =
        const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

pub fn register_nat_returning(name: &str) {
    NAT_RETURNING.with(|set| {
        set.borrow_mut().insert(name.to_string());
    });
}

pub fn clear_nat_returning() {
    NAT_RETURNING.with(|set| set.borrow_mut().clear());
}

pub fn is_nat_returning(name: &str) -> bool {
    NAT_RETURNING.with(|set| set.borrow().contains(name))
}

/// Snapshot of all currently registered Nat-returning names.
pub fn nat_returning_snapshot() -> std::collections::BTreeSet<String> {
    NAT_RETURNING.with(|set| set.borrow().clone())
}

/// Set the default budget from project settings (`.settings`). Fields pinned by
/// the command line are left alone.
pub fn set_budget(ms: Option<u64>, steps: Option<u64>) {
    if let Some(ms) = ms.filter(|value| *value > 0) {
        if !CLI_MS.load(Ordering::Relaxed) {
            BUDGET_MS.store(ms, Ordering::Relaxed);
        }
    }
    if let Some(steps) = steps.filter(|value| *value > 0) {
        if !CLI_STEPS.load(Ordering::Relaxed) {
            BUDGET_STEPS.store(steps, Ordering::Relaxed);
        }
    }
}

/// Command-line budget: pins only the fields that were actually given.
pub fn set_budget_cli(ms: Option<u64>, steps: Option<u64>) {
    if let Some(ms) = ms.filter(|value| *value > 0) {
        CLI_MS.store(true, Ordering::Relaxed);
        BUDGET_MS.store(ms, Ordering::Relaxed);
    }
    if let Some(steps) = steps.filter(|value| *value > 0) {
        CLI_STEPS.store(true, Ordering::Relaxed);
        BUDGET_STEPS.store(steps, Ordering::Relaxed);
    }
}

/// Enable/disable the live progress stream (stderr, one event per line).
pub fn set_progress(enabled: bool) {
    PROGRESS.store(enabled, Ordering::Relaxed);
}

pub fn progress_enabled() -> bool {
    PROGRESS.load(Ordering::Relaxed) || std::env::var_os("SUBL_PROGRESS").is_some()
}

static PROGRESS_BAR: AtomicBool = AtomicBool::new(false);

/// Enable the rendered progress bar (in addition to the raw event stream).
/// The bar redraws one line in place, so it is meant for an interactive
/// terminal; redirecting stderr still yields readable lines.
pub fn set_progress_bar(enabled: bool) {
    PROGRESS_BAR.store(enabled, Ordering::Relaxed);
}

fn progress_bar_enabled() -> bool {
    PROGRESS_BAR.load(Ordering::Relaxed)
}

fn render_bar(proved: u64, estimate: u64, failed: u64, cached: u64) -> String {
    const WIDTH: usize = 20;
    let estimate = estimate.max(1);
    let filled = ((WIDTH as u64) * proved / estimate).min(WIDTH as u64) as usize;
    let bar: String = "█".repeat(filled) + &"░".repeat(WIDTH - filled);
    let fail = if failed > 0 {
        format!(" failed={failed}")
    } else {
        String::new()
    };
    format!("proof [{bar}] {proved}/≈{estimate}{fail} cached={cached}")
}

/// Emit one progress event. Format is stable and line-oriented so a TUI/GUI can
/// consume it without knowing the checker's internals:
///
/// ```text
/// [progress] <tag>\t<detail>
/// ```
pub fn event(tag: &str, detail: impl AsRef<str>) {
    if !progress_enabled() {
        return;
    }
    let detail = detail.as_ref();
    eprintln!("[progress] {tag}\t{detail}");
    if progress_bar_enabled() && tag == "obligation-done" {
        // detail: proved=N failed=K cached=C obligations=P/≈E functions=a/b
        let field = |name: &str| -> Option<u64> {
            detail
                .split_whitespace()
                .find_map(|part| part.strip_prefix(name)?.parse().ok())
        };
        let (Some(proved), Some(failed), Some(cached)) =
            (field("proved="), field("failed="), field("cached="))
        else {
            return;
        };
        let estimate = detail
            .split_whitespace()
            .find_map(|part| part.split_once("/≈").map(|(_, right)| right))
            .and_then(|right| right.parse().ok())
            .unwrap_or(proved);
        eprint!("\r\x1b[2K{}", render_bar(proved, estimate, failed, cached));
    }
}

/// Format a duration for progress lines.
pub fn ms(start: std::time::Instant) -> u128 {
    start.elapsed().as_millis()
}

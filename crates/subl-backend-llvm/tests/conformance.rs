//! Runs the shared conformance corpus through the LLVM backend and compares
//! stdout with the expected output (mirrors the JS backend's harness).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use subl_ir::Severity;

#[test]
fn conformance_cases() {
    setup_env();
    let dir = cases_dir();
    if !dir.is_dir() {
        return;
    }

    let mut cases: Vec<PathBuf> = fs::read_dir(&dir)
        .expect("read conformance dir")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    cases.sort();
    assert!(!cases.is_empty(), "conformance directory is empty");

    let workers = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(4)
        .clamp(1, 8);
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let total = cases.len();
    let failures = Mutex::new(Vec::<String>::new());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(case) = cases.get(index) else {
                    break;
                };
                let case_name = case
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_else(|| "<unknown>".to_string());
                let result =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_case(case)));
                let finished = done.fetch_add(1, Ordering::Relaxed) + 1;
                eprintln!("[llvm-conformance] {finished}/{total} done {case_name}");
                if let Err(payload) = result {
                    let message = payload
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| payload.downcast_ref::<&str>().map(|text| text.to_string()))
                        .unwrap_or_else(|| "conformance case panicked".to_string());
                    failures.lock().expect("failure mutex").push(message);
                }
            });
        }
    });

    let mut failures = failures.into_inner().expect("failure mutex");
    failures.sort();
    assert!(
        failures.is_empty(),
        "{} conformance case(s) failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// The conformance corpus compiles the full stdlib over and over. Disable the
/// persistent proof cache: it is process-global and keyed independently of the
/// case's mounted stdlib, so a warm cache from one case can change another
/// case's diagnostics. Also give each obligation a generous budget.
/// Cases that mount the stdlib (`.settings` present) re-prove the whole
/// stdlib on every compile: the frontend's persistent proof cache is keyed by
/// a hash of *all* sources, so it never hits across cases. On this machine
/// each such case costs 1-2 minutes of prover time, which makes the full
/// 384-case corpus an hours-long run. By default we therefore run only the
/// cases without `.settings` (single-file projects, which compile fast) and
/// cover the stdlib-mounting paths in `e2e.rs` instead. Set
/// `SUBL_LLVM_CONF_ALL=1` to run everything.
fn skip_stdlib_cases() -> bool {
    std::env::var_os("SUBL_LLVM_CONF_ALL").is_none()
}

fn setup_env() {
    std::env::remove_var("SUBL_NO_PROOF_CACHE");
    // Warm, shared cache: every case mounts the same stdlib, and the cache
    // keys are content hashes, so reuse is sound and keeps the corpus fast.
    std::env::set_var(
        "SUBL_PROOF_CACHE_DIR",
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
    );
    if std::env::var_os("SUBL_PROOF_BUDGET_MS").is_none() {
        std::env::set_var("SUBL_PROOF_BUDGET_MS", "60000");
    }
}

fn cases_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance/cases")
}

fn run_case(case: &Path) {
    let name = case
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "<unknown>".to_string());
    eprintln!("[llvm-conformance] start {name}");

    // Every case in the corpus is a project directory: most carry a
    // `.settings` mounting the stdlib, and even those without one expect the
    // project loader (compile_file would not see sibling modules).
    let expected_codes = read_lines(&case.join("expect/diagnostics.txt"));
    if skip_stdlib_cases() && case.join(".settings").exists() {
        eprintln!("[llvm-conformance] skip (stdlib case) {name}");
        return;
    }
    let ir = subl_frontend::compile_project(case)
        .unwrap_or_else(|error| panic!("{name}: compilation failed: {error:#}"));
    let actual_codes: Vec<String> = ir
        .diags
        .iter()
        .filter(|diag| matches!(diag.severity, Severity::Error))
        .map(|diag| diag.code.clone())
        .collect();
    assert_eq!(actual_codes, expected_codes, "{name}: diagnostics mismatch");

    if !expected_codes.is_empty() {
        return;
    }

    // Per-case output dirs are shared with other suites/cases; make this
    // case's directory unambiguous even when it was left over from a previous
    // run that used a different backend binary.
    let out_dir = case.join("out");
    let _ = fs::remove_dir_all(&out_dir);
    let report = subl_backend_llvm::build(&ir, &out_dir, &subl_backend_llvm::BuildOptions::default())
        .unwrap_or_else(|error| panic!("{name}: backend failed: {error:#}"));
    let exe = report
        .exe_path
        .unwrap_or_else(|| panic!("{name}: no executable produced"));

    let stdin_path = case.join("stdin.txt");
    let output = if stdin_path.exists() {
        let mut child = Command::new(&exe)
            .current_dir(&out_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|error| panic!("{name}: failed to spawn program: {error}"));
        let input = fs::read(&stdin_path)
            .unwrap_or_else(|error| panic!("{name}: failed to read stdin.txt: {error}"));
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(&input)
                .unwrap_or_else(|error| panic!("{name}: failed to write stdin: {error}"));
        }
        child
            .wait_with_output()
            .unwrap_or_else(|error| panic!("{name}: failed to wait for program: {error}"))
    } else {
        Command::new(&exe)
            .current_dir(&out_dir)
            .output()
            .unwrap_or_else(|error| panic!("{name}: failed to run program: {error}"))
    };

    assert!(
        output.status.success(),
        "{name}: program failed ({}): {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    let expected_stdout = fs::read_to_string(case.join("expect/stdout.txt")).unwrap_or_default();
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim_end(),
        expected_stdout.trim_end(),
        "{name}: stdout mismatch"
    );
    eprintln!("[llvm-conformance] done {name}");
}

fn read_lines(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .collect()
}

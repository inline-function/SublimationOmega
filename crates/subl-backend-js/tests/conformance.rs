use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use subl_ir::Severity;

#[test]
fn conformance_cases() {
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

    // Each conformance case is an independent compilation/emission/node run.
    // Run a bounded number in parallel to keep the suite practical while
    // leaving headroom for node subprocesses.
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
                eprintln!("[conformance] {finished}/{total} done {case_name}");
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

fn cases_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance/cases")
}

fn run_case(case: &Path) {
    let name = case
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "<unknown>".to_string());
    eprintln!("[conformance] start {name}");

    let ir = if case.join(".settings").exists() {
        subl_frontend::compile_project(case)
    } else {
        let entry = if case.join("main.subl").exists() {
            case.join("main.subl")
        } else if case.join("main.subs").exists() {
            case.join("main.subs")
        } else {
            panic!("{name}: expected main.subl or main.subs");
        };
        subl_frontend::compile_file(&entry)
    }
    .unwrap_or_else(|error| panic!("{name}: compilation failed: {error:#}"));

    let expected_codes = read_lines(&case.join("expect/diagnostics.txt"));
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

    let out_dir = case.join("out");
    let _ = fs::remove_dir_all(&out_dir);
    subl_backend_js::emit(&ir, &out_dir)
        .unwrap_or_else(|error| panic!("{name}: backend failed: {error:#}"));

    let mut command = Command::new("node");
    command
        .arg(out_dir.join("main.mjs"))
        .current_dir(&out_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let stdin_path = case.join("stdin.txt");
    let output = if stdin_path.exists() {
        command.stdin(Stdio::piped());
        let mut child = command
            .spawn()
            .unwrap_or_else(|error| panic!("{name}: failed to spawn node: {error}"));
        let input = fs::read(&stdin_path)
            .unwrap_or_else(|error| panic!("{name}: failed to read stdin.txt: {error}"));
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(&input)
                .unwrap_or_else(|error| panic!("{name}: failed to write stdin: {error}"));
        }
        child
            .wait_with_output()
            .unwrap_or_else(|error| panic!("{name}: failed to wait for node: {error}"))
    } else {
        command
            .output()
            .unwrap_or_else(|error| panic!("{name}: failed to run node: {error}"))
    };

    assert!(
        output.status.success(),
        "{name}: node failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let expected_stdout = fs::read_to_string(case.join("expect/stdout.txt")).unwrap_or_default();
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim_end(),
        expected_stdout.trim_end(),
        "{name}: stdout mismatch"
    );
    eprintln!("[conformance] done {name}");
}

fn read_lines(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .collect()
}

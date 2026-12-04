use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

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
    for case in cases {
        run_case(&case);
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

    let output = Command::new("node")
        .arg(out_dir.join("main.mjs"))
        .output()
        .unwrap_or_else(|error| panic!("{name}: failed to run node: {error}"));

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
}

fn read_lines(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .collect()
}

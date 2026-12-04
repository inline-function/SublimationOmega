use std::fs;
use std::process::Command;

use subl_ir::Severity;

#[test]
fn hello_world_runs_end_to_end() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = dir.path().join("hello.subl");
    fs::write(&source, "fun main(): IO[Null] = print(\"hello\")").expect("write source");

    let ir = subl_frontend::compile_file(&source).expect("compile");
    let errors: Vec<_> = ir
        .diags
        .iter()
        .filter(|diag| matches!(diag.severity, Severity::Error))
        .collect();
    assert!(errors.is_empty(), "unexpected diagnostics: {errors:?}");

    let out = dir.path().join("dist");
    subl_backend_js::emit(&ir, &out).expect("emit js");

    let output = Command::new("node")
        .arg(out.join("main.mjs"))
        .output()
        .expect("run node");

    assert!(
        output.status.success(),
        "node failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hello");
}

#[test]
fn unknown_function_is_a_diagnostic() {
    let ir = subl_frontend::compile_source("bad.subl", "fun main(): IO[Null] = nope(\"hello\")")
        .expect("compile");

    assert!(ir.diags.iter().any(|diag| diag.code == "E-NAME-UNKNOWN"));
}

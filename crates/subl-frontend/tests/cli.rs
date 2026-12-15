//! End-to-end CLI coverage: check / emit / dump / axioms / profiles / diverges.

use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_subl-frontend"))
}

fn write(dir: &Path, relative: &str, text: &str) -> PathBuf {
    let path = dir.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create parent dir");
    }
    std::fs::write(&path, text).expect("write file");
    path
}

fn run(args: &[&str]) -> (bool, String, String) {
    let output = Command::new(bin())
        .args(args)
        .output()
        .expect("run subl-frontend binary");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

#[test]
fn check_accepts_a_well_typed_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = write(dir.path(), "main.subl", "fun main(): IO[Null] = print(\"ok\")\n");
    let (success, stdout, stderr) = run(&["check", file.to_str().unwrap()]);
    assert!(success, "check failed: {stdout} {stderr}");
    assert!(stdout.contains("ok:"), "stdout: {stdout}");
}

#[test]
fn check_rejects_a_type_error_with_exit_code_1() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = write(
        dir.path(),
        "main.subl",
        "fun f(x: Nat): Nat = \"oops\"\nfun main(): IO[Null] = print(\"x\")\n",
    );
    let (success, _stdout, stderr) = run(&["check", file.to_str().unwrap()]);
    assert!(!success);
    assert!(stderr.contains("E-TYPE-MISMATCH"), "stderr: {stderr}");
}

#[test]
fn check_accepts_a_project_directory() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(dir.path(), ".settings", "mount tool\n");
    write(dir.path(), "main.subl", "fun main(): IO[Null] = print(toStr(tool::six(2)))\n");
    write(dir.path(), "tool/math.subl", "fun six(n: Nat): Nat = n * 6\n");
    let (success, stdout, stderr) = run(&["check", dir.path().to_str().unwrap()]);
    assert!(success, "check project failed: {stdout} {stderr}");
}

#[test]
fn check_reports_exit_code_2_for_a_missing_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("nope.subl");
    let output = Command::new(bin())
        .args(["check", missing.to_str().unwrap()])
        .output()
        .expect("run subl-frontend binary");
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn emit_writes_a_sir_file_and_a_dump() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = write(dir.path(), "main.subl", "fun main(): IO[Null] = print(\"ok\")\n");
    let out = dir.path().join("main.sir");
    let dump_path = dir.path().join("main.dump");
    let (success, stdout, stderr) = run(&[
        "emit",
        file.to_str().unwrap(),
        "-o",
        out.to_str().unwrap(),
        "--dump-ir",
        dump_path.to_str().unwrap(),
    ]);
    assert!(success, "emit failed: {stdout} {stderr}");
    assert!(out.exists(), "IR package should be written");
    assert!(dump_path.exists(), "dump should be written");
    let dump_text = std::fs::read_to_string(&dump_path).expect("read dump");
    assert!(dump_text.starts_with("Sublimation Omega IR\n"), "{dump_text}");
}

#[test]
fn emit_twice_is_byte_identical() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = write(
        dir.path(),
        "main.subl",
        "struct Pair(a: Nat, b: Bool)\nfun main(): IO[Null] = print(toStr(1 + 2))\n",
    );
    let first = dir.path().join("first.sir");
    let second = dir.path().join("second.sir");
    for out in [&first, &second] {
        let (success, stdout, stderr) = run(&["emit", file.to_str().unwrap(), "-o", out.to_str().unwrap()]);
        assert!(success, "emit failed: {stdout} {stderr}");
    }
    assert_eq!(
        std::fs::read(&first).expect("read first"),
        std::fs::read(&second).expect("read second"),
    );
}

#[test]
fn emit_refuses_a_file_with_errors_and_writes_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = write(
        dir.path(),
        "bad.subl",
        "fun f(x: Nat): Nat = \"oops\"\nfun main(): IO[Null] = print(\"x\")\n",
    );
    let out = dir.path().join("bad.sir");
    let (success, _stdout, stderr) = run(&["emit", file.to_str().unwrap(), "-o", out.to_str().unwrap()]);
    assert!(!success);
    assert!(stderr.contains("E-TYPE-MISMATCH"), "stderr: {stderr}");
    assert!(!out.exists(), "no IR should be emitted on error");
}

#[test]
fn dump_prints_an_existing_ir_package() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = write(dir.path(), "main.subl", "fun main(): IO[Null] = print(\"ok\")\n");
    let out = dir.path().join("main.sir");
    let (success, _stdout, stderr) =
        run(&["emit", file.to_str().unwrap(), "-o", out.to_str().unwrap()]);
    assert!(success, "emit failed: {stderr}");

    let (success, stdout, stderr) = run(&["dump", out.to_str().unwrap()]);
    assert!(success, "dump failed: {stderr}");
    assert!(stdout.starts_with("Sublimation Omega IR\n"), "stdout: {stdout}");
}

#[test]
fn dump_is_stable_across_two_runs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = write(dir.path(), "main.subl", "fun main(): IO[Null] = print(\"ok\")\n");
    let out = dir.path().join("main.sir");
    let dump_path = dir.path().join("main.dump");
    let (success, _stdout, stderr) = run(&[
        "emit",
        file.to_str().unwrap(),
        "-o",
        out.to_str().unwrap(),
        "--dump-ir",
        dump_path.to_str().unwrap(),
    ]);
    assert!(success, "emit failed: {stderr}");

    let (_, first, _) = run(&["dump", out.to_str().unwrap()]);
    let (_, second, _) = run(&["dump", out.to_str().unwrap()]);
    assert_eq!(first, second);
    assert_eq!(first, std::fs::read_to_string(&dump_path).expect("read dump"));
}

#[test]
fn axioms_lists_top_level_axioms() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = write(
        dir.path(),
        "main.subl",
        "axiom p\naxiom q → r\nfun main(): IO[Null] = print(\"ok\")\n",
    );
    let (success, stdout, stderr) = run(&["axioms", file.to_str().unwrap()]);
    assert!(success, "axioms failed: {stderr}");
    assert!(stdout.contains("axioms: 2"), "stdout: {stdout}");
}

#[test]
fn axioms_reports_zero_for_a_plain_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = write(dir.path(), "main.subl", "fun main(): IO[Null] = print(\"ok\")\n");
    let (success, stdout, stderr) = run(&["axioms", file.to_str().unwrap()]);
    assert!(success, "axioms failed: {stderr}");
    assert!(stdout.contains("axioms: 0"), "stdout: {stdout}");
}

#[test]
fn diverges_lists_diverging_functions() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = write(
        dir.path(),
        "main.subl",
        "@diverges fun loop(n: Nat): IO[Null] = loop(n + 1)\nfun main(): IO[Null] = print(\"ok\")\n",
    );
    let (success, stdout, stderr) = run(&["diverges", file.to_str().unwrap()]);
    assert!(success, "diverges failed: {stderr}");
    assert!(stdout.contains("diverges: 1"), "stdout: {stdout}");
    assert!(stdout.contains("loop"), "stdout: {stdout}");
}

#[test]
fn profiles_gate_search_strategies_in_kernel_modules() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(dir.path(), ".settings", "profile kernel\n");
    write(
        dir.path(),
        "main.subl",
        "fun main(): IO[Null] = do {\n  axiom p\n  #auto[p]\n  print(\"ok\")\n}\n",
    );
    let (success, stdout, stderr) = run(&["profiles", dir.path().to_str().unwrap()]);
    assert!(!success, "kernel profile must reject #auto: {stdout} {stderr}");
    assert!(stdout.contains("out-of-profile"), "stdout: {stdout}");
}

#[test]
fn profiles_accept_kernel_strategies_in_kernel_modules() {
    let dir = tempfile::tempdir().expect("tempdir");
    write(dir.path(), ".settings", "profile kernel\n");
    write(
        dir.path(),
        "main.subl",
        "fun main(): IO[Null] = do {\n  #simp[1 + 1 = 2]\n  print(\"ok\")\n}\n",
    );
    let (success, stdout, stderr) = run(&["profiles", dir.path().to_str().unwrap()]);
    assert!(success, "kernel profile should accept #simp: {stdout} {stderr}");
}

#[test]
fn io_contracts_lists_postconditions_on_io_functions() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = write(
        dir.path(),
        "main.subl",
        "fun go(): IO[Null]<True> = print(\"ok\")\nfun main(): IO[Null] = go()\n",
    );
    let (success, stdout, stderr) = run(&["io-contracts", file.to_str().unwrap()]);
    assert!(success, "io-contracts failed: {stderr}");
    assert!(stdout.contains("io-postconditions: 1"), "stdout: {stdout}");
}

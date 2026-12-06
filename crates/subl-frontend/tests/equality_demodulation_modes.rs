//! Ground equality demodulation must be visible to resolution and backward
//! chaining, not only to the forward engine. One test in this binary so the
//! process-wide `SUBL_PROVER` variable cannot race another test.

use subl_ir::Severity;

fn compile_with_mode(dir: &std::path::Path, mode: &str) -> Vec<String> {
    std::env::set_var("SUBL_PROVER", mode);
    let result = std::panic::catch_unwind(|| subl_frontend::compile_project(dir));
    std::env::remove_var("SUBL_PROVER");
    let ir = result.expect("compile panicked").expect("compile project");
    let mut codes: Vec<String> = ir
        .diags
        .iter()
        .filter(|diag| matches!(diag.severity, Severity::Error))
        .map(|diag| diag.code.clone())
        .collect();
    codes.sort();
    codes
}

#[test]
fn ground_equality_is_demodulated_for_resolution_and_backward() {
    let dir = std::env::temp_dir().join(format!("subl-demod-modes-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("stdlib")).expect("create project");
    std::fs::write(dir.join(".settings"), "mount stdlib\n").expect("write settings");
    std::fs::write(
        dir.join("stdlib/core.subl"),
        "@root fun f(x: Nat): Nat\n@root fun g(x: Nat): Nat\n",
    )
    .expect("write stdlib");
    std::fs::write(
        dir.join("main.subl"),
        r#"
fun main(): IO[Null] {
    axiom f(1) = g(1)
    axiom Q<f(1)>
    ∴ Q<g(1)>
    print("ok")
}
"#,
    )
    .expect("write source");

    for mode in ["resolution", "backward", "auto"] {
        let codes = compile_with_mode(&dir, mode);
        assert!(codes.is_empty(), "{mode}: {codes:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

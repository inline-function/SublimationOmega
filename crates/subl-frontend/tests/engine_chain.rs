//! A five-step quantified implication chain checked under each v2 engine.
//!
//! This file contains exactly one test so the process-wide `SUBL_PROVER`
//! variable cannot race another test in the same binary.

use subl_ir::Severity;

fn compile_with_mode(mode: &str, source: &str) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("subl-engine-chain-{}-{mode}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("main.subl");
    std::fs::write(&path, source).expect("write source");
    std::env::set_var("SUBL_PROVER", mode);
    let result = std::panic::catch_unwind(|| subl_frontend::compile_file(&path));
    std::env::remove_var("SUBL_PROVER");
    let ir = result.expect("compile panicked").expect("compile source");
    let mut codes: Vec<String> = ir
        .diags
        .iter()
        .filter(|diag| matches!(diag.severity, Severity::Error))
        .map(|diag| diag.code.clone())
        .collect();
    codes.sort();
    let _ = std::fs::remove_dir_all(&dir);
    codes
}

#[test]
fn five_step_chain_is_proved_by_each_v2_engine() {
    // A chain with five rule applications:
    // P(0) -> Q(0) -> R(0) -> S(0) -> T(0) -> U(0).
    let plain = r#"
fun main(): IO[Null] {
    axiom ∀ x. P<x> → Q<x>
    axiom ∀ x. Q<x> → R<x>
    axiom ∀ x. R<x> → S<x>
    axiom ∀ x. S<x> → T<x>
    axiom ∀ x. T<x> → U<x>
    axiom P<0>
    ∴ U<0>
    print("ok")
}
"#;

    // The same chain with an explicit type premise. v3 synthesizes the ground
    // `TypeOf(0, Nat)` unit, so forward/resolution can instantiate the rules
    // without an explicit `axiom 0 : Nat`.
    let typed = r#"
fun main(): IO[Null] {
    axiom ∀ x. (x : Nat) → P<x> → Q<x>
    axiom ∀ x. (x : Nat) → Q<x> → R<x>
    axiom ∀ x. (x : Nat) → R<x> → S<x>
    axiom ∀ x. (x : Nat) → S<x> → T<x>
    axiom ∀ x. (x : Nat) → T<x> → U<x>
    axiom P<0>
    ∴ U<0>
    print("ok")
}
"#;

    // A longer propositional chain: v2's 32-step resolution budget and shallow
    // backward depth could not finish this.
    let mut long = String::from("fun main(): IO[Null] {\n    axiom p0\n");
    for index in 0..40 {
        long.push_str(&format!("    axiom p{index} → p{}\n", index + 1));
    }
    long.push_str("    ∴ p40\n    print(\"ok\")\n}\n");

    for mode in ["forward", "backward", "resolution", "auto"] {
        for (label, source) in [("plain", plain), ("typed", typed), ("long", &long)] {
            let codes = compile_with_mode(mode, source);
            assert!(codes.is_empty(), "{mode}/{label}: {codes:?}");
        }
    }
}

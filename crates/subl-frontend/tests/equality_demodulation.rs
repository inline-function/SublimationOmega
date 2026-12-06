//! Ground unit demodulation in the forward engine.
//!
//! The local `stdlib` supplies opaque `@root` functions, so the only way to
//! connect `Q(f(1))` and `Q(g(1))` is the derived unit equality `f(1) = g(1)`.

use subl_ir::Severity;

#[test]
fn forward_demodulation_uses_a_derived_ground_equality() {
    let dir = std::env::temp_dir().join(format!("subl-demod-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("stdlib")).expect("create project");
    let enc = |path: &std::path::Path, text: &str| {
        std::fs::write(path, text).expect("write source");
    };
    enc(&dir.join(".settings"), "mount stdlib\n");
    enc(
        &dir.join("stdlib/core.subl"),
        "@root fun f(x: Nat): Nat\n@root fun g(x: Nat): Nat\n",
    );
    enc(
        &dir.join("main.subl"),
        r#"
fun main(): IO[Null] {
    axiom ∀ x. (x : Nat) → P<x> → f(x) = g(x)
    axiom P<1>
    axiom Q<f(1)>
    ∴ Q<g(1)>
    print("ok")
}
"#,
    );
    let ir = subl_frontend::compile_project(&dir).expect("compile project");
    let errors: Vec<String> = ir
        .diags
        .iter()
        .filter(|diag| matches!(diag.severity, Severity::Error))
        .map(|diag| diag.code.clone())
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(errors.is_empty(), "{errors:?}");
}

//! End-to-end checks for the language → prover bridge: natural facts,
//! contracts, companions, theorem use and inline proof statements.

use subl_ir::Severity;

fn compile_source(name: &str, source: &str) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("subl-bridge-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("main.subl");
    std::fs::write(&path, source).expect("write source");
    let ir = subl_frontend::compile_file(&path).expect("compile source");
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
fn local_var_natural_facts_are_visible() {
    let codes = compile_source(
        "natural",
        r#"
fun main(): IO[Null] {
    var x: Nat = 0
    ∴ x = 0
    ∴ x : Nat
    print("ok")
}
"#,
    );
    assert!(codes.is_empty(), "{codes:?}");
}

#[test]
fn companion_post_flows_to_call_site() {
    let codes = compile_source(
        "companion",
        r#"
fun seven(x: Int): Int<x = 7> {
    axiom x = 7
    7
}

fun main(): IO[Null] {
    var n: Int = 1
    var y = seven(n)
    ∴ n = 7
    ∴ seven(n) = 7
    print(toStr(y))
}
"#,
    );
    assert!(codes.is_empty(), "{codes:?}");
}

#[test]
fn param_ref_is_pre_obligation_and_post_fact() {
    let ok = compile_source(
        "prepost-ok",
        r#"
fun f(n: Nat)<n = 5>: Null<n = 5> {
    axiom n = 5
}

fun main(): IO[Null] {
    var a: Nat = 5
    f(a)
    ∴ a = 5
    print("ok")
}
"#,
    );
    assert!(ok.is_empty(), "{ok:?}");

    let bad = compile_source(
        "prepost-bad",
        r#"
fun f(n: Nat)<n = 5>: Null<n = 5> {
    axiom n = 5
}

fun main(): IO[Null] {
    var a: Nat = 0
    f(a)
    print("ok")
}
"#,
    );
    assert_eq!(bad, vec!["E-CANNOT-PROVE"], "{bad:?}");
}

#[test]
fn theorem_fact_flows_into_postcondition() {
    let codes = compile_source(
        "theorem-flow",
        r#"
@theorem
fun t(): Null<1 = 2> { axiom 1 = 2 }

fun f(): Null<1 = 2> {
    ∵ 1 = 2, ∴ 1 = 2
}

fun main(): IO[Null] = print("ok")
"#,
    );
    assert!(codes.is_empty(), "{codes:?}");
}

#[test]
fn unproven_theorem_cannot_be_cited() {
    let codes = compile_source(
        "theorem-unproven",
        r#"
@theorem
fun bad(): Null<1 = 2> { axiom True }

@theorem
fun useBad(): Null<1 = 2> {
    ∵ 1 = 2, ∴ 1 = 2
}

fun main(): IO[Null] = print("ok")
"#,
    );
    assert!(
        codes.iter().any(|code| code == "E-THEOREM-NOT-FOUND"),
        "an unproven theorem must not be available to ∵: {codes:?}"
    );
}

#[test]
fn source_strategy_names_do_not_include_engine_modes() {
    // The three engines are selected by `SUBL_PROVER`, not by source `#name`.
    // This test records the current boundary instead of pretending otherwise.
    let codes = compile_source(
        "strategy",
        r#"
fun main(): IO[Null] {
    #forward[True]
    print("ok")
}
"#,
    );
    assert!(
        codes.iter().any(|code| code == "E-STRATEGY-UNKNOWN"),
        "{codes:?}"
    );
}

#[test]
fn block_body_definitional_equality_is_not_generated() {
    // Single-expression bodies get a definitional equality fact; block bodies
    // currently do not. This is a known bridge limitation, recorded here.
    let codes = compile_source(
        "block-body",
        r#"
fun inc(n: Nat): Nat { n + 1 }

fun main(): IO[Null] {
    ∴ inc(2) = 3
    print(toStr(inc(2)))
}
"#,
    );
    assert_eq!(codes, vec!["E-CANNOT-PROVE"], "{codes:?}");
}

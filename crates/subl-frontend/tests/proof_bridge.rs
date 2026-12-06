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
fn self_outside_extension_has_a_dedicated_diagnostic() {
    let codes = compile_source(
        "self-scope",
        r#"
fun f(): Nat<self = 1> = 1

fun main(): IO[Null] = print(toStr(f()))
"#,
    );
    assert!(
        codes.iter().any(|code| code == "E-SELF-OUTSIDE-EXTENSION"),
        "{codes:?}"
    );
}

#[test]
fn source_strategy_names_include_engine_modes() {
    let codes = compile_source(
        "strategy",
        r#"
fun main(): IO[Null] {
    axiom p
    #forward[p]
    #backward[p]
    #resolution[p]
    print("ok")
}
"#,
    );
    assert!(codes.is_empty(), "{codes:?}");
}

#[test]
fn block_body_definitional_equality_is_generated() {
    // Pure expression blocks get a definitional equality fact, including local
    // `var` bindings.
    let codes = compile_source(
        "block-body",
        r#"
fun inc(n: Nat): Nat {
    n + 1
}

fun compute(n: Nat): Nat {
    var a = n + 1
    var b = a * 2
    b - 3
}

fun main(): IO[Null] {
    ∴ inc(2) = 3
    ∴ compute(4) = 7
    print(toStr(inc(2)))
}
"#,
    );
    assert!(codes.is_empty(), "{codes:?}");
}

#[test]
fn return_value_must_satisfy_dollar_postcondition() {
    let bad = compile_source(
        "return-bad",
        r#"
fun bad(): Nat<$ > 0> = 0

fun main(): IO[Null] = print(toStr(bad()))
"#,
    );
    assert_eq!(bad, vec!["E-CANNOT-PROVE"], "{bad:?}");

    let good = compile_source(
        "return-good",
        r#"
fun good(): Nat<$ > 0> = 1

fun main(): IO[Null] = print(toStr(good()))
"#,
    );
    assert!(good.is_empty(), "{good:?}");
}

#[test]
fn dollar_in_custom_predicate_is_substituted_with_the_result() {
    let bad = compile_source(
        "custom-dollar-bad",
        r#"
fun tagged(): Nat<Good<$>> = 0

fun main(): IO[Null] = print(toStr(tagged()))
"#,
    );
    assert_eq!(bad, vec!["E-CANNOT-PROVE"], "{bad:?}");

    let good = compile_source(
        "custom-dollar-good",
        r#"
axiom Good<0>

fun tagged(): Nat<Good<$>> = 0

fun main(): IO[Null] = print(toStr(tagged()))
"#,
    );
    assert!(good.is_empty(), "{good:?}");
}

#[test]
fn parameter_contracts_accept_names_and_positional_refs() {
    let codes = compile_source(
        "param-refs",
        r#"
fun named(n: Nat)<n > 0>: Nat<n + 1 > 0> = n + 1
fun positional(n: Nat)<$1 > 0>: Nat<$ = $1 + 1> = n + 1

fun main(): IO[Null] = do {
    var a: Nat = 1
    ∴ named(a) = a + 1
    ∴ positional(a) = a + 1
    ∴ named(a) > 0
    print(toStr(named(a) + positional(a)))
}
"#,
    );
    assert!(codes.is_empty(), "{codes:?}");
}

#[test]
fn named_and_positional_parameter_preconditions_are_obligations() {
    let named = compile_source(
        "named-pre-fail",
        r#"
fun named(n: Nat)<n > 0>: Nat = n

fun main(): IO[Null] {
    var a: Nat = 0
    named(a)
    print("ok")
}
"#,
    );
    assert_eq!(named, vec!["E-CANNOT-PROVE"], "{named:?}");

    let positional = compile_source(
        "positional-pre-fail",
        r#"
fun positional(n: Nat)<$1 > 0>: Nat = n

fun main(): IO[Null] {
    var a: Nat = 0
    positional(a)
    print("ok")
}
"#,
    );
    assert_eq!(positional, vec!["E-CANNOT-PROVE"], "{positional:?}");
}

#[test]
fn local_binding_and_definitional_equality_chain_is_proved() {
    let codes = compile_source(
        "local-def-chain",
        r#"
fun positional(n: Nat): Nat = n + 1
fun named(n: Nat)<n > 0>: Nat<n + 1 > 0> = n + 1

fun main(): IO[Null] = do {
    var a: Nat = 1
    var c = positional(a)
    var b = named(a)
    ∴ c = a + 1
    ∴ b > 0
    print(toStr(b + c))
}
"#,
    );
    assert!(codes.is_empty(), "{codes:?}");
}

#[test]
fn proposition_negation_accepts_angle_brackets() {
    let codes = compile_source(
        "angle-neg",
        r#"
fun main(): IO[Null] = do {
    var x: Nat = 1
    if (x == 0) {
        ∴ x = 0
    } else {
        ∴ ¬<x = 0>
    }
    print("ok")
}
"#,
    );
    assert!(codes.is_empty(), "{codes:?}");
}

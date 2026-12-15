//! Prover soundness: known-false propositions must fail, and the prover must be
//! deterministic for the same input.

use subl_ir::{IrFile, Severity};

fn compile(source: &str) -> IrFile {
    subl_frontend::compile_source("soundness.subl", source).expect("compile source")
}

fn codes(source: &str) -> Vec<String> {
    compile(source)
        .diags
        .iter()
        .filter(|diag| matches!(diag.severity, Severity::Error))
        .map(|diag| diag.code.clone())
        .collect()
}

fn rejects(source: &str, code: &str) {
    let errors = codes(source);
    assert!(
        errors.iter().any(|found| found == code),
        "expected {code} (the proposition is false), got {errors:?}"
    );
}

#[test]
fn simp_rejects_false_arithmetic() {
    rejects(
        "fun main(): IO[Null] = do {\n  #simp[1 = 2]\n  print(\"ok\")\n}\n",
        "E-STRATEGY-FAIL",
    );
}

#[test]
fn decide_rejects_false_arithmetic() {
    rejects(
        "fun main(): IO[Null] = do {\n  #decide[1 + 1 = 3]\n  print(\"ok\")\n}\n",
        "E-STRATEGY-FAIL",
    );
}

#[test]
fn linarith_rejects_a_contradicted_inequality() {
    rejects(
        "fun f(x: Int): Null<x > 0> {\n  axiom x = 0\n  #linarith[x > 0]\n}\nfun main(): IO[Null] = print(\"ok\")\n",
        "E-STRATEGY-FAIL",
    );
}

#[test]
fn ring_rejects_a_non_identity() {
    rejects(
        "fun f(x: Int): Null<x + 1 = x> {\n  #ring[x + 1 = x]\n}\nfun main(): IO[Null] = print(\"ok\")\n",
        "E-STRATEGY-FAIL",
    );
}

#[test]
fn auto_rejects_an_unrelated_goal() {
    rejects(
        "fun main(): IO[Null] = do {\n  axiom p\n  #auto[q]\n  print(\"ok\")\n}\n",
        "E-STRATEGY-FAIL",
    );
}

#[test]
fn therefore_rejects_an_unproved_goal() {
    rejects(
        "fun f(): Null {\n  axiom p\n  ∴ q\n}\nfun main(): IO[Null] = print(\"x\")\n",
        "E-CANNOT-PROVE",
    );
}

#[test]
fn induction_rejects_a_false_adt_equation() {
    rejects(
        "struct Z\nstruct S(pred: N)\ntype N = Z | S\nfun add(a: N, b: N): N = when(a) { Z -> b\n is S(p) -> S(add(p, b)) }\nfun main(): IO[Null] = do {\n  #induction[∀ n. (n : N) → n = S(n)]\n  print(\"ok\")\n}\n",
        "E-STRATEGY-FAIL",
    );
}

#[test]
fn cases_rejects_a_false_bool_claim() {
    rejects(
        "fun main(): IO[Null] = do {\n  #cases[∀ b. (b : Bool) → b = True]\n  print(\"ok\")\n}\n",
        "E-STRATEGY-FAIL",
    );
}

#[test]
fn discriminator_style_falsehood_is_rejected() {
    // `Empty` and `Singleton` are different constructors: no case split may
    // prove that every value equals its own `Singleton` wrapper.
    rejects(
        "struct Empty\nstruct Singleton(x: T)\ntype T = Empty | Singleton\nfun myEmpty(): T = Empty()\nfun mySingleton(x: T): T = Singleton(x)\nfun main(): IO[Null] = do {\n  #cases[∀ x. (x : T) → x = mySingleton(x)]\n  print(\"ok\")\n}\n",
        "E-STRATEGY-FAIL",
    );
}

#[test]
fn my_empty_is_not_my_singleton_of_my_empty_by_simp() {
    rejects(
        "struct Empty\nstruct Singleton(x: T)\ntype T = Empty | Singleton\nfun myEmpty(): T = Empty()\nfun mySingleton(x: T): T = Singleton(x)\nfun main(): IO[Null] = do {\n  #simp[myEmpty() = mySingleton(myEmpty())]\n  print(\"ok\")\n}\n",
        "E-STRATEGY-FAIL",
    );
}

#[test]
fn witness_search_cannot_prove_a_contradictory_existential() {
    rejects(
        "fun main(): IO[Null] = do {\n  ∴ ∃ n. (n : Nat) ∧ n = 0 ∧ n = 1\n  print(\"ok\")\n}\n",
        "E-CANNOT-PROVE",
    );
}

#[test]
fn a_theorem_with_a_false_postcondition_cannot_be_proved() {
    rejects(
        "@theorem\nfun bad(n: Int): Null<False> {\n  axiom True\n}\nfun main(): IO[Null] = print(\"x\")\n",
        "E-CANNOT-PROVE",
    );
}

#[test]
fn compilation_is_deterministic_for_a_successful_proof() {
    let source = "fun f(): Null {\n  axiom p\n  axiom p → q\n  ∴ q\n}\nfun main(): IO[Null] = print(\"ok\")\n";
    let first = compile(source);
    let second = compile(source);
    assert!(first
        .diags
        .iter()
        .all(|diag| !matches!(diag.severity, Severity::Error)));
    assert_eq!(
        first.to_bytes().expect("serialize first"),
        second.to_bytes().expect("serialize second"),
        "the same input must emit identical IR"
    );
    assert_eq!(
        subl_ir::dump::dump(&first),
        subl_ir::dump::dump(&second)
    );
}

#[test]
fn compilation_is_deterministic_for_a_failing_proof() {
    let source = "fun f(): Null {\n  axiom p\n  ∴ q\n}\nfun main(): IO[Null] = print(\"x\")\n";
    let first = compile(source);
    let second = compile(source);
    let first_codes: Vec<_> = first
        .diags
        .iter()
        .map(|diag| (diag.code.clone(), diag.span))
        .collect();
    let second_codes: Vec<_> = second
        .diags
        .iter()
        .map(|diag| (diag.code.clone(), diag.span))
        .collect();
    assert_eq!(first_codes, second_codes);
    assert_eq!(
        first.to_bytes().expect("serialize first"),
        second.to_bytes().expect("serialize second")
    );
}

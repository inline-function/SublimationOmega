//! Prover coverage through the public compiler API: proof statements,
//! strategies, induction, cases, companions, witnesses and arithmetic.

use subl_ir::{IrFile, Severity};

fn compile(source: &str) -> IrFile {
    subl_frontend::compile_source("prover.subl", source).expect("compile source")
}

fn codes(source: &str) -> Vec<String> {
    compile(source)
        .diags
        .iter()
        .filter(|diag| matches!(diag.severity, Severity::Error))
        .map(|diag| diag.code.clone())
        .collect()
}

fn ok(source: &str) {
    let errors = codes(source);
    assert!(errors.is_empty(), "expected no errors for {source:?}, got {errors:?}");
}

fn fails_with(source: &str, code: &str) {
    let errors = codes(source);
    assert!(
        errors.iter().any(|found| found == code),
        "expected {code} for {source:?}, got {errors:?}"
    );
}

#[test]
fn basic_modus_ponens() {
    ok("fun f(): Null {\n  axiom p\n  axiom p → q\n  ∴ q\n}\nfun main(): IO[Null] = print(\"ok\")\n");
}

#[test]
fn because_therefore_identity() {
    ok("fun f(): Null {\n  axiom p\n  ∵ p ∴ p\n}\nfun main(): IO[Null] = print(\"ok\")\n");
}

#[test]
fn because_therefore_with_implication() {
    ok("fun f(): Null {\n  axiom p\n  axiom p → q\n  ∵ p → q, p ∴ q\n}\nfun main(): IO[Null] = print(\"ok\")\n");
}

#[test]
fn quantified_axiom_instantiation() {
    ok("fun f(a: Nat, b: Nat): Nat = 0\naxiom ∀ a. ∀ b. (a : Nat) → (b : Nat) → f(f(a, b), b) = a\nfun main(): IO[Null] = do {\n  ∵ ∀ a. ∀ b. (a : Nat) → (b : Nat) → f(f(a, b), b) = a, 3 : Nat, 4 : Nat\n  ∴ f(f(3, 4), 4) = 3\n  print(\"ok\")\n}\n");
}

#[test]
fn theorem_fact_flows_into_a_later_proof() {
    ok("@theorem\nfun t(): Null<1 = 2> { axiom 1 = 2 }\nfun f(): Null<1 = 2> {\n  ∵ 1 = 2, ∴ 1 = 2\n}\nfun main(): IO[Null] = print(\"ok\")\n");
}

#[test]
fn simp_arithmetic() {
    ok("fun main(): IO[Null] = do {\n  #simp[3 * 2 + 6 = 12]\n  print(\"ok\")\n}\n");
}

#[test]
fn simp_unfolds_a_function_definition() {
    ok("fun inc(n: Nat): Nat = n + 1\nfun main(): IO[Null] = do {\n  #simp[inc(2) = 3]\n  print(\"ok\")\n}\n");
}

#[test]
fn ring_proves_a_polynomial_identity() {
    ok("fun f(x: Int): Null<x * x = x * x> {\n  #ring[x * x = x * x]\n}\nfun main(): IO[Null] = print(\"ok\")\n");
}

#[test]
fn linarith_proves_a_constant_equality() {
    ok("fun main(): IO[Null] = do {\n  #linarith[1 + 1 = 2]\n  print(\"ok\")\n}\n");
}

#[test]
fn linarith_proves_a_variable_identity() {
    ok("fun f(x: Int): Null<x + x = 2 * x> {\n  #linarith[x + x = 2 * x]\n}\nfun main(): IO[Null] = print(\"ok\")\n");
}

#[test]
fn linarith_uses_hypotheses_like_farkas() {
    ok("fun f(x: Int, y: Int): Null<x + y >= 2> {\n  axiom x >= 1\n  axiom y >= 1\n  #linarith[x + y >= 2]\n}\nfun main(): IO[Null] = print(\"ok\")\n");
}

#[test]
fn omega_proves_arithmetic() {
    ok("fun main(): IO[Null] = do {\n  #omega[1 + 1 = 2]\n  print(\"ok\")\n}\n");
}

#[test]
fn decide_proves_arithmetic() {
    ok("fun main(): IO[Null] = do {\n  #decide[1 + 1 = 2]\n  print(\"ok\")\n}\n");
}

#[test]
fn auto_proves_a_propositional_chain() {
    ok("fun main(): IO[Null] = do {\n  axiom p\n  axiom p → q\n  #auto[q]\n  print(\"ok\")\n}\n");
}

#[test]
fn induction_over_nat() {
    ok("fun main(): IO[Null] = do {\n  #induction[∀ n. (n : Nat) → n + 0 = n]\n  print(\"ok\")\n}\n");
}

#[test]
fn induction_over_a_user_adt() {
    ok("struct Z\nstruct S(pred: N)\ntype N = Z | S\nfun add(a: N, b: N): N = when(a) {\n  Z -> b\n  is S(p) -> S(add(p, b))\n}\nfun main(): IO[Null] = do {\n  #induction[∀ n. (n : N) → add(n, Z) = n]\n  print(\"ok\")\n}\n");
}

#[test]
fn cases_over_bool() {
    ok("fun f(b: Bool): Bool = b\nfun main(): IO[Null] = do {\n  #cases[∀ b. (b : Bool) → f(b) = b]\n  print(\"ok\")\n}\n");
}

#[test]
fn cases_over_an_adt() {
    ok("struct Z\nstruct S(pred: N)\ntype N = Z | S\nfun idN(n: N): N = n\nfun main(): IO[Null] = do {\n  #cases[∀ n. (n : N) → idN(n) = n]\n  print(\"ok\")\n}\n");
}

#[test]
fn rw_rewrites_a_subterm() {
    ok("@theorem\nfun rwDirected(): Null<(0 + 0 + 1 = 1)> {\n  #rw[0 + 0 = 0]\n}\nfun main(): IO[Null] = print(\"ok\")\n");
}

#[test]
fn companion_postcondition_flows_to_the_call_site() {
    ok("fun seven(x: Int): Int<x = 7> {\n  axiom x = 7\n  7\n}\nfun main(): IO[Null] = do {\n  var n: Int = 1\n  var y = seven(n)\n  ∴ n = 7\n  ∴ seven(n) = 7\n  print(toStr(y))\n}\n");
}

#[test]
fn existential_witness_search_proves_exists() {
    ok("fun main(): IO[Null] = do {\n  ∴ ∃ n. (n : Nat) ∧ n = 0\n  print(\"ok\")\n}\n");
}

#[test]
fn witness_search_builds_a_custom_constructor() {
    ok("struct Box(n: Nat)\nfun main(): IO[Null] = do {\n  ∴ ∃ b. (b : Box) ∧ b.n = 3\n  print(\"ok\")\n}\n");
}

#[test]
fn obtain_form_eliminates_an_existential() {
    ok("@opaque type Set\n@opaque fun mem(a: Set, b: Set): Bool\naxiom ∃ s. (s : Set) ∧ mem(s, s) = True\n@theorem\nfun useObtain(): Null<∃ t. (t : Set) ∧ mem(t, t) = True> = {\n  ∃ s . (s : Set) ∧ mem(s, s) = True => (∃ t. (t : Set) ∧ mem(t, t) = True)\n}\nfun main(): IO[Null] = do {\n  print(\"obtain ok\")\n}\n");
}

#[test]
fn explicit_witness_statement() {
    ok("fun check(): Null {\n  ∃ x = 1 . x = 1\n  axiom True\n}\nfun main(): IO[Null] = print(\"ok\")\n");
}

#[test]
fn peano_is_no_longer_a_registered_strategy_name() {
    let errors = codes("fun main(): IO[Null] = do {\n  #peano[∀ n. (n : Nat) → n + 0 = n]\n  print(\"ok\")\n}\n");
    assert!(
        errors.iter().any(|code| code == "E-STRATEGY-UNKNOWN"),
        "legacy #peano should be unknown; use #induction: {errors:?}"
    );
}

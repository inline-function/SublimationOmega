//! Contracts, termination checking, opaque types and exhaustiveness.

use subl_ir::{IrFile, Severity};

fn compile(source: &str) -> IrFile {
    subl_frontend::compile_source("contracts.subl", source).expect("compile source")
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
fn structural_recursion_on_nat_terminates() {
    ok("fun count(n: Nat): Nat = if (n == 0) 0 else count(n - 1)\nfun main(): IO[Null] = print(toStr(count(3)))\n");
}

#[test]
fn structural_recursion_on_an_adt_terminates() {
    ok("struct Z\nstruct S(pred: N)\ntype N = Z | S\nfun size(n: N): Nat = when(n) {\n  Z -> 0\n  is S(p) -> 1 + size(p)\n}\nfun main(): IO[Null] = print(toStr(size(S(Z))))\n");
}

#[test]
fn non_structural_recursion_is_rejected() {
    fails_with(
        "fun f(n: Nat): Nat = f(n)\nfun main(): IO[Null] = print(\"x\")\n",
        "E-NOT-TERMINATING",
    );
}

#[test]
fn recursion_on_a_non_decreasing_argument_is_rejected() {
    fails_with(
        "fun f(n: Nat, m: Nat): Nat = if (n == 0) 0 else f(m, n)\nfun main(): IO[Null] = print(\"x\")\n",
        "E-NOT-TERMINATING",
    );
}

#[test]
fn adt_recursion_on_the_same_scrutinee_is_rejected() {
    fails_with(
        "struct Z\nstruct S(pred: N)\ntype N = Z | S\nfun bad(n: N): Nat = when(n) {\n  Z -> 0\n  is S(p) -> bad(n)\n}\nfun main(): IO[Null] = print(\"x\")\n",
        "E-NOT-TERMINATING",
    );
}

#[test]
fn mutual_recursion_with_decreasing_arguments_terminates() {
    ok("fun isEven(n: Nat): Bool = if (n == 0) { True } else { isOdd(n - 1) }\nfun isOdd(n: Nat): Bool = if (n == 0) { False } else { isEven(n - 1) }\nfun main(): IO[Null] = print(toStr(isEven(4)))\n");
}

#[test]
fn mutual_recursion_without_a_decrease_is_rejected() {
    fails_with(
        "fun f(n: Nat): Nat = if (n == 0) { 0 } else { g(n) }\nfun g(n: Nat): Nat = if (n == 0) { 0 } else { f(n - 1) }\nfun main(): IO[Null] = print(\"x\")\n",
        "E-NOT-TERMINATING",
    );
}

#[test]
fn local_structural_recursion_terminates() {
    ok("fun main(): IO[Null] = do {\n  fun total(n: Nat): Nat = if (n == 0) 0 else n + total(n - 1)\n  print(toStr(total(3)))\n}\n");
}

#[test]
fn local_non_terminating_recursion_is_rejected() {
    fails_with(
        "fun main(): IO[Null] = do {\n  fun loop(n: Nat): Nat = loop(n)\n  print(toStr(loop(1)))\n}\n",
        "E-NOT-TERMINATING",
    );
}

#[test]
fn diverges_attribute_bypasses_the_termination_check() {
    ok("@diverges fun loop(n: Nat): IO[Null] = loop(n + 1)\nfun main(): IO[Null] = print(\"ok\")\n");
}

#[test]
fn higher_order_parameters_are_not_mistaken_for_recursion() {
    ok("fun useFn(f: (Nat) => Nat, n: Nat): Nat = f(n)\nfun main(): IO[Null] = print(toStr(useFn({ x: Nat => x }, 1)))\n");
}

#[test]
fn unsatisfied_precondition_is_an_obligation() {
    fails_with(
        "fun f(n: Nat)<n > 0>: Nat = n\nfun main(): IO[Null] = do {\n  var a: Nat = 0\n  f(a)\n  print(\"ok\")\n}\n",
        "E-CANNOT-PROVE",
    );
}

#[test]
fn satisfied_precondition_is_accepted() {
    ok("fun f(n: Nat)<n > 0>: Nat = n\nfun main(): IO[Null] = do {\n  var a: Nat = 1\n  f(a)\n  print(\"ok\")\n}\n");
}

#[test]
fn unproven_postcondition_is_rejected() {
    fails_with(
        "fun f(n: Nat): Nat<$ > 0> = 0\nfun main(): IO[Null] = print(toStr(f(1)))\n",
        "E-CANNOT-PROVE",
    );
}

#[test]
fn proven_postcondition_is_accepted() {
    ok("fun f(n: Nat): Nat<$ > 0> = 1\nfun main(): IO[Null] = print(toStr(f(1)))\n");
}

#[test]
fn dollar_postcondition_is_checked_against_the_return_value() {
    fails_with(
        "fun bad(): Nat<Good<$>> = 0\nfun main(): IO[Null] = print(toStr(bad()))\n",
        "E-CANNOT-PROVE",
    );
    ok("axiom Good<0>\nfun tagged(): Nat<Good<$>> = 0\nfun main(): IO[Null] = print(toStr(tagged()))\n");
}

#[test]
fn positional_parameter_reference_out_of_range_is_reported() {
    let errors = codes("fun bad(x: Nat): Nat<$2 > 0> = x\nfun main(): IO[Null] = print(\"ok\")\n");
    assert!(
        errors.iter().any(|code| code == "E-PARAM-REF-ARITY"),
        "{errors:?}"
    );
}

#[test]
fn named_parameter_reference_is_accepted() {
    ok("fun inc(n: Nat)<n >= 0>: Nat<n + 1 >= 1> = n + 1\nfun main(): IO[Null] = print(toStr(inc(1)))\n");
}

#[test]
fn opaque_type_has_no_constructor() {
    fails_with(
        "@opaque type Set\nfun bad(): Null { Set() }\nfun main(): IO[Null] = print(\"x\")\n",
        "E-OPAQUE-NO-CONSTRUCTOR",
    );
}

#[test]
fn opaque_type_is_usable_in_signatures() {
    ok("@opaque type Set\n@opaque fun myMem(a: Set, b: Set): Bool\ndefset sub(a: Set, p: Set) = { x ∈ a | myMem(x, p) = True }\nfun main(): IO[Null] = print(\"ok\")\n");
}

#[test]
fn opaque_function_is_uninterpreted_by_auto() {
    fails_with(
        "struct R(tag: Nat)\nfun r0(): R = R(0)\n@opaque fun magic(x: R): R\nfun main(): IO[Null] = do {\n  #auto[magic(r0()) = r0()]\n  print(\"ok\")\n}\n",
        "E-STRATEGY-FAIL",
    );
}

#[test]
fn bool_scrutinee_is_exhaustive_with_both_arms() {
    ok("fun classify(b: Bool): Str = when(b) {\n  True -> \"yes\"\n  False -> \"no\"\n}\nfun main(): IO[Null] = print(classify(True))\n");
}

#[test]
fn boolean_expression_scrutinee_is_exhaustive() {
    ok("fun eqZero(x: Nat): Str = when(x == 0) {\n  True -> \"zero\"\n  False -> \"nonzero\"\n}\nfun main(): IO[Null] = print(eqZero(0))\n");
}

#[test]
fn guarded_nat_match_without_a_wildcard_is_not_exhaustive() {
    fails_with(
        "fun f(n: Nat): Nat = when(n) {\n  0 -> 1\n  m if m > 0 -> 2\n}\nfun main(): IO[Null] = print(toStr(f(2)))\n",
        "E-NOT-EXHAUSTIVE",
    );
}

#[test]
fn wildcard_arm_makes_a_nat_match_exhaustive() {
    ok("fun f(n: Nat): Nat = when(n) {\n  0 -> 1\n  _ -> 2\n}\nfun main(): IO[Null] = print(toStr(f(2)))\n");
}

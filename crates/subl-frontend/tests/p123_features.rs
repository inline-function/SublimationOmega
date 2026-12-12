//! Regression tests for the P1/P2/P3 usability improvements:
//! - actionable parser and strategy diagnostics
//! - argument-level type error spans
//! - `#simp` unfolding, `#induction` over custom ADTs, `#cases` over structs
//! - `!`, `%` and unary minus in ordinary expressions

use subl_ir::Severity;

fn errors(ir: &subl_ir::IrFile) -> Vec<&subl_ir::Diagnostic> {
    ir.diags
        .iter()
        .filter(|diagnostic| matches!(diagnostic.severity, Severity::Error))
        .collect()
}

#[test]
fn newline_after_arrow_has_an_actionable_note() {
    let source = "fun pick(n: Nat): Nat = when(n) {\n    0 ->\n        n\n    _ -> n\n}\n";
    let ir = subl_frontend::compile_source("arrow.subl", source).expect("compile source");
    let diagnostic = ir
        .diags
        .iter()
        .find(|diagnostic| diagnostic.code == "E-PARSE-EXPECTED-EXPR")
        .expect("expected a parse error");
    assert!(
        diagnostic
            .notes
            .iter()
            .any(|note| note.contains("->") && note.contains("同一行")),
        "missing arrow newline note: {diagnostic:?}"
    );
}

#[test]
fn newline_after_if_condition_has_an_actionable_note() {
    let source = "fun main(): IO[Null] {\n    if (True)\n    { print(\"ok\") }\n}\n";
    let ir = subl_frontend::compile_source("ifnewline.subl", source).expect("compile source");
    let diagnostic = ir
        .diags
        .iter()
        .find(|diagnostic| diagnostic.code == "E-PARSE-EXPECTED-EXPR")
        .expect("expected a parse error");
    assert!(
        diagnostic
            .notes
            .iter()
            .any(|note| note.contains("if") && note.contains("{")),
        "missing if newline note: {diagnostic:?}"
    );
}

#[test]
fn type_error_points_at_the_argument_not_the_call() {
    let source = "fun take(xs: Nat): Nat = 0\nfun main(): IO[Null] { var x = take(\"oops\")\n print(toStr(x)) }\n";
    let ir = subl_frontend::compile_source("argument.subl", source).expect("compile source");
    let diagnostic = ir
        .diags
        .iter()
        .find(|diagnostic| diagnostic.code == "E-TYPE-MISMATCH")
        .expect("expected a type error");
    let span = diagnostic.span.expect("type error should have a span");
    let text = &source[span.start as usize..span.end as usize];
    assert_eq!(
        text, "\"oops\"",
        "error should point at the argument: {diagnostic:?}"
    );
}

#[test]
fn logical_not_modulo_and_unary_minus_are_accepted() {
    let source = "fun main(): IO[Null] {\n    do {\n        print(toStr(!(1 == 2)))\n        print(toStr(7 % 3))\n        print(toStr(-5))\n    }\n}\n";
    let ir = subl_frontend::compile_source("operators.subl", source).expect("compile source");
    assert!(errors(&ir).is_empty(), "unexpected errors: {:?}", ir.diags);
}

#[test]
fn simp_unfolds_user_defined_when_functions() {
    let source = "struct Z\nstruct S(pred: N)\ntype N = Z | S\n\nfun add(a: N, b: N): N = when(a) {\n    Z -> b\n    is S(p) -> S(add(p, b))\n}\n\nfun main(): IO[Null] {\n    #simp[add(Z, S(Z)) = S(Z)]\n    print(\"ok\")\n}\n";
    let ir = subl_frontend::compile_source("simp-unfold.subl", source).expect("compile source");
    assert!(
        !ir.diags.iter().any(|diag| diag.code == "E-STRATEGY-FAIL"),
        "{:?}",
        ir.diags
    );
}

#[test]
fn peano_proves_structural_induction_over_a_custom_adt() {
    let source = "struct Z\nstruct S(pred: N)\ntype N = Z | S\n\nfun add(a: N, b: N): N = when(a) {\n    Z -> b\n    is S(p) -> S(add(p, b))\n}\n\nfun main(): IO[Null] {\n    #induction[∀ n. (n : N) → add(n, Z) = n]\n    print(\"ok\")\n}\n";
    let ir = subl_frontend::compile_source("peano-adt.subl", source).expect("compile source");
    assert!(
        !ir.diags.iter().any(|diag| diag.code == "E-STRATEGY-FAIL"),
        "{:?}",
        ir.diags
    );
}

#[test]
fn cases_splits_struct_fields() {
    let source = "struct Box(flag: Bool, n: Nat)\n\nfun isOn(b: Box): Bool = b.flag\n\nfun main(): IO[Null] {\n    #cases[∀ b. (b : Box) → isOn(b) = True ∨ isOn(b) = False]\n    print(\"ok\")\n}\n";
    let ir = subl_frontend::compile_source("cases-struct.subl", source).expect("compile source");
    assert!(
        !ir.diags.iter().any(|diag| diag.code == "E-STRATEGY-FAIL"),
        "{:?}",
        ir.diags
    );
}

#[test]
fn existential_witness_search_builds_custom_constructors() {
    let source = "struct Box(n: Nat)\n\nstruct Red\nstruct Green\ntype Color = Red | Green\n\nfun main(): IO[Null] {\n    ∴ ∃ b. (b : Box) ∧ b.n = 3\n    ∴ ∃ c. (c : Color) ∧ c = Green\n    print(\"ok\")\n}\n";
    let ir = subl_frontend::compile_source("witness.subl", source).expect("compile source");
    assert!(errors(&ir).is_empty(), "unexpected errors: {:?}", ir.diags);
}

#[test]
fn quantified_axiom_can_be_instantiated_through_a_prove_form() {
    let source = "fun f(a: Nat, b: Nat): Nat = 0\naxiom ∀ a. ∀ b. (a : Nat) → (b : Nat) → f(f(a, b), b) = a\n\nfun main(): IO[Null] {\n    ∵ ∀ a. ∀ b. (a : Nat) → (b : Nat) → f(f(a, b), b) = a,\n      3 : Nat, 4 : Nat\n    ∴ f(f(3, 4), 4) = 3\n    print(\"ok\")\n}\n";
    let ir = subl_frontend::compile_source("instantiate.subl", source).expect("compile source");
    assert!(errors(&ir).is_empty(), "unexpected errors: {:?}", ir.diags);
}

#[test]
fn specific_rewrite_rule_fires_before_generic_unfolding() {
    let source = "struct Zero\nstruct Succ(pred: MyNat)\ntype MyNat = Zero | Succ\nfun myNot(b: Bool): Bool = !b\nfun myNatEven(n: MyNat): Bool = when(n) {\n    Zero -> True\n    is Succ(p) -> myNot(myNatEven(p))\n}\n\n@theorem\nfun evenSuccSucc(n: MyNat): Null<myNatEven(Succ(Succ(n))) = myNatEven(n)> {\n    axiom ∀ b. (b : Bool) → myNot(myNot(b)) = b\n    #simp[myNatEven(Succ(Succ(n))) = myNatEven(n)]\n    axiom True\n}\n\nfun main(): IO[Null] = print(\"ok\")\n";
    let ir =
        subl_frontend::compile_source("rewrite-priority.subl", source).expect("compile source");
    assert!(errors(&ir).is_empty(), "unexpected errors: {:?}", ir.diags);
}

#[test]
fn boolean_conjunction_in_a_function_body_is_definitional() {
    let source = "fun both(a: Bool, b: Bool): Bool = a && b\nfun either(a: Bool, b: Bool): Bool = a || b\n\nfun main(): IO[Null] {\n    #simp[both(True, False) = False]\n    #simp[either(False, True) = True]\n    print(\"ok\")\n}\n";
    let ir = subl_frontend::compile_source("bool-body.subl", source).expect("compile source");
    assert!(
        !ir.diags.iter().any(|diag| diag.code == "E-STRATEGY-FAIL"),
        "{:?}",
        ir.diags
    );
}

#[test]
fn nested_binder_induct_closes_a_theorem_postcondition() {
    let source = "struct Zero\nstruct Succ(pred: MyNat)\ntype MyNat = Zero | Succ\nfun myAdd(a: MyNat, b: MyNat): MyNat = when(a) {\n    Zero -> b\n    is Succ(p) -> Succ(myAdd(p, b))\n}\naxiom ∀@P. P(Zero) → (∀ n. (n : MyNat) → P(n) → P(Succ(n))) → ∀ n. (n : MyNat) → P(n)\n\n@theorem\nfun addSuccRight(): Null<∀ b. ∀ n. (b : MyNat) → (n : MyNat) → myAdd(b, Succ(n)) = Succ(myAdd(b, n))> {\n    #induction[∀ b. ∀ n. (b : MyNat) → (n : MyNat) → myAdd(b, Succ(n)) = Succ(myAdd(b, n))]\n    axiom True\n}\n\nfun main(): IO[Null] = print(\"ok\")\n";
    let ir = subl_frontend::compile_source("nested-induct.subl", source).expect("compile source");
    assert!(errors(&ir).is_empty(), "unexpected errors: {:?}", ir.diags);
}

#[test]
fn induction_skips_unrelated_type_premises() {
    let source = "struct Zero\nstruct Succ(pred: MyNat)\ntype MyNat = Zero | Succ\n\nfun myAdd(a: MyNat, b: MyNat): MyNat = when(a) {\n    Zero -> b\n    is Succ(p) -> Succ(myAdd(p, b))\n}\n\nfun main(): IO[Null] {\n    #auto[∀ b. (Zero : MyNat) → (b : MyNat) → myAdd(Zero, b) = myAdd(b, Zero)]\n    print(\"ok\")\n}\n";
    let ir =
        subl_frontend::compile_source("induct-type-premise.subl", source).expect("compile source");
    assert!(
        !ir.diags.iter().any(|diag| diag.code == "E-STRATEGY-FAIL"),
        "{:?}",
        ir.diags
    );
}

#[test]
fn struct_field_projection_reduces_on_constructors() {
    let source = "struct N\nstruct I(sign: Bool, abs: N)\n\nfun main(): IO[Null] {\n    #simp[I(True, N()).sign = True]\n    #simp[I(True, N()).abs = N()]\n    print(\"ok\")\n}\n";
    let ir =
        subl_frontend::compile_source("field-projection.subl", source).expect("compile source");
    assert!(
        !ir.diags.iter().any(|diag| diag.code == "E-STRATEGY-FAIL"),
        "{:?}",
        ir.diags
    );
}

#[test]
fn cases_unfolds_struct_field_double_negation() {
    let source = "struct Zero\nstruct Succ(pred: MyNat)\ntype MyNat = Zero | Succ\nstruct MyInt(sign: Bool, abs: MyNat)\nfun myIntNeg(x: MyInt): MyInt = MyInt(!x.sign, x.abs)\n\nfun main(): IO[Null] {\n    #cases[∀ x. (x : MyInt) → myIntNeg(myIntNeg(x)) = x]\n    print(\"ok\")\n}\n";
    let ir = subl_frontend::compile_source("int-cases.subl", source).expect("compile source");
    assert!(
        !ir.diags.iter().any(|diag| diag.code == "E-STRATEGY-FAIL"),
        "{:?}",
        ir.diags
    );
}

#[test]
fn theorem_premises_include_nullary_function_types() {
    let source = "struct R(tag: Nat)\nfun r(): R = R(0)\nfun f(x: R): R = x\nfun p(x: R): Bool = True\n\naxiom f(r()) = r()\n\n@theorem\nfun lem(x: R)<f(x) = x>: Null<∃ y. p(y) = True> {\n    ∃ y = x . p(y) = True\n    axiom True\n}\n\nfun test(): Null {\n    ∵ ∀ x. (x : R) → f(x) = x → ∃ y. p(y) = True,\n      r() : R, f(r()) = r()\n    ∴ ∃ y. p(y) = True\n    axiom True\n}\n\nfun main(): IO[Null] = print(\"ok\")\n";
    let ir = subl_frontend::compile_source("theorem-premise.subl", source).expect("compile source");
    assert!(errors(&ir).is_empty(), "unexpected errors: {:?}", ir.diags);
}

#[test]
fn opaque_functions_are_uninterpreted() {
    let source = "struct R(tag: Nat)\nfun r0(): R = R(0)\n@opaque fun magic(x: R): R\n\nfun main(): IO[Null] {\n    #auto[magic(r0()) = r0()]\n    print(\"ok\")\n}\n";
    let ir = subl_frontend::compile_source("opaque-fail.subl", source).expect("compile source");
    assert!(
        ir.diags.iter().any(|diag| diag.code == "E-STRATEGY-FAIL"),
        "opaque function must not be definitionally known: {:?}",
        ir.diags
    );
}

#[test]
fn opaque_axiom_can_drive_a_proof() {
    let source = "struct R(tag: Nat)\nfun r0(): R = R(0)\n@opaque fun magic(x: R): R\n\naxiom magic(r0()) = r0()\n\n@theorem\nfun t(): Null<magic(r0()) = r0()> {\n    ∵ magic(r0()) = r0() ∴ magic(r0()) = r0()\n    axiom True\n}\n\nfun main(): IO[Null] = print(\"ok\")\n";
    let ir = subl_frontend::compile_source("opaque-ok.subl", source).expect("compile source");
    assert!(errors(&ir).is_empty(), "unexpected errors: {:?}", ir.diags);
}

#[test]
fn cross_module_axioms_use_the_same_qualified_terms() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(dir.path().join("core/l0")).expect("mkdir");
    std::fs::write(dir.path().join(".settings"), "mount core\n").expect("settings");
    std::fs::write(
        dir.path().join("main.subl"),
        "fun main(): IO[Null] = print(\"ok\")\n",
    )
    .expect("main");
    std::fs::write(
        dir.path().join("core/l0/l0.subl"),
        "struct R(tag: Nat)\nfun r(): R = R(0)\nfun p(x: R): Bool = True\n\naxiom p(r()) = True\n\n@theorem\nfun gold(): Null<∃ x. p(x) = True> {\n    ∃ x = r() . p(x) = True\n    axiom True\n}\n",
    )
    .expect("l0");
    let ir = subl_frontend::project::compile_project(dir.path()).expect("compile project");
    assert!(errors(&ir).is_empty(), "unexpected errors: {:?}", ir.diags);
}

#[test]
fn explicit_witness_body_can_start_on_the_next_line() {
    let source = "fun check(): Null {\n    ∃ x = 1 .\n      x = 1\n    axiom True\n}\n\nfun main(): IO[Null] = print(\"ok\")\n";
    let ir = subl_frontend::compile_source("witness-newline.subl", source).expect("compile source");
    assert!(errors(&ir).is_empty(), "unexpected errors: {:?}", ir.diags);
}

#[test]
fn generic_predicate_induction_schema_is_applied() {
    let source = "struct Z\nstruct S(pred: N)\ntype N = Z | S\nfun add(a: N, b: N): N = when(a) {\n    Z -> b\n    is S(p) -> S(add(p, b))\n}\naxiom ∀@P. P(Z) → (∀ n. (n : N) → P(n) → P(S(n))) → ∀ n. (n : N) → P(n)\nfun main(): IO[Null] {\n    #induction[∀ n. (n : N) → add(n, Z) = n]\n    print(\"ok\")\n}\n";
    let ir = subl_frontend::compile_source("induct-schema.subl", source).expect("compile source");
    assert!(errors(&ir).is_empty(), "unexpected errors: {:?}", ir.diags);
}

#[test]
fn induction_fails_on_false_goal() {
    let source = "struct Z\nstruct S(pred: N)\ntype N = Z | S\nfun add(a: N, b: N): N = when(a) {\n    Z -> b\n    is S(p) -> S(add(p, b))\n}\nfun main(): IO[Null] {\n    #induction[∀ n. (n : N) → n = S(n)]\n    print(\"ok\")\n}\n";
    let ir = subl_frontend::compile_source("induct-missing.subl", source).expect("compile source");
    assert!(
        ir.diags.iter().any(|diag| diag.code == "E-STRATEGY-FAIL"),
        "#induction on a false structural goal must fail: {:?}",
        ir.diags
    );
}

#[test]
fn property_parameter_can_be_applied_to_terms() {
    let source = "struct Z\nstruct S(pred: N)\ntype N = Z | S\naxiom ∀@P. P(Z) → P(S(Z))\nfun main(): IO[Null] {\n    print(\"ok\")\n}\n";
    let ir = subl_frontend::compile_source("prop-param.subl", source).expect("compile source");
    assert!(
        !ir.diags
            .iter()
            .any(|diagnostic| diagnostic.code == "E-PROP-PARAM-APPLIED"
                || diagnostic.code == "E-PARSE-EXPECTED-PROP"),
        "P(t) should parse: {:?}",
        ir.diags
    );
}

#[test]
fn auto_still_fails_where_cases_is_required() {
    let source = "struct Box(flag: Bool, n: Nat)\n\nfun isOn(b: Box): Bool = b.flag\n\nfun main(): IO[Null] {\n    #auto[∀ b. (b : Box) → isOn(b) = True ∨ isOn(b) = False]\n    print(\"ok\")\n}\n";
    let ir = subl_frontend::compile_source("cases-auto.subl", source).expect("compile source");
    let diagnostic = ir
        .diags
        .iter()
        .find(|diag| diag.code == "E-STRATEGY-FAIL")
        .expect("plain auto should not silently case-split");
    assert!(
        diagnostic.notes.iter().any(|note| note.contains("#cases")),
        "failure should suggest #cases: {diagnostic:?}"
    );
}

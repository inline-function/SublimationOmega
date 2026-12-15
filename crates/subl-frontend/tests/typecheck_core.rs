//! Type-checker coverage: subtyping, unions, traits, generic inference,
//! bidirectional lambdas, exhaustiveness, duplicate bindings, unbound names and
//! wildcard patterns.

use subl_ir::{IrFile, Severity};

fn compile(source: &str) -> IrFile {
    subl_frontend::compile_source("types.subl", source).expect("compile source")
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
fn nat_is_a_subtype_of_int() {
    ok("fun f(x: Int): Int = x\nfun main(): IO[Null] = print(toStr(f(1)))\n");
}

#[test]
fn int_is_a_subtype_of_rat() {
    ok("fun f(x: Rat): Rat = x\nfun main(): IO[Null] = print(toStr(f(1)))\n");
}

#[test]
fn nat_is_a_subtype_of_rat_transitively() {
    ok("fun f(x: Rat): Rat = x\nfun main(): IO[Null] = print(toStr(f(2)))\n");
}

#[test]
fn rat_is_not_a_subtype_of_int() {
    fails_with(
        "fun f(x: Int): Int = x\nfun main(): IO[Null] = print(toStr(f(1.5)))\n",
        "E-TYPE-MISMATCH",
    );
}

#[test]
fn union_member_is_a_subtype_of_the_union() {
    ok("struct A\nstruct B\ntype AB = A | B\nfun f(x: AB): Nat = 1\nfun main(): IO[Null] = print(toStr(f(A())))\n");
}

#[test]
fn struct_fulfilling_a_trait_is_usable_as_the_trait() {
    ok("trait Show { fun show(): Str }\nstruct Dog(name: Str)\nfun Dog.show(): Str = self.name\nfun f(s: Show): Str = s.show()\nfun main(): IO[Null] = print(f(Dog(\"x\")))\n");
}

#[test]
fn missing_trait_implementation_is_reported() {
    fails_with(
        "trait Show { fun show(): Str }\nstruct Dog(name: Str)\nfun main(): IO[Null] = do {\n  var d: Show = Dog(\"dog\")\n  print(\"ok\")\n}\n",
        "E-TRAIT-NOT-SATISFIED",
    );
}

#[test]
fn ambiguous_extension_method_is_reported() {
    fails_with(
        "struct User(name: Str)\nfun User.show(): Str = \"a\"\nfun User.show(): Str = \"b\"\nfun main(): IO[Null] = do {\n  var s = User(\"x\").show()\n  print(\"x\")\n}\n",
        "E-AMBIGUOUS-EXTENSION",
    );
}

#[test]
fn generic_identity_is_inferred() {
    ok("fun identity[T](x: T): T = x\nfun main(): IO[Null] = print(identity(\"hi\"))\n");
}

#[test]
fn generic_type_arguments_can_be_explicit() {
    ok("fun identity[T](x: T): T = x\nfun main(): IO[Null] = print(identity[Str](\"hi\"))\n");
}

#[test]
fn generic_two_parameter_inference() {
    ok("fun first[A, B](a: A, b: B): A = a\nfun main(): IO[Null] = print(first(\"x\", 1))\n");
}

#[test]
fn generic_constructor_inference() {
    ok("struct Box[T](value: T)\nfun unbox[T](b: Box[T]): T = b.value\nfun main(): IO[Null] = print(toStr(unbox(Box(3))))\n");
}

#[test]
fn generic_union_inference_and_exhaustive_match() {
    ok("struct Left[A, B](a: A, b: B)\nstruct Right[B](b: B)\ntype Mix[A, B] = Left[A, B] | Right[B]\nfun rightOf[A, B](m: Mix[A, B]): B = when(m) {\n    is Right(b) -> b\n    is Left(a, b) -> b\n}\nfun main(): IO[Null] = do {\n    print(rightOf(Right(\"hi\")))\n    print(rightOf(Left(1, \"left\")))\n}\n");
}

#[test]
fn generic_mismatch_is_a_type_error() {
    fails_with(
        "fun identity[T](x: T): T = x\nfun main(): IO[Null] = do {\n  var n: Nat = identity(\"hi\")\n  print(toStr(n))\n}\n",
        "E-TYPE-MISMATCH",
    );
}

#[test]
fn lambda_parameter_type_comes_from_the_expected_type() {
    ok("fun main(): IO[Null] = do {\n  var inc: (Nat) => Nat = { x => x + 1 }\n  print(toStr(inc(1)))\n}\n");
}

#[test]
fn lambda_argument_is_checked_bidirectionally() {
    ok("fun applyFn(f: (Nat) => Nat, x: Nat): Nat = f(x)\nfun main(): IO[Null] = print(toStr(applyFn({ y => y + 1 }, 10)))\n");
}

#[test]
fn lambda_without_expected_type_is_rejected() {
    fails_with(
        "fun main(): IO[Null] = do {\n  var f = { x => 1 }\n  print(\"ok\")\n}\n",
        "E-LAMBDA-PARAM-TYPE",
    );
}

#[test]
fn duplicate_lambda_binding_is_rejected() {
    fails_with(
        "fun main(): IO[Null] = do {\n  var f = { x: Nat, x: Nat => x }\n  print(toStr(f(1, 2)))\n}\n",
        "E-DUPLICATE-BINDING",
    );
}

#[test]
fn duplicate_pattern_binding_is_rejected() {
    fails_with(
        "struct Pair(a: Nat, b: Nat)\nfun f(p: Pair): Nat = when(p) { is Pair(x, x) -> x }\nfun main(): IO[Null] = print(toStr(f(Pair(1, 2))))\n",
        "E-DUPLICATE-PATTERN-BINDING",
    );
}

#[test]
fn unbound_name_is_reported() {
    fails_with(
        "fun main(): IO[Null] = print(toStr(missing))\n",
        "E-UNBOUND-NAME",
    );
}

#[test]
fn unknown_function_is_reported() {
    fails_with(
        "fun main(): IO[Null] = nope(\"hello\")\n",
        "E-NAME-UNKNOWN",
    );
}

#[test]
fn unknown_type_is_reported() {
    fails_with(
        "fun f(x: Missing): Nat = 0\nfun main(): IO[Null] = print(\"ok\")\n",
        "E-TYPE-UNKNOWN",
    );
}

#[test]
fn wildcard_patterns_are_accepted() {
    ok("struct P(a: Nat, b: Nat)\nfun f(p: P): Nat = when(p) { is P(_, b) -> b }\nfun main(): IO[Null] = print(toStr(f(P(1, 2))))\n");
    ok("fun f(n: Nat): Nat = when(n) { _ -> 0 }\nfun main(): IO[Null] = print(toStr(f(3)))\n");
}

#[test]
fn exhaustive_union_match_is_accepted() {
    ok("struct A\nstruct B\ntype AB = A | B\nfun f(x: AB): Nat = when(x) {\n  A -> 1\n  is B -> 2\n}\nfun main(): IO[Null] = print(toStr(f(A())))\n");
}

#[test]
fn non_exhaustive_union_match_is_rejected() {
    fails_with(
        "struct A\nstruct B\ntype AB = A | B\nfun f(x: AB): Nat = when(x) { A -> 1 }\nfun main(): IO[Null] = print(\"x\")\n",
        "E-NOT-EXHAUSTIVE",
    );
}

#[test]
fn non_exhaustive_boolean_match_is_rejected() {
    fails_with(
        "fun f(b: Bool): Nat = when(b) { True -> 1 }\nfun main(): IO[Null] = print(toStr(f(True)))\n",
        "E-NOT-EXHAUSTIVE",
    );
}

#[test]
fn exhaustive_boolean_match_is_accepted() {
    ok("fun f(b: Bool): Nat = when(b) { True -> 1\n False -> 0 }\nfun main(): IO[Null] = print(toStr(f(True)))\n");
}

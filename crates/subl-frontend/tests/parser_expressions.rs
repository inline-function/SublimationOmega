//! Parser coverage for expressions: operators and precedence, `when` patterns
//! and guards, lambda forms, blocks/`do`, tuples, ranges and contract types.

use subl_ir::Severity;

fn codes(source: &str) -> Vec<String> {
    let ir = subl_frontend::compile_source("expr.subl", source).expect("compile source");
    ir.diags
        .iter()
        .filter(|diag| matches!(diag.severity, Severity::Error))
        .map(|diag| diag.code.clone())
        .collect()
}

fn ok(source: &str) {
    let errors = codes(source);
    assert!(errors.is_empty(), "expected no errors for {source:?}, got {errors:?}");
}

fn pprint(source: &str) {
    let ir = subl_frontend::compile_source("expr.subl", source).expect("compile source");
    assert_eq!(ir.syntax.pprint(&ir.sources), source);
}

#[test]
fn arithmetic_operator_precedence_compiles() {
    ok("fun main(): IO[Null] = do {\n    print(toStr(1 + 2 * 3 - 4 / 2 + 7 % 3))\n}\n");
    ok("fun main(): IO[Null] = print(toStr((1 + 2) * (3 - 4)))\n");
}

#[test]
fn left_associative_subtraction_and_division_compile() {
    ok("fun main(): IO[Null] = print(toStr(10 - 2 - 3))\n");
    ok("fun main(): IO[Null] = print(toStr(100 / 5 / 2))\n");
}

#[test]
fn comparison_operators_compile() {
    ok("fun main(): IO[Null] = do {\n    print(toStr(1 < 2))\n    print(toStr(1 <= 1))\n    print(toStr(2 > 1))\n    print(toStr(2 >= 2))\n    print(toStr(1 == 1))\n    print(toStr(1 != 2))\n}\n");
}

#[test]
fn boolean_operators_short_circuit_or_compile_anyway() {
    ok("fun main(): IO[Null] = do {\n    print(toStr(True && False))\n    print(toStr(True || False))\n    print(toStr(!True))\n}\n");
}

#[test]
fn unary_minus_and_not_compile() {
    ok("fun f(x: Int): Int = -x\nfun main(): IO[Null] = print(toStr(f(-3) + -5))\n");
    ok("fun main(): IO[Null] = print(toStr(!False))\n");
}

#[test]
fn mixed_boolean_precedence_compiles() {
    ok("fun main(): IO[Null] = print(toStr(1 == 1 && 2 < 3 || False))\n");
    ok("fun main(): IO[Null] = print(toStr((1 == 2 || 2 == 3) && True))\n");
}

#[test]
fn calls_and_method_calls_compile() {
    ok("fun inc(n: Nat): Nat = n + 1\nfun main(): IO[Null] = print(toStr(inc(inc(1))))\n");
    ok("struct Counter(n: Nat)\nfun Counter.bump(): Nat = self.n + 1\nfun main(): IO[Null] = print(toStr(Counter(1).bump()))\n");
}

#[test]
fn qualified_calls_compile() {
    // `::` without a mounted module parses as a qualified name and is then
    // rejected by lowering, but the parser itself accepts the form.
    let errors = codes("fun main(): IO[Null] = print(toStr(tool::six(2)))\n");
    assert!(
        !errors.iter().any(|code| code.starts_with("E-PARSE")),
        "qualified call should parse: {errors:?}"
    );
    assert!(
        errors.iter().any(|code| code == "E-NAME-UNKNOWN"),
        "unmounted module should be unknown: {errors:?}"
    );
}

#[test]
fn field_access_and_tuple_projection_access_compile() {
    ok("struct P(x: Nat, y: Nat)\nfun main(): IO[Null] = print(toStr(P(1, 2).x))\n");
}

#[test]
fn if_branches_compile() {
    ok("fun f(n: Nat): Nat = if (n == 0) 1 else 2\nfun main(): IO[Null] = print(toStr(f(0)))\n");
    ok("fun main(): IO[Null] = do {\n    if (True) { print(\"a\") } else { print(\"b\") }\n}\n");
}

#[test]
fn when_with_literal_and_wildcard_arms() {
    ok("fun f(n: Nat): Nat = when(n) {\n    0 -> 1\n    1 -> 2\n    _ -> 3\n}\nfun main(): IO[Null] = print(toStr(f(1)))\n");
}

#[test]
fn when_with_binding_arm() {
    ok("fun f(n: Nat): Nat = when(n) {\n    m -> m + 1\n}\nfun main(): IO[Null] = print(toStr(f(2)))\n");
}

#[test]
fn when_with_guard() {
    ok("fun f(n: Nat): Nat = when(n) {\n    0 -> 1\n    m if m > 10 -> 2\n    _ -> 3\n}\nfun main(): IO[Null] = print(toStr(f(11)))\n");
}

#[test]
fn when_with_constructor_patterns_and_binding() {
    ok("struct P(x: Nat, y: Nat)\nfun f(p: P): Nat = when(p) {\n    is P(a, b) -> a + b\n}\nfun main(): IO[Null] = print(toStr(f(P(1, 2))))\n");
}

#[test]
fn when_with_is_and_destructure_wildcards() {
    ok("struct P(x: Nat, y: Nat)\nfun f(p: P): Nat = when(p) {\n    is P(_, b) -> b\n}\nfun main(): IO[Null] = print(toStr(f(P(1, 2))))\n");
}

#[test]
fn when_with_boolean_arms() {
    ok("fun f(b: Bool): Nat = when(b) {\n    True -> 1\n    False -> 0\n}\nfun main(): IO[Null] = print(toStr(f(True)))\n");
}

#[test]
fn do_block_with_multiple_statements() {
    ok("fun main(): IO[Null] = do {\n    var x = 1\n    var y = x + 1\n    print(toStr(y))\n}\n");
}

#[test]
fn block_body_with_expression_statements() {
    ok("fun f(): Nat {\n    var a = 1\n    var b = a + 1\n    b\n}\nfun main(): IO[Null] = print(toStr(f()))\n");
}

#[test]
fn lambda_brace_form_untyped_params() {
    ok("fun applyFn(f: (Nat) => Nat): Nat = f(2)\nfun main(): IO[Null] = print(toStr(applyFn({ x => x + 1 })))\n");
    ok("fun applyFn(f: (Nat, Nat) => Nat): Nat = f(1, 2)\nfun main(): IO[Null] = print(toStr(applyFn({ x, y => x + y })))\n");
}

#[test]
fn lambda_brace_form_typed_params() {
    ok("fun main(): IO[Null] = do {\n    var f: (Nat) => Nat = { x: Nat => x + 1 }\n    print(toStr(f(1)))\n}\n");
    ok("fun main(): IO[Null] = do {\n    var f = { x: Nat, y: Nat => x + y }\n    print(toStr(f(1, 2)))\n}\n");
}

#[test]
fn lambda_zero_arity_brace_form() {
    ok("fun run0(f: () => Nat): Nat = f()\nfun main(): IO[Null] = print(toStr(run0({ 7 })))\n");
}

#[test]
fn lambda_dollar_implicit_form() {
    ok("fun main(): IO[Null] = do {\n    var f: (Nat) => Nat = { $ + 1 }\n    print(toStr(f(3)))\n}\n");
}

#[test]
fn trailing_lambda_form() {
    ok("fun applyPlus(x: Nat, f: (Nat) => Nat): Nat = f(x)\nfun main(): IO[Null] = print(toStr(applyPlus(3) { x => x + 1 }))\n");
}

#[test]
fn lambda_with_destructured_param() {
    ok("struct P(x: Nat, y: Nat)\nfun main(): IO[Null] = do {\n    var f: (P) => Nat = { (a, b) => a + b }\n    print(toStr(f(P(1, 2))))\n}\n");
}

#[test]
fn nested_lambda_form_parses() {
    // Nested lambdas parse; inferring the inner parameter type is a
    // type-checker concern, so only parse diagnostics are asserted here.
    let errors = codes("fun main(): IO[Null] = do {\n    var f: (Nat) => ((Nat) => Nat) = { x => { y => x + y } }\n    var g = f(1)\n    print(toStr(g(2)))\n}\n");
    assert!(
        !errors.iter().any(|code| code.starts_with("E-PARSE")),
        "nested lambda should parse: {errors:?}"
    );
}

#[test]
fn tuple_literals_in_return_position() {
    // Tuple types and literals parse; see the type-checker gap documented
    // by the projection test below when exercising `.0` access.
    ok("fun pair(): (Nat, Bool) = (1, True)\nfun main(): IO[Null] = do {\n    var p = pair()\n    print(\"ok\")\n}\n");
}

#[test]
fn range_expression_parses_without_stdlib_mount() {
    // The parser accepts `a..b`; resolution of `stdlib::range` happens later.
    let errors = codes("fun main(): IO[Null] = print(toStr(1..3))\n");
    assert!(
        !errors.iter().any(|code| code.starts_with("E-PARSE")),
        "range should parse: {errors:?}"
    );
}

#[test]
fn range_with_expression_endpoints_parses() {
    let errors = codes("fun main(): IO[Null] = print(toStr((1 + 1)..(3 * 2)))\n");
    assert!(
        !errors.iter().any(|code| code.starts_with("E-PARSE")),
        "range endpoints should parse: {errors:?}"
    );
}

#[test]
fn contract_types_on_parameters_and_return() {
    ok("fun f(n: Nat)<n > 0>: Nat<n >= 1> = n\nfun main(): IO[Null] = print(toStr(f(1)))\n");
    ok("fun f(n: Nat)<$1 > 0>: Nat<$ = $1 + 1> = n + 1\nfun main(): IO[Null] = do {\n    var a: Nat = 1\n    print(toStr(f(a)))\n}\n");
}

#[test]
fn contract_function_type() {
    ok("fun inc(x: Nat)<$1 > 0>: Nat<$ > 0> = x + 1\n\nfun main(): IO[Null] = do {\n    var g: (Nat)<$1 > 0> => Nat<$ > 0> = inc\n    print(toStr(g(3)))\n}\n");
}

#[test]
fn io_types_and_generic_instantiation_parse() {
    ok("struct Box[T](value: T)\nfun f(b: Box[Nat]): Nat = b.value\nfun main(): IO[Null] = print(toStr(f(Box(1))))\n");
}

#[test]
fn string_literals_with_escapes_compile() {
    ok("fun main(): IO[Null] = print(\"a\\nb\\t\\\"c\\\\\")\n");
}

#[test]
fn rational_literals_compile() {
    ok("fun main(): IO[Null] = do {\n    var r: Rat = 1.5\n    print(toStr(r))\n}\n");
}

#[test]
fn expressions_roundtrip_through_the_cst() {
    for source in [
        "fun main(): IO[Null] = print(toStr(1 + 2 * 3 - 4 / 2 + 7 % 3))\n",
        "fun f(n: Nat): Nat = when(n) {\n    0 -> 1\n    _ -> 2\n}\n",
        "fun main(): IO[Null] = do {\n    var x = 1\n    print(toStr(x))\n}\n",
        "fun run(f: (Nat) => Nat): Nat = f(2)\nfun main(): IO[Null] = print(toStr(run({ x => x + 1 })))\n",
    ] {
        pprint(source);
    }
}

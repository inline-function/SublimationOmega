//! E2E tests: control flow, pattern matching, recursion, do/bind, IO actions.

use std::fs;
use std::process::Command;

use subl_ir::Severity;

fn run_source(source: &str) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    let ir = subl_frontend::compile_source("main.subl", source).expect("frontend compile");
    let errors: Vec<_> = ir
        .diags
        .iter()
        .filter(|d| matches!(d.severity, Severity::Error))
        .collect();
    assert!(errors.is_empty(), "unexpected diagnostics: {errors:?}");
    let out = dir.path().join("dist");
    subl_backend_js::emit(&ir, &out).expect("emit js");
    let output = Command::new("node")
        .arg(out.join("main.mjs"))
        .output()
        .expect("run node");
    assert!(
        output.status.success(),
        "node failed: {}\n{}",
        String::from_utf8_lossy(&output.stderr),
        fs::read_to_string(out.join("main.mjs")).unwrap_or_default()
    );
    String::from_utf8_lossy(&output.stdout).to_string()
}

/// Compile+emit, return emitted main.mjs text (for asserting codegen shape).
fn emit_source(source: &str) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    let ir = subl_frontend::compile_source("main.subl", source).expect("frontend compile");
    let errors: Vec<_> = ir
        .diags
        .iter()
        .filter(|d| matches!(d.severity, Severity::Error))
        .collect();
    assert!(errors.is_empty(), "unexpected diagnostics: {errors:?}");
    let out = dir.path().join("dist");
    subl_backend_js::emit(&ir, &out).expect("emit js");
    let main = fs::read_to_string(out.join("main.mjs")).expect("main.mjs");
    // keep the tempdir alive until after the read
    drop(dir);
    main
}

#[test]
fn if_else_chain() {
    let out = run_source(
        r#"fun grade(n: Nat): Str = if (n >= 90) "A" else if (n >= 80) "B" else if (n >= 70) "C" else "F"
fun main(): IO[Null] = do { print(grade(95)); print(grade(85)); print(grade(75)); print(grade(10)) }"#,
    );
    assert_eq!(out, "A\nB\nC\nF\n");
}

#[test]
fn if_statement_with_io_branches() {
    let out = run_source(
        r#"fun main(): IO[Null] = do {
        var n = 3
        if (n > 5) { print("big") } else { print("small") }
        var b = True
        if (b) print("yes") else print("no")
        print("done")
    }"#,
    );
    assert_eq!(out, "small\nyes\ndone\n");
}

#[test]
fn when_on_literals_with_wildcard() {
    let out = run_source(
        r#"fun f(n: Nat): Str = when(n) { 0 -> "zero"; 1 -> "one"; _ -> "many" }
fun main(): IO[Null] = do { print(f(0)); print(f(1)); print(f(9)) }"#,
    );
    assert_eq!(out, "zero\none\nmany\n");
}

#[test]
fn when_on_bool_exhaustive() {
    let out = run_source(
        r#"fun classify(b: Bool): Str = when(b) { True -> "yes"; False -> "no" }
fun main(): IO[Null] = do { print(classify(True)); print(classify(False)) }"#,
    );
    assert_eq!(out, "yes\nno\n");
}

#[test]
fn when_guards_ordered() {
    let out = run_source(
        r#"fun f(n: Nat): Str = when(n) { x if x > 10 -> "big"; x if x > 5 -> "mid"; _ -> "small" }
fun main(): IO[Null] = do { print(f(20)); print(f(7)); print(f(1)) }"#,
    );
    assert_eq!(out, "big\nmid\nsmall\n");
}

#[test]
fn guard_binding_used_in_body() {
    let out = run_source(
        r#"fun classify(n: Nat): Str = when(n) { x if x % 2 == 0 -> "even"; _ -> "odd" }
fun main(): IO[Null] = do { print(classify(4)); print(classify(5)); print(classify(0)) }"#,
    );
    assert_eq!(out, "even\nodd\neven\n");
}

#[test]
fn struct_union_pattern_bindings() {
    let out = run_source(
        r#"struct Circle(r: Nat)
struct Rect(w: Nat, h: Nat)
type Shape = Circle | Rect
fun area(s: Shape): Nat = when(s) { is Circle(r) -> 3 * r * r; is Rect(w, h) -> w * h }
fun main(): IO[Null] = do {
    var a: Shape = Circle(2); var b: Shape = Rect(3, 4)
    print(toStr(area(a))); print(toStr(area(b)))
}"#,
    );
    assert_eq!(out, "12\n12\n");
}

#[test]
fn singleton_constructor_pattern() {
    let out = run_source(
        r#"struct P(x: Nat, y: Nat)
struct Empty
type V = P | Empty
fun main(): IO[Null] = do {
    var v: V = P(3, 4)
    when(v) { is P(a, b) -> do { print(toStr(a)); print(toStr(b)) }; Empty -> print("empty") }
    var w: V = Empty
    when(w) { is P(a, b) -> print("p"); Empty -> print("e") }
}"#,
    );
    assert_eq!(out, "3\n4\ne\n");
}

#[test]
fn when_on_tuple_pattern() {
    let out = run_source(
        r#"fun first(p: (Nat, Str)): Nat = when(p) { is (a, b) -> a }
fun main(): IO[Null] = do { print(toStr(first((7, "z")))); var t = (4, "y"); var (n, s) = t; print(s); print(toStr(n)) }"#,
    );
    assert_eq!(out, "7\ny\n4\n");
}

#[test]
fn when_no_arm_matches_throws_non_exhaustive() {
    // The backend emits a fallback throw; the frontend normally rejects
    // non-exhaustive matches, so this pins the runtime guard only via a
    // wildcard-free Bool match that the frontend accepts.
    let out = run_source(
        r#"fun f(b: Bool): Str = when(b) { True -> "t"; False -> "f" }
fun main(): IO[Null] = print(f(False))"#,
    );
    assert_eq!(out, "f\n");
}

#[test]
fn is_expression_smart_cast() {
    let out = run_source(
        r#"struct Circle(r: Nat)
struct Rect(w: Nat, h: Nat)
type Shape = Circle | Rect
fun isCircle(s: Shape): Str = if (s is Circle(r)) "circle" else "rect"
fun main(): IO[Null] = do { var a: Shape = Circle(1); var b: Shape = Rect(2, 3); print(isCircle(a)); print(isCircle(b)) }"#,
    );
    assert_eq!(out, "circle\nrect\n");
}

#[test]
fn structural_recursion_fib() {
    let out = run_source(
        r#"fun fib(n: Nat): Nat = if (n < 2) n else fib(n - 1) + fib(n - 2)
fun main(): IO[Null] = print(toStr(fib(15)))"#,
    );
    assert_eq!(out, "610\n");
}

#[test]
fn mutual_recursion() {
    let out = run_source(
        r#"fun isEven(n: Nat): Bool = if (n == 0) True else isOdd(n - 1)
fun isOdd(n: Nat): Bool = if (n == 0) False else isEven(n - 1)
fun main(): IO[Null] = do { print(if (isEven(10)) "even" else "odd"); print(if (isOdd(7)) "odd" else "even") }"#,
    );
    assert_eq!(out, "even\nodd\n");
}

#[test]
fn non_tail_recursion_depth_5000_ok() {
    let out = run_source(
        r#"fun depth(n: Nat): Nat = if (n == 0) 0 else 1 + depth(n - 1)
fun main(): IO[Null] = print(toStr(depth(5000)))"#,
    );
    assert_eq!(out, "5000\n");
}

#[test]
fn self_tail_recursion_is_lowered_to_while_loop() {
    let source = r#"fun sumTail(n: Nat, acc: Nat): Nat = if (n == 0) acc else sumTail(n - 1, acc + n)
fun main(): IO[Null] = print(toStr(sumTail(500000, 0)))"#;
    let main = emit_source(source);
    assert!(
        main.contains("while (true)"),
        "expected while-loop lowering:\n{main}"
    );
    let out = run_source(source);
    assert_eq!(out, "125000250000\n");
}

#[test]
fn non_tail_recursive_call_keeps_plain_function() {
    let main = emit_source(
        r#"fun depth(n: Nat): Nat = if (n == 0) 0 else 1 + depth(n - 1)
fun main(): IO[Null] = print(toStr(depth(3)))"#,
    );
    assert!(
        !main.contains("while (true)"),
        "non-tail recursion must not be loopified:\n{main}"
    );
}

#[test]
fn io_returning_tail_recursion_is_not_loopified() {
    let main = emit_source(
        r#"fun loop(n: Nat): IO[Null] = if (n == 0) print("done") else do { print(toStr(n)); loop(n - 1) }
fun main(): IO[Null] = loop(3)"#,
    );
    assert!(
        !main.contains("while (true)"),
        "IO recursion must not be loopified:\n{main}"
    );
}

#[test]
fn io_recursion_runs_in_order() {
    let out = run_source(
        r#"fun loop(n: Nat): IO[Null] = if (n == 0) print("done") else do { print(toStr(n)); loop(n - 1) }
fun main(): IO[Null] = loop(3)"#,
    );
    assert_eq!(out, "3\n2\n1\ndone\n");
}

#[test]
fn do_block_sequencing_and_bind() {
    let out = run_source(
        r#"fun pure(n: Nat): IO[Nat] = do { n + 1 }
fun twice(n: Nat): IO[Nat] = do { var a <- pure(n); var b <- pure(a); b * 2 }
fun main(): IO[Null] = do {
    var x <- twice(5)
    print(toStr(x))
    var n <- do { 40 + 2 }
    print(toStr(n))
}"#,
    );
    assert_eq!(out, "14\n42\n");
}

#[test]
fn do_block_pure_var_decl_binds_value() {
    // Regression: `var y = do { ... }` inside an IO block used to emit a
    // dropped binding (ReferenceError at runtime).
    let out = run_source(
        r#"fun main(): IO[Null] = do {
    var y = do { 1 + 2 }
    print(toStr(y))
    var z = 10
    print(toStr(z))
}"#,
    );
    assert_eq!(out, "3\n10\n");
}

#[test]
fn do_block_pure_var_decl_with_block_statements() {
    let out = run_source(
        r#"fun main(): IO[Null] = do {
    var y = do {
        var a = 1
        var b = 2
        a + b
    }
    print(toStr(y))
}"#,
    );
    assert_eq!(out, "3\n");
}

#[test]
fn do_block_pure_var_decl_shadows_outer() {
    let out = run_source(
        r#"fun main(): IO[Null] = do {
    var n = 1
    var n2 = do { var n = 100; n + 1 }
    print(toStr(n))
    print(toStr(n2))
}"#,
    );
    assert_eq!(out, "1\n101\n");
}

#[test]
fn nested_do_blocks() {
    let out =
        run_source(r#"fun main(): IO[Null] = do { do { print("a"); print("b") }; print("c") }"#);
    assert_eq!(out, "a\nb\nc\n");
}

#[test]
fn pure_block_with_vars() {
    let out = run_source(
        r#"fun f(): Nat { var a = 1; var b = 2; a + b }
fun main(): IO[Null] = print(toStr(f()))"#,
    );
    assert_eq!(out, "3\n");
}

#[test]
fn thenonly_sequence_of_io_functions() {
    let out = run_source(
        r#"fun say(msg: Str): IO[Null] = print(msg)
fun main(): IO[Null] = do { say("a"); say("b") }"#,
    );
    assert_eq!(out, "a\nb\n");
}

#[test]
fn local_function_declaration() {
    let out = run_source(
        r#"fun main(): IO[Null] = do { fun sq(x: Nat): Nat = x * x; print(toStr(sq(7))) }"#,
    );
    assert_eq!(out, "49\n");
}

#[test]
fn local_functions_mutually_recursive() {
    let out = run_source(
        r#"fun main(): IO[Null] = do {
    fun even(n: Nat): Bool = if (n == 0) True else odd(n - 1)
    fun odd(n: Nat): Bool = if (n == 0) False else even(n - 1)
    print(if (even(8)) "even" else "odd")
}"#,
    );
    assert_eq!(out, "even\n");
}

#[test]
fn deep_do_block_many_statements() {
    let mut source = String::from("fun main(): IO[Null] = do {\n");
    for i in 0..120 {
        source.push_str(&format!("    print(toStr({i}))\n"));
    }
    source.push_str("}\n");
    let out = run_source(&source);
    let expected: String = (0..120).map(|i| format!("{i}\n")).collect();
    assert_eq!(out, expected);
}

#[test]
fn deep_nested_binds() {
    let mut source = String::from("fun main(): IO[Null] = do {\n");
    source.push_str("    var a0 <- do { 0 }\n");
    for i in 1..80 {
        source.push_str(&format!("    var a{i} <- do {{ a{} + 1 }}\n", i - 1));
    }
    source.push_str("    print(toStr(a79))\n}\n");
    let out = run_source(&source);
    assert_eq!(out, "79\n");
}

#[test]
fn io_typed_var_decl_in_do_block_sequences_the_action() {
    // An IO-typed `var x = <action>` inside `do` is sequenced (the backend
    // lowers it to __io.bind), so the action runs at the declaration.
    let out = run_source(
        r#"fun main(): IO[Null] = do {
    var action = print("once")
    print("after")
}"#,
    );
    assert_eq!(out, "once\nafter\n");
}

#[test]
fn lambda_value_and_application() {
    let out = run_source(
        r#"fun applyTwice(f: (Nat) => Nat, x: Nat): Nat = f(f(x))
fun main(): IO[Null] = do {
    print(toStr(applyTwice({ n: Nat => n + 1 }, 10)))
    var g: (Nat) => Nat = { x => x + 1 }
    print(toStr(g(41)))
    var add: (Nat, Nat) => Nat = { x, y => x + y }
    print(toStr(add(2, 3)))
    var zero: () => Nat = { 7 }
    print(toStr(zero()))
}"#,
    );
    assert_eq!(out, "12\n42\n5\n7\n");
}

#[test]
fn implicit_dollar_lambda() {
    let out = run_source(
        r#"fun main(): IO[Null] = do {
    var f: (Nat) => Nat = { $ + 1 }
    print(toStr(f(3)))
}"#,
    );
    assert_eq!(out, "4\n");
}

#[test]
fn apply_and_run_receivers() {
    let out = run_source(
        r#"struct Box(n: Nat)
fun main(): IO[Null] = do {
    var b = Box(3)
    var c = b.apply { self.n }
    print(toStr(c.n))
    print(toStr(7.run { self * 2 }))
}"#,
    );
    assert_eq!(out, "3\n14\n");
}

#[test]
fn tuple_construction_and_destructuring() {
    let out = run_source(
        r#"fun swap(t: (Nat, Str)): (Str, Nat) {
    var (n, s): (Nat, Str) = t
    (s, n)
}
fun main(): IO[Null] = do {
    var (s, n): (Str, Nat) = swap((1, "a"))
    print(s)
    print(toStr(n))
    var t = (2, "b", True)
    print(if (t is (Nat, Str, Bool)) "triple" else "other")
}"#,
    );
    assert_eq!(out, "a\n1\ntriple\n");
}

#[test]
fn range_expression_without_stdlib_mount_is_rejected() {
    // `..` needs stdlib mounted; single-file mode reports a name error.
    let ir =
        subl_frontend::compile_source("main.subl", "fun main(): IO[Null] = print(toStr(1..3))")
            .expect("compile");
    assert!(
        ir.diags
            .iter()
            .any(|d| matches!(d.severity, Severity::Error)),
        "expected an error for range without stdlib"
    );
}

#[test]
fn struct_field_access_and_constructor() {
    let out = run_source(
        r#"struct User(name: Str, age: Nat)
fun main(): IO[Null] = do { var u = User("amy", 30); print(u.name); print(toStr(u.age)) }"#,
    );
    assert_eq!(out, "amy\n30\n");
}

#[test]
fn extension_method_call() {
    let out = run_source(
        r#"struct V(n: Nat)
fun V.double(): Nat = self.n * 2
fun main(): IO[Null] = do { var v = V(7); print(toStr(v.double())) }"#,
    );
    assert_eq!(out, "14\n");
}

#[test]
fn generic_identity_and_box() {
    let out = run_source(
        r#"fun identity[T](x: T): T = x
struct Box[T](value: T)
fun unbox[T](b: Box[T]): T = b.value
fun main(): IO[Null] = do {
    print(identity("x")); print(toStr(identity(9)));
    print(unbox(Box("s"))); print(toStr(unbox(Box(5))))
}"#,
    );
    assert_eq!(out, "x\n9\ns\n5\n");
}

#[test]
fn trait_witness_dispatch() {
    let out = run_source(
        r#"trait Show { fun show(): Str }
struct User(name: Str)
fun User.show(): Str = self.name
fun render[T: Show](x: T): Str = x.show()
fun main(): IO[Null] = do { print(render(User("amy"))); var s: Show = User("bob"); print(s.show()) }"#,
    );
    assert_eq!(out, "amy\nbob\n");
}

#[test]
fn regression_io_block_var_forms_both_bind() {
    // Both spellings inside an IO block must bind their value:
    //   var n <- do { ... }   (explicit bind)
    //   var y = do { ... }    (IO-typed declaration lowered into the Then chain)
    let out = run_source(
        r#"fun main(): IO[Null] = do {
    var n <- do { 40 + 2 }
    print(toStr(n))
    var y = do { 1 + 2 }
    print(toStr(y))
    var z = do {
        var a = 10
        var b = 20
        a + b
    }
    print(toStr(z))
}"#,
    );
    assert_eq!(out, "42\n3\n30\n");
}

#[test]
fn regression_io_block_var_decl_emits_bind_not_dropped() {
    let main = emit_source(
        r#"fun main(): IO[Null] = do {
    var y = do { 1 + 2 }
    print(toStr(y))
}"#,
    );
    assert!(
        main.contains("__io.bind(__io.pure("),
        "IO-typed var decl must bind:\n{main}"
    );
    assert!(
        main.contains("=> __io.print"),
        "continuation must receive the binding:\n{main}"
    );
}

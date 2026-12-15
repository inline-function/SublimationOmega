//! E2E tests: traits/witnesses, dict passing, inheritance, generics.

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

fn has_error(source: &str) -> bool {
    let ir = subl_frontend::compile_source("main.subl", source).expect("frontend compile");
    ir.diags
        .iter()
        .any(|d| matches!(d.severity, Severity::Error))
}

#[test]
fn trait_method_dispatch_through_generic() {
    let out = run_source(
        r#"trait Show { fun show(): Str }
struct User(name: Str)
fun User.show(): Str = self.name
fun render[T: Show](x: T): Str = x.show()
fun main(): IO[Null] = print(render(User("小明")))"#,
    );
    assert_eq!(out, "小明\n");
}

#[test]
fn trait_dict_forwarding_two_levels() {
    let out = run_source(
        r#"trait Show { fun show(): Str }
struct User(name: Str)
fun User.show(): Str = self.name
fun render[T: Show](x: T): Str = x.show()
fun twice[T: Show](x: T): Str = render(x)
fun thrice[T: Show](x: T): Str = twice(x)
fun main(): IO[Null] = print(thrice(User("amy")))"#,
    );
    assert_eq!(out, "amy\n");
}

#[test]
fn trait_value_upcast_and_dispatch() {
    let out = run_source(
        r#"trait Show { fun show(): Str }
struct User(name: Str)
fun User.show(): Str = self.name
fun describe(x: Show): Str = x.show()
fun main(): IO[Null] = do {
    var u: Show = User("小明")
    print(describe(u))
}"#,
    );
    assert_eq!(out, "小明\n");
}

#[test]
fn trait_extension_local_to_block() {
    let out = run_source(
        r#"trait Show { fun show(): Str }
struct User(name: Str)
fun describe(x: Show): Str = x.show()
fun main(): IO[Null] = do {
    fun User.show(): Str = self.name
    var u: Show = User("小明")
    print(describe(u))
}"#,
    );
    assert_eq!(out, "小明\n");
}

#[test]
fn trait_inheritance_parent_dispatch() {
    let out = run_source(
        r#"trait Parent { fun p(): Str }
trait Child: Parent { fun c(): Str }
struct S(value: Nat)
fun S.p(): Str = "p"
fun S.c(): Str = "c"
fun parentValue(x: Parent): Str = x.p()
fun isParent(x: Any): Str = when(x) { is Parent -> "parent"; else -> "no" }
fun main(): IO[Null] = do {
    var c: Child = S(0)
    var p: Parent = c
    print(p.p())
    print(c.c())
    print(parentValue(c))
    print(isParent(c))
}"#,
    );
    assert_eq!(out, "p\nc\np\nparent\n");
}

#[test]
fn trait_dict_forward_child_to_parent() {
    let out = run_source(
        r#"trait Parent { fun p(): Str }
trait Child: Parent { fun c(): Str }
struct S(value: Nat)
fun S.p(): Str = "p"
fun S.c(): Str = "c"
fun renderParent[T: Parent](x: T): Str = x.p()
fun forwardChild[C: Child](x: C): Str = renderParent(x)
fun main(): IO[Null] = do {
    var c: Child = S(0)
    print(forwardChild(c))
    print(renderParent(c))
    print(c.c())
}"#,
    );
    assert_eq!(out, "p\np\nc\n");
}

#[test]
fn is_trait_test_true_and_false() {
    let out = run_source(
        r#"trait Show { fun show(): Str }
struct User(name: Str)
fun User.show(): Str = self.name
fun describe(x: Any): Str = when(x) { is Show -> "show"; else -> "no" }
fun main(): IO[Null] = do {
    var s: Show = User("a")
    print(describe(s))
    print(describe(User("b")))
}"#,
    );
    assert_eq!(out, "show\nno\n");
}

#[test]
fn generic_trait_type_container() {
    let out = run_source(
        r#"trait Container[T] { fun get(): T }
struct Number(value: Nat)
fun Number.get(): Nat = 5
fun use(c: Container[Nat]): Nat = c.get()
fun main(): IO[Null] = print(toStr(use(Number(42))))"#,
    );
    assert_eq!(out, "5\n");
}

#[test]
fn generic_struct_field_types() {
    let out = run_source(
        r#"struct Box[T](value: T, tag: Str)
fun main(): IO[Null] = do {
    var a = Box(5, "n")
    var b = Box("text", "s")
    print(toStr(a.value))
    print(b.value)
    print(a.tag)
}"#,
    );
    assert_eq!(out, "5\ntext\nn\n");
}

#[test]
fn generic_functions_infer_multiple_types() {
    let out = run_source(
        r#"fun identity[T](x: T): T = x
fun pair[T, U](a: T, b: U): (T, U) = (a, b)
fun main(): IO[Null] = do {
    print(identity("x"))
    print(toStr(identity(9)))
    var p = pair(1, "two")
    var (n, s) = p
    print(toStr(n))
    print(s)
}"#,
    );
    assert_eq!(out, "x\n9\n1\ntwo\n");
}

#[test]
fn explicit_type_instantiation() {
    let out = run_source(
        r#"fun identity[T](x: T): T = x
fun main(): IO[Null] = do {
    print(toStr(identity[Nat](41) + 1))
    print(identity[Str]("ok"))
}"#,
    );
    assert_eq!(out, "42\nok\n");
}

#[test]
fn nested_generic_instantiation() {
    let out = run_source(
        r#"struct Box[T](value: T)
fun unbox[T](b: Box[T]): T = b.value
fun main(): IO[Null] = do {
    var nested = Box(Box(7))
    print(toStr(unbox(unbox(nested))))
}"#,
    );
    assert_eq!(out, "7\n");
}

#[test]
fn generic_union_type() {
    let out = run_source(
        r#"struct SomeVal[T](v: T)
struct NoVal
type Maybe[T] = SomeVal[T] | NoVal
fun unwrap[T](m: Maybe[T], fallback: T): T = when(m) {
    is SomeVal(v) -> v
    NoVal -> fallback
}
fun main(): IO[Null] = do {
    var a: Maybe[Nat] = SomeVal(3)
    var b: Maybe[Nat] = NoVal
    print(toStr(unwrap(a, 0)))
    print(toStr(unwrap(b, 99)))
    var c: Maybe[Str] = SomeVal("yes")
    print(unwrap(c, "no"))
}"#,
    );
    assert_eq!(out, "3\n99\nyes\n");
}

#[test]
fn generic_lambda_passed_directly() {
    let out = run_source(
        r#"fun applyFn(f: (Nat) => Nat, x: Nat): Nat = f(x)
fun main(): IO[Null] = do {
    print(toStr(applyFn({ y => y + 1 }, 10)))
    print(toStr(applyFn({ y: Nat => y * 3 }, 14)))
}"#,
    );
    assert_eq!(out, "11\n42\n");
}

#[test]
fn generic_function_value_instantiated_at_use() {
    let out = run_source(
        r#"fun double[T](x: T): T = x
fun main(): IO[Null] = do {
    var f: (Nat) => Nat = double
    print(toStr(f(21)))
    var g: (Str) => Str = double
    print(g("same"))
}"#,
    );
    assert_eq!(out, "21\nsame\n");
}

#[test]
fn generic_recursion() {
    let out = run_source(
        r#"fun repeatStr[T](x: T, n: Nat): Nat = if (n == 0) 0 else 1 + repeatStr(x, n - 1)
fun main(): IO[Null] = print(toStr(repeatStr("a", 5)))"#,
    );
    assert_eq!(out, "5\n");
}

#[test]
fn multi_member_trait_witness() {
    let out = run_source(
        r#"trait Show { fun show(): Str }
trait Named { fun name(): Str }
struct User(name: Str)
fun User.show(): Str = self.name
fun User.name(): Str = self.name
fun both[T: Show](x: T): Str = x.show()
fun main(): IO[Null] = do {
    var u: Named = User("amy")
    print(u.name())
    print(both(User("bob")))
}"#,
    );
    assert_eq!(out, "amy\nbob\n");
}

#[test]
fn missing_trait_witness_is_rejected() {
    assert!(has_error(
        r#"trait Show { fun show(): Str }
struct User(name: Str)
fun render[T: Show](x: T): Str = x.show()
fun main(): IO[Null] = print(render(User("amy")))"#
    ));
}

#[test]
fn user_defined_list_type_recursion() {
    let out = run_source(
        r#"struct Nil
struct Cons[T](head: T, tail: MyList[T])
type MyList[T] = Nil | Cons[T]
fun myLength[T](xs: MyList[T]): Nat = when(xs) {
    Nil -> 0
    is Cons(h, t) -> 1 + myLength(t)
}
fun myContains(xs: MyList[Nat], n: Nat): Bool = when(xs) {
    Nil -> False
    is Cons(h, t) -> if (h == n) True else myContains(t, n)
}
fun main(): IO[Null] = do {
    var xs: MyList[Nat] = Cons(1, Cons(2, Nil))
    print(toStr(myLength(xs)))
    print(if (myContains(xs, 2)) "yes" else "no")
    print(if (myContains(xs, 3)) "yes" else "no")
}"#,
    );
    assert_eq!(out, "2\nyes\nno\n");
}

use std::fs;
use std::path::Path;
use std::process::Command;

use subl_ir::Severity;

/// Compile `source` with the frontend into a temp `.subl` file and return the
/// resulting IR. Panics on frontend errors.
fn compile(dir: &Path, source: &str) -> subl_ir::IrFile {
    let src = dir.join("main.subl");
    fs::write(&src, source).expect("write source");
    let ir = subl_frontend::compile_project(dir).expect("frontend compile");
    // Exercise the same binary .sir container the CLI consumes.
    let bytes = ir.to_bytes().expect("serialize .sir");
    let ir = subl_ir::IrFile::from_bytes(&bytes).expect("parse .sir");
    let errors: Vec<_> = ir
        .diags
        .iter()
        .filter(|d| matches!(d.severity, Severity::Error))
        .collect();
    assert!(errors.is_empty(), "unexpected diagnostics: {errors:?}");
    ir
}

fn clang_available() -> bool {
    Command::new("clang")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn run_exe(exe: &Path, stdin: Option<&str>) -> (bool, String) {
    let mut cmd = Command::new(exe);
    if stdin.is_some() {
        cmd.stdin(std::process::Stdio::piped());
    }
    let mut child = cmd
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn exe");
    if let Some(input) = stdin {
        use std::io::Write;
        child
            .stdin
            .as_mut()
            .expect("stdin")
            .write_all(input.as_bytes())
            .expect("write stdin");
    }
    let out = child.wait_with_output().expect("wait exe");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn hello_world_runs_end_to_end() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ir = compile(dir.path(), "fun main(): IO[Null] = print(\"hello\")");

    let out = dir.path().join("dist");
    let report = subl_backend_llvm::build(&ir, &out, &subl_backend_llvm::BuildOptions::default())
        .expect("backend build");

    let ll = fs::read_to_string(out.join("main.ll")).expect("read main.ll");
    assert!(ll.contains("define i32 @main()"), "missing C main:\n{ll}");
    assert!(ll.contains("rt_print_str"), "missing print runtime call");

    if clang_available() {
        let exe = report.exe_path.expect("exe path");
        let (ok, stdout) = run_exe(&exe, None);
        assert!(ok, "exe failed");
        assert_eq!(stdout.trim(), "hello");
    }
}

#[test]
fn arithmetic_struct_and_recursion() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = r#"
struct Point(x: Nat, y: Nat)
fun sum(n: Nat, acc: Nat): Nat =
    if (n == 0) acc else sum(n - 1, acc + n)
fun main(): IO[Null] = do {
    var p: Point = Point(30, 12)
    print(toStr(p.x + p.y))
    print(toStr(sum(10, 0)))
    print(toStr(7 * 6 - 2))
}
"#;
    let ir = compile(dir.path(), source);
    let out = dir.path().join("dist");
    let report = subl_backend_llvm::build(&ir, &out, &subl_backend_llvm::BuildOptions::default())
        .expect("backend build");
    if clang_available() {
        let exe = report.exe_path.expect("exe path");
        let (ok, stdout) = run_exe(&exe, None);
        assert!(ok, "exe failed");
        assert_eq!(stdout, "42\n55\n40\n");
    }
}

#[test]
fn read_line_echo() {
    let dir = tempfile::tempdir().expect("tempdir");
    // `readLine` is a trusted-stdlib @root, so mount a minimal stdlib that only
    // contains core.subl (avoids pulling in the full stdlib prover workload).
    let mini = dir.path().join("mini-stdlib");
    fs::create_dir(&mini).expect("mini stdlib");
    let core = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../stdlib/core.subl");
    fs::copy(&core, mini.join("core.subl")).expect("copy core.subl");
    fs::write(
        mini.join("prelude.subl"),
        r#"
struct Ok[T](value: T)
struct Err[E](error: E)
type Result[T, E] = Ok[T] | Err[E]
struct Nil
struct Cons[T](head: T, tail: List[T])
type List[T] = Nil | Cons[T]
struct Pair[A, B](first: A, second: B)
struct StrPair(first: Str, second: Str)
"#,
    )
    .expect("write prelude");
    fs::write(
        dir.path().join(".settings"),
        format!("mount stdlib {}\n", mini.display()),
    )
    .expect("write settings");
    let source = r#"
fun main(): IO[Null] = do {
    var line <- stdlib::readLine()
    print(line)
}
"#;
    let ir = compile(dir.path(), source);
    let out = dir.path().join("dist");
    let report = subl_backend_llvm::build(&ir, &out, &subl_backend_llvm::BuildOptions::default())
        .expect("backend build");
    if clang_available() {
        let exe = report.exe_path.expect("exe path");
        let (ok, stdout) = run_exe(&exe, Some("typed-hello\n"));
        assert!(ok, "exe failed");
        assert_eq!(stdout.trim(), "typed-hello");
    }
}

#[test]
fn generic_list_result_program() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = r#"
struct Nil
struct Cons[T](head: T, tail: List[T])
type List[T] = Nil | Cons[T]

struct Ok[T](value: T)
struct Err[E](error: E)
type Result[T, E] = Ok[T] | Err[E]

fun listSum(xs: List[Nat]): Nat = when (xs) {
    Nil -> 0
    is Cons(h, t) -> h + listSum(t)
}
fun listLen[T](xs: List[T]): Nat = when (xs) {
    Nil -> 0
    is Cons(_, t) -> 1 + listLen(t)
}
fun getOr(xs: List[Nat], i: Nat): Result[Nat, Str] = when (xs) {
    Nil -> Err("out of bounds")
    is Cons(h, t) -> if (i == 0) Ok(h) else getOr(t, i - 1)
}
fun natOf(r: Result[Nat, Str]): Nat = when (r) {
    is Ok(v) -> v
    is Err(_) -> 99
}
fun main(): IO[Null] = do {
  var xs: List[Nat] = Cons(10, Cons(20, Cons(30, Nil)))
  print(toStr(listSum(xs)))
  print(toStr(listLen(xs)))
  print(toStr(natOf(getOr(xs, 1))))
  print(toStr(natOf(getOr(xs, 9))))
}
"#;
    let ir = compile(dir.path(), source);
    let out = dir.path().join("dist");
    let report = subl_backend_llvm::build(&ir, &out, &subl_backend_llvm::BuildOptions::default())
        .expect("backend build");
    if clang_available() {
        let exe = report.exe_path.expect("exe path");
        let (ok, stdout) = run_exe(&exe, None);
        assert!(ok, "exe failed");
        assert_eq!(stdout, "60\n3\n20\n99\n");
    }
}

#[test]
fn lambda_as_value_runs_end_to_end() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = r#"
fun applyTwice(f: (Nat) => Nat, x: Nat): Nat = f(f(x))
fun inc(n: Nat): Nat = n + 1
fun main(): IO[Null] = do {
    print(toStr(applyTwice({ n => n + 1 }, 40)))
    print(toStr(applyTwice(inc, 40)))
}
"#;
    let ir = compile(dir.path(), source);
    let out = dir.path().join("dist");
    let report = subl_backend_llvm::build(&ir, &out, &subl_backend_llvm::BuildOptions::default())
        .expect("lambda values build");
    if clang_available() {
        let exe = report.exe_path.expect("exe path");
        let (ok, stdout) = run_exe(&exe, None);
        assert!(ok, "exe failed");
        assert_eq!(stdout, "42\n42\n");
    }
}

#[test]
fn ir_only_build_writes_ll_without_toolchain() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ir = compile(dir.path(), "fun main(): IO[Null] = print(\"hello\")");
    let out = dir.path().join("dist");
    let report = subl_backend_llvm::build(
        &ir,
        &out,
        &subl_backend_llvm::BuildOptions {
            ir_only: true,
            ..Default::default()
        },
    )
    .expect("ir-only build");
    assert!(report.ll_path.exists());
    assert!(report.exe_path.is_none());
    let ll = fs::read_to_string(&report.ll_path).expect("read ll");
    assert!(ll.contains("@malloc"));
}

// ---------------------------------------------------------------------------
// Gap coverage: closures, traits, Rat, aggregate printing, runtime type tests,
// do/bind IO, real stdlib listSum.
// ---------------------------------------------------------------------------

/// Compile `source` as a project with the root stdlib mounted, build it with
/// the LLVM backend and run it.
fn run_stdlib_program(dir: &Path, source: &str, stdin: Option<&str>) -> String {
    let stdlib = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../stdlib");
    fs::write(
        dir.join(".settings"),
        format!("mount stdlib {}\nbudget 20000\n", stdlib.display()),
    )
    .expect("write settings");
    let ir = compile(dir, source);
    let out = dir.join("dist");
    let report = subl_backend_llvm::build(&ir, &out, &subl_backend_llvm::BuildOptions::default())
        .expect("backend build");
    let exe = report.exe_path.expect("exe path (clang required)");
    let (ok, stdout) = run_exe(&exe, stdin);
    assert!(ok, "exe failed");
    stdout
}

#[test]
fn closures_capture_and_apply() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = r#"
fun addn(n: Nat): (Nat) => Nat = { x => x + n }
fun applyFn(f: (Nat) => Nat, x: Nat): Nat = f(f(x))
fun main(): IO[Null] = do {
    var g = addn(10)
    print(toStr(g(5)))
    print(toStr(applyFn(g, 100)))
    var h: (Nat, Nat) => Nat = { x, y => x * y }
    print(toStr(h(6, 7)))
}
"#;
    let ir = compile(dir.path(), source);
    let out = dir.path().join("dist");
    let report = subl_backend_llvm::build(&ir, &out, &subl_backend_llvm::BuildOptions::default())
        .expect("backend build");
    if clang_available() {
        let exe = report.exe_path.expect("exe path");
        let (ok, stdout) = run_exe(&exe, None);
        assert!(ok, "exe failed");
        assert_eq!(stdout, "15\n120\n42\n");
    }
}

#[test]
fn traits_dispatch_and_upcast() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = r#"
trait Parent { fun p(): Str }
trait Child: Parent { fun c(): Str }
trait Show { fun show(): Str }

struct S(value: Nat)
fun S.p(): Str = "p"
fun S.c(): Str = "c"
fun S.show(): Str = "s"

fun parentValue(x: Parent): Str = x.p()
fun isParent(x: Any): Str = when(x) {
    is Parent -> "parent"
    else -> "no"
}
fun isShow(x: Any): Str = when(x) {
    is Show -> "show"
    else -> "no"
}
fun main(): IO[Null] = do {
    var c: Child = S(0)
    var p: Parent = c
    print(p.p())
    print(c.c())
    print(parentValue(c))
    print(isParent(c))
    var s: Show = S(1)
    print(s.show())
    print(isShow(s))
    print(isShow(S(2)))
}
"#;
    let ir = compile(dir.path(), source);
    let out = dir.path().join("dist");
    let report = subl_backend_llvm::build(&ir, &out, &subl_backend_llvm::BuildOptions::default())
        .expect("backend build");
    if clang_available() {
        let exe = report.exe_path.expect("exe path");
        let (ok, stdout) = run_exe(&exe, None);
        assert!(ok, "exe failed");
        assert_eq!(stdout, "p\nc\np\nparent\ns\nshow\nno\n");
    }
}

#[test]
fn constrained_generic_dictionary_passing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = r#"
trait Show { fun show(): Str }
struct User(name: Str)
fun User.show(): Str = self.name
fun render[T: Show](x: T): Str = x.show()
fun twice[T: Show](x: T): Str = render(x)
fun main(): IO[Null] = do {
    print(render(User("a")))
    print(twice(User("b")))
}
"#;
    let ir = compile(dir.path(), source);
    let out = dir.path().join("dist");
    let report = subl_backend_llvm::build(&ir, &out, &subl_backend_llvm::BuildOptions::default())
        .expect("backend build");
    if clang_available() {
        let exe = report.exe_path.expect("exe path");
        let (ok, stdout) = run_exe(&exe, None);
        assert!(ok, "exe failed");
        assert_eq!(stdout, "a\nb\n");
    }
}

#[test]
fn rat_arithmetic_and_printing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = r#"
fun main(): IO[Null] = do {
    var a = 1.5
    var b = 0.5
    print(toStr(a + b))
    print(toStr(a - b))
    print(toStr(a * b))
    print(toStr(a / b))
    print(toStr(1 + 0.5))
    print(if (a > b) "gt" else "le")
    print(if (a == 1.5) "eq" else "ne")
}
"#;
    let ir = compile(dir.path(), source);
    let out = dir.path().join("dist");
    let report = subl_backend_llvm::build(&ir, &out, &subl_backend_llvm::BuildOptions::default())
        .expect("backend build");
    if clang_available() {
        let exe = report.exe_path.expect("exe path");
        let (ok, stdout) = run_exe(&exe, None);
        assert!(ok, "exe failed");
        assert_eq!(stdout, "2\n1\n3/4\n3\n3/2\ngt\neq\n");
    }
}

#[test]
fn aggregate_printing_matches_js() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = r#"
struct Point(x: Nat, y: Nat)
struct Nil
struct Cons[T](head: T, tail: List[T])
type List[T] = Nil | Cons[T]
fun main(): IO[Null] = do {
    print(toStr(Point(1, 2)))
    print(toStr((1, "a", True)))
    print(toStr((1, 2)))
    print(toStr(Cons(1, Cons(2, Nil))))
    print(toStr(Null))
    print(toStr(True))
    print(toStr(1.5))
}
"#;
    let ir = compile(dir.path(), source);
    let out = dir.path().join("dist");
    let report = subl_backend_llvm::build(&ir, &out, &subl_backend_llvm::BuildOptions::default())
        .expect("backend build");
    if clang_available() {
        let exe = report.exe_path.expect("exe path");
        let (ok, stdout) = run_exe(&exe, None);
        assert!(ok, "exe failed");
        // Mirrors JS `String(value)`: structs are [object Object], tuples join
        // with commas, union members are objects, null/bool/rat format.
        assert_eq!(
            stdout,
            "[object Object]\n1,a,true\n1,2\n[object Object]\nnull\ntrue\n3/2\n"
        );
    }
}

#[test]
fn runtime_type_tests_are_exact() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = r#"
struct P(x: Nat, y: Nat)
fun classify(x: Any): Str = when(x) {
    is Str -> "str"
    is Bool -> "bool"
    is Nat -> "nat"
    is Rat -> "rat"
    is Int -> "int"
    is P(_, _) -> "p"
    else -> "other"
}
fun main(): IO[Null] = do {
    print(classify("s"))
    print(classify(True))
    print(classify(Null))
    print(classify(1.5))
    print(classify(3))
    print(classify(P(1, 2)))
    print(if ((1, "a") is (Nat, Str)) "tuple-ok" else "tuple-no")
    print(if ((1, 2) is (Nat, Str)) "tuple-ok" else "tuple-no")
}
"#;
    let ir = compile(dir.path(), source);
    let out = dir.path().join("dist");
    let report = subl_backend_llvm::build(&ir, &out, &subl_backend_llvm::BuildOptions::default())
        .expect("backend build");
    if clang_available() {
        let exe = report.exe_path.expect("exe path");
        let (ok, stdout) = run_exe(&exe, None);
        assert!(ok, "exe failed");
        assert_eq!(
            stdout,
            "str\nbool\nother\nrat\nnat\np\ntuple-ok\ntuple-no\n"
        );
    }
}

#[test]
fn do_bind_io_is_lazy() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = r#"
fun log(msg: Str): IO[Str] = do {
    print(msg)
    msg
}
fun main(): IO[Null] = do {
    print("before")
    var x <- log("inner")
    print(x)
    var y = log("not-run")
    print("after")
}
"#;
    let ir = compile(dir.path(), source);
    let out = dir.path().join("dist");
    let report = subl_backend_llvm::build(&ir, &out, &subl_backend_llvm::BuildOptions::default())
        .expect("backend build");
    if clang_available() {
        let exe = report.exe_path.expect("exe path");
        let (ok, stdout) = run_exe(&exe, None);
        assert!(ok, "exe failed");
        // Mirrors the JS backend: `var y = <IO action>` sequences (runs) the
        // action to produce the binding, while `var y = <plain value>` is pure.
        assert_eq!(stdout, "before\ninner\ninner\nnot-run\nafter\n");
    }
}

#[test]
fn stdlib_list_sum_with_lambda() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = r#"
fun main(): IO[Null] = do {
    var xs: stdlib::List[Nat] = stdlib::Cons(1, stdlib::Cons(2, stdlib::Cons(3, stdlib::Nil)))
    print(toStr(stdlib::listSum(xs)))
    print(toStr(stdlib::listSum(stdlib::listMap(xs, { n => n * 10 }))))
    print(toStr(stdlib::listLength(stdlib::listFilter(xs, { n => n != 2 }))))
}
"#;
    let out = run_stdlib_program(dir.path(), source, None);
    assert_eq!(out, "6\n60\n2\n");
}

#[test]
fn tail_recursion_does_not_overflow() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = r#"
fun loop(n: Nat, acc: Nat): Nat = if (n == 0) acc else loop(n - 1, acc + n)
fun main(): IO[Null] = print(toStr(loop(100000, 0)))
"#;
    let ir = compile(dir.path(), source);
    let out = dir.path().join("dist");
    let report = subl_backend_llvm::build(&ir, &out, &subl_backend_llvm::BuildOptions::default())
        .expect("backend build");
    if clang_available() {
        let exe = report.exe_path.expect("exe path");
        let (ok, stdout) = run_exe(&exe, None);
        assert!(ok, "exe failed (stack overflow?)");
        assert_eq!(stdout.trim(), "5000050000");
    }
}

#[test]
fn nested_local_recursive_function() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = r#"
fun main(): IO[Null] = do {
    var base = 10
    fun fact(n: Nat): Nat = if (n == 0) 1 else n * fact(n - 1)
    fun addBase(x: Nat): Nat = x + base
    print(toStr(fact(5)))
    print(toStr(addBase(5)))
}
"#;
    let ir = compile(dir.path(), source);
    let out = dir.path().join("dist");
    let report = subl_backend_llvm::build(&ir, &out, &subl_backend_llvm::BuildOptions::default())
        .expect("backend build");
    if clang_available() {
        let exe = report.exe_path.expect("exe path");
        let (ok, stdout) = run_exe(&exe, None);
        assert!(ok, "exe failed");
        assert_eq!(stdout, "120\n15\n");
    }
}

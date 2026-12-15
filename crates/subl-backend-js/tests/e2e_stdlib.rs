//! E2E tests that mount the real stdlib (`mount stdlib ../../stdlib`), so the
//! stdlib project has to type-check and prove once per test. Each project gets
//! a generous proof budget in `.settings` because the default 8 s per
//! obligation can time out on a loaded machine, and the programs are grouped
//! into a handful of large ones because each compile is expensive.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use subl_ir::Severity;

fn stdlib_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../stdlib")
}

fn cases_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance/cases")
}

/// Compile a project directory, emit JS, run it with node.
/// `files` are (relative path, contents). Returns stdout.
fn run_project(files: &[(&str, &str)], stdin: Option<&str>) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let settings = format!(
        "mount stdlib {}\nbudget 300000\nsteps 4000000\n",
        stdlib_dir().display()
    );
    fs::write(root.join(".settings"), settings).expect("settings");
    for (rel, contents) in files {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("mkdir");
        }
        fs::write(path, contents).expect("write source");
    }

    let ir = subl_frontend::compile_project(root).expect("frontend compile");
    let errors: Vec<_> = ir
        .diags
        .iter()
        .filter(|d| matches!(d.severity, Severity::Error))
        .collect();
    assert!(errors.is_empty(), "unexpected diagnostics: {errors:?}");

    let out = root.join("dist");
    subl_backend_js::emit(&ir, &out).expect("emit js");
    let mut command = Command::new("node");
    command
        .arg(out.join("main.mjs"))
        .current_dir(&out)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = match stdin {
        Some(input) => {
            command.stdin(Stdio::piped());
            let mut child = command.spawn().expect("spawn node");
            if let Some(mut handle) = child.stdin.take() {
                handle.write_all(input.as_bytes()).expect("write stdin");
            }
            child.wait_with_output().expect("wait node")
        }
        None => command.output().expect("run node"),
    };
    assert!(
        output.status.success(),
        "node failed: {}\n{}",
        String::from_utf8_lossy(&output.stderr),
        fs::read_to_string(out.join("main.mjs")).unwrap_or_default()
    );
    String::from_utf8_lossy(&output.stdout).to_string()
}

#[test]
fn stdlib_strings_and_option_result() {
    let out = run_project(
        &[(
            "main.subl",
            r#"fun main(): IO[Null] = do {
    print(toStr(stdlib::strLength("héllo")))
    print(stdlib::strCharAt("héllo", 1))
    print(stdlib::strUpper("aBc"))
    print(stdlib::strConcat("x", "y"))
    print(stdlib::strRepeat("ab", 3))
    print(stdlib::strJoin(stdlib::Cons("a", stdlib::Cons("b", stdlib::Cons("c", stdlib::Nil))), "-"))
    print(if (stdlib::strIsEmpty("")) "empty" else "no")
    print(stdlib::strSurround("[", "x", "]"))
    print(toStr(stdlib::strLength("😀")))
    var o: stdlib::Option[Nat] = stdlib::some(5)
    print(toStr(stdlib::optionGetOr(o, 0)))
    var n: stdlib::Option[Nat] = stdlib::none[Nat]()
    print(toStr(stdlib::optionGetOr(n, 7)))
    print(toStr(stdlib::optionGetOr(stdlib::optionMap(o, { x: Nat => x * 2 }), 0)))
    var okv: stdlib::Result[Nat, Str] = stdlib::Ok(5)
    var errv: stdlib::Result[Nat, Str] = stdlib::Err("e")
    print(toStr(stdlib::resultGetOr(okv, 0)))
    print(toStr(stdlib::resultGetOr(errv, 9)))
    print(toStr(stdlib::resultGetOr(stdlib::resultAndThen(okv, { x: Nat => stdlib::Ok(x * 3) }), 0)))
}"#,
        )],
        None,
    );
    assert_eq!(
        out,
        "5\né\nABC\nxy\nababab\na-b-c\nempty\n[x]\n2\n5\n7\n10\n5\n9\n15\n"
    );
}

#[test]
fn stdlib_lists() {
    let out = run_project(
        &[(
            "main.subl",
            r#"fun printList(xs: stdlib::List[Nat]): IO[Null] = when(xs) {
    stdlib::Nil -> print("end")
    is stdlib::Cons(h, t) -> do { print(toStr(h)); printList(t) }
}
fun main(): IO[Null] = do {
    var xs: stdlib::List[Nat] = stdlib::Cons(5, stdlib::Cons(1, stdlib::Cons(3, stdlib::Cons(2, stdlib::Cons(4, stdlib::Nil)))))
    print(toStr(stdlib::listLength(xs)))
    printList(stdlib::listAppend(xs, stdlib::Cons(9, stdlib::Nil)))
    printList(stdlib::listMap(xs, { x: Nat => x * 10 }))
    printList(stdlib::listFilter(xs, { x: Nat => x > 3 }))
    printList(stdlib::listReverse(xs))
    printList(stdlib::listRange(3))
    print(toStr(stdlib::listFold(xs, 0, { acc: Nat, x: Nat => acc + x })))
    printList(stdlib::listSlice(xs, 1, 4))
    printList(stdlib::listSort(xs, { a: Nat, b: Nat => a < b }))
    var first = stdlib::listGet(xs, 0)
    when(first) { is stdlib::Ok(v) -> print(toStr(v)); is stdlib::Err(e) -> print("unexpected") }
    var oob = stdlib::listGet(xs, 99)
    when(oob) { is stdlib::Ok(v) -> print("unexpected"); is stdlib::Err(e) -> print("oob") }
    print(toStr(stdlib::listSum(1..4)))
    print(toStr(stdlib::listLength(0..0)))
}"#,
        )],
        None,
    );
    assert_eq!(out, "5\n5\n1\n3\n2\n4\n9\nend\n50\n10\n30\n20\n40\nend\n5\n4\nend\n4\n2\n3\n1\n5\nend\n2\n1\n0\nend\n15\n1\n3\n2\n4\nend\n1\n2\n3\n4\n5\nend\n5\noob\n10\n1\n");
}

#[test]
fn stdlib_map_and_set() {
    let out = run_project(
        &[(
            "main.subl",
            r#"fun eqNat(a: Nat, b: Nat): Bool = a == b
fun main(): IO[Null] = do {
    var m = stdlib::mapInsert(stdlib::mapNew[Nat, Nat](), 1, 10, eqNat)
    var m2 = stdlib::mapInsert(m, 2, 20, eqNat)
    print(toStr(stdlib::mapLookup(m2, 2, 99, eqNat)))
    print(toStr(stdlib::mapCount(m2)))
    var m3 = stdlib::mapDelete(m2, 1, eqNat)
    print(toStr(stdlib::mapLookup(m3, 1, 99, eqNat)))
    print(toStr(stdlib::listSum(stdlib::mapKeys(m3))))
    var s1 = stdlib::setFromList(stdlib::Cons(1, stdlib::Cons(2, stdlib::Cons(3, stdlib::Nil))), eqNat)
    var s2 = stdlib::setFromList(stdlib::Cons(3, stdlib::Cons(4, stdlib::Nil)), eqNat)
    print(toStr(stdlib::setCount(s1)))
    print(toStr(stdlib::setCount(stdlib::setMerge(s1, s2, eqNat))))
    print(toStr(stdlib::setCount(stdlib::setIntersect(s1, s2, eqNat))))
    print(toStr(stdlib::setCount(stdlib::setDifference(s1, s2, eqNat))))
    print(toStr(stdlib::listSum(stdlib::setToList(s1))))
}"#,
        )],
        None,
    );
    assert_eq!(out, "20\n2\n99\n2\n3\n4\n1\n2\n6\n");
}

#[test]
fn stdlib_io_stdin_files_and_results() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("payload.txt");
    let source = format!(
        r#"fun main(): IO[Null] = do {{
    var a <- stdlib::readLine()
    var b <- stdlib::readLine()
    print(a)
    print(b)
    var eof <- stdlib::readLine()
    print("["); print(eof); print("]")
    stdlib::writeFile("{}", "omega-payload")
    var contents <- stdlib::readFile("{}")
    print(contents)
    var missing <- stdlib::readFileResult("/nonexistent/missing.txt")
    when(missing) {{ is stdlib::Ok(s) -> print("ok"); is stdlib::Err(e) -> print("error") }}
    var wrote <- stdlib::writeFileResult("{}", "hello")
    when(wrote) {{ is stdlib::Ok(v) -> print("wrote"); is stdlib::Err(e) -> print("write-error") }}
    var bad <- stdlib::writeFileResult("/nonexistent-dir/payload.txt", "hello")
    when(bad) {{ is stdlib::Ok(v) -> print("wrote"); is stdlib::Err(e) -> print("write-error") }}
    var reread <- stdlib::readFileResult("{}")
    when(reread) {{ is stdlib::Ok(s) -> print(s); is stdlib::Err(e) -> print("read-error") }}
}}"#,
        path.display(),
        path.display(),
        path.display(),
        path.display()
    );
    let out = run_project(&[("main.subl", &source)], Some("first\nsecond\n"));
    assert_eq!(
        out,
        "first\nsecond\n[\n\n]\nomega-payload\nerror\nwrote\nwrite-error\nhello\n"
    );
    assert_eq!(fs::read_to_string(&path).expect("written"), "hello");
}

#[test]
fn stdlib_parallel_combinators() {
    let out = run_project(
        &[(
            "main.subl",
            r#"fun act(n: Nat): IO[stdlib::Result[Nat, Str]] = stdlib::ioOk(n)
fun mapAct(n: Nat): IO[stdlib::Result[Nat, Str]] = stdlib::ioOk(n * 10)
fun main(): IO[Null] = do {
    var pair <- stdlib::par2(act(1), act(2))
    when(pair) {
        is stdlib::Ok(pv) -> do {
            print(toStr(pv.first)); print(toStr(pv.second))
        }
        is stdlib::Err(e) -> print("err")
    }
    var xs = stdlib::Cons(act(1), stdlib::Cons(act(2), stdlib::Cons(act(3), stdlib::Nil)))
    var all <- stdlib::parAll(xs)
    when(all) { is stdlib::Ok(list) -> print(toStr(stdlib::listSum(list))); is stdlib::Err(e) -> print("err") }
    var natXs = stdlib::Cons(1, stdlib::Cons(2, stdlib::Cons(3, stdlib::Nil)))
    var mapped <- stdlib::parMap(natXs, { x: Nat => mapAct(x) })
    when(mapped) { is stdlib::Ok(list) -> print(toStr(stdlib::listSum(list))); is stdlib::Err(e) -> print("err") }
}"#,
        )],
        None,
    );
    assert_eq!(out, "1\n2\n6\n60\n");
}

#[test]
fn stdlib_eq_ord_traits() {
    let out = run_project(
        &[(
            "main.subl",
            r#"struct Pt(x: Nat, y: Nat)
fun Pt.eq(other: Pt): Bool = self.x == other.x && self.y == other.y
fun Pt.compare(other: Pt): Int =
    if (self.x < other.x) (0 - 1)
    else if (self.x > other.x) 1
    else if (self.y < other.y) (0 - 1)
    else if (self.y > other.y) 1
    else 0
fun main(): IO[Null] = do {
    var e: stdlib::Eq[Pt] = Pt(1, 2)
    print(if (e.eq(Pt(1, 2))) "eq" else "ne")
    print(if (e.eq(Pt(3, 4))) "eq" else "ne")
    var o: stdlib::Ord[Pt] = Pt(1, 2)
    print(toStr(o.compare(Pt(1, 1))))
    print(toStr(o.compare(Pt(1, 3))))
}"#,
        )],
        None,
    );
    assert_eq!(out, "eq\nne\n1\n-1\n");
}

#[test]
fn conformance_case_io_bind_matches_expected_stdout() {
    // Re-use the checked-in conformance program as an e2e fixture.
    let case = cases_dir().join("io-bind");
    let ir = subl_frontend::compile_project(&case).expect("compile io-bind");
    let errors: Vec<_> = ir
        .diags
        .iter()
        .filter(|d| matches!(d.severity, Severity::Error))
        .collect();
    assert!(errors.is_empty(), "unexpected diagnostics: {errors:?}");
    let dir = tempfile::tempdir().expect("tempdir");
    let out = dir.path().join("dist");
    subl_backend_js::emit(&ir, &out).expect("emit js");
    let mut child = Command::new("node")
        .arg(out.join("main.mjs"))
        .current_dir(&out)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn node");
    if let Some(mut handle) = child.stdin.take() {
        handle.write_all(b"omega\n").expect("stdin");
    }
    let output = child.wait_with_output().expect("wait");
    assert!(
        output.status.success(),
        "node failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected = fs::read_to_string(case.join("expect/stdout.txt")).expect("expected stdout");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim_end(),
        expected.trim_end()
    );
}

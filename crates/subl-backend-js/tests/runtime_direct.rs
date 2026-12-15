//! Direct tests of the emitted `runtime.mjs` helpers (no frontend compile per
//! case beyond the one hello program used to obtain a runtime copy).

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use subl_ir::Severity;

/// Emit a trivial program and return the dist dir holding runtime.mjs.
fn dist_dir() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let ir = subl_frontend::compile_source("main.subl", "fun main(): IO[Null] = print(\"hello\")")
        .expect("frontend compile");
    assert!(ir
        .diags
        .iter()
        .all(|d| !matches!(d.severity, Severity::Error)));
    let out = dir.path().join("dist");
    subl_backend_js::emit(&ir, &out).expect("emit js");
    (dir, out)
}

/// Run a JS snippet importing the emitted runtime; returns stdout.
fn run_snippet(dist: &Path, body: &str) -> String {
    let script = dist.join("snippet.mjs");
    fs::write(&script, format!(
        "import {{ __io, __num, __rat, __ratFromDecimal, __root, __toStr }} from \"./runtime.mjs\";\n{body}\n"
    )).expect("write snippet");
    let output = Command::new("node")
        .arg(&script)
        .output()
        .expect("run node");
    assert!(
        output.status.success(),
        "node failed: {}\n--- snippet:\n{body}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn ser() -> &'static str {
    // JSON replacer rendering BigInts readably in the snippets below.
    r#"const ser = (v) => JSON.stringify(v, (k, x) => typeof x === "bigint" ? String(x) + "n" : x);"#
}

#[test]
fn rat_normalises_and_unifies_denominator_sign() {
    let (_d, dist) = dist_dir();
    let out = run_snippet(
        &dist,
        &format!(
            r#"{}
console.log(ser(__rat(2n, 4n)));
console.log(ser(__rat(-2n, -4n)));
console.log(ser(__rat(2n, -4n)));
console.log(ser(__rat(6n, 3n)));
console.log(ser(__rat(0n, 5n)));
"#,
            ser()
        ),
    );
    assert_eq!(out, "{\"__rat\":true,\"n\":\"1n\",\"d\":\"2n\"}\n{\"__rat\":true,\"n\":\"1n\",\"d\":\"2n\"}\n{\"__rat\":true,\"n\":\"-1n\",\"d\":\"2n\"}\n\"2n\"\n\"0n\"\n");
}

#[test]
fn rat_zero_denominator_is_kept_not_rejected() {
    let (_d, dist) = dist_dir();
    let out = run_snippet(
        &dist,
        &format!(
            r#"{}
console.log(ser(__rat(0n, 0n)));
console.log(ser(__rat(1n, 0n)));
console.log(ser(__num.ratDiv(1n, 0n)));
"#,
            ser()
        ),
    );
    assert_eq!(out, "{\"__rat\":true,\"n\":\"0n\",\"d\":\"0n\"}\n{\"__rat\":true,\"n\":\"1n\",\"d\":\"0n\"}\n{\"__rat\":true,\"n\":\"1n\",\"d\":\"0n\"}\n");
}

#[test]
fn rat_from_decimal_builds_exact_rationals() {
    let (_d, dist) = dist_dir();
    let out = run_snippet(
        &dist,
        &format!(
            r#"{}
console.log(ser(__ratFromDecimal("1.25")));
console.log(ser(__ratFromDecimal("0.1")));
console.log(ser(__ratFromDecimal("3.0")));
"#,
            ser()
        ),
    );
    assert_eq!(out, "{\"__rat\":true,\"n\":\"5n\",\"d\":\"4n\"}\n{\"__rat\":true,\"n\":\"1n\",\"d\":\"10n\"}\n\"3n\"\n");
}

#[test]
fn num_ops_on_bigints_and_rats() {
    let (_d, dist) = dist_dir();
    let out = run_snippet(
        &dist,
        &format!(
            r#"{}
console.log(ser(__num.add(2n, 3n)));
console.log(ser(__num.sub(2n, 5n)));
console.log(ser(__num.mul(6n, 7n)));
console.log(ser(__num.div(7n, 2n)));
console.log(ser(__num.div(-7n, 2n)));
console.log(ser(__num.mod(-7n, 3n)));
console.log(ser(__num.add(__ratFromDecimal("1.5"), 1n)));
console.log(ser(__num.mul(__ratFromDecimal("0.5"), __ratFromDecimal("0.5"))));
console.log(__toStr(__num.add(__ratFromDecimal("1.5"), 1n)));
"#,
            ser()
        ),
    );
    assert_eq!(out, "\"5n\"\n\"-3n\"\n\"42n\"\n\"3n\"\n\"-3n\"\n\"-1n\"\n{\"__rat\":true,\"n\":\"5n\",\"d\":\"2n\"}\n{\"__rat\":true,\"n\":\"1n\",\"d\":\"4n\"}\n5/2\n");
}

#[test]
fn num_comparisons_cross_multiply_rats() {
    let (_d, dist) = dist_dir();
    let out = run_snippet(
        &dist,
        r#"
console.log(__num.lt(__ratFromDecimal("0.5"), 1n));
console.log(__num.eq(__ratFromDecimal("1.5"), __rat(3n, 2n)));
console.log(__num.le(2n, 2n));
console.log(__num.gt(2n, 3n));
console.log(__num.ge(3n, 2n));
console.log(__num.ne(1n, 2n));
"#,
    );
    assert_eq!(out, "true\ntrue\ntrue\nfalse\ntrue\ntrue\n");
}

#[test]
fn num_div_by_zero_throws_range_error() {
    let (_d, dist) = dist_dir();
    let out = run_snippet(
        &dist,
        r#"
for (const f of [() => __num.div(1n, 0n), () => __num.mod(1n, 0n)]) {
  try { f(); console.log("no-throw"); }
  catch (e) { console.log(e.constructor.name + ":" + e.message); }
}
"#,
    );
    assert_eq!(
        out,
        "RangeError:Division by zero\nRangeError:Division by zero\n"
    );
}

#[test]
fn tostr_renders_each_kind() {
    let (_d, dist) = dist_dir();
    let out = run_snippet(
        &dist,
        r#"
console.log(__toStr(42n));
console.log(__toStr(__rat(3n, 2n)));
console.log(__toStr(__rat(4n, 2n)));
console.log(__toStr("plain"));
console.log(__toStr(true));
console.log(__toStr(false));
console.log(__toStr(null));
console.log(__toStr(undefined));
"#,
    );
    assert_eq!(out, "42\n3/2\n2\nplain\ntrue\nfalse\nnull\nundefined\n");
}

#[test]
fn root_pure_string_and_number_helpers() {
    let (_d, dist) = dist_dir();
    let out = run_snippet(
        &dist,
        r#"
console.log(__root.strConcat("a", "b"));
console.log(String(__root.strLength("héllo")));
console.log(String(__root.strLength("😀")));
console.log(__root.strCharAt("abc", 1n));
console.log(__root.strCharAt("abc", 9n) === "" ? "empty" : "nonempty");
console.log(__root.strUpper("aBc"));
console.log(String(__root.absInt(-5n)));
console.log(String(__root.absInt(5n)));
console.log(String(__root.powNat(2n, 10n)));
console.log(String(__root.minNat(3n, 7n)));
console.log(String(__root.maxNat(3n, 7n)));
console.log(String(__root.hostDouble(21n)));
"#,
    );
    assert_eq!(out, "ab\n5\n2\nb\nempty\nABC\n5\n5\n1024\n3\n7\n42\n");
}

#[test]
fn root_json_helpers_swallow_parse_errors() {
    let (_d, dist) = dist_dir();
    let out = run_snippet(
        &dist,
        r#"
console.log(__root.jsonGet(`{"a": "x", "n": 3}`, "a"));
console.log(__root.jsonGet(`{"a": "x", "n": 3}`, "n"));
console.log(__root.jsonGet(`not json`, "a") === "" ? "empty" : "other");
console.log(__root.jsonAt(`["p", "q"]`, 1n));
console.log(__root.jsonAt(`[1, 2]`, 0n));
console.log(__root.jsonAt(`oops`, 0n) === "" ? "empty" : "other");
console.log(__root.jsonToStr("keep"));
"#,
    );
    assert_eq!(out, "x\n3\nempty\nq\n1\nempty\nkeep\n");
}

#[test]
fn root_json_get_missing_key_returns_undefined() {
    let (_d, dist) = dist_dir();
    let out = run_snippet(
        &dist,
        r#"
console.log(__root.jsonGet(`{"a": 1}`, "missing") === undefined ? "undef" : "other");
"#,
    );
    assert_eq!(out, "undef\n");
}

#[test]
fn io_pure_then_bind_map_and_run_order() {
    let (_d, dist) = dist_dir();
    let out = run_snippet(
        &dist,
        r#"
const log = [];
const a = __io.pure(2);
const b = __io.bind(a, (x) => { log.push("bind" + x); return __io.pure(x * 10); });
const c = __io.map(b, (x) => { log.push("map" + x); return x + 1; });
const d = __io.then(c, __io.pure(-1));
console.log(await __io.run(d));
console.log(log.join(","));
"#,
    );
    assert_eq!(out, "-1\nbind2,map20\n");
}

#[test]
fn io_print_action_logs_stringified_value() {
    let (_d, dist) = dist_dir();
    let out = run_snippet(
        &dist,
        r#"
await __io.run(__io.print(42n));
await __io.run(__io.print(__rat(1n, 2n)));
await __io.run(__io.print("text"));
"#,
    );
    assert_eq!(out, "42\n[object Object]\ntext\n");
}

#[test]
fn io_cancelled_bind_never_settles() {
    let (_d, dist) = dist_dir();
    let out = run_snippet(
        &dist,
        r#"
const pending = new Promise(() => {});
const action = __io.bind(__io.pure(1), () => pending);
action.cancel();
const winner = await Promise.race([
  action.run().then(() => "ran"),
  new Promise((r) => setTimeout(() => r("pending"), 50)),
]);
console.log(winner);
"#,
    );
    assert_eq!(out, "pending\n");
}

#[test]
fn root_read_file_missing_returns_empty_string() {
    let (_d, dist) = dist_dir();
    let out = run_snippet(
        &dist,
        r#"
console.log("[" + (await __io.run(__root.readFile("/nonexistent/x.txt"))) + "]");
"#,
    );
    assert_eq!(out, "[]\n");
}

#[test]
fn root_file_result_tags_shape() {
    let (_d, dir) = dist_dir();
    let parent = _d.path();
    let target = parent.join("payload.txt");
    let src = format!(
        r#"
await __io.run(__root.writeFileResult("{}", "data", "OkTag", "ErrTag")).then((r) => console.log(r.__tag + ":" + String(r.value)));
const ok = await __io.run(__root.readFileResult("{}", "OkTag", "ErrTag"));
console.log(ok.__tag + ":" + ok.value);
const bad = await __io.run(__root.readFileResult("/nonexistent/x.txt", "OkTag", "ErrTag"));
console.log(bad.__tag + ":" + bad.error.includes("ENOENT"));
const badw = await __io.run(__root.writeFileResult("/nonexistent-dir/x.txt", "d", "OkTag", "ErrTag"));
console.log(badw.__tag + ":" + badw.error.includes("ENOENT"));
"#,
        target.display(),
        target.display()
    );
    let out = run_snippet(&dir, &src);
    assert_eq!(out, "OkTag:null\nOkTag:data\nErrTag:true\nErrTag:true\n");
    assert_eq!(fs::read_to_string(&target).expect("written"), "data");
}

#[test]
fn root_readline_reads_stdin_lines() {
    let (_d, dist) = dist_dir();
    let script = dist.join("rl.mjs");
    fs::write(
        &script,
        r#"
import { __io, __root } from "./runtime.mjs";
console.log(await __io.run(__root.readLine()));
console.log(await __io.run(__root.readLine()));
console.log("[" + (await __io.run(__root.readLine())) + "]");
"#,
    )
    .expect("write");
    let mut child = Command::new("node")
        .arg(&script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    if let Some(mut handle) = child.stdin.take() {
        handle.write_all(b"one\ntwo\n").expect("stdin");
    }
    let output = child.wait_with_output().expect("wait");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "one\ntwo\n[]\n");
}

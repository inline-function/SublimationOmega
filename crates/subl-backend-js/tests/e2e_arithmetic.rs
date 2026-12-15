//! E2E tests: numeric/string/bool literals and operators through the full
//! subl-frontend -> subl-backend-js -> node pipeline (single-file programs).

use std::fs;
use std::io::Write as _;
use std::process::{Command, Stdio};

use subl_ir::Severity;

/// Compile `source` as a single-file program, emit JS, run with node,
/// return stdout. Panics with diagnostics/stderr on any failure.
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

/// Like run_source but also feeds `stdin` and returns (stdout, success, stderr).
fn run_source_stdin(source: &str, stdin: &str) -> (String, bool, String) {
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
    let mut child = Command::new("node")
        .arg(out.join("main.mjs"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .current_dir(&out)
        .spawn()
        .expect("spawn node");
    if let Some(mut s) = child.stdin.take() {
        s.write_all(stdin.as_bytes()).expect("write stdin");
    }
    let output = child.wait_with_output().expect("wait node");
    (
        String::from_utf8_lossy(&output.stdout).to_string(),
        output.status.success(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

#[test]
fn nat_arithmetic_basics() {
    let out = run_source(
        r#"fun main(): IO[Null] = do {
        print(toStr(7 + 8)); print(toStr(20 - 6)); print(toStr(6 * 7))
    }"#,
    );
    assert_eq!(out, "15\n14\n42\n");
}

#[test]
fn nat_subtraction_underflow_goes_negative() {
    let out = run_source(r#"fun main(): IO[Null] = print(toStr(3 - 10))"#);
    assert_eq!(out, "-7\n");
}

#[test]
fn int_annotated_division_truncates() {
    let out = run_source(
        r#"fun half(a: Int, b: Int): Int = a / b
fun main(): IO[Null] = do {
    print(toStr(half(7, 2))); print(toStr(half(0 - 7, 2))); print(toStr(half(7, 0 - 2))); print(toStr(half(6, 3)))
}"#,
    );
    assert_eq!(out, "3\n-3\n-3\n2\n");
}

#[test]
fn nat_context_division_truncates() {
    let out = run_source(
        r#"fun half(n: Nat): Nat = n / 2
fun main(): IO[Null] = do { print(toStr(half(7))); print(toStr(half(8))); print(toStr(half(0))) }"#,
    );
    assert_eq!(out, "3\n4\n0\n");
}

#[test]
fn default_division_is_rational() {
    let out = run_source(
        r#"fun main(): IO[Null] = do {
        print(toStr(7 / 2)); print(toStr(6 / 3)); print(toStr(1 / 3))
    }"#,
    );
    assert_eq!(out, "7/2\n2\n1/3\n");
}

#[test]
fn rat_literal_arithmetic_is_exact() {
    let out = run_source(
        r#"fun main(): IO[Null] = do {
        print(toStr(1.5 + 0.5)); print(toStr(0.1 + 0.2)); print(toStr(1.25 * 4)); print(toStr(3.0))
    }"#,
    );
    assert_eq!(out, "2\n3/10\n5\n3\n");
}

#[test]
fn rat_normalisation_and_sign() {
    let out = run_source(
        r#"fun main(): IO[Null] = do {
        print(toStr(2 / 4)); print(toStr((0 - 6) / 9)); print(toStr(0.5 - 1.5))
    }"#,
    );
    assert_eq!(out, "1/2\n-2/3\n-1\n");
}

#[test]
fn rat_division_by_zero_is_infinite_rat_not_error() {
    // __rat normalises n/0 to {n, 0} (gcd falls back to 1); pins current runtime.
    let out = run_source(
        r#"fun main(): IO[Null] = do {
        print(toStr(1.5 / 0)); print(toStr(0.0 / 0.0))
    }"#,
    );
    assert_eq!(out, "1/0\n0/0\n");
}

#[test]
fn int_division_by_zero_throws() {
    let (out, ok, err) = run_source_stdin(
        "fun f(a: Int, b: Int): Int = a / b\nfun main(): IO[Null] = print(toStr(f(1, 0)))\n",
        "",
    );
    assert!(!ok, "expected failure, stdout: {out}");
    assert!(err.contains("Division by zero"), "stderr: {err}");
}

#[test]
fn nat_typed_division_by_zero_throws() {
    let (out, ok, err) = run_source_stdin(
        "fun half(n: Nat): Nat = n / 0\nfun main(): IO[Null] = print(toStr(half(7)))\n",
        "",
    );
    assert!(!ok, "expected failure, stdout: {out}");
    assert!(err.contains("Division by zero"), "stderr: {err}");
}

#[test]
fn modulo_signs() {
    let f = |expr: &str| format!("fun main(): IO[Null] = print(toStr({expr}))\n");
    assert_eq!(run_source(&f("7 % 3")), "1\n");
    assert_eq!(run_source(&f("(0 - 7) % 3")), "-1\n");
    assert_eq!(run_source(&f("7 % (0 - 3)")), "1\n");
    assert_eq!(run_source(&f("(0 - 7) % (0 - 3)")), "-1\n");
}

#[test]
fn modulo_by_zero_throws() {
    let (out, ok, err) = run_source_stdin("fun main(): IO[Null] = print(toStr(5 % 0))\n", "");
    assert!(!ok, "expected failure, stdout: {out}");
    assert!(err.contains("Division by zero"), "stderr: {err}");
}

#[test]
fn operator_precedence_and_associativity() {
    let out = run_source(
        r#"fun main(): IO[Null] = do {
        print(toStr(1 + 2 * 3)); print(toStr((1 + 2) * 3)); print(toStr(10 - 2 - 3));
        print(toStr(2 * 3 + 4 * 5)); print(toStr(100 / 10 / 2)); print(toStr(0 - 2 * 3))
    }"#,
    );
    assert_eq!(out, "7\n9\n5\n26\n5\n-6\n");
}

#[test]
fn numeric_comparisons() {
    let out = run_source(
        r#"fun main(): IO[Null] = do {
        print(if (1 < 2) "lt" else "no"); print(if (2 <= 2) "le" else "no");
        print(if (3 > 2) "gt" else "no"); print(if (3 >= 4) "ge" else "ng");
        print(if (1 == 1) "eq" else "ne"); print(if (1 != 1) "ne" else "eq2");
        print(if (1.5 > 1) "rgt" else "n"); print(if (2 / 3 > 1 / 2) "rgt2" else "n")
    }"#,
    );
    assert_eq!(out, "lt\nle\ngt\nng\neq\neq2\nrgt\nrgt2\n");
}

#[test]
fn cross_type_numeric_equality() {
    let out = run_source(
        r#"fun main(): IO[Null] = do {
        print(if (1.5 == 3 / 2) "eq" else "ne");
        print(if (1 == 1.0) "eq2" else "ne");
        print(if (0.1 + 0.2 == 0.3) "eq3" else "ne");
        print(if (2 == 2) "eq4" else "ne")
    }"#,
    );
    assert_eq!(out, "eq\neq2\neq3\neq4\n");
}

#[test]
fn unary_minus_and_not() {
    let out = run_source(
        r#"fun neg(n: Int): Int = -n
fun main(): IO[Null] = do {
        print(toStr(neg(5))); print(toStr(neg(0 - 5))); print(toStr(-(1.5)));
        print(if (!True) "t" else "f"); print(if (!False) "t2" else "f2"); print(toStr(- -3))
    }"#,
    );
    assert_eq!(out, "-5\n5\n-3/2\nf\nt2\n3\n");
}

#[test]
fn bool_logic_truth_table() {
    let out = run_source(
        r#"fun main(): IO[Null] = do {
        print(if (True && True) "1" else "0"); print(if (True && False) "1" else "0");
        print(if (False || True) "1" else "0"); print(if (False || False) "1" else "0");
        print(if (True || False && False) "p" else "q")
    }"#,
    );
    assert_eq!(out, "1\n0\n1\n0\np\n");
}

#[test]
fn short_circuit_skips_diverging_operand() {
    // (1/0 == 1) would throw RangeError if evaluated.
    let out = run_source(
        r#"fun main(): IO[Null] = do {
        print(if (False && (1 / 0 == 1)) "t" else "f");
        print(if (True || (1 / 0 == 1)) "t2" else "f2")
    }"#,
    );
    assert_eq!(out, "f\nt2\n");
}

#[test]
fn string_literals_and_escapes() {
    let out = run_source(
        "fun main(): IO[Null] = do { print(\"tab\\there\"); print(\"quote\\\"x\"); print(\"\") }",
    );
    assert_eq!(out, "tab\there\nquote\"x\n\n");
}

#[test]
fn string_equality() {
    let out = run_source(
        r#"fun main(): IO[Null] = do {
        print(if ("abc" == "abc") "eq" else "ne");
        print(if ("abc" != "abd") "ne2" else "eq2");
        print(if ("" == "") "empty" else "no")
    }"#,
    );
    assert_eq!(out, "eq\nne2\nempty\n");
}

#[test]
fn unicode_string_printing() {
    let out = run_source("fun main(): IO[Null] = do { print(\"中文 ✓\") }");
    assert_eq!(out, "中文 ✓\n");
}

#[test]
fn big_multiplication_beyond_f64_exact() {
    // 999999999^2 < 2^63 and exact in BigInt.
    let out = run_source(r#"fun main(): IO[Null] = print(toStr(999999999 * 999999999))"#);
    assert_eq!(out, "999999998000000001\n");
}

#[test]
fn u64_literal_above_2pow53_loses_precision() {
    // Pins current behaviour: Nat literals are u64 in the lexer, but the
    // emit path rounds through JS Number, so 2^53+1 prints as 2^53.
    let out = run_source(r#"fun main(): IO[Null] = print(toStr(9007199254740993))"#);
    assert_eq!(out, "9007199254740992\n");
}

#[test]
fn tostr_of_each_scalar_kind() {
    let out = run_source(
        r#"fun main(): IO[Null] = do {
        print(toStr(42)); print(toStr(True)); print(toStr(False)); print(toStr(Null));
        print(toStr("plain")); print(toStr(2.5))
    }"#,
    );
    assert_eq!(out, "42\ntrue\nfalse\nnull\nplain\n5/2\n");
}

#[test]
fn null_equality_if_and_else() {
    let out = run_source(
        r#"fun nothing(): Null = Null
fun main(): IO[Null] = do {
        print(if (nothing() == Null) "null" else "not");
        print(if (nothing() != Null) "notnull" else "isnull")
    }"#,
    );
    assert_eq!(out, "null\nisnull\n");
}

#[test]
fn nested_arithmetic_expression() {
    let out =
        run_source(r#"fun main(): IO[Null] = print(toStr(((1 + 2) * (3 + 4)) - (20 / (2 + 3))))"#);
    // (3*7) - (20/5 rat = 4) = 17
    assert_eq!(out, "17\n");
}

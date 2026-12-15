//! E2E tests: multi-module projects via `.settings` mounts (no stdlib).

use std::fs;
use std::path::Path;
use std::process::Command;

use subl_ir::Severity;

/// Write a project (settings + files), compile, emit, run node; return stdout.
fn run_project(settings: &str, files: &[(&str, &str)]) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    fs::write(root.join(".settings"), settings).expect("settings");
    for (rel, contents) in files {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("mkdir");
        }
        fs::write(&path, contents).expect("write source");
    }
    run_dir(root)
}

fn run_dir(root: &Path) -> String {
    let ir = subl_frontend::compile_project(root).expect("frontend compile");
    let errors: Vec<_> = ir
        .diags
        .iter()
        .filter(|d| matches!(d.severity, Severity::Error))
        .collect();
    assert!(errors.is_empty(), "unexpected diagnostics: {errors:?}");
    let out = root.join("dist");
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

#[test]
fn mounted_module_files_merge_into_one_js_program() {
    let out = run_project(
        "mount tool\n",
        &[
            (
                "main.subl",
                "fun main(): IO[Null] = print(toStr(tool::six(2)))",
            ),
            (
                "tool/math.subl",
                "fun triple(n: Nat): Nat = n * 3\n\nfun six(n: Nat): Nat = triple(n * 2)",
            ),
        ],
    );
    assert_eq!(out, "12\n");
}

#[test]
fn nested_submodule_qualified_names() {
    let out = run_project("mount tool\n", &[
        ("main.subl", "fun main(): IO[Null] = do {\n    print(toStr(tool::base(2)))\n    print(toStr(tool::deep::triple(3)))\n    print(tool::deep::describe(2))\n    var f = tool::base\n    print(toStr(f(4)))\n}"),
        ("tool/util.subl", "fun base(x: Nat): Nat = x + 1"),
        ("tool/deep/util.subl", "fun triple(x: Nat): Nat = x * 3\n\nfun describe(x: Nat): Str = toStr(tool::base(x) + triple(x))"),
    ]);
    assert_eq!(out, "3\n9\n9\n5\n");
}

#[test]
fn cross_module_struct_and_generic_function() {
    let out = run_project("mount tool\n", &[
        ("main.subl", "fun main(): IO[Null] = do {\n    var p = tool::Point(3, 4)\n    print(toStr(tool::area(p)))\n    print(toStr(tool::sumAll(10)))\n}"),
        ("tool/geo.subl", "struct Point(x: Nat, y: Nat)\n\nfun area(p: Point): Nat = p.x * p.y\n\nfun sumAll(n: Nat): Nat = if (n == 0) 0 else n + sumAll(n - 1)"),
    ]);
    assert_eq!(out, "12\n55\n");
}

#[test]
fn cross_module_trait_witness() {
    let out = run_project("mount tool\n", &[
        ("main.subl", "trait Show { fun show(): Str }\n\nfun main(): IO[Null] = do {\n    var u = tool::User(\"amy\")\n    print(tool::render(u))\n}"),
        ("tool/show.subl", "struct User(name: Str)\n\nfun User.show(): Str = self.name\n\nfun render[T: Show](x: T): Str = x.show()"),
    ]);
    assert_eq!(out, "amy\n");
}

#[test]
fn nested_settings_mount_chain() {
    let out = run_project("mount app\n", &[
        ("main.subl", "fun main(): IO[Null] = do {\n    print(toStr(app::base(1)))\n    print(toStr(app::core::value()))\n    print(toStr(app::core::deep::inc(4)))\n    print(toStr(app::core::deep::leaf::twice(6)))\n}"),
        ("app/base.subl", "fun base(x: Nat): Nat = x * 10"),
        ("app/core/.settings", "mount deep ./nested"),
        ("app/core/nested/.settings", "mount leaf ./sub"),
        ("app/core/core.subl", "fun value(): Nat = app::base(1)"),
        ("app/.settings", "mount core\n"),
        ("app/core/nested/ops.subl", "fun inc(x: Nat): Nat = x + 1"),
        ("app/core/nested/sub/leaf.subl", "fun twice(x: Nat): Nat = x + x"),
    ]);
    // Nested `.settings` mounts attach app/core/nested as app::core::nested,
    // so its subdirectory `sub` is app::core::nested::sub (nested-settings case).
    assert_eq!(out, "10\n10\n5\n12\n");
}

#[test]
fn project_without_main_is_emit_only() {
    // A library project (no entry) still emits runnable-shaped JS but has no
    // top-level run line; node exits 0 printing nothing.
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    fs::create_dir_all(root.join("tool")).expect("mkdir");
    fs::write(root.join(".settings"), "mount tool\n").expect("settings");
    fs::write(
        root.join("tool/only.subl"),
        "fun double(n: Nat): Nat = n * 2\n",
    )
    .expect("source");
    let ir = subl_frontend::compile_project(root).expect("frontend compile");
    let out = root.join("dist");
    subl_backend_js::emit(&ir, &out).expect("emit js");
    let main = fs::read_to_string(out.join("main.mjs")).expect("main.mjs");
    assert!(
        main.contains("function tool_double"),
        "expected mangled lib fn:\n{main}"
    );
    assert!(
        !main.contains("await __io.run"),
        "library project must not run main:\n{main}"
    );
    let output = Command::new("node")
        .arg(out.join("main.mjs"))
        .output()
        .expect("run node");
    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
}

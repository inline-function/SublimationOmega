//! Module resolution and `.settings` mounts: temp project directories with
//! `mount` directives, nested modules, module-local type namespaces, root trust
//! and project-level errors.

use std::path::Path;

use subl_ir::{IrFile, Severity};
use tempfile::TempDir;

fn write(dir: &Path, relative: &str, text: &str) {
    let path = dir.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create parent dir");
    }
    std::fs::write(path, text).expect("write file");
}

fn project(settings: &str, files: &[(&str, &str)]) -> TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    if !settings.is_empty() {
        write(dir.path(), ".settings", settings);
    }
    for (relative, text) in files {
        write(dir.path(), relative, text);
    }
    dir
}

fn compile(dir: &Path) -> IrFile {
    subl_frontend::compile_project(dir).expect("compile project")
}

fn codes(ir: &IrFile) -> Vec<String> {
    ir.diags
        .iter()
        .filter(|diag| matches!(diag.severity, Severity::Error))
        .map(|diag| diag.code.clone())
        .collect()
}

fn ok(dir: &Path) {
    let errors = codes(&compile(dir));
    assert!(errors.is_empty(), "expected no errors, got {errors:?}");
}

#[test]
fn mount_makes_a_module_visible() {
    let dir = project(
        "mount tool\n",
        &[
            ("main.subl", "fun main(): IO[Null] = print(toStr(tool::six(2)))\n"),
            ("tool/math.subl", "fun triple(n: Nat): Nat = n * 3\n\nfun six(n: Nat): Nat = triple(n * 2)\n"),
        ],
    );
    ok(dir.path());
}

#[test]
fn nested_modules_resolve_with_double_colon() {
    let dir = project(
        "mount tool\n",
        &[
            (
                "main.subl",
                "fun main(): IO[Null] = do {\n  print(toStr(tool::base(2)))\n  print(toStr(tool::deep::triple(3)))\n}\n",
            ),
            ("tool/util.subl", "fun base(x: Nat): Nat = x + 1\n"),
            ("tool/deep/util.subl", "fun triple(x: Nat): Nat = x * 3\n"),
        ],
    );
    ok(dir.path());
}

#[test]
fn unmounted_module_is_unknown() {
    let dir = project(
        "mount tool\n",
        &[
            ("main.subl", "fun main(): IO[Null] = print(toStr(other::six(2)))\n"),
            ("tool/math.subl", "fun six(n: Nat): Nat = n * 6\n"),
        ],
    );
    let errors = codes(&compile(dir.path()));
    assert!(
        errors.iter().any(|code| code == "E-NAME-UNKNOWN"),
        "{errors:?}"
    );
}

#[test]
fn nested_settings_mount_chain() {
    let dir = project(
        "mount app\n",
        &[
            (
                "main.subl",
                "fun main(): IO[Null] = do {\n  print(toStr(app::base(1)))\n  print(toStr(app::core::value()))\n}\n",
            ),
            ("app/.settings", "mount core\n"),
            ("app/base.subl", "fun base(x: Nat): Nat = x * 10\n"),
            ("app/core/core.subl", "fun value(): Nat = app::base(1)\n"),
        ],
    );
    ok(dir.path());
}

#[test]
fn relative_mount_path_resolves_against_the_settings_dir() {
    let dir = project(
        "mount tool ./sub\n",
        &[
            ("main.subl", "fun main(): IO[Null] = print(toStr(tool::seven(2)))\n"),
            ("sub/impl.subl", "fun seven(x: Nat): Nat = x + 5\n"),
        ],
    );
    ok(dir.path());
}

#[test]
fn settings_comments_and_blank_lines_are_ignored() {
    let dir = project(
        "// a comment\n\nmount tool\n// trailing\n",
        &[
            ("main.subl", "fun main(): IO[Null] = print(toStr(tool::one()))\n"),
            ("tool/f.subl", "fun one(): Nat = 1\n"),
        ],
    );
    ok(dir.path());
}

#[test]
fn module_type_namespaces_are_distinct() {
    let dir = project(
        "// Force project mode so root subdirectories become modules.\n",
        &[
            (
                "main.subl",
                "fun main(): IO[Null] = do {\n  var au: a::User = a::make()\n  var bu: b::User = b::make()\n  print(a::label(au))\n  print(b::label(bu))\n  print(toStr(b::ageOf(bu)))\n}\n",
            ),
            (
                "a/user.subl",
                "struct User(name: Str)\n\nfun make(): User = User(\"a\")\n\nfun label(u: User): Str = u.name\n",
            ),
            (
                "b/user.subl",
                "struct User(name: Str, age: Nat)\n\nfun make(): User = User(\"b\", 2)\n\nfun label(u: User): Str = u.name\n\nfun ageOf(u: User): Nat = u.age\n",
            ),
        ],
    );
    ok(dir.path());
}

#[test]
fn duplicate_type_in_one_module_is_rejected() {
    let dir = project(
        "",
        &[
            ("main.subl", "struct User(name: Str)\nstruct User(age: Nat)\n\nfun main(): IO[Null] = print(\"x\")\n"),
        ],
    );
    let errors = codes(&compile(dir.path()));
    assert!(
        errors.iter().any(|code| code == "E-DUPLICATE-DEF"),
        "{errors:?}"
    );
}

#[test]
fn root_function_outside_trusted_module_is_rejected() {
    let dir = project(
        "",
        &[
            ("main.subl", "@root fun bad(): Nat\n\nfun main(): IO[Null] = print(toStr(bad()))\n"),
        ],
    );
    let errors = codes(&compile(dir.path()));
    assert!(
        errors.iter().any(|code| code == "E-ROOT-NOT-TRUSTED"),
        "{errors:?}"
    );
}

#[test]
fn root_function_inside_a_mounted_stdlib_module_is_trusted() {
    let dir = project(
        "mount stdlib\n",
        &[
            ("main.subl", "fun main(): IO[Null] = print(toStr(stdlib::hostDouble(4)))\n"),
            ("stdlib/core.subl", "@root fun hostDouble(x: Nat): Nat\n"),
        ],
    );
    ok(dir.path());
}

#[test]
fn missing_mount_target_is_a_project_error() {
    let dir = project(
        "mount tool ./missing\n",
        &[("main.subl", "fun main(): IO[Null] = print(\"x\")\n")],
    );
    let error = subl_frontend::compile_project(dir.path()).expect_err("missing mount must fail");
    let text = format!("{error:#}");
    assert!(text.contains("missing"), "{text}");
}

#[test]
fn empty_project_is_an_error() {
    let dir = project("", &[]);
    let error = subl_frontend::compile_project(dir.path()).expect_err("empty project must fail");
    let text = format!("{error:#}");
    assert!(text.contains(".subl"), "{text}");
}

#[test]
fn files_in_the_same_module_share_a_namespace() {
    let dir = project(
        "mount tool\n",
        &[
            ("main.subl", "fun main(): IO[Null] = print(toStr(tool::combined(2)))\n"),
            ("tool/a.subl", "fun double(x: Nat): Nat = x * 2\n"),
            ("tool/b.subl", "fun combined(x: Nat): Nat = double(x) + 1\n"),
        ],
    );
    ok(dir.path());
}

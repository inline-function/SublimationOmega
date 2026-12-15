//! Integration tests for the `subl` build tool and package manager.
//!
//! The end-to-end tests run the real `subl` binary against temporary
//! projects and a temporary local registry (`SUBL_HOME` overridden per
//! process), so they exercise the same code path a user does.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use subl_cli::lock::{from_graph, parse, render, RootInfo};
use subl_cli::manifest::{parse as parse_manifest, Dependency};
use subl_cli::registry::Registry;
use subl_cli::resolve::{resolve, Candidate, Requirement, RequirementKind, Version};

fn bin() -> PathBuf {
    // target/debug/subl next to the test binary's directory.
    let mut path = std::env::current_exe().expect("test exe");
    path.pop(); // deps/
    path.pop(); // debug/
    path.push("subl");
    path
}

fn run_subl(home: &Path, dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(bin())
        .args(args)
        .current_dir(dir)
        .env("SUBL_HOME", home)
        .output()
        .expect("failed to run subl")
}

fn assert_ok(output: &std::process::Output, what: &str) {
    assert!(
        output.status.success(),
        "{what} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

// ---------------------------------------------------------------------------
// Manifest parsing
// ---------------------------------------------------------------------------

#[test]
fn manifest_parses_valid_toml_subset() {
    let text = r#"
# comment
[package]
name = "consumer"
version = "0.1.0"
edition = "2021"
description = "a consumer"

[dependencies]
mylib = "1.0"
other = { path = "../other" }

[scripts]
greet = "subl run"

[build]
backend = "js"
entry = "main.subl"
"#;
    let manifest = parse_manifest(text).expect("valid manifest");
    assert_eq!(manifest.package.name, "consumer");
    assert_eq!(
        manifest.dependencies["mylib"],
        Dependency::Version("1.0".into())
    );
    assert_eq!(
        manifest.dependencies["other"],
        Dependency::Path("../other".into())
    );
    assert_eq!(manifest.scripts["greet"], "subl run");
    assert_eq!(manifest.build_backend.as_deref(), Some("js"));
}

#[test]
fn manifest_rejects_invalid_input() {
    // Missing [package] name.
    assert!(parse_manifest("[package]\nversion = \"0.1.0\"\n").is_err());
    // Invalid version requirement.
    assert!(
        parse_manifest("[package]\nname = \"x\"\n[dependencies]\na = \"not a version\"\n").is_err()
    );
    // Unknown table.
    assert!(parse_manifest("[package]\nname = \"x\"\n[nope]\na = 1\n").is_err());
    // Unterminated string.
    assert!(parse_manifest("[package]\nname = \"x\n").is_err());
    // Unknown backend.
    assert!(parse_manifest("[package]\nname = \"x\"\n[build]\nbackend = \"wasm\"\n").is_err());
}

// ---------------------------------------------------------------------------
// Lockfile
// ---------------------------------------------------------------------------

#[test]
fn lockfile_round_trips() {
    let mut graph = subl_cli::resolve::ResolvedGraph::default();
    graph.root_dependencies = vec!["mylib".into()];
    graph.packages.insert(
        "mylib".into(),
        subl_cli::resolve::Resolved {
            name: "mylib".into(),
            version: Version::new(1, 2, 3),
            path: PathBuf::from("/tmp/registry/mylib/1.2.3"),
            dependencies: vec!["dep".into()],
            hash: "abc123".into(),
        },
    );
    let lock = from_graph(
        graph,
        RootInfo {
            name: "root".into(),
            version: "0.1.0".into(),
        },
    );
    let text = render(&lock);
    let back = parse(&text).expect("round trip");
    assert_eq!(back.root, lock.root);
    assert_eq!(back.graph.packages["mylib"].version, Version::new(1, 2, 3));
    assert_eq!(back.graph.packages["mylib"].hash, "abc123");
    assert_eq!(
        back.graph.packages["mylib"].dependencies,
        vec!["dep".to_string()]
    );
}

#[test]
fn lockfile_rejects_corruption() {
    assert!(parse("[[package]]\nname = x\nversion = nonsense\n").is_err());
    assert!(parse("stray = 1\n").is_err());
}

// ---------------------------------------------------------------------------
// Resolution
// ---------------------------------------------------------------------------

#[test]
fn version_conflict_is_reported() {
    let root = vec![
        (
            "a".to_string(),
            RequirementKind::Version(Requirement::parse("^1.0").unwrap()),
        ),
        (
            "b".to_string(),
            RequirementKind::Version(Requirement::parse("^1.0").unwrap()),
        ),
    ];
    let mut available = |name: &str| -> Vec<Candidate> {
        match name {
            "a" => vec![Candidate {
                name: "a".into(),
                version: Version::new(1, 0, 0),
                path: "a".into(),
                dependencies: vec![(
                    "shared".into(),
                    RequirementKind::Version(Requirement::parse("^1.0").unwrap()),
                )],
            }],
            "b" => vec![Candidate {
                name: "b".into(),
                version: Version::new(1, 0, 0),
                path: "b".into(),
                dependencies: vec![(
                    "shared".into(),
                    RequirementKind::Version(Requirement::parse("^2.0").unwrap()),
                )],
            }],
            "shared" => vec![
                Candidate {
                    name: "shared".into(),
                    version: Version::new(1, 5, 0),
                    path: "shared-1".into(),
                    dependencies: vec![],
                },
                Candidate {
                    name: "shared".into(),
                    version: Version::new(2, 1, 0),
                    path: "shared-2".into(),
                    dependencies: vec![],
                },
            ],
            _ => vec![],
        }
    };
    let err = resolve(&root, &mut available).unwrap_err();
    assert!(
        format!("{err:#}").contains("version conflict"),
        "got: {err:#}"
    );
}

#[test]
fn path_dependency_resolves_to_its_directory() {
    let dir = tempfile::tempdir().unwrap();
    let dep = dir.path().join("dep");
    fs::create_dir_all(&dep).unwrap();
    fs::write(
        dep.join("Subl.toml"),
        "[package]\nname = \"dep\"\nversion = \"0.2.0\"\n",
    )
    .unwrap();
    let dep = dep.canonicalize().unwrap();

    let root = vec![("dep".to_string(), RequirementKind::Path(dep.clone()))];
    let mut available = |name: &str| -> Vec<Candidate> {
        if name == "dep" {
            vec![Candidate {
                name: "dep".into(),
                version: Version::new(0, 2, 0),
                path: dep.clone(),
                dependencies: vec![],
            }]
        } else {
            vec![]
        }
    };
    let graph = resolve(&root, &mut available).unwrap();
    assert_eq!(graph.packages["dep"].path, dep);
    assert_eq!(graph.packages["dep"].version, Version::new(0, 2, 0));
}

// ---------------------------------------------------------------------------
// End-to-end: init, build, run, test against a local registry
// ---------------------------------------------------------------------------

/// Create a library package in the registry at `home/registry/mylib/1.0.0`.
fn publish_mylib(home: &Path) {
    let pkg = home.join("registry").join("mylib").join("1.0.0");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(
        pkg.join("Subl.toml"),
        "[package]\nname = \"mylib\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    // The package mounts the workspace stdlib so it can use `strConcat`.
    let stdlib = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("stdlib")
        .canonicalize()
        .expect("workspace stdlib");
    fs::write(
        pkg.join(".settings"),
        format!("mount stdlib {}\n", stdlib.display()),
    )
    .unwrap();
    fs::write(
        pkg.join("lib.subl"),
        "fun greet(name: Str): Str = strConcat(\"hi \", name)\n",
    )
    .unwrap();
}

#[test]
fn end_to_end_init_build_run_test() {
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    publish_mylib(home.path());

    // subl init demo
    let out = run_subl(home.path(), work.path(), &["init", "demo"]);
    assert_ok(&out, "subl init");
    let project = work.path().join("demo");
    assert!(project.join("Subl.toml").exists());
    assert!(project.join("main.subl").exists());
    assert!(project.join("tests").is_dir());

    // Replace the manifest with one depending on mylib.
    fs::write(
        project.join("Subl.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[dependencies]\nmylib = \"^1.0\"\n\n[build]\nbackend = \"js\"\n",
    )
    .unwrap();
    fs::write(
        project.join("main.subl"),
        "fun main(): IO[Null] = print(mylib::greet(\"subl\"))\n",
    )
    .unwrap();

    // subl build --backend js
    let out = run_subl(home.path(), &project, &["build", "--backend", "js"]);
    assert_ok(&out, "subl build");
    assert!(project.join("target/js/main.mjs").exists());
    assert!(project.join("target/js/runtime.mjs").exists());
    assert!(project.join("Subl.lock").exists());

    // subl run captures the program's stdout.
    let out = run_subl(home.path(), &project, &["run"]);
    assert_ok(&out, "subl run");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("hi subl"), "stdout was: {stdout}");

    // subl tree lists the resolved dependency.
    let out = run_subl(home.path(), &project, &["tree"]);
    assert_ok(&out, "subl tree");
    assert!(String::from_utf8_lossy(&out.stdout).contains("mylib v1.0.0"));

    // subl test (tests/smoke.subl from init mounts the package itself).
    let out = run_subl(home.path(), &project, &["test"]);
    assert_ok(&out, "subl test");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("test ok"), "stdout was: {stdout}");
    assert!(
        stdout.contains("1 passed, 0 failed"),
        "stdout was: {stdout}"
    );
}

#[test]
fn locked_build_fails_without_lockfile() {
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    let out = run_subl(home.path(), work.path(), &["init", "demo"]);
    assert_ok(&out, "subl init");
    let project = work.path().join("demo");
    let out = run_subl(home.path(), &project, &["build", "--locked"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--locked"));
}

#[test]
fn registry_hash_changes_are_detected_by_lock_verification() {
    let home = tempfile::tempdir().unwrap();
    publish_mylib(home.path());
    let registry = Registry::open_at(&home.path().join("registry")).unwrap();
    let req = Requirement::parse("^1.0").unwrap();
    let pkg = registry
        .find("mylib", &req)
        .expect("mylib 1.0.0 in registry");
    let hash = subl_cli::registry::package_hash(&pkg.path).unwrap();

    let mut graph = subl_cli::resolve::ResolvedGraph::default();
    graph.packages.insert(
        "mylib".into(),
        subl_cli::resolve::Resolved {
            name: "mylib".into(),
            version: pkg.version,
            path: pkg.path.clone(),
            dependencies: vec![],
            hash,
        },
    );
    let lock = from_graph(graph, RootInfo::default());
    assert!(lock.verify_hashes().unwrap().is_empty());

    fs::write(
        pkg.path.join("lib.subl"),
        "fun greet(name: Str): Str = name\n",
    )
    .unwrap();
    assert_eq!(lock.verify_hashes().unwrap().len(), 1);
}

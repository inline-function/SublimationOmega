//! Building and running a project.
//!
//! The build has three stages, mirroring the frontend pipeline:
//!
//! 1. **Resolve** the dependency graph from `Subl.toml` + the registry.
//! 2. **Prepare sources**: if the project has dependencies, mount each one as
//!    a module by writing a merged `.settings` into a temporary copy of the
//!    project under `target/.subl/project/`. With no dependencies the project
//!    root is compiled directly.
//! 3. **Compile** with `subl_frontend::project::compile_project`, write the
//!    `.sir` into `target/<backend>/`, then drive the backend:
//!    JS emission (`main.mjs` + `runtime.mjs`) or LLVM (IR / object / exe).
//!
//! Mounts are merged rather than the user's `.settings` being edited in
//! place: relative mount paths are rewritten to absolute paths so they keep
//! pointing at the same directories from the temporary location.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};
use subl_ir::{IrFile, Severity, Span};

use crate::lock::{Lock, RootInfo};
use crate::manifest::{Dependency, Manifest};
use crate::registry::{path_hash, Registry};
use crate::resolve::{resolve, Candidate, Requirement, RequirementKind, ResolvedGraph};

/// Which backend to build with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Js,
    Llvm,
}

impl Backend {
    pub fn parse(text: &str) -> Result<Backend> {
        match text {
            "js" => Ok(Backend::Js),
            "llvm" => Ok(Backend::Llvm),
            other => bail!("unknown backend `{other}` (expected `js` or `llvm`)"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Backend::Js => "js",
            Backend::Llvm => "llvm",
        }
    }
}

/// Options for [`build_project`].
#[derive(Debug, Clone)]
pub struct BuildOptions {
    pub backend: Backend,
    /// Release mode: LLVM additionally emits an object file and bitcode.
    pub release: bool,
    /// Refuse to update `Subl.lock`; fail if it is missing or stale.
    pub locked: bool,
    /// Print progress lines.
    pub verbose: bool,
}

impl Default for BuildOptions {
    fn default() -> Self {
        BuildOptions {
            backend: Backend::Js,
            release: false,
            locked: false,
            verbose: false,
        }
    }
}

/// Result of a successful build.
#[derive(Debug, Clone)]
pub struct BuildOutcome {
    pub backend: Backend,
    pub out_dir: PathBuf,
    pub sir_path: PathBuf,
    /// Native executable for the LLVM backend, when one was linked.
    pub exe_path: Option<PathBuf>,
}

/// Resolve the dependency graph for `manifest`.
pub fn resolve_graph(
    root: &Path,
    manifest: &Manifest,
    registry: &Registry,
) -> Result<ResolvedGraph> {
    let mut path_roots: BTreeMap<String, PathBuf> = BTreeMap::new();
    for (name, dep) in &manifest.dependencies {
        if let Dependency::Path(path) = dep {
            path_roots.insert(name.clone(), normalize(&root.join(path)));
        }
    }

    let mut extra: BTreeMap<String, Vec<Candidate>> = BTreeMap::new();
    load_path_roots(&mut path_roots, &mut extra)?;

    let root_deps: Vec<(String, RequirementKind)> = manifest
        .dependencies
        .iter()
        .map(|(name, dep)| {
            let kind = match dep {
                Dependency::Version(text) => RequirementKind::Version(
                    Requirement::parse(text).expect("validated when the manifest was parsed"),
                ),
                Dependency::Path(path) => RequirementKind::Path(normalize(&root.join(path))),
            };
            (name.clone(), kind)
        })
        .collect();

    let mut available = |name: &str| -> Vec<Candidate> {
        let mut out = registry.candidates(name);
        if let Some(more) = extra.get(name) {
            out.extend(more.clone());
        }
        out
    };
    let mut graph = resolve(&root_deps, &mut available)?;

    for pkg in graph.packages.values_mut() {
        pkg.hash = path_hash(&pkg.path).with_context(|| {
            format!(
                "cannot hash package `{}` at {}",
                pkg.name,
                pkg.path.display()
            )
        })?;
    }
    Ok(graph)
}

/// Recursively load candidates for path-rooted packages.
fn load_path_roots(
    path_roots: &mut BTreeMap<String, PathBuf>,
    extra: &mut BTreeMap<String, Vec<Candidate>>,
) -> Result<()> {
    loop {
        let next = path_roots
            .iter()
            .find(|(name, _)| !extra.contains_key(*name))
            .map(|(name, path)| (name.clone(), path.clone()));
        let Some((name, path)) = next else {
            return Ok(());
        };
        let candidate = path_candidate(&name, &path, path_roots)?;
        extra.entry(name).or_default().push(candidate);
    }
}

fn path_candidate(
    name: &str,
    path: &Path,
    path_roots: &mut BTreeMap<String, PathBuf>,
) -> Result<Candidate> {
    let manifest_path = if path.is_dir() {
        path.join(crate::MANIFEST_NAME)
    } else {
        path.to_path_buf()
    };
    let base = if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent().unwrap_or(Path::new(".")).to_path_buf()
    };
    if !manifest_path.exists() {
        // A bare source directory without a manifest: version 0.0.0, no deps.
        return Ok(Candidate {
            name: name.to_string(),
            version: crate::resolve::Version::new(0, 0, 0),
            path: path.to_path_buf(),
            dependencies: Vec::new(),
        });
    }
    let manifest = Manifest::load(&base)?;
    let version = manifest
        .version()
        .map(crate::resolve::Version::parse)
        .transpose()?
        .unwrap_or(crate::resolve::Version::new(0, 0, 0));
    let mut dependencies = Vec::new();
    for (dep, entry) in &manifest.dependencies {
        match entry {
            Dependency::Version(text) => dependencies.push((
                dep.clone(),
                RequirementKind::Version(Requirement::parse(text)?),
            )),
            Dependency::Path(rel) => {
                let resolved = normalize(&base.join(rel));
                path_roots.insert(dep.clone(), resolved.clone());
                dependencies.push((dep.clone(), RequirementKind::Path(resolved)));
            }
        }
    }
    Ok(Candidate {
        name: name.to_string(),
        version,
        path: path.to_path_buf(),
        dependencies,
    })
}

/// Lexically normalise a path (no filesystem access).
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// A project root prepared for compilation.
pub struct Prepared {
    pub dir: PathBuf,
    pub temporary: bool,
}

/// Prepare the compile root, mounting dependencies when there are any.
pub fn prepare(root: &Path, graph: &ResolvedGraph) -> Result<Prepared> {
    // `tests/` is never part of the build: its files each declare their own
    // `main`, which would collide with the program's entry point.
    let has_tests = root.join("tests").is_dir();
    if graph.packages.is_empty() && !has_tests && !root.join(".settings").exists() {
        return Ok(Prepared {
            dir: root.to_path_buf(),
            temporary: false,
        });
    }

    let work = root.join("target").join(".subl").join("project");
    if work.exists() {
        fs::remove_dir_all(&work).with_context(|| format!("cannot clean {}", work.display()))?;
    }
    copy_tree_excluding(root, &work, &["tests"])?;

    // Merge the project's own .settings lines (relative mounts made absolute)
    // with one mount per resolved dependency.
    let mut settings = String::new();
    let own = root.join(".settings");
    if own.exists() {
        let text = fs::read_to_string(&own)?;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with("//") {
                settings.push_str(line);
                settings.push('\n');
                continue;
            }
            let mut parts = trimmed.split_whitespace();
            if parts.next() == Some("mount") {
                if let Some(name) = parts.next() {
                    let target = match parts.next() {
                        Some(path) => normalize(&root.join(path)),
                        None => normalize(&root.join(name)),
                    };
                    settings.push_str(&format!("mount {name} {}\n", target.display()));
                    continue;
                }
            }
            settings.push_str(trimmed);
            settings.push('\n');
        }
    }
    // Hoist a dependency's own mounts to the root namespace: mounts are
    // resolved relative to the module that declares them, so a package's
    // `mount stdlib ...` would otherwise become `<pkg>.stdlib`. Hoisted
    // mounts are written first so the root-level mount is the one that wins
    // the canonical-path dedupe (this is what keeps `stdlib` trusted).
    let mut mounted: BTreeMap<String, PathBuf> = BTreeMap::new();
    for pkg in graph.packages.values() {
        for (name, target) in read_mounts(&pkg.path)? {
            if mounted.contains_key(&name) {
                continue;
            }
            settings.push_str(&format!("mount {name} {}\n", target.display()));
            mounted.insert(name, target);
        }
    }
    for pkg in graph.packages.values() {
        if mounted.contains_key(&pkg.name) {
            continue;
        }
        settings.push_str(&format!("mount {} {}\n", pkg.name, pkg.path.display()));
        mounted.insert(pkg.name.clone(), pkg.path.clone());
    }
    fs::write(work.join(".settings"), settings)?;

    Ok(Prepared {
        dir: work,
        temporary: true,
    })
}

/// Read `mount <name> [<path>]` lines from `dir/.settings`, resolving
/// relative targets against `dir`.
fn read_mounts(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    let path = dir.join(".settings");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(&path)?;
    let mut mounts = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        if parts.next() == Some("mount") {
            if let Some(name) = parts.next() {
                let target = match parts.next() {
                    Some(target) => normalize(&dir.join(target)),
                    None => normalize(&dir.join(name)),
                };
                if !mounts
                    .iter()
                    .any(|(existing, _): &(String, PathBuf)| existing == name)
                {
                    mounts.push((name.to_string(), target));
                }
            }
        }
    }
    Ok(mounts)
}

/// Like [`copy_tree`], but skips top-level directory names listed in `excluded`.
fn copy_tree_excluding(source: &Path, dest: &Path, excluded: &[&str]) -> Result<()> {
    fs::create_dir_all(dest)?;
    for entry in
        fs::read_dir(source).with_context(|| format!("cannot read {}", source.display()))?
    {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            if name.starts_with('.')
                || matches!(name.as_str(), "target" | "out" | "node_modules")
                || excluded.contains(&name.as_str())
            {
                continue;
            }
            copy_tree_excluding(&entry.path(), &dest.join(&name), &[])?;
        } else if file_type.is_file() {
            fs::copy(entry.path(), dest.join(&name))?;
        }
    }
    Ok(())
}

/// Compile a project root to IR, reporting diagnostics.
pub fn compile(dir: &Path) -> Result<IrFile> {
    let ir = subl_frontend::project::compile_project(dir)?;
    let mut failed = false;
    for diag in &ir.diags {
        eprintln!("{}", render_diag(&ir, diag));
        if matches!(diag.severity, Severity::Error) {
            failed = true;
        }
    }
    if failed {
        bail!("compilation failed with errors");
    }
    Ok(ir)
}

fn render_diag(ir: &IrFile, diag: &subl_ir::Diagnostic) -> String {
    let mut out = format!("{:?}[{}]: {}", diag.severity, diag.code, diag.message);
    if let Some(span) = diag.span {
        if let Some((path, line, col)) = location(ir, span) {
            out.push_str(&format!("\n  --> {path}:{line}:{col}"));
        }
    }
    for note in &diag.notes {
        out.push_str(&format!("\n  note: {note}"));
    }
    out
}

fn location(ir: &IrFile, span: Span) -> Option<(&str, usize, usize)> {
    let file = ir.sources.try_get(span.file)?;
    let upto = file.text.get(..span.start as usize)?;
    let line = upto.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let col = upto
        .rfind('\n')
        .map(|index| upto.len() - index)
        .unwrap_or(upto.len() + 1);
    Some((file.path.as_str(), line, col))
}

/// Resolve, prepare and compile a project, returning the IR plus the
/// prepared root (kept alive for the backend step).
pub fn compile_project_with_deps(
    root: &Path,
    manifest: &Manifest,
    registry: &Registry,
    opts: &BuildOptions,
) -> Result<(IrFile, ResolvedGraph, Prepared)> {
    let graph = resolve_graph(root, manifest, registry)?;
    let prepared = prepare(root, &graph)?;
    let ir = compile(&prepared.dir)?;

    // Lockfile handling happens after a successful resolve so a failed build
    // never rewrites the lock.
    let existing = Lock::read(root)?;
    if opts.locked {
        let Some(lock) = &existing else {
            bail!(
                "`--locked` was given but {} does not exist; run `subl build` once without it",
                crate::LOCK_NAME
            );
        };
        check_lock_matches(lock, &graph)?;
    } else {
        let root_info = RootInfo {
            name: manifest.name().to_string(),
            version: manifest.version().unwrap_or("0.0.0").to_string(),
        };
        let new_lock = crate::lock::from_graph(graph.clone(), root_info);
        let needs_write = match &existing {
            Some(old) => {
                old.graph.packages != new_lock.graph.packages
                    || old.graph.root_dependencies != new_lock.graph.root_dependencies
                    || old.root != new_lock.root
            }
            None => true,
        };
        if needs_write {
            if let Some(old) = &existing {
                let bad = old.verify_hashes()?;
                if !bad.is_empty() {
                    eprintln!("warning: lockfile hashes changed: {}", bad.join(", "));
                }
            }
            new_lock.write(root)?;
        }
    }
    Ok((ir, graph, prepared))
}

fn check_lock_matches(lock: &Lock, graph: &ResolvedGraph) -> Result<()> {
    let mut problems = Vec::new();
    for (name, pkg) in &graph.packages {
        match lock.graph.packages.get(name) {
            Some(locked) if locked.version == pkg.version && locked.hash == pkg.hash => {}
            Some(locked) if locked.version != pkg.version => problems.push(format!(
                "{name}: locked {}, resolved {}",
                locked.version, pkg.version
            )),
            Some(_) => problems.push(format!("{name}: package hash changed since lockfile")),
            None => problems.push(format!("{name}: not in lockfile")),
        }
    }
    for name in lock.graph.packages.keys() {
        if !graph.packages.contains_key(name) {
            problems.push(format!("{name}: in lockfile but no longer required"));
        }
    }
    if !problems.is_empty() {
        bail!(
            "lockfile is out of date ({}); rerun without `--locked` to update it",
            problems.join("; ")
        );
    }
    Ok(())
}

/// Build the project: compile, then drive the chosen backend.
pub fn build_project(root: &Path, opts: &BuildOptions) -> Result<BuildOutcome> {
    let manifest = Manifest::load(root)?;
    let registry = Registry::open()?;
    let (ir, _graph, prepared) = compile_project_with_deps(root, &manifest, &registry, opts)?;

    let out_dir = root.join("target").join(opts.backend.as_str());
    fs::create_dir_all(&out_dir)?;
    let sir_path = out_dir.join("main.sir");
    fs::write(&sir_path, ir.to_bytes()?)
        .with_context(|| format!("cannot write {}", sir_path.display()))?;

    if opts.verbose {
        eprintln!(
            "compiled {} -> {}",
            prepared.dir.display(),
            sir_path.display()
        );
    }

    let mut exe_path = None;
    match opts.backend {
        Backend::Js => {
            subl_backend_js::emit(&ir, &out_dir)?;
        }
        Backend::Llvm => {
            let options = subl_backend_llvm::BuildOptions {
                ir_only: !opts.release,
                object: opts.release,
                bitcode: opts.release,
            };
            let report = subl_backend_llvm::build(&ir, &out_dir, &options)?;
            for warning in &report.warnings {
                eprintln!("warning: {warning}");
            }
            exe_path = report.exe_path;
        }
    }

    Ok(BuildOutcome {
        backend: opts.backend,
        out_dir,
        sir_path,
        exe_path,
    })
}

/// Run a previously built project, forwarding `args`.
pub fn run_project(root: &Path, opts: &BuildOptions, args: &[String]) -> Result<i32> {
    let outcome = build_project(root, opts)?;
    let status = match outcome.backend {
        Backend::Js => {
            let main = outcome.out_dir.join("main.mjs");
            let mut command = Command::new("node");
            command.arg(&main);
            command.args(args);
            command.current_dir(root);
            command
                .status()
                .with_context(|| format!("cannot run node {}", main.display()))?
        }
        Backend::Llvm => {
            let exe = outcome.exe_path.or_else(|| {
                let candidate = outcome.out_dir.join("program");
                candidate.exists().then_some(candidate)
            });
            let Some(exe) = exe else {
                bail!("LLVM build produced no executable (is clang installed?)");
            };
            let mut command = Command::new(&exe);
            command.args(args);
            command.current_dir(root);
            command
                .status()
                .with_context(|| format!("cannot run {}", exe.display()))?
        }
    };
    Ok(status.code().unwrap_or(1))
}

/// One test file found under `tests/`.
#[derive(Debug, Clone)]
pub struct TestCase {
    pub path: PathBuf,
    pub name: String,
}

/// Discover test files (`tests/**/*.subl` / `*.subs`).
pub fn discover_tests(root: &Path) -> Vec<TestCase> {
    let dir = root.join("tests");
    let mut cases = Vec::new();
    collect_tests(root, &dir, &mut cases);
    cases.sort_by(|a, b| a.path.cmp(&b.path));
    cases
}

fn collect_tests(root: &Path, dir: &Path, out: &mut Vec<TestCase>) {
    if !dir.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_tests(root, &path, out);
        } else if matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("subl") | Some("subs")
        ) {
            let name = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push(TestCase { path, name });
        }
    }
}

/// Run every test under `tests/`; returns (passed, failed) test names.
///
/// Each test file is compiled as the entry of a throwaway project whose
/// `.settings` mounts the package itself as `<package name>` and every
/// resolved dependency under its own name, then executed with node (JS
/// backend). A test passes when the process exits 0.
pub fn run_tests(root: &Path, opts: &BuildOptions) -> Result<(Vec<String>, Vec<String>)> {
    let manifest = Manifest::load(root)?;
    let registry = Registry::open()?;
    let graph = resolve_graph(root, &manifest, &registry)?;
    let cases = discover_tests(root);
    if cases.is_empty() {
        bail!("no tests found under {}", root.join("tests").display());
    }

    let package = manifest.name().to_string();
    let work = root.join("target").join(".subl").join("tests");
    let mut passed = Vec::new();
    let mut failed = Vec::new();

    for case in cases {
        if work.exists() {
            fs::remove_dir_all(&work)?;
        }
        fs::create_dir_all(&work)?;
        // Compile the package from a copy without `tests/`, otherwise every
        // test file would be a module next to the copied entry and collide
        // on `main`.
        copy_tree_excluding(root, &work.join("src"), &["tests", "target"])?;
        let is_script = case.path.extension().and_then(|e| e.to_str()) == Some("subs");
        let entry_name = if is_script { "main.subs" } else { "main.subl" };
        fs::copy(&case.path, work.join(entry_name))?;
        fs::write(
            work.join(".settings"),
            test_settings(&work, root, &package, &graph)?,
        )?;

        let built = compile(&work).and_then(|ir| {
            let out = work.join("out");
            subl_backend_js::emit(&ir, &out)?;
            Ok(out)
        });

        let ok = match built {
            Ok(out) => {
                let status = Command::new("node")
                    .arg(out.join("main.mjs"))
                    .current_dir(root)
                    .status()
                    .context("cannot run node")?;
                status.success()
            }
            Err(error) => {
                eprintln!("test `{}` failed to build: {error:#}", case.name);
                false
            }
        };
        if ok {
            println!("test {} ... ok", case.name);
            passed.push(case.name);
        } else {
            println!("test {} ... FAILED", case.name);
            failed.push(case.name);
        }
    }
    let _ = opts;
    Ok((passed, failed))
}

fn test_settings(dir: &Path, root: &Path, package: &str, graph: &ResolvedGraph) -> Result<String> {
    let mut settings = String::new();
    let own = root.join(".settings");
    if own.exists() {
        for line in fs::read_to_string(&own)?.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with("//") {
                settings.push_str(line);
                settings.push('\n');
                continue;
            }
            let mut parts = trimmed.split_whitespace();
            if parts.next() == Some("mount") {
                if let Some(name) = parts.next() {
                    let target = match parts.next() {
                        Some(path) => normalize(&root.join(path)),
                        None => normalize(&root.join(name)),
                    };
                    settings.push_str(&format!("mount {name} {}\n", target.display()));
                    continue;
                }
            }
            settings.push_str(trimmed);
            settings.push('\n');
        }
    }
    // Hoisted dependency mounts first (same reason as `prepare`).
    let mut mounted: BTreeMap<String, PathBuf> = BTreeMap::new();
    for pkg in graph.packages.values() {
        for (name, target) in read_mounts(&pkg.path)? {
            if mounted.contains_key(&name) {
                continue;
            }
            settings.push_str(&format!("mount {name} {}\n", target.display()));
            mounted.insert(name, target);
        }
    }
    if !mounted.contains_key(package) {
        let source = dir.join("src");
        let source = if source.is_dir() {
            source
        } else {
            dir.to_path_buf()
        };
        settings.push_str(&format!("mount {package} {}\n", source.display()));
        mounted.insert(package.to_string(), source);
    }
    for pkg in graph.packages.values() {
        if !mounted.contains_key(&pkg.name) {
            settings.push_str(&format!("mount {} {}\n", pkg.name, pkg.path.display()));
            mounted.insert(pkg.name.clone(), pkg.path.clone());
        }
    }
    Ok(settings)
}

/// Remove build artifacts (`target/`).
pub fn clean(root: &Path) -> Result<()> {
    let target = root.join("target");
    if target.exists() {
        fs::remove_dir_all(&target)
            .with_context(|| format!("cannot remove {}", target.display()))?;
    }
    Ok(())
}

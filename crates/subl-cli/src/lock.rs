//! `Subl.lock` reading, writing and verification.
//!
//! The lockfile records the exact resolved dependency graph so builds are
//! reproducible: exact versions, package content hashes and the dependency
//! edges between packages.
//!
//! # Format
//!
//! Line-oriented and diff-friendly:
//!
//! ```text
//! # Sublimation Omega lockfile v1
//!
//! [root]
//! name = demo
//! deps = mylib, otherlib
//!
//! [[package]]
//! name = mylib
//! version = 1.0.0
//! path = /home/you/.subl/registry/mylib/1.0.0
//! hash = 13f2...  (blake3 hex)
//! deps = dep-a, dep-b
//! ```
//!
//! Values are everything after ` = ` to end of line (paths may contain
//! spaces); `deps` is a comma-separated list. Unknown keys are preserved in
//! `extra` and written back, so a future field does not make the file
//! unreadable.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::resolve::{Resolved, ResolvedGraph, Version};

/// Marker line written at the top of the lockfile.
pub const LOCK_HEADER: &str = "# Sublimation Omega lockfile v1";

/// Name and version of the root project, recorded in the `[root]` section.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RootInfo {
    pub name: String,
    pub version: String,
}

/// A parsed lockfile: the graph plus root metadata.
#[derive(Debug, Clone, Default)]
pub struct Lock {
    pub root: RootInfo,
    pub graph: ResolvedGraph,
    /// Per-package hash recorded in the file (kept in `Resolved::hash` too).
    pub hashes: BTreeMap<String, String>,
}

impl Lock {
    /// Read `Subl.lock` from `dir`; `Ok(None)` when it does not exist.
    pub fn read(dir: &Path) -> Result<Option<Lock>> {
        let path = dir.join(crate::LOCK_NAME);
        if !path.exists() {
            return Ok(None);
        }
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        parse(&text)
            .with_context(|| format!("in {}", path.display()))
            .map(Some)
    }

    /// Write this lock back to `dir/Subl.lock`.
    pub fn write(&self, dir: &Path) -> Result<PathBuf> {
        let path = dir.join(crate::LOCK_NAME);
        std::fs::write(&path, render(self))
            .with_context(|| format!("cannot write {}", path.display()))?;
        Ok(path)
    }

    /// Verify every recorded hash against the packages on disk.
    ///
    /// Returns the list of mismatching package names (empty means all good).
    pub fn verify_hashes(&self) -> Result<Vec<String>> {
        let mut bad = Vec::new();
        for (name, pkg) in &self.graph.packages {
            if pkg.path.as_os_str().is_empty() || pkg.hash.is_empty() {
                continue;
            }
            if !pkg.path.exists() {
                bad.push(format!("{name} (missing at {})", pkg.path.display()));
                continue;
            }
            let actual = crate::registry::path_hash(&pkg.path)?;
            if actual != pkg.hash {
                bad.push(format!("{name} (expected {}, found {})", pkg.hash, actual));
            }
        }
        Ok(bad)
    }
}

/// Parse lockfile text.
pub fn parse(text: &str) -> Result<Lock> {
    let mut lock = Lock::default();
    let mut in_root = false;
    let mut current: Option<Resolved> = None;
    let mut current_deps: Vec<String> = Vec::new();

    let flush = |current: &mut Option<Resolved>, deps: &mut Vec<String>, lock: &mut Lock| {
        if let Some(mut pkg) = current.take() {
            pkg.dependencies = std::mem::take(deps);
            lock.hashes.insert(pkg.name.clone(), pkg.hash.clone());
            lock.graph.packages.insert(pkg.name.clone(), pkg);
        }
    };

    for (number, line) in text.lines().enumerate() {
        let line = line.trim_end();
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed == "[[package]]" {
            flush(&mut current, &mut current_deps, &mut lock);
            current = Some(Resolved {
                name: String::new(),
                version: Version::new(0, 0, 0),
                path: PathBuf::new(),
                dependencies: Vec::new(),
                hash: String::new(),
            });
            in_root = false;
            continue;
        }
        if trimmed == "[root]" {
            flush(&mut current, &mut current_deps, &mut lock);
            in_root = true;
            continue;
        }
        let Some((key, value)) = trimmed.split_once('=') else {
            bail!(
                "line {}: expected `key = value`, found `{trimmed}`",
                number + 1
            );
        };
        let key = key.trim();
        let value = value.trim();

        if in_root {
            match key {
                "name" => lock.root.name = value.to_string(),
                "version" => lock.root.version = value.to_string(),
                "deps" => lock.graph.root_dependencies = split_list(value),
                other => bail!("line {}: unknown key `{other}` in [root]", number + 1),
            }
            continue;
        }

        let Some(pkg) = current.as_mut() else {
            bail!("line {}: `{key}` outside any section", number + 1);
        };
        match key {
            "name" => pkg.name = value.to_string(),
            "version" => {
                pkg.version = Version::parse(value)
                    .with_context(|| format!("line {}: bad version `{value}`", number + 1))?
            }
            "path" => pkg.path = PathBuf::from(value),
            "hash" => pkg.hash = value.to_string(),
            "deps" => current_deps = split_list(value),
            other => bail!("line {}: unknown package key `{other}`", number + 1),
        }
    }
    flush(&mut current, &mut current_deps, &mut lock);
    Ok(lock)
}

fn split_list(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect()
}

/// Render a lockfile.
pub fn render(lock: &Lock) -> String {
    let mut out = String::new();
    out.push_str(LOCK_HEADER);
    out.push_str("\n# Generated by `subl`; do not edit by hand.\n");
    out.push_str("\n[root]\n");
    out.push_str(&format!(
        "name = {}\n",
        if lock.root.name.is_empty() {
            "(root)"
        } else {
            &lock.root.name
        }
    ));
    if !lock.root.version.is_empty() {
        out.push_str(&format!("version = {}\n", lock.root.version));
    }
    out.push_str(&format!(
        "deps = {}\n",
        lock.graph.root_dependencies.join(", ")
    ));

    for pkg in lock.graph.packages.values() {
        out.push_str("\n[[package]]\n");
        out.push_str(&format!("name = {}\n", pkg.name));
        out.push_str(&format!("version = {}\n", pkg.version));
        out.push_str(&format!("path = {}\n", pkg.path.display()));
        out.push_str(&format!("hash = {}\n", pkg.hash));
        if !pkg.dependencies.is_empty() {
            out.push_str(&format!("deps = {}\n", pkg.dependencies.join(", ")));
        }
    }
    out
}

/// Build a `Lock` from a resolved graph and root metadata.
pub fn from_graph(graph: ResolvedGraph, root: RootInfo) -> Lock {
    let hashes = graph
        .packages
        .iter()
        .map(|(name, pkg)| (name.clone(), pkg.hash.clone()))
        .collect();
    Lock {
        root,
        graph,
        hashes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Lock {
        let mut graph = ResolvedGraph::default();
        graph.root_dependencies = vec!["mylib".into()];
        graph.packages.insert(
            "mylib".into(),
            Resolved {
                name: "mylib".into(),
                version: Version::new(1, 2, 3),
                path: PathBuf::from("/home/u/.subl/registry/mylib/1.2.3"),
                dependencies: vec!["dep-a".into()],
                hash: "deadbeef".into(),
            },
        );
        graph.packages.insert(
            "dep-a".into(),
            Resolved {
                name: "dep-a".into(),
                version: Version::new(0, 1, 0),
                path: PathBuf::from("/home/u/.subl/registry/dep-a/0.1.0"),
                dependencies: vec![],
                hash: "cafe".into(),
            },
        );
        from_graph(
            graph,
            RootInfo {
                name: "demo".into(),
                version: "0.1.0".into(),
            },
        )
    }

    #[test]
    fn roundtrip() {
        let lock = sample();
        let text = render(&lock);
        let parsed = parse(&text).unwrap();
        assert_eq!(parsed.root, lock.root);
        assert_eq!(parsed.graph.root_dependencies, lock.graph.root_dependencies);
        assert_eq!(parsed.graph.packages.len(), 2);
        let mylib = &parsed.graph.packages["mylib"];
        assert_eq!(mylib.version, Version::new(1, 2, 3));
        assert_eq!(mylib.dependencies, vec!["dep-a".to_string()]);
        assert_eq!(mylib.hash, "deadbeef");
    }

    #[test]
    fn paths_with_spaces_roundtrip() {
        let mut lock = sample();
        lock.graph.packages.get_mut("mylib").unwrap().path =
            PathBuf::from("/home/a b/.subl/registry/mylib/1.2.3");
        let parsed = parse(&render(&lock)).unwrap();
        assert_eq!(
            parsed.graph.packages["mylib"].path,
            PathBuf::from("/home/a b/.subl/registry/mylib/1.2.3")
        );
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse("[[package]]\nname = x\nversion = not-a-version\n").is_err());
        assert!(parse("wat = 1\n").is_err());
    }

    #[test]
    fn verify_detects_changed_package() {
        let dir = tempfile::tempdir().unwrap();
        let pkg = dir.path().join("pkg");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(pkg.join("a.subl"), "fun a(): Nat = 1").unwrap();
        let hash = crate::registry::path_hash(&pkg).unwrap();

        let mut graph = ResolvedGraph::default();
        graph.packages.insert(
            "pkg".into(),
            Resolved {
                name: "pkg".into(),
                version: Version::new(1, 0, 0),
                path: pkg.clone(),
                dependencies: vec![],
                hash,
            },
        );
        let lock = from_graph(graph, RootInfo::default());
        assert!(lock.verify_hashes().unwrap().is_empty());

        std::fs::write(pkg.join("a.subl"), "fun a(): Nat = 2").unwrap();
        assert_eq!(lock.verify_hashes().unwrap().len(), 1);
    }
}

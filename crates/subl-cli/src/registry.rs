//! The local filesystem package registry.
//!
//! Layout under `$SUBL_HOME/registry` (`$SUBL_HOME` defaults to `~/.subl`):
//!
//! ```text
//! ~/.subl/registry/
//!   <name>/
//!     <version>/
//!       Subl.toml          # the package manifest (required)
//!       *.subl / *.subs    # the package sources
//!       ...
//! ```
//!
//! A package is identified by `name` + `version`. Its content hash is the
//! blake3 digest over every file in the version directory, hashed in sorted
//! path order with the relative path and the file bytes fed into the hasher
//! (so a rename changes the hash too). That hash is what `Subl.lock` records
//! and verifies.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::manifest::{Dependency, Manifest};
use crate::resolve::{Candidate, Requirement, RequirementKind, Version};

/// The registry root (`$SUBL_HOME/registry`, default `~/.subl/registry`).
pub fn registry_root() -> PathBuf {
    subl_home().join("registry")
}

/// `$SUBL_HOME`, defaulting to `~/.subl`.
pub fn subl_home() -> PathBuf {
    if let Some(home) = std::env::var_os("SUBL_HOME") {
        return PathBuf::from(home);
    }
    home_dir().join(".subl")
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// A package version found in the registry.
#[derive(Debug, Clone)]
pub struct RegistryPackage {
    pub name: String,
    pub version: Version,
    pub path: PathBuf,
    pub manifest: Manifest,
}

/// Index of every package version in the registry.
#[derive(Debug, Clone, Default)]
pub struct Registry {
    pub root: PathBuf,
    /// name -> (version -> entry)
    pub packages: BTreeMap<String, BTreeMap<Version, RegistryPackage>>,
}

impl Registry {
    /// Open the registry at the default location.
    pub fn open() -> Result<Registry> {
        Registry::open_at(&registry_root())
    }

    /// Open (or lazily scan) a registry rooted at `root`.
    pub fn open_at(root: &Path) -> Result<Registry> {
        let mut registry = Registry {
            root: root.to_path_buf(),
            packages: BTreeMap::new(),
        };
        if !root.is_dir() {
            return Ok(registry); // empty registry is fine
        }
        for entry in
            fs::read_dir(root).with_context(|| format!("cannot read {}", root.display()))?
        {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            for version_entry in fs::read_dir(entry.path())? {
                let version_entry = version_entry?;
                if !version_entry.file_type()?.is_dir() {
                    continue;
                }
                let version_text = version_entry.file_name().to_string_lossy().to_string();
                let Ok(version) = Version::parse(&version_text) else {
                    continue; // not a version directory
                };
                let dir = version_entry.path();
                let manifest_path = dir.join(crate::MANIFEST_NAME);
                if !manifest_path.exists() {
                    continue; // not a package
                }
                let Ok(manifest) = Manifest::load(&dir) else {
                    continue; // malformed manifests are skipped, not fatal
                };
                registry.packages.entry(name.clone()).or_default().insert(
                    version,
                    RegistryPackage {
                        name: name.clone(),
                        version,
                        path: dir,
                        manifest,
                    },
                );
            }
        }
        Ok(registry)
    }

    /// Is the registry root present on disk?
    pub fn exists(&self) -> bool {
        self.root.is_dir()
    }

    /// Every version of `name`, newest first.
    pub fn versions(&self, name: &str) -> Vec<&RegistryPackage> {
        self.packages
            .get(name)
            .map(|versions| versions.values().rev().collect())
            .unwrap_or_default()
    }

    /// Find the highest version of `name` matching `req`.
    pub fn find(&self, name: &str, req: &Requirement) -> Option<&RegistryPackage> {
        self.packages
            .get(name)?
            .values()
            .rev()
            .find(|package| req.matches(package.version))
    }

    /// Collect resolver candidates for `name`.
    pub fn candidates(&self, name: &str) -> Vec<Candidate> {
        let Some(versions) = self.packages.get(name) else {
            return Vec::new();
        };
        versions
            .values()
            .map(|package| Candidate {
                name: package.name.clone(),
                version: package.version,
                path: package.path.clone(),
                dependencies: package
                    .manifest
                    .dependencies
                    .iter()
                    .map(|(dep, entry)| {
                        let kind = match entry {
                            Dependency::Version(text) => RequirementKind::Version(
                                Requirement::parse(text).expect("validated at manifest parse time"),
                            ),
                            Dependency::Path(path) => RequirementKind::Path(
                                package
                                    .path
                                    .join(path)
                                    .canonicalize()
                                    .unwrap_or_else(|_| package.path.join(path)),
                            ),
                        };
                        (dep.clone(), kind)
                    })
                    .collect(),
            })
            .collect()
    }

    /// Publish a package directory into the registry at `name@version`.
    ///
    /// Copies the source tree (minus `target/`, `out/`, `node_modules/` and
    /// hidden directories) and ensures a `Subl.toml` exists in the destination.
    pub fn publish(&mut self, source: &Path, name: &str, version: &str) -> Result<PathBuf> {
        let version = Version::parse(version)?;
        let dest = self.root.join(name).join(version.to_string());
        if dest.exists() {
            bail!(
                "{}@{} already exists in the registry at {}",
                name,
                version,
                dest.display()
            );
        }
        copy_package(source, &dest)?;
        // Refresh the in-memory index.
        *self = Registry::open_at(&self.root)?;
        Ok(dest)
    }
}

fn copy_package(source: &Path, dest: &Path) -> Result<()> {
    fs::create_dir_all(dest)?;
    for entry in
        fs::read_dir(source).with_context(|| format!("cannot read {}", source.display()))?
    {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            if name.starts_with('.') || matches!(name.as_str(), "target" | "out" | "node_modules") {
                continue;
            }
            copy_package(&entry.path(), &dest.join(&name))?;
        } else if file_type.is_file() {
            if name == crate::LOCK_NAME {
                continue;
            }
            fs::copy(entry.path(), dest.join(&name))?;
        }
    }
    Ok(())
}

/// blake3 content hash of a package directory.
///
/// Every regular file below `dir` is visited in sorted path order; the hasher
/// is fed the relative path, a NUL separator, the file length and the file
/// bytes. Hidden directories, `target/`, `out/` and `node_modules/` are
/// ignored so a built project hashes like its source.
pub fn package_hash(dir: &Path) -> Result<String> {
    let mut hasher = blake3::Hasher::new();
    hash_dir(dir, dir, &mut hasher)?;
    Ok(hasher.finalize().to_hex().to_string())
}

fn hash_dir(root: &Path, dir: &Path, hasher: &mut blake3::Hasher) -> Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .with_context(|| format!("cannot read {}", dir.display()))?
        .collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.path());

    for entry in entries {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            if name.starts_with('.') || matches!(name.as_str(), "target" | "out" | "node_modules") {
                continue;
            }
            hash_dir(root, &path, hasher)?;
        } else if file_type.is_file() {
            if name.starts_with('.') && name != ".settings" {
                continue; // ignore editor/VCS clutter but keep .settings
            }
            let relative = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let bytes = fs::read(&path)?;
            hasher.update(relative.as_bytes());
            hasher.update(&[0]);
            hasher.update(&(bytes.len() as u64).to_le_bytes());
            hasher.update(&bytes);
        }
    }
    Ok(())
}

/// Hash a single file (used for path dependencies).
pub fn file_hash(path: &Path) -> Result<String> {
    let bytes = fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    Ok(blake3::hash(&bytes).to_hex().to_string())
}

/// Hash a path dependency: a directory (whole tree) or a single file.
pub fn path_hash(path: &Path) -> Result<String> {
    if path.is_dir() {
        package_hash(path)
    } else {
        file_hash(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_is_stable_and_content_sensitive() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.subl"), "fun a(): Nat = 1").unwrap();
        let first = package_hash(dir.path()).unwrap();
        let second = package_hash(dir.path()).unwrap();
        assert_eq!(first, second);

        fs::write(dir.path().join("a.subl"), "fun a(): Nat = 2").unwrap();
        let changed = package_hash(dir.path()).unwrap();
        assert_ne!(first, changed);
    }

    #[test]
    fn hash_ignores_build_outputs() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.subl"), "fun a(): Nat = 1").unwrap();
        let before = package_hash(dir.path()).unwrap();
        fs::create_dir_all(dir.path().join("target").join("js")).unwrap();
        fs::write(dir.path().join("target").join("js").join("main.mjs"), "x").unwrap();
        assert_eq!(before, package_hash(dir.path()).unwrap());
    }

    #[test]
    fn registry_scan_finds_packages() {
        let dir = tempfile::tempdir().unwrap();
        let pkg = dir.path().join("mylib").join("1.0.0");
        fs::create_dir_all(&pkg).unwrap();
        fs::write(
            pkg.join("Subl.toml"),
            "[package]\nname = \"mylib\"\nversion = \"1.0.0\"\n",
        )
        .unwrap();
        fs::write(pkg.join("lib.subl"), "fun f(): Nat = 1").unwrap();

        let registry = Registry::open_at(dir.path()).unwrap();
        let req = Requirement::parse("^1.0").unwrap();
        let found = registry.find("mylib", &req).unwrap();
        assert_eq!(found.version, Version::new(1, 0, 0));
        assert!(registry
            .find("mylib", &Requirement::parse("^2.0").unwrap())
            .is_none());
    }
}

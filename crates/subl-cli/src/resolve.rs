//! Version semantics and dependency resolution.
//!
//! # Version semantics
//!
//! Versions are `major.minor.patch`; a missing component is `0` (`1.2` is
//! `1.2.0`).
//!
//! Requirements:
//!
//! | Written  | Means |
//! |----------|-------|
//! | `1.2.3`  | exactly `1.2.3` |
//! | `^1.2.3` | `>=1.2.3, <2.0.0` (same major, because major > 0) |
//! | `^0.2.3` | `>=0.2.3, <0.3.0` (minor is the compatibility boundary for 0.x) |
//! | `1.2`    | `^1.2.0` (bare `major.minor`) |
//! | `1`      | `^1.0.0` (bare major) |
//! | `>=1.0, <2` | a comma-separated conjunction of bounds |
//!
//! Resolution walks the dependency graph, picks the highest available version
//! satisfying every requirement placed on a package, and reports a conflict
//! when two requirements on the same package cannot be satisfied together.

use std::collections::BTreeMap;
use std::fmt;

use anyhow::{bail, Result};

/// A parsed `major.minor.patch` version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl Version {
    pub fn new(major: u64, minor: u64, patch: u64) -> Self {
        Version {
            major,
            minor,
            patch,
        }
    }

    /// Parse `major[.minor[.patch]]`, tolerating a leading `v`.
    pub fn parse(text: &str) -> Result<Version> {
        let text = text.trim().trim_start_matches('v');
        let text = text.split('-').next().unwrap_or(text); // drop pre-release
        if text.is_empty() {
            bail!("empty version");
        }
        let mut parts = text.split('.');
        let major = parts
            .next()
            .and_then(|p| p.parse::<u64>().ok())
            .ok_or_else(|| anyhow::anyhow!("invalid major in `{text}`"))?;
        let minor = match parts.next() {
            Some(p) => p
                .parse::<u64>()
                .map_err(|_| anyhow::anyhow!("invalid minor in `{text}`"))?,
            None => 0,
        };
        let patch = match parts.next() {
            Some(p) => p
                .parse::<u64>()
                .map_err(|_| anyhow::anyhow!("invalid patch in `{text}`"))?,
            None => 0,
        };
        if parts.next().is_some() {
            bail!("too many components in `{text}`");
        }
        Ok(Version {
            major,
            minor,
            patch,
        })
    }

    /// The next version after this one (for exclusive upper bounds).
    fn bump_major(self) -> Version {
        Version::new(self.major + 1, 0, 0)
    }

    fn bump_minor(self) -> Version {
        Version::new(self.major, self.minor + 1, 0)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// A comparator in a requirement, e.g. `>=1.2.0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Comparator {
    op: Op,
    version: Version,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Exact,
    Greater,
    GreaterEq,
    Less,
    LessEq,
    Caret,
}

impl Comparator {
    fn matches(&self, v: Version) -> bool {
        match self.op {
            Op::Exact => v == self.version,
            Op::Greater => v > self.version,
            Op::GreaterEq => v >= self.version,
            Op::Less => v < self.version,
            Op::LessEq => v <= self.version,
            Op::Caret => {
                if self.version.major > 0 {
                    v >= self.version && v < self.version.bump_major()
                } else if self.version.minor > 0 {
                    v >= self.version && v < self.version.bump_minor()
                } else {
                    v == self.version
                }
            }
        }
    }
}

/// A parsed version requirement: a conjunction of comparators.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requirement {
    comparators: Vec<Comparator>,
    /// The text it was parsed from (used in error messages and the lockfile).
    raw: String,
}

impl Requirement {
    /// Parse a requirement string.
    pub fn parse(text: &str) -> Result<Requirement> {
        let raw = text.trim().to_string();
        if raw.is_empty() {
            bail!("empty version requirement");
        }
        if raw == "*" {
            // Wildcard: every version matches.
            return Ok(Requirement {
                comparators: Vec::new(),
                raw,
            });
        }
        let mut comparators = Vec::new();
        for part in raw.split(',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            comparators.push(parse_comparator(part)?);
        }
        if comparators.is_empty() {
            bail!("empty version requirement `{raw}`");
        }
        Ok(Requirement { comparators, raw })
    }

    /// Does `version` satisfy every comparator?
    pub fn matches(&self, version: Version) -> bool {
        self.comparators.iter().all(|c| c.matches(version))
    }

    /// The original text.
    pub fn as_str(&self) -> &str {
        &self.raw
    }
}

fn parse_comparator(part: &str) -> Result<Comparator> {
    let (op, rest) = if let Some(rest) = part.strip_prefix(">=") {
        (Op::GreaterEq, rest)
    } else if let Some(rest) = part.strip_prefix("<=") {
        (Op::LessEq, rest)
    } else if let Some(rest) = part.strip_prefix('>') {
        (Op::Greater, rest)
    } else if let Some(rest) = part.strip_prefix('<') {
        (Op::Less, rest)
    } else if let Some(rest) = part.strip_prefix('^') {
        (Op::Caret, rest)
    } else if let Some(rest) = part.strip_prefix('=') {
        (Op::Exact, rest)
    } else {
        // Bare versions: `x.y` and `x` mean caret, a full `x.y.z` is exact.
        let dots = part.matches('.').count();
        let version = Version::parse(part)?;
        let op = if dots >= 2 { Op::Exact } else { Op::Caret };
        return Ok(Comparator { op, version });
    };
    Ok(Comparator {
        op,
        version: Version::parse(rest.trim())?,
    })
}

/// One node in the resolved dependency graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub name: String,
    pub version: Version,
    /// Where the package source lives (registry dir or path).
    pub path: std::path::PathBuf,
    /// Names of this package's own dependencies.
    pub dependencies: Vec<String>,
    /// blake3 of the package contents (filled by the registry layer).
    pub hash: String,
}

/// The full resolved graph, keyed by package name.
#[derive(Debug, Clone, Default)]
pub struct ResolvedGraph {
    pub packages: BTreeMap<String, Resolved>,
    /// Edges from the root project ("" is the root) to its dependencies.
    pub root_dependencies: Vec<String>,
}

impl ResolvedGraph {
    /// Render the graph as a `subl tree` listing.
    pub fn render_tree(&self, root_name: &str) -> String {
        let mut out = String::new();
        out.push_str(&format!("{root_name} v{}\n", "(root)"));
        let mut seen = std::collections::BTreeSet::new();
        for (index, dep) in self.root_dependencies.iter().enumerate() {
            let last = index + 1 == self.root_dependencies.len();
            self.render_node(dep, "", last, &mut seen, &mut out);
        }
        out
    }

    fn render_node(
        &self,
        name: &str,
        prefix: &str,
        last: bool,
        seen: &mut std::collections::BTreeSet<String>,
        out: &mut String,
    ) {
        let Some(pkg) = self.packages.get(name) else {
            out.push_str(&format!(
                "{prefix}{} (?)\n",
                if last { "└── " } else { "├── " }
            ));
            return;
        };
        let connector = if last { "└── " } else { "├── " };
        out.push_str(&format!(
            "{prefix}{connector}{} v{}\n",
            pkg.name, pkg.version
        ));
        if !seen.insert(name.to_string()) {
            let next_prefix = format!("{prefix}{}", if last { "    " } else { "│   " });
            out.push_str(&format!("{next_prefix}(already shown)\n"));
            return;
        }
        let next_prefix = format!("{prefix}{}", if last { "    " } else { "│   " });
        for (index, dep) in pkg.dependencies.iter().enumerate() {
            let is_last = index + 1 == pkg.dependencies.len();
            self.render_node(dep, &next_prefix, is_last, seen, out);
        }
    }
}

/// One candidate package version available to the resolver.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub name: String,
    pub version: Version,
    pub path: std::path::PathBuf,
    /// Requirements of this candidate's own dependencies: name -> requirement.
    pub dependencies: Vec<(String, RequirementKind)>,
}

/// How a dependency edge is expressed: a registry requirement or a path.
#[derive(Debug, Clone)]
pub enum RequirementKind {
    Version(Requirement),
    Path(std::path::PathBuf),
}

/// Resolve a graph given the root's direct dependencies and a function that
/// lists candidates for a package name.
///
/// Every requirement placed on a package must be satisfied by the single
/// chosen version (no duplicate versions of one package in the graph), which
/// is what makes conflicts visible and the lockfile unambiguous.
pub fn resolve(
    root_deps: &[(String, RequirementKind)],
    available: &mut dyn FnMut(&str) -> Vec<Candidate>,
) -> Result<ResolvedGraph> {
    let mut graph = ResolvedGraph::default();
    let mut requirements: BTreeMap<String, Vec<Requirement>> = BTreeMap::new();
    let mut path_pins: BTreeMap<String, std::path::PathBuf> = BTreeMap::new();
    let mut queue: Vec<String> = Vec::new();

    for (name, kind) in root_deps {
        match kind {
            RequirementKind::Version(req) => {
                requirements
                    .entry(name.clone())
                    .or_default()
                    .push(req.clone());
            }
            RequirementKind::Path(path) => {
                path_pins.insert(name.clone(), path.clone());
            }
        }
        queue.push(name.clone());
    }
    graph.root_dependencies = root_deps.iter().map(|(n, _)| n.clone()).collect();

    while let Some(name) = queue.pop() {
        // A package may already be resolved; a later requirement can still be
        // incompatible with the chosen version, so re-validate it.
        if let Some(existing) = graph.packages.get(&name) {
            let reqs = requirements.get(&name).cloned().unwrap_or_default();
            if reqs.iter().all(|r| r.matches(existing.version)) {
                continue;
            }
            let wanted = reqs
                .iter()
                .map(|r| r.as_str().to_string())
                .collect::<Vec<_>>()
                .join(", ");
            bail!(
                "version conflict for `{name}`: already resolved to {}, but also required {wanted}",
                existing.version
            );
        }

        // Path dependencies are pinned to exactly one location.
        let mut candidates = if let Some(path) = path_pins.get(&name) {
            available(&name)
                .into_iter()
                .filter(|c| &c.path == path)
                .collect::<Vec<_>>()
        } else {
            available(&name)
        };
        candidates.sort_by_key(|c| c.version);
        candidates.reverse();

        let reqs = requirements.get(&name).cloned().unwrap_or_default();
        let chosen = candidates
            .iter()
            .find(|c| reqs.iter().all(|r| r.matches(c.version)))
            .cloned();

        let Some(chosen) = chosen else {
            let wanted = if reqs.is_empty() {
                "any version".to_string()
            } else {
                reqs.iter()
                    .map(|r| r.as_str().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let have = candidates
                .iter()
                .map(|c| c.version.to_string())
                .collect::<Vec<_>>();
            let have = if have.is_empty() {
                "no versions available".to_string()
            } else {
                format!("available: {}", have.join(", "))
            };
            bail!("version conflict for `{name}`: required {wanted}; {have}");
        };

        for (dep_name, kind) in &chosen.dependencies {
            match kind {
                RequirementKind::Version(req) => {
                    requirements
                        .entry(dep_name.clone())
                        .or_default()
                        .push(req.clone());
                }
                RequirementKind::Path(path) => {
                    path_pins.insert(dep_name.clone(), path.clone());
                }
            }
            queue.push(dep_name.clone());
        }

        graph.packages.insert(
            name.clone(),
            Resolved {
                name: chosen.name,
                version: chosen.version,
                path: chosen.path,
                dependencies: chosen.dependencies.iter().map(|(n, _)| n.clone()).collect(),
                hash: String::new(),
            },
        );
    }

    Ok(graph)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    #[test]
    fn caret_semantics() {
        let r = Requirement::parse("^1.2.3").unwrap();
        assert!(r.matches(v("1.2.3")));
        assert!(r.matches(v("1.9.0")));
        assert!(!r.matches(v("2.0.0")));
        assert!(!r.matches(v("1.2.2")));
    }

    #[test]
    fn caret_zero_minor_is_the_boundary() {
        let r = Requirement::parse("^0.2.3").unwrap();
        assert!(r.matches(v("0.2.3")));
        assert!(r.matches(v("0.2.9")));
        assert!(!r.matches(v("0.3.0")));
        assert!(!r.matches(v("0.1.9")));
    }

    #[test]
    fn bare_two_components_means_caret() {
        let r = Requirement::parse("1.2").unwrap();
        assert!(r.matches(v("1.2.0")));
        assert!(r.matches(v("1.5.0")));
        assert!(!r.matches(v("1.1.9")));
        assert!(!r.matches(v("2.0.0")));
    }

    #[test]
    fn ranges() {
        let r = Requirement::parse(">=1.0, <2").unwrap();
        assert!(r.matches(v("1.0.0")));
        assert!(r.matches(v("1.9.9")));
        assert!(!r.matches(v("2.0.0")));
        assert!(!r.matches(v("0.9.9")));
    }

    #[test]
    fn exact() {
        let r = Requirement::parse("1.2.3").unwrap();
        assert!(r.matches(v("1.2.3")));
        assert!(!r.matches(v("1.2.4")));
    }

    #[test]
    fn conflict_is_reported() {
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
                    version: v("1.0.0"),
                    path: "a".into(),
                    dependencies: vec![(
                        "shared".into(),
                        RequirementKind::Version(Requirement::parse("^1.0").unwrap()),
                    )],
                }],
                "b" => vec![Candidate {
                    name: "b".into(),
                    version: v("1.0.0"),
                    path: "b".into(),
                    dependencies: vec![(
                        "shared".into(),
                        RequirementKind::Version(Requirement::parse("^2.0").unwrap()),
                    )],
                }],
                "shared" => vec![
                    Candidate {
                        name: "shared".into(),
                        version: v("1.5.0"),
                        path: "shared-1".into(),
                        dependencies: vec![],
                    },
                    Candidate {
                        name: "shared".into(),
                        version: v("2.1.0"),
                        path: "shared-2".into(),
                        dependencies: vec![],
                    },
                ],
                _ => vec![],
            }
        };
        let err = resolve(&root, &mut available).unwrap_err();
        assert!(format!("{err:#}").contains("version conflict"));
    }

    #[test]
    fn picks_highest_matching() {
        let root = vec![(
            "a".to_string(),
            RequirementKind::Version(Requirement::parse("^1.0").unwrap()),
        )];
        let mut available = |name: &str| -> Vec<Candidate> {
            if name == "a" {
                vec![
                    Candidate {
                        name: "a".into(),
                        version: v("1.0.0"),
                        path: "a1".into(),
                        dependencies: vec![],
                    },
                    Candidate {
                        name: "a".into(),
                        version: v("1.4.0"),
                        path: "a4".into(),
                        dependencies: vec![],
                    },
                    Candidate {
                        name: "a".into(),
                        version: v("2.0.0"),
                        path: "a2".into(),
                        dependencies: vec![],
                    },
                ]
            } else {
                vec![]
            }
        };
        let graph = resolve(&root, &mut available).unwrap();
        assert_eq!(graph.packages["a"].version, v("1.4.0"));
    }

    #[test]
    fn transitive_dependencies_are_resolved() {
        let root = vec![(
            "a".to_string(),
            RequirementKind::Version(Requirement::parse("^1.0").unwrap()),
        )];
        let mut available = |name: &str| -> Vec<Candidate> {
            match name {
                "a" => vec![Candidate {
                    name: "a".into(),
                    version: v("1.0.0"),
                    path: "a".into(),
                    dependencies: vec![(
                        "b".into(),
                        RequirementKind::Version(Requirement::parse("^0.1").unwrap()),
                    )],
                }],
                "b" => vec![Candidate {
                    name: "b".into(),
                    version: v("0.1.2"),
                    path: "b".into(),
                    dependencies: vec![],
                }],
                _ => vec![],
            }
        };
        let graph = resolve(&root, &mut available).unwrap();
        assert_eq!(graph.packages.len(), 2);
        assert_eq!(graph.packages["b"].version, v("0.1.2"));
    }
}

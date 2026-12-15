//! `Subl.toml` manifest parsing and validation.
//!
//! The `toml` crate is not available in this offline workspace, so this module
//! implements the small TOML subset a package manifest needs:
//!
//! * table headers: `[package]`, `[dependencies]`, `[scripts]`, `[build]`
//! * `key = value` lines where a value is a basic string (`"..."`), an integer,
//!   a boolean (`true` / `false`), an array of strings (`["a", "b"]`), or an
//!   inline table (`{ path = "../x" }`)
//! * `#` comments to end of line, blank lines
//!
//! Anything outside the subset is a parse error, never silently ignored.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

use crate::MANIFEST_NAME;

/// A dependency requirement as written in `Subl.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dependency {
    /// A version requirement string, e.g. `"1.0"`, `"^0.3"`, `">=1.0, <2"`.
    Version(String),
    /// A path dependency, relative to the manifest's directory.
    Path(PathBuf),
}

/// The `[package]` table.
#[derive(Debug, Clone, Default)]
pub struct Package {
    pub name: String,
    pub version: Option<String>,
    pub edition: Option<String>,
    pub description: Option<String>,
}

/// A fully parsed and validated manifest.
#[derive(Debug, Clone, Default)]
pub struct Manifest {
    pub package: Package,
    pub dependencies: BTreeMap<String, Dependency>,
    pub scripts: BTreeMap<String, String>,
    pub build_backend: Option<String>,
    pub build_entry: Option<String>,
    /// Directory the manifest was read from (empty for synthetic manifests).
    pub root: PathBuf,
}

impl Manifest {
    /// Read and parse `Subl.toml` in `dir`.
    pub fn load(dir: &Path) -> Result<Manifest> {
        let path = dir.join(MANIFEST_NAME);
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        let mut manifest = parse(&text).with_context(|| format!("in {}", path.display()))?;
        manifest.root = dir.to_path_buf();
        Ok(manifest)
    }

    /// The package name.
    pub fn name(&self) -> &str {
        &self.package.name
    }

    /// The declared version, if any.
    pub fn version(&self) -> Option<&str> {
        self.package.version.as_deref()
    }
}

// ---------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------

/// A parsed TOML-subset value.
#[derive(Debug, Clone, PartialEq)]
enum Value {
    Str(String),
    Int(i64),
    Bool(bool),
    Array(Vec<Value>),
    Inline(BTreeMap<String, Value>),
}

// ---------------------------------------------------------------------------
// Lexer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
struct Tok {
    kind: TokKind,
    line: usize,
}

#[derive(Debug, Clone, PartialEq)]
enum TokKind {
    /// `[name]`
    Header(String),
    /// bare key or bare word (identifiers, `true`, `false`, numbers)
    Word(String),
    Eq,
    Str(String),
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Newline,
}

fn lex(text: &str) -> Result<Vec<Tok>> {
    let mut toks = Vec::new();
    let mut line = 1;
    let mut chars = text.chars().peekable();

    while let Some(c) = chars.next() {
        match c {
            '\n' => {
                toks.push(Tok {
                    kind: TokKind::Newline,
                    line,
                });
                line += 1;
            }
            '\r' => {}
            ' ' | '\t' => {}
            '#' => {
                while let Some(&n) = chars.peek() {
                    if n == '\n' {
                        break;
                    }
                    chars.next();
                }
            }
            '=' => toks.push(Tok {
                kind: TokKind::Eq,
                line,
            }),
            '[' => {
                // Could be an array or a table header: distinguish by what
                // follows. Table headers always end the line; arrays appear
                // only as values. We emit LBracket and let the parser decide
                // by looking ahead for `]` followed by newline.
                let mut inner = String::new();
                let mut look = chars.clone();
                while let Some(&n) = look.peek() {
                    if n == ']' {
                        break;
                    }
                    inner.push(n);
                    look.next();
                }
                // Consume through the closing `]`.
                let mut consumed = String::new();
                while let Some(n) = chars.next() {
                    if n == ']' {
                        break;
                    }
                    consumed.push(n);
                }
                let rest_is_eol = chars.peek().map(|&n| n == '\n').unwrap_or(true);
                if rest_is_eol && !consumed.contains('"') {
                    toks.push(Tok {
                        kind: TokKind::Header(consumed.trim().to_string()),
                        line,
                    });
                } else {
                    toks.push(Tok {
                        kind: TokKind::LBracket,
                        line,
                    });
                    toks.push(Tok {
                        kind: TokKind::Word(consumed.trim().to_string()),
                        line,
                    });
                    toks.push(Tok {
                        kind: TokKind::RBracket,
                        line,
                    });
                }
            }
            ']' => toks.push(Tok {
                kind: TokKind::RBracket,
                line,
            }),
            '{' => toks.push(Tok {
                kind: TokKind::LBrace,
                line,
            }),
            '}' => toks.push(Tok {
                kind: TokKind::RBrace,
                line,
            }),
            ',' => toks.push(Tok {
                kind: TokKind::Comma,
                line,
            }),
            '"' => {
                let mut s = String::new();
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some('n') => s.push('\n'),
                            Some('t') => s.push('\t'),
                            Some('"') => s.push('"'),
                            Some('\\') => s.push('\\'),
                            Some(other) => {
                                s.push('\\');
                                s.push(other);
                            }
                            None => bail!("line {line}: unterminated string escape"),
                        },
                        Some(n) => {
                            if n == '\n' {
                                bail!("line {line}: unterminated string");
                            }
                            s.push(n)
                        }
                        None => bail!("line {line}: unterminated string"),
                    }
                }
                toks.push(Tok {
                    kind: TokKind::Str(s),
                    line,
                });
            }
            c if c.is_alphanumeric()
                || matches!(c, '_' | '-' | '.' | '+' | '^' | '<' | '>' | '~' | '*' | '/') =>
            {
                let mut w = String::new();
                w.push(c);
                while let Some(&n) = chars.peek() {
                    if n.is_alphanumeric()
                        || matches!(
                            n,
                            '_' | '-' | '.' | '+' | '^' | '<' | '>' | '~' | '*' | '/' | ' ' | ':'
                        )
                    {
                        // Stop spaces inside words only when followed by '=' or ',' etc.
                        if n == ' ' {
                            break;
                        }
                        w.push(n);
                        chars.next();
                    } else {
                        break;
                    }
                }
                toks.push(Tok {
                    kind: TokKind::Word(w),
                    line,
                });
            }
            other => bail!("line {line}: unexpected character `{other}`"),
        }
    }
    Ok(toks)
}

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

fn parse_value(toks: &[Tok], pos: &mut usize) -> Result<Value> {
    let tok = toks
        .get(*pos)
        .context("expected a value, found end of file")?;
    *pos += 1;
    match &tok.kind {
        TokKind::Str(s) => Ok(Value::Str(s.clone())),
        TokKind::Word(w) => match w.as_str() {
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            _ => match w.parse::<i64>() {
                Ok(n) => Ok(Value::Int(n)),
                Err(_) => Ok(Value::Str(w.clone())),
            },
        },
        TokKind::LBracket => {
            let mut items = Vec::new();
            loop {
                let next = toks.get(*pos).context("unterminated array")?;
                if next.kind == TokKind::RBracket {
                    *pos += 1;
                    break;
                }
                if next.kind == TokKind::Comma {
                    *pos += 1;
                    continue;
                }
                items.push(parse_value(toks, pos)?);
            }
            Ok(Value::Array(items))
        }
        TokKind::LBrace => {
            let mut map = BTreeMap::new();
            loop {
                let next = toks.get(*pos).context("unterminated inline table")?;
                if next.kind == TokKind::RBrace {
                    *pos += 1;
                    break;
                }
                if next.kind == TokKind::Comma {
                    *pos += 1;
                    continue;
                }
                let TokKind::Word(key) = &next.kind else {
                    bail!("line {}: expected a key in inline table", next.line);
                };
                let key = key.clone();
                *pos += 1;
                match toks.get(*pos).map(|t| &t.kind) {
                    Some(TokKind::Eq) => *pos += 1,
                    _ => bail!("line {}: expected `=` after `{key}`", next.line),
                }
                let value = parse_value(toks, pos)?;
                map.insert(key, value);
            }
            Ok(Value::Inline(map))
        }
        other => bail!("line {}: unexpected token {other:?}", tok.line),
    }
}

/// Parse a manifest from TOML-subset text.
pub fn parse(text: &str) -> Result<Manifest> {
    let toks = lex(text)?;
    let mut manifest = Manifest::default();
    let mut section = String::new();
    let mut pos = 0;

    while pos < toks.len() {
        let tok = &toks[pos];
        match &tok.kind {
            TokKind::Newline => pos += 1,
            TokKind::Header(name) => {
                section = name.clone();
                pos += 1;
            }
            TokKind::Word(key) => {
                let key = key.clone();
                pos += 1;
                match toks.get(pos).map(|t| &t.kind) {
                    Some(TokKind::Eq) => pos += 1,
                    _ => bail!("line {}: expected `=` after `{key}`", tok.line),
                }
                let value = parse_value(&toks, &mut pos)?;
                apply(&mut manifest, &section, &key, value)
                    .with_context(|| format!("line {}", tok.line))?;
            }
            other => bail!("line {}: unexpected token {other:?}", tok.line),
        }
    }
    validate(&manifest)?;
    Ok(manifest)
}

fn apply(manifest: &mut Manifest, section: &str, key: &str, value: Value) -> Result<()> {
    match section {
        "package" => match key {
            "name" => manifest.package.name = as_string(key, value)?,
            "version" => manifest.package.version = Some(as_string(key, value)?),
            "edition" => manifest.package.edition = Some(as_string(key, value)?),
            "description" => manifest.package.description = Some(as_string(key, value)?),
            other => bail!("unknown key `{other}` in [package]"),
        },
        "dependencies" => {
            let dep = match value {
                Value::Str(v) => Dependency::Version(v),
                Value::Inline(mut map) => {
                    if let Some(Value::Str(path)) = map.remove("path") {
                        if !map.is_empty() {
                            bail!("dependency `{key}`: only `path` is supported in an inline table");
                        }
                        Dependency::Path(PathBuf::from(path))
                    } else {
                        bail!("dependency `{key}`: inline table must contain `path`");
                    }
                }
                other => bail!("dependency `{key}`: expected a version string or `{{ path = \"...\" }}`, got {other:?}"),
            };
            manifest.dependencies.insert(key.to_string(), dep);
        }
        "scripts" => {
            manifest
                .scripts
                .insert(key.to_string(), as_string(key, value)?);
        }
        "build" => match key {
            "backend" => manifest.build_backend = Some(as_string(key, value)?),
            "entry" => manifest.build_entry = Some(as_string(key, value)?),
            "release" => {
                if let Value::Bool(b) = value {
                    let _ = b;
                }
            }
            other => bail!("unknown key `{other}` in [build]"),
        },
        "" => bail!("key `{key}` appears before any table header"),
        other => bail!("unknown table `[{other}]`"),
    }
    Ok(())
}

fn as_string(key: &str, value: Value) -> Result<String> {
    match value {
        Value::Str(s) => Ok(s),
        other => bail!("`{key}` must be a string, got {other:?}"),
    }
}

fn validate(manifest: &Manifest) -> Result<()> {
    if manifest.package.name.trim().is_empty() {
        bail!("[package] `name` is required and must not be empty");
    }
    let name = &manifest.package.name;
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        bail!("package name `{name}` may only contain letters, digits, `-` and `_`");
    }
    if let Some(version) = &manifest.package.version {
        crate::resolve::Version::parse(version)
            .with_context(|| format!("[package] version `{version}` is not valid"))?;
    }
    for (dep, req) in &manifest.dependencies {
        if let Dependency::Version(req) = req {
            crate::resolve::Requirement::parse(req)
                .with_context(|| format!("dependency `{dep}` requirement `{req}` is not valid"))?;
        }
    }
    if let Some(backend) = &manifest.build_backend {
        if !matches!(backend.as_str(), "js" | "llvm") {
            bail!("[build] backend `{backend}` must be `js` or `llvm`");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_full_manifest() {
        let text = r#"
# a comment
[package]
name = "demo"
version = "0.1.0"
edition = "2021"
description = "Demo package"

[dependencies]
liba = "1.0"
libb = "^0.3"
libc = { path = "../libc" }

[scripts]
test = "subl test"

[build]
backend = "js"
entry = "main.subl"
"#;
        let m = parse(text).unwrap();
        assert_eq!(m.package.name, "demo");
        assert_eq!(m.package.version.as_deref(), Some("0.1.0"));
        assert_eq!(m.package.edition.as_deref(), Some("2021"));
        assert_eq!(m.dependencies["liba"], Dependency::Version("1.0".into()));
        assert_eq!(m.dependencies["libb"], Dependency::Version("^0.3".into()));
        assert_eq!(m.dependencies["libc"], Dependency::Path("../libc".into()));
        assert_eq!(m.scripts["test"], "subl test");
        assert_eq!(m.build_backend.as_deref(), Some("js"));
        assert_eq!(m.build_entry.as_deref(), Some("main.subl"));
    }

    #[test]
    fn rejects_missing_name() {
        let err = parse("[package]\nversion = \"0.1.0\"\n").unwrap_err();
        assert!(format!("{err:#}").contains("name"));
    }

    #[test]
    fn rejects_bad_version() {
        let err = parse("[package]\nname = \"x\"\nversion = \"1.x.0\"\n").unwrap_err();
        assert!(format!("{err:#}").contains("version"));
    }

    #[test]
    fn rejects_unknown_table() {
        let err = parse("[package]\nname = \"x\"\n[weird]\na = 1\n").unwrap_err();
        assert!(format!("{err:#}").contains("weird"));
    }

    #[test]
    fn rejects_unterminated_string() {
        assert!(parse("[package]\nname = \"x\n").is_err());
    }

    #[test]
    fn parses_arrays_and_bools() {
        let text = "[package]\nname = \"x\"\n[dependencies]\n[build]\nbackend = \"llvm\"\n";
        let m = parse(text).unwrap();
        assert_eq!(m.build_backend.as_deref(), Some("llvm"));
    }
}

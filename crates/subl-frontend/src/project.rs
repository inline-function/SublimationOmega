use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use subl_ir::{
    CstNode, Element, FileId, IrFile, Module, ModuleId, Modules, Mount, NodeId, Sources, Span,
    Syntax, SyntaxKind, Token, TokenId,
};

/// One source file that belongs to a module.
pub struct ProjectFile {
    pub module: String,
    pub relative: String,
    pub text: String,
    pub script: bool,
}

pub struct Project {
    pub files: Vec<ProjectFile>,
    pub mounts: Vec<String>,
    pub trusted: BTreeSet<String>,
}

pub fn load_project(root: &Path) -> Result<Project> {
    if !root.is_dir() {
        bail!("{} 不是目录", root.display());
    }

    let mounts = read_mounts(root)?;
    let mut files = Vec::new();
    let mut seen: BTreeSet<PathBuf> = BTreeSet::new();

    // Mounts are scanned first: a mounted directory owns its files, and its
    // subdirectories become nested modules (`tool.deep`, ...).
    let mut mount_roots: BTreeSet<PathBuf> = BTreeSet::new();
    for (mount, dir) in &mounts {
        if !dir.is_dir() {
            bail!("mount `{mount}` 指向的目录不存在: {}", dir.display());
        }
        if let Ok(canonical) = fs::canonicalize(dir) {
            mount_roots.insert(canonical);
        }
        collect_module_files(root, dir, mount, &mut seen, &mut files)?;
    }

    // Root files and subdirectories are modules too. Directories already
    // exposed by a mount are skipped to avoid duplicate module names.
    collect_root_files(root, &mount_roots, &mut seen, &mut files)?;

    files.sort_by(|a, b| a.relative.cmp(&b.relative));

    let mut trusted = BTreeSet::new();
    for file in &files {
        for (mount, _) in &mounts {
            if mount.as_str() == "stdlib"
                && (file.module == mount.as_str() || file.module.starts_with("stdlib."))
            {
                trusted.insert(file.module.clone());
            }
        }
    }
    let mount_names = mounts.iter().map(|(name, _)| name.clone()).collect();

    Ok(Project {
        files,
        mounts: mount_names,
        trusted,
    })
}

pub fn compile_project(root: &Path) -> Result<IrFile> {
    let project = load_project(root)?;
    if project.files.is_empty() {
        bail!("{} 下没有 .subl 文件", root.display());
    }

    let mut sources = Sources::default();
    let mut ast = crate::parser::Ast::default();
    let mut nodes: Vec<CstNode> = Vec::new();
    let mut tokens: Vec<Token> = Vec::new();
    let mut root_nodes: Vec<NodeId> = Vec::new();
    let mut diags = Vec::new();
    let mut module_files: std::collections::BTreeMap<String, Vec<FileId>> =
        std::collections::BTreeMap::new();

    let mut hasher = blake3::Hasher::new();

    for file in &project.files {
        let file_id = sources.add(&file.relative, &file.text);
        module_files
            .entry(file.module.clone())
            .or_default()
            .push(file_id);

        hasher.update(file.relative.as_bytes());
        hasher.update(b"\0");
        hasher.update(file.text.as_bytes());
        hasher.update(b"\0");

        let lexed = crate::lexer::lex(file_id, &file.text);
        let parsed = if file.script {
            crate::parser::parse_script(file_id, lexed.tokens, lexed.diags)
        } else {
            crate::parser::parse(file_id, lexed.tokens, lexed.diags)
        };

        let node_offset = nodes.len() as u32;
        let token_offset = tokens.len() as u32;

        let mut file_nodes = parsed.nodes;
        for node in &mut file_nodes {
            for child in &mut node.children {
                match child {
                    Element::Node(id) => id.0 += node_offset,
                    Element::Token(id) => id.0 += token_offset,
                }
            }
        }
        let file_root = NodeId(parsed.root.0 + node_offset);

        nodes.extend(file_nodes);
        tokens.extend(parsed.tokens);
        root_nodes.push(file_root);

        let mut file_ast = parsed.ast;
        for fun in &mut file_ast.funs {
            fun.module = file.module.clone();
        }
        for decl in &mut file_ast.structs {
            decl.module = file.module.clone();
        }
        for decl in &mut file_ast.unions {
            decl.module = file.module.clone();
        }
        for decl in &mut file_ast.traits {
            decl.module = file.module.clone();
        }
        for axiom in &mut file_ast.axioms {
            axiom.module = file.module.clone();
        }
        ast.funs.extend(file_ast.funs);
        ast.structs.extend(file_ast.structs);
        ast.unions.extend(file_ast.unions);
        ast.traits.extend(file_ast.traits);
        ast.axioms.extend(file_ast.axioms);
        diags.extend(parsed.diags);
    }

    let root_id = NodeId(nodes.len() as u32);
    nodes.push(CstNode {
        kind: SyntaxKind::Root,
        span: Span::new(FileId(0), 0, 0),
        children: root_nodes.into_iter().map(Element::Node).collect(),
    });
    let syntax = Syntax {
        nodes,
        tokens,
        root: root_id,
    };

    let mut names: BTreeSet<String> = module_files.keys().cloned().collect();
    names.insert(String::new());
    let mut with_prefixes = names.clone();
    for name in &names {
        let mut prefix = name.as_str();
        while let Some(position) = prefix.rfind('.') {
            prefix = &prefix[..position];
            with_prefixes.insert(prefix.to_string());
        }
    }
    let ordered: Vec<String> = with_prefixes.into_iter().collect();
    let ids: BTreeMap<String, ModuleId> = ordered
        .iter()
        .enumerate()
        .map(|(index, name)| (name.clone(), ModuleId(index as u32)))
        .collect();

    let mut modules = Modules {
        modules: ordered
            .iter()
            .map(|name| Module {
                id: ids[name],
                name: name.clone(),
                files: module_files.get(name).cloned().unwrap_or_default(),
            })
            .collect(),
        mounts: Vec::new(),
        entry: None,
    };

    for name in ordered.iter().filter(|name| !name.is_empty()) {
        let (parent, segment) = match name.rfind('.') {
            Some(position) => (&name[..position], &name[position + 1..]),
            None => ("", name.as_str()),
        };
        modules.mounts.push(Mount {
            parent: ids[parent],
            name: segment.to_string(),
            child: ids[name],
        });
    }

    let source_hash = *hasher.finalize().as_bytes();

    Ok(crate::lower::lower(
        source_hash,
        sources,
        syntax,
        ast,
        modules,
        project.trusted,
        diags,
    ))
}

fn read_mounts(root: &Path) -> Result<Vec<(String, PathBuf)>> {
    let path = root.join(".settings");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text =
        fs::read_to_string(&path).with_context(|| format!("读取 {} 失败", path.display()))?;

    let mut mounts: Vec<(String, PathBuf)> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let mut parts = line.split_whitespace();
        if parts.next() == Some("mount") {
            if let Some(name) = parts.next() {
                let dir = match parts.next() {
                    Some(path) => root.join(path),
                    None => root.join(name),
                };
                if !mounts.iter().any(|(existing, _)| existing == name) {
                    mounts.push((name.to_string(), dir));
                }
            }
        }
    }
    Ok(mounts)
}

fn sorted_entries(dir: &Path) -> Result<Vec<fs::DirEntry>> {
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(dir)
        .with_context(|| format!("读取目录 {} 失败", dir.display()))?
        .filter_map(|entry| entry.ok())
        .collect();
    entries.sort_by_key(|entry| entry.path());
    Ok(entries)
}

fn collect_root_files(
    root: &Path,
    mount_roots: &BTreeSet<PathBuf>,
    seen: &mut BTreeSet<PathBuf>,
    out: &mut Vec<ProjectFile>,
) -> Result<()> {
    for entry in sorted_entries(root)? {
        let path = entry.path();
        if path.is_file() {
            if let Some(script) = source_kind(&path) {
                add_file(root, &path, "", script, seen, out)?;
            }
            continue;
        }
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if skip_directory(&name) {
            continue;
        }
        let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if mount_roots.contains(&canonical) {
            continue;
        }
        collect_module_files(root, &path, &name, seen, out)?;
    }
    Ok(())
}

fn collect_module_files(
    root: &Path,
    dir: &Path,
    module: &str,
    seen: &mut BTreeSet<PathBuf>,
    out: &mut Vec<ProjectFile>,
) -> Result<()> {
    for entry in sorted_entries(dir)? {
        let path = entry.path();
        if path.is_file() {
            if let Some(script) = source_kind(&path) {
                add_file(root, &path, module, script, seen, out)?;
            }
            continue;
        }
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if skip_directory(&name) {
            continue;
        }
        let child = if module.is_empty() {
            name
        } else {
            format!("{module}.{name}")
        };
        collect_module_files(root, &path, &child, seen, out)?;
    }
    Ok(())
}

fn add_file(
    root: &Path,
    path: &Path,
    module: &str,
    script: bool,
    seen: &mut BTreeSet<PathBuf>,
    out: &mut Vec<ProjectFile>,
) -> Result<()> {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if !seen.insert(canonical) {
        return Ok(());
    }
    let relative = relative_path(root, path);
    let text = fs::read_to_string(path).with_context(|| format!("读取 {} 失败", path.display()))?;
    out.push(ProjectFile {
        module: module.to_string(),
        relative,
        text,
        script,
    });
    Ok(())
}

fn skip_directory(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "out" | "target" | "node_modules")
}

/// Returns `Some(is_script)` for `.subl` / `.subs` files.
fn source_kind(path: &Path) -> Option<bool> {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("subl") => Some(false),
        Some("subs") => Some(true),
        _ => None,
    }
}

fn relative_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

// Keep TokenId referenced so this module stays obviously tied to the CST arena.
#[allow(dead_code)]
fn _token(_id: TokenId) {}

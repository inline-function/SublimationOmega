use std::collections::BTreeSet;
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
    let mut paths: Vec<(String, PathBuf)> = Vec::new();

    for entry in sorted_entries(root)? {
        let path = entry.path();
        if path.is_file() && extension_is_subl(&path) {
            paths.push((String::new(), path));
        }
    }

    for (mount, dir) in &mounts {
        if !dir.is_dir() {
            bail!("mount `{mount}` 指向的目录不存在: {}", dir.display());
        }
        let mut files = Vec::new();
        collect_subl(dir, &mut files)?;
        for path in files {
            paths.push((mount.clone(), path));
        }
    }

    let mut files = Vec::new();
    for (module, path) in paths {
        let relative = relative_path(root, &path);
        let text =
            fs::read_to_string(&path).with_context(|| format!("读取 {} 失败", path.display()))?;
        files.push(ProjectFile {
            module,
            relative,
            text,
        });
    }
    files.sort_by(|a, b| a.relative.cmp(&b.relative));

    let trusted = mounts
        .iter()
        .filter(|(name, _)| name.as_str() == "stdlib")
        .map(|(name, _)| name.clone())
        .collect();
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
        let parsed = crate::parser::parse(file_id, lexed.tokens, lexed.diags);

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

    let mut modules = Modules {
        modules: vec![Module {
            id: ModuleId(0),
            name: String::new(),
            files: module_files.get("").cloned().unwrap_or_default(),
        }],
        mounts: Vec::new(),
        entry: None,
    };

    for mount in &project.mounts {
        let id = ModuleId(modules.modules.len() as u32);
        modules.modules.push(Module {
            id,
            name: mount.clone(),
            files: module_files.get(mount).cloned().unwrap_or_default(),
        });
        modules.mounts.push(Mount {
            parent: ModuleId(0),
            name: mount.clone(),
            child: id,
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

fn collect_subl(dir: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in sorted_entries(dir)? {
        let path = entry.path();
        if path.is_dir() {
            collect_subl(&path, out)?;
        } else if extension_is_subl(&path) {
            out.push(path);
        }
    }
    Ok(())
}

fn extension_is_subl(path: &Path) -> bool {
    path.extension().map(|ext| ext == "subl").unwrap_or(false)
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

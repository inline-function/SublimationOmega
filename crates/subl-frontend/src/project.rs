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
    pub kernel_modules: Vec<String>,
    /// Proof budget from the project's `.settings` (`budget <ms>`, `steps <n>`).
    pub budget_ms: Option<u64>,
    pub budget_steps: Option<u64>,
}

/// Whether `module` inherits the `kernel` profile from one of the declaring
/// directories. A declaration covers the declaring module and all nested
/// modules (`m` and `m.*`). The root declaration (`""`) covers everything.
pub fn module_has_kernel_profile(module: &str, kernel_modules: &[String]) -> bool {
    kernel_modules.iter().any(|kernel| {
        kernel.is_empty() || module == kernel || module.starts_with(&format!("{kernel}."))
    })
}

pub fn load_project(root: &Path) -> Result<Project> {
    if !root.is_dir() {
        bail!("{} 不是目录", root.display());
    }

    let root_mounts = read_mounts_in(root)?;
    let mut files = Vec::new();
    let mut seen_files: BTreeSet<PathBuf> = BTreeSet::new();
    let mut seen_dirs: BTreeSet<PathBuf> = BTreeSet::new();
    let mut kernel_modules: Vec<String> = Vec::new();

    collect_module_tree(
        root,
        root,
        "",
        &mut seen_dirs,
        &mut seen_files,
        &mut files,
        &mut kernel_modules,
    )?;

    files.sort_by(|a, b| a.relative.cmp(&b.relative));

    let trusted_prefixes: Vec<&str> = root_mounts
        .iter()
        .filter(|(name, _)| name.as_str() == "stdlib")
        .map(|(name, _)| name.as_str())
        .collect();
    let mut trusted = BTreeSet::new();
    for file in &files {
        for prefix in &trusted_prefixes {
            if file.module == *prefix || file.module.starts_with(&format!("{prefix}.")) {
                trusted.insert(file.module.clone());
            }
        }
    }
    let mount_names = root_mounts.iter().map(|(name, _)| name.clone()).collect();
    let (budget_ms, budget_steps) = read_budget_in(root)?;

    Ok(Project {
        files,
        mounts: mount_names,
        trusted,
        kernel_modules,
        budget_ms,
        budget_steps,
    })
}

pub fn compile_project(root: &Path) -> Result<IrFile> {
    let timing = std::env::var_os("SUBL_TIMING").is_some();
    let total_start = std::time::Instant::now();
    let load_start = std::time::Instant::now();
    let project = load_project(root)?;
    crate::config::set_budget(project.budget_ms, project.budget_steps);
    crate::config::event(
        "project",
        format!(
            "{} files budget={}ms steps={}",
            project.files.len(),
            crate::config::budget_ms(),
            crate::config::budget_steps()
        ),
    );
    if timing {
        eprintln!(
            "timing load={:?} files={}",
            load_start.elapsed(),
            project.files.len()
        );
    }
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
    let mut file_ids: Vec<FileId> = Vec::with_capacity(project.files.len());
    for file in &project.files {
        let file_id = sources.add(&file.relative, &file.text);
        file_ids.push(file_id);
        module_files
            .entry(file.module.clone())
            .or_default()
            .push(file_id);

        hasher.update(file.relative.as_bytes());
        hasher.update(b"\0");
        hasher.update(file.text.as_bytes());
        hasher.update(b"\0");
    }

    let parse_start = std::time::Instant::now();
    let parse_one = |index: usize| {
        let file = &project.files[index];
        let file_id = file_ids[index];
        let lexed = crate::lexer::lex(file_id, &file.text);
        if file.script {
            crate::parser::parse_script(file_id, lexed.tokens, lexed.diags)
        } else {
            crate::parser::parse(file_id, lexed.tokens, lexed.diags)
        }
    };

    // Files are independent translation units at this stage. Parse them in
    // parallel and merge in the original order so tokens, nodes, diagnostics and
    // module IDs stay deterministic.
    let parsed_files: Vec<crate::parser::ParseResult> = {
        let total = project.files.len();
        let workers = std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(1)
            .clamp(1, 8)
            .min(total.max(1));
        if workers <= 1 || total < 4 {
            (0..total).map(parse_one).collect()
        } else {
            let chunk = total.div_ceil(workers);
            let mut outputs: Vec<Vec<(usize, crate::parser::ParseResult)>> = Vec::new();
            std::thread::scope(|scope| {
                let handles: Vec<_> = (0..workers)
                    .map(|worker| {
                        let parse_one = &parse_one;
                        scope.spawn(move || {
                            let start = worker * chunk;
                            let end = (start + chunk).min(total);
                            let mut local = Vec::with_capacity(end.saturating_sub(start));
                            for index in start..end {
                                local.push((index, parse_one(index)));
                            }
                            local
                        })
                    })
                    .collect();
                for handle in handles {
                    outputs.push(handle.join().expect("parse worker panicked"));
                }
            });
            outputs
                .sort_by_key(|chunk| chunk.first().map(|(index, _)| *index).unwrap_or(usize::MAX));
            outputs
                .into_iter()
                .flatten()
                .map(|(_, parsed)| parsed)
                .collect()
        }
    };

    for (file, parsed) in project.files.iter().zip(parsed_files) {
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
        for decl in &mut file_ast.aliases {
            decl.module = file.module.clone();
        }
        for decl in &mut file_ast.traits {
            decl.module = file.module.clone();
        }
        for axiom in &mut file_ast.axioms {
            axiom.module = file.module.clone();
        }
        for def in &mut file_ast.defs {
            def.module = file.module.clone();
        }
        for def in &mut file_ast.set_defs {
            def.module = file.module.clone();
        }
        ast.funs.extend(file_ast.funs);
        ast.structs.extend(file_ast.structs);
        ast.unions.extend(file_ast.unions);
        ast.aliases.extend(file_ast.aliases);
        ast.traits.extend(file_ast.traits);
        ast.axioms.extend(file_ast.axioms);
        ast.defs.extend(file_ast.defs);
        ast.set_defs.extend(file_ast.set_defs);
        diags.extend(parsed.diags);
    }
    if timing {
        eprintln!("timing parse={:?}", parse_start.elapsed());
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

    let lower_start = std::time::Instant::now();
    let result = crate::lower::lower(
        source_hash,
        sources,
        syntax,
        ast,
        modules,
        project.trusted,
        project.kernel_modules,
        diags,
    );
    if timing {
        eprintln!("timing lower={:?}", lower_start.elapsed());
        eprintln!("timing total={:?}", total_start.elapsed());
    }
    Ok(result)
}

fn read_mounts_in(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    let path = dir.join(".settings");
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
                let target = match parts.next() {
                    Some(path) => dir.join(path),
                    None => dir.join(name),
                };
                if !mounts.iter().any(|(existing, _)| existing == name) {
                    mounts.push((name.to_string(), target));
                }
            }
        }
    }
    Ok(mounts)
}

fn read_kernel_profile_in(dir: &Path) -> Result<bool> {
    let path = dir.join(".settings");
    if !path.exists() {
        return Ok(false);
    }
    let text =
        fs::read_to_string(&path).with_context(|| format!("读取 {} 失败", path.display()))?;
    Ok(text
        .lines()
        .map(str::trim)
        .any(|line| line == "profile kernel"))
}

/// Read `budget <ms>` / `steps <n>` from the project root `.settings`.
fn read_budget_in(dir: &Path) -> Result<(Option<u64>, Option<u64>)> {
    let path = dir.join(".settings");
    if !path.exists() {
        return Ok((None, None));
    }
    let text =
        fs::read_to_string(&path).with_context(|| format!("读取 {} 失败", path.display()))?;
    let mut budget_ms = None;
    let mut budget_steps = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("budget") => {
                budget_ms = parts.next().and_then(|value| value.parse::<u64>().ok());
            }
            Some("steps") => {
                budget_steps = parts.next().and_then(|value| value.parse::<u64>().ok());
            }
            _ => {}
        }
    }
    Ok((budget_ms, budget_steps))
}

fn sorted_entries(dir: &Path) -> Result<Vec<fs::DirEntry>> {
    let mut entries: Vec<fs::DirEntry> = fs::read_dir(dir)
        .with_context(|| format!("读取目录 {} 失败", dir.display()))?
        .filter_map(|entry| entry.ok())
        .collect();
    entries.sort_by_key(|entry| entry.path());
    Ok(entries)
}

fn collect_module_tree(
    root: &Path,
    dir: &Path,
    module: &str,
    seen_dirs: &mut BTreeSet<PathBuf>,
    seen_files: &mut BTreeSet<PathBuf>,
    out: &mut Vec<ProjectFile>,
    kernel_modules: &mut Vec<String>,
) -> Result<()> {
    let canonical_dir = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    if !seen_dirs.insert(canonical_dir) {
        return Ok(());
    }
    if read_kernel_profile_in(dir)? && !kernel_modules.iter().any(|existing| existing == module) {
        kernel_modules.push(module.to_string());
    }

    let mounts = read_mounts_in(dir)?;
    let mut mounted_targets: BTreeSet<PathBuf> = BTreeSet::new();
    for (name, target) in &mounts {
        if !target.is_dir() {
            bail!("mount `{name}` 指向的目录不存在: {}", target.display());
        }
        if let Ok(canonical) = fs::canonicalize(target) {
            mounted_targets.insert(canonical);
        }
        let child = if module.is_empty() {
            name.clone()
        } else {
            format!("{module}.{name}")
        };
        collect_module_tree(
            root,
            target,
            &child,
            seen_dirs,
            seen_files,
            out,
            kernel_modules,
        )?;
    }

    for entry in sorted_entries(dir)? {
        let path = entry.path();
        if path.is_file() {
            if let Some(script) = source_kind(&path) {
                add_file(root, &path, module, script, seen_files, out)?;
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
        if mounted_targets.contains(&canonical) || seen_dirs.contains(&canonical) {
            continue;
        }
        let child = if module.is_empty() {
            name
        } else {
            format!("{module}.{name}")
        };
        collect_module_tree(
            root,
            &path,
            &child,
            seen_dirs,
            seen_files,
            out,
            kernel_modules,
        )?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kernel_profile_covers_declaring_module_and_children() {
        let kernel = vec!["foundations".to_string()];
        assert!(module_has_kernel_profile("foundations", &kernel));
        assert!(module_has_kernel_profile("foundations.real", &kernel));
        assert!(module_has_kernel_profile("foundations.real.cuts", &kernel));
        assert!(!module_has_kernel_profile("foundationsx", &kernel));
        assert!(!module_has_kernel_profile("app", &kernel));
    }

    #[test]
    fn kernel_profile_root_declaration_covers_every_module() {
        let kernel = vec![String::new()];
        assert!(module_has_kernel_profile("", &kernel));
        assert!(module_has_kernel_profile("anything", &kernel));
        assert!(module_has_kernel_profile("a.b", &kernel));
    }

    #[test]
    fn kernel_profile_nested_declarations_stay_local() {
        let kernel = vec!["app.core".to_string()];
        assert!(module_has_kernel_profile("app.core", &kernel));
        assert!(module_has_kernel_profile("app.core.deep", &kernel));
        assert!(!module_has_kernel_profile("app", &kernel));
        assert!(!module_has_kernel_profile("app.other", &kernel));
        assert!(!module_has_kernel_profile("", &kernel));
    }
}

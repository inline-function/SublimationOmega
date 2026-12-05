//! Compilation, caching and compiler-metadata -> LSP mapping.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{bail, Result};
use lsp_types::{
    Diagnostic as LspDiagnostic, DiagnosticSeverity, DocumentSymbol, NumberOrString, Position,
    Range, SelectionRange, SemanticToken, SemanticTokens, SymbolKind as LspSymbolKind, Url,
};
use subl_frontend::{lexer, lower, parser, project};
use subl_ir::{
    CstNode, DefId, DefInfo, Diagnostic, Element, FileId, FunDef, IrFile, Module, ModuleId,
    Modules, Mount, NodeId, Severity, Sources, Span, SymbolKind, Syntax, SyntaxKind, Token,
    TokenKind, Type, TypeTable,
};

use crate::documents::{DocumentStore, LineIndex, TextDocument};
use crate::uri::{normalize_path, path_key, path_to_uri, source_absolute};

// ---------------------------------------------------------------------------
// Compilation units
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum UnitKey {
    /// One standalone `.subl`/`.subs` file.
    Single { file: PathBuf },
    /// A directory containing `.settings` (mounts participate).
    Project { root: PathBuf },
}

impl UnitKey {
    /// Base path used to resolve compiler source paths.
    pub fn base(&self) -> &Path {
        match self {
            UnitKey::Single { file } => file.parent().unwrap_or(Path::new(".")),
            UnitKey::Project { root } => root,
        }
    }

    pub fn root(&self) -> &Path {
        self.base()
    }

    pub fn contains(&self, path: &Path) -> bool {
        match self {
            UnitKey::Single { file } => path_key(file) == path_key(path),
            UnitKey::Project { root } => {
                let root = path_key(root);
                let path = path_key(path);
                path == root || path.starts_with(&(root + "/"))
            }
        }
    }
}

/// Find the compilation unit for a source file: nearest ancestor with
/// `.settings`, otherwise the file itself.
pub fn unit_for_path(path: &Path, workspace_roots: &[PathBuf]) -> UnitKey {
    let path = normalize_path(path);
    let mut dir = path.parent();
    while let Some(candidate) = dir {
        if candidate.join(".settings").is_file()
            && (workspace_roots.is_empty()
                || workspace_roots
                    .iter()
                    .any(|root| candidate.starts_with(normalize_path(root))))
        {
            return UnitKey::Project {
                root: normalize_path(candidate),
            };
        }
        dir = candidate.parent();
    }
    UnitKey::Single { file: path }
}

#[derive(Clone)]
pub struct AnalysisResult {
    pub ir: Option<Arc<IrFile>>,
    pub error: Option<String>,
}

struct CachedAnalysis {
    result: AnalysisResult,
    stale: bool,
}

#[derive(Default)]
pub struct AnalysisHost {
    cache: HashMap<UnitKey, CachedAnalysis>,
}

impl AnalysisHost {
    pub fn ensure(&mut self, unit: &UnitKey, docs: &DocumentStore) -> AnalysisResult {
        let needs_compile = self
            .cache
            .get(unit)
            .map(|cached| cached.stale)
            .unwrap_or(true);

        if needs_compile {
            let result = compile_unit(unit, docs);
            self.cache.insert(
                unit.clone(),
                CachedAnalysis {
                    result,
                    stale: false,
                },
            );
        }

        self.cache
            .get(unit)
            .map(|cached| cached.result.clone())
            .unwrap_or(AnalysisResult {
                ir: None,
                error: Some("analysis unavailable".to_string()),
            })
    }

    pub fn invalidate_path(&mut self, path: &Path) {
        for (unit, cached) in &mut self.cache {
            if unit.contains(path) {
                cached.stale = true;
            }
        }
    }

    pub fn invalidate_all(&mut self) {
        for cached in self.cache.values_mut() {
            cached.stale = true;
        }
    }

    pub fn cached_units(&self) -> impl Iterator<Item = (&UnitKey, &Arc<IrFile>)> {
        self.cache
            .iter()
            .filter_map(|(unit, cached)| cached.result.ir.as_ref().map(|ir| (unit, ir)))
    }
}

fn compile_unit(unit: &UnitKey, docs: &DocumentStore) -> AnalysisResult {
    match unit {
        UnitKey::Project { root } => {
            let overlay = docs.project_overlay(root);
            match compile_project_with_overlay(root, &overlay) {
                Ok(ir) => AnalysisResult {
                    ir: Some(Arc::new(ir)),
                    error: None,
                },
                Err(error) => AnalysisResult {
                    ir: None,
                    error: Some(format!("{error:#}")),
                },
            }
        }
        UnitKey::Single { file } => {
            let text = match docs.text_for_path(file) {
                Some(text) => text.to_string(),
                None => match std::fs::read_to_string(file) {
                    Ok(text) => text,
                    Err(error) => {
                        return AnalysisResult {
                            ir: None,
                            error: Some(format!("读取 {} 失败: {error}", file.display())),
                        };
                    }
                },
            };
            let name = file
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("input.subl");
            match subl_frontend::compile_source(name, &text) {
                Ok(ir) => AnalysisResult {
                    ir: Some(Arc::new(ir)),
                    error: None,
                },
                Err(error) => AnalysisResult {
                    ir: None,
                    error: Some(format!("{error:#}")),
                },
            }
        }
    }
}

/// Assemble a project from in-memory file contents.
///
/// This mirrors `subl_frontend::compile_project` (the compiler crate does not
/// currently expose an overlay-aware entry point) while reusing its public
/// lexer, parser and lowering APIs.
fn compile_project_with_overlay(root: &Path, overlay: &BTreeMap<String, String>) -> Result<IrFile> {
    let mut project = project::load_project(root)?;
    for file in &mut project.files {
        if let Some(text) = overlay.get(&file.relative) {
            file.text = text.clone();
        }
    }
    if project.files.is_empty() {
        bail!("{} 下没有 .subl 文件", root.display());
    }

    let mut sources = Sources::default();
    let mut ast = parser::Ast::default();
    let mut nodes: Vec<CstNode> = Vec::new();
    let mut tokens: Vec<Token> = Vec::new();
    let mut root_nodes: Vec<NodeId> = Vec::new();
    let mut diags = Vec::new();
    let mut module_files: BTreeMap<String, Vec<FileId>> = BTreeMap::new();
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

        let lexed = lexer::lex(file_id, &file.text);
        let parsed = if file.script {
            parser::parse_script(file_id, lexed.tokens, lexed.diags)
        } else {
            parser::parse(file_id, lexed.tokens, lexed.diags)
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
        for decl in &mut file_ast.aliases {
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
        ast.aliases.extend(file_ast.aliases);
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
    Ok(lower::lower(
        source_hash,
        sources,
        syntax,
        ast,
        modules,
        project.trusted,
        diags,
    ))
}

// ---------------------------------------------------------------------------
// Source/span helpers
// ---------------------------------------------------------------------------

pub fn source_file(ir: &IrFile, unit: &UnitKey, path: &Path) -> Option<FileId> {
    ir.sources
        .files
        .iter()
        .position(|source| path_key(&source_absolute(unit.base(), &source.path)) == path_key(path))
        .map(|index| FileId(index as u32))
}

pub fn source_uri(ir: &IrFile, unit: &UnitKey, file: FileId) -> Option<Url> {
    let source = ir.sources.try_get(file)?;
    path_to_uri(&source_absolute(unit.base(), &source.path))
}

pub fn source_text(ir: &IrFile, file: FileId) -> Option<&str> {
    ir.sources.try_get(file).map(|source| source.text.as_str())
}

pub fn range_for_span(ir: &IrFile, span: Span) -> Option<Range> {
    let text = source_text(ir, span.file)?;
    let index = LineIndex::new(text);
    Some(Range::new(
        index.position_at(text, span.start as usize),
        index.position_at(text, span.end as usize),
    ))
}

pub fn range_in_document(doc: &TextDocument, span: Span) -> Range {
    doc.range_of(span.start as usize, span.end as usize)
}

fn clamp_span(text: &str, span: Span) -> Span {
    let len = text.len() as u32;
    let mut start = span.start.min(len);
    let mut end = span.end.min(len).max(start);
    while start > 0 && !text.is_char_boundary(start as usize) {
        start -= 1;
    }
    while end > start && !text.is_char_boundary(end as usize) {
        end -= 1;
    }
    Span::new(span.file, start, end)
}

// ---------------------------------------------------------------------------
// Diagnostics
// ---------------------------------------------------------------------------

pub fn diagnostics_for_document(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
) -> Vec<LspDiagnostic> {
    let Some(path) = &doc.path else {
        return Vec::new();
    };
    let Some(file) = source_file(ir, unit, path) else {
        return Vec::new();
    };

    let mut diagnostics = Vec::new();
    for diagnostic in &ir.diags {
        let range = match diagnostic.span {
            Some(span) if span.file == file => {
                let span = clamp_span(&doc.text, span);
                range_in_document(doc, span)
            }
            Some(_) => continue,
            None => Range::new(Position::new(0, 0), Position::new(0, 0)),
        };
        diagnostics.push(to_lsp_diagnostic(diagnostic, range));
    }

    diagnostics.sort_by(|left, right| {
        (
            left.range.start.line,
            left.range.start.character,
            left.range.end.line,
            left.range.end.character,
            left.message.clone(),
        )
            .cmp(&(
                right.range.start.line,
                right.range.start.character,
                right.range.end.line,
                right.range.end.character,
                right.message.clone(),
            ))
    });
    diagnostics.dedup();
    diagnostics
}

fn to_lsp_diagnostic(diagnostic: &Diagnostic, range: Range) -> LspDiagnostic {
    let mut message = diagnostic.message.clone();
    for note in &diagnostic.notes {
        message.push_str("\nnote: ");
        message.push_str(note);
    }
    LspDiagnostic {
        range,
        severity: Some(match diagnostic.severity {
            Severity::Error => DiagnosticSeverity::ERROR,
            Severity::Warning => DiagnosticSeverity::WARNING,
            Severity::Note => DiagnosticSeverity::INFORMATION,
        }),
        code: if diagnostic.code.is_empty() {
            None
        } else {
            Some(NumberOrString::String(diagnostic.code.clone()))
        },
        code_description: None,
        source: Some("subl".to_string()),
        message,
        related_information: None,
        tags: None,
        data: None,
    }
}

pub fn compile_error_diagnostic(error: &str) -> LspDiagnostic {
    LspDiagnostic {
        range: Range::new(Position::new(0, 0), Position::new(0, 0)),
        severity: Some(DiagnosticSeverity::ERROR),
        code: Some(NumberOrString::String("LSP-COMPILE".to_string())),
        code_description: None,
        source: Some("subl".to_string()),
        message: error.to_string(),
        related_information: None,
        tags: None,
        data: None,
    }
}

// ---------------------------------------------------------------------------
// Symbol index
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct SymbolInfo {
    pub def: DefId,
    pub name: String,
    pub simple: String,
    pub kind: SymbolKind,
    pub span: Span,
    pub detail: String,
}

pub fn simple_name(name: &str) -> String {
    let mut result = name;
    if let Some(position) = result.rfind("::") {
        result = &result[position + 2..];
    }
    if let Some(position) = result.rfind('.') {
        result = &result[position + 1..];
    }
    result.to_string()
}

pub fn build_symbols(ir: &IrFile) -> Vec<SymbolInfo> {
    let mut symbols: Vec<SymbolInfo> = ir
        .symbols
        .defs
        .iter()
        .map(|def| SymbolInfo {
            def: def.id,
            name: def.name.clone(),
            simple: simple_name(&def.name),
            kind: def.kind,
            span: def.span,
            detail: symbol_detail(ir, def),
        })
        .collect();
    symbols.sort_by(|left, right| {
        (left.span.file.0, left.span.start, left.name.clone()).cmp(&(
            right.span.file.0,
            right.span.start,
            right.name.clone(),
        ))
    });
    symbols
}

pub fn decl_name_span(ir: &IrFile, symbol: &SymbolInfo) -> Span {
    for token in &ir.syntax.tokens {
        if token.span.file != symbol.span.file
            || token.span.start < symbol.span.start
            || token.span.end > symbol.span.end
        {
            continue;
        }
        if let TokenKind::Ident(text) = &token.kind {
            if text == &symbol.simple {
                return token.span;
            }
        }
    }
    symbol.span
}

pub fn declaration_location(
    ir: &IrFile,
    unit: &UnitKey,
    symbol: &SymbolInfo,
) -> Option<lsp_types::Location> {
    let span = decl_name_span(ir, symbol);
    let uri = source_uri(ir, unit, span.file)?;
    let range = range_for_span(ir, span)?;
    Some(lsp_types::Location { uri, range })
}

pub fn symbol_at(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    offset: usize,
) -> Option<SymbolInfo> {
    let lexed = lexer::lex(FileId(0), &doc.text);
    let name = lexed
        .tokens
        .iter()
        .filter(|token| !Syntax::is_trivia(token))
        .find(|token| token.span.start as usize <= offset && offset <= token.span.end as usize)
        .and_then(|token| match &token.kind {
            TokenKind::Ident(name) => Some(name.clone()),
            _ => None,
        })?;

    let symbols = build_symbols(ir);
    let file = doc
        .path
        .as_ref()
        .and_then(|path| source_file(ir, unit, path));

    if let Some(file) = file {
        for symbol in &symbols {
            if symbol.span.file == file {
                let span = decl_name_span(ir, symbol);
                if span.start as usize <= offset && offset <= span.end as usize {
                    return Some(symbol.clone());
                }
            }
        }
    }

    let mut candidates: Vec<&SymbolInfo> = symbols
        .iter()
        .filter(|symbol| symbol.simple == name)
        .collect();
    candidates.sort_by_key(|symbol| {
        let same_file = file.map(|file| symbol.span.file == file).unwrap_or(false);
        let rank = match symbol.kind {
            SymbolKind::Fun => 0,
            SymbolKind::Struct => 1,
            SymbolKind::Union => 2,
            SymbolKind::Alias => 3,
            SymbolKind::Trait => 4,
            _ => 5,
        };
        (!same_file, rank, symbol.span.start)
    });
    candidates.first().map(|symbol| (*symbol).clone())
}

pub fn symbol_at_position(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    position: Position,
) -> Option<SymbolInfo> {
    symbol_at(ir, unit, doc, doc.offset_at(position))
}

pub fn find_name_token<'a>(tokens: &'a [Token], span: Span, name: &str) -> Option<&'a Token> {
    tokens.iter().find(|token| {
        token.span.file == span.file
            && token.span.start >= span.start
            && token.span.end <= span.end
            && matches!(&token.kind, TokenKind::Ident(text) if text == name)
    })
}

pub fn occurrences(
    ir: &IrFile,
    name: &str,
    include_declaration: bool,
    declaration: Option<Span>,
) -> Vec<Span> {
    let mut spans = Vec::new();
    for (index, source) in ir.sources.files.iter().enumerate() {
        let file = FileId(index as u32);
        let lexed = lexer::lex(file, &source.text);
        for token in lexed.tokens {
            if Syntax::is_trivia(&token) {
                continue;
            }
            if let TokenKind::Ident(text) = &token.kind {
                if text != name {
                    continue;
                }
                if !include_declaration && declaration == Some(token.span) {
                    continue;
                }
                spans.push(token.span);
            }
        }
    }
    spans.sort_by_key(|span| (span.file.0, span.start));
    spans.dedup();
    spans
}

// ---------------------------------------------------------------------------
// Type / signature rendering
// ---------------------------------------------------------------------------

pub fn symbol_detail(ir: &IrFile, def: &DefInfo) -> String {
    match def.kind {
        SymbolKind::Fun | SymbolKind::Root => find_fun(ir, def.id)
            .map(|fun| format_fun_signature(ir, fun))
            .unwrap_or_else(|| def.name.clone()),
        SymbolKind::Struct => ir
            .types
            .struct_def(def.id)
            .map(|decl| {
                let fields = decl
                    .fields
                    .iter()
                    .map(|field| {
                        format!(
                            "{}: {}",
                            field.name,
                            format_type(ir, field.ty, &decl.type_params)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("struct {}({fields})", decl.name)
            })
            .unwrap_or_else(|| def.name.clone()),
        SymbolKind::Union => ir
            .types
            .union_def(def.id)
            .map(|decl| {
                let names = decl
                    .type_params
                    .iter()
                    .map(|param| param.name.clone())
                    .collect::<Vec<_>>();
                let members = decl
                    .members
                    .iter()
                    .map(|member| format_type(ir, *member, &names))
                    .collect::<Vec<_>>()
                    .join(" | ");
                format!("type {} = {members}", decl.name)
            })
            .unwrap_or_else(|| def.name.clone()),
        SymbolKind::Alias => ir
            .types
            .alias_def(def.id)
            .map(|decl| {
                let names = decl
                    .type_params
                    .iter()
                    .map(|param| param.name.clone())
                    .collect::<Vec<_>>();
                format!(
                    "type {} = {}",
                    decl.name,
                    format_type(ir, decl.target, &names)
                )
            })
            .unwrap_or_else(|| def.name.clone()),
        SymbolKind::Trait => ir
            .types
            .trait_def(def.id)
            .map(|decl| {
                let members = decl
                    .members
                    .iter()
                    .map(|member| format!("fun {}()", member.name))
                    .collect::<Vec<_>>()
                    .join("; ");
                format!("trait {} {{ {members} }}", decl.name)
            })
            .unwrap_or_else(|| def.name.clone()),
        SymbolKind::Axiom | SymbolKind::Theorem => format!("axiom {}", def.name),
        _ => def.name.clone(),
    }
}

fn find_fun(ir: &IrFile, id: DefId) -> Option<&FunDef> {
    ir.hir.defs.iter().find_map(|def| match def {
        subl_ir::Def::Fun(fun) if fun.id == id => Some(fun),
        _ => None,
    })
}

/// A display signature plus one label per parameter.
pub fn signature_info(ir: &IrFile, symbol: &SymbolInfo) -> Option<(String, Vec<String>)> {
    let fun = find_fun(ir, symbol.def)?;
    let type_params = fun
        .type_params
        .iter()
        .map(|param| param.name.clone())
        .collect::<Vec<_>>();
    let parameters = fun
        .params
        .iter()
        .map(|param| {
            format!(
                "{}: {}",
                param.name,
                format_type(ir, param.ty, &type_params)
            )
        })
        .collect();
    Some((format_fun_signature(ir, fun), parameters))
}

pub fn ident_at_offset(text: &str, offset: usize) -> Option<(String, Range)> {
    let lexed = lexer::lex(FileId(0), text);
    let index = LineIndex::new(text);
    for token in lexed.tokens {
        if Syntax::is_trivia(&token) {
            continue;
        }
        if token.span.start as usize <= offset && offset <= token.span.end as usize {
            if let TokenKind::Ident(name) = token.kind {
                return Some((
                    name,
                    Range::new(
                        index.position_at(text, token.span.start as usize),
                        index.position_at(text, token.span.end as usize),
                    ),
                ));
            }
        }
    }
    None
}

pub fn format_fun_signature(ir: &IrFile, fun: &FunDef) -> String {
    let type_params = fun
        .type_params
        .iter()
        .map(|param| param.name.clone())
        .collect::<Vec<_>>();
    let params = fun
        .params
        .iter()
        .map(|param| {
            format!(
                "{}: {}",
                param.name,
                format_type(ir, param.ty, &type_params)
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let type_suffix = if fun.type_params.is_empty() {
        String::new()
    } else {
        format!(
            "[{}]",
            fun.type_params
                .iter()
                .map(|param| param.name.clone())
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    format!(
        "fun {}{}({}): {}",
        fun.name,
        type_suffix,
        params,
        format_type(ir, fun.ret, &type_params)
    )
}

pub fn format_type(ir: &IrFile, ty_id: subl_ir::TypeId, type_params: &[String]) -> String {
    let types = &ir.types;
    format_type_inner(ir, types, ty_id, type_params, 0)
}

fn format_type_inner(
    ir: &IrFile,
    types: &TypeTable,
    ty_id: subl_ir::TypeId,
    type_params: &[String],
    depth: usize,
) -> String {
    if depth > 12 {
        return "...".to_string();
    }
    let next = depth + 1;
    match types.get(ty_id) {
        Type::Prim(prim) => prim.name().to_string(),
        Type::Named { def, args } => {
            let name = ir
                .symbols
                .defs
                .get(def.index())
                .map(|info| info.name.clone())
                .unwrap_or_else(|| format!("def{}", def.0));
            if args.is_empty() {
                name
            } else {
                format!(
                    "{}[{}]",
                    name,
                    args.iter()
                        .map(|arg| format_type_inner(ir, types, *arg, type_params, next))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
        }
        Type::Tuple(items) => format!(
            "({})",
            items
                .iter()
                .map(|item| format_type_inner(ir, types, *item, type_params, next))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Type::App { func, args } => format!(
            "{}[{}]",
            format_type_inner(ir, types, *func, type_params, next),
            args.iter()
                .map(|arg| format_type_inner(ir, types, *arg, type_params, next))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Type::Forall { body, .. } => {
            format!(
                "forall. {}",
                format_type_inner(ir, types, *body, type_params, next)
            )
        }
        Type::Union(items) => items
            .iter()
            .map(|item| format_type_inner(ir, types, *item, type_params, next))
            .collect::<Vec<_>>()
            .join(" | "),
        Type::Fun { params, ret } => format!(
            "({}) => {}",
            params
                .iter()
                .map(|param| format_type_inner(ir, types, *param, type_params, next))
                .collect::<Vec<_>>()
                .join(", "),
            format_type_inner(ir, types, *ret, type_params, next)
        ),
        Type::Io(inner) => format!(
            "IO[{}]",
            format_type_inner(ir, types, *inner, type_params, next)
        ),
        Type::Param(index) => type_params
            .get(*index as usize)
            .cloned()
            .unwrap_or_else(|| format!("T{index}")),
        Type::Contract { base, .. } => format_type_inner(ir, types, *base, type_params, next),
        Type::Dict(def) => format!("Dict[def{}]", def.0),
    }
}

pub fn expr_type_at(ir: &IrFile, file: FileId, offset: usize) -> Option<(subl_ir::TypeId, Span)> {
    let mut best: Option<(&subl_ir::Expr, Span)> = None;
    for expr in &ir.hir.exprs {
        if expr.span.file != file {
            continue;
        }
        if expr.span.start as usize <= offset && offset <= expr.span.end as usize {
            let width = expr.span.end.saturating_sub(expr.span.start);
            let replace = best
                .map(|(_, span)| width < span.end.saturating_sub(span.start))
                .unwrap_or(true);
            if replace {
                best = Some((expr, expr.span));
            }
        }
    }
    best.map(|(expr, span)| (expr.ty, span))
}

// ---------------------------------------------------------------------------
// Document symbols (AST based)
// ---------------------------------------------------------------------------

pub fn parse_text(path: &Path, text: &str) -> parser::ParseResult {
    let file = FileId(0);
    let lexed = lexer::lex(file, text);
    let script = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension == "subs")
        .unwrap_or(false);
    if script {
        parser::parse_script(file, lexed.tokens, lexed.diags)
    } else {
        parser::parse(file, lexed.tokens, lexed.diags)
    }
}

fn ast_name_span(tokens: &[Token], span: Span, name: &str) -> Span {
    for token in tokens {
        if token.span.file != span.file
            || token.span.start < span.start
            || token.span.end > span.end
        {
            continue;
        }
        if let TokenKind::Ident(text) = &token.kind {
            if text == name {
                return token.span;
            }
        }
    }
    span
}

fn field_name_span(tokens: &[Token], span: Span, name: &str) -> Span {
    let mut previous_was_ident = false;
    for token in tokens {
        if token.span.file != span.file
            || token.span.start < span.start
            || token.span.end > span.end
            || Syntax::is_trivia(token)
        {
            continue;
        }
        match &token.kind {
            TokenKind::Ident(text) if text == name && previous_was_ident => return token.span,
            TokenKind::Ident(_) => previous_was_ident = true,
            TokenKind::Colon => previous_was_ident = false,
            _ => {}
        }
    }
    ast_name_span(tokens, span, name)
}

pub fn document_symbols(doc: &TextDocument) -> Vec<DocumentSymbol> {
    let path = doc
        .path
        .clone()
        .unwrap_or_else(|| PathBuf::from("untitled.subl"));
    let parsed = parse_text(&path, &doc.text);
    let tokens = &parsed.tokens;
    let mut symbols = Vec::new();

    for decl in &parsed.ast.funs {
        let name_span = ast_name_span(tokens, decl.span, &decl.name);
        symbols.push(make_document_symbol(
            doc,
            &decl.name,
            if decl.is_theorem { "theorem" } else { "fun" },
            LspSymbolKind::FUNCTION,
            decl.span,
            name_span,
            Vec::new(),
        ));
    }
    for decl in &parsed.ast.structs {
        let name_span = ast_name_span(tokens, decl.span, &decl.name);
        let children = decl
            .fields
            .iter()
            .map(|field| {
                let span = field_name_span(tokens, decl.span, &field.name);
                make_document_symbol(
                    doc,
                    &field.name,
                    "field",
                    LspSymbolKind::FIELD,
                    span,
                    span,
                    Vec::new(),
                )
            })
            .collect();
        symbols.push(make_document_symbol(
            doc,
            &decl.name,
            "struct",
            LspSymbolKind::STRUCT,
            decl.span,
            name_span,
            children,
        ));
    }
    for decl in &parsed.ast.unions {
        let name_span = ast_name_span(tokens, decl.span, &decl.name);
        let children = decl
            .members
            .iter()
            .filter_map(|member| match &member.kind {
                parser::TypeKindAst::Named(name, _) => {
                    let simple = simple_name(name);
                    Some(make_document_symbol(
                        doc,
                        &simple,
                        "member",
                        LspSymbolKind::ENUM_MEMBER,
                        decl.span,
                        decl.span,
                        Vec::new(),
                    ))
                }
                _ => None,
            })
            .collect();
        symbols.push(make_document_symbol(
            doc,
            &decl.name,
            "union",
            LspSymbolKind::ENUM,
            decl.span,
            name_span,
            children,
        ));
    }
    for decl in &parsed.ast.aliases {
        let name_span = ast_name_span(tokens, decl.span, &decl.name);
        symbols.push(make_document_symbol(
            doc,
            &decl.name,
            "type",
            LspSymbolKind::TYPE_PARAMETER,
            decl.span,
            name_span,
            Vec::new(),
        ));
    }
    for decl in &parsed.ast.traits {
        let name_span = ast_name_span(tokens, decl.span, &decl.name);
        let children = decl
            .members
            .iter()
            .map(|member| {
                let span = ast_name_span(tokens, member.span, &member.name);
                make_document_symbol(
                    doc,
                    &member.name,
                    "member",
                    LspSymbolKind::FUNCTION,
                    member.span,
                    span,
                    Vec::new(),
                )
            })
            .collect();
        symbols.push(make_document_symbol(
            doc,
            &decl.name,
            "trait",
            LspSymbolKind::INTERFACE,
            decl.span,
            name_span,
            children,
        ));
    }
    for axiom in &parsed.ast.axioms {
        symbols.push(make_document_symbol(
            doc,
            "axiom",
            "axiom",
            LspSymbolKind::CONSTANT,
            axiom.span,
            axiom.span,
            Vec::new(),
        ));
    }

    symbols.sort_by_key(|symbol| {
        (
            symbol.selection_range.start.line,
            symbol.selection_range.start.character,
        )
    });
    symbols
}

#[allow(deprecated)]
fn make_document_symbol(
    doc: &TextDocument,
    name: &str,
    detail: &str,
    kind: LspSymbolKind,
    range: Span,
    selection: Span,
    children: Vec<DocumentSymbol>,
) -> DocumentSymbol {
    DocumentSymbol {
        name: name.to_string(),
        detail: Some(detail.to_string()),
        kind,
        tags: None,
        deprecated: None,
        range: range_in_document(doc, range),
        selection_range: range_in_document(doc, selection),
        children: if children.is_empty() {
            None
        } else {
            Some(children)
        },
    }
}

// ---------------------------------------------------------------------------
// Locals (AST walkers)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct LocalInfo {
    pub name: String,
    pub detail: String,
}

#[derive(Clone, Debug)]
pub struct VarInfo {
    pub name: String,
    pub span: Span,
    pub has_type: bool,
}

pub fn locals_in_text(path: &Path, text: &str) -> Vec<LocalInfo> {
    let parsed = parse_text(path, text);
    let mut locals = Vec::new();
    for fun in &parsed.ast.funs {
        for param in &fun.params {
            locals.push(LocalInfo {
                name: param.name.clone(),
                detail: format!("{}: {}", param.name, type_ast_to_string(&param.ty)),
            });
        }
        collect_expr_locals(&fun.body, &mut locals);
    }
    locals
}

pub fn vars_in_text(path: &Path, text: &str) -> Vec<VarInfo> {
    let parsed = parse_text(path, text);
    let mut vars = Vec::new();
    for fun in &parsed.ast.funs {
        collect_expr_vars(&fun.body, &mut vars);
    }
    vars
}

fn collect_expr_locals(expr: &parser::ExprAst, out: &mut Vec<LocalInfo>) {
    match &expr.kind {
        parser::ExprKindAst::Block(stmts) => {
            for stmt in stmts {
                collect_stmt_locals(stmt, out);
            }
        }
        parser::ExprKindAst::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_expr_locals(cond, out);
            collect_expr_locals(then_branch, out);
            if let Some(branch) = else_branch {
                collect_expr_locals(branch, out);
            }
        }
        parser::ExprKindAst::When { scrutinee, arms } => {
            collect_expr_locals(scrutinee, out);
            for arm in arms {
                collect_expr_locals(&arm.body, out);
            }
        }
        parser::ExprKindAst::Lambda { params, body, .. } => {
            if let Some(params) = params {
                for param in params {
                    collect_binding_locals(param, out);
                }
            }
            collect_expr_locals(body, out);
        }
        parser::ExprKindAst::Do(inner)
        | parser::ExprKindAst::With {
            receiver: inner, ..
        } => collect_expr_locals(inner, out),
        parser::ExprKindAst::Call { args, .. } => {
            for arg in args {
                collect_expr_locals(arg, out);
            }
        }
        parser::ExprKindAst::Tuple(items) => {
            for item in items {
                collect_expr_locals(item, out);
            }
        }
        parser::ExprKindAst::BinOp { lhs, rhs, .. } => {
            collect_expr_locals(lhs, out);
            collect_expr_locals(rhs, out);
        }
        parser::ExprKindAst::Field { receiver, .. } => collect_expr_locals(receiver, out),
        parser::ExprKindAst::MethodCall { receiver, args, .. } => {
            collect_expr_locals(receiver, out);
            for arg in args {
                collect_expr_locals(arg, out);
            }
        }
        parser::ExprKindAst::Is { value, .. } => collect_expr_locals(value, out),
        _ => {}
    }
}

fn collect_stmt_locals(stmt: &parser::StmtAst, out: &mut Vec<LocalInfo>) {
    match stmt {
        parser::StmtAst::Var(decl) => {
            if !decl.name.is_empty() && decl.name != "_" {
                out.push(LocalInfo {
                    name: decl.name.clone(),
                    detail: match &decl.ty {
                        Some(ty) => format!("{}: {}", decl.name, type_ast_to_string(ty)),
                        None => decl.name.clone(),
                    },
                });
            }
        }
        parser::StmtAst::Expr(expr) => collect_expr_locals(expr, out),
        parser::StmtAst::Fun(fun) => {
            for param in &fun.params {
                out.push(LocalInfo {
                    name: param.name.clone(),
                    detail: format!("{}: {}", param.name, type_ast_to_string(&param.ty)),
                });
            }
            collect_expr_locals(&fun.body, out);
        }
        _ => {}
    }
}

fn collect_binding_locals(binding: &parser::BindPatternAst, out: &mut Vec<LocalInfo>) {
    match binding {
        parser::BindPatternAst::Name { name, ty } => {
            if name != "_" {
                out.push(LocalInfo {
                    name: name.clone(),
                    detail: match ty {
                        Some(ty) => format!("{name}: {}", type_ast_to_string(ty)),
                        None => name.clone(),
                    },
                });
            }
        }
        parser::BindPatternAst::Tuple { parts, .. } => {
            for part in parts {
                collect_binding_locals(part, out);
            }
        }
    }
}

fn collect_expr_vars(expr: &parser::ExprAst, out: &mut Vec<VarInfo>) {
    match &expr.kind {
        parser::ExprKindAst::Block(stmts) => {
            for stmt in stmts {
                collect_stmt_vars(stmt, out);
            }
        }
        parser::ExprKindAst::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_expr_vars(cond, out);
            collect_expr_vars(then_branch, out);
            if let Some(branch) = else_branch {
                collect_expr_vars(branch, out);
            }
        }
        parser::ExprKindAst::When { scrutinee, arms } => {
            collect_expr_vars(scrutinee, out);
            for arm in arms {
                collect_expr_vars(&arm.body, out);
            }
        }
        parser::ExprKindAst::Lambda { body, .. }
        | parser::ExprKindAst::Do(body)
        | parser::ExprKindAst::With { body, .. } => collect_expr_vars(body, out),
        parser::ExprKindAst::Call { args, .. } | parser::ExprKindAst::Tuple(args) => {
            for arg in args {
                collect_expr_vars(arg, out);
            }
        }
        parser::ExprKindAst::BinOp { lhs, rhs, .. } => {
            collect_expr_vars(lhs, out);
            collect_expr_vars(rhs, out);
        }
        parser::ExprKindAst::Field { receiver, .. } => collect_expr_vars(receiver, out),
        parser::ExprKindAst::MethodCall { receiver, args, .. } => {
            collect_expr_vars(receiver, out);
            for arg in args {
                collect_expr_vars(arg, out);
            }
        }
        parser::ExprKindAst::Is { value, .. } => collect_expr_vars(value, out),
        _ => {}
    }
}

fn collect_stmt_vars(stmt: &parser::StmtAst, out: &mut Vec<VarInfo>) {
    match stmt {
        parser::StmtAst::Var(decl) => {
            if decl.pattern.is_none() && !decl.name.is_empty() && decl.name != "_" {
                out.push(VarInfo {
                    name: decl.name.clone(),
                    span: decl.span,
                    has_type: decl.ty.is_some(),
                });
            }
            collect_expr_vars(&decl.value, out);
        }
        parser::StmtAst::Expr(expr) => collect_expr_vars(expr, out),
        parser::StmtAst::Fun(fun) => collect_expr_vars(&fun.body, out),
        _ => {}
    }
}

pub fn type_ast_to_string(ty: &parser::TypeAst) -> String {
    match &ty.kind {
        parser::TypeKindAst::Prim(prim) => prim.name().to_string(),
        parser::TypeKindAst::Io(inner) => format!("IO[{}]", type_ast_to_string(inner)),
        parser::TypeKindAst::Named(name, args) => {
            if args.is_empty() {
                name.clone()
            } else {
                format!(
                    "{}[{}]",
                    name,
                    args.iter()
                        .map(type_ast_to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
        }
        parser::TypeKindAst::Tuple(items) => format!(
            "({})",
            items
                .iter()
                .map(type_ast_to_string)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        parser::TypeKindAst::Fun { params, ret, .. } => format!(
            "({}) => {}",
            params
                .iter()
                .map(type_ast_to_string)
                .collect::<Vec<_>>()
                .join(", "),
            type_ast_to_string(ret)
        ),
        parser::TypeKindAst::Forall { body, .. } => type_ast_to_string(body),
    }
}

// ---------------------------------------------------------------------------
// Semantic tokens / folding / selection
// ---------------------------------------------------------------------------

pub const SEMANTIC_TOKEN_TYPES: &[&str] = &[
    "namespace",
    "type",
    "struct",
    "enum",
    "interface",
    "function",
    "variable",
    "parameter",
    "property",
    "keyword",
    "string",
    "number",
    "comment",
    "operator",
];

pub const SEMANTIC_TOKEN_MODIFIERS: &[&str] = &["declaration"];

const TOKEN_TYPE_TYPE: u32 = 1;
const TOKEN_TYPE_STRUCT: u32 = 2;
const TOKEN_TYPE_ENUM: u32 = 3;
const TOKEN_TYPE_INTERFACE: u32 = 4;
const TOKEN_TYPE_FUNCTION: u32 = 5;
const TOKEN_TYPE_VARIABLE: u32 = 6;
const TOKEN_TYPE_KEYWORD: u32 = 9;
const TOKEN_TYPE_STRING: u32 = 10;
const TOKEN_TYPE_NUMBER: u32 = 11;
const TOKEN_TYPE_COMMENT: u32 = 12;
const TOKEN_TYPE_OPERATOR: u32 = 13;

fn semantic_type_for_symbol(kind: SymbolKind) -> u32 {
    match kind {
        SymbolKind::Fun | SymbolKind::Root => TOKEN_TYPE_FUNCTION,
        SymbolKind::Struct => TOKEN_TYPE_STRUCT,
        SymbolKind::Union => TOKEN_TYPE_ENUM,
        SymbolKind::Trait => TOKEN_TYPE_INTERFACE,
        SymbolKind::Alias => TOKEN_TYPE_TYPE,
        _ => TOKEN_TYPE_VARIABLE,
    }
}

pub fn semantic_tokens(ir: &IrFile, unit: &UnitKey, doc: &TextDocument) -> SemanticTokens {
    let file = doc
        .path
        .as_ref()
        .and_then(|path| source_file(ir, unit, path));
    let text = match file {
        Some(file) => source_text(ir, file).unwrap_or(&doc.text),
        None => &doc.text,
    };
    let index = LineIndex::new(text);

    let tokens: Vec<Token> = match file {
        Some(file) => {
            let mut tokens: Vec<Token> = ir
                .syntax
                .tokens
                .iter()
                .filter(|token| token.span.file == file)
                .cloned()
                .collect();
            tokens.sort_by_key(|token| token.span.start);
            tokens
        }
        None => lexer::lex(FileId(0), text).tokens,
    };

    let symbols = build_symbols(ir);
    let mut by_name: HashMap<&str, SymbolKind> = HashMap::new();
    let mut declarations: HashSet<u32> = HashSet::new();
    for symbol in &symbols {
        by_name.entry(symbol.simple.as_str()).or_insert(symbol.kind);
        if Some(symbol.span.file) == file {
            declarations.insert(decl_name_span(ir, symbol).start);
        }
    }

    #[derive(Clone, Copy)]
    struct RawToken {
        line: u32,
        start: u32,
        length: u32,
        token_type: u32,
        modifier: u32,
    }

    let mut raw = Vec::new();
    for token in tokens {
        if token.span.start as usize >= text.len() && !matches!(token.kind, TokenKind::Eof) {
            continue;
        }
        let (token_type, modifier) = match &token.kind {
            TokenKind::Whitespace | TokenKind::Newline | TokenKind::Eof | TokenKind::Error(_) => {
                continue;
            }
            TokenKind::Comment => (TOKEN_TYPE_COMMENT, 0),
            TokenKind::Str(_) => (TOKEN_TYPE_STRING, 0),
            TokenKind::Nat(_) | TokenKind::Rat(_) => (TOKEN_TYPE_NUMBER, 0),
            TokenKind::Ident(name) => {
                let declaration = declarations.contains(&token.span.start);
                let token_type = if declaration {
                    by_name
                        .get(name.as_str())
                        .map(|kind| semantic_type_for_symbol(*kind))
                        .unwrap_or(TOKEN_TYPE_VARIABLE)
                } else {
                    by_name
                        .get(name.as_str())
                        .map(|kind| semantic_type_for_symbol(*kind))
                        .unwrap_or(TOKEN_TYPE_VARIABLE)
                };
                (token_type, u32::from(declaration))
            }
            kind if is_keyword(kind) => (TOKEN_TYPE_KEYWORD, 0),
            _ => (TOKEN_TYPE_OPERATOR, 0),
        };

        let start = token.span.start as usize;
        let end = (token.span.end as usize).min(text.len());
        if start >= end {
            continue;
        }
        let start_position = index.position_at(text, start);
        let end_position = index.position_at(text, end);
        for line in start_position.line..=end_position.line {
            let (line_start, line_end) = index.line_bounds(text, line as usize);
            let segment_start = if line == start_position.line {
                start
            } else {
                line_start
            };
            let segment_end = if line == end_position.line {
                end
            } else {
                line_end
            };
            if segment_start >= segment_end || segment_start >= line_end {
                continue;
            }
            let segment_start = segment_start.max(line_start);
            let segment_end = segment_end.min(line_end);
            if segment_start >= segment_end {
                continue;
            }
            let raw_start = index.position_at(text, segment_start);
            let length = text[segment_start..segment_end].encode_utf16().count() as u32;
            if length == 0 {
                continue;
            }
            raw.push(RawToken {
                line: raw_start.line,
                start: raw_start.character,
                length,
                token_type,
                modifier,
            });
        }
    }

    raw.sort_by_key(|token| (token.line, token.start, token.length));
    raw.dedup_by_key(|token| (token.line, token.start, token.length));

    let mut previous_line = 0u32;
    let mut previous_start = 0u32;
    let data = raw
        .into_iter()
        .map(|token| {
            let delta_line = token.line - previous_line;
            let delta_start = if delta_line == 0 {
                token.start - previous_start
            } else {
                token.start
            };
            previous_line = token.line;
            previous_start = token.start;
            SemanticToken {
                delta_line,
                delta_start,
                length: token.length,
                token_type: token.token_type,
                token_modifiers_bitset: token.modifier,
            }
        })
        .collect();

    SemanticTokens {
        result_id: None,
        data,
    }
}

fn is_keyword(kind: &TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Fun
            | TokenKind::Struct
            | TokenKind::Type
            | TokenKind::Trait
            | TokenKind::Axiom
            | TokenKind::Theorem
            | TokenKind::Root
            | TokenKind::Impure
            | TokenKind::Mut
            | TokenKind::Var
            | TokenKind::If
            | TokenKind::Else
            | TokenKind::When
            | TokenKind::Is
            | TokenKind::Do
            | TokenKind::With
            | TokenKind::Apply
            | TokenKind::Run
            | TokenKind::Return
            | TokenKind::By
            | TokenKind::True
            | TokenKind::False
            | TokenKind::Null
            | TokenKind::Forall
            | TokenKind::Exists
            | TokenKind::And
            | TokenKind::Or
            | TokenKind::Implies
            | TokenKind::Iff
            | TokenKind::Not
            | TokenKind::Because
            | TokenKind::Therefore
            | TokenKind::Top
            | TokenKind::Bottom
    )
}

pub fn folding_ranges(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
) -> Vec<lsp_types::FoldingRange> {
    let file = doc
        .path
        .as_ref()
        .and_then(|path| source_file(ir, unit, path));
    let text = match file {
        Some(file) => source_text(ir, file).unwrap_or(&doc.text),
        None => &doc.text,
    };
    let index = LineIndex::new(text);
    let tokens = match file {
        Some(file) => ir
            .syntax
            .tokens
            .iter()
            .filter(|token| token.span.file == file)
            .cloned()
            .collect::<Vec<_>>(),
        None => lexer::lex(FileId(0), text).tokens,
    };

    let mut ranges = BTreeSet::new();
    let mut stack: Vec<u32> = Vec::new();
    for token in &tokens {
        match &token.kind {
            TokenKind::LBrace => stack.push(token.span.start),
            TokenKind::RBrace => {
                if let Some(start) = stack.pop() {
                    add_folding_range(&mut ranges, &index, text, start, token.span.end);
                }
            }
            _ => {}
        }
    }

    for token in &tokens {
        if matches!(&token.kind, TokenKind::Comment) {
            add_folding_range(&mut ranges, &index, text, token.span.start, token.span.end);
        }
    }

    if let Some(file) = file {
        for node in &ir.syntax.nodes {
            if node.span.file == file
                && matches!(
                    node.kind,
                    SyntaxKind::FunDecl
                        | SyntaxKind::StructDecl
                        | SyntaxKind::UnionDecl
                        | SyntaxKind::AliasDecl
                        | SyntaxKind::TraitDecl
                        | SyntaxKind::AxiomDecl
                )
            {
                add_folding_range(&mut ranges, &index, text, node.span.start, node.span.end);
            }
        }
    }

    ranges
        .into_iter()
        .map(|(start_line, end_line)| lsp_types::FoldingRange {
            start_line,
            end_line,
            start_character: None,
            end_character: None,
            kind: None,
            collapsed_text: None,
        })
        .collect()
}

fn add_folding_range(
    out: &mut BTreeSet<(u32, u32)>,
    index: &LineIndex,
    text: &str,
    start: u32,
    end: u32,
) {
    let start_line = index.position_at(text, start as usize).line;
    let end_line = index.position_at(text, end as usize).line;
    if end_line > start_line {
        out.insert((start_line, end_line));
    }
}

pub fn selection_ranges(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    positions: &[Position],
) -> Vec<SelectionRange> {
    let file = doc
        .path
        .as_ref()
        .and_then(|path| source_file(ir, unit, path));
    let Some(file) = file else {
        return positions
            .iter()
            .map(|position| SelectionRange {
                range: Range::new(*position, *position),
                parent: None,
            })
            .collect();
    };

    let parents = cst_parents(ir, file);
    let mut result = Vec::new();
    for position in positions {
        let offset = doc.offset_at(*position);
        let mut chain: Vec<Span> = Vec::new();

        if let Some(token) = ir
            .syntax
            .tokens
            .iter()
            .filter(|token| token.span.file == file && !Syntax::is_trivia(token))
            .find(|token| token.span.start as usize <= offset && offset <= token.span.end as usize)
        {
            chain.push(token.span);
        }

        let mut node = deepest_node(ir, file, offset);
        while let Some(current) = node {
            chain.push(ir.syntax.nodes[current.index()].span);
            node = parents.get(&current).copied();
        }

        chain.reverse();
        chain.dedup();
        let mut selection: Option<SelectionRange> = None;
        for span in chain {
            selection = Some(SelectionRange {
                range: range_in_document(doc, span),
                parent: selection.map(Box::new),
            });
        }
        result.push(selection.unwrap_or(SelectionRange {
            range: Range::new(*position, *position),
            parent: None,
        }));
    }
    result
}

fn cst_parents(ir: &IrFile, file: FileId) -> HashMap<NodeId, NodeId> {
    let mut parents = HashMap::new();
    let mut stack = vec![ir.syntax.root];
    while let Some(node_id) = stack.pop() {
        let node = &ir.syntax.nodes[node_id.index()];
        for child in &node.children {
            if let Element::Node(child_id) = child {
                parents.insert(*child_id, node_id);
                stack.push(*child_id);
            }
        }
    }
    let _ = file;
    parents
}

fn deepest_node(ir: &IrFile, file: FileId, offset: usize) -> Option<NodeId> {
    let mut best: Option<NodeId> = None;
    let mut best_width = u32::MAX;
    for (index, node) in ir.syntax.nodes.iter().enumerate() {
        if node.span.file != file {
            continue;
        }
        if node.span.start as usize <= offset && offset <= node.span.end as usize {
            let width = node.span.end.saturating_sub(node.span.start);
            if width <= best_width {
                best = Some(NodeId(index as u32));
                best_width = width;
            }
        }
    }
    best
}

// ---------------------------------------------------------------------------
// Inlay hints / formatting / call context
// ---------------------------------------------------------------------------

pub fn inlay_hints(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    range: Range,
) -> Vec<lsp_types::InlayHint> {
    let Some(path) = &doc.path else {
        return Vec::new();
    };
    let Some(file) = source_file(ir, unit, path) else {
        return Vec::new();
    };
    let type_params: &[String] = &[];
    let mut hints = Vec::new();
    let start = doc.offset_at(range.start);
    let end = doc.offset_at(range.end);

    for var in vars_in_text(path, &doc.text) {
        if var.has_type {
            continue;
        }
        let var_span = Span::new(file, var.span.start, var.span.end);
        let Some(expr) = ir.hir.exprs.iter().find(|expr| {
            expr.span == var_span && matches!(&expr.kind, subl_ir::ExprKind::VarDecl { .. })
        }) else {
            continue;
        };
        let Some(token) = find_name_token(&ir.syntax.tokens, var_span, &var.name) else {
            continue;
        };
        if (token.span.end as usize) < start || (token.span.start as usize) > end {
            continue;
        }
        let ty = format_type(ir, expr.ty, type_params);
        hints.push(lsp_types::InlayHint {
            position: doc.position_at(token.span.end as usize),
            label: lsp_types::InlayHintLabel::String(format!(": {ty}")),
            kind: Some(lsp_types::InlayHintKind::TYPE),
            text_edits: None,
            tooltip: None,
            padding_left: None,
            padding_right: Some(false),
            data: None,
        });
    }
    hints.sort_by_key(|hint| (hint.position.line, hint.position.character));
    hints
}

pub fn format_document(text: &str) -> Option<String> {
    let body = text
        .lines()
        .map(|line| line.trim_end_matches([' ', '\t', '\r']))
        .collect::<Vec<_>>()
        .join("\n");
    let formatted = if body.trim().is_empty() {
        String::new()
    } else {
        let mut formatted = body;
        while formatted.ends_with("\n\n") {
            formatted.pop();
        }
        if !formatted.ends_with('\n') {
            formatted.push('\n');
        }
        formatted
    };
    if formatted == text {
        None
    } else {
        Some(formatted)
    }
}

/// Find the innermost enclosing call at `offset`.
///
/// Returns the callee identifier and the number of top-level commas seen so
/// far (which is the active parameter index).
pub fn enclosing_call(tokens: &[Token], offset: usize) -> Option<(String, u32)> {
    let significant: Vec<&Token> = tokens
        .iter()
        .filter(|token| !Syntax::is_trivia(token))
        .collect();
    let mut stack: Vec<(Option<String>, u32)> = Vec::new();
    let mut previous_ident: Option<String> = None;

    for token in significant {
        if token.span.start as usize > offset {
            break;
        }
        match &token.kind {
            TokenKind::Ident(name) => previous_ident = Some(name.clone()),
            TokenKind::LParen => {
                stack.push((previous_ident.take(), 0));
            }
            TokenKind::RParen => {
                stack.pop();
            }
            TokenKind::Comma => {
                if let Some((_, count)) = stack.last_mut() {
                    *count += 1;
                }
            }
            _ => {
                if !matches!(token.kind, TokenKind::Dot) {
                    previous_ident = None;
                }
            }
        }
    }

    stack
        .last()
        .and_then(|(callee, count)| callee.clone().map(|callee| (callee, *count)))
}

pub fn document_text(doc: &TextDocument) -> &str {
    &doc.text
}

pub fn line_index(doc: &TextDocument) -> &LineIndex {
    &doc.index
}

// Keep the symbol kind enum tied to lsp-types in one place.
pub fn lsp_symbol_kind(kind: SymbolKind) -> LspSymbolKind {
    match kind {
        SymbolKind::Fun | SymbolKind::Root => LspSymbolKind::FUNCTION,
        SymbolKind::Struct => LspSymbolKind::STRUCT,
        SymbolKind::Union => LspSymbolKind::ENUM,
        SymbolKind::Alias => LspSymbolKind::TYPE_PARAMETER,
        SymbolKind::Trait => LspSymbolKind::INTERFACE,
        SymbolKind::Axiom | SymbolKind::Theorem => LspSymbolKind::CONSTANT,
        _ => LspSymbolKind::VARIABLE,
    }
}

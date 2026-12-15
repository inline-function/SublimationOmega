//! Compilation, caching and compiler-metadata -> LSP mapping.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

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
use crate::incremental::ParseCache;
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
    signature: Option<[u8; 32]>,
    manifest: Option<UnitManifest>,
    /// True when the last invalidation came from an editor document change, so
    /// the on-disk file set is still assumed unchanged and the signature can be
    /// recomputed from the manifest plus buffer overlays.
    document_dirty: bool,
    stale: bool,
}

/// Last diagnostic batch for one document.  `ir` is the address of the cached
/// `Arc<IrFile>`; a recompile produces a new allocation, so pointer identity is
/// a cheap, reliable generation marker.
struct CachedDiagnostics {
    version: i32,
    ir: usize,
    items: Vec<LspDiagnostic>,
}

#[derive(Clone, Debug)]
struct FileManifest {
    relative: String,
    module: String,
    script: bool,
    hash: [u8; 32],
}

#[derive(Clone, Debug)]
struct UnitManifest {
    files: Vec<FileManifest>,
    mounts: Vec<String>,
    trusted: Vec<String>,
}

/// Project-wide analysis cache with a file-level parse cache.
///
/// - A unit is only re-lowered when its content signature changes (so no-op or
///   comment-reverting edits keep the previous IR).
/// - When a project does change, files whose `(id, content hash)` still match a
///   cached parse product skip lexing and parsing entirely.
#[derive(Default)]
pub struct AnalysisHost {
    cache: HashMap<UnitKey, CachedAnalysis>,
    parse_cache: ParseCache,
    diagnostics: HashMap<String, CachedDiagnostics>,
}

impl AnalysisHost {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ensure(&mut self, unit: &UnitKey, docs: &DocumentStore) -> AnalysisResult {
        let needs_compile = self
            .cache
            .get(unit)
            .map(|cached| cached.stale)
            .unwrap_or(true);

        if !needs_compile {
            return self.cached_result(unit);
        }

        let start = Instant::now();
        if let Some(result) = self.fast_signature_reuse(unit, docs) {
            let micros = start.elapsed().as_micros();
            self.parse_cache.stats.signature_reuses += 1;
            self.parse_cache.stats.last_compile_micros = micros;
            if let Some(cached) = self.cache.get_mut(unit) {
                cached.stale = false;
                cached.document_dirty = false;
            }
            if self.parse_cache.timing {
                eprintln!("subl-lsp: analysis {unit:?} {micros}us fast-signature-reuse");
            }
            return result;
        }

        let previous = self.cache.get(unit).and_then(|cached| cached.signature);
        let (result, signature, manifest) = self.compile(unit, docs, previous);
        let micros = start.elapsed().as_micros();
        self.parse_cache.stats.last_compile_micros = micros;
        if self.parse_cache.timing {
            eprintln!(
                "subl-lsp: analysis {unit:?} {}us {}",
                micros,
                self.parse_cache.stats.report()
            );
        }
        self.cache.insert(
            unit.clone(),
            CachedAnalysis {
                result: result.clone(),
                signature,
                manifest,
                document_dirty: false,
                stale: false,
            },
        );
        result
    }

    fn fast_signature_reuse(&self, unit: &UnitKey, docs: &DocumentStore) -> Option<AnalysisResult> {
        let cached = self.cache.get(unit)?;
        if !cached.document_dirty {
            return None;
        }
        let UnitKey::Project { root } = unit else {
            return None;
        };
        let manifest = cached.manifest.as_ref()?;
        let signature = manifest_signature(root, manifest, docs);
        (Some(signature) == cached.signature).then(|| cached.result.clone())
    }

    fn cached_result(&self, unit: &UnitKey) -> AnalysisResult {
        self.cache
            .get(unit)
            .map(|cached| cached.result.clone())
            .unwrap_or(AnalysisResult {
                ir: None,
                error: Some("analysis unavailable".to_string()),
            })
    }

    fn compile(
        &mut self,
        unit: &UnitKey,
        docs: &DocumentStore,
        previous: Option<[u8; 32]>,
    ) -> (AnalysisResult, Option<[u8; 32]>, Option<UnitManifest>) {
        match unit {
            UnitKey::Project { root } => self.compile_project(root, docs, previous),
            UnitKey::Single { file } => {
                let (result, signature) = self.compile_single(file, docs, previous);
                (result, signature, None)
            }
        }
    }

    fn compile_project(
        &mut self,
        root: &Path,
        docs: &DocumentStore,
        previous: Option<[u8; 32]>,
    ) -> (AnalysisResult, Option<[u8; 32]>, Option<UnitManifest>) {
        let mut project = match project::load_project(root) {
            Ok(project) => project,
            Err(error) => {
                return (
                    AnalysisResult {
                        ir: None,
                        error: Some(format!("{error:#}")),
                    },
                    None,
                    None,
                )
            }
        };
        let overlay = docs.project_overlay(root);
        for file in &mut project.files {
            if let Some(text) = overlay.get(&file.relative) {
                file.text = text.clone();
            }
        }
        if project.files.is_empty() {
            return (
                AnalysisResult {
                    ir: None,
                    error: Some(format!("{} 下没有 .subl 文件", root.display())),
                },
                None,
                None,
            );
        }

        let (signature, manifest) = project_signature(root, &project);
        if previous == Some(signature) {
            self.parse_cache.stats.signature_reuses += 1;
            if let Some(cached) = self.cache.get(&UnitKey::Project {
                root: normalize_path(root),
            }) {
                return (cached.result.clone(), Some(signature), Some(manifest));
            }
        }

        self.parse_cache.stats.units_compiled += 1;
        let (result, lower_micros) =
            compile_project_with_cache(project, signature, &mut self.parse_cache);
        self.parse_cache.stats.last_lower_micros = lower_micros;
        self.parse_cache.stats.total_lower_micros += lower_micros;
        (result, Some(signature), Some(manifest))
    }

    fn compile_single(
        &mut self,
        file: &Path,
        docs: &DocumentStore,
        previous: Option<[u8; 32]>,
    ) -> (AnalysisResult, Option<[u8; 32]>) {
        let text = match docs.text_for_path(file) {
            Some(text) => text.to_string(),
            None => match std::fs::read_to_string(file) {
                Ok(text) => text,
                Err(error) => {
                    return (
                        AnalysisResult {
                            ir: None,
                            error: Some(format!("读取 {} 失败: {error}", file.display())),
                        },
                        None,
                    )
                }
            },
        };
        let signature = single_signature(&text);
        if previous == Some(signature) {
            self.parse_cache.stats.signature_reuses += 1;
            if let Some(cached) = self.cache.get(&UnitKey::Single {
                file: normalize_path(file),
            }) {
                return (cached.result.clone(), Some(signature));
            }
        }

        self.parse_cache.stats.units_compiled += 1;
        let script = file
            .extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension == "subs")
            .unwrap_or(false);
        let parsed = self.parse_cache.parse_file(FileId(0), &text, script);
        let syntax = Syntax {
            tokens: parsed.tokens,
            nodes: parsed.nodes,
            root: parsed.root,
        };
        let mut modules = Modules::single("");
        modules.modules[0].files.push(FileId(0));
        let source_hash = *blake3::hash(text.as_bytes()).as_bytes();
        let start = Instant::now();
        let ir = lower::lower(
            source_hash,
            {
                let mut sources = Sources::default();
                sources.add(
                    file.file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("input.subl"),
                    &text,
                );
                sources
            },
            syntax,
            parsed.ast,
            modules,
            BTreeSet::new(),
            Vec::new(),
            parsed.diags,
        );
        let lower_micros = start.elapsed().as_micros();
        self.parse_cache.stats.lowerings += 1;
        self.parse_cache.stats.last_lower_micros = lower_micros;
        self.parse_cache.stats.total_lower_micros += lower_micros;
        (
            AnalysisResult {
                ir: Some(Arc::new(ir)),
                error: None,
            },
            Some(signature),
        )
    }

    pub fn invalidate_path(&mut self, path: &Path) {
        let is_settings = path
            .file_name()
            .and_then(|name| name.to_str())
            .map(|name| name == ".settings")
            .unwrap_or(false);
        for (unit, cached) in &mut self.cache {
            let affected = if is_settings {
                unit.contains(path) || path.starts_with(unit.root())
            } else {
                unit.contains(path)
            };
            if affected {
                cached.stale = true;
                cached.document_dirty = false;
            }
        }
    }

    /// Invalidate from an editor buffer change: the on-disk file set is assumed
    /// unchanged, enabling a manifest-only signature check.
    pub fn invalidate_document(&mut self, path: &Path) {
        for (unit, cached) in &mut self.cache {
            if unit.contains(path) {
                cached.stale = true;
                cached.document_dirty = true;
            }
        }
    }

    pub fn invalidate_all(&mut self) {
        for cached in self.cache.values_mut() {
            cached.stale = true;
            cached.document_dirty = false;
        }
    }

    pub fn stats(&self) -> &crate::incremental::AnalysisStats {
        &self.parse_cache.stats
    }

    /// Diagnostics for one document, reused while both its version and the
    /// compiled IR allocation are unchanged.  This keeps repeated pull
    /// diagnostics and republishes from recomputing the batch.
    pub fn diagnostics_for(
        &mut self,
        ir: &Arc<IrFile>,
        unit: &UnitKey,
        docs: &DocumentStore,
        uri: &Url,
    ) -> Vec<LspDiagnostic> {
        let Some(doc) = docs.get(uri) else {
            return Vec::new();
        };
        let key = uri.to_string();
        let ir_id = Arc::as_ptr(ir) as usize;
        if let Some(entry) = self.diagnostics.get(&key) {
            if entry.version == doc.version && entry.ir == ir_id {
                self.parse_cache.stats.diagnostic_hits += 1;
                return entry.items.clone();
            }
        }
        let items = diagnostics_for_document(ir, unit, doc);
        self.parse_cache.stats.diagnostic_computes += 1;
        if self.diagnostics.len() > 512 {
            self.diagnostics.clear();
        }
        self.diagnostics.insert(
            key,
            CachedDiagnostics {
                version: doc.version,
                ir: ir_id,
                items: items.clone(),
            },
        );
        items
    }

    /// Drop cached diagnostics for a closed document.
    pub fn forget_diagnostics(&mut self, uri: &Url) {
        self.diagnostics.remove(uri.as_str());
    }

    pub fn reset_stats(&mut self) {
        self.parse_cache.stats = crate::incremental::AnalysisStats::default();
    }

    pub fn parse_cache_len(&self) -> usize {
        self.parse_cache.len()
    }

    pub fn cached_units(&self) -> impl Iterator<Item = (&UnitKey, &Arc<IrFile>)> {
        self.cache
            .iter()
            .filter_map(|(unit, cached)| cached.result.ir.as_ref().map(|ir| (unit, ir)))
    }
}

fn single_signature(text: &str) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"subl-lsp-single-v1\0");
    hasher.update(text.as_bytes());
    *hasher.finalize().as_bytes()
}

fn project_signature(root: &Path, project: &project::Project) -> ([u8; 32], UnitManifest) {
    let mut files: Vec<&project::ProjectFile> = project.files.iter().collect();
    files.sort_by(|left, right| left.relative.cmp(&right.relative));
    let files = files
        .into_iter()
        .map(|file| FileManifest {
            relative: file.relative.clone(),
            module: file.module.clone(),
            script: file.script,
            hash: *blake3::hash(file.text.as_bytes()).as_bytes(),
        })
        .collect::<Vec<_>>();
    let manifest = UnitManifest {
        files,
        mounts: project.mounts.clone(),
        trusted: project.trusted.iter().cloned().collect(),
    };
    let signature = manifest_signature(root, &manifest, &DocumentStore::default());
    (signature, manifest)
}

fn manifest_signature(root: &Path, manifest: &UnitManifest, docs: &DocumentStore) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"subl-lsp-project-v2\0");
    let overlay = docs.project_overlay(root);
    for file in &manifest.files {
        hasher.update(file.relative.as_bytes());
        hasher.update(b"\0");
        hasher.update(file.module.as_bytes());
        hasher.update(b"\0");
        hasher.update(&[u8::from(file.script)]);
        let hash = overlay
            .get(&file.relative)
            .map(|text| *blake3::hash(text.as_bytes()).as_bytes())
            .unwrap_or(file.hash);
        hasher.update(&hash);
        hasher.update(b"\0");
    }
    for mount in &manifest.mounts {
        hasher.update(b"mount\0");
        hasher.update(mount.as_bytes());
        hasher.update(b"\0");
    }
    for trusted in &manifest.trusted {
        hasher.update(b"trusted\0");
        hasher.update(trusted.as_bytes());
        hasher.update(b"\0");
    }
    hasher.update(b"settings\0");
    if let Ok(text) = std::fs::read(root.join(".settings")) {
        hasher.update(&text);
    }
    *hasher.finalize().as_bytes()
}

fn compile_project_with_cache(
    project: project::Project,
    signature: [u8; 32],
    cache: &mut ParseCache,
) -> (AnalysisResult, u128) {
    let mut sources = Sources::default();
    let mut ast = parser::Ast::default();
    let mut nodes: Vec<CstNode> = Vec::new();
    let mut tokens: Vec<Token> = Vec::new();
    let mut root_nodes: Vec<NodeId> = Vec::new();
    let mut diags = Vec::new();
    let mut module_files: BTreeMap<String, Vec<FileId>> = BTreeMap::new();
    let parse_start = Instant::now();

    for file in &project.files {
        let file_id = sources.add(&file.relative, &file.text);
        module_files
            .entry(file.module.clone())
            .or_default()
            .push(file_id);

        let parsed = cache.parse_file(file_id, &file.text, file.script);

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
    cache.stats.last_parse_micros = parse_start.elapsed().as_micros();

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

    let source_hash = signature;
    let lower_start = Instant::now();
    let ir = lower::lower(
        source_hash,
        sources,
        syntax,
        ast,
        modules,
        project.trusted,
        project.kernel_modules,
        diags,
    );
    let lower_micros = lower_start.elapsed().as_micros();
    cache.stats.lowerings += 1;
    (
        AnalysisResult {
            ir: Some(Arc::new(ir)),
            error: None,
        },
        lower_micros,
    )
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
        let mut lsp = to_lsp_diagnostic(diagnostic, range);
        if matches!(
            diagnostic.code.as_str(),
            "E-CANNOT-PROVE" | "E-STRATEGY-FAIL"
        ) {
            if let Some(state) = crate::context::proof_state(ir, unit, doc, range.start) {
                if let Some(goal) = &state.goal {
                    lsp.message.push_str("\n\ngoal: ");
                    lsp.message.push_str(&goal.text);
                    lsp.related_information = Some(vec![lsp_types::DiagnosticRelatedInformation {
                        location: lsp_types::Location {
                            uri: doc.uri.clone(),
                            range: goal.range,
                        },
                        message: "current proof goal".to_string(),
                    }]);
                }
                let mut context: Vec<String> = state.preconditions.clone();
                context.extend(
                    state
                        .hypotheses
                        .iter()
                        .map(|hypothesis| format!("{}: {}", hypothesis.kind, hypothesis.text)),
                );
                context.extend(
                    state
                        .locals
                        .iter()
                        .map(|local| format!("{}: {}", local.kind, local.text)),
                );
                context.sort();
                context.dedup();
                if !context.is_empty() {
                    lsp.message.push_str("\ncontext:");
                    for item in context.iter().take(8) {
                        lsp.message.push_str("\n  ");
                        lsp.message.push_str(item);
                    }
                    if context.len() > 8 {
                        lsp.message.push_str("\n  …");
                    }
                }
            }
        }
        diagnostics.push(lsp);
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

// ---------------------------------------------------------------------------
// Proof bindings (axiom / @theorem / strategy / quantifier / witness names)
//
// Proof statements introduce bindings that are not HIR defs: `axiom p`,
// `@theorem fun h(...)`, `#simp[...]`, `∀ n. …` / `∃ n. …` binders and
// `∃ x = e, … . prop` witnesses. The LSP resolves hover/definition/
// references on those names through this table.

/// A proof binding and the source span of its declaration identifier.
#[derive(Clone, Debug)]
pub struct ProofBinding {
    pub name: String,
    pub kind: SymbolKind,
    pub span: Span,
    pub detail: String,
    pub label: &'static str,
}

fn next_significant(tokens: &[Token], from: usize) -> Option<usize> {
    for (index, token) in tokens.iter().enumerate().skip(from + 1) {
        if !Syntax::is_trivia(token) {
            return Some(index);
        }
    }
    None
}

fn identifier_at(tokens: &[Token], index: usize) -> Option<String> {
    match &tokens.get(index)?.kind {
        TokenKind::Ident(name) => Some(name.clone()),
        _ => None,
    }
}

/// Collect the proof bindings declared in the file's token stream.
pub fn proof_bindings(ir: &IrFile) -> Vec<ProofBinding> {
    let tokens = &ir.syntax.tokens;
    let mut bindings: Vec<ProofBinding> = Vec::new();
    for index in 0..tokens.len() {
        let Some(token) = tokens.get(index) else {
            continue;
        };
        let (kind, label, detail_prefix) = match &token.kind {
            TokenKind::Axiom => (SymbolKind::Axiom, "axiom", "axiom"),
            TokenKind::Hash => (SymbolKind::Builtin, "strategy", "strategy"),
            TokenKind::Forall | TokenKind::Exists => (SymbolKind::Builtin, "quantifier", "quantifier"),
            TokenKind::Theorem => (SymbolKind::Theorem, "theorem", "theorem"),
            _ => continue,
        };
        if matches!(&token.kind, TokenKind::Theorem) {
            // `@theorem` is followed (after `fun`) by the declared name.
            let Some(fun_index) = next_significant(tokens, index) else {
                continue;
            };
            if !matches!(tokens.get(fun_index).map(|t| &t.kind), Some(TokenKind::Fun)) {
                continue;
            }
            let Some(name_index) = next_significant(tokens, fun_index) else {
                continue;
            };
            let Some(name) = identifier_at(tokens, name_index) else {
                continue;
            };
            bindings.push(ProofBinding {
                name: name.clone(),
                kind,
                span: tokens[name_index].span,
                detail: format!("{detail_prefix} `{name}`"),
                label,
            });
            continue;
        }
        let Some(name_index) = next_significant(tokens, index) else {
            continue;
        };
        let Some(name) = identifier_at(tokens, name_index) else {
            continue;
        };
        bindings.push(ProofBinding {
            name: name.clone(),
            kind,
            span: tokens[name_index].span,
            detail: format!("{detail_prefix} `{name}`"),
            label,
        });
    }
    bindings
}

fn span_contains_offset(span: Span, offset: usize) -> bool {
    span.start as usize <= offset && offset <= span.end as usize
}

fn token_at_offset(tokens: &[Token], offset: usize) -> Option<&Token> {
    tokens
        .iter()
        .find(|token| {
            !Syntax::is_trivia(token) && (token.span.start as usize) <= offset && offset <= token.span.end as usize
        })
}

/// Find the proof binding for the offset: either the identifier under the
/// cursor (so references to a binding resolve to its declaration) or the
/// binding whose declaration span contains the offset.
pub fn proof_binding_at(ir: &IrFile, offset: usize) -> Option<ProofBinding> {
    let bindings = proof_bindings(ir);
    if let Some(token) = token_at_offset(&ir.syntax.tokens, offset) {
        if let TokenKind::Ident(name) = &token.kind {
            if let Some(binding) = bindings.iter().find(|binding| binding.name == *name) {
                return Some(binding.clone());
            }
        }
    }
    bindings
        .into_iter()
        .find(|binding| span_contains_offset(binding.span, offset))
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
    // Prefer the already-parsed token stream of the document's file; only
    // fall back to a fresh lex when the file is unknown.
    let file = doc
        .path
        .as_ref()
        .and_then(|path| source_file(ir, unit, path));
    let name = if let Some(file) = &file {
        ir.syntax
            .tokens
            .iter()
            .find(|token| {
                token.span.file == *file
                    && !Syntax::is_trivia(token)
                    && (token.span.start as usize) <= offset
                    && offset <= token.span.end as usize
            })
            .and_then(|token| match &token.kind {
                TokenKind::Ident(name) => Some(name.clone()),
                _ => None,
            })
    } else {
        let lexed = lexer::lex(FileId(0), &doc.text);
        lexed.tokens
            .iter()
            .find(|token| {
                !Syntax::is_trivia(token) && (token.span.start as usize) <= offset && offset <= token.span.end as usize
            })
            .and_then(|token| match &token.kind {
                TokenKind::Ident(name) => Some(name.clone()),
                _ => None,
            })
    };
    let name = name?;

    let symbols = build_symbols(ir);

    if let Some(file) = file.as_ref() {
        for symbol in &symbols {
            if symbol.span.file == *file {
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
    // Scan the already-parsed token stream instead of re-lexing every file.
    let mut spans = Vec::new();
    for token in &ir.syntax.tokens {
        if Syntax::is_trivia(token) {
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

/// Public accessor used by type-aware feature handlers.
pub fn fun_def(ir: &IrFile, id: DefId) -> Option<&FunDef> {
    find_fun(ir, id)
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
        parser::TypeKindAst::Union(members) => members
            .iter()
            .map(type_ast_to_string)
            .collect::<Vec<_>>()
            .join(" | "),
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
    let mut by_name: HashMap<String, SymbolKind> = HashMap::new();
    let mut declarations: HashSet<u32> = HashSet::new();
    for symbol in &symbols {
        by_name.entry(symbol.simple.clone()).or_insert(symbol.kind);
        if Some(symbol.span.file) == file {
            declarations.insert(decl_name_span(ir, symbol).start);
        }
    }
    // Proof bindings (`axiom p`, `@theorem fun h`, `#simp`, `∀ n. …`,
    // `∃ x = … . …`) are declarations too.
    for binding in proof_bindings(ir) {
        by_name.entry(binding.name.clone()).or_insert(binding.kind);
        if Some(binding.span.file) == file {
            declarations.insert(binding.span.start);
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
            | TokenKind::Def
            | TokenKind::Defset
            | TokenKind::Opaque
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
            | TokenKind::Diverges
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
            | TokenKind::Arrow
            | TokenKind::FatArrow
            | TokenKind::Colon
            | TokenKind::ColonColon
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

    let within = |span: Span| (span.end as usize) >= start && (span.start as usize) <= end;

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
        if !within(token.span) {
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

    // Parameter-name and constructor-field hints at call sites.
    let mut seen = HashSet::new();
    for expr in &ir.hir.exprs {
        if expr.span.file != file || !within(expr.span) {
            continue;
        }
        let (params, args): (Vec<String>, Vec<(usize, subl_ir::ExprId)>) = match &expr.kind {
            subl_ir::ExprKind::Call {
                callee: subl_ir::Callee::Def(def),
                args,
            } => {
                let Some(fun) = fun_def(ir, *def) else {
                    continue;
                };
                let names: Vec<String> = fun.params.iter().map(|p| p.name.clone()).collect();
                let skip = usize::from(names.first().map(String::as_str) == Some("self"));
                (
                    names,
                    args.iter()
                        .enumerate()
                        .map(|(index, arg)| (skip + index, *arg))
                        .collect(),
                )
            }
            subl_ir::ExprKind::MethodCall {
                args, resolution, ..
            } => {
                let def = match resolution {
                    subl_ir::MethodResolution::Extension(def)
                    | subl_ir::MethodResolution::Trait(def) => *def,
                };
                let Some(fun) = fun_def(ir, def) else {
                    continue;
                };
                let names: Vec<String> = fun.params.iter().map(|p| p.name.clone()).collect();
                (
                    names,
                    args.iter()
                        .enumerate()
                        .map(|(index, arg)| (1 + index, *arg))
                        .collect(),
                )
            }
            subl_ir::ExprKind::Struct { def, args } => {
                let Some(decl) = ir.types.struct_def(*def) else {
                    continue;
                };
                let names: Vec<String> = decl.fields.iter().map(|f| f.name.clone()).collect();
                (
                    names,
                    args.iter()
                        .enumerate()
                        .map(|(index, arg)| (index, *arg))
                        .collect(),
                )
            }
            _ => continue,
        };
        for (param_index, arg) in args {
            let Some(param_name) = params.get(param_index) else {
                continue;
            };
            let Some(arg_expr) = ir.hir.exprs.get(arg.index()) else {
                continue;
            };
            if let subl_ir::ExprKind::Var(name) = &arg_expr.kind {
                if name == param_name {
                    continue;
                }
            }
            let position = doc.position_at(arg_expr.span.start as usize);
            if !seen.insert((position.line, position.character, param_name.clone())) {
                continue;
            }
            hints.push(lsp_types::InlayHint {
                position,
                label: lsp_types::InlayHintLabel::String(format!("{param_name}:")),
                kind: Some(lsp_types::InlayHintKind::PARAMETER),
                text_edits: None,
                tooltip: None,
                padding_left: None,
                padding_right: Some(false),
                data: None,
            });
        }
    }

    // `$n` / `$` contract-parameter mapping.
    for token in &ir.syntax.tokens {
        if token.span.file != file || !within(token.span) {
            continue;
        }
        let index = match token.kind {
            subl_ir::TokenKind::DollarIndex(index) => index as usize,
            subl_ir::TokenKind::Dollar => 1,
            _ => continue,
        };
        if index == 0 {
            continue;
        }
        let Some(fun) = ir.hir.defs.iter().find_map(|def| match def {
            subl_ir::Def::Fun(fun)
                if fun.span.file == file
                    && fun.span.start <= token.span.start
                    && token.span.end <= fun.span.end =>
            {
                Some(fun)
            }
            _ => None,
        }) else {
            continue;
        };
        let Some(param) = fun.params.get(index - 1) else {
            continue;
        };
        let position = doc.position_at(token.span.end as usize);
        if !seen.insert((position.line, position.character, param.name.clone())) {
            continue;
        }
        hints.push(lsp_types::InlayHint {
            position,
            label: lsp_types::InlayHintLabel::String(format!(" → {}", param.name)),
            kind: Some(lsp_types::InlayHintKind::PARAMETER),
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn make_project(files: usize) -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join(".settings"), "// test project\n").expect("settings");
        for index in 0..files {
            let source = format!(
                "fun f{index}(x: Nat, y: Nat): Nat = x + y\n\nfun g{index}(): Nat = f{index}({index}, {index})\n"
            );
            std::fs::write(dir.path().join(format!("m{index}.subl")), source)
                .expect("write source");
        }
        dir
    }

    #[test]
    fn parse_cache_reuses_unchanged_files_and_skips_noop_compiles() {
        let dir = make_project(12);
        let unit = UnitKey::Project {
            root: normalize_path(dir.path()),
        };
        let mut docs = DocumentStore::default();
        let mut host = AnalysisHost::new();

        let start = Instant::now();
        let cold = host.ensure(&unit, &docs);
        let cold_micros = start.elapsed().as_micros();
        assert!(cold.error.is_none(), "cold error: {:?}", cold.error);
        assert_eq!(host.stats().parses, 12);
        assert_eq!(host.stats().parse_hits, 0);
        assert_eq!(host.stats().lowerings, 1);

        // Unchanged unit: no compile at all.
        let _ = host.ensure(&unit, &docs);
        assert_eq!(host.stats().lowerings, 1);

        // Simulate an incremental edit of one file via an overlay.
        let edited_path = dir.path().join("m3.subl");
        let uri = crate::uri::path_to_uri(&edited_path).expect("uri");
        docs.open(
            uri.clone(),
            "subl".to_string(),
            1,
            "fun f3(x: Nat, y: Nat): Nat = x + y + 1\n\nfun g3(): Nat = f3(3, 3)\n".to_string(),
        );
        host.invalidate_path(&edited_path);
        let start = Instant::now();
        let warm = host.ensure(&unit, &docs);
        let warm_micros = start.elapsed().as_micros();
        assert!(warm.error.is_none(), "warm error: {:?}", warm.error);
        assert_eq!(host.stats().parses, 13, "only the edited file reparsed");
        assert_eq!(host.stats().parse_hits, 11, "other files reused");
        assert_eq!(host.stats().lowerings, 2);

        // A no-op edit (same text, new version) reuses the previous IR.
        docs.open(
            uri,
            "subl".to_string(),
            2,
            "fun f3(x: Nat, y: Nat): Nat = x + y + 1\n\nfun g3(): Nat = f3(3, 3)\n".to_string(),
        );
        host.invalidate_document(&edited_path);
        let start = Instant::now();
        let reused = host.ensure(&unit, &docs);
        let noop_micros = start.elapsed().as_micros();
        assert!(reused.error.is_none());
        assert_eq!(host.stats().lowerings, 2, "no-op edit skips lowering");
        assert!(host.stats().signature_reuses >= 1);

        eprintln!(
            "incremental latency: cold={cold_micros}us one-file-edit={warm_micros}us noop={noop_micros}us {}",
            host.stats().report()
        );
        // Wall-clock timing is noisy on loaded CI machines. The meaningful
        // invariant is that the warm path is in the same order of magnitude
        // (and normally faster), while the no-op path is strictly cheap.
        assert!(
            warm_micros < cold_micros.saturating_mul(4),
            "warm compile should not be dramatically slower"
        );
        assert!(noop_micros < warm_micros, "no-op compile should be fastest");
    }

    #[test]
    fn cached_ir_matches_full_recompile_after_edit() {
        let dir = make_project(3);
        let unit = UnitKey::Project {
            root: normalize_path(dir.path()),
        };
        let mut docs = DocumentStore::default();
        let mut host = AnalysisHost::new();
        let first = host.ensure(&unit, &docs);
        assert!(first.ir.is_some());

        let path = dir.path().join("m1.subl");
        let uri = crate::uri::path_to_uri(&path).expect("uri");
        docs.open(
            uri,
            "subl".to_string(),
            1,
            "fun f1(x: Nat): Nat = x + 42\n".to_string(),
        );
        host.invalidate_path(&path);
        let second = host.ensure(&unit, &docs);
        let second = second.ir.expect("cached ir");
        std::fs::write(&path, "fun f1(x: Nat): Nat = x + 42\n").expect("write edit");
        let direct = subl_frontend::compile_project(dir.path()).expect("direct compile");
        assert_eq!(second.hir, direct.hir);
        assert_eq!(second.types, direct.types);
        assert_eq!(second.syntax, direct.syntax);
        assert_eq!(second.symbols, direct.symbols);
        assert_eq!(second.diags, direct.diags);
        assert_eq!(second.modules, direct.modules);
        assert_eq!(second.proofs, direct.proofs);
        assert_eq!(second.scopes, direct.scopes);
        assert_eq!(second.resolutions, direct.resolutions);
    }
}

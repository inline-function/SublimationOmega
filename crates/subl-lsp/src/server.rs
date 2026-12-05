//! Server state, capability advertisement and JSON-RPC dispatch.

use std::collections::{BTreeSet, HashSet};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lsp_types::{
    CodeActionOptions, CodeActionParams, CodeActionProviderCapability, CompletionOptions,
    CompletionParams, DidChangeConfigurationParams, DidChangeTextDocumentParams,
    DidChangeWatchedFilesParams, DidChangeWorkspaceFoldersParams, DidCloseTextDocumentParams,
    DidOpenTextDocumentParams, DocumentFormattingParams, DocumentSymbolParams, FoldingRangeParams,
    GotoDefinitionParams, HoverParams, InitializeParams, InitializeResult, InlayHintOptions,
    InlayHintParams, InlayHintServerCapabilities, OneOf, PositionEncodingKind,
    PrepareRenameResponse, PublishDiagnosticsParams, ReferenceParams, RenameOptions, RenameParams,
    SelectionRangeParams, SelectionRangeProviderCapability, SemanticTokensFullOptions,
    SemanticTokensLegend, SemanticTokensOptions, SemanticTokensParams,
    SemanticTokensServerCapabilities, ServerCapabilities, ServerInfo, SignatureHelpOptions,
    SignatureHelpParams, TextDocumentSyncCapability, TextDocumentSyncKind, TextDocumentSyncOptions,
    TextDocumentSyncSaveOptions, Url, WorkspaceFoldersServerCapabilities,
    WorkspaceServerCapabilities, WorkspaceSymbolParams,
};
use serde::de::DeserializeOwned;
use serde_json::Value;
use subl_ir::IrFile;

use crate::analysis::{
    compile_error_diagnostic, diagnostics_for_document, unit_for_path, AnalysisHost, UnitKey,
};
use crate::documents::DocumentStore;
use crate::handlers;
use crate::transport::{
    self, id_key, Message, RpcError, INTERNAL_ERROR, INVALID_PARAMS, INVALID_REQUEST,
    METHOD_NOT_FOUND, PARSE_ERROR, REQUEST_CANCELLED, SERVER_NOT_INITIALIZED,
};
use crate::uri::{path_key, uri_to_path};

pub struct Server<R: BufRead, W: Write> {
    reader: R,
    writer: W,
    docs: DocumentStore,
    analysis: AnalysisHost,
    workspace_roots: Vec<PathBuf>,
    initialized: bool,
    shutdown_requested: bool,
    cancelled: HashSet<String>,
    published: BTreeSet<String>,
    config: Value,
    exit_code: i32,
}

impl<R: BufRead, W: Write> Server<R, W> {
    pub fn new(reader: R, writer: W) -> Self {
        Self {
            reader,
            writer,
            docs: DocumentStore::default(),
            analysis: AnalysisHost::default(),
            workspace_roots: std::env::current_dir().into_iter().collect(),
            initialized: false,
            shutdown_requested: false,
            cancelled: HashSet::new(),
            published: BTreeSet::new(),
            config: Value::Null,
            exit_code: 0,
        }
    }

    pub fn exit_code(&self) -> i32 {
        self.exit_code
    }

    pub fn run(&mut self) -> io::Result<()> {
        loop {
            let frame = match transport::read_frame(&mut self.reader) {
                Ok(Some(frame)) => frame,
                Ok(None) => return Ok(()),
                Err(error) => {
                    eprintln!("subl-lsp: framing error: {error}");
                    return Err(error);
                }
            };

            let message = match serde_json::from_slice::<Message>(&frame) {
                Ok(message) => message,
                Err(error) => {
                    eprintln!("subl-lsp: invalid JSON-RPC message: {error}");
                    self.send(Message::response_err(
                        Value::Null,
                        RpcError::new(PARSE_ERROR, format!("invalid JSON: {error}")),
                    ))?;
                    continue;
                }
            };

            match message {
                Message::Request {
                    id, method, params, ..
                } => self.handle_request(id, &method, params)?,
                Message::Notification { method, params, .. } => {
                    if !self.handle_notification(&method, params)? {
                        return Ok(());
                    }
                }
                Message::Response { .. } => {
                    // The server does not currently issue client requests.
                }
            }
        }
    }

    fn send(&mut self, message: Message) -> io::Result<()> {
        transport::write_message(&mut self.writer, &message)
    }

    fn send_error(&mut self, id: Value, error: RpcError) -> io::Result<()> {
        self.send(Message::response_err(id, error))
    }

    fn handle_request(&mut self, id: Value, method: &str, params: Option<Value>) -> io::Result<()> {
        if !self.initialized && method != "initialize" {
            return self.send_error(
                id,
                RpcError::new(SERVER_NOT_INITIALIZED, "server not initialized"),
            );
        }
        if self.shutdown_requested {
            return self.send_error(
                id,
                RpcError::new(INVALID_REQUEST, "server is shutting down"),
            );
        }
        if self.cancelled.remove(&id_key(&id)) {
            return self.send_error(id, RpcError::new(REQUEST_CANCELLED, "request cancelled"));
        }

        let result = self.dispatch(method, params);
        match result {
            Ok(value) => self.send(Message::response_ok(id, value)),
            Err(error) => self.send_error(id, error),
        }
    }

    fn dispatch(&mut self, method: &str, params: Option<Value>) -> Result<Value, RpcError> {
        match method {
            "initialize" => self.initialize(params),
            "shutdown" => {
                self.shutdown_requested = true;
                Ok(Value::Null)
            }
            "textDocument/hover" => {
                let params: HoverParams = parse_params(params)?;
                let uri = params.text_document_position_params.text_document.uri;
                let position = params.text_document_position_params.position;
                let unit = self.unit_for_uri(&uri)?;
                let ir = self.ir_for(&unit)?;
                let doc = self.document(&uri)?;
                to_value(handlers::hover(ir.as_ref(), &unit, doc, position))
            }
            "textDocument/definition" => {
                let params: GotoDefinitionParams = parse_params(params)?;
                let uri = params.text_document_position_params.text_document.uri;
                let position = params.text_document_position_params.position;
                let unit = self.unit_for_uri(&uri)?;
                let ir = self.ir_for(&unit)?;
                let doc = self.document(&uri)?;
                to_value(handlers::definition(ir.as_ref(), &unit, doc, position))
            }
            "textDocument/references" => {
                let params: ReferenceParams = parse_params(params)?;
                let uri = params.text_document_position.text_document.uri;
                let position = params.text_document_position.position;
                let include = params.context.include_declaration;
                let unit = self.unit_for_uri(&uri)?;
                let ir = self.ir_for(&unit)?;
                let doc = self.document(&uri)?;
                to_value(handlers::references(
                    ir.as_ref(),
                    &unit,
                    doc,
                    position,
                    include,
                ))
            }
            "textDocument/documentSymbol" => {
                let params: DocumentSymbolParams = parse_params(params)?;
                let uri = params.text_document.uri;
                let doc = self.document(&uri)?;
                to_value(handlers::document_symbol(doc))
            }
            "workspace/symbol" => {
                let params: WorkspaceSymbolParams = parse_params(params)?;
                let symbols = self.workspace_symbols(&params.query)?;
                to_value(symbols)
            }
            "textDocument/completion" => {
                let params: CompletionParams = parse_params(params)?;
                let uri = params.text_document_position.text_document.uri;
                let position = params.text_document_position.position;
                let unit = self.unit_for_uri(&uri)?;
                let ir = self.ir_for(&unit)?;
                let doc = self.document(&uri)?;
                to_value(handlers::completion(ir.as_ref(), &unit, doc, position))
            }
            "textDocument/signatureHelp" => {
                let params: SignatureHelpParams = parse_params(params)?;
                let uri = params.text_document_position_params.text_document.uri;
                let position = params.text_document_position_params.position;
                let unit = self.unit_for_uri(&uri)?;
                let ir = self.ir_for(&unit)?;
                let doc = self.document(&uri)?;
                to_value(handlers::signature_help(ir.as_ref(), &unit, doc, position))
            }
            "textDocument/prepareRename" => {
                let params: lsp_types::TextDocumentPositionParams = parse_params(params)?;
                let uri = params.text_document.uri;
                let unit = self.unit_for_uri(&uri)?;
                let ir = self.ir_for(&unit)?;
                let doc = self.document(&uri)?;
                let response: Option<PrepareRenameResponse> =
                    handlers::prepare_rename(ir.as_ref(), &unit, doc, params.position);
                to_value(response)
            }
            "textDocument/rename" => {
                let params: RenameParams = parse_params(params)?;
                let uri = params.text_document_position.text_document.uri;
                let unit = self.unit_for_uri(&uri)?;
                let ir = self.ir_for(&unit)?;
                let doc = self.document(&uri)?;
                match handlers::rename(
                    ir.as_ref(),
                    &unit,
                    doc,
                    params.text_document_position.position,
                    &params.new_name,
                ) {
                    Ok(edit) => to_value(edit),
                    Err(message) => Err(RpcError::new(INVALID_PARAMS, message)),
                }
            }
            "textDocument/codeAction" => {
                let params: CodeActionParams = parse_params(params)?;
                let uri = params.text_document.uri.clone();
                let unit = self.unit_for_uri(&uri)?;
                let ir = self.ir_for(&unit)?;
                let doc = self.document(&uri)?;
                to_value(handlers::code_actions(ir.as_ref(), &unit, doc, &params))
            }
            "textDocument/formatting" => {
                let params: DocumentFormattingParams = parse_params(params)?;
                let uri = params.text_document.uri;
                let doc = self.document(&uri)?;
                to_value(handlers::formatting(doc))
            }
            "textDocument/semanticTokens/full" => {
                let params: SemanticTokensParams = parse_params(params)?;
                let uri = params.text_document.uri;
                let unit = self.unit_for_uri(&uri)?;
                let ir = self.ir_for(&unit)?;
                let doc = self.document(&uri)?;
                to_value(handlers::semantic_tokens(ir.as_ref(), &unit, doc))
            }
            "textDocument/inlayHint" => {
                let params: InlayHintParams = parse_params(params)?;
                let uri = params.text_document.uri;
                let range = params.range;
                let unit = self.unit_for_uri(&uri)?;
                let ir = self.ir_for(&unit)?;
                let doc = self.document(&uri)?;
                to_value(handlers::inlay_hints(ir.as_ref(), &unit, doc, range))
            }
            "textDocument/foldingRange" => {
                let params: FoldingRangeParams = parse_params(params)?;
                let uri = params.text_document.uri;
                let unit = self.unit_for_uri(&uri)?;
                let ir = self.ir_for(&unit)?;
                let doc = self.document(&uri)?;
                to_value(handlers::folding_ranges(ir.as_ref(), &unit, doc))
            }
            "textDocument/selectionRange" => {
                let params: SelectionRangeParams = parse_params(params)?;
                let uri = params.text_document.uri;
                let positions = params.positions;
                let unit = self.unit_for_uri(&uri)?;
                let ir = self.ir_for(&unit)?;
                let doc = self.document(&uri)?;
                to_value(handlers::selection_ranges(
                    ir.as_ref(),
                    &unit,
                    doc,
                    &positions,
                ))
            }
            "workspace/executeCommand" => Ok(Value::Null),
            _ => Err(RpcError::new(
                METHOD_NOT_FOUND,
                format!("method not found: {method}"),
            )),
        }
    }

    fn initialize(&mut self, params: Option<Value>) -> Result<Value, RpcError> {
        if self.initialized {
            return Err(RpcError::new(
                INVALID_REQUEST,
                "initialize may only be sent once",
            ));
        }
        let params: InitializeParams = parse_params(params)?;

        #[allow(deprecated)]
        {
            let mut roots = Vec::new();
            if let Some(folders) = &params.workspace_folders {
                for folder in folders {
                    if let Some(path) = uri_to_path(&folder.uri) {
                        roots.push(path);
                    }
                }
            }
            if roots.is_empty() {
                if let Some(uri) = &params.root_uri {
                    if let Some(path) = uri_to_path(uri) {
                        roots.push(path);
                    }
                }
            }
            if roots.is_empty() {
                if let Some(path) = &params.root_path {
                    roots.push(PathBuf::from(path));
                }
            }
            if !roots.is_empty() {
                self.workspace_roots = roots;
            }
        }
        if let Some(options) = &params.initialization_options {
            self.config = options.clone();
        }
        self.initialized = true;

        let result = InitializeResult {
            capabilities: server_capabilities(),
            server_info: Some(ServerInfo {
                name: "subl-lsp".to_string(),
                version: Some(env!("CARGO_PKG_VERSION").to_string()),
            }),
        };
        to_value(result)
    }

    fn handle_notification(&mut self, method: &str, params: Option<Value>) -> io::Result<bool> {
        match method {
            "exit" => {
                self.exit_code = if self.shutdown_requested { 0 } else { 1 };
                return Ok(false);
            }
            "initialized" => {}
            "$/cancelRequest" => {
                if let Some(Value::Object(map)) = params {
                    if let Some(id) = map.get("id") {
                        self.cancelled.insert(id_key(id));
                    }
                }
            }
            "textDocument/didOpen" => {
                if let Ok(params) = parse_params::<DidOpenTextDocumentParams>(params) {
                    let item = params.text_document;
                    self.docs
                        .open(item.uri.clone(), item.language_id, item.version, item.text);
                    self.invalidate_uri(&item.uri);
                    self.publish_uri(&item.uri)?;
                }
            }
            "textDocument/didChange" => {
                if let Ok(params) = parse_params::<DidChangeTextDocumentParams>(params) {
                    let uri = params.text_document.uri.clone();
                    let version = params.text_document.version;
                    let changes = params.content_changes;
                    if let Some(doc) = self.docs.get_mut(&uri) {
                        doc.apply_changes(version, &changes);
                    }
                    self.invalidate_uri(&uri);
                    self.publish_uri(&uri)?;
                }
            }
            "textDocument/didClose" => {
                if let Ok(params) = parse_params::<DidCloseTextDocumentParams>(params) {
                    let uri = params.text_document.uri;
                    if let Some(doc) = self.docs.close(&uri) {
                        if let Some(path) = &doc.path {
                            self.analysis.invalidate_path(path);
                        }
                    }
                    self.publish_empty(&uri)?;
                }
            }
            "textDocument/didSave" => {
                if let Ok(params) = parse_params::<lsp_types::DidSaveTextDocumentParams>(params) {
                    let uri = params.text_document.uri.clone();
                    if let Some(text) = params.text {
                        if let Some(doc) = self.docs.get_mut(&uri) {
                            doc.text = text;
                            doc.index = crate::documents::LineIndex::new(&doc.text);
                        }
                    }
                    self.invalidate_uri(&uri);
                    self.publish_uri(&uri)?;
                }
            }
            "workspace/didChangeConfiguration" => {
                if let Ok(params) = parse_params::<DidChangeConfigurationParams>(params) {
                    self.config = params.settings;
                }
            }
            "workspace/didChangeWorkspaceFolders" => {
                if let Ok(params) = parse_params::<DidChangeWorkspaceFoldersParams>(params) {
                    for removed in params.event.removed {
                        if let Some(path) = uri_to_path(&removed.uri) {
                            self.workspace_roots
                                .retain(|root| path_key(root) != path_key(&path));
                        }
                    }
                    for added in params.event.added {
                        if let Some(path) = uri_to_path(&added.uri) {
                            self.workspace_roots.push(path);
                        }
                    }
                    self.analysis.invalidate_all();
                }
            }
            "workspace/didChangeWatchedFiles" => {
                if let Ok(params) = parse_params::<DidChangeWatchedFilesParams>(params) {
                    for change in params.changes {
                        if let Some(path) = uri_to_path(&change.uri) {
                            self.analysis.invalidate_path(&path);
                        }
                    }
                }
            }
            _ => {
                // Unknown notifications are intentionally ignored.
            }
        }
        Ok(true)
    }

    fn document(&self, uri: &Url) -> Result<&crate::documents::TextDocument, RpcError> {
        self.docs
            .get(uri)
            .ok_or_else(|| RpcError::new(INVALID_PARAMS, format!("document not open: {uri}")))
    }

    fn unit_for_uri(&self, uri: &Url) -> Result<UnitKey, RpcError> {
        let doc = self.document(uri)?;
        let path = doc
            .path
            .as_ref()
            .ok_or_else(|| RpcError::new(INVALID_PARAMS, "document has no file path"))?;
        Ok(unit_for_path(path, &self.workspace_roots))
    }

    fn ir_for(&mut self, unit: &UnitKey) -> Result<Arc<IrFile>, RpcError> {
        let result = self.analysis.ensure(unit, &self.docs);
        result.ir.ok_or_else(|| {
            RpcError::new(
                INTERNAL_ERROR,
                result
                    .error
                    .unwrap_or_else(|| "compilation failed".to_string()),
            )
        })
    }

    fn invalidate_uri(&mut self, uri: &Url) {
        if let Some(path) = uri_to_path(uri) {
            self.analysis.invalidate_path(&path);
        }
    }

    fn publish_uri(&mut self, uri: &Url) -> io::Result<()> {
        let Ok(unit) = self.unit_for_uri(uri) else {
            return Ok(());
        };
        self.publish_unit(&unit)
    }

    fn publish_unit(&mut self, unit: &UnitKey) -> io::Result<()> {
        let documents: Vec<(Url, i32)> = self
            .docs
            .iter()
            .filter(|doc| {
                doc.path
                    .as_ref()
                    .map(|path| unit.contains(path))
                    .unwrap_or(false)
            })
            .map(|doc| (doc.uri.clone(), doc.version))
            .collect();
        let result = self.analysis.ensure(unit, &self.docs);

        for (uri, version) in documents {
            let diagnostics = match (&result.ir, self.docs.get(&uri)) {
                (Some(ir), Some(doc)) => diagnostics_for_document(ir, unit, doc),
                (None, _) => result
                    .error
                    .as_deref()
                    .map(compile_error_diagnostic)
                    .into_iter()
                    .collect(),
                _ => Vec::new(),
            };
            self.published.insert(uri.to_string());
            let params = PublishDiagnosticsParams {
                uri,
                diagnostics,
                version: Some(version),
            };
            self.send(Message::notification(
                "textDocument/publishDiagnostics",
                serde_json::to_value(params).ok(),
            ))?;
        }
        Ok(())
    }

    fn publish_empty(&mut self, uri: &Url) -> io::Result<()> {
        self.published.remove(uri.as_str());
        let params = PublishDiagnosticsParams {
            uri: uri.clone(),
            diagnostics: Vec::new(),
            version: None,
        };
        self.send(Message::notification(
            "textDocument/publishDiagnostics",
            serde_json::to_value(params).ok(),
        ))
    }

    fn workspace_symbols(
        &mut self,
        query: &str,
    ) -> Result<Vec<lsp_types::SymbolInformation>, RpcError> {
        let mut units: Vec<UnitKey> = self
            .analysis
            .cached_units()
            .map(|(unit, _)| unit.clone())
            .collect();
        units.sort();
        units.dedup();

        for root in self.workspace_roots.clone() {
            if root.join(".settings").is_file() {
                units.push(UnitKey::Project {
                    root: crate::uri::normalize_path(&root),
                });
            } else {
                let mut files = Vec::new();
                collect_source_files(&root, 0, &mut files);
                for file in files {
                    units.push(UnitKey::Single {
                        file: crate::uri::normalize_path(&file),
                    });
                }
            }
        }
        units.sort();
        units.dedup();

        let mut seen = HashSet::new();
        let mut results = Vec::new();
        for unit in units {
            let Ok(ir) = self.ir_for(&unit) else {
                continue;
            };
            for symbol in handlers::workspace_symbols(ir.as_ref(), &unit, query) {
                let key = format!(
                    "{}:{}:{}:{}",
                    symbol.location.uri,
                    symbol.location.range.start.line,
                    symbol.location.range.start.character,
                    symbol.name
                );
                if seen.insert(key) {
                    results.push(symbol);
                }
            }
        }
        results.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(results)
    }
}

fn parse_params<T: DeserializeOwned>(params: Option<Value>) -> Result<T, RpcError> {
    let value = params.unwrap_or_else(|| Value::Object(Default::default()));
    serde_json::from_value(value)
        .map_err(|error| RpcError::new(INVALID_PARAMS, format!("invalid params: {error}")))
}

fn to_value<T: serde::Serialize>(value: T) -> Result<Value, RpcError> {
    serde_json::to_value(value)
        .map_err(|error| RpcError::new(INTERNAL_ERROR, format!("serialization failed: {error}")))
}

fn collect_source_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 8 || out.len() > 500 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|entry| entry.path());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.')
                || matches!(name.as_str(), "target" | "node_modules" | "formal" | "out")
            {
                continue;
            }
            collect_source_files(&path, depth + 1, out);
        } else if matches!(
            path.extension().and_then(|extension| extension.to_str()),
            Some("subl" | "subs")
        ) {
            out.push(path);
        }
    }
}

fn server_capabilities() -> ServerCapabilities {
    ServerCapabilities {
        position_encoding: Some(PositionEncodingKind::UTF16),
        text_document_sync: Some(TextDocumentSyncCapability::Options(
            TextDocumentSyncOptions {
                open_close: Some(true),
                change: Some(TextDocumentSyncKind::INCREMENTAL),
                will_save: Some(false),
                will_save_wait_until: Some(false),
                save: Some(TextDocumentSyncSaveOptions::Supported(true)),
            },
        )),
        selection_range_provider: Some(SelectionRangeProviderCapability::Simple(true)),
        hover_provider: Some(lsp_types::HoverProviderCapability::Simple(true)),
        completion_provider: Some(CompletionOptions {
            trigger_characters: Some(vec![".".to_string(), ":".to_string()]),
            resolve_provider: Some(false),
            ..CompletionOptions::default()
        }),
        signature_help_provider: Some(SignatureHelpOptions {
            trigger_characters: Some(vec!["(".to_string(), ",".to_string()]),
            retrigger_characters: None,
            work_done_progress_options: Default::default(),
        }),
        definition_provider: Some(OneOf::Left(true)),
        references_provider: Some(OneOf::Left(true)),
        document_symbol_provider: Some(OneOf::Left(true)),
        workspace_symbol_provider: Some(OneOf::Left(true)),
        code_action_provider: Some(CodeActionProviderCapability::Options(CodeActionOptions {
            code_action_kinds: Some(vec![lsp_types::CodeActionKind::QUICKFIX]),
            work_done_progress_options: Default::default(),
            resolve_provider: Some(false),
        })),
        document_formatting_provider: Some(OneOf::Left(true)),
        rename_provider: Some(OneOf::Right(RenameOptions {
            prepare_provider: Some(true),
            work_done_progress_options: Default::default(),
        })),
        semantic_tokens_provider: Some(SemanticTokensServerCapabilities::SemanticTokensOptions(
            SemanticTokensOptions {
                work_done_progress_options: Default::default(),
                legend: SemanticTokensLegend {
                    token_types: crate::analysis::SEMANTIC_TOKEN_TYPES
                        .iter()
                        .map(|name| lsp_types::SemanticTokenType::new(name))
                        .collect(),
                    token_modifiers: crate::analysis::SEMANTIC_TOKEN_MODIFIERS
                        .iter()
                        .map(|name| lsp_types::SemanticTokenModifier::new(name))
                        .collect(),
                },
                range: Some(false),
                full: Some(SemanticTokensFullOptions::Bool(true)),
            },
        )),
        inlay_hint_provider: Some(OneOf::Right(InlayHintServerCapabilities::Options(
            InlayHintOptions {
                work_done_progress_options: Default::default(),
                resolve_provider: Some(false),
            },
        ))),
        folding_range_provider: Some(lsp_types::FoldingRangeProviderCapability::Simple(true)),
        workspace: Some(WorkspaceServerCapabilities {
            workspace_folders: Some(WorkspaceFoldersServerCapabilities {
                supported: Some(true),
                change_notifications: Some(OneOf::Left(true)),
            }),
            file_operations: None,
        }),
        ..ServerCapabilities::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_advertise_core_features() {
        let capabilities = server_capabilities();
        assert!(capabilities.hover_provider.is_some());
        assert!(capabilities.definition_provider.is_some());
        assert!(capabilities.references_provider.is_some());
        assert!(capabilities.document_symbol_provider.is_some());
        assert!(capabilities.completion_provider.is_some());
        assert!(capabilities.rename_provider.is_some());
        assert!(capabilities.semantic_tokens_provider.is_some());
        assert!(capabilities.inlay_hint_provider.is_some());
        assert!(capabilities.folding_range_provider.is_some());
        assert!(capabilities.selection_range_provider.is_some());
    }

    #[test]
    fn malformed_params_return_invalid_params() {
        let error =
            parse_params::<HoverParams>(Some(serde_json::json!({"bad": true}))).unwrap_err();
        assert_eq!(error.code, INVALID_PARAMS);
    }
}

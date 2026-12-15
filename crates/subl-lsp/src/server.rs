//! Server state, capability advertisement and JSON-RPC dispatch.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lsp_types::{
    CallHierarchyIncomingCallsParams, CallHierarchyOutgoingCallsParams, CallHierarchyPrepareParams,
    CallHierarchyServerCapability, CodeActionOptions, CodeActionParams,
    CodeActionProviderCapability, CodeLensOptions, CodeLensParams, CompletionOptions,
    CompletionParams, DiagnosticOptions, DiagnosticServerCapabilities,
    DidChangeConfigurationParams, DidChangeTextDocumentParams, DidChangeWatchedFilesParams,
    DidChangeWorkspaceFoldersParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams,
    DocumentDiagnosticParams, DocumentDiagnosticReport, DocumentDiagnosticReportKind,
    DocumentDiagnosticReportResult, DocumentFormattingParams, DocumentHighlightParams,
    DocumentRangeFormattingParams, DocumentSymbolParams, FoldingRangeParams,
    FullDocumentDiagnosticReport, GotoDefinitionParams, HoverParams, InitializeParams,
    InitializeResult, InlayHintOptions, InlayHintParams, InlayHintServerCapabilities, OneOf,
    PositionEncodingKind, PrepareRenameResponse, PublishDiagnosticsParams, ReferenceParams,
    RelatedFullDocumentDiagnosticReport, RelatedUnchangedDocumentDiagnosticReport, RenameOptions,
    RenameParams, SelectionRangeParams, SelectionRangeProviderCapability,
    SemanticTokensFullOptions, SemanticTokensLegend, SemanticTokensOptions, SemanticTokensParams,
    SemanticTokensServerCapabilities, ServerCapabilities, ServerInfo, SignatureHelpOptions,
    SignatureHelpParams, TextDocumentSyncCapability, TextDocumentSyncKind, TextDocumentSyncOptions,
    TextDocumentSyncSaveOptions, TypeDefinitionProviderCapability,
    UnchangedDocumentDiagnosticReport, Url, WorkspaceDiagnosticParams, WorkspaceDiagnosticReport,
    WorkspaceDiagnosticReportResult, WorkspaceDocumentDiagnosticReport,
    WorkspaceFoldersServerCapabilities, WorkspaceFullDocumentDiagnosticReport,
    WorkspaceServerCapabilities, WorkspaceSymbolParams, WorkspaceUnchangedDocumentDiagnosticReport,
};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use subl_ir::IrFile;

use crate::analysis::{compile_error_diagnostic, unit_for_path, AnalysisHost, UnitKey};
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
    hover_markdown: bool,
    exit_code: i32,
    next_request_id: i64,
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
            hover_markdown: true,
            exit_code: 0,
            next_request_id: 0,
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

    /// Sends a raw JSON-RPC message to the client (response or notification).
    fn send(&mut self, message: Message) -> io::Result<()> {
        transport::write_message(&mut self.writer, &message)
    }

    /// Sends a JSON-RPC error response for request `id`.
    fn send_error(&mut self, id: Value, error: RpcError) -> io::Result<()> {
        self.send(Message::response_err(id, error))
    }

    /// Issues a server-to-client request (currently only
    /// `client/registerCapability` for dynamic registration).
    fn send_client_request(&mut self, method: &str, params: Value) -> io::Result<()> {
        self.next_request_id += 1;
        let id = json!(format!("subl-{}", self.next_request_id));
        self.send(Message::request(id, method, Some(params)))
    }

    /// Whether the client asked for formatting on save, read from the
    /// initialization options (`formatOnSave`, `subl.formatOnSave` or the
    /// legacy `sublimation.formatOnSave`).
    fn format_on_save(&self) -> bool {
        self.config
            .get("formatOnSave")
            .and_then(Value::as_bool)
            .or_else(|| {
                self.config
                    .pointer("/subl/formatOnSave")
                    .and_then(Value::as_bool)
            })
            .or_else(|| {
                self.config
                    .pointer("/sublimation/formatOnSave")
                    .and_then(Value::as_bool)
            })
            .unwrap_or(false)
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
                let hover = handlers::hover(ir.as_ref(), &unit, doc, position);
                to_value(hover.map(|hover| adapt_hover(hover, self.hover_markdown)))
            }
            "subl/proofState" => {
                let params: lsp_types::TextDocumentPositionParams = parse_params(params)?;
                let uri = params.text_document.uri;
                let position = params.position;
                let unit = self.unit_for_uri(&uri)?;
                let ir = self.ir_for(&unit)?;
                let doc = self.document(&uri)?;
                to_value(crate::context::proof_state(
                    ir.as_ref(),
                    &unit,
                    doc,
                    position,
                ))
            }
            "subl/analysisStats" => to_value(self.analysis.stats().report()),
            "textDocument/definition" => {
                let params: GotoDefinitionParams = parse_params(params)?;
                let uri = params.text_document_position_params.text_document.uri;
                let position = params.text_document_position_params.position;
                let unit = self.unit_for_uri(&uri)?;
                let ir = self.ir_for(&unit)?;
                let doc = self.document(&uri)?;
                to_value(handlers::definition(ir.as_ref(), &unit, doc, position))
            }
            "textDocument/typeDefinition" => {
                let params: GotoDefinitionParams = parse_params(params)?;
                let uri = params.text_document_position_params.text_document.uri;
                let position = params.text_document_position_params.position;
                let unit = self.unit_for_uri(&uri)?;
                let ir = self.ir_for(&unit)?;
                let doc = self.document(&uri)?;
                to_value(handlers::type_definition(ir.as_ref(), &unit, doc, position))
            }
            "textDocument/documentHighlight" => {
                let params: DocumentHighlightParams = parse_params(params)?;
                let uri = params.text_document_position_params.text_document.uri;
                let position = params.text_document_position_params.position;
                let unit = self.unit_for_uri(&uri)?;
                let ir = self.ir_for(&unit)?;
                let doc = self.document(&uri)?;
                to_value(handlers::document_highlight(
                    ir.as_ref(),
                    &unit,
                    doc,
                    position,
                ))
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
            "textDocument/rangeFormatting" => {
                let params: DocumentRangeFormattingParams = parse_params(params)?;
                let uri = params.text_document.uri;
                let range = params.range;
                let doc = self.document(&uri)?;
                to_value(handlers::range_formatting(doc, range))
            }
            "textDocument/codeLens" => {
                let params: CodeLensParams = parse_params(params)?;
                let uri = params.text_document.uri;
                let unit = self.unit_for_uri(&uri)?;
                let ir = self.ir_for(&unit)?;
                let doc = self.document(&uri)?;
                let compile_micros = self.analysis.stats().last_compile_micros;
                to_value(handlers::code_lenses(
                    ir.as_ref(),
                    &unit,
                    doc,
                    compile_micros,
                ))
            }
            "textDocument/prepareCallHierarchy" => {
                let params: CallHierarchyPrepareParams = parse_params(params)?;
                let uri = params.text_document_position_params.text_document.uri;
                let position = params.text_document_position_params.position;
                let unit = self.unit_for_uri(&uri)?;
                let ir = self.ir_for(&unit)?;
                let doc = self.document(&uri)?;
                to_value(handlers::call_prepare(ir.as_ref(), &unit, doc, position))
            }
            "callHierarchy/incomingCalls" => {
                let params: CallHierarchyIncomingCallsParams = parse_params(params)?;
                let path = uri_to_path(&params.item.uri)
                    .ok_or_else(|| RpcError::new(INVALID_PARAMS, "call item has no file path"))?;
                let unit = crate::analysis::unit_for_path(&path, &self.workspace_roots);
                let ir = self.ir_for(&unit)?;
                to_value(handlers::call_incoming(ir.as_ref(), &unit, &params.item))
            }
            "callHierarchy/outgoingCalls" => {
                let params: CallHierarchyOutgoingCallsParams = parse_params(params)?;
                let path = uri_to_path(&params.item.uri)
                    .ok_or_else(|| RpcError::new(INVALID_PARAMS, "call item has no file path"))?;
                let unit = crate::analysis::unit_for_path(&path, &self.workspace_roots);
                let ir = self.ir_for(&unit)?;
                to_value(handlers::call_outgoing(ir.as_ref(), &unit, &params.item))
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
            "textDocument/diagnostic" => {
                let params: DocumentDiagnosticParams = parse_params(params)?;
                let uri = params.text_document.uri;
                to_value(self.document_diagnostic(uri, params.previous_result_id)?)
            }
            "workspace/diagnostic" => {
                let params: WorkspaceDiagnosticParams = parse_params(params)?;
                to_value(self.workspace_diagnostic(&params)?)
            }
            "workspace/executeCommand" => {
                let params: lsp_types::ExecuteCommandParams = parse_params(params)?;
                match params.command.as_str() {
                    "subl.analysisStats" => to_value(self.analysis.stats().report()),
                    "subl.showProofStatus" => {
                        let arguments = params.arguments;
                        match arguments
                            .first()
                            .and_then(|value| value.as_str())
                            .and_then(|value| Url::parse(value).ok())
                        {
                            Some(uri) => {
                                let unit = self.unit_for_uri(&uri)?;
                                let ir = self.ir_for(&unit)?;
                                let doc = self.document(&uri)?;
                                to_value(crate::context::proof_summary(ir.as_ref(), &unit, doc))
                            }
                            None => to_value(self.analysis.stats().report()),
                        }
                    }
                    "subl.showGoal" => {
                        let arguments = params.arguments;
                        let uri = arguments
                            .first()
                            .and_then(|value| value.as_str())
                            .and_then(|value| Url::parse(value).ok())
                            .ok_or_else(|| RpcError::new(INVALID_PARAMS, "missing document uri"))?;
                        let position: lsp_types::Position = arguments
                            .get(1)
                            .cloned()
                            .and_then(|value| serde_json::from_value(value).ok())
                            .ok_or_else(|| {
                                RpcError::new(INVALID_PARAMS, "missing document position")
                            })?;
                        let unit = self.unit_for_uri(&uri)?;
                        let ir = self.ir_for(&unit)?;
                        let doc = self.document(&uri)?;
                        to_value(crate::context::proof_state(
                            ir.as_ref(),
                            &unit,
                            doc,
                            position,
                        ))
                    }
                    _ => Ok(Value::Null),
                }
            }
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
        self.hover_markdown = params
            .capabilities
            .text_document
            .as_ref()
            .and_then(|text_document| text_document.hover.as_ref())
            .and_then(|hover| hover.content_format.as_ref())
            .map(|formats| {
                formats
                    .iter()
                    .any(|format| matches!(format, lsp_types::MarkupKind::Markdown))
            })
            .unwrap_or(true);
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
            "initialized" => {
                // Ask the client to watch settings and mount metadata plus source
                // files so project topology changes invalidate correctly.
                let params = json!({
                    "registrations": [{
                        "id": "subl-watch",
                        "method": "workspace/didChangeWatchedFiles",
                        "registerOptions": {
                            "watchers": [
                                { "globPattern": "**/.settings" },
                                { "globPattern": "**/*.subl" },
                                { "globPattern": "**/*.subs" }
                            ]
                        }
                    }]
                });
                self.send_client_request("client/registerCapability", params)?;
            }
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
                    self.invalidate_document_uri(&item.uri);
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
                    self.invalidate_document_uri(&uri);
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
                    self.analysis.forget_diagnostics(&uri);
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
                    self.invalidate_document_uri(&uri);
                    self.publish_uri(&uri)?;
                    if self.format_on_save() {
                        let edits = self
                            .docs
                            .get(&uri)
                            .and_then(handlers::formatting)
                            .unwrap_or_default();
                        if !edits.is_empty() {
                            let mut changes = serde_json::Map::new();
                            changes.insert(
                                uri.to_string(),
                                serde_json::to_value(edits).unwrap_or(Value::Null),
                            );
                            let params = json!({
                                "label": "subl: format on save",
                                "edit": { "changes": Value::Object(changes) }
                            });
                            self.send_client_request("workspace/applyEdit", params)?;
                        }
                    }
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
                    let mut settings_changed = false;
                    for change in params.changes {
                        if let Some(path) = uri_to_path(&change.uri) {
                            if path
                                .file_name()
                                .and_then(|name| name.to_str())
                                .map(|name| name == ".settings")
                                .unwrap_or(false)
                            {
                                settings_changed = true;
                            }
                            self.analysis.invalidate_path(&path);
                        }
                    }
                    if settings_changed {
                        self.analysis.invalidate_all();
                        let uris: Vec<Url> = self.docs.iter().map(|doc| doc.uri.clone()).collect();
                        for uri in uris {
                            self.invalidate_uri(&uri);
                            self.publish_uri(&uri)?;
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

    fn invalidate_document_uri(&mut self, uri: &Url) {
        if let Some(path) = uri_to_path(uri) {
            self.analysis.invalidate_document(&path);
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
            let diagnostics = match &result.ir {
                Some(ir) => self.analysis.diagnostics_for(ir, unit, &self.docs, &uri),
                None => result
                    .error
                    .as_deref()
                    .map(compile_error_diagnostic)
                    .into_iter()
                    .collect(),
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

    fn document_diagnostic(
        &mut self,
        uri: Url,
        previous_result_id: Option<String>,
    ) -> Result<DocumentDiagnosticReportResult, RpcError> {
        let unit = self.unit_for_uri(&uri)?;
        let version = self.document(&uri)?.version;
        let (diagnostics, ir) = match self.ir_for(&unit) {
            Ok(ir) => (
                self.analysis.diagnostics_for(&ir, &unit, &self.docs, &uri),
                Some(ir),
            ),
            Err(error) => (vec![compile_error_diagnostic(&error.message)], None),
        };
        let result_id = diagnostic_result_id(version, &diagnostics);
        if previous_result_id.as_deref() == Some(result_id.as_str()) {
            return Ok(DocumentDiagnosticReportResult::Report(
                DocumentDiagnosticReport::Unchanged(RelatedUnchangedDocumentDiagnosticReport {
                    related_documents: None,
                    unchanged_document_diagnostic_report: UnchangedDocumentDiagnosticReport {
                        result_id,
                    },
                }),
            ));
        }

        let mut related: HashMap<Url, DocumentDiagnosticReportKind> = HashMap::new();
        if let Some(ir) = &ir {
            let others: Vec<(Url, i32)> = self
                .docs
                .iter()
                .filter(|doc| {
                    doc.uri != uri
                        && doc
                            .path
                            .as_ref()
                            .map(|path| unit.contains(path))
                            .unwrap_or(false)
                })
                .map(|doc| (doc.uri.clone(), doc.version))
                .collect();
            for (other_uri, other_version) in others {
                let items = self
                    .analysis
                    .diagnostics_for(ir, &unit, &self.docs, &other_uri);
                let id = diagnostic_result_id(other_version, &items);
                related.insert(
                    other_uri,
                    DocumentDiagnosticReportKind::Full(FullDocumentDiagnosticReport {
                        result_id: Some(id),
                        items,
                    }),
                );
            }
        }

        Ok(DocumentDiagnosticReportResult::Report(
            DocumentDiagnosticReport::Full(RelatedFullDocumentDiagnosticReport {
                related_documents: if related.is_empty() {
                    None
                } else {
                    Some(related)
                },
                full_document_diagnostic_report: FullDocumentDiagnosticReport {
                    result_id: Some(result_id),
                    items: diagnostics,
                },
            }),
        ))
    }

    fn workspace_diagnostic(
        &mut self,
        params: &WorkspaceDiagnosticParams,
    ) -> Result<WorkspaceDiagnosticReportResult, RpcError> {
        let previous: HashMap<&Url, &str> = params
            .previous_result_ids
            .iter()
            .map(|entry| (&entry.uri, entry.value.as_str()))
            .collect();
        let documents: Vec<(Url, i32)> = self
            .docs
            .iter()
            .map(|doc| (doc.uri.clone(), doc.version))
            .collect();
        let mut items = Vec::new();
        for (uri, version) in documents {
            let unit = match self.unit_for_uri(&uri) {
                Ok(unit) => unit,
                Err(_) => continue,
            };
            let diagnostics = match self.ir_for(&unit) {
                Ok(ir) => self.analysis.diagnostics_for(&ir, &unit, &self.docs, &uri),
                Err(error) => vec![compile_error_diagnostic(&error.message)],
            };
            let result_id = diagnostic_result_id(version, &diagnostics);
            let id64 = version as i64;
            if previous.get(&uri).copied() == Some(result_id.as_str()) {
                items.push(WorkspaceDocumentDiagnosticReport::Unchanged(
                    WorkspaceUnchangedDocumentDiagnosticReport {
                        uri,
                        version: Some(id64),
                        unchanged_document_diagnostic_report: UnchangedDocumentDiagnosticReport {
                            result_id,
                        },
                    },
                ));
            } else {
                items.push(WorkspaceDocumentDiagnosticReport::Full(
                    WorkspaceFullDocumentDiagnosticReport {
                        uri,
                        version: Some(id64),
                        full_document_diagnostic_report: FullDocumentDiagnosticReport {
                            result_id: Some(result_id),
                            items: diagnostics,
                        },
                    },
                ));
            }
        }
        Ok(WorkspaceDiagnosticReportResult::Report(
            WorkspaceDiagnosticReport { items },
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

fn diagnostic_result_id(version: i32, diagnostics: &[lsp_types::Diagnostic]) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"subl-diag-v1\0");
    hasher.update(version.to_le_bytes().as_slice());
    hasher.update(format!("{diagnostics:?}").as_bytes());
    hasher.finalize().to_hex().to_string()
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

fn adapt_hover(hover: lsp_types::Hover, markdown: bool) -> lsp_types::Hover {
    if markdown {
        return hover;
    }
    let lsp_types::Hover { contents, range } = hover;
    let contents = match contents {
        lsp_types::HoverContents::Markup(content) => {
            lsp_types::HoverContents::Markup(lsp_types::MarkupContent {
                kind: lsp_types::MarkupKind::PlainText,
                value: markdown_to_plain(&content.value),
            })
        }
        other => other,
    };
    lsp_types::Hover { contents, range }
}

fn markdown_to_plain(markdown: &str) -> String {
    let mut out = String::new();
    let mut in_fence = false;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        let value = if in_fence {
            line.to_string()
        } else {
            line.trim_start_matches('#')
                .trim_start()
                .replace("**", "")
                .replace('`', "")
                .replace("---", "")
        };
        if !value.trim().is_empty() {
            out.push_str(value.trim_end());
            out.push('\n');
        }
    }
    out.trim_end().to_string()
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
            trigger_characters: Some(vec![
                ".".to_string(),
                ":".to_string(),
                "#".to_string(),
                "{".to_string(),
                "(".to_string(),
                ",".to_string(),
                "@".to_string(),
                "=".to_string(),
            ]),
            resolve_provider: Some(false),
            ..CompletionOptions::default()
        }),
        signature_help_provider: Some(SignatureHelpOptions {
            trigger_characters: Some(vec!["(".to_string(), ",".to_string()]),
            retrigger_characters: None,
            work_done_progress_options: Default::default(),
        }),
        definition_provider: Some(OneOf::Left(true)),
        type_definition_provider: Some(TypeDefinitionProviderCapability::Simple(true)),
        document_highlight_provider: Some(OneOf::Left(true)),
        references_provider: Some(OneOf::Left(true)),
        document_symbol_provider: Some(OneOf::Left(true)),
        code_lens_provider: Some(CodeLensOptions {
            resolve_provider: Some(false),
        }),
        call_hierarchy_provider: Some(CallHierarchyServerCapability::Simple(true)),
        workspace_symbol_provider: Some(OneOf::Left(true)),
        code_action_provider: Some(CodeActionProviderCapability::Options(CodeActionOptions {
            code_action_kinds: Some(vec![
                lsp_types::CodeActionKind::QUICKFIX,
                lsp_types::CodeActionKind::REFACTOR,
            ]),
            work_done_progress_options: Default::default(),
            resolve_provider: Some(false),
        })),
        document_formatting_provider: Some(OneOf::Left(true)),
        document_range_formatting_provider: Some(OneOf::Left(true)),
        execute_command_provider: Some(lsp_types::ExecuteCommandOptions {
            commands: vec![
                "subl.analysisStats".to_string(),
                "subl.showProofStatus".to_string(),
                "subl.showGoal".to_string(),
            ],
            work_done_progress_options: Default::default(),
        }),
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
        diagnostic_provider: Some(DiagnosticServerCapabilities::Options(DiagnosticOptions {
            identifier: Some("subl".to_string()),
            inter_file_dependencies: true,
            workspace_diagnostics: true,
            work_done_progress_options: Default::default(),
        })),
        workspace: Some(WorkspaceServerCapabilities {
            workspace_folders: Some(WorkspaceFoldersServerCapabilities {
                supported: Some(true),
                change_notifications: Some(OneOf::Left(true)),
            }),
            file_operations: None,
        }),
        experimental: Some(serde_json::json!({
            "subl": {
                "proofState": true,
                "analysisStats": true,
                "commands": ["subl.showGoal", "subl.showProofStatus", "subl.analysisStats"]
            }
        })),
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
        let triggers = capabilities
            .completion_provider
            .as_ref()
            .and_then(|provider| provider.trigger_characters.as_ref())
            .expect("completion triggers");
        for trigger in ["{", "(", ",", "@", "="] {
            assert!(
                triggers.contains(&trigger.to_string()),
                "missing trigger {trigger}"
            );
        }
        assert!(capabilities.rename_provider.is_some());
        assert!(capabilities.semantic_tokens_provider.is_some());
        assert!(capabilities.inlay_hint_provider.is_some());
        assert!(capabilities.folding_range_provider.is_some());
        assert!(capabilities.selection_range_provider.is_some());
        assert!(capabilities.type_definition_provider.is_some());
        assert!(capabilities.document_highlight_provider.is_some());
        assert!(capabilities.code_lens_provider.is_some());
        assert!(capabilities.document_range_formatting_provider.is_some());
        assert!(capabilities.diagnostic_provider.is_some());
        assert!(capabilities.call_hierarchy_provider.is_some());
        assert!(capabilities.execute_command_provider.is_some());
        assert_eq!(
            capabilities.experimental.as_ref().unwrap()["subl"]["proofState"],
            serde_json::json!(true)
        );
    }

    #[test]
    fn malformed_params_return_invalid_params() {
        let error =
            parse_params::<HoverParams>(Some(serde_json::json!({"bad": true}))).unwrap_err();
        assert_eq!(error.code, INVALID_PARAMS);
    }
}

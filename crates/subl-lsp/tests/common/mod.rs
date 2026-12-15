//! Shared fixtures for the LSP integration tests.

#![allow(dead_code)]

use std::path::PathBuf;

use lsp_types::{CompletionItem, CompletionResponse, HoverContents, Position, Url};
use subl_lsp::analysis::UnitKey;
use subl_lsp::documents::TextDocument;
use subl_lsp::handlers;

pub struct Fixture {
    #[allow(dead_code)]
    pub dir: tempfile::TempDir,
    pub path: PathBuf,
    pub text: String,
    pub ir: subl_ir::IrFile,
    pub doc: TextDocument,
    pub unit: UnitKey,
}

/// Compile one standalone source file and build its document.
pub fn fixture(text: &str) -> Fixture {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("main.subl");
    std::fs::write(&path, text).expect("write source");
    let ir = subl_frontend::compile_file(&path).expect("compile");
    let uri = Url::from_file_path(&path).expect("file uri");
    let doc = TextDocument::new(uri, "subl".to_string(), 1, text.to_string());
    let unit = UnitKey::Single { file: path.clone() };
    Fixture {
        dir,
        path,
        text: text.to_string(),
        ir,
        doc,
        unit,
    }
}

/// Compile a multi-file project (requires `main.subl` among `files`).
pub fn project(files: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join(".settings"), "// project\n").expect("settings");
    for (name, text) in files {
        let path = dir.path().join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("parent dir");
        }
        std::fs::write(&path, text).expect("write source");
    }
    let main = dir.path().join("main.subl");
    let text = std::fs::read_to_string(&main).expect("main source");
    let ir = subl_frontend::compile_project(dir.path()).expect("compile project");
    let uri = Url::from_file_path(&main).expect("file uri");
    let doc = TextDocument::new(uri, "subl".to_string(), 1, text.clone());
    let unit = UnitKey::Project {
        root: dir.path().to_path_buf(),
    };
    Fixture {
        dir,
        path: main,
        text,
        ir,
        doc,
        unit,
    }
}

pub fn offset_of(fixture: &Fixture, needle: &str) -> usize {
    fixture
        .text
        .find(needle)
        .unwrap_or_else(|| panic!("missing {needle:?} in source"))
}

pub fn nth_offset(fixture: &Fixture, needle: &str, nth: usize) -> usize {
    fixture
        .text
        .match_indices(needle)
        .nth(nth)
        .unwrap_or_else(|| panic!("missing occurrence {nth} of {needle:?}"))
        .0
}

pub fn position(fixture: &Fixture, offset: usize) -> Position {
    fixture.doc.position_at(offset)
}

pub fn hover_markdown(fixture: &Fixture, offset: usize) -> Option<String> {
    let hover = handlers::hover(&fixture.ir, &fixture.unit, &fixture.doc, position(fixture, offset))?;
    match hover.contents {
        HoverContents::Markup(markup) => Some(markup.value),
        _ => None,
    }
}

pub fn completions(fixture: &Fixture, offset: usize) -> Vec<CompletionItem> {
    match handlers::completion(
        &fixture.ir,
        &fixture.unit,
        &fixture.doc,
        position(fixture, offset),
    ) {
        CompletionResponse::Array(items) => items,
        CompletionResponse::List(list) => list.items,
    }
}

pub fn completion_labels(fixture: &Fixture, offset: usize) -> Vec<String> {
    completions(fixture, offset)
        .into_iter()
        .map(|item| item.label)
        .collect()
}

// ---------------------------------------------------------------------------
// End-to-end session helpers
// ---------------------------------------------------------------------------

use std::io::Cursor;

use serde_json::{json, Value};
use subl_lsp::transport::{read_frame, write_message, Message};
use subl_lsp::Server;

/// Run one server session over in-memory streams and return its messages.
pub fn run_session(messages: &[Message]) -> Vec<Message> {
    let mut input = Vec::new();
    for message in messages {
        write_message(&mut input, message).expect("write input");
    }
    let mut output = Vec::new();
    {
        let reader = Cursor::new(input);
        let mut server = Server::new(reader, &mut output);
        server.run().expect("server run");
    }
    let mut cursor = Cursor::new(output);
    let mut messages = Vec::new();
    while let Some(body) = read_frame(&mut cursor).expect("read frame") {
        messages.push(serde_json::from_slice(&body).expect("decode frame"));
    }
    messages
}

pub fn response(messages: &[Message], id: i64) -> Value {
    for message in messages {
        if let Message::Response {
            id: actual,
            result,
            error,
            ..
        } = message
        {
            if actual == &json!(id) {
                if let Some(error) = error {
                    panic!("request {id} failed: {error:?}");
                }
                return result.clone().unwrap_or(Value::Null);
            }
        }
    }
    panic!("missing response for request {id}");
}

pub fn response_error(messages: &[Message], id: i64) -> Value {
    for message in messages {
        if let Message::Response {
            id: actual,
            error: Some(error),
            ..
        } = message
        {
            if actual == &json!(id) {
                return json!({ "code": error.code, "message": error.message });
            }
        }
    }
    panic!("missing error response for request {id}");
}

pub fn notifications<'a>(messages: &'a [Message], method: &str) -> Vec<&'a Value> {
    messages
        .iter()
        .filter_map(|message| match message {
            Message::Notification {
                method: actual,
                params,
                ..
            } if actual == method => params.as_ref(),
            _ => None,
        })
        .collect()
}

pub fn publishes_for<'a>(messages: &'a [Message], uri: &Url) -> Vec<&'a Value> {
    notifications(messages, "textDocument/publishDiagnostics")
        .into_iter()
        .filter(|params| params["uri"] == json!(uri.as_str()))
        .collect()
}

pub fn last_publish(messages: &[Message], uri: &Url) -> Option<Value> {
    publishes_for(messages, uri).last().map(|params| (*params).clone())
}

pub fn initialize(id: i64, root: &std::path::Path) -> Message {
    let root_uri = Url::from_directory_path(root).expect("root uri");
    Message::request(
        json!(id),
        "initialize",
        Some(json!({
            "processId": null,
            "rootUri": root_uri,
            "capabilities": {}
        })),
    )
}

pub fn open(uri: &Url, text: &str) -> Message {
    Message::notification(
        "textDocument/didOpen",
        Some(json!({
            "textDocument": {
                "uri": uri,
                "languageId": "subl",
                "version": 1,
                "text": text
            }
        })),
    )
}

pub fn change(uri: &Url, version: i32, range: lsp_types::Range, text: &str) -> Message {
    Message::notification(
        "textDocument/didChange",
        Some(json!({
            "textDocument": { "uri": uri, "version": version },
            "contentChanges": [{ "range": range, "text": text }]
        })),
    )
}

pub fn request(id: i64, method: &str, uri: &Url, extra: Value) -> Message {
    let mut params = json!({ "textDocument": { "uri": uri } });
    if let (Some(target), Value::Object(extra)) = (params.as_object_mut(), extra) {
        for (key, value) in extra {
            target.insert(key, value);
        }
    }
    Message::request(json!(id), method, Some(params))
}

pub fn position_request(
    id: i64,
    method: &str,
    uri: &Url,
    line: u32,
    character: u32,
) -> Message {
    Message::request(
        json!(id),
        method,
        Some(json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character }
        })),
    )
}

pub fn shutdown(id: i64) -> Message {
    Message::request(json!(id), "shutdown", None)
}

/// 0-based line/character of the first occurrence of `needle`.
pub fn position_of(source: &str, needle: &str) -> (u32, u32) {
    let index = source
        .find(needle)
        .unwrap_or_else(|| panic!("missing {needle}"));
    let before = &source[..index];
    let line = before.matches('\n').count() as u32;
    let line_start = before.rfind('\n').map(|index| index + 1).unwrap_or(0);
    let character = source[line_start..index].encode_utf16().count() as u32;
    (line, character)
}

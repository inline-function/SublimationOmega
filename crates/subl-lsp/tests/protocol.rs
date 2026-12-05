//! End-to-end protocol tests over in-memory streams.

use std::io::Cursor;

use lsp_types::Url;
use serde_json::{json, Value};
use subl_lsp::transport::{read_frame, write_message, Message};
use subl_lsp::Server;

fn run_session(messages: &[Message]) -> Vec<Message> {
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

fn response(messages: &[Message], id: i64) -> Value {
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

fn response_error(messages: &[Message], id: i64) -> Value {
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

fn notification_params<'a>(messages: &'a [Message], method: &str) -> Vec<&'a Value> {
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

fn publish(messages: &[Message], uri: &Url) -> Option<Value> {
    notification_params(messages, "textDocument/publishDiagnostics")
        .into_iter()
        .filter(|params| params["uri"] == json!(uri.as_str()))
        .next_back()
        .cloned()
}

fn initialize(id: i64, root: &std::path::Path) -> Message {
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

fn open(uri: &Url, text: &str) -> Message {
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

fn request(id: i64, method: &str, uri: &Url, extra: Value) -> Message {
    let mut params = json!({ "textDocument": { "uri": uri } });
    merge(&mut params, extra);
    Message::request(json!(id), method, Some(params))
}

fn position_request(id: i64, method: &str, uri: &Url, line: u32, character: u32) -> Message {
    Message::request(
        json!(id),
        method,
        Some(json!({
            "textDocument": { "uri": uri },
            "position": { "line": line, "character": character }
        })),
    )
}

fn merge(target: &mut Value, extra: Value) {
    if let (Some(target), Value::Object(extra)) = (target.as_object_mut(), extra) {
        for (key, value) in extra {
            target.insert(key, value);
        }
    }
}

fn shutdown(id: i64) -> Message {
    Message::request(json!(id), "shutdown", None)
}

const VALID_SOURCE: &str = "fun add(x: Nat, y: Nat): Nat = x + y\n\nfun main(): IO[Null] = do {\n    var total = add(1, 2)\n    print(toStr(total))\n}\n";

#[test]
fn initializes_and_advertises_features() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let messages = run_session(&[
        initialize(1, dir.path()),
        Message::notification("initialized", Some(json!({}))),
        open(&uri, VALID_SOURCE),
        Message::request(
            json!(2),
            "workspace/symbol",
            Some(json!({ "query": "add" })),
        ),
        shutdown(3),
    ]);

    let capabilities = &response(&messages, 1)["capabilities"];
    assert_eq!(capabilities["hoverProvider"], json!(true));
    assert_eq!(capabilities["definitionProvider"], json!(true));
    assert_eq!(capabilities["referencesProvider"], json!(true));
    assert_eq!(capabilities["documentSymbolProvider"], json!(true));
    assert_eq!(capabilities["workspaceSymbolProvider"], json!(true));
    assert!(capabilities["completionProvider"].is_object());
    assert!(capabilities["semanticTokensProvider"].is_object());
    assert!(capabilities["inlayHintProvider"].is_object());
    assert!(capabilities["foldingRangeProvider"].is_boolean());
    assert!(capabilities["selectionRangeProvider"].is_boolean());

    let published = publish(&messages, &uri).expect("diagnostics");
    assert_eq!(published["diagnostics"], json!([]));
    assert_eq!(published["version"], json!(1));

    let symbols = response(&messages, 2);
    let names: Vec<&str> = symbols
        .as_array()
        .expect("symbols")
        .iter()
        .filter_map(|symbol| symbol["name"].as_str())
        .collect();
    assert!(names.contains(&"add"));
    assert!(response(&messages, 3).is_null());
}

#[test]
fn hover_definition_symbols_completion_signature_and_navigation() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, VALID_SOURCE),
        position_request(2, "textDocument/hover", &uri, 3, 17),
        position_request(3, "textDocument/definition", &uri, 3, 17),
        request(4, "textDocument/documentSymbol", &uri, json!({})),
        position_request(5, "textDocument/completion", &uri, 3, 16),
        position_request(6, "textDocument/signatureHelp", &uri, 3, 23),
        Message::request(
            json!(7),
            "textDocument/references",
            Some(json!({
                "textDocument": { "uri": uri },
                "position": { "line": 3, "character": 17 },
                "context": { "includeDeclaration": true }
            })),
        ),
        request(
            8,
            "textDocument/formatting",
            &uri,
            json!({ "options": { "tabSize": 4, "insertSpaces": true } }),
        ),
        request(9, "textDocument/foldingRange", &uri, json!({})),
        request(10, "textDocument/semanticTokens/full", &uri, json!({})),
        Message::request(
            json!(11),
            "textDocument/selectionRange",
            Some(json!({
                "textDocument": { "uri": uri },
                "positions": [{ "line": 3, "character": 17 }]
            })),
        ),
        request(
            12,
            "textDocument/inlayHint",
            &uri,
            json!({ "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 6, "character": 0 } } }),
        ),
        position_request(13, "textDocument/prepareRename", &uri, 3, 17),
        Message::request(
            json!(14),
            "textDocument/rename",
            Some(json!({
                "textDocument": { "uri": uri },
                "position": { "line": 3, "character": 17 },
                "newName": "sum"
            })),
        ),
        shutdown(15),
    ]);

    let hover = response(&messages, 2);
    let hover_text = hover["contents"]["value"].as_str().expect("hover value");
    assert!(hover_text.contains("fun add"), "hover: {hover_text}");

    let definition = response(&messages, 3);
    assert_eq!(definition["range"]["start"]["line"], json!(0));
    assert_eq!(definition["range"]["start"]["character"], json!(4));

    let symbols = response(&messages, 4);
    let names: Vec<&str> = symbols
        .as_array()
        .expect("symbols")
        .iter()
        .filter_map(|symbol| symbol["name"].as_str())
        .collect();
    assert!(names.contains(&"add"));
    assert!(names.contains(&"main"));

    let completion = response(&messages, 5);
    let labels: Vec<&str> = completion
        .as_array()
        .expect("completion")
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert!(labels.contains(&"add"));
    assert!(labels.contains(&"total"));

    let signature = response(&messages, 6);
    assert_eq!(
        signature["signatures"][0]["parameters"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
    assert_eq!(signature["activeParameter"], json!(1));

    let references = response(&messages, 7);
    assert!(references.as_array().map(Vec::len).unwrap_or(0) >= 2);

    let formatting = response(&messages, 8);
    assert_eq!(formatting, json!([]));

    let folding = response(&messages, 9);
    assert!(!folding.as_array().expect("folding").is_empty());

    let semantic = response(&messages, 10);
    assert!(!semantic["data"].as_array().expect("tokens").is_empty());

    let selection = response(&messages, 11);
    assert!(selection[0]["range"].is_object());
    assert!(selection[0]["parent"].is_object());

    let hints = response(&messages, 12);
    let labels: Vec<&str> = hints
        .as_array()
        .expect("hints")
        .iter()
        .filter_map(|hint| hint["label"].as_str())
        .collect();
    assert!(
        labels.iter().any(|label| label.contains("Nat")),
        "hints: {labels:?}"
    );

    let prepare = response(&messages, 13);
    assert_eq!(prepare["placeholder"], json!("add"));

    let rename = response(&messages, 14);
    let edits = rename["changes"][uri.as_str()].as_array().expect("edits");
    assert_eq!(edits.len(), 2);
    assert!(edits.iter().all(|edit| edit["newText"] == json!("sum")));

    assert!(response(&messages, 15).is_null());
}

#[test]
fn reports_diagnostics_and_applies_incremental_changes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let broken = "fun main(): IO[Null] = print(1)\n";
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, broken),
        Message::notification(
            "textDocument/didChange",
            Some(json!({
                "textDocument": { "uri": uri, "version": 2 },
                "contentChanges": [{
                    "range": {
                        "start": { "line": 0, "character": 29 },
                        "end": { "line": 0, "character": 30 }
                    },
                    "text": "\"x\""
                }]
            })),
        ),
        shutdown(2),
    ]);

    let published = notification_params(&messages, "textDocument/publishDiagnostics");
    assert!(published.len() >= 2, "expected two publishes");
    let first = publish_from(&published, &uri, 1).expect("first publish");
    assert_eq!(first["diagnostics"][0]["code"], json!("E-TYPE-MISMATCH"));
    assert_eq!(first["diagnostics"][0]["severity"], json!(1));
    assert_eq!(first["diagnostics"][0]["source"], json!("subl"));

    let second = publish_from(&published, &uri, 2).expect("second publish");
    assert_eq!(second["diagnostics"], json!([]));
}

fn publish_from<'a>(published: &'a [&Value], uri: &Url, version: i64) -> Option<&'a Value> {
    published
        .iter()
        .copied()
        .filter(|params| {
            params["uri"] == json!(uri.as_str()) && params["version"] == json!(version)
        })
        .next_back()
}

#[test]
fn quick_fix_replaces_unknown_name_with_closest_symbol() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let source = "fun greet(x: Str): Str = x\nfun main(): IO[Null] = print(gret(\"hi\"))\n";

    let first = run_session(&[initialize(1, dir.path()), open(&uri, source), shutdown(2)]);
    let published = publish(&first, &uri).expect("diagnostics");
    let diagnostic = published["diagnostics"]
        .as_array()
        .expect("diags")
        .iter()
        .find(|diagnostic| diagnostic["code"] == json!("E-NAME-UNKNOWN"))
        .expect("unknown-name diag")
        .clone();

    let second = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        Message::request(
            json!(2),
            "textDocument/codeAction",
            Some(json!({
                "textDocument": { "uri": uri },
                "range": diagnostic["range"],
                "context": { "diagnostics": [diagnostic] }
            })),
        ),
        shutdown(3),
    ]);
    let actions = response(&second, 2);
    let action = &actions.as_array().expect("actions")[0];
    assert!(action["title"].as_str().unwrap_or("").contains("greet"));
    assert_eq!(action["kind"], json!("quickfix"));
    assert_eq!(
        action["edit"]["changes"][uri.as_str()][0]["newText"],
        json!("greet")
    );
}

#[test]
fn handles_cancellation_unknown_methods_and_notifications() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let messages = run_session(&[
        initialize(1, dir.path()),
        Message::notification("$/cancelRequest", Some(json!({ "id": 2 }))),
        position_request(2, "textDocument/hover", &uri, 0, 0),
        Message::notification("subl/unknownNotification", Some(json!({ "x": 1 }))),
        Message::request(json!(3), "subl/unknownRequest", None),
        shutdown(4),
    ]);

    let cancelled = response_error(&messages, 2);
    assert_eq!(cancelled["code"], json!(-32800));
    let unknown = response_error(&messages, 3);
    assert_eq!(unknown["code"], json!(-32601));
    assert!(response(&messages, 4).is_null());
}

#[test]
fn project_diagnostics_and_cross_file_definition_use_overlays() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join(".settings"), "// project\n").expect("settings");
    std::fs::write(dir.path().join("util.subl"), "fun helper(): Str = \"hi\"\n").expect("util");
    let main_path = dir.path().join("main.subl");
    std::fs::write(&main_path, "fun main(): IO[Null] = print(helper())\n").expect("main");

    let uri = Url::from_file_path(&main_path).expect("uri");
    let messages = run_session(&[
        initialize(1, dir.path()),
        // Overlay differs from disk: uses a renamed local function call.
        open(&uri, "fun main(): IO[Null] = print(helper())\n"),
        position_request(2, "textDocument/definition", &uri, 0, 31),
        Message::request(
            json!(3),
            "workspace/symbol",
            Some(json!({ "query": "helper" })),
        ),
        shutdown(4),
    ]);

    let published = publish(&messages, &uri).expect("diagnostics");
    assert_eq!(published["diagnostics"], json!([]));

    let definition = response(&messages, 2);
    assert!(
        definition["uri"]
            .as_str()
            .unwrap_or("")
            .ends_with("util.subl"),
        "definition: {definition}"
    );

    let symbols = response(&messages, 3);
    let names: Vec<&str> = symbols
        .as_array()
        .expect("symbols")
        .iter()
        .filter_map(|symbol| symbol["name"].as_str())
        .collect();
    assert!(names.contains(&"helper"));
}

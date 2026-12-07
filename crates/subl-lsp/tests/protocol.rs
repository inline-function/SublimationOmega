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

/// 0-based line/character of the first occurrence of `needle`.
fn position_of(source: &str, needle: &str) -> (u32, u32) {
    let index = source
        .find(needle)
        .unwrap_or_else(|| panic!("missing {needle}"));
    let before = &source[..index];
    let line = before.matches('\n').count() as u32;
    let line_start = before.rfind('\n').map(|index| index + 1).unwrap_or(0);
    let character = source[line_start..index].encode_utf16().count() as u32;
    (line, character)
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
    // `total` is not yet in scope at its own initializer; scope-aware
    // completion must not offer it there.
    assert!(!labels.contains(&"total"), "labels: {labels:?}");
    assert!(labels.contains(&"var"));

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
fn hover_falls_back_to_plain_text_when_client_does_not_support_markdown() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let root_uri = Url::from_directory_path(dir.path()).expect("root uri");
    let source =
        "fun add(a: Nat, b: Nat): Nat = a + b\n\nfun main(): IO[Null] = print(toStr(add(1, 2)))\n";
    let (line, character) = position_of(source, "add(1, 2)");
    let messages = run_session(&[
        Message::request(
            json!(1),
            "initialize",
            Some(json!({
                "processId": null,
                "rootUri": root_uri,
                "capabilities": {
                    "textDocument": {
                        "hover": { "contentFormat": ["plaintext"] }
                    }
                }
            })),
        ),
        open(&uri, source),
        position_request(2, "textDocument/hover", &uri, line, character + 1),
        shutdown(3),
    ]);
    let hover = response(&messages, 2);
    assert_eq!(hover["contents"]["kind"], json!("plaintext"));
    let value = hover["contents"]["value"].as_str().expect("hover value");
    assert!(!value.contains("**"), "{value}");
    assert!(!value.contains("```"), "{value}");
    assert!(value.contains("function add"), "{value}");
}

#[test]
fn completion_hover_and_signature_help_cover_do_and_builtins() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let source = "fun main(): IO[Null] = do {\n    print(toStr(1))\n}\n";
    let (line, character) = position_of(source, "print");
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        position_request(2, "textDocument/completion", &uri, line, character),
        position_request(3, "textDocument/hover", &uri, line, character + 2),
        position_request(4, "textDocument/signatureHelp", &uri, line, character + 6),
        shutdown(5),
    ]);

    let completion = response(&messages, 2);
    let labels: Vec<&str> = completion
        .as_array()
        .expect("completion")
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert!(labels.contains(&"print"), "labels: {labels:?}");
    assert!(labels.contains(&"toStr"), "labels: {labels:?}");

    let hover = response(&messages, 3);
    let hover_text = hover["contents"]["value"].as_str().expect("hover");
    assert!(hover_text.contains("builtin"), "hover: {hover_text}");
    assert!(hover_text.contains("IO[Null]"), "hover: {hover_text}");

    let signature = response(&messages, 4);
    let label = signature["signatures"][0]["label"]
        .as_str()
        .expect("signature label");
    assert!(label.contains("print"), "signature: {label}");
    assert!(label.contains("IO[Null]"), "signature: {label}");
}

#[test]
fn proof_state_and_analysis_stats_requests() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("main.subl");
    let uri = Url::from_file_path(&path).expect("uri");
    let source = r#"
fun f(n: Nat)<n > 0>: Nat<n + 1 > 0> {
    axiom n > 0
    ∴ n > 0
    n + 1
}
"#;
    std::fs::write(&path, source).expect("write source");
    let (line, character) = position_of(source, "∴");
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        position_request(2, "subl/proofState", &uri, line, character),
        request(3, "subl/analysisStats", &uri, json!({})),
        Message::request(
            json!(4),
            "workspace/executeCommand",
            Some(json!({
                "command": "subl.showGoal",
                "arguments": [
                    uri.as_str(),
                    { "line": line, "character": character }
                ]
            })),
        ),
        Message::request(
            json!(5),
            "workspace/executeCommand",
            Some(json!({
                "command": "subl.showProofStatus",
                "arguments": [uri.as_str()]
            })),
        ),
    ]);

    let state = response(&messages, 2);
    assert_eq!(state["function"], json!("f"));
    assert!(
        state["goal"]["text"]
            .as_str()
            .is_some_and(|text| text.contains("n > 0")),
        "{state}"
    );
    assert!(
        state["preconditions"].as_array().is_some_and(|items| items
            .iter()
            .any(|item| item.as_str().is_some_and(|text| text.contains("n > 0")))),
        "{state}"
    );

    let stats = response(&messages, 3);
    assert!(
        stats
            .as_str()
            .is_some_and(|stats| stats.contains("parses=")),
        "{stats}"
    );
    assert_eq!(response(&messages, 4)["function"], json!("f"));
    let summary = response(&messages, 5);
    assert_eq!(summary["total"], json!(2));
    assert_eq!(summary["proven"], json!(2));
    let kinds: Vec<&str> = summary["goals"]
        .as_array()
        .expect("goals")
        .iter()
        .filter_map(|goal| goal["kind"].as_str())
        .collect();
    assert!(kinds.contains(&"postcondition"), "{kinds:?}");
    assert!(kinds.contains(&"assert"), "{kinds:?}");
}

#[test]
fn diagnostics_are_reused_for_unchanged_documents() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let source = "fun main(): Null {\n    missing\n}\n";
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        request(
            2,
            "textDocument/diagnostic",
            &uri,
            json!({ "previousResultId": null }),
        ),
        request(
            3,
            "textDocument/diagnostic",
            &uri,
            json!({ "previousResultId": null }),
        ),
        request(4, "subl/analysisStats", &uri, json!({})),
    ]);

    assert!(response(&messages, 2)["items"].is_array());
    assert!(response(&messages, 3)["items"].is_array());
    let stats = response(&messages, 4);
    let stats = stats.as_str().expect("stats report");
    let hits: u64 = stats
        .split_whitespace()
        .find_map(|part| part.strip_prefix("diag_hits="))
        .and_then(|value| value.parse().ok())
        .expect("diag_hits counter");
    assert!(hits >= 2, "{stats}");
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

#[test]
fn pull_diagnostics_full_unchanged_and_workspace() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");

    let first = run_session(&[
        initialize(1, dir.path()),
        open(&uri, VALID_SOURCE),
        request(2, "textDocument/diagnostic", &uri, json!({})),
        Message::request(
            json!(3),
            "workspace/diagnostic",
            Some(json!({ "previousResultIds": [] })),
        ),
        shutdown(4),
    ]);
    let report = response(&first, 2);
    assert_eq!(report["kind"], json!("full"));
    assert_eq!(report["items"], json!([]));
    let result_id = report["resultId"].as_str().expect("result id").to_string();
    let workspace = response(&first, 3);
    let items = workspace["items"].as_array().expect("workspace items");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["kind"], json!("full"));
    assert_eq!(items[0]["uri"], json!(uri.as_str()));

    let second = run_session(&[
        initialize(1, dir.path()),
        open(&uri, VALID_SOURCE),
        Message::request(
            json!(2),
            "textDocument/diagnostic",
            Some(json!({ "textDocument": { "uri": uri }, "previousResultId": result_id })),
        ),
        Message::request(
            json!(3),
            "workspace/diagnostic",
            Some(json!({
                "previousResultIds": [{ "uri": uri, "value": result_id }]
            })),
        ),
        shutdown(4),
    ]);
    let report = response(&second, 2);
    assert_eq!(report["kind"], json!("unchanged"));
    assert_eq!(report["resultId"], json!(result_id));
    let workspace = response(&second, 3);
    assert_eq!(workspace["items"][0]["kind"], json!("unchanged"));
}

#[test]
fn local_rename_is_scope_aware_and_refuses_conflicts() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let source = "fun add(x: Nat, y: Nat): Nat = x + y\n";
    let (line, character) = position_of(source, "x + y");

    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        position_request(2, "textDocument/prepareRename", &uri, line, character),
        Message::request(
            json!(3),
            "textDocument/rename",
            Some(json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character },
                "newName": "z"
            })),
        ),
        shutdown(4),
    ]);
    let prepare = response(&messages, 2);
    assert_eq!(prepare["placeholder"], json!("x"));
    let rename = response(&messages, 3);
    let edits = rename["changes"][uri.as_str()].as_array().expect("edits");
    assert_eq!(edits.len(), 2, "edits: {edits:?}");
    assert!(edits.iter().all(|edit| edit["newText"] == json!("z")));

    let conflicting = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        Message::request(
            json!(2),
            "textDocument/rename",
            Some(json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character },
                "newName": "y"
            })),
        ),
        shutdown(3),
    ]);
    let error = response_error(&conflicting, 2);
    assert_eq!(error["code"], json!(-32602));
    assert!(
        error["message"].as_str().unwrap_or("").contains("捕获"),
        "error: {error}"
    );
}

const POINT_SOURCE: &str = "struct Point(x: Nat, y: Nat)\n\nfun Point.offset(): Nat = self.x\n\nfun main(): IO[Null] = do {\n    var p: Point = Point(1, 2)\n    var q = Point(3, 4)\n    print(toStr(p.x))\n}\n";

#[test]
fn type_aware_completion_signature_and_inlay_hints() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let (dot_line, dot_character) = position_of(POINT_SOURCE, "p.x");
    let (value_line, value_character) = position_of(POINT_SOURCE, "Point(1, 2)");
    let (arg_line, arg_character) = position_of(POINT_SOURCE, "2)");

    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, POINT_SOURCE),
        position_request(
            2,
            "textDocument/completion",
            &uri,
            dot_line,
            dot_character + 2,
        ),
        position_request(
            3,
            "textDocument/completion",
            &uri,
            value_line,
            value_character,
        ),
        position_request(
            4,
            "textDocument/signatureHelp",
            &uri,
            arg_line,
            arg_character,
        ),
        request(
            5,
            "textDocument/inlayHint",
            &uri,
            json!({ "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 8, "character": 0 } } }),
        ),
        shutdown(6),
    ]);

    let fields = response(&messages, 2);
    let labels: Vec<&str> = fields
        .as_array()
        .expect("completion")
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert!(labels.contains(&"x"), "labels: {labels:?}");
    assert!(labels.contains(&"y"), "labels: {labels:?}");
    assert!(labels.contains(&"offset"), "labels: {labels:?}");

    let expected = response(&messages, 3);
    let labels: Vec<&str> = expected
        .as_array()
        .expect("completion")
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert!(
        labels.contains(&"Point"),
        "expected-type labels: {labels:?}"
    );

    let signature = response(&messages, 4);
    assert_eq!(
        signature["signatures"][0]["parameters"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
    assert!(signature["signatures"][0]["label"]
        .as_str()
        .unwrap_or("")
        .contains("x: Nat"));

    let hints = response(&messages, 5);
    let labels: Vec<&str> = hints
        .as_array()
        .expect("hints")
        .iter()
        .filter_map(|hint| hint["label"].as_str())
        .collect();
    assert!(labels.contains(&"x:"), "hints: {labels:?}");
    assert!(labels.contains(&": Point"), "hints: {labels:?}");
}

#[test]
fn module_qualified_completion_and_code_action() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join(".settings"), "// project\n").expect("settings");
    std::fs::create_dir(dir.path().join("util")).expect("util dir");
    std::fs::write(
        dir.path().join("util").join("helper.subl"),
        "fun help(): Str = \"hi\"\n",
    )
    .expect("helper");
    let main_path = dir.path().join("main.subl");
    let source = "fun main(): IO[Null] = print(util::help())\n";
    std::fs::write(&main_path, source).expect("main");
    let uri = Url::from_file_path(&main_path).expect("uri");
    let (line, character) = position_of(source, "help()");

    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        position_request(2, "textDocument/completion", &uri, line, character),
        shutdown(3),
    ]);
    let completion = response(&messages, 2);
    let labels: Vec<&str> = completion
        .as_array()
        .expect("completion")
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert!(labels.contains(&"help"), "labels: {labels:?}");

    let bad_source = "fun main(): IO[Null] = print(help())\n";
    std::fs::write(&main_path, bad_source).expect("bad main");
    let (line, character) = position_of(bad_source, "help()");
    let first = run_session(&[
        initialize(1, dir.path()),
        open(&uri, bad_source),
        shutdown(2),
    ]);
    let published = publish(&first, &uri).expect("diagnostics");
    let diagnostic = published["diagnostics"]
        .as_array()
        .expect("diags")
        .iter()
        .find(|diagnostic| diagnostic["code"] == json!("E-NAME-UNKNOWN"))
        .expect("unknown name")
        .clone();
    let second = run_session(&[
        initialize(1, dir.path()),
        open(&uri, bad_source),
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
    let _ = (line, character);
    let actions = response(&second, 2);
    let actions = actions.as_array().expect("actions");
    assert!(
        actions.iter().any(|action| action["title"]
            .as_str()
            .unwrap_or("")
            .contains("util::help")),
        "actions: {actions:?}"
    );
}

#[test]
fn type_definition_highlight_code_lens_and_range_formatting() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let (line, character) = position_of(POINT_SOURCE, "p.x");

    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, POINT_SOURCE),
        position_request(2, "textDocument/typeDefinition", &uri, line, character),
        position_request(3, "textDocument/documentHighlight", &uri, line, character),
        shutdown(4),
    ]);
    let definition = response(&messages, 2);
    assert_eq!(definition["range"]["start"]["line"], json!(0));
    let highlights = response(&messages, 3).as_array().expect("highlights").len();
    assert!(highlights >= 2, "highlights: {highlights}");

    let proof_source =
        "fun main(): IO[Null] {\n    axiom True\n    \u{2234} True\n    print(\"ok\")\n}\n";
    let proof_uri = Url::from_file_path(dir.path().join("proof.subl")).expect("uri");
    let proof = run_session(&[
        initialize(1, dir.path()),
        open(&proof_uri, proof_source),
        request(2, "textDocument/codeLens", &proof_uri, json!({})),
        shutdown(3),
    ]);
    let lenses = response(&proof, 2);
    let lenses = lenses.as_array().expect("lenses");
    assert!(!lenses.is_empty(), "lenses empty");
    assert!(
        lenses[0]["command"]["title"]
            .as_str()
            .unwrap_or("")
            .contains("proof"),
        "lenses: {lenses:?}"
    );

    let padded = "fun main(): IO[Null] = print(\"ok\")   \n";
    let padded_uri = Url::from_file_path(dir.path().join("padded.subl")).expect("uri");
    let formatting = run_session(&[
        initialize(1, dir.path()),
        open(&padded_uri, padded),
        Message::request(
            json!(2),
            "textDocument/rangeFormatting",
            Some(json!({
                "textDocument": { "uri": padded_uri },
                "range": {
                    "start": { "line": 0, "character": 0 },
                    "end": { "line": 0, "character": 40 }
                },
                "options": { "tabSize": 4, "insertSpaces": true }
            })),
        ),
        shutdown(3),
    ]);
    let edits = response(&formatting, 2);
    let edits = edits.as_array().expect("edits");
    assert_eq!(edits.len(), 1);
    assert!(!edits[0]["newText"].as_str().unwrap_or("").contains("   \n"));
}

#[test]
fn call_hierarchy_incoming_and_outgoing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let source =
        "fun add(x: Nat, y: Nat): Nat = x + y\n\nfun main(): IO[Null] = print(toStr(add(1, 2)))\n";
    let (add_line, add_character) = position_of(source, "add(x");
    let (main_line, main_character) = position_of(source, "main()");

    let prepared = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        position_request(
            2,
            "textDocument/prepareCallHierarchy",
            &uri,
            add_line,
            add_character,
        ),
        shutdown(3),
    ]);
    let add_item = response(&prepared, 2)[0].clone();
    assert_eq!(add_item["name"], json!("add"));

    let called = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        Message::request(
            json!(2),
            "callHierarchy/incomingCalls",
            Some(json!({ "item": add_item })),
        ),
        shutdown(3),
    ]);
    let incoming = response(&called, 2);
    let incoming = incoming.as_array().expect("incoming");
    assert_eq!(incoming.len(), 1);
    assert_eq!(incoming[0]["from"]["name"], json!("main"));

    let prepared = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        position_request(
            2,
            "textDocument/prepareCallHierarchy",
            &uri,
            main_line,
            main_character,
        ),
        shutdown(3),
    ]);
    let main_item = response(&prepared, 2)[0].clone();
    let outgoing = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        Message::request(
            json!(2),
            "callHierarchy/outgoingCalls",
            Some(json!({ "item": main_item })),
        ),
        shutdown(3),
    ]);
    let outgoing = response(&outgoing, 2);
    let outgoing = outgoing.as_array().expect("outgoing");
    assert!(outgoing
        .iter()
        .any(|call| call["to"]["name"] == json!("add")));
}

#[test]
fn code_actions_cover_exhaustiveness_strategies_axioms_and_skeletons() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let source = "struct Aa(x: Nat)\nstruct Bb(y: Nat)\ntype T = Aa | Bb\n\nfun f(t: T): Nat = when(t) {\n    is Aa(x) -> x\n}\n\nfun main(): IO[Null] = print(toStr(f(Aa(1))))\n";
    let whole = json!({
        "start": { "line": 0, "character": 0 },
        "end": { "line": 20, "character": 0 }
    });
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        Message::request(
            json!(2),
            "textDocument/codeAction",
            Some(json!({
                "textDocument": { "uri": uri },
                "range": whole,
                "context": { "diagnostics": [] }
            })),
        ),
        shutdown(3),
    ]);
    let actions = response(&messages, 2);
    let actions = actions.as_array().expect("actions");
    assert!(
        actions
            .iter()
            .any(|action| action["title"].as_str().unwrap_or("").contains("when")),
        "actions: {actions:?}"
    );

    let strategy_source =
        "fun main(): IO[Null] = do {\n    #linarith[1 + 1 = 3]\n    print(\"ok\")\n}\n";
    let strategy_uri = Url::from_file_path(dir.path().join("strategy.subl")).expect("uri");
    let (line, character) = position_of(strategy_source, "#linarith");
    let strategy_diag = json!({
        "range": {
            "start": { "line": line, "character": character },
            "end": { "line": line, "character": character + 9 }
        },
        "severity": 1,
        "code": "E-STRATEGY-FAIL",
        "source": "subl",
        "message": "strategy failed"
    });
    let axiom_diag = json!({
        "range": strategy_diag["range"],
        "severity": 1,
        "code": "E-CANNOT-PROVE",
        "source": "subl",
        "message": "cannot prove"
    });
    let strategy = run_session(&[
        initialize(1, dir.path()),
        open(&strategy_uri, strategy_source),
        Message::request(
            json!(2),
            "textDocument/codeAction",
            Some(json!({
                "textDocument": { "uri": strategy_uri },
                "range": strategy_diag["range"],
                "context": { "diagnostics": [strategy_diag.clone(), axiom_diag.clone()] }
            })),
        ),
        shutdown(3),
    ]);
    let actions = response(&strategy, 2);
    let actions = actions.as_array().expect("actions");
    assert!(
        actions
            .iter()
            .any(|action| action["title"].as_str().unwrap_or("").contains("#auto")),
        "actions: {actions:?}"
    );
    assert!(
        actions
            .iter()
            .any(|action| action["title"].as_str().unwrap_or("").contains("axiom")),
        "actions: {actions:?}"
    );

    let contract_source = "fun add(x: Nat, y: Nat): Nat = x + y\n";
    let contract_uri = Url::from_file_path(dir.path().join("contract.subl")).expect("uri");
    let contract = run_session(&[
        initialize(1, dir.path()),
        open(&contract_uri, contract_source),
        Message::request(
            json!(2),
            "textDocument/codeAction",
            Some(json!({
                "textDocument": { "uri": contract_uri },
                "range": {
                    "start": { "line": 0, "character": 0 },
                    "end": { "line": 0, "character": 40 }
                },
                "context": { "diagnostics": [] }
            })),
        ),
        shutdown(3),
    ]);
    let actions = response(&contract, 2);
    let actions = actions.as_array().expect("actions");
    assert!(
        actions
            .iter()
            .any(|action| action["kind"] == json!("refactor")
                && action["edit"]["changes"][contract_uri.as_str()][0]["newText"]
                    .as_str()
                    .unwrap_or("")
                    .contains("$1 : Any")),
        "actions: {actions:?}"
    );

    let missing_source = "fun main(): IO[Null] = print(missing(1, 2))\n";
    let missing_uri = Url::from_file_path(dir.path().join("missing.subl")).expect("uri");
    let missing = run_session(&[
        initialize(1, dir.path()),
        open(&missing_uri, missing_source),
        Message::request(
            json!(2),
            "textDocument/codeAction",
            Some(json!({
                "textDocument": { "uri": missing_uri },
                "range": whole,
                "context": { "diagnostics": [] }
            })),
        ),
        shutdown(3),
    ]);
    let actions = response(&missing, 2);
    let actions = actions.as_array().expect("actions");
    assert!(
        actions.iter().any(|action| action["title"]
            .as_str()
            .unwrap_or("")
            .contains("生成函数骨架")),
        "actions: {actions:?}"
    );
}

#[test]
fn unknown_field_quick_fix_uses_receiver_type() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let source = "struct Point(x: Nat, y: Nat)\n\nfun main(): IO[Null] = do {\n    var p: Point = Point(1, 2)\n    print(toStr(p.xx))\n}\n";
    let (line, character) = position_of(source, "p.xx");
    let diagnostic = json!({
        "range": {
            "start": { "line": line, "character": character },
            "end": { "line": line, "character": character + 4 }
        },
        "severity": 1,
        "code": "E-UNKNOWN-FIELD",
        "source": "subl",
        "message": "no such field"
    });
    let messages = run_session(&[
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
    let actions = response(&messages, 2);
    let actions = actions.as_array().expect("actions");
    assert!(
        actions
            .iter()
            .any(|action| action["edit"]["changes"][uri.as_str()][0]["newText"] == json!("x")),
        "actions: {actions:?}"
    );
}

#[test]
fn format_on_save_and_settings_watching() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join(".settings"), "// project\n").expect("settings");
    let main_path = dir.path().join("main.subl");
    let source = "fun main(): IO[Null] = print(\"ok\")   \n";
    std::fs::write(&main_path, source).expect("main");
    let uri = Url::from_file_path(&main_path).expect("uri");
    let settings_uri = Url::from_file_path(dir.path().join(".settings")).expect("settings uri");

    let messages = run_session(&[
        Message::request(
            json!(1),
            "initialize",
            Some(json!({
                "processId": null,
                "rootUri": Url::from_directory_path(dir.path()).expect("root"),
                "capabilities": {},
                "initializationOptions": { "formatOnSave": true }
            })),
        ),
        Message::notification("initialized", Some(json!({}))),
        open(&uri, source),
        Message::notification(
            "textDocument/didSave",
            Some(json!({ "textDocument": { "uri": uri } })),
        ),
        Message::notification(
            "workspace/didChangeWatchedFiles",
            Some(json!({
                "changes": [{ "uri": settings_uri, "type": 2 }]
            })),
        ),
        shutdown(2),
    ]);

    let apply_edit = messages.iter().find_map(|message| match message {
        Message::Request { method, params, .. } if method == "workspace/applyEdit" => {
            params.clone()
        }
        _ => None,
    });
    let params = apply_edit.expect("format-on-save applyEdit request");
    let edits = params["edit"]["changes"][uri.as_str()]
        .as_array()
        .expect("edits");
    assert!(
        !edits[0]["newText"].as_str().unwrap_or("").contains("   \n"),
        "edits: {edits:?}"
    );

    let registration = messages.iter().find_map(|message| match message {
        Message::Request { method, params, .. } if method == "client/registerCapability" => {
            params.clone()
        }
        _ => None,
    });
    let registration = registration.expect("watch registration");
    assert!(
        registration["registrations"][0]["registerOptions"]["watchers"]
            .as_array()
            .map(|watchers| !watchers.is_empty())
            .unwrap_or(false)
    );

    let publishes = notification_params(&messages, "textDocument/publishDiagnostics")
        .into_iter()
        .filter(|params| params["uri"] == json!(uri.as_str()))
        .count();
    assert!(publishes >= 2, "settings change republishes: {publishes}");
}

#[test]
fn trait_member_completion_and_constructor_signature() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let source = "trait Area { fun area(): Nat }\n\nstruct Rect(w: Nat, h: Nat)\nfun Rect.area(): Nat = self.w * self.h\n\nfun main(): IO[Null] = do {\n    var shape: Area = Rect(2, 5)\n    print(toStr(shape.area()))\n}\n";
    let (line, character) = position_of(source, "shape.area");
    let (call_line, call_character) = position_of(source, "2, 5");
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        position_request(2, "textDocument/completion", &uri, line, character + 6),
        position_request(
            3,
            "textDocument/signatureHelp",
            &uri,
            call_line,
            call_character + 3,
        ),
        shutdown(4),
    ]);
    let completion = response(&messages, 2);
    let labels: Vec<&str> = completion
        .as_array()
        .expect("completion")
        .iter()
        .filter_map(|item| item["label"].as_str())
        .collect();
    assert!(labels.contains(&"area"), "labels: {labels:?}");
    let signature = response(&messages, 3);
    assert_eq!(
        signature["signatures"][0]["parameters"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
}

#[test]
fn global_rename_does_not_touch_shadowing_locals() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let source = "fun foo(): Nat = 1\n\nfun main(): IO[Null] = do {\n    var foo = 2\n    print(toStr(foo))\n}\n";
    let (line, character) = position_of(source, "foo(): Nat");
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        Message::request(
            json!(2),
            "textDocument/rename",
            Some(json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character },
                "newName": "bar"
            })),
        ),
        shutdown(3),
    ]);
    let rename = response(&messages, 2);
    let edits = rename["changes"][uri.as_str()].as_array().expect("edits");
    assert_eq!(edits.len(), 1, "edits: {edits:?}");
    assert_eq!(edits[0]["newText"], json!("bar"));
}

#[test]
fn inlay_hints_map_contract_parameter_references() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let source = "fun safeDiv(a: Int, b: Int)<$2 != 0>: Int = a / b\n";
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        request(
            2,
            "textDocument/inlayHint",
            &uri,
            json!({ "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 1, "character": 0 } } }),
        ),
        shutdown(3),
    ]);
    let hints = response(&messages, 2);
    let labels: Vec<&str> = hints
        .as_array()
        .expect("hints")
        .iter()
        .filter_map(|hint| hint["label"].as_str())
        .collect();
    assert!(
        labels.iter().any(|label| label.contains("b")),
        "hints: {labels:?}"
    );
}

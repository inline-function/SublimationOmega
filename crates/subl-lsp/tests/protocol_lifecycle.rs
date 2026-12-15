//! Protocol lifecycle and robustness: capabilities, ordering, errors,
//! incremental updates and session exit codes.

mod common;

use std::io::Cursor;

use common::{
    initialize, open, position_request, request, response, response_error, run_session, shutdown,
};
use lsp_types::Url;
use serde_json::json;
use subl_lsp::Server;

fn run_with_exit_code(messages: &[subl_lsp::transport::Message]) -> (Vec<subl_lsp::transport::Message>, i32) {
    let mut input = Vec::new();
    for message in messages {
        subl_lsp::transport::write_message(&mut input, message).expect("write input");
    }
    let mut output = Vec::new();
    let exit_code = {
        let reader = Cursor::new(input);
        let mut server = Server::new(reader, &mut output);
        server.run().expect("server run");
        server.exit_code()
    };
    let mut cursor = Cursor::new(output);
    let mut replies = Vec::new();
    while let Some(body) = subl_lsp::transport::read_frame(&mut cursor).expect("read frame") {
        replies.push(serde_json::from_slice(&body).expect("decode frame"));
    }
    (replies, exit_code)
}

#[test]
fn initialize_advertises_every_supported_feature() {
    let dir = tempfile::tempdir().expect("tempdir");
    let messages = run_session(&[initialize(1, dir.path()), shutdown(2)]);
    let capabilities = &response(&messages, 1)["capabilities"];
    for provider in [
        "hoverProvider",
        "definitionProvider",
        "typeDefinitionProvider",
        "documentHighlightProvider",
        "referencesProvider",
        "documentSymbolProvider",
        "workspaceSymbolProvider",
        "documentFormattingProvider",
        "documentRangeFormattingProvider",
        "callHierarchyProvider",
        "foldingRangeProvider",
        "selectionRangeProvider",
    ] {
        assert_eq!(capabilities[provider], json!(true), "missing {provider}");
    }
    assert_eq!(
        capabilities["renameProvider"]["prepareProvider"],
        json!(true)
    );
    let action_kinds = capabilities["codeActionProvider"]["codeActionKinds"]
        .as_array()
        .expect("code action kinds");
    assert!(action_kinds.iter().any(|kind| kind == "quickfix"), "{action_kinds:?}");
    assert!(action_kinds.iter().any(|kind| kind == "refactor"), "{action_kinds:?}");
    assert!(capabilities["codeLensProvider"].is_object());
    assert!(capabilities["inlayHintProvider"].is_object());
    assert_eq!(
        capabilities["signatureHelpProvider"]["triggerCharacters"],
        json!(["(", ","])
    );
    assert_eq!(capabilities["positionEncoding"], json!("utf-16"));
    assert_eq!(
        capabilities["textDocumentSync"]["change"],
        json!(2),
        "incremental sync expected"
    );
    assert!(capabilities["completionProvider"].is_object());
    assert!(capabilities["semanticTokensProvider"].is_object());
    assert!(capabilities["diagnosticProvider"].is_object());
    assert!(capabilities["executeCommandProvider"].is_object());
    let triggers = capabilities["completionProvider"]["triggerCharacters"]
        .as_array()
        .expect("trigger characters");
    assert!(!triggers.is_empty(), "no completion trigger characters");
    let commands = capabilities["executeCommandProvider"]["commands"]
        .as_array()
        .expect("commands");
    assert!(commands.iter().any(|command| command == "subl.showGoal"), "{commands:?}");
    assert!(commands.iter().any(|command| command == "subl.showProofStatus"), "{commands:?}");
}

#[test]
fn initialize_twice_is_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let messages = run_session(&[initialize(1, dir.path()), initialize(2, dir.path()), shutdown(3)]);
    let error = response_error(&messages, 2);
    assert_eq!(error["code"], json!(-32600), "{error}");
    assert!(error["message"].as_str().unwrap_or("").contains("initialize"), "{error}");
}

#[test]
fn requests_before_initialize_are_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let messages = run_session(&[
        position_request(1, "textDocument/hover", &uri, 0, 0),
        initialize(2, dir.path()),
        shutdown(3),
    ]);
    let error = response_error(&messages, 1);
    assert_eq!(error["code"], json!(-32002), "{error}");
}

#[test]
fn requests_after_shutdown_are_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let messages = run_session(&[
        initialize(1, dir.path()),
        shutdown(2),
        position_request(3, "textDocument/hover", &uri, 0, 0),
    ]);
    assert!(response(&messages, 2).is_null());
    let error = response_error(&messages, 3);
    assert_eq!(error["code"], json!(-32600), "{error}");
}

#[test]
fn unknown_methods_return_method_not_found() {
    let dir = tempfile::tempdir().expect("tempdir");
    let messages = run_session(&[
        initialize(1, dir.path()),
        subl_lsp::transport::Message::request(json!(2), "subl/unknownRequest", None),
        subl_lsp::transport::Message::notification("subl/unknownNotification", Some(json!({ "x": 1 }))),
        subl_lsp::transport::Message::request(json!(3), "shutdown", None),
    ]);
    let error = response_error(&messages, 2);
    assert_eq!(error["code"], json!(-32601), "{error}");
    assert!(response(&messages, 3).is_null());
}

#[test]
fn invalid_params_return_invalid_params() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let messages = run_session(&[
        initialize(1, dir.path()),
        subl_lsp::transport::Message::request(
            json!(2),
            "textDocument/hover",
            Some(json!({ "textDocument": { "uri": uri } })),
        ),
        subl_lsp::transport::Message::request(
            json!(3),
            "textDocument/hover",
            Some(json!({
                "textDocument": { "uri": uri },
                "position": "not-a-position"
            })),
        ),
        shutdown(4),
    ]);
    assert_eq!(response_error(&messages, 2)["code"], json!(-32602));
    assert_eq!(response_error(&messages, 3)["code"], json!(-32602));
}

#[test]
fn shutdown_then_exit_is_a_clean_session() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (messages, exit_code) = run_with_exit_code(&[
        initialize(1, dir.path()),
        shutdown(2),
        subl_lsp::transport::Message::notification("exit", None),
    ]);
    assert!(response(&messages, 2).is_null());
    assert_eq!(exit_code, 0);
}

#[test]
fn exit_without_shutdown_reports_a_nonzero_code() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (_messages, exit_code) = run_with_exit_code(&[
        initialize(1, dir.path()),
        subl_lsp::transport::Message::notification("exit", None),
    ]);
    assert_eq!(exit_code, 1);
}

#[test]
fn incremental_and_full_changes_update_the_document() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let source = "fun main(): IO[Null] = print(\"a\")\n";
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        // Full replacement: b -> c.
        subl_lsp::transport::Message::notification(
            "textDocument/didChange",
            Some(json!({
                "textDocument": { "uri": uri, "version": 2 },
                "contentChanges": [{ "text": "fun main(): IO[Null] = print(\"c\")\n" }]
            })),
        ),
        // Incremental: c -> d.
        common::change(
            &uri,
            3,
            lsp_types::Range::new(
                lsp_types::Position::new(0, 30),
                lsp_types::Position::new(0, 31),
            ),
            "d",
        ),
        position_request(2, "textDocument/hover", &uri, 0, 26),
        shutdown(3),
    ]);
    let publishes = common::publishes_for(&messages, &uri);
    let versions: Vec<i64> = publishes
        .iter()
        .filter_map(|params| params["version"].as_i64())
        .collect();
    assert_eq!(versions, vec![1, 2, 3], "{versions:?}");
    let hover = response(&messages, 2);
    let text = hover["contents"]["value"].as_str().expect("hover text");
    assert!(text.contains("print"), "{text}");
}

#[test]
fn did_save_with_text_refreshes_the_buffer() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, "fun main(): IO[Null] = print(1)\n"),
        subl_lsp::transport::Message::notification(
            "textDocument/didSave",
            Some(json!({
                "textDocument": { "uri": uri },
                "text": "fun main(): IO[Null] = print(\"ok\")\n"
            })),
        ),
        shutdown(2),
    ]);
    let published = common::last_publish(&messages, &uri).expect("publish after save");
    assert_eq!(published["diagnostics"], json!([]), "{published}");
}

#[test]
fn documents_are_isolated_for_requests() {
    let dir = tempfile::tempdir().expect("tempdir");
    let first = Url::from_file_path(dir.path().join("first.subl")).expect("uri");
    let second = Url::from_file_path(dir.path().join("second.subl")).expect("uri");
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&first, "fun alpha(): Nat = 1\n"),
        open(&second, "fun beta(): Nat = 2\n"),
        position_request(2, "textDocument/hover", &first, 0, 5),
        position_request(3, "textDocument/hover", &second, 0, 5),
        shutdown(4),
    ]);
    let first_hover = response(&messages, 2)["contents"]["value"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let second_hover = response(&messages, 3)["contents"]["value"]
        .as_str()
        .unwrap_or("")
        .to_string();
    assert!(first_hover.contains("alpha"), "{first_hover}");
    assert!(!first_hover.contains("beta"), "{first_hover}");
    assert!(second_hover.contains("beta"), "{second_hover}");
    assert!(!second_hover.contains("alpha"), "{second_hover}");
}

#[test]
fn utf16_positions_survive_astral_characters() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let source = "fun main(): IO[Null] = print(\"😀 ok\")\n";
    // The string contains a surrogate pair; the builtin `print` is before it.
    let (line, character) = common::position_of(source, "print");
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        position_request(2, "textDocument/hover", &uri, line, character + 2),
        shutdown(3),
    ]);
    let hover = response(&messages, 2);
    assert!(hover["contents"]["value"].as_str().unwrap_or("").contains("builtin"), "{hover}");
}

#[test]
fn unknown_notifications_do_not_break_the_session() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, "fun main(): IO[Null] = print(\"ok\")\n"),
        subl_lsp::transport::Message::notification("$/setTrace", Some(json!({ "value": "verbose" }))),
        subl_lsp::transport::Message::notification("workspace/didChangeConfiguration", Some(json!({ "settings": {} }))),
        position_request(2, "textDocument/hover", &uri, 0, 26),
        shutdown(3),
    ]);
    assert!(response(&messages, 2)["contents"].is_object(), "session did not survive");
}

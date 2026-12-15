//! Push and pull diagnostics, incremental edits, close and isolation.

mod common;

use common::{
    change, fixture, initialize, last_publish, open, position_request, request, response,
    response_error, run_session, shutdown,
};
use lsp_types::{NumberOrString, Range, Url};
use serde_json::json;
use subl_lsp::analysis;

fn codes(diagnostics: &[lsp_types::Diagnostic]) -> Vec<String> {
    diagnostics
        .iter()
        .filter_map(|diagnostic| match &diagnostic.code {
            Some(NumberOrString::String(code)) => Some(code.clone()),
            Some(NumberOrString::Number(code)) => Some(code.to_string()),
            None => None,
        })
        .collect()
}

#[test]
fn valid_program_has_no_diagnostics() {
    let fixture = fixture("fun add(x: Nat, y: Nat): Nat = x + y\n\nfun main(): IO[Null] = print(toStr(add(1, 2)))\n");
    let diagnostics = analysis::diagnostics_for_document(&fixture.ir, &fixture.unit, &fixture.doc);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn type_error_reports_code_severity_source_and_range() {
    let fixture = fixture("fun main(): IO[Null] = print(1)\n");
    let diagnostics = analysis::diagnostics_for_document(&fixture.ir, &fixture.unit, &fixture.doc);
    let diagnostic = diagnostics
        .iter()
        .find(|diagnostic| matches!(&diagnostic.code, Some(NumberOrString::String(code)) if code == "E-TYPE-MISMATCH"))
        .expect("type mismatch diagnostic");
    assert_eq!(diagnostic.severity, Some(lsp_types::DiagnosticSeverity::ERROR));
    assert_eq!(diagnostic.source.as_deref(), Some("subl"));
    assert_eq!(diagnostic.range.start.line, 0);
    assert_eq!(diagnostic.range.start.character, 29);
    assert!(diagnostic.message.contains("Nat"), "{}", diagnostic.message);
    assert!(diagnostic.message.contains("Str"), "{}", diagnostic.message);
}

#[test]
fn proof_errors_include_goal_context_and_related_information() {
    let fixture = fixture("fun main(): IO[Null] {\n    axiom True\n    ∴ 1 > 2\n    print(\"ok\")\n}\n");
    let diagnostics = analysis::diagnostics_for_document(&fixture.ir, &fixture.unit, &fixture.doc);
    let diagnostic = diagnostics
        .iter()
        .find(|diagnostic| matches!(&diagnostic.code, Some(NumberOrString::String(code)) if code == "E-CANNOT-PROVE"))
        .expect("cannot-prove diagnostic");
    assert!(diagnostic.message.contains("goal:"), "{}", diagnostic.message);
    assert!(diagnostic.message.contains("1 > 2"), "{}", diagnostic.message);
    assert!(diagnostic.message.contains("context:"), "{}", diagnostic.message);
    let related = diagnostic.related_information.as_ref().expect("related info");
    assert_eq!(related[0].location.uri, fixture.doc.uri);
}

#[test]
fn failing_strategy_reports_strategy_fail() {
    let fixture = fixture("fun main(): IO[Null] {\n    #simp[1 > 2]\n    print(\"ok\")\n}\n");
    let diagnostics = analysis::diagnostics_for_document(&fixture.ir, &fixture.unit, &fixture.doc);
    assert!(codes(&diagnostics).contains(&"E-STRATEGY-FAIL".to_string()), "{diagnostics:?}");
    let diagnostic = diagnostics
        .iter()
        .find(|diagnostic| matches!(&diagnostic.code, Some(NumberOrString::String(code)) if code == "E-STRATEGY-FAIL"))
        .expect("strategy diagnostic");
    assert!(diagnostic.range.end.character > diagnostic.range.start.character);
}

#[test]
fn parse_errors_are_reported_with_parse_codes() {
    let fixture = fixture("fun main(: IO[Null] = print(\"ok\")\n");
    let diagnostics = analysis::diagnostics_for_document(&fixture.ir, &fixture.unit, &fixture.doc);
    assert!(
        codes(&diagnostics).iter().any(|code| code.starts_with("E-PARSE")),
        "{diagnostics:?}"
    );
}

#[test]
fn unknown_names_are_reported() {
    let fixture = fixture("fun main(): IO[Null] = missing()\n");
    let diagnostics = analysis::diagnostics_for_document(&fixture.ir, &fixture.unit, &fixture.doc);
    assert!(codes(&diagnostics).contains(&"E-NAME-UNKNOWN".to_string()), "{diagnostics:?}");
}

#[test]
fn diagnostics_are_sorted_and_deduplicated() {
    let fixture = fixture("fun main(): IO[Null] = print(1)\nfun other(): IO[Null] = print(2)\n");
    let diagnostics = analysis::diagnostics_for_document(&fixture.ir, &fixture.unit, &fixture.doc);
    assert!(diagnostics.len() >= 2, "{diagnostics:?}");
    let mut sorted = diagnostics.clone();
    sorted.sort_by(|left, right| {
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
    assert_eq!(diagnostics, sorted, "diagnostics must be sorted");
}

#[test]
fn pull_diagnostics_full_then_unchanged() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let source = "fun main(): IO[Null] = print(\"ok\")\n";
    let first = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        request(2, "textDocument/diagnostic", &uri, json!({})),
        shutdown(3),
    ]);
    let report = response(&first, 2);
    assert_eq!(report["kind"], json!("full"));
    assert_eq!(report["items"], json!([]));
    let result_id = report["resultId"].as_str().expect("result id").to_string();

    let second = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        request(
            2,
            "textDocument/diagnostic",
            &uri,
            json!({ "previousResultId": result_id }),
        ),
        shutdown(3),
    ]);
    assert_eq!(response(&second, 2)["kind"], json!("unchanged"));
}

#[test]
fn pull_diagnostics_after_edit_returns_a_new_report() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let good = "fun main(): IO[Null] = print(\"ok\")\n";
    let bad = "fun main(): IO[Null] = print(1)\n";
    let first = run_session(&[
        initialize(1, dir.path()),
        open(&uri, good),
        request(2, "textDocument/diagnostic", &uri, json!({})),
        shutdown(3),
    ]);
    let result_id = response(&first, 2)["resultId"].as_str().expect("result id").to_string();

    let second = run_session(&[
        initialize(1, dir.path()),
        open(&uri, bad),
        request(
            2,
            "textDocument/diagnostic",
            &uri,
            json!({ "previousResultId": result_id }),
        ),
        shutdown(3),
    ]);
    let report = response(&second, 2);
    assert_eq!(report["kind"], json!("full"));
    assert_ne!(report["resultId"], json!(result_id));
    assert_eq!(report["items"][0]["code"], json!("E-TYPE-MISMATCH"));
}

#[test]
fn workspace_diagnostics_full_then_unchanged() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let source = "fun main(): IO[Null] = print(\"ok\")\n";
    let first = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        request(
            2,
            "workspace/diagnostic",
            &uri,
            json!({ "previousResultIds": [] }),
        ),
        shutdown(3),
    ]);
    let report = response(&first, 2);
    let items = report["items"].as_array().expect("items");
    assert_eq!(items.len(), 1, "{report}");
    assert_eq!(items[0]["kind"], json!("full"));
    let result_id = items[0]["resultId"].as_str().expect("result id").to_string();

    let second = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        request(
            2,
            "workspace/diagnostic",
            &uri,
            json!({ "previousResultIds": [{ "uri": uri, "value": result_id }] }),
        ),
        shutdown(3),
    ]);
    let report = response(&second, 2);
    assert_eq!(report["items"][0]["kind"], json!("unchanged"), "{report}");
}

#[test]
fn incremental_changes_republish_cleared_and_new_diagnostics() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let broken = "fun main(): IO[Null] = print(1)\n";
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, broken),
        // 1 -> "x" (a Str), which fixes the type error.
        change(&uri, 2, Range::new(lsp_types::Position::new(0, 29), lsp_types::Position::new(0, 30)), "\"x\""),
        // "x" -> 1, which reintroduces it.
        change(&uri, 3, Range::new(lsp_types::Position::new(0, 29), lsp_types::Position::new(0, 32)), "1"),
        shutdown(4),
    ]);
    let publishes = common::publishes_for(&messages, &uri);
    assert!(publishes.len() >= 3, "expected three publishes: {publishes:?}");
    let by_version = |version: i64| {
        publishes
            .iter()
            .copied()
            .filter(|params| params["version"] == json!(version))
            .next_back()
            .cloned()
    };
    assert_eq!(by_version(1).expect("v1")["diagnostics"][0]["code"], json!("E-TYPE-MISMATCH"));
    assert_eq!(by_version(2).expect("v2")["diagnostics"], json!([]));
    assert_eq!(by_version(3).expect("v3")["diagnostics"][0]["code"], json!("E-TYPE-MISMATCH"));
}

#[test]
fn did_close_clears_diagnostics_and_drops_the_document() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let source = "fun main(): IO[Null] = print(1)\n";
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        subl_lsp::transport::Message::notification(
            "textDocument/didClose",
            Some(json!({ "textDocument": { "uri": uri } })),
        ),
        position_request(2, "textDocument/hover", &uri, 0, 1),
        shutdown(3),
    ]);
    let published = last_publish(&messages, &uri).expect("publish after close");
    assert_eq!(published["diagnostics"], json!([]));
    let error = response_error(&messages, 2);
    assert_eq!(error["code"], json!(-32602), "{error}");
    assert!(error["message"].as_str().unwrap_or("").contains("not open"), "{error}");
}

#[test]
fn multiple_documents_are_isolated() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bad_uri = Url::from_file_path(dir.path().join("bad.subl")).expect("uri");
    let good_uri = Url::from_file_path(dir.path().join("good.subl")).expect("uri");
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&bad_uri, "fun main(): IO[Null] = print(1)\n"),
        open(&good_uri, "fun main(): IO[Null] = print(\"ok\")\n"),
        shutdown(2),
    ]);
    let bad = last_publish(&messages, &bad_uri).expect("bad publish");
    assert!(!bad["diagnostics"].as_array().expect("bad diagnostics").is_empty());
    let good = last_publish(&messages, &good_uri).expect("good publish");
    assert_eq!(good["diagnostics"], json!([]));
    for params in common::publishes_for(&messages, &bad_uri) {
        assert!(params["uri"] == json!(bad_uri.as_str()));
    }
}

#[test]
fn analysis_stats_count_compiles_and_diagnostic_reuse() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let source = "fun main(): IO[Null] = print(1)\n";
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        request(2, "textDocument/diagnostic", &uri, json!({})),
        request(3, "textDocument/diagnostic", &uri, json!({})),
        request(4, "subl/analysisStats", &uri, json!({})),
        shutdown(5),
    ]);
    let stats = response(&messages, 4);
    let stats = stats.as_str().expect("stats report");
    assert!(stats.contains("parses="), "{stats}");
    let hits: u64 = stats
        .split_whitespace()
        .find_map(|part| part.strip_prefix("diag_hits="))
        .and_then(|value| value.parse().ok())
        .expect("diag_hits");
    assert!(hits >= 2, "{stats}");
}

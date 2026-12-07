//! Interactive proof context and proof-aware diagnostics.

use std::path::Path;

use lsp_types::Url;
use subl_lsp::analysis::UnitKey;
use subl_lsp::context;
use subl_lsp::documents::TextDocument;
use subl_lsp::handlers;

fn document_for(path: &Path, text: &str) -> TextDocument {
    let uri = Url::from_file_path(path).expect("file uri");
    TextDocument::new(uri, "subl".to_string(), 1, text.to_string())
}

#[test]
fn proof_state_reports_goal_context_and_locals() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("main.subl");
    let text = r#"
fun f(n: Nat)<n > 0>: Nat<n + 1 > 0> {
    axiom n > 0
    ∴ n > 0
    n + 1
}
"#;
    std::fs::write(&path, text).expect("write source");
    let ir = subl_frontend::compile_file(&path).expect("compile");
    let doc = document_for(&path, text);
    let unit = UnitKey::Single { file: path.clone() };
    let offset = text.find('∴').expect("therefore") as u32;
    let position = doc.position_at(offset as usize);
    let state = context::proof_state(&ir, &unit, &doc, position).expect("proof state");

    assert_eq!(state.function.as_deref(), Some("f"));
    let goal = state.goal.clone().expect("current goal");
    assert!(goal.text.contains("n > 0"), "{goal:?}");
    assert!(
        state.preconditions.iter().any(|pre| pre.contains("n > 0")),
        "{:?}",
        state.preconditions
    );
    assert!(
        state
            .hypotheses
            .iter()
            .any(|hypothesis| hypothesis.text.contains("n > 0")),
        "{:?}",
        state.hypotheses
    );
    assert!(
        state
            .locals
            .iter()
            .any(|local| local.text.contains("n : Nat")),
        "{:?}",
        state.locals
    );
    assert!(state.to_markdown().contains("**Goal**"));
}

#[test]
fn completion_exposes_proof_snippets() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("main.subl");
    let text = r#"
fun main(): IO[Null] {
    axiom p
    #auto[p]
    print("ok")
}
"#;
    std::fs::write(&path, text).expect("write source");
    let ir = subl_frontend::compile_file(&path).expect("compile");
    let doc = document_for(&path, text);
    let unit = UnitKey::Single { file: path.clone() };
    let offset = text.find("#a").expect("strategy") + 2;
    let position = doc.position_at(offset);
    let lsp_types::CompletionResponse::Array(items) =
        handlers::completion(&ir, &unit, &doc, position)
    else {
        panic!("expected completion array");
    };
    let auto = items
        .iter()
        .find(|item| item.label == "auto")
        .expect("auto snippet");
    assert_eq!(
        auto.insert_text_format,
        Some(lsp_types::InsertTextFormat::SNIPPET)
    );
    assert!(auto.insert_text.as_deref().unwrap_or("").contains("auto["));
}

#[test]
fn proof_state_reports_branch_conditions() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("main.subl");
    let text = r#"
fun main(): IO[Null] {
    axiom p
    if[p] {
        axiom q
        ∴ q
    } else {
        axiom q
        ∴ q
    }
    print("ok")
}
"#;
    std::fs::write(&path, text).expect("write source");
    let ir = subl_frontend::compile_file(&path).expect("compile");
    let doc = document_for(&path, text);
    let unit = UnitKey::Single { file: path.clone() };

    let then_offset = text.find('∴').expect("then goal") as u32;
    let then_state = context::proof_state(&ir, &unit, &doc, doc.position_at(then_offset as usize))
        .expect("then state");
    assert!(
        then_state.hypotheses.iter().any(|hypothesis| {
            hypothesis.kind == "branch condition" && hypothesis.text.contains('p')
        }),
        "{:?}",
        then_state.hypotheses
    );

    let else_offset = text.rfind('∴').expect("else goal") as u32;
    let else_state = context::proof_state(&ir, &unit, &doc, doc.position_at(else_offset as usize))
        .expect("else state");
    assert!(
        else_state.hypotheses.iter().any(|hypothesis| {
            hypothesis.kind == "else branch condition" && hypothesis.text.contains('p')
        }),
        "{:?}",
        else_state.hypotheses
    );
}

#[test]
fn proof_hover_and_diagnostics_include_goal_context() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("main.subl");
    let text = r#"
fun f(n: Nat): Null {
    axiom True
    ∴ n > 0
}
"#;
    std::fs::write(&path, text).expect("write source");
    let ir = subl_frontend::compile_file(&path).expect("compile");
    let doc = document_for(&path, text);
    let unit = UnitKey::Single { file: path.clone() };
    let offset = text.find('∴').expect("therefore") as u32;
    let position = doc.position_at(offset as usize);

    let hover = handlers::hover(&ir, &unit, &doc, position).expect("hover");
    let lsp_types::HoverContents::Markup(markup) = hover.contents else {
        panic!("expected markdown hover");
    };
    assert!(markup.value.contains("Goal"), "{}", markup.value);

    let diagnostics = subl_lsp::analysis::diagnostics_for_document(&ir, &unit, &doc);
    let diagnostic = diagnostics
        .iter()
        .find(|diagnostic| {
            matches!(
                &diagnostic.code,
                Some(lsp_types::NumberOrString::String(code)) if code == "E-CANNOT-PROVE"
            )
        })
        .expect("cannot-prove diagnostic");
    assert!(
        diagnostic.message.contains("goal:"),
        "{}",
        diagnostic.message
    );
    assert!(diagnostic.related_information.is_some());
}

#[test]
fn proof_summary_and_state_include_function_postconditions() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("main.subl");
    let text = r#"
@theorem
fun t(n: Int)<n - 1 : Nat> : <n : Nat> {
    axiom n : Nat
}
"#;
    std::fs::write(&path, text).expect("write source");
    let ir = subl_frontend::compile_file(&path).expect("compile");
    let doc = document_for(&path, text);
    let unit = UnitKey::Single { file: path.clone() };
    let offset = text.find("axiom").expect("body") as u32;
    let state = context::proof_state(&ir, &unit, &doc, doc.position_at(offset as usize))
        .expect("proof state");
    assert!(
        state
            .goals
            .iter()
            .any(|goal| goal.kind == "postcondition" && goal.text.contains("n : Nat")),
        "{:?}",
        state.goals
    );

    let summary = context::proof_summary(&ir, &unit, &doc);
    assert_eq!(summary.total, 1, "{:?}", summary.goals);
    assert_eq!(summary.proven, 1, "{:?}", summary.goals);
    assert_eq!(summary.goals[0].kind, "postcondition");
}

#[test]
fn failed_postcondition_is_marked_unproved() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("main.subl");
    let text = r#"
@theorem
fun t(n: Int): Null<n : Nat> {
}
"#;
    std::fs::write(&path, text).expect("write source");
    let ir = subl_frontend::compile_file(&path).expect("compile");
    let doc = document_for(&path, text);
    let unit = UnitKey::Single { file: path.clone() };
    let summary = context::proof_summary(&ir, &unit, &doc);
    let goal = summary
        .goals
        .iter()
        .find(|goal| goal.kind == "postcondition")
        .expect("postcondition goal");
    assert!(!goal.proven, "{goal:?}");
}

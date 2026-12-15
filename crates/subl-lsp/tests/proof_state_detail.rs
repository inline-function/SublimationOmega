//! Proof state at the cursor: goals, unproved obligations, hypotheses, locals,
//! pre/postconditions and markdown rendering.

mod common;

use common::{fixture, initialize, offset_of, open, position, position_request, request, response, run_session, shutdown};
use serde_json::json;
use subl_lsp::context;

fn state_at(fixture: &common::Fixture, offset: usize) -> context::ProofState {
    context::proof_state(&fixture.ir, &fixture.unit, &fixture.doc, position(fixture, offset))
        .expect("proof state")
}

#[test]
fn proof_state_is_none_outside_a_function() {
    let fixture = fixture("struct Point(x: Nat)\n");
    let offset = offset_of(&fixture, "Point") + 1;
    assert!(
        context::proof_state(&fixture.ir, &fixture.unit, &fixture.doc, position(&fixture, offset))
            .is_none()
    );
}

#[test]
fn proof_state_reports_the_current_goal_and_status() {
    let fixture = fixture("fun main(): IO[Null] {\n    axiom True\n    ∴ 1 > 2\n    print(\"ok\")\n}\n");
    let offset = offset_of(&fixture, "∴") + 1;
    let state = state_at(&fixture, offset);
    assert_eq!(state.function.as_deref(), Some("main"));
    let goal = state.goal.as_ref().expect("goal");
    assert!(goal.text.contains("1 > 2"), "{goal:?}");
    assert_eq!(goal.proven, Some(false));
    assert_eq!(state.solved, Some(false));
    assert!(state
        .goals_at_cursor
        .iter()
        .any(|goal| goal.text.contains("1 > 2")));
}

#[test]
fn proof_state_lists_unproved_goals_only() {
    let fixture = fixture(
        "fun main(): IO[Null] {\n    ∴ 1 > 2\n    ∴ 1 > 0\n    print(\"ok\")\n}\n",
    );
    let offset = offset_of(&fixture, "∴ 1 > 2") + 1;
    let state = state_at(&fixture, offset);
    assert!(!state.unproved_goals.is_empty(), "{state:?}");
    assert!(
        state.unproved_goals.iter().all(|goal| goal.proven != Some(true)),
        "{state:?}"
    );
}

#[test]
fn proof_state_hypotheses_only_include_preceding_axioms() {
    let fixture = fixture(
        "fun main(): IO[Null] {\n    axiom p\n    ∴ True\n    axiom q\n    print(\"ok\")\n}\n",
    );
    let offset = offset_of(&fixture, "∴") + 1;
    let state = state_at(&fixture, offset);
    let texts: Vec<&str> = state
        .hypotheses
        .iter()
        .map(|hypothesis| hypothesis.text.as_str())
        .collect();
    assert!(texts.iter().any(|text| text.contains('p')), "{texts:?}");
    assert!(!texts.iter().any(|text| text.contains('q')), "{texts:?}");
}

#[test]
fn proof_state_locals_include_parameters_and_variables() {
    let fixture = fixture(
        "fun f(n: Nat): IO[Null] = do {\n    var x = n + 1\n    print(toStr(x))\n}\n",
    );
    let offset = offset_of(&fixture, "print") + 1;
    let state = state_at(&fixture, offset);
    let texts: Vec<&str> = state.locals.iter().map(|local| local.text.as_str()).collect();
    assert!(texts.iter().any(|text| text.contains("n : Nat")), "{texts:?}");
    assert!(texts.iter().any(|text| text.contains('x')), "{texts:?}");
    assert!(
        state.locals.iter().any(|local| local.kind == "parameter"),
        "{state:?}"
    );
}

#[test]
fn proof_state_reports_preconditions_and_postconditions() {
    let fixture = fixture(
        "@theorem\nfun t(n: Int)<n > 0>: Null<n + 1 > 0> {\n    axiom n > 0\n}\n",
    );
    let offset = offset_of(&fixture, "axiom") + 1;
    let state = state_at(&fixture, offset);
    assert!(
        state.preconditions.iter().any(|pre| pre.contains("n > 0")),
        "{:?}",
        state.preconditions
    );
    assert!(
        state.postconditions.iter().any(|post| post.contains("n + 1") && post.contains("> 0")),
        "{:?}",
        state.postconditions
    );
    assert!(
        state.goals.iter().any(|goal| goal.kind == "postcondition"),
        "{:?}",
        state.goals
    );
}

#[test]
fn proof_state_markdown_renders_all_sections() {
    let fixture = fixture(
        "fun main(): IO[Null] {\n    axiom True\n    ∴ 1 > 2\n    print(\"ok\")\n}\n",
    );
    let offset = offset_of(&fixture, "∴") + 1;
    let markdown = state_at(&fixture, offset).to_markdown();
    assert!(markdown.contains("**Function** `main`"), "{markdown}");
    assert!(markdown.contains("**Goal**"), "{markdown}");
    assert!(markdown.contains("✗ not proved"), "{markdown}");
    assert!(markdown.contains("**At cursor**"), "{markdown}");
    assert!(markdown.contains("**Unproved in this function**"), "{markdown}");
    assert!(markdown.contains("**Context**"), "{markdown}");
    assert!(markdown.contains("axiom:"), "{markdown}");
}

#[test]
fn proof_state_marks_a_proved_assert_as_solved() {
    let fixture = fixture("fun main(): IO[Null] {\n    axiom p\n    ∴ p\n    print(\"ok\")\n}\n");
    let offset = offset_of(&fixture, "∴") + 1;
    let state = state_at(&fixture, offset);
    assert_eq!(state.solved, Some(true), "{state:?}");
    assert!(state.unproved_goals.is_empty(), "{state:?}");
    let markdown = state.to_markdown();
    assert!(markdown.contains("✓ proved"), "{markdown}");
}

#[test]
fn proof_state_tracks_strategy_goals() {
    let fixture = fixture("fun main(): IO[Null] {\n    #simp[3 * 2 + 6 = 12]\n    print(\"ok\")\n}\n");
    let offset = offset_of(&fixture, "simp") + 1;
    let state = state_at(&fixture, offset);
    let goal = state.goal.as_ref().expect("goal");
    assert_eq!(goal.kind, "#simp", "{goal:?}");
    assert!(state.goals.iter().any(|goal| goal.kind == "#simp"), "{state:?}");
}

#[test]
fn proof_state_tracks_when_case_conditions() {
    let fixture = fixture(
        "fun main(): IO[Null] {\n    axiom p\n    when [p ∨ True] {\n        p -> {\n            ∴ p\n        }\n        _ -> {\n            ∴ True\n        }\n    }\n    print(\"ok\")\n}\n",
    );
    let offset = offset_of(&fixture, "∴ p") + 1;
    let state = state_at(&fixture, offset);
    let kinds: Vec<&str> = state
        .hypotheses
        .iter()
        .map(|hypothesis| hypothesis.kind.as_str())
        .collect();
    assert!(kinds.iter().any(|kind| kind.contains("case")), "{kinds:?}");
}

#[test]
fn proof_summary_counts_goals_and_proven() {
    let fixture = fixture(
        "fun main(): IO[Null] {\n    axiom p\n    ∴ p\n    ∴ 1 > 2\n    print(\"ok\")\n}\n",
    );
    let summary = context::proof_summary(&fixture.ir, &fixture.unit, &fixture.doc);
    assert_eq!(summary.total, 2, "{summary:?}");
    assert_eq!(summary.proven, 1, "{summary:?}");
    assert!(summary.goals.iter().any(|goal| !goal.proven));
}

#[test]
fn server_proof_state_and_show_goal_command() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = lsp_types::Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let source = "fun main(): IO[Null] {\n    axiom True\n    ∴ True\n    print(\"ok\")\n}\n";
    let (line, character) = common::position_of(source, "∴");
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, source),
        position_request(2, "subl/proofState", &uri, line, character),
        request(
            3,
            "workspace/executeCommand",
            &uri,
            json!({
                "command": "subl.showGoal",
                "arguments": [uri.as_str(), { "line": line, "character": character }]
            }),
        ),
        shutdown(4),
    ]);
    let state = response(&messages, 2);
    assert_eq!(state["function"], json!("main"));
    assert_eq!(state["solved"], json!(true));
    assert_eq!(state["goal"]["kind"], json!("assert"));
    assert!(state["goal"]["text"].is_string(), "{state}");
    let command_state = response(&messages, 3);
    assert_eq!(command_state["function"], json!("main"));
    assert_eq!(command_state["goal"], state["goal"]);
}

#[test]
fn show_goal_command_requires_arguments() {
    let dir = tempfile::tempdir().expect("tempdir");
    let uri = lsp_types::Url::from_file_path(dir.path().join("main.subl")).expect("uri");
    let messages = run_session(&[
        initialize(1, dir.path()),
        open(&uri, "fun main(): IO[Null] = print(\"ok\")\n"),
        request(
            2,
            "workspace/executeCommand",
            &uri,
            json!({ "command": "subl.showGoal", "arguments": [] }),
        ),
        shutdown(3),
    ]);
    let error = common::response_error(&messages, 2);
    assert_eq!(error["code"], json!(-32602), "{error}");
}

//! Symbols, hierarchy, lenses, folding, selection, signature help, formatting,
//! semantic tokens and inlay hints.

mod common;

use common::{fixture, offset_of, position};
use lsp_types::{
    DocumentSymbolResponse, InlayHintLabel, Position, Range, SelectionRange, SemanticTokens,
};
use subl_lsp::handlers;

fn document_symbol_names(fixture: &common::Fixture) -> Vec<(String, String)> {
    match handlers::document_symbol(&fixture.doc) {
        DocumentSymbolResponse::Nested(symbols) => symbols
            .into_iter()
            .map(|symbol| (symbol.name, format!("{:?}", symbol.kind)))
            .collect(),
        DocumentSymbolResponse::Flat(symbols) => symbols
            .into_iter()
            .map(|symbol| (symbol.name, format!("{:?}", symbol.kind)))
            .collect(),
    }
}

fn decode(tokens: &SemanticTokens) -> Vec<(u32, u32, u32, u32, u32)> {
    let mut line = 0u32;
    let mut start = 0u32;
    let mut out = Vec::new();
    for token in &tokens.data {
        line += token.delta_line;
        if token.delta_line == 0 {
            start = start.saturating_add(token.delta_start);
        } else {
            start = token.delta_start;
        }
        out.push((line, start, token.length, token.token_type, token.token_modifiers_bitset));
    }
    out
}

#[test]
fn document_symbols_cover_every_declaration_kind() {
    let fixture = fixture(
        "struct Point(x: Nat, y: Nat)\nstruct Aa(x: Nat)\nstruct Bb(y: Nat)\ntype T = Aa | Bb\ntrait Area { fun area(): Nat }\n@theorem\nfun h(n: Int)<n > 0>: Null<n > 0> {\n    axiom True\n}\nfun add(x: Nat, y: Nat): Nat = x + y\n",
    );
    let names: Vec<String> = document_symbol_names(&fixture)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    for expected in ["Point", "Aa", "Bb", "T", "Area", "h", "add"] {
        assert!(names.contains(&expected.to_string()), "missing {expected}: {names:?}");
    }
    // Functions and structs keep their LSP symbol kinds.
    let symbols = document_symbol_names(&fixture);
    assert!(symbols.iter().any(|(name, kind)| name == "add" && kind == "Function"), "{symbols:?}");
    assert!(symbols.iter().any(|(name, kind)| name == "Point" && kind == "Struct"), "{symbols:?}");
}

#[test]
fn workspace_symbols_filter_and_sort() {
    let fixture = fixture("fun alpha(): Nat = 1\nfun beta(): Nat = 2\nstruct Gamma(x: Nat)\n");
    let all: Vec<String> = handlers::workspace_symbols(&fixture.ir, &fixture.unit, "")
        .into_iter()
        .map(|symbol| symbol.name)
        .collect();
    assert!(all.contains(&"alpha".to_string()), "{all:?}");
    assert!(all.contains(&"beta".to_string()), "{all:?}");
    assert!(all.contains(&"Gamma".to_string()), "{all:?}");
    let mut sorted = all.clone();
    sorted.sort();
    assert_eq!(all, sorted, "workspace symbols must be sorted");

    let filtered: Vec<String> = handlers::workspace_symbols(&fixture.ir, &fixture.unit, "et")
        .into_iter()
        .map(|symbol| symbol.name)
        .collect();
    assert_eq!(filtered, vec!["beta".to_string()]);
    assert!(handlers::workspace_symbols(&fixture.ir, &fixture.unit, "zzz").is_empty());
}

#[test]
fn call_hierarchy_prepare_requires_a_function() {
    let fixture = fixture("struct Point(x: Nat)\nfun add(x: Nat, y: Nat): Nat = x + y\n");
    let offset = offset_of(&fixture, "add") + 1;
    let items = handlers::call_prepare(&fixture.ir, &fixture.unit, &fixture.doc, position(&fixture, offset))
        .expect("prepare");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].name, "add");
    assert!(items[0].detail.as_deref().unwrap_or("").contains("add"), "{items:?}");

    let struct_offset = offset_of(&fixture, "Point") + 1;
    assert!(
        handlers::call_prepare(&fixture.ir, &fixture.unit, &fixture.doc, position(&fixture, struct_offset))
            .is_none()
    );
}

#[test]
fn call_hierarchy_incoming_and_outgoing_calls() {
    let source = "fun leaf(n: Nat): Nat = n\n\nfun middle(n: Nat): Nat = leaf(n)\n\nfun main(): IO[Null] = print(toStr(middle(1)))\n";
    let fixture = fixture(source);
    let leaf_offset = offset_of(&fixture, "leaf(n)") + 1;
    let leaf_item = handlers::call_prepare(
        &fixture.ir,
        &fixture.unit,
        &fixture.doc,
        position(&fixture, leaf_offset),
    )
    .expect("prepare leaf")
    .remove(0);
    let incoming = handlers::call_incoming(&fixture.ir, &fixture.unit, &leaf_item);
    assert_eq!(incoming.len(), 1, "{incoming:?}");
    assert_eq!(incoming[0].from.name, "middle");
    assert_eq!(incoming[0].from_ranges.len(), 1);

    let middle_offset = offset_of(&fixture, "middle(n:") + 1;
    let middle_item = handlers::call_prepare(
        &fixture.ir,
        &fixture.unit,
        &fixture.doc,
        position(&fixture, middle_offset),
    )
    .expect("prepare middle")
    .remove(0);
    let outgoing = handlers::call_outgoing(&fixture.ir, &fixture.unit, &middle_item);
    assert_eq!(outgoing.len(), 1, "{outgoing:?}");
    assert_eq!(outgoing[0].to.name, "leaf");
    assert!(!outgoing[0].from_ranges.is_empty());
}

#[test]
fn code_lenses_report_goal_and_proof_status() {
    let fixture = fixture(
        "fun main(): IO[Null] {\n    axiom True\n    ∴ True\n    print(\"ok\")\n}\n",
    );
    let lenses = handlers::code_lenses(&fixture.ir, &fixture.unit, &fixture.doc, 0);
    assert!(!lenses.is_empty(), "no lenses");
    let commands: Vec<&str> = lenses
        .iter()
        .filter_map(|lens| lens.command.as_ref().map(|command| command.command.as_str()))
        .collect();
    assert!(commands.contains(&"subl.showGoal"), "{commands:?}");
    assert!(commands.contains(&"subl.showProofStatus"), "{commands:?}");
    let goal = lenses
        .iter()
        .find(|lens| lens.command.as_ref().is_some_and(|command| command.command == "subl.showGoal"))
        .expect("goal lens");
    let arguments = goal.command.as_ref().and_then(|command| command.arguments.clone()).expect("args");
    assert_eq!(arguments[0], serde_json::json!(fixture.doc.uri.to_string()));
}

#[test]
fn folding_ranges_cover_function_bodies_and_blocks() {
    let fixture = fixture(
        "fun main(): IO[Null] = do {\n    var x = 1\n    if [True] {\n        print(\"ok\")\n    } else {\n        print(\"no\")\n    }\n}\n",
    );
    let ranges = handlers::folding_ranges(&fixture.ir, &fixture.unit, &fixture.doc);
    assert!(!ranges.is_empty(), "no folding ranges");
    assert!(
        ranges.iter().any(|range| range.start_line == 0 && range.end_line >= 6),
        "{ranges:?}"
    );
    assert!(ranges.iter().all(|range| range.start_line <= range.end_line), "{ranges:?}");
}

#[test]
fn selection_ranges_nest_from_expression_to_function() {
    let fixture = fixture("fun add(x: Nat, y: Nat): Nat = x + y\n");
    let offset = offset_of(&fixture, "x + y") + 1;
    let ranges = handlers::selection_ranges(
        &fixture.ir,
        &fixture.unit,
        &fixture.doc,
        &[position(&fixture, offset)],
    );
    assert_eq!(ranges.len(), 1);
    let SelectionRange { mut parent, .. } = ranges[0].clone();
    let mut depth = 1;
    while let Some(range) = parent {
        depth += 1;
        parent = range.parent;
    }
    assert!(depth >= 2, "expected a parent chain, depth={depth}");
    let mut outer = ranges[0].range;
    let mut next = ranges[0].parent.clone();
    while let Some(range) = next {
        assert!(
            range.range.start <= outer.start && range.range.end >= outer.end,
            "parent {range:?} does not contain {outer:?}"
        );
        outer = range.range;
        next = range.parent.clone();
    }
    assert_eq!(outer.start.line, 0);
}

#[test]
fn signature_help_tracks_the_active_parameter() {
    let fixture = fixture("fun add(x: Nat, y: Nat): Nat = x + y\n\nfun main(): IO[Null] = print(toStr(add(1, 2)))\n");
    let offset = offset_of(&fixture, "add(1, 2)") + "add(1, ".len();
    let help = handlers::signature_help(&fixture.ir, &fixture.unit, &fixture.doc, position(&fixture, offset))
        .expect("signature help");
    assert_eq!(help.active_parameter, Some(1), "{help:?}");
    assert!(help.signatures[0].label.contains("add"), "{help:?}");
}

#[test]
fn signature_help_for_struct_constructor() {
    let fixture = fixture("struct Point(x: Nat, y: Nat)\n\nfun main(): IO[Null] = print(toStr(Point(1, 2)))\n");
    let offset = offset_of(&fixture, "Point(1, 2)") + "Point(1, ".len();
    let help = handlers::signature_help(&fixture.ir, &fixture.unit, &fixture.doc, position(&fixture, offset))
        .expect("constructor signature");
    assert!(help.signatures[0].label.contains("Point"), "{help:?}");
    let parameters = help.signatures[0].parameters.as_ref().expect("parameters");
    assert_eq!(parameters.len(), 2);
}

#[test]
fn signature_help_outside_a_call_is_none() {
    let fixture = fixture("fun main(): IO[Null] = print(\"ok\")\n");
    let offset = offset_of(&fixture, "fun main") + 1;
    assert!(
        handlers::signature_help(&fixture.ir, &fixture.unit, &fixture.doc, position(&fixture, offset))
            .is_none()
    );
}

#[test]
fn formatting_trims_trailing_whitespace_and_normalizes() {
    let fixture = fixture("fun main(): IO[Null] = print(\"ok\")   \n\n");
    let edits = handlers::formatting(&fixture.doc).expect("formatting edits");
    assert!(!edits.is_empty(), "expected edits");
    assert!(
        edits.iter().all(|edit| !edit.new_text.contains("   \n")),
        "{edits:?}"
    );
}

#[test]
fn range_formatting_only_touches_the_requested_range() {
    let fixture = fixture("fun a(): Nat = 1   \nfun b(): Nat = 2   \n");
    let range = Range::new(Position::new(0, 0), Position::new(0, 20));
    let edits = handlers::range_formatting(&fixture.doc, range).expect("range edits");
    assert!(!edits.is_empty());
    assert!(
        edits.iter().all(|edit| edit.range.start.line == 0),
        "{edits:?}"
    );
}

#[test]
fn semantic_tokens_are_well_formed_and_mark_declarations() {
    let fixture = fixture("fun add(x: Nat, y: Nat): Nat = x + y\n");
    let tokens = handlers::semantic_tokens(&fixture.ir, &fixture.unit, &fixture.doc);
    let decoded = decode(&tokens);
    assert!(!decoded.is_empty());
    // Tokens are ordered and non-overlapping within a line.
    for pair in decoded.windows(2) {
        let (line, start, length, _, _) = pair[0];
        let (next_line, next_start, _, _, _) = pair[1];
        assert!(line < next_line || start + length <= next_start, "{decoded:?}");
    }
    let add = decoded
        .iter()
        .find(|entry| entry.0 == 0 && entry.1 == 4)
        .expect("add token");
    assert_eq!(add.2, 3, "token length of add: {decoded:?}");
    assert_ne!(add.4, 0, "declaration modifier expected: {decoded:?}");
}

#[test]
fn inlay_hints_show_local_types_and_proof_goals() {
    let fixture = fixture(
        "fun main(): IO[Null] = do {\n    var total = 1 + 2\n    ∴ total > 0\n    print(toStr(total))\n}\n",
    );
    let range = Range::new(Position::new(0, 0), Position::new(5, 0));
    let hints = handlers::inlay_hints(&fixture.ir, &fixture.unit, &fixture.doc, range);
    let labels: Vec<String> = hints
        .iter()
        .map(|hint| match &hint.label {
            InlayHintLabel::String(label) => label.clone(),
            InlayHintLabel::LabelParts(parts) => parts.iter().map(|part| part.value.as_str()).collect(),
        })
        .collect();
    assert!(labels.iter().any(|label| label.contains("total")), "{labels:?}");
    assert!(
        labels.iter().any(|label| label.starts_with('✓') || label.starts_with('✗')),
        "proof goal hint missing: {labels:?}"
    );
}

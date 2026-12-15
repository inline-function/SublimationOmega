//! References, document highlights, prepare-rename and rename.

mod common;

use common::{fixture, offset_of, position, project};
use lsp_types::PrepareRenameResponse;
use subl_lsp::handlers;

fn reference_spans(
    fixture: &common::Fixture,
    offset: usize,
    include_declaration: bool,
) -> Vec<(u32, u32)> {
    handlers::references(
        &fixture.ir,
        &fixture.unit,
        &fixture.doc,
        position(fixture, offset),
        include_declaration,
    )
    .into_iter()
    .map(|location| (location.range.start.line, location.range.start.character))
    .collect()
}

fn highlight_spans(fixture: &common::Fixture, offset: usize) -> Vec<(u32, u32)> {
    handlers::document_highlight(
        &fixture.ir,
        &fixture.unit,
        &fixture.doc,
        position(fixture, offset),
    )
    .into_iter()
    .map(|highlight| (highlight.range.start.line, highlight.range.start.character))
    .collect()
}

#[test]
fn references_on_function_include_and_exclude_declaration() {
    let fixture = fixture(
        "fun add(x: Nat, y: Nat): Nat = x + y\n\nfun main(): IO[Null] = print(toStr(add(1, 2)))\n",
    );
    let offset = offset_of(&fixture, "add(1") + 1;
    let with_declaration = reference_spans(&fixture, offset, true);
    assert_eq!(with_declaration.len(), 2, "{with_declaration:?}");
    assert!(with_declaration.contains(&(0, 4)), "{with_declaration:?}");
    assert!(with_declaration.contains(&(2, 35)), "{with_declaration:?}");

    let without_declaration = reference_spans(&fixture, offset, false);
    assert_eq!(without_declaration, vec![(2, 35)]);
}

#[test]
fn references_on_local_only_returns_local_spans() {
    let fixture = fixture(
        "fun foo(): Nat = 1\n\nfun main(): IO[Null] = do {\n    var foo = 2\n    print(toStr(foo))\n}\n",
    );
    let offset = offset_of(&fixture, "foo = 2") + 1;
    let spans = reference_spans(&fixture, offset, true);
    assert_eq!(spans.len(), 2, "{spans:?}");
    assert!(spans.iter().all(|(line, _)| *line >= 3), "{spans:?}");
}

#[test]
fn references_on_struct_include_type_and_constructor_uses() {
    let fixture = fixture(
        "struct Point(x: Nat, y: Nat)\n\nfun main(): IO[Null] = do {\n    var p: Point = Point(1, 2)\n    print(toStr(p.x))\n}\n",
    );
    let offset = offset_of(&fixture, "Point(x");
    let spans = reference_spans(&fixture, offset, true);
    assert!(spans.len() >= 3, "{spans:?}");
}

#[test]
fn references_on_proof_binding_without_declaration() {
    let fixture = fixture("fun main(): IO[Null] {\n    axiom p\n    ∴ p\n    print(\"ok\")\n}\n");
    let offset = offset_of(&fixture, "∴ p") + "∴ ".len();
    let spans = reference_spans(&fixture, offset, false);
    assert_eq!(spans, vec![(2, 6)]);
}

#[test]
fn references_cross_files_in_a_project() {
    let fixture = project(&[
        ("util/helper.subl", "fun helper(): Str = \"hi\"\n"),
        ("main.subl", "fun main(): IO[Null] = print(util::helper())\n"),
    ]);
    let offset = offset_of(&fixture, "helper") + 1;
    let locations = handlers::references(
        &fixture.ir,
        &fixture.unit,
        &fixture.doc,
        position(&fixture, offset),
        true,
    );
    assert_eq!(locations.len(), 2, "{locations:?}");
    let mut uris: Vec<String> = locations
        .iter()
        .map(|location| location.uri.to_string())
        .collect();
    uris.sort();
    uris.dedup();
    assert_eq!(uris.len(), 2, "{uris:?}");
    assert!(uris.iter().any(|uri| uri.ends_with("helper.subl")), "{uris:?}");
    assert!(uris.iter().any(|uri| uri.ends_with("main.subl")), "{uris:?}");
}

#[test]
fn references_on_empty_position_is_empty() {
    let fixture = fixture("fun f(n: Nat): Nat = n\n");
    let offset = fixture.text.find("\n\n").map(|index| index + 1).unwrap_or(0);
    assert!(reference_spans(&fixture, offset, true).is_empty());
}

#[test]
fn highlight_on_function_marks_declaration_as_write() {
    let fixture = fixture(
        "fun add(x: Nat, y: Nat): Nat = x + y\n\nfun main(): IO[Null] = print(toStr(add(1, 2)))\n",
    );
    let offset = offset_of(&fixture, "add(1") + 1;
    let highlights = handlers::document_highlight(
        &fixture.ir,
        &fixture.unit,
        &fixture.doc,
        position(&fixture, offset),
    );
    assert_eq!(highlights.len(), 2, "{highlights:?}");
    let declaration = highlights
        .iter()
        .find(|highlight| highlight.range.start.line == 0)
        .expect("declaration highlight");
    assert_eq!(
        declaration.kind,
        Some(lsp_types::DocumentHighlightKind::WRITE)
    );
    let usage = highlights
        .iter()
        .find(|highlight| highlight.range.start.line == 2)
        .expect("usage highlight");
    assert_eq!(usage.kind, Some(lsp_types::DocumentHighlightKind::READ));
}

#[test]
fn highlight_on_local_ignores_shadowed_global() {
    let fixture = fixture(
        "fun foo(): Nat = 1\n\nfun main(): IO[Null] = do {\n    var foo = 2\n    print(toStr(foo))\n}\n",
    );
    let offset = offset_of(&fixture, "foo = 2") + 1;
    let spans = highlight_spans(&fixture, offset);
    assert_eq!(spans.len(), 2, "{spans:?}");
    assert!(spans.iter().all(|(line, _)| *line >= 3), "{spans:?}");
}

#[test]
fn prepare_rename_on_function_and_local() {
    let fixture = fixture("fun add(x: Nat, y: Nat): Nat = x + y\n");
    let offset = offset_of(&fixture, "add") + 1;
    match handlers::prepare_rename(&fixture.ir, &fixture.unit, &fixture.doc, position(&fixture, offset)) {
        Some(PrepareRenameResponse::RangeWithPlaceholder { placeholder, .. }) => {
            assert_eq!(placeholder, "add");
        }
        other => panic!("unexpected prepare rename: {other:?}"),
    }

    let offset = offset_of(&fixture, "x + y") + 1;
    match handlers::prepare_rename(&fixture.ir, &fixture.unit, &fixture.doc, position(&fixture, offset)) {
        Some(PrepareRenameResponse::RangeWithPlaceholder { placeholder, .. }) => {
            assert_eq!(placeholder, "x");
        }
        other => panic!("unexpected prepare rename: {other:?}"),
    }
}

#[test]
fn prepare_rename_on_empty_position_is_none() {
    let fixture = fixture("fun f(n: Nat): Nat = n\n");
    let offset = fixture.text.find("\n\n").map(|index| index + 1).unwrap_or(0);
    assert!(
        handlers::prepare_rename(&fixture.ir, &fixture.unit, &fixture.doc, position(&fixture, offset))
            .is_none()
    );
}

#[test]
fn rename_function_updates_declaration_and_uses() {
    let fixture = fixture(
        "fun add(x: Nat, y: Nat): Nat = x + y\n\nfun main(): IO[Null] = print(toStr(add(1, 2)))\n",
    );
    let offset = offset_of(&fixture, "add(1") + 1;
    let edit = handlers::rename(
        &fixture.ir,
        &fixture.unit,
        &fixture.doc,
        position(&fixture, offset),
        "sum",
    )
    .expect("rename");
    let edits = edit.changes.expect("changes").remove(&fixture.doc.uri).expect("edits");
    assert_eq!(edits.len(), 2, "{edits:?}");
    assert!(edits.iter().all(|edit| edit.new_text == "sum"));
}

#[test]
fn rename_local_updates_only_local_spans() {
    let fixture = fixture(
        "fun foo(): Nat = 1\n\nfun main(): IO[Null] = do {\n    var foo = 2\n    print(toStr(foo))\n}\n",
    );
    let offset = offset_of(&fixture, "foo = 2") + 1;
    let edit = handlers::rename(
        &fixture.ir,
        &fixture.unit,
        &fixture.doc,
        position(&fixture, offset),
        "bar",
    )
    .expect("rename");
    let edits = edit.changes.expect("changes").remove(&fixture.doc.uri).expect("edits");
    assert_eq!(edits.len(), 2, "{edits:?}");
    assert!(edits.iter().all(|edit| edit.new_text == "bar"));
    assert!(edits.iter().all(|edit| edit.range.start.line >= 3), "{edits:?}");
}

#[test]
fn rename_cross_file_edits_every_module() {
    let fixture = project(&[
        ("util/helper.subl", "fun helper(): Str = \"hi\"\n"),
        ("main.subl", "fun main(): IO[Null] = print(util::helper())\n"),
    ]);
    let offset = offset_of(&fixture, "helper") + 1;
    let edit = handlers::rename(
        &fixture.ir,
        &fixture.unit,
        &fixture.doc,
        position(&fixture, offset),
        "assist",
    )
    .expect("rename");
    let changes = edit.changes.expect("changes");
    assert_eq!(changes.len(), 2, "{changes:?}");
    let mut total = 0;
    for edits in changes.values() {
        total += edits.len();
        assert!(edits.iter().all(|edit| edit.new_text == "assist"));
    }
    assert_eq!(total, 2, "{changes:?}");
}

#[test]
fn rename_rejects_invalid_identifiers_and_conflicts() {
    let fixture = fixture("fun add(x: Nat, y: Nat): Nat = x + y\n");
    let offset = offset_of(&fixture, "add") + 1;
    let error = handlers::rename(
        &fixture.ir,
        &fixture.unit,
        &fixture.doc,
        position(&fixture, offset),
        "1bad",
    )
    .expect_err("invalid identifier");
    assert!(error.contains("1bad"), "{error}");

    let keyword = handlers::rename(
        &fixture.ir,
        &fixture.unit,
        &fixture.doc,
        position(&fixture, offset),
        "fun",
    );
    assert!(keyword.is_err(), "keyword rename should fail");

    let local = offset_of(&fixture, "x + y") + 1;
    let conflict = handlers::rename(
        &fixture.ir,
        &fixture.unit,
        &fixture.doc,
        position(&fixture, local),
        "y",
    );
    assert!(conflict.is_err(), "conflicting rename should fail");
}

#[test]
fn rename_to_the_same_name_is_a_no_op_or_full_edit() {
    let fixture = fixture("fun add(x: Nat, y: Nat): Nat = x + y\n");
    let offset = offset_of(&fixture, "add") + 1;
    let edit = handlers::rename(
        &fixture.ir,
        &fixture.unit,
        &fixture.doc,
        position(&fixture, offset),
        "add",
    )
    .expect("rename to same name");
    let edits = edit
        .changes
        .and_then(|changes| changes.get(&fixture.doc.uri).cloned())
        .unwrap_or_default();
    assert!(edits.iter().all(|edit| edit.new_text == "add"));
}

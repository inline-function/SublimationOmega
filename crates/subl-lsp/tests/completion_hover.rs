//! Completion and hover behavior around do-blocks, builtins and references.

use std::path::Path;

use lsp_types::{CompletionResponse, HoverContents, Position, Url};
use subl_lsp::analysis::UnitKey;
use subl_lsp::documents::TextDocument;
use subl_lsp::handlers;

fn document_for(path: &Path, text: &str) -> TextDocument {
    let uri = Url::from_file_path(path).expect("file uri");
    TextDocument::new(uri, "subl".to_string(), 1, text.to_string())
}

fn setup(text: &str) -> (subl_ir::IrFile, TextDocument, UnitKey, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("main.subl");
    std::fs::write(&path, text).expect("write source");
    let ir = subl_frontend::compile_file(&path).expect("compile");
    let doc = document_for(&path, text);
    let unit = UnitKey::Single { file: path.clone() };
    (ir, doc, unit, path)
}

fn completions(
    ir: &subl_ir::IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    offset: usize,
) -> Vec<lsp_types::CompletionItem> {
    match handlers::completion(ir, unit, doc, doc.position_at(offset)) {
        CompletionResponse::Array(items) => items,
        CompletionResponse::List(list) => list.items,
    }
}

#[test]
fn completion_inside_do_block_includes_print_and_locals() {
    let text = "fun main(): IO[Null] = do {\n    var greeting = \"hi\"\n    print(greeting)\n}\n";
    let (ir, doc, unit, _path) = setup(text);
    let offset = text.find("print").expect("print");
    let items = completions(&ir, &unit, &doc, offset);
    let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
    assert!(labels.contains(&"print"), "missing print: {labels:?}");
    assert!(labels.contains(&"toStr"), "missing toStr: {labels:?}");
    assert!(labels.contains(&"greeting"), "missing local: {labels:?}");
    assert!(labels.contains(&"do"), "missing do: {labels:?}");
    assert!(!labels.contains(&"return"), "unsupported return offered");
    assert!(!labels.contains(&"by"), "unsupported by offered");
    assert!(labels.contains(&"Nothing"), "missing Nothing: {labels:?}");

    let print = items
        .iter()
        .find(|item| item.label == "print")
        .expect("print item");
    assert!(
        print.detail.as_deref().unwrap_or("").contains("IO"),
        "print detail: {print:?}"
    );

    let prefixed = completions(&ir, &unit, &doc, text.find("print").expect("print") + 2);
    let prefixed_labels: Vec<&str> = prefixed.iter().map(|item| item.label.as_str()).collect();
    assert!(prefixed_labels.contains(&"print"), "{prefixed_labels:?}");
    assert!(!prefixed_labels.contains(&"toStr"), "{prefixed_labels:?}");
}

#[test]
fn hover_on_builtin_print_shows_signature() {
    let text = "fun main(): IO[Null] = print(\"ok\")\n";
    let (ir, doc, unit, _path) = setup(text);
    let offset = text.find("print").expect("print") + 2;
    let hover = handlers::hover(&ir, &unit, &doc, doc.position_at(offset)).expect("hover");
    let HoverContents::Markup(markup) = hover.contents else {
        panic!("expected markdown");
    };
    assert!(markup.value.contains("print"), "{}", markup.value);
    assert!(markup.value.contains("IO"), "{}", markup.value);
    let range = hover.range.expect("range");
    assert_eq!(range.start.line, 0);
    assert_eq!(
        range.start.character,
        text[..offset].encode_utf16().count() as u32 - 2
    );
}

#[test]
fn hover_on_reference_uses_the_token_range() {
    let text = "fun foo(n: Nat): Nat = n\n\nfun main(): IO[Null] = print(toStr(foo(1)))\n";
    let (ir, doc, unit, _path) = setup(text);
    let offset = text.rfind("foo").expect("foo reference") + 1;
    let position = doc.position_at(offset);
    let expected_start = doc.position_at(text.rfind("foo").expect("foo start"));
    let hover = handlers::hover(&ir, &unit, &doc, position).expect("hover");
    let range = hover.range.expect("range");
    assert_eq!(range.start, expected_start, "{range:?}");
    assert_eq!(range.start.line, 2, "{range:?}");
    let HoverContents::Markup(markup) = hover.contents else {
        panic!("expected markdown");
    };
    assert!(markup.value.contains("foo"), "{}", markup.value);
    assert!(
        markup.value.to_lowercase().contains("function"),
        "{}",
        markup.value
    );
}

#[test]
fn hover_on_local_reference_uses_the_token_range() {
    let text = "fun main(): IO[Null] = do {\n    var x = 1\n    print(toStr(x))\n}\n";
    let (ir, doc, unit, _path) = setup(text);
    let offset = text.rfind('x').expect("x reference") + 1;
    let hover = handlers::hover(&ir, &unit, &doc, doc.position_at(offset)).expect("hover");
    let range = hover.range.expect("range");
    assert_eq!(range.start.line, 2, "{range:?}");
    let HoverContents::Markup(markup) = hover.contents else {
        panic!("expected markdown");
    };
    assert!(markup.value.contains("x"), "{}", markup.value);
    assert!(
        markup.value.to_lowercase().contains("local"),
        "{}",
        markup.value
    );
}

#[test]
fn completion_after_do_brace_has_items() {
    let text = "fun main(): IO[Null] = do {\n}\n";
    let (ir, doc, unit, _path) = setup(text);
    let offset = text.find("{\n").expect("brace") + 1;
    let items = completions(&ir, &unit, &doc, offset);
    assert!(!items.is_empty(), "no completion after do brace");
    let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
    assert!(labels.contains(&"print"), "missing print: {labels:?}");
}

#[test]
fn completion_after_dot_and_colon_still_works() {
    let text = "fun main(): IO[Null] = do {\n    var x = 1\n    print(toStr(x))\n}\n";
    let (ir, doc, unit, _path) = setup(text);
    let offset = text.find("toStr(").expect("toStr") + 6;
    let items = completions(&ir, &unit, &doc, offset);
    assert!(!items.is_empty(), "no items inside call");
    let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
    assert!(labels.contains(&"x"), "missing local x: {labels:?}");
    let _ = Position::new(0, 0);
}

#[test]
fn completion_is_suppressed_inside_strings_and_comments() {
    let text = "fun main(): IO[Null] = do {\n    // a comment\n    print(\"hello\")\n}\n";
    let (ir, doc, unit, _path) = setup(text);
    let string_offset = text.find("hello").expect("string") + 2;
    assert!(
        completions(&ir, &unit, &doc, string_offset).is_empty(),
        "completion inside a string should be empty"
    );
    let comment_offset = text.find("comment").expect("comment");
    assert!(
        completions(&ir, &unit, &doc, comment_offset).is_empty(),
        "completion inside a comment should be empty"
    );
}

#[test]
fn signature_help_for_builtin_print() {
    let text = "fun main(): IO[Null] = print(\"ok\")\n";
    let (ir, doc, unit, _path) = setup(text);
    let offset = text.find("print(").expect("print") + 6;
    let help = handlers::signature_help(&ir, &unit, &doc, doc.position_at(offset)).expect("help");
    let signature = &help.signatures[0];
    assert!(signature.label.contains("print"), "{signature:?}");
    assert!(signature.label.contains("IO[Null]"), "{signature:?}");
    let parameters = signature.parameters.as_ref().expect("parameters");
    assert_eq!(parameters.len(), 1);
    assert!(format!("{:?}", parameters[0].label).contains("value"));
}

#[test]
fn hover_shows_preceding_doc_comments() {
    let text = "// Adds one to a natural number.\nfun inc(n: Nat): Nat = n + 1\n\nfun main(): IO[Null] = print(toStr(inc(1)))\n";
    let (ir, doc, unit, _path) = setup(text);
    let offset = text.rfind("inc").expect("inc reference") + 1;
    let hover = handlers::hover(&ir, &unit, &doc, doc.position_at(offset)).expect("hover");
    let HoverContents::Markup(markup) = hover.contents else {
        panic!("expected markdown");
    };
    assert!(
        markup.value.contains("Adds one to a natural number"),
        "{}",
        markup.value
    );
    assert!(markup.value.contains("function"), "{}", markup.value);
}

#[test]
fn hover_on_identifier_inside_proof_uses_symbol_info() {
    let text = "fun f(n: Nat): Null {\n    ∴ n > 0\n}\n";
    let (ir, doc, unit, _path) = setup(text);
    let offset = text.rfind('n').expect("n") + 1;
    let hover = handlers::hover(&ir, &unit, &doc, doc.position_at(offset)).expect("hover");
    let HoverContents::Markup(markup) = hover.contents else {
        panic!("expected markdown");
    };
    assert!(markup.value.contains("parameter"), "{}", markup.value);
    assert!(!markup.value.contains("Proof state"), "{}", markup.value);
}

#[test]
fn hover_on_strategy_name_shows_proof_state() {
    let text = "fun main(): IO[Null] = do {\n    #simp[3 * 2 + 6 = 12]\n    print(\"ok\")\n}\n";
    let (ir, doc, unit, _path) = setup(text);
    let offset = text.find("simp").expect("simp") + 1;
    let hover = handlers::hover(&ir, &unit, &doc, doc.position_at(offset)).expect("hover");
    let HoverContents::Markup(markup) = hover.contents else {
        panic!("expected markdown");
    };
    assert!(markup.value.contains("Proof state"), "{}", markup.value);
}

#[test]
fn hover_on_builtin_to_str() {
    let text = "fun main(): IO[Null] = print(toStr(1))\n";
    let (ir, doc, unit, _path) = setup(text);
    let offset = text.find("toStr").expect("toStr") + 2;
    let hover = handlers::hover(&ir, &unit, &doc, doc.position_at(offset)).expect("hover");
    let HoverContents::Markup(markup) = hover.contents else {
        panic!("expected markdown");
    };
    assert!(markup.value.contains("toStr"), "{}", markup.value);
    assert!(markup.value.contains("Str"), "{}", markup.value);
    assert!(markup.value.contains("builtin"), "{}", markup.value);
}

#[test]
fn hover_on_primitive_type_explains_it() {
    let text = "fun f(n: Nat): Nat = n\n";
    let (ir, doc, unit, _path) = setup(text);
    let offset = text.find("Nat").expect("Nat") + 1;
    let hover = handlers::hover(&ir, &unit, &doc, doc.position_at(offset)).expect("hover");
    let HoverContents::Markup(markup) = hover.contents else {
        panic!("expected markdown");
    };
    assert!(markup.value.contains("Natural numbers"), "{}", markup.value);
    assert!(markup.value.contains("type"), "{}", markup.value);
}

#[test]
fn completion_in_type_position_offers_types_not_functions() {
    let text = "struct S(x: Nat)\nfun f(n: Nat): Nat = n\n";
    let (ir, doc, unit, _path) = setup(text);
    let offset = text.find("Nat").expect("Nat");
    let items = completions(&ir, &unit, &doc, offset);
    let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
    assert!(labels.contains(&"Nat"), "missing Nat: {labels:?}");
    assert!(labels.contains(&"S"), "missing struct S: {labels:?}");
    assert!(!labels.contains(&"print"), "unexpected print: {labels:?}");
    assert!(!labels.contains(&"f"), "unexpected function f: {labels:?}");
}

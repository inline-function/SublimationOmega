//! Proof bindings: hover, definition and references on `axiom`, `@theorem`,
//! strategy and quantifier/witness names.

use lsp_types::{HoverContents, Url};
use subl_lsp::analysis::UnitKey;
use subl_lsp::documents::TextDocument;
use subl_lsp::handlers;

fn setup(text: &str) -> (subl_ir::IrFile, TextDocument, UnitKey, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("main.subl");
    std::fs::write(&path, text).expect("write source");
    let ir = subl_frontend::compile_file(&path).expect("compile");
    let uri = Url::from_file_path(&path).expect("file uri");
    let doc = TextDocument::new(uri, "subl".to_string(), 1, text.to_string());
    let unit = UnitKey::Single { file: path.clone() };
    (ir, doc, unit, path)
}

fn offset_of(text: &str, needle: &str) -> usize {
    text.find(needle).expect("missing needle")
}

fn hover_text(ir: &subl_ir::IrFile, unit: &UnitKey, doc: &TextDocument, offset: usize) -> String {
    match handlers::hover(ir, unit, doc, doc.position_at(offset)) {
        Some(hover) => match hover.contents {
            HoverContents::Markup(markup) => markup.value,
            _ => String::new(),
        },
        None => String::new(),
    }
}

#[test]
fn hover_on_axiom_binding_shows_binding_info() {
    let text = "fun main(): IO[Null] {\n    axiom p\n    ∴ p\n    print(\"ok\")\n}\n";
    let (ir, doc, unit, _path) = setup(text);
    // offset of the identifier `p` in `axiom p`
    let offset = offset_of(text, "axiom p") + "axiom ".len();
    let hover = hover_text(&ir, &unit, &doc, offset);
    assert!(hover.contains("axiom"), "{hover}");
    assert!(hover.contains("p"), "{hover}");
    assert!(hover.contains("```subl"), "{hover}");
}

#[test]
fn definition_on_proof_binding_jumps_to_declaration() {
    let text = "fun main(): IO[Null] {\n    axiom p\n    ∴ p\n    print(\"ok\")\n}\n";
    let (ir, doc, unit, _path) = setup(text);
    // `p` in `∴ p` is a reference to the axiom `p`.
    let offset = offset_of(text, "∴ p") + "∴ ".len();
    let definition = handlers::definition(&ir, &unit, &doc, doc.position_at(offset))
        .expect("definition");
    match definition {
        lsp_types::GotoDefinitionResponse::Scalar(location) => {
            assert_eq!(location.uri, doc.uri);
            // The declaration `p` is on the `axiom p` line.
            assert_eq!(location.range.start.line, 1, "{location:?}");
            assert_eq!(location.range.start.character, "    axiom ".len() as u32);
        }
        _ => panic!("expected scalar location"),
    }
}

#[test]
fn references_on_proof_binding_include_declaration_and_usages() {
    let text = "fun main(): IO[Null] {\n    axiom p\n    ∴ p\n    print(\"ok\")\n}\n";
    let (ir, doc, unit, _path) = setup(text);
    let offset = offset_of(text, "∴ p") + "∴ ".len();
    let references = handlers::references(&ir, &unit, &doc, doc.position_at(offset), true);
    let mut spans = Vec::new();
    for location in &references {
        spans.push((location.range.start.line, location.range.start.character));
    }
    assert!(
        spans.contains(&(1, "    axiom ".len() as u32)),
        "missing declaration span: {spans:?}"
    );
    assert!(
        spans.contains(&(2, 6)),
        "missing usage span: {spans:?}"
    );
}

#[test]
fn proof_bindings_are_extracted_for_axiom_theorem_strategy_and_quantifiers() {
    let text = concat!(
        "@theorem\n",
        "fun h(n: Int)<n > 0>: Null<n + n > 0> {\n",
        "    axiom True\n",
        "}\n",
        "#simp[n > 0]\n",
        "∀ n. (n : Nat) → n > 0\n",
        "∃ k = 1, k > 0.\n"
    );
    let (ir, _doc, _unit, _path) = setup(text);
    let bindings = subl_lsp::analysis::proof_bindings(&ir);
    let names: Vec<&str> = bindings.iter().map(|binding| binding.name.as_str()).collect();
    assert!(names.contains(&"h"), "{names:?}");
    assert!(names.contains(&"simp"), "{names:?}");
    assert!(names.contains(&"n"), "{names:?}");
    assert!(names.contains(&"k"), "{names:?}");
}

#[test]
fn hover_on_proof_binding_usage_shows_binding_info() {
    let text = "fun main(): IO[Null] {\n    axiom r\n    ∴ r\n    print(\"ok\")\n}\n";
    let (ir, doc, unit, _path) = setup(text);
    // offset of the identifier `r` in `∴ r`
    let offset = offset_of(text, "∴ r") + "∴ ".len();
    let hover = hover_text(&ir, &unit, &doc, offset);
    assert!(hover.contains("axiom"), "{hover}");
    assert!(hover.contains("r"), "{hover}");
}

#[test]
fn hover_on_theorem_name_shows_theorem_info() {
    let text = "@theorem\nfun h(n: Int)<n > 0>: Null<n + n > 0> {\n    axiom True\n}\n";
    let (ir, doc, unit, _path) = setup(text);
    // offset of the identifier `h` in `fun h(`
    let offset = offset_of(text, "fun h(") + "fun ".len();
    let hover = hover_text(&ir, &unit, &doc, offset);
    assert!(hover.contains("h"), "{hover}");
}

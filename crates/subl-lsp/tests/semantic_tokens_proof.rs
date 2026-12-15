//! Semantic token coverage for proof syntax and proof bindings.

use lsp_types::Url;
use subl_lsp::analysis::UnitKey;
use subl_lsp::documents::TextDocument;
use subl_lsp::handlers;

fn setup(text: &str) -> (subl_ir::IrFile, TextDocument, UnitKey) {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("main.subl");
    std::fs::write(&path, text).expect("write source");
    let ir = subl_frontend::compile_file(&path).expect("compile");
    let uri = Url::from_file_path(&path).expect("file uri");
    let doc = TextDocument::new(uri, "subl".to_string(), 1, text.to_string());
    let unit = UnitKey::Single { file: path.clone() };
    (ir, doc, unit)
}

/// Decode semantic tokens into (line, character, length, token_type, modifier).
fn decode(tokens: &lsp_types::SemanticTokens) -> Vec<(u32, u32, u32, u32, u32)> {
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

fn token_at(
    entries: &[(u32, u32, u32, u32, u32)],
    line: u32,
    character: u32,
) -> Option<(u32, u32)> {
    entries
        .iter()
        .find(|entry| entry.0 == line && entry.1 <= character && character < entry.1 + entry.2)
        .map(|entry| (entry.3, entry.4))
}

#[test]
fn semantic_tokens_cover_proof_keywords_and_bindings() {
    let text = "fun main(): IO[Null] {\n    axiom p\n    ∴ p\n    print(\"ok\")\n}\n";
    let (ir, doc, unit) = setup(text);
    let tokens = handlers::semantic_tokens(&ir, &unit, &doc);
    let entries = decode(&tokens);

    // `axiom` is a keyword (token type 9) on line 1.
    let axiom = entries
        .iter()
        .find(|entry| entry.0 == 1 && entry.3 == 9)
        .expect("axiom keyword token");
    assert_eq!(axiom.1, 4, "{entries:?}");
    // `p` in `axiom p` is a proof binding declaration (declaration modifier).
    let p = entries
        .iter()
        .find(|entry| entry.0 == 1 && entry.1 == "    axiom p".len() as u32 - 1)
        .expect("p token");
    assert_eq!(p.4, 1, "{entries:?}");
    // The string literal `"ok"` is a string (token type 10).
    let offset = text.find("\"ok\"").expect("string");
    let line = text[..offset].matches('\n').count() as u32;
    let line_start = text[..offset].rfind('\n').map(|index| index + 1).unwrap_or(0);
    let character = text[line_start..offset].encode_utf16().count() as u32;
    let str_token = token_at(&entries, line, character);
    assert_eq!(str_token.map(|entry| entry.0), Some(10), "{entries:?}");
    let str_token = token_at(&entries, line, character);
    assert_eq!(str_token.map(|entry| entry.0), Some(10), "{entries:?}");
}

#[test]
fn semantic_tokens_mark_proof_operators_as_keywords() {
    let text = "fun main(): IO[Null] {\n    when[p ∨ q] {\n        p -> {\n            axiom r\n            ∴ r\n        }\n    }\n    print(\"ok\")\n}\n";
    let (ir, doc, unit) = setup(text);
    let tokens = handlers::semantic_tokens(&ir, &unit, &doc);
    let entries = decode(&tokens);
    // `∨` (line 1) and `∴` (line 4) are proof operators, i.e. keywords.
    assert!(
        entries.iter().any(|entry| entry.0 == 1 && entry.3 == 9),
        "{entries:?}"
    );
    assert!(
        entries.iter().any(|entry| entry.0 == 4 && entry.3 == 9),
        "{entries:?}"
    );
}

//! Proof diagnostics (E-CANNOT-PROVE / E-STRATEGY-FAIL) reach the LSP layer.

use lsp_types::Url;
use subl_lsp::analysis::{self, UnitKey};
use subl_lsp::documents::TextDocument;

fn document_for(path: &std::path::Path, text: &str) -> TextDocument {
    let uri = Url::from_file_path(path).expect("file uri");
    TextDocument::new(uri, "subl".to_string(), 1, text.to_string())
}

fn compile(text: &str) -> (subl_ir::IrFile, TextDocument, UnitKey) {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("main.subl");
    std::fs::write(&path, text).expect("write source");
    let ir = subl_frontend::compile_file(&path).expect("compile");
    let doc = document_for(&path, text);
    let unit = UnitKey::Single { file: path.clone() };
    (ir, doc, unit)
}

#[test]
fn unprovable_assertion_reports_cannot_prove() {
    let text = "fun main(): IO[Null] {\n    ∴ 1 > 2\n    print(\"ok\")\n}\n";
    let (ir, doc, unit) = compile(text);
    let diagnostics = analysis::diagnostics_for_document(&ir, &unit, &doc);
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| matches!(&diagnostic.code, Some(code) if matches!(code, lsp_types::NumberOrString::String(value) if value == "E-CANNOT-PROVE"))),
        "{diagnostics:?}"
    );
}

#[test]
fn failing_strategy_reports_strategy_fail() {
    let text = "fun main(): IO[Null] {\n    #simp[1 > 2]\n    print(\"ok\")\n}\n";
    let (ir, doc, unit) = compile(text);
    let diagnostics = analysis::diagnostics_for_document(&ir, &unit, &doc);
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| matches!(&diagnostic.code, Some(code) if matches!(code, lsp_types::NumberOrString::String(value) if value == "E-STRATEGY-FAIL"))),
        "{diagnostics:?}"
    );
}

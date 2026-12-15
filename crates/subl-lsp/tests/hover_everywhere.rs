//! Hover coverage across declarations, locals, fields, modules, proof bindings
//! and operators.

use std::path::{Path, PathBuf};

use lsp_types::{HoverContents, Position, Url};
use subl_lsp::analysis::UnitKey;
use subl_lsp::documents::TextDocument;
use subl_lsp::handlers;

struct Fixture {
    #[allow(dead_code)]
    dir: tempfile::TempDir,
    path: PathBuf,
    text: String,
    ir: subl_ir::IrFile,
    doc: TextDocument,
    unit: UnitKey,
}

fn fixture(text: &str) -> Fixture {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("main.subl");
    std::fs::write(&path, text).expect("write source");
    let ir = subl_frontend::compile_file(&path).expect("compile");
    let uri = Url::from_file_path(&path).expect("file uri");
    let doc = TextDocument::new(uri, "subl".to_string(), 1, text.to_string());
    let unit = UnitKey::Single { file: path.clone() };
    Fixture {
        dir,
        path,
        text: text.to_string(),
        ir,
        doc,
        unit,
    }
}

fn project(files: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join(".settings"), "// project\n").expect("settings");
    for (name, text) in files {
        let path = dir.path().join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("parent dir");
        }
        std::fs::write(&path, text).expect("write source");
    }
    let main = dir.path().join("main.subl");
    let text = std::fs::read_to_string(&main).expect("main source");
    let ir = subl_frontend::compile_project(dir.path()).expect("compile project");
    let uri = Url::from_file_path(&main).expect("file uri");
    let doc = TextDocument::new(uri, "subl".to_string(), 1, text.clone());
    let unit = UnitKey::Project {
        root: dir.path().to_path_buf(),
    };
    Fixture {
        dir,
        path: main,
        text,
        ir,
        doc,
        unit,
    }
}

fn hover_markdown(fixture: &Fixture, offset: usize) -> Option<String> {
    let position: Position = fixture.doc.position_at(offset);
    let hover = handlers::hover(&fixture.ir, &fixture.unit, &fixture.doc, position)?;
    match hover.contents {
        HoverContents::Markup(markup) => Some(markup.value),
        _ => None,
    }
}

fn hover_containing(fixture: &Fixture, needle: &str, expected: &[&str]) {
    let offset = fixture
        .text
        .find(needle)
        .unwrap_or_else(|| panic!("missing {needle}")) + needle.chars().count() / 2;
    let markdown = hover_markdown(fixture, offset)
        .unwrap_or_else(|| panic!("expected hover for {needle}"));
    for part in expected {
        assert!(markdown.contains(part), "hover on {needle}: {markdown}");
    }
}

#[test]
fn hover_on_function_declaration() {
    let fixture = fixture("fun add(x: Nat, y: Nat): Nat = x + y\n");
    hover_containing(&fixture, "add(", &["function", "add"]);
}

#[test]
fn hover_on_struct_declaration_and_constructor_use() {
    let fixture = fixture(
        "struct Point(x: Nat, y: Nat)\n\nfun main(): IO[Null] = print(toStr(Point(1, 2)))\n",
    );
    hover_containing(&fixture, "Point(1", &["struct", "Point"]);
    hover_containing(&fixture, "Point(x", &["struct", "Point"]);
}

#[test]
fn hover_on_union_alias() {
    let fixture = fixture(
        "struct Aa(x: Nat)\nstruct Bb(y: Nat)\ntype T = Aa | Bb\n\nfun main(): IO[Null] = print(toStr(Aa(1)))\n",
    );
    hover_containing(&fixture, "T =", &["T"]);
}

#[test]
fn hover_on_trait_declaration() {
    let fixture = fixture("trait Area {\n    fun area(): Nat\n}\n");
    hover_containing(&fixture, "Area {", &["trait", "Area"]);
}

#[test]
fn hover_on_parameter_inside_function() {
    let fixture = fixture("fun double(n: Nat): Nat = n + n\n");
    // hover on the second `n` (a parameter reference)
    let offset = fixture.text.rfind('n').expect("n") + 1;
    let markdown = hover_markdown(&fixture, offset).expect("hover");
    assert!(markdown.contains("parameter"), "{markdown}");
}

#[test]
fn hover_on_local_variable_and_its_use() {
    let fixture = fixture("fun main(): IO[Null] = do {\n    var greeting = \"hi\"\n    print(greeting)\n}\n");
    hover_containing(&fixture, "greeting =", &["local", "greeting"]);
    let use_offset = fixture.text.rfind("greeting").expect("use") + 2;
    let markdown = hover_markdown(&fixture, use_offset).expect("hover");
    assert!(markdown.contains("local"), "{markdown}");
    assert!(markdown.contains("greeting"), "{markdown}");
}

#[test]
fn hover_on_field_access_has_detail() {
    let fixture = fixture(
        "struct Point(x: Nat, y: Nat)\n\nfun main(): IO[Null] = do {\n    var p: Point = Point(1, 2)\n    print(toStr(p.x))\n}\n",
    );
    // Hover on a field access resolves to the field's type.
    let offset = fixture.text.find("p.x").expect("field access") + 2;
    let markdown = hover_markdown(&fixture, offset).expect("hover");
    assert!(markdown.contains("Nat"), "{markdown}");
    // Hover on the receiver resolves to the local binding.
    let receiver = fixture.text.find("p.x").expect("field access") + 1;
    let markdown = hover_markdown(&fixture, receiver).expect("hover");
    assert!(markdown.contains('p'), "{markdown}");
}

#[test]
fn hover_on_module_qualified_reference() {
    let fixture = project(&[
        ("util.subl", "fun helper(): Str = \"hi\"\n"),
        ("main.subl", "fun main(): IO[Null] = print(util::helper())\n"),
    ]);
    let offset = fixture.text.find("helper").expect("reference") + 1;
    let markdown = hover_markdown(&fixture, offset).expect("hover");
    assert!(markdown.contains("helper"), "{markdown}");
    assert!(markdown.contains("function"), "{markdown}");
}

#[test]
fn hover_on_proof_axiom_binding() {
    let fixture = fixture("fun main(): IO[Null] {\n    axiom p\n    ∴ p\n    print(\"ok\")\n}\n");
    let offset = fixture.text.find("axiom p").expect("axiom") + "axiom ".len();
    let markdown = hover_markdown(&fixture, offset).expect("hover");
    assert!(markdown.contains("axiom"), "{markdown}");
    assert!(markdown.contains('p'), "{markdown}");
}

#[test]
fn hover_on_theorem_strategy_and_quantifier_bindings() {
    let fixture = fixture(
        "@theorem\nfun h(n: Int)<n > 0>: Null<n + n > 0> {\n    axiom True\n}\n#simp[n > 0]\n∀ k. (k : Nat) → k > 0\n∃ m = 1, m > 0.\n",
    );
    for needle in ["h(n", "simp", "∀ k", "∃ m"] {
        let offset = fixture.text.find(needle).unwrap_or_else(|| panic!("{needle}"))
            + needle.chars().count().saturating_sub(1).max(0);
        // Move to the identifier itself (skip sigils/keywords).
        let offset = if needle.starts_with('∀') || needle.starts_with('∃') {
            offset + 2
        } else if needle == "simp" {
            fixture.text.find("simp").expect("simp") + 1
        } else {
            fixture.text.find("h(n").expect("h") + 1
        };
        assert!(
            hover_markdown(&fixture, offset).is_some(),
            "no hover for {needle}"
        );
    }
}

#[test]
fn hover_on_witness_binding() {
    let fixture = fixture("fun main(): IO[Null] {\n    ∃ x = 1, x > 0\n    print(\"ok\")\n}\n");
    let offset = fixture.text.find("x = 1").expect("witness") + 1;
    let markdown = hover_markdown(&fixture, offset).expect("hover");
    assert!(markdown.contains('x'), "{markdown}");
}

#[test]
fn hover_on_proof_keyword_shows_proof_state() {
    let fixture = fixture("fun main(): IO[Null] {\n    axiom p\n    ∴ p\n    print(\"ok\")\n}\n");
    let offset = fixture.text.find('∴').expect("therefore") + 1;
    let markdown = hover_markdown(&fixture, offset).expect("hover");
    assert!(markdown.contains("Proof state"), "{markdown}");
    assert!(markdown.contains("Goal"), "{markdown}");
}

#[test]
fn hover_on_empty_position_returns_none() {
    let fixture = fixture("fun f(n: Nat): Nat = n\n");
    let offset = fixture.text.find("\n\n").map(|index| index + 1).unwrap_or(0);
    assert!(hover_markdown(&fixture, offset).is_none());
}

#[test]
fn hover_on_primitive_types_and_unit_io() {
    let fixture = fixture("fun f(n: Int): Bool = True\nfun g(): IO[Null] = print(\"ok\")\n");
    hover_containing(&fixture, "Int)", &["Integers", "type"]);
    hover_containing(&fixture, "Bool =", &["Booleans", "type"]);
    hover_containing(&fixture, "IO[", &["IO", "type"]);
}

#[test]
fn hover_on_builtin_print_and_to_str() {
    let fixture = fixture("fun main(): IO[Null] = print(toStr(1))\n");
    hover_containing(&fixture, "print(", &["builtin", "IO[Null]"]);
    hover_containing(&fixture, "toStr(", &["builtin", "Str"]);
}

#[test]
fn hover_includes_doc_comments_for_declarations() {
    let fixture = fixture(
        "// Doubles a natural number.\nfun double(n: Nat): Nat = n + n\n\nfun main(): IO[Null] = print(toStr(double(2)))\n",
    );
    let offset = fixture.text.rfind("double").expect("reference") + 1;
    let markdown = hover_markdown(&fixture, offset).expect("hover");
    assert!(markdown.contains("Doubles a natural number"), "{markdown}");
}

//! Completion matrix: keywords, types, fields, methods, constructors, module
//! paths, locals, proof snippets and Unicode expansions.

mod common;

use common::{completion_labels, completions, fixture, offset_of, project};
use lsp_types::CompletionItemKind;

fn source_with_do() -> &'static str {
    "fun main(): IO[Null] = do {\n    var greeting = \"hi\"\n    print(greeting)\n}\n"
}

#[test]
fn completion_offers_language_keywords() {
    let fixture = fixture(source_with_do());
    let offset = offset_of(&fixture, "print(greeting)");
    let labels = completion_labels(&fixture, offset);
    for keyword in ["fun", "struct", "type", "trait", "var", "when", "do", "if"] {
        assert!(labels.contains(&keyword.to_string()), "missing {keyword}: {labels:?}");
    }
}

#[test]
fn completion_in_type_position_offers_types_but_not_functions() {
    let fixture = fixture(
        "struct S(x: Nat)\ntrait T { fun t(): Nat }\nfun f(n: Nat): Nat = n\n",
    );
    let offset = offset_of(&fixture, "Nat)") ;
    let items = completions(&fixture, offset);
    let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
    assert!(labels.contains(&"S"), "{labels:?}");
    assert!(labels.contains(&"T"), "{labels:?}");
    assert!(labels.contains(&"Nat"), "{labels:?}");
    assert!(!labels.contains(&"f"), "function offered in type position: {labels:?}");
    assert!(!labels.contains(&"print"), "{labels:?}");
    assert!(items
        .iter()
        .filter(|item| matches!(item.label.as_str(), "S" | "T" | "Nat"))
        .all(|item| item.kind == Some(CompletionItemKind::KEYWORD)
            || item.kind == Some(CompletionItemKind::STRUCT)
            || item.kind == Some(CompletionItemKind::INTERFACE)));
}

#[test]
fn completion_offers_fields_after_dot() {
    let fixture = fixture(
        "struct Point(x: Nat, y: Nat)\n\nfun main(): IO[Null] = do {\n    var p: Point = Point(1, 2)\n    print(toStr(p.x))\n}\n",
    );
    let offset = offset_of(&fixture, "p.x") + 2;
    let items = completions(&fixture, offset);
    let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
    assert!(labels.contains(&"x"), "{labels:?}");
    assert!(labels.contains(&"y"), "{labels:?}");
    assert!(items
        .iter()
        .filter(|item| matches!(item.label.as_str(), "x" | "y"))
        .all(|item| item.kind == Some(CompletionItemKind::FIELD)));
}

#[test]
fn completion_offers_methods_after_dot() {
    let fixture = fixture(
        "struct Point(x: Nat, y: Nat)\nfun Point.offset(): Nat = self.x\n\nfun main(): IO[Null] = do {\n    var p: Point = Point(1, 2)\n    print(toStr(p.offset()))\n}\n",
    );
    let offset = offset_of(&fixture, "p.offset") + 2;
    let items = completions(&fixture, offset);
    let method = items
        .iter()
        .find(|item| item.label == "offset")
        .unwrap_or_else(|| panic!("missing method: {:?}", items.iter().map(|i| &i.label).collect::<Vec<_>>()));
    assert_eq!(method.kind, Some(CompletionItemKind::METHOD));
}

#[test]
fn completion_after_dot_has_no_keywords() {
    let fixture = fixture(
        "struct Point(x: Nat, y: Nat)\n\nfun main(): IO[Null] = do {\n    var p: Point = Point(1, 2)\n    print(toStr(p.x))\n}\n",
    );
    let offset = offset_of(&fixture, "p.x") + 2;
    let labels = completion_labels(&fixture, offset);
    for keyword in ["fun", "struct", "var", "do", "when", "print"] {
        assert!(
            !labels.contains(&keyword.to_string()),
            "unexpected {keyword} after dot: {labels:?}"
        );
    }
}

#[test]
fn completion_offers_constructor_in_expected_type_position() {
    let fixture = fixture(
        "struct Point(x: Nat, y: Nat)\n\nfun main(): IO[Null] = do {\n    var p: Point = \n    print(toStr(p.x))\n}\n",
    );
    let offset = offset_of(&fixture, "var p: Point = ") + "var p: Point = ".len();
    let labels = completion_labels(&fixture, offset);
    assert!(labels.contains(&"Point".to_string()), "{labels:?}");
}

#[test]
fn completion_offers_module_members_after_path_separator() {
    let fixture = project(&[
        ("util/helper.subl", "fun helper(): Str = \"hi\"\nfun other(): Str = \"yo\"\n"),
        ("main.subl", "fun main(): IO[Null] = print(util::)\n"),
    ]);
    let offset = offset_of(&fixture, "util::") + "util::".len();
    let labels = completion_labels(&fixture, offset);
    assert!(labels.contains(&"helper".to_string()), "{labels:?}");
    assert!(labels.contains(&"other".to_string()), "{labels:?}");
}

#[test]
fn completion_respects_local_scope() {
    let fixture = fixture(
        "fun main(): IO[Null] = do {\n    var first = 1\n    var second = 2\n    print(first)\n}\n",
    );
    let in_scope = offset_of(&fixture, "print(first)");
    let labels = completion_labels(&fixture, in_scope);
    assert!(labels.contains(&"first".to_string()), "{labels:?}");
    assert!(labels.contains(&"second".to_string()), "{labels:?}");

    let before_second = offset_of(&fixture, "var second = ") + "var second = ".len();
    let labels = completion_labels(&fixture, before_second);
    assert!(labels.contains(&"first".to_string()), "{labels:?}");
    assert!(
        !labels.contains(&"second".to_string()),
        "self-reference offered: {labels:?}"
    );
}

#[test]
fn completion_offers_proof_snippets_after_hash() {
    let fixture = fixture("fun main(): IO[Null] {\n    axiom p\n    #\n    print(\"ok\")\n}\n");
    let offset = offset_of(&fixture, "#\n") + 1;
    let items = completions(&fixture, offset);
    let auto = items
        .iter()
        .find(|item| item.label == "auto")
        .unwrap_or_else(|| panic!("missing auto: {:?}", items.iter().map(|i| &i.label).collect::<Vec<_>>()));
    assert_eq!(auto.insert_text_format, Some(lsp_types::InsertTextFormat::SNIPPET));
    assert!(auto.insert_text.as_deref().unwrap_or("").starts_with("auto["));
    let ring = items.iter().find(|item| item.label == "ring").expect("ring snippet");
    assert_eq!(ring.kind, Some(CompletionItemKind::SNIPPET));
}

#[test]
fn completion_expands_ascii_names_to_unicode_symbols() {
    let fixture = fixture("fun main(): IO[Null] = do {\n    var p = True\n    print(\"ok\")\n}\n");
    let offset = offset_of(&fixture, "var p") + "var ".len();
    let items = completions(&fixture, offset);
    let exists = items
        .iter()
        .find(|item| item.insert_text.as_deref() == Some("∃"))
        .expect("exists expansion");
    assert!(exists.label.contains('∃'), "{}", exists.label);
    assert_eq!(exists.insert_text.as_deref(), Some("∃"));
    assert_eq!(exists.kind, Some(CompletionItemKind::OPERATOR));
    let forall = items
        .iter()
        .find(|item| item.insert_text.as_deref() == Some("∀"))
        .expect("forall expansion");
    assert_eq!(forall.insert_text.as_deref(), Some("∀"));
}

#[test]
fn completion_filters_by_prefix() {
    let fixture = fixture(source_with_do());
    let offset = offset_of(&fixture, "print(greeting)") + "pr".len();
    let labels = completion_labels(&fixture, offset);
    assert!(labels.contains(&"print".to_string()), "{labels:?}");
    assert!(!labels.contains(&"toStr".to_string()), "{labels:?}");
}

#[test]
fn completion_is_empty_inside_strings_and_comments() {
    let fixture = fixture("fun main(): IO[Null] = do {\n    // hello comment\n    print(\"hello\")\n}\n");
    let in_string = offset_of(&fixture, "\"hello\"") + 2;
    assert!(completions(&fixture, in_string).is_empty());
    let in_comment = offset_of(&fixture, "comment");
    assert!(completions(&fixture, in_comment).is_empty());
}

#[test]
fn completion_after_do_brace_ranks_io_builtins_first() {
    let fixture = fixture("fun main(): IO[Null] = do {\n}\n");
    let offset = offset_of(&fixture, "do {\n") + "do {".len();
    let items = completions(&fixture, offset);
    let print = items
        .iter()
        .find(|item| item.label == "print")
        .expect("print completion");
    assert!(
        print.sort_text.as_deref().unwrap_or("").starts_with('0'),
        "{print:?}"
    );
}

#[test]
fn completion_item_details_carry_signatures() {
    let fixture = fixture("fun add(x: Nat, y: Nat): Nat = x + y\n\nfun main(): IO[Null] = print(toStr(add(1, 2)))\n");
    let offset = offset_of(&fixture, "add(1") + 1;
    let items = completions(&fixture, offset);
    let add = items.iter().find(|item| item.label == "add").expect("add item");
    assert!(add.detail.as_deref().unwrap_or("").contains("Nat"), "{add:?}");
}

#[test]
fn completion_in_empty_document_does_not_panic() {
    let fixture = fixture("");
    let labels = completion_labels(&fixture, 0);
    assert!(!labels.is_empty(), "expected keyword completions");
    assert!(labels.contains(&"fun".to_string()), "{labels:?}");
}

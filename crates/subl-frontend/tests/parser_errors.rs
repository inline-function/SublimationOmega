//! Parser error recovery: several errors are reported, recovery does not
//! cascade, later declarations survive, and the CST stays lossless.

use subl_ir::{Severity, Sources, Syntax, SyntaxKind};
use subl_frontend::parser::{self, ParseResult};

fn parse(source: &str) -> (Sources, ParseResult) {
    let mut sources = Sources::default();
    let file = sources.add("recovery.subl", source);
    let lexed = subl_frontend::lexer::lex(file, source);
    let parsed = parser::parse(file, lexed.tokens, lexed.diags);
    (sources, parsed)
}

fn error_codes(parsed: &ParseResult) -> Vec<String> {
    parsed
        .diags
        .iter()
        .filter(|diag| matches!(diag.severity, Severity::Error))
        .map(|diag| diag.code.clone())
        .collect()
}

fn error_nodes(parsed: &ParseResult) -> usize {
    parsed
        .nodes
        .iter()
        .filter(|node| node.kind == SyntaxKind::Error)
        .count()
}

fn assert_lossless(sources: &Sources, parsed: &mut ParseResult, source: &str) {
    let syntax = Syntax {
        tokens: std::mem::take(&mut parsed.tokens),
        nodes: std::mem::take(&mut parsed.nodes),
        root: parsed.root,
    };
    assert_eq!(syntax.pprint(sources), source);
}

#[test]
fn one_bad_declaration_does_not_cascade() {
    let source = "fun broken(): = 1\n\nfun main(): IO[Null] = print(\"ok\")\n";
    let (_, parsed) = parse(source);
    let codes = error_codes(&parsed);
    assert_eq!(codes, vec!["E-PARSE-EXPECTED-TYPE"], "{codes:?}");
    assert!(parsed.ast.funs.iter().any(|fun| fun.name == "main"));
}

#[test]
fn recovers_after_several_broken_declarations() {
    let source = "fun broken(): = 1\n\nfun alsoBroken(): IO[Null] = print(\n\nfun main(): IO[Null] {\n    print(\"ok\")\n}\n";
    let (_, parsed) = parse(source);
    let codes = error_codes(&parsed);
    assert!(codes.len() >= 2, "expected multiple errors: {codes:?}");
    assert!(error_nodes(&parsed) >= 1, "expected an Error recovery node");
    assert!(parsed.ast.funs.iter().any(|fun| fun.name == "main"));
}

#[test]
fn recovers_inside_a_function_block() {
    let source = "fun broken(): IO[Null] {\n    var x: = 1\n    print(\n    var y = 2\n    print(toStr(y))\n}\n\nfun main(): IO[Null] = print(\"ok\")\n";
    let (_, parsed) = parse(source);
    let codes = error_codes(&parsed);
    assert!(codes.len() >= 2, "expected multiple errors: {codes:?}");
    assert!(error_nodes(&parsed) >= 2, "one Error marker per bad statement");
    assert!(parsed.ast.funs.iter().any(|fun| fun.name == "broken"));
    assert!(parsed.ast.funs.iter().any(|fun| fun.name == "main"));
}

#[test]
fn recovery_keeps_the_cst_lossless() {
    let source = "fun broken(): = 1\n\nfun main(): IO[Null] {\n    print(\"ok\")\n}\n";
    let (sources, mut parsed) = parse(source);
    assert!(!error_codes(&parsed).is_empty());
    assert_lossless(&sources, &mut parsed, source);
}

#[test]
fn block_recovery_keeps_the_cst_lossless() {
    let source = "fun broken(): IO[Null] {\n    var x: = 1\n    print(\n}\n\nfun main(): IO[Null] = print(\"ok\")\n";
    let (sources, mut parsed) = parse(source);
    assert!(!error_codes(&parsed).is_empty());
    assert_lossless(&sources, &mut parsed, source);
}

#[test]
fn top_level_statements_are_rejected() {
    let source = "1 + 2\nfun main(): IO[Null] = print(\"ok\")\n";
    let (_, parsed) = parse(source);
    let codes = error_codes(&parsed);
    assert!(
        codes.iter().any(|code| code == "E-PARSE-UNEXPECTED-TOP-LEVEL"),
        "{codes:?}"
    );
    assert!(parsed.ast.funs.iter().any(|fun| fun.name == "main"));
}

#[test]
fn missing_return_type_is_reported_at_the_type_slot() {
    let source = "fun broken(): = 1\n";
    let (_, parsed) = parse(source);
    let diagnostic = parsed
        .diags
        .iter()
        .find(|diag| diag.code == "E-PARSE-EXPECTED-TYPE")
        .expect("expected a type error");
    let span = diagnostic.span.expect("parse errors carry spans");
    assert_eq!(&source[span.start as usize..span.end as usize], "=");
}

#[test]
fn missing_pattern_is_reported() {
    let source = "fun f(n: Nat): Nat = when(n) {\n  -> 1\n}\nfun main(): IO[Null] = print(\"ok\")\n";
    let (_, parsed) = parse(source);
    assert!(
        error_codes(&parsed)
            .iter()
            .any(|code| code == "E-PARSE-EXPECTED-PATTERN"),
        "{:?}",
        error_codes(&parsed)
    );
}

#[test]
fn missing_arrow_is_reported() {
    let source = "fun f(n: Nat): Nat = when(n) {\n  0 1\n}\nfun main(): IO[Null] = print(\"ok\")\n";
    let (_, parsed) = parse(source);
    assert!(
        error_codes(&parsed)
            .iter()
            .any(|code| code == "E-PARSE-EXPECTED-ARROW"),
        "{:?}",
        error_codes(&parsed)
    );
}

#[test]
fn unclosed_parenthesis_is_reported_once() {
    let source = "fun f(): Nat = (1 + 2\nfun main(): IO[Null] = print(\"ok\")\n";
    let (_, parsed) = parse(source);
    let codes = error_codes(&parsed);
    assert!(
        codes.iter().any(|code| code == "E-PARSE-EXPECTED-RPAREN"),
        "{codes:?}"
    );
    assert!(
        codes.len() <= 3,
        "one missing paren should not cascade: {codes:?}"
    );
}

#[test]
fn malformed_proposition_is_reported() {
    let source = "@theorem\nfun t(): Null<1 +> { axiom True }\nfun main(): IO[Null] = print(\"ok\")\n";
    let (_, parsed) = parse(source);
    assert!(
        error_codes(&parsed)
            .iter()
            .any(|code| code == "E-PARSE-EXPECTED-PROP-EXPR"),
        "{:?}",
        error_codes(&parsed)
    );
}

#[test]
fn empty_and_garbage_sources_do_not_panic() {
    for source in ["", "   \n\t\n", "@@@", "fun", "struct", "type ="] {
        let (_, parsed) = parse(source);
        // The parser always returns a usable CST root, even on garbage.
        assert!(parsed.root.0 < parsed.nodes.len() as u32 || parsed.nodes.is_empty());
    }
}

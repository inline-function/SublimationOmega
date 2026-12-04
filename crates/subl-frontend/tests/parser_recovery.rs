use subl_ir::{Severity, Sources, Syntax, SyntaxKind};

#[test]
fn recovers_after_broken_declarations() {
    let source = "fun broken(): = 1\n\nfun alsoBroken(): IO[Null] = print(\n\nfun main(): IO[Null] {\n    print(\"ok\")\n}\n";
    let mut sources = Sources::default();
    let file = sources.add("recovery.subl", source);

    let lexed = subl_frontend::lexer::lex(file, source);
    let parsed = subl_frontend::parser::parse(file, lexed.tokens, lexed.diags);

    let errors = parsed
        .diags
        .iter()
        .filter(|diag| matches!(diag.severity, Severity::Error))
        .count();
    assert!(
        errors >= 2,
        "expected multiple errors, got {:?}",
        parsed.diags
    );
    assert!(
        parsed
            .nodes
            .iter()
            .any(|node| node.kind == SyntaxKind::Error),
        "expected an Error recovery node in the CST"
    );
    assert!(
        parsed.ast.funs.iter().any(|fun| fun.name == "main"),
        "main should still be parsed after recovery"
    );

    let syntax = Syntax {
        nodes: parsed.nodes,
        tokens: parsed.tokens,
        root: parsed.root,
    };
    assert_eq!(
        syntax.pprint(&sources),
        source,
        "recovery must keep the CST lossless"
    );
}

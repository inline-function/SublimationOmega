use subl_ir::{FileId, TokenKind};

fn kinds(source: &str) -> Vec<TokenKind> {
    let result = subl_frontend::lexer::lex(FileId(0), source);
    assert!(
        result.diags.is_empty(),
        "unexpected lex errors: {:?}",
        result.diags
    );
    result
        .tokens
        .into_iter()
        .map(|token| token.kind)
        .filter(|kind| {
            !matches!(
                kind,
                TokenKind::Whitespace | TokenKind::Newline | TokenKind::Comment | TokenKind::Eof
            )
        })
        .collect()
}

#[test]
fn lexes_unicode_identifiers_and_keywords() {
    let tokens = kinds("fun 求和(甲: Nat): Nat = 甲");
    assert!(matches!(tokens[0], TokenKind::Fun));
    assert!(matches!(&tokens[1], TokenKind::Ident(name) if name == "求和"));
    assert!(matches!(tokens[2], TokenKind::LParen));
    assert!(matches!(&tokens[3], TokenKind::Ident(name) if name == "甲"));
}

#[test]
fn lexes_when_branch_and_proof_operators() {
    let tokens = kinds("a :> b -> c ∵ p ∴ q → r ∧ s");
    assert!(matches!(tokens[1], TokenKind::ColonGreater));
    assert!(matches!(tokens[3], TokenKind::Arrow));
    assert!(matches!(tokens[5], TokenKind::Because));
    assert!(matches!(tokens[7], TokenKind::Therefore));
    assert!(matches!(tokens[9], TokenKind::Implies));
    assert!(matches!(tokens[11], TokenKind::And));
}

#[test]
fn comments_and_strings_become_single_tokens() {
    let tokens = kinds("// hi\n/* block */ \"a\\n\\\"b\"");
    assert!(matches!(&tokens[0], TokenKind::Str(value) if value == "a\n\"b"));
}

#[test]
fn unterminated_string_is_reported() {
    let result = subl_frontend::lexer::lex(FileId(0), "\"oops");
    assert!(result
        .diags
        .iter()
        .any(|diag| diag.code == "E-LEX-UNTERMINATED-STRING"));
}

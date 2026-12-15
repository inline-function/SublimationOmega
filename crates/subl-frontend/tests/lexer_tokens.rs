//! Lexer coverage: every token kind, Unicode identifiers, comments, string
//! escapes, trivia, spans and error tokens.

use subl_ir::{FileId, Token, TokenKind};

fn lex(source: &str) -> Vec<Token> {
    let result = subl_frontend::lexer::lex(FileId(0), source);
    assert!(
        result.diags.is_empty(),
        "unexpected lex errors for {source:?}: {:?}",
        result.diags
    );
    result.tokens
}

fn is_trivia(kind: &TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Whitespace | TokenKind::Newline | TokenKind::Comment | TokenKind::Eof
    )
}

/// Significant tokens only (no trivia, no EOF).
fn significant(source: &str) -> Vec<TokenKind> {
    lex(source)
        .into_iter()
        .map(|token| token.kind)
        .filter(|kind| !is_trivia(kind))
        .collect()
}

#[test]
fn every_keyword_lexes_to_its_dedicated_kind() {
    let cases = [
        ("fun", TokenKind::Fun),
        ("struct", TokenKind::Struct),
        ("type", TokenKind::Type),
        ("trait", TokenKind::Trait),
        ("axiom", TokenKind::Axiom),
        ("theorem", TokenKind::Theorem),
        ("def", TokenKind::Def),
        ("defset", TokenKind::Defset),
        ("opaque", TokenKind::Opaque),
        ("diverges", TokenKind::Diverges),
        ("root", TokenKind::Root),
        ("impure", TokenKind::Impure),
        ("mut", TokenKind::Mut),
        ("var", TokenKind::Var),
        ("if", TokenKind::If),
        ("else", TokenKind::Else),
        ("when", TokenKind::When),
        ("do", TokenKind::Do),
        ("is", TokenKind::Is),
        ("with", TokenKind::With),
        ("apply", TokenKind::Apply),
        ("run", TokenKind::Run),
        ("return", TokenKind::Return),
        ("by", TokenKind::By),
        ("forall", TokenKind::Forall),
        ("exists", TokenKind::Exists),
        ("True", TokenKind::True),
        ("False", TokenKind::False),
        ("Null", TokenKind::Null),
    ];
    for (text, expected) in cases {
        let kinds = significant(text);
        assert_eq!(kinds.len(), 1, "{text}");
        assert_eq!(kinds[0], expected, "{text}");
    }
}

#[test]
fn keyword_prefixes_stay_identifiers() {
    for text in ["functional", "structure", "typed", "axiology", "nullable"] {
        let kinds = significant(text);
        assert_eq!(kinds, vec![TokenKind::Ident(text.to_string())], "{text}");
    }
}

#[test]
fn ascii_punctuation_maps_to_token_kinds() {
    let cases = [
        ("(", TokenKind::LParen),
        (")", TokenKind::RParen),
        ("[", TokenKind::LBracket),
        ("]", TokenKind::RBracket),
        ("{", TokenKind::LBrace),
        ("}", TokenKind::RBrace),
        (":", TokenKind::Colon),
        ("::", TokenKind::ColonColon),
        (":>", TokenKind::ColonGreater),
        ("=", TokenKind::Eq),
        ("==", TokenKind::EqEq),
        ("!=", TokenKind::NotEq),
        ("->", TokenKind::Arrow),
        ("=>", TokenKind::FatArrow),
        (",", TokenKind::Comma),
        (".", TokenKind::Dot),
        ("..", TokenKind::DotDot),
        ("#", TokenKind::Hash),
        ("@", TokenKind::At),
        ("$", TokenKind::Dollar),
        (";", TokenKind::Semi),
        ("+", TokenKind::Plus),
        ("-", TokenKind::Minus),
        ("*", TokenKind::Star),
        ("/", TokenKind::Slash),
        ("%", TokenKind::Percent),
        ("<", TokenKind::Lt),
        (">", TokenKind::Gt),
        ("<=", TokenKind::Le),
        (">=", TokenKind::Ge),
        ("&&", TokenKind::AmpAmp),
        ("||", TokenKind::PipePipe),
        ("!", TokenKind::Bang),
        ("|", TokenKind::Pipe),
    ];
    for (text, expected) in cases {
        let kinds = significant(text);
        assert_eq!(kinds.len(), 1, "{text}");
        assert_eq!(kinds[0], expected, "{text}");
    }
}

#[test]
fn unicode_operators_map_to_proposition_tokens() {
    let cases = [
        ("∈", TokenKind::In),
        ("∵", TokenKind::Because),
        ("∴", TokenKind::Therefore),
        ("→", TokenKind::Implies),
        ("∧", TokenKind::And),
        ("∨", TokenKind::Or),
        ("↔", TokenKind::Iff),
        ("¬", TokenKind::Not),
        ("∀", TokenKind::Forall),
        ("∃", TokenKind::Exists),
        ("≠", TokenKind::NotEq),
        ("≤", TokenKind::Le),
        ("≥", TokenKind::Ge),
        ("⊤", TokenKind::Top),
        ("⊥", TokenKind::Bottom),
    ];
    for (text, expected) in cases {
        let kinds = significant(text);
        assert_eq!(kinds.len(), 1, "{text}");
        assert_eq!(kinds[0], expected, "{text}");
    }
}

#[test]
fn unknown_symbols_become_op_tokens() {
    let kinds = significant("? ⟡ ✚");
    assert_eq!(
        kinds,
        vec![
            TokenKind::Op("?".to_string()),
            TokenKind::Op("⟡".to_string()),
            TokenKind::Op("✚".to_string()),
        ]
    );
}

#[test]
fn unicode_identifiers_are_ident_tokens() {
    let kinds = significant("求和 甲_2 café λx");
    assert_eq!(
        kinds,
        vec![
            TokenKind::Ident("求和".to_string()),
            TokenKind::Ident("甲_2".to_string()),
            TokenKind::Ident("café".to_string()),
            TokenKind::Ident("λx".to_string()),
        ]
    );
}

#[test]
fn underscore_is_an_identifier_prefix() {
    // The identifier rule runs before punctuation, so a bare `_` is an
    // identifier named `_` rather than the `Underscore` token.
    assert_eq!(
        significant("_ _foo foo_"),
        vec![
            TokenKind::Ident("_".to_string()),
            TokenKind::Ident("_foo".to_string()),
            TokenKind::Ident("foo_".to_string()),
        ]
    );
}

#[test]
fn nat_and_rat_literals() {
    assert_eq!(
        significant("0 42 1.5 007"),
        vec![
            TokenKind::Nat(0),
            TokenKind::Nat(42),
            TokenKind::Rat("1.5".to_string()),
            TokenKind::Nat(7),
        ]
    );
}

#[test]
fn a_trailing_dot_is_not_part_of_a_number() {
    assert_eq!(
        significant("1.foo 1..3"),
        vec![
            TokenKind::Nat(1),
            TokenKind::Dot,
            TokenKind::Ident("foo".to_string()),
            TokenKind::Nat(1),
            TokenKind::DotDot,
            TokenKind::Nat(3),
        ]
    );
}

#[test]
fn dollar_indexes_are_lexed_as_one_token() {
    assert_eq!(
        significant("$ $0 $12 $x"),
        vec![
            TokenKind::Dollar,
            TokenKind::DollarIndex(0),
            TokenKind::DollarIndex(12),
            TokenKind::Dollar,
            TokenKind::Ident("x".to_string()),
        ]
    );
}

#[test]
fn string_escapes_are_decoded() {
    let kinds = significant(r#""a\nb\tc\rd\"e\\f\$g""#);
    assert_eq!(
        kinds,
        vec![TokenKind::Str("a\nb\tc\rd\"e\\f$g".to_string())]
    );
}

#[test]
fn unknown_string_escape_keeps_the_backslash() {
    let kinds = significant(r#""a\qb""#);
    assert_eq!(kinds, vec![TokenKind::Str("a\\qb".to_string())]);
}

#[test]
fn strings_keep_unicode_and_raw_newlines() {
    let kinds = significant("\"你好\n世界\"");
    assert_eq!(kinds, vec![TokenKind::Str("你好\n世界".to_string())]);
}

#[test]
fn unterminated_string_reports_an_error_token() {
    let result = subl_frontend::lexer::lex(FileId(0), "\"oops");
    assert!(result
        .diags
        .iter()
        .any(|diag| diag.code == "E-LEX-UNTERMINATED-STRING"));
    let last = result.tokens.last().expect("eof token");
    assert_eq!(last.kind, TokenKind::Eof);
    assert!(result
        .tokens
        .iter()
        .any(|token| matches!(token.kind, TokenKind::Error(_))));
}

#[test]
fn unterminated_block_comment_reports_an_error() {
    let result = subl_frontend::lexer::lex(FileId(0), "/* never closed");
    assert!(result
        .diags
        .iter()
        .any(|diag| diag.code == "E-LEX-UNTERMINATED-COMMENT"));
    assert_eq!(
        result.tokens[0].kind,
        TokenKind::Comment,
        "the whole tail is one comment token"
    );
}

#[test]
fn overflowing_integer_reports_bad_number() {
    let result = subl_frontend::lexer::lex(FileId(0), "99999999999999999999999999");
    assert!(result
        .diags
        .iter()
        .any(|diag| diag.code == "E-LEX-BAD-NUMBER"));
    assert!(result
        .tokens
        .iter()
        .any(|token| matches!(token.kind, TokenKind::Error(_))));
}

#[test]
fn comments_are_single_tokens_and_do_not_eat_newlines() {
    let tokens = lex("// line\n/* block\nstill */");
    let kinds: Vec<_> = tokens.iter().map(|token| &token.kind).collect();
    assert_eq!(
        kinds,
        vec![
            &TokenKind::Comment,
            &TokenKind::Newline,
            &TokenKind::Comment,
            &TokenKind::Eof,
        ]
    );
}

#[test]
fn whitespace_runs_are_merged_but_newlines_are_separate() {
    let tokens = lex("  \t \n \r\n");
    let kinds: Vec<_> = tokens.into_iter().map(|token| token.kind).collect();
    assert_eq!(
        kinds,
        vec![
            TokenKind::Whitespace,
            TokenKind::Newline,
            TokenKind::Whitespace,
            TokenKind::Newline,
            TokenKind::Eof,
        ]
    );
}

#[test]
fn empty_source_has_only_eof() {
    let tokens = lex("");
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].kind, TokenKind::Eof);
    assert_eq!(tokens[0].span.start, 0);
    assert_eq!(tokens[0].span.end, 0);
}

#[test]
fn token_spans_cover_the_exact_source_text() {
    let source = "fun 求和(x: Nat): Nat = x + 1 // tail\n";
    for token in lex(source) {
        let text = &source[token.span.start as usize..token.span.end as usize];
        match &token.kind {
            TokenKind::Ident(name) => assert_eq!(text, name),
            TokenKind::Nat(value) => assert_eq!(text, value.to_string()),
            TokenKind::Str(_) => assert!(text.starts_with('"') && text.ends_with('"'), "{text}"),
            TokenKind::Comment => assert_eq!(text, "// tail"),
            TokenKind::Whitespace | TokenKind::Newline | TokenKind::Eof => {}
            _ => assert!(!text.is_empty(), "empty span for {:?}", token.kind),
        }
    }
}

#[test]
fn spans_are_monotonic_and_utf8_aligned() {
    let source = "∀ n. (n : Nat) → n + 0 = n // 注释\n";
    let mut previous_end = 0;
    for token in lex(source) {
        assert!(token.span.start >= previous_end, "overlapping tokens");
        assert!(token.span.end >= token.span.start);
        assert!(source.is_char_boundary(token.span.start as usize));
        assert!(source.is_char_boundary(token.span.end as usize));
        previous_end = token.span.end;
    }
    assert_eq!(previous_end, source.len() as u32, "tokens must cover EOF");
}

#[test]
fn multi_character_operators_win_over_their_prefix() {
    assert_eq!(
        significant(":: :> -> => == != <= >= && ||"),
        vec![
            TokenKind::ColonColon,
            TokenKind::ColonGreater,
            TokenKind::Arrow,
            TokenKind::FatArrow,
            TokenKind::EqEq,
            TokenKind::NotEq,
            TokenKind::Le,
            TokenKind::Ge,
            TokenKind::AmpAmp,
            TokenKind::PipePipe,
        ]
    );
}

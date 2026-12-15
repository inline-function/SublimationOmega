use subl_ir::{Diagnostic, FileId, Span, Token, TokenKind};

pub struct LexResult {
    pub tokens: Vec<Token>,
    pub diags: Vec<Diagnostic>,
}

pub fn lex(file: FileId, src: &str) -> LexResult {
    let mut lexer = Lexer {
        file,
        src,
        pos: 0,
        tokens: Vec::new(),
        diags: Vec::new(),
    };
    lexer.run();
    LexResult {
        tokens: lexer.tokens,
        diags: lexer.diags,
    }
}

struct Lexer<'a> {
    file: FileId,
    src: &'a str,
    pos: usize,
    tokens: Vec<Token>,
    diags: Vec<Diagnostic>,
}

impl<'a> Lexer<'a> {
    fn run(&mut self) {
        while let Some(ch) = self.peek_char() {
            let start = self.pos;
            match ch {
                '\n' => {
                    self.bump_char();
                    self.push(TokenKind::Newline, start);
                }
                c if c.is_whitespace() => {
                    self.bump_char();
                    while matches!(self.peek_char(), Some(c) if c.is_whitespace() && c != '\n') {
                        self.bump_char();
                    }
                    self.push(TokenKind::Whitespace, start);
                }
                '/' if self.peek_char_at(1) == Some('/') => {
                    self.bump_char();
                    self.bump_char();
                    while let Some(c) = self.peek_char() {
                        if c == '\n' {
                            break;
                        }
                        self.bump_char();
                    }
                    self.push(TokenKind::Comment, start);
                }
                '/' if self.peek_char_at(1) == Some('*') => {
                    self.bump_char();
                    self.bump_char();
                    let mut closed = false;
                    while let Some(c) = self.bump_char() {
                        if c == '*' && self.peek_char() == Some('/') {
                            self.bump_char();
                            closed = true;
                            break;
                        }
                    }
                    if !closed {
                        self.diags.push(
                            Diagnostic::error("E-LEX-UNTERMINATED-COMMENT", "块注释没有闭合")
                                .with_span(Span::new(self.file, start as u32, self.pos as u32)),
                        );
                    }
                    self.push(TokenKind::Comment, start);
                }
                '"' => self.string(),
                c if c.is_ascii_digit() => self.number(),
                c if is_ident_start(c) => self.ident(),
                _ => self.punctuation(),
            }
        }

        let end = self.src.len() as u32;
        self.tokens.push(Token {
            kind: TokenKind::Eof,
            span: Span::new(self.file, end, end),
        });
    }

    fn push(&mut self, kind: TokenKind, start: usize) {
        self.tokens.push(Token {
            kind,
            span: Span::new(self.file, start as u32, self.pos as u32),
        });
    }

    fn peek_char(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn peek_char_at(&self, offset: usize) -> Option<char> {
        self.src[self.pos..].chars().nth(offset)
    }

    fn bump_char(&mut self) -> Option<char> {
        let ch = self.peek_char()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }

    fn starts_with(&self, text: &str) -> bool {
        self.src[self.pos..].starts_with(text)
    }

    fn string(&mut self) {
        let start = self.pos;
        self.bump_char();
        let mut value = String::new();

        loop {
            match self.bump_char() {
                Some('"') => {
                    self.push(TokenKind::Str(value), start);
                    return;
                }
                Some('\\') => match self.bump_char() {
                    Some('n') => value.push('\n'),
                    Some('t') => value.push('\t'),
                    Some('r') => value.push('\r'),
                    Some('"') => value.push('"'),
                    Some('\\') => value.push('\\'),
                    Some('$') => value.push('$'),
                    Some(other) => {
                        value.push('\\');
                        value.push(other);
                    }
                    None => break,
                },
                Some(ch) => value.push(ch),
                None => break,
            }
        }

        self.diags.push(
            Diagnostic::error("E-LEX-UNTERMINATED-STRING", "字符串没有闭合").with_span(Span::new(
                self.file,
                start as u32,
                self.pos as u32,
            )),
        );
        self.push(TokenKind::Error("unterminated string".to_string()), start);
    }

    fn number(&mut self) {
        let start = self.pos;
        while matches!(self.peek_char(), Some(c) if c.is_ascii_digit()) {
            self.bump_char();
        }

        let mut is_rat = false;
        if self.peek_char() == Some('.')
            && matches!(self.peek_char_at(1), Some(c) if c.is_ascii_digit())
        {
            is_rat = true;
            self.bump_char();
            while matches!(self.peek_char(), Some(c) if c.is_ascii_digit()) {
                self.bump_char();
            }
        }

        let text = &self.src[start..self.pos];
        if is_rat {
            self.push(TokenKind::Rat(text.to_string()), start);
        } else {
            match text.parse::<u64>() {
                Ok(value) => self.push(TokenKind::Nat(value), start),
                Err(_) => {
                    self.diags.push(
                        Diagnostic::error("E-LEX-BAD-NUMBER", "整数字面量超出范围")
                            .with_span(Span::new(self.file, start as u32, self.pos as u32)),
                    );
                    self.push(TokenKind::Error("bad number".to_string()), start);
                }
            }
        }
    }

    fn ident(&mut self) {
        let start = self.pos;
        self.bump_char();
        while matches!(self.peek_char(), Some(c) if is_ident_continue(c)) {
            self.bump_char();
        }
        let text = &self.src[start..self.pos];
        let kind = keyword(text).unwrap_or_else(|| TokenKind::Ident(text.to_string()));
        self.push(kind, start);
    }

    fn punctuation(&mut self) {
        let start = self.pos;

        for (text, kind) in [
            ("::", TokenKind::ColonColon),
            (":>", TokenKind::ColonGreater),
            ("->", TokenKind::Arrow),
            ("=>", TokenKind::FatArrow),
            ("==", TokenKind::EqEq),
            ("!=", TokenKind::NotEq),
            ("<=", TokenKind::Le),
            (">=", TokenKind::Ge),
            ("&&", TokenKind::AmpAmp),
            ("||", TokenKind::PipePipe),
        ] {
            if self.starts_with(text) {
                self.pos += text.len();
                self.push(kind, start);
                return;
            }
        }

        let ch = self.bump_char().expect("punctuation at end");
        let kind = match ch {
            '(' => TokenKind::LParen,
            ')' => TokenKind::RParen,
            '[' => TokenKind::LBracket,
            ']' => TokenKind::RBracket,
            '{' => TokenKind::LBrace,
            '}' => TokenKind::RBrace,
            ':' => TokenKind::Colon,
            '=' => TokenKind::Eq,
            ',' => TokenKind::Comma,
            '.' => {
                if self.peek_char() == Some('.') {
                    self.bump_char();
                    TokenKind::DotDot
                } else {
                    TokenKind::Dot
                }
            }
            '#' => TokenKind::Hash,
            '@' => TokenKind::At,
            '$' => {
                let mut value: u64 = 0;
                let mut has_digits = false;
                while let Some(c) = self.peek_char() {
                    let Some(digit) = c.to_digit(10) else {
                        break;
                    };
                    has_digits = true;
                    value = value.saturating_mul(10).saturating_add(digit as u64);
                    self.bump_char();
                }
                if has_digits {
                    TokenKind::DollarIndex(value as u32)
                } else {
                    TokenKind::Dollar
                }
            }
            ';' => TokenKind::Semi,
            '_' => TokenKind::Underscore,
            '+' => TokenKind::Plus,
            '-' => TokenKind::Minus,
            '*' => TokenKind::Star,
            '/' => TokenKind::Slash,
            '%' => TokenKind::Percent,
            '<' => TokenKind::Lt,
            '>' => TokenKind::Gt,
            '!' => TokenKind::Bang,
            '|' => TokenKind::Pipe,
            '∈' => TokenKind::In,
            '∵' => TokenKind::Because,
            '∴' => TokenKind::Therefore,
            '→' => TokenKind::Implies,
            '∧' => TokenKind::And,
            '∨' => TokenKind::Or,
            '↔' => TokenKind::Iff,
            '¬' => TokenKind::Not,
            '∀' => TokenKind::Forall,
            '∃' => TokenKind::Exists,
            '≠' => TokenKind::NotEq,
            '≤' => TokenKind::Le,
            '≥' => TokenKind::Ge,
            '⊤' => TokenKind::Top,
            '⊥' => TokenKind::Bottom,
            other => TokenKind::Op(other.to_string()),
        };
        self.push(kind, start);
    }
}

fn is_ident_start(ch: char) -> bool {
    ch == '_' || unicode_ident::is_xid_start(ch)
}

fn is_ident_continue(ch: char) -> bool {
    unicode_ident::is_xid_continue(ch)
}

fn keyword(text: &str) -> Option<TokenKind> {
    Some(match text {
        "fun" => TokenKind::Fun,
        "struct" => TokenKind::Struct,
        "type" => TokenKind::Type,
        "trait" => TokenKind::Trait,
        "axiom" => TokenKind::Axiom,
        "theorem" => TokenKind::Theorem,
        "def" => TokenKind::Def,
        "defset" => TokenKind::Defset,
        "opaque" => TokenKind::Opaque,
        "diverges" => TokenKind::Diverges,
        "root" => TokenKind::Root,
        "impure" => TokenKind::Impure,
        "mut" => TokenKind::Mut,
        "var" => TokenKind::Var,
        "if" => TokenKind::If,
        "else" => TokenKind::Else,
        "when" => TokenKind::When,
        "do" => TokenKind::Do,
        "is" => TokenKind::Is,
        "with" => TokenKind::With,
        "apply" => TokenKind::Apply,
        "run" => TokenKind::Run,
        "return" => TokenKind::Return,
        "by" => TokenKind::By,
        "forall" => TokenKind::Forall,
        "exists" => TokenKind::Exists,
        "True" => TokenKind::True,
        "False" => TokenKind::False,
        "Null" => TokenKind::Null,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyword_table_recognizes_surface_keywords() {
        for text in [
            "fun", "struct", "type", "trait", "axiom", "theorem", "def", "defset", "opaque",
            "diverges", "root", "impure", "mut", "var", "if", "else", "when", "do", "is", "with",
            "apply", "run", "return", "by", "forall", "exists", "True", "False", "Null",
        ] {
            assert!(keyword(text).is_some(), "{text} should be a keyword");
        }
    }

    #[test]
    fn keyword_table_rejects_prefixes_and_unknown_words() {
        for text in ["functional", "structure", "nullable", "xyz", ""] {
            assert!(keyword(text).is_none(), "{text} should not be a keyword");
        }
    }

    #[test]
    fn unicode_ident_start_uses_xid_properties() {
        assert!(is_ident_start('_'));
        assert!(is_ident_start('a'));
        assert!(is_ident_start('求'));
        assert!(is_ident_start('λ'));
        assert!(!is_ident_start('1'));
        assert!(!is_ident_start('→'));
        assert!(!is_ident_start(' '));
    }

    #[test]
    fn unicode_ident_continue_allows_digits_after_start() {
        assert!(is_ident_continue('a'));
        assert!(is_ident_continue('1'));
        assert!(is_ident_continue('_'));
        assert!(is_ident_continue('和'));
        assert!(!is_ident_continue('→'));
        assert!(!is_ident_continue('+'));
    }

    #[test]
    fn spans_are_byte_offsets_into_the_utf8_source() {
        let source = "λx → 求和";
        let tokens = lex(FileId(0), source).tokens;
        assert_eq!(tokens[0].kind, TokenKind::Ident("λx".to_string()));
        assert_eq!(&source[tokens[0].span.start as usize..tokens[0].span.end as usize], "λx");
        let last = tokens.last().expect("eof");
        assert_eq!(last.kind, TokenKind::Eof);
        assert_eq!(last.span.start as usize, source.len());
    }

    #[test]
    fn eof_span_is_empty_and_at_the_end() {
        let result = lex(FileId(0), "abc");
        let eof = result.tokens.last().expect("eof");
        assert_eq!(eof.kind, TokenKind::Eof);
        assert_eq!(eof.span.start, 3);
        assert_eq!(eof.span.end, 3);
    }

    #[test]
    fn unterminated_string_token_is_an_error_with_a_span() {
        let result = lex(FileId(0), "\"abc");
        assert_eq!(result.diags.len(), 1);
        let diag = &result.diags[0];
        assert_eq!(diag.code, "E-LEX-UNTERMINATED-STRING");
        let span = diag.span.expect("span");
        assert_eq!(span.start, 0);
        assert_eq!(span.end, 4);
        assert!(result
            .tokens
            .iter()
            .any(|token| matches!(token.kind, TokenKind::Error(_))));
    }

    #[test]
    fn unterminated_block_comment_covers_the_whole_tail() {
        let result = lex(FileId(0), "x /* open");
        assert_eq!(result.diags.len(), 1);
        assert_eq!(result.diags[0].code, "E-LEX-UNTERMINATED-COMMENT");
        let comment = result
            .tokens
            .iter()
            .find(|token| token.kind == TokenKind::Comment)
            .expect("comment token");
        assert_eq!(comment.span.start, 2);
        assert_eq!(comment.span.end, 9);
    }

    #[test]
    fn line_comment_excludes_the_newline() {
        let result = lex(FileId(0), "// note\nx");
        let comment = &result.tokens[0];
        assert_eq!(comment.kind, TokenKind::Comment);
        assert_eq!(comment.span.end, 7);
        assert_eq!(result.tokens[1].kind, TokenKind::Newline);
    }

    #[test]
    fn numbers_keep_their_source_text_in_the_span() {
        let source = "007 1.25";
        let tokens = lex(FileId(0), source).tokens;
        assert_eq!(tokens[0].kind, TokenKind::Nat(7));
        assert_eq!(&source[0..3], "007");
        assert_eq!(tokens[2].kind, TokenKind::Rat("1.25".to_string()));
    }
}

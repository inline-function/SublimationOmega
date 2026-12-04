use subl_ir::{
    BinOp, CstNode, Diagnostic, Element, FileId, NodeId, Prim, Span, Syntax, SyntaxKind, Token,
    TokenId, TokenKind,
};

/// Small frontend AST. M1 grows it in place: declarations, types, expressions
/// and patterns all live here before resolution.
#[derive(Default)]
pub struct Ast {
    pub funs: Vec<FunAst>,
}

pub struct FunAst {
    pub name: String,
    pub params: Vec<ParamAst>,
    pub ret: TypeAst,
    pub body: ExprAst,
    pub span: Span,
}

pub struct ParamAst {
    pub name: String,
    pub ty: TypeAst,
}

pub struct TypeAst {
    pub kind: TypeKindAst,
    pub span: Span,
}

pub enum TypeKindAst {
    Prim(Prim),
    Io(Box<TypeAst>),
    Named(String, Vec<TypeAst>),
}

pub struct ExprAst {
    pub kind: ExprKindAst,
    pub span: Span,
}

pub enum ExprKindAst {
    Str(String),
    Nat(u64),
    Bool(bool),
    Var(String),
    Call {
        callee: String,
        args: Vec<ExprAst>,
    },
    If {
        cond: Box<ExprAst>,
        then_branch: Box<ExprAst>,
        else_branch: Option<Box<ExprAst>>,
    },
    BinOp {
        op: BinOp,
        lhs: Box<ExprAst>,
        rhs: Box<ExprAst>,
    },
    Block(Box<ExprAst>),
}

pub struct ParseResult {
    pub tokens: Vec<Token>,
    pub nodes: Vec<CstNode>,
    pub root: NodeId,
    pub ast: Ast,
    pub diags: Vec<Diagnostic>,
}

pub fn parse(file: FileId, tokens: Vec<Token>, diags: Vec<Diagnostic>) -> ParseResult {
    Parser {
        file,
        tokens,
        pos: 0,
        nodes: Vec::new(),
        diags,
        ast: Ast::default(),
    }
    .run()
}

struct Parser {
    file: FileId,
    tokens: Vec<Token>,
    pos: usize,
    nodes: Vec<CstNode>,
    diags: Vec<Diagnostic>,
    ast: Ast,
}

struct ExprNode {
    ast: ExprAst,
    node: NodeId,
    start: usize,
    end: usize,
}

impl Parser {
    fn run(mut self) -> ParseResult {
        let mut root_children = Vec::new();

        loop {
            let before = self.pos;
            self.skip_trivia();
            for index in before..self.pos {
                root_children.push(Element::Token(TokenId(index as u32)));
            }

            if self.at_eof() {
                break;
            }

            if self.at(|kind| matches!(kind, TokenKind::Fun)) {
                if let Some(node) = self.parse_fun() {
                    root_children.push(Element::Node(node));
                } else {
                    self.pos += 1;
                }
            } else {
                self.error("E-PARSE-UNEXPECTED-TOP-LEVEL", "顶层只允许声明");
                root_children.push(Element::Token(TokenId(self.pos as u32)));
                self.pos += 1;
            }
        }

        let root_span = Span::new(
            self.file,
            0,
            self.tokens.last().map(|token| token.span.end).unwrap_or(0),
        );
        let root = self.add_node(SyntaxKind::Root, root_span, root_children);

        ParseResult {
            tokens: self.tokens,
            nodes: self.nodes,
            root,
            ast: self.ast,
            diags: self.diags,
        }
    }

    fn parse_fun(&mut self) -> Option<NodeId> {
        let start = self.pos;
        if !self.eat(|kind| matches!(kind, TokenKind::Fun)) {
            self.error("E-PARSE-EXPECTED-FUN", "期望 `fun`");
            return None;
        }

        let (name, _, _) = self.parse_ident()?;
        let params = self.parse_params()?;

        if !self.expect(
            |kind| matches!(kind, TokenKind::Colon),
            "E-PARSE-EXPECTED-COLON",
            "期望 `:`",
        ) {
            return None;
        }
        let ret = self.parse_type()?;

        let body = if self.eat(|kind| matches!(kind, TokenKind::Eq))
            || self.at(|kind| matches!(kind, TokenKind::LBrace))
        {
            self.parse_expr()?
        } else {
            self.error("E-PARSE-EXPECTED-BODY", "期望 `=` 或函数体");
            return None;
        };

        let end = body.end.max(self.pos);
        let span = self.span_range(start, end);
        let children = self.build_fun_children(start, end, &body);
        let node = self.add_node(SyntaxKind::FunDecl, span, children);

        self.ast.funs.push(FunAst {
            name,
            params,
            ret,
            body: body.ast,
            span,
        });

        Some(node)
    }

    fn parse_params(&mut self) -> Option<Vec<ParamAst>> {
        if !self.expect(
            |kind| matches!(kind, TokenKind::LParen),
            "E-PARSE-EXPECTED-LPAREN",
            "期望 `(`",
        ) {
            return None;
        }

        let mut params = Vec::new();
        if !self.at(|kind| matches!(kind, TokenKind::RParen)) {
            loop {
                let (name, _, _) = self.parse_ident()?;
                if !self.expect(
                    |kind| matches!(kind, TokenKind::Colon),
                    "E-PARSE-EXPECTED-COLON",
                    "形参后期望 `:`",
                ) {
                    return None;
                }
                let ty = self.parse_type()?;
                params.push(ParamAst { name, ty });
                if !self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                    break;
                }
            }
        }

        if !self.expect(
            |kind| matches!(kind, TokenKind::RParen),
            "E-PARSE-EXPECTED-RPAREN",
            "期望 `)`",
        ) {
            return None;
        }

        Some(params)
    }

    fn parse_type(&mut self) -> Option<TypeAst> {
        self.skip_trivia();
        let token = self.tokens.get(self.pos)?.clone();
        let (name, span) = match token.kind {
            TokenKind::Ident(name) => (name, token.span),
            TokenKind::Null => ("Null".to_string(), token.span),
            _ => {
                self.diags.push(
                    Diagnostic::error("E-PARSE-EXPECTED-TYPE", "期望类型").with_span(token.span),
                );
                return None;
            }
        };
        self.pos += 1;

        if name == "IO" && self.eat(|kind| matches!(kind, TokenKind::LBracket)) {
            let inner = self.parse_type()?;
            if !self.expect(
                |kind| matches!(kind, TokenKind::RBracket),
                "E-PARSE-EXPECTED-RBRACKET",
                "期望 `]`",
            ) {
                return None;
            }
            let end_span = self.tokens[self.pos.saturating_sub(1)].span;
            return Some(TypeAst {
                kind: TypeKindAst::Io(Box::new(inner)),
                span: span.merge(end_span),
            });
        }

        if let Some(prim) = primitive(&name) {
            return Some(TypeAst {
                kind: TypeKindAst::Prim(prim),
                span,
            });
        }

        let mut args = Vec::new();
        if self.eat(|kind| matches!(kind, TokenKind::LBracket)) {
            loop {
                args.push(self.parse_type()?);
                if !self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                    break;
                }
            }
            if !self.expect(
                |kind| matches!(kind, TokenKind::RBracket),
                "E-PARSE-EXPECTED-RBRACKET",
                "期望 `]`",
            ) {
                return None;
            }
        }

        let end_span = self.tokens[self.pos.saturating_sub(1)].span;
        Some(TypeAst {
            kind: TypeKindAst::Named(name, args),
            span: span.merge(end_span),
        })
    }

    fn parse_expr(&mut self) -> Option<ExprNode> {
        self.parse_binary(0)
    }

    fn parse_binary(&mut self, min_precedence: u8) -> Option<ExprNode> {
        let mut lhs = self.parse_primary()?;

        loop {
            let Some((op, precedence)) = self.peek_binop() else {
                break;
            };
            if precedence < min_precedence {
                break;
            }

            self.pos += 1; // operator
            let rhs = self.parse_binary(precedence + 1)?;

            let start = lhs.start;
            let end = rhs.end;
            let span = lhs.ast.span.merge(rhs.ast.span);
            let node = self.add_expr_node(start, end, SyntaxKind::Expr);
            let lhs_ast = lhs.ast;
            let rhs_ast = rhs.ast;

            lhs = ExprNode {
                ast: ExprAst {
                    kind: ExprKindAst::BinOp {
                        op,
                        lhs: Box::new(lhs_ast),
                        rhs: Box::new(rhs_ast),
                    },
                    span,
                },
                node,
                start,
                end,
            };
        }

        Some(lhs)
    }

    fn parse_primary(&mut self) -> Option<ExprNode> {
        self.skip_trivia();
        let start = self.pos;
        let token = self.tokens.get(start)?.clone();

        match token.kind {
            TokenKind::Str(value) => {
                self.pos += 1;
                let span = token.span;
                let node = self.add_expr_node(start, self.pos, SyntaxKind::StrLit);
                Some(ExprNode {
                    ast: ExprAst {
                        kind: ExprKindAst::Str(value),
                        span,
                    },
                    node,
                    start,
                    end: self.pos,
                })
            }
            TokenKind::Nat(value) => {
                self.pos += 1;
                let span = token.span;
                let node = self.add_expr_node(start, self.pos, SyntaxKind::NatLit);
                Some(ExprNode {
                    ast: ExprAst {
                        kind: ExprKindAst::Nat(value),
                        span,
                    },
                    node,
                    start,
                    end: self.pos,
                })
            }
            TokenKind::True | TokenKind::False => {
                let value = matches!(token.kind, TokenKind::True);
                self.pos += 1;
                let span = token.span;
                let node = self.add_expr_node(start, self.pos, SyntaxKind::Expr);
                Some(ExprNode {
                    ast: ExprAst {
                        kind: ExprKindAst::Bool(value),
                        span,
                    },
                    node,
                    start,
                    end: self.pos,
                })
            }
            TokenKind::Ident(name) => {
                self.pos += 1;
                if self.eat(|kind| matches!(kind, TokenKind::LParen)) {
                    let mut args = Vec::new();
                    if !self.at(|kind| matches!(kind, TokenKind::RParen)) {
                        loop {
                            args.push(self.parse_expr()?.ast);
                            if !self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                                break;
                            }
                        }
                    }
                    if !self.expect(
                        |kind| matches!(kind, TokenKind::RParen),
                        "E-PARSE-EXPECTED-RPAREN",
                        "实参表后期望 `)`",
                    ) {
                        return None;
                    }
                    let end = self.pos;
                    let span = self.span_range(start, end);
                    let node = self.add_expr_node(start, end, SyntaxKind::CallExpr);
                    Some(ExprNode {
                        ast: ExprAst {
                            kind: ExprKindAst::Call { callee: name, args },
                            span,
                        },
                        node,
                        start,
                        end,
                    })
                } else {
                    let end = self.pos;
                    let node = self.add_expr_node(start, end, SyntaxKind::Expr);
                    Some(ExprNode {
                        ast: ExprAst {
                            kind: ExprKindAst::Var(name),
                            span: token.span,
                        },
                        node,
                        start,
                        end,
                    })
                }
            }
            TokenKind::If => self.parse_if(),
            TokenKind::LBrace => self.parse_block(),
            TokenKind::LParen => {
                self.pos += 1;
                let inner = self.parse_expr()?;
                if !self.expect(
                    |kind| matches!(kind, TokenKind::RParen),
                    "E-PARSE-EXPECTED-RPAREN",
                    "期望 `)`",
                ) {
                    return None;
                }
                let end = self.pos;
                let span = self.span_range(start, end);
                let node = self.add_expr_node(start, end, SyntaxKind::Expr);
                let inner_ast = inner.ast;
                Some(ExprNode {
                    ast: ExprAst {
                        kind: inner_ast.kind,
                        span,
                    },
                    node,
                    start,
                    end,
                })
            }
            _ => {
                self.diags.push(
                    Diagnostic::error("E-PARSE-EXPECTED-EXPR", "期望表达式").with_span(token.span),
                );
                None
            }
        }
    }

    fn parse_if(&mut self) -> Option<ExprNode> {
        let start = self.pos;
        self.pos += 1; // `if`

        if !self.expect(
            |kind| matches!(kind, TokenKind::LParen),
            "E-PARSE-EXPECTED-LPAREN",
            "`if` 后期望 `(`",
        ) {
            return None;
        }
        let cond = self.parse_expr()?;
        if !self.expect(
            |kind| matches!(kind, TokenKind::RParen),
            "E-PARSE-EXPECTED-RPAREN",
            "`if` 条件后期望 `)`",
        ) {
            return None;
        }
        let then_branch = self.parse_expr()?;
        let else_branch = if self.eat(|kind| matches!(kind, TokenKind::Else)) {
            Some(Box::new(self.parse_expr()?.ast))
        } else {
            None
        };

        let end = self.pos;
        let span = self.span_range(start, end);
        let node = self.add_expr_node(start, end, SyntaxKind::Expr);
        Some(ExprNode {
            ast: ExprAst {
                kind: ExprKindAst::If {
                    cond: Box::new(cond.ast),
                    then_branch: Box::new(then_branch.ast),
                    else_branch,
                },
                span,
            },
            node,
            start,
            end,
        })
    }

    fn parse_block(&mut self) -> Option<ExprNode> {
        let start = self.pos;
        self.pos += 1; // `{`

        let inner = self.parse_expr()?;
        if !self.expect(
            |kind| matches!(kind, TokenKind::RBrace),
            "E-PARSE-EXPECTED-RBRACE",
            "块后期望 `}`",
        ) {
            return None;
        }

        let end = self.pos;
        let span = self.span_range(start, end);
        let node = self.add_expr_node(start, end, SyntaxKind::Expr);
        Some(ExprNode {
            ast: ExprAst {
                kind: ExprKindAst::Block(Box::new(inner.ast)),
                span,
            },
            node,
            start,
            end,
        })
    }

    fn peek_binop(&mut self) -> Option<(BinOp, u8)> {
        self.skip_trivia();
        let kind = &self.tokens.get(self.pos)?.kind;
        Some(match kind {
            TokenKind::Star => (BinOp::Mul, 6),
            TokenKind::Slash => (BinOp::Div, 6),
            TokenKind::Plus => (BinOp::Add, 5),
            TokenKind::Minus => (BinOp::Sub, 5),
            TokenKind::Lt => (BinOp::Lt, 4),
            TokenKind::Le => (BinOp::Le, 4),
            TokenKind::Gt => (BinOp::Gt, 4),
            TokenKind::Ge => (BinOp::Ge, 4),
            TokenKind::EqEq => (BinOp::Eq, 3),
            TokenKind::NotEq => (BinOp::Ne, 3),
            TokenKind::AmpAmp => (BinOp::And, 2),
            TokenKind::PipePipe => (BinOp::Or, 1),
            _ => return None,
        })
    }

    fn add_expr_node(&mut self, start: usize, end: usize, kind: SyntaxKind) -> NodeId {
        let span = self.span_range(start, end);
        let children = (start..end)
            .map(|index| Element::Token(TokenId(index as u32)))
            .collect();
        self.add_node(kind, span, children)
    }

    fn build_fun_children(&self, start: usize, end: usize, body: &ExprNode) -> Vec<Element> {
        let mut children = Vec::new();
        let mut index = start;
        while index < end {
            if index == body.start {
                children.push(Element::Node(body.node));
                index = body.end.max(index + 1);
            } else {
                children.push(Element::Token(TokenId(index as u32)));
                index += 1;
            }
        }
        children
    }

    fn add_node(&mut self, kind: SyntaxKind, span: Span, children: Vec<Element>) -> NodeId {
        let id = NodeId(self.nodes.len() as u32);
        self.nodes.push(CstNode {
            kind,
            span,
            children,
        });
        id
    }

    fn span_range(&self, start: usize, end: usize) -> Span {
        if end <= start {
            return Span::new(self.file, 0, 0);
        }
        self.tokens[start].span.merge(self.tokens[end - 1].span)
    }

    fn parse_ident(&mut self) -> Option<(String, usize, Span)> {
        self.skip_trivia();
        let token = self.tokens.get(self.pos)?.clone();
        match token.kind {
            TokenKind::Ident(name) => {
                let index = self.pos;
                self.pos += 1;
                Some((name, index, token.span))
            }
            _ => {
                self.diags.push(
                    Diagnostic::error("E-PARSE-EXPECTED-IDENT", "期望标识符").with_span(token.span),
                );
                None
            }
        }
    }

    fn skip_trivia(&mut self) {
        while let Some(token) = self.tokens.get(self.pos) {
            if Syntax::is_trivia(token) {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn at(&mut self, pred: impl Fn(&TokenKind) -> bool) -> bool {
        self.skip_trivia();
        self.tokens
            .get(self.pos)
            .map(|token| pred(&token.kind))
            .unwrap_or(false)
    }

    fn eat(&mut self, pred: impl Fn(&TokenKind) -> bool) -> bool {
        if self.at(pred) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn at_eof(&self) -> bool {
        matches!(
            self.tokens.get(self.pos).map(|token| &token.kind),
            Some(TokenKind::Eof)
        )
    }

    fn expect(&mut self, pred: impl Fn(&TokenKind) -> bool, code: &str, message: &str) -> bool {
        if self.eat(pred) {
            true
        } else {
            self.error(code, message);
            false
        }
    }

    fn error(&mut self, code: &str, message: &str) {
        self.skip_trivia();
        let span = self
            .tokens
            .get(self.pos)
            .map(|token| token.span)
            .unwrap_or_else(|| Span::new(self.file, 0, 0));
        self.diags
            .push(Diagnostic::error(code, message).with_span(span));
    }
}

fn primitive(name: &str) -> Option<Prim> {
    Some(match name {
        "Nat" => Prim::Nat,
        "Int" => Prim::Int,
        "Rat" => Prim::Rat,
        "Str" => Prim::Str,
        "Bool" => Prim::Bool,
        "Null" => Prim::Null,
        _ => return None,
    })
}

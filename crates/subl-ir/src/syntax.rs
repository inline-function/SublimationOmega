use serde::{Deserialize, Serialize};

use crate::{NodeId, Sources, Span, TokenId};

/// Lexical token kinds. Trivia (whitespace, newlines, comments) is kept so the
/// concrete syntax tree stays lossless.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Ident(String),
    Str(String),
    Nat(u64),
    /// Rational literal kept as source text until the numeric layer is built.
    Rat(String),

    Fun,
    Struct,
    Type,
    Trait,
    Axiom,
    Theorem,
    Def,
    Defset,
    In,
    Opaque,
    Root,
    Impure,
    /// `@diverges`: the function may not terminate (effects/loops in `IO`).
    Diverges,
    Mut,
    Var,
    If,
    Else,
    When,
    Is,
    Do,
    With,
    Apply,
    Run,
    Return,
    By,
    True,
    False,
    Null,

    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Colon,
    ColonColon,
    ColonGreater,
    Eq,
    Arrow,
    FatArrow,
    Comma,
    Dot,
    DotDot,
    Hash,
    At,
    Dollar,
    DollarIndex(u32),
    Semi,
    Underscore,

    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    EqEq,
    NotEq,
    Lt,
    Gt,
    Le,
    Ge,
    AmpAmp,
    PipePipe,
    Bang,
    Pipe,

    Forall,
    Exists,
    And,
    Or,
    Implies,
    Iff,
    Not,
    Because,
    Therefore,
    Top,
    Bottom,

    /// User-defined infix proposition symbol, e.g. `∈`. Only meaningful in
    /// proposition position; there is no operator overloading for values.
    Op(String),

    Newline,
    Whitespace,
    Comment,

    Eof,
    Error(String),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

/// Kinds of nodes in the lossless concrete syntax tree.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyntaxKind {
    Root,
    FunDecl,
    StructDecl,
    UnionDecl,
    AliasDecl,
    TraitDecl,
    AxiomDecl,
    ParamList,
    TypeRef,
    Expr,
    CallExpr,
    WhenExpr,
    StrLit,
    NatLit,
    Error,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Element {
    Node(NodeId),
    Token(TokenId),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct CstNode {
    pub kind: SyntaxKind,
    pub span: Span,
    pub children: Vec<Element>,
}

/// Arena-backed lossless CST. HIR nodes refer back into this tree by `NodeId`
/// so the two layers never duplicate source text.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Syntax {
    pub nodes: Vec<CstNode>,
    pub tokens: Vec<Token>,
    pub root: NodeId,
}

impl Syntax {
    pub fn empty(span: Span) -> Self {
        Syntax {
            nodes: vec![CstNode {
                kind: SyntaxKind::Root,
                span,
                children: Vec::new(),
            }],
            tokens: Vec::new(),
            root: NodeId(0),
        }
    }

    pub fn add_token(&mut self, kind: TokenKind, span: Span) -> TokenId {
        let id = TokenId(self.tokens.len() as u32);
        self.tokens.push(Token { kind, span });
        id
    }

    pub fn add_node(&mut self, kind: SyntaxKind, span: Span, children: Vec<Element>) -> NodeId {
        let id = NodeId(self.nodes.len() as u32);
        self.nodes.push(CstNode {
            kind,
            span,
            children,
        });
        id
    }

    pub fn node(&self, id: NodeId) -> &CstNode {
        &self.nodes[id.index()]
    }

    pub fn token(&self, id: TokenId) -> &Token {
        &self.tokens[id.index()]
    }

    pub fn is_trivia(token: &Token) -> bool {
        matches!(
            token.kind,
            TokenKind::Whitespace | TokenKind::Newline | TokenKind::Comment
        )
    }

    /// Reconstruct the original source text from the CST. Used by the lossless
    /// roundtrip test; deliberately does not consult the AST.
    pub fn pprint(&self, sources: &Sources) -> String {
        let mut out = String::new();
        self.pprint_element(Element::Node(self.root), sources, &mut out, 0);
        out
    }

    fn pprint_element(&self, element: Element, sources: &Sources, out: &mut String, depth: usize) {
        if depth > 512 {
            return;
        }
        match element {
            Element::Token(id) => {
                let token = self.token(id);
                if let Some(file) = sources.try_get(token.span.file) {
                    if let Some(text) = file
                        .text
                        .get(token.span.start as usize..token.span.end as usize)
                    {
                        out.push_str(text);
                    }
                }
            }
            Element::Node(id) => {
                for child in &self.node(id).children {
                    self.pprint_element(*child, sources, out, depth + 1);
                }
            }
        }
    }
}

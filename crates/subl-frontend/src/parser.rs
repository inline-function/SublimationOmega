use subl_ir::{
    BinOp, CstNode, Diagnostic, Element, FileId, Kind, NodeId, Prim, RelOp, Span, SyntaxKind,
    Token, TokenId, TokenKind,
};

/// Frontend AST. Declarations are kept separately; resolution happens in
/// `lower`, where names, struct fields and union members are known.
#[derive(Default)]
pub struct Ast {
    pub funs: Vec<FunAst>,
    pub structs: Vec<StructAst>,
    pub unions: Vec<UnionAst>,
    pub aliases: Vec<AliasAst>,
    pub traits: Vec<TraitAst>,
    pub axioms: Vec<AxiomAst>,
    pub defs: Vec<DefAst>,
    pub set_defs: Vec<SetDefAst>,
}

/// `defset f(a: T, ...) = { x ∈ set | P(x) }` defines a set by its
/// membership characterization.
pub struct SetDefAst {
    pub module: String,
    pub name: String,
    pub params: Vec<ParamAst>,
    pub elem: String,
    pub set: ExprAst,
    pub body: PropAst,
    pub span: Span,
}

/// `def p(a: T, b: U) = <prop>` declares an opaque proposition abbreviation.
pub struct DefAst {
    pub module: String,
    pub name: String,
    pub params: Vec<ParamAst>,
    /// `None` declares an atomic (uninterpreted) proposition.
    pub body: Option<PropAst>,
    pub span: Span,
}

pub struct AxiomAst {
    pub module: String,
    pub prop: PropAst,
    pub span: Span,
}

pub struct StructAst {
    pub module: String,
    pub name: String,
    pub type_params: Vec<TypeParamAst>,
    pub fields: Vec<FieldAst>,
    pub pre: Option<PropAst>,
    /// `@opaque type T`: an abstract carrier with no constructors and no
    /// elimination. It is stored as a field-less struct so type resolution and
    /// the type table can treat it uniformly, but the lowerer rejects
    /// constructor calls, patterns and case splits on it.
    pub opaque: bool,
    pub span: Span,
}

pub struct FieldAst {
    pub name: String,
    pub ty: TypeAst,
}

pub struct UnionAst {
    pub module: String,
    pub name: String,
    pub type_params: Vec<TypeParamAst>,
    /// Member constructor types, e.g. `Some[T]`.
    pub members: Vec<TypeAst>,
    pub span: Span,
}

pub struct AliasAst {
    pub module: String,
    pub name: String,
    pub type_params: Vec<TypeParamAst>,
    pub target: TypeAst,
    pub span: Span,
}

pub struct TraitAst {
    pub module: String,
    pub name: String,
    pub type_params: Vec<TypeParamAst>,
    pub parents: Vec<TypeAst>,
    pub members: Vec<FunSigAst>,
    pub span: Span,
}

pub struct FunSigAst {
    pub name: String,
    pub type_params: Vec<TypeParamAst>,
    pub params: Vec<ParamAst>,
    pub ret: TypeAst,
    pub pre: Option<PropAst>,
    pub post: Option<PropAst>,
    pub span: Span,
}

#[derive(Clone)]
pub struct FunAst {
    pub module: String,
    pub is_root: bool,
    pub is_theorem: bool,
    pub is_opaque: bool,
    /// `@diverges`: may not terminate (loops/effects live in `IO`).
    pub is_diverges: bool,
    /// Set when statement-level recovery skipped part of this function's body.
    pub has_errors: bool,
    pub type_params: Vec<TypeParamAst>,
    /// Extension receivers (`fun A, B.f()`): the first dispatches; the rest
    /// are context receivers bound in the body as `self2`, `self3`, ...
    pub receiver: Vec<TypeAst>,
    pub name: String,
    pub params: Vec<ParamAst>,
    pub ret: TypeAst,
    pub pre: Option<PropAst>,
    pub post: Option<PropAst>,
    pub body: ExprAst,
    pub span: Span,
}

#[derive(Clone)]
pub struct TypeParamAst {
    pub name: String,
    pub kind: Kind,
    pub constraint: Option<ConstraintAst>,
}

#[derive(Clone)]
pub struct ConstraintAst {
    pub name: String,
    pub args: Vec<TypeAst>,
}

#[derive(Clone)]
pub struct ParamAst {
    pub name: String,
    pub ty: TypeAst,
    /// Lambda parameters may omit `: T` and be inferred from the expected type.
    pub inferred: bool,
}

/// A binding pattern used by `var`, lambda parameters, tuple patterns and
/// `is` destructuring. A component may carry an explicit type.
#[derive(Clone)]
pub enum BindPatternAst {
    Name {
        name: String,
        ty: Option<TypeAst>,
    },
    Tuple {
        parts: Vec<BindPatternAst>,
        ty: Option<TypeAst>,
    },
}

#[derive(Clone)]
pub enum IsTargetAst {
    Named {
        name: String,
        parts: Vec<BindPatternAst>,
    },
    Tuple(Vec<BindPatternAst>),
    Bool(bool),
}

#[derive(Clone)]
pub struct TypeAst {
    pub kind: TypeKindAst,
    pub span: Span,
}

#[derive(Clone)]
pub enum TypeKindAst {
    Prim(Prim),
    Io(Box<TypeAst>),
    Named(String, Vec<TypeAst>),
    Tuple(Vec<TypeAst>),
    /// `A | B` union spelled in type position (SINGLE-EXPR D-S10).
    /// Declaration RHSs (`type X = A | B`) keep their dedicated parse path.
    Union(Vec<TypeAst>),
    Fun {
        params: Vec<TypeAst>,
        ret: Box<TypeAst>,
        pre: Option<Box<PropAst>>,
        post: Option<Box<PropAst>>,
    },
    Forall {
        params: Vec<TypeParamAst>,
        body: Box<TypeAst>,
    },
}

#[derive(Clone)]
pub enum PropAst {
    Atom(String),
    True,
    False,
    Rel {
        op: RelOp,
        lhs: ExprAst,
        rhs: ExprAst,
    },
    /// `x ∈ a`: membership, lowered by the container's type (Set → myMem,
    /// List → listMem). Both operands are terms.
    In {
        elem: ExprAst,
        set: ExprAst,
    },
    TypeOf {
        expr: ExprAst,
        ty: TypeAst,
    },
    HasCode {
        expr: ExprAst,
        ty: TypeAst,
    },
    Custom {
        name: String,
        args: Vec<ExprAst>,
    },
    And(Box<PropAst>, Box<PropAst>),
    Or(Box<PropAst>, Box<PropAst>),
    Implies(Box<PropAst>, Box<PropAst>),
    Iff(Box<PropAst>, Box<PropAst>),
    Not(Box<PropAst>),
    Forall {
        name: String,
        body: Box<PropAst>,
    },
    Exists {
        name: String,
        body: Box<PropAst>,
    },
    /// `∃! x. P(x)` — unique existence.
    ExistsUnique {
        name: String,
        body: Box<PropAst>,
    },
    ForallProp {
        name: String,
        body: Box<PropAst>,
    },
    ExistsProp {
        name: String,
        body: Box<PropAst>,
    },
}

#[derive(Clone)]
pub struct ExprAst {
    pub kind: ExprKindAst,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    /// Unary minus: `-x`.
    Neg,
    /// Logical negation: `!p`.
    Not,
}

#[derive(Clone)]
pub enum ExprKindAst {
    Str(String),
    Nat(u64),
    Rat(String),
    Bool(bool),
    Wildcard,
    Null,
    Dollar,
    ParamRef(u32),
    Var(String),
    Tuple(Vec<ExprAst>),
    Range {
        start: Box<ExprAst>,
        end: Box<ExprAst>,
    },
    Is {
        value: Box<ExprAst>,
        target: IsTargetAst,
    },
    Call {
        callee: String,
        type_args: Vec<TypeAst>,
        args: Vec<ExprAst>,
    },
    FunRef {
        callee: String,
        type_args: Vec<TypeAst>,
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
    Unary {
        op: UnOp,
        value: Box<ExprAst>,
    },
    Index {
        receiver: Box<ExprAst>,
        index: Box<ExprAst>,
    },
    Block(Vec<StmtAst>),
    When {
        scrutinee: Box<ExprAst>,
        arms: Vec<ArmAst>,
    },
    Field {
        receiver: Box<ExprAst>,
        name: String,
    },
    MethodCall {
        receiver: Box<ExprAst>,
        method: String,
        args: Vec<ExprAst>,
    },
    Lambda {
        type_params: Vec<TypeParamAst>,
        /// `None` is the implicit form `{ expr }`: zero parameters, or one
        /// implicit `$` when the expected type is a one-parameter function.
        params: Option<Vec<BindPatternAst>>,
        body: Box<ExprAst>,
    },
    With {
        receiver: Box<ExprAst>,
        body: Box<ExprAst>,
        returns_receiver: bool,
    },
    Do(Box<ExprAst>),
    /// Binding block (SINGLE-EXPR §4): `{ a = 1, b = 2 => body }`.
    /// Desugars in lowering to a sequence of `StmtAst::Var` bindings followed
    /// by the body expression.
    BindBlock {
        bindings: Vec<VarDeclAst>,
        body: Box<ExprAst>,
    },
    /// Proof block (SINGLE-EXPR §7.2): `{ p by { proof stmts } => body }`.
    /// The `by` block's statements are parsed as an ordinary block; lowering
    /// proves `p` inside it and then lowers `body` with `p` in scope.
    ByBlock {
        prop: Box<PropAst>,
        proof: Box<ExprAst>,
        body: Box<ExprAst>,
    },
    /// Existential elimination (SINGLE-EXPR §7.1):
    /// `{ ∃x, y . P(x, y) => Q }`. Replaces `obtain ... from ... proving ... with { ... }`.
    ExistsElim {
        names: Vec<String>,
        source: Box<PropAst>,
        target: Box<PropAst>,
    },
}

#[allow(clippy::large_enum_variant)]
#[derive(Clone)]
pub enum StmtAst {
    Var(VarDeclAst),
    Expr(ExprAst),
    Fun(FunAst),
    Axiom {
        prop: PropAst,
        span: Span,
    },
    Prove {
        form: Option<PropAst>,
        premises: Vec<PropAst>,
        conclusion: PropAst,
        span: Span,
    },
    Assert {
        conclusion: PropAst,
        span: Span,
    },
    IfProof {
        cond: PropAst,
        then_block: Vec<StmtAst>,
        else_block: Option<Vec<StmtAst>>,
        span: Span,
    },
    WhenProof {
        scrutinee: PropAst,
        arms: Vec<ProofArmAst>,
        span: Span,
    },
    Strategy {
        name: String,
        prop: PropAst,
        occurrence: Option<u32>,
        span: Span,
    },
    /// `∃ a = 1, b = 2 . P` is an existential witness proof statement.
    Witness {
        bindings: Vec<(String, ExprAst)>,
        body: PropAst,
        span: Span,
    },
    /// `obtain x from ∃y. (y:T) ∧ P(y) proving Q with { ... }`
    /// eliminates an existential: `x` is a fresh witness, `P(x)` is assumed,
    /// and the block must establish `Q`.
    Obtain {
        name: String,
        from: PropAst,
        target: PropAst,
        body: Vec<StmtAst>,
        span: Span,
    },
}

#[derive(Clone)]
pub struct ProofArmAst {
    pub condition: PropAst,
    pub body: Vec<StmtAst>,
    pub span: Span,
}

#[derive(Clone)]
pub struct VarDeclAst {
    pub name: String,
    /// Present for `var (a, b) = ...` destructuring.
    pub pattern: Option<BindPatternAst>,
    pub ty: Option<TypeAst>,
    /// `var x <- action` binds the result of an `IO` action.
    pub bind: bool,
    pub value: ExprAst,
    pub span: Span,
}

#[derive(Clone)]
pub struct ArmAst {
    pub pattern: PatternAst,
    pub guard: Option<ExprAst>,
    pub body: ExprAst,
    pub span: Span,
}

#[derive(Clone)]
pub enum PatternAst {
    Wild,
    Name(String),
    Is {
        name: String,
        bindings: Vec<BindPatternAst>,
    },
    IsTuple {
        parts: Vec<BindPatternAst>,
    },
    Nat(u64),
    Str(String),
    Bool(bool),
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
        nesting: 0,
        in_block: 0,
        script: false,
        recovered_errors: 0,
        hkt_reported: false,
        rankn_reported: false,
        stop_at_dot: false,
        prop_binders: Vec::new(),
    }
    .run()
}

/// Parse a `.subs` script: top-level declarations followed by top-level
/// statements, which are wrapped into a synthetic `main(): IO[Null]`.
pub fn parse_script(file: FileId, tokens: Vec<Token>, diags: Vec<Diagnostic>) -> ParseResult {
    Parser {
        file,
        tokens,
        pos: 0,
        nodes: Vec::new(),
        diags,
        ast: Ast::default(),
        nesting: 0,
        in_block: 0,
        script: true,
        recovered_errors: 0,
        hkt_reported: false,
        rankn_reported: false,
        stop_at_dot: false,
        prop_binders: Vec::new(),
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
    /// > 0 while parsing inside `(...)` or `[...]`: newlines are trivia there.
    nesting: usize,
    /// > 0 while parsing a statement list: newlines separate statements.
    in_block: usize,
    /// `.subs` scripts allow top-level statements, wrapped into `main`.
    script: bool,
    /// Number of `Error` recovery nodes created so far.
    recovered_errors: usize,
    hkt_reported: bool,
    rankn_reported: bool,
    /// While collecting `∃ a = e, ... . P`, a top-level `.` terminates the
    /// witness value instead of starting a field access.
    stop_at_dot: bool,
    /// Proposition parameters currently in scope, from `∀@P` / `∃@P`.
    prop_binders: Vec<String>,
}

fn declaration_start(kind: &TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Fun
            | TokenKind::At
            | TokenKind::Struct
            | TokenKind::Type
            | TokenKind::Trait
            | TokenKind::Axiom
    )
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

            let decl_start = self.pos;

            if self.at(|kind| matches!(kind, TokenKind::Axiom)) {
                let start = self.pos;
                self.pos += 1;
                if let Some(prop) = self.parse_prop() {
                    let end = self.pos;
                    let span = self.span_range(start, end);
                    let node =
                        self.add_node(SyntaxKind::AxiomDecl, span, self.raw_children(start, end));
                    self.ast.axioms.push(AxiomAst {
                        module: String::new(),
                        prop,
                        span,
                    });
                    root_children.push(Element::Node(node));
                } else {
                    self.recover_error_node(decl_start, &mut root_children);
                }
                continue;
            }

            if self.script
                && !self.at(|kind| {
                    matches!(
                        kind,
                        TokenKind::Fun
                            | TokenKind::At
                            | TokenKind::Struct
                            | TokenKind::Type
                            | TokenKind::Trait
                    )
                })
            {
                let start = self.pos;
                let mut errors = Vec::new();
                let Some(stmts) =
                    self.in_block_scope(|parser| parser.parse_statements(&mut errors))
                else {
                    self.recover_error_node(decl_start, &mut root_children);
                    continue;
                };
                if !self.at_eof() {
                    self.error("E-PARSE-UNEXPECTED-TOP-LEVEL", "脚本语句后有多余内容");
                    self.pos += 1;
                }
                let end = self.pos;
                let span = self.span_range(start, end);
                let node = self.add_node(
                    SyntaxKind::FunDecl,
                    span,
                    self.children_with_errors(start, end, &errors),
                );
                root_children.push(Element::Node(node));

                let null_ty = TypeAst {
                    kind: TypeKindAst::Prim(Prim::Null),
                    span,
                };
                let ret = TypeAst {
                    kind: TypeKindAst::Io(Box::new(null_ty)),
                    span,
                };
                self.ast.funs.push(FunAst {
                    module: String::new(),
                    is_root: false,
                    is_theorem: false,
                    is_opaque: false,
                    is_diverges: false,
                    has_errors: !errors.is_empty(),
                    type_params: Vec::new(),
                    receiver: Vec::new(),
                    name: "main".to_string(),
                    params: Vec::new(),
                    ret,
                    pre: None,
                    post: None,
                    body: ExprAst {
                        kind: ExprKindAst::Do(Box::new(ExprAst {
                            kind: ExprKindAst::Block(stmts),
                            span,
                        })),
                        span,
                    },
                    span,
                });
                continue;
            }

            let node = if self.at(|kind| matches!(kind, TokenKind::Fun)) {
                self.parse_fun_decl(false, false, false, false)
                    .map(|(node, fun)| {
                        self.ast.funs.push(fun);
                        node
                    })
            } else if self.at(|kind| matches!(kind, TokenKind::At)) {
                self.pos += 1;
                if self.eat(|kind| matches!(kind, TokenKind::Root)) {
                    self.parse_fun_decl(true, false, false, false)
                        .map(|(node, fun)| {
                            self.ast.funs.push(fun);
                            node
                        })
                } else if self.eat(|kind| matches!(kind, TokenKind::Theorem)) {
                    self.parse_fun_decl(false, true, false, false)
                        .map(|(node, fun)| {
                            self.ast.funs.push(fun);
                            node
                        })
                } else if self.eat(|kind| matches!(kind, TokenKind::Opaque)) {
                    if self.at(|kind| matches!(kind, TokenKind::Type)) {
                        self.parse_opaque_type()
                    } else {
                        self.parse_fun_decl(false, false, true, false)
                            .map(|(node, fun)| {
                                self.ast.funs.push(fun);
                                node
                            })
                    }
                } else if self.eat(|kind| matches!(kind, TokenKind::Diverges)) {
                    self.parse_fun_decl(false, false, false, true)
                        .map(|(node, fun)| {
                            self.ast.funs.push(fun);
                            node
                        })
                } else {
                    self.error(
                        "E-PARSE-EXPECTED-ROOT",
                        "`@` 后只支持 `root`、`theorem`、`opaque` 或 `diverges`",
                    );
                    None
                }
            } else if self.eat(|kind| matches!(kind, TokenKind::Def)) {
                self.parse_def()
            } else if self.eat(|kind| matches!(kind, TokenKind::Defset)) {
                self.parse_set_def()
            } else if self.at(|kind| matches!(kind, TokenKind::Struct)) {
                self.parse_struct()
            } else if self.at(|kind| matches!(kind, TokenKind::Type)) {
                self.parse_union()
            } else if self.at(|kind| matches!(kind, TokenKind::Trait)) {
                self.parse_trait()
            } else {
                self.error("E-PARSE-UNEXPECTED-TOP-LEVEL", "顶层只允许声明");
                None
            };

            match node {
                Some(node) => root_children.push(Element::Node(node)),
                None => self.recover_error_node(decl_start, &mut root_children),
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

    // ── declarations ─────────────────────────────────────────────

    fn parse_struct(&mut self) -> Option<NodeId> {
        let start = self.pos;
        self.pos += 1; // `struct`

        let (name, _, _) = self.parse_decl_name()?;
        let type_params = if self.eat(|kind| matches!(kind, TokenKind::LBracket)) {
            self.in_nesting(|parser| parser.parse_type_params())?
        } else {
            Vec::new()
        };

        let fields = if self.eat(|kind| matches!(kind, TokenKind::LParen)) {
            self.in_nesting(|parser| parser.parse_fields())?
        } else {
            Vec::new()
        };

        let pre = if self.eat(|kind| matches!(kind, TokenKind::Lt)) {
            let prop = self.parse_prop()?;
            if !self.expect(
                |kind| matches!(kind, TokenKind::Gt),
                "E-PARSE-EXPECTED-GT",
                "结构体上文后期望 `>`",
            ) {
                return None;
            }
            Some(prop)
        } else {
            None
        };

        let end = self.pos;
        let span = self.span_range(start, end);
        let node = self.add_node(SyntaxKind::StructDecl, span, self.raw_children(start, end));
        self.ast.structs.push(StructAst {
            module: String::new(),
            name,
            type_params,
            fields,
            pre,
            opaque: false,
            span,
        });
        Some(node)
    }

    /// `@opaque type Name[T]`: an abstract carrier. No fields, no `=`, no
    /// constructors; the lowerer marks the type table entry as opaque.
    fn parse_opaque_type(&mut self) -> Option<NodeId> {
        let start = self.pos;
        self.pos += 1; // `type`

        let (name, _, _) = self.parse_decl_name()?;
        let type_params = if self.eat(|kind| matches!(kind, TokenKind::LBracket)) {
            self.in_nesting(|parser| parser.parse_type_params())?
        } else {
            Vec::new()
        };
        let end = self.pos;
        let span = self.span_range(start, end);
        let node = self.add_node(SyntaxKind::StructDecl, span, self.raw_children(start, end));
        self.ast.structs.push(StructAst {
            module: String::new(),
            name,
            type_params,
            fields: Vec::new(),
            pre: None,
            opaque: true,
            span,
        });
        Some(node)
    }

    fn parse_fields(&mut self) -> Option<Vec<FieldAst>> {
        let mut fields = Vec::new();
        if !self.at(|kind| matches!(kind, TokenKind::RParen)) {
            loop {
                let (name, _, _) = self.parse_ident()?;
                if !self.expect(
                    |kind| matches!(kind, TokenKind::Colon),
                    "E-PARSE-EXPECTED-COLON",
                    "字段后期望 `:`",
                ) {
                    return None;
                }
                let ty = self.parse_type()?;
                fields.push(FieldAst { name, ty });
                if !self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                    break;
                }
                if self.at(|kind| matches!(kind, TokenKind::RParen)) {
                    break;
                }
            }
        }
        if !self.expect(
            |kind| matches!(kind, TokenKind::RParen),
            "E-PARSE-EXPECTED-RPAREN",
            "字段表后期望 `)`",
        ) {
            return None;
        }
        Some(fields)
    }

    fn parse_union(&mut self) -> Option<NodeId> {
        let start = self.pos;
        self.pos += 1; // `type`

        let (name, _, _) = self.parse_decl_name()?;
        let type_params = if self.eat(|kind| matches!(kind, TokenKind::LBracket)) {
            self.in_nesting(|parser| parser.parse_type_params())?
        } else {
            Vec::new()
        };
        if !self.expect(
            |kind| matches!(kind, TokenKind::Eq),
            "E-PARSE-EXPECTED-EQ",
            "`type` 后期望 `=`",
        ) {
            return None;
        }

        // `type X = A | B` declares a union; `type X = T` declares an alias.
        // Members/target are parsed with `parse_type_atom` so that a `|` in
        // the member list is owned by this declaration parser, not consumed
        // as an inline `TypeKindAst::Union` type expression (which the
        // lowerer cannot register as a union definition).
        let first = self.parse_type_atom()?;
        let end;
        let span;
        if self.eat(|kind| matches!(kind, TokenKind::Pipe)) {
            let mut members = Vec::new();
            match &first.kind {
                TypeKindAst::Named(..) | TypeKindAst::Prim(..) => members.push(first),
                _ => self.error("E-UNION-MEMBER", "联合成员必须是可运行时判别的类型"),
            }
            loop {
                let member = self.parse_type_atom()?;
                match &member.kind {
                    TypeKindAst::Named(..) | TypeKindAst::Prim(..) => members.push(member),
                    _ => self.error("E-UNION-MEMBER", "联合成员必须是可运行时判别的类型"),
                }
                if !self.eat(|kind| matches!(kind, TokenKind::Pipe)) {
                    break;
                }
            }
            end = self.pos;
            span = self.span_range(start, end);
            let node = self.add_node(SyntaxKind::UnionDecl, span, self.raw_children(start, end));
            self.ast.unions.push(UnionAst {
                module: String::new(),
                name,
                type_params,
                members,
                span,
            });
            Some(node)
        } else {
            end = self.pos;
            span = self.span_range(start, end);
            let node = self.add_node(SyntaxKind::AliasDecl, span, self.raw_children(start, end));
            self.ast.aliases.push(AliasAst {
                module: String::new(),
                name,
                type_params,
                target: first,
                span,
            });
            Some(node)
        }
    }

    fn parse_trait(&mut self) -> Option<NodeId> {
        let start = self.pos;
        self.pos += 1; // `trait`

        let (name, _, _) = self.parse_ident()?;
        let type_params = if self.eat(|kind| matches!(kind, TokenKind::LBracket)) {
            self.in_nesting(|parser| parser.parse_type_params())?
        } else {
            Vec::new()
        };
        let mut parents = Vec::new();
        if self.eat(|kind| matches!(kind, TokenKind::Colon)) {
            loop {
                parents.push(self.parse_type()?);
                if !self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                    break;
                }
                if self.at(|kind| matches!(kind, TokenKind::LBrace)) {
                    break;
                }
            }
        }

        if !self.expect(
            |kind| matches!(kind, TokenKind::LBrace),
            "E-PARSE-EXPECTED-LBRACE",
            "`trait` 后期望 `{`",
        ) {
            return None;
        }
        let members = self.in_block_scope(|parser| parser.parse_trait_members())?;
        if !self.expect(
            |kind| matches!(kind, TokenKind::RBrace),
            "E-PARSE-EXPECTED-RBRACE",
            "`trait` 体后期望 `}`",
        ) {
            return None;
        }

        let end = self.pos;
        let span = self.span_range(start, end);
        let node = self.add_node(SyntaxKind::TraitDecl, span, self.raw_children(start, end));
        self.ast.traits.push(TraitAst {
            module: String::new(),
            name,
            type_params,
            parents,
            members,
            span,
        });
        Some(node)
    }

    fn parse_trait_members(&mut self) -> Option<Vec<FunSigAst>> {
        let mut members = Vec::new();
        loop {
            self.skip_trivia();
            if self.at_raw(|kind| matches!(kind, TokenKind::RBrace))
                || self.at_raw(|kind| matches!(kind, TokenKind::Eof))
            {
                break;
            }
            if self.eat_separator() {
                continue;
            }
            let member_start = self.pos;
            if !self.eat(|kind| matches!(kind, TokenKind::Fun)) {
                self.error("E-TRAIT-MEMBER", "trait 体内只允许 `fun` 成员");
                return None;
            }
            let (name, _, _) = self.parse_ident()?;
            let type_params = if self.eat(|kind| matches!(kind, TokenKind::LBracket)) {
                self.in_nesting(|parser| parser.parse_type_params())?
            } else {
                Vec::new()
            };
            let params = self.parse_params()?;
            let pre = if self.eat(|kind| matches!(kind, TokenKind::Lt)) {
                let prop = self.parse_prop()?;
                if !self.expect(
                    |kind| matches!(kind, TokenKind::Gt),
                    "E-PARSE-EXPECTED-GT",
                    "前件后期望 `>`",
                ) {
                    return None;
                }
                Some(prop)
            } else {
                None
            };
            if !self.expect(
                |kind| matches!(kind, TokenKind::Colon),
                "E-PARSE-EXPECTED-COLON",
                "trait 成员后期望 `:`",
            ) {
                return None;
            }
            let (ret, post) = if self.at(|kind| matches!(kind, TokenKind::Lt)) {
                let angle_span = self.tokens[self.pos].span;
                let post = self.parse_angle_prop()?;
                let ret = TypeAst {
                    kind: TypeKindAst::Prim(Prim::Null),
                    span: angle_span,
                };
                (ret, Some(post))
            } else {
                let ret = self.parse_type()?;
                let post = if self.at(|kind| matches!(kind, TokenKind::Lt)) {
                    Some(self.parse_angle_prop()?)
                } else {
                    None
                };
                (ret, post)
            };
            let span = self.span_range(member_start, self.pos);
            members.push(FunSigAst {
                name,
                type_params,
                params,
                ret,
                pre,
                post,
                span,
            });

            self.skip_trivia();
            if self.at_raw(|kind| matches!(kind, TokenKind::RBrace)) {
                break;
            }
            if !self.eat_separator() {
                self.error("E-PARSE-EXPECTED-SEPARATOR", "trait 成员之间需要换行或 `;`");
                if !self.at_raw(|kind| matches!(kind, TokenKind::RBrace)) {
                    self.pos += 1;
                }
            }
        }
        Some(members)
    }

    fn parse_fun_decl(
        &mut self,
        is_root: bool,
        is_theorem: bool,
        is_opaque: bool,
        is_diverges: bool,
    ) -> Option<(NodeId, FunAst)> {
        let start = self.pos;
        if !self.eat(|kind| matches!(kind, TokenKind::Fun)) {
            self.error("E-PARSE-EXPECTED-FUN", "期望 `fun`");
            return None;
        }

        let mut receiver = Vec::new();
        if self.is_receiver_ahead() {
            loop {
                receiver.push(self.parse_type_atom()?);
                if !self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                    break;
                }
            }
            if !self.expect(
                |kind| matches!(kind, TokenKind::Dot),
                "E-PARSE-EXPECTED-DOT",
                "接收者类型后期望 `.`",
            ) {
                return None;
            }
        }

        let (name, _, _) = self.parse_ident()?;
        let type_params = if self.eat(|kind| matches!(kind, TokenKind::LBracket)) {
            self.in_nesting(|parser| parser.parse_type_params())?
        } else {
            Vec::new()
        };

        let params = self.parse_params()?;

        let pre = if self.eat(|kind| matches!(kind, TokenKind::Lt)) {
            let prop = self.parse_prop()?;
            if !self.expect(
                |kind| matches!(kind, TokenKind::Gt),
                "E-PARSE-EXPECTED-GT",
                "前件后期望 `>`",
            ) {
                return None;
            }
            Some(prop)
        } else {
            None
        };

        if !self.expect(
            |kind| matches!(kind, TokenKind::Colon),
            "E-PARSE-EXPECTED-COLON",
            "期望 `:`",
        ) {
            return None;
        }
        let (ret, post) = if self.at(|kind| matches!(kind, TokenKind::Lt)) {
            let angle_span = self.tokens[self.pos].span;
            let post = self.parse_angle_prop()?;
            let ret = TypeAst {
                kind: TypeKindAst::Prim(Prim::Null),
                span: angle_span,
            };
            (ret, Some(post))
        } else {
            let ret = self.parse_type()?;
            let post = if self.at(|kind| matches!(kind, TokenKind::Lt)) {
                Some(self.parse_angle_prop()?)
            } else {
                None
            };
            (ret, post)
        };

        let errors_before_body = self.recovered_errors;
        let body_node = if is_root || is_opaque {
            None
        } else if self.eat(|kind| matches!(kind, TokenKind::Eq)) {
            Some(self.parse_expr()?)
        } else if self.at(|kind| matches!(kind, TokenKind::LBrace)) {
            Some(self.parse_block()?)
        } else {
            self.error("E-PARSE-EXPECTED-BODY", "期望 `=` 或函数体");
            return None;
        };
        let has_errors = self.recovered_errors > errors_before_body;

        let end = body_node
            .as_ref()
            .map(|node| node.end)
            .unwrap_or(self.pos)
            .max(self.pos);
        let span = self.span_range(start, end);
        let children = match &body_node {
            Some(node) => self.build_fun_children(start, end, node),
            None => self.raw_children(start, end),
        };
        let node = self.add_node(SyntaxKind::FunDecl, span, children);
        let body = match body_node {
            Some(node) => node.ast,
            None => ExprAst {
                kind: ExprKindAst::Null,
                span: self.span_range(start, end),
            },
        };

        Some((
            node,
            FunAst {
                module: String::new(),
                is_root,
                is_theorem,
                is_opaque,
                is_diverges,
                has_errors,
                type_params,
                receiver,
                name,
                params,
                ret,
                pre,
                post,
                body,
                span,
            },
        ))
    }

    fn is_receiver_ahead(&mut self) -> bool {
        self.skip_trivia();
        let mut index = self.pos;
        let skip_trivia = |mut index: usize, tokens: &[Token]| {
            while let Some(token) = tokens.get(index) {
                if matches!(
                    &token.kind,
                    TokenKind::Whitespace | TokenKind::Newline | TokenKind::Comment
                ) {
                    index += 1;
                } else {
                    break;
                }
            }
            index
        };
        // One or more `Ident [type args]` items separated by commas, then `.`.
        // `fun A, B.f(...)`: the final `.` decides (SINGLE-EXPR D-S12).
        loop {
            if !matches!(
                self.tokens.get(index).map(|token| &token.kind),
                Some(TokenKind::Ident(_))
            ) {
                return false;
            }
            index += 1;
            index = skip_trivia(index, &self.tokens);
            if matches!(
                self.tokens.get(index).map(|token| &token.kind),
                Some(TokenKind::LBracket)
            ) {
                let mut depth = 0usize;
                while let Some(token) = self.tokens.get(index) {
                    match token.kind {
                        TokenKind::LBracket => depth += 1,
                        TokenKind::RBracket => {
                            depth -= 1;
                            if depth == 0 {
                                index += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                    index += 1;
                }
                index = skip_trivia(index, &self.tokens);
            }
            match self.tokens.get(index).map(|token| &token.kind) {
                Some(TokenKind::Comma) => {
                    index += 1;
                    index = skip_trivia(index, &self.tokens);
                }
                Some(TokenKind::Dot) => return true,
                _ => return false,
            }
        }
    }

    fn parse_def(&mut self) -> Option<NodeId> {
        let start = self.pos;
        let (name, _, _) = self.parse_ident()?;
        let params = self.parse_params()?;
        let body = if self.eat(|kind| matches!(kind, TokenKind::Eq)) {
            Some(self.parse_prop()?)
        } else {
            None
        };
        let end = self.pos;
        let span = self.span_range(start, end);
        let node = self.add_node(SyntaxKind::AxiomDecl, span, self.raw_children(start, end));
        self.ast.defs.push(DefAst {
            module: String::new(),
            name,
            params,
            body,
            span,
        });
        Some(node)
    }

    fn parse_set_def(&mut self) -> Option<NodeId> {
        let start = self.pos;
        let (name, _, _) = self.parse_ident()?;
        let params = self.parse_params()?;
        if !self.expect(
            |kind| matches!(kind, TokenKind::Eq),
            "E-PARSE-EXPECTED-EQ",
            "期望 `=`",
        ) {
            return None;
        }
        if !self.expect(
            |kind| matches!(kind, TokenKind::LBrace),
            "E-PARSE-EXPECTED-LBRACE",
            "期望 `{`",
        ) {
            return None;
        }
        let (elem, _, _) = self.parse_ident()?;
        if !self.expect(
            |kind| matches!(kind, TokenKind::In),
            "E-PARSE-EXPECTED-IN",
            "期望 `∈`",
        ) {
            return None;
        }
        let set = self.parse_prop_expr()?;
        if !self.expect(
            |kind| matches!(kind, TokenKind::Pipe),
            "E-PARSE-EXPECTED-PIPE",
            "期望 `|`",
        ) {
            return None;
        }
        let body = self.parse_prop()?;
        if !self.expect(
            |kind| matches!(kind, TokenKind::RBrace),
            "E-PARSE-EXPECTED-RBRACE",
            "期望 `}`",
        ) {
            return None;
        }
        let end = self.pos;
        let span = self.span_range(start, end);
        let node = self.add_node(SyntaxKind::AxiomDecl, span, self.raw_children(start, end));
        self.ast.set_defs.push(SetDefAst {
            module: String::new(),
            name,
            params,
            elem,
            set,
            body,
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
        self.in_nesting(|parser| parser.parse_params_inner())
    }

    fn parse_params_inner(&mut self) -> Option<Vec<ParamAst>> {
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
                params.push(ParamAst {
                    name,
                    ty,
                    inferred: false,
                });
                if !self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                    break;
                }
                if self.at(|kind| matches!(kind, TokenKind::RParen)) {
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

    /// Top-level type entry: `funType { "|" funType }` (SINGLE-EXPR D-S10).
    /// Members are collected into one `TypeKindAst::Union`; a single member
    /// is returned unwrapped.
    fn parse_type(&mut self) -> Option<TypeAst> {
        let first = self.parse_type_atom()?;
        if !self.at(|kind| matches!(kind, TokenKind::Pipe)) {
            return Some(first);
        }
        let mut members = vec![first];
        while self.eat(|kind| matches!(kind, TokenKind::Pipe)) {
            members.push(self.parse_type_atom()?);
        }
        let span = members
            .first()
            .map(|first| first.span)
            .unwrap_or_else(|| self.span_range(self.pos, self.pos));
        let end = members.last().map(|last| last.span.end).unwrap_or(span.end);
        Some(TypeAst {
            kind: TypeKindAst::Union(members),
            span: Span::new(span.file, span.start, end),
        })
    }

    fn parse_type_atom(&mut self) -> Option<TypeAst> {
        self.skip_trivia();
        let token = self.tokens.get(self.pos)?.clone();

        if matches!(&token.kind, TokenKind::Forall) {
            self.report_rankn(token.span);
            self.pos += 1;
            if !self.expect(
                |kind| matches!(kind, TokenKind::LBracket),
                "E-PARSE-EXPECTED-LBRACKET",
                "`forall` 后期望 `[`",
            ) {
                return None;
            }
            let params = self.in_nesting(|parser| parser.parse_type_params())?;
            let body = self.parse_type()?;
            let end_span = self.tokens[self.pos.saturating_sub(1)].span;
            return Some(TypeAst {
                kind: TypeKindAst::Forall {
                    params,
                    body: Box::new(body),
                },
                span: token.span.merge(end_span),
            });
        }

        // Receiver function type `T.(A)<B> => C<D>`: a bare receiver type name
        // followed by `.` and a parenthesized parameter list (SINGLE-EXPR D-S11).
        if matches!(&token.kind, TokenKind::Ident(_)) {
            let mut look = self.pos + 1;
            if matches!(
                self.tokens.get(look).map(|t| &t.kind),
                Some(TokenKind::LBracket)
            ) {
                let mut depth = 0usize;
                while let Some(t) = self.tokens.get(look) {
                    match t.kind {
                        TokenKind::LBracket => depth += 1,
                        TokenKind::RBracket => {
                            depth -= 1;
                            if depth == 0 {
                                look += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                    look += 1;
                }
            }
            while matches!(
                self.tokens.get(look).map(|t| &t.kind),
                Some(TokenKind::Whitespace | TokenKind::Comment)
            ) {
                look += 1;
            }
            let dot_then_paren =
                matches!(self.tokens.get(look).map(|t| &t.kind), Some(TokenKind::Dot)) && {
                    let mut after = look + 1;
                    while matches!(
                        self.tokens.get(after).map(|t| &t.kind),
                        Some(TokenKind::Whitespace | TokenKind::Newline | TokenKind::Comment)
                    ) {
                        after += 1;
                    }
                    matches!(
                        self.tokens.get(after).map(|t| &t.kind),
                        Some(TokenKind::LParen)
                    )
                };
            if dot_then_paren {
                // Parse the receiver via the ordinary named-type path: advance
                // past the receiver tokens without re-entering this lookahead
                // (which would recurse on the same `.`).
                let receiver = self.parse_named_type_atom_no_receiver()?;
                self.pos += 1; // `.`
                if !self.eat(|kind| matches!(kind, TokenKind::LParen)) {
                    self.error("E-PARSE-EXPECTED-LPAREN", "接收者后期望 `(` 参数表");
                    return None;
                }
                let args = self.in_nesting(|parser| {
                    let mut args = Vec::new();
                    if !parser.at(|kind| matches!(kind, TokenKind::RParen)) {
                        loop {
                            args.push(parser.parse_type()?);
                            if !parser.eat(|kind| matches!(kind, TokenKind::Comma)) {
                                break;
                            }
                            if parser.at(|kind| matches!(kind, TokenKind::RParen)) {
                                break;
                            }
                        }
                    }
                    if !parser.expect(
                        |kind| matches!(kind, TokenKind::RParen),
                        "E-PARSE-EXPECTED-RPAREN",
                        "接收者函数类型参数后期望 `)`",
                    ) {
                        return None;
                    }
                    Some(args)
                })?;
                let pre = if self.at(|kind| matches!(kind, TokenKind::Lt)) {
                    Some(Box::new(self.parse_angle_prop()?))
                } else {
                    None
                };
                if !self.expect(
                    |kind| matches!(kind, TokenKind::FatArrow),
                    "E-PARSE-EXPECTED-FATARROW",
                    "接收者函数类型后期望 `=>`",
                ) {
                    return None;
                }
                let ret = self.parse_type()?;
                let post = if self.at(|kind| matches!(kind, TokenKind::Lt)) {
                    Some(Box::new(self.parse_angle_prop()?))
                } else {
                    None
                };
                let mut all_params = vec![receiver];
                all_params.extend(args);
                let end_span = self.tokens[self.pos.saturating_sub(1)].span;
                return Some(TypeAst {
                    kind: TypeKindAst::Fun {
                        params: all_params,
                        ret: Box::new(ret),
                        pre,
                        post,
                    },
                    span: token.span.merge(end_span),
                });
            }
        }

        if matches!(&token.kind, TokenKind::LParen) {
            self.pos += 1;
            let params = self.in_nesting(|parser| {
                let mut params = Vec::new();
                if !parser.at(|kind| matches!(kind, TokenKind::RParen)) {
                    loop {
                        params.push(parser.parse_type()?);
                        if !parser.eat(|kind| matches!(kind, TokenKind::Comma)) {
                            break;
                        }
                        if parser.at(|kind| matches!(kind, TokenKind::RParen)) {
                            break;
                        }
                    }
                }
                if !parser.expect(
                    |kind| matches!(kind, TokenKind::RParen),
                    "E-PARSE-EXPECTED-RPAREN",
                    "类型参数后期望 `)`",
                ) {
                    return None;
                }
                Some(params)
            })?;
            let rparen_span = self.tokens[self.pos.saturating_sub(1)].span;
            // Receiver function type `T.(A)<B> => C<D>`: the parenthesized
            // group is the receiver list and `.` follows (SINGLE-EXPR D-S11).
            if self.at(|kind| matches!(kind, TokenKind::Dot)) {
                self.pos += 1;
                if !self.at(|kind| matches!(kind, TokenKind::LParen)) {
                    self.error("E-PARSE-EXPECTED-LPAREN", "接收者后期望 `(` 参数表");
                    return None;
                }
                self.pos += 1;
                let args = self.in_nesting(|parser| {
                    let mut args = Vec::new();
                    if !parser.at(|kind| matches!(kind, TokenKind::RParen)) {
                        loop {
                            args.push(parser.parse_type()?);
                            if !parser.eat(|kind| matches!(kind, TokenKind::Comma)) {
                                break;
                            }
                            if parser.at(|kind| matches!(kind, TokenKind::RParen)) {
                                break;
                            }
                        }
                    }
                    if !parser.expect(
                        |kind| matches!(kind, TokenKind::RParen),
                        "E-PARSE-EXPECTED-RPAREN",
                        "接收者函数类型参数后期望 `)`",
                    ) {
                        return None;
                    }
                    Some(args)
                })?;
                let pre = if self.at(|kind| matches!(kind, TokenKind::Lt)) {
                    Some(Box::new(self.parse_angle_prop()?))
                } else {
                    None
                };
                if !self.expect(
                    |kind| matches!(kind, TokenKind::FatArrow),
                    "E-PARSE-EXPECTED-FATARROW",
                    "接收者函数类型后期望 `=>`",
                ) {
                    return None;
                }
                let ret = self.parse_type()?;
                let post = if self.at(|kind| matches!(kind, TokenKind::Lt)) {
                    Some(Box::new(self.parse_angle_prop()?))
                } else {
                    None
                };
                let mut all_params = params;
                all_params.extend(args);
                let end_span = self.tokens[self.pos.saturating_sub(1)].span;
                return Some(TypeAst {
                    kind: TypeKindAst::Fun {
                        params: all_params,
                        ret: Box::new(ret),
                        pre,
                        post,
                    },
                    span: token.span.merge(end_span),
                });
            }
            if self.at(|kind| matches!(kind, TokenKind::FatArrow))
                || self.at(|kind| matches!(kind, TokenKind::Lt))
            {
                let pre = if self.at(|kind| matches!(kind, TokenKind::Lt)) {
                    Some(Box::new(self.parse_angle_prop()?))
                } else {
                    None
                };
                if !self.expect(
                    |kind| matches!(kind, TokenKind::FatArrow),
                    "E-PARSE-EXPECTED-FATARROW",
                    "函数类型后期望 `=>`",
                ) {
                    return None;
                }
                let ret = self.parse_type()?;
                let post = if self.at(|kind| matches!(kind, TokenKind::Lt)) {
                    Some(Box::new(self.parse_angle_prop()?))
                } else {
                    None
                };
                let end_span = self.tokens[self.pos.saturating_sub(1)].span;
                return Some(TypeAst {
                    kind: TypeKindAst::Fun {
                        params,
                        ret: Box::new(ret),
                        pre,
                        post,
                    },
                    span: token.span.merge(end_span),
                });
            }
            return match params.len() {
                0 => {
                    self.diags.push(
                        Diagnostic::error("E-PARSE-EXPECTED-FATARROW", "空类型参数表后期望 `=>`")
                            .with_span(token.span),
                    );
                    None
                }
                1 => params.into_iter().next(),
                _ => Some(TypeAst {
                    kind: TypeKindAst::Tuple(params),
                    span: token.span.merge(rparen_span),
                }),
            };
        }

        self.parse_named_type_atom_no_receiver()
    }

    /// Named / primitive / `IO[...]` type atom without the receiver-function
    /// lookahead. Used as the receiver of `T.(A) => B`.
    fn parse_named_type_atom_no_receiver(&mut self) -> Option<TypeAst> {
        self.skip_trivia();
        let token = self.tokens.get(self.pos)?.clone();
        let (mut name, mut span) = match token.kind {
            TokenKind::Ident(name) => (name, token.span),
            TokenKind::Null => ("Null".to_string(), token.span),
            TokenKind::True => ("True".to_string(), token.span),
            TokenKind::False => ("False".to_string(), token.span),
            _ => {
                self.diags.push(
                    Diagnostic::error("E-PARSE-EXPECTED-TYPE", "期望类型").with_span(token.span),
                );
                return None;
            }
        };
        self.pos += 1;

        if primitive(&name).is_none() && name != "IO" {
            loop {
                let save = self.pos;
                self.skip_trivia();
                if !self.eat_raw(|kind| matches!(kind, TokenKind::ColonColon)) {
                    self.pos = save;
                    break;
                }
                self.skip_trivia();
                let is_ident = matches!(
                    self.tokens.get(self.pos).map(|token| &token.kind),
                    Some(TokenKind::Ident(_))
                );
                if !is_ident {
                    self.pos = save;
                    break;
                }
                let mut peek = self.pos + 1;
                while let Some(token) = self.tokens.get(peek) {
                    if matches!(
                        token.kind,
                        TokenKind::Whitespace | TokenKind::Newline | TokenKind::Comment
                    ) {
                        peek += 1;
                    } else {
                        break;
                    }
                }
                if matches!(
                    self.tokens.get(peek).map(|token| &token.kind),
                    Some(TokenKind::LParen)
                ) {
                    // `fun User.show(...)`: the final segment is the method name.
                    self.pos = save;
                    break;
                }
                let (segment, _, segment_span) = self.parse_ident()?;
                name.push('.');
                name.push_str(&segment);
                span = span.merge(segment_span);
            }
        }

        if name == "IO" && self.eat(|kind| matches!(kind, TokenKind::LBracket)) {
            let inner = self.in_nesting(|parser| {
                let inner = parser.parse_type()?;
                if !parser.expect(
                    |kind| matches!(kind, TokenKind::RBracket),
                    "E-PARSE-EXPECTED-RBRACKET",
                    "期望 `]`",
                ) {
                    return None;
                }
                Some(inner)
            })?;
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
            args = self.in_nesting(|parser| parser.parse_type_args())?;
        }

        let end_span = self.tokens[self.pos.saturating_sub(1)].span;
        Some(TypeAst {
            kind: TypeKindAst::Named(name, args),
            span: span.merge(end_span),
        })
    }

    fn parse_type_params(&mut self) -> Option<Vec<TypeParamAst>> {
        let mut params = Vec::new();
        if !self.at(|kind| matches!(kind, TokenKind::RBracket)) {
            loop {
                let (name, _, name_span) = self.parse_ident()?;
                let kind = if self.eat(|kind| matches!(kind, TokenKind::LBracket)) {
                    self.skip_trivia();
                    let is_wildcard = match self.tokens.get(self.pos).map(|token| &token.kind) {
                        Some(TokenKind::Underscore) => true,
                        Some(TokenKind::Ident(name)) if name == "_" => true,
                        _ => false,
                    };
                    if !is_wildcard {
                        self.error("E-PARSE-EXPECTED-WILDCARD", "高阶类型参数只支持 `F[_]`");
                    } else {
                        self.pos += 1;
                    }
                    if !self.expect(
                        |kind| matches!(kind, TokenKind::RBracket),
                        "E-PARSE-EXPECTED-RBRACKET",
                        "`F[_]` 后期望 `]`",
                    ) {
                        return None;
                    }
                    Kind::Constructor
                } else if name
                    .chars()
                    .next()
                    .is_some_and(|ch| ch.is_ascii_lowercase())
                {
                    Kind::Prop
                } else {
                    Kind::Type
                };
                let constraint = if self.eat(|kind| matches!(kind, TokenKind::Colon)) {
                    let (trait_name, _) = self.parse_qualified_name()?;
                    let args = if self.eat(|kind| matches!(kind, TokenKind::LBracket)) {
                        self.in_nesting(|parser| parser.parse_type_args())?
                    } else {
                        Vec::new()
                    };
                    Some(ConstraintAst {
                        name: trait_name,
                        args,
                    })
                } else {
                    None
                };
                if matches!(kind, Kind::Constructor) {
                    self.report_hkt(name_span);
                }
                params.push(TypeParamAst {
                    name,
                    kind,
                    constraint,
                });
                if !self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                    break;
                }
                if self.at(|kind| matches!(kind, TokenKind::RBracket)) {
                    break;
                }
            }
        }
        if !self.expect(
            |kind| matches!(kind, TokenKind::RBracket),
            "E-PARSE-EXPECTED-RBRACKET",
            "类型参数后期望 `]`",
        ) {
            return None;
        }
        Some(params)
    }

    fn parse_type_args(&mut self) -> Option<Vec<TypeAst>> {
        let mut args = Vec::new();
        if !self.at(|kind| matches!(kind, TokenKind::RBracket)) {
            loop {
                args.push(self.parse_type()?);
                if !self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                    break;
                }
                if self.at(|kind| matches!(kind, TokenKind::RBracket)) {
                    break;
                }
            }
        }
        if !self.expect(
            |kind| matches!(kind, TokenKind::RBracket),
            "E-PARSE-EXPECTED-RBRACKET",
            "期望 `]`",
        ) {
            return None;
        }
        Some(args)
    }

    // ── expressions ──────────────────────────────────────────────

    fn parse_expr(&mut self) -> Option<ExprNode> {
        self.parse_binary(0)
    }

    fn parse_binary(&mut self, min_precedence: u8) -> Option<ExprNode> {
        let mut lhs = self.parse_unary()?;

        loop {
            self.skip_trivia();
            if self.at(|kind| matches!(kind, TokenKind::Is)) && min_precedence <= 4 {
                self.pos += 1;
                let target = self.parse_is_target()?;
                let start = lhs.start;
                let end = self.pos;
                let span = self.span_range(start, end);
                let node = self.add_expr_node(start, end, SyntaxKind::Expr);
                let value = lhs.ast;
                let kind = match target {
                    IsTargetAst::Bool(expected) => ExprKindAst::BinOp {
                        op: BinOp::Eq,
                        lhs: Box::new(value),
                        rhs: Box::new(ExprAst {
                            kind: ExprKindAst::Bool(expected),
                            span,
                        }),
                    },
                    target => ExprKindAst::Is {
                        value: Box::new(value),
                        target,
                    },
                };
                lhs = ExprNode {
                    ast: ExprAst { kind, span },
                    node,
                    start,
                    end,
                };
                continue;
            }
            if self.at(|kind| matches!(kind, TokenKind::DotDot)) && min_precedence <= 4 {
                self.pos += 1;
                let rhs = self.parse_binary(5)?;
                let start = lhs.start;
                let end = rhs.end;
                let span = lhs.ast.span.merge(rhs.ast.span);
                let node = self.add_expr_node(start, end, SyntaxKind::Expr);
                let start_ast = lhs.ast;
                let end_ast = rhs.ast;
                lhs = ExprNode {
                    ast: ExprAst {
                        kind: ExprKindAst::Range {
                            start: Box::new(start_ast),
                            end: Box::new(end_ast),
                        },
                        span,
                    },
                    node,
                    start,
                    end,
                };
                continue;
            }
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

    fn parse_unary(&mut self) -> Option<ExprNode> {
        self.skip_trivia();
        let start = self.pos;
        let token = self.tokens.get(start)?.clone();
        let op = match token.kind {
            TokenKind::Bang => UnOp::Not,
            TokenKind::Minus => UnOp::Neg,
            _ => return self.parse_postfix(),
        };
        self.pos += 1;
        let value = self.parse_unary()?;
        let span = token.span.merge(value.ast.span);
        let node = self.add_expr_node(start, value.end, SyntaxKind::Expr);
        Some(ExprNode {
            ast: ExprAst {
                kind: ExprKindAst::Unary {
                    op,
                    value: Box::new(value.ast),
                },
                span,
            },
            node,
            start,
            end: value.end,
        })
    }

    fn parse_postfix(&mut self) -> Option<ExprNode> {
        let mut expr = self.parse_primary()?;

        loop {
            let save = self.pos;
            self.skip_trivia();
            if self.stop_at_dot && self.nesting == 0 {
                self.pos = save;
                break;
            }
            if self.eat_raw(|kind| matches!(kind, TokenKind::LBracket)) {
                let index = self.in_nesting(|parser| parser.parse_expr())?;
                if !self.expect(
                    |kind| matches!(kind, TokenKind::RBracket),
                    "E-PARSE-EXPECTED-RBRACKET",
                    "下标后期望 `]`",
                ) {
                    return None;
                }
                let start = expr.start;
                let end = self.pos;
                let span = self.span_range(start, end);
                let node = self.add_expr_node(start, end, SyntaxKind::Expr);
                let receiver = expr.ast;
                expr = ExprNode {
                    ast: ExprAst {
                        kind: ExprKindAst::Index {
                            receiver: Box::new(receiver),
                            index: Box::new(index.ast),
                        },
                        span,
                    },
                    node,
                    start,
                    end,
                };
                continue;
            }
            if !self.eat_raw(|kind| matches!(kind, TokenKind::Dot)) {
                self.pos = save;
                break;
            }

            self.skip_trivia();
            let mut receiver_block = None;
            if self.eat_raw(|kind| matches!(kind, TokenKind::Run)) {
                receiver_block = Some(false);
            } else if self.eat_raw(|kind| matches!(kind, TokenKind::Apply)) {
                receiver_block = Some(true);
            }

            if let Some(returns_receiver) = receiver_block {
                if !self.at(|kind| matches!(kind, TokenKind::LBrace)) {
                    self.error("E-PARSE-EXPECTED-BLOCK", "`run` / `apply` 后期望块");
                    return None;
                }
                let body = self.parse_block()?;
                let start = expr.start;
                let end = self.pos;
                let span = self.span_range(start, end);
                let node = self.add_expr_node(start, end, SyntaxKind::Expr);
                let receiver = expr.ast;
                expr = ExprNode {
                    ast: ExprAst {
                        kind: ExprKindAst::With {
                            receiver: Box::new(receiver),
                            body: Box::new(body.ast),
                            returns_receiver,
                        },
                        span,
                    },
                    node,
                    start,
                    end,
                };
                continue;
            }

            let (name, _, _) = self.parse_ident()?;
            let has_trailing = self.has_trailing_lambda();
            if self.eat(|kind| matches!(kind, TokenKind::LParen)) {
                let mut args = self.in_nesting(|parser| parser.parse_call_args())?;
                if self.has_trailing_lambda() {
                    let lambda = self.parse_trailing_lambda()?;
                    args.push(lambda.ast);
                }
                let start = expr.start;
                let end = self.pos;
                let span = self.span_range(start, end);
                let node = self.add_expr_node(start, end, SyntaxKind::Expr);
                let receiver = expr.ast;
                expr = ExprNode {
                    ast: ExprAst {
                        kind: ExprKindAst::MethodCall {
                            receiver: Box::new(receiver),
                            method: name,
                            args,
                        },
                        span,
                    },
                    node,
                    start,
                    end,
                };
            } else if has_trailing {
                let lambda = self.parse_trailing_lambda()?;
                let start = expr.start;
                let end = self.pos;
                let span = self.span_range(start, end);
                let node = self.add_expr_node(start, end, SyntaxKind::Expr);
                let receiver = expr.ast;
                expr = ExprNode {
                    ast: ExprAst {
                        kind: ExprKindAst::MethodCall {
                            receiver: Box::new(receiver),
                            method: name,
                            args: vec![lambda.ast],
                        },
                        span,
                    },
                    node,
                    start,
                    end,
                };
            } else {
                let start = expr.start;
                let end = self.pos;
                let span = self.span_range(start, end);
                let node = self.add_expr_node(start, end, SyntaxKind::Expr);
                let receiver = expr.ast;
                expr = ExprNode {
                    ast: ExprAst {
                        kind: ExprKindAst::Field {
                            receiver: Box::new(receiver),
                            name,
                        },
                        span,
                    },
                    node,
                    start,
                    end,
                };
            }
        }

        Some(expr)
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
            TokenKind::Rat(value) => {
                self.pos += 1;
                let span = token.span;
                let node = self.add_expr_node(start, self.pos, SyntaxKind::NatLit);
                Some(ExprNode {
                    ast: ExprAst {
                        kind: ExprKindAst::Rat(value),
                        span,
                    },
                    node,
                    start,
                    end: self.pos,
                })
            }
            TokenKind::Underscore => {
                self.pos += 1;
                let span = token.span;
                let node = self.add_expr_node(start, self.pos, SyntaxKind::Expr);
                Some(ExprNode {
                    ast: ExprAst {
                        kind: ExprKindAst::Wildcard,
                        span,
                    },
                    node,
                    start,
                    end: self.pos,
                })
            }
            TokenKind::Null => {
                self.pos += 1;
                let span = token.span;
                let node = self.add_expr_node(start, self.pos, SyntaxKind::Expr);
                Some(ExprNode {
                    ast: ExprAst {
                        kind: ExprKindAst::Null,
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
            TokenKind::Dollar => {
                self.pos += 1;
                let span = token.span;
                let node = self.add_expr_node(start, self.pos, SyntaxKind::Expr);
                Some(ExprNode {
                    ast: ExprAst {
                        kind: ExprKindAst::Dollar,
                        span,
                    },
                    node,
                    start,
                    end: self.pos,
                })
            }
            TokenKind::DollarIndex(index) => {
                self.pos += 1;
                let span = token.span;
                let node = self.add_expr_node(start, self.pos, SyntaxKind::Expr);
                Some(ExprNode {
                    ast: ExprAst {
                        kind: ExprKindAst::ParamRef(index),
                        span,
                    },
                    node,
                    start,
                    end: self.pos,
                })
            }
            TokenKind::Ident(ref name) if name == "_" => {
                self.pos += 1;
                let span = token.span;
                let node = self.add_expr_node(start, self.pos, SyntaxKind::Expr);
                Some(ExprNode {
                    ast: ExprAst {
                        kind: ExprKindAst::Wildcard,
                        span,
                    },
                    node,
                    start,
                    end: self.pos,
                })
            }
            TokenKind::Ident(name) => {
                self.pos += 1;
                let name = self.parse_qualified_tail(name);
                let mut type_args = Vec::new();
                if self.eat(|kind| matches!(kind, TokenKind::LBracket)) {
                    type_args = self.in_nesting(|parser| parser.parse_type_args())?;
                }

                let has_trailing = self.has_trailing_lambda();
                if self.eat(|kind| matches!(kind, TokenKind::LParen)) {
                    let mut args = self.in_nesting(|parser| parser.parse_call_args())?;
                    if self.has_trailing_lambda() {
                        let lambda = self.parse_trailing_lambda()?;
                        args.push(lambda.ast);
                    }
                    let end = self.pos;
                    let span = self.span_range(start, end);
                    let node = self.add_expr_node(start, end, SyntaxKind::CallExpr);
                    Some(ExprNode {
                        ast: ExprAst {
                            kind: ExprKindAst::Call {
                                callee: name,
                                type_args,
                                args,
                            },
                            span,
                        },
                        node,
                        start,
                        end,
                    })
                } else if has_trailing {
                    let lambda = self.parse_trailing_lambda()?;
                    let end = self.pos;
                    let span = self.span_range(start, end);
                    let node = self.add_expr_node(start, end, SyntaxKind::CallExpr);
                    Some(ExprNode {
                        ast: ExprAst {
                            kind: ExprKindAst::Call {
                                callee: name,
                                type_args,
                                args: vec![lambda.ast],
                            },
                            span,
                        },
                        node,
                        start,
                        end,
                    })
                } else if type_args.is_empty() {
                    let end = self.pos;
                    let span = self.span_range(start, end);
                    let node = self.add_expr_node(start, end, SyntaxKind::Expr);
                    Some(ExprNode {
                        ast: ExprAst {
                            kind: ExprKindAst::Var(name),
                            span,
                        },
                        node,
                        start,
                        end,
                    })
                } else {
                    let end = self.pos;
                    let span = self.span_range(start, end);
                    let node = self.add_expr_node(start, end, SyntaxKind::Expr);
                    Some(ExprNode {
                        ast: ExprAst {
                            kind: ExprKindAst::FunRef {
                                callee: name,
                                type_args,
                            },
                            span,
                        },
                        node,
                        start,
                        end,
                    })
                }
            }
            TokenKind::If => self.parse_if(),
            TokenKind::When => self.parse_when(),
            TokenKind::Do => {
                self.pos += 1;
                if !self.at(|kind| matches!(kind, TokenKind::LBrace)) {
                    self.error("E-PARSE-EXPECTED-BLOCK", "`do` 后期望块");
                    return None;
                }
                let block = self.parse_block()?;
                let span = block.ast.span;
                let node = self.add_expr_node(start, block.end, SyntaxKind::Expr);
                Some(ExprNode {
                    ast: ExprAst {
                        kind: ExprKindAst::Do(Box::new(block.ast)),
                        span,
                    },
                    node,
                    start,
                    end: block.end,
                })
            }
            TokenKind::With => self.parse_with(),
            TokenKind::LBrace => self.parse_lambda_expr(),
            TokenKind::LParen => {
                self.pos += 1;
                let first = self.in_nesting(|parser| parser.parse_expr())?;
                if self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                    let mut items = vec![first.ast];
                    loop {
                        if self.at(|kind| matches!(kind, TokenKind::RParen)) {
                            break;
                        }
                        let item = self.in_nesting(|parser| parser.parse_expr())?;
                        items.push(item.ast);
                        if !self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                            break;
                        }
                    }
                    if !self.expect(
                        |kind| matches!(kind, TokenKind::RParen),
                        "E-PARSE-EXPECTED-RPAREN",
                        "元组后期望 `)`",
                    ) {
                        return None;
                    }
                    let end = self.pos;
                    let span = self.span_range(start, end);
                    let node = self.add_expr_node(start, end, SyntaxKind::Expr);
                    return Some(ExprNode {
                        ast: ExprAst {
                            kind: ExprKindAst::Tuple(items),
                            span,
                        },
                        node,
                        start,
                        end,
                    });
                }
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
                let inner_ast = first.ast;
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
                let mut diagnostic =
                    Diagnostic::error("E-PARSE-EXPECTED-EXPR", "期望表达式").with_span(token.span);
                if let Some(note) = self.expected_expr_note(start) {
                    diagnostic = diagnostic.note(note);
                }
                self.diags.push(diagnostic);
                None
            }
        }
    }

    fn parse_call_args(&mut self) -> Option<Vec<ExprAst>> {
        let mut args = Vec::new();
        if !self.at(|kind| matches!(kind, TokenKind::RParen)) {
            loop {
                args.push(self.parse_expr()?.ast);
                if !self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                    break;
                }
                if self.at(|kind| matches!(kind, TokenKind::RParen)) {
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
        Some(args)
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
        let cond = self.in_nesting(|parser| parser.parse_expr())?;
        if !self.expect(
            |kind| matches!(kind, TokenKind::RParen),
            "E-PARSE-EXPECTED-RPAREN",
            "`if` 条件后期望 `)`",
        ) {
            return None;
        }
        let then_branch = self.parse_branch_expr()?;

        let save = self.pos;
        self.skip_all_trivia();
        let else_branch = if self.eat_raw(|kind| matches!(kind, TokenKind::Else)) {
            Some(Box::new(self.parse_branch_expr()?.ast))
        } else {
            self.pos = save;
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

    fn parse_branch_expr(&mut self) -> Option<ExprNode> {
        self.skip_trivia();
        if self.at(|kind| matches!(kind, TokenKind::LBrace)) {
            self.parse_block()
        } else {
            self.parse_expr()
        }
    }

    fn parse_when(&mut self) -> Option<ExprNode> {
        let start = self.pos;
        self.pos += 1; // `when`

        let scrutinee = self.in_nesting(|parser| {
            if !parser.expect(
                |kind| matches!(kind, TokenKind::LParen),
                "E-PARSE-EXPECTED-LPAREN",
                "`when` 后期望 `(`",
            ) {
                return None;
            }
            let expr = parser.parse_expr()?;
            if !parser.expect(
                |kind| matches!(kind, TokenKind::RParen),
                "E-PARSE-EXPECTED-RPAREN",
                "`when` 条件后期望 `)`",
            ) {
                return None;
            }
            Some(expr)
        })?;

        if !self.expect(
            |kind| matches!(kind, TokenKind::LBrace),
            "E-PARSE-EXPECTED-LBRACE",
            "`when` 后期望 `{`",
        ) {
            return None;
        }
        let arms = self.in_block_scope(|parser| parser.parse_arms())?;
        if !self.expect(
            |kind| matches!(kind, TokenKind::RBrace),
            "E-PARSE-EXPECTED-RBRACE",
            "`when` 体后期望 `}`",
        ) {
            return None;
        }

        let end = self.pos;
        let span = self.span_range(start, end);
        let node = self.add_expr_node(start, end, SyntaxKind::WhenExpr);
        Some(ExprNode {
            ast: ExprAst {
                kind: ExprKindAst::When {
                    scrutinee: Box::new(scrutinee.ast),
                    arms,
                },
                span,
            },
            node,
            start,
            end,
        })
    }

    fn parse_arms(&mut self) -> Option<Vec<ArmAst>> {
        let mut arms = Vec::new();
        loop {
            self.skip_trivia();
            if self.at_raw(|kind| matches!(kind, TokenKind::RBrace))
                || self.at_raw(|kind| matches!(kind, TokenKind::Eof))
            {
                break;
            }
            if self.eat_separator() {
                continue;
            }

            let pattern = self.parse_pattern()?;
            let guard = if self.eat(|kind| matches!(kind, TokenKind::If)) {
                Some(self.parse_expr()?.ast)
            } else {
                None
            };
            // Canonical arm body is `-> expr` (SINGLE-EXPR §4.5). The legacy
            // `:> { ... }` block form is still read during migration and
            // desugars to the same expression.
            let body = if self.eat(|kind| matches!(kind, TokenKind::ColonGreater)) {
                if !self.at(|kind| matches!(kind, TokenKind::LBrace)) {
                    self.error(
                        "E-PARSE-EXPECTED-BLOCK",
                        "`:>` 后需要块（已废弃，请写 `-> do { ... }`）",
                    );
                    return None;
                }
                self.parse_block()?
            } else if self.eat(|kind| matches!(kind, TokenKind::Arrow)) {
                self.parse_expr()?
            } else {
                self.error("E-PARSE-EXPECTED-ARROW", "模式后期望 `->`");
                return None;
            };

            let span = body.ast.span;
            arms.push(ArmAst {
                pattern,
                guard,
                body: body.ast,
                span,
            });

            self.skip_trivia();
            if self.at_raw(|kind| matches!(kind, TokenKind::RBrace)) {
                break;
            }
            if !self.eat_separator() {
                self.error("E-PARSE-EXPECTED-SEPARATOR", "分支之间需要换行或 `;`");
                if !self.at_raw(|kind| matches!(kind, TokenKind::RBrace)) {
                    self.pos += 1;
                }
            }
        }
        Some(arms)
    }

    fn parse_pattern(&mut self) -> Option<PatternAst> {
        self.skip_trivia();
        let token = self.tokens.get(self.pos)?.clone();
        match token.kind {
            TokenKind::Is => {
                self.pos += 1;
                if self.eat(|kind| matches!(kind, TokenKind::LParen)) {
                    let parts = self.parse_bind_pattern_list()?;
                    return Some(PatternAst::IsTuple { parts });
                }
                let (name, _) = self.parse_qualified_name()?;
                let bindings = if self.eat(|kind| matches!(kind, TokenKind::LParen)) {
                    self.parse_bind_pattern_list()?
                } else {
                    Vec::new()
                };
                Some(PatternAst::Is { name, bindings })
            }
            TokenKind::Else => {
                self.pos += 1;
                Some(PatternAst::Wild)
            }
            TokenKind::Underscore => {
                self.pos += 1;
                Some(PatternAst::Wild)
            }
            TokenKind::Ident(name) if name == "_" => {
                self.pos += 1;
                Some(PatternAst::Wild)
            }
            TokenKind::Ident(_) => {
                let (name, _) = self.parse_qualified_name()?;
                Some(PatternAst::Name(name))
            }
            TokenKind::Nat(value) => {
                self.pos += 1;
                Some(PatternAst::Nat(value))
            }
            TokenKind::Str(value) => {
                self.pos += 1;
                Some(PatternAst::Str(value))
            }
            TokenKind::True => {
                self.pos += 1;
                Some(PatternAst::Bool(true))
            }
            TokenKind::False => {
                self.pos += 1;
                Some(PatternAst::Bool(false))
            }
            _ => {
                self.diags.push(
                    Diagnostic::error("E-PARSE-EXPECTED-PATTERN", "期望模式").with_span(token.span),
                );
                None
            }
        }
    }

    // ── blocks and statements ────────────────────────────────────

    fn parse_with(&mut self) -> Option<ExprNode> {
        let start = self.pos;
        self.pos += 1; // `with`

        let receiver = self.in_nesting(|parser| {
            if !parser.expect(
                |kind| matches!(kind, TokenKind::LParen),
                "E-PARSE-EXPECTED-LPAREN",
                "`with` 后期望 `(`",
            ) {
                return None;
            }
            let expr = parser.parse_expr()?;
            if !parser.expect(
                |kind| matches!(kind, TokenKind::RParen),
                "E-PARSE-EXPECTED-RPAREN",
                "`with` 参数后期望 `)`",
            ) {
                return None;
            }
            Some(expr)
        })?;

        if !self.at(|kind| matches!(kind, TokenKind::LBrace)) {
            self.error("E-PARSE-EXPECTED-BLOCK", "`with` 后期望块");
            return None;
        }
        let body = self.parse_block()?;
        let end = body.end;
        let span = self.span_range(start, end);
        let node = self.add_expr_node(start, end, SyntaxKind::Expr);
        Some(ExprNode {
            ast: ExprAst {
                kind: ExprKindAst::With {
                    receiver: Box::new(receiver.ast),
                    body: Box::new(body.ast),
                    returns_receiver: false,
                },
                span,
            },
            node,
            start,
            end,
        })
    }

    fn parse_lambda_expr(&mut self) -> Option<ExprNode> {
        if self.is_empty_brace_ahead() {
            self.parse_empty_lambda()
        } else if self.brace_starts_exists_elim() {
            self.parse_exists_elim()
        } else if self.brace_starts_by_block() {
            self.parse_by_block()
        } else if self.brace_starts_bind_block() {
            self.parse_bind_block()
        } else if self.lambda_has_arrow() {
            self.parse_lambda()
        } else {
            self.parse_implicit_lambda()
        }
    }

    /// Depth-1 scan for the first top-level marker inside `{` (SINGLE-EXPR §4).
    /// Returns the index just past `{` plus the first marker token found at
    /// depth 1 (`∃` / `by` / `=` / `=>`), stopping at the closing brace.
    fn brace_first_marker(&mut self) -> Option<TokenKind> {
        self.skip_trivia();
        if !self.at_raw(|kind| matches!(kind, TokenKind::LBrace)) {
            return None;
        }
        let mut brace_depth = 0i32;
        let mut paren_depth = 0i32;
        let mut bracket_depth = 0i32;
        let mut index = self.pos;
        while let Some(token) = self.tokens.get(index) {
            match token.kind {
                TokenKind::LBrace => brace_depth += 1,
                TokenKind::RBrace => {
                    brace_depth -= 1;
                    if brace_depth == 0 {
                        return None;
                    }
                }
                TokenKind::LParen => paren_depth += 1,
                TokenKind::RParen => paren_depth -= 1,
                TokenKind::LBracket => bracket_depth += 1,
                TokenKind::RBracket => bracket_depth -= 1,
                TokenKind::Exists if brace_depth == 1 && paren_depth == 0 && bracket_depth == 0 => {
                    return Some(TokenKind::Exists);
                }
                TokenKind::By if brace_depth == 1 && paren_depth == 0 && bracket_depth == 0 => {
                    return Some(TokenKind::By);
                }
                TokenKind::Eq if brace_depth == 1 && paren_depth == 0 && bracket_depth == 0 => {
                    return Some(TokenKind::Eq);
                }
                TokenKind::FatArrow
                    if brace_depth == 1 && paren_depth == 0 && bracket_depth == 0 =>
                {
                    return Some(TokenKind::FatArrow);
                }
                TokenKind::Eof => return None,
                _ => {}
            }
            index += 1;
        }
        None
    }

    fn brace_starts_exists_elim(&mut self) -> bool {
        // `∃` must be the first non-trivia token after `{`.
        self.skip_trivia();
        if !self.at_raw(|kind| matches!(kind, TokenKind::LBrace)) {
            return false;
        }
        let index = self.skip_trivia_from(self.pos + 1);
        matches!(
            self.tokens.get(index).map(|token| &token.kind),
            Some(TokenKind::Exists)
        )
    }

    fn brace_starts_by_block(&mut self) -> bool {
        matches!(self.brace_first_marker(), Some(TokenKind::By))
    }

    fn brace_starts_bind_block(&mut self) -> bool {
        // A top-level `=` before any top-level `=>` means bindings, unless the
        // block is a proof block (`by` already handled above).
        matches!(self.brace_first_marker(), Some(TokenKind::Eq))
    }

    /// Kotlin-style trailing lambda: after a call (or a call target with no
    /// parentheses), a `{ ... }` on the same logical line is appended as the
    /// final argument.
    ///
    /// `f(1) { ... }`, `f { ... }`, and `x.f { ... }` are accepted. A newline
    /// still separates statements in ordinary blocks, so `f()` followed by a
    /// block on the next line keeps its previous meaning.
    fn has_trailing_lambda(&mut self) -> bool {
        let save = self.pos;
        self.skip_inline_trivia();
        let found = self.at_raw(|kind| matches!(kind, TokenKind::LBrace));
        self.pos = save;
        found
    }

    fn parse_trailing_lambda(&mut self) -> Option<ExprNode> {
        self.skip_inline_trivia();
        self.parse_lambda_expr()
    }

    fn skip_inline_trivia(&mut self) {
        while let Some(token) = self.tokens.get(self.pos) {
            if matches!(&token.kind, TokenKind::Whitespace | TokenKind::Comment) {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_empty_lambda(&mut self) -> Option<ExprNode> {
        let start = self.pos;
        self.pos += 1; // `{`
        self.skip_trivia();
        if !self.eat(|kind| matches!(kind, TokenKind::RBrace)) {
            return None;
        }
        let end = self.pos;
        let span = self.span_range(start, end);
        let node = self.add_expr_node(start, end, SyntaxKind::Expr);
        Some(ExprNode {
            ast: ExprAst {
                kind: ExprKindAst::Lambda {
                    type_params: Vec::new(),
                    params: None,
                    body: Box::new(ExprAst {
                        kind: ExprKindAst::Null,
                        span,
                    }),
                },
                span,
            },
            node,
            start,
            end,
        })
    }

    fn is_empty_brace_ahead(&mut self) -> bool {
        self.skip_trivia();
        if !self.at_raw(|kind| matches!(kind, TokenKind::LBrace)) {
            return false;
        }
        let index = self.skip_trivia_from(self.pos + 1);
        matches!(
            self.tokens.get(index).map(|token| &token.kind),
            Some(TokenKind::RBrace)
        )
    }

    fn parse_lambda(&mut self) -> Option<ExprNode> {
        let start = self.pos;
        self.pos += 1; // `{`

        let type_params = if self.eat(|kind| matches!(kind, TokenKind::LBracket)) {
            self.in_nesting(|parser| parser.parse_type_params())?
        } else {
            Vec::new()
        };
        if self.at(|kind| matches!(kind, TokenKind::FatArrow)) {
            let span = self.tokens[self.pos].span;
            self.diags.push(
                Diagnostic::error(
                    "E-LAMBDA-EMPTY-ARROW",
                    "零参 lambda 直接写 `{ expr }`，不要写 `=>`",
                )
                .with_span(span),
            );
            return None;
        }
        let mut params = Vec::new();
        loop {
            params.push(self.parse_lambda_param_pattern()?);
            if !self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                break;
            }
            if self.at(|kind| matches!(kind, TokenKind::FatArrow)) {
                break;
            }
        }
        if !self.expect(
            |kind| matches!(kind, TokenKind::FatArrow),
            "E-PARSE-EXPECTED-FATARROW",
            "lambda 参数后期望 `=>`",
        ) {
            return None;
        }
        let body = self.parse_expr()?;
        if !self.expect(
            |kind| matches!(kind, TokenKind::RBrace),
            "E-PARSE-EXPECTED-RBRACE",
            "lambda 后期望 `}`",
        ) {
            return None;
        }

        let end = self.pos;
        let span = self.span_range(start, end);
        let node = self.add_expr_node(start, end, SyntaxKind::Expr);
        Some(ExprNode {
            ast: ExprAst {
                kind: ExprKindAst::Lambda {
                    type_params,
                    params: Some(params),
                    body: Box::new(body.ast),
                },
                span,
            },
            node,
            start,
            end,
        })
    }

    /// Binding block (SINGLE-EXPR §4): `{ a = 1, b = 2 => body }`.
    /// Items are `pattern [: type] = expr`; the last item is followed by
    /// `=> body`. Items after a `<-` binding are rejected here (use `do`).
    fn parse_bind_block(&mut self) -> Option<ExprNode> {
        let start = self.pos;
        self.pos += 1; // `{`
        let mut bindings = Vec::new();
        loop {
            self.skip_trivia();
            let item_start = self.pos;
            let mut pattern = None;
            let mut name = String::new();
            if self.eat(|kind| matches!(kind, TokenKind::LParen)) {
                let parts = self.parse_bind_pattern_list()?;
                pattern = Some(BindPatternAst::Tuple { parts, ty: None });
            } else {
                name = self.parse_ident()?.0;
            }
            let mut ty = if self.eat(|kind| matches!(kind, TokenKind::Colon)) {
                Some(self.parse_type()?)
            } else {
                None
            };
            if let Some(BindPatternAst::Tuple { ty: slot, .. }) = pattern.as_mut() {
                *slot = ty.take();
            }
            if !self.expect(
                |kind| matches!(kind, TokenKind::Eq),
                "E-PARSE-EXPECTED-EQ",
                "绑定块绑定后期望 `=`",
            ) {
                return None;
            }
            let value = self.parse_expr()?;
            bindings.push(VarDeclAst {
                name,
                pattern,
                ty,
                bind: false,
                value: value.ast,
                span: self.span_range(item_start, value.end),
            });
            self.skip_trivia();
            if self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                continue;
            }
            break;
        }
        if !self.expect(
            |kind| matches!(kind, TokenKind::FatArrow),
            "E-PARSE-EXPECTED-FATARROW",
            "绑定块后期望 `=>`（多行语句请用 `do { ... }`）",
        ) {
            return None;
        }
        let body = self.parse_expr()?;
        if !self.expect(
            |kind| matches!(kind, TokenKind::RBrace),
            "E-PARSE-EXPECTED-RBRACE",
            "绑定块后期望 `}`",
        ) {
            return None;
        }
        let end = self.pos;
        let span = self.span_range(start, end);
        let node = self.add_expr_node(start, end, SyntaxKind::Expr);
        Some(ExprNode {
            ast: ExprAst {
                kind: ExprKindAst::BindBlock {
                    bindings,
                    body: Box::new(body.ast),
                },
                span,
            },
            node,
            start,
            end,
        })
    }

    /// Proof block (SINGLE-EXPR §7.2): `{ p by { proof stmts } => body }`.
    /// The `by` body is parsed as an ordinary block so the proof statements
    /// (`axiom`/`∴`/`∵`/`#strategy`) reuse the existing statement grammar.
    fn parse_by_block(&mut self) -> Option<ExprNode> {
        let start = self.pos;
        self.pos += 1; // `{`
        let prop = self.parse_prop()?;
        if !self.eat(|kind| matches!(kind, TokenKind::By)) {
            self.error("E-PARSE-EXPECTED-BY", "证明块命题后期望 `by`");
            return None;
        }
        let proof_stmts = self.parse_proof_block()?;
        let proof_span = self.span_range(self.pos, self.pos);
        let proof = ExprAst {
            kind: ExprKindAst::Block(proof_stmts),
            span: proof_span,
        };
        // `parse_proof_block` returns just past its closing `}`; consume any
        // following whitespace/newlines before `=>`.
        while matches!(
            self.tokens.get(self.pos).map(|t| &t.kind),
            Some(TokenKind::Whitespace | TokenKind::Newline | TokenKind::Comment | TokenKind::Semi)
        ) {
            self.pos += 1;
        }
        if !self.expect(
            |kind| matches!(kind, TokenKind::FatArrow),
            "E-PARSE-EXPECTED-FATARROW",
            "`by` 证明块后期望 `=>`",
        ) {
            return None;
        }
        let body = self.parse_expr()?;
        if !self.expect(
            |kind| matches!(kind, TokenKind::RBrace),
            "E-PARSE-EXPECTED-RBRACE",
            "证明块后期望 `}`",
        ) {
            return None;
        }
        let end = self.pos;
        let span = self.span_range(start, end);
        let node = self.add_expr_node(start, end, SyntaxKind::Expr);
        Some(ExprNode {
            ast: ExprAst {
                kind: ExprKindAst::ByBlock {
                    prop: Box::new(prop),
                    proof: Box::new(proof),
                    body: Box::new(body.ast),
                },
                span,
            },
            node,
            start,
            end,
        })
    }

    /// Existential elimination (SINGLE-EXPR §7.1):
    /// `{ ∃x, y . P(x, y) => Q }`.
    fn parse_exists_elim(&mut self) -> Option<ExprNode> {
        let start = self.pos;
        self.pos += 1; // `{`
        self.skip_trivia();
        self.pos += 1; // `∃`
        let mut names = Vec::new();
        loop {
            let (name, _, _) = self.parse_ident()?;
            names.push(name);
            self.skip_trivia();
            if !self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                break;
            }
            self.skip_trivia();
        }
        if !self.expect(
            |kind| matches!(kind, TokenKind::Dot),
            "E-PARSE-EXPECTED-DOT",
            "存在消去绑定后期望 `.`",
        ) {
            return None;
        }
        let source = self.parse_prop()?;
        if !self.expect(
            |kind| matches!(kind, TokenKind::FatArrow),
            "E-PARSE-EXPECTED-FATARROW",
            "存在消去源命题后期望 `=>`",
        ) {
            return None;
        }
        let target = self.parse_prop()?;
        if !self.expect(
            |kind| matches!(kind, TokenKind::RBrace),
            "E-PARSE-EXPECTED-RBRACE",
            "存在消去后期望 `}`",
        ) {
            return None;
        }
        let end = self.pos;
        let span = self.span_range(start, end);
        let node = self.add_expr_node(start, end, SyntaxKind::Expr);
        Some(ExprNode {
            ast: ExprAst {
                kind: ExprKindAst::ExistsElim {
                    names,
                    source: Box::new(source),
                    target: Box::new(target),
                },
                span,
            },
            node,
            start,
            end,
        })
    }

    fn parse_lambda_param_pattern(&mut self) -> Option<BindPatternAst> {
        self.skip_trivia();
        if self.eat(|kind| matches!(kind, TokenKind::LParen)) {
            let parts = self.parse_bind_pattern_list()?;
            let ty = if self.eat(|kind| matches!(kind, TokenKind::Colon)) {
                Some(self.parse_type()?)
            } else {
                None
            };
            Some(BindPatternAst::Tuple { parts, ty })
        } else {
            self.parse_bind_pattern()
        }
    }

    fn parse_implicit_lambda(&mut self) -> Option<ExprNode> {
        let start = self.pos;
        let body = self.parse_block()?;
        let end = body.end;
        let span = body.ast.span;
        let node = self.add_expr_node(start, end, SyntaxKind::Expr);
        Some(ExprNode {
            ast: ExprAst {
                kind: ExprKindAst::Lambda {
                    type_params: Vec::new(),
                    params: None,
                    body: Box::new(body.ast),
                },
                span,
            },
            node,
            start,
            end,
        })
    }

    fn lambda_has_arrow(&mut self) -> bool {
        self.skip_trivia();
        if !self.at_raw(|kind| matches!(kind, TokenKind::LBrace)) {
            return false;
        }
        let mut brace_depth = 0i32;
        let mut paren_depth = 0i32;
        let mut bracket_depth = 0i32;
        let mut index = self.pos;
        while let Some(token) = self.tokens.get(index) {
            match token.kind {
                TokenKind::LBrace => brace_depth += 1,
                TokenKind::RBrace => {
                    brace_depth -= 1;
                    if brace_depth == 0 {
                        return false;
                    }
                }
                TokenKind::LParen => paren_depth += 1,
                TokenKind::RParen => {
                    paren_depth -= 1;
                    if paren_depth < 0 {
                        return false;
                    }
                }
                TokenKind::LBracket => bracket_depth += 1,
                TokenKind::RBracket => {
                    bracket_depth -= 1;
                    if bracket_depth < 0 {
                        return false;
                    }
                }
                TokenKind::FatArrow
                    if brace_depth == 1 && paren_depth == 0 && bracket_depth == 0 =>
                {
                    return true;
                }
                TokenKind::Eof => return false,
                _ => {}
            }
            index += 1;
        }
        false
    }

    fn skip_trivia_from(&self, mut index: usize) -> usize {
        while let Some(token) = self.tokens.get(index) {
            if matches!(
                &token.kind,
                TokenKind::Whitespace | TokenKind::Newline | TokenKind::Comment
            ) {
                index += 1;
            } else {
                break;
            }
        }
        index
    }

    fn parse_prop(&mut self) -> Option<PropAst> {
        self.parse_prop_iff()
    }

    fn parse_prop_iff(&mut self) -> Option<PropAst> {
        let mut lhs = self.parse_prop_implies()?;
        while self.eat(|kind| matches!(kind, TokenKind::Iff)) {
            let rhs = self.parse_prop_implies()?;
            lhs = PropAst::Iff(Box::new(lhs), Box::new(rhs));
        }
        Some(lhs)
    }

    fn parse_prop_implies(&mut self) -> Option<PropAst> {
        let lhs = self.parse_prop_or()?;
        if self.eat(|kind| matches!(kind, TokenKind::Implies)) {
            let rhs = self.parse_prop_implies()?;
            Some(PropAst::Implies(Box::new(lhs), Box::new(rhs)))
        } else {
            Some(lhs)
        }
    }

    fn parse_prop_or(&mut self) -> Option<PropAst> {
        let mut lhs = self.parse_prop_and()?;
        while self.eat(|kind| matches!(kind, TokenKind::Or)) {
            let rhs = self.parse_prop_and()?;
            lhs = PropAst::Or(Box::new(lhs), Box::new(rhs));
        }
        Some(lhs)
    }

    fn parse_prop_and(&mut self) -> Option<PropAst> {
        let mut lhs = self.parse_prop_not()?;
        while self.eat(|kind| matches!(kind, TokenKind::And)) {
            let rhs = self.parse_prop_not()?;
            lhs = PropAst::And(Box::new(lhs), Box::new(rhs));
        }
        Some(lhs)
    }

    fn parse_prop_not(&mut self) -> Option<PropAst> {
        if self.eat(|kind| matches!(kind, TokenKind::Not)) {
            // Canonical form: `¬<p>` (propositions use angle brackets).
            // `¬(p)` / `¬p` remain accepted for compatibility.
            if self.at(|kind| matches!(kind, TokenKind::Lt)) {
                let inner = self.parse_angle_prop()?;
                return Some(PropAst::Not(Box::new(inner)));
            }
            let inner = self.parse_prop_not()?;
            Some(PropAst::Not(Box::new(inner)))
        } else {
            self.parse_prop_atom()
        }
    }

    fn try_parse_custom_prop(&mut self) -> Option<PropAst> {
        let save = self.pos;
        let diag_len = self.diags.len();
        let result = self.parse_custom_prop_inner();
        if result.is_none() {
            self.pos = save;
            self.diags.truncate(diag_len);
        }
        result
    }

    fn parse_custom_prop_inner(&mut self) -> Option<PropAst> {
        self.skip_trivia();
        let (name, name_span) = self.parse_qualified_name()?;
        let next = self.tokens.get(self.pos)?;
        if !matches!(next.kind, TokenKind::Lt) || next.span.start != name_span.end {
            return None;
        }
        self.pos += 1;
        let mut args = Vec::new();
        self.skip_trivia();
        if !self.at(|kind| matches!(kind, TokenKind::Gt)) {
            loop {
                args.push(self.parse_prop_expr()?);
                if !self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                    break;
                }
                if self.at(|kind| matches!(kind, TokenKind::Gt)) {
                    break;
                }
            }
        }
        if !self.eat(|kind| matches!(kind, TokenKind::Gt)) {
            return None;
        }
        Some(PropAst::Custom { name, args })
    }

    fn parse_angle_prop(&mut self) -> Option<PropAst> {
        if !self.eat(|kind| matches!(kind, TokenKind::Lt)) {
            return None;
        }
        let mut prop = self.parse_prop()?;
        while self.eat(|kind| matches!(kind, TokenKind::Comma)) {
            if self.at(|kind| matches!(kind, TokenKind::Gt)) {
                break;
            }
            let next = self.parse_prop()?;
            prop = PropAst::And(Box::new(prop), Box::new(next));
        }
        if !self.expect(
            |kind| matches!(kind, TokenKind::Gt),
            "E-PARSE-EXPECTED-GT",
            "命题后期望 `>`",
        ) {
            return None;
        }
        Some(prop)
    }

    fn eat_op(&mut self) -> Option<String> {
        self.skip_trivia();
        if let Some(Token {
            kind: TokenKind::Op(name),
            ..
        }) = self.tokens.get(self.pos)
        {
            let name = name.clone();
            self.pos += 1;
            return Some(name);
        }
        None
    }

    fn parse_prop_atom(&mut self) -> Option<PropAst> {
        self.skip_trivia();
        // Predicate parameter application: `P(t)` where `P` is bound by `∀@P`.
        if let Some(Token {
            kind: TokenKind::Ident(name),
            ..
        }) = self.tokens.get(self.pos)
        {
            if self.prop_binders.iter().any(|binder| binder == name) {
                let next = self.skip_trivia_from(self.pos + 1);
                if self
                    .tokens
                    .get(next)
                    .is_some_and(|token| matches!(token.kind, TokenKind::LParen))
                {
                    let name = name.clone();
                    self.pos += 1;
                    let args = self.parse_prop_call_args()?;
                    return Some(PropAst::Custom { name, args });
                }
            }
        }
        let quantifier = if self.eat(|kind| matches!(kind, TokenKind::Forall)) {
            Some((true, false))
        } else if self.eat(|kind| matches!(kind, TokenKind::Exists)) {
            Some((false, self.eat(|kind| matches!(kind, TokenKind::Bang))))
        } else {
            None
        };
        if let Some((is_forall, unique)) = quantifier {
            let prop_param = self.eat(|kind| matches!(kind, TokenKind::At));
            let (name, _, _) = self.parse_ident()?;
            if prop_param {
                if !self.expect(
                    |kind| matches!(kind, TokenKind::Dot),
                    "E-PARSE-EXPECTED-DOT",
                    "命题参数量词后期望 `.`",
                ) {
                    return None;
                }
                let body = {
                    // While parsing the body, `P` may be applied to terms:
                    // `P(Zero)`, `P(Succ(n))`, etc.
                    self.prop_binders.push(name.clone());
                    let body = self.parse_prop();
                    self.prop_binders.pop();
                    body?
                };
                return Some(if is_forall {
                    PropAst::ForallProp {
                        name,
                        body: Box::new(body),
                    }
                } else {
                    PropAst::ExistsProp {
                        name,
                        body: Box::new(body),
                    }
                });
            }
            let mut names = vec![name];
            if self.at(|kind| matches!(kind, TokenKind::Colon)) {
                let span = self.tokens[self.pos].span;
                self.diags.push(
                    Diagnostic::error(
                        "E-QUANTIFIER-TYPE",
                        "量词绑定不能写类型；请写成 `∀ n. (n : Nat) → P`",
                    )
                    .with_span(span),
                );
                self.pos += 1;
                let _ = self.parse_type()?;
            }
            while self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                let (next, _, next_span) = self.parse_ident()?;
                names.push(next);
                if self.at(|kind| matches!(kind, TokenKind::Colon)) {
                    self.diags.push(
                        Diagnostic::error(
                            "E-QUANTIFIER-TYPE",
                            "量词绑定不能写类型；请写成 `∀ n. (n : Nat) → P`",
                        )
                        .with_span(next_span),
                    );
                    self.pos += 1;
                    let _ = self.parse_type()?;
                }
            }
            if !self.expect(
                |kind| matches!(kind, TokenKind::Dot),
                "E-PARSE-EXPECTED-DOT",
                "量词绑定后期望 `.`",
            ) {
                return None;
            }
            let mut body = self.parse_prop()?;
            if unique {
                if is_forall || names.len() != 1 {
                    self.diags.push(
                        Diagnostic::error("E-QUANTIFIER-UNIQUE", "`∃!` 只支持单个绑定变量")
                            .with_span(
                                self.tokens
                                    .get(self.pos.saturating_sub(1))
                                    .map(|t| t.span)
                                    .unwrap_or_else(|| self.span_range(0, self.pos)),
                            ),
                    );
                } else {
                    let name = names.remove(0);
                    return Some(PropAst::ExistsUnique {
                        name,
                        body: Box::new(body),
                    });
                }
            }
            for binder in names.into_iter().rev() {
                body = if is_forall {
                    PropAst::Forall {
                        name: binder,
                        body: Box::new(body),
                    }
                } else {
                    PropAst::Exists {
                        name: binder,
                        body: Box::new(body),
                    }
                };
            }
            return Some(body);
        }

        if self.at(|kind| matches!(kind, TokenKind::Lt)) {
            return self.parse_angle_prop();
        }

        if self.eat(|kind| matches!(kind, TokenKind::LParen)) {
            let inner = self.in_nesting(|parser| parser.parse_prop())?;
            if !self.expect(
                |kind| matches!(kind, TokenKind::RParen),
                "E-PARSE-EXPECTED-RPAREN",
                "命题表达式后期望 `)`",
            ) {
                return None;
            }
            return Some(inner);
        }

        if let Some(custom) = self.try_parse_custom_prop() {
            return Some(custom);
        }

        if self.eat(|kind| matches!(kind, TokenKind::True)) {
            return Some(PropAst::True);
        }
        if self.eat(|kind| matches!(kind, TokenKind::False)) {
            return Some(PropAst::False);
        }

        let lhs = self.parse_prop_expr()?;
        if let Some(op) = self.eat_op() {
            let rhs = self.parse_prop_expr()?;
            return Some(PropAst::Custom {
                name: op,
                args: vec![lhs, rhs],
            });
        }
        if let Some(op) = self.eat_relation() {
            let rhs = self.parse_prop_expr()?;
            return Some(PropAst::Rel { op, lhs, rhs });
        }
        // Membership: `x ∈ a`. Lowered by the container type at lowering time,
        // so the prover sees the same atom as `myMem<...>` / `listMem<...>`.
        if self.eat(|kind| matches!(kind, TokenKind::In)) {
            let rhs = self.parse_prop_expr()?;
            return Some(PropAst::In {
                elem: lhs,
                set: rhs,
            });
        }
        if self.eat(|kind| matches!(kind, TokenKind::Colon)) {
            if self.eat(|kind| matches!(kind, TokenKind::Hash)) {
                let (name, _, ty_span) = self.parse_ident()?;
                if self.at(|kind| matches!(kind, TokenKind::LBracket)) {
                    self.diags.push(
                        Diagnostic::error(
                            "E-TYPE-CODE-COMPLEX",
                            "`#T` 类型码目前只支持简单类型名（不支持泛型实参）",
                        )
                        .with_span(ty_span),
                    );
                    return None;
                }
                let ty = TypeAst {
                    kind: TypeKindAst::Named(name, Vec::new()),
                    span: ty_span,
                };
                return Some(PropAst::HasCode { expr: lhs, ty });
            }
            let ty = self.parse_type()?;
            return Some(PropAst::TypeOf { expr: lhs, ty });
        }
        if self.eat(|kind| matches!(kind, TokenKind::Is)) {
            let target_span = self.tokens[self.pos.saturating_sub(1)].span;
            let target = self.parse_is_target()?;
            return Some(match target {
                IsTargetAst::Bool(value) => PropAst::Rel {
                    op: RelOp::Eq,
                    lhs,
                    rhs: ExprAst {
                        kind: ExprKindAst::Bool(value),
                        span: target_span,
                    },
                },
                IsTargetAst::Named { name, parts } if parts.is_empty() => PropAst::TypeOf {
                    expr: lhs,
                    ty: TypeAst {
                        kind: TypeKindAst::Named(name, Vec::new()),
                        span: target_span,
                    },
                },
                _ => {
                    self.error("E-IS-PROP-BINDING", "命题中的 `is` 不能绑定解构变量");
                    return None;
                }
            });
        }

        if let ExprKindAst::Var(name) = lhs.kind {
            return Some(PropAst::Atom(name));
        }

        self.error("E-PARSE-EXPECTED-PROP", "期望命题");
        None
    }

    fn eat_relation(&mut self) -> Option<RelOp> {
        if self.eat(|kind| matches!(kind, TokenKind::Eq)) {
            Some(RelOp::Eq)
        } else if self.eat(|kind| matches!(kind, TokenKind::NotEq)) {
            Some(RelOp::Ne)
        } else if self.eat(|kind| matches!(kind, TokenKind::Lt)) {
            Some(RelOp::Lt)
        } else if self.eat(|kind| matches!(kind, TokenKind::Gt)) {
            Some(RelOp::Gt)
        } else if self.eat(|kind| matches!(kind, TokenKind::Le)) {
            Some(RelOp::Le)
        } else if self.eat(|kind| matches!(kind, TokenKind::Ge)) {
            Some(RelOp::Ge)
        } else {
            None
        }
    }

    fn parse_prop_expr(&mut self) -> Option<ExprAst> {
        self.parse_prop_add()
    }

    fn parse_prop_add(&mut self) -> Option<ExprAst> {
        let mut lhs = self.parse_prop_mul()?;
        loop {
            let op = if self.eat(|kind| matches!(kind, TokenKind::Plus)) {
                Some(BinOp::Add)
            } else if self.eat(|kind| matches!(kind, TokenKind::Minus)) {
                Some(BinOp::Sub)
            } else {
                None
            };
            let Some(op) = op else {
                break;
            };
            let rhs = self.parse_prop_mul()?;
            lhs = self.make_binop(op, lhs, rhs);
        }
        Some(lhs)
    }

    fn parse_prop_mul(&mut self) -> Option<ExprAst> {
        let mut lhs = self.parse_prop_primary()?;
        loop {
            let op = if self.eat(|kind| matches!(kind, TokenKind::Star)) {
                Some(BinOp::Mul)
            } else if self.eat(|kind| matches!(kind, TokenKind::Slash)) {
                Some(BinOp::Div)
            } else if self.eat(|kind| matches!(kind, TokenKind::Percent)) {
                Some(BinOp::Mod)
            } else {
                None
            };
            let Some(op) = op else {
                break;
            };
            let rhs = self.parse_prop_primary()?;
            lhs = self.make_binop(op, lhs, rhs);
        }
        Some(lhs)
    }

    fn parse_prop_call_args(&mut self) -> Option<Vec<ExprAst>> {
        if !self.expect(
            |kind| matches!(kind, TokenKind::LParen),
            "E-PARSE-EXPECTED-LPAREN",
            "实参列表后期望 `(`",
        ) {
            return None;
        }
        let mut args = Vec::new();
        if !self.at(|kind| matches!(kind, TokenKind::RParen)) {
            loop {
                args.push(self.parse_prop_expr()?);
                if !self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                    break;
                }
                if self.at(|kind| matches!(kind, TokenKind::RParen)) {
                    break;
                }
            }
        }
        if !self.expect(
            |kind| matches!(kind, TokenKind::RParen),
            "E-PARSE-EXPECTED-RPAREN",
            "实参列表后期望 `)`",
        ) {
            return None;
        }
        Some(args)
    }

    fn parse_prop_primary(&mut self) -> Option<ExprAst> {
        self.skip_trivia();
        let token = self.tokens.get(self.pos)?.clone();
        match token.kind {
            // lambdas are expressions: allow them inside propositions and
            // term arguments (`{ $ != 0 }`, `{ it => it > 0 }`).
            TokenKind::LBrace => Some(self.parse_lambda_expr()?.ast),
            TokenKind::Minus => {
                self.pos += 1;
                let inner = self.parse_prop_primary()?;
                let zero = ExprAst {
                    kind: ExprKindAst::Nat(0),
                    span: token.span,
                };
                Some(self.make_binop(BinOp::Sub, zero, inner))
            }
            TokenKind::Nat(value) => {
                self.pos += 1;
                Some(ExprAst {
                    kind: ExprKindAst::Nat(value),
                    span: token.span,
                })
            }
            TokenKind::Rat(value) => {
                self.pos += 1;
                Some(ExprAst {
                    kind: ExprKindAst::Rat(value),
                    span: token.span,
                })
            }
            TokenKind::Str(value) => {
                self.pos += 1;
                Some(ExprAst {
                    kind: ExprKindAst::Str(value),
                    span: token.span,
                })
            }
            TokenKind::True => {
                self.pos += 1;
                Some(ExprAst {
                    kind: ExprKindAst::Bool(true),
                    span: token.span,
                })
            }
            TokenKind::False => {
                self.pos += 1;
                Some(ExprAst {
                    kind: ExprKindAst::Bool(false),
                    span: token.span,
                })
            }
            TokenKind::Ident(name) => {
                self.pos += 1;
                let mut name = name;
                while self.eat(|kind| matches!(kind, TokenKind::ColonColon)) {
                    let (segment, _, _) = self.parse_ident()?;
                    name.push('.');
                    name.push_str(&segment);
                }
                let mut expr = ExprAst {
                    kind: ExprKindAst::Var(name.clone()),
                    span: token.span,
                };
                let mut callee = Some(name);
                loop {
                    self.skip_trivia();
                    if self.at(|kind| matches!(kind, TokenKind::LParen)) {
                        let args = self.parse_prop_call_args()?;
                        let call = callee.take()?;
                        expr = ExprAst {
                            kind: ExprKindAst::Call {
                                callee: call,
                                type_args: Vec::new(),
                                args,
                            },
                            span: token.span,
                        };
                    } else if self.eat(|kind| matches!(kind, TokenKind::Dot)) {
                        let (member, _, _) = self.parse_ident()?;
                        callee = None;
                        if self.at(|kind| matches!(kind, TokenKind::LParen)) {
                            let args = self.parse_prop_call_args()?;
                            expr = ExprAst {
                                kind: ExprKindAst::MethodCall {
                                    receiver: Box::new(expr),
                                    method: member,
                                    args,
                                },
                                span: token.span,
                            };
                        } else {
                            expr = ExprAst {
                                kind: ExprKindAst::Field {
                                    receiver: Box::new(expr),
                                    name: member,
                                },
                                span: token.span,
                            };
                        }
                    } else {
                        break;
                    }
                }
                Some(expr)
            }
            TokenKind::Dollar => {
                self.pos += 1;
                Some(ExprAst {
                    kind: ExprKindAst::Dollar,
                    span: token.span,
                })
            }
            TokenKind::DollarIndex(index) => {
                self.pos += 1;
                Some(ExprAst {
                    kind: ExprKindAst::ParamRef(index),
                    span: token.span,
                })
            }
            TokenKind::LParen => {
                self.pos += 1;
                let inner = self.parse_prop_expr()?;
                if !self.expect(
                    |kind| matches!(kind, TokenKind::RParen),
                    "E-PARSE-EXPECTED-RPAREN",
                    "命题表达式后期望 `)`",
                ) {
                    return None;
                }
                Some(inner)
            }
            _ => {
                self.diags.push(
                    Diagnostic::error("E-PARSE-EXPECTED-PROP-EXPR", "期望命题表达式")
                        .with_span(token.span),
                );
                None
            }
        }
    }

    fn make_binop(&self, op: BinOp, lhs: ExprAst, rhs: ExprAst) -> ExprAst {
        let span = lhs.span.merge(rhs.span);
        ExprAst {
            kind: ExprKindAst::BinOp {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            },
            span,
        }
    }

    fn parse_block(&mut self) -> Option<ExprNode> {
        let start = self.pos;
        self.pos += 1; // `{`

        let mut errors = Vec::new();
        let stmts = self.in_block_scope(|parser| parser.parse_statements(&mut errors))?;
        if !self.expect(
            |kind| matches!(kind, TokenKind::RBrace),
            "E-PARSE-EXPECTED-RBRACE",
            "块后期望 `}`",
        ) {
            return None;
        }

        let end = self.pos;
        let span = self.span_range(start, end);
        let node = self.add_node(
            SyntaxKind::Expr,
            span,
            self.children_with_errors(start, end, &errors),
        );
        Some(ExprNode {
            ast: ExprAst {
                kind: ExprKindAst::Block(stmts),
                span,
            },
            node,
            start,
            end,
        })
    }

    fn parse_statements(
        &mut self,
        errors: &mut Vec<(usize, usize, NodeId)>,
    ) -> Option<Vec<StmtAst>> {
        let mut stmts = Vec::new();
        loop {
            self.skip_trivia();
            if self.at_raw(|kind| matches!(kind, TokenKind::RBrace)) || self.at_eof() {
                break;
            }
            if self.eat_separator() {
                continue;
            }

            let stmt_start = self.pos;
            match self.parse_one_statement() {
                Some(stmt) => stmts.push(stmt),
                None => {
                    let end = self.recover_statement(stmt_start);
                    if end > stmt_start {
                        let span = self.span_range(stmt_start, end);
                        let node = self.add_node(
                            SyntaxKind::Error,
                            span,
                            self.raw_children(stmt_start, end),
                        );
                        self.recovered_errors += 1;
                        errors.push((stmt_start, end, node));
                    }
                    continue;
                }
            }

            // `skip_trivia` inside `parse_one_statement` may already have
            // consumed the newline after this statement; only require a
            // separator when the next token is not the closing brace.
            self.skip_trivia();
            if self.at_raw(|kind| matches!(kind, TokenKind::RBrace)) || self.at_eof() {
                break;
            }
            if self.eat_separator() {
                continue;
            }
            self.skip_trivia();
            if self.at_raw(|kind| matches!(kind, TokenKind::RBrace)) || self.at_eof() {
                break;
            }
            self.error("E-PARSE-EXPECTED-SEPARATOR", "语句之间需要换行或 `;`");
            if !self.at_raw(|kind| matches!(kind, TokenKind::RBrace)) {
                self.pos += 1;
            }
        }
        Some(stmts)
    }

    fn parse_obtain_statement(&mut self) -> Option<StmtAst> {
        let start = self.pos;
        self.pos += 1; // `obtain`
        let (name, _, _) = self.parse_ident()?;
        let (from_kw, _, _) = self.parse_ident()?;
        if from_kw != "from" {
            self.error("E-PARSE-EXPECTED-FROM", "`obtain x` 后期望 `from`");
            return None;
        }
        let from = self.parse_prop()?;
        let (proving_kw, _, _) = self.parse_ident()?;
        if proving_kw != "proving" {
            self.error(
                "E-PARSE-EXPECTED-PROVING",
                "`obtain x from P` 后期望 `proving`",
            );
            return None;
        }
        let target = self.parse_prop()?;
        if !self.eat(|kind| matches!(kind, TokenKind::With)) {
            self.error(
                "E-PARSE-EXPECTED-WITH",
                "`obtain x from P proving Q` 后期望 `with`",
            );
            return None;
        }
        let body = self.parse_proof_block()?;
        let span = self.span_range(start, self.pos);
        Some(StmtAst::Obtain {
            name,
            from,
            target,
            body,
            span,
        })
    }

    fn parse_one_statement(&mut self) -> Option<StmtAst> {
        if let Some(Token {
            kind: TokenKind::Ident(name),
            ..
        }) = self.tokens.get(self.pos)
        {
            if name == "obtain" {
                return self.parse_obtain_statement();
            }
        }
        if self.at_raw(|kind| matches!(kind, TokenKind::Var)) {
            return Some(StmtAst::Var(self.parse_var()?));
        }
        // Bare binding inside `do`/blocks (SINGLE-EXPR D-S8): `x = e`,
        // `x: T = e`, `(a, b) = e`, `x <- action` without the `var` keyword.
        // Only fires when the statement is a pattern followed by `=`/`<` with
        // no operator in between, so ordinary equality statements are safe.
        // Keyword-led statements (axiom/fun/∃/∴/#) win over bare bindings.
        let bare_blocked = matches!(
            self.tokens.get(self.pos).map(|t| &t.kind),
            Some(
                TokenKind::Axiom
                    | TokenKind::Fun
                    | TokenKind::Exists
                    | TokenKind::Forall
                    | TokenKind::Therefore
                    | TokenKind::Because
                    | TokenKind::Hash
                    | TokenKind::If
                    | TokenKind::When
                    | TokenKind::Var
                    | TokenKind::Do
                    | TokenKind::LBrace
            )
        );
        if !bare_blocked && self.bare_binding_ahead() {
            return Some(StmtAst::Var(self.parse_var_bare()?));
        }
        if self.at_raw(|kind| matches!(kind, TokenKind::Fun)) {
            let (_, fun) = self.parse_fun_decl(false, false, false, false)?;
            return Some(StmtAst::Fun(fun));
        }
        if self.at_raw(|kind| matches!(kind, TokenKind::Axiom)) {
            let start = self.pos;
            self.pos += 1;
            let prop = self.parse_prop()?;
            let span = self.span_range(start, self.pos);
            return Some(StmtAst::Axiom { prop, span });
        }
        if self.at_raw(|kind| matches!(kind, TokenKind::Exists)) {
            return self.parse_witness_statement();
        }
        if self.at_raw(|kind| matches!(kind, TokenKind::Therefore)) {
            let start = self.pos;
            self.pos += 1;
            let conclusion = self.parse_prop()?;
            let span = self.span_range(start, self.pos);
            return Some(StmtAst::Assert { conclusion, span });
        }
        if self.at_raw(|kind| matches!(kind, TokenKind::Hash)) {
            let start = self.pos;
            self.pos += 1;
            let name_span = self
                .tokens
                .get(self.pos)
                .map(|token| token.span)
                .unwrap_or_else(|| self.span_range(start, self.pos));
            let (name, _, _) = if self.eat(|kind| matches!(kind, TokenKind::Apply)) {
                ("apply".to_string(), 0, name_span)
            } else {
                self.parse_ident()?
            };
            if !self.expect(
                |kind| matches!(kind, TokenKind::LBracket),
                "E-PARSE-EXPECTED-LBRACKET",
                "策略名后期望 `[`",
            ) {
                return None;
            }
            let prop = self.parse_prop()?;
            if !self.expect(
                |kind| matches!(kind, TokenKind::RBracket),
                "E-PARSE-EXPECTED-RBRACKET",
                "策略命题后期望 `]`",
            ) {
                return None;
            }
            let occurrence = if self.eat(|kind| matches!(kind, TokenKind::At)) {
                let token = self.tokens.get(self.pos)?.clone();
                match token.kind {
                    TokenKind::Nat(value) => {
                        self.pos += 1;
                        Some(value as u32)
                    }
                    _ => {
                        self.diags.push(
                            Diagnostic::error("E-PARSE-EXPECTED-NAT", "`@` 后期望出现次数")
                                .with_span(token.span),
                        );
                        return None;
                    }
                }
            } else {
                None
            };
            let span = self.span_range(start, self.pos);
            return Some(StmtAst::Strategy {
                name,
                prop,
                occurrence,
                span,
            });
        }
        if self.at_raw(|kind| matches!(kind, TokenKind::If)) && self.bracket_statement_ahead() {
            return self.parse_if_proof();
        }
        if self.at_raw(|kind| matches!(kind, TokenKind::When)) && self.bracket_statement_ahead() {
            return self.parse_when_proof();
        }
        if self.at_raw(|kind| matches!(kind, TokenKind::Because)) {
            return self.parse_because_statement();
        }
        Some(StmtAst::Expr(self.parse_expr()?.ast))
    }

    /// Three-part proof chain (SINGLE-EXPR §6):
    /// `∵ form | premise, ... ∴ conclusion`.
    /// A `|` separates the form from the premises; the premise list may be
    /// empty (`∵ form | ∴ conclusion`). The legacy two-part `∵ p ∴ q` form is
    /// still accepted during the migration window and mapped to
    /// `form = None, premises = [p]` (it is removed in phase three).
    fn parse_because_statement(&mut self) -> Option<StmtAst> {
        let start = self.pos;
        self.pos += 1; // `∵`
        let first = self.parse_prop()?;
        let (form, premises) = if self.eat(|kind| matches!(kind, TokenKind::Pipe)) {
            let mut premises = Vec::new();
            self.skip_newlines();
            while !self.at(|kind| matches!(kind, TokenKind::Therefore)) {
                if self.at(|kind| matches!(kind, TokenKind::Pipe)) {
                    self.error("E-PARSE-EXTRA-PIPE", "`∵` 三段式只允许一个 `|`");
                    return None;
                }
                premises.push(self.parse_prop()?);
                if !self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                    break;
                }
                self.skip_newlines();
            }
            (Some(first), premises)
        } else if self.eat(|kind| matches!(kind, TokenKind::Comma)) {
            // Legacy: `∵ form, p1, p2 ∴ q`.
            let mut premises = Vec::new();
            self.skip_newlines();
            while !self.at(|kind| matches!(kind, TokenKind::Therefore)) {
                premises.push(self.parse_prop()?);
                if !self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                    break;
                }
                self.skip_newlines();
            }
            (Some(first), premises)
        } else {
            // Legacy two-part: `∵ p ∴ q`.
            (None, vec![first])
        };
        self.skip_newlines();
        if !self.expect(
            |kind| matches!(kind, TokenKind::Therefore),
            "E-PARSE-EXPECTED-THEREFORE",
            "`∵` 后需要 `∴`",
        ) {
            return None;
        }
        let conclusion = self.parse_prop()?;
        let span = self.span_range(start, self.pos);
        Some(StmtAst::Prove {
            form,
            premises,
            conclusion,
            span,
        })
    }

    fn parse_witness_statement(&mut self) -> Option<StmtAst> {
        let start = self.pos;
        self.pos += 1; // `∃`
        let saved_stop = self.stop_at_dot;
        self.stop_at_dot = true;
        let mut bindings = Vec::new();
        loop {
            let (name, _, _) = match self.parse_ident() {
                Some(ident) => ident,
                None => {
                    self.stop_at_dot = saved_stop;
                    return None;
                }
            };
            if !self.expect(
                |kind| matches!(kind, TokenKind::Eq),
                "E-PARSE-EXPECTED-EQ",
                "存在见证后期望 `=`",
            ) {
                self.stop_at_dot = saved_stop;
                return None;
            }
            let Some(value) = self.parse_expr() else {
                self.stop_at_dot = saved_stop;
                return None;
            };
            bindings.push((name, value.ast));
            if !self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                break;
            }
        }
        self.stop_at_dot = saved_stop;
        if !self.expect(
            |kind| matches!(kind, TokenKind::Dot),
            "E-PARSE-EXPECTED-DOT",
            "存在见证列表后期望 `.`",
        ) {
            return None;
        }
        // The witness body may start on the next line:
        //   ∃ x = 1 .
        //     x = 1
        self.skip_newlines();
        let body = self.parse_prop()?;
        let span = self.span_range(start, self.pos);
        Some(StmtAst::Witness {
            bindings,
            body,
            span,
        })
    }

    fn bracket_statement_ahead(&mut self) -> bool {
        let save = self.pos;
        self.pos += 1;
        self.skip_trivia();
        let result = self.at_raw(|kind| matches!(kind, TokenKind::LBracket));
        self.pos = save;
        result
    }

    fn parse_proof_block(&mut self) -> Option<Vec<StmtAst>> {
        if !self.expect(
            |kind| matches!(kind, TokenKind::LBrace),
            "E-PARSE-EXPECTED-LBRACE",
            "证明分支后期望 `{`",
        ) {
            return None;
        }
        let mut errors = Vec::new();
        let stmts = self.in_block_scope(|parser| parser.parse_statements(&mut errors))?;
        if !self.expect(
            |kind| matches!(kind, TokenKind::RBrace),
            "E-PARSE-EXPECTED-RBRACE",
            "证明分支后期望 `}`",
        ) {
            return None;
        }
        Some(stmts)
    }

    fn parse_if_proof(&mut self) -> Option<StmtAst> {
        let start = self.pos;
        self.pos += 1;
        if !self.expect(
            |kind| matches!(kind, TokenKind::LBracket),
            "E-PARSE-EXPECTED-LBRACKET",
            "`if` 证明语句后期望 `[`",
        ) {
            return None;
        }
        let cond = self.parse_prop()?;
        if !self.expect(
            |kind| matches!(kind, TokenKind::RBracket),
            "E-PARSE-EXPECTED-RBRACKET",
            "`if[...]` 条件后期望 `]`",
        ) {
            return None;
        }
        let then_block = self.parse_proof_block()?;
        let else_block = if self.eat(|kind| matches!(kind, TokenKind::Else)) {
            Some(self.parse_proof_block()?)
        } else {
            None
        };
        let span = self.span_range(start, self.pos);
        Some(StmtAst::IfProof {
            cond,
            then_block,
            else_block,
            span,
        })
    }

    fn parse_when_proof(&mut self) -> Option<StmtAst> {
        let start = self.pos;
        self.pos += 1;
        if !self.expect(
            |kind| matches!(kind, TokenKind::LBracket),
            "E-PARSE-EXPECTED-LBRACKET",
            "`when` 证明语句后期望 `[`",
        ) {
            return None;
        }
        let scrutinee = self.parse_prop()?;
        if !self.expect(
            |kind| matches!(kind, TokenKind::RBracket),
            "E-PARSE-EXPECTED-RBRACKET",
            "`when[...]` 命题后期望 `]`",
        ) {
            return None;
        }
        if !self.expect(
            |kind| matches!(kind, TokenKind::LBrace),
            "E-PARSE-EXPECTED-LBRACE",
            "`when[...]` 后期望 `{`",
        ) {
            return None;
        }
        let mut arms = Vec::new();
        loop {
            self.skip_trivia();
            while self.eat_separator() {
                self.skip_trivia();
            }
            if self.at_raw(|kind| matches!(kind, TokenKind::RBrace)) || self.at_eof() {
                break;
            }
            let arm_start = self.pos;
            let condition = self.parse_prop()?;
            if !self.expect(
                |kind| matches!(kind, TokenKind::Arrow),
                "E-PARSE-EXPECTED-ARROW",
                "分类讨论分支后期望 `->`",
            ) {
                return None;
            }
            let body = self.parse_proof_block()?;
            let span = self.span_range(arm_start, self.pos);
            arms.push(ProofArmAst {
                condition,
                body,
                span,
            });
        }
        if !self.expect(
            |kind| matches!(kind, TokenKind::RBrace),
            "E-PARSE-EXPECTED-RBRACE",
            "`when[...]` 后期望 `}`",
        ) {
            return None;
        }
        let span = self.span_range(start, self.pos);
        Some(StmtAst::WhenProof {
            scrutinee,
            arms,
            span,
        })
    }

    /// Recover to the next statement boundary inside a block. Returns the end
    /// token index of the skipped range. Newlines at nesting depth zero are
    /// statement boundaries; a closing brace is never consumed.
    fn recover_statement(&mut self, start: usize) -> usize {
        if self.pos > start && self.at_line_start(self.pos) {
            return self.pos;
        }
        if self.pos <= start {
            self.pos = start + 1;
        }

        let mut depth = 0usize;
        while let Some(token) = self.tokens.get(self.pos) {
            match token.kind {
                TokenKind::Eof | TokenKind::RBrace if depth == 0 => break,
                TokenKind::Newline | TokenKind::Semi if depth == 0 => break,
                TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                    depth = depth.saturating_sub(1);
                }
                _ => {}
            }
            self.pos += 1;
        }
        self.pos
    }

    /// True when the upcoming statement is `pattern [: type] (=|<-) expr`
    /// with no `var` keyword. Scans (without consuming) to the first
    /// top-level `=`, `<-`, `=>`, or other operator; only `=`/`<` count.
    fn bare_binding_ahead(&mut self) -> bool {
        self.skip_trivia();
        let mut index = self.pos;
        let mut paren = 0i32;
        let mut bracket = 0i32;
        while let Some(token) = self.tokens.get(index) {
            match token.kind {
                TokenKind::LParen => paren += 1,
                TokenKind::RParen => {
                    paren -= 1;
                    if paren < 0 {
                        return false;
                    }
                }
                TokenKind::LBracket => bracket += 1,
                TokenKind::RBracket => bracket -= 1,
                TokenKind::Eq if paren == 0 && bracket == 0 => return true,
                TokenKind::Lt if paren == 0 && bracket == 0 => {
                    // `<-` bind: next non-trivia must be `-`.
                    let mut next = index + 1;
                    while matches!(
                        self.tokens.get(next).map(|t| &t.kind),
                        Some(TokenKind::Whitespace | TokenKind::Comment)
                    ) {
                        next += 1;
                    }
                    return matches!(
                        self.tokens.get(next).map(|t| &t.kind),
                        Some(TokenKind::Minus)
                    );
                }
                TokenKind::FatArrow
                | TokenKind::Newline
                | TokenKind::Semi
                | TokenKind::RBrace
                | TokenKind::Eof
                    if paren == 0 && bracket == 0 =>
                {
                    return false;
                }
                TokenKind::Comma if paren == 0 && bracket == 0 => {
                    // `(a, b) = e` has paren>0 at the comma; a bare
                    // `x, y = e` is not a binding statement.
                    return false;
                }
                _ => {}
            }
            index += 1;
        }
        false
    }

    /// Parse a bare binding (no `var` keyword); mirrors `parse_var`.
    fn parse_var_bare(&mut self) -> Option<VarDeclAst> {
        let start = self.pos;
        self.skip_trivia();
        let mut pattern = None;
        let mut name = String::new();
        if self.eat(|kind| matches!(kind, TokenKind::LParen)) {
            let parts = self.parse_bind_pattern_list()?;
            pattern = Some(BindPatternAst::Tuple { parts, ty: None });
        } else {
            name = self.parse_ident()?.0;
        }
        let mut ty = if self.eat(|kind| matches!(kind, TokenKind::Colon)) {
            Some(self.parse_type()?)
        } else {
            None
        };
        if let Some(BindPatternAst::Tuple { ty: slot, .. }) = pattern.as_mut() {
            *slot = ty.take();
        }
        let bind = if self.eat(|kind| matches!(kind, TokenKind::Lt)) {
            if !self.expect(
                |kind| matches!(kind, TokenKind::Minus),
                "E-PARSE-EXPECTED-BIND-ARROW",
                "`<-` 中缺少 `-`",
            ) {
                return None;
            }
            true
        } else {
            false
        };
        if !bind
            && !self.expect(
                |kind| matches!(kind, TokenKind::Eq),
                "E-PARSE-EXPECTED-EQ",
                "绑定后期望 `=` 或 `<-`",
            )
        {
            return None;
        }
        let value = self.parse_expr()?;
        let span = self.span_range(start, value.end);
        Some(VarDeclAst {
            name,
            pattern,
            ty,
            bind,
            value: value.ast,
            span,
        })
    }

    fn parse_var(&mut self) -> Option<VarDeclAst> {
        let start = self.pos;
        self.pos += 1; // `var`
        self.skip_trivia();
        let mut pattern = None;
        let mut name = String::new();
        if self.eat(|kind| matches!(kind, TokenKind::LParen)) {
            let parts = self.parse_bind_pattern_list()?;
            pattern = Some(BindPatternAst::Tuple { parts, ty: None });
        } else {
            name = match self.tokens.get(self.pos).map(|token| &token.kind) {
                Some(TokenKind::Underscore) => {
                    self.pos += 1;
                    "_".to_string()
                }
                Some(TokenKind::Ident(name)) if name == "_" => {
                    self.pos += 1;
                    "_".to_string()
                }
                _ => self.parse_ident()?.0,
            };
        }
        let mut ty = if self.eat(|kind| matches!(kind, TokenKind::Colon)) {
            Some(self.parse_type()?)
        } else {
            None
        };
        if let Some(BindPatternAst::Tuple { ty: slot, .. }) = pattern.as_mut() {
            *slot = ty.take();
        }
        let bind = if self.eat(|kind| matches!(kind, TokenKind::Lt)) {
            if !self.expect(
                |kind| matches!(kind, TokenKind::Minus),
                "E-PARSE-EXPECTED-BIND-ARROW",
                "`<-` 中缺少 `-`",
            ) {
                return None;
            }
            true
        } else {
            false
        };
        if !bind
            && !self.expect(
                |kind| matches!(kind, TokenKind::Eq),
                "E-PARSE-EXPECTED-EQ",
                "`var` 后期望 `=` 或 `<-`",
            )
        {
            return None;
        }
        let value = self.parse_expr()?;
        let span = self.span_range(start, value.end);
        Some(VarDeclAst {
            name,
            pattern,
            ty,
            bind,
            value: value.ast,
            span,
        })
    }

    // ── helpers ─────────────────────────────────────────────────

    fn parse_is_target(&mut self) -> Option<IsTargetAst> {
        self.skip_trivia();
        if self.eat(|kind| matches!(kind, TokenKind::True)) {
            return Some(IsTargetAst::Bool(true));
        }
        if self.eat(|kind| matches!(kind, TokenKind::False)) {
            return Some(IsTargetAst::Bool(false));
        }
        if self.eat(|kind| matches!(kind, TokenKind::LParen)) {
            let parts = self.parse_bind_pattern_list()?;
            return Some(IsTargetAst::Tuple(parts));
        }
        let (name, _) = self.parse_qualified_name()?;
        let parts = if self.eat(|kind| matches!(kind, TokenKind::LParen)) {
            self.parse_bind_pattern_list()?
        } else {
            Vec::new()
        };
        Some(IsTargetAst::Named { name, parts })
    }

    fn parse_bind_pattern_list(&mut self) -> Option<Vec<BindPatternAst>> {
        let mut parts = Vec::new();
        if !self.at(|kind| matches!(kind, TokenKind::RParen)) {
            loop {
                parts.push(self.parse_bind_pattern()?);
                if !self.eat(|kind| matches!(kind, TokenKind::Comma)) {
                    break;
                }
                if self.at(|kind| matches!(kind, TokenKind::RParen)) {
                    break;
                }
            }
        }
        if !self.expect(
            |kind| matches!(kind, TokenKind::RParen),
            "E-PARSE-EXPECTED-RPAREN",
            "绑定模式后期望 `)`",
        ) {
            return None;
        }
        Some(parts)
    }

    fn parse_bind_pattern(&mut self) -> Option<BindPatternAst> {
        self.skip_trivia();
        let name = match self.tokens.get(self.pos).map(|token| &token.kind) {
            Some(TokenKind::Underscore) => {
                self.pos += 1;
                "_".to_string()
            }
            Some(TokenKind::Ident(name)) if name == "_" => {
                self.pos += 1;
                "_".to_string()
            }
            _ => self.parse_ident()?.0,
        };
        let ty = if self.eat(|kind| matches!(kind, TokenKind::Colon)) {
            Some(self.parse_type()?)
        } else {
            None
        };
        Some(BindPatternAst::Name { name, ty })
    }

    fn peek_binop(&mut self) -> Option<(BinOp, u8)> {
        self.skip_trivia();
        let kind = &self.tokens.get(self.pos)?.kind;
        Some(match kind {
            TokenKind::Star => (BinOp::Mul, 6),
            TokenKind::Slash => (BinOp::Div, 6),
            TokenKind::Percent => (BinOp::Mod, 6),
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
        self.add_node(kind, span, self.raw_children(start, end))
    }

    fn raw_children(&self, start: usize, end: usize) -> Vec<Element> {
        (start..end)
            .map(|index| Element::Token(TokenId(index as u32)))
            .collect()
    }

    /// Build children for a token range, replacing recovered sub-ranges with
    /// their `Error` CST nodes so the tree stays lossless.
    fn children_with_errors(
        &self,
        start: usize,
        end: usize,
        errors: &[(usize, usize, NodeId)],
    ) -> Vec<Element> {
        let mut children = Vec::new();
        let mut cursor = start;
        for (error_start, error_end, node) in errors {
            let error_start = (*error_start).clamp(start, end);
            let error_end = (*error_end).clamp(error_start, end);
            if error_start < cursor {
                continue;
            }
            for index in cursor..error_start {
                children.push(Element::Token(TokenId(index as u32)));
            }
            children.push(Element::Node(*node));
            cursor = error_end;
        }
        for index in cursor..end {
            children.push(Element::Token(TokenId(index as u32)));
        }
        children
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

    /// Skip tokens until the next top-level declaration and attach an `Error`
    /// CST node covering the skipped range.
    fn recover_error_node(&mut self, start: usize, root_children: &mut Vec<Element>) {
        let end = self.recover_top_level(start);
        if end > start {
            let span = self.span_range(start, end);
            let node = self.add_node(SyntaxKind::Error, span, self.raw_children(start, end));
            self.recovered_errors += 1;
            root_children.push(Element::Node(node));
        }
    }

    fn recover_top_level(&mut self, start: usize) -> usize {
        if self.pos <= start {
            self.pos = start + 1;
        }

        let mut depth = 0usize;
        while let Some(token) = self.tokens.get(self.pos) {
            if matches!(token.kind, TokenKind::Eof) {
                break;
            }
            if depth == 0
                && self.pos > start
                && declaration_start(&token.kind)
                && self.at_line_start(self.pos)
            {
                break;
            }
            match token.kind {
                TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                    depth = depth.saturating_sub(1);
                }
                _ => {}
            }
            self.pos += 1;
        }
        self.pos
    }

    fn at_line_start(&self, index: usize) -> bool {
        let mut cursor = index;
        while cursor > 0 {
            cursor -= 1;
            match self.tokens[cursor].kind {
                TokenKind::Whitespace | TokenKind::Comment => continue,
                TokenKind::Newline => return true,
                _ => return false,
            }
        }
        true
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

    fn parse_qualified_tail(&mut self, mut name: String) -> String {
        loop {
            let save = self.pos;
            self.skip_trivia();
            if !self.eat_raw(|kind| matches!(kind, TokenKind::ColonColon)) {
                self.pos = save;
                break;
            }
            self.skip_trivia();
            let is_ident = matches!(
                self.tokens.get(self.pos).map(|token| &token.kind),
                Some(TokenKind::Ident(_))
            );
            if !is_ident {
                self.pos = save;
                break;
            }
            let Some((segment, _, _)) = self.parse_ident() else {
                self.pos = save;
                break;
            };
            name.push('.');
            name.push_str(&segment);
        }
        name
    }

    fn parse_qualified_name(&mut self) -> Option<(String, Span)> {
        let (name, _, mut span) = self.parse_ident()?;
        let mut name = name;
        loop {
            let save = self.pos;
            self.skip_trivia();
            if !self.eat_raw(|kind| matches!(kind, TokenKind::ColonColon)) {
                self.pos = save;
                break;
            }
            self.skip_trivia();
            let is_ident = matches!(
                self.tokens.get(self.pos).map(|token| &token.kind),
                Some(TokenKind::Ident(_))
            );
            if !is_ident {
                self.pos = save;
                break;
            }
            let (segment, _, segment_span) = self.parse_ident()?;
            name.push('.');
            name.push_str(&segment);
            span = span.merge(segment_span);
        }
        Some((name, span))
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

    fn parse_decl_name(&mut self) -> Option<(String, usize, Span)> {
        self.skip_trivia();
        let token = self.tokens.get(self.pos)?.clone();
        match token.kind {
            TokenKind::True | TokenKind::False => {
                let name = if matches!(token.kind, TokenKind::True) {
                    "True".to_string()
                } else {
                    "False".to_string()
                };
                let index = self.pos;
                self.pos += 1;
                Some((name, index, token.span))
            }
            _ => self.parse_ident(),
        }
    }

    fn skip_trivia(&mut self) {
        while let Some(token) = self.tokens.get(self.pos) {
            match &token.kind {
                TokenKind::Whitespace | TokenKind::Comment => self.pos += 1,
                TokenKind::Newline if self.nesting > 0 || self.in_block == 0 => {
                    self.pos += 1;
                }
                _ => break,
            }
        }
    }

    /// Explain the most common cause of `E-PARSE-EXPECTED-EXPR`: a newline in
    /// a position where the grammar requires the expression on the same line.
    fn expected_expr_note(&self, index: usize) -> Option<String> {
        let mut cursor = index;
        let previous = loop {
            if cursor == 0 {
                return None;
            }
            cursor -= 1;
            let token = self.tokens.get(cursor)?;
            if !matches!(
                token.kind,
                TokenKind::Whitespace | TokenKind::Newline | TokenKind::Comment
            ) {
                break token;
            }
        };
        match previous.kind {
            TokenKind::Arrow => Some(
                "`->` 后必须紧跟同一行的表达式；需要多条语句时写成 `-> { ... }` 块。".to_string(),
            ),
            TokenKind::AmpAmp | TokenKind::PipePipe => {
                Some("`&&` / `||` 后必须紧跟同一行的表达式，不能直接换行。".to_string())
            }
            TokenKind::RParen => {
                let mut depth = 0usize;
                let mut open = None;
                for position in (0..cursor).rev() {
                    match &self.tokens[position].kind {
                        TokenKind::RParen => depth += 1,
                        TokenKind::LParen => {
                            if depth == 0 {
                                open = Some(position);
                                break;
                            }
                            depth -= 1;
                        }
                        _ => {}
                    }
                }
                let keyword = open.and_then(|position| {
                    (0..position).rev().find_map(|before| {
                        let token = &self.tokens[before];
                        match token.kind {
                            TokenKind::Whitespace | TokenKind::Newline | TokenKind::Comment => None,
                            _ => Some(token.kind.clone()),
                        }
                    })
                });
                if matches!(keyword, Some(TokenKind::If)) {
                    Some(
                        "`if (条件)` 后必须紧跟 `{` 或同一行表达式；换行会被当成缺少分支。"
                            .to_string(),
                    )
                } else {
                    Some("调用或括号表达式结束后不能靠换行继续写表达式。".to_string())
                }
            }
            _ => None,
        }
    }

    fn skip_newlines(&mut self) {
        while let Some(token) = self.tokens.get(self.pos) {
            match &token.kind {
                TokenKind::Whitespace | TokenKind::Comment | TokenKind::Newline => {
                    self.pos += 1;
                }
                _ => break,
            }
        }
    }

    fn skip_all_trivia(&mut self) {
        while let Some(token) = self.tokens.get(self.pos) {
            if matches!(
                &token.kind,
                TokenKind::Whitespace | TokenKind::Newline | TokenKind::Comment
            ) {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn at(&mut self, pred: impl Fn(&TokenKind) -> bool) -> bool {
        self.skip_trivia();
        self.at_raw(pred)
    }

    fn at_raw(&self, pred: impl Fn(&TokenKind) -> bool) -> bool {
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

    fn eat_raw(&mut self, pred: impl Fn(&TokenKind) -> bool) -> bool {
        if self.at_raw(pred) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn eat_separator(&mut self) -> bool {
        let mut eaten = false;
        while let Some(token) = self.tokens.get(self.pos) {
            if matches!(&token.kind, TokenKind::Newline | TokenKind::Semi) {
                self.pos += 1;
                eaten = true;
            } else {
                break;
            }
        }
        eaten
    }

    fn at_eof(&self) -> bool {
        self.tokens
            .get(self.pos)
            .map(|token| matches!(token.kind, TokenKind::Eof))
            .unwrap_or(true)
    }

    fn in_nesting<T>(&mut self, f: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        self.nesting += 1;
        let result = f(self);
        self.nesting -= 1;
        result
    }

    fn in_block_scope<T>(&mut self, f: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        self.in_block += 1;
        let result = f(self);
        self.in_block -= 1;
        result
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

    fn report_hkt(&mut self, span: Span) {
        if self.hkt_reported {
            return;
        }
        self.hkt_reported = true;
        self.diags.push(
            Diagnostic::error(
                "E-HKT-UNSUPPORTED",
                "当前语言不支持高阶类型（`F[_]` / `F[A]` 类型构造子）",
            )
            .with_span(span),
        );
    }

    fn report_rankn(&mut self, span: Span) {
        if self.rankn_reported {
            return;
        }
        self.rankn_reported = true;
        self.diags.push(
            Diagnostic::error(
                "E-RANK-N-UNSUPPORTED",
                "当前语言不支持 rank-N / 一等多态函数类型（`forall`）",
            )
            .with_span(span),
        );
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
        "Any" => Prim::Any,
        "Nothing" => Prim::Nothing,
        _ => return None,
    })
}

use serde::{Deserialize, Serialize};

use crate::{DefId, ExprId, Kind, PropId, Span, TypeId};

/// Resolved, typed, still sugar-preserving high-level IR.
#[derive(Default, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Hir {
    pub defs: Vec<Def>,
    pub exprs: Vec<Expr>,
}

impl Hir {
    pub fn add_expr(&mut self, kind: ExprKind, ty: TypeId, span: Span) -> ExprId {
        let id = ExprId(self.exprs.len() as u32);
        self.exprs.push(Expr { id, kind, ty, span });
        id
    }

    pub fn expr(&self, id: ExprId) -> &Expr {
        &self.exprs[id.index()]
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum Def {
    Fun(FunDef),
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FunKind {
    Normal,
    Root,
    Theorem,
    Opaque,
    Main,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FunDef {
    pub id: DefId,
    pub name: String,
    pub params: Vec<Param>,
    pub ret: TypeId,
    pub body: ExprId,
    pub span: Span,
    pub kind: FunKind,
    pub type_params: Vec<TypeParamDef>,
    pub pre: Vec<PropId>,
    pub post: Vec<PropId>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TypeParamDef {
    pub name: String,
    pub kind: Kind,
    pub constraint: Option<DefId>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Param {
    pub name: String,
    pub ty: TypeId,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Expr {
    pub id: ExprId,
    pub kind: ExprKind,
    pub ty: TypeId,
    pub span: Span,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum ExprKind {
    Str(String),
    Nat(u64),
    Rat(String),
    Bool(bool),
    Null,
    Lambda {
        params: Vec<Param>,
        body: ExprId,
    },
    Apply {
        func: ExprId,
        args: Vec<ExprId>,
    },
    Then {
        first: ExprId,
        rest: ExprId,
    },
    Pure {
        value: ExprId,
    },
    Bind {
        action: ExprId,
        param: String,
        rest: ExprId,
    },
    Inst {
        value: ExprId,
    },
    With {
        receiver: ExprId,
        body: ExprId,
        returns_receiver: bool,
    },
    Axiom {
        prop: PropId,
    },
    Prove {
        form: Option<PropId>,
        premises: Vec<PropId>,
        conclusion: PropId,
        proven: bool,
    },
    Assert {
        conclusion: PropId,
        proven: bool,
    },
    ProofIf {
        condition: PropId,
        then_branch: ExprId,
        else_branch: Option<ExprId>,
        proven: bool,
    },
    ProofWhen {
        condition: PropId,
        arms: Vec<(PropId, ExprId)>,
        proven: bool,
    },
    Strategy {
        name: String,
        prop: PropId,
        proven: bool,
    },
    Call {
        callee: Callee,
        args: Vec<ExprId>,
    },
    FunRef {
        def: DefId,
        type_args: Vec<TypeId>,
    },
    If {
        cond: ExprId,
        then_branch: ExprId,
        else_branch: Option<ExprId>,
    },
    BinOp {
        op: BinOp,
        lhs: ExprId,
        rhs: ExprId,
    },
    Struct {
        def: DefId,
        args: Vec<ExprId>,
    },
    Tuple(Vec<ExprId>),
    TupleIndex {
        value: ExprId,
        index: u32,
    },
    IsType {
        value: ExprId,
        ty: TypeId,
    },
    Field {
        receiver: ExprId,
        name: String,
    },
    MethodCall {
        receiver: ExprId,
        method: String,
        args: Vec<ExprId>,
        resolution: MethodResolution,
    },
    ToTrait {
        value: ExprId,
        trait_def: DefId,
        extensions: Vec<DefId>,
    },
    /// Extract the runtime dictionary from a first-class trait value.
    TraitDict {
        value: ExprId,
    },
    DictLit {
        trait_def: DefId,
        extensions: Vec<DefId>,
    },
    DictCall {
        dict: String,
        method: String,
        args: Vec<ExprId>,
    },
    When {
        scrutinee: ExprId,
        arms: Vec<Arm>,
    },
    VarDecl {
        name: String,
        value: ExprId,
    },
    Block {
        stmts: Vec<ExprId>,
        value: Option<ExprId>,
    },
    Var(String),
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum MethodResolution {
    /// A concrete extension function `fun T.m()`.
    Extension(DefId),
    /// A trait member, dispatched through the value's witness.
    Trait(DefId),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Arm {
    pub pattern: Pattern,
    pub guard: Option<ExprId>,
    pub body: ExprId,
    pub span: Span,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Binding {
    pub name: String,
    pub ty: TypeId,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum Pattern {
    /// `_` or `else`
    Wild,
    /// A name that does not resolve to a singleton constructor.
    Bind(String),
    /// A bare singleton constructor, e.g. `Red`.
    Ctor(DefId),
    /// `is Point(x, y)` — type test plus field bindings.
    Is {
        def: DefId,
        bindings: Vec<Binding>,
    },
    LitNat(u64),
    LitStr(String),
    LitBool(bool),
    /// `is T` — runtime type test without field bindings.
    IsType(TypeId),
    /// `is (a, b)` — runtime tuple test plus positional bindings.
    Tuple {
        bindings: Vec<Binding>,
    },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum Callee {
    Builtin(String),
    Def(DefId),
    /// Host-provided `@root` function, resolved by the backend registry.
    Root(String),
}

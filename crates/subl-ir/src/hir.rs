use serde::{Deserialize, Serialize};

use crate::{DefId, ExprId, Span, TypeId};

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
    Bool(bool),
    Call {
        callee: Callee,
        args: Vec<ExprId>,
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
    Block {
        stmts: Vec<ExprId>,
        value: Option<ExprId>,
    },
    Var(String),
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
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
}

use serde::{Deserialize, Serialize};

use crate::{PropId, Span, TypeId};

/// Proof-relevant data. The JavaScript backend never reads this section; it is
/// kept for tooling, diagnostics and future proof terms.
#[derive(Default, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Proofs {
    pub props: Vec<Prop>,
    pub facts: Vec<Fact>,
    pub obligations: Vec<Obligation>,
    pub certificates: Vec<FarkasCertificate>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FarkasSource {
    Fact(usize),
    GoalNegation,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FarkasTerm {
    pub source: FarkasSource,
    pub coefficient: i128,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct FarkasCertificate {
    pub terms: Vec<FarkasTerm>,
    pub contradiction: i128,
    /// True when the contradiction relies on integer divisibility rather than
    /// pure linear infeasibility.
    pub integer: bool,
    /// Optional case label for disjunctive case analysis.
    pub case: Option<String>,
    pub span: Span,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Prop {
    pub kind: PropKind,
    pub span: Span,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum PropKind {
    Atom(String),
    True,
    False,
    Rel {
        op: RelOp,
        lhs: Term,
        rhs: Term,
    },
    TypeOf {
        term: Term,
        ty: TypeId,
    },
    And(Box<Prop>, Box<Prop>),
    Or(Box<Prop>, Box<Prop>),
    Implies(Box<Prop>, Box<Prop>),
    Iff(Box<Prop>, Box<Prop>),
    Not(Box<Prop>),
    Companion {
        name: String,
        type_args: Vec<TypeId>,
        args: Vec<Term>,
    },
    Custom {
        name: String,
        args: Vec<Term>,
    },
    Forall {
        name: String,
        ty: TypeId,
        body: Box<Prop>,
    },
    Exists {
        name: String,
        ty: TypeId,
        body: Box<Prop>,
    },
    ForallProp {
        name: String,
        body: Box<Prop>,
    },
    ExistsProp {
        name: String,
        body: Box<Prop>,
    },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RelOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Term {
    Nat(u64),
    /// Exact rational literal, stored as `numerator / denominator`.
    Rat(i64, i64),
    Str(String),
    Bool(bool),
    Null,
    Var(String),
    SelfValue,
    Add(Box<Term>, Box<Term>),
    Sub(Box<Term>, Box<Term>),
    Mul(Box<Term>, Box<Term>),
    Div(Box<Term>, Box<Term>),
    /// Structural function application. The callee is a term so that both
    /// named functions and function-valued variables can be represented.
    App {
        func: Box<Term>,
        args: Vec<Term>,
    },
    /// Field projection on a structured term.
    Field {
        receiver: Box<Term>,
        name: String,
    },
    /// Branching expression. Conditions are structural terms, never evaluated
    /// unless the prover can justify it.
    If {
        cond: Box<Term>,
        then_branch: Box<Term>,
        else_branch: Box<Term>,
    },
    /// Lambda value. Parameters are names; the body is a single expression.
    Lambda {
        params: Vec<String>,
        body: Box<Term>,
    },
    /// Boolean comparison of two expression terms.
    Cmp {
        op: RelOp,
        lhs: Box<Term>,
        rhs: Box<Term>,
    },
    /// Structural match over a constructor or literal scrutinee.
    Match {
        scrutinee: Box<Term>,
        arms: Vec<MatchArm>,
    },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TermPattern {
    Wild,
    Bind(String),
    Ctor { name: String, bindings: Vec<String> },
    Nat(u64),
    Str(String),
    Bool(bool),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MatchArm {
    pub pattern: TermPattern,
    pub guard: Option<Term>,
    pub body: Term,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Fact {
    pub text: String,
    pub span: Span,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Obligation {
    pub text: String,
    pub span: Span,
    pub proven: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ProofRecord {
    pub premise: PropId,
    pub conclusion: PropId,
    pub proven: bool,
    pub span: Span,
}

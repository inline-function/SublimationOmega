use serde::{Deserialize, Serialize};

use crate::Span;

/// Proof-relevant data. The JavaScript backend never reads this section; it is
/// kept for tooling, diagnostics and future proof terms.
#[derive(Default, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Proofs {
    pub facts: Vec<Fact>,
    pub obligations: Vec<Obligation>,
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

use serde::{Deserialize, Serialize};

use crate::{DefId, Span, TypeId, WitnessId};

/// Resolution results that the backend needs but must not recompute.
#[derive(Default, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Resolutions {
    pub witnesses: Vec<Witness>,
    pub dicts: Vec<DictUse>,
}

/// A witness attached to a value when it is upcast into a trait type.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Witness {
    pub id: WitnessId,
    pub trait_id: DefId,
    pub type_id: TypeId,
    pub extensions: Vec<DefId>,
    pub span: Span,
}

/// A dictionary construction at a constrained call site.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DictUse {
    pub trait_id: DefId,
    pub type_args: Vec<TypeId>,
    pub witness: WitnessId,
    pub span: Span,
}

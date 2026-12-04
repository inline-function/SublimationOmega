use serde::{Deserialize, Serialize};

use crate::{DefId, ScopeId};

/// Lexical scope tree. Populated from M4 onwards, when extension functions can
/// be declared locally and trait satisfaction becomes scope-relative.
#[derive(Default, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Scopes {
    pub scopes: Vec<Scope>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Scope {
    pub id: ScopeId,
    pub parent: Option<ScopeId>,
    /// Extension functions visible directly in this scope.
    pub extensions: Vec<DefId>,
}

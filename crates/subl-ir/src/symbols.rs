use serde::{Deserialize, Serialize};

use crate::{DefId, Span};

#[derive(Default, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SymbolTable {
    pub defs: Vec<DefInfo>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct DefInfo {
    pub id: DefId,
    pub name: String,
    pub mangled: String,
    pub kind: SymbolKind,
    pub span: Span,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SymbolKind {
    Fun,
    Struct,
    Union,
    Alias,
    Trait,
    Axiom,
    Theorem,
    Root,
    Builtin,
}

impl SymbolTable {
    pub fn add(
        &mut self,
        name: impl Into<String>,
        mangled: impl Into<String>,
        kind: SymbolKind,
        span: Span,
    ) -> DefId {
        let id = DefId(self.defs.len() as u32);
        self.defs.push(DefInfo {
            id,
            name: name.into(),
            mangled: mangled.into(),
            kind,
            span,
        });
        id
    }

    pub fn get(&self, id: DefId) -> &DefInfo {
        &self.defs[id.index()]
    }

    pub fn find(&self, name: &str) -> Option<&DefInfo> {
        self.defs.iter().find(|def| def.name == name)
    }
}

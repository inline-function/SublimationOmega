use serde::{Deserialize, Serialize};

use crate::{DefId, TypeId};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Prim {
    Nat,
    Int,
    Rat,
    Str,
    Bool,
    Null,
}

impl Prim {
    pub fn name(self) -> &'static str {
        match self {
            Prim::Nat => "Nat",
            Prim::Int => "Int",
            Prim::Rat => "Rat",
            Prim::Str => "Str",
            Prim::Bool => "Bool",
            Prim::Null => "Null",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Type {
    Prim(Prim),
    Named { def: DefId, args: Vec<TypeId> },
    Union(Vec<TypeId>),
    Fun { params: Vec<TypeId>, ret: TypeId },
    Io(TypeId),
    Param(u32),
}

/// Interned type table. The first six entries are always the primitive types,
/// in a fixed order, so `TypeId` output stays deterministic.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TypeTable {
    pub types: Vec<Type>,
}

impl TypeTable {
    pub fn new() -> Self {
        let mut table = TypeTable { types: Vec::new() };
        for prim in [
            Prim::Nat,
            Prim::Int,
            Prim::Rat,
            Prim::Str,
            Prim::Bool,
            Prim::Null,
        ] {
            table.types.push(Type::Prim(prim));
        }
        table
    }

    pub fn intern(&mut self, ty: Type) -> TypeId {
        if let Some(index) = self.types.iter().position(|existing| *existing == ty) {
            TypeId(index as u32)
        } else {
            let id = TypeId(self.types.len() as u32);
            self.types.push(ty);
            id
        }
    }

    pub fn prim(&mut self, prim: Prim) -> TypeId {
        self.intern(Type::Prim(prim))
    }

    pub fn io(&mut self, inner: TypeId) -> TypeId {
        self.intern(Type::Io(inner))
    }

    pub fn get(&self, id: TypeId) -> &Type {
        &self.types[id.index()]
    }
}

impl Default for TypeTable {
    fn default() -> Self {
        Self::new()
    }
}

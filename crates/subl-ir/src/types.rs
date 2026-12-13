use serde::{Deserialize, Serialize};

use crate::proof::Prop;
use crate::{DefId, TypeId, TypeParamDef};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Prim {
    Nat,
    Int,
    Rat,
    Str,
    Bool,
    Null,
    /// Top type: every value inhabits `Any`, but no operation is available on it
    /// without narrowing.
    Any,
    /// Bottom type: no value inhabits `Nothing`; it is a subtype of every type.
    Nothing,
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
            Prim::Any => "Any",
            Prim::Nothing => "Nothing",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Type,
    Constructor,
    Prop,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Type {
    Prim(Prim),
    Named {
        def: DefId,
        args: Vec<TypeId>,
    },
    /// Structural tuple type, at least two components.
    Tuple(Vec<TypeId>),
    /// Type-constructor application: `F[A]` where `F` is a kind `* -> *` parameter.
    App {
        func: TypeId,
        args: Vec<TypeId>,
    },
    Forall {
        params: Vec<(u32, Kind)>,
        body: TypeId,
    },
    Union(Vec<TypeId>),
    Fun {
        params: Vec<TypeId>,
        ret: TypeId,
    },
    Io(TypeId),
    Param(u32),
    /// A function type refined by pre/post conditions.
    Contract {
        base: TypeId,
        contract: u32,
    },
    /// Hidden dictionary parameter for a constrained type parameter.
    Dict(DefId),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FieldDef {
    pub name: String,
    pub ty: TypeId,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct StructDef {
    pub id: DefId,
    pub name: String,
    pub fields: Vec<FieldDef>,
    pub singleton: bool,
    pub type_params: Vec<String>,
    /// `@opaque type`: no constructors and no elimination.
    pub opaque: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct UnionDef {
    pub id: DefId,
    pub name: String,
    pub type_params: Vec<TypeParamDef>,
    /// Member types, possibly containing the union's type parameters.
    pub members: Vec<TypeId>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AliasDef {
    pub id: DefId,
    pub name: String,
    pub type_params: Vec<TypeParamDef>,
    pub target: TypeId,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TraitMember {
    pub name: String,
    /// Member-level type parameters, stored as `(index, kind)`.
    pub type_params: Vec<(u32, Kind)>,
    pub params: Vec<TypeId>,
    pub ret: TypeId,
    /// `self` followed by the explicit parameter names.
    pub param_names: Vec<String>,
    pub pre: Vec<Prop>,
    pub post: Vec<Prop>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TraitDef {
    pub id: DefId,
    pub name: String,
    pub type_params: Vec<TypeParamDef>,
    pub parents: Vec<DefId>,
    /// Type arguments for each parent, aligned with `parents`.
    pub parent_args: Vec<Vec<TypeId>>,
    pub members: Vec<TraitMember>,
}

/// Interned type table. The primitive types are always the first entries, in a
/// fixed order, so `TypeId` output stays deterministic.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ContractDef {
    pub pre: Vec<Prop>,
    pub post: Vec<Prop>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TypeTable {
    pub types: Vec<Type>,
    pub structs: Vec<StructDef>,
    pub unions: Vec<UnionDef>,
    pub aliases: Vec<AliasDef>,
    pub traits: Vec<TraitDef>,
    pub contracts: Vec<ContractDef>,
}

impl TypeTable {
    pub fn new() -> Self {
        let mut table = TypeTable {
            types: Vec::new(),
            structs: Vec::new(),
            unions: Vec::new(),
            aliases: Vec::new(),
            traits: Vec::new(),
            contracts: Vec::new(),
        };
        for prim in [
            Prim::Nat,
            Prim::Int,
            Prim::Rat,
            Prim::Str,
            Prim::Bool,
            Prim::Null,
            Prim::Any,
            Prim::Nothing,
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

    pub fn intern_contract(&mut self, pre: Vec<Prop>, post: Vec<Prop>) -> u32 {
        if let Some(index) = self
            .contracts
            .iter()
            .position(|existing| existing.pre == pre && existing.post == post)
        {
            return index as u32;
        }
        let id = self.contracts.len() as u32;
        self.contracts.push(ContractDef { pre, post });
        id
    }

    pub fn contract_def(&self, id: u32) -> Option<&ContractDef> {
        self.contracts.get(id as usize)
    }

    pub fn prim(&mut self, prim: Prim) -> TypeId {
        self.intern(Type::Prim(prim))
    }

    /// Looks up an already-interned primitive type without mutating the table.
    pub fn prim_id(&self, prim: Prim) -> Option<TypeId> {
        self.types
            .iter()
            .position(|ty| matches!(ty, Type::Prim(existing) if *existing == prim))
            .map(|index| TypeId(index as u32))
    }

    pub fn io(&mut self, inner: TypeId) -> TypeId {
        self.intern(Type::Io(inner))
    }

    /// Resolve an interned type.
    ///
    /// A `TypeId` normally comes from this same table, so the index is always
    /// in range. One case breaks that invariant: the type-less prover entry
    /// points (e.g. `prove2::prove`) fall back to an empty `TypeTable::default`
    /// while the facts and goals still carry `TypeId`s minted by the lowering
    /// table. Those dangling ids land out of bounds here. Rather than panic,
    /// they resolve to `Any` (the top type): each rule that keys on the
    /// specific type then simply fails to fire, and the propagation degrades
    /// gracefully. `Any` is chosen over `Nothing` on purpose — as a bottom
    /// type, `Nothing` would make every subtype check succeed and admit
    /// unsound proofs.
    pub fn get(&self, id: TypeId) -> &Type {
        static UNKNOWN: Type = Type::Prim(Prim::Any);
        match self.types.get(id.index()) {
            Some(ty) => ty,
            None => &UNKNOWN,
        }
    }

    pub fn add_struct(&mut self, id: DefId, name: impl Into<String>) -> TypeId {
        let ty = self.intern(Type::Named {
            def: id,
            args: Vec::new(),
        });
        self.structs.push(StructDef {
            id,
            name: name.into(),
            fields: Vec::new(),
            singleton: true,
            type_params: Vec::new(),
            opaque: false,
        });
        ty
    }

    pub fn add_union(&mut self, id: DefId, name: impl Into<String>) -> TypeId {
        let ty = self.intern(Type::Named {
            def: id,
            args: Vec::new(),
        });
        self.unions.push(UnionDef {
            id,
            name: name.into(),
            type_params: Vec::new(),
            members: Vec::new(),
        });
        ty
    }

    pub fn add_alias(&mut self, id: DefId, name: impl Into<String>) -> TypeId {
        let ty = self.intern(Type::Named {
            def: id,
            args: Vec::new(),
        });
        let null = self.prim(Prim::Null);
        self.aliases.push(AliasDef {
            id,
            name: name.into(),
            type_params: Vec::new(),
            target: null,
        });
        ty
    }

    pub fn add_trait(&mut self, id: DefId, name: impl Into<String>) -> TypeId {
        let ty = self.intern(Type::Named {
            def: id,
            args: Vec::new(),
        });
        self.traits.push(TraitDef {
            id,
            name: name.into(),
            type_params: Vec::new(),
            parents: Vec::new(),
            parent_args: Vec::new(),
            members: Vec::new(),
        });
        ty
    }

    pub fn struct_def(&self, id: DefId) -> Option<&StructDef> {
        self.structs.iter().find(|def| def.id == id)
    }

    pub fn struct_def_mut(&mut self, id: DefId) -> Option<&mut StructDef> {
        self.structs.iter_mut().find(|def| def.id == id)
    }

    pub fn union_def(&self, id: DefId) -> Option<&UnionDef> {
        self.unions.iter().find(|def| def.id == id)
    }

    pub fn union_def_mut(&mut self, id: DefId) -> Option<&mut UnionDef> {
        self.unions.iter_mut().find(|def| def.id == id)
    }

    pub fn alias_def(&self, id: DefId) -> Option<&AliasDef> {
        self.aliases.iter().find(|def| def.id == id)
    }

    pub fn alias_def_mut(&mut self, id: DefId) -> Option<&mut AliasDef> {
        self.aliases.iter_mut().find(|def| def.id == id)
    }

    pub fn trait_def(&self, id: DefId) -> Option<&TraitDef> {
        self.traits.iter().find(|def| def.id == id)
    }

    pub fn trait_def_mut(&mut self, id: DefId) -> Option<&mut TraitDef> {
        self.traits.iter_mut().find(|def| def.id == id)
    }

    /// The `TypeId` of a named type definition (empty type arguments).
    pub fn type_of_def(&self, def: DefId) -> Option<TypeId> {
        self.types
            .iter()
            .position(
                |ty| matches!(ty, Type::Named { def: d, args } if *d == def && args.is_empty()),
            )
            .map(|index| TypeId(index as u32))
    }

    pub fn struct_of_type(&self, ty: TypeId) -> Option<&StructDef> {
        match self.get(ty) {
            Type::Named { def, .. } => self.struct_def(*def),
            _ => None,
        }
    }

    pub fn union_of_type(&self, ty: TypeId) -> Option<&UnionDef> {
        match self.get(ty) {
            Type::Named { def, .. } => self.union_def(*def),
            _ => None,
        }
    }

    pub fn trait_of_type(&self, ty: TypeId) -> Option<&TraitDef> {
        match self.get(ty) {
            Type::Named { def, .. } => self.trait_def(*def),
            _ => None,
        }
    }
}

impl Default for TypeTable {
    fn default() -> Self {
        Self::new()
    }
}

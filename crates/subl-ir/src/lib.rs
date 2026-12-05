pub mod container;
pub mod diag;
pub mod dump;
pub mod error;
pub mod header;
pub mod hir;
pub mod ids;
pub mod modules;
pub mod proof;
pub mod resolutions;
pub mod scopes;
pub mod sources;
pub mod span;
pub mod symbols;
pub mod syntax;
pub mod types;

pub use container::{ContainerMeta, FORMAT_VERSION, MAGIC};
pub use diag::{Diagnostic, Severity};
pub use error::IrError;
pub use header::Header;
pub use hir::{
    Arm, BinOp, Binding, Callee, Def, Expr, ExprKind, FunDef, FunKind, Hir, MethodResolution,
    Param, Pattern, TypeParamDef,
};
pub use ids::*;
pub use modules::{Module, Modules, Mount};
pub use proof::{
    Fact, FarkasCertificate, FarkasSource, FarkasTerm, MatchArm, Obligation, ProofRecord, Proofs,
    Prop, PropKind, RelOp, Term, TermPattern,
};
pub use resolutions::{DictUse, Resolutions, Witness};
pub use scopes::{Scope, Scopes};
pub use sources::{SourceFile, Sources};
pub use span::Span;
pub use symbols::{DefInfo, SymbolKind, SymbolTable};
pub use syntax::{CstNode, Element, Syntax, SyntaxKind, Token, TokenKind};
pub use types::{
    AliasDef, ContractDef, FieldDef, Kind, Prim, StructDef, TraitDef, TraitMember, Type, TypeTable,
    UnionDef,
};

include!(concat!(env!("OUT_DIR"), "/schema.rs"));

use serde::{Deserialize, Serialize};

/// Stable identifier of an IR section inside the container.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u16)]
pub enum SectionId {
    Header = 1,
    Sources = 2,
    Syntax = 3,
    Hir = 4,
    Types = 5,
    Symbols = 6,
    Proofs = 7,
    Modules = 8,
    Scopes = 9,
    Resolutions = 10,
    Diagnostics = 11,
}

impl SectionId {
    pub fn from_u16(value: u16) -> Option<Self> {
        Some(match value {
            1 => SectionId::Header,
            2 => SectionId::Sources,
            3 => SectionId::Syntax,
            4 => SectionId::Hir,
            5 => SectionId::Types,
            6 => SectionId::Symbols,
            7 => SectionId::Proofs,
            8 => SectionId::Modules,
            9 => SectionId::Scopes,
            10 => SectionId::Resolutions,
            11 => SectionId::Diagnostics,
            _ => return None,
        })
    }
}

/// The complete, self-describing semantic package produced by the frontend.
#[derive(Clone, Debug)]
pub struct IrFile {
    pub header: Header,
    pub sources: Sources,
    pub syntax: Syntax,
    pub hir: Hir,
    pub types: TypeTable,
    pub symbols: SymbolTable,
    pub proofs: Proofs,
    pub modules: Modules,
    pub scopes: Scopes,
    pub resolutions: Resolutions,
    pub diags: Vec<Diagnostic>,
}

impl IrFile {
    pub fn to_bytes(&self) -> Result<Vec<u8>, IrError> {
        let sections = vec![
            (SectionId::Header, postcard::to_allocvec(&self.header)?),
            (SectionId::Sources, postcard::to_allocvec(&self.sources)?),
            (SectionId::Syntax, postcard::to_allocvec(&self.syntax)?),
            (SectionId::Hir, postcard::to_allocvec(&self.hir)?),
            (SectionId::Types, postcard::to_allocvec(&self.types)?),
            (SectionId::Symbols, postcard::to_allocvec(&self.symbols)?),
            (SectionId::Proofs, postcard::to_allocvec(&self.proofs)?),
            (SectionId::Modules, postcard::to_allocvec(&self.modules)?),
            (SectionId::Scopes, postcard::to_allocvec(&self.scopes)?),
            (
                SectionId::Resolutions,
                postcard::to_allocvec(&self.resolutions)?,
            ),
            (SectionId::Diagnostics, postcard::to_allocvec(&self.diags)?),
        ];
        Ok(container::write(&sections, SCHEMA_FINGERPRINT, 0))
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, IrError> {
        let (meta, sections) = container::read(bytes)?;
        if meta.schema != SCHEMA_FINGERPRINT {
            return Err(IrError::SchemaMismatch {
                found: meta.schema,
                expected: SCHEMA_FINGERPRINT,
            });
        }

        let mut by_id = std::collections::BTreeMap::new();
        for (id, data) in sections {
            by_id.insert(id, data);
        }

        macro_rules! take {
            ($id:expr) => {{
                let data = by_id.get(&$id).ok_or(IrError::MissingSection($id))?;
                postcard::from_bytes(data)?
            }};
        }

        let header: Header = take!(SectionId::Header);
        if header.format != FORMAT_VERSION {
            return Err(IrError::FormatMismatch {
                found: header.format,
                expected: FORMAT_VERSION,
            });
        }
        if header.schema != SCHEMA_FINGERPRINT {
            return Err(IrError::SchemaMismatch {
                found: header.schema,
                expected: SCHEMA_FINGERPRINT,
            });
        }

        Ok(IrFile {
            header,
            sources: take!(SectionId::Sources),
            syntax: take!(SectionId::Syntax),
            hir: take!(SectionId::Hir),
            types: take!(SectionId::Types),
            symbols: take!(SectionId::Symbols),
            proofs: take!(SectionId::Proofs),
            modules: take!(SectionId::Modules),
            scopes: take!(SectionId::Scopes),
            resolutions: take!(SectionId::Resolutions),
            diags: take!(SectionId::Diagnostics),
        })
    }
}

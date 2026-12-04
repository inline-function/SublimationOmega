use crate::SectionId;

#[derive(Debug, thiserror::Error)]
pub enum IrError {
    #[error("not a Sublimation Omega IR file (bad magic)")]
    BadMagic,

    #[error("unsupported IR container format {found}, expected {expected}")]
    FormatMismatch { found: u16, expected: u16 },

    #[error("IR schema fingerprint mismatch: file 0x{found:016x}, compiler 0x{expected:016x}")]
    SchemaMismatch { found: u64, expected: u64 },

    #[error("corrupt IR container: {0}")]
    Corrupt(&'static str),

    #[error("unknown IR section id {0}")]
    UnknownSection(u16),

    #[error("missing IR section {0:?}")]
    MissingSection(SectionId),

    #[error("IR serialization error: {0}")]
    Postcard(String),
}

impl From<postcard::Error> for IrError {
    fn from(error: postcard::Error) -> Self {
        IrError::Postcard(error.to_string())
    }
}

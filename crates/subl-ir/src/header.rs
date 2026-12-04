use serde::{Deserialize, Serialize};

use crate::DefId;

/// Header of a `.sir` file.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Header {
    /// Container format version, mirrored in the container header.
    pub format: u16,
    /// Fingerprint of the `subl-ir` schema that produced this file.
    pub schema: u64,
    /// Human-readable compiler version.
    pub compiler: String,
    pub flags: u32,
    /// BLAKE3 of all source texts, in deterministic file order.
    pub source_hash: [u8; 32],
    /// Entry function of the project, if any.
    pub entry: Option<DefId>,
    /// Whether this compilation includes the trusted standard library.
    pub stdlib_trusted: bool,
}

impl Header {
    pub fn new() -> Self {
        Header {
            format: crate::FORMAT_VERSION,
            schema: crate::SCHEMA_FINGERPRINT,
            compiler: format!("subl-frontend {}", env!("CARGO_PKG_VERSION")),
            flags: 0,
            source_hash: [0u8; 32],
            entry: None,
            stdlib_trusted: false,
        }
    }
}

impl Default for Header {
    fn default() -> Self {
        Self::new()
    }
}

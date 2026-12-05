//! LSP feature handlers.

pub mod editing;
pub mod navigation;
pub mod structure;

pub use editing::{code_actions, formatting};
pub use navigation::{
    completion, definition, document_symbol, hover, prepare_rename, references, rename,
    signature_help, workspace_symbols,
};
pub use structure::{folding_ranges, inlay_hints, selection_ranges, semantic_tokens};

//! LSP feature handlers.

pub mod editing;
pub mod hierarchy;
pub mod navigation;
pub mod structure;

pub use editing::{code_actions, formatting, range_formatting};
pub use hierarchy::{
    incoming as call_incoming, outgoing as call_outgoing, prepare as call_prepare,
};
pub use navigation::{
    completion, definition, document_highlight, document_symbol, hover, prepare_rename, references,
    rename, signature_help, type_definition, workspace_symbols,
};
pub use structure::{code_lenses, folding_ranges, inlay_hints, selection_ranges, semantic_tokens};

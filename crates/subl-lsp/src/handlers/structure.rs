//! Semantic tokens, inlay hints, folding and selection ranges.

use lsp_types::{FoldingRange, InlayHint, Position, Range, SelectionRange, SemanticTokens};
use subl_ir::IrFile;

use crate::analysis::UnitKey;
use crate::documents::TextDocument;

pub fn semantic_tokens(ir: &IrFile, unit: &UnitKey, doc: &TextDocument) -> SemanticTokens {
    crate::analysis::semantic_tokens(ir, unit, doc)
}

pub fn inlay_hints(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    range: Range,
) -> Vec<InlayHint> {
    crate::analysis::inlay_hints(ir, unit, doc, range)
}

pub fn folding_ranges(ir: &IrFile, unit: &UnitKey, doc: &TextDocument) -> Vec<FoldingRange> {
    crate::analysis::folding_ranges(ir, unit, doc)
}

pub fn selection_ranges(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    positions: &[Position],
) -> Vec<SelectionRange> {
    crate::analysis::selection_ranges(ir, unit, doc, positions)
}

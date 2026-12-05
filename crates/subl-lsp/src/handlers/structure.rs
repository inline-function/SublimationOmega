//! Semantic tokens, inlay hints, folding and selection ranges.

use lsp_types::{
    CodeLens, Command, FoldingRange, InlayHint, Position, Range, SelectionRange, SemanticTokens,
};
use subl_ir::{FunKind, IrFile, SymbolKind};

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

fn line_range(doc: &TextDocument, offset: usize) -> Range {
    let position = doc.position_at(offset);
    let (start, end) = doc.index.line_bounds(&doc.text, position.line as usize);
    Range::new(doc.position_at(start), doc.position_at(end))
}

/// Proof-status code lenses for theorem/proof-bearing functions.
pub fn code_lenses(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    compile_micros: u128,
) -> Vec<CodeLens> {
    let Some(path) = doc.path.as_ref() else {
        return Vec::new();
    };
    let Some(file) = crate::analysis::source_file(ir, unit, path) else {
        return Vec::new();
    };
    let trusted_axioms = ir
        .symbols
        .defs
        .iter()
        .filter(|def| def.kind == SymbolKind::Axiom)
        .count();
    let mut lenses = Vec::new();

    for def in &ir.hir.defs {
        let subl_ir::Def::Fun(fun) = def;
        if fun.span.file != file {
            continue;
        }
        let mut proven_count = 0u32;
        let mut total = 0u32;
        for expr in &ir.hir.exprs {
            if expr.span.file != file
                || expr.span.start < fun.span.start
                || expr.span.end > fun.span.end
            {
                continue;
            }
            let status = match &expr.kind {
                subl_ir::ExprKind::Prove { proven, .. }
                | subl_ir::ExprKind::Assert { proven, .. }
                | subl_ir::ExprKind::ProofIf { proven, .. }
                | subl_ir::ExprKind::ProofWhen { proven, .. }
                | subl_ir::ExprKind::Strategy { proven, .. } => Some(*proven),
                _ => None,
            };
            if let Some(proven) = status {
                total += 1;
                if proven {
                    proven_count += 1;
                }
            }
        }
        let is_theorem = fun.kind == FunKind::Theorem;
        if total == 0 && !is_theorem {
            continue;
        }
        let time = if compile_micros > 0 {
            format!(" · {}ms", compile_micros / 1000)
        } else {
            String::new()
        };
        let title = if total == 0 {
            format!("theorem · unproven{time}")
        } else if proven_count == total {
            format!("✓ {proven_count}/{total} proofs{time}")
        } else {
            format!("✗ {}/{total} proofs{time}", total - proven_count)
        };
        let title = if trusted_axioms > 0 {
            format!("{title} · trusted axioms: {trusted_axioms}")
        } else {
            title
        };
        lenses.push(CodeLens {
            range: line_range(doc, fun.span.start as usize),
            command: Some(Command {
                title,
                command: "subl.showProofStatus".to_string(),
                arguments: None,
            }),
            data: None,
        });
    }

    lenses.sort_by_key(|lens| (lens.range.start.line, lens.range.start.character));
    lenses.dedup_by_key(|lens| lens.range.start.line);
    lenses
}

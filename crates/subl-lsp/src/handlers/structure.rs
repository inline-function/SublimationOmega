//! Semantic tokens, inlay hints, folding and selection ranges.

use lsp_types::{
    CodeLens, Command, FoldingRange, InlayHint, Position, Range, SelectionRange, SemanticTokens,
};
use serde_json::json;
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
    let mut hints = crate::analysis::inlay_hints(ir, unit, doc, range);
    let Some(path) = doc.path.as_ref() else {
        return hints;
    };
    let Some(file) = crate::analysis::source_file(ir, unit, path) else {
        return hints;
    };
    for expr in &ir.hir.exprs {
        if expr.span.file != file {
            continue;
        }
        let expr_range = doc.range_of(expr.span.start as usize, expr.span.end as usize);
        if !ranges_intersect(expr_range, range) {
            continue;
        }
        let (text, proven) = match &expr.kind {
            subl_ir::ExprKind::Assert { conclusion, proven } => {
                (subl_ir::dump::prop_text(ir, *conclusion), *proven)
            }
            subl_ir::ExprKind::Prove {
                conclusion, proven, ..
            } => (subl_ir::dump::prop_text(ir, *conclusion), *proven),
            subl_ir::ExprKind::Strategy { prop, proven, .. } => {
                (subl_ir::dump::prop_text(ir, *prop), *proven)
            }
            _ => continue,
        };
        let label = format!("{} {}", if proven { "✓" } else { "✗" }, truncate(&text, 48));
        let position = doc.position_at(expr.span.end as usize);
        if hints
            .iter()
            .any(|hint| hint.position == position && hint_label(hint) == label)
        {
            continue;
        }
        hints.push(InlayHint {
            position,
            label: lsp_types::InlayHintLabel::String(label),
            kind: Some(lsp_types::InlayHintKind::TYPE),
            text_edits: None,
            tooltip: Some(lsp_types::InlayHintTooltip::String(
                "proof goal at this statement".to_string(),
            )),
            padding_left: Some(true),
            padding_right: None,
            data: None,
        });
    }
    hints.sort_by_key(|hint| (hint.position.line, hint.position.character));
    hints
}

fn hint_label(hint: &InlayHint) -> String {
    match &hint.label {
        lsp_types::InlayHintLabel::String(label) => label.clone(),
        lsp_types::InlayHintLabel::LabelParts(parts) => {
            parts.iter().map(|part| part.value.as_str()).collect()
        }
    }
}

fn truncate(text: &str, limit: usize) -> String {
    let mut out = String::new();
    for (index, ch) in text.chars().enumerate() {
        if index >= limit {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn ranges_intersect(left: Range, right: Range) -> bool {
    let left_start = (left.start.line, left.start.character);
    let left_end = (left.end.line, left.end.character);
    let right_start = (right.start.line, right.start.character);
    let right_end = (right.end.line, right.end.character);
    left_start <= right_end && right_start <= left_end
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
                arguments: Some(vec![json!(doc.uri.to_string())]),
            }),
            data: None,
        });
    }

    for expr in &ir.hir.exprs {
        if expr.span.file != file {
            continue;
        }
        if !matches!(
            &expr.kind,
            subl_ir::ExprKind::Assert { .. }
                | subl_ir::ExprKind::Prove { .. }
                | subl_ir::ExprKind::Strategy { .. }
        ) {
            continue;
        }
        let position = doc.position_at(expr.span.start as usize);
        lenses.push(CodeLens {
            range: line_range(doc, expr.span.start as usize),
            command: Some(Command {
                title: "goal".to_string(),
                command: "subl.showGoal".to_string(),
                arguments: Some(vec![
                    json!(doc.uri.to_string()),
                    json!({
                        "line": position.line,
                        "character": position.character,
                    }),
                ]),
            }),
            data: None,
        });
    }

    lenses.sort_by_key(|lens| (lens.range.start.line, lens.range.start.character));
    lenses.dedup_by_key(|lens| lens.range.start.line);
    lenses
}

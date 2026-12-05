//! Code actions and document formatting.

use std::collections::HashMap;

use lsp_types::{
    CodeAction, CodeActionKind, CodeActionOrCommand, CodeActionParams, NumberOrString, Position,
    Range, TextEdit, WorkspaceEdit,
};
use subl_ir::IrFile;

use crate::analysis::UnitKey;
use crate::documents::TextDocument;

use super::navigation::{closest_symbol, diagnostic_identifier};

pub fn code_actions(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    params: &CodeActionParams,
) -> Vec<CodeActionOrCommand> {
    let mut diagnostics = params.context.diagnostics.clone();
    if diagnostics.is_empty() {
        diagnostics = crate::analysis::diagnostics_for_document(ir, unit, doc)
            .into_iter()
            .filter(|diagnostic| ranges_intersect(diagnostic.range, params.range))
            .collect();
    }

    let mut actions = Vec::new();
    for diagnostic in &diagnostics {
        let Some(NumberOrString::String(code)) = &diagnostic.code else {
            continue;
        };
        if !matches!(
            code.as_str(),
            "E-UNBOUND-NAME" | "E-NAME-UNKNOWN" | "E-TYPE-UNKNOWN"
        ) {
            continue;
        }
        let Some((name, identifier_range)) = diagnostic_identifier(doc, diagnostic.range) else {
            continue;
        };
        let Some(suggestion) = closest_symbol(ir, &name) else {
            continue;
        };
        let mut changes = HashMap::new();
        changes.insert(
            doc.uri.clone(),
            vec![TextEdit::new(identifier_range, suggestion.clone())],
        );
        actions.push(CodeActionOrCommand::CodeAction(CodeAction {
            title: format!("将 `{name}` 替换为 `{suggestion}`"),
            kind: Some(CodeActionKind::QUICKFIX),
            diagnostics: Some(vec![diagnostic.clone()]),
            edit: Some(WorkspaceEdit {
                changes: Some(changes),
                document_changes: None,
                change_annotations: None,
            }),
            is_preferred: Some(true),
            ..CodeAction::default()
        }));
    }
    actions
}

fn ranges_intersect(left: Range, right: Range) -> bool {
    !(position_less(left.end, right.start) || position_less(right.end, left.start))
}

fn position_less(left: Position, right: Position) -> bool {
    (left.line, left.character) < (right.line, right.character)
}

pub fn formatting(doc: &TextDocument) -> Option<Vec<TextEdit>> {
    let Some(formatted) = crate::analysis::format_document(&doc.text) else {
        return Some(Vec::new());
    };
    let end = doc.position_at(doc.text.len());
    Some(vec![TextEdit::new(
        lsp_types::Range::new(lsp_types::Position::new(0, 0), end),
        formatted,
    )])
}

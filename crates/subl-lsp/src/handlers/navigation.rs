//! Hover, navigation, symbols, completion and signature help.

use std::collections::{HashMap, HashSet};

use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionResponse, DocumentSymbolResponse,
    GotoDefinitionResponse, Hover, HoverContents, MarkupContent, MarkupKind, ParameterInformation,
    ParameterLabel, Position, PrepareRenameResponse, Range, SignatureHelp, SignatureInformation,
    SymbolInformation, TextEdit, WorkspaceEdit,
};
use subl_ir::{IrFile, SymbolKind, TokenKind};

use crate::analysis::UnitKey;
use crate::analysis::{
    build_symbols, decl_name_span, declaration_location, document_symbols, enclosing_call,
    format_type, ident_at_offset, locals_in_text, occurrences, signature_info, simple_name,
    source_file, symbol_at, symbol_at_position, SymbolInfo,
};
use crate::documents::TextDocument;
use crate::uri::path_to_uri;

pub fn hover(ir: &IrFile, unit: &UnitKey, doc: &TextDocument, position: Position) -> Option<Hover> {
    let offset = doc.offset_at(position);
    let lexed = subl_frontend::lexer::lex(subl_ir::FileId(0), &doc.text);
    let token = lexed
        .tokens
        .iter()
        .filter(|token| !subl_ir::Syntax::is_trivia(token))
        .find(|token| token.span.start as usize <= offset && offset <= token.span.end as usize);
    let token_name = token.and_then(|token| match &token.kind {
        TokenKind::Ident(name) => Some(name.clone()),
        _ => None,
    });
    let token_range =
        token.map(|token| doc.range_of(token.span.start as usize, token.span.end as usize));

    if let Some(symbol) = symbol_at(ir, unit, doc, offset) {
        let span = decl_name_span(ir, &symbol);
        let range = Range::new(
            doc.position_at(span.start as usize),
            doc.position_at(span.end as usize),
        );
        return Some(Hover {
            contents: HoverContents::Markup(MarkupContent {
                kind: MarkupKind::Markdown,
                value: format!("```subl\n{}\n```", symbol.detail),
            }),
            range: Some(range),
        });
    }

    if let (Some(name), Some(range)) = (token_name, token_range) {
        if let Some(local) = locals_in_text(
            doc.path
                .as_deref()
                .unwrap_or_else(|| std::path::Path::new("untitled.subl")),
            &doc.text,
        )
        .into_iter()
        .find(|local| local.name == name)
        {
            return Some(Hover {
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value: format!("```subl\n{}\n```", local.detail),
                }),
                range: Some(range),
            });
        }
    }

    let path = doc.path.as_ref()?;
    let file = source_file(ir, unit, path)?;
    let (ty, span) = crate::analysis::expr_type_at(ir, file, offset)?;
    Some(Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value: format!("```subl\n{}\n```", format_type(ir, ty, &[])),
        }),
        range: Some(doc.range_of(span.start as usize, span.end as usize)),
    })
}

pub fn definition(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    position: Position,
) -> Option<GotoDefinitionResponse> {
    let symbol = symbol_at_position(ir, unit, doc, position)?;
    declaration_location(ir, unit, &symbol).map(GotoDefinitionResponse::Scalar)
}

pub fn references(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    position: Position,
    include_declaration: bool,
) -> Vec<lsp_types::Location> {
    let Some(symbol) = symbol_at_position(ir, unit, doc, position) else {
        return Vec::new();
    };
    let declaration = decl_name_span(ir, &symbol);
    let mut locations = Vec::new();
    for span in occurrences(ir, &symbol.simple, include_declaration, Some(declaration)) {
        let Some(uri) = crate::analysis::source_uri(ir, unit, span.file) else {
            continue;
        };
        let Some(range) = crate::analysis::range_for_span(ir, span) else {
            continue;
        };
        locations.push(lsp_types::Location { uri, range });
    }
    locations
}

pub fn document_symbol(doc: &TextDocument) -> DocumentSymbolResponse {
    DocumentSymbolResponse::Nested(document_symbols(doc))
}

pub fn workspace_symbols(ir: &IrFile, unit: &UnitKey, query: &str) -> Vec<SymbolInformation> {
    let query = query.to_lowercase();
    let mut results = Vec::new();
    for symbol in build_symbols(ir) {
        if !query.is_empty()
            && !symbol.name.to_lowercase().contains(&query)
            && !symbol.simple.to_lowercase().contains(&query)
        {
            continue;
        }
        let Some(location) = declaration_location(ir, unit, &symbol) else {
            continue;
        };
        results.push(symbol_information(&symbol, location));
    }
    results.sort_by(|left, right| left.name.cmp(&right.name));
    results.dedup_by(|left, right| left.name == right.name && left.location == right.location);
    results
}

#[allow(deprecated)]
fn symbol_information(symbol: &SymbolInfo, location: lsp_types::Location) -> SymbolInformation {
    SymbolInformation {
        name: symbol.name.clone(),
        kind: crate::analysis::lsp_symbol_kind(symbol.kind),
        tags: None,
        deprecated: None,
        location,
        container_name: None,
    }
}

pub fn completion(
    ir: &IrFile,
    _unit: &UnitKey,
    doc: &TextDocument,
    position: Position,
) -> CompletionResponse {
    let offset = doc.offset_at(position);
    let (prefix, _) = completion_prefix(&doc.text, offset);
    let lowered = prefix.to_lowercase();
    let mut items = Vec::new();
    let mut seen = HashSet::new();

    let mut symbols = build_symbols(ir);
    symbols.sort_by(|left, right| left.simple.cmp(&right.simple));
    for symbol in symbols {
        if !lowered.is_empty() && !symbol.simple.to_lowercase().starts_with(&lowered) {
            continue;
        }
        if !seen.insert(symbol.simple.clone()) {
            continue;
        }
        items.push(CompletionItem {
            label: symbol.simple.clone(),
            kind: Some(completion_kind(symbol.kind)),
            detail: Some(symbol.detail.clone()),
            insert_text: Some(symbol.simple.clone()),
            sort_text: Some(format!("0{}", symbol.simple)),
            ..CompletionItem::default()
        });
    }

    let path = doc
        .path
        .as_deref()
        .unwrap_or_else(|| std::path::Path::new("untitled.subl"));
    for local in locals_in_text(path, &doc.text) {
        if !lowered.is_empty() && !local.name.to_lowercase().starts_with(&lowered) {
            continue;
        }
        if !seen.insert(local.name.clone()) {
            continue;
        }
        items.push(CompletionItem {
            label: local.name.clone(),
            kind: Some(CompletionItemKind::VARIABLE),
            detail: Some(local.detail),
            sort_text: Some(format!("1{}", local.name)),
            insert_text: Some(local.name),
            ..CompletionItem::default()
        });
    }

    const KEYWORDS: &[&str] = &[
        "fun", "struct", "type", "trait", "axiom", "theorem", "root", "var", "when", "is", "if",
        "else", "do", "with", "apply", "run", "return", "by", "True", "False", "Null", "Nat",
        "Int", "Rat", "Str", "Bool", "Any", "Nothing", "forall", "exists",
    ];
    for keyword in KEYWORDS {
        if !lowered.is_empty() && !keyword.to_lowercase().starts_with(&lowered) {
            continue;
        }
        if !seen.insert((*keyword).to_string()) {
            continue;
        }
        items.push(CompletionItem {
            label: (*keyword).to_string(),
            kind: Some(CompletionItemKind::KEYWORD),
            detail: Some("keyword".to_string()),
            insert_text: Some((*keyword).to_string()),
            sort_text: Some(format!("2{keyword}")),
            ..CompletionItem::default()
        });
    }

    items.truncate(1000);
    CompletionResponse::Array(items)
}

fn completion_prefix(text: &str, offset: usize) -> (String, String) {
    let mut offset = offset.min(text.len());
    while offset > 0 && !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let before = &text[..offset];
    let start = before
        .char_indices()
        .rev()
        .take_while(|(_, ch)| ch.is_alphanumeric() || *ch == '_')
        .map(|(index, _)| index)
        .last()
        .unwrap_or(offset);
    (
        text[start..offset].to_string(),
        text[start..offset].to_string(),
    )
}

fn completion_kind(kind: SymbolKind) -> CompletionItemKind {
    match kind {
        SymbolKind::Fun | SymbolKind::Root => CompletionItemKind::FUNCTION,
        SymbolKind::Struct => CompletionItemKind::STRUCT,
        SymbolKind::Union => CompletionItemKind::ENUM,
        SymbolKind::Alias => CompletionItemKind::TYPE_PARAMETER,
        SymbolKind::Trait => CompletionItemKind::INTERFACE,
        SymbolKind::Axiom | SymbolKind::Theorem => CompletionItemKind::CONSTANT,
        _ => CompletionItemKind::VARIABLE,
    }
}

pub fn signature_help(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    position: Position,
) -> Option<SignatureHelp> {
    let offset = doc.offset_at(position);
    let lexed = subl_frontend::lexer::lex(subl_ir::FileId(0), &doc.text);
    let (callee, commas) = enclosing_call(&lexed.tokens, offset)?;
    let symbol = build_symbols(ir)
        .into_iter()
        .filter(|symbol| symbol.simple == callee)
        .min_by_key(|symbol| match symbol.kind {
            SymbolKind::Fun => 0,
            _ => 1,
        })?;
    let (label, parameters) = signature_info(ir, &symbol)?;
    let parameter_infos: Vec<ParameterInformation> = parameters
        .iter()
        .map(|parameter| ParameterInformation {
            label: ParameterLabel::Simple(parameter.clone()),
            documentation: None,
        })
        .collect();
    let active_parameter = if parameter_infos.is_empty() {
        None
    } else {
        Some(commas.min(parameter_infos.len() as u32 - 1))
    };
    let _ = unit;
    Some(SignatureHelp {
        signatures: vec![SignatureInformation {
            label,
            documentation: None,
            parameters: if parameter_infos.is_empty() {
                None
            } else {
                Some(parameter_infos)
            },
            active_parameter,
        }],
        active_signature: Some(0),
        active_parameter,
    })
}

pub fn prepare_rename(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    position: Position,
) -> Option<PrepareRenameResponse> {
    let symbol = symbol_at_position(ir, unit, doc, position)?;
    let span = decl_name_span(ir, &symbol);
    Some(PrepareRenameResponse::RangeWithPlaceholder {
        range: doc.range_of(span.start as usize, span.end as usize),
        placeholder: symbol.simple,
    })
}

pub fn rename(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    position: Position,
    new_name: &str,
) -> Result<WorkspaceEdit, String> {
    if !is_valid_identifier(new_name) {
        return Err(format!("`{new_name}` 不是合法的标识符"));
    }
    let symbol = symbol_at_position(ir, unit, doc, position)
        .ok_or_else(|| "光标处没有可重命名的符号".to_string())?;
    let declaration = decl_name_span(ir, &symbol);
    let mut changes: HashMap<lsp_types::Url, Vec<TextEdit>> = HashMap::new();
    for span in occurrences(ir, &symbol.simple, true, Some(declaration)) {
        let Some(uri) = crate::analysis::source_uri(ir, unit, span.file) else {
            continue;
        };
        let Some(range) = crate::analysis::range_for_span(ir, span) else {
            continue;
        };
        changes
            .entry(uri)
            .or_default()
            .push(TextEdit::new(range, new_name.to_string()));
    }
    if changes.is_empty() {
        return Err("没有找到引用".to_string());
    }
    Ok(WorkspaceEdit {
        changes: Some(changes),
        document_changes: None,
        change_annotations: None,
    })
}

fn is_valid_identifier(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first == '_' || first.is_alphabetic()) {
        return false;
    }
    if !chars.all(|ch| ch == '_' || ch.is_alphanumeric()) {
        return false;
    }
    !matches!(
        name,
        "fun"
            | "struct"
            | "type"
            | "trait"
            | "axiom"
            | "theorem"
            | "root"
            | "var"
            | "when"
            | "is"
            | "if"
            | "else"
            | "do"
            | "with"
            | "apply"
            | "run"
            | "return"
            | "by"
            | "True"
            | "False"
            | "Null"
    )
}

/// Resolve a diagnostic's single identifier so quick fixes can offer names.
pub fn diagnostic_identifier(doc: &TextDocument, range: Range) -> Option<(String, Range)> {
    let offset = doc.offset_at(range.start);
    if let Some((name, token_range)) = ident_at_offset(&doc.text, offset) {
        return Some((name, token_range));
    }
    let start = doc.offset_at(range.start);
    let end = doc.offset_at(range.end);
    let text = doc.text.get(start..end)?;
    let name = text
        .trim()
        .chars()
        .take_while(|ch| ch.is_alphanumeric() || *ch == '_')
        .collect::<String>();
    if name.is_empty() {
        None
    } else {
        Some((name, range))
    }
}

pub fn closest_symbol(ir: &IrFile, name: &str) -> Option<String> {
    let mut candidates: Vec<(usize, String)> = build_symbols(ir)
        .into_iter()
        .filter(|symbol| symbol.simple != name)
        .map(|symbol| (levenshtein(name, &symbol.simple), symbol.simple))
        .filter(|(distance, _)| *distance <= 2)
        .collect();
    candidates.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.cmp(&right.1)));
    candidates.into_iter().next().map(|(_, name)| name)
}

fn levenshtein(left: &str, right: &str) -> usize {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    if left.is_empty() {
        return right.len();
    }
    if right.is_empty() {
        return left.len();
    }
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    let mut current = vec![0usize; right.len() + 1];
    for (i, left_ch) in left.iter().enumerate() {
        current[0] = i + 1;
        for (j, right_ch) in right.iter().enumerate() {
            let cost = usize::from(left_ch != right_ch);
            current[j + 1] = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + cost);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[right.len()]
}

/// Utility used by the workspace symbol handler when a symbol lives in an
/// already-compiled unit.
pub fn symbol_uri(ir: &IrFile, unit: &UnitKey, symbol: &SymbolInfo) -> Option<lsp_types::Url> {
    crate::analysis::source_uri(ir, unit, symbol.span.file)
}

/// Re-export for callers that only need a location URI.
pub fn uri_for_path(path: &std::path::Path) -> Option<lsp_types::Url> {
    path_to_uri(path)
}

/// Keep simple name helper visible to other handler modules.
pub fn symbol_simple_name(name: &str) -> String {
    simple_name(name)
}

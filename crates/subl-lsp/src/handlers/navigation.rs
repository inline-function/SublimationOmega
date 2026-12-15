//! Hover, navigation, symbols, completion and signature help.

use std::collections::{HashMap, HashSet};

use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionResponse, DocumentSymbolResponse, Documentation,
    GotoDefinitionResponse, Hover, HoverContents, InsertTextFormat, MarkupContent, MarkupKind,
    ParameterInformation, ParameterLabel, Position, PrepareRenameResponse, Range, SignatureHelp,
    SignatureInformation, SymbolInformation, TextEdit, WorkspaceEdit,
};
use subl_ir::{IrFile, Span, SymbolKind, TokenKind};

use crate::analysis::UnitKey;
use crate::analysis::{
    build_symbols, decl_name_span, declaration_location, document_symbols, enclosing_call,
    format_type, ident_at_offset, locals_in_text, occurrences, signature_info, simple_name,
    source_file, symbol_at, symbol_at_position, SymbolInfo,
};
use crate::documents::TextDocument;
use crate::locals::{self, LocalModel};
use crate::uri::path_to_uri;

fn local_model(doc: &TextDocument) -> LocalModel {
    locals::build(
        doc.path
            .as_deref()
            .unwrap_or_else(|| std::path::Path::new("untitled.subl")),
        &doc.text,
    )
}

pub fn hover(ir: &IrFile, unit: &UnitKey, doc: &TextDocument, position: Position) -> Option<Hover> {
    let offset = doc.offset_at(position);
    let lexed = subl_frontend::lexer::lex(subl_ir::FileId(0), &doc.text);
    let token = lexed
        .tokens
        .iter()
        .filter(|token| !subl_ir::Syntax::is_trivia(token))
        .find(|token| token.span.start as usize <= offset && offset <= token.span.end as usize);
    let token_is_ident = token.is_some_and(|token| matches!(&token.kind, TokenKind::Ident(_)));
    let after_hash = token.is_some_and(|token| {
        lexed
            .tokens
            .iter()
            .rev()
            .find(|candidate| {
                !subl_ir::Syntax::is_trivia(candidate) && candidate.span.end <= token.span.start
            })
            .is_some_and(|previous| matches!(&previous.kind, TokenKind::Hash))
    });
    let token_range =
        token.map(|token| doc.range_of(token.span.start as usize, token.span.end as usize));
    if !token_is_ident || after_hash {
        if let Some(state) = crate::context::proof_state(ir, unit, doc, position) {
            if state
                .goal
                .as_ref()
                .is_some_and(|goal| range_contains(goal.range, position))
            {
                return Some(Hover {
                    contents: HoverContents::Markup(MarkupContent {
                        kind: MarkupKind::Markdown,
                        value: format!("**Proof state**\n\n{}", state.to_markdown()),
                    }),
                    range: token_range.or(state.range),
                });
            }
        }
    }
    let token_name = token.and_then(|token| match &token.kind {
        TokenKind::Ident(name) => Some(name.clone()),
        TokenKind::Null => Some("Null".to_string()),
        _ => None,
    });
    let file = doc
        .path
        .as_ref()
        .and_then(|path| source_file(ir, unit, path));

    let model = local_model(doc);
    if let Ok(Some(target)) = model.target_at(offset) {
        if let Some(binding) = model.bindings.get(target.binding) {
            let detail = binding.detail.clone();
            let docs = doc_comment(doc, binding.decl);
            let range = target
                .spans
                .iter()
                .find(|span| span_contains(**span, offset))
                .copied()
                .unwrap_or(target.decl);
            return Some(hover_at(
                binding.kind.label(),
                &target.name,
                &detail,
                docs.as_deref(),
                doc.range_of(range.start as usize, range.end as usize),
            ));
        }
    }

    if let Some(symbol) = symbol_at(ir, unit, doc, offset) {
        let decl = decl_name_span(ir, &symbol);
        let range =
            token_range.unwrap_or_else(|| doc.range_of(decl.start as usize, decl.end as usize));
        let docs = if file == Some(symbol.span.file) {
            doc_comment(doc, symbol.span)
        } else {
            None
        };
        return Some(hover_at(
            symbol_kind_label(symbol.kind),
            &symbol.simple,
            &symbol.detail,
            docs.as_deref(),
            range,
        ));
    }

    // Proof bindings (`axiom p`, `@theorem fun h`, `#simp`, `∀ n. …`,
    // `∃ x = … . …`) resolve hover to the binding's declaration.
    if let Some(binding) = crate::analysis::proof_binding_at(ir, offset) {
        let range = doc.range_of(binding.span.start as usize, binding.span.end as usize);
        return Some(hover_at(
            binding.label,
            &binding.name,
            &binding.detail,
            None,
            range,
        ));
    }

    if let (Some(name), Some(range)) = (token_name.as_deref(), token_range) {
        if let Some(builtin) = crate::builtins::find(name) {
            return Some(hover_at(
                "builtin function",
                builtin.name,
                builtin.detail,
                Some(builtin.documentation),
                range,
            ));
        }
        if let Some(documentation) = primitive_type_doc(name) {
            return Some(hover_at("type", name, name, Some(documentation), range));
        }
        if let Some(local) = locals_in_text(
            doc.path
                .as_deref()
                .unwrap_or_else(|| std::path::Path::new("untitled.subl")),
            &doc.text,
        )
        .into_iter()
        .find(|local| local.name == name)
        {
            return Some(hover_at("local", &local.name, &local.detail, None, range));
        }
    }

    let file = file?;
    let (ty, span) = crate::analysis::expr_type_at(ir, file, offset)?;
    Some(hover_at(
        "type",
        &format_type(ir, ty, &[]),
        &format_type(ir, ty, &[]),
        None,
        doc.range_of(span.start as usize, span.end as usize),
    ))
}

fn hover_at(
    kind: &str,
    name: &str,
    detail: &str,
    documentation: Option<&str>,
    range: Range,
) -> Hover {
    let mut value = format!("**{kind}** `{name}`\n\n```subl\n{detail}\n```");
    if let Some(documentation) = documentation {
        let documentation = documentation.trim();
        if !documentation.is_empty() {
            value.push_str("\n\n---\n\n");
            value.push_str(documentation);
        }
    }
    Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value,
        }),
        range: Some(range),
    }
}

fn span_contains(span: Span, offset: usize) -> bool {
    span.start as usize <= offset && offset <= span.end as usize
}

fn doc_comment(doc: &TextDocument, span: Span) -> Option<String> {
    let start = (span.start as usize).min(doc.text.len());
    let before = &doc.text[..start];
    let end = before.rfind('\n').unwrap_or(0);
    let prefix = &before[..end];
    let mut lines = Vec::new();
    for line in prefix.lines().rev() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if lines.is_empty() {
                continue;
            }
            break;
        }
        if let Some(comment) = trimmed.strip_prefix("//") {
            lines.push(comment.trim_start().to_string());
        } else {
            break;
        }
    }
    if lines.is_empty() {
        None
    } else {
        lines.reverse();
        Some(lines.join("\n"))
    }
}

fn symbol_kind_label(kind: SymbolKind) -> &'static str {
    match kind {
        SymbolKind::Fun => "function",
        SymbolKind::Root => "root function",
        SymbolKind::Struct => "struct",
        SymbolKind::Union => "union type",
        SymbolKind::Alias => "type alias",
        SymbolKind::Trait => "trait",
        SymbolKind::Axiom => "axiom",
        SymbolKind::Theorem => "theorem",
        _ => "symbol",
    }
}

fn primitive_type_doc(name: &str) -> Option<&'static str> {
    match name {
        "Nat" => Some("Natural numbers (non-negative). / 自然数（非负）。"),
        "Int" => Some("Integers. / 整数。"),
        "Rat" => Some("Rational numbers. / 有理数。"),
        "Str" => Some("Strings. / 字符串。"),
        "Bool" => Some("Booleans: `True` and `False`. / 布尔值。"),
        "Null" => Some("No useful result; usually the result of an IO action. / 无有用返回值。"),
        "Any" => Some("Top type; narrow it with `is` before use. / 顶层类型，使用前用 `is` 收窄。"),
        "Nothing" => Some("Bottom type; a subtype of every type. / 底类型，是所有类型的子类型。"),
        "IO" => Some("`IO[T]` describes an action that produces a `T`. / 描述产生 T 的动作。"),
        _ => None,
    }
}

pub fn definition(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    position: Position,
) -> Option<GotoDefinitionResponse> {
    let offset = doc.offset_at(position);
    let model = local_model(doc);
    match model.target_at(offset) {
        Ok(Some(target)) => {
            let range = doc.range_of(target.decl.start as usize, target.decl.end as usize);
            return Some(GotoDefinitionResponse::Scalar(lsp_types::Location {
                uri: doc.uri.clone(),
                range,
            }));
        }
        Ok(None) => {}
        Err(_) => return None,
    }
    let symbol = symbol_at_position(ir, unit, doc, position);
    if symbol.is_none() {
        if let Some(binding) = crate::analysis::proof_binding_at(ir, offset) {
            let range = doc.range_of(binding.span.start as usize, binding.span.end as usize);
            return Some(GotoDefinitionResponse::Scalar(lsp_types::Location {
                uri: doc.uri.clone(),
                range,
            }));
        }
    }
    let Some(symbol) = symbol else {
        return None;
    };
    declaration_location(ir, unit, &symbol).map(GotoDefinitionResponse::Scalar)
}

pub fn references(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    position: Position,
    include_declaration: bool,
) -> Vec<lsp_types::Location> {
    let offset = doc.offset_at(position);
    let model = local_model(doc);
    match model.target_at(offset) {
        Ok(Some(target)) => {
            let mut locations = Vec::new();
            for span in &target.spans {
                if !include_declaration && *span == target.decl {
                    continue;
                }
                locations.push(lsp_types::Location {
                    uri: doc.uri.clone(),
                    range: doc.range_of(span.start as usize, span.end as usize),
                });
            }
            return locations;
        }
        Ok(None) => {}
        Err(_) => return Vec::new(),
    }

    let symbol = symbol_at_position(ir, unit, doc, position);
    let (name, declaration) = match symbol {
        Some(symbol) => (symbol.simple.clone(), decl_name_span(ir, &symbol)),
        None => {
            // Proof bindings (axiom / theorem / strategy / quantifier /
            // witness names) are resolved through their declaration span.
            let Some(binding) = crate::analysis::proof_binding_at(ir, offset) else {
                return Vec::new();
            };
            (binding.name, binding.span)
        }
    };
    let local_spans = local_span_set(&model);
    let mut locations = Vec::new();
    for span in occurrences(ir, &name, include_declaration, Some(declaration)) {
        if local_spans.contains(&(span.file.0, span.start, span.end)) {
            continue;
        }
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

fn local_span_set(model: &LocalModel) -> HashSet<(u32, u32, u32)> {
    let mut spans = HashSet::new();
    for binding in &model.bindings {
        spans.insert((binding.decl.file.0, binding.decl.start, binding.decl.end));
    }
    for reference in &model.references {
        spans.insert((
            reference.span.file.0,
            reference.span.start,
            reference.span.end,
        ));
    }
    spans
}

pub fn document_symbol(doc: &TextDocument) -> DocumentSymbolResponse {
    DocumentSymbolResponse::Nested(document_symbols(doc))
}

pub fn type_definition(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    position: Position,
) -> Option<GotoDefinitionResponse> {
    let offset = doc.offset_at(position);
    let model = local_model(doc);
    let mut type_name: Option<String> = None;
    if let Ok(Some(target)) = model.target_at(offset) {
        if let Some(binding) = model.bindings.get(target.binding) {
            if let Some((_, ty)) = binding.detail.split_once(':') {
                type_name = Some(ty.trim().to_string());
            }
        }
    }
    let ty = if let Some(name) = type_name {
        crate::typeinfo::resolve_type_name(ir, &name)
    } else {
        doc.path
            .as_ref()
            .and_then(|path| source_file(ir, unit, path))
            .and_then(|file| crate::analysis::expr_type_at(ir, file, offset))
            .map(|(ty, _)| ty)
    }?;

    let target_def = match ir.types.get(ty) {
        subl_ir::Type::Named { def, .. } => Some(*def),
        subl_ir::Type::Union(members) => {
            members
                .iter()
                .find_map(|member| match ir.types.get(*member) {
                    subl_ir::Type::Named { def, .. } => Some(*def),
                    _ => None,
                })
        }
        subl_ir::Type::Io(inner) => match ir.types.get(*inner) {
            subl_ir::Type::Named { def, .. } => Some(*def),
            _ => None,
        },
        _ => None,
    }?;
    let symbol = build_symbols(ir)
        .into_iter()
        .find(|symbol| symbol.def == target_def)?;
    declaration_location(ir, unit, &symbol).map(GotoDefinitionResponse::Scalar)
}

pub fn document_highlight(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    position: Position,
) -> Vec<lsp_types::DocumentHighlight> {
    use lsp_types::{DocumentHighlight, DocumentHighlightKind};
    let offset = doc.offset_at(position);
    let mut highlights = Vec::new();
    let model = local_model(doc);
    match model.target_at(offset) {
        Ok(Some(target)) => {
            for span in &target.spans {
                let kind = if *span == target.decl {
                    DocumentHighlightKind::WRITE
                } else {
                    DocumentHighlightKind::READ
                };
                highlights.push(DocumentHighlight {
                    range: doc.range_of(span.start as usize, span.end as usize),
                    kind: Some(kind),
                });
            }
            return highlights;
        }
        Ok(None) => {}
        Err(_) => return highlights,
    }

    let Some(symbol) = symbol_at_position(ir, unit, doc, position) else {
        return highlights;
    };
    let Some(path) = doc.path.as_ref() else {
        return highlights;
    };
    let Some(file) = source_file(ir, unit, path) else {
        return highlights;
    };
    let declaration = decl_name_span(ir, &symbol);
    for span in occurrences(ir, &symbol.simple, true, Some(declaration)) {
        if span.file != file {
            continue;
        }
        let kind = if span == decl_name_span(ir, &symbol) {
            DocumentHighlightKind::WRITE
        } else {
            DocumentHighlightKind::READ
        };
        highlights.push(DocumentHighlight {
            range: doc.range_of(span.start as usize, span.end as usize),
            kind: Some(kind),
        });
    }
    highlights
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
    let lexed = subl_frontend::lexer::lex(subl_ir::FileId(0), &doc.text);
    if is_in_literal_or_comment(&lexed.tokens, offset) {
        return CompletionResponse::Array(Vec::new());
    }
    let in_do = in_do_block(&lexed.tokens, offset);
    let (prefix, prefix_start) = completion_prefix(&doc.text, offset);
    let lowered = prefix.to_lowercase();
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    let path = doc
        .path
        .clone()
        .unwrap_or_else(|| std::path::PathBuf::from("untitled.subl"));

    let before = doc.text[..prefix_start].trim_end();
    let dot_mode = before.ends_with('.') && !before.ends_with("..");
    let module_mode = before.ends_with("::");
    let type_mode = before.ends_with(':') && !before.ends_with("::") && !before.ends_with(":>");
    let file = doc
        .path
        .as_ref()
        .and_then(|path| source_file(ir, _unit, path));

    if module_mode {
        let module = module_path_before(before);
        if let Some(file) = file {
            let _ = file;
        }
        for info in ir.symbols.defs.iter() {
            let Some(rest) = info.name.strip_prefix(&format!("{module}.")) else {
                continue;
            };
            if rest.contains('.') || rest.is_empty() {
                continue;
            }
            if !lowered.is_empty() && !rest.to_lowercase().starts_with(&lowered) {
                continue;
            }
            if !seen.insert(rest.to_string()) {
                continue;
            }
            items.push(CompletionItem {
                label: rest.to_string(),
                kind: Some(completion_kind(info.kind)),
                detail: Some(info.name.clone()),
                insert_text: Some(rest.to_string()),
                sort_text: Some(format!("0{rest}")),
                ..CompletionItem::default()
            });
        }
        items.truncate(1000);
        return CompletionResponse::Array(items);
    }

    if dot_mode {
        let dot = doc.text[..prefix_start].trim_end().len().saturating_sub(1);
        let prev_end = {
            let lexed = subl_frontend::lexer::lex(subl_ir::FileId(0), &doc.text);
            lexed
                .tokens
                .iter()
                .filter(|token| {
                    !subl_ir::Syntax::is_trivia(token) && token.span.end as usize <= dot
                })
                .map(|token| token.span.end as usize)
                .max()
        };
        if let (Some(file), Some(prev_end)) = (file, prev_end) {
            if let Some((ty, _)) =
                crate::analysis::expr_type_at(ir, file, prev_end.saturating_sub(1))
            {
                for field in crate::typeinfo::fields_of(ir, ty) {
                    if !lowered.is_empty() && !field.name.to_lowercase().starts_with(&lowered) {
                        continue;
                    }
                    if !seen.insert(field.name.clone()) {
                        continue;
                    }
                    items.push(CompletionItem {
                        label: field.name.clone(),
                        kind: Some(CompletionItemKind::FIELD),
                        detail: Some(field.detail),
                        insert_text: Some(field.name.clone()),
                        sort_text: Some(format!("0{}", field.name)),
                        ..CompletionItem::default()
                    });
                }
                for method in crate::typeinfo::methods_of(ir, ty) {
                    if !lowered.is_empty() && !method.name.to_lowercase().starts_with(&lowered) {
                        continue;
                    }
                    if !seen.insert(method.name.clone()) {
                        continue;
                    }
                    items.push(CompletionItem {
                        label: method.name.clone(),
                        kind: Some(CompletionItemKind::METHOD),
                        detail: Some(method.detail),
                        insert_text: Some(method.name.clone()),
                        sort_text: Some(format!(
                            "{}{}",
                            if method.trait_member { "1" } else { "0" },
                            method.name
                        )),
                        ..CompletionItem::default()
                    });
                }
            }
        }
        items.truncate(1000);
        return CompletionResponse::Array(items);
    }

    let expected = crate::typeinfo::expected_type(ir, &path, &doc.text, offset);
    let allowed_constructors: Vec<String> = expected
        .map(|ty| {
            crate::typeinfo::constructors_of(ir, ty)
                .into_iter()
                .map(|constructor| constructor.name)
                .collect()
        })
        .unwrap_or_default();

    let mut symbols = build_symbols(ir);
    symbols.sort_by(|left, right| left.simple.cmp(&right.simple));
    for symbol in symbols {
        if !lowered.is_empty() && !symbol.simple.to_lowercase().starts_with(&lowered) {
            continue;
        }
        if type_mode
            && !matches!(
                symbol.kind,
                SymbolKind::Struct | SymbolKind::Union | SymbolKind::Alias | SymbolKind::Trait
            )
        {
            continue;
        }
        if expected.is_some()
            && !allowed_constructors.is_empty()
            && matches!(symbol.kind, SymbolKind::Struct | SymbolKind::Union)
            && !allowed_constructors
                .iter()
                .any(|name| name == &symbol.simple)
        {
            continue;
        }
        if !seen.insert(symbol.simple.clone()) {
            continue;
        }
        let expected_match = expected
            .and_then(|ty| {
                let kind = ir.symbols.defs.get(symbol.def.index())?.kind;
                (kind == SymbolKind::Fun)
                    .then(|| crate::analysis::fun_def(ir, symbol.def))
                    .flatten()
                    .map(|fun| fun.ret == ty)
                    .or_else(|| (ir.types.type_of_def(symbol.def) == Some(ty)).then_some(true))
            })
            .unwrap_or(false);
        let documentation = if file == Some(symbol.span.file) {
            doc_comment(doc, symbol.span).map(|documentation| {
                Documentation::MarkupContent(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value: documentation,
                })
            })
        } else {
            None
        };
        let io_match = in_do
            && crate::analysis::fun_def(ir, symbol.def)
                .is_some_and(|fun| matches!(ir.types.get(fun.ret), subl_ir::Type::Io(_)));
        items.push(CompletionItem {
            label: symbol.simple.clone(),
            kind: Some(completion_kind(symbol.kind)),
            detail: Some(symbol.detail.clone()),
            documentation,
            insert_text: Some(symbol.simple.clone()),
            sort_text: Some(format!(
                "{}{}",
                if expected_match || io_match { "0" } else { "1" },
                symbol.simple
            )),
            ..CompletionItem::default()
        });
    }

    if !type_mode {
        if let Some(ty) = expected {
            for constructor in crate::typeinfo::constructors_of(ir, ty) {
                if !lowered.is_empty() && !constructor.name.to_lowercase().starts_with(&lowered) {
                    continue;
                }
                if !seen.insert(constructor.name.clone()) {
                    continue;
                }
                items.push(CompletionItem {
                    label: constructor.name.clone(),
                    kind: Some(CompletionItemKind::STRUCT),
                    detail: Some(constructor.detail),
                    insert_text: Some(constructor.name.clone()),
                    sort_text: Some(format!("0{}", constructor.name)),
                    ..CompletionItem::default()
                });
            }
        }
    }

    for builtin in crate::builtins::all() {
        if type_mode {
            break;
        }
        if !lowered.is_empty() && !builtin.name.to_lowercase().starts_with(&lowered) {
            continue;
        }
        if !seen.insert(builtin.name.to_string()) {
            continue;
        }
        let rank = if in_do && builtin.returns_io() {
            "0"
        } else {
            "1"
        };
        items.push(CompletionItem {
            label: builtin.name.to_string(),
            kind: Some(CompletionItemKind::FUNCTION),
            detail: Some(builtin.detail.to_string()),
            documentation: Some(Documentation::MarkupContent(MarkupContent {
                kind: MarkupKind::Markdown,
                value: builtin.documentation.to_string(),
            })),
            insert_text: Some(builtin.name.to_string()),
            sort_text: Some(format!("{rank}{}", builtin.name)),
            ..CompletionItem::default()
        });
    }

    let model = local_model(doc);
    if !type_mode {
        for binding in model.bindings_in_scope(offset as u32) {
            if !lowered.is_empty() && !binding.name.to_lowercase().starts_with(&lowered) {
                continue;
            }
            if !seen.insert(binding.name.clone()) {
                continue;
            }
            items.push(CompletionItem {
                label: binding.name.clone(),
                kind: Some(match binding.kind {
                    crate::locals::LocalKind::Param | crate::locals::LocalKind::LambdaParam => {
                        CompletionItemKind::VARIABLE
                    }
                    _ => CompletionItemKind::VARIABLE,
                }),
                detail: Some(binding.detail.clone()),
                sort_text: Some(format!("0{}", binding.name)),
                insert_text: Some(binding.name.clone()),
                ..CompletionItem::default()
            });
        }
    }

    const KEYWORDS: &[&str] = &[
        "fun", "struct", "type", "trait", "axiom", "theorem", "root", "var", "when", "is", "if",
        "else", "do", "with", "apply", "run", "True", "False", "Null", "Nat", "Int", "Rat", "Str",
        "Bool", "Any", "Nothing", "forall", "exists",
    ];
    // ASCII spellings that expand to the Unicode operators the language uses.
    const UNICODE_SYMBOLS: &[(&str, &str, &str)] = &[
        ("exists", "∃", "existential quantifier"),
        ("forall", "∀", "universal quantifier"),
        ("therefore", "∴", "proof obligation"),
        ("because", "∵", "proof premise"),
        ("and", "∧", "conjunction"),
        ("or", "∨", "disjunction"),
        ("not", "¬", "negation"),
        ("implies", "→", "implication"),
        ("iff", "↔", "biconditional"),
        ("arrow", "→", "implication"),
        ("witness", "∃", "existential witness"),
        ("in", "∈", "membership"),
        ("ne", "≠", "inequality"),
        ("le", "≤", "less or equal"),
        ("ge", "≥", "greater or equal"),
    ];
    const TYPE_KEYWORDS: &[&str] = &[
        "Nat", "Int", "Rat", "Str", "Bool", "Null", "Any", "Nothing", "IO",
    ];
    let keywords = if type_mode { TYPE_KEYWORDS } else { KEYWORDS };
    for keyword in keywords {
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
            sort_text: Some(format!("3{keyword}")),
            ..CompletionItem::default()
        });
    }

    for (name, symbol, detail) in UNICODE_SYMBOLS {
        if type_mode {
            continue;
        }
        if !lowered.is_empty()
            && !name.to_lowercase().starts_with(&lowered)
            && !symbol.starts_with(&prefix)
        {
            continue;
        }
        let label = format!("{symbol}  ({name})");
        if !seen.insert(label.clone()) {
            continue;
        }
        items.push(CompletionItem {
            label,
            kind: Some(CompletionItemKind::OPERATOR),
            detail: Some((*detail).to_string()),
            filter_text: Some((*name).to_string()),
            insert_text: Some((*symbol).to_string()),
            sort_text: Some(format!("1{name}")),
            ..CompletionItem::default()
        });
    }

    const SNIPPETS: &[(&str, &str, &str)] = &[
        ("axiom", "axiom ${1:P}", "trusted assumption"),
        ("therefore", "∴ ${1:P}", "proof obligation"),
        (
            "because",
            "∵ ${1:form}, ${2:premises} ∴ ${3:conclusion}",
            "use a theorem",
        ),
        ("auto", "auto[${1:P}]", "default proof search"),
        ("forward", "forward[${1:P}]", "forward chaining"),
        ("backward", "backward[${1:P}]", "backward chaining"),
        ("resolution", "resolution[${1:P}]", "resolution engine"),
        ("simp", "simp[${1:3 * 2 + 6 = 12}]", "simplification"),
        ("ring", "ring[${1:2 * 2 = 4}]", "ring identity"),
        ("linarith", "linarith[${1:1 + 1 = 2}]", "linear arithmetic"),
        (
            "peano",
            "peano[${1:∀ n. (n : Nat) → n + 0 = n}]",
            "Nat induction",
        ),
        (
            "if-proof",
            "if [${1:P}] {\n    ${2}\n} else {\n    ${3}\n}",
            "proof case split",
        ),
        (
            "when-proof",
            "when [${1:P ∨ Q}] {\n    ${2:P} -> { ${3} }\n    ${4:Q} -> { ${5} }\n}",
            "proof case split",
        ),
        (
            "witness",
            "∃ ${1:x} = ${2:t} . ${3:P}",
            "existential witness",
        ),
    ];
    for (label, snippet, detail) in SNIPPETS {
        if type_mode {
            break;
        }
        if !lowered.is_empty() && !label.to_lowercase().starts_with(&lowered) {
            continue;
        }
        if !seen.insert((*label).to_string()) {
            continue;
        }
        items.push(CompletionItem {
            label: (*label).to_string(),
            kind: Some(CompletionItemKind::SNIPPET),
            detail: Some((*detail).to_string()),
            insert_text: Some((*snippet).to_string()),
            insert_text_format: Some(InsertTextFormat::SNIPPET),
            sort_text: Some(format!("2{label}")),
            ..CompletionItem::default()
        });
    }

    items.truncate(1000);
    CompletionResponse::Array(items)
}

fn module_path_before(text: &str) -> String {
    let mut end = text.len();
    // drop the trailing `::`
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let trimmed = text[..end].trim_end();
    let trimmed = trimmed.strip_suffix("::").unwrap_or(trimmed);
    let start = trimmed
        .char_indices()
        .rev()
        .take_while(|(_, ch)| ch.is_alphanumeric() || *ch == '_' || *ch == ':' || *ch == '.')
        .map(|(index, _)| index)
        .last()
        .unwrap_or(trimmed.len());
    trimmed[start..].trim_matches(':').to_string()
}

fn is_in_literal_or_comment(tokens: &[subl_ir::Token], offset: usize) -> bool {
    tokens
        .iter()
        .find(|token| token.span.start as usize <= offset && offset < token.span.end as usize)
        .is_some_and(|token| matches!(&token.kind, TokenKind::Comment | TokenKind::Str(_)))
}

fn in_do_block(tokens: &[subl_ir::Token], offset: usize) -> bool {
    let mut stack = Vec::new();
    let mut previous_was_do = false;
    for token in tokens {
        if token.span.start as usize >= offset {
            break;
        }
        if subl_ir::Syntax::is_trivia(token) {
            continue;
        }
        match &token.kind {
            TokenKind::Do => {
                previous_was_do = true;
            }
            TokenKind::LBrace => {
                stack.push(previous_was_do);
                previous_was_do = false;
            }
            TokenKind::RBrace => {
                stack.pop();
                previous_was_do = false;
            }
            _ => {
                previous_was_do = false;
            }
        }
    }
    stack.into_iter().any(|inside| inside)
}

fn completion_prefix(text: &str, offset: usize) -> (String, usize) {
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
    (text[start..offset].to_string(), start)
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
    let (label, parameters, documentation) = if let Some(builtin) = crate::builtins::find(&callee) {
        (
            builtin.detail.trim_start_matches("fun ").to_string(),
            builtin
                .params
                .iter()
                .map(|parameter| (*parameter).to_string())
                .collect::<Vec<_>>(),
            Some(builtin.documentation.to_string()),
        )
    } else {
        let symbols = build_symbols(ir);
        let symbol = symbols
            .iter()
            .filter(|symbol| symbol.simple == callee)
            .min_by_key(|symbol| match symbol.kind {
                SymbolKind::Fun => 0,
                SymbolKind::Struct => 1,
                _ => 2,
            });
        let (label, parameters) = match symbol {
            Some(symbol) => match signature_info(ir, symbol) {
                Some((label, parameters)) => (label, parameters),
                None => constructor_signature(ir, symbol)?,
            },
            None => return None,
        };
        let documentation = symbol.and_then(|symbol| doc_comment(doc, symbol.span));
        (label, parameters, documentation)
    };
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
            documentation: documentation.map(|documentation| {
                Documentation::MarkupContent(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value: documentation,
                })
            }),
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

fn constructor_signature(ir: &IrFile, symbol: &SymbolInfo) -> Option<(String, Vec<String>)> {
    if symbol.kind != SymbolKind::Struct {
        return None;
    }
    let decl = ir.types.struct_def(symbol.def)?;
    let parameters = decl
        .fields
        .iter()
        .map(|field| {
            format!(
                "{}: {}",
                field.name,
                format_type(ir, field.ty, &decl.type_params)
            )
        })
        .collect::<Vec<_>>();
    let label = format!("struct {}({})", decl.name, parameters.join(", "));
    Some((label, parameters))
}

pub fn prepare_rename(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    position: Position,
) -> Option<PrepareRenameResponse> {
    let offset = doc.offset_at(position);
    let model = local_model(doc);
    match model.target_at(offset) {
        Ok(Some(target)) => {
            return Some(PrepareRenameResponse::RangeWithPlaceholder {
                range: doc.range_of(target.decl.start as usize, target.decl.end as usize),
                placeholder: target.name,
            });
        }
        Ok(None) => {}
        Err(_) => return None,
    }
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
    let offset = doc.offset_at(position);
    let model = local_model(doc);
    match model.target_at(offset) {
        Ok(Some(target)) => {
            if target.name == new_name {
                return Ok(WorkspaceEdit {
                    changes: Some(HashMap::new()),
                    document_changes: None,
                    change_annotations: None,
                });
            }
            if let Some(conflict) = model.rename_conflict(target.binding, new_name) {
                return Err(conflict);
            }
            let edits = target
                .spans
                .iter()
                .map(|span| {
                    TextEdit::new(
                        doc.range_of(span.start as usize, span.end as usize),
                        new_name.to_string(),
                    )
                })
                .collect::<Vec<_>>();
            if edits.is_empty() {
                return Err("没有找到局部引用".to_string());
            }
            let mut changes = HashMap::new();
            changes.insert(doc.uri.clone(), edits);
            return Ok(WorkspaceEdit {
                changes: Some(changes),
                document_changes: None,
                change_annotations: None,
            });
        }
        Ok(None) => {}
        Err(message) => return Err(message),
    }

    let symbol = symbol_at_position(ir, unit, doc, position)
        .ok_or_else(|| "光标处没有可重命名的符号".to_string())?;
    let declaration = decl_name_span(ir, &symbol);
    let local_spans = local_span_set(&model);
    let mut changes: HashMap<lsp_types::Url, Vec<TextEdit>> = HashMap::new();
    for span in occurrences(ir, &symbol.simple, true, Some(declaration)) {
        if local_spans.contains(&(span.file.0, span.start, span.end)) {
            continue;
        }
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

fn range_contains(range: Range, position: Position) -> bool {
    let after_start = position.line > range.start.line
        || (position.line == range.start.line && position.character >= range.start.character);
    let before_end = position.line < range.end.line
        || (position.line == range.end.line && position.character <= range.end.character);
    after_start && before_end
}

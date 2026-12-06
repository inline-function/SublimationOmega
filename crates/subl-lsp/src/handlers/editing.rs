//! Code actions and document/range formatting.

use std::collections::HashMap;

use lsp_types::{
    CodeAction, CodeActionKind, CodeActionOrCommand, CodeActionParams, Command, NumberOrString,
    Position, Range, TextEdit, WorkspaceEdit,
};
use serde_json::json;
use subl_ir::{ExprKind, IrFile, SymbolKind, TokenKind};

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
        match code.as_str() {
            "E-UNBOUND-NAME" | "E-NAME-UNKNOWN" | "E-TYPE-UNKNOWN" => {
                unknown_name_actions(ir, doc, diagnostic, &mut actions);
            }
            "E-UNKNOWN-FIELD" => {
                unknown_member_action(ir, unit, doc, diagnostic, &mut actions, true)
            }
            "E-UNKNOWN-METHOD" => {
                unknown_member_action(ir, unit, doc, diagnostic, &mut actions, false);
            }
            "E-NOT-EXHAUSTIVE" => exhaustiveness_actions(ir, unit, doc, diagnostic, &mut actions),
            "E-CANNOT-PROVE" | "E-STRATEGY-FAIL" => {
                strategy_actions(doc, diagnostic, &mut actions);
                axiom_action(doc, diagnostic, &mut actions);
                actions.push(CodeActionOrCommand::CodeAction(CodeAction {
                    title: "Show proof context".to_string(),
                    kind: Some(CodeActionKind::REFACTOR),
                    command: Some(Command {
                        title: "Show proof context".to_string(),
                        command: "subl.showGoal".to_string(),
                        arguments: Some(vec![
                            json!(doc.uri.to_string()),
                            json!({
                                "line": diagnostic.range.start.line,
                                "character": diagnostic.range.start.character,
                            }),
                        ]),
                    }),
                    ..CodeAction::default()
                }));
            }
            _ => {}
        }
    }

    if let Some(action) = contract_skeleton_action(ir, doc, params.range) {
        actions.push(CodeActionOrCommand::CodeAction(action));
    }

    actions
}

fn mk_action(
    title: String,
    kind: CodeActionKind,
    uri: &lsp_types::Url,
    edits: Vec<TextEdit>,
    preferred: bool,
) -> CodeActionOrCommand {
    let mut changes = HashMap::new();
    changes.insert(uri.clone(), edits);
    CodeActionOrCommand::CodeAction(CodeAction {
        title,
        kind: Some(kind),
        diagnostics: None,
        edit: Some(WorkspaceEdit {
            changes: Some(changes),
            document_changes: None,
            change_annotations: None,
        }),
        is_preferred: Some(preferred),
        ..CodeAction::default()
    })
}

fn ranges_intersect(left: Range, right: Range) -> bool {
    !(position_less(left.end, right.start) || position_less(right.end, left.start))
}

fn position_less(left: Position, right: Position) -> bool {
    (left.line, left.character) < (right.line, right.character)
}

fn unknown_name_actions(
    ir: &IrFile,
    doc: &TextDocument,
    diagnostic: &lsp_types::Diagnostic,
    actions: &mut Vec<CodeActionOrCommand>,
) {
    let Some((name, identifier_range)) = diagnostic_identifier(doc, diagnostic.range) else {
        return;
    };

    if let Some(suggestion) = closest_symbol(ir, &name) {
        actions.push(mk_action(
            format!("将 `{name}` 替换为 `{suggestion}`"),
            CodeActionKind::QUICKFIX,
            &doc.uri,
            vec![TextEdit::new(identifier_range, suggestion.clone())],
            true,
        ));
    }

    if let Some((qualified, _module)) = qualified_symbol(ir, &name) {
        actions.push(mk_action(
            format!("使用模块限定名 `{qualified}`"),
            CodeActionKind::QUICKFIX,
            &doc.uri,
            vec![TextEdit::new(identifier_range, qualified)],
            false,
        ));
    }

    // Skeleton generation based on the syntactic use of the unknown name.
    if let Some(skeleton) = fn_skeleton(doc, &name, identifier_range) {
        actions.push(append_action(
            format!("生成函数骨架 `fun {name}(...)`"),
            doc,
            skeleton,
        ));
    } else if let Some(skeleton) = struct_skeleton(&name) {
        actions.push(append_action(
            format!("生成结构体骨架 `struct {name}(...)`"),
            doc,
            skeleton,
        ));
    }

    if name.chars().next().is_some_and(|ch| ch.is_lowercase()) {
        let line = doc.position_at(doc.offset_at(identifier_range.start)).line as usize;
        let (line_start, _) = doc.index.line_bounds(&doc.text, line);
        let indent: String = doc.text[line_start..]
            .chars()
            .take_while(|ch| *ch == ' ' || *ch == '\t')
            .collect();
        actions.push(mk_action(
            format!("插入公理 `axiom {name}`"),
            CodeActionKind::QUICKFIX,
            &doc.uri,
            vec![TextEdit::new(
                Range::new(doc.position_at(line_start), doc.position_at(line_start)),
                format!("{indent}axiom {name}\n"),
            )],
            false,
        ));
    }
}

fn append_action(title: String, doc: &TextDocument, skeleton: String) -> CodeActionOrCommand {
    let end = doc.position_at(doc.text.len());
    let mut text = String::new();
    if !doc.text.is_empty() && !doc.text.ends_with('\n') {
        text.push('\n');
    }
    text.push('\n');
    text.push_str(&skeleton);
    mk_action(
        title,
        CodeActionKind::QUICKFIX,
        &doc.uri,
        vec![TextEdit::new(Range::new(end, end), text)],
        false,
    )
}

fn fn_skeleton(doc: &TextDocument, name: &str, range: Range) -> Option<String> {
    let offset = doc.offset_at(range.end);
    let text = &doc.text;
    let rest = text.get(offset..)?;
    let rest = rest.trim_start();
    if !rest.starts_with('(') {
        return None;
    }
    // Count top-level arguments.
    let mut depth = 0i32;
    let mut commas = 0usize;
    let mut has_arg = false;
    for ch in rest.chars() {
        match ch {
            '(' => {
                depth += 1;
                if depth == 1 {
                    continue;
                }
            }
            ')' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            ',' if depth == 1 => commas += 1,
            ch if depth == 1 && !ch.is_whitespace() => has_arg = true,
            _ => {}
        }
    }
    let arity = if !has_arg { 0 } else { commas + 1 };
    let params = (0..arity)
        .map(|index| format!("a{index}: Any"))
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!("fun {name}({params}): Any = Null\n"))
}

fn struct_skeleton(name: &str) -> Option<String> {
    let first = name.chars().next()?;
    if !first.is_uppercase() {
        return None;
    }
    Some(format!("struct {name}(field0: Any)\n"))
}

fn qualified_symbol(ir: &IrFile, name: &str) -> Option<(String, String)> {
    let mut candidates = Vec::new();
    for def in &ir.symbols.defs {
        if crate::analysis::simple_name(&def.name) != name || !def.name.contains('.') {
            continue;
        }
        let (module, _) = def.name.rsplit_once('.')?;
        if !ir
            .modules
            .modules
            .iter()
            .any(|candidate| candidate.name == module)
        {
            continue;
        }
        candidates.push((
            format!("{}::{name}", module.replace('.', "::")),
            module.to_string(),
        ));
    }
    candidates.sort_by(|left, right| left.1.len().cmp(&right.1.len()));
    candidates.into_iter().next()
}

fn unknown_member_action(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    diagnostic: &lsp_types::Diagnostic,
    actions: &mut Vec<CodeActionOrCommand>,
    field: bool,
) {
    let Some((name, identifier_range)) = last_identifier(doc, diagnostic.range) else {
        return;
    };
    let offset = doc.offset_at(diagnostic.range.start);
    let file = doc
        .path
        .as_ref()
        .and_then(|path| crate::analysis::source_file(ir, unit, path));
    let Some(file) = file else {
        return;
    };
    let receiver_ty = ir
        .hir
        .exprs
        .iter()
        .find_map(|expr| {
            if expr.span.file != file
                || expr.span.start > offset as u32
                || expr.span.end < offset as u32
            {
                return None;
            }
            match &expr.kind {
                ExprKind::Field {
                    receiver,
                    name: field_name,
                } if field && field_name == &name => Some(ir.hir.exprs.get(receiver.index())?.ty),
                ExprKind::MethodCall {
                    receiver, method, ..
                } if !field && method == &name => Some(ir.hir.exprs.get(receiver.index())?.ty),
                _ => None,
            }
        })
        .or_else(|| crate::analysis::expr_type_at(ir, file, offset).map(|(ty, _)| ty));
    let Some(receiver_ty) = receiver_ty else {
        return;
    };
    let candidates: Vec<String> = if field {
        crate::typeinfo::fields_of(ir, receiver_ty)
            .into_iter()
            .map(|field| field.name)
            .collect()
    } else {
        crate::typeinfo::methods_of(ir, receiver_ty)
            .into_iter()
            .map(|method| method.name)
            .collect()
    };
    let Some(suggestion) = closest_name(&name, &candidates) else {
        return;
    };
    actions.push(mk_action(
        format!("将 `{name}` 替换为 `{suggestion}`"),
        CodeActionKind::QUICKFIX,
        &doc.uri,
        vec![TextEdit::new(identifier_range, suggestion)],
        true,
    ));
}

fn closest_name(name: &str, candidates: &[String]) -> Option<String> {
    candidates
        .iter()
        .map(|candidate| (levenshtein(name, candidate), candidate.clone()))
        .filter(|(distance, _)| *distance <= 3)
        .min_by(|left, right| left.0.cmp(&right.0).then(left.1.cmp(&right.1)))
        .map(|(_, candidate)| candidate)
}

fn levenshtein(left: &str, right: &str) -> usize {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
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

fn last_identifier(doc: &TextDocument, range: Range) -> Option<(String, Range)> {
    let start = doc.offset_at(range.start);
    let end = doc.offset_at(range.end).max(start);
    let lexed = subl_frontend::lexer::lex(subl_ir::FileId(0), &doc.text);
    let mut result = None;
    for token in lexed.tokens {
        if token.span.start as usize >= start
            && token.span.end as usize <= end
            && !subl_ir::Syntax::is_trivia(&token)
        {
            if let TokenKind::Ident(name) = &token.kind {
                result = Some((
                    name.clone(),
                    doc.range_of(token.span.start as usize, token.span.end as usize),
                ));
            }
        }
    }
    result
}

fn exhaustiveness_actions(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    diagnostic: &lsp_types::Diagnostic,
    actions: &mut Vec<CodeActionOrCommand>,
) {
    let Some(insert) = when_insertion_point(doc, diagnostic.range) else {
        return;
    };
    actions.push(mk_action(
        "补全 `when`：添加 `else` 分支".to_string(),
        CodeActionKind::QUICKFIX,
        &doc.uri,
        vec![TextEdit::new(
            insert.range,
            format!("{}else -> Null\n", insert.indent),
        )],
        true,
    ));

    // Specific missing constructors when the scrutinee type is known.
    let offset = doc.offset_at(diagnostic.range.start);
    let file = doc
        .path
        .as_ref()
        .and_then(|path| crate::analysis::source_file(ir, unit, path));
    let Some(file) = file else { return };
    let when = ir.hir.exprs.iter().find(|expr| {
        expr.span.file == file
            && matches!(expr.kind, ExprKind::When { .. })
            && expr.span.start <= offset as u32
            && offset as u32 <= expr.span.end
    });
    let Some(when) = when else { return };
    let ExprKind::When { scrutinee, arms } = &when.kind else {
        return;
    };
    let Some(scrutinee_expr) = ir.hir.exprs.get(scrutinee.index()) else {
        return;
    };
    let constructors = crate::typeinfo::constructors_of(ir, scrutinee_expr.ty);
    if constructors.is_empty() {
        return;
    }
    let mut covered = std::collections::HashSet::new();
    for arm in arms {
        match &arm.pattern {
            subl_ir::Pattern::Ctor(def) | subl_ir::Pattern::Is { def, .. } => {
                covered.insert(*def);
            }
            _ => {}
        }
    }
    let mut missing = Vec::new();
    for constructor in constructors {
        let Some(symbol) = ir.symbols.defs.iter().find(|def| {
            def.kind == SymbolKind::Struct
                && crate::analysis::simple_name(&def.name) == constructor.name
        }) else {
            continue;
        };
        if covered.contains(&symbol.id) {
            continue;
        }
        let bindings = constructor
            .fields
            .iter()
            .enumerate()
            .map(|(index, field)| {
                if field.name.is_empty() || field.name == "_" {
                    format!("f{index}")
                } else {
                    field.name.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        missing.push(if bindings.is_empty() {
            format!("is {} -> Null", constructor.name)
        } else {
            format!("is {}({bindings}) -> Null", constructor.name)
        });
    }
    if !missing.is_empty() {
        let text = missing
            .iter()
            .map(|line| format!("{}{line}\n", insert.indent))
            .collect::<String>();
        actions.push(mk_action(
            format!("补全 `when`：添加 {} 个缺失分支", missing.len()),
            CodeActionKind::QUICKFIX,
            &doc.uri,
            vec![TextEdit::new(insert.range, text)],
            false,
        ));
    }
}

struct Insertion {
    range: Range,
    indent: String,
}

fn when_insertion_point(doc: &TextDocument, range: Range) -> Option<Insertion> {
    let start = doc.offset_at(range.start);
    let end = doc.offset_at(range.end);
    let lexed = subl_frontend::lexer::lex(subl_ir::FileId(0), &doc.text);
    let mut closing = None;
    let mut depth = 0i32;
    let mut saw_open = false;
    for token in &lexed.tokens {
        if (token.span.start as usize) < start || (token.span.end as usize) > end {
            continue;
        }
        match token.kind {
            TokenKind::LBrace => {
                depth += 1;
                saw_open = true;
            }
            TokenKind::RBrace => {
                depth -= 1;
                if saw_open && depth == 0 {
                    closing = Some(token.span);
                }
            }
            _ => {}
        }
    }
    let closing = closing?;
    let position = doc.position_at(closing.start as usize);
    let (line_start, _) = doc.index.line_bounds(&doc.text, position.line as usize);
    let before = &doc.text[line_start..closing.start as usize];
    let on_own_line = before.trim().is_empty();
    let insert_at = if on_own_line {
        line_start
    } else {
        closing.start as usize
    };
    let indent = if on_own_line {
        before.to_string()
    } else {
        let line = doc.position_at(doc.offset_at(range.start)).line as usize;
        let (when_line_start, _) = doc.index.line_bounds(&doc.text, line);
        let base: String = doc.text[when_line_start..]
            .chars()
            .take_while(|ch| *ch == ' ' || *ch == '\t')
            .collect();
        format!("{base}    ")
    };
    Some(Insertion {
        range: Range::new(doc.position_at(insert_at), doc.position_at(insert_at)),
        indent,
    })
}

fn strategy_actions(
    doc: &TextDocument,
    diagnostic: &lsp_types::Diagnostic,
    actions: &mut Vec<CodeActionOrCommand>,
) {
    let start = doc.offset_at(diagnostic.range.start).saturating_sub(400);
    let end = doc.offset_at(diagnostic.range.end) + 400;
    let lexed = subl_frontend::lexer::lex(subl_ir::FileId(0), &doc.text);
    let mut current_strategy: Option<(String, Range)> = None;
    let mut saw_hash = false;
    for token in lexed.tokens {
        if (token.span.start as usize) < start || (token.span.end as usize) > end {
            continue;
        }
        match &token.kind {
            TokenKind::Hash => saw_hash = true,
            TokenKind::Ident(name) if saw_hash => {
                if matches!(name.as_str(), "auto" | "linarith" | "simp" | "omega") {
                    current_strategy = Some((
                        name.clone(),
                        doc.range_of(token.span.start as usize, token.span.end as usize),
                    ));
                }
                saw_hash = false;
            }
            TokenKind::Whitespace | TokenKind::Newline => {}
            _ => saw_hash = false,
        }
    }
    let Some((current, range)) = current_strategy else {
        return;
    };
    for alternative in ["auto", "linarith", "simp"] {
        if alternative == current {
            continue;
        }
        actions.push(mk_action(
            format!("改用证明策略 `#{alternative}`"),
            CodeActionKind::QUICKFIX,
            &doc.uri,
            vec![TextEdit::new(range, alternative.to_string())],
            false,
        ));
    }
}

fn axiom_action(
    doc: &TextDocument,
    diagnostic: &lsp_types::Diagnostic,
    actions: &mut Vec<CodeActionOrCommand>,
) {
    let line = doc.offset_at(diagnostic.range.start);
    let position = doc.position_at(line);
    let (line_start, _) = doc.index.line_bounds(&doc.text, position.line as usize);
    let indent: String = doc.text[line_start..]
        .chars()
        .take_while(|ch| *ch == ' ' || *ch == '\t')
        .collect();
    actions.push(mk_action(
        "插入公理骨架 `axiom True`".to_string(),
        CodeActionKind::QUICKFIX,
        &doc.uri,
        vec![TextEdit::new(
            Range::new(doc.position_at(line_start), doc.position_at(line_start)),
            format!("{indent}axiom True\n"),
        )],
        false,
    ));
}

fn contract_skeleton_action(ir: &IrFile, doc: &TextDocument, range: Range) -> Option<CodeAction> {
    let _ = ir;
    let start = doc.offset_at(range.start);
    let line = doc.position_at(start).line as usize;
    let (line_start, line_end) = doc.index.line_bounds(&doc.text, line);
    let line_text = &doc.text[line_start..line_end];
    if !line_text.trim_start().starts_with("fun ") {
        return None;
    }
    let lexed = subl_frontend::lexer::lex(subl_ir::FileId(0), &doc.text);
    let mut depth = 0i32;
    let mut rparen = None;
    let mut saw_params = false;
    for token in &lexed.tokens {
        if (token.span.start as usize) < line_start || (token.span.end as usize) > line_end {
            continue;
        }
        match token.kind {
            TokenKind::LParen => {
                depth += 1;
                saw_params = true;
            }
            TokenKind::RParen => {
                depth -= 1;
                if saw_params && depth == 0 {
                    rparen = Some(token.span);
                }
            }
            _ => {}
        }
    }
    let rparen = rparen?;
    // Only add a contract if the signature does not already have one.
    let rest = doc.text.get(rparen.end as usize..line_end)?;
    if rest.trim_start().starts_with('<') {
        return None;
    }
    let insert = rparen.end as usize;
    let position = doc.position_at(insert);
    let mut changes = HashMap::new();
    changes.insert(
        doc.uri.clone(),
        vec![TextEdit::new(
            Range::new(position, position),
            "<$1 : Any>".to_string(),
        )],
    );
    Some(CodeAction {
        title: "插入合约骨架 `<$1 : Any>`".to_string(),
        kind: Some(CodeActionKind::REFACTOR),
        diagnostics: None,
        edit: Some(WorkspaceEdit {
            changes: Some(changes),
            document_changes: None,
            change_annotations: None,
        }),
        is_preferred: Some(false),
        ..CodeAction::default()
    })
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

/// Trim trailing whitespace only inside the requested (line-aligned) range.
pub fn range_formatting(doc: &TextDocument, range: Range) -> Option<Vec<TextEdit>> {
    let start_line = range.start.line as usize;
    let end_line = range.end.line as usize;
    let (start, _) = doc.index.line_bounds(&doc.text, start_line);
    let (_, end) = doc.index.line_bounds(&doc.text, end_line);
    if start >= end || end > doc.text.len() {
        return Some(Vec::new());
    }
    let slice = &doc.text[start..end];
    let formatted = slice
        .split('\n')
        .map(|line| line.trim_end_matches([' ', '\t', '\r']))
        .collect::<Vec<_>>()
        .join("\n");
    if formatted == slice {
        return Some(Vec::new());
    }
    Some(vec![TextEdit::new(
        Range::new(doc.position_at(start), doc.position_at(end)),
        formatted,
    )])
}

// (No extra imports needed.)

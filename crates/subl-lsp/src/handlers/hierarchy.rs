//! Call hierarchy support derived from the lowered HIR.

use lsp_types::{
    CallHierarchyIncomingCall, CallHierarchyItem, CallHierarchyOutgoingCall, Position, Range,
    SymbolKind, Url,
};
use subl_ir::{Callee, DefId, ExprKind, IrFile, MethodResolution, Span};

use crate::analysis::{
    build_symbols, decl_name_span, format_fun_signature, range_for_span, source_uri,
    symbol_at_position, UnitKey,
};
use crate::documents::TextDocument;

fn item_for_def(ir: &IrFile, unit: &UnitKey, def: DefId) -> Option<CallHierarchyItem> {
    let info = ir.symbols.defs.get(def.index())?;
    let fun = crate::analysis::fun_def(ir, def);
    let span = fun.map(|fun| fun.span).unwrap_or(info.span);
    let symbol = build_symbols(ir)
        .into_iter()
        .find(|symbol| symbol.def == def)?;
    let uri = source_uri(ir, unit, span.file)?;
    let range = range_for_span(ir, span)?;
    let selection = range_for_span(ir, decl_name_span(ir, &symbol))?;
    Some(CallHierarchyItem {
        name: crate::analysis::simple_name(&info.name),
        kind: SymbolKind::FUNCTION,
        tags: None,
        detail: fun.map(|fun| format_fun_signature(ir, fun)),
        uri,
        range,
        selection_range: selection,
        data: Some(serde_json::json!({ "def": def.0 })),
    })
}

fn item_def(item: &CallHierarchyItem) -> Option<DefId> {
    let value = item.data.as_ref()?;
    let def = value.get("def")?.as_u64()?;
    Some(DefId(def as u32))
}

pub fn prepare(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    position: Position,
) -> Option<Vec<CallHierarchyItem>> {
    let symbol = symbol_at_position(ir, unit, doc, position)?;
    if symbol.kind != subl_ir::SymbolKind::Fun {
        return None;
    }
    item_for_def(ir, unit, symbol.def).map(|item| vec![item])
}

fn call_target(expr: &subl_ir::Expr) -> Option<DefId> {
    match &expr.kind {
        ExprKind::Call {
            callee: Callee::Def(def),
            ..
        } => Some(*def),
        ExprKind::MethodCall { resolution, .. } => match resolution {
            MethodResolution::Extension(def) | MethodResolution::Trait(def) => Some(*def),
        },
        ExprKind::Struct { def, .. } => Some(*def),
        _ => None,
    }
}

fn enclosing_function(ir: &IrFile, file: subl_ir::FileId, offset: u32) -> Option<DefId> {
    ir.hir
        .defs
        .iter()
        .filter_map(|def| match def {
            subl_ir::Def::Fun(fun)
                if fun.span.file == file && fun.span.start <= offset && offset <= fun.span.end =>
            {
                Some((fun.id, fun.span.end - fun.span.start))
            }
            _ => None,
        })
        .min_by_key(|(_, width)| *width)
        .map(|(id, _)| id)
}

pub fn incoming(
    ir: &IrFile,
    unit: &UnitKey,
    item: &CallHierarchyItem,
) -> Vec<CallHierarchyIncomingCall> {
    let Some(target) = item_def(item) else {
        return Vec::new();
    };
    let mut grouped: std::collections::BTreeMap<DefId, (CallHierarchyItem, Vec<Range>)> =
        std::collections::BTreeMap::new();
    for expr in &ir.hir.exprs {
        if call_target(expr) != Some(target) {
            continue;
        }
        let Some(caller) = enclosing_function(ir, expr.span.file, expr.span.start) else {
            continue;
        };
        let Some(range) = range_for_span(ir, expr.span) else {
            continue;
        };
        let entry = grouped.entry(caller).or_insert_with(|| {
            (
                item_for_def(ir, unit, caller).unwrap_or_else(placeholder),
                Vec::new(),
            )
        });
        entry.1.push(range);
    }
    grouped
        .into_values()
        .map(|(from, from_ranges)| CallHierarchyIncomingCall { from, from_ranges })
        .collect()
}

pub fn outgoing(
    ir: &IrFile,
    unit: &UnitKey,
    item: &CallHierarchyItem,
) -> Vec<CallHierarchyOutgoingCall> {
    let Some(caller) = item_def(item) else {
        return Vec::new();
    };
    let Some(fun) = crate::analysis::fun_def(ir, caller) else {
        return Vec::new();
    };
    let body = fun.span;
    let mut grouped: std::collections::BTreeMap<DefId, (CallHierarchyItem, Vec<Range>)> =
        std::collections::BTreeMap::new();
    for expr in &ir.hir.exprs {
        if expr.span.file != body.file || expr.span.start < body.start || expr.span.end > body.end {
            continue;
        }
        let Some(target) = call_target(expr) else {
            continue;
        };
        if target == caller {
            continue;
        }
        let Some(target_item) = item_for_def(ir, unit, target) else {
            continue;
        };
        let Some(range) = range_for_span(ir, expr.span) else {
            continue;
        };
        grouped
            .entry(target)
            .or_insert_with(|| (target_item, Vec::new()))
            .1
            .push(range);
    }
    grouped
        .into_values()
        .map(|(to, from_ranges)| CallHierarchyOutgoingCall { to, from_ranges })
        .collect()
}

fn placeholder() -> CallHierarchyItem {
    CallHierarchyItem {
        name: "<unknown>".to_string(),
        kind: SymbolKind::FUNCTION,
        tags: None,
        detail: None,
        uri: Url::parse("file:///").expect("placeholder uri"),
        range: Range::default(),
        selection_range: Range::default(),
        data: None,
    }
}

// Keep `Span` imported for documentation clarity of the span relationship.
#[allow(dead_code)]
fn _span(_span: Span) {}

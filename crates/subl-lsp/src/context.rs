//! Interactive proof context at a cursor position.
//!
//! This is the LSP-facing view of the proof state: the goal(s), the
//! preconditions/axioms/local bindings that are in scope, and the status of the
//! current proof statement. It deliberately reads the HIR and source text; it
//! does not run the prover again.

use lsp_types::{Position, Range};
use serde::Serialize;
use subl_ir::{dump, Def, ExprKind, FileId, FunDef, IrFile, PropId, Span};

use crate::analysis::{source_file, UnitKey};
use crate::documents::TextDocument;
use crate::locals;

#[derive(Clone, Debug, Serialize)]
pub struct GoalView {
    pub text: String,
    pub kind: String,
    pub proven: Option<bool>,
    pub range: Range,
}

#[derive(Clone, Debug, Serialize)]
pub struct HypothesisView {
    pub text: String,
    pub kind: String,
    pub range: Option<Range>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProofGoalSummary {
    pub text: String,
    pub kind: String,
    pub proven: bool,
    pub range: Range,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProofSummary {
    pub goals: Vec<ProofGoalSummary>,
    pub proven: usize,
    pub total: usize,
}

/// A document-wide proof summary used by the `subl.showProofStatus` command
/// and code lenses.
pub fn proof_summary(ir: &IrFile, unit: &UnitKey, doc: &TextDocument) -> ProofSummary {
    let mut goals = Vec::new();
    if let Some(path) = doc.path.as_deref() {
        if let Some(file) = source_file(ir, unit, path) {
            for expr in &ir.hir.exprs {
                if expr.span.file != file {
                    continue;
                }
                let (text, kind, proven) = match &expr.kind {
                    ExprKind::Assert { conclusion, proven } => {
                        (dump::prop_text(ir, *conclusion), "assert", *proven)
                    }
                    ExprKind::Prove {
                        conclusion, proven, ..
                    } => (dump::prop_text(ir, *conclusion), "prove", *proven),
                    ExprKind::Strategy { name, prop, proven } => {
                        (dump::prop_text(ir, *prop), name.as_str(), *proven)
                    }
                    _ => continue,
                };
                goals.push(ProofGoalSummary {
                    text,
                    kind: kind.to_string(),
                    proven,
                    range: doc.range_of(expr.span.start as usize, expr.span.end as usize),
                });
            }
            for def in &ir.hir.defs {
                let Def::Fun(fun) = def;
                if fun.span.file != file {
                    continue;
                }
                for id in &fun.post {
                    let Some(prop) = ir.proofs.props.get(id.index()) else {
                        continue;
                    };
                    goals.push(ProofGoalSummary {
                        text: dump::prop_text(ir, *id),
                        kind: "postcondition".to_string(),
                        proven: !postcondition_failed(ir, prop.span),
                        range: function_signature_range(ir, fun, doc),
                    });
                }
            }
        }
    }
    goals.sort_by_key(|goal| {
        (
            goal.range.start.line,
            goal.range.start.character,
            goal.range.end.line,
            goal.range.end.character,
        )
    });
    let proven = goals.iter().filter(|goal| goal.proven).count();
    let total = goals.len();
    ProofSummary {
        goals,
        proven,
        total,
    }
}

fn function_signature_range(ir: &IrFile, fun: &FunDef, doc: &TextDocument) -> Range {
    let body_start = ir.hir.expr(fun.body).span.start;
    let end = body_start.min(fun.span.end);
    doc.range_of(fun.span.start as usize, end as usize)
}

fn postcondition_failed(ir: &IrFile, span: Span) -> bool {
    ir.diags.iter().any(|diagnostic| {
        diagnostic.code == "E-CANNOT-PROVE"
            && diagnostic.message.contains("后件")
            && diagnostic.span.is_some_and(|diagnostic_span| {
                diagnostic_span.file == span.file
                    && diagnostic_span.start <= span.end
                    && span.start <= diagnostic_span.end
            })
    })
}

#[derive(Clone, Debug, Serialize)]
pub struct ProofState {
    pub function: Option<String>,
    pub goal: Option<GoalView>,
    pub goals: Vec<GoalView>,
    /// Goals in this function that are still unproved (the "pending obligations" list).
    pub unproved_goals: Vec<GoalView>,
    /// Goals whose source range contains the cursor.
    pub goals_at_cursor: Vec<GoalView>,
    pub hypotheses: Vec<HypothesisView>,
    pub locals: Vec<HypothesisView>,
    pub preconditions: Vec<String>,
    pub postconditions: Vec<String>,
    pub solved: Option<bool>,
    pub range: Option<Range>,
}

impl ProofState {
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        if let Some(function) = &self.function {
            out.push_str(&format!("**Function** `{function}`\n\n"));
        }
        if let Some(goal) = &self.goal {
            let status = match goal.proven {
                Some(true) => "✓ proved",
                Some(false) => "✗ not proved",
                None => "goal",
            };
            out.push_str(&format!(
                "**Goal** ({status})\n\n```subl\n{}\n```\n",
                goal.text
            ));
            if self.goals.len() > 1 {
                out.push_str(&format!(
                    "\n{} goal(s) in this function.\n",
                    self.goals.len()
                ));
            }
        } else if !self.postconditions.is_empty() {
            out.push_str("**Goal** (postcondition)\n\n");
            for post in &self.postconditions {
                out.push_str(&format!("```subl\n{post}\n```\n"));
            }
        } else {
            out.push_str("**Goal**\n\n_No obligation at this position._\n");
        }

        if !self.goals_at_cursor.is_empty() {
            out.push_str("\n**At cursor**\n\n");
            for goal in &self.goals_at_cursor {
                out.push_str(&format!("- {} `{}`\n", goal.kind, goal.text));
            }
        }
        if !self.unproved_goals.is_empty() {
            out.push_str(&format!(
                "\n**Unproved in this function** ({})\n\n",
                self.unproved_goals.len()
            ));
            for goal in &self.unproved_goals {
                out.push_str(&format!("- {} `{}`\n", goal.kind, goal.text));
            }
        }

        out.push_str("\n**Context**\n\n");
        if self.preconditions.is_empty() && self.hypotheses.is_empty() && self.locals.is_empty() {
            out.push_str("_empty_\n");
        }
        for pre in &self.preconditions {
            out.push_str(&format!("- precondition: `{pre}`\n"));
        }
        for hypothesis in &self.hypotheses {
            out.push_str(&format!("- {}: `{}`\n", hypothesis.kind, hypothesis.text));
        }
        for local in &self.locals {
            out.push_str(&format!("- {}: `{}`\n", local.kind, local.text));
        }
        out
    }
}

fn contains(span: Span, offset: u32) -> bool {
    span.start <= offset && offset <= span.end
}

fn within(span: Span, outer: Span) -> bool {
    span.file == outer.file && outer.start <= span.start && span.end <= outer.end
}

fn enclosing_function(ir: &IrFile, file: FileId, offset: u32) -> Option<&FunDef> {
    ir.hir
        .defs
        .iter()
        .map(|def| match def {
            Def::Fun(fun) => fun,
        })
        .filter(|fun| fun.span.file == file && contains(fun.span, offset))
        .min_by_key(|fun| fun.span.end.saturating_sub(fun.span.start))
}

fn prop_text(ir: &IrFile, id: PropId) -> String {
    dump::prop_text(ir, id)
}

pub fn proof_state(
    ir: &IrFile,
    unit: &UnitKey,
    doc: &TextDocument,
    position: Position,
) -> Option<ProofState> {
    let path = doc.path.as_deref()?;
    let file = source_file(ir, unit, path)?;
    let offset = doc.offset_at(position) as u32;
    let fun = enclosing_function(ir, file, offset)?;

    let mut goals = Vec::new();
    let mut axioms = Vec::new();
    let mut branch_facts = Vec::new();
    let mut proven_facts = Vec::new();

    for expr in &ir.hir.exprs {
        if !within(expr.span, fun.span) {
            continue;
        }
        let range = doc.range_of(expr.span.start as usize, expr.span.end as usize);
        match &expr.kind {
            ExprKind::Assert { conclusion, proven } => goals.push(GoalView {
                text: prop_text(ir, *conclusion),
                kind: "assert".to_string(),
                proven: Some(*proven),
                range,
            }),
            ExprKind::Prove {
                conclusion, proven, ..
            } => goals.push(GoalView {
                text: prop_text(ir, *conclusion),
                kind: "prove".to_string(),
                proven: Some(*proven),
                range,
            }),
            ExprKind::Strategy { name, prop, proven } => goals.push(GoalView {
                text: prop_text(ir, *prop),
                kind: format!("#{name}"),
                proven: Some(*proven),
                range,
            }),
            ExprKind::ProofIf {
                condition,
                else_branch,
                proven,
                ..
            } => {
                // `then_branch`/`else_branch` share the whole `if` span during
                // lowering, so split at the `else` keyword in the source.
                if contains(expr.span, offset) {
                    let else_at = doc
                        .text
                        .get(expr.span.start as usize..expr.span.end as usize)
                        .and_then(|slice| slice.find("else"))
                        .map(|index| expr.span.start + index as u32);
                    let in_else = else_branch.is_some() && else_at.is_some_and(|at| offset >= at);
                    let (text, kind) = if in_else {
                        (
                            format!("¬({})", prop_text(ir, *condition)),
                            "else branch condition",
                        )
                    } else {
                        (prop_text(ir, *condition), "branch condition")
                    };
                    branch_facts.push(HypothesisView {
                        text,
                        kind: kind.to_string(),
                        range: Some(range),
                    });
                }
                let _ = proven;
            }
            ExprKind::ProofWhen {
                condition,
                arms,
                proven,
            } => {
                for (arm_prop, arm_expr) in arms {
                    let arm_span = ir.hir.expr(*arm_expr).span;
                    if contains(arm_span, offset) {
                        branch_facts.push(HypothesisView {
                            text: prop_text(ir, *arm_prop),
                            kind: "case condition".to_string(),
                            range: Some(
                                doc.range_of(arm_span.start as usize, arm_span.end as usize),
                            ),
                        });
                    }
                }
                let _ = (condition, proven);
            }
            ExprKind::Axiom { prop } => {
                if expr.span.end <= offset {
                    axioms.push(HypothesisView {
                        text: prop_text(ir, *prop),
                        kind: "axiom".to_string(),
                        range: Some(range),
                    });
                }
            }
            _ => {}
        }
        if expr.span.end <= offset {
            match &expr.kind {
                ExprKind::Assert {
                    conclusion,
                    proven: true,
                } => {
                    proven_facts.push(HypothesisView {
                        text: prop_text(ir, *conclusion),
                        kind: "proved".to_string(),
                        range: Some(range),
                    });
                }
                ExprKind::Prove {
                    conclusion,
                    proven: true,
                    ..
                } => {
                    proven_facts.push(HypothesisView {
                        text: prop_text(ir, *conclusion),
                        kind: "theorem result".to_string(),
                        range: Some(range),
                    });
                }
                _ => {}
            }
        }
    }

    for id in &fun.post {
        let Some(prop) = ir.proofs.props.get(id.index()) else {
            continue;
        };
        goals.push(GoalView {
            text: prop_text(ir, *id),
            kind: "postcondition".to_string(),
            proven: Some(!postcondition_failed(ir, prop.span)),
            range: function_signature_range(ir, fun, doc),
        });
    }

    goals.sort_by_key(|goal| {
        (
            goal.range.start.line,
            goal.range.start.character,
            goal.range.end.line,
            goal.range.end.character,
        )
    });
    let current = goals
        .iter()
        .position(|goal| {
            let start = doc.offset_at(goal.range.start) as u32;
            let end = doc.offset_at(goal.range.end) as u32;
            start <= offset && offset <= end
        })
        .or_else(|| {
            goals
                .iter()
                .position(|goal| doc.offset_at(goal.range.start) as u32 >= offset)
        })
        .unwrap_or_else(|| goals.len().saturating_sub(1));
    let goal = goals.get(current).cloned();
    let solved = goal.as_ref().and_then(|goal| goal.proven);
    let unproved_goals: Vec<GoalView> = goals
        .iter()
        .filter(|goal| goal.proven != Some(true))
        .cloned()
        .collect();
    let goals_at_cursor: Vec<GoalView> = goals
        .iter()
        .filter(|goal| {
            let start = doc.offset_at(goal.range.start) as u32;
            let end = doc.offset_at(goal.range.end) as u32;
            start <= offset && offset <= end
        })
        .cloned()
        .collect();

    let mut hypotheses = Vec::new();
    hypotheses.extend(axioms);
    hypotheses.extend(branch_facts);
    hypotheses.extend(proven_facts);
    hypotheses.sort_by(|left, right| {
        (left.kind.clone(), left.text.clone()).cmp(&(right.kind.clone(), right.text.clone()))
    });
    hypotheses.dedup_by(|left, right| left.kind == right.kind && left.text == right.text);

    let preconditions: Vec<String> = fun.pre.iter().map(|id| prop_text(ir, *id)).collect();
    let postconditions: Vec<String> = fun.post.iter().map(|id| prop_text(ir, *id)).collect();

    let model = locals::build(path, &doc.text);
    let mut locals = Vec::new();
    for binding in model.bindings_in_scope(offset) {
        locals.push(HypothesisView {
            text: binding.detail.clone(),
            kind: format!("local ({})", binding.kind.label()),
            range: Some(doc.range_of(binding.decl.start as usize, binding.decl.end as usize)),
        });
    }
    for param in &fun.params {
        locals.push(HypothesisView {
            text: format!(
                "{} : {}",
                param.name,
                dump::type_name(&ir.types, &ir.symbols, param.ty)
            ),
            kind: "parameter".to_string(),
            range: None,
        });
    }
    locals.sort_by(|left, right| left.text.cmp(&right.text));
    locals.dedup_by(|left, right| left.text == right.text);

    let range = goal
        .as_ref()
        .map(|goal| goal.range)
        .or_else(|| Some(doc.range_of(fun.span.start as usize, fun.span.end as usize)));

    Some(ProofState {
        function: Some(fun.name.clone()),
        goal,
        goals,
        unproved_goals,
        goals_at_cursor,
        hypotheses,
        locals,
        preconditions,
        postconditions,
        solved,
        range,
    })
}

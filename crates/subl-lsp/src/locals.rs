//! Scope-aware local variable / parameter analysis.
//!
//! The frontend AST does not carry spans for binding sites or resolutions for
//! value variables.  This module reconstructs a lexical scope tree from the
//! public AST plus token spans.  It is intentionally conservative: whenever a
//! binding cannot be identified unambiguously the caller is told to refuse the
//! operation instead of emitting a wrong edit.

use std::path::Path;

use subl_frontend::parser;
use subl_ir::{FileId, Span, Syntax, Token, TokenKind};

use crate::analysis::{parse_text, type_ast_to_string};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalKind {
    Param,
    LambdaParam,
    Var,
    Pattern,
    WhenBinding,
    IsBinding,
}

impl LocalKind {
    pub fn label(self) -> &'static str {
        match self {
            LocalKind::Param => "parameter",
            LocalKind::LambdaParam => "lambda parameter",
            LocalKind::Var => "local",
            LocalKind::Pattern => "pattern binding",
            LocalKind::WhenBinding => "when binding",
            LocalKind::IsBinding => "is binding",
        }
    }
}

#[derive(Clone, Debug)]
pub struct LocalBinding {
    pub name: String,
    pub kind: LocalKind,
    pub decl: Span,
    pub scope: Span,
    pub detail: String,
    order: u32,
}

#[derive(Clone, Debug)]
pub struct LocalReference {
    pub span: Span,
    pub binding: usize,
}

#[derive(Clone, Debug, Default)]
pub struct LocalModel {
    pub bindings: Vec<LocalBinding>,
    pub references: Vec<LocalReference>,
    /// True when at least one reference could not be attributed uniquely.
    pub ambiguous: bool,
}

/// A resolved rename target: the binding plus every span that must change.
#[derive(Clone, Debug)]
pub struct LocalTarget {
    pub binding: usize,
    pub name: String,
    pub decl: Span,
    pub spans: Vec<Span>,
}

impl LocalModel {
    pub fn bindings_in_scope(&self, offset: u32) -> Vec<&LocalBinding> {
        let mut bindings: Vec<&LocalBinding> = self
            .bindings
            .iter()
            .filter(|binding| contains(binding.scope, offset))
            .collect();
        bindings
            .sort_by_key(|binding| (binding.scope.end - binding.scope.start, binding.decl.start));
        bindings
    }

    /// Resolve the binding visible at `offset` with the given name.
    fn resolve(&self, name: &str, offset: u32) -> Resolve {
        let mut candidates: Vec<usize> = self
            .bindings
            .iter()
            .enumerate()
            .filter(|(_, binding)| {
                binding.name == name
                    && contains(binding.scope, offset)
                    && binding.decl.start <= offset
            })
            .map(|(index, _)| index)
            .collect();
        candidates.sort_by_key(|index| {
            let binding = &self.bindings[*index];
            (
                binding.scope.end - binding.scope.start,
                std::cmp::Reverse(binding.decl.start),
                std::cmp::Reverse(binding.order),
            )
        });
        match candidates.as_slice() {
            [] => Resolve::Missing,
            [index] => Resolve::Unique(*index),
            [first, second, ..] => {
                let left = &self.bindings[*first];
                let right = &self.bindings[*second];
                if left.scope == right.scope && left.decl.start == right.decl.start {
                    Resolve::Ambiguous
                } else {
                    Resolve::Unique(*first)
                }
            }
        }
    }

    /// Find the binding declaration or reference under `offset`.
    pub fn target_at(&self, offset: usize) -> Result<Option<LocalTarget>, String> {
        let offset = offset as u32;
        for (index, binding) in self.bindings.iter().enumerate() {
            if contains(binding.decl, offset) {
                if self.ambiguous {
                    return Err(format!(
                        "`{}` 的局部绑定存在歧义，无法安全重命名",
                        binding.name
                    ));
                }
                return Ok(Some(self.target_for(index)));
            }
        }
        for reference in &self.references {
            if contains(reference.span, offset) {
                if self.ambiguous {
                    return Err("局部引用存在歧义，无法安全重命名".to_string());
                }
                return Ok(Some(self.target_for(reference.binding)));
            }
        }
        Ok(None)
    }

    pub fn target_for(&self, binding: usize) -> LocalTarget {
        let info = &self.bindings[binding];
        let mut spans: Vec<Span> = self
            .references
            .iter()
            .filter(|reference| reference.binding == binding)
            .map(|reference| reference.span)
            .collect();
        spans.push(info.decl);
        spans.sort_by_key(|span| (span.file.0, span.start));
        spans.dedup();
        LocalTarget {
            binding,
            name: info.name.clone(),
            decl: info.decl,
            spans,
        }
    }

    /// All references of the binding that owns `offset`, plus its declaration.
    pub fn occurrences_at(&self, offset: usize) -> Option<LocalTarget> {
        let offset = offset as u32;
        if let Some(index) = self
            .bindings
            .iter()
            .position(|binding| contains(binding.decl, offset))
        {
            return Some(self.target_for(index));
        }
        let reference = self
            .references
            .iter()
            .find(|reference| contains(reference.span, offset))?;
        Some(self.target_for(reference.binding))
    }

    /// Check whether renaming `binding` to `new_name` would capture another
    /// binding that is visible in the same scope.
    pub fn rename_conflict(&self, binding: usize, new_name: &str) -> Option<String> {
        let target = &self.bindings[binding];
        for (index, other) in self.bindings.iter().enumerate() {
            if index == binding || other.name != new_name {
                continue;
            }
            if other.decl == target.decl {
                continue;
            }
            let overlaps = contains(target.scope, other.scope.start)
                || contains(other.scope, target.scope.start)
                || (target.scope.start <= other.decl.start && other.decl.start <= target.scope.end);
            if overlaps {
                return Some(format!(
                    "`{new_name}` 已经被 {} 使用（{}），重命名会产生捕获",
                    other.name,
                    other.kind.label()
                ));
            }
        }
        None
    }
}

enum Resolve {
    Unique(usize),
    Missing,
    Ambiguous,
}

fn contains(span: Span, offset: u32) -> bool {
    span.start <= offset && offset <= span.end
}

/// Build the local model for a document.
pub fn build(path: &Path, text: &str) -> LocalModel {
    let parsed = parse_text(path, text);
    let tokens = parsed.tokens;
    let ast = parsed.ast;
    let mut builder = Builder {
        file: FileId(0),
        tokens: &tokens,
        model: LocalModel::default(),
        order: 0,
        unresolved: Vec::new(),
    };
    for fun in &ast.funs {
        builder.walk_fun(fun, None);
    }
    for axiom in &ast.axioms {
        builder.walk_prop(&axiom.prop);
    }
    for decl in &ast.structs {
        if let Some(pre) = &decl.pre {
            builder.walk_prop(pre);
        }
    }
    for decl in &ast.traits {
        for member in &decl.members {
            if let Some(pre) = &member.pre {
                builder.walk_prop(pre);
            }
            if let Some(post) = &member.post {
                builder.walk_prop(post);
            }
        }
    }
    builder.finish()
}

struct Builder<'a> {
    file: FileId,
    tokens: &'a [Token],
    model: LocalModel,
    order: u32,
    unresolved: Vec<(Span, String)>,
}

impl<'a> Builder<'a> {
    fn finish(mut self) -> LocalModel {
        let unresolved = std::mem::take(&mut self.unresolved);
        for (span, name) in unresolved {
            match self.model.resolve(&name, span.start) {
                Resolve::Unique(binding) => {
                    self.model.references.push(LocalReference { span, binding });
                }
                Resolve::Missing => {}
                Resolve::Ambiguous => self.model.ambiguous = true,
            }
        }
        self.model
            .references
            .sort_by_key(|reference| reference.span.start);
        self.model
    }

    fn binding(&mut self, name: &str, kind: LocalKind, decl: Span, scope: Span, detail: String) {
        if name.is_empty() || name == "_" {
            return;
        }
        self.order += 1;
        self.model.bindings.push(LocalBinding {
            name: name.to_string(),
            kind,
            decl,
            scope,
            detail,
            order: self.order,
        });
    }

    fn reference(&mut self, name: &str, span: Span) {
        if name.is_empty() || name == "_" {
            return;
        }
        self.unresolved.push((span, name.to_string()));
    }

    fn walk_fun(&mut self, fun: &parser::FunAst, outer_scope: Option<Span>) {
        let body = &fun.body;
        let body_scope = body.span;
        let scope = outer_scope.unwrap_or(body_scope);
        let header_end = body.span.start;
        for param in &fun.params {
            if let Some(decl) = self.find_typed_ident(fun.span.start, header_end, &param.name) {
                let scope_end = fun.span.end.max(body_scope.end);
                self.binding(
                    &param.name,
                    LocalKind::Param,
                    decl,
                    Span::new(self.file, decl.end, scope_end),
                    format!("{}: {}", param.name, type_ast_to_string(&param.ty)),
                );
            }
        }
        self.walk_expr(body, scope);
    }

    #[allow(clippy::only_used_in_recursion)]
    fn walk_expr(&mut self, expr: &parser::ExprAst, scope: Span) {
        match &expr.kind {
            parser::ExprKindAst::Block(stmts) => {
                let block = expr.span;
                for stmt in stmts {
                    self.walk_stmt(stmt, block);
                }
            }
            parser::ExprKindAst::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.walk_expr(cond, scope);
                // `if (x is Point(a, b)) { ... }` binds a/b inside the then
                // branch only.
                if let parser::ExprKindAst::Is { target, .. } = &cond.kind {
                    self.bind_is_target(target, cond.span, then_branch.span, LocalKind::IsBinding);
                }
                self.walk_expr(then_branch, then_branch.span);
                if let Some(else_branch) = else_branch {
                    self.walk_expr(else_branch, else_branch.span);
                }
            }
            parser::ExprKindAst::When { scrutinee, arms } => {
                self.walk_expr(scrutinee, scope);
                let mut cursor = self
                    .find_token(expr.span.start, expr.span.end, |kind| {
                        matches!(kind, TokenKind::LBrace)
                    })
                    .map(|span| span.end)
                    .unwrap_or(scrutinee.span.end);
                for arm in arms {
                    let pattern_region = Span::new(self.file, cursor, arm.body.span.start);
                    let pattern_scope_start = arm
                        .guard
                        .as_ref()
                        .map(|guard| guard.span.start)
                        .unwrap_or(arm.body.span.start);
                    let pattern_scope =
                        Span::new(self.file, pattern_scope_start, arm.body.span.end);
                    self.bind_when_pattern(&arm.pattern, pattern_region, pattern_scope);
                    if let Some(guard) = &arm.guard {
                        self.walk_expr(guard, arm.body.span);
                    }
                    self.walk_expr(&arm.body, arm.body.span);
                    cursor = arm.body.span.end;
                }
            }
            parser::ExprKindAst::Lambda { params, body, .. } => {
                let params_end = body.span.start;
                let region = Span::new(self.file, expr.span.start + 1, params_end);
                if let Some(params) = params {
                    let names = bind_names(params);
                    let mut found = self.scan_pattern_spans(region, &names);
                    for name in names {
                        if let Some(decl) = found.remove(&name) {
                            self.binding(
                                &name,
                                LocalKind::LambdaParam,
                                decl,
                                body.span,
                                name.clone(),
                            );
                        }
                    }
                }
                self.walk_expr(body, body.span);
            }
            parser::ExprKindAst::Do(inner) => self.walk_expr(inner, scope),
            parser::ExprKindAst::With { receiver, body, .. } => {
                self.walk_expr(receiver, scope);
                self.walk_expr(body, body.span);
            }
            parser::ExprKindAst::Call { args, .. } => {
                for arg in args {
                    self.walk_expr(arg, scope);
                }
            }
            parser::ExprKindAst::Tuple(items) => {
                for item in items {
                    self.walk_expr(item, scope);
                }
            }
            parser::ExprKindAst::BinOp { lhs, rhs, .. } => {
                self.walk_expr(lhs, scope);
                self.walk_expr(rhs, scope);
            }
            parser::ExprKindAst::Field { receiver, .. } => self.walk_expr(receiver, scope),
            parser::ExprKindAst::MethodCall { receiver, args, .. } => {
                self.walk_expr(receiver, scope);
                for arg in args {
                    self.walk_expr(arg, scope);
                }
            }
            parser::ExprKindAst::Is { value, .. } => self.walk_expr(value, scope),
            parser::ExprKindAst::Var(name) => {
                if let Some(span) = self.find_ident_in(expr.span, name) {
                    self.reference(name, span);
                }
            }
            parser::ExprKindAst::BindBlock { bindings, body } => {
                // Sequential scope: each binding sees the previous ones.
                let mut visible = expr.span;
                for decl in bindings {
                    self.walk_expr(&decl.value, visible);
                    if let Some(pattern) = &decl.pattern {
                        let names = bind_names(std::slice::from_ref(pattern));
                        let mut found = self.scan_pattern_spans(decl.span, &names);
                        for name in names {
                            if let Some(decl_span) = found.remove(&name) {
                                self.binding(
                                    &name,
                                    LocalKind::Pattern,
                                    decl_span,
                                    Span::new(self.file, decl.span.end, visible.end),
                                    format!("pattern {name}"),
                                );
                            }
                        }
                    } else if !decl.name.is_empty() {
                        if let Some(span) = self.find_ident_in(decl.span, &decl.name) {
                            self.binding(
                                &decl.name,
                                LocalKind::Var,
                                span,
                                Span::new(self.file, decl.span.end, visible.end),
                                format!("var {}", decl.name),
                            );
                        }
                    }
                    visible = Span::new(self.file, decl.span.start, visible.end);
                }
                self.walk_expr(body, visible);
            }
            parser::ExprKindAst::ByBlock { proof, body, .. } => {
                self.walk_expr(proof, scope);
                self.walk_expr(body, scope);
            }
            parser::ExprKindAst::ExistsElim { source, target, .. } => {
                self.walk_prop(source);
                self.walk_prop(target);
            }
            _ => {}
        }
    }

    fn walk_stmt(&mut self, stmt: &parser::StmtAst, scope: Span) {
        match stmt {
            parser::StmtAst::Var(decl) => {
                // The initializer cannot see its own binding.
                self.walk_expr(&decl.value, scope);
                let visible = Span::new(
                    self.file,
                    decl.value.span.end.max(decl.span.start),
                    scope.end,
                );
                if let Some(pattern) = &decl.pattern {
                    let region = Span::new(self.file, decl.span.start, decl.value.span.start);
                    let names = bind_names(std::slice::from_ref(pattern));
                    let mut found = self.scan_pattern_spans(region, &names);
                    for name in names {
                        if let Some(decl_span) = found.remove(&name) {
                            let detail = match &decl.ty {
                                Some(ty) => format!("{name}: {}", type_ast_to_string(ty)),
                                None => format!("var {name}"),
                            };
                            self.binding(&name, LocalKind::Pattern, decl_span, visible, detail);
                        }
                    }
                } else if !decl.name.is_empty() {
                    let region = Span::new(self.file, decl.span.start, decl.value.span.start);
                    if let Some(decl_span) = self.find_assigned_ident(region, &decl.name) {
                        let detail = match &decl.ty {
                            Some(ty) => format!("{}: {}", decl.name, type_ast_to_string(ty)),
                            None => format!("var {}", decl.name),
                        };
                        self.binding(&decl.name, LocalKind::Var, decl_span, visible, detail);
                    }
                }
            }
            parser::StmtAst::Expr(expr) => self.walk_expr(expr, scope),
            parser::StmtAst::Fun(fun) => {
                let local_scope = Span::new(self.file, fun.span.start, scope.end);
                self.walk_fun(fun, Some(local_scope));
            }
            parser::StmtAst::Axiom { prop, .. } => self.walk_prop(prop),
            parser::StmtAst::Prove {
                form,
                premises,
                conclusion,
                ..
            } => {
                if let Some(form) = form {
                    self.walk_prop(form);
                }
                for premise in premises {
                    self.walk_prop(premise);
                }
                self.walk_prop(conclusion);
            }
            parser::StmtAst::Assert { conclusion, .. } => self.walk_prop(conclusion),
            parser::StmtAst::IfProof {
                cond,
                then_block,
                else_block,
                ..
            } => {
                self.walk_prop(cond);
                for stmt in then_block {
                    self.walk_stmt(stmt, scope);
                }
                if let Some(block) = else_block {
                    for stmt in block {
                        self.walk_stmt(stmt, scope);
                    }
                }
            }
            parser::StmtAst::WhenProof {
                scrutinee, arms, ..
            } => {
                self.walk_prop(scrutinee);
                for arm in arms {
                    self.walk_prop(&arm.condition);
                    for stmt in &arm.body {
                        self.walk_stmt(stmt, scope);
                    }
                }
            }
            parser::StmtAst::Strategy { prop, .. } => self.walk_prop(prop),
            parser::StmtAst::Witness { bindings, body, .. } => {
                for (_, expr) in bindings {
                    self.walk_expr(expr, scope);
                }
                self.walk_prop(body);
            }
            parser::StmtAst::Obtain {
                from, target, body, ..
            } => {
                self.walk_prop(from);
                self.walk_prop(target);
                for stmt in body {
                    self.walk_stmt(stmt, scope);
                }
            }
        }
    }

    fn walk_prop(&mut self, prop: &parser::PropAst) {
        match prop {
            parser::PropAst::Rel { lhs, rhs, .. } => {
                self.walk_expr(lhs, lhs.span);
                self.walk_expr(rhs, rhs.span);
            }
            parser::PropAst::TypeOf { expr, .. } => self.walk_expr(expr, expr.span),
            parser::PropAst::Custom { args, .. } => {
                for arg in args {
                    self.walk_expr(arg, arg.span);
                }
            }
            parser::PropAst::And(left, right)
            | parser::PropAst::Or(left, right)
            | parser::PropAst::Implies(left, right)
            | parser::PropAst::Iff(left, right) => {
                self.walk_prop(left);
                self.walk_prop(right);
            }
            parser::PropAst::Not(inner) => self.walk_prop(inner),
            parser::PropAst::Forall { body, .. }
            | parser::PropAst::Exists { body, .. }
            | parser::PropAst::ForallProp { body, .. }
            | parser::PropAst::ExistsProp { body, .. } => self.walk_prop(body),
            _ => {}
        }
    }

    fn bind_is_target(
        &mut self,
        target: &parser::IsTargetAst,
        hint: Span,
        scope: Span,
        kind: LocalKind,
    ) {
        let parts = match target {
            parser::IsTargetAst::Named { parts, .. } => parts.as_slice(),
            parser::IsTargetAst::Tuple(parts) => parts.as_slice(),
            parser::IsTargetAst::Bool(_) => return,
        };
        let names = bind_names(parts);
        if names.is_empty() {
            return;
        }
        let mut found = self.scan_pattern_spans(hint, &names);
        for name in names {
            if let Some(decl) = found.remove(&name) {
                self.binding(&name, kind, decl, scope, name.clone());
            }
        }
    }

    fn bind_when_pattern(&mut self, pattern: &parser::PatternAst, region: Span, scope: Span) {
        match pattern {
            parser::PatternAst::Name(name) => {
                // Uppercase identifiers are singleton constructors, not
                // bindings (the lowering pass resolves them as `Ctor`).
                if name.chars().next().is_some_and(|ch| ch.is_uppercase()) {
                    return;
                }
                if let Some(decl) = self.find_ident_in(region, name) {
                    self.binding(name, LocalKind::WhenBinding, decl, scope, name.clone());
                }
            }
            parser::PatternAst::Is { bindings, .. } => {
                let names = bind_names(bindings);
                let mut found = self.scan_pattern_spans(region, &names);
                for name in names {
                    if let Some(decl) = found.remove(&name) {
                        self.binding(&name, LocalKind::WhenBinding, decl, scope, name.clone());
                    }
                }
            }
            parser::PatternAst::IsTuple { parts } => {
                let names = bind_names(parts);
                let mut found = self.scan_pattern_spans(region, &names);
                for name in names {
                    if let Some(decl) = found.remove(&name) {
                        self.binding(&name, LocalKind::WhenBinding, decl, scope, name.clone());
                    }
                }
            }
            _ => {}
        }
    }

    // -- token helpers -----------------------------------------------------

    fn significant(&self) -> impl Iterator<Item = &Token> {
        self.tokens
            .iter()
            .filter(move |token| token.span.file == self.file && !Syntax::is_trivia(token))
    }

    fn find_token(
        &self,
        start: u32,
        end: u32,
        predicate: impl Fn(&TokenKind) -> bool,
    ) -> Option<Span> {
        self.significant()
            .filter(|token| token.span.start >= start && token.span.end <= end)
            .find(|token| predicate(&token.kind))
            .map(|token| token.span)
    }

    fn find_ident_in(&self, span: Span, name: &str) -> Option<Span> {
        crate::incremental::find_ident_in(self.tokens, span, name)
    }

    fn find_typed_ident(&self, start: u32, end: u32, name: &str) -> Option<Span> {
        let tokens: Vec<&Token> = self
            .tokens
            .iter()
            .filter(|token| {
                token.span.file == self.file
                    && token.span.start >= start
                    && token.span.end <= end
                    && !Syntax::is_trivia(token)
            })
            .collect();
        for (index, token) in tokens.iter().enumerate() {
            if let TokenKind::Ident(text) = &token.kind {
                if text == name
                    && tokens
                        .get(index + 1)
                        .is_some_and(|next| matches!(next.kind, TokenKind::Colon))
                {
                    return Some(token.span);
                }
            }
        }
        None
    }

    fn find_assigned_ident(&self, span: Span, name: &str) -> Option<Span> {
        let tokens: Vec<&Token> = self
            .tokens
            .iter()
            .filter(|token| {
                token.span.file == self.file
                    && token.span.start >= span.start
                    && token.span.end <= span.end
                    && !Syntax::is_trivia(token)
            })
            .collect();
        for (index, token) in tokens.iter().enumerate() {
            if let TokenKind::Ident(text) = &token.kind {
                if text == name
                    && tokens.get(index + 1).is_some_and(|next| {
                        matches!(next.kind, TokenKind::Colon | TokenKind::Eq | TokenKind::Lt)
                    })
                {
                    return Some(token.span);
                }
            }
        }
        None
    }

    /// Scan a binding-pattern region, skipping type annotations, and return
    /// the first identifier span for each requested name.
    fn scan_pattern_spans(
        &self,
        region: Span,
        names: &[String],
    ) -> std::collections::HashMap<String, Span> {
        use std::collections::HashMap;
        let wanted: std::collections::HashSet<&str> = names.iter().map(String::as_str).collect();
        let mut out: HashMap<String, Span> = HashMap::new();
        let mut in_type = false;
        let mut depth = 0u32;
        for token in self.significant() {
            if token.span.start < region.start || token.span.end > region.end {
                continue;
            }
            match &token.kind {
                TokenKind::Colon => in_type = true,
                TokenKind::Comma | TokenKind::RParen => {
                    in_type = false;
                    if matches!(token.kind, TokenKind::RParen) && depth > 0 {
                        depth -= 1;
                    }
                }
                TokenKind::LParen => {
                    in_type = false;
                    depth += 1;
                }
                TokenKind::LBracket if in_type => {}
                TokenKind::Ident(text) => {
                    if !in_type && wanted.contains(text.as_str()) {
                        out.entry(text.clone()).or_insert(token.span);
                    }
                }
                _ => {}
            }
        }
        out
    }
}

fn bind_names(parts: &[parser::BindPatternAst]) -> Vec<String> {
    let mut names = Vec::new();
    for part in parts {
        collect_bind_names(part, &mut names);
    }
    names
}

fn collect_bind_names(part: &parser::BindPatternAst, out: &mut Vec<String>) {
    match part {
        parser::BindPatternAst::Name { name, .. } => {
            if name != "_" && !name.is_empty() {
                out.push(name.clone());
            }
        }
        parser::BindPatternAst::Tuple { parts, .. } => {
            for part in parts {
                collect_bind_names(part, out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn offset_of(source: &str, needle: &str, occurrence: usize) -> usize {
        source
            .match_indices(needle)
            .nth(occurrence)
            .map(|(index, _)| index)
            .unwrap_or_else(|| panic!("missing {needle} #{occurrence}"))
    }

    fn resolve_target(model: &LocalModel, offset: usize) -> LocalTarget {
        model
            .target_at(offset)
            .expect("resolve")
            .expect("local target")
    }

    #[test]
    fn renames_parameters_and_body_uses() {
        let source = "fun add(x: Nat, y: Nat): Nat = x + y\n";
        let model = build(Path::new("test.subl"), source);
        let declaration = offset_of(source, "x", 0);
        let target = resolve_target(&model, declaration);
        assert_eq!(target.name, "x");
        assert_eq!(target.spans.len(), 2, "spans: {:?}", target.spans);

        let body = offset_of(source, "x", 1);
        assert_eq!(resolve_target(&model, body).binding, target.binding);
        assert!(model
            .target_at(offset_of(source, "y", 0))
            .unwrap()
            .is_some());
    }

    #[test]
    fn shadowing_resolves_to_innermost_binding() {
        let source =
            "fun main(): IO[Null] = do {\n    var x = 1\n    var y = x + 1\n    print(toStr(y))\n}\n";
        let model = build(Path::new("test.subl"), source);
        let declaration = offset_of(source, "x", 0);
        let target = resolve_target(&model, declaration);
        assert_eq!(
            target.spans.len(),
            2,
            "outer x declaration and initializer use: {:?}",
            target.spans
        );

        let source = "fun main(): IO[Null] = do {\n    var x = 1\n    var x = x + 1\n    print(toStr(x))\n}\n";
        let model = build(Path::new("test.subl"), source);
        let outer = resolve_target(&model, offset_of(source, "x", 0));
        assert_eq!(outer.spans.len(), 2, "outer spans: {:?}", outer.spans);
        let inner = resolve_target(&model, offset_of(source, "x", 1));
        assert_eq!(inner.spans.len(), 2, "inner spans: {:?}", inner.spans);
        assert_ne!(outer.binding, inner.binding);
        // The `x` inside the inner initializer belongs to the outer binding.
        let init_use = offset_of(source, "x", 2);
        assert_eq!(resolve_target(&model, init_use).binding, outer.binding);
        // The final print belongs to the inner binding.
        let print_use = offset_of(source, "x", 3);
        assert_eq!(resolve_target(&model, print_use).binding, inner.binding);
    }

    #[test]
    fn renames_lambda_parameters() {
        let source = "fun main(): IO[Null] = do {\n    var ys = stdlib::listFilter(xs, { it: Nat => it > 2 })\n}\n";
        let model = build(Path::new("test.subl"), source);
        let target = resolve_target(&model, offset_of(source, "it", 0));
        assert_eq!(target.spans.len(), 2, "spans: {:?}", target.spans);
        assert_eq!(
            resolve_target(&model, offset_of(source, "it", 1)).binding,
            target.binding
        );
    }

    #[test]
    fn renames_when_pattern_bindings_per_arm() {
        let source = "fun eval(e: Expr): Nat = when(e) {\n    is Lit(vv) -> vv\n    is Add(aa, bb) -> aa + bb\n}\n";
        let model = build(Path::new("test.subl"), source);
        let v = resolve_target(&model, offset_of(source, "vv", 0));
        assert_eq!(v.spans.len(), 2);
        let a = resolve_target(&model, offset_of(source, "aa", 0));
        assert_eq!(a.spans.len(), 2);
        assert_ne!(v.binding, a.binding);
        assert_eq!(
            resolve_target(&model, offset_of(source, "aa", 1)).binding,
            a.binding
        );
    }

    #[test]
    fn renames_var_destructuring_bindings() {
        let source = "fun main(): IO[Null] = do {\n    var (first, second) = pair\n    print(toStr(first + second))\n}\n";
        let model = build(Path::new("test.subl"), source);
        let first = resolve_target(&model, offset_of(source, "first", 0));
        assert_eq!(first.spans.len(), 2, "spans: {:?}", first.spans);
        let second = resolve_target(&model, offset_of(source, "second", 0));
        assert_eq!(second.spans.len(), 2, "spans: {:?}", second.spans);
        assert_ne!(first.binding, second.binding);
    }

    #[test]
    fn renames_is_bindings_and_when_guards() {
        let source = "fun f(x: Any): Nat = if (x is Point(aa)) aa else 0\n";
        let model = build(Path::new("test.subl"), source);
        let target = resolve_target(&model, offset_of(source, "aa", 0));
        assert_eq!(target.spans.len(), 2, "spans: {:?}", target.spans);
        assert_eq!(
            resolve_target(&model, offset_of(source, "aa", 1)).binding,
            target.binding
        );

        let guarded =
            "fun g(x: Any): Nat = when(x) {\n    is Num(vv) if vv > 0 -> vv\n    else -> 0\n}\n";
        let model = build(Path::new("test.subl"), guarded);
        let target = resolve_target(&model, offset_of(guarded, "vv", 0));
        assert_eq!(target.spans.len(), 3, "guard and body: {:?}", target.spans);
        assert_eq!(
            resolve_target(&model, offset_of(guarded, "vv", 1)).binding,
            target.binding
        );
    }

    #[test]
    fn refuses_capture_conflicts() {
        let source = "fun add(x: Nat, y: Nat): Nat = x + y\n";
        let model = build(Path::new("test.subl"), source);
        let target = resolve_target(&model, offset_of(source, "x", 1));
        let conflict = model.rename_conflict(target.binding, "y");
        assert!(conflict.is_some(), "expected capture conflict");
        assert!(model.rename_conflict(target.binding, "z").is_none());
    }
}

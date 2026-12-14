use std::collections::{BTreeMap, BTreeSet};

use subl_ir::{
    Arm, BinOp, Binding, Callee, Def, DefId, Diagnostic, ExprId, ExprKind, FarkasCertificate,
    FieldDef, FunDef, FunKind, Header, Hir, IrFile, Kind, MatchArm, MethodResolution, Modules,
    Param, Pattern, Prim, Proofs, Prop, PropId, PropKind, RelOp, Resolutions, Scopes, Sources,
    StructDef, SymbolKind, SymbolTable, Syntax, Term, TermPattern, TraitDef, TraitMember, Type,
    TypeId, TypeParamDef, TypeTable,
};

type TypeParams = BTreeMap<String, (u32, Kind)>;

// ── Persistent proof cache (compatibility shims) ────────────────────────
// The implementation now lives in `crate::prover::cache` (v2 file format,
// prover-semantics versioning). These shims keep the historical signatures
// so existing call sites are untouched; the main agent can migrate them to
// the `Prover` facade and delete this block afterwards.

const PROOF_CACHE_VERSION: u64 = crate::prover::cache::PROVER_VERSION;

fn proof_cache_lookup(ns: u64, key: &str) -> Option<bool> {
    crate::prover::cache::PersistentCache::shared().lookup_str_key(ns, key)
}

fn proof_cache_insert(ns: u64, key: &str, value: bool) {
    crate::prover::cache::PersistentCache::shared().insert_str_key(ns, key, value);
}

fn proof_cache_flush() {
    let _ = crate::prover::cache::PersistentCache::shared().flush();
}

/// Immutable name-resolution context for lowering source expressions into
/// structural logic terms. Global definitions are keyed by their dotted
/// qualified names (for example `stdlib.listLength`).
struct TermNames<'a> {
    module: &'a str,
    sigs: &'a BTreeMap<String, FunSig>,
    structs: &'a BTreeMap<String, StructInfo>,
    locals: Option<&'a BTreeMap<String, TypeId>>,
}

fn resolve_mounted_name<T>(map: &BTreeMap<String, T>, name: &str) -> Option<String> {
    if map.contains_key(name) {
        return Some(name.to_string());
    }
    let suffix = format!(".{name}");
    let mut matches = map.keys().filter(|key| key.ends_with(&suffix));
    let first = matches.next()?;
    if matches.next().is_none() {
        Some(first.clone())
    } else {
        None
    }
}

fn scoped_key<T>(map: &BTreeMap<String, T>, module: &str, name: &str) -> Option<String> {
    if name.contains('.') {
        return map.contains_key(name).then(|| name.to_string());
    }
    let mut scope = module;
    loop {
        if !scope.is_empty() {
            let key = format!("{scope}.{name}");
            if map.contains_key(&key) {
                return Some(key);
            }
        }
        match scope.rfind('.') {
            Some(position) => scope = &scope[..position],
            None => break,
        }
    }
    map.contains_key(name).then(|| name.to_string())
}

/// True when an expression mentions `$` or `self`, i.e. it only makes sense
/// inside a contract. Used to skip contract restatements during the
/// proposition-call pre-pass.
fn expr_uses_self(expr: &ExprAst) -> bool {
    match &expr.kind {
        ExprKindAst::Dollar | ExprKindAst::ParamRef(_) => true,
        ExprKindAst::Var(name) => name == "self",
        ExprKindAst::Call { args, .. } | ExprKindAst::Tuple(args) => {
            args.iter().any(expr_uses_self)
        }
        ExprKindAst::MethodCall { receiver, args, .. } => {
            expr_uses_self(receiver) || args.iter().any(expr_uses_self)
        }
        ExprKindAst::Field { receiver, .. } => expr_uses_self(receiver),
        ExprKindAst::BinOp { lhs, rhs, .. } => expr_uses_self(lhs) || expr_uses_self(rhs),
        ExprKindAst::Unary { value, .. } => expr_uses_self(value),
        ExprKindAst::If {
            cond,
            then_branch,
            else_branch,
        } => {
            expr_uses_self(cond)
                || expr_uses_self(then_branch)
                || else_branch.as_ref().is_some_and(|b| expr_uses_self(b))
        }
        ExprKindAst::Lambda { .. } => false,
        ExprKindAst::Index { receiver, index } => expr_uses_self(receiver) || expr_uses_self(index),
        ExprKindAst::Range { start, end } => expr_uses_self(start) || expr_uses_self(end),
        _ => false,
    }
}

fn resolve_term_name(raw: &str, names: Option<&TermNames>) -> String {
    let Some(names) = names else {
        return raw.to_string();
    };
    // Canonical spelling: `::` and `.` both qualify the same symbol, and the
    // signature table is keyed with dots. Normalizing here keeps a call written
    // `mod::f(x)` in one module identical to `f(x)` lowered in `mod`, so facts
    // and goals agree on the term even when the two sides are written
    // differently (loops over terms otherwise see two distinct constants).
    let normalized = raw.replace("::", ".");
    let raw = normalized.as_str();
    if raw.contains('.') {
        return raw.to_string();
    }
    if names.locals.is_some_and(|locals| locals.contains_key(raw)) {
        return raw.to_string();
    }
    if let Some(key) = scoped_key(names.sigs, names.module, raw) {
        return key;
    }
    if let Some(key) = scoped_key(names.structs, names.module, raw) {
        return key;
    }
    raw.to_string()
}

/// Infer the type of a term when it is a local variable or a resolved call.
fn infer_term_type(term: &Term, names: &TermNames) -> Option<TypeId> {
    match term {
        Term::Var(name) => names.locals.and_then(|locals| locals.get(name).copied()),
        Term::App { func, .. } => match func.as_ref() {
            Term::Var(name) => names.sigs.get(name).map(|sig| sig.ret),
            _ => None,
        },
        _ => None,
    }
}

/// Type inference without a locals map: only calls carry enough information.
fn infer_term_type_static(term: &Term, sigs: &BTreeMap<String, FunSig>) -> Option<TypeId> {
    match term {
        Term::App { func, .. } => match func.as_ref() {
            Term::Var(name) => sigs.get(name).map(|sig| sig.ret),
            _ => None,
        },
        _ => None,
    }
}

/// True for the `List[T]` union (used to pick `listMem` for `∈`).
fn is_list_type(types: &TypeTable, ty: TypeId) -> bool {
    match types.get(ty) {
        Type::Named { def, .. } => types
            .union_def(*def)
            .map(|union| {
                let name = union.name.to_ascii_lowercase();
                name == "stdlib.list" || name.ends_with(".list")
            })
            .unwrap_or(false),
        _ => false,
    }
}

fn resolve_struct_name(raw: &str, names: Option<&TermNames>) -> Option<String> {
    let names = names?;
    scoped_key(names.structs, names.module, raw)
}

/// Rewrite `f<args>` propositions that were lowered before the signature table
/// was complete. `f<args>` is the shorthand for `f(args) = True` when `f` is a
/// pre/post-less monomorphic `Bool` function; the early lowering pass cannot see
/// that, so it emits `Custom { name, args }`. Every checker that consumes such a
/// proposition normalises it through this function first.
fn desugar_angle_prop(
    sigs: &BTreeMap<String, FunSig>,
    module: &str,
    types: &TypeTable,
    prop: &Prop,
) -> Prop {
    match &prop.kind {
        PropKind::And(left, right) => Prop {
            kind: PropKind::And(
                Box::new(desugar_angle_prop(sigs, module, types, left)),
                Box::new(desugar_angle_prop(sigs, module, types, right)),
            ),
            span: prop.span,
        },
        PropKind::Or(left, right) => Prop {
            kind: PropKind::Or(
                Box::new(desugar_angle_prop(sigs, module, types, left)),
                Box::new(desugar_angle_prop(sigs, module, types, right)),
            ),
            span: prop.span,
        },
        PropKind::Implies(premise, conclusion) => Prop {
            kind: PropKind::Implies(
                Box::new(desugar_angle_prop(sigs, module, types, premise)),
                Box::new(desugar_angle_prop(sigs, module, types, conclusion)),
            ),
            span: prop.span,
        },
        PropKind::Iff(left, right) => Prop {
            kind: PropKind::Iff(
                Box::new(desugar_angle_prop(sigs, module, types, left)),
                Box::new(desugar_angle_prop(sigs, module, types, right)),
            ),
            span: prop.span,
        },
        PropKind::Not(inner) => Prop {
            kind: PropKind::Not(Box::new(desugar_angle_prop(sigs, module, types, inner))),
            span: prop.span,
        },
        PropKind::Forall { name, ty, body } => Prop {
            kind: PropKind::Forall {
                name: name.clone(),
                ty: *ty,
                body: Box::new(desugar_angle_prop(sigs, module, types, body)),
            },
            span: prop.span,
        },
        PropKind::Exists { name, ty, body } => Prop {
            kind: PropKind::Exists {
                name: name.clone(),
                ty: *ty,
                body: Box::new(desugar_angle_prop(sigs, module, types, body)),
            },
            span: prop.span,
        },
        PropKind::Custom { name, args } => {
            // Deferred `∈` markers: the membership function may live in a module
            // that was not yet registered when the proposition was lowered.
            if (name == "∈list" || name == "∈set" || name == "∈?") && args.len() == 2 {
                let is_list = match name.as_str() {
                    "∈list" => true,
                    "∈set" => false,
                    // Unknown at lowering time: infer from the container term now
                    // that every signature is registered.
                    _ => match infer_term_type_static(&args[1], sigs) {
                        Some(ty) => is_list_type(types, ty),
                        None => false,
                    },
                };
                let wanted = if is_list { "listMem" } else { "myMem" };
                let other = if is_list { "myMem" } else { "listMem" };
                let find = |wanted: &str| {
                    scoped_key(sigs, module, wanted).or_else(|| {
                        sigs.keys()
                            .find(|key| {
                                key.as_str() == wanted || key.ends_with(&format!(".{wanted}"))
                            })
                            .cloned()
                    })
                };
                let found = find(wanted).or_else(|| find(other));
                if let Some(key) = found {
                    return Prop {
                        kind: PropKind::Rel {
                            op: RelOp::Eq,
                            lhs: Term::App {
                                func: Box::new(Term::Var(key)),
                                args: args.clone(),
                            },
                            rhs: Term::Bool(true),
                        },
                        span: prop.span,
                    };
                }
                return prop.clone();
            }
            let lookup_name = name.replace("::", ".");
            let Some(key) = scoped_key(sigs, module, &lookup_name) else {
                return prop.clone();
            };
            let Some(sig) = sigs.get(&key) else {
                return prop.clone();
            };
            if !(sig.pre.is_empty()
                && sig.post.is_empty()
                && sig.type_params.is_empty()
                && matches!(types.get(sig.ret), Type::Prim(Prim::Bool))
                && args.len() == sig.params.len())
            {
                return prop.clone();
            }
            Prop {
                kind: PropKind::Rel {
                    op: RelOp::Eq,
                    lhs: Term::App {
                        func: Box::new(Term::Var(key)),
                        args: args.clone(),
                    },
                    rhs: Term::Bool(true),
                },
                span: prop.span,
            }
        }
        _ => prop.clone(),
    }
}
fn verify_goal(
    types: &TypeTable,
    certificates: &mut Vec<FarkasCertificate>,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    verify_goal_with_strategy(None, types, certificates, facts, goal, self_term, nat_ty)
}

fn verify_goal_with_strategy(
    strategy: Option<crate::prove2::Strategy>,
    types: &TypeTable,
    certificates: &mut Vec<FarkasCertificate>,
    facts: &[Prop],
    goal: &Prop,
    self_term: Option<&Term>,
    nat_ty: TypeId,
) -> bool {
    // One obligation window: nested `prove` entry points reached from here
    // only tighten the deadline (`Budget::reset` takes the minimum), so a
    // single postcondition cannot outlive its budget by re-entering.
    crate::prove2::begin_obligation_budget();
    let trace_verify = std::env::var_os("SUBL_VERIFY_TRACE").is_some();
    if trace_verify {
        eprintln!(
            "[verify] start kind={} facts={}",
            prop_brief(goal),
            facts.len()
        );
    }
    // Split conjunctions so each postcondition is checked independently. This
    // lets a directly asserted fact short-circuit the general proof search and,
    // importantly, avoids running linear-arithmetic certificate extraction over
    // quantified membership facts that are already present verbatim.
    if let PropKind::And(lhs, rhs) = &goal.kind {
        return verify_goal_with_strategy(
            strategy,
            types,
            certificates,
            facts,
            lhs,
            self_term,
            nat_ty,
        ) && verify_goal_with_strategy(
            strategy,
            types,
            certificates,
            facts,
            rhs,
            self_term,
            nat_ty,
        );
    }
    // Postconditions mention `$`. Substitute the return term before the cheap
    // structural/ring checks so `<$ = a + b>` is discharged without entering
    // the full fact-based prover.
    let substituted;
    let fast_goal = match self_term {
        Some(term) => {
            substituted = subst_self(goal, Some(term));
            &substituted
        }
        None => goal,
    };
    if facts
        .iter()
        .any(|fact| prop_eq_ignore_span(fact, fast_goal))
    {
        return true;
    }
    if trace_verify {
        eprintln!("[verify] no direct fact");
    }
    // Opaque `def` alias goals: apply the curried intro fact against the full
    // fact list, bypassing the pruned local set used by search engines.
    if matches!(fast_goal.kind, PropKind::Custom { .. })
        && crate::prove2::custom_goal_prove(types, facts, fast_goal)
    {
        return true;
    }
    // Cheap, sound normalization checks first: reflexive semiring identities and
    // closed-term simplification do not need the fact-based proof search.
    if ring_prove(fast_goal) || simp_prove(fast_goal) {
        return true;
    }
    if trace_verify {
        eprintln!("[verify] before prover");
    }
    crate::prove2::reset_proof_budget();
    let proved = match strategy {
        Some(strategy) => crate::prove2::prove_with_strategy(
            strategy,
            Some(types),
            facts,
            goal,
            self_term,
            nat_ty,
        ),
        None => prove_with_types(types, facts, goal, self_term, nat_ty),
    };
    if trace_verify {
        eprintln!("[verify] prover result={proved}");
    }
    if !proved {
        return false;
    }
    if let Some(proofs) = farkas_certificates(facts, goal, self_term) {
        for proof in proofs {
            certificates.push(FarkasCertificate {
                terms: proof.terms,
                contradiction: proof.contradiction,
                integer: proof.integer,
                case: proof.case,
                span: goal.span,
            });
        }
    }
    true
}

fn prop_brief(prop: &Prop) -> &'static str {
    match &prop.kind {
        PropKind::True => "true",
        PropKind::False => "false",
        PropKind::Rel { .. } => "rel",
        PropKind::TypeOf { .. } => "typeof",
        PropKind::And(_, _) => "and",
        PropKind::Or(_, _) => "or",
        PropKind::Implies(_, _) => "implies",
        PropKind::Iff(_, _) => "iff",
        PropKind::Not(_) => "not",
        PropKind::Atom(_) => "atom",
        PropKind::Companion { .. } => "companion",
        PropKind::Custom { .. } => "custom",
        PropKind::Forall { .. } => "forall",
        PropKind::Exists { .. } => "exists",
        PropKind::ForallProp { .. } => "forall-prop",
        PropKind::ExistsProp { .. } => "exists-prop",
    }
}

fn prop_mentions_self(prop: &Prop) -> bool {
    match &prop.kind {
        PropKind::Atom(_) | PropKind::True | PropKind::False => false,
        PropKind::Rel { lhs, rhs, .. } => term_mentions_self(lhs) || term_mentions_self(rhs),
        PropKind::TypeOf { term, .. } => term_mentions_self(term),
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => prop_mentions_self(left) || prop_mentions_self(right),
        PropKind::Not(inner) => prop_mentions_self(inner),
        PropKind::Companion { args, .. } | PropKind::Custom { args, .. } => {
            args.iter().any(term_mentions_self)
        }
        PropKind::Forall { body, .. }
        | PropKind::Exists { body, .. }
        | PropKind::ForallProp { body, .. }
        | PropKind::ExistsProp { body, .. } => prop_mentions_self(body),
    }
}

fn term_mentions_self(term: &Term) -> bool {
    term_mentions_var(term, "self")
}

fn prop_mentions_var(prop: &Prop, var: &str) -> bool {
    match &prop.kind {
        PropKind::Atom(_) | PropKind::True | PropKind::False => false,
        PropKind::Rel { lhs, rhs, .. } => {
            term_mentions_var(lhs, var) || term_mentions_var(rhs, var)
        }
        PropKind::TypeOf { term, .. } => term_mentions_var(term, var),
        PropKind::And(left, right)
        | PropKind::Or(left, right)
        | PropKind::Implies(left, right)
        | PropKind::Iff(left, right) => {
            prop_mentions_var(left, var) || prop_mentions_var(right, var)
        }
        PropKind::Not(inner) => prop_mentions_var(inner, var),
        PropKind::Companion { args, .. } | PropKind::Custom { args, .. } => {
            args.iter().any(|term| term_mentions_var(term, var))
        }
        PropKind::Forall { body, .. }
        | PropKind::Exists { body, .. }
        | PropKind::ForallProp { body, .. }
        | PropKind::ExistsProp { body, .. } => prop_mentions_var(body, var),
    }
}

fn term_mentions_var(term: &Term, var: &str) -> bool {
    match term {
        Term::Var(name) => name == var,
        Term::SelfValue => false,
        Term::Nat(_) | Term::Rat(_, _) | Term::Str(_) | Term::Bool(_) | Term::Null => false,
        Term::Add(left, right)
        | Term::Sub(left, right)
        | Term::Mul(left, right)
        | Term::Div(left, right)
        | Term::Cmp {
            lhs: left,
            rhs: right,
            ..
        } => term_mentions_var(left, var) || term_mentions_var(right, var),
        Term::App { func, args } => {
            term_mentions_var(func, var) || args.iter().any(|arg| term_mentions_var(arg, var))
        }
        Term::Field { receiver, .. } => term_mentions_var(receiver, var),
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            term_mentions_var(cond, var)
                || term_mentions_var(then_branch, var)
                || term_mentions_var(else_branch, var)
        }
        Term::Lambda { body, .. } => term_mentions_var(body, var),
        Term::Match { scrutinee, arms } => {
            term_mentions_var(scrutinee, var)
                || arms.iter().any(|arm| {
                    arm.guard
                        .as_ref()
                        .is_some_and(|guard| term_mentions_var(guard, var))
                        || term_mentions_var(&arm.body, var)
                })
        }
    }
}

fn collect_conjuncts_prop(prop: &Prop, out: &mut Vec<Prop>) {
    if let PropKind::And(left, right) = &prop.kind {
        collect_conjuncts_prop(left, out);
        collect_conjuncts_prop(right, out);
    } else {
        out.push(prop.clone());
    }
}

use crate::obligations::{ObligationGraph, ObligationId, ObligationKind};
use crate::parser::{
    ArmAst, Ast, BindPatternAst, ExprAst, ExprKindAst, FunAst, IsTargetAst, ParamAst, PatternAst,
    PropAst, StmtAst, TypeAst, TypeKindAst, UnOp, VarDeclAst,
};
use crate::prove::{
    farkas_certificates, linarith_prove, prop_eq_ignore_span, prove_with_types, ring_prove,
    simp_prove, subst_prop_with, subst_self, subst_term, subst_term_with,
};

#[derive(Clone)]
struct FunSig {
    id: DefId,
    module: String,
    is_root: bool,
    is_theorem: bool,
    root_key: String,
    params: Vec<TypeId>,
    ret: TypeId,
    param_names: Vec<String>,
    type_params: Vec<TypeParamDef>,
    dict_params: Vec<DictParamInfo>,
    pre: Vec<Prop>,
    post: Vec<Prop>,
    /// Original AST of the contract, kept so calls written inside the contract
    /// can install their own contract facts once the body's locals exist.
    pre_ast: Option<PropAst>,
    post_ast: Option<PropAst>,
    param_summary: ParamSummary,
}

#[derive(Clone)]
struct DictParamInfo {
    name: String,
    trait_id: DefId,
    type_param: u32,
    trait_args: BTreeMap<u32, TypeId>,
}

#[derive(Clone)]
struct TheoremInfo {
    name: String,
    form: Prop,
    post: Prop,
}

#[derive(Clone)]
struct ConstraintInfo {
    trait_id: DefId,
    dict_name: String,
    trait_args: BTreeMap<u32, TypeId>,
}

#[derive(Clone)]
struct BuiltinSig {
    params: Vec<TypeId>,
    ret: TypeId,
}

#[derive(Clone)]
struct StructInfo {
    def: DefId,
    ty: TypeId,
    type_params: Vec<String>,
    fields: Vec<FieldDef>,
    pre: Vec<Prop>,
    opaque: bool,
}

#[derive(Clone)]
struct ExtSig {
    def: DefId,
    module: String,
    receiver: TypeId,
    /// All receivers of a multi-receiver extension, dispatch one first
    /// (SINGLE-EXPR D-S12). Extra receivers appear in `params` after slot 0.
    receivers: Vec<TypeId>,
    name: String,
    type_params: Vec<TypeParamDef>,
    /// Explicit parameters; the receiver is not included.
    params: Vec<TypeId>,
    ret: TypeId,
    /// `self` followed by the explicit parameter names.
    param_names: Vec<String>,
    pre: Vec<Prop>,
    post: Vec<Prop>,
}

#[derive(Clone, Default)]
struct ParamSummary {
    calls: BTreeMap<String, Vec<Vec<Term>>>,
    returns_param: Option<String>,
    returns_param_call: Option<String>,
}

#[derive(Clone)]
struct LocalContract {
    param_names: Vec<String>,
    pre: Vec<Prop>,
    post: Vec<Prop>,
    fun_ty: TypeId,
    binding_ty: TypeId,
    ret_ty: TypeId,
}

enum LookupResult {
    Found(DefId),
    Missing,
    Ambiguous,
}

#[allow(clippy::too_many_arguments)]
pub fn lower(
    source_hash: [u8; 32],
    sources: Sources,
    syntax: Syntax,
    ast: Ast,
    modules: Modules,
    trusted_modules: BTreeSet<String>,
    kernel_modules: Vec<String>,
    diags: Vec<Diagnostic>,
) -> IrFile {
    // Lowering recurses over source structure (blocks, bind chains, proof
    // terms). Run it on a generously sized stack so large programs do not
    // overflow the caller's default stack.
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("subl-lower".to_string())
            .stack_size(64 * 1024 * 1024)
            .spawn_scoped(scope, move || {
                lower_inner(
                    source_hash,
                    sources,
                    syntax,
                    ast,
                    modules,
                    trusted_modules,
                    kernel_modules,
                    diags,
                )
            })
            .expect("spawn lowering thread")
            .join()
            .unwrap_or_else(|payload| std::panic::resume_unwind(payload))
    })
}

/// Detect the `defset` idiom `∃ m, v. x = myOPair(m, v) ∧ R(m, v)` and
/// return the binders plus `R` with the element replaced by `myOPair(m, v)`.
/// The pair-specialized membership fact built from this is a logical
/// consequence of the general comprehension fact, but it is the shape the
/// kernel prover can actually use: no existential witness synthesis and no
/// projection rewrite are needed when the element is already a pair.
fn defset_pair_specialization(
    body: &Prop,
    elem: &str,
) -> Option<(String, TypeId, String, TypeId, Term, Prop)> {
    fn flatten(prop: &Prop, out: &mut Vec<Prop>) {
        if let PropKind::And(left, right) = &prop.kind {
            flatten(left, out);
            flatten(right, out);
        } else {
            out.push(prop.clone());
        }
    }
    let PropKind::Exists {
        name: m_name,
        ty: m_ty,
        body: inner,
    } = &body.kind
    else {
        return None;
    };
    let PropKind::Exists {
        name: v_name,
        ty: v_ty,
        body: innermost,
    } = &inner.kind
    else {
        return None;
    };
    let mut parts = Vec::new();
    flatten(innermost, &mut parts);
    let mut pair_term = None;
    let mut rest = Vec::new();
    for part in parts {
        let is_pair_eq = matches!(
            &part.kind,
            PropKind::Rel {
                op: RelOp::Eq,
                lhs,
                rhs,
            } if matches!(
                (&lhs, &rhs),
                (Term::Var(x), Term::App { func, args })
                    if x == elem
                        && args == &vec![Term::Var(m_name.clone()), Term::Var(v_name.clone())]
                        && matches!(func.as_ref(), Term::Var(name) if name.rsplit('.').next() == Some("myOPair"))
            )
        );
        if is_pair_eq {
            if let PropKind::Rel { rhs, .. } = &part.kind {
                pair_term = Some(rhs.clone());
            }
        } else {
            rest.push(part);
        }
    }
    let pair_term = pair_term?;
    let mut rest_prop = rest.pop()?;
    while let Some(prev) = rest.pop() {
        rest_prop = Prop {
            kind: PropKind::And(Box::new(prev), Box::new(rest_prop)),
            span: body.span,
        };
    }
    let mut map = BTreeMap::new();
    map.insert(elem.to_string(), pair_term.clone());
    let rest_prop = crate::prove::subst_prop_with(&rest_prop, &map);
    Some((
        m_name.clone(),
        *m_ty,
        v_name.clone(),
        *v_ty,
        pair_term,
        rest_prop,
    ))
}

#[allow(clippy::too_many_arguments)]
fn lower_inner(
    source_hash: [u8; 32],
    sources: Sources,
    syntax: Syntax,
    ast: Ast,
    modules: Modules,
    trusted_modules: BTreeSet<String>,
    kernel_modules: Vec<String>,
    mut diags: Vec<Diagnostic>,
) -> IrFile {
    crate::prove2::clear_proof_cache();
    crate::config::clear_nat_returning();

    crate::obligations::reset_obligation_stats();
    // Namespace for the persistent proof cache: any source edit invalidates it.
    let proof_cache_ns = {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        PROOF_CACHE_VERSION.hash(&mut hasher);
        for file in &sources.files {
            file.path.hash(&mut hasher);
            file.text.hash(&mut hasher);
        }
        hasher.finish()
    };
    let timing = std::env::var_os("SUBL_TIMING").is_some();
    let lower_start = std::time::Instant::now();
    let mut types = TypeTable::new();
    let mut symbols = SymbolTable::default();
    let mut hir = Hir::default();
    let mut props: Vec<Prop> = Vec::new();
    let mut certificates: Vec<FarkasCertificate> = Vec::new();
    let module_names: BTreeSet<String> = modules
        .modules
        .iter()
        .map(|module| module.name.clone())
        .collect();

    let str_ty = types.prim(Prim::Str);
    let nat_ty = types.prim(Prim::Nat);
    let rat_ty = types.prim(Prim::Rat);
    let bool_ty = types.prim(Prim::Bool);
    let null_ty = types.prim(Prim::Null);
    let any_ty = types.prim(Prim::Any);
    let io_null = types.io(null_ty);

    let mut builtins: BTreeMap<String, BuiltinSig> = BTreeMap::new();
    builtins.insert(
        "print".to_string(),
        BuiltinSig {
            params: vec![str_ty],
            ret: io_null,
        },
    );
    builtins.insert(
        "toStr".to_string(),
        BuiltinSig {
            params: vec![any_ty],
            ret: str_ty,
        },
    );

    // ── Pass 0: register all type names so forward references work ──
    let mut type_names: BTreeMap<String, TypeId> = BTreeMap::new();
    let mut struct_ids: BTreeMap<String, DefId> = BTreeMap::new();
    let mut union_ids: BTreeMap<String, DefId> = BTreeMap::new();
    let mut alias_ids: BTreeMap<String, DefId> = BTreeMap::new();
    let mut trait_ids: BTreeMap<String, DefId> = BTreeMap::new();

    // `type Bool = True | False` together with the empty structs `True` and
    // `False` is the surface definition of the built-in boolean type. The
    // implementation keeps that type primitive, so these declarations are
    // recognized and mapped to `Prim::Bool` rather than creating new data.
    let bool_surface = ast.unions.iter().any(|decl| {
        decl.name == "Bool"
            && decl.type_params.is_empty()
            && decl.members.len() == 2
            && decl.members.iter().all(|member| {
                matches!(&member.kind, TypeKindAst::Named(name, args)
                    if args.is_empty() && (name == "True" || name == "False"))
            })
            && decl
                .members
                .iter()
                .any(|member| matches!(&member.kind, TypeKindAst::Named(name, _) if name == "True"))
            && decl.members.iter().any(
                |member| matches!(&member.kind, TypeKindAst::Named(name, _) if name == "False"),
            )
    });

    for decl in &ast.structs {
        if bool_surface && (decl.name == "True" || decl.name == "False") {
            continue;
        }
        let key = qualified(&decl.module, &decl.name);
        if type_names.contains_key(&key) {
            diags.push(
                Diagnostic::error("E-DUPLICATE-DEF", format!("重复定义类型 `{key}`"))
                    .with_span(decl.span),
            );
            continue;
        }
        let id = symbols.add(&key, mangle(&key), SymbolKind::Struct, decl.span);
        let ty = types.add_struct(id, &key);
        if let Some(def) = types.struct_def_mut(id) {
            def.type_params = decl
                .type_params
                .iter()
                .map(|param| param.name.clone())
                .collect();
            def.opaque = decl.opaque;
            if decl.opaque {
                def.singleton = false;
            }
        }
        type_names.insert(key.clone(), ty);
        struct_ids.insert(key, id);
    }

    for decl in &ast.unions {
        let key = qualified(&decl.module, &decl.name);
        if bool_surface && decl.name == "Bool" {
            type_names.insert(key, bool_ty);
            continue;
        }
        if type_names.contains_key(&key) {
            diags.push(
                Diagnostic::error("E-DUPLICATE-DEF", format!("重复定义类型 `{key}`"))
                    .with_span(decl.span),
            );
            continue;
        }
        let id = symbols.add(&key, mangle(&key), SymbolKind::Union, decl.span);
        let ty = types.add_union(id, &key);
        if let Some(def) = types.union_def_mut(id) {
            def.type_params = decl
                .type_params
                .iter()
                .map(|param| TypeParamDef {
                    name: param.name.clone(),
                    kind: param.kind,
                    constraint: None,
                })
                .collect();
        }
        type_names.insert(key.clone(), ty);
        union_ids.insert(key, id);
    }

    for decl in &ast.aliases {
        let key = qualified(&decl.module, &decl.name);
        if type_names.contains_key(&key) {
            diags.push(
                Diagnostic::error("E-DUPLICATE-DEF", format!("重复定义类型 `{key}`"))
                    .with_span(decl.span),
            );
            continue;
        }
        let id = symbols.add(&key, mangle(&key), SymbolKind::Alias, decl.span);
        let ty = types.add_alias(id, &key);
        if let Some(def) = types.alias_def_mut(id) {
            def.type_params = decl
                .type_params
                .iter()
                .map(|param| TypeParamDef {
                    name: param.name.clone(),
                    kind: param.kind,
                    constraint: None,
                })
                .collect();
        }
        type_names.insert(key.clone(), ty);
        alias_ids.insert(key, id);
    }

    for decl in &ast.traits {
        let key = qualified(&decl.module, &decl.name);
        if type_names.contains_key(&key) {
            diags.push(
                Diagnostic::error("E-DUPLICATE-DEF", format!("重复定义类型 `{key}`"))
                    .with_span(decl.span),
            );
            continue;
        }
        let id = symbols.add(&key, mangle(&key), SymbolKind::Trait, decl.span);
        let ty = types.add_trait(id, &key);
        type_names.insert(key.clone(), ty);
        trait_ids.insert(key, id);
    }

    // ── Pass 1: struct fields ──
    for decl in &ast.structs {
        let key = qualified(&decl.module, &decl.name);
        let Some(id) = struct_ids.get(&key).copied() else {
            continue;
        };
        let mut fields = Vec::new();
        let mut params_map: TypeParams = BTreeMap::new();
        for (index, param) in decl.type_params.iter().enumerate() {
            params_map.insert(param.name.clone(), (index as u32, Kind::Type));
        }
        for field in &decl.fields {
            let ty = resolve_type_in(
                &mut types,
                &type_names,
                &decl.module,
                &params_map,
                &field.ty,
                &mut diags,
            );
            fields.push(FieldDef {
                name: field.name.clone(),
                ty,
            });
        }
        if let Some(def) = types.struct_def_mut(id) {
            def.singleton = fields.is_empty();
            def.fields = fields;
        }
    }

    // ── Pass 2: union members ──
    for decl in &ast.unions {
        let key = qualified(&decl.module, &decl.name);
        let Some(id) = union_ids.get(&key).copied() else {
            continue;
        };
        let mut params_map: TypeParams = BTreeMap::new();
        for (index, param) in decl.type_params.iter().enumerate() {
            params_map.insert(param.name.clone(), (index as u32, param.kind));
        }
        let mut members = Vec::new();
        for member in &decl.members {
            let ty = resolve_type_in(
                &mut types,
                &type_names,
                &decl.module,
                &params_map,
                member,
                &mut diags,
            );
            match types.get(ty) {
                Type::Prim(Prim::Any) | Type::Prim(Prim::Nothing) => diags.push(
                    Diagnostic::error("E-UNION-MEMBER", "`Any`/`Nothing` 不能作为联合成员")
                        .with_span(decl.span),
                ),
                Type::Prim(_) => members.push(ty),
                _ => match type_head_def(&types, ty) {
                    Some(member_id)
                        if types.struct_def(member_id).is_some()
                            || types.union_def(member_id).is_some()
                            || types.trait_def(member_id).is_some() =>
                    {
                        members.push(ty)
                    }
                    _ => diags.push(
                        Diagnostic::error(
                            "E-UNION-MEMBER",
                            "联合成员必须是可运行时判别的类型（原始类型、struct、trait 或联合）",
                        )
                        .with_span(decl.span),
                    ),
                },
            }
        }
        if let Some(def) = types.union_def_mut(id) {
            def.members = members;
        }
    }

    // ── Pass 2.5: type aliases ──
    let alias_by_key: BTreeMap<String, &crate::parser::AliasAst> = ast
        .aliases
        .iter()
        .map(|decl| (qualified(&decl.module, &decl.name), decl))
        .collect();
    let alias_key_by_id: BTreeMap<DefId, String> = alias_ids
        .iter()
        .map(|(key, id)| (*id, key.clone()))
        .collect();

    // Alias-to-alias dependencies, resolved in topological order so forward
    // references work. A dependency cycle is diagnosed and left unresolved.
    let mut dependencies: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (key, decl) in &alias_by_key {
        let mut names = BTreeSet::new();
        collect_type_names(&decl.target, &mut names);
        let type_param_names: BTreeSet<&str> = decl
            .type_params
            .iter()
            .map(|param| param.name.as_str())
            .collect();
        let mut deps = BTreeSet::new();
        for name in names {
            if type_param_names.contains(name.as_str()) {
                continue;
            }
            let Some(ty) = lookup_type(&type_names, &decl.module, &name) else {
                continue;
            };
            if let Type::Named { def, .. } = types.get(ty) {
                if let Some(dependency) = alias_key_by_id.get(def) {
                    deps.insert(dependency.clone());
                }
            }
        }
        dependencies.insert(key.clone(), deps);
    }

    let mut resolved: BTreeSet<String> = BTreeSet::new();
    loop {
        let ready: Vec<String> = dependencies
            .iter()
            .filter(|(key, deps)| {
                !resolved.contains(*key) && deps.iter().all(|dep| resolved.contains(dep))
            })
            .map(|(key, _)| key.clone())
            .collect();
        if ready.is_empty() {
            break;
        }
        for key in ready {
            let decl = alias_by_key[&key];
            let id = alias_ids[&key];
            let mut params_map: TypeParams = BTreeMap::new();
            for (index, param) in decl.type_params.iter().enumerate() {
                params_map.insert(param.name.clone(), (index as u32, param.kind));
            }
            let target = resolve_type_in(
                &mut types,
                &type_names,
                &decl.module,
                &params_map,
                &decl.target,
                &mut diags,
            );
            if let Some(def) = types.alias_def_mut(id) {
                def.target = target;
            }
            resolved.insert(key);
        }
    }

    for (key, _) in dependencies
        .iter()
        .filter(|(key, _)| !resolved.contains(*key))
    {
        let decl = alias_by_key[key];
        diags.push(
            Diagnostic::error("E-ALIAS-CYCLE", format!("类型别名 `{key}` 存在循环依赖"))
                .with_span(decl.span),
        );
    }

    // ── Pass 3: trait members ──
    for decl in &ast.traits {
        let key = qualified(&decl.module, &decl.name);
        let Some(id) = trait_ids.get(&key).copied() else {
            continue;
        };
        let mut params_map: TypeParams = BTreeMap::new();
        for (index, param) in decl.type_params.iter().enumerate() {
            params_map.insert(param.name.clone(), (index as u32, param.kind));
        }

        let mut members = Vec::new();
        for member in &decl.members {
            let base = params_map
                .values()
                .map(|(index, _)| *index + 1)
                .max()
                .unwrap_or(0);
            let mut member_map = params_map.clone();
            let mut member_type_params = Vec::new();
            for (offset, param) in member.type_params.iter().enumerate() {
                let index = base + offset as u32;
                member_map.insert(param.name.clone(), (index, param.kind));
                member_type_params.push((index, param.kind));
            }
            let params: Vec<TypeId> = member
                .params
                .iter()
                .map(|param| {
                    resolve_type_in(
                        &mut types,
                        &type_names,
                        &decl.module,
                        &member_map,
                        &param.ty,
                        &mut diags,
                    )
                })
                .collect();
            let ret = resolve_type_in(
                &mut types,
                &type_names,
                &decl.module,
                &member_map,
                &member.ret,
                &mut diags,
            );
            // Member contracts may mention `∈` and calls: give the
            // proposition lowerer a name-resolution context (signatures are
            // not built yet, but module names and local parameters suffice).
            let self_ty = types
                .type_of_def(id)
                .unwrap_or_else(|| types.prim(Prim::Null));
            let member_locals: BTreeMap<String, TypeId> =
                std::iter::once(("self".to_string(), self_ty))
                    .chain(
                        member
                            .params
                            .iter()
                            .zip(params.iter())
                            .map(|(param, ty)| (param.name.clone(), *ty)),
                    )
                    .collect();
            // Pass 3 runs before the signature/struct tables are built, so
            // the context carries only the module and the local parameters.
            let no_sigs: BTreeMap<String, FunSig> = BTreeMap::new();
            let no_structs: BTreeMap<String, StructInfo> = BTreeMap::new();
            let term_names = TermNames {
                module: &decl.module,
                sigs: &no_sigs,
                structs: &no_structs,
                locals: Some(&member_locals),
            };
            let pre = match &member.pre {
                Some(ast) => prop_of_ast(
                    ast,
                    member.span,
                    &mut types,
                    &type_names,
                    &decl.module,
                    &member_map,
                    &mut diags,
                    Some(&term_names),
                )
                .into_iter()
                .collect(),
                None => Vec::new(),
            };
            let post = match &member.post {
                Some(ast) => prop_of_ast(
                    ast,
                    member.span,
                    &mut types,
                    &type_names,
                    &decl.module,
                    &member_map,
                    &mut diags,
                    Some(&term_names),
                )
                .into_iter()
                .collect(),
                None => Vec::new(),
            };
            members.push(TraitMember {
                name: member.name.clone(),
                type_params: member_type_params,
                params,
                ret,
                param_names: std::iter::once("self".to_string())
                    .chain(member.params.iter().map(|param| param.name.clone()))
                    .collect(),
                pre,
                post,
            });
        }
        let type_params = decl
            .type_params
            .iter()
            .map(|param| TypeParamDef {
                name: param.name.clone(),
                kind: param.kind,
                constraint: None,
            })
            .collect::<Vec<_>>();
        let mut parents = Vec::new();
        let mut parent_args = Vec::new();
        for parent in &decl.parents {
            let ty = resolve_type_in(
                &mut types,
                &type_names,
                &decl.module,
                &params_map,
                parent,
                &mut diags,
            );
            match types.trait_of_type(ty).map(|def| def.id) {
                Some(parent_id) => {
                    let args = match types.get(ty).clone() {
                        Type::Named { args, .. } => args,
                        _ => Vec::new(),
                    };
                    if let Some(def) = types.trait_def(parent_id) {
                        if def.type_params.len() != args.len() {
                            diags.push(
                                Diagnostic::error(
                                    "E-GENERIC-ARITY",
                                    format!(
                                        "父 trait `{}` 期望 {} 个类型实参，实际 {} 个",
                                        def.name,
                                        def.type_params.len(),
                                        args.len()
                                    ),
                                )
                                .with_span(decl.span),
                            );
                        }
                    }
                    parents.push(parent_id);
                    parent_args.push(args);
                }
                None => diags.push(
                    Diagnostic::error(
                        "E-TRAIT-UNKNOWN",
                        format!("父 trait `{}` 不是 trait", type_label(&types, &symbols, ty)),
                    )
                    .with_span(decl.span),
                ),
            }
        }
        if let Some(def) = types.trait_def_mut(id) {
            def.members = members;
            def.parents = parents;
            def.parent_args = parent_args;
            def.type_params = type_params;
        }
    }

    let mut global_facts: Vec<Prop> = Vec::new();
    // Axioms from isolated modules are only visible inside that module subtree.
    let mut isolated_facts: Vec<(Prop, String)> = Vec::new();

    fn is_isolated_module(module: &str) -> bool {
        module == "foundations.real"
            || module.starts_with("foundations.real.")
            || module == "foundations.parity"
            || module.starts_with("foundations.parity.")
    }

    let structs: BTreeMap<String, StructInfo> = ast
        .structs
        .iter()
        .filter_map(|decl| {
            let key = qualified(&decl.module, &decl.name);
            let def = *struct_ids.get(&key)?;
            let ty = *type_names.get(&key)?;
            let fields = types
                .struct_def(def)
                .map(|def: &StructDef| def.fields.clone())
                .unwrap_or_default();
            let type_params = types
                .struct_def(def)
                .map(|def| def.type_params.clone())
                .unwrap_or_default();
            let opaque = types.struct_def(def).map(|def| def.opaque).unwrap_or(false);
            let mut params_map: BTreeMap<String, (u32, Kind)> = BTreeMap::new();
            for (index, param) in decl.type_params.iter().enumerate() {
                params_map.insert(param.name.clone(), (index as u32, param.kind));
            }
            let pre = decl
                .pre
                .as_ref()
                .and_then(|ast| {
                    prop_of_ast(
                        ast,
                        decl.span,
                        &mut types,
                        &type_names,
                        &decl.module,
                        &params_map,
                        &mut diags,
                        None,
                    )
                })
                .into_iter()
                .collect();
            Some((
                key,
                StructInfo {
                    def,
                    ty,
                    type_params,
                    fields,
                    pre,
                    opaque,
                },
            ))
        })
        .collect();

    // ── Pass 4: functions and extensions ──
    let mut sigs: BTreeMap<String, FunSig> = BTreeMap::new();
    let mut global_exts: Vec<ExtSig> = Vec::new();
    let mut pending_exts: Vec<(usize, ExtSig)> = Vec::new();

    for (index, fun) in ast.funs.iter().enumerate() {
        let mut params_map: TypeParams = BTreeMap::new();
        for (param_index, type_param) in fun.type_params.iter().enumerate() {
            params_map.insert(
                type_param.name.clone(),
                (param_index as u32, type_param.kind),
            );
        }

        let params: Vec<TypeId> = fun
            .params
            .iter()
            .map(|param| {
                resolve_type_in(
                    &mut types,
                    &type_names,
                    &fun.module,
                    &params_map,
                    &param.ty,
                    &mut diags,
                )
            })
            .collect();
        let ret = resolve_type_in(
            &mut types,
            &type_names,
            &fun.module,
            &params_map,
            &fun.ret,
            &mut diags,
        );

        if !fun.receiver.is_empty() {
            let receiver = resolve_type_in(
                &mut types,
                &type_names,
                &fun.module,
                &params_map,
                &fun.receiver[0],
                &mut diags,
            );
            let mut ext_locals: BTreeMap<String, TypeId> = BTreeMap::new();
            ext_locals.insert("self".to_string(), receiver);
            let mut receivers = vec![receiver];
            for (offset, extra) in fun.receiver.iter().skip(1).enumerate() {
                let ty = resolve_type_in(
                    &mut types,
                    &type_names,
                    &fun.module,
                    &params_map,
                    extra,
                    &mut diags,
                );
                receivers.push(ty);
                ext_locals.insert(format!("self{}", offset + 2), ty);
            }
            for (param, ty) in fun.params.iter().zip(params.iter()) {
                ext_locals.insert(param.name.clone(), *ty);
            }
            let term_names = TermNames {
                module: &fun.module,
                sigs: &sigs,
                structs: &structs,
                locals: Some(&ext_locals),
            };
            let mut pre = match &fun.pre {
                Some(ast) => prop_of_ast(
                    ast,
                    fun.span,
                    &mut types,
                    &type_names,
                    &fun.module,
                    &params_map,
                    &mut diags,
                    Some(&term_names),
                )
                .into_iter()
                .collect(),
                None => Vec::new(),
            };
            let mut post = match &fun.post {
                Some(ast) => prop_of_ast(
                    ast,
                    fun.span,
                    &mut types,
                    &type_names,
                    &fun.module,
                    &params_map,
                    &mut diags,
                    Some(&term_names),
                )
                .into_iter()
                .collect(),
                None => Vec::new(),
            };
            let ext_names: Vec<String> = std::iter::once("self".to_string())
                .chain((0..fun.receiver.len() - 1).map(|offset| format!("self{}", offset + 2)))
                .chain(fun.params.iter().map(|param| param.name.clone()))
                .collect();
            normalize_param_refs(&mut pre, &ext_names, fun.span, &mut diags);
            normalize_param_refs(&mut post, &ext_names, fun.span, &mut diags);
            let label = type_label(&types, &symbols, receiver);
            let module_prefix = if fun.module.is_empty() {
                String::new()
            } else {
                format!("{}_", mangle(&fun.module))
            };
            let base = format!(
                "{module_prefix}{}_{}",
                type_mangle(&types, &symbols, receiver),
                mangle(&fun.name)
            );
            let mangled = format!("{base}_{}", symbols.defs.len());
            let display = if fun.module.is_empty() {
                format!("{label}.{}", fun.name)
            } else {
                format!("{}.{label}.{}", fun.module, fun.name)
            };
            let id = symbols.add(display, mangled, SymbolKind::Fun, fun.span);
            let ext = ExtSig {
                def: id,
                module: fun.module.clone(),
                receiver,
                receivers: receivers.clone(),
                name: fun.name.clone(),
                type_params: fun
                    .type_params
                    .iter()
                    .map(|param| TypeParamDef {
                        name: param.name.clone(),
                        kind: param.kind,
                        constraint: None,
                    })
                    .collect(),
                params: receivers
                    .iter()
                    .skip(1)
                    .copied()
                    .chain(params.iter().copied())
                    .collect(),
                ret,
                param_names: std::iter::once("self".to_string())
                    .chain(
                        (0..fun.receiver.len().saturating_sub(1))
                            .map(|offset| format!("self{}", offset + 2)),
                    )
                    .chain(fun.params.iter().map(|param| param.name.clone()))
                    .collect(),
                pre,
                post,
            };
            global_exts.push(ext.clone());
            pending_exts.push((index, ext));
        } else {
            let key = qualified(&fun.module, &fun.name);
            if sigs.contains_key(&key) {
                diags.push(
                    Diagnostic::error("E-DUPLICATE-DEF", format!("重复定义 `{key}`"))
                        .with_span(fun.span),
                );
                continue;
            }

            if fun.is_root && !trusted_modules.contains(&fun.module) {
                diags.push(
                    Diagnostic::error("E-ROOT-NOT-TRUSTED", "只有受信 stdlib 模块可以声明 `@root`")
                        .with_span(fun.span),
                );
            }

            let mut type_params = Vec::new();
            let mut dict_params = Vec::new();
            for (param_index, type_param) in fun.type_params.iter().enumerate() {
                let constraint = match &type_param.constraint {
                    Some(ast) => {
                        let trait_id = match lookup_type(&type_names, &fun.module, &ast.name) {
                            Some(ty) => match types.trait_of_type(ty) {
                                Some(def) => Some(def.id),
                                None => {
                                    diags.push(
                                        Diagnostic::error(
                                            "E-TRAIT-UNKNOWN",
                                            format!("类型参数约束 `{}` 不是 trait", ast.name),
                                        )
                                        .with_span(fun.span),
                                    );
                                    None
                                }
                            },
                            None => {
                                diags.push(
                                    Diagnostic::error(
                                        "E-TRAIT-UNKNOWN",
                                        format!("未知 trait `{}`", ast.name),
                                    )
                                    .with_span(fun.span),
                                );
                                None
                            }
                        };
                        trait_id.map(|trait_id| {
                            let args: Vec<TypeId> = ast
                                .args
                                .iter()
                                .map(|arg| {
                                    resolve_type_in(
                                        &mut types,
                                        &type_names,
                                        &fun.module,
                                        &params_map,
                                        arg,
                                        &mut diags,
                                    )
                                })
                                .collect();
                            if let Some(def) = types.trait_def(trait_id) {
                                if def
                                    .type_params
                                    .iter()
                                    .all(|param| param.kind != Kind::Constructor)
                                    && def.type_params.len() != args.len()
                                {
                                    diags.push(
                                        Diagnostic::error(
                                            "E-GENERIC-ARITY",
                                            format!(
                                                "约束 `{}` 期望 {} 个类型实参，实际 {} 个",
                                                ast.name,
                                                def.type_params.len(),
                                                args.len()
                                            ),
                                        )
                                        .with_span(fun.span),
                                    );
                                }
                            }
                            (trait_id, args)
                        })
                    }
                    None => None,
                };

                type_params.push(TypeParamDef {
                    name: type_param.name.clone(),
                    kind: type_param.kind,
                    constraint: constraint.as_ref().map(|(trait_id, _)| *trait_id),
                });

                if let Some((trait_id, trait_args)) = constraint {
                    let trait_name = symbols.get(trait_id).mangled.clone();
                    dict_params.push(DictParamInfo {
                        name: format!("dict_{}_{}", trait_name, type_param.name),
                        trait_id,
                        type_param: param_index as u32,
                        trait_args: trait_args
                            .iter()
                            .enumerate()
                            .map(|(index, ty)| (index as u32, *ty))
                            .collect(),
                    });
                }
            }

            let id = symbols.add(
                &key,
                mangle(&key),
                if fun.is_root {
                    SymbolKind::Root
                } else {
                    SymbolKind::Fun
                },
                fun.span,
            );
            let param_names: Vec<String> =
                fun.params.iter().map(|param| param.name.clone()).collect();
            let param_locals: BTreeMap<String, TypeId> = fun
                .params
                .iter()
                .zip(params.iter())
                .map(|(param, ty)| (param.name.clone(), *ty))
                .collect();
            let term_names = TermNames {
                module: &fun.module,
                sigs: &sigs,
                structs: &structs,
                locals: Some(&param_locals),
            };
            let mut pre = match &fun.pre {
                Some(ast) => prop_of_ast(
                    ast,
                    fun.span,
                    &mut types,
                    &type_names,
                    &fun.module,
                    &params_map,
                    &mut diags,
                    Some(&term_names),
                )
                .into_iter()
                .collect(),
                None => Vec::new(),
            };
            let mut post = match &fun.post {
                Some(ast) => prop_of_ast(
                    ast,
                    fun.span,
                    &mut types,
                    &type_names,
                    &fun.module,
                    &params_map,
                    &mut diags,
                    Some(&term_names),
                )
                .into_iter()
                .collect(),
                None => Vec::new(),
            };
            normalize_param_refs(&mut pre, &param_names, fun.span, &mut diags);
            normalize_param_refs(&mut post, &param_names, fun.span, &mut diags);
            sigs.insert(
                key,
                FunSig {
                    id,
                    module: fun.module.clone(),
                    is_root: fun.is_root,
                    is_theorem: fun.is_theorem,
                    root_key: fun.name.clone(),
                    params,
                    ret,
                    param_names,
                    type_params,
                    dict_params,
                    pre,
                    post,
                    pre_ast: fun.pre.clone(),
                    post_ast: fun.post.clone(),
                    param_summary: summarize_params(&fun.body, &fun.params),
                },
            );
        }
    }

    for (index, def) in ast.set_defs.iter().enumerate() {
        let mut params = Vec::new();
        let mut param_names = Vec::new();
        for param in &def.params {
            params.push(resolve_type_in(
                &mut types,
                &type_names,
                &def.module,
                &BTreeMap::new(),
                &param.ty,
                &mut diags,
            ));
            param_names.push(param.name.clone());
        }
        let set_type_ast = crate::parser::TypeAst {
            kind: crate::parser::TypeKindAst::Named("Set".to_string(), Vec::new()),
            span: def.span,
        };
        let ret = resolve_type_in(
            &mut types,
            &type_names,
            &def.module,
            &BTreeMap::new(),
            &set_type_ast,
            &mut diags,
        );
        let def_key = qualified(&def.module, &def.name);
        if sigs.contains_key(&def_key) {
            diags.push(
                Diagnostic::error(
                    "E-DEF-NAME-CLASH",
                    format!("`defset {}` 与同模块的其它声明重名", def.name),
                )
                .with_span(def.span),
            );
        }
        sigs.insert(
            def_key,
            FunSig {
                id: DefId((ast.funs.len() + index) as u32),
                module: def.module.clone(),
                is_root: false,
                is_theorem: false,
                root_key: def.name.clone(),
                params,
                ret,
                param_names,
                type_params: Vec::new(),
                dict_params: Vec::new(),
                pre: Vec::new(),
                post: Vec::new(),
                pre_ast: None,
                post_ast: None,
                param_summary: ParamSummary::default(),
            },
        );
    }

    // Type facts derived from signatures:
    //   ∀ p... . (p : T) → ... → (f(p, ...) : R)
    // The prover cannot otherwise derive the type of a function application,
    // which blocks call preconditions such as `(myPair(n, m) : Set)`.
    for (key, sig) in &sigs {
        // Functions whose declared return type is exactly `Nat` are registered
        // so the arithmetic engine can add `0 ≤ f(args)` even when `f` is
        // generic (generic functions get no ground return-type fact below).
        if matches!(types.get(sig.ret), Type::Prim(Prim::Nat)) {
            crate::config::register_nat_returning(key);
        }
        if !sig.type_params.is_empty() || sig.param_names.len() != sig.params.len() {
            continue;
        }
        let span = subl_ir::Span::new(subl_ir::FileId(0), 0, 0);
        let app = Term::App {
            func: Box::new(Term::Var(key.clone())),
            args: sig
                .param_names
                .iter()
                .map(|name| Term::Var(name.clone()))
                .collect(),
        };
        let mut prop = Prop {
            kind: PropKind::TypeOf {
                term: app,
                ty: sig.ret,
            },
            span,
        };
        let pairs: Vec<(String, TypeId)> = sig
            .param_names
            .iter()
            .cloned()
            .zip(sig.params.iter().cloned())
            .collect();
        for (name, ty) in pairs.iter().rev() {
            prop = Prop {
                kind: PropKind::Implies(
                    Box::new(Prop {
                        kind: PropKind::TypeOf {
                            term: Term::Var(name.clone()),
                            ty: *ty,
                        },
                        span,
                    }),
                    Box::new(prop),
                ),
                span,
            };
        }
        for (name, ty) in pairs.iter().rev() {
            prop = Prop {
                kind: PropKind::Forall {
                    name: name.clone(),
                    ty: *ty,
                    body: Box::new(prop),
                },
                span,
            };
        }
        global_facts.push(prop);
    }

    // Register δ-rules for non-opaque function definitions so the prover can
    // unfold e.g. `mySuccSet(n) = myUnion(myPair(n, mySingleton(n)))` during
    // quantified-goal and fact-premise matching.
    crate::prove2::clear_defs();
    for fun in &ast.funs {
        if fun.is_opaque || fun.is_theorem || !fun.type_params.is_empty() {
            continue;
        }
        let key = qualified(&fun.module, &fun.name);
        let Some(sig) = sigs.get(&key) else {
            continue;
        };
        if sig.param_names.len() != sig.params.len() {
            continue;
        }
        let mut locals: BTreeMap<String, TypeId> = BTreeMap::new();
        for (name, ty) in sig.param_names.iter().zip(sig.params.iter()) {
            locals.insert(name.clone(), *ty);
        }
        let names = TermNames {
            module: &fun.module,
            sigs: &sigs,
            structs: &structs,
            locals: Some(&locals),
        };
        if let Some(body) = term_of_ast_with(&fun.body, Some(&names)) {
            crate::prove2::register_def(key, sig.param_names.clone(), body);
        }
    }

    if timing {
        eprintln!("lower pass0-4={:?}", lower_start.elapsed());
    }

    // ── Pass 5: bodies ──
    let theorem_forms: Vec<TheoremInfo> = sigs
        .values()
        .filter(|sig| sig.is_theorem)
        .map(|sig| {
            let span = sig
                .post
                .first()
                .map(|prop| prop.span)
                .or_else(|| sig.pre.first().map(|prop| prop.span))
                .unwrap_or_else(|| subl_ir::Span::new(subl_ir::FileId(0), 0, 0));
            let post = sig.post.first().cloned().unwrap_or(Prop {
                kind: PropKind::True,
                span,
            });
            let mut form = post.clone();
            if let Some(pre) = sig.pre.first() {
                form = Prop {
                    kind: PropKind::Implies(Box::new(pre.clone()), Box::new(form)),
                    span,
                };
            }
            let any = types.prim(Prim::Any);
            for (name, ty) in sig.param_names.iter().zip(sig.params.iter()).rev() {
                let premise = Prop {
                    kind: PropKind::TypeOf {
                        term: Term::Var(name.clone()),
                        ty: *ty,
                    },
                    span,
                };
                form = Prop {
                    kind: PropKind::Implies(Box::new(premise), Box::new(form)),
                    span,
                };
                form = Prop {
                    kind: PropKind::Forall {
                        name: name.clone(),
                        ty: any,
                        body: Box::new(form),
                    },
                    span,
                };
            }
            for param in sig.type_params.iter().rev() {
                if param.kind == Kind::Prop {
                    form = Prop {
                        kind: PropKind::ForallProp {
                            name: param.name.clone(),
                            body: Box::new(form),
                        },
                        span,
                    };
                }
            }
            TheoremInfo {
                name: qualified(&sig.module, &sig.root_key),
                form,
                post,
            }
        })
        .collect();

    // ── Nullary function types ──
    // A ground type premise such as `r() : R` should be provable from the
    // function signature. The prover sees terms, not signatures, so publish
    // these ground TypeOf facts once.
    let type_span = subl_ir::Span::new(subl_ir::FileId(0), 0, 0);
    for sig in sigs.values() {
        if sig.is_theorem || !sig.params.is_empty() {
            continue;
        }
        let term = Term::App {
            func: Box::new(Term::Var(qualified(&sig.module, &sig.root_key))),
            args: Vec::new(),
        };
        global_facts.push(Prop {
            kind: PropKind::TypeOf { term, ty: sig.ret },
            span: type_span,
        });
    }

    // ── Struct field projections ──
    // `Ctor(a, b).fst = a` is definitional. Publishing these equations lets
    // `#simp`, case analysis, and ordinary unfolding reduce field accesses on
    // constructor values instead of leaving `Field(Ctor(...), name)` stuck.
    let any_ty = types.prim(Prim::Any);
    for (constructor, info) in &structs {
        let fields = types
            .struct_def(info.def)
            .map(|def| def.fields.clone())
            .unwrap_or_default();
        if fields.is_empty() {
            continue;
        }
        let params: Vec<String> = (0..fields.len())
            .map(|index| format!("__field_{}_{}", info.def.0, index))
            .collect();
        for (field_index, field) in fields.iter().enumerate() {
            let args: Vec<Term> = params.iter().map(|name| Term::Var(name.clone())).collect();
            let lhs = Term::Field {
                receiver: Box::new(Term::App {
                    func: Box::new(Term::Var(constructor.clone())),
                    args,
                }),
                name: field.name.clone(),
            };
            let mut prop = Prop {
                kind: PropKind::Rel {
                    op: RelOp::Eq,
                    lhs,
                    rhs: Term::Var(params[field_index].clone()),
                },
                span: type_span,
            };
            for param in params.iter().rev() {
                prop = Prop {
                    kind: PropKind::Forall {
                        name: param.clone(),
                        ty: any_ty,
                        body: Box::new(prop),
                    },
                    span: type_span,
                };
            }
            global_facts.push(prop);
        }
    }

    // ── Axioms ──
    // and constructor names inside them are resolved to qualified module keys.
    // This matters across modules: an axiom `p(r()) = True` must share the
    // same term names as the theorem that cites it.
    for axiom in &ast.axioms {
        let names = TermNames {
            module: &axiom.module,
            sigs: &sigs,
            structs: &structs,
            locals: None,
        };
        if let Some(prop) = prop_of_ast(
            &axiom.prop,
            axiom.span,
            &mut types,
            &type_names,
            &axiom.module,
            &BTreeMap::new(),
            &mut diags,
            Some(&names),
        ) {
            if is_isolated_module(&axiom.module) {
                isolated_facts.push((prop, axiom.module.clone()));
            } else {
                global_facts.push(prop);
            }
        }
    }

    // ── Proposition abbreviations (`def name(a: T, ...) = prop`) ──
    // The abbreviation stays an opaque predicate; two definitional facts
    // relate it to its body.  They are conservative definitions, not
    // mathematical axioms, and are not part of the `axioms` audit.
    //
    // Name hygiene: aliases are module-scoped and share the module's
    // declaration namespace, so an alias can never silently shadow a function
    // or a type with the same name.
    let mut def_keys: BTreeSet<String> = BTreeSet::new();
    for def in &ast.defs {
        let key = qualified(&def.module, &def.name);
        if !def_keys.insert(key.clone()) || sigs.contains_key(&key) || structs.contains_key(&key) {
            diags.push(
                Diagnostic::error(
                    "E-DEF-NAME-CLASH",
                    format!("命题别名 `{}` 与同模块的其它声明重名", def.name),
                )
                .with_span(def.span),
            );
        }
    }
    for def in &ast.defs {
        let mut local_types: BTreeMap<String, TypeId> = BTreeMap::new();
        let mut typed_params: Vec<(String, TypeId)> = Vec::new();
        for param in &def.params {
            let ty = resolve_type_in(
                &mut types,
                &type_names,
                &def.module,
                &BTreeMap::new(),
                &param.ty,
                &mut diags,
            );
            local_types.insert(param.name.clone(), ty);
            typed_params.push((param.name.clone(), ty));
        }
        let names = TermNames {
            module: &def.module,
            sigs: &sigs,
            structs: &structs,
            locals: Some(&local_types),
        };
        let Some(body_ast) = &def.body else {
            // Atomic proposition declaration: no definitional facts.
            continue;
        };
        let Some(body) = prop_of_ast(
            body_ast,
            def.span,
            &mut types,
            &type_names,
            &def.module,
            &BTreeMap::new(),
            &mut diags,
            Some(&names),
        ) else {
            continue;
        };
        let args: Vec<Term> = def
            .params
            .iter()
            .map(|param| Term::Var(param.name.clone()))
            .collect();
        let alias = Prop {
            kind: PropKind::Custom {
                name: def.name.clone(),
                args,
            },
            span: def.span,
        };
        let mut conjuncts = Vec::new();
        collect_conjuncts_prop(&body, &mut conjuncts);
        let mut alias_facts: Vec<Prop> = Vec::new();
        if conjuncts.len() > 1 {
            // Elimination: one implication per top-level conjunct, so each
            // component is available as a separate fact.
            for conjunct in &conjuncts {
                alias_facts.push(Prop {
                    kind: PropKind::Implies(Box::new(alias.clone()), Box::new(conjunct.clone())),
                    span: def.span,
                });
            }
            // Introduction: curried premises, so the chain matcher can discharge
            // each component from a separate fact.
            let mut intro = alias.clone();
            for conjunct in conjuncts.iter().rev() {
                intro = Prop {
                    kind: PropKind::Implies(Box::new(conjunct.clone()), Box::new(intro)),
                    span: def.span,
                };
            }
            alias_facts.push(intro);
        } else {
            alias_facts.push(Prop {
                kind: PropKind::Implies(Box::new(alias.clone()), Box::new(body.clone())),
                span: def.span,
            });
            alias_facts.push(Prop {
                kind: PropKind::Implies(Box::new(body), Box::new(alias)),
                span: def.span,
            });
        }
        for prop in alias_facts {
            let mut prop = prop;
            for (name, ty) in typed_params.iter().rev() {
                prop = Prop {
                    kind: PropKind::Implies(
                        Box::new(Prop {
                            kind: PropKind::TypeOf {
                                term: Term::Var(name.clone()),
                                ty: *ty,
                            },
                            span: def.span,
                        }),
                        Box::new(prop),
                    ),
                    span: def.span,
                };
            }
            for (name, ty) in typed_params.iter().rev() {
                prop = Prop {
                    kind: PropKind::Forall {
                        name: name.clone(),
                        ty: *ty,
                        body: Box::new(prop),
                    },
                    span: def.span,
                };
            }
            if is_isolated_module(&def.module) {
                isolated_facts.push((prop, def.module.clone()));
            } else {
                global_facts.push(prop);
            }
        }
    }

    // ── Set definitions (`defset f(...) = { x ∈ a | P(x) }`) ──
    // Bounded comprehension: the function symbol is Skolemized and its
    // membership characterization is a definitional fact (Separation +
    // extensionality), not a mathematical axiom, so it is not part of the
    // `axioms` audit.
    for def in &ast.set_defs {
        let mut local_types: BTreeMap<String, TypeId> = BTreeMap::new();
        let mut typed_params: Vec<(String, TypeId)> = Vec::new();
        for param in &def.params {
            let ty = resolve_type_in(
                &mut types,
                &type_names,
                &def.module,
                &BTreeMap::new(),
                &param.ty,
                &mut diags,
            );
            local_types.insert(param.name.clone(), ty);
            typed_params.push((param.name.clone(), ty));
        }
        let set_type_ast = crate::parser::TypeAst {
            kind: crate::parser::TypeKindAst::Named("Set".to_string(), Vec::new()),
            span: def.span,
        };
        let set_ty = resolve_type_in(
            &mut types,
            &type_names,
            &def.module,
            &BTreeMap::new(),
            &set_type_ast,
            &mut diags,
        );
        local_types.insert(def.elem.clone(), set_ty);
        let names = TermNames {
            module: &def.module,
            sigs: &sigs,
            structs: &structs,
            locals: Some(&local_types),
        };
        let Some(bound) = term_of_ast_with(&def.set, Some(&names)) else {
            continue;
        };
        let Some(body) = prop_of_ast(
            &def.body,
            def.span,
            &mut types,
            &type_names,
            &def.module,
            &BTreeMap::new(),
            &mut diags,
            Some(&names),
        ) else {
            continue;
        };
        let pair_spec = defset_pair_specialization(&body, &def.elem);
        if std::env::var_os("SUBL_DEFSET_TRACE").is_some() {
            eprintln!("[defset] {} pair_spec={}", def.name, pair_spec.is_some());
        }
        let Some(mem_key) = scoped_key(&sigs, &def.module, "myMem")
            .or_else(|| Some("foundations.myMem".to_string()))
        else {
            continue;
        };
        if !sigs.contains_key(&mem_key) {
            diags.push(
                Diagnostic::error(
                    "E-DEFSET-NO-MEMBERSHIP",
                    "`defset` 需要同模块（或 foundations）中存在 `myMem`",
                )
                .with_span(def.span),
            );
            continue;
        }
        let args: Vec<Term> = def
            .params
            .iter()
            .map(|param| Term::Var(param.name.clone()))
            .collect();
        let set_term = Term::App {
            func: Box::new(Term::Var(qualified(&def.module, &def.name))),
            args,
        };
        let elem = Term::Var(def.elem.clone());
        let mem = |left: &Term, right: &Term| Prop {
            kind: PropKind::Rel {
                op: RelOp::Eq,
                lhs: Term::App {
                    func: Box::new(Term::Var(mem_key.clone())),
                    args: vec![left.clone(), right.clone()],
                },
                rhs: Term::Bool(true),
            },
            span: def.span,
        };
        let lhs = mem(&elem, &set_term);
        let in_bound = mem(&elem, &bound);
        let rhs = Prop {
            kind: PropKind::And(Box::new(in_bound), Box::new(body)),
            span: def.span,
        };
        let mut prop = Prop {
            kind: PropKind::Iff(Box::new(lhs), Box::new(rhs)),
            span: def.span,
        };
        prop = Prop {
            kind: PropKind::Implies(
                Box::new(Prop {
                    kind: PropKind::TypeOf {
                        term: elem,
                        ty: set_ty,
                    },
                    span: def.span,
                }),
                Box::new(prop),
            ),
            span: def.span,
        };
        for (name, ty) in typed_params.iter().rev() {
            prop = Prop {
                kind: PropKind::Implies(
                    Box::new(Prop {
                        kind: PropKind::TypeOf {
                            term: Term::Var(name.clone()),
                            ty: *ty,
                        },
                        span: def.span,
                    }),
                    Box::new(prop),
                ),
                span: def.span,
            };
        }
        for (name, ty) in typed_params.iter().rev() {
            prop = Prop {
                kind: PropKind::Forall {
                    name: name.clone(),
                    ty: *ty,
                    body: Box::new(prop),
                },
                span: def.span,
            };
        }
        prop = Prop {
            kind: PropKind::Forall {
                name: def.elem.clone(),
                ty: set_ty,
                body: Box::new(prop),
            },
            span: def.span,
        };
        if is_isolated_module(&def.module) {
            isolated_facts.push((prop, def.module.clone()));
        } else {
            global_facts.push(prop);
        }
        if let Some((m_name, m_ty, v_name, v_ty, pair_term, rest_prop)) = pair_spec {
            let lhs2 = mem(&pair_term, &set_term);
            let in_bound2 = mem(&pair_term, &bound);
            let rhs2 = Prop {
                kind: PropKind::And(Box::new(in_bound2), Box::new(rest_prop)),
                span: def.span,
            };
            let mut prop2 = Prop {
                kind: PropKind::Iff(Box::new(lhs2), Box::new(rhs2)),
                span: def.span,
            };
            let mut binders: Vec<(String, TypeId)> = typed_params.clone();
            binders.push((m_name.clone(), m_ty));
            binders.push((v_name.clone(), v_ty));
            for (name, ty) in binders.iter().rev() {
                prop2 = Prop {
                    kind: PropKind::Implies(
                        Box::new(Prop {
                            kind: PropKind::TypeOf {
                                term: Term::Var(name.clone()),
                                ty: *ty,
                            },
                            span: def.span,
                        }),
                        Box::new(prop2),
                    ),
                    span: def.span,
                };
            }
            for (name, ty) in binders.iter().rev() {
                prop2 = Prop {
                    kind: PropKind::Forall {
                        name: name.clone(),
                        ty: *ty,
                        body: Box::new(prop2),
                    },
                    span: def.span,
                };
            }
            if is_isolated_module(&def.module) {
                isolated_facts.push((prop2, def.module.clone()));
            } else {
                global_facts.push(prop2);
            }
        }
    }

    // ── Natural companion propositions ──
    // `f<args>` means that the result of `f(args)` satisfies its contract.
    // Register the global bridge for declared functions so a companion fact
    // can be used without an explicit call site.
    for sig in sigs.values() {
        if sig.is_theorem {
            continue;
        }
        let args: Vec<Term> = sig
            .param_names
            .iter()
            .map(|name| Term::Var(name.clone()))
            .collect();
        let companion = Prop {
            kind: PropKind::Companion {
                name: sig.root_key.clone(),
                type_args: sig
                    .type_params
                    .iter()
                    .enumerate()
                    .map(|(index, _)| types.intern(Type::Param(index as u32)))
                    .collect(),
                args: args.clone(),
            },
            span: sig
                .post
                .first()
                .map(|prop| prop.span)
                .unwrap_or_else(|| subl_ir::Span::new(subl_ir::FileId(0), 0, 0)),
        };
        let call = Term::App {
            func: Box::new(Term::Var(qualified(&sig.module, &sig.root_key))),
            args,
        };
        // Boolean-returning function values satisfy
        // `f<args> ↔ (f(args) = True)`.
        if sig.post.is_empty() && matches!(types.get(sig.ret), Type::Prim(Prim::Bool)) {
            let result_true = Prop {
                kind: PropKind::Rel {
                    op: RelOp::Eq,
                    lhs: call.clone(),
                    rhs: Term::Bool(true),
                },
                span: companion.span,
            };
            for bridge in [
                Prop {
                    kind: PropKind::Implies(
                        Box::new(companion.clone()),
                        Box::new(result_true.clone()),
                    ),
                    span: companion.span,
                },
                Prop {
                    kind: PropKind::Implies(Box::new(result_true), Box::new(companion.clone())),
                    span: companion.span,
                },
            ] {
                let mut fact = bridge;
                for (name, ty) in sig.param_names.iter().zip(sig.params.iter()).rev() {
                    fact = Prop {
                        kind: PropKind::Forall {
                            name: name.clone(),
                            ty: *ty,
                            body: Box::new(fact),
                        },
                        span: companion.span,
                    };
                }
                if is_isolated_module(&sig.module) {
                    isolated_facts.push((fact, sig.module.clone()));
                } else {
                    global_facts.push(fact);
                }
            }
        }
        for post in &sig.post {
            let post = subst_self(post, Some(&call));
            let post = desugar_angle_prop(&sigs, &sig.module, &types, &post);
            let mut fact = Prop {
                kind: PropKind::Implies(Box::new(companion.clone()), Box::new(post)),
                span: companion.span,
            };
            for (name, ty) in sig.param_names.iter().zip(sig.params.iter()).rev() {
                fact = Prop {
                    kind: PropKind::Forall {
                        name: name.clone(),
                        ty: *ty,
                        body: Box::new(fact),
                    },
                    span: companion.span,
                };
            }
            if is_isolated_module(&sig.module) {
                isolated_facts.push((fact, sig.module.clone()));
            } else {
                global_facts.push(fact);
            }
        }
    }

    // ── Natural definitions ──
    // A single-expression `=` body denotes a structural expression. Such
    // functions get a definitional equality fact, e.g.
    //   fun f(n: Nat) = n + 1
    // yields `∀ n. f(n) = n + 1`. Block bodies and `when` matches do not.
    for fun in &ast.funs {
        if fun.is_root
            || fun.is_theorem
            || fun.is_opaque
            || !fun.receiver.is_empty()
            || fun.params.iter().any(|param| param.name == "_")
        {
            continue;
        }
        let Some(sig) = sigs.get(&qualified(&fun.module, &fun.name)) else {
            continue;
        };
        let locals: BTreeMap<String, TypeId> = fun
            .params
            .iter()
            .zip(sig.params.iter())
            .map(|(param, ty)| (param.name.clone(), *ty))
            .collect();
        let names = TermNames {
            module: &fun.module,
            sigs: &sigs,
            structs: &structs,
            locals: Some(&locals),
        };
        let body = match &fun.body.kind {
            ExprKindAst::Block(stmts) => term_of_natural_block(stmts, Some(&names)),
            _ => term_of_ast_with(&fun.body, Some(&names)),
        };
        let Some(body) = body else {
            continue;
        };
        let args: Vec<Term> = fun
            .params
            .iter()
            .map(|param| Term::Var(param.name.clone()))
            .collect();
        let head = Term::App {
            func: Box::new(Term::Var(qualified(&fun.module, &fun.name))),
            args,
        };
        let mut props: Vec<Prop> = Vec::new();
        props.push(Prop {
            kind: PropKind::Rel {
                op: RelOp::Eq,
                lhs: head.clone(),
                rhs: body.clone(),
            },
            span: fun.span,
        });
        // Bool-valued function: publish the compiler-generated companion
        // equivalence `⟦body⟧ ↔ f(args) = True`. This is what makes a
        // predicate's postcondition usable: from `nz(x) = True` the prover gets
        // `x ≠ 0` without searching definitional facts at proof time.
        if matches!(types.get(sig.ret), Type::Prim(Prim::Bool))
            && !matches!(fun.body.kind, ExprKindAst::Var(_))
        {
            let body_prop = Lowerer::prop_of_bool_ast(&fun.body, Some(&names));
            if !matches!(body_prop.kind, PropKind::Atom(_)) {
                let head_true = Prop {
                    kind: PropKind::Rel {
                        op: RelOp::Eq,
                        lhs: head.clone(),
                        rhs: Term::Bool(true),
                    },
                    span: fun.span,
                };
                props.push(Prop {
                    kind: PropKind::Implies(
                        Box::new(head_true.clone()),
                        Box::new(body_prop.clone()),
                    ),
                    span: fun.span,
                });
                props.push(Prop {
                    kind: PropKind::Implies(Box::new(body_prop), Box::new(head_true)),
                    span: fun.span,
                });
            }
        }
        for mut prop in props {
            for (param, ty) in fun.params.iter().zip(sig.params.iter()).rev() {
                prop = Prop {
                    kind: PropKind::Forall {
                        name: param.name.clone(),
                        ty: *ty,
                        body: Box::new(prop),
                    },
                    span: fun.span,
                };
            }
            if is_isolated_module(&fun.module) {
                isolated_facts.push((prop, fun.module.clone()));
            } else if !global_facts.iter().any(|fact| fact.kind == prop.kind) {
                global_facts.push(prop);
            }
        }
    }

    let unsupported = diags.iter().any(|diag| {
        matches!(
            diag.code.as_str(),
            "E-HKT-UNSUPPORTED" | "E-RANK-N-UNSUPPORTED"
        )
    });
    if timing {
        eprintln!("lower prelude={:?}", lower_start.elapsed());
    }
    let mut entry = None;
    {
        let mut lowerer = Lowerer {
            types: &mut types,
            hir: &mut hir,
            symbols: &mut symbols,
            sigs: &sigs,
            builtins: &builtins,
            structs: &structs,
            type_names: &type_names,
            global_exts: &global_exts,
            ext_scopes: Vec::new(),
            local_contracts: Vec::new(),
            local_companions: Vec::new(),
            local_field_contracts: Vec::new(),
            expr_contracts: BTreeMap::new(),
            expr_field_contracts: BTreeMap::new(),
            fun_return_contracts: BTreeMap::new(),
            do_depth: 0,
            checked_witnesses: BTreeSet::new(),
            diags: &mut diags,
            str_ty,
            nat_ty,
            rat_ty,
            bool_ty,
            null_ty,
            io_null,
            locals: BTreeMap::new(),
            local_names: BTreeMap::new(),
            local_counter: 0,
            type_constraints: BTreeMap::new(),
            type_params_map: BTreeMap::new(),
            props: &mut props,
            certificates: &mut certificates,
            facts: global_facts.clone(),
            proven_facts: Vec::new(),
            proven_fact_modules: Vec::new(),
            strategy_facts: Vec::new(),
            last_facts: Vec::new(),
            last_local_names: BTreeMap::new(),
            assertion_facts: Vec::new(),
            last_assertions: Vec::new(),
            proven_theorems: BTreeSet::new(),
            obligations: ObligationGraph::default(),
            fact_obligations: BTreeMap::new(),
            global_facts: &global_facts,
            isolated_facts: &isolated_facts,
            theorems: &theorem_forms,
            current_module: String::new(),
            current_goal: None,
            kernel_modules: &kernel_modules,
            module_names: &module_names,
            proof_cache_ns,
            proof_progress: ProofProgress {
                total_functions: ast.funs.len() as u64,
                ..ProofProgress::default()
            },
        };

        if !unsupported {
            let fn_loop_start = std::time::Instant::now();
            for fun in &ast.funs {
                if !fun.receiver.is_empty() || fun.is_root {
                    continue;
                }
                let key = qualified(&fun.module, &fun.name);
                let Some(sig) = sigs.get(&key) else {
                    continue;
                };
                if fun.module.is_empty() && fun.name == "main" {
                    entry = Some(sig.id);
                }
                if fun.has_errors {
                    continue;
                }
                let fn_start = timing.then(std::time::Instant::now);
                lowerer.lower_function(fun, sig);
                if let Some(start) = fn_start {
                    if start.elapsed() > std::time::Duration::from_millis(4) {
                        eprintln!(
                            "lower fn {}.{} = {:?}",
                            sig.module,
                            fun.name,
                            start.elapsed()
                        );
                    }
                }
            }
            if timing {
                eprintln!("lower fn-loop={:?}", fn_loop_start.elapsed());
            }

            let ext_loop_start = std::time::Instant::now();
            for (index, ext) in &pending_exts {
                if ast.funs[*index].has_errors {
                    continue;
                }
                let fn_start = timing.then(std::time::Instant::now);
                lowerer.lower_extension(&ast.funs[*index], ext);
                if let Some(start) = fn_start {
                    if start.elapsed() > std::time::Duration::from_millis(4) {
                        eprintln!(
                            "lower ext {}.{} = {:?}",
                            ext.module,
                            ast.funs[*index].name,
                            start.elapsed()
                        );
                    }
                }
            }
            if timing {
                eprintln!("lower ext-loop={:?}", ext_loop_start.elapsed());
            }
        }
    }

    if timing {
        eprintln!("lower bodies={:?}", lower_start.elapsed());
    }
    let diverges: BTreeSet<String> = ast
        .funs
        .iter()
        .filter(|fun| fun.is_diverges)
        .map(|fun| qualified(&fun.module, &fun.name))
        .collect();
    for name in &diverges {
        crate::config::event("diverges", name);
    }
    crate::terminate::check(&hir, &types, &mut diags, &diverges);
    if timing {
        eprintln!("lower terminate={:?}", lower_start.elapsed());
    }

    let mut header = Header::new();
    header.source_hash = source_hash;
    header.entry = entry;

    let mut modules = modules;
    modules.entry = entry;

    proof_cache_flush();

    IrFile {
        header,
        sources,
        syntax,
        hir,
        types,
        symbols,
        proofs: Proofs {
            props,
            facts: Vec::new(),
            obligations: Vec::new(),
            certificates,
        },
        modules,
        scopes: Scopes::default(),
        resolutions: Resolutions::default(),
        diags,
    }
}

fn resolve_type_in(
    types: &mut TypeTable,
    type_names: &BTreeMap<String, TypeId>,
    module: &str,
    params: &TypeParams,
    ast: &TypeAst,
    diags: &mut Vec<Diagnostic>,
) -> TypeId {
    match &ast.kind {
        TypeKindAst::Prim(prim) => types.prim(*prim),
        TypeKindAst::Io(inner) => {
            let inner = resolve_type_in(types, type_names, module, params, inner, diags);
            types.io(inner)
        }
        TypeKindAst::Tuple(items) => {
            let items: Vec<TypeId> = items
                .iter()
                .map(|item| resolve_type_in(types, type_names, module, params, item, diags))
                .collect();
            types.intern(Type::Tuple(items))
        }
        TypeKindAst::Union(members) => {
            let resolved: Vec<TypeId> = members
                .iter()
                .map(|member| resolve_type_in(types, type_names, module, params, member, diags))
                .collect();
            normalize_union(types, resolved)
        }
        TypeKindAst::Fun {
            params: fun_params,
            ret,
            pre,
            post,
        } => {
            let resolved: Vec<TypeId> = fun_params
                .iter()
                .map(|param| resolve_type_in(types, type_names, module, params, param, diags))
                .collect();
            let ret = resolve_type_in(types, type_names, module, params, ret, diags);
            let fun_ty = types.intern(Type::Fun {
                params: resolved,
                ret,
            });
            if pre.is_none() && post.is_none() {
                fun_ty
            } else {
                let pre_props: Vec<Prop> = pre
                    .as_ref()
                    .and_then(|prop| {
                        prop_of_ast(
                            prop, ast.span, types, type_names, module, params, diags, None,
                        )
                    })
                    .into_iter()
                    .collect();
                let post_props: Vec<Prop> = post
                    .as_ref()
                    .and_then(|prop| {
                        prop_of_ast(
                            prop, ast.span, types, type_names, module, params, diags, None,
                        )
                    })
                    .into_iter()
                    .collect();
                let contract = types.intern_contract(pre_props, post_props);
                types.intern(Type::Contract {
                    base: fun_ty,
                    contract,
                })
            }
        }
        TypeKindAst::Forall {
            params: forall_params,
            body,
        } => {
            let mut inner = params.clone();
            let base = inner
                .values()
                .map(|(index, _)| *index + 1)
                .max()
                .unwrap_or(0);
            let mut bound = Vec::new();
            for (offset, param) in forall_params.iter().enumerate() {
                let index = base + offset as u32;
                inner.insert(param.name.clone(), (index, param.kind));
                bound.push((index, param.kind));
            }
            let body = resolve_type_in(types, type_names, module, &inner, body, diags);
            types.intern(Type::Forall {
                params: bound,
                body,
            })
        }
        TypeKindAst::Named(name, args) => {
            if let Some((index, kind)) = params.get(name).copied() {
                if args.is_empty() {
                    return types.intern(Type::Param(index));
                }
                if kind != Kind::Constructor {
                    diags.push(
                        Diagnostic::error(
                            "E-KIND-MISMATCH",
                            format!("类型参数 `{name}` 不是类型构造子"),
                        )
                        .with_span(ast.span),
                    );
                    return types.intern(Type::Param(index));
                }
                let resolved_args: Vec<TypeId> = args
                    .iter()
                    .map(|arg| resolve_type_in(types, type_names, module, params, arg, diags))
                    .collect();
                let func = types.intern(Type::Param(index));
                return types.intern(Type::App {
                    func,
                    args: resolved_args,
                });
            }

            let Some(base) = lookup_type(type_names, module, name) else {
                let mut diagnostic =
                    Diagnostic::error("E-TYPE-UNKNOWN", format!("未知类型 `{name}`"))
                        .with_span(ast.span);
                if matches!(name.as_str(), "True" | "False") {
                    diagnostic.notes.push(format!(
                        "`{name}` 是 Bool 的值/命题，不是类型。后件里要表达返回值，请写 `$ = {name}`；表达类型请写 `$ : Bool`。"
                    ));
                }
                diags.push(diagnostic);
                return types.prim(Prim::Null);
            };

            let resolved_args: Vec<TypeId> = args
                .iter()
                .map(|arg| resolve_type_in(types, type_names, module, params, arg, diags))
                .collect();

            let Type::Named { def, .. } = types.get(base).clone() else {
                diags.push(
                    Diagnostic::error("E-TYPE-UNKNOWN", format!("`{name}` 不是命名类型"))
                        .with_span(ast.span),
                );
                return base;
            };

            if let Some(alias) = types.alias_def(def).cloned() {
                if alias.type_params.len() != resolved_args.len() {
                    diags.push(
                        Diagnostic::error(
                            "E-GENERIC-ARITY",
                            format!(
                                "类型别名 `{name}` 期望 {} 个类型实参，实际 {} 个",
                                alias.type_params.len(),
                                resolved_args.len()
                            ),
                        )
                        .with_span(ast.span),
                    );
                }
                let subst: BTreeMap<u32, TypeId> = resolved_args
                    .iter()
                    .enumerate()
                    .map(|(index, arg)| (index as u32, *arg))
                    .collect();
                return substitute_type(types, alias.target, &subst);
            }

            if resolved_args.is_empty() {
                return base;
            }

            if let Some(struct_def) = types.struct_def(def) {
                if struct_def.type_params.len() != resolved_args.len() {
                    diags.push(
                        Diagnostic::error(
                            "E-GENERIC-ARITY",
                            format!(
                                "`{name}` 期望 {} 个类型实参，实际 {} 个",
                                struct_def.type_params.len(),
                                resolved_args.len()
                            ),
                        )
                        .with_span(ast.span),
                    );
                }
            } else if let Some(union) = types.union_def(def) {
                if union.type_params.len() != resolved_args.len() {
                    diags.push(
                        Diagnostic::error(
                            "E-GENERIC-ARITY",
                            format!(
                                "联合类型 `{name}` 期望 {} 个类型实参，实际 {} 个",
                                union.type_params.len(),
                                resolved_args.len()
                            ),
                        )
                        .with_span(ast.span),
                    );
                }
            } else if let Some(trait_def) = types.trait_def(def) {
                if trait_def.type_params.len() != resolved_args.len() {
                    diags.push(
                        Diagnostic::error(
                            "E-GENERIC-ARITY",
                            format!(
                                "trait 类型 `{name}` 期望 {} 个类型实参，实际 {} 个",
                                trait_def.type_params.len(),
                                resolved_args.len()
                            ),
                        )
                        .with_span(ast.span),
                    );
                }
            }

            types.intern(Type::Named {
                def,
                args: resolved_args,
            })
        }
    }
}

struct Lowerer<'a> {
    types: &'a mut TypeTable,
    hir: &'a mut Hir,
    symbols: &'a mut SymbolTable,
    sigs: &'a BTreeMap<String, FunSig>,
    builtins: &'a BTreeMap<String, BuiltinSig>,
    structs: &'a BTreeMap<String, StructInfo>,
    type_names: &'a BTreeMap<String, TypeId>,
    global_exts: &'a [ExtSig],
    ext_scopes: Vec<Vec<ExtSig>>,
    local_contracts: Vec<BTreeMap<String, LocalContract>>,
    local_companions: Vec<BTreeMap<String, String>>,
    local_field_contracts: Vec<BTreeMap<String, BTreeMap<String, LocalContract>>>,
    expr_contracts: BTreeMap<ExprId, LocalContract>,
    expr_field_contracts: BTreeMap<ExprId, BTreeMap<String, LocalContract>>,
    fun_return_contracts: BTreeMap<DefId, LocalContract>,
    do_depth: usize,
    checked_witnesses: BTreeSet<(DefId, DefId, TypeId, Vec<TypeId>)>,
    diags: &'a mut Vec<Diagnostic>,
    str_ty: TypeId,
    nat_ty: TypeId,
    rat_ty: TypeId,
    bool_ty: TypeId,
    null_ty: TypeId,
    io_null: TypeId,
    locals: BTreeMap<String, TypeId>,
    local_names: BTreeMap<String, String>,
    local_counter: u32,
    type_constraints: BTreeMap<u32, ConstraintInfo>,
    type_params_map: TypeParams,
    props: &'a mut Vec<Prop>,
    certificates: &'a mut Vec<FarkasCertificate>,
    facts: Vec<Prop>,
    /// Facts derived from proven `@theorem` postconditions. Unlike local `∴`
    /// facts these survive function boundaries and are visible to later proofs.
    proven_facts: Vec<Prop>,
    /// Module that produced each `proven_facts` entry (parallel vector).
    proven_fact_modules: Vec<String>,
    /// Propositions proven by `#strategy[...]` in the current function body.
    strategy_facts: Vec<Prop>,
    last_facts: Vec<Prop>,
    /// Name map of the most recently lowered block, kept alongside
    /// `last_facts` so the function-level postcondition check can still
    /// resolve block-local bindings to their unique HIR names (e.g. `p`
    /// → `p#124`). Without it, goal terms keep the surface name while the
    /// facts injected inside the block use the unique one, and the two
    /// never match.
    last_local_names: BTreeMap<String, String>,
    /// Conclusions of `∴` / `∵` statements proven directly in the current
    /// block. They are scoped like local facts but must survive the block's
    /// fact truncation so the function postcondition can use them.
    assertion_facts: Vec<Prop>,
    last_assertions: Vec<Prop>,
    /// Theorems whose whole body and postcondition were checked without an
    /// error. Only these may be cited by later `∵` steps.
    proven_theorems: BTreeSet<String>,
    obligations: ObligationGraph,
    fact_obligations: BTreeMap<String, ObligationId>,
    global_facts: &'a [Prop],
    isolated_facts: &'a [(Prop, String)],
    theorems: &'a [TheoremInfo],
    current_module: String,
    current_goal: Option<Prop>,
    kernel_modules: &'a [String],
    module_names: &'a BTreeSet<String>,
    proof_cache_ns: u64,
    /// Live proof-progress counters (see `ProofProgress`).
    proof_progress: ProofProgress,
}

/// Proof progress: the denominator is estimated dynamically from the average
/// obligations per started function, since obligations are produced lazily.
#[derive(Clone, Copy, Debug, Default)]
struct ProofProgress {
    produced: u64,
    proved: u64,
    failed: u64,
    cached: u64,
    functions_started: u64,
    total_functions: u64,
    /// Highest estimate seen; the bar never moves backwards.
    peak_estimate: u64,
}

impl ProofProgress {
    fn started(&mut self) {
        self.functions_started += 1;
    }

    /// Record the completion of one obligation and return
    /// `(proved, failed, cached, estimate)`.
    fn record(&mut self, status: ObligationStatus) -> (u64, u64, u64, u64) {
        self.produced += 1;
        match status {
            ObligationStatus::Proved => self.proved += 1,
            ObligationStatus::Cached => {
                self.proved += 1;
                self.cached += 1;
            }
            ObligationStatus::Failed => self.failed += 1,
        }
        let avg = self.produced / self.functions_started.max(1);
        let remaining = self.total_functions.saturating_sub(self.functions_started);
        let estimate = (self.produced + remaining * avg).max(self.produced);
        self.peak_estimate = self.peak_estimate.max(estimate);
        (self.proved, self.failed, self.cached, self.peak_estimate)
    }

    fn done(&mut self) -> String {
        format!(
            "proved={} failed={} cached={} obligations={}/≈{} functions={}/{}",
            self.proved,
            self.failed,
            self.cached,
            self.produced,
            self.peak_estimate,
            self.functions_started,
            self.total_functions
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ObligationStatus {
    Proved,
    Failed,
    Cached,
}

/// AST-level witness types for `{ ∃ x, y . (x : T) ∧ (y : U) ∧ P }`: the
/// top-level type conjuncts of the source body, matched against the binder
/// names. Returns an entry for every name (a missing conjunct yields `None`).
fn witness_type_conjuncts<'a>(
    source: &'a PropAst,
    names: &[String],
) -> Vec<(String, Option<&'a TypeAst>)> {
    let mut conjuncts = Vec::new();
    flatten_and(source, &mut conjuncts);
    names
        .iter()
        .map(|name| {
            let ty = conjuncts.iter().find_map(|conjunct| {
                if let PropAst::TypeOf { expr, ty } = conjunct {
                    if let ExprKindAst::Var(found) = &expr.kind {
                        if found == name {
                            return Some(ty);
                        }
                    }
                }
                None
            });
            (name.clone(), ty)
        })
        .collect()
}

fn flatten_and<'a>(prop: &'a PropAst, out: &mut Vec<&'a PropAst>) {
    match prop {
        PropAst::And(left, right) => {
            flatten_and(left, out);
            flatten_and(right, out);
        }
        _ => out.push(prop),
    }
}

impl<'a> Lowerer<'a> {
    /// Carry `∴` / `∵` conclusions from the function body into the postcondition
    /// check. The body block truncates ordinary local facts when it ends; these
    /// conclusions are explicit proofs and must remain visible.
    fn fact_key(prop: &Prop) -> String {
        format!("{:?}", prop.kind)
    }

    fn obligation_key(&self, kind: ObligationKind, goal: &Prop) -> String {
        // Key on the goal plus the full fact context (the facts the goal
        // depends on). Excluding the goal itself from the context is what
        // makes a repeated assertion hit after it was pushed; including it
        // would never hit. The persistent cache layers the source namespace
        // on top, keeping cross-run soundness.
        let others: Vec<String> = self
            .facts
            .iter()
            .filter(|fact| !Self::prop_eq_ignore_span(fact, goal))
            .map(Self::fact_key)
            .collect();
        format!("{kind:?}|{:?}|{:?}", goal.kind, others)
    }

    fn obligation_dependencies(&self) -> BTreeSet<ObligationId> {
        self.facts
            .iter()
            .filter_map(|fact| self.fact_obligations.get(&Self::fact_key(fact)).copied())
            .collect()
    }

    fn record_obligation(
        &mut self,
        kind: ObligationKind,
        span: subl_ir::Span,
        goal: &Prop,
        result: bool,
    ) -> ObligationId {
        let key = self.obligation_key(kind, goal);
        let dependencies = self.obligation_dependencies();
        self.obligations.record(
            kind,
            format!("{:?}", goal.kind),
            Some(span),
            dependencies,
            result,
            key,
            None,
        )
    }

    fn fact_visible_to(current: &str, fact_module: &str) -> bool {
        // Heavy layers can be isolated: facts from an isolated module are only
        // visible inside that module's subtree. This keeps e.g. Dedekind-cut
        // axioms from perturbing arithmetic proofs.
        const ISOLATED: &[(&str, &[&str])] = &[
            ("foundations.real", &["foundations.real"]),
            (
                "foundations.omega.parity",
                &["foundations.omega.parity", "foundations.real"],
            ),
        ];
        for (isolated, visible_to) in ISOLATED {
            if fact_module == *isolated || fact_module.starts_with(&format!("{isolated}.")) {
                return visible_to.iter().any(|prefix| {
                    current == *prefix || current.starts_with(&format!("{prefix}."))
                });
            }
        }
        true
    }

    fn in_kernel_profile(&self) -> bool {
        crate::project::module_has_kernel_profile(&self.current_module, self.kernel_modules)
    }

    /// `f(x) = True` may be written `f<x>`. When such a proposition is lowered
    /// before the signature table is complete it stays a `Custom` atom; rewrite
    /// it back to the definitional equality at check time so the prover sees the
    /// primitive relation. Only pre/post-less, monomorphic `Bool` functions with
    /// matching arity qualify, which is exactly the bridge the lowering pass
    /// uses for fully-resolved occurrences.
    fn desugar_angle_custom(&self, prop: &Prop) -> Prop {
        desugar_angle_prop(self.sigs, &self.current_module, self.types, prop)
    }

    fn check_obligation(&mut self, kind: ObligationKind, span: subl_ir::Span, goal: &Prop) -> bool {
        let progress_start = std::time::Instant::now();
        crate::config::event("obligation", format!("{:?} {}", kind, prop_brief(goal)));
        // One obligation gets one wall-clock window: the nested `prove` calls
        // below must tighten the deadline, not re-arm it.
        crate::prove2::begin_obligation_budget();
        let goal = &self.desugar_angle_custom(goal);
        let key = self.obligation_key(kind, goal);
        crate::config::event("obligation-start", format!("{kind:?} {}", prop_brief(goal)));
        if let Some((result, source)) = self.obligations.lookup(&key) {
            let dependencies = self.obligation_dependencies();
            self.obligations.record(
                kind,
                format!("{:?}", goal.kind),
                Some(span),
                dependencies,
                result,
                key,
                Some(source),
            );
            let status = if result {
                ObligationStatus::Cached
            } else {
                ObligationStatus::Failed
            };
            self.proof_progress.record(status);
            crate::config::event("obligation-done", self.proof_progress.done());
            return result;
        }
        // Persistent cache: identical source + identical obligation key means
        // the previous successful proof is still valid.
        if proof_cache_lookup(self.proof_cache_ns, &key) == Some(true) {
            let dependencies = self.obligation_dependencies();
            self.obligations.record(
                kind,
                format!("{:?}", goal.kind),
                Some(span),
                dependencies,
                true,
                key,
                None,
            );
            self.proof_progress.record(ObligationStatus::Cached);
            crate::config::event("obligation-done", self.proof_progress.done());
            return true;
        }
        let facts = self.facts.clone();
        let via_verify = verify_goal(
            self.types,
            self.certificates,
            &facts,
            goal,
            None,
            self.nat_ty,
        );
        let result = via_verify
            || crate::prove2::decide_with_definitions(self.types, &facts, goal, self.nat_ty);
        if std::env::var_os("SUBL_OBL_TRACE").is_some() {
            eprintln!(
                "[obligation] kind={kind:?} via_verify={via_verify} result={result} goal={goal:?}"
            );
        }
        if result {
            proof_cache_insert(self.proof_cache_ns, &key, true);
        }
        let dependencies = self.obligation_dependencies();
        self.obligations.record(
            kind,
            format!("{:?}", goal.kind),
            Some(span),
            dependencies,
            result,
            key,
            None,
        );
        crate::config::event(
            if result {
                "obligation-ok"
            } else {
                "obligation-fail"
            },
            format!(
                "{:?} {}ms {:?}",
                kind,
                crate::config::ms(progress_start),
                prop_brief(goal)
            ),
        );
        self.proof_progress.record(if result {
            ObligationStatus::Proved
        } else {
            ObligationStatus::Failed
        });
        crate::config::event("obligation-done", self.proof_progress.done());
        result
    }

    fn register_obligation_fact(&mut self, prop: &Prop, id: ObligationId) {
        self.fact_obligations.insert(Self::fact_key(prop), id);
    }

    fn extend_body_assertions(&mut self) {
        for fact in &self.last_assertions {
            if !self
                .facts
                .iter()
                .any(|existing| prop_eq_ignore_span(existing, fact))
            {
                self.facts.push(fact.clone());
            }
        }
    }

    fn lower_function(&mut self, fun: &FunAst, sig: &FunSig) {
        self.proof_progress.started();
        // `--fast` budget is function-scoped (see `Budget::reset`).
        crate::prove2::begin_function_budget();
        let progress_start = std::time::Instant::now();
        crate::config::event("fn", format!("{}.{}", sig.module, sig.root_key));
        let saved_locals = self.locals.clone();
        let saved_assertion_facts = std::mem::take(&mut self.assertion_facts);
        let saved_last_assertions = std::mem::take(&mut self.last_assertions);
        let saved_strategy_facts = std::mem::take(&mut self.strategy_facts);
        let saved_goal = self.current_goal.take();
        self.current_goal = sig.post.first().cloned();
        let error_mark = self
            .diags
            .iter()
            .filter(|diag| matches!(diag.severity, subl_ir::Severity::Error))
            .count();
        let saved_constraints = std::mem::take(&mut self.type_constraints);
        let saved_map = std::mem::replace(
            &mut self.type_params_map,
            sig.type_params
                .iter()
                .enumerate()
                .map(|(index, param)| (param.name.clone(), (index as u32, param.kind)))
                .collect(),
        );
        let base_len = self.global_facts.len();
        self.facts.truncate(base_len);
        for (fact, module) in self.isolated_facts {
            if Self::fact_visible_to(&sig.module, module) {
                self.facts.push(fact.clone());
            }
        }
        for (fact, module) in self
            .proven_facts
            .iter()
            .zip(self.proven_fact_modules.iter())
        {
            if Self::fact_visible_to(&sig.module, module) {
                self.facts.push(fact.clone());
            }
        }
        if sig.pre.iter().any(prop_mentions_self) || sig.post.iter().any(prop_mentions_self) {
            self.diags.push(
                Diagnostic::error(
                    "E-SELF-OUTSIDE-EXTENSION",
                    "`self` 只能用于扩展函数的接收者上下文",
                )
                .with_span(fun.span),
            );
        }
        for (param, ty) in fun.params.iter().zip(sig.params.iter()) {
            self.facts.push(Prop {
                kind: PropKind::TypeOf {
                    term: Term::Var(param.name.clone()),
                    ty: *ty,
                },
                span: fun.span,
            });
        }
        // Precondition conjunctions are flattened so each conjunct is a
        // separate fact. This keeps exact-fact lookup working in large modules
        // (e.g. `obtain` from one conjunct of a long precondition list) instead
        // of hiding the conjunct inside a single And-tree.
        for pre in &sig.pre {
            let mut conjuncts = Vec::new();
            collect_conjuncts_prop(pre, &mut conjuncts);
            let conjuncts: Vec<Prop> = conjuncts
                .into_iter()
                .map(|conjunct| self.desugar_angle_custom(&conjunct))
                .collect();
            self.facts.extend(conjuncts);
        }
        let saved_module = std::mem::replace(&mut self.current_module, sig.module.clone());
        let saved_do_depth = std::mem::replace(&mut self.do_depth, 0);
        let saved_contracts = std::mem::take(&mut self.local_contracts);
        let saved_companions = std::mem::take(&mut self.local_companions);
        self.local_companions.push(BTreeMap::new());
        let saved_field_contracts = std::mem::take(&mut self.local_field_contracts);

        let regular: Vec<Param> = fun
            .params
            .iter()
            .zip(sig.params.iter())
            .map(|(param, ty)| Param {
                name: param.name.clone(),
                ty: *ty,
            })
            .collect();

        self.locals = regular
            .iter()
            .map(|param| (param.name.clone(), param.ty))
            .collect();

        // Contracts are lowered during signature collection, before any locals
        // exist, so calls written inside a contract never installed their own
        // postcondition facts. Re-scan the contract ASTs now that the
        // parameters are in scope.
        if let Some(ast) = sig.pre_ast.clone() {
            self.install_prop_call_facts(&ast);
        }
        if let Some(ast) = sig.post_ast.clone() {
            self.install_prop_call_facts(&ast);
        }

        let mut params = regular;
        for dict in &sig.dict_params {
            let ty = self.types.intern(Type::Dict(dict.trait_id));
            params.push(Param {
                name: dict.name.clone(),
                ty,
            });
            self.type_constraints.insert(
                dict.type_param,
                ConstraintInfo {
                    trait_id: dict.trait_id,
                    dict_name: dict.name.clone(),
                    trait_args: dict.trait_args.clone(),
                },
            );
        }

        let body = if fun.is_opaque {
            self.hir.add_expr(ExprKind::Null, sig.ret, fun.span)
        } else {
            let body = self.expr_expected(&fun.body, Some(sig.ret));
            let body_ty = self.type_of(body);
            self.coerce(body, body_ty, sig.ret, fun.body.span)
        };
        if !fun.is_opaque {
            if matches!(fun.body.kind, ExprKindAst::Block(_)) {
                self.extend_body_assertions();
                self.facts.extend(
                    self.last_facts
                        .iter()
                        .filter(|prop| prop_mentions_companion(prop))
                        .cloned(),
                );
                // Restore the body block's name map so postcondition checking
                // resolves block-local bindings to their unique HIR names.
                self.local_names
                    .extend(std::mem::take(&mut self.last_local_names));
            }
            let strategy_mark = self.facts.len();
            self.facts.extend(self.strategy_facts.iter().cloned());
            self.check_post_body(&fun.body, &sig.post);
            self.facts.truncate(strategy_mark);
        }
        if fun.is_theorem {
            let errors = self
                .diags
                .iter()
                .filter(|diag| matches!(diag.severity, subl_ir::Severity::Error))
                .count();
            if errors == error_mark {
                self.proven_theorems
                    .insert(qualified(&sig.module, &sig.root_key));
                // Publish the theorem's quantified statement as a durable fact
                // so later proofs can use it without repeating the proof.
                if !sig.post.is_empty()
                    && !sig.post.iter().any(prop_mentions_self)
                    && !sig.pre.iter().any(prop_mentions_self)
                {
                    let any = self.types.prim(Prim::Any);
                    let mut form = if sig.post.len() == 1 {
                        sig.post[0].clone()
                    } else {
                        let mut iter = sig.post.iter().cloned();
                        let first = iter.next().expect("non-empty post");
                        iter.fold(first, |left, right| Prop {
                            kind: PropKind::And(Box::new(left), Box::new(right)),
                            span: fun.span,
                        })
                    };
                    let mut pre_parts: Vec<Prop> = Vec::new();
                    fn split_conj(prop: Prop, out: &mut Vec<Prop>) {
                        match prop.kind {
                            PropKind::And(left, right) => {
                                split_conj(*left, out);
                                split_conj(*right, out);
                            }
                            _ => out.push(prop),
                        }
                    }
                    for pre in &sig.pre {
                        split_conj(pre.clone(), &mut pre_parts);
                    }
                    let pre_parts: Vec<Prop> = pre_parts
                        .into_iter()
                        .map(|pre| self.desugar_angle_custom(&pre))
                        .collect();
                    for pre in pre_parts.iter().rev() {
                        form = Prop {
                            kind: PropKind::Implies(Box::new(pre.clone()), Box::new(form)),
                            span: fun.span,
                        };
                    }
                    for (name, ty) in sig.param_names.iter().zip(sig.params.iter()).rev() {
                        form = Prop {
                            kind: PropKind::Forall {
                                name: name.clone(),
                                ty: any,
                                body: Box::new(Prop {
                                    kind: PropKind::Implies(
                                        Box::new(Prop {
                                            kind: PropKind::TypeOf {
                                                term: Term::Var(name.clone()),
                                                ty: *ty,
                                            },
                                            span: fun.span,
                                        }),
                                        Box::new(form),
                                    ),
                                    span: fun.span,
                                }),
                            },
                            span: fun.span,
                        };
                    }
                    let form = self.desugar_angle_custom(&form);
                    if !self
                        .proven_facts
                        .iter()
                        .any(|fact| Self::prop_eq_ignore_span(fact, &form))
                    {
                        if std::env::var_os("SUBL_PUB_TRACE").is_some() {
                            eprintln!("[publish] {} {:?}", sig.root_key, form);
                        }
                        self.proven_facts.push(form);
                        self.proven_fact_modules.push(sig.module.clone());
                    }
                }
            }
        }
        if let Some(contract) = self.expr_contract(body) {
            self.fun_return_contracts.insert(sig.id, contract);
        }

        let pre_ids: Vec<PropId> = sig
            .pre
            .iter()
            .cloned()
            .map(|prop| self.intern_prop(prop))
            .collect();
        let post_ids: Vec<PropId> = sig
            .post
            .iter()
            .cloned()
            .map(|prop| self.intern_prop(prop))
            .collect();

        let kind = if fun.is_opaque {
            FunKind::Opaque
        } else if fun.is_theorem {
            FunKind::Theorem
        } else if fun.name == "main" {
            FunKind::Main
        } else {
            FunKind::Normal
        };
        self.hir.defs.push(Def::Fun(FunDef {
            id: sig.id,
            name: qualified(&sig.module, &fun.name),
            params,
            ret: sig.ret,
            body,
            span: fun.span,
            kind,
            type_params: sig.type_params.clone(),
            pre: pre_ids,
            post: post_ids,
        }));

        self.locals = saved_locals;
        self.type_constraints = saved_constraints;
        self.type_params_map = saved_map;
        self.facts.truncate(base_len);
        self.assertion_facts = saved_assertion_facts;
        self.last_assertions = saved_last_assertions;
        self.strategy_facts = saved_strategy_facts;
        self.current_goal = saved_goal;
        self.current_module = saved_module;
        self.do_depth = saved_do_depth;
        self.local_contracts = saved_contracts;
        self.local_companions = saved_companions;
        self.local_field_contracts = saved_field_contracts;
        let errors = self
            .diags
            .iter()
            .filter(|diag| matches!(diag.severity, subl_ir::Severity::Error))
            .count()
            .saturating_sub(error_mark);
        crate::config::event(
            "fn-done",
            format!(
                "{}.{} {}ms errors={}",
                sig.module,
                sig.root_key,
                crate::config::ms(progress_start),
                errors
            ),
        );
    }

    fn lower_extension(&mut self, fun: &FunAst, ext: &ExtSig) {
        let saved = self.locals.clone();
        let saved_assertion_facts = std::mem::take(&mut self.assertion_facts);
        let saved_last_assertions = std::mem::take(&mut self.last_assertions);
        let saved_constraints = std::mem::take(&mut self.type_constraints);
        let saved_map = std::mem::replace(
            &mut self.type_params_map,
            fun.type_params
                .iter()
                .enumerate()
                .map(|(index, param)| (param.name.clone(), (index as u32, param.kind)))
                .collect(),
        );
        let base_len = self.global_facts.len();
        // Top-level extensions already start from the global fact base; only a
        // nested extension (declared inside a block) needs to temporarily drop
        // the enclosing local facts.
        let saved_facts = if self.facts.len() == base_len {
            self.facts.truncate(base_len);
            None
        } else {
            let outer = std::mem::take(&mut self.facts);
            self.facts.extend_from_slice(self.global_facts);
            Some(outer)
        };
        self.facts.extend(
            self.proven_facts
                .iter()
                .zip(self.proven_fact_modules.iter())
                .filter(|(_, module)| Self::fact_visible_to(&ext.module, module))
                .map(|(fact, _)| fact.clone()),
        );
        for (fact, module) in self.isolated_facts {
            if Self::fact_visible_to(&ext.module, module)
                && !self
                    .facts
                    .iter()
                    .any(|existing| Self::prop_eq_ignore_span(existing, fact))
            {
                self.facts.push(fact.clone());
            }
        }
        self.facts.push(Prop {
            kind: PropKind::TypeOf {
                term: Term::Var("self".to_string()),
                ty: ext.receiver,
            },
            span: fun.span,
        });
        for (offset, ty) in ext.receivers.iter().skip(1).enumerate() {
            self.facts.push(Prop {
                kind: PropKind::TypeOf {
                    term: Term::Var(format!("self{}", offset + 2)),
                    ty: *ty,
                },
                span: fun.span,
            });
        }
        for (param, ty) in fun.params.iter().zip(
            ext.params
                .iter()
                .skip(ext.receivers.len().saturating_sub(1)),
        ) {
            self.facts.push(Prop {
                kind: PropKind::TypeOf {
                    term: Term::Var(param.name.clone()),
                    ty: *ty,
                },
                span: fun.span,
            });
        }
        self.facts.extend(ext.pre.iter().cloned());
        let saved_module = std::mem::replace(&mut self.current_module, ext.module.clone());
        let saved_do_depth = std::mem::replace(&mut self.do_depth, 0);
        let saved_contracts = std::mem::take(&mut self.local_contracts);
        let saved_companions = std::mem::take(&mut self.local_companions);
        self.local_companions.push(BTreeMap::new());
        let saved_field_contracts = std::mem::take(&mut self.local_field_contracts);
        self.locals.clear();
        self.locals.insert("self".to_string(), ext.receiver);
        for (offset, ty) in ext.receivers.iter().skip(1).enumerate() {
            self.locals.insert(format!("self{}", offset + 2), *ty);
        }
        for (param, ty) in fun.params.iter().zip(
            ext.params
                .iter()
                .skip(ext.receivers.len().saturating_sub(1)),
        ) {
            self.locals.insert(param.name.clone(), *ty);
        }

        let body = self.expr(&fun.body);
        let body_ty = self.type_of(body);
        let body = self.coerce(body, body_ty, ext.ret, fun.body.span);
        if matches!(fun.body.kind, ExprKindAst::Block(_)) {
            self.extend_body_assertions();
            self.facts.extend(
                self.last_facts
                    .iter()
                    .filter(|prop| prop_mentions_companion(prop))
                    .cloned(),
            );
        }
        self.check_post_body(&fun.body, &ext.post);

        let pre_ids: Vec<PropId> = ext
            .pre
            .iter()
            .cloned()
            .map(|prop| self.intern_prop(prop))
            .collect();
        let post_ids: Vec<PropId> = ext
            .post
            .iter()
            .cloned()
            .map(|prop| self.intern_prop(prop))
            .collect();

        let mut params = vec![Param {
            name: "self".to_string(),
            ty: ext.receiver,
        }];
        for (offset, ty) in ext.receivers.iter().skip(1).enumerate() {
            params.push(Param {
                name: format!("self{}", offset + 2),
                ty: *ty,
            });
        }
        params.extend(
            fun.params
                .iter()
                .zip(
                    ext.params
                        .iter()
                        .skip(ext.receivers.len().saturating_sub(1)),
                )
                .map(|(param, ty)| Param {
                    name: param.name.clone(),
                    ty: *ty,
                }),
        );

        let display = format!(
            "{}.{}",
            type_label(self.types, self.symbols, ext.receiver),
            fun.name
        );
        self.hir.defs.push(Def::Fun(FunDef {
            id: ext.def,
            name: display,
            params,
            ret: ext.ret,
            body,
            span: fun.span,
            kind: FunKind::Normal,
            type_params: ext.type_params.clone(),
            pre: pre_ids,
            post: post_ids,
        }));

        self.locals = saved;
        self.type_constraints = saved_constraints;
        self.type_params_map = saved_map;
        self.assertion_facts = saved_assertion_facts;
        self.last_assertions = saved_last_assertions;
        match saved_facts {
            Some(outer) => self.facts = outer,
            None => self.facts.truncate(base_len),
        }
        self.current_module = saved_module;
        self.do_depth = saved_do_depth;
        self.local_contracts = saved_contracts;
        self.local_companions = saved_companions;
        self.local_field_contracts = saved_field_contracts;
    }

    fn register_extension(&mut self, fun: &FunAst) -> ExtSig {
        let mut params_map: TypeParams = BTreeMap::new();
        for (index, param) in fun.type_params.iter().enumerate() {
            params_map.insert(param.name.clone(), (index as u32, param.kind));
        }
        let mut receivers: Vec<TypeId> = Vec::new();
        for receiver_ast in &fun.receiver {
            receivers.push(resolve_type_in(
                self.types,
                self.type_names,
                &fun.module,
                &params_map,
                receiver_ast,
                self.diags,
            ));
        }
        let receiver = *receivers.first().expect("extension receiver");
        let mut params: Vec<TypeId> = receivers.iter().skip(1).copied().collect();
        params.extend(fun.params.iter().map(|param| {
            resolve_type_in(
                self.types,
                self.type_names,
                &fun.module,
                &params_map,
                &param.ty,
                self.diags,
            )
        }));
        let ret = resolve_type_in(
            self.types,
            self.type_names,
            &fun.module,
            &params_map,
            &fun.ret,
            self.diags,
        );
        let mut pre = match &fun.pre {
            Some(ast) => prop_of_ast(
                ast,
                fun.span,
                self.types,
                self.type_names,
                &fun.module,
                &params_map,
                self.diags,
                None,
            )
            .into_iter()
            .collect(),
            None => Vec::new(),
        };
        let mut post = match &fun.post {
            Some(ast) => prop_of_ast(
                ast,
                fun.span,
                self.types,
                self.type_names,
                &fun.module,
                &params_map,
                self.diags,
                None,
            )
            .into_iter()
            .collect(),
            None => Vec::new(),
        };
        let ext_names: Vec<String> = std::iter::once("self".to_string())
            .chain(fun.params.iter().map(|param| param.name.clone()))
            .collect();
        normalize_param_refs(&mut pre, &ext_names, fun.span, self.diags);
        normalize_param_refs(&mut post, &ext_names, fun.span, self.diags);

        let label = type_label(self.types, self.symbols, receiver);
        let base = format!(
            "{}_{}",
            type_mangle(self.types, self.symbols, receiver),
            mangle(&fun.name)
        );
        let mangled = format!("{base}_{}", self.symbols.defs.len());
        let id = self.symbols.add(
            format!("{label}.{}", fun.name),
            mangled,
            SymbolKind::Fun,
            fun.span,
        );

        ExtSig {
            def: id,
            module: fun.module.clone(),
            receiver,
            receivers: receivers.clone(),
            name: fun.name.clone(),
            type_params: fun
                .type_params
                .iter()
                .map(|param| TypeParamDef {
                    name: param.name.clone(),
                    kind: param.kind,
                    constraint: None,
                })
                .collect(),
            params,
            ret,
            param_names: std::iter::once("self".to_string())
                .chain(
                    (0..fun.receiver.len().saturating_sub(1))
                        .map(|offset| format!("self{}", offset + 2)),
                )
                .chain(fun.params.iter().map(|param| param.name.clone()))
                .collect(),
            pre,
            post,
        }
    }

    fn hoist_local_function(&mut self, fun: &FunAst) {
        let base = self
            .type_params_map
            .values()
            .map(|(index, _)| *index + 1)
            .max()
            .unwrap_or(0);
        let mut local_map = self.type_params_map.clone();
        let mut bound = Vec::new();
        for (offset, param) in fun.type_params.iter().enumerate() {
            let index = base + offset as u32;
            local_map.insert(param.name.clone(), (index, param.kind));
            bound.push((index, param.kind));
        }

        let param_tys: Vec<TypeId> = fun
            .params
            .iter()
            .map(|param| {
                resolve_type_in(
                    self.types,
                    self.type_names,
                    &self.current_module,
                    &local_map,
                    &param.ty,
                    self.diags,
                )
            })
            .collect();
        let ret_ty = resolve_type_in(
            self.types,
            self.type_names,
            &self.current_module,
            &local_map,
            &fun.ret,
            self.diags,
        );
        // Local functions live in a block, so the surrounding locals and the
        // module's function/struct signatures are all visible from their
        // contracts. Without `names`, propositions using `∈` would reject the
        // local function outright (E-IN-UNSUPPORTED).
        let term_names = TermNames {
            module: &self.current_module,
            sigs: self.sigs,
            structs: self.structs,
            locals: Some(&self.locals),
        };
        let mut pre = match &fun.pre {
            Some(ast) => prop_of_ast(
                ast,
                fun.span,
                self.types,
                self.type_names,
                &self.current_module,
                &local_map,
                self.diags,
                Some(&term_names),
            )
            .into_iter()
            .collect(),
            None => Vec::new(),
        };
        let mut post = match &fun.post {
            Some(ast) => prop_of_ast(
                ast,
                fun.span,
                self.types,
                self.type_names,
                &self.current_module,
                &local_map,
                self.diags,
                Some(&term_names),
            )
            .into_iter()
            .collect(),
            None => Vec::new(),
        };
        let local_names: Vec<String> = fun.params.iter().map(|param| param.name.clone()).collect();
        normalize_param_refs(&mut pre, &local_names, fun.span, self.diags);
        normalize_param_refs(&mut post, &local_names, fun.span, self.diags);
        let fun_ty = self.types.intern(Type::Fun {
            params: param_tys,
            ret: ret_ty,
        });
        let binding_ty = if bound.is_empty() {
            fun_ty
        } else {
            self.types.intern(Type::Forall {
                params: bound,
                body: fun_ty,
            })
        };
        let contract = LocalContract {
            param_names: fun.params.iter().map(|param| param.name.clone()).collect(),
            pre,
            post,
            fun_ty,
            binding_ty,
            ret_ty,
        };
        // Local functions are visible throughout their block, so mutually
        // recursive siblings can reference each other.
        self.locals.insert(fun.name.clone(), binding_ty);
        if let Some(scope) = self.local_contracts.last_mut() {
            scope.insert(fun.name.clone(), contract);
        }
    }

    fn lower_local_function(&mut self, fun: &FunAst) -> ExprId {
        let info = match self
            .local_contracts
            .last()
            .and_then(|scope| scope.get(&fun.name).cloned())
        {
            Some(info) => info,
            None => {
                self.hoist_local_function(fun);
                let Some(info) = self
                    .local_contracts
                    .last()
                    .and_then(|scope| scope.get(&fun.name).cloned())
                else {
                    return self.error_expr(fun.span);
                };
                info
            }
        };

        self.locals.insert(fun.name.clone(), info.binding_ty);
        let value = self.lower_lambda(
            &fun.type_params,
            &fun.params,
            &fun.body,
            fun.span,
            Some(info.fun_ty),
            Some(info.ret_ty),
            Some(&info),
        );
        let value_ty = self.type_of(value);
        self.locals.insert(fun.name.clone(), value_ty);

        self.facts.push(Prop {
            kind: PropKind::TypeOf {
                term: Term::Var(fun.name.clone()),
                ty: value_ty,
            },
            span: fun.span,
        });

        self.hir.add_expr(
            ExprKind::VarDecl {
                name: fun.name.clone(),
                value,
            },
            value_ty,
            fun.span,
        )
    }

    fn expr(&mut self, ast: &ExprAst) -> ExprId {
        self.expr_expected(ast, None)
    }

    /// M0a: if a numeric literal is expected at a user ADT with the
    /// conventional constructors `Zero`/`Succ`, build the nested constructor
    /// value instead of a primitive `Nat` literal.
    fn nat_literal_for_type(
        &mut self,
        value: u64,
        ty: TypeId,
        span: subl_ir::Span,
    ) -> Option<ExprId> {
        let union_members = match self.types.get(ty) {
            Type::Named { .. } => Vec::new(),
            Type::Union(members) => members.clone(),
            _ => return None,
        };
        let mut zero = None;
        let mut succ = None;
        for (name, info) in self.structs.iter() {
            let short = name.rsplit('.').next().unwrap_or(name);
            let matches_ty = info.ty == ty || union_members.contains(&info.ty);
            if short == "Zero" && info.fields.is_empty() {
                if matches_ty || zero.is_none() {
                    zero = Some((info.def, info.ty));
                }
            } else if short == "Succ" && info.fields.len() == 1 && (matches_ty || succ.is_none()) {
                succ = Some((info.def, info.ty));
            }
        }
        let (zero_def, zero_ty) = zero?;
        let (succ_def, succ_ty) = succ?;
        let mut expr = self.hir.add_expr(
            ExprKind::Struct {
                def: zero_def,
                args: Vec::new(),
            },
            zero_ty,
            span,
        );
        for _ in 0..value {
            expr = self.hir.add_expr(
                ExprKind::Struct {
                    def: succ_def,
                    args: vec![expr],
                },
                succ_ty,
                span,
            );
        }
        Some(expr)
    }
    fn expr_expected(&mut self, ast: &ExprAst, expected: Option<TypeId>) -> ExprId {
        match &ast.kind {
            ExprKindAst::Str(value) => {
                self.hir
                    .add_expr(ExprKind::Str(value.clone()), self.str_ty, ast.span)
            }
            ExprKindAst::Nat(value) => {
                if let Some(expected) = expected {
                    if let Some(expr) = self.nat_literal_for_type(*value, expected, ast.span) {
                        return expr;
                    }
                }
                self.hir
                    .add_expr(ExprKind::Nat(*value), self.nat_ty, ast.span)
            }
            ExprKindAst::Rat(value) => {
                self.hir
                    .add_expr(ExprKind::Rat(value.clone()), self.rat_ty, ast.span)
            }
            ExprKindAst::Bool(value) => {
                self.hir
                    .add_expr(ExprKind::Bool(*value), self.bool_ty, ast.span)
            }
            ExprKindAst::Wildcard => {
                self.diags.push(
                    Diagnostic::error("E-WILDCARD-MISUSE", "`_` 只能出现在模式绑定中")
                        .with_span(ast.span),
                );
                self.null_expr(ast.span)
            }
            ExprKindAst::Null => {
                let null = self.types.prim(Prim::Null);
                self.hir.add_expr(ExprKind::Null, null, ast.span)
            }
            ExprKindAst::Dollar => {
                if self.locals.contains_key("$") {
                    return self.lower_var_expr("$", ast.span, expected);
                }
                self.diags.push(
                    Diagnostic::error(
                        "E-DOLLAR-OUTSIDE-POST",
                        "`$` 只能出现在后件或隐式单参 lambda 中",
                    )
                    .with_span(ast.span),
                );
                let null = self.types.prim(Prim::Null);
                self.hir.add_expr(ExprKind::Null, null, ast.span)
            }
            ExprKindAst::ParamRef(index) => {
                self.diags.push(
                    Diagnostic::error(
                        "E-PARAM-REF-OUTSIDE-CONTRACT",
                        format!("`${index}` 只能出现在前件/后件中"),
                    )
                    .with_span(ast.span),
                );
                let null = self.types.prim(Prim::Null);
                self.hir.add_expr(ExprKind::Null, null, ast.span)
            }
            ExprKindAst::Var(name) => self.lower_var_expr(name, ast.span, expected),
            ExprKindAst::Call {
                callee,
                type_args,
                args,
            } => self.lower_call(callee, type_args, args, ast.span, expected),
            ExprKindAst::FunRef { callee, type_args } => {
                self.lower_fun_ref(callee, type_args, ast.span)
            }
            ExprKindAst::If {
                cond,
                then_branch,
                else_branch,
            } => self.lower_if(
                cond,
                then_branch,
                else_branch.as_deref(),
                ast.span,
                expected,
            ),
            ExprKindAst::BinOp { op, lhs, rhs } => {
                self.lower_binop(*op, lhs, rhs, ast.span, expected)
            }
            ExprKindAst::Unary { op, value } => self.lower_unary(*op, value, ast.span, expected),
            ExprKindAst::Index { receiver, index } => self.lower_index(receiver, index, ast.span),
            ExprKindAst::Range { start, end } => self.lower_range(start, end, ast.span),
            ExprKindAst::Block(stmts) => self.lower_block(stmts, ast.span, expected),
            ExprKindAst::When { scrutinee, arms } => {
                self.lower_when(scrutinee, arms, ast.span, expected)
            }
            ExprKindAst::Field { receiver, name } => self.lower_field(receiver, name, ast.span),
            ExprKindAst::MethodCall {
                receiver,
                method,
                args,
            } => self.lower_method_call(receiver, method, args, ast.span),
            ExprKindAst::Tuple(items) => {
                if items.len() < 2 {
                    self.diags.push(
                        Diagnostic::error("E-TUPLE-ARITY", "元组至少需要两个元素")
                            .with_span(ast.span),
                    );
                }
                let expected_items = expected.and_then(|ty| match self.types.get(ty).clone() {
                    Type::Tuple(items) => Some(items),
                    _ => None,
                });
                let ids: Vec<ExprId> = items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        self.expr_expected(
                            item,
                            expected_items
                                .as_ref()
                                .and_then(|items| items.get(index).copied()),
                        )
                    })
                    .collect();
                let item_tys = ids.iter().map(|id| self.type_of(*id)).collect();
                let ty = self.types.intern(Type::Tuple(item_tys));
                self.hir.add_expr(ExprKind::Tuple(ids), ty, ast.span)
            }
            ExprKindAst::Is { value, target } => self.lower_is_expr(value, target, ast.span),
            ExprKindAst::Lambda {
                type_params,
                params,
                body,
            } => self.lower_lambda_ast(type_params, params.as_deref(), body, ast.span, expected),
            ExprKindAst::With {
                receiver,
                body,
                returns_receiver,
            } => self.lower_with(receiver, body, *returns_receiver, ast.span),
            ExprKindAst::Do(body) => {
                self.do_depth += 1;
                let body = self.expr(body);
                self.do_depth -= 1;
                self.ensure_io(body, ast.span)
            }
            ExprKindAst::BindBlock { bindings, body } => {
                // Desugar `{ a = 1, b = 2 => body }` into a block of `var`
                // statements followed by the body expression.
                let mut stmts: Vec<StmtAst> = bindings.iter().cloned().map(StmtAst::Var).collect();
                stmts.push(StmtAst::Expr((**body).clone()));
                let block = ExprAst {
                    kind: ExprKindAst::Block(stmts),
                    span: ast.span,
                };
                self.expr_expected(&block, expected)
            }
            ExprKindAst::ByBlock { prop, proof, body } => {
                // `{ p by { P } => body }`: lower P (which proves p in context),
                // then lower body with the proved p available as a fact.
                let prop = self.prop_from_ast(prop, ast.span);
                let proof_id = self.expr_expected(proof, None);
                let block_facts = std::mem::take(&mut self.last_facts);
                let proven = block_facts
                    .iter()
                    .any(|fact| prop_eq_ignore_span(fact, &prop))
                    || self
                        .facts
                        .iter()
                        .any(|fact| prop_eq_ignore_span(fact, &prop))
                    || verify_goal(
                        self.types,
                        self.certificates,
                        &self.facts,
                        &prop,
                        None,
                        self.nat_ty,
                    );
                if !proven {
                    self.diags.push(
                        Diagnostic::error("E-CANNOT-PROVE", "无法证明 `by` 块中的命题")
                            .with_span(ast.span),
                    );
                }
                let _ = proof_id;
                let marker = self.facts.len();
                if proven {
                    self.facts.push(prop.clone());
                }
                let result = self.expr_expected(body, expected);
                self.facts.truncate(marker);
                result
            }
            ExprKindAst::ExistsElim {
                names,
                source,
                target,
            } => self.lower_exists_elim(names, source, target, ast.span),
        }
    }

    /// `{ ∃x, y . P => Q }`: introduce fresh witnesses for the existential
    /// binders, assume their type conjuncts plus P, and prove Q. On success Q
    /// is exported as a fact.
    fn lower_exists_elim(
        &mut self,
        names: &[String],
        source: &PropAst,
        target: &PropAst,
        span: subl_ir::Span,
    ) -> ExprId {
        // The witness binders live in the block prefix (`∃ s . …`), which the
        // `PropAst` does not carry. Register them as locals *before* lowering
        // the source: calls inside the proposition are lowered as expressions
        // by `install_prop_call_facts`, so `mem(s, s)` needs `s` in scope.
        let mut saved_witnesses: Vec<(String, Option<TypeId>)> = Vec::new();
        for (name, ty) in witness_type_conjuncts(source, names) {
            let resolved = ty.map(|ty| {
                resolve_type_in(
                    self.types,
                    self.type_names,
                    &self.current_module,
                    &self.type_params_map,
                    ty,
                    self.diags,
                )
            });
            saved_witnesses.push((
                name.clone(),
                self.locals
                    .insert(name, resolved.unwrap_or(self.types.prim(Prim::Any))),
            ));
        }
        let source_body = self.prop_from_ast(source, span);
        let target_prop = self.prop_from_ast(target, span);
        for (name, previous) in saved_witnesses {
            match previous {
                Some(ty) => {
                    self.locals.insert(name, ty);
                }
                None => {
                    self.locals.remove(&name);
                }
            }
        }
        // Rebuild the full existential proposition for the source check:
        // names were parsed separately, so wrap the body back up.
        let mut source_prop = source_body.clone();
        for name in names.iter().rev() {
            source_prop = Prop {
                kind: PropKind::Exists {
                    name: name.clone(),
                    ty: self.types.prim(Prim::Any),
                    body: Box::new(source_prop),
                },
                span,
            };
        }
        if !verify_goal(
            self.types,
            self.certificates,
            &self.facts,
            &source_prop,
            None,
            self.nat_ty,
        ) {
            self.diags.push(
                Diagnostic::error("E-OBTAIN-UNPROVEN", "无法证明存在消去的来源存在命题")
                    .with_span(span),
            );
        }
        // Peel the existential binders (names must match, in order). A binder's
        // body may be `(x : T) ∧ P(x)`: the type conjunct supplies the witness
        // type, the rest is assumed below.
        let mut assumptions: Vec<Prop> = Vec::new();
        let mut cursor = source_body.clone();
        let mut bound: Vec<(String, TypeId)> = Vec::new();
        for name in names {
            // `source` is the body P(x) (binders were parsed separately); descend
            // through any nested Exists layers, recording each binder.
            let mut cursor_ty = None;
            if let PropKind::And(left, right) = &cursor.kind {
                if let PropKind::TypeOf {
                    term: Term::Var(v),
                    ty,
                } = &left.kind
                {
                    if v == name || bound.is_empty() {
                        cursor_ty = Some(*ty);
                        cursor = (**right).clone();
                    }
                }
            }
            match cursor.kind.clone() {
                PropKind::Exists { ty, body, .. } => {
                    bound.push((name.clone(), cursor_ty.unwrap_or(ty)));
                    cursor = *body;
                }
                _ if bound.is_empty() && cursor_ty.is_some() => {
                    // `(x : T) ∧ P` without an explicit ∃ layer: the outer
                    // source was already the body, only the type was stripped.
                    bound.push((name.clone(), cursor_ty.expect("type conjunct")));
                }
                _ if bound.len() + 1 == names.len()
                    && cursor_ty.is_none()
                    && matches!(
                        cursor.kind,
                        PropKind::TypeOf { .. } | PropKind::Rel { .. } | PropKind::And(..)
                    ) =>
                {
                    // Last binder: body is P itself (binders parsed separately).
                    bound.push((name.clone(), self.types.prim(Prim::Any)));
                }
                _ => {
                    self.diags.push(
                        Diagnostic::error("E-OBTAIN-NOT-EXISTS", "存在消去的来源必须是存在命题")
                            .with_span(span),
                    );
                    return self.null_expr(span);
                }
            }
        }
        let mut conjuncts = Vec::new();
        collect_conjuncts_prop(&cursor, &mut conjuncts);
        let mut rest = Vec::new();
        for conjunct in conjuncts {
            if let PropKind::TypeOf {
                term: Term::Var(v),
                ty,
            } = &conjunct.kind
            {
                if let Some((_name, slot)) = bound.iter_mut().find(|(n, _)| n == v) {
                    *slot = *ty;
                    continue;
                }
            }
            rest.push(conjunct);
        }
        for (name, ty) in &bound {
            assumptions.push(Prop {
                kind: PropKind::TypeOf {
                    term: Term::Var(name.clone()),
                    ty: *ty,
                },
                span,
            });
        }
        if let Some(rest_prop) = rest.into_iter().reduce(|a, b| Prop {
            kind: PropKind::And(Box::new(a), Box::new(b)),
            span,
        }) {
            let mut map = BTreeMap::new();
            for (name, _) in &bound {
                map.insert(name.clone(), Term::Var(name.clone()));
            }
            let _ = map;
            assumptions.push(rest_prop);
        }
        let base = self.facts.len();
        self.facts.extend(assumptions.iter().cloned());
        let mut saved_locals = Vec::new();
        for (name, ty) in &bound {
            saved_locals.push((name.clone(), self.locals.insert(name.clone(), *ty)));
        }
        let target_proven = self
            .facts
            .iter()
            .any(|fact| prop_eq_ignore_span(fact, &target_prop))
            || verify_goal(
                self.types,
                self.certificates,
                &self.facts,
                &target_prop,
                None,
                self.nat_ty,
            );
        let target_id = self.null_expr(span);
        self.facts.truncate(base);
        for (name, previous) in saved_locals {
            match previous {
                Some(ty) => {
                    self.locals.insert(name, ty);
                }
                None => {
                    self.locals.remove(&name);
                }
            }
        }
        if target_proven {
            self.facts.push(target_prop);
        } else {
            self.diags.push(
                Diagnostic::error("E-OBTAIN-UNPROVEN-TARGET", "存在消去没有证明目标命题")
                    .with_span(span),
            );
        }
        target_id
    }

    fn lower_var_expr(
        &mut self,
        name: &str,
        span: subl_ir::Span,
        expected: Option<TypeId>,
    ) -> ExprId {
        if let Some(ty) = self.locals.get(name).copied() {
            let hir_name = self
                .local_names
                .get(name)
                .cloned()
                .unwrap_or_else(|| name.to_string());
            let expr = self.hir.add_expr(ExprKind::Var(hir_name), ty, span);
            if let Some(contract) = self.local_contract(name) {
                self.expr_contracts.insert(expr, contract);
            }
            return expr;
        }

        if let Some(sig) = self.resolve_sig(name) {
            if sig.is_root {
                return self.lower_root_value(&sig, None, span);
            }
            if !sig.dict_params.is_empty() {
                if let Some(subst) = self.infer_fun_value_subst(&sig, expected) {
                    return self.lower_constrained_fun_value(&sig, subst, span);
                }
                self.diags.push(
                    Diagnostic::error(
                        "E-CANNOT-INFER",
                        "无法推断受约束函数值的类型参数；请标注期望函数类型或使用 `f[T]`",
                    )
                    .with_span(span),
                );
                return self.error_expr(span);
            }
            let ty = if sig.type_params.is_empty() {
                self.contracted_fun_type(
                    sig.params.clone(),
                    sig.ret,
                    &sig.pre,
                    &sig.post,
                    &sig.param_names,
                )
            } else {
                let body = self.contracted_fun_type(
                    sig.params.clone(),
                    sig.ret,
                    &sig.pre,
                    &sig.post,
                    &sig.param_names,
                );
                let params = sig
                    .type_params
                    .iter()
                    .enumerate()
                    .map(|(index, param)| (index as u32, param.kind))
                    .collect();
                self.types.intern(Type::Forall { params, body })
            };
            let expr = self.hir.add_expr(
                ExprKind::FunRef {
                    def: sig.id,
                    type_args: Vec::new(),
                },
                ty,
                span,
            );
            if let Some(contract) = self.value_contract(name) {
                self.expr_contracts.insert(expr, contract);
            }
            return expr;
        }

        if let Some(info) = self.resolve_struct(name) {
            if !info.fields.is_empty() {
                self.diags.push(
                    Diagnostic::error(
                        "E-ARITY",
                        format!("构造子 `{name}` 需要 {} 个实参", info.fields.len()),
                    )
                    .with_span(span),
                );
            }
            return self.hir.add_expr(
                ExprKind::Struct {
                    def: info.def,
                    args: Vec::new(),
                },
                info.ty,
                span,
            );
        }

        self.diags.push(
            Diagnostic::error("E-UNBOUND-NAME", format!("未绑定名字 `{name}`")).with_span(span),
        );
        let null = self.types.prim(Prim::Null);
        self.hir
            .add_expr(ExprKind::Var(name.to_string()), null, span)
    }

    fn lower_fun_ref(
        &mut self,
        callee: &str,
        type_args: &[TypeAst],
        span: subl_ir::Span,
    ) -> ExprId {
        let Some(sig) = self.resolve_sig(callee) else {
            self.diags.push(
                Diagnostic::error("E-NAME-UNKNOWN", format!("未知函数 `{callee}`")).with_span(span),
            );
            return self.error_expr(span);
        };

        if sig.is_root && type_args.is_empty() {
            return self.lower_root_value(&sig, None, span);
        }

        if type_args.len() != sig.type_params.len() {
            self.diags.push(
                Diagnostic::error(
                    "E-ARITY",
                    format!(
                        "`{callee}` 期望 {} 个类型实参，实际 {} 个",
                        sig.type_params.len(),
                        type_args.len()
                    ),
                )
                .with_span(span),
            );
        }

        let mut resolved = Vec::new();
        for ast in type_args {
            resolved.push(resolve_type_in(
                self.types,
                self.type_names,
                &self.current_module,
                &self.type_params_map,
                ast,
                self.diags,
            ));
        }
        let subst: BTreeMap<u32, TypeId> = resolved
            .iter()
            .enumerate()
            .map(|(index, ty)| (index as u32, *ty))
            .collect();

        if !sig.is_root && !sig.dict_params.is_empty() {
            if type_args.len() != sig.type_params.len() {
                return self.error_expr(span);
            }
            return self.lower_constrained_fun_value(&sig, subst, span);
        }

        let params = sig
            .params
            .iter()
            .map(|ty| self.substitute(*ty, &subst))
            .collect();
        let ret = self.substitute(sig.ret, &subst);
        if sig.is_root {
            return self.lower_root_value(&sig, Some(&subst), span);
        }
        let pre: Vec<Prop> = sig
            .pre
            .iter()
            .map(|prop| self.substitute_prop_types(prop, &subst))
            .collect();
        let post: Vec<Prop> = sig
            .post
            .iter()
            .map(|prop| self.substitute_prop_types(prop, &subst))
            .collect();
        let ty = self.contracted_fun_type(params, ret, &pre, &post, &sig.param_names);

        let expr = self.hir.add_expr(
            ExprKind::FunRef {
                def: sig.id,
                type_args: resolved,
            },
            ty,
            span,
        );
        if let Some(contract) = self.value_contract(callee) {
            self.expr_contracts.insert(expr, contract);
        }
        expr
    }

    fn contracted_fun_type(
        &mut self,
        params: Vec<TypeId>,
        ret: TypeId,
        pre: &[Prop],
        post: &[Prop],
        names: &[String],
    ) -> TypeId {
        let base = self.types.intern(Type::Fun { params, ret });
        if pre.is_empty() && post.is_empty() {
            return base;
        }
        let pre = positional_contract(pre, names);
        let post = positional_contract(post, names);
        let contract = self.types.intern_contract(pre, post);
        self.types.intern(Type::Contract { base, contract })
    }

    fn infer_fun_value_subst(
        &mut self,
        sig: &FunSig,
        expected: Option<TypeId>,
    ) -> Option<BTreeMap<u32, TypeId>> {
        let expected = expected?;
        let (base, _) = unwrap_contract(self.types, expected);
        let (params, ret) = match self.types.get(base).clone() {
            Type::Fun { params, ret } => (params, ret),
            Type::Forall { body, .. } => match self.types.get(body).clone() {
                Type::Fun { params, ret } => (params, ret),
                _ => return None,
            },
            _ => return None,
        };
        if params.len() != sig.params.len() {
            return None;
        }
        let mut subst = BTreeMap::new();
        for (pattern, actual) in sig.params.iter().zip(params.iter()) {
            unify_pattern(self.types, *pattern, *actual, &mut subst);
        }
        unify_pattern(self.types, sig.ret, ret, &mut subst);
        if sig
            .type_params
            .iter()
            .enumerate()
            .all(|(index, _)| subst.contains_key(&(index as u32)))
        {
            Some(subst)
        } else {
            None
        }
    }

    /// Builds a dictionary-carrying wrapper for a constrained generic function
    /// used as a value, e.g. `render` at `(User) => Str` or `render[User]`.
    fn lower_constrained_fun_value(
        &mut self,
        sig: &FunSig,
        mut subst: BTreeMap<u32, TypeId>,
        span: subl_ir::Span,
    ) -> ExprId {
        let params: Vec<TypeId> = sig
            .params
            .iter()
            .map(|ty| self.substitute(*ty, &subst))
            .collect();
        let ret = self.substitute(sig.ret, &subst);
        let lambda_params: Vec<Param> = sig
            .param_names
            .iter()
            .zip(params.iter())
            .map(|(name, ty)| Param {
                name: name.clone(),
                ty: *ty,
            })
            .collect();
        let mut args: Vec<ExprId> = lambda_params
            .iter()
            .map(|param| {
                self.hir
                    .add_expr(ExprKind::Var(param.name.clone()), param.ty, span)
            })
            .collect();
        for dict in &sig.dict_params {
            let arg = self.build_dict_arg(dict, &mut subst, sig.type_params.len(), None, span);
            args.push(arg);
        }
        let body = self.hir.add_expr(
            ExprKind::Call {
                callee: Callee::Def(sig.id),
                args,
            },
            ret,
            span,
        );
        let pre: Vec<Prop> = sig
            .pre
            .iter()
            .map(|prop| self.substitute_prop_types(prop, &subst))
            .collect();
        let post: Vec<Prop> = sig
            .post
            .iter()
            .map(|prop| self.substitute_prop_types(prop, &subst))
            .collect();
        let ty = self.contracted_fun_type(params, ret, &pre, &post, &sig.param_names);
        self.hir.add_expr(
            ExprKind::Lambda {
                params: lambda_params,
                body,
            },
            ty,
            span,
        )
    }

    fn lower_root_value(
        &mut self,
        sig: &FunSig,
        subst: Option<&BTreeMap<u32, TypeId>>,
        span: subl_ir::Span,
    ) -> ExprId {
        if let Some(subst) = subst {
            if !sig.dict_params.is_empty() {
                self.validate_root_constraints(sig, subst, span);
            }
        }
        let params: Vec<TypeId> = sig
            .params
            .iter()
            .map(|ty| match subst {
                Some(subst) => self.substitute(*ty, subst),
                None => *ty,
            })
            .collect();
        let ret = match subst {
            Some(subst) => self.substitute(sig.ret, subst),
            None => sig.ret,
        };

        let lambda_params: Vec<Param> = sig
            .param_names
            .iter()
            .zip(params.iter())
            .map(|(name, ty)| Param {
                name: name.clone(),
                ty: *ty,
            })
            .collect();
        let args: Vec<ExprId> = lambda_params
            .iter()
            .map(|param| {
                self.hir
                    .add_expr(ExprKind::Var(param.name.clone()), param.ty, span)
            })
            .collect();
        let body = self.hir.add_expr(
            ExprKind::Call {
                callee: Callee::Root(sig.root_key.clone()),
                args,
            },
            ret,
            span,
        );
        let fun_ty = self.types.intern(Type::Fun { params, ret });
        let ty = if subst.is_none() && !sig.type_params.is_empty() {
            let params = sig
                .type_params
                .iter()
                .enumerate()
                .map(|(index, param)| (index as u32, param.kind))
                .collect();
            self.types.intern(Type::Forall {
                params,
                body: fun_ty,
            })
        } else {
            fun_ty
        };

        self.hir.add_expr(
            ExprKind::Lambda {
                params: lambda_params,
                body,
            },
            ty,
            span,
        )
    }

    fn resolve_struct(&self, name: &str) -> Option<StructInfo> {
        scoped_get(self.structs, &self.current_module, name).cloned()
    }

    fn resolve_value_type_name(&self, name: &str) -> Option<TypeId> {
        match name {
            "Nat" => Some(self.nat_ty),
            "Int" => self
                .types
                .types
                .iter()
                .position(|ty| matches!(ty, Type::Prim(Prim::Int)))
                .map(|index| TypeId(index as u32)),
            "Rat" => Some(self.rat_ty),
            "Str" => Some(self.str_ty),
            "Bool" => Some(self.bool_ty),
            "Null" => Some(self.null_ty),
            "Any" => self
                .types
                .types
                .iter()
                .position(|ty| matches!(ty, Type::Prim(Prim::Any)))
                .map(|index| TypeId(index as u32)),
            "Nothing" => self
                .types
                .types
                .iter()
                .position(|ty| matches!(ty, Type::Prim(Prim::Nothing)))
                .map(|index| TypeId(index as u32)),
            _ => lookup_type(self.type_names, &self.current_module, name),
        }
    }

    fn resolve_sig(&self, name: &str) -> Option<FunSig> {
        if !self.current_module.is_empty() {
            let local = format!("{}.{}", self.current_module, name);
            if let Some(sig) = self.sigs.get(&local) {
                return Some(sig.clone());
            }
        }
        if let Some(sig) = self.sigs.get(name) {
            return Some(sig.clone());
        }
        // Host `@root` primitives are callable by their bare declared name,
        // e.g. `readLine()` in addition to `stdlib::readLine()`.
        if !name.contains('.') {
            let mut found = None;
            for sig in self.sigs.values() {
                if sig.is_root && sig.root_key == name {
                    if found.is_some() {
                        return None;
                    }
                    found = Some(sig);
                }
            }
            return found.cloned();
        }
        None
    }

    fn lower_call(
        &mut self,
        callee: &str,
        type_args: &[TypeAst],
        args: &[ExprAst],
        span: subl_ir::Span,
        expected: Option<TypeId>,
    ) -> ExprId {
        if !self.locals.contains_key(callee) {
            if let Some(sig) = self.resolve_sig(callee) {
                if sig.is_root {
                    let mut subst = if type_args.is_empty() {
                        BTreeMap::new()
                    } else {
                        self.build_substitution(&sig, type_args, &[], span)
                    };
                    if type_args.is_empty() {
                        if let Some(expected) = expected {
                            if self.expected_constrains(expected) {
                                unify_pattern(self.types, sig.ret, expected, &mut subst);
                            }
                        }
                    }
                    let expected_params: Vec<TypeId> = sig
                        .params
                        .iter()
                        .map(|ty| self.substitute(*ty, &subst))
                        .collect();
                    let pass_expected: Vec<bool> = expected_params
                        .iter()
                        .map(|_| !type_args.is_empty() || sig.type_params.is_empty())
                        .collect();
                    let mut arg_ids: Vec<ExprId> = args
                        .iter()
                        .enumerate()
                        .map(|(index, arg)| {
                            let expected = if pass_expected.get(index).copied().unwrap_or(false) {
                                expected_params.get(index).copied()
                            } else {
                                None
                            };
                            self.expr_expected(arg, expected)
                        })
                        .collect();
                    if type_args.is_empty() {
                        for (param_ty, arg) in sig.params.iter().zip(arg_ids.iter()) {
                            let actual = self.type_of(*arg);
                            unify_pattern(self.types, *param_ty, actual, &mut subst);
                        }
                        self.instantiate_forall_args(&sig.params, &mut arg_ids, &mut subst, span);
                        self.default_missing_type_params(&sig, &mut subst, span);
                    }
                    if !sig.dict_params.is_empty() {
                        self.validate_root_constraints(&sig, &subst, span);
                    }
                    let params: Vec<TypeId> = sig
                        .params
                        .iter()
                        .map(|ty| self.substitute(*ty, &subst))
                        .collect();
                    let ret = self.substitute(sig.ret, &subst);
                    self.coerce_args(&mut arg_ids, &params, span);
                    return self.hir.add_expr(
                        ExprKind::Call {
                            callee: Callee::Root(sig.root_key.clone()),
                            args: arg_ids,
                        },
                        ret,
                        span,
                    );
                }
                let mut subst = if type_args.is_empty() {
                    BTreeMap::new()
                } else {
                    self.build_substitution(&sig, type_args, &[], span)
                };
                if type_args.is_empty() {
                    if let Some(expected) = expected {
                        if self.expected_constrains(expected) {
                            unify_pattern(self.types, sig.ret, expected, &mut subst);
                        }
                    }
                }
                let mut arg_ids: Vec<Option<ExprId>> = vec![None; args.len()];
                // First pass: lower arguments that are not lambdas so their
                // types can instantiate generic parameters before lambdas are
                // checked (bidirectional argument inference).
                for (index, arg) in args.iter().enumerate() {
                    if matches!(arg.kind, ExprKindAst::Lambda { .. }) {
                        continue;
                    }
                    let param_ty = sig
                        .params
                        .get(index)
                        .map(|ty| self.substitute(*ty, &subst))
                        .unwrap_or_else(|| self.types.prim(Prim::Null));
                    let expected_ty = if !type_args.is_empty()
                        || !contains_unbound_param(self.types, param_ty, &subst)
                    {
                        Some(param_ty)
                    } else {
                        None
                    };
                    let id = self.expr_expected(arg, expected_ty);
                    if type_args.is_empty() {
                        let actual = self.type_of(id);
                        if let Some(param) = sig.params.get(index) {
                            unify_pattern(self.types, *param, actual, &mut subst);
                        }
                    }
                    arg_ids[index] = Some(id);
                }
                let expected_params: Vec<TypeId> = sig
                    .params
                    .iter()
                    .map(|ty| self.substitute(*ty, &subst))
                    .collect();
                // Second pass: lambdas now see fully instantiated parameter types.
                for (index, arg) in args.iter().enumerate() {
                    if arg_ids[index].is_some() {
                        continue;
                    }
                    let expected_ty = expected_params.get(index).copied().filter(|ty| {
                        type_args.is_empty() && self.lambda_expected_ok(*ty, &subst)
                            || !type_args.is_empty()
                    });
                    arg_ids[index] = Some(self.expr_expected(arg, expected_ty));
                }
                let mut arg_ids: Vec<ExprId> = arg_ids
                    .into_iter()
                    .map(|id| id.unwrap_or_else(|| self.error_expr(span)))
                    .collect();
                if type_args.is_empty() {
                    for (param_ty, arg) in sig.params.iter().zip(arg_ids.iter()) {
                        let actual = self.type_of(*arg);
                        unify_pattern(self.types, *param_ty, actual, &mut subst);
                    }
                    self.instantiate_forall_args(&sig.params, &mut arg_ids, &mut subst, span);
                }
                let mut dict_arg_ids = Vec::new();
                for dict in &sig.dict_params {
                    let concrete = subst.get(&dict.type_param).copied();
                    let trait_value = concrete.and_then(|concrete| {
                        self.types.trait_of_type(concrete)?;
                        sig.params
                            .iter()
                            .zip(arg_ids.iter())
                            .find_map(|(param, arg)| {
                                let param_ty = self.substitute(*param, &subst);
                                if self.types.trait_of_type(param_ty).is_some()
                                    && is_subtype(self.types, param_ty, concrete)
                                {
                                    Some(*arg)
                                } else {
                                    None
                                }
                            })
                    });
                    dict_arg_ids.push(self.build_dict_arg(
                        dict,
                        &mut subst,
                        sig.type_params.len(),
                        trait_value,
                        span,
                    ));
                }
                if type_args.is_empty() {
                    self.default_missing_type_params(&sig, &mut subst, span);
                }

                let arg_terms: Vec<Option<Term>> =
                    args.iter().map(|arg| self.resolve_term(arg)).collect();
                let mut return_contract: Option<LocalContract> = None;
                let mut param_posts: Vec<(LocalContract, BTreeMap<String, Term>)> = Vec::new();
                for (index, arg_id) in arg_ids.iter().copied().enumerate() {
                    let contract = self.expr_contract(arg_id).or_else(|| {
                        args.get(index).and_then(|arg| {
                            if let ExprKindAst::Var(name) = &arg.kind {
                                self.value_contract(name)
                            } else {
                                None
                            }
                        })
                    });
                    let Some(contract) = contract else {
                        continue;
                    };
                    let Some(param_name) = sig.param_names.get(index) else {
                        continue;
                    };
                    if let Some(calls) = sig.param_summary.calls.get(param_name) {
                        for call_args in calls {
                            let mut map: BTreeMap<String, Term> = BTreeMap::new();
                            let mut complete = true;
                            for (name, term) in sig.param_names.iter().zip(arg_terms.iter()) {
                                match term {
                                    Some(term) => {
                                        map.insert(name.clone(), term.clone());
                                    }
                                    None => {
                                        complete = false;
                                        break;
                                    }
                                }
                            }
                            if !complete {
                                continue;
                            }
                            let substituted: Vec<Term> = call_args
                                .iter()
                                .map(|term| subst_term_with(term, &map))
                                .collect();
                            let call_map: BTreeMap<String, Term> = contract
                                .param_names
                                .iter()
                                .zip(substituted.iter())
                                .map(|(name, term)| (name.clone(), term.clone()))
                                .collect();
                            for pre in &contract.pre {
                                let goal = subst_prop_with(pre, &call_map);
                                if !verify_goal(
                                    self.types,
                                    self.certificates,
                                    &self.facts,
                                    &goal,
                                    None,
                                    self.nat_ty,
                                ) {
                                    self.diags.push(
                                        Diagnostic::error(
                                            "E-CANNOT-PROVE",
                                            format!("无法证明函数参数 `{param_name}` 的前件"),
                                        )
                                        .with_span(span),
                                    );
                                }
                            }
                            if sig.param_summary.returns_param_call.as_deref() == Some(param_name)
                                && param_posts.is_empty()
                            {
                                param_posts.push((contract.clone(), call_map));
                            }
                        }
                    }
                    if sig.param_summary.returns_param.as_deref() == Some(param_name) {
                        return_contract = Some(contract.clone());
                    }
                }

                let params: Vec<TypeId> = sig
                    .params
                    .iter()
                    .map(|ty| self.substitute(*ty, &subst))
                    .collect();
                let mut ret = self.substitute(sig.ret, &subst);
                for (contract, call_map) in &param_posts {
                    ret = self.refine_return(ret, &contract.post);
                    let companion = Prop {
                        kind: PropKind::Companion {
                            name: format!("{}::{}", callee, "parameter"),
                            type_args: Vec::new(),
                            args: contract
                                .param_names
                                .iter()
                                .filter_map(|name| call_map.get(name).cloned())
                                .collect(),
                        },
                        span,
                    };
                    self.facts.push(companion.clone());
                    for post in &contract.post {
                        let post = subst_prop_with(post, call_map);
                        self.facts.push(Prop {
                            kind: PropKind::Implies(Box::new(companion.clone()), Box::new(post)),
                            span,
                        });
                    }
                }
                self.coerce_args(&mut arg_ids, &params, span);

                let mut param_map: BTreeMap<String, Term> = BTreeMap::new();
                for (name, arg) in sig.param_names.iter().zip(args.iter()) {
                    if let Some(term) = self.resolve_term(arg) {
                        param_map.insert(name.clone(), term);
                    }
                }
                for pre in &sig.pre {
                    let pre = self.substitute_prop_types(pre, &subst);
                    let goal = self.desugar_angle_custom(&subst_prop_with(&pre, &param_map));
                    if !verify_goal(
                        self.types,
                        self.certificates,
                        &self.facts,
                        &goal,
                        None,
                        self.nat_ty,
                    ) {
                        self.diags.push(
                            Diagnostic::error("E-CANNOT-PROVE", "无法证明函数的前件")
                                .with_span(span),
                        );
                    }
                }

                let ret = self.refine_return(ret, &sig.post);

                let mut companion_args = Vec::new();
                for arg in args {
                    if let Some(term) = self.resolve_term(arg) {
                        companion_args.push(term);
                    }
                }
                let companion = Prop {
                    kind: PropKind::Companion {
                        name: callee.to_string(),
                        type_args: sig
                            .type_params
                            .iter()
                            .enumerate()
                            .map(|(index, _)| {
                                subst
                                    .get(&(index as u32))
                                    .copied()
                                    .unwrap_or_else(|| self.types.intern(Type::Param(index as u32)))
                            })
                            .collect(),
                        args: companion_args.clone(),
                    },
                    span,
                };
                self.facts.push(companion.clone());
                let mut lambda_renames: Vec<(String, String)> = Vec::new();
                let base = callee.rsplit('.').next().unwrap_or(callee);
                for (index, (param, arg)) in sig.param_names.iter().zip(args.iter()).enumerate() {
                    if matches!(arg.kind, ExprKindAst::Lambda { .. }) {
                        let companion_name = if index == 0 {
                            format!("${base}")
                        } else {
                            format!("${base}{}", index + 1)
                        };
                        if self.register_lambda_companion(arg, &companion_name, span) {
                            lambda_renames.push((param.clone(), companion_name));
                        }
                    } else if let ExprKindAst::Var(source) = &arg.kind {
                        if let Some(companion_name) = self.local_companion(source) {
                            lambda_renames.push((param.clone(), companion_name));
                        }
                    }
                }
                // The result term of this call: `$` in a postcondition denotes it.
                let call_term = Term::App {
                    func: Box::new(Term::Var(callee.to_string())),
                    args: companion_args.clone(),
                };
                for post in &sig.post {
                    let mut post = self.substitute_prop_types(post, &subst);
                    post = subst_prop_with(&post, &param_map);
                    post = subst_self(&post, Some(&call_term));
                    for (from, to) in &lambda_renames {
                        post = rename_prop_callee(&post, from, to);
                    }
                    self.facts.push(Prop {
                        kind: PropKind::Implies(Box::new(companion.clone()), Box::new(post)),
                        span,
                    });
                }

                arg_ids.extend(dict_arg_ids);

                let call = self.hir.add_expr(
                    ExprKind::Call {
                        callee: Callee::Def(sig.id),
                        args: arg_ids,
                    },
                    ret,
                    span,
                );
                if let Some(contract) = return_contract {
                    self.expr_contracts.insert(call, contract);
                } else if let Some(contract) = self.fun_return_contracts.get(&sig.id).cloned() {
                    self.expr_contracts.insert(call, contract);
                }
                return call;
            }
        }

        if let Some(info) = self.resolve_struct(callee) {
            if info.opaque {
                self.diags.push(
                    Diagnostic::error(
                        "E-OPAQUE-NO-CONSTRUCTOR",
                        format!("不透明类型 `{callee}` 没有构造子"),
                    )
                    .with_span(span)
                    .note("`@opaque type` 只声明载体；请用 `@opaque fun` 或 `axiom` 引入它的常量与运算。"),
                );
                return self.hir.add_expr(ExprKind::Null, self.null_ty, span);
            }
            let mut subst: BTreeMap<u32, TypeId> = BTreeMap::new();
            if !type_args.is_empty() {
                if type_args.len() != info.type_params.len() {
                    self.diags.push(
                        Diagnostic::error(
                            "E-GENERIC-ARITY",
                            format!(
                                "`{callee}` 期望 {} 个类型实参，实际 {} 个",
                                info.type_params.len(),
                                type_args.len()
                            ),
                        )
                        .with_span(span),
                    );
                }
                for (index, ast) in type_args.iter().enumerate() {
                    let ty = resolve_type_in(
                        self.types,
                        self.type_names,
                        &self.current_module,
                        &self.type_params_map,
                        ast,
                        self.diags,
                    );
                    subst.insert(index as u32, ty);
                }
            }
            // Bidirectional inference: use the expected result type to fill
            // generic parameters before lowering the arguments.
            if type_args.is_empty() && !info.type_params.is_empty() {
                if let Some(expected) = expected {
                    if self.expected_constrains(expected) {
                        let params: Vec<TypeId> = (0..info.type_params.len())
                            .map(|index| self.types.intern(Type::Param(index as u32)))
                            .collect();
                        let generic_ty = self.types.intern(Type::Named {
                            def: info.def,
                            args: params,
                        });
                        let target = self
                            .expected_member_type(expected, info.def)
                            .unwrap_or(expected);
                        unify_pattern(self.types, generic_ty, target, &mut subst);
                    }
                }
            }
            let mut arg_ids: Vec<ExprId> = Vec::new();
            for (index, arg) in args.iter().enumerate() {
                let field_ty = info
                    .fields
                    .get(index)
                    .map(|field| self.substitute(field.ty, &subst));
                let expected_arg = field_ty.filter(|ty| {
                    !type_args.is_empty() || !contains_unbound_param(self.types, *ty, &subst)
                });
                let id = self.expr_expected(arg, expected_arg);
                if type_args.is_empty() {
                    if let Some(field) = info.fields.get(index) {
                        let actual = self.type_of(id);
                        unify_pattern(self.types, field.ty, actual, &mut subst);
                    }
                }
                arg_ids.push(id);
            }

            let mut resolved_args = Vec::new();
            for index in 0..info.type_params.len() {
                match subst.get(&(index as u32)) {
                    Some(ty) => resolved_args.push(*ty),
                    None => {
                        self.diags.push(
                            Diagnostic::error(
                                "E-CANNOT-INFER",
                                format!("无法推断 `{callee}` 的类型参数"),
                            )
                            .with_span(span),
                        );
                        resolved_args.push(self.types.prim(Prim::Null));
                    }
                }
            }

            let field_tys: Vec<TypeId> = info
                .fields
                .iter()
                .map(|field| self.substitute(field.ty, &subst))
                .collect();
            self.coerce_args(&mut arg_ids, &field_tys, span);

            let ty = if info.type_params.is_empty() {
                info.ty
            } else {
                self.types.intern(Type::Named {
                    def: info.def,
                    args: resolved_args.clone(),
                })
            };

            let mut param_map: BTreeMap<String, Term> = BTreeMap::new();
            for (field, arg) in info.fields.iter().zip(args.iter()) {
                if let Some(term) = self.resolve_term(arg) {
                    param_map.insert(field.name.clone(), term);
                }
            }
            let companion = Prop {
                kind: PropKind::Companion {
                    name: callee.to_string(),
                    type_args: resolved_args.clone(),
                    args: info
                        .fields
                        .iter()
                        .zip(args.iter())
                        .filter_map(|(_, arg)| self.resolve_term(arg))
                        .collect(),
                },
                span,
            };
            for pre in &info.pre {
                let pre = self.substitute_prop_types(pre, &subst);
                let goal = subst_prop_with(&pre, &param_map);
                if !verify_goal(
                    self.types,
                    self.certificates,
                    &self.facts,
                    &goal,
                    None,
                    self.nat_ty,
                ) {
                    self.diags.push(
                        Diagnostic::error("E-CANNOT-PROVE", "无法证明结构体构造上文")
                            .with_span(span),
                    );
                }
            }

            let mut field_contracts: BTreeMap<String, LocalContract> = BTreeMap::new();
            for (field, arg_id) in info.fields.iter().zip(arg_ids.iter()) {
                if let Some(contract) = self.expr_contract(*arg_id) {
                    field_contracts.insert(field.name.clone(), contract);
                }
            }

            let result = self.hir.add_expr(
                ExprKind::Struct {
                    def: info.def,
                    args: arg_ids,
                },
                ty,
                span,
            );
            if !field_contracts.is_empty() {
                self.expr_field_contracts.insert(result, field_contracts);
            }
            self.facts.push(companion.clone());
            for pre in &info.pre {
                let pre = self.substitute_prop_types(pre, &subst);
                let post = subst_prop_with(&pre, &param_map);
                self.facts.push(Prop {
                    kind: PropKind::Implies(Box::new(companion.clone()), Box::new(post)),
                    span,
                });
            }
            for ((field, arg), field_ty) in
                info.fields.iter().zip(args.iter()).zip(field_tys.iter())
            {
                let Some(term) = self.resolve_term(arg) else {
                    continue;
                };
                let field_companion = Prop {
                    kind: PropKind::Companion {
                        name: format!("{callee}.{}", field.name),
                        type_args: resolved_args.clone(),
                        args: vec![term.clone()],
                    },
                    span,
                };
                self.facts.push(field_companion.clone());
                self.facts.push(Prop {
                    kind: PropKind::Implies(
                        Box::new(field_companion),
                        Box::new(Prop {
                            kind: PropKind::TypeOf {
                                term,
                                ty: *field_ty,
                            },
                            span,
                        }),
                    ),
                    span,
                });
            }
            return result;
        }

        if let Some(builtin) = self.builtins.get(callee).cloned() {
            if !type_args.is_empty() {
                self.diags.push(
                    Diagnostic::error("E-ARITY", format!("内建函数 `{callee}` 不接受类型实参"))
                        .with_span(span),
                );
            }
            let mut arg_ids: Vec<ExprId> = args
                .iter()
                .enumerate()
                .map(|(index, arg)| self.expr_expected(arg, builtin.params.get(index).copied()))
                .collect();
            self.coerce_args(&mut arg_ids, &builtin.params, span);
            return self.hir.add_expr(
                ExprKind::Call {
                    callee: Callee::Builtin(callee.to_string()),
                    args: arg_ids,
                },
                builtin.ret,
                span,
            );
        }

        if let Some(ty) = self.locals.get(callee).copied() {
            if let Type::Forall {
                params: bound,
                body,
            } = self.types.get(ty).clone()
            {
                if type_args.is_empty() {
                    let arg_ids: Vec<ExprId> = args.iter().map(|arg| self.expr(arg)).collect();
                    let (call_ty, subst) = match self.types.get(body).clone() {
                        Type::Fun {
                            params: body_params,
                            ..
                        } => {
                            let mut subst: BTreeMap<u32, TypeId> = BTreeMap::new();
                            for (param_ty, arg) in body_params.iter().zip(arg_ids.iter()) {
                                let actual = self.type_of(*arg);
                                unify_pattern(self.types, *param_ty, actual, &mut subst);
                            }
                            if bound.iter().any(|(index, _)| !subst.contains_key(index)) {
                                self.diags.push(
                                    Diagnostic::error(
                                        "E-CANNOT-INFER",
                                        format!("无法推断多态函数值 `{callee}` 的类型实参"),
                                    )
                                    .with_span(span),
                                );
                            }
                            let call_ty = self.substitute(body, &subst);
                            (call_ty, subst)
                        }
                        _ => {
                            self.diags.push(
                                Diagnostic::error(
                                    "E-CANNOT-INFER",
                                    format!("无法从调用推断多态函数值 `{callee}`"),
                                )
                                .with_span(span),
                            );
                            (ty, BTreeMap::new())
                        }
                    };
                    return self.lower_local_apply(callee, call_ty, arg_ids, args, &subst, span);
                }

                if type_args.len() != bound.len() {
                    self.diags.push(
                        Diagnostic::error(
                            "E-ARITY",
                            format!(
                                "`{callee}` 期望 {} 个类型实参，实际 {} 个",
                                bound.len(),
                                type_args.len()
                            ),
                        )
                        .with_span(span),
                    );
                }
                let mut subst: BTreeMap<u32, TypeId> = BTreeMap::new();
                for ((index, _), ast) in bound.iter().zip(type_args.iter()) {
                    let arg = resolve_type_in(
                        self.types,
                        self.type_names,
                        &self.current_module,
                        &self.type_params_map,
                        ast,
                        self.diags,
                    );
                    subst.insert(*index, arg);
                }
                let call_ty = self.substitute(body, &subst);
                let expected_params = match self.types.get(call_ty).clone() {
                    Type::Fun { params, .. } => params,
                    _ => Vec::new(),
                };
                let arg_ids: Vec<ExprId> = args
                    .iter()
                    .enumerate()
                    .map(|(index, arg)| {
                        self.expr_expected(arg, expected_params.get(index).copied())
                    })
                    .collect();
                return self.lower_local_apply(callee, call_ty, arg_ids, args, &subst, span);
            }

            let (fun_ty, _) = unwrap_contract(self.types, ty);
            if let Type::Fun { params, .. } = self.types.get(fun_ty).clone() {
                if !type_args.is_empty() {
                    self.diags.push(
                        Diagnostic::error(
                            "E-ARITY",
                            format!("`{callee}` 不是泛型函数，不接受类型实参"),
                        )
                        .with_span(span),
                    );
                }
                let arg_ids: Vec<ExprId> = args
                    .iter()
                    .enumerate()
                    .map(|(index, arg)| self.expr_expected(arg, params.get(index).copied()))
                    .collect();
                return self.lower_local_apply(callee, ty, arg_ids, args, &BTreeMap::new(), span);
            }
        }

        self.diags.push(
            Diagnostic::error("E-NAME-UNKNOWN", format!("未知函数 `{callee}`")).with_span(span),
        );
        let arg_ids: Vec<ExprId> = args.iter().map(|arg| self.expr(arg)).collect();
        self.hir.add_expr(
            ExprKind::Call {
                callee: Callee::Builtin(callee.to_string()),
                args: arg_ids,
            },
            self.io_null,
            span,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_local_apply(
        &mut self,
        callee: &str,
        ty: TypeId,
        mut arg_ids: Vec<ExprId>,
        args: &[ExprAst],
        subst: &BTreeMap<u32, TypeId>,
        span: subl_ir::Span,
    ) -> ExprId {
        if let Type::Fun { params, ret } = self.types.get(ty).clone() {
            let ret = match self.local_contract(callee) {
                Some(contract) => self.apply_contract(
                    &contract.pre,
                    &contract.post,
                    &contract.param_names,
                    None,
                    args,
                    subst,
                    ret,
                    span,
                    callee,
                ),
                None => ret,
            };
            self.coerce_args(&mut arg_ids, &params, span);
            let callee_name = self
                .local_names
                .get(callee)
                .cloned()
                .unwrap_or_else(|| callee.to_string());
            let func = self.hir.add_expr(ExprKind::Var(callee_name), ty, span);
            self.hir.add_expr(
                ExprKind::Apply {
                    func,
                    args: arg_ids,
                },
                ret,
                span,
            )
        } else {
            let (fun_ty, contract) = unwrap_contract(self.types, ty);
            let Type::Fun { params, ret } = self.types.get(fun_ty).clone() else {
                self.diags
                    .push(Diagnostic::error("E-NOT-CALLABLE", "该值不是函数").with_span(span));
                return self.error_expr(span);
            };
            let ret = match contract.and_then(|id| self.types.contract_def(id).cloned()) {
                Some(def) => {
                    let names: Vec<String> = (1..=params.len())
                        .map(|index| format!("${index}"))
                        .collect();
                    self.apply_contract(
                        &def.pre, &def.post, &names, None, args, subst, ret, span, callee,
                    )
                }
                None => ret,
            };
            self.coerce_args(&mut arg_ids, &params, span);
            let callee_name = self
                .local_names
                .get(callee)
                .cloned()
                .unwrap_or_else(|| callee.to_string());
            let func = self.hir.add_expr(ExprKind::Var(callee_name), ty, span);
            self.hir.add_expr(
                ExprKind::Apply {
                    func,
                    args: arg_ids,
                },
                ret,
                span,
            )
        }
    }

    fn local_contract(&self, name: &str) -> Option<LocalContract> {
        for scope in self.local_contracts.iter().rev() {
            if let Some(contract) = scope.get(name) {
                return Some(contract.clone());
            }
        }
        None
    }

    fn local_companion(&self, name: &str) -> Option<String> {
        for scope in self.local_companions.iter().rev() {
            if let Some(companion) = scope.get(name) {
                return Some(companion.clone());
            }
        }
        None
    }

    fn set_local_companion(&mut self, name: &str, companion: String) {
        if let Some(scope) = self.local_companions.last_mut() {
            scope.insert(name.to_string(), companion);
        }
    }

    fn expr_contract(&self, id: ExprId) -> Option<LocalContract> {
        self.expr_contracts.get(&id).cloned()
    }

    fn copy_contract(&mut self, from: ExprId, to: ExprId) {
        if let Some(contract) = self.expr_contracts.get(&from).cloned() {
            self.expr_contracts.insert(to, contract);
        }
    }

    fn local_field_contract(&self, name: &str, field: &str) -> Option<LocalContract> {
        for scope in self.local_field_contracts.iter().rev() {
            if let Some(fields) = scope.get(name) {
                if let Some(contract) = fields.get(field) {
                    return Some(contract.clone());
                }
            }
        }
        None
    }

    /// Contract attached to a function value referenced by `name`, used when
    /// aliasing a function into a local variable.
    fn value_contract(&mut self, name: &str) -> Option<LocalContract> {
        if let Some(contract) = self.local_contract(name) {
            return Some(contract);
        }
        if self.locals.contains_key(name) {
            return None;
        }
        let sig = self.resolve_sig(name)?;
        if sig.is_root || sig.is_theorem {
            return None;
        }
        let fun_ty = self.types.intern(Type::Fun {
            params: sig.params.clone(),
            ret: sig.ret,
        });
        let binding_ty = if sig.type_params.is_empty() {
            fun_ty
        } else {
            let params = sig
                .type_params
                .iter()
                .enumerate()
                .map(|(index, param)| (index as u32, param.kind))
                .collect();
            self.types.intern(Type::Forall {
                params,
                body: fun_ty,
            })
        };
        Some(LocalContract {
            param_names: sig.param_names,
            pre: sig.pre,
            post: sig.post,
            fun_ty,
            binding_ty,
            ret_ty: sig.ret,
        })
    }

    fn build_substitution(
        &mut self,
        sig: &FunSig,
        type_args: &[TypeAst],
        args: &[ExprId],
        span: subl_ir::Span,
    ) -> BTreeMap<u32, TypeId> {
        let mut subst: BTreeMap<u32, TypeId> = BTreeMap::new();

        if !type_args.is_empty() {
            if type_args.len() != sig.type_params.len() {
                self.diags.push(
                    Diagnostic::error(
                        "E-ARITY",
                        format!(
                            "`{}` 期望 {} 个类型实参，实际 {} 个",
                            sig.id.0,
                            sig.type_params.len(),
                            type_args.len()
                        ),
                    )
                    .with_span(span),
                );
            }
            for (index, ast) in type_args.iter().enumerate() {
                let ty = resolve_type_in(
                    self.types,
                    self.type_names,
                    &self.current_module,
                    &self.type_params_map,
                    ast,
                    self.diags,
                );
                subst.insert(index as u32, ty);
            }
        } else {
            for (param_ty, arg) in sig.params.iter().zip(args.iter()) {
                let actual = self.type_of(*arg);
                unify_pattern(self.types, *param_ty, actual, &mut subst);
            }
        }

        for index in 0..sig.type_params.len() {
            if !subst.contains_key(&(index as u32)) {
                self.diags.push(
                    Diagnostic::error(
                        "E-CANNOT-INFER",
                        format!("无法推断类型参数 `{}`", sig.type_params[index].name),
                    )
                    .with_span(span),
                );
            }
        }

        subst
    }

    fn expected_constrains(&self, expected: TypeId) -> bool {
        !matches!(self.types.get(expected), Type::Prim(Prim::Any))
    }

    fn lambda_expected_ok(&self, ty: TypeId, subst: &BTreeMap<u32, TypeId>) -> bool {
        match self.types.get(ty).clone() {
            Type::Fun { params, .. } => params
                .iter()
                .all(|param| !contains_unbound_param(self.types, *param, subst)),
            Type::Contract { base, .. } => self.lambda_expected_ok(base, subst),
            Type::Param(_) => false,
            _ => !contains_unbound_param(self.types, ty, subst),
        }
    }

    fn default_missing_type_params(
        &mut self,
        sig: &FunSig,
        subst: &mut BTreeMap<u32, TypeId>,
        span: subl_ir::Span,
    ) {
        for (index, param) in sig.type_params.iter().enumerate() {
            let index = index as u32;
            if subst.contains_key(&index) {
                continue;
            }
            let mut visiting = BTreeSet::new();
            let mut variance = Variance::Neutral;
            for param_ty in &sig.params {
                let occurrence = variance_of_type(self.types, *param_ty, index, &mut visiting);
                variance = combine_variance(variance, invert_variance(occurrence));
            }
            let return_variance = variance_of_type(self.types, sig.ret, index, &mut visiting);
            variance = combine_variance(variance, return_variance);

            let default = match variance {
                Variance::Contravariant => self.types.prim(Prim::Any),
                Variance::Covariant | Variance::Neutral => self.types.prim(Prim::Nothing),
                Variance::Invariant => {
                    self.diags.push(
                        Diagnostic::error(
                            "E-CANNOT-INFER",
                            format!("无法推断类型参数 `{}`", param.name),
                        )
                        .with_span(span),
                    );
                    self.types.prim(Prim::Any)
                }
            };
            subst.insert(index, default);
        }
    }

    fn instantiate_forall_args(
        &mut self,
        params: &[TypeId],
        arg_ids: &mut [ExprId],
        subst: &mut BTreeMap<u32, TypeId>,
        span: subl_ir::Span,
    ) {
        for (index, param_ty) in params.iter().enumerate() {
            let Some(arg) = arg_ids.get(index).copied() else {
                break;
            };
            let actual = self.type_of(arg);
            let Type::Forall {
                params: bound,
                body,
            } = self.types.get(actual).clone()
            else {
                continue;
            };
            let expected = self.substitute(*param_ty, subst);
            if let Some(instantiated) =
                self.instantiate_forall_expected(&bound, body, expected, subst)
            {
                let value = arg_ids[index];
                let expr = self
                    .hir
                    .add_expr(ExprKind::Inst { value }, instantiated, span);
                self.copy_contract(value, expr);
                arg_ids[index] = expr;
                unify_pattern(self.types, *param_ty, instantiated, subst);
            }
        }
    }

    fn instantiate_forall_expected(
        &mut self,
        params: &[(u32, Kind)],
        body: TypeId,
        expected: TypeId,
        outer: &mut BTreeMap<u32, TypeId>,
    ) -> Option<TypeId> {
        let forall_params: BTreeSet<u32> = params.iter().map(|(index, _)| *index).collect();
        let mut inner: BTreeMap<u32, TypeId> = BTreeMap::new();
        let mut trial_outer = outer.clone();
        if !match_forall_value(
            self.types,
            body,
            expected,
            &forall_params,
            &mut inner,
            &mut trial_outer,
        ) {
            return None;
        }
        if params.iter().any(|(index, _)| !inner.contains_key(index)) {
            return None;
        }
        for value in trial_outer.values_mut() {
            *value = self.substitute(*value, &inner);
        }
        *outer = trial_outer;
        Some(self.substitute(body, &inner))
    }

    fn substitute(&mut self, ty: TypeId, subst: &BTreeMap<u32, TypeId>) -> TypeId {
        match self.types.get(ty).clone() {
            Type::Param(index) => subst.get(&index).copied().unwrap_or(ty),
            Type::Io(inner) => {
                let inner = self.substitute(inner, subst);
                self.types.io(inner)
            }
            Type::Named { def, args } => {
                let args = args
                    .into_iter()
                    .map(|arg| self.substitute(arg, subst))
                    .collect();
                self.types.intern(Type::Named { def, args })
            }
            Type::Fun { params, ret } => {
                let params = params
                    .into_iter()
                    .map(|param| self.substitute(param, subst))
                    .collect();
                let ret = self.substitute(ret, subst);
                self.types.intern(Type::Fun { params, ret })
            }
            Type::Contract { base, contract } => {
                let base = self.substitute(base, subst);
                let pre = self
                    .types
                    .contract_def(contract)
                    .map(|def| def.pre.clone())
                    .unwrap_or_default();
                let post = self
                    .types
                    .contract_def(contract)
                    .map(|def| def.post.clone())
                    .unwrap_or_default();
                let pre = pre
                    .iter()
                    .map(|prop| self.substitute_prop_types(prop, subst))
                    .collect();
                let post = post
                    .iter()
                    .map(|prop| self.substitute_prop_types(prop, subst))
                    .collect();
                let contract = self.types.intern_contract(pre, post);
                self.types.intern(Type::Contract { base, contract })
            }
            Type::App { func, args } => {
                let func = self.substitute(func, subst);
                let args: Vec<TypeId> = args
                    .into_iter()
                    .map(|arg| self.substitute(arg, subst))
                    .collect();
                if let Type::Named {
                    def,
                    args: existing,
                } = self.types.get(func).clone()
                {
                    if existing.is_empty() {
                        return self.types.intern(Type::Named { def, args });
                    }
                }
                self.types.intern(Type::App { func, args })
            }
            Type::Forall { params, body } => {
                let mut inner = subst.clone();
                for (index, _) in &params {
                    inner.remove(index);
                }
                let body = self.substitute(body, &inner);
                self.types.intern(Type::Forall { params, body })
            }
            Type::Union(members) => {
                let members = members
                    .into_iter()
                    .map(|member| self.substitute(member, subst))
                    .collect();
                normalize_union(self.types, members)
            }
            Type::Tuple(items) => {
                let items = items
                    .into_iter()
                    .map(|item| self.substitute(item, subst))
                    .collect();
                self.types.intern(Type::Tuple(items))
            }
            Type::Prim(_) | Type::Dict(_) => ty,
        }
    }

    fn validate_root_constraints(
        &mut self,
        sig: &FunSig,
        subst: &BTreeMap<u32, TypeId>,
        span: subl_ir::Span,
    ) {
        let mut probe = subst.clone();
        for dict in &sig.dict_params {
            let _ = self.build_dict_arg(dict, &mut probe, sig.type_params.len(), None, span);
        }
    }

    fn build_dict_arg(
        &mut self,
        dict: &DictParamInfo,
        subst: &mut BTreeMap<u32, TypeId>,
        type_param_count: usize,
        trait_value: Option<ExprId>,
        span: subl_ir::Span,
    ) -> ExprId {
        let Some(concrete) = subst.get(&dict.type_param).copied() else {
            self.diags.push(
                Diagnostic::error("E-CANNOT-INFER", "无法推断受约束的类型参数").with_span(span),
            );
            return self.error_expr(span);
        };

        let dict_ty = self.types.intern(Type::Dict(dict.trait_id));
        let Some(trait_def) = self.types.trait_def(dict.trait_id).cloned() else {
            return self.error_expr(span);
        };

        let mut trait_args: BTreeMap<u32, TypeId> = dict
            .trait_args
            .iter()
            .map(|(index, ty)| (*index, self.substitute(*ty, subst)))
            .collect();

        if let Some(value) = trait_value {
            if let Some(trait_id) = self.types.trait_of_type(concrete).map(|def| def.id) {
                if trait_is_subtrait(self.types, trait_id, dict.trait_id) {
                    return self
                        .hir
                        .add_expr(ExprKind::TraitDict { value }, dict_ty, span);
                }
            }
        }

        if let Type::Param(index) = self.types.get(concrete).clone() {
            if let Some(constraint) = self.type_constraints.get(&index).cloned() {
                if constraint.trait_id == dict.trait_id
                    || trait_is_subtrait(self.types, constraint.trait_id, dict.trait_id)
                {
                    if constraint.trait_id != dict.trait_id {
                        return self.hir.add_expr(
                            ExprKind::Var(constraint.dict_name),
                            dict_ty,
                            span,
                        );
                    }
                    // Open arguments like `Container[T]` are inferred from the
                    // caller's constraint on the same type parameter.
                    for (param_index, desired_expr) in &dict.trait_args {
                        if let Some(available_expr) = constraint.trait_args.get(param_index) {
                            let desired = self.substitute(*desired_expr, subst);
                            let available = self.substitute(*available_expr, subst);
                            unify_pattern(self.types, desired, available, subst);
                        }
                    }
                    trait_args = dict
                        .trait_args
                        .iter()
                        .map(|(index, ty)| (*index, self.substitute(*ty, subst)))
                        .collect();
                    let available: BTreeMap<u32, TypeId> = constraint
                        .trait_args
                        .iter()
                        .map(|(index, ty)| (*index, self.substitute(*ty, subst)))
                        .collect();
                    let same = trait_args.len() == available.len()
                        && trait_args.iter().all(|(index, required)| {
                            available.get(index).is_some_and(|available| {
                                is_subtype(self.types, *required, *available)
                                    && is_subtype(self.types, *available, *required)
                            })
                        });
                    if same {
                        return self.hir.add_expr(
                            ExprKind::Var(constraint.dict_name),
                            dict_ty,
                            span,
                        );
                    }
                    self.diags.push(
                        Diagnostic::error(
                            "E-TRAIT-NOT-SATISFIED",
                            "类型参数的 trait 约束类型实参不匹配",
                        )
                        .with_span(span),
                    );
                    return self.error_expr(span);
                }
            }
            self.diags.push(
                Diagnostic::error("E-TRAIT-NOT-SATISFIED", "类型参数缺少所需的 trait 约束")
                    .with_span(span),
            );
            return self.error_expr(span);
        }

        // For a concrete type, infer open trait arguments from the witness
        // member signatures (for example `Container[T].get(): T`).
        let mut members = Vec::new();
        self.collect_trait_members(&trait_def, &trait_args, &mut members);
        for member in &members {
            let found = match self.lookup_extension(concrete, &member.name, span) {
                LookupResult::Missing => self.lookup_extension_head(concrete, &member.name, span),
                other => other,
            };
            let LookupResult::Found(ext_def) = found else {
                continue;
            };
            let Some(ext) = self.find_extension(ext_def).cloned() else {
                continue;
            };
            let mut ext_subst: BTreeMap<u32, TypeId> = BTreeMap::new();
            unify_pattern(self.types, ext.receiver, concrete, &mut ext_subst);
            let mut infer: BTreeMap<u32, TypeId> = BTreeMap::new();
            for (member_ty, ext_ty) in member.params.iter().zip(ext.params.iter()) {
                let ext_ty = self.substitute(*ext_ty, &ext_subst);
                unify_pattern(self.types, *member_ty, ext_ty, &mut infer);
            }
            let ext_ret = self.substitute(ext.ret, &ext_subst);
            unify_pattern(self.types, member.ret, ext_ret, &mut infer);
            for (trait_index, inferred) in infer {
                if trait_index as usize >= trait_def.type_params.len() {
                    continue;
                }
                let Some(desired_expr) = dict.trait_args.get(&trait_index) else {
                    continue;
                };
                let desired = self.substitute(*desired_expr, subst);
                if let Type::Param(callee_index) = self.types.get(desired).clone() {
                    if (callee_index as usize) < type_param_count
                        && !subst.contains_key(&callee_index)
                    {
                        subst.insert(callee_index, inferred);
                    }
                }
            }
        }
        trait_args = dict
            .trait_args
            .iter()
            .map(|(index, ty)| (*index, self.substitute(*ty, subst)))
            .collect();

        match self.trait_extensions(concrete, &trait_def, &trait_args, span) {
            Some(extensions) => self.hir.add_expr(
                ExprKind::DictLit {
                    trait_def: dict.trait_id,
                    extensions,
                },
                dict_ty,
                span,
            ),
            None => {
                self.diags.push(
                    Diagnostic::error(
                        "E-TRAIT-NOT-SATISFIED",
                        format!("当前作用域内类型不满足 trait `{}`", trait_def.name),
                    )
                    .with_span(span),
                );
                self.error_expr(span)
            }
        }
    }

    fn intern_prop(&mut self, prop: Prop) -> PropId {
        let id = PropId(self.props.len() as u32);
        self.props.push(prop);
        id
    }

    fn fresh_local_name(&mut self, source: &str) -> String {
        self.local_counter += 1;
        format!("{source}#{}", self.local_counter)
    }

    fn resolve_term(&self, ast: &ExprAst) -> Option<Term> {
        let names = TermNames {
            module: &self.current_module,
            sigs: self.sigs,
            structs: self.structs,
            locals: Some(&self.locals),
        };
        let term = term_of_ast_with(ast, Some(&names))?;
        Some(Self::rename_term_with(&term, &self.local_names))
    }

    fn bool_prop(&self, ast: &ExprAst) -> Prop {
        let names = TermNames {
            module: &self.current_module,
            sigs: self.sigs,
            structs: self.structs,
            locals: Some(&self.locals),
        };
        let prop = Self::prop_of_bool_ast(ast, Some(&names));
        Self::rename_prop_with(&prop, &self.local_names)
    }

    fn prop_from_ast(&mut self, ast: &PropAst, span: subl_ir::Span) -> Prop {
        // Calls written *inside* a proposition do not go through the expression
        // lowering, so their contracts would never become facts. Lower them once
        // here: that registers lambda companions and installs
        // `companion → post[$ := call]`, which is what makes
        // `∀c. c ∈ xs.filter { … } → …` reachable.
        self.install_prop_call_facts(ast);
        let names = TermNames {
            module: &self.current_module,
            sigs: self.sigs,
            structs: self.structs,
            locals: Some(&self.locals),
        };
        let prop = prop_of_ast(
            ast,
            span,
            self.types,
            self.type_names,
            &self.current_module,
            &self.type_params_map,
            self.diags,
            Some(&names),
        )
        .unwrap_or(Prop {
            kind: PropKind::True,
            span,
        });
        Self::rename_prop_with(&prop, &self.local_names)
    }

    /// Install contract facts (and lambda companions) for every call that
    /// appears inside a proposition. Prop positions build terms directly, so
    /// without this pass the call's postcondition never enters the context.
    fn install_prop_call_facts(&mut self, ast: &PropAst) {
        match ast {
            PropAst::Rel { lhs, rhs, .. } => {
                self.install_prop_expr_calls(lhs);
                self.install_prop_expr_calls(rhs);
            }
            PropAst::In { elem, set } => {
                self.install_prop_expr_calls(elem);
                self.install_prop_expr_calls(set);
            }
            PropAst::Custom { args, .. } => {
                for arg in args {
                    self.install_prop_expr_calls(arg);
                }
            }
            PropAst::And(lhs, rhs)
            | PropAst::Or(lhs, rhs)
            | PropAst::Implies(lhs, rhs)
            | PropAst::Iff(lhs, rhs) => {
                self.install_prop_call_facts(lhs);
                self.install_prop_call_facts(rhs);
            }
            PropAst::Not(inner) => self.install_prop_call_facts(inner),
            // Do not descend into quantifier bodies: the bound variable is not a
            // local, so lowering a call there as an expression would report an
            // unbound name (e.g. `axiom (∀ x. … f(x) …)` restatements).
            PropAst::Forall { .. }
            | PropAst::Exists { .. }
            | PropAst::ExistsUnique { .. }
            | PropAst::ForallProp { .. }
            | PropAst::ExistsProp { .. } => {}
            PropAst::TypeOf { expr, .. } | PropAst::HasCode { expr, .. } => {
                self.install_prop_expr_calls(expr)
            }
            PropAst::Atom(_) | PropAst::True | PropAst::False => {}
        }
    }

    fn install_prop_expr_calls(&mut self, expr: &ExprAst) {
        // `$`/`self` only make sense in a contract; those props are restatements
        // (e.g. `axiom (… $ …)` inside a method body) and must not be re-lowered
        // as ordinary expressions.
        if expr_uses_self(expr) {
            return;
        }
        match &expr.kind {
            ExprKindAst::Call { args, .. } => {
                for arg in args {
                    self.install_prop_expr_calls(arg);
                }
                // Lowering the call registers its contract facts.
                let _ = self.expr(expr);
            }
            ExprKindAst::MethodCall { receiver, args, .. } => {
                self.install_prop_expr_calls(receiver);
                for arg in args {
                    self.install_prop_expr_calls(arg);
                }
                let _ = self.expr(expr);
            }
            ExprKindAst::BinOp { lhs, rhs, .. } => {
                self.install_prop_expr_calls(lhs);
                self.install_prop_expr_calls(rhs);
            }
            ExprKindAst::Field { receiver, .. } => self.install_prop_expr_calls(receiver),
            ExprKindAst::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.install_prop_expr_calls(cond);
                self.install_prop_expr_calls(then_branch);
                if let Some(branch) = else_branch {
                    self.install_prop_expr_calls(branch);
                }
            }
            ExprKindAst::Lambda { body, .. } => {
                let body = lambda_body_ast(body);
                self.install_prop_expr_calls(body);
            }
            _ => {}
        }
    }

    /// Lowers an existential witness statement. The body is checked after
    /// substituting the explicit witnesses, then the existential proposition
    /// is returned for the caller to add to the proof context.
    fn witness_prop(
        &mut self,
        bindings: &[(String, ExprAst)],
        body: &PropAst,
        span: subl_ir::Span,
    ) -> Option<Prop> {
        let mut map = BTreeMap::new();
        // Bind the witness names while parsing the body so calls like
        // `p(x) = True` inside it resolve `x` as a local.
        let mut saved: Vec<(String, Option<TypeId>)> = Vec::new();
        for (name, value) in bindings {
            let Some(term) = self.resolve_term(value) else {
                self.diags.push(
                    Diagnostic::error("E-CANNOT-PROVE", "存在见证值不是可证明的项").with_span(span),
                );
                self.restore_witness_locals(saved);
                return None;
            };
            let value_id = self.expr(value);
            let value_ty = self.type_of(value_id);
            saved.push((name.clone(), self.locals.insert(name.clone(), value_ty)));
            map.insert(name.clone(), term);
        }
        let body_prop = self.prop_from_ast(body, span);
        self.restore_witness_locals(saved);
        let body_prop = self.desugar_angle_custom(&body_prop);
        let instance = subst_prop_with(&body_prop, &map);
        if !verify_goal(
            self.types,
            self.certificates,
            &self.facts,
            &instance,
            None,
            self.nat_ty,
        ) {
            if std::env::var_os("SUBL_WITNESS_TRACE").is_some() {
                eprintln!("[witness] instance={instance:?}");
                for fact in &self.facts {
                    eprintln!("[witness] fact={fact:?}");
                }
            }
            self.diags
                .push(Diagnostic::error("E-CANNOT-PROVE", "存在见证不满足命题").with_span(span));
            return None;
        }
        let any = self.types.prim(Prim::Any);
        let mut prop = body_prop;
        for (name, _) in bindings.iter().rev() {
            prop = Prop {
                kind: PropKind::Exists {
                    name: name.clone(),
                    ty: any,
                    body: Box::new(prop),
                },
                span,
            };
        }
        Some(prop)
    }

    fn restore_witness_locals(&mut self, saved: Vec<(String, Option<TypeId>)>) {
        for (name, previous) in saved.into_iter().rev() {
            match previous {
                Some(ty) => {
                    self.locals.insert(name, ty);
                }
                None => {
                    self.locals.remove(&name);
                }
            }
        }
    }

    fn find_theorem(&self, form: &Prop) -> Option<(TheoremInfo, BTreeMap<String, String>)> {
        for theorem in self.theorems {
            if !self.proven_theorems.contains(&theorem.name) {
                continue;
            }
            let mut renaming = BTreeMap::new();
            Self::collect_binder_renaming(&theorem.form, form, &mut renaming);
            if Self::prop_alpha_eq(&theorem.form, form) {
                return Some((theorem.clone(), renaming));
            }
        }
        None
    }

    fn collect_binder_renaming(left: &Prop, right: &Prop, renaming: &mut BTreeMap<String, String>) {
        match (&left.kind, &right.kind) {
            (
                PropKind::Forall {
                    name: left_name,
                    body: left_body,
                    ..
                },
                PropKind::Forall {
                    name: right_name,
                    body: right_body,
                    ..
                },
            )
            | (
                PropKind::Exists {
                    name: left_name,
                    body: left_body,
                    ..
                },
                PropKind::Exists {
                    name: right_name,
                    body: right_body,
                    ..
                },
            )
            | (
                PropKind::ForallProp {
                    name: left_name,
                    body: left_body,
                },
                PropKind::ForallProp {
                    name: right_name,
                    body: right_body,
                },
            )
            | (
                PropKind::ExistsProp {
                    name: left_name,
                    body: left_body,
                },
                PropKind::ExistsProp {
                    name: right_name,
                    body: right_body,
                },
            ) => {
                renaming.insert(left_name.clone(), right_name.clone());
                Self::collect_binder_renaming(left_body, right_body, renaming);
            }
            (PropKind::And(left_a, left_b), PropKind::And(right_a, right_b))
            | (PropKind::Or(left_a, left_b), PropKind::Or(right_a, right_b))
            | (PropKind::Implies(left_a, left_b), PropKind::Implies(right_a, right_b))
            | (PropKind::Iff(left_a, left_b), PropKind::Iff(right_a, right_b)) => {
                Self::collect_binder_renaming(left_a, right_a, renaming);
                Self::collect_binder_renaming(left_b, right_b, renaming);
            }
            (PropKind::Not(left), PropKind::Not(right)) => {
                Self::collect_binder_renaming(left, right, renaming);
            }
            _ => {}
        }
    }

    fn rename_prop_with(prop: &Prop, renaming: &BTreeMap<String, String>) -> Prop {
        let kind = match &prop.kind {
            PropKind::Atom(name) => {
                PropKind::Atom(renaming.get(name).cloned().unwrap_or_else(|| name.clone()))
            }
            PropKind::True => PropKind::True,
            PropKind::False => PropKind::False,
            PropKind::Rel { op, lhs, rhs } => PropKind::Rel {
                op: *op,
                lhs: Self::rename_term_with(lhs, renaming),
                rhs: Self::rename_term_with(rhs, renaming),
            },
            PropKind::TypeOf { term, ty } => PropKind::TypeOf {
                term: Self::rename_term_with(term, renaming),
                ty: *ty,
            },
            PropKind::And(lhs, rhs) => PropKind::And(
                Box::new(Self::rename_prop_with(lhs, renaming)),
                Box::new(Self::rename_prop_with(rhs, renaming)),
            ),
            PropKind::Or(lhs, rhs) => PropKind::Or(
                Box::new(Self::rename_prop_with(lhs, renaming)),
                Box::new(Self::rename_prop_with(rhs, renaming)),
            ),
            PropKind::Implies(lhs, rhs) => PropKind::Implies(
                Box::new(Self::rename_prop_with(lhs, renaming)),
                Box::new(Self::rename_prop_with(rhs, renaming)),
            ),
            PropKind::Iff(lhs, rhs) => PropKind::Iff(
                Box::new(Self::rename_prop_with(lhs, renaming)),
                Box::new(Self::rename_prop_with(rhs, renaming)),
            ),
            PropKind::Not(inner) => {
                PropKind::Not(Box::new(Self::rename_prop_with(inner, renaming)))
            }
            PropKind::Companion {
                name,
                type_args,
                args,
            } => PropKind::Companion {
                name: name.clone(),
                type_args: type_args.clone(),
                args: args
                    .iter()
                    .map(|arg| Self::rename_term_with(arg, renaming))
                    .collect(),
            },
            PropKind::Custom { name, args } => PropKind::Custom {
                name: name.clone(),
                args: args
                    .iter()
                    .map(|arg| Self::rename_term_with(arg, renaming))
                    .collect(),
            },
            PropKind::Forall { name, ty, body } => {
                let mut inner = renaming.clone();
                inner.remove(name);
                PropKind::Forall {
                    name: name.clone(),
                    ty: *ty,
                    body: Box::new(Self::rename_prop_with(body, &inner)),
                }
            }
            PropKind::Exists { name, ty, body } => {
                let mut inner = renaming.clone();
                inner.remove(name);
                PropKind::Exists {
                    name: name.clone(),
                    ty: *ty,
                    body: Box::new(Self::rename_prop_with(body, &inner)),
                }
            }
            PropKind::ForallProp { name, body } => {
                let mut inner = renaming.clone();
                inner.remove(name);
                PropKind::ForallProp {
                    name: name.clone(),
                    body: Box::new(Self::rename_prop_with(body, &inner)),
                }
            }
            PropKind::ExistsProp { name, body } => {
                let mut inner = renaming.clone();
                inner.remove(name);
                PropKind::ExistsProp {
                    name: name.clone(),
                    body: Box::new(Self::rename_prop_with(body, &inner)),
                }
            }
        };
        Prop {
            kind,
            span: prop.span,
        }
    }

    fn rename_term_with(term: &Term, renaming: &BTreeMap<String, String>) -> Term {
        match term {
            Term::Var(name) => {
                Term::Var(renaming.get(name).cloned().unwrap_or_else(|| name.clone()))
            }
            Term::Nat(_)
            | Term::Rat(_, _)
            | Term::Str(_)
            | Term::Bool(_)
            | Term::Null
            | Term::SelfValue => term.clone(),
            Term::Add(lhs, rhs) => Term::Add(
                Box::new(Self::rename_term_with(lhs, renaming)),
                Box::new(Self::rename_term_with(rhs, renaming)),
            ),
            Term::Sub(lhs, rhs) => Term::Sub(
                Box::new(Self::rename_term_with(lhs, renaming)),
                Box::new(Self::rename_term_with(rhs, renaming)),
            ),
            Term::Mul(lhs, rhs) => Term::Mul(
                Box::new(Self::rename_term_with(lhs, renaming)),
                Box::new(Self::rename_term_with(rhs, renaming)),
            ),
            Term::Div(lhs, rhs) => Term::Div(
                Box::new(Self::rename_term_with(lhs, renaming)),
                Box::new(Self::rename_term_with(rhs, renaming)),
            ),
            Term::App { func, args } => Term::App {
                func: Box::new(Self::rename_term_with(func, renaming)),
                args: args
                    .iter()
                    .map(|arg| Self::rename_term_with(arg, renaming))
                    .collect(),
            },
            Term::Field { receiver, name } => Term::Field {
                receiver: Box::new(Self::rename_term_with(receiver, renaming)),
                name: name.clone(),
            },
            Term::If {
                cond,
                then_branch,
                else_branch,
            } => Term::If {
                cond: Box::new(Self::rename_term_with(cond, renaming)),
                then_branch: Box::new(Self::rename_term_with(then_branch, renaming)),
                else_branch: Box::new(Self::rename_term_with(else_branch, renaming)),
            },
            Term::Lambda { params, body } => {
                let mut inner = renaming.clone();
                for param in params {
                    inner.remove(param);
                }
                Term::Lambda {
                    params: params.clone(),
                    body: Box::new(Self::rename_term_with(body, &inner)),
                }
            }
            Term::Cmp { op, lhs, rhs } => Term::Cmp {
                op: *op,
                lhs: Box::new(Self::rename_term_with(lhs, renaming)),
                rhs: Box::new(Self::rename_term_with(rhs, renaming)),
            },
            Term::Match { scrutinee, arms } => Term::Match {
                scrutinee: Box::new(Self::rename_term_with(scrutinee, renaming)),
                arms: arms
                    .iter()
                    .map(|arm| {
                        let mut inner = renaming.clone();
                        for binding in term_pattern_bindings(&arm.pattern) {
                            inner.remove(&binding);
                        }
                        MatchArm {
                            pattern: arm.pattern.clone(),
                            guard: arm
                                .guard
                                .as_ref()
                                .map(|guard| Self::rename_term_with(guard, &inner)),
                            body: Self::rename_term_with(&arm.body, &inner),
                        }
                    })
                    .collect(),
            },
        }
    }

    fn prop_alpha_eq(left: &Prop, right: &Prop) -> bool {
        Self::prop_alpha_eq_bound(left, right, &mut BTreeMap::new())
    }

    fn prop_alpha_eq_bound(
        left: &Prop,
        right: &Prop,
        bound: &mut BTreeMap<String, String>,
    ) -> bool {
        match (&left.kind, &right.kind) {
            (PropKind::Atom(a), PropKind::Atom(b)) => {
                bound.get(a).map_or(a == b, |renamed| renamed == b)
            }
            (PropKind::True, PropKind::True) | (PropKind::False, PropKind::False) => true,
            (
                PropKind::Rel {
                    op: left_op,
                    lhs: left_lhs,
                    rhs: left_rhs,
                },
                PropKind::Rel {
                    op: right_op,
                    lhs: right_lhs,
                    rhs: right_rhs,
                },
            ) => {
                left_op == right_op
                    && Self::term_alpha_eq(left_lhs, right_lhs, bound)
                    && Self::term_alpha_eq(left_rhs, right_rhs, bound)
            }
            (
                PropKind::TypeOf {
                    term: left_term,
                    ty: left_ty,
                },
                PropKind::TypeOf {
                    term: right_term,
                    ty: right_ty,
                },
            ) => left_ty == right_ty && Self::term_alpha_eq(left_term, right_term, bound),
            (PropKind::And(left_a, left_b), PropKind::And(right_a, right_b))
            | (PropKind::Or(left_a, left_b), PropKind::Or(right_a, right_b)) => {
                Self::prop_alpha_eq_bound(left_a, right_a, bound)
                    && Self::prop_alpha_eq_bound(left_b, right_b, bound)
            }
            (PropKind::Implies(left_a, left_b), PropKind::Implies(right_a, right_b))
            | (PropKind::Iff(left_a, left_b), PropKind::Iff(right_a, right_b)) => {
                Self::prop_alpha_eq_bound(left_a, right_a, bound)
                    && Self::prop_alpha_eq_bound(left_b, right_b, bound)
            }
            (PropKind::Not(left), PropKind::Not(right)) => {
                Self::prop_alpha_eq_bound(left, right, bound)
            }
            (
                PropKind::Forall {
                    name: left_name,
                    ty: left_ty,
                    body: left_body,
                },
                PropKind::Forall {
                    name: right_name,
                    ty: right_ty,
                    body: right_body,
                },
            )
            | (
                PropKind::Exists {
                    name: left_name,
                    ty: left_ty,
                    body: left_body,
                },
                PropKind::Exists {
                    name: right_name,
                    ty: right_ty,
                    body: right_body,
                },
            ) => {
                if left_ty != right_ty {
                    return false;
                }
                bound.insert(left_name.clone(), right_name.clone());
                let equal = Self::prop_alpha_eq_bound(left_body, right_body, bound);
                bound.remove(left_name);
                equal
            }
            (
                PropKind::ForallProp {
                    name: left_name,
                    body: left_body,
                },
                PropKind::ForallProp {
                    name: right_name,
                    body: right_body,
                },
            )
            | (
                PropKind::ExistsProp {
                    name: left_name,
                    body: left_body,
                },
                PropKind::ExistsProp {
                    name: right_name,
                    body: right_body,
                },
            ) => {
                bound.insert(left_name.clone(), right_name.clone());
                let equal = Self::prop_alpha_eq_bound(left_body, right_body, bound);
                bound.remove(left_name);
                equal
            }
            (
                PropKind::Companion {
                    name: left_name,
                    type_args: left_types,
                    args: left_args,
                },
                PropKind::Companion {
                    name: right_name,
                    type_args: right_types,
                    args: right_args,
                },
            ) => {
                left_name == right_name
                    && left_types == right_types
                    && left_args.len() == right_args.len()
                    && left_args
                        .iter()
                        .zip(right_args.iter())
                        .all(|(left, right)| Self::term_alpha_eq(left, right, bound))
            }
            (
                PropKind::Custom {
                    name: left_name,
                    args: left_args,
                },
                PropKind::Custom {
                    name: right_name,
                    args: right_args,
                },
            ) => {
                left_name == right_name
                    && left_args.len() == right_args.len()
                    && left_args
                        .iter()
                        .zip(right_args.iter())
                        .all(|(left, right)| Self::term_alpha_eq(left, right, bound))
            }
            _ => false,
        }
    }

    fn term_alpha_eq(left: &Term, right: &Term, bound: &BTreeMap<String, String>) -> bool {
        match (left, right) {
            (Term::Var(left), Term::Var(right)) => bound
                .get(left)
                .map_or(left == right, |renamed| renamed == right),
            (Term::Nat(left), Term::Nat(right)) => left == right,
            (Term::Str(left), Term::Str(right)) => left == right,
            (Term::Bool(left), Term::Bool(right)) => left == right,
            (Term::Rat(left_n, left_d), Term::Rat(right_n, right_d)) => {
                left_n == right_n && left_d == right_d
            }
            (Term::SelfValue, Term::SelfValue) => true,
            (Term::Null, Term::Null) => true,
            (Term::Add(left_a, left_b), Term::Add(right_a, right_b))
            | (Term::Sub(left_a, left_b), Term::Sub(right_a, right_b))
            | (Term::Mul(left_a, left_b), Term::Mul(right_a, right_b))
            | (Term::Div(left_a, left_b), Term::Div(right_a, right_b)) => {
                Self::term_alpha_eq(left_a, right_a, bound)
                    && Self::term_alpha_eq(left_b, right_b, bound)
            }
            (
                Term::App {
                    func: left_func,
                    args: left_args,
                },
                Term::App {
                    func: right_func,
                    args: right_args,
                },
            ) => {
                Self::term_alpha_eq(left_func, right_func, bound)
                    && left_args.len() == right_args.len()
                    && left_args
                        .iter()
                        .zip(right_args.iter())
                        .all(|(left, right)| Self::term_alpha_eq(left, right, bound))
            }
            (
                Term::Field {
                    receiver: left_receiver,
                    name: left_name,
                },
                Term::Field {
                    receiver: right_receiver,
                    name: right_name,
                },
            ) => {
                left_name == right_name && Self::term_alpha_eq(left_receiver, right_receiver, bound)
            }
            (
                Term::If {
                    cond: left_cond,
                    then_branch: left_then,
                    else_branch: left_else,
                },
                Term::If {
                    cond: right_cond,
                    then_branch: right_then,
                    else_branch: right_else,
                },
            ) => {
                Self::term_alpha_eq(left_cond, right_cond, bound)
                    && Self::term_alpha_eq(left_then, right_then, bound)
                    && Self::term_alpha_eq(left_else, right_else, bound)
            }
            (
                Term::Lambda {
                    params: left_params,
                    body: left_body,
                },
                Term::Lambda {
                    params: right_params,
                    body: right_body,
                },
            ) if left_params.len() == right_params.len() => {
                let mut inner = bound.clone();
                for (left, right) in left_params.iter().zip(right_params.iter()) {
                    inner.insert(left.clone(), right.clone());
                }
                Self::term_alpha_eq(left_body, right_body, &inner)
            }
            (
                Term::Cmp {
                    op: left_op,
                    lhs: left_lhs,
                    rhs: left_rhs,
                },
                Term::Cmp {
                    op: right_op,
                    lhs: right_lhs,
                    rhs: right_rhs,
                },
            ) => {
                left_op == right_op
                    && Self::term_alpha_eq(left_lhs, right_lhs, bound)
                    && Self::term_alpha_eq(left_rhs, right_rhs, bound)
            }
            (
                Term::Match {
                    scrutinee: left_scrutinee,
                    arms: left_arms,
                },
                Term::Match {
                    scrutinee: right_scrutinee,
                    arms: right_arms,
                },
            ) => {
                Self::term_alpha_eq(left_scrutinee, right_scrutinee, bound)
                    && left_arms.len() == right_arms.len()
                    && left_arms
                        .iter()
                        .zip(right_arms.iter())
                        .all(|(left, right)| {
                            let mut inner = bound.clone();
                            if !alpha_match_pattern(&left.pattern, &right.pattern, &mut inner) {
                                return false;
                            }
                            let guard_eq = match (&left.guard, &right.guard) {
                                (None, None) => true,
                                (Some(left_guard), Some(right_guard)) => {
                                    Self::term_alpha_eq(left_guard, right_guard, &inner)
                                }
                                _ => false,
                            };
                            guard_eq && Self::term_alpha_eq(&left.body, &right.body, &inner)
                        })
            }
            _ => false,
        }
    }

    fn prop_eq_ignore_span(left: &Prop, right: &Prop) -> bool {
        match (&left.kind, &right.kind) {
            (PropKind::Atom(a), PropKind::Atom(b)) => a == b,
            (PropKind::True, PropKind::True) | (PropKind::False, PropKind::False) => true,
            (
                PropKind::Rel {
                    op: left_op,
                    lhs: left_lhs,
                    rhs: left_rhs,
                },
                PropKind::Rel {
                    op: right_op,
                    lhs: right_lhs,
                    rhs: right_rhs,
                },
            ) => left_op == right_op && left_lhs == right_lhs && left_rhs == right_rhs,
            (
                PropKind::TypeOf {
                    term: left_term,
                    ty: left_ty,
                },
                PropKind::TypeOf {
                    term: right_term,
                    ty: right_ty,
                },
            ) => left_term == right_term && left_ty == right_ty,
            (PropKind::And(left_a, left_b), PropKind::And(right_a, right_b))
            | (PropKind::Or(left_a, left_b), PropKind::Or(right_a, right_b)) => {
                Self::prop_eq_ignore_span(left_a, right_a)
                    && Self::prop_eq_ignore_span(left_b, right_b)
            }
            (PropKind::Implies(left_a, left_b), PropKind::Implies(right_a, right_b))
            | (PropKind::Iff(left_a, left_b), PropKind::Iff(right_a, right_b)) => {
                Self::prop_eq_ignore_span(left_a, right_a)
                    && Self::prop_eq_ignore_span(left_b, right_b)
            }
            (PropKind::Not(left), PropKind::Not(right)) => Self::prop_eq_ignore_span(left, right),
            (
                PropKind::Forall {
                    name: left_name,
                    ty: left_ty,
                    body: left_body,
                },
                PropKind::Forall {
                    name: right_name,
                    ty: right_ty,
                    body: right_body,
                },
            )
            | (
                PropKind::Exists {
                    name: left_name,
                    ty: left_ty,
                    body: left_body,
                },
                PropKind::Exists {
                    name: right_name,
                    ty: right_ty,
                    body: right_body,
                },
            ) => {
                left_name == right_name
                    && left_ty == right_ty
                    && Self::prop_eq_ignore_span(left_body, right_body)
            }
            (
                PropKind::ForallProp {
                    name: left_name,
                    body: left_body,
                },
                PropKind::ForallProp {
                    name: right_name,
                    body: right_body,
                },
            )
            | (
                PropKind::ExistsProp {
                    name: left_name,
                    body: left_body,
                },
                PropKind::ExistsProp {
                    name: right_name,
                    body: right_body,
                },
            ) => left_name == right_name && Self::prop_eq_ignore_span(left_body, right_body),
            (
                PropKind::Companion {
                    name: left_name,
                    type_args: left_types,
                    args: left_args,
                },
                PropKind::Companion {
                    name: right_name,
                    type_args: right_types,
                    args: right_args,
                },
            ) => {
                left_name == right_name
                    && left_types == right_types
                    && left_args.len() == right_args.len()
                    && left_args
                        .iter()
                        .zip(right_args.iter())
                        .all(|(left, right)| left == right)
            }
            (
                PropKind::Custom {
                    name: left_name,
                    args: left_args,
                },
                PropKind::Custom {
                    name: right_name,
                    args: right_args,
                },
            ) => {
                left_name == right_name
                    && left_args.len() == right_args.len()
                    && left_args
                        .iter()
                        .zip(right_args.iter())
                        .all(|(left, right)| left == right)
            }
            _ => false,
        }
    }

    fn substitute_prop_types(&mut self, prop: &Prop, subst: &BTreeMap<u32, TypeId>) -> Prop {
        substitute_prop_types_in(self.types, prop, subst)
    }

    fn common_props(left: &[Prop], right: &[Prop], base: &[Prop]) -> Vec<Prop> {
        left.iter()
            .filter(|prop| {
                !base
                    .iter()
                    .any(|base_prop| Self::prop_eq_ignore_span(base_prop, prop))
                    && right
                        .iter()
                        .any(|other| Self::prop_eq_ignore_span(other, prop))
            })
            .cloned()
            .collect()
    }

    /// Flatten a nested conjunction into its conjuncts (depth-first, left to
    /// right). A non-conjunction yields a single-element vector.
    fn flatten_post_and(prop: &Prop) -> Vec<Prop> {
        let mut out = Vec::new();
        fn walk(prop: &Prop, out: &mut Vec<Prop>) {
            match &prop.kind {
                PropKind::And(a, b) => {
                    walk(a, out);
                    walk(b, out);
                }
                _ => out.push(prop.clone()),
            }
        }
        walk(prop, &mut out);
        out
    }

    fn check_post_body(&mut self, body: &ExprAst, goals: &[Prop]) {
        if goals.is_empty() {
            return;
        }

        match &body.kind {
            ExprKindAst::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let cond_prop = self.bool_prop(cond);
                let facts_mark = self.facts.len();
                self.facts.push(cond_prop.clone());
                self.check_post_body(then_branch, goals);
                self.facts.truncate(facts_mark);

                if let Some(branch) = else_branch {
                    self.facts.push(Prop {
                        kind: PropKind::Not(Box::new(cond_prop)),
                        span: branch.span,
                    });
                    self.check_post_body(branch, goals);
                    self.facts.truncate(facts_mark);
                }
            }
            ExprKindAst::Do(inner) => {
                // `fun f(): Null<post> = do { … }`: same statement flow as the
                // legacy block body (SINGLE-EXPR D-S8).
                self.check_post_body(inner, goals);
            }
            ExprKindAst::ExistsElim { target, .. } => {
                // `{ ∃x . P => Q }` (SINGLE-EXPR §7.1): the block lowering has
                // already verified the source and proved Q, so Q is available
                // to discharge the postcondition, like a proved `∴` statement.
                let target = self.prop_from_ast(target, body.span);
                self.facts.push(target);
            }
            ExprKindAst::Block(stmts) => {
                let facts_mark = self.facts.len();
                let mut checked_term = false;
                for (index, stmt) in stmts.iter().enumerate() {
                    match stmt {
                        StmtAst::Axiom { prop, span } => {
                            // The function's own postcondition may be
                            // discharged from axioms in its body (historical
                            // behavior). `∴` obligations are checked by the
                            // block lowering with the real fact set, so a
                            // quantified axiom cannot leak into them from here.
                            let prop = self.prop_from_ast(prop, *span);
                            self.facts.push(prop);
                        }
                        StmtAst::Witness {
                            bindings,
                            body,
                            span: witness_span,
                        } => {
                            if let Some(prop) = self.witness_prop(bindings, body, *witness_span) {
                                self.facts.push(prop);
                            }
                        }
                        StmtAst::Var(decl) => {
                            if let Some(term) = self.resolve_term(&decl.value) {
                                let name = self
                                    .local_names
                                    .get(&decl.name)
                                    .cloned()
                                    .unwrap_or_else(|| decl.name.clone());
                                self.facts.push(Prop {
                                    kind: PropKind::Rel {
                                        op: RelOp::Eq,
                                        lhs: Term::Var(name),
                                        rhs: term,
                                    },
                                    span: decl.span,
                                });
                            }
                        }
                        StmtAst::Expr(expr) if index + 1 == stmts.len() => {
                            checked_term = true;
                            self.check_post_body(expr, goals);
                        }
                        StmtAst::Assert { conclusion, span } => {
                            // A `∴` assertion is itself an obligation: its
                            // conclusion may only join the local facts when
                            // proved, otherwise the postcondition check below
                            // would discharge the goal from an unproved claim.
                            // The block lowering already checked it; consult
                            // its recorded outcome instead of re-checking.
                            let prop = self.prop_from_ast(conclusion, *span);
                            // Only a proved assertion contributes; a failed
                            // one must not leak its conclusion into the facts.
                            // The obligation graph is authoritative, but a
                            // cache hit in the block lowering records the node
                            // too, so the span match is sufficient.
                            let recorded = self.obligations.nodes().iter().rev().find(|node| {
                                node.kind == ObligationKind::Assert && node.span == Some(*span)
                            });
                            if recorded.is_some_and(|node| node.result == Some(true)) {
                                self.facts.push(prop);
                            }
                        }
                        _ => {}
                    }
                }
                if !checked_term {
                    // Each postcondition that discharges here is a true
                    // statement about this call, so it may serve as a lemma
                    // for the remaining posts of the same contract. A
                    // multi-post contract arrives as one nested conjunction;
                    // split it so each conjunct can serve the rest. Injecting
                    // only already-proven goals keeps this sound and lets
                    // later posts build on earlier ones (e.g. `e ∈ $ → keep e`
                    // discharging `(e ∈ self ∧ e ∈ $) → keep e`).
                    for goal in goals {
                        if self.check_obligation(ObligationKind::Postcondition, goal.span, goal) {
                            continue;
                        }
                        let conjuncts = Self::flatten_post_and(goal);
                        if conjuncts.len() > 1
                            && conjuncts.iter().all(|c| {
                                let ok = self.check_obligation(
                                    ObligationKind::Postcondition,
                                    c.span,
                                    c,
                                );
                                if ok {
                                    self.facts.push(c.clone());
                                }
                                ok
                            })
                        {
                            continue;
                        }
                        let mut diagnostic =
                            Diagnostic::error("E-CANNOT-PROVE", "无法证明后件")
                                .with_span(goal.span);
                        if crate::config::fast() {
                            diagnostic = diagnostic.note(
                                "`--fast` 只给每个义务很小的预算；若认为该命题可证，请去掉 `--fast` 或使用 `--unlimited`。",
                            );
                        }
                        self.diags.push(diagnostic);
                    }
                }
                self.facts.truncate(facts_mark);
            }
            _ => {
                let Some(term) = self.resolve_term(body) else {
                    self.diags.push(
                        Diagnostic::error("E-CANNOT-PROVE", "无法把函数体转换为算术项")
                            .with_span(body.span),
                    );
                    return;
                };
                // Same proven-post injection as the block arm: a discharged
                // post is a lemma for the remaining posts of this contract.
                // A multi-post contract arrives as one nested conjunction;
                // split it so each conjunct can serve the rest.
                let facts_mark = self.facts.len();
                for goal in goals {
                    if verify_goal(
                        self.types,
                        self.certificates,
                        &self.facts,
                        goal,
                        Some(&term),
                        self.nat_ty,
                    ) {
                        continue;
                    }
                    let conjuncts = Self::flatten_post_and(goal);
                    if conjuncts.len() > 1
                        && conjuncts.iter().all(|c| {
                            let ok = verify_goal(
                                self.types,
                                self.certificates,
                                &self.facts,
                                c,
                                Some(&term),
                                self.nat_ty,
                            );
                            if ok {
                                self.facts.push(c.clone());
                            }
                            ok
                        })
                    {
                        continue;
                    }
                    if std::env::var_os("SUBL_POST_TRACE").is_some() {
                        eprintln!(
                            "[post] goal={:?} facts={} conjuncts={}",
                            goal.kind,
                            self.facts.len(),
                            conjuncts.len()
                        );
                    }
                    self.diags.push(
                        Diagnostic::error("E-CANNOT-PROVE", "无法证明后件")
                            .with_span(goal.span),
                    );
                }
                self.facts.truncate(facts_mark);
            }
        }
    }

    fn prop_of_bool_ast(ast: &ExprAst, names: Option<&TermNames>) -> Prop {
        match &ast.kind {
            ExprKindAst::BinOp { op, lhs, rhs } => {
                if let Some(rel) = rel_op(*op) {
                    if let (Some(lhs), Some(rhs)) =
                        (term_of_ast_with(lhs, names), term_of_ast_with(rhs, names))
                    {
                        return Prop {
                            kind: PropKind::Rel { op: rel, lhs, rhs },
                            span: ast.span,
                        };
                    }
                }

                if matches!(op, BinOp::And | BinOp::Or) {
                    let lhs = Self::prop_of_bool_ast(lhs, names);
                    let rhs = Self::prop_of_bool_ast(rhs, names);
                    let kind = if matches!(op, BinOp::And) {
                        PropKind::And(Box::new(lhs), Box::new(rhs))
                    } else {
                        PropKind::Or(Box::new(lhs), Box::new(rhs))
                    };
                    return Prop {
                        kind,
                        span: ast.span,
                    };
                }

                Prop {
                    kind: PropKind::Atom(format!("cond{}", ast.span.start)),
                    span: ast.span,
                }
            }
            ExprKindAst::Bool(value) => Prop {
                kind: if *value {
                    PropKind::True
                } else {
                    PropKind::False
                },
                span: ast.span,
            },
            ExprKindAst::Var(name) => Prop {
                kind: PropKind::Atom(name.clone()),
                span: ast.span,
            },
            ExprKindAst::Unary {
                op: UnOp::Not,
                value,
            } => Prop {
                kind: PropKind::Not(Box::new(Self::prop_of_bool_ast(value, names))),
                span: ast.span,
            },
            ExprKindAst::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let cond_prop = Self::prop_of_bool_ast(cond, names);
                let then_prop = Self::prop_of_bool_ast(then_branch, names);
                let else_prop = match else_branch {
                    Some(branch) => Self::prop_of_bool_ast(branch, names),
                    None => Prop {
                        kind: PropKind::True,
                        span: ast.span,
                    },
                };
                let literal = |prop: &Prop| match prop.kind {
                    PropKind::True => Some(true),
                    PropKind::False => Some(false),
                    _ => None,
                };
                match (literal(&then_prop), literal(&else_prop)) {
                    (Some(true), Some(false)) => cond_prop,
                    (Some(false), Some(true)) => Prop {
                        kind: PropKind::Not(Box::new(cond_prop)),
                        span: ast.span,
                    },
                    (Some(true), Some(true)) => Prop {
                        kind: PropKind::True,
                        span: ast.span,
                    },
                    (Some(false), Some(false)) => Prop {
                        kind: PropKind::False,
                        span: ast.span,
                    },
                    _ => Prop {
                        kind: PropKind::And(
                            Box::new(Prop {
                                kind: PropKind::Implies(
                                    Box::new(cond_prop.clone()),
                                    Box::new(then_prop),
                                ),
                                span: ast.span,
                            }),
                            Box::new(Prop {
                                kind: PropKind::Implies(
                                    Box::new(Prop {
                                        kind: PropKind::Not(Box::new(cond_prop)),
                                        span: ast.span,
                                    }),
                                    Box::new(else_prop),
                                ),
                                span: ast.span,
                            }),
                        ),
                        span: ast.span,
                    },
                }
            }
            _ => {
                // Any other Bool expression keeps its propositional meaning as
                // `e = True`; the prover reflects that back to a relation for
                // comparisons/conditionals (`prove2::reflect_bool_equality`).
                // Unlike the old opaque `cond<pos>` atom this stays connected to
                // the expression, so a lambda's companion proposition is
                // meaningful.
                if let Some(term) = term_of_ast_with(ast, names) {
                    return Prop {
                        kind: PropKind::Rel {
                            op: RelOp::Eq,
                            lhs: term,
                            rhs: Term::Bool(true),
                        },
                        span: ast.span,
                    };
                }
                Prop {
                    kind: PropKind::Atom(format!("cond{}", ast.span.start)),
                    span: ast.span,
                }
            }
        }
    }

    fn refine_return(&mut self, ret: TypeId, post: &[Prop]) -> TypeId {
        let mut current = ret;
        for prop in post {
            match &prop.kind {
                PropKind::TypeOf {
                    term: Term::SelfValue,
                    ty,
                } => {
                    current = *ty;
                }
                PropKind::Rel {
                    op: RelOp::Ge,
                    lhs: Term::SelfValue,
                    rhs: Term::Nat(0),
                } => {
                    if matches!(self.types.get(current), Type::Prim(Prim::Int)) {
                        current = self.types.prim(Prim::Nat);
                    }
                }
                _ => {}
            }
        }
        current
    }

    /// Registers the companion proposition of a lambda argument.
    ///
    /// For `list.filter { x => x != 0 }` this produces
    /// `∀ x. $filter<x> → x ≠ 0`, which lets a `filter` postcondition that
    /// mentions the predicate be combined with the lambda body.
    fn register_lambda_companion(
        &mut self,
        arg: &ExprAst,
        name: &str,
        span: subl_ir::Span,
    ) -> bool {
        let ExprKindAst::Lambda { params, body, .. } = &arg.kind else {
            return false;
        };
        let binder = match params.as_deref() {
            None => "__implicit".to_string(),
            Some([BindPatternAst::Name { name, .. }]) if name != "_" => name.clone(),
            _ => return false,
        };
        let body_ast = lambda_body_ast(body);
        let any = self.types.prim(Prim::Any);
        let mut body_prop = Self::prop_of_bool_ast(body_ast, None);
        body_prop = subst_self(&body_prop, Some(&Term::Var(binder.clone())));
        let companion = Prop {
            kind: PropKind::Companion {
                name: name.to_string(),
                type_args: Vec::new(),
                args: vec![Term::Var(binder.clone())],
            },
            span,
        };
        let recognized = matches!(
            body_ast.kind,
            ExprKindAst::BinOp { .. }
                | ExprKindAst::Bool(_)
                | ExprKindAst::Var(_)
                | ExprKindAst::Is { .. }
        );
        let mut forward = Prop {
            kind: PropKind::Implies(Box::new(companion.clone()), Box::new(body_prop.clone())),
            span,
        };
        forward = Prop {
            kind: PropKind::Forall {
                name: binder.clone(),
                ty: any,
                body: Box::new(forward),
            },
            span,
        };
        self.facts.push(forward);
        if recognized {
            let mut backward = Prop {
                kind: PropKind::Implies(Box::new(body_prop), Box::new(companion)),
                span,
            };
            backward = Prop {
                kind: PropKind::Forall {
                    name: binder.clone(),
                    ty: any,
                    body: Box::new(backward),
                },
                span,
            };
            self.facts.push(backward);
        }

        if let Some(body_term) = term_of_ast_with(body_ast, None) {
            let body_term = subst_term(&body_term, &Term::Var(binder.clone()));
            let call = Term::App {
                func: Box::new(Term::Var(name.to_string())),
                args: vec![Term::Var(binder.clone())],
            };
            let mut equality = Prop {
                kind: PropKind::Rel {
                    op: RelOp::Eq,
                    lhs: call,
                    rhs: body_term,
                },
                span,
            };
            equality = Prop {
                kind: PropKind::Forall {
                    name: binder,
                    ty: any,
                    body: Box::new(equality),
                },
                span,
            };
            self.facts.push(equality);
        }
        true
    }

    /// Registers `new<x> ↔ old<x>` for a function-value alias.
    fn register_companion_alias(&mut self, new_name: &str, old_name: &str, span: subl_ir::Span) {
        let binder = "$x".to_string();
        let any = self.types.prim(Prim::Any);
        let companion = |name: &str| Prop {
            kind: PropKind::Companion {
                name: name.to_string(),
                type_args: Vec::new(),
                args: vec![Term::Var(binder.clone())],
            },
            span,
        };
        let iff = Prop {
            kind: PropKind::Iff(Box::new(companion(new_name)), Box::new(companion(old_name))),
            span,
        };
        self.facts.push(Prop {
            kind: PropKind::Forall {
                name: binder,
                ty: any,
                body: Box::new(iff),
            },
            span,
        });
    }

    /// Verifies a callable contract at a call site: preconditions become
    /// proof obligations, postconditions become facts about the call, and
    /// `$`-based postconditions refine the result type.
    #[allow(clippy::too_many_arguments)]
    fn apply_contract(
        &mut self,
        pre: &[Prop],
        post: &[Prop],
        param_names: &[String],
        receiver: Option<&ExprAst>,
        args: &[ExprAst],
        subst: &BTreeMap<u32, TypeId>,
        ret: TypeId,
        span: subl_ir::Span,
        contract: &str,
    ) -> TypeId {
        if pre.is_empty() && post.is_empty() {
            return ret;
        }

        let mut param_map: BTreeMap<String, Term> = BTreeMap::new();
        let skip = match receiver {
            Some(receiver) => {
                if let Some(name) = param_names.first() {
                    if let Some(term) = self.resolve_term(receiver) {
                        param_map.insert(name.clone(), term);
                    }
                }
                1
            }
            None => 0,
        };
        let mut lambda_renames: Vec<(String, String)> = Vec::new();
        let method_name = contract.rsplit('.').next().unwrap_or(contract);
        for (index, (name, arg)) in param_names.iter().skip(skip).zip(args.iter()).enumerate() {
            if let Some(term) = self.resolve_term(arg) {
                param_map.insert(name.clone(), term);
            }
            if matches!(arg.kind, ExprKindAst::Lambda { .. }) {
                let companion_name = if index == 0 {
                    format!("${method_name}")
                } else {
                    format!("${method_name}{}", index + 1)
                };
                if self.register_lambda_companion(arg, &companion_name, span) {
                    lambda_renames.push((name.clone(), companion_name));
                }
            } else if let ExprKindAst::Var(source) = &arg.kind {
                if let Some(companion_name) = self.local_companion(source) {
                    lambda_renames.push((name.clone(), companion_name));
                }
            }
        }

        for premise in pre {
            let premise = self.substitute_prop_types(premise, subst);
            let goal = subst_prop_with(&premise, &param_map);
            if !verify_goal(
                self.types,
                self.certificates,
                &self.facts,
                &goal,
                None,
                self.nat_ty,
            ) {
                self.diags.push(
                    Diagnostic::error("E-CANNOT-PROVE", format!("无法证明 `{contract}` 的前件"))
                        .with_span(span),
                );
            }
        }

        let ret = self.refine_return(ret, post);

        let mut companion_args = Vec::new();
        if let Some(receiver) = receiver {
            if let Some(term) = self.resolve_term(receiver) {
                companion_args.push(term);
            }
        }
        for arg in args {
            if let Some(term) = self.resolve_term(arg) {
                companion_args.push(term);
            }
        }
        let companion = Prop {
            kind: PropKind::Companion {
                name: contract.to_string(),
                type_args: Vec::new(),
                args: companion_args.clone(),
            },
            span,
        };
        self.facts.push(companion.clone());
        let call_term = Term::App {
            func: Box::new(Term::Var(contract.to_string())),
            args: companion_args.clone(),
        };
        let mut conclusions: Vec<Prop> = Vec::new();
        for conclusion in post {
            let mut conclusion = self.substitute_prop_types(conclusion, subst);
            conclusion = subst_prop_with(&conclusion, &param_map);
            conclusion = subst_self(&conclusion, Some(&call_term));
            for (from, to) in &lambda_renames {
                conclusion = rename_prop_callee(&conclusion, from, to);
            }
            // A contract proposition may still carry a deferred `∈?` marker:
            // signature lowering runs before every module (e.g. `stdlib`) is
            // registered, so the membership function was unknown when the
            // postcondition was stored. Resolve it now, against the complete
            // signature table, so the pushed fact matches goal terms lowered
            // at body time.
            conclusion = self.desugar_angle_custom(&conclusion);
            conclusions.push(conclusion);
        }
        // Flatten conjunctions: a multi-line postcondition may be stored as a
        // single nested `And`. Unit propagation consumes each conjunct far
        // better when they are pushed as separate implications sharing the
        // same companion premise.
        let mut flat: Vec<Prop> = Vec::new();
        let mut stack: Vec<Prop> = conclusions;
        while let Some(prop) = stack.pop() {
            if let PropKind::And(left, right) = prop.kind {
                stack.push(*left);
                stack.push(*right);
            } else {
                flat.push(prop);
            }
        }
        for conclusion in flat {
            self.facts.push(Prop {
                kind: PropKind::Implies(Box::new(companion.clone()), Box::new(conclusion)),
                span,
            });
        }

        ret
    }

    fn lower_is_expr(
        &mut self,
        value: &ExprAst,
        target: &IsTargetAst,
        span: subl_ir::Span,
    ) -> ExprId {
        let value_id = self.expr(value);
        let value_ty = self.type_of(value_id);
        if let IsTargetAst::Bool(value_bool) = target {
            let rhs = self
                .hir
                .add_expr(ExprKind::Bool(*value_bool), self.bool_ty, span);
            return self.hir.add_expr(
                ExprKind::BinOp {
                    op: BinOp::Eq,
                    lhs: value_id,
                    rhs,
                },
                self.bool_ty,
                span,
            );
        }
        let (tested_ty, has_bindings) = match target {
            IsTargetAst::Bool(_) => unreachable!(),
            IsTargetAst::Named { name, parts } => {
                let ty = match self.resolve_value_type_name(name) {
                    Some(ty) => ty,
                    None => {
                        self.diags.push(
                            Diagnostic::error("E-TYPE-UNKNOWN", format!("未知类型 `{name}`"))
                                .with_span(span),
                        );
                        self.null_ty
                    }
                };
                (ty, !parts.is_empty())
            }
            IsTargetAst::Tuple(parts) => {
                let mut type_items = Vec::new();
                let mut is_type = parts.len() >= 2;
                for part in parts {
                    match part {
                        BindPatternAst::Name { name, ty: None } => {
                            match self.resolve_value_type_name(name) {
                                Some(ty) => type_items.push(ty),
                                None => {
                                    is_type = false;
                                    break;
                                }
                            }
                        }
                        _ => {
                            is_type = false;
                            break;
                        }
                    }
                }
                if is_type {
                    (self.types.intern(Type::Tuple(type_items)), false)
                } else {
                    let tested = match self.types.get(value_ty).clone() {
                        Type::Tuple(_) => value_ty,
                        _ => value_ty,
                    };
                    (tested, true)
                }
            }
        };
        if has_bindings {
            self.diags.push(
                Diagnostic::error(
                    "E-IS-BINDINGS-OUTSIDE-IF",
                    "只有 `if` 条件中的 `is` 可以绑定解构变量",
                )
                .with_span(span),
            );
        }
        self.hir.add_expr(
            ExprKind::IsType {
                value: value_id,
                ty: tested_ty,
            },
            self.bool_ty,
            span,
        )
    }

    fn lower_if_is(
        &mut self,
        value: &ExprAst,
        target: &IsTargetAst,
        then_branch: &ExprAst,
        else_branch: Option<&ExprAst>,
        span: subl_ir::Span,
        expected: Option<TypeId>,
    ) -> ExprId {
        let value_id = self.expr(value);
        let value_ty = self.type_of(value_id);
        let mut struct_fields: Option<(DefId, Vec<TypeId>, Vec<String>)> = None;
        let mut parts: Option<&[BindPatternAst]> = None;
        let tested_ty = match target {
            IsTargetAst::Bool(_) => unreachable!(),
            IsTargetAst::Named {
                name,
                parts: named_parts,
            } => {
                let ty = match self.resolve_value_type_name(name) {
                    Some(ty) => ty,
                    None => {
                        self.diags.push(
                            Diagnostic::error("E-TYPE-UNKNOWN", format!("未知类型 `{name}`"))
                                .with_span(span),
                        );
                        self.null_ty
                    }
                };
                if !named_parts.is_empty() {
                    if let Some(info) = self.resolve_struct(name) {
                        let args = self.pattern_member_args(value_ty, info.def);
                        struct_fields = Some((
                            info.def,
                            args,
                            info.fields.iter().map(|field| field.name.clone()).collect(),
                        ));
                        parts = Some(named_parts.as_slice());
                    } else {
                        self.diags.push(
                            Diagnostic::error("E-PATTERN-TYPE", "只有结构体 `is` 可以绑定字段")
                                .with_span(span),
                        );
                    }
                }
                ty
            }
            IsTargetAst::Tuple(tuple_parts) => {
                let mut type_items = Vec::new();
                let mut is_type = tuple_parts.len() >= 2;
                for part in tuple_parts {
                    match part {
                        BindPatternAst::Name { name, ty: None } => {
                            match self.resolve_value_type_name(name) {
                                Some(ty) => type_items.push(ty),
                                None => {
                                    is_type = false;
                                    break;
                                }
                            }
                        }
                        _ => {
                            is_type = false;
                            break;
                        }
                    }
                }
                if is_type {
                    self.types.intern(Type::Tuple(type_items))
                } else {
                    parts = Some(tuple_parts.as_slice());
                    match self.types.get(value_ty).clone() {
                        Type::Tuple(_) => value_ty,
                        Type::Named { def, args } => {
                            if let Some(union) = self.types.union_def(def).cloned() {
                                let subst = union_substitution(self.types, &args, &BTreeMap::new());
                                union
                                    .members
                                    .iter()
                                    .find_map(|member| {
                                        let member = self.substitute(*member, &subst);
                                        matches!(self.types.get(member), Type::Tuple(_))
                                            .then_some(member)
                                    })
                                    .unwrap_or(value_ty)
                            } else {
                                value_ty
                            }
                        }
                        _ => value_ty,
                    }
                }
            }
        };
        let cond_id = self.hir.add_expr(
            ExprKind::IsType {
                value: value_id,
                ty: tested_ty,
            },
            self.bool_ty,
            span,
        );
        let cond_prop = match self.resolve_term(value) {
            Some(term) => Prop {
                kind: PropKind::TypeOf {
                    term,
                    ty: tested_ty,
                },
                span,
            },
            None => Prop {
                kind: PropKind::Atom(format!("__is_{}", span.start)),
                span,
            },
        };

        let facts_mark = self.facts.len();
        let saved_locals = self.locals.clone();
        let saved_names = self.local_names.clone();
        self.facts.push(cond_prop.clone());
        if let ExprKindAst::Var(source) = &value.kind {
            if self.locals.contains_key(source) {
                self.locals.insert(source.clone(), tested_ty);
            }
        }
        let mut projections = Vec::new();
        if let Some(parts) = parts {
            let mut seen = BTreeSet::new();
            if let Some((_def, _args, _field_names)) = &struct_fields {
                let struct_ty = match self.types.get(tested_ty).clone() {
                    Type::Named { def, .. } if self.types.struct_def(def).is_some() => tested_ty,
                    _ => value_ty,
                };
                self.bind_pattern_value(
                    value_id,
                    struct_ty,
                    parts,
                    span,
                    &mut projections,
                    &mut seen,
                    false,
                );
            } else {
                self.bind_pattern_value(
                    value_id,
                    tested_ty,
                    parts,
                    span,
                    &mut projections,
                    &mut seen,
                    true,
                );
            }
        }
        let then_id = self.expr_expected(then_branch, expected);
        let then_id = self.align_to_expected(then_id, expected, span);
        let then_id = if projections.is_empty() {
            then_id
        } else {
            let then_ty = self.type_of(then_id);
            self.hir.add_expr(
                ExprKind::Block {
                    stmts: projections,
                    value: Some(then_id),
                },
                then_ty,
                span,
            )
        };
        let then_ty = self.type_of(then_id);
        self.facts.truncate(facts_mark);
        self.locals = saved_locals.clone();
        self.local_names = saved_names.clone();

        let (else_id, result_ty) = match else_branch {
            Some(branch) => {
                self.facts.push(Prop {
                    kind: PropKind::Not(Box::new(cond_prop)),
                    span: branch.span,
                });
                let else_id = self.expr_expected(branch, expected);
                let else_id = self.align_to_expected(else_id, expected, span);
                self.facts.truncate(facts_mark);
                self.locals = saved_locals;
                self.local_names = saved_names;
                let else_ty = self.type_of(else_id);
                let result_ty = match expected {
                    Some(expected_ty)
                        if is_subtype(self.types, then_ty, expected_ty)
                            && is_subtype(self.types, else_ty, expected_ty) =>
                    {
                        expected_ty
                    }
                    _ => match unify(self.types, then_ty, else_ty) {
                        Some(ty) => ty,
                        None => {
                            self.diags.push(
                                Diagnostic::error("E-TYPE-MISMATCH", "`if` 两个分支类型不一致")
                                    .with_span(span),
                            );
                            then_ty
                        }
                    },
                };
                (Some(else_id), result_ty)
            }
            None => {
                self.facts.truncate(facts_mark);
                self.locals = saved_locals;
                self.local_names = saved_names;
                if !is_subtype(self.types, then_ty, self.null_ty) {
                    self.diags.push(
                        Diagnostic::error(
                            "E-TYPE-MISMATCH",
                            "没有 `else` 的 `if` 分支必须是 `Null`",
                        )
                        .with_span(span),
                    );
                }
                (None, self.null_ty)
            }
        };

        self.hir.add_expr(
            ExprKind::If {
                cond: cond_id,
                then_branch: then_id,
                else_branch: else_id,
            },
            result_ty,
            span,
        )
    }

    fn lower_if(
        &mut self,
        cond: &ExprAst,
        then_branch: &ExprAst,
        else_branch: Option<&ExprAst>,
        span: subl_ir::Span,
        expected: Option<TypeId>,
    ) -> ExprId {
        if let ExprKindAst::Is { value, target } = &cond.kind {
            return self.lower_if_is(value, target, then_branch, else_branch, span, expected);
        }
        let cond_id = self.expr(cond);
        self.expect_ty(
            self.type_of(cond_id),
            self.bool_ty,
            cond.span,
            "`if` 条件必须是 `Bool`",
        );
        let cond_prop = self.bool_prop(cond);

        let facts_mark = self.facts.len();
        self.facts.push(cond_prop.clone());
        let then_id = self.expr_expected(then_branch, expected);
        let then_id = self.align_to_expected(then_id, expected, span);
        self.facts.truncate(facts_mark);
        let then_ty = self.type_of(then_id);

        let (else_id, result_ty) = match else_branch {
            Some(branch) => {
                self.facts.push(Prop {
                    kind: PropKind::Not(Box::new(cond_prop)),
                    span: branch.span,
                });
                let else_id = self.expr_expected(branch, expected);
                let else_id = self.align_to_expected(else_id, expected, span);
                self.facts.truncate(facts_mark);
                let else_ty = self.type_of(else_id);
                let result_ty = match expected {
                    Some(expected_ty)
                        if is_subtype(self.types, then_ty, expected_ty)
                            && is_subtype(self.types, else_ty, expected_ty) =>
                    {
                        expected_ty
                    }
                    _ => match unify(self.types, then_ty, else_ty) {
                        Some(ty) => ty,
                        None => {
                            self.diags.push(
                                Diagnostic::error("E-TYPE-MISMATCH", "`if` 两个分支类型不一致")
                                    .with_span(span),
                            );
                            then_ty
                        }
                    },
                };
                (Some(else_id), result_ty)
            }
            None => {
                if !is_subtype(self.types, then_ty, self.null_ty) {
                    self.diags.push(
                        Diagnostic::error(
                            "E-TYPE-MISMATCH",
                            "没有 `else` 的 `if` 分支必须是 `Null`",
                        )
                        .with_span(span),
                    );
                }
                (None, self.null_ty)
            }
        };

        self.hir.add_expr(
            ExprKind::If {
                cond: cond_id,
                then_branch: then_id,
                else_branch: else_id,
            },
            result_ty,
            span,
        )
    }

    fn lower_binop(
        &mut self,
        op: BinOp,
        lhs: &ExprAst,
        rhs: &ExprAst,
        span: subl_ir::Span,
        expected: Option<TypeId>,
    ) -> ExprId {
        let operand_expected = if matches!(
            op,
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod
        ) && expected.is_some_and(|ty| is_numeric(self.types, ty))
        {
            expected
        } else {
            None
        };
        let lhs_id = self.expr_expected(lhs, operand_expected);
        let rhs_id = self.expr_expected(rhs, operand_expected);
        let lhs_ty = self.type_of(lhs_id);
        let rhs_ty = self.type_of(rhs_id);
        let result_ty = self.binop_type(op, lhs_ty, rhs_ty, span, expected);

        self.hir.add_expr(
            ExprKind::BinOp {
                op,
                lhs: lhs_id,
                rhs: rhs_id,
            },
            result_ty,
            span,
        )
    }

    fn lower_unary(
        &mut self,
        op: crate::parser::UnOp,
        value: &ExprAst,
        span: subl_ir::Span,
        expected: Option<TypeId>,
    ) -> ExprId {
        use crate::parser::UnOp;
        let operand_expected = match op {
            UnOp::Not => Some(self.bool_ty),
            UnOp::Neg => expected.filter(|ty| is_numeric(self.types, *ty)),
        };
        let value_id = self.expr_expected(value, operand_expected);
        let value_ty = self.type_of(value_id);
        match op {
            UnOp::Not => {
                self.expect_ty(value_ty, self.bool_ty, value.span, "`!` 需要 `Bool` 操作数");
                let false_id = self.hir.add_expr(ExprKind::Bool(false), self.bool_ty, span);
                self.hir.add_expr(
                    ExprKind::BinOp {
                        op: BinOp::Eq,
                        lhs: value_id,
                        rhs: false_id,
                    },
                    self.bool_ty,
                    span,
                )
            }
            UnOp::Neg => {
                if matches!(self.types.get(value_ty), Type::Prim(Prim::Rat)) {
                    let zero = self
                        .hir
                        .add_expr(ExprKind::Rat("0".to_string()), self.rat_ty, span);
                    return self.hir.add_expr(
                        ExprKind::BinOp {
                            op: BinOp::Sub,
                            lhs: zero,
                            rhs: value_id,
                        },
                        self.rat_ty,
                        span,
                    );
                }
                let int_ty = self.types.prim(Prim::Int);
                let value_id = self.coerce(value_id, value_ty, int_ty, value.span);
                let zero = self.hir.add_expr(ExprKind::Nat(0), int_ty, span);
                self.hir.add_expr(
                    ExprKind::BinOp {
                        op: BinOp::Sub,
                        lhs: zero,
                        rhs: value_id,
                    },
                    int_ty,
                    span,
                )
            }
        }
    }

    fn lower_index(&mut self, receiver: &ExprAst, index: &ExprAst, span: subl_ir::Span) -> ExprId {
        let receiver_id = self.expr(receiver);
        let index_id = self.expr_expected(index, Some(self.nat_ty));
        self.expect_ty(
            self.type_of(index_id),
            self.nat_ty,
            index.span,
            "字符串下标必须是 `Nat`",
        );
        let Some(sig) = self.resolve_sig("stdlib.strCharAt") else {
            self.diags.push(
                Diagnostic::error(
                    "E-NAME-UNKNOWN",
                    "字符串下标需要挂载 stdlib（`stdlib::strCharAt`）",
                )
                .with_span(span),
            );
            return self.error_expr(span);
        };
        let ret = sig.ret;
        let callee = if sig.is_root {
            Callee::Root(sig.root_key.clone())
        } else {
            Callee::Def(sig.id)
        };
        self.hir.add_expr(
            ExprKind::Call {
                callee,
                args: vec![receiver_id, index_id],
            },
            ret,
            span,
        )
    }

    fn lower_range(&mut self, start: &ExprAst, end: &ExprAst, span: subl_ir::Span) -> ExprId {
        let start_id = self.expr_expected(start, Some(self.nat_ty));
        let end_id = self.expr_expected(end, Some(self.nat_ty));
        self.expect_ty(
            self.type_of(start_id),
            self.nat_ty,
            start.span,
            "range 起点必须是 `Nat`",
        );
        self.expect_ty(
            self.type_of(end_id),
            self.nat_ty,
            end.span,
            "range 终点必须是 `Nat`",
        );
        let Some(sig) = self.resolve_sig("stdlib.range") else {
            self.diags.push(
                Diagnostic::error(
                    "E-NAME-UNKNOWN",
                    "range 语法需要挂载 stdlib（`stdlib::range`）",
                )
                .with_span(span),
            );
            return self.error_expr(span);
        };
        let ret = sig.ret;
        self.hir.add_expr(
            ExprKind::Call {
                callee: Callee::Def(sig.id),
                args: vec![start_id, end_id],
            },
            ret,
            span,
        )
    }

    fn lower_field(&mut self, receiver: &ExprAst, name: &str, span: subl_ir::Span) -> ExprId {
        if let Some(path) = module_path(receiver) {
            if !path.is_empty() && self.module_names.contains(&path) {
                self.diags.push(
                    Diagnostic::error("E-QUALIFIED-DOT", "模块限定必须使用 `::`").with_span(span),
                );
                return self.error_expr(span);
            }
        }

        let receiver_id = self.expr(receiver);
        let receiver_ty = self.type_of(receiver_id);

        if let Some(def) = self.types.struct_of_type(receiver_ty).cloned() {
            if let Some(field) = def.fields.iter().find(|field| field.name == name).cloned() {
                let args = self.type_args_of(receiver_ty);
                let subst: BTreeMap<u32, TypeId> = args
                    .iter()
                    .enumerate()
                    .map(|(index, ty)| (index as u32, *ty))
                    .collect();
                let field_ty = self.substitute(field.ty, &subst);
                let expr = self.hir.add_expr(
                    ExprKind::Field {
                        receiver: receiver_id,
                        name: name.to_string(),
                    },
                    field_ty,
                    span,
                );
                let contract = match receiver.kind {
                    ExprKindAst::Var(ref variable) => self.local_field_contract(variable, name),
                    _ => None,
                }
                .or_else(|| {
                    self.expr_field_contracts
                        .get(&receiver_id)
                        .and_then(|fields| fields.get(name).cloned())
                });
                if let Some(contract) = contract {
                    self.expr_contracts.insert(expr, contract);
                }
                return expr;
            }
        }

        self.diags.push(
            Diagnostic::error("E-UNKNOWN-FIELD", format!("类型没有字段 `{name}`")).with_span(span),
        );
        let null = self.types.prim(Prim::Null);
        self.hir
            .add_expr(ExprKind::Var("null".to_string()), null, span)
    }

    /// Computes expected parameter types for lambda arguments of an extension
    /// method. Non-lambda arguments have already been lowered, so their types can
    /// fill in generic parameters before implicit lambdas (`{ $ != 0 }`) are
    /// checked.
    fn method_lambda_expectations(
        &mut self,
        receiver_ty: TypeId,
        method: &str,
        args: &[ExprAst],
        arg_slots: &[Option<ExprId>],
        span: subl_ir::Span,
    ) -> Vec<Option<TypeId>> {
        let mut out = vec![None; args.len()];
        if !args
            .iter()
            .any(|arg| matches!(&arg.kind, ExprKindAst::Lambda { params: None, .. }))
        {
            return out;
        }
        let def = match self.lookup_extension(receiver_ty, method, span) {
            LookupResult::Found(def) => Some(def),
            LookupResult::Missing => match self.lookup_extension_head(receiver_ty, method, span) {
                LookupResult::Found(def) => Some(def),
                _ => None,
            },
            LookupResult::Ambiguous => None,
        };
        let Some(ext) = def.and_then(|def| self.find_extension(def).cloned()) else {
            return out;
        };
        let mut subst: BTreeMap<u32, TypeId> = BTreeMap::new();
        unify_pattern(self.types, ext.receiver, receiver_ty, &mut subst);
        for (param_ty, arg) in ext.params.iter().zip(arg_slots.iter()) {
            if let Some(id) = arg {
                let actual = self.type_of(*id);
                unify_pattern(self.types, *param_ty, actual, &mut subst);
            }
        }
        for (index, param_ty) in ext.params.iter().enumerate() {
            let ty = self.substitute(*param_ty, &subst);
            if !contains_unbound_param(self.types, ty, &subst) {
                out[index] = Some(ty);
            }
        }
        out
    }

    fn lower_method_call(
        &mut self,
        receiver: &ExprAst,
        method: &str,
        args: &[ExprAst],
        span: subl_ir::Span,
    ) -> ExprId {
        if let Some(path) = module_path(receiver) {
            if !path.is_empty() && self.module_names.contains(&path) {
                self.diags.push(
                    Diagnostic::error("E-QUALIFIED-DOT", "模块限定必须使用 `::`").with_span(span),
                );
                return self.error_expr(span);
            }
        }

        let receiver_id = self.expr(receiver);
        let receiver_ty = self.type_of(receiver_id);
        let mut arg_slots: Vec<Option<ExprId>> = vec![None; args.len()];
        for (index, arg) in args.iter().enumerate() {
            if !matches!(arg.kind, ExprKindAst::Lambda { .. }) {
                arg_slots[index] = Some(self.expr(arg));
            }
        }
        let expectations =
            self.method_lambda_expectations(receiver_ty, method, args, &arg_slots, span);
        for (index, arg) in args.iter().enumerate() {
            if arg_slots[index].is_none() {
                arg_slots[index] =
                    Some(self.expr_expected(arg, expectations.get(index).copied().flatten()));
            }
        }
        let mut arg_ids: Vec<ExprId> = arg_slots
            .into_iter()
            .map(|id| id.unwrap_or_else(|| self.error_expr(span)))
            .collect();

        if let Type::App { func, .. } = self.types.get(receiver_ty).clone() {
            if let Type::Param(index) = self.types.get(func).clone() {
                if let Some(constraint) = self.type_constraints.get(&index).cloned() {
                    let Some(trait_def) = self.types.trait_def(constraint.trait_id).cloned() else {
                        return self.error_expr(span);
                    };
                    let Some(member) =
                        self.trait_member(&trait_def, method, &constraint.trait_args)
                    else {
                        self.diags.push(
                            Diagnostic::error(
                                "E-UNKNOWN-METHOD",
                                format!("trait `{}` 没有成员 `{method}`", trait_def.name),
                            )
                            .with_span(span),
                        );
                        return self.error_expr(span);
                    };
                    let mut subst: BTreeMap<u32, TypeId> = BTreeMap::new();
                    if !trait_def.type_params.is_empty() {
                        subst.insert(0, func);
                    }
                    // Convention: the first member type parameters correspond,
                    // positionally, to the arguments of the receiver `F[A, ..]`.
                    // Remaining member parameters are inferred from the call.
                    if let Type::App {
                        args: receiver_args,
                        ..
                    } = self.types.get(receiver_ty).clone()
                    {
                        for ((param_index, _), arg) in
                            member.type_params.iter().zip(receiver_args.iter())
                        {
                            subst.insert(*param_index, *arg);
                        }
                    }
                    let instantiated: Vec<TypeId> = member
                        .params
                        .iter()
                        .map(|ty| self.substitute(*ty, &subst))
                        .collect();
                    for (param_ty, arg) in instantiated.iter().zip(arg_ids.iter()) {
                        let actual = self.type_of(*arg);
                        unify_pattern(self.types, *param_ty, actual, &mut subst);
                    }
                    for (param_index, _) in &member.type_params {
                        if !subst.contains_key(param_index) {
                            self.diags.push(
                                Diagnostic::error(
                                    "E-CANNOT-INFER",
                                    format!(
                                        "无法推断 trait `{}` 成员 `{method}` 的类型参数",
                                        trait_def.name
                                    ),
                                )
                                .with_span(span),
                            );
                        }
                    }
                    let params: Vec<TypeId> = member
                        .params
                        .iter()
                        .map(|ty| self.substitute(*ty, &subst))
                        .collect();
                    let ret = self.substitute(member.ret, &subst);
                    let ret = self.apply_contract(
                        &member.pre,
                        &member.post,
                        &member.param_names,
                        Some(receiver),
                        args,
                        &subst,
                        ret,
                        span,
                        method,
                    );
                    self.coerce_args(&mut arg_ids, &params, span);
                    let mut call_args = vec![receiver_id];
                    call_args.extend(arg_ids);
                    return self.hir.add_expr(
                        ExprKind::DictCall {
                            dict: constraint.dict_name,
                            method: method.to_string(),
                            args: call_args,
                        },
                        ret,
                        span,
                    );
                }
            }
        }

        if let Type::Param(index) = self.types.get(receiver_ty).clone() {
            let Some(constraint) = self.type_constraints.get(&index).cloned() else {
                self.diags.push(
                    Diagnostic::error("E-TRAIT-NOT-SATISFIED", "类型参数没有可用的 trait 约束")
                        .with_span(span),
                );
                return self.error_expr(span);
            };
            let Some(trait_def) = self.types.trait_def(constraint.trait_id).cloned() else {
                return self.error_expr(span);
            };
            let Some(member) = self.trait_member(&trait_def, method, &constraint.trait_args) else {
                self.diags.push(
                    Diagnostic::error(
                        "E-UNKNOWN-METHOD",
                        format!("trait `{}` 没有成员 `{method}`", trait_def.name),
                    )
                    .with_span(span),
                );
                return self.error_expr(span);
            };
            let trait_args = constraint.trait_args.clone();
            let params: Vec<TypeId> = member
                .params
                .iter()
                .map(|ty| self.substitute(*ty, &trait_args))
                .collect();
            let ret = self.substitute(member.ret, &trait_args);
            let ret = self.apply_contract(
                &member.pre,
                &member.post,
                &member.param_names,
                Some(receiver),
                args,
                &trait_args,
                ret,
                span,
                method,
            );
            self.coerce_args(&mut arg_ids, &params, span);
            let mut call_args = vec![receiver_id];
            call_args.extend(arg_ids);
            return self.hir.add_expr(
                ExprKind::DictCall {
                    dict: constraint.dict_name,
                    method: method.to_string(),
                    args: call_args,
                },
                ret,
                span,
            );
        }

        if let Some(trait_def) = self.types.trait_of_type(receiver_ty).cloned() {
            let trait_subst: BTreeMap<u32, TypeId> = match self.types.get(receiver_ty).clone() {
                Type::Named { def, args } if def == trait_def.id => args
                    .iter()
                    .enumerate()
                    .map(|(index, arg)| (index as u32, *arg))
                    .collect(),
                _ => BTreeMap::new(),
            };
            let Some(member) = self.trait_member(&trait_def, method, &trait_subst) else {
                self.diags.push(
                    Diagnostic::error(
                        "E-UNKNOWN-METHOD",
                        format!("trait `{}` 没有成员 `{method}`", trait_def.name),
                    )
                    .with_span(span),
                );
                return self.error_expr(span);
            };
            let params: Vec<TypeId> = member
                .params
                .iter()
                .map(|ty| self.substitute(*ty, &trait_subst))
                .collect();
            let ret = self.substitute(member.ret, &trait_subst);
            let ret = self.apply_contract(
                &member.pre,
                &member.post,
                &member.param_names,
                Some(receiver),
                args,
                &trait_subst,
                ret,
                span,
                method,
            );
            self.coerce_args(&mut arg_ids, &params, span);
            return self.hir.add_expr(
                ExprKind::MethodCall {
                    receiver: receiver_id,
                    method: method.to_string(),
                    args: arg_ids,
                    resolution: MethodResolution::Trait(trait_def.id),
                },
                ret,
                span,
            );
        }

        let ext_def = match self.lookup_extension(receiver_ty, method, span) {
            LookupResult::Found(def) => def,
            LookupResult::Ambiguous => return self.error_expr(span),
            LookupResult::Missing => match self.lookup_extension_head(receiver_ty, method, span) {
                LookupResult::Found(def) => def,
                _ => {
                    self.diags.push(
                        Diagnostic::error("E-UNKNOWN-METHOD", format!("没有找到方法 `{method}`"))
                            .with_span(span),
                    );
                    return self.error_expr(span);
                }
            },
        };
        let Some(ext) = self.find_extension(ext_def).cloned() else {
            return self.error_expr(span);
        };
        // Context receivers (`fun A, B.f()`): every receiver after the
        // dispatch one is resolved implicitly from the enclosing scope and
        // passed as a leading argument (SINGLE-EXPR D-S12). Inside another
        // extension body the name is `self2`/`self3`; at ordinary call sites
        // any in-scope local of the matching type is used.
        let mut context_args: Vec<ExprId> = Vec::new();
        for (offset, expected) in ext.receivers.iter().skip(1).enumerate() {
            let preferred = format!("self{}", offset + 2);
            let found_name = if self.locals.contains_key(&preferred) {
                Some(preferred.clone())
            } else {
                self.locals
                    .iter()
                    .find(|(_, ty)| is_subtype(self.types, **ty, *expected))
                    .map(|(name, _)| name.clone())
            };
            let Some(name) = found_name else {
                self.diags.push(
                    Diagnostic::error(
                        "E-MISSING-CONTEXT-RECEIVER",
                        format!(
                            "调用 `{method}` 需要作用域中有类型为 `{}` 的接收者（或名为 `{preferred}` 的绑定）",
                            type_label(self.types, self.symbols, *expected)
                        ),
                    )
                    .with_span(span),
                );
                return self.error_expr(span);
            };
            let found = *self.locals.get(&name).expect("local present");
            // Shadowed bindings get a unique HIR name; the backend emits that
            // name, so the reference must use it too.
            let hir_name = self
                .local_names
                .get(&name)
                .cloned()
                .unwrap_or_else(|| name.clone());
            let value = self.hir.add_expr(ExprKind::Var(hir_name), found, span);
            let value = self.coerce(value, found, *expected, span);
            context_args.push(value);
        }
        let arg_ids_explicit = arg_ids;
        let mut arg_ids = context_args;
        arg_ids.extend(arg_ids_explicit);
        let mut subst: BTreeMap<u32, TypeId> = BTreeMap::new();
        unify_pattern(self.types, ext.receiver, receiver_ty, &mut subst);
        for (param_ty, arg) in ext.params.iter().zip(arg_ids.iter()) {
            let actual = self.type_of(*arg);
            unify_pattern(self.types, *param_ty, actual, &mut subst);
        }
        for (index, param) in ext.type_params.iter().enumerate() {
            if !subst.contains_key(&(index as u32)) {
                self.diags.push(
                    Diagnostic::error(
                        "E-CANNOT-INFER",
                        format!("无法推断扩展函数 `{method}` 的类型参数 `{}`", param.name),
                    )
                    .with_span(span),
                );
            }
        }
        let params: Vec<TypeId> = ext
            .params
            .iter()
            .map(|ty| self.substitute(*ty, &subst))
            .collect();
        let ret = self.substitute(ext.ret, &subst);

        let contract = method.to_string();
        let ret = self.apply_contract(
            &ext.pre,
            &ext.post,
            &ext.param_names,
            Some(receiver),
            args,
            &subst,
            ret,
            span,
            &contract,
        );

        self.coerce_args(&mut arg_ids, &params, span);
        self.hir.add_expr(
            ExprKind::MethodCall {
                receiver: receiver_id,
                method: method.to_string(),
                args: arg_ids,
                resolution: MethodResolution::Extension(ext.def),
            },
            ret,
            span,
        )
    }

    fn lookup_extension(
        &mut self,
        receiver: TypeId,
        name: &str,
        span: subl_ir::Span,
    ) -> LookupResult {
        for index in (0..self.ext_scopes.len()).rev() {
            let matches: Vec<DefId> = self.ext_scopes[index]
                .iter()
                .filter(|ext| ext.receiver == receiver && ext.name == name)
                .map(|ext| ext.def)
                .collect();
            match matches.len() {
                0 => continue,
                1 => return LookupResult::Found(matches[0]),
                _ => {
                    self.diags.push(
                        Diagnostic::error(
                            "E-AMBIGUOUS-EXTENSION",
                            format!("方法 `{name}` 在同一作用域有多个实现"),
                        )
                        .with_span(span),
                    );
                    return LookupResult::Ambiguous;
                }
            }
        }

        let matches: Vec<DefId> = self
            .global_exts
            .iter()
            .filter(|ext| ext.receiver == receiver && ext.name == name)
            .map(|ext| ext.def)
            .collect();
        match matches.len() {
            0 => LookupResult::Missing,
            1 => LookupResult::Found(matches[0]),
            _ => {
                self.diags.push(
                    Diagnostic::error(
                        "E-AMBIGUOUS-EXTENSION",
                        format!("方法 `{name}` 有多个全局实现"),
                    )
                    .with_span(span),
                );
                LookupResult::Ambiguous
            }
        }
    }

    /// Fallback used when building trait dictionaries: a constraint on a type
    /// constructor `F[_]` is satisfied by an extension on `F[A]` for any `A`.
    fn lookup_extension_head(
        &mut self,
        receiver: TypeId,
        name: &str,
        span: subl_ir::Span,
    ) -> LookupResult {
        let Type::Named {
            def: receiver_def, ..
        } = self.types.get(receiver).clone()
        else {
            return LookupResult::Missing;
        };

        let mut matches: Vec<DefId> = Vec::new();
        let scoped = self
            .ext_scopes
            .iter()
            .flatten()
            .chain(self.global_exts.iter());
        for ext in scoped {
            if ext.name != name {
                continue;
            }
            if let Type::Named { def, .. } = self.types.get(ext.receiver) {
                if *def == receiver_def && !matches.contains(&ext.def) {
                    matches.push(ext.def);
                }
            }
        }

        match matches.len() {
            0 => LookupResult::Missing,
            1 => LookupResult::Found(matches[0]),
            _ => {
                self.diags.push(
                    Diagnostic::error(
                        "E-AMBIGUOUS-EXTENSION",
                        format!("构造子 `{name}` 有多个实现"),
                    )
                    .with_span(span),
                );
                LookupResult::Ambiguous
            }
        }
    }

    fn find_extension(&self, def: DefId) -> Option<&ExtSig> {
        self.global_exts
            .iter()
            .chain(self.ext_scopes.iter().flatten())
            .find(|ext| ext.def == def)
    }

    fn instantiate_member(
        &mut self,
        member: &TraitMember,
        subst: &BTreeMap<u32, TypeId>,
    ) -> TraitMember {
        TraitMember {
            name: member.name.clone(),
            type_params: member.type_params.clone(),
            params: member
                .params
                .iter()
                .map(|ty| self.substitute(*ty, subst))
                .collect(),
            ret: self.substitute(member.ret, subst),
            param_names: member.param_names.clone(),
            pre: member
                .pre
                .iter()
                .map(|prop| self.substitute_prop_types(prop, subst))
                .collect(),
            post: member
                .post
                .iter()
                .map(|prop| self.substitute_prop_types(prop, subst))
                .collect(),
        }
    }

    fn collect_trait_members(
        &mut self,
        def: &TraitDef,
        trait_args: &BTreeMap<u32, TypeId>,
        out: &mut Vec<TraitMember>,
    ) {
        for member in &def.members {
            out.push(self.instantiate_member(member, trait_args));
        }
        for (index, parent) in def.parents.clone().into_iter().enumerate() {
            let Some(parent_def) = self.types.trait_def(parent).cloned() else {
                continue;
            };
            let parent_args: BTreeMap<u32, TypeId> = def
                .parent_args
                .get(index)
                .map(|args| {
                    args.iter()
                        .enumerate()
                        .map(|(param_index, ty)| {
                            (param_index as u32, self.substitute(*ty, trait_args))
                        })
                        .collect()
                })
                .unwrap_or_default();
            self.collect_trait_members(&parent_def, &parent_args, out);
        }
    }

    fn trait_member(
        &mut self,
        def: &TraitDef,
        method: &str,
        trait_args: &BTreeMap<u32, TypeId>,
    ) -> Option<TraitMember> {
        if let Some(member) = def
            .members
            .iter()
            .find(|member| member.name == method)
            .cloned()
        {
            return Some(self.instantiate_member(&member, trait_args));
        }
        for (index, parent) in def.parents.iter().enumerate() {
            let Some(parent_def) = self.types.trait_def(*parent).cloned() else {
                continue;
            };
            let parent_arg_types = def.parent_args.get(index).cloned().unwrap_or_default();
            let mut parent_subst: BTreeMap<u32, TypeId> = BTreeMap::new();
            for (param_index, ty) in parent_arg_types.iter().enumerate() {
                parent_subst.insert(param_index as u32, self.substitute(*ty, trait_args));
            }
            if let Some(member) = self.trait_member(&parent_def, method, &parent_subst) {
                return Some(member);
            }
        }
        None
    }

    fn check_witness_contract(
        &mut self,
        trait_def: &TraitDef,
        member: &TraitMember,
        ext: &ExtSig,
        actual: TypeId,
        trait_args: &BTreeMap<u32, TypeId>,
        span: subl_ir::Span,
    ) {
        let args_key: Vec<TypeId> = (0..trait_def.type_params.len())
            .filter_map(|index| trait_args.get(&(index as u32)).copied())
            .collect();
        if !self
            .checked_witnesses
            .insert((trait_def.id, ext.def, actual, args_key))
        {
            return;
        }

        let mut ext_subst: BTreeMap<u32, TypeId> = BTreeMap::new();
        unify_pattern(self.types, ext.receiver, actual, &mut ext_subst);

        let member_params: Vec<TypeId> = member
            .params
            .iter()
            .map(|ty| self.substitute(*ty, trait_args))
            .collect();
        let member_ret = self.substitute(member.ret, trait_args);
        let ext_params: Vec<TypeId> = ext
            .params
            .iter()
            .map(|ty| self.substitute(*ty, &ext_subst))
            .collect();
        let ext_ret = self.substitute(ext.ret, &ext_subst);
        let member_open = member_params
            .iter()
            .chain(std::iter::once(&member_ret))
            .any(|ty| contains_unbound_param(self.types, *ty, &BTreeMap::new()));
        let ext_open = ext_params
            .iter()
            .chain(std::iter::once(&ext_ret))
            .any(|ty| contains_unbound_param(self.types, *ty, &BTreeMap::new()));
        if !member_open && !ext_open {
            let mut signature_ok = ext_params.len() == member_params.len();
            if signature_ok {
                for (member_ty, ext_ty) in member_params.iter().zip(ext_params.iter()) {
                    if !is_subtype(self.types, *member_ty, *ext_ty) {
                        signature_ok = false;
                    }
                }
            }
            if signature_ok && !is_subtype(self.types, ext_ret, member_ret) {
                signature_ok = false;
            }
            if !signature_ok {
                let ext_name = self.symbols.get(ext.def).name.clone();
                self.diags.push(
                    Diagnostic::error(
                        "E-WITNESS-CONTRACT",
                        format!(
                            "扩展函数 `{ext_name}` 的签名不满足 `{}::{}`",
                            trait_def.name, member.name
                        ),
                    )
                    .with_span(span),
                );
            }
        }

        // Trait call sites only guarantee the member's names; rename the
        // extension's `self`/parameters positionally onto them.
        let mut renaming: BTreeMap<String, Term> = BTreeMap::new();
        for (ext_name, member_name) in ext.param_names.iter().zip(member.param_names.iter()) {
            renaming.insert(ext_name.clone(), Term::Var(member_name.clone()));
        }
        let result = Term::Var("__witness_result".to_string());

        let mut facts: Vec<Prop> = Vec::new();
        if let Some(self_name) = member.param_names.first() {
            facts.push(Prop {
                kind: PropKind::TypeOf {
                    term: Term::Var(self_name.clone()),
                    ty: actual,
                },
                span,
            });
        }
        for (index, name) in member.param_names.iter().enumerate().skip(1) {
            if let Some(ty) = member.params.get(index - 1) {
                let ty = self.substitute(*ty, trait_args);
                facts.push(Prop {
                    kind: PropKind::TypeOf {
                        term: Term::Var(name.clone()),
                        ty,
                    },
                    span,
                });
            }
        }
        for premise in &member.pre {
            facts.push(self.substitute_prop_types(premise, trait_args));
        }

        let ext_name = self.symbols.get(ext.def).name.clone();
        let contract = member.name.clone();

        let mut pre_failed = false;
        for ext_pre in &ext.pre {
            let ext_pre = self.substitute_prop_types(ext_pre, &ext_subst);
            let ext_pre = subst_prop_with(&ext_pre, &renaming);
            if !verify_goal(
                self.types,
                self.certificates,
                &facts,
                &ext_pre,
                None,
                self.nat_ty,
            ) {
                pre_failed = true;
            }
        }
        if pre_failed {
            self.diags.push(
                Diagnostic::error(
                    "E-WITNESS-CONTRACT",
                    format!("扩展函数 `{ext_name}` 的契约不满足 `{contract}` 的前件要求"),
                )
                .with_span(span),
            );
        }

        let mut post_facts = facts.clone();
        for ext_post in &ext.post {
            let ext_post = self.substitute_prop_types(ext_post, &ext_subst);
            let ext_post = subst_prop_with(&ext_post, &renaming);
            let ext_post = self.desugar_angle_custom(&ext_post);
            post_facts.push(subst_self(&ext_post, Some(&result)));
        }
        let mut post_failed = false;
        for member_post in &member.post {
            let member_post = self.substitute_prop_types(member_post, trait_args);
            let member_post = self.desugar_angle_custom(&member_post);
            let goal = subst_self(&member_post, Some(&result));
            if std::env::var_os("SUBL_WITNESS_TRACE").is_some() {
                eprintln!("[witness] contract={contract} goal={goal:?}");
                for fact in &post_facts {
                    eprintln!("[witness] fact={fact:?}");
                }
            }
            if !verify_goal(
                self.types,
                self.certificates,
                &post_facts,
                &goal,
                None,
                self.nat_ty,
            ) {
                post_failed = true;
            }
        }
        if post_failed {
            self.diags.push(
                Diagnostic::error(
                    "E-WITNESS-CONTRACT",
                    format!("扩展函数 `{ext_name}` 的后件不足以证明 `{contract}` 的后件"),
                )
                .with_span(span),
            );
        }
    }

    fn trait_extensions(
        &mut self,
        actual: TypeId,
        def: &TraitDef,
        trait_args: &BTreeMap<u32, TypeId>,
        span: subl_ir::Span,
    ) -> Option<Vec<DefId>> {
        let mut extensions = Vec::new();

        for (index, parent) in def.parents.clone().into_iter().enumerate() {
            let parent_def = self.types.trait_def(parent).cloned()?;
            let parent_args: BTreeMap<u32, TypeId> = def
                .parent_args
                .get(index)
                .map(|args| {
                    args.iter()
                        .enumerate()
                        .map(|(param_index, ty)| {
                            (param_index as u32, self.substitute(*ty, trait_args))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let parent_extensions =
                self.trait_extensions(actual, &parent_def, &parent_args, span)?;
            extensions.extend(parent_extensions);
        }

        let members = def.members.clone();
        for member in &members {
            let found = match self.lookup_extension(actual, &member.name, span) {
                LookupResult::Missing => self.lookup_extension_head(actual, &member.name, span),
                other => other,
            };
            match found {
                LookupResult::Found(ext_def) => {
                    if let Some(ext_sig) = self.find_extension(ext_def).cloned() {
                        self.check_witness_contract(
                            def, member, &ext_sig, actual, trait_args, span,
                        );
                    }
                    extensions.push(ext_def);
                }
                _ => return None,
            }
        }
        Some(extensions)
    }

    fn instantiate_forall(
        &mut self,
        params: Vec<(u32, Kind)>,
        body: TypeId,
        expected: TypeId,
    ) -> Option<TypeId> {
        let mut subst: BTreeMap<u32, TypeId> = BTreeMap::new();
        if !unify_pattern(self.types, body, expected, &mut subst) {
            return None;
        }
        if params.iter().any(|(index, _)| !subst.contains_key(index)) {
            return None;
        }
        let instantiated = self.substitute(body, &subst);
        if is_subtype(self.types, instantiated, expected) {
            Some(instantiated)
        } else {
            None
        }
    }

    fn align_to_expected(
        &mut self,
        value: ExprId,
        expected: Option<TypeId>,
        span: subl_ir::Span,
    ) -> ExprId {
        match expected {
            Some(expected_ty) => {
                let actual = self.type_of(value);
                self.coerce(value, actual, expected_ty, span)
            }
            None => value,
        }
    }

    fn coerce(
        &mut self,
        value: ExprId,
        actual: TypeId,
        expected: TypeId,
        span: subl_ir::Span,
    ) -> ExprId {
        if actual == expected {
            return value;
        }

        if let Type::Forall { params, body } = self.types.get(actual).clone() {
            if !matches!(self.types.get(expected), Type::Forall { .. }) {
                if let Some(instantiated) = self.instantiate_forall(params, body, expected) {
                    let expr = self
                        .hir
                        .add_expr(ExprKind::Inst { value }, instantiated, span);
                    self.copy_contract(value, expr);
                    return expr;
                }
            }
        }

        if matches!(self.types.get(expected), Type::Param(_)) {
            self.diags
                .push(Diagnostic::error("E-TYPE-MISMATCH", "类型参数不匹配").with_span(span));
            return value;
        }

        if let Some(trait_def) = self.types.trait_of_type(expected).cloned() {
            if let Some(actual_trait) = self.types.trait_of_type(actual).map(|def| def.id) {
                if actual_trait == trait_def.id {
                    if is_subtype(self.types, actual, expected) {
                        return value;
                    }
                    self.diags.push(
                        Diagnostic::error("E-TYPE-MISMATCH", "trait 类型实参不匹配")
                            .with_span(span),
                    );
                    return value;
                }
                if trait_is_subtrait(self.types, actual_trait, trait_def.id) {
                    return value;
                }
                self.diags
                    .push(Diagnostic::error("E-TYPE-MISMATCH", "trait 类型不匹配").with_span(span));
                return value;
            }

            let trait_args: BTreeMap<u32, TypeId> = match self.types.get(expected).clone() {
                Type::Named { def, args } if def == trait_def.id => args
                    .iter()
                    .enumerate()
                    .map(|(index, arg)| (index as u32, *arg))
                    .collect(),
                _ => BTreeMap::new(),
            };
            if let Some(extensions) = self.trait_extensions(actual, &trait_def, &trait_args, span) {
                return self.hir.add_expr(
                    ExprKind::ToTrait {
                        value,
                        trait_def: trait_def.id,
                        extensions,
                    },
                    expected,
                    span,
                );
            }

            self.diags.push(
                Diagnostic::error(
                    "E-TRAIT-NOT-SATISFIED",
                    format!("当前作用域内该类型不满足 trait `{}`", trait_def.name),
                )
                .with_span(span),
            );
            return value;
        }

        if let Type::Fun { params, ret } = self.types.get(actual).clone() {
            if params.is_empty() {
                if let Type::Io(inner) = self.types.get(expected).clone() {
                    if is_subtype(self.types, ret, inner) {
                        let call = self.hir.add_expr(
                            ExprKind::Apply {
                                func: value,
                                args: Vec::new(),
                            },
                            ret,
                            span,
                        );
                        let io_ret = self.types.io(ret);
                        return self
                            .hir
                            .add_expr(ExprKind::Pure { value: call }, io_ret, span);
                    }
                }
            }
        }

        if is_subtype(self.types, actual, expected) {
            value
        } else {
            self.diags.push(
                Diagnostic::error(
                    "E-TYPE-MISMATCH",
                    format!(
                        "类型不匹配：实际 `{}`，期望 `{}`",
                        type_label(self.types, self.symbols, actual),
                        type_label(self.types, self.symbols, expected)
                    ),
                )
                .with_span(span),
            );
            value
        }
    }

    fn coerce_args(&mut self, args: &mut [ExprId], expected: &[TypeId], span: subl_ir::Span) {
        if args.len() != expected.len() {
            self.diags.push(
                Diagnostic::error(
                    "E-ARITY",
                    format!("期望 {} 个实参，实际 {} 个", expected.len(), args.len()),
                )
                .with_span(span),
            );
        }
        for (arg, expected) in args.iter_mut().zip(expected.iter()) {
            let actual = self.type_of(*arg);
            let arg_span = self.hir.expr(*arg).span;
            *arg = self.coerce(*arg, actual, *expected, arg_span);
        }
    }

    fn lower_var_pattern(&mut self, decl: &VarDeclAst) -> Vec<ExprId> {
        let value = self.expr(&decl.value);
        let value_ty = self.type_of(value);
        let annotation = decl.ty.as_ref().or(match &decl.pattern {
            Some(BindPatternAst::Tuple { ty: Some(ty), .. }) => Some(ty),
            _ => None,
        });
        if let Some(annotation) = annotation {
            let expected = resolve_type_in(
                self.types,
                self.type_names,
                &self.current_module,
                &self.type_params_map,
                annotation,
                self.diags,
            );
            if !is_subtype(self.types, value_ty, expected) {
                self.diags.push(
                    Diagnostic::error("E-TYPE-MISMATCH", "解构绑定与标注类型不一致")
                        .with_span(decl.span),
                );
            }
        }
        let hidden = self.fresh_local_name("__destructure");
        let mut stmts = vec![self.hir.add_expr(
            ExprKind::VarDecl {
                name: hidden.clone(),
                value,
            },
            value_ty,
            decl.span,
        )];
        let hidden_var = self
            .hir
            .add_expr(ExprKind::Var(hidden), value_ty, decl.span);
        let mut seen = BTreeSet::new();
        if let Some(BindPatternAst::Tuple { parts, .. }) = &decl.pattern {
            self.bind_pattern_value(
                hidden_var, value_ty, parts, decl.span, &mut stmts, &mut seen, false,
            );
        }
        stmts
    }

    fn lower_var_decl(&mut self, decl: &VarDeclAst) -> ExprId {
        if let Some(pattern) = &decl.pattern {
            let value = self.expr(&decl.value);
            let value_ty = self.type_of(value);
            let annotation = decl.ty.as_ref().or(match &decl.pattern {
                Some(BindPatternAst::Tuple { ty: Some(ty), .. }) => Some(ty),
                _ => None,
            });
            if let Some(annotation) = annotation {
                let expected = resolve_type_in(
                    self.types,
                    self.type_names,
                    &self.current_module,
                    &self.type_params_map,
                    annotation,
                    self.diags,
                );
                if !is_subtype(self.types, value_ty, expected) {
                    self.diags.push(
                        Diagnostic::error("E-TYPE-MISMATCH", "解构绑定与标注类型不一致")
                            .with_span(decl.span),
                    );
                }
            }
            let hidden = self.fresh_local_name("__destructure");
            let hidden_decl = self.hir.add_expr(
                ExprKind::VarDecl {
                    name: hidden.clone(),
                    value,
                },
                value_ty,
                decl.span,
            );
            let hidden_var = self
                .hir
                .add_expr(ExprKind::Var(hidden), value_ty, decl.span);
            let mut stmts = vec![hidden_decl];
            let mut seen = BTreeSet::new();
            if let BindPatternAst::Tuple { parts, .. } = pattern {
                self.bind_pattern_value(
                    hidden_var, value_ty, parts, decl.span, &mut stmts, &mut seen, false,
                );
            }
            return self.hir.add_expr(
                ExprKind::Block { stmts, value: None },
                self.null_ty,
                decl.span,
            );
        }
        let (value, ty) = match &decl.ty {
            Some(annotation) => {
                let expected = resolve_type_in(
                    self.types,
                    self.type_names,
                    &self.current_module,
                    &self.type_params_map,
                    annotation,
                    self.diags,
                );
                let value = self.expr_expected(&decl.value, Some(expected));
                let value_ty = self.type_of(value);
                let value = self.coerce(value, value_ty, expected, decl.span);
                (value, expected)
            }
            None => {
                let value = self.expr(&decl.value);
                let value_ty = self.type_of(value);
                (value, value_ty)
            }
        };

        let hir_name = if decl.name == "_" {
            self.fresh_local_name("__discard")
        } else {
            self.fresh_local_name(&decl.name)
        };
        if decl.name != "_" {
            self.locals.insert(decl.name.clone(), ty);
            self.local_names.insert(decl.name.clone(), hir_name.clone());
            let contract = self.expr_contract(value).or_else(|| {
                if let ExprKindAst::Var(source) = &decl.value.kind {
                    self.value_contract(source)
                } else {
                    None
                }
            });
            if let Some(contract) = contract {
                if let Some(scope) = self.local_contracts.last_mut() {
                    scope.insert(decl.name.clone(), contract);
                }
            }
            if let Some(fields) = self.expr_field_contracts.get(&value).cloned() {
                if let Some(scope) = self.local_field_contracts.last_mut() {
                    scope.insert(decl.name.clone(), fields);
                }
            }
            if let ExprKindAst::Lambda { .. } = &decl.value.kind {
                // Use the unique HIR name (e.g. `p#124`) as the companion name
                // so it matches the term a call site resolves for this binding;
                // the surface name `p` would never equal `resolve_term`'s
                // internal name and the companion chain would break.
                let companion_name = hir_name.clone();
                self.register_lambda_companion(&decl.value, &companion_name, decl.span);
                self.set_local_companion(&decl.name, companion_name);
            } else if let ExprKindAst::Var(source) = &decl.value.kind {
                let companion = self
                    .local_companion(source)
                    .or_else(|| self.resolve_sig(source).map(|sig| sig.root_key.clone()));
                if let Some(companion) = companion {
                    if companion != hir_name {
                        self.register_companion_alias(&hir_name, &companion, decl.span);
                    }
                    self.set_local_companion(&decl.name, hir_name.clone());
                }
            }
        }
        self.hir.add_expr(
            ExprKind::VarDecl {
                name: hir_name,
                value,
            },
            ty,
            decl.span,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn bind_pattern_value(
        &mut self,
        value: ExprId,
        value_ty: TypeId,
        parts: &[BindPatternAst],
        span: subl_ir::Span,
        projections: &mut Vec<ExprId>,
        seen: &mut BTreeSet<String>,
        allow_component_types: bool,
    ) {
        if !allow_component_types && parts.iter().any(bind_pattern_has_type) {
            self.diags.push(
                Diagnostic::error(
                    "E-DESTRUCTURE-TYPE",
                    "解构组件不能写类型标注；请在整体上标注类型",
                )
                .with_span(span),
            );
        }
        match self.types.get(value_ty).clone() {
            Type::Tuple(items) => {
                if parts.len() > items.len() {
                    self.diags.push(
                        Diagnostic::error(
                            "E-DESTRUCTURE-ARITY",
                            format!(
                                "元组只有 {} 个组件，无法解构 {} 个",
                                items.len(),
                                parts.len()
                            ),
                        )
                        .with_span(span),
                    );
                    return;
                }
                for (index, part) in parts.iter().enumerate() {
                    let item_ty = items[index];
                    let item = self.hir.add_expr(
                        ExprKind::TupleIndex {
                            value,
                            index: index as u32,
                        },
                        item_ty,
                        span,
                    );
                    self.bind_component(
                        part,
                        item,
                        item_ty,
                        span,
                        projections,
                        seen,
                        allow_component_types,
                    );
                }
            }
            Type::Named { def, args } => {
                let Some(info) = self.types.struct_def(def).cloned() else {
                    self.diags.push(
                        Diagnostic::error("E-DESTRUCTURE-TYPE", "只能解构结构体或元组")
                            .with_span(span),
                    );
                    return;
                };
                if parts.len() > info.fields.len() {
                    self.diags.push(
                        Diagnostic::error(
                            "E-DESTRUCTURE-ARITY",
                            format!(
                                "结构体只有 {} 个字段，无法解构 {} 个",
                                info.fields.len(),
                                parts.len()
                            ),
                        )
                        .with_span(span),
                    );
                    return;
                }
                let subst = union_substitution(self.types, &args, &BTreeMap::new());
                for (index, part) in parts.iter().enumerate() {
                    let field = info.fields[index].clone();
                    let field_ty = self.substitute(field.ty, &subst);
                    let field_value = self.hir.add_expr(
                        ExprKind::Field {
                            receiver: value,
                            name: field.name.clone(),
                        },
                        field_ty,
                        span,
                    );
                    self.bind_component(
                        part,
                        field_value,
                        field_ty,
                        span,
                        projections,
                        seen,
                        allow_component_types,
                    );
                }
            }
            _ => self.diags.push(
                Diagnostic::error("E-DESTRUCTURE-TYPE", "只能解构结构体或元组").with_span(span),
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn bind_component(
        &mut self,
        part: &BindPatternAst,
        value: ExprId,
        value_ty: TypeId,
        span: subl_ir::Span,
        projections: &mut Vec<ExprId>,
        seen: &mut BTreeSet<String>,
        allow_component_types: bool,
    ) {
        match part {
            BindPatternAst::Name { name, ty } => {
                if let Some(annotation) = ty {
                    let expected = resolve_type_in(
                        self.types,
                        self.type_names,
                        &self.current_module,
                        &self.type_params_map,
                        annotation,
                        self.diags,
                    );
                    if !is_subtype(self.types, value_ty, expected)
                        && !is_subtype(self.types, expected, value_ty)
                    {
                        self.diags.push(
                            Diagnostic::error("E-TYPE-MISMATCH", "解构组件类型与标注不一致")
                                .with_span(span),
                        );
                    }
                }
                if name == "_" {
                    return;
                }
                if !seen.insert(name.clone()) {
                    self.diags.push(
                        Diagnostic::error("E-DUPLICATE-BINDING", format!("解构绑定 `{name}` 重复"))
                            .with_span(span),
                    );
                }
                let hir = self.fresh_local_name(name);
                self.locals.insert(name.clone(), value_ty);
                self.local_names.insert(name.clone(), hir.clone());
                self.facts.push(Prop {
                    kind: PropKind::TypeOf {
                        term: Term::Var(hir.clone()),
                        ty: value_ty,
                    },
                    span,
                });
                let decl =
                    self.hir
                        .add_expr(ExprKind::VarDecl { name: hir, value }, value_ty, span);
                projections.push(decl);
            }
            BindPatternAst::Tuple { parts, ty } => {
                if let Some(annotation) = ty {
                    let expected = resolve_type_in(
                        self.types,
                        self.type_names,
                        &self.current_module,
                        &self.type_params_map,
                        annotation,
                        self.diags,
                    );
                    if !is_subtype(self.types, value_ty, expected)
                        && !is_subtype(self.types, expected, value_ty)
                    {
                        self.diags.push(
                            Diagnostic::error("E-TYPE-MISMATCH", "解构组件类型与标注不一致")
                                .with_span(span),
                        );
                    }
                }
                self.bind_pattern_value(
                    value,
                    value_ty,
                    parts,
                    span,
                    projections,
                    seen,
                    allow_component_types,
                );
            }
        }
    }

    fn lower_lambda_ast(
        &mut self,
        type_params: &[crate::parser::TypeParamAst],
        params: Option<&[BindPatternAst]>,
        body: &ExprAst,
        span: subl_ir::Span,
        expected: Option<TypeId>,
    ) -> ExprId {
        let base = self
            .type_params_map
            .values()
            .map(|(index, _)| *index + 1)
            .max()
            .unwrap_or(0);
        let mut lambda_params_map = self.type_params_map.clone();
        let mut bound_params = Vec::new();
        for (offset, param) in type_params.iter().enumerate() {
            let index = base + offset as u32;
            lambda_params_map.insert(param.name.clone(), (index, param.kind));
            bound_params.push((index, param.kind));
        }
        let saved_type_params_map = std::mem::replace(&mut self.type_params_map, lambda_params_map);

        let expected_params = expected.and_then(|ty| {
            let base = match self.types.get(ty).clone() {
                Type::Contract { base, .. } => base,
                _ => ty,
            };
            match self.types.get(base).clone() {
                Type::Fun { params, .. } => Some(params),
                _ => None,
            }
        });

        let saved_locals = self.locals.clone();
        let saved_names = self.local_names.clone();
        let facts_mark = self.facts.len();
        let mut lowered: Vec<Param> = Vec::new();
        let mut projections: Vec<ExprId> = Vec::new();
        let mut seen = BTreeSet::new();

        match params {
            None => {
                if let Some(expected) = expected_params.as_ref() {
                    if expected.len() == 1 {
                        let name = "__implicit".to_string();
                        lowered.push(Param {
                            name: name.clone(),
                            ty: expected[0],
                        });
                        self.locals.insert("$".to_string(), expected[0]);
                        self.local_names.insert("$".to_string(), name);
                    }
                }
            }
            Some(specs) => {
                for (index, spec) in specs.iter().enumerate() {
                    let expected_ty = expected_params
                        .as_ref()
                        .and_then(|params| params.get(index).copied());
                    match spec {
                        BindPatternAst::Name { name, ty } => {
                            let ty_id =
                                self.lambda_param_type(ty.as_ref(), expected_ty, name, span);
                            let hir_name = if name == "_" {
                                format!("__wild_{index}")
                            } else {
                                name.clone()
                            };
                            lowered.push(Param {
                                name: hir_name.clone(),
                                ty: ty_id,
                            });
                            if name != "_" {
                                if !seen.insert(name.clone()) {
                                    self.diags.push(
                                        Diagnostic::error(
                                            "E-DUPLICATE-BINDING",
                                            format!("lambda 参数 `{name}` 重复"),
                                        )
                                        .with_span(span),
                                    );
                                }
                                self.locals.insert(name.clone(), ty_id);
                                self.local_names.insert(name.clone(), hir_name);
                            }
                        }
                        BindPatternAst::Tuple { parts, ty } => {
                            let ty_id = self.lambda_param_type(ty.as_ref(), expected_ty, "_", span);
                            let hidden = self.fresh_local_name("__tuple");
                            lowered.push(Param {
                                name: hidden.clone(),
                                ty: ty_id,
                            });
                            if ty.is_some() || expected_ty.is_some() {
                                let value = self.hir.add_expr(ExprKind::Var(hidden), ty_id, span);
                                self.bind_pattern_value(
                                    value,
                                    ty_id,
                                    parts,
                                    span,
                                    &mut projections,
                                    &mut seen,
                                    false,
                                );
                            }
                        }
                    }
                }
            }
        }

        let body_id = self.expr(body);
        let body_ty = self.type_of(body_id);
        let body_id = if projections.is_empty() {
            body_id
        } else {
            self.hir.add_expr(
                ExprKind::Block {
                    stmts: projections,
                    value: Some(body_id),
                },
                body_ty,
                span,
            )
        };
        self.facts.truncate(facts_mark);
        self.locals = saved_locals;
        self.local_names = saved_names;

        let fun_ty = self.types.intern(Type::Fun {
            params: lowered.iter().map(|param| param.ty).collect(),
            ret: body_ty,
        });
        let ty = if bound_params.is_empty() {
            fun_ty
        } else {
            self.types.intern(Type::Forall {
                params: bound_params,
                body: fun_ty,
            })
        };
        self.type_params_map = saved_type_params_map;
        self.hir.add_expr(
            ExprKind::Lambda {
                params: lowered,
                body: body_id,
            },
            ty,
            span,
        )
    }

    fn lambda_param_type(
        &mut self,
        annotation: Option<&TypeAst>,
        expected: Option<TypeId>,
        label: &str,
        span: subl_ir::Span,
    ) -> TypeId {
        if let Some(annotation) = annotation {
            resolve_type_in(
                self.types,
                self.type_names,
                &self.current_module,
                &self.type_params_map,
                annotation,
                self.diags,
            )
        } else if let Some(expected) = expected {
            expected
        } else {
            self.diags.push(
                Diagnostic::error(
                    "E-LAMBDA-PARAM-TYPE",
                    format!("无法推断 lambda 参数 `{label}` 的类型"),
                )
                .with_span(span),
            );
            self.null_ty
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_lambda(
        &mut self,
        type_params: &[crate::parser::TypeParamAst],
        params: &[ParamAst],
        body: &ExprAst,
        span: subl_ir::Span,
        expected: Option<TypeId>,
        declared_ret: Option<TypeId>,
        contract: Option<&LocalContract>,
    ) -> ExprId {
        let base = self
            .type_params_map
            .values()
            .map(|(index, _)| *index + 1)
            .max()
            .unwrap_or(0);
        let mut lambda_params_map = self.type_params_map.clone();
        let mut bound_params = Vec::new();
        for (offset, param) in type_params.iter().enumerate() {
            let index = base + offset as u32;
            lambda_params_map.insert(param.name.clone(), (index, param.kind));
            bound_params.push((index, param.kind));
        }
        let saved_type_params_map = std::mem::replace(&mut self.type_params_map, lambda_params_map);

        let expected_params = expected.and_then(|ty| {
            let base = match self.types.get(ty).clone() {
                Type::Contract { base, .. } => base,
                _ => ty,
            };
            match self.types.get(base).clone() {
                Type::Fun { params, .. } => Some(params),
                _ => None,
            }
        });
        let mut seen_bindings = BTreeSet::new();
        let mut lowered = Vec::new();
        for (index, param) in params.iter().enumerate() {
            let ty = if param.inferred {
                match expected_params
                    .as_ref()
                    .and_then(|params| params.get(index))
                    .copied()
                {
                    Some(ty) => ty,
                    None => {
                        self.diags.push(
                            Diagnostic::error(
                                "E-LAMBDA-PARAM-TYPE",
                                format!("无法推断 lambda 参数 `{}` 的类型", param.name),
                            )
                            .with_span(span),
                        );
                        self.null_ty
                    }
                }
            } else {
                resolve_type_in(
                    self.types,
                    self.type_names,
                    &self.current_module,
                    &self.type_params_map,
                    &param.ty,
                    self.diags,
                )
            };
            let name = if param.name == "_" {
                format!("__wild_{index}")
            } else {
                if !seen_bindings.insert(param.name.clone()) {
                    self.diags.push(
                        Diagnostic::error(
                            "E-DUPLICATE-BINDING",
                            format!("lambda 参数 `{}` 重复", param.name),
                        )
                        .with_span(span),
                    );
                }
                param.name.clone()
            };
            lowered.push(Param { name, ty });
        }

        let saved = self.locals.clone();
        let saved_local_names = self.local_names.clone();
        for param in &lowered {
            self.locals.insert(param.name.clone(), param.ty);
            if !param.name.starts_with("__wild_") {
                self.local_names
                    .insert(param.name.clone(), param.name.clone());
            }
        }
        let facts_mark = self.facts.len();
        if let Some(contract) = contract {
            for param in &lowered {
                self.facts.push(Prop {
                    kind: PropKind::TypeOf {
                        term: Term::Var(param.name.clone()),
                        ty: param.ty,
                    },
                    span,
                });
            }
            self.facts.extend(contract.pre.clone());
            self.check_post_body(body, &contract.post);
        }
        let saved_do_depth = std::mem::replace(&mut self.do_depth, 0);
        let body_id = self.expr(body);
        self.do_depth = saved_do_depth;
        let body_ty = self.type_of(body_id);
        let body_id = match declared_ret {
            Some(ret) => self.coerce(body_id, body_ty, ret, span),
            None => body_id,
        };
        let ret = declared_ret.unwrap_or(body_ty);
        self.facts.truncate(facts_mark);
        self.locals = saved;
        self.local_names = saved_local_names;

        let fun_ty = self.types.intern(Type::Fun {
            params: lowered.iter().map(|param| param.ty).collect(),
            ret,
        });
        let ty = if bound_params.is_empty() {
            fun_ty
        } else {
            self.types.intern(Type::Forall {
                params: bound_params,
                body: fun_ty,
            })
        };
        self.type_params_map = saved_type_params_map;
        self.hir.add_expr(
            ExprKind::Lambda {
                params: lowered,
                body: body_id,
            },
            ty,
            span,
        )
    }

    fn lower_with(
        &mut self,
        receiver: &ExprAst,
        body: &ExprAst,
        returns_receiver: bool,
        span: subl_ir::Span,
    ) -> ExprId {
        let receiver_id = self.expr(receiver);
        let receiver_ty = self.type_of(receiver_id);

        let saved = self.locals.clone();
        self.locals.insert("self".to_string(), receiver_ty);
        let body_id = self.expr(body);
        let body_ty = self.type_of(body_id);
        self.locals = saved;

        let ty = if returns_receiver {
            receiver_ty
        } else {
            body_ty
        };
        self.hir.add_expr(
            ExprKind::With {
                receiver: receiver_id,
                body: body_id,
                returns_receiver,
            },
            ty,
            span,
        )
    }

    fn lower_bind_stmt(
        &mut self,
        decl: &VarDeclAst,
        rest_stmts: &[StmtAst],
        span: subl_ir::Span,
    ) -> ExprId {
        if decl.pattern.is_some() {
            self.diags.push(
                Diagnostic::error("E-DESTRUCTURE-BIND", "`<-` 绑定暂不支持解构")
                    .with_span(decl.span),
            );
        }
        let mut action = self.expr(&decl.value);
        let action_ty = self.type_of(action);
        let inner = match self.types.get(action_ty).clone() {
            Type::Io(inner) => inner,
            _ => {
                self.diags.push(
                    Diagnostic::error("E-IO-EXPECTED", "`<-` 右侧必须是 `IO[T]`")
                        .with_span(decl.span),
                );
                self.null_ty
            }
        };

        let bind_ty = match &decl.ty {
            Some(annotation) => {
                let expected = resolve_type_in(
                    self.types,
                    self.type_names,
                    &self.current_module,
                    &self.type_params_map,
                    annotation,
                    self.diags,
                );
                let mut coercible = inner == expected || is_subtype(self.types, inner, expected);
                if !coercible {
                    if let Some(trait_def) = self.types.trait_of_type(expected).cloned() {
                        let trait_args: BTreeMap<u32, TypeId> =
                            match self.types.get(expected).clone() {
                                Type::Named { def, args } if def == trait_def.id => args
                                    .iter()
                                    .enumerate()
                                    .map(|(index, arg)| (index as u32, *arg))
                                    .collect(),
                                _ => BTreeMap::new(),
                            };
                        if self
                            .trait_extensions(inner, &trait_def, &trait_args, decl.span)
                            .is_some()
                        {
                            coercible = true;
                        }
                    }
                }
                if !coercible {
                    self.diags.push(
                        Diagnostic::error("E-TYPE-MISMATCH", "`<-` 绑定类型不匹配")
                            .with_span(decl.span),
                    );
                } else if inner != expected {
                    let temp = format!("__bind_{}_{}", decl.name, decl.span.start);
                    let temp_var = self
                        .hir
                        .add_expr(ExprKind::Var(temp.clone()), inner, decl.span);
                    let coerced = self.coerce(temp_var, inner, expected, decl.span);
                    if coerced != temp_var {
                        let io_expected = self.types.io(expected);
                        let pure = self.hir.add_expr(
                            ExprKind::Pure { value: coerced },
                            io_expected,
                            decl.span,
                        );
                        action = self.hir.add_expr(
                            ExprKind::Bind {
                                action,
                                param: temp,
                                rest: pure,
                            },
                            io_expected,
                            decl.span,
                        );
                    }
                }
                expected
            }
            None => inner,
        };
        let bound_name = if decl.name == "_" {
            self.fresh_local_name("__discard")
        } else {
            self.fresh_local_name(&decl.name)
        };
        if decl.name != "_" {
            self.locals.insert(decl.name.clone(), bind_ty);
            self.local_names
                .insert(decl.name.clone(), bound_name.clone());
        }

        let rest = if rest_stmts.is_empty() {
            self.null_expr(span)
        } else {
            self.lower_block(rest_stmts, span, None)
        };
        let rest = self.ensure_io(rest, span);
        let rest_ty = self.type_of(rest);
        let result_ty = match self.types.get(rest_ty) {
            Type::Io(inner) => *inner,
            _ => self.null_ty,
        };
        let io_ty = self.types.io(result_ty);
        self.hir.add_expr(
            ExprKind::Bind {
                action,
                param: bound_name,
                rest,
            },
            io_ty,
            decl.span,
        )
    }

    fn lower_block(
        &mut self,
        stmts: &[StmtAst],
        span: subl_ir::Span,
        expected: Option<TypeId>,
    ) -> ExprId {
        let saved = self.locals.clone();
        let saved_names = self.local_names.clone();
        let facts_mark = self.facts.len();
        let assertion_mark = self.assertion_facts.len();
        self.ext_scopes.push(Vec::new());
        self.local_contracts.push(BTreeMap::new());
        self.local_companions.push(BTreeMap::new());
        self.local_field_contracts.push(BTreeMap::new());

        // Local functions are hoisted so siblings can be mutually recursive.
        // A `<-` binding starts a nested rest block; functions after it are
        // hoisted by that block instead.
        for stmt in stmts {
            match stmt {
                StmtAst::Var(decl) if decl.bind => break,
                StmtAst::Fun(fun) if fun.receiver.is_empty() => {
                    self.hoist_local_function(fun);
                }
                _ => {}
            }
        }

        let mut lowered = Vec::new();
        let mut value = None;
        let len = stmts.len();

        for (index, stmt) in stmts.iter().enumerate() {
            let last = index + 1 == len;
            match stmt {
                StmtAst::Var(decl) => {
                    if decl.bind {
                        value = Some(self.lower_bind_stmt(decl, &stmts[index + 1..], span));
                        break;
                    }
                    if decl.pattern.is_some() {
                        let ids = self.lower_var_pattern(decl);
                        lowered.extend(ids);
                        continue;
                    }
                    let id = self.lower_var_decl(decl);
                    if decl.pattern.is_none() && decl.name != "_" {
                        let hir_name = self
                            .local_names
                            .get(&decl.name)
                            .cloned()
                            .unwrap_or_else(|| decl.name.clone());
                        if let Some(term) = self.resolve_term(&decl.value) {
                            self.facts.push(Prop {
                                kind: PropKind::Rel {
                                    op: RelOp::Eq,
                                    lhs: Term::Var(hir_name.clone()),
                                    rhs: term,
                                },
                                span: decl.span,
                            });
                        }
                        let ty = self
                            .locals
                            .get(&decl.name)
                            .copied()
                            .unwrap_or_else(|| self.type_of(id));
                        self.facts.push(Prop {
                            kind: PropKind::TypeOf {
                                term: Term::Var(hir_name),
                                ty,
                            },
                            span: decl.span,
                        });
                    }
                    lowered.push(id);
                }
                StmtAst::Fun(fun) => {
                    if fun.receiver.is_empty() {
                        let decl = self.lower_local_function(fun);
                        lowered.push(decl);
                    } else {
                        let ext = self.register_extension(fun);
                        if let Some(scope) = self.ext_scopes.last_mut() {
                            scope.push(ext.clone());
                        }
                        self.lower_extension(fun, &ext);
                    }
                }
                StmtAst::Axiom {
                    prop,
                    span: prop_span,
                } => {
                    let prop = self.prop_from_ast(prop, *prop_span);
                    let id = self.intern_prop(prop.clone());
                    self.facts.push(prop);
                    let null = self.types.prim(Prim::Null);
                    let expr = self
                        .hir
                        .add_expr(ExprKind::Axiom { prop: id }, null, *prop_span);
                    lowered.push(expr);
                }
                StmtAst::Prove {
                    form,
                    premises,
                    conclusion,
                    span: prove_span,
                } => {
                    let form_prop = form
                        .as_ref()
                        .map(|form| self.prop_from_ast(form, *prove_span));
                    let premise_props: Vec<Prop> = premises
                        .iter()
                        .map(|premise| self.prop_from_ast(premise, *prove_span))
                        .collect();
                    let conclusion_prop = self.prop_from_ast(conclusion, *prove_span);

                    let mut proven = true;
                    if let Some(form_prop) = form_prop.clone() {
                        let named = self.find_theorem(&form_prop);
                        let matched_directly = named.as_ref().is_some_and(|(theorem, renaming)| {
                            let expected = Self::rename_prop_with(&theorem.post, renaming);
                            Self::prop_alpha_eq(&conclusion_prop, &expected)
                        });
                        if matched_directly {
                            let (theorem, _) = named.expect("checked above");
                            for premise in &premise_props {
                                if !verify_goal(
                                    self.types,
                                    self.certificates,
                                    &self.facts,
                                    premise,
                                    None,
                                    self.nat_ty,
                                ) {
                                    proven = false;
                                    self.diags.push(
                                        Diagnostic::error("E-CANNOT-PROVE", "无法证明定理前提")
                                            .with_span(*prove_span),
                                    );
                                }
                            }
                            let _ = theorem;
                        } else if let PropKind::Implies(required, result) = &form_prop.kind {
                            let facts_mark = self.facts.len();
                            self.facts.extend(premise_props.iter().cloned());
                            if !verify_goal(
                                self.types,
                                self.certificates,
                                &self.facts,
                                required,
                                None,
                                self.nat_ty,
                            ) {
                                proven = false;
                                self.diags.push(
                                    Diagnostic::error("E-CANNOT-PROVE", "无法证明形式的前提")
                                        .with_span(*prove_span),
                                );
                            }
                            self.facts.truncate(facts_mark);
                            if !Self::prop_eq_ignore_span(&conclusion_prop, result) {
                                proven = false;
                                self.diags.push(
                                    Diagnostic::error(
                                        "E-THEOREM-CONCLUSION",
                                        "`∴` 后的结论与形式的后件不匹配",
                                    )
                                    .with_span(*prove_span),
                                );
                            }
                        } else if matches!(form_prop.kind, PropKind::Forall { .. })
                            && (named.is_some()
                                || self
                                    .global_facts
                                    .iter()
                                    .any(|fact| Self::prop_alpha_eq(fact, &form_prop)))
                        {
                            // `∵ F ∴ C` where `F` is a universal axiom or a proven
                            // theorem used as a hypothesis: assume `F` (plus the
                            // explicit premises) and prove `C`. This is ordinary
                            // implication introduction and also covers the case
                            // where the goal is an instance of `F`'s conclusion.
                            if crate::prove2::prove_by_universal_instantiation(
                                &form_prop,
                                &premise_props,
                                &conclusion_prop,
                            ) {
                                // The premises spell out the fact's
                                // antecedents, so unification discharges the
                                // step without searching the whole fact set.
                            } else {
                                let facts_mark = self.facts.len();
                                self.facts.push(form_prop.clone());
                                self.facts.extend(premise_props.iter().cloned());
                                if !verify_goal(
                                    self.types,
                                    self.certificates,
                                    &self.facts,
                                    &conclusion_prop,
                                    None,
                                    self.nat_ty,
                                ) {
                                    proven = false;
                                    self.diags.push(
                                        Diagnostic::error(
                                            "E-THEOREM-NOT-FOUND",
                                            "找不到匹配的定理形式，且无法从该形式推出结论",
                                        )
                                        .with_span(*prove_span)
                                        .note(
                                            "`∵ F ∴ C` 会把 `F` 当作假设；若 `F` 是量化的公理，请同时给出足够的具体前提（如 `3 : Nat`）。",
                                        ),
                                    );
                                }
                                self.facts.truncate(facts_mark);
                            }
                        } else if named.is_some()
                            || self
                                .global_facts
                                .iter()
                                .any(|fact| Self::prop_alpha_eq(fact, &form_prop))
                        {
                            // Three-part chain (`∵ form | p1, p2 ∴ q`, SINGLE-EXPR
                            // §6): the form is treated as an implication chain.
                            // Every premise is an obligation, then the
                            // conclusion is proved from the form plus the
                            // premises as hypotheses. The theorem/axiom gate
                            // (proven `@theorem` or a global axiom) still applies.
                            let facts_mark = self.facts.len();
                            self.facts.push(form_prop.clone());
                            let mut premises_ok = true;
                            for premise in &premise_props {
                                if !verify_goal(
                                    self.types,
                                    self.certificates,
                                    &self.facts,
                                    premise,
                                    None,
                                    self.nat_ty,
                                ) {
                                    premises_ok = false;
                                    self.diags.push(
                                        Diagnostic::error("E-CANNOT-PROVE", "无法证明 `∵` 的前提")
                                            .with_span(*prove_span),
                                    );
                                }
                                self.facts.push(premise.clone());
                            }
                            if premises_ok
                                && !verify_goal(
                                    self.types,
                                    self.certificates,
                                    &self.facts,
                                    &conclusion_prop,
                                    None,
                                    self.nat_ty,
                                )
                            {
                                proven = false;
                                self.diags.push(
                                    Diagnostic::error(
                                        "E-THEOREM-NOT-FOUND",
                                        "找不到匹配的定理形式，且无法从该形式推出结论",
                                    )
                                    .with_span(*prove_span)
                                    .note(
                                        "`∵ F | p… ∴ C` 会把 `F` 与前提当作假设；请检查形式是否已证明、前提是否可证。",
                                    ),
                                );
                            } else if !premises_ok {
                                proven = false;
                            }
                            self.facts.truncate(facts_mark);
                        } else {
                            proven = false;
                            self.diags.push(
                                Diagnostic::error("E-THEOREM-NOT-FOUND", "找不到匹配的定理形式")
                                    .with_span(*prove_span)
                                    .note(
                                        "只有已证明的定理或具体公理实例可以作为 `∵` 的形式；未证明的 `@theorem` 不可引用。",
                                    ),
                            );
                        }
                    } else {
                        let facts_mark = self.facts.len();
                        self.facts.extend(premise_props.iter().cloned());
                        if !verify_goal(
                            self.types,
                            self.certificates,
                            &self.facts,
                            &conclusion_prop,
                            None,
                            self.nat_ty,
                        ) {
                            proven = false;
                            self.diags.push(
                                Diagnostic::error("E-CANNOT-PROVE", "无法证明 `∴` 后的结论")
                                    .with_span(*prove_span),
                            );
                        }
                        self.facts.truncate(facts_mark);
                    }

                    let form_id = form_prop
                        .as_ref()
                        .map(|prop| self.intern_prop(prop.clone()));
                    let premise_ids: Vec<PropId> = premise_props
                        .iter()
                        .map(|prop| self.intern_prop(prop.clone()))
                        .collect();
                    let conclusion_id = self.intern_prop(conclusion_prop.clone());
                    let obligation_id = self.record_obligation(
                        ObligationKind::Prove,
                        *prove_span,
                        &conclusion_prop,
                        proven,
                    );
                    if proven {
                        self.assertion_facts.push(conclusion_prop.clone());
                        if !self
                            .facts
                            .iter()
                            .any(|fact| prop_eq_ignore_span(fact, &conclusion_prop))
                        {
                            self.facts.push(conclusion_prop.clone());
                        }
                        self.register_obligation_fact(&conclusion_prop, obligation_id);
                    }
                    lowered.push(self.hir.add_expr(
                        ExprKind::Prove {
                            form: form_id,
                            premises: premise_ids,
                            conclusion: conclusion_id,
                            proven,
                        },
                        self.null_ty,
                        *prove_span,
                    ));
                }
                StmtAst::Assert {
                    conclusion,
                    span: assert_span,
                } => {
                    let conclusion_prop = self.prop_from_ast(conclusion, *assert_span);
                    let proven = self.check_obligation(
                        ObligationKind::Assert,
                        *assert_span,
                        &conclusion_prop,
                    );
                    if !proven {
                        self.diags.push(
                            Diagnostic::error("E-CANNOT-PROVE", "无法证明 `∴` 后的结论")
                                .with_span(*assert_span),
                        );
                    }
                    let conclusion_id = self.intern_prop(conclusion_prop.clone());
                    if proven {
                        self.assertion_facts.push(conclusion_prop.clone());
                        if !self
                            .facts
                            .iter()
                            .any(|fact| prop_eq_ignore_span(fact, &conclusion_prop))
                        {
                            self.facts.push(conclusion_prop.clone());
                        }
                        if let Some(id) = self.obligations.nodes().last().map(|node| node.id) {
                            self.register_obligation_fact(&conclusion_prop, id);
                        }
                    }
                    lowered.push(self.hir.add_expr(
                        ExprKind::Assert {
                            conclusion: conclusion_id,
                            proven,
                        },
                        self.null_ty,
                        *assert_span,
                    ));
                }
                StmtAst::IfProof {
                    cond,
                    then_block,
                    else_block,
                    span: proof_span,
                } => {
                    let cond_prop = self.prop_from_ast(cond, *proof_span);
                    let cond_id = self.intern_prop(cond_prop.clone());
                    let base_mark = self.facts.len();

                    self.facts.push(cond_prop.clone());
                    let then_expr = self.lower_block(then_block, *proof_span, None);
                    let then_facts = std::mem::take(&mut self.last_facts);

                    let (else_expr, else_facts) = if let Some(else_block) = else_block {
                        self.facts.truncate(base_mark);
                        self.facts.push(Prop {
                            kind: PropKind::Not(Box::new(cond_prop.clone())),
                            span: *proof_span,
                        });
                        let expr = self.lower_block(else_block, *proof_span, None);
                        (Some(expr), std::mem::take(&mut self.last_facts))
                    } else {
                        self.facts.truncate(base_mark);
                        self.facts.push(Prop {
                            kind: PropKind::Not(Box::new(cond_prop.clone())),
                            span: *proof_span,
                        });
                        (None, self.facts.clone())
                    };

                    self.facts.truncate(base_mark);
                    let common =
                        Self::common_props(&then_facts, &else_facts, &self.facts[..base_mark]);
                    if common.is_empty() {
                        self.diags.push(Diagnostic {
                            code: "W-NO-COMMON-PROP".to_string(),
                            severity: subl_ir::Severity::Warning,
                            message: "非真即假语句没有共同命题".to_string(),
                            span: Some(*proof_span),
                            notes: Vec::new(),
                        });
                    } else {
                        self.facts.extend(common.iter().cloned());
                    }
                    lowered.push(self.hir.add_expr(
                        ExprKind::ProofIf {
                            condition: cond_id,
                            then_branch: then_expr,
                            else_branch: else_expr,
                            proven: !common.is_empty(),
                        },
                        self.null_ty,
                        *proof_span,
                    ));
                }
                StmtAst::WhenProof {
                    scrutinee,
                    arms,
                    span: proof_span,
                } => {
                    let condition_prop = self.prop_from_ast(scrutinee, *proof_span);
                    let condition_prop = self.desugar_angle_custom(&condition_prop);
                    let condition_id = self.intern_prop(condition_prop.clone());
                    let base_mark = self.facts.len();
                    let mut lowered_arms = Vec::new();
                    let mut common: Option<Vec<Prop>> = None;
                    for arm in arms {
                        let arm_prop = self.prop_from_ast(&arm.condition, arm.span);
                        let arm_prop = self.desugar_angle_custom(&arm_prop);
                        let arm_id = self.intern_prop(arm_prop.clone());
                        self.facts.truncate(base_mark);
                        self.facts.push(arm_prop);
                        let expr = self.lower_block(&arm.body, arm.span, None);
                        let arm_facts = std::mem::take(&mut self.last_facts);
                        common = Some(match common {
                            None => {
                                let base = &self.facts[..base_mark];
                                arm_facts
                                    .into_iter()
                                    .filter(|prop| {
                                        !base.iter().any(|base_prop| {
                                            Self::prop_eq_ignore_span(base_prop, prop)
                                        })
                                    })
                                    .collect()
                            }
                            Some(previous) => {
                                Self::common_props(&previous, &arm_facts, &self.facts[..base_mark])
                            }
                        });
                        lowered_arms.push((arm_id, expr));
                    }
                    self.facts.truncate(base_mark);
                    let common = common.unwrap_or_default();
                    if common.is_empty() {
                        self.diags.push(Diagnostic {
                            code: "W-NO-COMMON-PROP".to_string(),
                            severity: subl_ir::Severity::Warning,
                            message: "分类讨论没有共同命题".to_string(),
                            span: Some(*proof_span),
                            notes: Vec::new(),
                        });
                    } else {
                        self.facts.extend(common.iter().cloned());
                    }
                    lowered.push(self.hir.add_expr(
                        ExprKind::ProofWhen {
                            condition: condition_id,
                            arms: lowered_arms,
                            proven: !common.is_empty(),
                        },
                        self.null_ty,
                        *proof_span,
                    ));
                }
                StmtAst::Witness {
                    bindings,
                    body,
                    span: witness_span,
                } => {
                    let proven_prop = self.witness_prop(bindings, body, *witness_span);
                    let proven = proven_prop.is_some();
                    let conclusion = proven_prop.clone().unwrap_or(Prop {
                        kind: PropKind::True,
                        span: *witness_span,
                    });
                    let conclusion_id = self.intern_prop(conclusion.clone());
                    if let Some(prop) = proven_prop {
                        self.facts.push(prop);
                    }
                    lowered.push(self.hir.add_expr(
                        ExprKind::Assert {
                            conclusion: conclusion_id,
                            proven,
                        },
                        self.null_ty,
                        *witness_span,
                    ));
                }
                StmtAst::Obtain {
                    name,
                    from,
                    target,
                    body,
                    span: obtain_span,
                } => {
                    let from_prop = self.prop_from_ast(from, *obtain_span);
                    let target_prop = self.prop_from_ast(target, *obtain_span);
                    let exists = match &from_prop.kind {
                        PropKind::Exists {
                            name: bound,
                            ty,
                            body,
                        } => Some((bound.clone(), *ty, body.as_ref().clone())),
                        _ => None,
                    };
                    let Some((bound, default_ty, exists_body)) = exists else {
                        self.diags.push(
                            Diagnostic::error(
                                "E-OBTAIN-NOT-EXISTS",
                                "`obtain` 的来源必须是存在命题",
                            )
                            .with_span(*obtain_span),
                        );
                        lowered.push(
                            self.hir
                                .add_expr(ExprKind::Null, self.null_ty, *obtain_span),
                        );
                        continue;
                    };
                    if !verify_goal(
                        self.types,
                        self.certificates,
                        &self.facts,
                        &from_prop,
                        None,
                        self.nat_ty,
                    ) {
                        self.diags.push(
                            Diagnostic::error(
                                "E-OBTAIN-UNPROVEN",
                                "无法证明 `obtain` 的来源存在命题",
                            )
                            .with_span(*obtain_span),
                        );
                    }
                    let mut conjuncts = Vec::new();
                    collect_conjuncts_prop(&exists_body, &mut conjuncts);
                    let mut witness_ty = default_ty;
                    let mut rest = Vec::new();
                    for conjunct in conjuncts {
                        if let PropKind::TypeOf {
                            term: Term::Var(v),
                            ty,
                        } = &conjunct.kind
                        {
                            if v == &bound {
                                witness_ty = *ty;
                                continue;
                            }
                        }
                        rest.push(conjunct);
                    }
                    let Some(rest_prop) = rest.into_iter().reduce(|a, b| Prop {
                        kind: PropKind::And(Box::new(a), Box::new(b)),
                        span: *obtain_span,
                    }) else {
                        self.diags.push(
                            Diagnostic::error("E-OBTAIN-NOT-EXISTS", "存在命题没有可用的主体")
                                .with_span(*obtain_span),
                        );
                        lowered.push(
                            self.hir
                                .add_expr(ExprKind::Null, self.null_ty, *obtain_span),
                        );
                        continue;
                    };
                    if prop_mentions_var(&target_prop, name) {
                        self.diags.push(
                            Diagnostic::error(
                                "E-OBTAIN-TARGET-WITNESS",
                                "目标命题不能提及 `obtain` 的见证",
                            )
                            .with_span(*obtain_span),
                        );
                    }
                    let mut map = BTreeMap::new();
                    map.insert(bound.clone(), Term::Var(name.clone()));
                    let assumed = subst_prop_with(&rest_prop, &map);
                    let type_fact = Prop {
                        kind: PropKind::TypeOf {
                            term: Term::Var(name.clone()),
                            ty: witness_ty,
                        },
                        span: *obtain_span,
                    };
                    let base = self.facts.len();
                    self.facts.push(type_fact);
                    self.facts.push(assumed.clone());
                    // Expose the conjuncts of the eliminated body as separate
                    // facts: nested `obtain` steps and later preconditions then
                    // find them by exact match instead of needing And-elimination
                    // inside the prover.
                    let mut assumed_parts = Vec::new();
                    collect_conjuncts_prop(&assumed, &mut assumed_parts);
                    self.facts.extend(assumed_parts);
                    let previous = self.locals.insert(name.clone(), witness_ty);
                    let _ = self.lower_block(body, *obtain_span, None);
                    let block_facts = std::mem::take(&mut self.last_facts);
                    self.facts.truncate(base);
                    match previous {
                        Some(ty) => {
                            self.locals.insert(name.clone(), ty);
                        }
                        None => {
                            self.locals.remove(name);
                        }
                    }
                    if block_facts
                        .iter()
                        .any(|fact| prop_eq_ignore_span(fact, &target_prop))
                    {
                        self.facts.push(target_prop.clone());
                    } else {
                        self.diags.push(
                            Diagnostic::error(
                                "E-OBTAIN-UNPROVEN-TARGET",
                                "`obtain` 块没有证明目标命题",
                            )
                            .with_span(*obtain_span),
                        );
                    }
                    lowered.push(
                        self.hir
                            .add_expr(ExprKind::Null, self.null_ty, *obtain_span),
                    );
                }
                StmtAst::Strategy {
                    name,
                    prop,
                    occurrence,
                    span: strategy_span,
                } => {
                    let prop = self.prop_from_ast(prop, *strategy_span);
                    let prop = self.desugar_angle_custom(&prop);
                    // Every strategy statement gets a fresh proof budget.
                    // Some strategies (`simp`, `inst`) do not go through
                    // `verify_goal`, so without this reset they would inherit an
                    // already-expired deadline from an earlier goal.
                    crate::prove2::reset_proof_budget();
                    let profile_violation = self.in_kernel_profile()
                        && !crate::strategy::allowed_in_profile(name, true);
                    // Persistent proof cache for strategy statements. The key
                    // includes the strategy name, the proposition and the full
                    // visible fact set.
                    let strategy_cache_key =
                        format!("strategy|{name}|{:?}|{:?}", prop.kind, self.facts);
                    let cached =
                        proof_cache_lookup(self.proof_cache_ns, &strategy_cache_key) == Some(true);
                    let proven = if profile_violation {
                        self.diags.push(
                            Diagnostic::error(
                                "E-STRATEGY-NOT-IN-PROFILE",
                                format!("策略 `#{name}` 不允许在 kernel profile 中使用"),
                            )
                            .with_span(*strategy_span),
                        );
                        false
                    } else if cached {
                        true
                    } else {
                        match name.as_str() {
                            "simp" => crate::prove2::simp_prove_with_facts(&self.facts, &prop),
                            "inst" => crate::prove2::instantiate_prove(
                                self.types,
                                &self.facts,
                                &prop,
                                self.nat_ty,
                            ),
                            "ring" => ring_prove(&prop),
                            "linarith" => linarith_prove(&self.facts, &prop, None, self.nat_ty),
                            "auto" => verify_goal(
                                self.types,
                                self.certificates,
                                &self.facts,
                                &prop,
                                None,
                                self.nat_ty,
                            ),
                            // S1/S2 thin engines: `decide` favors ground computation, `omega`
                            // uses linear arithmetic, `rw` uses definitional rewriting.
                            "rw" => {
                                let rule_ok =
                                    crate::prove2::simp_prove_with_facts(&self.facts, &prop)
                                        || verify_goal(
                                            self.types,
                                            self.certificates,
                                            &self.facts,
                                            &prop,
                                            None,
                                            self.nat_ty,
                                        );
                                let directed = if rule_ok {
                                    if let (
                                        PropKind::Rel {
                                            op: RelOp::Eq,
                                            lhs,
                                            rhs,
                                        },
                                        Some(goal),
                                    ) = (&prop.kind, self.current_goal.as_ref())
                                    {
                                        let rewritten = crate::prove2::rewrite_prop_occurrence(
                                            goal,
                                            lhs,
                                            rhs,
                                            *occurrence,
                                        );
                                        if occurrence.is_some() && rewritten == *goal {
                                            false
                                        } else {
                                            verify_goal(
                                                self.types,
                                                self.certificates,
                                                &self.facts,
                                                &rewritten,
                                                None,
                                                self.nat_ty,
                                            )
                                        }
                                    } else {
                                        false
                                    }
                                } else {
                                    false
                                };
                                if occurrence.is_some() {
                                    directed
                                } else {
                                    directed
                                        || crate::prove2::simp_prove_with_facts(&self.facts, &prop)
                                }
                            }
                            "apply" => {
                                // Explicit fact application only: an alpha-equal
                                // visible fact, or a universal fact whose
                                // conclusion matches the goal. No silent
                                // upgrade to the general search prover.
                                // Compare in desugared form on both sides: the
                                // strategy proposition was already rewritten by
                                // `desugar_angle_custom` (angle `p<a, b>` becomes
                                // `p(a, b) = True`), while visible facts may
                                // still carry the `Custom` angle form.
                                let apply_hit = crate::prove2::prove_by_explicit_application(
                                    &self.facts,
                                    &prop,
                                );
                                // Tautological implication chains (`p → p`,
                                // `p → q → p`) close by introduction only.
                                let tautology = {
                                    let mut tail = &prop;
                                    let mut premises_ok = true;
                                    while let PropKind::Implies(premise, rest) = &tail.kind {
                                        if !Self::prop_eq_ignore_span(premise, rest) {
                                            premises_ok = false;
                                            break;
                                        }
                                        tail = rest;
                                    }
                                    premises_ok && matches!(tail.kind, PropKind::True)
                                };
                                apply_hit
                                    || tautology
                                    || crate::prove2::prove_by_universal_instantiation(
                                        &prop,
                                        &[],
                                        &prop,
                                    )
                            }
                            "decide" => {
                                let simplified =
                                    crate::prove2::simp_prove_with_facts(&self.facts, &prop);
                                if simplified {
                                    true
                                } else if self.in_kernel_profile()
                                    || std::env::var_os("SUBL_KERNEL_DECIDE_STRICT").is_some()
                                {
                                    // Kernel profile: engine isolation. `#decide`
                                    // uses definitional simplification plus bounded
                                    // instantiation only; it never falls back to the
                                    // general search prover.
                                    crate::prove2::point_exists_prove(
                                        self.types,
                                        &self.facts,
                                        &prop,
                                    ) || crate::prove2::point_rel_prove(
                                        self.types,
                                        &self.facts,
                                        &prop,
                                    ) || crate::prove2::instantiate_prove_budgeted(
                                        self.types,
                                        &self.facts,
                                        &prop,
                                        self.nat_ty,
                                        96,
                                    ) || crate::prove2::decide_with_definitions(
                                        self.types,
                                        &self.facts,
                                        &prop,
                                        self.nat_ty,
                                    )
                                } else {
                                    verify_goal(
                                        self.types,
                                        self.certificates,
                                        &self.facts,
                                        &prop,
                                        None,
                                        self.nat_ty,
                                    ) || crate::prove2::decide_with_definitions(
                                        self.types,
                                        &self.facts,
                                        &prop,
                                        self.nat_ty,
                                    )
                                }
                            }
                            "omega" => linarith_prove(&self.facts, &prop, None, self.nat_ty),
                            "cases" => crate::prove2::cases_prove(
                                self.types,
                                &self.facts,
                                &prop,
                                self.nat_ty,
                            ),
                            "induction" => crate::prove2::induct_prove(
                                self.types,
                                &self.facts,
                                &prop,
                                self.nat_ty,
                            ),
                            "contradiction" => {
                                // Prove the goal by explosion: the facts contain
                                // both `p = True` and `p = False` for some term,
                                // or `p` together with `¬p`.
                                let mut atoms: Vec<(String, bool)> = Vec::new();
                                let mut ok = false;
                                for fact in &self.facts {
                                    match &fact.kind {
                                        PropKind::Rel {
                                            op: RelOp::Eq,
                                            lhs,
                                            rhs: Term::Bool(val),
                                        } => {
                                            let key = format!("{lhs:?}");
                                            if atoms.iter().any(|(k, v)| k == &key && *v != *val) {
                                                ok = true;
                                            }
                                            atoms.push((key, *val));
                                        }
                                        PropKind::Not(inner) => {
                                            if self
                                                .facts
                                                .iter()
                                                .any(|f| Self::prop_eq_ignore_span(f, inner))
                                            {
                                                ok = true;
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                                ok || verify_goal(
                                    self.types,
                                    self.certificates,
                                    &self.facts,
                                    &Prop {
                                        kind: PropKind::False,
                                        span: *strategy_span,
                                    },
                                    None,
                                    self.nat_ty,
                                )
                            }
                            "split" => {
                                // `p ∧ q`: every conjunct must hold.
                                fn split_conjuncts(p: &Prop, out: &mut Vec<Prop>) {
                                    match &p.kind {
                                        PropKind::And(l, r) => {
                                            split_conjuncts(l, out);
                                            split_conjuncts(r, out);
                                        }
                                        _ => out.push(p.clone()),
                                    }
                                }
                                let mut parts = Vec::new();
                                split_conjuncts(&prop, &mut parts);
                                parts.iter().all(|part| {
                                    self.facts
                                        .iter()
                                        .any(|f| Self::prop_eq_ignore_span(f, part))
                                        || verify_goal(
                                            self.types,
                                            self.certificates,
                                            &self.facts,
                                            part,
                                            None,
                                            self.nat_ty,
                                        )
                                })
                            }
                            "intro" => match &prop.kind {
                                // `p → q`: assume p, prove q.
                                PropKind::Implies(premise, conclusion) => {
                                    let mark = self.facts.len();
                                    self.facts.push((**premise).clone());
                                    let ok = verify_goal(
                                        self.types,
                                        self.certificates,
                                        &self.facts,
                                        conclusion,
                                        None,
                                        self.nat_ty,
                                    );
                                    self.facts.truncate(mark);
                                    ok
                                }
                                _ => false,
                            },
                            "exact" => self
                                .facts
                                .iter()
                                .any(|fact| Self::prop_alpha_eq(fact, &prop)),
                            "blast" => {
                                let strategies = [
                                    crate::prove2::Strategy::Resolution,
                                    crate::prove2::Strategy::Forward,
                                    crate::prove2::Strategy::Backward,
                                ];
                                strategies.iter().any(|strategy| {
                                    verify_goal_with_strategy(
                                        Some(*strategy),
                                        self.types,
                                        self.certificates,
                                        &self.facts,
                                        &prop,
                                        None,
                                        self.nat_ty,
                                    )
                                })
                            }
                            _ => {
                                self.diags.push(
                                    Diagnostic::error(
                                        "E-STRATEGY-UNKNOWN",
                                        format!("未知策略 `#{name}`"),
                                    )
                                    .with_span(*strategy_span),
                                );
                                false
                            }
                        }
                    };
                    if proven {
                        proof_cache_insert(self.proof_cache_ns, &strategy_cache_key, true);
                    }
                    if !proven && !profile_violation {
                        let note = match name.as_str() {
                            "simp" => Some(
                                "`#simp` 只做字面计算与函数定义展开；涉及量词或假设时请改用 `#auto` / `#induction` / `#cases`。",
                            ),
                            "ring" => Some(
                                "`#ring` 只证明多项式等式；不等式请用 `#linarith`。",
                            ),
                            "linarith" => Some(
                                "`#linarith` 只处理线性算术；非线性或结构性质请用 `#auto` / `#induction`。",
                            ),
                            "cases" => Some(
                                "`#cases` 需要目标形如 `∀ x. (x : T) → P`，且 `T` 是 ADT 或结构体。",
                            ),
                            "induction" => Some(
                                "`#induction` 会尝试 Nat/ADT 归纳与 `∀@P` schema 归纳。",
                            ),
                            "auto" => Some(
                                "自动证明失败时，可先 `#simp` / `#induction` 拆开定义；目标是 ADT/结构体上的 `∀` 时可试 `#cases`。",
                            ),
                            _ => None,
                        };
                        let mut diagnostic = Diagnostic::error(
                            "E-STRATEGY-FAIL",
                            format!("策略 `#{name}` 未能证明命题"),
                        )
                        .with_span(*strategy_span);
                        if let Some(note) = note {
                            diagnostic = diagnostic.note(note);
                        }
                        self.diags.push(diagnostic);
                    }
                    let prop_id = self.intern_prop(prop.clone());
                    if proven {
                        self.strategy_facts.push(prop.clone());
                        self.facts.push(prop);
                    }
                    lowered.push(self.hir.add_expr(
                        ExprKind::Strategy {
                            name: name.clone(),
                            prop: prop_id,
                            proven,
                        },
                        self.null_ty,
                        *strategy_span,
                    ));
                }
                StmtAst::Expr(expr) => {
                    let id = if last {
                        self.expr_expected(expr, expected)
                    } else {
                        self.expr(expr)
                    };
                    if last {
                        value = Some(id);
                    } else {
                        lowered.push(id);
                    }
                }
            }
        }

        let mut block_value = value;
        let mut tail = match block_value {
            Some(expr) => expr,
            None => self.null_expr(span),
        };
        let mut io_count = 0usize;
        let mut kept = Vec::new();
        let sequence_io = self.do_depth > 0;

        for id in lowered.into_iter().rev() {
            let ty = self.type_of(id);
            if matches!(self.types.get(ty), Type::Io(_)) {
                if sequence_io {
                    io_count += 1;
                    let rest = self.ensure_io(tail, span);
                    let rest_ty = self.type_of(rest);
                    tail = self
                        .hir
                        .add_expr(ExprKind::Then { first: id, rest }, rest_ty, span);
                } else {
                    let stmt_span = self.hir.expr(id).span;
                    self.diags.push(Diagnostic {
                        code: "W-UNUSED-IO".to_string(),
                        severity: subl_ir::Severity::Warning,
                        message:
                            "该 `IO` 动作没有连接到块的结果，不会被执行；如需顺序执行请使用 `do { ... }`"
                                .to_string(),
                        span: Some(stmt_span),
                        notes: Vec::new(),
                    });
                }
            } else {
                kept.push(id);
            }
        }
        kept.reverse();
        let lowered = kept;

        let ty = if io_count > 0 {
            block_value = Some(tail);
            self.type_of(tail)
        } else {
            match block_value {
                Some(expr) => self.type_of(expr),
                None => self.null_ty,
            }
        };

        self.ext_scopes.pop();
        self.local_contracts.pop();
        self.local_companions.pop();
        self.local_field_contracts.pop();
        self.last_facts = self.facts.clone();
        self.last_local_names = self.local_names.clone();
        self.last_assertions = self.assertion_facts[assertion_mark..].to_vec();
        self.assertion_facts.truncate(assertion_mark);
        self.locals = saved;
        self.local_names = saved_names;
        self.facts.truncate(facts_mark);
        self.hir.add_expr(
            ExprKind::Block {
                stmts: lowered,
                value: block_value,
            },
            ty,
            span,
        )
    }

    fn ensure_io(&mut self, expr: ExprId, span: subl_ir::Span) -> ExprId {
        let ty = self.type_of(expr);
        if matches!(self.types.get(ty), Type::Io(_)) {
            expr
        } else {
            let io_ty = self.types.io(ty);
            self.hir
                .add_expr(ExprKind::Pure { value: expr }, io_ty, span)
        }
    }

    fn null_expr(&mut self, span: subl_ir::Span) -> ExprId {
        let null = self.types.prim(Prim::Null);
        self.hir.add_expr(ExprKind::Null, null, span)
    }

    fn union_member_defs(&self, ty: TypeId) -> Option<Vec<DefId>> {
        match self.types.get(ty) {
            Type::Named { def, .. } => {
                let union = self.types.union_def(*def)?;
                Some(
                    union
                        .members
                        .iter()
                        .filter_map(|member| type_head_def(self.types, *member))
                        .collect(),
                )
            }
            Type::Union(members) => Some(
                members
                    .iter()
                    .filter_map(|member| type_head_def(self.types, *member))
                    .collect(),
            ),
            _ => None,
        }
    }

    fn union_members_of(&mut self, ty: TypeId) -> Vec<TypeId> {
        match self.types.get(ty).clone() {
            Type::Named { def, args } => {
                if let Some(union) = self.types.union_def(def).cloned() {
                    let subst = union_substitution(self.types, &args, &BTreeMap::new());
                    union
                        .members
                        .iter()
                        .map(|member| self.substitute(*member, &subst))
                        .collect()
                } else {
                    vec![ty]
                }
            }
            Type::Union(members) => members,
            _ => vec![ty],
        }
    }

    fn pattern_branch_prop(
        &mut self,
        pattern: &PatternAst,
        scrutinee: &ExprAst,
        scrutinee_ty: TypeId,
        span: subl_ir::Span,
    ) -> Option<Prop> {
        if matches!(pattern, PatternAst::Wild) {
            return Some(Prop {
                kind: PropKind::True,
                span,
            });
        }
        let term = self.resolve_term(scrutinee)?;
        match pattern {
            PatternAst::Nat(value) => Some(Prop {
                kind: PropKind::Rel {
                    op: RelOp::Eq,
                    lhs: term,
                    rhs: Term::Nat(*value),
                },
                span,
            }),
            PatternAst::Str(value) => Some(Prop {
                kind: PropKind::Rel {
                    op: RelOp::Eq,
                    lhs: term,
                    rhs: Term::Str(value.clone()),
                },
                span,
            }),
            PatternAst::Bool(value) => Some(Prop {
                kind: PropKind::Rel {
                    op: RelOp::Eq,
                    lhs: term,
                    rhs: Term::Bool(*value),
                },
                span,
            }),
            PatternAst::Name(name) => match self.resolve_struct(name) {
                Some(info) if info.opaque => {
                    self.diags.push(
                        Diagnostic::error(
                            "E-OPAQUE-NO-PATTERN",
                            format!("不透明类型 `{name}` 不能作为模式"),
                        )
                        .with_span(span),
                    );
                    None
                }
                Some(info) => {
                    let ty = self.narrowed_member_type(scrutinee_ty, info.def)?;
                    Some(Prop {
                        kind: PropKind::TypeOf { term, ty },
                        span,
                    })
                }
                None => Some(Prop {
                    kind: PropKind::True,
                    span,
                }),
            },
            PatternAst::Is { name, .. } => {
                if let Some(info) = self.resolve_struct(name) {
                    if info.opaque {
                        self.diags.push(
                            Diagnostic::error(
                                "E-OPAQUE-NO-PATTERN",
                                format!("不透明类型 `{name}` 不能作为模式"),
                            )
                            .with_span(span),
                        );
                        return None;
                    }
                    let ty = self.narrowed_member_type(scrutinee_ty, info.def)?;
                    Some(Prop {
                        kind: PropKind::TypeOf { term, ty },
                        span,
                    })
                } else {
                    let ty = self.resolve_value_type_name(name)?;
                    Some(Prop {
                        kind: PropKind::TypeOf { term, ty },
                        span,
                    })
                }
            }
            _ => None,
        }
    }

    fn join_branch_types(&mut self, types: &[TypeId]) -> TypeId {
        normalize_union(self.types, types.to_vec())
    }

    /// Whether a value of function type can flow into `expected`. Used to give
    /// a targeted diagnostic when `-> { ... }` was meant as a block (`:>`).
    fn expected_accepts_function(&self, expected: Option<TypeId>) -> bool {
        let Some(ty) = expected else {
            return true;
        };
        match self.types.get(ty) {
            Type::Fun { .. } | Type::Forall { .. } | Type::Prim(Prim::Any) | Type::Param(_) => true,
            Type::Contract { base, .. } => self.expected_accepts_function(Some(*base)),
            Type::Union(members) => members
                .iter()
                .any(|member| self.expected_accepts_function(Some(*member))),
            _ => false,
        }
    }

    /// Given an expected union type and a constructor definition, return the
    /// union member specialised with the expected type arguments.
    fn expected_member_type(&mut self, expected: TypeId, member_def: DefId) -> Option<TypeId> {
        match self.types.get(expected).clone() {
            Type::Named { def, args } => {
                let union = self.types.union_def(def)?.clone();
                let member = *union
                    .members
                    .iter()
                    .find(|member| type_head_def(self.types, **member) == Some(member_def))?;
                let subst = union_substitution(self.types, &args, &BTreeMap::new());
                Some(self.substitute(member, &subst))
            }
            Type::Union(members) => {
                let member = *members
                    .iter()
                    .find(|member| type_head_def(self.types, **member) == Some(member_def))?;
                Some(member)
            }
            _ => None,
        }
    }

    fn lower_when(
        &mut self,
        scrutinee: &ExprAst,
        arms: &[ArmAst],
        span: subl_ir::Span,
        expected: Option<TypeId>,
    ) -> ExprId {
        let scrutinee_id = self.expr(scrutinee);
        let scrutinee_ty = self.type_of(scrutinee_id);

        let union_members = self.union_member_defs(scrutinee_ty);
        let scrutinee_struct = self.types.struct_of_type(scrutinee_ty).map(|def| def.id);

        let mut covered: BTreeSet<DefId> = BTreeSet::new();
        let mut has_wild = false;
        let mut bool_true = false;
        let mut bool_false = false;
        let mut lowered = Vec::new();
        let mut result_ty: Option<TypeId> = None;
        let mut body_types: Vec<TypeId> = Vec::new();
        let outer_len = self.facts.len();
        let mut branch_props: Vec<Prop> = Vec::new();
        let mut type_coverage: Vec<TypeId> = Vec::new();

        for arm in arms {
            if arm.guard.is_none() {
                match &arm.pattern {
                    PatternAst::Bool(true) => bool_true = true,
                    PatternAst::Bool(false) => bool_false = true,
                    _ => {}
                }
            }
            if let PatternAst::Is { name, bindings } = &arm.pattern {
                if bindings.is_empty() && self.resolve_struct(name).is_none() {
                    if let Some(ty) = self.resolve_value_type_name(name) {
                        type_coverage.push(ty);
                    }
                }
            }
            if let PatternAst::IsTuple { parts } = &arm.pattern {
                let mut type_items = Vec::new();
                let mut is_type = parts.len() >= 2;
                for part in parts {
                    match part {
                        BindPatternAst::Name { name, ty: None } => {
                            match self.resolve_value_type_name(name) {
                                Some(ty) => type_items.push(ty),
                                None => {
                                    is_type = false;
                                    break;
                                }
                            }
                        }
                        _ => {
                            is_type = false;
                            break;
                        }
                    }
                }
                if is_type {
                    let ty = self.types.intern(Type::Tuple(type_items));
                    type_coverage.push(ty);
                } else if matches!(self.types.get(scrutinee_ty), Type::Tuple(_)) {
                    type_coverage.push(scrutinee_ty);
                }
            }
            self.facts.truncate(outer_len);
            for previous in &branch_props {
                self.facts.push(Prop {
                    kind: PropKind::Not(Box::new(previous.clone())),
                    span: arm.span,
                });
            }
            let saved = self.locals.clone();
            let saved_names = self.local_names.clone();
            let has_wild_before = has_wild;
            let pattern = self.lower_pattern(
                &arm.pattern,
                scrutinee_ty,
                &mut covered,
                &mut has_wild,
                arm.span,
            );
            // A guarded wildcard/binding does not cover the remaining cases.
            if arm.guard.is_some() && !has_wild_before {
                has_wild = false;
            }

            let mut branch_prop =
                self.pattern_branch_prop(&arm.pattern, scrutinee, scrutinee_ty, arm.span);
            let mut guard_id = None;
            if let Some(guard) = &arm.guard {
                let id = self.expr(guard);
                guard_id = Some(id);
                self.expect_ty(
                    self.type_of(id),
                    self.bool_ty,
                    guard.span,
                    "分支守卫必须是 `Bool`",
                );
                let guard_prop = self.bool_prop(guard);
                branch_prop = Some(match branch_prop {
                    Some(pattern_prop) => Prop {
                        kind: PropKind::And(Box::new(pattern_prop), Box::new(guard_prop)),
                        span: arm.span,
                    },
                    None => guard_prop,
                });
            }
            if let Some(prop) = &branch_prop {
                self.facts.push(prop.clone());
                branch_props.push(prop.clone());
            }
            if let PatternAst::Is { name, bindings } = &arm.pattern {
                if let Some(info) = self.resolve_struct(name) {
                    let mut field_map: BTreeMap<String, Term> = BTreeMap::new();
                    for (binding, field) in bindings.iter().zip(info.fields.iter()) {
                        let source = bind_pattern_name(binding);
                        if source != "_" {
                            let hir = self
                                .local_names
                                .get(source)
                                .cloned()
                                .unwrap_or_else(|| source.to_string());
                            field_map.insert(field.name.clone(), Term::Var(hir));
                        }
                    }
                    let type_args = self.pattern_member_args(scrutinee_ty, info.def);
                    let type_subst: BTreeMap<u32, TypeId> = type_args
                        .iter()
                        .enumerate()
                        .map(|(index, ty)| (index as u32, *ty))
                        .collect();
                    let companion = Prop {
                        kind: PropKind::Companion {
                            name: name.clone(),
                            type_args: type_args.clone(),
                            args: bindings
                                .iter()
                                .filter_map(|binding| {
                                    let source = bind_pattern_name(binding);
                                    (source != "_").then(|| {
                                        Term::Var(
                                            self.local_names
                                                .get(source)
                                                .cloned()
                                                .unwrap_or_else(|| source.to_string()),
                                        )
                                    })
                                })
                                .collect(),
                        },
                        span: arm.span,
                    };
                    self.facts.push(companion.clone());
                    for pre in &info.pre {
                        let post = subst_prop_with(pre, &field_map);
                        self.facts.push(Prop {
                            kind: PropKind::Implies(Box::new(companion.clone()), Box::new(post)),
                            span: arm.span,
                        });
                    }
                    for (binding, field) in bindings.iter().zip(info.fields.iter()) {
                        let source = bind_pattern_name(binding);
                        if source == "_" {
                            continue;
                        }
                        let term = Term::Var(
                            self.local_names
                                .get(source)
                                .cloned()
                                .unwrap_or_else(|| source.to_string()),
                        );
                        let field_ty = self.substitute(field.ty, &type_subst);
                        let field_companion = Prop {
                            kind: PropKind::Companion {
                                name: format!("{name}.{}", field.name),
                                type_args: type_args.clone(),
                                args: vec![term.clone()],
                            },
                            span: arm.span,
                        };
                        self.facts.push(field_companion.clone());
                        self.facts.push(Prop {
                            kind: PropKind::Implies(
                                Box::new(field_companion),
                                Box::new(Prop {
                                    kind: PropKind::TypeOf { term, ty: field_ty },
                                    span: arm.span,
                                }),
                            ),
                            span: arm.span,
                        });
                    }
                }
            }

            let narrowed_ty = match &pattern {
                Pattern::Ctor(def) | Pattern::Is { def, .. } => {
                    self.narrowed_member_type(scrutinee_ty, *def)
                }
                Pattern::IsType(ty) => Some(*ty),
                _ => None,
            };
            if let (ExprKindAst::Var(variable), Some(narrowed_ty)) = (&scrutinee.kind, narrowed_ty)
            {
                self.locals.insert(variable.clone(), narrowed_ty);
            }

            if matches!(arm.body.kind, ExprKindAst::Lambda { params: None, .. })
                && !self.expected_accepts_function(expected)
            {
                let expected_text = expected
                    .map(|ty| type_label(self.types, self.symbols, ty))
                    .unwrap_or_else(|| "非函数类型".to_string());
                self.diags.push(Diagnostic {
                    code: "W-ARROW-BLOCK".to_string(),
                    severity: subl_ir::Severity::Warning,
                    message: format!(
                        "`->` 后的 `{{ ... }}` 被解析为 lambda，但这里期望 `{expected_text}`；如果要写语句块请使用 `:>`"
                    ),
                    span: Some(arm.body.span),
                    notes: vec![
                        "块分支语法是 `pattern :> { ... }`，`-> { ... }` 是零参 lambda".to_string(),
                    ],
                });
            }
            let body = self.expr_expected(&arm.body, expected);
            let body = self.align_to_expected(body, expected, arm.span);
            let body_ty = self.type_of(body);
            body_types.push(body_ty);

            result_ty = Some(match result_ty {
                None => body_ty,
                Some(previous) => unify(self.types, previous, body_ty).unwrap_or(previous),
            });

            self.locals = saved;
            self.local_names = saved_names;
            lowered.push(Arm {
                pattern,
                guard: guard_id,
                body,
                span: arm.span,
            });
        }

        if let Some(expected_ty) = expected {
            if body_types
                .iter()
                .all(|body_ty| is_subtype(self.types, *body_ty, expected_ty))
            {
                result_ty = Some(expected_ty);
            }
        }

        self.facts.truncate(outer_len);
        let scrutinee_is_bool = matches!(self.types.get(scrutinee_ty), Type::Prim(Prim::Bool));
        let mut exhaustive = has_wild || (scrutinee_is_bool && bool_true && bool_false);
        if !exhaustive {
            exhaustive = match &union_members {
                Some(_) => {
                    let members = self.union_members_of(scrutinee_ty);
                    members.iter().all(|member| {
                        let by_ctor = type_head_def(self.types, *member)
                            .map(|def| covered.contains(&def))
                            .unwrap_or(false);
                        by_ctor
                            || type_coverage
                                .iter()
                                .any(|branch| is_subtype(self.types, *member, *branch))
                    })
                }
                None => {
                    let by_ctor = scrutinee_struct
                        .map(|def| covered.contains(&def))
                        .unwrap_or(false);
                    by_ctor
                        || type_coverage
                            .iter()
                            .any(|branch| is_subtype(self.types, scrutinee_ty, *branch))
                }
            };
        }
        // For primitive scrutinees (notably Bool and guarded Nat patterns) fall
        // back to the prover: the branch conditions' disjunction is exhaustive
        // exactly when it is provably true.
        if !exhaustive && matches!(self.types.get(scrutinee_ty), Type::Prim(_)) {
            let mut iter = branch_props.iter().cloned();
            if let Some(mut disjunction) = iter.next() {
                for prop in iter {
                    disjunction = Prop {
                        kind: PropKind::Or(Box::new(disjunction), Box::new(prop)),
                        span,
                    };
                }
                if prove_with_types(self.types, &self.facts, &disjunction, None, self.nat_ty) {
                    exhaustive = true;
                }
            }
        }
        if !exhaustive {
            self.diags.push(
                Diagnostic::error("E-NOT-EXHAUSTIVE", "`when` 没有覆盖所有可能分支")
                    .with_span(span),
            );
        } else if !has_wild && branch_props.len() > 1 {
            let mut iter = branch_props.iter().cloned();
            if let Some(mut disjunction) = iter.next() {
                for prop in iter {
                    disjunction = Prop {
                        kind: PropKind::Or(Box::new(disjunction), Box::new(prop)),
                        span,
                    };
                }
                self.facts.push(disjunction);
            }
        }

        let ty = if let Some(expected_ty) = expected {
            if body_types
                .iter()
                .all(|body_ty| is_subtype(self.types, *body_ty, expected_ty))
            {
                expected_ty
            } else if exhaustive {
                self.join_branch_types(&body_types)
            } else {
                result_ty.unwrap_or(self.null_ty)
            }
        } else if exhaustive {
            self.join_branch_types(&body_types)
        } else {
            result_ty.unwrap_or(self.null_ty)
        };
        self.hir.add_expr(
            ExprKind::When {
                scrutinee: scrutinee_id,
                arms: lowered,
            },
            ty,
            span,
        )
    }

    fn lower_pattern(
        &mut self,
        pattern: &PatternAst,
        scrutinee_ty: TypeId,
        covered: &mut BTreeSet<DefId>,
        has_wild: &mut bool,
        span: subl_ir::Span,
    ) -> Pattern {
        match pattern {
            PatternAst::Wild => {
                *has_wild = true;
                Pattern::Wild
            }
            PatternAst::Name(name) => {
                if let Some(info) = self.resolve_struct(name) {
                    if info.opaque {
                        self.diags.push(
                            Diagnostic::error(
                                "E-OPAQUE-NO-PATTERN",
                                format!("不透明类型 `{name}` 不能作为模式"),
                            )
                            .with_span(span),
                        );
                        return Pattern::Wild;
                    }
                    if !info.fields.is_empty() {
                        self.diags.push(
                            Diagnostic::error(
                                "E-PATTERN-ARITY",
                                format!("构造子 `{name}` 需要解构字段"),
                            )
                            .with_span(span),
                        );
                    }
                    self.check_pattern_member(info.def, scrutinee_ty, span);
                    covered.insert(info.def);
                    Pattern::Ctor(info.def)
                } else {
                    *has_wild = true;
                    self.locals.insert(name.clone(), scrutinee_ty);
                    Pattern::Bind(name.clone())
                }
            }
            PatternAst::Is { name, bindings } => {
                let Some(info) = self.resolve_struct(name) else {
                    if bindings.is_empty() {
                        if let Some(ty) = self.resolve_value_type_name(name) {
                            let is_union = self.union_member_defs(scrutinee_ty).is_some();
                            if is_union {
                                let covers_member = self
                                    .union_members_of(scrutinee_ty)
                                    .iter()
                                    .any(|member| is_subtype(self.types, *member, ty));
                                if !covers_member {
                                    self.diags.push(
                                        Diagnostic::error(
                                            "E-PATTERN-TYPE",
                                            format!("`{name}` 不是该联合类型的成员"),
                                        )
                                        .with_span(span),
                                    );
                                }
                            }
                            return Pattern::IsType(ty);
                        }
                    }
                    self.diags.push(
                        Diagnostic::error("E-TYPE-UNKNOWN", format!("未知构造子 `{name}`"))
                            .with_span(span),
                    );
                    return Pattern::Wild;
                };

                if info.opaque {
                    self.diags.push(
                        Diagnostic::error(
                            "E-OPAQUE-NO-PATTERN",
                            format!("不透明类型 `{name}` 不能作为模式"),
                        )
                        .with_span(span),
                    );
                    return Pattern::Wild;
                }

                if bindings.len() != info.fields.len() {
                    self.diags.push(
                        Diagnostic::error(
                            "E-PATTERN-ARITY",
                            format!(
                                "`{name}` 有 {} 个字段，模式绑定了 {} 个",
                                info.fields.len(),
                                bindings.len()
                            ),
                        )
                        .with_span(span),
                    );
                }

                let mut lowered = Vec::new();
                let mut seen_bindings = BTreeSet::new();
                if bindings.iter().any(bind_pattern_has_type) {
                    self.diags.push(
                        Diagnostic::error(
                            "E-DESTRUCTURE-TYPE",
                            "结构体解构不能写组件类型；请直接写 `is Point(a, b)`",
                        )
                        .with_span(span),
                    );
                }
                let args = self.pattern_member_args(scrutinee_ty, info.def);
                let subst: BTreeMap<u32, TypeId> = args
                    .iter()
                    .enumerate()
                    .map(|(index, ty)| (index as u32, *ty))
                    .collect();
                for (binding, field) in bindings.iter().zip(info.fields.iter()) {
                    let ty = self.substitute(field.ty, &subst);
                    let source = bind_pattern_name(binding);
                    if source != "_" {
                        if !seen_bindings.insert(source.to_string()) {
                            self.diags.push(
                                Diagnostic::error(
                                    "E-DUPLICATE-PATTERN-BINDING",
                                    format!("模式绑定 `{source}` 重复"),
                                )
                                .with_span(span),
                            );
                        }
                        let hir = self.fresh_local_name(source);
                        self.locals.insert(source.to_string(), ty);
                        self.local_names.insert(source.to_string(), hir.clone());
                        lowered.push(Binding { name: hir, ty });
                    } else {
                        lowered.push(Binding {
                            name: "_".to_string(),
                            ty,
                        });
                    }
                }

                self.check_pattern_member(info.def, scrutinee_ty, span);
                covered.insert(info.def);
                Pattern::Is {
                    def: info.def,
                    bindings: lowered,
                }
            }
            PatternAst::IsTuple { parts } => {
                let mut type_items = Vec::new();
                let mut is_type = parts.len() >= 2;
                for part in parts {
                    match part {
                        BindPatternAst::Name { name, ty: None } => {
                            match self.resolve_value_type_name(name) {
                                Some(ty) => type_items.push(ty),
                                None => {
                                    is_type = false;
                                    break;
                                }
                            }
                        }
                        _ => {
                            is_type = false;
                            break;
                        }
                    }
                }
                if is_type {
                    return Pattern::IsType(self.types.intern(Type::Tuple(type_items)));
                }
                let tuple_ty = match self.types.get(scrutinee_ty).clone() {
                    Type::Tuple(_) => Some(scrutinee_ty),
                    Type::Named { def, args } => {
                        if let Some(union) = self.types.union_def(def).cloned() {
                            let subst = union_substitution(self.types, &args, &BTreeMap::new());
                            union.members.iter().find_map(|member| {
                                let member = self.substitute(*member, &subst);
                                matches!(self.types.get(member), Type::Tuple(_)).then_some(member)
                            })
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                let Some(tuple_ty) = tuple_ty else {
                    self.diags.push(
                        Diagnostic::error("E-DESTRUCTURE-TYPE", "只能解构元组").with_span(span),
                    );
                    *has_wild = true;
                    return Pattern::Wild;
                };
                let Type::Tuple(items) = self.types.get(tuple_ty).clone() else {
                    *has_wild = true;
                    return Pattern::Wild;
                };
                if parts.len() != items.len() {
                    self.diags.push(
                        Diagnostic::error(
                            "E-DESTRUCTURE-ARITY",
                            format!(
                                "元组有 {} 个组件，模式绑定了 {} 个",
                                items.len(),
                                parts.len()
                            ),
                        )
                        .with_span(span),
                    );
                }
                let mut lowered = Vec::new();
                let mut seen = BTreeSet::new();
                for (index, part) in parts.iter().enumerate() {
                    let ty = items.get(index).copied().unwrap_or(self.null_ty);
                    if let BindPatternAst::Name {
                        ty: Some(annotation),
                        ..
                    } = part
                    {
                        let expected = resolve_type_in(
                            self.types,
                            self.type_names,
                            &self.current_module,
                            &self.type_params_map,
                            annotation,
                            self.diags,
                        );
                        if !is_subtype(self.types, ty, expected)
                            && !is_subtype(self.types, expected, ty)
                        {
                            self.diags.push(
                                Diagnostic::error(
                                    "E-TYPE-MISMATCH",
                                    "模式绑定类型与元组组件类型不一致",
                                )
                                .with_span(span),
                            );
                        }
                    }
                    let source = bind_pattern_name(part);
                    if source != "_" {
                        if !seen.insert(source.to_string()) {
                            self.diags.push(
                                Diagnostic::error(
                                    "E-DUPLICATE-PATTERN-BINDING",
                                    format!("模式绑定 `{source}` 重复"),
                                )
                                .with_span(span),
                            );
                        }
                        let hir = self.fresh_local_name(source);
                        self.locals.insert(source.to_string(), ty);
                        self.local_names.insert(source.to_string(), hir.clone());
                        lowered.push(Binding { name: hir, ty });
                    } else {
                        lowered.push(Binding {
                            name: "_".to_string(),
                            ty,
                        });
                    }
                }
                Pattern::Tuple { bindings: lowered }
            }
            PatternAst::Nat(value) => {
                if !is_numeric(self.types, scrutinee_ty) {
                    self.diags.push(
                        Diagnostic::error("E-PATTERN-TYPE", "数值模式只能匹配数值类型")
                            .with_span(span),
                    );
                }
                Pattern::LitNat(*value)
            }
            PatternAst::Str(value) => {
                if scrutinee_ty != self.str_ty {
                    self.diags.push(
                        Diagnostic::error("E-PATTERN-TYPE", "字符串模式只能匹配 `Str`")
                            .with_span(span),
                    );
                }
                Pattern::LitStr(value.clone())
            }
            PatternAst::Bool(value) => {
                if scrutinee_ty != self.bool_ty {
                    self.diags.push(
                        Diagnostic::error("E-PATTERN-TYPE", "布尔模式只能匹配 `Bool`")
                            .with_span(span),
                    );
                }
                Pattern::LitBool(*value)
            }
        }
    }

    fn narrowed_member_type(&mut self, scrutinee_ty: TypeId, member_def: DefId) -> Option<TypeId> {
        match self.types.get(scrutinee_ty).clone() {
            Type::Named { def, args } => {
                if def == member_def {
                    return Some(scrutinee_ty);
                }
                if let Some(union) = self.types.union_def(def).cloned() {
                    let union_subst: BTreeMap<u32, TypeId> = args
                        .iter()
                        .enumerate()
                        .map(|(index, arg)| (index as u32, *arg))
                        .collect();
                    for member in &union.members {
                        if type_head_def(self.types, *member) == Some(member_def) {
                            return Some(self.substitute(*member, &union_subst));
                        }
                    }
                }
                self.types.type_of_def(member_def)
            }
            Type::Union(members) => {
                for member in members {
                    if type_head_def(self.types, member) == Some(member_def) {
                        return Some(member);
                    }
                }
                self.types.type_of_def(member_def)
            }
            _ => self.types.type_of_def(member_def),
        }
    }

    fn pattern_member_args(&mut self, scrutinee_ty: TypeId, member_def: DefId) -> Vec<TypeId> {
        let Type::Named { def, args } = self.types.get(scrutinee_ty).clone() else {
            return Vec::new();
        };
        if def == member_def {
            return args;
        }
        let Some(union) = self.types.union_def(def).cloned() else {
            return Vec::new();
        };
        let union_subst: BTreeMap<u32, TypeId> = args
            .iter()
            .enumerate()
            .map(|(index, arg)| (index as u32, *arg))
            .collect();
        for member in &union.members {
            if type_head_def(self.types, *member) == Some(member_def) {
                let member_ty = self.substitute(*member, &union_subst);
                return self.type_args_of(member_ty);
            }
        }
        Vec::new()
    }

    fn check_pattern_member(&mut self, def: DefId, scrutinee_ty: TypeId, span: subl_ir::Span) {
        if let Type::Named {
            def: scrutinee_def, ..
        } = self.types.get(scrutinee_ty)
        {
            if *scrutinee_def == def {
                return;
            }
            if let Some(union) = self.types.union_def(*scrutinee_def) {
                if union
                    .members
                    .iter()
                    .any(|member| type_head_def(self.types, *member) == Some(def))
                {
                    return;
                }
            }
        }

        let Some(member_ty) = self.types.type_of_def(def) else {
            return;
        };
        if scrutinee_ty != member_ty && !is_subtype(self.types, member_ty, scrutinee_ty) {
            self.diags.push(
                Diagnostic::error("E-PATTERN-TYPE", "该构造子不属于被匹配的类型").with_span(span),
            );
        }
    }

    fn binop_type(
        &mut self,
        op: BinOp,
        lhs: TypeId,
        rhs: TypeId,
        span: subl_ir::Span,
        expected: Option<TypeId>,
    ) -> TypeId {
        match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul => {
                if is_numeric(self.types, lhs) && is_numeric(self.types, rhs) {
                    match unify(self.types, lhs, rhs) {
                        Some(ty) => ty,
                        None => {
                            self.diags.push(
                                Diagnostic::error("E-TYPE-MISMATCH", "算术运算两侧类型不一致")
                                    .with_span(span),
                            );
                            lhs
                        }
                    }
                } else {
                    self.diags.push(
                        Diagnostic::error("E-TYPE-MISMATCH", "算术运算需要数值操作数")
                            .with_span(span),
                    );
                    lhs
                }
            }
            BinOp::Div => {
                if !(is_numeric(self.types, lhs) && is_numeric(self.types, rhs)) {
                    self.diags.push(
                        Diagnostic::error("E-TYPE-MISMATCH", "除法需要数值操作数").with_span(span),
                    );
                    return lhs;
                }
                let unified = match unify(self.types, lhs, rhs) {
                    Some(ty) => ty,
                    None => {
                        self.diags.push(
                            Diagnostic::error("E-TYPE-MISMATCH", "除法两侧类型不一致")
                                .with_span(span),
                        );
                        lhs
                    }
                };
                let expected_prim = expected.and_then(|ty| match self.types.get(ty) {
                    Type::Prim(prim) => Some(*prim),
                    _ => None,
                });
                match (expected_prim, self.types.get(unified).clone()) {
                    (Some(Prim::Rat), _) => self.rat_ty,
                    (Some(Prim::Nat), Type::Prim(Prim::Nat)) => self.nat_ty,
                    (Some(Prim::Nat), _) => self.rat_ty,
                    (Some(Prim::Int), Type::Prim(Prim::Nat) | Type::Prim(Prim::Int)) => unified,
                    _ => self.rat_ty,
                }
            }
            BinOp::Mod => {
                if !(is_numeric(self.types, lhs) && is_numeric(self.types, rhs)) {
                    self.diags.push(
                        Diagnostic::error("E-TYPE-MISMATCH", "取模需要 `Nat` 或 `Int` 操作数")
                            .with_span(span),
                    );
                    return self.nat_ty;
                }
                let unified = match unify(self.types, lhs, rhs) {
                    Some(ty) => ty,
                    None => {
                        self.diags.push(
                            Diagnostic::error("E-TYPE-MISMATCH", "取模两侧类型不一致")
                                .with_span(span),
                        );
                        lhs
                    }
                };
                if matches!(self.types.get(unified), Type::Prim(Prim::Rat)) {
                    self.diags.push(
                        Diagnostic::error(
                            "E-TYPE-MISMATCH",
                            "`%` 只支持 `Nat` / `Int`；有理数请显式取整",
                        )
                        .with_span(span),
                    );
                    return self.nat_ty;
                }
                unified
            }
            BinOp::Eq | BinOp::Ne => {
                if unify(self.types, lhs, rhs).is_none() {
                    self.diags.push(
                        Diagnostic::error("E-TYPE-MISMATCH", "比较两侧类型不一致").with_span(span),
                    );
                }
                self.bool_ty
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                if !(is_numeric(self.types, lhs) && is_numeric(self.types, rhs)) {
                    self.diags.push(
                        Diagnostic::error("E-TYPE-MISMATCH", "大小比较需要数值操作数")
                            .with_span(span),
                    );
                }
                self.bool_ty
            }
            BinOp::And | BinOp::Or => {
                self.expect_ty(lhs, self.bool_ty, span, "逻辑运算需要 `Bool`");
                self.expect_ty(rhs, self.bool_ty, span, "逻辑运算需要 `Bool`");
                self.bool_ty
            }
        }
    }

    fn expect_ty(&mut self, actual: TypeId, expected: TypeId, span: subl_ir::Span, message: &str) {
        if !is_subtype(self.types, actual, expected) {
            self.diags
                .push(Diagnostic::error("E-TYPE-MISMATCH", message).with_span(span));
        }
    }

    fn type_of(&self, id: ExprId) -> TypeId {
        self.hir.expr(id).ty
    }

    fn type_args_of(&self, ty: TypeId) -> Vec<TypeId> {
        match self.types.get(ty) {
            Type::Named { args, .. } => args.clone(),
            _ => Vec::new(),
        }
    }

    fn error_expr(&mut self, span: subl_ir::Span) -> ExprId {
        let null = self.types.prim(Prim::Null);
        self.hir
            .add_expr(ExprKind::Var("null".to_string()), null, span)
    }
}

fn collect_type_names(ast: &TypeAst, out: &mut BTreeSet<String>) {
    match &ast.kind {
        TypeKindAst::Prim(_) => {}
        TypeKindAst::Io(inner) => collect_type_names(inner, out),
        TypeKindAst::Named(name, args) => {
            out.insert(name.clone());
            for arg in args {
                collect_type_names(arg, out);
            }
        }
        TypeKindAst::Fun { params, ret, .. } => {
            for param in params {
                collect_type_names(param, out);
            }
            collect_type_names(ret, out);
        }
        TypeKindAst::Tuple(items) => {
            for item in items {
                collect_type_names(item, out);
            }
        }
        TypeKindAst::Union(members) => {
            for member in members {
                collect_type_names(member, out);
            }
        }
        TypeKindAst::Forall { body, .. } => collect_type_names(body, out),
    }
}

fn rat_literal(text: &str) -> Option<(i64, i64)> {
    let mut parts = text.split('.');
    let whole = parts.next()?;
    let fraction = parts.next().unwrap_or("");
    if parts.next().is_some() {
        return None;
    }
    let mut numerator: i64 = whole.parse().ok()?;
    let mut denominator: i64 = 1;
    for character in fraction.chars() {
        let digit = character.to_digit(10)? as i64;
        numerator = numerator.checked_mul(10)?.checked_add(digit)?;
        denominator = denominator.checked_mul(10)?;
    }
    let divisor = gcd_i64(numerator.abs(), denominator);
    Some((numerator / divisor, denominator / divisor))
}

fn gcd_i64(mut a: i64, mut b: i64) -> i64 {
    while b != 0 {
        let remainder = a % b;
        a = b;
        b = remainder;
    }
    if a == 0 {
        1
    } else {
        a.abs()
    }
}

fn rel_op(op: BinOp) -> Option<RelOp> {
    Some(match op {
        BinOp::Eq => RelOp::Eq,
        BinOp::Ne => RelOp::Ne,
        BinOp::Lt => RelOp::Lt,
        BinOp::Le => RelOp::Le,
        BinOp::Gt => RelOp::Gt,
        BinOp::Ge => RelOp::Ge,
        _ => return None,
    })
}

fn term_pattern_bindings(pattern: &TermPattern) -> Vec<String> {
    let mut out = Vec::new();
    match pattern {
        TermPattern::Bind(name) => {
            if name != "_" {
                out.push(name.clone());
            }
        }
        TermPattern::Ctor { bindings, .. } => {
            for binding in bindings {
                if binding != "_" {
                    out.push(binding.clone());
                }
            }
        }
        _ => {}
    }
    out
}

fn alpha_match_pattern(
    left: &TermPattern,
    right: &TermPattern,
    bound: &mut BTreeMap<String, String>,
) -> bool {
    match (left, right) {
        (TermPattern::Wild, TermPattern::Wild) => true,
        (TermPattern::Bind(left), TermPattern::Bind(right)) => {
            if left == "_" {
                return right == "_";
            }
            if let Some(existing) = bound.get(left) {
                return existing == right;
            }
            bound.insert(left.clone(), right.clone());
            true
        }
        (
            TermPattern::Ctor {
                name: left_name,
                bindings: left_bindings,
            },
            TermPattern::Ctor {
                name: right_name,
                bindings: right_bindings,
            },
        ) if left_name == right_name && left_bindings.len() == right_bindings.len() => {
            for (left, right) in left_bindings.iter().zip(right_bindings.iter()) {
                if left == "_" {
                    if right != "_" {
                        return false;
                    }
                    continue;
                }
                if let Some(existing) = bound.get(left) {
                    if existing != right {
                        return false;
                    }
                } else {
                    bound.insert(left.clone(), right.clone());
                }
            }
            true
        }
        (TermPattern::Nat(left), TermPattern::Nat(right)) => left == right,
        (TermPattern::Str(left), TermPattern::Str(right)) => left == right,
        (TermPattern::Bool(left), TermPattern::Bool(right)) => left == right,
        _ => false,
    }
}

fn term_pattern_of_ast(pattern: &PatternAst, names: Option<&TermNames>) -> Option<TermPattern> {
    match pattern {
        PatternAst::Wild => Some(TermPattern::Wild),
        PatternAst::Name(name) if name == "_" => Some(TermPattern::Wild),
        PatternAst::Name(name) => {
            if let Some(key) = resolve_struct_name(name, names) {
                return Some(TermPattern::Ctor {
                    name: key,
                    bindings: Vec::new(),
                });
            }
            let first = name.chars().next()?;
            if first.is_uppercase() {
                Some(TermPattern::Ctor {
                    name: name.clone(),
                    bindings: Vec::new(),
                })
            } else {
                Some(TermPattern::Bind(name.clone()))
            }
        }
        PatternAst::Is { name, bindings } => {
            let key = resolve_struct_name(name, names)?;
            Some(TermPattern::Ctor {
                name: key,
                bindings: bindings
                    .iter()
                    .map(bind_pattern_name)
                    .map(str::to_string)
                    .collect(),
            })
        }
        PatternAst::IsTuple { .. } => None,
        PatternAst::Nat(value) => Some(TermPattern::Nat(*value)),
        PatternAst::Str(value) => Some(TermPattern::Str(value.clone())),
        PatternAst::Bool(value) => Some(TermPattern::Bool(*value)),
    }
}

fn term_of_natural_block(stmts: &[StmtAst], names: Option<&TermNames>) -> Option<Term> {
    let mut locals: BTreeMap<String, Term> = BTreeMap::new();
    let mut value = None;
    for (index, stmt) in stmts.iter().enumerate() {
        match stmt {
            StmtAst::Expr(expr) if index + 1 == stmts.len() => {
                let term = term_of_ast_with(expr, names)?;
                value = Some(resolve_local_terms(&term, &locals));
            }
            StmtAst::Var(decl) => {
                if decl.bind || decl.pattern.is_some() || decl.name == "_" {
                    return None;
                }
                let term = term_of_ast_with(&decl.value, names)?;
                let term = resolve_local_terms(&term, &locals);
                locals.insert(decl.name.clone(), term);
            }
            StmtAst::Axiom { .. }
            | StmtAst::Prove { .. }
            | StmtAst::Assert { .. }
            | StmtAst::IfProof { .. }
            | StmtAst::WhenProof { .. }
            | StmtAst::Strategy { .. }
            | StmtAst::Witness { .. }
            | StmtAst::Obtain { .. } => {}
            _ => return None,
        }
    }
    value
}

fn resolve_local_terms(term: &Term, locals: &BTreeMap<String, Term>) -> Term {
    let mut current = term.clone();
    for _ in 0..4 {
        let next = subst_term_with(&current, locals);
        if next == current {
            break;
        }
        current = next;
    }
    current
}

fn term_of_proof_block(stmts: &[StmtAst], names: Option<&TermNames>) -> Option<Term> {
    let mut value = None;
    for (index, stmt) in stmts.iter().enumerate() {
        match stmt {
            StmtAst::Expr(expr) if index + 1 == stmts.len() => {
                value = Some(term_of_ast_with(expr, names)?);
            }
            StmtAst::Axiom { .. }
            | StmtAst::Prove { .. }
            | StmtAst::Assert { .. }
            | StmtAst::IfProof { .. }
            | StmtAst::WhenProof { .. }
            | StmtAst::Strategy { .. }
            | StmtAst::Witness { .. }
            | StmtAst::Obtain { .. } => {}
            _ => return None,
        }
    }
    Some(value.unwrap_or(Term::Null))
}

fn summarize_params(body: &ExprAst, params: &[ParamAst]) -> ParamSummary {
    let names: BTreeSet<String> = params.iter().map(|param| param.name.clone()).collect();
    let mut summary = ParamSummary::default();
    match &body.kind {
        ExprKindAst::Var(name) if names.contains(name) => {
            summary.returns_param = Some(name.clone());
        }
        ExprKindAst::Call { callee, .. } if names.contains(callee) => {
            summary.returns_param_call = Some(callee.clone());
        }
        _ => {}
    }
    collect_param_calls(body, &names, &mut summary.calls);
    summary
}

fn collect_param_calls(
    expr: &ExprAst,
    names: &BTreeSet<String>,
    out: &mut BTreeMap<String, Vec<Vec<Term>>>,
) {
    match &expr.kind {
        ExprKindAst::Call { callee, args, .. } => {
            if names.contains(callee) {
                if let Some(terms) = args
                    .iter()
                    .map(|arg| term_of_ast_with(arg, None))
                    .collect::<Option<Vec<_>>>()
                {
                    out.entry(callee.clone()).or_default().push(terms);
                }
            }
            for arg in args {
                collect_param_calls(arg, names, out);
            }
        }
        ExprKindAst::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_param_calls(cond, names, out);
            collect_param_calls(then_branch, names, out);
            if let Some(branch) = else_branch {
                collect_param_calls(branch, names, out);
            }
        }
        ExprKindAst::BinOp { lhs, rhs, .. } => {
            collect_param_calls(lhs, names, out);
            collect_param_calls(rhs, names, out);
        }
        ExprKindAst::Unary { value, .. } => collect_param_calls(value, names, out),
        ExprKindAst::Index { receiver, index } => {
            collect_param_calls(receiver, names, out);
            collect_param_calls(index, names, out);
        }
        ExprKindAst::Block(stmts) => {
            for stmt in stmts {
                match stmt {
                    StmtAst::Expr(expr) => collect_param_calls(expr, names, out),
                    StmtAst::Var(decl) => collect_param_calls(&decl.value, names, out),
                    _ => {}
                }
            }
        }
        ExprKindAst::When { scrutinee, arms } => {
            collect_param_calls(scrutinee, names, out);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    collect_param_calls(guard, names, out);
                }
                collect_param_calls(&arm.body, names, out);
            }
        }
        ExprKindAst::Field { receiver, .. } => collect_param_calls(receiver, names, out),
        ExprKindAst::MethodCall { receiver, args, .. } => {
            collect_param_calls(receiver, names, out);
            for arg in args {
                collect_param_calls(arg, names, out);
            }
        }
        ExprKindAst::With { receiver, body, .. } => {
            collect_param_calls(receiver, names, out);
            collect_param_calls(body, names, out);
        }
        ExprKindAst::Do(body) => collect_param_calls(body, names, out),
        _ => {}
    }
}

fn term_of_ast_with(ast: &ExprAst, names: Option<&TermNames>) -> Option<Term> {
    match &ast.kind {
        ExprKindAst::Nat(value) => Some(Term::Nat(*value)),
        ExprKindAst::Str(value) => Some(Term::Str(value.clone())),
        ExprKindAst::Bool(value) => Some(Term::Bool(*value)),
        ExprKindAst::Rat(value) => {
            let (numerator, denominator) = rat_literal(value)?;
            Some(Term::Rat(numerator, denominator))
        }
        ExprKindAst::Var(name) => Some(Term::Var(resolve_term_name(name, names))),
        ExprKindAst::Null => Some(Term::Null),
        ExprKindAst::Dollar => Some(Term::SelfValue),
        ExprKindAst::ParamRef(index) => Some(Term::Var(format!("${index}"))),
        ExprKindAst::Call { callee, args, .. } => {
            let mut lowered = Vec::new();
            for arg in args {
                lowered.push(term_of_ast_with(arg, names)?);
            }
            Some(Term::App {
                func: Box::new(Term::Var(resolve_term_name(callee, names))),
                args: lowered,
            })
        }
        ExprKindAst::FunRef { callee, .. } => Some(Term::Var(resolve_term_name(callee, names))),
        ExprKindAst::Field { receiver, name } => Some(Term::Field {
            receiver: Box::new(term_of_ast_with(receiver, names)?),
            name: name.clone(),
        }),
        ExprKindAst::MethodCall {
            receiver,
            method,
            args,
        } => {
            let mut lowered = vec![term_of_ast_with(receiver, names)?];
            for arg in args {
                lowered.push(term_of_ast_with(arg, names)?);
            }
            Some(Term::App {
                func: Box::new(Term::Var(method.clone())),
                args: lowered,
            })
        }
        ExprKindAst::If {
            cond,
            then_branch,
            else_branch,
        } => {
            let else_branch = match else_branch {
                Some(branch) => term_of_ast_with(branch, names)?,
                None => Term::Null,
            };
            Some(Term::If {
                cond: Box::new(term_of_ast_with(cond, names)?),
                then_branch: Box::new(term_of_ast_with(then_branch, names)?),
                else_branch: Box::new(else_branch),
            })
        }
        ExprKindAst::Lambda { params, body, .. } => Some(Term::Lambda {
            params: params
                .as_ref()
                .map(|params| {
                    params
                        .iter()
                        .map(bind_pattern_name)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
            body: Box::new(term_of_ast_with(lambda_body_ast(body), names)?),
        }),
        ExprKindAst::Tuple(_) | ExprKindAst::Is { .. } => None,
        ExprKindAst::BinOp { op, lhs, rhs } => {
            let lhs = term_of_ast_with(lhs, names)?;
            let rhs = term_of_ast_with(rhs, names)?;
            if let Some(rel) = rel_op(*op) {
                return Some(Term::Cmp {
                    op: rel,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                });
            }
            Some(match op {
                BinOp::Add => Term::Add(Box::new(lhs), Box::new(rhs)),
                BinOp::Sub => Term::Sub(Box::new(lhs), Box::new(rhs)),
                BinOp::Mul => Term::Mul(Box::new(lhs), Box::new(rhs)),
                BinOp::Div => Term::Div(Box::new(lhs), Box::new(rhs)),
                BinOp::Mod => Term::Sub(
                    Box::new(lhs.clone()),
                    Box::new(Term::Mul(
                        Box::new(Term::Div(Box::new(lhs), Box::new(rhs.clone()))),
                        Box::new(rhs),
                    )),
                ),
                BinOp::And => Term::If {
                    cond: Box::new(lhs),
                    then_branch: Box::new(rhs),
                    else_branch: Box::new(Term::Bool(false)),
                },
                BinOp::Or => Term::If {
                    cond: Box::new(lhs),
                    then_branch: Box::new(Term::Bool(true)),
                    else_branch: Box::new(rhs),
                },
                _ => return None,
            })
        }
        ExprKindAst::Unary { op, value } => {
            let value = term_of_ast_with(value, names)?;
            Some(match op {
                crate::parser::UnOp::Neg => Term::Sub(Box::new(Term::Nat(0)), Box::new(value)),
                crate::parser::UnOp::Not => Term::Cmp {
                    op: RelOp::Eq,
                    lhs: Box::new(value),
                    rhs: Box::new(Term::Bool(false)),
                },
            })
        }
        ExprKindAst::Index { receiver, index } => {
            let receiver = term_of_ast_with(receiver, names)?;
            let index = term_of_ast_with(index, names)?;
            Some(Term::App {
                func: Box::new(Term::Var("stdlib.strCharAt".to_string())),
                args: vec![receiver, index],
            })
        }
        ExprKindAst::When { scrutinee, arms } => {
            let scrutinee = term_of_ast_with(scrutinee, names)?;
            let mut lowered = Vec::new();
            for arm in arms {
                let pattern = term_pattern_of_ast(&arm.pattern, names)?;
                let guard = match &arm.guard {
                    Some(guard) => Some(term_of_ast_with(guard, names)?),
                    None => None,
                };
                let body = match &arm.body.kind {
                    ExprKindAst::Block(stmts) => term_of_proof_block(stmts, names)?,
                    _ => term_of_ast_with(&arm.body, names)?,
                };
                lowered.push(MatchArm {
                    pattern,
                    guard,
                    body,
                });
            }
            Some(Term::Match {
                scrutinee: Box::new(scrutinee),
                arms: lowered,
            })
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn prop_of_ast(
    ast: &PropAst,
    span: subl_ir::Span,
    types: &mut TypeTable,
    type_names: &BTreeMap<String, TypeId>,
    module: &str,
    params: &TypeParams,
    diags: &mut Vec<Diagnostic>,
    names: Option<&TermNames>,
) -> Option<Prop> {
    let kind = match ast {
        PropAst::Atom(name) => PropKind::Atom(name.clone()),
        PropAst::True => PropKind::True,
        PropAst::False => PropKind::False,
        PropAst::Rel { op, lhs, rhs } => {
            let lhs = term_of_ast_with(lhs, names).or_else(|| {
                diags.push(
                    Diagnostic::error("E-CANNOT-PROVE", "命题左侧不是算术表达式").with_span(span),
                );
                None
            })?;
            let rhs = term_of_ast_with(rhs, names).or_else(|| {
                diags.push(
                    Diagnostic::error("E-CANNOT-PROVE", "命题右侧不是算术表达式").with_span(span),
                );
                None
            })?;
            PropKind::Rel { op: *op, lhs, rhs }
        }
        PropAst::HasCode { expr, ty } => {
            let type_name = match &ty.kind {
                TypeKindAst::Named(name, args) if args.is_empty() => name.clone(),
                _ => {
                    diags.push(
                        Diagnostic::error("E-TYPE-CODE-COMPLEX", "`#T` 类型码目前只支持简单类型名")
                            .with_span(ty.span),
                    );
                    return None;
                }
            };
            let term = term_of_ast_with(expr, names).or_else(|| {
                diags.push(
                    Diagnostic::error("E-CANNOT-PROVE", "类型码归属的左侧不是项").with_span(span),
                );
                None
            })?;
            let code_callee = names
                .and_then(|names| resolve_mounted_name(names.sigs, "myTypeCode"))
                .unwrap_or_else(|| "myTypeCode".to_string());
            let code = Term::App {
                func: Box::new(Term::Var(code_callee)),
                args: vec![Term::Str(type_name)],
            };
            let callee = names
                .and_then(|names| resolve_mounted_name(names.sigs, "myHas"))
                .unwrap_or_else(|| "myHas".to_string());
            PropKind::Rel {
                op: RelOp::Eq,
                lhs: Term::App {
                    func: Box::new(Term::Var(callee)),
                    args: vec![term, code],
                },
                rhs: Term::Bool(true),
            }
        }
        PropAst::TypeOf { expr, ty } => {
            let term = term_of_ast_with(expr, names).or_else(|| {
                diags.push(
                    Diagnostic::error("E-CANNOT-PROVE", "类型归属的左侧不是项").with_span(span),
                );
                None
            })?;
            let ty = resolve_type_in(types, type_names, module, params, ty, diags);
            PropKind::TypeOf { term, ty }
        }
        PropAst::In { elem, set } => {
            let Some(elem_term) = term_of_ast_with(elem, names) else {
                diags.push(Diagnostic::error("E-IN-UNSUPPORTED", "`∈` 左侧不是项").with_span(span));
                return None;
            };
            let Some(set_term) = term_of_ast_with(set, names) else {
                diags.push(Diagnostic::error("E-IN-UNSUPPORTED", "`∈` 右侧不是项").with_span(span));
                return None;
            };
            let Some(names) = names else {
                diags.push(
                    Diagnostic::error("E-IN-UNSUPPORTED", "`∈` 缺少名字解析上下文").with_span(span),
                );
                return None;
            };
            // Pick the membership function: List containers use `listMem`,
            // everything else (Set and friends) uses `myMem`. Falls back to
            // whichever is in scope when the container's type is not inferrable
            // (e.g. inside a method contract on `$`).
            let list_key = scoped_key(names.sigs, names.module, "listMem").or_else(|| {
                names
                    .sigs
                    .keys()
                    .find(|key| key.as_str() == "listMem" || key.ends_with(".listMem"))
                    .cloned()
            });
            let mem_key = scoped_key(names.sigs, names.module, "myMem").or_else(|| {
                names
                    .sigs
                    .keys()
                    .find(|key| key.as_str() == "myMem" || key.ends_with(".myMem"))
                    .cloned()
            });
            let inferred = infer_term_type(&set_term, names);
            let is_list = inferred.map(|ty| is_list_type(types, ty)).unwrap_or(false);
            let key = if is_list {
                list_key.clone().or(mem_key.clone())
            } else {
                mem_key.clone().or(list_key.clone())
            };
            let Some(key) = key else {
                // The membership function may live in a module that has not been
                // collected yet (signature lowering runs before every module is
                // registered), and the container's type may not be inferrable
                // yet either. Keep a marker and let the checker resolve both
                // once the signature table is complete.
                let marker = if is_list { "∈list" } else { "∈?" };
                return Some(Prop {
                    kind: PropKind::Custom {
                        name: marker.to_string(),
                        args: vec![elem_term, set_term],
                    },
                    span,
                });
            };
            return Some(Prop {
                kind: PropKind::Rel {
                    op: RelOp::Eq,
                    lhs: Term::App {
                        func: Box::new(Term::Var(key)),
                        args: vec![elem_term, set_term],
                    },
                    rhs: Term::Bool(true),
                },
                span,
            });
        }
        PropAst::Custom { name, args } => {
            let mut terms = Vec::new();
            for arg in args {
                let Some(term) = term_of_ast_with(arg, names) else {
                    diags.push(
                        Diagnostic::error("E-CANNOT-PROVE", "自定义命题实参不是项").with_span(span),
                    );
                    return None;
                };
                terms.push(term);
            }
            let lookup_name = name.replace("::", ".");
            let is_companion = names.is_some_and(|names| {
                names
                    .locals
                    .as_ref()
                    .is_some_and(|locals| locals.contains_key(name))
                    || scoped_key(names.sigs, names.module, &lookup_name).is_some()
            });
            // A post-less, pre-less, monomorphic `Bool` function `f` satisfies
            // `f<args> ↔ f(args) = True` (the same bridge the companion system
            // registers). Lower the source form directly to the equality so the
            // prover sees the primitive atom and does not have to search for the
            // bridge fact.
            if let Some(names) = names {
                if let Some(key) = scoped_key(names.sigs, names.module, &lookup_name) {
                    if let Some(sig) = names.sigs.get(&key) {
                        if std::env::var_os("SUBL_ANGLE_TRACE").is_some() {
                            eprintln!(
                                "[angle] name={} key={} pre={} post={} typeparams={} ret_bool={} args={} params={}",
                                name,
                                key,
                                sig.pre.len(),
                                sig.post.len(),
                                sig.type_params.len(),
                                matches!(types.get(sig.ret), Type::Prim(Prim::Bool)),
                                terms.len(),
                                sig.params.len()
                            );
                        }
                        if sig.pre.is_empty()
                            && sig.post.is_empty()
                            && sig.type_params.is_empty()
                            && matches!(types.get(sig.ret), Type::Prim(Prim::Bool))
                            && terms.len() == sig.params.len()
                        {
                            return Some(Prop {
                                kind: PropKind::Rel {
                                    op: RelOp::Eq,
                                    lhs: Term::App {
                                        // Use the same spelling as an ordinary
                                        // call so the term matches facts
                                        // lowered from `f(args)` in any module.
                                        func: Box::new(Term::Var(resolve_term_name(
                                            name,
                                            Some(names),
                                        ))),
                                        args: terms,
                                    },
                                    rhs: Term::Bool(true),
                                },
                                span,
                            });
                        }
                    }
                }
            }
            if is_companion {
                if std::env::var_os("SUBL_ANGLE_TRACE").is_some() {
                    eprintln!(
                        "[angle] companion fallback name={name} args={}",
                        terms.len()
                    );
                }
                PropKind::Companion {
                    name: name.clone(),
                    type_args: Vec::new(),
                    args: terms,
                }
            } else {
                if std::env::var_os("SUBL_ANGLE_TRACE").is_some() {
                    eprintln!("[angle] custom fallback name={name} args={}", terms.len());
                }
                PropKind::Custom {
                    name: name.clone(),
                    args: terms,
                }
            }
        }
        PropAst::And(lhs, rhs) => PropKind::And(
            Box::new(prop_of_ast(
                lhs, span, types, type_names, module, params, diags, names,
            )?),
            Box::new(prop_of_ast(
                rhs, span, types, type_names, module, params, diags, names,
            )?),
        ),
        PropAst::Or(lhs, rhs) => PropKind::Or(
            Box::new(prop_of_ast(
                lhs, span, types, type_names, module, params, diags, names,
            )?),
            Box::new(prop_of_ast(
                rhs, span, types, type_names, module, params, diags, names,
            )?),
        ),
        PropAst::Implies(lhs, rhs) => PropKind::Implies(
            Box::new(prop_of_ast(
                lhs, span, types, type_names, module, params, diags, names,
            )?),
            Box::new(prop_of_ast(
                rhs, span, types, type_names, module, params, diags, names,
            )?),
        ),
        PropAst::Iff(lhs, rhs) => PropKind::Iff(
            Box::new(prop_of_ast(
                lhs, span, types, type_names, module, params, diags, names,
            )?),
            Box::new(prop_of_ast(
                rhs, span, types, type_names, module, params, diags, names,
            )?),
        ),
        PropAst::Not(inner) => PropKind::Not(Box::new(prop_of_ast(
            inner, span, types, type_names, module, params, diags, names,
        )?)),
        PropAst::Forall { name, body } => PropKind::Forall {
            name: name.clone(),
            ty: types.prim(Prim::Any),
            body: Box::new(prop_of_ast(
                body, span, types, type_names, module, params, diags, names,
            )?),
        },
        PropAst::ForallProp { name, body } => PropKind::ForallProp {
            name: name.clone(),
            body: Box::new(prop_of_ast(
                body, span, types, type_names, module, params, diags, names,
            )?),
        },
        PropAst::ExistsProp { name, body } => PropKind::ExistsProp {
            name: name.clone(),
            body: Box::new(prop_of_ast(
                body, span, types, type_names, module, params, diags, names,
            )?),
        },
        PropAst::Exists { name, body } => PropKind::Exists {
            name: name.clone(),
            ty: types.prim(Prim::Any),
            body: Box::new(prop_of_ast(
                body, span, types, type_names, module, params, diags, names,
            )?),
        },
        // `∃! x. P(x)` unfolds to `∃ x. P(x) ∧ ∀ y. P(y) → y = x`.
        PropAst::ExistsUnique { name, body } => {
            let body = prop_of_ast(body, span, types, type_names, module, params, diags, names)?;
            let fresh = format!("__uniq{}", span.start);
            let mut map = BTreeMap::new();
            map.insert(name.clone(), Term::Var(fresh.clone()));
            let renamed = crate::prove::subst_prop_with(&body, &map);
            let uniqueness = Prop {
                kind: PropKind::Forall {
                    name: fresh.clone(),
                    ty: types.prim(Prim::Any),
                    body: Box::new(Prop {
                        kind: PropKind::Implies(
                            Box::new(renamed),
                            Box::new(Prop {
                                kind: PropKind::Rel {
                                    op: RelOp::Eq,
                                    lhs: Term::Var(fresh),
                                    rhs: Term::Var(name.clone()),
                                },
                                span,
                            }),
                        ),
                        span,
                    }),
                },
                span,
            };
            PropKind::Exists {
                name: name.clone(),
                ty: types.prim(Prim::Any),
                body: Box::new(Prop {
                    kind: PropKind::And(Box::new(body), Box::new(uniqueness)),
                    span,
                }),
            }
        }
    };
    Some(Prop { kind, span })
}

fn bind_pattern_name(part: &BindPatternAst) -> &str {
    match part {
        BindPatternAst::Name { name, .. } => name,
        BindPatternAst::Tuple { .. } => "_",
    }
}

/// Implicit lambdas (`{ expr }`) are parsed through a block wrapper. Proof
/// terms and companion bodies want the single expression itself.
fn lambda_body_ast(body: &ExprAst) -> &ExprAst {
    if let ExprKindAst::Block(stmts) = &body.kind {
        if let [StmtAst::Expr(expr)] = stmts.as_slice() {
            return expr;
        }
    }
    body
}

fn bind_pattern_has_type(part: &BindPatternAst) -> bool {
    match part {
        BindPatternAst::Name { ty, .. } => ty.is_some(),
        BindPatternAst::Tuple { parts, ty } => {
            ty.is_some() || parts.iter().any(bind_pattern_has_type)
        }
    }
}

fn prop_mentions_companion(prop: &Prop) -> bool {
    match &prop.kind {
        PropKind::Companion { .. } => true,
        PropKind::And(lhs, rhs)
        | PropKind::Or(lhs, rhs)
        | PropKind::Implies(lhs, rhs)
        | PropKind::Iff(lhs, rhs) => prop_mentions_companion(lhs) || prop_mentions_companion(rhs),
        PropKind::Not(inner) => prop_mentions_companion(inner),
        PropKind::Forall { body, .. }
        | PropKind::Exists { body, .. }
        | PropKind::ForallProp { body, .. }
        | PropKind::ExistsProp { body, .. } => prop_mentions_companion(body),
        _ => false,
    }
}

fn rename_prop_callee(prop: &Prop, from: &str, to: &str) -> Prop {
    let kind = match &prop.kind {
        PropKind::Companion {
            name,
            type_args,
            args,
        } => PropKind::Companion {
            name: if name == from {
                to.to_string()
            } else {
                name.clone()
            },
            type_args: type_args.clone(),
            args: args.clone(),
        },
        PropKind::Custom { name, args } => PropKind::Custom {
            name: if name == from {
                to.to_string()
            } else {
                name.clone()
            },
            args: args.clone(),
        },
        PropKind::And(lhs, rhs) => PropKind::And(
            Box::new(rename_prop_callee(lhs, from, to)),
            Box::new(rename_prop_callee(rhs, from, to)),
        ),
        PropKind::Or(lhs, rhs) => PropKind::Or(
            Box::new(rename_prop_callee(lhs, from, to)),
            Box::new(rename_prop_callee(rhs, from, to)),
        ),
        PropKind::Implies(lhs, rhs) => PropKind::Implies(
            Box::new(rename_prop_callee(lhs, from, to)),
            Box::new(rename_prop_callee(rhs, from, to)),
        ),
        PropKind::Iff(lhs, rhs) => PropKind::Iff(
            Box::new(rename_prop_callee(lhs, from, to)),
            Box::new(rename_prop_callee(rhs, from, to)),
        ),
        PropKind::Not(inner) => PropKind::Not(Box::new(rename_prop_callee(inner, from, to))),
        PropKind::Forall { name, ty, body } => PropKind::Forall {
            name: name.clone(),
            ty: *ty,
            body: Box::new(rename_prop_callee(body, from, to)),
        },
        PropKind::Exists { name, ty, body } => PropKind::Exists {
            name: name.clone(),
            ty: *ty,
            body: Box::new(rename_prop_callee(body, from, to)),
        },
        PropKind::ForallProp { name, body } => PropKind::ForallProp {
            name: name.clone(),
            body: Box::new(rename_prop_callee(body, from, to)),
        },
        PropKind::ExistsProp { name, body } => PropKind::ExistsProp {
            name: name.clone(),
            body: Box::new(rename_prop_callee(body, from, to)),
        },
        other => other.clone(),
    };
    Prop {
        kind,
        span: prop.span,
    }
}

fn type_label(types: &TypeTable, symbols: &SymbolTable, ty: TypeId) -> String {
    match types.get(ty) {
        Type::Prim(prim) => prim.name().to_string(),
        Type::Named { def, args } => {
            let name = symbols.get(*def).name.clone();
            if args.is_empty() {
                name
            } else {
                let rendered = args
                    .iter()
                    .map(|arg| type_label(types, symbols, *arg))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{name}[{rendered}]")
            }
        }
        Type::Io(inner) => format!("IO[{}]", type_label(types, symbols, *inner)),
        Type::Param(index) => format!("T{index}"),
        Type::Tuple(items) => {
            let rendered = items
                .iter()
                .map(|item| type_label(types, symbols, *item))
                .collect::<Vec<_>>()
                .join(", ");
            format!("({rendered})")
        }
        Type::App { func, args } => {
            let mut out = type_label(types, symbols, *func);
            out.push('[');
            for (index, arg) in args.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                out.push_str(&type_label(types, symbols, *arg));
            }
            out.push(']');
            out
        }
        Type::Forall { params, body } => {
            let mut out = String::from("forall [");
            for (index, (param, kind)) in params.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                out.push_str(&format!("T{param}"));
                if *kind == Kind::Constructor {
                    out.push_str("[_]");
                }
            }
            out.push_str("] ");
            out.push_str(&type_label(types, symbols, *body));
            out
        }
        Type::Fun { params, ret } => {
            let mut out = String::from("(");
            for (index, param) in params.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                out.push_str(&type_label(types, symbols, *param));
            }
            out.push_str(") => ");
            out.push_str(&type_label(types, symbols, *ret));
            out
        }
        Type::Contract { base, contract } => {
            format!(
                "{} <contract:{}>",
                type_label(types, symbols, *base),
                contract
            )
        }
        Type::Union(members) => members
            .iter()
            .map(|member| type_label(types, symbols, *member))
            .collect::<Vec<_>>()
            .join(" | "),
        Type::Dict(def) => format!("Dict[{}]", symbols.get(*def).name),
    }
}

fn type_mangle(types: &TypeTable, symbols: &SymbolTable, ty: TypeId) -> String {
    match types.get(ty) {
        Type::Prim(prim) => prim.name().to_string(),
        Type::Named { def, .. } => symbols.get(*def).mangled.clone(),
        Type::Io(_) => "io".to_string(),
        Type::Param(index) => format!("t{index}"),
        Type::App { .. } => "app".to_string(),
        Type::Forall { .. } => "forall".to_string(),
        Type::Dict(_) => "dict".to_string(),
        _ => "t".to_string(),
    }
}

fn is_numeric(types: &TypeTable, id: TypeId) -> bool {
    matches!(
        types.get(id),
        Type::Prim(Prim::Nat) | Type::Prim(Prim::Int) | Type::Prim(Prim::Rat)
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Variance {
    Neutral,
    Covariant,
    Contravariant,
    Invariant,
}

fn combine_variance(left: Variance, right: Variance) -> Variance {
    match (left, right) {
        (Variance::Neutral, other) | (other, Variance::Neutral) => other,
        (Variance::Invariant, _) | (_, Variance::Invariant) => Variance::Invariant,
        (Variance::Covariant, Variance::Covariant) => Variance::Covariant,
        (Variance::Contravariant, Variance::Contravariant) => Variance::Contravariant,
        _ => Variance::Invariant,
    }
}

fn compose_variance(outer: Variance, inner: Variance) -> Variance {
    match (outer, inner) {
        (Variance::Neutral, _) | (_, Variance::Neutral) => Variance::Neutral,
        (Variance::Invariant, _) | (_, Variance::Invariant) => Variance::Invariant,
        (Variance::Covariant, Variance::Covariant) => Variance::Covariant,
        (Variance::Contravariant, Variance::Contravariant) => Variance::Covariant,
        _ => Variance::Contravariant,
    }
}

fn invert_variance(variance: Variance) -> Variance {
    match variance {
        Variance::Neutral => Variance::Neutral,
        Variance::Covariant => Variance::Contravariant,
        Variance::Contravariant => Variance::Covariant,
        Variance::Invariant => Variance::Invariant,
    }
}

fn def_type_param_count(types: &TypeTable, def: DefId) -> Option<usize> {
    if let Some(struct_def) = types.struct_def(def) {
        return Some(struct_def.type_params.len());
    }
    if let Some(union_def) = types.union_def(def) {
        return Some(union_def.type_params.len());
    }
    types.alias_def(def).map(|alias| alias.type_params.len())
}

fn variance_of_def_param(
    types: &TypeTable,
    def: DefId,
    param: u32,
    visiting: &mut BTreeSet<(DefId, u32)>,
) -> Variance {
    if !visiting.insert((def, param)) {
        // A recursive occurrence does not add variance information. Treat it as
        // neutral so recursive containers (`List[T]`, `Map[K,V]`) keep the
        // variance derived from their non-recursive positions instead of being
        // forced to invariant.
        return Variance::Neutral;
    }
    let variance = if let Some(struct_def) = types.struct_def(def) {
        let mut variance = Variance::Neutral;
        for field in &struct_def.fields {
            variance =
                combine_variance(variance, variance_of_type(types, field.ty, param, visiting));
        }
        variance
    } else if let Some(union_def) = types.union_def(def) {
        let mut variance = Variance::Neutral;
        for member in &union_def.members {
            variance =
                combine_variance(variance, variance_of_type(types, *member, param, visiting));
        }
        variance
    } else if let Some(alias_def) = types.alias_def(def) {
        variance_of_type(types, alias_def.target, param, visiting)
    } else {
        Variance::Neutral
    };
    visiting.remove(&(def, param));
    variance
}

fn variance_of_type(
    types: &TypeTable,
    ty: TypeId,
    param: u32,
    visiting: &mut BTreeSet<(DefId, u32)>,
) -> Variance {
    match types.get(ty).clone() {
        Type::Param(index) => {
            if index == param {
                Variance::Covariant
            } else {
                Variance::Neutral
            }
        }
        Type::Prim(_) | Type::Dict(_) => Variance::Neutral,
        Type::Io(inner) => variance_of_type(types, inner, param, visiting),
        Type::Contract { base, .. } => variance_of_type(types, base, param, visiting),
        Type::Fun { params, ret } => {
            let mut variance = variance_of_type(types, ret, param, visiting);
            for param_ty in params {
                variance = combine_variance(
                    variance,
                    invert_variance(variance_of_type(types, param_ty, param, visiting)),
                );
            }
            variance
        }
        Type::Named { def, args } => {
            let Some(def_params) = def_type_param_count(types, def) else {
                return Variance::Neutral;
            };
            let mut variance = Variance::Neutral;
            for (index, arg) in args.iter().enumerate() {
                if index >= def_params {
                    break;
                }
                let inner = variance_of_type(types, *arg, param, visiting);
                let outer = variance_of_def_param(types, def, index as u32, visiting);
                variance = combine_variance(variance, compose_variance(outer, inner));
            }
            variance
        }
        Type::Union(members) => {
            let mut variance = Variance::Neutral;
            for member in members {
                variance =
                    combine_variance(variance, variance_of_type(types, member, param, visiting));
            }
            variance
        }
        Type::Tuple(items) => {
            let mut variance = Variance::Neutral;
            for item in items {
                variance =
                    combine_variance(variance, variance_of_type(types, item, param, visiting));
            }
            variance
        }
        Type::App { args, .. } => {
            let mut variance = Variance::Neutral;
            for arg in args {
                variance =
                    combine_variance(variance, variance_of_type(types, arg, param, visiting));
            }
            variance
        }
        Type::Forall { body, .. } => variance_of_type(types, body, param, visiting),
    }
}

fn variance_of_param(types: &TypeTable, def: DefId, param: u32) -> Variance {
    let mut visiting = BTreeSet::new();
    match variance_of_def_param(types, def, param, &mut visiting) {
        Variance::Neutral => Variance::Covariant,
        variance => variance,
    }
}

fn args_subtype_with(
    types: &TypeTable,
    def: DefId,
    actual_args: &[TypeId],
    actual_subst: &BTreeMap<u32, TypeId>,
    expected_args: &[TypeId],
    expected_subst: &BTreeMap<u32, TypeId>,
) -> bool {
    actual_args
        .iter()
        .zip(expected_args.iter())
        .enumerate()
        .all(
            |(index, (actual, expected))| match variance_of_param(types, def, index as u32) {
                Variance::Neutral | Variance::Covariant => {
                    is_subtype_with(types, *actual, actual_subst, *expected, expected_subst)
                }
                Variance::Contravariant => {
                    is_subtype_with(types, *expected, expected_subst, *actual, actual_subst)
                }
                Variance::Invariant => {
                    is_subtype_with(types, *actual, actual_subst, *expected, expected_subst)
                        && is_subtype_with(types, *expected, expected_subst, *actual, actual_subst)
                }
            },
        )
}

fn normalize_union(types: &mut TypeTable, members: Vec<TypeId>) -> TypeId {
    let any_ty = types.prim(Prim::Any);
    let nothing_ty = types.prim(Prim::Nothing);

    let mut stack = members;
    let mut flat = Vec::new();
    while let Some(member) = stack.pop() {
        if member == nothing_ty {
            continue;
        }
        if let Type::Union(nested) = types.get(member).clone() {
            stack.extend(nested);
        } else {
            flat.push(member);
        }
    }

    if flat.contains(&any_ty) {
        return any_ty;
    }

    flat.sort();
    flat.dedup();

    let mut kept: Vec<TypeId> = Vec::new();
    for member in flat {
        if kept
            .iter()
            .any(|existing| is_subtype(types, member, *existing))
        {
            continue;
        }
        kept.retain(|existing| !is_subtype(types, *existing, member));
        kept.push(member);
    }
    kept.sort();
    kept.dedup();

    match kept.as_slice() {
        [] => nothing_ty,
        [single] => *single,
        _ => types.intern(Type::Union(kept)),
    }
}

fn trait_is_subtrait(types: &TypeTable, child: DefId, parent: DefId) -> bool {
    if child == parent {
        return true;
    }
    let Some(def) = types.trait_def(child) else {
        return false;
    };
    def.parents
        .iter()
        .any(|candidate| trait_is_subtrait(types, *candidate, parent))
}

pub(crate) fn is_subtype(types: &TypeTable, actual: TypeId, expected: TypeId) -> bool {
    is_subtype_with(types, actual, &BTreeMap::new(), expected, &BTreeMap::new())
}

fn instantiate_forall_subtype(
    types: &TypeTable,
    params: &[(u32, Kind)],
    body: TypeId,
    expected: TypeId,
) -> bool {
    let mut subst: BTreeMap<u32, TypeId> = BTreeMap::new();
    if !unify_pattern(types, body, expected, &mut subst) {
        return false;
    }
    if params.iter().any(|(index, _)| !subst.contains_key(index)) {
        return false;
    }
    is_subtype_with(types, body, &subst, expected, &BTreeMap::new())
}

#[allow(dead_code)]
fn contains_unbound_param(types: &TypeTable, ty: TypeId, subst: &BTreeMap<u32, TypeId>) -> bool {
    contains_unbound_param_bound(types, ty, subst, &BTreeSet::new())
}

fn contains_unbound_param_bound(
    types: &TypeTable,
    ty: TypeId,
    subst: &BTreeMap<u32, TypeId>,
    bound: &BTreeSet<u32>,
) -> bool {
    match types.get(ty).clone() {
        Type::Param(index) => !subst.contains_key(&index) && !bound.contains(&index),
        Type::Prim(_) | Type::Dict(_) => false,
        Type::Io(inner) => contains_unbound_param_bound(types, inner, subst, bound),
        Type::Contract { base, .. } => contains_unbound_param_bound(types, base, subst, bound),
        Type::Fun { params, ret } => {
            params
                .iter()
                .any(|param| contains_unbound_param_bound(types, *param, subst, bound))
                || contains_unbound_param_bound(types, ret, subst, bound)
        }
        Type::Named { args, .. } | Type::App { args, .. } => args
            .iter()
            .any(|arg| contains_unbound_param_bound(types, *arg, subst, bound)),
        Type::Tuple(items) => items
            .iter()
            .any(|item| contains_unbound_param_bound(types, *item, subst, bound)),
        Type::Union(members) => members
            .iter()
            .any(|member| contains_unbound_param_bound(types, *member, subst, bound)),
        Type::Forall { params, body } => {
            let mut inner = bound.clone();
            for (param, _) in params {
                inner.insert(param);
            }
            contains_unbound_param_bound(types, body, subst, &inner)
        }
    }
}

fn resolve_subst_type(types: &TypeTable, ty: TypeId, subst: &BTreeMap<u32, TypeId>) -> TypeId {
    // A substitution map is applied in a single step. Chasing chains here would
    // conflate the union's parameter indices with the parameters of the type
    // that they are mapped to (e.g. `{0: T1, 1: Str}` must map `T0` to `T1`
    // and stop, not continue `T1 -> Str`).
    match types.get(ty) {
        Type::Param(index) => subst.get(index).copied().unwrap_or(ty),
        _ => ty,
    }
}

fn union_substitution(
    types: &TypeTable,
    args: &[TypeId],
    outer: &BTreeMap<u32, TypeId>,
) -> BTreeMap<u32, TypeId> {
    args.iter()
        .enumerate()
        .map(|(index, arg)| (index as u32, resolve_subst_type(types, *arg, outer)))
        .collect()
}

fn is_subtype_with(
    types: &TypeTable,
    actual: TypeId,
    actual_subst: &BTreeMap<u32, TypeId>,
    expected: TypeId,
    expected_subst: &BTreeMap<u32, TypeId>,
) -> bool {
    let actual = resolve_subst_type(types, actual, actual_subst);
    let expected = resolve_subst_type(types, expected, expected_subst);

    if actual == expected {
        return true;
    }

    if matches!(types.get(actual), Type::Forall { .. })
        && matches!(types.get(expected), Type::Forall { .. })
    {
        return alpha_eq(types, actual, expected, &BTreeMap::new());
    }

    match (types.get(actual), types.get(expected)) {
        (Type::Union(actual_members), Type::Union(expected_members)) => {
            actual_members.iter().all(|actual_member| {
                expected_members.iter().any(|expected_member| {
                    is_subtype_with(
                        types,
                        *actual_member,
                        actual_subst,
                        *expected_member,
                        expected_subst,
                    )
                })
            })
        }
        (Type::Union(actual_members), _) => actual_members.iter().all(|actual_member| {
            is_subtype_with(
                types,
                *actual_member,
                actual_subst,
                expected,
                expected_subst,
            )
        }),
        (_, Type::Union(expected_members)) => expected_members.iter().any(|expected_member| {
            is_subtype_with(
                types,
                actual,
                actual_subst,
                *expected_member,
                expected_subst,
            )
        }),
        (
            Type::Named {
                def: actual_def,
                args: actual_args,
            },
            Type::Named {
                def: expected_def,
                args: expected_args,
            },
        ) => {
            let actual_union = types.union_def(*actual_def);
            let expected_union = types.union_def(*expected_def);

            if let (Some(actual_union), Some(expected_union)) = (actual_union, expected_union) {
                if actual_def == expected_def && actual_args.len() == expected_args.len() {
                    return args_subtype_with(
                        types,
                        *actual_def,
                        actual_args,
                        actual_subst,
                        expected_args,
                        expected_subst,
                    );
                }
                let actual_subst = union_substitution(types, actual_args, actual_subst);
                let expected_subst = union_substitution(types, expected_args, expected_subst);
                return actual_union.members.iter().all(|actual_member| {
                    expected_union.members.iter().any(|expected_member| {
                        is_subtype_with(
                            types,
                            *actual_member,
                            &actual_subst,
                            *expected_member,
                            &expected_subst,
                        )
                    })
                });
            }

            if actual_def == expected_def && actual_args.len() == expected_args.len() {
                return args_subtype_with(
                    types,
                    *actual_def,
                    actual_args,
                    actual_subst,
                    expected_args,
                    expected_subst,
                );
            }

            if let Some(expected_union) = expected_union {
                let expected_subst = union_substitution(types, expected_args, expected_subst);
                return expected_union.members.iter().any(|member| {
                    is_subtype_with(types, actual, actual_subst, *member, &expected_subst)
                });
            }

            if let Some(actual_union) = actual_union {
                let actual_subst = union_substitution(types, actual_args, actual_subst);
                return actual_union.members.iter().all(|member| {
                    is_subtype_with(types, *member, &actual_subst, expected, expected_subst)
                });
            }

            false
        }
        (
            Type::Forall {
                params: actual_params,
                body: actual_body,
            },
            Type::Forall {
                params: expected_params,
                body: expected_body,
            },
        ) => {
            actual_params.len() == expected_params.len()
                && alpha_eq(types, *actual_body, *expected_body, &BTreeMap::new())
        }
        (Type::Forall { params, body }, _) => {
            instantiate_forall_subtype(types, params, *body, expected)
        }
        (_, Type::Forall { .. }) => false,
        (Type::Io(actual), Type::Io(expected)) => {
            is_subtype_with(types, *actual, actual_subst, *expected, expected_subst)
        }
        (
            Type::Fun {
                params: actual_params,
                ret: actual_ret,
            },
            Type::Fun {
                params: expected_params,
                ret: expected_ret,
            },
        ) => {
            actual_params.len() == expected_params.len()
                && actual_params
                    .iter()
                    .zip(expected_params.iter())
                    .all(|(a, e)| is_subtype_with(types, *e, expected_subst, *a, actual_subst))
                && is_subtype_with(
                    types,
                    *actual_ret,
                    actual_subst,
                    *expected_ret,
                    expected_subst,
                )
        }
        (
            Type::App {
                func: actual_func,
                args: actual_args,
            },
            Type::App {
                func: expected_func,
                args: expected_args,
            },
        ) => {
            is_subtype_with(
                types,
                *actual_func,
                actual_subst,
                *expected_func,
                expected_subst,
            ) && actual_args.len() == expected_args.len()
                && actual_args
                    .iter()
                    .zip(expected_args.iter())
                    .all(|(a, e)| is_subtype_with(types, *a, actual_subst, *e, expected_subst))
        }
        (Type::Prim(Prim::Nat), Type::Prim(Prim::Int))
        | (Type::Prim(Prim::Nat), Type::Prim(Prim::Rat))
        | (Type::Prim(Prim::Int), Type::Prim(Prim::Rat)) => true,
        (Type::Tuple(actual_items), Type::Tuple(expected_items)) => {
            actual_items.len() == expected_items.len()
                && actual_items
                    .iter()
                    .zip(expected_items.iter())
                    .all(|(a, e)| is_subtype_with(types, *a, actual_subst, *e, expected_subst))
        }
        (_, Type::Prim(Prim::Any)) => true,
        (Type::Prim(Prim::Nothing), _) => true,
        (Type::Fun { params, ret }, Type::Io(inner)) if params.is_empty() => {
            is_subtype_with(types, *ret, actual_subst, *inner, expected_subst)
        }
        (Type::Dict(a), Type::Dict(b)) => a == b,
        (
            Type::Contract {
                base: actual_base,
                contract: actual_contract,
            },
            Type::Contract {
                base: expected_base,
                contract: expected_contract,
            },
        ) => {
            is_subtype_with(
                types,
                *actual_base,
                actual_subst,
                *expected_base,
                expected_subst,
            ) && contracts_compatible(types, *actual_contract, *expected_contract)
        }
        (
            Type::Contract {
                base: actual_base, ..
            },
            _,
        ) => is_subtype_with(types, *actual_base, actual_subst, expected, expected_subst),
        (_, Type::Contract { .. }) => false,
        (_, Type::Named { def, args }) if types.union_def(*def).is_some() => {
            let Some(union) = types.union_def(*def) else {
                return false;
            };
            let subst = union_substitution(types, args, expected_subst);
            union
                .members
                .iter()
                .any(|member| is_subtype_with(types, actual, actual_subst, *member, &subst))
        }
        _ => false,
    }
}

fn unwrap_contract(types: &TypeTable, ty: TypeId) -> (TypeId, Option<u32>) {
    match types.get(ty).clone() {
        Type::Contract { base, contract } => (base, Some(contract)),
        _ => (ty, None),
    }
}

fn contracts_compatible(types: &TypeTable, actual: u32, expected: u32) -> bool {
    let (Some(actual), Some(expected)) = (types.contract_def(actual), types.contract_def(expected))
    else {
        return false;
    };
    actual.pre.len() == expected.pre.len()
        && actual.post.len() == expected.post.len()
        && actual
            .pre
            .iter()
            .zip(expected.pre.iter())
            .all(|(a, e)| Lowerer::prop_eq_ignore_span(a, e))
        && actual
            .post
            .iter()
            .zip(expected.post.iter())
            .all(|(a, e)| Lowerer::prop_eq_ignore_span(a, e))
}

fn alpha_eq(
    types: &TypeTable,
    actual: TypeId,
    expected: TypeId,
    bound: &BTreeMap<u32, u32>,
) -> bool {
    if actual == expected {
        return true;
    }
    match (types.get(actual), types.get(expected)) {
        (Type::Prim(a), Type::Prim(b)) => a == b,
        (Type::Param(a), Type::Param(b)) => match bound.get(b) {
            Some(mapped) => mapped == a,
            None => a == b,
        },
        (Type::Io(a), Type::Io(b)) => alpha_eq(types, *a, *b, bound),
        (Type::Tuple(a), Type::Tuple(b)) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b.iter())
                    .all(|(a, b)| alpha_eq(types, *a, *b, bound))
        }
        (
            Type::Named {
                def: actual_def,
                args: actual_args,
            },
            Type::Named {
                def: expected_def,
                args: expected_args,
            },
        ) => {
            actual_def == expected_def
                && actual_args.len() == expected_args.len()
                && actual_args
                    .iter()
                    .zip(expected_args.iter())
                    .all(|(a, b)| alpha_eq(types, *a, *b, bound))
        }
        (
            Type::App {
                func: actual_func,
                args: actual_args,
            },
            Type::App {
                func: expected_func,
                args: expected_args,
            },
        ) => {
            alpha_eq(types, *actual_func, *expected_func, bound)
                && actual_args.len() == expected_args.len()
                && actual_args
                    .iter()
                    .zip(expected_args.iter())
                    .all(|(a, b)| alpha_eq(types, *a, *b, bound))
        }
        (
            Type::Fun {
                params: actual_params,
                ret: actual_ret,
            },
            Type::Fun {
                params: expected_params,
                ret: expected_ret,
            },
        ) => {
            actual_params.len() == expected_params.len()
                && actual_params
                    .iter()
                    .zip(expected_params.iter())
                    .all(|(a, b)| alpha_eq(types, *a, *b, bound))
                && alpha_eq(types, *actual_ret, *expected_ret, bound)
        }
        (Type::Union(actual_members), Type::Union(expected_members)) => {
            actual_members.len() == expected_members.len()
                && actual_members
                    .iter()
                    .zip(expected_members.iter())
                    .all(|(a, b)| alpha_eq(types, *a, *b, bound))
        }
        (
            Type::Forall {
                params: actual_params,
                body: actual_body,
            },
            Type::Forall {
                params: expected_params,
                body: expected_body,
            },
        ) => {
            if actual_params.len() != expected_params.len() {
                return false;
            }
            let mut inner = bound.clone();
            for ((actual_index, _), (expected_index, _)) in
                actual_params.iter().zip(expected_params.iter())
            {
                inner.insert(*expected_index, *actual_index);
            }
            alpha_eq(types, *actual_body, *expected_body, &inner)
        }
        (
            Type::Contract {
                base: actual_base,
                contract: actual_contract,
            },
            Type::Contract {
                base: expected_base,
                contract: expected_contract,
            },
        ) => {
            alpha_eq(types, *actual_base, *expected_base, bound)
                && contracts_compatible(types, *actual_contract, *expected_contract)
        }
        (Type::Dict(a), Type::Dict(b)) => a == b,
        _ => false,
    }
}

fn unify_union_member(
    types: &TypeTable,
    pattern_def: DefId,
    pattern_args: &[TypeId],
    actual: TypeId,
    subst: &mut BTreeMap<u32, TypeId>,
    bound: &BTreeMap<u32, u32>,
) -> bool {
    let Some(actual_def) = type_head_def(types, actual) else {
        return false;
    };
    let Some(union) = types.union_def(pattern_def) else {
        return false;
    };
    let Some(member) = union
        .members
        .iter()
        .find(|member| type_head_def(types, **member) == Some(actual_def))
    else {
        return false;
    };
    let mut trial = subst.clone();
    if unify_member_with_union_args(types, *member, pattern_args, actual, &mut trial, bound) {
        *subst = trial;
        true
    } else {
        false
    }
}

fn unify_member_with_union_args(
    types: &TypeTable,
    member: TypeId,
    union_args: &[TypeId],
    actual: TypeId,
    subst: &mut BTreeMap<u32, TypeId>,
    bound: &BTreeMap<u32, u32>,
) -> bool {
    if let Type::Param(index) = types.get(member).clone() {
        let Some(pattern) = union_args.get(index as usize) else {
            return false;
        };
        return unify_pattern_bound(types, *pattern, actual, subst, bound);
    }
    match (types.get(member).clone(), types.get(actual).clone()) {
        (
            Type::Named {
                def: member_def,
                args: member_args,
            },
            Type::Named {
                def: actual_def,
                args: actual_args,
            },
        ) if member_def == actual_def && member_args.len() == actual_args.len() => member_args
            .iter()
            .zip(actual_args.iter())
            .all(|(member, actual)| {
                unify_member_with_union_args(types, *member, union_args, *actual, subst, bound)
            }),
        (
            Type::App {
                func: member_func,
                args: member_args,
            },
            Type::App {
                func: actual_func,
                args: actual_args,
            },
        ) if member_args.len() == actual_args.len() => {
            unify_pattern_bound(types, member_func, actual_func, subst, bound)
                && member_args
                    .iter()
                    .zip(actual_args.iter())
                    .all(|(member, actual)| {
                        unify_member_with_union_args(
                            types, *member, union_args, *actual, subst, bound,
                        )
                    })
        }
        (Type::Io(member), Type::Io(actual)) => {
            unify_member_with_union_args(types, member, union_args, actual, subst, bound)
        }
        (
            Type::Fun {
                params: member_params,
                ret: member_ret,
            },
            Type::Fun {
                params: actual_params,
                ret: actual_ret,
            },
        ) if member_params.len() == actual_params.len() => {
            member_params
                .iter()
                .zip(actual_params.iter())
                .all(|(member, actual)| {
                    unify_member_with_union_args(types, *member, union_args, *actual, subst, bound)
                })
                && unify_member_with_union_args(
                    types, member_ret, union_args, actual_ret, subst, bound,
                )
        }
        _ => unify_pattern_bound(types, member, actual, subst, bound),
    }
}

fn contains_param(types: &TypeTable, ty: TypeId) -> bool {
    match types.get(ty) {
        Type::Param(_) => true,
        Type::Io(inner) => contains_param(types, *inner),
        Type::Named { args, .. } => args.iter().any(|arg| contains_param(types, *arg)),
        Type::App { func, args } => {
            contains_param(types, *func) || args.iter().any(|arg| contains_param(types, *arg))
        }
        Type::Forall { body, .. } => contains_param(types, *body),
        Type::Union(members) => members.iter().any(|member| contains_param(types, *member)),
        Type::Fun { params, ret } => {
            params.iter().any(|param| contains_param(types, *param)) || contains_param(types, *ret)
        }
        Type::Tuple(items) => items.iter().any(|item| contains_param(types, *item)),
        Type::Contract { base, .. } => contains_param(types, *base),
        Type::Prim(_) | Type::Dict(_) => false,
    }
}

fn contains_param_in(types: &TypeTable, ty: TypeId, params: &BTreeSet<u32>) -> bool {
    match types.get(ty) {
        Type::Param(index) => params.contains(index),
        Type::Prim(_) | Type::Dict(_) => false,
        Type::Io(inner) => contains_param_in(types, *inner, params),
        Type::Fun { params: ps, ret } => {
            ps.iter()
                .any(|param| contains_param_in(types, *param, params))
                || contains_param_in(types, *ret, params)
        }
        Type::Named { args, .. } => args
            .iter()
            .any(|arg| contains_param_in(types, *arg, params)),
        Type::App { func, args } => {
            contains_param_in(types, *func, params)
                || args
                    .iter()
                    .any(|arg| contains_param_in(types, *arg, params))
        }
        Type::Union(members) => members
            .iter()
            .any(|member| contains_param_in(types, *member, params)),
        Type::Forall { body, .. } => contains_param_in(types, *body, params),
        Type::Tuple(items) => items
            .iter()
            .any(|item| contains_param_in(types, *item, params)),
        Type::Contract { base, .. } => contains_param_in(types, *base, params),
    }
}

/// Match a polymorphic value's body against an expected type, allowing
/// unbound parameters in `expected` to be bound in `outer`.
fn match_forall_value(
    types: &TypeTable,
    pattern: TypeId,
    expected: TypeId,
    forall_params: &BTreeSet<u32>,
    inner: &mut BTreeMap<u32, TypeId>,
    outer: &mut BTreeMap<u32, TypeId>,
) -> bool {
    if let Type::Param(index) = types.get(pattern).clone() {
        if let Some(bound) = inner.get(&index).copied() {
            return match_forall_value(types, bound, expected, forall_params, inner, outer);
        }
        if forall_params.contains(&index) {
            if let Type::Param(expected_index) = types.get(expected).clone() {
                if let Some(bound) = outer.get(&expected_index).copied() {
                    return match_forall_value(types, pattern, bound, forall_params, inner, outer);
                }
                outer.insert(expected_index, pattern);
                return true;
            }
            inner.insert(index, expected);
            return true;
        }
    }

    if let Type::Param(index) = types.get(expected).clone() {
        if let Some(bound) = outer.get(&index).copied() {
            return match_forall_value(types, pattern, bound, forall_params, inner, outer);
        }
        outer.insert(index, pattern);
        return true;
    }

    if pattern == expected {
        return true;
    }

    match (types.get(pattern).clone(), types.get(expected).clone()) {
        (
            Type::Fun {
                params: pattern_params,
                ret: pattern_ret,
            },
            Type::Fun {
                params: expected_params,
                ret: expected_ret,
            },
        ) if pattern_params.len() == expected_params.len() => {
            pattern_params
                .iter()
                .zip(expected_params.iter())
                .all(|(pattern, expected)| {
                    match_forall_value(types, *pattern, *expected, forall_params, inner, outer)
                })
                && match_forall_value(
                    types,
                    pattern_ret,
                    expected_ret,
                    forall_params,
                    inner,
                    outer,
                )
        }
        (Type::Io(pattern), Type::Io(expected)) => {
            match_forall_value(types, pattern, expected, forall_params, inner, outer)
        }
        (
            Type::Named {
                def: pattern_def,
                args: pattern_args,
            },
            Type::Named {
                def: expected_def,
                args: expected_args,
            },
        ) if pattern_def == expected_def && pattern_args.len() == expected_args.len() => {
            pattern_args
                .iter()
                .zip(expected_args.iter())
                .all(|(pattern, expected)| {
                    match_forall_value(types, *pattern, *expected, forall_params, inner, outer)
                })
        }
        (
            Type::App {
                func: pattern_func,
                args: pattern_args,
            },
            Type::App {
                func: expected_func,
                args: expected_args,
            },
        ) if pattern_args.len() == expected_args.len() => {
            match_forall_value(
                types,
                pattern_func,
                expected_func,
                forall_params,
                inner,
                outer,
            ) && pattern_args
                .iter()
                .zip(expected_args.iter())
                .all(|(pattern, expected)| {
                    match_forall_value(types, *pattern, *expected, forall_params, inner, outer)
                })
        }
        (Type::Union(pattern), Type::Union(expected)) if pattern.len() == expected.len() => pattern
            .iter()
            .zip(expected.iter())
            .all(|(pattern, expected)| {
                match_forall_value(types, *pattern, *expected, forall_params, inner, outer)
            }),
        (Type::Prim(pattern), Type::Prim(expected)) => pattern == expected,
        (Type::Dict(pattern), Type::Dict(expected)) => pattern == expected,
        _ => {
            if contains_param_in(types, pattern, forall_params) {
                false
            } else {
                is_subtype(types, pattern, expected)
            }
        }
    }
}

fn unify_pattern(
    types: &TypeTable,
    pattern: TypeId,
    actual: TypeId,
    subst: &mut BTreeMap<u32, TypeId>,
) -> bool {
    unify_pattern_bound(types, pattern, actual, subst, &BTreeMap::new())
}

fn unify_pattern_bound(
    types: &TypeTable,
    pattern: TypeId,
    actual: TypeId,
    subst: &mut BTreeMap<u32, TypeId>,
    bound: &BTreeMap<u32, u32>,
) -> bool {
    if let Type::Param(index) = types.get(pattern).clone() {
        if let Some(actual_index) = bound.get(&index) {
            return matches!(types.get(actual), Type::Param(other) if other == actual_index);
        }
        if let Some(binding) = subst.get(&index) {
            if *binding == actual {
                return true;
            }
            if is_subtype(types, actual, *binding) {
                return true;
            }
            if is_subtype(types, *binding, actual) {
                subst.insert(index, actual);
                return true;
            }
            return false;
        }
        subst.insert(index, actual);
        return true;
    }

    if pattern == actual {
        // Still descend so that any type parameters nested inside an
        // already-equal type get an explicit (identity) binding.
        if !contains_param(types, pattern) {
            return true;
        }
    }

    match (types.get(pattern).clone(), types.get(actual).clone()) {
        (
            Type::Forall {
                params: pattern_params,
                body: pattern_body,
            },
            Type::Forall {
                params: actual_params,
                body: actual_body,
            },
        ) if pattern_params.len() == actual_params.len() => {
            let mut inner = bound.clone();
            for ((pattern_index, _), (actual_index, _)) in
                pattern_params.iter().zip(actual_params.iter())
            {
                inner.insert(*pattern_index, *actual_index);
            }
            unify_pattern_bound(types, pattern_body, actual_body, subst, &inner)
        }
        (Type::Forall { .. }, _) | (_, Type::Forall { .. }) => false,
        (
            Type::App {
                func,
                args: pattern_args,
            },
            Type::Named {
                def,
                args: actual_args,
            },
        ) if pattern_args.len() == actual_args.len() => {
            let Some(constructor) = types.type_of_def(def) else {
                return false;
            };
            unify_pattern_bound(types, func, constructor, subst, bound)
                && pattern_args
                    .iter()
                    .zip(actual_args.iter())
                    .all(|(pattern, actual)| {
                        unify_pattern_bound(types, *pattern, *actual, subst, bound)
                    })
        }
        (
            Type::App {
                func: pattern_func,
                args: pattern_args,
            },
            Type::App {
                func: actual_func,
                args: actual_args,
            },
        ) if pattern_args.len() == actual_args.len() => {
            unify_pattern_bound(types, pattern_func, actual_func, subst, bound)
                && pattern_args
                    .iter()
                    .zip(actual_args.iter())
                    .all(|(pattern, actual)| {
                        unify_pattern_bound(types, *pattern, *actual, subst, bound)
                    })
        }
        (Type::Io(p), Type::Io(a)) => unify_pattern_bound(types, p, a, subst, bound),
        (Type::Named { def: pd, args: pa }, Type::Named { def: ad, args: aa })
            if pd == ad && pa.len() == aa.len() =>
        {
            pa.iter()
                .zip(aa.iter())
                .all(|(p, a)| unify_pattern_bound(types, *p, *a, subst, bound))
        }
        (
            Type::Fun {
                params: pp,
                ret: pr,
            },
            Type::Fun {
                params: ap,
                ret: ar,
            },
        ) if pp.len() == ap.len() => {
            pp.iter()
                .zip(ap.iter())
                .all(|(p, a)| unify_pattern_bound(types, *p, *a, subst, bound))
                && unify_pattern_bound(types, pr, ar, subst, bound)
        }
        (Type::Union(pm), Type::Union(am)) if pm.len() == am.len() => pm
            .iter()
            .zip(am.iter())
            .all(|(p, a)| unify_pattern_bound(types, *p, *a, subst, bound)),
        (Type::Union(members), _) => {
            for member in members {
                let mut trial = subst.clone();
                if unify_pattern_bound(types, member, actual, &mut trial, bound) {
                    *subst = trial;
                    return true;
                }
            }
            false
        }
        (Type::Named { def, args }, _) if types.union_def(def).is_some() => {
            unify_union_member(types, def, &args, actual, subst, bound)
        }
        (Type::Prim(p), Type::Prim(a)) => p == a,
        (
            Type::Contract {
                base: pattern_base, ..
            },
            Type::Contract {
                base: actual_base, ..
            },
        ) => unify_pattern_bound(types, pattern_base, actual_base, subst, bound),
        (Type::Tuple(pattern_items), Type::Tuple(actual_items)) => {
            pattern_items.len() == actual_items.len()
                && pattern_items
                    .iter()
                    .zip(actual_items.iter())
                    .all(|(pattern, actual)| {
                        unify_pattern_bound(types, *pattern, *actual, subst, bound)
                    })
        }
        (Type::Dict(p), Type::Dict(a)) => p == a,
        _ => is_subtype(types, actual, pattern),
    }
}

fn unify(types: &TypeTable, a: TypeId, b: TypeId) -> Option<TypeId> {
    if a == b {
        Some(a)
    } else if is_subtype(types, a, b) {
        Some(b)
    } else if is_subtype(types, b, a) {
        Some(a)
    } else {
        None
    }
}

fn scoped_get<'a, T>(map: &'a BTreeMap<String, T>, module: &str, name: &str) -> Option<&'a T> {
    if name.contains('.') {
        return map.get(name);
    }
    let mut scope = module;
    loop {
        if !scope.is_empty() {
            if let Some(value) = map.get(&format!("{scope}.{name}")) {
                return Some(value);
            }
        }
        match scope.rfind('.') {
            Some(position) => scope = &scope[..position],
            None => break,
        }
    }
    map.get(name)
}

fn lookup_type(type_names: &BTreeMap<String, TypeId>, module: &str, name: &str) -> Option<TypeId> {
    scoped_get(type_names, module, name).copied()
}

fn type_head_def(types: &TypeTable, ty: TypeId) -> Option<DefId> {
    match types.get(ty) {
        Type::Named { def, .. } => Some(*def),
        Type::App { func, .. } => match types.get(*func) {
            Type::Named { def, .. } => Some(*def),
            _ => None,
        },
        _ => None,
    }
}

fn dollar_param_index(name: &str) -> Option<u32> {
    let rest = name.strip_prefix('$')?;
    if rest.is_empty() || !rest.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    rest.parse::<u32>().ok()
}

fn collect_dollar_refs_prop(prop: &Prop, out: &mut BTreeSet<u32>) {
    match &prop.kind {
        PropKind::True | PropKind::False | PropKind::Atom(_) => {}
        PropKind::Rel { lhs, rhs, .. } => {
            collect_dollar_refs_term(lhs, out);
            collect_dollar_refs_term(rhs, out);
        }
        PropKind::TypeOf { term, .. } => collect_dollar_refs_term(term, out),
        PropKind::And(lhs, rhs)
        | PropKind::Or(lhs, rhs)
        | PropKind::Implies(lhs, rhs)
        | PropKind::Iff(lhs, rhs) => {
            collect_dollar_refs_prop(lhs, out);
            collect_dollar_refs_prop(rhs, out);
        }
        PropKind::Not(inner) => collect_dollar_refs_prop(inner, out),
        PropKind::Companion { args, .. } | PropKind::Custom { args, .. } => {
            for arg in args {
                collect_dollar_refs_term(arg, out);
            }
        }
        PropKind::Forall { body, .. }
        | PropKind::Exists { body, .. }
        | PropKind::ForallProp { body, .. }
        | PropKind::ExistsProp { body, .. } => collect_dollar_refs_prop(body, out),
    }
}

fn collect_dollar_refs_term(term: &Term, out: &mut BTreeSet<u32>) {
    match term {
        Term::Var(name) => {
            if let Some(index) = dollar_param_index(name) {
                out.insert(index);
            }
        }
        Term::Nat(_)
        | Term::Rat(_, _)
        | Term::Str(_)
        | Term::Bool(_)
        | Term::Null
        | Term::SelfValue => {}
        Term::Add(lhs, rhs)
        | Term::Sub(lhs, rhs)
        | Term::Mul(lhs, rhs)
        | Term::Div(lhs, rhs)
        | Term::Cmp { lhs, rhs, .. } => {
            collect_dollar_refs_term(lhs, out);
            collect_dollar_refs_term(rhs, out);
        }
        Term::App { func, args } => {
            collect_dollar_refs_term(func, out);
            for arg in args {
                collect_dollar_refs_term(arg, out);
            }
        }
        Term::Field { receiver, .. } => collect_dollar_refs_term(receiver, out),
        Term::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_dollar_refs_term(cond, out);
            collect_dollar_refs_term(then_branch, out);
            collect_dollar_refs_term(else_branch, out);
        }
        Term::Lambda { body, .. } => collect_dollar_refs_term(body, out),
        Term::Match { scrutinee, arms } => {
            collect_dollar_refs_term(scrutinee, out);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    collect_dollar_refs_term(guard, out);
                }
                collect_dollar_refs_term(&arm.body, out);
            }
        }
    }
}

/// Rewrites `$n` positional references in a function's declared contract to the
/// corresponding parameter names so body-level checking sees ordinary names.
fn normalize_param_refs(
    props: &mut [Prop],
    names: &[String],
    span: subl_ir::Span,
    diags: &mut Vec<Diagnostic>,
) {
    let mut refs = BTreeSet::new();
    for prop in props.iter() {
        collect_dollar_refs_prop(prop, &mut refs);
    }
    if refs.is_empty() {
        return;
    }
    let mut renaming = BTreeMap::new();
    for index in refs {
        if index == 0 {
            diags.push(
                Diagnostic::error("E-PARAM-REF-INDEX", "`$0` 不是合法参数引用，编号从 1 开始")
                    .with_span(span),
            );
        } else if index as usize > names.len() {
            diags.push(
                Diagnostic::error(
                    "E-PARAM-REF-ARITY",
                    format!("`${index}` 超出参数数量 {}", names.len()),
                )
                .with_span(span),
            );
        } else {
            renaming.insert(format!("${index}"), names[index as usize - 1].clone());
        }
    }
    if renaming.is_empty() {
        return;
    }
    for prop in props.iter_mut() {
        *prop = Lowerer::rename_prop_with(prop, &renaming);
    }
}

/// Rewrites parameter names to positional `$n` references so that contracts
/// stored in function value types compare positionally across declarations.
fn positional_contract(props: &[Prop], names: &[String]) -> Vec<Prop> {
    if names.is_empty() {
        return props.to_vec();
    }
    let renaming: BTreeMap<String, String> = names
        .iter()
        .enumerate()
        .map(|(index, name)| (name.clone(), format!("${}", index + 1)))
        .collect();
    props
        .iter()
        .map(|prop| Lowerer::rename_prop_with(prop, &renaming))
        .collect()
}

fn substitute_prop_types_in(
    types: &mut TypeTable,
    prop: &Prop,
    subst: &BTreeMap<u32, TypeId>,
) -> Prop {
    let kind = match &prop.kind {
        PropKind::Atom(name) => PropKind::Atom(name.clone()),
        PropKind::True => PropKind::True,
        PropKind::False => PropKind::False,
        PropKind::Rel { op, lhs, rhs } => PropKind::Rel {
            op: *op,
            lhs: lhs.clone(),
            rhs: rhs.clone(),
        },
        PropKind::TypeOf { term, ty } => PropKind::TypeOf {
            term: term.clone(),
            ty: substitute_type(types, *ty, subst),
        },
        PropKind::And(lhs, rhs) => PropKind::And(
            Box::new(substitute_prop_types_in(types, lhs, subst)),
            Box::new(substitute_prop_types_in(types, rhs, subst)),
        ),
        PropKind::Or(lhs, rhs) => PropKind::Or(
            Box::new(substitute_prop_types_in(types, lhs, subst)),
            Box::new(substitute_prop_types_in(types, rhs, subst)),
        ),
        PropKind::Implies(lhs, rhs) => PropKind::Implies(
            Box::new(substitute_prop_types_in(types, lhs, subst)),
            Box::new(substitute_prop_types_in(types, rhs, subst)),
        ),
        PropKind::Iff(lhs, rhs) => PropKind::Iff(
            Box::new(substitute_prop_types_in(types, lhs, subst)),
            Box::new(substitute_prop_types_in(types, rhs, subst)),
        ),
        PropKind::Not(inner) => {
            PropKind::Not(Box::new(substitute_prop_types_in(types, inner, subst)))
        }
        PropKind::Forall { name, ty, body } => PropKind::Forall {
            name: name.clone(),
            ty: substitute_type(types, *ty, subst),
            body: Box::new(substitute_prop_types_in(types, body, subst)),
        },
        PropKind::Exists { name, ty, body } => PropKind::Exists {
            name: name.clone(),
            ty: substitute_type(types, *ty, subst),
            body: Box::new(substitute_prop_types_in(types, body, subst)),
        },
        PropKind::ForallProp { name, body } => PropKind::ForallProp {
            name: name.clone(),
            body: Box::new(substitute_prop_types_in(types, body, subst)),
        },
        PropKind::ExistsProp { name, body } => PropKind::ExistsProp {
            name: name.clone(),
            body: Box::new(substitute_prop_types_in(types, body, subst)),
        },
        PropKind::Companion {
            name,
            type_args,
            args,
        } => PropKind::Companion {
            name: name.clone(),
            type_args: type_args
                .iter()
                .map(|ty| substitute_type(types, *ty, subst))
                .collect(),
            args: args.clone(),
        },
        PropKind::Custom { name, args } => PropKind::Custom {
            name: name.clone(),
            args: args.clone(),
        },
    };
    Prop {
        kind,
        span: prop.span,
    }
}

fn substitute_type(types: &mut TypeTable, ty: TypeId, subst: &BTreeMap<u32, TypeId>) -> TypeId {
    match types.get(ty).clone() {
        Type::Param(index) => subst.get(&index).copied().unwrap_or(ty),
        Type::Io(inner) => {
            let inner = substitute_type(types, inner, subst);
            types.io(inner)
        }
        Type::Fun { params, ret } => {
            let params = params
                .into_iter()
                .map(|param| substitute_type(types, param, subst))
                .collect();
            let ret = substitute_type(types, ret, subst);
            types.intern(Type::Fun { params, ret })
        }
        Type::Named { def, args } => {
            let args = args
                .into_iter()
                .map(|arg| substitute_type(types, arg, subst))
                .collect();
            types.intern(Type::Named { def, args })
        }
        Type::App { func, args } => {
            let func = substitute_type(types, func, subst);
            let args: Vec<TypeId> = args
                .into_iter()
                .map(|arg| substitute_type(types, arg, subst))
                .collect();
            if let Type::Named {
                def,
                args: existing,
            } = types.get(func).clone()
            {
                if existing.is_empty() {
                    return types.intern(Type::Named { def, args });
                }
            }
            types.intern(Type::App { func, args })
        }
        Type::Forall { params, body } => {
            let mut inner = subst.clone();
            for (index, _) in &params {
                inner.remove(index);
            }
            let body = substitute_type(types, body, &inner);
            types.intern(Type::Forall { params, body })
        }
        Type::Union(members) => {
            let members = members
                .into_iter()
                .map(|member| substitute_type(types, member, subst))
                .collect();
            normalize_union(types, members)
        }
        Type::Tuple(items) => {
            let items = items
                .into_iter()
                .map(|item| substitute_type(types, item, subst))
                .collect();
            types.intern(Type::Tuple(items))
        }
        Type::Contract { base, contract } => {
            let base = substitute_type(types, base, subst);
            let pre = types
                .contract_def(contract)
                .map(|def| def.pre.clone())
                .unwrap_or_default();
            let post = types
                .contract_def(contract)
                .map(|def| def.post.clone())
                .unwrap_or_default();
            let pre = pre
                .iter()
                .map(|prop| substitute_prop_types_in(types, prop, subst))
                .collect();
            let post = post
                .iter()
                .map(|prop| substitute_prop_types_in(types, prop, subst))
                .collect();
            let contract = types.intern_contract(pre, post);
            types.intern(Type::Contract { base, contract })
        }
        Type::Prim(_) | Type::Dict(_) => ty,
    }
}

fn module_path(ast: &ExprAst) -> Option<String> {
    match &ast.kind {
        ExprKindAst::Var(name) => Some(name.clone()),
        ExprKindAst::Field { receiver, name } => {
            let mut path = module_path(receiver)?;
            path.push('.');
            path.push_str(name);
            Some(path)
        }
        _ => None,
    }
}

fn qualified(module: &str, name: &str) -> String {
    if module.is_empty() {
        name.to_string()
    } else {
        format!("{module}.{name}")
    }
}

fn mangle(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else if !ch.is_ascii() {
            out.push('u');
            out.push_str(&format!("{:x}", ch as u32));
        } else {
            out.push('_');
        }
    }
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    if is_js_reserved(&out) {
        out.push('_');
    }
    out
}

fn is_js_reserved(name: &str) -> bool {
    matches!(
        name,
        "await"
            | "break"
            | "case"
            | "catch"
            | "class"
            | "const"
            | "continue"
            | "debugger"
            | "default"
            | "delete"
            | "do"
            | "else"
            | "enum"
            | "eval"
            | "arguments"
            | "export"
            | "extends"
            | "false"
            | "finally"
            | "for"
            | "function"
            | "if"
            | "implements"
            | "import"
            | "in"
            | "instanceof"
            | "interface"
            | "let"
            | "new"
            | "null"
            | "package"
            | "private"
            | "protected"
            | "public"
            | "return"
            | "static"
            | "super"
            | "switch"
            | "this"
            | "throw"
            | "true"
            | "try"
            | "typeof"
            | "var"
            | "void"
            | "while"
            | "with"
            | "yield"
    )
}

#[cfg(test)]
mod union_tests {
    use super::*;
    use subl_ir::UnionDef;

    #[test]
    fn absorbs_numeric_subtypes() {
        let mut types = TypeTable::new();
        let nat = types.prim(Prim::Nat);
        let int = types.prim(Prim::Int);
        let rat = types.prim(Prim::Rat);
        let result = normalize_union(&mut types, vec![nat, int, rat]);
        assert_eq!(result, rat);
    }

    #[test]
    fn handles_top_and_bottom() {
        let mut types = TypeTable::new();
        let nat = types.prim(Prim::Nat);
        let str_ty = types.prim(Prim::Str);
        let any = types.prim(Prim::Any);
        let nothing = types.prim(Prim::Nothing);
        assert_eq!(normalize_union(&mut types, vec![nothing, str_ty]), str_ty);
        assert_eq!(normalize_union(&mut types, vec![any, nat]), any);
        assert_eq!(normalize_union(&mut types, vec![nothing]), nothing);
    }

    #[test]
    fn flattens_and_dedups_nested_unions() {
        let mut types = TypeTable::new();
        let nat = types.prim(Prim::Nat);
        let str_ty = types.prim(Prim::Str);
        let inner = types.intern(Type::Union(vec![nat, str_ty]));
        let result = normalize_union(&mut types, vec![inner, nat]);
        let Type::Union(members) = types.get(result).clone() else {
            panic!("expected union, got {:?}", types.get(result));
        };
        assert_eq!(members, vec![nat, str_ty]);
    }

    #[test]
    fn empty_union_is_nothing() {
        let mut types = TypeTable::new();
        let nothing = types.prim(Prim::Nothing);
        assert_eq!(normalize_union(&mut types, Vec::new()), nothing);
    }

    #[test]
    fn generic_union_member_accepts_later_param() {
        let mut types = TypeTable::new();
        let str_ty = types.prim(Prim::Str);
        let ok = DefId(0);
        let err = DefId(1);
        let result = DefId(2);
        let param0 = types.intern(Type::Param(0));
        let param1 = types.intern(Type::Param(1));
        let ok_member = types.intern(Type::Named {
            def: ok,
            args: vec![param0],
        });
        let err_member = types.intern(Type::Named {
            def: err,
            args: vec![param1],
        });
        types.structs.push(StructDef {
            id: ok,
            name: "Ok".to_string(),
            fields: vec![FieldDef {
                name: "value".to_string(),
                ty: param0,
            }],
            singleton: false,
            type_params: vec!["T".to_string()],
            opaque: false,
        });
        types.structs.push(StructDef {
            id: err,
            name: "Err".to_string(),
            fields: vec![FieldDef {
                name: "error".to_string(),
                ty: param1,
            }],
            singleton: false,
            type_params: vec!["E".to_string()],
            opaque: false,
        });
        types.unions.push(UnionDef {
            id: result,
            name: "Result".to_string(),
            type_params: vec![
                TypeParamDef {
                    name: "T".to_string(),
                    kind: Kind::Type,
                    constraint: None,
                },
                TypeParamDef {
                    name: "E".to_string(),
                    kind: Kind::Type,
                    constraint: None,
                },
            ],
            members: vec![ok_member, err_member],
        });
        let actual = types.intern(Type::Named {
            def: ok,
            args: vec![param1],
        });
        let expected = types.intern(Type::Named {
            def: result,
            args: vec![param1, str_ty],
        });
        let expected_subst = union_substitution(&types, &[param1, str_ty], &BTreeMap::new());
        assert!(is_subtype_with(
            &types,
            param1,
            &BTreeMap::new(),
            param0,
            &expected_subst
        ));
        assert!(is_subtype_with(
            &types,
            actual,
            &BTreeMap::new(),
            ok_member,
            &expected_subst
        ));
        assert!(is_subtype(&types, actual, expected));
    }
}

#[cfg(test)]
mod feature_tests {
    #[test]
    fn warns_about_arrow_block_lambda() {
        let ir = crate::compile_source(
            "test.subl",
            "fun f(x: Nat): Nat = when(x) {\n    0 -> { 1 }\n    _ -> 2\n}\n",
        )
        .expect("compile");
        assert!(
            ir.diags.iter().any(|diag| diag.code == "W-ARROW-BLOCK"),
            "expected W-ARROW-BLOCK, got {:?}",
            ir.diags
        );
    }

    #[test]
    fn type_mismatch_shows_generic_arguments() {
        let ir = crate::compile_source(
            "test.subl",
            "struct Box[T](value: T)\nfun bad(b: Box[Nat]): Box[Str] = b",
        )
        .expect("compile");
        assert!(
            ir.diags.iter().any(|diag| {
                diag.code == "E-TYPE-MISMATCH"
                    && diag.message.contains("Box[Nat]")
                    && diag.message.contains("Box[Str]")
            }),
            "expected generic type labels, got {:?}",
            ir.diags
        );
    }
}

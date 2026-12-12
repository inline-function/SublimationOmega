//! Proof caches.
//!
//! Three layers, all memoisation only ("only cache success, keys are the
//! complete input, the cache can never change a result"):
//!
//! 1. the call-scoped memo in [`ProofCtx`](super::context::ProofCtx);
//! 2. the session cache [`ProofCache`] held by one [`Prover`](super::Prover);
//! 3. the process-wide [`PersistentCache`] backed by `target/.subl-proof-cache`.
//!
//! The persistent file format is versioned:
//!
//! ```text
//! subl-proof-cache v2
//! <hash:016x> <0|1>
//! …
//! ```
//!
//! Lines that do not parse (the header, or entries of an older format) are
//! ignored, so an upgrade never mis-reads old entries. Entry hashes combine a
//! namespace with the entry key; the namespace carries [`PROVER_VERSION`] and
//! the caller-provided context fingerprint (for lowering: the source digest and
//! the `TypeTable` schema fingerprint), so a semantic change or any input edit
//! invalidates the affected entries.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use subl_ir::{Prop, PropKind, Term, TypeId, TypeTable};

use super::outcome::Outcome;
use super::ProofTask;

/// Semantic version of proof search. Increment whenever a change can alter
/// which goals are proved (the persistent cache is invalidated by design).
pub const PROVER_VERSION: u64 = 2;

/// Header written at the top of the persistent cache file.
pub const CACHE_HEADER: &str = "subl-proof-cache v2";

// ── Fingerprints ─────────────────────────────────────────────────────────

/// Incremental structural fingerprint. `Debug` output is deliberately avoided:
/// fact sets can contain huge recursive definition terms.
#[derive(Default)]
pub struct Fingerprint(std::collections::hash_map::DefaultHasher);

impl Fingerprint {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn finish(self) -> u64 {
        self.0.finish()
    }

    pub fn u64(&mut self, value: u64) {
        value.hash(&mut self.0);
    }

    pub fn type_id(&mut self, ty: TypeId) {
        ty.0.hash(&mut self.0);
    }

    pub fn str(&mut self, value: &str) {
        value.hash(&mut self.0);
    }

    /// Hash a value through its `Debug` representation. Used only for small
    /// metadata records (type parameters, trait members' pre/post are hashed
    /// structurally elsewhere).
    pub fn debug<T: std::fmt::Debug>(&mut self, value: &T) {
        format!("{value:?}").hash(&mut self.0);
    }

    pub fn term(&mut self, term: &Term) {
        std::mem::discriminant(term).hash(&mut self.0);
        match term {
            Term::Nat(value) => value.hash(&mut self.0),
            Term::Rat(numerator, denominator) => {
                numerator.hash(&mut self.0);
                denominator.hash(&mut self.0);
            }
            Term::Str(value) => value.hash(&mut self.0),
            Term::Bool(value) => value.hash(&mut self.0),
            Term::Null | Term::SelfValue => {}
            Term::Var(name) => name.hash(&mut self.0),
            Term::Add(left, right)
            | Term::Sub(left, right)
            | Term::Mul(left, right)
            | Term::Div(left, right) => {
                self.term(left);
                self.term(right);
            }
            Term::App { func, args } => {
                self.term(func);
                for arg in args {
                    self.term(arg);
                }
            }
            Term::Field { receiver, name } => {
                self.term(receiver);
                name.hash(&mut self.0);
            }
            Term::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.term(cond);
                self.term(then_branch);
                self.term(else_branch);
            }
            Term::Lambda { params, body } => {
                for param in params {
                    param.hash(&mut self.0);
                }
                self.term(body);
            }
            Term::Cmp { op, lhs, rhs } => {
                std::mem::discriminant(op).hash(&mut self.0);
                self.term(lhs);
                self.term(rhs);
            }
            Term::Match { scrutinee, arms } => {
                self.term(scrutinee);
                for arm in arms {
                    self.pattern(&arm.pattern);
                    if let Some(guard) = &arm.guard {
                        self.term(guard);
                    }
                    self.term(&arm.body);
                }
            }
        }
    }

    fn pattern(&mut self, pattern: &subl_ir::TermPattern) {
        std::mem::discriminant(pattern).hash(&mut self.0);
        match pattern {
            subl_ir::TermPattern::Wild => {}
            subl_ir::TermPattern::Bind(name) => name.hash(&mut self.0),
            subl_ir::TermPattern::Ctor { name, bindings } => {
                name.hash(&mut self.0);
                for binding in bindings {
                    binding.hash(&mut self.0);
                }
            }
            subl_ir::TermPattern::Nat(value) => value.hash(&mut self.0),
            subl_ir::TermPattern::Str(value) => value.hash(&mut self.0),
            subl_ir::TermPattern::Bool(value) => value.hash(&mut self.0),
        }
    }

    pub fn prop(&mut self, prop: &Prop) {
        std::mem::discriminant(&prop.kind).hash(&mut self.0);
        match &prop.kind {
            PropKind::Atom(name) => name.hash(&mut self.0),
            PropKind::True | PropKind::False => {}
            PropKind::Rel { op, lhs, rhs } => {
                std::mem::discriminant(op).hash(&mut self.0);
                self.term(lhs);
                self.term(rhs);
            }
            PropKind::TypeOf { term, ty } => {
                self.term(term);
                self.type_id(*ty);
            }
            PropKind::And(left, right)
            | PropKind::Or(left, right)
            | PropKind::Implies(left, right)
            | PropKind::Iff(left, right) => {
                self.prop(left);
                self.prop(right);
            }
            PropKind::Not(inner) => self.prop(inner),
            PropKind::Companion {
                name,
                type_args,
                args,
            } => {
                name.hash(&mut self.0);
                for ty in type_args {
                    self.type_id(*ty);
                }
                for arg in args {
                    self.term(arg);
                }
            }
            PropKind::Custom { name, args } => {
                name.hash(&mut self.0);
                for arg in args {
                    self.term(arg);
                }
            }
            PropKind::Forall { name, ty, body } | PropKind::Exists { name, ty, body } => {
                name.hash(&mut self.0);
                self.type_id(*ty);
                self.prop(body);
            }
            PropKind::ForallProp { name, body } | PropKind::ExistsProp { name, body } => {
                name.hash(&mut self.0);
                self.prop(body);
            }
        }
    }
}

/// Fingerprint of a type table's complete content. Deterministic and
/// order-sensitive; equal tables (as `TypeTable: PartialEq` sees them) always
/// produce equal fingerprints.
pub fn types_fingerprint(types: &TypeTable) -> u64 {
    let mut f = Fingerprint::new();
    f.u64(types.types.len() as u64);
    for ty in &types.types {
        std::mem::discriminant(ty).hash(&mut f.0);
        match ty {
            subl_ir::Type::Prim(prim) => prim.hash(&mut f.0),
            subl_ir::Type::Named { def, args } => {
                def.0.hash(&mut f.0);
                for arg in args {
                    f.type_id(*arg);
                }
            }
            subl_ir::Type::Tuple(members) => {
                for member in members {
                    f.type_id(*member);
                }
            }
            subl_ir::Type::App { func, args } => {
                f.type_id(*func);
                for arg in args {
                    f.type_id(*arg);
                }
            }
            subl_ir::Type::Forall { params, body } => {
                for (param, kind) in params {
                    param.hash(&mut f.0);
                    kind.hash(&mut f.0);
                }
                f.type_id(*body);
            }
            subl_ir::Type::Union(members) => {
                for member in members {
                    f.type_id(*member);
                }
            }
            subl_ir::Type::Fun { params, ret } => {
                for param in params {
                    f.type_id(*param);
                }
                f.type_id(*ret);
            }
            subl_ir::Type::Io(inner) => f.type_id(*inner),
            subl_ir::Type::Param(index) => index.hash(&mut f.0),
            subl_ir::Type::Contract { base, contract } => {
                f.type_id(*base);
                contract.hash(&mut f.0);
            }
            subl_ir::Type::Dict(def) => def.0.hash(&mut f.0),
        }
    }
    f.u64(types.structs.len() as u64);
    for def in &types.structs {
        def.id.0.hash(&mut f.0);
        def.name.hash(&mut f.0);
        for field in &def.fields {
            field.name.hash(&mut f.0);
            f.type_id(field.ty);
        }
        def.singleton.hash(&mut f.0);
        for param in &def.type_params {
            param.hash(&mut f.0);
        }
        def.opaque.hash(&mut f.0);
    }
    f.u64(types.unions.len() as u64);
    for def in &types.unions {
        def.id.0.hash(&mut f.0);
        def.name.hash(&mut f.0);
        f.debug(&def.type_params);
        for member in &def.members {
            f.type_id(*member);
        }
    }
    f.u64(types.aliases.len() as u64);
    for def in &types.aliases {
        def.id.0.hash(&mut f.0);
        def.name.hash(&mut f.0);
        f.debug(&def.type_params);
        f.type_id(def.target);
    }
    f.u64(types.traits.len() as u64);
    for def in &types.traits {
        def.id.0.hash(&mut f.0);
        def.name.hash(&mut f.0);
        f.debug(&def.type_params);
        for parent in &def.parents {
            parent.0.hash(&mut f.0);
        }
        for args in &def.parent_args {
            for arg in args {
                f.type_id(*arg);
            }
        }
        for member in &def.members {
            member.name.hash(&mut f.0);
            f.debug(&member.type_params);
            for param in &member.params {
                f.type_id(*param);
            }
            f.type_id(member.ret);
            for name in &member.param_names {
                name.hash(&mut f.0);
            }
            for pre in &member.pre {
                f.prop(pre);
            }
            for post in &member.post {
                f.prop(post);
            }
        }
    }
    f.u64(types.contracts.len() as u64);
    for contract in &types.contracts {
        for pre in &contract.pre {
            f.prop(pre);
        }
        for post in &contract.post {
            f.prop(post);
        }
    }
    f.finish()
}

/// Namespace for the persistent cache: prover semantics plus the caller's
/// context fingerprint (e.g. a source digest and the type schema).
pub fn namespace(context_fingerprint: u64) -> u64 {
    let mut f = Fingerprint::new();
    f.u64(PROVER_VERSION);
    f.u64(context_fingerprint);
    f.finish()
}

/// Fingerprint of one complete proof input.
pub fn task_key(task: &ProofTask<'_>) -> u64 {
    let mut f = Fingerprint::new();
    f.u64(PROVER_VERSION);
    // The strategy selects different engines.
    f.u64(match task.strategy {
        crate::prove2::Strategy::Auto => 0,
        crate::prove2::Strategy::Forward => 1,
        crate::prove2::Strategy::Backward => 2,
        crate::prove2::Strategy::Resolution => 3,
    });
    f.type_id(task.nat_ty);
    f.u64(task.facts.len() as u64);
    // Fact order is an input: it drives first-match heuristics.
    for fact in task.facts {
        f.prop(fact);
    }
    f.prop(task.goal);
    match task.self_term {
        Some(term) => {
            f.u64(1);
            f.term(term);
        }
        None => f.u64(0),
    }
    f.u64(task.defs.len() as u64);
    for (name, (params, body)) in task.defs {
        f.str(name);
        for param in params {
            f.str(param);
        }
        f.term(body);
    }
    f.u64(task.nat_returning.len() as u64);
    for name in task.nat_returning {
        f.str(name);
    }
    match task.types {
        Some(types) => {
            f.u64(1);
            f.u64(types_fingerprint(types));
        }
        None => f.u64(0),
    }
    f.finish()
}

// ── Layer 2: session cache ───────────────────────────────────────────────

/// In-memory cache of successful outcomes, living as long as one `Prover`.
#[derive(Default)]
pub struct ProofCache {
    entries: BTreeMap<u64, Outcome>,
    capacity: usize,
}

impl ProofCache {
    pub const DEFAULT_CAPACITY: usize = 1024;

    pub fn new(capacity: usize) -> Self {
        Self {
            entries: BTreeMap::new(),
            capacity,
        }
    }

    pub fn get(&self, key: &u64) -> Option<Outcome> {
        self.entries.get(key).cloned()
    }

    /// Store a successful outcome. Failures are never cached.
    pub fn insert(&mut self, key: u64, outcome: Outcome) {
        if !outcome.status.is_proved() {
            return;
        }
        let capacity = if self.capacity == 0 {
            Self::DEFAULT_CAPACITY
        } else {
            self.capacity
        };
        if self.entries.len() >= capacity {
            self.entries.clear();
        }
        self.entries.insert(key, outcome);
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

// ── Layer 3: persistent cache ───────────────────────────────────────────

/// Combine a namespace and a string key exactly like the historical
/// `lower::proof_cache_hash`, so entries of the pre-v2 file remain readable.
fn combine_str(ns: u64, key: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    ns.hash(&mut hasher);
    key.hash(&mut hasher);
    hasher.finish()
}

fn combine_u64(ns: u64, key: u64) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    ns.hash(&mut hasher);
    key.hash(&mut hasher);
    hasher.finish()
}

/// Process-wide, file-backed cache of successful proofs.
pub struct PersistentCache {
    enabled: bool,
    path: Option<PathBuf>,
    entries: Mutex<Option<BTreeMap<u64, bool>>>,
}

static SHARED: OnceLock<PersistentCache> = OnceLock::new();

impl PersistentCache {
    /// Cache at an explicit path (tests, tools).
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self {
            enabled: true,
            path: Some(path.into()),
            entries: Mutex::new(None),
        }
    }

    /// Cache configured from `SUBL_NO_PROOF_CACHE` / `SUBL_PROOF_CACHE_DIR`.
    pub fn from_env() -> Self {
        if std::env::var_os("SUBL_NO_PROOF_CACHE").is_some() {
            return Self::disabled();
        }
        let dir = std::env::var_os("SUBL_PROOF_CACHE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("target"));
        Self::at(dir.join(".subl-proof-cache"))
    }

    pub fn disabled() -> Self {
        Self {
            enabled: false,
            path: None,
            entries: Mutex::new(None),
        }
    }

    /// The shared instance used by compatibility entry points.
    pub fn shared() -> &'static PersistentCache {
        SHARED.get_or_init(Self::from_env)
    }

    /// Disable the shared cache for the rest of the process (test isolation:
    /// a warm on-disk cache would otherwise short-circuit in-memory caches).
    pub fn disable_shared() {
        let _ = SHARED.set(Self::disabled());
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    fn load(&self, entries: &mut BTreeMap<u64, bool>) {
        let Some(path) = &self.path else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        for line in text.lines() {
            let Some((hash, value)) = line.split_once(' ') else {
                continue;
            };
            let Ok(hash) = u64::from_str_radix(hash, 16) else {
                continue;
            };
            entries.insert(hash, value.trim() == "1");
        }
    }

    fn with_entries<R>(&self, f: impl FnOnce(&mut BTreeMap<u64, bool>) -> R) -> Option<R> {
        if !self.enabled {
            return None;
        }
        let mut guard = self.entries.lock().ok()?;
        if guard.is_none() {
            let mut entries = BTreeMap::new();
            self.load(&mut entries);
            *guard = Some(entries);
        }
        guard.as_mut().map(f)
    }

    pub fn lookup(&self, namespace: u64, key: u64) -> Option<bool> {
        self.with_entries(|entries| entries.get(&combine_u64(namespace, key)).copied())
            .flatten()
    }

    /// Insert a successful proof under a numeric key.
    pub fn insert(&self, namespace: u64, key: u64, value: bool) {
        if !value {
            return;
        }
        self.with_entries(|entries| {
            entries.insert(combine_u64(namespace, key), true);
        });
    }

    /// Compatibility access with the historical string keys of `lower`.
    pub fn lookup_str_key(&self, namespace: u64, key: &str) -> Option<bool> {
        self.with_entries(|entries| entries.get(&combine_str(namespace, key)).copied())
            .flatten()
    }

    /// Compatibility insert with the historical string keys of `lower`.
    pub fn insert_str_key(&self, namespace: u64, key: &str, value: bool) {
        if !value {
            return;
        }
        self.with_entries(|entries| {
            entries.insert(combine_str(namespace, key), true);
        });
    }

    /// Write the cache back to disk in the v2 format.
    pub fn flush(&self) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let guard = self
            .entries
            .lock()
            .map_err(|_| std::io::Error::other("proof cache lock poisoned"))?;
        let Some(entries) = guard.as_ref() else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out = String::from(CACHE_HEADER);
        out.push('\n');
        for (hash, value) in entries {
            out.push_str(&format!("{hash:016x} {}\n", u8::from(*value)));
        }
        std::fs::write(path, out)
    }

    pub fn len(&self) -> usize {
        self.with_entries(|entries| entries.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Names of the definitions registered in a δ-rule map (for tracing).
pub fn def_names(defs: &BTreeMap<String, (Vec<String>, Term)>) -> BTreeSet<&str> {
    defs.keys().map(String::as_str).collect()
}

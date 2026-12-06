//! Obligation nodes, dependency edges and an obligation-level proof cache.
//!
//! The cache is keyed by the obligation kind, goal and the current fact
//! context. A node also records which earlier obligations it depends on, so a
//! later incremental driver can invalidate only the affected part of the graph.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};

use subl_ir::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ObligationId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObligationKind {
    Assert,
    Prove,
    Postcondition,
    Precondition,
    Strategy,
    Theorem,
}

#[derive(Clone, Debug)]
pub struct Obligation {
    pub id: ObligationId,
    pub kind: ObligationKind,
    pub goal: String,
    pub span: Option<Span>,
    pub dependencies: BTreeSet<ObligationId>,
    pub result: Option<bool>,
    pub cached_from: Option<ObligationId>,
}

#[derive(Default)]
pub struct ObligationGraph {
    nodes: Vec<Obligation>,
    cache: BTreeMap<String, (bool, ObligationId)>,
}

static OBLIGATION_NODES: AtomicUsize = AtomicUsize::new(0);
static OBLIGATION_HITS: AtomicUsize = AtomicUsize::new(0);
static OBLIGATION_EDGES: AtomicUsize = AtomicUsize::new(0);

pub fn reset_obligation_stats() {
    OBLIGATION_NODES.store(0, Ordering::Relaxed);
    OBLIGATION_HITS.store(0, Ordering::Relaxed);
    OBLIGATION_EDGES.store(0, Ordering::Relaxed);
}

/// `(nodes, cache hits, dependency edges)`.
pub fn obligation_stats() -> (usize, usize, usize) {
    (
        OBLIGATION_NODES.load(Ordering::Relaxed),
        OBLIGATION_HITS.load(Ordering::Relaxed),
        OBLIGATION_EDGES.load(Ordering::Relaxed),
    )
}

impl ObligationGraph {
    pub fn lookup(&self, key: &str) -> Option<(bool, ObligationId)> {
        self.cache.get(key).copied()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        kind: ObligationKind,
        goal: String,
        span: Option<Span>,
        dependencies: BTreeSet<ObligationId>,
        result: bool,
        key: String,
        cached_from: Option<ObligationId>,
    ) -> ObligationId {
        let id = ObligationId(self.nodes.len() as u32);
        OBLIGATION_NODES.fetch_add(1, Ordering::Relaxed);
        OBLIGATION_EDGES.fetch_add(dependencies.len(), Ordering::Relaxed);
        if cached_from.is_some() {
            OBLIGATION_HITS.fetch_add(1, Ordering::Relaxed);
        }
        self.nodes.push(Obligation {
            id,
            kind,
            goal,
            span,
            dependencies,
            result: Some(result),
            cached_from,
        });
        if cached_from.is_none() {
            self.cache.insert(key, (result, id));
        }
        id
    }

    pub fn nodes(&self) -> &[Obligation] {
        &self.nodes
    }

    /// Conservative invalidation hook for an incremental driver: remove every
    /// node and cache entry whose span overlaps the changed range.
    pub fn invalidate_span(&mut self, file: subl_ir::FileId, start: u32, end: u32) {
        let changed: BTreeSet<ObligationId> = self
            .nodes
            .iter()
            .filter(|node| {
                node.span
                    .is_some_and(|span| span.file == file && span.start < end && start < span.end)
            })
            .map(|node| node.id)
            .collect();
        self.nodes.retain(|node| !changed.contains(&node.id));
        self.cache.retain(|_, (_, id)| !changed.contains(id));
    }
}

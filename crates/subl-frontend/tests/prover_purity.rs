//! Purity and cache-correctness guarantees of the prover facade.
//!
//! * `Prover::prove` is a pure function of its inputs: repeated calls return
//!   the same outcome, and a `Prover` whose session cache is dropped gives the
//!   same answer as one that hits the cache.
//! * Cache keys cover every input: changing any one dimension of a task must
//!   change the key, otherwise a cached success could be replayed for a
//!   different problem.

use std::collections::{BTreeMap, BTreeSet};

use subl_frontend::prove2::Strategy;
use subl_frontend::prover::cache::task_key;
use subl_frontend::prover::config::ProverConfig;
use subl_frontend::prover::{ProofTask, Prover};
use subl_ir::{FileId, Prop, PropKind, Span, Term, TypeId, TypeTable};

fn atom(name: &str) -> Prop {
    Prop {
        kind: PropKind::Atom(name.to_string()),
        span: Span::new(FileId(0), 0, 0),
    }
}

fn implies(left: Prop, right: Prop) -> Prop {
    Prop {
        kind: PropKind::Implies(Box::new(left), Box::new(right)),
        span: Span::new(FileId(0), 0, 0),
    }
}

#[test]
fn prove_is_repeatable_and_cache_cannot_change_the_result() {
    let p = atom("p");
    let q = atom("q");
    let facts = [p.clone(), implies(p.clone(), q.clone())];
    let defs = BTreeMap::new();
    let nat_returning = BTreeSet::new();
    let types = TypeTable::default();
    let goal = q;
    let task = ProofTask {
        facts: &facts,
        goal: &goal,
        types: Some(&types),
        defs: &defs,
        nat_ty: TypeId(0),
        nat_returning: &nat_returning,
        self_term: None,
        strategy: Strategy::Auto,
    };

    let prover = Prover::new(ProverConfig::default());
    let first = prover.prove(&task);
    let second = prover.prove(&task);
    assert!(first.status.is_proved(), "modus ponens must be proved");
    assert_eq!(first.status, second.status);
    assert_eq!(second.stats.cache_hits, 1, "second call must hit the cache");

    // A fresh prover (no cache) gives the same answer.
    let uncached = Prover::new(ProverConfig::default()).prove(&task);
    assert_eq!(uncached.status, first.status);
}

#[test]
fn failing_goals_are_never_cached() {
    let p = atom("p");
    let q = atom("q");
    let facts = [p];
    let defs = BTreeMap::new();
    let nat_returning = BTreeSet::new();
    let task = ProofTask {
        facts: &facts,
        goal: &q,
        types: None,
        defs: &defs,
        nat_ty: TypeId(0),
        nat_returning: &nat_returning,
        self_term: None,
        strategy: Strategy::Auto,
    };
    let prover = Prover::new(ProverConfig::default());
    assert!(!prover.prove(&task).status.is_proved());
    let second = prover.prove(&task);
    assert!(!second.status.is_proved());
    assert_eq!(second.stats.cache_hits, 0, "a failure must not be replayed");
    assert_eq!(second.stats.cache_misses, 1);
}

#[test]
fn cache_key_covers_every_input_dimension() {
    let p = atom("p");
    let q = atom("q");
    let facts = [p.clone()];
    let other_facts = [q.clone()];
    let defs = BTreeMap::new();
    let mut with_defs = BTreeMap::new();
    with_defs.insert(
        "f".to_string(),
        (vec!["x".to_string()], Term::Var("x".to_string())),
    );
    let nat_returning = BTreeSet::new();
    let mut nat_set = BTreeSet::new();
    nat_set.insert("f".to_string());
    let types = TypeTable::default();
    let mut other_types = TypeTable::default();
    other_types.add_struct(subl_ir::DefId(0), "Extra");
    let goal = p.clone();
    let other_goal = q.clone();

    let base = ProofTask {
        facts: &facts,
        goal: &goal,
        types: Some(&types),
        defs: &defs,
        nat_ty: TypeId(0),
        nat_returning: &nat_returning,
        self_term: None,
        strategy: Strategy::Auto,
    };
    let base_key = task_key(&base);

    let variants = [
        ProofTask {
            facts: &other_facts,
            ..base
        },
        ProofTask {
            goal: &other_goal,
            ..base
        },
        ProofTask {
            defs: &with_defs,
            ..base
        },
        ProofTask {
            nat_returning: &nat_set,
            ..base
        },
        ProofTask {
            nat_ty: TypeId(1),
            ..base
        },
        ProofTask {
            strategy: Strategy::Resolution,
            ..base
        },
        ProofTask {
            types: Some(&other_types),
            ..base
        },
        ProofTask {
            types: None,
            ..base
        },
    ];
    for variant in variants {
        assert_ne!(
            task_key(&variant),
            base_key,
            "a changed input dimension must invalidate the cache key"
        );
    }
    // Same input, same key: the key is deterministic.
    assert_eq!(task_key(&base), base_key);
}

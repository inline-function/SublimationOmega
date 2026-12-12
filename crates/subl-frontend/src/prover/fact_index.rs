//! Predicate-head index over a fact set.
//!
//! Matching used to scan every fact for every goal. The index buckets facts by
//! the head symbol of their *conclusion* (after peeling `∀` binders and
//! implications), so a matcher only scans facts that can possibly unify with
//! the goal's head:
//!
//! * facts whose conclusion has no head symbol (equations, `True`, arbitrary
//!   terms) go to the fallback bucket and are always scanned;
//! * bucketing never removes a fact from consideration, and every bucket keeps
//!   the original fact order, so results are identical to a full scan.

use std::collections::BTreeMap;

use subl_ir::{Prop, PropKind, RelOp, Term};

pub type HeadKey = String;

/// Head symbol of an atomic proposition.
pub fn head_key(prop: &Prop) -> Option<HeadKey> {
    match &prop.kind {
        PropKind::Atom(name) => Some(format!("atom:{name}")),
        PropKind::Rel { op, .. } => Some(format!("rel:{op:?}")),
        PropKind::TypeOf { .. } => Some("type".to_string()),
        PropKind::Companion { name, args, .. } => Some(format!("comp:{name}/{}", args.len())),
        PropKind::Custom { name, args } => Some(format!("custom:{name}/{}", args.len())),
        PropKind::True => Some("true".to_string()),
        PropKind::False => Some("false".to_string()),
        _ => None,
    }
}

/// Peel binders and premises, returning the concluding proposition.
fn conclusion(prop: &Prop) -> &Prop {
    let mut current = prop;
    loop {
        match &current.kind {
            PropKind::Forall { body, .. } | PropKind::ForallProp { body, .. } => current = body,
            PropKind::Implies(_, conclusion) => current = conclusion,
            _ => return current,
        }
    }
}

/// Function symbol of an atomic `f(…) = True` conclusion, if any.
fn concluded_fun_head(prop: &Prop) -> Option<HeadKey> {
    let PropKind::Rel {
        op: RelOp::Eq,
        lhs: Term::App { func, .. },
        rhs: Term::Bool(true),
    } = &prop.kind
    else {
        return None;
    };
    match func.as_ref() {
        Term::Var(name) => Some(format!("fun:{name}")),
        _ => None,
    }
}

/// Head key of a fact: the head of its conclusion, or of its concluded
/// function application.
pub fn fact_head(fact: &Prop) -> Option<HeadKey> {
    let concluded = conclusion(fact);
    head_key(concluded).or_else(|| concluded_fun_head(concluded))
}

/// Merge two ascending position lists into one ascending iterator.
fn merge<'s>(left: &'s [usize], right: &'s [usize]) -> impl Iterator<Item = usize> + 's {
    let mut left_at = 0usize;
    let mut right_at = 0usize;
    std::iter::from_fn(move || match (left.get(left_at), right.get(right_at)) {
        (Some(&l), Some(&r)) => {
            if l <= r {
                left_at += 1;
                Some(l)
            } else {
                right_at += 1;
                Some(r)
            }
        }
        (Some(&l), None) => {
            left_at += 1;
            Some(l)
        }
        (None, Some(&r)) => {
            right_at += 1;
            Some(r)
        }
        (None, None) => None,
    })
}

/// Predicate-head index: `head → fact positions`, plus the fallback bucket.
#[derive(Clone, Debug, Default)]
pub struct FactIndex {
    buckets: BTreeMap<HeadKey, Vec<usize>>,
    fallback: Vec<usize>,
    len: usize,
}

impl FactIndex {
    pub fn build(facts: &[Prop]) -> Self {
        let mut index = Self {
            len: facts.len(),
            ..Self::default()
        };
        for (position, fact) in facts.iter().enumerate() {
            match fact_head(fact) {
                Some(key) => index.buckets.entry(key).or_default().push(position),
                None => index.fallback.push(position),
            }
        }
        index
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Number of facts that can possibly match `key` (same-head bucket plus
    /// the fallback bucket).
    pub fn candidate_count(&self, key: Option<&str>) -> usize {
        key.and_then(|key| self.buckets.get(key))
            .map_or(0, |bucket| bucket.len())
            + self.fallback.len()
    }

    /// Fact positions that may match a goal with this head key: the same-head
    /// bucket plus the fallback bucket, in ascending (original) order. A goal
    /// without a head key can match anything, so every position is returned.
    pub fn candidates<'s>(&'s self, key: Option<&str>) -> Box<dyn Iterator<Item = usize> + 's> {
        match key {
            None => Box::new(0..self.len),
            Some(key) => {
                let bucket = self
                    .buckets
                    .get(key)
                    .map(|bucket| bucket.as_slice())
                    .unwrap_or(&[]);
                Box::new(merge(bucket, self.fallback.as_slice()))
            }
        }
    }
}

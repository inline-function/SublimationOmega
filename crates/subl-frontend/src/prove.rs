use std::collections::BTreeMap;

use subl_ir::{Prop, PropKind, RelOp, Term};

/// Small proof engine: propositional reasoning plus one-variable linear
/// arithmetic over integers. It intentionally returns `false` instead of
/// guessing when it cannot decide a goal.
pub fn prove(facts: &[Prop], goal: &Prop, self_term: Option<&Term>) -> bool {
    prove_depth(facts, goal, self_term, 0)
}

fn prove_depth(facts: &[Prop], goal: &Prop, self_term: Option<&Term>, depth: usize) -> bool {
    if depth > 32 {
        return false;
    }
    match &goal.kind {
        PropKind::True => true,
        PropKind::False => false,
        PropKind::Atom(name) => atom_proven(facts, name, self_term, depth),
        PropKind::And(lhs, rhs) => {
            prove_depth(facts, lhs, self_term, depth + 1)
                && prove_depth(facts, rhs, self_term, depth + 1)
        }
        PropKind::Or(lhs, rhs) => {
            prove_depth(facts, lhs, self_term, depth + 1)
                || prove_depth(facts, rhs, self_term, depth + 1)
        }
        PropKind::Implies(premise, conclusion) => {
            let mut extended = facts.to_vec();
            extended.push((**premise).clone());
            prove_depth(&extended, conclusion, self_term, depth + 1)
        }
        PropKind::Not(inner) => prove_not(facts, inner, self_term, depth + 1),
        PropKind::Rel { .. } => prove_rel(facts, goal, self_term),
        PropKind::TypeOf { .. } => facts
            .iter()
            .any(|fact| subst_self(fact, self_term).kind == subst_self(goal, self_term).kind),
    }
}

fn atom_proven(facts: &[Prop], name: &str, self_term: Option<&Term>, depth: usize) -> bool {
    for fact in facts {
        match &fact.kind {
            PropKind::Atom(other) if other == name => return true,
            PropKind::And(lhs, rhs) => {
                if atom_proven(&[((**lhs).clone())], name, self_term, depth + 1)
                    || atom_proven(&[((**rhs).clone())], name, self_term, depth + 1)
                {
                    return true;
                }
            }
            PropKind::Implies(premise, conclusion) => {
                if contains_atom(conclusion, name)
                    && prove_depth(facts, premise, self_term, depth + 1)
                {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn contains_atom(prop: &Prop, name: &str) -> bool {
    match &prop.kind {
        PropKind::Atom(other) => other == name,
        PropKind::And(lhs, rhs) | PropKind::Or(lhs, rhs) => {
            contains_atom(lhs, name) || contains_atom(rhs, name)
        }
        _ => false,
    }
}

fn prove_not(facts: &[Prop], inner: &Prop, self_term: Option<&Term>, depth: usize) -> bool {
    match &inner.kind {
        PropKind::Rel { op, lhs, rhs } => {
            let negated = Prop {
                kind: PropKind::Rel {
                    op: negate(*op),
                    lhs: lhs.clone(),
                    rhs: rhs.clone(),
                },
                span: inner.span,
            };
            prove_depth(facts, &negated, self_term, depth + 1)
        }
        PropKind::Not(inner) => prove_depth(facts, inner, self_term, depth + 1),
        _ => facts.iter().any(
            |fact| matches!(&fact.kind, PropKind::Not(inner_fact) if inner_fact.kind == inner.kind),
        ),
    }
}

fn negate(op: RelOp) -> RelOp {
    match op {
        RelOp::Eq => RelOp::Ne,
        RelOp::Ne => RelOp::Eq,
        RelOp::Lt => RelOp::Ge,
        RelOp::Le => RelOp::Gt,
        RelOp::Gt => RelOp::Le,
        RelOp::Ge => RelOp::Lt,
    }
}

fn prove_rel(facts: &[Prop], goal: &Prop, self_term: Option<&Term>) -> bool {
    let goal = subst_self(goal, self_term);

    for fact in facts {
        if subst_self(fact, self_term).kind == goal.kind {
            return true;
        }
    }

    let PropKind::Rel { op, lhs, rhs } = &goal.kind else {
        return false;
    };

    let bounds = collect_bounds(facts, self_term);
    check_relation(*op, lhs, rhs, &bounds)
}

fn check_relation(op: RelOp, lhs: &Term, rhs: &Term, bounds: &BTreeMap<String, Bounds>) -> bool {
    let Some(diff) = to_linear(&Term::Sub(Box::new(lhs.clone()), Box::new(rhs.clone()))) else {
        return false;
    };

    if diff.coeffs.is_empty() {
        return compare_constant(op, diff.constant);
    }

    match op {
        RelOp::Le => diff.max(bounds).is_some_and(|max| max <= 0),
        RelOp::Lt => diff.max(bounds).is_some_and(|max| max < 0),
        RelOp::Ge => diff.min(bounds).is_some_and(|min| min >= 0),
        RelOp::Gt => diff.min(bounds).is_some_and(|min| min > 0),
        RelOp::Eq => match (diff.min(bounds), diff.max(bounds)) {
            (Some(min), Some(max)) => min == 0 && max == 0,
            _ => false,
        },
        RelOp::Ne => match (diff.min(bounds), diff.max(bounds)) {
            (Some(min), Some(max)) => min > 0 || max < 0,
            _ => false,
        },
    }
}

fn compare_constant(op: RelOp, value: i64) -> bool {
    match op {
        RelOp::Eq => value == 0,
        RelOp::Ne => value != 0,
        RelOp::Lt => value < 0,
        RelOp::Le => value <= 0,
        RelOp::Gt => value > 0,
        RelOp::Ge => value >= 0,
    }
}

#[derive(Clone, Copy, Default)]
struct Bounds {
    lower: Option<i64>,
    upper: Option<i64>,
}

fn collect_bounds(facts: &[Prop], self_term: Option<&Term>) -> BTreeMap<String, Bounds> {
    let mut bounds: BTreeMap<String, Bounds> = BTreeMap::new();
    for fact in facts {
        collect_fact_bounds(&subst_self(fact, self_term), &mut bounds);
    }
    bounds
}

fn collect_fact_bounds(prop: &Prop, bounds: &mut BTreeMap<String, Bounds>) {
    match &prop.kind {
        PropKind::Rel { op, lhs, rhs } => derive_bound(*op, lhs, rhs, bounds),
        PropKind::And(lhs, rhs) => {
            collect_fact_bounds(lhs, bounds);
            collect_fact_bounds(rhs, bounds);
        }
        PropKind::Not(inner) => {
            if let PropKind::Rel { op, lhs, rhs } = &inner.kind {
                derive_bound(negate(*op), lhs, rhs, bounds);
            }
        }
        _ => {}
    }
}

fn derive_bound(op: RelOp, lhs: &Term, rhs: &Term, bounds: &mut BTreeMap<String, Bounds>) {
    let Some(diff) = to_linear(&Term::Sub(Box::new(lhs.clone()), Box::new(rhs.clone()))) else {
        return;
    };
    if diff.coeffs.len() != 1 {
        return;
    }
    let Some((variable, coefficient)) = diff.coeffs.iter().next() else {
        return;
    };
    let coefficient = *coefficient;
    if coefficient == 0 {
        return;
    }

    let (coefficient, constant, op) = if coefficient < 0 {
        (-coefficient, -diff.constant, flip(op))
    } else {
        (coefficient, diff.constant, op)
    };

    // coefficient * x + constant <op> 0
    let entry = bounds.entry(variable.clone()).or_default();
    match op {
        RelOp::Le => {
            entry.upper = Some(div_floor(-constant, coefficient));
        }
        RelOp::Lt => {
            entry.upper = Some(div_floor(-constant - 1, coefficient));
        }
        RelOp::Ge => {
            entry.lower = Some(div_ceil(-constant, coefficient));
        }
        RelOp::Gt => {
            entry.lower = Some(div_floor(-constant, coefficient) + 1);
        }
        RelOp::Eq => {
            if (-constant).rem_euclid(coefficient) == 0 {
                let value = (-constant) / coefficient;
                entry.lower = Some(value);
                entry.upper = Some(value);
            }
        }
        RelOp::Ne => {}
    }
}

fn flip(op: RelOp) -> RelOp {
    match op {
        RelOp::Lt => RelOp::Gt,
        RelOp::Le => RelOp::Ge,
        RelOp::Gt => RelOp::Lt,
        RelOp::Ge => RelOp::Le,
        other => other,
    }
}

fn div_floor(a: i64, b: i64) -> i64 {
    let q = a / b;
    let r = a % b;
    if r != 0 && (r < 0) != (b < 0) {
        q - 1
    } else {
        q
    }
}

fn div_ceil(a: i64, b: i64) -> i64 {
    -div_floor(-a, b)
}

#[derive(Clone, Debug)]
struct Linear {
    coeffs: BTreeMap<String, i64>,
    constant: i64,
}

impl Linear {
    fn constant(value: i64) -> Self {
        Linear {
            coeffs: BTreeMap::new(),
            constant: value,
        }
    }

    fn add(&mut self, other: &Linear) {
        self.constant += other.constant;
        for (name, coefficient) in &other.coeffs {
            *self.coeffs.entry(name.clone()).or_insert(0) += coefficient;
        }
        self.coeffs.retain(|_, coefficient| *coefficient != 0);
    }

    fn scale(&mut self, factor: i64) {
        self.constant *= factor;
        for coefficient in self.coeffs.values_mut() {
            *coefficient *= factor;
        }
    }

    fn min(&self, bounds: &BTreeMap<String, Bounds>) -> Option<i64> {
        let mut value = self.constant;
        for (name, coefficient) in &self.coeffs {
            let bound = bounds.get(name).copied().unwrap_or_default();
            let endpoint = if *coefficient >= 0 {
                bound.lower?
            } else {
                bound.upper?
            };
            value += coefficient * endpoint;
        }
        Some(value)
    }

    fn max(&self, bounds: &BTreeMap<String, Bounds>) -> Option<i64> {
        let mut value = self.constant;
        for (name, coefficient) in &self.coeffs {
            let bound = bounds.get(name).copied().unwrap_or_default();
            let endpoint = if *coefficient >= 0 {
                bound.upper?
            } else {
                bound.lower?
            };
            value += coefficient * endpoint;
        }
        Some(value)
    }
}

fn to_linear(term: &Term) -> Option<Linear> {
    match term {
        Term::Nat(value) => Some(Linear::constant(i64::try_from(*value).ok()?)),
        Term::Var(name) => {
            let mut linear = Linear::constant(0);
            linear.coeffs.insert(name.clone(), 1);
            Some(linear)
        }
        Term::SelfValue => None,
        Term::Add(lhs, rhs) => {
            let mut left = to_linear(lhs)?;
            let right = to_linear(rhs)?;
            left.add(&right);
            Some(left)
        }
        Term::Sub(lhs, rhs) => {
            let mut left = to_linear(lhs)?;
            let mut right = to_linear(rhs)?;
            right.scale(-1);
            left.add(&right);
            Some(left)
        }
        Term::Mul(lhs, rhs) => {
            let left = to_linear(lhs)?;
            let right = to_linear(rhs)?;
            if left.coeffs.is_empty() {
                let mut result = right;
                result.scale(left.constant);
                Some(result)
            } else if right.coeffs.is_empty() {
                let mut result = left;
                result.scale(right.constant);
                Some(result)
            } else {
                None
            }
        }
        Term::Div(lhs, rhs) => {
            let left = to_linear(lhs)?;
            let right = to_linear(rhs)?;
            if !right.coeffs.is_empty() || right.constant == 0 {
                return None;
            }
            if left.constant % right.constant != 0 {
                return None;
            }
            if left
                .coeffs
                .values()
                .any(|coefficient| coefficient % right.constant != 0)
            {
                return None;
            }
            let mut result = Linear::constant(left.constant / right.constant);
            for (name, coefficient) in left.coeffs {
                result.coeffs.insert(name, coefficient / right.constant);
            }
            Some(result)
        }
    }
}

pub fn subst_self(prop: &Prop, self_term: Option<&Term>) -> Prop {
    let Some(self_term) = self_term else {
        return prop.clone();
    };
    Prop {
        kind: match &prop.kind {
            PropKind::Atom(name) => PropKind::Atom(name.clone()),
            PropKind::True => PropKind::True,
            PropKind::False => PropKind::False,
            PropKind::Rel { op, lhs, rhs } => PropKind::Rel {
                op: *op,
                lhs: subst_term(lhs, self_term),
                rhs: subst_term(rhs, self_term),
            },
            PropKind::TypeOf { term, ty } => PropKind::TypeOf {
                term: subst_term(term, self_term),
                ty: *ty,
            },
            PropKind::And(lhs, rhs) => PropKind::And(
                Box::new(subst_self(lhs, Some(self_term))),
                Box::new(subst_self(rhs, Some(self_term))),
            ),
            PropKind::Or(lhs, rhs) => PropKind::Or(
                Box::new(subst_self(lhs, Some(self_term))),
                Box::new(subst_self(rhs, Some(self_term))),
            ),
            PropKind::Implies(lhs, rhs) => PropKind::Implies(
                Box::new(subst_self(lhs, Some(self_term))),
                Box::new(subst_self(rhs, Some(self_term))),
            ),
            PropKind::Not(inner) => PropKind::Not(Box::new(subst_self(inner, Some(self_term)))),
        },
        span: prop.span,
    }
}

pub fn subst_term(term: &Term, self_term: &Term) -> Term {
    match term {
        Term::SelfValue => self_term.clone(),
        Term::Nat(value) => Term::Nat(*value),
        Term::Var(name) => Term::Var(name.clone()),
        Term::Add(lhs, rhs) => Term::Add(
            Box::new(subst_term(lhs, self_term)),
            Box::new(subst_term(rhs, self_term)),
        ),
        Term::Sub(lhs, rhs) => Term::Sub(
            Box::new(subst_term(lhs, self_term)),
            Box::new(subst_term(rhs, self_term)),
        ),
        Term::Mul(lhs, rhs) => Term::Mul(
            Box::new(subst_term(lhs, self_term)),
            Box::new(subst_term(rhs, self_term)),
        ),
        Term::Div(lhs, rhs) => Term::Div(
            Box::new(subst_term(lhs, self_term)),
            Box::new(subst_term(rhs, self_term)),
        ),
    }
}

pub fn subst_term_with(term: &Term, map: &BTreeMap<String, Term>) -> Term {
    match term {
        Term::Var(name) => map.get(name).cloned().unwrap_or_else(|| term.clone()),
        Term::SelfValue => term.clone(),
        Term::Nat(value) => Term::Nat(*value),
        Term::Add(lhs, rhs) => Term::Add(
            Box::new(subst_term_with(lhs, map)),
            Box::new(subst_term_with(rhs, map)),
        ),
        Term::Sub(lhs, rhs) => Term::Sub(
            Box::new(subst_term_with(lhs, map)),
            Box::new(subst_term_with(rhs, map)),
        ),
        Term::Mul(lhs, rhs) => Term::Mul(
            Box::new(subst_term_with(lhs, map)),
            Box::new(subst_term_with(rhs, map)),
        ),
        Term::Div(lhs, rhs) => Term::Div(
            Box::new(subst_term_with(lhs, map)),
            Box::new(subst_term_with(rhs, map)),
        ),
    }
}

pub fn subst_prop_with(prop: &Prop, map: &BTreeMap<String, Term>) -> Prop {
    Prop {
        kind: match &prop.kind {
            PropKind::Atom(name) => PropKind::Atom(name.clone()),
            PropKind::True => PropKind::True,
            PropKind::False => PropKind::False,
            PropKind::Rel { op, lhs, rhs } => PropKind::Rel {
                op: *op,
                lhs: subst_term_with(lhs, map),
                rhs: subst_term_with(rhs, map),
            },
            PropKind::TypeOf { term, ty } => PropKind::TypeOf {
                term: subst_term_with(term, map),
                ty: *ty,
            },
            PropKind::And(lhs, rhs) => PropKind::And(
                Box::new(subst_prop_with(lhs, map)),
                Box::new(subst_prop_with(rhs, map)),
            ),
            PropKind::Or(lhs, rhs) => PropKind::Or(
                Box::new(subst_prop_with(lhs, map)),
                Box::new(subst_prop_with(rhs, map)),
            ),
            PropKind::Implies(lhs, rhs) => PropKind::Implies(
                Box::new(subst_prop_with(lhs, map)),
                Box::new(subst_prop_with(rhs, map)),
            ),
            PropKind::Not(inner) => PropKind::Not(Box::new(subst_prop_with(inner, map))),
        },
        span: prop.span,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use subl_ir::{FileId, Span};

    fn rel(op: RelOp, lhs: Term, rhs: Term) -> Prop {
        Prop {
            kind: PropKind::Rel { op, lhs, rhs },
            span: Span::new(FileId(0), 0, 0),
        }
    }

    #[test]
    fn proves_negated_bound() {
        let facts = vec![rel(RelOp::Lt, Term::Var("n".into()), Term::Nat(0))];
        let goal = rel(RelOp::Ge, Term::SelfValue, Term::Nat(0));
        let body = Term::Sub(Box::new(Term::Nat(0)), Box::new(Term::Var("n".into())));
        assert!(prove(&facts, &goal, Some(&body)));
    }

    #[test]
    fn proves_nonnegative_branch() {
        let negated = Prop {
            kind: PropKind::Not(Box::new(rel(
                RelOp::Lt,
                Term::Var("n".into()),
                Term::Nat(0),
            ))),
            span: Span::new(FileId(0), 0, 0),
        };
        let goal = rel(RelOp::Ge, Term::SelfValue, Term::Nat(0));
        assert!(prove(&[negated], &goal, Some(&Term::Var("n".into()))));
    }

    #[test]
    fn rejects_unsound_goal() {
        let facts = vec![rel(RelOp::Ge, Term::Var("n".into()), Term::Nat(0))];
        let goal = rel(RelOp::Ge, Term::Var("n".into()), Term::Nat(1));
        assert!(!prove(&facts, &goal, None));
    }
}

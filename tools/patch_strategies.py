"""One-off patch: register SINGLE-EXPR §9 strategies and fix #apply/#induction.

Run from the repository root: python tools/patch_strategies.py
"""
import pathlib

# --- strategy.rs: register 4 new strategies (kernel allowed, no search) ---
p = pathlib.Path("crates/subl-frontend/src/strategy.rs")
s = p.read_text(encoding="utf-8")
old = """    StrategySpec {
        name: "blast",
        tier: StrategyTier::Search,
        profile: StrategyProfile::Default,
        budget_ms: 8_000,
        legacy: false,
    },
];"""
new = """    StrategySpec {
        name: "blast",
        tier: StrategyTier::Search,
        profile: StrategyProfile::Default,
        budget_ms: 8_000,
        legacy: false,
    },
    // SINGLE-EXPR §9.1 additions: no-search primitives, kernel-allowed.
    StrategySpec {
        name: "contradiction",
        tier: StrategyTier::Decision,
        profile: StrategyProfile::Kernel,
        budget_ms: 8_000,
        legacy: false,
    },
    StrategySpec {
        name: "split",
        tier: StrategyTier::Primitive,
        profile: StrategyProfile::Kernel,
        budget_ms: 8_000,
        legacy: false,
    },
    StrategySpec {
        name: "intro",
        tier: StrategyTier::Primitive,
        profile: StrategyProfile::Kernel,
        budget_ms: 8_000,
        legacy: false,
    },
    StrategySpec {
        name: "exact",
        tier: StrategyTier::Primitive,
        profile: StrategyProfile::Kernel,
        budget_ms: 8_000,
        legacy: false,
    },
];"""
assert old in s
s = s.replace(old, new, 1)

old_test = """        for name in [
            "simp",
            "rw",
            "ring",
            "linarith",
            "omega",
            "decide",
            "cases",
            "induction",
            "inst",
            "apply",
            "auto",
            "blast",
        ] {
            assert!(
                find_strategy(name).is_some(),
                "missing target strategy {name}"
            );
        }"""
new_test = """        for name in [
            "simp",
            "rw",
            "ring",
            "linarith",
            "omega",
            "decide",
            "cases",
            "induction",
            "inst",
            "apply",
            "auto",
            "blast",
            "contradiction",
            "split",
            "intro",
            "exact",
        ] {
            assert!(
                find_strategy(name).is_some(),
                "missing target strategy {name}"
            );
        }"""
assert old_test in s
s = s.replace(old_test, new_test, 1)

old_disp = """        for name in [
            "simp",
            "rw",
            "inst",
            "apply",
            "ring",
            "linarith",
            "omega",
            "decide",
            "auto",
            "cases",
            "induction",
            "blast",
        ] {"""
new_disp = """        for name in [
            "simp",
            "rw",
            "inst",
            "apply",
            "ring",
            "linarith",
            "omega",
            "decide",
            "auto",
            "cases",
            "induction",
            "blast",
            "contradiction",
            "split",
            "intro",
            "exact",
        ] {"""
assert old_disp in s
s = s.replace(old_disp, new_disp, 1)
p.write_text(s, encoding="utf-8")
print("strategy registry ok")

# --- lower.rs: dispatch new strategies + fix induction fallback + apply semantics ---
p2 = pathlib.Path("crates/subl-frontend/src/lower.rs")
t = p2.read_text(encoding="utf-8")

old_ind = """                            "induction" => {
                                crate::prove2::induct_prove(
                                    self.types,
                                    &self.facts,
                                    &prop,
                                    self.nat_ty,
                                ) || verify_goal(
                                    self.types,
                                    self.certificates,
                                    &self.facts,
                                    &prop,
                                    None,
                                    self.nat_ty,
                                )
                            }"""
new_ind = """                            "induction" => crate::prove2::induct_prove(
                                self.types,
                                &self.facts,
                                &prop,
                                self.nat_ty,
                            ),"""
assert old_ind in t
t = t.replace(old_ind, new_ind, 1)

old_app = """                            "apply" => verify_goal(
                                self.types,
                                self.certificates,
                                &self.facts,
                                &prop,
                                None,
                                self.nat_ty,
                            ),"""
new_app = """                            "apply" => {
                                // Explicit fact application only: an alpha-equal
                                // visible fact, or a universal fact whose
                                // conclusion matches the goal. No silent
                                // upgrade to the general search prover.
                                self.facts.iter().any(|fact| {
                                    Self::prop_eq_ignore_span(fact, &prop)
                                }) || crate::prove2::prove_by_universal_instantiation(
                                    &prop,
                                    &[],
                                    &prop,
                                )
                            }"""
assert old_app in t
t = t.replace(old_app, new_app, 1)

old_blast = """                            "blast" => {"""
new_arms = """                            "contradiction" => {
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
                                            rhs,
                                        } => {
                                            if let Term::Bool(val) = rhs {
                                                let key = format!("{lhs:?}");
                                                if atoms
                                                    .iter()
                                                    .any(|(k, v)| k == &key && *v != *val)
                                                {
                                                    ok = true;
                                                }
                                                atoms.push((key, *val));
                                            }
                                        }
                                        PropKind::Not(inner) => {
                                            if self.facts.iter().any(|f| {
                                                Self::prop_eq_ignore_span(f, inner)
                                            }) {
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
                                    self.facts.iter().any(|f| {
                                        Self::prop_eq_ignore_span(f, part)
                                    }) || verify_goal(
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
                            "blast" => {"""
assert old_blast in t
t = t.replace(old_blast, new_arms, 1)
p2.write_text(t, encoding="utf-8")
print("lower dispatch ok")

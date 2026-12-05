/-
  Dynamic semantics of the core: values, small-step reduction, and
  big-step evaluation.  Evaluation is substitution based, matching the
  de Bruijn syntax used in `Typing`.
-/

import Sublimation.Typing

namespace Sublimation

/-- Syntactic values. -/
inductive IsVal : Expr → Prop where
  | natLit (n : Nat) : IsVal (.natLit n)
  | boolLit (b : Bool) : IsVal (.boolLit b)
  | unitLit : IsVal .unitLit
  | lam (T : Ty) (body : Expr) : IsVal (.lam T body)
  | tuple {a b : Expr} : IsVal a → IsVal b → IsVal (.tuple a b)
  | nil : IsVal .nil
  | cons {h t : Expr} : IsVal h → IsVal t → IsVal (.cons h t)

/-- Small-step reduction. -/
inductive Step : Expr → Expr → Prop where
  | app₁ {f f' a : Expr} : Step f f' → Step (.app f a) (.app f' a)
  | app₂ {f a a' : Expr} : IsVal f → Step a a' → Step (.app f a) (.app f a')
  | beta {T : Ty} {body a : Expr} : IsVal a → Step (.app (.lam T body) a) (substTop a body)
  | tuple₁ {a a' b : Expr} : Step a a' → Step (.tuple a b) (.tuple a' b)
  | tuple₂ {a b b' : Expr} : IsVal a → Step b b' → Step (.tuple a b) (.tuple a b')
  | cons₁ {h h' t : Expr} : Step h h' → Step (.cons h t) (.cons h' t)
  | cons₂ {h t t' : Expr} : IsVal h → Step t t' → Step (.cons h t) (.cons h t')
  | matchNil {e₁ e₂ : Expr} : Step (.matchList .nil e₁ e₂) e₁
  | matchCons {h t e₁ e₂ : Expr} :
      IsVal h → IsVal t → Step (.matchList (.cons h t) e₁ e₂) (substTwo h t e₂)
  | match₁ {e e' e₁ e₂ : Expr} :
      Step e e' → Step (.matchList e e₁ e₂) (.matchList e' e₁ e₂)
  | iteTrue {t e : Expr} : Step (.ite (.boolLit true) t e) t
  | iteFalse {t e : Expr} : Step (.ite (.boolLit false) t e) e
  | ite₁ {c c' t e : Expr} : Step c c' → Step (.ite c t e) (.ite c' t e)
  | let₁ {T : Ty} {e e' body : Expr} : Step e e' → Step (.letE T e body) (.letE T e' body)
  | letVal {T : Ty} {v body : Expr} : IsVal v → Step (.letE T v body) (substTop v body)

/-- Reflexive-transitive closure of small-step reduction. -/
inductive Steps : Expr → Expr → Prop where
  | refl (e : Expr) : Steps e e
  | step {e e' e'' : Expr} : Step e e' → Steps e' e'' → Steps e e''

/-- Big-step evaluation to a syntactic value. -/
inductive Eval : Expr → Expr → Prop where
  | natLit (n : Nat) : Eval (.natLit n) (.natLit n)
  | boolLit (b : Bool) : Eval (.boolLit b) (.boolLit b)
  | unitLit : Eval .unitLit .unitLit
  | lam (T : Ty) (body : Expr) : Eval (.lam T body) (.lam T body)
  | app {f a v r : Expr} {T : Ty} {body : Expr} :
      Eval f (.lam T body) → Eval a v → Eval (substTop v body) r →
      Eval (.app f a) r
  | tuple {a b va vb : Expr} :
      Eval a va → Eval b vb → Eval (.tuple a b) (.tuple va vb)
  | nil : Eval .nil .nil
  | cons {h t vh vt : Expr} :
      Eval h vh → Eval t vt → Eval (.cons h t) (.cons vh vt)
  | matchNil {e e₁ e₂ v : Expr} :
      Eval e .nil → Eval e₁ v → Eval (.matchList e e₁ e₂) v
  | matchCons {e e₁ e₂ vh vt v : Expr} :
      Eval e (.cons vh vt) → Eval (substTwo vh vt e₂) v →
      Eval (.matchList e e₁ e₂) v
  | iteTrue {c t e v : Expr} :
      Eval c (.boolLit true) → Eval t v → Eval (.ite c t e) v
  | iteFalse {c t e v : Expr} :
      Eval c (.boolLit false) → Eval e v → Eval (.ite c t e) v
  | letE {T : Ty} {e body v r : Expr} :
      Eval e v → Eval (substTop v body) r → Eval (.letE T e body) r

namespace Eval

/-- Big-step evaluation always produces a syntactic value. -/
theorem isVal {e v : Expr} (h : Eval e v) : IsVal v := by
  induction h with
  | natLit n => exact IsVal.natLit n
  | boolLit b => exact IsVal.boolLit b
  | unitLit => exact IsVal.unitLit
  | lam T body => exact IsVal.lam T body
  | app hf ha hr ihf iha ihr => exact ihr
  | tuple _ _ iha ihb => exact IsVal.tuple iha ihb
  | nil => exact IsVal.nil
  | cons _ _ ihh iht => exact IsVal.cons ihh iht
  | matchNil _ _ _ ihn => exact ihn
  | matchCons _ _ _ ihc => exact ihc
  | iteTrue _ _ _ iht => exact iht
  | iteFalse _ _ _ ihe => exact ihe
  | letE _ _ _ ihr => exact ihr

end Eval

/-- A closed expression is stuck if it is not a value and cannot step. -/
def Stuck (e : Expr) : Prop := ¬ IsVal e ∧ ∀ e', ¬ Step e e'

end Sublimation
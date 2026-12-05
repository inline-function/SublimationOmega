/-
  Context system, part 2: companion propositions, the anonymous-function
  companion name `$filter`, the predicate bridge, aliases, and lambda
  definitional equality.
-/

import Sublimation.Contract

namespace Sublimation

namespace Companion

/-- A companion proposition is a predicate over a call's arguments and result. -/
structure Companion where
  holds : List Expr → Expr → Prop

/-- The companion obtained directly from a postcondition. -/
def ofPost (post : List Expr → Expr → Prop) : Companion :=
  { holds := post }

@[simp] theorem ofPost_holds (post : List Expr → Expr → Prop) (args : List Expr)
    (r : Expr) : (ofPost post).holds args r ↔ post args r := Iff.rfl

/-- The companion of a function value: the result is the function's result
    and the postcondition holds. -/
def funCompanion (f : List Expr → Expr) (c : Contract.Contract) : Companion :=
  { holds := fun args r => r = f args ∧ c.post args r }

/-- Function companion implies the postcondition. -/
theorem function_companion_post {f : List Expr → Expr} {c : Contract.Contract}
    {args : List Expr} {r : Expr} (h : (funCompanion f c).holds args r) :
    c.post args r :=
  h.2

/-- The companion also records the result of the call. -/
theorem function_companion_result {f : List Expr → Expr} {c : Contract.Contract}
    {args : List Expr} {r : Expr} (h : (funCompanion f c).holds args r) :
    r = f args :=
  h.1

/-- Anonymous-function companion: `$filter<x>` is the body at `x`. -/
def lambdaCompanion (body : Expr → Prop) : Companion :=
  { holds := fun args _ =>
      match args with
      | [x] => body x
      | _ => False }

/-- The `$filter` companion is the lambda companion for the filter predicate. -/
def filterCompanion (body : Expr → Prop) : Companion :=
  lambdaCompanion body

/-- `$filter<x> ↔ body(x)`. -/
theorem filter_companion_iff (body : Expr → Prop) (x r : Expr) :
    (filterCompanion body).holds [x] r ↔ body x :=
  Iff.rfl

/-- Generic lambda companion equivalence. -/
theorem lambda_companion_iff (body : Expr → Prop) (x r : Expr) :
    (lambdaCompanion body).holds [x] r ↔ body x :=
  Iff.rfl

/-- Predicate bridge for a `Bool`-returning function value. -/
def boolCompanion (f : Expr → Expr) : Companion :=
  { holds := fun args _ =>
      match args with
      | [x] => f x = .boolLit true
      | _ => False }

/-- `f<x> ↔ (f(x) = True)`. -/
theorem predicate_bridge (f : Expr → Expr) (x r : Expr) :
    (boolCompanion f).holds [x] r ↔ f x = .boolLit true :=
  Iff.rfl

/-- An alias between two function values. -/
def Alias (g f : Expr → Expr) : Prop :=
  ∀ x, g x = f x

/-- Alias companions are equivalent. -/
theorem alias_companion_iff {g f : Expr → Expr} (h : Alias g f)
    (args : List Expr) (r : Expr) :
    (boolCompanion g).holds args r ↔ (boolCompanion f).holds args r := by
  cases args with
  | nil => simp [boolCompanion]
  | cons x xs =>
      cases xs with
      | nil => simp [boolCompanion, h x]
      | cons y ys => simp [boolCompanion]

/-- Lambda definitional equality: the companion call is the body. -/
def lambdaBody (body : Expr → Expr) (x : Expr) : Expr :=
  body x

theorem lambda_def_eq (body : Expr → Expr) (x : Expr) :
    lambdaBody body x = body x :=
  rfl

end Companion

end Sublimation
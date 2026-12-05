/-
  Representative example: a `ListNat` filter together with its
  companion and contract facts.
-/

import Sublimation.Companion
import Sublimation.TypeSoundness

namespace Sublimation

namespace Examples

open Companion

/-- Executable filter on `List Nat`. -/
def filterNat (p : Nat → Bool) : List Nat → List Nat
  | [] => []
  | x :: xs => if p x = true then x :: filterNat p xs else filterNat p xs

theorem mem_filterNat {p : Nat → Bool} {x : Nat} {xs : List Nat} :
    x ∈ filterNat p xs ↔ x ∈ xs ∧ p x = true := by
  induction xs with
  | nil => simp [filterNat]
  | cons a as ih =>
      by_cases hp : p a = true
      · rw [filterNat, ite_eq_left hp]
        simp only [List.mem_cons]
        rw [ih]
        constructor
        · rintro (rfl | ⟨hx, hpx⟩)
          · exact ⟨Or.inl rfl, hp⟩
          · exact ⟨Or.inr hx, hpx⟩
        · rintro ⟨hxa | hx, hpx⟩
          · subst hxa
            exact Or.inl rfl
          · exact Or.inr ⟨hx, hpx⟩
      · rw [filterNat, ite_eq_right hp]
        simp only [List.mem_cons]
        rw [ih]
        constructor
        · rintro ⟨hx, hpx⟩
          exact ⟨Or.inr hx, hpx⟩
        · rintro ⟨hxa | hx, hpx⟩
          · subst hxa
            exact False.elim (hp hpx)
          · exact ⟨hx, hpx⟩

theorem length_filterNat_le (p : Nat → Bool) (xs : List Nat) :
    (filterNat p xs).length ≤ xs.length := by
  induction xs with
  | nil => simp [filterNat]
  | cons a as ih =>
      simp only [filterNat]
      by_cases hp : p a = true
      · simp [hp]; omega
      · simp [hp]; omega

/-- The predicate `x ≠ 0`. -/
def isNonZero (n : Nat) : Bool := decide (n ≠ 0)

theorem isNonZero_eq_true (n : Nat) : isNonZero n = true ↔ n ≠ 0 := by
  simp [isNonZero]

/-- `ListNat` filter for nonzero elements. -/
def filterNonZero (xs : List Nat) : List Nat :=
  filterNat isNonZero xs

theorem mem_filterNonZero {n : Nat} {xs : List Nat} :
    n ∈ filterNonZero xs ↔ n ∈ xs ∧ n ≠ 0 := by
  rw [filterNonZero, mem_filterNat, isNonZero_eq_true]

theorem length_filterNonZero_le (xs : List Nat) :
    (filterNonZero xs).length ≤ xs.length :=
  length_filterNat_le isNonZero xs

/-- Contract-style postcondition for the filter. -/
def filterPost (xs ys : List Nat) : Prop :=
  (∀ n, n ∈ ys ↔ n ∈ xs ∧ n ≠ 0) ∧ ys.length ≤ xs.length

theorem filter_satisfies_post (xs : List Nat) :
    filterPost xs (filterNonZero xs) :=
  ⟨fun n => mem_filterNonZero (n := n), length_filterNonZero_le xs⟩

/-- The syntactic predicate used by the `$filter` companion. -/
def nonZeroBody (x : Expr) : Prop :=
  x ≠ .natLit 0

/-- `$filter<x> ↔ (x ≠ 0)`. -/
theorem filter_companion_nonzero (x r : Expr) :
    (filterCompanion nonZeroBody).holds [x] r ↔ nonZeroBody x :=
  filter_companion_iff nonZeroBody x r

/-- Lambda definitional equality for the filter predicate. -/
theorem filter_lambda_def_eq (x : Expr) :
    lambdaBody (fun y => y) x = x :=
  lambda_def_eq (fun y => y) x

/-- Alias example: two copies of the same predicate have equivalent companions. -/
theorem alias_predicate_companion {f g : Expr → Expr} (h : Alias g f)
    (args : List Expr) (r : Expr) :
    (boolCompanion g).holds args r ↔ (boolCompanion f).holds args r :=
  alias_companion_iff h args r

end Examples

end Sublimation
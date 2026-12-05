/-
  Core syntax of Sublimation Omega (concise formalization).

  The formal core deliberately uses de Bruijn indices for local variables.
  The surface language uses names; this encoding keeps the metatheory small
  while remaining faithful to scoping and binding.
-/

namespace Sublimation

/-- Core types. -/
inductive Ty : Type where
  | nat : Ty
  | bool : Ty
  | unit : Ty
  | tuple : Ty → Ty → Ty
  | arrow : Ty → Ty → Ty
  | listNat : Ty
  | any : Ty
  | nothing : Ty
deriving DecidableEq, Repr

/-- Core expressions.

    * `var n` refers to the `n`-th enclosing binder (0 = innermost).
    * `matchList e nilBranch consBranch`: in `consBranch`, index 0 is the
      head and index 1 is the tail.
    * `letE T e body`: in `body`, index 0 is the let-bound variable.
-/
inductive Expr : Type where
  | var : Nat → Expr
  | natLit : Nat → Expr
  | boolLit : Bool → Expr
  | unitLit : Expr
  | lam : Ty → Expr → Expr
  | app : Expr → Expr → Expr
  | tuple : Expr → Expr → Expr
  | nil : Expr
  | cons : Expr → Expr → Expr
  | matchList : Expr → Expr → Expr → Expr
  | ite : Expr → Expr → Expr → Expr
  | letE : Ty → Expr → Expr → Expr
deriving DecidableEq, Repr

/-- A typing context is a stack of types; index 0 is the innermost binding. -/
abbrev Ctx := List Ty

namespace Ctx

/-- De Bruijn lookup. -/
def lookup : Ctx → Nat → Option Ty
  | [], _ => none
  | T :: _, 0 => some T
  | _ :: Γ, n + 1 => lookup Γ n

@[simp] theorem lookup_zero (T : Ty) (Γ : Ctx) :
    lookup (T :: Γ) 0 = some T := rfl

@[simp] theorem lookup_succ (T : Ty) (Γ : Ctx) (n : Nat) :
    lookup (T :: Γ) (n + 1) = lookup Γ n := rfl

theorem lookup_append_lt {Γ Δ : Ctx} {n : Nat} (h : n < Γ.length) :
    lookup (Γ ++ Δ) n = lookup Γ n := by
  induction Γ generalizing n with
  | nil => simp at h
  | cons T Γ ih =>
      cases n with
      | zero => rfl
      | succ n =>
          simp only [List.length_cons, List.cons_append] at h ⊢
          exact ih (by omega)

theorem lookup_append_ge {Γ Δ : Ctx} {n : Nat} (h : Γ.length ≤ n) :
    lookup (Γ ++ Δ) n = lookup Δ (n - Γ.length) := by
  induction Γ generalizing n with
  | nil => simp
  | cons T Γ ih =>
      cases n with
      | zero => simp at h
      | succ n =>
          simp only [List.length_cons, List.cons_append] at h ⊢
          have h' : Γ.length ≤ n := by omega
          rw [lookup_succ, ih h']
          congr 1
          omega

/-- Inserting one type at the front and looking up the same index. -/
theorem lookup_cons_insert {Γ : Ctx} {T : Ty} {n : Nat} :
    lookup (T :: Γ) n = some U ↔
      (n = 0 ∧ T = U) ∨ ∃ m, n = m + 1 ∧ lookup Γ m = some U := by
  cases n with
  | zero => simp
  | succ n => simp [lookup_succ]

/-- Removing the type at position `Δ.length` shifts later indices down by one. -/
theorem lookup_append_remove {Δ Γ : Ctx} {T : Ty} {n : Nat}
    (h : Δ.length < n) :
    lookup (Δ ++ T :: Γ) n = lookup (Δ ++ Γ) (n - 1) := by
  induction Δ generalizing n with
  | nil =>
      cases n with
      | zero => simp at h
      | succ n => simp
  | cons U Δ ih =>
      cases n with
      | zero => simp at h
      | succ k =>
          simp only [List.length_cons, List.cons_append] at h ⊢
          have h' : Δ.length < k := by omega
          cases k with
          | zero => simp at h'
          | succ m =>
              simpa using ih (n := m + 1) h'

/-- Removing two types at positions `Δ.length` and `Δ.length + 1`. -/
theorem lookup_append_remove_two {Δ Γ : Ctx} {T₀ T₁ : Ty} {n : Nat}
    (h : Δ.length + 1 < n) :
    lookup (Δ ++ T₀ :: T₁ :: Γ) n = lookup (Δ ++ Γ) (n - 2) := by
  induction Δ generalizing n with
  | nil =>
      cases n with
      | zero => simp at h
      | succ n =>
          cases n with
          | zero => simp at h
          | succ n => simp
  | cons U Δ ih =>
      cases n with
      | zero => simp at h
      | succ n₁ =>
          cases n₁ with
          | zero => simp at h
          | succ n₂ =>
              cases n₂ with
              | zero =>
                  simp only [List.length_cons] at h
                  omega
              | succ m =>
                  simp only [List.length_cons, List.cons_append] at h ⊢
                  have h' : Δ.length + 1 < m + 2 := by omega
                  simpa using ih (n := m + 2) h'

end Ctx

end Sublimation
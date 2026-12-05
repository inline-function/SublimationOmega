/-
  Minimal subtyping fragment for the core language.

  We keep only the rules needed by the concise core:
  reflexivity, transitivity, top, bottom, tuple covariance, and
  function contravariance/covariance.  There are no traits, generics,
  unions, or a full subtyping lattice.
-/

import Sublimation.Syntax

namespace Sublimation

/-- Subtyping judgment `T <: U`. -/
inductive Sub : Ty → Ty → Prop where
  | refl (T : Ty) : Sub T T
  | trans {T U V : Ty} : Sub T U → Sub U V → Sub T V
  | top (T : Ty) : Sub T Ty.any
  | bot (T : Ty) : Sub Ty.nothing T
  | tuple {A A' B B' : Ty} :
      Sub A A' → Sub B B' → Sub (Ty.tuple A B) (Ty.tuple A' B')
  | arrow {A A' B B' : Ty} :
      Sub A' A → Sub B B' → Sub (Ty.arrow A B) (Ty.arrow A' B')

infix:50 " <: " => Sub

namespace Sub

theorem trans' {T U V : Ty} (h₁ : T <: U) (h₂ : U <: V) : T <: V :=
  Sub.trans h₁ h₂

theorem top' (T : Ty) : T <: Ty.any := Sub.top T

theorem bot' (T : Ty) : Ty.nothing <: T := Sub.bot T

theorem tuple' {A A' B B' : Ty} (h₁ : A <: A') (h₂ : B <: B') :
    Ty.tuple A B <: Ty.tuple A' B' :=
  Sub.tuple h₁ h₂

theorem arrow' {A A' B B' : Ty} (h₁ : A' <: A) (h₂ : B <: B') :
    Ty.arrow A B <: Ty.arrow A' B' :=
  Sub.arrow h₁ h₂

/-- A subtype of `Nothing` is `Nothing`. -/
theorem nothing_inv_aux {T U : Ty} (h : T <: U) (hU : U = Ty.nothing) :
    T = Ty.nothing := by
  induction h with
  | refl T => exact hU
  | trans h₁ h₂ ih₁ ih₂ => exact ih₁ (ih₂ hU)
  | top T => cases hU
  | bot T => rfl
  | tuple _ _ _ _ => cases hU
  | arrow _ _ _ _ => cases hU

theorem nothing_inv {T : Ty} (h : T <: Ty.nothing) : T = Ty.nothing :=
  nothing_inv_aux h rfl

/-- A subtype of a base type is that base type or `Nothing`. -/
theorem base_inv_aux {T U : Ty} (h : T <: U) :
    U = Ty.nat ∨ U = Ty.bool ∨ U = Ty.unit ∨ U = Ty.listNat →
      T = U ∨ T = Ty.nothing := by
  induction h with
  | refl T =>
      intro _; exact Or.inl rfl
  | trans h₁ h₂ ih₁ ih₂ =>
      intro hU
      rcases ih₂ hU with hUV | hUn
      · subst hUV
        rcases ih₁ hU with hT | hT
        · exact Or.inl hT
        · exact Or.inr hT
      · exact Or.inr (nothing_inv_aux h₁ hUn)
  | top T =>
      intro hU
      rcases hU with h | h | h | h <;> cases h
  | bot T => intro _; exact Or.inr rfl
  | tuple _ _ _ _ =>
      intro hU
      rcases hU with h | h | h | h <;> cases h
  | arrow _ _ _ _ =>
      intro hU
      rcases hU with h | h | h | h <;> cases h

theorem base_inv {T B : Ty} (h : T <: B)
    (hB : B = Ty.nat ∨ B = Ty.bool ∨ B = Ty.unit ∨ B = Ty.listNat) :
    T = B ∨ T = Ty.nothing :=
  base_inv_aux h hB

/-- Inversion for a subtype of an arrow type. -/
theorem arrow_inv_aux {T U : Ty} (h : T <: U) :
    ∀ {A B : Ty}, U = Ty.arrow A B →
      T = Ty.nothing ∨
        ∃ X Y, T = Ty.arrow X Y ∧ A <: X ∧ Y <: B := by
  induction h with
  | refl T =>
      intro A B hU
      cases hU
      exact Or.inr ⟨A, B, rfl, Sub.refl A, Sub.refl B⟩
  | trans h₁ h₂ ih₁ ih₂ =>
      intro A B hU
      rcases ih₂ hU with hUn | ⟨X, Y, hU, hAX, hYB⟩
      · exact Or.inl (nothing_inv_aux h₁ hUn)
      · rcases ih₁ hU with hTn | ⟨X', Y', hT, hXX', hY'Y⟩
        · exact Or.inl hTn
        · exact Or.inr ⟨X', Y', hT, Sub.trans hAX hXX', Sub.trans hY'Y hYB⟩
  | top T =>
      intro A B hU
      cases hU
  | bot T => intro A B hU; exact Or.inl rfl
  | tuple _ _ _ _ =>
      intro A B hU
      cases hU
  | arrow hA hB =>
      intro A B hU
      cases hU
      exact Or.inr ⟨_, _, rfl, hA, hB⟩

theorem arrow_inv {T A B : Ty} (h : T <: Ty.arrow A B) :
    T = Ty.nothing ∨
      ∃ X Y, T = Ty.arrow X Y ∧ A <: X ∧ Y <: B :=
  arrow_inv_aux h rfl

/-- Inversion for an arrow subtype of an arrow type. -/
theorem arrow_arrow_inv {X Y A B : Ty} (h : Ty.arrow X Y <: Ty.arrow A B) :
    A <: X ∧ Y <: B := by
  rcases arrow_inv h with hN | ⟨X', Y', heq, hAX, hYB⟩
  · cases hN
  · cases heq
    exact ⟨hAX, hYB⟩

end Sub

end Sublimation
/-
  Proof-system soundness for the core propositional fragment.

  `Derives Ax Γ φ` is a deliberately small proof-search relation.  The
  theorem `derives_sound` shows that every derived proposition is
  semantically valid whenever the trusted axioms `Ax` are sound.  A full
  proof-search implementation is out of scope; this establishes the
  semantic contract of the proof system.
-/

import Sublimation.Companion

namespace Sublimation

namespace ProofSystem

/-- Semantic validity relative to assumptions `Γ` and trusted axioms `Ax`. -/
def Valid (Ax : Prop → Prop) (Γ : List Prop) (φ : Prop) : Prop :=
  (∀ ψ, ψ ∈ Γ → ψ) → (∀ ψ, Ax ψ → ψ) → φ

/-- A minimal derivability relation.

    It includes assumptions, trusted axioms, modus ponens, conjunction
    introduction/elimination, and biconditional elimination.  This is
    enough to state and prove proof-system soundness; a complete
    proof-search procedure is deferred. -/
inductive Derives (Ax : Prop → Prop) : List Prop → Prop → Prop where
  | hyp {Γ : List Prop} {φ : Prop} : φ ∈ Γ → Derives Ax Γ φ
  | ax {Γ : List Prop} {φ : Prop} : Ax φ → Derives Ax Γ φ
  | mp {Γ : List Prop} {φ ψ : Prop} :
      Derives Ax Γ (φ → ψ) → Derives Ax Γ φ → Derives Ax Γ ψ
  | and_intro {Γ : List Prop} {φ ψ : Prop} :
      Derives Ax Γ φ → Derives Ax Γ ψ → Derives Ax Γ (φ ∧ ψ)
  | and_left {Γ : List Prop} {φ ψ : Prop} :
      Derives Ax Γ (φ ∧ ψ) → Derives Ax Γ φ
  | and_right {Γ : List Prop} {φ ψ : Prop} :
      Derives Ax Γ (φ ∧ ψ) → Derives Ax Γ ψ
  | iff_mp {Γ : List Prop} {φ ψ : Prop} :
      Derives Ax Γ (φ ↔ ψ) → Derives Ax Γ φ → Derives Ax Γ ψ
  | iff_mpr {Γ : List Prop} {φ ψ : Prop} :
      Derives Ax Γ (φ ↔ ψ) → Derives Ax Γ ψ → Derives Ax Γ φ

/-- Proof-system soundness: derivability implies semantic validity. -/
theorem derives_sound {Ax : Prop → Prop} {Γ : List Prop} {φ : Prop}
    (h : Derives Ax Γ φ) : Valid Ax Γ φ := by
  induction h with
  | hyp hmem => intro hΓ hAx; exact hΓ _ hmem
  | ax hax => intro hΓ hAx; exact hAx _ hax
  | mp _ _ ih₁ ih₂ => intro hΓ hAx; exact ih₁ hΓ hAx (ih₂ hΓ hAx)
  | and_intro _ _ ih₁ ih₂ => intro hΓ hAx; exact ⟨ih₁ hΓ hAx, ih₂ hΓ hAx⟩
  | and_left _ ih => intro hΓ hAx; exact (ih hΓ hAx).1
  | and_right _ ih => intro hΓ hAx; exact (ih hΓ hAx).2
  | iff_mp _ _ ih₁ ih₂ => intro hΓ hAx; exact (ih₁ hΓ hAx).mp (ih₂ hΓ hAx)
  | iff_mpr _ _ ih₁ ih₂ => intro hΓ hAx; exact (ih₁ hΓ hAx).mpr (ih₂ hΓ hAx)

/-- Alias matching the terminology used in the specification. -/
theorem proof_soundness {Ax : Prop → Prop} {Γ : List Prop} {φ : Prop}
    (h : Derives Ax Γ φ) : Valid Ax Γ φ :=
  derives_sound h

end ProofSystem

end Sublimation
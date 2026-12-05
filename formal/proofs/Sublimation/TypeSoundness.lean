/-
  Type soundness for the core: canonical forms, progress, and
  preservation.  No `sorry` is used in this file.
-/

import Sublimation.Semantics

namespace Sublimation

/-! ### Canonical forms and elementary inversions -/

/-- No syntactic value is typed `Nothing`. -/
theorem value_not_nothing_aux {Γ : Ctx} {e : Expr} {Ty0 : Ty}
    (hv : IsVal e) (h : HasType Γ e Ty0) : Ty0 = Ty.nothing → False := by
  induction h with
  | var hlook => intro hEq; cases hv
  | natLit n => intro hEq; cases hEq
  | boolLit b => intro hEq; cases hEq
  | unitLit => intro hEq; cases hEq
  | lam hbody => intro hEq; cases hEq
  | app hf ha ihf iha => intro hEq; cases hv
  | tuple ha hb iha ihb => intro hEq; cases hEq
  | nil => intro hEq; cases hEq
  | cons hh ht ihh iht => intro hEq; cases hEq
  | matchList hscrut hnil hcons ihscrut ihnil ihcons => intro hEq; cases hv
  | ite hc ht he iht ihe => intro hEq; cases hv
  | letE he hbody ihe ihbody => intro hEq; cases hv
  | sub hbody hsub ih =>
      intro hEq
      have hsub' : Sub _ Ty.nothing := hEq ▸ hsub
      exact ih hv (Sub.nothing_inv hsub')

theorem value_not_nothing {Γ : Ctx} {e : Expr} (hv : IsVal e)
    (h : HasType Γ e Ty.nothing) : False :=
  value_not_nothing_aux hv h rfl

/-- Inversion of a value typing at an arrow type. -/
theorem value_arrow_inv_aux {Γ : Ctx} {e : Expr} {Ty0 : Ty} (hv : IsVal e)
    (h : HasType Γ e Ty0) :
    ∀ {A B : Ty}, Ty0 = Ty.arrow A B → ∃ T₀ body, e = .lam T₀ body := by
  induction h with
  | var hlook => intro A B hEq; cases hv
  | natLit n => intro A B hEq; cases hEq
  | boolLit b => intro A B hEq; cases hEq
  | unitLit => intro A B hEq; cases hEq
  | lam hbody => intro A B hEq; exact ⟨_, _, rfl⟩
  | app hf ha ihf iha => intro A B hEq; cases hv
  | tuple ha hb iha ihb => intro A B hEq; cases hEq
  | nil => intro A B hEq; cases hEq
  | cons hh ht ihh iht => intro A B hEq; cases hEq
  | matchList hscrut hnil hcons ihscrut ihnil ihcons => intro A B hEq; cases hv
  | ite hc ht he iht ihe => intro A B hEq; cases hv
  | letE he hbody ihe ihbody => intro A B hEq; cases hv
  | sub hprev hsub ih =>
      intro A B hEq
      have hsub' : Sub _ (Ty.arrow A B) := hEq ▸ hsub
      rcases Sub.arrow_inv hsub' with hN | ⟨X, Y, hT, hAX, hYB⟩
      · exact False.elim (value_not_nothing_aux hv hprev hN)
      · exact ih hv hT

theorem canonical_arrow {Γ : Ctx} {e : Expr} {A B : Ty} (hv : IsVal e)
    (h : HasType Γ e (Ty.arrow A B)) : ∃ T₀ body, e = .lam T₀ body :=
  value_arrow_inv_aux hv h rfl

/-- Inversion of a value typing at `Bool`. -/
theorem value_bool_inv_aux {Γ : Ctx} {e : Expr} {Ty0 : Ty} (hv : IsVal e)
    (h : HasType Γ e Ty0) :
    ∀ {B : Ty}, Ty0 = B → B = Ty.bool →
      e = .boolLit true ∨ e = .boolLit false := by
  induction h with
  | var hlook => intro B hEq hB; cases hv
  | natLit n => intro B hEq hB; subst hB; cases hEq
  | boolLit b =>
      intro B hEq hB
      subst hB
      cases b with
      | true => exact Or.inl rfl
      | false => exact Or.inr rfl
  | unitLit => intro B hEq hB; subst hB; cases hEq
  | lam hbody => intro B hEq hB; subst hB; cases hEq
  | app hf ha ihf iha => intro B hEq hB; cases hv
  | tuple ha hb iha ihb => intro B hEq hB; subst hB; cases hEq
  | nil => intro B hEq hB; subst hB; cases hEq
  | cons hh ht ihh iht => intro B hEq hB; subst hB; cases hEq
  | matchList hscrut hnil hcons ihscrut ihnil ihcons => intro B hEq hB; cases hv
  | ite hc ht he iht ihe => intro B hEq hB; cases hv
  | letE he hbody ihe ihbody => intro B hEq hB; cases hv
  | sub hprev hsub ih =>
      intro B hEq hB
      subst hB
      have hsub' : Sub _ Ty.bool := hEq ▸ hsub
      rcases Sub.base_inv hsub' (Or.inr (Or.inl rfl)) with hT | hN
      · exact ih hv hT rfl
      · exact False.elim (value_not_nothing_aux hv hprev hN)

theorem canonical_bool {Γ : Ctx} {e : Expr} (hv : IsVal e)
    (h : HasType Γ e Ty.bool) :
    e = .boolLit true ∨ e = .boolLit false :=
  value_bool_inv_aux hv h rfl rfl

/-- Inversion of a value typing at `ListNat`. -/
theorem value_list_inv_aux {Γ : Ctx} {e : Expr} {Ty0 : Ty} (hv : IsVal e)
    (h : HasType Γ e Ty0) :
    ∀ {L : Ty}, Ty0 = L → L = Ty.listNat →
      e = .nil ∨ ∃ h t, e = .cons h t := by
  induction h with
  | var hlook => intro L hEq hL; cases hv
  | natLit n => intro L hEq hL; subst hL; cases hEq
  | boolLit b => intro L hEq hL; subst hL; cases hEq
  | unitLit => intro L hEq hL; subst hL; cases hEq
  | lam hbody => intro L hEq hL; subst hL; cases hEq
  | app hf ha ihf iha => intro L hEq hL; cases hv
  | tuple ha hb iha ihb => intro L hEq hL; subst hL; cases hEq
  | nil => intro L hEq hL; exact Or.inl rfl
  | cons hh ht ihh iht => intro L hEq hL; exact Or.inr ⟨_, _, rfl⟩
  | matchList hscrut hnil hcons ihscrut ihnil ihcons => intro L hEq hL; cases hv
  | ite hc ht he iht ihe => intro L hEq hL; cases hv
  | letE he hbody ihe ihbody => intro L hEq hL; cases hv
  | sub hprev hsub ih =>
      intro L hEq hL
      subst hL
      have hsub' : Sub _ Ty.listNat := hEq ▸ hsub
      rcases Sub.base_inv hsub' (Or.inr (Or.inr (Or.inr rfl))) with hT | hN
      · exact ih hv hT rfl
      · exact False.elim (value_not_nothing_aux hv hprev hN)

theorem canonical_list {Γ : Ctx} {e : Expr} (hv : IsVal e)
    (h : HasType Γ e Ty.listNat) :
    e = .nil ∨ ∃ h t, e = .cons h t :=
  value_list_inv_aux hv h rfl rfl

/-- Inversion of a lambda typing at an arrow type. -/
theorem lam_arrow_inv_aux {Γ : Ctx} {e : Expr} {Ty0 : Ty}
    (h : HasType Γ e Ty0) :
    ∀ {T₀ : Ty} {body : Expr} {A B : Ty}, e = .lam T₀ body → Ty0 = Ty.arrow A B →
      ∃ U, HasType (T₀ :: Γ) body U ∧ Sub (Ty.arrow T₀ U) (Ty.arrow A B) := by
  induction h with
  | var hlook => intro T₀ body A B heq hEq; cases heq
  | natLit n => intro T₀ body A B heq hEq; cases heq
  | boolLit b => intro T₀ body A B heq hEq; cases heq
  | unitLit => intro T₀ body A B heq hEq; cases heq
  | lam hbody =>
      intro T₀ body A B heq hEq
      cases heq
      cases hEq
      exact ⟨_, hbody, Sub.refl _⟩
  | app hf ha ihf iha => intro T₀ body A B heq hEq; cases heq
  | tuple ha hb iha ihb => intro T₀ body A B heq hEq; cases heq
  | nil => intro T₀ body A B heq hEq; cases heq
  | cons hh ht ihh iht => intro T₀ body A B heq hEq; cases heq
  | matchList hscrut hnil hcons ihscrut ihnil ihcons =>
      intro T₀ body A B heq hEq; cases heq
  | ite hc ht he iht ihe => intro T₀ body A B heq hEq; cases heq
  | letE he hbody ihe ihbody => intro T₀ body A B heq hEq; cases heq
  | sub hprev hsub ih =>
      rename_i Γ0 e0 T0 U0
      intro T₀ body A B heq hEq
      have hsub' : Sub _ (Ty.arrow A B) := hEq ▸ hsub
      rcases Sub.arrow_inv hsub' with hN | ⟨X, Y, hT, hAX, hYB⟩
      · have hv' : IsVal e0 := by
          rw [heq]
          exact IsVal.lam T₀ body
        exact False.elim (value_not_nothing_aux hv' hprev hN)
      · rcases ih heq hT with ⟨U, hbody, hsub''⟩
        have hsubTarget : Ty.arrow X Y <: Ty.arrow A B := hT ▸ hsub'
        exact ⟨U, hbody, Sub.trans hsub'' hsubTarget⟩

theorem lam_arrow_inv {Γ : Ctx} {T₀ : Ty} {body : Expr} {A B : Ty}
    (h : HasType Γ (.lam T₀ body) (Ty.arrow A B)) :
    ∃ U, HasType (T₀ :: Γ) body U ∧ Sub (Ty.arrow T₀ U) (Ty.arrow A B) :=
  lam_arrow_inv_aux h rfl rfl

/-- Inversion of a `cons` typing at `ListNat`, using that the expression is a value. -/
theorem cons_typing_inv_aux {Γ : Ctx} {e : Expr} {Ty0 : Ty}
    (h : HasType Γ e Ty0) (hv : IsVal e) :
    ∀ {hd tl : Expr}, e = .cons hd tl → Ty0 = Ty.listNat →
      HasType Γ hd Ty.nat ∧ HasType Γ tl Ty.listNat := by
  induction h with
  | var hlook => intro hd tl heq hEq; cases heq
  | natLit n => intro hd tl heq hEq; cases heq
  | boolLit b => intro hd tl heq hEq; cases heq
  | unitLit => intro hd tl heq hEq; cases heq
  | lam hbody => intro hd tl heq hEq; cases heq
  | app hf ha ihf iha => intro hd tl heq hEq; cases heq
  | tuple ha hb iha ihb => intro hd tl heq hEq; cases heq
  | nil => intro hd tl heq hEq; cases heq
  | cons hh ht ihh iht =>
      intro hd tl heq hEq
      cases heq
      exact ⟨hh, ht⟩
  | matchList hscrut hnil hcons ihscrut ihnil ihcons => intro hd tl heq hEq; cases heq
  | ite hc ht he iht ihe => intro hd tl heq hEq; cases heq
  | letE he hbody ihe ihbody => intro hd tl heq hEq; cases heq
  | sub hprev hsub ih =>
      intro hd tl heq hEq
      subst hEq
      have hsub' : Sub _ Ty.listNat := hsub
      rcases Sub.base_inv hsub' (Or.inr (Or.inr (Or.inr rfl))) with hT | hN
      · exact ih hv heq hT
      · exact False.elim (value_not_nothing_aux hv hprev hN)

/-! ### Progress -/

theorem progress_aux {Γ : Ctx} {e : Expr} {T : Ty} (h : HasType Γ e T) :
    Γ = [] → IsVal e ∨ ∃ e', Step e e' := by
  induction h with
  | var hlook =>
      intro hΓ
      subst hΓ
      simp [Ctx.lookup] at hlook
  | natLit n => intro _; exact Or.inl (IsVal.natLit n)
  | boolLit b => intro _; exact Or.inl (IsVal.boolLit b)
  | unitLit => intro _; exact Or.inl IsVal.unitLit
  | lam hbody => intro _; exact Or.inl (IsVal.lam _ _)
  | app hf ha ihf iha =>
      intro hΓ
      rcases ihf hΓ with hvf | ⟨f', hstep⟩
      · rcases canonical_arrow hvf hf with ⟨T₀, body, rfl⟩
        rcases iha hΓ with hva | ⟨a', hstepa⟩
        · exact Or.inr ⟨_, Step.beta hva⟩
        · exact Or.inr ⟨_, Step.app₂ hvf hstepa⟩
      · exact Or.inr ⟨_, Step.app₁ hstep⟩
  | tuple ha hb iha ihb =>
      intro hΓ
      rcases iha hΓ with hva | ⟨a', hstep⟩
      · rcases ihb hΓ with hvb | ⟨b', hstepb⟩
        · exact Or.inl (IsVal.tuple hva hvb)
        · exact Or.inr ⟨_, Step.tuple₂ hva hstepb⟩
      · exact Or.inr ⟨_, Step.tuple₁ hstep⟩
  | nil => intro _; exact Or.inl IsVal.nil
  | cons hh ht ihh iht =>
      intro hΓ
      rcases ihh hΓ with hvh | ⟨h', hstep⟩
      · rcases iht hΓ with hvt | ⟨t', hstept⟩
        · exact Or.inl (IsVal.cons hvh hvt)
        · exact Or.inr ⟨_, Step.cons₂ hvh hstept⟩
      · exact Or.inr ⟨_, Step.cons₁ hstep⟩
  | matchList hscrut hnil hcons ihscrut ihnil ihcons =>
      intro hΓ
      rcases ihscrut hΓ with hv | ⟨e', hstep⟩
      · rcases canonical_list hv hscrut with rfl | ⟨h, t, rfl⟩
        · exact Or.inr ⟨_, Step.matchNil⟩
        · cases hv with
          | cons hh ht => exact Or.inr ⟨_, Step.matchCons hh ht⟩
      · exact Or.inr ⟨_, Step.match₁ hstep⟩
  | ite hc ht he iht ihe =>
      intro hΓ
      rcases iht hΓ with hv | ⟨c', hstep⟩
      · rcases canonical_bool hv hc with rfl | rfl
        · exact Or.inr ⟨_, Step.iteTrue⟩
        · exact Or.inr ⟨_, Step.iteFalse⟩
      · exact Or.inr ⟨_, Step.ite₁ hstep⟩
  | letE he hbody ihe ihbody =>
      intro hΓ
      rcases ihe hΓ with hv | ⟨e', hstep⟩
      · exact Or.inr ⟨_, Step.letVal hv⟩
      · exact Or.inr ⟨_, Step.let₁ hstep⟩
  | sub hbody hsub ih =>
      intro hΓ
      rcases ih hΓ with hv | ⟨e', hstep⟩
      · exact Or.inl hv
      · exact Or.inr ⟨e', hstep⟩

theorem progress {e : Expr} {T : Ty} (h : HasType [] e T) :
    IsVal e ∨ ∃ e', Step e e' :=
  progress_aux h rfl

/-! ### Preservation -/

theorem preservation {Γ : Ctx} {e : Expr} {T : Ty} (h : HasType Γ e T) :
    ∀ {e' : Expr}, Step e e' → HasType Γ e' T := by
  induction h with
  | var hlook => intro e' s; cases s
  | natLit n => intro e' s; cases s
  | boolLit b => intro e' s; cases s
  | unitLit => intro e' s; cases s
  | lam hbody => intro e' s; cases s
  | app hf ha ihf iha =>
      intro e' s
      cases s with
      | app₁ hstep => exact HasType.app (ihf hstep) ha
      | app₂ hv hstep => exact HasType.app hf (iha hstep)
      | beta hv =>
          rcases lam_arrow_inv hf with ⟨U₀, hbody, hsub⟩
          rcases Sub.arrow_arrow_inv hsub with ⟨hA, hB⟩
          exact HasType.sub (substTop_typing (HasType.sub ha hA) hbody) hB
  | tuple ha hb iha ihb =>
      intro e' s
      cases s with
      | tuple₁ hstep => exact HasType.tuple (iha hstep) hb
      | tuple₂ hv hstep => exact HasType.tuple ha (ihb hstep)
  | nil => intro e' s; cases s
  | cons hh ht ihh iht =>
      intro e' s
      cases s with
      | cons₁ hstep => exact HasType.cons (ihh hstep) ht
      | cons₂ hv hstep => exact HasType.cons hh (iht hstep)
  | matchList hscrut hnil hcons ihscrut ihnil ihcons =>
      intro e' s
      cases s with
      | matchNil => exact hnil
      | matchCons hv hvt =>
          rcases cons_typing_inv_aux hscrut (IsVal.cons hv hvt) rfl rfl with ⟨hh, ht⟩
          exact substTwo_typing hh ht hcons
      | match₁ hstep => exact HasType.matchList (ihscrut hstep) hnil hcons
  | ite hc ht he iht ihe =>
      intro e' s
      cases s with
      | iteTrue => exact ht
      | iteFalse => exact he
      | ite₁ hstep => exact HasType.ite (iht hstep) ht he
  | letE he hbody ihe ihbody =>
      intro e' s
      cases s with
      | let₁ hstep => exact HasType.letE (ihe hstep) hbody
      | letVal hv => exact substTop_typing he hbody
  | sub hbody hsub ih =>
      intro e' s
      exact HasType.sub (ih s) hsub

/-- Multi-step preservation. -/
theorem preservation_steps {Γ : Ctx} {e e' : Expr} {T : Ty}
    (h : HasType Γ e T) (s : Steps e e') : HasType Γ e' T := by
  induction s with
  | refl e => exact h
  | step hstep _ ih => exact ih (preservation h hstep)

/-- Type soundness: a closed, well-typed expression never reaches a stuck state. -/
theorem type_soundness {e : Expr} {T : Ty} (h : HasType [] e T) :
    ¬ Stuck e := by
  intro hs
  rcases progress h with hv | ⟨e', hstep⟩
  · exact hs.1 hv
  · exact hs.2 e' hstep

end Sublimation
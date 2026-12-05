/-
  Static semantics: typing, shifting, and substitution for the core.

  The typing judgment is standard for the simply typed lambda calculus
  extended with pairs, `ListNat`, list match, `if`, and `let`.
  Subtyping is available through an explicit subsumption rule.
-/

import Sublimation.Subtyping

namespace Sublimation

/-- Typing judgment `Γ ⊢ e : T`. -/
inductive HasType : Ctx → Expr → Ty → Prop where
  | var {Γ : Ctx} {n : Nat} {T : Ty} :
      Ctx.lookup Γ n = some T → HasType Γ (.var n) T
  | natLit {Γ : Ctx} (n : Nat) : HasType Γ (.natLit n) Ty.nat
  | boolLit {Γ : Ctx} (b : Bool) : HasType Γ (.boolLit b) Ty.bool
  | unitLit {Γ : Ctx} : HasType Γ .unitLit Ty.unit
  | lam {Γ : Ctx} {T : Ty} {body : Expr} {U : Ty} :
      HasType (T :: Γ) body U → HasType Γ (.lam T body) (Ty.arrow T U)
  | app {Γ : Ctx} {f a : Expr} {T U : Ty} :
      HasType Γ f (Ty.arrow T U) → HasType Γ a T → HasType Γ (.app f a) U
  | tuple {Γ : Ctx} {a b : Expr} {A B : Ty} :
      HasType Γ a A → HasType Γ b B → HasType Γ (.tuple a b) (Ty.tuple A B)
  | nil {Γ : Ctx} : HasType Γ .nil Ty.listNat
  | cons {Γ : Ctx} {h t : Expr} :
      HasType Γ h Ty.nat → HasType Γ t Ty.listNat → HasType Γ (.cons h t) Ty.listNat
  | matchList {Γ : Ctx} {e e₁ e₂ : Expr} {T : Ty} :
      HasType Γ e Ty.listNat →
      HasType Γ e₁ T →
      HasType (Ty.nat :: Ty.listNat :: Γ) e₂ T →
      HasType Γ (.matchList e e₁ e₂) T
  | ite {Γ : Ctx} {c t e : Expr} {T : Ty} :
      HasType Γ c Ty.bool → HasType Γ t T → HasType Γ e T →
      HasType Γ (.ite c t e) T
  | letE {Γ : Ctx} {T : Ty} {e body : Expr} {U : Ty} :
      HasType Γ e T → HasType (T :: Γ) body U → HasType Γ (.letE T e body) U
  | sub {Γ : Ctx} {e : Expr} {T U : Ty} :
      HasType Γ e T → Sub T U → HasType Γ e U

namespace HasType

/-- A closed well-typed expression. -/
abbrev Closed {e : Expr} {T : Ty} (_h : HasType [] e T) : Prop := HasType [] e T

end HasType

/-! ### Shifting -/

/-- Shift free variables by `d`, with `c` bound variables already crossed. -/
def shiftAux (d c : Nat) : Expr → Expr
  | .var n => if n < c then .var n else .var (n + d)
  | .natLit n => .natLit n
  | .boolLit b => .boolLit b
  | .unitLit => .unitLit
  | .lam T b => .lam T (shiftAux d (c + 1) b)
  | .app f a => .app (shiftAux d c f) (shiftAux d c a)
  | .tuple a b => .tuple (shiftAux d c a) (shiftAux d c b)
  | .nil => .nil
  | .cons h t => .cons (shiftAux d c h) (shiftAux d c t)
  | .matchList e e₁ e₂ =>
      .matchList (shiftAux d c e) (shiftAux d c e₁) (shiftAux d (c + 2) e₂)
  | .ite cond t e =>
      .ite (shiftAux d c cond) (shiftAux d c t) (shiftAux d c e)
  | .letE T e b => .letE T (shiftAux d c e) (shiftAux d (c + 1) b)

/-- Shift all free variables by `d`. -/
def shiftN (d : Nat) (e : Expr) : Expr := shiftAux d 0 e

/-- Replace variable `j` by `s`, decreasing variables above `j`. -/
def substAux (j : Nat) (s : Expr) : Expr → Expr
  | .var n =>
      if n = j then shiftN j s
      else if n > j then .var (n - 1)
      else .var n
  | .natLit n => .natLit n
  | .boolLit b => .boolLit b
  | .unitLit => .unitLit
  | .lam T b => .lam T (substAux (j + 1) s b)
  | .app f a => .app (substAux j s f) (substAux j s a)
  | .tuple a b => .tuple (substAux j s a) (substAux j s b)
  | .nil => .nil
  | .cons h t => .cons (substAux j s h) (substAux j s t)
  | .matchList e e₁ e₂ =>
      .matchList (substAux j s e) (substAux j s e₁) (substAux (j + 2) s e₂)
  | .ite cond t e =>
      .ite (substAux j s cond) (substAux j s t) (substAux j s e)
  | .letE T e b => .letE T (substAux j s e) (substAux (j + 1) s b)

/-- Simultaneously replace variables `j` and `j+1`. -/
def subst2Aux (j : Nat) (s₀ s₁ : Expr) : Expr → Expr
  | .var n =>
      if n = j then shiftN j s₀
      else if n = j + 1 then shiftN j s₁
      else if n > j + 1 then .var (n - 2)
      else .var n
  | .natLit n => .natLit n
  | .boolLit b => .boolLit b
  | .unitLit => .unitLit
  | .lam T b => .lam T (subst2Aux (j + 1) s₀ s₁ b)
  | .app f a => .app (subst2Aux j s₀ s₁ f) (subst2Aux j s₀ s₁ a)
  | .tuple a b => .tuple (subst2Aux j s₀ s₁ a) (subst2Aux j s₀ s₁ b)
  | .nil => .nil
  | .cons h t => .cons (subst2Aux j s₀ s₁ h) (subst2Aux j s₀ s₁ t)
  | .matchList e e₁ e₂ =>
      .matchList (subst2Aux j s₀ s₁ e) (subst2Aux j s₀ s₁ e₁)
        (subst2Aux (j + 2) s₀ s₁ e₂)
  | .ite cond t e =>
      .ite (subst2Aux j s₀ s₁ cond) (subst2Aux j s₀ s₁ t) (subst2Aux j s₀ s₁ e)
  | .letE T e b => .letE T (subst2Aux j s₀ s₁ e) (subst2Aux (j + 1) s₀ s₁ b)

/-- Substitute `s` for the innermost variable. -/
def substTop (s body : Expr) : Expr := substAux 0 s body

/-- Substitute `s₀` and `s₁` for the two innermost variables. -/
def substTwo (s₀ s₁ body : Expr) : Expr := subst2Aux 0 s₀ s₁ body

/-! ### Typing lemmas for shifting -/

theorem shiftAux_typing {Γ : Ctx} {e : Expr} {T : Ty} (h : HasType Γ e T) :
    ∀ {Δin Γout : Ctx} {d c : Nat} {Δins : Ctx},
      Γ = Δin ++ Γout →
      c = Δin.length →
      d = Δins.length →
      HasType (Δin ++ Δins ++ Γout) (shiftAux d c e) T := by
  induction h with
  | var hlook =>
      rename_i Γ0 n T0
      intro Δin Γout d c Δins hΓ hc hd
      subst hΓ
      subst hc
      subst hd
      by_cases hn : n < Δin.length
      · have hlook' : Ctx.lookup (Δin ++ Δins ++ Γout) n = some T0 := by
          rw [Ctx.lookup_append_lt (by simp [List.length_append]; omega)]
          simpa [Ctx.lookup_append_lt hn] using hlook
        simpa [shiftAux, hn] using HasType.var hlook'
      · have hn' : Δin.length ≤ n := by omega
        have hgoal : Ctx.lookup (Δin ++ (Δins ++ Γout)) (n + Δins.length) = some T0 := by
          rw [Ctx.lookup_append_ge (Γ := Δin) (Δ := Δins ++ Γout)
            (n := n + Δins.length) (by omega : Δin.length ≤ n + Δins.length)]
          rw [show n + Δins.length - Δin.length = Δins.length + (n - Δin.length) by omega]
          rw [Ctx.lookup_append_ge (Γ := Δins) (Δ := Γout)
            (n := Δins.length + (n - Δin.length))
            (by omega : Δins.length ≤ Δins.length + (n - Δin.length))]
          rw [show Δins.length + (n - Δin.length) - Δins.length = n - Δin.length by omega]
          rw [← Ctx.lookup_append_ge hn']
          exact hlook
        have hlook' : Ctx.lookup (Δin ++ Δins ++ Γout) (n + Δins.length) = some T0 := by
          simpa [List.append_assoc] using hgoal
        simpa [shiftAux, hn] using HasType.var hlook'
  | natLit n =>
      rename_i Γ0
      intro Δin Γout d c Δins hΓ hc hd
      subst hΓ
      simpa [shiftAux] using HasType.natLit n
  | boolLit b =>
      rename_i Γ0
      intro Δin Γout d c Δins hΓ hc hd
      subst hΓ
      simpa [shiftAux] using HasType.boolLit b
  | unitLit =>
      rename_i Γ0
      intro Δin Γout d c Δins hΓ hc hd
      subst hΓ
      simpa [shiftAux] using HasType.unitLit
  | lam hbody ih =>
      rename_i Γ0 T0 body U0
      intro Δin Γout d c Δins hΓ hc hd
      have hc' : c + 1 = (T0 :: Δin).length := by simp [hc]
      have hbody' := ih (Δin := T0 :: Δin) (Γout := Γout) (d := d) (c := c + 1)
        (Δins := Δins) (by simp [hΓ, List.cons_append]) hc' hd
      change HasType (Δin ++ Δins ++ Γout)
        (Expr.lam T0 (shiftAux d (c + 1) body)) (Ty.arrow T0 U0)
      exact HasType.lam hbody'
  | app hf ha ihf iha =>
      rename_i Γ0 f a T0 U0
      intro Δin Γout d c Δins hΓ hc hd
      subst hΓ
      exact HasType.app (ihf rfl hc hd) (iha rfl hc hd)
  | tuple ha hb iha ihb =>
      rename_i Γ0 a b A B
      intro Δin Γout d c Δins hΓ hc hd
      subst hΓ
      exact HasType.tuple (iha rfl hc hd) (ihb rfl hc hd)
  | nil =>
      rename_i Γ0
      intro Δin Γout d c Δins hΓ hc hd
      subst hΓ
      simpa [shiftAux] using HasType.nil
  | cons hh ht ihh iht =>
      rename_i Γ0 h t
      intro Δin Γout d c Δins hΓ hc hd
      subst hΓ
      exact HasType.cons (ihh rfl hc hd) (iht rfl hc hd)
  | matchList hscrut hnil hcons ihscrut ihnil ihcons =>
      rename_i Γ0 e0 e1 e2 T0
      intro Δin Γout d c Δins hΓ hc hd
      subst hΓ
      have hscrut' := ihscrut (Δin := Δin) (Γout := Γout) (d := d) (c := c)
        (Δins := Δins) rfl hc hd
      have hnil' := ihnil (Δin := Δin) (Γout := Γout) (d := d) (c := c)
        (Δins := Δins) rfl hc hd
      have hcons' : HasType (Ty.nat :: Ty.listNat :: (Δin ++ Δins ++ Γout))
          (shiftAux d (c + 2) e2) T0 := by
        have hres := ihcons (Δin := Ty.nat :: Ty.listNat :: Δin) (Γout := Γout)
          (d := d) (c := c + 2) (Δins := Δins)
          (by simp [List.cons_append]) (by simp; omega) hd
        simpa [List.cons_append, List.append_assoc] using hres
      change HasType (Δin ++ Δins ++ Γout)
        (Expr.matchList (shiftAux d c e0) (shiftAux d c e1) (shiftAux d (c + 2) e2)) T0
      exact HasType.matchList hscrut' hnil' hcons'
  | ite hcond ht he ihcond iht ihe =>
      rename_i Γ0 c0 t0 e0 T0
      intro Δin Γout d c Δins hΓ hc hd
      subst hΓ
      change HasType (Δin ++ Δins ++ Γout)
        (Expr.ite (shiftAux d c c0) (shiftAux d c t0) (shiftAux d c e0)) T0
      exact HasType.ite (ihcond rfl hc hd) (iht rfl hc hd) (ihe rfl hc hd)
  | letE he hbody ihe ihbody =>
      rename_i Γ0 T0 e0 body U0
      intro Δin Γout d c Δins hΓ hc hd
      subst hΓ
      have hc' : c + 1 = (T0 :: Δin).length := by simp [hc]
      have hbody' := ihbody (Δin := T0 :: Δin) (Γout := Γout) (d := d) (c := c + 1)
        (Δins := Δins) rfl hc' hd
      change HasType (Δin ++ Δins ++ Γout)
        (Expr.letE T0 (shiftAux d c e0) (shiftAux d (c + 1) body)) U0
      exact HasType.letE (ihe rfl hc hd) hbody'
  | sub hbody hsub ih =>
      rename_i Γ0 e0 T0 U0
      intro Δin Γout d c Δins hΓ hc hd
      subst hΓ
      exact HasType.sub (ih rfl hc hd) hsub

theorem shiftN_typing {Γ : Ctx} {e : Expr} {T : Ty} (h : HasType Γ e T)
    (Δ : Ctx) : HasType (Δ ++ Γ) (shiftN Δ.length e) T := by
  have h' := shiftAux_typing (h := h) (Δin := []) (Γout := Γ) (d := Δ.length)
    (c := 0) (Δins := Δ) (by simp) rfl (by simp)
  simpa [shiftN] using h'

/-! ### Typing lemmas for substitution -/

theorem substAux_typing_gen {Γ : Ctx} {s : Expr} {T : Ty} (hs : HasType Γ s T) :
    ∀ {Γ' : Ctx} {body : Expr} {U : Ty},
      HasType Γ' body U →
      ∀ {Δ : Ctx} {j : Nat},
        Γ' = Δ ++ T :: Γ →
        j = Δ.length →
        HasType (Δ ++ Γ) (substAux j s body) U := by
  intro Γ' body U hbody
  induction hbody with
  | var hlook =>
      rename_i Γ0 n T0
      intro Δ j hΓ hj
      subst hΓ
      subst hj
      by_cases hlt : n < Δ.length
      · have hlook' : Ctx.lookup (Δ ++ Γ) n = some T0 := by
          simpa [Ctx.lookup_append_lt hlt] using hlook
        have hn : ¬ n = Δ.length := by omega
        have hn' : ¬ n > Δ.length := by omega
        simpa [substAux, hn, hn'] using HasType.var hlook'
      · by_cases heq : n = Δ.length
        · subst heq
          have hType : T0 = T := by
            have h1 := hlook
            rw [Ctx.lookup_append_ge (by omega : Δ.length ≤ Δ.length)] at h1
            have hd : Δ.length - Δ.length = 0 := by omega
            rw [hd] at h1
            simpa using h1.symm
          subst hType
          simpa [substAux] using shiftN_typing (h := hs) Δ
        · have hgt : n > Δ.length := by omega
          have hlook' : Ctx.lookup (Δ ++ Γ) (n - 1) = some T0 := by
            rw [← Ctx.lookup_append_remove hgt]
            exact hlook
          simpa [substAux, heq, hgt] using HasType.var hlook'
  | natLit n =>
      rename_i Γ0
      intro Δ j hΓ hj
      subst hΓ
      simpa [substAux] using HasType.natLit n
  | boolLit b =>
      rename_i Γ0
      intro Δ j hΓ hj
      subst hΓ
      simpa [substAux] using HasType.boolLit b
  | unitLit =>
      rename_i Γ0
      intro Δ j hΓ hj
      subst hΓ
      simpa [substAux] using HasType.unitLit
  | lam hbody ih =>
      rename_i Γ0 T0 body0 U0
      intro Δ j hΓ hj
      have hΓ' : (T0 :: Γ0) = (T0 :: Δ) ++ T :: Γ := by
        simp [hΓ, List.cons_append]
      have hj' : j + 1 = (T0 :: Δ).length := by simp [hj]
      have ih' := ih (Δ := T0 :: Δ) (j := j + 1) hΓ' hj'
      change HasType (Δ ++ Γ) (Expr.lam T0 (substAux (j + 1) s body0)) (Ty.arrow T0 U0)
      exact HasType.lam ih'
  | app hf ha ihf iha =>
      rename_i Γ0 f a T0 U0
      intro Δ j hΓ hj
      exact HasType.app (ihf hΓ hj) (iha hΓ hj)
  | tuple ha hb iha ihb =>
      rename_i Γ0 a b A B
      intro Δ j hΓ hj
      exact HasType.tuple (iha hΓ hj) (ihb hΓ hj)
  | nil =>
      rename_i Γ0
      intro Δ j hΓ hj
      subst hΓ
      simpa [substAux] using HasType.nil
  | cons hh ht ihh iht =>
      rename_i Γ0 h t
      intro Δ j hΓ hj
      exact HasType.cons (ihh hΓ hj) (iht hΓ hj)
  | matchList hscrut hnil hcons ihscrut ihnil ihcons =>
      rename_i Γ0 e0 e1 e2 T0
      intro Δ j hΓ hj
      have hscrut' := ihscrut hΓ hj
      have hnil' := ihnil hΓ hj
      have hcons' : HasType (Ty.nat :: Ty.listNat :: (Δ ++ Γ))
          (substAux (j + 2) s e2) T0 := by
        have hΓ' : (Ty.nat :: Ty.listNat :: Γ0) =
            (Ty.nat :: Ty.listNat :: Δ) ++ T :: Γ := by
          simp [hΓ, List.cons_append]
        have hj' : j + 2 = (Ty.nat :: Ty.listNat :: Δ).length := by simp [hj]
        have hres := ihcons (Δ := Ty.nat :: Ty.listNat :: Δ) (j := j + 2) hΓ' hj'
        simpa [List.cons_append, List.append_assoc] using hres
      change HasType (Δ ++ Γ)
        (Expr.matchList (substAux j s e0) (substAux j s e1) (substAux (j + 2) s e2)) T0
      exact HasType.matchList hscrut' hnil' hcons'
  | ite hcond ht he ihcond iht ihe =>
      rename_i Γ0 c0 t0 e0 T0
      intro Δ j hΓ hj
      change HasType (Δ ++ Γ)
        (Expr.ite (substAux j s c0) (substAux j s t0) (substAux j s e0)) T0
      exact HasType.ite (ihcond hΓ hj) (iht hΓ hj) (ihe hΓ hj)
  | letE he hbody ihe ihbody =>
      rename_i Γ0 T0 e0 body0 U0
      intro Δ j hΓ hj
      have he' := ihe hΓ hj
      have hΓ' : (T0 :: Γ0) = (T0 :: Δ) ++ T :: Γ := by
        simp [hΓ, List.cons_append]
      have hj' : j + 1 = (T0 :: Δ).length := by simp [hj]
      have ih' := ihbody (Δ := T0 :: Δ) (j := j + 1) hΓ' hj'
      change HasType (Δ ++ Γ)
        (Expr.letE T0 (substAux j s e0) (substAux (j + 1) s body0)) U0
      exact HasType.letE he' ih'
  | sub hbody hsub ih =>
      rename_i Γ0 e0 T0 U0
      intro Δ j hΓ hj
      exact HasType.sub (ih hΓ hj) hsub

theorem substAux_typing {Γ : Ctx} {s : Expr} {T : Ty} (hs : HasType Γ s T) :
    ∀ {Δ : Ctx} {body : Expr} {U : Ty} {j : Nat},
      j = Δ.length →
      HasType (Δ ++ T :: Γ) body U →
      HasType (Δ ++ Γ) (substAux j s body) U := by
  intro Δ body U j hj hbody
  exact substAux_typing_gen (hs := hs) (Γ' := Δ ++ T :: Γ) (body := body) (U := U)
    hbody (Δ := Δ) (j := j) rfl hj

theorem substTop_typing {Γ : Ctx} {s : Expr} {T : Ty} (hs : HasType Γ s T)
    {body : Expr} {U : Ty} (hbody : HasType (T :: Γ) body U) :
    HasType Γ (substTop s body) U := by
  have := substAux_typing (hs := hs) (Δ := []) (body := body) (U := U) (j := 0)
    rfl (by simpa using hbody)
  simpa [substTop] using this

theorem subst2Aux_typing_gen {Γ : Ctx} {s₀ : Expr} {T₀ : Ty} {s₁ : Expr} {T₁ : Ty}
    (hs₀ : HasType Γ s₀ T₀) (hs₁ : HasType Γ s₁ T₁) :
    ∀ {Γ' : Ctx} {body : Expr} {U : Ty},
      HasType Γ' body U →
      ∀ {Δ : Ctx} {j : Nat},
        Γ' = Δ ++ T₀ :: T₁ :: Γ →
        j = Δ.length →
        HasType (Δ ++ Γ) (subst2Aux j s₀ s₁ body) U := by
  intro Γ' body U hbody
  induction hbody with
  | var hlook =>
      rename_i Γ0 n T2
      intro Δ j hΓ hj
      subst hΓ
      subst hj
      by_cases hlt : n < Δ.length
      · have hlook' : Ctx.lookup (Δ ++ Γ) n = some T2 := by
          simpa [Ctx.lookup_append_lt hlt] using hlook
        have hn : ¬ n = Δ.length := by omega
        have hn1 : ¬ n = Δ.length + 1 := by omega
        have hn2 : ¬ n > Δ.length + 1 := by omega
        simpa [subst2Aux, hn, hn1, hn2] using HasType.var hlook'
      · by_cases heq : n = Δ.length
        · subst heq
          have hType : T2 = T₀ := by
            have h1 := hlook
            rw [Ctx.lookup_append_ge (by omega : Δ.length ≤ Δ.length)] at h1
            have hd : Δ.length - Δ.length = 0 := by omega
            rw [hd] at h1
            simpa using h1.symm
          subst hType
          simpa [subst2Aux] using shiftN_typing (h := hs₀) Δ
        · by_cases heq1 : n = Δ.length + 1
          · subst heq1
            have hType : T2 = T₁ := by
              have h1 := hlook
              rw [Ctx.lookup_append_ge (by omega : Δ.length ≤ Δ.length + 1)] at h1
              have hd : Δ.length + 1 - Δ.length = 1 := by omega
              rw [hd] at h1
              simpa using h1.symm
            subst hType
            simpa [subst2Aux] using shiftN_typing (h := hs₁) Δ
          · have hgt : n > Δ.length + 1 := by omega
            have hlook' : Ctx.lookup (Δ ++ Γ) (n - 2) = some T2 := by
              rw [← Ctx.lookup_append_remove_two hgt]
              exact hlook
            simpa [subst2Aux, heq, heq1, hgt] using HasType.var hlook'
  | natLit n =>
      rename_i Γ0
      intro Δ j hΓ hj
      subst hΓ
      simpa [subst2Aux] using HasType.natLit n
  | boolLit b =>
      rename_i Γ0
      intro Δ j hΓ hj
      subst hΓ
      simpa [subst2Aux] using HasType.boolLit b
  | unitLit =>
      rename_i Γ0
      intro Δ j hΓ hj
      subst hΓ
      simpa [subst2Aux] using HasType.unitLit
  | lam hbody ih =>
      rename_i Γ0 T2 body0 U0
      intro Δ j hΓ hj
      have hΓ' : (T2 :: Γ0) = (T2 :: Δ) ++ T₀ :: T₁ :: Γ := by
        simp [hΓ, List.cons_append]
      have hj' : j + 1 = (T2 :: Δ).length := by simp [hj]
      have ih' := ih (Δ := T2 :: Δ) (j := j + 1) hΓ' hj'
      change HasType (Δ ++ Γ) (Expr.lam T2 (subst2Aux (j + 1) s₀ s₁ body0)) (Ty.arrow T2 U0)
      exact HasType.lam ih'
  | app hf ha ihf iha =>
      rename_i Γ0 f a T2 U0
      intro Δ j hΓ hj
      exact HasType.app (ihf hΓ hj) (iha hΓ hj)
  | tuple ha hb iha ihb =>
      rename_i Γ0 a b A B
      intro Δ j hΓ hj
      exact HasType.tuple (iha hΓ hj) (ihb hΓ hj)
  | nil =>
      rename_i Γ0
      intro Δ j hΓ hj
      subst hΓ
      simpa [subst2Aux] using HasType.nil
  | cons hh ht ihh iht =>
      rename_i Γ0 h t
      intro Δ j hΓ hj
      exact HasType.cons (ihh hΓ hj) (iht hΓ hj)
  | matchList hscrut hnil hcons ihscrut ihnil ihcons =>
      rename_i Γ0 e0 e1 e2 T2
      intro Δ j hΓ hj
      have hscrut' := ihscrut hΓ hj
      have hnil' := ihnil hΓ hj
      have hcons' : HasType (Ty.nat :: Ty.listNat :: (Δ ++ Γ))
          (subst2Aux (j + 2) s₀ s₁ e2) T2 := by
        have hΓ' : (Ty.nat :: Ty.listNat :: Γ0) =
            (Ty.nat :: Ty.listNat :: Δ) ++ T₀ :: T₁ :: Γ := by
          simp [hΓ, List.cons_append]
        have hj' : j + 2 = (Ty.nat :: Ty.listNat :: Δ).length := by simp [hj]
        have hres := ihcons (Δ := Ty.nat :: Ty.listNat :: Δ) (j := j + 2) hΓ' hj'
        simpa [List.cons_append, List.append_assoc] using hres
      change HasType (Δ ++ Γ)
        (Expr.matchList (subst2Aux j s₀ s₁ e0) (subst2Aux j s₀ s₁ e1)
          (subst2Aux (j + 2) s₀ s₁ e2)) T2
      exact HasType.matchList hscrut' hnil' hcons'
  | ite hcond ht he ihcond iht ihe =>
      rename_i Γ0 c0 t0 e0 T2
      intro Δ j hΓ hj
      change HasType (Δ ++ Γ)
        (Expr.ite (subst2Aux j s₀ s₁ c0) (subst2Aux j s₀ s₁ t0)
          (subst2Aux j s₀ s₁ e0)) T2
      exact HasType.ite (ihcond hΓ hj) (iht hΓ hj) (ihe hΓ hj)
  | letE he hbody ihe ihbody =>
      rename_i Γ0 T2 e0 body0 U0
      intro Δ j hΓ hj
      have he' := ihe hΓ hj
      have hΓ' : (T2 :: Γ0) = (T2 :: Δ) ++ T₀ :: T₁ :: Γ := by
        simp [hΓ, List.cons_append]
      have hj' : j + 1 = (T2 :: Δ).length := by simp [hj]
      have ih' := ihbody (Δ := T2 :: Δ) (j := j + 1) hΓ' hj'
      change HasType (Δ ++ Γ)
        (Expr.letE T2 (subst2Aux j s₀ s₁ e0) (subst2Aux (j + 1) s₀ s₁ body0)) U0
      exact HasType.letE he' ih'
  | sub hbody hsub ih =>
      rename_i Γ0 e0 T2 U0
      intro Δ j hΓ hj
      exact HasType.sub (ih hΓ hj) hsub

theorem subst2Aux_typing {Γ : Ctx} {s₀ : Expr} {T₀ : Ty} {s₁ : Expr} {T₁ : Ty}
    (hs₀ : HasType Γ s₀ T₀) (hs₁ : HasType Γ s₁ T₁) :
    ∀ {Δ : Ctx} {body : Expr} {U : Ty} {j : Nat},
      j = Δ.length →
      HasType (Δ ++ T₀ :: T₁ :: Γ) body U →
      HasType (Δ ++ Γ) (subst2Aux j s₀ s₁ body) U := by
  intro Δ body U j hj hbody
  exact subst2Aux_typing_gen (hs₀ := hs₀) (hs₁ := hs₁)
    (Γ' := Δ ++ T₀ :: T₁ :: Γ) (body := body) (U := U)
    hbody (Δ := Δ) (j := j) rfl hj

theorem substTwo_typing {Γ : Ctx} {s₀ : Expr} {T₀ : Ty} {s₁ : Expr} {T₁ : Ty}
    (hs₀ : HasType Γ s₀ T₀) (hs₁ : HasType Γ s₁ T₁)
    {body : Expr} {U : Ty} (hbody : HasType (T₀ :: T₁ :: Γ) body U) :
    HasType Γ (substTwo s₀ s₁ body) U := by
  have := subst2Aux_typing (hs₀ := hs₀) (hs₁ := hs₁) (Δ := []) (body := body)
    (U := U) (j := 0) rfl (by simpa using hbody)
  simpa [substTwo] using this

end Sublimation

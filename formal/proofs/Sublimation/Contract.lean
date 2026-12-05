/-
  Context system, part 1: contracts, pre/postconditions, and inline
  references `$` (the result) and `$n` (the `n`-th argument).
-/

import Sublimation.Semantics

namespace Sublimation

namespace Contract

/-- An inline reference is either the result (`$`) or the `n`-th argument (`$n`). -/
inductive Ref where
  | ret
  | param : Nat → Ref
deriving DecidableEq, Repr

/-- An inline environment maps references to the syntactic values they denote. -/
abbrev InlineEnv := Ref → Expr

/-- The inline environment induced by a call with arguments `args` and result `result`. -/
def inlineEnv (args : List Expr) (result : Expr) : InlineEnv
  | .ret => result
  | .param n => args.getD n .unitLit

/-- A proposition schema with inline references. -/
abbrev PropSchema := InlineEnv → Prop

/-- Instantiate a schema at a call site. -/
def instantiate (P : PropSchema) (args : List Expr) (result : Expr) : Prop :=
  P (inlineEnv args result)

@[simp] theorem inline_ret (P : PropSchema) (args : List Expr) (result : Expr) :
    instantiate P args result = P (inlineEnv args result) := rfl

@[simp] theorem inline_param (args : List Expr) (result : Expr) (n : Nat) :
    inlineEnv args result (.param n) = args.getD n .unitLit := rfl

/-- A function contract consists of a pre- and a postcondition. -/
structure Contract where
  pre : List Expr → Prop
  post : List Expr → Expr → Prop

/-- A schema-level contract, using inline references in both conditions. -/
structure SchemaContract where
  pre : PropSchema
  post : PropSchema

/-- Instantiate a schema-level contract at a call site. -/
def SchemaContract.at (c : SchemaContract) (args : List Expr) (result : Expr) : Prop :=
  instantiate c.pre args result ∧ instantiate c.post args result

/-- Semantic satisfaction of a contract by a mathematical function. -/
def Satisfies (f : List Expr → Expr) (c : Contract) : Prop :=
  ∀ args, c.pre args → c.post args (f args)

/-- Call-site pre/post rule: if `f` satisfies `c`, then any call whose
    arguments satisfy the precondition satisfies the postcondition. -/
theorem call_site_pre_post {f : List Expr → Expr} {c : Contract} {args : List Expr}
    (hsat : Satisfies f c) (hpre : c.pre args) :
    c.post args (f args) :=
  hsat args hpre

/-- Schema form of the call-site rule, with `$` bound to the result. -/
theorem call_site_schema_rule {f : List Expr → Expr} {c : SchemaContract}
    (hsat : ∀ args, instantiate c.pre args (f args) →
      instantiate c.post args (f args))
    {args : List Expr} (hpre : instantiate c.pre args (f args)) :
    instantiate c.post args (f args) :=
  hsat args hpre

end Contract

end Sublimation
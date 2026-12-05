# 语法

## 顶层声明

```text
Program ::= { Struct | Union | Trait | Fun | Theorem | Axiom }

Struct  ::= struct Ident [TypeParams] [ ( Field,* ) ] [ < Proposition > ]
Field   ::= Ident : Type [ = Expr ]

Union   ::= type Ident [TypeParams] = Type { | Type }

Trait   ::= trait Ident [TypeParams] [ : Type,* ] { { FunSig } }
FunSig  ::= fun Ident [TypeParams] ( Param,* ) [ < Proposition > ]
             [ : Type [ < Proposition > ] ]

Fun     ::= { Annotation } fun [TypeParams] [Receiver] Ident
             [TypeParams] ( Param,* ) [ < Proposition > ]
             [ : Type [ < Proposition > ] ]
             ( = Expr | Block )

Theorem ::= @theorem fun ...
Axiom   ::= axiom Proposition
Receiver ::= Type "." | "(" Type,* ")" "."
Param    ::= [@list] Ident : Type [= Expr]
```

## 类型

```text
Type ::= TypeAtom { | TypeAtom }

TypeAtom ::=
    QualifiedIdent [TypeArgs]
  | Primitive
  | ( Type,* ) [< Proposition>] => Type [< Proposition>]
  | Type . ( Type,* ) => Type
  | ( Type,* )
  | ( Type )

Primitive ::= Nat | Int | Rat | Str | Bool | Null | Any | Nothing
TypeArgs  ::= [ [Type,*] ]
```

`forall`/rank-N/HKT 不在 v1 表面语法中。

## 表达式

```text
Expr ::=
    if ( Expr ) Branch [else Branch]
  | when ( Expr ) { { Arm } }
  | do Block
  | Lambda
  | Block
  | var Pattern [ : Type ] = Expr
  | ProofChain
  | Tuple
  | Binary

Lambda ::= { [TypeParams] [LambdaParams =>] [Expr] }
LambdaParams ::= LambdaParam {, LambdaParam} [,]
LambdaParam ::= Ident [: Type] | ( BindingList ) [: Type]

Statement ::=
    Var | BindVar | Fun | Theorem
  | if [Proposition] Block [else Block]
  | when [Proposition] { Proposition -> Block }
  | ProofChain | Assert | AxiomStmt | Strategy | Witness | Expr
```

## 模式

```text
Pattern ::=
    Literal
  | Ident [if Expr]
  | is Type [ ( BindingList ) ]
  | is ( BindingList )
  | ( BindingList )
  | else
  | _

BindingList ::= Ident [: Type] {, Ident [: Type]} [,]
```

约束：

- 结构体 `is C(a, b)` 不写组件类型。
- 元组 `is (a: T, b: U)` 写组件类型。
- `var` / lambda 解构不写组件类型。

## 命题

```text
Proposition ::=
    Proposition (∧ | ∨ | → | ↔) PropositionAtom
  | ¬ PropositionAtom
  | ∀ Ident {, Ident} . Proposition
  | ∃ Ident {, Ident} . Proposition
  | ∀@ Ident . Proposition
  | ∃@ Ident . Proposition
  | < Proposition >
  | CustomProposition
  | Expr ( = | ≠ | < | ≤ | > | ≥ | : ) Expr
  | ⊤ | ⊥
```

量词绑定不写类型；域写成前置条件：

```text
∀ n. (n : Nat) → P
```

## 契约

- 前置条件 / 后置条件用 `< ... >` 书写。
- `$` 是返回值内联引用。
- `$n` 是第 n 个参数内联引用。
- 后置条件中的 lambda 使用隐式参数 `$` 或显式参数。

## 受信公理

```text
axiom Proposition
```

受信公理属于当前声明的信任集合 `Ax`，不参与语义证明。
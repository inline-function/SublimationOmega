//! Parser coverage for every declaration form. These tests stop at the CST/AST
//! layer so a failure points at the parser rather than the type checker.

use subl_ir::{Severity, Sources, Syntax};
use subl_frontend::parser::{self, ParseResult};

fn parse_with(source: &str, script: bool) -> ParseResult {
    let mut sources = Sources::default();
    let file = sources.add("decl.subl", source);
    let lexed = subl_frontend::lexer::lex(file, source);
    if script {
        parser::parse_script(file, lexed.tokens, lexed.diags)
    } else {
        parser::parse(file, lexed.tokens, lexed.diags)
    }
}

fn parse_ok(source: &str) -> ParseResult {
    let parsed = parse_with(source, false);
    let errors: Vec<_> = parsed
        .diags
        .iter()
        .filter(|diag| matches!(diag.severity, Severity::Error))
        .collect();
    assert!(errors.is_empty(), "parse errors for {source:?}: {errors:?}");
    parsed
}

fn pprint_roundtrips(source: &str) {
    let mut sources = Sources::default();
    let file = sources.add("decl.subl", source);
    let lexed = subl_frontend::lexer::lex(file, source);
    let parsed = parser::parse(file, lexed.tokens, lexed.diags);
    let syntax = Syntax {
        tokens: parsed.tokens,
        nodes: parsed.nodes,
        root: parsed.root,
    };
    assert_eq!(syntax.pprint(&sources), source);
}

#[test]
fn empty_file_has_no_declarations() {
    let parsed = parse_ok("");
    assert!(parsed.ast.funs.is_empty());
    assert!(parsed.ast.structs.is_empty());
    assert!(parsed.ast.unions.is_empty());
    assert!(parsed.ast.aliases.is_empty());
    assert!(parsed.ast.traits.is_empty());
    assert!(parsed.ast.axioms.is_empty());
    assert!(parsed.ast.defs.is_empty());
    assert!(parsed.ast.set_defs.is_empty());
}

#[test]
fn struct_declaration_collects_fields() {
    let parsed = parse_ok("struct Pair(a: Nat, b: Bool)\n");
    assert_eq!(parsed.ast.structs.len(), 1);
    let pair = &parsed.ast.structs[0];
    assert_eq!(pair.name, "Pair");
    assert!(pair.type_params.is_empty());
    assert_eq!(pair.fields.len(), 2);
    assert_eq!(pair.fields[0].name, "a");
    assert_eq!(pair.fields[1].name, "b");
    assert!(!pair.opaque);
    assert!(pair.pre.is_none());
}

#[test]
fn generic_struct_declaration_collects_type_params() {
    let parsed = parse_ok("struct Box[T](value: T)\nstruct Two[A, B](first: A, second: B)\n");
    assert_eq!(parsed.ast.structs.len(), 2);
    assert_eq!(parsed.ast.structs[0].type_params.len(), 1);
    assert_eq!(parsed.ast.structs[0].type_params[0].name, "T");
    assert_eq!(parsed.ast.structs[1].type_params.len(), 2);
}

#[test]
fn union_type_declaration_collects_members() {
    let parsed = parse_ok(
        "struct A\nstruct B\nstruct C\ntype ABC = A | B | C\n",
    );
    assert_eq!(parsed.ast.structs.len(), 3);
    assert_eq!(parsed.ast.unions.len(), 1);
    assert_eq!(parsed.ast.unions[0].name, "ABC");
    assert_eq!(parsed.ast.unions[0].members.len(), 3);
}

#[test]
fn generic_union_declaration() {
    let parsed = parse_ok("struct None2\nstruct Some2[T](value: T)\ntype Option2[T] = None2 | Some2[T]\n");
    assert_eq!(parsed.ast.unions.len(), 1);
    assert_eq!(parsed.ast.unions[0].type_params.len(), 1);
    assert_eq!(parsed.ast.unions[0].members.len(), 2);
}

#[test]
fn type_alias_declaration() {
    let parsed = parse_ok("struct N\ntype Name = N\n");
    assert_eq!(parsed.ast.aliases.len(), 1);
    assert_eq!(parsed.ast.aliases[0].name, "Name");
    assert!(parsed.ast.aliases[0].type_params.is_empty());
}

#[test]
fn generic_alias_declaration() {
    let parsed = parse_ok("struct Box[T](value: T)\ntype Wrapped[T] = Box[T]\n");
    assert_eq!(parsed.ast.aliases.len(), 1);
    assert_eq!(parsed.ast.aliases[0].type_params.len(), 1);
}

#[test]
fn trait_declaration_collects_members_and_parents() {
    let parsed = parse_ok(
        "trait Show {\n    fun show(): Str\n}\ntrait Pretty: Show {\n    fun pretty(): Str\n}\n",
    );
    assert_eq!(parsed.ast.traits.len(), 2);
    assert_eq!(parsed.ast.traits[0].name, "Show");
    assert_eq!(parsed.ast.traits[0].members.len(), 1);
    assert_eq!(parsed.ast.traits[0].members[0].name, "show");
    assert_eq!(parsed.ast.traits[1].parents.len(), 1);
    assert_eq!(parsed.ast.traits[1].members.len(), 1);
}

#[test]
fn generic_trait_declaration() {
    let parsed = parse_ok("trait Eq2[T] {\n    fun eq(other: T): Bool\n}\n");
    assert_eq!(parsed.ast.traits.len(), 1);
    assert_eq!(parsed.ast.traits[0].type_params.len(), 1);
    assert_eq!(parsed.ast.traits[0].members[0].params.len(), 1);
}

#[test]
fn function_declaration_collects_params_contracts_and_return_type() {
    let parsed = parse_ok("fun add(a: Nat, b: Nat)<a >= 0>: Nat<$ >= 0> = a + b\n");
    assert_eq!(parsed.ast.funs.len(), 1);
    let fun = &parsed.ast.funs[0];
    assert_eq!(fun.name, "add");
    assert_eq!(fun.params.len(), 2);
    assert!(fun.pre.is_some(), "precondition should be parsed");
    assert!(fun.post.is_some(), "postcondition should be parsed");
    assert!(!fun.is_root);
    assert!(!fun.is_theorem);
    assert!(!fun.is_opaque);
    assert!(!fun.is_diverges);
}

#[test]
fn generic_function_declaration() {
    let parsed = parse_ok("fun identity[T](x: T): T = x\n");
    assert_eq!(parsed.ast.funs[0].type_params.len(), 1);
    assert_eq!(parsed.ast.funs[0].type_params[0].name, "T");
}

#[test]
fn extension_receiver_is_recorded() {
    let parsed = parse_ok("fun Nat.double(): Nat = self + self\n");
    assert_eq!(parsed.ast.funs[0].name, "double");
    assert_eq!(parsed.ast.funs[0].receiver.len(), 1);
}

#[test]
fn multiple_receivers_are_recorded() {
    let parsed = parse_ok("fun A, B.combine(): Nat = 0\nstruct A\nstruct B\n");
    assert_eq!(parsed.ast.funs[0].receiver.len(), 2);
}

#[test]
fn attributes_set_function_flags() {
    let parsed = parse_ok(
        "@theorem\nfun t(): Null<True> { axiom True }\n\
         @opaque fun magic(x: Nat): Nat\n\
         @diverges fun loop(n: Nat): IO[Null] = loop(n + 1)\n",
    );
    assert_eq!(parsed.ast.funs.len(), 3);
    assert!(parsed.ast.funs[0].is_theorem);
    assert!(parsed.ast.funs[1].is_opaque);
    assert!(parsed.ast.funs[2].is_diverges);
}

#[test]
fn top_level_axiom_declaration() {
    let parsed = parse_ok("axiom p\naxiom q → r\n");
    assert_eq!(parsed.ast.axioms.len(), 2);
}

#[test]
fn def_declarations_with_and_without_body() {
    let parsed = parse_ok("def P()\ndef Even(n: Nat) = ∃ k. n = 2 * k\n");
    assert_eq!(parsed.ast.defs.len(), 2);
    assert!(parsed.ast.defs[0].body.is_none(), "atomic def");
    assert!(parsed.ast.defs[1].body.is_some(), "defined def");
    assert_eq!(parsed.ast.defs[1].params.len(), 1);
}

#[test]
fn defset_declaration() {
    let parsed = parse_ok(
        "@opaque type Set\n@opaque fun myMem(a: Set, b: Set): Bool\n\
         defset sub(a: Set, p: Set) = { x ∈ a | myMem(x, p) = True }\n",
    );
    assert_eq!(parsed.ast.set_defs.len(), 1);
    let set = &parsed.ast.set_defs[0];
    assert_eq!(set.name, "sub");
    assert_eq!(set.params.len(), 2);
    assert_eq!(set.elem, "x");
}

#[test]
fn opaque_type_is_a_fieldless_opaque_struct() {
    let parsed = parse_ok("@opaque type Set\n");
    assert_eq!(parsed.ast.structs.len(), 1);
    assert!(parsed.ast.structs[0].opaque);
    assert!(parsed.ast.structs[0].fields.is_empty());
}

#[test]
fn many_declarations_coexist_in_one_file() {
    let source = "\
struct Pair(a: Nat, b: Bool)
struct A
struct B
type AB = A | B
type Alias = Pair
trait Show { fun show(): Str }
axiom p
def P()
fun add(a: Nat, b: Nat): Nat = a + b
@theorem
fun t(): Null<True> { axiom True }
@opaque fun magic(x: Nat): Nat
@diverges fun loop(n: Nat): IO[Null] = loop(n + 1)
fun main(): IO[Null] = print(toStr(add(1, 2)))
";
    let parsed = parse_ok(source);
    assert_eq!(parsed.ast.structs.len(), 3);
    assert_eq!(parsed.ast.unions.len(), 1);
    assert_eq!(parsed.ast.aliases.len(), 1);
    assert_eq!(parsed.ast.traits.len(), 1);
    assert_eq!(parsed.ast.axioms.len(), 1);
    assert_eq!(parsed.ast.defs.len(), 1);
    assert_eq!(parsed.ast.funs.len(), 5);
}

#[test]
fn script_mode_wraps_top_level_statements_in_main() {
    let source = "fun twice(n: Nat): Nat = n * 2\n\nvar x = 2 + 3\nprint(toStr(x))\n";
    let parsed = parse_with(source, true);
    let errors: Vec<_> = parsed
        .diags
        .iter()
        .filter(|diag| matches!(diag.severity, Severity::Error))
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(parsed.ast.funs.len(), 2);
    assert_eq!(parsed.ast.funs[0].name, "twice");
    assert_eq!(parsed.ast.funs[1].name, "main");
    assert!(parsed.ast.funs[1].params.is_empty());
}

#[test]
fn declarations_roundtrip_through_the_cst() {
    for source in [
        "struct Pair(a: Nat, b: Bool)\n",
        "trait Show {\n    fun show(): Str\n}\n",
        "fun add(a: Nat, b: Nat)<a >= 0>: Nat<$ >= 0> = a + b\n",
        "type AB = A | B\n",
    ] {
        pprint_roundtrips(source);
    }
}

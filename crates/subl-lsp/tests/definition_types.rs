//! Go-to-definition and go-to-type-definition coverage.

mod common;

use common::{fixture, offset_of, position, project};
use lsp_types::GotoDefinitionResponse;
use subl_lsp::handlers;

fn scalar(
    fixture: &common::Fixture,
    offset: usize,
) -> Option<lsp_types::Location> {
    match handlers::definition(&fixture.ir, &fixture.unit, &fixture.doc, position(fixture, offset))? {
        GotoDefinitionResponse::Scalar(location) => Some(location),
        GotoDefinitionResponse::Array(locations) => locations.first().cloned(),
        GotoDefinitionResponse::Link(links) => links.first().map(|link| lsp_types::Location {
            uri: link.target_uri.clone(),
            range: link.target_selection_range,
        }),
    }
}

fn type_scalar(fixture: &common::Fixture, offset: usize) -> Option<lsp_types::Location> {
    match handlers::type_definition(&fixture.ir, &fixture.unit, &fixture.doc, position(fixture, offset))? {
        GotoDefinitionResponse::Scalar(location) => Some(location),
        GotoDefinitionResponse::Array(locations) => locations.first().cloned(),
        GotoDefinitionResponse::Link(links) => links.first().map(|link| lsp_types::Location {
            uri: link.target_uri.clone(),
            range: link.target_selection_range,
        }),
    }
}

#[test]
fn definition_on_function_call_jumps_to_declaration() {
    let source = "fun add(x: Nat, y: Nat): Nat = x + y\n\nfun main(): IO[Null] = print(toStr(add(1, 2)))\n";
    let fixture = fixture(source);
    let offset = fixture.text.rfind("add").expect("call") + 1;
    let location = scalar(&fixture, offset).expect("definition");
    assert_eq!(location.uri, fixture.doc.uri);
    assert_eq!(location.range.start.line, 0);
    assert_eq!(location.range.start.character, 4);
}

#[test]
fn definition_on_function_declaration_is_itself() {
    let fixture = fixture("fun add(x: Nat, y: Nat): Nat = x + y\n");
    let offset = offset_of(&fixture, "add") + 1;
    let location = scalar(&fixture, offset).expect("definition");
    assert_eq!(location.range.start.line, 0);
    assert_eq!(location.range.start.character, 4);
}

#[test]
fn definition_on_type_annotation_and_constructor() {
    let source = "struct Point(x: Nat, y: Nat)\n\nfun main(): IO[Null] = do {\n    var p: Point = Point(1, 2)\n    print(toStr(p.x))\n}\n";
    let fixture = fixture(source);
    let annotation = fixture.text.find(": Point").expect("annotation") + 3;
    let location = scalar(&fixture, annotation).expect("definition of type");
    assert_eq!(location.range.start.line, 0);

    let constructor = fixture.text.find("Point(1").expect("constructor") + 1;
    let location = scalar(&fixture, constructor).expect("definition of constructor");
    assert_eq!(location.range.start.line, 0);
}

#[test]
fn definition_on_local_and_parameter_uses() {
    let source = "fun add(x: Nat, y: Nat): Nat = do {\n    var total = x + y\n    total\n}\n";
    let fixture = fixture(source);
    let local_use = fixture.text.rfind("total").expect("local use") + 1;
    let location = scalar(&fixture, local_use).expect("local definition");
    assert_eq!(location.range.start.line, 1);

    let parameter_use = fixture.text.find("x + y").expect("param use") + 1;
    let location = scalar(&fixture, parameter_use).expect("parameter definition");
    assert_eq!(location.range.start.line, 0);
}

#[test]
fn definition_on_field_access_resolves_member() {
    let source = "struct Inner(z: Nat)\nstruct Point(inner: Inner, y: Nat)\n\nfun main(): IO[Null] = do {\n    var p: Point = Point(Inner(1), 2)\n    print(toStr(p.inner.z))\n}\n";
    let fixture = fixture(source);
    let offset = fixture.text.find("p.inner").expect("field") + "p.".len();
    // Fields are not first-class symbols, so definition has no target; the
    // handler must return None rather than a bogus location.
    assert!(scalar(&fixture, offset).is_none());
}

#[test]
fn definition_crosses_modules_in_a_project() {
    let fixture = project(&[
        ("util.subl", "fun helper(): Str = \"hi\"\n"),
        ("main.subl", "fun main(): IO[Null] = print(util::helper())\n"),
    ]);
    let offset = offset_of(&fixture, "helper") + 1;
    let location = scalar(&fixture, offset).expect("cross-module definition");
    assert!(
        location.uri.as_str().ends_with("util.subl"),
        "{location:?}"
    );
    assert_eq!(location.range.start.line, 0);
}

#[test]
fn definition_on_proof_binding_usage() {
    let fixture = fixture("fun main(): IO[Null] {\n    axiom p\n    ∴ p\n    print(\"ok\")\n}\n");
    let offset = offset_of(&fixture, "∴ p") + "∴ ".len();
    let location = scalar(&fixture, offset).expect("proof binding definition");
    assert_eq!(location.range.start.line, 1);
    assert_eq!(location.range.start.character, "    axiom ".len() as u32);
}

#[test]
fn definition_on_empty_position_is_none() {
    let fixture = fixture("fun f(n: Nat): Nat = n\n");
    let offset = fixture.text.find("\n\n").map(|index| index + 1).unwrap_or(0);
    assert!(scalar(&fixture, offset).is_none());
}

#[test]
fn type_definition_on_annotated_local() {
    let source = "struct Point(x: Nat, y: Nat)\n\nfun main(): IO[Null] = do {\n    var p: Point = Point(1, 2)\n    print(toStr(p.x))\n}\n";
    let fixture = fixture(source);
    let offset = fixture.text.find("p: Point").expect("local") + 1;
    let location = type_scalar(&fixture, offset).expect("type definition");
    assert_eq!(location.range.start.line, 0);
}

#[test]
fn type_definition_on_field_access_uses_receiver_type() {
    let source = "struct Inner(z: Nat)\nstruct Point(inner: Inner, y: Nat)\n\nfun main(): IO[Null] = do {\n    var p: Point = Point(Inner(1), 2)\n    print(toStr(p.inner.z))\n}\n";
    let fixture = fixture(source);
    let offset = fixture.text.find("p.inner").expect("field") + "p.".len();
    let location = type_scalar(&fixture, offset).expect("type definition of field");
    assert_eq!(location.range.start.line, 0, "{location:?}");
    assert_eq!(location.range.start.character, "struct ".len() as u32);
}

#[test]
fn type_definition_on_constructor_call() {
    let source = "struct Point(x: Nat, y: Nat)\n\nfun main(): IO[Null] = print(toStr(Point(1, 2)))\n";
    let fixture = fixture(source);
    let offset = fixture.text.find("Point(1").expect("constructor") + 1;
    let location = type_scalar(&fixture, offset).expect("type definition of constructor");
    assert_eq!(location.range.start.line, 0);
    assert_eq!(location.range.start.character, "struct ".len() as u32);
}

#[test]
fn type_definition_on_primitive_local_is_none_or_self() {
    let fixture = fixture("fun f(n: Nat): Nat = n\n");
    let offset = fixture.text.find("n: Nat").expect("param") + 1;
    // Primitive types have no declaration; the handler must not panic.
    let _ = type_scalar(&fixture, offset);
}

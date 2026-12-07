use subl_ir::Severity;

#[test]
fn bool_values_are_not_types_and_the_note_explains_the_fix() {
    let source =
        "fun Nat.test(f: (Nat) => Bool<$1 = 0 → $ : True>) : Bool<self = 0 → $ : True> = f(self)\n";
    let ir = subl_frontend::compile_source("main.subl", source).expect("compile source");
    let matching: Vec<_> = ir
        .diags
        .iter()
        .filter(|diagnostic| diagnostic.code == "E-TYPE-UNKNOWN")
        .collect();
    assert_eq!(matching.len(), 2, "{:?}", ir.diags);
    for diagnostic in matching {
        assert_eq!(diagnostic.severity, Severity::Error);
        assert!(
            diagnostic
                .notes
                .iter()
                .any(|note| note.contains("$ = True") && note.contains("Bool")),
            "missing actionable note: {diagnostic:?}"
        );
    }
}

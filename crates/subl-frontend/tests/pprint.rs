#[test]
fn cst_roundtrips_exact_source() {
    let source = "// leading comment\nfun main(): IO[Null] = print(\"hello\")\n";
    let ir = subl_frontend::compile_source("roundtrip.subl", source).expect("compile");
    assert!(
        ir.diags.is_empty(),
        "unexpected diagnostics: {:?}",
        ir.diags
    );
    assert_eq!(ir.syntax.pprint(&ir.sources), source);
}

#[test]
fn cst_roundtrips_unicode_and_trivia() {
    let source =
        "/* 说明 */\n\nfun 打招呼(): Str = \"你好\"\nfun main(): IO[Null] = print(打招呼())\n";
    let ir = subl_frontend::compile_source("unicode.subl", source).expect("compile");
    assert!(
        ir.diags.is_empty(),
        "unexpected diagnostics: {:?}",
        ir.diags
    );
    assert_eq!(ir.syntax.pprint(&ir.sources), source);
}

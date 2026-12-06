use subl_ir::Severity;

#[test]
fn parses_trailing_lambda_calls() {
    let source = "fun go(f: () => Nat): Nat = f()\n\
                  fun applyOne(x: Nat, f: (Nat) => Nat): Nat = f(x)\n\
                  fun main(): IO[Null] = do {\n\
                      print(toStr(go { 42 }))\n\
                      print(toStr(applyOne(3) { x => x + 1 }))\n\
                  }\n";
    let ir = subl_frontend::compile_source("trailing-lambda.subl", source).expect("compile");

    let errors: Vec<_> = ir
        .diags
        .iter()
        .filter(|diag| matches!(diag.severity, Severity::Error))
        .collect();
    assert!(errors.is_empty(), "unexpected errors: {errors:?}");
    assert_eq!(ir.syntax.pprint(&ir.sources), source);
}

#[test]
fn parses_trailing_lambda_after_method_call() {
    let source = "struct Box(value: Nat)\n\
                  fun Box.bump(f: (Nat) => Nat): Nat = f(self.value)\n\
                  fun main(): IO[Null] = print(toStr(Box(5).bump { $ + 1 }))\n";
    let ir = subl_frontend::compile_source("trailing-method.subl", source).expect("compile");

    let errors: Vec<_> = ir
        .diags
        .iter()
        .filter(|diag| matches!(diag.severity, Severity::Error))
        .collect();
    assert!(errors.is_empty(), "unexpected errors: {errors:?}");
    assert_eq!(ir.syntax.pprint(&ir.sources), source);
}

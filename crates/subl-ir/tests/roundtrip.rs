use subl_ir::{
    Def, Element, ExprKind, FileId, FunDef, FunKind, Header, Hir, IrFile, Modules, Prim, Proofs,
    Resolutions, Scopes, Sources, Span, SymbolKind, SymbolTable, Syntax, TokenKind, TypeTable,
};

fn sample() -> IrFile {
    let mut sources = Sources::default();
    let file = sources.add("hello.subl", "fun main(): IO[Null] = print(\"hello\")");

    let mut types = TypeTable::new();
    let str_ty = types.prim(Prim::Str);
    let null_ty = types.prim(Prim::Null);
    let io_null = types.io(null_ty);

    let mut syntax = Syntax::empty(Span::new(file, 0, 1));
    let token = syntax.add_token(TokenKind::Ident("main".to_string()), Span::new(file, 4, 8));
    syntax.nodes[0].children.push(Element::Token(token));

    let mut symbols = SymbolTable::default();
    let def = symbols.add("main", "main", SymbolKind::Fun, Span::new(file, 0, 10));

    let mut hir = Hir::default();
    let body = hir.add_expr(
        ExprKind::Str("hello".to_string()),
        str_ty,
        Span::new(file, 20, 27),
    );
    hir.defs.push(Def::Fun(FunDef {
        id: def,
        name: "main".to_string(),
        params: Vec::new(),
        ret: io_null,
        body,
        span: Span::new(file, 0, 28),
        kind: FunKind::Main,
        type_params: Vec::new(),
        pre: Vec::new(),
        post: Vec::new(),
    }));

    let mut header = Header::new();
    header.entry = Some(def);

    let mut modules = Modules::single("");
    modules.entry = Some(def);
    modules.modules[0].files.push(FileId(0));

    IrFile {
        header,
        sources,
        syntax,
        hir,
        types,
        symbols,
        proofs: Proofs::default(),
        modules,
        scopes: Scopes::default(),
        resolutions: Resolutions::default(),
        diags: Vec::new(),
    }
}

#[test]
fn roundtrip_preserves_dump() {
    let ir = sample();
    let bytes = ir.to_bytes().expect("serialize");
    let back = IrFile::from_bytes(&bytes).expect("deserialize");
    assert_eq!(subl_ir::dump::dump(&ir), subl_ir::dump::dump(&back));
}

#[test]
fn serialization_is_deterministic() {
    let ir = sample();
    let first = ir.to_bytes().expect("serialize");
    let second = ir.to_bytes().expect("serialize");
    assert_eq!(first, second);
}

#[test]
fn rejects_truncated_container() {
    let ir = sample();
    let bytes = ir.to_bytes().expect("serialize");
    let truncated = &bytes[..bytes.len() / 2];
    assert!(IrFile::from_bytes(truncated).is_err());
}

#[test]
fn rejects_bad_magic() {
    let ir = sample();
    let mut bytes = ir.to_bytes().expect("serialize");
    bytes[0] = b'X';
    assert!(IrFile::from_bytes(&bytes).is_err());
}

#[test]
fn rejects_corrupted_payload() {
    let ir = sample();
    let mut bytes = ir.to_bytes().expect("serialize");
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    assert!(IrFile::from_bytes(&bytes).is_err());
}

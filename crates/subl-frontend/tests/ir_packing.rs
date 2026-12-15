//! IR packing: deterministic emission, container round-trips, tamper and
//! truncation errors, and dump stability.

use subl_ir::{dump, IrError, IrFile};

fn compile(source: &str) -> IrFile {
    subl_frontend::compile_source("pack.subl", source).expect("compile source")
}

fn sample() -> IrFile {
    compile("struct Pair(a: Nat, b: Bool)\nfun add(x: Nat, y: Nat): Nat = x + y\nfun main(): IO[Null] = print(toStr(add(1, 2)))\n")
}

fn bytes(ir: &IrFile) -> Vec<u8> {
    ir.to_bytes().expect("serialize")
}

#[test]
fn emission_is_deterministic_for_one_ir_value() {
    let ir = sample();
    assert_eq!(bytes(&ir), bytes(&ir));
}

#[test]
fn emission_is_deterministic_across_compilations() {
    let source = "fun id[T](x: T): T = x\nfun main(): IO[Null] = print(toStr(id(1)))\n";
    assert_eq!(bytes(&compile(source)), bytes(&compile(source)));
}

#[test]
fn container_roundtrip_preserves_the_dump() {
    let ir = sample();
    let back = IrFile::from_bytes(&bytes(&ir)).expect("deserialize");
    assert_eq!(dump::dump(&ir), dump::dump(&back));
}

#[test]
fn container_roundtrip_preserves_sources_and_syntax() {
    let ir = sample();
    let back = IrFile::from_bytes(&bytes(&ir)).expect("deserialize");
    assert_eq!(ir.sources.files.len(), back.sources.files.len());
    assert_eq!(ir.sources.files[0].path, back.sources.files[0].path);
    assert_eq!(ir.sources.files[0].text, back.sources.files[0].text);
    assert_eq!(
        ir.syntax.pprint(&ir.sources),
        back.syntax.pprint(&back.sources)
    );
}

#[test]
fn container_roundtrip_preserves_diagnostics() {
    let ir = compile("fun f(x: Nat): Nat = \"oops\"\nfun main(): IO[Null] = print(\"x\")\n");
    assert!(!ir.diags.is_empty());
    let back = IrFile::from_bytes(&bytes(&ir)).expect("deserialize");
    let original: Vec<_> = ir.diags.iter().map(|diag| (&diag.code, diag.span)).collect();
    let restored: Vec<_> = back
        .diags
        .iter()
        .map(|diag| (&diag.code, diag.span))
        .collect();
    assert_eq!(original, restored);
}

#[test]
fn container_roundtrip_after_an_error_diagnostic() {
    let ir = compile("fun main(): IO[Null] = print(toStr(missing))\n");
    let back = IrFile::from_bytes(&bytes(&ir)).expect("deserialize");
    assert_eq!(dump::dump(&ir), dump::dump(&back));
}

#[test]
fn bad_magic_is_rejected() {
    let mut data = bytes(&sample());
    data[0] = b'X';
    assert!(matches!(IrFile::from_bytes(&data), Err(IrError::BadMagic)));
}

#[test]
fn unsupported_container_format_is_rejected() {
    let mut data = bytes(&sample());
    data[8..10].copy_from_slice(&99u16.to_le_bytes());
    assert!(matches!(
        IrFile::from_bytes(&data),
        Err(IrError::FormatMismatch { found: 99, .. })
    ));
}

#[test]
fn tampered_schema_fingerprint_is_rejected() {
    let mut data = bytes(&sample());
    data[10..18].copy_from_slice(&0u64.to_le_bytes());
    assert!(matches!(
        IrFile::from_bytes(&data),
        Err(IrError::SchemaMismatch { found: 0, .. })
    ));
}

#[test]
fn truncated_header_is_rejected() {
    let data = bytes(&sample());
    assert!(matches!(
        IrFile::from_bytes(&data[..10]),
        Err(IrError::Corrupt(_))
    ));
}

#[test]
fn truncated_directory_is_rejected() {
    let data = bytes(&sample());
    assert!(matches!(
        IrFile::from_bytes(&data[..30]),
        Err(IrError::Corrupt(_))
    ));
}

#[test]
fn truncated_payload_is_rejected() {
    let data = bytes(&sample());
    let cut = &data[..data.len() - 1];
    assert!(matches!(IrFile::from_bytes(cut), Err(IrError::Corrupt(_))));
}

#[test]
fn corrupted_payload_byte_fails_the_checksum() {
    let mut data = bytes(&sample());
    let last = data.len() - 1;
    data[last] ^= 0xff;
    assert!(matches!(IrFile::from_bytes(&data), Err(IrError::Corrupt(_))));
}

#[test]
fn unknown_section_id_is_rejected() {
    let mut data = bytes(&sample());
    data[24..26].copy_from_slice(&999u16.to_le_bytes());
    assert!(matches!(
        IrFile::from_bytes(&data),
        Err(IrError::UnknownSection(999))
    ));
}

#[test]
fn section_overlapping_the_directory_is_rejected() {
    let mut data = bytes(&sample());
    data[26..34].copy_from_slice(&0u64.to_le_bytes());
    assert!(matches!(IrFile::from_bytes(&data), Err(IrError::Corrupt(_))));
}

#[test]
fn empty_input_is_rejected() {
    assert!(matches!(
        IrFile::from_bytes(&[]),
        Err(IrError::Corrupt(_))
    ));
}

#[test]
fn dump_is_stable_and_self_describing() {
    let ir = sample();
    let first = dump::dump(&ir);
    let second = dump::dump(&ir);
    assert_eq!(first, second);
    assert!(first.starts_with("Sublimation Omega IR\n"));
    assert!(first.contains("format:"));
    assert!(first.contains("schema: 0x"));
    assert!(first.contains("pack.subl"));
    assert!(first.contains("types:"));
    assert!(first.contains("structs:"));
}

#[test]
fn dump_of_a_roundtripped_file_is_byte_identical() {
    let ir = sample();
    let back = IrFile::from_bytes(&bytes(&ir)).expect("deserialize");
    assert_eq!(dump::dump(&ir).as_bytes(), dump::dump(&back).as_bytes());
}

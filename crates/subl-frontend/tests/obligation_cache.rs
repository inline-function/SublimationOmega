//! Obligation graph and obligation-level cache integration.
//!
//! One test in this binary so the process-wide counters cannot race another
//! test in the same executable.

use subl_ir::Severity;

#[test]
fn duplicate_assertions_hit_the_obligation_cache() {
    let dir = std::env::temp_dir().join(format!("subl-obligation-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let path = dir.join("main.subl");
    std::fs::write(
        &path,
        r#"
fun main(): IO[Null] {
    axiom p
    ∴ p
    ∴ p
    ∴ p → p
    print("ok")
}
"#,
    )
    .expect("write source");
    subl_frontend::reset_obligation_stats();
    // Isolate from any persistent proof cache on disk: a warm cache would
    // short-circuit the in-memory obligation graph this test exercises.
    subl_frontend::prover::cache::PersistentCache::disable_shared();
    let ir = subl_frontend::compile_file(&path).expect("compile");
    let errors: Vec<String> = ir
        .diags
        .iter()
        .filter(|diag| matches!(diag.severity, Severity::Error))
        .map(|diag| diag.code.clone())
        .collect();
    let (nodes, hits, edges) = subl_frontend::obligation_stats();
    eprintln!("obligation nodes={nodes} cache_hits={hits} dependency_edges={edges}");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(errors.is_empty(), "{errors:?}");
    assert!(
        nodes >= 3,
        "expected at least three obligation nodes, got {nodes}"
    );
    assert!(hits >= 1, "expected an obligation cache hit, got {hits}");
    assert!(
        edges >= 1,
        "expected at least one dependency edge, got {edges}"
    );
}

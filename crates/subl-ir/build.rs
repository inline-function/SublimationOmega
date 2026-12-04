use std::path::{Path, PathBuf};

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = read.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.path());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().map(|e| e == "rs").unwrap_or(false) {
            out.push(path);
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=src");
    let mut files = Vec::new();
    collect(Path::new("src"), &mut files);
    files.sort();

    let mut hasher = blake3::Hasher::new();
    hasher.update(b"subl-ir-schema-v1");
    for file in &files {
        let rel = file
            .strip_prefix("src")
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/");
        hasher.update(rel.as_bytes());
        hasher.update(b"\0");
        if let Ok(bytes) = std::fs::read(file) {
            hasher.update(&bytes);
        }
        hasher.update(b"\0");
    }

    let digest = hasher.finalize();
    let mut head = [0u8; 8];
    head.copy_from_slice(&digest.as_bytes()[..8]);
    let fingerprint = u64::from_le_bytes(head);

    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR");
    let generated = format!(
        "/// Fingerprint of the IR schema, generated from the crate sources.\npub const SCHEMA_FINGERPRINT: u64 = 0x{fingerprint:016x};\n"
    );
    std::fs::write(Path::new(&out_dir).join("schema.rs"), generated)
        .expect("write schema fingerprint");
}

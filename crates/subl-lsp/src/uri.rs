//! Path/URI normalization helpers.
//!
//! Windows paths are compared case-insensitively and always use `/` for the
//! workspace-relative keys the compiler understands.

use std::path::{Component, Path, PathBuf};

use lsp_types::Url;

/// Lexically normalize an absolute path (resolving `.` and `..`).
pub fn normalize_path(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
    };

    let mut out = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(component.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Stable map key for a path.
pub fn path_key(path: &Path) -> String {
    let normalized = normalize_path(path);
    let text = normalized.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

pub fn paths_equal(left: &Path, right: &Path) -> bool {
    path_key(left) == path_key(right)
}

/// Workspace-relative key with `/` separators.
pub fn relative_key(root: &Path, path: &Path) -> String {
    let root = normalize_path(root);
    let path = normalize_path(path);
    path.strip_prefix(&root)
        .unwrap_or(&path)
        .to_string_lossy()
        .replace('\\', "/")
}

pub fn path_to_uri(path: &Path) -> Option<Url> {
    Url::from_file_path(normalize_path(path)).ok()
}

pub fn uri_to_path(uri: &Url) -> Option<PathBuf> {
    uri.to_file_path().ok().map(|path| normalize_path(&path))
}

/// Resolve a compiler source path (usually workspace-relative) against a root.
pub fn source_absolute(root: &Path, source: &str) -> PathBuf {
    let path = Path::new(source);
    if path.is_absolute() {
        normalize_path(path)
    } else {
        normalize_path(&root.join(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_dot_segments() {
        let path = Path::new("/tmp/a/./b/../c");
        let normalized = normalize_path(path);
        assert!(normalized.ends_with(Path::new("a").join("c")));
        assert!(!normalized.to_string_lossy().contains(".."));
    }

    #[test]
    fn relative_keys_use_forward_slashes() {
        let root = Path::new("/tmp/work");
        let file = Path::new("/tmp/work/sub/main.subl");
        assert_eq!(relative_key(root, file), "sub/main.subl");
    }

    #[test]
    fn roundtrips_file_uris() {
        let path = Path::new("C:/tmp/work/main.subl");
        let uri = path_to_uri(path).expect("uri");
        let back = uri_to_path(&uri).expect("path");
        assert!(paths_equal(path, &back));
    }
}

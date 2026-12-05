//! In-memory text documents, UTF-16 position mapping and incremental edits.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use lsp_types::{Position, Range, TextDocumentContentChangeEvent, Url};

use crate::uri::{normalize_path, path_key, relative_key, uri_to_path};

/// Byte offsets of the start of every line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineIndex {
    starts: Vec<usize>,
}

impl Default for LineIndex {
    fn default() -> Self {
        Self { starts: vec![0] }
    }
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let mut starts = Vec::with_capacity(text.len() / 32 + 1);
        starts.push(0);
        for (index, byte) in text.bytes().enumerate() {
            if byte == b'\n' {
                starts.push(index + 1);
            }
        }
        Self { starts }
    }

    pub fn line_count(&self) -> usize {
        self.starts.len()
    }

    /// Start and end (excluding the line ending) of `line`.
    pub fn line_bounds(&self, text: &str, line: usize) -> (usize, usize) {
        if self.starts.is_empty() {
            return (0, 0);
        }
        let line = line.min(self.starts.len() - 1);
        let start = self.starts[line];
        let mut end = self.starts.get(line + 1).copied().unwrap_or(text.len());
        if end > text.len() {
            end = text.len();
        }
        while end > start && matches!(text.as_bytes().get(end - 1), Some(b'\n' | b'\r')) {
            end -= 1;
        }
        (start, end)
    }

    /// LSP position -> byte offset, snapping to char boundaries.
    pub fn offset_at(&self, text: &str, position: Position) -> usize {
        if self.starts.is_empty() {
            return 0;
        }
        let line = position.line as usize;
        if line >= self.starts.len() {
            return text.len();
        }
        let (start, end) = self.line_bounds(text, line);
        let target = position.character as usize;
        if target == 0 {
            return start;
        }

        let mut units = 0usize;
        for (relative, ch) in text[start..end].char_indices() {
            if units >= target {
                return start + relative;
            }
            units += ch.len_utf16();
            if units > target {
                // Position points inside a surrogate pair: snap left.
                return start + relative;
            }
        }
        end
    }

    /// Byte offset -> LSP position using UTF-16 code units.
    pub fn position_at(&self, text: &str, offset: usize) -> Position {
        if self.starts.is_empty() {
            return Position::new(0, 0);
        }
        let mut offset = offset.min(text.len());
        while offset > 0 && !text.is_char_boundary(offset) {
            offset -= 1;
        }
        let line = match self.starts.binary_search(&offset) {
            Ok(index) => index,
            Err(index) => index.saturating_sub(1),
        };
        let start = self.starts[line];
        let character = text[start..offset].encode_utf16().count() as u32;
        Position::new(line as u32, character)
    }

    pub fn position_to_offset_clamped(&self, text: &str, position: Position) -> usize {
        self.offset_at(text, position).min(text.len())
    }
}

#[derive(Clone, Debug)]
pub struct TextDocument {
    pub uri: Url,
    pub path: Option<PathBuf>,
    pub language_id: String,
    pub version: i32,
    pub text: String,
    pub index: LineIndex,
}

impl TextDocument {
    pub fn new(uri: Url, language_id: String, version: i32, text: String) -> Self {
        let path = uri_to_path(&uri);
        let index = LineIndex::new(&text);
        Self {
            uri,
            path,
            language_id,
            version,
            text,
            index,
        }
    }

    pub fn key(&self) -> String {
        match &self.path {
            Some(path) => path_key(path),
            None => self.uri.as_str().to_string(),
        }
    }

    pub fn offset_at(&self, position: Position) -> usize {
        self.index.offset_at(&self.text, position)
    }

    pub fn position_at(&self, offset: usize) -> Position {
        self.index.position_at(&self.text, offset)
    }

    pub fn range_of(&self, start: usize, end: usize) -> Range {
        let start = start.min(self.text.len());
        let end = end.max(start).min(self.text.len());
        Range::new(self.position_at(start), self.position_at(end))
    }

    pub fn apply_change(&mut self, change: &TextDocumentContentChangeEvent) {
        match change.range {
            None => {
                self.text.clear();
                self.text.push_str(&change.text);
            }
            Some(range) => {
                let start = self.offset_at(range.start);
                let end = self.offset_at(range.end).max(start);
                self.text.replace_range(start..end, &change.text);
            }
        }
        self.index = LineIndex::new(&self.text);
    }

    pub fn apply_changes(&mut self, version: i32, changes: &[TextDocumentContentChangeEvent]) {
        for change in changes {
            self.apply_change(change);
        }
        self.version = version;
    }
}

#[derive(Default)]
pub struct DocumentStore {
    docs: HashMap<String, TextDocument>,
}

impl DocumentStore {
    pub fn open(&mut self, uri: Url, language_id: String, version: i32, text: String) {
        let doc = TextDocument::new(uri, language_id, version, text);
        self.docs.insert(doc.key(), doc);
    }

    pub fn close(&mut self, uri: &Url) -> Option<TextDocument> {
        let key = match uri_to_path(uri) {
            Some(path) => path_key(&path),
            None => uri.as_str().to_string(),
        };
        self.docs.remove(&key)
    }

    pub fn get(&self, uri: &Url) -> Option<&TextDocument> {
        let key = match uri_to_path(uri) {
            Some(path) => path_key(&path),
            None => uri.as_str().to_string(),
        };
        self.docs.get(&key)
    }

    pub fn get_mut(&mut self, uri: &Url) -> Option<&mut TextDocument> {
        let key = match uri_to_path(uri) {
            Some(path) => path_key(&path),
            None => uri.as_str().to_string(),
        };
        self.docs.get_mut(&key)
    }

    pub fn get_by_path(&self, path: &Path) -> Option<&TextDocument> {
        self.docs.get(&path_key(path))
    }

    pub fn text_for_path(&self, path: &Path) -> Option<&str> {
        self.get_by_path(path).map(|doc| doc.text.as_str())
    }

    pub fn iter(&self) -> impl Iterator<Item = &TextDocument> {
        self.docs.values()
    }

    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }

    /// Overlay for a workspace-relative project compile.
    pub fn project_overlay(&self, root: &Path) -> BTreeMap<String, String> {
        let mut overlay = BTreeMap::new();
        for doc in self.docs.values() {
            let Some(path) = &doc.path else { continue };
            if !path.starts_with(root) {
                continue;
            }
            let key = relative_key(root, path);
            if key.is_empty() || Path::new(&key).is_absolute() || key.starts_with("../") {
                continue;
            }
            overlay.insert(key, doc.text.clone());
        }
        overlay
    }

    /// Overlay for a single-file compile keyed by file name.
    pub fn file_overlay(&self, path: &Path) -> Option<String> {
        self.text_for_path(path).map(|text| text.to_string())
    }

    pub fn documents_in_project<'a>(
        &'a self,
        root: &Path,
    ) -> impl Iterator<Item = &'a TextDocument> + 'a {
        let root = normalize_path(root);
        self.docs.values().filter(move |doc| {
            doc.path
                .as_ref()
                .map(|path| path.starts_with(&root))
                .unwrap_or(false)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn change(range: Option<Range>, text: &str) -> TextDocumentContentChangeEvent {
        serde_json::from_value(json!({
            "range": range,
            "text": text,
        }))
        .expect("change")
    }

    #[test]
    fn maps_basic_lines() {
        let text = "abc\ndef\n";
        let index = LineIndex::new(text);
        assert_eq!(index.position_at(text, 0), Position::new(0, 0));
        assert_eq!(index.position_at(text, 4), Position::new(1, 0));
        assert_eq!(index.position_at(text, 6), Position::new(1, 2));
        assert_eq!(index.offset_at(text, Position::new(1, 2)), 6);
        assert_eq!(index.offset_at(text, Position::new(9, 9)), 8);
    }

    #[test]
    fn maps_utf16_surrogate_pairs() {
        let text = "a😀b\n";
        let index = LineIndex::new(text);
        // 'a' (1 unit), emoji (2 units), 'b' (1 unit).
        assert_eq!(index.position_at(text, 1), Position::new(0, 1));
        assert_eq!(index.position_at(text, 5), Position::new(0, 3));
        assert_eq!(index.position_at(text, 6), Position::new(0, 4));
        assert_eq!(index.offset_at(text, Position::new(0, 3)), 5);
        assert_eq!(index.offset_at(text, Position::new(0, 2)), 1);
    }

    #[test]
    fn handles_crlf() {
        let text = "a\r\nb\r\n";
        let index = LineIndex::new(text);
        assert_eq!(index.position_at(text, 3), Position::new(1, 0));
        assert_eq!(index.offset_at(text, Position::new(0, 1)), 1);
        let (start, end) = index.line_bounds(text, 0);
        assert_eq!(&text[start..end], "a");
    }

    #[test]
    fn applies_incremental_edits() {
        let uri = Url::parse("file:///tmp/incremental.subl").expect("uri");
        let mut doc = TextDocument::new(uri, "subl".to_string(), 1, "fun main() {}\n".to_string());

        doc.apply_change(&change(
            Some(Range::new(Position::new(0, 12), Position::new(0, 12))),
            "print(1)",
        ));
        assert_eq!(doc.text, "fun main() {print(1)}\n");

        doc.apply_change(&change(
            Some(Range::new(Position::new(0, 0), Position::new(0, 3))),
            "fn",
        ));
        assert_eq!(doc.text, "fn main() {print(1)}\n");
        assert_eq!(doc.version, 1);

        doc.apply_changes(
            2,
            &[change(
                Some(Range::new(Position::new(0, 3), Position::new(0, 7))),
                "entry",
            )],
        );
        assert_eq!(doc.text, "fn entry() {print(1)}\n");
        assert_eq!(doc.version, 2);
    }

    #[test]
    fn applies_full_edits() {
        let uri = Url::parse("file:///tmp/full.subl").expect("uri");
        let mut doc = TextDocument::new(uri, "subl".to_string(), 1, "old".to_string());
        doc.apply_changes(2, &[change(None, "new\n")]);
        assert_eq!(doc.text, "new\n");
        assert_eq!(doc.version, 2);
    }

    #[test]
    fn store_tracks_version_and_close() {
        let uri = Url::parse("file:///tmp/store.subl").expect("uri");
        let mut store = DocumentStore::default();
        store.open(uri.clone(), "subl".to_string(), 1, "a".to_string());
        assert_eq!(store.get(&uri).map(|doc| doc.version), Some(1));
        store
            .get_mut(&uri)
            .expect("doc")
            .apply_changes(3, &[change(None, "b")]);
        assert_eq!(store.get(&uri).map(|doc| doc.version), Some(3));
        assert!(store.close(&uri).is_some());
        assert!(store.get(&uri).is_none());
    }
}

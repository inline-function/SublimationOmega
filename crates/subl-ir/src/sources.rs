use serde::{Deserialize, Serialize};

use crate::FileId;

/// All source files that participate in this compilation.
#[derive(Default, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Sources {
    pub files: Vec<SourceFile>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SourceFile {
    /// Normalized, workspace-relative path using `/` separators.
    pub path: String,
    pub text: String,
}

impl Sources {
    pub fn add(&mut self, path: impl Into<String>, text: impl Into<String>) -> FileId {
        let id = FileId(self.files.len() as u32);
        self.files.push(SourceFile {
            path: path.into(),
            text: text.into(),
        });
        id
    }

    pub fn get(&self, id: FileId) -> &SourceFile {
        &self.files[id.index()]
    }

    pub fn try_get(&self, id: FileId) -> Option<&SourceFile> {
        self.files.get(id.index())
    }
}

use serde::{Deserialize, Serialize};

use crate::{DefId, FileId, ModuleId};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Modules {
    pub modules: Vec<Module>,
    pub mounts: Vec<Mount>,
    pub entry: Option<DefId>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Module {
    pub id: ModuleId,
    pub name: String,
    pub files: Vec<FileId>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Mount {
    pub parent: ModuleId,
    pub name: String,
    pub child: ModuleId,
}

impl Modules {
    pub fn single(name: impl Into<String>) -> Self {
        Modules {
            modules: vec![Module {
                id: ModuleId(0),
                name: name.into(),
                files: Vec::new(),
            }],
            mounts: Vec::new(),
            entry: None,
        }
    }

    pub fn root(&self) -> &Module {
        &self.modules[0]
    }
}

impl Default for Modules {
    fn default() -> Self {
        Self::single("")
    }
}

pub mod config;
pub mod lexer;
pub mod lower;
pub mod obligations;
pub mod parser;
pub mod project;
pub mod prove;
pub mod prove2;
pub mod prover;
pub mod strategy;
pub mod terminate;

pub use obligations::{obligation_stats, reset_obligation_stats};

pub use project::compile_project;

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Context, Result};
use subl_ir::{IrFile, Modules, Sources, Syntax};

/// Compile one in-memory source file into a complete IR package.
pub fn compile_source(path: &str, text: &str) -> Result<IrFile> {
    let mut sources = Sources::default();
    let file = sources.add(path, text);

    let lexed = lexer::lex(file, text);
    let parsed = if path.ends_with(".subs") {
        parser::parse_script(file, lexed.tokens, lexed.diags)
    } else {
        parser::parse(file, lexed.tokens, lexed.diags)
    };

    let syntax = Syntax {
        tokens: parsed.tokens,
        nodes: parsed.nodes,
        root: parsed.root,
    };

    let source_hash = *blake3::hash(text.as_bytes()).as_bytes();

    let mut modules = Modules::single("");
    modules.modules[0].files.push(file);

    Ok(lower::lower(
        source_hash,
        sources,
        syntax,
        parsed.ast,
        modules,
        BTreeSet::new(),
        Vec::new(),
        parsed.diags,
    ))
}

/// Compile a `.subl` file from disk.
pub fn compile_file(path: &Path) -> Result<IrFile> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("读取 {} 失败", path.display()))?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("input.subl");
    compile_source(name, &text)
}

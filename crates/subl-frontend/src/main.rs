use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use subl_ir::{dump, Diagnostic, IrFile, Severity, Span};

#[derive(Parser)]
#[command(
    name = "subl-frontend",
    version,
    about = "Sublimation Omega frontend: .subl -> .sir"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Type-check source files and report diagnostics.
    Check {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
    },
    /// Compile a source file into a binary IR package.
    Emit {
        entry: PathBuf,
        #[arg(short, long)]
        out: PathBuf,
        /// Also write a deterministic text rendering of the IR.
        #[arg(long)]
        dump_ir: Option<PathBuf>,
    },
    /// Print a deterministic text rendering of an existing IR package.
    Dump { input: PathBuf },
}

fn main() {
    let cli = Cli::parse();
    let code = match run(cli.command) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error:#}");
            2
        }
    };
    std::process::exit(code);
}

fn run(command: Command) -> Result<i32> {
    match command {
        Command::Check { paths } => {
            let mut failed = false;
            for path in paths {
                let ir = if path.is_dir() {
                    subl_frontend::compile_project(&path)?
                } else {
                    subl_frontend::compile_file(&path)?
                };
                failed |= report(&ir);
                if !failed {
                    println!("ok: {}", path.display());
                }
            }
            Ok(if failed { 1 } else { 0 })
        }
        Command::Emit {
            entry,
            out,
            dump_ir,
        } => {
            let ir = if entry.is_dir() {
                subl_frontend::compile_project(&entry)?
            } else {
                subl_frontend::compile_file(&entry)?
            };
            if report(&ir) {
                return Ok(1);
            }

            let bytes = ir.to_bytes()?;
            std::fs::write(&out, &bytes).with_context(|| format!("写入 {} 失败", out.display()))?;

            if let Some(dump_path) = dump_ir {
                std::fs::write(&dump_path, dump::dump(&ir))
                    .with_context(|| format!("写入 {} 失败", dump_path.display()))?;
            }

            println!("{}", out.display());
            Ok(0)
        }
        Command::Dump { input } => {
            let bytes =
                std::fs::read(&input).with_context(|| format!("读取 {} 失败", input.display()))?;
            let ir = IrFile::from_bytes(&bytes)?;
            print!("{}", dump::dump(&ir));
            Ok(0)
        }
    }
}

/// Print diagnostics and return whether any error was reported.
fn report(ir: &IrFile) -> bool {
    let mut failed = false;
    for diag in &ir.diags {
        eprintln!("{}", render(ir, diag));
        if matches!(diag.severity, Severity::Error) {
            failed = true;
        }
    }
    failed
}

fn render(ir: &IrFile, diag: &Diagnostic) -> String {
    let mut out = format!("{:?}[{}]: {}", diag.severity, diag.code, diag.message);
    if let Some(span) = diag.span {
        if let Some((path, line, col)) = location(ir, span) {
            out.push_str(&format!("\n  --> {path}:{line}:{col}"));
        }
    }
    for note in &diag.notes {
        out.push_str(&format!("\n  note: {note}"));
    }
    out
}

fn location(ir: &IrFile, span: Span) -> Option<(&str, usize, usize)> {
    let file = ir.sources.try_get(span.file)?;
    let upto = file.text.get(..span.start as usize)?;
    let line = upto.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let col = upto
        .rfind('\n')
        .map(|index| upto.len() - index)
        .unwrap_or(upto.len() + 1);
    Some((file.path.as_str(), line, col))
}

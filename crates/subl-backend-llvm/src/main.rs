use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use subl_ir::IrFile;

#[derive(Parser)]
#[command(
    name = "subl-backend-llvm",
    version,
    about = "Sublimation Omega LLVM backend: .sir -> LLVM IR / native executable"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Lower an IR package to LLVM IR and (via clang) a native executable.
    Build {
        input: PathBuf,
        #[arg(short, long)]
        out: PathBuf,
        /// Only emit LLVM IR text (`main.ll`); do not invoke clang/llc.
        #[arg(long)]
        ir_only: bool,
        /// Also emit an object file (`main.o`) via clang/llc.
        #[arg(long)]
        object: bool,
        /// Also emit bitcode (`main.bc`) via clang.
        #[arg(long)]
        bitcode: bool,
    },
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
        Command::Build {
            input,
            out,
            ir_only,
            object,
            bitcode,
        } => {
            let bytes = std::fs::read(&input)
                .with_context(|| format!("read {} failed", input.display()))?;
            let ir = IrFile::from_bytes(&bytes)?;
            let opts = subl_backend_llvm::BuildOptions {
                ir_only,
                object,
                bitcode,
            };
            let report = subl_backend_llvm::build(&ir, &out, &opts)?;
            for w in &report.warnings {
                eprintln!("warning: {w}");
            }
            println!("{}", report.ll_path.display());
            if let Some(obj) = &report.object_path {
                println!("{}", obj.display());
            }
            if let Some(bc) = &report.bitcode_path {
                println!("{}", bc.display());
            }
            if let Some(exe) = &report.exe_path {
                println!("{}", exe.display());
            }
            Ok(0)
        }
    }
}

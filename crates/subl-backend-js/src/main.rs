use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use subl_ir::IrFile;

#[derive(Parser)]
#[command(
    name = "subl-backend-js",
    version,
    about = "Sublimation Omega JavaScript backend: .sir -> ES modules"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Lower an IR package into runnable ES modules.
    Build {
        input: PathBuf,
        #[arg(short, long)]
        out: PathBuf,
        /// Reserved for source map emission.
        #[arg(long)]
        sourcemap: bool,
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
            sourcemap,
        } => {
            let _ = sourcemap;
            let bytes =
                std::fs::read(&input).with_context(|| format!("读取 {} 失败", input.display()))?;
            let ir = IrFile::from_bytes(&bytes)?;
            subl_backend_js::emit(&ir, &out)?;
            println!("{}", out.display());
            Ok(0)
        }
    }
}

//! `subl` — the Sublimation Omega build tool and package manager.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};

use subl_cli::build::{self, Backend, BuildOptions};
use subl_cli::manifest::{Dependency, Manifest};
use subl_cli::registry::Registry;

#[derive(Parser)]
#[command(
    name = "subl",
    version,
    about = "Sublimation Omega build tool and package manager",
    long_about = "subl builds Sublimation Omega projects and manages their dependencies.\n\
                  A project is a directory with a Subl.toml manifest; dependencies come\n\
                  from the local registry at $SUBL_HOME/registry (default ~/.subl/registry)."
)]
struct Cli {
    /// Project directory (defaults to the current directory).
    #[arg(long, global = true, value_name = "DIR")]
    project: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create a new project in the current directory (or a new `[name]` dir).
    Init {
        /// Directory to create; defaults to the current directory.
        name: Option<String>,
        /// Package name to write into Subl.toml (defaults to the directory name).
        #[arg(long)]
        package_name: Option<String>,
    },
    /// Compile the project and drive a backend.
    Build {
        #[arg(long, value_enum, default_value = "js")]
        backend: BackendArg,
        /// Release mode (LLVM: also emit object and bitcode).
        #[arg(long)]
        release: bool,
        /// Fail instead of updating Subl.lock.
        #[arg(long)]
        locked: bool,
        /// Print progress information.
        #[arg(long, short)]
        verbose: bool,
    },
    /// Build, then run the program.
    Run {
        #[arg(long, value_enum, default_value = "js")]
        backend: BackendArg,
        #[arg(long)]
        release: bool,
        #[arg(long)]
        locked: bool,
        /// Arguments forwarded to the program (after `--`).
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Run every test under `tests/`.
    Test {
        #[arg(long, value_enum, default_value = "js")]
        backend: BackendArg,
    },
    /// Add a dependency to Subl.toml.
    Add {
        /// `name` or `name@version`.
        spec: String,
        /// Registry path override (defaults to the registry).
        #[arg(long)]
        path: Option<PathBuf>,
    },
    /// Type-check the project and its dependencies without building a backend.
    Check {
        #[arg(long)]
        locked: bool,
    },
    /// Remove build artifacts.
    Clean,
    /// Print the resolved dependency tree.
    Tree,
}

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
enum BackendArg {
    Js,
    Llvm,
}

impl BackendArg {
    fn backend(self) -> Backend {
        match self {
            BackendArg::Js => Backend::Js,
            BackendArg::Llvm => Backend::Llvm,
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::from(2)
        }
    }
}

fn run(cli: Cli) -> Result<ExitCode> {
    let cwd = std::env::current_dir().context("cannot determine the current directory")?;
    let root = cli.project.unwrap_or(cwd);

    match cli.command {
        Command::Init { name, package_name } => init(&root, name, package_name),
        Command::Build {
            backend,
            release,
            locked,
            verbose,
        } => {
            let opts = BuildOptions {
                backend: backend.backend(),
                release,
                locked,
                verbose,
            };
            let outcome = build::build_project(&root, &opts)?;
            println!(
                "built {} ({})",
                outcome.out_dir.display(),
                outcome.backend.as_str()
            );
            Ok(ExitCode::SUCCESS)
        }
        Command::Run {
            backend,
            release,
            locked,
            args,
        } => {
            let opts = BuildOptions {
                backend: backend.backend(),
                release,
                locked,
                verbose: false,
            };
            let code = build::run_project(&root, &opts, &args)?;
            Ok(ExitCode::from(u8::try_from(code).unwrap_or(1)))
        }
        Command::Test { backend } => {
            let opts = BuildOptions {
                backend: backend.backend(),
                ..BuildOptions::default()
            };
            let (passed, failed) = build::run_tests(&root, &opts)?;
            println!(
                "{} passed, {} failed{}",
                passed.len(),
                failed.len(),
                if failed.is_empty() { "" } else { " (failure)" }
            );
            if failed.is_empty() {
                Ok(ExitCode::SUCCESS)
            } else {
                Ok(ExitCode::from(1))
            }
        }
        Command::Add { spec, path } => add(&root, &spec, path),
        Command::Check { locked } => {
            let opts = BuildOptions {
                locked,
                ..BuildOptions::default()
            };
            let manifest = Manifest::load(&root)?;
            let registry = Registry::open()?;
            let (ir, _graph, _prepared) =
                build::compile_project_with_deps(&root, &manifest, &registry, &opts)?;
            let errors = ir
                .diags
                .iter()
                .filter(|d| matches!(d.severity, subl_ir::Severity::Error))
                .count();
            println!(
                "checked {}: {} file(s), {} error(s), {} warning(s)",
                root.display(),
                ir.sources.files.len(),
                errors,
                ir.diags.len().saturating_sub(errors)
            );
            Ok(ExitCode::SUCCESS)
        }
        Command::Clean => {
            build::clean(&root)?;
            println!("cleaned {}", root.join("target").display());
            Ok(ExitCode::SUCCESS)
        }
        Command::Tree => tree(&root),
    }
}

fn init(
    root: &std::path::Path,
    name: Option<String>,
    package_name: Option<String>,
) -> Result<ExitCode> {
    let dir = match &name {
        Some(name) => root.join(name),
        None => root.to_path_buf(),
    };
    std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;

    let manifest_path = dir.join(subl_cli::MANIFEST_NAME);
    if manifest_path.exists() {
        bail!("{} already exists", manifest_path.display());
    }
    let dir_name = dir
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "app".to_string());
    let package = package_name.unwrap_or(dir_name);

    std::fs::write(
        &manifest_path,
        format!(
            "[package]\nname = \"{package}\"\nversion = \"0.1.0\"\nedition = \"2021\"\ndescription = \"\"\n\n\
             [dependencies]\n\n\
             [scripts]\n\n\
             [build]\nbackend = \"js\"\nentry = \"main.subl\"\n"
        ),
    )?;
    let main = dir.join("main.subl");
    if !main.exists() {
        std::fs::write(
            &main,
            "fun main(): IO[Null] = print(\"hello from Sublimation Omega\")\n",
        )?;
    }
    let settings = dir.join(".settings");
    if !settings.exists() {
        std::fs::write(&settings, "// per-directory compiler configuration\n")?;
    }
    let gitignore = dir.join(".gitignore");
    if !gitignore.exists() {
        std::fs::write(&gitignore, "/target\n")?;
    }
    let tests = dir.join("tests");
    if !tests.exists() {
        std::fs::create_dir_all(&tests)?;
        std::fs::write(
            tests.join("smoke.subl"),
            "fun main(): IO[Null] = print(\"test ok\")\n",
        )?;
    }
    println!("created project `{package}` in {}", dir.display());
    Ok(ExitCode::SUCCESS)
}

fn add(root: &std::path::Path, spec: &str, path: Option<PathBuf>) -> Result<ExitCode> {
    let manifest_path = root.join(subl_cli::MANIFEST_NAME);
    if !manifest_path.exists() {
        bail!(
            "no {} in {}; run `subl init` first",
            subl_cli::MANIFEST_NAME,
            root.display()
        );
    }
    let manifest = Manifest::load(root)?;
    let (name, version) = match spec.split_once('@') {
        Some((name, version)) => (name.to_string(), Some(version.to_string())),
        None => (spec.to_string(), None),
    };

    // Verify the dependency exists before writing anything.
    let value = if let Some(path) = path {
        format!("{{ path = {:?} }}", path.to_string_lossy())
    } else {
        let registry = Registry::open()?;
        let req = subl_cli::resolve::Requirement::parse(version.as_deref().unwrap_or("*"))?;
        let found = registry.find(&name, &req).ok_or_else(|| {
            anyhow::anyhow!(
                "package `{name}`{} is not in the registry at {}",
                version.map(|v| format!("@{v}")).unwrap_or_default(),
                registry.root.display()
            )
        })?;
        format!("{:?}", found.version.to_string())
    };

    // Rewrite only the [dependencies] table, preserving everything else.
    let text = std::fs::read_to_string(&manifest_path)?;
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut in_deps;
    let mut inserted = false;
    let mut index = 0;
    while index < lines.len() {
        let trimmed = lines[index].trim();
        if trimmed.starts_with('[') {
            in_deps = trimmed == "[dependencies]";
            if in_deps && !inserted {
                // Replace an existing entry with the same name.
                let mut look = index + 1;
                let mut replaced = false;
                while look < lines.len() && !lines[look].trim().starts_with('[') {
                    if lines[look].trim().starts_with(&format!("{name} "))
                        || lines[look].trim().starts_with(&format!("{name}="))
                    {
                        lines[look] = format!("{name} = {value}");
                        replaced = true;
                        break;
                    }
                    look += 1;
                }
                if !replaced {
                    lines.insert(index + 1, format!("{name} = {value}"));
                }
                inserted = true;
                index += 1;
            }
        }
        index += 1;
    }
    if !inserted {
        lines.push(String::new());
        lines.push("[dependencies]".to_string());
        lines.push(format!("{name} = {value}"));
    }
    let mut out = lines.join("\n");
    out.push('\n');
    std::fs::write(&manifest_path, out)?;

    // Sanity: the manifest must still parse.
    Manifest::load(root).context("the manifest no longer parses after `subl add`")?;
    let _ = manifest;
    println!("added {name} = {value}");
    Ok(ExitCode::SUCCESS)
}

fn tree(root: &std::path::Path) -> Result<ExitCode> {
    let manifest = Manifest::load(root)?;
    let registry = Registry::open()?;
    let graph = build::resolve_graph(root, &manifest, &registry)?;
    print!("{}", graph.render_tree(manifest.name()));
    Ok(ExitCode::SUCCESS)
}

// Keep the manifest `Dependency` import obviously used for docs/tests.
#[allow(dead_code)]
fn _dependency_types(_dep: Dependency) {}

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
        /// Wall-clock budget per obligation, in milliseconds.
        #[arg(long)]
        budget_ms: Option<u64>,
        /// Step budget per obligation.
        #[arg(long)]
        steps: Option<u64>,
        /// Emit `[progress]` events on stderr (TUI/GUI stream).
        #[arg(long)]
        progress: bool,
        /// Render a live proof progress bar on stderr (implies `--progress`).
        #[arg(long)]
        progress_bar: bool,
        /// Fast verification: give every obligation a very small budget
        /// (500ms / 20k steps) and report an error when it is exceeded.
        #[arg(long, conflicts_with = "unlimited")]
        fast: bool,
        /// Unlimited proof: run until every goal is proved or refuted
        /// (interrupt with Ctrl-C).
        #[arg(long)]
        unlimited: bool,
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
    /// List axioms declared by a source file or project.
    Axioms { path: PathBuf },
    /// Audit strategy usage against each module's declared profile.
    Profiles { path: PathBuf },
    /// List `@diverges` functions (may not terminate) in a project.
    Diverges { path: PathBuf },
    /// Audit postconditions written on `IO[...]`-returning functions.
    IoContracts { path: PathBuf },
}

fn audit_axioms(path: &str, text: &str) -> Result<usize> {
    let mut sources = subl_ir::Sources::default();
    let file = sources.add(path, text);
    let lexed = subl_frontend::lexer::lex(file, text);
    let parsed = subl_frontend::parser::parse(file, lexed.tokens, lexed.diags);
    for (index, _axiom) in parsed.ast.axioms.iter().enumerate() {
        println!("{path}:axiom#{}", index + 1);
    }
    Ok(parsed.ast.axioms.len())
}

fn strategy_uses(stmts: &[subl_frontend::parser::StmtAst], out: &mut Vec<(String, Span)>) {
    use subl_frontend::parser::StmtAst;
    for stmt in stmts {
        match stmt {
            StmtAst::Strategy { name, span, .. } => out.push((name.clone(), *span)),
            StmtAst::Fun(fun) => expr_uses(&fun.body, out),
            StmtAst::Expr(expr) => expr_uses(expr, out),
            StmtAst::Var(var) => expr_uses(&var.value, out),
            StmtAst::IfProof {
                then_block,
                else_block,
                ..
            } => {
                strategy_uses(then_block, out);
                if let Some(else_block) = else_block {
                    strategy_uses(else_block, out);
                }
            }
            StmtAst::WhenProof { arms, .. } => {
                for arm in arms {
                    strategy_uses(&arm.body, out);
                }
            }
            StmtAst::Obtain { body, .. } => strategy_uses(body, out),
            StmtAst::Axiom { .. }
            | StmtAst::Prove { .. }
            | StmtAst::Assert { .. }
            | StmtAst::Witness { .. } => {}
        }
    }
}

fn expr_uses(expr: &subl_frontend::parser::ExprAst, out: &mut Vec<(String, Span)>) {
    use subl_frontend::parser::ExprKindAst;
    match &expr.kind {
        ExprKindAst::Block(stmts) => strategy_uses(stmts, out),
        ExprKindAst::If {
            cond,
            then_branch,
            else_branch,
        } => {
            expr_uses(cond, out);
            expr_uses(then_branch, out);
            if let Some(else_branch) = else_branch {
                expr_uses(else_branch, out);
            }
        }
        ExprKindAst::BinOp { lhs, rhs, .. } => {
            expr_uses(lhs, out);
            expr_uses(rhs, out);
        }
        ExprKindAst::Unary { value, .. } => expr_uses(value, out),
        ExprKindAst::Tuple(items) => {
            for item in items {
                expr_uses(item, out);
            }
        }
        ExprKindAst::Range { start, end } => {
            expr_uses(start, out);
            expr_uses(end, out);
        }
        ExprKindAst::Is { value, .. } => expr_uses(value, out),
        ExprKindAst::Call { args, .. } => {
            for arg in args {
                expr_uses(arg, out);
            }
        }
        ExprKindAst::Index { receiver, index } => {
            expr_uses(receiver, out);
            expr_uses(index, out);
        }
        ExprKindAst::When { scrutinee, arms } => {
            expr_uses(scrutinee, out);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    expr_uses(guard, out);
                }
                expr_uses(&arm.body, out);
            }
        }
        ExprKindAst::Field { receiver, .. } => expr_uses(receiver, out),
        ExprKindAst::MethodCall { receiver, args, .. } => {
            expr_uses(receiver, out);
            for arg in args {
                expr_uses(arg, out);
            }
        }
        ExprKindAst::Lambda { body, .. } => expr_uses(body, out),
        ExprKindAst::With { receiver, body, .. } => {
            expr_uses(receiver, out);
            expr_uses(body, out);
        }
        ExprKindAst::Do(inner) => expr_uses(inner, out),
        _ => {}
    }
}

fn in_kernel_module(module: &str, kernel_modules: &[String]) -> bool {
    subl_frontend::project::module_has_kernel_profile(module, kernel_modules)
}

fn line_col(text: &str, offset: u32) -> (usize, usize) {
    let upto = text.get(..offset as usize).unwrap_or(text);
    let line = upto.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let col = upto
        .rfind('\n')
        .map(|index| upto.len() - index)
        .unwrap_or(upto.len() + 1);
    (line, col)
}

fn audit_profiles(root: &std::path::Path) -> Result<usize> {
    let project = subl_frontend::project::load_project(root)?;
    let mut modules: std::collections::BTreeMap<String, bool> = std::collections::BTreeMap::new();
    let mut violations = 0usize;
    for file in &project.files {
        let kernel = in_kernel_module(&file.module, &project.kernel_modules);
        modules
            .entry(file.module.clone())
            .and_modify(|entry| *entry |= kernel)
            .or_insert(kernel);

        let mut sources = subl_ir::Sources::default();
        let id = sources.add(&file.relative, &file.text);
        let lexed = subl_frontend::lexer::lex(id, &file.text);
        let parsed = subl_frontend::parser::parse(id, lexed.tokens, lexed.diags);
        let mut uses = Vec::new();
        for fun in &parsed.ast.funs {
            expr_uses(&fun.body, &mut uses);
        }
        for (name, span) in uses {
            if kernel && !subl_frontend::strategy::allowed_in_profile(&name, true) {
                let (line, col) = line_col(&file.text, span.start);
                println!(
                    "{}:{line}:{col}: out-of-profile `#{name}` in kernel module `{}`",
                    file.relative,
                    if file.module.is_empty() {
                        "<root>"
                    } else {
                        &file.module
                    }
                );
                violations += 1;
            }
        }
    }

    for (module, kernel) in &modules {
        println!(
            "profile {:7} {}",
            if *kernel { "kernel" } else { "default" },
            if module.is_empty() { "<root>" } else { module }
        );
    }
    println!("profile-violations: {violations}");
    Ok(violations)
}

fn audit_diverges(path: &str, text: &str) -> Result<usize> {
    let mut sources = subl_ir::Sources::default();
    let file = sources.add(path, text);
    let lexed = subl_frontend::lexer::lex(file, text);
    let parsed = subl_frontend::parser::parse(file, lexed.tokens, lexed.diags);
    let diverging: Vec<&subl_frontend::parser::FunAst> = parsed
        .ast
        .funs
        .iter()
        .filter(|fun| fun.is_diverges)
        .collect();
    for fun in &diverging {
        println!("{path}:diverges#{}", fun.name);
    }
    Ok(diverging.len())
}

fn audit_io_contracts(path: &str, text: &str) -> Result<usize> {
    let mut sources = subl_ir::Sources::default();
    let file = sources.add(path, text);
    let lexed = subl_frontend::lexer::lex(file, text);
    let parsed = subl_frontend::parser::parse(file, lexed.tokens, lexed.diags);
    let mut total = 0usize;
    for fun in &parsed.ast.funs {
        if fun.post.is_none() {
            continue;
        }
        // Only functions whose declared return type is `IO[...]`.
        let is_io = matches!(&fun.ret.kind, subl_frontend::parser::TypeKindAst::Io(_));
        if is_io {
            println!("{path}:io-post#{}", fun.name);
            total += 1;
        }
    }
    Ok(total)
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
        Command::Check {
            paths,
            budget_ms,
            steps,
            progress,
            progress_bar,
            fast,
            unlimited,
        } => {
            let progress = progress || progress_bar;
            subl_frontend::config::set_progress(progress);
            subl_frontend::config::set_progress_bar(progress_bar);
            subl_frontend::config::set_mode(fast, unlimited);
            if budget_ms.is_some() || steps.is_some() {
                subl_frontend::config::set_budget_cli(budget_ms, steps);
            }
            if progress {
                subl_frontend::config::event(
                    "start",
                    format!(
                        "budget={}ms steps={}",
                        subl_frontend::config::budget_ms(),
                        subl_frontend::config::budget_steps()
                    ),
                );
            }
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
            if progress_bar {
                // Leave the in-place bar on its own line.
                eprintln!();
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
        Command::Axioms { path } => {
            let mut total = 0usize;
            if path.is_dir() {
                let project = subl_frontend::project::load_project(&path)?;
                for file in &project.files {
                    total += audit_axioms(&file.relative, &file.text)?;
                }
            } else {
                let text = std::fs::read_to_string(&path)
                    .with_context(|| format!("读取 {} 失败", path.display()))?;
                total += audit_axioms(&path.to_string_lossy(), &text)?;
            }
            println!("axioms: {total}");
            Ok(0)
        }
        Command::Profiles { path } => {
            let violations = audit_profiles(&path)?;
            Ok(if violations == 0 { 0 } else { 1 })
        }
        Command::Diverges { path } => {
            let mut total = 0usize;
            if path.is_dir() {
                let project = subl_frontend::project::load_project(&path)?;
                for file in &project.files {
                    total += audit_diverges(&file.relative, &file.text)?;
                }
            } else {
                let text = std::fs::read_to_string(&path)
                    .with_context(|| format!("读取 {} 失败", path.display()))?;
                total += audit_diverges(&path.to_string_lossy(), &text)?;
            }
            println!("diverges: {total}");
            Ok(0)
        }
        Command::IoContracts { path } => {
            let mut total = 0usize;
            if path.is_dir() {
                let project = subl_frontend::project::load_project(&path)?;
                for file in &project.files {
                    total += audit_io_contracts(&file.relative, &file.text)?;
                }
            } else {
                let text = std::fs::read_to_string(&path)
                    .with_context(|| format!("读取 {} 失败", path.display()))?;
                total += audit_io_contracts(&path.to_string_lossy(), &text)?;
            }
            println!("io-postconditions: {total}");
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

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use subl_ir::Severity;

fn main() {
    let cases_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance/cases");

    let mut cases: Vec<PathBuf> = fs::read_dir(&cases_dir)
        .expect("read conformance dir")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    cases.sort();

    let mut failures = 0usize;
    for case in cases {
        let name = case
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "<unknown>".to_string());
        let ir = if case.join(".settings").exists() {
            subl_frontend::compile_project(&case)
        } else {
            let entry = if case.join("main.subl").exists() {
                case.join("main.subl")
            } else {
                case.join("main.subs")
            };
            subl_frontend::compile_file(&entry)
        };
        let ir = match ir {
            Ok(ir) => ir,
            Err(error) => {
                println!("{name}: compilation failed: {error:#}");
                failures += 1;
                continue;
            }
        };

        let expected_codes = read_lines(&case.join("expect/diagnostics.txt"));
        let actual_codes: Vec<String> = ir
            .diags
            .iter()
            .filter(|diag| matches!(diag.severity, Severity::Error))
            .map(|diag| diag.code.clone())
            .collect();
        if actual_codes != expected_codes {
            println!(
                "{name}: diagnostics mismatch\n  expected: {expected_codes:?}\n  actual:   {actual_codes:?}"
            );
            failures += 1;
            continue;
        }
        if !expected_codes.is_empty() {
            continue;
        }

        let out_dir = case.join("out");
        let _ = fs::remove_dir_all(&out_dir);
        if let Err(error) = subl_backend_js::emit(&ir, &out_dir) {
            println!("{name}: backend failed: {error:#}");
            failures += 1;
            continue;
        }

        let mut command = Command::new("node");
        command
            .arg(out_dir.join("main.mjs"))
            .current_dir(&out_dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let stdin_path = case.join("stdin.txt");
        let output = if stdin_path.exists() {
            command.stdin(Stdio::piped());
            let mut child = match command.spawn() {
                Ok(child) => child,
                Err(error) => {
                    println!("{name}: failed to spawn node: {error}");
                    failures += 1;
                    continue;
                }
            };
            let input = fs::read(&stdin_path).unwrap();
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(&input);
            }
            wait_with_timeout(child)
        } else {
            wait_with_timeout(command.spawn().unwrap())
        };
        let Some((status_success, stdout, stderr)) = output else {
            println!("{name}: node timed out");
            failures += 1;
            continue;
        };
        if !status_success {
            println!("{name}: node failed: {stderr}");
            failures += 1;
            continue;
        }

        let expected_stdout =
            fs::read_to_string(case.join("expect/stdout.txt")).unwrap_or_default();
        let actual_stdout = String::from_utf8_lossy(&stdout);
        if actual_stdout.trim_end() != expected_stdout.trim_end() {
            println!(
                "{name}: stdout mismatch\n  expected: {:?}\n  actual:   {:?}",
                expected_stdout.trim_end(),
                actual_stdout.trim_end()
            );
            failures += 1;
        }
    }

    println!("\n{failures} failing case(s)");
    if failures > 0 {
        std::process::exit(1);
    }
}

fn wait_with_timeout(mut child: std::process::Child) -> Option<(bool, Vec<u8>, String)> {
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(_) => return None,
        }
        if start.elapsed() > Duration::from_secs(15) {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut stdout = Vec::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_end(&mut stdout);
    }
    let mut stderr = String::new();
    if let Some(mut err) = child.stderr.take() {
        let _ = err.read_to_string(&mut stderr);
    }
    Some((status.success(), stdout, stderr))
}

fn read_lines(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|line| line.trim().to_string())
        .filter(|line| !line.is_empty())
        .collect()
}

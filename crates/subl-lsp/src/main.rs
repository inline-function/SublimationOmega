//! Binary entry point of the Sublimation Omega language server.
//!
//! Speaks LSP over stdio: reads framed JSON-RPC from stdin, writes responses
//! and notifications to stdout, and logs to stderr (which editors show in
//! their output panel). Exit status follows the LSP lifecycle: `0` after a
//! clean `shutdown` + `exit`, `1` for a protocol error or `exit` without a
//! preceding `shutdown`.

use std::io::{self, BufReader};

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let reader = BufReader::new(stdin.lock());
    let mut server = subl_lsp::Server::new(reader, stdout.lock());
    match server.run() {
        Ok(()) => std::process::exit(server.exit_code()),
        Err(error) => {
            eprintln!("subl-lsp: {error}");
            std::process::exit(1);
        }
    }
}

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

//! Binary entry point for `photon-painter-cli`.

fn main() {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    let mut stderr = std::io::stderr();
    let code = photon_painter_cli::run(std::env::args_os(), stdin.lock(), &mut stdout, &mut stderr);
    std::process::exit(code);
}

//! `egui` + `glow` (OpenGL) desktop shell entry point (`photon-cz-egui-glow`).

use std::path::PathBuf;
use std::time::Instant;

use clap::Parser;

#[derive(Parser)]
#[command(name = "photon-cz-egui-glow", about = "egui + glow image viewer shell for photon-cz")]
struct Args {
    /// Optional image file path to open on startup
    file: Option<PathBuf>,
    /// Loopback TCP port for live CLI/RPC control (`0` picks an ephemeral port)
    #[arg(long, default_value_t = 7880)]
    control_port: u16,
    /// Print startup/display JSON benchmark metrics and exit after rendering the first image frame
    #[arg(long)]
    bench_exit: bool,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let start = Instant::now();
    let args = Args::parse();
    let port = if args.bench_exit { 0 } else { args.control_port };
    let options = eframe::NativeOptions { renderer: eframe::Renderer::Glow, ..Default::default() };
    photon_cz_ui_egui::run_with_options("egui+glow", options, port, args.file, start, args.bench_exit)?;
    Ok(())
}

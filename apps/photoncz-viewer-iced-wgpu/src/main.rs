//! `iced` + `wgpu` desktop shell entry point (`PhotonCZ Viewer (iced+wgpu)`).

use std::path::PathBuf;
use std::time::Instant;

use clap::Parser;

#[derive(Parser)]
#[command(name = "photoncz-viewer-iced-wgpu", about = "PhotonCZ Viewer (iced+wgpu)")]
struct Args {
    /// Optional image file path to open on startup
    file: Option<PathBuf>,
    /// Loopback TCP port for live CLI/RPC control (`0` picks an ephemeral port)
    #[arg(long, default_value_t = 7878)]
    control_port: u16,
    /// Print startup/display JSON benchmark metrics and exit after rendering the first image frame
    #[arg(long)]
    bench_exit: bool,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let start = Instant::now();
    let args = Args::parse();
    let port = if args.bench_exit { 0 } else { args.control_port };
    photon_cz_ui_iced::run_gui(port, args.file, start, args.bench_exit)?;
    Ok(())
}

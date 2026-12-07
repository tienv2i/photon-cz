//! `iced` + `wgpu` desktop shell entry point for `PhotonCZ Painter`.

use std::path::PathBuf;
use std::time::Instant;

use clap::Parser;

#[derive(Parser)]
#[command(name = "photoncz-painter", about = "PhotonCZ Painter (iced+wgpu)")]
struct Args {
    /// Optional image or project path to open on startup
    file: Option<PathBuf>,
    /// Loopback TCP port for live CLI/RPC control (`0` picks an ephemeral port)
    #[arg(long, default_value_t = 7879)]
    control_port: u16,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let start = Instant::now();
    let args = Args::parse();
    photon_cz_ui_iced_painter::run_gui(args.control_port, args.file, start)?;
    Ok(())
}

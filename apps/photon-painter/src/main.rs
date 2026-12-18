//! `iced` + `wgpu` desktop shell entry point for `Photon Painter`.

use std::path::PathBuf;
use std::time::Instant;

use clap::Parser;

#[derive(Parser)]
#[command(name = "photon-painter", version, about = "Photon Painter (iced+wgpu)")]
struct Args {
    /// Optional image or project paths to open on startup
    files: Vec<PathBuf>,
    /// Launch a separate independent window instead of adding tabs to a running instance
    #[arg(long)]
    new_window: bool,
    /// Loopback TCP port for live CLI/RPC control (`0` picks an ephemeral port; defaults to 7879, or 0 with `--new-window`)
    #[arg(long)]
    control_port: Option<u16>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let start = Instant::now();
    let args = Args::parse();
    photon_painter_ui_iced_painter::run_gui_with_options(args.control_port, args.files, args.new_window, start)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multiple_files_and_new_window_flag() -> Result<(), clap::Error> {
        let a = Args::try_parse_from(["photon-painter"])?;
        assert!(a.files.is_empty());
        assert!(!a.new_window);
        assert_eq!(a.control_port, None);

        let b = Args::try_parse_from(["photon-painter", "one.png", "two.psd", "--new-window", "--control-port", "0"])?;
        assert_eq!(b.files, vec![PathBuf::from("one.png"), PathBuf::from("two.psd")]);
        assert!(b.new_window);
        assert_eq!(b.control_port, Some(0));

        let ver = Args::try_parse_from(["photon-painter", "--version"]);
        assert!(matches!(ver, Err(ref e) if e.kind() == clap::error::ErrorKind::DisplayVersion));
        Ok(())
    }
}

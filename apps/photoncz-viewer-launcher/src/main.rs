//! Lightweight zero-GUI launcher for `PhotonCZ Viewer` (`photoncz-viewer-launcher`).
//!
//! Reads persisted settings from `settings.json` (default: `egui-glow`) and launches
//! either `photoncz-viewer-egui-glow` or `photoncz-viewer-iced-wgpu`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use photon_cz_engine_ui::{AppSettings, ViewerBackend};

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let (override_backend, forward_args) = match parse_launcher_args(&args) {
        Ok(parsed) => parsed,
        Err(msg) => {
            eprintln!("photoncz-viewer-launcher: {msg}");
            return ExitCode::from(2);
        }
    };

    let backend = override_backend.unwrap_or_else(|| AppSettings::load_default().viewer_backend);
    let bin_name = backend.viewer_executable();
    let target_exe = resolve_backend_exe(bin_name);

    let mut cmd = Command::new(&target_exe);
    cmd.args(&forward_args);

    exec_or_wait(cmd, &target_exe, bin_name)
}

fn parse_launcher_args(args: &[OsString]) -> Result<(Option<ViewerBackend>, Vec<OsString>), String> {
    let mut override_backend = None;
    let mut forwarded = Vec::with_capacity(args.len());
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let s = arg.to_string_lossy();
        if s == "--backend" {
            let Some(val) = iter.next() else {
                return Err("missing value after `--backend` (expected: egui-glow or iced-wgpu)".to_string());
            };
            let raw = val.to_string_lossy();
            let parsed = ViewerBackend::from_id(&raw)
                .ok_or_else(|| format!("unknown backend `{raw}` (expected: egui-glow or iced-wgpu)"))?;
            override_backend = Some(parsed);
        } else if let Some(raw) = s.strip_prefix("--backend=") {
            let parsed = ViewerBackend::from_id(raw)
                .ok_or_else(|| format!("unknown backend `{raw}` (expected: egui-glow or iced-wgpu)"))?;
            override_backend = Some(parsed);
        } else {
            forwarded.push(arg.clone());
        }
    }
    Ok((override_backend, forwarded))
}

fn resolve_backend_exe(bin_name: &str) -> PathBuf {
    let file_name = if cfg!(windows) { format!("{bin_name}.exe") } else { bin_name.to_string() };
    if let Ok(exe) = std::env::current_exe() {
        if let Some(found) = find_sibling(&exe, &file_name) {
            return found;
        }
        if let Ok(canon) = std::fs::canonicalize(&exe)
            && let Some(found) = find_sibling(&canon, &file_name)
        {
            return found;
        }
    }
    PathBuf::from(file_name)
}

fn find_sibling(exe_path: &Path, file_name: &str) -> Option<PathBuf> {
    let candidate = exe_path.parent()?.join(file_name);
    candidate.is_file().then_some(candidate)
}

#[cfg(unix)]
fn exec_or_wait(mut cmd: Command, target_exe: &Path, bin_name: &str) -> ExitCode {
    use std::os::unix::process::CommandExt;
    let err = cmd.exec();
    eprintln!("photoncz-viewer-launcher: failed to launch `{}` ({bin_name}): {err}", target_exe.display());
    ExitCode::FAILURE
}

#[cfg(not(unix))]
fn exec_or_wait(mut cmd: Command, target_exe: &Path, bin_name: &str) -> ExitCode {
    match cmd.status() {
        Ok(status) => {
            let code = status.code().unwrap_or(1).clamp(0, 255) as u8;
            ExitCode::from(code)
        }
        Err(err) => {
            eprintln!("photoncz-viewer-launcher: failed to launch `{}` ({bin_name}): {err}", target_exe.display());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use photon_cz_engine_ui::{AppSettings, ViewerBackend};

    use super::{parse_launcher_args, resolve_backend_exe};

    #[test]
    fn launcher_forwards_args_and_honors_backend_flag() -> Result<(), String> {
        let args = vec![
            OsString::from("--backend"),
            OsString::from("iced-wgpu"),
            OsString::from("/tmp/photo.png"),
            OsString::from("--bench-exit"),
        ];
        let (backend, forwarded) = parse_launcher_args(&args)?;
        assert_eq!(backend, Some(ViewerBackend::IcedWgpu));
        assert_eq!(forwarded, vec![OsString::from("/tmp/photo.png"), OsString::from("--bench-exit")]);
        Ok(())
    }

    #[test]
    fn launcher_picks_backend_from_saved_settings() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("photoncz_launcher_test_{}", std::process::id()));
        let cfg_path = dir.join("settings.json");

        assert_eq!(AppSettings::default().viewer_backend.viewer_executable(), "photoncz-viewer-egui-glow");

        let iced = AppSettings { viewer_backend: ViewerBackend::IcedWgpu, ..AppSettings::default() };
        iced.save_to(&cfg_path)?;
        assert_eq!(AppSettings::load_from(&cfg_path).viewer_backend.viewer_executable(), "photoncz-viewer-iced-wgpu");

        assert!(resolve_backend_exe("photoncz-viewer-egui-glow").ends_with("photoncz-viewer-egui-glow"));
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}

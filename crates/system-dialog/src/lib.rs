//! Shared OS / Desktop Portal System Dialog Manager (`L5`, toolkit-agnostic across `iced` & `egui`).
//!
//! Centralizes native file open/save/folder/confirm requests, unified file-extension filter specs,
//! single-active-dialog lifecycle tracking (preventing duplicate native popups), and non-blocking
//! async portal calls (`rfd::AsyncFileDialog`) so shell menus dismiss cleanly before native UI appears.

use std::path::PathBuf;

pub mod clipboard;
pub use clipboard::{ClipboardRgbaImage, SystemClipboard, sanitize_straight_rgba8};

/// Extension filter entry passed to the native OS / portal file chooser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFilterSpec {
    pub name: &'static str,
    pub extensions: &'static [&'static str],
}

/// Kind of active native system dialog tracked by [`SystemDialogManager`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemDialogKind {
    OpenFile,
    SaveFile,
    PickFolder,
}

/// Metadata for an in-flight native system modal dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveSystemDialog {
    pub id: u64,
    pub kind: SystemDialogKind,
}

/// Outcome returned when a native system file/folder dialog closes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemDialogResult {
    pub id: u64,
    pub kind: SystemDialogKind,
    pub path: Option<PathBuf>,
}

/// Parameters describing an Open / Save / Folder native dialog request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemDialogSpec {
    pub title: Option<String>,
    pub default_file_name: Option<String>,
    pub initial_directory: Option<PathBuf>,
    pub filters: Vec<FileFilterSpec>,
}

const VIEWER_IMAGE_EXTS: &[&str] =
    &["png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff", "avif", "heic", "heif", "hif", "icns", "ico"];
const PAINTER_OPEN_EXTS: &[&str] =
    &["ora", "psd", "svg", "png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "gif", "avif", "heic", "icns", "ico"];

impl SystemDialogSpec {
    /// Standard image-viewer Open dialog filter preset.
    pub fn viewer_open() -> Self {
        Self {
            title: None,
            default_file_name: None,
            initial_directory: None,
            filters: vec![FileFilterSpec { name: "Images", extensions: VIEWER_IMAGE_EXTS }],
        }
    }

    /// Standard Painter Open dialog preset supporting `.ora`, `.psd`, `.svg` + raster images.
    pub fn painter_open() -> Self {
        Self {
            title: None,
            default_file_name: None,
            initial_directory: None,
            filters: vec![FileFilterSpec { name: "Painter & Images", extensions: PAINTER_OPEN_EXTS }],
        }
    }

    /// Standard Painter Export / Save As preset supporting `.ora`, `.psd`, `.svg`, `.pdf`, PNG, JPEG, WebP, TIFF/BMP.
    pub fn painter_export() -> Self {
        Self {
            title: None,
            default_file_name: Some("artwork.ora".to_string()),
            initial_directory: None,
            filters: vec![
                FileFilterSpec { name: "OpenRaster Multi-Layer (.ora)", extensions: &["ora"] },
                FileFilterSpec { name: "Adobe Photoshop (.psd)", extensions: &["psd"] },
                FileFilterSpec { name: "Scalable Vector Graphics (.svg)", extensions: &["svg"] },
                FileFilterSpec { name: "PDF Document (.pdf)", extensions: &["pdf"] },
                FileFilterSpec { name: "PNG Image (.png)", extensions: &["png"] },
                FileFilterSpec { name: "JPEG Image (.jpg)", extensions: &["jpg", "jpeg"] },
                FileFilterSpec { name: "WebP Image (.webp)", extensions: &["webp"] },
                FileFilterSpec { name: "TIFF / BMP", extensions: &["tiff", "tif", "bmp"] },
            ],
        }
    }

    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    #[must_use]
    pub fn with_file_name(mut self, file_name: impl Into<String>) -> Self {
        self.default_file_name = Some(file_name.into());
        self
    }

    #[must_use]
    pub fn with_directory(mut self, dir: PathBuf) -> Self {
        self.initial_directory = Some(dir);
        self
    }
}

/// Tracks active native OS dialogs cleanly so shells close transient menus, lock background UI,
/// and never open overlapping native file pickers.
#[derive(Clone, Debug, Default)]
pub struct SystemDialogManager {
    next_id: u64,
    active: Option<ActiveSystemDialog>,
}

impl SystemDialogManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` while a native OS dialog is currently open.
    pub fn is_open(&self) -> bool {
        self.active.is_some()
    }

    pub fn active(&self) -> Option<&ActiveSystemDialog> {
        self.active.as_ref()
    }

    /// Attempts to begin a native OS dialog session; returns `None` if one is already open.
    pub fn begin(&mut self, kind: SystemDialogKind) -> Option<u64> {
        if self.active.is_some() {
            return None;
        }
        self.next_id = self.next_id.saturating_add(1).max(1);
        let id = self.next_id;
        self.active = Some(ActiveSystemDialog { id, kind });
        Some(id)
    }

    /// Completes an active dialog by token `id`, returning `true` if it matched the active dialog.
    pub fn complete(&mut self, id: u64) -> bool {
        if self.active.as_ref().is_some_and(|a| a.id == id) {
            self.active = None;
            true
        } else {
            false
        }
    }

    /// Force-clears active state (e.g. if an async task is dropped on shutdown).
    pub fn cancel_active(&mut self) {
        self.active = None;
    }
}

fn configure_async_dialog(spec: &SystemDialogSpec) -> rfd::AsyncFileDialog {
    let mut dlg = rfd::AsyncFileDialog::new();
    if let Some(title) = spec.title.as_deref() {
        dlg = dlg.set_title(title);
    }
    if let Some(name) = spec.default_file_name.as_deref() {
        dlg = dlg.set_file_name(name);
    }
    if let Some(dir) = spec.initial_directory.as_deref() {
        dlg = dlg.set_directory(dir);
    }
    for f in &spec.filters {
        dlg = dlg.add_filter(f.name, f.extensions);
    }
    dlg
}

fn configure_sync_dialog(spec: &SystemDialogSpec) -> rfd::FileDialog {
    let mut dlg = rfd::FileDialog::new();
    if let Some(title) = spec.title.as_deref() {
        dlg = dlg.set_title(title);
    }
    if let Some(name) = spec.default_file_name.as_deref() {
        dlg = dlg.set_file_name(name);
    }
    if let Some(dir) = spec.initial_directory.as_deref() {
        dlg = dlg.set_directory(dir);
    }
    for f in &spec.filters {
        dlg = dlg.add_filter(f.name, f.extensions);
    }
    dlg
}

/// Runs a non-blocking async OS file open dialog (`rfd::AsyncFileDialog`).
pub async fn run_open_file_async(id: u64, spec: SystemDialogSpec) -> SystemDialogResult {
    let handle = configure_async_dialog(&spec).pick_file().await;
    SystemDialogResult { id, kind: SystemDialogKind::OpenFile, path: handle.map(|h| h.path().to_path_buf()) }
}

/// Runs a non-blocking async OS file save dialog (`rfd::AsyncFileDialog`).
pub async fn run_save_file_async(id: u64, spec: SystemDialogSpec) -> SystemDialogResult {
    let handle = configure_async_dialog(&spec).save_file().await;
    SystemDialogResult { id, kind: SystemDialogKind::SaveFile, path: handle.map(|h| h.path().to_path_buf()) }
}

/// Runs a non-blocking async OS folder chooser (`rfd::AsyncFileDialog`).
pub async fn run_pick_folder_async(id: u64, spec: SystemDialogSpec) -> SystemDialogResult {
    let handle = configure_async_dialog(&spec).pick_folder().await;
    SystemDialogResult { id, kind: SystemDialogKind::PickFolder, path: handle.map(|h| h.path().to_path_buf()) }
}

/// Synchronous file open dialog helper for immediate-mode shells (`ui-egui`).
pub fn pick_file_sync(spec: &SystemDialogSpec) -> Option<PathBuf> {
    configure_sync_dialog(spec).pick_file()
}

/// Synchronous file save dialog helper for immediate-mode shells (`ui-egui`).
pub fn save_file_sync(spec: &SystemDialogSpec) -> Option<PathBuf> {
    configure_sync_dialog(spec).save_file()
}

/// Runs a non-blocking OS screen color picker (XDG Desktop Portal `PickColor` on Linux with fallbacks).
pub async fn run_pick_screen_color_async() -> Option<[u8; 4]> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(pick_screen_color_sync());
    });
    // Poll briefly without blocking the async executor thread.
    loop {
        match rx.try_recv() {
            Ok(res) => return res,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => return None,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                std::thread::yield_now();
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
        }
    }
}

/// Synchronous OS screen color picker (sanctioned XDG Desktop Portal on Linux with desktop fallbacks).
pub fn pick_screen_color_sync() -> Option<[u8; 4]> {
    #[cfg(target_os = "linux")]
    {
        if let Some(rgba) = pick_color_via_xdg_portal() {
            return Some(rgba);
        }
        for (bin, args) in [
            ("hyprpicker", &["-a", "-n", "-f", "hex"][..]),
            ("kdialog", &["--getcolor"][..]),
            ("zenity", &["--color-selection"][..]),
        ] {
            if let Ok(out) = std::process::Command::new(bin).args(args).output()
                && out.status.success()
                && let Ok(text) = std::str::from_utf8(&out.stdout)
                && let Some(rgba) = parse_screen_color_output(text)
            {
                return Some(rgba);
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

#[cfg(target_os = "linux")]
fn pick_color_via_xdg_portal() -> Option<[u8; 4]> {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    let token = format!(
        "photoncz_{}",
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())
    );
    let mut monitor = Command::new("gdbus")
        .args(["monitor", "--session", "--dest", "org.freedesktop.portal.Desktop"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = monitor.stdout.take()?;
    let mut reader = BufReader::new(stdout);
    // Wait briefly until gdbus monitor prints its header so D-Bus signal matching is active before PickColor.
    let mut first_line = String::new();
    let _ = reader.read_line(&mut first_line);
    let call = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.freedesktop.portal.Desktop",
            "--object-path",
            "/org/freedesktop/portal/desktop",
            "--method",
            "org.freedesktop.portal.Screenshot.PickColor",
            "",
            &format!("{{'handle_token': <'{token}'>}}"),
        ])
        .output()
        .ok();
    if call.as_ref().is_none_or(|o| !o.status.success()) {
        let _ = monitor.kill();
        let _ = monitor.wait();
        return None;
    }
    let mut result = None;
    for line in reader.lines().map_while(Result::ok) {
        if line.contains(&token) && line.contains("Response") {
            result = parse_screen_color_output(&line);
            break;
        }
    }
    let _ = monitor.kill();
    let _ = monitor.wait();
    result
}

/// Parses OS screen color picker outputs: XDG Portal `(r, g, b)` floats, `#RRGGBB`, or `rgb(r,g,b)`.
pub fn parse_screen_color_output(raw: &str) -> Option<[u8; 4]> {
    let trimmed = raw.trim();
    // 1. XDG Portal D-Bus response containing `'color': <(r, g, b)>`.
    if let Some(idx) = trimmed.find("'color':") {
        let after = &trimmed[idx + 8..];
        if let (Some(open), Some(close)) = (after.find('('), after.find(')'))
            && close > open
        {
            let parts: Vec<f64> =
                after[open + 1..close].split(',').filter_map(|s| s.trim().parse::<f64>().ok()).collect();
            if parts.len() >= 3 {
                let to_u8 = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                return Some([to_u8(parts[0]), to_u8(parts[1]), to_u8(parts[2]), 255]);
            }
        }
    }
    // 2. Hex `#RRGGBB` or `RRGGBB`.
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        return Some([r, g, b, 255]);
    }
    // 3. CSS `rgb(r, g, b)` / `rgba(r, g, b, a)`.
    if let (Some(open), Some(close)) = (trimmed.find('('), trimmed.rfind(')'))
        && close > open
        && trimmed[..open].trim().to_ascii_lowercase().starts_with("rgb")
    {
        let parts: Vec<f32> =
            trimmed[open + 1..close].split(',').filter_map(|s| s.trim().parse::<f32>().ok()).collect();
        if parts.len() >= 3 {
            return Some([
                parts[0].clamp(0.0, 255.0).round() as u8,
                parts[1].clamp(0.0, 255.0).round() as u8,
                parts[2].clamp(0.0, 255.0).round() as u8,
                255,
            ]);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_dialog_manager_tracks_single_active_token_and_stale_completion() {
        let mut mgr = SystemDialogManager::new();
        assert!(!mgr.is_open());

        let t1 = mgr.begin(SystemDialogKind::OpenFile);
        assert_eq!(t1, Some(1));
        assert!(mgr.is_open());

        // Cannot open a second overlapping system dialog while one is active.
        assert_eq!(mgr.begin(SystemDialogKind::SaveFile), None);

        // Stale token completion is rejected.
        assert!(!mgr.complete(999));
        assert!(mgr.is_open());

        // Matching token closes cleanly and allows opening next dialog.
        assert!(mgr.complete(1));
        assert!(!mgr.is_open());
        let t2 = mgr.begin(SystemDialogKind::SaveFile);
        assert_eq!(t2, Some(2));
        mgr.cancel_active();
        assert!(!mgr.is_open());
    }

    #[test]
    fn parses_xdg_portal_hex_and_rgb_screen_color_outputs() {
        let portal = "/org/freedesktop/portal/desktop/request/1_2/photoncz_1: org.freedesktop.portal.Request.Response (uint32 0, {'color': <(0.5, 0.25, 1.0)>})";
        assert_eq!(parse_screen_color_output(portal), Some([128, 64, 255, 255]));
        assert_eq!(parse_screen_color_output("#3a7bd5\n"), Some([0x3a, 0x7b, 0xd5, 255]));
        assert_eq!(parse_screen_color_output("rgb(10, 200, 80)"), Some([10, 200, 80, 255]));
        assert_eq!(parse_screen_color_output("cancelled"), None);
    }

    #[test]
    fn preset_specs_expose_expected_extensions_and_defaults() {
        let v = SystemDialogSpec::viewer_open();
        assert!(v.filters[0].extensions.contains(&"avif"));
        assert!(v.filters[0].extensions.contains(&"heic"));

        let po = SystemDialogSpec::painter_open();
        assert!(po.filters[0].extensions.contains(&"ora"));
        assert!(po.filters[0].extensions.contains(&"psd"));
        assert!(po.filters[0].extensions.contains(&"svg"));

        let pe = SystemDialogSpec::painter_export();
        assert_eq!(pe.default_file_name.as_deref(), Some("artwork.ora"));
        assert!(pe.filters.iter().any(|f| f.extensions.contains(&"psd")));
        assert!(pe.filters.iter().any(|f| f.extensions.contains(&"svg")));
        assert!(pe.filters.iter().any(|f| f.extensions.contains(&"pdf")));
        assert_eq!(pe.filters.len(), 8);
    }
}

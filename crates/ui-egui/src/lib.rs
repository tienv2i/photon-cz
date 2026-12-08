//! Shared `egui` component kit, tiled LOD canvas pool, theme wrapper, and viewer shell (`L5`).
//!
//! Used by `photoncz-viewer-egui-glow` (and `photon-cz-egui-*` comparison shells).

pub mod components;
pub mod kit;
mod pill;
pub mod snapshot;
pub mod theme;
pub mod tiled_pool;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{ColorImage, TextureOptions, ViewportCommand};
use photon_cz_automation::{LiveControlServer, SharedSession};
use photon_cz_codecs::ThumbnailCoordinator;
use photon_cz_engine::{
    AppSettings, CommandInvocation, CommandSource, LoadStatus, Session, StartupWindowFit, UiThemeMode, ViewerBackend,
    ViewerState, compute_startup_window_size, decode_png_rgba8, enable_async_decode, resolve_startup_path,
};
use photon_cz_ui_kit::{
    FontScaleWatcher, ShortcutAction, ShortcutKey, ShortcutModifiers, WindowChromeConfig, build_canvas_context_menu,
    detect_window_chrome_config, effective_ui_scale_multiplier, resolve_viewer_shortcut,
    spawn_wayland_font_scale_watcher,
};
use serde_json::json;

use crate::snapshot::{UiMessage, UiSnapshot};
use crate::theme::{ThemeTokens, install_noto_sans_only};
use crate::tiled_pool::TiledViewportPool;

/// Shared `eframe` runner configured with system decorations, custom theme tokens,
/// embedded Noto Sans only, tiled LOD canvas, and live RPC sync.
pub fn run_with_options(
    backend_tag: &'static str,
    mut options: eframe::NativeOptions,
    control_port: u16,
    initial_file: Option<PathBuf>,
    start_time: Instant,
    bench_exit: bool,
) -> eframe::Result {
    let chrome = detect_window_chrome_config();
    let initial_file = initial_file.map(|p| resolve_startup_path(&p));
    let has_initial_file = initial_file.is_some();
    let settings = AppSettings::load_default();
    let init_size = match settings.startup_fit {
        StartupWindowFit::AutoFit => {
            compute_startup_window_size(initial_file.as_deref(), [720.0, 480.0], [1400.0, 920.0])
        }
        StartupWindowFit::FixedSize => [1080.0, 720.0],
        StartupWindowFit::Maximized => [1280.0, 800.0],
    };

    // Start async image decode immediately so decoding runs concurrently with GL/window setup.
    let wake_ctx: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));
    let wake_slot = Arc::clone(&wake_ctx);
    let wake_fn: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        if let Ok(guard) = wake_slot.lock()
            && let Some(ctx) = &*guard
        {
            ctx.request_repaint();
        }
    });
    let thumb_coord = ThumbnailCoordinator::new(Arc::clone(&wake_fn));
    let session = Arc::new(Mutex::new(Session::viewer_desktop(ViewerBackend::EguiGlow)));
    enable_async_decode(&session, wake_fn);
    if let Some(path) = initial_file
        && let Ok(mut guard) = session.lock()
    {
        let _ =
            guard.execute_from(CommandSource::Cli, CommandInvocation::new("viewer.openFile", json!({ "path": path })));
    }

    options.system_font_fallback = false;
    let decoded_icon = decode_png_rgba8(include_bytes!("../../../assets/icons/photoncz-viewer.png"));
    let mut viewport = options
        .viewport
        .with_app_id("photoncz-viewer-launcher")
        .with_inner_size(init_size)
        .with_min_inner_size([720.0, 480.0])
        .with_decorations(!chrome.custom_titlebar)
        .with_title(format!("PhotonCZ Viewer ({backend_tag})"));
    if let Some((width, height, ref rgba)) = decoded_icon {
        viewport = viewport.with_icon(Arc::new(egui::IconData { rgba: rgba.clone(), width, height }));
    }
    options.viewport = viewport;

    eframe::run_native(
        &format!("PhotonCZ Viewer ({backend_tag})"),
        options,
        Box::new(move |cc| {
            install_noto_sans_only(&cc.egui_ctx);
            let initial_scale = effective_ui_scale_multiplier();
            let system_scale_slot = Arc::new(Mutex::new(initial_scale));
            let watcher_scale = Arc::clone(&system_scale_slot);
            let scale_ctx = cc.egui_ctx.clone();
            let font_scale_watcher = spawn_wayland_font_scale_watcher(move |scale| {
                if let Ok(mut guard) = watcher_scale.lock() {
                    *guard = scale;
                }
                scale_ctx.request_repaint();
            });
            let app_icon_tex = decoded_icon.as_ref().map(|(w, h, rgba)| {
                let img = ColorImage::from_rgba_unmultiplied([*w as usize, *h as usize], rgba);
                cc.egui_ctx.load_texture("photon_app_icon", img, TextureOptions::LINEAR)
            });
            if let Ok(mut slot) = wake_ctx.lock() {
                *slot = Some(cc.egui_ctx.clone());
            }
            cc.egui_ctx.request_repaint();
            let app = EguiViewerApp::new(
                cc.egui_ctx.clone(),
                session,
                thumb_coord,
                backend_tag,
                control_port,
                has_initial_file,
                start_time,
                bench_exit,
                font_scale_watcher,
                system_scale_slot,
                chrome,
                app_icon_tex,
            );
            Ok(Box::new(app))
        }),
    )
}

struct EguiViewerApp {
    backend_tag: &'static str,
    session: SharedSession,
    snapshot: UiSnapshot,
    snapshot_revision: u64,
    last_title: String,
    _control_server: Option<LiveControlServer>,
    _font_scale_watcher: Option<FontScaleWatcher>,
    system_scale: Arc<Mutex<f32>>,
    applied_scale: f32,
    chrome: WindowChromeConfig,
    app_icon_tex: Option<egui::TextureHandle>,
    tiled_pool: TiledViewportPool,
    thumb_coord: ThumbnailCoordinator,
    filmstrip_textures: BTreeMap<PathBuf, (u64, egui::TextureHandle)>,
    last_thumb_epoch: u64,
    context_menu: Option<[f32; 2]>,
    has_initial_file: bool,
    last_open_request_seq: u64,
    last_fullscreen: bool,
    last_slideshow_tick: Instant,
    start_time: Instant,
    ready_ms: Option<f64>,
    decode_ms: Option<f64>,
    bench_exit: bool,
    bench_reported: bool,
    frame_count: u32,
    applied_theme: Option<UiThemeMode>,
    applied_appearance: Option<photon_cz_engine::UiAppearance>,
}

impl EguiViewerApp {
    #[allow(clippy::too_many_arguments)]
    fn new(
        ctx: egui::Context,
        session: SharedSession,
        thumb_coord: ThumbnailCoordinator,
        backend_tag: &'static str,
        control_port: u16,
        has_initial_file: bool,
        start_time: Instant,
        bench_exit: bool,
        font_scale_watcher: Option<FontScaleWatcher>,
        system_scale: Arc<Mutex<f32>>,
        chrome: WindowChromeConfig,
        app_icon_tex: Option<egui::TextureHandle>,
    ) -> Self {
        let (snapshot, snapshot_revision, ready_now) = session.lock().map_or_else(
            |_| (UiSnapshot::default(), 1, false),
            |g| {
                let ready = g.slot::<ViewerState>().is_ok_and(|v| v.load_status == LoadStatus::Ready);
                (UiSnapshot::from_session(&g), g.revision(), ready)
            },
        );
        let decode_ms = (has_initial_file && ready_now).then(|| start_time.elapsed().as_secs_f64() * 1000.0);
        let last_title = snapshot.window_title(backend_tag);
        let open_seq = snapshot.viewer.open_request_seq;
        let fullscreen = snapshot.viewer.fullscreen;
        let last_thumb_epoch = snapshot.viewer.playlist_epoch;

        ctx.send_viewport_cmd(ViewportCommand::Title(last_title.clone()));

        let wake_rpc = ctx;
        let server =
            LiveControlServer::start(control_port, Arc::clone(&session), Arc::new(move |_| wake_rpc.request_repaint()))
                .ok();
        if let Some(s) = &server {
            eprintln!("[photon-cz][{backend_tag}] control server listening at {}", s.addr());
        }

        Self {
            backend_tag,
            session,
            snapshot,
            snapshot_revision,
            last_title,
            _control_server: server,
            _font_scale_watcher: font_scale_watcher,
            system_scale,
            applied_scale: 0.0,
            chrome,
            app_icon_tex,
            tiled_pool: TiledViewportPool::default(),
            thumb_coord,
            filmstrip_textures: BTreeMap::new(),
            last_thumb_epoch,
            context_menu: None,
            has_initial_file,
            last_open_request_seq: open_seq,
            last_fullscreen: fullscreen,
            last_slideshow_tick: Instant::now(),
            start_time,
            ready_ms: None,
            decode_ms,
            bench_exit,
            bench_reported: false,
            frame_count: 0,
            applied_theme: None,
            applied_appearance: None,
        }
    }

    fn sync_snapshot(&mut self) {
        let Ok(guard) = self.session.lock() else {
            return;
        };
        if guard.revision() != self.snapshot_revision {
            self.snapshot = UiSnapshot::from_session(&guard);
            self.snapshot_revision = guard.revision();
            if self.snapshot.viewer.playlist_epoch != self.last_thumb_epoch {
                self.last_thumb_epoch = self.snapshot.viewer.playlist_epoch;
                self.thumb_coord.reset_epoch(self.last_thumb_epoch);
                self.filmstrip_textures.clear();
            }
            if self.snapshot.is_ui_locked() {
                self.context_menu = None;
            }
            if self.decode_ms.is_none() && self.snapshot.viewer.load_status == LoadStatus::Ready {
                self.decode_ms = Some(self.start_time.elapsed().as_secs_f64() * 1000.0);
            }
        }
    }

    fn dispatch(&mut self, control_id: &str, cmd: CommandInvocation) {
        if let Ok(mut guard) = self.session.lock() {
            let _ = guard.execute_from(
                CommandSource::Gui { window_id: "win:1".to_string(), control_id: control_id.to_string() },
                cmd,
            );
            self.snapshot = UiSnapshot::from_session(&guard);
            self.snapshot_revision = guard.revision();
        }
    }

    fn handle_messages(&mut self, ctx: &egui::Context, msgs: Vec<UiMessage>) {
        let locked = self.snapshot.is_ui_locked();
        if !locked
            && !ctx.egui_wants_keyboard_input()
            && self.snapshot.viewer.image.is_some()
            && ctx.input(|i| i.key_pressed(egui::Key::Delete))
        {
            self.dispatch("key.delete", CommandInvocation::new("viewer.trash", json!({})));
        }
        for msg in msgs {
            match msg {
                UiMessage::TriggerControl { control_id } => {
                    if locked {
                        continue;
                    }
                    self.context_menu = None;
                    self.dispatch(
                        &control_id,
                        CommandInvocation::new("ui.control.trigger", json!({ "control_id": control_id })),
                    );
                }
                UiMessage::RunCommand { control_id, command_id } => {
                    if locked {
                        continue;
                    }
                    self.context_menu = None;
                    if command_id == "viewer.copyPath"
                        && let Some(img) = &self.snapshot.viewer.image
                    {
                        ctx.copy_text(img.path.to_string_lossy().into_owned());
                    }
                    self.dispatch(&control_id, CommandInvocation::new(command_id, json!({})));
                }
                UiMessage::SelectPlaylist { index } => {
                    if locked {
                        continue;
                    }
                    self.context_menu = None;
                    self.dispatch(
                        &format!("filmstrip:{index}"),
                        CommandInvocation::new("viewer.nav.select", json!({ "index": index })),
                    );
                }
                UiMessage::OpenContextMenu { pos } => {
                    if !locked {
                        self.context_menu = Some(pos);
                    }
                }
                UiMessage::CloseContextMenu => {
                    self.context_menu = None;
                }
                UiMessage::CanvasZoomStep { delta, canvas_size, anchor } => {
                    if locked {
                        continue;
                    }
                    let params = if let Some(anchor) = anchor {
                        json!({ "delta": delta, "canvas_size": canvas_size, "anchor": anchor })
                    } else {
                        json!({ "delta": delta, "canvas_size": canvas_size })
                    };
                    self.dispatch("canvas.scroll", CommandInvocation::new("viewer.zoom.step", params));
                }
                UiMessage::CanvasPanBy { dx, dy, canvas_size } => {
                    if locked {
                        continue;
                    }
                    self.dispatch(
                        "canvas.drag",
                        CommandInvocation::new(
                            "viewer.pan.by",
                            json!({ "dx": dx, "dy": dy, "canvas_size": canvas_size }),
                        ),
                    );
                }
                UiMessage::DialogFieldChanged { dialog_id, field, value } => {
                    self.dispatch(
                        &format!("dialog:{dialog_id}.field.{field}"),
                        CommandInvocation::new(
                            "ui.dialog.setField",
                            json!({ "dialog_id": dialog_id, "field": field, "value": value }),
                        ),
                    );
                }
                UiMessage::DialogButtonPressed { dialog_id, button_id } => {
                    self.dispatch(
                        &format!("dialog:{dialog_id}.btn.{button_id}"),
                        CommandInvocation::new(
                            "ui.dialog.pressButton",
                            json!({ "dialog_id": dialog_id, "button_id": button_id }),
                        ),
                    );
                }
                UiMessage::DialogLivePreviewToggled { dialog_id, enabled } => {
                    self.dispatch(
                        &format!("dialog:{dialog_id}.live_preview"),
                        CommandInvocation::new(
                            "ui.dialog.setLivePreview",
                            json!({ "dialog_id": dialog_id, "enabled": enabled }),
                        ),
                    );
                }
                UiMessage::DialogCancel { dialog_id } => {
                    self.dispatch(
                        &format!("dialog:{dialog_id}.cancel"),
                        CommandInvocation::new("ui.dialog.cancel", json!({ "dialog_id": dialog_id })),
                    );
                }
                UiMessage::DismissNotices => {
                    if locked {
                        continue;
                    }
                    self.dispatch("notice.dismiss", CommandInvocation::new("ui.notice.clear", json!({})));
                }
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let locked = self.snapshot.is_ui_locked();
        let wants_text = ctx.egui_wants_keyboard_input();
        let actions: Vec<(ShortcutAction, bool)> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|ev| {
                    let egui::Event::Key { key, pressed: true, repeat, modifiers, .. } = ev else {
                        return None;
                    };
                    let sc_key = map_egui_key(*key)?;
                    let sc_mods =
                        ShortcutModifiers { command: modifiers.command, shift: modifiers.shift, alt: modifiers.alt };
                    resolve_viewer_shortcut(sc_key, sc_mods).map(|act| (act, *repeat))
                })
                .collect()
        });

        for (action, repeat) in actions {
            match action {
                ShortcutAction::DismissOverlayOrFullscreen if !repeat => {
                    if self.context_menu.is_some() {
                        self.context_menu = None;
                    } else if let Some(dlg) = self.snapshot.ui.dialogs.last() {
                        let id = dlg.id;
                        self.dispatch(
                            "key.escape",
                            CommandInvocation::new("ui.dialog.cancel", json!({ "dialog_id": id })),
                        );
                    } else if self.snapshot.viewer.fullscreen {
                        self.dispatch("key.escape", CommandInvocation::new("viewer.fullscreen.toggle", json!({})));
                    }
                }
                ShortcutAction::Command { control_id, command_id } if !locked && !wants_text => {
                    let allow_repeat = matches!(
                        command_id,
                        "viewer.zoom.in" | "viewer.zoom.out" | "viewer.nav.prev" | "viewer.nav.next"
                    );
                    if repeat && !allow_repeat {
                        continue;
                    }
                    self.context_menu = None;
                    if command_id == "viewer.copyPath"
                        && let Some(img) = &self.snapshot.viewer.image
                    {
                        ctx.copy_text(img.path.to_string_lossy().into_owned());
                    }
                    self.dispatch(control_id, CommandInvocation::new(command_id, json!({})));
                }
                _ => {}
            }
        }
    }

    fn handle_side_effects(&mut self, ctx: &egui::Context) {
        let viewer: &ViewerState = &self.snapshot.viewer;
        if viewer.open_request_seq != self.last_open_request_seq {
            self.last_open_request_seq = viewer.open_request_seq;
            self.context_menu = None;
            if let Some(path) =
                photon_cz_system_dialog::pick_file_sync(&photon_cz_system_dialog::SystemDialogSpec::viewer_open())
            {
                self.dispatch("file_picker", CommandInvocation::new("viewer.openFile", json!({ "path": path })));
            }
        }
        if self.snapshot.viewer.fullscreen != self.last_fullscreen {
            self.last_fullscreen = self.snapshot.viewer.fullscreen;
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.last_fullscreen));
        }
        if self.snapshot.viewer.playing {
            if self.last_slideshow_tick.elapsed() >= Duration::from_secs(2) {
                self.last_slideshow_tick = Instant::now();
                self.dispatch("slideshow", CommandInvocation::new("viewer.slideshow.tick", json!({})));
            }
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
}

impl eframe::App for EguiViewerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frame_count = self.frame_count.saturating_add(1);
        if self.ready_ms.is_none() {
            let ms = self.start_time.elapsed().as_secs_f64() * 1000.0;
            self.ready_ms = Some(ms);
            eprintln!("[startup] photon-cz-{} window ready in {ms:.2} ms", self.backend_tag);
        }

        self.sync_snapshot();
        let next_title = self.snapshot.window_title(self.backend_tag);
        if next_title != self.last_title {
            self.last_title = next_title.clone();
            ctx.send_viewport_cmd(ViewportCommand::Title(next_title));
        }
        let appearance = self.snapshot.ui.appearance;
        let tokens = ThemeTokens::from_appearance(self.snapshot.ui.theme, appearance);
        let sys_scale = self.system_scale.lock().map_or(1.0, |g| *g);
        let desired_scale = photon_cz_ui_kit::resolve_ui_scale(appearance.ui_scale, sys_scale);
        if (desired_scale - self.applied_scale).abs() > 0.001 {
            ctx.set_zoom_factor(desired_scale);
            self.applied_scale = desired_scale;
        }
        if self.applied_appearance.map(|a| a.font_family) != Some(appearance.font_family) {
            theme::install_ui_fonts(&ctx, appearance.font_family);
        }
        if self.applied_theme != Some(self.snapshot.ui.theme) || self.applied_appearance != Some(appearance) {
            tokens.apply(&ctx);
            let sys_theme = match self.snapshot.ui.theme {
                UiThemeMode::Light => egui::SystemTheme::Light,
                UiThemeMode::Dark | UiThemeMode::HighContrast => egui::SystemTheme::Dark,
            };
            ctx.send_viewport_cmd(ViewportCommand::SetTheme(sys_theme));
            self.applied_theme = Some(self.snapshot.ui.theme);
            self.applied_appearance = Some(appearance);
        }

        self.handle_shortcuts(&ctx);
        self.handle_side_effects(&ctx);
        kit::window_titlebar_and_resize_handles(
            &ctx,
            ui,
            tokens,
            &self.chrome,
            &self.last_title,
            self.app_icon_tex.as_ref(),
            self.snapshot.viewer.fullscreen,
        );
        let mut msgs = Vec::new();
        let locked = self.snapshot.is_ui_locked();
        let top_inset = self.chrome.active_top_inset(self.snapshot.viewer.fullscreen);
        let top_hovered = ctx.input(|i| i.pointer.hover_pos().is_some_and(|p| p.y <= top_inset + 46.0));
        let show_top = !self.snapshot.ui.auto_hide_toolbar
            || self.snapshot.viewer.image.is_none()
            || top_hovered
            || ctx.egui_wants_keyboard_input()
            || self.context_menu.is_some();

        ui.add_enabled_ui(!locked, |ui| {
            if show_top {
                components::top_toolbar::show(ui, tokens, &self.snapshot, &mut msgs);
            }
            if self.snapshot.ui.show_status_bar {
                components::status_bar::show(ui, tokens, &self.snapshot, &mut msgs);
            }
            components::bottom_toolbar::show(ui, tokens, &self.snapshot, &mut msgs);
            if self.snapshot.viewer.filmstrip {
                let epoch = self.snapshot.viewer.playlist_epoch;
                for ev in self.thumb_coord.poll_completed() {
                    if ev.epoch == epoch {
                        let img = ColorImage::from_rgba_unmultiplied(
                            [ev.thumb.width as usize, ev.thumb.height as usize],
                            &ev.thumb.rgba8,
                        );
                        let tex =
                            ctx.load_texture(format!("thumb_{}", ev.thumb.generation), img, TextureOptions::LINEAR);
                        self.filmstrip_textures.insert(ev.thumb.path, (ev.thumb.generation, tex));
                    }
                }
                components::filmstrip::show(
                    &ctx,
                    ui,
                    tokens,
                    &self.snapshot,
                    &self.thumb_coord,
                    &mut self.filmstrip_textures,
                    &mut msgs,
                );
            }
            if let Some(notice) = self.snapshot.ui.notices.last()
                && kit::notice_banner(ui, tokens, &notice.message, !locked)
            {
                msgs.push(UiMessage::DismissNotices);
            }
            components::canvas_view::show(&ctx, ui, tokens, &self.snapshot, &mut self.tiled_pool, &mut msgs);
        });
        if !locked && let Some(pos) = self.context_menu {
            let entries = build_canvas_context_menu(
                &self.snapshot.ui,
                self.snapshot.viewer.image.is_some(),
                self.snapshot.viewer.playlist.len() > 1,
            );
            match kit::context_popup_menu(&ctx, tokens, egui::Pos2::new(pos[0], pos[1]), &entries) {
                kit::ContextMenuOutcome::Trigger { control_id, command_id } => {
                    msgs.push(UiMessage::RunCommand { control_id, command_id });
                }
                kit::ContextMenuOutcome::Dismiss => self.context_menu = None,
                kit::ContextMenuOutcome::None => {}
            }
        }
        components::dialog_host::show(&ctx, tokens, &self.snapshot, &mut msgs);

        self.handle_messages(&ctx, msgs);

        if self.bench_exit && !self.bench_reported {
            let ready_to_exit = !self.has_initial_file
                || matches!(self.snapshot.viewer.load_status, LoadStatus::Ready | LoadStatus::Error);
            if ready_to_exit && self.frame_count >= 2 {
                self.bench_reported = true;
                let displayed_ms = self.start_time.elapsed().as_secs_f64() * 1000.0;
                let ready_ms = self.ready_ms.unwrap_or(displayed_ms);
                let decode_ms = self.decode_ms.unwrap_or(ready_ms);
                println!(
                    "{{\"app\":\"{}\",\"decode_ms\":{:.2},\"ready_ms\":{:.2},\"displayed_ms\":{:.2}}}",
                    self.backend_tag, decode_ms, ready_ms, displayed_ms
                );
                ctx.send_viewport_cmd(ViewportCommand::Close);
            } else {
                ctx.request_repaint();
            }
        }
    }
}

fn map_egui_key(key: egui::Key) -> Option<ShortcutKey> {
    use egui::Key;
    match key {
        Key::ArrowLeft => Some(ShortcutKey::Left),
        Key::ArrowRight => Some(ShortcutKey::Right),
        Key::Space => Some(ShortcutKey::Space),
        Key::Delete => Some(ShortcutKey::Delete),
        Key::Escape => Some(ShortcutKey::Escape),
        Key::F1 => Some(ShortcutKey::F1),
        Key::F11 => Some(ShortcutKey::F11),
        Key::Plus => Some(ShortcutKey::Plus),
        Key::Equals => Some(ShortcutKey::Equals),
        Key::Minus => Some(ShortcutKey::Minus),
        Key::Comma => Some(ShortcutKey::Comma),
        Key::Slash => Some(ShortcutKey::Slash),
        Key::Questionmark => Some(ShortcutKey::Question),
        Key::Num0 => Some(ShortcutKey::Digit0),
        Key::Num1 => Some(ShortcutKey::Digit1),
        Key::O => Some(ShortcutKey::Char('o')),
        Key::E => Some(ShortcutKey::Char('e')),
        Key::P => Some(ShortcutKey::Char('p')),
        Key::C => Some(ShortcutKey::Char('c')),
        Key::R => Some(ShortcutKey::Char('r')),
        Key::L => Some(ShortcutKey::Char('l')),
        Key::F => Some(ShortcutKey::Char('f')),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::theme::NOTO_SANS_REGULAR;

    #[test]
    fn embedded_noto_sans_font_is_valid_ttf() {
        assert!(NOTO_SANS_REGULAR.len() > 100_000);
        assert_eq!(&NOTO_SANS_REGULAR[0..4], &[0x00, 0x01, 0x00, 0x00]);
    }
}

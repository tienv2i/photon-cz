//! `iced` + `wgpu` pure component kit & shell (`L5`) with single embedded Noto Sans font (no system `fontdb`).
//!
//! Shares `kit` + `theme` across `PhotonCZ Viewer (iced+wgpu)` and future `photon-cz-editor`.

pub mod components;
pub mod snapshot;

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use iced::futures::Stream;
use iced::futures::sink::SinkExt;
use iced::widget::image::Handle;
use iced::widget::{column, container, mouse_area, opaque, space, stack};
use iced::{
    Element, Event, Length, Point, Size, Subscription, Task, Theme, clipboard, event, keyboard, mouse, stream, window,
};
use photon_cz_automation::{LiveControlServer, SharedSession};
use photon_cz_codecs::ThumbnailCoordinator;
use photon_cz_engine::{
    AppSettings, CommandInvocation, CommandSource, LoadStatus, Session, StartupWindowFit, TILE_CONTENT_PX,
    ViewerBackend, choose_lod, compute_startup_window_size, enable_async_decode, resolve_startup_path,
};
use photon_cz_system_dialog::{SystemDialogKind, SystemDialogManager, SystemDialogSpec, run_open_file_async};
use photon_cz_ui_iced_kit::{
    ADWAITA_SANS_REGULAR, AppIconKind, DebugScreenshotOutcome, KitEvent, NOTO_SERIF_REGULAR, WindowChromeConfig,
    app_icon_handle, app_window_icon, capture_window_screenshot_task, detect_window_chrome_config,
    effective_ui_scale_multiplier, handle_window_chrome_event, resolve_ui_scale, system_font_scale_subscription,
    theme::ThemeTokens, ui_font, wrap_with_window_chrome,
};
pub use photon_cz_ui_iced_kit::{DEFAULT_FONT, NOTO_SANS_REGULAR, image_stage, kit, pill, theme};
use photon_cz_ui_kit::{
    DialogMetrics, ShortcutAction, ShortcutKey, ShortcutModifiers, build_canvas_context_menu, resolve_viewer_shortcut,
};
use serde_json::json;

use crate::snapshot::{ThumbHandleMap, TileEntry, TileHandleMap, TileKey, UiMessage, UiSnapshot};

const MAX_ICED_CACHED_TILES: usize = 64;

/// Launches the `iced` + `wgpu` image viewer backed by Engine Core.
pub fn run_gui(
    control_port: u16,
    initial_file: Option<PathBuf>,
    start_time: Instant,
    bench_exit: bool,
) -> iced::Result {
    let initial_file = initial_file.map(|p| resolve_startup_path(&p));
    let has_initial_file = initial_file.is_some();
    let settings = AppSettings::load_default();
    let init_dims = match settings.startup_fit {
        StartupWindowFit::AutoFit => {
            compute_startup_window_size(initial_file.as_deref(), [720.0, 480.0], [1400.0, 920.0])
        }
        StartupWindowFit::FixedSize => [1080.0, 720.0],
        StartupWindowFit::Maximized => [1280.0, 800.0],
    };

    // Start async image decode immediately so decoding runs concurrently with wgpu/window setup.
    let wake_tx_slot: Arc<Mutex<Option<iced::futures::channel::mpsc::Sender<u64>>>> = Arc::new(Mutex::new(None));
    let wake_slot = Arc::clone(&wake_tx_slot);
    let wake_fn: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        if let Ok(guard) = wake_slot.lock()
            && let Some(tx) = &*guard
        {
            let mut sender = tx.clone();
            let _ = sender.try_send(0);
        }
    });
    let thumb_coord = Arc::new(ThumbnailCoordinator::new(Arc::clone(&wake_fn)));
    let session = Arc::new(Mutex::new(Session::viewer_desktop(ViewerBackend::IcedWgpu)));
    enable_async_decode(&session, wake_fn);
    if let Some(path) = initial_file
        && let Ok(mut guard) = session.lock()
    {
        let _ =
            guard.execute_from(CommandSource::Cli, CommandInvocation::new("viewer.openFile", json!({ "path": path })));
    }

    let boot_font = session
        .lock()
        .ok()
        .and_then(|g| g.slot::<photon_cz_engine::UiState>().ok().map(|u| u.appearance.font_family))
        .unwrap_or_default();
    iced::daemon(
        move || {
            GuiApp::boot(
                Arc::clone(&session),
                Arc::clone(&wake_tx_slot),
                Arc::clone(&thumb_coord),
                control_port,
                has_initial_file,
                init_dims,
                start_time,
                bench_exit,
            )
        },
        GuiApp::update,
        GuiApp::view,
    )
    .font(NOTO_SANS_REGULAR)
    .font(ADWAITA_SANS_REGULAR)
    .font(NOTO_SERIF_REGULAR)
    .default_font(ui_font(boot_font))
    .title(GuiApp::title)
    .theme(GuiApp::theme)
    .scale_factor(GuiApp::scale_factor)
    .subscription(GuiApp::subscription)
    .run()
}

struct GuiApp {
    session: SharedSession,
    wake_tx_slot: Arc<Mutex<Option<iced::futures::channel::mpsc::Sender<u64>>>>,
    thumb_coord: Arc<ThumbnailCoordinator>,
    thumb_handles: ThumbHandleMap,
    last_thumb_epoch: u64,
    snapshot: UiSnapshot,
    control_port: u16,
    control_server: Option<LiveControlServer>,
    windows: BTreeMap<window::Id, u64>,
    has_initial_file: bool,
    window_size: Size,
    ui_scale_factor: f32,
    chrome: WindowChromeConfig,
    app_icon: Option<Handle>,
    last_titlebar_click: Option<Instant>,
    tile_handles: TileHandleMap,
    tile_lru: VecDeque<TileKey>,
    rpc_tx: Option<iced::futures::channel::mpsc::Sender<u64>>,
    last_open_request_seq: u64,
    last_fullscreen: bool,
    dragging: bool,
    drag_cursor: Option<Point>,
    canvas_pointer: Option<Point>,
    dialog_dragging: bool,
    dialog_drag_cursor: Option<Point>,
    dialog_pos: Option<[f32; 2]>,
    dialog_resizing: bool,
    dialog_resize_cursor: Option<Point>,
    dialog_size: Option<[f32; 2]>,
    last_dialog_id: Option<u64>,
    system_dialogs: SystemDialogManager,
    context_menu: Option<Point>,
    top_bar_hovered: bool,
    start_time: Instant,
    decode_ms: Option<f64>,
    ready_ms: Option<f64>,
    bench_exit: bool,
    frame_count: u32,
    active_screenshot_id: Option<u64>,
}

impl GuiApp {
    #[allow(clippy::too_many_arguments)]
    fn boot(
        session: SharedSession,
        wake_tx_slot: Arc<Mutex<Option<iced::futures::channel::mpsc::Sender<u64>>>>,
        thumb_coord: Arc<ThumbnailCoordinator>,
        control_port: u16,
        has_initial_file: bool,
        init_dims: [f32; 2],
        start_time: Instant,
        bench_exit: bool,
    ) -> (Self, Task<UiMessage>) {
        let snapshot = session.lock().map_or_else(
            |_| UiSnapshot::default(),
            |g| UiSnapshot::from_session(&g, None, BTreeMap::new(), &BTreeMap::new(), None, None, None),
        );
        let decode_ms = (has_initial_file && snapshot.viewer.load_status == LoadStatus::Ready)
            .then(|| start_time.elapsed().as_secs_f64() * 1000.0);

        let chrome = detect_window_chrome_config();
        let (native_id, open_task) = window::open(window_settings(init_dims, chrome.custom_titlebar));
        let mut windows = BTreeMap::new();
        if let Some(first) = snapshot.ui.windows.first() {
            windows.insert(native_id, first.id);
        }

        let last_open_request_seq = snapshot.viewer.open_request_seq;
        let last_fullscreen = snapshot.viewer.fullscreen;
        let last_dialog_id = snapshot.ui.dialogs.last().map(|d| d.id);
        let last_thumb_epoch = snapshot.viewer.playlist_epoch;
        let app = Self {
            session,
            wake_tx_slot,
            thumb_coord,
            thumb_handles: BTreeMap::new(),
            last_thumb_epoch,
            snapshot,
            control_port,
            control_server: None,
            windows,
            has_initial_file,
            window_size: Size::new(init_dims[0], init_dims[1]),
            ui_scale_factor: effective_ui_scale_multiplier(),
            chrome,
            app_icon: app_icon_handle(AppIconKind::Viewer),
            last_titlebar_click: None,
            tile_handles: BTreeMap::new(),
            tile_lru: VecDeque::new(),
            rpc_tx: None,
            last_open_request_seq,
            last_fullscreen,
            dragging: false,
            drag_cursor: None,
            canvas_pointer: None,
            dialog_dragging: false,
            dialog_drag_cursor: None,
            dialog_pos: None,
            dialog_resizing: false,
            dialog_resize_cursor: None,
            dialog_size: None,
            last_dialog_id,
            system_dialogs: SystemDialogManager::new(),
            context_menu: None,
            top_bar_hovered: false,
            start_time,
            decode_ms,
            ready_ms: None,
            bench_exit,
            frame_count: 0,
            active_screenshot_id: None,
        };
        (app, open_task.map(UiMessage::WindowOpened))
    }

    fn title(&self, native_id: window::Id) -> String {
        let _ = native_id;
        self.snapshot.window_title("iced+wgpu")
    }

    fn theme(&self, _native_id: window::Id) -> Theme {
        ThemeTokens::from_appearance(self.snapshot.ui.theme, self.snapshot.ui.appearance).to_iced_theme()
    }

    fn scale_factor(&self, _native_id: window::Id) -> f32 {
        resolve_ui_scale(self.snapshot.ui.appearance.ui_scale, self.ui_scale_factor)
    }

    fn subscription(&self) -> Subscription<UiMessage> {
        let mut subs = vec![
            Subscription::run(rpc_wakeup_stream),
            system_font_scale_subscription().map(UiMessage::SystemScaleChanged),
            window::close_events().map(UiMessage::WindowClosed),
            window::resize_events().map(|(_, size)| UiMessage::WindowResized(size)),
            event::listen_with(|ev, _, id| match ev {
                Event::Window(window::Event::Rescaled(_)) => Some(UiMessage::WindowRescaled(id)),
                _ => None,
            }),
        ];
        if self.snapshot.viewer.playing {
            subs.push(Subscription::run(slideshow_tick_stream));
        }
        if self.dragging || self.dialog_dragging || self.dialog_resizing {
            subs.push(event::listen_with(|ev, _, _| match ev {
                Event::Mouse(mouse::Event::CursorMoved { position }) => Some(UiMessage::GlobalPointerMove(position)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                    Some(UiMessage::GlobalPointerReleased)
                }
                _ => None,
            }));
        } else if self.snapshot.ui.auto_hide_toolbar {
            subs.push(event::listen_with(|ev, _, _| match ev {
                Event::Mouse(mouse::Event::CursorMoved { position }) => Some(UiMessage::AutoHidePointerMove(position)),
                _ => None,
            }));
        }
        subs.push(event::listen_with(|ev, status, _| {
            let Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, repeat, .. }) = ev else {
                return None;
            };
            let sc_key = map_iced_key(&key)?;
            let sc_mods =
                ShortcutModifiers { command: modifiers.command(), shift: modifiers.shift(), alt: modifiers.alt() };
            let action = resolve_viewer_shortcut(sc_key, sc_mods)?;
            if !matches!(action, ShortcutAction::DismissOverlayOrFullscreen)
                && status == event::Status::Captured
                && sc_key == ShortcutKey::Delete
            {
                return None;
            }
            Some(UiMessage::ShortcutPressed { action, repeat })
        }));
        if self.bench_exit {
            subs.push(window::frames().map(|_| UiMessage::FrameTick));
        }
        Subscription::batch(subs)
    }

    fn update(&mut self, msg: UiMessage) -> Task<UiMessage> {
        let locked = self.snapshot.is_ui_locked() || self.system_dialogs.is_open();
        match msg {
            UiMessage::RpcWakeReady(tx) => self.start_control_server(tx),
            UiMessage::EngineUpdated(_) => self.sync_from_engine(),
            UiMessage::Kit(ev) => self.handle_kit_event(ev, locked),
            UiMessage::SelectPlaylist { window_id, index } => {
                if locked {
                    return Task::none();
                }
                self.context_menu = None;
                self.snapshot.context_menu = None;
                let cmd = CommandInvocation::new("viewer.nav.select", json!({ "index": index }));
                self.dispatch_gui(format!("win:{window_id}"), format!("filmstrip:{index}"), cmd)
            }
            UiMessage::OpenContextMenu => {
                if !locked && let Some(p) = self.canvas_pointer {
                    let top_offset = if self.is_top_bar_visible() { 38.0 } else { 0.0 };
                    let anchor = Point::new(p.x, p.y + top_offset);
                    self.context_menu = Some(anchor);
                    self.snapshot.context_menu = Some(anchor);
                }
                Task::none()
            }
            UiMessage::ShortcutPressed { action, repeat } => match action {
                ShortcutAction::DismissOverlayOrFullscreen if !repeat => {
                    if self.context_menu.is_some() {
                        self.context_menu = None;
                        self.snapshot.context_menu = None;
                        Task::none()
                    } else if let Some(dlg) = self.snapshot.ui.dialogs.last() {
                        let id = dlg.id;
                        self.dispatch_gui(
                            "win:1".to_string(),
                            "key.escape".to_string(),
                            CommandInvocation::new("ui.dialog.cancel", json!({ "dialog_id": id })),
                        )
                    } else if self.snapshot.viewer.fullscreen {
                        self.dispatch_gui(
                            "win:1".to_string(),
                            "key.escape".to_string(),
                            CommandInvocation::new("viewer.fullscreen.toggle", json!({})),
                        )
                    } else {
                        Task::none()
                    }
                }
                ShortcutAction::Command { control_id, command_id } if !locked => {
                    let allow_repeat = matches!(
                        command_id,
                        "viewer.zoom.in" | "viewer.zoom.out" | "viewer.nav.prev" | "viewer.nav.next"
                    );
                    if repeat && !allow_repeat {
                        return Task::none();
                    }
                    self.context_menu = None;
                    self.snapshot.context_menu = None;
                    let mut tasks = Vec::new();
                    if command_id == "viewer.copyPath"
                        && let Some(img) = &self.snapshot.viewer.image
                    {
                        tasks.push(clipboard::write(img.path.to_string_lossy().into_owned()));
                    }
                    tasks.push(self.dispatch_gui(
                        "win:1".to_string(),
                        control_id.to_string(),
                        CommandInvocation::new(command_id, json!({})),
                    ));
                    Task::batch(tasks)
                }
                _ => Task::none(),
            },
            UiMessage::AutoHidePointerMove(pos) => {
                let top_inset = self.chrome.active_top_inset(self.snapshot.viewer.fullscreen);
                if pos.y <= top_inset + 46.0 {
                    self.top_bar_hovered = true;
                } else if pos.y > top_inset + 54.0 {
                    self.top_bar_hovered = false;
                }
                Task::none()
            }
            UiMessage::CanvasScroll(delta) => {
                if locked {
                    Task::none()
                } else {
                    self.context_menu = None;
                    self.snapshot.context_menu = None;
                    self.handle_scroll(delta)
                }
            }
            UiMessage::CanvasDragStart => {
                if locked {
                    return Task::none();
                }
                self.context_menu = None;
                self.snapshot.context_menu = None;
                self.dragging = self.snapshot.viewer.image.is_some();
                self.drag_cursor = None;
                Task::none()
            }
            UiMessage::CanvasPointerMove(pos) => {
                if !locked {
                    self.canvas_pointer = Some(pos);
                    self.snapshot.canvas_pointer = Some(pos);
                }
                Task::none()
            }
            UiMessage::CanvasPointerExit => {
                self.canvas_pointer = None;
                self.snapshot.canvas_pointer = None;
                Task::none()
            }
            UiMessage::CanvasDragEnd => {
                self.dragging = false;
                self.drag_cursor = None;
                Task::none()
            }
            UiMessage::GlobalPointerMove(pos) => self.handle_global_pointer_move(pos),
            UiMessage::GlobalPointerReleased => {
                self.dragging = false;
                self.drag_cursor = None;
                self.dialog_dragging = false;
                self.dialog_drag_cursor = None;
                self.dialog_resizing = false;
                self.dialog_resize_cursor = None;
                Task::none()
            }
            UiMessage::DialogLivePreviewToggled { window_id, dialog_id, enabled } => {
                let control_id = format!("dialog:{dialog_id}.live_preview");
                let cmd = CommandInvocation::new(
                    "ui.dialog.setLivePreview",
                    json!({ "dialog_id": dialog_id, "enabled": enabled }),
                );
                self.dispatch_gui(format!("win:{window_id}"), control_id, cmd)
            }
            UiMessage::DialogCancel { window_id, dialog_id } => {
                let control_id = format!("dialog:{dialog_id}.cancel");
                let cmd = CommandInvocation::new("ui.dialog.cancel", json!({ "dialog_id": dialog_id }));
                self.dispatch_gui(format!("win:{window_id}"), control_id, cmd)
            }
            UiMessage::DismissNotices { window_id } => {
                if locked {
                    return Task::none();
                }
                self.dispatch_gui(
                    format!("win:{window_id}"),
                    "notice.dismiss".to_string(),
                    CommandInvocation::new("ui.notice.clear", json!({})),
                )
            }
            UiMessage::FilePicked(res) => {
                if !self.system_dialogs.complete(res.id) {
                    return Task::none();
                }
                if let Some(path) = res.path {
                    let cmd = CommandInvocation::new("viewer.openFile", json!({ "path": path }));
                    return self.dispatch_gui("win:1".to_string(), "file_picker".to_string(), cmd);
                }
                Task::none()
            }
            UiMessage::SlideshowTick => {
                let cmd = CommandInvocation::new("viewer.slideshow.tick", json!({}));
                self.dispatch_gui("win:1".to_string(), "slideshow".to_string(), cmd)
            }
            UiMessage::DebugScreenshotDone(outcome) => self.finish_debug_screenshot(outcome),
            UiMessage::WindowOpened(_) => {
                if self.ready_ms.is_none() {
                    let ms = self.start_time.elapsed().as_secs_f64() * 1000.0;
                    self.ready_ms = Some(ms);
                    eprintln!("[startup] photon-cz-gui (iced+wgpu) window ready in {ms:.2} ms");
                }
                Task::none()
            }
            UiMessage::WindowResized(size) => {
                self.window_size = size;
                self.update_visible_tiles();
                self.snapshot.tile_handles = self.tile_handles.clone();
                Task::none()
            }
            UiMessage::WindowRescaled(id) => window::size(id).map(UiMessage::WindowResized),
            UiMessage::SystemScaleChanged(scale) => {
                if (self.ui_scale_factor - scale).abs() > 0.001 {
                    self.ui_scale_factor = scale;
                    return window::oldest()
                        .then(|id| id.map_or_else(Task::none, window::size))
                        .map(UiMessage::WindowResized);
                }
                Task::none()
            }
            UiMessage::WindowChrome(native_id, ev) => {
                handle_window_chrome_event(ev, &self.chrome, &mut self.last_titlebar_click, native_id)
            }
            UiMessage::FrameTick => {
                self.frame_count = self.frame_count.saturating_add(1);
                let ready_to_exit = !self.has_initial_file
                    || matches!(self.snapshot.viewer.load_status, LoadStatus::Ready | LoadStatus::Error);
                if self.bench_exit && ready_to_exit && self.frame_count >= 2 {
                    let displayed_ms = self.start_time.elapsed().as_secs_f64() * 1000.0;
                    let ready_ms = self.ready_ms.unwrap_or(displayed_ms);
                    let decode_ms = self.decode_ms.unwrap_or(ready_ms);
                    println!(
                        "{{\"app\":\"iced+wgpu\",\"decode_ms\":{:.2},\"ready_ms\":{:.2},\"displayed_ms\":{:.2}}}",
                        decode_ms, ready_ms, displayed_ms
                    );
                    return iced::exit();
                }
                Task::none()
            }
            UiMessage::WindowClosed(native_id) => self.handle_window_closed(native_id),
        }
    }

    fn is_top_bar_visible(&self) -> bool {
        !self.snapshot.ui.auto_hide_toolbar
            || self.snapshot.viewer.image.is_none()
            || self.top_bar_hovered
            || self.context_menu.is_some()
    }

    fn view(&self, native_id: window::Id) -> Element<'_, UiMessage> {
        let tokens = ThemeTokens::from_appearance(self.snapshot.ui.theme, self.snapshot.ui.appearance);
        let logical_id = 1;
        let top_inset = self.chrome.active_top_inset(self.snapshot.viewer.fullscreen);
        let content_window_size = Size::new(self.window_size.width, (self.window_size.height - top_inset).max(100.0));

        let mut main_layout = column![].width(Length::Fill).height(Length::Fill);
        if self.is_top_bar_visible() {
            main_layout = main_layout
                .push(components::top_toolbar::view(tokens, &self.snapshot, logical_id))
                .push(kit::divider(tokens));
        }
        main_layout = main_layout.push(components::canvas_view::view(tokens, &self.snapshot, logical_id));

        if let Some(notice) = self.snapshot.ui.notices.last() {
            main_layout = main_layout.push(kit::divider(tokens)).push(kit::notice_banner(
                tokens,
                &notice.message,
                !self.snapshot.is_ui_locked(),
                UiMessage::DismissNotices { window_id: logical_id },
            ));
        }
        main_layout = main_layout.push(components::bottom_toolbar::view(tokens, &self.snapshot, logical_id));
        if self.snapshot.ui.show_status_bar {
            main_layout =
                main_layout.push(kit::divider(tokens)).push(components::status_bar::view(tokens, &self.snapshot));
        }

        let content: Element<'_, UiMessage> = if let Some(dialog) =
            components::dialog_host::view(tokens, &self.snapshot, logical_id, content_window_size)
        {
            kit::modal_overlay(
                tokens,
                main_layout.into(),
                dialog,
                self.snapshot.dialog_pos,
                self.snapshot.dialog_size,
                content_window_size,
            )
        } else {
            let base: Element<'_, UiMessage> = if let Some(anchor) = self.snapshot.context_menu {
                let entries = build_canvas_context_menu(
                    &self.snapshot.ui,
                    self.snapshot.viewer.image.is_some(),
                    self.snapshot.viewer.playlist.len() > 1,
                );
                kit::context_menu_overlay(
                    tokens,
                    main_layout.into(),
                    anchor,
                    content_window_size,
                    &entries,
                    logical_id,
                    UiMessage::Kit,
                )
            } else {
                main_layout.into()
            };
            if self.system_dialogs.is_open() {
                let lock_shield: Element<'_, UiMessage> = opaque(
                    mouse_area(
                        container(space())
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .style(move |_| tokens.backdrop_style()),
                    )
                    .on_press(UiMessage::Kit(KitEvent::CloseContextMenu))
                    .on_right_press(UiMessage::Kit(KitEvent::CloseContextMenu)),
                );
                stack![base, lock_shield].width(Length::Fill).height(Length::Fill).into()
            } else {
                base
            }
        };

        let body = kit::themed_shell(tokens, content);
        wrap_with_window_chrome(
            tokens,
            &self.chrome,
            self.app_icon.clone(),
            self.snapshot.window_title("iced+wgpu"),
            self.snapshot.viewer.fullscreen,
            body,
            move |ev| UiMessage::WindowChrome(native_id, ev),
        )
    }

    fn canvas_size(&self) -> [f32; 2] {
        let base_chrome = if self.snapshot.viewer.filmstrip { 134.0 } else { 90.0 };
        let chrome_h = base_chrome + self.chrome.active_top_inset(self.snapshot.viewer.fullscreen);
        [self.window_size.width.max(100.0), (self.window_size.height - chrome_h).max(100.0)]
    }

    fn handle_scroll(&mut self, delta: mouse::ScrollDelta) -> Task<UiMessage> {
        let wheel_delta = match delta {
            mouse::ScrollDelta::Lines { y, .. } => y * 50.0,
            mouse::ScrollDelta::Pixels { y, .. } => y,
        };
        if wheel_delta.abs() < f32::EPSILON {
            return Task::none();
        }
        let canvas_size = self.canvas_size();
        let params = if let Some(pos) = self.canvas_pointer {
            json!({ "delta": wheel_delta, "canvas_size": canvas_size, "anchor": [pos.x, pos.y] })
        } else {
            json!({ "delta": wheel_delta, "canvas_size": canvas_size })
        };
        let cmd = CommandInvocation::new("viewer.zoom.step", params);
        self.dispatch_view_only("win:1".to_string(), "canvas.scroll".to_string(), cmd)
    }

    fn handle_global_pointer_move(&mut self, pos: Point) -> Task<UiMessage> {
        let top_inset = self.chrome.active_top_inset(self.snapshot.viewer.fullscreen);
        let avail = [self.window_size.width.max(200.0), (self.window_size.height - top_inset).max(160.0)];
        if self.dialog_resizing {
            if let Some(prev) = self.dialog_resize_cursor.replace(pos) {
                let m = DialogMetrics::from_tokens(
                    &ThemeTokens::from_appearance(self.snapshot.ui.theme, self.snapshot.ui.appearance).raw,
                );
                let [cur_w, cur_h] = self.dialog_size.unwrap_or([m.card_width.min(avail[0] - 24.0), 320.0]);
                let anchor = self.dialog_pos.unwrap_or_else(|| m.initial_top_left(avail, [cur_w, cur_h]));
                let max_from_pos = [(avail[0] - anchor[0] - 12.0).max(160.0), (avail[1] - anchor[1] - 12.0).max(120.0)];
                let [next_w, next_h] = m.clamp_size(
                    [max_from_pos[0] + 24.0, max_from_pos[1] + 24.0],
                    [cur_w + pos.x - prev.x, cur_h + pos.y - prev.y],
                );
                self.dialog_pos = Some(anchor);
                self.dialog_size = Some([next_w, next_h]);
                self.snapshot.dialog_pos = self.dialog_pos;
                self.snapshot.dialog_size = self.dialog_size;
            }
            return Task::none();
        }
        if self.dialog_dragging {
            if let Some(prev) = self.dialog_drag_cursor.replace(pos) {
                let m = DialogMetrics::from_tokens(
                    &ThemeTokens::from_appearance(self.snapshot.ui.theme, self.snapshot.ui.appearance).raw,
                );
                let [cap_w, cap_h] = m.max_viewport_size(avail);
                let card_w = self.dialog_size.map_or(m.card_width.min(cap_w), |s| s[0]);
                let card_h = self.dialog_size.map_or(m.min_height.min(cap_h), |s| s[1]);
                let cur = self.dialog_pos.unwrap_or_else(|| m.initial_top_left(avail, [card_w, cap_h.min(440.0)]));
                self.dialog_pos =
                    Some(m.clamp_top_left(avail, [card_w, card_h], [cur[0] + pos.x - prev.x, cur[1] + pos.y - prev.y]));
                self.snapshot.dialog_pos = self.dialog_pos;
            }
            return Task::none();
        }
        if !self.dragging {
            return Task::none();
        }
        let Some(prev) = self.drag_cursor.replace(pos) else {
            return Task::none();
        };
        let dx = pos.x - prev.x;
        let dy = pos.y - prev.y;
        if dx.abs() < f32::EPSILON && dy.abs() < f32::EPSILON {
            return Task::none();
        }
        let cmd =
            CommandInvocation::new("viewer.pan.by", json!({ "dx": dx, "dy": dy, "canvas_size": self.canvas_size() }));
        self.dispatch_view_only("win:1".to_string(), "canvas.drag".to_string(), cmd)
    }

    fn start_control_server(&mut self, tx: iced::futures::channel::mpsc::Sender<u64>) -> Task<UiMessage> {
        if self.control_server.is_some() {
            return Task::none();
        }
        self.rpc_tx = Some(tx.clone());
        if let Ok(mut slot) = self.wake_tx_slot.lock() {
            *slot = Some(tx.clone());
        }

        if let Ok(server) = LiveControlServer::start(
            self.control_port,
            Arc::clone(&self.session),
            Arc::new(move |rev| {
                let mut sender = tx.clone();
                let _ = sender.try_send(rev);
            }),
        ) {
            eprintln!("[photon-cz][iced+wgpu] control server listening at {}", server.addr());
            self.control_server = Some(server);
        }
        self.sync_from_engine()
    }

    fn dispatch_gui(&mut self, window_id: String, control_id: String, cmd: CommandInvocation) -> Task<UiMessage> {
        if let Ok(mut guard) = self.session.lock() {
            let _ = guard.execute_from(CommandSource::Gui { window_id, control_id }, cmd);
        }
        self.sync_from_engine()
    }

    fn dispatch_view_only(&mut self, window_id: String, control_id: String, cmd: CommandInvocation) -> Task<UiMessage> {
        if let Ok(mut guard) = self.session.lock() {
            let _ = guard.execute_from(CommandSource::Gui { window_id, control_id }, cmd);
            self.snapshot.revision = guard.revision();
            if let Ok(viewer) = guard.slot::<photon_cz_engine::ViewerState>() {
                self.snapshot.viewer.zoom = viewer.zoom;
                self.snapshot.viewer.fit_mode = viewer.fit_mode;
                self.snapshot.viewer.pan = viewer.pan;
                self.snapshot.viewer.last_canvas_size = viewer.last_canvas_size;
            }
        }
        self.update_visible_tiles();
        self.snapshot.tile_handles = self.tile_handles.clone();
        Task::none()
    }

    fn sync_from_engine(&mut self) -> Task<UiMessage> {
        let prev_handle = self
            .snapshot
            .viewer
            .image
            .as_ref()
            .zip(self.snapshot.image_handle.clone())
            .map(|(img, h)| (img.generation, h));

        if let Ok(guard) = self.session.lock() {
            let next_dialog_id =
                guard.slot::<photon_cz_engine::UiState>().ok().and_then(|ui| ui.dialogs.last()).map(|d| d.id);
            if next_dialog_id.is_some() {
                self.dragging = false;
                self.drag_cursor = None;
                self.context_menu = None;
            }
            if next_dialog_id != self.last_dialog_id {
                self.last_dialog_id = next_dialog_id;
                self.dialog_dragging = false;
                self.dialog_drag_cursor = None;
                self.dialog_resizing = false;
                self.dialog_resize_cursor = None;
                self.dialog_size = None;
                self.dialog_pos = next_dialog_id.map(|_| {
                    let m = DialogMetrics::from_tokens(
                        &ThemeTokens::from_appearance(self.snapshot.ui.theme, self.snapshot.ui.appearance).raw,
                    );
                    let top_inset = self.chrome.active_top_inset(self.snapshot.viewer.fullscreen);
                    let avail = [self.window_size.width.max(200.0), (self.window_size.height - top_inset).max(160.0)];
                    let [cap_w, cap_h] = m.max_viewport_size(avail);
                    m.initial_top_left(avail, [m.card_width.min(cap_w), cap_h.min(440.0)])
                });
            }
            self.snapshot = UiSnapshot::from_session(
                &guard,
                prev_handle,
                BTreeMap::new(),
                &self.thumb_handles,
                self.canvas_pointer,
                self.dialog_pos,
                self.dialog_size,
            );
            self.snapshot.context_menu = self.context_menu;
        }
        self.sync_local_thumbnails();
        if self.decode_ms.is_none() && self.snapshot.viewer.load_status == LoadStatus::Ready {
            self.decode_ms = Some(self.start_time.elapsed().as_secs_f64() * 1000.0);
        }
        self.update_visible_tiles();
        self.snapshot.tile_handles = self.tile_handles.clone();

        let mut tasks = vec![self.reconcile_windows()];
        if self.snapshot.viewer.open_request_seq != self.last_open_request_seq {
            self.last_open_request_seq = self.snapshot.viewer.open_request_seq;
            self.context_menu = None;
            self.snapshot.context_menu = None;
            if let Some(id) = self.system_dialogs.begin(SystemDialogKind::OpenFile) {
                tasks.push(Task::perform(
                    run_open_file_async(id, SystemDialogSpec::viewer_open()),
                    UiMessage::FilePicked,
                ));
            }
        }
        if self.snapshot.viewer.fullscreen != self.last_fullscreen {
            self.last_fullscreen = self.snapshot.viewer.fullscreen;
            let mode = if self.last_fullscreen { window::Mode::Fullscreen } else { window::Mode::Windowed };
            for &nid in self.windows.keys() {
                tasks.push(window::set_mode(nid, mode));
            }
        }
        if let Some(req) = self.snapshot.ui.pending_screenshot.clone()
            && self.active_screenshot_id != Some(req.id)
        {
            self.active_screenshot_id = Some(req.id);
            tasks.push(capture_window_screenshot_task(req, UiMessage::DebugScreenshotDone));
        }
        Task::batch(tasks)
    }

    fn finish_debug_screenshot(&mut self, outcome: DebugScreenshotOutcome) -> Task<UiMessage> {
        if self.active_screenshot_id == Some(outcome.id) {
            self.active_screenshot_id = None;
        }
        let cmd = CommandInvocation::new("ui.debug.completeScreenshot", outcome.to_complete_params());
        self.dispatch_gui("win:1".to_string(), "debug.screenshot".to_string(), cmd)
    }

    fn handle_kit_event(&mut self, ev: KitEvent, locked: bool) -> Task<UiMessage> {
        match ev {
            KitEvent::TriggerControl { window_id, control_id } => {
                if locked {
                    return Task::none();
                }
                self.context_menu = None;
                self.snapshot.context_menu = None;
                let cmd = CommandInvocation::new("ui.control.trigger", json!({ "control_id": control_id }));
                self.dispatch_gui(format!("win:{window_id}"), control_id, cmd)
            }
            KitEvent::RunCommand { window_id, control_id, command_id } => {
                if locked {
                    return Task::none();
                }
                self.context_menu = None;
                self.snapshot.context_menu = None;
                let mut tasks = Vec::new();
                if command_id == "viewer.copyPath"
                    && let Some(img) = &self.snapshot.viewer.image
                {
                    tasks.push(clipboard::write(img.path.to_string_lossy().into_owned()));
                }
                let cmd = CommandInvocation::new(command_id, json!({}));
                tasks.push(self.dispatch_gui(format!("win:{window_id}"), control_id, cmd));
                Task::batch(tasks)
            }
            KitEvent::DialogFieldChanged { window_id, dialog_id, field, value } => {
                let control_id = format!("dialog:{dialog_id}.field.{field}");
                let cmd = CommandInvocation::new(
                    "ui.dialog.setField",
                    json!({ "dialog_id": dialog_id, "field": field, "value": value }),
                );
                self.dispatch_gui(format!("win:{window_id}"), control_id, cmd)
            }
            KitEvent::DialogLivePreviewToggled { window_id, dialog_id, enabled } => {
                let control_id = format!("dialog:{dialog_id}.live_preview");
                let cmd = CommandInvocation::new(
                    "ui.dialog.setLivePreview",
                    json!({ "dialog_id": dialog_id, "enabled": enabled }),
                );
                self.dispatch_gui(format!("win:{window_id}"), control_id, cmd)
            }
            KitEvent::DialogButtonPressed { window_id, dialog_id, button_id } => {
                let control_id = format!("dialog:{dialog_id}.btn.{button_id}");
                let cmd = CommandInvocation::new(
                    "ui.dialog.pressButton",
                    json!({ "dialog_id": dialog_id, "button_id": button_id }),
                );
                self.dispatch_gui(format!("win:{window_id}"), control_id, cmd)
            }
            KitEvent::DialogDragStart => {
                self.dialog_dragging = true;
                self.dialog_drag_cursor = None;
                Task::none()
            }
            KitEvent::DialogResizeStart => {
                self.dialog_resizing = true;
                self.dialog_resize_cursor = None;
                Task::none()
            }
            KitEvent::Picker(_) => Task::none(),
            KitEvent::CloseContextMenu => {
                self.context_menu = None;
                self.snapshot.context_menu = None;
                Task::none()
            }
        }
    }

    fn sync_local_thumbnails(&mut self) {
        let epoch = self.snapshot.viewer.playlist_epoch;
        if epoch != self.last_thumb_epoch {
            self.last_thumb_epoch = epoch;
            self.thumb_coord.reset_epoch(epoch);
            self.thumb_handles.clear();
        }
        if !self.snapshot.viewer.filmstrip {
            self.snapshot.thumb_handles.clear();
            return;
        }
        for ev in self.thumb_coord.poll_completed() {
            if ev.epoch == epoch {
                let h = Handle::from_rgba(ev.thumb.width, ev.thumb.height, ev.thumb.rgba8.as_ref().clone());
                self.thumb_handles.insert(ev.thumb.path, (ev.thumb.generation, h));
            }
        }
        let n = self.snapshot.viewer.playlist.len();
        if n > 0 {
            let center = self.snapshot.viewer.current_index.unwrap_or(0).min(n - 1);
            let start = center.saturating_sub(16);
            let end = (center + 24).min(n);
            let missing: Vec<PathBuf> = self.snapshot.viewer.playlist[start..end]
                .iter()
                .filter(|e| !self.thumb_handles.contains_key(&e.path))
                .map(|e| e.path.clone())
                .collect();
            if !missing.is_empty() {
                for hit in self.thumb_coord.request_visible(epoch, 112, &missing) {
                    let h = Handle::from_rgba(hit.width, hit.height, hit.rgba8.as_ref().clone());
                    self.thumb_handles.insert(hit.path, (hit.generation, h));
                }
            }
        }
        self.snapshot.thumb_handles = self.thumb_handles.clone();
    }

    fn update_visible_tiles(&mut self) {
        let mut pending = Vec::new();
        {
            let Some(img) = &self.snapshot.viewer.image else {
                self.tile_handles.clear();
                self.tile_lru.clear();
                return;
            };
            let Some(pyramid) = &img.pyramid else {
                return;
            };
            if pyramid.len() <= 1 {
                return;
            }
            let canvas_w = self.window_size.width.max(100.0);
            let canvas_h = (self.window_size.height - 96.0).max(100.0);
            let zoom = self.snapshot.viewer.effective_zoom(canvas_w, canvas_h);
            let active_lod = choose_lod(zoom, pyramid.len());
            let overview_lod = (pyramid.len() - 1) as u8;
            if active_lod >= overview_lod {
                return;
            }
            let Some(mip) = pyramid.get(usize::from(active_lod)) else {
                return;
            };

            let max_tx = mip.width.saturating_sub(1) / TILE_CONTENT_PX;
            let max_ty = mip.height.saturating_sub(1) / TILE_CONTENT_PX;
            for ty in 0..=max_ty {
                for tx in 0..=max_tx {
                    let key = (img.generation, mip.level, tx, ty);
                    if self.tile_handles.contains_key(&key) {
                        continue;
                    }
                    if !is_tile_near_viewport(
                        mip,
                        img.width,
                        img.height,
                        &self.snapshot.viewer,
                        [canvas_w, canvas_h],
                        tx,
                        ty,
                        zoom,
                    ) {
                        continue;
                    }
                    if let Some((cw, ch, rgba)) = slice_unpadded_tile(mip, tx, ty) {
                        let handle = Handle::from_rgba(cw, ch, rgba);
                        pending.push((key, (cw, ch, handle)));
                    }
                }
            }
        }
        for (key, val) in pending {
            self.insert_tile_handle(key, val);
        }
    }

    fn insert_tile_handle(&mut self, key: TileKey, val: TileEntry) {
        self.tile_handles.retain(|k, _| k.0 == key.0);
        self.tile_lru.retain(|k| k.0 == key.0);
        while self.tile_handles.len() >= MAX_ICED_CACHED_TILES {
            let Some(oldest) = self.tile_lru.pop_front() else {
                break;
            };
            self.tile_handles.remove(&oldest);
        }
        self.tile_handles.insert(key, val);
        self.tile_lru.push_back(key);
    }

    fn reconcile_windows(&mut self) -> Task<UiMessage> {
        let mut tasks = Vec::new();
        for logical in &self.snapshot.ui.windows {
            if !self.windows.values().any(|&id| id == logical.id) {
                let (native_id, task) = window::open(window_settings(
                    [self.window_size.width, self.window_size.height],
                    self.chrome.custom_titlebar,
                ));
                self.windows.insert(native_id, logical.id);
                tasks.push(task.map(UiMessage::WindowOpened));
            }
        }
        let stale: Vec<window::Id> = self
            .windows
            .iter()
            .filter(|(_, lid)| !self.snapshot.ui.windows.iter().any(|w| w.id == **lid))
            .map(|(nid, _)| *nid)
            .collect();
        for nid in stale {
            self.windows.remove(&nid);
            tasks.push(window::close(nid));
        }
        Task::batch(tasks)
    }

    fn handle_window_closed(&mut self, native_id: window::Id) -> Task<UiMessage> {
        if let Some(logical_id) = self.windows.remove(&native_id)
            && let Ok(mut guard) = self.session.lock()
        {
            let _ = guard.execute_from(
                CommandSource::Gui {
                    window_id: format!("win:{logical_id}"),
                    control_id: "window.os_close".to_string(),
                },
                CommandInvocation::new("ui.window.close", json!({ "window_id": logical_id })),
            );
            self.snapshot = UiSnapshot::from_session(&guard, None, BTreeMap::new(), &BTreeMap::new(), None, None, None);
        }
        if self.windows.is_empty() { iced::exit() } else { Task::none() }
    }
}

#[allow(clippy::too_many_arguments)]
fn is_tile_near_viewport(
    mip: &photon_cz_engine::MipLevel,
    full_w: u32,
    full_h: u32,
    viewer: &photon_cz_engine::ViewerState,
    canvas: [f32; 2],
    tx: u32,
    ty: u32,
    zoom: f32,
) -> bool {
    let draw_w = full_w as f32 * zoom;
    let draw_h = full_h as f32 * zoom;
    let img_x = (canvas[0] - draw_w) * 0.5 + viewer.pan[0];
    let img_y = (canvas[1] - draw_h) * 0.5 + viewer.pan[1];
    let sx = (tx * TILE_CONTENT_PX) as f32 / mip.width.max(1) as f32;
    let sy = (ty * TILE_CONTENT_PX) as f32 / mip.height.max(1) as f32;
    let sw = TILE_CONTENT_PX as f32 / mip.width.max(1) as f32;
    let sh = TILE_CONTENT_PX as f32 / mip.height.max(1) as f32;
    let x0 = img_x + sx * draw_w;
    let y0 = img_y + sy * draw_h;
    let x1 = x0 + sw * draw_w;
    let y1 = y0 + sh * draw_h;
    let margin = 512.0;
    x1 >= -margin && x0 <= canvas[0] + margin && y1 >= -margin && y0 <= canvas[1] + margin
}

fn slice_unpadded_tile(mip: &photon_cz_engine::MipLevel, tile_x: u32, tile_y: u32) -> Option<(u32, u32, Vec<u8>)> {
    let sx = tile_x.checked_mul(TILE_CONTENT_PX)?;
    let sy = tile_y.checked_mul(TILE_CONTENT_PX)?;
    if sx >= mip.width || sy >= mip.height {
        return None;
    }
    let cw = (mip.width - sx).min(TILE_CONTENT_PX);
    let ch = (mip.height - sy).min(TILE_CONTENT_PX);
    let src_stride = (mip.width as usize) * 4;
    let row_bytes = (cw as usize) * 4;
    let mut out = vec![0u8; (cw as usize) * (ch as usize) * 4];
    for row in 0..ch as usize {
        let src_off = (sy as usize + row) * src_stride + (sx as usize) * 4;
        let dst_off = row * row_bytes;
        out[dst_off..dst_off + row_bytes].copy_from_slice(&mip.rgba8[src_off..src_off + row_bytes]);
    }
    Some((cw, ch, out))
}

fn window_settings(init_dims: [f32; 2], custom_titlebar: bool) -> window::Settings {
    window::Settings {
        size: Size::new(init_dims[0], init_dims[1]),
        min_size: Some(Size::new(720.0, 480.0)),
        decorations: !custom_titlebar,
        icon: app_window_icon(AppIconKind::Viewer),
        #[cfg(target_os = "linux")]
        platform_specific: window::settings::PlatformSpecific {
            application_id: "photoncz-viewer-launcher".to_string(),
            ..window::settings::PlatformSpecific::default()
        },
        ..window::Settings::default()
    }
}

fn rpc_wakeup_stream() -> impl Stream<Item = UiMessage> {
    stream::channel(64, async |mut output: iced::futures::channel::mpsc::Sender<UiMessage>| {
        use iced::futures::StreamExt;
        let (tx, mut rx) = iced::futures::channel::mpsc::channel(64);
        let _ = output.send(UiMessage::RpcWakeReady(tx)).await;
        while let Some(rev) = rx.next().await {
            let _ = output.send(UiMessage::EngineUpdated(rev)).await;
        }
    })
}

fn slideshow_tick_stream() -> impl Stream<Item = UiMessage> {
    stream::channel(8, async |output: iced::futures::channel::mpsc::Sender<UiMessage>| {
        std::thread::spawn(move || {
            let mut tx = output;
            loop {
                std::thread::sleep(Duration::from_secs(2));
                if tx.try_send(UiMessage::SlideshowTick).is_err() {
                    break;
                }
            }
        });
        std::future::pending::<()>().await;
    })
}

fn map_iced_key(key: &keyboard::Key) -> Option<ShortcutKey> {
    use keyboard::key::Named;
    match key {
        keyboard::Key::Named(Named::ArrowLeft) => Some(ShortcutKey::Left),
        keyboard::Key::Named(Named::ArrowRight) => Some(ShortcutKey::Right),
        keyboard::Key::Named(Named::Space) => Some(ShortcutKey::Space),
        keyboard::Key::Named(Named::Delete) => Some(ShortcutKey::Delete),
        keyboard::Key::Named(Named::Escape) => Some(ShortcutKey::Escape),
        keyboard::Key::Named(Named::F1) => Some(ShortcutKey::F1),
        keyboard::Key::Named(Named::F11) => Some(ShortcutKey::F11),
        keyboard::Key::Character(s) => match s.to_ascii_lowercase().as_str() {
            "+" => Some(ShortcutKey::Plus),
            "=" => Some(ShortcutKey::Equals),
            "-" | "_" => Some(ShortcutKey::Minus),
            "," => Some(ShortcutKey::Comma),
            "/" => Some(ShortcutKey::Slash),
            "?" => Some(ShortcutKey::Question),
            "0" => Some(ShortcutKey::Digit0),
            "1" => Some(ShortcutKey::Digit1),
            "o" => Some(ShortcutKey::Char('o')),
            "e" => Some(ShortcutKey::Char('e')),
            "p" => Some(ShortcutKey::Char('p')),
            "c" => Some(ShortcutKey::Char('c')),
            "r" => Some(ShortcutKey::Char('r')),
            "l" => Some(ShortcutKey::Char('l')),
            "f" => Some(ShortcutKey::Char('f')),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::NOTO_SANS_REGULAR;

    #[test]
    fn embedded_noto_sans_font_is_valid_ttf_and_non_empty() {
        assert!(NOTO_SANS_REGULAR.len() > 100_000);
        assert_eq!(&NOTO_SANS_REGULAR[0..4], &[0x00, 0x01, 0x00, 0x00]);
    }
}

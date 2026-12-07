//! Maximized `iced + wgpu` Painter Studio frontend shell (`L6`) consuming `ui-iced-kit` + `engine`.

pub mod components;
pub mod menus;
pub mod snapshot;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use iced::widget::image::Handle;
use iced::{Element, Event, Length, Point, Size, Subscription, Task, Theme, event, keyboard, mouse, widget, window};
use photon_cz_automation::LiveControlServer;
use photon_cz_engine::{
    BlendMode, CommandInvocation, CommandSource, EngineError, MipLevel, PainterDocument, PainterDocumentSlot,
    PainterState, PainterTool, PixelRect, Session, build_document_composite, flatten_document_region,
};
use photon_cz_ui_iced_kit::{
    DEFAULT_FONT, NOTO_SANS_REGULAR, StagePointerEvent, StagePointerKind, StudioEvent, ThemeTokens,
};

use crate::components::workspace::{CanvasGpuView, PainterMsg, TileHandleMap, view as workspace_view};
use crate::snapshot::PainterSnapshot;

pub type SharedSession = Arc<Mutex<Session>>;

/// Entry point called by `apps/photoncz-painter` to launch the maximized Studio window.
pub fn run_gui(control_port: u16, initial_file: Option<PathBuf>, start_time: Instant) -> photon_cz_engine::Result<()> {
    let _ = start_time;
    let mut session = Session::painter_desktop();
    if let Some(path) = initial_file {
        let cmd = CommandInvocation::new("painter.doc.open", serde_json::json!({ "path": path.to_string_lossy() }));
        let _ = session.execute(cmd);
    }
    run_painter_gui(Arc::new(Mutex::new(session)), control_port, [1440.0, 900.0])
        .map_err(|e| EngineError::Failed(format!("painter GUI runtime failed: {e}")))
}

/// Boots the maximized `photoncz-painter` Studio window.
pub fn run_painter_gui(session: SharedSession, control_port: u16, init_dims: [f32; 2]) -> iced::Result {
    iced::application(
        move || PainterApp::boot(Arc::clone(&session), control_port, init_dims),
        PainterApp::update,
        PainterApp::view,
    )
    .title(PainterApp::title)
    .theme(PainterApp::theme)
    .subscription(PainterApp::subscription)
    .font(NOTO_SANS_REGULAR)
    .default_font(DEFAULT_FONT)
    .window(window::Settings {
        size: Size::new(init_dims[0], init_dims[1]),
        min_size: Some(Size::new(960.0, 640.0)),
        maximized: true,
        ..window::Settings::default()
    })
    .run()
}

struct CachedGpuDocument {
    doc_id: u64,
    revision: u64,
    overview_width: u32,
    overview_height: u32,
    flat_rgba: Vec<u8>,
    checker_rgba: Vec<u8>,
    overview: Handle,
    selection_outline: Option<Handle>,
    mip_levels: Option<Arc<Vec<MipLevel>>>,
    tile_handles: TileHandleMap,
}

struct PainterApp {
    session: SharedSession,
    control_port: u16,
    control_server: Option<LiveControlServer>,
    snapshot: PainterSnapshot,
    gpu_cache: Option<CachedGpuDocument>,
    window_size: Size,
    open_menu_id: Option<String>,
    hovered_submenu_id: Option<String>,
    open_tool_flyout_id: Option<String>,
    status_message: Option<String>,
    panning: bool,
    painting: bool,
    eyedropping: bool,
    moving_layer: bool,
    drag_box: Option<(PainterTool, [f64; 2], [f64; 2])>,
    lasso_pts: Vec<[f64; 2]>,
    crop_draft: Option<[f64; 4]>,
    last_pointer: Option<Point>,
    last_doc_pointer: Option<[f64; 2]>,
}

impl PainterApp {
    fn boot(session: SharedSession, control_port: u16, init_dims: [f32; 2]) -> (Self, Task<PainterMsg>) {
        let mut cache = None;
        let snapshot = sync_snapshot_with_cache(&session, &mut cache, None, None, None, None);
        let control_server = LiveControlServer::start(control_port, Arc::clone(&session), Arc::new(|_| {})).ok();
        let status_message = control_server_status(control_port, control_server.is_some());
        let app = Self {
            session,
            control_port,
            control_server,
            snapshot,
            gpu_cache: cache,
            window_size: Size::new(init_dims[0], init_dims[1]),
            open_menu_id: None,
            hovered_submenu_id: None,
            open_tool_flyout_id: None,
            status_message,
            panning: false,
            painting: false,
            eyedropping: false,
            moving_layer: false,
            drag_box: None,
            lasso_pts: Vec::new(),
            crop_draft: None,
            last_pointer: None,
            last_doc_pointer: None,
        };
        (app, Task::none())
    }

    fn title(&self) -> String {
        self.snapshot.window_title()
    }

    fn theme(&self) -> Theme {
        ThemeTokens::from_mode(self.snapshot.theme).to_iced_theme()
    }

    fn subscription(&self) -> Subscription<PainterMsg> {
        Subscription::batch([
            window::resize_events().map(|(_, size)| PainterMsg::StageResized(size)),
            event::listen_with(|ev, _status, _id| match ev {
                Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                    Some(PainterMsg::KeyPressed { key, modifiers })
                }
                _ => None,
            }),
        ])
    }

    fn view(&self) -> Element<'_, PainterMsg> {
        let tokens = ThemeTokens::from_mode(self.snapshot.theme);
        let (doc_w, doc_h) = self
            .snapshot
            .active_doc
            .as_ref()
            .map_or((1.0f32, 1.0f32), |d| (d.width.max(1) as f32, d.height.max(1) as f32));
        let active_box = self.drag_box.map(|(_, a, b)| [a[0], a[1], b[0], b[1]]).or(self.crop_draft);
        let preview_rect_uv = active_box.map(|[x0, y0, x1, y1]| {
            [(x0 as f32) / doc_w, (y0 as f32) / doc_h, (x1 as f32) / doc_w, (y1 as f32) / doc_h]
        });
        let preview_poly_uv: Vec<[f32; 2]> =
            self.lasso_pts.iter().map(|&[x, y]| [(x as f32) / doc_w, (y as f32) / doc_h]).collect();

        let gpu = CanvasGpuView {
            mip_levels: self.gpu_cache.as_ref().and_then(|c| c.mip_levels.as_deref()).map(Vec::as_slice),
            tile_handles: self.gpu_cache.as_ref().map(|c| &c.tile_handles),
            preview_rect_uv,
            preview_poly_uv,
        };
        let ui = workspace_view(tokens, &self.snapshot, gpu, self.window_size);
        widget::container(ui).width(Length::Fill).height(Length::Fill).style(move |_| tokens.shell_style()).into()
    }

    fn update(&mut self, msg: PainterMsg) -> Task<PainterMsg> {
        let _ = &self.control_server;
        let _ = self.control_port;
        match msg {
            PainterMsg::Studio(ev) => self.handle_studio_event(ev),
            PainterMsg::StagePointer(ev) => self.handle_stage_pointer(ev),
            PainterMsg::KeyPressed { key, modifiers } => self.handle_key_shortcut(key, modifiers),
            PainterMsg::OpenPickedPath(Some(path)) => {
                self.exec("file.open", CommandInvocation::new("painter.doc.open", serde_json::json!({ "path": path })));
                Task::none()
            }
            PainterMsg::ExportPickedPath(Some(path)) => {
                self.exec(
                    "file.export",
                    CommandInvocation::new("painter.doc.export", serde_json::json!({ "path": path, "quality": 92 })),
                );
                Task::none()
            }
            PainterMsg::StageResized(size) => {
                self.window_size = size;
                Task::none()
            }
            PainterMsg::OpenPickedPath(None) | PainterMsg::ExportPickedPath(None) | PainterMsg::EngineWake => {
                self.refresh_snapshot();
                Task::none()
            }
        }
    }

    fn handle_stage_pointer(&mut self, ev: StagePointerEvent) -> Task<PainterMsg> {
        if self.open_menu_id.is_some() {
            if matches!(ev.kind, StagePointerKind::Pressed(_)) {
                self.open_menu_id = None;
                self.hovered_submenu_id = None;
                self.refresh_snapshot();
            }
            return Task::none();
        }
        match ev.kind {
            StagePointerKind::Pressed(btn) => self.on_stage_press(btn, ev),
            StagePointerKind::Moved => self.on_stage_move(ev),
            StagePointerKind::Released(btn) => self.on_stage_release(btn),
            StagePointerKind::Scrolled(delta) => self.handle_canvas_scroll(delta),
        }
    }

    fn on_stage_press(&mut self, btn: mouse::Button, ev: StagePointerEvent) -> Task<PainterMsg> {
        self.last_pointer = Some(ev.stage_pos);
        self.last_doc_pointer = Some(ev.doc_pos);
        if btn == mouse::Button::Middle
            || (btn == mouse::Button::Left && self.snapshot.active_tool == PainterTool::Hand)
        {
            self.panning = true;
            return Task::none();
        }
        if btn == mouse::Button::Right && self.snapshot.active_tool == PainterTool::Zoom {
            self.exec(
                "canvas.zoom",
                CommandInvocation::new("painter.view.zoomStep", serde_json::json!({ "delta": -120.0 })),
            );
            return Task::none();
        }
        if btn != mouse::Button::Left {
            return Task::none();
        }
        match self.snapshot.active_tool {
            PainterTool::Brush | PainterTool::Eraser => {
                self.painting = true;
                self.exec(
                    "canvas.stroke.begin",
                    CommandInvocation::new(
                        "painter.stroke.begin",
                        serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                    ),
                );
            }
            PainterTool::Move => {
                self.moving_layer = true;
                self.exec(
                    "canvas.move.begin",
                    CommandInvocation::new("painter.layer.moveBegin", serde_json::json!({})),
                );
            }
            PainterTool::MarqueeRect | PainterTool::Crop => {
                self.drag_box = Some((self.snapshot.active_tool, ev.doc_pos, ev.doc_pos));
                if self.snapshot.active_tool == PainterTool::Crop {
                    self.crop_draft = None;
                }
            }
            PainterTool::Lasso => {
                self.lasso_pts.clear();
                self.lasso_pts.push(ev.doc_pos);
            }
            PainterTool::FillBucket => {
                self.exec(
                    "canvas.fill",
                    CommandInvocation::new(
                        "painter.tool.fill",
                        serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                    ),
                );
            }
            PainterTool::Eyedropper => {
                self.eyedropping = true;
                self.exec(
                    "canvas.eyedrop",
                    CommandInvocation::new(
                        "painter.tool.eyedrop",
                        serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                    ),
                );
            }
            PainterTool::Zoom => {
                self.exec(
                    "canvas.zoom",
                    CommandInvocation::new("painter.view.zoomStep", serde_json::json!({ "delta": 120.0 })),
                );
            }
            _ => {}
        }
        Task::none()
    }

    fn on_stage_move(&mut self, ev: StagePointerEvent) -> Task<PainterMsg> {
        let prev_doc = self.last_doc_pointer.replace(ev.doc_pos);
        if let Some(prev) = self.last_pointer.replace(ev.stage_pos)
            && self.panning
        {
            let dx = ev.stage_pos.x - prev.x;
            let dy = ev.stage_pos.y - prev.y;
            if dx.abs() > 0.1 || dy.abs() > 0.1 {
                self.exec("pan", CommandInvocation::new("painter.view.pan", serde_json::json!({ "dx": dx, "dy": dy })));
            }
            return Task::none();
        }
        if self.painting {
            self.exec(
                "canvas.stroke.move",
                CommandInvocation::new(
                    "painter.stroke.move",
                    serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                ),
            );
        } else if self.moving_layer
            && let Some(prev) = prev_doc
        {
            let dx = ev.doc_pos[0] - prev[0];
            let dy = ev.doc_pos[1] - prev[1];
            if dx.abs() > 0.05 || dy.abs() > 0.05 {
                self.exec(
                    "canvas.move.step",
                    CommandInvocation::new("painter.layer.moveStep", serde_json::json!({ "dx": dx, "dy": dy })),
                );
            }
        } else if let Some((_, _, end)) = &mut self.drag_box {
            *end = ev.doc_pos;
        } else if !self.lasso_pts.is_empty() {
            let push = self
                .lasso_pts
                .last()
                .is_none_or(|&[lx, ly]| (ev.doc_pos[0] - lx).powi(2) + (ev.doc_pos[1] - ly).powi(2) >= 9.0);
            if push {
                self.lasso_pts.push(ev.doc_pos);
            }
        } else if self.eyedropping {
            self.exec(
                "canvas.eyedrop.drag",
                CommandInvocation::new(
                    "painter.tool.eyedrop",
                    serde_json::json!({ "x": ev.doc_pos[0], "y": ev.doc_pos[1] }),
                ),
            );
        }
        Task::none()
    }

    fn on_stage_release(&mut self, _btn: mouse::Button) -> Task<PainterMsg> {
        self.panning = false;
        self.eyedropping = false;
        if self.painting {
            self.painting = false;
            self.exec("canvas.stroke.end", CommandInvocation::new("painter.stroke.end", serde_json::json!({})));
        }
        if self.moving_layer {
            self.moving_layer = false;
            self.exec("canvas.move.end", CommandInvocation::new("painter.layer.moveEnd", serde_json::json!({})));
        }
        if let Some((tool, a, b)) = self.drag_box.take() {
            let bw = (b[0] - a[0]).abs();
            let bh = (b[1] - a[1]).abs();
            if bw >= 2.0 && bh >= 2.0 {
                if tool == PainterTool::Crop {
                    self.crop_draft = Some([a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]);
                } else {
                    self.exec(
                        "canvas.marquee",
                        CommandInvocation::new(
                            "painter.select.rect",
                            serde_json::json!({ "x0": a[0], "y0": a[1], "x1": b[0], "y1": b[1] }),
                        ),
                    );
                }
            } else if tool == PainterTool::MarqueeRect {
                self.exec(
                    "canvas.marquee.clear",
                    CommandInvocation::new("painter.select.deselect", serde_json::json!({})),
                );
            }
        }
        if !self.lasso_pts.is_empty() {
            let pts = std::mem::take(&mut self.lasso_pts);
            if pts.len() >= 3 {
                self.exec(
                    "canvas.lasso",
                    CommandInvocation::new("painter.select.lasso", serde_json::json!({ "points": pts })),
                );
            } else {
                self.exec(
                    "canvas.lasso.clear",
                    CommandInvocation::new("painter.select.deselect", serde_json::json!({})),
                );
            }
        }
        Task::none()
    }

    fn handle_key_shortcut(&mut self, key: keyboard::Key, modifiers: keyboard::Modifiers) -> Task<PainterMsg> {
        if let keyboard::Key::Named(named) = key {
            match named {
                keyboard::key::Named::Escape => {
                    if self.painting {
                        self.painting = false;
                        self.exec("key.escape", CommandInvocation::new("painter.stroke.cancel", serde_json::json!({})));
                        return Task::none();
                    }
                    if self.moving_layer {
                        self.moving_layer = false;
                        self.exec(
                            "key.escape.move",
                            CommandInvocation::new("painter.layer.moveCancel", serde_json::json!({})),
                        );
                        return Task::none();
                    }
                    if self.drag_box.is_some() || !self.lasso_pts.is_empty() || self.crop_draft.is_some() {
                        self.drag_box = None;
                        self.lasso_pts.clear();
                        self.crop_draft = None;
                        return Task::none();
                    }
                    if self.open_menu_id.is_some() {
                        self.open_menu_id = None;
                        self.hovered_submenu_id = None;
                        self.refresh_snapshot();
                    }
                    return Task::none();
                }
                keyboard::key::Named::Enter => {
                    if let Some([x0, y0, x1, y1]) = self.crop_draft.take() {
                        self.exec(
                            "crop.commit",
                            CommandInvocation::new(
                                "painter.doc.crop",
                                serde_json::json!({ "x0": x0, "y0": y0, "x1": x1, "y1": y1 }),
                            ),
                        );
                    }
                    return Task::none();
                }
                keyboard::key::Named::Delete | keyboard::key::Named::Backspace => {
                    if !self.snapshot.splash_open && self.snapshot.active_doc.as_ref().is_some_and(|d| d.has_selection)
                    {
                        self.exec("key.delete", CommandInvocation::new("painter.select.delete", serde_json::json!({})));
                    }
                    return Task::none();
                }
                _ => {}
            }
        }
        let has_doc = self.snapshot.active_doc.is_some();
        if let Some(cmd) = shortcut_command(&key, modifiers, has_doc, self.snapshot.splash_open) {
            if cmd.id == "painter.dialog.open" {
                return spawn_open_dialog_task();
            }
            if cmd.id == "painter.dialog.export" {
                return spawn_export_dialog_task();
            }
            if cmd.id == "painter.menu.saveStub" && self.active_doc_has_no_path() {
                return spawn_export_dialog_task();
            }
            self.exec("shortcut", cmd);
        }
        Task::none()
    }

    fn handle_canvas_scroll(&mut self, delta: mouse::ScrollDelta) -> Task<PainterMsg> {
        let y = match delta {
            mouse::ScrollDelta::Lines { y, .. } => y * 60.0,
            mouse::ScrollDelta::Pixels { y, .. } => y,
        };
        if y.abs() > 0.1 {
            self.exec(
                "canvas.zoom",
                CommandInvocation::new("painter.view.zoomStep", serde_json::json!({ "delta": y })),
            );
        }
        Task::none()
    }

    fn handle_studio_event(&mut self, ev: StudioEvent) -> Task<PainterMsg> {
        match ev {
            StudioEvent::ToggleMenu(id) => {
                self.hovered_submenu_id = None;
                self.open_menu_id = if self.open_menu_id.as_deref() == Some(&id) { None } else { Some(id) };
                self.refresh_snapshot();
                Task::none()
            }
            StudioEvent::CloseMenu => {
                self.open_menu_id = None;
                self.hovered_submenu_id = None;
                self.refresh_snapshot();
                Task::none()
            }
            StudioEvent::HoverSubmenu(sub) => {
                self.hovered_submenu_id = sub;
                self.refresh_snapshot();
                Task::none()
            }
            StudioEvent::RunCommand { command_id, params } => {
                self.open_menu_id = None;
                self.hovered_submenu_id = None;
                if command_id == "painter.dialog.open" {
                    return spawn_open_dialog_task();
                }
                if command_id == "painter.dialog.export" {
                    return spawn_export_dialog_task();
                }
                if command_id == "painter.menu.saveStub" && self.active_doc_has_no_path() {
                    return spawn_export_dialog_task();
                }
                if command_id == "painter.session.commit" {
                    if let Some([x0, y0, x1, y1]) = self.crop_draft.take() {
                        self.exec(
                            "crop.commit",
                            CommandInvocation::new(
                                "painter.doc.crop",
                                serde_json::json!({ "x0": x0, "y0": y0, "x1": x1, "y1": y1 }),
                            ),
                        );
                    }
                    return Task::none();
                }
                if command_id == "painter.session.cancel" {
                    self.crop_draft = None;
                    self.drag_box = None;
                    self.lasso_pts.clear();
                    self.refresh_snapshot();
                    return Task::none();
                }
                self.exec("menu.or.bar", CommandInvocation::new(command_id, params));
                Task::none()
            }
            StudioEvent::SelectTool(id) => {
                self.open_menu_id = None;
                self.open_tool_flyout_id = None;
                if self.painting {
                    self.painting = false;
                    self.exec(
                        "tool_rail.cancel",
                        CommandInvocation::new("painter.stroke.cancel", serde_json::json!({})),
                    );
                }
                if self.moving_layer {
                    self.moving_layer = false;
                    self.exec(
                        "tool_rail.move_cancel",
                        CommandInvocation::new("painter.layer.moveCancel", serde_json::json!({})),
                    );
                }
                self.drag_box = None;
                self.lasso_pts.clear();
                self.crop_draft = None;
                self.eyedropping = false;
                self.eyedropping = false;
                self.exec(
                    "tool_rail",
                    CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": id })),
                );
                Task::none()
            }
            StudioEvent::ToggleToolFlyout(id) => {
                self.open_tool_flyout_id = id;
                self.refresh_snapshot();
                Task::none()
            }
            StudioEvent::ToggleRailColumns => {
                self.exec(
                    "tool_rail.cols",
                    CommandInvocation::new("painter.tool.toggleTwoColumn", serde_json::json!({})),
                );
                Task::none()
            }
            StudioEvent::SwapColors => {
                self.exec("swatches.swap", CommandInvocation::new("painter.colors.swap", serde_json::json!({})));
                Task::none()
            }
            StudioEvent::ResetColors => {
                self.exec("swatches.reset", CommandInvocation::new("painter.colors.reset", serde_json::json!({})));
                Task::none()
            }
            StudioEvent::SetColorRgba { target_bg, color, hue_deg } => {
                let mut params = serde_json::json!({
                    "color": [color.r, color.g, color.b, color.a],
                    "target": if target_bg { "bg" } else { "fg" },
                });
                if let Some(h) = hue_deg
                    && let Some(obj) = params.as_object_mut()
                {
                    obj.insert("hue_deg".to_string(), serde_json::json!(h));
                }
                self.exec("color.picker", CommandInvocation::new("painter.colors.set", params));
                Task::none()
            }
            StudioEvent::SelectSwatch(color) => {
                self.exec(
                    "swatches.pick",
                    CommandInvocation::new(
                        "painter.colors.set",
                        serde_json::json!({ "color": [color.r, color.g, color.b, color.a] }),
                    ),
                );
                Task::none()
            }
            StudioEvent::AddSwatch => {
                self.exec("swatches.add", CommandInvocation::new("painter.swatches.add", serde_json::json!({})));
                Task::none()
            }
            StudioEvent::ToggleQuickMask => {
                self.exec(
                    "tool_rail.qmask",
                    CommandInvocation::new("painter.view.toggleQuickMask", serde_json::json!({})),
                );
                Task::none()
            }
            StudioEvent::CycleScreenMode => {
                self.exec(
                    "tool_rail.screen",
                    CommandInvocation::new("painter.view.cycleScreenMode", serde_json::json!({})),
                );
                Task::none()
            }
            StudioEvent::SelectSidebarTab { group_id, tab_index } => {
                self.exec(
                    "sidebar.tab",
                    CommandInvocation::new(
                        "painter.view.selectSidebarTab",
                        serde_json::json!({ "group_id": group_id, "tab_index": tab_index }),
                    ),
                );
                Task::none()
            }
            StudioEvent::ToggleSidebarFlyout(id) => {
                self.exec(
                    "sidebar.flyout",
                    CommandInvocation::new("painter.view.toggleSidebarFlyout", serde_json::json!({ "id": id })),
                );
                Task::none()
            }
            StudioEvent::CloseSidebarFlyout => {
                self.exec(
                    "sidebar.flyout.close",
                    CommandInvocation::new("painter.view.toggleSidebarFlyout", serde_json::json!({})),
                );
                Task::none()
            }
            StudioEvent::OpenSplashPreset { width, height, title } => {
                self.exec(
                    "splash.preset",
                    CommandInvocation::new(
                        "painter.doc.new",
                        serde_json::json!({ "width": width, "height": height, "title": title }),
                    ),
                );
                Task::none()
            }
            StudioEvent::OpenRecentFile(path) => {
                if Path::new(&path).is_file() {
                    self.exec(
                        "splash.recent",
                        CommandInvocation::new("painter.doc.open", serde_json::json!({ "path": path })),
                    );
                } else {
                    self.status_message = Some(format!("Missing recent file: {path}"));
                    self.refresh_snapshot();
                }
                Task::none()
            }
            StudioEvent::NewDocumentRequest => {
                self.exec(
                    "splash.new",
                    CommandInvocation::new(
                        "painter.doc.new",
                        serde_json::json!({ "width": 1920, "height": 1080, "title": "Untitled Canvas" }),
                    ),
                );
                Task::none()
            }
            StudioEvent::OpenFileRequest => spawn_open_dialog_task(),
            StudioEvent::ShowHome => {
                self.exec("options.home", CommandInvocation::new("painter.doc.openSplash", serde_json::json!({})));
                Task::none()
            }
            StudioEvent::SelectLayer(id) => {
                self.exec(
                    "layers.select",
                    CommandInvocation::new("painter.layer.select", serde_json::json!({ "id": id })),
                );
                Task::none()
            }
            StudioEvent::ToggleLayerVisibility(id) => {
                self.exec(
                    "layers.vis",
                    CommandInvocation::new("painter.layer.setVisibility", serde_json::json!({ "id": id })),
                );
                Task::none()
            }
            StudioEvent::AddLayer => {
                self.exec("layers.add", CommandInvocation::new("painter.layer.add", serde_json::json!({})));
                Task::none()
            }
            StudioEvent::DeleteLayer(id) => {
                self.exec(
                    "layers.delete",
                    CommandInvocation::new("painter.layer.delete", serde_json::json!({ "id": id })),
                );
                Task::none()
            }
            StudioEvent::CycleLayerBlend(delta) => {
                self.cycle_active_layer_blend(delta);
                Task::none()
            }
            StudioEvent::StepLayerOpacity(delta) => {
                self.step_active_layer_opacity(delta);
                Task::none()
            }
        }
    }

    fn active_doc_has_no_path(&self) -> bool {
        self.snapshot.active_doc.as_ref().is_some_and(|d| d.file_path.is_none())
    }

    fn cycle_active_layer_blend(&mut self, delta: i8) {
        let next_key = if let Ok(g) = self.session.lock()
            && let Ok(docs) = g.slot::<PainterDocumentSlot>()
            && let Some(doc) = docs.active_doc()
            && let Some(layer) = doc.active_layer()
        {
            let modes = BlendMode::all();
            let cur_idx = modes.iter().position(|&m| m == layer.blend).unwrap_or(0) as isize;
            let len = modes.len() as isize;
            let next_idx = ((cur_idx + isize::from(delta)).rem_euclid(len)) as usize;
            Some(modes[next_idx].key().to_string())
        } else {
            None
        };
        if let Some(blend) = next_key {
            self.exec(
                "layers.blend",
                CommandInvocation::new("painter.layer.setBlend", serde_json::json!({ "blend": blend })),
            );
        }
    }

    fn step_active_layer_opacity(&mut self, delta: f32) {
        let next_op = if let Ok(g) = self.session.lock()
            && let Ok(docs) = g.slot::<PainterDocumentSlot>()
            && let Some(doc) = docs.active_doc()
            && let Some(layer) = doc.active_layer()
        {
            Some((layer.opacity + delta).clamp(0.0, 1.0))
        } else {
            None
        };
        if let Some(opacity) = next_op {
            self.exec(
                "layers.opacity",
                CommandInvocation::new("painter.layer.setOpacity", serde_json::json!({ "opacity": opacity })),
            );
        }
    }

    fn exec(&mut self, control_id: &str, cmd: CommandInvocation) {
        if let Ok(mut guard) = self.session.lock() {
            let src = CommandSource::Gui { window_id: "win:1".to_string(), control_id: control_id.to_string() };
            if let Err(err) = guard.execute_from(src, cmd) {
                self.status_message = Some(err.to_string());
            } else {
                self.status_message = None;
            }
        }
        self.refresh_snapshot();
    }

    fn refresh_snapshot(&mut self) {
        self.snapshot = sync_snapshot_with_cache(
            &self.session,
            &mut self.gpu_cache,
            self.open_menu_id.clone(),
            self.hovered_submenu_id.clone(),
            self.open_tool_flyout_id.clone(),
            self.status_message.clone(),
        );
    }
}

fn spawn_open_dialog_task() -> Task<PainterMsg> {
    Task::perform(
        async {
            rfd::FileDialog::new()
                .add_filter(
                    "OpenRaster & Images",
                    &["ora", "png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "gif", "avif", "heic", "icns", "ico"],
                )
                .pick_file()
                .map(|p| p.to_string_lossy().into_owned())
        },
        PainterMsg::OpenPickedPath,
    )
}

fn spawn_export_dialog_task() -> Task<PainterMsg> {
    Task::perform(
        async {
            rfd::FileDialog::new()
                .set_file_name("artwork.ora")
                .add_filter("OpenRaster Multi-Layer (.ora)", &["ora"])
                .add_filter("PNG Image (.png)", &["png"])
                .add_filter("JPEG Image (.jpg)", &["jpg", "jpeg"])
                .add_filter("WebP Image (.webp)", &["webp"])
                .add_filter("TIFF / BMP", &["tiff", "tif", "bmp"])
                .save_file()
                .map(|p| p.to_string_lossy().into_owned())
        },
        PainterMsg::ExportPickedPath,
    )
}

fn control_server_status(port: u16, running: bool) -> Option<String> {
    if running { None } else { Some(format!("Live RPC port {port} busy (running GUI locally)")) }
}

fn sync_snapshot_with_cache(
    session: &SharedSession,
    gpu_cache: &mut Option<CachedGpuDocument>,
    open_menu_id: Option<String>,
    hovered_submenu_id: Option<String>,
    open_tool_flyout_id: Option<String>,
    status_message: Option<String>,
) -> PainterSnapshot {
    let Ok(guard) = session.lock() else {
        return PainterSnapshot::default();
    };
    let mut snap =
        PainterSnapshot::from_session(&guard, open_menu_id, hovered_submenu_id, open_tool_flyout_id, status_message);
    if snap.splash_open {
        *gpu_cache = None;
        return snap;
    }
    if let Ok(docs) = guard.slot::<PainterDocumentSlot>()
        && let Some(doc) = docs.active_doc()
    {
        let ws_dirty = guard
            .slot::<PainterState>()
            .ok()
            .filter(|ws| ws.last_dirty_doc_id == doc.id && ws.last_dirty_revision == doc.revision)
            .and_then(|ws| ws.last_dirty_rect);

        let cache_hit = gpu_cache.as_ref().is_some_and(|c| c.doc_id == doc.id && c.revision == doc.revision);
        if !cache_hit {
            let can_patch = matches!(
                (gpu_cache.as_mut(), ws_dirty),
                (Some(c), Some(_))
                    if c.doc_id == doc.id
                        && c.mip_levels.is_none()
                        && c.overview_width == doc.size.width
                        && c.overview_height == doc.size.height
            );
            if can_patch && let (Some(c), Some(rect)) = (gpu_cache.as_mut(), ws_dirty) {
                flatten_document_region(doc, rect, &mut c.flat_rgba);
                blend_checker_region(&c.flat_rgba, c.overview_width, c.overview_height, rect, &mut c.checker_rgba);
                c.overview = Handle::from_rgba(c.overview_width, c.overview_height, c.checker_rgba.clone());
                c.revision = doc.revision;
            } else {
                *gpu_cache = Some(build_cached_gpu_doc(doc));
            }
        }
        if let Some(c) = gpu_cache.as_ref() {
            snap.overview_handle = Some(c.overview.clone());
            snap.overview_width = c.overview_width;
            snap.overview_height = c.overview_height;
            snap.selection_outline = c.selection_outline.clone();
        }
    } else {
        *gpu_cache = None;
    }
    snap
}

fn shortcut_command(
    key: &keyboard::Key,
    mods: keyboard::Modifiers,
    has_doc: bool,
    splash_open: bool,
) -> Option<CommandInvocation> {
    let ch = match key.as_ref() {
        keyboard::Key::Character(c) => c.to_ascii_lowercase(),
        _ => return None,
    };
    if mods.command() {
        return match ch.as_str() {
            "n" => Some(CommandInvocation::new(
                "painter.doc.new",
                serde_json::json!({ "width": 1920, "height": 1080, "title": "Untitled Canvas" }),
            )),
            "o" => Some(CommandInvocation::new("painter.dialog.open", serde_json::json!({}))),
            "s" if has_doc && mods.shift() => {
                Some(CommandInvocation::new("painter.dialog.export", serde_json::json!({})))
            }
            "s" if has_doc => Some(CommandInvocation::new("painter.menu.saveStub", serde_json::json!({}))),
            "z" if mods.shift() => Some(CommandInvocation::new("engine.history.redo", serde_json::json!({}))),
            "z" => Some(CommandInvocation::new("engine.history.undo", serde_json::json!({}))),
            "y" => Some(CommandInvocation::new("engine.history.redo", serde_json::json!({}))),
            "+" | "=" if has_doc => {
                Some(CommandInvocation::new("painter.view.zoomStep", serde_json::json!({ "delta": 120.0 })))
            }
            "-" if has_doc => {
                Some(CommandInvocation::new("painter.view.zoomStep", serde_json::json!({ "delta": -120.0 })))
            }
            "0" if has_doc => {
                Some(CommandInvocation::new("painter.view.zoomReset", serde_json::json!({ "fit": true })))
            }
            "1" if has_doc => {
                Some(CommandInvocation::new("painter.view.zoomReset", serde_json::json!({ "fit": false })))
            }
            "a" if has_doc => Some(CommandInvocation::new("painter.select.all", serde_json::json!({}))),
            "d" if has_doc => Some(CommandInvocation::new("painter.select.deselect", serde_json::json!({}))),
            "i" if has_doc && mods.shift() => {
                Some(CommandInvocation::new("painter.select.invert", serde_json::json!({})))
            }
            "c" if has_doc => Some(CommandInvocation::new("painter.edit.copy", serde_json::json!({}))),
            "x" if has_doc => Some(CommandInvocation::new("painter.edit.cut", serde_json::json!({}))),
            "v" if has_doc => Some(CommandInvocation::new("painter.edit.paste", serde_json::json!({}))),
            _ => None,
        };
    }
    if splash_open || mods.alt() {
        return None;
    }
    match ch.as_str() {
        "[" => Some(CommandInvocation::new("painter.brush.set", serde_json::json!({ "delta_size": -4.0 }))),
        "]" => Some(CommandInvocation::new("painter.brush.set", serde_json::json!({ "delta_size": 4.0 }))),
        "x" => Some(CommandInvocation::new("painter.colors.swap", serde_json::json!({}))),
        "d" => Some(CommandInvocation::new("painter.colors.reset", serde_json::json!({}))),
        "v" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "move" }))),
        "m" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "marquee_rect" }))),
        "l" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "lasso" }))),
        "c" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "crop" }))),
        "b" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "brush" }))),
        "e" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "eraser" }))),
        "g" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "fill_bucket" }))),
        "i" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "eyedropper" }))),
        "h" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "hand" }))),
        "z" => Some(CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "zoom" }))),
        _ => None,
    }
}

fn build_cached_gpu_doc(doc: &PainterDocument) -> CachedGpuDocument {
    let composed = build_document_composite(doc);
    let mut checker = vec![0u8; composed.overview_rgba8.len()];
    let full = PixelRect { x0: 0, y0: 0, x1: composed.overview_width as i32, y1: composed.overview_height as i32 };
    blend_checker_region(
        &composed.overview_rgba8,
        composed.overview_width,
        composed.overview_height,
        full,
        &mut checker,
    );
    let overview = Handle::from_rgba(composed.overview_width, composed.overview_height, checker.clone());
    let selection_outline = doc
        .selection
        .as_ref()
        .and_then(|sel| sel.build_outline_rgba8(doc.size))
        .map(|buf| Handle::from_rgba(doc.size.width, doc.size.height, buf));
    CachedGpuDocument {
        doc_id: doc.id,
        revision: doc.revision,
        overview_width: composed.overview_width,
        overview_height: composed.overview_height,
        flat_rgba: composed.rgba8.as_ref().clone(),
        checker_rgba: checker,
        overview,
        selection_outline,
        mip_levels: composed.pyramid,
        tile_handles: BTreeMap::new(),
    }
}

/// Blends transparent alpha over a subtle neutral Studio checkerboard ONLY for GPU preview.
fn blend_checker_region(rgba: &[u8], width: u32, height: u32, region: PixelRect, out: &mut [u8]) {
    let clipped = region.intersect(&PixelRect { x0: 0, y0: 0, x1: width as i32, y1: height as i32 });
    let expected = (width as usize).saturating_mul(height as usize).saturating_mul(4);
    if clipped.is_empty() || rgba.len() < expected || out.len() < expected {
        return;
    }
    for wy in clipped.y0..clipped.y1 {
        let row = (wy as usize) * (width as usize);
        let cy = ((wy as u32) / 12) & 1;
        for wx in clipped.x0..clipped.x1 {
            let i = (row + wx as usize) * 4;
            let a = rgba[i + 3];
            if a == 255 {
                out[i..i + 4].copy_from_slice(&rgba[i..i + 4]);
                continue;
            }
            let bg: u16 = if (((wx as u32) / 12) & 1) == cy { 46 } else { 58 };
            let alpha = u16::from(a);
            let inv = 255 - alpha;
            out[i] = ((u16::from(rgba[i]) * alpha + bg * inv + 127) / 255) as u8;
            out[i + 1] = ((u16::from(rgba[i + 1]) * alpha + bg * inv + 127) / 255) as u8;
            out[i + 2] = ((u16::from(rgba[i + 2]) * alpha + bg * inv + 127) / 255) as u8;
            out[i + 3] = 255;
        }
    }
}

#[cfg(test)]
mod tests {
    use photon_cz_engine::{CommandInvocation, CoreSession, painter_install};
    use serde_json::json;

    use crate::snapshot::PainterSnapshot;

    #[test]
    fn painter_snapshot_projects_startup_and_new_doc() -> photon_cz_engine::Result<()> {
        let mut s = CoreSession::from_install(painter_install());
        let snap = PainterSnapshot::from_session(&s, None, None, None, None);
        assert!(snap.splash_open);
        assert_eq!(snap.menu_bar.menus.len(), 9);

        s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 1280, "height": 720, "title": "Art" })))?;
        let snap2 = PainterSnapshot::from_session(&s, None, None, None, None);
        assert!(!snap2.splash_open);
        assert_eq!(snap2.active_doc.as_ref().map(|d| d.width), Some(1280));
        assert!(snap2.right_sidebar.expanded_groups[0].tabs[0].color_panel.is_some());
        assert_eq!(
            snap2.right_sidebar.expanded_groups[0].tabs[1].swatches_panel.as_ref().map(|p| p.swatches.len()),
            Some(24)
        );
        assert_eq!(snap2.right_sidebar.expanded_groups[1].tabs[0].layers_panel.as_ref().map(|p| p.rows.len()), Some(1));
        assert!(snap2.options_bar.controls.len() >= 4);
        Ok(())
    }
}

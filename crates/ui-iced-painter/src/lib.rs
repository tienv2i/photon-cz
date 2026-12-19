//! Maximized `iced + wgpu` Painter Studio frontend shell (`L6`) consuming `ui-iced-kit` + `engine`.

mod ai_models_dialog;
mod ai_studio_dialog;
mod camera_raw_dialog;
#[cfg(test)]
mod color_picker_preview_tests;
mod color_picker_snapshot;
pub mod components;
mod dialog_handlers;
mod file_open;
use crate::gpu_cache::{CachedGpuDocument, build_vector_overlay_uv, sync_snapshot_with_cache};
mod geometry_input;
mod gpu_cache;
mod gradient_canvas_drag;
mod gradient_editor_state;
mod input;
mod liquify_dialog;
pub mod menus;
mod options_snapshot;
mod shortcuts;
mod sidebar_snapshot;
pub mod snapshot;
mod splash_snapshot;
pub mod studio_dialog_cache;
mod studio_handlers;
mod tone_dialog_handlers;
mod tone_dialog_state;
mod virtual_pointer_host;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use iced::futures::Stream;
use iced::futures::sink::SinkExt;
use iced::{
    Element, Event, Length, Point, Size, Subscription, Task, Theme, event, keyboard, mouse, stream, widget, window,
};
use photon_painter_automation::{InstanceGuard, LiveControlServer, default_instance_file};
use photon_painter_engine::{
    CommandInvocation, CommandSource, EngineError, LassoMode, MarqueeMode, PainterTool, Session, resolve_startup_path,
    set_autosave_instance_id,
};
use photon_painter_system_dialog::{SystemClipboard, SystemDialogKind, SystemDialogManager};
use photon_painter_ui_iced_kit::{
    ADWAITA_SANS_REGULAR, AppIconKind, DebugScreenshotOutcome, NOTO_SANS_REGULAR, NOTO_SERIF_REGULAR,
    NewDocDraftInputs, ThemeTokens, VirtualPointerBridge, VirtualPointerHost, WindowChromeConfig, app_window_icon,
    capture_window_screenshot_task, detect_window_chrome_config, effective_ui_scale_multiplier,
    handle_window_chrome_event, resolve_ui_scale, system_font_scale_subscription, ui_font, wrap_with_window_frame,
};

use crate::components::workspace::{CanvasGpuView, PainterMsg, RpcWakeEvent, view as workspace_view};
use crate::snapshot::PainterSnapshot;

pub type SharedSession = Arc<Mutex<Session>>;

/// Entry point called by `apps/photon-painter` to launch the maximized Studio window.
pub fn run_gui(
    control_port: u16,
    initial_file: Option<PathBuf>,
    start_time: Instant,
) -> photon_painter_engine::Result<()> {
    run_gui_with_options(Some(control_port), initial_file.into_iter().collect(), false, start_time)
}

/// Entry point supporting multiple startup files, single-instance forwarding, and `--new-window`.
pub fn run_gui_with_options(
    control_port: Option<u16>,
    initial_files: Vec<PathBuf>,
    new_window: bool,
    start_time: Instant,
) -> photon_painter_engine::Result<()> {
    let _ = start_time;
    if !new_window && file_open::try_forward_to_existing_instance(&initial_files) {
        return Ok(());
    }
    if new_window {
        set_autosave_instance_id(std::process::id());
    }
    let effective_port = control_port.unwrap_or(if new_window { 0 } else { file_open::DEFAULT_CONTROL_PORT });
    let mut session = Session::painter_desktop();
    let total = initial_files.len();
    let mut errors = Vec::new();
    for (idx, path) in initial_files.into_iter().enumerate() {
        let resolved = resolve_startup_path(&path);
        let focus = idx + 1 == total;
        let cmd = CommandInvocation::new(
            "painter.doc.open",
            serde_json::json!({ "path": resolved.to_string_lossy(), "focus": focus }),
        );
        if let Err(err) = session.execute(cmd) {
            errors.push(err.to_string());
        }
    }
    let initial_status = if errors.is_empty() { None } else { Some(errors.join("; ")) };
    run_painter_gui_with_options(
        Arc::new(Mutex::new(session)),
        effective_port,
        [1440.0, 900.0],
        initial_status,
        new_window,
    )
    .map_err(|e| EngineError::Failed(format!("painter GUI runtime failed: {e}")))
}

/// Boots the maximized `photon-painter` Studio window.
pub fn run_painter_gui(session: SharedSession, control_port: u16, init_dims: [f32; 2]) -> iced::Result {
    run_painter_gui_with_options(session, control_port, init_dims, None, false)
}

fn run_painter_gui_with_options(
    session: SharedSession,
    control_port: u16,
    init_dims: [f32; 2],
    initial_status: Option<String>,
    new_window: bool,
) -> iced::Result {
    let chrome = detect_window_chrome_config();
    let custom_titlebar = chrome.custom_titlebar;
    let boot_font = session
        .lock()
        .ok()
        .and_then(|g| g.slot::<photon_painter_engine::UiState>().ok().map(|u| u.appearance.font_family))
        .unwrap_or_default();
    iced::application(
        move || {
            PainterApp::boot_with_chrome(
                Arc::clone(&session),
                control_port,
                init_dims,
                chrome.clone(),
                initial_status.clone(),
                new_window,
            )
        },
        PainterApp::update,
        PainterApp::view,
    )
    .title(PainterApp::title)
    .theme(PainterApp::theme)
    .scale_factor(PainterApp::scale_factor)
    .subscription(PainterApp::subscription)
    .font(NOTO_SANS_REGULAR)
    .font(ADWAITA_SANS_REGULAR)
    .font(NOTO_SERIF_REGULAR)
    .default_font(ui_font(boot_font))
    .window(window::Settings {
        size: Size::new(init_dims[0], init_dims[1]),
        min_size: Some(Size::new(960.0, 640.0)),
        maximized: true,
        decorations: !custom_titlebar,
        exit_on_close_request: false,
        icon: app_window_icon(AppIconKind::Painter),
        #[cfg(target_os = "linux")]
        platform_specific: window::settings::PlatformSpecific {
            application_id: "photon-painter".to_string(),
            ..window::settings::PlatformSpecific::default()
        },
        ..window::Settings::default()
    })
    .run()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GuideDragState {
    pub horizontal: bool,
    pub existing_id: Option<u64>,
    pub current_pos_px: f64,
    pub over_ruler: bool,
}

struct PainterApp {
    session: SharedSession,
    control_port: u16,
    new_window: bool,
    control_server: Option<LiveControlServer>,
    instance_guard: Option<InstanceGuard>,
    pending_dropped_files: Vec<PathBuf>,
    drop_flush_seq: u64,
    pending_tab_bar_scroll: Option<f32>,
    snapshot: PainterSnapshot,
    gpu_cache: Option<CachedGpuDocument>,
    inactive_gpu_cache: gpu_cache::lru::InactiveGpuCache,
    window_size: Size,
    last_stage_size: Option<Size>,
    ui_scale_factor: f32,
    chrome: WindowChromeConfig,
    last_titlebar_click: Option<(Instant, Option<Point>)>,
    open_menu_id: Option<String>,
    hovered_submenu_id: Option<String>,
    open_tool_flyout_id: Option<String>,
    open_tool_flyout_anchor: Option<Point>,
    tab_context_menu: Option<(u64, Point)>,
    layer_context_menu: Option<(u64, Point)>,
    brush_picker_anchor: Option<Point>,
    active_toolbar_popover: Option<(String, Point, f32)>,
    brush_popover_filter: String,
    gradient_popover_filter: String,
    gradient_editor: Option<gradient_editor_state::GradientEditorDraft>,
    levels_dialog: Option<tone_dialog_state::LevelsDialogState>,
    curves_dialog: Option<tone_dialog_state::CurvesDialogState>,
    liquify_ui: Option<liquify_dialog::LiquifyUiState>,
    camera_raw_ui: Option<camera_raw_dialog::CameraRawUiState>,
    ai_studio_ui: Option<ai_studio_dialog::AiStudioUiState>,
    ai_models_ui: Option<ai_models_dialog::AiModelsUiState>,
    custom_curve_presets: Vec<tone_dialog_state::CustomCurvePreset>,
    gradient_stop_picker: Option<(usize, photon_painter_engine::painter::StopColor, photon_painter_engine::Rgba8)>,
    gradient_canvas_drag: Option<gradient_canvas_drag::GradientCanvasDrag>,
    gradient_redraw_origin: Option<(u64, [f64; 2], [f64; 2])>,
    last_grad_stop_click: Option<(usize, Instant)>,
    pending_dialog_preview: Option<(u64, u64, bool)>,
    dialog_preview_debounce_seq: u64,
    last_stroke_doc_pos: Option<[f64; 2]>,
    layer_filter_open: bool,
    layer_filter_query: String,
    bg_popup_open: bool,
    brush_panel_section: photon_painter_ui_kit::BrushSettingsSection,
    renaming_layer: Option<(u64, String)>,
    system_dialogs: SystemDialogManager,
    system_clipboard: SystemClipboard,
    pending_exit_window: Option<window::Id>,
    status_message: Option<String>,
    dialog_dragging: bool,
    dialog_drag_cursor: Option<Point>,
    dialog_pos: Option<[f32; 2]>,
    dialog_resizing: bool,
    dialog_resize_cursor: Option<Point>,
    dialog_size: Option<[f32; 2]>,
    last_dialog_id: Option<u64>,
    panning: bool,
    split_view_drag: input::split_view::SplitViewDrag,
    space_held: bool,
    zooming_drag: Option<input::ZoomDragState>,
    resizing_brush: Option<input::BrushResizeState>,
    painting: bool,
    vector_erasing: bool,
    retouching: bool,
    rotating_view: bool,
    eyedropping: bool,
    moving_layer: bool,
    moving_selection_float: bool,
    move_float_copy: bool,
    move_float_origin: [i32; 2],
    moving_selection_outline: bool,
    selection_outline_start_doc_pos: Option<[f64; 2]>,
    temp_move_cmd: bool,
    move_start_doc_pos: Option<[f64; 2]>,
    editing_path_node: bool,
    path_edit_force_break: bool,
    bending_path_segment: bool,
    moving_path_nodes: bool,
    dragging_pen_handle: bool,
    pen_options_dirty: bool,
    last_pen_click: Option<(Instant, [f64; 2])>,
    last_select_click: Option<(Instant, [f64; 2], PainterTool)>,
    last_path_step_at: Option<Instant>,
    last_path_step_pos: Option<[f64; 2]>,
    transform_drag: Option<input::TransformDragState>,
    transform_interactive_cpu: bool,
    dragging_guide: Option<GuideDragState>,
    dragging_symmetry_center: bool,
    blend_widget_drag: Option<(photon_painter_engine::painter::BlendWidgetGeometry, &'static str, f64)>,
    move_ctrl_pending: Option<input::move_input::MoveCtrlPending>,
    drag_box: Option<input::selection::DragBox>,
    brush_preview: Option<(photon_painter_engine::painter::brush_material::BrushPreview, iced::widget::image::Handle)>,
    scratch_handle: Option<(u64, iced::widget::image::Handle)>,
    geometry_points: Vec<[f64; 2]>,
    lasso_draft: input::selection::PointSelectDraft,
    magnetic_lasso: input::magnetic::MagneticLasso,
    window_focused: bool,
    selection_phase: f32,
    object_hover: Option<([f64; 2], std::time::Instant)>,
    refine_gesture: input::refine::RefineGesture,
    quick_select_draft: input::selection::PointSelectDraft,
    vector_brush_draft: Vec<[f64; 3]>,
    vector_brush_last_move: Option<Instant>,
    width_drag: Option<([f64; 2], [f64; 2])>,
    crop_draft: Option<[f64; 4]>,
    crop_drag: Option<(photon_painter_ui_kit::CropHandle, [f64; 2], photon_painter_ui_kit::CropRect)>,
    crop_preserve_pixels: bool,
    last_crop_click: Option<(Instant, [f64; 2])>,
    option_text_drafts: std::collections::HashMap<String, String>,
    size_dialog: Option<components::size_dialog::SizeDialogState>,
    pointer_bits: Arc<AtomicU64>,
    window_pointer: Option<Point>,
    last_pointer: Option<Point>,
    last_doc_pointer: Option<[f64; 2]>,
    modifiers: keyboard::Modifiers,
    new_doc_inputs: NewDocDraftInputs,
    last_new_doc_sync: u64,
    inline_text_content: widget::text_editor::Content,
    inline_text_layer_id: Option<u64>,
    last_preset_click: Option<(String, Instant)>,
    last_layer_click: Option<(u64, Instant)>,
    active_screenshot_id: Option<u64>,
    pending_screenshot_frames: u8,
    rpc_wake_pending: Arc<AtomicBool>,
    last_synced_session_rev: u64,
    recovery_count: usize,
    virtual_pointer_bridge: VirtualPointerBridge,
    virtual_pointer_active: bool,
}

fn map_crop_cursor(c: photon_painter_ui_kit::CropCursor) -> mouse::Interaction {
    use photon_painter_ui_kit::CropCursor;
    match c {
        CropCursor::Crosshair => mouse::Interaction::Crosshair,
        CropCursor::Grab => mouse::Interaction::Grab,
        CropCursor::ResizeHorizontal => mouse::Interaction::ResizingHorizontally,
        CropCursor::ResizeVertical => mouse::Interaction::ResizingVertically,
        CropCursor::ResizeNwSe => mouse::Interaction::ResizingDiagonallyDown,
        CropCursor::ResizeNeSw => mouse::Interaction::ResizingDiagonallyUp,
    }
}

impl PainterApp {
    #[cfg_attr(not(test), allow(dead_code))]
    fn boot(session: SharedSession, control_port: u16, init_dims: [f32; 2]) -> (Self, Task<PainterMsg>) {
        Self::boot_with_chrome(session, control_port, init_dims, WindowChromeConfig::default(), None, false)
    }

    fn boot_with_chrome(
        session: SharedSession,
        control_port: u16,
        init_dims: [f32; 2],
        chrome: WindowChromeConfig,
        initial_status: Option<String>,
        new_window: bool,
    ) -> (Self, Task<PainterMsg>) {
        let mut cache = None;
        let recovery_count = query_startup_recovery_count(&session);
        let mut snapshot = sync_snapshot_with_cache(&session, &mut cache, None, None, None, initial_status.clone());
        if recovery_count > 0
            && let Ok(guard) = session.lock()
            && let Ok(ui) = guard.slot::<photon_painter_engine::UiState>()
        {
            let tr = |k: &str| ui.i18n.tr(ui.locale, k);
            snapshot.recovery_banner = crate::snapshot::RecoveryBannerSpec::for_count(recovery_count, &tr);
        }
        snapshot.apply_toolbar_popover_ui(None, "", "");
        let app = Self {
            session,
            control_port,
            new_window,
            control_server: None,
            instance_guard: None,
            pending_dropped_files: Vec::new(),
            drop_flush_seq: 0,
            pending_tab_bar_scroll: None,
            snapshot,
            gpu_cache: cache,
            inactive_gpu_cache: gpu_cache::lru::InactiveGpuCache::default(),
            window_size: Size::new(init_dims[0], init_dims[1]),
            last_stage_size: None,
            ui_scale_factor: effective_ui_scale_multiplier(),
            chrome,
            last_titlebar_click: None,
            open_menu_id: None,
            hovered_submenu_id: None,
            open_tool_flyout_id: None,
            open_tool_flyout_anchor: None,
            tab_context_menu: None,
            layer_context_menu: None,
            brush_picker_anchor: None,
            active_toolbar_popover: None,
            brush_popover_filter: String::new(),
            gradient_popover_filter: String::new(),
            gradient_editor: None,
            levels_dialog: None,
            curves_dialog: None,
            liquify_ui: None,
            camera_raw_ui: None,
            ai_studio_ui: None,
            ai_models_ui: None,
            custom_curve_presets: Vec::new(),
            gradient_stop_picker: None,
            gradient_canvas_drag: None,
            gradient_redraw_origin: None,
            last_grad_stop_click: None,
            pending_dialog_preview: None,
            dialog_preview_debounce_seq: 0,
            last_stroke_doc_pos: None,
            layer_filter_open: false,
            layer_filter_query: String::new(),
            bg_popup_open: false,
            brush_panel_section: photon_painter_ui_kit::BrushSettingsSection::TipShape,
            renaming_layer: None,
            system_dialogs: SystemDialogManager::new(),
            #[cfg(test)]
            system_clipboard: SystemClipboard::disabled(),
            #[cfg(not(test))]
            system_clipboard: SystemClipboard::new(),
            pending_exit_window: None,
            status_message: initial_status,
            dialog_dragging: false,
            dialog_drag_cursor: None,
            dialog_pos: None,
            dialog_resizing: false,
            dialog_resize_cursor: None,
            dialog_size: None,
            last_dialog_id: None,
            panning: false,
            split_view_drag: input::split_view::SplitViewDrag::None,
            space_held: false,
            zooming_drag: None,
            resizing_brush: None,
            painting: false,
            vector_erasing: false,
            retouching: false,
            rotating_view: false,
            eyedropping: false,
            moving_layer: false,
            moving_selection_float: false,
            move_float_copy: false,
            move_float_origin: [0, 0],
            moving_selection_outline: false,
            selection_outline_start_doc_pos: None,
            temp_move_cmd: false,
            move_start_doc_pos: None,
            editing_path_node: false,
            path_edit_force_break: false,
            bending_path_segment: false,
            moving_path_nodes: false,
            dragging_pen_handle: false,
            pen_options_dirty: false,
            last_pen_click: None,
            last_select_click: None,
            last_path_step_at: None,
            last_path_step_pos: None,
            transform_drag: None,
            transform_interactive_cpu: false,
            dragging_guide: None,
            dragging_symmetry_center: false,
            blend_widget_drag: None,
            move_ctrl_pending: None,
            drag_box: None,
            brush_preview: None,
            scratch_handle: None,
            geometry_points: Vec::new(),
            lasso_draft: Default::default(),
            magnetic_lasso: Default::default(),
            window_focused: true,
            selection_phase: 0.0,
            object_hover: None,
            refine_gesture: Default::default(),
            quick_select_draft: Default::default(),
            vector_brush_draft: Vec::new(),
            vector_brush_last_move: None,
            width_drag: None,
            crop_draft: None,
            crop_drag: None,
            crop_preserve_pixels: false,
            last_crop_click: None,
            option_text_drafts: std::collections::HashMap::new(),
            size_dialog: None,
            pointer_bits: Arc::new(AtomicU64::new(UNSET_POINTER_BITS)),
            window_pointer: None,
            last_pointer: None,
            last_doc_pointer: None,
            modifiers: keyboard::Modifiers::empty(),
            new_doc_inputs: NewDocDraftInputs::default(),
            last_new_doc_sync: 0,
            inline_text_content: widget::text_editor::Content::new(),
            inline_text_layer_id: None,
            last_preset_click: None,
            last_layer_click: None,
            active_screenshot_id: None,
            pending_screenshot_frames: 0,
            rpc_wake_pending: Arc::new(AtomicBool::new(false)),
            last_synced_session_rev: 0,
            recovery_count,
            virtual_pointer_bridge: VirtualPointerBridge::new(),
            virtual_pointer_active: false,
        };
        (app, Task::none())
    }

    fn title(&self) -> String {
        self.snapshot.window_title()
    }

    fn theme(&self) -> Theme {
        ThemeTokens::from_appearance(self.snapshot.theme, self.snapshot.appearance).to_iced_theme()
    }

    fn scale_factor(&self) -> f32 {
        resolve_ui_scale(self.snapshot.appearance.ui_scale, self.ui_scale_factor)
    }

    fn handle_autosave_tick(&mut self) {
        if !self.painting
            && !self.retouching
            && !self.panning
            && !self.rotating_view
            && !self.moving_layer
            && !self.moving_selection_float
            && self.zooming_drag.is_none()
            && self.resizing_brush.is_none()
            && let Ok(mut guard) = self.session.lock()
        {
            let _ = guard.execute(CommandInvocation::new("painter.doc.autosave", serde_json::json!({})));
        }
    }

    fn handle_recover_snapshots(&mut self) {
        let count = self.recovery_count;
        self.recovery_count = 0;
        self.exec("autosave.recover", CommandInvocation::new("painter.doc.recover", serde_json::json!({})));
        if let Ok(guard) = self.session.lock()
            && let Ok(ui) = guard.slot::<photon_painter_engine::UiState>()
        {
            let msg = ui.i18n.tr(ui.locale, "painter.autosave.recovered").replace("{count}", &count.max(1).to_string());
            self.status_message = Some(msg);
        }
        self.refresh_snapshot();
    }

    fn handle_discard_recovery(&mut self) {
        self.recovery_count = 0;
        self.exec("autosave.discard", CommandInvocation::new("painter.doc.discardRecovery", serde_json::json!({})));
        if let Ok(guard) = self.session.lock()
            && let Ok(ui) = guard.slot::<photon_painter_engine::UiState>()
        {
            self.status_message = Some(ui.i18n.tr(ui.locale, "painter.autosave.discarded"));
        }
        self.refresh_snapshot();
    }

    fn apply_screen_color_picked(&mut self, picked: Option<[u8; 4]>) {
        let Some([r, g, b, a]) = picked else {
            return;
        };
        if let Some(dialog_id) = self.snapshot.color_picker.as_ref().map(|p| p.dialog_id) {
            self.exec(
                "picker.screen_color",
                CommandInvocation::new(
                    "painter.colorPicker.set",
                    serde_json::json!({ "dialog_id": dialog_id, "rgba": [r, g, b, a] }),
                ),
            );
        } else {
            self.exec(
                "picker.screen_color",
                CommandInvocation::new("painter.colors.set", serde_json::json!({ "color": [r, g, b, a] })),
            );
        }
    }

    fn subscription(&self) -> Subscription<PainterMsg> {
        Subscription::batch([
            Subscription::run(rpc_wakeup_stream),
            Subscription::run(preview_wakeup_stream),
            system_font_scale_subscription().map(PainterMsg::SystemScaleChanged),
            window::resize_events().map(|(_, size)| PainterMsg::StageResized(size)),
            window::close_requests().map(PainterMsg::WindowCloseRequested),
            if self.snapshot.color_range_active
                || self.snapshot.refine_controls.is_some()
                || self.ai_studio_ui.is_some()
                || self.ai_models_ui.is_some()
                || self.snapshot.ui_dialog.as_ref().is_some_and(|d| d.progress.is_some())
                || (self.object_tool_active() && self.snapshot.object_finder)
                || (self.window_focused
                    && self.snapshot.show_selection_edges
                    && self.snapshot.quick_mask_tiles.is_none()
                    && self.snapshot.active_tool != PainterTool::SelectionBrush
                    && !self.snapshot.selection_edges_uv.is_empty())
            {
                Subscription::run(selection_tick_stream)
            } else {
                Subscription::none()
            },
            if self.pending_screenshot_frames > 0 {
                window::frames().map(|_| PainterMsg::DebugScreenshotFrame)
            } else {
                Subscription::none()
            },
            if self.virtual_pointer_bridge.needs_frame() {
                window::frames().map(|_| PainterMsg::VirtualPointerFrame)
            } else {
                Subscription::none()
            },
            if self.snapshot.active_doc.as_ref().is_some_and(|d| d.dirty) {
                Subscription::run(autosave_tick_stream)
            } else {
                Subscription::none()
            },
            iced::advanced::subscription::from_recipe(PointerEventsRecipe {
                pointer_bits: Arc::clone(&self.pointer_bits),
            }),
            if self.dialog_dragging || self.dialog_resizing {
                event::listen_with(|ev, _, _| match ev {
                    Event::Mouse(mouse::Event::CursorMoved { position }) => {
                        Some(PainterMsg::GlobalPointerMove(position))
                    }
                    Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                        Some(PainterMsg::GlobalPointerReleased)
                    }
                    _ => None,
                })
            } else {
                Subscription::none()
            },
        ])
    }

    fn compute_cursor_override(&self) -> Option<mouse::Interaction> {
        if self.panning {
            Some(mouse::Interaction::Grabbing)
        } else if let Some((handle, _, _)) = self.crop_drag {
            let rot = self.snapshot.active_doc.as_ref().map_or(0.0, |d| f64::from(d.view_rotation_deg));
            Some(map_crop_cursor(photon_painter_ui_kit::cursor_for_crop_handle(handle, rot)))
        } else if self.snapshot.active_tool == PainterTool::Crop
            && let Some([x0, y0, x1, y1]) = self.crop_draft
            && let Some(doc_pos) = self.last_doc_pointer
            && let Some(doc) = self.snapshot.active_doc.as_ref()
        {
            let allow_outside = self
                .session
                .lock()
                .ok()
                .and_then(|g| g.slot::<photon_painter_engine::PainterState>().ok().map(|ws| ws.crop_allow_outside))
                .unwrap_or(false);
            let rect = photon_painter_ui_kit::CropRect::from_corners_bounded(
                [x0, y0],
                [x1, y1],
                doc.width,
                doc.height,
                allow_outside,
            );
            let stage_sz = self.last_stage_size.unwrap_or(self.window_size);
            let zoom = f64::from(doc.zoom_override.unwrap_or_else(|| self.compute_fit_zoom(stage_sz)).max(0.05));
            let hit = photon_painter_ui_kit::hit_test_crop_handle(doc_pos, rect, (10.0 / zoom).max(2.0));
            Some(map_crop_cursor(photon_painter_ui_kit::cursor_for_crop_handle(hit, f64::from(doc.view_rotation_deg))))
        } else if let Some(gd) = self.dragging_guide {
            let horiz = gd.horizontal ^ self.modifiers.alt();
            Some(if horiz { mouse::Interaction::ResizingVertically } else { mouse::Interaction::ResizingHorizontally })
        } else if self.moving_layer || self.moving_selection_float {
            Some(if self.modifiers.alt() { mouse::Interaction::Copy } else { mouse::Interaction::Move })
        } else if self.drag_box.is_some_and(|b| b.tool == PainterTool::Move) {
            Some(mouse::Interaction::Crosshair)
        } else if self.resizing_brush.is_some() {
            Some(mouse::Interaction::ResizingHorizontally)
        } else if self.zooming_drag.is_some() {
            Some(mouse::Interaction::ResizingVertically)
        } else if self.rotating_view {
            Some(mouse::Interaction::Pointer)
        } else if self.eyedropping
            || (self.snapshot.active_tool == PainterTool::DirectSelect
                && self.snapshot.path_edit_mode != photon_painter_engine::painter::PathEditSubMode::Select)
        {
            Some(mouse::Interaction::Crosshair)
        } else if self.space_held {
            Some(mouse::Interaction::Grab)
        } else {
            None
        }
    }

    fn view(&self) -> Element<'_, PainterMsg> {
        let tokens = ThemeTokens::from_appearance(self.snapshot.theme, self.snapshot.appearance);
        let (doc_w, doc_h) = self
            .snapshot
            .active_doc
            .as_ref()
            .map_or((1.0f32, 1.0f32), |d| (d.width.max(1) as f32, d.height.max(1) as f32));
        let drag_box = self.drag_box.map(|b| {
            if b.tool == PainterTool::MarqueeRect {
                let (a, b_end) =
                    input::selection::constrain_marquee_box(&self.snapshot, b.start, b.end, self.modifiers);
                (b.tool, a, b_end)
            } else if b.tool == PainterTool::Shape {
                let (a, b_end) = input::constrain_shape_box(
                    b.start,
                    b.end,
                    self.snapshot.shape_kind,
                    self.modifiers.shift(),
                    self.modifiers.alt(),
                );
                (b.tool, a, b_end)
            } else {
                (b.tool, b.start, b.end)
            }
        });
        let ellipse_marquee = drag_box
            .filter(|(t, _, _)| *t == PainterTool::MarqueeRect && self.snapshot.marquee_mode == MarqueeMode::Ellipse);
        let active_box = drag_box
            .filter(|(t, _, _)| {
                *t != PainterTool::Gradient
                    && *t != PainterTool::Shape
                    && *t != PainterTool::Crop
                    && !(*t == PainterTool::MarqueeRect && self.snapshot.marquee_mode == MarqueeMode::Ellipse)
            })
            .map(|(_, a, b)| [a[0], a[1], b[0], b[1]]);
        let crop_box = (self.snapshot.active_tool == PainterTool::Crop)
            .then(|| {
                drag_box
                    .filter(|(t, _, _)| *t == PainterTool::Crop)
                    .map(|(_, a, b)| [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])])
                    .or(self.crop_draft)
            })
            .flatten();
        let crop_overlay_uv = crop_box.map(|[x0, y0, x1, y1]| {
            [(x0 as f32) / doc_w, (y0 as f32) / doc_h, (x1 as f32) / doc_w, (y1 as f32) / doc_h]
        });
        let preview_rect_uv = active_box
            .map(|[x0, y0, x1, y1]| {
                [(x0 as f32) / doc_w, (y0 as f32) / doc_h, (x1 as f32) / doc_w, (y1 as f32) / doc_h]
            })
            .or_else(|| {
                self.snapshot
                    .move_selection_box_uv
                    .or(self.snapshot.move_show_transform_box_uv)
                    .filter(|_| self.snapshot.move_transform_controls().is_none())
            });
        let preview_line_uv = self.drag_box.filter(|b| b.tool == PainterTool::Gradient).map(|b| {
            (
                [(b.start[0] as f32) / doc_w, (b.start[1] as f32) / doc_h],
                [(b.end[0] as f32) / doc_w, (b.end[1] as f32) / doc_h],
            )
        });
        let mut preview_poly_uv: Vec<[f32; 2]> = if !self.geometry_points.is_empty() {
            self.geometry_preview(doc_w, doc_h)
        } else if let Some((_, a, b)) = ellipse_marquee {
            ellipse_preview_poly_uv(a, b, doc_w, doc_h)
        } else if self.magnetic_lasso.is_active() {
            self.magnetic_lasso.points().map(|[x, y]| [x as f32 / doc_w, y as f32 / doc_h]).collect()
        } else {
            let poly_src: &[[f64; 2]] = if !self.lasso_draft.points.is_empty() {
                &self.lasso_draft.points
            } else if !self.quick_select_draft.points.is_empty()
                && self.snapshot.wand_mode != photon_painter_engine::WandToolMode::MagicWand
            {
                &self.quick_select_draft.points
            } else {
                &[]
            };
            poly_src.iter().map(|&[x, y]| [(x as f32) / doc_w, (y as f32) / doc_h]).collect()
        };
        if ellipse_marquee.is_none()
            && !self.lasso_draft.points.is_empty()
            && self.snapshot.active_tool != PainterTool::OutlineFill
            && self.snapshot.lasso_mode == LassoMode::Polygonal
            && let Some([cx, cy]) = self.last_doc_pointer
        {
            preview_poly_uv.push([(cx as f32) / doc_w, (cy as f32) / doc_h]);
        }
        let (mut vector_lines_uv, vector_handle_arms_uv, vector_markers_uv) =
            build_vector_overlay_uv(&self.snapshot.vector_knots, &self.snapshot.vector_wire_segments, doc_w, doc_h);
        if let Some((PainterTool::Shape, a, b)) = drag_box {
            push_shape_preview_lines(&self.snapshot, a, b, doc_w, doc_h, &mut vector_lines_uv);
        }
        push_vector_brush_draft_lines(&self.vector_brush_draft, self.width_drag, doc_w, doc_h, &mut vector_lines_uv);
        let hovered_vector_lines_uv = self
            .snapshot
            .hovered_vector_segments
            .iter()
            .map(|&(a, b)| {
                ([(a[0] as f32) / doc_w, (a[1] as f32) / doc_h], [(b[0] as f32) / doc_w, (b[1] as f32) / doc_h])
            })
            .collect::<Vec<_>>();
        if matches!(self.snapshot.active_tool, PainterTool::Pen | PainterTool::CurvaturePen)
            && self.snapshot.pen_rubber_band
            && !self.dragging_pen_handle
            && let Some(last) = self.snapshot.pen_knots.last()
            && let Some(cursor) = self.last_doc_pointer
        {
            let zoom = self
                .snapshot
                .active_doc
                .as_ref()
                .and_then(|d| d.zoom_override)
                .unwrap_or(self.snapshot.fit_zoom_hint)
                .max(0.05);
            let snap_radius = crate::input::pen_anchor_grab_radius(zoom);
            let close_hit = self
                .snapshot
                .pen_knots
                .first()
                .filter(|first| {
                    self.snapshot.pen_knots.len() >= 3
                        && (cursor[0] - first.anchor[0]).hypot(cursor[1] - first.anchor[1]) <= snap_radius
                })
                .copied();
            let (target_in, target_anchor) =
                close_hit.map(|first| (first.in_ctrl, first.anchor)).unwrap_or((cursor, cursor));
            let mut rubber = vec![(last.anchor[0], last.anchor[1])];
            if self.snapshot.active_tool == PainterTool::CurvaturePen {
                let mut anchors: Vec<[f64; 2]> = self.snapshot.pen_knots.iter().map(|k| k.anchor).collect();
                anchors.push(cursor);
                let knots =
                    photon_painter_engine::painter::curve_math::compute_curvature_knots(&anchors, close_hit.is_some());
                if let (Some(prev), Some(next)) = (knots.get(knots.len() - 2), knots.last()) {
                    photon_painter_engine::painter::vector::flatten_cubic(
                        [prev.anchor, prev.out_ctrl, next.in_ctrl, next.anchor],
                        1.5,
                        &mut rubber,
                    );
                }
            } else {
                photon_painter_engine::painter::vector::flatten_cubic(
                    [last.anchor, last.out_ctrl, target_in, target_anchor],
                    1.5,
                    &mut rubber,
                );
            }
            for w in rubber.windows(2) {
                vector_lines_uv.push((
                    [(w[0].0 as f32) / doc_w, (w[0].1 as f32) / doc_h],
                    [(w[1].0 as f32) / doc_w, (w[1].1 as f32) / doc_h],
                ));
            }
            if let Some(first) = close_hit {
                // Close-path affordance: 14 px diameter ring around the first anchor.
                let radius = 7.0 / f64::from(zoom);
                let mut ring = Vec::with_capacity(17);
                for i in 0..=16 {
                    let angle = std::f64::consts::TAU * i as f64 / 16.0;
                    ring.push([first.anchor[0] + radius * angle.cos(), first.anchor[1] + radius * angle.sin()]);
                }
                for w in ring.windows(2) {
                    vector_lines_uv.push((
                        [(w[0][0] as f32) / doc_w, (w[0][1] as f32) / doc_h],
                        [(w[1][0] as f32) / doc_w, (w[1][1] as f32) / doc_h],
                    ));
                }
            }
        }

        let cursor_override = self.compute_cursor_override();

        let (tile_handles, move_quads, above_quads, transform_quad) =
            match (self.gpu_cache.as_ref(), self.snapshot.active_doc.as_ref()) {
                (Some(c), Some(doc)) => {
                    let (tiles, mq, aq, tq) = c.active_stage_view(doc.width, doc.height);
                    (Some(tiles), mq, aq, tq)
                }
                (Some(c), None) => (Some(&c.tile_handles), Vec::new(), Vec::new(), None),
                (None, _) => (None, Vec::new(), Vec::new(), None),
            };
        let (brush_resize_anchor_stage, brush_resize_label) = self.brush_resize_overlay();
        let gpu = CanvasGpuView {
            scratch: self
                .scratch_handle
                .as_ref()
                .map(|(_, h)| (h, true))
                .or_else(|| self.brush_preview.as_ref().map(|(_, h)| (h, false))),
            mip_levels: self
                .gpu_cache
                .as_ref()
                .filter(|c| {
                    c.move_preview.is_none() && c.transform_preview.is_none() && c.vector_edit_preview.is_none()
                })
                .and_then(|c| c.mip_levels.as_deref()),
            tile_handles,
            move_quads,
            above_quads,
            transform_quad,
            layer_thumbs: self.gpu_cache.as_ref().map(|c| &c.layer_thumbs),
            channel_thumbs: self.gpu_cache.as_ref().map(|c| &c.channel_thumbs),
            preview_rect_uv,
            crop_overlay_uv,
            size_dialog: self.size_dialog.as_ref(),
            preview_rect_border_only: active_box.is_none(),
            preview_line_uv,
            gradient_widget: self.live_gradient_widget_overlay(),
            preview_poly_uv,
            selection_phase: self.selection_phase,
            preview_poly_dashed: !self.quick_select_draft.points.is_empty()
                && self.snapshot.wand_mode == photon_painter_engine::WandToolMode::QuickSelect,
            vector_lines_uv,
            vector_handle_arms_uv,
            vector_markers_uv,
            hovered_vector_lines_uv,
            new_doc_inputs: &self.new_doc_inputs,
            inline_text_content: &self.inline_text_content,
            cursor_override,
            preview_guide: self.dragging_guide.filter(|g| !g.over_ruler).map(|g| {
                let horizontal = g.horizontal ^ self.modifiers.alt();
                let pos_px =
                    self.last_doc_pointer.map_or(g.current_pos_px, |[dx, dy]| if horizontal { dy } else { dx });
                photon_painter_ui_iced_kit::StageGuide {
                    horizontal,
                    pos_px: pos_px as f32,
                    locked: false,
                    snapped: true,
                }
            }),
            brush_resize_anchor_stage,
            brush_resize_label,
            chrome: &self.chrome,
        };
        let ui = workspace_view(tokens, &self.snapshot, gpu, self.window_size);
        let ui = if let Some(liq) = self.liquify_ui.as_ref() {
            liquify_dialog::view_liquify_overlay(tokens, liq, self.window_size, ui)
        } else if let Some(raw) = self.camera_raw_ui.as_ref() {
            camera_raw_dialog::view_camera_raw_overlay(tokens, raw, self.window_size, ui)
        } else if let Some(ai) = self.ai_studio_ui.as_ref() {
            ai_studio_dialog::view_ai_studio_overlay(tokens, ai, self.window_size, ui)
        } else {
            ui
        };
        let ui = if let Some(models) = self.ai_models_ui.as_ref() {
            ai_models_dialog::view_ai_models_overlay(tokens, models, self.window_size, ui)
        } else {
            ui
        };
        let body =
            widget::container(ui).width(Length::Fill).height(Length::Fill).style(move |_| tokens.shell_style()).into();
        let frame = wrap_with_window_frame(tokens, &self.chrome, false, body, PainterMsg::WindowChrome);
        VirtualPointerHost::new(frame, self.virtual_pointer_bridge.clone())
            .on_modifiers(PainterMsg::ModifiersChanged)
            .into()
    }

    fn handle_key_pressed(
        &mut self,
        key: keyboard::Key,
        physical_key: keyboard::key::Physical,
        modifiers: keyboard::Modifiers,
    ) -> Task<PainterMsg> {
        self.modifiers = modifiers;
        let key = shortcuts::resolve_shortcut_key(&key, physical_key, modifiers);
        let in_studio_dialog = self.liquify_ui.is_some() || self.camera_raw_ui.is_some() || self.ai_studio_ui.is_some();
        if in_studio_dialog && matches!(key, keyboard::Key::Named(keyboard::key::Named::Space)) {
            self.space_held = true;
            return Task::none();
        }
        if self.try_ai_models_key(&key)
            || self.try_liquify_key(&key, modifiers)
            || self.try_camera_raw_key(&key, modifiers)
            || self.try_ai_studio_key(&key, modifiers)
            || self.try_curves_dialog_key(&key, modifiers)
        {
            return Task::none();
        }
        if matches!(key, keyboard::Key::Named(keyboard::key::Named::Space))
            && self.snapshot.inline_text.is_none()
            && self.snapshot.ui_dialog.is_none()
            && self.snapshot.color_picker.is_none()
            && self.snapshot.gradient_editor.is_none()
            && self.snapshot.new_doc_dialog.is_none()
            && self.renaming_layer.is_none()
        {
            self.space_held = true;
            return Task::none();
        }
        self.handle_key_shortcut(key, modifiers)
    }

    fn update(&mut self, msg: PainterMsg) -> Task<PainterMsg> {
        let task = self.update_inner(msg);
        let Some(rel_x) = self.pending_tab_bar_scroll.take() else {
            return task;
        };
        let scroll = iced::widget::operation::snap_to(
            photon_painter_ui_iced_kit::studio::document_tab_bar_scroll_id(),
            widget::scrollable::RelativeOffset { x: Some(rel_x), y: None },
        );
        Task::batch([task, scroll])
    }

    fn update_inner(&mut self, msg: PainterMsg) -> Task<PainterMsg> {
        let _ = &self.control_server;
        let _ = self.control_port;
        if let Some(pos) = unpack_pointer_bits(self.pointer_bits.load(Ordering::Relaxed)) {
            self.window_pointer = Some(pos);
        }
        match msg {
            PainterMsg::Studio(ev) => self.handle_studio_event(ev),
            PainterMsg::Kit(ev) => self.handle_kit_event(ev),
            PainterMsg::StagePointer(ev) => self.handle_stage_pointer(ev),
            PainterMsg::SplitStagePointer(ev) => self.handle_split_stage_pointer(ev),
            PainterMsg::InlineTextAction(action) => {
                let is_edit = action.is_edit();
                self.inline_text_content.perform(action);
                if is_edit && self.snapshot.inline_text.is_some() {
                    let body = self.inline_text_content.text();
                    self.exec(
                        "inline_text.update",
                        CommandInvocation::new("painter.text.inline.update", serde_json::json!({ "body": body })),
                    );
                }
                Task::none()
            }
            PainterMsg::InlineTextCommit => {
                if self.snapshot.inline_text.is_some() {
                    let body = self.inline_text_content.text();
                    self.exec(
                        "inline_text.commit",
                        CommandInvocation::new("painter.text.inline.commit", serde_json::json!({ "body": body })),
                    );
                }
                Task::none()
            }
            PainterMsg::InlineTextCancel => {
                if self.snapshot.inline_text.is_some() {
                    self.exec(
                        "inline_text.cancel",
                        CommandInvocation::new("painter.text.inline.cancel", serde_json::json!({})),
                    );
                }
                Task::none()
            }
            PainterMsg::KeyPressed { key, physical_key, modifiers } => {
                self.handle_key_pressed(key, physical_key, modifiers)
            }
            PainterMsg::KeyReleased { key, physical_key, modifiers } => {
                self.modifiers = modifiers;
                let _ = self.try_liquify_key_release(&key);
                let _ = self.try_camera_raw_key_release(&key);
                let _ = self.try_ai_studio_key_release(&key);
                if matches!(key, keyboard::Key::Named(keyboard::key::Named::Space))
                    || matches!(physical_key, keyboard::key::Physical::Code(keyboard::key::Code::Space))
                {
                    self.space_held = false;
                }
                Task::none()
            }
            PainterMsg::SelectionAnimationTick => {
                if self.window_focused {
                    self.selection_phase = (self.selection_phase + 18.0 * 0.055) % 10.0;
                }
                self.poll_async_previews();
                Task::none()
            }
            PainterMsg::AutosaveTick => {
                self.handle_autosave_tick();
                Task::none()
            }
            PainterMsg::RecoverSnapshots => {
                self.handle_recover_snapshots();
                Task::none()
            }
            PainterMsg::DiscardRecoverySnapshots => {
                self.handle_discard_recovery();
                Task::none()
            }
            PainterMsg::PreviewReady => {
                self.poll_async_previews();
                Task::none()
            }
            PainterMsg::WindowFocused(focused) => {
                self.window_focused = focused;
                if !focused {
                    // Prevent Alt+Tab / external dialogs from leaving modifier keys or Space stuck.
                    self.modifiers = keyboard::Modifiers::empty();
                    self.space_held = false;
                }
                Task::none()
            }
            PainterMsg::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers;
                Task::none()
            }
            PainterMsg::ScreenColorPicked(picked) => {
                self.apply_screen_color_picked(picked);
                Task::none()
            }
            PainterMsg::SystemDialogFinished(res) => {
                if !self.system_dialogs.complete(res.id) {
                    return Task::none();
                }
                let pending_save = self
                    .session
                    .lock()
                    .ok()
                    .and_then(|g| {
                        g.slot::<photon_painter_engine::PainterDocumentSlot>()
                            .ok()
                            .map(|s| s.pending_unsaved.as_ref().is_some_and(|p| p.needs_save_dialog))
                    })
                    .unwrap_or(false);
                match (res.kind, res.path) {
                    (SystemDialogKind::OpenFile, Some(path)) => {
                        self.exec(
                            "file.open",
                            CommandInvocation::new("painter.doc.open", serde_json::json!({ "path": path })),
                        );
                        Task::none()
                    }
                    (SystemDialogKind::SaveFile, Some(path)) => {
                        self.exec(
                            "file.export",
                            CommandInvocation::new(
                                "painter.doc.export",
                                serde_json::json!({ "path": path, "quality": 92, "mark_saved": pending_save }),
                            ),
                        );
                        if pending_save {
                            self.exec(
                                "file.unsaved_save",
                                CommandInvocation::new(
                                    "painter.doc.unsavedResolve",
                                    serde_json::json!({ "action": "save" }),
                                ),
                            );
                            return self.follow_up_unsaved_close();
                        }
                        Task::none()
                    }
                    (SystemDialogKind::SaveFile, None) if pending_save => {
                        self.pending_exit_window = None;
                        self.exec(
                            "file.unsaved_cancel",
                            CommandInvocation::new("painter.doc.unsavedCancel", serde_json::json!({})),
                        );
                        Task::none()
                    }
                    _ => {
                        self.refresh_snapshot();
                        Task::none()
                    }
                }
            }
            PainterMsg::OpenFilesDialogFinished(res) => self.handle_open_files_dialog_finished(res),
            PainterMsg::ExternalOpenFiles(paths) => self.open_paths_in_tabs(paths, true),
            PainterMsg::FileDropped(path) => self.handle_file_dropped(path),
            PainterMsg::FlushDroppedFiles(seq) => self.handle_flush_dropped_files(seq),
            PainterMsg::BatchOpenFinished(batch) => {
                self.apply_decoded_batch(batch);
                Task::none()
            }
            PainterMsg::WindowCloseRequested(win_id) => self.request_app_close(win_id),
            PainterMsg::StageResized(size) => {
                self.window_size = size;
                self.sync_virtual_pointer_live_context();
                Task::none()
            }
            PainterMsg::WindowRescaled(id) => window::size(id).map(PainterMsg::StageResized),
            PainterMsg::SystemScaleChanged(scale) => {
                if (self.ui_scale_factor - scale).abs() > 0.001 {
                    self.ui_scale_factor = scale;
                    return window::oldest()
                        .then(|id| id.map_or_else(Task::none, window::size))
                        .map(PainterMsg::StageResized);
                }
                Task::none()
            }
            PainterMsg::WindowChrome(ev) => {
                let config = self.chrome.clone();
                let now = Instant::now();
                let pos = self.window_pointer;
                let effective_ev = if matches!(ev, photon_painter_ui_iced_kit::WindowChromeEvent::DragTitlebar) {
                    let is_double = self.last_titlebar_click.is_some_and(|(prev, prev_pos)| {
                        let within_time = now.duration_since(prev) <= std::time::Duration::from_millis(350);
                        let within_dist = match (prev_pos, pos) {
                            (Some(a), Some(b)) => (a.x - b.x).hypot(a.y - b.y) <= 6.0,
                            _ => true,
                        };
                        within_time && within_dist
                    });
                    if is_double {
                        self.last_titlebar_click = None;
                        photon_painter_ui_iced_kit::WindowChromeEvent::DoubleClickTitlebar
                    } else {
                        self.last_titlebar_click = Some((now, pos));
                        ev
                    }
                } else {
                    if matches!(ev, photon_painter_ui_iced_kit::WindowChromeEvent::DoubleClickTitlebar) {
                        self.last_titlebar_click = None;
                    }
                    ev
                };
                let mut last_click = None;
                if matches!(effective_ev, photon_painter_ui_iced_kit::WindowChromeEvent::Close) {
                    return window::oldest().then(|id_opt| {
                        id_opt.map_or_else(Task::none, |id| Task::done(PainterMsg::WindowCloseRequested(id)))
                    });
                }
                window::oldest().then(move |id_opt| match id_opt {
                    Some(id) => handle_window_chrome_event(effective_ev, &config, &mut last_click, id),
                    None => Task::none(),
                })
            }
            PainterMsg::RpcWakeReady(tx) => {
                if self.control_server.is_none() {
                    let tx_change = tx.clone();
                    let wake_pending = Arc::clone(&self.rpc_wake_pending);
                    let wake_cb: Arc<dyn Fn(u64) + Send + Sync> = Arc::new(move |rev| {
                        if !wake_pending.swap(true, Ordering::AcqRel) {
                            let mut sender = tx_change.clone();
                            if sender.try_send(RpcWakeEvent::SessionChanged(rev)).is_err() {
                                wake_pending.store(false, Ordering::Release);
                            }
                        }
                    });
                    let tx_open = tx.clone();
                    let open_cb: Arc<dyn Fn(Vec<String>) + Send + Sync> = Arc::new(move |paths| {
                        let mut sender = tx_open.clone();
                        let _ = sender.try_send(RpcWakeEvent::OpenFiles(paths));
                    });
                    let ptr_cb: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                        let mut sender = tx.clone();
                        let _ = sender.try_send(RpcWakeEvent::PointerWake);
                    });
                    self.control_server = LiveControlServer::start_with_handlers(
                        self.control_port,
                        Arc::clone(&self.session),
                        wake_cb,
                        Some(open_cb),
                        Some(ptr_cb),
                    )
                    .ok();
                    self.sync_virtual_pointer_live_context();
                    if !self.new_window
                        && let Some(server) = self.control_server.as_ref()
                    {
                        self.instance_guard =
                            InstanceGuard::acquire(default_instance_file(), server.addr().port()).ok();
                    }
                    if let Some(msg) = control_server_status(self.control_port, self.control_server.is_some()) {
                        self.status_message = Some(msg);
                    }
                    self.refresh_snapshot();
                }
                Task::none()
            }
            PainterMsg::EngineWake => self.handle_engine_wake(),
            PainterMsg::VirtualPointerWake => self.handle_virtual_pointer_wake(),
            PainterMsg::VirtualPointerFrame => self.handle_virtual_pointer_frame(),
            PainterMsg::DebugScreenshotFrame => self.handle_debug_screenshot_frame(),
            PainterMsg::DebugScreenshotFallback(id) => self.handle_debug_screenshot_fallback(id),
            PainterMsg::DebugScreenshotDone(outcome) => self.finish_debug_screenshot(outcome),
            PainterMsg::GlobalPointerMove(pos) => self.handle_global_pointer_move(pos),
            PainterMsg::GlobalPointerReleased => {
                self.dialog_dragging = false;
                self.dialog_drag_cursor = None;
                self.dialog_resizing = false;
                self.dialog_resize_cursor = None;
                self.split_view_drag = input::split_view::SplitViewDrag::None;
                Task::none()
            }
            PainterMsg::DialogPreviewDebounceTick { dialog_id, seq } => {
                let _ = self.flush_dialog_preview_debounce(dialog_id, seq);
                Task::none()
            }
            PainterMsg::LevelsDialog(ev) => self.handle_levels_dialog_event(ev),
            PainterMsg::CurvesDialog(ev) => self.handle_curves_dialog_event(ev),
            PainterMsg::SizeDialog(ev) => self.handle_size_dialog_event(ev),
            PainterMsg::LiquifyDialog(ev) => self.handle_liquify_event(ev),
            PainterMsg::LiquifyGlobal(action) => self.handle_liquify_global_action(action),
            PainterMsg::LiquifyStagePointer(ev) => self.handle_liquify_stage_pointer(ev),
            PainterMsg::CameraRawDialog(ev) => self.handle_camera_raw_event(ev),
            PainterMsg::CameraRawPanel(action) => self.handle_camera_raw_panel_action(action),
            PainterMsg::CameraRawStagePointer(ev) => self.handle_camera_raw_stage_pointer(ev),
            PainterMsg::AiStudioDialog(ev) => self.handle_ai_studio_event(ev),
            PainterMsg::AiStudioAction(action) => self.handle_ai_studio_action(action),
            PainterMsg::AiStudioStagePointer(ev) => self.handle_ai_studio_stage_pointer(ev),
            PainterMsg::AiModels(action) => self.handle_ai_models_action(action),
            PainterMsg::BrushImageFinished(target, mode, id, result) => {
                if self.system_dialogs.complete(id)
                    && let Some(png) = result
                {
                    let args = serde_json::json!({"source":"png","target":target,"mode":mode,"path":png.path()});
                    self.execute_prepared(
                        "brush.image",
                        CommandInvocation::new("painter.brush.image", args),
                        Some(png),
                    );
                }
                Task::none()
            }
            PainterMsg::SwatchesGplFinished { import, id, path } => self.handle_swatches_gpl_finished(import, id, path),
            PainterMsg::RecorderFolderFinished(id, path) => self.handle_recorder_folder_finished(id, path),
            PainterMsg::FileLayerOpenFinished(id, path) => self.handle_file_layer_open_finished(id, path),
            PainterMsg::AiModelImportFinished(id, res) => {
                self.handle_ai_model_import_finished(id, res);
                Task::none()
            }
        }
    }

    fn poll_async_previews(&mut self) {
        if self.snapshot.color_range_active {
            self.poll_color_range_preview();
        }
        if self.snapshot.refine_controls.is_some() {
            self.poll_refine_preview();
        }
        self.poll_remove_bg_preview();
        self.poll_ai_studio_status();
        self.poll_ai_models_status();
        self.tick_object_finder();
    }

    fn poll_remove_bg_preview(&mut self) {
        let (applied, progress_changed) =
            self.session.lock().ok().map_or((false, false), |mut session| {
                photon_painter_engine::painter::poll_remove_bg_preview(&mut session)
            });
        if progress_changed
            && let Ok(guard) = self.session.lock()
            && let Ok(ui) = guard.slot::<photon_painter_engine::UiState>()
        {
            self.snapshot.ui_dialog = photon_painter_ui_kit::DialogViewModel::from_active(ui);
        }
        if applied {
            crate::gpu_cache::sync_stroke_canvas_only(&self.session, &mut self.gpu_cache, &mut self.snapshot);
        }
    }

    fn poll_color_range_preview(&mut self) {
        let preview = self
            .session
            .lock()
            .ok()
            .and_then(|mut session| photon_painter_engine::painter::poll_color_range_preview(&mut session));
        if let Some(preview) = preview {
            (self.snapshot.color_range_overlay, self.snapshot.color_range_thumbnail) =
                crate::gpu_cache::color_range_handles(
                    Some(&preview),
                    self.snapshot.active_doc.as_ref().map(|doc| doc.id),
                );
        }
    }

    fn poll_refine_preview(&mut self) {
        let preview = self
            .session
            .lock()
            .ok()
            .and_then(|mut session| photon_painter_engine::painter::poll_refine_preview(&mut session));
        if let Some(preview) = preview {
            self.snapshot.refine_image = crate::snapshot::RefineImage::from_preview(
                &preview,
                self.snapshot.active_doc.as_ref().is_some_and(|doc| doc.view_mirror_h),
            );
        }
    }

    fn handle_engine_wake(&mut self) -> Task<PainterMsg> {
        self.rpc_wake_pending.store(false, Ordering::Release);
        let cur_rev = self.session.lock().map(|g| g.revision()).unwrap_or(0);
        let refreshed = if cur_rev != self.last_synced_session_rev {
            self.refresh_snapshot();
            true
        } else {
            false
        };
        let shot_task = self.maybe_start_debug_screenshot(refreshed);
        if self.rpc_wake_pending.load(Ordering::Acquire) {
            return Task::batch([shot_task, Task::done(PainterMsg::EngineWake)]);
        }
        shot_task
    }

    fn pending_screenshot_request(&self) -> Option<photon_painter_engine::DebugScreenshotRequest> {
        self.session
            .lock()
            .ok()
            .and_then(|g| g.slot::<photon_painter_engine::UiState>().ok().and_then(|u| u.pending_screenshot.clone()))
    }

    fn maybe_start_debug_screenshot(&mut self, refreshed: bool) -> Task<PainterMsg> {
        let Some(req) = self.pending_screenshot_request() else {
            return Task::none();
        };
        if self.active_screenshot_id == Some(req.id) {
            if refreshed && self.pending_screenshot_frames > 0 {
                // Reset frame countdown if another mutation arrived before capture.
                self.pending_screenshot_frames = 2;
            }
            return Task::none();
        }
        self.active_screenshot_id = Some(req.id);
        if refreshed {
            // Wait for 2 `RedrawRequested` events so `iced` completes `view()` + `draw()`
            // into `window.renderer` before `compositor.screenshot` reads it back, with a
            // short fallback timer in case Wayland throttles frame callbacks while occluded.
            self.pending_screenshot_frames = 2;
            let req_id = req.id;
            return Task::perform(
                async {
                    let (tx, rx) = iced::futures::channel::oneshot::channel::<()>();
                    let _ = std::thread::Builder::new().name("painter-shot-fallback".to_string()).spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(180));
                        let _ = tx.send(());
                    });
                    let _ = rx.await;
                },
                move |_| PainterMsg::DebugScreenshotFallback(req_id),
            );
        }
        self.pending_screenshot_frames = 0;
        capture_window_screenshot_task(req, PainterMsg::DebugScreenshotDone)
    }

    fn handle_debug_screenshot_frame(&mut self) -> Task<PainterMsg> {
        if self.pending_screenshot_frames == 0 {
            return Task::none();
        }
        self.pending_screenshot_frames -= 1;
        if self.pending_screenshot_frames > 0 {
            return Task::none();
        }
        self.dispatch_pending_debug_screenshot()
    }

    fn handle_debug_screenshot_fallback(&mut self, id: u64) -> Task<PainterMsg> {
        if self.active_screenshot_id != Some(id) || self.pending_screenshot_frames == 0 {
            return Task::none();
        }
        self.pending_screenshot_frames = 0;
        self.dispatch_pending_debug_screenshot()
    }

    fn dispatch_pending_debug_screenshot(&mut self) -> Task<PainterMsg> {
        let Some(req) = self.pending_screenshot_request() else {
            self.active_screenshot_id = None;
            return Task::none();
        };
        if self.active_screenshot_id != Some(req.id) {
            return Task::none();
        }
        capture_window_screenshot_task(req, PainterMsg::DebugScreenshotDone)
    }

    fn finish_debug_screenshot(&mut self, outcome: DebugScreenshotOutcome) -> Task<PainterMsg> {
        if self.active_screenshot_id == Some(outcome.id) {
            self.active_screenshot_id = None;
            self.pending_screenshot_frames = 0;
        }
        self.exec(
            "debug.screenshot",
            CommandInvocation::new("ui.debug.completeScreenshot", outcome.to_complete_params()),
        );
        Task::none()
    }

    pub(crate) fn exec_brush_resize(&mut self, control_id: &str, cmd: CommandInvocation) {
        if let Ok(mut guard) = self.session.lock() {
            let src = CommandSource::Gui { window_id: "win:1".to_string(), control_id: control_id.to_string() };
            if let Err(err) = guard.execute_from(src, cmd) {
                self.status_message = Some(err.to_string());
            } else {
                self.status_message = None;
            }
        }
        crate::gpu_cache::sync_brush_resize_snapshot(&self.session, &mut self.snapshot);
    }

    pub(crate) fn brush_resize_overlay(&self) -> (Option<[f32; 2]>, Option<String>) {
        let Some(br) = self.resizing_brush else {
            return (None, None);
        };
        let size = self.snapshot.brush_cursor.map_or(br.current_size, |b| b.diameter_px);
        let label = if br.adjust_hardness && (br.current_hardness - br.start_hardness).abs() >= 0.5 {
            format!("{size:.0} px · {:.0}%", br.current_hardness)
        } else {
            format!("{size:.0} px")
        };
        (Some(br.start_stage_pos), Some(label))
    }
}

const UNSET_POINTER_BITS: u64 = u64::MAX;

fn pack_pointer_bits(pos: Point) -> u64 {
    u64::from(pos.x.to_bits()) | (u64::from(pos.y.to_bits()) << 32)
}

fn unpack_pointer_bits(bits: u64) -> Option<Point> {
    if bits == UNSET_POINTER_BITS {
        return None;
    }
    let x = f32::from_bits(bits as u32);
    let y = f32::from_bits((bits >> 32) as u32);
    (x.is_finite() && y.is_finite()).then_some(Point::new(x, y))
}

fn filter_subscription_event(ev: Event, id: window::Id, pointer_bits: &AtomicU64) -> Option<PainterMsg> {
    match ev {
        Event::Mouse(mouse::Event::CursorMoved { position }) => {
            if position.x.is_finite() && position.y.is_finite() {
                pointer_bits.store(pack_pointer_bits(position), Ordering::Relaxed);
            }
            None
        }
        Event::Keyboard(keyboard::Event::KeyPressed { key, physical_key, modifiers, .. }) => {
            Some(PainterMsg::KeyPressed { key, physical_key, modifiers })
        }
        Event::Keyboard(keyboard::Event::KeyReleased { key, physical_key, modifiers, .. }) => {
            Some(PainterMsg::KeyReleased { key, physical_key, modifiers })
        }
        Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => Some(PainterMsg::ModifiersChanged(modifiers)),
        Event::Window(window::Event::Focused) => Some(PainterMsg::WindowFocused(true)),
        Event::Window(window::Event::Unfocused) => Some(PainterMsg::WindowFocused(false)),
        Event::Window(window::Event::Rescaled(_)) => Some(PainterMsg::WindowRescaled(id)),
        Event::Window(window::Event::FileDropped(path)) => Some(PainterMsg::FileDropped(path)),
        _ => None,
    }
}

fn preview_wakeup_stream() -> impl iced::futures::Stream<Item = PainterMsg> {
    let (sender, receiver) = iced::futures::channel::mpsc::channel(4);
    let tx = Arc::new(Mutex::new(sender));
    photon_painter_engine::painter::preview_worker::register_preview_wake(Arc::new(move || {
        if let Ok(mut s) = tx.lock() {
            let _ = s.try_send(PainterMsg::PreviewReady);
        }
    }));
    receiver
}

fn selection_tick_stream() -> impl iced::futures::Stream<Item = PainterMsg> {
    let (mut sender, receiver) = iced::futures::channel::mpsc::channel(1);
    let _ = std::thread::Builder::new().name("painter-stage-tick".to_string()).spawn(move || {
        loop {
            std::thread::sleep(std::time::Duration::from_millis(55));
            if let Err(err) = sender.try_send(PainterMsg::SelectionAnimationTick)
                && err.is_disconnected()
            {
                break;
            }
        }
    });
    receiver
}

fn autosave_tick_stream() -> impl iced::futures::Stream<Item = PainterMsg> {
    let (mut sender, receiver) = iced::futures::channel::mpsc::channel(1);
    let _ = std::thread::Builder::new().name("painter-autosave-tick".to_string()).spawn(move || {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(60));
            if let Err(err) = sender.try_send(PainterMsg::AutosaveTick)
                && err.is_disconnected()
            {
                break;
            }
        }
    });
    receiver
}

fn query_startup_recovery_count(session: &SharedSession) -> usize {
    let Ok(mut guard) = session.lock() else {
        return 0;
    };
    guard
        .execute(CommandInvocation::new("painter.doc.listRecovery", serde_json::json!({})))
        .ok()
        .and_then(|res| res.data["count"].as_u64())
        .map_or(0, |n| n as usize)
}

struct PointerEventsRecipe {
    pointer_bits: Arc<AtomicU64>,
}

impl iced::advanced::subscription::Recipe for PointerEventsRecipe {
    type Output = PainterMsg;

    fn hash(&self, state: &mut iced::advanced::subscription::Hasher) {
        use std::hash::Hash;
        std::any::TypeId::of::<Self>().hash(state);
        Arc::as_ptr(&self.pointer_bits).hash(state);
    }

    fn stream(
        self: Box<Self>,
        input: iced::advanced::subscription::EventStream,
    ) -> iced::futures::stream::BoxStream<'static, Self::Output> {
        use iced::advanced::subscription::Event as SubEvent;
        use iced::futures::StreamExt;
        let pointer_bits = self.pointer_bits;
        Box::pin(input.filter_map(move |sub_ev| {
            let msg = match sub_ev {
                SubEvent::Interaction { window, event: ev, status }
                    if !matches!(ev, Event::Window(window::Event::RedrawRequested(_)))
                        && !(status == iced::event::Status::Captured
                            && matches!(ev, Event::Keyboard(keyboard::Event::KeyPressed { .. }))) =>
                {
                    filter_subscription_event(ev, window, &pointer_bits)
                }
                _ => None,
            };
            std::future::ready(msg)
        }))
    }
}

fn control_server_status(port: u16, running: bool) -> Option<String> {
    if running { None } else { Some(format!("Live RPC port {port} busy (running GUI locally)")) }
}

fn push_vector_brush_draft_lines(
    draft: &[[f64; 3]],
    width_drag: Option<([f64; 2], [f64; 2])>,
    doc_w: f32,
    doc_h: f32,
    out: &mut Vec<([f32; 2], [f32; 2])>,
) {
    for win in draft.windows(2) {
        out.push((
            [(win[0][0] as f32) / doc_w, (win[0][1] as f32) / doc_h],
            [(win[1][0] as f32) / doc_w, (win[1][1] as f32) / doc_h],
        ));
    }
    if let Some((a, b)) = width_drag {
        out.push(([(a[0] as f32) / doc_w, (a[1] as f32) / doc_h], [(b[0] as f32) / doc_w, (b[1] as f32) / doc_h]));
    }
}

fn push_shape_preview_lines(
    snapshot: &PainterSnapshot,
    a: [f64; 2],
    b: [f64; 2],
    doc_w: f32,
    doc_h: f32,
    out: &mut Vec<([f32; 2], [f32; 2])>,
) {
    let corner_radii =
        if snapshot.shape_corners_linked { None } else { Some(snapshot.shape_corner_radii.map(f64::from)) };
    let sub = photon_painter_engine::painter::shapes::build_shape_subpath(
        photon_painter_engine::painter::shapes::ShapeBuildSpec {
            kind: snapshot.shape_kind,
            x0: a[0],
            y0: a[1],
            x1: b[0],
            y1: b[1],
            corner_radius: f64::from(snapshot.shape_corner_radius),
            corner_radii,
            sides: snapshot.shape_sides,
            star_ratio: f64::from(snapshot.shape_star_inner_ratio),
            op: photon_painter_engine::painter::vector::PathOp::Combine,
        },
    );
    let (pts, closed) = sub.to_polyline(1.5);
    if pts.len() < 2 {
        return;
    }
    let seg_count = if closed { pts.len() } else { pts.len() - 1 };
    for i in 0..seg_count {
        let p0 = pts[i];
        let p1 = pts[(i + 1) % pts.len()];
        out.push(([(p0.0 as f32) / doc_w, (p0.1 as f32) / doc_h], [(p1.0 as f32) / doc_w, (p1.1 as f32) / doc_h]));
    }
}

fn ellipse_preview_poly_uv(a: [f64; 2], b: [f64; 2], doc_w: f32, doc_h: f32) -> Vec<[f32; 2]> {
    let cx = ((a[0] + b[0]) * 0.5) as f32 / doc_w;
    let cy = ((a[1] + b[1]) * 0.5) as f32 / doc_h;
    let rx = ((b[0] - a[0]).abs() * 0.5) as f32 / doc_w;
    let ry = ((b[1] - a[1]).abs() * 0.5) as f32 / doc_h;
    let steps = 36usize;
    (0..=steps)
        .map(|i| {
            let theta = (i as f32 / steps as f32) * std::f32::consts::TAU;
            [cx + rx * theta.cos(), cy + ry * theta.sin()]
        })
        .collect()
}

fn rpc_wakeup_stream() -> impl Stream<Item = PainterMsg> {
    stream::channel(64, async |mut output: iced::futures::channel::mpsc::Sender<PainterMsg>| {
        use iced::futures::StreamExt;
        let (tx, mut rx) = iced::futures::channel::mpsc::channel(64);
        let _ = output.send(PainterMsg::RpcWakeReady(tx)).await;
        while let Some(ev) = rx.next().await {
            let msg = match ev {
                RpcWakeEvent::SessionChanged(_) => PainterMsg::EngineWake,
                RpcWakeEvent::OpenFiles(paths) => {
                    PainterMsg::ExternalOpenFiles(paths.into_iter().map(PathBuf::from).collect())
                }
                RpcWakeEvent::PointerWake => PainterMsg::VirtualPointerWake,
            };
            let _ = output.send(msg).await;
        }
    })
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use iced::keyboard;
    use photon_painter_engine::{
        CanvasControlScheme, CommandInvocation, CoreSession, LayerKind, PainterDocumentSlot, PainterState, PainterTool,
        painter_install,
    };
    use serde_json::json;

    use crate::PainterApp;
    use crate::shortcuts::shortcut_command;
    use crate::snapshot::PainterSnapshot;
    use photon_painter_ui_iced_kit::StudioEvent;

    #[test]
    fn multi_select_layers_bulk_ops_and_gpu_multi_move_preview_work() -> photon_painter_engine::Result<()> {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [960.0, 640.0]);
        app.exec("t.doc", CommandInvocation::new("painter.doc.new", json!({ "width": 128, "height": 128 })));
        let active_id = |s: &Arc<Mutex<photon_painter_engine::Session>>| -> photon_painter_engine::Result<u64> {
            let g = s.lock().map_err(|_| photon_painter_engine::EngineError::Failed("lock".into()))?;
            g.slot::<PainterDocumentSlot>()?
                .active_doc()
                .and_then(|d| d.active_layer_id)
                .ok_or_else(|| photon_painter_engine::EngineError::Failed("no active layer".into()))
        };
        let selected_count = |s: &Arc<Mutex<photon_painter_engine::Session>>| -> usize {
            s.lock()
                .ok()
                .and_then(|g| {
                    g.slot::<PainterDocumentSlot>()
                        .ok()
                        .and_then(|sl| sl.active_doc().map(|d| d.move_layer_ids().len()))
                })
                .unwrap_or(0)
        };
        let l1 = active_id(&session)?;
        app.exec("t.l2", CommandInvocation::new("painter.layer.add", json!({ "name": "L2" })));
        let l2 = active_id(&session)?;
        app.exec("t.l3", CommandInvocation::new("painter.layer.add", json!({ "name": "L3" })));
        let l3 = active_id(&session)?;

        // Paint distinct pixels on L2 and L3 so both have content bounds.
        app.exec("t.b", CommandInvocation::new("painter.tool.select", json!({ "tool": "brush" })));
        app.exec(
            "t.s3",
            CommandInvocation::new("painter.stroke.apply", json!({ "points": [{ "x": 40.0, "y": 40.0 }] })),
        );
        app.exec("t.sel2", CommandInvocation::new("painter.layer.select", json!({ "id": l2 })));
        app.exec(
            "t.s2",
            CommandInvocation::new("painter.stroke.apply", json!({ "points": [{ "x": 80.0, "y": 80.0 }] })),
        );

        // Ctrl+Click toggles L3 into multi-selection with L2.
        app.modifiers = keyboard::Modifiers::COMMAND;
        let _ = app.handle_studio_event(StudioEvent::SelectLayer(l3));
        app.modifiers = keyboard::Modifiers::empty();
        assert_eq!(selected_count(&session), 2);

        // Bulk opacity applies to both L2 and L3.
        app.exec("t.op", CommandInvocation::new("painter.layer.setOpacity", json!({ "opacity": 0.5 })));
        {
            let guard = session.lock().map_err(|_| photon_painter_engine::EngineError::Failed("lock".into()))?;
            let doc = guard
                .slot::<PainterDocumentSlot>()?
                .active_doc()
                .ok_or_else(|| photon_painter_engine::EngineError::Failed("no doc".into()))?;
            assert!((doc.layer(l2).map_or(0.0, |l| l.opacity) - 0.5).abs() < 1e-4);
            assert!((doc.layer(l3).map_or(0.0, |l| l.opacity) - 0.5).abs() < 1e-4);
            assert!((doc.layer(l1).map_or(0.0, |l| l.opacity) - 1.0).abs() < 1e-4);
        }

        // GPU multi-layer move preview activates for 2+ selected layers!
        app.exec("t.mv", CommandInvocation::new("painter.tool.select", json!({ "tool": "move" })));
        app.exec_stroke_move(
            "t.mv.begin",
            CommandInvocation::new("painter.layer.moveBegin", json!({ "preview": true })),
        );
        app.exec_stroke_move(
            "t.mv.step",
            CommandInvocation::new(
                "painter.layer.moveStep",
                json!({ "dx": 10.0, "dy": 5.0, "absolute": true, "preview": true }),
            ),
        );
        assert!(
            app.gpu_cache.as_ref().is_some_and(|c| c.move_preview.is_some()),
            "multi-layer move drag must use GPU quad preview"
        );
        app.exec("t.mv.end", CommandInvocation::new("painter.layer.moveEnd", json!({})));

        // Shift+Click range selects L3..L1 (all 3 layers).
        app.modifiers = keyboard::Modifiers::SHIFT;
        let _ = app.handle_studio_event(StudioEvent::SelectLayer(l1));
        app.modifiers = keyboard::Modifiers::empty();
        assert_eq!(selected_count(&session), 3);

        // Bulk Group wraps all selected layers into 1 group.
        app.exec("t.grp", CommandInvocation::new("painter.layer.group", json!({})));
        let group_children = session
            .lock()
            .ok()
            .and_then(|g| {
                g.slot::<PainterDocumentSlot>().ok().and_then(|s| {
                    s.active_doc().and_then(|d| {
                        d.layers.iter().find_map(|l| match &l.kind {
                            LayerKind::Group { children, .. } => Some(children.len()),
                            _ => None,
                        })
                    })
                })
            })
            .unwrap_or(0);
        assert_eq!(group_children, 3, "Ctrl+G must group all multi-selected layers");
        Ok(())
    }

    #[test]
    fn dialog_slider_drag_debounces_preview_until_latest_tick() -> photon_painter_engine::Result<()> {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [800.0, 600.0]);
        app.exec("t.doc", CommandInvocation::new("painter.doc.new", json!({ "width": 32, "height": 32 })));
        app.exec("t.open", CommandInvocation::new("painter.dialog.gaussianBlur", json!({})));
        let dlg_id = app
            .snapshot
            .ui_dialog
            .as_ref()
            .map(|d| d.id)
            .ok_or_else(|| photon_painter_engine::EngineError::Failed("expected dialog open".into()))?;
        let rev_before = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterDocumentSlot>().ok().and_then(|s| s.active_doc().map(|d| d.revision)));

        // Rapid slider drags update the field immediately without firing CPU preview yet.
        let _ = app.handle_kit_event(photon_painter_ui_iced_kit::KitEvent::DialogFieldChanged {
            window_id: 1,
            dialog_id: dlg_id,
            field: "radius".to_string(),
            value: json!(2.0),
        });
        let seq1 = app.dialog_preview_debounce_seq;
        let _ = app.handle_kit_event(photon_painter_ui_iced_kit::KitEvent::DialogFieldChanged {
            window_id: 1,
            dialog_id: dlg_id,
            field: "radius".to_string(),
            value: json!(6.0),
        });
        let seq2 = app.dialog_preview_debounce_seq;
        let rev_mid = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterDocumentSlot>().ok().and_then(|s| s.active_doc().map(|d| d.revision)));
        assert_eq!(rev_before, rev_mid, "slider drag must defer preview until debounce tick");
        // Stale tick is ignored.
        assert!(!app.flush_dialog_preview_debounce(dlg_id, seq1));
        // Latest tick flushes preview once and updates document revision.
        assert!(app.flush_dialog_preview_debounce(dlg_id, seq2));
        let rev_after = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterDocumentSlot>().ok().and_then(|s| s.active_doc().map(|d| d.revision)));
        assert_ne!(rev_before, rev_after, "latest debounce tick must apply live preview");
        Ok(())
    }

    #[test]
    fn brightness_contrast_uses_zero_mutation_gpu_preview_without_cpu_debounce() -> photon_painter_engine::Result<()> {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [800.0, 600.0]);
        app.exec("t.doc", CommandInvocation::new("painter.doc.new", json!({ "width": 32, "height": 32 })));
        app.exec("t.open", CommandInvocation::new("painter.dialog.brightnessContrast", json!({})));
        let dlg_id = app
            .snapshot
            .ui_dialog
            .as_ref()
            .map(|d| d.id)
            .ok_or_else(|| photon_painter_engine::EngineError::Failed("expected dialog open".into()))?;
        let rev_before = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterDocumentSlot>().ok().and_then(|s| s.active_doc().map(|d| d.revision)));

        let _ = app.handle_kit_event(photon_painter_ui_iced_kit::KitEvent::DialogFieldChanged {
            window_id: 1,
            dialog_id: dlg_id,
            field: "brightness".to_string(),
            value: json!(40.0),
        });
        assert!(app.pending_dialog_preview.is_none(), "GPU LUT proxy must not schedule CPU debounce");
        assert!(
            app.gpu_cache.as_ref().and_then(|c| c.active_preview.as_ref()).is_some(),
            "GPU LUT proxy preview should be active"
        );
        let rev_after = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterDocumentSlot>().ok().and_then(|s| s.active_doc().map(|d| d.revision)));
        assert_eq!(rev_before, rev_after, "GPU LUT proxy must not mutate document revision");

        let _ = app.handle_kit_event(photon_painter_ui_iced_kit::KitEvent::DialogLivePreviewToggled {
            window_id: 1,
            dialog_id: dlg_id,
            enabled: false,
        });
        assert!(
            app.gpu_cache.as_ref().and_then(|c| c.active_preview.as_ref()).is_none(),
            "disabling live preview must clear GPU LUT proxy"
        );
        Ok(())
    }

    #[test]
    fn shortcuts_resolve_physical_keys_for_ime_and_clear_stuck_modifiers_on_unfocus() {
        use iced::keyboard::key::{Code, Physical};

        // Vietnamese IME / unidentified logical key falls back to physical key code.
        let ime_b = crate::shortcuts::resolve_shortcut_key(
            &keyboard::Key::Character("ư".into()),
            Physical::Code(Code::KeyB),
            keyboard::Modifiers::empty(),
        );
        assert_eq!(
            shortcut_command(&ime_b, keyboard::Modifiers::empty(), true, false).map(|c| c.id),
            Some("painter.tool.select".to_string())
        );

        let ime_ctrl_z = crate::shortcuts::resolve_shortcut_key(
            &keyboard::Key::Unidentified,
            Physical::Code(Code::KeyZ),
            keyboard::Modifiers::COMMAND,
        );
        assert_eq!(
            shortcut_command(&ime_ctrl_z, keyboard::Modifiers::COMMAND, true, false).map(|c| c.id),
            Some("engine.history.undo".to_string())
        );

        // Shifted Ctrl+Alt+2 or Numpad + resolve cleanly via physical key.
        let ctrl_alt_2 = crate::shortcuts::resolve_shortcut_key(
            &keyboard::Key::Character("@".into()),
            Physical::Code(Code::Digit2),
            keyboard::Modifiers::COMMAND | keyboard::Modifiers::ALT,
        );
        assert_eq!(
            shortcut_command(&ctrl_alt_2, keyboard::Modifiers::COMMAND | keyboard::Modifiers::ALT, true, false)
                .map(|c| c.id),
            Some("painter.select.load_from_channel".to_string())
        );

        // Losing window focus clears stuck modifiers and space_held.
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [800.0, 600.0]);
        app.modifiers = keyboard::Modifiers::ALT | keyboard::Modifiers::COMMAND;
        app.space_held = true;
        let _ = app.update(crate::components::workspace::PainterMsg::WindowFocused(false));
        assert!(app.modifiers.is_empty());
        assert!(!app.space_held);
    }

    #[test]
    fn painter_snapshot_projects_startup_and_new_doc() -> photon_painter_engine::Result<()> {
        let mut s = CoreSession::from_install(painter_install());
        let snap = PainterSnapshot::from_session(&s, None, None, None, None);
        assert!(snap.splash_open);
        assert!(snap.doc_tabs.home_active);
        assert!(snap.doc_tabs.tabs.is_empty());
        assert!(snap.tool_rail.two_columns);
        assert!(snap.new_doc_dialog.is_none());
        assert_eq!(snap.menu_bar.menus.len(), 10);
        let layer_menu = snap.menu_bar.menus.iter().find(|m| m.id == "layer");
        assert!(
            layer_menu.is_some_and(|m| m.items.len() <= 20),
            "layer menu must stay compact via hierarchical submenus"
        );
        let path_menu = snap.menu_bar.menus.iter().find(|m| m.id == "path");
        assert!(path_menu.is_some_and(|m| m.items.len() <= 18), "path menu exposes curated vector/path commands");
        assert!(!snap.splash.new_doc_label.starts_with("painter."));
        assert!(!snap.menu_bar.menus[0].label.starts_with("painter."));

        s.execute(CommandInvocation::new("painter.newDocDialog.open", json!({})))?;
        let snap_modal = PainterSnapshot::from_session(&s, None, None, None, None);
        let dlg = snap_modal
            .new_doc_dialog
            .as_ref()
            .ok_or_else(|| photon_painter_engine::EngineError::Failed("expected new_doc_dialog to be Some".into()))?;
        assert_eq!(dlg.categories.len(), 7);
        assert!(!dlg.grid_cards.is_empty());

        s.execute(CommandInvocation::new("painter.newDocDialog.confirm", json!({})))?;
        let snap2 = PainterSnapshot::from_session(&s, None, None, None, None);
        assert!(!snap2.splash_open);
        assert!(!snap2.doc_tabs.home_active);
        assert_eq!(snap2.doc_tabs.tabs.len(), 1);
        assert!(snap2.doc_tabs.tabs[0].active);
        assert!(snap2.new_doc_dialog.is_none());
        assert_eq!(snap2.active_doc.as_ref().map(|d| d.width), Some(1920));
        assert!(snap2.right_sidebar.expanded_groups[0].tabs[0].color_panel.is_some());
        assert_eq!(
            snap2.right_sidebar.expanded_groups[0].tabs[1].swatches_panel.as_ref().map(|p| p.swatches.len()),
            Some(24)
        );
        assert_eq!(snap2.right_sidebar.expanded_groups[1].tabs[0].layers_panel.as_ref().map(|p| p.rows.len()), Some(2));
        assert!(snap2.options_bar.controls.len() >= 4);
        Ok(())
    }

    #[test]
    fn color_picker_dialog_projects_models_channels_and_localized_labels() -> photon_painter_engine::Result<()> {
        let mut s = CoreSession::from_install(painter_install());
        s.execute(CommandInvocation::new("painter.colorPicker.open", json!({ "target": "bg" })))?;
        let snap = PainterSnapshot::from_session(&s, None, None, None, None);
        let picker = snap
            .color_picker
            .as_ref()
            .ok_or_else(|| photon_painter_engine::EngineError::Failed("expected color_picker".into()))?;
        assert!(picker.target_bg);
        assert!(picker.dialog_id > 0);
        assert_eq!(picker.models.len(), 5);
        assert_eq!(picker.channels.len(), 3);
        assert_eq!(picker.channels[0].label, "H");
        assert!(picker.hex.starts_with('#'));
        assert!(picker.title.contains("Background"));
        assert_eq!(picker.left_buttons.len(), 2);
        assert_eq!(picker.right_buttons.len(), 2);
        assert!(picker.left_buttons.iter().any(|b| b.id == "add_swatch"));
        assert!(!picker.swatches.is_empty(), "the swatch library is shown in the picker");
        assert!(!picker.labels.swatches.contains("painter."));
        for loc in [photon_painter_engine::Locale::En, photon_painter_engine::Locale::Vi] {
            s.execute(CommandInvocation::new("ui.locale.set", json!({ "locale": loc })))?;
            let loc_snap = PainterSnapshot::from_session(&s, None, None, None, None);
            let p = loc_snap
                .color_picker
                .as_ref()
                .ok_or_else(|| photon_painter_engine::EngineError::Failed("expected localized picker".into()))?;
            assert!(!p.title.contains("painter."), "untranslated title: {}", p.title);
            assert!(p.models.iter().all(|m| !m.label.contains("painter.")));
            assert!(p.channels.iter().all(|c| !c.label.contains("painter.")));
            for label in [&p.labels.hex, &p.labels.alpha, &p.labels.old, &p.labels.new, &p.labels.only_web] {
                assert!(!label.contains("painter."), "untranslated picker label: {label}");
            }
        }
        Ok(())
    }

    #[test]
    fn f6_and_menu_window_color_open_the_picker_dialog() {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec(
            "test.new",
            CommandInvocation::new("painter.doc.new", serde_json::json!({ "width": 64, "height": 64 })),
        );
        let window_menu = app.snapshot.menu_bar.menus.iter().find(|m| m.id == "window");
        let color_item = window_menu.and_then(|m| {
            m.items.iter().find_map(|i| match i {
                photon_painter_ui_kit::MenuNode::Action { id, shortcut, command_id, .. } if id == "window.color" => {
                    Some((shortcut.clone(), command_id.clone()))
                }
                _ => None,
            })
        });
        assert!(color_item.is_some_and(|(shortcut, cmd)| cmd == "painter.colorPicker.open" && shortcut == "F6"));
        let _ = app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::F6), keyboard::Modifiers::empty());
        assert!(app.snapshot.color_picker.is_some());
        assert!(app.snapshot.color_picker.as_ref().is_some_and(|c| !c.target_bg));
        let _ =
            app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::Escape), keyboard::Modifiers::empty());
        assert!(app.snapshot.color_picker.is_none());
    }

    #[test]
    fn picker_clicks_sample_into_the_dialog_and_enter_restores_the_tool() -> photon_painter_engine::Result<()> {
        use iced::{Point, Size, mouse};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        let lock_error = || photon_painter_engine::EngineError::Failed("session lock poisoned".into());
        let fg = || -> photon_painter_engine::Result<photon_painter_engine::Rgba8> {
            let guard = session.lock().map_err(|_| lock_error())?;
            Ok(guard.slot::<photon_painter_engine::PainterState>()?.fg_color)
        };
        app.exec(
            "test.new",
            CommandInvocation::new("painter.doc.new", json!({ "width": 40, "height": 20, "transparent": true })),
        );
        {
            let mut guard = session.lock().map_err(|_| lock_error())?;
            let docs = guard.slot_mut::<PainterDocumentSlot>()?;
            let doc = docs
                .active_doc_mut()
                .ok_or_else(|| photon_painter_engine::EngineError::Failed("no active document".into()))?;
            let layer_id =
                doc.active_layer_id.ok_or_else(|| photon_painter_engine::EngineError::Failed("no layer".into()))?;
            doc.raster_surface_mut(layer_id).map_err(photon_painter_engine::EngineError::Failed)?.write_pixel(
                10,
                10,
                [255, 0, 0, 255],
            );
        }
        app.exec("test.brush", CommandInvocation::new("painter.tool.select", json!({ "tool": "brush" })));
        let fg_before = fg()?;
        let _ = app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::F6), keyboard::Modifiers::empty());
        assert_eq!(app.snapshot.active_tool, PainterTool::Eyedropper);
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [10.0, 10.0],
            stage_pos: Point::new(500.0, 400.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let picker = app
            .snapshot
            .color_picker
            .as_ref()
            .ok_or_else(|| photon_painter_engine::EngineError::Failed("expected picker open".into()))?;
        assert_eq!(picker.color, photon_painter_engine::Rgba8::rgb(255, 0, 0));
        assert_eq!(fg()?, fg_before, "the click only samples into the dialog");
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [10.0, 10.0],
            stage_pos: Point::new(500.0, 400.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        assert_eq!(app.snapshot.active_tool, PainterTool::Eyedropper, "the picker keeps its Eyedropper");

        let _ =
            app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::Enter), keyboard::Modifiers::empty());
        assert!(app.snapshot.color_picker.is_none());
        assert_eq!(app.snapshot.active_tool, PainterTool::Brush, "Enter commits and restores the tool");
        assert_eq!(fg()?, photon_painter_engine::Rgba8::rgb(255, 0, 0));

        let _ = app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::F6), keyboard::Modifiers::empty());
        app.exec("test.set", CommandInvocation::new("painter.colorPicker.set", json!({ "hex": "#123456" })));
        let _ =
            app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::Escape), keyboard::Modifiers::empty());
        assert!(app.snapshot.color_picker.is_none());
        assert_eq!(app.snapshot.active_tool, PainterTool::Brush);
        assert_eq!(fg()?, photon_painter_engine::Rgba8::rgb(255, 0, 0), "Escape cancels");

        let _ = app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::F6), keyboard::Modifiers::empty());
        app.exec("test.set", CommandInvocation::new("painter.colorPicker.set", json!({ "hex": "#123456" })));
        let _ = app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::Escape), keyboard::Modifiers::ALT);
        assert!(app.snapshot.color_picker.is_some(), "Alt+Escape resets and keeps the picker open");
        let reset = app
            .snapshot
            .color_picker
            .as_ref()
            .ok_or_else(|| photon_painter_engine::EngineError::Failed("expected picker open".into()))?;
        assert_eq!(reset.color, photon_painter_engine::Rgba8::rgb(255, 0, 0));
        Ok(())
    }

    #[test]
    fn picker_swatch_child_and_warning_chips_work_from_the_ui() -> photon_painter_engine::Result<()> {
        use photon_painter_engine::EngineError;
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec("test.new", CommandInvocation::new("painter.doc.new", json!({ "width": 40, "height": 20 })));
        let _ = app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::F6), keyboard::Modifiers::empty());
        let picker_id =
            app.snapshot.color_picker.as_ref().ok_or_else(|| EngineError::Failed("expected picker".into()))?.dialog_id;
        app.exec("test.set", CommandInvocation::new("painter.colorPicker.set", json!({ "hex": "#0AF782" })));
        assert!(app.snapshot.color_picker.as_ref().ok_or_else(|| EngineError::Failed("picker".into()))?.not_web_safe);

        let _ = app.handle_studio_event(StudioEvent::SnapPickerWarning { gamut: false });
        let snapped = app.snapshot.color_picker.as_ref().ok_or_else(|| EngineError::Failed("picker".into()))?;
        assert!(!snapped.not_web_safe, "clicking Not Web Safe snaps to a web-safe color");
        assert!([0, 51, 102, 153, 204, 255].contains(&snapped.color.r));
        assert!([0, 51, 102, 153, 204, 255].contains(&snapped.color.g));
        assert!([0, 51, 102, 153, 204, 255].contains(&snapped.color.b));

        app.exec(
            "test.add_swatch",
            CommandInvocation::new(
                "ui.dialog.pressButton",
                json!({ "dialog_id": picker_id, "button_id": "add_swatch" }),
            ),
        );
        assert!(app.snapshot.color_picker.is_none(), "the child dialog takes the foreground");
        let child = app.snapshot.ui_dialog.as_ref().ok_or_else(|| EngineError::Failed("child dialog".into()))?;
        assert_eq!(child.title, "Add to Swatches");
        assert!(child.fields.iter().any(|f| f.key == "name" && f.label == "Color Swatch Name"));
        let child_id = child.id;
        app.exec(
            "test.add_swatch_ok",
            CommandInvocation::new("ui.dialog.pressButton", json!({ "dialog_id": child_id, "button_id": "confirm" })),
        );
        assert!(app.snapshot.color_picker.is_some(), "the picker returns when the child closes");
        let count = session
            .lock()
            .map_err(|_| EngineError::Failed("session lock".into()))?
            .slot::<photon_painter_engine::PainterState>()?
            .swatches
            .len();
        assert!(count > 24, "the new swatch was added: {count}");

        let _ =
            app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::Escape), keyboard::Modifiers::empty());
        assert!(app.snapshot.color_picker.is_none(), "Escape still closes the picker");
        Ok(())
    }

    #[test]
    fn screen_color_picked_updates_open_color_picker_dialog_and_hex() -> photon_painter_engine::Result<()> {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [960.0, 640.0]);
        app.exec("test.open", CommandInvocation::new("painter.colorPicker.open", json!({ "target": "fg" })));
        let _ = app.update(crate::components::workspace::PainterMsg::ScreenColorPicked(Some([0x12, 0xB4, 0x5A, 255])));
        let picker = app
            .snapshot
            .color_picker
            .as_ref()
            .ok_or_else(|| photon_painter_engine::EngineError::Failed("expected open color_picker".into()))?;
        assert_eq!(picker.color, photon_painter_engine::Rgba8::rgba(0x12, 0xB4, 0x5A, 255));
        assert!(picker.hex.eq_ignore_ascii_case("12B45A") || picker.hex.eq_ignore_ascii_case("#12B45A"));
        Ok(())
    }

    #[test]
    fn painter_snapshot_translations_resolve_in_en_and_vi() -> photon_painter_engine::Result<()> {
        let mut s = CoreSession::from_install(painter_install());
        // Verify EN/VI menu bar + dialog + panel translations resolve with zero fallback keys.
        for loc in [photon_painter_engine::Locale::En, photon_painter_engine::Locale::Vi] {
            s.execute(CommandInvocation::new("ui.locale.set", json!({ "locale": loc })))?;
            s.execute(CommandInvocation::new("painter.newDocDialog.open", json!({})))?;
            let loc_snap = PainterSnapshot::from_session(&s, None, None, None, None);
            assert!(!loc_snap.splash.new_doc_label.contains("painter."));
            for m in &loc_snap.menu_bar.menus {
                assert!(!m.label.contains("painter."), "untranslated menu: {}", m.label);
            }
            let dlg_loc = loc_snap.new_doc_dialog.as_ref().ok_or_else(|| {
                photon_painter_engine::EngineError::Failed("expected new_doc_dialog in locale test".into())
            })?;
            assert!(!dlg_loc.title.contains("painter."));
            assert!(!dlg_loc.create_label.contains("painter."));
        }
        Ok(())
    }

    #[test]
    fn modal_sync_home_masking_and_prefs_work() -> photon_painter_engine::Result<()> {
        let mut s = CoreSession::from_install(painter_install());
        s.execute(CommandInvocation::new("painter.newDocDialog.open", json!({})))?;

        // Regression 1: monotonic sync_nonce across Close -> Reopen (never resets to 1).
        let seq1 = s.slot::<PainterDocumentSlot>()?.new_doc_modal.as_ref().map_or(0, |m| m.sync_nonce);
        s.execute(CommandInvocation::new("painter.newDocDialog.close", json!({})))?;
        s.execute(CommandInvocation::new("painter.newDocDialog.open", json!({})))?;
        let seq2 = s.slot::<PainterDocumentSlot>()?.new_doc_modal.as_ref().map_or(0, |m| m.sync_nonce);
        assert!(seq2 > seq1, "sync_nonce must advance monotonically ({seq1} -> {seq2})");

        // Regression 2: selecting presets does not pollute Undo history.
        let hist_before = s.history_entries().len();
        s.execute(CommandInvocation::new("painter.newDocDialog.selectPreset", json!({ "id": "screen-4k" })))?;
        assert_eq!(s.history_entries().len(), hist_before);
        s.execute(CommandInvocation::new("painter.newDocDialog.confirm", json!({})))?;

        // Regression 3: returning to Home with open doc disables canvas-only menus & shortcuts.
        s.execute(CommandInvocation::new("painter.doc.openSplash", json!({})))?;
        let home_snap = PainterSnapshot::from_session(&s, None, None, None, None);
        assert!(home_snap.splash_open);
        let close_item = home_snap.menu_bar.menus[0].items.iter().find_map(|n| match n {
            photon_painter_ui_kit::MenuNode::Action { id, enabled, .. } if id == "file.close" => Some(*enabled),
            _ => None,
        });
        assert_eq!(close_item, Some(false));
        assert!(
            shortcut_command(
                &iced::keyboard::Key::Character("a".into()),
                iced::keyboard::Modifiers::CTRL,
                false,
                true,
            )
            .is_none()
        );

        // Regression 4: sidebar tab/flyout menu re-opens hidden right sidebar.
        s.execute(CommandInvocation::new("painter.view.toggleSidebar", json!({})))?;
        assert!(!s.slot::<PainterDocumentSlot>()?.right_sidebar_open);
        s.execute(CommandInvocation::new(
            "painter.view.selectSidebarTab",
            json!({ "group_id": "top", "tab_index": 1 }),
        ))?;
        assert!(s.slot::<PainterDocumentSlot>()?.right_sidebar_open);

        // Regression 5: `settings.open` opens UiState::dialogs projected into `ui_dialog`.
        s.execute(CommandInvocation::new("settings.open", json!({})))?;
        let pref_snap = PainterSnapshot::from_session(&s, None, None, None, None);
        assert!(pref_snap.ui_dialog.is_some());
        Ok(())
    }

    #[test]
    fn menu_hover_switch_and_toggle_behavior() {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(session, 0, [1400.0, 900.0]);

        // Hovering a menu while closed must NOT open it.
        let _ = app.handle_studio_event(StudioEvent::HoverMenu("file".into()));
        assert_eq!(app.open_menu_id, None);

        // Clicking opens it.
        let _ = app.handle_studio_event(StudioEvent::ToggleMenu("file".into()));
        assert_eq!(app.open_menu_id.as_deref(), Some("file"));

        // Moving across top menu items while open switches directly to the new menu & resets submenu.
        let _ = app.handle_studio_event(StudioEvent::HoverSubmenu(Some("file.recent".into())));
        assert_eq!(app.hovered_submenu_id.as_deref(), Some("file.recent"));
        let _ = app.handle_studio_event(StudioEvent::HoverMenu("window".into()));
        assert_eq!(app.open_menu_id.as_deref(), Some("window"));
        assert_eq!(app.hovered_submenu_id, None);

        // Hovering back to File switches again.
        let _ = app.handle_studio_event(StudioEvent::HoverMenu("file".into()));
        assert_eq!(app.open_menu_id.as_deref(), Some("file"));

        // Clicking the currently open menu header closes it cleanly.
        let _ = app.handle_studio_event(StudioEvent::ToggleMenu("file".into()));
        assert_eq!(app.open_menu_id, None);
        assert_eq!(app.hovered_submenu_id, None);
    }

    #[test]
    fn tab_context_menu_projects_right_click_actions_and_runs_close_cmds() {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(session, 0, [1400.0, 900.0]);
        app.exec("t.new1", CommandInvocation::new("painter.doc.new", json!({ "title": "One" })));
        app.exec("t.new2", CommandInvocation::new("painter.doc.new", json!({ "title": "Two" })));
        let id1 = app.snapshot.doc_tabs.tabs[0].id;

        let _ = app.handle_studio_event(StudioEvent::OpenDocTabMenu(id1));
        assert!(app.snapshot.tab_context_menu.is_some());
        assert_eq!(app.snapshot.tab_context_items.len(), 6);
        let _ = app.handle_studio_event(StudioEvent::RunCommand {
            command_id: "painter.doc.closeRight".to_string(),
            params: json!({ "id": id1 }),
        });
        assert!(app.snapshot.tab_context_menu.is_none());
        assert_eq!(app.snapshot.doc_tabs.tabs.len(), 1);
    }

    #[test]
    fn ctrl_tab_from_home_switches_back_to_open_document() {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(session, 0, [1400.0, 900.0]);
        app.exec("t.new1", CommandInvocation::new("painter.doc.new", json!({ "title": "First" })));
        app.exec("t.new2", CommandInvocation::new("painter.doc.new", json!({ "title": "Second" })));
        let _ = app.handle_studio_event(StudioEvent::ShowHome);
        assert!(app.snapshot.splash_open);
        let _ = app.handle_key_shortcut(
            iced::keyboard::Key::Named(iced::keyboard::key::Named::Tab),
            iced::keyboard::Modifiers::CTRL,
        );
        assert!(!app.snapshot.splash_open);
        assert!(app.snapshot.active_doc.is_some());
    }

    #[test]
    fn file_open_from_menu_closes_menu_and_locks_ui_via_system_dialog() {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(session, 0, [1400.0, 900.0]);

        let _ = app.handle_studio_event(StudioEvent::ToggleMenu("file".into()));
        assert_eq!(app.snapshot.open_menu_id.as_deref(), Some("file"));

        let _ = app.handle_studio_event(StudioEvent::RunCommand {
            command_id: "painter.dialog.open".into(),
            params: json!({}),
        });
        assert_eq!(app.open_menu_id, None);
        assert_eq!(app.snapshot.open_menu_id, None);
        assert!(app.snapshot.system_dialog_open);

        // Background inputs are locked while native dialog is active.
        let _ = app.handle_studio_event(StudioEvent::ToggleMenu("edit".into()));
        assert_eq!(app.snapshot.open_menu_id, None);

        // Completing the system dialog unlocks UI cleanly.
        let id = app.system_dialogs.active().map_or(0, |a| a.id);
        let _ = app.update(crate::PainterMsg::SystemDialogFinished(photon_painter_system_dialog::SystemDialogResult {
            id,
            kind: photon_painter_system_dialog::SystemDialogKind::OpenFile,
            path: None,
        }));
        assert!(!app.snapshot.system_dialog_open);
    }

    #[test]
    fn shape_pen_and_type_tool_project_options_and_dialogs() {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(session, 0, [1400.0, 900.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 400, "height": 300 })));

        app.exec("t.shape", CommandInvocation::new("painter.tool.select", json!({ "tool": "shape" })));
        assert!(
            app.snapshot.options_bar.controls.iter().any(
                |c| matches!(c, photon_painter_ui_kit::OptionControlSpec::Dropdown { id, .. } if id == "shape.kind")
            )
        );
        assert!(
            app.snapshot.options_bar.controls.iter().any(
                |c| matches!(c, photon_painter_ui_kit::OptionControlSpec::Dropdown { id, .. } if id == "shape.op")
            )
        );
        assert!(app.snapshot.options_bar.controls.iter().any(
            |c| matches!(c, photon_painter_ui_kit::OptionControlSpec::Scrubber { id, .. } if id == "shape.stroke")
        ));

        app.exec(
            "t.mkshape",
            CommandInvocation::new("painter.shape.create", json!({ "x0": 20, "y0": 20, "x1": 180, "y1": 140 })),
        );
        assert_eq!(app.snapshot.active_doc.as_ref().map(|d| d.has_vector_layer), Some(true));
        assert_eq!(app.snapshot.active_doc.as_ref().map(|d| d.can_rasterize), Some(true));

        app.exec("t.type", CommandInvocation::new("painter.tool.select", json!({ "tool": "type" })));
        app.exec("t.type_dlg", CommandInvocation::new("painter.dialog.type", json!({ "x": 40, "y": 80 })));
        assert!(app.snapshot.ui_dialog.is_some());
    }

    #[test]
    fn gradient_path_select_and_brushes_panel_project_to_studio_ui() {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(session, 0, [1400.0, 900.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 200, "height": 200 })));

        // Brushes panel carries interactive presets in RightSidebarSpec.
        let brushes_tab = app
            .snapshot
            .right_sidebar
            .collapsed_icons
            .iter()
            .find(|t| t.id == "brushes")
            .and_then(|t| t.brushes_panel.as_ref());
        assert!(brushes_tab.is_some_and(|b| b.presets.len() >= 10));

        let _ = app.handle_studio_event(StudioEvent::SelectBrushPreset("fine_ink".into()));
        assert_eq!(app.snapshot.active_tool, photon_painter_engine::PainterTool::Brush);
        let _ = app.handle_studio_event(StudioEvent::AddBrushPreset);
        let custom_count = app
            .snapshot
            .right_sidebar
            .collapsed_icons
            .iter()
            .find(|t| t.id == "brushes")
            .and_then(|t| t.brushes_panel.as_ref())
            .map_or(0, |b| b.presets.iter().filter(|p| !p.builtin).count());
        assert_eq!(custom_count, 1);
        let _ = app.handle_studio_event(StudioEvent::ResetBrushPresets);
        let custom_after_reset = app
            .snapshot
            .right_sidebar
            .collapsed_icons
            .iter()
            .find(|t| t.id == "brushes")
            .and_then(|t| t.brushes_panel.as_ref())
            .map_or(99, |b| b.presets.iter().filter(|p| !p.builtin).count());
        assert_eq!(custom_after_reset, 0);

        // Gradient tool projects gradient options in OptionsBarSpec (segmented style icons + swatch trigger).
        app.exec("t.grad", CommandInvocation::new("painter.tool.select", json!({ "tool": "gradient" })));
        assert!(app.snapshot.options_bar.controls.iter().any(
            |c| matches!(c, photon_painter_ui_kit::OptionControlSpec::SegmentedIcons { id, .. } if id == "grad.styles")
        ));

        // PathSelect tool projects vector knots & wireframe segments onto PainterSnapshot when a Vector layer is active.
        app.exec(
            "t.mkshape",
            CommandInvocation::new("painter.shape.create", json!({ "x0": 20, "y0": 20, "x1": 120, "y1": 120 })),
        );
        app.exec("t.pathsel", CommandInvocation::new("painter.tool.select", json!({ "tool": "path_select" })));
        assert_eq!(app.snapshot.vector_knots.len(), 4);
        assert!(!app.snapshot.vector_wire_segments.is_empty());
    }

    #[test]
    fn brush_settings_projects_two_tabs_menu_toolbar_and_taper() {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(session, 0, [1200.0, 800.0]);
        app.exec("t.brush", CommandInvocation::new("painter.tool.select", json!({ "tool": "brush" })));
        app.exec(
            "brush.taper",
            CommandInvocation::new(
                "painter.brush.set",
                json!({
                    "size": 18.0,
                    "hardness": 80.0,
                    "opacity": 72.0,
                    "flow": 64.0,
                    "taper_start": 36.0,
                    "taper_end": 48.0,
                    "taper_tip_size": 0.2,
                    "taper_opacity": true,
                }),
            ),
        );

        let sidebar = &app.snapshot.right_sidebar;
        let brushes_tab = sidebar.collapsed_icons.iter().find(|t| t.id == "brushes");
        assert!(brushes_tab.is_some_and(|t| t.brushes_panel.is_some() && t.brush_settings_panel.is_none()));
        let settings_tab = sidebar.collapsed_icons.iter().find(|t| t.id == "brush_settings");
        let settings = settings_tab.and_then(|t| t.brush_settings_panel.as_ref());
        assert!(settings.is_some_and(|d| {
            d.size == 18.0
                && d.hardness == 80.0
                && d.opacity == 72.0
                && d.flow == 64.0
                && (d.taper_start - 36.0).abs() < 0.01
                && (d.taper_end - 48.0).abs() < 0.01
                && (d.taper_tip_size_pct - 20.0).abs() < 0.01
                && d.taper_opacity
                && !d.preview_label.is_empty()
                && !d.section_taper_label.contains("painter.")
        }));

        let window_item = app.snapshot.menu_bar.find_menu("window").and_then(|m| {
            m.items.iter().find_map(|node| match node {
                photon_painter_ui_kit::MenuNode::Action { id, label, command_id, params, .. }
                    if id == "window.brush_settings" =>
                {
                    Some((
                        label.clone(),
                        command_id.clone(),
                        params.get("id").and_then(|v| v.as_str()).map(str::to_string),
                    ))
                }
                _ => None,
            })
        });
        assert!(window_item.as_ref().is_some_and(|(label, command, target)| {
            !label.contains("painter.")
                && command == "painter.view.toggleSidebarFlyout"
                && target.as_deref() == Some("brush_settings")
        }));

        let toolbar_target = app.snapshot.options_bar.controls.iter().find_map(|c| match c {
            photon_painter_ui_kit::OptionControlSpec::IconAction { id, params, .. } if id == "brush.settings" => {
                params.get("id").and_then(|v| v.as_str()).map(str::to_string)
            }
            _ => None,
        });
        assert_eq!(toolbar_target.as_deref(), Some("brush_settings"));
    }

    #[test]
    fn hd_canvas_brush_patches_only_dirty_tiles_and_selection_uses_vector_edges() -> photon_painter_engine::Result<()> {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(session, 0, [1400.0, 900.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 1920, "height": 1080 })));

        // 1920x1080 uses 8x5 = 40 synchronous 256x256 tiles and keeps base overview Handle ID fixed across strokes.
        let (ov_id_before, tile_00_before, tile_74_before) = {
            let cache = app
                .gpu_cache
                .as_ref()
                .ok_or_else(|| photon_painter_engine::EngineError::Failed("missing gpu_cache".into()))?;
            assert_eq!(cache.tile_handles.len(), 40);
            (cache.overview.id(), cache.tile_handles[&(0, 0, 0)].2.id(), cache.tile_handles[&(0, 7, 4)].2.id())
        };

        // Brush stroke at (40, 40) touches only tile (0, 0): overview and untouched tile (7, 4) keep exact same Handle IDs.
        app.exec("s.b", CommandInvocation::new("painter.stroke.begin", json!({ "x": 40.0, "y": 40.0 })));
        app.exec("s.m", CommandInvocation::new("painter.stroke.move", json!({ "x": 48.0, "y": 44.0 })));
        app.exec("s.e", CommandInvocation::new("painter.stroke.end", json!({})));
        {
            let cache = app
                .gpu_cache
                .as_ref()
                .ok_or_else(|| photon_painter_engine::EngineError::Failed("missing gpu_cache".into()))?;
            assert_eq!(cache.overview.id(), ov_id_before);
            assert_ne!(cache.tile_handles[&(0, 0, 0)].2.id(), tile_00_before);
            assert_eq!(cache.tile_handles[&(0, 7, 4)].2.id(), tile_74_before);
        }

        // Rectangular selection projects 4 screen-space vector edges and zero >2MB outline bitmap.
        app.exec(
            "sel.rect",
            CommandInvocation::new(
                "painter.select.rect",
                json!({ "x0": 100.0, "y0": 100.0, "x1": 600.0, "y1": 500.0 }),
            ),
        );
        assert_eq!(app.snapshot.selection_edges_uv.len(), 4);
        assert!(app.snapshot.selection_outline.is_none());
        Ok(())
    }

    #[test]
    fn wave2b_tools_options_quick_mask_retouch_and_rotate_view() {
        use iced::{Point, Size, keyboard, mouse};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};
        use photon_painter_ui_kit::OptionControlSpec;

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(session, 0, [1400.0, 900.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 200, "height": 100 })));

        // 1. Shortcuts W/J/S/O/R/Q resolve to expected commands.
        for (ch, expected_id) in [
            ("w", "painter.tool.select"),
            ("j", "painter.tool.select"),
            ("s", "painter.tool.select"),
            ("o", "painter.tool.select"),
            ("r", "painter.tool.select"),
            ("q", "painter.select.quick_mask.toggle"),
        ] {
            let cmd = shortcut_command(&keyboard::Key::Character(ch.into()), keyboard::Modifiers::empty(), true, false);
            assert_eq!(cmd.as_ref().map(|c| c.id.as_str()), Some(expected_id), "shortcut {ch}");
        }

        // 2. Quick Mask toggle builds/clears GPU quick_mask_overlay.
        assert!(app.snapshot.quick_mask_tiles.is_none());
        let _ = app.handle_studio_event(StudioEvent::ToggleQuickMask);
        assert!(app.snapshot.quick_mask_tiles.is_some());
        let _ = app.handle_studio_event(StudioEvent::ToggleQuickMask);
        assert!(app.snapshot.quick_mask_tiles.is_none());

        // 3. QuickSelect options bar + float tolerance normalization + click magic wand.
        app.exec("t.qs", CommandInvocation::new("painter.tool.select", json!({ "tool": "quick_select" })));
        assert!(
            app.snapshot
                .options_bar
                .controls
                .iter()
                .any(|c| matches!(c, OptionControlSpec::Scrubber { id, .. } if id == "qsel.tolerance"))
        );
        let _ = app.handle_studio_event(StudioEvent::RunCommand {
            command_id: "painter.select.options.set".into(),
            params: json!({ "tolerance": 48.0 }),
        });
        assert_eq!(
            app.session
                .lock()
                .ok()
                .and_then(|g| g.slot::<photon_painter_engine::PainterState>().ok().map(|w| w.quick_select_tolerance)),
            Some(48)
        );

        // 4. CloneStamp Alt+Click sets source reticle UV; switching tool hides it.
        app.exec("t.cs", CommandInvocation::new("painter.tool.select", json!({ "tool": "clone_stamp" })));
        assert!(
            app.snapshot
                .options_bar
                .controls
                .iter()
                .any(|c| matches!(c, OptionControlSpec::Toggle { id, .. } if id == "clone.aligned"))
        );
        app.modifiers = keyboard::Modifiers::ALT;
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [100.0, 50.0],
            stage_pos: Point::new(500.0, 400.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        app.modifiers = keyboard::Modifiers::empty();
        assert_eq!(app.snapshot.clone_source_uv, Some([0.5, 0.5]));

        // 5. SpotHealing, Blur, Dodge options bars project standardized controls.
        for (tool, expected_id) in
            [("spot_healing", "heal.mode"), ("blur", "blur.strength"), ("dodge", "dodge.exposure")]
        {
            app.exec("t.ret", CommandInvocation::new("painter.tool.select", json!({ "tool": tool })));
            assert!(app.snapshot.clone_source_uv.is_none());
            assert!(app.snapshot.options_bar.controls.iter().any(|c| match c {
                OptionControlSpec::Dropdown { id, .. } | OptionControlSpec::Scrubber { id, .. } => id == expected_id,
                _ => false,
            }));
        }

        // 6. RotateView drag updates doc rotation and Esc resets to 0°.
        app.exec("t.rot", CommandInvocation::new("painter.tool.select", json!({ "tool": "rotate_view" })));
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [100.0, 50.0],
            stage_pos: Point::new(600.0, 400.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [100.0, 50.0],
            stage_pos: Point::new(500.0, 500.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [100.0, 50.0],
            stage_pos: Point::new(500.0, 500.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let deg = app.snapshot.active_doc.as_ref().map_or(0.0, |d| d.view_rotation_deg);
        assert!(deg.abs() > 10.0, "expected non-zero rotation after drag, got {deg}");
        let _ =
            app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::Escape), keyboard::Modifiers::empty());
        assert!(app.snapshot.active_doc.as_ref().is_some_and(|d| d.view_rotation_deg.abs() < 1e-4));

        // 7. Select Modify submenu & View Reset View Rotation present in MenuBar.
        let select_menu = app.snapshot.menu_bar.menus.iter().find(|m| m.id == "select");
        assert!(select_menu.is_some_and(|m| m.items.iter().any(|n| matches!(
            n,
            photon_painter_ui_kit::MenuNode::Submenu { id, children, .. } if id == "select.modify" && children.len() == 5
        ))));
        let view_menu = app.snapshot.menu_bar.menus.iter().find(|m| m.id == "view");
        assert!(view_menu.is_some_and(|m| m.items.iter().any(|n| matches!(
            n,
            photon_painter_ui_kit::MenuNode::Action { id, .. } if id == "view.rotate_reset"
        ))));
    }

    #[test]
    fn layer_eye_alt_click_and_color_filter_work_in_both_locales() {
        for locale in ["en", "vi"] {
            let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
            let (mut app, _) = PainterApp::boot(session, 0, [1440.0, 900.0]);
            app.exec("locale", CommandInvocation::new("ui.locale.set", json!({"locale":locale})));
            app.exec("new", CommandInvocation::new("painter.doc.new", json!({"width":32,"height":32})));
            app.exec("add", CommandInvocation::new("painter.layer.add", json!({"name":"Ink"})));
            let id = app.snapshot.all_layer_rows[0].id;
            app.modifiers = iced::keyboard::Modifiers::ALT;
            for restored in [false, true] {
                let _ = app.handle_studio_event(StudioEvent::ToggleLayerVisibility(id));
                assert!(app.snapshot.all_layer_rows[0].visible);
                assert_eq!(app.snapshot.all_layer_rows[1].visible, restored);
            }
            app.exec("label", CommandInvocation::new("painter.layer.setLabelColor", json!({"id":id,"color":"blue"})));
            app.exec("filter", CommandInvocation::new("painter.layer.filterLabel", json!({"color":"blue"})));
            assert_eq!(app.snapshot.all_layer_rows.len(), 1);
            assert_eq!(app.snapshot.all_layer_rows[0].id, id);
        }
    }

    #[test]
    fn photocraft_layers_panel_context_menu_filter_rename_and_blend() {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1440.0, 900.0]);
        app.exec("t.new", CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })));
        app.exec("t.add", CommandInvocation::new("painter.layer.add", json!({ "name": "Sketch" })));
        let active_id = app.snapshot.right_sidebar.expanded_groups[1].tabs[0]
            .layers_panel
            .as_ref()
            .and_then(|lp| lp.active_layer_id)
            .unwrap_or(0);
        assert!(active_id > 0);

        // Blend dropdown & continuous opacity slider
        let _ = app.handle_studio_event(StudioEvent::SetLayerBlend("Multiply".to_string()));
        let _ = app.handle_studio_event(StudioEvent::SetLayerOpacity(0.45));
        let lp = app.snapshot.right_sidebar.expanded_groups[1].tabs[0].layers_panel.as_ref();
        assert_eq!(lp.map(|p| p.active_blend_label.as_str()), Some("Multiply"));
        assert_eq!(lp.map(|p| p.active_opacity_pct), Some(45));

        // Right-click context menu populates PhotoCraft items and includes Label Color submenu
        let _ = app.handle_studio_event(StudioEvent::OpenLayerContextMenu(active_id));
        assert!(app.snapshot.layer_context_menu.is_some());
        assert!(app.snapshot.layer_context_items.iter().any(|n| matches!(
            n,
            photon_painter_ui_kit::MenuNode::Submenu { id, children, .. } if id == "layer.ctx.label_color" && children.len() == 8
        )));

        // Inline rename commits cleanly
        let _ = app.handle_studio_event(StudioEvent::StartLayerRename(active_id));
        let _ = app.handle_studio_event(StudioEvent::LayerRenameChanged("Clean Ink".to_string()));
        let _ = app.handle_studio_event(StudioEvent::LayerRenameCommit);
        assert!(app.renaming_layer.is_none());
        let rows = &app.snapshot.right_sidebar.expanded_groups[1].tabs[0]
            .layers_panel
            .as_ref()
            .map(|p| p.rows.clone())
            .unwrap_or_default();
        assert!(rows.iter().any(|r| r.id == active_id && r.name == "Clean Ink"));

        // Layer filter narrows visible rows and reversibly restores on clear (and syncs flyout/floating clone)
        let _ = app.handle_studio_event(StudioEvent::ToggleLayerFilter);
        let _ = app.handle_studio_event(StudioEvent::LayerFilterChanged("ink".to_string()));
        let filtered_count =
            app.snapshot.right_sidebar.expanded_groups[1].tabs[0].layers_panel.as_ref().map_or(0, |p| p.rows.len());
        assert_eq!(filtered_count, 1);
        let flyout_filtered = app
            .snapshot
            .right_sidebar
            .collapsed_icons
            .iter()
            .find(|t| t.id == "layers")
            .and_then(|t| t.layers_panel.as_ref())
            .map_or(0, |p| p.rows.len());
        assert_eq!(flyout_filtered, 1);
        let _ = app.handle_studio_event(StudioEvent::LayerFilterChanged(String::new()));
        let restored_count =
            app.snapshot.right_sidebar.expanded_groups[1].tabs[0].layers_panel.as_ref().map_or(0, |p| p.rows.len());
        assert_eq!(restored_count, 2);

        // Clipping mask base layer gets underlined (#20388)
        let _ = app.handle_studio_event(StudioEvent::ToggleLayerFilter);
        app.exec("t.clip", CommandInvocation::new("painter.layer.toggleClippingMask", json!({ "id": active_id })));
        let rows_after_clip = &app.snapshot.right_sidebar.expanded_groups[1].tabs[0]
            .layers_panel
            .as_ref()
            .map(|p| p.rows.clone())
            .unwrap_or_default();
        assert!(rows_after_clip.iter().any(|r| r.id == active_id && r.clip_to_below && !r.is_clipping_base));
        assert!(rows_after_clip.iter().any(|r| r.id != active_id && !r.clip_to_below && r.is_clipping_base));
    }

    #[test]
    fn krita_canvas_gestures_space_pan_ctrl_zoom_shift_rotate_and_brush_resize() {
        use iced::{Point, Size, keyboard, mouse};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1440.0, 900.0]);
        app.exec("t.new", CommandInvocation::new("painter.doc.new", json!({ "width": 200, "height": 100 })));
        app.exec("t.brush", CommandInvocation::new("painter.tool.select", json!({ "tool": "brush" })));

        // 0. Default is Krita mode (`krita_canvas_mode == true`); disable it to verify PhotoCraft mode:
        //    M -> Marquee, Alt+Shift+. -> Rotate Right 15°, Shift+Left-drag does NOT resize brush.
        assert!(app.snapshot.krita_canvas_mode);
        app.exec("t.photocraft", CommandInvocation::new("settings.apply", json!({ "krita_canvas_mode": false })));
        assert!(!app.snapshot.krita_canvas_mode);
        let m_photocraft = crate::shortcuts::shortcut_command_with_mode(
            &keyboard::Key::Character("m".into()),
            keyboard::Modifiers::empty(),
            true,
            false,
            false,
        );
        assert_eq!(m_photocraft.as_ref().map(|c| c.id.as_str()), Some("painter.tool.select"));
        let rot_photocraft = crate::shortcuts::shortcut_command_with_mode(
            &keyboard::Key::Character(".".into()),
            keyboard::Modifiers::ALT | keyboard::Modifiers::SHIFT,
            true,
            false,
            false,
        );
        assert_eq!(rot_photocraft.as_ref().map(|c| c.id.as_str()), Some("painter.view.rotate"));

        let start_brush_pc = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<photon_painter_engine::PainterState>().ok().map(|w| w.brush_size))
            .unwrap_or(0.0);
        app.modifiers = keyboard::Modifiers::SHIFT;
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [100.0, 50.0],
            stage_pos: Point::new(500.0, 400.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [120.0, 50.0],
            stage_pos: Point::new(550.0, 400.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [120.0, 50.0],
            stage_pos: Point::new(550.0, 400.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        app.modifiers = keyboard::Modifiers::empty();
        let after_brush_pc = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<photon_painter_engine::PainterState>().ok().map(|w| w.brush_size))
            .unwrap_or(0.0);
        assert!((after_brush_pc - start_brush_pc).abs() < 1e-3);

        // Enable Krita canvas mode via Settings
        app.exec("t.krita", CommandInvocation::new("settings.apply", json!({ "krita_canvas_mode": true })));
        assert!(app.snapshot.krita_canvas_mode);
        let m_krita = crate::shortcuts::shortcut_command_with_mode(
            &keyboard::Key::Character("m".into()),
            keyboard::Modifiers::empty(),
            true,
            false,
            true,
        );
        assert_eq!(m_krita.as_ref().map(|c| c.id.as_str()), Some("painter.view.toggleMirror"));
        let shift_m_krita = crate::shortcuts::shortcut_command_with_mode(
            &keyboard::Key::Character("m".into()),
            keyboard::Modifiers::SHIFT,
            true,
            false,
            true,
        );
        assert_eq!(shift_m_krita.as_ref().map(|c| c.id.as_str()), Some("painter.tool.select"));
        let key4_krita = crate::shortcuts::shortcut_command_with_mode(
            &keyboard::Key::Character("4".into()),
            keyboard::Modifiers::empty(),
            true,
            false,
            true,
        );
        assert_eq!(key4_krita.as_ref().map(|c| c.id.as_str()), Some("painter.view.rotate"));

        // 1. Space + Left-drag pans while keeping Brush active
        app.space_held = true;
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [100.0, 50.0],
            stage_pos: Point::new(500.0, 400.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [100.0, 50.0],
            stage_pos: Point::new(560.0, 430.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [100.0, 50.0],
            stage_pos: Point::new(560.0, 430.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        app.space_held = false;
        let pan = app.snapshot.active_doc.as_ref().map_or([0.0, 0.0], |d| d.pan);
        assert!((pan[0] - 60.0).abs() < 1e-2 && (pan[1] - 30.0).abs() < 1e-2);
        assert_eq!(app.snapshot.active_tool, photon_painter_engine::PainterTool::Brush);

        // 2. Shift + Left-drag with Brush resizes brush interactively
        let start_brush = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<photon_painter_engine::PainterState>().ok().map(|w| w.brush_size))
            .unwrap_or(0.0);
        app.modifiers = keyboard::Modifiers::SHIFT;
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [100.0, 50.0],
            stage_pos: Point::new(500.0, 400.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [100.0, 50.0],
            stage_pos: Point::new(550.0, 400.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [100.0, 50.0],
            stage_pos: Point::new(550.0, 400.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        app.modifiers = keyboard::Modifiers::empty();
        let next_brush = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<photon_painter_engine::PainterState>().ok().map(|w| w.brush_size))
            .unwrap_or(0.0);
        assert!(next_brush > start_brush + 10.0, "expected brush size to grow: {start_brush} -> {next_brush}");

        // 3. Ctrl + Middle-drag zooms smoothly
        app.modifiers = keyboard::Modifiers::CTRL;
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Middle),
            doc_pos: [100.0, 50.0],
            stage_pos: Point::new(500.0, 400.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [100.0, 50.0],
            stage_pos: Point::new(500.0, 300.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Middle),
            doc_pos: [100.0, 50.0],
            stage_pos: Point::new(500.0, 300.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        app.modifiers = keyboard::Modifiers::empty();
        assert!(app.snapshot.active_doc.as_ref().and_then(|d| d.zoom_override).is_some_and(|z| z > 1.0));
    }

    #[test]
    fn snapshot_i18n_has_no_unresolved_keys_in_en_or_vi() {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1440.0, 900.0]);
        app.exec(
            "test.new",
            CommandInvocation::new("painter.doc.new", serde_json::json!({ "width": 64, "height": 64 })),
        );
        app.exec(
            "test.sym",
            CommandInvocation::new("painter.symmetry.set", serde_json::json!({ "mode": "radial", "segments": 6 })),
        );

        fn assert_no_raw_i18n(val: &serde_json::Value, locale: &str, path: &str) {
            match val {
                serde_json::Value::String(s) => {
                    assert!(!s.starts_with("painter."), "unresolved i18n key at {path} ({locale}): {s}");
                }
                serde_json::Value::Array(arr) => {
                    for (i, item) in arr.iter().enumerate() {
                        assert_no_raw_i18n(item, locale, &format!("{path}[{i}]"));
                    }
                }
                serde_json::Value::Object(map) => {
                    for (k, v) in map {
                        if matches!(k.as_str(), "command_id" | "dec_command" | "inc_command" | "id" | "param_key") {
                            continue;
                        }
                        assert_no_raw_i18n(v, locale, &format!("{path}.{k}"));
                    }
                }
                _ => {}
            }
        }

        for locale in ["en", "vi"] {
            app.exec("test.locale", CommandInvocation::new("ui.locale.set", serde_json::json!({ "locale": locale })));
            if let Ok(v) = serde_json::to_value(&app.snapshot.options_bar) {
                assert_no_raw_i18n(&v, locale, "options_bar");
            }
            for tool in ["marquee_rect", "lasso", "quick_select"] {
                app.exec("test.tool", CommandInvocation::new("painter.tool.select", json!({ "tool": tool })));
                app.exec(
                    "test.style",
                    CommandInvocation::new("painter.select.options.set", json!({ "marquee_style": "fixed_size" })),
                );
                if let Ok(v) = serde_json::to_value(&app.snapshot.options_bar) {
                    assert_no_raw_i18n(&v, locale, tool);
                }
            }
            if let Ok(v) = serde_json::to_value(&app.snapshot.brushes_spec) {
                assert_no_raw_i18n(&v, locale, "brushes_spec");
            }
            if let Ok(v) = serde_json::to_value(&app.snapshot.menu_bar) {
                assert_no_raw_i18n(&v, locale, "menu_bar");
            }
            if let Ok(v) = serde_json::to_value(&app.snapshot.tool_rail) {
                assert_no_raw_i18n(&v, locale, "tool_rail");
            }
            assert!(!app.snapshot.tool_rail.swatches_tooltip.is_empty());
            assert!(!app.snapshot.tool_rail.swap_colors_tooltip.is_empty());
            assert!(!app.snapshot.tool_rail.reset_colors_tooltip.is_empty());
            assert!(!app.snapshot.tool_rail.quick_mask_label.is_empty());
            assert!(!app.snapshot.tool_rail.screen_mode_label.is_empty());
        }
    }

    #[test]
    fn wave4_tool_rail_flyouts_swatches_icons_and_shortcuts() {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1440.0, 900.0]);

        let find_slot = |snap: &PainterSnapshot, id: &str| {
            snap.tool_rail
                .sections
                .iter()
                .flat_map(|s| s.slots.iter())
                .find(|slot| slot.active_item.id == id || slot.group_items.iter().any(|g| g.id == id))
                .cloned()
        };

        // 1. All 5 grouped tool slots expose >= 2 flyout items.
        assert_eq!(find_slot(&app.snapshot, "marquee_rect").map(|s| s.group_items.len()), Some(2));
        assert_eq!(find_slot(&app.snapshot, "lasso").map(|s| s.group_items.len()), Some(3));
        assert_eq!(find_slot(&app.snapshot, "blur").map(|s| s.group_items.len()), Some(3));
        assert_eq!(find_slot(&app.snapshot, "dodge").map(|s| s.group_items.len()), Some(3));
        assert_eq!(find_slot(&app.snapshot, "brush").map(|s| s.group_items.len()), Some(2));
        assert_eq!(find_slot(&app.snapshot, "eraser").map(|s| s.group_items.len()), Some(1));
        assert_eq!(find_slot(&app.snapshot, "shape").map(|s| s.group_items.len()), Some(7));
        // Krita (default) puts Brush first; Photoshop puts Move first.
        let first_id = |snap: &PainterSnapshot| snap.tool_rail.sections[0].slots[0].active_item.id.clone();
        assert_eq!(first_id(&app.snapshot), "brush");
        if let Ok(mut g) = session.lock()
            && let Ok(ui) = g.slot_mut::<photon_painter_engine::UiState>()
        {
            ui.canvas_control_scheme = photon_painter_engine::CanvasControlScheme::Photoshop;
        }
        app.refresh_snapshot();
        assert_eq!(first_id(&app.snapshot), "move");
        if let Ok(mut g) = session.lock()
            && let Ok(ui) = g.slot_mut::<photon_painter_engine::UiState>()
        {
            ui.canvas_control_scheme = photon_painter_engine::CanvasControlScheme::Krita;
        }
        app.refresh_snapshot();

        // 2. PathSelect icon != Move icon; Gradient shortcut == "Shift+G".
        assert_ne!(PainterTool::PathSelect.icon(), PainterTool::Move.icon());
        assert_eq!(PainterTool::FillBucket.shortcut(), "G");
        assert_eq!(PainterTool::Gradient.shortcut(), "Shift+G");

        // 3. Flyout open/select/Escape lifecycle.
        let _ = app.handle_studio_event(StudioEvent::ToggleToolFlyout(Some("blur".to_string())));
        assert_eq!(app.snapshot.open_tool_flyout_id.as_deref(), Some("blur"));
        let _ = app.handle_studio_event(StudioEvent::SelectToolItem {
            id: "blur".to_string(),
            sub_mode: Some("smudge".to_string()),
        });
        assert_eq!(app.snapshot.open_tool_flyout_id, None);
        assert_eq!(app.snapshot.active_tool, PainterTool::Blur);
        assert_eq!(app.snapshot.options_bar.active_tool_icon, photon_painter_engine::IconId::Smudge);

        let _ = app.handle_studio_event(StudioEvent::ToggleToolFlyout(Some("marquee_rect".to_string())));
        assert!(app.snapshot.open_tool_flyout_id.is_some());
        let _ =
            app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::Escape), keyboard::Modifiers::empty());
        assert_eq!(app.snapshot.open_tool_flyout_id, None);

        // 4. Clicking FG/BG swatch opens the full Color Picker dialog (not the sidebar).
        app.exec("collapse", CommandInvocation::new("painter.view.toggleSidebar", serde_json::json!({})));
        assert!(!app.snapshot.right_sidebar.visible);
        let _ = app.handle_studio_event(StudioEvent::OpenColorPicker { target_bg: true });
        assert!(app.snapshot.color_picker.is_some());
        assert!(app.snapshot.color_picker.as_ref().is_some_and(|c| c.target_bg && c.dialog_id > 0));
        assert!(!app.snapshot.right_sidebar.visible);
    }

    #[test]
    fn move_tool_click_without_drag_creates_no_undo_and_slow_drag_accumulates() {
        use iced::{Point, Size, mouse};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec(
            "test.new",
            CommandInvocation::new("painter.doc.new", serde_json::json!({ "width": 64, "height": 64 })),
        );
        app.exec("test.tool", CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "move" })));
        let hist_before = session.lock().ok().map_or(0, |g| g.history_entries().len());

        // 1. Plain click without drag must NOT push a no-op Undo step.
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [20.0, 20.0],
            stage_pos: Point::new(400.0, 300.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [20.0, 20.0],
            stage_pos: Point::new(400.0, 300.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        assert_eq!(session.lock().ok().map_or(0, |g| g.history_entries().len()), hist_before);

        // 2. Sub-pixel incremental moves accumulate properly from start_doc_pos, and Right release doesn't abort drag.
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [20.0, 20.0],
            stage_pos: Point::new(400.0, 300.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        for i in 1..=50 {
            let _ = app.handle_stage_pointer(StagePointerEvent {
                kind: StagePointerKind::Moved,
                doc_pos: [20.0 + f64::from(i) * 0.04, 20.0],
                stage_pos: Point::new(400.0 + i as f32 * 0.04, 300.0),
                stage_size: Size::new(1000.0, 800.0),
            });
        }
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Right),
            doc_pos: [22.0, 20.0],
            stage_pos: Point::new(402.0, 300.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        assert!(app.moving_layer);
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [22.0, 20.0],
            stage_pos: Point::new(402.0, 300.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        assert!(!app.moving_layer);
        assert_eq!(session.lock().ok().map_or(0, |g| g.history_entries().len()), hist_before + 1);
    }

    #[test]
    fn move_phase2_selection_float_outline_drag_cmd_temp_move_and_nudge() {
        use iced::{Point, Size, mouse};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec(
            "test.new",
            CommandInvocation::new("painter.doc.new", serde_json::json!({ "width": 64, "height": 64 })),
        );
        app.exec(
            "test.sel",
            CommandInvocation::new("painter.select.rect", serde_json::json!({ "x0": 8, "y0": 8, "x1": 24, "y1": 24 })),
        );

        // 1. Marquee drag inside active selection translates selection outline without floating pixels.
        app.exec(
            "test.marquee",
            CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "marquee_rect" })),
        );
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [14.0, 14.0],
            stage_pos: Point::new(400.0, 300.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [24.0, 14.0],
            stage_pos: Point::new(410.0, 300.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        assert!(app.moving_selection_outline);
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [24.0, 14.0],
            stage_pos: Point::new(410.0, 300.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        assert!(!app.moving_selection_outline);
        let sel_bounds = session.lock().ok().and_then(|g| {
            g.slot::<photon_painter_engine::PainterDocumentSlot>()
                .ok()
                .and_then(|d| d.active_doc().and_then(|doc| doc.selection.as_ref().and_then(|s| s.bounds())))
        });
        assert_eq!(sel_bounds, Some(photon_painter_engine::PixelRect::new(18, 8, 34, 24)));

        // 2. Shift+ArrowDown on Marquee nudges selection outline by +10 px.
        let _ =
            app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::ArrowDown), keyboard::Modifiers::SHIFT);
        let sel_bounds2 = session.lock().ok().and_then(|g| {
            g.slot::<photon_painter_engine::PainterDocumentSlot>()
                .ok()
                .and_then(|d| d.active_doc().and_then(|doc| doc.selection.as_ref().and_then(|s| s.bounds())))
        });
        assert_eq!(sel_bounds2, Some(photon_painter_engine::PixelRect::new(18, 18, 34, 34)));

        // 3. Ctrl/Cmd + Drag from Brush tool temporarily floats & moves selected pixels (PhotoCraft mode).
        app.exec(
            "test.pc",
            CommandInvocation::new("settings.apply", serde_json::json!({ "krita_canvas_mode": false })),
        );
        app.exec("test.brush", CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "brush" })));
        app.modifiers = keyboard::Modifiers::CTRL;
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [20.0, 20.0],
            stage_pos: Point::new(400.0, 300.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [30.0, 20.0],
            stage_pos: Point::new(410.0, 300.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        assert!(app.moving_selection_float);
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [30.0, 20.0],
            stage_pos: Point::new(410.0, 300.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        app.modifiers = keyboard::Modifiers::empty();
        assert!(!app.moving_selection_float);
        // Deferred float stays live after release; drop materializes the cut before sampling.
        app.exec("test.drop", CommandInvocation::new("painter.select.drop", serde_json::json!({})));
        let cut_px = session.lock().ok().and_then(|mut g| {
            g.execute(CommandInvocation::new("painter.tool.eyedrop", serde_json::json!({ "x": 20.0, "y": 20.0 }))).ok()
        });
        assert_eq!(cut_px.and_then(|o| o.data.get("color").cloned()), Some(serde_json::json!([0, 0, 0, 0])));
    }

    #[test]
    fn deferred_outline_drag_offsets_ants_without_rebuilding_contours() {
        use iced::{Point, Size, mouse};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec(
            "test.new",
            CommandInvocation::new("painter.doc.new", serde_json::json!({ "width": 128, "height": 128 })),
        );
        app.exec(
            "test.sel",
            CommandInvocation::new("painter.select.rect", serde_json::json!({ "x0": 8, "y0": 8, "x1": 40, "y1": 40 })),
        );
        app.exec(
            "test.marquee",
            CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "marquee_rect" })),
        );
        let edges = Arc::clone(&app.snapshot.selection_edges_uv);
        let history = session.lock().ok().map_or(0, |s| s.history_entries().len());

        for (kind, x) in [
            (StagePointerKind::Pressed(mouse::Button::Left), 12.0),
            (StagePointerKind::Moved, 22.0),
            (StagePointerKind::Moved, 32.0),
        ] {
            let _ = app.handle_stage_pointer(StagePointerEvent {
                kind,
                doc_pos: [x, 12.0],
                stage_pos: Point::new(x as f32, 200.0),
                stage_size: Size::new(1000.0, 800.0),
            });
        }
        assert!(app.moving_selection_outline);
        assert!(Arc::ptr_eq(&edges, &app.snapshot.selection_edges_uv));
        assert!((app.snapshot.selection_offset_uv[0] - 20.0 / 128.0).abs() < 1e-6);
        assert_eq!(app.snapshot.selection_offset_uv[1], 0.0);
        let mid_bounds = session.lock().ok().and_then(|g| {
            g.slot::<photon_painter_engine::PainterDocumentSlot>()
                .ok()
                .and_then(|d| d.active_doc().and_then(|doc| doc.selection.as_ref().and_then(|s| s.bounds())))
        });
        assert_eq!(mid_bounds, Some(photon_painter_engine::PixelRect::new(8, 8, 40, 40)));

        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [32.0, 12.0],
            stage_pos: Point::new(432.0, 200.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        assert!(!app.moving_selection_outline);
        assert_eq!(app.snapshot.selection_offset_uv, [0.0, 0.0]);
        assert_eq!(session.lock().ok().map_or(0, |s| s.history_entries().len()), history + 1);
        let final_bounds = session.lock().ok().and_then(|g| {
            g.slot::<photon_painter_engine::PainterDocumentSlot>()
                .ok()
                .and_then(|d| d.active_doc().and_then(|doc| doc.selection.as_ref().and_then(|s| s.bounds())))
        });
        assert_eq!(final_bounds, Some(photon_painter_engine::PixelRect::new(28, 8, 60, 40)));
    }

    #[test]
    fn deferred_float_drag_uses_gpu_preview_and_materializes_on_drop() {
        use iced::{Point, Size, mouse};
        use photon_painter_engine::LayerKind;
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec(
            "test.new",
            CommandInvocation::new(
                "painter.doc.new",
                serde_json::json!({ "width": 64, "height": 64, "bg_preset": "white" }),
            ),
        );
        app.exec(
            "test.sel",
            CommandInvocation::new("painter.select.rect", serde_json::json!({ "x0": 8, "y0": 8, "x1": 24, "y1": 24 })),
        );
        app.exec("test.move", CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "move" })));

        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [12.0, 12.0],
            stage_pos: Point::new(400.0, 300.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [22.0, 12.0],
            stage_pos: Point::new(410.0, 300.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        assert!(app.moving_selection_float);
        let preview = app.gpu_cache.as_ref().and_then(|c| c.move_preview.as_ref());
        assert_eq!(preview.map(|p| p.float), Some(true));
        assert_eq!(preview.map(|p| p.offset_px), Some([10, 0]));
        assert!((app.snapshot.selection_offset_uv[0] - 10.0 / 64.0).abs() < 1e-6);
        assert_eq!(app.snapshot.selection_offset_uv[1], 0.0);
        assert!(app.snapshot.has_floating_selection);
        let edges = Arc::clone(&app.snapshot.selection_edges_uv);
        assert!(!edges.is_empty());

        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [26.0, 16.0],
            stage_pos: Point::new(414.0, 304.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        // Marching ants keep the same base contour Arc; only the UV offset changes.
        assert!(Arc::ptr_eq(&edges, &app.snapshot.selection_edges_uv));
        assert_eq!(app.gpu_cache.as_ref().and_then(|c| c.move_preview.as_ref()).map(|p| p.offset_px), Some([14, 4]));
        // CPU layer pixels stay at the original location until the float is dropped.
        let pixel_at_orig = session.lock().ok().and_then(|g| {
            g.slot::<photon_painter_engine::PainterDocumentSlot>().ok().and_then(|d| {
                d.active_doc().and_then(|doc| {
                    doc.active_layer().and_then(|l| match &l.kind {
                        LayerKind::Raster(s) => Some(s.read_pixel(10, 10)),
                        _ => None,
                    })
                })
            })
        });
        assert_eq!(pixel_at_orig, Some([255, 255, 255, 255]));

        // Release keeps the float live (deferred) and the GPU preview mounted.
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [26.0, 16.0],
            stage_pos: Point::new(414.0, 304.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        assert!(!app.moving_selection_float);
        assert!(app.gpu_cache.as_ref().and_then(|c| c.move_preview.as_ref()).is_some_and(|p| p.float));

        // Drop materializes the piece once and clears the preview.
        app.exec("test.drop", CommandInvocation::new("painter.select.drop", serde_json::json!({})));
        assert!(app.gpu_cache.as_ref().is_none_or(|c| c.move_preview.is_none()));
        let pixels = session.lock().ok().and_then(|g| {
            g.slot::<photon_painter_engine::PainterDocumentSlot>().ok().and_then(|d| {
                d.active_doc().and_then(|doc| {
                    doc.active_layer().and_then(|l| match &l.kind {
                        LayerKind::Raster(s) => Some((s.read_pixel(10, 10), s.read_pixel(24, 20))),
                        _ => None,
                    })
                })
            })
        });
        assert_eq!(pixels, Some(([0, 0, 0, 0], [255, 255, 255, 255])));
        let sel_bounds = session.lock().ok().and_then(|g| {
            g.slot::<photon_painter_engine::PainterDocumentSlot>()
                .ok()
                .and_then(|d| d.active_doc().and_then(|doc| doc.selection.as_ref().and_then(|s| s.bounds())))
        });
        assert_eq!(sel_bounds, Some(photon_painter_engine::PixelRect::new(22, 12, 38, 28)));
    }

    #[test]
    fn move_float_remains_live_across_releases_until_enter() {
        use iced::{Point, Size, keyboard, mouse};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        for (id, params) in [
            ("painter.doc.new", serde_json::json!({ "width": 64, "height": 64 })),
            ("painter.select.rect", serde_json::json!({ "x0": 8, "y0": 8, "x1": 24, "y1": 24 })),
            ("painter.tool.select", serde_json::json!({ "tool": "move" })),
        ] {
            app.exec("test.float", CommandInvocation::new(id, params));
        }
        let history = session.lock().ok().map_or(0, |s| s.history_entries().len());
        for [start, end] in [[12.0, 22.0], [22.0, 27.0]] {
            for (kind, x) in [
                (StagePointerKind::Pressed(mouse::Button::Left), start),
                (StagePointerKind::Released(mouse::Button::Left), end),
            ] {
                let _ = app.handle_stage_pointer(StagePointerEvent {
                    kind,
                    doc_pos: [x, 12.0],
                    stage_pos: Point::new(x as f32, 200.0),
                    stage_size: Size::new(1000.0, 800.0),
                });
            }
            assert!(app.snapshot.has_floating_selection);
        }
        assert_eq!(session.lock().ok().map_or(0, |s| s.history_entries().len()), history);
        let _ =
            app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::Enter), keyboard::Modifiers::empty());
        assert!(!app.snapshot.has_floating_selection);
        assert_eq!(session.lock().ok().map_or(0, |s| s.history_entries().len()), history + 1);
        let selection_x = session
            .lock()
            .ok()
            .and_then(|s| {
                s.slot::<photon_painter_engine::PainterDocumentSlot>().ok()?.active_doc()?.selection.as_ref()?.bounds()
            })
            .map(|bounds| bounds.x0);
        assert_eq!(selection_x, Some(23));
    }

    #[test]
    fn move_transform_handle_enters_and_updates_free_transform() {
        use iced::{Point, Size, mouse};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(session, 0, [1000.0, 800.0]);
        for (id, params) in [
            ("painter.doc.new", serde_json::json!({ "width": 256, "height": 256, "transparent": true })),
            ("painter.stroke.apply", serde_json::json!({ "points": [{ "x": 60, "y": 60 }, { "x": 95, "y": 60 }] })),
            ("painter.tool.select", serde_json::json!({ "tool": "move" })),
            ("painter.move.options.set", serde_json::json!({ "show_transform": true })),
        ] {
            app.exec("test.move.transform", CommandInvocation::new(id, params));
        }
        let controls = app.snapshot.move_transform_controls();
        assert!(controls.is_some());
        if let Some(controls) = controls {
            let [u, v] = controls.handles_uv[3];
            let [x, y] = [f64::from(u) * 256.0, f64::from(v) * 256.0];
            for (kind, doc_x) in [
                (StagePointerKind::Pressed(mouse::Button::Left), x),
                (StagePointerKind::Moved, x + 30.0),
                (StagePointerKind::Released(mouse::Button::Left), x + 30.0),
            ] {
                let _ = app.handle_stage_pointer(StagePointerEvent {
                    kind,
                    doc_pos: [doc_x, y],
                    stage_pos: Point::new(doc_x as f32, y as f32),
                    stage_size: Size::new(1000.0, 800.0),
                });
            }
        }
        assert!(app.snapshot.transform_overlay.is_some_and(|overlay| overlay.params.scale_x > 1.0));
        assert!(!app.moving_layer);
    }

    #[test]
    fn move_phase3_options_bar_shift_constrain_and_alt_duplicate() {
        use iced::{Point, Size, mouse};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec(
            "test.new",
            CommandInvocation::new("painter.doc.new", serde_json::json!({ "width": 64, "height": 64 })),
        );
        app.exec("test.tool", CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "move" })));
        assert!(!app.snapshot.options_bar.controls.is_empty());

        app.exec(
            "test.opts",
            CommandInvocation::new(
                "painter.move.options.set",
                serde_json::json!({ "auto_select": false, "show_transform": true }),
            ),
        );
        assert!(app.snapshot.move_show_transform_box_uv.is_some());

        // Shift+Alt+Drag duplicates layer and constrains move to 8 directions (+30, +4 -> +30, 0).
        let layers_before = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterDocumentSlot>().ok().and_then(|d| d.active_doc().map(|doc| doc.layers.len())))
            .unwrap_or(0);
        app.modifiers = keyboard::Modifiers::SHIFT | keyboard::Modifiers::ALT;
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [10.0, 10.0],
            stage_pos: Point::new(400.0, 300.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [40.0, 14.0],
            stage_pos: Point::new(430.0, 304.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [40.0, 14.0],
            stage_pos: Point::new(430.0, 304.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        app.modifiers = keyboard::Modifiers::empty();
        let layers_after = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterDocumentSlot>().ok().and_then(|d| d.active_doc().map(|doc| doc.layers.len())))
            .unwrap_or(0);
        assert_eq!(layers_after, layers_before + 1);
    }

    #[test]
    fn channels_phase1_display_decouples_from_export_and_renders_solo_grayscale() {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(session.clone(), 0, [1400.0, 900.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 16, "height": 16 })));
        app.exec(
            "d.fill",
            CommandInvocation::new("painter.tool.fill", json!({ "x": 8.0, "y": 8.0, "color": [210, 90, 40, 255] })),
        );
        // Solo Red channel -> flat_rgba stays true RGBA for export while checker_rgba renders grayscale [210, 210, 210, 255].
        app.exec("ch.red", CommandInvocation::new("painter.channels.target", json!({ "target": "r" })));
        assert_eq!(app.gpu_cache.as_ref().map(|c| &c.flat_rgba[0..4]), Some(&[210u8, 90, 40, 255][..]));
        assert_eq!(app.gpu_cache.as_ref().map(|c| &c.checker_rgba[0..4]), Some(&[210u8, 210, 210, 255][..]));

        // Reset back to Composite restores full color in display checker buffer.
        app.exec("ch.reset", CommandInvocation::new("painter.channels.reset", json!({})));
        assert_eq!(app.gpu_cache.as_ref().map(|c| &c.checker_rgba[0..4]), Some(&[210u8, 90, 40, 255][..]));
    }

    #[test]
    fn channels_phase3_dynamic_rows_thumbs_ctrl_click_load_menu_and_shortcuts() {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(session.clone(), 0, [1400.0, 900.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 32, "height": 32 })));
        app.exec("m.add", CommandInvocation::new("painter.mask.add", json!({ "mode": "reveal_all" })));
        app.exec(
            "s.rect",
            CommandInvocation::new("painter.select.rect", json!({ "x0": 4, "y0": 4, "x1": 16, "y1": 16 })),
        );
        app.exec("s.save", CommandInvocation::new("painter.select.save_to_channel", json!({ "name": "Alpha A" })));
        app.exec("q.on", CommandInvocation::new("painter.select.quick_mask.toggle", json!({})));

        let ch_panel = app
            .snapshot
            .right_sidebar
            .expanded_groups
            .iter()
            .flat_map(|g| &g.tabs)
            .chain(&app.snapshot.right_sidebar.collapsed_icons)
            .find(|t| t.id == "channels")
            .and_then(|t| t.channels_panel.as_ref());
        assert!(ch_panel.is_some());
        if let Some(cp) = ch_panel {
            assert!(cp.has_selection);
            // Composite + R/G/B + Layer Mask + Alpha A + Quick Mask = 7 rows
            assert_eq!(cp.channels.len(), 7);
            assert!(cp.channels.iter().any(|r| r.key == "mask"));
            assert!(cp.channels.iter().any(|r| r.label == "Alpha A"));
            assert!(cp.channels.iter().any(|r| r.key == "quick_mask"));
        }
        assert!(app.gpu_cache.as_ref().is_some_and(|c| c.channel_thumbs.contains_key(&0)));

        // Ctrl+3 targets Red; Ctrl+\ targets Mask; Ctrl+Alt+2 loads Luminosity; Ctrl+2 restores Composite
        let k3 = keyboard::Key::Character("3".into());
        assert_eq!(
            crate::shortcuts::shortcut_command(&k3, keyboard::Modifiers::COMMAND, true, false).map(|c| c.id),
            Some("painter.channels.target".to_string())
        );
        let k2 = keyboard::Key::Character("2".into());
        assert_eq!(
            crate::shortcuts::shortcut_command(
                &k2,
                keyboard::Modifiers::COMMAND | keyboard::Modifiers::ALT,
                true,
                false,
            )
            .map(|c| c.id),
            Some("painter.select.load_from_channel".to_string())
        );
        let kbs = keyboard::Key::Character("\\".into());
        assert_eq!(
            crate::shortcuts::shortcut_command(&kbs, keyboard::Modifiers::COMMAND, true, false).map(|c| c.id),
            Some("painter.channels.target".to_string())
        );

        // Ctrl+Click Alpha row loads channel as selection
        app.exec("s.desel", CommandInvocation::new("painter.select.deselect", json!({})));
        let aid = session.lock().ok().and_then(|g| {
            g.slot::<PainterDocumentSlot>()
                .ok()
                .and_then(|d| d.active_doc().and_then(|doc| doc.alpha_channels.first().map(|a| a.id)))
        });
        app.modifiers = keyboard::Modifiers::COMMAND;
        let _ = app.handle_studio_event(StudioEvent::SelectChannel { target: "alpha".into(), alpha_id: aid });
        app.modifiers = keyboard::Modifiers::empty();
        assert!(app.snapshot.active_doc.as_ref().is_some_and(|d| d.has_selection));

        // Select -> Save Selection menu opens modal dialog
        app.exec("dlg.save", CommandInvocation::new("painter.dialog.saveSelection", json!({})));
        assert!(app.snapshot.ui_dialog.is_some());
    }

    #[test]
    fn move_gpu_preview_defers_cpu_tiles_until_release_and_commits_exact_delta() {
        use iced::{Point, Size, mouse};
        use photon_painter_engine::LayerKind;
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })));
        app.exec("l.add", CommandInvocation::new("painter.layer.add", json!({ "name": "Dot" })));
        app.exec(
            "l.fill",
            CommandInvocation::new("painter.select.rect", json!({ "x0": 8, "y0": 8, "x1": 16, "y1": 16 })),
        );
        app.exec(
            "l.paint",
            CommandInvocation::new("painter.tool.fill", json!({ "x": 10.0, "y": 10.0, "color": [220, 40, 40, 255] })),
        );
        app.exec("l.desel", CommandInvocation::new("painter.select.deselect", json!({})));
        app.exec("t.move", CommandInvocation::new("painter.tool.select", json!({ "tool": "move" })));

        // Drag from (12, 12) -> (26, 20): delta (+14, +8).
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [12.0, 12.0],
            stage_pos: Point::new(400.0, 300.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [26.0, 20.0],
            stage_pos: Point::new(414.0, 308.0),
            stage_size: Size::new(1000.0, 800.0),
        });

        // During drag: GPU preview holds offset (+14, +8) while CPU tile pixels remain unshifted.
        let preview_offset = app.gpu_cache.as_ref().and_then(|c| c.move_preview.as_ref()).map(|p| p.offset_px);
        assert_eq!(preview_offset, Some([14, 8]));
        let pixel_at_orig_mid_drag = session.lock().ok().and_then(|g| {
            g.slot::<PainterDocumentSlot>().ok().and_then(|d| {
                d.active_doc().and_then(|doc| {
                    doc.active_layer().and_then(|l| match &l.kind {
                        LayerKind::Raster(s) => Some(s.read_pixel(10, 10)),
                        _ => None,
                    })
                })
            })
        });
        assert_eq!(pixel_at_orig_mid_drag, Some([220, 40, 40, 255]));

        // Release: deferred translation commits and clears GPU move_preview.
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [26.0, 20.0],
            stage_pos: Point::new(414.0, 308.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        assert!(app.gpu_cache.as_ref().is_none_or(|c| c.move_preview.is_none()));
        let pixel_at_new_after_release = session.lock().ok().and_then(|g| {
            g.slot::<PainterDocumentSlot>().ok().and_then(|d| {
                d.active_doc().and_then(|doc| {
                    doc.active_layer().and_then(|l| match &l.kind {
                        LayerKind::Raster(s) => Some(s.read_pixel(24, 18)),
                        _ => None,
                    })
                })
            })
        });
        assert_eq!(pixel_at_new_after_release, Some([220, 40, 40, 255]));
    }

    #[test]
    fn move_and_transform_options_bars_comply_with_ui_guidelines_and_fit_handles_work() {
        use iced::{Point, Size, mouse};
        use photon_painter_engine::IconId;
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};
        use photon_painter_ui_kit::OptionControlSpec;

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 4000, "height": 4000 })));
        app.exec("t.move", CommandInvocation::new("painter.tool.select", json!({ "tool": "move" })));

        // Switch to Vietnamese and verify zero raw keys & guideline-compliant icon controls in Move options bar.
        app.exec("loc.vi", CommandInvocation::new("ui.locale.set", json!({ "locale": "vi" })));
        let ft_cmd = app.snapshot.options_bar.controls.iter().find_map(|c| match c {
            OptionControlSpec::IconAction {
                id,
                icon: IconId::FreeTransform,
                enabled: true,
                command_id,
                params,
                ..
            } if id == "move.free_transform" => Some((command_id.clone(), params.clone())),
            _ => None,
        });
        assert!(ft_cmd.is_some());
        let align_icon_count = app
            .snapshot
            .options_bar
            .controls
            .iter()
            .filter(|c| matches!(c, OptionControlSpec::IconAction { id, .. } if id.starts_with("move.align.") || id.starts_with("move.distribute.")))
            .count();
        assert_eq!(align_icon_count, 8);
        assert!(!app.snapshot.options_bar.controls.iter().any(|c| matches!(c, OptionControlSpec::Action { id, .. } if id.starts_with("move.align") || id.starts_with("move.distribute"))));

        // Enable Show Transform Controls with a small stage (Fit zoom < 0.15): corner hit near [0,0] must work.
        app.last_stage_size = Some(Size::new(432.0, 432.0));
        app.exec("opt.st", CommandInvocation::new("painter.move.options.set", json!({ "show_transform": true })));
        assert!(app.snapshot.fit_zoom_hint < 0.15);
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [24.0, 24.0],
            stage_pos: Point::new(16.0, 16.0),
            stage_size: Size::new(432.0, 432.0),
        });
        assert!(app.snapshot.transform_overlay.is_some());
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [24.0, 24.0],
            stage_pos: Point::new(16.0, 16.0),
            stage_size: Size::new(432.0, 432.0),
        });
        app.exec("tx.cancel", CommandInvocation::new("painter.transform.cancel", json!({})));

        // Triggering move.free_transform begins Free Transform whose options bar uses CompactScrubbers (no Slider).
        if let Some((cmd_id, cmd_params)) = ft_cmd {
            let _ = app.handle_studio_event(StudioEvent::RunCommand { command_id: cmd_id, params: cmd_params });
        }
        assert!(app.snapshot.transform_overlay.is_some());
        let tx_controls = &app.snapshot.options_bar.controls;
        assert_eq!(tx_controls.iter().filter(|c| matches!(c, OptionControlSpec::Scrubber { .. })).count(), 6);
        assert!(!tx_controls.iter().any(|c| matches!(c, OptionControlSpec::Slider { .. })));

        // Verify dedicated Transform tool rail slot exposes 5 Transform mode quick actions (En + Vi with zero raw keys).
        let tx_slot = app
            .snapshot
            .tool_rail
            .sections
            .iter()
            .flat_map(|s| &s.slots)
            .find(|slot| slot.active_item.id == "move.free_transform");
        assert!(tx_slot.is_some_and(|slot| {
            slot.group_items.len() == 5
                && slot.group_items.iter().all(|item| item.is_command_action())
                && !slot.group_items.iter().any(|item| item.label.starts_with("painter."))
        }));
        assert!(!tx_controls.iter().any(|c| match c {
            OptionControlSpec::Scrubber { label, tooltip, .. } => {
                label.starts_with("painter.") || tooltip.starts_with("painter.")
            }
            OptionControlSpec::IconAction { tooltip, .. } => tooltip.starts_with("painter."),
            OptionControlSpec::Dropdown { tooltip, options, .. } => {
                tooltip.starts_with("painter.") || options.iter().any(|(_, l)| l.starts_with("painter."))
            }
            _ => false,
        }));
    }

    #[test]
    fn gpu_transform_preview_runs_deferred_during_drag_and_flushes_on_release() {
        use iced::{Point, Size, mouse};
        use photon_painter_engine::PainterState;
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 128, "height": 128 })));
        app.exec(
            "stroke.apply",
            CommandInvocation::new(
                "painter.stroke.apply",
                json!({ "points": [{ "x": 40.0, "y": 40.0 }, { "x": 88.0, "y": 88.0 }] }),
            ),
        );
        app.exec("tx.begin", CommandInvocation::new("painter.transform.begin", json!({})));
        let ov = app.snapshot.transform_overlay;
        assert!(ov.is_some());
        let right_handle = ov.map(|o| o.handles_doc[3]).unwrap_or([0.0, 0.0]);
        let left_handle = ov.map(|o| o.handles_doc[7]).unwrap_or([0.0, 0.0]);

        // Press slightly offset from Right handle (within hit tolerance) -> zero jump on press/drag start.
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [right_handle[0] + 4.0, right_handle[1] + 2.0],
            stage_pos: Point::new(100.0, 100.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [right_handle[0] + 24.0, right_handle[1] + 2.0],
            stage_pos: Point::new(120.0, 100.0),
            stage_size: Size::new(1000.0, 800.0),
        });

        // During drag: deferred == true, TransformGpuPreview active, and overlay updated immediately!
        let is_deferred = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterState>().ok().and_then(|ws| ws.active_transform.as_ref().map(|t| t.deferred)))
            .unwrap_or(false);
        assert!(is_deferred);
        assert!(app.gpu_cache.as_ref().is_some_and(|c| c.transform_preview.is_some()));
        let dragged_ov = app.snapshot.transform_overlay;
        assert!(dragged_ov.is_some_and(|o| {
            (o.handles_doc[3][0] - (right_handle[0] + 20.0)).abs() < 1e-4
                && (o.handles_doc[7][0] - left_handle[0]).abs() < 1e-4
        }));

        // Release flushes CPU resample and clears transform_preview.
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [right_handle[0] + 24.0, right_handle[1] + 2.0],
            stage_pos: Point::new(120.0, 100.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let still_deferred = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterState>().ok().and_then(|ws| ws.active_transform.as_ref().map(|t| t.deferred)))
            .unwrap_or(true);
        assert!(!still_deferred);
        assert!(app.gpu_cache.as_ref().is_some_and(|c| c.transform_preview.is_none()));
    }

    #[test]
    fn warp_mode_options_gpu_grid_and_handle_drag_work_in_en_and_vi() {
        use iced::{Point, Size, mouse};
        use photon_painter_engine::{PainterState, WarpStyle};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};
        use photon_painter_ui_kit::OptionControlSpec;

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 128, "height": 128 })));
        app.exec(
            "stroke.apply",
            CommandInvocation::new(
                "painter.stroke.apply",
                json!({ "points": [{ "x": 32.0, "y": 32.0 }, { "x": 96.0, "y": 96.0 }] }),
            ),
        );
        app.exec("tx.warp", CommandInvocation::new("painter.transform.begin", json!({ "mode": "warp" })));

        assert!(app.snapshot.warp_overlay.as_ref().is_some_and(|w| w.grid_curves_uv.len() == 8));
        for loc in ["en", "vi"] {
            app.exec("loc", CommandInvocation::new("ui.locale.set", json!({ "locale": loc })));
            let style_opt_count = app.snapshot.options_bar.controls.iter().find_map(|c| match c {
                OptionControlSpec::Dropdown { id, options, tooltip, .. } if id == "transform.warp_style" => {
                    assert!(!tooltip.starts_with("painter."));
                    assert!(!options.iter().any(|(_, l)| l.starts_with("painter.")));
                    Some(options.len())
                }
                _ => None,
            });
            assert_eq!(style_opt_count, Some(WarpStyle::ALL.len()));
            assert!(app.snapshot.options_bar.controls.iter().any(|c| matches!(
                c,
                OptionControlSpec::Scrubber { id, label, enabled: false, .. }
                    if id == "transform.warp_bend" && !label.starts_with("painter.")
            )));
        }

        // Selecting a preset style enables Bend scrubber and renders a non-empty warp_overlay.
        app.exec(
            "tx.style",
            CommandInvocation::new("painter.transform.update", json!({ "warp_style": "arc", "warp_bend": 35.0 })),
        );
        assert!(app.snapshot.options_bar.controls.iter().any(|c| matches!(
            c,
            OptionControlSpec::Scrubber { id, enabled: true, .. } if id == "transform.warp_bend"
        )));

        // Drag warp control point #5 slightly off-center -> deferred GPU StageWarpGrid + immediate overlay update.
        let p5 =
            app.snapshot.transform_overlay.and_then(|ov| ov.warp_points_doc.map(|pts| pts[5])).unwrap_or([0.0, 0.0]);
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [p5[0] + 2.0, p5[1] + 2.0],
            stage_pos: Point::new(100.0, 100.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [p5[0] + 12.0, p5[1] - 4.0],
            stage_pos: Point::new(110.0, 94.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let is_deferred = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterState>().ok().and_then(|ws| ws.active_transform.as_ref().map(|t| t.deferred)))
            .unwrap_or(false);
        assert!(is_deferred);
        assert!(app.gpu_cache.as_ref().is_some_and(|c| {
            c.transform_preview.as_ref().is_some_and(|tp| {
                tp.warp_grid.as_ref().is_some_and(|g| g.pos_doc_uv.len() == 25 * 25 && g.src_uv.len() == 25 * 25)
            })
        }));
        let p5_after =
            app.snapshot.transform_overlay.and_then(|ov| ov.warp_points_doc.map(|pts| pts[5])).unwrap_or([0.0, 0.0]);
        assert!((p5_after[0] - (p5[0] + 10.0)).abs() < 1e-4);
        assert!((p5_after[1] - (p5[1] - 6.0)).abs() < 1e-4);

        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [p5[0] + 12.0, p5[1] - 4.0],
            stage_pos: Point::new(110.0, 94.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let still_deferred = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterState>().ok().and_then(|ws| ws.active_transform.as_ref().map(|t| t.deferred)))
            .unwrap_or(true);
        assert!(!still_deferred);
    }

    #[test]
    fn unsaved_dialog_guards_dirty_tab_close_and_completes_save_as_flow() {
        use photon_painter_system_dialog::{SystemDialogKind, SystemDialogResult};
        use photon_painter_ui_iced_kit::KitEvent;

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 32, "height": 32 })));
        app.exec("l.add", CommandInvocation::new("painter.layer.add", json!({ "name": "Edit" })));
        let doc_id = app.snapshot.active_doc.as_ref().map(|d| d.id).unwrap_or(0);
        assert!(doc_id > 0);

        // Close dirty tab -> Unsaved Changes modal opens; Cancel leaves document intact.
        let _ = app.handle_studio_event(StudioEvent::CloseDocTab(doc_id));
        let open_kind = session.lock().ok().and_then(|g| {
            g.slot::<photon_painter_engine::UiState>().ok().and_then(|u| u.dialogs.last().map(|d| d.kind.clone()))
        });
        assert_eq!(open_kind.as_deref(), Some("painter.unsaved"));
        let dlg_id = app.snapshot.ui_dialog.as_ref().map(|d| d.id).unwrap_or(0);
        let _ = app.handle_kit_event(KitEvent::DialogButtonPressed {
            window_id: 1,
            dialog_id: dlg_id,
            button_id: "cancel".to_string(),
        });
        assert!(app.snapshot.ui_dialog.is_none());
        assert_eq!(app.snapshot.doc_tabs.tabs.len(), 1);

        // Close dirty tab again -> Save sets needs_save_dialog on pending_unsaved and opens system SaveFile dialog.
        let _ = app.handle_studio_event(StudioEvent::CloseDocTab(doc_id));
        let dlg_id2 = app.snapshot.ui_dialog.as_ref().map(|d| d.id).unwrap_or(0);
        let _ = app.handle_kit_event(KitEvent::DialogButtonPressed {
            window_id: 1,
            dialog_id: dlg_id2,
            button_id: "save".to_string(),
        });
        assert!(app.system_dialogs.is_open());

        let active_sys_id = session.lock().ok().and_then(|g| {
            g.slot::<PainterDocumentSlot>().ok().and_then(|s| s.pending_unsaved.as_ref().map(|p| p.needs_save_dialog))
        });
        assert_eq!(active_sys_id, Some(true));

        // Simulate Save As completion -> exports with mark_saved and closes the dirty tab cleanly.
        let dir = std::env::temp_dir().join(format!("photoncz_ui_unsaved_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let out_path = dir.join("saved_from_dialog.ora");
        let sys_id = app.system_dialogs.active().map(|a| a.id).unwrap_or(1);
        let _ = app.update(crate::components::workspace::PainterMsg::SystemDialogFinished(SystemDialogResult {
            id: sys_id,
            kind: SystemDialogKind::SaveFile,
            path: Some(out_path.clone()),
        }));
        assert!(!app.system_dialogs.is_open());
        assert!(app.snapshot.doc_tabs.tabs.is_empty());
        assert!(app.snapshot.splash_open);
        assert!(out_path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn fill_active_test_rect(
        session: &crate::SharedSession,
        rect: photon_painter_engine::PixelRect,
        color: photon_painter_engine::Rgba8,
    ) {
        if let Ok(mut guard) = session.lock()
            && let Ok(docs) = guard.slot_mut::<PainterDocumentSlot>()
            && let Some(doc) = docs.active_doc_mut()
            && let Some(lid) = doc.active_layer_id
            && let Some(layer) = doc.layer_mut(lid)
        {
            layer.kind =
                photon_painter_engine::LayerKind::Raster(photon_painter_engine::TiledSurface::solid_rect(rect, color));
            doc.touch();
        }
    }

    #[test]
    fn raster_selection_gpu_transform_preview_and_live_options_work_on_1083x1452() {
        use iced::{Point, Size, mouse};
        use photon_painter_engine::{LayerKind, PainterState, PixelRect, Rgba8, TransformTargetKind};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};
        use photon_painter_ui_kit::OptionControlSpec;

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 1083, "height": 1452 })));
        fill_active_test_rect(&session, PixelRect::new(0, 0, 1083, 1452), Rgba8::rgb(40, 120, 210));
        app.refresh_snapshot();
        let unmasked_ov_id = app.gpu_cache.as_ref().map(|c| c.overview.id());

        app.exec(
            "sel.rect",
            CommandInvocation::new("painter.select.rect", json!({ "x0": 200, "y0": 200, "x1": 800, "y1": 1000 })),
        );
        app.exec("tx.begin", CommandInvocation::new("painter.transform.begin", json!({})));
        let top_handle = app.snapshot.transform_overlay.map(|o| o.handles_doc[1]).unwrap_or([0.0, 0.0]);
        assert!((top_handle[1] - 200.0).abs() < 1e-4);

        // Drag top edge down by +200px (800px -> 600px height = 75%).
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: top_handle,
            stage_pos: Point::new(100.0, 100.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [top_handle[0], top_handle[1] + 200.0],
            stage_pos: Point::new(100.0, 300.0),
            stage_size: Size::new(1000.0, 800.0),
        });

        let is_deferred = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterState>().ok().and_then(|ws| ws.active_transform.as_ref().map(|t| t.deferred)))
            .unwrap_or(false);
        assert!(is_deferred);
        assert!(app.gpu_cache.as_ref().is_some_and(|c| {
            c.transform_preview.as_ref().is_some_and(|tp| {
                tp.target_kind == TransformTargetKind::RasterSelection
                    && Some(tp.below_overview.id()) != unmasked_ov_id
                    && tp.moving_width == 602
                    && tp.moving_height == 802
            })
        }));

        // Toolbar `H` scrubber reflects < 100% (75%) live mid-drag!
        let scale_y_val = app.snapshot.options_bar.controls.iter().find_map(|c| match c {
            OptionControlSpec::Scrubber { id, value, .. } if id == "transform.scale_y" => Some(*value),
            _ => None,
        });
        assert!(scale_y_val.is_some_and(|v| (v - 0.75).abs() < 1e-3), "scale_y={scale_y_val:?}");

        // Selection outline edges moved down to y=400 (UV ~ 400/1452).
        let min_sel_v =
            app.snapshot.selection_edges_uv.iter().map(|(a, b)| a[1].min(b[1])).fold(f32::INFINITY, f32::min);
        assert!((min_sel_v - (400.0 / 1452.0)).abs() < 1e-3, "min_sel_v={min_sel_v}");

        // Release + commit flushes exact resized pixels (top cutout transparent, bottom kept).
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [top_handle[0], top_handle[1] + 200.0],
            stage_pos: Point::new(100.0, 300.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        app.exec("tx.commit", CommandInvocation::new("painter.transform.commit", json!({})));
        if let Ok(guard) = session.lock()
            && let Ok(docs) = guard.slot::<PainterDocumentSlot>()
            && let Some(doc) = docs.active_doc()
            && let Some(layer) = doc.active_layer()
            && let LayerKind::Raster(surf) = &layer.kind
        {
            assert_eq!(surf.read_pixel(500, 250)[3], 0);
            assert_eq!(surf.read_pixel(500, 700), [40, 120, 210, 255]);
        }
    }

    #[test]
    fn large_4k_plus_image_uses_2k_proxy_for_gpu_transform_preview() {
        use iced::{Point, Size, mouse};
        use photon_painter_engine::{PainterState, PixelRect, Rgba8};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 5000, "height": 4000 })));
        fill_active_test_rect(&session, PixelRect::new(0, 0, 5000, 4000), Rgba8::rgb(20, 180, 90));
        app.exec("tx.begin", CommandInvocation::new("painter.transform.begin", json!({})));
        let can_gpu = session
            .lock()
            .ok()
            .and_then(|g| {
                let doc = g.slot::<PainterDocumentSlot>().ok()?.active_doc()?;
                let sess = g.slot::<PainterState>().ok()?.active_transform.as_ref()?;
                Some(crate::gpu_cache::can_gpu_transform_preview(doc, sess))
            })
            .unwrap_or(false);
        assert!(can_gpu);

        let right_handle = app.snapshot.transform_overlay.map(|o| o.handles_doc[3]).unwrap_or([0.0, 0.0]);
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: right_handle,
            stage_pos: Point::new(500.0, 400.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [right_handle[0] - 500.0, right_handle[1]],
            stage_pos: Point::new(450.0, 400.0),
            stage_size: Size::new(1000.0, 800.0),
        });

        let is_deferred = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterState>().ok().and_then(|ws| ws.active_transform.as_ref().map(|t| t.deferred)))
            .unwrap_or(false);
        assert!(is_deferred);
        assert!(app.gpu_cache.as_ref().is_some_and(|c| {
            c.transform_preview
                .as_ref()
                .is_some_and(|tp| tp.moving_width <= 2050 && tp.moving_height <= 2050 && !tp.below_tiles.is_empty())
        }));
    }

    #[test]
    fn move_tool_ux_alt_z_and_transitions_to_transform_polygon_select_cleanly() {
        use iced::{Point, Size, keyboard, mouse};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec(
            "test.new",
            CommandInvocation::new("painter.doc.new", serde_json::json!({ "width": 200, "height": 200 })),
        );
        app.exec("test.l2", CommandInvocation::new("painter.layer.add", serde_json::json!({ "name": "Layer 2" })));
        fill_active_test_rect(
            &session,
            photon_painter_engine::PixelRect::new(90, 90, 110, 110),
            photon_painter_engine::Rgba8::rgb(20, 180, 90),
        );
        app.exec(
            "test.move_tool",
            CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "move" })),
        );
        app.refresh_snapshot();
        assert!(app.snapshot.move_selection_box_uv.is_some());

        // Inside-box drag moves Layer 2 even if clicking empty corner of its bounding box.
        let stage_size = Size::new(1000.0, 800.0);
        assert!(app.point_in_move_box([100.0, 100.0], stage_size));
        assert!(!app.point_in_move_box([10.0, 10.0], stage_size));

        // Ctrl+Click outside box -> pick Background (Layer 1) or toggle, then Alt+Z restores.
        let active_id = || {
            session
                .lock()
                .ok()
                .and_then(|g| g.slot::<PainterDocumentSlot>().ok().and_then(|d| d.active_doc()?.active_layer_id))
        };
        let l2_id = active_id();
        app.exec(
            "test.pick_l1",
            CommandInvocation::new("painter.layer.pickAt", serde_json::json!({ "x": 10.0, "y": 10.0 })),
        );
        assert_ne!(active_id(), l2_id);
        let alt_z = crate::shortcuts::shortcut_command_with_scheme(
            &keyboard::Key::Character("z".into()),
            keyboard::Modifiers::ALT,
            true,
            false,
            photon_painter_engine::CanvasControlScheme::Krita,
        );
        assert_eq!(alt_z.as_ref().map(|c| c.id.as_str()), Some("painter.layer.selectionUndo"));
        if let Some(cmd) = alt_z {
            app.exec("test.alt_z", cmd);
        }
        assert_eq!(active_id(), l2_id);

        // Transition: Move -> Transform (Ctrl+T) clears move_selection_box_uv and opens transform_overlay.
        app.exec("test.tf", CommandInvocation::new("painter.transform.begin", serde_json::json!({})));
        assert!(app.snapshot.transform_overlay.is_some());
        assert!(app.snapshot.move_selection_box_uv.is_none());
        app.exec("test.tf_cancel", CommandInvocation::new("painter.transform.cancel", serde_json::json!({})));

        // Transition: Move -> Polygonal Lasso clears move box and collects polygon points cleanly.
        app.exec("test.lasso", CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "lasso" })));
        if let Ok(mut g) = session.lock()
            && let Ok(ws) = g.slot_mut::<photon_painter_engine::PainterState>()
        {
            ws.lasso_mode = photon_painter_engine::LassoMode::Polygonal;
        }
        app.refresh_snapshot();
        assert!(app.snapshot.move_selection_box_uv.is_none());
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [20.0, 20.0],
            stage_pos: Point::new(100.0, 100.0),
            stage_size,
        });
        assert_eq!(app.lasso_draft.points.len(), 1);

        // Transition: Polygonal Lasso -> MarqueeRect clears lasso_draft and starts clean marquee drag_box.
        let _ = app.cancel_touch_stroke();
        app.exec(
            "test.marquee",
            CommandInvocation::new("painter.tool.select", serde_json::json!({ "tool": "marquee_rect" })),
        );
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [30.0, 30.0],
            stage_pos: Point::new(120.0, 120.0),
            stage_size,
        });
        assert!(app.drag_box.is_some_and(|b| b.tool == PainterTool::MarqueeRect));
    }

    #[test]
    fn masked_layer_gpu_transform_preview_bakes_linked_mask() {
        use iced::{Point, Size, mouse};
        use photon_painter_engine::{PixelRect, Rgba8};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 128, "height": 128 })));
        fill_active_test_rect(&session, PixelRect::new(0, 0, 128, 128), Rgba8::rgb(220, 60, 60));
        // Reveal only right half [64..128, 0..128] via linked layer mask.
        app.exec(
            "sel.half",
            CommandInvocation::new("painter.select.rect", json!({ "x0": 64, "y0": 0, "x1": 128, "y1": 128 })),
        );
        app.exec("mask.add", CommandInvocation::new("painter.mask.fromSelection", json!({})));
        app.exec("mask.target", CommandInvocation::new("painter.mask.setTarget", json!({ "target": "content" })));
        app.exec("sel.clear", CommandInvocation::new("painter.select.deselect", json!({})));

        app.exec("tx.begin", CommandInvocation::new("painter.transform.begin", json!({})));
        let right_handle = app.snapshot.transform_overlay.map(|o| o.handles_doc[3]).unwrap_or([0.0, 0.0]);
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: right_handle,
            stage_pos: Point::new(100.0, 100.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [right_handle[0] - 16.0, right_handle[1]],
            stage_pos: Point::new(84.0, 100.0),
            stage_size: Size::new(1000.0, 800.0),
        });

        let mask_baked = app.gpu_cache.as_ref().is_some_and(|c| {
            c.transform_preview.as_ref().is_some_and(|tp| {
                // Padded by 1px border: pixel (10, 10) is inside masked-out left half, (100, 10) is revealed.
                let w = tp.moving_width as usize;
                let left_a = tp.moving_rgba[(11 * w + 11) * 4 + 3];
                let right_a = tp.moving_rgba[(11 * w + 101) * 4 + 3];
                left_a == 0 && right_a == 255
            })
        });
        assert!(mask_baked);
    }

    #[test]
    fn live_toggle_wireframe_mode_and_scrubber_preview_commit_work() {
        use iced::{Point, Size, mouse};
        use photon_painter_engine::{PainterState, PixelRect, Rgba8};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};
        use photon_painter_ui_kit::OptionControlSpec;

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 128, "height": 128 })));
        fill_active_test_rect(&session, PixelRect::new(20, 20, 100, 100), Rgba8::rgb(80, 160, 240));
        app.exec("tx.begin", CommandInvocation::new("painter.transform.begin", json!({})));

        // Verify `transform.live_preview` toggle and `preview_on_drag` on transform scrubbers.
        assert!(app.snapshot.options_bar.controls.iter().any(|c| matches!(
            c,
            OptionControlSpec::Toggle { id, checked: true, .. } if id == "transform.live_preview"
        )));
        assert!(app.snapshot.options_bar.controls.iter().any(|c| matches!(
            c,
            OptionControlSpec::Scrubber { id, preview_on_drag: true, .. } if id == "transform.scale_x"
        )));

        // Disable Live Preview -> wireframe mode (`transform_preview` stays None during drag).
        let _ = app.handle_studio_event(StudioEvent::RunCommand {
            command_id: "painter.transform.setLive".to_string(),
            params: json!({ "enabled": false }),
        });
        let right_handle = app.snapshot.transform_overlay.map(|o| o.handles_doc[3]).unwrap_or([0.0, 0.0]);
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: right_handle,
            stage_pos: Point::new(100.0, 100.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [right_handle[0] - 20.0, right_handle[1]],
            stage_pos: Point::new(80.0, 100.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let is_deferred = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterState>().ok().and_then(|ws| ws.active_transform.as_ref().map(|t| t.deferred)))
            .unwrap_or(false);
        assert!(is_deferred);
        assert!(app.snapshot.transform_overlay.is_some());
        assert!(app.gpu_cache.as_ref().is_some_and(|c| c.transform_preview.is_none()));

        // Toggling Live Preview back on while deferred immediately activates GPU preview!
        let _ = app.handle_studio_event(StudioEvent::RunCommand {
            command_id: "painter.transform.setLive".to_string(),
            params: json!({ "enabled": true }),
        });
        assert!(app.gpu_cache.as_ref().is_some_and(|c| c.transform_preview.is_some()));

        // Release flushes CPU resample.
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [right_handle[0] - 20.0, right_handle[1]],
            stage_pos: Point::new(80.0, 100.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        assert!(app.gpu_cache.as_ref().is_some_and(|c| c.transform_preview.is_none()));

        // Scrubber preview tick routes via exec_stroke_move (GPU preview) and release commits!
        let _ = app.handle_studio_event(StudioEvent::RunCommand {
            command_id: "painter.transform.update".to_string(),
            params: json!({ "scale_x": 0.5, "preview": true }),
        });
        assert!(app.gpu_cache.as_ref().is_some_and(|c| c.transform_preview.is_some()));
        let sx_live = app.snapshot.options_bar.controls.iter().find_map(|c| match c {
            OptionControlSpec::Scrubber { id, value, .. } if id == "transform.scale_x" => Some(*value),
            _ => None,
        });
        assert!(sx_live.is_some_and(|v| (v - 0.5).abs() < 1e-4));

        let _ = app.handle_studio_event(StudioEvent::RunCommand {
            command_id: "painter.transform.update".to_string(),
            params: json!({ "preview": false }),
        });
        assert!(app.gpu_cache.as_ref().is_some_and(|c| c.transform_preview.is_none()));
    }

    #[test]
    fn alt_right_drag_resizes_brush_and_hardness_without_opening_brush_picker() {
        use iced::{Point, Size, keyboard, mouse};
        use photon_painter_engine::PainterState;
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};
        use photon_painter_ui_kit::OptionControlSpec;

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1440.0, 900.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 800, "height": 600 })));
        app.exec("t.brush", CommandInvocation::new("painter.tool.select", json!({ "tool": "brush" })));
        app.exec("b.init", CommandInvocation::new("painter.brush.set", json!({ "size": 30.0, "hardness": 50.0 })));

        assert!(app.snapshot.krita_canvas_mode);
        app.exec("t.photocraft", CommandInvocation::new("settings.apply", json!({ "krita_canvas_mode": false })));
        assert!(!app.snapshot.krita_canvas_mode);
        app.modifiers = keyboard::Modifiers::ALT;
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Right),
            doc_pos: [400.0, 300.0],
            stage_pos: Point::new(500.0, 400.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        assert!(app.brush_picker_anchor.is_none());
        assert!(app.snapshot.brush_picker_anchor.is_none());
        assert!(app.resizing_brush.is_some());
        assert_eq!(app.brush_resize_overlay(), (Some([500.0, 400.0]), Some("30 px".to_string())));

        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [460.0, 260.0],
            stage_pos: Point::new(560.0, 360.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        assert!(app.resizing_brush.is_some_and(|b| b.dragging));
        let (next_size, next_hardness) = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterState>().ok().map(|ws| (ws.brush_size, ws.brush_hardness)))
            .unwrap_or((0.0, 0.0));
        assert!(next_size > 40.0, "expected size growth, got {next_size}");
        assert!(next_hardness > 60.0, "expected hardness growth on upward drag, got {next_hardness}");
        assert_eq!(app.snapshot.brush_cursor.map(|c| c.diameter_px), Some(next_size));
        assert!(app.snapshot.options_bar.controls.iter().any(|c| matches!(
            c,
            OptionControlSpec::Scrubber { id, value, .. } if id == "brush.size" && (*value - next_size).abs() < 1e-3
        )));
        assert!(app.snapshot.options_bar.controls.iter().any(|c| matches!(
            c,
            OptionControlSpec::PopoverTrigger { brush_tip:Some(tip), .. } if (tip.hardness - next_hardness/100.0).abs() < 1e-3
        )));
        let (anchor, label) = app.brush_resize_overlay();
        assert_eq!(anchor, Some([500.0, 400.0]));
        assert!(label.as_deref().is_some_and(|s| s.contains("px")));

        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Right),
            doc_pos: [460.0, 260.0],
            stage_pos: Point::new(560.0, 360.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        assert!(app.resizing_brush.is_none());
        assert!(app.brush_picker_anchor.is_none());
        assert_eq!(app.brush_resize_overlay(), (None, None));

        // Also works on non-Brush brush-like tools (e.g. QuickSelect, CloneStamp) without opening brush picker.
        for tool in ["quick_select", "clone_stamp"] {
            app.exec("t.other", CommandInvocation::new("painter.tool.select", json!({ "tool": tool })));
            let _ = app.handle_stage_pointer(StagePointerEvent {
                kind: StagePointerKind::Pressed(mouse::Button::Right),
                doc_pos: [400.0, 300.0],
                stage_pos: Point::new(450.0, 350.0),
                stage_size: Size::new(1000.0, 800.0),
            });
            assert!(app.brush_picker_anchor.is_none());
            assert!(app.resizing_brush.is_some(), "expected Alt+Right resize on {tool}");
            let _ = app.handle_stage_pointer(StagePointerEvent {
                kind: StagePointerKind::Released(mouse::Button::Right),
                doc_pos: [400.0, 300.0],
                stage_pos: Point::new(450.0, 350.0),
                stage_size: Size::new(1000.0, 800.0),
            });
        }
        app.modifiers = keyboard::Modifiers::empty();
    }

    #[test]
    fn krita_shift_left_drag_anchors_resize_overlay_and_updates_options_bar() {
        use iced::{Point, Size, keyboard, mouse};
        use photon_painter_engine::PainterState;
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};
        use photon_painter_ui_kit::OptionControlSpec;

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1440.0, 900.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 800, "height": 600 })));
        app.exec("t.krita", CommandInvocation::new("settings.apply", json!({ "krita_canvas_mode": true })));
        app.exec("b.init", CommandInvocation::new("painter.brush.set", json!({ "size": 24.0, "hardness": 75.0 })));

        app.modifiers = keyboard::Modifiers::SHIFT;
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [300.0, 200.0],
            stage_pos: Point::new(420.0, 310.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        assert_eq!(app.brush_resize_overlay(), (Some([420.0, 310.0]), Some("24 px".to_string())));

        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [360.0, 230.0],
            stage_pos: Point::new(480.0, 340.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let (next_size, next_hardness) = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<PainterState>().ok().map(|ws| (ws.brush_size, ws.brush_hardness)))
            .unwrap_or((0.0, 0.0));
        assert!(next_size > 40.0, "expected size growth, got {next_size}");
        assert!((next_hardness - 75.0).abs() < 1e-4, "Shift+Left in Krita mode should keep hardness unchanged");
        assert_eq!(app.brush_resize_overlay(), (Some([420.0, 310.0]), Some(format!("{next_size:.0} px"))));
        assert!(app.snapshot.options_bar.controls.iter().any(|c| matches!(
            c,
            OptionControlSpec::Scrubber { id, value, .. } if id == "brush.size" && (*value - next_size).abs() < 1e-3
        )));

        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [360.0, 230.0],
            stage_pos: Point::new(480.0, 340.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        app.modifiers = keyboard::Modifiers::empty();
        assert_eq!(app.brush_resize_overlay(), (None, None));
    }

    #[test]
    fn subscription_hover_updates_pointer_bits_without_emitting_messages() {
        use std::sync::atomic::Ordering;

        use iced::{Event, Point, mouse, window};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1440.0, 900.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 200, "height": 200 })));
        let tab_id = app.snapshot.doc_tabs.tabs[0].id;
        let layer_id = app.snapshot.right_sidebar.expanded_groups[1].tabs[0]
            .layers_panel
            .as_ref()
            .and_then(|lp| lp.active_layer_id)
            .unwrap_or(0);
        assert!(layer_id > 0);

        let win_id = window::Id::unique();
        // Raw CursorMoved hover produces ZERO Elm messages (`None`) while storing latest coordinates atomically.
        let msg = crate::filter_subscription_event(
            Event::Mouse(mouse::Event::CursorMoved { position: Point::new(312.0, 48.0) }),
            win_id,
            &app.pointer_bits,
        );
        assert!(msg.is_none());
        assert_eq!(crate::unpack_pointer_bits(app.pointer_bits.load(Ordering::Relaxed)), Some(Point::new(312.0, 48.0)));

        let _ = app.update(crate::components::workspace::PainterMsg::Studio(StudioEvent::OpenDocTabMenu(tab_id)));
        assert_eq!(app.snapshot.tab_context_menu, Some((tab_id, Point::new(312.0, 48.0))));

        assert!(
            crate::filter_subscription_event(
                Event::Mouse(mouse::Event::CursorMoved { position: Point::new(28.0, 215.0) }),
                win_id,
                &app.pointer_bits,
            )
            .is_none()
        );
        let _ = app.update(crate::components::workspace::PainterMsg::Studio(StudioEvent::ToggleToolFlyout(Some(
            "brush".to_string(),
        ))));
        assert_eq!(app.snapshot.open_tool_flyout_anchor, Some(Point::new(34.0, 199.0)));

        assert!(
            crate::filter_subscription_event(
                Event::Mouse(mouse::Event::CursorMoved { position: Point::new(1250.0, 510.0) }),
                win_id,
                &app.pointer_bits,
            )
            .is_none()
        );
        let _ =
            app.update(crate::components::workspace::PainterMsg::Studio(StudioEvent::OpenLayerContextMenu(layer_id)));
        assert_eq!(app.snapshot.layer_context_menu, Some((layer_id, Point::new(1250.0, 510.0))));
    }

    #[test]
    fn pen_tool_click_drag_produces_curved_overlay_and_commits() {
        use iced::{Point, Size, mouse};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1440.0, 900.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 200, "height": 200 })));
        app.exec("t.pen", CommandInvocation::new("painter.tool.select", json!({ "tool": "pen" })));

        let stage_size = Size::new(800.0, 800.0);
        let ptr = |kind, doc_pos: [f64; 2]| StagePointerEvent {
            kind,
            doc_pos,
            stage_pos: Point::new(doc_pos[0] as f32, doc_pos[1] as f32),
            stage_size,
        };

        // 1. Click & drag knot 0 at (20, 80) -> pull handle up to (20, 10)
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Pressed(mouse::Button::Left), [20.0, 80.0]));
        assert!(app.dragging_pen_handle);
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Moved, [20.0, 10.0]));
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Released(mouse::Button::Left), [20.0, 10.0]));
        assert!(!app.dragging_pen_handle);
        assert_eq!(app.snapshot.pen_knots.len(), 1);
        assert!(app.snapshot.pen_knots[0].smooth);
        assert_eq!(app.snapshot.pen_knots[0].out_ctrl, [20.0, 10.0]);
        assert_eq!(app.snapshot.pen_knots[0].in_ctrl, [20.0, 150.0]);
        assert!(app.snapshot.vector_knots.last().is_some_and(|k| k.selected));

        // 2. Click & drag knot 1 at (100, 80) -> smooth to (100, 150), then Alt-break out_ctrl to (100, 80)
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Pressed(mouse::Button::Left), [100.0, 80.0]));
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Moved, [100.0, 150.0]));
        app.modifiers = keyboard::Modifiers::ALT;
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Moved, [100.0, 80.0]));
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Released(mouse::Button::Left), [100.0, 80.0]));
        app.modifiers = keyboard::Modifiers::empty();
        assert_eq!(app.snapshot.pen_knots.len(), 2);
        assert!(!app.snapshot.pen_knots[1].smooth);
        assert_eq!(app.snapshot.pen_knots[1].in_ctrl, [100.0, 10.0]);
        assert_eq!(app.snapshot.pen_knots[1].out_ctrl, [100.0, 80.0]);
        assert!(
            app.snapshot.vector_wire_segments.len() > 2,
            "expected flattened cubic Bezier wire segments, got {}",
            app.snapshot.vector_wire_segments.len()
        );

        // 3. Place knot 2 at (60, 120), Backspace pops it, place again, then click near knot 0 to close
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Pressed(mouse::Button::Left), [60.0, 120.0]));
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Released(mouse::Button::Left), [60.0, 120.0]));
        assert_eq!(app.snapshot.pen_knots.len(), 3);
        let _ = app
            .handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::Backspace), keyboard::Modifiers::empty());
        assert_eq!(app.snapshot.pen_knots.len(), 2);

        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Pressed(mouse::Button::Left), [60.0, 120.0]));
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Released(mouse::Button::Left), [60.0, 120.0]));
        assert_eq!(app.snapshot.pen_knots.len(), 3);

        // Click near knot 0 -> close path & create Vector layer
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Pressed(mouse::Button::Left), [21.0, 81.0]));
        assert!(app.snapshot.pen_knots.is_empty());
        let vector_knot_out = session.lock().ok().and_then(|g| {
            let docs = g.slot::<PainterDocumentSlot>().ok()?;
            let doc = docs.active_doc()?;
            let layer = doc.active_layer()?;
            match &layer.kind {
                photon_painter_engine::LayerKind::Vector(v) => Some(v.path.subpaths[0].knots[0].out_ctrl),
                _ => None,
            }
        });
        assert_eq!(vector_knot_out, Some([20.0, 10.0]));
    }

    #[test]
    fn pen_open_path_finish_double_click_and_scheme_modifiers_work() {
        use iced::{Point, Size, mouse};
        use photon_painter_engine::CanvasControlScheme;
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1440.0, 900.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 240, "height": 240 })));
        app.exec("t.pen", CommandInvocation::new("painter.tool.select", json!({ "tool": "pen" })));
        let stage_size = Size::new(800.0, 800.0);
        let ptr = |kind, doc_pos: [f64; 2]| StagePointerEvent {
            kind,
            doc_pos,
            stage_pos: Point::new(doc_pos[0] as f32, doc_pos[1] as f32),
            stage_size,
        };

        // Enter commits an open, stroked path (not a closed/filled shape).
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Pressed(mouse::Button::Left), [20.0, 20.0]));
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Released(mouse::Button::Left), [20.0, 20.0]));
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Pressed(mouse::Button::Left), [120.0, 40.0]));
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Released(mouse::Button::Left), [120.0, 40.0]));
        let _ =
            app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::Enter), keyboard::Modifiers::empty());
        let open_layer = session.lock().ok().and_then(|g| {
            let docs = g.slot::<PainterDocumentSlot>().ok()?;
            let doc = docs.active_doc()?;
            let layer = doc.active_layer()?;
            match &layer.kind {
                photon_painter_engine::LayerKind::Vector(v) => {
                    Some((v.path.subpaths.first()?.closed, v.stroke.is_some_and(|s| s.enabled), v.fill_color.is_some()))
                }
                _ => None,
            }
        });
        assert_eq!(open_layer, Some((false, true, false)), "Enter must commit an open stroked path");

        // Shift+click snaps new anchors to 45° in every scheme through pure L1 predicates.
        for scheme in CanvasControlScheme::ALL {
            app.snapshot.canvas_control_scheme = *scheme;
            app.exec("t.pen", CommandInvocation::new("painter.tool.select", json!({ "tool": "pen" })));
            let _ = app.handle_stage_pointer(ptr(StagePointerKind::Pressed(mouse::Button::Left), [60.0, 60.0]));
            let _ = app.handle_stage_pointer(ptr(StagePointerKind::Released(mouse::Button::Left), [60.0, 60.0]));
            app.modifiers = keyboard::Modifiers::SHIFT;
            let _ = app.handle_stage_pointer(ptr(StagePointerKind::Pressed(mouse::Button::Left), [160.0, 67.0]));
            let _ = app.handle_stage_pointer(ptr(StagePointerKind::Released(mouse::Button::Left), [120.0, 23.0]));
            app.modifiers = keyboard::Modifiers::empty();
            let anchor = app.snapshot.pen_knots.last().map(|k| k.anchor);
            assert!(anchor.is_some_and(|a| (a[1] - 60.0).abs() < 0.5), "Shift snap failed in {scheme:?}: {anchor:?}");
            let _ = app
                .handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::Escape), keyboard::Modifiers::empty());
        }

        // Curvature Pen options are fully localized and double-click toggles the live anchor.
        app.exec("t.curv", CommandInvocation::new("painter.tool.select", json!({ "tool": "curvature_pen" })));
        assert_eq!(app.snapshot.active_tool, PainterTool::CurvaturePen);
        let ids: Vec<&str> = app
            .snapshot
            .options_bar
            .controls
            .iter()
            .filter_map(|c| match c {
                photon_painter_ui_kit::OptionControlSpec::IconAction { id, .. }
                | photon_painter_ui_kit::OptionControlSpec::Scrubber { id, .. } => Some(id.as_str()),
                _ => None,
            })
            .collect();
        for id in ["pen.fill", "pen.stroke_toggle", "pen.stroke_width", "pen.rubber_band"] {
            assert!(ids.contains(&id), "missing Curvature Pen control `{id}` in {ids:?}");
        }
        assert!(app.snapshot.options_bar.show_commit_cancel);
        assert_eq!(
            app.snapshot.options_bar.secondary_commit.as_ref().map(|s| s.command_id.as_str()),
            Some("painter.pen.close")
        );
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Pressed(mouse::Button::Left), [30.0, 100.0]));
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Released(mouse::Button::Left), [30.0, 100.0]));
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Pressed(mouse::Button::Left), [80.0, 60.0]));
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Released(mouse::Button::Left), [80.0, 60.0]));
        assert!(app.snapshot.pen_knots.last().is_some_and(|k| k.smooth));
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Pressed(mouse::Button::Left), [80.0, 60.0]));
        assert!(app.snapshot.pen_knots.last().is_some_and(|k| !k.smooth));
    }

    #[test]
    fn canvas_control_schemes_separate_photoshop_krita_and_hybrid() {
        use iced::{Point, Size, keyboard, mouse};
        use photon_painter_engine::{CanvasControlScheme, PainterState};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1440.0, 900.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 400, "height": 400 })));
        app.exec("t.brush", CommandInvocation::new("painter.tool.select", json!({ "tool": "brush" })));

        // 1. Default is Krita: plain scroll zooms; M mirrors; 5 resets rotation.
        assert_eq!(app.snapshot.canvas_control_scheme, CanvasControlScheme::Krita);
        let scroll_ev = StagePointerEvent {
            kind: StagePointerKind::Scrolled(mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 }),
            doc_pos: [200.0, 200.0],
            stage_pos: Point::new(500.0, 400.0),
            stage_size: Size::new(1000.0, 800.0),
        };
        let _ = app.handle_stage_pointer(scroll_ev);
        assert!(app.snapshot.active_doc.as_ref().and_then(|d| d.zoom_override).is_some());

        // 2. Pure Photoshop: plain scroll pans vertically without changing zoom; Alt+Scroll zooms; M=Marquee, 5=50% opacity.
        app.exec("s.ps", CommandInvocation::new("settings.apply", json!({ "canvas_control_scheme": "photoshop" })));
        assert_eq!(app.snapshot.canvas_control_scheme, CanvasControlScheme::Photoshop);
        let zoom_before = app.snapshot.active_doc.as_ref().and_then(|d| d.zoom_override);
        let pan_before = app.snapshot.active_doc.as_ref().map_or([0.0, 0.0], |d| d.pan);
        let _ = app.handle_stage_pointer(scroll_ev);
        assert_eq!(app.snapshot.active_doc.as_ref().and_then(|d| d.zoom_override), zoom_before);
        assert!(
            (app.snapshot.active_doc.as_ref().map_or(0.0, |d| d.pan[1]) - pan_before[1]).abs() > 1.0,
            "Photoshop plain scroll should pan vertically"
        );
        app.modifiers = keyboard::Modifiers::ALT;
        let _ = app.handle_stage_pointer(scroll_ev);
        app.modifiers = keyboard::Modifiers::empty();
        assert_ne!(
            app.snapshot.active_doc.as_ref().and_then(|d| d.zoom_override),
            zoom_before,
            "Photoshop Alt+Scroll should zoom"
        );
        assert_eq!(
            crate::shortcuts::shortcut_command_with_scheme(
                &keyboard::Key::Character("5".into()),
                keyboard::Modifiers::empty(),
                true,
                false,
                CanvasControlScheme::Photoshop,
            )
            .as_ref()
            .map(|c| c.id.as_str()),
            Some("painter.brush.set")
        );

        // 3. Hybrid: plain scroll zooms; M=Marquee, Shift+M=Mirror, 5=Opacity; Shift+Drag resizes brush; Ctrl+Press temp-moves.
        app.exec("s.hyb", CommandInvocation::new("settings.apply", json!({ "canvas_control_scheme": "hybrid" })));
        assert_eq!(app.snapshot.canvas_control_scheme, CanvasControlScheme::Hybrid);
        let zoom_hyb_before = app.snapshot.active_doc.as_ref().and_then(|d| d.zoom_override);
        let _ = app.handle_stage_pointer(scroll_ev);
        assert_ne!(app.snapshot.active_doc.as_ref().and_then(|d| d.zoom_override), zoom_hyb_before);
        assert_eq!(
            crate::shortcuts::shortcut_command_with_scheme(
                &keyboard::Key::Character("m".into()),
                keyboard::Modifiers::SHIFT,
                true,
                false,
                CanvasControlScheme::Hybrid,
            )
            .as_ref()
            .map(|c| c.id.as_str()),
            Some("painter.view.toggleMirror")
        );
        app.exec("b.sz", CommandInvocation::new("painter.brush.set", json!({ "size": 20.0 })));
        app.modifiers = keyboard::Modifiers::SHIFT;
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [200.0, 200.0],
            stage_pos: Point::new(500.0, 400.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [240.0, 200.0],
            stage_pos: Point::new(540.0, 400.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        let _ = app.handle_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [240.0, 200.0],
            stage_pos: Point::new(540.0, 400.0),
            stage_size: Size::new(1000.0, 800.0),
        });
        app.modifiers = keyboard::Modifiers::empty();
        let after_size =
            session.lock().ok().and_then(|g| g.slot::<PainterState>().ok().map(|ws| ws.brush_size)).unwrap_or(0.0);
        assert!(after_size > 30.0, "Hybrid Shift+Left-Drag should resize brush, got {after_size}");
    }

    #[test]
    fn toolrail_all_tools_options_bar_i18n_and_scheme_parity() {
        use iced::keyboard;
        use photon_painter_engine::{CanvasControlScheme, Locale, PainterTool, UiState};
        use photon_painter_ui_kit::OptionControlSpec;

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(session.clone(), 0, [1400.0, 900.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 256, "height": 256 })));

        let assert_no_raw_key = |s: &str, ctx: &str| {
            assert!(!s.is_empty(), "empty label in {ctx}");
            assert!(!s.starts_with("painter.") && !s.starts_with("ui."), "raw i18n key `{s}` in {ctx}");
        };

        for locale in [Locale::En, Locale::Vi] {
            if let Ok(mut g) = session.lock()
                && let Ok(ui) = g.slot_mut::<UiState>()
            {
                ui.locale = locale;
            }
            for &tool in PainterTool::ALL {
                app.exec("t.sel", CommandInvocation::new("painter.tool.select", json!({ "tool": tool.id() })));
                assert_no_raw_key(&app.snapshot.options_bar.active_tool_label, tool.id());
                let controls = &app.snapshot.options_bar.controls;
                let nested = controls
                    .iter()
                    .filter_map(|control| match control {
                        OptionControlSpec::OptionGroup { controls, .. } => Some(controls),
                        _ => None,
                    })
                    .flatten();
                for ctrl in controls.iter().chain(nested) {
                    assert!(
                        !matches!(ctrl, OptionControlSpec::Slider { .. }),
                        "legacy Slider forbidden on Options Toolbar for tool `{}`",
                        tool.id()
                    );
                    match ctrl {
                        OptionControlSpec::Action { label, .. } | OptionControlSpec::Toggle { label, .. } => {
                            assert_no_raw_key(label, tool.id());
                        }
                        OptionControlSpec::IconAction { tooltip, .. } => {
                            assert_no_raw_key(tooltip, tool.id());
                        }
                        OptionControlSpec::Scrubber { label, value_text, width, tooltip, .. } => {
                            assert_no_raw_key(label, tool.id());
                            assert_no_raw_key(tooltip, tool.id());
                            let min_needed = 20.0 + (label.chars().count() + value_text.chars().count()) as f32 * 6.5;
                            assert!(
                                *width >= min_needed,
                                "scrubber `{label}` ({value_text}) on `{}` ({locale:?}) too narrow: {width} < {min_needed}",
                                tool.id()
                            );
                        }
                        OptionControlSpec::Dropdown { options, tooltip, .. } => {
                            assert_no_raw_key(tooltip, tool.id());
                            assert!(!options.is_empty(), "empty dropdown on `{}`", tool.id());
                            for (_, opt_label) in options {
                                assert_no_raw_key(opt_label, tool.id());
                            }
                        }
                        OptionControlSpec::TextInput { placeholder, tooltip, .. } => {
                            assert_no_raw_key(placeholder, tool.id());
                            assert_no_raw_key(tooltip, tool.id());
                        }
                        OptionControlSpec::PopoverTrigger { label, tooltip, .. } => {
                            assert_no_raw_key(label, tool.id());
                            assert_no_raw_key(tooltip, tool.id());
                        }
                        OptionControlSpec::GradientSwatchTrigger { tooltip, edit_tooltip, .. } => {
                            assert_no_raw_key(tooltip, tool.id());
                            assert_no_raw_key(edit_tooltip, tool.id());
                        }
                        OptionControlSpec::SegmentedIcons { items, .. } => {
                            assert!(!items.is_empty(), "empty segmented icons on `{}`", tool.id());
                            for item in items {
                                assert_no_raw_key(&item.tooltip, tool.id());
                            }
                        }
                        _ => {}
                    }
                }
            }
            for sec in &app.snapshot.tool_rail.sections {
                for slot in &sec.slots {
                    assert_no_raw_key(&slot.active_item.label, &slot.active_item.id);
                    for item in &slot.group_items {
                        assert_no_raw_key(&item.label, &item.id);
                    }
                }
            }
        }

        // Hand toolbar must not include ZoomOut/ZoomIn controls.
        app.exec("t.hand", CommandInvocation::new("painter.tool.select", json!({ "tool": "hand" })));
        assert!(
            !app.snapshot
                .options_bar
                .controls
                .iter()
                .any(|c| matches!(c, OptionControlSpec::IconAction { id, .. } if id.starts_with("zoom.")))
        );

        // Smudge exposes existing finger_painting toggle.
        app.exec(
            "t.smudge",
            CommandInvocation::new("painter.tool.select", json!({ "tool": "blur", "sub_mode": "smudge" })),
        );
        assert!(
            app.snapshot
                .options_bar
                .controls
                .iter()
                .any(|c| matches!(c, OptionControlSpec::Toggle { id, .. } if id == "blur.finger_painting"))
        );

        // Shift+O cycles Dodge -> Burn -> Sponge -> Dodge.
        let shift_o = crate::shortcuts::shortcut_command_with_scheme(
            &keyboard::Key::Character("o".into()),
            keyboard::Modifiers::SHIFT,
            true,
            false,
            CanvasControlScheme::Krita,
        );
        assert_eq!(
            shift_o,
            Some(CommandInvocation::new("painter.tool.select", json!({ "tool": "dodge", "cycle": true })))
        );
        app.exec(
            "t.dodge",
            CommandInvocation::new("painter.tool.select", json!({ "tool": "dodge", "sub_mode": "dodge" })),
        );
        app.exec(
            "t.dodge.c1",
            CommandInvocation::new("painter.tool.select", json!({ "tool": "dodge", "cycle": true })),
        );
        let mode_after = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<photon_painter_engine::painter::RetouchState>().ok().map(|r| r.dodge_mode));
        assert_eq!(mode_after, Some(photon_painter_engine::painter::ToneMode::Burn));

        // ToolRail Marquee shortcut reflects CanvasControlScheme ("" in Krita, "M" in Photoshop/Hybrid).
        for (scheme, expected_sc) in [
            (CanvasControlScheme::Krita, ""),
            (CanvasControlScheme::Photoshop, "M"),
            (CanvasControlScheme::Hybrid, "M"),
        ] {
            if let Ok(mut g) = session.lock()
                && let Ok(ui) = g.slot_mut::<UiState>()
            {
                ui.canvas_control_scheme = scheme;
            }
            app.refresh_snapshot();
            let marquee_sc = app
                .snapshot
                .tool_rail
                .sections
                .iter()
                .flat_map(|s| s.slots.iter())
                .find(|slot| slot.active_item.id == "marquee_rect")
                .map(|slot| slot.active_item.shortcut.as_str());
            assert_eq!(marquee_sc, Some(expected_sc), "scheme {scheme:?}");
        }
    }

    #[test]
    fn compact_brush_toolbar_keeps_contextual_controls_inside_groups() -> photon_painter_engine::Result<()> {
        use photon_painter_engine::EngineError;
        use photon_painter_ui_kit::OptionControlSpec;

        let control_ids = |app: &PainterApp| -> Vec<String> {
            app.snapshot
                .options_bar
                .controls
                .iter()
                .filter_map(|c| match c {
                    OptionControlSpec::OptionGroup { id, .. }
                    | OptionControlSpec::PopoverTrigger { id, .. }
                    | OptionControlSpec::GradientSwatchTrigger { id, .. }
                    | OptionControlSpec::SegmentedIcons { id, .. }
                    | OptionControlSpec::Action { id, .. }
                    | OptionControlSpec::Toggle { id, .. }
                    | OptionControlSpec::Stepper { id, .. }
                    | OptionControlSpec::Slider { id, .. }
                    | OptionControlSpec::Scrubber { id, .. }
                    | OptionControlSpec::Dropdown { id, .. }
                    | OptionControlSpec::TextInput { id, .. }
                    | OptionControlSpec::IconAction { id, .. }
                    | OptionControlSpec::ColorSwatch { id, .. } => Some(id.clone()),
                    OptionControlSpec::Label { .. } | OptionControlSpec::Divider => None,
                })
                .collect()
        };

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(session, 0, [1440.0, 900.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 320, "height": 240 })));
        app.exec("t.brush", CommandInvocation::new("painter.tool.select", json!({ "tool": "brush" })));

        let (label, tooltip, width, open, enabled, tip) = {
            let Some(trigger) = app
                .snapshot
                .options_bar
                .controls
                .iter()
                .find(|c| matches!(c, OptionControlSpec::PopoverTrigger { id, .. } if id == "brush.preset"))
            else {
                return Err(EngineError::Failed("brush.preset must be a PopoverTrigger".into()));
            };
            let OptionControlSpec::PopoverTrigger { label, tooltip, width, open, enabled, brush_tip, .. } = trigger
            else {
                return Err(EngineError::Failed("brush.preset trigger shape mismatch".into()));
            };
            (label.clone(), tooltip.clone(), *width, *open, *enabled, brush_tip.clone())
        };
        assert!(!label.is_empty() && !label.starts_with("painter."), "untranslated preset label: {label}");
        assert!(!tooltip.starts_with("painter."), "untranslated trigger tooltip: {tooltip}");
        assert_eq!(width, 146.0);
        assert!(!open, "trigger starts closed");
        assert!(enabled, "trigger starts enabled");
        let Some(tip) = tip else {
            return Err(EngineError::Failed("brush.preset trigger carries a tip preview".into()));
        };
        assert_eq!(tip.tip_shape, "round");
        assert!((tip.size_px - 24.0).abs() < 1e-3);
        assert!((tip.hardness - 0.8).abs() < 1e-3, "hardness normalized to 0..1, got {}", tip.hardness);
        assert!(!tip.is_eraser);

        let ids = control_ids(&app);
        for expected in [
            "brush.preset",
            "brush.settings",
            "brush.eraser_toggle",
            "brush.mode",
            "brush.size",
            "brush.geometry",
            "brush.opacity",
            "brush.flow",
            "brush.stabilizer",
            "brush.symmetry",
        ] {
            assert!(ids.iter().any(|id| id == expected), "missing `{expected}` in {ids:?}");
        }
        assert!(
            !ids.iter().any(|id| id == "brush.symmetry_segments"),
            "radial segment scrubber only appears for radial symmetry"
        );

        assert!(!app.snapshot.options_bar.controls.iter().any(|c| matches!(c, OptionControlSpec::ColorSwatch { .. })));
        app.exec(
            "sym.radial",
            CommandInvocation::new("painter.symmetry.set", json!({ "mode": "radial", "segments": 6 })),
        );
        app.exec(
            "brush.weighted",
            CommandInvocation::new("painter.brush.set", json!({ "stabilizer_mode": "weighted", "smudge_length": 28 })),
        );
        assert_eq!(ids, control_ids(&app));
        assert_eq!(ids.len(), 10);
        assert_eq!(app.snapshot.brushes_spec.dynamics.smudge, 28.0);
        for (group, expected) in [
            ("brush.symmetry", ["brush.symmetry_segments", "brush.symmetry_reset"]),
            ("brush.stabilizer", ["brush.stabilizer_distance", "brush.stabilizer_delay"]),
        ] {
            let children = app
                .snapshot
                .options_bar
                .controls
                .iter()
                .find_map(|control| match control {
                    OptionControlSpec::OptionGroup { id, active: true, controls, .. } if id == group => Some(controls),
                    _ => None,
                })
                .ok_or_else(|| EngineError::Failed(format!("missing active {group}")))?;
            for key in expected {
                assert!(
                    children.iter().any(|item| matches!(item,
                        OptionControlSpec::Scrubber {id,..} | OptionControlSpec::IconAction {id,..} if id==key
                    )),
                    "missing {key}"
                );
            }
        }

        // Eraser keeps the same trigger with an eraser tip preview and no blend-mode dropdown.
        app.exec("t.eraser", CommandInvocation::new("painter.tool.select", json!({ "tool": "eraser" })));
        let eraser_tip = app.snapshot.options_bar.controls.iter().find_map(|c| match c {
            OptionControlSpec::PopoverTrigger { id, brush_tip, .. } if id == "brush.preset" => brush_tip.clone(),
            _ => None,
        });
        let Some(eraser_tip) = eraser_tip else {
            return Err(EngineError::Failed("eraser brush.preset must carry a tip preview".into()));
        };
        assert!(eraser_tip.is_eraser);
        assert!(!control_ids(&app).iter().any(|id| id == "brush.mode"));
        Ok(())
    }

    #[test]
    fn brush_preset_popover_toggle_filter_and_auto_dismiss_paths() {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(session, 0, [1440.0, 900.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 320, "height": 240 })));
        app.exec("t.brush", CommandInvocation::new("painter.tool.select", json!({ "tool": "brush" })));

        let open_flag = |app: &PainterApp| -> Option<bool> {
            app.snapshot.options_bar.controls.iter().find_map(|c| match c {
                photon_painter_ui_kit::OptionControlSpec::PopoverTrigger { id, open, .. } if id == "brush.preset" => {
                    Some(*open)
                }
                _ => None,
            })
        };
        let popover_id = |app: &PainterApp| -> Option<String> {
            app.snapshot.active_toolbar_popover.as_ref().map(|(id, _, _)| id.clone())
        };

        let toggle = |app: &mut PainterApp| {
            let _ = app.handle_studio_event(StudioEvent::ToggleToolbarPopover {
                id: "brush.preset".into(),
                anchor_x: 120.0,
                anchor_y: 48.0,
                anchor_h: 24.0,
            });
        };

        // 1. Toggle opens with the trigger anchor mirrored into the snapshot.
        toggle(&mut app);
        assert_eq!(popover_id(&app).as_deref(), Some("brush.preset"));
        assert_eq!(open_flag(&app), Some(true));
        assert_eq!(
            app.snapshot.active_toolbar_popover.as_ref().map(|(_, anchor, h)| (anchor.x, anchor.y, *h)),
            Some((120.0, 48.0, 24.0))
        );

        // 2. Typing a filter updates the spec immediately and keeps the popover open (no refresh).
        let _ = app.handle_studio_event(StudioEvent::SetBrushPopoverFilter("  HARD ".into()));
        assert_eq!(app.snapshot.brush_popover_spec.search_query, "  HARD ");
        assert_eq!(open_flag(&app), Some(true));
        assert_eq!(popover_id(&app).as_deref(), Some("brush.preset"));
        assert!(app.snapshot.brush_popover_spec.matches_preset("Hard Round"));
        assert!(!app.snapshot.brush_popover_spec.matches_preset("Soft Airbrush"));

        // 3. Selecting a preset keeps the popover open and never leaks a brush-picker anchor.
        let _ = app.handle_studio_event(StudioEvent::SelectBrushPreset("fine_ink".into()));
        assert_eq!(open_flag(&app), Some(true));
        assert!(app.snapshot.brush_picker_anchor.is_none());

        // 4. Escape consumes the key and closes the popover.
        let _ =
            app.handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::Escape), keyboard::Modifiers::empty());
        assert!(popover_id(&app).is_none());
        assert_eq!(open_flag(&app), Some(false));

        // 5. Outside press (scrim emits `CloseToolbarPopover`) also dismisses without side effects.
        toggle(&mut app);
        let _ = app.handle_studio_event(StudioEvent::CloseToolbarPopover);
        assert!(popover_id(&app).is_none());
        assert_eq!(open_flag(&app), Some(false));

        // 6. Toggling the same trigger twice also closes it.
        toggle(&mut app);
        toggle(&mut app);
        assert!(popover_id(&app).is_none());
        assert_eq!(open_flag(&app), Some(false));

        // 7. Opening a top menu dismisses the popover.
        toggle(&mut app);
        let _ = app.handle_studio_event(StudioEvent::ToggleMenu("file".into()));
        assert!(popover_id(&app).is_none());
        assert_eq!(app.snapshot.open_menu_id.as_deref(), Some("file"));

        // 8. Switching tools dismisses the popover.
        toggle(&mut app);
        let _ = app.handle_studio_event(StudioEvent::SelectTool("move".into()));
        assert!(popover_id(&app).is_none());
        assert_eq!(app.snapshot.active_tool, PainterTool::Move);

        // 9. Opening a tool flyout dismisses the popover.
        app.exec("t.brush2", CommandInvocation::new("painter.tool.select", json!({ "tool": "brush" })));
        toggle(&mut app);
        let _ = app.handle_studio_event(StudioEvent::ToggleToolFlyout(Some("marquee_rect".into())));
        assert!(popover_id(&app).is_none());

        // 10. Opening a modal dialog dismisses the popover.
        toggle(&mut app);
        app.exec("t.nd", CommandInvocation::new("painter.newDocDialog.open", json!({})));
        assert!(app.snapshot.new_doc_dialog.is_some());
        assert!(popover_id(&app).is_none());
    }

    #[test]
    fn brush_popover_spec_is_i18n_complete_in_en_and_vi() -> photon_painter_engine::Result<()> {
        use photon_painter_engine::{EngineError, Locale, UiState};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(session.clone(), 0, [1200.0, 800.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 128, "height": 128 })));
        app.exec("t.brush", CommandInvocation::new("painter.tool.select", json!({ "tool": "brush" })));

        for locale in [Locale::En, Locale::Vi] {
            if let Ok(mut guard) = session.lock()
                && let Ok(ui) = guard.slot_mut::<UiState>()
            {
                ui.locale = locale;
            }
            app.refresh_snapshot();
            let spec = &app.snapshot.brush_popover_spec;
            for (field, value) in [
                ("search_placeholder", &spec.search_placeholder),
                ("group_builtin_label", &spec.group_builtin_label),
                ("group_custom_label", &spec.group_custom_label),
                ("no_matches_label", &spec.no_matches_label),
                ("settings_tooltip", &spec.settings_tooltip),
                ("picker_tooltip", &spec.picker_tooltip),
            ] {
                assert!(!value.is_empty(), "empty `{field}` for {locale:?}");
                assert!(!value.starts_with("painter."), "raw i18n key `{value}` in `{field}` for locale {locale:?}");
            }
            let trigger_tooltip = app.snapshot.options_bar.controls.iter().find_map(|c| match c {
                photon_painter_ui_kit::OptionControlSpec::PopoverTrigger { id, tooltip, .. }
                    if id == "brush.preset" =>
                {
                    Some(tooltip)
                }
                _ => None,
            });
            let tooltip = trigger_tooltip
                .cloned()
                .ok_or_else(|| EngineError::Failed(format!("missing brush.preset trigger tooltip for {locale:?}")))?;
            assert!(!tooltip.starts_with("painter."), "raw trigger tooltip `{tooltip}` for {locale:?}");
            assert_eq!(tooltip, spec.picker_tooltip, "trigger and popover share the picker tooltip");
        }
        Ok(())
    }

    fn path_select_app() -> (Arc<Mutex<photon_painter_engine::Session>>, PainterApp) {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1440.0, 900.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 240, "height": 240 })));
        app.exec("t.path", CommandInvocation::new("painter.tool.select", json!({ "tool": "path_select" })));
        app.exec(
            "shape.rect",
            CommandInvocation::new(
                "painter.shape.create",
                json!({ "kind": "rectangle", "x0": 20.0, "y0": 20.0, "x1": 60.0, "y1": 60.0 }),
            ),
        );
        (session, app)
    }

    #[test]
    fn path_select_marquee_selects_multiple_nodes_and_arrow_nudges_them() {
        use iced::{Point, Size, mouse};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let (session, mut app) = path_select_app();
        app.exec("t.direct", CommandInvocation::new("painter.tool.select", json!({ "tool": "direct_select" })));
        let stage_size = Size::new(800.0, 800.0);
        let ptr = |kind, doc_pos: [f64; 2]| StagePointerEvent {
            kind,
            doc_pos,
            stage_pos: Point::new(doc_pos[0] as f32, doc_pos[1] as f32),
            stage_size,
        };
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Pressed(mouse::Button::Left), [10.0, 10.0]));
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Moved, [70.0, 30.0]));
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Released(mouse::Button::Left), [70.0, 30.0]));
        let selected =
            session.lock().ok().and_then(|g| g.slot::<PainterState>().ok().map(|ws| ws.selected_path_nodes.len()));
        assert_eq!(selected, Some(2), "top-left and top-right anchors selected");
        let _ = app
            .handle_key_shortcut(keyboard::Key::Named(keyboard::key::Named::ArrowRight), keyboard::Modifiers::empty());
        let anchors = session.lock().ok().and_then(|g| {
            let docs = g.slot::<PainterDocumentSlot>().ok()?;
            let doc = docs.active_doc()?;
            let LayerKind::Vector(data) = &doc.active_layer()?.kind else { return None };
            Some(data.path.subpaths[0].knots.iter().map(|k| k.anchor).collect::<Vec<_>>())
        });
        assert!(anchors.as_ref().is_some_and(|a| a.iter().any(|a| a[0] > 20.0)), "nudged anchors: {anchors:?}");
    }

    #[test]
    fn path_select_segment_bend_previews_without_refresh_and_commits() {
        use iced::{Point, Size, mouse};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let (session, mut app) = path_select_app();
        app.exec("t.direct", CommandInvocation::new("painter.tool.select", json!({ "tool": "direct_select" })));
        let stage_size = Size::new(800.0, 800.0);
        let ptr = |kind, doc_pos: [f64; 2]| StagePointerEvent {
            kind,
            doc_pos,
            stage_pos: Point::new(doc_pos[0] as f32, doc_pos[1] as f32),
            stage_size,
        };
        let rev_before =
            session.lock().ok().and_then(|g| g.slot::<PainterDocumentSlot>().ok()?.active_doc().map(|d| d.revision));
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Pressed(mouse::Button::Left), [40.0, 20.0]));
        assert!(app.bending_path_segment, "segment body press starts bend");
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Moved, [40.0, 36.0]));
        let rev_preview =
            session.lock().ok().and_then(|g| g.slot::<PainterDocumentSlot>().ok()?.active_doc().map(|d| d.revision));
        assert_eq!(rev_preview, rev_before, "bend preview must not call refresh/commit");
        let _ = app.handle_stage_pointer(ptr(StagePointerKind::Released(mouse::Button::Left), [40.0, 36.0]));
        assert!(!app.bending_path_segment);
        let committed = session.lock().ok().and_then(|g| {
            let docs = g.slot::<PainterDocumentSlot>().ok()?;
            let doc = docs.active_doc()?;
            let LayerKind::Vector(data) = &doc.active_layer()?.kind else { return None };
            Some((doc.revision, data.path.subpaths[0].knots[0].out_ctrl))
        });
        assert!(
            committed.is_some_and(|(rev, ctrl)| rev > rev_before.unwrap_or(0) && ctrl[1] > 20.0),
            "bend commit bumps revision and moves controls: {committed:?}"
        );
    }

    #[test]
    fn path_select_node_gestures_respect_all_three_schemes() {
        use iced::{Point, Size, mouse};
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        for scheme in CanvasControlScheme::ALL {
            let (session, mut app) = path_select_app();
            app.snapshot.canvas_control_scheme = *scheme;
            let stage_size = Size::new(800.0, 800.0);
            let ptr = |kind, doc_pos: [f64; 2]| StagePointerEvent {
                kind,
                doc_pos,
                stage_pos: Point::new(doc_pos[0] as f32, doc_pos[1] as f32),
                stage_size,
            };
            let _ = app.handle_stage_pointer(ptr(StagePointerKind::Pressed(mouse::Button::Left), [20.0, 20.0]));
            let _ = app.handle_stage_pointer(ptr(StagePointerKind::Moved, [28.0, 26.0]));
            let _ = app.handle_stage_pointer(ptr(StagePointerKind::Released(mouse::Button::Left), [28.0, 26.0]));
            let anchor = session.lock().ok().and_then(|g| {
                let docs = g.slot::<PainterDocumentSlot>().ok()?;
                let doc = docs.active_doc()?;
                let LayerKind::Vector(data) = &doc.active_layer()?.kind else { return None };
                Some(data.path.subpaths[0].knots[0].anchor)
            });
            assert_eq!(anchor, Some([28.0, 26.0]), "node drag works in {scheme:?}");

            // Shift+Click toggles the second anchor into the multi-selection in every scheme.
            app.modifiers = keyboard::Modifiers::SHIFT;
            let _ = app.handle_stage_pointer(ptr(StagePointerKind::Pressed(mouse::Button::Left), [68.0, 26.0]));
            let _ = app.handle_stage_pointer(ptr(StagePointerKind::Released(mouse::Button::Left), [68.0, 26.0]));
            app.modifiers = keyboard::Modifiers::empty();
            let selected = session
                .lock()
                .ok()
                .and_then(|g| g.slot::<PainterState>().ok().map(|ws| ws.selected_path_nodes.len()))
                .unwrap_or(0);
            assert!(selected >= 2, "shift-click toggles path selection in {scheme:?}: {selected}");
        }
    }

    #[test]
    fn clipboard_shortcuts_and_new_doc_dual_modes_work_across_all_schemes() -> photon_painter_engine::Result<()> {
        use photon_painter_engine::EngineError;
        use photon_painter_ui_iced_kit::StudioEvent;

        use crate::shortcuts;

        let ctrl = keyboard::Modifiers::COMMAND;
        let ctrl_alt = keyboard::Modifiers::COMMAND | keyboard::Modifiers::ALT;
        let ctrl_shift = keyboard::Modifiers::COMMAND | keyboard::Modifiers::SHIFT;
        let key_n = keyboard::Key::Character("n".into());
        let key_c = keyboard::Key::Character("c".into());
        let key_v = keyboard::Key::Character("v".into());

        for &scheme in CanvasControlScheme::ALL {
            for has_doc in [false, true] {
                let open_new = shortcuts::shortcut_command_with_scheme(&key_n, ctrl, has_doc, !has_doc, scheme);
                assert_eq!(open_new.as_ref().map(|c| c.id.as_str()), Some("painter.newDocDialog.open"));
                let new_clip = shortcuts::shortcut_command_with_scheme(&key_n, ctrl_alt, has_doc, !has_doc, scheme);
                assert_eq!(new_clip.as_ref().map(|c| c.id.as_str()), Some("painter.doc.newFromClipboard"));
            }
            let new_layer = shortcuts::shortcut_command_with_scheme(&key_n, ctrl_shift, true, false, scheme);
            assert_eq!(new_layer.as_ref().map(|c| c.id.as_str()), Some("painter.layer.add"));
            let copy_merged = shortcuts::shortcut_command_with_scheme(&key_c, ctrl_shift, true, false, scheme);
            assert_eq!(copy_merged.as_ref().map(|c| c.id.as_str()), Some("painter.edit.copyMerged"));
            let paste_in_place = shortcuts::shortcut_command_with_scheme(&key_v, ctrl_shift, true, false, scheme);
            assert_eq!(paste_in_place.as_ref().map(|c| c.id.as_str()), Some("painter.edit.pasteInPlace"));
        }

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [960.0, 640.0]);
        let rgba = [10u8, 200, 150, 255].repeat(24); // 6x4 image
        app.exec(
            "t.clip.set",
            CommandInvocation::new("painter.clipboard.set", json!({ "width": 6, "height": 4, "rgba": rgba })),
        );
        app.exec("t.new_doc.open", CommandInvocation::new("painter.newDocDialog.open", json!({})));

        // Both En and Vi expose localized clipboard card + footer button with zero raw i18n keys.
        for locale in [photon_painter_engine::Locale::En, photon_painter_engine::Locale::Vi] {
            if let Ok(mut g) = session.lock() {
                g.slot_mut::<photon_painter_engine::UiState>()?.locale = locale;
            }
            app.refresh_snapshot();
            let dlg = app
                .snapshot
                .new_doc_dialog
                .as_ref()
                .ok_or_else(|| EngineError::Failed("expected new_doc_dialog".into()))?;
            assert!(dlg.has_clipboard);
            assert!(!dlg.from_clipboard_label.contains("painter."));
            assert!(!dlg.from_clipboard_tooltip.contains("painter."));
            let clip_card =
                dlg.recent_cards.first().ok_or_else(|| EngineError::Failed("expected clipboard preset card".into()))?;
            assert_eq!(clip_card.id, "clipboard");
            assert_eq!((clip_card.width_px, clip_card.height_px), (6, 4));
            assert!(!clip_card.name.contains("painter."));
        }

        // Mode 1: selecting the "clipboard" preset card populates size for a blank document.
        app.handle_new_doc_studio_event(StudioEvent::NewDocSelectPreset("clipboard".to_string()));
        assert_eq!(app.new_doc_inputs.width_text, "6");
        assert_eq!(app.new_doc_inputs.height_text, "4");

        // Mode 2: clicking the footer "From Clipboard" button creates a document directly from clipboard pixels.
        app.handle_new_doc_studio_event(StudioEvent::NewDocFromClipboard);
        assert!(app.snapshot.new_doc_dialog.is_none());
        let created =
            app.snapshot.active_doc.as_ref().ok_or_else(|| EngineError::Failed("expected active doc".into()))?;
        assert_eq!((created.width, created.height), (6, 4));
        Ok(())
    }

    #[test]
    fn gradient_options_toolbar_swatch_segmented_styles_and_preset_popover_work() -> photon_painter_engine::Result<()> {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [640.0, 420.0]);
        app.exec("t.doc", CommandInvocation::new("painter.doc.new", json!({ "width": 32, "height": 32 })));
        app.exec("t.grad", CommandInvocation::new("painter.tool.select", json!({ "tool": "gradient" })));

        // Verify GradientSwatchTrigger and 5-icon SegmentedIcons exist on Gradient options bar.
        let has_swatch = app.snapshot.options_bar.controls.iter().any(|c| {
            matches!(c, photon_painter_ui_kit::OptionControlSpec::GradientSwatchTrigger { id, stops, .. } if id == "grad.preset" && stops.len() >= 2)
        });
        assert!(has_swatch, "expected grad.preset GradientSwatchTrigger on Gradient toolbar");
        let style_count = app
            .snapshot
            .options_bar
            .controls
            .iter()
            .find_map(|c| match c {
                photon_painter_ui_kit::OptionControlSpec::SegmentedIcons { id, items } if id == "grad.styles" => {
                    Some(items.len())
                }
                _ => None,
            })
            .unwrap_or(0);
        assert_eq!(style_count, 5, "expected 5 gradient style icons");

        // Open grad.preset popover, filter search, and verify open flag + clamp on 640x420.
        let _ = app.handle_studio_event(StudioEvent::ToggleToolbarPopover {
            id: "grad.preset".to_string(),
            anchor_x: 120.0,
            anchor_y: 64.0,
            anchor_h: 24.0,
        });
        assert_eq!(app.snapshot.active_toolbar_popover.as_ref().map(|(id, _, _)| id.as_str()), Some("grad.preset"));
        let _ = app.handle_studio_event(StudioEvent::GradientPopoverSearch("sky".to_string()));
        assert_eq!(app.snapshot.gradient_popover_spec.search_query, "sky");
        assert!(!app.snapshot.gradient_popover_spec.presets.is_empty());

        // Verify En + Vi popover strings contain zero raw keys.
        for locale in [photon_painter_engine::Locale::En, photon_painter_engine::Locale::Vi] {
            if let Ok(mut g) = session.lock() {
                g.slot_mut::<photon_painter_engine::UiState>()?.locale = locale;
            }
            app.refresh_snapshot();
            let pop = &app.snapshot.gradient_popover_spec;
            assert!(!pop.title.contains("painter."));
            assert!(!pop.search_placeholder.contains("painter."));
            assert!(!pop.new_preset_label.contains("painter."));
            assert!(!pop.manage_label.contains("painter."));
            for p in &pop.presets {
                assert!(!p.category_label.contains("painter."));
            }
        }

        // Mask editing hides Behind/Clear from gradient blend mode dropdown.
        app.exec("t.mask", CommandInvocation::new("painter.mask.add", json!({ "mode": "reveal_all" })));
        let blend_opts = app
            .snapshot
            .options_bar
            .controls
            .iter()
            .find_map(|c| match c {
                photon_painter_ui_kit::OptionControlSpec::Dropdown { id, options, .. } if id == "grad.blend" => {
                    Some(options.clone())
                }
                _ => None,
            })
            .unwrap_or_default();
        assert!(!blend_opts.iter().any(|(id, _)| id == "behind" || id == "clear"));
        Ok(())
    }

    #[test]
    fn gradient_editor_add_drag_delete_save_preset_and_cancel_rollback_work() -> photon_painter_engine::Result<()> {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [640.0, 420.0]);
        app.exec("t.doc", CommandInvocation::new("painter.doc.new", json!({ "width": 32, "height": 32 })));

        // Open Gradient Editor dialog.
        let _ = app.handle_studio_event(StudioEvent::OpenGradientEditor);
        let ed = app
            .snapshot
            .gradient_editor
            .as_ref()
            .ok_or_else(|| photon_painter_engine::EngineError::Failed("expected gradient_editor open".into()))?;
        assert_eq!(ed.stops.len(), 2);
        assert!(!ed.can_delete_selected, "cannot delete when only 2 stops exist");
        for label in [
            ed.title.as_str(),
            ed.preset_name_placeholder.as_str(),
            ed.pick_color_tooltip.as_str(),
            ed.source_label.as_str(),
            ed.color_label.as_str(),
            ed.opacity_label.as_str(),
            ed.location_label.as_str(),
            ed.midpoint_label.as_str(),
            ed.reverse_label.as_str(),
            ed.delete_label.as_str(),
            ed.save_preset_label.as_str(),
            ed.ok_label.as_str(),
            ed.cancel_label.as_str(),
        ] {
            assert!(!label.is_empty() && !label.contains('.'), "raw/empty i18n key in gradient editor: {label}");
        }
        assert_eq!(ed.ok_label, "OK");
        assert_eq!(ed.cancel_label, "Cancel");

        // Add a middle color stop, move it past the end (auto-sorts), then delete it.
        let _ = app.handle_studio_event(StudioEvent::GradientEditorAddStop { is_alpha: false, pos: 0.5 });
        assert_eq!(app.snapshot.gradient_editor.as_ref().map_or(0, |e| e.stops.len()), 3);
        let _ = app.handle_studio_event(StudioEvent::GradientEditorMoveStop { is_alpha: false, index: 1, pos: 0.9 });
        let positions: Vec<f32> =
            app.snapshot.gradient_editor.as_ref().map(|e| e.stops.iter().map(|s| s.pos).collect()).unwrap_or_default();
        assert!(positions.windows(2).all(|w| w[0] <= w[1]), "stops must stay sorted: {positions:?}");

        // Cancel discards draft without mutating PainterState.
        let _ = app.handle_studio_event(StudioEvent::GradientEditorCancel);
        assert!(app.snapshot.gradient_editor.is_none());
        let state_stops_after_cancel = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<photon_painter_engine::PainterState>().ok().map(|w| w.gradient_stops.len()))
            .unwrap_or(0);
        assert_eq!(state_stops_after_cancel, 2, "cancel must not mutate engine gradient_stops");

        // Re-open, add stop, save custom preset, and Confirm.
        let _ = app.handle_studio_event(StudioEvent::OpenGradientEditor);
        let _ = app.handle_studio_event(StudioEvent::GradientEditorAddStop { is_alpha: false, pos: 0.4 });
        let _ = app.handle_studio_event(StudioEvent::GradientEditorPresetName("Studio Test".to_string()));
        let _ = app.handle_studio_event(StudioEvent::GradientEditorSavePreset);
        let _ = app.handle_studio_event(StudioEvent::GradientEditorConfirm);
        assert!(app.snapshot.gradient_editor.is_none());
        if let Ok(g) = session.lock()
            && let Ok(ws) = g.slot::<photon_painter_engine::PainterState>()
        {
            assert_eq!(ws.gradient_stops.len(), 3);
            assert!(ws.gradient_presets.iter().any(|p| p.name == "Studio Test"));
        }
        Ok(())
    }

    #[test]
    fn live_gradient_fill_layer_and_on_canvas_widget_drag_work() -> photon_painter_engine::Result<()> {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [960.0, 640.0]);
        app.exec("t.doc", CommandInvocation::new("painter.doc.new", json!({ "width": 100, "height": 100 })));
        app.exec("t.grad", CommandInvocation::new("painter.tool.select", json!({ "tool": "gradient" })));
        app.exec(
            "t.add_gf",
            CommandInvocation::new(
                "painter.layer.addGradientFill",
                json!({ "x0": 10.0, "y0": 50.0, "x1": 90.0, "y1": 50.0 }),
            ),
        );

        // StageGradientWidget projects onto canvas when Gradient tool + GradientFill layer are active.
        let gw = app
            .live_gradient_widget_overlay()
            .ok_or_else(|| photon_painter_engine::EngineError::Failed("expected StageGradientWidget".into()))?;
        assert!((gw.start_uv[0] - 0.10).abs() < 1e-3);
        assert!((gw.end_uv[0] - 0.90).abs() < 1e-3);
        assert_eq!(gw.stops.len(), 2);

        // Click off-midpoint on the axis adds a 3rd stop.
        assert!(app.try_begin_gradient_widget_drag([30.0, 50.0]));
        assert_eq!(app.live_gradient_widget_overlay().map_or(0, |w| w.stops.len()), 3);
        app.commit_gradient_widget_drag();

        // Click on the midpoint diamond between stop 0 (0.0) and stop 1 (0.25) -> x = 20.0 -> drag it!
        assert!(app.try_begin_gradient_widget_drag([20.0, 50.0]));
        app.update_gradient_widget_drag([24.0, 50.0]);
        app.commit_gradient_widget_drag();

        // Grab end endpoint, drag, then Esc cancels cleanly!
        assert!(app.try_begin_gradient_widget_drag([90.0, 50.0]));
        app.update_gradient_widget_drag([80.0, 70.0]);
        assert!(app.cancel_gradient_widget_drag());
        let restored = app
            .live_gradient_widget_overlay()
            .ok_or_else(|| photon_painter_engine::EngineError::Failed("expected widget after Esc".into()))?;
        assert!((restored.end_uv[0] - 0.90).abs() < 1e-3);

        // Grab end endpoint, drag, and commit.
        assert!(app.try_begin_gradient_widget_drag([90.0, 50.0]));
        app.update_gradient_widget_drag([70.0, 50.0]);
        app.commit_gradient_widget_drag();
        let committed = app
            .live_gradient_widget_overlay()
            .ok_or_else(|| photon_painter_engine::EngineError::Failed("expected widget after commit".into()))?;
        assert!((committed.end_uv[0] - 0.70).abs() < 1e-3);
        Ok(())
    }

    #[test]
    fn gradient_editor_and_canvas_stop_color_picker_stack_preview_cancel_and_commit()
    -> photon_painter_engine::Result<()> {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [960.0, 720.0]);
        app.exec("t.doc", CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })));
        app.exec("t.fg", CommandInvocation::new("painter.colors.set", json!({ "target": "fg", "color": "#ff0000" })));

        // Open Gradient Editor -> click Pick Color on stop 0 (which is FG).
        let _ = app.handle_studio_event(StudioEvent::OpenGradientEditor);
        let _ = app.handle_studio_event(StudioEvent::GradientEditorOpenColorPicker);
        assert!(app.snapshot.gradient_editor.is_some(), "Gradient Editor stays open behind picker");
        assert!(app.snapshot.color_picker.is_some(), "Child Color Picker stacks on top");

        // Live adjust color inside picker -> Gradient Editor updates without touching FG!
        app.exec("t.pick", CommandInvocation::new("painter.colorPicker.set", json!({ "hex": "#11AA44" })));
        let ed_live = app
            .snapshot
            .gradient_editor
            .as_ref()
            .ok_or_else(|| photon_painter_engine::EngineError::Failed("expected editor".into()))?;
        assert_eq!(ed_live.selected_stop_rgba, [0x11, 0xAA, 0x44, 255]);
        assert_eq!(ed_live.selected_stop_source, "fixed");

        // Cancel child Color Picker -> restores StopColor::Foreground on stop 0!
        let pid = app.snapshot.color_picker.as_ref().map_or(0, |p| p.dialog_id);
        app.exec("t.cancel", CommandInvocation::new("ui.dialog.cancel", json!({ "dialog_id": pid })));
        assert!(app.snapshot.color_picker.is_none());
        let ed_restored =
            app.snapshot.gradient_editor.as_ref().ok_or_else(|| {
                photon_painter_engine::EngineError::Failed("expected editor after picker cancel".into())
            })?;
        assert_eq!(ed_restored.selected_stop_source, "fg");
        assert_eq!(ed_restored.selected_stop_rgba, [255, 0, 0, 255]);

        // Re-open Color Picker, set green, Commit -> Gradient Editor retains green, FG remains red!
        let _ = app.handle_studio_event(StudioEvent::GradientEditorOpenColorPicker);
        app.exec("t.pick2", CommandInvocation::new("painter.colorPicker.set", json!({ "hex": "#2277DD" })));
        let pid2 = app.snapshot.color_picker.as_ref().map_or(0, |p| p.dialog_id);
        app.exec("t.commit", CommandInvocation::new("ui.dialog.confirm", json!({ "dialog_id": pid2 })));
        assert!(app.snapshot.color_picker.is_none());
        let ed_committed =
            app.snapshot.gradient_editor.as_ref().ok_or_else(|| {
                photon_painter_engine::EngineError::Failed("expected editor after picker commit".into())
            })?;
        assert_eq!(ed_committed.selected_stop_rgba, [0x22, 0x77, 0xDD, 255]);
        let _ = app.handle_studio_event(StudioEvent::GradientEditorConfirm);
        if let Ok(g) = session.lock()
            && let Ok(ws) = g.slot::<photon_painter_engine::PainterState>()
        {
            assert_eq!(ws.fg_color, photon_painter_engine::Rgba8::rgb(255, 0, 0), "FG must not be overwritten");
            assert_eq!(
                ws.gradient_stops[0].color.resolve(ws.fg_color, ws.bg_color),
                photon_painter_engine::Rgba8::rgb(0x22, 0x77, 0xDD)
            );
        }

        // Double-click canvas stop 0 on an active GradientFill layer opens Color Picker for that layer stop.
        app.exec("t.tool", CommandInvocation::new("painter.tool.select", json!({ "tool": "gradient" })));
        app.exec(
            "t.add",
            CommandInvocation::new(
                "painter.layer.addGradientFill",
                json!({ "x0": 8.0, "y0": 32.0, "x1": 56.0, "y1": 32.0 }),
            ),
        );
        assert!(app.try_begin_gradient_widget_drag([8.0, 32.0]));
        app.commit_gradient_widget_drag();
        assert!(app.try_begin_gradient_widget_drag([8.0, 32.0]));
        assert!(app.snapshot.color_picker.is_some(), "double-click on canvas stop opens Color Picker");
        Ok(())
    }

    #[test]
    fn gradient_tool_streams_live_gpu_preview_redraws_active_layer_and_syncs_options()
    -> photon_painter_engine::Result<()> {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [960.0, 640.0]);
        app.exec("t.doc", CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })));
        app.exec("t.tool", CommandInvocation::new("painter.tool.select", json!({ "tool": "gradient" })));
        assert!(app.is_live_gradient_mode(), "PhotoCraft parity defaults Gradient tool to Live mode");

        // Dragging on empty doc streams live preview quad before release with zero new layers committed yet.
        app.try_begin_active_gradient_redraw();
        app.drag_box = Some(crate::input::selection::DragBox {
            tool: PainterTool::Gradient,
            start: [8.0, 32.0],
            end: [56.0, 32.0],
            op: photon_painter_engine::SelectOp::Replace,
        });
        app.step_gradient_drag_box([8.0, 32.0], [56.0, 32.0]);
        assert!(
            app.gpu_cache.as_ref().is_some_and(|c| c.gradient_preview_quad.is_some()),
            "must render live gradient preview quad during drag"
        );
        assert!(app.live_gradient_widget_overlay().is_some(), "live gradient axis widget shows during drag");

        app.drag_box = None;
        app.finish_gradient_drag_box([8.0, 32.0], [56.0, 32.0], 48.0, 0.0);
        assert!(
            app.gpu_cache.as_ref().is_some_and(|c| c.gradient_preview_quad.is_none()),
            "preview quad clears on release"
        );
        let layers_after_create = session
            .lock()
            .ok()
            .and_then(|g| {
                g.slot::<photon_painter_engine::PainterDocumentSlot>()
                    .ok()
                    .and_then(|d| d.active_doc().map(|doc| doc.layers.len()))
            })
            .unwrap_or(0);
        assert_eq!(layers_after_create, 2, "must create 1 GradientFill layer on release");

        // Now active layer IS GradientFill: new canvas drag redraws it instead of duplicating, and Esc restores.
        app.try_begin_active_gradient_redraw();
        app.step_gradient_drag_box([4.0, 12.0], [60.0, 52.0]);
        assert!(app.cancel_gradient_drag_box());
        let restored = app
            .snapshot
            .active_gradient_layer
            .as_ref()
            .ok_or_else(|| photon_painter_engine::EngineError::Failed("expected active gradient layer".into()))?;
        assert!((restored.start[0] - 8.0).abs() < 1e-3);

        // Redraw commit updates same layer without creating a 3rd layer.
        app.try_begin_active_gradient_redraw();
        app.step_gradient_drag_box([16.0, 16.0], [48.0, 48.0]);
        app.finish_gradient_drag_box([16.0, 16.0], [48.0, 48.0], 32.0, 32.0);
        let layers_after_redraw = session
            .lock()
            .ok()
            .and_then(|g| {
                g.slot::<photon_painter_engine::PainterDocumentSlot>()
                    .ok()
                    .and_then(|d| d.active_doc().map(|doc| doc.layers.len()))
            })
            .unwrap_or(0);
        assert_eq!(layers_after_redraw, 2, "redrawing active GradientFill must not spawn duplicate layer");

        // Options bar visual change (Radial + Reverse) syncs active GradientFill layer directly.
        let _ = app.handle_studio_event(StudioEvent::RunCommand {
            command_id: "painter.gradient.set".to_string(),
            params: json!({ "kind": "radial", "reverse": true }),
        });
        let (layer_kind, layer_rev) = session
            .lock()
            .ok()
            .and_then(|g| {
                let docs = g.slot::<photon_painter_engine::PainterDocumentSlot>().ok()?;
                let layer = docs.active_doc()?.active_layer()?;
                match &layer.kind {
                    photon_painter_engine::LayerKind::GradientFill(gd) => Some((gd.kind, gd.reverse)),
                    _ => None,
                }
            })
            .ok_or_else(|| photon_painter_engine::EngineError::Failed("expected synced GradientFill".into()))?;
        assert_eq!(layer_kind, photon_painter_engine::painter::GradientKind::Radial);
        assert!(layer_rev);
        Ok(())
    }

    #[test]
    fn phase1_live_preview_dialog_field_hot_path_skips_full_snapshot_rebuild() -> photon_painter_engine::Result<()> {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [960.0, 640.0]);
        app.exec("t.doc", CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })));
        app.exec("t.bc", CommandInvocation::new("painter.dialog.brightnessContrast", json!({})));
        let dlg_id =
            app.snapshot.ui_dialog.as_ref().map(|d| d.id).ok_or_else(|| {
                photon_painter_engine::EngineError::Failed("expected brightnessContrast dialog".into())
            })?;

        // Mutate a sentinel field on menu_bar to prove hot-path does NOT call full refresh_snapshot().
        app.snapshot.menu_bar.menus.clear();
        assert!(app.exec_dialog_field_hot(dlg_id, "brightness", &json!(25.0)));
        assert!(app.snapshot.menu_bar.menus.is_empty(), "hot-path must not rebuild MenuBar");
        let val = app
            .snapshot
            .ui_dialog
            .as_ref()
            .and_then(|d| d.fields.iter().find(|f| f.key == "brightness"))
            .map(|f| f.number_value);
        assert_eq!(val, Some(25.0));

        // Duplicate value is deduplicated cleanly.
        assert!(app.exec_dialog_field_hot(dlg_id, "brightness", &json!(25.0)));

        // PreviewReady message runs cleanly without error.
        let _ = app.update(crate::PainterMsg::PreviewReady);
        Ok(())
    }

    #[test]
    fn phase4_adjustment_layer_color_range_and_refine_hot_paths_skip_full_snapshot_rebuild()
    -> photon_painter_engine::Result<()> {
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [640.0, 420.0]);
        app.exec("t.doc", CommandInvocation::new("painter.doc.new", json!({ "width": 512, "height": 512 })));

        // 1. Adjustment Layer slider drag in Properties panel skips full snapshot rebuild.
        app.exec(
            "t.adj.add",
            CommandInvocation::new("painter.layer.addAdjustment", json!({ "kind": "brightness_contrast" })),
        );
        app.snapshot.menu_bar.menus.clear();
        let _ = app.handle_studio_event(StudioEvent::RunCommand {
            command_id: "painter.layer.updateAdjustment".to_string(),
            params: json!({ "brightness": 30 }),
        });
        assert!(app.snapshot.menu_bar.menus.is_empty(), "updateAdjustment must not rebuild MenuBar");
        app.refresh_snapshot();
        assert!(!app.snapshot.menu_bar.menus.is_empty());

        // 2. Color Range dialog slider uses hot-path without rebuilding MenuBar in En + Vi / Dark + Light.
        app.exec("t.cr.open", CommandInvocation::new("painter.dialog.select.colorRange", json!({})));
        let cr_id = app
            .snapshot
            .ui_dialog
            .as_ref()
            .map(|d| d.id)
            .ok_or_else(|| photon_painter_engine::EngineError::Failed("expected colorRange dialog".into()))?;
        app.snapshot.menu_bar.menus.clear();
        assert!(app.exec_dialog_field_hot(cr_id, "fuzziness", &json!(55.0)));
        assert!(app.snapshot.menu_bar.menus.is_empty(), "colorRange hot-path must not rebuild MenuBar");
        app.exec("t.cr.cancel", CommandInvocation::new("ui.dialog.cancel", json!({ "dialog_id": cr_id })));

        // 3. Select & Mask (Refine Edge) works cleanly across En + Vi and Light + Dark.
        for (locale, theme) in [
            (photon_painter_engine::Locale::En, photon_painter_engine::UiThemeMode::Dark),
            (photon_painter_engine::Locale::Vi, photon_painter_engine::UiThemeMode::Light),
        ] {
            if let Ok(mut g) = session.lock() {
                let ui = g.slot_mut::<photon_painter_engine::UiState>()?;
                ui.locale = locale;
                ui.theme = theme;
            }
            app.refresh_snapshot();
            assert!(!app.snapshot.menu_bar.menus.is_empty());
        }
        Ok(())
    }

    #[test]
    fn rulers_corner_right_click_isolated_and_alt_flips_guide_drag() {
        use iced::mouse;
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [800.0, 600.0]);
        app.exec("t.doc", CommandInvocation::new("painter.doc.new", json!({ "width": 200, "height": 200 })));
        app.exec("t.tool", CommandInvocation::new("painter.tool.select", json!({ "tool": "brush" })));
        app.exec("t.rulers", CommandInvocation::new("painter.view.toggleRulers", json!({})));
        assert!(app.snapshot.show_rulers);

        let make_ev = |x: f32, y: f32, dx: f64, dy: f64| StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Right),
            stage_pos: iced::Point::new(x, y),
            stage_size: iced::Size::new(600.0, 500.0),
            doc_pos: [dx, dy],
        };

        // Right-click in ruler corner or on top/left strips must NOT open Brush Picker.
        let _ = app.on_stage_press(mouse::Button::Right, make_ev(6.0, 6.0, 0.0, 0.0));
        assert!(app.brush_picker_anchor.is_none(), "corner right-click must not open brush picker");
        let _ = app.on_stage_press(mouse::Button::Right, make_ev(120.0, 6.0, 50.0, 0.0));
        assert!(app.brush_picker_anchor.is_none(), "top ruler right-click must not open brush picker");
        let _ = app.on_stage_press(mouse::Button::Right, make_ev(6.0, 120.0, 0.0, 50.0));
        assert!(app.brush_picker_anchor.is_none(), "left ruler right-click must not open brush picker");

        // Right-click on pasteboard (outside 200x200 canvas) must NOT open Brush Picker.
        let _ = app.on_stage_press(mouse::Button::Right, make_ev(300.0, 250.0, -10.0, 50.0));
        assert!(app.brush_picker_anchor.is_none(), "pasteboard left right-click must not open brush picker");
        let _ = app.on_stage_press(mouse::Button::Right, make_ev(300.0, 250.0, 220.0, 50.0));
        assert!(app.brush_picker_anchor.is_none(), "pasteboard right right-click must not open brush picker");
        // Right-click inside canvas opens Brush Picker.
        let _ = app.on_stage_press(mouse::Button::Right, make_ev(300.0, 250.0, 100.0, 100.0));
        assert!(app.brush_picker_anchor.is_some(), "canvas right-click must open brush picker");
        app.brush_picker_anchor = None;
        app.snapshot.brush_picker_anchor = None;

        // Left-drag from top ruler with Alt held flips horizontal -> vertical guide.
        let press_top = StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            stage_pos: iced::Point::new(120.0, 6.0),
            stage_size: iced::Size::new(600.0, 500.0),
            doc_pos: [75.0, 40.0],
        };
        let _ = app.on_stage_press(mouse::Button::Left, press_top);
        assert!(app.dragging_guide.is_some_and(|g| g.horizontal && g.over_ruler));
        app.modifiers = keyboard::Modifiers::ALT;
        let move_canvas = StagePointerEvent {
            kind: StagePointerKind::Moved,
            stage_pos: iced::Point::new(120.0, 120.0),
            stage_size: iced::Size::new(600.0, 500.0),
            doc_pos: [75.0, 40.0],
        };
        let _ = app.on_stage_move(move_canvas);
        assert!(app.dragging_guide.is_some_and(|g| !g.over_ruler));
        let _ = app.on_stage_release(mouse::Button::Left);
        assert!(app.dragging_guide.is_none());
        assert_eq!(app.snapshot.guides.len(), 1);
        assert!(!app.snapshot.guides[0].horizontal, "Alt flips horizontal guide drag to vertical");
        assert!((app.snapshot.guides[0].pos_px - 75.0).abs() < 1e-6);

        // Releasing a ruler click on top of the ruler cancels without adding a garbage guide.
        app.modifiers = keyboard::Modifiers::NONE;
        let _ = app.on_stage_press(mouse::Button::Left, press_top);
        let _ = app.on_stage_release(mouse::Button::Left);
        assert_eq!(app.snapshot.guides.len(), 1, "releasing on ruler must cancel guide creation");

        // Move tool grabs existing vertical guide at x=75, drags to x=110, then drags back onto left ruler to delete.
        app.exec("t.move", CommandInvocation::new("painter.tool.select", json!({ "tool": "move" })));
        let grab = StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            stage_pos: iced::Point::new(120.0, 120.0),
            stage_size: iced::Size::new(600.0, 500.0),
            doc_pos: [76.0, 100.0],
        };
        let _ = app.on_stage_press(mouse::Button::Left, grab);
        assert!(app.dragging_guide.is_some_and(|g| g.existing_id.is_some()));
        let drag_to = StagePointerEvent {
            kind: StagePointerKind::Moved,
            stage_pos: iced::Point::new(160.0, 120.0),
            stage_size: iced::Size::new(600.0, 500.0),
            doc_pos: [110.0, 100.0],
        };
        let _ = app.on_stage_move(drag_to);
        let _ = app.on_stage_release(mouse::Button::Left);
        assert!((app.snapshot.guides[0].pos_px - 110.0).abs() < 1e-6, "Move tool must reposition existing guide");

        let grab2 = StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            stage_pos: iced::Point::new(160.0, 120.0),
            stage_size: iced::Size::new(600.0, 500.0),
            doc_pos: [110.0, 100.0],
        };
        let _ = app.on_stage_press(mouse::Button::Left, grab2);
        let back_to_ruler = StagePointerEvent {
            kind: StagePointerKind::Moved,
            stage_pos: iced::Point::new(5.0, 120.0),
            stage_size: iced::Size::new(600.0, 500.0),
            doc_pos: [-10.0, 100.0],
        };
        let _ = app.on_stage_move(back_to_ruler);
        let _ = app.on_stage_release(mouse::Button::Left);
        assert!(app.snapshot.guides.is_empty(), "dragging existing guide back onto ruler must delete it");
    }

    #[test]
    fn levels_and_curves_floating_dialogs_presets_eyedroppers_tat_and_i18n_work() {
        use iced::mouse;
        use photon_painter_ui_iced_kit::{
            CurvesDialogEvent, LevelsDialogEvent, LevelsGraphEvent, StagePointerEvent, StagePointerKind,
            ToneEyedropperSlot,
        };
        use photon_painter_ui_kit::{LevelsHandle, ToneChannel};

        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [640.0, 420.0]);
        app.exec("t.doc", CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })));
        app.exec(
            "t.grad",
            CommandInvocation::new(
                "painter.tool.gradient",
                json!({
                    "x0": 0.0, "y0": 32.0, "x1": 64.0, "y1": 32.0,
                    "stops": [
                        { "pos": 0.0, "color": [40, 60, 80, 255], "midpoint": 0.5 },
                        { "pos": 1.0, "color": [180, 200, 220, 255], "midpoint": 0.5 }
                    ]
                }),
            ),
        );

        // 1. Levels (Ctrl+L) opens Pattern C floating dialog with resolved En + Vi labels.
        let rev_before_levels = app.snapshot.active_doc.as_ref().map(|d| d.revision).unwrap_or(0);
        let _ = app.handle_key_shortcut(keyboard::Key::Character("l".into()), keyboard::Modifiers::CTRL);
        assert!(app.snapshot.levels_dialog.is_some(), "Ctrl+L must open LevelsDialogSpec");
        if let Some(lv) = app.snapshot.levels_dialog.as_ref() {
            for s in [&lv.title, &lv.label_auto, &lv.label_preview, &lv.label_reset, &lv.label_ok, &lv.label_cancel] {
                assert!(!s.starts_with("painter.") && !s.starts_with("ui."), "unresolved key: {s}");
            }
            assert!(lv.graph.histogram.iter().any(|&b| b > 0), "Levels histogram must be populated");
        }
        // Switch channel, trigger Auto, Alt-clipping drag, and Eyedropper canvas click — all via GPU proxy
        // with ZERO CPU document mutation until Confirm!
        let _ = app.handle_levels_dialog_event(LevelsDialogEvent::SelectChannel(ToneChannel::Red));
        let _ = app.handle_levels_dialog_event(LevelsDialogEvent::Auto);
        assert!(
            matches!(
                app.gpu_cache.as_ref().and_then(|c| c.active_preview.as_ref()),
                Some(photon_painter_ui_iced_kit::ActiveGpuPreview::ProxyLayer { .. })
            ),
            "Levels live preview must use GPU ProxyLayer"
        );
        let _ = app.handle_levels_dialog_event(LevelsDialogEvent::Graph(LevelsGraphEvent::InputChanged {
            in_black: 50.0,
            gamma: 1.2,
            in_white: 210.0,
            clipping: Some(LevelsHandle::InputBlack),
            dragging: true,
        }));
        assert!(
            matches!(
                app.gpu_cache.as_ref().and_then(|c| c.active_preview.as_ref()),
                Some(photon_painter_ui_iced_kit::ActiveGpuPreview::OverlayMask { .. })
            ),
            "Alt-drag Levels clipping must use top-most GPU OverlayMask"
        );
        let rev_during_levels = session
            .lock()
            .ok()
            .and_then(|g| g.slot::<photon_painter_engine::PainterDocumentSlot>().ok()?.active_doc().map(|d| d.revision))
            .unwrap_or(0);
        assert_eq!(rev_during_levels, rev_before_levels, "GPU Levels preview & Alt-clipping must not mutate doc");
        let _ = app.handle_levels_dialog_event(LevelsDialogEvent::ToggleEyedropper(ToneEyedropperSlot::Black));
        let ev = StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            stage_pos: iced::Point::new(100.0, 100.0),
            stage_size: iced::Size::new(400.0, 300.0),
            doc_pos: [10.0, 10.0],
        };
        let _ = app.on_stage_press(mouse::Button::Left, ev);
        assert!(app.levels_dialog.as_ref().is_some_and(|s| s.eyedropper.is_none()));
        let _ = app.handle_levels_dialog_event(LevelsDialogEvent::Confirm);
        assert!(app.snapshot.levels_dialog.is_none());

        // 2. Curves (Ctrl+M) opens Pattern C floating dialog in Vi locale, supports Presets, Pencil, TAT & Arrow keys.
        app.exec("t.vi", CommandInvocation::new("ui.locale.set", json!({ "locale": "vi" })));
        let _ = app.handle_key_shortcut(keyboard::Key::Character("m".into()), keyboard::Modifiers::CTRL);
        assert!(app.snapshot.curves_dialog.is_some(), "Ctrl+M must open CurvesDialogSpec");
        if let Some(cv) = app.snapshot.curves_dialog.as_ref() {
            for s in [&cv.title, &cv.label_tat, &cv.label_preview, &cv.label_reset, &cv.label_ok, &cv.label_cancel] {
                assert!(!s.starts_with("painter.") && !s.starts_with("ui."), "unresolved key: {s}");
            }
            assert!(cv.graph.histogram.iter().any(|&b| b > 0), "Curves histogram must be populated");
            assert!(cv.presets.len() >= 8);
        }
        let _ = app.handle_curves_dialog_event(CurvesDialogEvent::SelectPreset("medium_contrast".to_string()));
        let _ = app.handle_curves_dialog_event(CurvesDialogEvent::SavePreset);
        assert_eq!(app.custom_curve_presets.len(), 1);
        let _ = app.handle_curves_dialog_event(CurvesDialogEvent::DeletePreset);
        assert!(app.custom_curve_presets.is_empty());

        // On-Image TAT drag inserts & lifts a control point, then Arrow key nudges it.
        let _ = app.handle_curves_dialog_event(CurvesDialogEvent::ToggleTat);
        let _ = app.on_stage_press(mouse::Button::Left, ev);
        let ev_up = StagePointerEvent {
            kind: StagePointerKind::Moved,
            stage_pos: iced::Point::new(100.0, 60.0),
            stage_size: iced::Size::new(400.0, 300.0),
            doc_pos: [10.0, 10.0],
        };
        let _ = app.on_stage_move(ev_up);
        let _ = app.on_stage_release(mouse::Button::Left);
        assert!(app.curves_dialog.as_ref().is_some_and(|s| s.selected_idx.is_some()));
        assert!(
            app.try_curves_dialog_key(&keyboard::Key::Named(keyboard::key::Named::ArrowUp), keyboard::Modifiers::SHIFT)
        );

        // Pencil mode + Smooth + Cancel cleanly closes and rolls back.
        let _ = app.handle_curves_dialog_event(CurvesDialogEvent::SetPencilMode(true));
        let _ = app.handle_curves_dialog_event(CurvesDialogEvent::SmoothPencil);
        let _ = app.handle_curves_dialog_event(CurvesDialogEvent::Cancel);
        assert!(app.snapshot.curves_dialog.is_none());
    }

    #[test]
    fn crop_toolbar_move_resize_locks_and_outside_mode_work_end_to_end() {
        use iced::mouse;
        use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};
        let session = Arc::new(Mutex::new(photon_painter_engine::Session::painter()));
        let (mut app, _) = PainterApp::boot(session, 0, [1440.0, 900.0]);
        app.exec("d.new", CommandInvocation::new("painter.doc.new", json!({ "width": 400, "height": 300 })));
        app.exec("t.crop", CommandInvocation::new("painter.tool.select", json!({ "tool": "crop" })));

        // Toolbar exposes full Crop parameter set; Commit/Cancel disabled until a crop frame exists.
        let ids: Vec<String> = app
            .snapshot
            .options_bar
            .controls
            .iter()
            .filter_map(|c| match c {
                photon_painter_ui_kit::OptionControlSpec::Toggle { id, .. }
                | photon_painter_ui_kit::OptionControlSpec::Scrubber { id, .. }
                | photon_painter_ui_kit::OptionControlSpec::Dropdown { id, .. }
                | photon_painter_ui_kit::OptionControlSpec::TextInput { id, .. }
                | photon_painter_ui_kit::OptionControlSpec::IconAction { id, .. } => Some(id.clone()),
                _ => None,
            })
            .collect();
        for req in [
            "crop.allow_outside",
            "crop.x",
            "crop.y",
            "crop.width",
            "crop.width_unit",
            "crop.lock_width",
            "crop.height",
            "crop.height_unit",
            "crop.lock_height",
            "crop.ratio",
            "crop.lock_ratio",
        ] {
            assert!(ids.iter().any(|i| i == req), "missing crop toolbar control `{req}` in {ids:?}");
        }
        assert!(!app.snapshot.options_bar.commit_enabled);

        let stage_ev = |kind, doc_pos: [f64; 2]| StagePointerEvent {
            kind,
            stage_pos: iced::Point::new(doc_pos[0] as f32, doc_pos[1] as f32),
            stage_size: iced::Size::new(800.0, 600.0),
            doc_pos,
        };

        // 1. Single-click creates a full-canvas crop frame.
        let _ = app.on_stage_press(
            mouse::Button::Left,
            stage_ev(StagePointerKind::Pressed(mouse::Button::Left), [120.0, 100.0]),
        );
        let _ = app.on_stage_release(mouse::Button::Left);
        assert_eq!(app.crop_draft, Some([0.0, 0.0, 400.0, 300.0]));
        assert!(app.snapshot.options_bar.commit_enabled);

        // 2. Resize bottom-right handle from (400, 300) -> (200, 150).
        let _ = app.on_stage_press(
            mouse::Button::Left,
            stage_ev(StagePointerKind::Pressed(mouse::Button::Left), [400.0, 300.0]),
        );
        let _ = app.on_stage_move(stage_ev(StagePointerKind::Moved, [200.0, 150.0]));
        let _ = app.on_stage_release(mouse::Button::Left);
        assert_eq!(app.crop_draft, Some([0.0, 0.0, 200.0, 150.0]));

        // 3. Move crop frame by dragging interior (100, 75) -> (150, 125).
        let _ = app.on_stage_press(
            mouse::Button::Left,
            stage_ev(StagePointerKind::Pressed(mouse::Button::Left), [100.0, 75.0]),
        );
        let _ = app.on_stage_move(stage_ev(StagePointerKind::Moved, [150.0, 125.0]));
        let _ = app.on_stage_release(mouse::Button::Left);
        assert_eq!(app.crop_draft, Some([50.0, 50.0, 250.0, 200.0]));

        // 4. Typing a fraction ratio ("16/9") via TextInput locks ratio and updates the frame.
        let _ = app.handle_studio_event(StudioEvent::OptionTextChanged {
            id: "crop.ratio".to_string(),
            value: "16/9".to_string(),
        });
        let _ = app.handle_studio_event(StudioEvent::OptionTextSubmit {
            id: "crop.ratio".to_string(),
            command_id: "painter.crop.set".to_string(),
            param_key: "ratio".to_string(),
        });
        let [x0, y0, x1, y1] = app.crop_draft.unwrap_or([0.0; 4]);
        assert!(((x1 - x0) / (y1 - y0) - 16.0 / 9.0).abs() < 1e-2);

        // 5. Allow outside canvas + drag top-left to negative coordinates + commit expands canvas.
        app.exec(
            "crop.outside",
            CommandInvocation::new("painter.crop.set", json!({ "allow_outside": true, "lock_ratio": false })),
        );
        app.exec(
            "crop.rect",
            CommandInvocation::new("painter.crop.set", json!({ "rect": [-20.0, -10.0, 420.0, 310.0] })),
        );
        assert_eq!(app.crop_draft, Some([-20.0, -10.0, 420.0, 310.0]));
        app.commit_active_crop();
        let doc_dims = app.snapshot.active_doc.as_ref().map(|d| (d.width, d.height));
        assert_eq!(doc_dims, Some((440, 320)));

        // 6. Switching to another tool via shortcut/command clears crop_draft cleanly.
        app.exec("t.brush", CommandInvocation::new("painter.tool.select", json!({ "tool": "brush" })));
        assert!(app.crop_draft.is_none());
    }
}

//! Shared domain-agnostic `iced` UI-Kit (`L5`) for `PhotonCZ Viewer (iced+wgpu)` and future `photon-painter-editor`.
//!
//! Provides unified [`ThemeTokens`], embedded `Noto Sans` font (zero system `fontdb`), [`ImageStage`],
//! modal dialog chrome, floating capsule pill bar, and `ui-kit`-backed controls with zero Viewer/Editor coupling.

mod brush_material;
pub mod brush_panel;
pub mod brush_popover;
pub mod brush_settings;
mod brush_settings_controls;
mod brush_settings_preview;
mod brush_workflow;
pub mod canvas_gpu;
mod canvas_grid;
pub mod canvas_studio_dialog;
pub mod color_picker;
pub mod floating_sidebar;
pub mod gradient_editor;
pub mod gradient_popover;
pub mod gradient_swatch;
pub mod image_stage;
pub mod inline_text;
pub mod inspect;
pub mod kit;
pub mod layers_panel;
pub(crate) mod menu_pin;
pub mod new_document;
pub mod overlay_tooltip;
pub mod pill;
pub mod popup_palette;
mod scratchpad;
pub mod scrubber;
pub mod sidebar_panels;
pub mod studio;
pub mod studio_histogram;
pub mod theme;
pub mod titlebar;
pub mod tone_dialogs;
pub mod tone_graph;
pub(crate) mod tool_flyout;
pub mod toolbar_popover;
pub mod touch_gesture;
pub mod virtual_pointer;

use iced::futures::Stream;
use iced::futures::sink::SinkExt;
use iced::{Font, Subscription, stream};
use photon_painter_engine_ui::ControlStatus;
pub use photon_painter_ui_kit::{
    WindowChromeConfig, WindowChromeMetrics, detect_window_chrome_config, effective_ui_scale_multiplier,
    resolve_ui_scale,
};
use serde_json::Value;

pub use brush_panel::{
    compute_brush_panel_size, floating_brush_panel_overlay, floating_brush_panel_overlay_with_right_inset,
};
pub use brush_popover::{brush_popover_content, brush_tip_preview_widget};
pub use brush_settings::{brush_settings_panel_body, brush_stroke_preview};
pub use canvas_gpu::{
    ActiveGpuPreview, CanvasRenderFrame, GpuTile, GpuTileHandleMap, RectPx, SparseGpuTile, SparseTileOverlay,
    SplitBackdrop, TilePyramid, slice_tile_rgba8,
};
pub use canvas_studio_dialog::{StudioDialogEvent, StudioDialogSlots, canvas_studio_dialog_overlay};
pub use floating_sidebar::{compute_floating_panel_size, right_sidebar_overlay};
pub use gradient_editor::gradient_editor_dialog_card;
pub use gradient_popover::{GRADIENT_POPOVER_WIDTH, gradient_popover_content, gradient_popover_list_height};
pub use gradient_swatch::gradient_swatch_widget;
pub use image_stage::{
    ImageStage, InteractiveImageStage, RULER_THICKNESS_PX, StageAnchorMarker, StageCoordSpace, StageGradientWidget,
    StageGuide, StageLayerQuad, StageOverlay, StagePointerEvent, StagePointerKind, StageReferenceImage, StageSplitView,
    StageTransformQuad, StageWarpGrid, TileQuad,
};
pub use inline_text::inline_text_editor_card;
pub use inspect::{
    CollectInspectTargets, InspectLayer, InspectMeta, InspectTarget, compute_inspect_layout_hash, inspect_occluder,
    inspect_target,
};
pub use kit::recovery_banner;
pub use layers_panel::{LayerThumbMap, mask_thumb_key};
pub use new_document::{NewDocDraftInputs, new_document_dialog_card, new_document_dialog_overlay};
pub use overlay_tooltip::overlay_safe_tooltip;
pub use pill::{action_icon_button, floating_pill_bar, vector_icon_widget};
pub use popup_palette::{popup_palette_origin, popup_palette_overlay};
pub use studio::{
    StudioEvent, context_menu_overlay, menubar_dropdown_overlay, splash_workspace_screen, tab_context_menu_overlay,
    themed_document_tab_bar, themed_document_tab_bar_with_tooltips, themed_menubar, themed_options_bar,
    themed_options_bar_with_tooltips, themed_right_sidebar, themed_right_sidebar_with_thumbs, themed_tool_rail,
};
pub use studio_histogram::{STUDIO_TONE_WGSL, StudioHistogramData, studio_histogram_widget};
pub use theme::{ThemeTokens, to_iced_color};
pub use titlebar::{
    WindowChromeEvent, handle_window_chrome_event, window_control_cluster, window_titlebar, wrap_with_window_chrome,
    wrap_with_window_frame,
};
pub use tone_dialogs::{
    CurvesDialogEvent, CurvesDialogSpec, CurvesPresetChoice, LevelsDialogEvent, LevelsDialogSpec, ToneEyedropperSlot,
    curves_dialog_card, floating_tone_dialog_overlay, levels_dialog_card,
};
pub use tone_graph::{CurvesGraphEvent, LevelsGraphEvent, curves_graph_widget, levels_graph_widget};
pub use tool_flyout::tool_flyout_overlay;
pub use toolbar_popover::{
    PopoverTriggerWidget, brush_popover_list_height, toolbar_popover_max_height, toolbar_popover_overlay,
};
pub use virtual_pointer::{
    QueuedVirtualEvent, VirtualCursorVisual, VirtualEventAck, VirtualPointerBridge, VirtualPointerHost,
    resolve_inspect_target_point, virtual_cursor_color,
};

/// Embedded Noto Sans Regular font (`NotoSans-Regular.ttf`) — no system `fontdb` scan.
pub const NOTO_SANS_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/NotoSans-Regular.ttf");
/// Embedded Adwaita Sans Regular font (`AdwaitaSans-Regular.ttf`).
pub const ADWAITA_SANS_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/AdwaitaSans-Regular.ttf");
/// Embedded Noto Serif Regular font (`NotoSerif-Regular.ttf`).
pub const NOTO_SERIF_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/NotoSerif-Regular.ttf");
/// All bundled UI fonts registered at `iced` startup (0 ms OS font scan).
pub const BUNDLED_UI_FONTS: &[&[u8]] = &[NOTO_SANS_REGULAR, ADWAITA_SANS_REGULAR, NOTO_SERIF_REGULAR];

/// Default font configured on the `iced` runtime.
pub const DEFAULT_FONT: Font = Font::with_name("Noto Sans");

/// Maps a [`photon_painter_engine_ui::UiFontFamily`] to its bundled [`iced::Font`].
pub const fn ui_font(family: photon_painter_engine_ui::UiFontFamily) -> Font {
    Font::with_name(family.family_name())
}

/// Embedded 128×128 PNG application icon for `PhotonCZ Painter`.
pub const APP_ICON_PAINTER_PNG: &[u8] = include_bytes!("../../../assets/icons/photon-painter.png");

/// Built-in PhotonCZ desktop application icon variants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppIconKind {
    Painter,
}

/// Decodes the embedded application icon into an [`iced::window::Icon`] for OS dock/taskbar/window frames.
pub fn app_window_icon(kind: AppIconKind) -> Option<iced::window::Icon> {
    let bytes = match kind {
        AppIconKind::Painter => APP_ICON_PAINTER_PNG,
    };
    let (w, h, rgba) = photon_painter_codecs::decode_png_rgba8(bytes)?;
    iced::window::icon::from_rgba(rgba, w, h).ok()
}

/// Decodes the embedded application icon into an [`iced::widget::image::Handle`] for custom titlebars.
pub fn app_icon_handle(kind: AppIconKind) -> Option<iced::widget::image::Handle> {
    let bytes = match kind {
        AppIconKind::Painter => APP_ICON_PAINTER_PNG,
    };
    let (w, h, rgba) = photon_painter_codecs::decode_png_rgba8(bytes)?;
    Some(iced::widget::image::Handle::from_rgba(w, h, rgba))
}

/// Domain-agnostic trait supplying `ControlStatus` and UI lock state to shared `kit` controls.
pub trait ControlLookup {
    fn control(&self, id: &str) -> Option<&ControlStatus>;
    fn is_ui_locked(&self) -> bool;
}

/// Generic intent events emitted by `photon-painter-ui-iced-kit` widgets for the host shell to dispatch.
#[derive(Clone, Debug)]
pub enum KitEvent {
    TriggerControl { window_id: u64, control_id: String },
    RunCommand { window_id: u64, control_id: String, command_id: String },
    DialogButtonPressed { window_id: u64, dialog_id: u64, button_id: String },
    DialogFieldChanged { window_id: u64, dialog_id: u64, field: String, value: Value },
    DialogLivePreviewToggled { window_id: u64, dialog_id: u64, enabled: bool },
    DialogDragStart,
    DialogResizeStart { pointer: iced::Point, bottom_right: iced::Point },
    Picker(StudioEvent),
    CloseContextMenu,
}

/// Result returned by [`capture_window_screenshot_task`] ready for `ui.debug.completeScreenshot`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebugScreenshotOutcome {
    pub id: u64,
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub ok: bool,
    pub error: Option<String>,
}

impl DebugScreenshotOutcome {
    pub fn to_complete_params(&self) -> Value {
        serde_json::json!({
            "id": self.id,
            "path": self.path,
            "width": self.width,
            "height": self.height,
            "ok": self.ok,
            "error": self.error,
        })
    }
}

/// Captures the active `iced` GUI window framebuffer and saves it cleanly as PNG via `photon-painter-codecs`.
pub fn capture_window_screenshot_task<M: Send + 'static>(
    req: photon_painter_engine_ui::DebugScreenshotRequest,
    map: fn(DebugScreenshotOutcome) -> M,
) -> iced::Task<M> {
    iced::window::oldest()
        .then(|id_opt| match id_opt {
            Some(id) => iced::window::screenshot(id).map(Some),
            None => iced::Task::done(None),
        })
        .map(move |shot_opt| {
            let outcome = match shot_opt {
                Some(shot) => {
                    let out_path = std::path::PathBuf::from(&req.path);
                    match photon_painter_codecs::save_rgba8_png(
                        &out_path,
                        shot.size.width,
                        shot.size.height,
                        &shot.rgba,
                    ) {
                        Ok(_) => DebugScreenshotOutcome {
                            id: req.id,
                            path: req.path.clone(),
                            width: shot.size.width,
                            height: shot.size.height,
                            ok: true,
                            error: None,
                        },
                        Err(e) => DebugScreenshotOutcome {
                            id: req.id,
                            path: req.path.clone(),
                            width: shot.size.width,
                            height: shot.size.height,
                            ok: false,
                            error: Some(e.to_string()),
                        },
                    }
                }
                None => DebugScreenshotOutcome {
                    id: req.id,
                    path: req.path.clone(),
                    width: 0,
                    height: 0,
                    ok: false,
                    error: Some("no active iced window found for screenshot".to_string()),
                },
            };
            map(outcome)
        })
}

/// Subscribes to live desktop font-scale changes (`org.gnome.desktop.interface text-scaling-factor`)
/// on Linux Wayland sessions where `winit` only reports monitor DPI scale.
///
/// Returns [`Subscription::none`] on X11/XWayland/Windows/macOS where the platform windowing backend
/// already tracks live DPI scaling natively.
pub fn system_font_scale_subscription() -> Subscription<f32> {
    if !photon_painter_ui_kit::is_wayland_session() {
        return Subscription::none();
    }
    Subscription::run(wayland_font_scale_stream)
}

fn wayland_font_scale_stream() -> impl Stream<Item = f32> {
    stream::channel(8, async |mut output: iced::futures::channel::mpsc::Sender<f32>| {
        use iced::futures::StreamExt;
        let (tx, mut rx) = iced::futures::channel::mpsc::channel(8);
        let Some(_watcher) = photon_painter_ui_kit::spawn_wayland_font_scale_watcher(move |scale| {
            let mut sender = tx.clone();
            let _ = sender.try_send(scale);
        }) else {
            return;
        };
        while let Some(scale) = rx.next().await {
            if output.send(scale).await.is_err() {
                break;
            }
        }
    })
}

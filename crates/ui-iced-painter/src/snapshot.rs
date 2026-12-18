//! Lightweight snapshot projecting engine `Session` state into pure `ui-kit` studio specs.

use std::sync::Arc;

use iced::Point;
use iced::widget::image::Handle;
use photon_painter_engine::painter::RetouchState;
use photon_painter_engine::{
    CoreSession, DesignTokens, IconId, LassoMode, LayerKind, MarqueeMode, PainterDocument, PainterDocumentSlot,
    PainterState, PainterTool, PixelRect, Rgba8, SelectedPathNode, SymmetryMode, TransformMode, TransformParams,
    UiState, UiThemeMode, symmetry_axis_segments_uv,
};
use photon_painter_ui_iced_kit::StageGuide;
use photon_painter_ui_kit::ColorPickerSpec;
use photon_painter_ui_kit::transform_overlay::WarpOverlaySpec;
use photon_painter_ui_kit::{
    BrushCursorSpec, BrushPopoverSpec, BrushesPanelSpec, DialogViewModel, DocumentTabBarSpec, DocumentTabSpec,
    InlineTextOverlaySpec, LayerContextLabels, MenuBarModel, MenuNode, NewDocumentDialogSpec, OptionControlSpec,
    OptionsBarSpec, RightSidebarSpec, SplashSpec, TabContextLabels, ToolRailSpec, TransformOverlaySpec,
    build_layer_row_context_menu, build_tab_context_menu,
};

use crate::menus::{MenuEnableFlags, build_painter_menu_bar};
use crate::options_snapshot::build_options_bar;
use crate::sidebar_snapshot::{build_right_sidebar, build_tool_rail};
use crate::splash_snapshot::{build_new_doc_dialog_spec, build_splash_spec};

/// Secondary independent viewport camera for Multi-View / Split View.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SplitViewSnapshot {
    pub enabled: bool,
    pub horizontal: bool,
    pub zoom: Option<f32>,
    pub pan: [f32; 2],
    pub rotation_deg: f32,
}

/// Metadata projected for the active painting canvas without cloning layer pixels.
#[derive(Clone, Debug)]
pub struct ActiveDocSummary {
    pub id: u64,
    pub title: String,
    pub file_path: Option<String>,
    pub width: u32,
    pub height: u32,
    pub dpi: u16,
    pub layer_count: usize,
    pub move_layer_count: usize,
    pub move_transformable: bool,
    pub active_layer_name: String,
    pub revision: u64,
    pub zoom_override: Option<f32>,
    pub pan: [f32; 2],
    pub view_rotation_deg: f32,
    pub view_rotation_rad: f32,
    pub view_mirror_h: bool,
    pub dirty: bool,
    pub has_selection: bool,
    pub editing_mask: bool,
    pub has_vector_layer: bool,
    pub has_blend_layer: bool,
    pub has_live_shape: bool,
    pub can_boolean_vector: bool,
    pub can_break_apart_vector: bool,
    pub can_rasterize: bool,
    pub symmetry_mode: SymmetryMode,
    pub symmetry_locked: bool,
    pub symmetry_visible: bool,
    /// Active Text layer's id and color, so Type options can open the picker on it.
    pub active_text: Option<ActiveTextSummary>,
    /// Active Vector layer's id and fill/stroke colors, so vector toolbars can live-recolor it.
    pub active_vector: Option<ActiveVectorSummary>,
}

/// Projected Vector layer fill/stroke color targets for Shape/Pen/PathSelect toolbars.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActiveVectorSummary {
    pub layer_id: u64,
    pub fill_color: Option<Rgba8>,
    pub stroke_color: Option<Rgba8>,
    pub stroke_width: Option<f32>,
    pub has_fill_gradient: bool,
    pub has_stroke_gradient: bool,
}

/// Projected Text layer color target for the Type options toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveTextSummary {
    pub layer_id: u64,
    pub color: Rgba8,
}

/// Projected vector anchor & Bézier control handles for `PathSelect` stage overlay.
#[derive(Clone, Copy, Debug)]
pub struct VectorOverlayKnot {
    pub anchor: [f64; 2],
    pub in_ctrl: [f64; 2],
    pub out_ctrl: [f64; 2],
    pub selected: bool,
    pub smooth: bool,
}

/// Projected Free Transform overlay geometry & parameters for canvas interaction.
#[derive(Clone, Copy, Debug)]
pub struct TransformOverlaySnapshot {
    pub src_bounds: [f64; 4],
    pub corners_doc: [[f64; 2]; 4],
    pub handles_doc: [[f64; 2]; 8],
    pub rotate_doc: [f64; 2],
    pub pivot_doc: [f64; 2],
    pub params: TransformParams,
    pub overlay_uv: TransformOverlaySpec,
    pub warp_points_doc: Option<[[f64; 2]; 16]>,
}

/// Lightweight view of the live picker preview shown on the canvas (`L6`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ColorPickerPreviewSpec {
    pub key: u64,
    pub damage: [i32; 4],
}

/// View-model for the startup crash-recovery `.pcz` banner (`L6`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryBannerSpec {
    pub count: usize,
    pub message: String,
    pub recover_label: String,
    pub discard_label: String,
}

impl RecoveryBannerSpec {
    /// Builds a localized banner spec when `count > 0`, or `None` when no snapshots exist.
    pub fn for_count(count: usize, tr: &dyn Fn(&str) -> String) -> Option<Self> {
        if count == 0 {
            return None;
        }
        Some(Self {
            count,
            message: tr("painter.autosave.banner").replace("{count}", &count.to_string()),
            recover_label: tr("painter.autosave.recover"),
            discard_label: tr("painter.autosave.discard"),
        })
    }
}

/// Complete view-model rendered each frame by `PainterApp`.
#[derive(Clone, Debug)]
pub struct PainterSnapshot {
    pub theme: UiThemeMode,
    pub appearance: photon_painter_engine::UiAppearance,
    pub splash_open: bool,
    pub geometry: photon_painter_engine::painter::raster_geometry::Geometry,
    pub active_tool: PainterTool,
    pub brush_eraser_mode: bool,
    pub selection_op: photon_painter_engine::SelectOp,
    pub marquee_style: photon_painter_engine::MarqueeStyle,
    pub marquee_ratio: [f64; 2],
    pub marquee_size: [f64; 2],
    pub wand_mode: photon_painter_engine::WandToolMode,
    pub object_finder: bool,
    pub object_lasso: bool,
    pub object_show_all: bool,
    pub selection_tint: Option<Arc<photon_painter_ui_iced_kit::image_stage::SparseMaskOverlay>>,
    pub object_tint: Option<Arc<photon_painter_ui_iced_kit::image_stage::SparseMaskOverlay>>,
    pub show_selection_edges: bool,
    pub marquee_mode: MarqueeMode,
    pub lasso_mode: LassoMode,
    pub window_title: String,
    pub active_doc: Option<ActiveDocSummary>,
    pub pen_knots: Vec<photon_painter_engine::painter::shapes::VectorKnot>,
    pub pen_rubber_band: bool,
    pub path_edit_mode: photon_painter_engine::painter::PathEditSubMode,
    pub shape_kind: photon_painter_engine::painter::ShapeKind,
    pub shape_corner_radius: f32,
    pub shape_corner_radii: [f32; 4],
    pub shape_corners_linked: bool,
    pub shape_sides: u32,
    pub shape_star_inner_ratio: f32,
    /// Document-space endpoints of open subpaths on the active vector layer (Pen resume hit-test).
    pub pen_resume_endpoints: Vec<[f64; 2]>,
    pub selected_path_node: Option<SelectedPathNode>,
    pub vector_knots: Vec<VectorOverlayKnot>,
    pub vector_wire_segments: Vec<([f64; 2], [f64; 2])>,
    pub hovered_vector_segments: Vec<([f64; 2], [f64; 2])>,
    pub menu_bar: MenuBarModel,
    pub doc_tabs: DocumentTabBarSpec,
    pub fit_label: String,
    pub mirrored_label: String,
    pub layers_unit_label: String,
    pub layer_unit_singular_label: String,
    pub zoom_prefix_label: String,
    pub tab_context_labels: TabContextLabels,
    pub tab_context_menu: Option<(u64, Point)>,
    pub tab_context_items: Vec<MenuNode>,
    pub layer_context_labels: LayerContextLabels,
    pub layer_context_menu: Option<(u64, Point)>,
    pub layer_context_items: Vec<MenuNode>,
    pub all_layer_rows: Vec<photon_painter_ui_kit::LayerRowSpec>,
    pub brush_picker_anchor: Option<Point>,
    pub popup_palette_open: bool,
    pub popup_palette: photon_painter_ui_kit::PopupPaletteSpec,
    pub brushes_spec: BrushesPanelSpec,
    pub brush_popover_spec: BrushPopoverSpec,
    /// Pure view-model for the Gradient Preset Popover (`L4` data only).
    pub gradient_popover_spec: photon_painter_ui_kit::GradientPopoverSpec,
    /// L6-only toolbar popover state mirrored for the shared `ui-iced-kit` overlay renderer.
    pub active_toolbar_popover: Option<(String, Point, f32)>,
    pub splash: SplashSpec,
    pub new_doc_dialog: Option<NewDocumentDialogSpec>,
    pub ui_dialog: Option<DialogViewModel>,
    pub color_picker: Option<ColorPickerSpec>,
    pub gradient_editor: Option<photon_painter_ui_kit::GradientEditorSpec>,
    pub levels_dialog: Option<photon_painter_ui_iced_kit::LevelsDialogSpec>,
    pub curves_dialog: Option<photon_painter_ui_iced_kit::CurvesDialogSpec>,
    pub active_gradient_layer: Option<crate::gradient_canvas_drag::ActiveGradientLayerSummary>,
    pub color_picker_preview: Option<ColorPickerPreviewSpec>,
    pub dialog_pos: Option<[f32; 2]>,
    pub dialog_size: Option<[f32; 2]>,
    pub(crate) refine_controls: Option<crate::input::refine::RefineControls>,
    pub(crate) refine_image: Option<RefineImage>,
    pub color_range_active: bool,
    pub color_range_overlay: Option<Handle>,
    pub color_range_thumbnail: Option<Handle>,
    pub magnetic_width: f32,
    pub magnetic_frequency: u8,
    pub system_dialog_open: bool,
    pub options_bar: OptionsBarSpec,
    pub tool_rail: ToolRailSpec,
    pub right_sidebar: RightSidebarSpec,
    pub brushes_panel: BrushesPanelSpec,
    pub brush_panel_section: photon_painter_ui_kit::BrushSettingsSection,
    pub open_menu_id: Option<String>,
    pub hovered_submenu_id: Option<String>,
    pub open_tool_flyout_id: Option<String>,
    pub open_tool_flyout_anchor: Option<Point>,
    pub status_message: Option<String>,
    /// Populated by `PainterApp` GPU cache when `active_doc` has pixels ready.
    pub overview_handle: Option<Handle>,
    pub overview_width: u32,
    pub overview_height: u32,
    pub selection_outline: Option<Handle>,
    pub selection_edges_uv: std::sync::Arc<photon_painter_engine::painter::selection::OutlineRuns>,
    /// Document-UV translation applied to `selection_edges_uv` during deferred outline/float drags.
    pub selection_offset_uv: [f32; 2],
    pub quick_mask_tiles: Option<Arc<photon_painter_ui_iced_kit::image_stage::SparseMaskOverlay>>,
    pub clone_source_uv: Option<[f32; 2]>,
    pub transform_overlay: Option<TransformOverlaySnapshot>,
    pub warp_overlay: Option<WarpOverlaySpec>,
    pub brush_cursor: Option<BrushCursorSpec>,
    pub symmetry_lines_uv: Vec<([f32; 2], [f32; 2])>,
    pub symmetry_center_uv: Option<[f32; 2]>,
    pub symmetry_center_doc: Option<[f64; 2]>,
    pub symmetry_locked: bool,
    pub symmetry_visible: bool,
    pub assistant_polylines_uv: Vec<Vec<[f32; 2]>>,
    pub assistant_handles_uv: Vec<[f32; 2]>,
    pub pixel_grid: bool,
    pub iso_grid: bool,
    pub split_view: SplitViewSnapshot,
    pub wrap_around: bool,
    pub reference_images: Vec<photon_painter_ui_iced_kit::StageReferenceImage>,
    pub canvas_only: bool,
    pub stabilizer_tether: Option<([f32; 2], [f32; 2], f32)>,
    pub inline_text: Option<InlineTextOverlaySpec>,
    pub inline_text_body: Option<String>,
    pub show_rulers: bool,
    pub show_guides: bool,
    pub canvas_control_scheme: photon_painter_engine::CanvasControlScheme,
    pub shortcut_overrides: std::collections::BTreeMap<String, String>,
    pub krita_canvas_mode: bool,
    pub has_floating_selection: bool,
    pub move_auto_select: bool,
    pub move_selection_box_uv: Option<[f32; 4]>,
    pub move_show_transform_box_uv: Option<[f32; 4]>,
    pub fit_zoom_hint: f32,
    pub guides: Vec<StageGuide>,
    pub recovery_banner: Option<RecoveryBannerSpec>,
}

impl Default for PainterSnapshot {
    fn default() -> Self {
        let ui = UiState::default();
        Self {
            theme: ui.theme,
            appearance: ui.appearance,
            splash_open: true,
            geometry: Default::default(),
            active_tool: PainterTool::Brush,
            brush_eraser_mode: false,
            selection_op: Default::default(),
            marquee_style: Default::default(),
            marquee_ratio: [1.0; 2],
            marquee_size: [64.0; 2],
            wand_mode: Default::default(),
            object_finder: true,
            object_lasso: false,
            object_show_all: false,
            selection_tint: None,
            object_tint: None,
            show_selection_edges: true,
            marquee_mode: MarqueeMode::Rect,
            lasso_mode: LassoMode::Freehand,
            window_title: "Photon Painter".to_string(),
            active_doc: None,
            pen_knots: Vec::new(),
            pen_rubber_band: true,
            path_edit_mode: photon_painter_engine::painter::PathEditSubMode::Select,
            shape_kind: photon_painter_engine::painter::ShapeKind::Rectangle,
            shape_corner_radius: 12.0,
            shape_corner_radii: [12.0; 4],
            shape_corners_linked: true,
            shape_sides: 5,
            shape_star_inner_ratio: 0.45,
            pen_resume_endpoints: Vec::new(),
            selected_path_node: None,
            vector_knots: Vec::new(),
            vector_wire_segments: Vec::new(),
            hovered_vector_segments: Vec::new(),
            menu_bar: build_painter_menu_bar(&ui.i18n, ui.locale, MenuEnableFlags::default()),
            doc_tabs: DocumentTabBarSpec {
                home_active: true,
                home_tooltip: "Home".to_string(),
                new_doc_tooltip: "New Document".to_string(),
                tabs: Vec::new(),
            },
            fit_label: ui.i18n.tr(ui.locale, "painter.options.fit"),
            mirrored_label: ui.i18n.tr(ui.locale, "painter.status.mirrored"),
            layers_unit_label: ui.i18n.tr(ui.locale, "painter.status.layers_unit"),
            layer_unit_singular_label: ui.i18n.tr(ui.locale, "painter.status.layer_unit_singular"),
            zoom_prefix_label: ui.i18n.tr(ui.locale, "painter.status.zoom"),
            tab_context_labels: TabContextLabels {
                close: "Close".to_string(),
                close_others: "Close Others".to_string(),
                close_right: "Close to the Right".to_string(),
                close_saved: "Close Saved".to_string(),
                close_all: "Close All".to_string(),
            },
            tab_context_menu: None,
            tab_context_items: Vec::new(),
            layer_context_labels: LayerContextLabels::default(),
            layer_context_menu: None,
            layer_context_items: Vec::new(),
            all_layer_rows: Vec::new(),
            brush_picker_anchor: None,
            popup_palette_open: false,
            popup_palette: photon_painter_ui_kit::PopupPaletteSpec::default(),
            brushes_spec: BrushesPanelSpec {
                workflow: Default::default(),
                add_tooltip: String::new(),
                delete_tooltip: String::new(),
                reset_tooltip: String::new(),
                active_summary: String::new(),
                dynamics: Default::default(),
                active_tag: "all".to_string(),
                tag_chips: Vec::new(),
                presets: Vec::new(),
            },
            brush_popover_spec: BrushPopoverSpec {
                search_query: String::new(),
                search_placeholder: String::new(),
                group_builtin_label: String::new(),
                group_custom_label: String::new(),
                no_matches_label: String::new(),
                settings_tooltip: String::new(),
                picker_tooltip: String::new(),
            },
            gradient_popover_spec: photon_painter_ui_kit::GradientPopoverSpec::default(),
            active_toolbar_popover: None,
            splash: SplashSpec {
                app_title: "Photon Painter".to_string(),
                version_label: format!("v{}", env!("CARGO_PKG_VERSION")),
                app_tooltip: String::new(),
                new_doc_label: "New Document".to_string(),
                new_doc_tooltip: String::new(),
                from_clipboard_label: "From Clipboard".to_string(),
                from_clipboard_tooltip: String::new(),
                has_clipboard: false,
                open_file_label: "Open...".to_string(),
                open_file_tooltip: String::new(),
                recent_heading: "Recent Documents".to_string(),
                clear_recent_label: "Clear Recent".to_string(),
                empty_recent_label: String::new(),
                missing_label: "Missing".to_string(),
                remove_recent_tooltip: "Remove".to_string(),
                recent: Vec::new(),
            },
            new_doc_dialog: None,
            ui_dialog: None,
            color_picker: None,
            gradient_editor: None,
            levels_dialog: None,
            curves_dialog: None,
            active_gradient_layer: None,
            color_picker_preview: None,
            dialog_pos: None,
            dialog_size: None,
            refine_controls: None,
            refine_image: None,
            color_range_active: false,
            color_range_overlay: None,
            color_range_thumbnail: None,
            magnetic_width: 10.0,
            magnetic_frequency: 57,
            system_dialog_open: false,
            options_bar: OptionsBarSpec {
                home_tooltip: "Home".to_string(),
                active_tool_icon: IconId::Brush,
                active_tool_label: "Brush".to_string(),
                controls: Vec::new(),
                show_commit_cancel: false,
                commit_label: "Commit".to_string(),
                cancel_label: "Cancel".to_string(),
                commit_enabled: true,
                cancel_enabled: true,
                secondary_commit: None,
            },
            tool_rail: ToolRailSpec {
                two_columns: true,
                toggle_tooltip: String::new(),
                sections: Vec::new(),
                fg_color: DesignTokens::from_mode(ui.theme).text,
                bg_color: DesignTokens::from_mode(ui.theme).surface,
                swatches_tooltip: String::new(),
                swap_colors_tooltip: String::new(),
                reset_colors_tooltip: String::new(),
                quick_mask_active: false,
                quick_mask_label: String::new(),
                screen_mode_label: String::new(),
            },
            right_sidebar: RightSidebarSpec {
                visible: true,
                workspace_label: ui.i18n.tr(ui.locale, "painter.workspace.essentials"),
                expanded_groups: Vec::new(),
                collapsed_icons: Vec::new(),
                active_flyout_id: None,
                floating: false,
                pinned: false,
                toggle_floating_tooltip: String::new(),
                pin_tooltip: String::new(),
            },
            brushes_panel: BrushesPanelSpec::default(),
            brush_panel_section: photon_painter_ui_kit::BrushSettingsSection::TipShape,
            open_menu_id: None,
            hovered_submenu_id: None,
            open_tool_flyout_id: None,
            open_tool_flyout_anchor: None,
            status_message: None,
            overview_handle: None,
            overview_width: 0,
            overview_height: 0,
            selection_outline: None,
            selection_edges_uv: Default::default(),
            selection_offset_uv: [0.0, 0.0],
            quick_mask_tiles: None,
            clone_source_uv: None,
            transform_overlay: None,
            warp_overlay: None,
            brush_cursor: None,
            symmetry_lines_uv: Vec::new(),
            symmetry_center_uv: None,
            symmetry_center_doc: None,
            symmetry_locked: false,
            symmetry_visible: true,
            assistant_polylines_uv: Vec::new(),
            assistant_handles_uv: Vec::new(),
            pixel_grid: true,
            iso_grid: false,
            split_view: SplitViewSnapshot::default(),
            wrap_around: false,
            reference_images: Vec::new(),
            canvas_only: false,
            stabilizer_tether: None,
            inline_text: None,
            inline_text_body: None,
            show_rulers: false,
            show_guides: true,
            canvas_control_scheme: photon_painter_engine::CanvasControlScheme::Krita,
            shortcut_overrides: std::collections::BTreeMap::new(),
            krita_canvas_mode: true,
            has_floating_selection: false,
            move_auto_select: true,
            move_selection_box_uv: None,
            move_show_transform_box_uv: None,
            fit_zoom_hint: 1.0,
            guides: Vec::new(),
            recovery_banner: None,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RefineImage {
    pub overlay: Option<Handle>,
    pub thumbnail: Handle,
    pub edges: std::sync::Arc<photon_painter_engine::painter::selection::OutlineRuns>,
}

impl RefineImage {
    pub(crate) fn from_preview(
        preview: &photon_painter_engine::painter::RefinePreview,
        mirrored: bool,
    ) -> Option<Self> {
        let (w, h) = (preview.size.width, preview.size.height);
        let overlay = preview.rgba.as_ref().map(|pixels| {
            if mirrored {
                let bytes: Vec<u8> = pixels
                    .chunks_exact(w as usize * 4)
                    .flat_map(|row| row.as_chunks::<4>().0.iter().rev().flatten().copied())
                    .collect();
                crate::gpu_cache::make_sync_handle(w, h, &bytes)
            } else {
                crate::gpu_cache::make_sync_handle(w, h, pixels)
            }
        });
        let (tw, th) = (preview.thumb_size.width, preview.thumb_size.height);
        let thumbnail = crate::gpu_cache::make_sync_handle(tw, th, &preview.thumbnail);
        Some(Self { overlay, thumbnail, edges: preview.edges.clone() })
    }
}

/// Integer delta + start bounds for an in-flight deferred outline or float drag.
fn deferred_move_offsets(
    doc_visible: bool,
    ws: &PainterState,
    active_id: Option<u64>,
) -> Option<(i32, i32, Option<PixelRect>)> {
    if !doc_visible {
        return None;
    }
    if let Some(mv) = ws.active_selection_move.as_ref().filter(|m| m.deferred && Some(m.doc_id) == active_id) {
        return Some((mv.last_ix, mv.last_iy, mv.start_bbox));
    }
    ws.active_float
        .as_ref()
        .filter(|f| f.deferred && !f.mask_only && Some(f.doc_id) == active_id)
        .map(|f| (f.offset_x, f.offset_y, f.start_bbox))
}

/// Optional cached GPU/analysis data passed from `sync_snapshot_with_cache` to avoid redundant work.
#[derive(Default)]
pub(crate) struct SnapshotCacheHints<'a> {
    pub histogram: Option<&'a photon_painter_engine::RgbHistogram256>,
    pub color_range_handles: Option<(Option<Handle>, Option<Handle>)>,
    pub skip_reference_images: bool,
}

fn slot_or<'a, T: Default + 'static>(session: &'a CoreSession, fallback: &'a mut Option<T>) -> &'a T {
    session.slot::<T>().unwrap_or_else(|_| fallback.get_or_insert_with(T::default))
}

/// Projects `RefineControls` from the active `painter.select.refineEdge` dialog without a full snapshot rebuild.
pub(crate) fn project_refine_controls(ui: &UiState) -> Option<crate::input::refine::RefineControls> {
    ui.dialogs.last().filter(|dialog| dialog.kind == "painter.select.refineEdge").map(|dialog| {
        let get = |key| dialog.fields.get(key);
        let text = |key, default: &str| get(key).and_then(serde_json::Value::as_str).unwrap_or(default).to_string();
        crate::input::refine::RefineControls {
            dialog_id: dialog.id,
            tool: text("tool", "edge_brush"),
            view: text("view", "overlay"),
            show_edge: get("show_edge").and_then(serde_json::Value::as_bool).unwrap_or(false),
            show_original: get("show_original").and_then(serde_json::Value::as_bool).unwrap_or(false),
            brush_size: get("brush_size").and_then(serde_json::Value::as_f64).unwrap_or(24.0).clamp(1.0, 500.0) as f32,
        }
    })
}

impl PainterSnapshot {
    pub fn from_session(
        session: &CoreSession,
        open_menu_id: Option<String>,
        hovered_submenu_id: Option<String>,
        open_tool_flyout_id: Option<String>,
        status_message: Option<String>,
    ) -> Self {
        Self::from_session_with_cache(
            session,
            open_menu_id,
            hovered_submenu_id,
            open_tool_flyout_id,
            status_message,
            SnapshotCacheHints::default(),
        )
    }

    pub(crate) fn from_session_with_cache(
        session: &CoreSession,
        open_menu_id: Option<String>,
        hovered_submenu_id: Option<String>,
        open_tool_flyout_id: Option<String>,
        status_message: Option<String>,
        cache_hints: SnapshotCacheHints<'_>,
    ) -> Self {
        let (mut fb_ui, mut fb_docs, mut fb_ws, mut fb_retouch) = (None, None, None, None);
        let ui = slot_or::<UiState>(session, &mut fb_ui);
        let docs = slot_or::<PainterDocumentSlot>(session, &mut fb_docs);
        let ws = slot_or::<PainterState>(session, &mut fb_ws);
        let retouch = slot_or::<RetouchState>(session, &mut fb_retouch);
        let tr = |k: &str| ui.i18n.tr(ui.locale, k);

        let active_doc = docs.active_doc().map(|doc| {
            let active_layer = doc.active_layer();
            let active_kind = active_layer.map(|l| &l.kind);
            let active_text = active_layer.and_then(|layer| match &layer.kind {
                LayerKind::Text(data) => Some(ActiveTextSummary { layer_id: layer.id, color: data.color }),
                _ => None,
            });
            let active_vector = active_layer.and_then(|layer| match &layer.kind {
                LayerKind::Vector(v) => Some(ActiveVectorSummary {
                    layer_id: layer.id,
                    fill_color: v.fill_color,
                    stroke_color: v.stroke.filter(|s| s.enabled).map(|s| s.color),
                    stroke_width: v.stroke.filter(|s| s.enabled).map(|s| s.width),
                    has_fill_gradient: v.fill_gradient.is_some(),
                    has_stroke_gradient: v.stroke_gradient.is_some(),
                }),
                _ => None,
            });
            ActiveDocSummary {
                id: doc.id,
                title: doc.title.clone(),
                file_path: doc.file_path.clone(),
                width: doc.size.width,
                height: doc.size.height,
                dpi: doc.dpi,
                move_transformable: doc.move_layer_ids().len() == 1
                    && doc.edit_target != photon_painter_engine::LayerEditTarget::Mask
                    && doc.active_layer().is_some_and(|layer| layer.visible && !layer.locked)
                    && matches!(active_kind, Some(LayerKind::Raster(_) | LayerKind::Vector(_) | LayerKind::Text(_))),
                move_layer_count: doc.move_layer_ids().iter().filter(|&&id| doc.layer(id).is_some()).count(),
                layer_count: doc.total_layer_count(),
                active_layer_name: doc.active_layer().map_or_else(|| "-".to_string(), |l| l.name.clone()),
                revision: doc.revision,
                zoom_override: doc.zoom_override,
                pan: doc.pan,
                view_rotation_deg: doc.view_rotation_deg,
                view_rotation_rad: doc.view_rotation_rad(),
                view_mirror_h: doc.view_mirror_h,
                dirty: doc.dirty,
                has_selection: doc.selection.as_ref().is_some_and(|s| !s.is_empty()),
                editing_mask: doc.is_editing_mask(),
                has_vector_layer: matches!(active_kind, Some(LayerKind::Vector(_))),
                has_blend_layer: matches!(active_kind, Some(LayerKind::Blend(_))),
                has_live_shape: matches!(active_kind, Some(LayerKind::Vector(d)) if d.live_shape.is_some()),
                can_boolean_vector: photon_painter_engine::painter::can_boolean_vectors(doc),
                can_break_apart_vector: photon_painter_engine::painter::can_break_apart_vector(doc),
                can_rasterize: matches!(
                    active_kind,
                    Some(
                        LayerKind::Vector(_)
                            | LayerKind::Text(_)
                            | LayerKind::GradientFill(_)
                            | LayerKind::Group { vector_layer: true, .. }
                    )
                ),
                symmetry_mode: doc.symmetry_mode,
                symmetry_locked: doc.symmetry_locked,
                symmetry_visible: doc.symmetry_visible,
                active_text,
                active_vector,
            }
        });

        let splash_open = docs.splash_open || active_doc.is_none();
        let doc_visible = active_doc.is_some() && !splash_open;
        let has_selection = doc_visible && active_doc.as_ref().is_some_and(|d| d.has_selection);
        let has_vector_layer = doc_visible && active_doc.as_ref().is_some_and(|d| d.has_vector_layer);
        let can_rasterize = doc_visible && active_doc.as_ref().is_some_and(|d| d.can_rasterize);
        let color_mode = doc_visible.then(|| docs.active_doc().map(|d| d.color_mode)).flatten();
        let active_layer_ref = doc_visible.then(|| docs.active_doc().and_then(|d| d.active_layer())).flatten();
        let active_has_mask = active_layer_ref.is_some_and(|l| l.mask.is_some());
        let active_mask_enabled = active_layer_ref.and_then(|l| l.mask.as_ref()).is_some_and(|m| m.enabled);
        let active_editing_mask =
            doc_visible && docs.active_doc().is_some_and(photon_painter_engine::PainterDocument::is_editing_mask);
        let active_clipped = active_layer_ref.is_some_and(|l| l.clip_to_below);
        let active_inherit_alpha = active_layer_ref.is_some_and(|l| l.inherit_alpha);
        let active_has_effects = active_layer_ref.is_some_and(|l| l.effects.has_any_enabled());
        let active_locked = active_layer_ref.is_some_and(|l| l.locked);
        let active_lock_alpha = active_layer_ref.is_some_and(|l| l.lock_alpha);
        let active_doc_ref = doc_visible.then(|| docs.active_doc()).flatten();
        let active_id_opt = active_doc_ref.and_then(|d| d.active_layer_id);
        let can_merge_down = active_doc_ref
            .zip(active_id_opt)
            .is_some_and(|(d, id)| photon_painter_engine::painter::can_merge_down(d, id));
        let active_in_group = active_doc_ref
            .zip(active_id_opt)
            .is_some_and(|(d, id)| photon_painter_engine::painter::is_layer_in_group(d, id));
        let can_ungroup =
            active_layer_ref.is_some_and(|l| matches!(l.kind, LayerKind::Group { .. })) || active_in_group;
        let can_move_into_group = active_doc_ref
            .zip(active_id_opt)
            .is_some_and(|(d, id)| photon_painter_engine::painter::can_move_into_group(d, id));
        let can_boolean_vector = active_doc_ref.is_some_and(photon_painter_engine::painter::can_boolean_vectors);
        let has_blend_layer = active_doc_ref.is_some_and(photon_painter_engine::painter::has_active_blend);
        let can_replace_blend_spine =
            active_doc_ref.is_some_and(photon_painter_engine::painter::can_replace_blend_spine);
        let can_combine_vector = active_doc_ref.is_some_and(photon_painter_engine::painter::can_combine_vector_layers);
        let can_break_apart_vector = active_doc_ref.is_some_and(photon_painter_engine::painter::can_break_apart_vector);
        let guides_locked = doc_visible && docs.active_doc().is_some_and(|d| d.guides_locked);
        let has_guides = doc_visible && docs.active_doc().is_some_and(|d| !d.guides.is_empty());
        let symmetry_mode =
            doc_visible.then(|| docs.active_doc().map(|d| d.symmetry_mode)).flatten().unwrap_or(SymmetryMode::Off);
        let menu_bar = build_painter_menu_bar(
            &ui.i18n,
            ui.locale,
            MenuEnableFlags {
                active_tool: ws.active_tool,
                canvas_control_scheme: ui.canvas_control_scheme,
                move_auto_select: ws.move_auto_select,
                move_group_target: ws.move_auto_target.id() == "group",
                move_show_transform: ws.move_show_transform,
                transform_live_preview: ws.transform_live_preview,
                has_floating_selection: ws.active_float.as_ref().is_some_and(|f| Some(f.doc_id) == docs.active_id),
                can_distribute: active_doc.as_ref().is_some_and(|doc| doc.move_layer_count >= 2),
                has_doc: doc_visible,
                can_undo: session.can_undo(),
                can_redo: session.can_redo(),
                has_selection,
                can_reselect: doc_visible && photon_painter_engine::painter::can_reselect(session).is_ok(),
                can_fill_selection: doc_visible && photon_painter_engine::painter::can_fill_selection(session).is_ok(),
                has_clipboard: ws.clipboard.is_some(),
                has_recent: !docs.recent_files.is_empty(),
                has_vector_layer,
                has_text_layer: doc_visible && active_doc.as_ref().is_some_and(|d| d.active_text.is_some()),
                can_boolean_vector,
                has_blend_layer,
                can_replace_blend_spine,
                can_combine_vector,
                can_break_apart_vector,
                has_path_node: ws.selected_path_node.is_some(),
                has_pen_path: ws.active_pen.as_ref().is_some_and(|p| p.knots.len() >= 2),
                pen_rubber_band: ws.pen_rubber_band,
                can_rasterize,
                active_has_mask,
                active_mask_enabled,
                active_editing_mask,
                active_clipped,
                active_inherit_alpha,
                active_has_effects,
                active_locked,
                active_lock_alpha,
                can_merge_down,
                can_ungroup,
                active_in_group,
                can_move_into_group,
                type_align: ws.type_align,
                type_line_height: ws.type_line_height,
                type_tracking: ws.type_tracking,
                inline_text_active: doc_visible
                    && ws
                        .active_inline_text
                        .as_ref()
                        .is_some_and(|s| active_doc.as_ref().is_some_and(|d| d.id == s.doc_id)),
                tool_rail_two_columns: ws.tool_rail_two_columns,
                quick_mask: ws.quick_mask,
                show_rulers: ws.show_rulers,
                canvas_only: ws.canvas_only,
                show_guides: ws.show_guides,
                show_selection_edges: ws.show_selection_edges,
                selection_op: ws.selection_op,
                selection_anti_alias: ws.selection_anti_alias,
                object_finder: ws.object_finder,
                object_show_all: ws.object_show_all,
                object_lasso: ws.object_lasso,
                marquee_style: ws.marquee_style,
                snap_enabled: ws.snap_enabled,
                view_mirror_h: doc_visible && active_doc.as_ref().is_some_and(|d| d.view_mirror_h),
                pixel_grid: ws.pixel_grid,
                iso_grid: ws.show_grid,
                split_view: ws.split_view,
                split_view_horizontal: ws.split_view_horizontal,
                recorder_recording: session
                    .slot::<photon_painter_engine::painter::recorder::RecorderState>()
                    .is_ok_and(|r| r.recording),
                recorder_has_dir: session
                    .slot::<photon_painter_engine::painter::recorder::RecorderState>()
                    .is_ok_and(|r| r.output_dir.is_some()),
                wrap_around: doc_visible && docs.active_doc().is_some_and(|d| d.wrap_around),
                guides_locked,
                has_guides,
                assistants_visible: docs.active_doc().is_none_or(|d| d.assistants_visible),
                assistants_snap: docs.active_doc().is_some_and(|d| d.assistants_snap),
                has_assistants: docs.active_doc().is_some_and(|d| !d.assistants.is_empty()),
                has_reference_images: docs.active_doc().is_some_and(|d| !d.reference_images.is_empty()),
                has_last_filter: ws.last_filter.is_some(),
                symmetry_mode,
                color_mode,
                sidebar_floating: ws.right_sidebar_mode == photon_painter_engine::RightSidebarMode::Floating,
                sidebar_pinned: ws.floating_sidebar_pinned,
                active_fill_rule: docs.active_doc().and_then(|d| d.active_layer()).and_then(|l| match &l.kind {
                    LayerKind::Vector(v) => Some(v.path.fill_rule),
                    _ => None,
                }),
                recent_files: docs.recent_files.iter().map(|r| (r.path.clone(), r.file_name.clone())).collect(),
                open_tabs: docs
                    .documents
                    .iter()
                    .map(|d| (d.id, d.title.clone(), !splash_open && docs.active_id == Some(d.id)))
                    .collect(),
            },
        );
        let doc_tabs = build_doc_tabs(docs, splash_open, &tr);
        let tab_context_labels = TabContextLabels {
            close: tr("painter.tabs.close_tab"),
            close_others: tr("painter.tabs.close_others"),
            close_right: tr("painter.tabs.close_right"),
            close_saved: tr("painter.tabs.close_saved"),
            close_all: tr("painter.tabs.close_all"),
        };
        let layer_context_labels = LayerContextLabels {
            layer_style: tr("painter.menu.layer.style"),
            duplicate: tr("painter.menu.layer.duplicate"),
            delete: tr("painter.menu.layer.delete"),
            rename: tr("painter.layers.rename"),
            group: tr("painter.menu.layer.group"),
            ungroup: tr("painter.menu.layer.ungroup"),
            merge_down: tr("painter.menu.layer.merge_down"),
            merge_visible: tr("painter.menu.layer.merge_visible"),
            flatten: tr("painter.menu.layer.flatten"),
            rasterize: tr("painter.menu.layer.rasterize"),
            copy_svg: tr("painter.layers.copy_svg"),
            add_mask: tr("painter.layers.add_mask_tip"),
            enable_mask: tr("painter.menu.layer.mask.enable"),
            disable_mask: tr("painter.layers.mask_disable"),
            apply_mask: tr("painter.menu.layer.mask.apply"),
            delete_mask: tr("painter.menu.layer.mask.remove"),
            clip_create: tr("painter.layers.clip_create"),
            clip_release: tr("painter.layers.clip_release"),
            lock: tr("painter.menu.layer.lock"),
            lock_alpha: tr("painter.menu.layer.lock_alpha"),
            label_color: tr("painter.layers.label_color"),
            color_names: [
                ("none".to_string(), tr("painter.layers.color.none")),
                ("red".to_string(), tr("painter.layers.color.red")),
                ("orange".to_string(), tr("painter.layers.color.orange")),
                ("yellow".to_string(), tr("painter.layers.color.yellow")),
                ("green".to_string(), tr("painter.layers.color.green")),
                ("blue".to_string(), tr("painter.layers.color.blue")),
                ("violet".to_string(), tr("painter.layers.color.violet")),
                ("gray".to_string(), tr("painter.layers.color.gray")),
            ],
            collapse_all: tr("painter.layers.collapse_all"),
        };
        let splash = build_splash_spec(docs, ws, &tr);
        let clipboard_dims = ws.clipboard.as_ref().map(|c| (c.width, c.height));
        let new_doc_dialog = build_new_doc_dialog_spec(docs, clipboard_dims, &tr);
        let color_picker = crate::color_picker_snapshot::build(ui, ws, tr);
        let ui_dialog = if color_picker.is_some() { None } else { DialogViewModel::from_active(ui) };
        let refine_controls = project_refine_controls(ui);
        let color_range_active = ui.dialogs.last().is_some_and(|d| d.kind == "painter.select.colorRange");
        let (color_range_overlay, color_range_thumbnail) = if color_range_active {
            cache_hints.color_range_handles.unwrap_or_else(|| {
                crate::gpu_cache::color_range_handles(
                    ws.color_range_preview.as_ref(),
                    active_doc.as_ref().map(|d| d.id),
                )
            })
        } else {
            (None, None)
        };
        let options_bar = build_options_bar(
            ws,
            retouch,
            active_doc.as_ref(),
            &docs.fonts.active_family,
            docs.right_flyout.as_deref(),
            &tr,
        );
        let clone_source_uv = if doc_visible && ws.active_tool == PainterTool::CloneStamp {
            match (active_doc.as_ref(), retouch.clone_source) {
                (Some(d), Some([sx, sy])) => Some([sx / (d.width.max(1) as f32), sy / (d.height.max(1) as f32)]),
                _ => None,
            }
        } else {
            None
        };
        let (transform_overlay, warp_overlay) = if doc_visible {
            match (active_doc.as_ref(), ws.active_transform.as_ref()) {
                (Some(d), Some(sess)) if sess.doc_id == d.id => {
                    let zoom = d.zoom_override.unwrap_or(1.0).max(0.1);
                    (
                        Some(build_transform_overlay_snapshot(sess, d.width, d.height, zoom)),
                        build_warp_overlay_spec(sess, d.width, d.height),
                    )
                }
                _ => (None, None),
            }
        } else {
            (None, None)
        };
        let brush_cursor = build_brush_cursor_spec(ws, doc_visible, transform_overlay.is_some());
        let (symmetry_lines_uv, symmetry_center_uv, symmetry_center_doc, symmetry_locked, symmetry_visible) =
            if doc_visible && let Some(d) = docs.active_doc() {
                let locked = d.symmetry_locked;
                let visible = d.symmetry_visible;
                if d.symmetry_mode.is_active() && visible {
                    let center = d.symmetry_center_px();
                    let lines = symmetry_axis_segments_uv(d.symmetry_mode, center, d.size);
                    let c_uv = [
                        (center[0] / f64::from(d.size.width.max(1))) as f32,
                        (center[1] / f64::from(d.size.height.max(1))) as f32,
                    ];
                    (lines, Some(c_uv), Some(center), locked, visible)
                } else {
                    (Vec::new(), None, None, locked, visible)
                }
            } else {
                (Vec::new(), None, None, false, true)
            };
        let (assistant_polylines_uv, assistant_handles_uv) = if doc_visible
            && let Some(d) = docs.active_doc()
            && d.assistants_visible
            && !d.assistants.is_empty()
        {
            let w = f64::from(d.size.width.max(1));
            let h = f64::from(d.size.height.max(1));
            let mut polylines = Vec::new();
            let mut handles = Vec::new();
            for a in d.assistants.iter().filter(|a| a.visible) {
                let (mut ps, mut hs) = a.kind.overlay_uv(w, h);
                polylines.append(&mut ps);
                handles.append(&mut hs);
            }
            (polylines, handles)
        } else {
            (Vec::new(), Vec::new())
        };
        let reference_images = if !cache_hints.skip_reference_images
            && doc_visible
            && let Some(d) = docs.active_doc()
            && !d.reference_images.is_empty()
        {
            d.reference_images
                .iter()
                .filter(|r| r.visible && !r.rgba.is_empty())
                .map(|r| photon_painter_ui_iced_kit::StageReferenceImage {
                    handle: Handle::from_rgba(r.width, r.height, r.rgba.as_ref().clone()),
                    rect_uv: r.rect_uv(d.size.width, d.size.height),
                    opacity: r.opacity,
                })
                .collect()
        } else {
            Vec::new()
        };
        let (inline_text, inline_text_body) = if doc_visible {
            match (active_doc.as_ref(), ws.active_inline_text.as_ref()) {
                (Some(d), Some(sess)) if sess.doc_id == d.id => (
                    Some(InlineTextOverlaySpec {
                        layer_id: sess.layer_id,
                        origin_doc: sess.draft.origin,
                        font_size_pt: sess.draft.size_pt,
                        line_height_mul: sess.draft.line_height_mul,
                        tracking: sess.draft.tracking,
                        color: sess.draft.color,
                        placeholder: tr("painter.type.inline_placeholder"),
                        commit_label: tr("painter.options.commit"),
                        cancel_label: tr("painter.options.cancel"),
                        hint_label: tr("painter.type.inline_hint"),
                    }),
                    Some(sess.draft.body.clone()),
                ),
                _ => (None, None),
            }
        } else {
            (None, None)
        };
        let pen_knots = ws
            .active_pen
            .as_ref()
            .filter(|p| active_doc.as_ref().is_some_and(|d| d.id == p.doc_id))
            .map_or_else(Vec::new, |p| p.knots.clone());
        let pen_rubber_band = ws.pen_rubber_band;
        let path_edit_mode = ws.path_edit_mode;
        let shape_kind = ws.shape_kind;
        let shape_corner_radius = ws.shape_corner_radius;
        let shape_sides = ws.shape_sides;
        let shape_star_inner_ratio = ws.shape_star_inner_ratio;
        let pen_resume_endpoints: Vec<[f64; 2]> = if doc_visible
            && matches!(ws.active_tool, PainterTool::Pen | PainterTool::CurvaturePen)
            && ws.active_pen.is_none()
            && let Some(d) = docs.active_doc()
            && let Some(lid) = d.active_layer_id
            && let Some(LayerKind::Vector(v)) = d.layer(lid).map(|l| &l.kind)
        {
            v.path
                .subpaths
                .iter()
                .filter(|sub| !sub.closed)
                .flat_map(|sub| sub.knots.first().into_iter().chain(sub.knots.last()).map(|k| k.anchor))
                .collect()
        } else {
            Vec::new()
        };
        let selected_path_node = ws.selected_path_node.filter(|sel| {
            doc_visible
                && docs.active_doc().is_some_and(|d| {
                    d.active_layer_id == Some(sel.layer_id)
                        && match d.layer(sel.layer_id).map(|l| &l.kind) {
                            Some(LayerKind::Vector(v)) => {
                                v.path.subpaths.get(sel.subpath_idx).is_some_and(|s| sel.knot_idx < s.knots.len())
                            }
                            Some(LayerKind::Blend(b)) if !b.spec.no_spine => b
                                .effective_spine()
                                .subpaths
                                .get(sel.subpath_idx)
                                .is_some_and(|s| sel.knot_idx < s.knots.len()),
                            _ => false,
                        }
                })
        });
        let (vector_knots, vector_wire_segments, hovered_vector_segments) =
            if doc_visible && let Some(d) = docs.active_doc() {
                project_vector_overlay(d, ws)
            } else {
                (Vec::new(), Vec::new(), Vec::new())
            };
        let move_selection_box_uv =
            if doc_visible && ws.active_tool == PainterTool::Move && ws.active_transform.is_none() {
                docs.active_doc().and_then(|d| {
                    if let Some(mv) = ws.active_move.as_ref().filter(|m| m.doc_id == d.id)
                        && let Some(bounds) = mv.last_bounds
                    {
                        return Some(photon_painter_engine::painter::move_ops::layer_bounds_uv(d, bounds));
                    }
                    if let Some(fl) = ws.active_float.as_ref().filter(|f| f.doc_id == d.id && f.deferred)
                        && let Some(bounds) = fl.start_bbox.map(|b| b.translate(fl.offset_x, fl.offset_y))
                    {
                        return Some(photon_painter_engine::painter::move_ops::layer_bounds_uv(d, bounds));
                    }
                    let is_raster = d.active_layer().is_some_and(|l| matches!(l.kind, LayerKind::Raster(_)));
                    if is_raster && let Some(sel_bounds) = d.selection.as_ref().and_then(|s| s.bounds()) {
                        Some(photon_painter_engine::painter::move_ops::layer_bounds_uv(d, sel_bounds))
                    } else {
                        photon_painter_engine::painter::move_ops::active_layer_bounds_uv(d)
                    }
                })
            } else {
                None
            };
        let move_show_transform_box_uv = ws.move_show_transform.then_some(move_selection_box_uv).flatten();
        // Deferred outline/float drags only record the integer delta, so expose it as a
        // document-UV offset for the GPU marching ants (and keep guide snap flags live across
        // full refreshes).
        let deferred_offsets = deferred_move_offsets(doc_visible, ws, docs.active_id);
        let selection_offset_uv = deferred_offsets.zip(docs.active_doc()).map_or([0.0, 0.0], |((ix, iy, _), d)| {
            [ix as f32 / d.size.width.max(1) as f32, iy as f32 / d.size.height.max(1) as f32]
        });
        let snapped_bounds = deferred_offsets.and_then(|(ix, iy, bbox)| bbox.map(|b| b.translate(ix, iy)));
        let snap_active = deferred_offsets.is_some() && ws.snap_enabled && ws.show_guides;
        let guides: Vec<StageGuide> = if doc_visible {
            docs.active_doc()
                .map(|d| {
                    d.guides
                        .iter()
                        .map(|g| StageGuide {
                            horizontal: g.horizontal,
                            pos_px: g.pos_px,
                            locked: d.guides_locked,
                            snapped: snap_active
                                && snapped_bounds.is_some_and(|bounds| {
                                    let (start, end) =
                                        if g.horizontal { (bounds.y0, bounds.y1) } else { (bounds.x0, bounds.x1) };
                                    let guide_pos = f64::from(g.pos_px);
                                    let edges =
                                        [f64::from(start), (f64::from(start) + f64::from(end)) * 0.5, f64::from(end)];
                                    edges.into_iter().any(|edge| (edge - guide_pos).abs() <= 0.5)
                                }),
                        })
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let tool_rail = build_tool_rail(ws, retouch, ui.canvas_control_scheme, &tr);
        let brushes_spec = crate::sidebar_snapshot::build_brushes_spec(ws, &tr);
        let right_sidebar =
            build_right_sidebar(docs, ws, &session.history_entries(), cache_hints.histogram, brushes_spec.clone(), &tr);
        let all_layer_rows = right_sidebar
            .collapsed_icons
            .iter()
            .find_map(|t| t.layers_panel.as_ref().map(|lp| lp.rows.clone()))
            .unwrap_or_default();
        let brushes_panel = brushes_spec.clone();

        let window_title = match &active_doc {
            Some(doc) if !splash_open => {
                let dirty_mark = if doc.dirty { " *" } else { "" };
                format!("{} — {} ({}×{}){}", tr("painter.app.title"), doc.title, doc.width, doc.height, dirty_mark)
            }
            _ => tr("painter.app.title"),
        };

        Self {
            theme: ui.theme,
            appearance: ui.appearance,
            splash_open,
            geometry: ws.geometry,
            active_tool: ws.active_tool,
            brush_eraser_mode: ws.brush_eraser_mode,
            selection_op: ws.selection_op,
            marquee_style: ws.marquee_style,
            marquee_ratio: [f64::from(ws.marquee_ratio_w), f64::from(ws.marquee_ratio_h)],
            marquee_size: [f64::from(ws.marquee_fixed_w), f64::from(ws.marquee_fixed_h)],
            wand_mode: ws.wand_mode,
            object_finder: ws.object_finder,
            object_lasso: ws.object_lasso,
            object_show_all: ws.object_show_all,
            selection_tint: None,
            object_tint: None,
            show_selection_edges: ws.show_selection_edges,
            marquee_mode: ws.marquee_mode,
            lasso_mode: ws.lasso_mode,
            window_title,
            active_doc,
            pen_knots,
            pen_rubber_band,
            path_edit_mode,
            shape_kind,
            shape_corner_radius,
            shape_corner_radii: ws.shape_corner_radii,
            shape_corners_linked: ws.shape_corners_linked,
            shape_sides,
            shape_star_inner_ratio,
            pen_resume_endpoints,
            selected_path_node,
            vector_knots,
            vector_wire_segments,
            hovered_vector_segments,
            menu_bar,
            doc_tabs,
            fit_label: tr("painter.options.fit"),
            mirrored_label: tr("painter.status.mirrored"),
            layers_unit_label: tr("painter.status.layers_unit"),
            layer_unit_singular_label: tr("painter.status.layer_unit_singular"),
            zoom_prefix_label: tr("painter.status.zoom"),
            tab_context_labels,
            tab_context_menu: None,
            tab_context_items: Vec::new(),
            layer_context_labels,
            layer_context_menu: None,
            layer_context_items: Vec::new(),
            all_layer_rows,
            brush_picker_anchor: None,
            popup_palette_open: doc_visible && ws.popup_palette_open,
            popup_palette: build_popup_palette_spec(ws, docs.active_doc(), &tr),
            brushes_spec,
            brush_popover_spec: BrushPopoverSpec {
                search_query: String::new(),
                search_placeholder: tr("painter.brush.popover.search_placeholder"),
                group_builtin_label: tr("painter.brush.popover.group_builtin"),
                group_custom_label: tr("painter.brush.popover.group_custom"),
                no_matches_label: tr("painter.brush.popover.no_matches"),
                settings_tooltip: tr("painter.brush.popover.settings_tooltip"),
                picker_tooltip: tr("painter.brush.popover.picker_tooltip"),
            },
            gradient_popover_spec: crate::options_snapshot::build_gradient_popover_spec(ws, &tr),
            active_toolbar_popover: None,
            splash,
            new_doc_dialog,
            ui_dialog,
            color_picker,
            gradient_editor: None,
            levels_dialog: None,
            curves_dialog: None,
            active_gradient_layer: docs.active_doc().and_then(|doc| {
                let layer = doc.active_layer()?;
                match &layer.kind {
                    LayerKind::GradientFill(gd) => {
                        Some(crate::gradient_canvas_drag::ActiveGradientLayerSummary::from_data(layer.id, gd))
                    }
                    _ => None,
                }
            }),
            color_picker_preview: ws.color_picker_preview.as_ref().filter(|p| p.key != 0).map(|p| {
                ColorPickerPreviewSpec { key: p.key, damage: [p.damage.x0, p.damage.y0, p.damage.x1, p.damage.y1] }
            }),
            dialog_pos: None,
            dialog_size: None,
            refine_controls,
            refine_image: None,
            color_range_active,
            color_range_overlay,
            color_range_thumbnail,
            magnetic_width: ws.magnetic_width_px,
            magnetic_frequency: ws.magnetic_frequency,
            system_dialog_open: false,
            options_bar,
            tool_rail,
            right_sidebar,
            brushes_panel,
            brush_panel_section: photon_painter_ui_kit::BrushSettingsSection::TipShape,
            open_menu_id,
            hovered_submenu_id,
            open_tool_flyout_id,
            open_tool_flyout_anchor: None,
            status_message,
            overview_handle: None,
            overview_width: 0,
            overview_height: 0,
            selection_outline: None,
            selection_edges_uv: Default::default(),
            selection_offset_uv,
            quick_mask_tiles: None,
            clone_source_uv,
            transform_overlay,
            warp_overlay,
            brush_cursor,
            symmetry_lines_uv,
            symmetry_center_uv,
            symmetry_center_doc,
            symmetry_locked,
            symmetry_visible,
            assistant_polylines_uv,
            assistant_handles_uv,
            pixel_grid: ws.pixel_grid,
            iso_grid: ws.show_grid,
            split_view: SplitViewSnapshot {
                enabled: ws.split_view,
                horizontal: ws.split_view_horizontal,
                zoom: ws.split_view_zoom,
                pan: ws.split_view_pan,
                rotation_deg: ws.split_view_rotation_deg,
            },
            wrap_around: doc_visible && docs.active_doc().is_some_and(|d| d.wrap_around),
            reference_images,
            canvas_only: ws.canvas_only,
            stabilizer_tether: if doc_visible { active_stabilizer_tether_uv(ws, docs.active_doc()) } else { None },
            inline_text,
            inline_text_body,
            show_rulers: ws.show_rulers,
            show_guides: ws.show_guides,
            canvas_control_scheme: ui.canvas_control_scheme,
            shortcut_overrides: ui.shortcut_overrides.clone(),
            krita_canvas_mode: ui.krita_canvas_mode,
            has_floating_selection: doc_visible
                && ws.active_float.as_ref().is_some_and(|f| Some(f.doc_id) == docs.active_id),
            move_auto_select: ws.move_auto_select,
            move_selection_box_uv,
            move_show_transform_box_uv,
            fit_zoom_hint: 1.0,
            guides,
            recovery_banner: None,
        }
    }

    pub fn window_title(&self) -> String {
        self.window_title.clone()
    }
}

/// Builds the Krita-style Pop-up Palette view-model from workspace & active document state.
fn build_popup_palette_spec(
    ws: &PainterState,
    doc: Option<&photon_painter_engine::painter::doc::PainterDocument>,
    tr: &dyn Fn(&str) -> String,
) -> photon_painter_ui_kit::PopupPaletteSpec {
    let active_id = ws.active_brush_preset_id.as_deref();
    let slots = ws
        .resolved_favorite_brushes()
        .into_iter()
        .map(|p| photon_painter_ui_kit::PopupPaletteSlotSpec {
            id: p.id.clone(),
            name: p.name.clone(),
            size_px: p.size,
            active: active_id == Some(p.id.as_str()),
        })
        .collect();
    photon_painter_ui_kit::PopupPaletteSpec {
        title: tr("painter.popup.title"),
        favorites_label: tr("painter.popup.favorites"),
        recent_label: tr("painter.popup.recent_colors"),
        size_label: tr("painter.options.size"),
        opacity_label: tr("painter.options.opacity"),
        swap_tooltip: tr("painter.popup.swap_colors"),
        picker_tooltip: tr("painter.popup.open_picker"),
        fit_zoom_tooltip: tr("painter.popup.fit_zoom"),
        rotate_left_tooltip: tr("painter.popup.rotate_left"),
        rotate_reset_tooltip: tr("painter.popup.rotate_reset"),
        rotate_right_tooltip: tr("painter.popup.rotate_right"),
        mirror_h_tooltip: tr("painter.popup.mirror_h"),
        canvas_only_tooltip: tr("painter.menu.view.canvas_only"),
        fg_color: ws.fg_color,
        bg_color: ws.bg_color,
        recent_colors: ws.recent_colors.clone(),
        brush_size: ws.brush_size,
        brush_opacity: ws.brush_opacity,
        mirror_h: doc.is_some_and(|d| d.view_mirror_h),
        canvas_only: ws.canvas_only,
        slots,
    }
}

/// Computes normalized image-UV stabilizer tether `(tip_uv, raw_uv, delay_px)` for the active stroke.
pub(crate) fn active_stabilizer_tether_uv(
    ws: &PainterState,
    doc: Option<&photon_painter_engine::painter::doc::PainterDocument>,
) -> Option<([f32; 2], [f32; 2], f32)> {
    let doc = doc?;
    let tether = ws
        .active_stroke
        .as_ref()
        .filter(|s| s.doc_id == doc.id)
        .and_then(|s| s.stabilizer_tether())
        .or_else(|| ws.active_mask_stroke.as_ref().filter(|s| s.doc_id == doc.id).and_then(|s| s.stabilizer_tether()))
        .or_else(|| {
            ws.active_layer_mask_stroke.as_ref().filter(|s| s.doc_id == doc.id).and_then(|s| s.stabilizer_tether())
        })?;
    let w = f64::from(doc.size.width.max(1));
    let h = f64::from(doc.size.height.max(1));
    let (tip, raw, delay_px) = tether;
    Some(([(tip[0] / w) as f32, (tip[1] / h) as f32], [(raw[0] / w) as f32, (raw[1] / h) as f32], delay_px))
}

impl PainterSnapshot {
    /// Mirrors L6-only toolbar popover UI state into the snapshot without a `Session` refresh.
    ///
    /// Keeps `<id>.preset` trigger `open` flags in sync with the active popover and pushes the live
    /// popover filter into [`BrushPopoverSpec`]. Safe to call on the hot path (typing a filter).
    pub(crate) fn apply_toolbar_popover_ui(
        &mut self,
        active: Option<(String, Point, f32)>,
        brush_filter: &str,
        gradient_filter: &str,
    ) {
        self.brush_popover_spec.search_query = brush_filter.to_string();
        self.gradient_popover_spec.search_query = gradient_filter.to_string();
        self.active_toolbar_popover = active.clone();
        let open_id = active.as_ref().map(|(id, _, _)| id.as_str());
        for control in &mut self.options_bar.controls {
            match control {
                OptionControlSpec::OptionGroup { id, open, .. }
                | OptionControlSpec::PopoverTrigger { id, open, .. }
                | OptionControlSpec::GradientSwatchTrigger { id, open, .. } => {
                    *open = open_id.is_some_and(|active_id| active_id == id);
                }
                _ => {}
            }
        }
    }

    pub fn apply_fit_zoom(&mut self, stage_size: iced::Size, guard: &photon_painter_engine::Session) {
        let Some(doc) = self.active_doc.as_ref() else {
            return;
        };
        let w = doc.width.max(1) as f32;
        let h = doc.height.max(1) as f32;
        let pad_w = (stage_size.width - 32.0).max(64.0);
        let pad_h = (stage_size.height - 32.0).max(64.0);
        self.fit_zoom_hint = (pad_w / w).min(pad_h / h).clamp(0.05, 4.0);
        if doc.zoom_override.is_none()
            && let Some(overlay) = self.transform_overlay.as_mut()
            && let Ok(ws) = guard.slot::<PainterState>()
            && let Some(sess) = ws.active_transform.as_ref()
            && sess.doc_id == doc.id
        {
            let zoom = f64::from(self.fit_zoom_hint).max(0.1);
            let rot_offset = (24.0 / zoom).clamp(12.0, 96.0);
            let rotate_doc = sess.rotation_handle_pos(rot_offset);
            overlay.rotate_doc = rotate_doc;
            overlay.overlay_uv.rotate_handle_uv =
                [(rotate_doc[0] / f64::from(w)) as f32, (rotate_doc[1] / f64::from(h)) as f32];
        }
    }

    pub fn apply_tab_context(&mut self, menu: Option<(u64, Point)>) {
        if let Some((target_id, pos)) = menu {
            let items = build_tab_context_menu(&self.doc_tabs.tabs, target_id, &self.tab_context_labels);
            if items.is_empty() {
                self.tab_context_menu = None;
                self.tab_context_items.clear();
            } else {
                self.tab_context_menu = Some((target_id, pos));
                self.tab_context_items = items;
            }
        } else {
            self.tab_context_menu = None;
            self.tab_context_items.clear();
        }
    }

    pub fn apply_layer_ui_state(
        &mut self,
        show_filter: bool,
        filter_query: &str,
        renaming: Option<(u64, &str)>,
        bg_popup_open: bool,
    ) {
        let q = filter_query.trim().to_ascii_lowercase();
        let filtered_rows: Vec<photon_painter_ui_kit::LayerRowSpec> = if show_filter && !q.is_empty() {
            self.all_layer_rows.iter().filter(|r| r.name.to_ascii_lowercase().contains(&q)).cloned().collect()
        } else {
            self.all_layer_rows.clone()
        };
        let apply_lp = |lp: &mut photon_painter_ui_kit::LayersPanelSpec| {
            lp.show_filter = show_filter;
            lp.filter_query = filter_query.to_string();
            lp.bg_popup_open = bg_popup_open;
            if let Some((rid, draft)) = renaming {
                lp.renaming_layer_id = Some(rid);
                lp.rename_draft = draft.to_string();
            } else {
                lp.renaming_layer_id = None;
                lp.rename_draft.clear();
            }
            if !self.all_layer_rows.is_empty() || lp.rows.is_empty() {
                lp.rows = filtered_rows.clone();
            }
        };
        for grp in &mut self.right_sidebar.expanded_groups {
            for tab in &mut grp.tabs {
                if let Some(lp) = tab.layers_panel.as_mut() {
                    apply_lp(lp);
                }
            }
        }
        for tab in &mut self.right_sidebar.collapsed_icons {
            if let Some(lp) = tab.layers_panel.as_mut() {
                apply_lp(lp);
            }
        }
    }

    pub fn apply_layer_context(&mut self, menu: Option<(u64, Point)>) {
        let Some((target_id, pos)) = menu else {
            self.layer_context_menu = None;
            self.layer_context_items.clear();
            return;
        };
        let mut found = None;
        for grp in &self.right_sidebar.expanded_groups {
            for tab in &grp.tabs {
                if let Some(lp) = tab.layers_panel.as_ref()
                    && let Some(row) = lp.rows.iter().find(|r| r.id == target_id)
                {
                    let can_ungroup = row.is_group || row.depth > 0;
                    found =
                        Some(build_layer_row_context_menu(row, lp.can_delete, can_ungroup, &self.layer_context_labels));
                }
            }
        }
        if found.is_none() {
            for tab in &self.right_sidebar.collapsed_icons {
                if let Some(lp) = tab.layers_panel.as_ref()
                    && let Some(row) = lp.rows.iter().find(|r| r.id == target_id)
                {
                    let can_ungroup = row.is_group || row.depth > 0;
                    found =
                        Some(build_layer_row_context_menu(row, lp.can_delete, can_ungroup, &self.layer_context_labels));
                }
            }
        }
        if let Some(items) = found.filter(|v| !v.is_empty()) {
            self.layer_context_menu = Some((target_id, pos));
            self.layer_context_items = items;
        } else {
            self.layer_context_menu = None;
            self.layer_context_items.clear();
        }
    }
}

fn build_doc_tabs(docs: &PainterDocumentSlot, splash_open: bool, tr: &dyn Fn(&str) -> String) -> DocumentTabBarSpec {
    let tabs = docs
        .documents
        .iter()
        .map(|d| {
            let zoom_label = match d.zoom_override {
                Some(z) => format!("{:.0}%", z * 100.0),
                None => tr("painter.options.fit"),
            };
            DocumentTabSpec {
                id: d.id,
                title: d.title.clone(),
                zoom_label: format!("{zoom_label} · {}", d.color_mode.short_tag()),
                dirty: d.dirty,
                active: !splash_open && docs.active_id == Some(d.id),
                close_tooltip: tr("painter.tabs.close_tab"),
            }
        })
        .collect();

    DocumentTabBarSpec {
        home_active: splash_open,
        home_tooltip: tr("painter.splash.home"),
        new_doc_tooltip: tr("painter.tabs.new_doc"),
        tabs,
    }
}

fn build_brush_cursor_spec(ws: &PainterState, doc_visible: bool, has_transform: bool) -> Option<BrushCursorSpec> {
    if !doc_visible || has_transform {
        return None;
    }
    let is_paint = matches!(ws.active_tool, PainterTool::Brush | PainterTool::VectorBrush | PainterTool::Eraser);
    let is_brush_like = is_paint
        || ws.active_tool == PainterTool::SelectionBrush
        || matches!(
            ws.active_tool,
            PainterTool::CloneStamp | PainterTool::SpotHealing | PainterTool::Blur | PainterTool::Dodge
        )
        || (ws.active_tool == PainterTool::QuickSelect
            && ws.wand_mode == photon_painter_engine::WandToolMode::QuickSelect);
    if !is_brush_like {
        return None;
    }
    Some(BrushCursorSpec {
        diameter_px: if ws.active_tool == PainterTool::QuickSelect {
            ws.brush_size.clamp(1.0, 500.0)
        } else {
            ws.brush_size
        },
        angle_deg: if is_paint { ws.brush_angle_deg } else { 0.0 },
        roundness: if is_paint { ws.brush_roundness } else { 1.0 },
        is_square: is_paint && ws.brush_tip_shape == photon_painter_engine::painter::BrushTipShape::Square,
    })
}

impl PainterSnapshot {
    pub(crate) fn move_transform_controls(&self) -> Option<TransformOverlaySpec> {
        let doc = self.active_doc.as_ref().filter(|doc| doc.move_transformable)?;
        let bounds = self.move_show_transform_box_uv?;
        let zoom = doc.zoom_override.unwrap_or(self.fit_zoom_hint).max(0.05);
        let rotation_offset = (24.0 / zoom).clamp(12.0, 96.0) / doc.height.max(1) as f32;
        Some(TransformOverlaySpec::from_rect(bounds, rotation_offset))
    }
}

pub(crate) fn build_transform_overlay_snapshot(
    sess: &photon_painter_engine::ActiveTransformSession,
    doc_width: u32,
    doc_height: u32,
    zoom: f32,
) -> TransformOverlaySnapshot {
    let dw = f64::from(doc_width.max(1));
    let dh = f64::from(doc_height.max(1));
    let rot_offset = (24.0 / f64::from(zoom.max(0.1))).clamp(12.0, 96.0);
    let corners_doc = sess.transformed_corners();
    let handles_doc = sess.transformed_handles();
    let rotate_doc = sess.rotation_handle_pos(rot_offset);
    let pivot_doc = sess.params.pivot_world();
    let to_uv = |p: [f64; 2]| [(p[0] / dw) as f32, (p[1] / dh) as f32];
    let overlay_uv = TransformOverlaySpec {
        corners_uv: corners_doc.map(to_uv),
        handles_uv: handles_doc.map(to_uv),
        rotate_handle_uv: to_uv(rotate_doc),
        pivot_uv: to_uv(pivot_doc),
    };
    let warp_points_doc = (sess.params.mode == TransformMode::Warp).then(|| sess.warp_world_points());
    TransformOverlaySnapshot {
        src_bounds: sess.src_bounds,
        corners_doc,
        handles_doc,
        rotate_doc,
        pivot_doc,
        params: sess.params,
        overlay_uv,
        warp_points_doc,
    }
}

pub(crate) fn build_warp_overlay_spec(
    sess: &photon_painter_engine::ActiveTransformSession,
    doc_width: u32,
    doc_height: u32,
) -> Option<WarpOverlaySpec> {
    if sess.params.mode != TransformMode::Warp {
        return None;
    }
    let dw = f64::from(doc_width.max(1));
    let dh = f64::from(doc_height.max(1));
    let to_uv = |p: [f64; 2]| [(p[0] / dw) as f32, (p[1] / dh) as f32];
    let points_uv = sess.warp_world_points().map(to_uv);
    let grid_curves_uv =
        sess.warp_display_mesh_grid(16).into_iter().map(|curve| curve.into_iter().map(to_uv).collect()).collect();
    Some(WarpOverlaySpec { points_uv, grid_curves_uv })
}

/// A single polyline segment (`start`, `end`) in document coordinates for vector wireframe overlays.
pub(crate) type VectorWireSegment = ([f64; 2], [f64; 2]);

/// Projects active vector layer knots/wireframes (when `PathSelect` is active), active Pen
/// cubic Bézier knots/wireframes, and visible saved path wireframes for the canvas overlay.
pub(crate) fn project_vector_overlay(
    doc: &PainterDocument,
    ws: &PainterState,
) -> (Vec<VectorOverlayKnot>, Vec<VectorWireSegment>, Vec<VectorWireSegment>) {
    let show_vector_overlay = matches!(
        ws.active_tool,
        PainterTool::PathSelect
            | PainterTool::DirectSelect
            | PainterTool::Blend
            | PainterTool::Width
            | PainterTool::AddAnchor
            | PainterTool::DeleteAnchor
            | PainterTool::ConvertPoint
    );
    let show_handles = matches!(ws.active_tool, PainterTool::DirectSelect | PainterTool::ConvertPoint);
    let (mut knots, mut wires) = if show_vector_overlay {
        doc.active_layer_id
            .and_then(|lid| {
                let spine_owned;
                let path_ref = match &doc.layer(lid)?.kind {
                    LayerKind::Vector(vec_data) => &vec_data.path,
                    LayerKind::Blend(blend) if !blend.spec.no_spine => {
                        spine_owned = blend.effective_spine();
                        &spine_owned
                    }
                    _ => return None,
                };
                let mut knots = Vec::new();
                let mut wires = Vec::new();
                for (si, sub) in path_ref.subpaths.iter().enumerate() {
                    if ws
                        .active_pen
                        .as_ref()
                        .and_then(|p| p.resume)
                        .is_some_and(|r| r.layer_id == lid && r.subpath_idx == si)
                    {
                        continue;
                    }
                    let (poly, closed) = sub.to_polyline(2.0);
                    if poly.len() >= 2 {
                        for w in poly.windows(2) {
                            wires.push(([w[0].0, w[0].1], [w[1].0, w[1].1]));
                        }
                        if closed && let (Some(&first), Some(&last)) = (poly.first(), poly.last()) {
                            wires.push(([last.0, last.1], [first.0, first.1]));
                        }
                    }
                    for (ki, k) in sub.knots.iter().enumerate() {
                        let is_sel = ws
                            .selected_path_nodes
                            .iter()
                            .any(|s| s.layer_id == lid && s.subpath_idx == si && s.knot_idx == ki)
                            || ws
                                .selected_path_node
                                .is_some_and(|s| s.layer_id == lid && s.subpath_idx == si && s.knot_idx == ki);
                        knots.push(VectorOverlayKnot {
                            anchor: k.anchor,
                            in_ctrl: if show_handles { k.in_ctrl } else { k.anchor },
                            out_ctrl: if show_handles { k.out_ctrl } else { k.anchor },
                            selected: is_sel,
                            smooth: k.smooth,
                        });
                    }
                }
                Some((knots, wires))
            })
            .unwrap_or_default()
    } else {
        (Vec::new(), Vec::new())
    };
    if ws.active_tool == PainterTool::Blend
        && let Some(geom) =
            photon_painter_engine::painter::blend_widget_geometry(doc, f64::from(doc.zoom_override.unwrap_or(1.0)))
    {
        if let Some((a, b)) = geom.ramp_track {
            wires.push((a, b));
        }
        if let Some(h) = geom.ramp_handle {
            knots.push(VectorOverlayKnot { anchor: h, in_ctrl: h, out_ctrl: h, selected: true, smooth: true });
        }
        wires.push(geom.color_track);
        let ch = geom.color_handle;
        knots.push(VectorOverlayKnot { anchor: ch, in_ctrl: ch, out_ctrl: ch, selected: true, smooth: false });
    }
    if let Some(pen) = ws.active_pen.as_ref().filter(|p| p.doc_id == doc.id && !p.knots.is_empty()) {
        if pen.knots.len() >= 2 {
            let mut poly = Vec::with_capacity(pen.knots.len() * 8);
            poly.push((pen.knots[0].anchor[0], pen.knots[0].anchor[1]));
            for seg in pen.knots.windows(2) {
                let a = &seg[0];
                let b = &seg[1];
                photon_painter_engine::painter::vector::flatten_cubic(
                    [a.anchor, a.out_ctrl, b.in_ctrl, b.anchor],
                    1.5,
                    &mut poly,
                );
            }
            for w in poly.windows(2) {
                wires.push(([w[0].0, w[0].1], [w[1].0, w[1].1]));
            }
        }
        let last_idx = pen.knots.len() - 1;
        for (ki, k) in pen.knots.iter().enumerate() {
            knots.push(VectorOverlayKnot {
                anchor: k.anchor,
                in_ctrl: k.in_ctrl,
                out_ctrl: k.out_ctrl,
                selected: ki == last_idx,
                smooth: k.smooth,
            });
        }
    }
    for saved in &doc.saved_paths {
        if !saved.visible {
            continue;
        }
        for sub in &saved.path.subpaths {
            let (poly, closed) = sub.to_polyline(2.0);
            if poly.len() >= 2 {
                for w in poly.windows(2) {
                    wires.push(([w[0].0, w[0].1], [w[1].0, w[1].1]));
                }
                if closed && let (Some(&first), Some(&last)) = (poly.first(), poly.last()) {
                    wires.push(([last.0, last.1], [first.0, first.1]));
                }
            }
        }
    }
    let mut hovered = Vec::new();
    if let Some((layer_id, si, seg)) = ws.hovered_path_segment
        && doc.active_layer_id == Some(layer_id)
        && let Some(LayerKind::Vector(data)) = doc.active_layer_id.and_then(|lid| doc.layer(lid)).map(|l| &l.kind)
        && let Some(sub) = data.path.subpaths.get(si)
    {
        let n = sub.knots.len();
        if n >= 2 && seg < photon_painter_engine::painter::curve_math::segment_count(sub) {
            let a = &sub.knots[seg];
            let b = &sub.knots[(seg + 1) % n];
            let mut poly = vec![(a.anchor[0], a.anchor[1])];
            photon_painter_engine::painter::vector::flatten_cubic(
                [a.anchor, a.out_ctrl, b.in_ctrl, b.anchor],
                1.5,
                &mut poly,
            );
            for w in poly.windows(2) {
                hovered.push(([w[0].0, w[0].1], [w[1].0, w[1].1]));
            }
        }
    }
    (knots, wires, hovered)
}

#[cfg(test)]
mod recovery_banner_tests {
    use super::RecoveryBannerSpec;
    use photon_painter_engine::{Locale, Session, UiState};

    #[test]
    fn recovery_banner_renders_localized_en_and_vi_without_raw_keys() {
        let session = Session::painter();
        let Ok(ui) = session.slot::<UiState>() else {
            return;
        };
        for locale in [Locale::En, Locale::Vi] {
            let tr = |k: &str| ui.i18n.tr(locale, k);
            assert!(RecoveryBannerSpec::for_count(0, &tr).is_none());
            let spec = RecoveryBannerSpec::for_count(2, &tr);
            assert!(spec.is_some());
            if let Some(spec) = spec {
                assert!(spec.message.contains('2'));
                assert!(!spec.message.contains("painter."));
                assert!(!spec.recover_label.is_empty() && !spec.recover_label.contains("painter."));
                assert!(!spec.discard_label.is_empty() && !spec.discard_label.contains("painter."));
            }
        }
    }
}

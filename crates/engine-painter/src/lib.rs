#![recursion_limit = "256"]
//! Domain module `L2` (`photon-painter-engine-painter`, `0%` GUI): documents, compositor, OpenRaster/image I/O, tools, and lazy font catalog.

pub mod adjustment_layer;
pub mod adjustments;
pub mod adjustments_pack;
pub mod ai_runtime_slot;
pub mod ai_studio_handlers;
pub mod ai_studio_session;
pub mod ai_tools;
pub mod alpha_channel_handlers;
pub mod alpha_channels;
pub mod assistants;
pub mod autosave;
mod blend_eval;
pub mod blend_spec;
pub mod blend_tool;
pub mod brush_material;
#[cfg(test)]
mod brush_step4_tests;
pub mod brush_workflow;
pub mod camera_raw;
pub mod camera_raw_handlers;
pub mod camera_raw_session;
mod canvas_options;
pub mod channels;
pub mod color;
pub mod color_mix;
pub mod color_mode_ops;
pub mod color_picker;
pub mod colorize_mask;
mod commands;
pub mod compose;
pub mod crop;
pub mod curve_math;
pub mod dimensions;
pub mod dirty_tiles;
pub mod doc;
pub mod effects;
pub mod effects_handlers;
pub mod filter_handlers;
pub mod filter_pack_handlers;
pub mod filters;
pub mod filters_pack;
#[cfg(test)]
mod filters_pack_tests;
pub mod float_selection;
pub mod gemini_dewatermark;
pub mod geom;
pub mod gpl;
pub mod gradient;
pub mod gradient_handlers;
pub mod gradient_layer;
pub mod gradient_presets;
#[cfg(test)]
mod gradient_tests;
pub mod handlers;
pub mod i18n;
pub mod inline_text;
pub mod inline_text_handlers;
#[cfg(test)]
mod inline_text_tests;
pub mod io;
pub mod layer_links;
pub mod layer_ops;
pub mod layer_ops_handlers;
#[cfg(test)]
mod layer_ops_tests;
pub mod layer_split;
mod lineart;
pub mod liquify;
pub mod liquify_handlers;
pub mod liquify_session;
pub mod mask;
pub mod mask_handlers;
mod move_lifecycle;
pub mod move_ops;
pub mod nd_masks;
pub mod new_doc;
pub mod new_doc_handlers;
pub mod paint;
pub mod paint_handlers;
pub mod path_edit_handlers;
pub mod path_multi_ops;
#[cfg(test)]
mod path_multi_ops_tests;
pub mod path_topology_ops;
pub mod pcz;
pub mod pdf;
#[cfg(test)]
mod pen_curve_tests;
pub mod preview_worker;
pub mod psd;
pub mod quick_mask;
pub mod raster_geometry;
pub mod reference;
pub mod remove_background;
pub mod resample;
pub mod scratchpad;
pub mod tone;
pub use remove_background::poll_remove_bg_preview;
pub mod retouch;
pub mod retouch_handlers;
#[cfg(test)]
mod retouch_tests;
pub mod selection;
mod selection_brush;
pub use selection_brush::SELECTION_TINT_PRESETS;
mod selection_color_range;
pub mod selection_extra_handlers;
pub mod selection_handlers;
mod selection_magnetic;
mod selection_matting;
pub use selection_matting::{RefinePreview, poll_refine_preview};
mod selection_segment;
pub use selection_color_range::{ColorRangePreview, poll_color_range_preview};
pub use selection_segment::{ObjectFinderPreview, poll_object_finder};
mod content_aware_fill;
mod outline_fill;
pub mod selection_modify;
pub mod selection_ops;
mod selection_stroke_fill;
pub mod svg_export;
pub use selection_extra_handlers::can_reselect;
pub use selection_stroke_fill::can_fill as can_fill_selection;
pub mod path_paint_ops;
pub mod recorder;
#[cfg(test)]
mod selection_tests;
pub mod selection_wand;
pub mod shapes;
pub mod sidebar_ops;
pub mod sidebar_ops_handlers;
#[cfg(test)]
mod sidebar_ops_tests;
pub mod snapshots;
pub mod spill;
pub mod stabilizer;
#[cfg(test)]
mod step2_tests;
#[cfg(test)]
mod step5_tests;
pub mod stroke_style;
pub mod surface;
pub mod svg;
pub mod symmetry;
mod taper;
#[cfg(test)]
mod taper_tests;
#[cfg(test)]
mod tests;
pub mod text;
pub mod tools;
pub mod transform;
pub mod transform_handlers;
#[cfg(test)]
mod transform_tests;
pub mod vector;
pub mod vector_blend;
pub mod vector_boolean;
#[cfg(test)]
mod vector_boolean_tests;
pub mod vector_brush;
pub mod vector_geom_ops;
pub mod vector_gradient;
pub mod vector_handlers;
pub mod vector_hybrid_ops;
pub mod vector_ops;
pub mod watermark_remover;
#[cfg(test)]
mod wave4_tests;
#[cfg(test)]
mod wave6_tests;
pub use blend_tool::{BlendFirstPick, BlendWidgetGeometry, blend_widget_geometry, project_widget_value};
pub use vector_blend::{can_replace_spine as can_replace_blend_spine, has_active_blend};
pub use vector_ops::{can_boolean_vectors, can_break_apart_vector, can_combine_vector_layers};

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{Result, Session};
use photon_painter_engine_ui::{ButtonVariant, ControlSpec, IconId, UiState};
use serde_json::json;

pub use adjustment_layer::{AdjustmentData, CompiledAdjustment};
pub use alpha_channels::{AlphaChannel, ChannelIndicates, SpotInk, selection_from_composite_luminosity};
pub use autosave::set_autosave_instance_id;
pub use channels::{
    ChannelTarget, ChannelWriteMask, alpha_display_signature, apply_channel_view_pixel, apply_channel_view_region,
    apply_channel_view_to_rgba, compose_channel_display_pixel, flatten_display_rgba, sample_display_pixel,
};
pub use color::BlendMode;
pub use color_mode_ops::{
    cmyk_soft_proof_rgb, constrain_rgba_for_mode, constrain_rgba_slice_in_place, convert_document_to_color_mode,
    rgb_luma_u8, rgb_to_cmyk_u8,
};
pub use color_picker::{
    ColorModelId, MAX_RECENT_COLORS, ModelValues, is_web_safe, remember_recent, web_safe_channel, web_safe_snap,
};
pub use compose::{
    CompositeOutput, build_document_composite, flatten_document, flatten_document_region, flatten_slice,
};
pub use dimensions::{
    LORA_768_PRESETS, LORA_1024_PRESETS, MAX_DPI, PAPER_PRESETS, RATIO_PRESETS, STANDARD_SIZE_PRESETS, SizeBinding,
    SizeField, SizePresetItem, SizeUnit, find_size_preset, fit_ratio_to_grid, format_ratio, parse_ratio_text,
};
pub use dirty_tiles::{
    DIRTY_TILE_SIZE, TileRect, dirty_tiles_for_rect, update_composite_dirty_tiles,
    update_document_composite_incremental,
};
pub use doc::{
    CanvasAnchor, CanvasBgChoice, CanvasSizePreview, ColorMode, LayerKind, LayerLabelColor, LayerNode, LazyFontCatalog,
    MAX_RECENT_FILES, PainterDocument, PainterDocumentSlot, PainterHistoryStore, RecentEntry, SharedRgbaBuffer,
    canvas_offset, normalize_deg, parse_hex_rgb, preview_canvas_size,
};
pub use effects::{
    BevelEmbossEffect, BlendIfRamp, ColorOverlayEffect, DropShadowEffect, GradientOverlayEffect, InnerGlowEffect,
    InnerShadowEffect, LayerEffects, OuterGlowEffect, StrokeEffect, StrokePosition,
};
pub use filters::RgbHistogram256;
pub use float_selection::{ActiveSelectionMove, FloatingSelection};
pub use geom::{PixelRect, PixelSize};
pub use gradient::{
    AlphaStop, GradientKind, GradientMethod, GradientParams, GradientPreset, GradientStop, GradientToolMode, StopColor,
    sample_gradient_stops,
};
pub use gradient_layer::GradientLayerData;
pub use gradient_presets::{GradientPresetCategory, GradientPresetDef, default_gradient_presets};
pub use inline_text::ActiveInlineTextSession;
pub use io::{
    ExportDocumentReport, ImportDocumentReport, open_document_from_path, resolve_startup_path, save_document_to_path,
};
pub use layer_ops::{MovePosition, ReorderAction, can_merge_down, can_move_into_group, is_layer_in_group};
pub use mask::{ActiveLayerMaskStroke, LayerEditTarget, LayerMask};
pub use new_doc::{
    DocBgMode, DocBgPreset, DocUnit, DocumentPreset, NewDocumentDraft, NewDocumentModalState, PresetCategory,
    SavedDocumentPreset, built_in_presets, format_bytes_human, format_size_label, format_unit_dim,
    preset_matches_search, px_to_unit, unit_to_px,
};
pub use paint::{BrushBlendMode, BrushParams, BrushSpec, BrushTipShape, DEFAULT_BRUSH_SEED, StrokePoint};
pub use quick_mask::ActiveMaskStroke;
pub use resample::{
    ImageResizeMode, ImageSizePreview, ResampleFilter, preview_image_size, resample_mask, resample_selection,
    resample_surface,
};
pub use retouch::{
    ActiveRetouchSession, BlurBrushMode, HealMode, RetouchState, RetouchStrokeConfig, RetouchToolKind, ToneMode,
    ToneRange,
};
pub use selection::{SelectOp, SelectionMask};
pub use selection_wand::{SampleBuffer, magic_wand_mask, quick_select_mask};
pub use shapes::{LiveShapeSpec, NodeHandleMode, ShapeKind, ShapeStroke, VectorLayerData};
pub use sidebar_ops::{
    ChannelMask, DEFAULT_SNAP_THRESHOLD_PX, Guide, SavedPath, snap_coord_to_guides, snap_point_to_guides,
};
pub use spill::{
    DEFAULT_MAX_RAM_BYTES, MemoryStats, SpillStats, SpillTileId, TileSpillStore, collect_memory_stats,
    count_document_tiles,
};
pub use stabilizer::StrokeStabilizer;
pub use stroke_style::{ArrowheadKind, StrokeAlign, StrokeCap, StrokeDash, StrokeJoin, StrokeStyleSpec};
pub use surface::{TILE_BYTES, TILE_SIZE, TiledSurface};
pub use symmetry::{SymmetryDab, SymmetryMode, symmetry_axis_segments_uv, transform_dab};
pub use text::{TextAlign, TextLayerData};
pub use tone::{
    AutoLevelsKind, BuiltinCurvePreset, CurvesChannel, CurvesParams, LevelsChannel, LevelsParams, ToneEyedropper,
    apply_curves_eyedropper, apply_levels_eyedropper, apply_rgb_luts_surface, auto_levels_analyze,
    build_natural_curve_lut, build_pencil_curve_lut, builtin_curve_presets, levels_channel_lut, levels_gamma,
    smooth_pencil_curve,
};
pub use tools::{
    BrushPreset, ClipboardBuffer, LassoMode, MarqueeMode, MoveAutoTarget, PainterState, PainterTool, PathEditSubMode,
    PathHandleKind, RightSidebarMode, ScreenMode, SelectedPathNode, SwatchColor, TOOL_SECTIONS, TOOL_SECTIONS_KRITA,
    WorkspacePreset, default_brush_presets, hash_rgba8_payload,
};
pub use tools::{MarqueeStyle, OutlineFillMode, WandToolMode};
pub use transform::{
    ActiveTransformSession, Homography, TransformAnchor, TransformMatrix, TransformMode, TransformParams,
    TransformResample, TransformTarget, TransformTargetKind, is_valid_convex_quad, quad_winding,
};
pub use vector::{FillRule, PathOp, Rasterizer};

/// Attaches disk persistence (`painter_history.json`) for Painter open history and custom presets,
/// hydrating any previously recorded entries immediately into [`PainterDocumentSlot`].
pub fn attach_painter_history_storage(session: &mut Session, path: Option<std::path::PathBuf>) -> Result<()> {
    session.slot_mut::<PainterDocumentSlot>()?.attach_history_storage(path);
    Ok(())
}

pub fn register(install: &mut Install) {
    install.push_slot(photon_painter_engine_core::registry::SlotInit::undoable_with_aux(
        spill::capture_history_spilled,
        spill::restore_history_spilled,
    ));
    install.add_slot::<scratchpad::Scratchpad>();
    install.add_slot::<brush_material::PreparedPng>();
    install.add_slot::<recorder::RecorderState>();
    install.add_slot::<colorize_mask::ColorizeWorker>();
    install.add_slot::<PainterState>();
    install.add_slot::<selection_segment::ObjectFinderCache>();
    install.add_slot::<selection_color_range::PreviewWorker>();
    install.add_slot::<selection_matting::PreviewWorker>();
    install.add_slot::<remove_background::PreviewWorker>();
    install.add_slot::<ai_runtime_slot::AiRuntimeSlot>();
    install.add_slot::<RetouchState>();
    install.add_slot::<TileSpillStore>();
    install.add_table(("painter", commands::build_painter_commands));
    install.add_init(init_painter_ui);
    install.add_before_command(move_lifecycle::finish_previous_move);
}

fn init_painter_ui(session: &mut Session) -> Result<()> {
    let ui = session.slot_mut::<UiState>()?;
    ui.i18n.insert_batch(i18n::PAINTER_TRANSLATIONS);
    ui.i18n.insert_batch(color_picker::i18n::COLOR_PICKER_TRANSLATIONS);

    ui.controls.insert(
        "painter.doc.new".to_string(),
        ControlSpec {
            control_id: "painter.doc.new".to_string(),
            label: "New Document".to_string(),
            label_key: Some("painter.splash.new_doc".to_string()),
            tooltip_key: None,
            icon: Some(IconId::NewFile),
            variant: ButtonVariant::Primary,
            command_id: "painter.doc.new".to_string(),
            params: json!({ "width": 1920, "height": 1080 }),
        },
    );
    ui.controls.insert(
        "painter.layer.add".to_string(),
        ControlSpec {
            control_id: "painter.layer.add".to_string(),
            label: "New Layer".to_string(),
            label_key: Some("painter.layers.add".to_string()),
            tooltip_key: None,
            icon: Some(IconId::Layers),
            variant: ButtonVariant::Secondary,
            command_id: "painter.layer.add".to_string(),
            params: json!({}),
        },
    );
    Ok(())
}

#[cfg(test)]
mod wave1_tests;

#[cfg(test)]
mod brush_workflow_tests;

#[cfg(test)]
mod undo_after_open_tests;

#[cfg(test)]
mod undo_lifecycle_tests;

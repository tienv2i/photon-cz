//! Unified engine facade (`L3`) assembling modular command tables and slots per app profile.
//!
//! Frontends (CLI, RPC, automation, and any GUI shell) construct [`Session::viewer`] (or future
//! app profiles such as `Session::editor`) and interact solely through [`CommandInvocation`]s and snapshots.

use std::collections::BTreeMap;

pub use photon_cz_codecs::downsample_2x_region;
pub use photon_cz_codecs::{decode_png_rgba8, save_rgba8_png};
pub use photon_cz_engine_core::registry::{CommandInfo, CommandRegistry, CommandSpec, Install, SlotInit, Table};
pub use photon_cz_engine_core::{
    CommandInvocation, CommandOutput, CommandSource, DebugLogEntry, EngineError, EngineEvent, HistoryEntryInfo,
    JournalEntry, Result, Session as CoreSession,
};
pub use photon_cz_engine_painter::transform::{WarpMesh, WarpStyle, to_world_mesh_points};
pub use photon_cz_engine_painter::{
    self as painter, ActiveInlineTextSession, ActiveTransformSession, AdjustmentData, AlphaChannel, BlendMode,
    BrushPreset, ChannelIndicates, ChannelMask, ChannelTarget, ChannelWriteMask, ClipboardBuffer, ColorMode,
    ColorModelId, CompositeOutput, DEFAULT_MAX_RAM_BYTES, DEFAULT_SNAP_THRESHOLD_PX, DIRTY_TILE_SIZE, DocBgMode,
    DocBgPreset, DocUnit, DocumentPreset, FillRule, GradientKind, GradientLayerData, GradientMethod, GradientPreset,
    GradientPresetCategory, GradientPresetDef, GradientStop, GradientToolMode, Guide, Homography, LassoMode,
    LayerEditTarget, LayerEffects, LayerKind, LayerLabelColor, LayerMask, LayerNode, LazyFontCatalog, MAX_RECENT_FILES,
    MarqueeMode, MemoryStats, ModelValues, MoveAutoTarget, MovePosition, NewDocumentDraft, NewDocumentModalState,
    PainterDocument, PainterDocumentSlot, PainterHistoryStore, PainterState, PainterTool, PathHandleKind, PathOp,
    PixelRect, PresetCategory, Rasterizer, RecentEntry, RgbHistogram256, RightSidebarMode, SavedDocumentPreset,
    SavedPath, ScreenMode, SelectOp, SelectedPathNode, SelectionMask, ShapeKind, ShapeStroke, SpotInk, SymmetryDab,
    SymmetryMode, TOOL_SECTIONS, TextAlign, TextLayerData, TileRect, TileSpillStore, TiledSurface, TransformAnchor,
    TransformMatrix, TransformMode, TransformParams, TransformResample, TransformTarget, TransformTargetKind,
    VectorLayerData, WorkspacePreset, alpha_display_signature, apply_channel_view_pixel,
    attach_painter_history_storage, build_document_composite, built_in_presets, collect_memory_stats,
    compose_channel_display_pixel, count_document_tiles, dirty_tiles_for_rect, flatten_display_rgba, flatten_document,
    flatten_document_region, flatten_slice, format_bytes_human, format_size_label, format_unit_dim, hash_rgba8_payload,
    is_valid_convex_quad, preset_matches_search, px_to_unit, quad_winding, sample_display_pixel, snap_coord_to_guides,
    snap_point_to_guides, symmetry_axis_segments_uv, unit_to_px, update_composite_dirty_tiles,
    update_document_composite_incremental,
};
pub use photon_cz_engine_painter::{MarqueeStyle, WandToolMode};
pub use photon_cz_engine_ui::{
    AppSettings, ButtonVariant, CanvasControlScheme, ControlSpec, ControlStatus, DIALOG_TAB_FIELD_KEY,
    DebugScreenshotReport, DebugScreenshotRequest, DesignTokens, DialogButton, DialogButtonSlot, DialogFieldKind,
    DialogFieldSpec, DialogState, DialogTabSpec, I18nCatalog, IconId, Locale, LogicalWindow, Notice, Rgba8,
    STUDIO_SPLIT_MAX, STUDIO_SPLIT_MIN, SettingsScope, SettingsSlot, StartupWindowFit, StudioDialogState,
    StudioLeftMode, StudioSectionSpec, StudioToolItemSpec, StudioViewMode, UiAppearance, UiFontFamily, UiFontSize,
    UiIconSize, UiScalePreference, UiState, UiThemeMode, ViewerBackend, attach_storage, set_settings_scope,
};
pub use photon_cz_engine_viewer::{
    DecodeBudget, EDGE_NAV_ZONE_WIDTH, LoadStatus, LoadedImage, MipLevel, PaddedTileRgba, PlaylistEntry,
    SUPPORTED_IMAGE_MIME_TYPES, TILE_CONTENT_PX, TILE_GUARD_PX, TILE_SIZE_PX, ViewerState, choose_lod,
    compute_edge_nav_overlap, compute_startup_window_size, detect_mime_type,
    enable_async_decode_with as enable_async_decode, extract_padded_tile_rgba8, mime_from_extension,
    resolve_startup_path,
};

use photon_cz_engine_core::registry::{always_enabled, parse_params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Domain-agnostic key/value configuration slot demonstrating undoable module state.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AppConfig {
    pub values: BTreeMap<String, Value>,
}

/// Assembles all modules required by the `photon-cz-viewer` profile into an [`Install`].
pub fn viewer_install() -> Install {
    let mut install = Install::new();
    photon_cz_engine_ui::register(&mut install);
    photon_cz_engine_viewer::register(&mut install);
    install.add_undoable_slot::<AppConfig>();
    install.add_table(config_table());
    install
}

/// Assembles all modules required by the `photoncz-painter` profile into an [`Install`].
pub fn painter_install() -> Install {
    let mut install = Install::new();
    photon_cz_engine_ui::register(&mut install);
    photon_cz_engine_painter::register(&mut install);
    install.add_undoable_slot::<AppConfig>();
    install.add_table(config_table());
    install
}

/// Assembles all built-in modules (`engine-ui`, `engine-viewer`, `app-config`) into an [`Install`].
pub fn default_install() -> Install {
    viewer_install()
}

fn config_table() -> Table {
    ("app-config", || {
        vec![
            CommandSpec {
                id: "config.set",
                label: "Set Config",
                summary: "Set a key/value entry in undoable AppConfig state",
                params_schema: json!({
                    "type": "object",
                    "required": ["key", "value"],
                    "properties": {
                        "key": { "type": "string" },
                        "value": {}
                    }
                }),
                enabled: always_enabled,
                run: |s, params| {
                    #[derive(Deserialize)]
                    struct P {
                        key: String,
                        value: Value,
                    }
                    let p: P = parse_params("config.set", params)?;
                    if p.key.trim().is_empty() {
                        return Err(EngineError::InvalidParams {
                            command: "config.set".to_string(),
                            message: "key must not be empty".to_string(),
                        });
                    }
                    let cfg = s.slot_mut::<AppConfig>()?;
                    cfg.values.insert(p.key.clone(), p.value.clone());
                    Ok(json!({ "key": p.key, "value": p.value }))
                },
                journal: true,
                undoable: true,
            },
            CommandSpec {
                id: "config.get",
                label: "Get Config",
                summary: "Read all entries from AppConfig state",
                params_schema: json!({ "type": "object" }),
                enabled: always_enabled,
                run: |s, _| {
                    let cfg = s.slot::<AppConfig>()?;
                    Ok(serde_json::to_value(cfg).unwrap_or(Value::Null))
                },
                journal: false,
                undoable: false,
            },
        ]
    })
}

/// Engine session with all default modules installed.
pub struct Session(CoreSession);

impl Session {
    /// Builds an in-memory session configured for the `PhotonCZ Viewer` profile (no disk side effects).
    pub fn viewer() -> Self {
        Self(CoreSession::from_install(viewer_install()))
    }

    /// Builds a desktop viewer session loaded from and persisted to [`AppSettings::default_path`].
    pub fn viewer_desktop(boot_backend: ViewerBackend) -> Self {
        let mut session = Self::viewer();
        let _ = attach_storage(&mut session, AppSettings::default_path(), Some(boot_backend));
        session
    }

    /// Builds an in-memory session configured for the `PhotonCZ Painter` profile (no disk side effects).
    pub fn painter() -> Self {
        let mut session = Self(CoreSession::from_install(painter_install()));
        let _ = set_settings_scope(&mut session, SettingsScope::Painter);
        session
    }

    /// Builds a desktop painter session loaded from and persisted to [`AppSettings::default_path`]
    /// and [`PainterHistoryStore::default_path`].
    pub fn painter_desktop() -> Self {
        let mut session = Self::painter();
        let _ = attach_storage(&mut session, AppSettings::default_path(), None);
        let _ = attach_painter_history_storage(&mut session, PainterHistoryStore::default_path());
        session
    }

    pub fn new() -> Self {
        Self::viewer()
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl std::ops::Deref for Session {
    type Target = CoreSession;

    fn deref(&self) -> &CoreSession {
        &self.0
    }
}

impl std::ops::DerefMut for Session {
    fn deref_mut(&mut self) -> &mut CoreSession {
        &mut self.0
    }
}

#[cfg(test)]
mod tests {
    use super::{CommandRegistry, painter_install, viewer_install};

    #[test]
    fn viewer_profile_has_no_duplicate_command_ids() {
        let install = viewer_install();
        assert!(CommandRegistry::find_duplicate_ids(&install).is_empty());
    }

    #[test]
    fn painter_profile_has_no_duplicate_command_ids() {
        let install = painter_install();
        assert!(CommandRegistry::find_duplicate_ids(&install).is_empty());
    }
}

//! Non-destructive interactive AI Studio session (`L2`, zero GUI).
//!
//! Projects into [`StudioDialogState`] for the reusable 5-region `CanvasStudioDialog`, providing
//! Gemini Dewatermark, Normal Watermark Remover, and Remove Background (rembg) workflows with
//! local 32-step undo/redo and tiled `256×256` dirty-rect preview updates.

use std::collections::BTreeMap;

use photon_painter_engine_ui::{
    DialogChoice, DialogFieldKind, DialogFieldSpec, IconId, StudioDialogState, StudioLeftMode, StudioSectionSpec,
    StudioToolItemSpec, StudioViewMode,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::gemini_dewatermark::{
    GeminiDetectionReport, GeminiDewatermarkParams, GeminiWatermarkSize, apply_gemini_dewatermark_rgba8,
};
use crate::geom::PixelRect;
use crate::watermark_remover::{
    WatermarkRemoveAlgorithm, WatermarkRemoveParams, apply_ai_inpaint_crop_rgba8, apply_normal_watermark_remove_rgba8,
    find_repeating_watermark_matches, paint_mask_dab, paint_mask_segment,
};

const MAX_LOCAL_UNDO: usize = 32;

/// Primary workspace mode inside AI Studio.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiStudioMode {
    #[default]
    GeminiDewatermark,
    WatermarkRemover,
    RemoveBackground,
}

impl AiStudioMode {
    pub const fn id(self) -> &'static str {
        match self {
            Self::GeminiDewatermark => "gemini_dewatermark",
            Self::WatermarkRemover => "watermark_remover",
            Self::RemoveBackground => "remove_background",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "gemini" | "gemini_dewatermark" | "dewatermark" => Some(Self::GeminiDewatermark),
            "watermark" | "watermark_remover" | "normal_watermark" => Some(Self::WatermarkRemover),
            "rembg" | "remove_bg" | "remove_background" => Some(Self::RemoveBackground),
            _ => None,
        }
    }
}

/// Interactive tool selected on the left ToolRail of AI Studio.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiStudioTool {
    #[default]
    GeminiAuto,
    WatermarkBrush,
    WatermarkEraser,
    RemoveBgAuto,
    Hand,
    Zoom,
}

impl AiStudioTool {
    pub const RAIL_TOOLS: &'static [Self] =
        &[Self::GeminiAuto, Self::WatermarkBrush, Self::WatermarkEraser, Self::RemoveBgAuto, Self::Hand, Self::Zoom];

    pub const fn id(self) -> &'static str {
        match self {
            Self::GeminiAuto => "gemini_auto",
            Self::WatermarkBrush => "watermark_brush",
            Self::WatermarkEraser => "watermark_eraser",
            Self::RemoveBgAuto => "remove_bg_auto",
            Self::Hand => "hand",
            Self::Zoom => "zoom",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "gemini_auto" | "gemini" => Some(Self::GeminiAuto),
            "watermark_brush" | "mask_brush" | "brush" => Some(Self::WatermarkBrush),
            "watermark_eraser" | "mask_eraser" | "eraser" => Some(Self::WatermarkEraser),
            "remove_bg_auto" | "rembg" => Some(Self::RemoveBgAuto),
            "hand" | "pan" => Some(Self::Hand),
            "zoom" => Some(Self::Zoom),
            _ => None,
        }
    }

    pub const fn icon(self) -> IconId {
        match self {
            Self::GeminiAuto => IconId::Wand,
            Self::WatermarkBrush => IconId::Brush,
            Self::WatermarkEraser => IconId::Eraser,
            Self::RemoveBgAuto => IconId::LayerMask,
            Self::Hand => IconId::Hand,
            Self::Zoom => IconId::ZoomIn,
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::GeminiAuto => "painter.ai_studio.tool.gemini",
            Self::WatermarkBrush => "painter.ai_studio.tool.watermark_brush",
            Self::WatermarkEraser => "painter.ai_studio.tool.watermark_eraser",
            Self::RemoveBgAuto => "painter.ai_studio.tool.remove_bg",
            Self::Hand => "painter.tool.hand",
            Self::Zoom => "painter.tool.zoom",
        }
    }

    pub const fn shortcut(self) -> Option<&'static str> {
        match self {
            Self::GeminiAuto => Some("G"),
            Self::WatermarkBrush => Some("B"),
            Self::WatermarkEraser => Some("E"),
            Self::RemoveBgAuto => Some("R"),
            Self::Hand => Some("H"),
            Self::Zoom => Some("Z"),
        }
    }

    pub const fn mode(self) -> Option<AiStudioMode> {
        match self {
            Self::GeminiAuto => Some(AiStudioMode::GeminiDewatermark),
            Self::WatermarkBrush | Self::WatermarkEraser => Some(AiStudioMode::WatermarkRemover),
            Self::RemoveBgAuto => Some(AiStudioMode::RemoveBackground),
            Self::Hand | Self::Zoom => None,
        }
    }

    pub const fn is_navigation(self) -> bool {
        matches!(self, Self::Hand | Self::Zoom)
    }

    pub const fn is_mask_brush(self) -> bool {
        matches!(self, Self::WatermarkBrush | Self::WatermarkEraser)
    }
}

/// How AI Studio commits its result back to the document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiOutputMode {
    #[default]
    ReplaceLayer,
    NewLayer,
    LayerMask,
}

impl AiOutputMode {
    pub const fn id(self) -> &'static str {
        match self {
            Self::ReplaceLayer => "replace_layer",
            Self::NewLayer => "new_layer",
            Self::LayerMask => "layer_mask",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "replace_layer" | "replace" => Some(Self::ReplaceLayer),
            "new_layer" | "new" => Some(Self::NewLayer),
            "layer_mask" | "mask" => Some(Self::LayerMask),
            _ => None,
        }
    }
}

/// Active interactive AI Studio session attached to one raster layer.
#[derive(Clone, Debug, PartialEq)]
pub struct AiStudioSession {
    pub doc_id: u64,
    pub layer_id: u64,
    pub doc_width: u32,
    pub doc_height: u32,
    pub source_rgba: Vec<u8>,
    pub preview_rgba: Vec<u8>,
    pub mask_alpha: Vec<u8>,
    undo_stack: Vec<Vec<u8>>,
    redo_stack: Vec<Vec<u8>>,
    pub active_mode: AiStudioMode,
    pub active_tool: AiStudioTool,
    pub gemini: GeminiDewatermarkParams,
    pub last_gemini_report: Option<GeminiDetectionReport>,
    pub watermark: WatermarkRemoveParams,
    pub last_repeat_matches: usize,
    pub selected_rembg_model: String,
    pub selected_inpaint_model: String,
    pub warmup_policy: photon_painter_ai_runtime::WarmupPolicy,
    pub last_rembg_matte: Option<Vec<u8>>,
    pub last_error: Option<String>,
    pub brush_size: f64,
    pub mask_opacity: f32,
    pub output_mode: AiOutputMode,
    pub view_mode: StudioViewMode,
    pub split_ratio: f32,
    pub live_preview: bool,
    pub left_collapsed: bool,
    pub right_collapsed: bool,
    pub maximized: bool,
    pub zoom_pct: f32,
    pub revision: u64,
}

impl AiStudioSession {
    pub fn new(doc_id: u64, layer_id: u64, doc_width: u32, doc_height: u32, source_rgba: Vec<u8>) -> Self {
        let preview_rgba = source_rgba.clone();
        let mask_len = (doc_width as usize).saturating_mul(doc_height as usize);
        let mut sess = Self {
            doc_id,
            layer_id,
            doc_width,
            doc_height,
            source_rgba,
            preview_rgba,
            mask_alpha: vec![0u8; mask_len],
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            active_mode: AiStudioMode::GeminiDewatermark,
            active_tool: AiStudioTool::GeminiAuto,
            gemini: GeminiDewatermarkParams::default(),
            last_gemini_report: None,
            watermark: WatermarkRemoveParams::default(),
            last_repeat_matches: 0,
            selected_rembg_model: "u2netp".to_string(),
            selected_inpaint_model: "migan-512".to_string(),
            warmup_policy: photon_painter_ai_runtime::WarmupPolicy::OnStudioOpen,
            last_rembg_matte: None,
            last_error: None,
            brush_size: 48.0,
            mask_opacity: 0.6,
            output_mode: AiOutputMode::ReplaceLayer,
            view_mode: StudioViewMode::Result,
            split_ratio: 0.5,
            live_preview: true,
            left_collapsed: false,
            right_collapsed: false,
            maximized: false,
            zoom_pct: 100.0,
            revision: 1,
        };
        let _ = sess.run_gemini_preview(false);
        sess
    }

    pub fn bounds(&self) -> PixelRect {
        PixelRect::new(0, 0, self.doc_width as i32, self.doc_height as i32)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn has_changes(&self) -> bool {
        self.preview_rgba != self.source_rgba
    }

    fn push_undo_snapshot(&mut self) {
        if self.undo_stack.len() >= MAX_LOCAL_UNDO {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(self.preview_rgba.clone());
        self.redo_stack.clear();
    }

    /// Runs Gemini Dewatermark from `source_rgba` into `preview_rgba`.
    pub fn run_gemini_preview(&mut self, record_undo: bool) -> PixelRect {
        if record_undo {
            self.push_undo_snapshot();
        }
        self.preview_rgba.copy_from_slice(&self.source_rgba);
        let (report, dirty) =
            apply_gemini_dewatermark_rgba8(&mut self.preview_rgba, self.doc_width, self.doc_height, self.gemini);
        self.last_gemini_report = Some(report);
        self.revision = self.revision.saturating_add(1);
        if dirty.is_empty() { self.bounds() } else { dirty }
    }

    /// Paints a mask dab at `(x, y)` for Watermark Remover, returning dirty rect.
    pub fn paint_mask_begin(&mut self, x: f64, y: f64) -> PixelRect {
        if !self.active_tool.is_mask_brush() {
            return PixelRect::EMPTY;
        }
        let erase = self.active_tool == AiStudioTool::WatermarkEraser;
        let dirty = paint_mask_dab(
            &mut self.mask_alpha,
            self.doc_width,
            self.doc_height,
            x,
            y,
            (self.brush_size * 0.5).max(1.0),
            erase,
        );
        if !dirty.is_empty() {
            if self.view_mode == StudioViewMode::Result {
                self.view_mode = StudioViewMode::MaskOverlay;
            }
            self.revision = self.revision.saturating_add(1);
        }
        dirty
    }

    /// Continues a mask stroke from `a` to `b`, returning dirty rect.
    pub fn paint_mask_continue(&mut self, a: [f64; 2], b: [f64; 2]) -> PixelRect {
        if !self.active_tool.is_mask_brush() {
            return PixelRect::EMPTY;
        }
        let erase = self.active_tool == AiStudioTool::WatermarkEraser;
        let dirty = paint_mask_segment(
            &mut self.mask_alpha,
            self.doc_width,
            self.doc_height,
            a,
            b,
            (self.brush_size * 0.5).max(1.0),
            erase,
        );
        if !dirty.is_empty() {
            self.revision = self.revision.saturating_add(1);
        }
        dirty
    }

    /// Runs built-in CPU Normal Watermark removal on the painted mask.
    pub fn run_watermark_remove(&mut self, record_undo: bool) -> PixelRect {
        if record_undo {
            self.push_undo_snapshot();
        }
        let dirty = apply_normal_watermark_remove_rgba8(
            &mut self.preview_rgba,
            self.doc_width,
            self.doc_height,
            &self.mask_alpha,
            self.watermark,
        );
        if !dirty.is_empty() {
            self.view_mode = StudioViewMode::Result;
            self.revision = self.revision.saturating_add(1);
        }
        dirty
    }

    /// Scans for repeating watermarks matching the currently painted mask template.
    pub fn find_repeating_watermarks(&mut self) -> (usize, PixelRect) {
        let (count, dirty) = find_repeating_watermark_matches(
            &self.preview_rgba,
            self.doc_width,
            self.doc_height,
            &mut self.mask_alpha,
            self.watermark.repeat_threshold,
        );
        self.last_repeat_matches = count;
        if !dirty.is_empty() {
            self.view_mode = StudioViewMode::MaskOverlay;
            self.revision = self.revision.saturating_add(1);
        }
        (count, dirty)
    }

    /// Returns the currently selected ONNX model ID for the active AI Studio mode (if any).
    pub fn active_model_id(&self) -> Option<&str> {
        match self.active_mode {
            AiStudioMode::RemoveBackground => Some(&self.selected_rembg_model),
            AiStudioMode::WatermarkRemover => Some(&self.selected_inpaint_model),
            AiStudioMode::GeminiDewatermark => None,
        }
    }

    /// Runs the active AI Studio mode using `runtime` when ONNX inference is selected.
    pub fn run_active_mode_with_runtime(
        &mut self,
        runtime: &photon_painter_ai_runtime::AiRuntimeManager,
        record_undo: bool,
    ) -> Result<PixelRect, String> {
        self.last_error = None;
        match self.active_mode {
            AiStudioMode::GeminiDewatermark => Ok(self.run_gemini_preview(record_undo)),
            AiStudioMode::WatermarkRemover => {
                if self.watermark.algorithm == WatermarkRemoveAlgorithm::AiOnnxInpaint {
                    if record_undo {
                        self.push_undo_snapshot();
                    }
                    match apply_ai_inpaint_crop_rgba8(
                        runtime,
                        &self.selected_inpaint_model,
                        &mut self.preview_rgba,
                        self.doc_width,
                        self.doc_height,
                        &self.mask_alpha,
                        self.watermark,
                    ) {
                        Ok(dirty) => {
                            if !dirty.is_empty() {
                                self.view_mode = StudioViewMode::Result;
                                self.revision = self.revision.saturating_add(1);
                            }
                            Ok(dirty)
                        }
                        Err(e) => {
                            if record_undo {
                                let _ = self.undo_stack.pop();
                            }
                            self.last_error = Some(e.clone());
                            self.revision = self.revision.saturating_add(1);
                            Err(e)
                        }
                    }
                } else {
                    Ok(self.run_watermark_remove(record_undo))
                }
            }
            AiStudioMode::RemoveBackground => {
                let matte = photon_painter_ai_runtime::run_rembg_rgba8(
                    runtime,
                    &self.selected_rembg_model,
                    &self.source_rgba,
                    self.doc_width,
                    self.doc_height,
                )
                .inspect_err(|e| {
                    self.last_error = Some(e.clone());
                    self.revision = self.revision.saturating_add(1);
                })?;
                if record_undo {
                    self.push_undo_snapshot();
                }
                self.preview_rgba.copy_from_slice(&self.source_rgba);
                for (px, &m) in self.preview_rgba.as_chunks_mut::<4>().0.iter_mut().zip(matte.iter()) {
                    let a = ((u16::from(px[3]) * u16::from(m)) / 255) as u8;
                    px[3] = a;
                }
                self.last_rembg_matte = Some(matte);
                self.view_mode = StudioViewMode::Result;
                self.revision = self.revision.saturating_add(1);
                Ok(self.bounds())
            }
        }
    }

    /// Runs the active AI Studio mode (`GeminiDewatermark` or `WatermarkRemover`).
    pub fn run_active_mode(&mut self, record_undo: bool) -> PixelRect {
        match self.active_mode {
            AiStudioMode::GeminiDewatermark => self.run_gemini_preview(record_undo),
            AiStudioMode::WatermarkRemover => self.run_watermark_remove(record_undo),
            AiStudioMode::RemoveBackground => PixelRect::EMPTY,
        }
    }

    /// Resets `preview_rgba` and mask back to `source_rgba`.
    pub fn reset_all(&mut self) -> PixelRect {
        self.push_undo_snapshot();
        self.preview_rgba.copy_from_slice(&self.source_rgba);
        self.mask_alpha.fill(0);
        self.gemini = GeminiDewatermarkParams::default();
        self.last_gemini_report = None;
        self.last_rembg_matte = None;
        self.last_error = None;
        self.revision = self.revision.saturating_add(1);
        self.bounds()
    }

    /// Clears the interactive mask buffer.
    pub fn clear_mask(&mut self) -> PixelRect {
        self.mask_alpha.fill(0);
        self.revision = self.revision.saturating_add(1);
        self.bounds()
    }

    pub fn undo(&mut self) -> Option<PixelRect> {
        let prev = self.undo_stack.pop()?;
        self.redo_stack.push(std::mem::replace(&mut self.preview_rgba, prev));
        self.revision = self.revision.saturating_add(1);
        Some(self.bounds())
    }

    pub fn redo(&mut self) -> Option<PixelRect> {
        let next = self.redo_stack.pop()?;
        self.undo_stack.push(std::mem::replace(&mut self.preview_rgba, next));
        self.revision = self.revision.saturating_add(1);
        Some(self.bounds())
    }

    /// Selects a tool and switches `active_mode` when the tool belongs to a mode.
    pub fn select_tool(&mut self, tool: AiStudioTool) {
        self.active_tool = tool;
        if let Some(mode) = tool.mode() {
            self.active_mode = mode;
        }
        self.revision = self.revision.saturating_add(1);
    }

    /// Applies a typed field change from [`StudioDialogEvent::FieldChanged`].
    /// Returns `true` when Gemini preview should be recomputed immediately.
    pub fn apply_field_value(&mut self, key: &str, val: &Value) -> bool {
        let mut recompute_gemini = false;
        match key {
            "gemini_size" => {
                if let Some(raw) = val.as_str()
                    && let Some(sz) = GeminiWatermarkSize::from_id(raw)
                {
                    self.gemini.size = sz;
                    recompute_gemini = true;
                }
            }
            "gemini_auto_detect" => {
                if let Some(b) = val.as_bool() {
                    self.gemini.auto_detect = b;
                    recompute_gemini = true;
                }
            }
            "gemini_force" => {
                if let Some(b) = val.as_bool() {
                    self.gemini.force = b;
                    recompute_gemini = true;
                }
            }
            "gemini_logo_value" => {
                if let Some(v) = val.as_f64() {
                    self.gemini.logo_value = (v as f32).clamp(128.0, 255.0);
                    recompute_gemini = true;
                }
            }
            "gemini_offset_x" => {
                if let Some(v) = val.as_f64() {
                    self.gemini.offset_x = (v.round() as i32).clamp(-64, 64);
                    recompute_gemini = true;
                }
            }
            "gemini_offset_y" => {
                if let Some(v) = val.as_f64() {
                    self.gemini.offset_y = (v.round() as i32).clamp(-64, 64);
                    recompute_gemini = true;
                }
            }
            "gemini_passes" => {
                if let Some(v) = val.as_f64() {
                    self.gemini.passes = (v.round() as i32).clamp(1, 3) as u8;
                    recompute_gemini = true;
                }
            }
            "brush_size" => {
                if let Some(v) = val.as_f64() {
                    self.brush_size = v.clamp(2.0, 1000.0);
                }
            }
            "wm_algorithm" => {
                if let Some(raw) = val.as_str()
                    && let Some(alg) = WatermarkRemoveAlgorithm::from_id(raw)
                {
                    self.watermark.algorithm = alg;
                }
            }
            "wm_dilate" => {
                if let Some(v) = val.as_f64() {
                    self.watermark.dilate_px = (v.round() as i32).clamp(0, 24) as u32;
                }
            }
            "wm_feather" => {
                if let Some(v) = val.as_f64() {
                    self.watermark.feather_px = (v.round() as i32).clamp(0, 24) as u32;
                }
            }
            "wm_patch_radius" => {
                if let Some(v) = val.as_f64() {
                    self.watermark.patch_radius = (v.round() as i32).clamp(2, 7) as u32;
                }
            }
            "wm_deblend_alpha" => {
                if let Some(v) = val.as_f64() {
                    self.watermark.deblend_alpha = (v as f32 / 100.0).clamp(0.05, 0.85);
                }
            }
            "wm_deblend_brightness" => {
                if let Some(v) = val.as_f64() {
                    self.watermark.deblend_brightness = (v as f32).clamp(0.0, 255.0);
                }
            }
            "wm_repeat_threshold" => {
                if let Some(v) = val.as_f64() {
                    self.watermark.repeat_threshold = (v as f32 / 100.0).clamp(0.45, 0.98);
                }
            }
            "rembg_model" => {
                if let Some(raw) = val.as_str() {
                    self.selected_rembg_model = raw.to_string();
                }
            }
            "inpaint_model" => {
                if let Some(raw) = val.as_str() {
                    self.selected_inpaint_model = raw.to_string();
                }
            }
            "warmup_policy" => {
                if let Some(raw) = val.as_str()
                    && let Some(p) = photon_painter_ai_runtime::WarmupPolicy::from_id(raw)
                {
                    self.warmup_policy = p;
                }
            }
            "output_mode" => {
                if let Some(raw) = val.as_str()
                    && let Some(m) = AiOutputMode::from_id(raw)
                {
                    self.output_mode = m;
                }
            }
            _ => {}
        }
        if recompute_gemini && self.active_mode == AiStudioMode::GeminiDewatermark {
            let _ = self.run_gemini_preview(false);
        } else {
            self.revision = self.revision.saturating_add(1);
        }
        recompute_gemini
    }

    /// Builds a pure `L1` [`StudioDialogState`] for the reusable 5-region `CanvasStudioDialog`.
    pub fn to_studio_dialog_state(&self) -> StudioDialogState {
        let mut st = StudioDialogState::new(
            3,
            "ai_studio",
            "AI Studio",
            Some("painter.ai_studio.title".to_string()),
            "painter.filter.aiStudio.apply",
        );
        st.cancel_command = Some("painter.filter.aiStudio.cancel".to_string());
        st.left_mode = StudioLeftMode::ToolRail;
        st.left_collapsed = self.left_collapsed;
        st.right_collapsed = self.right_collapsed;
        st.maximized = self.maximized;
        st.view_mode = self.view_mode;
        st.split_ratio = self.split_ratio;
        st.live_preview = self.live_preview;
        st.zoom_pct = self.zoom_pct;
        st.active_tool_id = self.active_tool.id().to_string();
        st.can_undo = self.can_undo();
        st.can_redo = self.can_redo();
        st.error = self.last_error.clone();

        st.tools = AiStudioTool::RAIL_TOOLS
            .iter()
            .map(|&tool| StudioToolItemSpec {
                id: tool.id().to_string(),
                icon: tool.icon(),
                label: tool.id().to_string(),
                label_key: Some(tool.label_key().to_string()),
                shortcut: tool.shortcut().map(str::to_string),
                active: tool == self.active_tool,
                enabled: true,
            })
            .collect();

        st.top_controls = match self.active_mode {
            AiStudioMode::GeminiDewatermark => vec![
                select_spec(
                    "gemini_size",
                    "painter.ai_studio.gemini.size",
                    vec![
                        opt("auto", "painter.ai_studio.gemini.size_auto"),
                        opt("small", "painter.ai_studio.gemini.size_small"),
                        opt("large", "painter.ai_studio.gemini.size_large"),
                    ],
                ),
                toggle_spec("gemini_force", "painter.ai_studio.gemini.force"),
                num_spec("gemini_logo_value", "painter.ai_studio.gemini.logo_value", 128.0, 255.0, 1.0),
            ],
            AiStudioMode::WatermarkRemover | AiStudioMode::RemoveBackground => {
                vec![num_spec("brush_size", "painter.ai_studio.brush_size", 2.0, 1000.0, 1.0)]
            }
        };

        st.sections = vec![
            StudioSectionSpec {
                id: "gemini".to_string(),
                title: "Gemini Dewatermark".to_string(),
                title_key: Some("painter.ai_studio.section.gemini".to_string()),
                expanded: self.active_mode == AiStudioMode::GeminiDewatermark,
                fields: vec![
                    select_spec(
                        "gemini_size",
                        "painter.ai_studio.gemini.size",
                        vec![
                            opt("auto", "painter.ai_studio.gemini.size_auto"),
                            opt("small", "painter.ai_studio.gemini.size_small"),
                            opt("large", "painter.ai_studio.gemini.size_large"),
                        ],
                    ),
                    toggle_spec("gemini_auto_detect", "painter.ai_studio.gemini.auto_detect"),
                    toggle_spec("gemini_force", "painter.ai_studio.gemini.force"),
                    num_spec("gemini_logo_value", "painter.ai_studio.gemini.logo_value", 128.0, 255.0, 1.0),
                    num_spec("gemini_offset_x", "painter.ai_studio.gemini.offset_x", -64.0, 64.0, 1.0),
                    num_spec("gemini_offset_y", "painter.ai_studio.gemini.offset_y", -64.0, 64.0, 1.0),
                    num_spec("gemini_passes", "painter.ai_studio.gemini.passes", 1.0, 3.0, 1.0),
                ],
            },
            StudioSectionSpec {
                id: "watermark".to_string(),
                title: "Normal Watermark Remover".to_string(),
                title_key: Some("painter.ai_studio.section.watermark".to_string()),
                expanded: self.active_mode == AiStudioMode::WatermarkRemover,
                fields: vec![
                    select_spec(
                        "wm_algorithm",
                        "painter.ai_studio.wm.algorithm",
                        vec![
                            opt("inpaint_patch", "painter.ai_studio.wm.alg_inpaint"),
                            opt("semi_transparent_deblend", "painter.ai_studio.wm.alg_deblend"),
                            opt("ai_onnx_inpaint", "painter.ai_studio.wm.alg_ai_inpaint"),
                        ],
                    ),
                    num_spec("brush_size", "painter.ai_studio.brush_size", 2.0, 1000.0, 1.0),
                    num_spec("wm_dilate", "painter.ai_studio.wm.dilate", 0.0, 24.0, 1.0),
                    num_spec("wm_feather", "painter.ai_studio.wm.feather", 0.0, 24.0, 1.0),
                    num_spec("wm_patch_radius", "painter.ai_studio.wm.patch_radius", 2.0, 7.0, 1.0),
                    num_spec("wm_deblend_alpha", "painter.ai_studio.wm.deblend_alpha", 5.0, 85.0, 1.0),
                    num_spec("wm_deblend_brightness", "painter.ai_studio.wm.deblend_brightness", 0.0, 255.0, 1.0),
                    num_spec("wm_repeat_threshold", "painter.ai_studio.wm.repeat_threshold", 45.0, 98.0, 1.0),
                ],
            },
            StudioSectionSpec {
                id: "rembg".to_string(),
                title: "Remove Background (rembg)".to_string(),
                title_key: Some("painter.ai_studio.section.rembg".to_string()),
                expanded: self.active_mode == AiStudioMode::RemoveBackground,
                fields: vec![
                    select_spec(
                        "rembg_model",
                        "painter.ai_studio.rembg.model",
                        vec![
                            opt("u2netp", "painter.ai_studio.model.u2netp"),
                            opt("silueta", "painter.ai_studio.model.silueta"),
                            opt("u2net", "painter.ai_studio.model.u2net"),
                            opt("isnet-general-use", "painter.ai_studio.model.isnet_general"),
                            opt("isnet-anime", "painter.ai_studio.model.isnet_anime"),
                            opt("birefnet-general-lite", "painter.ai_studio.model.birefnet_lite"),
                        ],
                    ),
                    select_spec(
                        "inpaint_model",
                        "painter.ai_studio.inpaint.model",
                        vec![
                            opt("migan-512", "painter.ai_studio.model.migan_512"),
                            opt("lama-512", "painter.ai_studio.model.lama_512"),
                        ],
                    ),
                    select_spec(
                        "warmup_policy",
                        "painter.ai_studio.warmup.policy",
                        vec![
                            opt("on_studio_open", "painter.ai_studio.warmup.on_studio_open"),
                            opt("idle_after_startup", "painter.ai_studio.warmup.idle_after_startup"),
                            opt("on_demand", "painter.ai_studio.warmup.on_demand"),
                        ],
                    ),
                ],
            },
            StudioSectionSpec {
                id: "output".to_string(),
                title: "Output".to_string(),
                title_key: Some("painter.ai_studio.section.output".to_string()),
                expanded: true,
                fields: vec![select_spec(
                    "output_mode",
                    "painter.ai_studio.output_mode",
                    vec![
                        opt("replace_layer", "painter.ai_studio.output.replace_layer"),
                        opt("new_layer", "painter.ai_studio.output.new_layer"),
                        opt("layer_mask", "painter.ai_studio.output.layer_mask"),
                    ],
                )],
            },
        ];

        let mut fields = BTreeMap::new();
        fields.insert("gemini_size".to_string(), json!(self.gemini.size.id()));
        fields.insert("gemini_auto_detect".to_string(), Value::Bool(self.gemini.auto_detect));
        fields.insert("gemini_force".to_string(), Value::Bool(self.gemini.force));
        fields.insert("gemini_logo_value".to_string(), json!(f64::from(self.gemini.logo_value)));
        fields.insert("gemini_offset_x".to_string(), json!(self.gemini.offset_x as f64));
        fields.insert("gemini_offset_y".to_string(), json!(self.gemini.offset_y as f64));
        fields.insert("gemini_passes".to_string(), json!(self.gemini.passes as f64));
        fields.insert("brush_size".to_string(), json!(self.brush_size));
        fields.insert("wm_algorithm".to_string(), json!(self.watermark.algorithm.id()));
        fields.insert("wm_dilate".to_string(), json!(self.watermark.dilate_px as f64));
        fields.insert("wm_feather".to_string(), json!(self.watermark.feather_px as f64));
        fields.insert("wm_patch_radius".to_string(), json!(self.watermark.patch_radius as f64));
        fields.insert("wm_deblend_alpha".to_string(), json!((self.watermark.deblend_alpha * 100.0).round()));
        fields.insert("wm_deblend_brightness".to_string(), json!(f64::from(self.watermark.deblend_brightness)));
        fields.insert("wm_repeat_threshold".to_string(), json!((self.watermark.repeat_threshold * 100.0).round()));
        fields.insert("rembg_model".to_string(), json!(self.selected_rembg_model));
        fields.insert("inpaint_model".to_string(), json!(self.selected_inpaint_model));
        fields.insert("warmup_policy".to_string(), json!(self.warmup_policy.id()));
        fields.insert("output_mode".to_string(), json!(self.output_mode.id()));
        st.fields = fields;
        st
    }
}

fn num_spec(key: &str, label_key: &str, min: f64, max: f64, step: f64) -> DialogFieldSpec {
    DialogFieldSpec {
        key: key.to_string(),
        label: key.to_string(),
        label_key: Some(label_key.to_string()),
        kind: DialogFieldKind::Number { min, max, step },
        disabled: false,
    }
}

fn toggle_spec(key: &str, label_key: &str) -> DialogFieldSpec {
    DialogFieldSpec {
        key: key.to_string(),
        label: key.to_string(),
        label_key: Some(label_key.to_string()),
        kind: DialogFieldKind::Toggle,
        disabled: false,
    }
}

fn select_spec(key: &str, label_key: &str, options: Vec<DialogChoice>) -> DialogFieldSpec {
    DialogFieldSpec {
        key: key.to_string(),
        label: key.to_string(),
        label_key: Some(label_key.to_string()),
        kind: DialogFieldKind::LocalizedSelect { options },
        disabled: false,
    }
}

fn opt(value: &str, label_key: &str) -> DialogChoice {
    DialogChoice { value: value.to_string(), label: label_key.to_string() }
}

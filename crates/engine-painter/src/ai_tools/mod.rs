//! Non-destructive single-purpose AI tool sessions (`L2`, zero GUI).
//!
//! Each [`AiStudioSession`] is locked to one [`AiStudioMode`] (`GeminiDewatermark`,
//! `WatermarkRemover`, or `RemoveBackground`) and projects into [`StudioDialogState`] for the
//! shared `CanvasStudioDialog` shell with lazy buffers and local 32-step undo/redo.

mod gemini;
mod rembg;
pub mod types;
mod watermark;

use std::collections::BTreeMap;

use photon_painter_engine_ui::{StudioDialogState, StudioLeftMode, StudioToolItemSpec, StudioViewMode};
use serde_json::{Value, json};

pub use self::types::{AiOutputMode, AiStudioMode, AiStudioTool};
use crate::gemini_dewatermark::{GeminiDetectionReport, GeminiDewatermarkParams, apply_gemini_dewatermark_rgba8};
use crate::geom::PixelRect;
use crate::watermark_remover::{
    WatermarkRemoveAlgorithm, WatermarkRemoveParams, apply_ai_inpaint_crop_rgba8, apply_normal_watermark_remove_rgba8,
    find_repeating_watermark_matches, paint_mask_dab, paint_mask_segment,
};

const MAX_LOCAL_UNDO: usize = 32;

/// Active interactive AI tool session attached to one raster layer.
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
    /// Creates a session defaulting to [`AiStudioMode::GeminiDewatermark`].
    pub fn new(doc_id: u64, layer_id: u64, doc_width: u32, doc_height: u32, source_rgba: Vec<u8>) -> Self {
        Self::new_for_mode(AiStudioMode::GeminiDewatermark, doc_id, layer_id, doc_width, doc_height, source_rgba)
    }

    /// Creates a session locked to `mode` with lazy buffers and mode-appropriate defaults.
    pub fn new_for_mode(
        mode: AiStudioMode,
        doc_id: u64,
        layer_id: u64,
        doc_width: u32,
        doc_height: u32,
        source_rgba: Vec<u8>,
    ) -> Self {
        let preview_rgba = source_rgba.clone();
        let mask_alpha = if mode.uses_mask() {
            vec![0u8; (doc_width as usize).saturating_mul(doc_height as usize)]
        } else {
            Vec::new()
        };
        let mut sess = Self {
            doc_id,
            layer_id,
            doc_width,
            doc_height,
            source_rgba,
            preview_rgba,
            mask_alpha,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            active_mode: mode,
            active_tool: mode.default_tool(),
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
            output_mode: mode.default_output_mode(),
            view_mode: StudioViewMode::Result,
            split_ratio: 0.5,
            live_preview: true,
            left_collapsed: mode.default_left_collapsed(),
            right_collapsed: false,
            maximized: false,
            zoom_pct: 100.0,
            revision: 1,
        };
        if mode == AiStudioMode::GeminiDewatermark {
            let _ = sess.run_gemini_preview(false);
        }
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

    pub fn has_mask(&self) -> bool {
        self.mask_alpha.iter().any(|&a| a > 0)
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
        if !self.active_tool.is_mask_brush() || self.mask_alpha.is_empty() {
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
            self.live_preview = true;
            if self.view_mode == StudioViewMode::Result {
                self.view_mode = StudioViewMode::MaskOverlay;
            }
            self.revision = self.revision.saturating_add(1);
        }
        dirty
    }

    /// Continues a mask stroke from `a` to `b`, returning dirty rect.
    pub fn paint_mask_continue(&mut self, a: [f64; 2], b: [f64; 2]) -> PixelRect {
        if !self.active_tool.is_mask_brush() || self.mask_alpha.is_empty() {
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
        if !self.has_mask() {
            return PixelRect::EMPTY;
        }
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
        if dirty.is_empty() {
            if record_undo {
                let _ = self.undo_stack.pop();
            }
        } else {
            self.view_mode = StudioViewMode::Result;
            self.revision = self.revision.saturating_add(1);
        }
        dirty
    }

    /// Scans for repeating watermarks matching the currently painted mask template.
    pub fn find_repeating_watermarks(&mut self) -> (usize, PixelRect) {
        if self.mask_alpha.is_empty() {
            return (0, PixelRect::EMPTY);
        }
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

    /// Returns the active ONNX model ID for this dialog when ONNX inference is selected.
    pub fn active_model_id(&self) -> Option<&str> {
        match self.active_mode {
            AiStudioMode::RemoveBackground => Some(&self.selected_rembg_model),
            AiStudioMode::WatermarkRemover if self.watermark.algorithm == WatermarkRemoveAlgorithm::AiOnnxInpaint => {
                Some(&self.selected_inpaint_model)
            }
            AiStudioMode::GeminiDewatermark | AiStudioMode::WatermarkRemover => None,
        }
    }

    /// Runs the active mode using `runtime` when ONNX inference is selected.
    pub fn run_active_mode_with_runtime(
        &mut self,
        runtime: &photon_painter_ai_runtime::AiRuntimeManager,
        record_undo: bool,
    ) -> Result<PixelRect, String> {
        self.last_error = None;
        match self.active_mode {
            AiStudioMode::GeminiDewatermark => Ok(self.run_gemini_preview(record_undo)),
            AiStudioMode::WatermarkRemover => self.run_watermark_with_runtime(runtime, record_undo),
            AiStudioMode::RemoveBackground => self.run_rembg_with_runtime(runtime, record_undo),
        }
    }

    fn run_watermark_with_runtime(
        &mut self,
        runtime: &photon_painter_ai_runtime::AiRuntimeManager,
        record_undo: bool,
    ) -> Result<PixelRect, String> {
        if self.watermark.algorithm != WatermarkRemoveAlgorithm::AiOnnxInpaint {
            return Ok(self.run_watermark_remove(record_undo));
        }
        if !self.has_mask() {
            return Ok(PixelRect::EMPTY);
        }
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
    }

    fn run_rembg_with_runtime(
        &mut self,
        runtime: &photon_painter_ai_runtime::AiRuntimeManager,
        record_undo: bool,
    ) -> Result<PixelRect, String> {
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
            px[3] = ((u16::from(px[3]) * u16::from(m)) / 255) as u8;
        }
        self.last_rembg_matte = Some(matte);
        self.view_mode = StudioViewMode::Result;
        self.revision = self.revision.saturating_add(1);
        Ok(self.bounds())
    }

    /// Runs the active mode without an ONNX runtime (`GeminiDewatermark` or CPU `WatermarkRemover`).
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
        if self.active_mode == AiStudioMode::GeminiDewatermark {
            let _ = self.run_gemini_preview(false);
        } else {
            self.revision = self.revision.saturating_add(1);
        }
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

    /// Selects `tool` if it belongs to [`Self::active_mode`]; ignores cross-mode tools.
    pub fn select_tool(&mut self, tool: AiStudioTool) -> bool {
        if !self.active_mode.allows_tool(tool) {
            return false;
        }
        self.active_tool = tool;
        self.revision = self.revision.saturating_add(1);
        true
    }

    /// Applies a typed field change scoped to [`Self::active_mode`].
    /// Returns `true` when Gemini preview was recomputed.
    pub fn apply_field_value(&mut self, key: &str, val: &Value) -> bool {
        if key == "output_mode" {
            if let Some(m) = val.as_str().and_then(AiOutputMode::from_id)
                && self.active_mode.allows_output_mode(m)
            {
                self.output_mode = m;
                self.revision = self.revision.saturating_add(1);
            }
            return false;
        }
        if key == "warmup_policy" {
            if let Some(p) = val.as_str().and_then(photon_painter_ai_runtime::WarmupPolicy::from_id) {
                self.warmup_policy = p;
                self.revision = self.revision.saturating_add(1);
            }
            return false;
        }
        match self.active_mode {
            AiStudioMode::GeminiDewatermark => {
                if gemini::apply_field(&mut self.gemini, key, val) {
                    let _ = self.run_gemini_preview(false);
                    return true;
                }
            }
            AiStudioMode::WatermarkRemover => {
                if watermark::apply_field(
                    &mut self.watermark,
                    &mut self.brush_size,
                    &mut self.selected_inpaint_model,
                    key,
                    val,
                ) {
                    self.revision = self.revision.saturating_add(1);
                }
            }
            AiStudioMode::RemoveBackground => {
                if rembg::apply_field(&mut self.selected_rembg_model, key, val) {
                    self.revision = self.revision.saturating_add(1);
                }
            }
        }
        false
    }

    /// Builds a pure `L1` [`StudioDialogState`] strictly scoped to [`Self::active_mode`].
    pub fn to_studio_dialog_state(&self) -> StudioDialogState {
        let mut st = StudioDialogState::new(
            self.active_mode.dialog_num_id(),
            self.active_mode.dialog_kind(),
            self.active_mode.title(),
            Some(self.active_mode.title_key().to_string()),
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
        st.can_apply = self.has_changes();
        st.error = self.last_error.clone();

        st.tools = self
            .active_mode
            .rail_tools()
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

        let mut fields = BTreeMap::new();
        let (top_controls, main_section) = match self.active_mode {
            AiStudioMode::GeminiDewatermark => {
                gemini::insert_fields(&self.gemini, &mut fields);
                (gemini::top_controls(), gemini::section())
            }
            AiStudioMode::WatermarkRemover => {
                watermark::insert_fields(&self.watermark, self.brush_size, &self.selected_inpaint_model, &mut fields);
                (watermark::top_controls(), watermark::section(&self.watermark))
            }
            AiStudioMode::RemoveBackground => {
                rembg::insert_fields(&self.selected_rembg_model, &mut fields);
                (rembg::top_controls(), rembg::section())
            }
        };
        fields.insert("output_mode".to_string(), json!(self.output_mode.id()));
        st.top_controls = top_controls;
        st.sections = vec![main_section, types::output_section(self.active_mode)];
        st.fields = fields;
        st
    }
}

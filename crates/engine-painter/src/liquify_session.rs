//! Non-destructive interactive Liquify Studio session (`L2`, zero GUI).
//!
//! Holds the live displacement field, local undo/redo stack, tool/brush parameters, and
//! projects itself directly into [`StudioDialogState`] for the reusable 5-region `CanvasStudioDialog`.

use std::collections::BTreeMap;

use photon_painter_engine_ui::{
    DialogFieldKind, DialogFieldSpec, StudioDialogState, StudioLeftMode, StudioSectionSpec, StudioToolItemSpec,
    StudioViewMode,
};
use serde_json::{Value, json};

use crate::dirty_tiles::DIRTY_TILE_SIZE;
use crate::geom::PixelRect;
use crate::liquify::{LiquifyField, LiquifyStroke, LiquifyTool, auto_cell, render_liquify_region_rgba8};

const MAX_LOCAL_UNDO: usize = 32;

/// Active interactive Liquify Studio session attached to one raster layer.
#[derive(Clone, Debug, PartialEq)]
pub struct LiquifySession {
    pub doc_id: u64,
    pub layer_id: u64,
    pub doc_width: u32,
    pub doc_height: u32,
    pub source_rgba: Vec<u8>,
    pub preview_rgba: Vec<u8>,
    pub field: LiquifyField,
    undo_stack: Vec<LiquifyField>,
    redo_stack: Vec<LiquifyField>,
    pub active_tool: LiquifyTool,
    pub brush_size: f64,
    pub brush_density: f64,
    pub brush_pressure: f64,
    pub brush_rate: f64,
    pub reconstruct_amount: f64,
    pub show_mask: bool,
    pub mask_opacity: f32,
    pub view_mode: StudioViewMode,
    pub split_ratio: f32,
    pub live_preview: bool,
    pub left_collapsed: bool,
    pub right_collapsed: bool,
    pub maximized: bool,
    pub zoom_pct: f32,
    pub revision: u64,
    stroke_snapshot_pushed: bool,
}

impl LiquifySession {
    pub fn new(doc_id: u64, layer_id: u64, doc_width: u32, doc_height: u32, source_rgba: Vec<u8>) -> Self {
        let bounds = PixelRect::new(0, 0, doc_width as i32, doc_height as i32);
        let cell = auto_cell(bounds);
        let preview_rgba = source_rgba.clone();
        Self {
            doc_id,
            layer_id,
            doc_width,
            doc_height,
            source_rgba,
            preview_rgba,
            field: LiquifyField::new(bounds, cell),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            active_tool: LiquifyTool::ForwardWarp,
            brush_size: 100.0,
            brush_density: 50.0,
            brush_pressure: 100.0,
            brush_rate: 80.0,
            reconstruct_amount: 100.0,
            show_mask: true,
            mask_opacity: 0.65,
            view_mode: StudioViewMode::Result,
            split_ratio: 0.5,
            live_preview: true,
            left_collapsed: false,
            right_collapsed: false,
            maximized: false,
            zoom_pct: 100.0,
            revision: 1,
            stroke_snapshot_pushed: false,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    fn push_undo_snapshot(&mut self) {
        if self.undo_stack.len() >= MAX_LOCAL_UNDO {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(self.field.clone());
        self.redo_stack.clear();
    }

    pub fn current_stroke_template(&self, alt_held: bool) -> LiquifyStroke {
        let tool =
            if alt_held && self.active_tool == LiquifyTool::TwirlCw { LiquifyTool::TwirlCcw } else { self.active_tool };
        LiquifyStroke {
            tool,
            size: self.brush_size.clamp(1.0, 4000.0),
            density: self.brush_density.clamp(0.0, 100.0),
            pressure: self.brush_pressure.clamp(1.0, 100.0),
            rate: self.brush_rate.clamp(1.0, 100.0),
            points: Vec::new(),
            amount: None,
        }
    }

    /// Starts an interactive brush stroke at `pt` (`[x, y, pressure]`), returning the dirty rect.
    pub fn begin_stroke(&mut self, pt: [f64; 3], alt_held: bool) -> PixelRect {
        if self.active_tool.is_navigation() || self.active_tool.is_global() {
            return PixelRect::EMPTY;
        }
        self.push_undo_snapshot();
        self.stroke_snapshot_pushed = true;
        let stroke = self.current_stroke_template(alt_held);
        let dirty = self.field.stroke_begin(&stroke, pt);
        if !dirty.is_empty() && !stroke.tool.edits_mask() {
            render_liquify_region_rgba8(
                &self.source_rgba,
                self.doc_width,
                self.doc_height,
                &self.field,
                dirty,
                &mut self.preview_rgba,
            );
        }
        if !dirty.is_empty() {
            self.revision = self.revision.saturating_add(1);
        }
        dirty
    }

    /// Continues an interactive brush stroke from `a` to `b` (`ms` elapsed), returning the dirty rect.
    pub fn continue_stroke(&mut self, a: [f64; 3], b: [f64; 3], ms: f64, alt_held: bool) -> PixelRect {
        if self.active_tool.is_navigation() || self.active_tool.is_global() {
            return PixelRect::EMPTY;
        }
        let stroke = self.current_stroke_template(alt_held);
        let dirty = self.field.stroke_segment_live(&stroke, a, b, ms);
        if !dirty.is_empty() && !stroke.tool.edits_mask() {
            render_liquify_region_rgba8(
                &self.source_rgba,
                self.doc_width,
                self.doc_height,
                &self.field,
                dirty,
                &mut self.preview_rgba,
            );
        }
        if !dirty.is_empty() {
            self.revision = self.revision.saturating_add(1);
        }
        dirty
    }

    pub fn end_stroke(&mut self) {
        self.field.finish_stroke();
        self.stroke_snapshot_pushed = false;
    }

    /// Replays a complete [`LiquifyStroke`] (used by CLI/headless commands and global actions).
    pub fn apply_stroke(&mut self, stroke: &LiquifyStroke) -> PixelRect {
        self.push_undo_snapshot();
        let dirty = self.field.apply_stroke(stroke);
        if !dirty.is_empty() && !stroke.tool.edits_mask() {
            render_liquify_region_rgba8(
                &self.source_rgba,
                self.doc_width,
                self.doc_height,
                &self.field,
                dirty,
                &mut self.preview_rgba,
            );
        }
        if !dirty.is_empty() {
            self.revision = self.revision.saturating_add(1);
        }
        dirty
    }

    /// Runs a whole-field operation (`ReconstructAll`, `FreezeAll`, `ThawAll`, `InvertFreeze`).
    pub fn apply_global(&mut self, tool: LiquifyTool, amount: Option<f64>) -> PixelRect {
        let mut s = LiquifyStroke::new(tool, 1.0);
        s.amount = amount.or(Some(self.reconstruct_amount));
        self.apply_stroke(&s)
    }

    /// Resets the entire displacement field and freeze mask back to identity.
    pub fn reset_all(&mut self) -> PixelRect {
        self.push_undo_snapshot();
        self.field = LiquifyField::new(self.field.bounds, self.field.cell);
        self.preview_rgba.copy_from_slice(&self.source_rgba);
        self.revision = self.revision.saturating_add(1);
        self.field.bounds
    }

    /// Steps one entry backward in the local Liquify undo stack.
    pub fn undo(&mut self) -> Option<PixelRect> {
        let prev = self.undo_stack.pop()?;
        self.redo_stack.push(self.field.clone());
        self.field = prev;
        self.rebuild_full_preview();
        Some(self.field.bounds)
    }

    /// Steps one entry forward in the local Liquify redo stack.
    pub fn redo(&mut self) -> Option<PixelRect> {
        let next = self.redo_stack.pop()?;
        self.undo_stack.push(self.field.clone());
        self.field = next;
        self.rebuild_full_preview();
        Some(self.field.bounds)
    }

    pub fn rebuild_full_preview(&mut self) {
        render_liquify_region_rgba8(
            &self.source_rgba,
            self.doc_width,
            self.doc_height,
            &self.field,
            self.field.bounds,
            &mut self.preview_rgba,
        );
        self.revision = self.revision.saturating_add(1);
    }

    /// Returns inclusive tile coordinates `(tx0..=tx1, ty0..=ty1)` covering `dirty`.
    pub fn tile_range_for_rect(&self, dirty: PixelRect) -> Option<(i32, i32, i32, i32)> {
        let clipped = dirty.intersect(&self.field.bounds);
        if clipped.is_empty() {
            return None;
        }
        let ts = DIRTY_TILE_SIZE as i32;
        Some((clipped.x0 / ts, (clipped.x1 - 1) / ts, clipped.y0 / ts, (clipped.y1 - 1) / ts))
    }

    /// Applies a typed field change from [`StudioDialogEvent::FieldChanged`].
    pub fn apply_field_value(&mut self, key: &str, val: &Value) {
        match key {
            "size" => {
                if let Some(v) = val.as_f64() {
                    self.brush_size = v.clamp(1.0, 2000.0);
                }
            }
            "density" => {
                if let Some(v) = val.as_f64() {
                    self.brush_density = v.clamp(0.0, 100.0);
                }
            }
            "pressure" => {
                if let Some(v) = val.as_f64() {
                    self.brush_pressure = v.clamp(1.0, 100.0);
                }
            }
            "rate" => {
                if let Some(v) = val.as_f64() {
                    self.brush_rate = v.clamp(1.0, 100.0);
                }
            }
            "reconstruct_amount" => {
                if let Some(v) = val.as_f64() {
                    self.reconstruct_amount = v.clamp(0.0, 100.0);
                }
            }
            "show_mask" => {
                if let Some(b) = val.as_bool() {
                    self.show_mask = b;
                    if b && self.view_mode == StudioViewMode::Result && self.field.has_freeze_mask() {
                        self.view_mode = StudioViewMode::MaskOverlay;
                    } else if !b && self.view_mode == StudioViewMode::MaskOverlay {
                        self.view_mode = StudioViewMode::Result;
                    }
                }
            }
            "mask_opacity" => {
                if let Some(v) = val.as_f64() {
                    self.mask_opacity = (v as f32 / 100.0).clamp(0.05, 1.0);
                }
            }
            _ => {}
        }
    }

    /// Builds a pure `L1` [`StudioDialogState`] for the reusable 5-region `CanvasStudioDialog`.
    pub fn to_studio_dialog_state(&self) -> StudioDialogState {
        let mut st = StudioDialogState::new(
            1,
            "liquify",
            "Liquify",
            Some("painter.liquify.title".to_string()),
            "painter.filter.liquify.apply",
        );
        st.cancel_command = Some("painter.filter.liquify.cancel".to_string());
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

        st.tools = LiquifyTool::RAIL_TOOLS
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

        st.top_controls = vec![
            num_spec("size", "painter.liquify.brush_size", 1.0, 2000.0, 1.0),
            num_spec("density", "painter.liquify.brush_density", 0.0, 100.0, 1.0),
            num_spec("pressure", "painter.liquify.brush_pressure", 1.0, 100.0, 1.0),
            num_spec("rate", "painter.liquify.brush_rate", 1.0, 100.0, 1.0),
            toggle_spec("show_mask", "painter.liquify.show_mask"),
        ];

        st.sections = vec![
            StudioSectionSpec {
                id: "brush".to_string(),
                title: "Brush Tool Options".to_string(),
                title_key: Some("painter.liquify.section.brush".to_string()),
                expanded: true,
                fields: vec![
                    num_spec("size", "painter.liquify.brush_size", 1.0, 2000.0, 1.0),
                    num_spec("density", "painter.liquify.brush_density", 0.0, 100.0, 1.0),
                    num_spec("pressure", "painter.liquify.brush_pressure", 1.0, 100.0, 1.0),
                    num_spec("rate", "painter.liquify.brush_rate", 1.0, 100.0, 1.0),
                ],
            },
            StudioSectionSpec {
                id: "reconstruct".to_string(),
                title: "Reconstruct".to_string(),
                title_key: Some("painter.liquify.section.reconstruct".to_string()),
                expanded: true,
                fields: vec![num_spec("reconstruct_amount", "painter.liquify.reconstruct_amount", 0.0, 100.0, 1.0)],
            },
            StudioSectionSpec {
                id: "mask".to_string(),
                title: "Mask Options".to_string(),
                title_key: Some("painter.liquify.section.mask".to_string()),
                expanded: true,
                fields: vec![
                    toggle_spec("show_mask", "painter.liquify.show_mask"),
                    num_spec("mask_opacity", "painter.liquify.mask_opacity", 5.0, 100.0, 1.0),
                ],
            },
        ];

        let mut fields = BTreeMap::new();
        fields.insert("size".to_string(), json!(self.brush_size));
        fields.insert("density".to_string(), json!(self.brush_density));
        fields.insert("pressure".to_string(), json!(self.brush_pressure));
        fields.insert("rate".to_string(), json!(self.brush_rate));
        fields.insert("reconstruct_amount".to_string(), json!(self.reconstruct_amount));
        fields.insert("show_mask".to_string(), Value::Bool(self.show_mask));
        fields.insert("mask_opacity".to_string(), json!((self.mask_opacity * 100.0).round()));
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

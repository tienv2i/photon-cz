//! Interactive Camera Raw / Raw Develop Studio session (`L2`, zero GUI).
//!
//! Manages non-destructive global parameters, built-in presets, local adjustment masks,
//! live RGB histogram, local undo/redo, and projects directly into [`StudioDialogState`].

use std::collections::BTreeMap;

use photon_painter_engine_ui::{
    DialogChoice, DialogFieldKind, DialogFieldSpec, StudioDialogState, StudioLeftMode, StudioSectionSpec,
    StudioViewMode,
};
use serde_json::{Value, json};

use crate::camera_raw::{
    CameraRawMask, CameraRawParams, CameraRawPreset, LocalMaskKind, compute_rgba8_histogram,
    compute_white_balance_from_pixel, render_camera_raw_region_rgba8,
};
use crate::filters::RgbHistogram256;
use crate::geom::PixelRect;

const MAX_LOCAL_UNDO: usize = 32;

/// Interactive tool active inside Camera Raw Studio's top toolbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraRawTool {
    #[default]
    Adjust,
    WhiteBalance,
    MaskBrushAdd,
    MaskBrushSub,
    Hand,
    Zoom,
}

impl CameraRawTool {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Adjust => "adjust",
            Self::WhiteBalance => "white_balance",
            Self::MaskBrushAdd => "mask_brush_add",
            Self::MaskBrushSub => "mask_brush_sub",
            Self::Hand => "hand",
            Self::Zoom => "zoom",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "adjust" => Some(Self::Adjust),
            "white_balance" | "wb" => Some(Self::WhiteBalance),
            "mask_brush_add" | "brush_add" => Some(Self::MaskBrushAdd),
            "mask_brush_sub" | "brush_sub" => Some(Self::MaskBrushSub),
            "hand" => Some(Self::Hand),
            "zoom" => Some(Self::Zoom),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct CameraRawSnapshot {
    params: CameraRawParams,
    masks: Vec<CameraRawMask>,
    active_mask_id: Option<u64>,
}

/// Active interactive Camera Raw Studio session bound to one raster layer.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraRawSession {
    pub doc_id: u64,
    pub layer_id: u64,
    pub doc_width: u32,
    pub doc_height: u32,
    pub source_rgba: Vec<u8>,
    pub preview_rgba: Vec<u8>,
    pub params: CameraRawParams,
    pub active_preset_id: Option<String>,
    pub masks: Vec<CameraRawMask>,
    pub active_mask_id: Option<u64>,
    pub active_tool: CameraRawTool,
    pub brush_size: f64,
    pub brush_feather: f64,
    pub brush_flow: f64,
    pub histogram: RgbHistogram256,
    pub view_mode: StudioViewMode,
    pub split_ratio: f32,
    pub live_preview: bool,
    pub left_collapsed: bool,
    pub right_collapsed: bool,
    pub maximized: bool,
    pub zoom_pct: f32,
    pub revision: u64,
    next_mask_id: u64,
    undo_stack: Vec<CameraRawSnapshot>,
    redo_stack: Vec<CameraRawSnapshot>,
}

impl CameraRawSession {
    pub fn new(doc_id: u64, layer_id: u64, doc_width: u32, doc_height: u32, source_rgba: Vec<u8>) -> Self {
        let histogram = compute_rgba8_histogram(&source_rgba);
        let preview_rgba = source_rgba.clone();
        Self {
            doc_id,
            layer_id,
            doc_width,
            doc_height,
            source_rgba,
            preview_rgba,
            params: CameraRawParams::default(),
            active_preset_id: Some(CameraRawPreset::Default.id().to_string()),
            masks: Vec::new(),
            active_mask_id: None,
            active_tool: CameraRawTool::Adjust,
            brush_size: 120.0,
            brush_feather: 50.0,
            brush_flow: 80.0,
            histogram,
            view_mode: StudioViewMode::Result,
            split_ratio: 0.5,
            live_preview: true,
            left_collapsed: false,
            right_collapsed: false,
            maximized: false,
            zoom_pct: 100.0,
            revision: 1,
            next_mask_id: 1,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    pub fn full_rect(&self) -> PixelRect {
        PixelRect::new(0, 0, self.doc_width as i32, self.doc_height as i32)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn active_mask(&self) -> Option<&CameraRawMask> {
        let id = self.active_mask_id?;
        self.masks.iter().find(|m| m.id == id)
    }

    pub fn active_mask_mut(&mut self) -> Option<&mut CameraRawMask> {
        let id = self.active_mask_id?;
        self.masks.iter_mut().find(|m| m.id == id)
    }

    fn snapshot(&self) -> CameraRawSnapshot {
        CameraRawSnapshot { params: self.params, masks: self.masks.clone(), active_mask_id: self.active_mask_id }
    }

    pub fn push_undo(&mut self) {
        if self.undo_stack.len() >= MAX_LOCAL_UNDO {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(self.snapshot());
        self.redo_stack.clear();
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack.push(self.snapshot());
        self.params = prev.params;
        self.masks = prev.masks;
        self.active_mask_id = prev.active_mask_id;
        self.rebuild_preview(self.full_rect());
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack.push(self.snapshot());
        self.params = next.params;
        self.masks = next.masks;
        self.active_mask_id = next.active_mask_id;
        self.rebuild_preview(self.full_rect());
        true
    }

    pub fn reset_all(&mut self) {
        self.push_undo();
        self.params = CameraRawParams::default();
        self.active_preset_id = Some(CameraRawPreset::Default.id().to_string());
        self.masks.clear();
        self.active_mask_id = None;
        self.rebuild_preview(self.full_rect());
    }

    pub fn apply_preset(&mut self, preset: CameraRawPreset) {
        self.push_undo();
        self.params = preset.params();
        self.active_preset_id = Some(preset.id().to_string());
        self.rebuild_preview(self.full_rect());
    }

    pub fn add_mask(&mut self, kind: LocalMaskKind, name: Option<String>) -> u64 {
        self.push_undo();
        let id = self.next_mask_id;
        self.next_mask_id = self.next_mask_id.saturating_add(1);
        let default_name = match &kind {
            LocalMaskKind::Brush => format!("Brush {id}"),
            LocalMaskKind::LinearGradient { .. } => format!("Linear {id}"),
            LocalMaskKind::RadialGradient { .. } => format!("Radial {id}"),
        };
        let mask = CameraRawMask::new(id, name.unwrap_or(default_name), kind, self.doc_width, self.doc_height);
        self.masks.push(mask);
        self.active_mask_id = Some(id);
        self.rebuild_preview(self.full_rect());
        id
    }

    pub fn toggle_mask(&mut self, id: u64) -> bool {
        self.push_undo();
        if let Some(m) = self.masks.iter_mut().find(|m| m.id == id) {
            m.enabled = !m.enabled;
            self.rebuild_preview(self.full_rect());
            return true;
        }
        false
    }

    pub fn invert_mask(&mut self, id: u64) -> bool {
        self.push_undo();
        if let Some(m) = self.masks.iter_mut().find(|m| m.id == id) {
            m.inverted = !m.inverted;
            self.rebuild_preview(self.full_rect());
            return true;
        }
        false
    }

    pub fn remove_mask(&mut self, id: u64) -> bool {
        self.push_undo();
        let before = self.masks.len();
        self.masks.retain(|m| m.id != id);
        if self.masks.len() != before {
            if self.active_mask_id == Some(id) {
                self.active_mask_id = self.masks.last().map(|m| m.id);
            }
            self.rebuild_preview(self.full_rect());
            return true;
        }
        false
    }

    /// Paints a local mask brush dab on the active Brush mask (auto-creating one if needed).
    pub fn paint_mask_dab(&mut self, cx: f64, cy: f64, subtract: bool) -> PixelRect {
        let needs_new = !self.active_mask().is_some_and(|m| matches!(m.kind, LocalMaskKind::Brush));
        if needs_new {
            let _ = self.add_mask(LocalMaskKind::Brush, None);
        }
        let radius = (self.brush_size * 0.5).max(1.0);
        let feather = (self.brush_feather * 0.01).clamp(0.0, 1.0);
        let flow = (self.brush_flow * 0.01).clamp(0.01, 1.0);
        let dirty = if let Some(m) = self.active_mask_mut() {
            m.paint_dab(cx, cy, radius, feather, flow, subtract)
        } else {
            PixelRect::EMPTY
        };
        if !dirty.is_empty() {
            self.rebuild_preview(dirty);
        }
        dirty
    }

    /// Samples the source image at `(x, y)` to neutralize White Balance `(temperature, tint)`.
    pub fn pick_white_balance(&mut self, x: i32, y: i32) -> bool {
        if x < 0 || y < 0 || x >= self.doc_width as i32 || y >= self.doc_height as i32 {
            return false;
        }
        let off = (y as usize * self.doc_width as usize + x as usize) * 4;
        if off + 3 >= self.source_rgba.len() {
            return false;
        }
        self.push_undo();
        let (temp, tint) = compute_white_balance_from_pixel([
            self.source_rgba[off],
            self.source_rgba[off + 1],
            self.source_rgba[off + 2],
        ]);
        self.params.temperature = temp;
        self.params.tint = tint;
        self.rebuild_preview(self.full_rect());
        true
    }

    pub fn rebuild_preview(&mut self, dirty: PixelRect) {
        render_camera_raw_region_rgba8(
            &self.source_rgba,
            self.doc_width,
            self.doc_height,
            &self.params,
            &self.masks,
            dirty,
            &mut self.preview_rgba,
        );
        self.histogram = compute_rgba8_histogram(&self.preview_rgba);
        self.revision = self.revision.saturating_add(1);
    }

    /// Applies a single slider/control update from [`StudioDialogEvent::FieldChanged`].
    pub fn apply_field_value(&mut self, key: &str, val: &Value) -> bool {
        if key == "tool_mode"
            && let Some(s) = val.as_str()
            && let Some(tool) = CameraRawTool::from_id(s)
        {
            self.active_tool = tool;
            return false;
        }
        let Some(v) = val.as_f64() else {
            return false;
        };
        let vf = v as f32;
        match key {
            "brush_size" => {
                self.brush_size = v.clamp(1.0, 2000.0);
                return false;
            }
            "brush_feather" => {
                self.brush_feather = v.clamp(0.0, 100.0);
                return false;
            }
            "brush_flow" => {
                self.brush_flow = v.clamp(1.0, 100.0);
                return false;
            }
            "exposure" => self.params.exposure = vf.clamp(-5.0, 5.0),
            "contrast" => self.params.contrast = vf.clamp(-100.0, 100.0),
            "highlights" => self.params.highlights = vf.clamp(-100.0, 100.0),
            "shadows" => self.params.shadows = vf.clamp(-100.0, 100.0),
            "whites" => self.params.whites = vf.clamp(-100.0, 100.0),
            "blacks" => self.params.blacks = vf.clamp(-100.0, 100.0),
            "temperature" => self.params.temperature = vf.clamp(-100.0, 100.0),
            "tint" => self.params.tint = vf.clamp(-100.0, 100.0),
            "vibrance" => self.params.vibrance = vf.clamp(-100.0, 100.0),
            "saturation" => self.params.saturation = vf.clamp(-100.0, 100.0),
            "curve_highlights" => self.params.curve_highlights = vf.clamp(-100.0, 100.0),
            "curve_lights" => self.params.curve_lights = vf.clamp(-100.0, 100.0),
            "curve_darks" => self.params.curve_darks = vf.clamp(-100.0, 100.0),
            "curve_shadows" => self.params.curve_shadows = vf.clamp(-100.0, 100.0),
            "clarity" => self.params.clarity = vf.clamp(-100.0, 100.0),
            "sharpen" => self.params.sharpen = vf.clamp(0.0, 150.0),
            "noise_reduction" => self.params.noise_reduction = vf.clamp(0.0, 100.0),
            "dehaze" => self.params.dehaze = vf.clamp(-100.0, 100.0),
            "vignette" => self.params.vignette = vf.clamp(-100.0, 100.0),
            "vignette_midpoint" => self.params.vignette_midpoint = vf.clamp(0.0, 100.0),
            "vignette_feather" => self.params.vignette_feather = vf.clamp(0.0, 100.0),
            _ => return false,
        }
        self.active_preset_id = None;
        self.rebuild_preview(self.full_rect());
        true
    }

    /// Projects this session into a pure `L1` [`StudioDialogState`] for `CanvasStudioDialog`.
    pub fn to_studio_dialog_state(&self) -> StudioDialogState {
        let mut st = StudioDialogState::new(
            2,
            "camera_raw",
            "Camera Raw",
            Some("painter.camera_raw.title".to_string()),
            "painter.filter.cameraRaw.apply",
        );
        st.cancel_command = Some("painter.filter.cameraRaw.cancel".to_string());
        st.left_mode = StudioLeftMode::Panel;
        st.left_collapsed = self.left_collapsed;
        st.right_collapsed = self.right_collapsed;
        st.maximized = self.maximized;
        st.view_mode = self.view_mode;
        st.split_ratio = self.split_ratio;
        st.live_preview = self.live_preview;
        st.zoom_pct = self.zoom_pct;
        st.can_undo = self.can_undo();
        st.can_redo = self.can_redo();

        st.top_controls = vec![
            DialogFieldSpec {
                key: "tool_mode".to_string(),
                label: "Tool".to_string(),
                label_key: Some("painter.camera_raw.tool_mode".to_string()),
                kind: DialogFieldKind::LocalizedSelect {
                    options: vec![
                        choice("adjust", "painter.camera_raw.tool.adjust"),
                        choice("white_balance", "painter.camera_raw.tool.wb"),
                        choice("mask_brush_add", "painter.camera_raw.tool.mask_add"),
                        choice("mask_brush_sub", "painter.camera_raw.tool.mask_sub"),
                    ],
                },
                disabled: false,
            },
            num_spec("brush_size", "painter.liquify.brush_size", 1.0, 2000.0, 1.0),
            num_spec("brush_feather", "painter.camera_raw.brush_feather", 0.0, 100.0, 1.0),
            num_spec("brush_flow", "painter.camera_raw.brush_flow", 1.0, 100.0, 1.0),
        ];

        st.sections = vec![
            StudioSectionSpec {
                id: "light".to_string(),
                title: "Light".to_string(),
                title_key: Some("painter.camera_raw.section.light".to_string()),
                expanded: true,
                fields: vec![
                    num_spec("exposure", "painter.camera_raw.exposure", -5.0, 5.0, 0.05),
                    num_spec("contrast", "painter.camera_raw.contrast", -100.0, 100.0, 1.0),
                    num_spec("highlights", "painter.camera_raw.highlights", -100.0, 100.0, 1.0),
                    num_spec("shadows", "painter.camera_raw.shadows", -100.0, 100.0, 1.0),
                    num_spec("whites", "painter.camera_raw.whites", -100.0, 100.0, 1.0),
                    num_spec("blacks", "painter.camera_raw.blacks", -100.0, 100.0, 1.0),
                ],
            },
            StudioSectionSpec {
                id: "color".to_string(),
                title: "Color".to_string(),
                title_key: Some("painter.camera_raw.section.color".to_string()),
                expanded: true,
                fields: vec![
                    num_spec("temperature", "painter.camera_raw.temperature", -100.0, 100.0, 1.0),
                    num_spec("tint", "painter.camera_raw.tint", -100.0, 100.0, 1.0),
                    num_spec("vibrance", "painter.camera_raw.vibrance", -100.0, 100.0, 1.0),
                    num_spec("saturation", "painter.camera_raw.saturation", -100.0, 100.0, 1.0),
                ],
            },
            StudioSectionSpec {
                id: "curve".to_string(),
                title: "Tone Curve".to_string(),
                title_key: Some("painter.camera_raw.section.curve".to_string()),
                expanded: false,
                fields: vec![
                    num_spec("curve_highlights", "painter.camera_raw.highlights", -100.0, 100.0, 1.0),
                    num_spec("curve_lights", "painter.camera_raw.curve_lights", -100.0, 100.0, 1.0),
                    num_spec("curve_darks", "painter.camera_raw.curve_darks", -100.0, 100.0, 1.0),
                    num_spec("curve_shadows", "painter.camera_raw.shadows", -100.0, 100.0, 1.0),
                ],
            },
            StudioSectionSpec {
                id: "detail".to_string(),
                title: "Detail".to_string(),
                title_key: Some("painter.camera_raw.section.detail".to_string()),
                expanded: false,
                fields: vec![
                    num_spec("clarity", "painter.camera_raw.clarity", -100.0, 100.0, 1.0),
                    num_spec("sharpen", "painter.camera_raw.sharpen", 0.0, 150.0, 1.0),
                    num_spec("noise_reduction", "painter.camera_raw.noise_reduction", 0.0, 100.0, 1.0),
                ],
            },
            StudioSectionSpec {
                id: "effects".to_string(),
                title: "Effects".to_string(),
                title_key: Some("painter.camera_raw.section.effects".to_string()),
                expanded: false,
                fields: vec![
                    num_spec("dehaze", "painter.camera_raw.dehaze", -100.0, 100.0, 1.0),
                    num_spec("vignette", "painter.camera_raw.vignette", -100.0, 100.0, 1.0),
                    num_spec("vignette_midpoint", "painter.camera_raw.vignette_midpoint", 0.0, 100.0, 1.0),
                    num_spec("vignette_feather", "painter.camera_raw.vignette_feather", 0.0, 100.0, 1.0),
                ],
            },
        ];

        let mut f = BTreeMap::new();
        f.insert("tool_mode".into(), Value::String(self.active_tool.id().into()));
        f.insert("brush_size".into(), json!(self.brush_size));
        f.insert("brush_feather".into(), json!(self.brush_feather));
        f.insert("brush_flow".into(), json!(self.brush_flow));
        f.insert("exposure".into(), json!(self.params.exposure));
        f.insert("contrast".into(), json!(self.params.contrast));
        f.insert("highlights".into(), json!(self.params.highlights));
        f.insert("shadows".into(), json!(self.params.shadows));
        f.insert("whites".into(), json!(self.params.whites));
        f.insert("blacks".into(), json!(self.params.blacks));
        f.insert("temperature".into(), json!(self.params.temperature));
        f.insert("tint".into(), json!(self.params.tint));
        f.insert("vibrance".into(), json!(self.params.vibrance));
        f.insert("saturation".into(), json!(self.params.saturation));
        f.insert("curve_highlights".into(), json!(self.params.curve_highlights));
        f.insert("curve_lights".into(), json!(self.params.curve_lights));
        f.insert("curve_darks".into(), json!(self.params.curve_darks));
        f.insert("curve_shadows".into(), json!(self.params.curve_shadows));
        f.insert("clarity".into(), json!(self.params.clarity));
        f.insert("sharpen".into(), json!(self.params.sharpen));
        f.insert("noise_reduction".into(), json!(self.params.noise_reduction));
        f.insert("dehaze".into(), json!(self.params.dehaze));
        f.insert("vignette".into(), json!(self.params.vignette));
        f.insert("vignette_midpoint".into(), json!(self.params.vignette_midpoint));
        f.insert("vignette_feather".into(), json!(self.params.vignette_feather));
        st.fields = f;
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

fn choice(value: &str, label_key: &str) -> DialogChoice {
    DialogChoice { value: value.to_string(), label: label_key.to_string() }
}

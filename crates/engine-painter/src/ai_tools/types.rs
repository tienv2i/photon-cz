//! Shared enums, metadata, and `DialogFieldSpec` helpers for standalone AI tool dialogs (`L2`).

use photon_painter_engine_ui::{DialogChoice, DialogFieldKind, DialogFieldSpec, IconId, StudioSectionSpec};
use serde::{Deserialize, Serialize};

/// Standalone AI / cleanup tool dialog kind.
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

    pub const fn dialog_num_id(self) -> u64 {
        match self {
            Self::GeminiDewatermark => 3,
            Self::WatermarkRemover => 4,
            Self::RemoveBackground => 5,
        }
    }

    pub const fn dialog_kind(self) -> &'static str {
        match self {
            Self::GeminiDewatermark => "gemini_dewatermark",
            Self::WatermarkRemover => "watermark_remover",
            Self::RemoveBackground => "ai_remove_background",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::GeminiDewatermark => "Gemini Dewatermark",
            Self::WatermarkRemover => "Watermark Remover",
            Self::RemoveBackground => "AI Background Remover",
        }
    }

    pub const fn title_key(self) -> &'static str {
        match self {
            Self::GeminiDewatermark => "painter.ai_tool.gemini.title",
            Self::WatermarkRemover => "painter.ai_tool.watermark.title",
            Self::RemoveBackground => "painter.ai_tool.rembg.title",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "gemini" | "gemini_dewatermark" | "dewatermark" => Some(Self::GeminiDewatermark),
            "watermark" | "watermark_remover" | "normal_watermark" => Some(Self::WatermarkRemover),
            "rembg" | "remove_bg" | "remove_background" | "ai_remove_background" => Some(Self::RemoveBackground),
            _ => None,
        }
    }

    pub const fn default_tool(self) -> AiStudioTool {
        match self {
            Self::GeminiDewatermark | Self::RemoveBackground => AiStudioTool::Hand,
            Self::WatermarkRemover => AiStudioTool::WatermarkBrush,
        }
    }

    pub const fn rail_tools(self) -> &'static [AiStudioTool] {
        match self {
            Self::GeminiDewatermark | Self::RemoveBackground => &[AiStudioTool::Hand, AiStudioTool::Zoom],
            Self::WatermarkRemover => {
                &[AiStudioTool::WatermarkBrush, AiStudioTool::WatermarkEraser, AiStudioTool::Hand, AiStudioTool::Zoom]
            }
        }
    }

    pub fn allows_tool(self, tool: AiStudioTool) -> bool {
        self.rail_tools().contains(&tool)
    }

    pub const fn default_left_collapsed(self) -> bool {
        matches!(self, Self::GeminiDewatermark | Self::RemoveBackground)
    }

    pub const fn default_output_mode(self) -> AiOutputMode {
        match self {
            Self::GeminiDewatermark | Self::WatermarkRemover => AiOutputMode::ReplaceLayer,
            Self::RemoveBackground => AiOutputMode::LayerMask,
        }
    }

    pub const fn output_modes(self) -> &'static [AiOutputMode] {
        match self {
            Self::GeminiDewatermark | Self::WatermarkRemover => &[AiOutputMode::ReplaceLayer, AiOutputMode::NewLayer],
            Self::RemoveBackground => &[AiOutputMode::LayerMask, AiOutputMode::NewLayer, AiOutputMode::ReplaceLayer],
        }
    }

    pub fn allows_output_mode(self, mode: AiOutputMode) -> bool {
        self.output_modes().contains(&mode)
    }

    pub const fn uses_mask(self) -> bool {
        matches!(self, Self::WatermarkRemover)
    }
}

/// Interactive tool available on the left ToolRail of an AI tool dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiStudioTool {
    #[default]
    Hand,
    Zoom,
    WatermarkBrush,
    WatermarkEraser,
    /// Legacy variant retained for backward-compatible parsing.
    GeminiAuto,
    /// Legacy variant retained for backward-compatible parsing.
    RemoveBgAuto,
}

impl AiStudioTool {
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
            Self::WatermarkBrush => Some("B"),
            Self::WatermarkEraser => Some("E"),
            Self::Hand => Some("H"),
            Self::Zoom => Some("Z"),
            Self::GeminiAuto | Self::RemoveBgAuto => None,
        }
    }

    pub const fn is_navigation(self) -> bool {
        matches!(self, Self::Hand | Self::Zoom)
    }

    pub const fn is_mask_brush(self) -> bool {
        matches!(self, Self::WatermarkBrush | Self::WatermarkEraser)
    }
}

/// How an AI tool dialog commits its result back to the document.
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

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::ReplaceLayer => "painter.ai_studio.output.replace_layer",
            Self::NewLayer => "painter.ai_studio.output.new_layer",
            Self::LayerMask => "painter.ai_studio.output.layer_mask",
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

pub(crate) fn output_section(mode: AiStudioMode) -> StudioSectionSpec {
    let choices = mode.output_modes().iter().map(|m| opt(m.id(), m.label_key())).collect();
    StudioSectionSpec {
        id: "output".to_string(),
        title: "Output".to_string(),
        title_key: Some("painter.ai_studio.section.output".to_string()),
        expanded: true,
        fields: vec![select_spec("output_mode", "painter.ai_studio.output_mode", choices)],
    }
}

pub(crate) fn num_spec(key: &str, label_key: &str, min: f64, max: f64, step: f64) -> DialogFieldSpec {
    DialogFieldSpec {
        key: key.to_string(),
        label: key.to_string(),
        label_key: Some(label_key.to_string()),
        kind: DialogFieldKind::Number { min, max, step },
        disabled: false,
    }
}

pub(crate) fn toggle_spec(key: &str, label_key: &str) -> DialogFieldSpec {
    DialogFieldSpec {
        key: key.to_string(),
        label: key.to_string(),
        label_key: Some(label_key.to_string()),
        kind: DialogFieldKind::Toggle,
        disabled: false,
    }
}

pub(crate) fn select_spec(key: &str, label_key: &str, options: Vec<DialogChoice>) -> DialogFieldSpec {
    DialogFieldSpec {
        key: key.to_string(),
        label: key.to_string(),
        label_key: Some(label_key.to_string()),
        kind: DialogFieldKind::LocalizedSelect { options },
        disabled: false,
    }
}

pub(crate) fn opt(value: &str, label_key: &str) -> DialogChoice {
    DialogChoice { value: value.to_string(), label: label_key.to_string() }
}

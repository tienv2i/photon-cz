//! Categorized built-in & custom multi-stop gradient presets and CRUD handlers (`L2`, zero GUI).

use photon_painter_engine_core::{EngineError, Result, Session};
use photon_painter_engine_ui::Rgba8;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::gradient::{AlphaStop, GradientPreset, GradientStop};
use crate::tools::PainterState;

/// Grouping categories for the Gradient Preset Popover and Manager.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradientPresetCategory {
    #[default]
    Basics,
    Sky,
    Warm,
    Neon,
    Monochrome,
    Custom,
}

impl GradientPresetCategory {
    pub const ALL: &'static [Self] = &[Self::Basics, Self::Sky, Self::Warm, Self::Neon, Self::Monochrome, Self::Custom];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Basics => "basics",
            Self::Sky => "sky",
            Self::Warm => "warm",
            Self::Neon => "neon",
            Self::Monochrome => "monochrome",
            Self::Custom => "custom",
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Basics => "painter.gradient.cat.basics",
            Self::Sky => "painter.gradient.cat.sky",
            Self::Warm => "painter.gradient.cat.warm",
            Self::Neon => "painter.gradient.cat.neon",
            Self::Monochrome => "painter.gradient.cat.monochrome",
            Self::Custom => "painter.gradient.cat.custom",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "basics" => Some(Self::Basics),
            "sky" => Some(Self::Sky),
            "warm" => Some(Self::Warm),
            "neon" => Some(Self::Neon),
            "monochrome" | "mono" => Some(Self::Monochrome),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }
}

/// Named multi-stop gradient preset stored in [`PainterState::gradient_presets`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradientPresetDef {
    pub id: String,
    pub name: String,
    pub category: GradientPresetCategory,
    pub stops: Vec<GradientStop>,
    pub alpha_stops: Vec<AlphaStop>,
    #[serde(default)]
    pub builtin: bool,
}

impl GradientPresetDef {
    /// Applies this preset's stops onto `ws` and synchronizes legacy `gradient_preset`.
    pub fn apply_to_state(&self, ws: &mut PainterState) {
        ws.gradient_stops = self.stops.clone();
        ws.gradient_alpha_stops = self.alpha_stops.clone();
        ws.active_gradient_preset_id = Some(self.id.clone());
        if let Some(legacy) = GradientPreset::from_id(&self.id) {
            ws.gradient_preset = legacy;
        }
    }
}

fn opaque_alpha() -> Vec<AlphaStop> {
    vec![AlphaStop::new(0.0, 1.0), AlphaStop::new(1.0, 1.0)]
}

fn fixed_preset(
    id: &str,
    name: &str,
    category: GradientPresetCategory,
    stops: &[(f32, (u8, u8, u8))],
) -> GradientPresetDef {
    GradientPresetDef {
        id: id.to_string(),
        name: name.to_string(),
        category,
        stops: stops.iter().map(|&(pos, (r, g, b))| GradientStop::fixed(pos, Rgba8::rgb(r, g, b))).collect(),
        alpha_stops: opaque_alpha(),
        builtin: true,
    }
}

/// Curated built-in gradient presets across `Basics`, `Sky`, `Warm`, `Neon`, and `Monochrome`.
pub fn default_gradient_presets() -> Vec<GradientPresetDef> {
    vec![
        // Basics
        GradientPresetDef {
            id: "fg_bg".to_string(),
            name: "Foreground to Background".to_string(),
            category: GradientPresetCategory::Basics,
            stops: vec![GradientStop::fg(0.0), GradientStop::bg(1.0)],
            alpha_stops: opaque_alpha(),
            builtin: true,
        },
        GradientPresetDef {
            id: "fg_transparent".to_string(),
            name: "Foreground to Transparent".to_string(),
            category: GradientPresetCategory::Basics,
            stops: vec![GradientStop::fg(0.0), GradientStop::fg(1.0)],
            alpha_stops: vec![AlphaStop::new(0.0, 1.0), AlphaStop::new(1.0, 0.0)],
            builtin: true,
        },
        fixed_preset(
            "bw",
            "Black to White",
            GradientPresetCategory::Basics,
            &[(0.0, (0, 0, 0)), (1.0, (255, 255, 255))],
        ),
        fixed_preset(
            "rainbow",
            "Spectrum Rainbow",
            GradientPresetCategory::Basics,
            &[
                (0.0, (235, 51, 73)),
                (0.2, (244, 156, 44)),
                (0.4, (245, 224, 71)),
                (0.6, (56, 201, 108)),
                (0.8, (48, 128, 240)),
                (1.0, (162, 68, 236)),
            ],
        ),
        // Sky
        fixed_preset(
            "day_sky",
            "Clear Day Sky",
            GradientPresetCategory::Sky,
            &[(0.0, (28, 104, 212)), (0.55, (108, 186, 244)), (1.0, (226, 243, 255))],
        ),
        fixed_preset(
            "sunset_sky",
            "Golden Sunset",
            GradientPresetCategory::Sky,
            &[(0.0, (42, 34, 92)), (0.45, (194, 78, 114)), (0.8, (248, 152, 82)), (1.0, (255, 228, 150))],
        ),
        fixed_preset(
            "twilight",
            "Deep Twilight",
            GradientPresetCategory::Sky,
            &[(0.0, (13, 20, 48)), (0.5, (48, 66, 132)), (1.0, (148, 124, 196))],
        ),
        // Warm
        fixed_preset(
            "amber_glow",
            "Amber Glow",
            GradientPresetCategory::Warm,
            &[(0.0, (140, 26, 16)), (0.5, (232, 108, 24)), (1.0, (255, 224, 118))],
        ),
        fixed_preset(
            "copper",
            "Burnished Copper",
            GradientPresetCategory::Warm,
            &[(0.0, (92, 42, 24)), (0.4, (218, 134, 86)), (0.7, (250, 208, 174)), (1.0, (124, 58, 36))],
        ),
        fixed_preset(
            "peach_flame",
            "Peach Rose",
            GradientPresetCategory::Warm,
            &[(0.0, (242, 92, 120)), (0.5, (252, 168, 124)), (1.0, (255, 232, 196))],
        ),
        // Neon
        fixed_preset(
            "cyber_pink",
            "Cyber Magenta",
            GradientPresetCategory::Neon,
            &[(0.0, (255, 24, 142)), (0.5, (138, 43, 226)), (1.0, (0, 212, 255))],
        ),
        fixed_preset(
            "aurora",
            "Northern Aurora",
            GradientPresetCategory::Neon,
            &[(0.0, (14, 48, 88)), (0.45, (18, 194, 162)), (1.0, (136, 252, 176))],
        ),
        fixed_preset(
            "electric_cyan",
            "Electric Cyan",
            GradientPresetCategory::Neon,
            &[(0.0, (16, 28, 96)), (0.55, (0, 168, 240)), (1.0, (152, 255, 248))],
        ),
        // Monochrome
        fixed_preset(
            "silver",
            "Brushed Silver",
            GradientPresetCategory::Monochrome,
            &[(0.0, (86, 92, 102)), (0.35, (220, 224, 230)), (0.65, (138, 144, 154)), (1.0, (240, 242, 246))],
        ),
        fixed_preset(
            "obsidian",
            "Obsidian Mist",
            GradientPresetCategory::Monochrome,
            &[(0.0, (16, 18, 22)), (0.6, (58, 62, 72)), (1.0, (126, 132, 146))],
        ),
    ]
}

fn invalid(command: &str, msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: command.to_string(), message: msg.into() }
}

pub fn handle_gradient_preset_select(session: &mut Session, args: &Value) -> Result<Value> {
    let id = args
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.gradient.preset.select", "missing `id`"))?;
    let ws = session.slot_mut::<PainterState>()?;
    let preset = ws
        .gradient_presets
        .iter()
        .find(|p| p.id == id)
        .cloned()
        .ok_or_else(|| EngineError::Failed(format!("unknown gradient preset `{id}`")))?;
    preset.apply_to_state(ws);
    Ok(json!({
        "id": preset.id,
        "name": preset.name,
        "stops": ws.gradient_stops.len(),
    }))
}

pub fn handle_gradient_preset_save(session: &mut Session, args: &Value) -> Result<Value> {
    let ws = session.slot_mut::<PainterState>()?;
    let custom_count = ws.gradient_presets.iter().filter(|p| !p.builtin).count() + 1;
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| format!("Custom Gradient {custom_count}"), str::to_string);
    let category = args
        .get("category")
        .and_then(Value::as_str)
        .and_then(GradientPresetCategory::from_id)
        .unwrap_or(GradientPresetCategory::Custom);
    let mut seq = custom_count;
    let id = loop {
        let cand = format!("custom_grad_{seq}");
        if ws.gradient_presets.iter().all(|p| p.id != cand) {
            break cand;
        }
        seq += 1;
    };
    let preset = GradientPresetDef {
        id: id.clone(),
        name: name.clone(),
        category,
        stops: ws.gradient_stops.clone(),
        alpha_stops: ws.gradient_alpha_stops.clone(),
        builtin: false,
    };
    ws.gradient_presets.push(preset);
    ws.active_gradient_preset_id = Some(id.clone());
    Ok(json!({ "id": id, "name": name, "category": category.id() }))
}

pub fn handle_gradient_preset_delete(session: &mut Session, args: &Value) -> Result<Value> {
    let id = args
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.gradient.preset.delete", "missing `id`"))?;
    let ws = session.slot_mut::<PainterState>()?;
    let Some(idx) = ws.gradient_presets.iter().position(|p| p.id == id) else {
        return Err(EngineError::Failed(format!("gradient preset `{id}` not found")));
    };
    if ws.gradient_presets[idx].builtin {
        return Err(EngineError::Failed("cannot delete built-in gradient preset".to_string()));
    }
    ws.gradient_presets.remove(idx);
    if ws.active_gradient_preset_id.as_deref() == Some(id) {
        if let Some(first) = ws.gradient_presets.first().cloned() {
            first.apply_to_state(ws);
        } else {
            ws.active_gradient_preset_id = None;
        }
    }
    Ok(json!({ "deleted": id }))
}

pub fn handle_gradient_preset_rename(session: &mut Session, args: &Value) -> Result<Value> {
    let id = args
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("painter.gradient.preset.rename", "missing `id`"))?;
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid("painter.gradient.preset.rename", "missing non-empty `name`"))?
        .to_string();
    let ws = session.slot_mut::<PainterState>()?;
    let Some(preset) = ws.gradient_presets.iter_mut().find(|p| p.id == id) else {
        return Err(EngineError::Failed(format!("gradient preset `{id}` not found")));
    };
    if preset.builtin {
        return Err(EngineError::Failed("cannot rename built-in gradient preset".to_string()));
    }
    preset.name = name.clone();
    Ok(json!({ "id": id, "name": name }))
}

//! Projects the engine Color Picker dialog into a pure `ui-kit` view-model (`L6`).

use photon_painter_engine::{ColorModelId, ModelValues, PainterState, Rgba8, UiState};
use photon_painter_ui_kit::{
    ColorPickerChannel, ColorPickerLabels, ColorPickerModelChoice, ColorPickerSpec, DialogViewModel, SwatchEntrySpec,
    format_hex_rgb,
};
use serde_json::Value;

pub const PICKER_KIND: &str = "painter.colorPicker";

fn color_value(value: Option<&Value>, fallback: Rgba8) -> Rgba8 {
    let Some(values) = value.and_then(Value::as_array) else { return fallback };
    let channel =
        |idx: usize, default: u8| values.get(idx).and_then(Value::as_u64).map_or(default, |v| (v.min(255)) as u8);
    Rgba8::rgba(channel(0, fallback.r), channel(1, fallback.g), channel(2, fallback.b), channel(3, fallback.a))
}

fn is_web_safe(color: Rgba8) -> bool {
    const LEVELS: [u8; 6] = [0, 51, 102, 153, 204, 255];
    [color.r, color.g, color.b].iter().all(|c| LEVELS.contains(c))
}

fn out_of_gamut(values: ModelValues, color: Rgba8) -> bool {
    let roundtrip = ModelValues::from_rgb(values.model(), values.to_rgb(color.a));
    values.channels().iter().zip(roundtrip.channels()).take(values.channel_count()).any(|(a, b)| (a - b).abs() > 1.5)
}

/// Builds the localized full picker card from the active engine dialog + painter state.
pub fn build(ui: &UiState, ws: &PainterState, tr: impl Fn(&str) -> String) -> Option<ColorPickerSpec> {
    let dialog = ui.dialogs.last().filter(|d| d.kind == PICKER_KIND)?;
    let vm = DialogViewModel::from_dialog(ui, dialog);
    let fields = &dialog.fields;
    let fallback = if fields.get("target").and_then(Value::as_str) == Some("bg") { ws.bg_color } else { ws.fg_color };
    let color = color_value(fields.get("color"), fallback);
    let opening_color = color_value(fields.get("opening_color"), color);
    let hue_deg = fields.get("hue_deg").and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let only_web_colors = fields.get("only_web_colors").and_then(Value::as_bool).unwrap_or(false);
    let model =
        fields.get("model").and_then(Value::as_str).and_then(ColorModelId::from_id).unwrap_or(ColorModelId::Hsb);
    let model_values = fields
        .get("model_values")
        .and_then(|v| serde_json::from_value::<ModelValues>(v.clone()).ok())
        .unwrap_or_else(|| ModelValues::from_rgb(model, color));
    let active_model = model_values.model();
    let channels: Vec<ColorPickerChannel> = model_values
        .channels()
        .iter()
        .take(model_values.channel_count())
        .zip(model_values.label_keys())
        .enumerate()
        .map(|(idx, (value, key))| {
            let (min, max) = model_values.bounds()[idx];
            ColorPickerChannel {
                id: idx.to_string(),
                label: tr(key),
                value: *value,
                min,
                max,
                step: if (max - min) <= 2.0 { 0.01 } else { 1.0 },
            }
        })
        .collect();
    let models = ColorModelId::ALL
        .iter()
        .map(|id| ColorPickerModelChoice {
            id: id.as_str().to_string(),
            label: tr(id.label_key()),
            active: *id == active_model,
        })
        .collect();
    let labels = ColorPickerLabels {
        hex: tr("painter.colorPicker.hex"),
        model: tr("painter.colorPicker.model"),
        alpha: tr("painter.colorPicker.alpha"),
        old: tr("painter.colorPicker.old"),
        new: tr("painter.colorPicker.new"),
        only_web: tr("painter.colorPicker.only_web"),
        out_of_gamut: tr("painter.colorPicker.out_of_gamut"),
        not_web_safe: tr("painter.colorPicker.not_web_safe"),
        swatches: tr("painter.panel.swatches"),
        recent: tr("painter.colorPicker.recent"),
        pick_screen: tr("painter.colorPicker.pick_screen"),
    };
    Some(ColorPickerSpec {
        dialog_id: dialog.id,
        title: vm.title,
        target_bg: fields.get("target").and_then(Value::as_str) == Some("bg"),
        color,
        opening_color,
        hue_deg,
        active_model: active_model.as_str().to_string(),
        models,
        channels,
        hex: format_hex_rgb(color),
        alpha: color.a,
        only_web_colors,
        out_of_gamut: out_of_gamut(model_values, color),
        not_web_safe: !is_web_safe(color),
        swatches: ws.swatches.iter().map(|s| SwatchEntrySpec { name: s.name.clone(), color: s.color }).collect(),
        recent: ws.recent_colors.clone(),
        labels,
        left_buttons: vm.left_buttons,
        right_buttons: vm.right_buttons,
    })
}

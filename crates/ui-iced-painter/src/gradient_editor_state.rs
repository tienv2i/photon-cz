//! L6 draft state & interaction handlers for the Gradient Editor Dialog (`Pattern C`).

use photon_cz_engine::painter::{AlphaStop, GradientStop, StopColor, sample_gradient_stops};
use photon_cz_engine::{CommandInvocation, PainterState, Rgba8};
use photon_cz_ui_iced_kit::StudioEvent;
use photon_cz_ui_kit::{
    GradientEditorAlphaStopSpec, GradientEditorSpec, GradientSwatchStopSpec, format_hex_rgb, parse_hex_color,
};
use serde_json::{Value, json};

use crate::PainterApp;
use crate::options_snapshot::{build_gradient_popover_spec, resolve_gradient_swatch_stops};

/// Live mutable draft while the Gradient Editor modal is open; `Cancel` discards without mutating `Session`.
#[derive(Clone, Debug)]
pub(crate) struct GradientEditorDraft {
    pub stops: Vec<GradientStop>,
    pub alpha_stops: Vec<AlphaStop>,
    pub reverse: bool,
    pub selected_is_alpha: bool,
    pub selected_index: usize,
    pub hex_input: String,
    pub preset_name: String,
}

impl GradientEditorDraft {
    pub(crate) fn open_from_state(ws: &PainterState) -> Self {
        let stops = if ws.gradient_stops.len() >= 2 {
            ws.gradient_stops.clone()
        } else {
            vec![GradientStop::fg(0.0), GradientStop::bg(1.0)]
        };
        let alpha_stops = if ws.gradient_alpha_stops.len() >= 2 {
            ws.gradient_alpha_stops.clone()
        } else {
            vec![AlphaStop::new(0.0, 1.0), AlphaStop::new(1.0, 1.0)]
        };
        let first_c = stops[0].color.resolve(ws.fg_color, ws.bg_color);
        Self {
            stops,
            alpha_stops,
            reverse: ws.gradient_reverse,
            selected_is_alpha: false,
            selected_index: 0,
            hex_input: format_hex_rgb(first_c),
            preset_name: String::new(),
        }
    }

    pub(crate) fn sync_hex(&mut self, fg: Rgba8, bg: Rgba8) {
        if !self.selected_is_alpha
            && let Some(st) = self.stops.get(self.selected_index)
        {
            self.hex_input = format_hex_rgb(st.color.resolve(fg, bg));
        }
    }

    pub(crate) fn select_stop(&mut self, is_alpha: bool, index: usize, fg: Rgba8, bg: Rgba8) {
        let len = if is_alpha { self.alpha_stops.len() } else { self.stops.len() };
        if len == 0 {
            return;
        }
        self.selected_is_alpha = is_alpha;
        self.selected_index = index.min(len - 1);
        self.sync_hex(fg, bg);
    }

    pub(crate) fn add_stop(&mut self, is_alpha: bool, pos: f32, ws: &PainterState) {
        let p = pos.clamp(0.0, 1.0);
        let sample = sample_gradient_stops(
            &self.stops,
            &self.alpha_stops,
            ws.fg_color,
            ws.bg_color,
            p,
            ws.gradient_method,
            true,
        );
        if is_alpha {
            self.alpha_stops.push(AlphaStop::new(p, sample[3]));
            self.alpha_stops.sort_by(|a, b| a.pos.total_cmp(&b.pos));
            let idx = self.alpha_stops.iter().position(|s| (s.pos - p).abs() < 1e-5).unwrap_or(0);
            self.select_stop(true, idx, ws.fg_color, ws.bg_color);
        } else {
            let rgba = Rgba8::rgb(
                (sample[0] * 255.0).round().clamp(0.0, 255.0) as u8,
                (sample[1] * 255.0).round().clamp(0.0, 255.0) as u8,
                (sample[2] * 255.0).round().clamp(0.0, 255.0) as u8,
            );
            self.stops.push(GradientStop::fixed(p, rgba));
            self.stops.sort_by(|a, b| a.pos.total_cmp(&b.pos));
            let idx = self.stops.iter().position(|s| (s.pos - p).abs() < 1e-5).unwrap_or(0);
            self.select_stop(false, idx, ws.fg_color, ws.bg_color);
        }
    }

    pub(crate) fn move_stop(&mut self, is_alpha: bool, index: usize, pos: f32, fg: Rgba8, bg: Rgba8) {
        let p = pos.clamp(0.0, 1.0);
        if is_alpha {
            if let Some(st) = self.alpha_stops.get_mut(index) {
                let target_alpha = st.alpha;
                st.pos = p;
                self.alpha_stops.sort_by(|a, b| a.pos.total_cmp(&b.pos));
                let next_idx = self
                    .alpha_stops
                    .iter()
                    .position(|s| (s.pos - p).abs() < 1e-5 && (s.alpha - target_alpha).abs() < 1e-5)
                    .unwrap_or(index.min(self.alpha_stops.len().saturating_sub(1)));
                self.select_stop(true, next_idx, fg, bg);
            }
        } else if let Some(st) = self.stops.get_mut(index) {
            let target_color = st.color;
            st.pos = p;
            self.stops.sort_by(|a, b| a.pos.total_cmp(&b.pos));
            let next_idx = self
                .stops
                .iter()
                .position(|s| (s.pos - p).abs() < 1e-5 && s.color == target_color)
                .unwrap_or(index.min(self.stops.len().saturating_sub(1)));
            self.select_stop(false, next_idx, fg, bg);
        }
    }

    pub(crate) fn delete_stop(&mut self, is_alpha: bool, index: usize, fg: Rgba8, bg: Rgba8) {
        if is_alpha {
            if self.alpha_stops.len() > 2 && index < self.alpha_stops.len() {
                self.alpha_stops.remove(index);
                self.select_stop(true, index.min(self.alpha_stops.len() - 1), fg, bg);
            }
        } else if self.stops.len() > 2 && index < self.stops.len() {
            self.stops.remove(index);
            self.select_stop(false, index.min(self.stops.len() - 1), fg, bg);
        }
    }

    pub(crate) fn set_midpoint(&mut self, is_alpha: bool, index: usize, midpoint: f32) {
        let m = midpoint.clamp(0.05, 0.95);
        if is_alpha {
            if let Some(st) = self.alpha_stops.get_mut(index) {
                st.midpoint = m;
            }
        } else if let Some(st) = self.stops.get_mut(index) {
            st.midpoint = m;
        }
    }

    pub(crate) fn stops_json(&self) -> Value {
        Value::Array(
            self.stops
                .iter()
                .map(|s| {
                    let color = match s.color {
                        StopColor::Foreground => json!("fg"),
                        StopColor::Background => json!("bg"),
                        StopColor::Fixed(c) => json!([c.r, c.g, c.b, c.a]),
                    };
                    json!({ "pos": s.pos, "color": color, "midpoint": s.midpoint })
                })
                .collect(),
        )
    }

    pub(crate) fn alpha_stops_json(&self) -> Value {
        Value::Array(
            self.alpha_stops
                .iter()
                .map(|s| json!({ "pos": s.pos, "alpha": s.alpha, "midpoint": s.midpoint }))
                .collect(),
        )
    }

    pub(crate) fn to_spec(&self, ws: &PainterState, tr: &dyn Fn(&str) -> String) -> GradientEditorSpec {
        let stops: Vec<GradientSwatchStopSpec> = self
            .stops
            .iter()
            .map(|s| GradientSwatchStopSpec {
                pos: s.pos,
                rgba: s.color.resolve(ws.fg_color, ws.bg_color),
                midpoint: s.midpoint,
            })
            .collect();
        let alpha_stops: Vec<GradientEditorAlphaStopSpec> = self
            .alpha_stops
            .iter()
            .map(|s| GradientEditorAlphaStopSpec { pos: s.pos, alpha: s.alpha, midpoint: s.midpoint })
            .collect();
        let preview_stops = resolve_gradient_swatch_stops(
            &self.stops,
            &self.alpha_stops,
            ws.fg_color,
            ws.bg_color,
            ws.gradient_method,
            ws.gradient_transparency,
        );
        let popover = build_gradient_popover_spec(ws, tr);
        let can_delete_selected =
            if self.selected_is_alpha { self.alpha_stops.len() > 2 } else { self.stops.len() > 2 };
        GradientEditorSpec {
            title: tr("painter.gradient.editor.title"),
            preset_name: self.preset_name.clone(),
            preset_name_placeholder: tr("painter.gradient.presets.new"),
            stops,
            alpha_stops,
            preview_stops,
            reverse: self.reverse,
            selected_is_alpha: self.selected_is_alpha,
            selected_index: self.selected_index,
            hex_input: self.hex_input.clone(),
            can_delete_selected,
            color_label: tr("painter.gradient.stop.color"),
            opacity_label: tr("painter.gradient.stop.opacity"),
            location_label: tr("painter.gradient.stop.location"),
            midpoint_label: tr("painter.gradient.stop.midpoint"),
            reverse_label: tr("painter.gradient.reverse"),
            delete_label: tr("painter.gradient.stop.delete"),
            save_preset_label: tr("painter.gradient.presets.new"),
            ok_label: tr("dialog.ok"),
            cancel_label: tr("dialog.cancel"),
            presets: popover.presets,
        }
    }
}

impl PainterApp {
    /// Handles all Gradient Editor Dialog events; returns `true` when consumed.
    pub(crate) fn handle_gradient_editor_event(&mut self, ev: &StudioEvent) -> bool {
        match ev {
            StudioEvent::OpenGradientEditor => {
                self.close_toolbar_popover();
                if let Ok(guard) = self.session.lock()
                    && let Ok(ws) = guard.slot::<PainterState>()
                {
                    self.gradient_editor = Some(GradientEditorDraft::open_from_state(ws));
                    self.dialog_pos = None;
                    self.dialog_size = None;
                }
                self.refresh_snapshot();
            }
            StudioEvent::GradientEditorCancel => {
                self.gradient_editor = None;
                self.dialog_pos = None;
                self.dialog_size = None;
                self.refresh_snapshot();
            }
            StudioEvent::GradientEditorConfirm => {
                if let Some(draft) = self.gradient_editor.take() {
                    let params = json!({
                        "stops": draft.stops_json(),
                        "alpha_stops": draft.alpha_stops_json(),
                        "reverse": draft.reverse,
                    });
                    self.dialog_pos = None;
                    self.dialog_size = None;
                    self.exec("grad.editor.ok", CommandInvocation::new("painter.gradient.set", params));
                }
            }
            StudioEvent::GradientEditorSavePreset => {
                if let Some(draft) = self.gradient_editor.as_ref() {
                    let set_params = json!({
                        "stops": draft.stops_json(),
                        "alpha_stops": draft.alpha_stops_json(),
                        "reverse": draft.reverse,
                    });
                    let save_params = if draft.preset_name.trim().is_empty() {
                        json!({})
                    } else {
                        json!({ "name": draft.preset_name.trim() })
                    };
                    self.exec("grad.editor.apply", CommandInvocation::new("painter.gradient.set", set_params));
                    self.exec("grad.editor.save", CommandInvocation::new("painter.gradient.preset.save", save_params));
                    if let Some(d) = self.gradient_editor.as_mut() {
                        d.preset_name.clear();
                    }
                    self.refresh_snapshot();
                }
            }
            StudioEvent::GradientEditorSelectStop { is_alpha, index } => {
                self.mutate_gradient_draft(|d, ws| d.select_stop(*is_alpha, *index, ws.fg_color, ws.bg_color));
            }
            StudioEvent::GradientEditorAddStop { is_alpha, pos } => {
                self.mutate_gradient_draft(|d, ws| d.add_stop(*is_alpha, *pos, ws));
            }
            StudioEvent::GradientEditorMoveStop { is_alpha, index, pos } => {
                self.mutate_gradient_draft(|d, ws| d.move_stop(*is_alpha, *index, *pos, ws.fg_color, ws.bg_color));
            }
            StudioEvent::GradientEditorDeleteStop { is_alpha, index } => {
                self.mutate_gradient_draft(|d, ws| d.delete_stop(*is_alpha, *index, ws.fg_color, ws.bg_color));
            }
            StudioEvent::GradientEditorSetMidpoint { is_alpha, index, midpoint } => {
                self.mutate_gradient_draft(|d, _| d.set_midpoint(*is_alpha, *index, *midpoint));
            }
            StudioEvent::GradientEditorSetHex(raw) => {
                self.mutate_gradient_draft(|d, _| {
                    d.hex_input = raw.clone();
                    if !d.selected_is_alpha
                        && let Some(rgba) = parse_hex_color(raw)
                        && let Some(st) = d.stops.get_mut(d.selected_index)
                    {
                        st.color = StopColor::Fixed(rgba);
                    }
                });
            }
            StudioEvent::GradientEditorSetColor(rgba) => {
                self.mutate_gradient_draft(|d, ws| {
                    if !d.selected_is_alpha
                        && let Some(st) = d.stops.get_mut(d.selected_index)
                    {
                        st.color = StopColor::Fixed(*rgba);
                        d.sync_hex(ws.fg_color, ws.bg_color);
                    }
                });
            }
            StudioEvent::GradientEditorSetAlpha(alpha) => {
                self.mutate_gradient_draft(|d, _| {
                    if d.selected_is_alpha
                        && let Some(st) = d.alpha_stops.get_mut(d.selected_index)
                    {
                        st.alpha = alpha.clamp(0.0, 1.0);
                    }
                });
            }
            StudioEvent::GradientEditorToggleReverse => {
                self.mutate_gradient_draft(|d, _| d.reverse = !d.reverse);
            }
            StudioEvent::GradientEditorPresetName(name) => {
                self.mutate_gradient_draft(|d, _| d.preset_name = name.clone());
            }
            StudioEvent::GradientEditorLoadPreset(id) => {
                self.mutate_gradient_draft(|d, ws| {
                    if let Some(p) = ws.gradient_presets.iter().find(|p| p.id == *id) {
                        d.stops = p.stops.clone();
                        d.alpha_stops = p.alpha_stops.clone();
                        d.select_stop(false, 0, ws.fg_color, ws.bg_color);
                    }
                });
            }
            _ => return false,
        }
        true
    }

    fn mutate_gradient_draft(&mut self, f: impl FnOnce(&mut GradientEditorDraft, &PainterState)) {
        let Some(draft) = self.gradient_editor.as_mut() else {
            return;
        };
        if let Ok(guard) = self.session.lock()
            && let Ok(ws) = guard.slot::<PainterState>()
            && let Ok(ui) = guard.slot::<photon_cz_engine::UiState>()
        {
            f(draft, ws);
            let tr = |k: &str| ui.i18n.tr(ui.locale, k);
            self.snapshot.gradient_editor = Some(draft.to_spec(ws, &tr));
        }
    }
}

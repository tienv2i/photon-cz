//! L6 draft state & interaction handlers for the Gradient Editor Dialog (`Pattern C`).

use photon_painter_engine::painter::{AlphaStop, GradientLayerData, GradientStop, StopColor, sample_gradient_stops};
use photon_painter_engine::{CommandInvocation, LayerKind, PainterDocumentSlot, PainterState, Rgba8};
use photon_painter_ui_iced_kit::StudioEvent;
use photon_painter_ui_kit::{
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
    /// When opened while a live `GradientFill` layer is active, keeps its original data for live preview + Cancel restore.
    pub target_layer_orig: Option<(u64, GradientLayerData)>,
}

impl GradientEditorDraft {
    pub(crate) fn open_from_state(ws: &PainterState, target_layer: Option<(u64, GradientLayerData)>) -> Self {
        let stops = if let Some((_, ref gd)) = target_layer
            && gd.stops.len() >= 2
        {
            gd.stops.clone()
        } else if ws.gradient_stops.len() >= 2 {
            ws.gradient_stops.clone()
        } else {
            vec![GradientStop::fg(0.0), GradientStop::bg(1.0)]
        };
        let alpha_stops = if let Some((_, ref gd)) = target_layer
            && gd.alpha_stops.len() >= 2
        {
            gd.alpha_stops.clone()
        } else if ws.gradient_alpha_stops.len() >= 2 {
            ws.gradient_alpha_stops.clone()
        } else {
            vec![AlphaStop::new(0.0, 1.0), AlphaStop::new(1.0, 1.0)]
        };
        let reverse = target_layer.as_ref().map_or(ws.gradient_reverse, |(_, gd)| gd.reverse);
        let first_c = stops[0].color.resolve(ws.fg_color, ws.bg_color);
        Self {
            stops,
            alpha_stops,
            reverse,
            selected_is_alpha: false,
            selected_index: 0,
            hex_input: format_hex_rgb(first_c),
            preset_name: String::new(),
            target_layer_orig: target_layer,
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
            // Preserve opaque default alpha (1.0) if no alpha stops exist (#20678).
            let alpha = if self.alpha_stops.is_empty() { 1.0 } else { sample[3] };
            self.alpha_stops.push(AlphaStop::new(p, alpha));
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
        let selected_stop = if !self.selected_is_alpha { self.stops.get(self.selected_index) } else { None };
        let selected_rgba = selected_stop.map_or(ws.fg_color, |s| s.color.resolve(ws.fg_color, ws.bg_color));
        let selected_stop_source = match selected_stop.map(|s| s.color) {
            Some(StopColor::Foreground) => "fg",
            Some(StopColor::Background) => "bg",
            _ => "fixed",
        }
        .to_string();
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
            selected_stop_rgba: [selected_rgba.r, selected_rgba.g, selected_rgba.b, selected_rgba.a],
            selected_stop_source,
            pick_color_tooltip: tr("painter.gradient.stop.pick_color"),
            source_label: tr("painter.gradient.stop.source"),
            source_options: vec![
                ("fixed".to_string(), tr("painter.gradient.stop.source.fixed")),
                ("fg".to_string(), tr("painter.gradient.stop.source.fg")),
                ("bg".to_string(), tr("painter.gradient.stop.source.bg")),
            ],
            can_delete_selected,
            color_label: tr("painter.gradient.stop.color"),
            opacity_label: tr("painter.gradient.stop.opacity"),
            location_label: tr("painter.gradient.stop.location"),
            midpoint_label: tr("painter.gradient.stop.midpoint"),
            reverse_label: tr("painter.gradient.reverse"),
            delete_label: tr("painter.gradient.stop.delete"),
            save_preset_label: tr("painter.gradient.presets.new"),
            ok_label: tr("ui.button.ok"),
            cancel_label: tr("ui.button.cancel"),
            presets: popover.presets,
        }
    }
}

pub(crate) fn serialize_stops_json(stops: &[GradientStop]) -> Value {
    Value::Array(
        stops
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

pub(crate) fn serialize_alpha_stops_json(alpha_stops: &[AlphaStop]) -> Value {
    Value::Array(
        alpha_stops.iter().map(|s| json!({ "pos": s.pos, "alpha": s.alpha, "midpoint": s.midpoint })).collect(),
    )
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
                    let active_grad = (ws.gradient_mode == photon_painter_engine::GradientToolMode::Gradient)
                        .then(|| {
                            let docs = guard.slot::<PainterDocumentSlot>().ok()?;
                            let layer = docs.active_doc()?.active_layer()?;
                            if !layer.locked
                                && layer.visible
                                && let LayerKind::GradientFill(ref gd) = layer.kind
                            {
                                Some((layer.id, gd.clone()))
                            } else {
                                None
                            }
                        })
                        .flatten();
                    self.gradient_editor = Some(GradientEditorDraft::open_from_state(ws, active_grad));
                    self.dialog_pos = None;
                    self.dialog_size = None;
                }
                self.refresh_snapshot();
            }
            StudioEvent::GradientEditorCancel => {
                if let Some(draft) = self.gradient_editor.take() {
                    self.gradient_stop_picker = None;
                    if let Some((lid, orig)) = draft.target_layer_orig {
                        self.preview_gradient_layer_data(lid, &orig.stops, &orig.alpha_stops, orig.reverse);
                    }
                }
                self.dialog_pos = None;
                self.dialog_size = None;
                self.refresh_snapshot();
            }
            StudioEvent::GradientEditorConfirm => {
                self.gradient_stop_picker = None;
                if let Some(draft) = self.gradient_editor.take() {
                    let stops_json = draft.stops_json();
                    let alphas_json = draft.alpha_stops_json();
                    let params = json!({
                        "stops": stops_json,
                        "alpha_stops": alphas_json,
                        "reverse": draft.reverse,
                    });
                    self.dialog_pos = None;
                    self.dialog_size = None;
                    if let Some((lid, orig)) = draft.target_layer_orig {
                        self.preview_gradient_layer_data(lid, &orig.stops, &orig.alpha_stops, orig.reverse);
                        self.exec(
                            "grad.editor.layer_commit",
                            CommandInvocation::new(
                                "painter.layer.updateGradientFill",
                                json!({
                                    "layer_id": lid,
                                    "stops": stops_json,
                                    "alpha_stops": alphas_json,
                                    "reverse": draft.reverse,
                                }),
                            ),
                        );
                    }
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
            StudioEvent::GradientEditorOpenColorPicker => {
                let open_info = self.gradient_editor.as_ref().and_then(|draft| {
                    if draft.selected_is_alpha {
                        return None;
                    }
                    let stop = draft.stops.get(draft.selected_index)?;
                    let (fg, bg) = self
                        .session
                        .lock()
                        .ok()
                        .and_then(|g| g.slot::<PainterState>().ok().map(|w| (w.fg_color, w.bg_color)))?;
                    let rgba = stop.color.resolve(fg, bg);
                    Some((draft.selected_index, stop.color, rgba))
                });
                if let Some((stop_idx, orig_color, rgba)) = open_info {
                    self.gradient_stop_picker = Some((stop_idx, orig_color, rgba));
                    self.exec(
                        "grad.editor.open_picker",
                        CommandInvocation::new(
                            "painter.colorPicker.open",
                            json!({
                                "color": [rgba.r, rgba.g, rgba.b, rgba.a],
                                "title_key": "painter.colorPicker.title_stop",
                                "preview_command": "painter.gradient.editor.acceptStopColor",
                                "defer_tool_switch": true,
                            }),
                        ),
                    );
                }
            }
            StudioEvent::GradientEditorSetStopSource(source) => {
                let src = source.as_str();
                self.mutate_gradient_draft(|d, ws| {
                    if d.selected_is_alpha {
                        return;
                    }
                    if let Some(st) = d.stops.get_mut(d.selected_index) {
                        st.color = match src {
                            "fg" => StopColor::Foreground,
                            "bg" => StopColor::Background,
                            _ => StopColor::Fixed(st.color.resolve(ws.fg_color, ws.bg_color)),
                        };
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
        let preview_payload = if let Ok(guard) = self.session.lock()
            && let Ok(ws) = guard.slot::<PainterState>()
            && let Ok(ui) = guard.slot::<photon_painter_engine::UiState>()
        {
            f(draft, ws);
            let tr = |k: &str| ui.i18n.tr(ui.locale, k);
            self.snapshot.gradient_editor = Some(draft.to_spec(ws, &tr));
            draft
                .target_layer_orig
                .as_ref()
                .map(|(lid, _)| (*lid, draft.stops.clone(), draft.alpha_stops.clone(), draft.reverse))
        } else {
            None
        };
        if let Some((lid, stops, alphas, rev)) = preview_payload {
            self.preview_gradient_layer_data(lid, &stops, &alphas, rev);
        }
    }

    pub(crate) fn preview_gradient_layer_data(
        &mut self,
        layer_id: u64,
        stops: &[GradientStop],
        alpha_stops: &[AlphaStop],
        reverse: bool,
    ) {
        let params = json!({
            "layer_id": layer_id,
            "stops": serialize_stops_json(stops),
            "alpha_stops": serialize_alpha_stops_json(alpha_stops),
            "reverse": reverse,
        });
        if let Ok(mut guard) = self.session.lock() {
            let _ = guard.execute(CommandInvocation::new("painter.layer.previewGradientFill", params));
        }
        crate::gpu_cache::sync_stroke_canvas_only(&self.session, &mut self.gpu_cache, &mut self.snapshot);
    }

    pub(crate) fn sync_gradient_stop_picker_command(&mut self, cmd_id: &str) {
        let Some((stop_idx, orig_color, _)) = self.gradient_stop_picker else {
            return;
        };
        match cmd_id {
            "ui.dialog.confirm" | "painter.colorPicker.commit" => {
                self.gradient_stop_picker = None;
            }
            "ui.dialog.cancel" | "painter.colorPicker.close" => {
                self.gradient_stop_picker = None;
                self.mutate_gradient_draft(|d, ws| {
                    if let Some(st) = d.stops.get_mut(stop_idx) {
                        st.color = orig_color;
                        d.sync_hex(ws.fg_color, ws.bg_color);
                    }
                });
            }
            "ui.dialog.reset" => {
                let resolved = self
                    .session
                    .lock()
                    .ok()
                    .and_then(|g| g.slot::<PainterState>().ok().map(|ws| orig_color.resolve(ws.fg_color, ws.bg_color)))
                    .unwrap_or_else(|| Rgba8::rgb(0, 0, 0));
                self.gradient_stop_picker = Some((stop_idx, orig_color, resolved));
                self.mutate_gradient_draft(|d, ws| {
                    if let Some(st) = d.stops.get_mut(stop_idx) {
                        st.color = orig_color;
                        d.sync_hex(ws.fg_color, ws.bg_color);
                    }
                });
            }
            _ => {}
        }
    }

    pub(crate) fn sync_gradient_stop_picker_live(&mut self) {
        let Some((stop_idx, orig_color, last_rgba)) = self.gradient_stop_picker else {
            return;
        };
        let Some(picker) = self.snapshot.color_picker.as_ref() else {
            self.gradient_stop_picker = None;
            return;
        };
        let pending = picker.color;
        if pending != last_rgba {
            self.gradient_stop_picker = Some((stop_idx, orig_color, pending));
            self.mutate_gradient_draft(|d, ws| {
                if let Some(st) = d.stops.get_mut(stop_idx) {
                    st.color = StopColor::Fixed(pending);
                    d.sync_hex(ws.fg_color, ws.bg_color);
                }
            });
        }
    }

    /// Syncs visual Options Bar / preset updates directly onto an active live `GradientFill` layer (1 Undo entry).
    pub(crate) fn maybe_sync_active_gradient_layer(&mut self, command_id: &str, params: &Value) {
        let is_visual_grad_set = command_id == "painter.gradient.set"
            && params.as_object().is_some_and(|obj| {
                ["kind", "preset", "reverse", "dither", "transparency", "method", "stops", "alpha_stops"]
                    .iter()
                    .any(|k| obj.contains_key(*k))
            });
        if !is_visual_grad_set && command_id != "painter.gradient.preset.select" {
            return;
        }
        if !self.is_live_gradient_mode() {
            return;
        }
        let Some(summary) = self.snapshot.active_gradient_layer.clone() else {
            return;
        };
        let sync_params = self.session.lock().ok().and_then(|g| {
            let ws = g.slot::<PainterState>().ok()?;
            let docs = g.slot::<PainterDocumentSlot>().ok()?;
            let layer = docs.active_doc()?.layer(summary.layer_id)?;
            if layer.locked || !layer.visible || !matches!(layer.kind, LayerKind::GradientFill(_)) {
                return None;
            }
            Some(json!({
                "layer_id": summary.layer_id,
                "kind": ws.gradient_kind.id(),
                "reverse": ws.gradient_reverse,
                "dither": ws.gradient_dither,
                "transparency": ws.gradient_transparency,
                "method": ws.gradient_method.id(),
                "stops": serialize_stops_json(&ws.gradient_stops),
                "alpha_stops": serialize_alpha_stops_json(&ws.gradient_alpha_stops),
            }))
        });
        if let Some(p) = sync_params {
            self.exec("grad.options.layer_sync", CommandInvocation::new("painter.layer.updateGradientFill", p));
        }
    }
}

//! Interactive state & preview dispatch for Pattern C **Levels** (`Ctrl+L`) and **Curves** (`Ctrl+M`) dialogs (`L6`).

use photon_painter_engine::painter::{
    AutoLevelsKind, CurvesChannel, CurvesParams, LevelsChannel, LevelsParams, PixelSize, RgbHistogram256,
    SelectionMask, TiledSurface, ToneEyedropper, apply_curves_eyedropper, apply_levels_eyedropper, auto_levels_analyze,
    builtin_curve_presets, smooth_pencil_curve,
};
use photon_painter_ui_iced_kit::{
    CurvesDialogEvent, CurvesDialogSpec, CurvesGraphEvent, CurvesPresetChoice, LevelsDialogEvent, LevelsDialogSpec,
    LevelsGraphEvent, ToneEyedropperSlot,
};
use photon_painter_ui_kit::{
    CurvesGraphSpec, LevelsGraphSpec, LevelsHandle, ToneChannel, insert_or_select_curve_point, move_curve_point,
    nudge_curve_point, remove_curve_point,
};

/// Saved user custom Curves preset held in PainterApp session.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomCurvePreset {
    pub id: String,
    pub name: String,
    pub params: CurvesParams,
}

/// Live editing state for the floating **Levels** dialog (`Ctrl+L`).
#[derive(Clone, Debug)]
pub struct LevelsDialogState {
    pub dialog_id: u64,
    pub channel: ToneChannel,
    pub params: LevelsParams,
    pub histogram: Option<RgbHistogram256>,
    pub live_preview: bool,
    pub eyedropper: Option<ToneEyedropperSlot>,
    pub clipping: Option<LevelsHandle>,
}

impl LevelsDialogState {
    pub fn new(dialog_id: u64, histogram: Option<RgbHistogram256>) -> Self {
        Self {
            dialog_id,
            channel: ToneChannel::Rgb,
            params: LevelsParams::default(),
            histogram,
            live_preview: true,
            eyedropper: None,
            clipping: None,
        }
    }

    pub fn active_channel(&self) -> LevelsChannel {
        match self.channel {
            ToneChannel::Rgb => self.params.master,
            ToneChannel::Red => self.params.red,
            ToneChannel::Green => self.params.green,
            ToneChannel::Blue => self.params.blue,
        }
    }

    pub fn active_channel_mut(&mut self) -> &mut LevelsChannel {
        match self.channel {
            ToneChannel::Rgb => &mut self.params.master,
            ToneChannel::Red => &mut self.params.red,
            ToneChannel::Green => &mut self.params.green,
            ToneChannel::Blue => &mut self.params.blue,
        }
    }

    pub fn to_spec(&self, hist: Option<&RgbHistogram256>, tr: &impl Fn(&str) -> String) -> LevelsDialogSpec {
        let ch = self.active_channel().clamped();
        let bins = histogram_for_channel(self.histogram.as_ref().or(hist), self.channel);
        LevelsDialogSpec {
            dialog_id: self.dialog_id,
            title: tr("painter.menu.image.adj_levels"),
            channel: self.channel,
            channel_labels: [
                tr("painter.adjust.channel.rgb"),
                tr("painter.adjust.channel.red"),
                tr("painter.adjust.channel.green"),
                tr("painter.adjust.channel.blue"),
            ],
            graph: LevelsGraphSpec {
                channel: self.channel,
                histogram: bins,
                in_black: ch.in_black,
                gamma: ch.gamma,
                in_white: ch.in_white,
                out_black: ch.out_black,
                out_white: ch.out_white,
                histogram_height: 92.0,
            },
            label_input: tr("painter.adjust.input_levels"),
            label_output: tr("painter.adjust.output_levels"),
            label_black: tr("painter.filter.black_in"),
            label_gamma: tr("painter.filter.gamma"),
            label_white: tr("painter.filter.white_in"),
            label_auto: tr("painter.adjust.auto"),
            label_preview: tr("ui.button.live_preview"),
            label_reset: tr("ui.button.reset"),
            label_ok: tr("ui.button.ok"),
            label_cancel: tr("ui.button.cancel"),
            tip_eyedropper_black: tr("painter.adjust.eyedropper_black"),
            tip_eyedropper_gray: tr("painter.adjust.eyedropper_gray"),
            tip_eyedropper_white: tr("painter.adjust.eyedropper_white"),
            active_eyedropper: self.eyedropper,
            live_preview: self.live_preview,
        }
    }

    /// Applies a [`LevelsDialogEvent`] and returns `(needs_preview_update, immediate_flush)`.
    pub fn apply_event(&mut self, ev: LevelsDialogEvent) -> (bool, bool) {
        match ev {
            LevelsDialogEvent::SelectChannel(ch) => {
                self.channel = ch;
                (false, false)
            }
            LevelsDialogEvent::Graph(gev) => match gev {
                LevelsGraphEvent::InputChanged { in_black, gamma, in_white, clipping, dragging } => {
                    let ch = self.active_channel_mut();
                    ch.in_black = in_black;
                    ch.gamma = gamma;
                    ch.in_white = in_white;
                    self.clipping = clipping;
                    (true, !dragging || clipping.is_some())
                }
                LevelsGraphEvent::OutputChanged { out_black, out_white, dragging } => {
                    let ch = self.active_channel_mut();
                    ch.out_black = out_black;
                    ch.out_white = out_white;
                    self.clipping = None;
                    (true, !dragging)
                }
            },
            LevelsDialogEvent::SetBlackIn(v) => {
                let ch = self.active_channel_mut();
                ch.in_black = v.clamp(0.0, (ch.in_white - 2.0).max(0.0));
                (true, false)
            }
            LevelsDialogEvent::SetGamma(v) => {
                self.active_channel_mut().gamma = v.clamp(0.1, 9.99);
                (true, false)
            }
            LevelsDialogEvent::SetWhiteIn(v) => {
                let ch = self.active_channel_mut();
                ch.in_white = v.clamp((ch.in_black + 2.0).min(255.0), 255.0);
                (true, false)
            }
            LevelsDialogEvent::SetBlackOut(v) => {
                self.active_channel_mut().out_black = v.clamp(0.0, 255.0);
                (true, false)
            }
            LevelsDialogEvent::SetWhiteOut(v) => {
                self.active_channel_mut().out_white = v.clamp(0.0, 255.0);
                (true, false)
            }
            LevelsDialogEvent::FlushPreview => (true, true),
            LevelsDialogEvent::ToggleEyedropper(slot) => {
                self.eyedropper = if self.eyedropper == Some(slot) { None } else { Some(slot) };
                (false, false)
            }
            LevelsDialogEvent::TogglePreview(on) => {
                self.live_preview = on;
                self.clipping = None;
                (true, true)
            }
            LevelsDialogEvent::Reset => {
                self.params = LevelsParams::default();
                self.clipping = None;
                (true, true)
            }
            LevelsDialogEvent::Auto
            | LevelsDialogEvent::Confirm
            | LevelsDialogEvent::Cancel
            | LevelsDialogEvent::StartDrag => (false, false),
        }
    }

    pub fn apply_eyedropper_sample(&mut self, rgb: [u8; 3]) -> bool {
        let Some(slot) = self.eyedropper.take() else {
            return false;
        };
        apply_levels_eyedropper(&mut self.params, to_engine_eyedropper(slot), rgb);
        true
    }
}

/// Live editing state for the floating **Curves** dialog (`Ctrl+M`).
#[derive(Clone, Debug)]
pub struct CurvesDialogState {
    pub dialog_id: u64,
    pub channel: ToneChannel,
    pub params: CurvesParams,
    pub histogram: Option<RgbHistogram256>,
    pub selected_idx: Option<usize>,
    pub active_preset_id: String,
    pub live_preview: bool,
    pub eyedropper: Option<ToneEyedropperSlot>,
    pub tat_active: bool,
    pub tat_drag: Option<(usize, f32, f32)>,
}

impl CurvesDialogState {
    pub fn new(dialog_id: u64, histogram: Option<RgbHistogram256>) -> Self {
        Self {
            dialog_id,
            channel: ToneChannel::Rgb,
            params: CurvesParams::default(),
            histogram,
            selected_idx: None,
            active_preset_id: "default".to_string(),
            live_preview: true,
            eyedropper: None,
            tat_active: false,
            tat_drag: None,
        }
    }

    pub fn active_channel(&self) -> &CurvesChannel {
        match self.channel {
            ToneChannel::Rgb => &self.params.master,
            ToneChannel::Red => &self.params.red,
            ToneChannel::Green => &self.params.green,
            ToneChannel::Blue => &self.params.blue,
        }
    }

    pub fn active_channel_mut(&mut self) -> &mut CurvesChannel {
        match self.channel {
            ToneChannel::Rgb => &mut self.params.master,
            ToneChannel::Red => &mut self.params.red,
            ToneChannel::Green => &mut self.params.green,
            ToneChannel::Blue => &mut self.params.blue,
        }
    }

    pub fn to_spec(
        &self,
        hist: Option<&RgbHistogram256>,
        custom_presets: &[CustomCurvePreset],
        tr: &impl Fn(&str) -> String,
    ) -> CurvesDialogSpec {
        let ch = self.active_channel();
        let lut = ch.lut();
        let sel_pt = self.selected_idx.and_then(|i| ch.points.get(i).copied());
        let mut presets: Vec<CurvesPresetChoice> = builtin_curve_presets()
            .into_iter()
            .map(|p| CurvesPresetChoice { id: p.id.to_string(), label: tr(p.label_key), is_custom: false })
            .collect();
        for cp in custom_presets {
            presets.push(CurvesPresetChoice { id: cp.id.clone(), label: cp.name.clone(), is_custom: true });
        }
        CurvesDialogSpec {
            dialog_id: self.dialog_id,
            title: tr("painter.menu.image.adj_curves"),
            channel: self.channel,
            channel_labels: [
                tr("painter.adjust.channel.rgb"),
                tr("painter.adjust.channel.red"),
                tr("painter.adjust.channel.green"),
                tr("painter.adjust.channel.blue"),
            ],
            graph: CurvesGraphSpec {
                channel: self.channel,
                histogram: histogram_for_channel(self.histogram.as_ref().or(hist), self.channel),
                points: ch.points.clone(),
                lut,
                pencil: ch.pencil,
                selected_idx: self.selected_idx,
                grid_divisions: 4,
                graph_size: 212.0,
            },
            presets,
            active_preset_id: self.active_preset_id.clone(),
            selected_input: sel_pt.map(|p| (p[0] * 255.0).round().clamp(0.0, 255.0) as u8),
            selected_output: sel_pt.map(|p| (p[1] * 255.0).round().clamp(0.0, 255.0) as u8),
            label_input: tr("painter.curves.input"),
            label_output: tr("painter.curves.output"),
            label_auto: tr("painter.adjust.auto"),
            label_mode_point: tr("painter.curves.mode_point"),
            label_mode_pencil: tr("painter.curves.mode_pencil"),
            label_smooth: tr("painter.curves.smooth"),
            label_tat: tr("painter.curves.tat"),
            label_save_preset: tr("painter.curves.save_preset"),
            label_delete_preset: tr("painter.curves.delete_preset"),
            label_preview: tr("ui.button.live_preview"),
            label_reset: tr("ui.button.reset"),
            label_ok: tr("ui.button.ok"),
            label_cancel: tr("ui.button.cancel"),
            tip_eyedropper_black: tr("painter.adjust.eyedropper_black"),
            tip_eyedropper_gray: tr("painter.adjust.eyedropper_gray"),
            tip_eyedropper_white: tr("painter.adjust.eyedropper_white"),
            active_eyedropper: self.eyedropper,
            tat_active: self.tat_active,
            live_preview: self.live_preview,
        }
    }

    /// Applies a [`CurvesDialogEvent`] and returns `(needs_preview_update, immediate_flush)`.
    pub fn apply_event(&mut self, ev: CurvesDialogEvent, custom_presets: &[CustomCurvePreset]) -> (bool, bool) {
        match ev {
            CurvesDialogEvent::SelectChannel(ch) => {
                self.channel = ch;
                self.selected_idx = None;
                (false, false)
            }
            CurvesDialogEvent::SelectPreset(id) => {
                if let Some(bi) = builtin_curve_presets().into_iter().find(|p| p.id == id) {
                    self.params = bi.params;
                    self.active_preset_id = id;
                    self.selected_idx = None;
                    return (true, true);
                }
                if let Some(cp) = custom_presets.iter().find(|p| p.id == id) {
                    self.params = cp.params.clone();
                    self.active_preset_id = id;
                    self.selected_idx = None;
                    return (true, true);
                }
                (false, false)
            }
            CurvesDialogEvent::Graph(gev) => match gev {
                CurvesGraphEvent::PointsChanged { points, selected, dragging } => {
                    self.active_channel_mut().points = points;
                    self.selected_idx = selected;
                    self.active_preset_id = "custom".to_string();
                    (true, !dragging)
                }
                CurvesGraphEvent::SelectPoint(idx) => {
                    self.selected_idx = idx;
                    (false, false)
                }
            },
            CurvesDialogEvent::SetPencilMode(pencil) => {
                self.active_channel_mut().pencil = pencil;
                if pencil {
                    self.selected_idx = None;
                }
                (true, true)
            }
            CurvesDialogEvent::SmoothPencil => {
                let ch = self.active_channel_mut();
                ch.points = smooth_pencil_curve(&ch.points);
                (true, true)
            }
            CurvesDialogEvent::SetSelectedInput(v) => {
                if let Some(idx) = self.selected_idx {
                    let ch = self.active_channel_mut();
                    if let Some(&[_, y]) = ch.points.get(idx) {
                        let (pts, next) = move_curve_point(&ch.points, idx, v / 255.0, y);
                        ch.points = pts;
                        self.selected_idx = Some(next);
                        self.active_preset_id = "custom".to_string();
                        return (true, false);
                    }
                }
                (false, false)
            }
            CurvesDialogEvent::SetSelectedOutput(v) => {
                if let Some(idx) = self.selected_idx {
                    let ch = self.active_channel_mut();
                    if let Some(&[x, _]) = ch.points.get(idx) {
                        let (pts, next) = move_curve_point(&ch.points, idx, x, v / 255.0);
                        ch.points = pts;
                        self.selected_idx = Some(next);
                        self.active_preset_id = "custom".to_string();
                        return (true, false);
                    }
                }
                (false, false)
            }
            CurvesDialogEvent::FlushPreview => (true, true),
            CurvesDialogEvent::ToggleEyedropper(slot) => {
                self.eyedropper = if self.eyedropper == Some(slot) { None } else { Some(slot) };
                if self.eyedropper.is_some() {
                    self.tat_active = false;
                }
                (false, false)
            }
            CurvesDialogEvent::ToggleTat => {
                self.tat_active = !self.tat_active;
                if self.tat_active {
                    self.eyedropper = None;
                }
                (false, false)
            }
            CurvesDialogEvent::TogglePreview(on) => {
                self.live_preview = on;
                (true, true)
            }
            CurvesDialogEvent::Reset => {
                self.params = CurvesParams::default();
                self.selected_idx = None;
                self.active_preset_id = "default".to_string();
                (true, true)
            }
            CurvesDialogEvent::Auto
            | CurvesDialogEvent::SavePreset
            | CurvesDialogEvent::DeletePreset
            | CurvesDialogEvent::Confirm
            | CurvesDialogEvent::Cancel
            | CurvesDialogEvent::StartDrag => (false, false),
        }
    }

    pub fn apply_eyedropper_sample(&mut self, rgb: [u8; 3]) -> bool {
        let Some(slot) = self.eyedropper.take() else {
            return false;
        };
        apply_curves_eyedropper(&mut self.params, to_engine_eyedropper(slot), rgb);
        self.active_preset_id = "custom".to_string();
        true
    }

    /// Starts an On-Image Target Adjustment Tool (TAT) drag from a sampled pixel luminance/channel.
    pub fn begin_tat_drag(&mut self, rgb: [u8; 3], start_y: f32) -> bool {
        let sample = match self.channel {
            ToneChannel::Rgb => {
                (0.299 * f32::from(rgb[0]) + 0.587 * f32::from(rgb[1]) + 0.114 * f32::from(rgb[2])) / 255.0
            }
            ToneChannel::Red => f32::from(rgb[0]) / 255.0,
            ToneChannel::Green => f32::from(rgb[1]) / 255.0,
            ToneChannel::Blue => f32::from(rgb[2]) / 255.0,
        };
        let ch = self.active_channel_mut();
        ch.pencil = false;
        let y0 = f32::from(ch.lut()[(sample * 255.0).round().clamp(0.0, 255.0) as usize]) / 255.0;
        let (pts, idx) = insert_or_select_curve_point(&ch.points, sample, y0, 0.03);
        ch.points = pts;
        self.selected_idx = Some(idx);
        self.tat_drag = Some((idx, start_y, y0));
        self.active_preset_id = "custom".to_string();
        true
    }

    /// Updates the TAT curve point as the user drags vertically on the canvas (up = brighter).
    pub fn update_tat_drag(&mut self, cur_y: f32) -> bool {
        let Some((idx, start_y, base_y)) = self.tat_drag else {
            return false;
        };
        let delta = (start_y - cur_y) / 180.0;
        let target_y = (base_y + delta).clamp(0.0, 1.0);
        let ch = self.active_channel_mut();
        let Some(&[x, _]) = ch.points.get(idx) else {
            return false;
        };
        let (pts, next) = move_curve_point(&ch.points, idx, x, target_y);
        ch.points = pts;
        self.selected_idx = Some(next);
        true
    }

    /// Nudges or deletes the selected curve control point via keyboard (`Arrow` / `Delete`).
    pub fn handle_key(&mut self, dx: i32, dy: i32, delete: bool) -> bool {
        let Some(idx) = self.selected_idx else {
            return false;
        };
        let ch = self.active_channel_mut();
        if ch.pencil {
            return false;
        }
        if delete {
            if let Some(pts) = remove_curve_point(&ch.points, idx) {
                ch.points = pts;
                self.selected_idx = None;
                self.active_preset_id = "custom".to_string();
                return true;
            }
            return false;
        }
        let (pts, next) = nudge_curve_point(&ch.points, idx, dx, dy);
        ch.points = pts;
        self.selected_idx = Some(next);
        self.active_preset_id = "custom".to_string();
        true
    }
}

/// Renders an Alt-drag Levels clipping mask preview onto `base` (PhotoCraft `levels_clipping.rs`).
pub fn render_levels_clipping_preview(
    base: &TiledSurface,
    size: PixelSize,
    mask: Option<&SelectionMask>,
    params: LevelsParams,
    handle: LevelsHandle,
) -> TiledSurface {
    let show_black = handle == LevelsHandle::InputBlack;
    let m_lo = params.master.in_black.round() as u8;
    let m_hi = params.master.in_white.round() as u8;
    let r_lo = params.red.in_black.round() as u8;
    let r_hi = params.red.in_white.round() as u8;
    let g_lo = params.green.in_black.round() as u8;
    let g_hi = params.green.in_white.round() as u8;
    let b_lo = params.blue.in_black.round() as u8;
    let b_hi = params.blue.in_white.round() as u8;

    photon_painter_engine::painter::adjustments::map_masked_rgba(base, size, mask, |px| {
        if show_black {
            let cr = px[0] <= r_lo || px[0] <= m_lo;
            let cg = px[1] <= g_lo || px[1] <= m_lo;
            let cb = px[2] <= b_lo || px[2] <= m_lo;
            [if cr { 0 } else { 255 }, if cg { 0 } else { 255 }, if cb { 0 } else { 255 }, px[3]]
        } else {
            let cr = px[0] >= r_hi || px[0] >= m_hi;
            let cg = px[1] >= g_hi || px[1] >= m_hi;
            let cb = px[2] >= b_hi || px[2] >= m_hi;
            [if cr { 255 } else { 0 }, if cg { 255 } else { 0 }, if cb { 255 } else { 0 }, px[3]]
        }
    })
}

/// Converts [`AutoLevelsKind`] analysis on a surface into [`CurvesParams`] black/white endpoints.
pub fn auto_curves_from_surface(surf: &TiledSurface, size: PixelSize, mask: Option<&SelectionMask>) -> CurvesParams {
    let lv = auto_levels_analyze(surf, size, mask, AutoLevelsKind::Tone);
    let to_curve = |c: LevelsChannel| CurvesChannel {
        points: vec![[(c.in_black / 255.0).clamp(0.0, 0.98), 0.0], [(c.in_white / 255.0).clamp(0.02, 1.0), 1.0]],
        pencil: false,
    };
    CurvesParams {
        master: CurvesChannel::default(),
        red: to_curve(lv.red),
        green: to_curve(lv.green),
        blue: to_curve(lv.blue),
    }
}

fn histogram_for_channel(hist: Option<&RgbHistogram256>, ch: ToneChannel) -> Vec<u32> {
    let Some(h) = hist else {
        return Vec::new();
    };
    match ch {
        ToneChannel::Rgb => h.bins_luma.to_vec(),
        ToneChannel::Red => h.bins_r.to_vec(),
        ToneChannel::Green => h.bins_g.to_vec(),
        ToneChannel::Blue => h.bins_b.to_vec(),
    }
}

const fn to_engine_eyedropper(slot: ToneEyedropperSlot) -> ToneEyedropper {
    match slot {
        ToneEyedropperSlot::Black => ToneEyedropper::Black,
        ToneEyedropperSlot::Gray => ToneEyedropper::Gray,
        ToneEyedropperSlot::White => ToneEyedropper::White,
    }
}

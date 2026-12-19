//! Linked Width / Height / Ratio dialog card with `[px/%/...]` units, real Lock icon toggles,
//! Presets dropdown, Image Size `Mode`/`Filter`, and Canvas Size 3×3 `Anchor` grid (`L6`).

use iced::widget::{column, container, pick_list, row, text};
use iced::{Alignment, Element, Length};
use photon_painter_engine::{
    ButtonVariant, CanvasAnchor, CanvasBgChoice, DialogChoice, ImageResizeMode, LORA_768_PRESETS, LORA_1024_PRESETS,
    PAPER_PRESETS, ResampleFilter, STANDARD_SIZE_PRESETS, SizeBinding, SizeField, SizeUnit, find_size_preset,
};
use photon_painter_ui_iced_kit::ThemeTokens;
use photon_painter_ui_iced_kit::kit::{
    anchor_grid, form_action_button, form_close_button, form_input_field, size_lock_button,
};

/// Events emitted by the linked Image Size / Canvas Size modal card.
#[derive(Clone, Debug)]
pub enum SizeDialogMsg {
    WidthText(String),
    HeightText(String),
    RatioText(String),
    WidthUnit(SizeUnit),
    HeightUnit(SizeUnit),
    ToggleLock(SizeField),
    Preset(String),
    DpiText(String),
    Mode(String),
    Filter(String),
    Anchor(String),
    BgChoice(String),
    BgColor(String),
    Reset,
    Apply,
    Ok,
    Cancel,
}

/// Interactive view state for `painter.image_size` and `painter.canvas_size`.
#[derive(Clone, Debug)]
pub struct SizeDialogState {
    pub is_image_size: bool,
    pub orig_w: u32,
    pub orig_h: u32,
    pub orig_dpi: u16,
    pub orig_bg_rgba: [u8; 4],
    pub binding: SizeBinding,
    pub preset_id: String,
    pub dpi_text: String,
    pub mode: ImageResizeMode,
    pub filter: ResampleFilter,
    pub anchor: CanvasAnchor,
    pub bg_choice: CanvasBgChoice,
    pub bg_color: String,
    pub error: Option<String>,
    pub dialog_id: u64,
    pub labels: std::collections::BTreeMap<String, String>,
}

impl SizeDialogState {
    pub fn new(dialog_id: u64, is_image_size: bool, w: u32, h: u32, dpi: u16, bg_rgba: [u8; 4]) -> Self {
        let default_hex = if bg_rgba[3] > 0 {
            format!("#{:02X}{:02X}{:02X}", bg_rgba[0], bg_rgba[1], bg_rgba[2])
        } else {
            "#FFFFFF".to_string()
        };
        Self {
            is_image_size,
            orig_w: w.max(1),
            orig_h: h.max(1),
            orig_dpi: dpi.clamp(1, 2400),
            orig_bg_rgba: bg_rgba,
            binding: SizeBinding::new(w, h, dpi, is_image_size),
            preset_id: "custom".to_string(),
            dpi_text: dpi.clamp(1, 2400).to_string(),
            mode: ImageResizeMode::Exact,
            filter: ResampleFilter::Lanczos,
            anchor: CanvasAnchor::Center,
            bg_choice: CanvasBgChoice::KeepCurrent,
            bg_color: default_hex,
            error: None,
            dialog_id,
            labels: std::collections::BTreeMap::new(),
        }
    }

    pub fn tr(&self, key: &str) -> String {
        self.labels.get(key).cloned().unwrap_or_else(|| key.to_string())
    }

    pub fn sync_labels(&mut self, tr: impl Fn(&str) -> String) {
        let keys = [
            "painter.menu.image.size",
            "painter.menu.image.canvas_size",
            "painter.dialog.width",
            "painter.dialog.height",
            "painter.dialog.width_px",
            "painter.dialog.height_px",
            "painter.dialog.invalid_number",
            "painter.dialog.ratio",
            "painter.dialog.presets",
            "painter.dialog.preset_custom",
            "painter.dialog.lock",
            "painter.dialog.unlock",
            "painter.dialog.anchor",
            "painter.dialog.bg_fill",
            "painter.dialog.bg_color",
            "painter.dialog.bg_keep_current",
            "painter.dialog.bg_transparent",
            "painter.dialog.bg_white",
            "painter.dialog.bg_black",
            "painter.dialog.bg_custom",
            "painter.dialog.invalid_bg_color",
            "painter.new_doc.resolution",
            "painter.resize.mode",
            "painter.resize.mode.exact",
            "painter.resize.mode.pad_fill",
            "painter.resize.filter",
            "painter.resize.filter.nearest",
            "painter.resize.filter.bilinear",
            "painter.resize.filter.bicubic",
            "painter.resize.filter.bicubic_smoother",
            "painter.resize.filter.bicubic_sharper",
            "painter.resize.filter.bicubic_automatic",
            "painter.resize.filter.gaussian",
            "painter.resize.filter.lanczos",
            "ui.button.reset",
            "ui.button.ok",
            "ui.button.apply",
            "ui.button.cancel",
        ];
        self.labels.clear();
        for key in keys {
            self.labels.insert(key.to_string(), tr(key));
        }
        for anchor in CanvasAnchor::ALL {
            let k = format!("painter.transform.anchor.{}", anchor.id());
            self.labels.insert(k.clone(), tr(&k));
        }
    }

    pub fn reset(&mut self) {
        let default_hex = if self.orig_bg_rgba[3] > 0 {
            format!("#{:02X}{:02X}{:02X}", self.orig_bg_rgba[0], self.orig_bg_rgba[1], self.orig_bg_rgba[2])
        } else {
            "#FFFFFF".to_string()
        };
        self.binding = SizeBinding::new(self.orig_w, self.orig_h, self.orig_dpi, self.is_image_size);
        self.preset_id = "custom".to_string();
        self.dpi_text = self.orig_dpi.to_string();
        self.mode = ImageResizeMode::Exact;
        self.filter = ResampleFilter::Lanczos;
        self.anchor = CanvasAnchor::Center;
        self.bg_choice = CanvasBgChoice::KeepCurrent;
        self.bg_color = default_hex;
        self.error = None;
    }

    pub fn apply_event(&mut self, msg: &SizeDialogMsg) {
        match msg {
            SizeDialogMsg::WidthText(t) => {
                self.preset_id = "custom".to_string();
                self.apply_dim_text(SizeField::Width, t);
            }
            SizeDialogMsg::HeightText(t) => {
                self.preset_id = "custom".to_string();
                self.apply_dim_text(SizeField::Height, t);
            }
            SizeDialogMsg::RatioText(t) => {
                self.preset_id = "custom".to_string();
                self.binding.apply_ratio_text(t);
            }
            SizeDialogMsg::WidthUnit(u) => {
                self.binding.width_unit = *u;
                self.sync_unit_text(SizeField::Width);
            }
            SizeDialogMsg::HeightUnit(u) => {
                self.binding.height_unit = *u;
                self.sync_unit_text(SizeField::Height);
            }
            SizeDialogMsg::ToggleLock(f) => {
                self.binding.toggle_lock(*f);
            }
            SizeDialogMsg::Preset(id) => {
                self.error = None;
                self.preset_id = id.clone();
                if let Some(p) = find_size_preset(id) {
                    self.binding.apply_preset(p);
                    self.sync_unit_text(SizeField::Width);
                    self.sync_unit_text(SizeField::Height);
                }
            }
            SizeDialogMsg::DpiText(t) => {
                self.error = None;
                self.dpi_text = t.clone();
                if let Ok(d) = t.trim().parse::<u16>()
                    && (1..=2400).contains(&d)
                {
                    self.binding.set_dpi(d);
                    self.sync_unit_text(SizeField::Width);
                    self.sync_unit_text(SizeField::Height);
                }
            }
            SizeDialogMsg::Mode(id) => {
                if let Some(m) = ImageResizeMode::from_id(id) {
                    self.mode = m;
                }
            }
            SizeDialogMsg::Filter(id) => {
                if let Some(f) = ResampleFilter::from_id(id) {
                    self.filter = f;
                }
            }
            SizeDialogMsg::Anchor(id) => {
                if let Some(a) = CanvasAnchor::from_id(id) {
                    self.anchor = a;
                }
            }
            SizeDialogMsg::BgChoice(id) => {
                if let Some(b) = CanvasBgChoice::from_id(id) {
                    self.bg_choice = b;
                    self.error = None;
                }
            }
            SizeDialogMsg::BgColor(c) => {
                self.bg_color = c.clone();
                self.error = None;
            }
            SizeDialogMsg::Reset => self.reset(),
            SizeDialogMsg::Apply | SizeDialogMsg::Ok | SizeDialogMsg::Cancel => {}
        }
    }

    fn apply_dim_text(&mut self, field: SizeField, text: &str) {
        self.error = None;
        let is_w = field == SizeField::Width;
        let unit = if is_w { self.binding.width_unit } else { self.binding.height_unit };
        let base_px = f64::from(if is_w { self.orig_w } else { self.orig_h });
        if is_w {
            self.binding.width_text = text.to_owned();
        } else {
            self.binding.height_text = text.to_owned();
        }
        if unit == SizeUnit::Percent {
            if let Ok(pct) = text.trim().parse::<f64>()
                && pct.is_finite()
                && pct > 0.0
                && self.binding.is_editable(field)
            {
                let px = unit.to_pixels_with_base(pct, self.binding.dpi, base_px).round().clamp(1.0, 32_768.0);
                let prev_unit = unit;
                if is_w {
                    self.binding.width_unit = SizeUnit::Px;
                } else {
                    self.binding.height_unit = SizeUnit::Px;
                }
                self.binding.set_field_value(field, px);
                if is_w {
                    self.binding.width_unit = prev_unit;
                } else {
                    self.binding.height_unit = prev_unit;
                }
                self.sync_unit_text(if is_w { SizeField::Height } else { SizeField::Width });
            }
        } else if is_w {
            self.binding.apply_width_text(text);
            self.sync_unit_text(SizeField::Height);
        } else {
            self.binding.apply_height_text(text);
            self.sync_unit_text(SizeField::Width);
        }
    }

    pub fn validate_inputs(&self) -> Option<String> {
        let valid_pos = |s: &str| s.trim().parse::<f64>().is_ok_and(|v| v.is_finite() && v > 0.0);
        if !valid_pos(&self.binding.width_text) || !valid_pos(&self.binding.height_text) {
            return Some(self.tr("painter.dialog.invalid_number"));
        }
        if self.is_image_size && self.dpi_text.trim().parse::<u16>().ok().is_none_or(|d| !(1..=2400).contains(&d)) {
            return Some(self.tr("painter.dialog.invalid_number"));
        }
        if self.bg_choice == CanvasBgChoice::Custom && photon_painter_engine::parse_hex_rgb(&self.bg_color).is_none() {
            return Some(self.tr("painter.dialog.invalid_bg_color"));
        }
        None
    }

    pub fn refresh_after_apply(&mut self, w: u32, h: u32, dpi: u16, bg_rgba: [u8; 4]) {
        self.orig_w = w;
        self.orig_h = h;
        self.orig_dpi = dpi;
        self.orig_bg_rgba = bg_rgba;
        self.error = None;
        self.sync_unit_text(SizeField::Width);
        self.sync_unit_text(SizeField::Height);
    }

    fn sync_unit_text(&mut self, field: SizeField) {
        let is_w = field == SizeField::Width;
        let unit = if is_w { self.binding.width_unit } else { self.binding.height_unit };
        let px = if is_w { self.binding.width_px } else { self.binding.height_px };
        let base_px = f64::from(if is_w { self.orig_w } else { self.orig_h });
        let formatted = unit.format_value(unit.from_pixels_with_base(px, self.binding.dpi, base_px));
        if is_w {
            self.binding.width_text = formatted;
        } else {
            self.binding.height_text = formatted;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct UnitChoice(SizeUnit);

impl std::fmt::Display for UnitChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0.label())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PresetChoice {
    id: String,
    label: String,
}

impl std::fmt::Display for PresetChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

/// Renders the linked Image Size / Canvas Size modal card using shared `ui-iced-kit` widgets.
pub fn size_dialog_card<'a>(
    tokens: ThemeTokens,
    state: &'a SizeDialogState,
    max_h: f32,
    tr: impl Fn(&str) -> String,
    map: fn(SizeDialogMsg) -> super::workspace::PainterMsg,
) -> Element<'a, super::workspace::PainterMsg> {
    let label_w = Length::Fixed(128.0);
    let unit_opts: Vec<UnitChoice> = SizeUnit::ALL.into_iter().map(UnitChoice).collect();
    let title = tr(if state.is_image_size { "painter.menu.image.size" } else { "painter.menu.image.canvas_size" });
    let lock_tip = tr("painter.dialog.lock");
    let unlock_tip = tr("painter.dialog.unlock");

    let mk_lock_btn = |field: SizeField| -> Element<'a, super::workspace::PainterMsg> {
        let locked = state.binding.is_locked(field);
        let tip = if locked { unlock_tip.clone() } else { lock_tip.clone() };
        size_lock_button(tokens, locked, tip, map(SizeDialogMsg::ToggleLock(field)))
    };

    // Width row: [________] [px/% ▾] [Lock]
    let w_enabled = state.binding.is_editable(SizeField::Width);
    let w_placeholder = tr("painter.dialog.width");
    let w_label = format!("{} ({})", w_placeholder, state.binding.width_unit.label());
    let w_input = form_input_field(
        tokens,
        "",
        &state.binding.width_text,
        w_enabled.then_some(move |s| map(SizeDialogMsg::WidthText(s))),
    );
    let w_unit_dd = pick_list(unit_opts.clone(), Some(UnitChoice(state.binding.width_unit)), move |u: UnitChoice| {
        map(SizeDialogMsg::WidthUnit(u.0))
    })
    .width(Length::Fixed(58.0))
    .text_size(tokens.raw.font_size_sm)
    .padding([4, 6])
    .style(move |_, st| tokens.pick_list_style(st))
    .menu_style(move |_| tokens.pick_menu_style());
    let w_row = row![
        container(text(w_label).size(tokens.raw.font_size_sm).color(tokens.text_muted)).width(label_w),
        w_input,
        w_unit_dd,
        mk_lock_btn(SizeField::Width),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    // Height row: [________] [px/% ▾] [Lock]
    let h_enabled = state.binding.is_editable(SizeField::Height);
    let h_placeholder = tr("painter.dialog.height");
    let h_label = format!("{} ({})", h_placeholder, state.binding.height_unit.label());
    let h_input = form_input_field(
        tokens,
        "",
        &state.binding.height_text,
        h_enabled.then_some(move |s| map(SizeDialogMsg::HeightText(s))),
    );
    let h_unit_dd = pick_list(unit_opts, Some(UnitChoice(state.binding.height_unit)), move |u: UnitChoice| {
        map(SizeDialogMsg::HeightUnit(u.0))
    })
    .width(Length::Fixed(58.0))
    .text_size(tokens.raw.font_size_sm)
    .padding([4, 6])
    .style(move |_, st| tokens.pick_list_style(st))
    .menu_style(move |_| tokens.pick_menu_style());
    let h_row = row![
        container(text(h_label).size(tokens.raw.font_size_sm).color(tokens.text_muted)).width(label_w),
        h_input,
        h_unit_dd,
        mk_lock_btn(SizeField::Height),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    // Ratio row: [________] [Lock]
    let r_enabled = state.binding.is_editable(SizeField::Ratio);
    let r_input = form_input_field(
        tokens,
        "16:9 / 1.5",
        &state.binding.ratio_text,
        r_enabled.then_some(move |s| map(SizeDialogMsg::RatioText(s))),
    );
    let r_row = row![
        container(text(tr("painter.dialog.ratio")).size(tokens.raw.font_size_sm).color(tokens.text_muted))
            .width(label_w),
        r_input,
        mk_lock_btn(SizeField::Ratio),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    // Presets dropdown
    let mut preset_choices = vec![PresetChoice { id: "custom".to_string(), label: tr("painter.dialog.preset_custom") }];
    for p in STANDARD_SIZE_PRESETS {
        preset_choices
            .push(PresetChoice { id: p.id.to_string(), label: format!("{} ({}×{})", p.label, p.width, p.height) });
    }
    for p in PAPER_PRESETS {
        preset_choices.push(PresetChoice { id: p.id.to_string(), label: p.label.to_string() });
    }
    for p in LORA_1024_PRESETS {
        preset_choices.push(PresetChoice {
            id: p.id.to_string(),
            label: format!("LoRA 1024 · {} ({}×{})", p.label, p.width, p.height),
        });
    }
    for p in LORA_768_PRESETS {
        preset_choices.push(PresetChoice {
            id: p.id.to_string(),
            label: format!("LoRA 768 · {} ({}×{})", p.label, p.width, p.height),
        });
    }
    let sel_preset =
        preset_choices.iter().find(|c| c.id == state.preset_id).cloned().or_else(|| preset_choices.first().cloned());
    let preset_row = row![
        container(text(tr("painter.dialog.presets")).size(tokens.raw.font_size_sm).color(tokens.text_muted))
            .width(label_w),
        pick_list(preset_choices, sel_preset, move |c: PresetChoice| map(SizeDialogMsg::Preset(c.id)))
            .width(Length::Fill)
            .text_size(tokens.raw.font_size_sm)
            .padding([5, 8])
            .style(move |_, st| tokens.pick_list_style(st))
            .menu_style(move |_| tokens.pick_menu_style()),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let mut body = column![w_row, h_row, r_row, preset_row].spacing(8).width(Length::Fill);

    if state.is_image_size {
        let dpi_row = row![
            container(text(tr("painter.new_doc.resolution")).size(tokens.raw.font_size_sm).color(tokens.text_muted))
                .width(label_w),
            form_input_field(tokens, "72", &state.dpi_text, Some(move |s| map(SizeDialogMsg::DpiText(s)))),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let mode_opts: Vec<DialogChoice> = ImageResizeMode::ALL
            .into_iter()
            .map(|m| DialogChoice { value: m.id().to_owned(), label: tr(m.i18n_key()) })
            .collect();
        let mode_sel = mode_opts.iter().find(|c| c.value == state.mode.id()).cloned();
        let mode_row = row![
            container(text(tr("painter.resize.mode")).size(tokens.raw.font_size_sm).color(tokens.text_muted))
                .width(label_w),
            pick_list(mode_opts, mode_sel, move |c: DialogChoice| map(SizeDialogMsg::Mode(c.value)))
                .width(Length::Fill)
                .text_size(tokens.raw.font_size_sm)
                .padding([5, 8])
                .style(move |_, st| tokens.pick_list_style(st))
                .menu_style(move |_| tokens.pick_menu_style()),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let filter_opts: Vec<DialogChoice> = ResampleFilter::ALL
            .into_iter()
            .map(|f| DialogChoice { value: f.id().to_owned(), label: tr(f.i18n_key()) })
            .collect();
        let filter_sel = filter_opts.iter().find(|c| c.value == state.filter.id()).cloned();
        let filter_row = row![
            container(text(tr("painter.resize.filter")).size(tokens.raw.font_size_sm).color(tokens.text_muted))
                .width(label_w),
            pick_list(filter_opts, filter_sel, move |c: DialogChoice| map(SizeDialogMsg::Filter(c.value)))
                .width(Length::Fill)
                .text_size(tokens.raw.font_size_sm)
                .padding([5, 8])
                .style(move |_, st| tokens.pick_list_style(st))
                .menu_style(move |_| tokens.pick_menu_style()),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        body = body.push(dpi_row).push(mode_row).push(filter_row);
    } else {
        let anchor_opts: [DialogChoice; 9] = std::array::from_fn(|i| {
            let key = CanvasAnchor::ALL[i].id();
            DialogChoice { value: key.to_owned(), label: tr(&format!("painter.transform.anchor.{key}")) }
        });
        let anchor_row = row![
            container(text(tr("painter.dialog.anchor")).size(tokens.raw.font_size_sm).color(tokens.text_muted))
                .width(label_w),
            anchor_grid(tokens, &anchor_opts, state.anchor.id(), true, move |v| map(SizeDialogMsg::Anchor(v))),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        body = body.push(anchor_row);
    }

    // Background + Custom Color
    let bg_opts: Vec<DialogChoice> = CanvasBgChoice::ALL
        .into_iter()
        .map(|c| DialogChoice { value: c.id().to_owned(), label: tr(c.i18n_key()) })
        .collect();
    let bg_sel = bg_opts.iter().find(|c| c.value == state.bg_choice.id()).cloned();
    let bg_row = row![
        container(text(tr("painter.dialog.bg_fill")).size(tokens.raw.font_size_sm).color(tokens.text_muted))
            .width(label_w),
        pick_list(bg_opts, bg_sel, move |c: DialogChoice| map(SizeDialogMsg::BgChoice(c.value)))
            .width(Length::Fill)
            .text_size(tokens.raw.font_size_sm)
            .padding([5, 8])
            .style(move |_, st| tokens.pick_list_style(st))
            .menu_style(move |_| tokens.pick_menu_style()),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    body = body.push(bg_row);

    if state.bg_choice == CanvasBgChoice::Custom {
        let color_row = row![
            container(text(tr("painter.dialog.bg_color")).size(tokens.raw.font_size_sm).color(tokens.text_muted))
                .width(label_w),
            form_input_field(tokens, "#FFFFFF", &state.bg_color, Some(move |s| map(SizeDialogMsg::BgColor(s)))),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        body = body.push(color_row);
    }

    if let Some(err) = state.error.as_ref() {
        body = body.push(text(err.clone()).size(tokens.raw.font_size_sm).color(tokens.danger));
    }

    let mk_btn = |inspect_id: &str, label: String, variant: ButtonVariant, msg: SizeDialogMsg| {
        photon_painter_ui_iced_kit::inspect_target(
            photon_painter_ui_iced_kit::InspectMeta::new(inspect_id, "button")
                .layer(photon_painter_ui_iced_kit::InspectLayer::Modal),
            form_action_button(tokens, label, variant, map(msg)),
        )
    };

    let footer = row![
        mk_btn("dialog.size.reset", tr("ui.button.reset"), ButtonVariant::Secondary, SizeDialogMsg::Reset),
        iced::widget::space::horizontal(),
        mk_btn("dialog.size.ok", tr("ui.button.ok"), ButtonVariant::Primary, SizeDialogMsg::Ok),
        mk_btn("dialog.size.apply", tr("ui.button.apply"), ButtonVariant::Secondary, SizeDialogMsg::Apply),
        mk_btn("dialog.size.cancel", tr("ui.button.cancel"), ButtonVariant::Secondary, SizeDialogMsg::Cancel),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let header = row![
        text(title).size(tokens.raw.font_size_lg).color(tokens.text),
        iced::widget::space::horizontal(),
        form_close_button(tokens, map(SizeDialogMsg::Cancel)),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let body_scroll = iced::widget::scrollable(body).height(Length::Shrink);

    container(column![header, body_scroll, footer].spacing(12).width(Length::Fill))
        .width(Length::Fixed(460.0))
        .max_height(max_h)
        .padding(16)
        .style(move |_| tokens.panel_style())
        .into()
}

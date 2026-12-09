//! Shared `egui` component kit backed 100% by `photon-cz-ui-kit` tokens, button styles, and dialog specs.

use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin, Order, Pos2, Rect,
    ResizeDirection, RichText, Sense, Stroke, Vec2, ViewportCommand, WidgetText, epaint::StrokeKind,
};
use photon_cz_engine::{ButtonVariant, DialogFieldKind, IconId};
use photon_cz_ui_kit::{
    ButtonInteractState, ButtonModel, ButtonSize, ContextMenuEntry, ContextMenuMetrics, DialogFieldModel,
    DialogMetrics, TitlebarDoubleClickAction, ToggleSwitchMetrics, WindowChromeConfig, WindowChromeMetrics,
    WindowControlButton, resolve_button_style, resolve_input_style, segment_edge,
};
use serde_json::json;

use crate::snapshot::{UiMessage, UiSnapshot};
use crate::theme::{ThemeTokens, to_color32};

pub use crate::pill::floating_pill_bar;

/// Renders a compact vector-icon action button strictly bound to a registered `control_id` in `UiState`.
pub fn action_icon_button(
    ui: &mut egui::Ui,
    tokens: ThemeTokens,
    snap: &UiSnapshot,
    control_id: &str,
    active: bool,
    out_msgs: &mut Vec<UiMessage>,
) {
    let model = ButtonModel::from_control(snap.control(control_id), control_id, active);
    let enabled = model.enabled && !snap.is_ui_locked() && ui.is_enabled();
    let size = Vec2::new(26.0, ButtonSize::Compact.min_height());
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, mut resp) = ui.allocate_exact_size(size, sense);
    if enabled && resp.hovered() {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    let state = interact_state(enabled, &resp);
    let style = resolve_button_style(&tokens.raw, model.variant, model.active, state);
    let p = ui.painter_at(rect);
    let cr = CornerRadius::same(style.radius as u8);
    if style.background.a > 0 {
        p.rect_filled(rect, cr, to_color32(style.background));
    }
    if style.border_color.a > 0 {
        p.rect_stroke(rect, cr, Stroke::new(style.border_width, to_color32(style.border_color)), StrokeKind::Inside);
    }
    if let Some(icon) = model.icon {
        paint_icon(&p, Rect::from_center_size(rect.center(), Vec2::splat(15.0)), to_color32(style.text_color), icon);
    }
    if let Some(tip) = model.tooltip {
        resp = resp.on_hover_text(tip);
    }
    if enabled && resp.clicked() {
        out_msgs.push(UiMessage::TriggerControl { control_id: model.id });
    }
}

/// Renders a themed toolbar/action button strictly bound to a registered `control_id` in `UiState`.
pub fn action_button(
    ui: &mut egui::Ui,
    tokens: ThemeTokens,
    snap: &UiSnapshot,
    control_id: &str,
    active: bool,
    out_msgs: &mut Vec<UiMessage>,
) {
    let model = ButtonModel::from_control(snap.control(control_id), control_id, active);
    let enabled = model.enabled && !snap.is_ui_locked() && ui.is_enabled();
    let clicked = render_kit_button(
        ui,
        tokens,
        &model.label,
        model.variant,
        model.active,
        enabled,
        ButtonSize::Compact,
        0.0,
        model.tooltip.as_deref(),
    );
    if clicked {
        out_msgs.push(UiMessage::TriggerControl { control_id: model.id });
    }
}

/// Measures the exact width [`action_button`] will occupy for centered toolbar layout math.
pub fn measure_action_button_width(ui: &egui::Ui, tokens: ThemeTokens, snap: &UiSnapshot, control_id: &str) -> f32 {
    let model = ButtonModel::from_control(snap.control(control_id), control_id, false);
    let pad = ButtonSize::Compact.padding();
    let font = FontId::proportional(ButtonSize::Compact.font_size(&tokens.raw));
    let galley = WidgetText::from(RichText::new(&model.label).font(font)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    galley.size().x + pad[0] * 2.0
}

/// Renders a vector icon button (`Minimize`, `Maximize`, `Close`, ...) sized uniformly with `ui-iced`.
pub fn icon_button(ui: &mut egui::Ui, tokens: ThemeTokens, icon: IconId, variant: ButtonVariant) -> bool {
    let enabled = ui.is_enabled();
    let size = Vec2::new(24.0, 24.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, mut resp) = ui.allocate_exact_size(size, sense);
    if enabled && resp.hovered() {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    let state = interact_state(enabled, &resp);
    let style = resolve_button_style(&tokens.raw, variant, false, state);
    let p = ui.painter_at(rect);
    let cr = CornerRadius::same(style.radius as u8);
    if style.background.a > 0 {
        p.rect_filled(rect, cr, to_color32(style.background));
    }
    if style.border_color.a > 0 {
        p.rect_stroke(rect, cr, Stroke::new(style.border_width, to_color32(style.border_color)), StrokeKind::Inside);
    }
    paint_icon(&p, rect.shrink(6.5), to_color32(style.text_color), icon);
    enabled && resp.clicked()
}

/// Renders a compact list/filmstrip item button using shared `ui-kit` styling.
pub fn list_item_button(ui: &mut egui::Ui, tokens: ThemeTokens, label: &str, active: bool, enabled: bool) -> bool {
    let variant = if active { ButtonVariant::Primary } else { ButtonVariant::Secondary };
    render_kit_button(ui, tokens, label, variant, active, enabled && ui.is_enabled(), ButtonSize::Compact, 0.0, None)
}

/// Renders a themed dialog footer button (`ButtonSize::Standard`).
pub fn dialog_button(ui: &mut egui::Ui, tokens: ThemeTokens, label: &str, variant: ButtonVariant) -> bool {
    let active = variant == ButtonVariant::Primary;
    render_kit_button(ui, tokens, label, variant, active, true, ButtonSize::Standard, 84.0, None)
}

/// Renders a seamless multi-option segmented toggle `[A | B | C]` with joined outer borders and 1px dividers.
pub fn segmented_group(
    ui: &mut egui::Ui,
    tokens: ThemeTokens,
    options: &[String],
    selected: &str,
    enabled: bool,
    full_w: f32,
) -> Option<String> {
    if options.is_empty() {
        return None;
    }
    let mut picked: Option<String> = None;
    let count = options.len();
    let total_h = ButtonSize::Compact.min_height();
    let total_w = full_w.max(120.0).round();
    let outer_r = tokens.raw.radius_sm as u8;
    let inner_r = (tokens.raw.radius_sm - 1.0).max(0.0);

    let (outer_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, total_h), Sense::hover());
    let inner_rect = outer_rect.shrink(1.0);
    let p_bg = ui.painter_at(outer_rect);
    p_bg.rect_filled(inner_rect, CornerRadius::same(inner_r as u8), tokens.surface_alt);

    let divider_count = count.saturating_sub(1) as f32;
    let avail_cells_w = (inner_rect.width() - divider_count).max(count as f32 * 24.0);
    let mut x = inner_rect.left();
    for (idx, opt) in options.iter().enumerate() {
        if idx > 0 {
            let div_rect = Rect::from_min_max(Pos2::new(x, inner_rect.top()), Pos2::new(x + 1.0, inner_rect.bottom()));
            p_bg.rect_filled(div_rect, 0.0, tokens.border);
            x += 1.0;
        }
        let seg_end = if idx + 1 == count {
            inner_rect.right()
        } else {
            let frac_end = inner_rect.left() + (avail_cells_w * ((idx + 1) as f32 / count as f32)) + (idx as f32);
            frac_end.round().min(inner_rect.right())
        };
        let seg_rect =
            Rect::from_min_max(Pos2::new(x, inner_rect.top()), Pos2::new(seg_end.max(x + 8.0), inner_rect.bottom()));
        x = seg_rect.right();

        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let mut resp = ui.interact(seg_rect, ui.scope_id().with(("seg", idx, opt)), sense);
        if enabled && resp.hovered() {
            resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        }
        let active = selected == opt.as_str();
        let state = interact_state(enabled, &resp);
        let variant = if active { ButtonVariant::Primary } else { ButtonVariant::Secondary };
        let style = resolve_button_style(&tokens.raw, variant, active, state);
        let edge = segment_edge(idx, count);
        let [tl, tr, br, bl] = edge.corners(inner_r);
        let cr = CornerRadius { nw: tl as u8, ne: tr as u8, se: br as u8, sw: bl as u8 };

        let p_seg = ui.painter_at(seg_rect);
        if style.background.a > 0 {
            p_seg.rect_filled(seg_rect, cr, to_color32(style.background));
        }
        let font = FontId::proportional(ButtonSize::Compact.font_size(&tokens.raw));
        let galley = WidgetText::from(RichText::new(opt).font(font)).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            (seg_rect.width() - 4.0).max(8.0),
            egui::TextStyle::Button,
        );
        let text_pos =
            Pos2::new(seg_rect.center().x - galley.size().x * 0.5, seg_rect.center().y - galley.size().y * 0.5);
        p_seg.galley(text_pos, galley, to_color32(style.text_color));
        if enabled && resp.clicked() {
            picked = Some(opt.clone());
        }
    }

    p_bg.rect_stroke(
        outer_rect,
        CornerRadius::same(outer_r),
        Stroke::new(tokens.raw.border_width, tokens.border),
        StrokeKind::Inside,
    );

    picked
}

/// Renders a unified `[on/off]` pill toggle switch styled from `DesignTokens`.
pub fn toggle_control(
    ui: &mut egui::Ui,
    tokens: ThemeTokens,
    checked: bool,
    label: &str,
    enabled: bool,
) -> Option<bool> {
    let tm = ToggleSwitchMetrics::default();
    let text_str = if label.is_empty() { ToggleSwitchMetrics::default_label(checked) } else { label };
    let font = FontId::proportional(tokens.raw.font_size_sm);
    let galley = WidgetText::from(RichText::new(text_str).font(font)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    let track_w = tm.track_width;
    let track_h = tm.track_height;
    let gap = tm.gap;
    let total_w = track_w + gap + galley.size().x;
    let total_h = ButtonSize::Standard.min_height().max(track_h);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(total_w, total_h), sense);
    if enabled && resp.hovered() {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }

    let track_rect =
        Rect::from_min_size(Pos2::new(rect.left(), rect.center().y - track_h * 0.5), Vec2::new(track_w, track_h));
    let p = ui.painter_at(rect);
    let cr = CornerRadius::same((track_h * 0.5) as u8);
    let st = resolve_input_style(&tokens.raw, resp.hovered() && enabled);
    let fill = if checked { tokens.accent } else { to_color32(st.background) };
    let stroke_color = if checked { tokens.accent } else { to_color32(st.border_color) };
    p.rect_filled(track_rect, cr, fill);
    p.rect_stroke(track_rect, cr, Stroke::new(st.border_width, stroke_color), StrokeKind::Inside);

    let knob_r = tm.knob_radius;
    let inset = track_h * 0.5;
    let knob_x = if checked { track_rect.right() - inset } else { track_rect.left() + inset };
    let knob_color = if checked {
        if tokens.mode == photon_cz_engine::UiThemeMode::HighContrast { Color32::BLACK } else { Color32::WHITE }
    } else if enabled {
        tokens.text
    } else {
        tokens.text_muted
    };
    p.circle_filled(Pos2::new(knob_x, track_rect.center().y), knob_r, knob_color);

    let text_col = if !enabled || (label.is_empty() && !checked) { tokens.text_muted } else { tokens.text };
    let text_pos = Pos2::new(track_rect.right() + gap, rect.center().y - galley.size().y * 0.5);
    p.galley(text_pos, galley, text_col);
    (enabled && resp.clicked()).then_some(!checked)
}

/// Wraps a top or bottom toolbar panel in the shared borderless frame with a single 1px inner seam divider.
pub fn themed_toolbar(
    id: &'static str,
    top: bool,
    ui: &mut egui::Ui,
    tokens: ThemeTokens,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let frame = Frame::new()
        .fill(tokens.surface)
        .stroke(Stroke::NONE)
        .inner_margin(Margin::symmetric(tokens.raw.toolbar_padding[0] as i8, tokens.raw.toolbar_padding[1] as i8));
    let panel_resp = if top {
        egui::Panel::top(id)
            .show_separator_line(false)
            .frame(frame)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(tokens.raw.button_spacing);
                add_contents(ui);
            })
            .response
    } else {
        egui::Panel::bottom(id)
            .show_separator_line(false)
            .frame(frame)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(tokens.raw.button_spacing);
                add_contents(ui);
            })
            .response
    };
    let r = panel_resp.rect;
    let seam_y = if top { r.bottom() - 0.5 } else { r.top() + 0.5 };
    egui::Painter::new(ui.ctx().clone(), panel_resp.layer_id, r).hline(
        r.x_range(),
        seam_y,
        Stroke::new(1.0, tokens.border),
    );
}

/// Renders one typed field row inside a modal dialog (`Text`, `Toggle`, `Select`, `Number`, `Info`).
pub fn dialog_field_row(
    ui: &mut egui::Ui,
    tokens: ThemeTokens,
    dialog_id: u64,
    field: &DialogFieldModel,
    metrics: &DialogMetrics,
    out_msgs: &mut Vec<UiMessage>,
) {
    let full_w = ui.available_width().max(120.0);
    if field.is_inline_row() {
        let label_w = metrics.inline_label_width.min(full_w * 0.48);
        let gap = 10.0;
        let ctrl_w = (full_w - label_w - gap).max(90.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.allocate_ui_with_layout(
                Vec2::new(label_w, ButtonSize::Compact.min_height()),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(label_w);
                    ui.set_max_width(label_w);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&field.label).size(metrics.label_font_size).color(tokens.text_muted),
                        )
                        .truncate(),
                    );
                },
            );
            match &field.kind {
                DialogFieldKind::Toggle => {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(next) = toggle_control(ui, tokens, field.bool_value, "", !field.disabled) {
                            out_msgs.push(UiMessage::DialogFieldChanged {
                                dialog_id,
                                field: field.key.clone(),
                                value: json!(next),
                            });
                        }
                    });
                }
                DialogFieldKind::Select { options } => {
                    if let Some(chosen) =
                        segmented_group(ui, tokens, options, &field.text_value, !field.disabled, ctrl_w)
                    {
                        out_msgs.push(UiMessage::DialogFieldChanged {
                            dialog_id,
                            field: field.key.clone(),
                            value: json!(chosen),
                        });
                    }
                }
                DialogFieldKind::LocalizedSelect { options } => {
                    let labels: Vec<String> = options.iter().map(|c| c.label.clone()).collect();
                    let active_label = options
                        .iter()
                        .find(|c| c.value == field.text_value)
                        .map_or(field.text_value.as_str(), |c| c.label.as_str());
                    if let Some(chosen_label) =
                        segmented_group(ui, tokens, &labels, active_label, !field.disabled, ctrl_w)
                        && let Some(choice) = options.iter().find(|c| c.label == chosen_label)
                    {
                        out_msgs.push(UiMessage::DialogFieldChanged {
                            dialog_id,
                            field: field.key.clone(),
                            value: json!(choice.value),
                        });
                    }
                }
                _ => {}
            }
        });
        return;
    }

    if !field.label.trim().is_empty() {
        ui.label(egui::RichText::new(&field.label).size(metrics.label_font_size).color(tokens.text_muted));
        ui.add_space(metrics.field_spacing);
    }

    match &field.kind {
        DialogFieldKind::Info => {
            let st = resolve_input_style(&tokens.raw, false);
            Frame::new()
                .fill(to_color32(st.background))
                .stroke(Stroke::new(st.border_width, to_color32(st.border_color)))
                .corner_radius(CornerRadius::same(st.radius as u8))
                .inner_margin(Margin::symmetric(metrics.input_padding[0] as i8, metrics.input_padding[1] as i8))
                .show(ui, |ui| {
                    ui.set_min_width(full_w - metrics.input_padding[0] * 2.0 - st.border_width * 2.0);
                    ui.label(egui::RichText::new(&field.text_value).size(tokens.raw.font_size_sm).color(tokens.text));
                });
        }
        DialogFieldKind::Toggle => {
            if let Some(next) = toggle_control(ui, tokens, field.bool_value, "", !field.disabled) {
                out_msgs.push(UiMessage::DialogFieldChanged {
                    dialog_id,
                    field: field.key.clone(),
                    value: json!(next),
                });
            }
        }
        DialogFieldKind::Select { options } => {
            if let Some(chosen) = segmented_group(ui, tokens, options, &field.text_value, !field.disabled, full_w) {
                out_msgs.push(UiMessage::DialogFieldChanged {
                    dialog_id,
                    field: field.key.clone(),
                    value: json!(chosen),
                });
            }
        }
        DialogFieldKind::LocalizedSelect { options } => {
            let mut value = field.text_value.clone();
            let current = options.iter().find(|option| option.value == value).map_or("", |option| &option.label);
            ui.add_enabled_ui(!field.disabled, |ui| {
                egui::ComboBox::from_id_salt((dialog_id, &field.key)).selected_text(current).show_ui(ui, |ui| {
                    for option in options {
                        ui.selectable_value(&mut value, option.value.clone(), &option.label);
                    }
                });
            });
            if value != field.text_value {
                out_msgs.push(UiMessage::DialogFieldChanged {
                    dialog_id,
                    field: field.key.clone(),
                    value: json!(value),
                });
            }
        }
        DialogFieldKind::Number { .. } => {
            let mut buf = field.text_value.clone();
            let changed = draw_themed_text_input(ui, tokens, metrics, full_w, !field.disabled, &mut buf);
            if changed {
                let parsed = buf.parse::<f64>().map_or_else(|_| serde_json::Value::String(buf.clone()), |n| json!(n));
                out_msgs.push(UiMessage::DialogFieldChanged { dialog_id, field: field.key.clone(), value: parsed });
            }
        }
        DialogFieldKind::Text => {
            let mut buf = field.text_value.clone();
            if draw_themed_text_input(ui, tokens, metrics, full_w, !field.disabled, &mut buf) {
                out_msgs.push(UiMessage::DialogFieldChanged { dialog_id, field: field.key.clone(), value: json!(buf) });
            }
        }
    }
}

fn draw_themed_text_input(
    ui: &mut egui::Ui,
    tokens: ThemeTokens,
    metrics: &DialogMetrics,
    full_w: f32,
    enabled: bool,
    buf: &mut String,
) -> bool {
    let st = resolve_input_style(&tokens.raw, false);
    let mut changed = false;
    Frame::new()
        .fill(to_color32(st.background))
        .stroke(Stroke::new(st.border_width, to_color32(st.border_color)))
        .corner_radius(CornerRadius::same(st.radius as u8))
        .inner_margin(Margin::symmetric(metrics.input_padding[0] as i8, metrics.input_padding[1] as i8))
        .show(ui, |ui| {
            let inner_w = (full_w - metrics.input_padding[0] * 2.0 - st.border_width * 2.0).max(80.0);
            let edit = egui::TextEdit::singleline(buf)
                .frame(Frame::NONE)
                .desired_width(inner_w)
                .font(FontId::proportional(tokens.raw.font_size_md));
            changed = ui.add_enabled(enabled, edit).changed();
        });
    changed
}

/// Renders an edge-to-edge 1px horizontal divider line matching `ui-iced::kit::divider`.
pub fn divider(ui: &mut egui::Ui, tokens: ThemeTokens) {
    let w = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
    ui.painter_at(rect).hline(rect.x_range(), rect.center().y, Stroke::new(1.0, tokens.border));
}

#[derive(Clone, Copy)]
struct ModalCardState {
    top_left: Option<Pos2>,
    size: Option<[f32; 2]>,
}

/// Renders a full-screen dimmed backdrop and top-left anchored draggable + resizable modal dialog card.
pub fn modal_dialog_card(
    ctx: &egui::Context,
    tokens: ThemeTokens,
    dialog_id: u64,
    has_tabs: bool,
    add_contents: impl FnOnce(&mut egui::Ui, f32, f32, Option<f32>, &mut Vec2),
) {
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::unique("modal_backdrop"))
        .order(egui::Order::Middle)
        .movable(false)
        .fixed_pos(screen.min)
        .constrain(false)
        .interactable(true)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
            ui.painter_at(rect).rect_filled(rect, 0.0, tokens.backdrop);
        });

    let metrics = DialogMetrics::from_tokens(&tokens.raw);
    let state_id = egui::Id::unique(("modal_card_state", dialog_id));
    let mut card_state =
        ctx.data(|d| d.get_temp::<ModalCardState>(state_id)).unwrap_or(ModalCardState { top_left: None, size: None });

    let avail = [screen.width().max(200.0), screen.height().max(160.0)];
    let [cap_w, cap_h] = metrics.max_viewport_size(avail);
    let [cur_w, clamped_h] =
        metrics.clamp_size(avail, card_state.size.unwrap_or([metrics.card_width.min(cap_w), 420.0]));
    let cur_h = card_state.size.map(|_| clamped_h);
    let inner_w = (cur_w - 2.0).max(160.0);

    let init_pos = metrics.initial_top_left(avail, [cur_w, cur_h.unwrap_or(cap_h.min(440.0))]);
    let raw_rel = card_state.top_left.map_or(init_pos, |p| [p.x - screen.min.x, p.y - screen.min.y]);
    let clamp_h = cur_h.unwrap_or(metrics.min_height.min(cap_h));
    let clamped_rel = metrics.clamp_top_left(avail, [cur_w, clamp_h], raw_rel);
    let top_left = Pos2::new(screen.min.x + clamped_rel[0], screen.min.y + clamped_rel[1]);
    let avail_h_from_y = (avail[1] - clamped_rel[1] - 12.0).max(120.0);
    let body_target_h = cur_h.map(|h| metrics.body_max_height(h.min(avail_h_from_y), has_tabs));

    let mut drag_delta = Vec2::ZERO;
    let mut resize_delta = Vec2::ZERO;
    let mut rendered_size = Vec2::new(cur_w, cur_h.unwrap_or(320.0));

    let area_resp = egui::Area::new(egui::Id::unique(("modal_dialog", dialog_id)))
        .order(egui::Order::Foreground)
        .movable(false)
        .fixed_pos(top_left)
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let frame_resp = Frame::new()
                .fill(tokens.surface_alt)
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(metrics.radius as u8))
                .inner_margin(Margin::same(1))
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        add_contents(ui, inner_w, avail_h_from_y, body_target_h, &mut drag_delta);
                    });
                });
            let rect = frame_resp.response.rect;
            rendered_size = rect.size();
            let outer_p = ui.painter_at(rect);
            outer_p.rect_stroke(
                rect,
                CornerRadius::same(metrics.radius as u8),
                Stroke::new(metrics.border_width, tokens.border),
                StrokeKind::Inside,
            );
            let grip_s = metrics.resize_grip_size;
            let grip_rect = Rect::from_min_max(rect.max - Vec2::splat(grip_s + 2.0), rect.max - Vec2::splat(2.0));
            let grip_resp = ui.interact(grip_rect, egui::Id::unique(("modal_resize_grip", dialog_id)), Sense::drag());
            if grip_resp.hovered() || grip_resp.dragged() {
                ctx.set_cursor_icon(CursorIcon::ResizeNwSe);
            }
            if grip_resp.dragged() {
                resize_delta = grip_resp.drag_delta();
            }
            let grip_col = if grip_resp.hovered() || grip_resp.dragged() { tokens.text } else { tokens.text_muted };
            let p = ui.painter_at(grip_rect);
            p.line_segment(
                [rect.max + Vec2::new(-12.0, -4.0), rect.max + Vec2::new(-4.0, -12.0)],
                Stroke::new(1.2, grip_col),
            );
            p.line_segment(
                [rect.max + Vec2::new(-8.0, -4.0), rect.max + Vec2::new(-4.0, -8.0)],
                Stroke::new(1.2, grip_col),
            );
        });
    let _ = area_resp;

    if resize_delta != Vec2::ZERO {
        let base_w = rendered_size.x.max(metrics.min_width.min(cap_w));
        let base_h = cur_h.unwrap_or(rendered_size.y).max(metrics.min_height.min(cap_h));
        let max_from_pos =
            [(avail[0] - clamped_rel[0] - 12.0).max(160.0), (avail[1] - clamped_rel[1] - 12.0).max(120.0)];
        let [next_w, next_h] = metrics.clamp_size(
            [max_from_pos[0] + 24.0, max_from_pos[1] + 24.0],
            [base_w + resize_delta.x, base_h + resize_delta.y],
        );
        card_state.size = Some([next_w, next_h]);
    }
    let next_rel = metrics.clamp_top_left(
        avail,
        [rendered_size.x, cur_h.unwrap_or(metrics.min_height.min(cap_h))],
        [clamped_rel[0] + drag_delta.x, clamped_rel[1] + drag_delta.y],
    );
    card_state.top_left = Some(Pos2::new(screen.min.x + next_rel[0], screen.min.y + next_rel[1]));
    ctx.data_mut(|d| d.insert_temp(state_id, card_state));
}

/// Outcome returned by [`context_popup_menu`].
pub enum ContextMenuOutcome {
    None,
    Trigger { control_id: String, command_id: String },
    Dismiss,
}

/// Renders a seamless IDE right-click popup menu clamped inside the viewport.
pub fn context_popup_menu(
    ctx: &egui::Context,
    tokens: ThemeTokens,
    anchor: Pos2,
    entries: &[ContextMenuEntry],
) -> ContextMenuOutcome {
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        return ContextMenuOutcome::Dismiss;
    }

    let m = ContextMenuMetrics::default();
    let est_h = entries.iter().fold(m.pad_y * 2.0, |acc, e| match e {
        ContextMenuEntry::Item { .. } => acc + m.item_height,
        ContextMenuEntry::Separator => acc + 7.0,
    });
    let screen = ctx.content_rect();
    let menu_w = photon_cz_ui_kit::compute_context_entries_width(entries, tokens.raw.font_size_sm, screen.width());
    let max_h = (screen.height() - 8.0).max(64.0);
    let clamped_h = est_h.min(max_h);
    let pos_x = anchor.x.clamp(screen.left() + 4.0, (screen.right() - menu_w - 4.0).max(screen.left() + 4.0));
    let pos_y = anchor.y.clamp(screen.top() + 4.0, (screen.bottom() - clamped_h - 4.0).max(screen.top() + 4.0));
    let pos = Pos2::new(pos_x, pos_y);

    let mut outcome = ContextMenuOutcome::None;
    let resp = egui::Area::new(egui::Id::unique("canvas_context_menu"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .constrain(true)
        .show(ctx, |ui| {
            Frame::new()
                .fill(tokens.surface_alt)
                .stroke(Stroke::new(1.0, tokens.border))
                .corner_radius(CornerRadius::same(m.radius as u8))
                .inner_margin(Margin::symmetric(0, m.pad_y as i8))
                .show(ui, |ui| {
                    ui.set_width(menu_w);
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    egui::ScrollArea::vertical()
                        .id_salt("canvas_context_menu_scroll")
                        .auto_shrink([false, true])
                        .max_height((max_h - m.pad_y * 2.0).max(48.0))
                        .show(ui, |ui| {
                            ui.set_width(menu_w);
                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                            for entry in entries {
                                match entry {
                                    ContextMenuEntry::Separator => {
                                        let (r, _) = ui.allocate_exact_size(Vec2::new(menu_w, 7.0), Sense::hover());
                                        ui.painter_at(r).hline(
                                            (r.left() + 6.0)..=(r.right() - 6.0),
                                            r.center().y,
                                            Stroke::new(1.0, tokens.border),
                                        );
                                    }
                                    ContextMenuEntry::Item { id, label, shortcut, command_id, enabled } => {
                                        let sense = if *enabled { Sense::click() } else { Sense::hover() };
                                        let (r, mut item_resp) =
                                            ui.allocate_exact_size(Vec2::new(menu_w, m.item_height), sense);
                                        if *enabled && item_resp.hovered() {
                                            item_resp = item_resp.on_hover_cursor(CursorIcon::PointingHand);
                                            ui.painter_at(r).rect_filled(
                                                r.shrink2(Vec2::new(4.0, 1.0)),
                                                tokens.raw.radius_sm,
                                                to_color32(tokens.raw.surface_hover),
                                            );
                                        }
                                        let fg = if !enabled { tokens.text_muted } else { tokens.text };
                                        let p = ui.painter_at(r);
                                        p.text(
                                            Pos2::new(r.left() + m.pad_x, r.center().y),
                                            Align2::LEFT_CENTER,
                                            label,
                                            FontId::proportional(tokens.raw.font_size_sm),
                                            fg,
                                        );
                                        if !shortcut.is_empty() {
                                            p.text(
                                                Pos2::new(r.right() - m.pad_x, r.center().y),
                                                Align2::RIGHT_CENTER,
                                                *shortcut,
                                                FontId::proportional(tokens.raw.font_size_sm - 1.0),
                                                tokens.text_muted,
                                            );
                                        }
                                        if *enabled && item_resp.clicked() {
                                            outcome = ContextMenuOutcome::Trigger {
                                                control_id: id.clone(),
                                                command_id: (*command_id).to_string(),
                                            };
                                        }
                                    }
                                }
                            }
                        });
                });
        })
        .response;

    if matches!(outcome, ContextMenuOutcome::None) && ctx.input(|i| i.pointer.any_click()) && !resp.hovered() {
        return ContextMenuOutcome::Dismiss;
    }
    outcome
}

/// Renders an active notice banner above the bottom toolbar with a dismiss action.
pub fn notice_banner(ui: &mut egui::Ui, tokens: ThemeTokens, message: &str, enabled: bool) -> bool {
    let mut dismissed = false;
    themed_toolbar("notice_banner", false, ui, tokens, |ui| {
        ui.add_enabled_ui(enabled, |ui| {
            ui.horizontal(|ui| {
                ui.colored_label(if enabled { tokens.text } else { tokens.text_muted }, message);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, tokens, IconId::Close, ButtonVariant::Ghost) {
                        dismissed = true;
                    }
                });
            });
        });
    });
    dismissed
}

/// Renders an edge Back/Next pill button along the left/right border of the image canvas.
#[allow(clippy::too_many_arguments)]
pub fn edge_nav_button(
    ui: &mut egui::Ui,
    tokens: ThemeTokens,
    id_source: &str,
    zone_rect: Rect,
    is_next: bool,
    auto_hide: bool,
    enabled: bool,
    tooltip: &str,
) -> bool {
    let interactive = enabled && ui.is_enabled();
    let area_resp = egui::Area::new(egui::Id::unique(("photoncz_edge_nav", id_source)))
        .order(if interactive { egui::Order::Middle } else { egui::Order::Background })
        .constrain(false)
        .movable(false)
        .fixed_pos(zone_rect.min)
        .interactable(interactive)
        .show(ui.ctx(), |ui| {
            ui.set_clip_rect(zone_rect);
            let sense = if interactive { Sense::click() } else { Sense::hover() };
            let (rect, resp) = ui.allocate_exact_size(zone_rect.size(), sense);
            let hovered =
                interactive && (resp.hovered() || resp.is_pointer_button_down_on() || ui.rect_contains_pointer(rect));
            let visible = interactive && (!auto_hide || hovered);

            if visible && ui.is_rect_visible(rect) {
                let state = interact_state(interactive, &resp);
                let style = resolve_button_style(&tokens.raw, ButtonVariant::Secondary, false, state);
                if hovered || state == ButtonInteractState::Pressed {
                    ui.painter().rect_filled(rect, 0.0, to_color32(style.background).gamma_multiply(0.32));
                }

                let pill_w = 36.0_f32.min((rect.width() - 8.0).max(20.0));
                let pill_h = 56.0_f32.min((rect.height() - 16.0).max(28.0));
                let pill_rect = Rect::from_center_size(rect.center(), Vec2::new(pill_w, pill_h));
                let cr = CornerRadius::same(10);

                ui.painter().rect_filled(pill_rect, cr, to_color32(style.background));
                ui.painter().rect_stroke(
                    pill_rect,
                    cr,
                    Stroke::new(style.border_width, to_color32(style.border_color)),
                    StrokeKind::Inside,
                );
                let ic_rect = Rect::from_center_size(pill_rect.center(), Vec2::splat(18.0));
                paint_icon(
                    ui.painter(),
                    ic_rect,
                    to_color32(style.text_color),
                    if is_next { IconId::ChevronRight } else { IconId::ChevronLeft },
                );
            }

            if visible && !tooltip.is_empty() { resp.on_hover_text(tooltip).clicked() } else { resp.clicked() }
        });

    area_resp.inner
}

#[allow(clippy::too_many_arguments)]
fn render_kit_button(
    ui: &mut egui::Ui,
    tokens: ThemeTokens,
    label: &str,
    variant: ButtonVariant,
    active: bool,
    enabled: bool,
    size: ButtonSize,
    min_width: f32,
    tooltip: Option<&str>,
) -> bool {
    let pad = size.padding();
    let font = FontId::proportional(size.font_size(&tokens.raw));
    let galley = WidgetText::from(RichText::new(label).font(font)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    let desired = Vec2::new(
        (galley.size().x + pad[0] * 2.0).max(min_width),
        (galley.size().y + pad[1] * 2.0).max(size.min_height()),
    );
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, mut resp) = ui.allocate_exact_size(desired, sense);
    if enabled && resp.hovered() {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }

    let state = interact_state(enabled, &resp);
    let style = resolve_button_style(&tokens.raw, variant, active, state);
    let p = ui.painter_at(rect);
    let cr = CornerRadius::same(style.radius as u8);
    if style.background.a > 0 {
        p.rect_filled(rect, cr, to_color32(style.background));
    }
    if style.border_color.a > 0 {
        p.rect_stroke(rect, cr, Stroke::new(style.border_width, to_color32(style.border_color)), StrokeKind::Inside);
    }
    let text_pos = Pos2::new(rect.center().x - galley.size().x * 0.5, rect.center().y - galley.size().y * 0.5);
    p.galley(text_pos, galley, to_color32(style.text_color));

    if let Some(tip) = tooltip {
        resp = resp.on_hover_text(tip);
    }
    enabled && resp.clicked()
}

fn interact_state(enabled: bool, resp: &egui::Response) -> ButtonInteractState {
    if !enabled {
        ButtonInteractState::Disabled
    } else if resp.is_pointer_button_down_on() {
        ButtonInteractState::Pressed
    } else if resp.hovered() {
        ButtonInteractState::Hovered
    } else {
        ButtonInteractState::Normal
    }
}

fn paint_icon(painter: &egui::Painter, r: Rect, color: Color32, icon: IconId) {
    crate::pill::paint_vector_icon(painter, r, color, icon);
}

/// Renders the shared GNOME-aware client-side window titlebar and 8-direction resize handles
/// when `chrome.custom_titlebar && !fullscreen` (e.g. pure Wayland on GNOME).
pub fn window_titlebar_and_resize_handles(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    tokens: ThemeTokens,
    chrome: &WindowChromeConfig,
    title: &str,
    app_icon: Option<&egui::TextureHandle>,
    fullscreen: bool,
) {
    if !chrome.custom_titlebar || fullscreen {
        return;
    }
    let m = WindowChromeMetrics::standard();
    let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));

    let resp = egui::Panel::top("photon_window_titlebar")
        .exact_size(m.titlebar_height)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(tokens.surface)
                .stroke(Stroke::NONE)
                .inner_margin(Margin::symmetric(m.horizontal_padding as i8, 0)),
        )
        .show(ui, |ui| {
            let full_rect = ui.available_rect_before_wrap();
            let side_count = chrome.buttons.left.len().max(chrome.buttons.right.len()).max(1);
            let side_w =
                (side_count as f32) * m.button_size + ((side_count.saturating_sub(1)) as f32) * m.button_spacing;
            let drag_rect = Rect::from_min_max(
                Pos2::new(full_rect.left() + side_w + 6.0, full_rect.top()),
                Pos2::new((full_rect.right() - side_w - 6.0).max(full_rect.left() + side_w + 16.0), full_rect.bottom()),
            );

            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = m.button_spacing;
                if chrome.buttons.left.is_empty() {
                    if let Some(tex) = app_icon {
                        ui.add_space(4.0);
                        ui.image((tex.id(), Vec2::splat(m.app_icon_size)));
                    }
                } else {
                    for &btn in &chrome.buttons.left {
                        draw_window_control_btn(ctx, ui, tokens, m, btn, is_maximized);
                    }
                }
            });

            // Center draggable titlebar area
            let drag_resp = ui.interact(drag_rect, ui.scope_id().with("titlebar_drag"), Sense::click_and_drag());
            if drag_resp.double_clicked() {
                match chrome.double_click {
                    TitlebarDoubleClickAction::ToggleMaximize => {
                        ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_maximized));
                    }
                    TitlebarDoubleClickAction::Minimize => {
                        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                    }
                    TitlebarDoubleClickAction::None => {}
                }
            } else if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }

            let galley =
                ui.painter().layout_no_wrap(title.to_string(), FontId::proportional(m.title_font_size), tokens.text);
            let text_pos = Pos2::new(
                (drag_rect.center().x - galley.size().x * 0.5).max(drag_rect.left()),
                drag_rect.center().y - galley.size().y * 0.5,
            );
            ui.painter_at(drag_rect).galley(text_pos, galley, tokens.text);

            // Right side controls
            let right_rect = Rect::from_min_max(
                Pos2::new((full_rect.right() - side_w).max(drag_rect.right()), full_rect.top()),
                full_rect.max,
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(right_rect), |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = m.button_spacing;
                    if chrome.buttons.right.is_empty() {
                        if let Some(tex) = app_icon
                            && !chrome.buttons.left.is_empty()
                        {
                            ui.add_space(4.0);
                            ui.image((tex.id(), Vec2::splat(m.app_icon_size)));
                        }
                    } else {
                        for &btn in chrome.buttons.right.iter().rev() {
                            draw_window_control_btn(ctx, ui, tokens, m, btn, is_maximized);
                        }
                    }
                });
            });
        })
        .response;

    let r = resp.rect;
    egui::Painter::new(ctx.clone(), resp.layer_id, r).hline(
        r.x_range(),
        r.bottom() - 0.5,
        Stroke::new(1.0, tokens.border),
    );

    // Subtle 1px outer border and 8-direction resize handles when windowed
    if !is_maximized {
        let win_rect = ctx.content_rect();
        ctx.layer_painter(egui::LayerId::new(Order::Foreground, egui::Id::unique("photon_csd_border"))).rect_stroke(
            win_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, tokens.border),
            StrokeKind::Inside,
        );
        install_egui_resize_handles(ctx, win_rect, m.resize_border);
    }
}

fn draw_window_control_btn(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    tokens: ThemeTokens,
    m: WindowChromeMetrics,
    btn: WindowControlButton,
    is_maximized: bool,
) {
    let (icon, is_close) = match btn {
        WindowControlButton::Minimize => (IconId::Minimize, false),
        WindowControlButton::Maximize => (IconId::Maximize, false),
        WindowControlButton::Close => (IconId::Close, true),
    };
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::splat(m.button_size), Sense::click());
    if resp.hovered() {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    let p = ui.painter_at(rect);
    let cr = CornerRadius::same((m.button_size * 0.5) as u8);
    let fg = if resp.hovered() || resp.is_pointer_button_down_on() {
        let fill = if is_close {
            tokens.danger
        } else if resp.is_pointer_button_down_on() {
            tokens.border
        } else {
            tokens.surface_alt
        };
        p.rect_filled(rect, cr, fill);
        if is_close { Color32::WHITE } else { tokens.text }
    } else {
        tokens.text
    };
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(m.icon_size));
    paint_icon(&p, icon_rect, fg, icon);
    if resp.clicked() {
        match btn {
            WindowControlButton::Minimize => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
            WindowControlButton::Maximize => ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_maximized)),
            WindowControlButton::Close => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
    }
}

fn install_egui_resize_handles(ctx: &egui::Context, r: Rect, b: f32) {
    let top_b = (b - 1.0).max(3.0);
    let c = b + 3.0;
    let zones = [
        (
            "nw",
            Rect::from_min_size(r.left_top(), Vec2::new(c, top_b)),
            ResizeDirection::NorthWest,
            CursorIcon::ResizeNwSe,
        ),
        (
            "ne",
            Rect::from_min_size(Pos2::new(r.right() - c, r.top()), Vec2::new(c, top_b)),
            ResizeDirection::NorthEast,
            CursorIcon::ResizeNeSw,
        ),
        (
            "sw",
            Rect::from_min_size(Pos2::new(r.left(), r.bottom() - b), Vec2::new(c, b)),
            ResizeDirection::SouthWest,
            CursorIcon::ResizeNeSw,
        ),
        (
            "se",
            Rect::from_min_size(Pos2::new(r.right() - c, r.bottom() - b), Vec2::new(c, b)),
            ResizeDirection::SouthEast,
            CursorIcon::ResizeNwSe,
        ),
        (
            "n",
            Rect::from_min_max(Pos2::new(r.left() + c, r.top()), Pos2::new(r.right() - c, r.top() + top_b)),
            ResizeDirection::North,
            CursorIcon::ResizeVertical,
        ),
        (
            "s",
            Rect::from_min_max(Pos2::new(r.left() + c, r.bottom() - b), Pos2::new(r.right() - c, r.bottom())),
            ResizeDirection::South,
            CursorIcon::ResizeVertical,
        ),
        (
            "w",
            Rect::from_min_max(Pos2::new(r.left(), r.top() + top_b), Pos2::new(r.left() + b, r.bottom() - b)),
            ResizeDirection::West,
            CursorIcon::ResizeHorizontal,
        ),
        (
            "e",
            Rect::from_min_max(Pos2::new(r.right() - b, r.top() + top_b), Pos2::new(r.right(), r.bottom() - b)),
            ResizeDirection::East,
            CursorIcon::ResizeHorizontal,
        ),
    ];
    for (tag, zone, dir, cursor) in zones {
        egui::Area::new(egui::Id::unique(("photon_csd_resize", tag)))
            .order(Order::Foreground)
            .fixed_pos(zone.min)
            .show(ctx, |ui| {
                let (_, mut resp) = ui.allocate_exact_size(zone.size(), Sense::drag());
                if resp.hovered() {
                    resp = resp.on_hover_cursor(cursor);
                }
                if resp.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photon_cz_engine::UiThemeMode;

    fn run_modal_frame(ctx: &egui::Context, events: Vec<egui::Event>) -> (bool, Pos2) {
        let mut clicked = false;
        let mut btn_center = Pos2::ZERO;
        let tokens = ThemeTokens::from_mode(UiThemeMode::Dark);
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            modal_dialog_card(ui.ctx(), tokens, 1, false, |ui, _, _, _, _| {
                let resp = ui.allocate_response(Vec2::new(120.0, 32.0), Sense::click());
                btn_center = resp.rect.center();
                clicked = resp.clicked();
            });
        });
        out.textures_delta.clear();
        (clicked, btn_center)
    }

    #[test]
    fn clicking_backdrop_outside_dialog_keeps_dialog_above_backdrop_and_clickable() {
        let ctx = egui::Context::default();
        // Run two frames so `Area` with `Align2::CENTER_CENTER` settles its size and final coordinates.
        let _ = run_modal_frame(&ctx, Vec::new());
        let (_, btn_center) = run_modal_frame(&ctx, Vec::new());

        // Click outside the dialog card on the backdrop (`20, 20`).
        for pressed in [true, false] {
            let outside = Pos2::new(20.0, 20.0);
            let _ = run_modal_frame(
                &ctx,
                vec![
                    egui::Event::PointerMoved(outside),
                    egui::Event::PointerButton {
                        pos: outside,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }

        // Now click inside the dialog card; must still receive click!
        let (_, btn_center) = run_modal_frame(
            &ctx,
            vec![
                egui::Event::PointerMoved(btn_center),
                egui::Event::PointerButton {
                    pos: btn_center,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let (clicked, _) = run_modal_frame(
            &ctx,
            vec![
                egui::Event::PointerMoved(btn_center),
                egui::Event::PointerButton {
                    pos: btn_center,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert!(clicked, "dialog remained clickable after clicking outside backdrop");
    }

    #[test]
    fn dialog_button_enforces_84px_minimum_width() {
        let ctx = egui::Context::default();
        let tokens = ThemeTokens::from_mode(UiThemeMode::Dark);
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 420.0))),
            ..Default::default()
        };
        let mut btn_rect = Rect::NOTHING;
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.horizontal(|ui| {
                    let _ = dialog_button(ui, tokens, "OK", ButtonVariant::Primary);
                    btn_rect = ui.min_rect();
                });
            });
        });
        out.textures_delta.clear();
        assert!(btn_rect.width() >= 84.0, "expected dialog_button width >= 84.0, got {}", btn_rect.width());
    }

    #[test]
    fn resized_tabbed_modal_dialog_uses_body_max_height_with_tabs() {
        let ctx = egui::Context::default();
        let tokens = ThemeTokens::from_mode(UiThemeMode::Dark);
        let state_id = egui::Id::unique(("modal_card_state", 77_u64));
        ctx.data_mut(|d| d.insert_temp(state_id, ModalCardState { top_left: None, size: Some([528.0, 340.0]) }));

        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 420.0))),
            ..Default::default()
        };
        let mut observed_target_h = None;
        let mut observed_avail_h = 0.0;
        let mut out = ctx.run_ui(raw, |ui| {
            modal_dialog_card(ui.ctx(), tokens, 77, true, |_, _, avail_h_from_y, body_target_h, _| {
                observed_avail_h = avail_h_from_y;
                observed_target_h = body_target_h;
            });
        });
        out.textures_delta.clear();
        let metrics = DialogMetrics::from_tokens(&tokens.raw);
        let expected = metrics.body_max_height(340.0_f32.min(observed_avail_h), true);
        assert_eq!(observed_target_h, Some(expected));
    }
}

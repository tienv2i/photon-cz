use egui::{Align, CornerRadius, CursorIcon, Frame, Layout, Margin, Pos2, Sense, Vec2};
use photon_cz_engine::{ButtonVariant, DIALOG_TAB_FIELD_KEY, IconId};
use photon_cz_ui_kit::{DialogMetrics, DialogViewModel};

use crate::kit;
use crate::snapshot::{UiMessage, UiSnapshot};
use crate::theme::ThemeTokens;

pub fn show(ctx: &egui::Context, tokens: ThemeTokens, snap: &UiSnapshot, out_msgs: &mut Vec<UiMessage>) {
    let Some(model) = DialogViewModel::from_active(&snap.ui) else {
        return;
    };
    let metrics = DialogMetrics::from_tokens(&tokens.raw);
    let r = (metrics.radius as u8).saturating_sub(1);

    let has_tabs = !model.tabs.is_empty();

    kit::modal_dialog_card(
        ctx,
        tokens,
        model.id,
        has_tabs,
        |ui, card_w, avail_h_from_y, body_target_h, drag_offset| {
            // Draggable titlebar strip + close button
            Frame::new()
                .fill(tokens.surface)
                .corner_radius(CornerRadius { nw: r, ne: r, sw: 0, se: 0 })
                .inner_margin(Margin::symmetric(metrics.header_padding[0] as i8, metrics.header_padding[1] as i8))
                .show(ui, |ui| {
                    let inner_w = (card_w - metrics.header_padding[0] * 2.0).max(120.0);
                    ui.set_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let drag_w = (inner_w - 24.0 - 8.0).max(60.0);
                        let (drag_rect, drag_resp) =
                            ui.allocate_exact_size(Vec2::new(drag_w, 24.0), Sense::click_and_drag());
                        if drag_resp.dragged() {
                            *drag_offset += drag_resp.drag_delta();
                            let _ = drag_resp.on_hover_cursor(CursorIcon::Grabbing);
                        } else if drag_resp.hovered() {
                            let _ = drag_resp.on_hover_cursor(CursorIcon::Grab);
                        }
                        let galley = ui.painter().layout_no_wrap(
                            model.title.clone(),
                            egui::FontId::proportional(metrics.title_font_size),
                            tokens.text,
                        );
                        let text_pos = Pos2::new(drag_rect.left(), drag_rect.center().y - galley.size().y * 0.5);
                        ui.painter_at(drag_rect).galley(text_pos, galley, tokens.text);

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if kit::icon_button(ui, tokens, IconId::Close, ButtonVariant::Ghost) {
                                out_msgs.push(UiMessage::DialogCancel { dialog_id: model.id });
                            }
                        });
                    });
                });

            kit::divider(ui, tokens);

            if !model.tabs.is_empty() {
                Frame::new()
                    .fill(tokens.surface)
                    .inner_margin(Margin::symmetric(metrics.header_padding[0] as i8, 6))
                    .show(ui, |ui| {
                        let tab_w = (card_w - metrics.header_padding[0] * 2.0).max(120.0);
                        ui.set_width(tab_w);
                        ui.set_max_width(tab_w);
                        let labels: Vec<String> = model.tabs.iter().map(|t| t.label.clone()).collect();
                        let active_label = model.tabs.iter().find(|t| t.active).map_or("", |t| t.label.as_str());
                        if let Some(picked) = kit::segmented_group(ui, tokens, &labels, active_label, true, tab_w)
                            && let Some(tab) = model.tabs.iter().find(|t| t.label == picked)
                        {
                            out_msgs.push(UiMessage::DialogFieldChanged {
                                dialog_id: model.id,
                                field: DIALOG_TAB_FIELD_KEY.to_string(),
                                value: serde_json::json!(tab.id),
                            });
                        }
                    });
                kit::divider(ui, tokens);
            }

            // Body strip (scrollable when resized compactly)
            Frame::new().inner_margin(Margin::same(metrics.body_padding as i8)).show(ui, |ui| {
                let body_w = (card_w - metrics.body_padding * 2.0).max(120.0);
                ui.set_width(body_w);
                ui.set_max_width(body_w);
                let [_, cap_h] = metrics.max_viewport_size([ctx.content_rect().width(), ctx.content_rect().height()]);
                let max_h =
                    body_target_h.unwrap_or_else(|| metrics.body_max_height(cap_h.min(avail_h_from_y), has_tabs));
                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt(("dlg_body_scroll", model.id))
                    .auto_shrink([false, body_target_h.is_none()])
                    .max_height(max_h);
                if let Some(target_h) = body_target_h {
                    scroll = scroll.min_scrolled_height(target_h);
                }
                scroll.show(ui, |ui| {
                    ui.set_width(body_w);
                    ui.spacing_mut().item_spacing = Vec2::splat(metrics.section_spacing);
                    for (idx, field) in model.fields.iter().enumerate() {
                        if idx > 0 {
                            ui.add_space(metrics.section_spacing);
                        }
                        kit::dialog_field_row(ui, tokens, model.id, field, &metrics, out_msgs);
                    }
                    if let Some(err) = &model.error {
                        ui.add_space(metrics.section_spacing);
                        ui.label(egui::RichText::new(err).size(metrics.label_font_size).color(tokens.danger));
                    }
                });
            });

            kit::divider(ui, tokens);

            // Footer strip: [Reset] [Live Preview] ........ [OK] [Cancel]
            Frame::new()
                .fill(tokens.surface)
                .corner_radius(CornerRadius { nw: 0, ne: 0, sw: r, se: r })
                .inner_margin(Margin::symmetric(metrics.footer_padding[0] as i8, metrics.footer_padding[1] as i8))
                .show(ui, |ui| {
                    let footer_w = (card_w - metrics.footer_padding[0] * 2.0).max(120.0);
                    ui.set_width(footer_w);
                    ui.set_max_width(footer_w);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(metrics.footer_spacing);
                        for btn in &model.left_buttons {
                            if kit::dialog_button(ui, tokens, &btn.label, btn.variant) {
                                out_msgs.push(UiMessage::DialogButtonPressed {
                                    dialog_id: model.id,
                                    button_id: btn.id.clone(),
                                });
                            }
                        }
                        if model.show_live_preview
                            && let Some(next) =
                                kit::toggle_control(ui, tokens, model.live_preview, &model.live_preview_label, true)
                        {
                            out_msgs.push(UiMessage::DialogLivePreviewToggled { dialog_id: model.id, enabled: next });
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing = Vec2::splat(metrics.footer_spacing);
                            for btn in model.right_buttons.iter().rev() {
                                if kit::dialog_button(ui, tokens, &btn.label, btn.variant) {
                                    out_msgs.push(UiMessage::DialogButtonPressed {
                                        dialog_id: model.id,
                                        button_id: btn.id.clone(),
                                    });
                                }
                            }
                        });
                    });
                });
        },
    );
}

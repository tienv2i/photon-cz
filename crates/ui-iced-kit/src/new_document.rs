//! Shared two-pane `iced` New Document modal dialog (`L5`), modeled after `photon-painter`.

use iced::widget::{
    button, center, column, container, mouse_area, opaque, row, scrollable, space, stack, text, text_input, tooltip,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Shadow, Size, mouse};
use photon_painter_engine_ui::{ButtonVariant, IconId};
use photon_painter_ui_kit::{ButtonSize, DialogMetrics, NewDocumentDialogSpec, PresetCardSpec, StudioChoiceSpec};

use crate::kit::{divider, icon_button, modal_overlay, segmented_group, toggle_control};
use crate::studio::StudioEvent;
use crate::theme::ThemeTokens;

/// Text-buffer values owned cleanly by the host shell while editing numeric inputs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NewDocDraftInputs {
    pub width_text: String,
    pub height_text: String,
    pub ppi_text: String,
}

/// Default responsive `(width, height)` for the New Document modal dialog.
pub fn new_document_default_size(window_size: Size) -> [f32; 2] {
    let max_w = (window_size.width - 24.0).max(240.0);
    let max_h = (window_size.height - 24.0).max(200.0);
    let dlg_w = (window_size.width - 48.0).min(940.0).max(720.0_f32.min(max_w)).min(max_w);
    let dlg_h = (window_size.height - 48.0).min(590.0).max(470.0_f32.min(max_h)).min(max_h);
    [dlg_w, dlg_h]
}

/// Renders the two-pane New Document modal over an input-blocking dimmed backdrop.
#[allow(clippy::too_many_arguments)]
pub fn new_document_dialog_overlay<'a, Message: 'a>(
    tokens: ThemeTokens,
    base: Element<'a, Message>,
    spec: &'a NewDocumentDialogSpec,
    inputs: &'a NewDocDraftInputs,
    dialog_pos: Option<[f32; 2]>,
    dialog_size: Option<[f32; 2]>,
    window_size: Size,
    map_event: fn(StudioEvent) -> Message,
) -> Element<'a, Message> {
    let max_w = (window_size.width - 24.0).max(240.0);
    let max_h = (window_size.height - 24.0).max(200.0);
    let [default_w, default_h] = new_document_default_size(window_size);
    let [dlg_w, dlg_h] = dialog_size.map_or([default_w, default_h], |[w, h]| {
        [w.clamp(380.0_f32.min(max_w), max_w), h.clamp(260.0_f32.min(max_h), max_h)]
    });
    let card = new_document_dialog_card(tokens, spec, inputs, dlg_w).map(map_event);
    modal_overlay(tokens, base, card, dialog_pos, Some([dlg_w, dlg_h]), window_size)
}

/// Renders the two-pane New Document card (`Search + Categories` top, `Presets Grid | Details` body).
pub fn new_document_dialog_card<'a>(
    tokens: ThemeTokens,
    spec: &'a NewDocumentDialogSpec,
    inputs: &'a NewDocDraftInputs,
    dlg_w: f32,
) -> Element<'a, StudioEvent> {
    let narrow = dlg_w < 680.0;
    let grid_cols = if narrow { 2 } else { 4 };
    let metrics = DialogMetrics::from_tokens(&tokens.raw);
    let pad_x = metrics.header_padding[0];
    let pad_y = metrics.header_padding[1];
    let drag_label = container(
        text(spec.title.clone()).size(metrics.title_font_size).color(tokens.text).wrapping(text::Wrapping::None),
    )
    .width(Length::Fill)
    .padding(Padding { top: pad_y + 2.0, right: 8.0, bottom: pad_y + 2.0, left: pad_x })
    .align_y(iced::alignment::Vertical::Center);
    let drag_zone = mouse_area(drag_label).on_press(StudioEvent::NewDocDragStart).interaction(mouse::Interaction::Grab);
    let close_btn = container(icon_button(tokens, IconId::Close, ButtonVariant::Ghost, StudioEvent::NewDocClose))
        .padding(Padding { top: 0.0, right: pad_x, bottom: 0.0, left: 0.0 })
        .align_y(iced::alignment::Vertical::Center);
    let header = container(row![drag_zone, close_btn].spacing(0).align_y(Alignment::Center))
        .width(Length::Fill)
        .style(move |_| tokens.dialog_header_style());

    let top_row = top_filter_bar(tokens, spec, narrow);
    let left_pane = preset_grid_pane(tokens, spec, grid_cols);
    let right_pane = details_pane(tokens, spec, inputs, narrow);

    let (left_portion, right_portion) = if narrow { (50, 50) } else { (56, 44) };
    let two_panes = row![
        container(left_pane).width(Length::FillPortion(left_portion)).height(Length::Fill),
        container(right_pane).width(Length::FillPortion(right_portion)).height(Length::Fill),
    ]
    .spacing(12)
    .width(Length::Fill)
    .height(Length::Fill);

    let body = column![top_row, two_panes]
        .spacing(tokens.raw.section_gap())
        .padding(metrics.body_padding as u16)
        .width(Length::Fill)
        .height(Length::Fill);

    let reset_btn = action_btn(tokens, &spec.reset_label, ButtonVariant::Secondary, StudioEvent::NewDocReset);
    let from_clip_btn = action_btn_opt(
        tokens,
        &spec.from_clipboard_label,
        ButtonVariant::Secondary,
        spec.has_clipboard.then_some(StudioEvent::NewDocFromClipboard),
        &spec.from_clipboard_tooltip,
    );
    let cancel_btn = action_btn(tokens, &spec.cancel_label, ButtonVariant::Secondary, StudioEvent::NewDocClose);
    let create_btn = action_btn(tokens, &spec.create_label, ButtonVariant::Primary, StudioEvent::NewDocConfirm);

    let footer_row = row![reset_btn, from_clip_btn, space::horizontal(), cancel_btn, create_btn]
        .spacing(metrics.footer_spacing)
        .align_y(Alignment::Center)
        .width(Length::Fill);
    let footer_bar = container(footer_row)
        .width(Length::Fill)
        .padding([metrics.footer_padding[1] as u16, metrics.footer_padding[0] as u16])
        .style(move |_| tokens.dialog_footer_style());
    let resize_grip =
        crate::kit::dialog_resize_grip(tokens, metrics.resize_grip_size).map(|_| StudioEvent::NewDocResizeStart);
    let grip_overlay = container(resize_grip)
        .width(Length::Fill)
        .height(Length::Shrink)
        .align_x(iced::alignment::Horizontal::Right)
        .padding(Padding { top: 0.0, right: 3.0, bottom: 3.0, left: 0.0 });
    let footer = stack![footer_bar, column![space::vertical(), grip_overlay].width(Length::Fill).height(Length::Fill)]
        .width(Length::Fill)
        .height(Length::Shrink);

    let card = column![header, divider(tokens), body, divider(tokens), footer].width(Length::Fill).height(Length::Fill);

    opaque(
        container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(1)
            .clip(true)
            .style(move |_| tokens.dialog_style()),
    )
}

fn top_filter_bar<'a>(tokens: ThemeTokens, spec: &'a NewDocumentDialogSpec, narrow: bool) -> Element<'a, StudioEvent> {
    let pad_input = tokens.raw.input_padding();
    let search_w = if narrow { 156.0 } else { 215.0 };
    let search = text_input(&spec.search_hint, &spec.search_query)
        .width(Length::Fixed(search_w))
        .size(tokens.raw.font_size_sm)
        .padding([pad_input[1], pad_input[0]])
        .style(move |_, st| tokens.input_style(st))
        .on_input(StudioEvent::NewDocSearchChanged);

    let pad_chip = tokens.raw.chip_padding();
    let mut chips = row![].spacing(4).align_y(Alignment::Center);
    for cat in &spec.categories {
        let key = cat.key.clone();
        let active = cat.active;
        let variant = if active { ButtonVariant::Primary } else { ButtonVariant::Secondary };
        let fg = tokens.button_style(button::Status::Active, variant, active).text_color;
        let btn =
            button(text(cat.label.clone()).size(tokens.raw.font_size_sm).color(fg).wrapping(text::Wrapping::None))
                .padding([pad_chip[1], pad_chip[0]])
                .style(move |_, st| tokens.button_style(st, variant, active))
                .on_press(StudioEvent::NewDocSelectCategory(key));
        chips = chips.push(btn);
    }

    let chips_scroll = scrollable(chips)
        .direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::new().width(3).margin(0).scroller_width(3)))
        .width(Length::Fill);

    row![search, chips_scroll].spacing(tokens.raw.label_gap()).align_y(Alignment::Center).width(Length::Fill).into()
}

fn preset_grid_pane<'a>(tokens: ThemeTokens, spec: &'a NewDocumentDialogSpec, cols: usize) -> Element<'a, StudioEvent> {
    let mut grid_col = column![].spacing(6).width(Length::Fill);

    if !spec.recent_cards.is_empty() && spec.search_query.trim().is_empty() {
        grid_col =
            grid_col.push(text(spec.recent_heading.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted));
        for chunk in spec.recent_cards.chunks(cols) {
            grid_col = grid_col.push(preset_row_cols(tokens, chunk, cols));
        }
        grid_col = grid_col.push(divider(tokens));
    }

    grid_col = grid_col.push(text(spec.grid_heading.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted));

    if spec.grid_cards.is_empty() {
        grid_col = grid_col.push(
            container(text(spec.empty_grid_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted))
                .padding(16),
        );
    } else {
        for chunk in spec.grid_cards.chunks(cols) {
            grid_col = grid_col.push(preset_row_cols(tokens, chunk, cols));
        }
    }

    let scroll = scrollable(grid_col)
        .direction(scrollable::Direction::Vertical(scrollable::Scrollbar::new().width(4).margin(0).scroller_width(4)))
        .width(Length::Fill)
        .height(Length::Fill);

    container(scroll)
        .padding(tokens.raw.panel_padding())
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| recessed_pane_style(tokens))
        .into()
}

fn preset_row_cols<'a>(tokens: ThemeTokens, cards: &'a [PresetCardSpec], cols: usize) -> Element<'a, StudioEvent> {
    let mut r = row![].spacing(6).width(Length::Fill);
    for idx in 0..cols {
        if let Some(card) = cards.get(idx) {
            r = r.push(container(preset_card_tile(tokens, card)).width(Length::FillPortion(1)));
        } else {
            r = r.push(container(space()).width(Length::FillPortion(1)));
        }
    }
    r.into()
}

fn preset_card_tile<'a>(tokens: ThemeTokens, card: &'a PresetCardSpec) -> Element<'a, StudioEvent> {
    let preview_w_px = card.width_px.max(1) as f32;
    let preview_h_px = card.height_px.max(1) as f32;
    let aspect = preview_w_px / preview_h_px;
    let (pw, ph) = if aspect >= 1.0 {
        let w = 44.0_f32.min(26.0 * aspect);
        (w.max(12.0), (w / aspect).max(10.0))
    } else {
        let h = 26.0_f32;
        ((h * aspect).max(10.0), h)
    };

    let selected = card.selected;
    let id = card.id.clone();
    let silhouette = container(space())
        .width(Length::Fixed(pw))
        .height(Length::Fixed(ph))
        .style(move |_| silhouette_style(tokens, selected));

    let preview_box = container(center(silhouette)).width(Length::Fill).height(Length::Fixed(30.0));

    let font_xs = (tokens.raw.font_size_sm - 1.0).max(10.0);
    let body = column![
        preview_box,
        text(card.name.clone()).size(tokens.raw.font_size_sm).color(tokens.text).wrapping(text::Wrapping::None),
        text(card.size_label.clone()).size(font_xs).color(tokens.text_muted).wrapping(text::Wrapping::None),
        text(card.ppi_label.clone()).size(font_xs).color(tokens.text_muted).wrapping(text::Wrapping::None),
    ]
    .spacing(2)
    .align_x(Alignment::Center)
    .width(Length::Fill);

    button(container(body).padding([6, 4]).width(Length::Fill).height(Length::Fixed(86.0)).clip(true))
        .width(Length::Fill)
        .padding(0)
        .style(move |_, st| card_button_style(tokens, st, selected))
        .on_press(StudioEvent::NewDocSelectPreset(id))
        .into()
}

fn details_pane<'a>(
    tokens: ThemeTokens,
    spec: &'a NewDocumentDialogSpec,
    inputs: &'a NewDocDraftInputs,
    narrow: bool,
) -> Element<'a, StudioEvent> {
    let label_w = if narrow { 64.0 } else { 86.0 };
    let unit_w = if narrow { 96.0 } else { 128.0 };
    let name_input = compact_input(tokens, "", &spec.doc_name, StudioEvent::NewDocNameChanged);

    let unit_bar = choice_row(tokens, &spec.unit_choices, &spec.unit_key, StudioEvent::NewDocUnitChanged);
    let width_input = compact_input(tokens, "px", &inputs.width_text, StudioEvent::NewDocWidthTextChanged);
    let width_ctrl = row![container(unit_bar).width(Length::Fixed(unit_w)), width_input].spacing(6);

    let swap_btn = tooltip(
        icon_button(tokens, IconId::Swap, ButtonVariant::Secondary, StudioEvent::NewDocSwapOrientation),
        container(text(spec.swap_orientation_tooltip.clone()).size(tokens.raw.font_size_sm))
            .padding(6)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Top,
    );
    let height_input = compact_input(tokens, "px", &inputs.height_text, StudioEvent::NewDocHeightTextChanged);
    let height_ctrl = row![swap_btn, height_input].spacing(6).align_y(Alignment::Center);

    let ppi_input = compact_input(tokens, "72", &inputs.ppi_text, StudioEvent::NewDocPpiTextChanged);
    let ppi_ctrl = row![text("PPI").size(tokens.raw.font_size_sm).color(tokens.text_muted), ppi_input]
        .spacing(8)
        .align_y(Alignment::Center);

    let color_bar =
        choice_row(tokens, &spec.color_model_choices, &spec.color_model_key, StudioEvent::NewDocColorModelChanged);
    let bg_bar = choice_row(tokens, &spec.bg_preset_choices, &spec.bg_preset_key, StudioEvent::NewDocBgPresetChanged);
    let bg_mode_bar = choice_row(tokens, &spec.bg_mode_choices, &spec.bg_mode_key, StudioEvent::NewDocBgModeChanged);

    let mut details = column![
        setting_row(tokens, &spec.name_label, label_w, name_input),
        setting_row(tokens, &spec.width_label, label_w, width_ctrl),
        setting_row(tokens, &spec.height_label, label_w, height_ctrl),
        setting_row(tokens, &spec.resolution_label, label_w, ppi_ctrl),
        divider(tokens),
        setting_row(tokens, &spec.color_model_label, label_w, color_bar),
        divider(tokens),
        setting_row(tokens, &spec.background_label, label_w, bg_bar),
        setting_row(tokens, &spec.bg_mode_label, label_w, bg_mode_bar),
    ]
    .spacing(6)
    .width(Length::Fill);

    if spec.show_add_empty_layer {
        details = details.push(toggle_control(
            tokens,
            spec.add_empty_layer,
            spec.add_empty_layer_label.clone(),
            true,
            StudioEvent::NewDocToggleEmptyLayer,
        ));
    }

    let mut preset_actions =
        row![action_btn(tokens, &spec.save_preset_label, ButtonVariant::Secondary, StudioEvent::NewDocSavePreset)]
            .spacing(6)
            .align_y(Alignment::Center);
    if spec.can_delete_preset {
        preset_actions = preset_actions.push(action_btn(
            tokens,
            &spec.delete_preset_label,
            ButtonVariant::Danger,
            StudioEvent::NewDocDeletePreset,
        ));
    }

    details = details
        .push(divider(tokens))
        .push(preset_actions)
        .push(text(spec.summary_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted));

    scrollable(details).width(Length::Fill).height(Length::Fill).into()
}

fn setting_row<'a>(
    tokens: ThemeTokens,
    label: &str,
    label_w: f32,
    control: impl Into<Element<'a, StudioEvent>>,
) -> Element<'a, StudioEvent> {
    row![
        container(text(label.to_string()).size(tokens.raw.font_size_sm).color(tokens.text_muted))
            .width(Length::Fixed(label_w)),
        container(control.into()).width(Length::Fill),
    ]
    .spacing(tokens.raw.label_gap())
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .into()
}

fn compact_input<'a>(
    tokens: ThemeTokens,
    placeholder: &str,
    value: &str,
    on_change: fn(String) -> StudioEvent,
) -> Element<'a, StudioEvent> {
    let pad = tokens.raw.input_padding();
    text_input(placeholder, value)
        .width(Length::Fill)
        .size(tokens.raw.font_size_sm)
        .padding([pad[1], pad[0]])
        .style(move |_, st| tokens.input_style(st))
        .on_input(on_change)
        .into()
}

fn choice_row<'a>(
    tokens: ThemeTokens,
    choices: &[StudioChoiceSpec],
    selected_key: &str,
    on_pick: fn(String) -> StudioEvent,
) -> Element<'a, StudioEvent> {
    let labels: Vec<String> = choices.iter().map(|c| c.label.clone()).collect();
    let selected_label = choices.iter().find(|c| c.key == selected_key).map_or_else(String::new, |c| c.label.clone());
    let pairs: Vec<(String, String)> = choices.iter().map(|c| (c.label.clone(), c.key.clone())).collect();
    segmented_group(tokens, &labels, &selected_label, true, move |picked_label| {
        let key = pairs.iter().find(|(lbl, _)| lbl == &picked_label).map_or(picked_label, |(_, k)| k.clone());
        on_pick(key)
    })
}

fn action_btn<'a>(
    tokens: ThemeTokens,
    label: &str,
    variant: ButtonVariant,
    event: StudioEvent,
) -> Element<'a, StudioEvent> {
    action_btn_opt(tokens, label, variant, Some(event), "")
}

fn action_btn_opt<'a>(
    tokens: ThemeTokens,
    label: &str,
    variant: ButtonVariant,
    event: Option<StudioEvent>,
    tip: &str,
) -> Element<'a, StudioEvent> {
    let active = variant == ButtonVariant::Primary;
    let status = if event.is_some() { button::Status::Active } else { button::Status::Disabled };
    let fg = tokens.button_style(status, variant, active).text_color;
    let pad = ButtonSize::Standard.padding();
    let min_content_w = (84.0 - pad[0] * 2.0).max(0.0);
    let content = column![
        text(label.to_string())
            .size(ButtonSize::Standard.font_size(&tokens.raw))
            .color(fg)
            .wrapping(text::Wrapping::None),
        space().width(Length::Fixed(min_content_w)).height(Length::Fixed(0.0)),
    ]
    .align_x(Alignment::Center);
    let mut btn = button(container(content).height(Length::Fill).align_y(Alignment::Center))
        .height(Length::Fixed(ButtonSize::Standard.min_height()))
        .padding([0, pad[0] as u16])
        .style(move |_, st| tokens.button_style(st, variant, active));
    if let Some(ev) = event {
        btn = btn.on_press(ev);
    }
    if tip.is_empty() {
        btn.into()
    } else {
        tooltip(
            btn,
            container(text(tip.to_string()).size(tokens.raw.font_size_sm).color(tokens.text))
                .padding([4, 8])
                .style(move |_| tokens.panel_style()),
            tooltip::Position::Top,
        )
        .into()
    }
}

fn recessed_pane_style(tokens: ThemeTokens) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgba8(
            tokens.raw.background.r,
            tokens.raw.background.g,
            tokens.raw.background.b,
            1.0,
        ))),
        text_color: Some(tokens.text),
        border: Border { color: tokens.border, width: 1.0, radius: tokens.raw.radius_sm.into() },
        shadow: Shadow::default(),
        snap: true,
    }
}

fn silhouette_style(tokens: ThemeTokens, selected: bool) -> container::Style {
    container::Style {
        background: Some(Background::Color(tokens.surface_alt)),
        border: Border { color: if selected { tokens.accent } else { tokens.border }, width: 1.0, radius: 1.0.into() },
        ..container::Style::default()
    }
}

fn card_button_style(tokens: ThemeTokens, status: button::Status, selected: bool) -> button::Style {
    let bg = if selected {
        Color::from_rgba8(
            tokens.raw.surface_selected.r,
            tokens.raw.surface_selected.g,
            tokens.raw.surface_selected.b,
            1.0,
        )
    } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
        Color::from_rgba8(tokens.raw.surface_hover.r, tokens.raw.surface_hover.g, tokens.raw.surface_hover.b, 1.0)
    } else {
        tokens.surface
    };
    let border = if selected { tokens.accent } else { tokens.border };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: tokens.text,
        border: Border { color: border, width: 1.0, radius: tokens.raw.radius_sm.into() },
        shadow: Shadow::default(),
        snap: true,
    }
}

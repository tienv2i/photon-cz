//! Reusable 5-region modal Canvas Studio Dialog shell (`L5`, `iced + wgpu`).
//!
//! Provides a unified modal workspace pattern (`Titlebar`, `Top Mask/Brush Toolbar`,
//! `Left Sidebar` [ToolRail or Wide Panel], `Center GPU Stage`, `Right Accordion Sidebar`,
//! `Footer` with `Reset / Preview / View Mode / Zoom / Cancel / Apply`) for heavy interactive
//! features such as Liquify and Camera Raw.

use iced::widget::{
    Column, Row, button, center, column, container, opaque, pick_list, row, scrollable, space, stack, text, text_input,
    tooltip,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Shadow, Size};
use photon_painter_engine_ui::{ButtonVariant, DialogChoice, DialogFieldKind, IconId, StudioLeftMode, StudioViewMode};
use photon_painter_ui_kit::{
    ButtonSize, DialogFieldModel, StudioDialogMetrics, StudioDialogViewModel, StudioSectionModel, StudioToolModel,
};
use serde_json::{Value, json};

use crate::kit::{divider, toggle_control};
use crate::overlay_tooltip::overlay_safe_tooltip;
use crate::pill::vector_icon_widget;
use crate::scrubber::CompactScrubber;
use crate::theme::ThemeTokens;

/// Domain-agnostic UI events emitted by [`canvas_studio_dialog_overlay`].
#[derive(Clone, Debug, PartialEq)]
pub enum StudioDialogEvent {
    Close,
    ToggleMaximize,
    ToggleLeftSidebar,
    ToggleRightSidebar,
    SelectTool(String),
    ToggleSection(String),
    FieldChanged(String, Value),
    SetViewMode(StudioViewMode),
    TogglePreview(bool),
    Reset,
    Undo,
    Redo,
    ZoomStep(f32),
    ZoomFit,
    Cancel,
    Apply,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ViewModeChoice {
    mode: StudioViewMode,
    label: String,
}

impl std::fmt::Display for ViewModeChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

/// Optional custom sub-views injected into the 5-region [`canvas_studio_dialog_overlay`] shell.
pub struct StudioDialogSlots<'a, Message> {
    /// Interactive GPU canvas stage rendered in the center region.
    pub stage: Element<'a, Message>,
    /// Optional custom left panel body when `left_mode == StudioLeftMode::Panel`.
    pub left_panel: Option<Element<'a, Message>>,
    /// Optional header widget pinned above right-sidebar accordions (e.g. Live Histogram).
    pub right_header: Option<Element<'a, Message>>,
}

/// Renders the 5-region modal Canvas Studio Dialog over `underlay` inside an opaque backdrop.
pub fn canvas_studio_dialog_overlay<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    vm: &'a StudioDialogViewModel,
    window_size: Size,
    underlay: Element<'a, Message>,
    slots: StudioDialogSlots<'a, Message>,
    map: fn(StudioDialogEvent) -> Message,
) -> Element<'a, Message> {
    let metrics = StudioDialogMetrics::from_tokens(&tokens.raw);
    let layout = metrics.resolve_layout(
        [window_size.width, window_size.height],
        vm.left_mode,
        vm.left_collapsed,
        vm.right_collapsed,
        vm.maximized,
    );

    let titlebar = build_titlebar(tokens, vm, layout.titlebar_height, map);
    let toolbar = build_top_toolbar(tokens, vm, layout.toolbar_height, map);
    let center_row = build_center_row(tokens, vm, &layout, slots, map);
    let footer = build_footer(tokens, vm, layout.footer_height, map);

    let mut shell_col = column![titlebar, divider(tokens)].spacing(0).width(Length::Fill).height(Length::Fill);
    if !vm.top_controls.is_empty() {
        shell_col = shell_col.push(toolbar).push(divider(tokens));
    }
    if let Some(err) = &vm.error {
        shell_col = shell_col.push(error_strip(tokens, err.clone())).push(divider(tokens));
    }
    shell_col = shell_col.push(center_row).push(divider(tokens)).push(footer);

    let card_radius = layout.radius;
    let card = container(shell_col)
        .width(Length::Fixed(layout.outer_size[0]))
        .height(Length::Fixed(layout.outer_size[1]))
        .clip(true)
        .style(move |_| container::Style {
            background: Some(Background::Color(tokens.surface)),
            border: Border { color: tokens.border, width: 1.0, radius: card_radius.into() },
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.45),
                offset: iced::Vector::new(0.0, 8.0),
                blur_radius: 24.0,
            },
            ..container::Style::default()
        });

    let backdrop =
        opaque(container(center(card)).width(Length::Fill).height(Length::Fill).style(|_| container::Style {
            background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.56))),
            ..container::Style::default()
        }));

    stack![underlay, backdrop].width(Length::Fill).height(Length::Fill).into()
}

fn studio_tooltip<'a, Message: 'a>(
    tokens: ThemeTokens,
    content: impl Into<Element<'a, Message>>,
    label: String,
) -> Element<'a, Message> {
    let tip = container(text(label).size(tokens.raw.font_size_sm).color(tokens.text).wrapping(text::Wrapping::None))
        .padding([4, 8])
        .style(move |_| tokens.popup_style());
    overlay_safe_tooltip(content, tip, tooltip::Position::Bottom, 4.0)
}

fn ghost_icon_btn<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    icon: IconId,
    size_px: f32,
    active: bool,
    enabled: bool,
    tooltip_label: String,
    msg: Message,
) -> Element<'a, Message> {
    let fg = if !enabled {
        Color { a: 0.42, ..tokens.text_muted }
    } else if active {
        tokens.accent
    } else {
        tokens.text
    };
    let icon_px = (size_px - 10.0).clamp(12.0, 18.0);
    let mut b = button(center(vector_icon_widget(icon, icon_px, fg)))
        .width(Length::Fixed(size_px))
        .height(Length::Fixed(size_px))
        .padding(0)
        .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, active));
    if enabled {
        b = b.on_press(msg);
    }
    studio_tooltip(tokens, b, tooltip_label)
}

fn build_titlebar<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    vm: &'a StudioDialogViewModel,
    height: f32,
    map: fn(StudioDialogEvent) -> Message,
) -> Element<'a, Message> {
    let title = text(vm.title.clone()).size(tokens.raw.font_size_md).color(tokens.text).wrapping(text::Wrapping::None);

    let bar = row![
        title,
        space::horizontal(),
        ghost_icon_btn(
            tokens,
            IconId::Undo,
            24.0,
            false,
            vm.can_undo,
            vm.labels.undo.clone(),
            map(StudioDialogEvent::Undo)
        ),
        ghost_icon_btn(
            tokens,
            IconId::Redo,
            24.0,
            false,
            vm.can_redo,
            vm.labels.redo.clone(),
            map(StudioDialogEvent::Redo)
        ),
        vertical_sep(tokens),
        ghost_icon_btn(
            tokens,
            IconId::ChevronLeft,
            24.0,
            !vm.left_collapsed,
            true,
            vm.labels.toggle_left.clone(),
            map(StudioDialogEvent::ToggleLeftSidebar),
        ),
        ghost_icon_btn(
            tokens,
            IconId::ChevronRight,
            24.0,
            !vm.right_collapsed,
            true,
            vm.labels.toggle_right.clone(),
            map(StudioDialogEvent::ToggleRightSidebar),
        ),
        ghost_icon_btn(
            tokens,
            IconId::Maximize,
            24.0,
            vm.maximized,
            true,
            vm.labels.maximize.clone(),
            map(StudioDialogEvent::ToggleMaximize),
        ),
        ghost_icon_btn(
            tokens,
            IconId::Close,
            24.0,
            false,
            true,
            vm.labels.close.clone(),
            map(StudioDialogEvent::Close),
        ),
    ]
    .spacing(4)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .height(Length::Fill);

    container(bar)
        .width(Length::Fill)
        .height(Length::Fixed(height))
        .padding([0, 10])
        .style(move |_| tokens.toolbar_style())
        .into()
}

fn build_top_toolbar<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    vm: &'a StudioDialogViewModel,
    height: f32,
    map: fn(StudioDialogEvent) -> Message,
) -> Element<'a, Message> {
    let mut items = Row::new().spacing(8).align_y(Alignment::Center);
    for field in &vm.top_controls {
        items = items.push(render_toolbar_field(tokens, field, map));
    }
    let bar = scrollable(container(items).padding([4, 10]).align_y(Alignment::Center))
        .direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::new().width(3).scroller_width(3)))
        .width(Length::Fill)
        .height(Length::Fill);

    container(bar).width(Length::Fill).height(Length::Fixed(height)).style(move |_| tokens.toolbar_style()).into()
}

fn render_toolbar_field<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    field: &'a DialogFieldModel,
    map: fn(StudioDialogEvent) -> Message,
) -> Element<'a, Message> {
    let key = field.key.clone();
    let enabled = !field.disabled;
    match &field.kind {
        DialogFieldKind::Number { min, max, step } => {
            let val_text = format_number_value(field.number_value, *step);
            CompactScrubber::new(
                tokens,
                field.label.clone(),
                val_text,
                field.number_value as f32,
                *min as f32,
                *max as f32,
                (*step as f32).max(0.01),
                122.0,
                enabled,
                move |v| map(StudioDialogEvent::FieldChanged(key.clone(), json!(f64::from(v)))),
            )
            .into()
        }
        DialogFieldKind::Toggle => toggle_control(tokens, field.bool_value, field.label.clone(), enabled, move |b| {
            map(StudioDialogEvent::FieldChanged(key.clone(), Value::Bool(b)))
        }),
        DialogFieldKind::Select { options } => {
            let selected = options.iter().find(|o| o.as_str() == field.text_value).cloned();
            pick_list(options.clone(), selected, move |v| {
                map(StudioDialogEvent::FieldChanged(key.clone(), Value::String(v)))
            })
            .text_size(tokens.raw.font_size_sm)
            .padding([3, 8])
            .style(move |_, st| tokens.pick_list_style(st))
            .menu_style(move |_| tokens.pick_menu_style())
            .into()
        }
        DialogFieldKind::AnchorGrid { options } => {
            crate::kit::anchor_grid(tokens, options, &field.text_value, enabled, move |value| {
                map(StudioDialogEvent::FieldChanged(key.clone(), Value::String(value)))
            })
        }
        DialogFieldKind::LocalizedSelect { options } => {
            let selected = options.iter().find(|o| o.value == field.text_value).cloned();
            pick_list(options.clone(), selected, move |choice: DialogChoice| {
                map(StudioDialogEvent::FieldChanged(key.clone(), Value::String(choice.value)))
            })
            .text_size(tokens.raw.font_size_sm)
            .padding([3, 8])
            .style(move |_, st| tokens.pick_list_style(st))
            .menu_style(move |_| tokens.pick_menu_style())
            .into()
        }
        DialogFieldKind::Text | DialogFieldKind::Info => text(format!("{}: {}", field.label, field.text_value))
            .size(tokens.raw.font_size_sm)
            .color(tokens.text_muted)
            .wrapping(text::Wrapping::None)
            .into(),
    }
}

fn build_center_row<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    vm: &'a StudioDialogViewModel,
    layout: &photon_painter_ui_kit::StudioDialogLayout,
    slots: StudioDialogSlots<'a, Message>,
    map: fn(StudioDialogEvent) -> Message,
) -> Element<'a, Message> {
    let mut main_row = Row::new().spacing(0).width(Length::Fill).height(Length::Fill);

    if layout.left_width > 0.0 {
        let left_el: Element<'a, Message> = match vm.left_mode {
            StudioLeftMode::ToolRail => build_tool_rail(tokens, &vm.tools, layout.left_width, map),
            StudioLeftMode::Panel => {
                let body = slots.left_panel.unwrap_or_else(|| space::horizontal().into());
                container(scrollable(body).width(Length::Fill).height(Length::Fill))
                    .width(Length::Fixed(layout.left_width))
                    .height(Length::Fill)
                    .padding(6)
                    .style(move |_| tokens.panel_style())
                    .into()
            }
        };
        main_row = main_row.push(left_el).push(vertical_divider(tokens));
    }

    let stage_box = container(slots.stage)
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(move |_| tokens.canvas_style());
    main_row = main_row.push(stage_box);

    if layout.right_width > 0.0 {
        let right_el = build_right_sidebar(tokens, vm, layout.right_width, slots.right_header, map);
        main_row = main_row.push(vertical_divider(tokens)).push(right_el);
    }

    main_row.into()
}

fn build_tool_rail<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    tools: &'a [StudioToolModel],
    width: f32,
    map: fn(StudioDialogEvent) -> Message,
) -> Element<'a, Message> {
    let mut col = Column::new().spacing(4).align_x(Alignment::Center).width(Length::Fill);
    for tool in tools {
        let id = tool.id.clone();
        col = col.push(ghost_icon_btn(
            tokens,
            tool.icon,
            28.0,
            tool.active,
            tool.enabled,
            tool.tooltip.clone(),
            map(StudioDialogEvent::SelectTool(id)),
        ));
    }
    container(scrollable(container(col).padding([6, 4])).width(Length::Fill).height(Length::Fill))
        .width(Length::Fixed(width))
        .height(Length::Fill)
        .style(move |_| tokens.panel_style())
        .into()
}

fn build_right_sidebar<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    vm: &'a StudioDialogViewModel,
    width: f32,
    right_header: Option<Element<'a, Message>>,
    map: fn(StudioDialogEvent) -> Message,
) -> Element<'a, Message> {
    let mut col = Column::new().spacing(6).width(Length::Fill);
    if let Some(hdr) = right_header {
        col = col.push(hdr).push(divider(tokens));
    }
    for sec in &vm.sections {
        col = col.push(build_accordion_section(tokens, sec, map));
    }
    container(
        scrollable(container(col).padding(Padding::from([8, 8])).width(Length::Fill))
            .width(Length::Fill)
            .height(Length::Fill),
    )
    .width(Length::Fixed(width))
    .height(Length::Fill)
    .style(move |_| tokens.panel_style())
    .into()
}

fn build_accordion_section<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    sec: &'a StudioSectionModel,
    map: fn(StudioDialogEvent) -> Message,
) -> Element<'a, Message> {
    let chevron = if sec.expanded { IconId::ChevronDown } else { IconId::ChevronRight };
    let sec_id = sec.id.clone();
    let header_row = row![
        vector_icon_widget(chevron, 12.0, tokens.text_muted),
        text(sec.title.clone()).size(tokens.raw.font_size_sm).color(tokens.text).wrapping(text::Wrapping::None),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let header_btn = button(header_row)
        .width(Length::Fill)
        .padding([4, 6])
        .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
        .on_press(map(StudioDialogEvent::ToggleSection(sec_id)));

    let mut sec_col = column![header_btn].spacing(4).width(Length::Fill);
    if sec.expanded {
        let mut body = Column::new().spacing(6).width(Length::Fill);
        for field in &sec.fields {
            body = body.push(render_sidebar_field(tokens, field, map));
        }
        sec_col = sec_col.push(container(body).padding([2, 4]).width(Length::Fill));
    }
    sec_col.push(divider(tokens)).into()
}

fn render_sidebar_field<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    field: &'a DialogFieldModel,
    map: fn(StudioDialogEvent) -> Message,
) -> Element<'a, Message> {
    let key = field.key.clone();
    let enabled = !field.disabled;
    match &field.kind {
        DialogFieldKind::Number { min, max, step } => {
            let val_text = format_number_value(field.number_value, *step);
            CompactScrubber::new(
                tokens,
                field.label.clone(),
                val_text,
                field.number_value as f32,
                *min as f32,
                *max as f32,
                (*step as f32).max(0.01),
                0.0, // Length::Fill inside sidebar panel
                enabled,
                move |v| map(StudioDialogEvent::FieldChanged(key.clone(), json!(f64::from(v)))),
            )
            .into()
        }
        DialogFieldKind::Toggle => toggle_control(tokens, field.bool_value, field.label.clone(), enabled, move |b| {
            map(StudioDialogEvent::FieldChanged(key.clone(), Value::Bool(b)))
        }),
        DialogFieldKind::Select { options } => {
            let selected = options.iter().find(|o| o.as_str() == field.text_value).cloned();
            let lbl = text(field.label.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted);
            let pl = pick_list(options.clone(), selected, move |v| {
                map(StudioDialogEvent::FieldChanged(key.clone(), Value::String(v)))
            })
            .width(Length::Fill)
            .text_size(tokens.raw.font_size_sm)
            .padding([3, 8])
            .style(move |_, st| tokens.pick_list_style(st))
            .menu_style(move |_| tokens.pick_menu_style());
            column![lbl, pl].spacing(2).width(Length::Fill).into()
        }
        DialogFieldKind::AnchorGrid { options } => {
            crate::kit::anchor_grid(tokens, options, &field.text_value, enabled, move |value| {
                map(StudioDialogEvent::FieldChanged(key.clone(), Value::String(value)))
            })
        }
        DialogFieldKind::LocalizedSelect { options } => {
            let selected = options.iter().find(|o| o.value == field.text_value).cloned();
            let lbl = text(field.label.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted);
            let pl = pick_list(options.clone(), selected, move |choice: DialogChoice| {
                map(StudioDialogEvent::FieldChanged(key.clone(), Value::String(choice.value)))
            })
            .width(Length::Fill)
            .text_size(tokens.raw.font_size_sm)
            .padding([3, 8])
            .style(move |_, st| tokens.pick_list_style(st))
            .menu_style(move |_| tokens.pick_menu_style());
            column![lbl, pl].spacing(2).width(Length::Fill).into()
        }
        DialogFieldKind::Text => {
            let lbl = text(field.label.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted);
            let mut inp = text_input("", &field.text_value)
                .size(tokens.raw.font_size_sm)
                .padding([4, 6])
                .style(move |_, st| tokens.input_style(st));
            if enabled {
                inp = inp.on_input(move |s| map(StudioDialogEvent::FieldChanged(key.clone(), Value::String(s))));
            }
            column![lbl, inp].spacing(2).width(Length::Fill).into()
        }
        DialogFieldKind::Info => row![
            text(field.label.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted),
            space::horizontal(),
            text(field.text_value.clone()).size(tokens.raw.font_size_sm).color(tokens.text),
        ]
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into(),
    }
}

fn build_footer<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    vm: &'a StudioDialogViewModel,
    height: f32,
    map: fn(StudioDialogEvent) -> Message,
) -> Element<'a, Message> {
    let reset_btn = footer_action_btn(
        tokens,
        vm.labels.reset.clone(),
        ButtonVariant::Secondary,
        ButtonSize::Compact,
        Some(map(StudioDialogEvent::Reset)),
    );
    let preview_toggle = toggle_control(tokens, vm.live_preview, vm.labels.preview.clone(), true, move |b| {
        map(StudioDialogEvent::TogglePreview(b))
    });

    let view_choices: Vec<ViewModeChoice> =
        vm.labels.view_modes.iter().map(|(m, label)| ViewModeChoice { mode: *m, label: label.clone() }).collect();
    let selected_view = view_choices.iter().find(|c| c.mode == vm.view_mode).cloned();
    let view_picker = pick_list(view_choices, selected_view, move |choice: ViewModeChoice| {
        map(StudioDialogEvent::SetViewMode(choice.mode))
    })
    .text_size(tokens.raw.font_size_sm)
    .padding([3, 8])
    .style(move |_, st| tokens.pick_list_style(st))
    .menu_style(move |_| tokens.pick_menu_style());

    let zoom_label = format!("{:.0}%", vm.zoom_pct);
    let zoom_fit_btn = button(
        container(text(zoom_label).size(tokens.raw.font_size_sm).wrapping(text::Wrapping::None))
            .height(Length::Fill)
            .align_y(Alignment::Center),
    )
    .height(Length::Fixed(24.0))
    .padding([0, 6])
    .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
    .on_press(map(StudioDialogEvent::ZoomFit));

    let cancel_btn = footer_action_btn(
        tokens,
        vm.labels.cancel.clone(),
        ButtonVariant::Secondary,
        ButtonSize::Standard,
        Some(map(StudioDialogEvent::Cancel)),
    );
    let apply_btn = footer_action_btn(
        tokens,
        vm.labels.apply.clone(),
        ButtonVariant::Primary,
        ButtonSize::Standard,
        vm.can_apply.then(|| map(StudioDialogEvent::Apply)),
    );

    let bar = row![
        reset_btn,
        preview_toggle,
        view_picker,
        space::horizontal(),
        ghost_icon_btn(
            tokens,
            IconId::ZoomOut,
            24.0,
            false,
            true,
            "-".to_string(),
            map(StudioDialogEvent::ZoomStep(0.8)),
        ),
        studio_tooltip(tokens, zoom_fit_btn, vm.labels.zoom_fit.clone()),
        ghost_icon_btn(
            tokens,
            IconId::ZoomIn,
            24.0,
            false,
            true,
            "+".to_string(),
            map(StudioDialogEvent::ZoomStep(1.25)),
        ),
        vertical_sep(tokens),
        cancel_btn,
        apply_btn,
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill)
    .height(Length::Fill);

    container(bar)
        .width(Length::Fill)
        .height(Length::Fixed(height))
        .padding([0, 10])
        .style(move |_| tokens.toolbar_style())
        .into()
}

fn footer_action_btn<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    label: String,
    variant: ButtonVariant,
    size: ButtonSize,
    msg: Option<Message>,
) -> Element<'a, Message> {
    let active = variant == ButtonVariant::Primary && msg.is_some();
    let pad = size.padding();
    button(
        container(text(label).size(size.font_size(&tokens.raw)).wrapping(text::Wrapping::None))
            .height(Length::Fill)
            .align_y(Alignment::Center),
    )
    .height(Length::Fixed(size.min_height()))
    .padding([0, pad[0] as u16])
    .style(move |_, st| tokens.button_style(st, variant, active))
    .on_press_maybe(msg)
    .into()
}

fn error_strip<'a, Message: 'a>(tokens: ThemeTokens, message: String) -> Element<'a, Message> {
    container(text(message).size(tokens.raw.font_size_sm).color(tokens.danger))
        .width(Length::Fill)
        .padding([4, 10])
        .style(move |_| container::Style {
            background: Some(Background::Color(Color { a: 0.14, ..tokens.danger })),
            ..container::Style::default()
        })
        .into()
}

fn vertical_divider<'a, Message: 'a>(tokens: ThemeTokens) -> Element<'a, Message> {
    container(space::vertical())
        .width(Length::Fixed(1.0))
        .height(Length::Fill)
        .style(move |_| tokens.divider_style())
        .into()
}

fn vertical_sep<'a, Message: 'a>(tokens: ThemeTokens) -> Element<'a, Message> {
    container(space::vertical())
        .width(Length::Fixed(1.0))
        .height(Length::Fixed(16.0))
        .style(move |_| tokens.divider_style())
        .into()
}

fn format_number_value(val: f64, step: f64) -> String {
    let decimals = if step < 0.05 {
        2
    } else if step < 1.0 {
        1
    } else {
        0
    };
    let s = format!("{val:.decimals$}");
    if decimals > 0 { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

//! Shared domain-agnostic `iced` Studio Chrome widgets (`L5`):
//! Splash/Home landing view, Top MenuBar + Dropdown Popovers, Options Toolbar,
//! Collapsible Left ToolRail (with Swatches & Quick Mask footer), and 2-Column Right Sidebar.

use iced::widget::{
    button, center, column, container, mouse_area, opaque, pin, row, scrollable, slider, space, stack, text, tooltip,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Shadow, Size, Theme};
use photon_cz_engine_ui::{ButtonVariant, IconId, Rgba8};
use photon_cz_ui_kit::{
    LayerRowSpec, LayersPanelSpec, MenuBarMetrics, MenuBarModel, MenuNode, OptionControlSpec, OptionsBarSpec,
    RightSidebarSpec, SidebarGroupSpec, SidebarPanelTab, SplashSpec, StudioChromeMetrics, ToolRailSpec, ToolSlotSpec,
};
use serde_json::{Value, json};

use crate::color_picker::{color_panel_body, swatches_panel_body};
use crate::kit::{divider, icon_button_enabled};
use crate::pill::vector_icon_widget;
use crate::theme::ThemeTokens;

/// Generic domain-agnostic interaction events emitted by shared Studio Chrome widgets.
#[derive(Clone, Debug)]
pub enum StudioEvent {
    ToggleMenu(String),
    CloseMenu,
    HoverSubmenu(Option<String>),
    RunCommand { command_id: String, params: Value },
    SelectTool(String),
    ToggleToolFlyout(Option<String>),
    ToggleRailColumns,
    SwapColors,
    ResetColors,
    SetColorRgba { target_bg: bool, color: Rgba8, hue_deg: Option<f32> },
    SelectSwatch(Rgba8),
    AddSwatch,
    ToggleQuickMask,
    CycleScreenMode,
    SelectSidebarTab { group_id: String, tab_index: usize },
    ToggleSidebarFlyout(String),
    CloseSidebarFlyout,
    OpenSplashPreset { width: u32, height: u32, title: String },
    OpenRecentFile(String),
    NewDocumentRequest,
    OpenFileRequest,
    ShowHome,
    SelectLayer(u64),
    ToggleLayerVisibility(u64),
    AddLayer,
    DeleteLayer(u64),
    CycleLayerBlend(i8),
    StepLayerOpacity(f32),
}

fn rgba(c: Rgba8) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, c.a as f32 / 255.0)
}

fn flat_tab_style(tokens: ThemeTokens, active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if active {
            rgba(tokens.raw.surface_selected)
        } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            rgba(tokens.raw.surface_hover)
        } else {
            Color::TRANSPARENT
        };
        let fg = if active { tokens.text } else { tokens.text_muted };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border { color: Color::TRANSPARENT, width: 0.0, radius: tokens.raw.radius_sm.into() },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

fn swatch_chip_style(color: Rgba8, border_color: Color) -> button::Style {
    button::Style {
        background: Some(Background::Color(rgba(color))),
        text_color: Color::TRANSPARENT,
        border: Border { color: border_color, width: 1.0, radius: 2.0.into() },
        shadow: Shadow::default(),
        snap: true,
    }
}

fn card_box_style(tokens: ThemeTokens) -> container::Style {
    container::Style {
        background: Some(Background::Color(tokens.surface_alt)),
        text_color: Some(tokens.text),
        border: Border { color: tokens.border, width: 1.0, radius: tokens.raw.radius_md.into() },
        shadow: Shadow::default(),
        snap: true,
    }
}

/// Renders the edge-to-edge top MenuBar (`File`, `Edit`, `Image`, ..., `Help`) with active highlighting.
pub fn themed_menubar<'a>(
    tokens: ThemeTokens,
    model: &'a MenuBarModel,
    open_menu_id: Option<&'a str>,
    app_title: &'a str,
    window_id: u64,
    on_close_window: Option<StudioEvent>,
) -> Element<'a, StudioEvent> {
    let m = MenuBarMetrics::default();
    let _ = window_id;
    let mut items = row![container(vector_icon_widget(IconId::Brush, 15.0, tokens.accent)).padding([0, 4]),]
        .spacing(2)
        .align_y(Alignment::Center);

    for top in &model.menus {
        let is_open = open_menu_id == Some(top.id.as_str());
        let id = top.id.clone();
        let lbl = text(top.label.clone()).size(m.font_size);
        let btn = button(lbl)
            .padding([m.item_pad_y as u16, m.item_pad_x as u16])
            .style(flat_tab_style(tokens, is_open))
            .on_press(StudioEvent::ToggleMenu(id));
        items = items.push(btn);
    }

    items = items.push(space::horizontal());
    items = items.push(text(app_title).size(m.font_size).color(tokens.text_muted));
    if let Some(ev) = on_close_window {
        items = items.push(space::horizontal().width(8));
        items = items.push(icon_button_enabled(tokens, IconId::Close, ButtonVariant::Ghost, true, ev));
    }

    let strip = container(items)
        .width(Length::Fill)
        .height(Length::Fixed(m.strip_height))
        .padding([0, 8])
        .align_y(Alignment::Center)
        .style(move |_| tokens.toolbar_style());
    column![strip, divider(tokens)].spacing(0).into()
}

/// Renders an open dropdown menu anchored beneath the corresponding top MenuBar button.
pub fn menubar_dropdown_overlay<'a, Message: 'a>(
    tokens: ThemeTokens,
    base: Element<'a, Message>,
    model: &'a MenuBarModel,
    open_menu_id: &'a str,
    open_submenu_id: Option<&'a str>,
    window_size: Size,
    map_event: fn(StudioEvent) -> Message,
) -> Element<'a, Message> {
    let m = MenuBarMetrics::default();
    let Some((menu_idx, menu_spec)) = model.menus.iter().enumerate().find(|(_, item)| item.id == open_menu_id) else {
        return base;
    };

    let anchor_x = (28.0 + (menu_idx as f32) * 56.0).clamp(6.0, (window_size.width - m.dropdown_width - 8.0).max(6.0));
    let anchor_y = m.strip_height + 2.0;

    let mut rows = column![].spacing(1).width(Length::Fixed(m.dropdown_width));
    let mut active_sub: Option<(usize, &Vec<MenuNode>)> = None;

    for (idx, node) in menu_spec.items.iter().enumerate() {
        match node {
            MenuNode::Separator => {
                rows = rows.push(container(divider(tokens)).padding([3, 8]).width(Length::Fill));
            }
            MenuNode::Action { label, shortcut, command_id, params, enabled, checked, .. } => {
                rows = rows.push(menu_action_row(
                    tokens,
                    m,
                    label,
                    shortcut,
                    command_id,
                    params.clone(),
                    *enabled,
                    *checked,
                ));
            }
            MenuNode::Submenu { id, label, enabled, children } => {
                let is_hovered = open_submenu_id == Some(id.as_str());
                if is_hovered {
                    active_sub = Some((idx, children));
                }
                let sub_id = id.clone();
                let fg = if *enabled { tokens.text } else { tokens.text_muted };
                let r = row![
                    text(label.clone()).size(m.font_size).color(fg),
                    space::horizontal(),
                    vector_icon_widget(IconId::ChevronRight, 11.0, fg),
                ]
                .align_y(Alignment::Center);
                let mut b = button(r)
                    .width(Length::Fill)
                    .height(Length::Fixed(m.row_height))
                    .padding([2, 10])
                    .style(move |_, st| tokens.menu_item_style(st, *enabled));
                if *enabled {
                    b = b.on_press(StudioEvent::HoverSubmenu(Some(sub_id)));
                }
                rows = rows.push(b);
            }
        }
    }

    let menu_card: Element<'a, StudioEvent> = opaque(
        container(rows).padding([4, 4]).width(Length::Fixed(m.dropdown_width)).style(move |_| tokens.panel_style()),
    );
    let dismiss: Element<'a, StudioEvent> = mouse_area(container(space()).width(Length::Fill).height(Length::Fill))
        .on_press(StudioEvent::CloseMenu)
        .on_right_press(StudioEvent::CloseMenu)
        .into();

    let mut overlay_stack =
        stack![base, dismiss.map(map_event), Element::from(pin(menu_card).x(anchor_x).y(anchor_y)).map(map_event)]
            .width(Length::Fill)
            .height(Length::Fill);

    if let Some((row_idx, children)) = active_sub {
        let mut sub_col = column![].spacing(1).width(Length::Fixed(m.dropdown_width - 12.0));
        for child in children {
            match child {
                MenuNode::Separator => {
                    sub_col = sub_col.push(container(divider(tokens)).padding([3, 8]).width(Length::Fill));
                }
                MenuNode::Action { label, shortcut, command_id, params, enabled, checked, .. } => {
                    sub_col = sub_col.push(menu_action_row(
                        tokens,
                        m,
                        label,
                        shortcut,
                        command_id,
                        params.clone(),
                        *enabled,
                        *checked,
                    ));
                }
                MenuNode::Submenu { label, .. } => {
                    sub_col = sub_col.push(
                        container(text(label.clone()).size(m.font_size).color(tokens.text_muted)).padding([4, 10]),
                    );
                }
            }
        }
        let sub_card = opaque(
            container(sub_col)
                .padding([4, 4])
                .width(Length::Fixed(m.dropdown_width - 12.0))
                .style(move |_| tokens.panel_style()),
        );
        let sub_x = (anchor_x + m.dropdown_width - 2.0).min((window_size.width - m.dropdown_width).max(8.0));
        let sub_y = anchor_y + (row_idx as f32) * (m.row_height * 0.85);
        overlay_stack = overlay_stack.push(Element::from(pin(sub_card).x(sub_x).y(sub_y)).map(map_event));
    }

    overlay_stack.into()
}

#[allow(clippy::too_many_arguments)]
fn menu_action_row<'a>(
    tokens: ThemeTokens,
    m: MenuBarMetrics,
    label: &str,
    shortcut: &str,
    command_id: &str,
    params: Value,
    enabled: bool,
    checked: Option<bool>,
) -> Element<'a, StudioEvent> {
    let fg = if enabled { tokens.text } else { tokens.text_muted };
    let mark = match checked {
        Some(true) => "●",
        Some(false) => "○",
        None => "",
    };
    let mut r = row![].spacing(6).align_y(Alignment::Center);
    if checked.is_some() {
        r = r.push(text(mark).size(m.font_size - 1.0).color(tokens.accent));
    }
    r = r.push(text(label.to_string()).size(m.font_size).color(fg)).push(space::horizontal());
    if !shortcut.is_empty() {
        r = r.push(text(shortcut.to_string()).size(m.font_size - 1.0).color(tokens.text_muted));
    }
    let mut b = button(r)
        .width(Length::Fill)
        .height(Length::Fixed(m.row_height))
        .padding([2, 10])
        .style(move |_, st| tokens.menu_item_style(st, enabled));
    if enabled {
        b = b.on_press(StudioEvent::RunCommand { command_id: command_id.to_string(), params });
    }
    b.into()
}

/// Renders the contextual horizontal Studio Options Toolbar (`32px`) below MenuBar.
pub fn themed_options_bar<'a>(tokens: ThemeTokens, spec: &'a OptionsBarSpec) -> Element<'a, StudioEvent> {
    let m = StudioChromeMetrics::default();
    let home_btn = tooltip(
        icon_button_enabled(tokens, IconId::Home, ButtonVariant::Ghost, true, StudioEvent::ShowHome),
        container(text(spec.home_tooltip.clone()).size(tokens.raw.font_size_sm))
            .padding(6)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Bottom,
    );
    let mut bar = row![
        home_btn,
        vertical_divider(tokens, 18.0),
        vector_icon_widget(spec.active_tool_icon, 14.0, tokens.accent),
        text(spec.active_tool_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text),
        vertical_divider(tokens, 18.0),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    for ctrl in &spec.controls {
        bar = bar.push(option_control_widget(tokens, ctrl));
    }

    bar = bar.push(space::horizontal());
    if spec.show_commit_cancel {
        let commit = button(text(spec.commit_label.clone()).size(tokens.raw.font_size_sm))
            .padding([3, 10])
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Primary, false))
            .on_press(StudioEvent::RunCommand { command_id: "painter.session.commit".to_string(), params: json!({}) });
        let cancel = button(text(spec.cancel_label.clone()).size(tokens.raw.font_size_sm))
            .padding([3, 10])
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, false))
            .on_press(StudioEvent::RunCommand { command_id: "painter.session.cancel".to_string(), params: json!({}) });
        bar = bar.push(cancel).push(commit);
    }

    let strip = container(bar)
        .width(Length::Fill)
        .height(Length::Fixed(m.options_bar_height))
        .padding([0, 8])
        .align_y(Alignment::Center)
        .style(move |_| tokens.toolbar_style());
    column![strip, divider(tokens)].spacing(0).into()
}

fn option_control_widget<'a>(tokens: ThemeTokens, ctrl: &'a OptionControlSpec) -> Element<'a, StudioEvent> {
    match ctrl {
        OptionControlSpec::Divider => vertical_divider(tokens, 16.0),
        OptionControlSpec::Label { text: s } => {
            text(s.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted).into()
        }
        OptionControlSpec::Action { label, command_id, params, active, enabled, .. } => {
            let mut b = button(text(label.clone()).size(tokens.raw.font_size_sm))
                .padding([3, 8])
                .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, *active));
            if *enabled {
                b = b.on_press(StudioEvent::RunCommand { command_id: command_id.clone(), params: params.clone() });
            }
            b.into()
        }
        OptionControlSpec::Toggle { label, command_id, params, checked, enabled, .. } => {
            let mut b = button(text(label.clone()).size(tokens.raw.font_size_sm))
                .padding([3, 8])
                .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, *checked));
            if *enabled {
                b = b.on_press(StudioEvent::RunCommand { command_id: command_id.clone(), params: params.clone() });
            }
            b.into()
        }
        OptionControlSpec::Stepper { label, value_text, dec_command, inc_command, enabled, .. } => {
            let mut dec = button(text("-").size(tokens.raw.font_size_sm))
                .padding([2, 6])
                .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false));
            let mut inc = button(text("+").size(tokens.raw.font_size_sm))
                .padding([2, 6])
                .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false));
            if *enabled {
                dec = dec.on_press(StudioEvent::RunCommand { command_id: dec_command.clone(), params: json!({}) });
                inc = inc.on_press(StudioEvent::RunCommand { command_id: inc_command.clone(), params: json!({}) });
            }
            row![
                text(label.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted),
                dec,
                container(text(value_text.clone()).size(tokens.raw.font_size_sm).color(tokens.text))
                    .padding([2, 6])
                    .style(move |_| tokens.panel_style()),
                inc,
            ]
            .spacing(3)
            .align_y(Alignment::Center)
            .into()
        }
        OptionControlSpec::Slider {
            label, value_text, value, min, max, step, command_id, param_key, enabled, ..
        } => {
            let cmd = command_id.clone();
            let key = param_key.clone();
            let s = slider(*min..=*max, *value, move |next| {
                let payload = if *enabled { json!({ &key: next }) } else { json!({}) };
                StudioEvent::RunCommand { command_id: cmd.clone(), params: payload }
            })
            .step(*step)
            .width(Length::Fixed(68.0));
            row![
                text(label.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted),
                s,
                container(text(value_text.clone()).size(11.0).color(tokens.text))
                    .padding([2, 5])
                    .style(move |_| tokens.panel_style()),
            ]
            .spacing(4)
            .align_y(Alignment::Center)
            .into()
        }
    }
}

/// Renders the left vertical ToolRail (`1` or `2` columns) ported from PhotoCraft's toolbar layout.
pub fn themed_tool_rail<'a>(tokens: ThemeTokens, spec: &'a ToolRailSpec) -> Element<'a, StudioEvent> {
    let m = StudioChromeMetrics::default();
    let width = if spec.two_columns { m.tool_rail_2col_width } else { m.tool_rail_1col_width };

    let toggle_btn = tooltip(
        icon_button_enabled(tokens, IconId::ColumnsToggle, ButtonVariant::Ghost, true, StudioEvent::ToggleRailColumns),
        container(text(spec.toggle_tooltip.clone()).size(tokens.raw.font_size_sm))
            .padding(6)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Right,
    );

    let mut tools_col = column![].spacing(4).align_x(Alignment::Center);
    for (s_idx, section) in spec.sections.iter().enumerate() {
        if s_idx > 0 {
            tools_col = tools_col.push(container(divider(tokens)).padding([2, 4]).width(Length::Fill));
        }
        if spec.two_columns {
            for pair in section.slots.chunks(2) {
                let mut r = row![].spacing(3).align_y(Alignment::Center);
                for slot in pair {
                    r = r.push(tool_slot_button(tokens, slot, m.tool_button_size));
                }
                tools_col = tools_col.push(r);
            }
        } else {
            for slot in &section.slots {
                tools_col = tools_col.push(tool_slot_button(tokens, slot, m.tool_button_size));
            }
        }
    }

    let swatches = build_fg_bg_swatches(tokens, spec);
    let qmask_btn = tooltip(
        icon_button_enabled(
            tokens,
            IconId::QuickMask,
            if spec.quick_mask_active { ButtonVariant::Primary } else { ButtonVariant::Ghost },
            true,
            StudioEvent::ToggleQuickMask,
        ),
        container(text(spec.quick_mask_label.clone()).size(tokens.raw.font_size_sm))
            .padding(6)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Right,
    );
    let screen_btn = tooltip(
        icon_button_enabled(tokens, IconId::ScreenMode, ButtonVariant::Ghost, true, StudioEvent::CycleScreenMode),
        container(text(spec.screen_mode_label.clone()).size(tokens.raw.font_size_sm))
            .padding(6)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Right,
    );

    let footer = if spec.two_columns {
        column![swatches, row![qmask_btn, screen_btn].spacing(4)].spacing(6).align_x(Alignment::Center)
    } else {
        column![swatches, qmask_btn, screen_btn].spacing(4).align_x(Alignment::Center)
    };

    let rail_col = column![
        center(toggle_btn).height(Length::Fixed(22.0)),
        divider(tokens),
        scrollable(container(tools_col).padding([4, 3]).width(Length::Fill)).height(Length::Fill),
        divider(tokens),
        container(footer).padding([6, 4]).width(Length::Fill).align_x(Alignment::Center),
    ]
    .spacing(0)
    .width(Length::Fixed(width))
    .height(Length::Fill);

    let panel =
        container(rail_col).width(Length::Fixed(width)).height(Length::Fill).style(move |_| tokens.toolbar_style());

    row![panel, vertical_divider_full(tokens)].spacing(0).height(Length::Fill).into()
}

fn tool_slot_button<'a>(tokens: ThemeTokens, slot: &'a ToolSlotSpec, size: f32) -> Element<'a, StudioEvent> {
    let fg = if slot.active { tokens.text } else { tokens.text_muted };
    let variant = if slot.active { ButtonVariant::Primary } else { ButtonVariant::Ghost };
    let id = slot.active_item.id.clone();
    let tip = if slot.active_item.shortcut.is_empty() {
        slot.active_item.label.clone()
    } else {
        format!("{} ({})", slot.active_item.label, slot.active_item.shortcut)
    };
    let btn = button(center(vector_icon_widget(slot.active_item.icon, 15.0, fg)))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .padding(0)
        .style(move |_, st| tokens.button_style(st, variant, slot.active))
        .on_press(StudioEvent::SelectTool(id));

    tooltip(
        btn,
        container(text(tip).size(tokens.raw.font_size_sm)).padding(6).style(move |_| tokens.panel_style()),
        tooltip::Position::Right,
    )
    .into()
}

fn build_fg_bg_swatches<'a>(tokens: ThemeTokens, spec: &'a ToolRailSpec) -> Element<'a, StudioEvent> {
    let fg_col = spec.fg_color;
    let bg_col = spec.bg_color;
    let border = tokens.border;
    let fg_btn = button(space())
        .width(Length::Fixed(16.0))
        .height(Length::Fixed(16.0))
        .style(move |_, _| swatch_chip_style(fg_col, border))
        .on_press(StudioEvent::SwapColors);
    let bg_btn = button(space())
        .width(Length::Fixed(16.0))
        .height(Length::Fixed(16.0))
        .style(move |_, _| swatch_chip_style(bg_col, border))
        .on_press(StudioEvent::SwapColors);
    let swap = button(vector_icon_widget(IconId::Swap, 11.0, tokens.text_muted))
        .width(Length::Fixed(16.0))
        .height(Length::Fixed(16.0))
        .padding(0)
        .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
        .on_press(StudioEvent::SwapColors);
    let reset = button(vector_icon_widget(IconId::ResetColors, 11.0, tokens.text_muted))
        .width(Length::Fixed(16.0))
        .height(Length::Fixed(16.0))
        .padding(0)
        .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
        .on_press(StudioEvent::ResetColors);
    column![row![fg_btn, bg_btn].spacing(2), row![swap, reset].spacing(2)].spacing(3).align_x(Alignment::Center).into()
}

/// Renders PhotoCraft-style 2-column Right Sidebar (Collapsed Icon Strip + Active Flyout + Expanded Panel Stack).
pub fn themed_right_sidebar<'a>(tokens: ThemeTokens, spec: &'a RightSidebarSpec) -> Element<'a, StudioEvent> {
    if !spec.visible {
        return space().width(0).height(Length::Fill).into();
    }
    let m = StudioChromeMetrics::default();

    let mut strip_col = column![].spacing(4).align_x(Alignment::Center);
    for icon_tab in &spec.collapsed_icons {
        let is_open = spec.active_flyout_id.as_deref() == Some(icon_tab.id.as_str());
        let tid = icon_tab.id.clone();
        let fg = if is_open { tokens.text } else { tokens.text_muted };
        let b = button(center(vector_icon_widget(icon_tab.icon, 15.0, fg)))
            .width(Length::Fixed(28.0))
            .height(Length::Fixed(28.0))
            .padding(0)
            .style(flat_tab_style(tokens, is_open))
            .on_press(StudioEvent::ToggleSidebarFlyout(tid));
        let tip = tooltip(
            b,
            container(text(icon_tab.label.clone()).size(tokens.raw.font_size_sm))
                .padding(6)
                .style(move |_| tokens.panel_style()),
            tooltip::Position::Left,
        );
        strip_col = strip_col.push(tip);
    }

    let icon_strip = container(strip_col)
        .width(Length::Fixed(m.right_icon_strip_width))
        .height(Length::Fill)
        .padding([6, 4])
        .style(move |_| tokens.toolbar_style());

    let mut groups_col = column![].spacing(0).width(Length::Fixed(m.right_panel_width)).height(Length::Fill);
    let header_bar = row![
        text(spec.workspace_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted),
        space::horizontal(),
        icon_button_enabled(
            tokens,
            IconId::Menu,
            ButtonVariant::Ghost,
            true,
            StudioEvent::ToggleMenu("window".to_string()),
        ),
    ]
    .align_y(Alignment::Center);
    groups_col = groups_col
        .push(container(header_bar).padding([4, 8]).width(Length::Fill).style(move |_| tokens.toolbar_style()))
        .push(divider(tokens));

    for (idx, grp) in spec.expanded_groups.iter().enumerate() {
        if idx > 0 {
            groups_col = groups_col.push(divider(tokens));
        }
        groups_col = groups_col.push(sidebar_group_card(tokens, m, grp, idx + 1 == spec.expanded_groups.len()));
    }

    let main_dock = container(groups_col)
        .width(Length::Fixed(m.right_panel_width))
        .height(Length::Fill)
        .style(move |_| tokens.toolbar_style());

    let mut root_row = row![];
    if let Some(fid) = spec.active_flyout_id.as_deref()
        && let Some(tab) = spec.collapsed_icons.iter().find(|t| t.id == fid)
    {
        let flyout = container(flyout_panel_card(tokens, tab))
            .width(Length::Fixed(m.right_flyout_width))
            .height(Length::Fill)
            .style(move |_| tokens.panel_style());
        root_row = root_row.push(vertical_divider_full(tokens)).push(flyout);
    }

    root_row = root_row
        .push(vertical_divider_full(tokens))
        .push(icon_strip)
        .push(vertical_divider_full(tokens))
        .push(main_dock);

    root_row.height(Length::Fill).into()
}

fn sidebar_group_card<'a>(
    tokens: ThemeTokens,
    m: StudioChromeMetrics,
    grp: &'a SidebarGroupSpec,
    fill_remaining: bool,
) -> Element<'a, StudioEvent> {
    let mut tabs_row = row![].spacing(2).align_y(Alignment::Center);
    for (idx, tab) in grp.tabs.iter().enumerate() {
        let is_active = idx == grp.active_tab;
        let gid = grp.group_id.clone();
        let b = button(text(tab.label.clone()).size(tokens.raw.font_size_sm))
            .padding([4, 8])
            .style(flat_tab_style(tokens, is_active))
            .on_press(StudioEvent::SelectSidebarTab { group_id: gid, tab_index: idx });
        tabs_row = tabs_row.push(b);
    }
    let header = container(tabs_row)
        .width(Length::Fill)
        .height(Length::Fixed(m.right_tab_height))
        .padding([0, 6])
        .align_y(Alignment::Center)
        .style(move |_| tokens.dialog_header_style());

    let body: Element<'a, StudioEvent> = if let Some(active) = grp.tabs.get(grp.active_tab) {
        tab_panel_body(tokens, active, [8, 10])
    } else {
        space().into()
    };

    let mut card = column![header, divider(tokens), body].spacing(0).width(Length::Fill);
    if fill_remaining {
        card = card.height(Length::Fill);
    } else {
        card = card.height(Length::Fixed(228.0));
    }
    card.into()
}

fn flyout_panel_card<'a>(tokens: ThemeTokens, tab: &'a SidebarPanelTab) -> Element<'a, StudioEvent> {
    let head = row![
        vector_icon_widget(tab.icon, 14.0, tokens.accent),
        text(tab.label.clone()).size(tokens.raw.font_size_md).color(tokens.text),
        space::horizontal(),
        icon_button_enabled(tokens, IconId::Close, ButtonVariant::Ghost, true, StudioEvent::CloseSidebarFlyout),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let body = tab_panel_body(tokens, tab, [10, 10]);
    column![
        container(head).padding([6, 10]).width(Length::Fill).style(move |_| tokens.dialog_header_style()),
        divider(tokens),
        body,
    ]
    .spacing(0)
    .height(Length::Fill)
    .into()
}

fn tab_panel_body<'a>(tokens: ThemeTokens, tab: &'a SidebarPanelTab, pad: [u16; 2]) -> Element<'a, StudioEvent> {
    if let Some(layers) = &tab.layers_panel {
        layers_panel_body(tokens, layers)
    } else if let Some(color) = &tab.color_panel {
        color_panel_body(tokens, color)
    } else if let Some(swatches) = &tab.swatches_panel {
        swatches_panel_body(tokens, swatches)
    } else {
        let mut lines = column![].spacing(6);
        for line in &tab.summary_lines {
            lines = lines.push(text(line.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted));
        }
        container(lines).padding(pad).width(Length::Fill).into()
    }
}

fn layers_panel_body<'a>(tokens: ThemeTokens, layers: &'a LayersPanelSpec) -> Element<'a, StudioEvent> {
    let blend_bar = row![
        icon_button_enabled(tokens, IconId::ChevronLeft, ButtonVariant::Ghost, true, StudioEvent::CycleLayerBlend(-1)),
        container(text(layers.active_blend_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text))
            .width(Length::Fill)
            .padding([3, 6])
            .style(move |_| tokens.panel_style()),
        icon_button_enabled(tokens, IconId::ChevronRight, ButtonVariant::Ghost, true, StudioEvent::CycleLayerBlend(1)),
    ]
    .spacing(3)
    .align_y(Alignment::Center);

    let op_bar = row![
        button(text("-").size(tokens.raw.font_size_sm))
            .padding([2, 7])
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, false))
            .on_press(StudioEvent::StepLayerOpacity(-0.1)),
        text(format!("{}%", layers.active_opacity_pct)).size(tokens.raw.font_size_sm).color(tokens.text),
        button(text("+").size(tokens.raw.font_size_sm))
            .padding([2, 7])
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, false))
            .on_press(StudioEvent::StepLayerOpacity(0.1)),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    let header_controls =
        container(row![blend_bar, op_bar].spacing(6).align_y(Alignment::Center)).padding([6, 8]).width(Length::Fill);

    let mut rows_col = column![].spacing(2).padding([4, 6]).width(Length::Fill);
    for layer_row in &layers.rows {
        rows_col = rows_col.push(layer_row_widget(tokens, layer_row));
    }

    let add_btn = button(
        row![
            vector_icon_widget(IconId::Layers, 12.0, tokens.text),
            text(layers.add_label.clone()).size(tokens.raw.font_size_sm)
        ]
        .spacing(5)
        .align_y(Alignment::Center),
    )
    .padding([4, 10])
    .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, false))
    .on_press(StudioEvent::AddLayer);

    let del_btn = match layers.active_layer_id {
        Some(id) if layers.can_delete => {
            icon_button_enabled(tokens, IconId::Trash, ButtonVariant::Danger, true, StudioEvent::DeleteLayer(id))
        }
        _ => icon_button_enabled(tokens, IconId::Trash, ButtonVariant::Ghost, false, StudioEvent::AddLayer),
    };

    let footer = container(row![add_btn, space::horizontal(), del_btn].spacing(6).align_y(Alignment::Center))
        .padding([5, 8])
        .width(Length::Fill)
        .style(move |_| tokens.dialog_header_style());

    column![
        header_controls,
        divider(tokens),
        scrollable(rows_col).width(Length::Fill).height(Length::Fill),
        divider(tokens),
        footer,
    ]
    .spacing(0)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

fn layer_row_widget<'a>(tokens: ThemeTokens, item: &'a LayerRowSpec) -> Element<'a, StudioEvent> {
    let lid = item.id;
    let vis_color = if item.visible { tokens.accent } else { tokens.text_muted };
    let vis_variant = if item.visible { ButtonVariant::Secondary } else { ButtonVariant::Ghost };
    let vis_btn = button(center(vector_icon_widget(IconId::QuickMask, 11.0, vis_color)))
        .width(Length::Fixed(22.0))
        .height(Length::Fixed(22.0))
        .padding(0)
        .style(move |_, st| tokens.button_style(st, vis_variant, item.visible))
        .on_press(StudioEvent::ToggleLayerVisibility(lid));

    let label_col = column![
        text(item.name.clone()).size(tokens.raw.font_size_sm).color(tokens.text),
        text(format!("{} · {} · {}%", item.kind_label, item.blend_label, item.opacity_pct))
            .size(10.0)
            .color(tokens.text_muted),
    ]
    .spacing(1);

    let select_btn = button(container(label_col).width(Length::Fill).padding([3, 6]))
        .width(Length::Fill)
        .padding(0)
        .style(flat_tab_style(tokens, item.active))
        .on_press(StudioEvent::SelectLayer(lid));

    row![vis_btn, select_btn].spacing(4).align_y(Alignment::Center).width(Length::Fill).into()
}

/// Renders the centered Splash / Home landing screen shown at launch before opening a canvas document.
pub fn splash_workspace_screen<'a>(tokens: ThemeTokens, spec: &'a SplashSpec) -> Element<'a, StudioEvent> {
    let hero_header = row![
        container(center(vector_icon_widget(IconId::Brush, 28.0, tokens.accent)))
            .width(Length::Fixed(48.0))
            .height(Length::Fixed(48.0))
            .style(move |_| card_box_style(tokens)),
        column![
            text(spec.app_title.clone()).size(22.0).color(tokens.text),
            text(spec.subtitle.clone()).size(tokens.raw.font_size_md).color(tokens.text_muted),
        ]
        .spacing(4),
    ]
    .spacing(14)
    .align_y(Alignment::Center);

    let new_btn = button(
        row![vector_icon_widget(IconId::NewFile, 14.0, tokens.text), text(spec.new_doc_label.clone()).size(13.0)]
            .spacing(8)
            .align_y(Alignment::Center),
    )
    .padding([8, 16])
    .style(move |_, st| tokens.button_style(st, ButtonVariant::Primary, false))
    .on_press(StudioEvent::NewDocumentRequest);

    let open_btn = button(
        row![vector_icon_widget(IconId::Open, 14.0, tokens.text), text(spec.open_file_label.clone()).size(13.0)]
            .spacing(8)
            .align_y(Alignment::Center),
    )
    .padding([8, 16])
    .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, false))
    .on_press(StudioEvent::OpenFileRequest);

    let mut preset_row = row![].spacing(10);
    for preset in &spec.presets {
        let title = preset.title.clone();
        let w = preset.width;
        let h = preset.height;
        let card_content = column![
            text(preset.title.clone()).size(tokens.raw.font_size_md).color(tokens.text),
            text(preset.dimensions_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted),
        ]
        .spacing(4);
        let btn = button(container(card_content).padding([10, 12]).width(Length::Fixed(164.0)))
            .padding(0)
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, false))
            .on_press(StudioEvent::OpenSplashPreset { width: w, height: h, title });
        preset_row = preset_row.push(btn);
    }

    let mut recent_col = column![].spacing(6);
    if spec.recent.is_empty() {
        recent_col = recent_col
            .push(text(spec.empty_recent_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted));
    } else {
        for rec in &spec.recent {
            let p = rec.path.clone();
            let b = button(
                row![
                    vector_icon_widget(IconId::Open, 12.0, tokens.text_muted),
                    text(rec.file_name.clone()).size(tokens.raw.font_size_sm).color(tokens.text),
                    space::horizontal(),
                    text(rec.path.clone()).size(11.0).color(tokens.text_muted),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([6, 10])
            .style(move |_, st| tokens.menu_item_style(st, true))
            .on_press(StudioEvent::OpenRecentFile(p));
            recent_col = recent_col.push(b);
        }
    }

    let card = container(
        column![
            hero_header,
            row![new_btn, open_btn].spacing(10),
            divider(tokens),
            text(spec.presets_heading.clone()).size(tokens.raw.font_size_md).color(tokens.text),
            preset_row,
            divider(tokens),
            text(spec.recent_heading.clone()).size(tokens.raw.font_size_md).color(tokens.text),
            recent_col,
            divider(tokens),
            text(spec.font_status_label.clone()).size(11.0).color(tokens.text_muted),
        ]
        .spacing(12)
        .padding(24)
        .width(Length::Fixed(740.0)),
    )
    .style(move |_| card_box_style(tokens));

    container(center(card))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(rgba(tokens.raw.canvas_backdrop))),
            ..container::Style::default()
        })
        .into()
}

fn vertical_divider<'a, Message: 'a>(tokens: ThemeTokens, height: f32) -> Element<'a, Message> {
    container(space())
        .width(Length::Fixed(1.0))
        .height(Length::Fixed(height))
        .style(move |_| container::Style {
            background: Some(Background::Color(tokens.border)),
            ..container::Style::default()
        })
        .into()
}

fn vertical_divider_full<'a, Message: 'a>(tokens: ThemeTokens) -> Element<'a, Message> {
    container(space())
        .width(Length::Fixed(1.0))
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(tokens.border)),
            ..container::Style::default()
        })
        .into()
}

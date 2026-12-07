//! Shared domain-agnostic `iced` Studio Chrome widgets (`L5`):
//! Splash/Home landing view, Top MenuBar + Dropdown Popovers, Options Toolbar,
//! Collapsible Left ToolRail (with Swatches & Quick Mask footer), and 2-Column Right Sidebar.

use iced::widget::{
    button, center, column, container, mouse_area, opaque, pin, row, scrollable, slider, space, stack, text, tooltip,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Point, Shadow, Size, Theme};
use photon_cz_engine_ui::{ButtonVariant, IconId, Rgba8};
use photon_cz_ui_kit::{
    BrushesPanelSpec, ButtonSize, DocumentTabBarSpec, DocumentTabSpec, LayerRowSpec, LayersPanelSpec, MenuBarMetrics,
    MenuBarModel, MenuNode, OptionControlSpec, OptionsBarSpec, RightSidebarSpec, SidebarGroupSpec, SidebarPanelTab,
    SplashSpec, StudioChromeMetrics, ToolRailSpec, ToolSlotSpec, truncate_filename_preserving_ext,
    truncate_path_middle,
};
use serde_json::{Value, json};

use crate::color_picker::{color_panel_body, swatches_panel_body};
use crate::kit::{divider, icon_button, icon_button_enabled};
use crate::menu_pin::AnchoredMenuPin;
use crate::pill::vector_icon_widget;
use crate::sidebar_panels::{channels_panel_body, history_panel_body, navigator_panel_body, paths_panel_body};
use crate::theme::ThemeTokens;

/// Generic domain-agnostic interaction events emitted by shared Studio Chrome widgets.
#[derive(Clone, Debug)]
pub enum StudioEvent {
    ToggleMenu(String),
    HoverMenu(String),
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
    NewDocumentRequest,
    NewFromClipboardRequest,
    OpenFileRequest,
    OpenRecentFile(String),
    RemoveRecentFile(String),
    ClearRecentFiles,
    NewDocClose,
    NewDocReset,
    NewDocConfirm,
    NewDocSearchChanged(String),
    NewDocSelectCategory(String),
    NewDocSelectPreset(String),
    NewDocNameChanged(String),
    NewDocWidthTextChanged(String),
    NewDocHeightTextChanged(String),
    NewDocPpiTextChanged(String),
    NewDocUnitChanged(String),
    NewDocSwapOrientation,
    NewDocColorModelChanged(String),
    NewDocBgPresetChanged(String),
    NewDocBgModeChanged(String),
    NewDocToggleEmptyLayer(bool),
    NewDocSavePreset,
    NewDocDeletePreset,
    SelectDocTab(u64),
    CloseDocTab(u64),
    OpenDocTabMenu(u64),
    CloseTabContextMenu,
    ShowHome,
    SelectLayer(u64),
    ToggleLayerVisibility(u64),
    AddLayer,
    DeleteLayer(u64),
    CycleLayerBlend(i8),
    StepLayerOpacity(f32),
    SelectBrushPreset(String),
    AddBrushPreset,
    DeleteBrushPreset(String),
    ResetBrushPresets,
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
    let mut items = row![].spacing(2).align_y(Alignment::Center);

    for top in &model.menus {
        let is_open = open_menu_id == Some(top.id.as_str());
        let hover_id = top.id.clone();
        let press_id = top.id.clone();
        let lbl = text(top.label.clone()).size(m.font_size).wrapping(text::Wrapping::None);
        let btn = button(lbl)
            .padding([m.item_pad_y as u16, m.item_pad_x as u16])
            .style(flat_tab_style(tokens, is_open))
            .on_press(StudioEvent::ToggleMenu(press_id));
        items = items.push(mouse_area(btn).on_enter(StudioEvent::HoverMenu(hover_id)));
    }

    let mut right_tail = row![
        space::horizontal(),
        text(app_title).size(m.font_size).color(tokens.text_muted).wrapping(text::Wrapping::None),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);
    if let Some(ev) = on_close_window {
        right_tail = right_tail.push(space::horizontal().width(8)).push(icon_button_enabled(
            tokens,
            IconId::Close,
            ButtonVariant::Ghost,
            true,
            ev,
        ));
    }
    let tail_el: Element<'a, StudioEvent> = if open_menu_id.is_some() {
        mouse_area(right_tail).on_press(StudioEvent::CloseMenu).on_right_press(StudioEvent::CloseMenu).into()
    } else {
        right_tail.into()
    };
    items = items.push(tail_el);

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

    let preceding_labels: Vec<String> = model.menus[..menu_idx].iter().map(|top| top.label.clone()).collect();
    let anchor_y = m.strip_height + 1.0;

    let mut rows = column![].spacing(1).width(Length::Fixed(m.dropdown_width));
    let mut active_sub: Option<(f32, &Vec<MenuNode>)> = None;
    let mut cur_y = anchor_y + 4.0;

    for node in &menu_spec.items {
        match node {
            MenuNode::Separator => {
                rows = rows.push(container(divider(tokens)).padding([3, 8]).width(Length::Fill));
                cur_y += 8.0;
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
                    true,
                ));
                cur_y += m.row_height + 1.0;
            }
            MenuNode::Submenu { id, label, enabled, children } => {
                if open_submenu_id == Some(id.as_str()) {
                    active_sub = Some((cur_y - 4.0, children));
                }
                rows = rows.push(menu_submenu_row(tokens, m, id, label, *enabled));
                cur_y += m.row_height + 1.0;
            }
        }
    }

    let menu_card: Element<'a, StudioEvent> = opaque(
        container(rows).padding([4, 4]).width(Length::Fixed(m.dropdown_width)).style(move |_| tokens.panel_style()),
    );
    let dismiss_area = mouse_area(container(space()).width(Length::Fill).height(Length::Fill))
        .on_press(StudioEvent::CloseMenu)
        .on_right_press(StudioEvent::CloseMenu);
    // Keep top MenuBar (`y < strip_height`) unobstructed so hovering/clicking switches menus seamlessly.
    let dismiss: Element<'a, StudioEvent> = column![space().height(Length::Fixed(m.strip_height)), dismiss_area]
        .width(Length::Fill)
        .height(Length::Fill)
        .into();

    let anchored_menu: Element<'a, StudioEvent> =
        AnchoredMenuPin::main_menu(menu_card, preceding_labels.clone(), m, anchor_y).into();

    let mut overlay_stack =
        stack![base, dismiss.map(map_event), anchored_menu.map(map_event)].width(Length::Fill).height(Length::Fill);

    if let Some((sub_y_raw, children)) = active_sub {
        let sub_card = build_submenu_card(tokens, m, children);
        let max_sub_y = (window_size.height - 160.0).max(anchor_y);
        let sub_y = sub_y_raw.clamp(anchor_y, max_sub_y);
        let anchored_sub: Element<'a, StudioEvent> =
            AnchoredMenuPin::submenu(sub_card, preceding_labels, m, sub_y).into();
        overlay_stack = overlay_stack.push(anchored_sub.map(map_event));
    }

    overlay_stack.into()
}

fn menu_submenu_row<'a>(
    tokens: ThemeTokens,
    m: MenuBarMetrics,
    id: &str,
    label: &str,
    enabled: bool,
) -> Element<'a, StudioEvent> {
    let fg = if enabled { tokens.text } else { tokens.text_muted };
    let r = row![
        text(label.to_string()).size(m.font_size).color(fg),
        space::horizontal(),
        vector_icon_widget(IconId::ChevronRight, 11.0, fg),
    ]
    .align_y(Alignment::Center);
    let mut b = button(r)
        .width(Length::Fill)
        .height(Length::Fixed(m.row_height))
        .padding([2, 10])
        .style(move |_, st| tokens.menu_item_style(st, enabled));
    if enabled {
        let press_id = id.to_string();
        let hover_id = id.to_string();
        b = b.on_press(StudioEvent::HoverSubmenu(Some(press_id)));
        return mouse_area(b).on_enter(StudioEvent::HoverSubmenu(Some(hover_id))).into();
    }
    b.into()
}

fn build_submenu_card<'a>(tokens: ThemeTokens, m: MenuBarMetrics, children: &[MenuNode]) -> Element<'a, StudioEvent> {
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
                    false,
                ));
            }
            MenuNode::Submenu { label, .. } => {
                sub_col = sub_col
                    .push(container(text(label.clone()).size(m.font_size).color(tokens.text_muted)).padding([4, 10]));
            }
        }
    }
    opaque(
        container(sub_col)
            .padding([4, 4])
            .width(Length::Fixed(m.dropdown_width - 12.0))
            .style(move |_| tokens.panel_style()),
    )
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
    clear_submenu_on_hover: bool,
) -> Element<'a, StudioEvent> {
    let fg = if enabled { tokens.text } else { tokens.text_muted };
    let mark = match checked {
        Some(true) => "●",
        Some(false) => "○",
        None => "",
    };
    let mut r = row![].spacing(6).align_y(Alignment::Center).width(Length::Fill);
    if checked.is_some() {
        r = r.push(text(mark).size(m.font_size - 1.0).color(tokens.accent));
    }
    let label_el = container(text(label.to_string()).size(m.font_size).color(fg).wrapping(text::Wrapping::None))
        .width(Length::Fill)
        .clip(true);
    r = r.push(label_el);
    if !shortcut.is_empty() {
        r = r.push(
            text(shortcut.to_string()).size(m.font_size - 1.0).color(tokens.text_muted).wrapping(text::Wrapping::None),
        );
    }
    let mut b = button(r)
        .width(Length::Fill)
        .height(Length::Fixed(m.row_height))
        .padding([2, 10])
        .style(move |_, st| tokens.menu_item_style(st, enabled));
    if enabled {
        b = b.on_press(StudioEvent::RunCommand { command_id: command_id.to_string(), params });
    }
    if clear_submenu_on_hover { mouse_area(b).on_enter(StudioEvent::HoverSubmenu(None)).into() } else { b.into() }
}

/// Renders the seamless horizontal Document Tab Bar (`[Home icon] | [Doc 1 x] [Doc 2 x] [+]`).
pub fn themed_document_tab_bar<'a>(tokens: ThemeTokens, spec: &'a DocumentTabBarSpec) -> Element<'a, StudioEvent> {
    let m = StudioChromeMetrics::default();
    let home_fg = if spec.home_active { tokens.accent } else { tokens.text_muted };
    let home_btn = with_tip(
        tokens,
        button(center(vector_icon_widget(IconId::Home, 14.0, home_fg)))
            .width(Length::Fixed(36.0))
            .height(Length::Fixed(m.tab_bar_height))
            .padding(0)
            .style(doc_tab_style(tokens, spec.home_active))
            .on_press(StudioEvent::ShowHome),
        &spec.home_tooltip,
    );

    let mut row_items =
        row![home_btn, vertical_divider(tokens, m.tab_bar_height)].spacing(0).align_y(Alignment::Center);

    for tab in &spec.tabs {
        row_items = row_items.push(document_tab_chip(tokens, m, tab)).push(vertical_divider(tokens, m.tab_bar_height));
    }

    let plus_btn = with_tip(
        tokens,
        button(center(vector_icon_widget(IconId::NewFile, 13.0, tokens.text_muted)))
            .width(Length::Fixed(28.0))
            .height(Length::Fixed(m.tab_bar_height))
            .padding(0)
            .style(move |_, st| tokens.menu_item_style(st, true))
            .on_press(StudioEvent::NewDocumentRequest),
        &spec.new_doc_tooltip,
    );

    row_items = row_items.push(plus_btn).push(space::horizontal());

    let strip = container(row_items).width(Length::Fill).height(Length::Fixed(m.tab_bar_height)).style(move |_| {
        container::Style { background: Some(Background::Color(tokens.background)), ..container::Style::default() }
    });
    column![strip, divider(tokens)].spacing(0).into()
}

fn document_tab_chip<'a>(
    tokens: ThemeTokens,
    m: StudioChromeMetrics,
    tab: &'a DocumentTabSpec,
) -> Element<'a, StudioEvent> {
    let id = tab.id;
    let dirty_mark = if tab.dirty { " *" } else { "" };
    let short_title = truncate_filename_preserving_ext(&tab.title, 18);
    let label = format!("{short_title}{dirty_mark}");
    let label_fg = if tab.active { tokens.text } else { tokens.text_muted };

    let title_btn = with_tip(
        tokens,
        button(
            container(
                row![
                    container(text(label).size(tokens.raw.font_size_sm).color(label_fg).wrapping(text::Wrapping::None))
                        .clip(true),
                    text(tab.zoom_label.clone()).size(10.0).color(tokens.text_muted).wrapping(text::Wrapping::None),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .height(Length::Fill)
            .align_y(iced::alignment::Vertical::Center),
        )
        .height(Length::Fixed(m.tab_bar_height))
        .padding([0, 8])
        .style(doc_tab_style(tokens, tab.active))
        .on_press(StudioEvent::SelectDocTab(id)),
        &tab.title,
    );

    let close_fg = if tab.active { tokens.text } else { tokens.text_muted };
    let close_btn = with_tip(
        tokens,
        button(center(vector_icon_widget(IconId::Close, 11.0, close_fg)))
            .width(Length::Fixed(20.0))
            .height(Length::Fixed(20.0))
            .padding(0)
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
            .on_press(StudioEvent::CloseDocTab(id)),
        &tab.close_tooltip,
    );

    let bg = if tab.active { tokens.surface } else { tokens.background };
    let chip = container(
        row![
            container(title_btn).max_width(188.0).height(Length::Fixed(m.tab_bar_height)).clip(true),
            container(close_btn).padding([0, 4]),
        ]
        .spacing(0)
        .align_y(Alignment::Center),
    )
    .height(Length::Fixed(m.tab_bar_height))
    .max_width(220.0)
    .clip(true)
    .style(move |_| container::Style { background: Some(Background::Color(bg)), ..container::Style::default() });
    mouse_area(chip)
        .on_right_press(StudioEvent::OpenDocTabMenu(id))
        .on_middle_press(StudioEvent::CloseDocTab(id))
        .into()
}

/// Renders a right-click context menu over the Document Tab Bar (`Close`, `Close Others`,
/// `Close to the Right`, `Close Saved`, `Close All`).
pub fn tab_context_menu_overlay<'a, Message: 'a>(
    tokens: ThemeTokens,
    base: Element<'a, Message>,
    anchor: Point,
    items: &'a [MenuNode],
    window_size: Size,
    map_event: fn(StudioEvent) -> Message,
) -> Element<'a, Message> {
    if items.is_empty() {
        return base;
    }
    let m = MenuBarMetrics::default();
    let menu_w = 212.0_f32;
    let est_h = items.iter().fold(8.0_f32, |acc, node| match node {
        MenuNode::Separator => acc + 8.0,
        _ => acc + m.row_height + 1.0,
    });
    let pos_x = anchor.x.clamp(4.0, (window_size.width - menu_w - 4.0).max(4.0));
    let pos_y = anchor.y.clamp(4.0, (window_size.height - est_h - 4.0).max(4.0));

    let mut rows = column![].spacing(1).width(Length::Fixed(menu_w));
    for node in items {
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
                    false,
                ));
            }
            MenuNode::Submenu { label, .. } => {
                rows = rows
                    .push(container(text(label.clone()).size(m.font_size).color(tokens.text_muted)).padding([4, 10]));
            }
        }
    }

    let card: Element<'a, StudioEvent> =
        opaque(container(rows).padding([4, 4]).width(Length::Fixed(menu_w)).style(move |_| tokens.panel_style()));
    let dismiss: Element<'a, StudioEvent> = mouse_area(container(space()).width(Length::Fill).height(Length::Fill))
        .on_press(StudioEvent::CloseTabContextMenu)
        .on_right_press(StudioEvent::CloseTabContextMenu)
        .into();

    stack![base, dismiss.map(map_event), Element::from(pin(card).x(pos_x).y(pos_y)).map(map_event)]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn doc_tab_style(tokens: ThemeTokens, active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if active {
            tokens.surface
        } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            rgba(tokens.raw.surface_hover)
        } else {
            Color::TRANSPARENT
        };
        let fg = if active { tokens.text } else { tokens.text_muted };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: fg,
            border: Border::default(),
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Renders the contextual horizontal Studio Options Toolbar (`32px`) below the Document Tab Bar.
pub fn themed_options_bar<'a>(tokens: ThemeTokens, spec: &'a OptionsBarSpec) -> Element<'a, StudioEvent> {
    let m = StudioChromeMetrics::default();
    let mut bar = row![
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
            let mut b =
                button(text(label.clone()).size(tokens.raw.font_size_sm).wrapping(iced::widget::text::Wrapping::None))
                    .padding([3, 8])
                    .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, *active));
            if *enabled {
                b = b.on_press(StudioEvent::RunCommand { command_id: command_id.clone(), params: params.clone() });
            }
            b.into()
        }
        OptionControlSpec::Toggle { label, command_id, params, checked, enabled, .. } => {
            let mut b =
                button(text(label.clone()).size(tokens.raw.font_size_sm).wrapping(iced::widget::text::Wrapping::None))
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
                let mut r = row![].spacing(4).align_y(Alignment::Center);
                for idx in 0..2 {
                    if let Some(slot) = pair.get(idx) {
                        r = r.push(tool_slot_button(tokens, slot, m.tool_button_size));
                    } else {
                        r = r.push(space().width(Length::Fixed(m.tool_button_size)));
                    }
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
        button(center(vector_icon_widget(
            IconId::QuickMask,
            14.0,
            if spec.quick_mask_active {
                tokens.button_style(button::Status::Active, ButtonVariant::Primary, true).text_color
            } else {
                tokens.text_muted
            },
        )))
        .width(Length::Fixed(m.tool_button_size))
        .height(Length::Fixed(m.tool_button_size))
        .padding(0)
        .style(move |_, st| {
            let v = if spec.quick_mask_active { ButtonVariant::Primary } else { ButtonVariant::Ghost };
            tokens.button_style(st, v, spec.quick_mask_active)
        })
        .on_press(StudioEvent::ToggleQuickMask),
        container(text(spec.quick_mask_label.clone()).size(tokens.raw.font_size_sm))
            .padding(m.tooltip_padding)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Right,
    );
    let screen_btn = tooltip(
        button(center(vector_icon_widget(IconId::ScreenMode, 14.0, tokens.text_muted)))
            .width(Length::Fixed(m.tool_button_size))
            .height(Length::Fixed(m.tool_button_size))
            .padding(0)
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
            .on_press(StudioEvent::CycleScreenMode),
        container(text(spec.screen_mode_label.clone()).size(tokens.raw.font_size_sm))
            .padding(m.tooltip_padding)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Right,
    );

    let footer = if spec.two_columns {
        column![swatches, row![qmask_btn, screen_btn].spacing(4)].spacing(6).align_x(Alignment::Center)
    } else {
        column![swatches, qmask_btn, screen_btn].spacing(4).align_x(Alignment::Center)
    };

    let rail_col = column![
        center(toggle_btn).height(Length::Fixed(26.0)),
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
    let variant = if slot.active { ButtonVariant::Primary } else { ButtonVariant::Ghost };
    let fg = if slot.active {
        tokens.button_style(button::Status::Active, variant, true).text_color
    } else {
        tokens.text_muted
    };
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
    let m = StudioChromeMetrics::default();
    let fg_col = spec.fg_color;
    let bg_col = spec.bg_color;
    let border = tokens.border;
    let bg_btn = button(space())
        .width(Length::Fixed(16.0))
        .height(Length::Fixed(16.0))
        .style(move |_, _| swatch_chip_style(bg_col, border))
        .on_press(StudioEvent::SwapColors);
    let fg_btn = button(space())
        .width(Length::Fixed(16.0))
        .height(Length::Fixed(16.0))
        .style(move |_, _| swatch_chip_style(fg_col, border))
        .on_press(StudioEvent::SwapColors);
    let stacked = stack![pin(bg_btn).x(10.0).y(9.0), pin(fg_btn).x(2.0).y(1.0)]
        .width(Length::Fixed(28.0))
        .height(Length::Fixed(26.0));
    let well = tooltip(
        stacked,
        container(text("Foreground / Background (X)").size(tokens.raw.font_size_sm))
            .padding(m.tooltip_padding)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Right,
    );
    let swap = tooltip(
        button(center(vector_icon_widget(IconId::Swap, 12.0, tokens.text_muted)))
            .width(Length::Fixed(14.0))
            .height(Length::Fixed(14.0))
            .padding(0)
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
            .on_press(StudioEvent::SwapColors),
        container(text("Swap Colors (X)").size(tokens.raw.font_size_sm))
            .padding(m.tooltip_padding)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Right,
    );
    let reset = tooltip(
        button(center(vector_icon_widget(IconId::ResetColors, 12.0, tokens.text_muted)))
            .width(Length::Fixed(14.0))
            .height(Length::Fixed(14.0))
            .padding(0)
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
            .on_press(StudioEvent::ResetColors),
        container(text("Reset Default Colors (D)").size(tokens.raw.font_size_sm))
            .padding(m.tooltip_padding)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Right,
    );
    column![well, row![swap, reset].spacing(2)].spacing(3).align_x(Alignment::Center).into()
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
        card = card.height(Length::Fixed(240.0));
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
    } else if let Some(brushes) = &tab.brushes_panel {
        brushes_panel_body(tokens, brushes)
    } else if let Some(history) = &tab.history_panel {
        history_panel_body(tokens, history)
    } else if let Some(channels) = &tab.channels_panel {
        channels_panel_body(tokens, channels)
    } else if let Some(paths) = &tab.paths_panel {
        paths_panel_body(tokens, paths)
    } else if let Some(navigator) = &tab.navigator_panel {
        navigator_panel_body(tokens, navigator)
    } else if !tab.controls.is_empty() {
        properties_controls_body(tokens, tab, pad)
    } else {
        let mut lines = column![].spacing(6);
        if !tab.histogram_bars.is_empty() {
            lines = lines.push(histogram_chart_box(tokens, &tab.histogram_bars));
        }
        for line in &tab.summary_lines {
            lines = lines.push(text(line.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted));
        }
        container(lines).padding(pad).width(Length::Fill).into()
    }
}

fn properties_controls_body<'a>(
    tokens: ThemeTokens,
    tab: &'a SidebarPanelTab,
    pad: [u16; 2],
) -> Element<'a, StudioEvent> {
    let mut col = column![].spacing(6).width(Length::Fill);
    for line in &tab.summary_lines {
        col = col.push(text(line.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted));
    }
    for ctrl in &tab.controls {
        match ctrl {
            OptionControlSpec::Label { text: label } => {
                col = col.push(text(label.clone()).size(tokens.raw.font_size_sm).color(tokens.text));
            }
            OptionControlSpec::Divider => {
                col = col.push(divider(tokens));
            }
            OptionControlSpec::Slider {
                label,
                value_text,
                value,
                min,
                max,
                step,
                command_id,
                param_key,
                enabled,
                ..
            } => {
                let header = row![
                    text(label.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted).width(Length::Fill),
                    text(value_text.clone()).size(tokens.raw.font_size_sm).color(tokens.text),
                ]
                .spacing(4)
                .align_y(Alignment::Center);
                let cmd = command_id.clone();
                let key = param_key.clone();
                let en = *enabled;
                let sl = slider(*min..=*max, *value, move |next| {
                    if en {
                        let mut map = serde_json::Map::new();
                        map.insert(key.clone(), serde_json::json!(next));
                        StudioEvent::RunCommand { command_id: cmd.clone(), params: serde_json::Value::Object(map) }
                    } else {
                        StudioEvent::CloseMenu
                    }
                })
                .step(*step)
                .width(Length::Fill);
                col = col.push(column![header, sl].spacing(2).width(Length::Fill));
            }
            OptionControlSpec::Toggle { label, command_id, params, checked, enabled, .. } => {
                let variant = if *checked { ButtonVariant::Primary } else { ButtonVariant::Secondary };
                let mut btn = button(
                    text(label.clone())
                        .size(tokens.raw.font_size_sm)
                        .color(if *enabled { tokens.text } else { tokens.text_muted })
                        .wrapping(text::Wrapping::None),
                )
                .padding([4, 8])
                .width(Length::Fill)
                .style(move |_, st| tokens.button_style(st, variant, *checked));
                if *enabled {
                    btn = btn
                        .on_press(StudioEvent::RunCommand { command_id: command_id.clone(), params: params.clone() });
                }
                col = col.push(btn);
            }
            OptionControlSpec::Action { label, command_id, params, active, enabled, .. } => {
                let variant = if *active { ButtonVariant::Primary } else { ButtonVariant::Secondary };
                let mut btn = button(
                    text(label.clone())
                        .size(tokens.raw.font_size_sm)
                        .color(if *enabled { tokens.text } else { tokens.text_muted })
                        .wrapping(text::Wrapping::None),
                )
                .padding([4, 8])
                .width(Length::Fill)
                .style(move |_, st| tokens.button_style(st, variant, *active));
                if *enabled {
                    btn = btn
                        .on_press(StudioEvent::RunCommand { command_id: command_id.clone(), params: params.clone() });
                }
                col = col.push(btn);
            }
            OptionControlSpec::Stepper { label, value_text, dec_command, inc_command, enabled, .. } => {
                let en = *enabled;
                let cmd_dec = dec_command.clone();
                let cmd_inc = inc_command.clone();
                let step_row = row![
                    text(label.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted).width(Length::Fill),
                    button(text("-").size(tokens.raw.font_size_sm))
                        .padding([2, 6])
                        .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, false))
                        .on_press_maybe(
                            en.then(|| StudioEvent::RunCommand { command_id: cmd_dec, params: serde_json::json!({}) })
                        ),
                    text(value_text.clone()).size(tokens.raw.font_size_sm).color(tokens.text),
                    button(text("+").size(tokens.raw.font_size_sm))
                        .padding([2, 6])
                        .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, false))
                        .on_press_maybe(
                            en.then(|| StudioEvent::RunCommand { command_id: cmd_inc, params: serde_json::json!({}) })
                        ),
                ]
                .spacing(4)
                .align_y(Alignment::Center);
                col = col.push(step_row);
            }
        }
    }
    scrollable(container(col).padding(pad).width(Length::Fill)).width(Length::Fill).height(Length::Fill).into()
}

fn brushes_panel_body<'a>(tokens: ThemeTokens, brushes: &'a BrushesPanelSpec) -> Element<'a, StudioEvent> {
    let header = row![
        text(brushes.active_summary.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted).width(Length::Fill),
        with_tip(
            tokens,
            icon_button_enabled(
                tokens,
                IconId::RotateReset,
                ButtonVariant::Ghost,
                true,
                StudioEvent::ResetBrushPresets
            ),
            &brushes.reset_tooltip,
        ),
        with_tip(
            tokens,
            icon_button_enabled(tokens, IconId::NewFile, ButtonVariant::Primary, true, StudioEvent::AddBrushPreset),
            &brushes.add_tooltip,
        ),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    let mut list = column![].spacing(4).width(Length::Fill);
    for p in &brushes.presets {
        let dot_px = (p.size.sqrt() * 2.0).clamp(6.0, 16.0);
        let dot_alpha = (0.35 + 0.65 * (p.hardness / 100.0)).clamp(0.35, 1.0);
        let dot_color = if p.selected {
            Color::from_rgba(tokens.accent.r, tokens.accent.g, tokens.accent.b, dot_alpha)
        } else {
            Color::from_rgba(tokens.text.r, tokens.text.g, tokens.text.b, dot_alpha)
        };
        let tip_dot = container(space()).width(Length::Fixed(dot_px)).height(Length::Fixed(dot_px)).style(move |_| {
            container::Style {
                background: Some(Background::Color(dot_color)),
                border: Border { color: Color::TRANSPARENT, width: 0.0, radius: (dot_px * 0.5).into() },
                ..container::Style::default()
            }
        });
        let preview_box = container(center(tip_dot)).width(Length::Fixed(20.0)).height(Length::Fixed(20.0));
        let sel = p.selected;
        let id = p.id.clone();
        let row_btn = button(
            row![
                preview_box,
                text(p.name.clone())
                    .size(tokens.raw.font_size_sm)
                    .color(tokens.text)
                    .wrapping(text::Wrapping::None)
                    .width(Length::Fill),
                text(format!("{:.0}px", p.size))
                    .size(tokens.raw.font_size_sm)
                    .color(tokens.text_muted)
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([4, 6])
        .style(flat_tab_style(tokens, sel))
        .on_press(StudioEvent::SelectBrushPreset(id));
        let tip_txt = format!(
            "{} — {:.0}px · Hard {:.0}% · Op {:.0}% · Flow {:.0}% · Space {:.0}%",
            p.name,
            p.size,
            p.hardness,
            p.opacity,
            p.flow,
            p.spacing * 100.0
        );
        let row_with_tip = with_tip(tokens, row_btn, &tip_txt);

        if p.builtin {
            list = list.push(row_with_tip);
        } else {
            let del_id = p.id.clone();
            let del_btn = with_tip(
                tokens,
                icon_button_enabled(
                    tokens,
                    IconId::Close,
                    ButtonVariant::Ghost,
                    true,
                    StudioEvent::DeleteBrushPreset(del_id),
                ),
                &brushes.delete_tooltip,
            );
            list = list.push(row![row_with_tip, del_btn].spacing(2).align_y(Alignment::Center));
        }
    }

    let body = column![header, divider(tokens), scrollable(list).height(Length::Fill)]
        .spacing(6)
        .padding(tokens.raw.panel_padding())
        .width(Length::Fill)
        .height(Length::Fill);
    body.into()
}

fn histogram_chart_box<'a>(tokens: ThemeTokens, bars: &[f32]) -> Element<'a, StudioEvent> {
    let max_h = 72.0_f32;
    let mut bar_row = row![].spacing(1).align_y(Alignment::End).height(Length::Fixed(max_h)).width(Length::Fill);
    for &frac in bars {
        let bh = (frac.clamp(0.0, 1.0) * max_h).max(1.0);
        bar_row =
            bar_row.push(container(space()).width(Length::FillPortion(1)).height(Length::Fixed(bh)).style(move |_| {
                container::Style { background: Some(Background::Color(tokens.accent)), ..container::Style::default() }
            }));
    }
    container(bar_row)
        .padding([6, 6])
        .width(Length::Fill)
        .height(Length::Fixed(84.0))
        .style(move |_| tokens.panel_style())
        .into()
}

fn layers_panel_body<'a>(tokens: ThemeTokens, layers: &'a LayersPanelSpec) -> Element<'a, StudioEvent> {
    let blend_bar = row![
        with_tip(
            tokens,
            icon_button_enabled(
                tokens,
                IconId::ChevronLeft,
                ButtonVariant::Ghost,
                true,
                StudioEvent::CycleLayerBlend(-1)
            ),
            &layers.blend_prev_tooltip,
        ),
        container(text(layers.active_blend_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text))
            .width(Length::Fill)
            .padding(tokens.raw.input_padding())
            .style(move |_| tokens.panel_style()),
        with_tip(
            tokens,
            icon_button_enabled(
                tokens,
                IconId::ChevronRight,
                ButtonVariant::Ghost,
                true,
                StudioEvent::CycleLayerBlend(1)
            ),
            &layers.blend_next_tooltip,
        ),
    ]
    .spacing(3)
    .align_y(Alignment::Center);

    let pad_compact = ButtonSize::Compact.padding();
    let op_bar = row![
        with_tip(
            tokens,
            button(text("-").size(tokens.raw.font_size_sm))
                .padding([pad_compact[1] as u16, pad_compact[0] as u16])
                .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, false))
                .on_press(StudioEvent::StepLayerOpacity(-0.1)),
            &layers.opacity_dec_tooltip,
        ),
        text(format!("{}%", layers.active_opacity_pct)).size(tokens.raw.font_size_sm).color(tokens.text),
        with_tip(
            tokens,
            button(text("+").size(tokens.raw.font_size_sm))
                .padding([pad_compact[1] as u16, pad_compact[0] as u16])
                .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, false))
                .on_press(StudioEvent::StepLayerOpacity(0.1)),
            &layers.opacity_inc_tooltip,
        ),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    let header_controls = container(
        column![row![blend_bar, op_bar].spacing(6).align_y(Alignment::Center), layers_action_strip(tokens, layers),]
            .spacing(4)
            .width(Length::Fill),
    )
    .padding(tokens.raw.panel_padding())
    .width(Length::Fill);

    let mut rows_col = column![].spacing(2).padding([4, 6]).width(Length::Fill);
    for layer_row in &layers.rows {
        rows_col = rows_col.push(layer_row_widget(tokens, layers, layer_row));
    }

    let has_active = layers.active_layer_id.is_some();
    let add_btn = with_tip(
        tokens,
        icon_button_enabled(tokens, IconId::NewFile, ButtonVariant::Secondary, true, StudioEvent::AddLayer),
        &layers.add_label,
    );
    let mask_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::QuickMask,
            if layers.active_has_mask { ButtonVariant::Primary } else { ButtonVariant::Secondary },
            has_active,
            StudioEvent::RunCommand {
                command_id: "painter.mask.add".to_string(),
                params: serde_json::json!({ "mode": "reveal_all" }),
            },
        ),
        &layers.add_mask_tooltip,
    );
    let clip_btn = with_tip(
        tokens,
        button(center(
            text("↳")
                .size(12.0)
                .color(if has_active { tokens.text } else { tokens.text_muted })
                .wrapping(text::Wrapping::None),
        ))
        .width(Length::Fixed(26.0))
        .height(Length::Fixed(24.0))
        .padding(0)
        .style(move |_, st| {
            let v = if layers.active_clipped { ButtonVariant::Primary } else { ButtonVariant::Secondary };
            tokens.button_style(st, v, layers.active_clipped)
        })
        .on_press_maybe(has_active.then(|| StudioEvent::RunCommand {
            command_id: "painter.layer.toggleClippingMask".to_string(),
            params: serde_json::json!({}),
        })),
        &layers.toggle_clip_tooltip,
    );
    let adj_btn = with_tip(
        tokens,
        icon_button_enabled(
            tokens,
            IconId::Properties,
            ButtonVariant::Secondary,
            has_active,
            StudioEvent::RunCommand {
                command_id: "painter.layer.addAdjustment".to_string(),
                params: serde_json::json!({ "kind": "brightness_contrast" }),
            },
        ),
        &layers.add_adjustment_tooltip,
    );
    let fx_btn = with_tip(
        tokens,
        button(center(
            text("fx")
                .size(11.0)
                .color(if has_active { tokens.text } else { tokens.text_muted })
                .wrapping(text::Wrapping::None),
        ))
        .width(Length::Fixed(26.0))
        .height(Length::Fixed(24.0))
        .padding(0)
        .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, false))
        .on_press_maybe(has_active.then(|| StudioEvent::RunCommand {
            command_id: "painter.effectsDialog.open".to_string(),
            params: serde_json::json!({}),
        })),
        &layers.effects_tooltip,
    );

    let del_raw = match layers.active_layer_id {
        Some(id) if layers.can_delete => {
            icon_button_enabled(tokens, IconId::Trash, ButtonVariant::Danger, true, StudioEvent::DeleteLayer(id))
        }
        _ => icon_button_enabled(tokens, IconId::Trash, ButtonVariant::Ghost, false, StudioEvent::AddLayer),
    };
    let del_btn = with_tip(tokens, del_raw, &layers.delete_label);

    let footer = container(
        row![add_btn, mask_btn, clip_btn, adj_btn, fx_btn, space::horizontal(), del_btn]
            .spacing(4)
            .align_y(Alignment::Center),
    )
    .padding(tokens.raw.panel_padding())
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

fn layer_row_widget<'a>(
    tokens: ThemeTokens,
    layers: &'a LayersPanelSpec,
    item: &'a LayerRowSpec,
) -> Element<'a, StudioEvent> {
    let lid = item.id;
    let vis_color = if item.visible { tokens.accent } else { tokens.text_muted };
    let vis_variant = if item.visible { ButtonVariant::Secondary } else { ButtonVariant::Ghost };
    let vis_btn = with_tip(
        tokens,
        button(center(vector_icon_widget(IconId::QuickMask, 11.0, vis_color)))
            .width(Length::Fixed(22.0))
            .height(Length::Fixed(22.0))
            .padding(0)
            .style(move |_, st| tokens.button_style(st, vis_variant, item.visible))
            .on_press(StudioEvent::ToggleLayerVisibility(lid)),
        &layers.visibility_tooltip,
    );

    let content_focused = item.active && !item.editing_mask;
    let label_col = column![
        text(item.name.clone()).size(tokens.raw.font_size_sm).color(tokens.text).wrapping(text::Wrapping::None),
        text(format!("{} · {}%", item.blend_label, item.opacity_pct))
            .size(10.0)
            .color(tokens.text_muted)
            .wrapping(text::Wrapping::None),
    ]
    .spacing(1);

    let select_btn = button(container(label_col).width(Length::Fill).padding(tokens.raw.row_padding()))
        .width(Length::Fill)
        .padding(0)
        .style(flat_tab_style(tokens, content_focused))
        .on_press(StudioEvent::RunCommand {
            command_id: "painter.layer.select".to_string(),
            params: serde_json::json!({ "id": lid, "target": "content" }),
        });

    let mut row_items = row![vis_btn].spacing(4).align_y(Alignment::Center).width(Length::Fill);
    if item.depth > 0 {
        row_items = row_items.push(space::horizontal().width(Length::Fixed(f32::from(item.depth) * 10.0)));
    }
    if item.clip_to_below {
        row_items = row_items.push(text("↳").size(12.0).color(tokens.accent).wrapping(text::Wrapping::None));
    }
    if item.is_group {
        row_items = row_items.push(vector_icon_widget(IconId::Layers, 11.0, tokens.accent));
    }
    row_items = row_items.push(select_btn);
    if item.lock_alpha {
        let la_btn = with_tip(
            tokens,
            layer_mini_badge(
                tokens,
                "α",
                true,
                true,
                StudioEvent::RunCommand {
                    command_id: "painter.layer.toggleLockAlpha".to_string(),
                    params: serde_json::json!({ "id": lid }),
                },
            ),
            &layers.lock_alpha_tooltip,
        );
        row_items = row_items.push(la_btn);
    }
    if item.locked {
        let lk_btn = with_tip(
            tokens,
            layer_mini_badge(
                tokens,
                "L",
                true,
                true,
                StudioEvent::RunCommand {
                    command_id: "painter.layer.toggleLock".to_string(),
                    params: serde_json::json!({ "id": lid }),
                },
            ),
            &layers.lock_tooltip,
        );
        row_items = row_items.push(lk_btn);
    }
    if item.has_mask {
        let mask_focused = item.active && item.editing_mask;
        let mask_col = if item.mask_enabled { tokens.text } else { tokens.text_muted };
        let mask_btn = button(center(
            text(if item.mask_enabled { "M" } else { "M×" }).size(10.0).color(mask_col).wrapping(text::Wrapping::None),
        ))
        .width(Length::Fixed(22.0))
        .height(Length::Fixed(22.0))
        .padding(0)
        .style(move |_, st| {
            let v = if mask_focused { ButtonVariant::Primary } else { ButtonVariant::Secondary };
            tokens.button_style(st, v, mask_focused)
        })
        .on_press(StudioEvent::RunCommand {
            command_id: "painter.mask.setTarget".to_string(),
            params: serde_json::json!({ "id": lid, "target": "mask" }),
        });
        row_items = row_items.push(mask_btn);
    }
    if item.has_effects {
        let fx_badge = button(center(text("fx").size(10.0).color(tokens.accent).wrapping(text::Wrapping::None)))
            .width(Length::Fixed(20.0))
            .height(Length::Fixed(22.0))
            .padding(0)
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
            .on_press(StudioEvent::RunCommand {
                command_id: "painter.effectsDialog.open".to_string(),
                params: serde_json::json!({ "id": lid }),
            });
        row_items = row_items.push(fx_badge);
    }
    row_items.into()
}

fn layers_action_strip<'a>(tokens: ThemeTokens, layers: &'a LayersPanelSpec) -> Element<'a, StudioEvent> {
    let has_active = layers.active_layer_id.is_some();
    let lock_alpha_btn = with_tip(
        tokens,
        layer_mini_badge(
            tokens,
            "α",
            layers.active_lock_alpha,
            has_active,
            StudioEvent::RunCommand {
                command_id: "painter.layer.toggleLockAlpha".to_string(),
                params: serde_json::json!({}),
            },
        ),
        &layers.lock_alpha_tooltip,
    );
    let lock_btn = with_tip(
        tokens,
        layer_mini_badge(
            tokens,
            "L",
            layers.active_locked,
            has_active,
            StudioEvent::RunCommand {
                command_id: "painter.layer.toggleLock".to_string(),
                params: serde_json::json!({}),
            },
        ),
        &layers.lock_tooltip,
    );
    let up_btn = with_tip(
        tokens,
        layer_mini_badge(
            tokens,
            "↑",
            false,
            has_active,
            StudioEvent::RunCommand {
                command_id: "painter.layer.reorder".to_string(),
                params: serde_json::json!({ "direction": "up" }),
            },
        ),
        &layers.move_up_tooltip,
    );
    let down_btn = with_tip(
        tokens,
        layer_mini_badge(
            tokens,
            "↓",
            false,
            has_active,
            StudioEvent::RunCommand {
                command_id: "painter.layer.reorder".to_string(),
                params: serde_json::json!({ "direction": "down" }),
            },
        ),
        &layers.move_down_tooltip,
    );
    let grp_btn = with_tip(
        tokens,
        layer_mini_badge(
            tokens,
            "G+",
            false,
            has_active,
            StudioEvent::RunCommand { command_id: "painter.layer.group".to_string(), params: serde_json::json!({}) },
        ),
        &layers.group_tooltip,
    );
    let ungrp_btn = with_tip(
        tokens,
        layer_mini_badge(
            tokens,
            "G-",
            false,
            has_active && layers.active_can_ungroup,
            StudioEvent::RunCommand { command_id: "painter.layer.ungroup".to_string(), params: serde_json::json!({}) },
        ),
        &layers.ungroup_tooltip,
    );

    row![lock_alpha_btn, lock_btn, space::horizontal(), up_btn, down_btn, grp_btn, ungrp_btn]
        .spacing(4)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}

fn layer_mini_badge<'a>(
    tokens: ThemeTokens,
    label: &'static str,
    active: bool,
    enabled: bool,
    event: StudioEvent,
) -> Element<'a, StudioEvent> {
    let fg = if !enabled {
        tokens.text_muted
    } else if active {
        tokens.accent
    } else {
        tokens.text
    };
    button(center(text(label).size(10.0).color(fg).wrapping(text::Wrapping::None)))
        .width(Length::Fixed(24.0))
        .height(Length::Fixed(22.0))
        .padding(0)
        .style(move |_, st| {
            let v = if active { ButtonVariant::Primary } else { ButtonVariant::Secondary };
            tokens.button_style(st, v, active)
        })
        .on_press_maybe(enabled.then_some(event))
        .into()
}

fn with_tip<'a>(
    tokens: ThemeTokens,
    inner: impl Into<Element<'a, StudioEvent>>,
    tip: &str,
) -> Element<'a, StudioEvent> {
    if tip.trim().is_empty() {
        return inner.into();
    }
    let m = StudioChromeMetrics::default();
    tooltip(
        inner,
        container(text(tip.to_string()).size(tokens.raw.font_size_sm).color(tokens.text))
            .padding(m.tooltip_padding)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Top,
    )
    .into()
}

struct HomeCta<'a> {
    icon: IconId,
    label: &'a str,
    tip: &'a str,
    primary: bool,
    event: StudioEvent,
}

/// Renders the centered Home / Blank Page landing screen (`photon-painter` layout, zero inline descriptions).
pub fn splash_workspace_screen<'a>(tokens: ThemeTokens, spec: &'a SplashSpec) -> Element<'a, StudioEvent> {
    let m = StudioChromeMetrics::default();
    let logo = container(center(vector_icon_widget(IconId::Brush, 24.0, tokens.accent)))
        .width(Length::Fixed(m.home_logo_size))
        .height(Length::Fixed(m.home_logo_size))
        .style(move |_| container::Style {
            background: Some(Background::Color(tokens.surface_alt)),
            border: Border { color: tokens.accent, width: 1.0, radius: tokens.raw.radius_sm.into() },
            ..container::Style::default()
        });

    let mut title_row =
        row![text(spec.app_title.clone()).size(22.0).color(tokens.text)].spacing(8).align_y(Alignment::End);
    if !spec.version_label.is_empty() {
        title_row = title_row.push(text(spec.version_label.clone()).size(11.0).color(tokens.text_muted));
    }

    let hero_header = with_tip(tokens, row![logo, title_row].spacing(12).align_y(Alignment::Center), &spec.app_tooltip);

    let action_row = row![
        home_cta_btn(
            tokens,
            m,
            HomeCta {
                icon: IconId::NewFile,
                label: &spec.new_doc_label,
                tip: &spec.new_doc_tooltip,
                primary: true,
                event: StudioEvent::NewDocumentRequest,
            },
        ),
        home_cta_btn(
            tokens,
            m,
            HomeCta {
                icon: IconId::Layers,
                label: &spec.from_clipboard_label,
                tip: &spec.from_clipboard_tooltip,
                primary: false,
                event: StudioEvent::NewFromClipboardRequest,
            },
        ),
        home_cta_btn(
            tokens,
            m,
            HomeCta {
                icon: IconId::Open,
                label: &spec.open_file_label,
                tip: &spec.open_file_tooltip,
                primary: false,
                event: StudioEvent::OpenFileRequest,
            },
        ),
    ]
    .spacing(tokens.raw.button_spacing)
    .align_y(Alignment::Center);

    let mut recent_hdr =
        row![text(spec.recent_heading.clone()).size(tokens.raw.font_size_md).color(tokens.text), space::horizontal()]
            .align_y(Alignment::Center)
            .width(Length::Fill);
    if !spec.recent.is_empty() {
        let clear_btn = with_tip(
            tokens,
            icon_button(tokens, IconId::Trash, ButtonVariant::Ghost, StudioEvent::ClearRecentFiles),
            &spec.clear_recent_label,
        );
        recent_hdr = recent_hdr.push(clear_btn);
    }

    let recent_box: Element<'a, StudioEvent> = if spec.recent.is_empty() {
        container(center(text(spec.empty_recent_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted)))
            .width(Length::Fill)
            .height(Length::Fixed(m.home_recent_empty_height))
            .padding(tokens.raw.panel_padding())
            .style(move |_| home_recent_box_style(tokens))
            .into()
    } else {
        let mut rows_col = column![].spacing(4).width(Length::Fill);
        for rec in &spec.recent {
            rows_col = rows_col.push(home_recent_row(tokens, m, spec, rec));
        }
        let body: Element<'a, StudioEvent> = if spec.recent.len() > 6 {
            scrollable(rows_col).width(Length::Fill).height(Length::Fixed(216.0)).into()
        } else {
            rows_col.into()
        };
        container(body)
            .width(Length::Fill)
            .padding(tokens.raw.panel_padding())
            .style(move |_| home_recent_box_style(tokens))
            .into()
    };

    let home_block = column![
        hero_header,
        container(action_row).padding(iced::Padding {
            top: tokens.raw.section_gap(),
            right: 0.0,
            bottom: tokens.raw.section_gap(),
            left: 0.0,
        }),
        recent_hdr,
        recent_box,
    ]
    .spacing(tokens.raw.label_gap())
    .width(Length::Fill)
    .max_width(m.home_max_width);

    container(center(
        container(home_block).padding(m.home_padding).width(Length::Fill).max_width(m.home_max_width + 48.0),
    ))
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(rgba(tokens.raw.canvas_backdrop))),
        ..container::Style::default()
    })
    .into()
}

fn home_cta_btn<'a>(tokens: ThemeTokens, m: StudioChromeMetrics, spec: HomeCta<'a>) -> Element<'a, StudioEvent> {
    let variant = if spec.primary { ButtonVariant::Primary } else { ButtonVariant::Secondary };
    let fg = tokens.button_style(button::Status::Active, variant, false).text_color;
    let pad = ButtonSize::Standard.padding();
    let btn = button(
        row![
            vector_icon_widget(spec.icon, 14.0, fg),
            text(spec.label.to_string()).size(tokens.raw.font_size_md).color(fg)
        ]
        .spacing(tokens.raw.label_gap())
        .align_y(Alignment::Center),
    )
    .height(Length::Fixed(m.home_cta_height))
    .padding([pad[1] as u16, pad[0] as u16])
    .style(move |_, st| tokens.button_style(st, variant, false))
    .on_press(spec.event);
    with_tip(tokens, btn, spec.tip)
}

fn home_recent_row<'a>(
    tokens: ThemeTokens,
    m: StudioChromeMetrics,
    spec: &'a SplashSpec,
    rec: &'a photon_cz_ui_kit::RecentFileItem,
) -> Element<'a, StudioEvent> {
    let icon = if rec.exists { IconId::Open } else { IconId::Close };
    let icon_color = if rec.exists { tokens.text_muted } else { tokens.danger };
    let name_color = if rec.exists { tokens.text } else { tokens.text_muted };

    let short_name = truncate_filename_preserving_ext(&rec.file_name, 26);
    let short_path = truncate_path_middle(&rec.path, 40);
    let mut main_row = row![
        vector_icon_widget(icon, 13.0, icon_color),
        text(short_name).size(tokens.raw.font_size_sm).color(name_color).wrapping(text::Wrapping::None),
    ]
    .spacing(tokens.raw.label_gap())
    .align_y(Alignment::Center)
    .width(Length::Fill);

    if !rec.exists {
        main_row = main_row.push(
            text(format!("({})", spec.missing_label)).size(11.0).color(tokens.danger).wrapping(text::Wrapping::None),
        );
    }
    main_row = main_row.push(space::horizontal());
    main_row = main_row.push(
        container(text(short_path).size(11.0).color(tokens.text_muted).wrapping(text::Wrapping::None)).clip(true),
    );

    let path_open = rec.path.clone();
    let main_btn = with_tip(
        tokens,
        button(main_row)
            .width(Length::Fill)
            .height(Length::Fixed(m.home_recent_row_height))
            .padding(tokens.raw.row_padding())
            .style(move |_, st| tokens.menu_item_style(st, true))
            .on_press(StudioEvent::OpenRecentFile(path_open)),
        &rec.path,
    );

    if rec.exists {
        return main_btn;
    }

    let path_rm = rec.path.clone();
    let rm_btn = with_tip(
        tokens,
        icon_button(tokens, IconId::Close, ButtonVariant::Ghost, StudioEvent::RemoveRecentFile(path_rm)),
        &spec.remove_recent_tooltip,
    );
    row![main_btn, rm_btn].spacing(4).align_y(Alignment::Center).width(Length::Fill).into()
}

fn home_recent_box_style(tokens: ThemeTokens) -> container::Style {
    container::Style {
        background: Some(Background::Color(tokens.surface)),
        text_color: Some(tokens.text),
        border: Border { color: tokens.border, width: 1.0, radius: tokens.raw.radius_sm.into() },
        shadow: Shadow::default(),
        snap: true,
    }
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

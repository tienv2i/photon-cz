//! Shared domain-agnostic `iced` Studio Chrome widgets (`L5`):
//! Splash/Home landing view, Top MenuBar + Dropdown Popovers, Options Toolbar,
//! Collapsible Left ToolRail (with Swatches & Quick Mask footer), and 2-Column Right Sidebar.

use iced::widget::{
    button, center, column, container, mouse_area, opaque, pick_list, pin, row, scrollable, slider, space, stack, text,
    text_input, tooltip,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Point, Shadow, Size, Theme};
use photon_painter_engine_ui::{ButtonVariant, IconId, Rgba8};
use photon_painter_ui_kit::{
    BrushesPanelSpec, ButtonSize, DocumentTabBarSpec, DocumentTabSpec, MenuBarMetrics, MenuBarModel, MenuNode,
    OptionControlSpec, OptionsBarSpec, RightSidebarSpec, SidebarGroupSpec, SidebarPanelTab, SplashSpec,
    StudioChromeMetrics, ToolRailSpec, ToolSlotSpec, truncate_filename_preserving_ext, truncate_path_middle,
};
use serde_json::{Value, json};

use crate::brush_popover::brush_tip_preview_widget;
use crate::brush_settings::brush_settings_panel_body;
use crate::color_picker::{color_panel_body, swatches_panel_body};
use crate::kit::{divider, icon_button, icon_button_enabled};
use crate::layers_panel::{LayerThumbMap, layers_panel_body};
use crate::menu_pin::AnchoredMenuPin;
use crate::pill::vector_icon_widget;
use crate::scrubber::CompactScrubber;
use crate::sidebar_panels::{channels_panel_body, history_panel_body, navigator_panel_body, paths_panel_body};
use crate::theme::ThemeTokens;
use crate::tool_flyout::ToolSlotTrigger;
use crate::toolbar_popover::PopoverTriggerWidget;

/// Generic domain-agnostic interaction events emitted by shared Studio Chrome widgets.
#[derive(Clone, Debug)]
pub enum StudioEvent {
    ToggleMenu(String),
    HoverMenu(String),
    CloseMenu,
    HoverSubmenu(Option<String>),
    RunCommand { command_id: String, params: Value },
    OptionTextChanged { id: String, value: String },
    OptionTextSubmit { id: String, command_id: String, param_key: String },
    SelectTool(String),
    SelectToolItem { id: String, sub_mode: Option<String> },
    ToggleToolFlyout(Option<String>),
    OpenToolFlyout { slot_id: String, anchor: Point },
    ToggleToolbarPopover { id: String, anchor_x: f32, anchor_y: f32, anchor_h: f32 },
    CloseToolbarPopover,
    OpenGradientEditor,
    GradientPopoverSearch(String),
    GradientEditorCancel,
    GradientEditorConfirm,
    GradientEditorSelectStop { is_alpha: bool, index: usize },
    GradientEditorAddStop { is_alpha: bool, pos: f32 },
    GradientEditorMoveStop { is_alpha: bool, index: usize, pos: f32 },
    GradientEditorDeleteStop { is_alpha: bool, index: usize },
    GradientEditorSetMidpoint { is_alpha: bool, index: usize, midpoint: f32 },
    GradientEditorSetHex(String),
    GradientEditorSetColor(Rgba8),
    GradientEditorOpenColorPicker,
    GradientEditorSetStopSource(String),
    GradientEditorSetAlpha(f32),
    GradientEditorToggleReverse,
    GradientEditorPresetName(String),
    GradientEditorSavePreset,
    GradientEditorLoadPreset(String),
    ToggleRailColumns,
    OpenColorPicker { target_bg: bool },
    SwapColors,
    ResetColors,
    SetColorRgba { target_bg: bool, color: Rgba8, hue_deg: Option<f32> },
    SetPickerRgba { color: Rgba8, hue_deg: Option<f32> },
    SetPickerHex(String),
    SetPickerAlpha(u8),
    SetPickerModel(String),
    SetPickerChannel { index: usize, value: f32 },
    TogglePickerOnlyWeb(bool),
    SelectPickerRecent(Rgba8),
    SelectPickerSwatch(Rgba8),
    SnapPickerWarning { gamut: bool },
    ResetPicker,
    PickScreenColor,
    SelectSwatch(Rgba8),
    AddSwatch,
    ImportSwatches(String),
    ExportSwatches(String),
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
    NewDocDragStart,
    NewDocResizeStart,
    NewDocReset,
    NewDocFromClipboard,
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
    ClickLayerThumb(u64),
    ClickMaskThumb(u64),
    ToggleLayerVisibility(u64),
    AddLayer,
    DeleteLayer(u64),
    CycleLayerBlend(i8),
    StepLayerOpacity(f32),
    SetLayerBlend(String),
    SetLayerOpacity(f32),
    OpenLayerContextMenu(u64),
    ToggleBackgroundPopup,
    OpenBackgroundContextMenu,
    ToggleLayerFilter,
    LayerFilterChanged(String),
    StartLayerRename(u64),
    LayerRenameChanged(String),
    LayerRenameCommit,
    LayerRenameCancel,
    SelectBrushPreset(String),
    AddBrushPreset,
    SelectBrushPanelTab(photon_painter_ui_kit::BrushPanelTab),
    SelectBrushSection(photon_painter_ui_kit::BrushSettingsSection),
    CloseBrushPanel,
    DeleteBrushPreset(String),
    ResetBrushPresets,
    CloseBrushPicker,
    ImportBrushImage { target: &'static str, mode: &'static str, title: String },
    SetBrushPopoverFilter(String),
    SelectChannel { target: String, alpha_id: Option<u64> },
}

fn rgba(c: Rgba8) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, c.a as f32 / 255.0)
}

pub(crate) fn flat_tab_style(tokens: ThemeTokens, active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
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

fn menubar_item_style(tokens: ThemeTokens, open: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = if open {
            rgba(tokens.raw.surface_selected)
        } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
            rgba(tokens.raw.surface_hover)
        } else {
            Color::TRANSPARENT
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: tokens.text,
            border: Border { color: Color::TRANSPARENT, width: 0.0, radius: tokens.raw.radius_sm.into() },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

/// Renders the edge-to-edge top MenuBar (`File`, `Edit`, `Image`, ..., `Help`) with active highlighting.
pub fn themed_menubar<'a>(
    tokens: ThemeTokens,
    model: &'a MenuBarModel,
    open_menu_id: Option<&'a str>,
    _app_title: &'a str,
    window_id: u64,
    on_close_window: Option<StudioEvent>,
) -> Element<'a, StudioEvent> {
    let m = MenuBarMetrics::default();
    let _ = window_id;
    let mut menu_row = row![].spacing(2).align_y(Alignment::Center);
    for top in &model.menus {
        let is_open = open_menu_id == Some(top.id.as_str());
        let hover_id = top.id.clone();
        let press_id = top.id.clone();
        let lbl =
            text(top.label.clone()).font(tokens.font()).size(tokens.raw.font_size_sm).wrapping(text::Wrapping::None);
        let btn = button(lbl)
            .padding([m.item_pad_y as u16, m.item_pad_x as u16])
            .style(menubar_item_style(tokens, is_open))
            .on_press(StudioEvent::ToggleMenu(press_id));
        menu_row = menu_row.push(mouse_area(btn).on_enter(StudioEvent::HoverMenu(hover_id)));
    }
    let menu_scroll = scrollable(container(menu_row).height(Length::Fixed(m.strip_height)).align_y(Alignment::Center))
        .direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::new().width(2).margin(0).scroller_width(2)))
        .width(Length::Shrink)
        .height(Length::Fill);

    let mut right_tail = row![space::horizontal()].align_y(Alignment::Center).width(Length::Fill);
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
    let items =
        row![menu_scroll, tail_el].spacing(2).align_y(Alignment::Center).width(Length::Fill).height(Length::Fill);

    let strip = container(items)
        .width(Length::Fill)
        .height(Length::Fixed(m.strip_height))
        .padding([0, 8])
        .align_y(Alignment::Center)
        .style(move |_| tokens.toolbar_style());
    column![strip, divider(tokens)].spacing(0).into()
}

/// Renders the top MenuBar merged with client-side window control buttons and titlebar drag zone.
pub fn themed_menubar_with_chrome<'a, M: Clone + 'a>(
    tokens: ThemeTokens,
    model: &'a MenuBarModel,
    open_menu_id: Option<&'a str>,
    window_title: &'a str,
    chrome: &photon_painter_ui_kit::WindowChromeConfig,
    map_studio: fn(StudioEvent) -> M,
    map_chrome: fn(crate::WindowChromeEvent) -> M,
) -> Element<'a, M> {
    let m = MenuBarMetrics::default();
    let mut items = row![].spacing(2).align_y(Alignment::Center).height(Length::Fill);

    if chrome.custom_titlebar && !chrome.buttons.left.is_empty() {
        items = items
            .push(crate::window_control_cluster(tokens, &chrome.buttons.left, map_chrome))
            .push(space().width(Length::Fixed(6.0)));
    }

    let mut menu_row = row![].spacing(1).align_y(Alignment::Center);
    for top in &model.menus {
        let is_open = open_menu_id == Some(top.id.as_str());
        let hover_id = top.id.clone();
        let press_id = top.id.clone();
        let lbl =
            text(top.label.clone()).font(tokens.font()).size(tokens.raw.font_size_sm).wrapping(text::Wrapping::None);
        let btn = button(lbl)
            .padding([m.item_pad_y as u16, m.item_pad_x as u16])
            .style(menubar_item_style(tokens, is_open))
            .on_press(StudioEvent::ToggleMenu(press_id));
        let item: Element<'a, StudioEvent> = mouse_area(btn).on_enter(StudioEvent::HoverMenu(hover_id)).into();
        let meta = crate::inspect::InspectMeta::new(format!("menu.{}", top.id), "menu_group")
            .value_opt(is_open.then(|| "open".to_string()));
        let tagged = crate::inspect::inspect_target(meta, item);
        menu_row = menu_row.push(tagged.map(map_studio));
    }
    let menu_scroll = scrollable(container(menu_row).height(Length::Fixed(m.strip_height)).align_y(Alignment::Center))
        .direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::new().width(2).margin(0).scroller_width(2)))
        .width(Length::Shrink)
        .height(Length::Fill);

    let title_label = truncate_filename_preserving_ext(window_title, 48);
    let drag_fill: Element<'a, M> = if title_label.is_empty() {
        container(space::horizontal()).width(Length::Fill).height(Length::Fill).into()
    } else {
        container(
            text(title_label).size(tokens.raw.font_size_sm).color(tokens.text_muted).wrapping(text::Wrapping::None),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(iced::alignment::Horizontal::Center)
        .align_y(iced::alignment::Vertical::Center)
        .padding([0, 8])
        .clip(true)
        .into()
    };
    let drag_zone: Element<'a, M> = if open_menu_id.is_some() {
        mouse_area(drag_fill)
            .on_press(map_studio(StudioEvent::CloseMenu))
            .on_right_press(map_studio(StudioEvent::CloseMenu))
            .into()
    } else if chrome.custom_titlebar {
        mouse_area(drag_fill).on_press(map_chrome(crate::WindowChromeEvent::DragTitlebar)).into()
    } else {
        drag_fill
    };
    let center_strip = container(
        row![menu_scroll, drag_zone].spacing(2).align_y(Alignment::Center).width(Length::Fill).height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .clip(true);
    items = items.push(center_strip);

    if chrome.custom_titlebar && !chrome.buttons.right.is_empty() {
        items = items.push(crate::window_control_cluster(tokens, &chrome.buttons.right, map_chrome));
    }

    let strip = container(items)
        .width(Length::Fill)
        .height(Length::Fixed(m.strip_height))
        .padding([0, 6])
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
    let menu_w = photon_painter_ui_kit::compute_menu_nodes_width(
        &menu_spec.items,
        m.font_size,
        photon_painter_ui_kit::MENU_WIDTH_MIN_PX,
        photon_painter_ui_kit::MENU_WIDTH_MAX_PX,
        window_size.width,
    );
    let max_menu_h = (window_size.height - anchor_y - 8.0).max(64.0);

    let mut rows = column![].spacing(1).width(Length::Fill);
    let mut active_sub: Option<(f32, &Vec<MenuNode>)> = None;
    let mut cur_y = anchor_y + 4.0;

    for node in &menu_spec.items {
        match node {
            MenuNode::Separator => {
                rows = rows.push(container(divider(tokens)).padding([3, 8]).width(Length::Fill));
                cur_y += 8.0;
            }
            MenuNode::Action { id, label, shortcut, command_id, params, enabled, checked } => {
                let row_el =
                    menu_action_row(tokens, m, label, shortcut, command_id, params.clone(), *enabled, *checked, true);
                let menu_item_id =
                    if id.starts_with(open_menu_id) && id.as_bytes().get(open_menu_id.len()) == Some(&b'.') {
                        format!("menu.{id}")
                    } else {
                        format!("menu.{open_menu_id}.{id}")
                    };
                let meta = crate::inspect::InspectMeta::new(menu_item_id, "menu_item")
                    .layer(crate::inspect::InspectLayer::Menu)
                    .enabled(*enabled)
                    .value_opt(checked.map(|c| if c { "checked".to_string() } else { "unchecked".to_string() }));
                rows = rows.push(crate::inspect::inspect_target(meta, row_el));
                cur_y += m.row_height + 1.0;
            }
            MenuNode::Submenu { id, label, enabled, children } => {
                if open_submenu_id == Some(id.as_str()) {
                    active_sub = Some((cur_y - 4.0, children));
                }
                let sub_row = menu_submenu_row(tokens, m, id, label, *enabled);
                let submenu_id = if id.starts_with(open_menu_id) && id.as_bytes().get(open_menu_id.len()) == Some(&b'.')
                {
                    format!("menu.{id}")
                } else {
                    format!("menu.{open_menu_id}.{id}")
                };
                let meta = crate::inspect::InspectMeta::new(submenu_id, "submenu")
                    .layer(crate::inspect::InspectLayer::Menu)
                    .enabled(*enabled);
                rows = rows.push(crate::inspect::inspect_target(meta, sub_row));
                cur_y += m.row_height + 1.0;
            }
        }
    }

    let scrolled_rows = container(
        scrollable(rows)
            .direction(scrollable::Direction::Vertical(
                scrollable::Scrollbar::new().width(4).margin(0).scroller_width(4),
            ))
            .width(Length::Fill)
            .height(Length::Shrink),
    )
    .width(Length::Fill)
    .max_height((max_menu_h - 8.0).max(48.0));

    let menu_card: Element<'a, StudioEvent> = crate::inspect::inspect_occluder(
        "menu.dropdown.surface",
        crate::inspect::InspectLayer::Menu,
        opaque(
            container(scrolled_rows).padding([4, 4]).width(Length::Fixed(menu_w)).style(move |_| tokens.popup_style()),
        ),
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
        AnchoredMenuPin::main_menu(menu_card, preceding_labels.clone(), m, anchor_y, menu_w).into();

    let mut overlay_stack =
        stack![base, dismiss.map(map_event), anchored_menu.map(map_event)].width(Length::Fill).height(Length::Fill);

    if let Some((sub_y_raw, children)) = active_sub {
        let sub_est_h = children.iter().fold(8.0_f32, |acc, node| match node {
            MenuNode::Separator => acc + 8.0,
            _ => acc + m.row_height + 1.0,
        });
        let max_sub_h = (window_size.height - anchor_y - 8.0).max(64.0);
        let max_sub_y = (window_size.height - sub_est_h.min(max_sub_h) - 8.0).max(anchor_y);
        let sub_y = sub_y_raw.clamp(anchor_y, max_sub_y);
        let sub_avail_h = (window_size.height - sub_y - 8.0).max(64.0);
        let sub_w = photon_painter_ui_kit::compute_menu_nodes_width(
            children,
            m.font_size,
            photon_painter_ui_kit::MENU_WIDTH_MIN_PX,
            photon_painter_ui_kit::MENU_WIDTH_MAX_PX,
            window_size.width,
        );
        let sub_card = build_submenu_card(tokens, m, children, sub_w, sub_avail_h);
        let anchored_sub: Element<'a, StudioEvent> =
            AnchoredMenuPin::submenu(sub_card, preceding_labels, m, sub_y, menu_w, sub_w).into();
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
        space().width(Length::Fixed(14.0)),
        text(label.to_string()).size(m.font_size).color(fg).wrapping(text::Wrapping::None),
        space::horizontal(),
        vector_icon_widget(IconId::ChevronRight, 11.0, fg),
    ]
    .spacing(6)
    .width(Length::Fill)
    .height(Length::Fill)
    .align_y(Alignment::Center);
    let mut b = button(r)
        .width(Length::Fill)
        .height(Length::Fixed(m.row_height))
        .padding([0, 8])
        .style(move |_, st| tokens.menu_item_style(st, enabled));
    if enabled {
        let press_id = id.to_string();
        let hover_id = id.to_string();
        b = b.on_press(StudioEvent::HoverSubmenu(Some(press_id)));
        return mouse_area(b).on_enter(StudioEvent::HoverSubmenu(Some(hover_id))).into();
    }
    b.into()
}

fn build_submenu_card<'a>(
    tokens: ThemeTokens,
    m: MenuBarMetrics,
    children: &[MenuNode],
    sub_w: f32,
    max_height: f32,
) -> Element<'a, StudioEvent> {
    let mut sub_col = column![].spacing(1).width(Length::Fill);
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
    let scrolled_sub = container(
        scrollable(sub_col)
            .direction(scrollable::Direction::Vertical(
                scrollable::Scrollbar::new().width(4).margin(0).scroller_width(4),
            ))
            .width(Length::Fill)
            .height(Length::Shrink),
    )
    .width(Length::Fill)
    .max_height((max_height - 8.0).max(48.0));
    opaque(container(scrolled_sub).padding([4, 4]).width(Length::Fixed(sub_w)).style(move |_| tokens.popup_style()))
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
    let gutter: Element<'a, StudioEvent> = if checked == Some(true) {
        container(vector_icon_widget(IconId::Check, 11.0, fg))
            .width(Length::Fixed(14.0))
            .align_x(iced::alignment::Horizontal::Center)
            .into()
    } else {
        space().width(Length::Fixed(14.0)).into()
    };
    let mut r = row![gutter].spacing(6).align_y(Alignment::Center).width(Length::Fill).height(Length::Fill);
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
        .padding([0, 8])
        .style(move |_, st| tokens.menu_item_style(st, enabled));
    if enabled {
        b = b.on_press(StudioEvent::RunCommand { command_id: command_id.to_string(), params });
    }
    if clear_submenu_on_hover { mouse_area(b).on_enter(StudioEvent::HoverSubmenu(None)).into() } else { b.into() }
}

/// Renders the seamless horizontal Document Tab Bar (`[Home icon] | [Doc 1 x] [Doc 2 x] [+]`).
pub fn themed_document_tab_bar<'a>(tokens: ThemeTokens, spec: &'a DocumentTabBarSpec) -> Element<'a, StudioEvent> {
    themed_document_tab_bar_with_tooltips(tokens, spec, true)
}

/// Stable `iced` widget ID for the horizontal [`themed_document_tab_bar`] scrollable strip.
pub fn document_tab_bar_scroll_id() -> iced::widget::Id {
    iced::widget::Id::new("photon-painter-doc-tabs-scroll")
}

/// Renders the horizontal Document Tab Bar, optionally suppressing tooltips while a popup/menu is open.
pub fn themed_document_tab_bar_with_tooltips<'a>(
    tokens: ThemeTokens,
    spec: &'a DocumentTabBarSpec,
    show_tooltips: bool,
) -> Element<'a, StudioEvent> {
    let m = StudioChromeMetrics::default();
    let home_fg = if spec.home_active { tokens.accent } else { tokens.text_muted };
    let home_btn = crate::inspect::inspect_target(
        crate::inspect::InspectMeta::new("tab.home", "tab").value_opt(spec.home_active.then(|| "active".to_string())),
        with_tip_pos_enabled(
            tokens,
            button(center(vector_icon_widget(IconId::Home, 14.0, home_fg)))
                .width(Length::Fixed(36.0))
                .height(Length::Fixed(m.tab_bar_height))
                .padding(0)
                .style(doc_tab_style(tokens, spec.home_active))
                .on_press(StudioEvent::ShowHome),
            &spec.home_tooltip,
            tooltip::Position::Bottom,
            show_tooltips,
        ),
    );

    let mut tabs_row = row![].spacing(0).align_y(Alignment::Center);
    for (idx, tab) in spec.tabs.iter().enumerate() {
        let chip = document_tab_chip(tokens, m, tab, show_tooltips);
        let tagged = crate::inspect::inspect_target(
            crate::inspect::InspectMeta::new(format!("tab.doc.{idx}"), "tab").value(tab.title.clone()),
            chip,
        );
        tabs_row = tabs_row.push(tagged).push(vertical_divider(tokens, m.tab_bar_height));
    }

    let tabs_scroll = scrollable(tabs_row)
        .id(document_tab_bar_scroll_id())
        .direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::new().width(2).scroller_width(2)))
        .width(Length::Fill)
        .height(Length::Fixed(m.tab_bar_height));

    let plus_btn = crate::inspect::inspect_target(
        crate::inspect::InspectMeta::new("tab.new", "button"),
        with_tip_pos_enabled(
            tokens,
            button(center(vector_icon_widget(IconId::NewFile, 13.0, tokens.text_muted)))
                .width(Length::Fixed(28.0))
                .height(Length::Fixed(m.tab_bar_height))
                .padding(0)
                .style(move |_, st| tokens.menu_item_style(st, true))
                .on_press(StudioEvent::NewDocumentRequest),
            &spec.new_doc_tooltip,
            tooltip::Position::Bottom,
            show_tooltips,
        ),
    );

    let row_items = row![
        home_btn,
        vertical_divider(tokens, m.tab_bar_height),
        tabs_scroll,
        vertical_divider(tokens, m.tab_bar_height),
        plus_btn,
    ]
    .spacing(0)
    .align_y(Alignment::Center);

    let strip = container(row_items).width(Length::Fill).height(Length::Fixed(m.tab_bar_height)).style(move |_| {
        container::Style { background: Some(Background::Color(tokens.background)), ..container::Style::default() }
    });
    column![strip, divider(tokens)].spacing(0).into()
}

fn document_tab_chip<'a>(
    tokens: ThemeTokens,
    m: StudioChromeMetrics,
    tab: &'a DocumentTabSpec,
    show_tooltips: bool,
) -> Element<'a, StudioEvent> {
    let id = tab.id;
    let dirty_mark = if tab.dirty { " *" } else { "" };
    let short_title = truncate_filename_preserving_ext(&tab.title, 18);
    let label = format!("{short_title}{dirty_mark}");
    let label_fg = if tab.active { tokens.text } else { tokens.text_muted };

    let title_btn = with_tip_pos_enabled(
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
        tooltip::Position::Bottom,
        show_tooltips,
    );

    let close_fg = if tab.active { tokens.text } else { tokens.text_muted };
    let close_btn = with_tip_pos_enabled(
        tokens,
        button(center(vector_icon_widget(IconId::Close, 11.0, close_fg)))
            .width(Length::Fixed(20.0))
            .height(Length::Fixed(20.0))
            .padding(0)
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
            .on_press(StudioEvent::CloseDocTab(id)),
        &tab.close_tooltip,
        tooltip::Position::Bottom,
        show_tooltips,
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
pub fn tab_context_menu_overlay<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    base: Element<'a, Message>,
    anchor: Point,
    items: &'a [MenuNode],
    window_size: Size,
    map_event: fn(StudioEvent) -> Message,
) -> Element<'a, Message> {
    context_menu_overlay(tokens, base, anchor, items, None, window_size, map_event)
}

/// Renders a general context menu overlay (with viewport clamping and auto-flipping submenus).
pub fn context_menu_overlay<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    base: Element<'a, Message>,
    anchor: Point,
    items: &'a [MenuNode],
    hovered_submenu_id: Option<&str>,
    window_size: Size,
    map_event: fn(StudioEvent) -> Message,
) -> Element<'a, Message> {
    if items.is_empty() {
        return base;
    }
    let m = MenuBarMetrics::default();
    let menu_w = photon_painter_ui_kit::compute_menu_nodes_width(
        items,
        m.font_size,
        photon_painter_ui_kit::MENU_WIDTH_MIN_PX,
        photon_painter_ui_kit::MENU_WIDTH_MAX_PX,
        window_size.width,
    );
    let est_h = items.iter().fold(8.0_f32, |acc, node| match node {
        MenuNode::Separator => acc + 8.0,
        _ => acc + m.row_height + 1.0,
    });
    let max_h = (window_size.height - 8.0).max(64.0);
    let clamped_h = est_h.min(max_h);
    let pos_x = anchor.x.clamp(4.0, (window_size.width - menu_w - 4.0).max(4.0));
    let pos_y = anchor.y.clamp(4.0, (window_size.height - clamped_h - 4.0).max(4.0));

    let mut rows = column![].spacing(1).width(Length::Fill);
    let mut sub_anchor: Option<(f32, &[MenuNode])> = None;
    let mut y_cursor = 4.0_f32;
    for node in items {
        match node {
            MenuNode::Separator => {
                rows = rows.push(container(divider(tokens)).padding([3, 8]).width(Length::Fill));
                y_cursor += 8.0;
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
                y_cursor += m.row_height + 1.0;
            }
            MenuNode::Submenu { id, label, enabled, children } => {
                let is_open = *enabled && hovered_submenu_id == Some(id.as_str());
                if is_open {
                    sub_anchor = Some((y_cursor, children.as_slice()));
                }
                let sid = id.clone();
                let enabled_val = *enabled;
                let fg = if enabled_val { tokens.text } else { tokens.text_muted };
                let row_inner = row![
                    space().width(Length::Fixed(14.0)),
                    text(label.clone()).size(m.font_size).color(fg).wrapping(text::Wrapping::None),
                    space::horizontal(),
                    vector_icon_widget(IconId::ChevronRight, 10.0, fg),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .width(Length::Fill)
                .height(Length::Fill);
                let sub_btn = button(row_inner)
                    .width(Length::Fill)
                    .height(Length::Fixed(m.row_height))
                    .padding([0, 8])
                    .style(move |_, st| tokens.menu_item_style(st, enabled_val))
                    .on_press_maybe(enabled_val.then(|| StudioEvent::HoverSubmenu(Some(sid.clone()))));
                rows = rows.push(mouse_area(sub_btn).on_enter(StudioEvent::HoverSubmenu(Some(sid))));
                y_cursor += m.row_height + 1.0;
            }
        }
    }
    let scrolled_rows = container(
        scrollable(rows)
            .direction(scrollable::Direction::Vertical(
                scrollable::Scrollbar::new().width(4).margin(0).scroller_width(4),
            ))
            .width(Length::Fill)
            .height(Length::Shrink),
    )
    .width(Length::Fill)
    .max_height((max_h - 8.0).max(48.0));
    let card =
        container(scrolled_rows).padding([4, 4]).width(Length::Fixed(menu_w)).style(move |_| tokens.popup_style());
    let dismiss = mouse_area(container(space()).width(Length::Fill).height(Length::Fill))
        .on_press(map_event(StudioEvent::CloseTabContextMenu))
        .on_right_press(map_event(StudioEvent::CloseTabContextMenu));
    let mut overlay_stack = stack![base, dismiss, pin(opaque(card).map(map_event)).x(pos_x).y(pos_y)]
        .width(Length::Fill)
        .height(Length::Fill);

    if let Some((row_y, children)) = sub_anchor
        && !children.is_empty()
    {
        let sub_w = photon_painter_ui_kit::compute_menu_nodes_width(
            children,
            m.font_size,
            160.0,
            photon_painter_ui_kit::MENU_WIDTH_MAX_PX,
            window_size.width,
        );
        let sub_h = children.len() as f32 * (m.row_height + 1.0) + 8.0;
        let sub_max_h = (window_size.height - 8.0).max(64.0);
        let fits_right = pos_x + menu_w + sub_w + 4.0 <= window_size.width;
        let sub_x = if fits_right { pos_x + menu_w - 2.0 } else { (pos_x - sub_w + 2.0).max(4.0) };
        let sub_y = (pos_y + row_y).clamp(4.0, (window_size.height - sub_h.min(sub_max_h) - 4.0).max(4.0));
        let mut sub_rows = column![].spacing(1).width(Length::Fill);
        for child in children {
            if let MenuNode::Action { label, shortcut, command_id, params, enabled, checked, .. } = child {
                sub_rows = sub_rows.push(menu_action_row(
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
        }
        let scrolled_sub = container(
            scrollable(sub_rows)
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::new().width(4).margin(0).scroller_width(4),
                ))
                .width(Length::Fill)
                .height(Length::Shrink),
        )
        .width(Length::Fill)
        .max_height((sub_max_h - 8.0).max(48.0));
        let sub_card =
            container(scrolled_sub).padding([4, 4]).width(Length::Fixed(sub_w)).style(move |_| tokens.popup_style());
        overlay_stack = overlay_stack.push(pin(opaque(sub_card).map(map_event)).x(sub_x).y(sub_y));
    }

    overlay_stack.into()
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
    themed_options_bar_with_tooltips(tokens, spec, true)
}

/// Renders the contextual Options Toolbar, optionally suppressing tooltips while a popup/menu is open.
pub fn themed_options_bar_with_tooltips<'a>(
    tokens: ThemeTokens,
    spec: &'a OptionsBarSpec,
    show_tooltips: bool,
) -> Element<'a, StudioEvent> {
    let m = StudioChromeMetrics::default();
    let mut ctrl_row = row![
        vector_icon_widget(spec.active_tool_icon, 14.0, tokens.accent),
        text(spec.active_tool_label.clone())
            .size(tokens.raw.font_size_sm)
            .color(tokens.text)
            .wrapping(text::Wrapping::None),
        vertical_divider(tokens, 16.0),
    ]
    .spacing(5)
    .align_y(Alignment::Center);

    for ctrl in &spec.controls {
        let el = option_control_widget_with_tip(tokens, ctrl, tooltip::Position::Bottom, show_tooltips);
        let tagged = match option_control_inspect_meta(ctrl) {
            Some(meta) => crate::inspect::inspect_target(meta, el),
            None => el,
        };
        ctrl_row = ctrl_row.push(tagged);
    }

    let scroll_strip =
        scrollable(container(ctrl_row).height(Length::Fixed(m.options_bar_height)).align_y(Alignment::Center))
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::new().width(2).margin(0).scroller_width(2),
            ))
            .width(Length::Fill)
            .height(Length::Fixed(m.options_bar_height));

    let bar_content: Element<'a, StudioEvent> = if spec.show_commit_cancel {
        let mut session_row = row![vertical_divider(tokens, 16.0)].spacing(5).align_y(Alignment::Center);
        session_row = session_row.push(crate::inspect::inspect_target(
            crate::inspect::InspectMeta::new("toolbar.session.commit", "button").enabled(spec.commit_enabled),
            session_action_button(
                tokens,
                IconId::Check,
                &spec.commit_label,
                ButtonVariant::Primary,
                "painter.session.commit",
                json!({}),
                spec.commit_enabled,
                show_tooltips,
            ),
        ));
        if let Some(extra) = &spec.secondary_commit {
            session_row = session_row.push(crate::inspect::inspect_target(
                crate::inspect::InspectMeta::new("toolbar.session.secondary", "button").enabled(extra.enabled),
                session_action_button(
                    tokens,
                    extra.icon,
                    &extra.label,
                    ButtonVariant::Secondary,
                    &extra.command_id,
                    extra.params.clone(),
                    extra.enabled,
                    show_tooltips,
                ),
            ));
        }
        session_row = session_row.push(crate::inspect::inspect_target(
            crate::inspect::InspectMeta::new("toolbar.session.cancel", "button").enabled(spec.cancel_enabled),
            session_action_button(
                tokens,
                IconId::Cancel,
                &spec.cancel_label,
                ButtonVariant::Danger,
                "painter.session.cancel",
                json!({}),
                spec.cancel_enabled,
                show_tooltips,
            ),
        ));
        row![scroll_strip, session_row].spacing(6).align_y(Alignment::Center).width(Length::Fill).into()
    } else {
        scroll_strip.into()
    };

    let strip = container(bar_content)
        .width(Length::Fill)
        .height(Length::Fixed(m.options_bar_height))
        .padding([0, 8])
        .align_y(Alignment::Center)
        .style(move |_| tokens.toolbar_style());
    column![strip, divider(tokens)].spacing(0).into()
}

#[allow(clippy::too_many_arguments)]
fn session_action_button<'a>(
    tokens: ThemeTokens,
    icon: IconId,
    label: &str,
    variant: ButtonVariant,
    command_id: &str,
    params: serde_json::Value,
    enabled: bool,
    show_tooltips: bool,
) -> Element<'a, StudioEvent> {
    let status = if enabled { button::Status::Active } else { button::Status::Disabled };
    let eff_variant = if enabled { variant } else { ButtonVariant::Ghost };
    let fg = tokens.button_style(status, eff_variant, false).text_color;
    let tip = label.to_string();
    let trimmed = label.trim();
    let btn: Element<'a, StudioEvent> = if trimmed.is_empty() {
        let mut b = button(center(vector_icon_widget(icon, 13.0, fg)))
            .width(Length::Fixed(26.0))
            .height(Length::Fixed(24.0))
            .padding(0)
            .style(move |_, st| tokens.button_style(st, eff_variant, false));
        if enabled {
            b = b.on_press(StudioEvent::RunCommand { command_id: command_id.to_string(), params });
        }
        b.into()
    } else {
        let inner = container(
            row![
                vector_icon_widget(icon, 12.0, fg),
                text(trimmed.to_string()).size(tokens.raw.font_size_sm).wrapping(text::Wrapping::None),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .height(Length::Fill)
        .align_y(Alignment::Center);
        let mut b = button(inner)
            .height(Length::Fixed(24.0))
            .padding([0, 8])
            .style(move |_, st| tokens.button_style(st, eff_variant, false));
        if enabled {
            b = b.on_press(StudioEvent::RunCommand { command_id: command_id.to_string(), params });
        }
        b.into()
    };
    with_tip_pos_enabled(tokens, btn, &tip, tooltip::Position::Bottom, show_tooltips)
}

fn compact_icon_btn<'a>(
    tokens: ThemeTokens,
    icon: IconId,
    variant: ButtonVariant,
    enabled: bool,
    event: StudioEvent,
) -> Element<'a, StudioEvent> {
    let fg = if enabled { tokens.text } else { Color { a: 0.45, ..tokens.text_muted } };
    let mut b = button(center(vector_icon_widget(icon, 12.0, fg)))
        .width(Length::Fixed(24.0))
        .height(Length::Fixed(24.0))
        .padding(0)
        .style(move |_, st| tokens.button_style(st, variant, false));
    if enabled {
        b = b.on_press(event);
    }
    b.into()
}

fn scrubber_change_params(param_key: &str, next: f32, preview_on_drag: bool) -> Value {
    if preview_on_drag { json!({ param_key: next, "preview": true }) } else { json!({ param_key: next }) }
}

fn scrubber_release_params() -> Value {
    json!({ "preview": false })
}

mod option_group;
use option_group::group_tip;
pub use option_group::option_group_content;

fn option_control_inspect_meta(ctrl: &OptionControlSpec) -> Option<crate::inspect::InspectMeta> {
    use crate::inspect::InspectMeta;
    match ctrl {
        OptionControlSpec::Divider | OptionControlSpec::Label { .. } => None,
        OptionControlSpec::Action { id, active, enabled, .. } => Some(
            InspectMeta::new(format!("toolbar.{id}"), "button")
                .enabled(*enabled)
                .value_opt(active.then(|| "active".to_string())),
        ),
        OptionControlSpec::Toggle { id, checked, enabled, .. } => {
            Some(InspectMeta::new(format!("toolbar.{id}"), "toggle").enabled(*enabled).value(if *checked {
                "on"
            } else {
                "off"
            }))
        }
        OptionControlSpec::Stepper { id, value_text, enabled, .. } => {
            Some(InspectMeta::new(format!("toolbar.{id}"), "stepper").enabled(*enabled).value(value_text.clone()))
        }
        OptionControlSpec::Slider { id, value_text, enabled, .. } => {
            Some(InspectMeta::new(format!("toolbar.{id}"), "slider").enabled(*enabled).value(value_text.clone()))
        }
        OptionControlSpec::Scrubber { id, value_text, enabled, .. } => {
            Some(InspectMeta::new(format!("toolbar.{id}"), "scrubber").enabled(*enabled).value(value_text.clone()))
        }
        OptionControlSpec::Dropdown { id, selected, enabled, .. } => {
            Some(InspectMeta::new(format!("toolbar.{id}"), "dropdown").enabled(*enabled).value(selected.clone()))
        }
        OptionControlSpec::IconAction { id, active, enabled, .. } => Some(
            InspectMeta::new(format!("toolbar.{id}"), "button")
                .enabled(*enabled)
                .value_opt(active.then(|| "active".to_string())),
        ),
        OptionControlSpec::ColorSwatch { id, enabled, .. } => {
            Some(InspectMeta::new(format!("toolbar.{id}"), "swatch").enabled(*enabled))
        }
        OptionControlSpec::TextInput { id, value, enabled, .. } => {
            Some(InspectMeta::new(format!("toolbar.{id}"), "input").enabled(*enabled).value(value.clone()))
        }
        OptionControlSpec::OptionGroup { id, open, enabled, .. } => Some(
            InspectMeta::new(format!("toolbar.{id}"), "popover_trigger")
                .enabled(*enabled)
                .value_opt(open.then(|| "open".to_string())),
        ),
        OptionControlSpec::PopoverTrigger { id, label, open, enabled, .. } => {
            let val = if *open { format!("{label}:open") } else { label.clone() };
            Some(InspectMeta::new(format!("toolbar.{id}"), "popover_trigger").enabled(*enabled).value(val))
        }
        OptionControlSpec::GradientSwatchTrigger { id, open, enabled, .. } => Some(
            InspectMeta::new(format!("toolbar.{id}"), "popover_trigger")
                .enabled(*enabled)
                .value_opt(open.then(|| "open".to_string())),
        ),
        OptionControlSpec::SegmentedIcons { id, items } => {
            let active = items.iter().find(|it| it.active).map(|it| it.id.clone());
            Some(InspectMeta::new(format!("toolbar.{id}"), "segmented").value_opt(active))
        }
    }
}

fn option_control_widget<'a>(tokens: ThemeTokens, ctrl: &'a OptionControlSpec) -> Element<'a, StudioEvent> {
    option_control_widget_with_tip(tokens, ctrl, tooltip::Position::Top, true)
}

fn option_control_widget_with_tip<'a>(
    tokens: ThemeTokens,
    ctrl: &'a OptionControlSpec,
    tip_pos: tooltip::Position,
    show_tooltips: bool,
) -> Element<'a, StudioEvent> {
    match ctrl {
        OptionControlSpec::Divider => vertical_divider(tokens, 16.0),
        OptionControlSpec::Label { text: s } => {
            text(s.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted).wrapping(text::Wrapping::None).into()
        }
        OptionControlSpec::Action { label, command_id, params, active, enabled, .. } => {
            let mut b = button(
                container(text(label.clone()).size(tokens.raw.font_size_sm).wrapping(text::Wrapping::None))
                    .height(Length::Fill)
                    .align_y(iced::alignment::Vertical::Center),
            )
            .height(Length::Fixed(24.0))
            .padding([0, 8])
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, *active));
            if *enabled {
                b = b.on_press(StudioEvent::RunCommand { command_id: command_id.clone(), params: params.clone() });
            }
            b.into()
        }
        OptionControlSpec::Toggle { label, command_id, params, checked, enabled, .. } => {
            let cmd = command_id.clone();
            let p = params.clone();
            let toggle = crate::kit::toggle_control(tokens, *checked, label.clone(), *enabled, move |_| {
                StudioEvent::RunCommand { command_id: cmd.clone(), params: p.clone() }
            });
            container(toggle).height(Length::Fixed(24.0)).padding([0, 4]).align_y(Alignment::Center).into()
        }
        OptionControlSpec::IconAction { icon, tooltip: tip, command_id, params, active, enabled, .. } => {
            let fg = if !*enabled {
                Color { a: 0.45, ..tokens.text_muted }
            } else if *active {
                tokens.accent
            } else {
                tokens.text
            };
            let mut b = button(center(vector_icon_widget(*icon, 14.0, fg)))
                .width(Length::Fixed(24.0))
                .height(Length::Fixed(24.0))
                .padding(0)
                .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, *active));
            if *enabled {
                b = b.on_press(StudioEvent::RunCommand { command_id: command_id.clone(), params: params.clone() });
            }
            with_tip_pos_enabled(tokens, b, tip, tip_pos, show_tooltips)
        }
        OptionControlSpec::ColorSwatch {
            label,
            color,
            is_stroke_ring,
            tooltip: tip,
            command_id,
            params,
            enabled,
            ..
        } => {
            let swatch: Element<'a, StudioEvent> = match *color {
                Some(rgba) => {
                    let c = Color::from_rgba8(rgba.r, rgba.g, rgba.b, f32::from(rgba.a) / 255.0);
                    let ring = *is_stroke_ring;
                    let surface_col = tokens.surface;
                    let border_col = tokens.border;
                    container(iced::widget::Space::new().width(Length::Fixed(16.0)).height(Length::Fixed(16.0)))
                        .width(Length::Fixed(16.0))
                        .height(Length::Fixed(16.0))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(if ring { surface_col } else { c })),
                            border: Border {
                                color: if ring { c } else { border_col },
                                width: if ring { 3.5 } else { 1.0 },
                                radius: 3.0.into(),
                            },
                            ..Default::default()
                        })
                        .into()
                }
                None => {
                    let border_col = tokens.border;
                    let bg_col = tokens.surface_alt;
                    let slash_col = tokens.danger;
                    container(center(vector_icon_widget(IconId::Cancel, 10.0, slash_col)))
                        .width(Length::Fixed(16.0))
                        .height(Length::Fixed(16.0))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(bg_col)),
                            border: Border { color: border_col, width: 1.0, radius: 3.0.into() },
                            ..Default::default()
                        })
                        .into()
                }
            };
            let content: Element<'a, StudioEvent> = if label.trim().is_empty() {
                center(swatch).into()
            } else {
                let txt_col = if *enabled { tokens.text } else { Color { a: 0.45, ..tokens.text_muted } };
                row![
                    text(label.clone()).size(tokens.raw.font_size_sm).color(txt_col).wrapping(text::Wrapping::None),
                    swatch,
                ]
                .spacing(5)
                .align_y(Alignment::Center)
                .into()
            };
            let mut b = button(container(content).height(Length::Fill).align_y(Alignment::Center))
                .height(Length::Fixed(24.0))
                .padding(if label.trim().is_empty() { [0, 4] } else { [0, 6] })
                .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false));
            if *enabled {
                b = b.on_press(StudioEvent::RunCommand { command_id: command_id.clone(), params: params.clone() });
            }
            with_tip_pos_enabled(tokens, b, tip, tip_pos, show_tooltips)
        }
        OptionControlSpec::Scrubber {
            label,
            value_text,
            value,
            min,
            max,
            step,
            width,
            command_id,
            param_key,
            tooltip: tip,
            enabled,
            preview_on_drag,
            ..
        } => {
            let cmd = command_id.clone();
            let key = param_key.clone();
            let preview = *preview_on_drag;
            let mut scrub = CompactScrubber::new(
                tokens,
                label.clone(),
                value_text.clone(),
                *value,
                *min,
                *max,
                *step,
                *width,
                *enabled,
                move |next| StudioEvent::RunCommand {
                    command_id: cmd.clone(),
                    params: scrubber_change_params(&key, next, preview),
                },
            );
            if preview {
                let release_cmd = command_id.clone();
                scrub = scrub.on_release(move || StudioEvent::RunCommand {
                    command_id: release_cmd.clone(),
                    params: scrubber_release_params(),
                });
            }
            with_tip_pos_enabled(tokens, scrub, tip, tip_pos, show_tooltips)
        }
        OptionControlSpec::Dropdown {
            selected, options, width, command_id, param_key, tooltip: tip, enabled, ..
        } => {
            let labels: Vec<String> = options.iter().map(|(_, lbl)| lbl.clone()).collect();
            let max_label_w = labels
                .iter()
                .map(|lbl| photon_painter_ui_kit::estimate_menu_text_width(lbl, 11.5))
                .fold(0.0_f32, f32::max);
            let effective_w = width.max(max_label_w + 34.0).min(240.0);
            let sel_label = options
                .iter()
                .find(|(k, _)| k == selected)
                .map(|(_, lbl)| lbl.clone())
                .or_else(|| labels.first().cloned());
            if !*enabled {
                let text_el = text(sel_label.unwrap_or_default())
                    .size(11.5)
                    .color(tokens.text_muted)
                    .wrapping(text::Wrapping::None);
                let disabled_box = container(
                    row![
                        container(text_el).width(Length::Fill).clip(true),
                        vector_icon_widget(IconId::ChevronDown, 10.0, tokens.text_muted),
                    ]
                    .spacing(4)
                    .height(Length::Fill)
                    .align_y(Alignment::Center),
                )
                .width(Length::Fixed(effective_w))
                .height(Length::Fixed(24.0))
                .padding([0, 7])
                .align_y(Alignment::Center)
                .style(move |_| tokens.panel_style());
                return with_tip_pos_enabled(tokens, disabled_box, tip, tip_pos, show_tooltips);
            }
            let opts_owned = options.clone();
            let cmd = command_id.clone();
            let key = param_key.clone();
            let pl = pick_list(labels, sel_label, move |chosen| {
                let val_key = opts_owned.iter().find(|(_, lbl)| lbl == &chosen).map_or(chosen, |(k, _)| k.clone());
                StudioEvent::RunCommand { command_id: cmd.clone(), params: json!({ &key: val_key }) }
            })
            .width(Length::Fixed(effective_w))
            .text_size(11.5)
            .padding([3, 7])
            .style(move |_, st| tokens.pick_list_style(st))
            .menu_style(move |_| tokens.pick_menu_style());
            with_tip_pos_enabled(tokens, pl, tip, tip_pos, show_tooltips)
        }
        OptionControlSpec::TextInput {
            id,
            value,
            placeholder,
            width,
            command_id,
            param_key,
            tooltip: tip,
            enabled,
        } => {
            let mut ti = text_input(placeholder, value)
                .width(Length::Fixed(*width))
                .size(11.5)
                .padding([3, 7])
                .style(move |_, st| tokens.input_style(st));
            if *enabled {
                let id_in = id.clone();
                let id_sub = id.clone();
                let cmd = command_id.clone();
                let key = param_key.clone();
                ti = ti
                    .on_input(move |v| StudioEvent::OptionTextChanged { id: id_in.clone(), value: v })
                    .on_submit(StudioEvent::OptionTextSubmit { id: id_sub, command_id: cmd, param_key: key });
            }
            let boxed = container(ti).height(Length::Fixed(24.0)).align_y(Alignment::Center);
            with_tip_pos_enabled(tokens, boxed, tip, tip_pos, show_tooltips)
        }
        OptionControlSpec::OptionGroup { id, icon, active, open, enabled, controls } => {
            let selected = *active || *open;
            let color = if !enabled {
                tokens.text_muted
            } else if selected {
                tokens.accent
            } else {
                tokens.text
            };
            let body: Element<'a, StudioEvent> = container(
                row![vector_icon_widget(*icon, 16.0, color), vector_icon_widget(IconId::ChevronDown, 10.0, color)]
                    .spacing(2)
                    .align_y(Alignment::Center),
            )
            .center_x(36)
            .center_y(24)
            .style(move |_| container::Style {
                background: tokens.button_style(button::Status::Active, ButtonVariant::Ghost, selected).background,
                border: Border { radius: tokens.raw.radius_sm.into(), ..Default::default() },
                ..Default::default()
            })
            .into();
            let trigger: Element<'a, StudioEvent> =
                if *enabled { PopoverTriggerWidget::new(id.clone(), body).into() } else { body };
            let tip = group_tip(controls);
            with_tip_pos_enabled(tokens, trigger, &tip, tip_pos, show_tooltips)
        }
        OptionControlSpec::PopoverTrigger { id, label, tooltip: tip, width, open, enabled, brush_tip } => {
            let mut parts = row![].spacing(5).height(Length::Fill).align_y(Alignment::Center);
            if let Some(preview) = brush_tip {
                parts = parts.push(brush_tip_preview_widget(tokens, preview, 16.0));
            }
            let label_color = if *enabled { tokens.text } else { tokens.text_muted };
            parts = parts
                .push(
                    container(
                        text(label.clone())
                            .size(tokens.raw.font_size_sm)
                            .color(label_color)
                            .wrapping(text::Wrapping::None),
                    )
                    .width(Length::Fill)
                    .clip(true),
                )
                .push(vector_icon_widget(IconId::ChevronDown, 10.0, if *open { tokens.accent } else { label_color }));

            let bg = if *open { tokens.raw.surface_selected } else { tokens.raw.surface_alt };
            let border_color = if *open { tokens.accent } else { tokens.border };
            let body: Element<'a, StudioEvent> = container(parts)
                .width(Length::Fixed(*width))
                .height(Length::Fixed(24.0))
                .padding([0, 7])
                .style(move |_| container::Style {
                    background: Some(rgba(bg).into()),
                    text_color: Some(tokens.text),
                    border: Border { color: border_color, width: 1.0, radius: tokens.raw.radius_sm.into() },
                    ..container::Style::default()
                })
                .into();
            let trigger: Element<'a, StudioEvent> =
                if *enabled { PopoverTriggerWidget::new(id.clone(), body).into() } else { body };
            with_tip_pos_enabled(tokens, trigger, tip, tip_pos, show_tooltips)
        }
        OptionControlSpec::GradientSwatchTrigger {
            id,
            stops,
            reverse,
            open,
            tooltip: tip,
            edit_tooltip,
            width,
            enabled,
        } => gradient_swatch_trigger_widget(
            tokens,
            (id, stops, *reverse, *open, tip, edit_tooltip, *width, *enabled),
            tip_pos,
            show_tooltips,
        ),
        OptionControlSpec::SegmentedIcons { items, .. } => {
            segmented_icons_widget(tokens, items, tip_pos, show_tooltips)
        }
        OptionControlSpec::Stepper { label, value_text, dec_command, inc_command, enabled, .. } => {
            let dec = compact_icon_btn(
                tokens,
                IconId::Minus,
                ButtonVariant::Ghost,
                *enabled,
                StudioEvent::RunCommand { command_id: dec_command.clone(), params: json!({}) },
            );
            let inc = compact_icon_btn(
                tokens,
                IconId::Plus,
                ButtonVariant::Ghost,
                *enabled,
                StudioEvent::RunCommand { command_id: inc_command.clone(), params: json!({}) },
            );
            row![
                text(label.clone())
                    .size(tokens.raw.font_size_sm)
                    .color(tokens.text_muted)
                    .wrapping(text::Wrapping::None),
                dec,
                container(
                    text(value_text.clone())
                        .size(tokens.raw.font_size_sm)
                        .color(if *enabled { tokens.text } else { tokens.text_muted })
                        .wrapping(text::Wrapping::None)
                )
                .height(Length::Fixed(24.0))
                .padding([0, 6])
                .align_y(Alignment::Center)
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
            let en = *enabled;
            let s = slider(*min..=*max, *value, move |next| {
                if !en {
                    return StudioEvent::CloseMenu;
                }
                StudioEvent::RunCommand { command_id: cmd.clone(), params: json!({ &key: next }) }
            })
            .step(*step)
            .width(Length::Fixed(68.0));
            let fg = if en { tokens.text } else { tokens.text_muted };
            row![
                text(label.clone())
                    .size(tokens.raw.font_size_sm)
                    .color(tokens.text_muted)
                    .wrapping(text::Wrapping::None),
                s,
                container(text(value_text.clone()).size(11.0).color(fg).wrapping(text::Wrapping::None))
                    .height(Length::Fixed(24.0))
                    .align_y(Alignment::Center)
                    .padding([0, 6])
                    .style(move |_| tokens.panel_style()),
            ]
            .spacing(4)
            .align_y(Alignment::Center)
            .into()
        }
    }
}

fn gradient_swatch_trigger_widget<'a>(
    tokens: ThemeTokens,
    spec: (&'a str, &'a [photon_painter_ui_kit::GradientSwatchStopSpec], bool, bool, &'a str, &'a str, f32, bool),
    tip_pos: tooltip::Position,
    show_tooltips: bool,
) -> Element<'a, StudioEvent> {
    let (id, stops, reverse, open, tip, edit_tooltip, width, enabled) = spec;
    let swatch_w = (width - 22.0).max(52.0);
    let swatch_el = crate::gradient_swatch::gradient_swatch_widget(
        tokens,
        stops.to_vec(),
        reverse,
        Length::Fixed(swatch_w),
        20.0,
        tokens.raw.radius_sm,
    );
    let edit_btn = button(container(swatch_el).padding([1, 2]).align_y(Alignment::Center))
        .height(Length::Fixed(24.0))
        .padding(0)
        .style(move |_, status| button::Style {
            background: match status {
                button::Status::Hovered => Some(rgba(tokens.raw.surface_hover).into()),
                _ => Some(rgba(tokens.raw.surface_alt).into()),
            },
            border: Border {
                color: if open { tokens.accent } else { tokens.border },
                width: 1.0,
                radius: iced::border::Radius {
                    top_left: tokens.raw.radius_sm,
                    bottom_left: tokens.raw.radius_sm,
                    top_right: 0.0,
                    bottom_right: 0.0,
                },
            },
            ..button::Style::default()
        });
    let edit_btn = if enabled { edit_btn.on_press(StudioEvent::OpenGradientEditor) } else { edit_btn };
    let edit_part = with_tip_pos_enabled(tokens, edit_btn, edit_tooltip, tip_pos, show_tooltips);

    let chev_color = if open {
        tokens.accent
    } else if enabled {
        tokens.text
    } else {
        tokens.text_muted
    };
    let chev_bg = if open { tokens.raw.surface_selected } else { tokens.raw.surface_alt };
    let chev_border = if open { tokens.accent } else { tokens.border };
    let chev_body: Element<'a, StudioEvent> = container(vector_icon_widget(IconId::ChevronDown, 10.0, chev_color))
        .width(Length::Fixed(20.0))
        .height(Length::Fixed(24.0))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(move |_| container::Style {
            background: Some(rgba(chev_bg).into()),
            border: Border {
                color: chev_border,
                width: 1.0,
                radius: iced::border::Radius {
                    top_left: 0.0,
                    bottom_left: 0.0,
                    top_right: tokens.raw.radius_sm,
                    bottom_right: tokens.raw.radius_sm,
                },
            },
            ..container::Style::default()
        })
        .into();
    let chev_trigger: Element<'a, StudioEvent> =
        if enabled { PopoverTriggerWidget::new(id.to_string(), chev_body).into() } else { chev_body };
    let chev_part = with_tip_pos_enabled(tokens, chev_trigger, tip, tip_pos, show_tooltips);
    row![edit_part, chev_part].spacing(0).align_y(Alignment::Center).into()
}

fn segmented_icons_widget<'a>(
    tokens: ThemeTokens,
    items: &'a [photon_painter_ui_kit::SegmentedIconItemSpec],
    tip_pos: tooltip::Position,
    show_tooltips: bool,
) -> Element<'a, StudioEvent> {
    let mut seg = row![].spacing(0).align_y(Alignment::Center);
    for item in items {
        let is_active = item.active;
        let en = item.enabled;
        let icon_c = if !en {
            tokens.text_muted
        } else if is_active {
            tokens.accent
        } else {
            tokens.text
        };
        let btn = button(
            container(vector_icon_widget(item.icon, 14.0, icon_c))
                .width(Length::Fixed(24.0))
                .height(Length::Fixed(22.0))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .padding(0)
        .style(move |_, status| {
            let bg = if !en {
                None
            } else if is_active {
                Some(rgba(tokens.raw.surface_selected).into())
            } else {
                match status {
                    button::Status::Hovered => Some(rgba(tokens.raw.surface_hover).into()),
                    button::Status::Pressed => Some(rgba(tokens.raw.surface_selected).into()),
                    _ => None,
                }
            };
            button::Style { background: bg, border: Border::default(), ..button::Style::default() }
        });
        let btn = if en {
            btn.on_press(StudioEvent::RunCommand { command_id: item.command_id.clone(), params: item.params.clone() })
        } else {
            btn
        };
        seg = seg.push(with_tip_pos_enabled(tokens, btn, &item.tooltip, tip_pos, show_tooltips));
    }
    container(seg)
        .height(Length::Fixed(24.0))
        .align_y(Alignment::Center)
        .style(move |_| container::Style {
            background: Some(rgba(tokens.raw.surface_alt).into()),
            border: Border { color: tokens.border, width: 1.0, radius: tokens.raw.radius_sm.into() },
            ..container::Style::default()
        })
        .into()
}

/// Renders the left vertical ToolRail (`1` or `2` columns) ported from PhotoCraft's toolbar layout.
pub fn themed_tool_rail<'a>(tokens: ThemeTokens, spec: &'a ToolRailSpec) -> Element<'a, StudioEvent> {
    themed_tool_rail_with_tooltips(tokens, spec, true)
}

/// Renders the left vertical ToolRail, optionally suppressing button tooltips while a flyout/menu is open.
pub fn themed_tool_rail_with_tooltips<'a>(
    tokens: ThemeTokens,
    spec: &'a ToolRailSpec,
    show_tooltips: bool,
) -> Element<'a, StudioEvent> {
    let m = StudioChromeMetrics::default();
    let width = if spec.two_columns { m.tool_rail_2col_width } else { m.tool_rail_1col_width };

    let toggle_btn = with_tip_pos_enabled(
        tokens,
        icon_button_enabled(tokens, IconId::ColumnsToggle, ButtonVariant::Ghost, true, StudioEvent::ToggleRailColumns),
        &spec.toggle_tooltip,
        tooltip::Position::Right,
        show_tooltips,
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
                        r = r.push(tool_slot_button(tokens, slot, m.tool_button_size, show_tooltips));
                    } else {
                        r = r.push(space().width(Length::Fixed(m.tool_button_size)));
                    }
                }
                tools_col = tools_col.push(r);
            }
        } else {
            for slot in &section.slots {
                tools_col = tools_col.push(tool_slot_button(tokens, slot, m.tool_button_size, show_tooltips));
            }
        }
    }

    let swatches = build_fg_bg_swatches(tokens, spec, show_tooltips);
    let qmask_btn = with_tip_pos_enabled(
        tokens,
        button(center(vector_icon_widget(
            IconId::QuickMask,
            14.0,
            if spec.quick_mask_active { tokens.accent } else { tokens.text_muted },
        )))
        .width(Length::Fixed(m.tool_button_size))
        .height(Length::Fixed(m.tool_button_size))
        .padding(0)
        .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, spec.quick_mask_active))
        .on_press(StudioEvent::ToggleQuickMask),
        &spec.quick_mask_label,
        tooltip::Position::Right,
        show_tooltips,
    );
    let screen_btn = with_tip_pos_enabled(
        tokens,
        button(center(vector_icon_widget(IconId::ScreenMode, 14.0, tokens.text_muted)))
            .width(Length::Fixed(m.tool_button_size))
            .height(Length::Fixed(m.tool_button_size))
            .padding(0)
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
            .on_press(StudioEvent::CycleScreenMode),
        &spec.screen_mode_label,
        tooltip::Position::Right,
        show_tooltips,
    );

    let footer = if spec.two_columns {
        column![swatches, row![qmask_btn, screen_btn].spacing(4)].spacing(6).align_x(Alignment::Center)
    } else {
        column![swatches, qmask_btn, screen_btn].spacing(4).align_x(Alignment::Center)
    };

    let pinned_footer = container(footer).padding([6, 2]).width(Length::Fill).align_x(Alignment::Center);

    let rail_col = column![
        center(toggle_btn).height(Length::Fixed(26.0)),
        divider(tokens),
        scrollable(container(tools_col).padding([4, 3]).width(Length::Fill))
            .direction(scrollable::Direction::Vertical(
                scrollable::Scrollbar::new().width(3).margin(0).scroller_width(3),
            ))
            .height(Length::Fill),
        divider(tokens),
        pinned_footer,
    ]
    .spacing(0)
    .width(Length::Fixed(width))
    .height(Length::Fill);

    let panel =
        container(rail_col).width(Length::Fixed(width)).height(Length::Fill).style(move |_| tokens.toolbar_style());

    row![panel, vertical_divider_full(tokens)].spacing(0).height(Length::Fill).into()
}

fn tool_slot_button<'a>(
    tokens: ThemeTokens,
    slot: &'a ToolSlotSpec,
    size: f32,
    show_tooltips: bool,
) -> Element<'a, StudioEvent> {
    let fg = if slot.active { tokens.accent } else { tokens.text_muted };
    let id = slot.active_item.id.clone();
    let sub_mode = slot.active_item.sub_mode.clone();
    let tip = if slot.active_item.shortcut.is_empty() {
        slot.active_item.label.clone()
    } else {
        format!("{} ({})", slot.active_item.label, slot.active_item.shortcut)
    };
    let has_flyout = slot.group_items.len() > 1;
    let icon_px = tokens.raw.icon_size_md;
    let icon_content: Element<'a, StudioEvent> = if has_flyout {
        let corner = vector_icon_widget(IconId::FlyoutCorner, 7.0, Color { a: 0.78, ..fg });
        stack![center(vector_icon_widget(slot.active_item.icon, icon_px, fg)), pin(corner).x(size - 9.0).y(size - 9.0)]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else {
        center(vector_icon_widget(slot.active_item.icon, icon_px, fg)).into()
    };
    let ev = if let Some((cmd, params)) = slot.active_item.flyout_command() {
        StudioEvent::RunCommand { command_id: cmd.to_string(), params }
    } else {
        match sub_mode {
            Some(sub) => StudioEvent::SelectToolItem { id: id.clone(), sub_mode: Some(sub) },
            None => StudioEvent::SelectTool(id.clone()),
        }
    };
    let btn = button(icon_content)
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .padding(0)
        .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, slot.active))
        .on_press(ev);

    let tipped: Element<'a, StudioEvent> =
        with_tip_pos_enabled(tokens, btn, &tip, tooltip::Position::Right, show_tooltips);
    let inner: Element<'a, StudioEvent> =
        if has_flyout { ToolSlotTrigger::new(id.clone(), tipped).into() } else { tipped };
    crate::inspect::inspect_target(
        crate::inspect::InspectMeta::new(format!("tool.{id}"), "tool_button")
            .value_opt(slot.active.then(|| "active".to_string())),
        inner,
    )
}

fn build_fg_bg_swatches<'a>(
    tokens: ThemeTokens,
    spec: &'a ToolRailSpec,
    show_tooltips: bool,
) -> Element<'a, StudioEvent> {
    let fg_col = spec.fg_color;
    let bg_col = spec.bg_color;
    let border = tokens.border;
    let bg_btn = button(space())
        .width(Length::Fixed(16.0))
        .height(Length::Fixed(16.0))
        .style(move |_, _| swatch_chip_style(bg_col, border))
        .on_press(StudioEvent::OpenColorPicker { target_bg: true });
    let fg_btn = button(space())
        .width(Length::Fixed(16.0))
        .height(Length::Fixed(16.0))
        .style(move |_, _| swatch_chip_style(fg_col, border))
        .on_press(StudioEvent::OpenColorPicker { target_bg: false });
    let stacked = stack![pin(bg_btn).x(10.0).y(9.0), pin(fg_btn).x(2.0).y(1.0)]
        .width(Length::Fixed(28.0))
        .height(Length::Fixed(26.0));
    let well = with_tip_pos_enabled(tokens, stacked, &spec.swatches_tooltip, tooltip::Position::Right, show_tooltips);
    let swap = with_tip_pos_enabled(
        tokens,
        button(center(vector_icon_widget(IconId::Swap, 12.0, tokens.text_muted)))
            .width(Length::Fixed(14.0))
            .height(Length::Fixed(14.0))
            .padding(0)
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
            .on_press(StudioEvent::SwapColors),
        &spec.swap_colors_tooltip,
        tooltip::Position::Right,
        show_tooltips,
    );
    let reset = with_tip_pos_enabled(
        tokens,
        button(center(vector_icon_widget(IconId::ResetColors, 12.0, tokens.text_muted)))
            .width(Length::Fixed(14.0))
            .height(Length::Fixed(14.0))
            .padding(0)
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
            .on_press(StudioEvent::ResetColors),
        &spec.reset_colors_tooltip,
        tooltip::Position::Right,
        show_tooltips,
    );
    column![well, row![swap, reset].spacing(2)].spacing(3).align_x(Alignment::Center).into()
}

/// Renders PhotoCraft-style 2-column Right Sidebar (Collapsed Icon Strip + Active Flyout + Expanded Panel Stack).
pub fn themed_right_sidebar<'a>(tokens: ThemeTokens, spec: &'a RightSidebarSpec) -> Element<'a, StudioEvent> {
    themed_right_sidebar_with_panel_thumbs(tokens, spec, None, None)
}

/// Renders PhotoCraft-style 2-column Right Sidebar with optional ephemeral GPU layer thumbnails.
pub fn themed_right_sidebar_with_thumbs<'a>(
    tokens: ThemeTokens,
    spec: &'a RightSidebarSpec,
    layer_thumbs: Option<&'a LayerThumbMap>,
) -> Element<'a, StudioEvent> {
    themed_right_sidebar_with_panel_thumbs(tokens, spec, layer_thumbs, None)
}

/// Renders PhotoCraft-style 2-column Right Sidebar with ephemeral GPU layer & channel thumbnails.
pub fn themed_right_sidebar_with_panel_thumbs<'a>(
    tokens: ThemeTokens,
    spec: &'a RightSidebarSpec,
    layer_thumbs: Option<&'a LayerThumbMap>,
    channel_thumbs: Option<&'a LayerThumbMap>,
) -> Element<'a, StudioEvent> {
    if !spec.visible {
        return space().width(0).height(Length::Fill).into();
    }
    let m = StudioChromeMetrics::default();

    let mut strip_col = column![].spacing(4).align_x(Alignment::Center);
    for icon_tab in &spec.collapsed_icons {
        let is_open = spec.active_flyout_id.as_deref() == Some(icon_tab.id.as_str());
        let tid = icon_tab.id.clone();
        let fg = if is_open { tokens.accent } else { tokens.text_muted };
        let ind_col = if is_open { tokens.accent } else { Color::TRANSPARENT };
        let bar =
            container(space()).width(Length::Fixed(2.0)).height(Length::Fixed(16.0)).style(move |_| container::Style {
                background: Some(Background::Color(ind_col)),
                border: Border { radius: 1.0.into(), ..Border::default() },
                ..container::Style::default()
            });
        let b = button(
            row![bar, center(vector_icon_widget(icon_tab.icon, 15.0, fg))]
                .spacing(0)
                .align_y(Alignment::Center)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .width(Length::Fixed(28.0))
        .height(Length::Fixed(28.0))
        .padding(0)
        .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, is_open))
        .on_press(StudioEvent::ToggleSidebarFlyout(tid));
        let tip = tooltip(
            b,
            container(text(icon_tab.label.clone()).size(tokens.raw.font_size_sm))
                .padding(6)
                .style(move |_| tokens.panel_style()),
            tooltip::Position::Left,
        );
        let tagged = crate::inspect::inspect_target(
            crate::inspect::InspectMeta::new(format!("sidebar.flyout.{}", icon_tab.id), "button")
                .value_opt(is_open.then(|| "open".to_string())),
            tip,
        );
        strip_col = strip_col.push(tagged);
    }
    strip_col = strip_col.push(space::vertical());
    let float_btn = button(center(vector_icon_widget(IconId::Filmstrip, 14.0, tokens.text_muted)))
        .width(Length::Fixed(28.0))
        .height(Length::Fixed(28.0))
        .padding(0)
        .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
        .on_press(StudioEvent::RunCommand {
            command_id: "painter.view.toggleSidebarFloating".to_string(),
            params: json!({}),
        });
    strip_col = strip_col.push(tooltip(
        float_btn,
        container(text(spec.toggle_floating_tooltip.clone()).size(tokens.raw.font_size_sm))
            .padding(6)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Left,
    ));

    let icon_strip = container(strip_col)
        .width(Length::Fixed(m.right_icon_strip_width))
        .height(Length::Fill)
        .padding([6, 4])
        .style(move |_| tokens.toolbar_style());

    let mut groups_col = column![].spacing(0).width(Length::Fixed(m.right_panel_width)).height(Length::Fill);

    for (idx, grp) in spec.expanded_groups.iter().enumerate() {
        if idx > 0 {
            groups_col = groups_col.push(divider(tokens));
        }
        groups_col = groups_col.push(sidebar_group_card(
            tokens,
            m,
            grp,
            idx + 1 == spec.expanded_groups.len(),
            layer_thumbs,
            channel_thumbs,
        ));
    }

    let main_dock = container(groups_col)
        .width(Length::Fixed(m.right_panel_width))
        .height(Length::Fill)
        .style(move |_| tokens.toolbar_style());

    // Flyout is rendered via `right_sidebar_overlay` (non-reflowing) rather than inline here.
    row![vertical_divider_full(tokens), icon_strip, vertical_divider_full(tokens), main_dock]
        .height(Length::Fill)
        .into()
}

fn sidebar_group_card<'a>(
    tokens: ThemeTokens,
    m: StudioChromeMetrics,
    grp: &'a SidebarGroupSpec,
    fill_remaining: bool,
    layer_thumbs: Option<&'a LayerThumbMap>,
    channel_thumbs: Option<&'a LayerThumbMap>,
) -> Element<'a, StudioEvent> {
    let mut tabs_row = row![].spacing(2).height(Length::Fill).align_y(Alignment::Center);
    for (idx, tab) in grp.tabs.iter().enumerate() {
        let is_active = idx == grp.active_tab;
        let gid = grp.group_id.clone();
        let fg = if is_active { tokens.text } else { tokens.text_muted };
        let underline_col = if is_active { tokens.accent } else { Color::TRANSPARENT };
        let underline = container(space()).width(Length::Fill).height(Length::Fixed(2.0)).style(move |_| {
            container::Style { background: Some(Background::Color(underline_col)), ..container::Style::default() }
        });
        let tab_inner = column![
            container(text(tab.label.clone()).size(tokens.raw.font_size_sm).color(fg).wrapping(text::Wrapping::None))
                .height(Length::Fill)
                .padding([0, 8])
                .align_y(Alignment::Center),
            underline,
        ]
        .spacing(0)
        .height(Length::Fill);
        let b = button(tab_inner)
            .height(Length::Fill)
            .padding(0)
            .style(move |_, st| {
                let bg = if is_active {
                    tokens.surface
                } else if matches!(st, button::Status::Hovered | button::Status::Pressed) {
                    rgba(tokens.raw.surface_hover)
                } else {
                    Color::TRANSPARENT
                };
                button::Style {
                    background: Some(Background::Color(bg)),
                    text_color: fg,
                    border: Border::default(),
                    shadow: Shadow::default(),
                    snap: true,
                }
            })
            .on_press(StudioEvent::SelectSidebarTab { group_id: gid, tab_index: idx });
        let tagged_tab = crate::inspect::inspect_target(
            crate::inspect::InspectMeta::new(format!("sidebar.tab.{}", tab.id), "tab")
                .value_opt(is_active.then(|| "active".to_string())),
            b,
        );
        tabs_row = tabs_row.push(tagged_tab);
    }
    let header = container(tabs_row)
        .width(Length::Fill)
        .height(Length::Fixed(m.right_tab_height))
        .padding([0, 6])
        .align_y(Alignment::Center)
        .style(move |_| tokens.dialog_header_style());

    let body: Element<'a, StudioEvent> = if let Some(active) = grp.tabs.get(grp.active_tab) {
        tab_panel_body(tokens, active, [8, 10], layer_thumbs, channel_thumbs)
    } else {
        space().into()
    };

    let card = column![header, divider(tokens), body].spacing(0).width(Length::Fill);
    if fill_remaining {
        card.height(Length::FillPortion(3)).into()
    } else {
        container(card.height(Length::Fill)).width(Length::Fill).height(Length::FillPortion(2)).max_height(248.0).into()
    }
}

pub(crate) fn flyout_panel_card_pub<'a>(
    tokens: ThemeTokens,
    tab: &'a SidebarPanelTab,
    layer_thumbs: Option<&'a LayerThumbMap>,
    channel_thumbs: Option<&'a LayerThumbMap>,
) -> Element<'a, StudioEvent> {
    flyout_panel_card(tokens, tab, layer_thumbs, channel_thumbs)
}

fn flyout_panel_card<'a>(
    tokens: ThemeTokens,
    tab: &'a SidebarPanelTab,
    layer_thumbs: Option<&'a LayerThumbMap>,
    channel_thumbs: Option<&'a LayerThumbMap>,
) -> Element<'a, StudioEvent> {
    let head = row![
        vector_icon_widget(tab.icon, 14.0, tokens.accent),
        text(tab.label.clone()).size(tokens.raw.font_size_md).color(tokens.text),
        space::horizontal(),
        icon_button_enabled(tokens, IconId::Close, ButtonVariant::Ghost, true, StudioEvent::CloseSidebarFlyout),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let body = tab_panel_body(tokens, tab, [10, 10], layer_thumbs, channel_thumbs);
    column![
        container(head).padding([6, 10]).width(Length::Fill).style(move |_| tokens.dialog_header_style()),
        divider(tokens),
        body,
    ]
    .spacing(0)
    .height(Length::Fill)
    .into()
}

fn tab_panel_body<'a>(
    tokens: ThemeTokens,
    tab: &'a SidebarPanelTab,
    pad: [u16; 2],
    layer_thumbs: Option<&'a LayerThumbMap>,
    channel_thumbs: Option<&'a LayerThumbMap>,
) -> Element<'a, StudioEvent> {
    if let Some(layers) = &tab.layers_panel {
        layers_panel_body(tokens, layers, layer_thumbs)
    } else if let Some(color) = &tab.color_panel {
        color_panel_body(tokens, color)
    } else if let Some(swatches) = &tab.swatches_panel {
        swatches_panel_body(tokens, swatches)
    } else if let Some(settings) = &tab.brush_settings_panel {
        brush_settings_panel_body(tokens, settings)
    } else if let Some(brushes) = &tab.brushes_panel {
        brushes_panel_body(tokens, brushes)
    } else if let Some(history) = &tab.history_panel {
        history_panel_body(tokens, history)
    } else if let Some(channels) = &tab.channels_panel {
        channels_panel_body(tokens, channels, channel_thumbs)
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
                    container(
                        text(label.clone())
                            .size(tokens.raw.font_size_sm)
                            .color(if *enabled { tokens.text } else { tokens.text_muted })
                            .wrapping(text::Wrapping::None),
                    )
                    .height(Length::Fill)
                    .align_y(Alignment::Center),
                )
                .height(Length::Fixed(24.0))
                .padding([0, 8])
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
                    container(
                        text(label.clone())
                            .size(tokens.raw.font_size_sm)
                            .color(if *enabled { tokens.text } else { tokens.text_muted })
                            .wrapping(text::Wrapping::None),
                    )
                    .height(Length::Fill)
                    .align_y(Alignment::Center),
                )
                .height(Length::Fixed(24.0))
                .padding([0, 8])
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
                let dec_btn = compact_icon_btn(
                    tokens,
                    IconId::Minus,
                    ButtonVariant::Secondary,
                    en,
                    StudioEvent::RunCommand { command_id: dec_command.clone(), params: serde_json::json!({}) },
                );
                let inc_btn = compact_icon_btn(
                    tokens,
                    IconId::Plus,
                    ButtonVariant::Secondary,
                    en,
                    StudioEvent::RunCommand { command_id: inc_command.clone(), params: serde_json::json!({}) },
                );
                let step_row = row![
                    text(label.clone())
                        .size(tokens.raw.font_size_sm)
                        .color(tokens.text_muted)
                        .wrapping(text::Wrapping::None)
                        .width(Length::Fill),
                    dec_btn,
                    container(
                        text(value_text.clone())
                            .size(tokens.raw.font_size_sm)
                            .color(if en { tokens.text } else { tokens.text_muted })
                            .wrapping(text::Wrapping::None),
                    )
                    .height(Length::Fixed(24.0))
                    .padding([0, 6])
                    .align_y(Alignment::Center)
                    .style(move |_| tokens.panel_style()),
                    inc_btn,
                ]
                .spacing(4)
                .align_y(Alignment::Center);
                col = col.push(step_row);
            }
            OptionControlSpec::Scrubber { .. }
            | OptionControlSpec::Dropdown { .. }
            | OptionControlSpec::TextInput { .. }
            | OptionControlSpec::OptionGroup { .. }
            | OptionControlSpec::PopoverTrigger { .. }
            | OptionControlSpec::GradientSwatchTrigger { .. }
            | OptionControlSpec::SegmentedIcons { .. }
            | OptionControlSpec::IconAction { .. }
            | OptionControlSpec::ColorSwatch { .. } => {
                col = col.push(option_control_widget(tokens, ctrl));
            }
        }
    }
    scrollable(container(col).padding(pad).width(Length::Fill)).width(Length::Fill).height(Length::Fill).into()
}

fn brush_tip_preview<'a>(
    tokens: ThemeTokens,
    p: &photon_painter_ui_kit::BrushPresetEntrySpec,
) -> Element<'a, StudioEvent> {
    let dot_w = (p.size.sqrt() * 2.0).clamp(6.0, 16.0);
    let round = if p.roundness > 0.05 { p.roundness.clamp(0.2, 1.0) } else { 1.0 };
    let dot_h = (dot_w * round).max(4.0);
    let dot_alpha = (0.35 + 0.65 * (p.hardness / 100.0)).clamp(0.35, 1.0);
    let dot_color = if p.selected {
        Color::from_rgba(tokens.accent.r, tokens.accent.g, tokens.accent.b, dot_alpha)
    } else {
        Color::from_rgba(tokens.text.r, tokens.text.g, tokens.text.b, dot_alpha)
    };
    let radius = match p.tip_shape.as_str() {
        "square" => 1.5,
        "soft_star" => 3.0,
        _ => (dot_w.min(dot_h) * 0.5).max(2.0),
    };
    let tip_dot =
        container(space()).width(Length::Fixed(dot_w)).height(Length::Fixed(dot_h)).style(move |_| container::Style {
            background: Some(Background::Color(dot_color)),
            border: Border { color: Color::TRANSPARENT, width: 0.0, radius: radius.into() },
            ..container::Style::default()
        });
    container(center(tip_dot)).width(Length::Fixed(20.0)).height(Length::Fixed(20.0)).into()
}

fn brush_preset_row<'a>(
    tokens: ThemeTokens,
    brushes: &'a BrushesPanelSpec,
    p: &'a photon_painter_ui_kit::BrushPresetEntrySpec,
    close_picker_on_pick: bool,
) -> Element<'a, StudioEvent> {
    let preview_box = brush_tip_preview(tokens, p);
    let sel = p.selected;
    let id = p.id.clone();
    let mut row_inner = row![
        preview_box,
        text(p.name.clone())
            .size(tokens.raw.font_size_sm)
            .color(tokens.text)
            .wrapping(text::Wrapping::None)
            .width(Length::Fill),
        text(format!("{:.0}px", p.size)).size(11.0).color(tokens.text_muted).wrapping(text::Wrapping::None),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    if p.builtin {
        row_inner = row_inner.push(vector_icon_widget(IconId::Lock, 10.0, Color { a: 0.5, ..tokens.text_muted }));
    }
    let row_btn = button(row_inner)
        .width(Length::Fill)
        .padding([4, 6])
        .style(flat_tab_style(tokens, sel))
        .on_press(StudioEvent::SelectBrushPreset(id));
    let tip_txt = format!("{} ({:.0}px · {:.0}% · {:.0}%)", p.name, p.size, p.hardness, p.spacing * 100.0);
    let row_with_tip = if close_picker_on_pick {
        row_btn.into()
    } else {
        with_tip_pos(tokens, row_btn, &tip_txt, tooltip::Position::Left)
    };

    if p.builtin || close_picker_on_pick {
        row_with_tip
    } else {
        let del_id = p.id.clone();
        let del_btn = with_tip_pos(
            tokens,
            icon_button_enabled(
                tokens,
                IconId::Close,
                ButtonVariant::Ghost,
                true,
                StudioEvent::DeleteBrushPreset(del_id),
            ),
            &brushes.delete_tooltip,
            tooltip::Position::Left,
        );
        row![row_with_tip, del_btn].spacing(2).align_y(Alignment::Center).into()
    }
}

fn brush_dyn_scrubber<'a>(
    tokens: ThemeTokens,
    label: &str,
    value_text: String,
    value: f32,
    range: (f32, f32, f32),
    param: (&'static str, f32),
) -> Element<'a, StudioEvent> {
    let (param_key, scale_div) = param;
    CompactScrubber::new(tokens, label.to_string(), value_text, value, range.0, range.1, range.2, 0.0, true, move |v| {
        StudioEvent::RunCommand {
            command_id: "painter.brush.set".to_string(),
            params: json!({ param_key: v / scale_div }),
        }
    })
    .into()
}

const PICKER_HEADER_CHROME_H: f32 = 90.0;
const PICKER_ROW_H: f32 = 34.0;
const PICKER_VIEWPORT_INSET: f32 = 6.0;
const PICKER_VIEWPORT_MARGIN_H: f32 = 16.0;
const PICKER_MIN_POP_H: f32 = 160.0;
const PICKER_MIN_LIST_H: f32 = 60.0;

fn brush_picker_max_height(window_height: f32) -> f32 {
    (window_height - PICKER_VIEWPORT_MARGIN_H).max(PICKER_MIN_POP_H)
}

fn brush_picker_list_height(max_pop_h: f32) -> f32 {
    (max_pop_h - PICKER_HEADER_CHROME_H).max(PICKER_MIN_LIST_H)
}

fn brush_picker_origin(anchor: Point, card_size: Size, window_size: Size) -> Point {
    let max_x = (window_size.width - card_size.width - PICKER_VIEWPORT_INSET).max(PICKER_VIEWPORT_INSET);
    let max_y = (window_size.height - card_size.height - PICKER_VIEWPORT_INSET).max(PICKER_VIEWPORT_INSET);
    Point::new(anchor.x.clamp(PICKER_VIEWPORT_INSET, max_x), anchor.y.clamp(PICKER_VIEWPORT_INSET, max_y))
}

/// Renders the canvas right-click Brush Preset Picker popover (`L5`, Pattern A/D).
pub fn brush_picker_overlay<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    base: Element<'a, Message>,
    anchor: Point,
    brushes: &'a BrushesPanelSpec,
    window_size: Size,
    map_event: fn(StudioEvent) -> Message,
) -> Element<'a, Message> {
    let pop_w = crate::brush_popover::brush_picker_width(window_size.width);
    let max_pop_h = brush_picker_max_height(window_size.height);
    let natural_h = PICKER_HEADER_CHROME_H + (brushes.presets.len().max(1) as f32) * PICKER_ROW_H;
    let pop_h = natural_h.min(max_pop_h);
    let origin = brush_picker_origin(anchor, Size::new(pop_w, pop_h), window_size);
    let d = &brushes.dynamics;

    let quick_row1 = row![
        brush_dyn_scrubber(
            tokens,
            &d.size_label,
            format!("{:.0} px", d.size),
            d.size,
            (1.0, 1000.0, 1.0),
            ("size", 1.0),
        ),
        brush_dyn_scrubber(
            tokens,
            &d.hardness_label,
            format!("{:.0}%", d.hardness),
            d.hardness,
            (0.0, 100.0, 1.0),
            ("hardness", 1.0),
        ),
    ]
    .spacing(6)
    .width(Length::Fill);
    let quick_row2 = row![
        brush_dyn_scrubber(
            tokens,
            &d.angle_label,
            format!("{:.0}°", d.angle_deg),
            d.angle_deg,
            (-180.0, 180.0, 1.0),
            ("angle_deg", 1.0),
        ),
        brush_dyn_scrubber(
            tokens,
            &d.roundness_label,
            format!("{:.0}%", d.roundness_pct),
            d.roundness_pct,
            (10.0, 100.0, 1.0),
            ("roundness", 100.0),
        ),
    ]
    .spacing(6)
    .width(Length::Fill);

    let mut list = column![].spacing(2).width(Length::Fill);
    for p in &brushes.presets {
        list = list.push(brush_preset_row(tokens, brushes, p, true));
    }

    let list_scroll = container(
        scrollable(list)
            .direction(scrollable::Direction::Vertical(
                scrollable::Scrollbar::new().width(4).margin(0).scroller_width(4),
            ))
            .width(Length::Fill)
            .height(Length::Shrink),
    )
    .width(Length::Fill)
    .max_height(brush_picker_list_height(max_pop_h));

    let card = container(
        column![quick_row1, quick_row2, divider(tokens), list_scroll]
            .spacing(6)
            .width(Length::Fill)
            .height(Length::Shrink),
    )
    .width(Length::Fixed(pop_w))
    .height(Length::Shrink)
    .max_height(pop_h)
    .padding(8)
    .style(move |_| tokens.popup_style());

    let dismiss = mouse_area(container(space()).width(Length::Fill).height(Length::Fill))
        .on_press(map_event(StudioEvent::CloseBrushPicker))
        .on_right_press(map_event(StudioEvent::CloseBrushPicker));

    stack![base, dismiss, pin(opaque(card).map(map_event)).x(origin.x).y(origin.y)]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

pub(crate) fn brushes_panel_body_pub<'a>(
    tokens: ThemeTokens,
    brushes: &'a BrushesPanelSpec,
) -> Element<'a, StudioEvent> {
    brushes_panel_body(tokens, brushes)
}

fn brushes_panel_body<'a>(tokens: ThemeTokens, brushes: &'a BrushesPanelSpec) -> Element<'a, StudioEvent> {
    let d = &brushes.dynamics;
    let header = row![
        text(brushes.active_summary.clone())
            .size(tokens.raw.font_size_sm)
            .color(tokens.text_muted)
            .wrapping(text::Wrapping::None)
            .width(Length::Fill),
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
            icon_button_enabled(
                tokens,
                IconId::Layers,
                ButtonVariant::Ghost,
                true,
                StudioEvent::RunCommand { command_id: "painter.brushes.duplicate".to_string(), params: json!({}) },
            ),
            &d.duplicate_tooltip,
        ),
        with_tip(
            tokens,
            icon_button_enabled(tokens, IconId::NewFile, ButtonVariant::Ghost, true, StudioEvent::AddBrushPreset),
            &brushes.add_tooltip,
        ),
    ]
    .spacing(2)
    .align_y(Alignment::Center);

    let mut list = column![].spacing(2).width(Length::Fill);
    let has_custom = brushes.presets.iter().any(|p| !p.builtin);
    if !d.builtin_label.is_empty() {
        list = list.push(text(d.builtin_label.clone()).size(10.5).color(tokens.text_muted));
    }
    for p in brushes.presets.iter().filter(|p| p.builtin) {
        list = list.push(brush_preset_row(tokens, brushes, p, false));
    }
    if has_custom {
        list = list.push(divider(tokens));
        if !d.custom_label.is_empty() {
            list = list.push(text(d.custom_label.clone()).size(10.5).color(tokens.text_muted));
        }
        for p in brushes.presets.iter().filter(|p| !p.builtin) {
            list = list.push(brush_preset_row(tokens, brushes, p, false));
        }
    }

    let tag_bar = crate::brush_popover::brush_tag_chips_bar(tokens, &brushes.active_tag, &brushes.tag_chips);
    let body = column![
        header,
        crate::brush_workflow::strip(tokens, &brushes.workflow),
        tag_bar,
        divider(tokens),
        scrollable(list.padding(iced::Padding { right: 12.0, ..Default::default() })).height(Length::Fill)
    ]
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

pub(crate) fn with_tip<'a>(
    tokens: ThemeTokens,
    inner: impl Into<Element<'a, StudioEvent>>,
    tip: &str,
) -> Element<'a, StudioEvent> {
    with_tip_pos(tokens, inner, tip, tooltip::Position::Top)
}

fn with_tip_pos<'a>(
    tokens: ThemeTokens,
    inner: impl Into<Element<'a, StudioEvent>>,
    tip: &str,
    pos: tooltip::Position,
) -> Element<'a, StudioEvent> {
    with_tip_pos_enabled(tokens, inner, tip, pos, true)
}

fn with_tip_pos_enabled<'a>(
    tokens: ThemeTokens,
    inner: impl Into<Element<'a, StudioEvent>>,
    tip: &str,
    pos: tooltip::Position,
    enabled: bool,
) -> Element<'a, StudioEvent> {
    if !enabled || tip.trim().is_empty() {
        return inner.into();
    }
    let m = StudioChromeMetrics::default();
    crate::overlay_safe_tooltip(
        inner,
        container(text(tip.to_string()).size(tokens.raw.font_size_sm).color(tokens.text))
            .padding(m.tooltip_padding)
            .style(move |_| tokens.panel_style()),
        pos,
        4.0,
    )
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
            scrollable(container(rows_col).padding(iced::Padding { top: 0.0, right: 12.0, bottom: 0.0, left: 0.0 }))
                .width(Length::Fill)
                .height(Length::Fixed(216.0))
                .into()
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
            text(spec.label.to_string()).size(tokens.raw.font_size_md).color(fg).wrapping(text::Wrapping::None)
        ]
        .spacing(tokens.raw.label_gap())
        .height(Length::Fill)
        .align_y(Alignment::Center),
    )
    .height(Length::Fixed(m.home_cta_height))
    .padding([0, pad[0] as u16])
    .style(move |_, st| tokens.button_style(st, variant, false))
    .on_press(spec.event);
    with_tip(tokens, btn, spec.tip)
}

fn home_recent_row<'a>(
    tokens: ThemeTokens,
    m: StudioChromeMetrics,
    spec: &'a SplashSpec,
    rec: &'a photon_painter_ui_kit::RecentFileItem,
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
    .width(Length::Fill)
    .height(Length::Fill);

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
            .padding([0, tokens.raw.row_padding()[0]])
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

#[cfg(test)]
mod tests {
    use photon_painter_engine_ui::IconId;
    use photon_painter_engine_ui::UiThemeMode;
    use photon_painter_ui_kit::{BrushTipPreviewSpec, OptionControlSpec, OptionsBarSpec};
    use serde_json::json;

    use super::{
        brush_picker_list_height, brush_picker_max_height, brush_picker_origin, option_control_widget,
        scrubber_change_params, scrubber_release_params, themed_options_bar,
    };
    use crate::theme::ThemeTokens;

    #[test]
    fn scrubber_preview_params_emit_preview_true_on_drag_and_false_on_release() {
        assert_eq!(scrubber_change_params("scale_x", 1.5, true), json!({ "scale_x": 1.5, "preview": true }));
        assert_eq!(scrubber_change_params("size", 24.0, false), json!({ "size": 24.0 }));
        assert_eq!(scrubber_release_params(), json!({ "preview": false }));

        let tokens = ThemeTokens::from_mode(UiThemeMode::Dark);
        let spec = OptionControlSpec::Scrubber {
            id: "transform.scale_x".to_string(),
            label: "W".to_string(),
            value_text: "100%".to_string(),
            value: 1.0,
            min: 0.05,
            max: 8.0,
            step: 0.05,
            width: 96.0,
            command_id: "painter.transform.update".to_string(),
            param_key: "scale_x".to_string(),
            tooltip: "W".to_string(),
            enabled: true,
            preview_on_drag: true,
        };
        let _widget = option_control_widget(tokens, &spec);
    }

    #[test]
    fn brush_picker_height_tracks_viewport_without_artificial_cap() {
        let desktop = brush_picker_max_height(1080.0);
        assert_eq!(desktop, 1064.0);
        assert!(desktop > 560.0);
        assert_eq!(brush_picker_list_height(desktop), 974.0);

        let compact = brush_picker_max_height(420.0);
        assert_eq!(compact, 404.0);
        assert!(compact <= 420.0);
        assert_eq!(brush_picker_list_height(compact), 314.0);

        assert_eq!(brush_picker_max_height(120.0), 160.0);
        assert_eq!(brush_picker_list_height(100.0), 60.0);
    }

    #[test]
    fn brush_picker_origin_uses_clamped_card_height() {
        let window = iced::Size::new(640.0, 420.0);
        let origin = brush_picker_origin(iced::Point::new(400.0, 380.0), iced::Size::new(248.0, 404.0), window);
        assert_eq!(origin, iced::Point::new(386.0, 10.0));
        assert!(origin.y + 404.0 <= window.height - 6.0);
    }

    #[test]
    fn popover_trigger_renders_with_tip_preview_and_open_state() {
        let tokens = ThemeTokens::from_mode(UiThemeMode::Dark);
        let trigger = OptionControlSpec::PopoverTrigger {
            id: "brush.preset".to_string(),
            label: "Hard Round".to_string(),
            tooltip: "painter.brush.presetTip".to_string(),
            width: 150.0,
            open: true,
            enabled: true,
            brush_tip: Some(BrushTipPreviewSpec {
                tip_shape: "round".to_string(),
                hardness: 0.8,
                roundness: 1.0,
                angle_deg: 0.0,
                size_px: 24.0,
                is_eraser: false,
            }),
        };
        let spec = OptionsBarSpec {
            home_tooltip: "painter.home".to_string(),
            active_tool_icon: IconId::Brush,
            active_tool_label: "Brush".to_string(),
            controls: vec![trigger.clone()],
            show_commit_cancel: false,
            commit_label: String::new(),
            cancel_label: String::new(),
            commit_enabled: true,
            cancel_enabled: true,
            secondary_commit: None,
        };
        let _open = themed_options_bar(tokens, &spec);

        let OptionControlSpec::PopoverTrigger { enabled, open, .. } = &trigger else {
            return;
        };
        assert!(*enabled && *open);
    }
}

//! Pattern C floating editor dialog cards for **Levels** (`Ctrl+L`) and **Curves** (`Ctrl+M`) (`L5`).
//!
//! Renders without an opaque backdrop scrim so live canvas preview, Eyedropper clicks,
//! Alt-drag Clipping preview, and On-Image Target Adjustment Tool (TAT) remain unobstructed.

use iced::widget::{button, column, container, mouse_area, opaque, pin, row, scrollable, space, stack, text};
use iced::{Alignment, Background, Border, Color, Element, Length, Point, Shadow, Size, Vector};
use photon_cz_engine_ui::{ButtonVariant, IconId};
use photon_cz_ui_kit::{
    ButtonInteractState, CurvesGraphSpec, DialogMetrics, LevelsGraphSpec, ToneChannel, resolve_button_style,
};

use crate::kit::{divider, icon_button, segmented_group, toggle_control};
use crate::scrubber::CompactScrubber;
use crate::theme::{ThemeTokens, to_iced_color};
use crate::tone_graph::{CurvesGraphEvent, LevelsGraphEvent, curves_graph_widget, levels_graph_widget};

/// Eyedropper slot index (`0 = Black`, `1 = Gray`, `2 = White`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToneEyedropperSlot {
    Black,
    Gray,
    White,
}

/// View-model for the Pattern C Levels dialog (`Ctrl+L`).
#[derive(Clone, Debug, PartialEq)]
pub struct LevelsDialogSpec {
    pub dialog_id: u64,
    pub title: String,
    pub channel: ToneChannel,
    pub channel_labels: [String; 4],
    pub graph: LevelsGraphSpec,
    pub label_input: String,
    pub label_output: String,
    pub label_black: String,
    pub label_gamma: String,
    pub label_white: String,
    pub label_auto: String,
    pub label_preview: String,
    pub label_reset: String,
    pub label_ok: String,
    pub label_cancel: String,
    pub tip_eyedropper_black: String,
    pub tip_eyedropper_gray: String,
    pub tip_eyedropper_white: String,
    pub active_eyedropper: Option<ToneEyedropperSlot>,
    pub live_preview: bool,
}

/// Events emitted by [`levels_dialog_card`].
#[derive(Clone, Debug, PartialEq)]
pub enum LevelsDialogEvent {
    SelectChannel(ToneChannel),
    Graph(LevelsGraphEvent),
    SetBlackIn(f32),
    SetGamma(f32),
    SetWhiteIn(f32),
    SetBlackOut(f32),
    SetWhiteOut(f32),
    FlushPreview,
    Auto,
    ToggleEyedropper(ToneEyedropperSlot),
    TogglePreview(bool),
    Reset,
    Confirm,
    Cancel,
    StartDrag,
}

/// Preset entry shown in the Curves dialog preset selector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurvesPresetChoice {
    pub id: String,
    pub label: String,
    pub is_custom: bool,
}

/// View-model for the Pattern C Curves dialog (`Ctrl+M`).
#[derive(Clone, Debug, PartialEq)]
pub struct CurvesDialogSpec {
    pub dialog_id: u64,
    pub title: String,
    pub channel: ToneChannel,
    pub channel_labels: [String; 4],
    pub graph: CurvesGraphSpec,
    pub presets: Vec<CurvesPresetChoice>,
    pub active_preset_id: String,
    pub selected_input: Option<u8>,
    pub selected_output: Option<u8>,
    pub label_input: String,
    pub label_output: String,
    pub label_auto: String,
    pub label_mode_point: String,
    pub label_mode_pencil: String,
    pub label_smooth: String,
    pub label_tat: String,
    pub label_save_preset: String,
    pub label_delete_preset: String,
    pub label_preview: String,
    pub label_reset: String,
    pub label_ok: String,
    pub label_cancel: String,
    pub tip_eyedropper_black: String,
    pub tip_eyedropper_gray: String,
    pub tip_eyedropper_white: String,
    pub active_eyedropper: Option<ToneEyedropperSlot>,
    pub tat_active: bool,
    pub live_preview: bool,
}

/// Events emitted by [`curves_dialog_card`].
#[derive(Clone, Debug, PartialEq)]
pub enum CurvesDialogEvent {
    SelectChannel(ToneChannel),
    SelectPreset(String),
    SavePreset,
    DeletePreset,
    Graph(CurvesGraphEvent),
    SetPencilMode(bool),
    SmoothPencil,
    SetSelectedInput(f32),
    SetSelectedOutput(f32),
    FlushPreview,
    Auto,
    ToggleEyedropper(ToneEyedropperSlot),
    ToggleTat,
    TogglePreview(bool),
    Reset,
    Confirm,
    Cancel,
    StartDrag,
}

/// Renders the Pattern C **Levels** editor dialog card.
pub fn levels_dialog_card<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    spec: &LevelsDialogSpec,
    max_height: Option<f32>,
    on_event: impl Fn(LevelsDialogEvent) -> Message + Copy + 'a,
) -> Element<'a, Message> {
    let header = dialog_titlebar(
        tokens,
        &spec.title,
        on_event(LevelsDialogEvent::StartDrag),
        on_event(LevelsDialogEvent::Cancel),
    );

    let ch_labels = spec.channel_labels.clone();
    let active_ch_lbl = ch_labels[channel_index(spec.channel)].clone();
    let ch_labels_cb = ch_labels.clone();
    let top_row = row![
        segmented_group(tokens, &ch_labels, &active_ch_lbl, true, move |chosen| {
            let idx = ch_labels_cb.iter().position(|l| *l == chosen).unwrap_or(0);
            on_event(LevelsDialogEvent::SelectChannel(ToneChannel::ALL[idx]))
        }),
        compact_action_btn(tokens, &spec.label_auto, ButtonVariant::Secondary, on_event(LevelsDialogEvent::Auto)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let graph = levels_graph_widget(tokens, spec.graph.clone(), move |ev| on_event(LevelsDialogEvent::Graph(ev)));

    let input_row = row![
        CompactScrubber::new(
            tokens,
            &spec.label_black,
            format!("{:.0}", spec.graph.in_black),
            spec.graph.in_black,
            0.0,
            (spec.graph.in_white - 2.0).max(0.0),
            1.0,
            0.0,
            true,
            move |v| on_event(LevelsDialogEvent::SetBlackIn(v)),
        )
        .on_release(move || on_event(LevelsDialogEvent::FlushPreview)),
        CompactScrubber::new(
            tokens,
            &spec.label_gamma,
            format!("{:.2}", spec.graph.gamma),
            spec.graph.gamma,
            0.1,
            9.99,
            0.02,
            0.0,
            true,
            move |v| on_event(LevelsDialogEvent::SetGamma(v)),
        )
        .on_release(move || on_event(LevelsDialogEvent::FlushPreview)),
        CompactScrubber::new(
            tokens,
            &spec.label_white,
            format!("{:.0}", spec.graph.in_white),
            spec.graph.in_white,
            (spec.graph.in_black + 2.0).min(255.0),
            255.0,
            1.0,
            0.0,
            true,
            move |v| on_event(LevelsDialogEvent::SetWhiteIn(v)),
        )
        .on_release(move || on_event(LevelsDialogEvent::FlushPreview)),
    ]
    .spacing(6);

    let output_row = row![
        text(spec.label_output.clone()).size(11.0).color(tokens.text_muted).wrapping(text::Wrapping::None),
        CompactScrubber::new(
            tokens,
            &spec.label_black,
            format!("{:.0}", spec.graph.out_black),
            spec.graph.out_black,
            0.0,
            255.0,
            1.0,
            0.0,
            true,
            move |v| on_event(LevelsDialogEvent::SetBlackOut(v)),
        )
        .on_release(move || on_event(LevelsDialogEvent::FlushPreview)),
        CompactScrubber::new(
            tokens,
            &spec.label_white,
            format!("{:.0}", spec.graph.out_white),
            spec.graph.out_white,
            0.0,
            255.0,
            1.0,
            0.0,
            true,
            move |v| on_event(LevelsDialogEvent::SetWhiteOut(v)),
        )
        .on_release(move || on_event(LevelsDialogEvent::FlushPreview)),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let eyedropper_row = row![
        eyedropper_btn(
            tokens,
            Color::from_rgb(0.12, 0.12, 0.12),
            spec.active_eyedropper == Some(ToneEyedropperSlot::Black),
            on_event(LevelsDialogEvent::ToggleEyedropper(ToneEyedropperSlot::Black)),
        ),
        eyedropper_btn(
            tokens,
            Color::from_rgb(0.52, 0.52, 0.52),
            spec.active_eyedropper == Some(ToneEyedropperSlot::Gray),
            on_event(LevelsDialogEvent::ToggleEyedropper(ToneEyedropperSlot::Gray)),
        ),
        eyedropper_btn(
            tokens,
            Color::from_rgb(0.95, 0.95, 0.95),
            spec.active_eyedropper == Some(ToneEyedropperSlot::White),
            on_event(LevelsDialogEvent::ToggleEyedropper(ToneEyedropperSlot::White)),
        ),
        space::horizontal(),
        toggle_control(tokens, spec.live_preview, &spec.label_preview, true, move |v| {
            on_event(LevelsDialogEvent::TogglePreview(v))
        }),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let body_content =
        column![top_row, graph, input_row, output_row, eyedropper_row].spacing(8).padding([10, 12]).width(Length::Fill);

    let body: Element<'a, Message> = if let Some(cap) = max_height {
        container(scrollable(body_content)).max_height((cap - 92.0).max(110.0)).into()
    } else {
        body_content.into()
    };

    let footer = dialog_footer(
        tokens,
        &spec.label_reset,
        &spec.label_ok,
        &spec.label_cancel,
        on_event(LevelsDialogEvent::Reset),
        on_event(LevelsDialogEvent::Confirm),
        on_event(LevelsDialogEvent::Cancel),
    );

    card_shell(tokens, 360.0, header, body, footer)
}

/// Renders the Pattern C **Curves** editor dialog card.
pub fn curves_dialog_card<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    spec: &CurvesDialogSpec,
    max_height: Option<f32>,
    on_event: impl Fn(CurvesDialogEvent) -> Message + Copy + 'a,
) -> Element<'a, Message> {
    let header = dialog_titlebar(
        tokens,
        &spec.title,
        on_event(CurvesDialogEvent::StartDrag),
        on_event(CurvesDialogEvent::Cancel),
    );

    let preset_labels: Vec<String> = spec.presets.iter().map(|p| p.label.clone()).collect();
    let active_label = spec.presets.iter().find(|p| p.id == spec.active_preset_id).map(|p| p.label.clone());
    let active_is_custom = spec.presets.iter().any(|p| p.id == spec.active_preset_id && p.is_custom);
    let preset_ids: Vec<(String, String)> = spec.presets.iter().map(|p| (p.label.clone(), p.id.clone())).collect();
    let preset_pick = iced::widget::pick_list(preset_labels, active_label, move |chosen| {
        let id = preset_ids.iter().find(|(lbl, _)| *lbl == chosen).map(|(_, id)| id.clone()).unwrap_or(chosen);
        on_event(CurvesDialogEvent::SelectPreset(id))
    })
    .text_size(11.5)
    .width(Length::Fill);

    let mut preset_row = row![
        preset_pick,
        icon_button(tokens, IconId::Save, ButtonVariant::Ghost, on_event(CurvesDialogEvent::SavePreset))
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    if active_is_custom {
        preset_row = preset_row.push(icon_button(
            tokens,
            IconId::Trash,
            ButtonVariant::Ghost,
            on_event(CurvesDialogEvent::DeletePreset),
        ));
    }

    let ch_labels = spec.channel_labels.clone();
    let active_ch_lbl = ch_labels[channel_index(spec.channel)].clone();
    let ch_labels_cb = ch_labels.clone();
    let ch_row = row![
        segmented_group(tokens, &ch_labels, &active_ch_lbl, true, move |chosen| {
            let idx = ch_labels_cb.iter().position(|l| *l == chosen).unwrap_or(0);
            on_event(CurvesDialogEvent::SelectChannel(ToneChannel::ALL[idx]))
        }),
        compact_action_btn(tokens, &spec.label_auto, ButtonVariant::Secondary, on_event(CurvesDialogEvent::Auto)),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let graph = curves_graph_widget(tokens, spec.graph.clone(), move |ev| on_event(CurvesDialogEvent::Graph(ev)));

    let mode_opts = vec![spec.label_mode_point.clone(), spec.label_mode_pencil.clone()];
    let active_mode = if spec.graph.pencil { &spec.label_mode_pencil } else { &spec.label_mode_point };
    let pencil_lbl = spec.label_mode_pencil.clone();
    let mut tools_col = column![
        segmented_group(tokens, &mode_opts, active_mode, true, move |chosen| {
            on_event(CurvesDialogEvent::SetPencilMode(chosen == pencil_lbl))
        }),
        row![
            eyedropper_btn(
                tokens,
                Color::from_rgb(0.12, 0.12, 0.12),
                spec.active_eyedropper == Some(ToneEyedropperSlot::Black),
                on_event(CurvesDialogEvent::ToggleEyedropper(ToneEyedropperSlot::Black)),
            ),
            eyedropper_btn(
                tokens,
                Color::from_rgb(0.52, 0.52, 0.52),
                spec.active_eyedropper == Some(ToneEyedropperSlot::Gray),
                on_event(CurvesDialogEvent::ToggleEyedropper(ToneEyedropperSlot::Gray)),
            ),
            eyedropper_btn(
                tokens,
                Color::from_rgb(0.95, 0.95, 0.95),
                spec.active_eyedropper == Some(ToneEyedropperSlot::White),
                on_event(CurvesDialogEvent::ToggleEyedropper(ToneEyedropperSlot::White)),
            ),
        ]
        .spacing(4),
        compact_action_btn(
            tokens,
            &spec.label_tat,
            if spec.tat_active { ButtonVariant::Primary } else { ButtonVariant::Secondary },
            on_event(CurvesDialogEvent::ToggleTat),
        ),
    ]
    .spacing(8)
    .width(Length::Fill);

    if spec.graph.pencil {
        tools_col = tools_col.push(compact_action_btn(
            tokens,
            &spec.label_smooth,
            ButtonVariant::Secondary,
            on_event(CurvesDialogEvent::SmoothPencil),
        ));
    }

    let in_val = f32::from(spec.selected_input.unwrap_or(0));
    let out_val = f32::from(spec.selected_output.unwrap_or(0));
    let has_sel = spec.selected_input.is_some() && !spec.graph.pencil;
    tools_col = tools_col
        .push(
            CompactScrubber::new(
                tokens,
                &spec.label_input,
                if has_sel { format!("{in_val:.0}") } else { "—".to_string() },
                in_val,
                0.0,
                255.0,
                1.0,
                0.0,
                has_sel,
                move |v| on_event(CurvesDialogEvent::SetSelectedInput(v)),
            )
            .on_release(move || on_event(CurvesDialogEvent::FlushPreview)),
        )
        .push(
            CompactScrubber::new(
                tokens,
                &spec.label_output,
                if has_sel { format!("{out_val:.0}") } else { "—".to_string() },
                out_val,
                0.0,
                255.0,
                1.0,
                0.0,
                has_sel,
                move |v| on_event(CurvesDialogEvent::SetSelectedOutput(v)),
            )
            .on_release(move || on_event(CurvesDialogEvent::FlushPreview)),
        )
        .push(toggle_control(tokens, spec.live_preview, &spec.label_preview, true, move |v| {
            on_event(CurvesDialogEvent::TogglePreview(v))
        }));

    let main_row = row![graph, tools_col].spacing(10).align_y(Alignment::Start);
    let body_content = column![preset_row, ch_row, main_row].spacing(8).padding([10, 12]).width(Length::Fill);

    let body: Element<'a, Message> = if let Some(cap) = max_height {
        container(scrollable(body_content)).max_height((cap - 92.0).max(110.0)).into()
    } else {
        body_content.into()
    };

    let footer = dialog_footer(
        tokens,
        &spec.label_reset,
        &spec.label_ok,
        &spec.label_cancel,
        on_event(CurvesDialogEvent::Reset),
        on_event(CurvesDialogEvent::Confirm),
        on_event(CurvesDialogEvent::Cancel),
    );

    card_shell(tokens, 420.0, header, body, footer)
}

/// Floats a tone dialog card over `base` without an opaque backdrop so canvas clicks remain live.
pub fn floating_tone_dialog_overlay<'a, Message: 'a>(
    tokens: ThemeTokens,
    base: Element<'a, Message>,
    card: Element<'a, Message>,
    pos: Option<[f32; 2]>,
    window_size: Size,
) -> Element<'a, Message> {
    let metrics = DialogMetrics::from_tokens(&tokens.raw);
    let [x, y] = pos.unwrap_or_else(|| {
        let [ox, oy] = metrics.initial_top_left([window_size.width, window_size.height], [420.0, 380.0]);
        [(ox + 160.0).min((window_size.width - 436.0).max(12.0)), oy.max(48.0)]
    });
    let clamped_x = x.clamp(8.0, (window_size.width - 120.0).max(8.0));
    let clamped_y = y.clamp(8.0, (window_size.height - 80.0).max(8.0));
    stack![base, pin(opaque(card)).position(Point::new(clamped_x, clamped_y))].into()
}

fn dialog_titlebar<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    title: &str,
    on_drag: Message,
    on_close: Message,
) -> Element<'a, Message> {
    let title_drag = mouse_area(
        container(text(title.to_string()).size(12.5).color(tokens.text).wrapping(text::Wrapping::None))
            .width(Length::Fill)
            .padding([0, 4]),
    )
    .on_press(on_drag);
    container(
        row![title_drag, icon_button(tokens, IconId::Close, ButtonVariant::Ghost, on_close)]
            .spacing(4)
            .align_y(Alignment::Center)
            .padding([6, 10]),
    )
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(tokens.surface_alt)),
        ..container::Style::default()
    })
    .into()
}

fn dialog_footer<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    label_reset: &str,
    label_ok: &str,
    label_cancel: &str,
    on_reset: Message,
    on_ok: Message,
    on_cancel: Message,
) -> Element<'a, Message> {
    container(
        row![
            std_btn(tokens, label_reset, ButtonVariant::Ghost, on_reset),
            space::horizontal(),
            std_btn(tokens, label_cancel, ButtonVariant::Secondary, on_cancel),
            std_btn(tokens, label_ok, ButtonVariant::Primary, on_ok),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .padding([8, 12]),
    )
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(Background::Color(tokens.surface_alt)),
        ..container::Style::default()
    })
    .into()
}

fn card_shell<'a, Message: 'a>(
    tokens: ThemeTokens,
    width: f32,
    header: Element<'a, Message>,
    body: Element<'a, Message>,
    footer: Element<'a, Message>,
) -> Element<'a, Message> {
    container(column![header, divider(tokens), body, divider(tokens), footer].width(Length::Fixed(width)))
        .style(move |_| container::Style {
            background: Some(Background::Color(tokens.surface)),
            border: Border { color: tokens.border, width: 1.0, radius: tokens.raw.radius_md.into() },
            shadow: Shadow {
                color: Color { a: 0.4, ..Color::BLACK },
                offset: Vector::new(0.0, 6.0),
                blur_radius: 18.0,
            },
            ..container::Style::default()
        })
        .into()
}

fn std_btn<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    label: &str,
    variant: ButtonVariant,
    on_press: Message,
) -> Element<'a, Message> {
    let raw = tokens.raw;
    let lbl = label.to_string();
    button(
        container(text(lbl).size(12.0).wrapping(text::Wrapping::None))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .width(Length::Fill),
    )
    .width(Length::Fixed(84.0))
    .height(Length::Fixed(28.0))
    .on_press(on_press)
    .style(move |_, status| {
        let state = match status {
            button::Status::Hovered => ButtonInteractState::Hovered,
            button::Status::Pressed => ButtonInteractState::Pressed,
            button::Status::Disabled => ButtonInteractState::Disabled,
            button::Status::Active => ButtonInteractState::Normal,
        };
        let st = resolve_button_style(&raw, variant, false, state);
        button::Style {
            background: Some(Background::Color(to_iced_color(st.background))),
            text_color: to_iced_color(st.text_color),
            border: Border { color: to_iced_color(st.border_color), width: st.border_width, radius: st.radius.into() },
            ..button::Style::default()
        }
    })
    .into()
}

fn compact_action_btn<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    label: &str,
    variant: ButtonVariant,
    on_press: Message,
) -> Element<'a, Message> {
    let raw = tokens.raw;
    let lbl = label.to_string();
    button(text(lbl).size(11.0).wrapping(text::Wrapping::None))
        .padding([3, 8])
        .height(Length::Fixed(24.0))
        .on_press(on_press)
        .style(move |_, status| {
            let state = match status {
                button::Status::Hovered => ButtonInteractState::Hovered,
                button::Status::Pressed => ButtonInteractState::Pressed,
                button::Status::Disabled => ButtonInteractState::Disabled,
                button::Status::Active => ButtonInteractState::Normal,
            };
            let st = resolve_button_style(&raw, variant, false, state);
            button::Style {
                background: Some(Background::Color(to_iced_color(st.background))),
                text_color: to_iced_color(st.text_color),
                border: Border {
                    color: to_iced_color(st.border_color),
                    width: st.border_width,
                    radius: st.radius.into(),
                },
                ..button::Style::default()
            }
        })
        .into()
}

fn eyedropper_btn<'a, Message: Clone + 'a>(
    tokens: ThemeTokens,
    swatch: Color,
    active: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let dot = container(space::horizontal()).width(Length::Fixed(10.0)).height(Length::Fixed(10.0)).style(move |_| {
        container::Style {
            background: Some(Background::Color(swatch)),
            border: Border { color: tokens.border, width: 1.0, radius: 2.0.into() },
            ..container::Style::default()
        }
    });
    let border_col = if active { tokens.accent } else { tokens.border };
    let bg_col = if active { to_iced_color(tokens.raw.surface_selected) } else { tokens.surface_alt };
    button(
        row![crate::pill::vector_icon_widget(IconId::Eyedropper, 12.0, tokens.text), dot]
            .spacing(3)
            .align_y(Alignment::Center),
    )
    .padding([2, 5])
    .height(Length::Fixed(24.0))
    .on_press(on_press)
    .style(move |_, _| button::Style {
        background: Some(Background::Color(bg_col)),
        text_color: tokens.text,
        border: Border { color: border_col, width: 1.0, radius: tokens.raw.radius_sm.into() },
        ..button::Style::default()
    })
    .into()
}

const fn channel_index(ch: ToneChannel) -> usize {
    match ch {
        ToneChannel::Rgb => 0,
        ToneChannel::Red => 1,
        ToneChannel::Green => 2,
        ToneChannel::Blue => 3,
    }
}

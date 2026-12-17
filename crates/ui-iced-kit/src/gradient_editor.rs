//! Gradient Editor Dialog (`Pattern C`, top-left anchored, mouse + touch ramp stops) (`L5`).

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::Tree;
use iced::advanced::{Clipboard, Renderer as _, Shell, Widget};
use iced::widget::{button, column, container, row, scrollable, slider, text, text_input, tooltip};
use iced::{Alignment, Border, Color, Element, Event, Length, Point, Rectangle, Size, Theme, mouse, touch};
use photon_painter_engine_ui::{ButtonVariant, IconId, Rgba8};
use photon_painter_ui_kit::{GradientEditorAlphaStopSpec, GradientEditorSpec, GradientSwatchStopSpec};

use crate::gradient_swatch::gradient_swatch_widget;
use crate::kit::divider;
use crate::overlay_tooltip::overlay_safe_tooltip;
use crate::pill::vector_icon_widget;
use crate::studio::StudioEvent;
use crate::theme::{ThemeTokens, to_iced_color};

const RAMP_HEIGHT: f32 = 64.0;
const TRACK_TOP_H: f32 = 16.0;
const RAMP_BAR_H: f32 = 30.0;
const STOP_HIT_R: f32 = 9.0;
const DELETE_PULL_PX: f32 = 28.0;

#[derive(Clone, Copy, Debug, Default)]
enum RampDrag {
    #[default]
    None,
    Stop {
        is_alpha: bool,
        index: usize,
        start_y: f32,
    },
    Midpoint {
        is_alpha: bool,
        index: usize,
    },
}

struct GradientRampWidget {
    tokens: ThemeTokens,
    stops: Vec<GradientSwatchStopSpec>,
    alpha_stops: Vec<GradientEditorAlphaStopSpec>,
    preview_stops: Vec<GradientSwatchStopSpec>,
    reverse: bool,
    selected_is_alpha: bool,
    selected_index: usize,
}

impl GradientRampWidget {
    fn hit_test(&self, bounds: Rectangle, p: Point) -> Option<RampDrag> {
        let ramp_x = bounds.x + 8.0;
        let ramp_w = (bounds.width - 16.0).max(16.0);
        let top_y = bounds.y + TRACK_TOP_H * 0.5;
        let bot_y = bounds.y + TRACK_TOP_H + RAMP_BAR_H + (RAMP_HEIGHT - TRACK_TOP_H - RAMP_BAR_H) * 0.5;

        // Check alpha stops on top track.
        for (i, st) in self.alpha_stops.iter().enumerate() {
            let sx = ramp_x + st.pos * ramp_w;
            if (p.x - sx).abs() <= STOP_HIT_R && (p.y - top_y).abs() <= STOP_HIT_R {
                return Some(RampDrag::Stop { is_alpha: true, index: i, start_y: p.y });
            }
        }
        // Check color stops on bottom track.
        for (i, st) in self.stops.iter().enumerate() {
            let sx = ramp_x + st.pos * ramp_w;
            if (p.x - sx).abs() <= STOP_HIT_R && (p.y - bot_y).abs() <= STOP_HIT_R {
                return Some(RampDrag::Stop { is_alpha: false, index: i, start_y: p.y });
            }
        }
        // Check alpha midpoints.
        for i in 0..self.alpha_stops.len().saturating_sub(1) {
            let m_pos = self.alpha_stops[i].pos
                + (self.alpha_stops[i + 1].pos - self.alpha_stops[i].pos) * self.alpha_stops[i].midpoint;
            let mx = ramp_x + m_pos * ramp_w;
            if (p.x - mx).abs() <= 7.0 && (p.y - top_y).abs() <= 7.0 {
                return Some(RampDrag::Midpoint { is_alpha: true, index: i });
            }
        }
        // Check color midpoints.
        for i in 0..self.stops.len().saturating_sub(1) {
            let m_pos = self.stops[i].pos + (self.stops[i + 1].pos - self.stops[i].pos) * self.stops[i].midpoint;
            let mx = ramp_x + m_pos * ramp_w;
            if (p.x - mx).abs() <= 7.0 && (p.y - bot_y).abs() <= 7.0 {
                return Some(RampDrag::Midpoint { is_alpha: false, index: i });
            }
        }
        None
    }

    fn handle_press(&self, bounds: Rectangle, p: Point, drag: &mut RampDrag, shell: &mut Shell<'_, StudioEvent>) {
        if !bounds.contains(p) {
            return;
        }
        if let Some(hit) = self.hit_test(bounds, p) {
            *drag = hit;
            if let RampDrag::Stop { is_alpha, index, .. } = hit {
                shell.publish(StudioEvent::GradientEditorSelectStop { is_alpha, index });
            }
            shell.capture_event();
            return;
        }
        let ramp_x = bounds.x + 8.0;
        let ramp_w = (bounds.width - 16.0).max(16.0);
        let pos = ((p.x - ramp_x) / ramp_w).clamp(0.0, 1.0);
        if p.y < bounds.y + TRACK_TOP_H + 2.0 {
            shell.publish(StudioEvent::GradientEditorAddStop { is_alpha: true, pos });
            shell.capture_event();
        } else if p.y > bounds.y + TRACK_TOP_H + RAMP_BAR_H - 2.0 {
            shell.publish(StudioEvent::GradientEditorAddStop { is_alpha: false, pos });
            shell.capture_event();
        }
    }

    fn handle_move(&self, bounds: Rectangle, p: Point, drag: &mut RampDrag, shell: &mut Shell<'_, StudioEvent>) {
        let ramp_x = bounds.x + 8.0;
        let ramp_w = (bounds.width - 16.0).max(16.0);
        match *drag {
            RampDrag::None => {}
            RampDrag::Stop { is_alpha, index, start_y } => {
                if (p.y - start_y).abs() > DELETE_PULL_PX {
                    let count = if is_alpha { self.alpha_stops.len() } else { self.stops.len() };
                    if count > 2 {
                        shell.publish(StudioEvent::GradientEditorDeleteStop { is_alpha, index });
                        *drag = RampDrag::None;
                        shell.capture_event();
                        return;
                    }
                }
                let pos = ((p.x - ramp_x) / ramp_w).clamp(0.0, 1.0);
                shell.publish(StudioEvent::GradientEditorMoveStop { is_alpha, index, pos });
                shell.capture_event();
            }
            RampDrag::Midpoint { is_alpha, index } => {
                let (p0, p1) = if is_alpha {
                    let Some(a) = self.alpha_stops.get(index) else { return };
                    let Some(b) = self.alpha_stops.get(index + 1) else { return };
                    (a.pos, b.pos)
                } else {
                    let Some(a) = self.stops.get(index) else { return };
                    let Some(b) = self.stops.get(index + 1) else { return };
                    (a.pos, b.pos)
                };
                let span = (p1 - p0).max(1e-4);
                let cur = ((p.x - ramp_x) / ramp_w).clamp(0.0, 1.0);
                let midpoint = ((cur - p0) / span).clamp(0.05, 0.95);
                shell.publish(StudioEvent::GradientEditorSetMidpoint { is_alpha, index, midpoint });
                shell.capture_event();
            }
        }
    }
}

impl Widget<StudioEvent, Theme, iced::Renderer> for GradientRampWidget {
    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        iced::advanced::widget::tree::Tag::of::<RampDrag>()
    }

    fn state(&self) -> iced::advanced::widget::tree::State {
        iced::advanced::widget::tree::State::new(RampDrag::None)
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(RAMP_HEIGHT))
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, Length::Fill, Length::Fixed(RAMP_HEIGHT))
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, StudioEvent>,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let drag = tree.state.downcast_mut::<RampDrag>();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(p) = cursor.position() {
                    self.handle_press(bounds, p, drag, shell);
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if !matches!(*drag, RampDrag::None)
                    && let Some(p) = cursor.position()
                {
                    self.handle_move(bounds, p, drag, shell);
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if !matches!(*drag, RampDrag::None) {
                    *drag = RampDrag::None;
                    shell.capture_event();
                }
            }
            Event::Touch(touch::Event::FingerPressed { position, .. }) => {
                self.handle_press(bounds, *position, drag, shell);
            }
            Event::Touch(touch::Event::FingerMoved { position, .. }) => {
                if !matches!(*drag, RampDrag::None) {
                    self.handle_move(bounds, *position, drag, shell);
                }
            }
            Event::Touch(touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. })
                if !matches!(*drag, RampDrag::None) =>
            {
                *drag = RampDrag::None;
                shell.capture_event();
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut iced::Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else { return };
        let ramp = Rectangle {
            x: bounds.x + 8.0,
            y: bounds.y + TRACK_TOP_H,
            width: (bounds.width - 16.0).max(16.0),
            height: RAMP_BAR_H,
        };

        renderer.with_layer(clip, |r| {
            // 1. Checkerboard + smooth multi-stop ramp.
            let cell = 5.0_f32;
            let cols = (ramp.width / cell).ceil() as usize;
            let rows = (ramp.height / cell).ceil() as usize;
            for row_i in 0..rows {
                for col_i in 0..cols {
                    let c = if (row_i + col_i) % 2 == 0 {
                        Color::from_rgb8(212, 214, 218)
                    } else {
                        Color::from_rgb8(164, 168, 174)
                    };
                    r.fill_quad(
                        Quad {
                            bounds: Rectangle {
                                x: ramp.x + col_i as f32 * cell,
                                y: ramp.y + row_i as f32 * cell,
                                width: cell.min((ramp.x + ramp.width) - (ramp.x + col_i as f32 * cell)),
                                height: cell.min((ramp.y + ramp.height) - (ramp.y + row_i as f32 * cell)),
                            },
                            ..Quad::default()
                        },
                        c,
                    );
                }
            }
            let strips = ((ramp.width / 2.0).ceil() as usize).clamp(16, 96);
            let step_w = ramp.width / strips as f32;
            for i in 0..strips {
                let t = (i as f32 + 0.5) / strips as f32;
                let sample = GradientSwatchStopSpec::sample(&self.preview_stops, t, self.reverse);
                if sample.a == 0 {
                    continue;
                }
                r.fill_quad(
                    Quad {
                        bounds: Rectangle {
                            x: ramp.x + i as f32 * step_w,
                            y: ramp.y,
                            width: step_w + 0.5,
                            height: ramp.height,
                        },
                        ..Quad::default()
                    },
                    to_iced_color(sample),
                );
            }
            r.fill_quad(
                Quad {
                    bounds: ramp,
                    border: Border { color: self.tokens.border, width: 1.0, radius: 2.0.into() },
                    ..Quad::default()
                },
                Color::TRANSPARENT,
            );

            // 2. Opacity stops (top track) & midpoints.
            for (i, st) in self.alpha_stops.iter().enumerate() {
                let sx = ramp.x + st.pos * ramp.width;
                let sel = self.selected_is_alpha && self.selected_index == i;
                let gray = (st.alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
                r.fill_quad(
                    Quad {
                        bounds: Rectangle { x: sx - 5.0, y: bounds.y + 2.0, width: 10.0, height: 11.0 },
                        border: Border {
                            color: if sel { self.tokens.accent } else { self.tokens.border },
                            width: if sel { 2.0 } else { 1.0 },
                            radius: 2.0.into(),
                        },
                        ..Quad::default()
                    },
                    Color::from_rgb8(gray, gray, gray),
                );
            }
            for i in 0..self.alpha_stops.len().saturating_sub(1) {
                let m_pos = self.alpha_stops[i].pos
                    + (self.alpha_stops[i + 1].pos - self.alpha_stops[i].pos) * self.alpha_stops[i].midpoint;
                let mx = ramp.x + m_pos * ramp.width;
                r.fill_quad(
                    Quad {
                        bounds: Rectangle { x: mx - 3.0, y: bounds.y + 5.0, width: 6.0, height: 6.0 },
                        border: Border { color: self.tokens.border, width: 1.0, radius: 3.0.into() },
                        ..Quad::default()
                    },
                    self.tokens.text_muted,
                );
            }

            // 3. Color stops (bottom track) & midpoints.
            let bot_y = ramp.y + ramp.height + 3.0;
            for (i, st) in self.stops.iter().enumerate() {
                let sx = ramp.x + st.pos * ramp.width;
                let sel = !self.selected_is_alpha && self.selected_index == i;
                r.fill_quad(
                    Quad {
                        bounds: Rectangle { x: sx - 5.5, y: bot_y, width: 11.0, height: 12.0 },
                        border: Border {
                            color: if sel { self.tokens.accent } else { self.tokens.border },
                            width: if sel { 2.0 } else { 1.0 },
                            radius: 2.0.into(),
                        },
                        ..Quad::default()
                    },
                    to_iced_color(Rgba8::rgb(st.rgba.r, st.rgba.g, st.rgba.b)),
                );
            }
            for i in 0..self.stops.len().saturating_sub(1) {
                let m_pos = self.stops[i].pos + (self.stops[i + 1].pos - self.stops[i].pos) * self.stops[i].midpoint;
                let mx = ramp.x + m_pos * ramp.width;
                r.fill_quad(
                    Quad {
                        bounds: Rectangle { x: mx - 3.0, y: bot_y + 3.0, width: 6.0, height: 6.0 },
                        border: Border { color: self.tokens.border, width: 1.0, radius: 3.0.into() },
                        ..Quad::default()
                    },
                    self.tokens.text_muted,
                );
            }
        });
    }
}

/// Renders the Pattern C Gradient Editor Dialog card (header + scrollable body + footer).
pub fn gradient_editor_dialog_card<'a>(
    tokens: ThemeTokens,
    spec: &'a GradientEditorSpec,
    max_height: Option<f32>,
) -> Element<'a, StudioEvent> {
    let header = row![
        text(spec.title.clone()).size(tokens.raw.font_size_md).color(tokens.text).wrapping(text::Wrapping::None),
        container(text("")).width(Length::Fill),
        button(vector_icon_widget(IconId::Close, 12.0, tokens.text_muted))
            .padding([4, 6])
            .style(move |_, status| tokens.button_style(status, ButtonVariant::Ghost, false))
            .on_press(StudioEvent::GradientEditorCancel),
    ]
    .align_y(Alignment::Center)
    .width(Length::Fill);

    // Compact preset strip (6 swatches per row).
    let mut preset_grid = column![].spacing(6).width(Length::Fill);
    for chunk in spec.presets.chunks(6) {
        let mut r = row![].spacing(6).width(Length::Fill);
        for p in chunk {
            let sw =
                gradient_swatch_widget(tokens, p.stops.clone(), spec.reverse, Length::Fill, 20.0, tokens.raw.radius_sm);
            let is_active = p.active;
            let btn = button(container(sw).padding(1).style(move |_| container::Style {
                border: Border {
                    color: if is_active { tokens.accent } else { Color::TRANSPARENT },
                    width: if is_active { 1.5 } else { 0.0 },
                    radius: tokens.raw.radius_sm.into(),
                },
                ..container::Style::default()
            }))
            .width(Length::FillPortion(1))
            .padding(0)
            .style(move |_, _| button::Style::default())
            .on_press(StudioEvent::GradientEditorLoadPreset(p.id.clone()));
            r = r.push(btn);
        }
        for _ in chunk.len()..6 {
            r = r.push(container(text("")).width(Length::FillPortion(1)));
        }
        preset_grid = preset_grid.push(r);
    }

    let ramp: Element<'a, StudioEvent> = Element::new(GradientRampWidget {
        tokens,
        stops: spec.stops.clone(),
        alpha_stops: spec.alpha_stops.clone(),
        preview_stops: spec.preview_stops.clone(),
        reverse: spec.reverse,
        selected_is_alpha: spec.selected_is_alpha,
        selected_index: spec.selected_index,
    });

    // Selected stop detail controls.
    let (sel_pos, sel_mid, sel_alpha) = if spec.selected_is_alpha {
        spec.alpha_stops.get(spec.selected_index).map_or((0.0, 0.5, 1.0), |s| (s.pos, s.midpoint, s.alpha))
    } else {
        spec.stops.get(spec.selected_index).map_or((0.0, 0.5, 1.0), |s| (s.pos, s.midpoint, 1.0))
    };
    let is_alpha = spec.selected_is_alpha;
    let idx = spec.selected_index;

    let mut details = column![].spacing(8).width(Length::Fill);
    if is_alpha {
        details = details.push(
            row![
                text(format!("{} {:.0}%", spec.opacity_label, sel_alpha * 100.0))
                    .size(tokens.raw.font_size_sm)
                    .color(tokens.text_muted)
                    .width(Length::Fixed(104.0)),
                slider(0.0_f32..=100.0_f32, (sel_alpha * 100.0).round(), |v| StudioEvent::GradientEditorSetAlpha(
                    v / 100.0
                ))
                .step(1.0_f32)
                .width(Length::Fill),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    } else {
        let sel_rgba = Rgba8::rgba(
            spec.selected_stop_rgba[0],
            spec.selected_stop_rgba[1],
            spec.selected_stop_rgba[2],
            spec.selected_stop_rgba[3],
        );
        let swatch_preview =
            container(text("")).width(Length::Fixed(34.0)).height(Length::Fixed(22.0)).style(move |_| {
                container::Style {
                    background: Some(to_iced_color(sel_rgba).into()),
                    border: Border { color: tokens.border, width: 1.0, radius: tokens.raw.radius_sm.into() },
                    ..container::Style::default()
                }
            });
        let main_swatch_btn = overlay_safe_tooltip(
            button(swatch_preview)
                .padding(1)
                .style(move |_, status| tokens.button_style(status, ButtonVariant::Secondary, false))
                .on_press(StudioEvent::GradientEditorOpenColorPicker),
            container(text(spec.pick_color_tooltip.clone()).size(tokens.raw.font_size_sm).color(tokens.text))
                .padding([3, 7])
                .style(move |_| tokens.panel_style()),
            tooltip::Position::Top,
            4.0,
        );
        let picker_icon_btn = overlay_safe_tooltip(
            button(container(vector_icon_widget(IconId::ColorPalette, 14.0, tokens.text)).center_x(24).center_y(24))
                .padding(0)
                .width(Length::Fixed(24.0))
                .height(Length::Fixed(24.0))
                .style(move |_, status| tokens.button_style(status, ButtonVariant::Ghost, false))
                .on_press(StudioEvent::GradientEditorOpenColorPicker),
            container(text(spec.pick_color_tooltip.clone()).size(tokens.raw.font_size_sm).color(tokens.text))
                .padding([3, 7])
                .style(move |_| tokens.panel_style()),
            tooltip::Position::Top,
            4.0,
        );

        let quick_palette = [
            Rgba8::rgb(0, 0, 0),
            Rgba8::rgb(255, 255, 255),
            Rgba8::rgb(235, 51, 73),
            Rgba8::rgb(244, 156, 44),
            Rgba8::rgb(245, 224, 71),
            Rgba8::rgb(48, 128, 240),
        ];
        let mut swatch_row = row![
            text(spec.color_label.clone())
                .size(tokens.raw.font_size_sm)
                .color(tokens.text_muted)
                .width(Length::Fixed(104.0)),
            main_swatch_btn,
            picker_icon_btn,
            text_input("#RRGGBB", &spec.hex_input)
                .on_input(StudioEvent::GradientEditorSetHex)
                .size(tokens.raw.font_size_sm)
                .padding([3, 6])
                .width(Length::Fixed(80.0))
                .style(move |_, status| tokens.input_style(status)),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        for c in quick_palette {
            swatch_row = swatch_row.push(
                button(container(text("")).width(Length::Fixed(16.0)).height(Length::Fixed(16.0)).style(move |_| {
                    container::Style {
                        background: Some(to_iced_color(c).into()),
                        border: Border { color: tokens.border, width: 1.0, radius: 3.0.into() },
                        ..container::Style::default()
                    }
                }))
                .padding(0)
                .style(move |_, _| button::Style::default())
                .on_press(StudioEvent::GradientEditorSetColor(c)),
            );
        }
        details = details.push(swatch_row);

        let mut source_row = row![
            text(spec.source_label.clone())
                .size(tokens.raw.font_size_sm)
                .color(tokens.text_muted)
                .width(Length::Fixed(104.0)),
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        for (src_id, src_label) in &spec.source_options {
            let active = spec.selected_stop_source == *src_id;
            let key = src_id.clone();
            source_row = source_row.push(
                button(text(src_label.clone()).size(tokens.raw.font_size_sm).wrapping(text::Wrapping::None))
                    .padding([3, 10])
                    .style(move |_, status| tokens.button_style(status, ButtonVariant::Secondary, active))
                    .on_press(StudioEvent::GradientEditorSetStopSource(key)),
            );
        }
        details = details.push(source_row);
    }

    details = details.push(
        row![
            text(format!("{} {:.0}%", spec.location_label, sel_pos * 100.0))
                .size(tokens.raw.font_size_sm)
                .color(tokens.text_muted)
                .width(Length::Fixed(104.0)),
            slider(0.0_f32..=100.0_f32, (sel_pos * 100.0).round(), move |v| StudioEvent::GradientEditorMoveStop {
                is_alpha,
                index: idx,
                pos: v / 100.0,
            })
            .step(1.0_f32)
            .width(Length::Fill),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    );

    details = details.push(
        row![
            text(format!("{} {:.0}%", spec.midpoint_label, sel_mid * 100.0))
                .size(tokens.raw.font_size_sm)
                .color(tokens.text_muted)
                .width(Length::Fixed(104.0)),
            slider(5.0_f32..=95.0_f32, (sel_mid * 100.0).round(), move |v| {
                StudioEvent::GradientEditorSetMidpoint { is_alpha, index: idx, midpoint: v / 100.0 }
            })
            .step(1.0_f32)
            .width(Length::Fill),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    );

    let del_btn = button(text(spec.delete_label.clone()).size(tokens.raw.font_size_sm).wrapping(text::Wrapping::None))
        .padding([4, 10])
        .style(move |_, status| tokens.button_style(status, ButtonVariant::Danger, false));
    let del_btn = if spec.can_delete_selected {
        del_btn.on_press(StudioEvent::GradientEditorDeleteStop { is_alpha, index: idx })
    } else {
        del_btn
    };

    let reverse_btn =
        button(text(spec.reverse_label.clone()).size(tokens.raw.font_size_sm).wrapping(text::Wrapping::None))
            .padding([4, 10])
            .style(move |_, status| tokens.button_style(status, ButtonVariant::Secondary, spec.reverse))
            .on_press(StudioEvent::GradientEditorToggleReverse);

    let save_row = row![
        text_input(&spec.preset_name_placeholder, &spec.preset_name)
            .on_input(StudioEvent::GradientEditorPresetName)
            .size(tokens.raw.font_size_sm)
            .padding([4, 8])
            .width(Length::Fill)
            .style(move |_, status| tokens.input_style(status)),
        button(text(spec.save_preset_label.clone()).size(tokens.raw.font_size_sm).wrapping(text::Wrapping::None))
            .padding([4, 10])
            .style(move |_, status| tokens.button_style(status, ButtonVariant::Secondary, false))
            .on_press(StudioEvent::GradientEditorSavePreset),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    let actions_row = row![reverse_btn, container(text("")).width(Length::Fill), del_btn]
        .spacing(6)
        .align_y(Alignment::Center)
        .width(Length::Fill);

    let body_content =
        column![preset_grid, divider(tokens), ramp, details, actions_row, save_row].spacing(10).width(Length::Fill);
    let body_scroll = scrollable(container(body_content).padding([4, 2]).width(Length::Fill))
        .height(Length::Shrink)
        .direction(scrollable::Direction::Vertical(scrollable::Scrollbar::new().width(6).scroller_width(4)));

    let footer = row![
        container(text("")).width(Length::Fill),
        button(text(spec.cancel_label.clone()).size(tokens.raw.font_size_sm).wrapping(text::Wrapping::None))
            .padding([6, 14])
            .style(move |_, status| tokens.button_style(status, ButtonVariant::Secondary, false))
            .on_press(StudioEvent::GradientEditorCancel),
        button(text(spec.ok_label.clone()).size(tokens.raw.font_size_sm).wrapping(text::Wrapping::None))
            .padding([6, 16])
            .style(move |_, status| tokens.button_style(status, ButtonVariant::Primary, false))
            .on_press(StudioEvent::GradientEditorConfirm),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .width(Length::Fill);

    let card =
        column![header, divider(tokens), body_scroll, divider(tokens), footer].spacing(8).width(Length::Fixed(460.0));
    let mut wrapped = container(card).padding(12).style(move |_| tokens.dialog_style());
    if let Some(mh) = max_height {
        wrapped = wrapped.max_height(mh.max(160.0));
    }
    wrapped.into()
}

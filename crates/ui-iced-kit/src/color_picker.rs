//! Shared `iced` HSV Color Picker & Studio Swatches widgets (`L5`, domain-agnostic).

use iced::advanced::image::{self, Handle, Image as RenderImage, Renderer as ImageRenderer};
use iced::advanced::layout::{self, Layout, Limits, Node};
use iced::advanced::renderer::{self, Quad, Renderer as CoreRenderer};
use iced::advanced::widget::tree::{self, Tree};
use iced::advanced::{Clipboard, Shell, Widget};
use iced::widget::{button, column, container, row, scrollable, slider, space, text, tooltip};
use iced::{
    Alignment, Background, Border, Color, Element, Length, Point, Radians, Rectangle, Shadow, Size, Theme, mouse,
};
use photon_cz_engine_ui::{ButtonVariant, IconId, Rgba8};
use photon_cz_ui_kit::{ColorPanelSpec, StudioChromeMetrics, SwatchesPanelSpec, hsv_to_rgb};

use crate::kit::icon_button_enabled;
use crate::pill::vector_icon_widget;
use crate::studio::StudioEvent;
use crate::theme::ThemeTokens;

fn rgba(c: Rgba8) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, c.a as f32 / 255.0)
}

#[derive(Clone, Copy)]
enum GradientField {
    SvBox { hue_deg: f32, sat: f32, val: f32, target_bg: bool },
    HueBar { hue_deg: f32, sat: f32, val: f32, target_bg: bool },
}

#[derive(Default)]
struct DragState {
    dragging: bool,
}

struct GradientWidget {
    field: GradientField,
    handle: Handle,
}

impl GradientWidget {
    fn sv_box(hue_deg: f32, sat: f32, val: f32, target_bg: bool) -> Self {
        let side = 48u32;
        let mut buf = Vec::with_capacity((side * side * 4) as usize);
        for y in 0..side {
            let v = 1.0 - (y as f32 / (side - 1) as f32);
            for x in 0..side {
                let s = x as f32 / (side - 1) as f32;
                let c = hsv_to_rgb(hue_deg, s, v, 255);
                buf.extend_from_slice(&[c.r, c.g, c.b, 255]);
            }
        }
        Self {
            field: GradientField::SvBox { hue_deg, sat, val, target_bg },
            handle: Handle::from_rgba(side, side, buf),
        }
    }

    fn hue_bar(hue_deg: f32, sat: f32, val: f32, target_bg: bool) -> Self {
        let width = 256u32;
        let mut buf = Vec::with_capacity((width * 4) as usize);
        for x in 0..width {
            let h = (x as f32 / width as f32) * 360.0;
            let c = hsv_to_rgb(h, 1.0, 1.0, 255);
            buf.extend_from_slice(&[c.r, c.g, c.b, 255]);
        }
        Self { field: GradientField::HueBar { hue_deg, sat, val, target_bg }, handle: Handle::from_rgba(width, 1, buf) }
    }

    fn emit_at(&self, local: Point, size: Size) -> StudioEvent {
        let u = (local.x / size.width.max(1.0)).clamp(0.0, 1.0);
        let v = 1.0 - (local.y / size.height.max(1.0)).clamp(0.0, 1.0);
        match self.field {
            GradientField::SvBox { hue_deg, target_bg, .. } => {
                let color = hsv_to_rgb(hue_deg, u, v, 255);
                StudioEvent::SetColorRgba { target_bg, color, hue_deg: Some(hue_deg) }
            }
            GradientField::HueBar { sat, val, target_bg, .. } => {
                let new_hue = (u * 359.9).clamp(0.0, 359.9);
                let color = hsv_to_rgb(new_hue, sat, val, 255);
                StudioEvent::SetColorRgba { target_bg, color, hue_deg: Some(new_hue) }
            }
        }
    }
}

impl<Renderer> Widget<StudioEvent, Theme, Renderer> for GradientWidget
where
    Renderer: ImageRenderer<Handle = Handle> + CoreRenderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<DragState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(DragState::default())
    }

    fn size(&self) -> Size<Length> {
        match self.field {
            GradientField::SvBox { .. } => Size::new(Length::Fill, Length::Fixed(64.0)),
            GradientField::HueBar { .. } => Size::new(Length::Fill, Length::Fixed(14.0)),
        }
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, limits: &Limits) -> Node {
        let h = match self.field {
            GradientField::SvBox { .. } => Length::Fixed(64.0),
            GradientField::HueBar { .. } => Length::Fixed(14.0),
        };
        layout::atomic(limits, Length::Fill, h)
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        renderer.draw_image(
            RenderImage {
                handle: self.handle.clone(),
                border_radius: 2.0.into(),
                filter_method: image::FilterMethod::Linear,
                rotation: Radians(0.0),
                opacity: 1.0,
                snap: true,
            },
            bounds,
            clip,
        );

        match self.field {
            GradientField::SvBox { sat, val, .. } => {
                let px = bounds.x + sat.clamp(0.0, 1.0) * bounds.width;
                let py = bounds.y + (1.0 - val.clamp(0.0, 1.0)) * bounds.height;
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(Point::new(px - 5.0, py - 5.0), Size::new(10.0, 10.0)),
                        border: Border { color: Color::WHITE, width: 1.5, radius: 5.0.into() },
                        shadow: Shadow::default(),
                        snap: true,
                    },
                    Color::from_rgba(0.0, 0.0, 0.0, 0.25),
                );
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(Point::new(px - 6.0, py - 6.0), Size::new(12.0, 12.0)),
                        border: Border { color: Color::from_rgba(0.0, 0.0, 0.0, 0.75), width: 1.0, radius: 6.0.into() },
                        shadow: Shadow::default(),
                        snap: true,
                    },
                    Color::TRANSPARENT,
                );
            }
            GradientField::HueBar { hue_deg, .. } => {
                let hx = bounds.x + (hue_deg.rem_euclid(360.0) / 360.0) * bounds.width;
                renderer.fill_quad(
                    Quad {
                        bounds: Rectangle::new(
                            Point::new(hx - 2.0, bounds.y - 1.0),
                            Size::new(4.0, bounds.height + 2.0),
                        ),
                        border: Border { color: Color::WHITE, width: 1.5, radius: 1.0.into() },
                        shadow: Shadow::default(),
                        snap: true,
                    },
                    Color::from_rgba(0.0, 0.0, 0.0, 0.45),
                );
            }
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) { mouse::Interaction::Crosshair } else { mouse::Interaction::default() }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &iced::Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, StudioEvent>,
        _viewport: &Rectangle,
    ) {
        let iced::Event::Mouse(mouse_ev) = event else {
            return;
        };
        let bounds = layout.bounds();
        let state = tree.state.downcast_mut::<DragState>();

        match mouse_ev {
            mouse::Event::ButtonPressed(mouse::Button::Left) => {
                if let Some(local) = cursor.position_in(bounds) {
                    state.dragging = true;
                    shell.publish(self.emit_at(local, bounds.size()));
                    shell.capture_event();
                }
            }
            mouse::Event::CursorMoved { .. } if state.dragging => {
                if let Some(abs) = cursor.position() {
                    let local = Point::new(abs.x - bounds.x, abs.y - bounds.y);
                    shell.publish(self.emit_at(local, bounds.size()));
                    shell.capture_event();
                }
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) if state.dragging => {
                state.dragging = false;
                shell.capture_event();
            }
            _ => {}
        }
    }
}

impl<'a> From<GradientWidget> for Element<'a, StudioEvent> {
    fn from(w: GradientWidget) -> Self {
        Element::new(w)
    }
}

/// Renders an interactive HSV square + Hue bar + RGB sliders panel for the Right Sidebar.
pub fn color_panel_body<'a>(tokens: ThemeTokens, spec: &'a ColorPanelSpec) -> Element<'a, StudioEvent> {
    let fg = spec.fg_color;
    let bg = spec.bg_color;
    let target_bg = spec.target_bg;
    let active = if target_bg { bg } else { fg };
    let hue = spec.hue_deg;

    let fg_border = if !target_bg { tokens.accent } else { tokens.border };
    let fg_bw = if !target_bg { 2.0 } else { 1.0 };
    let bg_border = if target_bg { tokens.accent } else { tokens.border };
    let bg_bw = if target_bg { 2.0 } else { 1.0 };
    let tip_pad = StudioChromeMetrics::default().tooltip_padding;

    let fg_chip = tooltip(
        button(space())
            .width(Length::Fixed(22.0))
            .height(Length::Fixed(18.0))
            .padding(0)
            .style(move |_, _| button::Style {
                background: Some(Background::Color(rgba(fg))),
                text_color: Color::TRANSPARENT,
                border: Border { color: fg_border, width: fg_bw, radius: 2.0.into() },
                shadow: Shadow::default(),
                snap: true,
            })
            .on_press(StudioEvent::OpenColorPicker { target_bg: false }),
        container(text(spec.fg_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text))
            .padding(tip_pad)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Top,
    );
    let bg_chip = tooltip(
        button(space())
            .width(Length::Fixed(20.0))
            .height(Length::Fixed(16.0))
            .padding(0)
            .style(move |_, _| button::Style {
                background: Some(Background::Color(rgba(bg))),
                text_color: Color::TRANSPARENT,
                border: Border { color: bg_border, width: bg_bw, radius: 2.0.into() },
                shadow: Shadow::default(),
                snap: true,
            })
            .on_press(StudioEvent::OpenColorPicker { target_bg: true }),
        container(text(spec.bg_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text))
            .padding(tip_pad)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Top,
    );

    let swap_btn = tooltip(
        icon_button_enabled(tokens, IconId::Swap, ButtonVariant::Ghost, true, StudioEvent::SwapColors),
        container(text(spec.swap_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text))
            .padding(tip_pad)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Top,
    );

    let header_bar = row![
        fg_chip,
        swap_btn,
        bg_chip,
        space::horizontal(),
        text(spec.hex_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    let r_row =
        rgb_slider_row(tokens, "R", active.r, target_bg, move |r| Rgba8::rgba(r, active.g, active.b, active.a), hue);
    let g_row =
        rgb_slider_row(tokens, "G", active.g, target_bg, move |g| Rgba8::rgba(active.r, g, active.b, active.a), hue);
    let b_row =
        rgb_slider_row(tokens, "B", active.b, target_bg, move |b| Rgba8::rgba(active.r, active.g, b, active.a), hue);

    let content = column![
        Element::from(GradientWidget::sv_box(spec.hue_deg, spec.sat, spec.val, target_bg)),
        Element::from(GradientWidget::hue_bar(spec.hue_deg, spec.sat, spec.val, target_bg)),
        header_bar,
        r_row,
        g_row,
        b_row,
    ]
    .spacing(5)
    .padding(iced::Padding { top: 8.0, right: 12.0, bottom: 8.0, left: 8.0 })
    .width(Length::Fill);

    container(content).width(Length::Fill).height(Length::Fill).into()
}

fn rgb_slider_row<'a>(
    tokens: ThemeTokens,
    label: &'static str,
    val: u8,
    target_bg: bool,
    build: impl Fn(u8) -> Rgba8 + 'a,
    hue: f32,
) -> Element<'a, StudioEvent> {
    let s = slider(0..=255, val, move |next| StudioEvent::SetColorRgba {
        target_bg,
        color: build(next),
        hue_deg: Some(hue),
    })
    .step(1u8)
    .width(Length::Fill);
    row![
        text(label).size(11.0).color(tokens.text_muted).width(Length::Fixed(14.0)),
        s,
        text(val.to_string()).size(11.0).color(tokens.text).width(Length::Fixed(26.0)),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .into()
}

/// Renders an interactive Studio Swatches grid + `+ Save FG` toolbar button.
pub fn swatches_panel_body<'a>(tokens: ThemeTokens, spec: &'a SwatchesPanelSpec) -> Element<'a, StudioEvent> {
    let fg = spec.active_fg;
    let preview =
        container(space()).width(Length::Fixed(18.0)).height(Length::Fixed(16.0)).style(move |_| container::Style {
            background: Some(Background::Color(rgba(fg))),
            border: Border { color: tokens.border, width: 1.0, radius: 2.0.into() },
            ..container::Style::default()
        });
    let tip_pad = StudioChromeMetrics::default().tooltip_padding;
    let add_btn = tooltip(
        button(
            row![
                vector_icon_widget(IconId::NewFile, 12.0, tokens.text),
                text(spec.add_current_label.clone()).size(tokens.raw.font_size_sm),
            ]
            .spacing(5)
            .align_y(Alignment::Center),
        )
        .padding(tokens.raw.chip_padding())
        .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, false))
        .on_press(StudioEvent::AddSwatch),
        container(text(spec.add_current_label.clone()).size(tokens.raw.font_size_sm).color(tokens.text))
            .padding(tip_pad)
            .style(move |_| tokens.panel_style()),
        tooltip::Position::Top,
    );

    let head = row![preview, space::horizontal(), add_btn].spacing(6).align_y(Alignment::Center);

    let mut grid = column![].spacing(4);
    for chunk in spec.swatches.chunks(7) {
        let mut r = row![].spacing(4);
        for item in chunk {
            let c = item.color;
            let active = c == spec.active_fg;
            let border_color = if active { tokens.accent } else { tokens.border };
            let border_w = if active { 2.0 } else { 1.0 };
            let chip = tooltip(
                button(space())
                    .width(Length::Fixed(24.0))
                    .height(Length::Fixed(20.0))
                    .padding(0)
                    .style(move |_, _| button::Style {
                        background: Some(Background::Color(rgba(c))),
                        text_color: Color::TRANSPARENT,
                        border: Border { color: border_color, width: border_w, radius: 2.0.into() },
                        shadow: Shadow::default(),
                        snap: true,
                    })
                    .on_press(StudioEvent::SelectSwatch(c)),
                container(text(item.name.clone()).size(11.0).color(tokens.text))
                    .padding(tip_pad)
                    .style(move |_| tokens.panel_style()),
                tooltip::Position::Top,
            );
            r = r.push(chip);
        }
        grid = grid.push(r);
    }

    let body = column![head, scrollable(grid).width(Length::Fill).height(Length::Fill)]
        .spacing(6)
        .padding(iced::Padding { top: 8.0, right: 12.0, bottom: 8.0, left: 8.0 })
        .width(Length::Fill)
        .height(Length::Fill);

    body.into()
}

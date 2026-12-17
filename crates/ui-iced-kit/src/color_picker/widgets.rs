//! Shared interactive color gradient widgets (`L5`).

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use iced::advanced::image::{self, Handle, Image as RenderImage, Renderer as ImageRenderer};
use iced::advanced::layout::{self, Layout, Limits, Node};
use iced::advanced::renderer::{self, Quad, Renderer as CoreRenderer};
use iced::advanced::widget::tree::{self, Tree};
use iced::advanced::{Clipboard, Shell, Widget};
use iced::{Border, Color, Element, Length, Point, Radians, Rectangle, Shadow, Size, Theme, mouse};
use photon_painter_engine_ui::Rgba8;
use photon_painter_ui_kit::hsv_to_rgb;

use crate::studio::StudioEvent;

/// Destination a gradient widget writes its picked color to.
#[derive(Clone, Copy)]
pub enum GradientTarget {
    /// Right-sidebar quick picker: commits directly to FG/BG.
    Sidebar { target_bg: bool },
    /// Full color picker dialog: updates the pending dialog color only.
    Picker,
}

impl GradientTarget {
    pub(super) fn emit_color(self, color: Rgba8, hue_deg: f32) -> StudioEvent {
        self.emit(color, hue_deg)
    }

    fn emit(self, color: Rgba8, hue_deg: f32) -> StudioEvent {
        match self {
            Self::Sidebar { target_bg } => StudioEvent::SetColorRgba { target_bg, color, hue_deg: Some(hue_deg) },
            Self::Picker => StudioEvent::SetPickerRgba { color, hue_deg: Some(hue_deg) },
        }
    }
}

#[derive(Clone, Copy)]
enum GradientField {
    SvBox { hue_deg: f32, sat: f32, val: f32, target: GradientTarget },
    HueBar { hue_deg: f32, sat: f32, val: f32, target: GradientTarget },
}

#[derive(Default)]
struct DragState {
    dragging: bool,
}

struct GradientWidget {
    field: GradientField,
    handle: Handle,
    height: f32,
}

const SV_SIDE: u32 = 48;
const HUE_WIDTH: u32 = 256;

fn sv_handle(hue_deg: f32) -> Handle {
    static CACHE: OnceLock<Mutex<HashMap<u16, Handle>>> = OnceLock::new();
    let key = ((hue_deg.rem_euclid(360.0) * 2.0).round() as u16) % 720;
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock()
        && let Some(handle) = map.get(&key)
    {
        return handle.clone();
    }
    let mut buf = Vec::with_capacity((SV_SIDE * SV_SIDE * 4) as usize);
    for y in 0..SV_SIDE {
        let v = 1.0 - (y as f32 / (SV_SIDE - 1) as f32);
        for x in 0..SV_SIDE {
            let s = x as f32 / (SV_SIDE - 1) as f32;
            let c = hsv_to_rgb(key as f32 * 0.5, s, v, 255);
            buf.extend_from_slice(&[c.r, c.g, c.b, 255]);
        }
    }
    let handle = Handle::from_rgba(SV_SIDE, SV_SIDE, buf);
    if let Ok(mut map) = cache.lock() {
        map.insert(key, handle.clone());
    }
    handle
}

fn hue_bar_handle() -> Handle {
    static CACHE: OnceLock<Handle> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let mut buf = Vec::with_capacity((HUE_WIDTH * 4) as usize);
            for x in 0..HUE_WIDTH {
                let h = (x as f32 / HUE_WIDTH as f32) * 360.0;
                let c = hsv_to_rgb(h, 1.0, 1.0, 255);
                buf.extend_from_slice(&[c.r, c.g, c.b, 255]);
            }
            Handle::from_rgba(HUE_WIDTH, 1, buf)
        })
        .clone()
}

impl GradientWidget {
    fn sv_box(hue_deg: f32, sat: f32, val: f32, target: GradientTarget, height: f32) -> Self {
        Self { field: GradientField::SvBox { hue_deg, sat, val, target }, handle: sv_handle(hue_deg), height }
    }

    fn hue_bar(hue_deg: f32, sat: f32, val: f32, target: GradientTarget) -> Self {
        Self { field: GradientField::HueBar { hue_deg, sat, val, target }, handle: hue_bar_handle(), height: 14.0 }
    }

    fn emit_at(&self, local: Point, size: Size) -> StudioEvent {
        let u = (local.x / size.width.max(1.0)).clamp(0.0, 1.0);
        let v = 1.0 - (local.y / size.height.max(1.0)).clamp(0.0, 1.0);
        match self.field {
            GradientField::SvBox { hue_deg, target, .. } => target.emit(hsv_to_rgb(hue_deg, u, v, 255), hue_deg),
            GradientField::HueBar { sat, val, target, .. } => {
                let new_hue = (u * 359.9).clamp(0.0, 359.9);
                target.emit(hsv_to_rgb(new_hue, sat, val, 255), new_hue)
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
        Size::new(Length::Fill, Length::Fixed(self.height))
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, limits: &Limits) -> Node {
        layout::atomic(limits, Length::Fill, Length::Fixed(self.height))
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

        let overlay_clip = Rectangle {
            x: bounds.x - 6.0,
            y: bounds.y - 6.0,
            width: bounds.width + 12.0,
            height: bounds.height + 12.0,
        }
        .intersection(viewport)
        .unwrap_or(clip);

        renderer.with_layer(overlay_clip, |renderer| match self.field {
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
        });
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
        let bounds = layout.bounds();
        let state = tree.state.downcast_mut::<DragState>();

        match event {
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(local) = cursor.position_in(bounds) {
                    state.dragging = true;
                    shell.publish(self.emit_at(local, bounds.size()));
                    shell.capture_event();
                }
            }
            iced::Event::Touch(iced::touch::Event::FingerPressed { position, .. }) => {
                if bounds.contains(*position) {
                    state.dragging = true;
                    let local = Point::new(position.x - bounds.x, position.y - bounds.y);
                    shell.publish(self.emit_at(local, bounds.size()));
                    shell.capture_event();
                }
            }
            iced::Event::Mouse(mouse::Event::CursorMoved { .. }) if state.dragging => {
                if let Some(abs) = cursor.position() {
                    let local = Point::new(abs.x - bounds.x, abs.y - bounds.y);
                    shell.publish(self.emit_at(local, bounds.size()));
                    shell.capture_event();
                }
            }
            iced::Event::Touch(iced::touch::Event::FingerMoved { position, .. }) if state.dragging => {
                let local = Point::new(position.x - bounds.x, position.y - bounds.y);
                shell.publish(self.emit_at(local, bounds.size()));
                shell.capture_event();
            }
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | iced::Event::Touch(iced::touch::Event::FingerLifted { .. } | iced::touch::Event::FingerLost { .. })
                if state.dragging =>
            {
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

/// Shared saturation/value square widget for the sidebar panel and full picker dialog.
pub fn sv_box(hue_deg: f32, sat: f32, val: f32, target: GradientTarget, height: f32) -> Element<'static, StudioEvent> {
    GradientWidget::sv_box(hue_deg, sat, val, target, height).into()
}

/// Shared hue strip widget for the sidebar panel and full picker dialog.
pub fn hue_bar(hue_deg: f32, sat: f32, val: f32, target: GradientTarget) -> Element<'static, StudioEvent> {
    GradientWidget::hue_bar(hue_deg, sat, val, target).into()
}

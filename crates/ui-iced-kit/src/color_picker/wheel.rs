//! Krita-style interactive HSV Color Wheel (Hue Ring + Inner SV Square + Gamut Mask) (`L5`).

use std::collections::HashMap;
use std::f32::consts::PI;
use std::sync::{Mutex, OnceLock};

use iced::advanced::image::{self, Handle, Image as RenderImage, Renderer as ImageRenderer};
use iced::advanced::layout::{self, Layout, Limits, Node};
use iced::advanced::renderer::{self, Quad, Renderer as CoreRenderer};
use iced::advanced::widget::tree::{self, Tree};
use iced::advanced::{Clipboard, Shell, Widget};
use iced::{Border, Color, Element, Length, Point, Radians, Rectangle, Shadow, Size, Theme, mouse};
use photon_painter_ui_kit::{GamutMaskPreset, hsv_to_rgb};

use crate::studio::StudioEvent;

use super::widgets::GradientTarget;

const WHEEL_TEX_SIZE: u32 = 160;
const RING_OUTER_FRAC: f32 = 0.48;
const RING_INNER_FRAC: f32 = 0.355;
/// Half-side of the inner SV square inscribed inside the inner circle with a small visual gap.
const INNER_SQ_HALF_FRAC: f32 = 0.232;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum DragZone {
    #[default]
    None,
    Ring,
    Square,
}

#[derive(Default)]
struct WheelDragState {
    zone: DragZone,
}

struct ColorWheelWidget {
    hue_deg: f32,
    sat: f32,
    val: f32,
    gamut_mask: GamutMaskPreset,
    target: GradientTarget,
    handle: Handle,
    diameter: f32,
}

fn wheel_handle(hue_deg: f32, gamut_mask: GamutMaskPreset) -> Handle {
    static CACHE: OnceLock<Mutex<HashMap<(u16, GamutMaskPreset), Handle>>> = OnceLock::new();
    let hue_key = ((hue_deg.rem_euclid(360.0)).round() as u16) % 360;
    let key = (hue_key, gamut_mask);
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock()
        && let Some(h) = map.get(&key)
    {
        return h.clone();
    }
    let handle = rasterize_wheel_texture(f32::from(hue_key), gamut_mask);
    if let Ok(mut map) = cache.lock() {
        if map.len() > 256 {
            map.clear();
        }
        map.insert(key, handle.clone());
    }
    handle
}

fn rasterize_wheel_texture(hue_deg: f32, gamut_mask: GamutMaskPreset) -> Handle {
    let n = WHEEL_TEX_SIZE as usize;
    let mut buf = vec![0u8; n * n * 4];
    let center = (n as f32 - 1.0) * 0.5;
    let inv_size = 1.0 / n as f32;
    let r_out = RING_OUTER_FRAC;
    let r_in = RING_INNER_FRAC;
    let sq_half = INNER_SQ_HALF_FRAC;
    let aa = inv_size * 1.15;

    for py in 0..n {
        let ny = (py as f32 - center) * inv_size;
        for px in 0..n {
            let nx = (px as f32 - center) * inv_size;
            let idx = (py * n + px) * 4;
            let dist = (nx * nx + ny * ny).sqrt();

            // 1. Outer Hue Ring (anti-aliased edges + gamut mask dimming outside allowed arcs)
            if dist >= r_in - aa && dist <= r_out + aa {
                let outer_cov = ((r_out - dist) / aa + 0.5).clamp(0.0, 1.0);
                let inner_cov = ((dist - r_in) / aa + 0.5).clamp(0.0, 1.0);
                let alpha = (outer_cov * inner_cov * 255.0).round().clamp(0.0, 255.0) as u8;
                if alpha > 0 {
                    let angle_deg = ny.atan2(nx).to_degrees().rem_euclid(360.0);
                    let in_gamut = gamut_mask.allows_hue(angle_deg);
                    let (s, v) = if in_gamut { (1.0, 1.0) } else { (0.22, 0.32) };
                    let c = hsv_to_rgb(angle_deg, s, v, alpha);
                    buf[idx] = c.r;
                    buf[idx + 1] = c.g;
                    buf[idx + 2] = c.b;
                    buf[idx + 3] = c.a;
                    continue;
                }
            }

            // 2. Inner Saturation × Value Square
            if nx.abs() <= sq_half && ny.abs() <= sq_half {
                let s = ((nx + sq_half) / (2.0 * sq_half)).clamp(0.0, 1.0);
                let v = (1.0 - (ny + sq_half) / (2.0 * sq_half)).clamp(0.0, 1.0);
                let c = hsv_to_rgb(hue_deg, s, v, 255);
                buf[idx] = c.r;
                buf[idx + 1] = c.g;
                buf[idx + 2] = c.b;
                buf[idx + 3] = 255;
            }
        }
    }
    Handle::from_rgba(WHEEL_TEX_SIZE, WHEEL_TEX_SIZE, buf)
}

impl ColorWheelWidget {
    fn square_bounds(bounds: Rectangle) -> Rectangle {
        let side = bounds.width.min(bounds.height).max(1.0);
        let x = bounds.x + (bounds.width - side) * 0.5;
        let y = bounds.y + (bounds.height - side) * 0.5;
        Rectangle { x, y, width: side, height: side }
    }

    fn hit_zone(local_pos: Point, wheel_rect: Rectangle) -> DragZone {
        let cx = wheel_rect.x + wheel_rect.width * 0.5;
        let cy = wheel_rect.y + wheel_rect.height * 0.5;
        let side = wheel_rect.width.max(1.0);
        let nx = (local_pos.x - cx) / side;
        let ny = (local_pos.y - cy) / side;
        let dist = (nx * nx + ny * ny).sqrt();
        if (RING_INNER_FRAC - 0.02..=RING_OUTER_FRAC + 0.03).contains(&dist) {
            DragZone::Ring
        } else if nx.abs() <= INNER_SQ_HALF_FRAC + 0.02 && ny.abs() <= INNER_SQ_HALF_FRAC + 0.02 {
            DragZone::Square
        } else {
            DragZone::None
        }
    }

    fn emit_for_zone(&self, zone: DragZone, pos: Point, wheel_rect: Rectangle) -> Option<StudioEvent> {
        let cx = wheel_rect.x + wheel_rect.width * 0.5;
        let cy = wheel_rect.y + wheel_rect.height * 0.5;
        let side = wheel_rect.width.max(1.0);
        let nx = (pos.x - cx) / side;
        let ny = (pos.y - cy) / side;
        match zone {
            DragZone::Ring => {
                let raw_hue = ny.atan2(nx).to_degrees().rem_euclid(360.0);
                let hue = self.gamut_mask.clamp_hue(raw_hue);
                let col = hsv_to_rgb(hue, self.sat, self.val, 255);
                Some(self.target.emit_color(col, hue))
            }
            DragZone::Square => {
                let s = ((nx + INNER_SQ_HALF_FRAC) / (2.0 * INNER_SQ_HALF_FRAC)).clamp(0.0, 1.0);
                let v = (1.0 - (ny + INNER_SQ_HALF_FRAC) / (2.0 * INNER_SQ_HALF_FRAC)).clamp(0.0, 1.0);
                let hue = self.gamut_mask.clamp_hue(self.hue_deg);
                let col = hsv_to_rgb(hue, s, v, 255);
                Some(self.target.emit_color(col, hue))
            }
            DragZone::None => None,
        }
    }
}

impl<Renderer> Widget<StudioEvent, Theme, Renderer> for ColorWheelWidget
where
    Renderer: ImageRenderer<Handle = Handle> + CoreRenderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<WheelDragState>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(WheelDragState::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(self.diameter))
    }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &Renderer, limits: &Limits) -> Node {
        layout::atomic(limits, Length::Fill, Length::Fixed(self.diameter))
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
        let wheel_rect = Self::square_bounds(bounds);
        renderer.draw_image(
            RenderImage {
                handle: self.handle.clone(),
                border_radius: 0.0.into(),
                filter_method: image::FilterMethod::Linear,
                rotation: Radians(0.0),
                opacity: 1.0,
                snap: true,
            },
            wheel_rect,
            clip,
        );

        let cx = wheel_rect.x + wheel_rect.width * 0.5;
        let cy = wheel_rect.y + wheel_rect.height * 0.5;
        let side = wheel_rect.width;

        // Hue Ring reticle
        let rad = self.hue_deg.rem_euclid(360.0) * (PI / 180.0);
        let r_mid = (RING_OUTER_FRAC + RING_INNER_FRAC) * 0.5 * side;
        let hx = cx + rad.cos() * r_mid;
        let hy = cy + rad.sin() * r_mid;
        let ring_col = hsv_to_rgb(self.hue_deg, 1.0, 1.0, 255);
        draw_reticle(renderer, hx, hy, 5.5, Color::from_rgba8(ring_col.r, ring_col.g, ring_col.b, 1.0));

        // Inner SV Square reticle
        let sq_side = 2.0 * INNER_SQ_HALF_FRAC * side;
        let sq_x0 = cx - INNER_SQ_HALF_FRAC * side;
        let sq_y0 = cy - INNER_SQ_HALF_FRAC * side;
        let sx = sq_x0 + self.sat.clamp(0.0, 1.0) * sq_side;
        let sy = sq_y0 + (1.0 - self.val.clamp(0.0, 1.0)) * sq_side;
        let sv_col = hsv_to_rgb(self.hue_deg, self.sat, self.val, 255);
        draw_reticle(renderer, sx, sy, 5.0, Color::from_rgba8(sv_col.r, sv_col.g, sv_col.b, 1.0));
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
        let state = tree.state.downcast_mut::<WheelDragState>();
        let wheel_rect = Self::square_bounds(layout.bounds());
        match event {
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position() {
                    let zone = Self::hit_zone(pos, wheel_rect);
                    if zone != DragZone::None {
                        state.zone = zone;
                        if let Some(msg) = self.emit_for_zone(zone, pos, wheel_rect) {
                            shell.publish(msg);
                        }
                        shell.capture_event();
                    }
                }
            }
            iced::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if state.zone != DragZone::None
                    && let Some(pos) = cursor.position()
                    && let Some(msg) = self.emit_for_zone(state.zone, pos, wheel_rect)
                {
                    shell.publish(msg);
                    shell.capture_event();
                }
            }
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if state.zone != DragZone::None => {
                state.zone = DragZone::None;
                shell.capture_event();
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<WheelDragState>();
        if state.zone != DragZone::None {
            return mouse::Interaction::Crosshair;
        }
        if let Some(pos) = cursor.position()
            && Self::hit_zone(pos, Self::square_bounds(layout.bounds())) != DragZone::None
        {
            return mouse::Interaction::Crosshair;
        }
        mouse::Interaction::None
    }
}

fn draw_reticle<Renderer: CoreRenderer>(renderer: &mut Renderer, cx: f32, cy: f32, r: f32, fill: Color) {
    // High-contrast outer dark halo + white ring + active color core
    let outer = r + 2.0;
    renderer.fill_quad(
        Quad {
            bounds: Rectangle { x: cx - outer, y: cy - outer, width: outer * 2.0, height: outer * 2.0 },
            border: Border { color: Color::from_rgba(0.0, 0.0, 0.0, 0.92), width: 1.5, radius: outer.into() },
            shadow: Shadow::default(),
            snap: true,
        },
        Color::from_rgba(0.0, 0.0, 0.0, 0.88),
    );
    renderer.fill_quad(
        Quad {
            bounds: Rectangle { x: cx - r, y: cy - r, width: r * 2.0, height: r * 2.0 },
            border: Border { color: Color::WHITE, width: 1.5, radius: r.into() },
            shadow: Shadow::default(),
            snap: true,
        },
        Color::WHITE,
    );
    let inner = (r - 2.0).max(2.0);
    renderer.fill_quad(
        Quad {
            bounds: Rectangle { x: cx - inner, y: cy - inner, width: inner * 2.0, height: inner * 2.0 },
            border: Border { color: Color::TRANSPARENT, width: 0.0, radius: inner.into() },
            shadow: Shadow::default(),
            snap: true,
        },
        fill,
    );
}

/// Interactive Krita-style HSV Color Wheel widget with Hue Ring, inner SV Square, and Gamut Mask.
pub fn color_wheel<'a>(
    hue_deg: f32,
    sat: f32,
    val: f32,
    gamut_mask: GamutMaskPreset,
    target: GradientTarget,
    diameter: f32,
) -> Element<'a, StudioEvent> {
    Element::new(ColorWheelWidget {
        hue_deg,
        sat,
        val,
        gamut_mask,
        target,
        handle: wheel_handle(hue_deg, gamut_mask),
        diameter,
    })
}

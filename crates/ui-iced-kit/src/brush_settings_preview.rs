//! Pure deterministic geometry and `iced::canvas` program for the live brush stroke preview.
//!
//! Kept separate from [`crate::brush_settings`] so the panel file stays focused and small.

use iced::widget::canvas;
use iced::{Color, Element, Length, Point, Rectangle, Theme, mouse};
use photon_painter_ui_kit::BrushDynamicsUiSpec;

const PREVIEW_HEIGHT_PX: f32 = 60.0;
const INSET_PX: f32 = 4.0;
const WAVE_CYCLES: f32 = 1.35;
const WAVE_AMPLITUDE_PX: f32 = 10.0;
const RINGS: usize = 3;
const MAX_DABS: usize = 220;

/// Bound the drawing cost by reducing sample density, never the path length.
fn preview_progress(width: f32, step: f32) -> impl Iterator<Item = f32> {
    let intervals = ((width / step).ceil() as usize).clamp(1, MAX_DABS - 1);
    (0..=intervals).map(move |i| i as f32 / intervals as f32)
}

struct DabStyle {
    shape: &'static str,
    hardness: f32,
    roundness: f32,
    angle: f32,
    alpha: f32,
    size_factor: f32,
}

struct StrokeProgram {
    dynamics: BrushDynamicsUiSpec,
    color: Color,
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(crate) fn hash01(index: usize, salt: u32) -> f32 {
    let mut x = (index as u32).wrapping_mul(0x9E37_79B9) ^ salt.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 13;
    x = x.wrapping_mul(0xC2B2_AE35);
    x ^= x >> 16;
    (x as f32) / (u32::MAX as f32)
}

/// Smoothly pinches both ends from `taper_tip_size_pct` up to full width.
pub(crate) fn taper_envelope(progress: f32, d: &BrushDynamicsUiSpec) -> f32 {
    let tip = (d.taper_tip_size_pct / 100.0).clamp(0.02, 1.0);
    let start = (d.taper_start / 200.0).clamp(0.0, 1.0) * 0.45;
    let end = (d.taper_end / 200.0).clamp(0.0, 1.0) * 0.45;
    let at_start = if start <= 0.0 { 1.0 } else { tip + (1.0 - tip) * smoothstep(progress / start) };
    let at_end = if end <= 0.0 { 1.0 } else { tip + (1.0 - tip) * smoothstep((1.0 - progress) / end) };
    at_start.min(at_end)
}

fn base_radius(size: f32) -> f32 {
    (2.0 + size.max(1.0).sqrt() * 0.85).clamp(2.0, 11.0)
}

fn tip_id(shape: &str) -> &'static str {
    match shape {
        "square" | "block" | "bristle" => "square",
        "soft_star" | "star" => "soft_star",
        _ => "round",
    }
}

fn dab_style(d: &BrushDynamicsUiSpec, index: usize, envelope: f32) -> DabStyle {
    let size_jitter = (d.size_jitter / 100.0).clamp(0.0, 1.0);
    let round_jitter = (d.roundness_jitter / 100.0).clamp(0.0, 1.0);
    let opacity_jitter = (d.opacity_jitter / 100.0).clamp(0.0, 1.0);
    let angle_jitter = (d.angle_jitter / 100.0).clamp(0.0, 1.0);
    let roundness = (d.roundness_pct / 100.0).clamp(0.15, 1.0) * (1.0 - round_jitter * hash01(index, 7) * 0.6);
    let fade = if d.taper_opacity { envelope } else { 1.0 };
    DabStyle {
        shape: tip_id(&d.tip_shape),
        hardness: (d.hardness / 100.0).clamp(0.1, 1.0),
        roundness: roundness.clamp(0.12, 1.0),
        angle: d.angle_deg.to_radians() + (hash01(index, 3) - 0.5) * angle_jitter * 1.6,
        alpha: (d.opacity / 100.0).clamp(0.1, 1.0) * fade * (1.0 - opacity_jitter * hash01(index, 5) * 0.55),
        size_factor: (1.0 + (hash01(index, 1) - 0.5) * 2.0 * size_jitter).clamp(0.3, 1.9) * envelope,
    }
}

fn stroke_angle(progress: f32, d: &BrushDynamicsUiSpec) -> f32 {
    if !d.follow_direction {
        return d.angle_deg.to_radians();
    }
    let phase = progress * WAVE_CYCLES * std::f32::consts::TAU;
    (WAVE_CYCLES * std::f32::consts::TAU * phase.cos()).atan2(1.0)
}

fn stroke_center(bounds: Rectangle, progress: f32, d: &BrushDynamicsUiSpec, index: usize, sub: usize) -> Point {
    let width = (bounds.width - INSET_PX * 2.0).max(8.0);
    let amp = WAVE_AMPLITUDE_PX.min(bounds.height * 0.26);
    let scatter = (d.scatter / 100.0).clamp(0.0, 1.0) * 8.0;
    let seed = index.saturating_mul(16).saturating_add(sub);
    let x = INSET_PX + progress * width + (hash01(seed, 11) - 0.5) * scatter * 0.3;
    let y = bounds.height * 0.5
        + (progress * WAVE_CYCLES * std::f32::consts::TAU).sin() * amp
        + (hash01(seed, 12) - 0.5) * scatter;
    Point::new(x, y.clamp(2.0, bounds.height - 2.0))
}

fn draw_dab(frame: &mut canvas::Frame, center: Point, radius: f32, style: &DabStyle, color: Color) {
    for index in 0..RINGS {
        let t = index as f32 / (RINGS - 1) as f32;
        let fraction = 1.0 - (1.0 - style.hardness) * t;
        let alpha = color.a * style.alpha * (0.12 + 0.88 * t * t);
        let path = crate::brush_popover::tip_path(
            style.shape,
            center,
            radius * fraction,
            radius * fraction * style.roundness,
            style.angle,
        );
        frame.fill(&path, Color { a: alpha.clamp(0.0, 1.0), ..color });
    }
}

impl<Message> canvas::Program<Message> for StrokeProgram {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let d = &self.dynamics;
        let width = (bounds.width - INSET_PX * 2.0).max(8.0);
        let step = (base_radius(d.size) * (d.spacing_pct / 100.0).clamp(0.01, 2.0) * 1.4).clamp(1.5, 10.0);
        let count = usize::from(d.scatter_count.clamp(1, 16));
        for (index, progress) in preview_progress(width, step).enumerate() {
            let envelope = taper_envelope(progress, d);
            let mut style = dab_style(d, index, envelope);
            style.angle = stroke_angle(progress, d);
            let radius = base_radius(d.size) * style.size_factor;
            for sub in 0..count {
                draw_dab(&mut frame, stroke_center(bounds, progress, d, index, sub), radius, &style, self.color);
            }
        }
        vec![frame.into_geometry()]
    }
}

/// Vector canvas widget drawing the live sine-wave stroke.
pub fn stroke_canvas<'a, Message: 'a>(d: &BrushDynamicsUiSpec, color: Color) -> Element<'a, Message> {
    canvas(StrokeProgram { dynamics: d.clone(), color })
        .width(Length::Fill)
        .height(Length::Fixed(PREVIEW_HEIGHT_PX))
        .into()
}

#[cfg(test)]
mod tests {
    use photon_painter_ui_kit::BrushDynamicsUiSpec;

    use super::{MAX_DABS, hash01, preview_progress, taper_envelope};

    #[test]
    fn dense_preview_reaches_both_tips_within_budget() {
        for width in [240.0, 432.0, 960.0] {
            let samples: Vec<_> = preview_progress(width, 1.5).collect();
            assert_eq!(samples.first(), Some(&0.0));
            assert_eq!(samples.last(), Some(&1.0));
            assert!(samples.len() <= MAX_DABS);
        }
    }

    #[test]
    fn taper_pinches_both_ends_and_jitter_is_deterministic() {
        let d = BrushDynamicsUiSpec {
            taper_start: 100.0,
            taper_end: 100.0,
            taper_tip_size_pct: 20.0,
            ..Default::default()
        };
        assert!((taper_envelope(0.0, &d) - 0.2).abs() < 0.01);
        assert!((taper_envelope(1.0, &d) - 0.2).abs() < 0.01);
        assert!(taper_envelope(0.5, &d) > 0.95);
        assert_eq!(hash01(7, 3), hash01(7, 3));
        assert_ne!(hash01(7, 3), hash01(8, 3));
    }
}

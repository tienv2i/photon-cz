//! Viewport-bounded grid lines in document coordinates, batched into one mesh.
use crate::image_stage::{ImageStage, StageOverlay, UvMap};
use iced::advanced::{Renderer as _, graphics::geometry::Renderer as _};
use iced::widget::canvas::{Frame, Path, Stroke};
use iced::{Point, Rectangle, Vector};

fn lines(
    [left, top, right, bottom]: [f32; 4],
    zoom: f32,
    pixel: bool,
    iso: bool,
    mut line: impl FnMut([f32; 2], [f32; 2]),
) {
    if right <= left || bottom <= top || zoom <= 0.0 {
        return;
    }
    if pixel && zoom >= 8.0 {
        for x in left.ceil() as i32..=right.floor() as i32 {
            line([x as f32, top], [x as f32, bottom]);
        }
        for y in top.ceil() as i32..=bottom.floor() as i32 {
            line([left, y as f32], [right, y as f32]);
        }
    }
    if !iso {
        return;
    }
    // Vertical axes and two 30 degree families meet at every other intersection.
    let slope = 1.0 / 3.0_f32.sqrt();
    let step = 32.0 * 2.0_f32.powf((0.5 / zoom).log2().ceil().max(0.0));
    for i in (left / step).ceil() as i32..=(right / step).floor() as i32 {
        let x = i as f32 * step;
        line([x, top], [x, bottom]);
    }
    let pitch = step * slope * 2.0;
    for k in [-slope, slope] {
        let low = top - (k * left).max(k * right);
        let high = bottom - (k * left).min(k * right);
        for i in (low / pitch).ceil() as i32..=(high / pitch).floor() as i32 {
            let b = i as f32 * pitch;
            let x0 = (top - b) / k;
            let x1 = (bottom - b) / k;
            let a = left.max(x0.min(x1));
            let z = right.min(x0.max(x1));
            if z > a {
                line([a, k * a + b], [z, k * z + b]);
            }
        }
    }
}

pub(crate) fn draw(
    renderer: &mut iced::Renderer,
    stage: &ImageStage,
    overlay: &StageOverlay,
    bounds: Rectangle,
    clip: Rectangle,
) {
    let w = overlay.doc_width.max(1) as f32;
    let h = overlay.doc_height.max(1) as f32;
    let zoom = stage.draw_w / w;
    if !overlay.iso_grid && (!overlay.pixel_grid || zoom < 8.0) {
        return;
    }
    let m = UvMap::new(stage, bounds);
    let mut rect = [w, h, 0.0, 0.0];
    for x in [clip.x, clip.x + clip.width] {
        for y in [clip.y, clip.y + clip.height] {
            let dx = x - m.cx;
            let dy = y - m.cy;
            let u = (dx * m.cos + dy * m.sin) / zoom * if m.mirror_h { -1.0 } else { 1.0 } + w * 0.5;
            let v = (dy * m.cos - dx * m.sin) * h / m.draw_h + h * 0.5;
            rect = [rect[0].min(u.max(0.0)), rect[1].min(v.max(0.0)), rect[2].max(u.min(w)), rect[3].max(v.min(h))];
        }
    }
    let point = |[x, y]: [f32; 2]| {
        let (x, y) = m.map([x / w, y / h]);
        Point::new(x - clip.x, y - clip.y)
    };
    let path = Path::new(|p| {
        lines(rect, zoom, overlay.pixel_grid, overlay.iso_grid, |a, b| {
            p.move_to(point(a));
            p.line_to(point(b));
        })
    });
    let mut frame = Frame::new(renderer, clip.size());
    let mut color = overlay.accent.unwrap_or(iced::Color::BLACK);
    color.a = 0.36;
    frame.stroke(&path, Stroke::default().with_color(color).with_width(1.0));
    renderer.with_layer(clip, |r| {
        r.with_translation(Vector::new(clip.x, clip.y), |r| r.draw_geometry(frame.into_geometry()))
    });
}

#[cfg(test)]
mod tests {
    use super::lines;
    #[test]
    fn pixel_threshold_and_iso_clipping() {
        let mut count = 0;
        let rect = [20000.0, 40.0, 20064.0, 104.0];
        lines(rect, 7.99, true, false, |_, _| count += 1);
        assert_eq!(count, 0);
        lines(rect, 8.0, true, false, |_, _| count += 1);
        assert_eq!(count, 130);
        lines(rect, 1.0, false, true, |a, b| {
            count += 1;
            for [x, y] in [a, b] {
                assert!((20000.0..=20064.0).contains(&x) && (39.99..=104.01).contains(&y));
            }
        });
        assert!(count > 132);
    }
}

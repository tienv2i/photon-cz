//! Pure viewport scrollbar geometry & pan mapping for zoomed canvases (`L4`, zero GUI).
//!
//! Matches Photoshop / PhotoCraft behavior: horizontal and vertical overlay scrollbars appear
//! only when the zoomed document exceeds the canvas viewport (or is panned off-center),
//! with zero spurious scrollbars when the image fits cleanly.

/// Thickness (in logical pixels) of the canvas scrollbar track.
pub const CANVAS_SCROLLBAR_THICKNESS: f32 = 10.0;
/// Inner margin between the track edge and the rounded thumb.
pub const CANVAS_SCROLLBAR_INSET: f32 = 2.0;
/// Minimum thumb length (in logical pixels) so scrollbars stay easy to grab at high zoom.
pub const CANVAS_SCROLLBAR_MIN_THUMB: f32 = 28.0;

/// Geometry for a single canvas scrollbar axis (horizontal or vertical).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasScrollbarAxis {
    /// Track start coordinate along this axis (relative to stage origin).
    pub track_start: f32,
    /// Total track length along this axis.
    pub track_len: f32,
    /// Thumb start coordinate along this axis (relative to stage origin).
    pub thumb_start: f32,
    /// Thumb length along this axis.
    pub thumb_len: f32,
    /// Maximum positive/negative pan magnitude represented by this track.
    pub max_pan: f32,
}

impl CanvasScrollbarAxis {
    /// Computes scrollbar geometry for one axis; returns `None` when the document fits cleanly
    /// inside the stage and is centered (`pan ≈ 0`).
    pub fn compute(stage_len: f32, draw_len: f32, pan: f32, track_len: f32) -> Option<Self> {
        if stage_len <= 1.0 || track_len <= CANVAS_SCROLLBAR_MIN_THUMB + 4.0 {
            return None;
        }
        let overflow = (draw_len - stage_len) * 0.5;
        if overflow <= 1.0 && pan.abs() <= 1.0 {
            return None;
        }
        let overscroll = if overflow > 1.0 { (stage_len * 0.12).min(96.0) } else { 0.0 };
        let max_pan = (overflow.max(0.0) + overscroll).max(pan.abs()).max(1.0);
        let content_span = stage_len + max_pan * 2.0;
        let ratio = (stage_len / content_span).clamp(0.04, 1.0);
        let thumb_len = (track_len * ratio).clamp(CANVAS_SCROLLBAR_MIN_THUMB.min(track_len), track_len);
        let travel = (track_len - thumb_len).max(0.0);
        // Moving viewport right (increasing scroll fraction 0 -> 1) corresponds to pan going +max_pan -> -max_pan.
        let frac = ((max_pan - pan) / (max_pan * 2.0)).clamp(0.0, 1.0);
        let thumb_start = frac * travel;
        Some(Self { track_start: 0.0, track_len, thumb_start, thumb_len, max_pan })
    }

    /// Converts a thumb drag delta (in track pixels) into the corresponding canvas `delta_pan`.
    pub fn pan_delta_for_drag(self, thumb_delta_px: f32) -> f32 {
        let travel = (self.track_len - self.thumb_len).max(1.0);
        -(thumb_delta_px / travel) * (self.max_pan * 2.0)
    }

    /// Computes the `delta_pan` needed to center the thumb at `click_pos` along the track.
    pub fn pan_delta_for_track_click(self, click_pos: f32, current_pan: f32) -> f32 {
        let travel = (self.track_len - self.thumb_len).max(1.0);
        let desired_start = (click_pos - self.thumb_len * 0.5).clamp(0.0, travel);
        let frac = desired_start / travel;
        let target_pan = self.max_pan - frac * (self.max_pan * 2.0);
        target_pan - current_pan
    }

    /// Returns `true` when `pos` along this axis lies inside the thumb.
    pub fn contains_thumb(self, pos: f32) -> bool {
        pos >= self.thumb_start && pos <= self.thumb_start + self.thumb_len
    }
}

/// Combined horizontal and vertical canvas scrollbar layout inside a stage rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasScrollbarsLayout {
    pub thickness: f32,
    pub horiz: Option<CanvasScrollbarAxis>,
    pub vert: Option<CanvasScrollbarAxis>,
}

impl CanvasScrollbarsLayout {
    /// Computes both scrollbar axes, reserving the bottom-right corner when both are visible.
    pub fn compute(stage_size: [f32; 2], draw_size: [f32; 2], pan: [f32; 2]) -> Self {
        let t = CANVAS_SCROLLBAR_THICKNESS;
        let show_h = (draw_size[0] - stage_size[0]) * 0.5 > 1.0 || pan[0].abs() > 1.0;
        let show_v = (draw_size[1] - stage_size[1]) * 0.5 > 1.0 || pan[1].abs() > 1.0;
        let h_track = if show_v { (stage_size[0] - t).max(0.0) } else { stage_size[0] };
        let v_track = if show_h { (stage_size[1] - t).max(0.0) } else { stage_size[1] };
        let horiz =
            show_h.then(|| CanvasScrollbarAxis::compute(stage_size[0], draw_size[0], pan[0], h_track)).flatten();
        let vert = show_v.then(|| CanvasScrollbarAxis::compute(stage_size[1], draw_size[1], pan[1], v_track)).flatten();
        Self { thickness: t, horiz, vert }
    }

    /// Hit-tests stage-local `(x, y)` against the horizontal or vertical scrollbar track.
    /// Returns `Some(true)` for horizontal, `Some(false)` for vertical, or `None`.
    pub fn hit_test(self, stage_size: [f32; 2], local: [f32; 2]) -> Option<bool> {
        if let Some(h) = self.horiz
            && local[1] >= stage_size[1] - self.thickness
            && local[1] <= stage_size[1]
            && local[0] >= h.track_start
            && local[0] <= h.track_start + h.track_len
        {
            return Some(true);
        }
        if let Some(v) = self.vert
            && local[0] >= stage_size[0] - self.thickness
            && local[0] <= stage_size[0]
            && local[1] >= v.track_start
            && local[1] <= v.track_start + v.track_len
        {
            return Some(false);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitting_centered_image_shows_no_scrollbars() {
        let layout = CanvasScrollbarsLayout::compute([800.0, 600.0], [640.0, 480.0], [0.0, 0.0]);
        assert!(layout.horiz.is_none());
        assert!(layout.vert.is_none());
    }

    #[test]
    fn zoomed_image_shows_both_scrollbars_and_reserves_corner() {
        let layout = CanvasScrollbarsLayout::compute([800.0, 600.0], [2400.0, 1800.0], [0.0, 0.0]);
        assert!(layout.horiz.is_some());
        assert!(layout.vert.is_some());
        if let (Some(h), Some(v)) = (layout.horiz, layout.vert) {
            assert_eq!(h.track_len, 800.0 - CANVAS_SCROLLBAR_THICKNESS);
            assert_eq!(v.track_len, 600.0 - CANVAS_SCROLLBAR_THICKNESS);
            // Centered pan puts thumb in the middle of the track.
            assert!((h.thumb_start - (h.track_len - h.thumb_len) * 0.5).abs() < 0.5);
            assert!((v.thumb_start - (v.track_len - v.thumb_len) * 0.5).abs() < 0.5);
        }
    }

    #[test]
    fn dragging_thumb_right_produces_negative_pan_delta() {
        let layout = CanvasScrollbarsLayout::compute([800.0, 600.0], [2400.0, 1800.0], [0.0, 0.0]);
        assert!(layout.horiz.is_some());
        if let Some(h) = layout.horiz {
            let dx = h.pan_delta_for_drag(40.0);
            assert!(dx < 0.0, "dragging scrollbar thumb right should shift canvas left (negative pan.x)");
        }
    }

    #[test]
    fn hit_test_detects_horizontal_and_vertical_tracks() {
        let layout = CanvasScrollbarsLayout::compute([800.0, 600.0], [2400.0, 1800.0], [0.0, 0.0]);
        assert_eq!(layout.hit_test([800.0, 600.0], [400.0, 595.0]), Some(true));
        assert_eq!(layout.hit_test([800.0, 600.0], [795.0, 300.0]), Some(false));
        assert_eq!(layout.hit_test([800.0, 600.0], [400.0, 300.0]), None);
    }
}

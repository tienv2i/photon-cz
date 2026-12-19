//! Pure headless Crop tool overlay geometry, 8-handle hit-testing, cursor rotation,
//! rule-of-thirds guides, outside shade quads, and X/Y/W/H control math (`L4`, `0%` GUI).

/// Aspect ratio mode for the Crop tool (`original` and `3:2` supported alongside `free`, `1:1`, `4:3`, `16:9`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum CropAspectMode {
    #[default]
    Free,
    Original,
    Square1x1,
    Ratio4x3,
    Ratio3x2,
    Ratio16x9,
}

impl CropAspectMode {
    pub const ALL: [Self; 6] =
        [Self::Free, Self::Original, Self::Square1x1, Self::Ratio4x3, Self::Ratio3x2, Self::Ratio16x9];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Original => "original",
            Self::Square1x1 => "1:1",
            Self::Ratio4x3 => "4:3",
            Self::Ratio3x2 => "3:2",
            Self::Ratio16x9 => "16:9",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "free" => Some(Self::Free),
            "original" => Some(Self::Original),
            "1:1" => Some(Self::Square1x1),
            "4:3" => Some(Self::Ratio4x3),
            "3:2" => Some(Self::Ratio3x2),
            "16:9" => Some(Self::Ratio16x9),
            _ => None,
        }
    }

    pub fn ratio(self, doc_w: u32, doc_h: u32) -> Option<f64> {
        match self {
            Self::Free => None,
            Self::Original => Some(f64::from(doc_w.max(1)) / f64::from(doc_h.max(1))),
            Self::Square1x1 => Some(1.0),
            Self::Ratio4x3 => Some(4.0 / 3.0),
            Self::Ratio3x2 => Some(3.0 / 2.0),
            Self::Ratio16x9 => Some(16.0 / 9.0),
        }
    }
}

/// Interactive handle region on a crop rectangle.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum CropHandle {
    #[default]
    None,
    Move,
    NewDrag,
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

impl CropHandle {
    pub const EIGHT: [Self; 8] = [
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Right,
        Self::BottomRight,
        Self::Bottom,
        Self::BottomLeft,
        Self::Left,
    ];
}

/// Logical cursor icon for crop hover/drag feedback, independent of GUI toolkit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CropCursor {
    Crosshair,
    Grab,
    ResizeHorizontal,
    ResizeVertical,
    ResizeNwSe,
    ResizeNeSw,
}

/// Constraints applied during interactive crop dragging and resizing.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CropConstraints {
    pub allow_outside: bool,
    pub lock_width: bool,
    pub lock_height: bool,
    pub locked_ratio: Option<f64>,
}

/// Floating-point document-space crop rectangle `[x0, y0, x1, y1]` with `x1 > x0`, `y1 > y0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropRect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl CropRect {
    pub fn from_xywh(x: f64, y: f64, w: f64, h: f64, doc_w: u32, doc_h: u32) -> Self {
        Self::from_xywh_bounded(x, y, w, h, doc_w, doc_h, false)
    }

    pub fn from_xywh_bounded(x: f64, y: f64, w: f64, h: f64, doc_w: u32, doc_h: u32, allow_outside: bool) -> Self {
        if allow_outside {
            let cw = w.max(1.0);
            let ch = h.max(1.0);
            return Self { x0: x, y0: y, x1: x + cw, y1: y + ch };
        }
        let max_w = f64::from(doc_w.max(1));
        let max_h = f64::from(doc_h.max(1));
        let cw = w.clamp(1.0, max_w);
        let ch = h.clamp(1.0, max_h);
        let cx = x.clamp(0.0, (max_w - cw).max(0.0));
        let cy = y.clamp(0.0, (max_h - ch).max(0.0));
        Self { x0: cx, y0: cy, x1: cx + cw, y1: cy + ch }
    }

    pub fn from_corners(a: [f64; 2], b: [f64; 2], doc_w: u32, doc_h: u32) -> Self {
        Self::from_corners_bounded(a, b, doc_w, doc_h, false)
    }

    pub fn from_corners_bounded(a: [f64; 2], b: [f64; 2], doc_w: u32, doc_h: u32, allow_outside: bool) -> Self {
        if allow_outside {
            let x0 = a[0].min(b[0]);
            let y0 = a[1].min(b[1]);
            let x1 = a[0].max(b[0]).max(x0 + 1.0);
            let y1 = a[1].max(b[1]).max(y0 + 1.0);
            return Self { x0, y0, x1, y1 };
        }
        let max_w = f64::from(doc_w.max(1));
        let max_h = f64::from(doc_h.max(1));
        let x0 = a[0].min(b[0]).clamp(0.0, max_w);
        let y0 = a[1].min(b[1]).clamp(0.0, max_h);
        let x1 = a[0].max(b[0]).clamp(0.0, max_w);
        let y1 = a[1].max(b[1]).clamp(0.0, max_h);
        Self { x0, y0, x1: x1.max(x0 + 1.0).min(max_w), y1: y1.max(y0 + 1.0).min(max_h) }
    }

    pub fn width(self) -> f64 {
        (self.x1 - self.x0).max(0.0)
    }

    pub fn height(self) -> f64 {
        (self.y1 - self.y0).max(0.0)
    }

    pub fn as_array(self) -> [f64; 4] {
        [self.x0, self.y0, self.x1, self.y1]
    }

    pub fn handle_points(self) -> [(CropHandle, [f64; 2]); 8] {
        let mx = (self.x0 + self.x1) * 0.5;
        let my = (self.y0 + self.y1) * 0.5;
        [
            (CropHandle::TopLeft, [self.x0, self.y0]),
            (CropHandle::Top, [mx, self.y0]),
            (CropHandle::TopRight, [self.x1, self.y0]),
            (CropHandle::Right, [self.x1, my]),
            (CropHandle::BottomRight, [self.x1, self.y1]),
            (CropHandle::Bottom, [mx, self.y1]),
            (CropHandle::BottomLeft, [self.x0, self.y1]),
            (CropHandle::Left, [self.x0, my]),
        ]
    }

    pub fn contains(self, p: [f64; 2]) -> bool {
        p[0] >= self.x0 && p[0] <= self.x1 && p[1] >= self.y0 && p[1] <= self.y1
    }

    /// Rule-of-thirds overlay line segments inside the crop rectangle (`2` vertical + `2` horizontal).
    pub fn thirds_grid(self) -> [([f64; 2], [f64; 2]); 4] {
        let x_a = self.x0 + self.width() / 3.0;
        let x_b = self.x0 + self.width() * (2.0 / 3.0);
        let y_a = self.y0 + self.height() / 3.0;
        let y_b = self.y0 + self.height() * (2.0 / 3.0);
        [
            ([x_a, self.y0], [x_a, self.y1]),
            ([x_b, self.y0], [x_b, self.y1]),
            ([self.x0, y_a], [self.x1, y_a]),
            ([self.x0, y_b], [self.x1, y_b]),
        ]
    }

    /// Returns up to 4 non-overlapping rectangles covering document area outside this crop rect.
    pub fn outside_shade_rects(self, doc_w: u32, doc_h: u32) -> Vec<[f64; 4]> {
        let dw = f64::from(doc_w);
        let dh = f64::from(doc_h);
        let cx0 = self.x0.clamp(0.0, dw);
        let cy0 = self.y0.clamp(0.0, dh);
        let cx1 = self.x1.clamp(0.0, dw);
        let cy1 = self.y1.clamp(0.0, dh);
        let mut out = Vec::with_capacity(4);
        if cy0 > 0.0 {
            out.push([0.0, 0.0, dw, cy0]);
        }
        if cy1 < dh {
            out.push([0.0, cy1, dw, dh]);
        }
        if cx0 > 0.0 && cy1 > cy0 {
            out.push([0.0, cy0, cx0, cy1]);
        }
        if cx1 < dw && cy1 > cy0 {
            out.push([cx1, cy0, dw, cy1]);
        }
        out
    }

    pub fn with_x(self, x: f64, doc_w: u32, doc_h: u32) -> Self {
        Self::from_xywh(x, self.y0, self.width(), self.height(), doc_w, doc_h)
    }

    pub fn with_y(self, y: f64, doc_w: u32, doc_h: u32) -> Self {
        Self::from_xywh(self.x0, y, self.width(), self.height(), doc_w, doc_h)
    }

    pub fn with_w(self, w: f64, doc_w: u32, doc_h: u32) -> Self {
        Self::from_xywh(self.x0, self.y0, w, self.height(), doc_w, doc_h)
    }

    pub fn with_h(self, h: f64, doc_w: u32, doc_h: u32) -> Self {
        Self::from_xywh(self.x0, self.y0, self.width(), h, doc_w, doc_h)
    }
}

/// Hit-test the 8 resize handles and interior move area in document coordinates.
/// Pass `handle_radius_doc = screen_radius_px / zoom` so hit testing stays consistent under zoom and view rotation.
pub fn hit_test_crop_handle(doc_pointer: [f64; 2], rect: CropRect, handle_radius_doc: f64) -> CropHandle {
    let r = handle_radius_doc.max(1.0);
    let mut best = None;
    let mut best_dist = r;
    for (handle, pt) in rect.handle_points() {
        let dx = (doc_pointer[0] - pt[0]).abs();
        let dy = (doc_pointer[1] - pt[1]).abs();
        let dist = dx.max(dy);
        if dist <= best_dist {
            best_dist = dist;
            best = Some(handle);
        }
    }
    if let Some(h) = best {
        return h;
    }
    if rect.contains(doc_pointer) { CropHandle::Move } else { CropHandle::NewDrag }
}

/// Resolves cursor icon for a crop handle accounting for canvas view rotation (`rotation_deg`).
pub fn cursor_for_crop_handle(handle: CropHandle, view_rotation_deg: f64) -> CropCursor {
    let base_deg = match handle {
        CropHandle::Right | CropHandle::Left => 0.0,
        CropHandle::BottomRight | CropHandle::TopLeft => 45.0,
        CropHandle::Bottom | CropHandle::Top => 90.0,
        CropHandle::BottomLeft | CropHandle::TopRight => 135.0,
        CropHandle::Move => return CropCursor::Grab,
        CropHandle::NewDrag | CropHandle::None => return CropCursor::Crosshair,
    };
    let angle = (base_deg + view_rotation_deg).rem_euclid(180.0);
    if angle < 22.5 || angle >= 157.5 {
        CropCursor::ResizeHorizontal
    } else if angle < 67.5 {
        CropCursor::ResizeNwSe
    } else if angle < 112.5 {
        CropCursor::ResizeVertical
    } else {
        CropCursor::ResizeNeSw
    }
}

/// Applies an interactive handle drag (`delta_doc`) to `start`, clamping to document bounds.
pub fn apply_crop_handle_drag(
    start: CropRect,
    handle: CropHandle,
    delta_doc: [f64; 2],
    doc_w: u32,
    doc_h: u32,
    aspect: Option<f64>,
) -> CropRect {
    apply_crop_handle_drag_constrained(
        start,
        handle,
        delta_doc,
        doc_w,
        doc_h,
        CropConstraints { allow_outside: false, lock_width: false, lock_height: false, locked_ratio: aspect },
    )
}

/// Applies an interactive handle drag (`delta_doc`) to `start`, respecting `allow_outside`,
/// `lock_width`, `lock_height`, and `locked_ratio`.
pub fn apply_crop_handle_drag_constrained(
    start: CropRect,
    handle: CropHandle,
    delta_doc: [f64; 2],
    doc_w: u32,
    doc_h: u32,
    c: CropConstraints,
) -> CropRect {
    let max_w = f64::from(doc_w.max(1));
    let max_h = f64::from(doc_h.max(1));
    let dims_fixed = (c.lock_width && c.lock_height) || (c.locked_ratio.is_some() && (c.lock_width || c.lock_height));
    if handle == CropHandle::Move || dims_fixed {
        return CropRect::from_xywh_bounded(
            start.x0 + delta_doc[0],
            start.y0 + delta_doc[1],
            start.width(),
            start.height(),
            doc_w,
            doc_h,
            c.allow_outside,
        );
    }
    let dx = if c.lock_width { 0.0 } else { delta_doc[0] };
    let dy = if c.lock_height { 0.0 } else { delta_doc[1] };
    let (mut x0, mut y0, mut x1, mut y1) = (start.x0, start.y0, start.x1, start.y1);
    match handle {
        CropHandle::TopLeft => {
            x0 += dx;
            y0 += dy;
        }
        CropHandle::Top => y0 += dy,
        CropHandle::TopRight => {
            x1 += dx;
            y0 += dy;
        }
        CropHandle::Right => x1 += dx,
        CropHandle::BottomRight => {
            x1 += dx;
            y1 += dy;
        }
        CropHandle::Bottom => y1 += dy,
        CropHandle::BottomLeft => {
            x0 += dx;
            y1 += dy;
        }
        CropHandle::Left => x0 += dx,
        CropHandle::Move | CropHandle::NewDrag | CropHandle::None => {}
    }

    if let Some(r) = c.locked_ratio.filter(|v| v.is_finite() && *v > 0.0)
        && !c.lock_width
        && !c.lock_height
    {
        let move_left = matches!(handle, CropHandle::TopLeft | CropHandle::Left | CropHandle::BottomLeft);
        let move_top = matches!(handle, CropHandle::TopLeft | CropHandle::Top | CropHandle::TopRight);
        let w = (x1 - x0).abs().max(1.0);
        let h = (y1 - y0).abs().max(1.0);
        match handle {
            CropHandle::Left | CropHandle::Right => {
                let nh = if c.allow_outside { (w / r).max(1.0) } else { (w / r).clamp(1.0, max_h) };
                let cy = (start.y0 + start.y1) * 0.5;
                y0 = if c.allow_outside { cy - nh * 0.5 } else { (cy - nh * 0.5).clamp(0.0, max_h - nh) };
                y1 = y0 + nh;
            }
            CropHandle::Top | CropHandle::Bottom => {
                let nw = if c.allow_outside { (h * r).max(1.0) } else { (h * r).clamp(1.0, max_w) };
                let cx = (start.x0 + start.x1) * 0.5;
                x0 = if c.allow_outside { cx - nw * 0.5 } else { (cx - nw * 0.5).clamp(0.0, max_w - nw) };
                x1 = x0 + nw;
            }
            CropHandle::TopLeft | CropHandle::TopRight | CropHandle::BottomRight | CropHandle::BottomLeft => {
                let (mut nw, mut nh) = if w >= h * r { (w, w / r) } else { (h * r, h) };
                if !c.allow_outside {
                    let avail_w = if move_left { x1 } else { max_w - x0 }.max(1.0);
                    let avail_h = if move_top { y1 } else { max_h - y0 }.max(1.0);
                    let scale = (avail_w / nw).min(avail_h / nh).min(1.0);
                    nw = (nw * scale).max(1.0);
                    nh = (nh * scale).max(1.0);
                }
                if move_left {
                    x0 = x1 - nw;
                } else {
                    x1 = x0 + nw;
                }
                if move_top {
                    y0 = y1 - nh;
                } else {
                    y1 = y0 + nh;
                }
            }
            CropHandle::Move | CropHandle::NewDrag | CropHandle::None => {}
        }
    }

    CropRect::from_corners_bounded([x0, y0], [x1, y1], doc_w, doc_h, c.allow_outside)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_aspect_modes_include_original_and_3x2() {
        assert_eq!(CropAspectMode::from_id("original"), Some(CropAspectMode::Original));
        assert_eq!(CropAspectMode::from_id("3:2"), Some(CropAspectMode::Ratio3x2));
        assert_eq!(CropAspectMode::Original.ratio(1920, 1080), Some(1920.0 / 1080.0));
        assert_eq!(CropAspectMode::Ratio3x2.ratio(100, 100), Some(1.5));
        assert_eq!(CropAspectMode::Free.ratio(100, 100), None);
        assert_eq!(CropAspectMode::from_id("bogus"), None);
    }

    #[test]
    fn hit_test_and_cursor_rotation_cover_all_eight_handles() {
        let rect = CropRect::from_xywh(20.0, 30.0, 60.0, 40.0, 200, 200);
        for (expected, pt) in rect.handle_points() {
            assert_eq!(hit_test_crop_handle(pt, rect, 6.0), expected);
        }
        assert_eq!(hit_test_crop_handle([50.0, 50.0], rect, 6.0), CropHandle::Move);
        assert_eq!(hit_test_crop_handle([5.0, 5.0], rect, 6.0), CropHandle::NewDrag);

        assert_eq!(cursor_for_crop_handle(CropHandle::Right, 0.0), CropCursor::ResizeHorizontal);
        assert_eq!(cursor_for_crop_handle(CropHandle::Right, 90.0), CropCursor::ResizeVertical);
        assert_eq!(cursor_for_crop_handle(CropHandle::TopLeft, 0.0), CropCursor::ResizeNwSe);
        assert_eq!(cursor_for_crop_handle(CropHandle::TopLeft, 90.0), CropCursor::ResizeNeSw);
        assert_eq!(cursor_for_crop_handle(CropHandle::Move, 45.0), CropCursor::Grab);
        assert_eq!(cursor_for_crop_handle(CropHandle::NewDrag, 135.0), CropCursor::Crosshair);
    }

    #[test]
    fn drag_move_resize_shade_thirds_and_xywh_clamp_cleanly() {
        let rect = CropRect::from_xywh(20.0, 30.0, 60.0, 40.0, 200, 150);
        let moved = apply_crop_handle_drag(rect, CropHandle::Move, [500.0, -50.0], 200, 150, None);
        assert_eq!(moved.as_array(), [140.0, 0.0, 200.0, 40.0]);

        let resized = apply_crop_handle_drag(rect, CropHandle::BottomRight, [40.0, 0.0], 200, 150, Some(2.0));
        assert!((resized.width() - 100.0).abs() < 1e-6);
        assert!((resized.height() - 50.0).abs() < 1e-6);

        let shade = rect.outside_shade_rects(200, 150);
        assert_eq!(shade.len(), 4);
        let thirds = rect.thirds_grid();
        assert!((thirds[0].0[0] - 40.0).abs() < 1e-6);
        assert!((thirds[1].0[0] - 60.0).abs() < 1e-6);

        assert_eq!(rect.with_x(-10.0, 200, 150).x0, 0.0);
        assert_eq!(rect.with_y(500.0, 200, 150).y1, 150.0);
        assert_eq!(rect.with_w(0.0, 200, 150).width(), 1.0);
        assert_eq!(rect.with_h(999.0, 200, 150).height(), 150.0);
    }

    #[test]
    fn constrained_drag_supports_allow_outside_and_dimension_locks() {
        let rect = CropRect::from_xywh_bounded(20.0, 30.0, 60.0, 40.0, 200, 150, true);
        let outside = apply_crop_handle_drag_constrained(
            rect,
            CropHandle::TopLeft,
            [-50.0, -60.0],
            200,
            150,
            CropConstraints { allow_outside: true, ..Default::default() },
        );
        assert_eq!(outside.as_array(), [-30.0, -30.0, 80.0, 70.0]);
        assert_eq!(outside.outside_shade_rects(200, 150).len(), 2);

        let lock_w = apply_crop_handle_drag_constrained(
            rect,
            CropHandle::BottomRight,
            [40.0, 25.0],
            200,
            150,
            CropConstraints { lock_width: true, ..Default::default() },
        );
        assert_eq!(lock_w.width(), 60.0);
        assert_eq!(lock_w.height(), 65.0);

        let lock_both = apply_crop_handle_drag_constrained(
            rect,
            CropHandle::BottomRight,
            [15.0, 10.0],
            200,
            150,
            CropConstraints { lock_width: true, lock_height: true, ..Default::default() },
        );
        assert_eq!(lock_both.as_array(), [35.0, 40.0, 95.0, 80.0]);
    }
}

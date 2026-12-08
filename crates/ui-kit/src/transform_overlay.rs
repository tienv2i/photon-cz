//! Pure-data Free Transform bounding box overlay & handle hit-testing (`L4`, zero GUI).

/// Interactive handle targeted during a Free Transform (`Ctrl+T`) drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransformHandle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
    Rotate,
    Pivot,
    Body,
    WarpPoint(u8),
}

impl TransformHandle {
    pub const SCALE_HANDLES: [Self; 8] = [
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Right,
        Self::BottomRight,
        Self::Bottom,
        Self::BottomLeft,
        Self::Left,
    ];

    pub const fn is_corner(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopRight | Self::BottomRight | Self::BottomLeft)
    }

    pub const fn scales_x(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopRight | Self::Right | Self::BottomRight | Self::BottomLeft | Self::Left)
    }

    pub const fn scales_y(self) -> bool {
        matches!(self, Self::TopLeft | Self::Top | Self::TopRight | Self::BottomRight | Self::Bottom | Self::BottomLeft)
    }

    /// Corner index in `[TL, TR, BR, BL]` if this handle is a corner.
    pub const fn corner_index(self) -> Option<usize> {
        match self {
            Self::TopLeft => Some(0),
            Self::TopRight => Some(1),
            Self::BottomRight => Some(2),
            Self::BottomLeft => Some(3),
            _ => None,
        }
    }

    /// Corner index pair `[first, second]` in `[TL, TR, BR, BL]` if this handle is an edge midpoint.
    pub const fn edge_corners(self) -> Option<[usize; 2]> {
        match self {
            Self::Top => Some([0, 1]),
            Self::Right => Some([1, 2]),
            Self::Bottom => Some([2, 3]),
            Self::Left => Some([3, 0]),
            _ => None,
        }
    }
}

/// Returns the document-space position of `handle` from the current overlay geometry.
pub fn transform_handle_doc_pos(
    corners: [[f64; 2]; 4],
    handles: [[f64; 2]; 8],
    rotate_pos: [f64; 2],
    pivot_pos: [f64; 2],
    handle: TransformHandle,
) -> Option<[f64; 2]> {
    match handle {
        TransformHandle::TopLeft => Some(handles[0]),
        TransformHandle::Top => Some(handles[1]),
        TransformHandle::TopRight => Some(handles[2]),
        TransformHandle::Right => Some(handles[3]),
        TransformHandle::BottomRight => Some(handles[4]),
        TransformHandle::Bottom => Some(handles[5]),
        TransformHandle::BottomLeft => Some(handles[6]),
        TransformHandle::Left => Some(handles[7]),
        TransformHandle::Rotate => Some(rotate_pos),
        TransformHandle::Pivot => Some(pivot_pos),
        TransformHandle::Body => {
            let cx = (corners[0][0] + corners[1][0] + corners[2][0] + corners[3][0]) * 0.25;
            let cy = (corners[0][1] + corners[1][1] + corners[2][1] + corners[3][1]) * 0.25;
            Some([cx, cy])
        }
        TransformHandle::WarpPoint(_) => None,
    }
}

/// Source-space `[x, y]` of `handle` on axis-aligned `src_bounds = [x0, y0, x1, y1]`.
pub fn handle_src_pos([x0, y0, x1, y1]: [f64; 4], handle: TransformHandle) -> Option<[f64; 2]> {
    let xm = (x0 + x1) * 0.5;
    let ym = (y0 + y1) * 0.5;
    match handle {
        TransformHandle::TopLeft => Some([x0, y0]),
        TransformHandle::Top => Some([xm, y0]),
        TransformHandle::TopRight => Some([x1, y0]),
        TransformHandle::Right => Some([x1, ym]),
        TransformHandle::BottomRight => Some([x1, y1]),
        TransformHandle::Bottom => Some([xm, y1]),
        TransformHandle::BottomLeft => Some([x0, y1]),
        TransformHandle::Left => Some([x0, ym]),
        _ => None,
    }
}

/// Opposite corner/edge anchor in source space `[x, y]` on `src_bounds = [x0, y0, x1, y1]`.
pub fn opposite_handle_src_pos([x0, y0, x1, y1]: [f64; 4], handle: TransformHandle) -> Option<[f64; 2]> {
    let xm = (x0 + x1) * 0.5;
    let ym = (y0 + y1) * 0.5;
    match handle {
        TransformHandle::TopLeft => Some([x1, y1]),
        TransformHandle::Top => Some([xm, y1]),
        TransformHandle::TopRight => Some([x0, y1]),
        TransformHandle::Right => Some([x0, ym]),
        TransformHandle::BottomRight => Some([x0, y0]),
        TransformHandle::Bottom => Some([xm, y0]),
        TransformHandle::BottomLeft => Some([x1, y0]),
        TransformHandle::Left => Some([x1, ym]),
        _ => None,
    }
}

/// Returns `+1` (CCW), `-1` (CW) if `corners` (`[TL, TR, BR, BL]`) form a strictly convex non-degenerate quad,
/// or `0` if collapsed, concave, or self-intersecting (matching Patchy's `convex_quad_winding`).
pub fn convex_quad_winding(corners: [[f64; 2]; 4]) -> i8 {
    let mut sign: i8 = 0;
    for i in 0..4 {
        let a = corners[i];
        let b = corners[(i + 1) % 4];
        let c = corners[(i + 2) % 4];
        let cross = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
        if cross.abs() <= 1e-4 {
            return 0;
        }
        let s: i8 = if cross > 0.0 { 1 } else { -1 };
        if sign == 0 {
            sign = s;
        } else if sign != s {
            return 0;
        }
    }
    sign
}

/// Pure normalized-UV overlay geometry for rendering a 4x4 cubic Bézier Warp mesh cage.
#[derive(Clone, Debug, PartialEq)]
pub struct WarpOverlaySpec {
    /// 16 row-major Bezier control points in normalized image UVs `[0..1]`.
    pub points_uv: [[f32; 2]; 16],
    /// 8 sampled grid curves (4 horizontal + 4 vertical) in normalized image UVs `[0..1]`.
    pub grid_curves_uv: Vec<Vec<[f32; 2]>>,
}

/// Pure normalized-UV overlay geometry for rendering a Free Transform bounding box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransformOverlaySpec {
    /// 4 transformed corners `[TL, TR, BR, BL]` in normalized image UVs `[0..1]`.
    pub corners_uv: [[f32; 2]; 4],
    /// 8 scale handles `[TL, T, TR, R, BR, B, BL, L]` in normalized image UVs `[0..1]`.
    pub handles_uv: [[f32; 2]; 8],
    /// Outward rotation handle position in normalized image UVs `[0..1]`.
    pub rotate_handle_uv: [f32; 2],
    /// Pivot reticle position in normalized image UVs `[0..1]`.
    pub pivot_uv: [f32; 2],
}

impl TransformOverlaySpec {
    pub fn from_rect([left, top, right, bottom]: [f32; 4], rotation_offset: f32) -> Self {
        let x_mid = (left + right) * 0.5;
        let y_mid = (top + bottom) * 0.5;
        Self {
            corners_uv: [[left, top], [right, top], [right, bottom], [left, bottom]],
            handles_uv: [
                [left, top],
                [x_mid, top],
                [right, top],
                [right, y_mid],
                [right, bottom],
                [x_mid, bottom],
                [left, bottom],
                [left, y_mid],
            ],
            rotate_handle_uv: [x_mid, top - rotation_offset],
            pivot_uv: [x_mid, y_mid],
        }
    }
}

/// Hit-tests Free Transform handles in document pixel space (`Pivot` -> `Rotate` -> 8 scale handles -> `Body`).
pub fn hit_test_transform_handle(
    corners: [[f64; 2]; 4],
    handles: [[f64; 2]; 8],
    rotate_pos: [f64; 2],
    pivot_pos: [f64; 2],
    pos: [f64; 2],
    tol: f64,
) -> Option<TransformHandle> {
    let tol_sq = tol * tol;
    let dist_sq = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2);

    if dist_sq(pos, pivot_pos) <= tol_sq {
        return Some(TransformHandle::Pivot);
    }
    if dist_sq(pos, rotate_pos) <= tol_sq * 1.25 {
        return Some(TransformHandle::Rotate);
    }
    for (idx, &hpos) in handles.iter().enumerate() {
        if dist_sq(pos, hpos) <= tol_sq {
            return Some(TransformHandle::SCALE_HANDLES[idx]);
        }
    }
    if point_in_quad(pos, corners) {
        return Some(TransformHandle::Body);
    }
    None
}

/// Hit-tests the 16 Warp control points (`WarpPoint(0..16)`) or interior mesh (`Body`).
pub fn hit_test_warp_handle(
    points: [[f64; 2]; 16],
    corners: [[f64; 2]; 4],
    pos: [f64; 2],
    tol: f64,
) -> Option<TransformHandle> {
    let tol_sq = tol * tol;
    let mut best: Option<(usize, f64)> = None;
    for (idx, &p) in points.iter().enumerate() {
        let d2 = (p[0] - pos[0]).powi(2) + (p[1] - pos[1]).powi(2);
        if d2 <= tol_sq && best.is_none_or(|(_, bd2)| d2 < bd2) {
            best = Some((idx, d2));
        }
    }
    if let Some((idx, _)) = best {
        return Some(TransformHandle::WarpPoint(idx as u8));
    }
    if point_in_quad(pos, corners) {
        return Some(TransformHandle::Body);
    }
    // Also check convex hull / bounding box of warped control points so drags inside bulged regions hit Body.
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for [px, py] in points {
        min_x = min_x.min(px);
        min_y = min_y.min(py);
        max_x = max_x.max(px);
        max_y = max_y.max(py);
    }
    if pos[0] >= min_x && pos[0] <= max_x && pos[1] >= min_y && pos[1] <= max_y {
        return Some(TransformHandle::Body);
    }
    None
}

fn point_in_quad(p: [f64; 2], q: [[f64; 2]; 4]) -> bool {
    let mut inside = false;
    let mut j = 3usize;
    for i in 0..4 {
        let [xi, yi] = q[i];
        let [xj, yj] = q[j];
        let intersect = ((yi > p[1]) != (yj > p[1])) && (p[0] < (xj - xi) * (p[1] - yi) / (yj - yi + 1e-12) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::{
        TransformHandle, convex_quad_winding, handle_src_pos, hit_test_transform_handle, opposite_handle_src_pos,
        transform_handle_doc_pos,
    };

    #[test]
    fn hit_test_detects_pivot_rotate_handles_and_body() {
        let corners = [[10.0, 20.0], [110.0, 20.0], [110.0, 120.0], [10.0, 120.0]];
        let handles = [
            [10.0, 20.0],
            [60.0, 20.0],
            [110.0, 20.0],
            [110.0, 70.0],
            [110.0, 120.0],
            [60.0, 120.0],
            [10.0, 120.0],
            [10.0, 70.0],
        ];
        let rotate = [60.0, -4.0];
        let pivot = [60.0, 70.0];

        assert_eq!(
            hit_test_transform_handle(corners, handles, rotate, pivot, [61.0, 71.0], 8.0),
            Some(TransformHandle::Pivot)
        );
        assert_eq!(
            hit_test_transform_handle(corners, handles, rotate, pivot, [60.0, -3.0], 8.0),
            Some(TransformHandle::Rotate)
        );
        assert_eq!(
            hit_test_transform_handle(corners, handles, rotate, pivot, [110.0, 120.0], 8.0),
            Some(TransformHandle::BottomRight)
        );
        assert_eq!(
            hit_test_transform_handle(corners, handles, rotate, pivot, [30.0, 40.0], 8.0),
            Some(TransformHandle::Body)
        );
        assert_eq!(hit_test_transform_handle(corners, handles, rotate, pivot, [200.0, 200.0], 8.0), None);
        assert_eq!(
            transform_handle_doc_pos(corners, handles, rotate, pivot, TransformHandle::Right),
            Some([110.0, 70.0])
        );
    }

    #[test]
    fn convex_quad_winding_accepts_convex_and_rejects_concave_or_crossed() {
        assert_eq!(convex_quad_winding([[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]]), 1);
        assert_eq!(convex_quad_winding([[100.0, 0.0], [0.0, 0.0], [0.0, 100.0], [100.0, 100.0]]), -1);
        // Bowtie / self-intersecting
        assert_eq!(convex_quad_winding([[0.0, 0.0], [100.0, 100.0], [100.0, 0.0], [0.0, 100.0]]), 0);
        // Concave dart
        assert_eq!(convex_quad_winding([[0.0, 0.0], [100.0, 0.0], [30.0, 30.0], [0.0, 100.0]]), 0);
        // Collapsed line
        assert_eq!(convex_quad_winding([[0.0, 0.0], [100.0, 0.0], [100.0, 0.0], [0.0, 0.0]]), 0);
    }

    #[test]
    fn opposite_anchors_match_opposite_sides() {
        let b = [10.0, 20.0, 110.0, 220.0];
        assert_eq!(handle_src_pos(b, TransformHandle::TopLeft), Some([10.0, 20.0]));
        assert_eq!(opposite_handle_src_pos(b, TransformHandle::TopLeft), Some([110.0, 220.0]));
        assert_eq!(handle_src_pos(b, TransformHandle::Right), Some([110.0, 120.0]));
        assert_eq!(opposite_handle_src_pos(b, TransformHandle::Right), Some([10.0, 120.0]));
    }
}

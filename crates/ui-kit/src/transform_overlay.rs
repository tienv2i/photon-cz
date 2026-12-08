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
    use super::{TransformHandle, hit_test_transform_handle};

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
    }
}

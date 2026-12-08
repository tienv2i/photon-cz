//! Projective homography, quad validation & Free Transform parameter types (`L2`, zero GUI).

use serde::{Deserialize, Serialize};

use crate::geom::{Affine, Point};

use super::warp::WarpMesh;

/// Resampling filter used when rasterizing transformed pixels or selection masks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransformResample {
    Nearest,
    #[default]
    Bilinear,
    Bicubic,
}

impl TransformResample {
    pub const ALL: &'static [Self] = &[Self::Nearest, Self::Bilinear, Self::Bicubic];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Nearest => "nearest",
            Self::Bilinear => "bilinear",
            Self::Bicubic => "bicubic",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Nearest => "Nearest",
            Self::Bilinear => "Bilinear",
            Self::Bicubic => "Bicubic",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "nearest" | "nearest_neighbor" | "point" => Some(Self::Nearest),
            "bilinear" | "linear" => Some(Self::Bilinear),
            "bicubic" | "cubic" => Some(Self::Bicubic),
            _ => None,
        }
    }
}

/// Interactive transform sub-mode matching Patchy's Transform suite.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransformMode {
    #[default]
    FreeTransform,
    Scale,
    Rotate,
    Skew,
    Distort,
    Perspective,
    Warp,
}

impl TransformMode {
    pub const ALL: &'static [Self] =
        &[Self::FreeTransform, Self::Scale, Self::Rotate, Self::Skew, Self::Distort, Self::Perspective, Self::Warp];

    pub const fn id(self) -> &'static str {
        match self {
            Self::FreeTransform => "free_transform",
            Self::Scale => "scale",
            Self::Rotate => "rotate",
            Self::Skew => "skew",
            Self::Distort => "distort",
            Self::Perspective => "perspective",
            Self::Warp => "warp",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::FreeTransform => "Free Transform",
            Self::Scale => "Scale",
            Self::Rotate => "Rotate",
            Self::Skew => "Skew",
            Self::Distort => "Distort",
            Self::Perspective => "Perspective",
            Self::Warp => "Warp",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "free_transform" | "free" | "none" | "default" => Some(Self::FreeTransform),
            "scale" => Some(Self::Scale),
            "rotate" => Some(Self::Rotate),
            "skew" => Some(Self::Skew),
            "distort" => Some(Self::Distort),
            "perspective" => Some(Self::Perspective),
            "warp" => Some(Self::Warp),
            _ => None,
        }
    }
}

/// 9-point reference anchor preset on the source bounding box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransformAnchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    #[default]
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl TransformAnchor {
    pub const ALL: &'static [Self] = &[
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Left,
        Self::Center,
        Self::Right,
        Self::BottomLeft,
        Self::Bottom,
        Self::BottomRight,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::TopLeft => "top_left",
            Self::Top => "top",
            Self::TopRight => "top_right",
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
            Self::BottomLeft => "bottom_left",
            Self::Bottom => "bottom",
            Self::BottomRight => "bottom_right",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "top_left" | "top-left" | "topleft" | "tl" => Some(Self::TopLeft),
            "top" | "t" | "n" | "top_center" | "top-center" => Some(Self::Top),
            "top_right" | "top-right" | "topright" | "tr" => Some(Self::TopRight),
            "left" | "l" | "w" | "middle_left" | "middle-left" => Some(Self::Left),
            "center" | "centre" | "c" | "mid" | "middle" => Some(Self::Center),
            "right" | "r" | "e" | "middle_right" | "middle-right" => Some(Self::Right),
            "bottom_left" | "bottom-left" | "bottomleft" | "bl" => Some(Self::BottomLeft),
            "bottom" | "b" | "s" | "bottom_center" | "bottom-center" => Some(Self::Bottom),
            "bottom_right" | "bottom-right" | "bottomright" | "br" => Some(Self::BottomRight),
            _ => None,
        }
    }

    pub const fn uv(self) -> [f64; 2] {
        match self {
            Self::TopLeft => [0.0, 0.0],
            Self::Top => [0.5, 0.0],
            Self::TopRight => [1.0, 0.0],
            Self::Left => [0.0, 0.5],
            Self::Center => [0.5, 0.5],
            Self::Right => [1.0, 0.5],
            Self::BottomLeft => [0.0, 1.0],
            Self::Bottom => [0.5, 1.0],
            Self::BottomRight => [1.0, 1.0],
        }
    }

    /// Evaluates this anchor point in document pixel coordinates inside `bounds = [x0, y0, x1, y1]`.
    pub fn point_in_bounds(self, bounds: [f64; 4]) -> [f64; 2] {
        let [u, v] = self.uv();
        [bounds[0] + (bounds[2] - bounds[0]) * u, bounds[1] + (bounds[3] - bounds[1]) * v]
    }
}

/// Interactive Free Transform parameters evaluated around `pivot` in document pixel space.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransformParams {
    pub tx: f64,
    pub ty: f64,
    pub scale_x: f64,
    pub scale_y: f64,
    pub rotation_deg: f64,
    pub skew_x_deg: f64,
    pub skew_y_deg: f64,
    pub flip_h: bool,
    pub flip_v: bool,
    pub pivot: [f64; 2],
    pub resample: TransformResample,
    pub mode: TransformMode,
    pub anchor: TransformAnchor,
    pub link_scale: bool,
    /// Per-corner offsets `[TL, TR, BR, BL]` in source-bounds space (applied before the affine matrix).
    pub corner_offsets: [[f64; 2]; 4],
    /// Optional 4x4 bicubic Bézier warp mesh in normalized `[0, 1]^2` source-quad UV space.
    pub warp_mesh: Option<WarpMesh>,
}

impl TransformParams {
    /// Identity transform centered at `pivot`.
    pub const fn identity(pivot: [f64; 2]) -> Self {
        Self {
            tx: 0.0,
            ty: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation_deg: 0.0,
            skew_x_deg: 0.0,
            skew_y_deg: 0.0,
            flip_h: false,
            flip_v: false,
            pivot,
            resample: TransformResample::Bilinear,
            mode: TransformMode::FreeTransform,
            anchor: TransformAnchor::Center,
            link_scale: false,
            corner_offsets: [[0.0; 2]; 4],
            warp_mesh: None,
        }
    }

    /// Returns `true` when any corner has a non-zero distort/perspective/skew offset.
    pub fn has_corner_offsets(&self) -> bool {
        self.corner_offsets.iter().any(|[dx, dy]| dx.abs() >= 1e-6 || dy.abs() >= 1e-6)
    }

    /// Returns `true` when a non-identity bicubic warp mesh is active.
    pub fn has_warp(&self) -> bool {
        self.warp_mesh.is_some_and(|w| !w.is_identity())
    }

    /// Returns `true` when the geometric transform is effectively a no-op.
    pub fn is_identity(&self) -> bool {
        self.tx.abs() < 1e-6
            && self.ty.abs() < 1e-6
            && (self.scale_x - 1.0).abs() < 1e-6
            && (self.scale_y - 1.0).abs() < 1e-6
            && self.rotation_deg.abs() < 1e-6
            && self.skew_x_deg.abs() < 1e-6
            && self.skew_y_deg.abs() < 1e-6
            && !self.flip_h
            && !self.flip_v
            && !self.has_corner_offsets()
            && !self.has_warp()
    }

    /// Builds the forward document-space affine matrix:
    /// `T(pivot + t) * R(rot) * Skew(kx, ky) * Scale(sx * flip_h, sy * flip_v) * T(-pivot)`.
    pub fn to_affine(&self) -> Affine {
        let px = self.pivot[0];
        let py = self.pivot[1];
        let sx = self.scale_x.clamp(0.01, 100.0) * if self.flip_h { -1.0 } else { 1.0 };
        let sy = self.scale_y.clamp(0.01, 100.0) * if self.flip_v { -1.0 } else { 1.0 };
        let kx = self.skew_x_deg.clamp(-85.0, 85.0).to_radians().tan();
        let ky = self.skew_y_deg.clamp(-85.0, 85.0).to_radians().tan();
        let rad = self.rotation_deg.to_radians();

        let t_to_origin = Affine::translate((-px, -py));
        let scale = Affine::scale_non_uniform(sx, sy);
        let skew = Affine::new([1.0, ky, kx, 1.0, 0.0, 0.0]);
        let rot = Affine::rotate(rad);
        let t_back = Affine::translate((px + self.tx, py + self.ty));
        t_back * rot * skew * scale * t_to_origin
    }

    /// Computes the transformed destination corners `[TL, TR, BR, BL]` for `src_bounds`.
    pub fn transformed_corners(&self, src_bounds: [f64; 4]) -> [[f64; 2]; 4] {
        let [x0, y0, x1, y1] = src_bounds;
        let src = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
        let m = self.to_affine();
        [
            apply_affine(m, [src[0][0] + self.corner_offsets[0][0], src[0][1] + self.corner_offsets[0][1]]),
            apply_affine(m, [src[1][0] + self.corner_offsets[1][0], src[1][1] + self.corner_offsets[1][1]]),
            apply_affine(m, [src[2][0] + self.corner_offsets[2][0], src[2][1] + self.corner_offsets[2][1]]),
            apply_affine(m, [src[3][0] + self.corner_offsets[3][0], src[3][1] + self.corner_offsets[3][1]]),
        ]
    }

    /// Computes the effective transform matrix (affine fast-path when affine, 3x3 homography when projective).
    /// Returns `None` if `corner_offsets` produces a folded, concave, or degenerate quad.
    pub fn effective_matrix(&self, src_bounds: [f64; 4]) -> Option<TransformMatrix> {
        let affine = self.to_affine();
        if !self.has_corner_offsets() {
            return Some(TransformMatrix::Affine(affine));
        }
        let quad = self.transformed_corners(src_bounds);
        let homography = Homography::from_rect_to_quad(src_bounds, quad)?;
        if let Some(exact_affine) = homography.to_affine() {
            Some(TransformMatrix::Affine(exact_affine))
        } else {
            Some(TransformMatrix::Projective(homography))
        }
    }

    /// Returns `true` when the transform requires a projective homography rather than an affine matrix.
    pub fn is_projective(&self, src_bounds: [f64; 4]) -> bool {
        matches!(self.effective_matrix(src_bounds), Some(TransformMatrix::Projective(_)))
    }

    /// Returns the world-space position of the pivot point (`pivot + translation`).
    pub fn pivot_world(&self) -> [f64; 2] {
        [self.pivot[0] + self.tx, self.pivot[1] + self.ty]
    }
}

/// Row-major 3x3 planar projective homography matrix mapping `(x, y, 1) -> (x', y', w')`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Homography {
    pub m: [f64; 9],
}

impl Homography {
    pub const IDENTITY: Self = Self { m: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0] };

    /// Converts an [`Affine`] matrix into an equivalent 3x3 [`Homography`].
    pub fn from_affine(affine: Affine) -> Self {
        let c = affine.as_coeffs();
        Self { m: [c[0], c[2], c[4], c[1], c[3], c[5], 0.0, 0.0, 1.0] }
    }

    /// Returns the equivalent [`Affine`] when the projective terms are zero (`|g|, |h| < 1e-12`).
    pub fn to_affine(self) -> Option<Affine> {
        let w = self.m[8];
        if w.abs() < 1e-12 {
            return None;
        }
        let inv = 1.0 / w;
        if (self.m[6] * inv).abs() > 1e-12 || (self.m[7] * inv).abs() > 1e-12 {
            return None;
        }
        Some(Affine::new([
            self.m[0] * inv,
            self.m[3] * inv,
            self.m[1] * inv,
            self.m[4] * inv,
            self.m[2] * inv,
            self.m[5] * inv,
        ]))
    }

    /// Builds a 3x3 homography mapping axis-aligned `src_bounds = [x0, y0, x1, y1]` onto
    /// convex `quad = [TL, TR, BR, BL]`. Returns `None` for folded, concave, or degenerate quads.
    pub fn from_rect_to_quad(src_bounds: [f64; 4], quad: [[f64; 2]; 4]) -> Option<Self> {
        let [left, top, right, bottom] = src_bounds;
        let width = right - left;
        let height = bottom - top;
        if width.abs() < 1e-9 || height.abs() < 1e-9 || !is_valid_convex_quad(quad) {
            return None;
        }

        let [x0, y0] = quad[0];
        let [x1, y1] = quad[1];
        let [x2, y2] = quad[2];
        let [x3, y3] = quad[3];

        let dx1 = x1 - x2;
        let dx2 = x3 - x2;
        let dx3 = x0 - x1 + x2 - x3;
        let dy1 = y1 - y2;
        let dy2 = y3 - y2;
        let dy3 = y0 - y1 + y2 - y3;

        let (g, h) = if dx3.abs() > 1e-12 || dy3.abs() > 1e-12 {
            let denom = dx1 * dy2 - dx2 * dy1;
            if denom.abs() < 1e-12 {
                return None;
            }
            ((dx3 * dy2 - dx2 * dy3) / denom, (dx1 * dy3 - dx3 * dy1) / denom)
        } else {
            (0.0, 0.0)
        };

        // Ensure no unit-square corner maps across or onto the projective horizon.
        if 1.0 + g <= 1e-9 || 1.0 + h <= 1e-9 || 1.0 + g + h <= 1e-9 {
            return None;
        }

        let a = x1 - x0 + g * x1;
        let b = x3 - x0 + h * x3;
        let c = x0;
        let d = y1 - y0 + g * y1;
        let e = y3 - y0 + h * y3;
        let f = y0;

        let inv_w = 1.0 / width;
        let inv_h = 1.0 / height;
        Some(Self {
            m: [
                a * inv_w,
                b * inv_h,
                c - a * inv_w * left - b * inv_h * top,
                d * inv_w,
                e * inv_h,
                f - d * inv_w * left - e * inv_h * top,
                g * inv_w,
                h * inv_h,
                1.0 - g * inv_w * left - h * inv_h * top,
            ],
        })
    }

    /// Computes the 3x3 matrix inverse via the adjugate, returning `None` when singular.
    pub fn invert(self) -> Option<Self> {
        let [a, b, c, d, e, f, g, h, i] = self.m;
        let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
        if det.abs() < 1e-12 || !det.is_finite() {
            return None;
        }
        let inv = 1.0 / det;
        Some(Self {
            m: [
                (e * i - f * h) * inv,
                (c * h - b * i) * inv,
                (b * f - c * e) * inv,
                (f * g - d * i) * inv,
                (a * i - c * g) * inv,
                (c * d - a * f) * inv,
                (d * h - e * g) * inv,
                (b * g - a * h) * inv,
                (a * e - b * d) * inv,
            ],
        })
    }

    /// Projects point `p` using homogeneous division, returning `None` if `w <= 1e-9` (on/behind horizon).
    #[inline]
    pub fn apply(self, p: [f64; 2]) -> Option<[f64; 2]> {
        let w = self.m[6] * p[0] + self.m[7] * p[1] + self.m[8];
        if w <= 1e-9 || !w.is_finite() {
            return None;
        }
        let x = (self.m[0] * p[0] + self.m[1] * p[1] + self.m[2]) / w;
        let y = (self.m[3] * p[0] + self.m[4] * p[1] + self.m[5]) / w;
        (x.is_finite() && y.is_finite()).then_some([x, y])
    }
}

/// Effective forward transform representation: exact [`Affine`] fast-path or planar [`Homography`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TransformMatrix {
    Affine(Affine),
    Projective(Homography),
}

impl TransformMatrix {
    #[inline]
    pub fn apply_point(self, p: [f64; 2]) -> Option<[f64; 2]> {
        match self {
            Self::Affine(a) => Some(apply_affine(a, p)),
            Self::Projective(h) => h.apply(p),
        }
    }

    /// Computes the inverse transform matrix, returning `None` when singular.
    pub fn invert(self) -> Option<Self> {
        match self {
            Self::Affine(a) => {
                if a.determinant().abs() < 1e-9 || !a.determinant().is_finite() {
                    return None;
                }
                Some(Self::Affine(a.inverse()))
            }
            Self::Projective(h) => h.invert().map(Self::Projective),
        }
    }

    /// Returns `(dx, dy)` when the transform is an axis-aligned integer pixel translation.
    pub fn integer_translation(self) -> Option<(i32, i32)> {
        let Self::Affine(affine) = self else {
            return None;
        };
        let c = affine.as_coeffs();
        let is_unit_linear =
            (c[0] - 1.0).abs() < 1e-6 && c[1].abs() < 1e-6 && c[2].abs() < 1e-6 && (c[3] - 1.0).abs() < 1e-6;
        if !is_unit_linear {
            return None;
        }
        let dx = c[4].round();
        let dy = c[5].round();
        if (c[4] - dx).abs() < 1e-6 && (c[5] - dy).abs() < 1e-6 { Some((dx as i32, dy as i32)) } else { None }
    }
}

/// Returns winding sign (`1` or `-1`) when `quad = [TL, TR, BR, BL]` is strictly convex, or `0` if
/// concave, self-crossing, collapsed, or non-finite.
pub fn quad_winding(quad: [[f64; 2]; 4]) -> i8 {
    for [x, y] in quad {
        if !x.is_finite() || !y.is_finite() {
            return 0;
        }
    }
    let mut sign: i8 = 0;
    for i in 0..4 {
        let a = quad[i];
        let b = quad[(i + 1) & 3];
        let c = quad[(i + 2) & 3];
        let cross = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
        if cross.abs() <= 1e-6 {
            return 0;
        }
        let s = if cross > 0.0 { 1 } else { -1 };
        if sign == 0 {
            sign = s;
        } else if sign != s {
            return 0;
        }
    }
    sign
}

/// Returns `true` when `quad = [TL, TR, BR, BL]` is strictly convex and non-degenerate.
pub fn is_valid_convex_quad(quad: [[f64; 2]; 4]) -> bool {
    quad_winding(quad) != 0
}

#[inline]
pub fn midpoint(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5]
}

#[inline]
pub fn apply_affine(m: Affine, p: [f64; 2]) -> [f64; 2] {
    let pt = m * Point::new(p[0], p[1]);
    [pt.x, pt.y]
}

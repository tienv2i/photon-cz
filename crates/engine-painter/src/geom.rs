//! Pure geometry & vector anchor path primitives (`L2`, zero GUI, `#![forbid(unsafe_code)]`).
//!
//! Adapted from `storytold/photocraft/crates/geom` & `storytold/vectorcraft/crates/geom`
//! (`MIT OR Apache-2.0`) so raster layers and vector shape/pen tools share a single coordinate kernel.

pub use kurbo::{Affine, BezPath, CubicBez, Point, Rect as BezRect, Size as BezSize, Vec2};
use serde::{Deserialize, Serialize};

/// Edge length of one sparse raster tile in pixels.
pub const TILE_SIZE: i32 = 256;

/// Integer pixel size (`width × height`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PixelSize {
    pub width: u32,
    pub height: u32,
}

impl PixelSize {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    pub const fn area(self) -> u64 {
        self.width as u64 * self.height as u64
    }

    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }
}

/// Half-open integer rectangle `[x0, x1) × [y0, y1)` allowing negative unbounded layer coords.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PixelRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl PixelRect {
    pub const EMPTY: Self = Self { x0: 0, y0: 0, x1: 0, y1: 0 };

    pub const fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    pub fn from_xywh(x: i32, y: i32, w: u32, h: u32) -> Self {
        let x1 = (i64::from(x) + i64::from(w)).min(i64::from(i32::MAX)) as i32;
        let y1 = (i64::from(y) + i64::from(h)).min(i64::from(i32::MAX)) as i32;
        Self::new(x, y, x1, y1)
    }

    pub fn from_size(size: PixelSize) -> Self {
        Self::from_xywh(0, 0, size.width, size.height)
    }

    pub const fn width(&self) -> u32 {
        if self.x1 > self.x0 { self.x1.abs_diff(self.x0) } else { 0 }
    }

    pub const fn height(&self) -> u32 {
        if self.y1 > self.y0 { self.y1.abs_diff(self.y0) } else { 0 }
    }

    pub const fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    pub const fn contains_point(&self, x: i32, y: i32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }

    pub fn union(&self, other: &Self) -> Self {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        Self::new(self.x0.min(other.x0), self.y0.min(other.y0), self.x1.max(other.x1), self.y1.max(other.y1))
    }

    pub fn intersect(&self, other: &Self) -> Self {
        let x0 = self.x0.max(other.x0);
        let y0 = self.y0.max(other.y0);
        let x1 = self.x1.min(other.x1);
        let y1 = self.y1.min(other.y1);
        if x1 <= x0 || y1 <= y0 { Self::EMPTY } else { Self::new(x0, y0, x1, y1) }
    }

    pub const fn translate(self, dx: i32, dy: i32) -> Self {
        if self.is_empty() {
            return Self::EMPTY;
        }
        Self::new(
            self.x0.saturating_add(dx),
            self.y0.saturating_add(dy),
            self.x1.saturating_add(dx),
            self.y1.saturating_add(dy),
        )
    }

    pub const fn inflate(self, pad: i32) -> Self {
        if self.is_empty() {
            return Self::EMPTY;
        }
        Self::new(
            self.x0.saturating_sub(pad),
            self.y0.saturating_sub(pad),
            self.x1.saturating_add(pad),
            self.y1.saturating_add(pad),
        )
    }
}

/// Anchor continuity kind for editable vector Bézier paths.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorKind {
    #[default]
    Corner,
    Smooth,
    Symmetric,
}

/// One anchor with absolute handle positions on a subpath.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub pos: [f64; 2],
    pub handle_in: [f64; 2],
    pub handle_out: [f64; 2],
    pub kind: AnchorKind,
}

/// Closed or open sequence of Bézier [`Anchor`]s.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SubPath {
    pub anchors: Vec<Anchor>,
    pub closed: bool,
}

/// Editable compound path convertible to [`kurbo::BezPath`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PathData {
    pub subpaths: Vec<SubPath>,
}

impl PathData {
    pub fn to_bez_path(&self) -> BezPath {
        let mut path = BezPath::new();
        for sp in &self.subpaths {
            let Some(first) = sp.anchors.first() else {
                continue;
            };
            path.move_to(Point::new(first.pos[0], first.pos[1]));
            for pair in sp.anchors.windows(2) {
                push_segment(&mut path, &pair[0], &pair[1]);
            }
            if sp.closed && sp.anchors.len() >= 2 {
                if let Some(last) = sp.anchors.last() {
                    push_segment(&mut path, last, first);
                }
                path.close_path();
            }
        }
        path
    }
}

fn push_segment(path: &mut BezPath, a: &Anchor, b: &Anchor) {
    let straight_out = (a.handle_out[0] - a.pos[0]).hypot(a.handle_out[1] - a.pos[1]) < 1e-6;
    let straight_in = (b.handle_in[0] - b.pos[0]).hypot(b.handle_in[1] - b.pos[1]) < 1e-6;
    if straight_out && straight_in {
        path.line_to(Point::new(b.pos[0], b.pos[1]));
    } else {
        path.curve_to(
            Point::new(a.handle_out[0], a.handle_out[1]),
            Point::new(b.handle_in[0], b.handle_in[1]),
            Point::new(b.pos[0], b.pos[1]),
        );
    }
}

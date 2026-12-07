//! Unified vector icon geometry and 4x4 supersampled rasterizer (`L4`, zero GUI).
//!
//! Used by both `ui-egui` (native vector painting) and `ui-iced` (cached 4x4 SSAA RGBA bitmaps)
//! so every icon looks crisp and visually consistent across backends.

use std::f32::consts::TAU;

use photon_cz_engine_ui::{IconId, Rgba8};

/// Normalized `[0.0..1.0]` vector primitive for shared cross-backend icon rendering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IconPrimitive {
    Segment { a: [f32; 2], b: [f32; 2], width: f32 },
    CircleStroke { center: [f32; 2], radius: f32, width: f32 },
    CircleFill { center: [f32; 2], radius: f32 },
    ArcStroke { center: [f32; 2], radius: f32, start_deg: f32, end_deg: f32, width: f32 },
    TriangleFill { a: [f32; 2], b: [f32; 2], c: [f32; 2] },
}

pub const ALL_ICONS: &[IconId] = &[
    IconId::Open,
    IconId::Export,
    IconId::Print,
    IconId::Help,
    IconId::ZoomIn,
    IconId::ZoomOut,
    IconId::ZoomActual,
    IconId::ZoomFit,
    IconId::Prev,
    IconId::Play,
    IconId::Pause,
    IconId::Next,
    IconId::RotateRight,
    IconId::RotateLeft,
    IconId::RotateReset,
    IconId::Filmstrip,
    IconId::Fullscreen,
    IconId::Settings,
    IconId::ChevronLeft,
    IconId::ChevronRight,
    IconId::Minimize,
    IconId::Maximize,
    IconId::Close,
    IconId::Trash,
];

/// Returns normalized `[0.0..1.0]` vector primitives describing `icon`.
pub fn icon_primitives(icon: IconId) -> Vec<IconPrimitive> {
    let w = 0.095;
    match icon {
        IconId::ZoomIn => vec![
            IconPrimitive::CircleStroke { center: [0.43, 0.43], radius: 0.27, width: w },
            IconPrimitive::Segment { a: [0.63, 0.63], b: [0.87, 0.87], width: 0.11 },
            IconPrimitive::Segment { a: [0.31, 0.43], b: [0.55, 0.43], width: 0.085 },
            IconPrimitive::Segment { a: [0.43, 0.31], b: [0.43, 0.55], width: 0.085 },
        ],
        IconId::ZoomOut => vec![
            IconPrimitive::CircleStroke { center: [0.43, 0.43], radius: 0.27, width: w },
            IconPrimitive::Segment { a: [0.63, 0.63], b: [0.87, 0.87], width: 0.11 },
            IconPrimitive::Segment { a: [0.31, 0.43], b: [0.55, 0.43], width: 0.085 },
        ],
        IconId::ZoomFit => vec![
            // Inner frame + 4 outward direction triangles/ticks matching the Photo Viewer fit control
            IconPrimitive::Segment { a: [0.36, 0.38], b: [0.64, 0.38], width: 0.08 },
            IconPrimitive::Segment { a: [0.64, 0.38], b: [0.64, 0.62], width: 0.08 },
            IconPrimitive::Segment { a: [0.64, 0.62], b: [0.36, 0.62], width: 0.08 },
            IconPrimitive::Segment { a: [0.36, 0.62], b: [0.36, 0.38], width: 0.08 },
            IconPrimitive::TriangleFill { a: [0.50, 0.13], b: [0.40, 0.26], c: [0.60, 0.26] },
            IconPrimitive::TriangleFill { a: [0.50, 0.87], b: [0.40, 0.74], c: [0.60, 0.74] },
            IconPrimitive::TriangleFill { a: [0.13, 0.50], b: [0.26, 0.40], c: [0.26, 0.60] },
            IconPrimitive::TriangleFill { a: [0.87, 0.50], b: [0.74, 0.40], c: [0.74, 0.60] },
        ],
        IconId::ZoomActual => vec![
            // Crisp `1:1` symbol
            IconPrimitive::Segment { a: [0.23, 0.34], b: [0.32, 0.26], width: 0.085 },
            IconPrimitive::Segment { a: [0.32, 0.26], b: [0.32, 0.74], width: 0.09 },
            IconPrimitive::CircleFill { center: [0.50, 0.40], radius: 0.055 },
            IconPrimitive::CircleFill { center: [0.50, 0.62], radius: 0.055 },
            IconPrimitive::Segment { a: [0.66, 0.34], b: [0.75, 0.26], width: 0.085 },
            IconPrimitive::Segment { a: [0.75, 0.26], b: [0.75, 0.74], width: 0.09 },
        ],
        IconId::Prev => vec![
            IconPrimitive::Segment { a: [0.26, 0.24], b: [0.26, 0.76], width: 0.10 },
            IconPrimitive::TriangleFill { a: [0.36, 0.50], b: [0.76, 0.23], c: [0.76, 0.77] },
        ],
        IconId::Next => vec![
            IconPrimitive::TriangleFill { a: [0.64, 0.50], b: [0.24, 0.23], c: [0.24, 0.77] },
            IconPrimitive::Segment { a: [0.74, 0.24], b: [0.74, 0.76], width: 0.10 },
        ],
        IconId::Play => vec![IconPrimitive::TriangleFill { a: [0.78, 0.50], b: [0.32, 0.22], c: [0.32, 0.78] }],
        IconId::Pause => vec![
            IconPrimitive::Segment { a: [0.37, 0.24], b: [0.37, 0.76], width: 0.14 },
            IconPrimitive::Segment { a: [0.63, 0.24], b: [0.63, 0.76], width: 0.14 },
        ],
        IconId::RotateLeft => vec![
            IconPrimitive::ArcStroke { center: [0.51, 0.53], radius: 0.29, start_deg: 215.0, end_deg: 465.0, width: w },
            IconPrimitive::TriangleFill { a: [0.20, 0.42], b: [0.20, 0.20], c: [0.40, 0.34] },
        ],
        IconId::RotateRight => vec![
            IconPrimitive::ArcStroke { center: [0.49, 0.53], radius: 0.29, start_deg: 75.0, end_deg: 325.0, width: w },
            IconPrimitive::TriangleFill { a: [0.80, 0.42], b: [0.80, 0.20], c: [0.60, 0.34] },
        ],
        IconId::RotateReset => vec![
            IconPrimitive::CircleStroke { center: [0.50, 0.50], radius: 0.27, width: w },
            IconPrimitive::CircleFill { center: [0.50, 0.50], radius: 0.08 },
        ],
        IconId::Trash => vec![
            // Top handle & lid
            IconPrimitive::Segment { a: [0.39, 0.16], b: [0.61, 0.16], width: 0.08 },
            IconPrimitive::Segment { a: [0.20, 0.27], b: [0.80, 0.27], width: 0.09 },
            // Tapered bin walls
            IconPrimitive::Segment { a: [0.28, 0.29], b: [0.33, 0.85], width: 0.085 },
            IconPrimitive::Segment { a: [0.72, 0.29], b: [0.67, 0.85], width: 0.085 },
            IconPrimitive::Segment { a: [0.33, 0.85], b: [0.67, 0.85], width: 0.085 },
            // Inner vertical flutes
            IconPrimitive::Segment { a: [0.44, 0.41], b: [0.45, 0.73], width: 0.075 },
            IconPrimitive::Segment { a: [0.56, 0.41], b: [0.55, 0.73], width: 0.075 },
        ],
        other => chrome_primitives(other, w),
    }
}

fn chrome_primitives(icon: IconId, w: f32) -> Vec<IconPrimitive> {
    match icon {
        IconId::ChevronLeft => vec![
            IconPrimitive::Segment { a: [0.64, 0.22], b: [0.34, 0.50], width: 0.11 },
            IconPrimitive::Segment { a: [0.34, 0.50], b: [0.64, 0.78], width: 0.11 },
        ],
        IconId::ChevronRight => vec![
            IconPrimitive::Segment { a: [0.36, 0.22], b: [0.66, 0.50], width: 0.11 },
            IconPrimitive::Segment { a: [0.66, 0.50], b: [0.36, 0.78], width: 0.11 },
        ],
        IconId::Minimize => vec![IconPrimitive::Segment { a: [0.22, 0.76], b: [0.78, 0.76], width: 0.11 }],
        IconId::Maximize => vec![
            IconPrimitive::Segment { a: [0.22, 0.22], b: [0.78, 0.22], width: 0.10 },
            IconPrimitive::Segment { a: [0.78, 0.22], b: [0.78, 0.78], width: 0.10 },
            IconPrimitive::Segment { a: [0.78, 0.78], b: [0.22, 0.78], width: 0.10 },
            IconPrimitive::Segment { a: [0.22, 0.78], b: [0.22, 0.22], width: 0.10 },
        ],
        IconId::Close => vec![
            IconPrimitive::Segment { a: [0.24, 0.24], b: [0.76, 0.76], width: 0.11 },
            IconPrimitive::Segment { a: [0.76, 0.24], b: [0.24, 0.76], width: 0.11 },
        ],
        IconId::Filmstrip => vec![
            IconPrimitive::Segment { a: [0.16, 0.24], b: [0.84, 0.24], width: w },
            IconPrimitive::Segment { a: [0.84, 0.24], b: [0.84, 0.76], width: w },
            IconPrimitive::Segment { a: [0.84, 0.76], b: [0.16, 0.76], width: w },
            IconPrimitive::Segment { a: [0.16, 0.76], b: [0.16, 0.24], width: w },
            IconPrimitive::Segment { a: [0.38, 0.24], b: [0.38, 0.76], width: 0.075 },
            IconPrimitive::Segment { a: [0.62, 0.24], b: [0.62, 0.76], width: 0.075 },
        ],
        IconId::Fullscreen => vec![
            IconPrimitive::Segment { a: [0.18, 0.36], b: [0.18, 0.18], width: w },
            IconPrimitive::Segment { a: [0.18, 0.18], b: [0.36, 0.18], width: w },
            IconPrimitive::Segment { a: [0.64, 0.18], b: [0.82, 0.18], width: w },
            IconPrimitive::Segment { a: [0.82, 0.18], b: [0.82, 0.36], width: w },
            IconPrimitive::Segment { a: [0.82, 0.64], b: [0.82, 0.82], width: w },
            IconPrimitive::Segment { a: [0.82, 0.82], b: [0.64, 0.82], width: w },
            IconPrimitive::Segment { a: [0.36, 0.82], b: [0.18, 0.82], width: w },
            IconPrimitive::Segment { a: [0.18, 0.82], b: [0.18, 0.64], width: w },
        ],
        IconId::Settings => vec![
            IconPrimitive::CircleStroke { center: [0.50, 0.50], radius: 0.21, width: 0.10 },
            IconPrimitive::Segment { a: [0.50, 0.14], b: [0.50, 0.24], width: 0.10 },
            IconPrimitive::Segment { a: [0.50, 0.76], b: [0.50, 0.86], width: 0.10 },
            IconPrimitive::Segment { a: [0.14, 0.50], b: [0.24, 0.50], width: 0.10 },
            IconPrimitive::Segment { a: [0.76, 0.50], b: [0.86, 0.50], width: 0.10 },
            IconPrimitive::Segment { a: [0.25, 0.25], b: [0.32, 0.32], width: 0.10 },
            IconPrimitive::Segment { a: [0.68, 0.68], b: [0.75, 0.75], width: 0.10 },
            IconPrimitive::Segment { a: [0.75, 0.25], b: [0.68, 0.32], width: 0.10 },
            IconPrimitive::Segment { a: [0.32, 0.68], b: [0.25, 0.75], width: 0.10 },
        ],
        IconId::Open => vec![
            IconPrimitive::Segment { a: [0.16, 0.26], b: [0.42, 0.26], width: w },
            IconPrimitive::Segment { a: [0.42, 0.26], b: [0.50, 0.36], width: w },
            IconPrimitive::Segment { a: [0.50, 0.36], b: [0.84, 0.36], width: w },
            IconPrimitive::Segment { a: [0.84, 0.36], b: [0.84, 0.76], width: w },
            IconPrimitive::Segment { a: [0.84, 0.76], b: [0.16, 0.76], width: w },
            IconPrimitive::Segment { a: [0.16, 0.76], b: [0.16, 0.26], width: w },
        ],
        IconId::Export => vec![
            IconPrimitive::Segment { a: [0.50, 0.62], b: [0.50, 0.20], width: w },
            IconPrimitive::TriangleFill { a: [0.50, 0.16], b: [0.34, 0.34], c: [0.66, 0.34] },
            IconPrimitive::Segment { a: [0.22, 0.58], b: [0.22, 0.80], width: w },
            IconPrimitive::Segment { a: [0.22, 0.80], b: [0.78, 0.80], width: w },
            IconPrimitive::Segment { a: [0.78, 0.80], b: [0.78, 0.58], width: w },
        ],
        IconId::Print => vec![
            IconPrimitive::Segment { a: [0.32, 0.20], b: [0.68, 0.20], width: w },
            IconPrimitive::Segment { a: [0.32, 0.20], b: [0.32, 0.40], width: w },
            IconPrimitive::Segment { a: [0.68, 0.20], b: [0.68, 0.40], width: w },
            IconPrimitive::Segment { a: [0.18, 0.40], b: [0.82, 0.40], width: w },
            IconPrimitive::Segment { a: [0.82, 0.40], b: [0.82, 0.68], width: w },
            IconPrimitive::Segment { a: [0.18, 0.40], b: [0.18, 0.68], width: w },
            IconPrimitive::Segment { a: [0.32, 0.62], b: [0.68, 0.62], width: w },
            IconPrimitive::Segment { a: [0.32, 0.62], b: [0.32, 0.82], width: w },
            IconPrimitive::Segment { a: [0.68, 0.62], b: [0.68, 0.82], width: w },
            IconPrimitive::Segment { a: [0.32, 0.82], b: [0.68, 0.82], width: w },
        ],
        IconId::Help => vec![
            IconPrimitive::ArcStroke { center: [0.50, 0.38], radius: 0.16, start_deg: 180.0, end_deg: 410.0, width: w },
            IconPrimitive::Segment { a: [0.58, 0.50], b: [0.50, 0.62], width: w },
            IconPrimitive::CircleFill { center: [0.50, 0.78], radius: 0.065 },
        ],
        _ => vec![IconPrimitive::CircleStroke { center: [0.50, 0.50], radius: 0.26, width: w }],
    }
}

/// Rasterizes `icon` into tight RGBA8 bytes (`size_px * size_px * 4`) using 4x4 subpixel supersampling.
pub fn rasterize_icon_rgba(icon: IconId, size_px: u32, color: Rgba8) -> Vec<u8> {
    let size = size_px.max(4) as usize;
    let prims = icon_primitives(icon);
    let mut out = vec![0u8; size * size * 4];
    let inv = 1.0 / size as f32;
    let base_alpha = color.a as f32 / 255.0;

    for py in 0..size {
        for px in 0..size {
            let mut hits = 0u32;
            for sy in 0..4 {
                for sx in 0..4 {
                    let u = (px as f32 + (sx as f32 + 0.5) * 0.25) * inv;
                    let v = (py as f32 + (sy as f32 + 0.5) * 0.25) * inv;
                    if prims.iter().any(|p| hit_primitive(*p, u, v)) {
                        hits += 1;
                    }
                }
            }
            if hits > 0 {
                let cov = (hits as f32 / 16.0) * base_alpha;
                let idx = (py * size + px) * 4;
                out[idx] = color.r;
                out[idx + 1] = color.g;
                out[idx + 2] = color.b;
                out[idx + 3] = (cov * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

fn hit_primitive(prim: IconPrimitive, u: f32, v: f32) -> bool {
    match prim {
        IconPrimitive::Segment { a, b, width } => dist_to_segment([u, v], a, b) <= width * 0.5,
        IconPrimitive::CircleStroke { center, radius, width } => {
            let dx = u - center[0];
            let dy = v - center[1];
            ((dx * dx + dy * dy).sqrt() - radius).abs() <= width * 0.5
        }
        IconPrimitive::CircleFill { center, radius } => {
            let dx = u - center[0];
            let dy = v - center[1];
            dx * dx + dy * dy <= radius * radius
        }
        IconPrimitive::ArcStroke { center, radius, start_deg, end_deg, width } => {
            let dx = u - center[0];
            let dy = v - center[1];
            if ((dx * dx + dy * dy).sqrt() - radius).abs() > width * 0.5 {
                return false;
            }
            let ang = dy.atan2(dx).rem_euclid(TAU).to_degrees();
            let s = start_deg.rem_euclid(360.0);
            let span = (end_deg - start_deg).clamp(0.0, 360.0);
            let rel = (ang - s).rem_euclid(360.0);
            rel <= span
        }
        IconPrimitive::TriangleFill { a, b, c } => point_in_triangle([u, v], a, b, c),
    }
}

fn dist_to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let abx = b[0] - a[0];
    let aby = b[1] - a[1];
    let apx = p[0] - a[0];
    let apy = p[1] - a[1];
    let len_sq = abx * abx + aby * aby;
    let t = if len_sq <= 1e-8 { 0.0 } else { ((apx * abx + apy * aby) / len_sq).clamp(0.0, 1.0) };
    let dx = p[0] - (a[0] + abx * t);
    let dy = p[1] - (a[1] + aby * t);
    (dx * dx + dy * dy).sqrt()
}

fn point_in_triangle(p: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> bool {
    let c1 = cross(a, b, p);
    let c2 = cross(b, c, p);
    let c3 = cross(c, a, p);
    (c1 >= 0.0 && c2 >= 0.0 && c3 >= 0.0) || (c1 <= 0.0 && c2 <= 0.0 && c3 <= 0.0)
}

fn cross(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

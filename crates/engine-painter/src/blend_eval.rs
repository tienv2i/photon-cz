//! Live Vector Blend evaluation: curve-preserving Cubic Bézier interpolation,
//! arc-length Spine sampling, `AlignToPath` orientation, Easing, and Color Shift (`L2`, zero GUI).

use photon_painter_engine_ui::Rgba8;

use crate::blend_spec::{BlendOrientation, BlendSpacing, BlendSpec};
use crate::doc::{LayerKind, LayerNode};
use crate::geom::PixelRect;
use crate::shapes::{ShapeStroke, VectorKnot, VectorLayerData, VectorPath, VectorSubpath};
use crate::surface::TiledSurface;
use crate::vector::{FillRule, PathOp};

type Pt = [f64; 2];

fn lerp_f64(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn lerp_pt(a: Pt, b: Pt, t: f64) -> Pt {
    [lerp_f64(a[0], b[0], t), lerp_f64(a[1], b[1], t)]
}

fn dist2(a: Pt, b: Pt) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    dx * dx + dy * dy
}

fn lerp_u8(a: u8, b: u8, t: f64) -> u8 {
    (f64::from(a) + (f64::from(b) - f64::from(a)) * t).round().clamp(0.0, 255.0) as u8
}

fn lerp_rgba(a: Rgba8, b: Rgba8, t: f64) -> Rgba8 {
    Rgba8::rgba(lerp_u8(a.r, b.r, t), lerp_u8(a.g, b.g, t), lerp_u8(a.b, b.b, t), lerp_u8(a.a, b.a, t))
}

fn lerp_fill(a: Option<Rgba8>, b: Option<Rgba8>, t: f64) -> Option<Rgba8> {
    match (a, b) {
        (Some(ca), Some(cb)) => Some(lerp_rgba(ca, cb, t)),
        (Some(ca), None) => Some(lerp_rgba(ca, Rgba8::rgba(ca.r, ca.g, ca.b, 0), t)),
        (None, Some(cb)) => Some(lerp_rgba(Rgba8::rgba(cb.r, cb.g, cb.b, 0), cb, t)),
        (None, None) => None,
    }
}

fn lerp_stroke(a: Option<ShapeStroke>, b: Option<ShapeStroke>, t: f64) -> Option<ShapeStroke> {
    let a_on = a.filter(|s| s.enabled && s.width > 0.0);
    let b_on = b.filter(|s| s.enabled && s.width > 0.0);
    match (a_on, b_on) {
        (Some(sa), Some(sb)) => Some(ShapeStroke {
            enabled: true,
            width: lerp_f64(f64::from(sa.width), f64::from(sb.width), t) as f32,
            color: lerp_rgba(sa.color, sb.color, t),
            ..sa
        }),
        (Some(sa), None) => Some(ShapeStroke {
            enabled: true,
            width: (f64::from(sa.width) * (1.0 - t)).max(0.25) as f32,
            color: lerp_rgba(sa.color, Rgba8::rgba(sa.color.r, sa.color.g, sa.color.b, 0), t),
            ..sa
        }),
        (None, Some(sb)) => Some(ShapeStroke {
            enabled: true,
            width: (f64::from(sb.width) * t).max(0.25) as f32,
            color: lerp_rgba(Rgba8::rgba(sb.color.r, sb.color.g, sb.color.b, 0), sb.color, t),
            ..sb
        }),
        (None, None) => None,
    }
}

/// Center of a [`VectorPath`] computed from its knot bounding box.
pub(crate) fn path_center(path: &VectorPath) -> Pt {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for sub in &path.subpaths {
        for k in &sub.knots {
            min_x = min_x.min(k.anchor[0]);
            min_y = min_y.min(k.anchor[1]);
            max_x = max_x.max(k.anchor[0]);
            max_y = max_y.max(k.anchor[1]);
        }
    }
    if !min_x.is_finite() { [0.0, 0.0] } else { [(min_x + max_x) * 0.5, (min_y + max_y) * 0.5] }
}

/// Default straight-line spine connecting the centers of all key vector layers.
pub(crate) fn effective_spine_path(keys: &[LayerNode], spec: &BlendSpec) -> VectorPath {
    if let Some(spine) = &spec.spine {
        return spine.clone();
    }
    let knots: Vec<VectorKnot> = keys
        .iter()
        .filter_map(|k| match &k.kind {
            LayerKind::Vector(v) => {
                let c = path_center(&v.path);
                Some(VectorKnot::corner(c[0], c[1]))
            }
            _ => None,
        })
        .collect();
    let sub = VectorSubpath { knots, closed: false, op: PathOp::Combine };
    VectorPath { subpaths: vec![sub], fill_rule: FillRule::NonZero, inverted: false }
}

/// Reverse the knot direction and swap handles of every subpath in a [`VectorPath`].
pub(crate) fn reverse_vector_path(path: &mut VectorPath) {
    for sub in &mut path.subpaths {
        sub.knots.reverse();
        for k in &mut sub.knots {
            std::mem::swap(&mut k.in_ctrl, &mut k.out_ctrl);
        }
    }
}

/// Arc-length parameterized sampler over a [`VectorPath`] spine.
struct SpineSampler {
    pts: Vec<Pt>,
    cum: Vec<f64>,
    total: f64,
}

impl SpineSampler {
    fn from_path(path: &VectorPath) -> Self {
        let Some(sub) = path.subpaths.first() else {
            return Self { pts: Vec::new(), cum: Vec::new(), total: 0.0 };
        };
        let (raw, closed) = sub.to_polyline(0.5);
        let mut pts: Vec<Pt> = raw.into_iter().map(|(x, y)| [x, y]).collect();
        if closed
            && let (Some(&first), Some(&last)) = (pts.first(), pts.last())
            && dist2(first, last) > 1e-9
        {
            pts.push(first);
        }
        let mut cum = Vec::with_capacity(pts.len());
        let mut acc = 0.0_f64;
        if !pts.is_empty() {
            cum.push(0.0);
            for w in pts.windows(2) {
                acc += (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
                cum.push(acc);
            }
        }
        Self { pts, cum, total: acc }
    }

    /// Sample `(position, tangent_angle_rad)` at normalized arc-length fraction `frac` (`0..=1`).
    fn sample(&self, frac: f64) -> (Pt, f64) {
        if self.pts.is_empty() {
            return ([0.0, 0.0], 0.0);
        }
        if self.pts.len() == 1 || self.total <= 1e-9 {
            return (self.pts[0], 0.0);
        }
        let target = self.total * frac.clamp(0.0, 1.0);
        let mut idx = 0usize;
        while idx + 2 < self.cum.len() && self.cum[idx + 1] < target {
            idx += 1;
        }
        let s0 = self.cum[idx];
        let s1 = self.cum[idx + 1];
        let p0 = self.pts[idx];
        let p1 = self.pts[idx + 1];
        let local = if (s1 - s0) > 1e-9 { ((target - s0) / (s1 - s0)).clamp(0.0, 1.0) } else { 0.0 };
        let pos = lerp_pt(p0, p1, local);
        let angle = (p1[1] - p0[1]).atan2(p1[0] - p0[0]);
        (pos, angle)
    }
}

/// Split cubic Bézier `(p0, c1, c2, p3)` at `t = 0.5` via exact de Casteljau subdivision.
fn split_cubic_mid(p0: Pt, c1: Pt, c2: Pt, p3: Pt) -> (Pt, Pt, Pt, Pt, Pt) {
    let q0 = lerp_pt(p0, c1, 0.5);
    let q1 = lerp_pt(c1, c2, 0.5);
    let q2 = lerp_pt(c2, p3, 0.5);
    let r0 = lerp_pt(q0, q1, 0.5);
    let r1 = lerp_pt(q1, q2, 0.5);
    let mid = lerp_pt(r0, r1, 0.5);
    (q0, r0, mid, r1, q2)
}

/// Subdivide the longest Bézier segments of `sub` until it has `target_len` knots,
/// preserving the exact cubic curve geometry.
fn subdivide_knots(sub: &VectorSubpath, target_len: usize) -> Vec<VectorKnot> {
    let mut knots = sub.knots.clone();
    if knots.len() < 2 || knots.len() >= target_len {
        return knots;
    }
    let closed = sub.closed;
    while knots.len() < target_len {
        let seg_count = if closed { knots.len() } else { knots.len() - 1 };
        let mut best_seg = 0usize;
        let mut best_len = -1.0_f64;
        for i in 0..seg_count {
            let j = (i + 1) % knots.len();
            let d = dist2(knots[i].anchor, knots[j].anchor);
            if d > best_len {
                best_len = d;
                best_seg = i;
            }
        }
        let j = (best_seg + 1) % knots.len();
        let (p0, c1, c2, p3) = (knots[best_seg].anchor, knots[best_seg].out_ctrl, knots[j].in_ctrl, knots[j].anchor);
        let (q0, r0, mid, r1, q2) = split_cubic_mid(p0, c1, c2, p3);
        knots[best_seg].out_ctrl = q0;
        knots[j].in_ctrl = q2;
        let width_scale = (knots[best_seg].width_scale + knots[j].width_scale) * 0.5;
        let smooth = dist2(r0, mid) > 1e-6 || dist2(r1, mid) > 1e-6;
        let mid_knot = VectorKnot { anchor: mid, in_ctrl: r0, out_ctrl: r1, smooth, symmetric: false, width_scale };
        knots.insert(best_seg + 1, mid_knot);
    }
    knots
}

fn rotate_knots(knots: &[VectorKnot], shift: usize, rev: bool) -> Vec<VectorKnot> {
    let n = knots.len();
    if n == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let idx = if rev { (n + shift - i) % n } else { (shift + i) % n };
        let mut k = knots[idx];
        if rev {
            std::mem::swap(&mut k.in_ctrl, &mut k.out_ctrl);
        }
        out.push(k);
    }
    out
}

fn align_closed_knots(
    a: &[VectorKnot],
    b: &[VectorKnot],
    start_a: Option<usize>,
    start_b: Option<usize>,
) -> (Vec<VectorKnot>, Vec<VectorKnot>) {
    let n = a.len();
    if n == 0 || b.len() != n {
        return (a.to_vec(), b.to_vec());
    }
    let a_rot = match start_a {
        Some(sa) => rotate_knots(a, sa % n, false),
        None => a.to_vec(),
    };
    if let Some(sb) = start_b {
        return (a_rot, rotate_knots(b, sb % n, false));
    }
    let mut best_cost = f64::INFINITY;
    let mut best_shift = 0usize;
    let mut best_rev = false;
    for rev in [false, true] {
        for shift in 0..n {
            let mut cost = 0.0_f64;
            for (i, ka) in a_rot.iter().enumerate() {
                let bi = if rev { (n + shift - i) % n } else { (shift + i) % n };
                cost += dist2(ka.anchor, b[bi].anchor);
            }
            if cost < best_cost {
                best_cost = cost;
                best_shift = shift;
                best_rev = rev;
            }
        }
    }
    (a_rot, rotate_knots(b, best_shift, best_rev))
}

fn lerp_knot(a: VectorKnot, b: VectorKnot, t: f64) -> VectorKnot {
    VectorKnot {
        anchor: lerp_pt(a.anchor, b.anchor, t),
        in_ctrl: lerp_pt(a.in_ctrl, b.in_ctrl, t),
        out_ctrl: lerp_pt(a.out_ctrl, b.out_ctrl, t),
        smooth: a.smooth || b.smooth,
        symmetric: a.symmetric && b.symmetric,
        width_scale: lerp_f64(f64::from(a.width_scale), f64::from(b.width_scale), t) as f32,
    }
}

fn transform_path(path: &mut VectorPath, shift: Pt, origin: Pt, angle_rad: f64) {
    let rotate = angle_rad.abs() > 1e-6;
    let (sin_a, cos_a) = if rotate { angle_rad.sin_cos() } else { (0.0, 1.0) };
    let xform = |p: Pt| -> Pt {
        let mut q = [p[0] + shift[0], p[1] + shift[1]];
        if rotate {
            let dx = q[0] - origin[0];
            let dy = q[1] - origin[1];
            q = [origin[0] + dx * cos_a - dy * sin_a, origin[1] + dx * sin_a + dy * cos_a];
        }
        q
    };
    for sub in &mut path.subpaths {
        for k in &mut sub.knots {
            k.anchor = xform(k.anchor);
            k.in_ctrl = xform(k.in_ctrl);
            k.out_ctrl = xform(k.out_ctrl);
        }
    }
}

fn rgba_max_delta(a: Option<Rgba8>, b: Option<Rgba8>) -> u32 {
    match (a, b) {
        (Some(ca), Some(cb)) => {
            let dr = ca.r.abs_diff(cb.r);
            let dg = ca.g.abs_diff(cb.g);
            let db = ca.b.abs_diff(cb.b);
            let da = ca.a.abs_diff(cb.a);
            u32::from(dr.max(dg).max(db).max(da))
        }
        (Some(c), None) | (None, Some(c)) => u32::from(c.a),
        (None, None) => 0,
    }
}

fn step_count_between(a: &VectorLayerData, b: &VectorLayerData, seg_len: f64, spacing: BlendSpacing) -> usize {
    match spacing {
        BlendSpacing::Steps(n) => (n as usize).clamp(1, 1000),
        BlendSpacing::Distance(d) => {
            let dist = if d.is_finite() && d > 0.0 { d.max(0.5) } else { 10.0 };
            let raw = (seg_len / dist).floor() as usize;
            raw.saturating_sub(1).clamp(1, 1000)
        }
        BlendSpacing::SmoothColor => {
            let fill_d = rgba_max_delta(a.fill_color, b.fill_color);
            let stroke_d = rgba_max_delta(
                a.stroke.filter(|s| s.enabled).map(|s| s.color),
                b.stroke.filter(|s| s.enabled).map(|s| s.color),
            );
            let max_d = fill_d.max(stroke_d) as usize;
            if max_d > 1 { max_d.clamp(1, 256) } else { ((seg_len / 2.0).round() as usize).clamp(1, 256) }
        }
    }
}

fn interpolate_subpath_pair(
    sa: &VectorSubpath,
    sb: &VectorSubpath,
    start_a: Option<usize>,
    start_b: Option<usize>,
    t: f64,
) -> VectorSubpath {
    let target = sa.knots.len().max(sb.knots.len());
    let ka = subdivide_knots(sa, target);
    let kb = subdivide_knots(sb, target);
    let closed = sa.closed && sb.closed;
    let (ka, kb) = if closed { align_closed_knots(&ka, &kb, start_a, start_b) } else { (ka, kb) };
    let knots: Vec<VectorKnot> = ka.iter().zip(kb.iter()).map(|(&a, &b)| lerp_knot(a, b, t)).collect();
    VectorSubpath { knots, closed, op: sa.op }
}

/// Evaluate all key + intermediate [`VectorLayerData`] steps of a Live Blend in stacking order.
pub(crate) fn evaluate_blend_steps(
    keys: &[LayerNode],
    spec: &BlendSpec,
    bounds: PixelRect,
) -> Vec<(String, VectorLayerData)> {
    let vec_keys: Vec<(&str, &VectorLayerData)> = keys
        .iter()
        .filter_map(|k| match &k.kind {
            LayerKind::Vector(v) => Some((k.name.as_str(), v)),
            _ => None,
        })
        .collect();
    if vec_keys.len() < 2 {
        return vec_keys.into_iter().map(|(n, v)| (n.to_string(), v.clone())).collect();
    }

    let spine_path = effective_spine_path(keys, spec);
    let sampler = SpineSampler::from_path(&spine_path);
    let has_custom_spine = spec.spine.is_some();
    let pairs = vec_keys.len() - 1;
    let mut out: Vec<(String, VectorLayerData)> = Vec::new();

    for p in 0..pairs {
        let (name_a, va) = vec_keys[p];
        let (_, vb) = vec_keys[p + 1];
        let ca = path_center(&va.path);
        let cb = path_center(&vb.path);
        let baseline_angle = (cb[1] - ca[1]).atan2(cb[0] - ca[0]);
        let seg_len = if has_custom_spine && sampler.total > 1e-6 {
            sampler.total / pairs as f64
        } else {
            (cb[0] - ca[0]).hypot(cb[1] - ca[1])
        };

        // Emit key `p` (positioned on custom spine if replaced).
        let mut key_a = va.clone();
        if has_custom_spine {
            let (sp, ang) = sampler.sample(p as f64 / pairs as f64);
            let shift = [sp[0] - ca[0], sp[1] - ca[1]];
            let rot = if spec.orientation == BlendOrientation::AlignToPath { ang - baseline_angle } else { 0.0 };
            transform_path(&mut key_a.path, shift, sp, rot);
            key_a.rebuild_cache(bounds);
        }
        out.push((name_a.to_string(), key_a));

        let n = step_count_between(va, vb, seg_len, spec.spacing);
        let sub_count = va.path.subpaths.len().min(vb.path.subpaths.len());
        for i in 1..=n {
            let u = i as f64 / (n + 1) as f64;
            let t_geom = if spec.eases_along_spine() { spec.ease.apply(u) } else { u };
            let t_color = spec.color_position(u);
            let mut subpaths = Vec::with_capacity(sub_count);
            for si in 0..sub_count {
                let sa = &va.path.subpaths[si];
                let sb = &vb.path.subpaths[si];
                let st_a = if si == 0 { spec.start(p) } else { None };
                let st_b = if si == 0 { spec.start(p + 1) } else { None };
                subpaths.push(interpolate_subpath_pair(sa, sb, st_a, st_b, t_geom));
            }
            let mut path = VectorPath { subpaths, fill_rule: va.path.fill_rule, inverted: false };
            let global_frac = (p as f64 + t_geom) / pairs as f64;
            if has_custom_spine || spec.orientation == BlendOrientation::AlignToPath {
                let cur_center = path_center(&path);
                let (sp, ang) = sampler.sample(global_frac);
                let shift = if has_custom_spine { [sp[0] - cur_center[0], sp[1] - cur_center[1]] } else { [0.0, 0.0] };
                let origin = if has_custom_spine { sp } else { cur_center };
                let rot = if spec.orientation == BlendOrientation::AlignToPath { ang - baseline_angle } else { 0.0 };
                transform_path(&mut path, shift, origin, rot);
            }
            let data = VectorLayerData::new(
                path,
                lerp_fill(va.fill_color, vb.fill_color, t_color),
                lerp_stroke(va.stroke, vb.stroke, t_color),
                bounds,
            );
            out.push((format!("Blend Step {}", out.len()), data));
        }
    }

    // Emit final key.
    let (last_name, last_v) = vec_keys[vec_keys.len() - 1];
    let mut key_last = last_v.clone();
    if has_custom_spine {
        let cl = path_center(&last_v.path);
        let cp = path_center(&vec_keys[vec_keys.len() - 2].1.path);
        let baseline_angle = (cl[1] - cp[1]).atan2(cl[0] - cp[0]);
        let (sp, ang) = sampler.sample(1.0);
        let shift = [sp[0] - cl[0], sp[1] - cl[1]];
        let rot = if spec.orientation == BlendOrientation::AlignToPath { ang - baseline_angle } else { 0.0 };
        transform_path(&mut key_last.path, shift, sp, rot);
        key_last.rebuild_cache(bounds);
    }
    out.push((last_name.to_string(), key_last));

    if spec.reverse_stack {
        out.reverse();
    }
    out
}

/// Composite all evaluated blend steps onto a single [`TiledSurface`].
pub(crate) fn render_blend_surface(keys: &[LayerNode], spec: &BlendSpec, bounds: PixelRect) -> TiledSurface {
    let steps = evaluate_blend_steps(keys, spec, bounds);
    let mut surface = TiledSurface::empty();
    for (_, step) in &steps {
        for (&(tx, ty), src_tile) in step.cache.tiles() {
            let dst_tile = surface.tile_mut(tx, ty);
            let (dst_chunks, _) = dst_tile.as_chunks_mut::<4>();
            let (src_chunks, _) = src_tile.as_chunks::<4>();
            for (dst_px, src_px) in dst_chunks.iter_mut().zip(src_chunks.iter()) {
                let sa = f32::from(src_px[3]) / 255.0;
                if sa <= 0.0 {
                    continue;
                }
                if sa >= 1.0 || dst_px[3] == 0 {
                    dst_px.copy_from_slice(src_px);
                    continue;
                }
                let da = f32::from(dst_px[3]) / 255.0;
                let out_a = sa + da * (1.0 - sa);
                if out_a <= 0.0 {
                    continue;
                }
                let inv_out = 1.0 / out_a;
                for c in 0..3 {
                    let s = f32::from(src_px[c]) * sa;
                    let d = f32::from(dst_px[c]) * da * (1.0 - sa);
                    dst_px[c] = ((s + d) * inv_out).round().clamp(0.0, 255.0) as u8;
                }
                dst_px[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    surface
}

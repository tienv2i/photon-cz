//! Free Transform pointer drag math (`grab_offset`, opposite-anchor Scale, Rotate, Skew, Distort, Perspective).

use photon_painter_engine::painter::geom::Affine;
use photon_painter_engine::painter::transform::apply_affine;
use photon_painter_engine::{TransformMode, TransformParams, is_valid_convex_quad, quad_winding};
use photon_painter_ui_kit::TransformHandle;
use photon_painter_ui_kit::transform_overlay::{handle_src_pos, opposite_handle_src_pos, transform_handle_doc_pos};

use crate::snapshot::TransformOverlaySnapshot;

#[derive(Clone, Copy, Debug)]
pub(crate) struct TransformDragState {
    pub handle: TransformHandle,
    pub start_doc_pos: [f64; 2],
    /// `grabbed_handle_doc_pos - press_doc_pos` so edges/corners never jump on press.
    pub grab_offset: [f64; 2],
    pub start_params: TransformParams,
    pub src_bounds: [f64; 4],
}

impl TransformDragState {
    pub(crate) fn from_overlay(ov: TransformOverlaySnapshot, handle: TransformHandle, press_doc_pos: [f64; 2]) -> Self {
        let grab_offset = if matches!(handle, TransformHandle::Body | TransformHandle::Rotate) {
            [0.0, 0.0]
        } else if let TransformHandle::WarpPoint(idx) = handle {
            let grabbed =
                ov.warp_points_doc.and_then(|pts| pts.get(usize::from(idx)).copied()).unwrap_or(press_doc_pos);
            [grabbed[0] - press_doc_pos[0], grabbed[1] - press_doc_pos[1]]
        } else {
            let grabbed = transform_handle_doc_pos(ov.corners_doc, ov.handles_doc, ov.rotate_doc, ov.pivot_doc, handle)
                .unwrap_or(press_doc_pos);
            [grabbed[0] - press_doc_pos[0], grabbed[1] - press_doc_pos[1]]
        };
        Self { handle, start_doc_pos: press_doc_pos, grab_offset, start_params: ov.params, src_bounds: ov.src_bounds }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TransformDragKind {
    Move,
    Pivot,
    Rotate,
    Scale,
    SkewCorner,
    DistortCorner,
    PerspectiveCorner,
    MoveEdge,
    SlideEdge,
    WarpPoint(u8),
}

const fn resolve_drag_kind(
    mode: TransformMode,
    handle: TransformHandle,
    shift: bool,
    alt: bool,
    cmd: bool,
) -> TransformDragKind {
    match handle {
        TransformHandle::Body => TransformDragKind::Move,
        TransformHandle::Pivot => TransformDragKind::Pivot,
        TransformHandle::Rotate => TransformDragKind::Rotate,
        TransformHandle::WarpPoint(idx) => TransformDragKind::WarpPoint(idx),
        _ => match mode {
            TransformMode::Rotate => TransformDragKind::Rotate,
            TransformMode::Skew => {
                if handle.is_corner() {
                    TransformDragKind::SkewCorner
                } else {
                    TransformDragKind::SlideEdge
                }
            }
            TransformMode::Distort => {
                if handle.is_corner() {
                    TransformDragKind::DistortCorner
                } else {
                    TransformDragKind::MoveEdge
                }
            }
            TransformMode::Perspective => {
                if handle.is_corner() {
                    TransformDragKind::PerspectiveCorner
                } else {
                    TransformDragKind::SlideEdge
                }
            }
            TransformMode::FreeTransform | TransformMode::Scale | TransformMode::Warp => {
                if cmd {
                    if !handle.is_corner() {
                        TransformDragKind::SlideEdge
                    } else if shift && alt {
                        TransformDragKind::PerspectiveCorner
                    } else if shift {
                        TransformDragKind::SkewCorner
                    } else {
                        TransformDragKind::DistortCorner
                    }
                } else {
                    TransformDragKind::Scale
                }
            }
        },
    }
}

pub(crate) fn compute_transform_drag_params(
    drag: TransformDragState,
    cur_doc_pos: [f64; 2],
    shift: bool,
    alt: bool,
    cmd: bool,
) -> Option<serde_json::Value> {
    let sp = drag.start_params;
    // PhotoCraft #21650: Transform -> Scale mode locks out outside-box rotation.
    if sp.mode == TransformMode::Scale && drag.handle == TransformHandle::Rotate {
        return None;
    }
    let kind = resolve_drag_kind(sp.mode, drag.handle, shift, alt, cmd);
    let start = [drag.start_doc_pos[0] + drag.grab_offset[0], drag.start_doc_pos[1] + drag.grab_offset[1]];
    let eff = [cur_doc_pos[0] + drag.grab_offset[0], cur_doc_pos[1] + drag.grab_offset[1]];

    match kind {
        TransformDragKind::Move => {
            let mut dx = cur_doc_pos[0] - drag.start_doc_pos[0];
            let mut dy = cur_doc_pos[1] - drag.start_doc_pos[1];
            if shift {
                if dx.abs() >= dy.abs() {
                    dy = 0.0;
                } else {
                    dx = 0.0;
                }
            }
            Some(serde_json::json!({ "tx": sp.tx + dx, "ty": sp.ty + dy }))
        }
        TransformDragKind::Pivot => {
            let inv = sp.to_affine().inverse();
            let new_pivot = apply_affine(inv, eff);
            let tx = eff[0] - new_pivot[0];
            let ty = eff[1] - new_pivot[1];
            Some(serde_json::json!({ "pivot_x": new_pivot[0], "pivot_y": new_pivot[1], "tx": tx, "ty": ty }))
        }
        TransformDragKind::Rotate => {
            let pw = sp.pivot_world();
            let v0 = [drag.start_doc_pos[0] - pw[0], drag.start_doc_pos[1] - pw[1]];
            let v1 = [cur_doc_pos[0] - pw[0], cur_doc_pos[1] - pw[1]];
            if v0[0].hypot(v0[1]) <= 1e-6 || v1[0].hypot(v1[1]) <= 1e-6 {
                return None;
            }
            let a0 = v0[1].atan2(v0[0]);
            let a1 = v1[1].atan2(v1[0]);
            let mut deg = sp.rotation_deg + (a1 - a0).to_degrees();
            if shift {
                deg = (deg / 15.0).round() * 15.0;
            }
            Some(serde_json::json!({ "rotation_deg": deg }))
        }
        TransformDragKind::Scale => Some(compute_scale_params(drag, eff, shift, alt)),
        TransformDragKind::WarpPoint(idx) => {
            let mut target = eff;
            if shift {
                let dx = (eff[0] - start[0]).abs();
                let dy = (eff[1] - start[1]).abs();
                if dx >= dy {
                    target[1] = start[1];
                } else {
                    target[0] = start[0];
                }
            }
            Some(serde_json::json!({ "warp_point_idx": idx, "warp_point_doc": target }))
        }
        distort_kind => compute_distort_params(drag, distort_kind, start, eff, alt),
    }
}

fn handle_src_with_offsets(bounds: [f64; 4], offsets: [[f64; 2]; 4], handle: TransformHandle) -> Option<[f64; 2]> {
    let base = handle_src_pos(bounds, handle)?;
    if let Some(ci) = handle.corner_index() {
        return Some([base[0] + offsets[ci][0], base[1] + offsets[ci][1]]);
    }
    if let Some([c0, c1]) = handle.edge_corners() {
        return Some([
            base[0] + (offsets[c0][0] + offsets[c1][0]) * 0.5,
            base[1] + (offsets[c0][1] + offsets[c1][1]) * 0.5,
        ]);
    }
    Some(base)
}

fn opposite_handle_src_with_offsets(
    bounds: [f64; 4],
    offsets: [[f64; 2]; 4],
    handle: TransformHandle,
) -> Option<[f64; 2]> {
    let opp = match handle {
        TransformHandle::TopLeft => TransformHandle::BottomRight,
        TransformHandle::Top => TransformHandle::Bottom,
        TransformHandle::TopRight => TransformHandle::BottomLeft,
        TransformHandle::Right => TransformHandle::Left,
        TransformHandle::BottomRight => TransformHandle::TopLeft,
        TransformHandle::Bottom => TransformHandle::Top,
        TransformHandle::BottomLeft => TransformHandle::TopRight,
        TransformHandle::Left => TransformHandle::Right,
        _ => return opposite_handle_src_pos(bounds, handle),
    };
    handle_src_with_offsets(bounds, offsets, opp)
}

fn rot_skew_matrix(sp: TransformParams) -> Affine {
    let kx = sp.skew_x_deg.clamp(-85.0, 85.0).to_radians().tan();
    let ky = sp.skew_y_deg.clamp(-85.0, 85.0).to_radians().tan();
    let rad = sp.rotation_deg.to_radians();
    Affine::rotate(rad) * Affine::new([1.0, ky, kx, 1.0, 0.0, 0.0])
}

fn apply_aspect_lock(
    sx_signed: &mut f64,
    sy_signed: &mut f64,
    sx_start_signed: f64,
    sy_start_signed: f64,
    span_x_src: f64,
    span_y_src: f64,
) {
    let rx = *sx_signed / sx_start_signed;
    let ry = *sy_signed / sy_start_signed;
    let wx = (span_x_src * sx_start_signed).abs();
    let wy = (span_y_src * sy_start_signed).abs();
    let denom = (wx * wx + wy * wy).max(1e-6);
    let factor = ((rx.abs() * wx * wx + ry.abs() * wy * wy) / denom).max(0.01);
    let sign_x = if rx < 0.0 { -1.0 } else { 1.0 };
    let sign_y = if ry < 0.0 { -1.0 } else { 1.0 };
    *sx_signed = sx_start_signed * factor * sign_x;
    *sy_signed = sy_start_signed * factor * sign_y;
}

fn clamp_signed_scale(val: f64) -> f64 {
    let sign = if val < 0.0 { -1.0 } else { 1.0 };
    val.abs().clamp(0.01, 100.0) * sign
}

fn compute_scale_params(drag: TransformDragState, eff_doc: [f64; 2], shift: bool, alt: bool) -> serde_json::Value {
    let sp = drag.start_params;
    let Some(h_src) = handle_src_with_offsets(drag.src_bounds, sp.corner_offsets, drag.handle) else {
        return serde_json::json!({});
    };
    let Some(a_src) = opposite_handle_src_with_offsets(drag.src_bounds, sp.corner_offsets, drag.handle) else {
        return serde_json::json!({});
    };
    let m_rs = rot_skew_matrix(sp);
    if m_rs.determinant().abs() < 1e-6 {
        return serde_json::json!({});
    }
    let m_rs_inv = m_rs.inverse();
    let sx_start = sp.scale_x * if sp.flip_h { -1.0 } else { 1.0 };
    let sy_start = sp.scale_y * if sp.flip_v { -1.0 } else { 1.0 };

    if alt {
        let pw = sp.pivot_world();
        let rx_src = h_src[0] - sp.pivot[0];
        let ry_src = h_src[1] - sp.pivot[1];
        let eff_loc = apply_affine(m_rs_inv, [eff_doc[0] - pw[0], eff_doc[1] - pw[1]]);
        let mut sx_signed = if drag.handle.scales_x() && rx_src.abs() >= 1.0 { eff_loc[0] / rx_src } else { sx_start };
        let mut sy_signed = if drag.handle.scales_y() && ry_src.abs() >= 1.0 { eff_loc[1] / ry_src } else { sy_start };
        if shift && drag.handle.is_corner() && rx_src.abs() >= 1.0 && ry_src.abs() >= 1.0 {
            apply_aspect_lock(&mut sx_signed, &mut sy_signed, sx_start, sy_start, rx_src, ry_src);
        }
        let sx_signed = clamp_signed_scale(sx_signed);
        let sy_signed = clamp_signed_scale(sy_signed);
        return serde_json::json!({
            "tx": sp.tx,
            "ty": sp.ty,
            "scale_x": sx_signed.abs(),
            "scale_y": sy_signed.abs(),
            "flip_h": sx_signed < 0.0,
            "flip_v": sy_signed < 0.0,
        });
    }

    let dx_src = h_src[0] - a_src[0];
    let dy_src = h_src[1] - a_src[1];
    let a_doc_start = apply_affine(sp.to_affine(), a_src);
    let eff_loc = apply_affine(m_rs_inv, [eff_doc[0] - a_doc_start[0], eff_doc[1] - a_doc_start[1]]);
    let mut sx_signed = if drag.handle.scales_x() && dx_src.abs() >= 1.0 { eff_loc[0] / dx_src } else { sx_start };
    let mut sy_signed = if drag.handle.scales_y() && dy_src.abs() >= 1.0 { eff_loc[1] / dy_src } else { sy_start };
    if shift && drag.handle.is_corner() && dx_src.abs() >= 1.0 && dy_src.abs() >= 1.0 {
        apply_aspect_lock(&mut sx_signed, &mut sy_signed, sx_start, sy_start, dx_src, dy_src);
    }
    let sx_signed = clamp_signed_scale(sx_signed);
    let sy_signed = clamp_signed_scale(sy_signed);

    let a_scaled = [sx_signed * (a_src[0] - sp.pivot[0]), sy_signed * (a_src[1] - sp.pivot[1])];
    let a_rot_skew = apply_affine(m_rs, a_scaled);
    let tx = a_doc_start[0] - sp.pivot[0] - a_rot_skew[0];
    let ty = a_doc_start[1] - sp.pivot[1] - a_rot_skew[1];

    serde_json::json!({
        "tx": tx,
        "ty": ty,
        "scale_x": sx_signed.abs(),
        "scale_y": sy_signed.abs(),
        "flip_h": sx_signed < 0.0,
        "flip_v": sy_signed < 0.0,
    })
}

fn compute_distort_params(
    drag: TransformDragState,
    kind: TransformDragKind,
    start_doc: [f64; 2],
    eff_doc: [f64; 2],
    symmetric: bool,
) -> Option<serde_json::Value> {
    let sp = drag.start_params;
    let m = sp.to_affine();
    if m.determinant().abs() < 1e-8 {
        return None;
    }
    let inv = m.inverse();
    let s_src = apply_affine(inv, start_doc);
    let e_src = apply_affine(inv, eff_doc);
    let delta = [e_src[0] - s_src[0], e_src[1] - s_src[1]];

    let mut offsets = sp.corner_offsets;
    match kind {
        TransformDragKind::DistortCorner => {
            let c = drag.handle.corner_index()?;
            offsets[c][0] += delta[0];
            offsets[c][1] += delta[1];
            if symmetric {
                let opp = (c + 2) % 4;
                offsets[opp][0] -= delta[0];
                offsets[opp][1] -= delta[1];
            }
        }
        TransformDragKind::SkewCorner => {
            let c = drag.handle.corner_index()?;
            if delta[0].abs() >= delta[1].abs() {
                offsets[c][0] += delta[0];
            } else {
                offsets[c][1] += delta[1];
            }
        }
        TransformDragKind::PerspectiveCorner => {
            let c = drag.handle.corner_index()?;
            const H_PARTNER: [usize; 4] = [1, 0, 3, 2];
            const V_PARTNER: [usize; 4] = [3, 2, 1, 0];
            if delta[0].abs() >= delta[1].abs() {
                offsets[c][0] += delta[0];
                offsets[H_PARTNER[c]][0] -= delta[0];
            } else {
                offsets[c][1] += delta[1];
                offsets[V_PARTNER[c]][1] -= delta[1];
            }
        }
        TransformDragKind::MoveEdge | TransformDragKind::SlideEdge => {
            let [c0, c1] = drag.handle.edge_corners()?;
            let travel = if kind == TransformDragKind::SlideEdge {
                let [x0, y0, x1, y1] = drag.src_bounds;
                let orig = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
                let along = [
                    (orig[c1][0] + sp.corner_offsets[c1][0]) - (orig[c0][0] + sp.corner_offsets[c0][0]),
                    (orig[c1][1] + sp.corner_offsets[c1][1]) - (orig[c0][1] + sp.corner_offsets[c0][1]),
                ];
                let len_sq = along[0] * along[0] + along[1] * along[1];
                if len_sq > 1e-12 {
                    let proj = (delta[0] * along[0] + delta[1] * along[1]) / len_sq;
                    [along[0] * proj, along[1] * proj]
                } else {
                    [0.0, 0.0]
                }
            } else {
                delta
            };
            offsets[c0][0] += travel[0];
            offsets[c0][1] += travel[1];
            offsets[c1][0] += travel[0];
            offsets[c1][1] += travel[1];
            if symmetric {
                let o0 = (c0 + 2) % 4;
                let o1 = (c1 + 2) % 4;
                offsets[o0][0] -= travel[0];
                offsets[o0][1] -= travel[1];
                offsets[o1][0] -= travel[0];
                offsets[o1][1] -= travel[1];
            }
        }
        _ => return None,
    }

    let start_w = quad_winding(sp.transformed_corners(drag.src_bounds));
    let mut cand = sp;
    cand.corner_offsets = offsets;
    let cand_corners = cand.transformed_corners(drag.src_bounds);
    let cand_w = quad_winding(cand_corners);
    if cand_w == 0 || (start_w != 0 && cand_w != start_w) || !is_valid_convex_quad(cand_corners) {
        return None;
    }
    Some(serde_json::json!({ "corner_offsets": offsets }))
}

#[cfg(test)]
mod tests {
    use photon_painter_engine::{ActiveTransformSession, TransformMode, TransformParams, TransformTarget};
    use photon_painter_ui_kit::TransformHandle;

    use super::{TransformDragState, compute_transform_drag_params};
    use crate::snapshot::build_transform_overlay_snapshot;

    fn make_session(params: TransformParams) -> ActiveTransformSession {
        ActiveTransformSession {
            doc_id: 1,
            target: TransformTarget::SelectionOnly { base: Default::default() },
            src_bounds: [100.0, 100.0, 200.0, 200.0],
            params,
            deferred: false,
            last_applied_bounds: None,
        }
    }

    #[test]
    fn grab_offset_prevents_jump_when_clicked_off_center_within_tolerance() {
        let params = TransformParams::identity([150.0, 150.0]);
        let sess = make_session(params);
        let ov = build_transform_overlay_snapshot(&sess, 400, 400, 1.0);
        // Right handle is at [200.0, 150.0]; user clicks 8px away at [208.0, 154.0].
        let drag = TransformDragState::from_overlay(ov, TransformHandle::Right, [208.0, 154.0]);
        assert!((drag.grab_offset[0] - (-8.0)).abs() < 1e-6);
        assert!((drag.grab_offset[1] - (-4.0)).abs() < 1e-6);

        let out = compute_transform_drag_params(drag, [208.0, 154.0], false, false, false);
        assert!(out.is_some());
        if let Some(v) = out {
            assert!((v["scale_x"].as_f64().unwrap_or(0.0) - 1.0).abs() < 1e-6);
            assert!((v["tx"].as_f64().unwrap_or(1.0)).abs() < 1e-6);
        }
    }

    #[test]
    fn scale_drag_pins_opposite_edge_when_alt_is_up_and_rotates_cleanly() {
        let mut params = TransformParams::identity([150.0, 150.0]);
        params.rotation_deg = 90.0;
        let sess = make_session(params);
        let ov = build_transform_overlay_snapshot(&sess, 400, 400, 1.0);
        // At 90 deg CW around [150, 150], Right handle ([200, 150]) is at [150, 200],
        // and Left handle ([100, 150]) is at [150, 100].
        let right_doc = ov.handles_doc[3];
        let left_doc = ov.handles_doc[7];
        assert!((right_doc[0] - 150.0).abs() < 1e-6 && (right_doc[1] - 200.0).abs() < 1e-6);

        let drag = TransformDragState::from_overlay(ov, TransformHandle::Right, right_doc);
        // Drag Right handle down by +50px -> width doubles from 100 to 150 (1.5x), Left stays at [150, 100].
        let out = compute_transform_drag_params(drag, [150.0, 250.0], false, false, false);
        assert!(out.is_some());
        if let Some(v) = out {
            let mut next = params;
            next.tx = v["tx"].as_f64().unwrap_or(0.0);
            next.ty = v["ty"].as_f64().unwrap_or(0.0);
            next.scale_x = v["scale_x"].as_f64().unwrap_or(1.0);
            next.scale_y = v["scale_y"].as_f64().unwrap_or(1.0);
            let next_sess = make_session(next);
            let next_handles = next_sess.transformed_handles();
            assert!((next_handles[3][0] - 150.0).abs() < 1e-4);
            assert!((next_handles[3][1] - 250.0).abs() < 1e-4);
            assert!((next_handles[7][0] - left_doc[0]).abs() < 1e-4);
            assert!((next_handles[7][1] - left_doc[1]).abs() < 1e-4);
        }
    }

    #[test]
    fn distort_rejects_folded_concave_quad() {
        let mut params = TransformParams::identity([150.0, 150.0]);
        params.mode = TransformMode::Distort;
        let sess = make_session(params);
        let ov = build_transform_overlay_snapshot(&sess, 400, 400, 1.0);
        let drag = TransformDragState::from_overlay(ov, TransformHandle::TopLeft, ov.handles_doc[0]);
        // Drag TL past the BR diagonal -> concave/crossed quad must be rejected!
        assert!(compute_transform_drag_params(drag, [250.0, 250.0], false, false, false).is_none());
    }

    #[test]
    fn warp_point_drag_preserves_grab_offset_and_constrains_axis_with_shift() {
        let mut params = TransformParams::identity([150.0, 150.0]);
        params.mode = TransformMode::Warp;
        let sess = make_session(params);
        let ov = build_transform_overlay_snapshot(&sess, 400, 400, 1.0);
        let p5 = ov.warp_points_doc.map_or([0.0, 0.0], |pts| pts[5]);
        let drag = TransformDragState::from_overlay(ov, TransformHandle::WarpPoint(5), [p5[0] + 4.0, p5[1] - 3.0]);
        assert!((drag.grab_offset[0] - (-4.0)).abs() < 1e-6);
        assert!((drag.grab_offset[1] - 3.0).abs() < 1e-6);

        let same = compute_transform_drag_params(drag, [p5[0] + 4.0, p5[1] - 3.0], false, false, false);
        assert!(same.as_ref().is_some_and(|v| {
            v["warp_point_idx"].as_u64() == Some(5)
                && (v["warp_point_doc"][0].as_f64().unwrap_or(0.0) - p5[0]).abs() < 1e-6
                && (v["warp_point_doc"][1].as_f64().unwrap_or(0.0) - p5[1]).abs() < 1e-6
        }));

        // Dragging (+24, +6) with Shift constrains to horizontal axis only.
        let shifted = compute_transform_drag_params(drag, [p5[0] + 28.0, p5[1] + 3.0], true, false, false);
        assert!(shifted.as_ref().is_some_and(|v| {
            (v["warp_point_doc"][0].as_f64().unwrap_or(0.0) - (p5[0] + 24.0)).abs() < 1e-6
                && (v["warp_point_doc"][1].as_f64().unwrap_or(0.0) - p5[1]).abs() < 1e-6
        }));
    }

    #[test]
    fn scale_mode_locks_out_outside_rotation_and_scrubby_deadzone_works() {
        let mut params = TransformParams::identity([150.0, 150.0]);
        params.mode = TransformMode::Scale;
        let sess = make_session(params);
        let ov = build_transform_overlay_snapshot(&sess, 400, 400, 1.0);
        let drag = TransformDragState::from_overlay(ov, TransformHandle::Rotate, [300.0, 50.0]);
        assert!(compute_transform_drag_params(drag, [320.0, 120.0], false, false, false).is_none());

        assert_eq!(crate::input::scrubby_zoom_deadzone_delta(0.0), 0.0);
        assert_eq!(crate::input::scrubby_zoom_deadzone_delta(12.0), 0.0);
        assert_eq!(crate::input::scrubby_zoom_deadzone_delta(-11.5), 0.0);
        assert_eq!(crate::input::scrubby_zoom_deadzone_delta(20.0), 8.0);
        assert_eq!(crate::input::scrubby_zoom_deadzone_delta(-22.0), -10.0);
    }
}

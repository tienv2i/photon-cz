//! Minimal SVG serializer for `painter.layer.copySvg` (`L2`, zero GUI).

use std::fmt::Write as _;

use photon_painter_engine_core::{EngineError, Result, Session};
use photon_painter_engine_ui::Rgba8;
use serde_json::{Value, json};

use crate::doc::{LayerKind, LayerNode, PainterDocumentSlot};
use crate::geom::PixelSize;
use crate::shapes::{VectorKnot, VectorLayerData, VectorSubpath};
use crate::stroke_style::{StrokeCap, StrokeJoin};
use crate::vector::FillRule;

fn fmt_num(v: f64) -> String {
    let rounded = (v * 100.0).round() / 100.0;
    if (rounded - rounded.round()).abs() < 1e-6 {
        format!("{}", rounded.round() as i64)
    } else {
        let s = format!("{rounded:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn fmt_hex(c: Rgba8) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

fn fmt_opacity(a: u8) -> String {
    fmt_num(f64::from(a) / 255.0)
}

fn is_straight(a: &VectorKnot, b: &VectorKnot) -> bool {
    (a.out_ctrl[0] - a.anchor[0]).abs() < 1e-3
        && (a.out_ctrl[1] - a.anchor[1]).abs() < 1e-3
        && (b.in_ctrl[0] - b.anchor[0]).abs() < 1e-3
        && (b.in_ctrl[1] - b.anchor[1]).abs() < 1e-3
}

fn push_segment(d: &mut String, a: &VectorKnot, b: &VectorKnot) {
    if is_straight(a, b) {
        let _ = write!(d, " L {} {}", fmt_num(b.anchor[0]), fmt_num(b.anchor[1]));
    } else {
        let _ = write!(
            d,
            " C {} {}, {} {}, {} {}",
            fmt_num(a.out_ctrl[0]),
            fmt_num(a.out_ctrl[1]),
            fmt_num(b.in_ctrl[0]),
            fmt_num(b.in_ctrl[1]),
            fmt_num(b.anchor[0]),
            fmt_num(b.anchor[1]),
        );
    }
}

fn subpath_to_d(sub: &VectorSubpath, d: &mut String) {
    let Some(first) = sub.knots.first() else {
        return;
    };
    if !d.is_empty() {
        d.push(' ');
    }
    let _ = write!(d, "M {} {}", fmt_num(first.anchor[0]), fmt_num(first.anchor[1]));
    for pair in sub.knots.windows(2) {
        push_segment(d, &pair[0], &pair[1]);
    }
    if sub.closed && sub.knots.len() >= 2 {
        if let Some(last) = sub.knots.last()
            && !is_straight(last, first)
        {
            push_segment(d, last, first);
        }
        d.push_str(" Z");
    }
}

fn vector_path_element(data: &VectorLayerData, layer_opacity: f32) -> String {
    let mut d = String::new();
    for sub in &data.path.subpaths {
        subpath_to_d(sub, &mut d);
    }
    let mut attrs = format!(r#"d="{d}""#);
    if data.path.fill_rule == FillRule::EvenOdd {
        attrs.push_str(r#" fill-rule="evenodd""#);
    }
    if let Some(fill) = data.fill_color.filter(|c| c.a > 0) {
        let _ = write!(attrs, r#" fill="{}""#, fmt_hex(fill));
        if fill.a < 255 {
            let _ = write!(attrs, r#" fill-opacity="{}""#, fmt_opacity(fill.a));
        }
    } else {
        attrs.push_str(r#" fill="none""#);
    }
    if let Some(st) = data.stroke.filter(|s| s.enabled && s.width > 0.0 && s.color.a > 0) {
        let cap = match st.cap {
            StrokeCap::Butt => "butt",
            StrokeCap::Round => "round",
            StrokeCap::Square => "square",
        };
        let join = match st.join {
            StrokeJoin::Miter => "miter",
            StrokeJoin::Round => "round",
            StrokeJoin::Bevel => "bevel",
        };
        let _ = write!(
            attrs,
            r#" stroke="{}" stroke-width="{}" stroke-linecap="{cap}" stroke-linejoin="{join}""#,
            fmt_hex(st.color),
            fmt_num(f64::from(st.width)),
        );
        if st.color.a < 255 {
            let _ = write!(attrs, r#" stroke-opacity="{}""#, fmt_opacity(st.color.a));
        }
    }
    let op = layer_opacity.clamp(0.0, 1.0);
    if (op - 1.0).abs() > 1e-3 {
        let _ = write!(attrs, r#" opacity="{}""#, fmt_num(f64::from(op)));
    }
    format!("<path {attrs}/>")
}

/// Serializes a single [`VectorLayerData`] into a standalone SVG document string.
#[must_use]
pub fn vector_layer_to_svg(data: &VectorLayerData, doc_size: PixelSize, layer_opacity: f32) -> String {
    let (w, h) = (doc_size.width.max(1), doc_size.height.max(1));
    let body = vector_path_element(data, layer_opacity);
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">{body}</svg>"#)
}

fn push_vector_children_svg(children: &[LayerNode], out: &mut String) {
    for child in children {
        if !child.visible {
            continue;
        }
        match &child.kind {
            LayerKind::Vector(data) => out.push_str(&vector_path_element(data, child.opacity)),
            LayerKind::Group { children: nested, vector_layer: true, .. } => {
                let mut inner = String::new();
                push_vector_children_svg(nested, &mut inner);
                if inner.is_empty() {
                    continue;
                }
                let op = child.opacity.clamp(0.0, 1.0);
                if (op - 1.0).abs() > 1e-3 {
                    let _ = write!(out, r#"<g opacity="{}">{inner}</g>"#, fmt_num(f64::from(op)));
                } else {
                    let _ = write!(out, "<g>{inner}</g>");
                }
            }
            _ => {}
        }
    }
}

/// Serializes a vector layer container (`LayerKind::Group { vector_layer: true, .. }`) into SVG.
#[must_use]
pub fn vector_group_to_svg(children: &[LayerNode], doc_size: PixelSize, layer_opacity: f32) -> String {
    let (w, h) = (doc_size.width.max(1), doc_size.height.max(1));
    let mut inner = String::new();
    push_vector_children_svg(children, &mut inner);
    let op = layer_opacity.clamp(0.0, 1.0);
    let body = if !inner.is_empty() && (op - 1.0).abs() > 1e-3 {
        format!(r#"<g opacity="{}">{inner}</g>"#, fmt_num(f64::from(op)))
    } else {
        inner
    };
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">{body}</svg>"#)
}

pub(crate) fn handle_layer_copy_svg(session: &mut Session, args: &Value) -> Result<Value> {
    let slot = session.slot::<PainterDocumentSlot>()?;
    let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
    let id = args
        .get("id")
        .and_then(Value::as_u64)
        .or(doc.active_layer_id)
        .ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
    let layer = doc.layer(id).ok_or_else(|| EngineError::Failed(format!("layer {id} not found")))?;
    let svg = match &layer.kind {
        LayerKind::Vector(vec_data) => vector_layer_to_svg(vec_data, doc.size, layer.opacity),
        LayerKind::Group { children, vector_layer: true, .. } => vector_group_to_svg(children, doc.size, layer.opacity),
        _ => return Err(EngineError::Failed(format!("layer `{}` is not a vector layer", layer.name))),
    };
    Ok(json!({ "layer_id": id, "svg": svg }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes::ShapeStroke;
    use crate::vector::PathOp;

    #[test]
    fn vector_layer_to_svg_serializes_polygon_cubic_and_stroke() {
        let mut data = VectorLayerData::empty();
        data.path.subpaths.push(VectorSubpath::polygon(&[(0.0, 0.0), (10.0, 0.0), (10.0, 20.0)], PathOp::Combine));
        data.fill_color = Some(Rgba8::rgba(255, 0, 128, 255));
        data.stroke = Some(ShapeStroke {
            enabled: true,
            width: 2.5,
            color: Rgba8::rgba(0, 0, 0, 255),
            cap: StrokeCap::Round,
            join: StrokeJoin::Miter,
            ..ShapeStroke::default()
        });
        let svg = vector_layer_to_svg(&data, PixelSize::new(100, 50), 1.0);
        assert!(svg.contains(r#"viewBox="0 0 100 50""#));
        assert!(svg.contains(r#"d="M 0 0 L 10 0 L 10 20 Z""#));
        assert!(svg.contains(r##"fill="#ff0080""##));
        assert!(
            svg.contains(r##"stroke="#000000" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="miter""##)
        );

        let mut open = VectorLayerData::empty();
        open.path.subpaths.push(VectorSubpath {
            knots: vec![
                VectorKnot::smooth_pt([0.0, 0.0], [0.0, 0.0], [5.0, 10.0]),
                VectorKnot::smooth_pt([20.0, 0.0], [15.0, 10.0], [20.0, 0.0]),
            ],
            closed: false,
            op: PathOp::Combine,
        });
        let svg2 = vector_layer_to_svg(&open, PixelSize::new(32, 32), 0.5);
        assert!(svg2.contains(r#"C 5 10, 15 10, 20 0""#));
        assert!(svg2.contains(r#"fill="none""#));
        assert!(svg2.contains(r#"opacity="0.5""#));
    }

    #[test]
    fn copy_svg_handles_vector_layer_container_and_rejects_raster() {
        let mut child_data = VectorLayerData::empty();
        child_data.path.subpaths.push(VectorSubpath::polygon(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0)], PathOp::Combine));
        let child = LayerNode::new(2, "Stroke 1", LayerKind::Vector(child_data));
        let mut hidden = LayerNode::new(3, "Hidden", LayerKind::Vector(VectorLayerData::empty()));
        hidden.visible = false;
        let svg = vector_group_to_svg(&[child, hidden], PixelSize::new(64, 64), 0.75);
        assert!(svg.contains(r#"<g opacity="0.75"><path d="M 0 0 L 4 0 L 4 4 Z""#));
        assert_eq!(svg.matches("<path ").count(), 1);
        let empty = vector_group_to_svg(&[], PixelSize::new(64, 64), 1.0);
        assert_eq!(
            empty,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64"></svg>"#
        );
    }
}

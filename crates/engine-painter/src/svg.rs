//! Multi-layer `.svg` import & export preserving `Vector`, `Text`, `Raster`, `SolidFill`, and `Group` (`L2`, zero GUI).

use std::collections::BTreeMap;
use std::path::Path;

use image::RgbaImage;
use kurbo::{Affine, BezPath, PathEl, Point};
use photon_painter_codecs::encode_rgba_image;
use photon_painter_engine_core::{EngineError, Result};
use photon_painter_engine_ui::Rgba8;
use roxmltree::Node;

use crate::color::BlendMode;
use crate::doc::{LayerKind, LayerNode, PainterDocument};
use crate::geom::{PixelRect, PixelSize};
use crate::gradient::{GradientKind, GradientStop};
use crate::io::{ExportDocumentReport, ImportDocumentReport, write_bytes_atomic, xml_escape};
use crate::shapes::{
    KAPPA, ShapeBuildSpec, ShapeKind, ShapeStroke, VectorKnot, VectorLayerData, VectorPath, VectorSubpath,
    build_shape_subpath,
};
use crate::surface::TiledSurface;
use crate::text::{TextAlign, TextLayerData};
use crate::vector::{FillRule, PathOp};
use crate::vector_gradient::VectorGradient;

const MAX_CANVAS_SIDE: u32 = 16_384;
const MAX_SVG_NODES: usize = 16_384;

/// Exports `doc` to a layered SVG 1.1 document preserving `Vector`, `Text`, `Raster`, `SolidFill`, and `Group`.
pub fn write_svg_file(doc: &PainterDocument, path: &Path) -> Result<ExportDocumentReport> {
    let w = doc.size.width.max(1);
    let h = doc.size.height.max(1);
    let mut svg = String::with_capacity(4096);
    svg.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    svg.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\" data-dpi=\"{}\">\n",
        doc.dpi
    ));
    let warnings = Vec::new();
    let mut defs = String::new();
    for layer in &doc.layers {
        collect_svg_gradient_defs(layer, &mut defs);
    }
    if !defs.is_empty() {
        svg.push_str("  <defs>\n");
        svg.push_str(&defs);
        svg.push_str("  </defs>\n");
    }
    for layer in &doc.layers {
        write_svg_layer(layer, doc.size, doc.dpi, &mut svg, 2)?;
    }
    svg.push_str("</svg>\n");

    let bytes = svg.into_bytes();
    write_bytes_atomic(path, &bytes)?;
    Ok(ExportDocumentReport {
        path: path.to_string_lossy().into_owned(),
        format: "svg".to_string(),
        width: w,
        height: h,
        bytes_written: bytes.len(),
        warnings,
    })
}

fn write_svg_layer(layer: &LayerNode, canvas: PixelSize, dpi: u16, out: &mut String, indent: usize) -> Result<()> {
    let pad = " ".repeat(indent);
    let name_esc = xml_escape(&layer.name);
    let style = build_layer_style(layer);
    let op_attr = if (layer.opacity - 1.0).abs() > 1e-4 {
        format!(" opacity=\"{:.4}\"", layer.opacity.clamp(0.0, 1.0))
    } else {
        String::new()
    };
    let lock_attr = if layer.locked { " data-locked=\"true\"" } else { "" };

    match &layer.kind {
        LayerKind::Group { children, pass_through, vector_layer } => {
            let vl_attr = if *vector_layer { " data-vector-layer=\"true\"" } else { "" };
            out.push_str(&format!(
                "{pad}<g id=\"layer-{}\" data-name=\"{name_esc}\" data-pass-through=\"{pass_through}\"{vl_attr}{op_attr}{lock_attr}{style}>\n",
                layer.id
            ));
            for child in children {
                write_svg_layer(child, canvas, dpi, out, indent + 2)?;
            }
            out.push_str(&format!("{pad}</g>\n"));
        }
        LayerKind::Blend(blend_data) => {
            out.push_str(&format!(
                "{pad}<g id=\"layer-{}\" data-name=\"{name_esc}\"{op_attr}{lock_attr}{style}>\n",
                layer.id
            ));
            let bounds = crate::geom::PixelRect::from_size(canvas);
            for (i, (step_name, step_vec)) in blend_data.evaluate_steps(bounds).into_iter().enumerate() {
                let step_node = LayerNode::new(
                    layer.id.saturating_mul(1000).saturating_add(i as u64 + 1),
                    step_name,
                    LayerKind::Vector(step_vec),
                );
                write_svg_layer(&step_node, canvas, dpi, out, indent + 2)?;
            }
            out.push_str(&format!("{pad}</g>\n"));
        }
        LayerKind::Vector(vec_data) => {
            let d = encode_vector_path_d(&vec_data.path);
            let fill_attr = if vec_data.fill_gradient.is_some() {
                format!(" fill=\"url(#grad-fill-layer-{})\"", layer.id)
            } else {
                match vec_data.fill_color {
                    Some(c) => format!(" fill=\"{}\" fill-opacity=\"{:.4}\"", hex_rgb(c), f32::from(c.a) / 255.0),
                    None => " fill=\"none\"".to_string(),
                }
            };
            let rule_attr = if vec_data.path.fill_rule == FillRule::EvenOdd {
                " fill-rule=\"evenodd\""
            } else {
                " fill-rule=\"nonzero\""
            };
            let stroke_attr = match vec_data.stroke {
                Some(st) if st.enabled && st.width > 0.0 => {
                    if vec_data.stroke_gradient.is_some() {
                        format!(" stroke=\"url(#grad-stroke-layer-{})\" stroke-width=\"{:.3}\"", layer.id, st.width)
                    } else {
                        format!(
                            " stroke=\"{}\" stroke-width=\"{:.3}\" stroke-opacity=\"{:.4}\"",
                            hex_rgb(st.color),
                            st.width,
                            f32::from(st.color.a) / 255.0
                        )
                    }
                }
                _ => " stroke=\"none\"".to_string(),
            };
            let ops_attr = if vec_data.path.subpaths.iter().any(|s| s.op != PathOp::Combine) {
                let joined: Vec<&str> = vec_data.path.subpaths.iter().map(|s| s.op.key()).collect();
                format!(" data-subpath-ops=\"{}\"", joined.join(","))
            } else {
                String::new()
            };
            out.push_str(&format!(
                "{pad}<path id=\"layer-{}\" data-name=\"{name_esc}\" d=\"{d}\"{fill_attr}{rule_attr}{stroke_attr}{ops_attr}{op_attr}{lock_attr}{style}/>\n",
                layer.id
            ));
        }
        LayerKind::Text(text_data) => {
            let px_size = text_data.size_pt * (f32::from(dpi.max(1)) / 72.0);
            let anchor = match text_data.align {
                TextAlign::Left => "start",
                TextAlign::Center => "middle",
                TextAlign::Right => "end",
            };
            let baseline_y = text_data.origin[1] + f64::from(px_size) * 0.85;
            let fill = hex_rgb(text_data.color);
            let fill_op = f32::from(text_data.color.a) / 255.0;
            let fam_esc = xml_escape(&text_data.family);
            out.push_str(&format!(
                "{pad}<text id=\"layer-{}\" data-name=\"{name_esc}\" x=\"{:.2}\" y=\"{:.2}\" font-family=\"{fam_esc}\" font-size=\"{px_size:.2}px\" fill=\"{fill}\" fill-opacity=\"{fill_op:.4}\" text-anchor=\"{anchor}\" data-pt=\"{:.2}\" data-line-height=\"{:.3}\" data-origin-y=\"{:.2}\"{op_attr}{lock_attr}{style}>",
                layer.id, text_data.origin[0], baseline_y, text_data.size_pt, text_data.line_height_mul, text_data.origin[1]
            ));
            let lines: Vec<&str> = text_data.body.split('\n').collect();
            if lines.len() <= 1 {
                out.push_str(&xml_escape(&text_data.body));
            } else {
                let step = f64::from(px_size) * 1.15 * f64::from(text_data.line_height_mul.clamp(0.5, 4.0));
                for (i, line) in lines.iter().enumerate() {
                    let dy = if i == 0 { 0.0 } else { step };
                    out.push_str(&format!(
                        "<tspan x=\"{:.2}\" dy=\"{dy:.2}\">{}</tspan>",
                        text_data.origin[0],
                        xml_escape(line)
                    ));
                }
            }
            out.push_str("</text>\n");
        }
        LayerKind::SolidFill { color } => {
            out.push_str(&format!(
                "{pad}<rect id=\"layer-{}\" data-name=\"{name_esc}\" data-layer-kind=\"solid_fill\" x=\"0\" y=\"0\" width=\"{}\" height=\"{}\" fill=\"{}\" fill-opacity=\"{:.4}\"{op_attr}{lock_attr}{style}/>\n",
                layer.id,
                canvas.width,
                canvas.height,
                hex_rgb(*color),
                f32::from(color.a) / 255.0
            ));
        }
        LayerKind::Raster(surface) | LayerKind::File(crate::doc::FileLayerData { surface, .. }) => {
            let full = surface.to_rgba8(canvas.width, canvas.height);
            if let Some((rx, ry, rw, rh, cropped)) = crop_non_empty_rgba(&full, canvas.width, canvas.height) {
                let img = RgbaImage::from_raw(rw, rh, cropped)
                    .ok_or_else(|| EngineError::Failed("SVG raster export buffer mismatch".to_string()))?;
                let png_bytes = encode_rgba_image(&img, "png", 100)?;
                let b64 = encode_base64(&png_bytes);
                out.push_str(&format!(
                    "{pad}<image id=\"layer-{}\" data-name=\"{name_esc}\" x=\"{rx}\" y=\"{ry}\" width=\"{rw}\" height=\"{rh}\" href=\"data:image/png;base64,{b64}\"{op_attr}{lock_attr}{style}/>\n",
                    layer.id
                ));
            } else {
                out.push_str(&format!(
                    "{pad}<g id=\"layer-{}\" data-name=\"{name_esc}\" data-empty-raster=\"1\"{op_attr}{lock_attr}{style}/>\n",
                    layer.id
                ));
            }
        }
        LayerKind::Adjustment(_) | LayerKind::GradientFill(_) | LayerKind::Clone { .. } => {}
    }
    Ok(())
}

fn build_layer_style(layer: &LayerNode) -> String {
    let mut parts = Vec::new();
    if !layer.visible {
        parts.push("display:none".to_string());
    }
    if let Some(css_blend) = blend_to_css(layer.blend) {
        parts.push(format!("mix-blend-mode:{css_blend}"));
    }
    if parts.is_empty() { String::new() } else { format!(" style=\"{}\"", parts.join(";")) }
}

fn crop_non_empty_rgba(full: &[u8], w: u32, h: u32) -> Option<(u32, u32, u32, u32, Vec<u8>)> {
    let wu = w as usize;
    let hu = h as usize;
    let (mut x0, mut y0, mut x1, mut y1) = (wu, hu, 0usize, 0usize);
    for y in 0..hu {
        for x in 0..wu {
            if full[(y * wu + x) * 4 + 3] > 0 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    let tw = x1 - x0;
    let th = y1 - y0;
    let mut out = Vec::with_capacity(tw * th * 4);
    for y in y0..y1 {
        let start = (y * wu + x0) * 4;
        out.extend_from_slice(&full[start..start + tw * 4]);
    }
    Some((x0 as u32, y0 as u32, tw as u32, th as u32, out))
}

fn encode_vector_path_d(path: &VectorPath) -> String {
    use std::fmt::Write;
    let mut d = String::new();
    for sub in &path.subpaths {
        let n = sub.knots.len();
        if n == 0 {
            continue;
        }
        if !d.is_empty() {
            d.push(' ');
        }
        let k0 = &sub.knots[0];
        let _ = write!(d, "M{:.3} {:.3}", k0.anchor[0], k0.anchor[1]);
        let segs = if sub.closed { n } else { n - 1 };
        for i in 0..segs {
            let a = &sub.knots[i];
            let b = &sub.knots[(i + 1) % n];
            let a_line = (a.out_ctrl[0] - a.anchor[0]).abs() < 1e-3 && (a.out_ctrl[1] - a.anchor[1]).abs() < 1e-3;
            let b_line = (b.in_ctrl[0] - b.anchor[0]).abs() < 1e-3 && (b.in_ctrl[1] - b.anchor[1]).abs() < 1e-3;
            if a_line && b_line {
                let _ = write!(d, " L{:.3} {:.3}", b.anchor[0], b.anchor[1]);
            } else {
                let _ = write!(
                    d,
                    " C{:.3} {:.3} {:.3} {:.3} {:.3} {:.3}",
                    a.out_ctrl[0], a.out_ctrl[1], b.in_ctrl[0], b.in_ctrl[1], b.anchor[0], b.anchor[1]
                );
            }
        }
        if sub.closed {
            d.push_str(" Z");
        }
    }
    d
}

fn hex_rgb(c: Rgba8) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

/// Imports an `.svg` file into a layered [`PainterDocument`] preserving `Vector`, `Text`, `Raster`, and `Group`.
pub fn open_svg_file(path: &Path, doc_id: u64) -> Result<ImportDocumentReport> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| EngineError::Failed(format!("failed reading `{}`: {e}", path.display())))?;
    let parsed =
        roxmltree::Document::parse(&text).map_err(|e| EngineError::Failed(format!("malformed SVG XML: {e}")))?;
    let root = parsed.root_element();
    if root.tag_name().name() != "svg" {
        return Err(EngineError::Failed("SVG root element must be `<svg>`".to_string()));
    }

    let dpi = root.attribute("data-dpi").and_then(|s| s.parse::<u16>().ok()).unwrap_or(72).clamp(1, 2400);
    let vb = root.attribute("viewBox").and_then(parse_viewbox);
    let raw_w = root.attribute("width").and_then(parse_svg_length);
    let raw_h = root.attribute("height").and_then(parse_svg_length);
    let width =
        raw_w.or_else(|| vb.map(|v| v[2])).unwrap_or(800.0).round().clamp(1.0, f64::from(MAX_CANVAS_SIDE)) as u32;
    let height =
        raw_h.or_else(|| vb.map(|v| v[3])).unwrap_or(600.0).round().clamp(1.0, f64::from(MAX_CANVAS_SIDE)) as u32;

    let root_xform = if let Some([vx, vy, vw, vh]) = vb
        && vw > 1e-6
        && vh > 1e-6
    {
        Affine::scale_non_uniform(f64::from(width) / vw, f64::from(height) / vh) * Affine::translate((-vx, -vy))
    } else {
        Affine::IDENTITY
    };

    let size = PixelSize { width, height };
    let bounds = PixelRect::from_size(size);
    let gradients = parse_svg_gradient_defs(root);
    let mut ctx = SvgImportCtx { next_id: 1, node_count: 0, bounds, dpi, gradients, warnings: Vec::new() };
    let base_style = SvgInheritedStyle::default();
    let layers = ctx.parse_children(root, root_xform, &base_style)?;
    let layer_count = layers.len();
    let title = path.file_name().map_or_else(|| "SVG Document".to_string(), |n| n.to_string_lossy().into_owned());
    let mut doc = PainterDocument::from_layers(doc_id, title, Some(path.to_string_lossy().into_owned()), size, layers);
    doc.dpi = dpi;
    Ok(ImportDocumentReport { document: doc, format: "image/svg+xml".to_string(), layer_count, warnings: ctx.warnings })
}

#[derive(Clone)]
struct SvgInheritedStyle {
    fill: Option<Rgba8>,
    fill_gradient: Option<VectorGradient>,
    fill_opacity: f32,
    stroke: Option<Rgba8>,
    stroke_gradient: Option<VectorGradient>,
    stroke_width: f32,
    stroke_opacity: f32,
    fill_rule: FillRule,
}

impl Default for SvgInheritedStyle {
    fn default() -> Self {
        Self {
            fill: Some(Rgba8::rgb(0, 0, 0)),
            fill_gradient: None,
            fill_opacity: 1.0,
            stroke: None,
            stroke_gradient: None,
            stroke_width: 1.0,
            stroke_opacity: 1.0,
            fill_rule: FillRule::NonZero,
        }
    }
}

struct SvgImportCtx {
    next_id: u64,
    node_count: usize,
    bounds: PixelRect,
    dpi: u16,
    gradients: BTreeMap<String, VectorGradient>,
    warnings: Vec<String>,
}

impl SvgImportCtx {
    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    fn parse_children(
        &mut self,
        parent: Node<'_, '_>,
        parent_xf: Affine,
        inherited: &SvgInheritedStyle,
    ) -> Result<Vec<LayerNode>> {
        let mut out = Vec::new();
        for child in parent.children().filter(Node::is_element) {
            self.node_count += 1;
            if self.node_count > MAX_SVG_NODES {
                return Err(EngineError::Failed(format!("SVG exceeds {MAX_SVG_NODES} element safety limit")));
            }
            if let Some(layer) = self.parse_element(child, parent_xf, inherited)? {
                out.push(layer);
            }
        }
        Ok(out)
    }

    fn parse_element(
        &mut self,
        node: Node<'_, '_>,
        parent_xf: Affine,
        inherited: &SvgInheritedStyle,
    ) -> Result<Option<LayerNode>> {
        let tag = node.tag_name().name();
        if matches!(tag, "defs" | "title" | "desc" | "metadata" | "style") {
            return Ok(None);
        }

        let local_xf = node.attribute("transform").map(parse_transform).unwrap_or(Affine::IDENTITY);
        let xf = parent_xf * local_xf;
        let style = merge_style(node, inherited, &self.gradients);
        let opacity = attr_or_style(node, "opacity").and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.0).clamp(0.0, 1.0);
        let visible =
            attr_or_style(node, "display") != Some("none") && attr_or_style(node, "visibility") != Some("hidden");
        let locked = node.attribute("data-locked") == Some("true");
        let blend = attr_or_style(node, "mix-blend-mode").and_then(css_to_blend).unwrap_or(BlendMode::Normal);
        let id = self.alloc_id();
        let name = node
            .attribute("data-name")
            .or_else(|| node.attribute("id"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map_or_else(|| format!("{} {id}", capitalize(tag)), str::to_string);

        match tag {
            "g" => {
                if node.attribute("data-empty-raster") == Some("1") {
                    let mut ln = LayerNode::new(id, name, LayerKind::Raster(TiledSurface::empty()));
                    ln.visible = visible;
                    ln.locked = locked;
                    ln.opacity = opacity;
                    ln.blend = blend;
                    return Ok(Some(ln));
                }
                let children = self.parse_children(node, xf, &style)?;
                let vector_layer = node.attribute("data-vector-layer") == Some("true");
                let pass_through = node.attribute("data-pass-through").is_some_and(|v| v == "true")
                    || (!vector_layer
                        && blend == BlendMode::Normal
                        && node.attribute("data-pass-through") != Some("false"));
                let mut ln = LayerNode::new(id, name, LayerKind::Group { children, pass_through, vector_layer });
                ln.visible = visible;
                ln.locked = locked;
                ln.opacity = opacity;
                ln.expanded = !vector_layer;
                ln.blend = if pass_through && blend == BlendMode::Normal { BlendMode::PassThrough } else { blend };
                Ok(Some(ln))
            }
            "rect" if node.attribute("data-layer-kind") == Some("solid_fill") => {
                let mut color = style.fill.unwrap_or(Rgba8::rgb(0, 0, 0));
                color.a = (f32::from(color.a) * style.fill_opacity).round() as u8;
                let mut ln = LayerNode::new(id, name, LayerKind::SolidFill { color });
                ln.visible = visible;
                ln.locked = locked;
                ln.opacity = opacity;
                ln.blend = blend;
                Ok(Some(ln))
            }
            "path" => {
                let d = node.attribute("d").unwrap_or("");
                let bez =
                    BezPath::from_svg(d).map_err(|e| EngineError::Failed(format!("invalid SVG path `{name}`: {e}")))?;
                let ops: Vec<PathOp> = node
                    .attribute("data-subpath-ops")
                    .map(|raw| raw.split(',').filter_map(PathOp::from_key).collect())
                    .unwrap_or_default();
                Ok(Some(self.build_vector_layer(id, name, visible, locked, opacity, blend, bez, xf, &style, &ops)))
            }
            "rect" => {
                let x = node.attribute("x").and_then(parse_svg_length).unwrap_or(0.0);
                let y = node.attribute("y").and_then(parse_svg_length).unwrap_or(0.0);
                let w = node.attribute("width").and_then(parse_svg_length).unwrap_or(0.0);
                let h = node.attribute("height").and_then(parse_svg_length).unwrap_or(0.0);
                let rx =
                    node.attribute("rx").or_else(|| node.attribute("ry")).and_then(parse_svg_length).unwrap_or(0.0);
                let kind = if rx > 0.1 { ShapeKind::RoundedRect } else { ShapeKind::Rectangle };
                let sub = build_shape_subpath(ShapeBuildSpec {
                    kind,
                    x0: x,
                    y0: y,
                    x1: x + w,
                    y1: y + h,
                    corner_radius: rx,
                    corner_radii: None,
                    sides: 4,
                    star_ratio: 0.45,
                    op: PathOp::Combine,
                });
                let sub = transform_subpath(&sub, xf);
                Ok(Some(self.vector_layer_from_subpaths(
                    id,
                    name,
                    visible,
                    locked,
                    opacity,
                    blend,
                    vec![sub],
                    xf,
                    &style,
                )))
            }
            "circle" | "ellipse" => {
                let cx = node.attribute("cx").and_then(parse_svg_length).unwrap_or(0.0);
                let cy = node.attribute("cy").and_then(parse_svg_length).unwrap_or(0.0);
                let (rx, ry) = if tag == "circle" {
                    let r = node.attribute("r").and_then(parse_svg_length).unwrap_or(0.0);
                    (r, r)
                } else {
                    (
                        node.attribute("rx").and_then(parse_svg_length).unwrap_or(0.0),
                        node.attribute("ry").and_then(parse_svg_length).unwrap_or(0.0),
                    )
                };
                let sub = ellipse_subpath(cx, cy, rx, ry);
                let sub = transform_subpath(&sub, xf);
                Ok(Some(self.vector_layer_from_subpaths(
                    id,
                    name,
                    visible,
                    locked,
                    opacity,
                    blend,
                    vec![sub],
                    xf,
                    &style,
                )))
            }
            "polygon" | "polyline" => {
                let pts = parse_points_list(node.attribute("points").unwrap_or(""));
                let knots: Vec<VectorKnot> = pts
                    .into_iter()
                    .map(|(px, py)| {
                        let tp = xf * Point::new(px, py);
                        VectorKnot::corner(tp.x, tp.y)
                    })
                    .collect();
                let sub = VectorSubpath { knots, closed: tag == "polygon", op: PathOp::Combine };
                Ok(Some(self.vector_layer_from_subpaths(
                    id,
                    name,
                    visible,
                    locked,
                    opacity,
                    blend,
                    vec![sub],
                    xf,
                    &style,
                )))
            }
            "line" => {
                let x1 = node.attribute("x1").and_then(parse_svg_length).unwrap_or(0.0);
                let y1 = node.attribute("y1").and_then(parse_svg_length).unwrap_or(0.0);
                let x2 = node.attribute("x2").and_then(parse_svg_length).unwrap_or(0.0);
                let y2 = node.attribute("y2").and_then(parse_svg_length).unwrap_or(0.0);
                let p1 = xf * Point::new(x1, y1);
                let p2 = xf * Point::new(x2, y2);
                let sub = VectorSubpath {
                    knots: vec![VectorKnot::corner(p1.x, p1.y), VectorKnot::corner(p2.x, p2.y)],
                    closed: false,
                    op: PathOp::Combine,
                };
                Ok(Some(self.vector_layer_from_subpaths(
                    id,
                    name,
                    visible,
                    locked,
                    opacity,
                    blend,
                    vec![sub],
                    xf,
                    &style,
                )))
            }
            "text" => Ok(Some(self.parse_text_node(node, id, name, visible, locked, opacity, blend, xf, &style))),
            "image" => self.parse_image_node(node, id, name, visible, locked, opacity, blend, xf),
            other => {
                self.warnings.push(format!("Skipped unsupported SVG element `<{other}>`"));
                Ok(None)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_vector_layer(
        &self,
        id: u64,
        name: String,
        visible: bool,
        locked: bool,
        opacity: f32,
        blend: BlendMode,
        mut bez: BezPath,
        xf: Affine,
        style: &SvgInheritedStyle,
        subpath_ops: &[PathOp],
    ) -> LayerNode {
        bez.apply_affine(xf);
        let mut subpaths = bez_path_to_subpaths(&bez);
        for (sub, &op) in subpaths.iter_mut().zip(subpath_ops.iter()) {
            sub.op = op;
        }
        self.vector_layer_from_subpaths(id, name, visible, locked, opacity, blend, subpaths, xf, style)
    }

    #[allow(clippy::too_many_arguments)]
    fn vector_layer_from_subpaths(
        &self,
        id: u64,
        name: String,
        visible: bool,
        locked: bool,
        opacity: f32,
        blend: BlendMode,
        subpaths: Vec<VectorSubpath>,
        xf: Affine,
        style: &SvgInheritedStyle,
    ) -> LayerNode {
        let fill_color = style.fill.map(|mut c| {
            c.a = (f32::from(c.a) * style.fill_opacity).round().clamp(0.0, 255.0) as u8;
            c
        });
        let xf_scale = affine_scale(xf);
        let stroke = style
            .stroke
            .map(|mut c| {
                c.a = (f32::from(c.a) * style.stroke_opacity).round().clamp(0.0, 255.0) as u8;
                ShapeStroke {
                    enabled: style.stroke_width > 0.0,
                    width: (style.stroke_width * xf_scale as f32).max(0.5),
                    color: c,
                    ..ShapeStroke::default()
                }
            })
            .or_else(|| {
                style.stroke_gradient.as_ref().map(|_| ShapeStroke {
                    enabled: style.stroke_width > 0.0,
                    width: (style.stroke_width * xf_scale as f32).max(0.5),
                    color: Rgba8::rgb(0, 0, 0),
                    ..ShapeStroke::default()
                })
            });
        let path = VectorPath { subpaths, fill_rule: style.fill_rule, inverted: false };
        let mut data = VectorLayerData::new(path, fill_color, stroke, self.bounds);
        if style.fill_gradient.is_some() || style.stroke_gradient.is_some() {
            data.fill_gradient = style.fill_gradient.clone().map(Box::new);
            data.stroke_gradient = style.stroke_gradient.clone().map(Box::new);
            data.rebuild_cache(self.bounds);
        }
        let mut ln = LayerNode::new(id, name, LayerKind::Vector(data));
        ln.visible = visible;
        ln.locked = locked;
        ln.opacity = opacity;
        ln.blend = blend;
        ln
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_text_node(
        &self,
        node: Node<'_, '_>,
        id: u64,
        name: String,
        visible: bool,
        locked: bool,
        opacity: f32,
        blend: BlendMode,
        xf: Affine,
        style: &SvgInheritedStyle,
    ) -> LayerNode {
        let x = node.attribute("x").and_then(parse_svg_length).unwrap_or(0.0);
        let y_attr = node.attribute("y").and_then(parse_svg_length).unwrap_or(24.0);
        let px_size = attr_or_style(node, "font-size").and_then(parse_svg_length).unwrap_or(24.0) as f32;
        let xf_scale = affine_scale(xf) as f32;
        let size_pt = node
            .attribute("data-pt")
            .and_then(|s| s.parse::<f32>().ok())
            .unwrap_or_else(|| px_size * xf_scale * 72.0 / f32::from(self.dpi.max(1)));
        let origin_y = node
            .attribute("data-origin-y")
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or_else(|| (y_attr - f64::from(px_size) * 0.85).max(0.0));
        let pt = xf * Point::new(x, origin_y);
        let family = attr_or_style(node, "font-family")
            .map(|s| s.trim_matches(['"', '\'', ' ']).to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Noto Sans".to_string());
        let align = match attr_or_style(node, "text-anchor") {
            Some("middle") => TextAlign::Center,
            Some("end") => TextAlign::Right,
            _ => TextAlign::Left,
        };
        let line_height_mul = node.attribute("data-line-height").and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.2);
        let mut color = style.fill.unwrap_or(Rgba8::rgb(0, 0, 0));
        color.a = (f32::from(color.a) * style.fill_opacity).round().clamp(0.0, 255.0) as u8;

        let tspans: Vec<String> = node
            .children()
            .filter(|c| c.is_element() && c.tag_name().name() == "tspan")
            .map(|ts| ts.text().unwrap_or("").to_string())
            .collect();
        let body = if tspans.is_empty() { node.text().unwrap_or("").to_string() } else { tspans.join("\n") };

        let mut text_data = TextLayerData {
            body,
            family,
            size_pt,
            color,
            origin: [pt.x, pt.y],
            align,
            line_height_mul,
            tracking: 0.0,
            cache: TiledSurface::empty(),
        };
        text_data.rebuild_cache(self.bounds, self.dpi, false);
        let mut ln = LayerNode::new(id, name, LayerKind::Text(text_data));
        ln.visible = visible;
        ln.locked = locked;
        ln.opacity = opacity;
        ln.blend = blend;
        ln
    }

    #[allow(clippy::too_many_arguments)]
    fn parse_image_node(
        &mut self,
        node: Node<'_, '_>,
        id: u64,
        name: String,
        visible: bool,
        locked: bool,
        opacity: f32,
        blend: BlendMode,
        xf: Affine,
    ) -> Result<Option<LayerNode>> {
        let href =
            node.attribute("href").or_else(|| node.attribute(("http://www.w3.org/1999/xlink", "href"))).unwrap_or("");
        let Some(b64_part) = href.split_once("base64,").map(|(_, b)| b) else {
            self.warnings.push(format!("Skipped external `<image>` on `{name}` (only data-URI base64 is supported)"));
            return Ok(None);
        };
        let raw_bytes = decode_base64(b64_part)
            .ok_or_else(|| EngineError::Failed(format!("invalid base64 image payload on `{name}`")))?;
        let dyn_img = image::load_from_memory(&raw_bytes)
            .map_err(|e| EngineError::Failed(format!("failed decoding embedded SVG image `{name}`: {e}")))?;
        let rgba = dyn_img.into_rgba8();
        let x = node.attribute("x").and_then(parse_svg_length).unwrap_or(0.0);
        let y = node.attribute("y").and_then(parse_svg_length).unwrap_or(0.0);
        let w = node.attribute("width").and_then(parse_svg_length).unwrap_or(f64::from(rgba.width()));
        let h = node.attribute("height").and_then(parse_svg_length).unwrap_or(f64::from(rgba.height()));
        let pos = xf * Point::new(x, y);
        let tw = w.round().max(1.0) as u32;
        let th = h.round().max(1.0) as u32;
        let final_rgba = if (tw, th) != rgba.dimensions() {
            image::imageops::resize(&rgba, tw, th, image::imageops::FilterType::Triangle)
        } else {
            rgba
        };
        let surface =
            TiledSurface::from_rgba8_offset(pos.x.round() as i32, pos.y.round() as i32, tw, th, final_rgba.as_raw());
        let mut ln = LayerNode::new(id, name, LayerKind::Raster(surface));
        ln.visible = visible;
        ln.locked = locked;
        ln.opacity = opacity;
        ln.blend = blend;
        Ok(Some(ln))
    }
}

fn bez_path_to_subpaths(bez: &BezPath) -> Vec<VectorSubpath> {
    let mut subpaths = Vec::new();
    let mut cur: Vec<VectorKnot> = Vec::new();
    let mut cur_pt = Point::ZERO;
    for el in bez.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                if !cur.is_empty() {
                    subpaths.push(VectorSubpath {
                        knots: std::mem::take(&mut cur),
                        closed: false,
                        op: PathOp::Combine,
                    });
                }
                cur.push(VectorKnot::corner(p.x, p.y));
                cur_pt = p;
            }
            PathEl::LineTo(p) => {
                cur.push(VectorKnot::corner(p.x, p.y));
                cur_pt = p;
            }
            PathEl::QuadTo(q, p) => {
                let c1 = [cur_pt.x + (2.0 / 3.0) * (q.x - cur_pt.x), cur_pt.y + (2.0 / 3.0) * (q.y - cur_pt.y)];
                let c2 = [p.x + (2.0 / 3.0) * (q.x - p.x), p.y + (2.0 / 3.0) * (q.y - p.y)];
                if let Some(last) = cur.last_mut() {
                    last.out_ctrl = c1;
                }
                cur.push(VectorKnot {
                    anchor: [p.x, p.y],
                    in_ctrl: c2,
                    out_ctrl: [p.x, p.y],
                    smooth: false,
                    symmetric: false,
                    width_scale: 1.0,
                });
                cur_pt = p;
            }
            PathEl::CurveTo(c1, c2, p) => {
                if let Some(last) = cur.last_mut() {
                    last.out_ctrl = [c1.x, c1.y];
                }
                cur.push(VectorKnot {
                    anchor: [p.x, p.y],
                    in_ctrl: [c2.x, c2.y],
                    out_ctrl: [p.x, p.y],
                    smooth: false,
                    symmetric: false,
                    width_scale: 1.0,
                });
                cur_pt = p;
            }
            PathEl::ClosePath => {
                if cur.len() >= 2 {
                    let first = cur[0].anchor;
                    let last = cur[cur.len() - 1];
                    if (last.anchor[0] - first[0]).abs() < 1e-3 && (last.anchor[1] - first[1]).abs() < 1e-3 {
                        cur[0].in_ctrl = last.in_ctrl;
                        cur.pop();
                    }
                    subpaths.push(VectorSubpath { knots: std::mem::take(&mut cur), closed: true, op: PathOp::Combine });
                } else {
                    cur.clear();
                }
            }
        }
    }
    if !cur.is_empty() {
        subpaths.push(VectorSubpath { knots: cur, closed: false, op: PathOp::Combine });
    }
    subpaths
}

fn ellipse_subpath(cx: f64, cy: f64, rx: f64, ry: f64) -> VectorSubpath {
    let kx = rx * KAPPA;
    let ky = ry * KAPPA;
    VectorSubpath {
        knots: vec![
            VectorKnot::smooth_pt([cx, cy - ry], [cx - kx, cy - ry], [cx + kx, cy - ry]),
            VectorKnot::smooth_pt([cx + rx, cy], [cx + rx, cy - ky], [cx + rx, cy + ky]),
            VectorKnot::smooth_pt([cx, cy + ry], [cx + kx, cy + ry], [cx - kx, cy + ry]),
            VectorKnot::smooth_pt([cx - rx, cy], [cx - rx, cy + ky], [cx - rx, cy - ky]),
        ],
        closed: true,
        op: PathOp::Combine,
    }
}

fn transform_subpath(sub: &VectorSubpath, xf: Affine) -> VectorSubpath {
    let knots = sub
        .knots
        .iter()
        .map(|k| {
            let a = xf * Point::new(k.anchor[0], k.anchor[1]);
            let ic = xf * Point::new(k.in_ctrl[0], k.in_ctrl[1]);
            let oc = xf * Point::new(k.out_ctrl[0], k.out_ctrl[1]);
            VectorKnot {
                anchor: [a.x, a.y],
                in_ctrl: [ic.x, ic.y],
                out_ctrl: [oc.x, oc.y],
                smooth: k.smooth,
                symmetric: k.symmetric,
                width_scale: k.width_scale,
            }
        })
        .collect();
    VectorSubpath { knots, closed: sub.closed, op: sub.op }
}

fn attr_or_style<'a>(node: Node<'a, 'a>, key: &str) -> Option<&'a str> {
    if let Some(style) = node.attribute("style") {
        for decl in style.split(';') {
            if let Some((k, v)) = decl.split_once(':')
                && k.trim().eq_ignore_ascii_case(key)
            {
                return Some(v.trim());
            }
        }
    }
    node.attribute(key).map(str::trim)
}

fn merge_style(
    node: Node<'_, '_>,
    parent: &SvgInheritedStyle,
    gradients: &BTreeMap<String, VectorGradient>,
) -> SvgInheritedStyle {
    let mut s = parent.clone();
    if let Some(raw) = attr_or_style(node, "fill") {
        if let Some(grad_id) = parse_svg_url_ref(raw)
            && let Some(grad) = gradients.get(grad_id)
        {
            s.fill = None;
            s.fill_gradient = Some(grad.clone());
        } else {
            s.fill_gradient = None;
            s.fill = parse_svg_color(raw);
        }
    }
    if let Some(raw) = attr_or_style(node, "fill-opacity")
        && let Ok(v) = raw.parse::<f32>()
    {
        s.fill_opacity = v.clamp(0.0, 1.0);
    }
    if let Some(raw) = attr_or_style(node, "stroke") {
        if let Some(grad_id) = parse_svg_url_ref(raw)
            && let Some(grad) = gradients.get(grad_id)
        {
            s.stroke = None;
            s.stroke_gradient = Some(grad.clone());
        } else {
            s.stroke_gradient = None;
            s.stroke = parse_svg_color(raw);
        }
    }
    if let Some(raw) = attr_or_style(node, "stroke-width")
        && let Some(v) = parse_svg_length(raw)
    {
        s.stroke_width = (v as f32).max(0.0);
    }
    if let Some(raw) = attr_or_style(node, "stroke-opacity")
        && let Ok(v) = raw.parse::<f32>()
    {
        s.stroke_opacity = v.clamp(0.0, 1.0);
    }
    if let Some(raw) = attr_or_style(node, "fill-rule") {
        s.fill_rule = FillRule::from_key(raw);
    }
    s
}

fn parse_svg_color(raw: &str) -> Option<Rgba8> {
    let t = raw.trim();
    if t.eq_ignore_ascii_case("none") || t.eq_ignore_ascii_case("transparent") {
        return None;
    }
    if let Some(hex) = t.strip_prefix('#') {
        return match hex.len() {
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                Some(Rgba8::rgb(r, g, b))
            }
            6 => Some(Rgba8::rgb(
                u8::from_str_radix(&hex[0..2], 16).ok()?,
                u8::from_str_radix(&hex[2..4], 16).ok()?,
                u8::from_str_radix(&hex[4..6], 16).ok()?,
            )),
            8 => Some(Rgba8::rgba(
                u8::from_str_radix(&hex[0..2], 16).ok()?,
                u8::from_str_radix(&hex[2..4], 16).ok()?,
                u8::from_str_radix(&hex[4..6], 16).ok()?,
                u8::from_str_radix(&hex[6..8], 16).ok()?,
            )),
            _ => None,
        };
    }
    if let Some(inner) = t.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let p: Vec<u8> = inner.split(',').filter_map(|v| v.trim().parse::<u8>().ok()).collect();
        if p.len() >= 3 {
            return Some(Rgba8::rgb(p[0], p[1], p[2]));
        }
    }
    if let Some(inner) = t.strip_prefix("rgba(").and_then(|s| s.strip_suffix(')')) {
        let p: Vec<f32> = inner.split(',').filter_map(|v| v.trim().parse::<f32>().ok()).collect();
        if p.len() >= 4 {
            return Some(Rgba8::rgba(p[0] as u8, p[1] as u8, p[2] as u8, (p[3] * 255.0).round() as u8));
        }
    }
    match t.to_ascii_lowercase().as_str() {
        "black" => Some(Rgba8::rgb(0, 0, 0)),
        "white" => Some(Rgba8::rgb(255, 255, 255)),
        "red" => Some(Rgba8::rgb(255, 0, 0)),
        "green" => Some(Rgba8::rgb(0, 128, 0)),
        "lime" => Some(Rgba8::rgb(0, 255, 0)),
        "blue" => Some(Rgba8::rgb(0, 0, 255)),
        "yellow" => Some(Rgba8::rgb(255, 255, 0)),
        "cyan" => Some(Rgba8::rgb(0, 255, 255)),
        "magenta" => Some(Rgba8::rgb(255, 0, 255)),
        "orange" => Some(Rgba8::rgb(255, 165, 0)),
        "purple" => Some(Rgba8::rgb(128, 0, 128)),
        "gray" | "grey" => Some(Rgba8::rgb(128, 128, 128)),
        "silver" => Some(Rgba8::rgb(192, 192, 192)),
        "navy" => Some(Rgba8::rgb(0, 0, 128)),
        "teal" => Some(Rgba8::rgb(0, 128, 128)),
        "maroon" => Some(Rgba8::rgb(128, 0, 0)),
        "olive" => Some(Rgba8::rgb(128, 128, 0)),
        "aqua" => Some(Rgba8::rgb(0, 255, 255)),
        "fuchsia" => Some(Rgba8::rgb(255, 0, 255)),
        _ => None,
    }
}

fn affine_scale(xf: Affine) -> f64 {
    let c = xf.as_coeffs();
    let sx = c[0].hypot(c[1]);
    let sy = c[2].hypot(c[3]);
    (sx * sy).sqrt().max(0.01)
}

fn parse_svg_length(raw: &str) -> Option<f64> {
    let t = raw.trim();
    if let Some(v) = t.strip_suffix("px") {
        v.trim().parse::<f64>().ok()
    } else if let Some(v) = t.strip_suffix("pt") {
        v.trim().parse::<f64>().ok().map(|n| n * 96.0 / 72.0)
    } else if let Some(v) = t.strip_suffix("in") {
        v.trim().parse::<f64>().ok().map(|n| n * 96.0)
    } else if let Some(v) = t.strip_suffix("cm") {
        v.trim().parse::<f64>().ok().map(|n| n * 96.0 / 2.54)
    } else if let Some(v) = t.strip_suffix("mm") {
        v.trim().parse::<f64>().ok().map(|n| n * 96.0 / 25.4)
    } else {
        t.parse::<f64>().ok()
    }
}

fn parse_viewbox(raw: &str) -> Option<[f64; 4]> {
    let nums: Vec<f64> = raw
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<f64>().ok())
        .collect();
    (nums.len() == 4).then(|| [nums[0], nums[1], nums[2], nums[3]])
}

fn parse_points_list(raw: &str) -> Vec<(f64, f64)> {
    let nums: Vec<f64> = raw
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<f64>().ok())
        .collect();
    nums.as_chunks::<2>().0.iter().map(|c| (c[0], c[1])).collect()
}

fn parse_transform(raw: &str) -> Affine {
    let mut xf = Affine::IDENTITY;
    let mut rest = raw.trim();
    while let Some(open) = rest.find('(') {
        let name = rest[..open].trim();
        let after = &rest[open + 1..];
        let Some(close) = after.find(')') else {
            break;
        };
        let args: Vec<f64> = after[..close]
            .split(|c: char| c.is_ascii_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
            .filter_map(|s| s.parse::<f64>().ok())
            .collect();
        let step = match name {
            "translate" => {
                Affine::translate((args.first().copied().unwrap_or(0.0), args.get(1).copied().unwrap_or(0.0)))
            }
            "scale" => {
                let sx = args.first().copied().unwrap_or(1.0);
                let sy = args.get(1).copied().unwrap_or(sx);
                Affine::scale_non_uniform(sx, sy)
            }
            "rotate" => {
                let deg = args.first().copied().unwrap_or(0.0).to_radians();
                if args.len() >= 3 {
                    let cx = args[1];
                    let cy = args[2];
                    Affine::translate((cx, cy)) * Affine::rotate(deg) * Affine::translate((-cx, -cy))
                } else {
                    Affine::rotate(deg)
                }
            }
            "matrix" if args.len() >= 6 => Affine::new([args[0], args[1], args[2], args[3], args[4], args[5]]),
            _ => Affine::IDENTITY,
        };
        xf *= step;
        rest = after[close + 1..].trim();
    }
    xf
}

fn capitalize(s: &str) -> String {
    let mut ch = s.chars();
    match ch.next() {
        Some(first) => first.to_uppercase().collect::<String>() + ch.as_str(),
        None => "Layer".to_string(),
    }
}

fn blend_to_css(mode: BlendMode) -> Option<&'static str> {
    match mode {
        BlendMode::Normal | BlendMode::PassThrough => None,
        BlendMode::Multiply => Some("multiply"),
        BlendMode::Screen => Some("screen"),
        BlendMode::Overlay => Some("overlay"),
        BlendMode::Darken => Some("darken"),
        BlendMode::Lighten => Some("lighten"),
        BlendMode::ColorDodge => Some("color-dodge"),
        BlendMode::ColorBurn => Some("color-burn"),
        BlendMode::HardLight => Some("hard-light"),
        BlendMode::SoftLight => Some("soft-light"),
        BlendMode::Difference => Some("difference"),
        BlendMode::Exclusion => Some("exclusion"),
        BlendMode::Hue => Some("hue"),
        BlendMode::Saturation => Some("saturation"),
        BlendMode::Color => Some("color"),
        BlendMode::Luminosity => Some("luminosity"),
        _ => None,
    }
}

fn css_to_blend(css: &str) -> Option<BlendMode> {
    match css.trim().to_ascii_lowercase().as_str() {
        "normal" => Some(BlendMode::Normal),
        "multiply" => Some(BlendMode::Multiply),
        "screen" => Some(BlendMode::Screen),
        "overlay" => Some(BlendMode::Overlay),
        "darken" => Some(BlendMode::Darken),
        "lighten" => Some(BlendMode::Lighten),
        "color-dodge" => Some(BlendMode::ColorDodge),
        "color-burn" => Some(BlendMode::ColorBurn),
        "hard-light" => Some(BlendMode::HardLight),
        "soft-light" => Some(BlendMode::SoftLight),
        "difference" => Some(BlendMode::Difference),
        "exclusion" => Some(BlendMode::Exclusion),
        "hue" => Some(BlendMode::Hue),
        "saturation" => Some(BlendMode::Saturation),
        "color" => Some(BlendMode::Color),
        "luminosity" => Some(BlendMode::Luminosity),
        _ => None,
    }
}

const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn encode_base64(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(B64_TABLE[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 { B64_TABLE[((triple >> 6) & 0x3f) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64_TABLE[(triple & 0x3f) as usize] as char } else { '=' });
    }
    out
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = [0u8; 4];
    let mut len = 0usize;
    let mut pad = 0usize;
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                pad += 1;
                0
            }
            _ => return None,
        };
        buf[len] = val;
        len += 1;
        if len == 4 {
            let triple =
                (u32::from(buf[0]) << 18) | (u32::from(buf[1]) << 12) | (u32::from(buf[2]) << 6) | u32::from(buf[3]);
            out.push((triple >> 16) as u8);
            if pad < 2 {
                out.push((triple >> 8) as u8);
            }
            if pad < 1 {
                out.push(triple as u8);
            }
            len = 0;
            pad = 0;
        }
    }
    (len == 0).then_some(out)
}

fn collect_svg_gradient_defs(layer: &LayerNode, out: &mut String) {
    match &layer.kind {
        LayerKind::Group { children, .. } => {
            for child in children {
                collect_svg_gradient_defs(child, out);
            }
        }
        LayerKind::Vector(vec_data) => {
            if let Some(grad) = &vec_data.fill_gradient {
                write_svg_gradient_def(&format!("grad-fill-layer-{}", layer.id), grad, out);
            }
            if let Some(grad) = &vec_data.stroke_gradient {
                write_svg_gradient_def(&format!("grad-stroke-layer-{}", layer.id), grad, out);
            }
        }
        _ => {}
    }
}

fn write_svg_gradient_def(id: &str, grad: &VectorGradient, out: &mut String) {
    let id_esc = xml_escape(id);
    match grad.kind {
        GradientKind::Radial => {
            let r = ((grad.x1 - grad.x0).hypot(grad.y1 - grad.y0)).max(0.01);
            out.push_str(&format!(
                "    <radialGradient id=\"{id_esc}\" gradientUnits=\"objectBoundingBox\" cx=\"{:.4}\" cy=\"{:.4}\" r=\"{r:.4}\">\n",
                grad.x0, grad.y0
            ));
        }
        _ => {
            out.push_str(&format!(
                "    <linearGradient id=\"{id_esc}\" gradientUnits=\"objectBoundingBox\" x1=\"{:.4}\" y1=\"{:.4}\" x2=\"{:.4}\" y2=\"{:.4}\">\n",
                grad.x0, grad.y0, grad.x1, grad.y1
            ));
        }
    }
    for stop in &grad.stops {
        let c = stop.color.resolve(Rgba8::rgb(0, 0, 0), Rgba8::rgb(255, 255, 255));
        out.push_str(&format!(
            "      <stop offset=\"{:.2}%\" stop-color=\"{}\" stop-opacity=\"{:.4}\"/>\n",
            stop.pos * 100.0,
            hex_rgb(c),
            f32::from(c.a) / 255.0
        ));
    }
    if grad.kind == GradientKind::Radial {
        out.push_str("    </radialGradient>\n");
    } else {
        out.push_str("    </linearGradient>\n");
    }
}

fn parse_svg_url_ref(raw: &str) -> Option<&str> {
    let t = raw.trim();
    let inner = t.strip_prefix("url(")?.strip_suffix(')')?.trim();
    let unquoted = inner.trim_matches(|c| c == '\'' || c == '"').trim();
    unquoted.strip_prefix('#').filter(|s| !s.is_empty())
}

fn parse_svg_unit_float(raw: &str) -> Option<f32> {
    let t = raw.trim();
    if let Some(pct) = t.strip_suffix('%') {
        pct.trim().parse::<f32>().ok().map(|v| v / 100.0)
    } else {
        t.parse::<f32>().ok()
    }
}

fn parse_svg_gradient_defs(root: Node<'_, '_>) -> BTreeMap<String, VectorGradient> {
    let mut map = BTreeMap::new();
    for node in root.descendants().filter(Node::is_element) {
        let tag = node.tag_name().name();
        if tag != "linearGradient" && tag != "radialGradient" {
            continue;
        }
        let Some(id) = node.attribute("id").map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let (kind, x0, y0, x1, y1) = if tag == "radialGradient" {
            let cx = node.attribute("cx").and_then(parse_svg_unit_float).unwrap_or(0.5);
            let cy = node.attribute("cy").and_then(parse_svg_unit_float).unwrap_or(0.5);
            let r = node.attribute("r").and_then(parse_svg_unit_float).unwrap_or(0.5).max(0.01);
            (GradientKind::Radial, cx, cy, cx + r, cy)
        } else {
            let x1 = node.attribute("x1").and_then(parse_svg_unit_float).unwrap_or(0.0);
            let y1 = node.attribute("y1").and_then(parse_svg_unit_float).unwrap_or(0.0);
            let x2 = node.attribute("x2").and_then(parse_svg_unit_float).unwrap_or(1.0);
            let y2 = node.attribute("y2").and_then(parse_svg_unit_float).unwrap_or(0.0);
            (GradientKind::Linear, x1, y1, x2, y2)
        };
        let mut stops = Vec::new();
        for child in node.children().filter(|n| n.is_element() && n.tag_name().name() == "stop") {
            let pos = child.attribute("offset").and_then(parse_svg_unit_float).unwrap_or(0.0).clamp(0.0, 1.0);
            let mut c = attr_or_style(child, "stop-color").and_then(parse_svg_color).unwrap_or(Rgba8::rgb(0, 0, 0));
            if let Some(op) = attr_or_style(child, "stop-opacity").and_then(|s| s.parse::<f32>().ok()) {
                c.a = (f32::from(c.a) * op.clamp(0.0, 1.0)).round().clamp(0.0, 255.0) as u8;
            }
            stops.push(GradientStop::fixed(pos, c));
        }
        if stops.len() >= 2 {
            stops.sort_by(|a, b| a.pos.total_cmp(&b.pos));
            map.insert(id.to_string(), VectorGradient { kind, x0, y0, x1, y1, stops });
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compose::flatten_document;

    #[test]
    fn svg_preserves_vector_text_raster_and_group_layers() -> Result<()> {
        let size = PixelSize { width: 64, height: 64 };
        let mut doc = PainterDocument::new(1, "SVG Roundtrip", size, 72, Rgba8::rgb(255, 255, 255));
        let sub = build_shape_subpath(ShapeBuildSpec {
            kind: ShapeKind::RoundedRect,
            x0: 8.0,
            y0: 8.0,
            x1: 44.0,
            y1: 36.0,
            corner_radius: 6.0,
            corner_radii: None,
            sides: 4,
            star_ratio: 0.45,
            op: PathOp::Combine,
        });
        let hole = build_shape_subpath(ShapeBuildSpec {
            kind: ShapeKind::Ellipse,
            x0: 16.0,
            y0: 14.0,
            x1: 32.0,
            y1: 28.0,
            corner_radius: 0.0,
            corner_radii: None,
            sides: 4,
            star_ratio: 0.45,
            op: PathOp::Subtract,
        });
        let vec_layer = VectorLayerData::new(
            VectorPath { subpaths: vec![sub, hole], fill_rule: FillRule::NonZero, inverted: false },
            Some(Rgba8::rgb(40, 120, 220)),
            Some(ShapeStroke { enabled: true, width: 2.0, color: Rgba8::rgb(10, 20, 40), ..ShapeStroke::default() }),
            PixelRect::from_size(size),
        );
        let mut text_data = TextLayerData {
            body: "Hi".to_string(),
            family: "Noto Sans".to_string(),
            size_pt: 16.0,
            color: Rgba8::rgb(20, 20, 20),
            origin: [12.0, 40.0],
            align: TextAlign::Left,
            line_height_mul: 1.2,
            tracking: 0.0,
            cache: TiledSurface::empty(),
        };
        text_data.rebuild_cache(PixelRect::from_size(size), 72, false);
        let mut card = LayerNode::new(3, "Rounded Card", LayerKind::Vector(vec_layer));
        card.blend = BlendMode::Multiply;
        let greeting = LayerNode::new(4, "Greeting", LayerKind::Text(text_data));
        let mut artwork = LayerNode::new(
            2,
            "Artwork",
            LayerKind::Group { pass_through: false, children: vec![card, greeting], vector_layer: true },
        );
        artwork.opacity = 0.9;
        doc.layers.push(artwork);

        let dir = std::env::temp_dir().join(format!("photon_painter_svg_test_{}", std::process::id()));
        let svg_path = dir.join("scene.svg");
        let saved = write_svg_file(&doc, &svg_path)?;
        assert!(saved.bytes_written > 0);

        let reopened = open_svg_file(&svg_path, 5)?;
        assert_eq!(reopened.document.size, size);
        assert_eq!(reopened.document.layers.len(), 2);
        assert!(matches!(reopened.document.layers[0].kind, LayerKind::Raster(_)));
        let LayerKind::Group { children, vector_layer, .. } = &reopened.document.layers[1].kind else {
            return Err(EngineError::Failed("expected Vector Layer group".to_string()));
        };
        assert!(*vector_layer, "SVG round-trip must preserve data-vector-layer=\"true\"");
        assert_eq!(children.len(), 2);
        let LayerKind::Vector(rv) = &children[0].kind else {
            return Err(EngineError::Failed("expected Vector layer".to_string()));
        };
        assert_eq!(rv.path.subpaths.len(), 2);
        assert_eq!(rv.path.subpaths[1].op, PathOp::Subtract);
        assert_eq!(children[0].blend, BlendMode::Multiply);
        let LayerKind::Text(rt) = &children[1].kind else {
            return Err(EngineError::Failed("expected Text layer".to_string()));
        };
        assert_eq!(rt.body, "Hi");
        assert!(!flatten_document(&reopened.document).is_empty());

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn svg_round_trips_vector_gradient_defs() -> Result<()> {
        let size = PixelSize { width: 80, height: 60 };
        let mut doc = PainterDocument::new(1, "SVG Grad", size, 72, Rgba8::rgb(255, 255, 255));
        let sub = build_shape_subpath(ShapeBuildSpec {
            kind: ShapeKind::Rectangle,
            x0: 8.0,
            y0: 8.0,
            x1: 72.0,
            y1: 52.0,
            corner_radius: 0.0,
            corner_radii: None,
            sides: 4,
            star_ratio: 0.45,
            op: PathOp::Combine,
        });
        let mut vec_layer = VectorLayerData::new(
            VectorPath { subpaths: vec![sub], fill_rule: FillRule::NonZero, inverted: false },
            None,
            Some(ShapeStroke { enabled: true, width: 4.0, color: Rgba8::rgb(0, 0, 0), ..ShapeStroke::default() }),
            PixelRect::from_size(size),
        );
        vec_layer.fill_gradient =
            Some(Box::new(VectorGradient::linear(Rgba8::rgb(255, 40, 20), Rgba8::rgb(20, 80, 255))));
        vec_layer.stroke_gradient =
            Some(Box::new(VectorGradient::radial(Rgba8::rgb(255, 220, 0), Rgba8::rgb(40, 180, 60))));
        vec_layer.rebuild_cache(PixelRect::from_size(size));
        doc.layers.push(LayerNode::new(2, "Gradient Card", LayerKind::Vector(vec_layer)));

        let dir = std::env::temp_dir().join(format!("photon_painter_svg_grad_test_{}", std::process::id()));
        let svg_path = dir.join("grad.svg");
        write_svg_file(&doc, &svg_path)?;
        let raw_svg =
            std::fs::read_to_string(&svg_path).map_err(|e| EngineError::Failed(format!("read svg failed: {e}")))?;
        assert!(raw_svg.contains("<defs>"));
        assert!(raw_svg.contains("<linearGradient"));
        assert!(raw_svg.contains("<radialGradient"));
        assert!(raw_svg.contains("fill=\"url(#grad-fill-layer-2)\""));
        assert!(raw_svg.contains("stroke=\"url(#grad-stroke-layer-2)\""));

        let reopened = open_svg_file(&svg_path, 9)?;
        let LayerKind::Vector(rv) = &reopened.document.layers[1].kind else {
            return Err(EngineError::Failed("expected Vector layer".to_string()));
        };
        let fg = rv.fill_gradient.as_ref().ok_or_else(|| EngineError::Failed("missing fill_gradient".into()))?;
        let sg = rv.stroke_gradient.as_ref().ok_or_else(|| EngineError::Failed("missing stroke_gradient".into()))?;
        assert_eq!(fg.kind, GradientKind::Linear);
        assert_eq!(fg.stops.len(), 2);
        assert_eq!(sg.kind, GradientKind::Radial);
        assert_eq!(sg.stops.len(), 2);

        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}

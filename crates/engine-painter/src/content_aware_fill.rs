//! `Edit > Content-Aware Fill…` command & dialog (`L2`, zero GUI).
//!
//! Reuses `retouch::content_aware_heal_rgba8` (PatchMatch/quilting + Poisson seamless cloning)
//! on the active selection's feathered/antialiased coverage mask.

use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::{DialogChoice, DialogFieldKind, DialogFieldSpec, Rgba8};
use serde_json::{Value, json};

use crate::compose::flatten_slice_region;
use crate::doc::{LayerKind, LayerNode, PainterDocumentSlot};
use crate::geom::PixelRect;
use crate::layer_ops::insert_layer_above_active;
use crate::paint::BrushBlendMode;
use crate::paint_handlers::dirty_json;
use crate::retouch::{HealMode, compute_heal_sampling_window, content_aware_heal_rgba8};
use crate::selection::SelectionMask;
use crate::selection_stroke_fill::composite::{Composite, Target};
use crate::surface::TiledSurface;
use crate::tools::PainterState;

const MAX_CAF_PIXELS: u64 = 4_000_000;

pub(crate) fn can_content_aware_fill(session: &Session) -> std::result::Result<(), String> {
    crate::selection_stroke_fill::has_selection(session)?;
    let slot = session.slot::<PainterDocumentSlot>().map_err(|e| e.to_string())?;
    let doc = slot.active_doc().ok_or_else(|| "no active document".to_string())?;
    if doc.is_editing_mask() {
        return Err("select a raster layer (not a layer mask)".to_string());
    }
    crate::selection_stroke_fill::can_fill(session)
}

fn choice(value: &str, label: &str) -> DialogChoice {
    DialogChoice { value: value.to_string(), label: label.to_string() }
}

fn field(key: &str, label_key: &str, kind: DialogFieldKind) -> DialogFieldSpec {
    DialogFieldSpec {
        key: key.to_string(),
        label: String::new(),
        label_key: Some(label_key.to_string()),
        kind,
        disabled: false,
    }
}

pub(crate) fn handle_content_aware_fill_dialog(session: &mut Session, _args: &Value) -> Result<Value> {
    let specs = vec![
        field(
            "mode",
            "painter.retouch.heal_mode",
            DialogFieldKind::LocalizedSelect {
                options: vec![
                    choice("content_aware", "painter.retouch.heal.content_aware"),
                    choice("proximity_match", "painter.retouch.heal.proximity_match"),
                    choice("create_texture", "painter.retouch.heal.create_texture"),
                ],
            },
        ),
        field("sample_all_layers", "painter.retouch.sample_all", DialogFieldKind::Toggle),
        field(
            "output",
            "painter.caf.output",
            DialogFieldKind::LocalizedSelect {
                options: vec![
                    choice("current_layer", "painter.caf.output.current"),
                    choice("new_layer", "painter.caf.output.new"),
                ],
            },
        ),
        field("opacity", "painter.options.opacity", DialogFieldKind::Number { min: 1.0, max: 100.0, step: 1.0 }),
        field("preserve_transparency", "painter.edit.preserve_transparency", DialogFieldKind::Toggle),
    ];
    let fields = json!({
        "mode": "content_aware",
        "sample_all_layers": false,
        "output": "current_layer",
        "opacity": 100.0,
        "preserve_transparency": false,
    });
    session.execute(CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": "painter.edit.contentAwareFill",
            "title_key": "painter.caf.dialog_title",
            "confirm_command": "painter.edit.contentAwareFill",
            "fields": fields,
            "field_specs": specs,
        }),
    ))?;
    Ok(json!({ "opened": "painter.edit.contentAwareFill" }))
}

pub(crate) fn handle_content_aware_fill(session: &mut Session, args: &Value) -> Result<Value> {
    let mode = match args.get("mode").and_then(Value::as_str) {
        Some(raw) => HealMode::from_id(raw).ok_or_else(|| EngineError::InvalidParams {
            command: "painter.edit.contentAwareFill".to_string(),
            message: format!("unknown content-aware fill mode `{raw}`"),
        })?,
        None => HealMode::ContentAware,
    };
    let sample_all = args.get("sample_all_layers").and_then(Value::as_bool).unwrap_or(false);
    let new_layer = match args.get("output").and_then(Value::as_str) {
        None | Some("current_layer") => false,
        Some("new_layer") => true,
        Some(raw) => {
            return Err(EngineError::InvalidParams {
                command: "painter.edit.contentAwareFill".to_string(),
                message: format!("unknown content-aware fill output `{raw}`"),
            });
        }
    };
    let opacity = (args.get("opacity").and_then(Value::as_f64).unwrap_or(100.0) as f32).clamp(1.0, 100.0) / 100.0;
    let preserve_alpha = args.get("preserve_transparency").and_then(Value::as_bool).unwrap_or(false);

    let (doc_id, target_layer_id, region, hole_bounds, src_rgba, cov) = {
        let slot = session.slot::<PainterDocumentSlot>()?;
        let doc = slot.active_doc().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        if doc.is_editing_mask() {
            return Err(EngineError::Failed("content-aware fill requires a raster layer".to_string()));
        }
        let sel = doc.selection.as_ref().ok_or_else(|| EngineError::Failed("no active selection".to_string()))?;
        let hole_bounds = sel.bounds().unwrap_or(PixelRect::EMPTY).intersect(&PixelRect::from_size(doc.size));
        if hole_bounds.is_empty() {
            return Ok(json!({ "dirty": dirty_json(PixelRect::EMPTY), "filled": false }));
        }
        let region = compute_heal_sampling_window(hole_bounds, doc.size);
        let pixels = u64::from(region.width()).saturating_mul(u64::from(region.height()));
        if pixels > MAX_CAF_PIXELS {
            return Err(EngineError::Failed("selection region is too large for content-aware fill".to_string()));
        }
        let layer_id = doc.active_layer_id.ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        let layer = doc.layer(layer_id).ok_or_else(|| EngineError::Failed("no active layer".to_string()))?;
        if layer.locked || !layer.visible {
            return Err(EngineError::Failed("active layer is locked or hidden".to_string()));
        }
        let src_rgba = if sample_all {
            flatten_slice_region(doc.size, &doc.layers, region)
        } else if let LayerKind::Raster(surf) = &layer.kind {
            surf.copy_rect_rgba8(region, None)
        } else {
            return Err(EngineError::Failed("active layer is not raster".to_string()));
        };
        let cov = build_selection_coverage(sel, region, hole_bounds);
        (doc.id, layer_id, region, hole_bounds, src_rgba, cov)
    };

    let (w, h) = (region.width() as usize, region.height() as usize);
    let block_hint = (hole_bounds.width().max(hole_bounds.height()) as f32 * 0.4).clamp(18.0, 60.0);
    let healed = content_aware_heal_rgba8(w, h, &src_rgba, &cov, mode, block_hint);

    let (out_layer_id, revision, dirty) = {
        let slot = session.slot_mut::<PainterDocumentSlot>()?;
        let doc = slot.active_doc_mut().ok_or_else(|| EngineError::Failed("no active document".to_string()))?;
        let channels = doc.channel_write_mask();
        let (out_id, lock_alpha) = if new_layer {
            let id = doc.alloc_layer_id();
            let node = LayerNode::new(id, format!("Content-Aware Fill {id}"), LayerKind::Raster(TiledSurface::empty()));
            insert_layer_above_active(doc, node);
            (id, false)
        } else {
            let la = doc.layer(target_layer_id).is_some_and(|l| l.lock_alpha) || preserve_alpha;
            (target_layer_id, la)
        };
        let surf = doc.raster_surface_mut(out_id).map_err(EngineError::Failed)?;
        let mut target = Target::Raster(surf);
        let mut dirty = PixelRect::EMPTY;
        for wy in hole_bounds.y0..hole_bounds.y1 {
            let ly = (wy - region.y0) as usize;
            for wx in hole_bounds.x0..hole_bounds.x1 {
                let lx = (wx - region.x0) as usize;
                let c = cov[ly * w + lx];
                if c <= 1e-4 {
                    continue;
                }
                let off = (ly * w + lx) * 4;
                let ink = Composite {
                    color: Rgba8::rgba(healed[off], healed[off + 1], healed[off + 2], healed[off + 3]),
                    opacity,
                    blend: BrushBlendMode::Normal,
                    lock_alpha,
                    channels,
                };
                if target.apply([wx, wy], ink, c) {
                    dirty = dirty.union(&PixelRect::new(wx, wy, wx + 1, wy + 1));
                }
            }
        }
        if !dirty.is_empty() || new_layer {
            doc.touch();
        }
        (out_id, doc.revision, dirty)
    };
    session.slot_mut::<PainterState>()?.record_dirty(doc_id, revision, (!dirty.is_empty()).then_some(dirty));
    Ok(json!({ "dirty": dirty_json(dirty), "layer_id": out_layer_id, "mode": mode.id(), "filled": !dirty.is_empty() }))
}

fn build_selection_coverage(sel: &SelectionMask, region: PixelRect, hole_bounds: PixelRect) -> Vec<f32> {
    let (w, h) = (region.width() as usize, region.height() as usize);
    let mut cov = vec![0.0f32; w * h];
    for wy in hole_bounds.y0..hole_bounds.y1 {
        let ly = (wy - region.y0) as usize;
        for wx in hole_bounds.x0..hole_bounds.x1 {
            let lx = (wx - region.x0) as usize;
            cov[ly * w + lx] = sel.coverage_at(wx, wy).clamp(0.0, 1.0);
        }
    }
    cov
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::register;
    use photon_painter_engine_core::Install;

    fn session() -> Result<Session> {
        let mut install = Install::new();
        photon_painter_engine_ui::register(&mut install);
        register(&mut install);
        let mut s = Session::from_install(install);
        s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })))?;
        s.execute(CommandInvocation::new(
            "painter.edit.fill",
            json!({ "contents": "color", "color": [40, 180, 60, 255] }),
        ))?;
        // Paint a red blemish in the center.
        s.execute(CommandInvocation::new("painter.select.rect", json!({ "x": 28, "y": 28, "width": 8, "height": 8 })))?;
        s.execute(CommandInvocation::new(
            "painter.edit.fill",
            json!({ "contents": "color", "color": [240, 20, 20, 255] }),
        ))?;
        Ok(s)
    }

    fn px(s: &Session, layer_id: u64, x: i32, y: i32) -> Result<[u8; 4]> {
        let doc = s.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        let layer = doc.layer(layer_id).ok_or_else(|| EngineError::Failed("no layer".into()))?;
        match &layer.kind {
            LayerKind::Raster(surf) => Ok(surf.read_pixel(x, y)),
            _ => Err(EngineError::Failed("not raster".into())),
        }
    }

    #[test]
    fn content_aware_fill_replaces_blemish_and_supports_new_layer() -> Result<()> {
        let mut s = session()?;
        let base_id = s
            .slot::<PainterDocumentSlot>()?
            .active_doc()
            .and_then(|d| d.active_layer_id)
            .ok_or_else(|| EngineError::Failed("no layer".into()))?;

        // New layer mode keeps base layer intact and fills the patch on the new layer.
        let out = s.execute(CommandInvocation::new(
            "painter.edit.contentAwareFill",
            json!({ "output": "new_layer", "sample_all_layers": false }),
        ))?;
        let new_id = out.data["layer_id"].as_u64().ok_or_else(|| EngineError::Failed("missing layer_id".into()))?;
        assert_ne!(new_id, base_id);
        assert_eq!(px(&s, base_id, 32, 32)?[0], 240, "base layer stays untouched");
        let filled = px(&s, new_id, 32, 32)?;
        assert!(filled[1] > 150 && filled[0] < 80, "expected green heal, got {filled:?}");
        assert_eq!(px(&s, new_id, 4, 4)?[3], 0, "outside selection remains transparent");

        // Current layer mode heals in place.
        s.execute(CommandInvocation::new("painter.layer.select", json!({ "id": base_id })))?;
        s.execute(CommandInvocation::new("painter.edit.contentAwareFill", json!({})))?;
        let healed = px(&s, base_id, 32, 32)?;
        assert!(healed[1] > 150 && healed[0] < 80, "expected green heal in place, got {healed:?}");
        Ok(())
    }

    #[test]
    fn content_aware_fill_dialog_opens_with_confirm_command() -> Result<()> {
        let mut s = session()?;
        let res = s.execute(CommandInvocation::new("painter.dialog.edit.contentAwareFill", json!({})))?;
        assert_eq!(res.data["opened"], "painter.edit.contentAwareFill");
        Ok(())
    }

    #[test]
    fn content_aware_fill_rejects_invalid_mode_and_output() -> Result<()> {
        let mut s = session()?;
        assert!(
            s.execute(CommandInvocation::new("painter.edit.contentAwareFill", json!({ "mode": "bogus" }))).is_err()
        );
        assert!(
            s.execute(CommandInvocation::new("painter.edit.contentAwareFill", json!({ "output": "bogus" }))).is_err()
        );
        Ok(())
    }
}

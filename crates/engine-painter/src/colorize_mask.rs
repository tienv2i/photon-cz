//! Lazy-brush / stroke-guided `Colorize Mask` auto-flatting for lineart (`L2`, zero GUI).
//!
//! Uses multi-label geodesic shortest-path propagation over lineart darkness (with optional
//! morphological gap-closing and async background worker execution so `Mutex<Session>` is
//! never held during heavy `O(W * H)` solves).

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::{Arc, Mutex};

use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::compose::flatten_slice;
use crate::doc::{LayerKind, LayerNode, PainterDocumentSlot};
use crate::surface::TiledSurface;

const MAX_COLORS: usize = 256;
const BARRIER_COST: u64 = 1_000_000;

#[derive(Clone, Debug)]
struct ColorizeJobOutput {
    job_id: u64,
    doc_id: u64,
    lineart_id: u64,
    output_name: String,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    colors: usize,
}

#[derive(Clone, Debug, Default)]
enum WorkerState {
    #[default]
    Idle,
    Running {
        job_id: u64,
    },
    Ready(ColorizeJobOutput),
    Error {
        job_id: u64,
        message: String,
    },
}

/// Session-local background worker slot for `Colorize Mask` (excluded from undo history).
#[derive(Default)]
pub struct ColorizeWorker {
    next_job_id: u64,
    pub last_pair: Option<(u64, u64)>,
    state: Arc<Mutex<WorkerState>>,
}

fn no_doc() -> EngineError {
    EngineError::Failed("no active document".into())
}

fn bad(command: &str, msg: &str) -> EngineError {
    EngineError::InvalidParams { command: command.into(), message: msg.into() }
}

fn lineart_darkness(rgba: &[u8]) -> Vec<u8> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .map(|&[r, g, b, a]| {
            let lum = (u32::from(r) * 77 + u32::from(g) * 150 + u32::from(b) * 29) >> 8;
            let dark = 255u32.saturating_sub(lum);
            ((dark * u32::from(a)) / 255) as u8
        })
        .collect()
}

fn dilate_max(src: &[u8], w: usize, h: usize, radius: usize) -> Vec<u8> {
    if radius == 0 || w == 0 || h == 0 {
        return src.to_vec();
    }
    let mut tmp = vec![0u8; w * h];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let mut m = 0u8;
            let x0 = x.saturating_sub(radius);
            let x1 = (x + radius).min(w - 1);
            for xx in x0..=x1 {
                m = m.max(src[row + xx]);
            }
            tmp[row + x] = m;
        }
    }
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        let y0 = y.saturating_sub(radius);
        let y1 = (y + radius).min(h - 1);
        for x in 0..w {
            let mut m = 0u8;
            for yy in y0..=y1 {
                m = m.max(tmp[yy * w + x]);
            }
            out[y * w + x] = m;
        }
    }
    out
}

/// Runs multi-label geodesic auto-flatting from `strokes_rgba` bounded by `lineart_rgba`.
/// Returns `(flat_rgba, unique_color_count)`.
pub fn solve_colorize(
    w: u32,
    h: u32,
    lineart_rgba: &[u8],
    strokes_rgba: &[u8],
    threshold: u8,
    gap_close: u8,
    transparent_rgb: Option<[u8; 3]>,
) -> (Vec<u8>, usize) {
    let (wu, hu) = (w as usize, h as usize);
    let n = wu.saturating_mul(hu);
    if n == 0 {
        return (Vec::new(), 0);
    }
    let mut dark = lineart_darkness(lineart_rgba);
    if gap_close > 0 {
        dark = dilate_max(&dark, wu, hu, gap_close as usize);
    }
    let mut palette: Vec<[u8; 4]> = Vec::new();
    let mut dist = vec![u64::MAX; n];
    let mut labels = vec![u16::MAX; n];
    let mut heap: BinaryHeap<Reverse<(u64, u32, u16)>> = BinaryHeap::new();

    for (idx, &px) in strokes_rgba.as_chunks::<4>().0.iter().enumerate() {
        if px[3] < 128 {
            continue;
        }
        let color =
            if transparent_rgb == Some([px[0], px[1], px[2]]) { [0, 0, 0, 0] } else { [px[0], px[1], px[2], 255] };
        let label = if let Some(pos) = palette.iter().position(|&c| c == color) {
            pos as u16
        } else if palette.len() < MAX_COLORS {
            let pos = palette.len() as u16;
            palette.push(color);
            pos
        } else {
            continue;
        };
        dist[idx] = 0;
        labels[idx] = label;
        heap.push(Reverse((0, idx as u32, label)));
    }

    if palette.is_empty() {
        return (vec![0u8; n * 4], 0);
    }

    while let Some(Reverse((d, idx_u32, label))) = heap.pop() {
        let idx = idx_u32 as usize;
        if d != dist[idx] {
            continue;
        }
        let x = idx % wu;
        let y = idx / wu;
        let neighbors = [
            (x > 0).then(|| idx - 1),
            (x + 1 < wu).then(|| idx + 1),
            (y > 0).then(|| idx - wu),
            (y + 1 < hu).then(|| idx + wu),
        ];
        for nb in neighbors.into_iter().flatten() {
            let dk = dark[nb];
            let step = if dk >= threshold { BARRIER_COST + u64::from(dk) } else { 1 + u64::from(dk) * 4 };
            let nd = d.saturating_add(step);
            if nd < dist[nb] {
                dist[nb] = nd;
                labels[nb] = label;
                heap.push(Reverse((nd, nb as u32, label)));
            }
        }
    }

    let mut out = vec![0u8; n * 4];
    for (idx, &lbl) in labels.iter().enumerate() {
        if let Some(&c) = palette.get(lbl as usize) {
            out[idx * 4..idx * 4 + 4].copy_from_slice(&c);
        }
    }
    (out, palette.len())
}

fn insert_flat_layer(session: &mut Session, out: ColorizeJobOutput) -> Result<Value> {
    let doc = session.slot_mut::<PainterDocumentSlot>()?.active_doc_mut().ok_or_else(no_doc)?;
    if doc.id != out.doc_id {
        return Err(EngineError::Failed("active document changed since colorize job started".into()));
    }
    let id = doc.alloc_layer_id();
    let surface = TiledSurface::from_rgba8(out.width, out.height, &out.rgba);
    let node = LayerNode::new(id, out.output_name.clone(), LayerKind::Raster(surface));
    if let Some(pos) = doc.layers.iter().position(|l| l.id == out.lineart_id) {
        doc.layers.insert(pos, node);
    } else {
        doc.layers.push(node);
    }
    doc.active_layer_id = Some(id);
    doc.touch();
    Ok(json!({ "id": id, "name": out.output_name, "colors": out.colors, "status": "done" }))
}

/// Command `painter.colorizeMask.create`: creates a new empty raster layer for color key-strokes
/// and links it to the active lineart layer.
pub fn handle_colorize_create(session: &mut Session, args: &Value) -> Result<Value> {
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Colorize Strokes")
        .to_string();
    let (lineart_id, strokes_id) = {
        let doc = session.slot_mut::<PainterDocumentSlot>()?.active_doc_mut().ok_or_else(no_doc)?;
        let lineart_id = doc.active_layer_id.ok_or_else(|| bad("painter.colorizeMask.create", "no active layer"))?;
        let strokes_id = doc.alloc_layer_id();
        doc.layers.push(LayerNode::new(strokes_id, name.clone(), LayerKind::Raster(TiledSurface::empty())));
        doc.active_layer_id = Some(strokes_id);
        doc.touch();
        (lineart_id, strokes_id)
    };
    session.slot_mut::<ColorizeWorker>()?.last_pair = Some((lineart_id, strokes_id));
    Ok(json!({ "lineart_id": lineart_id, "strokes_id": strokes_id, "name": name }))
}

/// Command `painter.colorizeMask.solve`: computes flat colors from key-strokes bounded by lineart.
pub fn handle_colorize_solve(session: &mut Session, args: &Value) -> Result<Value> {
    let cmd = "painter.colorizeMask.solve";
    let threshold = match args.get("threshold") {
        None => 128u8,
        Some(v) => {
            u8::try_from(v.as_u64().filter(|&n| (1..=255).contains(&n)).ok_or_else(|| bad(cmd, "invalid `threshold`"))?)
                .map_err(|_| bad(cmd, "invalid `threshold`"))?
        }
    };
    let gap_close = match args.get("gap_close") {
        None => 0u8,
        Some(v) => u8::try_from(v.as_u64().filter(|&n| n <= 8).ok_or_else(|| bad(cmd, "invalid `gap_close`"))?)
            .map_err(|_| bad(cmd, "invalid `gap_close`"))?,
    };
    let run_async = match args.get("async") {
        None => false,
        Some(v) => v.as_bool().ok_or_else(|| bad(cmd, "invalid `async`"))?,
    };
    let transparent_rgb = match args.get("transparent_color") {
        None => None,
        Some(v) => {
            let arr = v.as_array().filter(|a| a.len() == 3).ok_or_else(|| bad(cmd, "invalid `transparent_color`"))?;
            let r = u8::try_from(arr[0].as_u64().ok_or_else(|| bad(cmd, "invalid `transparent_color`"))?)
                .map_err(|_| bad(cmd, "invalid `transparent_color`"))?;
            let g = u8::try_from(arr[1].as_u64().ok_or_else(|| bad(cmd, "invalid `transparent_color`"))?)
                .map_err(|_| bad(cmd, "invalid `transparent_color`"))?;
            let b = u8::try_from(arr[2].as_u64().ok_or_else(|| bad(cmd, "invalid `transparent_color`"))?)
                .map_err(|_| bad(cmd, "invalid `transparent_color`"))?;
            Some([r, g, b])
        }
    };
    let output_name = args
        .get("output_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Colorize Flat")
        .to_string();

    let last_pair = session.slot::<ColorizeWorker>()?.last_pair;
    let (doc_id, lineart_id, strokes_id, size, lineart_rgba, strokes_rgba) = {
        let doc = session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(no_doc)?;
        let lineart_id = match args.get("lineart_id") {
            Some(v) => v.as_u64().ok_or_else(|| bad(cmd, "invalid `lineart_id`"))?,
            None => {
                last_pair.map(|(l, _)| l).or(doc.active_layer_id).ok_or_else(|| bad(cmd, "missing `lineart_id`"))?
            }
        };
        let strokes_id = match args.get("strokes_id") {
            Some(v) => v.as_u64().ok_or_else(|| bad(cmd, "invalid `strokes_id`"))?,
            None => last_pair.map(|(_, s)| s).ok_or_else(|| bad(cmd, "missing `strokes_id`"))?,
        };
        let lineart = doc.layer(lineart_id).ok_or_else(|| bad(cmd, "lineart layer not found"))?;
        let strokes = doc.layer(strokes_id).ok_or_else(|| bad(cmd, "strokes layer not found"))?;
        let mut l_clone = lineart.clone();
        l_clone.visible = true;
        let mut s_clone = strokes.clone();
        s_clone.visible = true;
        let l_rgba = flatten_slice(doc.size, &[l_clone]);
        let s_rgba = flatten_slice(doc.size, &[s_clone]);
        (doc.id, lineart_id, strokes_id, doc.size, l_rgba, s_rgba)
    };

    let worker = session.slot_mut::<ColorizeWorker>()?;
    worker.last_pair = Some((lineart_id, strokes_id));
    worker.next_job_id = worker.next_job_id.saturating_add(1);
    let job_id = worker.next_job_id;

    if run_async {
        let shared = Arc::clone(&worker.state);
        if let Ok(mut guard) = shared.lock() {
            *guard = WorkerState::Running { job_id };
        }
        std::thread::spawn(move || {
            let (rgba, colors) = solve_colorize(
                size.width,
                size.height,
                &lineart_rgba,
                &strokes_rgba,
                threshold,
                gap_close,
                transparent_rgb,
            );
            if let Ok(mut guard) = shared.lock() {
                *guard = if colors == 0 {
                    WorkerState::Error { job_id, message: "no stroke seeds found".into() }
                } else {
                    WorkerState::Ready(ColorizeJobOutput {
                        job_id,
                        doc_id,
                        lineart_id,
                        output_name,
                        width: size.width,
                        height: size.height,
                        rgba,
                        colors,
                    })
                };
            }
        });
        return Ok(json!({ "job_id": job_id, "status": "running" }));
    }

    let (rgba, colors) =
        solve_colorize(size.width, size.height, &lineart_rgba, &strokes_rgba, threshold, gap_close, transparent_rgb);
    if colors == 0 {
        return Err(bad(cmd, "no stroke seeds found on `strokes_id` layer"));
    }
    insert_flat_layer(
        session,
        ColorizeJobOutput {
            job_id,
            doc_id,
            lineart_id,
            output_name,
            width: size.width,
            height: size.height,
            rgba,
            colors,
        },
    )
}

/// Command `painter.colorizeMask.status`: inspects the async `ColorizeWorker` state.
pub fn handle_colorize_status(session: &mut Session, _args: &Value) -> Result<Value> {
    let worker = session.slot::<ColorizeWorker>()?;
    let guard = worker.state.lock().map_err(|_| EngineError::Failed("colorize worker poisoned".into()))?;
    let val = match &*guard {
        WorkerState::Idle => json!({ "status": "idle" }),
        WorkerState::Running { job_id } => json!({ "status": "running", "job_id": job_id }),
        WorkerState::Ready(out) => json!({ "status": "ready", "job_id": out.job_id, "colors": out.colors }),
        WorkerState::Error { job_id, message } => json!({ "status": "error", "job_id": job_id, "message": message }),
    };
    Ok(val)
}

/// Command `painter.colorizeMask.apply`: inserts the finished async colorize result below the lineart layer.
pub fn handle_colorize_apply(session: &mut Session, _args: &Value) -> Result<Value> {
    let ready = {
        let worker = session.slot::<ColorizeWorker>()?;
        let mut guard = worker.state.lock().map_err(|_| EngineError::Failed("colorize worker poisoned".into()))?;
        match std::mem::replace(&mut *guard, WorkerState::Idle) {
            WorkerState::Ready(out) => out,
            other => {
                *guard = other;
                return Err(EngineError::Failed("no ready colorize mask result to apply".into()));
            }
        }
    };
    insert_flat_layer(session, ready)
}

#[cfg(test)]
mod tests {
    use photon_painter_engine_core::{CommandInvocation, Session, registry::Install};
    use serde_json::json;

    use crate::doc::{LayerKind, PainterDocumentSlot};
    use crate::surface::TiledSurface;

    fn setup() -> Session {
        let mut install = Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        let mut s = Session::from_install(install);
        let _ = s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 8, "height": 4 })));
        s
    }

    #[test]
    fn colorize_mask_separates_regions_across_dark_lineart() -> Result<(), Box<dyn std::error::Error>> {
        let mut s = setup();
        // Create lineart layer with a vertical black wall at x = 4
        s.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Lineart" })))?;
        let line_id = s.slot::<PainterDocumentSlot>()?.active_doc().and_then(|d| d.active_layer_id).ok_or("line")?;
        {
            let doc = s.slot_mut::<PainterDocumentSlot>()?.active_doc_mut().ok_or("doc")?;
            if let LayerKind::Raster(surf) = &mut doc.layer_mut(line_id).ok_or("l")?.kind {
                *surf = TiledSurface::empty();
                for y in 0..4 {
                    surf.write_pixel(4, y, [0, 0, 0, 255]);
                }
            }
        }
        // Create strokes layer with red on left (1,2) and blue on right (6,2)
        let created = s.execute(CommandInvocation::new("painter.colorizeMask.create", json!({})))?;
        let strokes_id = created.data["strokes_id"].as_u64().ok_or("strokes")?;
        {
            let doc = s.slot_mut::<PainterDocumentSlot>()?.active_doc_mut().ok_or("doc")?;
            if let LayerKind::Raster(surf) = &mut doc.layer_mut(strokes_id).ok_or("s")?.kind {
                surf.write_pixel(1, 2, [255, 0, 0, 255]);
                surf.write_pixel(6, 2, [0, 0, 255, 255]);
            }
        }
        let solved = s.execute(CommandInvocation::new("painter.colorizeMask.solve", json!({})))?;
        assert_eq!(solved.data["colors"], 2);
        let flat_id = solved.data["id"].as_u64().ok_or("flat")?;
        let doc = s.slot::<PainterDocumentSlot>()?.active_doc().ok_or("doc")?;
        let LayerKind::Raster(flat) = &doc.layer(flat_id).ok_or("f")?.kind else { return Err("not raster".into()) };
        assert_eq!(flat.read_pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(flat.read_pixel(3, 3), [255, 0, 0, 255]);
        assert_eq!(flat.read_pixel(5, 0), [0, 0, 255, 255]);
        assert_eq!(flat.read_pixel(7, 3), [0, 0, 255, 255]);
        Ok(())
    }
}

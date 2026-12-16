//! ONNX inference pipelines for `rembg` background removal and `MI-GAN`/`LaMa` watermark inpainting (`L1`).

use ort::value::Tensor;

use crate::registry::{AiModelCategory, find_model};
use crate::warmup::AiRuntimeManager;

/// Bilinearly resizes an RGBA8 buffer to `(dst_w, dst_h)` and converts to NCHW `f32` normalized by `(mean, std)`.
pub fn preprocess_rgba_to_nchw(
    rgba: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
    mean: [f32; 3],
    std: [f32; 3],
) -> Vec<f32> {
    let plane = (dst_w as usize) * (dst_h as usize);
    let mut out = vec![0.0f32; plane * 3];
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return out;
    }
    let sx_scale = (src_w as f32) / (dst_w as f32);
    let sy_scale = (src_h as f32) / (dst_h as f32);

    for dy in 0..dst_h as usize {
        let fy = ((dy as f32 + 0.5) * sy_scale - 0.5).clamp(0.0, (src_h - 1) as f32);
        let y0 = fy.floor() as u32;
        let y1 = (y0 + 1).min(src_h - 1);
        let ty = fy - (y0 as f32);

        for dx in 0..dst_w as usize {
            let fx = ((dx as f32 + 0.5) * sx_scale - 0.5).clamp(0.0, (src_w - 1) as f32);
            let x0 = fx.floor() as u32;
            let x1 = (x0 + 1).min(src_w - 1);
            let tx = fx - (x0 as f32);

            let i00 = ((y0 * src_w + x0) as usize) * 4;
            let i10 = ((y0 * src_w + x1) as usize) * 4;
            let i01 = ((y1 * src_w + x0) as usize) * 4;
            let i11 = ((y1 * src_w + x1) as usize) * 4;
            let dst_idx = dy * (dst_w as usize) + dx;

            for c in 0..3 {
                let top = f32::from(rgba[i00 + c]) * (1.0 - tx) + f32::from(rgba[i10 + c]) * tx;
                let bot = f32::from(rgba[i01 + c]) * (1.0 - tx) + f32::from(rgba[i11 + c]) * tx;
                let v = (top * (1.0 - ty) + bot * ty) / 255.0;
                out[c * plane + dst_idx] = (v - mean[c]) / std[c];
            }
        }
    }
    out
}

/// Bilinearly resizes a 1-channel `f32` mask `(src_w × src_h)` to `(dst_w × dst_h)` `u8` (`0..=255`).
pub fn postprocess_matte_to_u8(matte: &[f32], src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> Vec<u8> {
    let dst_len = (dst_w as usize).saturating_mul(dst_h as usize);
    if matte.is_empty() || src_w == 0 || src_h == 0 || dst_len == 0 {
        return vec![0u8; dst_len];
    }
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    for &v in matte {
        if v.is_finite() {
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    let span = (hi - lo).max(1e-6);
    let sx_scale = (src_w as f32) / (dst_w as f32);
    let sy_scale = (src_h as f32) / (dst_h as f32);
    let mut out = vec![0u8; dst_len];

    for dy in 0..dst_h as usize {
        let fy = ((dy as f32 + 0.5) * sy_scale - 0.5).clamp(0.0, (src_h - 1) as f32);
        let y0 = fy.floor() as u32;
        let y1 = (y0 + 1).min(src_h - 1);
        let ty = fy - (y0 as f32);
        for dx in 0..dst_w as usize {
            let fx = ((dx as f32 + 0.5) * sx_scale - 0.5).clamp(0.0, (src_w - 1) as f32);
            let x0 = fx.floor() as u32;
            let x1 = (x0 + 1).min(src_w - 1);
            let tx = fx - (x0 as f32);

            let s = |x: u32, y: u32| -> f32 {
                let raw = matte.get((y * src_w + x) as usize).copied().unwrap_or(lo);
                ((raw - lo) / span).clamp(0.0, 1.0)
            };
            let top = s(x0, y0) * (1.0 - tx) + s(x1, y0) * tx;
            let bot = s(x0, y1) * (1.0 - tx) + s(x1, y1) * tx;
            let v = top * (1.0 - ty) + bot * ty;
            out[dy * (dst_w as usize) + dx] = (v * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// Runs a `rembg` ONNX model (`u2netp`, `silueta`, `u2net`, `isnet-*`, `birefnet-*`) on `rgba`
/// and returns a full-resolution `width × height` alpha matte (`0..=255`).
pub fn run_rembg_rgba8(
    runtime: &AiRuntimeManager,
    model_id: &str,
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Result<Vec<u8>, String> {
    let spec = find_model(model_id).ok_or_else(|| format!("unknown rembg model `{model_id}`"))?;
    if spec.category != AiModelCategory::Rembg {
        return Err(format!("model `{model_id}` is not a rembg model"));
    }
    let session_arc = runtime.get_or_load_session(model_id)?;
    let (in_w, in_h) = spec.input_size;
    let (mean, std) = if model_id.starts_with("isnet") {
        ([0.5, 0.5, 0.5], [1.0, 1.0, 1.0])
    } else {
        ([0.485, 0.456, 0.406], [0.229, 0.224, 0.225])
    };
    let nchw = preprocess_rgba_to_nchw(rgba, width, height, in_w, in_h, mean, std);
    let tensor = Tensor::from_array(([1usize, 3, in_h as usize, in_w as usize], nchw))
        .map_err(|e| format!("rembg input tensor failed: {e}"))?;

    let mut session = session_arc.lock().map_err(|_| "rembg session lock poisoned".to_string())?;
    let input_name = session.inputs().first().map(|i| i.name().to_string()).unwrap_or_else(|| "input".to_string());
    let outputs =
        session.run(ort::inputs![input_name => tensor]).map_err(|e| format!("rembg inference failed: {e}"))?;
    let (_, first_out) = outputs.iter().next().ok_or_else(|| "rembg model produced no outputs".to_string())?;
    let (shape, data) =
        first_out.try_extract_tensor::<f32>().map_err(|e| format!("rembg output extract failed: {e}"))?;

    let (out_h, out_w) = if shape.len() >= 2 {
        (shape[shape.len() - 2].max(1) as u32, shape[shape.len() - 1].max(1) as u32)
    } else {
        (in_h, in_w)
    };
    let plane = (out_w as usize) * (out_h as usize);
    let slice = if data.len() >= plane { &data[..plane] } else { data };
    Ok(postprocess_matte_to_u8(slice, out_w, out_h, width, height))
}

/// Runs an ONNX inpainting model (`lama-512` / `migan-512`) on a cropped RGBA8 region + binary mask.
///
/// Returns an inpainted RGBA8 buffer of size `(crop_w × crop_h × 4)`.
pub fn run_inpaint_crop_rgba8(
    runtime: &AiRuntimeManager,
    model_id: &str,
    crop_rgba: &[u8],
    crop_mask: &[u8],
    crop_w: u32,
    crop_h: u32,
) -> Result<Vec<u8>, String> {
    let spec = find_model(model_id).ok_or_else(|| format!("unknown inpaint model `{model_id}`"))?;
    if spec.category != AiModelCategory::Inpaint {
        return Err(format!("model `{model_id}` is not an inpaint model"));
    }
    let session_arc = runtime.get_or_load_session(model_id)?;
    let (in_w, in_h) = spec.input_size;
    let img_nchw = preprocess_rgba_to_nchw(crop_rgba, crop_w, crop_h, in_w, in_h, [0.0; 3], [1.0; 3]);
    let mask_nchw = resize_mask_to_f32(crop_mask, crop_w, crop_h, in_w, in_h);

    let img_tensor = Tensor::from_array(([1usize, 3, in_h as usize, in_w as usize], img_nchw))
        .map_err(|e| format!("inpaint image tensor failed: {e}"))?;
    let mask_tensor = Tensor::from_array(([1usize, 1, in_h as usize, in_w as usize], mask_nchw))
        .map_err(|e| format!("inpaint mask tensor failed: {e}"))?;

    let mut session = session_arc.lock().map_err(|_| "inpaint session lock poisoned".to_string())?;
    let in0 = session.inputs().first().map(|i| i.name().to_string()).unwrap_or_else(|| "image".to_string());
    let in1 = session.inputs().get(1).map(|i| i.name().to_string()).unwrap_or_else(|| "mask".to_string());
    let outputs = session
        .run(ort::inputs![in0 => img_tensor, in1 => mask_tensor])
        .map_err(|e| format!("inpaint inference failed: {e}"))?;
    let (_, first_out) = outputs.iter().next().ok_or_else(|| "inpaint model produced no outputs".to_string())?;
    let (_, data) = first_out.try_extract_tensor::<f32>().map_err(|e| format!("inpaint output extract failed: {e}"))?;

    let plane = (in_w as usize) * (in_h as usize);
    if data.len() < plane * 3 {
        return Err("unexpected inpaint output tensor shape".to_string());
    }
    let max_val = data.iter().copied().fold(0.0f32, f32::max);
    let scale = if max_val <= 1.5 { 255.0 } else { 1.0 };

    let mut out_rgba = crop_rgba.to_vec();
    let sx_scale = (in_w as f32) / (crop_w.max(1) as f32);
    let sy_scale = (in_h as f32) / (crop_h.max(1) as f32);
    for dy in 0..crop_h as usize {
        let sy = ((dy as f32 + 0.5) * sy_scale).floor().clamp(0.0, (in_h - 1) as f32) as usize;
        for dx in 0..crop_w as usize {
            let sx = ((dx as f32 + 0.5) * sx_scale).floor().clamp(0.0, (in_w - 1) as f32) as usize;
            let s_idx = sy * (in_w as usize) + sx;
            let d_idx = (dy * (crop_w as usize) + dx) * 4;
            for c in 0..3 {
                out_rgba[d_idx + c] = (data[c * plane + s_idx] * scale).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    Ok(out_rgba)
}

fn resize_mask_to_f32(mask: &[u8], src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> Vec<f32> {
    let mut out = vec![0.0f32; (dst_w as usize) * (dst_h as usize)];
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return out;
    }
    let sx_scale = (src_w as f32) / (dst_w as f32);
    let sy_scale = (src_h as f32) / (dst_h as f32);
    for dy in 0..dst_h as usize {
        let sy = ((dy as f32 + 0.5) * sy_scale).floor().clamp(0.0, (src_h - 1) as f32) as usize;
        for dx in 0..dst_w as usize {
            let sx = ((dx as f32 + 0.5) * sx_scale).floor().clamp(0.0, (src_w - 1) as f32) as usize;
            let v = mask.get(sy * (src_w as usize) + sx).copied().unwrap_or(0);
            out[dy * (dst_w as usize) + dx] = if v > 0 { 1.0 } else { 0.0 };
        }
    }
    out
}

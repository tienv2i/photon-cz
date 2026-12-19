//! Pure Crop tool options, units, ratio parsing/formatting, and constraint resolution (`L2`, `0%` GUI).

use photon_painter_engine_core::{EngineError, Result, Session};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::doc::PainterDocumentSlot;
use crate::tools::PainterState;

/// Measurement unit for Crop Width / Height inputs on the Options Toolbar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CropUnit {
    #[default]
    Px,
    Percent,
}

impl CropUnit {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Px => "px",
            Self::Percent => "percent",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "px" => Some(Self::Px),
            "percent" | "%" => Some(Self::Percent),
            _ => None,
        }
    }

    /// Converts a display value in `self` units into document pixels given `doc_dim`.
    pub fn to_px(self, value: f64, doc_dim: u32) -> f64 {
        match self {
            Self::Px => value,
            Self::Percent => value * f64::from(doc_dim.max(1)) / 100.0,
        }
    }

    /// Converts document pixels into display value in `self` units given `doc_dim`.
    pub fn from_px(self, px: f64, doc_dim: u32) -> f64 {
        match self {
            Self::Px => px,
            Self::Percent => px * 100.0 / f64::from(doc_dim.max(1)),
        }
    }
}

/// Parses a Crop aspect ratio string into `Option<f64>` (`width / height`).
///
/// Accepts:
/// - `"free"` or empty string -> `Ok(None)`
/// - `"original"` -> `Ok(Some(doc_w / doc_h))`
/// - Fractions `a:b` or `a/b` (integers or decimals, e.g. `"16:9"`, `"16/9"`, `"2.39:1"`)
/// - Positive decimals (e.g. `"1.5"`, `"1,5"`, `"0.75"`, `"2"`)
pub fn parse_crop_ratio(raw: &str, doc_w: u32, doc_h: u32) -> std::result::Result<Option<f64>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("free") {
        return Ok(None);
    }
    if trimmed.eq_ignore_ascii_case("original") {
        return Ok(Some(f64::from(doc_w.max(1)) / f64::from(doc_h.max(1))));
    }
    let sep = if trimmed.contains(':') {
        Some(':')
    } else if trimmed.contains('/') {
        Some('/')
    } else {
        None
    };
    if let Some(ch) = sep {
        let mut parts = trimmed.split(ch);
        let a_str = parts.next().unwrap_or_default().trim();
        let b_str = parts.next().unwrap_or_default().trim();
        if parts.next().is_some() || a_str.is_empty() || b_str.is_empty() {
            return Err(format!("invalid crop ratio '{raw}'"));
        }
        let a = parse_pos_f64(a_str).ok_or_else(|| format!("invalid crop ratio '{raw}'"))?;
        let b = parse_pos_f64(b_str).ok_or_else(|| format!("invalid crop ratio '{raw}'"))?;
        let r = a / b;
        if r.is_finite() && r > 0.0 {
            return Ok(Some(r));
        }
        return Err(format!("invalid crop ratio '{raw}'"));
    }
    let v = parse_pos_f64(trimmed).ok_or_else(|| format!("invalid crop ratio '{raw}'"))?;
    Ok(Some(v))
}

fn parse_pos_f64(s: &str) -> Option<f64> {
    let normalized = s.replace(',', ".");
    let v: f64 = normalized.parse().ok()?;
    (v.is_finite() && v > 0.0).then_some(v)
}

/// Normalizes a valid ratio string for storage (trims spaces, lowercases keywords).
pub fn normalize_crop_ratio_str(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("free") {
        return "free".to_string();
    }
    if trimmed.eq_ignore_ascii_case("original") {
        return "original".to_string();
    }
    trimmed.replace(' ', "")
}

/// Formats a numeric aspect ratio `w / h` into a concise human-readable string
/// (matching common presets like `16:9`, `4:3`, `3:2`, `1:1` when within tolerance).
pub fn format_crop_ratio(w: f64, h: f64) -> String {
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return "free".to_string();
    }
    let r = w / h;
    const KNOWN: &[(f64, &str)] = &[
        (1.0, "1:1"),
        (4.0 / 3.0, "4:3"),
        (3.0 / 4.0, "3:4"),
        (3.0 / 2.0, "3:2"),
        (2.0 / 3.0, "2:3"),
        (16.0 / 9.0, "16:9"),
        (9.0 / 16.0, "9:16"),
        (16.0 / 10.0, "16:10"),
        (21.0 / 9.0, "21:9"),
    ];
    for &(target, label) in KNOWN {
        if (r - target).abs() <= 1e-3 {
            return label.to_string();
        }
    }
    let s = format!("{r:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Clamps or keeps `[x0, y0, x1, y1]` according to `allow_outside` and canvas bounds.
pub fn clamp_crop_rect(rect: [f64; 4], doc_w: u32, doc_h: u32, allow_outside: bool) -> [f64; 4] {
    let max_side = f64::from(crate::doc::MAX_CANVAS_SIDE);
    let dw = f64::from(doc_w.max(1));
    let dh = f64::from(doc_h.max(1));
    let mut x0 = rect[0].min(rect[2]);
    let mut y0 = rect[1].min(rect[3]);
    let mut x1 = rect[0].max(rect[2]);
    let mut y1 = rect[1].max(rect[3]);
    if allow_outside {
        let w = (x1 - x0).clamp(1.0, max_side);
        let h = (y1 - y0).clamp(1.0, max_side);
        x0 = x0.clamp(-max_side, max_side);
        y0 = y0.clamp(-max_side, max_side);
        [x0, y0, x0 + w, y0 + h]
    } else {
        let w = (x1 - x0).clamp(1.0, dw);
        let h = (y1 - y0).clamp(1.0, dh);
        x0 = x0.clamp(0.0, (dw - w).max(0.0));
        y0 = y0.clamp(0.0, (dh - h).max(0.0));
        x1 = (x0 + w).min(dw);
        y1 = (y0 + h).min(dh);
        [x0, y0, x1.max(x0 + 1.0).min(dw), y1.max(y0 + 1.0).min(dh)]
    }
}

/// Adjusts an existing crop rect to match `ratio` (`w / h`) around its center,
/// respecting `lock_width`, `lock_height`, and `allow_outside`.
pub fn fit_rect_to_ratio(
    rect: [f64; 4],
    ratio: f64,
    doc_w: u32,
    doc_h: u32,
    allow_outside: bool,
    lock_width: bool,
    lock_height: bool,
) -> [f64; 4] {
    if !ratio.is_finite() || ratio <= 0.0 {
        return clamp_crop_rect(rect, doc_w, doc_h, allow_outside);
    }
    let w = (rect[2] - rect[0]).abs().max(1.0);
    let h = (rect[3] - rect[1]).abs().max(1.0);
    let cx = (rect[0] + rect[2]) * 0.5;
    let cy = (rect[1] + rect[3]) * 0.5;
    let (mut nw, mut nh) = if lock_width && !lock_height {
        (w, (w / ratio).max(1.0))
    } else if (lock_height && !lock_width) || w / h > ratio {
        ((h * ratio).max(1.0), h)
    } else {
        (w, (w / ratio).max(1.0))
    };
    if !allow_outside {
        let dw = f64::from(doc_w.max(1));
        let dh = f64::from(doc_h.max(1));
        if nw > dw {
            nw = dw;
            nh = (nw / ratio).max(1.0);
        }
        if nh > dh {
            nh = dh;
            nw = (nh * ratio).max(1.0);
        }
    }
    let x0 = cx - nw * 0.5;
    let y0 = cy - nh * 0.5;
    clamp_crop_rect([x0, y0, x0 + nw, y0 + nh], doc_w, doc_h, allow_outside)
}

fn crop_err(msg: impl Into<String>) -> EngineError {
    EngineError::InvalidParams { command: "painter.crop.set".to_string(), message: msg.into() }
}

fn opt_bool(args: &Value, key: &str) -> Result<Option<bool>> {
    match args.get(key) {
        None => Ok(None),
        Some(v) => v.as_bool().map(Some).ok_or_else(|| crop_err(format!("{key} must be a boolean"))),
    }
}

fn opt_f64(args: &Value, key: &str) -> Result<Option<f64>> {
    match args.get(key) {
        None => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|n| n.is_finite())
            .map(Some)
            .ok_or_else(|| crop_err(format!("{key} must be a finite number"))),
    }
}

fn opt_unit(args: &Value, key: &str) -> Result<Option<CropUnit>> {
    match args.get(key) {
        None => Ok(None),
        Some(v) => {
            let s = v.as_str().ok_or_else(|| crop_err(format!("{key} must be a string")))?;
            CropUnit::from_id(s).map(Some).ok_or_else(|| crop_err(format!("invalid {key} '{s}'")))
        }
    }
}

/// Handles `painter.crop.set`: updates crop options, units, locks, ratio, and/or active crop rect.
pub fn handle_crop_options_set(session: &mut Session, args: &Value) -> Result<Value> {
    let doc_info = session
        .slot::<PainterDocumentSlot>()
        .ok()
        .and_then(|s| s.active_doc().map(|d| (d.id, d.size.width, d.size.height)));
    let (doc_id, doc_w, doc_h) = doc_info.unwrap_or((0, 1, 1));
    let parsed = parse_crop_set_args(args, doc_w, doc_h)?;

    let ws = session.slot_mut::<PainterState>()?;
    apply_crop_flags(ws, &parsed, doc_id, doc_w, doc_h);
    apply_crop_ratio_and_rect(ws, &parsed, doc_info);

    Ok(json!({
        "ratio": ws.crop_ratio,
        "allow_outside": ws.crop_allow_outside,
        "preserve_pixels": ws.crop_preserve_pixels,
        "width_unit": ws.crop_width_unit.id(),
        "height_unit": ws.crop_height_unit.id(),
        "lock_width": ws.crop_lock_width,
        "lock_height": ws.crop_lock_height,
        "lock_ratio": ws.crop_lock_ratio,
        "rect": active_rect_for_doc(ws, doc_id),
    }))
}

struct ParsedCropSetArgs {
    clear: Option<bool>,
    allow_outside: Option<bool>,
    preserve_pixels: Option<bool>,
    width_unit: Option<CropUnit>,
    height_unit: Option<CropUnit>,
    lock_width: Option<bool>,
    lock_height: Option<bool>,
    lock_ratio: Option<bool>,
    x: Option<f64>,
    y: Option<f64>,
    width: Option<f64>,
    height: Option<f64>,
    ratio: Option<(String, Option<f64>)>,
    rect: Option<[f64; 4]>,
}

fn parse_crop_set_args(args: &Value, doc_w: u32, doc_h: u32) -> Result<ParsedCropSetArgs> {
    let ratio = match args.get("ratio") {
        None => None,
        Some(v) => {
            let s = v.as_str().ok_or_else(|| crop_err("ratio must be a string"))?;
            let parsed = parse_crop_ratio(s, doc_w, doc_h).map_err(crop_err)?;
            Some((normalize_crop_ratio_str(s), parsed))
        }
    };
    let rect = match args.get("rect") {
        None => None,
        Some(v) => {
            let arr = v.as_array().filter(|a| a.len() == 4).ok_or_else(|| crop_err("rect must be [x0,y0,x1,y1]"))?;
            let vals: Vec<f64> = arr.iter().filter_map(Value::as_f64).filter(|n| n.is_finite()).collect();
            if vals.len() != 4 {
                return Err(crop_err("rect entries must be finite numbers"));
            }
            Some([vals[0], vals[1], vals[2], vals[3]])
        }
    };
    Ok(ParsedCropSetArgs {
        clear: opt_bool(args, "clear")?,
        allow_outside: opt_bool(args, "allow_outside")?,
        preserve_pixels: opt_bool(args, "preserve_pixels")?,
        width_unit: opt_unit(args, "width_unit")?,
        height_unit: opt_unit(args, "height_unit")?,
        lock_width: opt_bool(args, "lock_width")?,
        lock_height: opt_bool(args, "lock_height")?,
        lock_ratio: opt_bool(args, "lock_ratio")?,
        x: opt_f64(args, "x")?,
        y: opt_f64(args, "y")?,
        width: opt_f64(args, "width")?,
        height: opt_f64(args, "height")?,
        ratio,
        rect,
    })
}

fn apply_crop_flags(ws: &mut PainterState, p: &ParsedCropSetArgs, doc_id: u64, doc_w: u32, doc_h: u32) {
    if p.clear == Some(true) {
        ws.crop_rect = None;
        ws.crop_rect_doc_id = None;
    }
    if let Some(v) = p.allow_outside {
        ws.crop_allow_outside = v;
    }
    if let Some(v) = p.preserve_pixels {
        ws.crop_preserve_pixels = v;
    }
    if let Some(u) = p.width_unit {
        ws.crop_width_unit = u;
    }
    if let Some(u) = p.height_unit {
        ws.crop_height_unit = u;
    }
    if let Some(v) = p.lock_width {
        ws.crop_lock_width = v;
    }
    if let Some(v) = p.lock_height {
        ws.crop_lock_height = v;
    }
    if ws.crop_lock_width && ws.crop_lock_height {
        ws.crop_lock_ratio = false;
    }
    if let Some(v) = p.lock_ratio {
        ws.crop_lock_ratio = v;
        if v {
            if ws.crop_lock_width && ws.crop_lock_height {
                ws.crop_lock_height = false;
            }
            if ws.crop_ratio.eq_ignore_ascii_case("free") {
                let (rw, rh) = active_rect_for_doc(ws, doc_id)
                    .map_or((f64::from(doc_w), f64::from(doc_h)), |r| ((r[2] - r[0]).abs(), (r[3] - r[1]).abs()));
                ws.crop_ratio = format_crop_ratio(rw, rh);
            }
        }
    }
}

fn apply_crop_ratio_and_rect(ws: &mut PainterState, p: &ParsedCropSetArgs, doc_info: Option<(u64, u32, u32)>) {
    let (doc_id, doc_w, doc_h) = doc_info.unwrap_or((0, 1, 1));
    if let Some((norm, parsed)) = &p.ratio {
        ws.crop_ratio = norm.clone();
        match *parsed {
            Some(r) => {
                ws.crop_lock_ratio = true;
                if ws.crop_lock_width && ws.crop_lock_height {
                    ws.crop_lock_height = false;
                }
                if doc_info.is_some()
                    && let Some(cur) = active_rect_for_doc(ws, doc_id)
                {
                    let fitted = fit_rect_to_ratio(
                        cur,
                        r,
                        doc_w,
                        doc_h,
                        ws.crop_allow_outside,
                        ws.crop_lock_width,
                        ws.crop_lock_height,
                    );
                    ws.crop_rect = Some(fitted);
                    ws.crop_rect_doc_id = Some(doc_id);
                }
            }
            None => ws.crop_lock_ratio = false,
        }
    }
    if let Some(raw_rect) = p.rect
        && doc_info.is_some()
    {
        ws.crop_rect = Some(clamp_crop_rect(raw_rect, doc_w, doc_h, ws.crop_allow_outside));
        ws.crop_rect_doc_id = Some(doc_id);
    }
    if doc_info.is_some() && (p.x.is_some() || p.y.is_some() || p.width.is_some() || p.height.is_some()) {
        apply_crop_xywh(ws, p, doc_id, doc_w, doc_h);
    } else if p.allow_outside == Some(false)
        && doc_info.is_some()
        && let Some(cur) = active_rect_for_doc(ws, doc_id)
    {
        ws.crop_rect = Some(clamp_crop_rect(cur, doc_w, doc_h, false));
    }
}

fn apply_crop_xywh(ws: &mut PainterState, p: &ParsedCropSetArgs, doc_id: u64, doc_w: u32, doc_h: u32) {
    let mut r = active_rect_for_doc(ws, doc_id).unwrap_or([0.0, 0.0, f64::from(doc_w), f64::from(doc_h)]);
    let locked_ratio =
        ws.crop_lock_ratio.then(|| parse_crop_ratio(&ws.crop_ratio, doc_w, doc_h).ok().flatten()).flatten();
    if let Some(nx) = p.x {
        let w = (r[2] - r[0]).max(1.0);
        r[0] = nx;
        r[2] = nx + w;
    }
    if let Some(ny) = p.y {
        let h = (r[3] - r[1]).max(1.0);
        r[1] = ny;
        r[3] = ny + h;
    }
    if let Some(nw_in) = p.width
        && !ws.crop_lock_width
        && !(locked_ratio.is_some() && ws.crop_lock_height)
    {
        let nw = ws.crop_width_unit.to_px(nw_in, doc_w).max(1.0);
        r[2] = r[0] + nw;
        if let Some(ratio) = locked_ratio {
            r[3] = r[1] + (nw / ratio).max(1.0);
        }
    }
    if let Some(nh_in) = p.height
        && !ws.crop_lock_height
        && !(locked_ratio.is_some() && ws.crop_lock_width)
    {
        let nh = ws.crop_height_unit.to_px(nh_in, doc_h).max(1.0);
        r[3] = r[1] + nh;
        if let Some(ratio) = locked_ratio {
            r[2] = r[0] + (nh * ratio).max(1.0);
        }
    }
    ws.crop_rect = Some(clamp_crop_rect(r, doc_w, doc_h, ws.crop_allow_outside));
    ws.crop_rect_doc_id = Some(doc_id);
}

/// Returns `ws.crop_rect` only if it belongs to `doc_id`.
pub fn active_rect_for_doc(ws: &PainterState, doc_id: u64) -> Option<[f64; 4]> {
    (ws.crop_rect_doc_id == Some(doc_id)).then_some(ws.crop_rect).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_crop_ratio_handles_fractions_decimals_keywords_and_invalid() {
        assert_eq!(parse_crop_ratio("free", 800, 600), Ok(None));
        assert_eq!(parse_crop_ratio("", 800, 600), Ok(None));
        assert_eq!(parse_crop_ratio("original", 800, 600), Ok(Some(800.0 / 600.0)));
        assert_eq!(parse_crop_ratio("16:9", 800, 600), Ok(Some(16.0 / 9.0)));
        assert_eq!(parse_crop_ratio("16 / 9", 800, 600), Ok(Some(16.0 / 9.0)));
        assert_eq!(parse_crop_ratio("2.39:1", 800, 600), Ok(Some(2.39)));
        assert_eq!(parse_crop_ratio("1.5", 800, 600), Ok(Some(1.5)));
        assert_eq!(parse_crop_ratio("1,25", 800, 600), Ok(Some(1.25)));
        assert!(parse_crop_ratio("0:9", 800, 600).is_err());
        assert!(parse_crop_ratio("16/0", 800, 600).is_err());
        assert!(parse_crop_ratio("-4:3", 800, 600).is_err());
        assert!(parse_crop_ratio("1:2:3", 800, 600).is_err());
        assert!(parse_crop_ratio("abc", 800, 600).is_err());
    }

    #[test]
    fn unit_conversions_roundtrip() {
        assert!((CropUnit::Percent.to_px(50.0, 800) - 400.0).abs() < 1e-6);
        assert!((CropUnit::Percent.from_px(400.0, 800) - 50.0).abs() < 1e-6);
        assert!((CropUnit::Px.to_px(123.0, 800) - 123.0).abs() < 1e-6);
    }

    #[test]
    fn format_crop_ratio_recognizes_common_and_decimals() {
        assert_eq!(format_crop_ratio(1920.0, 1080.0), "16:9");
        assert_eq!(format_crop_ratio(800.0, 600.0), "4:3");
        assert_eq!(format_crop_ratio(500.0, 500.0), "1:1");
        assert_eq!(format_crop_ratio(700.0, 400.0), "1.75");
    }
}

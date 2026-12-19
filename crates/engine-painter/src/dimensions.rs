//! Shared headless document dimensions, unit/DPI conversions, ratio binding, and presets (`L2`, `0%` GUI).
//!
//! Reference behaviour ported from `photon-painter-legacy` (`size_ui.rs`) and adapted for `f64`
//! precision with typographic points (`1 pt = 1/72 in`).

use serde::{Deserialize, Serialize};

use crate::doc::MAX_CANVAS_SIDE;

pub const MAX_DPI: u16 = 2400;
const PRESET_GRID: u32 = 64;
const PT_PER_INCH: f64 = 72.0;
const CM_PER_INCH: f64 = 2.54;
const MM_PER_INCH: f64 = 25.4;

/// Display unit for a pixel dimension.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeUnit {
    #[default]
    Px,
    Percent,
    Pt,
    In,
    Cm,
    Mm,
}

impl SizeUnit {
    pub const ALL: [Self; 6] = [Self::Px, Self::Percent, Self::Pt, Self::In, Self::Cm, Self::Mm];
    pub const PX_OR_PERCENT: [Self; 2] = [Self::Px, Self::Percent];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Px => "px",
            Self::Percent => "%",
            Self::Pt => "pt",
            Self::In => "in",
            Self::Cm => "cm",
            Self::Mm => "mm",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key.trim().to_ascii_lowercase().as_str() {
            "px" | "pixel" | "pixels" => Some(Self::Px),
            "%" | "percent" | "pct" => Some(Self::Percent),
            "pt" | "point" | "points" => Some(Self::Pt),
            "in" | "inch" | "inches" => Some(Self::In),
            "cm" | "centimeter" | "centimeters" => Some(Self::Cm),
            "mm" | "millimeter" | "millimeters" => Some(Self::Mm),
            _ => None,
        }
    }

    /// Pixels covered by one unit at the given `dpi` (`1 pt = 1/72 in`).
    /// For `Percent`, returns `1.0`; callers should prefer `to_pixels_with_base`/`from_pixels_with_base`.
    pub fn pixels_per_unit(self, dpi: f64) -> f64 {
        let dpi = dpi.max(1.0);
        match self {
            Self::Px | Self::Percent => 1.0,
            Self::Pt => dpi / PT_PER_INCH,
            Self::In => dpi,
            Self::Cm => dpi / CM_PER_INCH,
            Self::Mm => dpi / MM_PER_INCH,
        }
    }

    pub fn to_pixels(self, val: f64, dpi: f64) -> f64 {
        val * self.pixels_per_unit(dpi)
    }

    pub fn from_pixels(self, px: f64, dpi: f64) -> f64 {
        px / self.pixels_per_unit(dpi)
    }

    pub fn to_pixels_with_base(self, val: f64, dpi: f64, base_px: f64) -> f64 {
        match self {
            Self::Percent => (val / 100.0) * base_px.max(1.0),
            _ => self.to_pixels(val, dpi),
        }
    }

    pub fn from_pixels_with_base(self, px: f64, dpi: f64, base_px: f64) -> f64 {
        match self {
            Self::Percent => (px / base_px.max(1.0)) * 100.0,
            _ => self.from_pixels(px, dpi),
        }
    }

    pub const fn decimals(self) -> usize {
        match self {
            Self::Px => 0,
            Self::Percent => 1,
            Self::Pt | Self::In | Self::Cm | Self::Mm => 2,
        }
    }

    pub fn format_value(self, val: f64) -> String {
        if self.decimals() == 0 {
            format!("{}", val.round() as i64)
        } else {
            format!("{val:.prec$}", prec = self.decimals())
        }
    }
}

/// Bindable fields in a 2-of-3 Width / Height / Ratio constraint group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeField {
    Width,
    Height,
    Ratio,
}

/// Parse free-text aspect ratios such as `"16:9"`, `"1/2"`, `"4 ÷ 3"`, `"1.5"`, `"0.75"`.
/// Returns `None` for non-positive, non-finite, or malformed inputs.
pub fn parse_ratio_text(s: &str) -> Option<f64> {
    let normalized = s.trim().replace('÷', "/").replace(['：', 'x', '×'], ":");
    if normalized.is_empty() {
        return None;
    }
    let val = if let Some((a, b)) = normalized.split_once(':').or_else(|| normalized.split_once('/')) {
        let num: f64 = a.trim().parse().ok()?;
        let den: f64 = b.trim().parse().ok()?;
        if !num.is_finite() || !den.is_finite() || num <= 0.0 || den <= 0.0 {
            return None;
        }
        num / den
    } else {
        normalized.parse::<f64>().ok()?
    };
    (val.is_finite() && val > 0.0).then_some(val)
}

/// Format an aspect ratio, recognizing common ratios and falling back to 3 decimal places.
pub fn format_ratio(r: f64) -> String {
    if !r.is_finite() || r <= 0.0 {
        return "1:1".to_owned();
    }
    const COMMON: &[(&str, f64)] = &[
        ("1:1", 1.0),
        ("4:3", 4.0 / 3.0),
        ("3:2", 3.0 / 2.0),
        ("16:9", 16.0 / 9.0),
        ("9:16", 9.0 / 16.0),
        ("4:5", 4.0 / 5.0),
        ("2:3", 2.0 / 3.0),
        ("3:4", 3.0 / 4.0),
        ("5:4", 5.0 / 4.0),
        ("21:9", 21.0 / 9.0),
        ("2:1", 2.0),
        ("1:2", 0.5),
    ];
    for &(lbl, target) in COMMON {
        if (r - target).abs() < 1e-3 {
            return lbl.to_owned();
        }
    }
    format!("{r:.3}")
}

/// Editable **Width / Height / Ratio** binding state with a classic 2-of-3 lock invariant.
#[derive(Debug, Clone, PartialEq)]
pub struct SizeBinding {
    pub width_px: f64,
    pub height_px: f64,
    pub ratio: f64,
    pub width_unit: SizeUnit,
    pub height_unit: SizeUnit,
    pub dpi: f64,
    pub locked: Vec<SizeField>,
    pub width_text: String,
    pub height_text: String,
    pub ratio_text: String,
    pub ratio_invalid: bool,
}

impl SizeBinding {
    pub fn new(width: u32, height: u32, dpi: u16, lock_ratio: bool) -> Self {
        let width_px = f64::from(width.clamp(1, MAX_CANVAS_SIDE));
        let height_px = f64::from(height.clamp(1, MAX_CANVAS_SIDE));
        let ratio = width_px / height_px;
        let dpi_f = f64::from(dpi.clamp(1, MAX_DPI));
        let locked = if lock_ratio { vec![SizeField::Ratio] } else { Vec::new() };
        Self {
            width_px,
            height_px,
            ratio,
            width_unit: SizeUnit::Px,
            height_unit: SizeUnit::Px,
            dpi: dpi_f,
            locked,
            width_text: SizeUnit::Px.format_value(width_px),
            height_text: SizeUnit::Px.format_value(height_px),
            ratio_text: format_ratio(ratio),
            ratio_invalid: false,
        }
    }

    pub fn pixel_size(&self) -> [u32; 2] {
        [
            self.width_px.round().clamp(1.0, f64::from(MAX_CANVAS_SIDE)) as u32,
            self.height_px.round().clamp(1.0, f64::from(MAX_CANVAS_SIDE)) as u32,
        ]
    }

    pub fn set_pixels(&mut self, w: u32, h: u32) {
        self.set_pixels_preserving_ratio(w, h, true);
    }

    /// Update pixel dimensions while optionally preserving the current aspect ratio.
    pub fn set_pixels_preserving_ratio(&mut self, w: u32, h: u32, update_ratio: bool) {
        self.width_px = f64::from(w.clamp(1, MAX_CANVAS_SIDE));
        self.height_px = f64::from(h.clamp(1, MAX_CANVAS_SIDE));
        self.sync_width_text();
        self.sync_height_text();
        if update_ratio {
            self.ratio = self.width_px / self.height_px;
            self.ratio_text = format_ratio(self.ratio);
        }
        self.ratio_invalid = false;
    }

    /// Update resolution (DPI/PPI) and refresh formatted physical unit displays.
    pub fn set_dpi(&mut self, dpi: u16) {
        self.dpi = f64::from(dpi.clamp(1, MAX_DPI));
        self.sync_width_text();
        self.sync_height_text();
    }

    pub fn set_unit(&mut self, field: SizeField, unit: SizeUnit) {
        match field {
            SizeField::Width => {
                self.width_unit = unit;
                self.sync_width_text();
            }
            SizeField::Height => {
                self.height_unit = unit;
                self.sync_height_text();
            }
            SizeField::Ratio => {}
        }
    }

    pub fn set_ratio(&mut self, r: f64) -> bool {
        if !r.is_finite() || r <= 0.0 || !self.is_editable(SizeField::Ratio) {
            return false;
        }
        self.ratio = r;
        self.ratio_text = format_ratio(r);
        self.ratio_invalid = false;
        self.derive_from(SizeField::Ratio);
        true
    }

    pub fn is_locked(&self, f: SizeField) -> bool {
        self.locked.contains(&f)
    }

    pub fn is_editable(&self, f: SizeField) -> bool {
        !self.is_locked(f) && self.locked.len() < 2
    }

    /// Toggle lock on `f`. At most 2 locks are held; locking a 3rd unlocks the oldest one.
    pub fn toggle_lock(&mut self, f: SizeField) {
        if let Some(pos) = self.locked.iter().position(|&x| x == f) {
            self.locked.remove(pos);
        } else {
            if self.locked.len() >= 2 {
                self.locked.remove(0);
            }
            self.locked.push(f);
        }
    }

    /// Display value of `field` in its own unit (`None` for `Ratio`).
    pub fn display_value(&self, field: SizeField) -> Option<f64> {
        match field {
            SizeField::Width => Some(self.width_unit.from_pixels(self.width_px, self.dpi)),
            SizeField::Height => Some(self.height_unit.from_pixels(self.height_px, self.dpi)),
            SizeField::Ratio => None,
        }
    }

    /// Set a field in its display unit (or ratio value) and derive dependent unlocked fields.
    /// Returns `false` if the field is locked/over-constrained or `val` is non-positive/non-finite.
    pub fn set_field_value(&mut self, field: SizeField, val: f64) -> bool {
        if !val.is_finite() || val <= 0.0 || !self.is_editable(field) {
            return false;
        }
        let max_px = f64::from(MAX_CANVAS_SIDE);
        match field {
            SizeField::Width => {
                self.width_px = self.width_unit.to_pixels(val, self.dpi).round().clamp(1.0, max_px);
            }
            SizeField::Height => {
                self.height_px = self.height_unit.to_pixels(val, self.dpi).round().clamp(1.0, max_px);
            }
            SizeField::Ratio => {
                self.ratio = val;
                self.ratio_text = format_ratio(val);
                self.ratio_invalid = false;
            }
        }
        self.derive_from(field);
        true
    }

    pub fn apply_width_text(&mut self, text: &str) -> bool {
        self.width_text = text.to_owned();
        match parse_positive_f64(text) {
            Some(v) => self.set_field_value(SizeField::Width, v),
            None => false,
        }
    }

    pub fn apply_height_text(&mut self, text: &str) -> bool {
        self.height_text = text.to_owned();
        match parse_positive_f64(text) {
            Some(v) => self.set_field_value(SizeField::Height, v),
            None => false,
        }
    }

    pub fn apply_ratio_text(&mut self, text: &str) -> bool {
        self.ratio_text = text.to_owned();
        if !self.is_editable(SizeField::Ratio) {
            return false;
        }
        match parse_ratio_text(text) {
            Some(r) => self.set_field_value(SizeField::Ratio, r),
            None => {
                self.ratio_invalid = !text.trim().is_empty();
                false
            }
        }
    }

    pub fn apply_preset(&mut self, preset: &SizePresetItem) {
        self.set_pixels(preset.width, preset.height);
    }

    fn derive_from(&mut self, edited: SizeField) {
        let max_px = f64::from(MAX_CANVAS_SIDE);
        match edited {
            SizeField::Width => {
                if self.is_locked(SizeField::Ratio) {
                    self.height_px = (self.width_px / self.ratio.max(1e-6)).round().clamp(1.0, max_px);
                } else {
                    self.ratio = self.width_px / self.height_px.max(1.0);
                    self.ratio_text = format_ratio(self.ratio);
                }
            }
            SizeField::Height => {
                if self.is_locked(SizeField::Ratio) {
                    self.width_px = (self.height_px * self.ratio.max(1e-6)).round().clamp(1.0, max_px);
                } else {
                    self.ratio = self.width_px / self.height_px.max(1.0);
                    self.ratio_text = format_ratio(self.ratio);
                }
            }
            SizeField::Ratio => {
                if self.is_locked(SizeField::Height) && !self.is_locked(SizeField::Width) {
                    self.width_px = (self.height_px * self.ratio.max(1e-6)).round().clamp(1.0, max_px);
                } else {
                    self.height_px = (self.width_px / self.ratio.max(1e-6)).round().clamp(1.0, max_px);
                }
            }
        }
        if edited != SizeField::Width {
            self.sync_width_text();
        }
        if edited != SizeField::Height {
            self.sync_height_text();
        }
    }

    pub fn sync_width_text(&mut self) {
        self.width_text = self.width_unit.format_value(self.width_unit.from_pixels(self.width_px, self.dpi));
    }

    pub fn sync_height_text(&mut self) {
        self.height_text = self.height_unit.format_value(self.height_unit.from_pixels(self.height_px, self.dpi));
    }
}

fn parse_positive_f64(text: &str) -> Option<f64> {
    let val = text.trim().parse::<f64>().ok()?;
    (val.is_finite() && val > 0.0).then_some(val)
}

/// Fixed pixel size preset item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizePresetItem {
    pub id: &'static str,
    pub label: &'static str,
    pub width: u32,
    pub height: u32,
}

pub const RATIO_PRESETS: &[(&str, f64)] = &[
    ("1:1", 1.0),
    ("4:3", 4.0 / 3.0),
    ("3:2", 3.0 / 2.0),
    ("16:9", 16.0 / 9.0),
    ("9:16", 9.0 / 16.0),
    ("4:5", 4.0 / 5.0),
    ("2:3", 2.0 / 3.0),
    ("3:4", 3.0 / 4.0),
];

pub const PAPER_PRESETS: &[SizePresetItem] = &[
    SizePresetItem { id: "paper_a4", label: "A4 (210×297 mm)", width: 2480, height: 3508 },
    SizePresetItem { id: "paper_a5", label: "A5 (148×210 mm)", width: 1748, height: 2480 },
    SizePresetItem { id: "paper_a3", label: "A3 (297×420 mm)", width: 3508, height: 4961 },
    SizePresetItem { id: "paper_letter", label: "Letter (8.5×11 in)", width: 2550, height: 3300 },
];

pub const STANDARD_SIZE_PRESETS: &[SizePresetItem] = &[
    SizePresetItem { id: "std_720p", label: "HD 720p", width: 1280, height: 720 },
    SizePresetItem { id: "std_1080p", label: "FHD 1080p", width: 1920, height: 1080 },
    SizePresetItem { id: "std_2k", label: "2K QHD", width: 2560, height: 1440 },
    SizePresetItem { id: "std_4k", label: "4K UHD", width: 3840, height: 2160 },
    SizePresetItem { id: "std_sq_1024", label: "Square 1024", width: 1024, height: 1024 },
    SizePresetItem { id: "std_sq_2048", label: "Square 2048", width: 2048, height: 2048 },
];

pub const LORA_1024_PRESETS: &[SizePresetItem] = &[
    SizePresetItem { id: "lora1024_1x1", label: "1:1", width: 1024, height: 1024 },
    SizePresetItem { id: "lora1024_4x3", label: "4:3", width: 1152, height: 896 },
    SizePresetItem { id: "lora1024_3x4", label: "3:4", width: 896, height: 1152 },
    SizePresetItem { id: "lora1024_3x2", label: "3:2", width: 1216, height: 832 },
    SizePresetItem { id: "lora1024_2x3", label: "2:3", width: 832, height: 1216 },
    SizePresetItem { id: "lora1024_16x9", label: "16:9", width: 1344, height: 768 },
    SizePresetItem { id: "lora1024_9x16", label: "9:16", width: 768, height: 1344 },
];

pub const LORA_768_PRESETS: &[SizePresetItem] = &[
    SizePresetItem { id: "lora768_1x1", label: "1:1", width: 768, height: 768 },
    SizePresetItem { id: "lora768_4x3", label: "4:3", width: 896, height: 640 },
    SizePresetItem { id: "lora768_3x4", label: "3:4", width: 640, height: 896 },
    SizePresetItem { id: "lora768_16x9", label: "16:9", width: 1024, height: 576 },
    SizePresetItem { id: "lora768_9x16", label: "9:16", width: 576, height: 1024 },
];

pub fn find_size_preset(id: &str) -> Option<&'static SizePresetItem> {
    PAPER_PRESETS
        .iter()
        .chain(STANDARD_SIZE_PRESETS)
        .chain(LORA_1024_PRESETS)
        .chain(LORA_768_PRESETS)
        .find(|item| item.id == id)
}

fn snap_down_to_grid(value: u32) -> u32 {
    (value / PRESET_GRID).max(1) * PRESET_GRID
}

/// Fit `ratio` inside `src`, snapping both edges down to multiples of 64 px.
pub fn fit_ratio_to_grid(ratio: f64, src: [u32; 2]) -> [u32; 2] {
    let [sw, sh] = [src[0].clamp(1, MAX_CANVAS_SIDE), src[1].clamp(1, MAX_CANVAS_SIDE)];
    if !ratio.is_finite() || ratio <= 0.0 {
        return [sw, sh];
    }
    let src_ratio = f64::from(sw) / f64::from(sh);
    if ratio >= src_ratio {
        let width = snap_down_to_grid(sw);
        let height = snap_down_to_grid((f64::from(width) / ratio).round() as u32);
        [width, height]
    } else {
        let height = snap_down_to_grid(sh);
        let width = snap_down_to_grid((f64::from(height) * ratio).round() as u32);
        [width, height]
    }
}

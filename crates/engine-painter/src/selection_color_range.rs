use serde::Deserialize;

use crate::geom::PixelSize;
use crate::selection::SelectOp;

mod command;
pub(crate) use command::PreviewWorker;
pub use command::{Preview as ColorRangePreview, poll_color_range_preview};
pub(crate) use command::{handle_apply, handle_cancel, handle_dialog, handle_pick, handle_preview};

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Preset {
    #[default]
    SampledColors,
    Reds,
    Yellows,
    Greens,
    Cyans,
    Blues,
    Magentas,
    Highlights,
    Midtones,
    Shadows,
    SkinTones,
}

#[derive(Debug, Deserialize)]
#[serde(default)]
struct RangeParams {
    preset: Preset,
    samples: Vec<[u8; 3]>,
    exclude_samples: Vec<[u8; 3]>,
    sample_points: Vec<[f32; 2]>,
    fuzziness: f32,
    localized: bool,
    range_px: f32,
    invert: bool,
    op: Option<SelectOp>,
    sample_all_layers: bool,
    include_pixels: bool,
    doc_id: Option<u64>,
}

impl Default for RangeParams {
    fn default() -> Self {
        Self {
            preset: Preset::SampledColors,
            samples: Vec::new(),
            exclude_samples: Vec::new(),
            sample_points: Vec::new(),
            fuzziness: 40.0,
            localized: false,
            range_px: 100.0,
            invert: false,
            op: None,
            sample_all_layers: true,
            include_pixels: true,
            doc_id: None,
        }
    }
}

struct ColorRange<'a> {
    params: &'a RangeParams,
    samples: Vec<[f32; 3]>,
    excludes: Vec<[f32; 3]>,
}

impl<'a> ColorRange<'a> {
    fn new(params: &'a RangeParams) -> Self {
        Self {
            params,
            samples: params.samples.iter().copied().map(lab_d50).collect(),
            excludes: params.exclude_samples.iter().copied().map(lab_d50).collect(),
        }
    }

    fn coverage(&self, rgba: [u8; 4], pos: [f32; 2]) -> f32 {
        let [r, g, b, a] = rgba;
        let fuzziness = self.params.fuzziness.clamp(0.0, 200.0);
        let value = if a == 0 {
            0.0
        } else {
            (match self.params.preset {
                Preset::SampledColors => self.sampled([r, g, b], fuzziness),
                preset => preset_coverage(preset, [r, g, b], fuzziness),
            }) * f32::from(a)
                / 255.0
        };
        let value = if self.params.localized && !self.params.sample_points.is_empty() {
            let range = self.params.range_px.clamp(1.0, 500.0);
            let near = self
                .params
                .sample_points
                .iter()
                .map(|p| (p[0] - pos[0]).hypot(p[1] - pos[1]))
                .fold(f32::INFINITY, f32::min);
            value * falloff(near / range)
        } else {
            value
        };
        if self.params.invert { 1.0 - value } else { value }
    }

    fn sampled(&self, rgb: [u8; 3], fuzziness: f32) -> f32 {
        let lab = lab_d50(rgb);
        let matching = |samples: &[[f32; 3]]| {
            samples
                .iter()
                .map(|sample| {
                    let d = ((lab[0] - sample[0]).abs() * 2.55)
                        .max((lab[1] - sample[1]).abs() * 3.0)
                        .max((lab[2] - sample[2]).abs() * 3.0);
                    if fuzziness <= 0.0 { f32::from(d < 0.5) } else { falloff(d / fuzziness) }
                })
                .fold(0.0, f32::max)
        };
        matching(&self.samples) * (1.0 - matching(&self.excludes))
    }
}

fn falloff(t: f32) -> f32 {
    if t <= 0.5 { 1.0 - 2.0 * t * t } else { 2.0 * (1.0 - t).max(0.0).powi(2) }
}

fn lab_d50(rgb: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|byte| {
        let x = f32::from(byte) / 255.0;
        if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
    });
    let x = (0.436_075 * r + 0.385_065 * g + 0.143_080 * b) / 0.964_22;
    let y = 0.222_505 * r + 0.716_879 * g + 0.060_617 * b;
    let z = (0.013_932 * r + 0.097_105 * g + 0.714_173 * b) / 0.825_21;
    let transform = |v: f32| if v > 216.0 / 24_389.0 { v.cbrt() } else { (841.0 / 108.0) * v + 4.0 / 29.0 };
    let [x, y, z] = [x, y, z].map(transform);
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

fn preset_coverage(preset: Preset, rgb: [u8; 3], fuzziness: f32) -> f32 {
    let [r, g, b] = rgb.map(f32::from);
    let light = 0.299 * r + 0.587 * g + 0.114 * b;
    match preset {
        Preset::Highlights => tone(light, 190.0, 255.0, fuzziness),
        Preset::Midtones => tone(light, 65.0, 190.0, fuzziness),
        Preset::Shadows => tone(light, 0.0, 65.0, fuzziness),
        Preset::SkinTones => {
            let cb = 24.0 - 0.168_736 * r - 0.331_264 * g + 0.5 * b;
            let cr = -30.0 + 0.5 * r - 0.418_688 * g - 0.081_312 * b;
            let (sin, cos) = (-40.0f32).to_radians().sin_cos();
            let d = ((cos * cb + sin * cr) / 22.0).hypot((cos * cr - sin * cb) / 14.0);
            tone(d, 0.0, 1.0, fuzziness / 100.0)
                * ((light - 25.0) / 30.0).clamp(0.0, 1.0)
                * ((250.0 - light) / 20.0).clamp(0.0, 1.0)
        }
        _ => hue(preset, [r, g, b]),
    }
}

fn tone(value: f32, low: f32, high: f32, ramp: f32) -> f32 {
    let distance = (low - value).max(value - high).max(0.0);
    (1.0 - distance / ramp.max(1e-3)).clamp(0.0, 1.0)
}

fn hue(preset: Preset, [r, g, b]: [f32; 3]) -> f32 {
    let max = r.max(g).max(b);
    let chroma = max - r.min(g).min(b);
    if chroma <= f32::EPSILON {
        return 0.0;
    }
    let h = 60.0
        * if max == r {
            (g - b) / chroma
        } else if max == g {
            (b - r) / chroma + 2.0
        } else {
            (r - g) / chroma + 4.0
        };
    let center = match preset {
        Preset::Reds => 0.0,
        Preset::Yellows => 60.0,
        Preset::Greens => 120.0,
        Preset::Cyans => 180.0,
        Preset::Blues => 240.0,
        Preset::Magentas => 300.0,
        _ => return 0.0,
    };
    let delta = (h - center).rem_euclid(360.0);
    (1.0 - delta.min(360.0 - delta) / 60.0).max(0.0) * (chroma / 255.0) * (2.0 - max / 255.0)
}

fn proxy_size(size: PixelSize) -> PixelSize {
    let edge = size.width.max(size.height).max(1);
    let width = size.width.saturating_mul(1024) / edge;
    let height = size.height.saturating_mul(1024) / edge;
    PixelSize { width: size.width.min(width.max(1)), height: size.height.min(height.max(1)) }
}

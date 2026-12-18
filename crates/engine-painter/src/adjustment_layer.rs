//! Non-destructive [`AdjustmentData`] for `LayerKind::Adjustment` (`L2`, zero GUI).
//!
//! Evaluated directly during CPU compositing (respecting `LayerMask`, `opacity`,
//! `blend_mode`, and `clip_to_below`) without mutating underlying raster pixels.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::tone::{CurvesChannel, CurvesParams, LevelsChannel, LevelsParams};

/// Non-destructive adjustment parameters attached to `LayerKind::Adjustment`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AdjustmentData {
    BrightnessContrast {
        brightness: f32,
        contrast: f32,
    },
    Levels {
        black_in: f32,
        gamma: f32,
        white_in: f32,
        #[serde(default)]
        black_out: f32,
        #[serde(default = "default_white_out")]
        white_out: f32,
        #[serde(default)]
        red: Option<LevelsChannel>,
        #[serde(default)]
        green: Option<LevelsChannel>,
        #[serde(default)]
        blue: Option<LevelsChannel>,
    },
    HueSaturation {
        hue: f32,
        saturation: f32,
        lightness: f32,
    },
    Curves {
        /// Control points `[input, output]` in `0.0..=1.0` sorted by input.
        points: Vec<[f32; 2]>,
        #[serde(default)]
        pencil: bool,
        #[serde(default)]
        red: Option<CurvesChannel>,
        #[serde(default)]
        green: Option<CurvesChannel>,
        #[serde(default)]
        blue: Option<CurvesChannel>,
    },
    Vibrance {
        vibrance: f32,
        saturation: f32,
        #[serde(default)]
        temperature: f32,
        #[serde(default)]
        tint: f32,
    },
    Exposure {
        exposure: f32,
        offset: f32,
        gamma: f32,
    },
    ColorBalance {
        shadows: [f32; 3],
        midtones: [f32; 3],
        highlights: [f32; 3],
        #[serde(default = "default_true")]
        preserve_luminosity: bool,
    },
    Posterize {
        levels: u32,
    },
    Threshold {
        level: u8,
    },
    BlackAndWhite {
        reds: f32,
        yellows: f32,
        greens: f32,
        cyans: f32,
        blues: f32,
        magentas: f32,
        tint_enabled: bool,
        tint_color: [u8; 3],
    },
    PhotoFilter {
        color: [u8; 3],
        density: f32,
        #[serde(default = "default_true")]
        preserve_luminosity: bool,
    },
    GradientMap {
        shadow_color: [u8; 3],
        highlight_color: [u8; 3],
        reverse: bool,
    },
    ChannelMixer {
        red: [f32; 4],
        green: [f32; 4],
        blue: [f32; 4],
        monochrome: bool,
    },
    ShadowsHighlights {
        shadows: f32,
        highlights: f32,
    },
    /// Non-destructive Krita-style Gaussian Blur filter layer.
    GaussianBlur {
        radius: f32,
    },
    /// Non-destructive Krita-style Unsharp Mask / Sharpen filter layer.
    Sharpen {
        amount: f32,
        radius: f32,
    },
    /// Non-destructive Krita-style Pixelate / Mosaic filter layer.
    Pixelate {
        cell_size: u32,
    },
    Invert,
}

fn default_white_out() -> f32 {
    255.0
}

fn default_true() -> bool {
    true
}

impl AdjustmentData {
    /// Creates default adjustment parameters from a canonical kind key.
    pub fn default_for_kind(kind: &str) -> Option<Self> {
        match kind.trim().to_ascii_lowercase().as_str() {
            "brightness_contrast" | "brightness" | "bc" => {
                Some(Self::BrightnessContrast { brightness: 0.0, contrast: 0.0 })
            }
            "levels" => Some(Self::Levels {
                black_in: 0.0,
                gamma: 1.0,
                white_in: 255.0,
                black_out: 0.0,
                white_out: 255.0,
                red: None,
                green: None,
                blue: None,
            }),
            "hue_saturation" | "hsl" | "hue" => Some(Self::HueSaturation { hue: 0.0, saturation: 0.0, lightness: 0.0 }),
            "curves" | "curve" => Some(Self::Curves {
                points: vec![[0.0, 0.0], [1.0, 1.0]],
                pencil: false,
                red: None,
                green: None,
                blue: None,
            }),
            "vibrance" => Some(Self::Vibrance { vibrance: 0.0, saturation: 0.0, temperature: 0.0, tint: 0.0 }),
            "exposure" => Some(Self::Exposure { exposure: 0.0, offset: 0.0, gamma: 1.0 }),
            "color_balance" | "colorbalance" => Some(Self::ColorBalance {
                shadows: [0.0; 3],
                midtones: [0.0; 3],
                highlights: [0.0; 3],
                preserve_luminosity: true,
            }),
            "posterize" => Some(Self::Posterize { levels: 4 }),
            "threshold" => Some(Self::Threshold { level: 128 }),
            "black_and_white" | "bw" => Some(Self::BlackAndWhite {
                reds: 40.0,
                yellows: 60.0,
                greens: 40.0,
                cyans: 60.0,
                blues: 20.0,
                magentas: 80.0,
                tint_enabled: false,
                tint_color: [225, 200, 160],
            }),
            "photo_filter" => {
                Some(Self::PhotoFilter { color: [236, 138, 0], density: 25.0, preserve_luminosity: true })
            }
            "gradient_map" => {
                Some(Self::GradientMap { shadow_color: [0, 0, 0], highlight_color: [255, 255, 255], reverse: false })
            }
            "channel_mixer" => Some(Self::ChannelMixer {
                red: [100.0, 0.0, 0.0, 0.0],
                green: [0.0, 100.0, 0.0, 0.0],
                blue: [0.0, 0.0, 100.0, 0.0],
                monochrome: false,
            }),
            "shadows_highlights" => Some(Self::ShadowsHighlights { shadows: 35.0, highlights: 0.0 }),
            "gaussian_blur" | "blur" => Some(Self::GaussianBlur { radius: 4.0 }),
            "sharpen" | "unsharp_mask" => Some(Self::Sharpen { amount: 100.0, radius: 2.0 }),
            "pixelate" | "mosaic" => Some(Self::Pixelate { cell_size: 12 }),
            "invert" => Some(Self::Invert),
            _ => None,
        }
    }

    pub const fn kind_key(&self) -> &'static str {
        match self {
            Self::BrightnessContrast { .. } => "brightness_contrast",
            Self::Levels { .. } => "levels",
            Self::HueSaturation { .. } => "hue_saturation",
            Self::Curves { .. } => "curves",
            Self::Vibrance { .. } => "vibrance",
            Self::Exposure { .. } => "exposure",
            Self::ColorBalance { .. } => "color_balance",
            Self::Posterize { .. } => "posterize",
            Self::Threshold { .. } => "threshold",
            Self::BlackAndWhite { .. } => "black_and_white",
            Self::PhotoFilter { .. } => "photo_filter",
            Self::GradientMap { .. } => "gradient_map",
            Self::ChannelMixer { .. } => "channel_mixer",
            Self::ShadowsHighlights { .. } => "shadows_highlights",
            Self::GaussianBlur { .. } => "gaussian_blur",
            Self::Sharpen { .. } => "sharpen",
            Self::Pixelate { .. } => "pixelate",
            Self::Invert => "invert",
        }
    }

    pub const fn default_layer_name(&self) -> &'static str {
        match self {
            Self::BrightnessContrast { .. } => "Brightness/Contrast",
            Self::Levels { .. } => "Levels",
            Self::HueSaturation { .. } => "Hue/Saturation",
            Self::Curves { .. } => "Curves",
            Self::Vibrance { .. } => "Vibrance",
            Self::Exposure { .. } => "Exposure",
            Self::ColorBalance { .. } => "Color Balance",
            Self::Posterize { .. } => "Posterize",
            Self::Threshold { .. } => "Threshold",
            Self::BlackAndWhite { .. } => "Black & White",
            Self::PhotoFilter { .. } => "Photo Filter",
            Self::GradientMap { .. } => "Gradient Map",
            Self::ChannelMixer { .. } => "Channel Mixer",
            Self::ShadowsHighlights { .. } => "Shadows/Highlights",
            Self::GaussianBlur { .. } => "Gaussian Blur",
            Self::Sharpen { .. } => "Sharpen",
            Self::Pixelate { .. } => "Pixelate",
            Self::Invert => "Invert",
        }
    }

    /// Patches fields from a JSON command payload (`args`), clamping to valid ranges.
    pub fn patch_from_json(&mut self, args: &Value) {
        match self {
            Self::BrightnessContrast { brightness, contrast } => {
                if let Some(v) = args.get("brightness").and_then(Value::as_f64) {
                    *brightness = (v as f32).clamp(-100.0, 100.0);
                }
                if let Some(v) = args.get("contrast").and_then(Value::as_f64) {
                    *contrast = (v as f32).clamp(-100.0, 100.0);
                }
            }
            Self::Levels { black_in, gamma, white_in, black_out, white_out, red, green, blue } => {
                patch_levels_from_json(args, black_in, gamma, white_in, black_out, white_out, red, green, blue);
            }
            Self::HueSaturation { hue, saturation, lightness } => {
                if let Some(v) = args.get("hue").and_then(Value::as_f64) {
                    *hue = (v as f32).clamp(-180.0, 180.0);
                }
                if let Some(v) = args.get("saturation").and_then(Value::as_f64) {
                    *saturation = (v as f32).clamp(-100.0, 100.0);
                }
                if let Some(v) = args.get("lightness").and_then(Value::as_f64) {
                    *lightness = (v as f32).clamp(-100.0, 100.0);
                }
            }
            Self::Curves { points, pencil, red, green, blue } => {
                patch_curves_from_json(args, points, pencil, red, green, blue);
            }
            Self::Vibrance { vibrance, saturation, temperature, tint } => {
                if let Some(v) = args.get("vibrance").and_then(Value::as_f64) {
                    *vibrance = (v as f32).clamp(-100.0, 100.0);
                }
                if let Some(v) = args.get("saturation").and_then(Value::as_f64) {
                    *saturation = (v as f32).clamp(-100.0, 100.0);
                }
                if let Some(v) = args.get("temperature").and_then(Value::as_f64) {
                    *temperature = (v as f32).clamp(-100.0, 100.0);
                }
                if let Some(v) = args.get("tint").and_then(Value::as_f64) {
                    *tint = (v as f32).clamp(-100.0, 100.0);
                }
            }
            Self::Exposure { exposure, offset, gamma } => {
                if let Some(v) = args.get("exposure").and_then(Value::as_f64) {
                    *exposure = (v as f32).clamp(-20.0, 20.0);
                }
                if let Some(v) = args.get("offset").and_then(Value::as_f64) {
                    *offset = (v as f32).clamp(-0.5, 0.5);
                }
                if let Some(v) = args.get("gamma").and_then(Value::as_f64) {
                    *gamma = (v as f32).clamp(0.01, 9.99);
                }
            }
            Self::ColorBalance { shadows, midtones, highlights, preserve_luminosity } => {
                patch_triple(args, "shadows_r", "shadows_g", "shadows_b", shadows);
                patch_triple(args, "midtones_r", "midtones_g", "midtones_b", midtones);
                patch_triple(args, "highlights_r", "highlights_g", "highlights_b", highlights);
                if let Some(v) = args.get("preserve_luminosity").and_then(Value::as_bool) {
                    *preserve_luminosity = v;
                }
            }
            Self::Posterize { levels } => {
                if let Some(v) = args.get("levels").and_then(Value::as_f64) {
                    *levels = (v.round() as u32).clamp(2, 255);
                }
            }
            Self::Threshold { level } => {
                if let Some(v) = args.get("level").and_then(Value::as_f64) {
                    *level = (v.round() as i32).clamp(1, 255) as u8;
                }
            }
            Self::BlackAndWhite { .. }
            | Self::PhotoFilter { .. }
            | Self::GradientMap { .. }
            | Self::ChannelMixer { .. }
            | Self::ShadowsHighlights { .. }
            | Self::GaussianBlur { .. }
            | Self::Sharpen { .. }
            | Self::Pixelate { .. } => self.patch_extended_from_json(args),
            Self::Invert => {}
        }
    }

    fn patch_extended_from_json(&mut self, args: &Value) {
        let patch_f = |key: &str, min: f32, max: f32, dst: &mut f32| {
            if let Some(v) = args.get(key).and_then(Value::as_f64) {
                *dst = (v as f32).clamp(min, max);
            }
        };
        match self {
            Self::BlackAndWhite { reds, yellows, greens, cyans, blues, magentas, tint_enabled, tint_color } => {
                patch_f("reds", -200.0, 300.0, reds);
                patch_f("yellows", -200.0, 300.0, yellows);
                patch_f("greens", -200.0, 300.0, greens);
                patch_f("cyans", -200.0, 300.0, cyans);
                patch_f("blues", -200.0, 300.0, blues);
                patch_f("magentas", -200.0, 300.0, magentas);
                if let Some(v) = args.get("tint_enabled").and_then(Value::as_bool) {
                    *tint_enabled = v;
                }
                if let Some(c) = args.get("tint_color").and_then(crate::paint_handlers::parse_rgba) {
                    *tint_color = [c.r, c.g, c.b];
                }
            }
            Self::PhotoFilter { color, density, preserve_luminosity } => {
                if let Some(preset) = args.get("preset").and_then(Value::as_str) {
                    *color = match preset {
                        "cooling_80" => [0, 109, 255],
                        "sepia" => [172, 122, 51],
                        "underwater" => [0, 194, 177],
                        "red" => [234, 26, 26],
                        "emerald" => [0, 141, 0],
                        _ => [236, 138, 0], // warming_85
                    };
                }
                if let Some(c) = args.get("color").and_then(crate::paint_handlers::parse_rgba) {
                    *color = [c.r, c.g, c.b];
                }
                patch_f("density", 0.0, 100.0, density);
                if let Some(v) = args.get("preserve_luminosity").and_then(Value::as_bool) {
                    *preserve_luminosity = v;
                }
            }
            Self::GradientMap { shadow_color, highlight_color, reverse } => {
                if let Some(preset) = args.get("preset").and_then(Value::as_str) {
                    let (sh, hi) = match preset {
                        "sepia" => ([44, 26, 12], [242, 224, 186]),
                        "sunset" => ([38, 12, 74], [255, 190, 92]),
                        "ocean" => ([8, 32, 64], [140, 238, 255]),
                        "violet" => ([32, 10, 56], [255, 130, 210]),
                        _ => ([0, 0, 0], [255, 255, 255]), // bw
                    };
                    *shadow_color = sh;
                    *highlight_color = hi;
                }
                if let Some(c) = args.get("shadow_color").and_then(crate::paint_handlers::parse_rgba) {
                    *shadow_color = [c.r, c.g, c.b];
                }
                if let Some(c) = args.get("highlight_color").and_then(crate::paint_handlers::parse_rgba) {
                    *highlight_color = [c.r, c.g, c.b];
                }
                if let Some(v) = args.get("reverse").and_then(Value::as_bool) {
                    *reverse = v;
                }
            }
            Self::ChannelMixer { red, green, blue, monochrome } => {
                patch_f("red_r", -200.0, 200.0, &mut red[0]);
                patch_f("red_g", -200.0, 200.0, &mut red[1]);
                patch_f("red_b", -200.0, 200.0, &mut red[2]);
                patch_f("green_g", -200.0, 200.0, &mut green[1]);
                patch_f("blue_b", -200.0, 200.0, &mut blue[2]);
                if let Some(v) = args.get("monochrome").and_then(Value::as_bool) {
                    *monochrome = v;
                }
            }
            Self::ShadowsHighlights { shadows, highlights } => {
                patch_f("shadows", 0.0, 100.0, shadows);
                patch_f("highlights", 0.0, 100.0, highlights);
            }
            Self::GaussianBlur { radius } => {
                patch_f("radius", 0.0, 64.0, radius);
            }
            Self::Sharpen { amount, radius } => {
                patch_f("amount", 0.0, 300.0, amount);
                patch_f("radius", 0.2, 16.0, radius);
            }
            Self::Pixelate { cell_size } => {
                if let Some(v) = args.get("cell_size").and_then(Value::as_f64) {
                    *cell_size = (v.round() as u32).clamp(2, 128);
                }
            }
            _ => {}
        }
    }

    /// Compiles this adjustment into a fast per-pixel evaluator (`LUT` or `HSL`).
    pub fn compile(&self) -> CompiledAdjustment {
        match self {
            Self::BrightnessContrast { brightness, contrast } => {
                let b = (brightness.clamp(-100.0, 100.0) / 100.0) * 128.0;
                let c_val = contrast.clamp(-100.0, 100.0) * 2.55;
                let factor = (259.0 * (c_val + 255.0)) / (255.0 * (259.0 - c_val)).max(0.001);
                let mut lut = [0u8; 256];
                for (i, slot) in lut.iter_mut().enumerate() {
                    *slot = clamp_u8(factor * (i as f32 + b - 128.0) + 128.0);
                }
                CompiledAdjustment::Lut(Box::new(lut))
            }
            Self::Levels { black_in, gamma, white_in, black_out, white_out, red, green, blue } => {
                let params = LevelsParams {
                    master: LevelsChannel {
                        in_black: *black_in,
                        gamma: *gamma,
                        in_white: *white_in,
                        out_black: *black_out,
                        out_white: *white_out,
                    },
                    red: red.unwrap_or_default(),
                    green: green.unwrap_or_default(),
                    blue: blue.unwrap_or_default(),
                };
                CompiledAdjustment::LutRgb(Box::new(params.compile_rgb_luts()))
            }
            Self::HueSaturation { hue, saturation, lightness } => CompiledAdjustment::Hsl {
                h_shift: hue.clamp(-180.0, 180.0),
                s_delta: saturation.clamp(-100.0, 100.0) / 100.0,
                l_delta: lightness.clamp(-100.0, 100.0) / 100.0,
            },
            Self::Curves { points, pencil, red, green, blue } => {
                let params = CurvesParams {
                    master: CurvesChannel { points: points.clone(), pencil: *pencil },
                    red: red.clone().unwrap_or_default(),
                    green: green.clone().unwrap_or_default(),
                    blue: blue.clone().unwrap_or_default(),
                };
                CompiledAdjustment::LutRgb(Box::new(params.compile_rgb_luts()))
            }
            Self::Vibrance { vibrance, saturation, temperature, tint } => CompiledAdjustment::Vibrance {
                vibrance: *vibrance,
                saturation: *saturation,
                temperature: *temperature,
                tint: *tint,
            },
            Self::Exposure { exposure, offset, gamma } => {
                CompiledAdjustment::Lut(Box::new(crate::adjustments::exposure_lut(*exposure, *offset, *gamma)))
            }
            Self::ColorBalance { shadows, midtones, highlights, preserve_luminosity } => {
                CompiledAdjustment::LutRgb(Box::new(crate::adjustments::color_balance_luts(
                    *shadows,
                    *midtones,
                    *highlights,
                    *preserve_luminosity,
                )))
            }
            Self::Posterize { levels } => CompiledAdjustment::Lut(Box::new(crate::adjustments::posterize_lut(*levels))),
            Self::Threshold { level } => CompiledAdjustment::Threshold { level: *level },
            Self::BlackAndWhite { reds, yellows, greens, cyans, blues, magentas, tint_enabled, tint_color } => {
                CompiledAdjustment::BlackAndWhite(crate::adjustments_pack::BlackWhiteParams {
                    reds: *reds,
                    yellows: *yellows,
                    greens: *greens,
                    cyans: *cyans,
                    blues: *blues,
                    magentas: *magentas,
                    tint_enabled: *tint_enabled,
                    tint_color: *tint_color,
                })
            }
            Self::PhotoFilter { color, density, preserve_luminosity } => CompiledAdjustment::PhotoFilter {
                color: *color,
                density: *density,
                preserve_luminosity: *preserve_luminosity,
            },
            Self::GradientMap { shadow_color, highlight_color, reverse } => CompiledAdjustment::GradientMap {
                shadow_color: *shadow_color,
                highlight_color: *highlight_color,
                reverse: *reverse,
            },
            Self::ChannelMixer { red, green, blue, monochrome } => {
                CompiledAdjustment::ChannelMixer(crate::adjustments_pack::ChannelMixerParams {
                    red: *red,
                    green: *green,
                    blue: *blue,
                    monochrome: *monochrome,
                })
            }
            Self::ShadowsHighlights { shadows, highlights } => {
                CompiledAdjustment::ShadowsHighlights { shadows: *shadows, highlights: *highlights }
            }
            Self::GaussianBlur { .. } | Self::Sharpen { .. } | Self::Pixelate { .. } => CompiledAdjustment::Identity,
            Self::Invert => {
                let mut lut = [0u8; 256];
                for (i, slot) in lut.iter_mut().enumerate() {
                    *slot = (255 - i) as u8;
                }
                CompiledAdjustment::Lut(Box::new(lut))
            }
        }
    }
}

/// Precompiled evaluator for fast compositing loops.
#[derive(Clone, Debug)]
pub enum CompiledAdjustment {
    Lut(Box<[u8; 256]>),
    LutRgb(Box<[[u8; 256]; 3]>),
    Hsl { h_shift: f32, s_delta: f32, l_delta: f32 },
    Vibrance { vibrance: f32, saturation: f32, temperature: f32, tint: f32 },
    Threshold { level: u8 },
    BlackAndWhite(crate::adjustments_pack::BlackWhiteParams),
    PhotoFilter { color: [u8; 3], density: f32, preserve_luminosity: bool },
    GradientMap { shadow_color: [u8; 3], highlight_color: [u8; 3], reverse: bool },
    ChannelMixer(crate::adjustments_pack::ChannelMixerParams),
    ShadowsHighlights { shadows: f32, highlights: f32 },
    Identity,
}

impl CompiledAdjustment {
    #[inline]
    pub fn eval_pixel(&self, px: [u8; 4]) -> [u8; 4] {
        match self {
            Self::Lut(lut) => [lut[px[0] as usize], lut[px[1] as usize], lut[px[2] as usize], px[3]],
            Self::Identity => px,
            Self::LutRgb(luts) => [luts[0][px[0] as usize], luts[1][px[1] as usize], luts[2][px[2] as usize], px[3]],
            Self::Hsl { h_shift, s_delta, l_delta } => {
                let (mut h, mut s, mut l) = rgb_to_hsl(px[0], px[1], px[2]);
                h = (h + *h_shift).rem_euclid(360.0);
                s = if *s_delta >= 0.0 {
                    (s + (1.0 - s) * *s_delta).clamp(0.0, 1.0)
                } else {
                    (s * (1.0 + *s_delta)).clamp(0.0, 1.0)
                };
                l = if *l_delta >= 0.0 {
                    (l + (1.0 - l) * *l_delta).clamp(0.0, 1.0)
                } else {
                    (l * (1.0 + *l_delta)).clamp(0.0, 1.0)
                };
                let [r, g, b] = hsl_to_rgb(h, s, l);
                [r, g, b, px[3]]
            }
            Self::Vibrance { vibrance, saturation, temperature, tint } => {
                crate::adjustments::vibrance_pixel(px, *vibrance, *saturation, *temperature, *tint)
            }
            Self::Threshold { level } => crate::adjustments::threshold_pixel(px, *level),
            Self::BlackAndWhite(p) => crate::adjustments_pack::black_and_white_pixel(px, *p),
            Self::PhotoFilter { color, density, preserve_luminosity } => {
                crate::adjustments_pack::photo_filter_pixel(px, *color, *density, *preserve_luminosity)
            }
            Self::GradientMap { shadow_color, highlight_color, reverse } => {
                crate::adjustments_pack::gradient_map_pixel(px, *shadow_color, *highlight_color, *reverse)
            }
            Self::ChannelMixer(p) => crate::adjustments_pack::channel_mixer_pixel(px, *p),
            Self::ShadowsHighlights { shadows, highlights } => {
                crate::adjustments_pack::shadows_highlights_pixel(px, *shadows, *highlights)
            }
        }
    }
}

fn patch_triple(args: &Value, kr: &str, kg: &str, kb: &str, out: &mut [f32; 3]) {
    if let Some(v) = args.get(kr).and_then(Value::as_f64) {
        out[0] = (v as f32).clamp(-100.0, 100.0);
    }
    if let Some(v) = args.get(kg).and_then(Value::as_f64) {
        out[1] = (v as f32).clamp(-100.0, 100.0);
    }
    if let Some(v) = args.get(kb).and_then(Value::as_f64) {
        out[2] = (v as f32).clamp(-100.0, 100.0);
    }
}

#[allow(clippy::too_many_arguments)]
fn patch_levels_from_json(
    args: &Value,
    black_in: &mut f32,
    gamma: &mut f32,
    white_in: &mut f32,
    black_out: &mut f32,
    white_out: &mut f32,
    red: &mut Option<LevelsChannel>,
    green: &mut Option<LevelsChannel>,
    blue: &mut Option<LevelsChannel>,
) {
    if let Some(m) = args.get("master") {
        let c = LevelsChannel::from_json(m);
        *black_in = c.in_black;
        *gamma = c.gamma;
        *white_in = c.in_white;
        *black_out = c.out_black;
        *white_out = c.out_white;
    }
    if let Some(v) = args.get("black_in").or_else(|| args.get("in_black")).and_then(Value::as_f64) {
        *black_in = (v as f32).clamp(0.0, 253.0);
    }
    if let Some(v) = args.get("gamma").and_then(Value::as_f64) {
        *gamma = (v as f32).clamp(0.1, 9.99);
    }
    if let Some(v) = args.get("white_in").or_else(|| args.get("in_white")).and_then(Value::as_f64) {
        *white_in = (v as f32).clamp((*black_in + 2.0).min(255.0), 255.0);
    }
    if let Some(v) = args.get("black_out").or_else(|| args.get("out_black")).and_then(Value::as_f64) {
        *black_out = (v as f32).clamp(0.0, 255.0);
    }
    if let Some(v) = args.get("white_out").or_else(|| args.get("out_white")).and_then(Value::as_f64) {
        *white_out = (v as f32).clamp(0.0, 255.0);
    }
    if let Some(r) = args.get("red").or_else(|| args.get("r")) {
        *red = Some(LevelsChannel::from_json(r));
    }
    if let Some(g) = args.get("green").or_else(|| args.get("g")) {
        *green = Some(LevelsChannel::from_json(g));
    }
    if let Some(b) = args.get("blue").or_else(|| args.get("b")) {
        *blue = Some(LevelsChannel::from_json(b));
    }
}

fn patch_curves_from_json(
    args: &Value,
    points: &mut Vec<[f32; 2]>,
    pencil: &mut bool,
    red: &mut Option<CurvesChannel>,
    green: &mut Option<CurvesChannel>,
    blue: &mut Option<CurvesChannel>,
) {
    if let Some(m) = args.get("master") {
        let ch = CurvesChannel::from_json(m);
        *points = ch.points;
        *pencil = ch.pencil;
    }
    if let Some(arr) = args.get("points").and_then(Value::as_array) {
        *points = CurvesChannel::from_json(&Value::Array(arr.clone())).points;
    }
    if let Some(p) = args.get("pencil").and_then(Value::as_bool) {
        *pencil = p;
    }
    if let Some(r) = args.get("red").or_else(|| args.get("r")) {
        *red = Some(CurvesChannel::from_json(r));
    }
    if let Some(g) = args.get("green").or_else(|| args.get("g")) {
        *green = Some(CurvesChannel::from_json(g));
    }
    if let Some(b) = args.get("blue").or_else(|| args.get("b")) {
        *blue = Some(CurvesChannel::from_json(b));
    }
    if let Some(v) = args.get("shadows").and_then(Value::as_f64) {
        ensure_three_point_curve(points);
        if let Some(p) = points.first_mut() {
            p[1] = (v as f32).clamp(0.0, 1.0);
        }
    }
    if let Some(v) = args.get("midtones").and_then(Value::as_f64) {
        ensure_three_point_curve(points);
        if let Some(p) = points.get_mut(1) {
            p[1] = (v as f32).clamp(0.0, 1.0);
        }
    }
    if let Some(v) = args.get("highlights").and_then(Value::as_f64) {
        ensure_three_point_curve(points);
        if let Some(p) = points.last_mut() {
            p[1] = (v as f32).clamp(0.0, 1.0);
        }
    }
}

fn ensure_three_point_curve(points: &mut Vec<[f32; 2]>) {
    if points.len() < 3 {
        let p0 = points.first().copied().unwrap_or([0.0, 0.0]);
        let p2 = points.last().copied().unwrap_or([1.0, 1.0]);
        *points = vec![p0, [0.5, 0.5], p2];
    }
}

/// Evaluates sorted curve control points into a 256-entry LUT using smooth Fritsch-Carlson monotonic cubic Hermite.
pub fn build_curve_lut(points: &[[f32; 2]]) -> [u8; 256] {
    let mut pts: Vec<[f32; 2]> = points.iter().copied().filter(|p| p[0].is_finite() && p[1].is_finite()).collect();
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]));
    // Deduplicate identical x values
    pts.dedup_by(|b, a| (b[0] - a[0]).abs() < 1e-5);
    let mut lut = [0u8; 256];
    if pts.len() < 2 {
        for (i, slot) in lut.iter_mut().enumerate() {
            *slot = i as u8;
        }
        return lut;
    }

    let n = pts.len();
    let mut dx = vec![0.0f32; n - 1];
    let mut secant = vec![0.0f32; n - 1];
    for i in 0..n - 1 {
        dx[i] = (pts[i + 1][0] - pts[i][0]).max(1e-5);
        secant[i] = (pts[i + 1][1] - pts[i][1]) / dx[i];
    }
    let mut m = vec![0.0f32; n];
    m[0] = secant[0];
    m[n - 1] = secant[n - 2];
    for i in 1..n - 1 {
        if secant[i - 1] * secant[i] <= 0.0 {
            m[i] = 0.0;
        } else {
            m[i] = 0.5 * (secant[i - 1] + secant[i]);
        }
    }
    for i in 0..n - 1 {
        if secant[i].abs() < 1e-6 {
            m[i] = 0.0;
            m[i + 1] = 0.0;
        } else {
            let a = m[i] / secant[i];
            let b = m[i + 1] / secant[i];
            let h = (a * a + b * b).sqrt();
            if h > 3.0 {
                let t = 3.0 / h;
                m[i] = t * a * secant[i];
                m[i + 1] = t * b * secant[i];
            }
        }
    }

    for (k, slot) in lut.iter_mut().enumerate() {
        let x = k as f32 / 255.0;
        let y = if x <= pts[0][0] {
            pts[0][1]
        } else if x >= pts[n - 1][0] {
            pts[n - 1][1]
        } else {
            let seg = pts.partition_point(|p| p[0] <= x).saturating_sub(1).min(n - 2);
            let h = dx[seg];
            let t = ((x - pts[seg][0]) / h).clamp(0.0, 1.0);
            let t2 = t * t;
            let t3 = t2 * t;
            let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
            let h10 = t3 - 2.0 * t2 + t;
            let h01 = -2.0 * t3 + 3.0 * t2;
            let h11 = t3 - t2;
            h00 * pts[seg][1] + h10 * h * m[seg] + h01 * pts[seg + 1][1] + h11 * h * m[seg + 1]
        };
        *slot = clamp_u8(y * 255.0);
    }
    lut
}

fn clamp_u8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let rf = f32::from(r) / 255.0;
    let gf = f32::from(g) / 255.0;
    let bf = f32::from(b) / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = 0.5 * (max + min);
    let d = max - min;
    if d <= 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if (max - rf).abs() <= 1e-6 {
        ((gf - bf) / d + if gf < bf { 6.0 } else { 0.0 }) * 60.0
    } else if (max - gf).abs() <= 1e-6 {
        ((bf - rf) / d + 2.0) * 60.0
    } else {
        ((rf - gf) / d + 4.0) * 60.0
    };
    (h.rem_euclid(360.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [u8; 3] {
    if s <= 1e-6 {
        let y = clamp_u8(l * 255.0);
        return [y, y, y];
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let hk = h / 360.0;
    let conv = |t_raw: f32| -> u8 {
        let t = t_raw.rem_euclid(1.0);
        let c = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        clamp_u8(c * 255.0)
    };
    [conv(hk + 1.0 / 3.0), conv(hk), conv(hk - 1.0 / 3.0)]
}

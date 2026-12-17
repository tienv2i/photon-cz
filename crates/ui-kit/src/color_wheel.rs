//! Pure Krita-style HSV Color Wheel & Gamut Mask presets (`L4`, zero GUI).

use serde::{Deserialize, Serialize};

/// Sidebar color selector presentation mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorSelectorMode {
    #[default]
    Wheel,
    Box,
}

impl ColorSelectorMode {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Wheel => "wheel",
            Self::Box => "box",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "wheel" | "ring" => Some(Self::Wheel),
            "box" | "square" => Some(Self::Box),
            _ => None,
        }
    }
}

/// Krita-inspired artistic Gamut Mask presets restricting or guiding active hue ranges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GamutMaskPreset {
    #[default]
    None,
    /// Warm key (orange-gold ~30°) + cool shadows (teal-blue ~205°) + subtle accent (~320°).
    AtmosphericTriad,
    /// High-contrast complementary pair (orange ~28° + cyan-blue ~208°).
    Complementary,
    /// Broad warm-vs-cool split (reds/yellows + blues).
    WarmCool,
    /// Tight harmonious warm-to-green analogous arc (15°..105°).
    Analogous,
}

impl GamutMaskPreset {
    pub const ALL: &'static [Self] =
        &[Self::None, Self::AtmosphericTriad, Self::Complementary, Self::WarmCool, Self::Analogous];

    pub const fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::AtmosphericTriad => "atmospheric_triad",
            Self::Complementary => "complementary",
            Self::WarmCool => "warm_cool",
            Self::Analogous => "analogous",
        }
    }

    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::None => "painter.colors.gamut.none",
            Self::AtmosphericTriad => "painter.colors.gamut.atmospheric_triad",
            Self::Complementary => "painter.colors.gamut.complementary",
            Self::WarmCool => "painter.colors.gamut.warm_cool",
            Self::Analogous => "painter.colors.gamut.analogous",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "none" | "off" => Some(Self::None),
            "atmospheric_triad" | "triad" => Some(Self::AtmosphericTriad),
            "complementary" | "comp" => Some(Self::Complementary),
            "warm_cool" | "warmcool" => Some(Self::WarmCool),
            "analogous" => Some(Self::Analogous),
            _ => None,
        }
    }

    /// Returns `(center_deg, half_width_deg)` arcs allowed by this gamut mask.
    pub const fn hue_arcs(self) -> &'static [(f32, f32)] {
        match self {
            Self::None => &[],
            Self::AtmosphericTriad => &[(32.0, 22.0), (205.0, 24.0), (320.0, 16.0)],
            Self::Complementary => &[(28.0, 24.0), (208.0, 24.0)],
            Self::WarmCool => &[(30.0, 38.0), (215.0, 35.0)],
            Self::Analogous => &[(60.0, 45.0)],
        }
    }

    /// Returns `true` when `hue_deg` falls inside the active gamut mask (always `true` for `None`).
    pub fn allows_hue(self, hue_deg: f32) -> bool {
        let arcs = self.hue_arcs();
        if arcs.is_empty() {
            return true;
        }
        let h = hue_deg.rem_euclid(360.0);
        arcs.iter().any(|&(center, half)| angular_distance_deg(h, center) <= half)
    }

    /// Clamps `hue_deg` onto the nearest boundary of the active gamut mask (identity for `None`).
    pub fn clamp_hue(self, hue_deg: f32) -> f32 {
        let h = hue_deg.rem_euclid(360.0);
        if self.allows_hue(h) {
            return h;
        }
        let mut best_hue = h;
        let mut best_dist = f32::INFINITY;
        for &(center, half) in self.hue_arcs() {
            let lo = (center - half).rem_euclid(360.0);
            let hi = (center + half).rem_euclid(360.0);
            for cand in [lo, hi] {
                let d = angular_distance_deg(h, cand);
                if d < best_dist {
                    best_dist = d;
                    best_hue = cand;
                }
            }
        }
        best_hue
    }
}

/// Shortest unsigned angular distance in degrees (`0.0..=180.0`).
#[inline]
pub fn angular_distance_deg(a: f32, b: f32) -> f32 {
    let diff = (a - b).rem_euclid(360.0);
    diff.min(360.0 - diff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn none_mask_allows_all_hues() {
        for deg in (0..360).step_by(15) {
            let h = deg as f32;
            assert!(GamutMaskPreset::None.allows_hue(h));
            assert!((GamutMaskPreset::None.clamp_hue(h) - h).abs() < 1e-4);
        }
    }

    #[test]
    fn complementary_mask_allows_arcs_and_clamps_outside_hues() {
        let mask = GamutMaskPreset::Complementary;
        assert!(mask.allows_hue(28.0));
        assert!(mask.allows_hue(208.0));
        assert!(!mask.allows_hue(120.0));
        let clamped = mask.clamp_hue(120.0);
        assert!(mask.allows_hue(clamped), "clamped hue {clamped} must be inside mask");
    }

    #[test]
    fn preset_round_trips_ids() {
        for &p in GamutMaskPreset::ALL {
            assert_eq!(GamutMaskPreset::from_id(p.id()), Some(p));
        }
        assert_eq!(ColorSelectorMode::from_id("wheel"), Some(ColorSelectorMode::Wheel));
        assert_eq!(ColorSelectorMode::from_id("box"), Some(ColorSelectorMode::Box));
    }
}

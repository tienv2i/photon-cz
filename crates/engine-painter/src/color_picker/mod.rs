//! Color Picker engine core (`L2`, zero GUI): native model values, web-safe snapping, gamut checks.

pub mod convert;
pub mod fields;
pub mod handlers;
pub mod i18n;
pub mod model;
pub mod tool;

pub use model::{
    ColorModelId, MAX_RECENT_COLORS, ModelValues, is_web_safe, remember_recent, web_safe_channel, web_safe_snap,
};

#[cfg(test)]
mod dialog_tests;
#[cfg(test)]
mod interaction_tests;
pub mod preview;
#[cfg(test)]
mod preview_tests;
#[cfg(test)]
mod swatch_tests;
#[cfg(test)]
mod tests;

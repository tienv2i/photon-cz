//! Headless image viewer state, commands, export/print, and trash handlers (`L2`, zero GUI).

mod controls;
mod export;
mod handlers;
pub mod i18n;
mod state;
mod trash;

use photon_cz_engine_core::registry::Install;

pub use controls::install_viewer_controls;
pub use export::{compute_startup_window_size, resolve_startup_path};
pub use handlers::{enable_async_decode, enable_async_decode_with, viewer_table};
pub use photon_cz_codecs::{
    DecodeBudget, DecodedImageData, EDGE_NAV_ZONE_WIDTH, MipLevel, PaddedTileRgba, SUPPORTED_IMAGE_MIME_TYPES,
    TILE_CONTENT_PX, TILE_GUARD_PX, TILE_SIZE_PX, build_mip_pyramid, choose_lod, compute_edge_nav_overlap,
    decode_file_with_budget, detect_mime_type, extract_padded_tile_rgba8, mime_from_extension,
};
pub use state::{AsyncDecodeHook, LoadStatus, LoadedImage, PlaylistEntry, ViewerState};

/// Registers the `ViewerState` slot, viewer commands, controls, and i18n catalog entries.
pub fn register(install: &mut Install) {
    install.add_slot::<ViewerState>();
    install.add_slot::<AsyncDecodeHook>();
    install.add_table(viewer_table());
    install.add_init(install_viewer_controls);
}

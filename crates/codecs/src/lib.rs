//! Shared image decoding, streaming overview, EXIF, MIME sniffing, thumbnail worker, and encoding (`L1`, zero GUI).
//!
//! Used by both `L2` domain engines (`engine-viewer`, future `engine-editor`) and `L5` GUI tile/thumbnail caches.

pub mod abr;
pub mod brush;
pub mod decode;
pub mod encode;
pub mod exif;
pub mod icns;
pub mod mime;
pub mod stream;
pub mod thumbnail;

pub use abr::parse_abr_sample;
pub use brush::{load_stamp_image, parse_gbr, parse_gih_cell};
pub use decode::{
    DecodeBudget, DecodedImageData, EDGE_NAV_ZONE_WIDTH, ImportedRgbaImage, MipLevel, PaddedTileRgba, TILE_CONTENT_PX,
    TILE_GUARD_PX, TILE_SIZE_PX, build_mip_pyramid, choose_lod, compute_edge_nav_overlap,
    decode_dynamic_image_from_path, decode_file_with_budget, decode_png_rgba8, decode_rgba8_for_import,
    downsample_2x_region, downsample_2x_rgba8, extract_padded_tile_rgba8, load_stamp_png, probe_image_dimensions,
};
pub use encode::{
    EXPORT_FORMATS, encode_png_grayscale8, encode_png_rgba16, encode_rgba_image, rotate_and_encode_rgba,
    rotate_rgba_quadrant, save_rgba8_png,
};
pub use icns::decode_icns_from_bytes;
pub use mime::{SUPPORTED_IMAGE_MIME_TYPES, detect_mime_type, mime_from_extension};
pub use stream::{OverviewAccumulator, stream_file_overview};
pub use thumbnail::{LoadedThumbnail, ThumbEvent, ThumbnailCoordinator, decode_thumbnail_rgba8};

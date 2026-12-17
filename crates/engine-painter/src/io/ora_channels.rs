use std::io::{self, Write};

use image::{ImageEncoder, ImageFormat, ImageReader, Limits, codecs::png::PngEncoder};
use photon_painter_engine_core::{EngineError, Result};
use photon_painter_engine_ui::Rgba8;
use serde::{Deserialize, Serialize};
use zip::{ZipWriter, write::SimpleFileOptions};

use crate::alpha_channels::{AlphaChannel, ChannelIndicates, SpotInk};
use crate::doc::PainterDocument;
use crate::mask::LayerMask;

use super::{MAX_LAYER_PNG_BYTES, MAX_ORA_LAYERS, OraReader};

const METADATA: &str = "data/photoncz-alpha.json";

#[derive(Serialize, Deserialize)]
struct ChannelMetadata {
    name: String,
    visible: bool,
    color: Rgba8,
    opacity: f32,
    indicates: ChannelIndicates,
    spot: Option<SpotInk>,
}

pub(super) fn write<W: Write + io::Seek>(
    doc: &PainterDocument,
    archive: &mut ZipWriter<W>,
    options: SimpleFileOptions,
) -> Result<()> {
    if doc.alpha_channels.is_empty() {
        return Ok(());
    }
    let meta: Vec<_> = doc
        .alpha_channels
        .iter()
        .map(|channel| ChannelMetadata {
            name: channel.name.clone(),
            visible: channel.visible,
            color: channel.color,
            opacity: channel.opacity,
            indicates: channel.indicates,
            spot: channel.spot,
        })
        .collect();
    let bytes = serde_json::to_vec(&meta).map_err(failed)?;
    entry(archive, METADATA, options, &bytes)?;
    let (w, h) = (doc.size.width, doc.size.height);
    for (i, channel) in doc.alpha_channels.iter().enumerate() {
        let gray = channel.surface.to_raw_gray(w, h);
        let mut raster = Vec::new();
        PngEncoder::new(&mut raster).write_image(&gray, w, h, image::ExtendedColorType::L8).map_err(failed)?;
        entry(archive, &format!("data/photoncz-alpha-{i}.png"), options, &raster)?;
    }
    Ok(())
}

fn entry<W: Write + io::Seek>(
    archive: &mut ZipWriter<W>,
    name: &str,
    options: SimpleFileOptions,
    bytes: &[u8],
) -> Result<()> {
    archive.start_file(name, options).map_err(failed)?;
    archive.write_all(bytes).map_err(failed)
}

pub(super) fn read(reader: &mut OraReader<'_>, doc: &mut PainterDocument) -> Result<()> {
    let Some(bytes) = reader.read_entry_capped(METADATA, 4 * 1024 * 1024)? else {
        return Ok(());
    };
    let meta: Vec<ChannelMetadata> = serde_json::from_slice(&bytes).map_err(failed)?;
    if meta.len() > MAX_ORA_LAYERS {
        return Err(failed("too many alpha channels"));
    }
    let (w, h) = (doc.size.width, doc.size.height);
    let len = w as usize * h as usize;
    for (i, channel) in meta.into_iter().enumerate() {
        let name = format!("data/photoncz-alpha-{i}.png");
        let bytes =
            reader.read_entry_capped(&name, MAX_LAYER_PNG_BYTES)?.ok_or_else(|| failed(format!("missing {name}")))?;
        if len > reader.pixel_budget {
            return Err(failed("OpenRaster decoded pixel memory limit exceeded"));
        }
        let mut decoder = ImageReader::with_format(io::Cursor::new(bytes), ImageFormat::Png);
        let mut limits = Limits::default();
        limits.max_image_width = Some(w);
        limits.max_image_height = Some(h);
        limits.max_alloc = Some((len as u64 * 4).saturating_add(1024 * 1024));
        decoder.limits(limits);
        let gray = decoder.decode().map_err(failed)?.into_luma8();
        if gray.dimensions() != (w, h) {
            return Err(failed(format!("{name} has the wrong canvas dimensions")));
        }
        reader.pixel_budget -= len;
        let id = doc.alloc_alpha_channel_id();
        doc.alpha_channels.push(AlphaChannel {
            id,
            name: channel.name,
            visible: channel.visible,
            color: channel.color,
            opacity: channel.opacity.clamp(0.0, 1.0),
            indicates: channel.indicates,
            spot: channel.spot,
            surface: LayerMask::from_gray_offset(0, 0, w, h, gray.as_raw(), 0),
        });
    }
    Ok(())
}

fn failed(error: impl std::fmt::Display) -> EngineError {
    EngineError::Failed(format!("OpenRaster alpha channels: {error}"))
}

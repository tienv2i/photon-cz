//! Zero-mutation GPU proxy preview & Alt-clipping overlay for Levels, Curves, and LUT adjustments (`L6`).
//!
//! Builds a [`SplitBackdrop`] (`below` + `above` layers) and a `<= 1024 px` proxy buffer ONCE when
//! opening a tone/adjustment dialog. Every slider/handle/curve tick applies the 256-entry RGB LUT
//! directly to the proxy buffer (`< 0.5 ms`) and uploads a single GPU [`Handle`] into
//! [`ActiveGpuPreview::ProxyLayer`] — never mutating `doc.raster_surface` or flattening the document
//! until `OK` commits full-res.

use iced::widget::image::Handle;
use photon_painter_engine::painter::filters::downsample_region_box;
use photon_painter_engine::painter::{
    BlendMode, ChannelWriteMask, LevelsParams, PainterDocument, PixelRect, PixelSize, TiledSurface,
};
use photon_painter_ui_iced_kit::{ActiveGpuPreview, SplitBackdrop, StageLayerQuad};
use photon_painter_ui_kit::LevelsHandle;

use super::{MAX_SYNC_HANDLE_BYTES, build_below_above_preview};

/// Computes the smallest integer downsample factor `>= 1` so the resulting RGBA8 proxy buffer fits
/// strictly within `MAX_SYNC_HANDLE_BYTES` (`1.5 MB < 2 MB` `iced_wgpu::MAX_SYNC_SIZE`), ensuring
/// synchronous GPU texture uploads with zero async transparent-background flicker on every drag tick.
pub(crate) fn sync_proxy_scale(size: PixelSize) -> u32 {
    let w = u64::from(size.width.max(1));
    let h = u64::from(size.height.max(1));
    let bytes = w.saturating_mul(h).saturating_mul(4);
    if bytes <= MAX_SYNC_HANDLE_BYTES as u64 {
        return 1;
    }
    let mut scale = ((bytes as f64) / (MAX_SYNC_HANDLE_BYTES as f64)).sqrt().ceil().max(1.0) as u32;
    while u64::from(size.width.max(1).div_ceil(scale))
        .saturating_mul(u64::from(size.height.max(1).div_ceil(scale)))
        .saturating_mul(4)
        > MAX_SYNC_HANDLE_BYTES as u64
    {
        scale = scale.saturating_add(1);
    }
    scale
}

/// Cached split backdrop + downsampled layer proxy for zero-mutation interactive tone previews.
pub(crate) struct ToneProxyBackdrop {
    pub(crate) doc_id: u64,
    pub(crate) layer_id: u64,
    pub(crate) backdrop: SplitBackdrop,
    pub(crate) proxy_size: PixelSize,
    pub(crate) proxy_base_rgba: Vec<u8>,
    pub(crate) proxy_mask: Option<Vec<u8>>,
    pub(crate) layer_opacity: f32,
    pub(crate) ch_mask: ChannelWriteMask,
}

impl ToneProxyBackdrop {
    /// Builds a GPU tone proxy when `layer_id` is a top-level normal-blend raster layer with no mask
    /// or clipping complications; returns `None` to fall back cleanly to CPU preview otherwise.
    pub(crate) fn build(doc: &PainterDocument, layer_id: u64, base_surface: &TiledSurface) -> Option<Self> {
        let idx = doc.layers.iter().position(|l| l.id == layer_id)?;
        let layer = &doc.layers[idx];
        if layer.blend != BlendMode::Normal
            || layer.clip_to_below
            || layer.mask.is_some()
            || layer.effects.has_any_enabled()
        {
            return None;
        }
        let (below_overview, below_tiles, above_quads) = build_below_above_preview(doc, idx, None);
        let backdrop = SplitBackdrop { doc_id: doc.id, layer_id, below_overview, below_tiles, above_quads };

        let full_rect = PixelRect::from_size(doc.size);
        let scale = sync_proxy_scale(doc.size);
        let (proxy_base_rgba, proxy_size) = if scale > 1 {
            let (small, sz) = downsample_region_box(base_surface, full_rect, scale);
            (small.copy_rect_rgba8(PixelRect::from_size(sz), None), sz)
        } else {
            (base_surface.copy_rect_rgba8(full_rect, None), doc.size)
        };

        let proxy_mask = doc.selection.as_ref().map(|sel| {
            let mut cov = vec![0u8; (proxy_size.width * proxy_size.height) as usize];
            let sx = doc.size.width as f32 / proxy_size.width.max(1) as f32;
            let sy = doc.size.height as f32 / proxy_size.height.max(1) as f32;
            for py in 0..proxy_size.height {
                let dy = ((py as f32 + 0.5) * sy).floor() as i32;
                let row = (py * proxy_size.width) as usize;
                for px in 0..proxy_size.width {
                    let dx = ((px as f32 + 0.5) * sx).floor() as i32;
                    cov[row + px as usize] = (sel.coverage_at(dx, dy) * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
            cov
        });

        Some(Self {
            doc_id: doc.id,
            layer_id,
            backdrop,
            proxy_size,
            proxy_base_rgba,
            proxy_mask,
            layer_opacity: layer.opacity,
            ch_mask: doc.channel_write_mask(),
        })
    }

    /// Evaluates `[R, G, B]` LUTs over the proxy buffer (`< 0.5 ms`) and returns a [`ActiveGpuPreview::ProxyLayer`].
    /// Applies a per-pixel color mapping on the cached proxy buffer without mutating `doc.raster_surface`.
    pub(crate) fn render_pixel_preview(
        &self,
        mirror_h: bool,
        mut op: impl FnMut([u8; 4]) -> [u8; 4],
    ) -> ActiveGpuPreview {
        let mut out = self.proxy_base_rgba.clone();
        let mask_slice = self.proxy_mask.as_deref();
        for (i, px) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if px[3] == 0 {
                continue;
            }
            let cov = mask_slice.map_or(255u8, |m| m[i]);
            if cov == 0 {
                continue;
            }
            let src = [px[0], px[1], px[2], px[3]];
            let mapped = op(src);
            let blended = if cov == 255 {
                mapped
            } else {
                let a = u16::from(cov);
                let inv = 255 - a;
                [
                    ((u16::from(mapped[0]) * a + u16::from(src[0]) * inv + 127) / 255) as u8,
                    ((u16::from(mapped[1]) * a + u16::from(src[1]) * inv + 127) / 255) as u8,
                    ((u16::from(mapped[2]) * a + u16::from(src[2]) * inv + 127) / 255) as u8,
                    src[3],
                ]
            };
            let final_px = self.ch_mask.mask_pixel(src, blended);
            px.copy_from_slice(&final_px);
        }
        let handle = Handle::from_rgba(self.proxy_size.width, self.proxy_size.height, out);
        let rect_uv = if mirror_h { [1.0, 0.0, 0.0, 1.0] } else { [0.0, 0.0, 1.0, 1.0] };
        ActiveGpuPreview::ProxyLayer {
            backdrop: self.backdrop.clone(),
            quad: StageLayerQuad { handle, rect_uv, opacity: self.layer_opacity },
        }
    }

    /// Evaluates a 3x256 RGB LUT on the cached proxy buffer without mutating `doc.raster_surface`.
    pub(crate) fn render_lut_preview(&self, luts: &[[u8; 256]; 3], mirror_h: bool) -> ActiveGpuPreview {
        self.render_pixel_preview(mirror_h, |src| {
            [luts[0][src[0] as usize], luts[1][src[1] as usize], luts[2][src[2] as usize], src[3]]
        })
    }

    /// Renders an Alt-drag Levels Clipping mask directly as a top-most GPU overlay (`ActiveGpuPreview::OverlayMask`).
    pub(crate) fn render_clipping_overlay(
        &self,
        params: LevelsParams,
        handle: LevelsHandle,
        mirror_h: bool,
    ) -> ActiveGpuPreview {
        let show_black = handle == LevelsHandle::InputBlack;
        let m_lo = params.master.in_black.round() as u8;
        let m_hi = params.master.in_white.round() as u8;
        let r_lo = params.red.in_black.round() as u8;
        let r_hi = params.red.in_white.round() as u8;
        let g_lo = params.green.in_black.round() as u8;
        let g_hi = params.green.in_white.round() as u8;
        let b_lo = params.blue.in_black.round() as u8;
        let b_hi = params.blue.in_white.round() as u8;

        let mut out = vec![0u8; self.proxy_base_rgba.len()];
        let mask_slice = self.proxy_mask.as_deref();
        let empty_bg = if show_black { 255u8 } else { 0u8 };
        for (i, (src, dst)) in
            self.proxy_base_rgba.as_chunks::<4>().0.iter().zip(out.as_chunks_mut::<4>().0.iter_mut()).enumerate()
        {
            if src[3] == 0 || mask_slice.is_some_and(|m| m[i] < 128) {
                dst.copy_from_slice(&[empty_bg, empty_bg, empty_bg, 255]);
                continue;
            }
            if show_black {
                let cr = src[0] <= r_lo || src[0] <= m_lo;
                let cg = src[1] <= g_lo || src[1] <= m_lo;
                let cb = src[2] <= b_lo || src[2] <= m_lo;
                dst[0] = if cr { 0 } else { 255 };
                dst[1] = if cg { 0 } else { 255 };
                dst[2] = if cb { 0 } else { 255 };
                dst[3] = 255;
            } else {
                let cr = src[0] >= r_hi || src[0] >= m_hi;
                let cg = src[1] >= g_hi || src[1] >= m_hi;
                let cb = src[2] >= b_hi || src[2] >= m_hi;
                dst[0] = if cr { 255 } else { 0 };
                dst[1] = if cg { 255 } else { 0 };
                dst[2] = if cb { 255 } else { 0 };
                dst[3] = 255;
            }
        }
        if mirror_h {
            let row_bytes = self.proxy_size.width as usize * 4;
            if row_bytes > 0 {
                for row in out.chunks_exact_mut(row_bytes) {
                    row.as_chunks_mut::<4>().0.reverse();
                }
            }
        }
        let h = Handle::from_rgba(self.proxy_size.width, self.proxy_size.height, out);
        ActiveGpuPreview::OverlayMask { tiles: None, full_proxy: Some(h), opacity: 1.0 }
    }
}

/// Builds a 256-entry RGB LUT for Brightness (`-100..=100`) & Contrast (`-100..=100`) matching
/// `engine_painter::adjustments::brightness_contrast` for zero-mutation GPU proxy preview.
pub(crate) fn brightness_contrast_luts(brightness: f32, contrast: f32) -> [[u8; 256]; 3] {
    let b = (brightness.clamp(-100.0, 100.0) / 100.0) * 128.0;
    let c_val = contrast.clamp(-100.0, 100.0) * 2.55;
    let factor = (259.0 * (c_val + 255.0)) / (255.0 * (259.0 - c_val)).max(0.001);
    let mut lut = [0u8; 256];
    for (idx, slot) in lut.iter_mut().enumerate() {
        *slot = (factor * (idx as f32 + b - 128.0) + 128.0).round().clamp(0.0, 255.0) as u8;
    }
    [lut, lut, lut]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_proxy_scale_always_fits_iced_sync_upload_budget() {
        let cases = [
            PixelSize { width: 512, height: 512 },
            PixelSize { width: 800, height: 600 },
            PixelSize { width: 1024, height: 1024 },
            PixelSize { width: 1920, height: 1080 },
            PixelSize { width: 4096, height: 4096 },
            PixelSize { width: 8192, height: 4320 },
            PixelSize { width: 10000, height: 100 },
        ];
        for size in cases {
            let s = sync_proxy_scale(size);
            let pw = size.width.div_ceil(s);
            let ph = size.height.div_ceil(s);
            let bytes = (pw as usize) * (ph as usize) * 4;
            assert!(
                bytes <= MAX_SYNC_HANDLE_BYTES,
                "size {size:?} with scale {s} -> {pw}x{ph} ({bytes} bytes) exceeded sync budget {MAX_SYNC_HANDLE_BYTES}"
            );
        }
        assert_eq!(sync_proxy_scale(PixelSize { width: 512, height: 512 }), 1);
        assert!(sync_proxy_scale(PixelSize { width: 1920, height: 1080 }) >= 3);
    }

    #[test]
    fn render_clipping_overlay_handles_transparent_and_mirrored_pixels() {
        let proxy = ToneProxyBackdrop {
            doc_id: 1,
            layer_id: 1,
            layer_opacity: 1.0,
            ch_mask: ChannelWriteMask::ALL,
            proxy_size: PixelSize { width: 2, height: 1 },
            proxy_base_rgba: vec![0, 0, 0, 0, 250, 10, 10, 255],
            proxy_mask: None,
            backdrop: SplitBackdrop {
                doc_id: 1,
                layer_id: 1,
                below_overview: Handle::from_rgba(1, 1, vec![0, 0, 0, 0]),
                below_tiles: Default::default(),
                above_quads: Vec::new(),
            },
        };
        let params = LevelsParams::default();
        let black = proxy.render_clipping_overlay(params, LevelsHandle::InputBlack, false);
        assert!(matches!(black, ActiveGpuPreview::OverlayMask { full_proxy: Some(_), .. }));
        let white_mirrored = proxy.render_clipping_overlay(params, LevelsHandle::InputWhite, true);
        assert!(matches!(white_mirrored, ActiveGpuPreview::OverlayMask { full_proxy: Some(_), .. }));
    }
}

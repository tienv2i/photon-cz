//! Zero-mutation GPU proxy preview & Alt-clipping overlay for Levels, Curves, and LUT adjustments (`L6`).
//!
//! Builds a [`SplitBackdrop`] (`below` + `above` layers) and a `<= 1024 px` proxy buffer ONCE when
//! opening a tone/adjustment dialog. Every slider/handle/curve tick applies the 256-entry RGB LUT
//! directly to the proxy buffer (`< 0.5 ms`) and uploads a single GPU [`Handle`] into
//! [`ActiveGpuPreview::ProxyLayer`] — never mutating `doc.raster_surface` or flattening the document
//! until `OK` commits full-res.

use iced::widget::image::Handle;
use photon_cz_engine::painter::filters::downsample_region_box;
use photon_cz_engine::painter::{
    BlendMode, ChannelWriteMask, LevelsParams, PainterDocument, PixelRect, PixelSize, TiledSurface,
};
use photon_cz_ui_iced_kit::{ActiveGpuPreview, SplitBackdrop, StageLayerQuad};
use photon_cz_ui_kit::LevelsHandle;

use super::build_below_above_preview;

const TONE_PROXY_MAX_EDGE: u32 = 1024;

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
        let max_dim = doc.size.width.max(doc.size.height);
        let scale = (max_dim / TONE_PROXY_MAX_EDGE).max(1);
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
    pub(crate) fn render_lut_preview(&self, luts: &[[u8; 256]; 3], mirror_h: bool) -> ActiveGpuPreview {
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
            let mapped = [luts[0][src[0] as usize], luts[1][src[1] as usize], luts[2][src[2] as usize], src[3]];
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

    /// Renders an Alt-drag Levels Clipping mask directly as a top-most GPU overlay (`ActiveGpuPreview::OverlayMask`).
    pub(crate) fn render_clipping_overlay(&self, params: LevelsParams, handle: LevelsHandle) -> ActiveGpuPreview {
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
        for (i, (src, dst)) in
            self.proxy_base_rgba.as_chunks::<4>().0.iter().zip(out.as_chunks_mut::<4>().0.iter_mut()).enumerate()
        {
            if src[3] == 0 || mask_slice.is_some_and(|m| m[i] < 128) {
                dst.copy_from_slice(&[if show_black { 255 } else { 0 }; 3].map(|c| c));
                dst[3] = 255;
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

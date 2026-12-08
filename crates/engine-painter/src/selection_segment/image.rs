use crate::geom::PixelRect as Rect;

/// Row-major RGB image, samples in `0..=1`.
#[derive(Clone, Debug, PartialEq)]
pub struct RgbImage {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[f32; 3]>,
}

impl RgbImage {
    pub fn new(w: usize, h: usize) -> Self {
        Self { w, h, px: vec![[0.0; 3]; w * h] }
    }
    #[inline]
    pub fn at(&self, x: usize, y: usize) -> [f32; 3] {
        self.px[y * self.w + x]
    }
    /// Straight RGBA to RGB, compositing transparent pixels over mid gray (so transparency is a
    /// colour the models can separate).
    pub fn from_rgba(px: &[[f32; 4]], w: usize, h: usize) -> Self {
        debug_assert_eq!(px.len(), w * h);
        let px = px
            .iter()
            .map(|p| {
                let a = p[3].clamp(0.0, 1.0);
                [0, 1, 2].map(|c| p[c].clamp(0.0, 1.0) * a + 0.5 * (1.0 - a))
            })
            .collect();
        Self { w, h, px }
    }
    /// Box-average downsampling by an integer `step` (output `ceil(w/step) × ceil(h/step)`).
    pub fn downsample(&self, step: usize) -> RgbImage {
        if step <= 1 {
            return self.clone();
        }
        let (ow, oh) = (self.w.div_ceil(step), self.h.div_ceil(step));
        let mut out = RgbImage::new(ow, oh);
        for oy in 0..oh {
            for ox in 0..ow {
                let mut acc = [0.0f32; 3];
                let mut n = 0.0;
                for y in oy * step..((oy + 1) * step).min(self.h) {
                    for x in ox * step..((ox + 1) * step).min(self.w) {
                        let p = self.at(x, y);
                        for c in 0..3 {
                            acc[c] += p[c];
                        }
                        n += 1.0;
                    }
                }
                out.px[oy * ow + ox] = acc.map(|v| v / n);
            }
        }
        out
    }
}

/// Where the segmentation algorithms read colours from (a layer, the composite, a test image).
pub trait Sampler: Sync {
    /// Straight RGBA (`0..=1`) over `r` (document pixels), row-major.
    fn rgba(&self, r: Rect) -> Vec<[f32; 4]>;

    /// RGB over `r` at full resolution.
    fn rgb(&self, r: Rect) -> RgbImage {
        RgbImage::from_rgba(&self.rgba(r), r.width() as usize, r.height() as usize)
    }

    /// RGB over `r`, box-downsampled by `step`, read in horizontal strips (in parallel on native)
    /// so the full-resolution area is never held in memory at once.
    fn rgb_scaled(&self, r: Rect, step: usize) -> RgbImage {
        if step <= 1 {
            return self.rgb(r);
        }
        let (w, h) = (r.width() as usize, r.height() as usize);
        let (ow, oh) = (w.div_ceil(step), h.div_ceil(step));
        let rows_per = (64usize.div_ceil(step)).max(1);
        let strips: Vec<usize> = (0..oh.div_ceil(rows_per)).collect();
        let run = |si: &usize| -> Vec<[f32; 3]> {
            let oy0 = si * rows_per;
            let oy1 = (oy0 + rows_per).min(oh);
            let y0 = r.y0 + (oy0 * step) as i32;
            let y1 = (r.y0 + (oy1 * step) as i32).min(r.y1);
            let strip = self.rgb(Rect::new(r.x0, y0, r.x1, y1));
            strip.downsample(step).px
        };
        let parts: Vec<Vec<[f32; 3]>> = strips.iter().map(run).collect();
        let mut px = Vec::with_capacity(ow * oh);
        for p in parts {
            px.extend(p);
        }
        RgbImage { w: ow, h: oh, px }
    }

    /// Straight RGBA (`0..=1`) over `r`, box-downsampled by `step` like [`Self::rgb_scaled`], read
    /// in the same strips. Unlike [`Self::rgb`], alpha survives, so a transparent working pixel
    /// stays transparent instead of becoming mid grey: Object Finder needs that to stop at the
    /// edge of a transparent layer (#12852).
    fn rgba_scaled(&self, r: Rect, step: usize) -> Vec<[f32; 4]> {
        if step <= 1 {
            return self.rgba(r);
        }
        let (w, h) = (r.width() as usize, r.height() as usize);
        let (ow, oh) = (w.div_ceil(step), h.div_ceil(step));
        let rows_per = (64usize.div_ceil(step)).max(1);
        let strips: Vec<usize> = (0..oh.div_ceil(rows_per)).collect();
        let run = |si: &usize| -> Vec<[f32; 4]> {
            let oy0 = si * rows_per;
            let oy1 = (oy0 + rows_per).min(oh);
            let y0 = r.y0 + (oy0 * step) as i32;
            let y1 = (r.y0 + (oy1 * step) as i32).min(r.y1);
            let strip = self.rgba(Rect::new(r.x0, y0, r.x1, y1));
            downsample_rgba(&strip, w, (y1 - y0) as usize, step)
        };
        let parts: Vec<Vec<[f32; 4]>> = strips.iter().map(run).collect();
        let mut px = Vec::with_capacity(ow * oh);
        for p in parts {
            px.extend(p);
        }
        px
    }
}

/// Box-average straight RGBA by an integer `step` (`ceil(w/step) × ceil(h/step)`).
fn downsample_rgba(px: &[[f32; 4]], w: usize, h: usize, step: usize) -> Vec<[f32; 4]> {
    let (ow, oh) = (w.div_ceil(step), h.div_ceil(step));
    let mut out = vec![[0.0f32; 4]; ow * oh];
    for oy in 0..oh {
        for ox in 0..ow {
            let mut acc = [0.0f32; 4];
            let mut n = 0.0f32;
            for y in oy * step..((oy + 1) * step).min(h) {
                for x in ox * step..((ox + 1) * step).min(w) {
                    if let Some(p) = px.get(y * w + x) {
                        for c in 0..4 {
                            acc[c] += p[c];
                        }
                        n += 1.0;
                    }
                }
            }
            if let Some(o) = out.get_mut(oy * ow + ox) {
                *o = acc.map(|v| v / n.max(1.0));
            }
        }
    }
    out
}

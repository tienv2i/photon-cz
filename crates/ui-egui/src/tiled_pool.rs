//! Bounded LRU GPU `512x512` padded tile pool with base overview & `TextureHandle::set_partial` reuse.

use std::collections::{BTreeMap, HashSet, VecDeque};

use egui::{Color32, ColorImage, Context, Mesh, Pos2, Rect, TextureHandle, TextureOptions, Vec2, epaint::Vertex};
use photon_cz_engine::{
    LoadedImage, MipLevel, TILE_CONTENT_PX, TILE_GUARD_PX, TILE_SIZE_PX, choose_lod, extract_padded_tile_rgba8,
};

const MAX_TILE_UPLOADS_PER_FRAME: usize = 6;
const DEFAULT_MAX_TILE_SLOTS: usize = 64; // 64 * 512 * 512 * 4 = 64 MiB VRAM cap

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct TileKey {
    generation: u64,
    level: u8,
    tile_x: u32,
    tile_y: u32,
}

struct CachedTile {
    texture: TextureHandle,
    content_width: u32,
    content_height: u32,
    last_used_tick: u64,
}

/// Manages single overview texture + progressive `512x512` LOD tile uploads for huge images (e.g. 16K).
pub struct TiledViewportPool {
    overview: Option<(u64, TextureHandle)>,
    tiles: BTreeMap<TileKey, CachedTile>,
    lru_order: VecDeque<(TileKey, u64)>,
    lru_tick: u64,
    recycled_handles: Vec<TextureHandle>,
    max_slots: usize,
    last_generation: u64,
    slot_seq: u64,
}

impl Default for TiledViewportPool {
    fn default() -> Self {
        Self {
            overview: None,
            tiles: BTreeMap::new(),
            lru_order: VecDeque::new(),
            lru_tick: 0,
            recycled_handles: Vec::new(),
            max_slots: DEFAULT_MAX_TILE_SLOTS,
            last_generation: 0,
            slot_seq: 0,
        }
    }
}

impl TiledViewportPool {
    pub fn clear(&mut self) {
        self.overview = None;
        self.recycle_all_tiles();
        self.recycled_handles.clear();
        self.last_generation = 0;
    }

    fn recycle_all_tiles(&mut self) {
        let old = std::mem::take(&mut self.tiles);
        self.lru_order.clear();
        for (_, t) in old {
            if self.recycled_handles.len() < self.max_slots {
                self.recycled_handles.push(t.texture);
            }
        }
    }

    fn ensure_generation(&mut self, generation: u64) {
        if self.last_generation != generation {
            self.recycle_all_tiles();
            if !matches!(&self.overview, Some((g, _)) if *g == generation) {
                self.overview = None;
            }
            self.last_generation = generation;
        }
    }

    /// Paints `img` into `canvas_rect` at `(center, unrot_size, rad)` using single texture or `TiledLod`.
    pub fn paint_image(
        &mut self,
        ctx: &Context,
        painter: &egui::Painter,
        canvas_rect: Rect,
        img: &LoadedImage,
        placement: ImagePlacement,
    ) {
        self.ensure_generation(img.generation);
        let ov_tex = self.ensure_overview(ctx, img);
        let full_uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let ov_mesh = rotated_uv_mesh(ov_tex.id(), placement.center, placement.half, full_uv, placement.rad);
        painter.add(ov_mesh);

        let Some(pyramid) = &img.pyramid else {
            return;
        };
        if pyramid.len() <= 1 {
            return;
        }
        let scale_px = placement.effective_zoom * ctx.pixels_per_point();
        let active_lod = choose_lod(scale_px, pyramid.len());
        let overview_lod = (pyramid.len() - 1) as u8;
        if active_lod == overview_lod {
            return;
        }
        let Some(mip) = pyramid.get(usize::from(active_lod)) else {
            return;
        };

        self.paint_lod_tiles(ctx, painter, canvas_rect, img.generation, mip, placement);
    }

    fn ensure_overview(&mut self, ctx: &Context, img: &LoadedImage) -> TextureHandle {
        if let Some((g, handle)) = &self.overview
            && *g == img.generation
        {
            return handle.clone();
        }
        let color_img =
            ColorImage::from_rgba_unmultiplied([img.overview_width as usize, img.overview_height as usize], &img.rgba8);
        let handle = ctx.load_texture(format!("viewer_ov_{}", img.generation), color_img, TextureOptions::LINEAR);
        self.overview = Some((img.generation, handle.clone()));
        handle
    }

    fn paint_lod_tiles(
        &mut self,
        ctx: &Context,
        painter: &egui::Painter,
        canvas_rect: Rect,
        generation: u64,
        mip: &MipLevel,
        placement: ImagePlacement,
    ) {
        let Some(plan) = visible_and_prefetch_tiles(canvas_rect, mip, placement) else {
            return;
        };

        let mut uploads = 0usize;
        let mut missing_visible = false;
        let visible_set: HashSet<TileCoord> = plan.visible.iter().copied().collect();

        for (tx, ty) in plan.visible.iter().chain(plan.ring.iter()).copied() {
            let key = TileKey { generation, level: mip.level, tile_x: tx, tile_y: ty };
            if self.tiles.contains_key(&key) {
                self.touch_lru(key);
                continue;
            }
            if uploads >= MAX_TILE_UPLOADS_PER_FRAME {
                if visible_set.contains(&(tx, ty)) {
                    missing_visible = true;
                }
                continue;
            }
            if let Some(padded) = extract_padded_tile_rgba8(mip, tx, ty) {
                let color_img = ColorImage::from_rgba_unmultiplied(
                    [TILE_SIZE_PX as usize, TILE_SIZE_PX as usize],
                    &padded.rgba8_512,
                );
                self.upload_tile(ctx, key, padded.content_width, padded.content_height, color_img);
                uploads += 1;
            }
        }

        let tile_side_f = TILE_SIZE_PX as f32;
        let guard_f = TILE_GUARD_PX as f32;
        let lvl_w = mip.width.max(1) as f32;
        let lvl_h = mip.height.max(1) as f32;

        for (tx, ty) in plan.visible {
            let key = TileKey { generation, level: mip.level, tile_x: tx, tile_y: ty };
            let Some(tile) = self.tiles.get(&key) else {
                continue;
            };
            let mesh = tile_mesh(tile, tx, ty, lvl_w, lvl_h, tile_side_f, guard_f, placement);
            painter.add(mesh);
        }

        if missing_visible {
            ctx.request_repaint();
        }
    }

    fn upload_tile(&mut self, ctx: &Context, key: TileKey, content_width: u32, content_height: u32, img: ColorImage) {
        let mut reuse = self.recycled_handles.pop();
        if reuse.is_none() && self.tiles.len() >= self.max_slots {
            reuse = self.evict_oldest();
        }
        let texture = if let Some(mut handle) = reuse {
            handle.set_partial([0, 0], img, TextureOptions::LINEAR);
            handle
        } else {
            self.slot_seq = self.slot_seq.saturating_add(1);
            ctx.load_texture(format!("viewer_tile_slot_{}", self.slot_seq), img, TextureOptions::LINEAR)
        };
        self.lru_tick = self.lru_tick.wrapping_add(1);
        let tick = self.lru_tick;
        self.tiles.insert(key, CachedTile { texture, content_width, content_height, last_used_tick: tick });
        self.lru_order.push_back((key, tick));
        self.compact_lru();
    }

    fn touch_lru(&mut self, key: TileKey) {
        if let Some(tile) = self.tiles.get_mut(&key) {
            self.lru_tick = self.lru_tick.wrapping_add(1);
            tile.last_used_tick = self.lru_tick;
            self.lru_order.push_back((key, self.lru_tick));
            self.compact_lru();
        }
    }

    fn compact_lru(&mut self) {
        if self.lru_order.len() > self.max_slots * 4 {
            let tiles = &self.tiles;
            self.lru_order.retain(|(k, ts)| tiles.get(k).is_some_and(|t| t.last_used_tick == *ts));
        }
    }

    fn evict_oldest(&mut self) -> Option<TextureHandle> {
        while let Some((k, ts)) = self.lru_order.pop_front() {
            if self.tiles.get(&k).is_some_and(|t| t.last_used_tick == ts)
                && let Some(removed) = self.tiles.remove(&k)
            {
                return Some(removed.texture);
            }
        }
        None
    }
}

#[derive(Clone, Copy)]
pub struct ImagePlacement {
    pub center: Pos2,
    pub half: Vec2,
    pub rad: f32,
    pub effective_zoom: f32,
}

type TileCoord = (u32, u32);

struct VisibleTilesPlan {
    visible: Vec<TileCoord>,
    ring: Vec<TileCoord>,
}

fn visible_and_prefetch_tiles(
    canvas_rect: Rect,
    mip: &MipLevel,
    placement: ImagePlacement,
) -> Option<VisibleTilesPlan> {
    let (sin, cos) = placement.rad.sin_cos();
    let corners = [
        Vec2::new(-placement.half.x, -placement.half.y),
        Vec2::new(placement.half.x, -placement.half.y),
        Vec2::new(placement.half.x, placement.half.y),
        Vec2::new(-placement.half.x, placement.half.y),
    ];
    let mut min_u = f32::INFINITY;
    let mut max_u = f32::NEG_INFINITY;
    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    let mut has_any_corner = false;

    for sx in [canvas_rect.left(), canvas_rect.right()] {
        for sy in [canvas_rect.top(), canvas_rect.bottom()] {
            let dx = sx - placement.center.x;
            let dy = sy - placement.center.y;
            let lx = dx * cos + dy * sin;
            let ly = -dx * sin + dy * cos;
            let u = (lx / (placement.half.x * 2.0).max(1.0) + 0.5).clamp(0.0, 1.0);
            let v = (ly / (placement.half.y * 2.0).max(1.0) + 0.5).clamp(0.0, 1.0);
            min_u = min_u.min(u);
            max_u = max_u.max(u);
            min_v = min_v.min(v);
            max_v = max_v.max(v);
            has_any_corner = true;
        }
    }
    if !has_any_corner || corners.is_empty() {
        return None;
    }
    if (max_u - min_u) <= f32::EPSILON && (max_v - min_v) <= f32::EPSILON {
        return None;
    }

    let lvl_w = mip.width.max(1) as f32;
    let lvl_h = mip.height.max(1) as f32;
    let max_tx = mip.width.saturating_sub(1) / TILE_CONTENT_PX;
    let max_ty = mip.height.saturating_sub(1) / TILE_CONTENT_PX;

    let min_tx = ((min_u * lvl_w).floor() as u32 / TILE_CONTENT_PX).min(max_tx);
    let max_vis_tx = ((max_u * lvl_w).ceil() as u32 / TILE_CONTENT_PX).min(max_tx);
    let min_ty = ((min_v * lvl_h).floor() as u32 / TILE_CONTENT_PX).min(max_ty);
    let max_vis_ty = ((max_v * lvl_h).ceil() as u32 / TILE_CONTENT_PX).min(max_ty);

    let cx = 0.5 * (min_tx as f32 + max_vis_tx as f32);
    let cy = 0.5 * (min_ty as f32 + max_vis_ty as f32);

    let mut visible = Vec::new();
    for ty in min_ty..=max_vis_ty {
        for tx in min_tx..=max_vis_tx {
            visible.push(((tx as f32 - cx).hypot(ty as f32 - cy), tx, ty));
        }
    }
    visible.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut ring = Vec::new();
    let seen: HashSet<(u32, u32)> = visible.iter().map(|(_, tx, ty)| (*tx, *ty)).collect();
    for ty in min_ty.saturating_sub(1)..=(max_vis_ty + 1).min(max_ty) {
        for tx in min_tx.saturating_sub(1)..=(max_vis_tx + 1).min(max_tx) {
            if !seen.contains(&(tx, ty)) {
                ring.push(((tx as f32 - cx).hypot(ty as f32 - cy), tx, ty));
            }
        }
    }
    ring.sort_by(|a, b| a.0.total_cmp(&b.0));

    Some(VisibleTilesPlan {
        visible: visible.into_iter().map(|(_, tx, ty)| (tx, ty)).collect(),
        ring: ring.into_iter().map(|(_, tx, ty)| (tx, ty)).collect(),
    })
}

#[allow(clippy::too_many_arguments)]
fn tile_mesh(
    tile: &CachedTile,
    tx: u32,
    ty: u32,
    lvl_w: f32,
    lvl_h: f32,
    tile_side_f: f32,
    guard_f: f32,
    placement: ImagePlacement,
) -> Mesh {
    let x0 = (tx * TILE_CONTENT_PX) as f32;
    let y0 = (ty * TILE_CONTENT_PX) as f32;
    let u0 = (x0 / lvl_w).clamp(0.0, 1.0);
    let u1 = ((x0 + tile.content_width as f32) / lvl_w).clamp(0.0, 1.0);
    let v0 = (y0 / lvl_h).clamp(0.0, 1.0);
    let v1 = ((y0 + tile.content_height as f32) / lvl_h).clamp(0.0, 1.0);

    let full_w = placement.half.x * 2.0;
    let full_h = placement.half.y * 2.0;
    let lx0 = -placement.half.x + u0 * full_w;
    let lx1 = -placement.half.x + u1 * full_w;
    let ly0 = -placement.half.y + v0 * full_h;
    let ly1 = -placement.half.y + v1 * full_h;

    let tile_center_local = Vec2::new((lx0 + lx1) * 0.5, (ly0 + ly1) * 0.5);
    let (sin, cos) = placement.rad.sin_cos();
    let tile_center = Pos2::new(
        placement.center.x + tile_center_local.x * cos - tile_center_local.y * sin,
        placement.center.y + tile_center_local.x * sin + tile_center_local.y * cos,
    );
    let tile_half = Vec2::new((lx1 - lx0) * 0.5, (ly1 - ly0) * 0.5);
    let uv = Rect::from_min_max(
        Pos2::new(guard_f / tile_side_f, guard_f / tile_side_f),
        Pos2::new(
            (guard_f + tile.content_width as f32) / tile_side_f,
            (guard_f + tile.content_height as f32) / tile_side_f,
        ),
    );
    rotated_uv_mesh(tile.texture.id(), tile_center, tile_half, uv, placement.rad)
}

fn rotated_uv_mesh(tex_id: egui::TextureId, center: Pos2, half: Vec2, uv: Rect, rad: f32) -> Mesh {
    let (sin, cos) = rad.sin_cos();
    let rot = |dx: f32, dy: f32| Pos2::new(center.x + dx * cos - dy * sin, center.y + dx * sin + dy * cos);

    let mut mesh = Mesh::with_texture(tex_id);
    mesh.vertices = vec![
        Vertex { pos: rot(-half.x, -half.y), uv: uv.left_top(), color: Color32::WHITE },
        Vertex { pos: rot(half.x, -half.y), uv: uv.right_top(), color: Color32::WHITE },
        Vertex { pos: rot(half.x, half.y), uv: uv.right_bottom(), color: Color32::WHITE },
        Vertex { pos: rot(-half.x, half.y), uv: uv.left_bottom(), color: Color32::WHITE },
    ];
    mesh.indices = vec![0, 1, 2, 0, 2, 3];
    mesh
}

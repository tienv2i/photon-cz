use std::collections::BTreeMap;
use std::path::PathBuf;

use egui::{
    ColorImage, CornerRadius, CursorIcon, Pos2, Rect, Sense, Stroke, TextureHandle, TextureOptions, Vec2,
    epaint::StrokeKind,
};
use photon_cz_codecs::ThumbnailCoordinator;

use crate::kit;
use crate::snapshot::{UiMessage, UiSnapshot};
use crate::theme::ThemeTokens;

const TILE_W: f32 = 72.0;
const TILE_H: f32 = 54.0;
const TILE_GAP: f32 = 6.0;
const OVERSCAN: usize = 4;

pub fn show(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    tokens: ThemeTokens,
    snap: &UiSnapshot,
    thumb_coord: &ThumbnailCoordinator,
    thumb_cache: &mut BTreeMap<PathBuf, (u64, TextureHandle)>,
    out_msgs: &mut Vec<UiMessage>,
) {
    let enabled = !snap.is_ui_locked();
    kit::themed_toolbar("filmstrip", false, ui, tokens, |ui| {
        let n = snap.viewer.playlist.len();
        if n == 0 {
            ui.colored_label(tokens.text_muted, snap.ui.tr("viewer.filmstrip.empty"));
            return;
        }

        if enabled && ui.rect_contains_pointer(ui.max_rect()) {
            let wheel_y = ctx.input(|i| i.smooth_scroll_delta.y);
            if wheel_y.abs() > 0.1 {
                ui.scroll_with_delta_animation(Vec2::new(wheel_y, 0.0), egui::style::ScrollAnimation::none());
            }
        }

        let stride = TILE_W + TILE_GAP;
        egui::ScrollArea::horizontal()
            .id_salt(("viewer_filmstrip", snap.viewer.playlist_epoch))
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, viewport| {
                let total_w = (n as f32 * stride - TILE_GAP).max(TILE_W);
                let (strip_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, TILE_H), Sense::hover());

                let first_vis = ((viewport.min.x / stride).floor().max(0.0) as usize).min(n);
                let last_vis = (((viewport.max.x / stride).ceil().max(0.0) as usize) + 1).min(n);
                let over_start = first_vis.saturating_sub(OVERSCAN);
                let over_end = (last_vis + OVERSCAN).min(n);

                let bucket_px = ((TILE_W.max(TILE_H)) * ctx.pixels_per_point()).round().clamp(64.0, 256.0) as u32;
                let missing: Vec<PathBuf> = snap.viewer.playlist[over_start..over_end]
                    .iter()
                    .filter(|e| !thumb_cache.contains_key(&e.path))
                    .map(|e| e.path.clone())
                    .collect();
                if !missing.is_empty() {
                    for hit in thumb_coord.request_visible(snap.viewer.playlist_epoch, bucket_px, &missing) {
                        let img =
                            ColorImage::from_rgba_unmultiplied([hit.width as usize, hit.height as usize], &hit.rgba8);
                        let tex = ctx.load_texture(format!("thumb_{}", hit.generation), img, TextureOptions::LINEAR);
                        thumb_cache.insert(hit.path, (hit.generation, tex));
                    }
                }

                let p = ui.painter_at(strip_rect);
                for idx in first_vis..last_vis {
                    let entry = &snap.viewer.playlist[idx];
                    let active = snap.viewer.current_index == Some(idx);
                    let tile_rect = Rect::from_min_size(
                        Pos2::new(strip_rect.left() + idx as f32 * stride, strip_rect.top()),
                        Vec2::new(TILE_W, TILE_H),
                    );
                    let sense = if enabled { Sense::click() } else { Sense::hover() };
                    let mut resp = ui.interact(tile_rect, ui.scope_id().with(("thumb_tile", idx)), sense);
                    if enabled && resp.hovered() {
                        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    }

                    let border_col = if active {
                        tokens.accent
                    } else if enabled && resp.hovered() {
                        tokens.text_muted
                    } else {
                        tokens.border
                    };
                    let cr = CornerRadius::same(tokens.raw.radius_sm as u8);
                    p.rect_filled(tile_rect, cr, tokens.surface_alt);

                    if let Some((_, tex)) = thumb_cache.get(&entry.path) {
                        let inner = tile_rect.shrink(2.0);
                        let ts = tex.resolution_vec2();
                        let scale = (inner.width() / ts.x.max(1.0)).min(inner.height() / ts.y.max(1.0));
                        let fit_rect = Rect::from_center_size(inner.center(), ts * scale);
                        p.image(
                            tex.id(),
                            fit_rect,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );
                    } else {
                        p.text(
                            tile_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "...",
                            egui::FontId::proportional(tokens.raw.font_size_sm),
                            tokens.text_muted,
                        );
                    }
                    let stroke_w = if active { 2.0 } else { 1.0 };
                    p.rect_stroke(tile_rect, cr, Stroke::new(stroke_w, border_col), StrokeKind::Inside);

                    if enabled {
                        resp = resp.on_hover_text(&entry.name);
                        if resp.clicked() {
                            out_msgs.push(UiMessage::SelectPlaylist { index: idx });
                        }
                    }
                }
            });
    });
}

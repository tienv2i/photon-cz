use egui::{
    Align2, CursorIcon, Event, Frame, Margin, MouseWheelUnit, PointerButton, Pos2, Rect, Sense, Stroke, TouchPhase,
    Vec2,
};
use photon_cz_engine::{EDGE_NAV_ZONE_WIDTH, LoadStatus, compute_edge_nav_overlap};

use crate::kit;
use crate::snapshot::{UiMessage, UiSnapshot};
use crate::theme::ThemeTokens;
use crate::tiled_pool::{ImagePlacement, TiledViewportPool};

pub fn show(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    tokens: ThemeTokens,
    snap: &UiSnapshot,
    tiled_pool: &mut TiledViewportPool,
    out_msgs: &mut Vec<UiMessage>,
) {
    let panel_frame = Frame::new().fill(tokens.background).inner_margin(Margin::ZERO).stroke(Stroke::NONE);
    egui::CentralPanel::default().frame(panel_frame).show(ui, |ui| {
        let canvas_rect = ui.available_rect_before_wrap();
        let locked = snap.is_ui_locked() || !ui.is_enabled();
        let sense = if locked { Sense::hover() } else { Sense::click_and_drag() };
        let resp = ui.allocate_rect(canvas_rect, sense);

        if !locked {
            handle_canvas_pointer(ctx, canvas_rect, &resp, snap.viewer.image.is_some(), out_msgs);
        }

        let canvas_bounds = [canvas_rect.left(), canvas_rect.top(), canvas_rect.right(), canvas_rect.bottom()];
        let active_img_bounds = snap.viewer.rendered_image_bounds(canvas_bounds);

        if let Some(img) = &snap.viewer.image {
            let zoom = snap.viewer.effective_zoom(canvas_rect.width(), canvas_rect.height());
            let placement = ImagePlacement {
                center: Pos2::new(
                    canvas_rect.center().x + snap.viewer.pan[0],
                    canvas_rect.center().y + snap.viewer.pan[1],
                ),
                half: Vec2::new(img.width as f32 * zoom * 0.5, img.height as f32 * zoom * 0.5),
                rad: snap.viewer.rotation_deg.to_radians(),
                effective_zoom: zoom,
            };
            tiled_pool.paint_image(ctx, &ui.painter_at(canvas_rect), canvas_rect, img, placement);
        } else {
            tiled_pool.clear();
            paint_status_placeholder(ui, canvas_rect, tokens, snap);
        }

        if snap.viewer.load_status == LoadStatus::Loading {
            paint_loading_badge(ui, canvas_rect, tokens, snap);
        }

        if !locked
            && snap.ui.show_viewer_controls
            && snap.viewer.playlist.len() > 1
            && canvas_rect.width() >= EDGE_NAV_ZONE_WIDTH * 2.5
        {
            let (left_overlaps, right_overlaps) = active_img_bounds
                .map_or((false, false), |img_b| compute_edge_nav_overlap(canvas_bounds, img_b, EDGE_NAV_ZONE_WIDTH));
            let left_zone = Rect::from_min_max(
                canvas_rect.left_top(),
                Pos2::new((canvas_rect.left() + EDGE_NAV_ZONE_WIDTH).min(canvas_rect.right()), canvas_rect.bottom()),
            );
            let right_zone = Rect::from_min_max(
                Pos2::new((canvas_rect.right() - EDGE_NAV_ZONE_WIDTH).max(canvas_rect.left()), canvas_rect.top()),
                canvas_rect.right_bottom(),
            );
            if kit::edge_nav_button(
                ui,
                tokens,
                "canvas-prev",
                left_zone,
                false,
                left_overlaps,
                true,
                &snap.ui.tr("viewer.nav.prev_edge"),
            ) {
                out_msgs.push(UiMessage::TriggerControl { control_id: "viewer.nav.prev".to_string() });
            }
            if kit::edge_nav_button(
                ui,
                tokens,
                "canvas-next",
                right_zone,
                true,
                right_overlaps,
                true,
                &snap.ui.tr("viewer.nav.next_edge"),
            ) {
                out_msgs.push(UiMessage::TriggerControl { control_id: "viewer.nav.next".to_string() });
            }
        }
    });
}

fn handle_canvas_pointer(
    ctx: &egui::Context,
    canvas_rect: Rect,
    resp: &egui::Response,
    has_image: bool,
    out_msgs: &mut Vec<UiMessage>,
) {
    let canvas_size = [canvas_rect.width(), canvas_rect.height()];
    let hover_pos = ctx.input(|i| i.pointer.hover_pos());
    if resp.hovered() {
        let raw_y = ctx.input(raw_wheel_scroll_y);
        if raw_y.abs() > 0.01 {
            out_msgs.push(UiMessage::CloseContextMenu);
            let anchor = hover_pos.map(|p| [p.x - canvas_rect.left(), p.y - canvas_rect.top()]);
            out_msgs.push(UiMessage::CanvasZoomStep { delta: raw_y, canvas_size, anchor });
        }
    }

    if resp.clicked_by(PointerButton::Secondary)
        && let Some(pos) = hover_pos.or_else(|| ctx.input(|i| i.pointer.interact_pos()))
    {
        out_msgs.push(UiMessage::OpenContextMenu { pos: [pos.x, pos.y] });
    } else if resp.clicked_by(PointerButton::Primary) || resp.drag_started() {
        out_msgs.push(UiMessage::CloseContextMenu);
    }

    let dragging = resp.dragged_by(PointerButton::Primary) || resp.dragged_by(PointerButton::Middle);
    if has_image {
        if dragging {
            ctx.set_cursor_icon(CursorIcon::Grabbing);
        } else if resp.hovered() {
            ctx.set_cursor_icon(CursorIcon::Grab);
        }
    }
    if dragging {
        let delta = resp.drag_delta();
        if delta.x.abs() > f32::EPSILON || delta.y.abs() > f32::EPSILON {
            out_msgs.push(UiMessage::CanvasPanBy { dx: delta.x, dy: delta.y, canvas_size });
        }
    }
}

fn raw_wheel_scroll_y(input: &egui::InputState) -> f32 {
    let mut sum = 0.0_f32;
    for ev in &input.events {
        if let Event::MouseWheel { unit, delta, phase, .. } = ev {
            if matches!(phase, TouchPhase::End | TouchPhase::Cancel) {
                continue;
            }
            let dy = match unit {
                MouseWheelUnit::Point => delta.y,
                MouseWheelUnit::Line => delta.y * 50.0,
                MouseWheelUnit::Page => delta.y * 200.0,
            };
            if dy.is_finite() {
                sum += dy;
            }
        }
    }
    sum
}

fn paint_status_placeholder(ui: &mut egui::Ui, rect: Rect, tokens: ThemeTokens, snap: &UiSnapshot) {
    let (msg, color) = match snap.viewer.load_status {
        LoadStatus::Loading => (snap.ui.tr("viewer.canvas.decoding"), tokens.text),
        LoadStatus::Error => {
            let err = snap.viewer.load_error.as_deref().unwrap_or("");
            (format!("{}\n{err}", snap.ui.tr("viewer.canvas.error_title")), tokens.danger)
        }
        LoadStatus::Idle | LoadStatus::Ready => (
            format!("{}\n{}", snap.ui.tr("viewer.canvas.empty_title"), snap.ui.tr("viewer.canvas.empty_hint")),
            tokens.text_muted,
        ),
    };
    ui.painter_at(rect).text(
        rect.center(),
        Align2::CENTER_CENTER,
        msg,
        egui::FontId::proportional(tokens.raw.font_size_lg),
        color,
    );
}

fn paint_loading_badge(ui: &mut egui::Ui, rect: Rect, tokens: ThemeTokens, snap: &UiSnapshot) {
    let badge_rect = Rect::from_min_size(Pos2::new(rect.left() + 12.0, rect.top() + 12.0), Vec2::new(140.0, 28.0));
    let p = ui.painter_at(rect);
    p.rect_filled(badge_rect, 6.0, tokens.surface_alt);
    p.text(
        badge_rect.center(),
        Align2::CENTER_CENTER,
        snap.ui.tr("viewer.canvas.decoding"),
        egui::FontId::proportional(tokens.raw.font_size_sm),
        tokens.text,
    );
}

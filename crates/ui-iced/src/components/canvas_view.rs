use iced::widget::{center, column, container, mouse_area, responsive, row, scrollable, space, stack, text};
use iced::{Alignment, Element, Length, Size, mouse};
use photon_cz_engine::{
    EDGE_NAV_ZONE_WIDTH, IconId, LoadStatus, TILE_CONTENT_PX, choose_lod, compute_edge_nav_overlap,
};
use photon_cz_ui_iced_kit::image_stage::{ImageStage, TileQuad};
use photon_cz_ui_iced_kit::kit::{divider, edge_nav_pill, themed_toolbar, thumb_tile_button};
use photon_cz_ui_iced_kit::theme::ThemeTokens;

use crate::snapshot::{UiMessage, UiSnapshot};

pub fn view<'a>(tokens: ThemeTokens, snap: &'a UiSnapshot, window_id: u64) -> Element<'a, UiMessage> {
    let canvas_area: Element<'a, UiMessage> = responsive(move |bounds| render_canvas(tokens, snap, window_id, bounds))
        .width(Length::Fill)
        .height(Length::Fill)
        .into();

    let locked = snap.is_ui_locked();
    let interactive: Element<'a, UiMessage> = if locked {
        canvas_area
    } else {
        let interaction = if snap.viewer.image.is_some() { mouse::Interaction::Grab } else { mouse::Interaction::Idle };
        mouse_area(canvas_area)
            .on_scroll(UiMessage::CanvasScroll)
            .on_press(UiMessage::CanvasDragStart)
            .on_right_press(UiMessage::OpenContextMenu)
            .on_move(UiMessage::CanvasPointerMove)
            .on_exit(UiMessage::CanvasPointerExit)
            .on_release(UiMessage::CanvasDragEnd)
            .interaction(interaction)
            .into()
    };

    if snap.viewer.filmstrip {
        let strip = filmstrip_bar(tokens, snap, window_id);
        column![interactive, divider(tokens), strip].height(Length::Fill).width(Length::Fill).into()
    } else {
        interactive
    }
}

fn render_canvas<'a>(
    tokens: ThemeTokens,
    snap: &'a UiSnapshot,
    window_id: u64,
    bounds: Size,
) -> Element<'a, UiMessage> {
    let base: Element<'a, UiMessage> = render_image_stage(tokens, snap, bounds);
    let mut layers = vec![base];

    if snap.viewer.load_status == LoadStatus::Loading && snap.viewer.image.is_some() {
        let badge = container(text(snap.ui.tr("viewer.canvas.decoding")).size(tokens.raw.font_size_sm))
            .padding([6, 12])
            .style(move |_| tokens.panel_style());
        layers.push(container(badge).padding(12).into());
    }

    if let Some(nav_overlay) = render_edge_nav(tokens, snap, window_id, bounds) {
        layers.push(nav_overlay);
    }

    container(stack(layers).width(Length::Fill).height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .into()
}

fn render_image_stage<'a>(tokens: ThemeTokens, snap: &'a UiSnapshot, bounds: Size) -> Element<'a, UiMessage> {
    let Some(img) = &snap.viewer.image else {
        return render_placeholder(tokens, snap);
    };

    let Some(handle) = snap.image_handle.clone() else {
        return container(center(text(snap.ui.tr("viewer.canvas.decoding"))))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| tokens.canvas_style())
            .into();
    };

    let zoom = snap.viewer.effective_zoom(bounds.width, bounds.height);
    let draw_w = (img.width as f32) * zoom;
    let draw_h = (img.height as f32) * zoom;
    let rel_img_x = (bounds.width - draw_w) * 0.5 + snap.viewer.pan[0];
    let rel_img_y = (bounds.height - draw_h) * 0.5 + snap.viewer.pan[1];
    let rad = snap.viewer.rotation_deg.to_radians();

    let mut tiles = Vec::new();
    if let Some(pyramid) = &img.pyramid
        && pyramid.len() > 1
    {
        let active_lod = choose_lod(zoom, pyramid.len());
        let overview_lod = (pyramid.len() - 1) as u8;
        if active_lod < overview_lod
            && let Some(mip) = pyramid.get(usize::from(active_lod))
        {
            collect_visible_tiles(
                &mut tiles,
                snap,
                mip,
                img.generation,
                draw_w,
                draw_h,
                rel_img_x,
                rel_img_y,
                rad,
                bounds,
            );
        }
    }

    let stage: Element<'a, UiMessage> = ImageStage {
        overview: handle,
        draw_w,
        draw_h,
        pan: snap.viewer.pan,
        rad,
        mirror_h: false,
        tiles,
        move_quads: Vec::new(),
        above_quads: Vec::new(),
        split_view: None,
    }
    .into();

    container(stage).width(Length::Fill).height(Length::Fill).clip(true).style(move |_| tokens.canvas_style()).into()
}

#[allow(clippy::too_many_arguments)]
fn collect_visible_tiles(
    out: &mut Vec<TileQuad>,
    snap: &UiSnapshot,
    mip: &photon_cz_engine::MipLevel,
    generation: u64,
    draw_w: f32,
    draw_h: f32,
    img_x: f32,
    img_y: f32,
    rad: f32,
    bounds: Size,
) {
    let lvl_w = mip.width.max(1) as f32;
    let lvl_h = mip.height.max(1) as f32;
    let (sin, cos) = rad.sin_cos();
    let img_cx = img_x + draw_w * 0.5;
    let img_cy = img_y + draw_h * 0.5;

    for (&(gen_k, lod_k, tx, ty), (cw, ch, handle)) in &snap.tile_handles {
        if gen_k != generation || lod_k != mip.level {
            continue;
        }
        let u0 = (tx * TILE_CONTENT_PX) as f32 / lvl_w;
        let v0 = (ty * TILE_CONTENT_PX) as f32 / lvl_h;
        let uw = (*cw as f32) / lvl_w;
        let vh = (*ch as f32) / lvl_h;

        let tw = draw_w * uw;
        let th = draw_h * vh;
        let local_cx = -draw_w * 0.5 + (u0 + uw * 0.5) * draw_w;
        let local_cy = -draw_h * 0.5 + (v0 + vh * 0.5) * draw_h;
        let rot_cx = img_cx + local_cx * cos - local_cy * sin;
        let rot_cy = img_cy + local_cx * sin + local_cy * cos;
        let tile_x = rot_cx - tw * 0.5;
        let tile_y = rot_cy - th * 0.5;

        if tile_x > bounds.width + 64.0 || tile_y > bounds.height + 64.0 || tile_x + tw < -64.0 || tile_y + th < -64.0 {
            continue;
        }
        out.push(TileQuad { handle: handle.clone(), rel_x: tile_x, rel_y: tile_y, width: tw, height: th });
    }
}

fn render_placeholder<'a>(tokens: ThemeTokens, snap: &'a UiSnapshot) -> Element<'a, UiMessage> {
    let inner: Element<'a, UiMessage> = match snap.viewer.load_status {
        LoadStatus::Loading => text(snap.ui.tr("viewer.canvas.decoding")).size(16).into(),
        LoadStatus::Error => {
            let err = snap.viewer.load_error.as_deref().unwrap_or("");
            column![
                text(snap.ui.tr("viewer.canvas.error_title")).size(16).color(tokens.danger),
                text(err).size(tokens.raw.font_size_sm).color(tokens.text_muted),
            ]
            .spacing(6)
            .align_x(Alignment::Center)
            .into()
        }
        LoadStatus::Idle | LoadStatus::Ready => column![
            text(snap.ui.tr("viewer.canvas.empty_title")).size(16),
            text(snap.ui.tr("viewer.canvas.empty_hint")).size(tokens.raw.font_size_sm).color(tokens.text_muted),
        ]
        .spacing(6)
        .align_x(Alignment::Center)
        .into(),
    };
    container(center(inner)).width(Length::Fill).height(Length::Fill).style(move |_| tokens.canvas_style()).into()
}

fn render_edge_nav<'a>(
    tokens: ThemeTokens,
    snap: &'a UiSnapshot,
    window_id: u64,
    bounds: Size,
) -> Option<Element<'a, UiMessage>> {
    if snap.is_ui_locked()
        || !snap.ui.show_viewer_controls
        || snap.viewer.playlist.len() <= 1
        || bounds.width < EDGE_NAV_ZONE_WIDTH * 2.5
    {
        return None;
    }
    let canvas_bounds = [0.0, 0.0, bounds.width, bounds.height];
    let (left_overlaps, right_overlaps) = snap
        .viewer
        .rendered_image_bounds(canvas_bounds)
        .map_or((false, false), |img_b| compute_edge_nav_overlap(canvas_bounds, img_b, EDGE_NAV_ZONE_WIDTH));

    let left_hovered = snap.canvas_pointer.is_some_and(|p| p.x <= EDGE_NAV_ZONE_WIDTH);
    let right_hovered = snap.canvas_pointer.is_some_and(|p| p.x >= bounds.width - EDGE_NAV_ZONE_WIDTH);

    let left_visible = !left_overlaps || left_hovered;
    let right_visible = !right_overlaps || right_hovered;
    if !left_visible && !right_visible {
        return None;
    }

    let left_slot: Element<'a, UiMessage> = if left_visible {
        container(center(
            edge_nav_pill(
                tokens,
                IconId::ChevronLeft,
                snap.ui.tr("viewer.nav.prev_edge"),
                window_id,
                "viewer.nav.prev",
                !snap.is_ui_locked(),
            )
            .map(UiMessage::Kit),
        ))
        .width(Length::Fixed(EDGE_NAV_ZONE_WIDTH))
        .height(Length::Fill)
        .into()
    } else {
        space::horizontal().width(EDGE_NAV_ZONE_WIDTH).into()
    };

    let right_slot: Element<'a, UiMessage> = if right_visible {
        container(center(
            edge_nav_pill(
                tokens,
                IconId::ChevronRight,
                snap.ui.tr("viewer.nav.next_edge"),
                window_id,
                "viewer.nav.next",
                !snap.is_ui_locked(),
            )
            .map(UiMessage::Kit),
        ))
        .width(Length::Fixed(EDGE_NAV_ZONE_WIDTH))
        .height(Length::Fill)
        .into()
    } else {
        space::horizontal().width(EDGE_NAV_ZONE_WIDTH).into()
    };

    Some(
        row![left_slot, space::horizontal(), right_slot]
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .into(),
    )
}

fn filmstrip_bar<'a>(tokens: ThemeTokens, snap: &'a UiSnapshot, window_id: u64) -> Element<'a, UiMessage> {
    let mut items = row![].spacing(6).align_y(Alignment::Center);
    if snap.viewer.playlist.is_empty() {
        items = items
            .push(text(snap.ui.tr("viewer.filmstrip.empty")).size(tokens.raw.font_size_sm).color(tokens.text_muted));
    } else {
        let enabled = !snap.is_ui_locked();
        for (idx, entry) in snap.viewer.playlist.iter().enumerate() {
            let active = snap.viewer.current_index == Some(idx);
            let handle = snap.thumb_handles.get(&entry.path).map(|(_, h)| h.clone());
            items = items.push(thumb_tile_button(
                tokens,
                &entry.name,
                handle,
                active,
                enabled,
                UiMessage::SelectPlaylist { window_id, index: idx },
            ));
        }
    }
    themed_toolbar(
        tokens,
        scrollable(items).direction(scrollable::Direction::Horizontal(scrollable::Scrollbar::default())),
    )
}

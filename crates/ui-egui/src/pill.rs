//! Windows Photo Viewer-inspired floating bottom pill control bar for `egui`.

use egui::{Align2, Color32, CornerRadius, CursorIcon, Pos2, Rect, Sense, Shape, Stroke, Vec2, epaint::StrokeKind};
use photon_cz_engine::{ButtonVariant, IconId};
use photon_cz_ui_kit::{
    ButtonInteractState, ButtonModel, IconPrimitive, PillBarLayout, PillBarMetrics, PillBarSpec, icon_primitives,
    resolve_button_style,
};

use crate::snapshot::{UiMessage, UiSnapshot};
use crate::theme::{ThemeTokens, to_color32};

/// Renders any normalized `ui-kit` vector [`IconId`] inside `r` via native `egui::Painter`.
pub fn paint_vector_icon(painter: &egui::Painter, r: Rect, color: Color32, icon: IconId) {
    let dim = r.width().min(r.height());
    let map = |pt: [f32; 2]| Pos2::new(r.left() + pt[0] * r.width(), r.top() + pt[1] * r.height());
    for prim in icon_primitives(icon) {
        match prim {
            IconPrimitive::Segment { a, b, width } => {
                painter.line_segment([map(a), map(b)], Stroke::new((width * dim).max(1.2), color));
            }
            IconPrimitive::CircleStroke { center, radius, width } => {
                painter.circle_stroke(map(center), radius * dim, Stroke::new((width * dim).max(1.2), color));
            }
            IconPrimitive::CircleFill { center, radius } => {
                painter.circle_filled(map(center), (radius * dim).max(1.0), color);
            }
            IconPrimitive::ArcStroke { center, radius, start_deg, end_deg, width } => {
                let c = map(center);
                let rad = radius * dim;
                let steps = 20usize;
                let pts: Vec<Pos2> = (0..=steps)
                    .map(|i| {
                        let t = i as f32 / steps as f32;
                        let a = (start_deg + (end_deg - start_deg) * t).to_radians();
                        Pos2::new(c.x + a.cos() * rad, c.y + a.sin() * rad)
                    })
                    .collect();
                painter.add(Shape::line(pts, Stroke::new((width * dim).max(1.2), color)));
            }
            IconPrimitive::TriangleFill { a, b, c } => {
                painter.add(Shape::convex_polygon(vec![map(a), map(b), map(c)], color, Stroke::NONE));
            }
        }
    }
}

/// Renders a domain-agnostic floating capsule control bar with protruding central orb.
pub fn floating_pill_bar(
    ui: &mut egui::Ui,
    tokens: ThemeTokens,
    snap: &UiSnapshot,
    spec: &PillBarSpec<'_>,
    out_msgs: &mut Vec<UiMessage>,
) {
    let m = PillBarMetrics::default();
    let locked = snap.is_ui_locked() || !ui.is_enabled();
    let has_div = spec.divider_before_last_right && spec.right_items.len() >= 2;
    let layout = PillBarLayout::compute(m, spec.left_items.len(), spec.right_items.len(), has_div);
    let capsule_w = layout.capsule_width;

    let frame =
        egui::Frame::new().fill(tokens.background).stroke(Stroke::NONE).inner_margin(egui::Margin::symmetric(8, 4));
    egui::Panel::bottom("bottom_toolbar").show_separator_line(false).frame(frame).show(ui, |ui| {
        let strip_w = ui.available_width().max(capsule_w);
        let (strip_rect, _) = ui.allocate_exact_size(Vec2::new(strip_w, m.strip_height), Sense::hover());
        let cy = strip_rect.center().y;
        let cx = strip_rect.center().x;

        let cap_rect = Rect::from_center_size(Pos2::new(cx, cy), Vec2::new(capsule_w, m.capsule_height));
        let p = ui.painter_at(strip_rect);
        let cap_r = CornerRadius::same(m.capsule_radius as u8);
        p.rect_filled(cap_rect, cap_r, tokens.surface);
        p.rect_stroke(cap_rect, cap_r, Stroke::new(tokens.raw.border_width, tokens.border), StrokeKind::Inside);

        let mut x = cap_rect.left() + m.capsule_pad_x;
        for (idx, item) in spec.left_items.iter().enumerate() {
            if idx > 0 {
                x += m.item_spacing;
            }
            let r = Rect::from_center_size(Pos2::new(x + m.icon_btn_size * 0.5, cy), Vec2::splat(m.icon_btn_size));
            paint_pill_icon_btn(
                ui,
                tokens,
                snap,
                r,
                item.control_id,
                item.active,
                item.is_danger,
                locked,
                m.icon_draw_px,
                out_msgs,
            );
            x += m.icon_btn_size;
        }
        if !spec.left_items.is_empty() {
            x += m.wing_gap;
        }

        // Center [Prev | Orb | Next] cluster: orb is painted last so it rises cleanly over the capsule.
        let prev_rect = Rect::from_min_size(
            Pos2::new(x, cy - m.nav_wing_height * 0.5),
            Vec2::new(m.nav_wing_width, m.nav_wing_height),
        );
        let next_rect = Rect::from_min_size(
            Pos2::new(prev_rect.right() + layout.center_gap, cy - m.nav_wing_height * 0.5),
            Vec2::new(m.nav_wing_width, m.nav_wing_height),
        );

        paint_nav_wing(ui, tokens, snap, prev_rect, spec.prev_id, true, locked, m, out_msgs);
        paint_nav_wing(ui, tokens, snap, next_rect, spec.next_id, false, locked, m, out_msgs);

        x = next_rect.right() + if spec.right_items.is_empty() { 0.0 } else { m.wing_gap };
        let last_idx = spec.right_items.len().saturating_sub(1);
        for (idx, item) in spec.right_items.iter().enumerate() {
            if idx > 0 {
                if has_div && idx == last_idx {
                    let div_x = x + m.div_gap;
                    p.line_segment(
                        [Pos2::new(div_x, cy - m.divider_height * 0.5), Pos2::new(div_x, cy + m.divider_height * 0.5)],
                        Stroke::new(1.0, tokens.border),
                    );
                    x += m.div_gap * 2.0 + 1.0;
                } else {
                    x += m.item_spacing;
                }
            }
            let r = Rect::from_center_size(Pos2::new(x + m.icon_btn_size * 0.5, cy), Vec2::splat(m.icon_btn_size));
            paint_pill_icon_btn(
                ui,
                tokens,
                snap,
                r,
                item.control_id,
                item.active,
                item.is_danger,
                locked,
                m.icon_draw_px,
                out_msgs,
            );
            x += m.icon_btn_size;
        }

        let orb_rect =
            Rect::from_center_size(Pos2::new(cap_rect.left() + layout.orb_center_x, cy), Vec2::splat(m.orb_size));
        paint_center_orb(ui, tokens, snap, orb_rect, spec.orb_id, spec.orb_active, locked, m.orb_icon_px, out_msgs);
    });
}

#[allow(clippy::too_many_arguments)]
fn paint_pill_icon_btn(
    ui: &mut egui::Ui,
    tokens: ThemeTokens,
    snap: &UiSnapshot,
    rect: Rect,
    control_id: &str,
    active: bool,
    is_danger: bool,
    locked: bool,
    icon_px: f32,
    out_msgs: &mut Vec<UiMessage>,
) {
    let model = ButtonModel::from_control(snap.control(control_id), control_id, active);
    let enabled = model.enabled && !locked;
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let mut resp = ui.interact(rect, ui.scope_id().with(("pill", control_id)), sense);
    if enabled && resp.hovered() {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }

    let state = button_state(enabled, &resp);
    let variant = if is_danger {
        ButtonVariant::Danger
    } else if active {
        ButtonVariant::Primary
    } else {
        ButtonVariant::Ghost
    };
    let style = resolve_button_style(&tokens.raw, variant, active, state);
    let p = ui.painter_at(rect);

    let cr = CornerRadius::same((rect.height() * 0.5) as u8);
    if is_danger {
        let hovered_or_down = matches!(state, ButtonInteractState::Hovered | ButtonInteractState::Pressed);
        if hovered_or_down {
            p.rect_filled(rect, cr, to_color32(style.background));
        }
        let icon_color = if !enabled {
            tokens.text_muted
        } else if hovered_or_down {
            to_color32(style.text_color)
        } else {
            tokens.danger
        };
        if let Some(icon) = model.icon {
            paint_vector_icon(&p, Rect::from_center_size(rect.center(), Vec2::splat(icon_px)), icon_color, icon);
        }
    } else {
        if style.background.a > 0 {
            p.rect_filled(rect, cr, to_color32(style.background));
        }
        if style.border_color.a > 0 && active {
            p.rect_stroke(rect, cr, Stroke::new(1.0, to_color32(style.border_color)), StrokeKind::Inside);
        }
        if let Some(icon) = model.icon {
            paint_vector_icon(
                &p,
                Rect::from_center_size(rect.center(), Vec2::splat(icon_px)),
                to_color32(style.text_color),
                icon,
            );
        }
    }

    if let Some(tip) = model.tooltip {
        resp = resp.on_hover_text(tip);
    }
    if enabled && resp.clicked() {
        out_msgs.push(UiMessage::TriggerControl { control_id: model.id });
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_nav_wing(
    ui: &mut egui::Ui,
    tokens: ThemeTokens,
    snap: &UiSnapshot,
    rect: Rect,
    control_id: &str,
    is_left: bool,
    locked: bool,
    m: PillBarMetrics,
    out_msgs: &mut Vec<UiMessage>,
) {
    let model = ButtonModel::from_control(snap.control(control_id), control_id, false);
    let enabled = model.enabled && !locked;
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let mut resp = ui.interact(rect, ui.scope_id().with(("wing", control_id)), sense);
    if enabled && resp.hovered() {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    let state = button_state(enabled, &resp);
    let style = resolve_button_style(&tokens.raw, ButtonVariant::Secondary, false, state);
    let r = m.nav_wing_radius as u8;
    let cr =
        if is_left { CornerRadius { nw: r, sw: r, ne: 0, se: 0 } } else { CornerRadius { nw: 0, sw: 0, ne: r, se: r } };
    let p = ui.painter_at(rect);
    p.rect_filled(rect, cr, to_color32(style.background));
    p.rect_stroke(rect, cr, Stroke::new(tokens.raw.border_width, to_color32(style.border_color)), StrokeKind::Inside);

    if let Some(icon) = model.icon {
        let shift_x = if is_left { -2.0 } else { 2.0 };
        let icon_rect =
            Rect::from_center_size(Pos2::new(rect.center().x + shift_x, rect.center().y), Vec2::splat(m.icon_draw_px));
        paint_vector_icon(&p, icon_rect, to_color32(style.text_color), icon);
    }
    if let Some(tip) = model.tooltip {
        resp = resp.on_hover_text(tip);
    }
    if enabled && resp.clicked() {
        out_msgs.push(UiMessage::TriggerControl { control_id: model.id });
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_center_orb(
    ui: &mut egui::Ui,
    tokens: ThemeTokens,
    snap: &UiSnapshot,
    rect: Rect,
    orb_id: &str,
    orb_active: bool,
    locked: bool,
    icon_px: f32,
    out_msgs: &mut Vec<UiMessage>,
) {
    let model = ButtonModel::from_control(snap.control(orb_id), orb_id, orb_active);
    let enabled = model.enabled && !locked;
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let mut resp = ui.interact(rect, ui.scope_id().with("center_orb"), sense);
    if enabled && resp.hovered() {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    let state = button_state(enabled, &resp);
    let style = resolve_button_style(&tokens.raw, ButtonVariant::Primary, true, state);

    let p = ui.painter_at(rect.expand(3.0));
    let radius = rect.width() * 0.5;
    let center = rect.center();

    // Crisp outer halo ring matching the Windows Photo Viewer central orb rim.
    p.circle_filled(center, radius, tokens.surface);
    p.circle_stroke(center, radius, Stroke::new(1.0, tokens.border));
    let inner_r = (radius - 2.0).max(8.0);
    p.circle_filled(center, inner_r, to_color32(style.background));
    if enabled {
        let rim = Color32::from_rgba_unmultiplied(255, 255, 255, 72);
        p.circle_stroke(center, inner_r - 0.5, Stroke::new(1.0, rim));
    }

    if let Some(icon) = model.icon {
        let shift = if matches!(icon, IconId::Play) { 1.5 } else { 0.0 };
        let icon_rect = Rect::from_center_size(Pos2::new(center.x + shift, center.y), Vec2::splat(icon_px));
        paint_vector_icon(&p, icon_rect, to_color32(style.text_color), icon);
    }
    if let Some(tip) = model.tooltip {
        resp = resp.on_hover_text(tip);
    }
    if enabled && resp.clicked() {
        out_msgs.push(UiMessage::TriggerControl { control_id: model.id });
    }
}

fn button_state(enabled: bool, resp: &egui::Response) -> ButtonInteractState {
    let _ = Align2::CENTER_CENTER;
    if !enabled {
        ButtonInteractState::Disabled
    } else if resp.is_pointer_button_down_on() {
        ButtonInteractState::Pressed
    } else if resp.hovered() {
        ButtonInteractState::Hovered
    } else {
        ButtonInteractState::Normal
    }
}

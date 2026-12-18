//! Hot-path navigation for the secondary Multi-View / Split View pane.
//!
//! Mutates `snapshot.split_view` directly during drags/scrolls (never triggering
//! a full `refresh_snapshot()`) and persists the 3 camera fields to `PainterState`
//! on discrete completion.

use iced::{Point, Task, mouse};
use photon_painter_engine::{CanvasControlScheme, PainterState};
use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};

use crate::PainterApp;
use crate::components::workspace::PainterMsg;

const MIN_ZOOM: f32 = 0.05;
const MAX_ZOOM: f32 = 32.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum SplitViewDrag {
    #[default]
    None,
    Pan(Point),
    Rotate {
        last_x: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SplitScrollAction {
    Zoom,
    Pan,
}

pub(crate) const fn classify_split_scroll(
    scheme: CanvasControlScheme,
    alt: bool,
    command: bool,
    shift: bool,
) -> SplitScrollAction {
    if alt || (scheme.scroll_zooms_by_default() && !command && !shift) {
        SplitScrollAction::Zoom
    } else {
        SplitScrollAction::Pan
    }
}

pub(crate) const fn starts_split_rotate(
    scheme: CanvasControlScheme,
    btn: mouse::Button,
    shift: bool,
    space_held: bool,
) -> bool {
    shift
        && scheme.allows_space_rotate_drag()
        && (matches!(btn, mouse::Button::Middle) || (matches!(btn, mouse::Button::Left) && space_held))
}

fn normalize_deg(deg: f32) -> f32 {
    let mut d = (deg + 180.0).rem_euclid(360.0) - 180.0;
    if d <= -180.0 {
        d += 360.0;
    }
    d
}

impl PainterApp {
    pub(crate) fn handle_split_stage_pointer(&mut self, ev: StagePointerEvent) -> Task<PainterMsg> {
        let mut persist = false;
        match ev.kind {
            StagePointerKind::Pressed(btn) => {
                if starts_split_rotate(
                    self.snapshot.canvas_control_scheme,
                    btn,
                    self.modifiers.shift(),
                    self.space_held,
                ) {
                    self.split_view_drag = SplitViewDrag::Rotate { last_x: ev.stage_pos.x };
                } else if matches!(btn, mouse::Button::Left | mouse::Button::Middle) {
                    self.split_view_drag = SplitViewDrag::Pan(ev.stage_pos);
                }
            }
            StagePointerKind::Moved => match self.split_view_drag {
                SplitViewDrag::None => {}
                SplitViewDrag::Pan(prev) => {
                    self.snapshot.split_view.pan[0] += ev.stage_pos.x - prev.x;
                    self.snapshot.split_view.pan[1] += ev.stage_pos.y - prev.y;
                    self.split_view_drag = SplitViewDrag::Pan(ev.stage_pos);
                }
                SplitViewDrag::Rotate { last_x } => {
                    let dx = ev.stage_pos.x - last_x;
                    self.snapshot.split_view.rotation_deg =
                        normalize_deg(self.snapshot.split_view.rotation_deg + dx * 0.4);
                    self.split_view_drag = SplitViewDrag::Rotate { last_x: ev.stage_pos.x };
                }
            },
            StagePointerKind::Released(_) => {
                persist = self.split_view_drag != SplitViewDrag::None;
                self.split_view_drag = SplitViewDrag::None;
            }
            StagePointerKind::Scrolled(delta) => {
                persist = self.handle_split_scroll(delta, ev);
            }
            StagePointerKind::ScrollbarPan([dx, dy]) => {
                self.snapshot.split_view.pan[0] += dx;
                self.snapshot.split_view.pan[1] += dy;
                persist = true;
            }
            StagePointerKind::TouchTransform { pan_dx, pan_dy, zoom_factor, rotate_rad, .. } => {
                let current =
                    self.snapshot.split_view.zoom.unwrap_or_else(|| self.compute_fit_zoom(ev.stage_size)).max(MIN_ZOOM);
                self.snapshot.split_view.zoom = Some((current * zoom_factor).clamp(MIN_ZOOM, MAX_ZOOM));
                self.snapshot.split_view.pan[0] += pan_dx;
                self.snapshot.split_view.pan[1] += pan_dy;
                if rotate_rad.abs() > 1e-4 {
                    self.snapshot.split_view.rotation_deg =
                        normalize_deg(self.snapshot.split_view.rotation_deg + rotate_rad.to_degrees());
                }
            }
            StagePointerKind::TouchCancelStroke | StagePointerKind::SplitDividerDragged(_) => {}
        }
        if persist {
            self.sync_split_view_to_session();
        }
        Task::none()
    }

    fn handle_split_scroll(&mut self, delta: mouse::ScrollDelta, ev: StagePointerEvent) -> bool {
        let (dx, dy) = match delta {
            mouse::ScrollDelta::Lines { x, y } => (x * 60.0, y * 60.0),
            mouse::ScrollDelta::Pixels { x, y } => (x, y),
        };
        if dx.abs() <= 0.1 && dy.abs() <= 0.1 {
            return false;
        }
        let scheme = self.snapshot.canvas_control_scheme;
        match classify_split_scroll(scheme, self.modifiers.alt(), self.modifiers.command(), self.modifiers.shift()) {
            SplitScrollAction::Zoom => {
                if dy.abs() <= 0.1 {
                    return false;
                }
                let current =
                    self.snapshot.split_view.zoom.unwrap_or_else(|| self.compute_fit_zoom(ev.stage_size)).max(MIN_ZOOM);
                let factor = (1.15_f32).powf(dy / 60.0);
                self.snapshot.split_view.zoom = Some((current * factor).clamp(MIN_ZOOM, MAX_ZOOM));
                true
            }
            SplitScrollAction::Pan => {
                let (px, py) = if scheme.scroll_zooms_by_default() {
                    if self.modifiers.command() { (0.0, dy) } else { (dy, 0.0) }
                } else if self.modifiers.command() {
                    (dy, 0.0)
                } else if self.modifiers.shift() {
                    (dx * 3.0, dy * 3.0)
                } else {
                    (dx, dy)
                };
                self.snapshot.split_view.pan[0] += px;
                self.snapshot.split_view.pan[1] += py;
                true
            }
        }
    }

    fn sync_split_view_to_session(&self) {
        let sv = self.snapshot.split_view;
        if let Ok(mut guard) = self.session.lock()
            && let Ok(ws) = guard.slot_mut::<PainterState>()
        {
            ws.split_view_zoom = sv.zoom;
            ws.split_view_pan = sv.pan;
            ws.split_view_rotation_deg = sv.rotation_deg;
        }
    }
}

#[cfg(test)]
mod tests {
    use iced::mouse;
    use photon_painter_engine::CanvasControlScheme;

    use super::{SplitScrollAction, classify_split_scroll, starts_split_rotate};

    #[test]
    fn split_scroll_respects_all_three_schemes() {
        assert_eq!(classify_split_scroll(CanvasControlScheme::Krita, false, false, false), SplitScrollAction::Zoom);
        assert_eq!(classify_split_scroll(CanvasControlScheme::Hybrid, false, false, false), SplitScrollAction::Zoom);
        assert_eq!(classify_split_scroll(CanvasControlScheme::Photoshop, false, false, false), SplitScrollAction::Pan);
        assert_eq!(classify_split_scroll(CanvasControlScheme::Photoshop, true, false, false), SplitScrollAction::Zoom);
        assert_eq!(classify_split_scroll(CanvasControlScheme::Krita, false, true, false), SplitScrollAction::Pan);
    }

    #[test]
    fn split_rotate_respects_all_three_schemes() {
        assert!(starts_split_rotate(CanvasControlScheme::Krita, mouse::Button::Middle, true, false));
        assert!(starts_split_rotate(CanvasControlScheme::Hybrid, mouse::Button::Left, true, true));
        assert!(!starts_split_rotate(CanvasControlScheme::Photoshop, mouse::Button::Middle, true, false));
        assert!(!starts_split_rotate(CanvasControlScheme::Krita, mouse::Button::Left, true, false));
    }
}

//! Pure, domain-agnostic touch gesture state machine shared by iced canvas stages (`L5`).
//! Tracks finger ids in stage-local pixels and emits semantic actions only (no widget/engine state).

use std::collections::BTreeMap;

use iced::Point;

/// Rotation stays locked until the cumulative twist exceeds this angle (radians, ~8 degrees).
pub const ROTATION_UNLOCK_RAD: f32 = 0.14;
/// Distances below this value (pixels) never produce a pinch zoom factor.
pub const MIN_PINCH_DIST_PX: f32 = 8.0;

/// Raw finger input; `at_ms` is a monotonic millisecond timestamp supplied by the host.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TouchInput {
    FingerPressed { finger_id: u64, position: Point, at_ms: u64, inside: bool },
    FingerMoved { finger_id: u64, position: Point },
    FingerLifted { finger_id: u64, position: Point },
    FingerLost { finger_id: u64, position: Point },
}

/// Semantic gesture output consumed by the host shell (`L6`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TouchAction {
    DrawPress {
        pos: Point,
    },
    DrawMove {
        pos: Point,
    },
    DrawRelease {
        pos: Point,
    },
    /// A second finger interrupted a stroke: roll it back before starting the navigation gesture.
    CancelStrokeAndStartTransform,
    TransformDelta {
        pan_dx: f32,
        pan_dy: f32,
        zoom_factor: f32,
        pivot: Point,
        rotate_rad: f32,
    },
}

/// Current gesture phase (also useful for widget mouse/touch arbitration).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum TouchPhase {
    #[default]
    Idle,
    SingleFingerDraw {
        finger_id: u64,
        start_pos: Point,
        started_at_ms: u64,
    },
    TwoFingerTransform {
        f1: u64,
        f2: u64,
        prev_mid: Point,
        prev_dist: f32,
        prev_angle: f32,
        rotation_unlocked: bool,
        cumulative_twist: f32,
    },
    /// One of the transforming fingers lifted: ignore moves until every finger leaves.
    AwaitingAllLift,
}

#[derive(Default)]
pub struct TouchGestureTracker {
    fingers: BTreeMap<u64, Point>,
    phase: TouchPhase,
}

impl TouchGestureTracker {
    pub fn phase(&self) -> &TouchPhase {
        &self.phase
    }
    pub fn is_active(&self) -> bool {
        !matches!(self.phase, TouchPhase::Idle)
    }

    pub fn update(&mut self, input: TouchInput) -> Vec<TouchAction> {
        match input {
            TouchInput::FingerPressed { finger_id, position, at_ms, inside } => {
                if !inside {
                    return Vec::new();
                }
                self.fingers.insert(finger_id, position);
                self.on_pressed(finger_id, position, at_ms)
            }
            TouchInput::FingerMoved { finger_id, position } => {
                if self.fingers.insert(finger_id, position).is_none() {
                    return Vec::new();
                }
                self.on_moved(finger_id, position)
            }
            TouchInput::FingerLifted { finger_id, position } | TouchInput::FingerLost { finger_id, position } => {
                self.on_lifted(finger_id, position)
            }
        }
    }

    fn on_pressed(&mut self, finger_id: u64, pos: Point, at_ms: u64) -> Vec<TouchAction> {
        match self.phase.clone() {
            TouchPhase::Idle => {
                self.phase = TouchPhase::SingleFingerDraw { finger_id, start_pos: pos, started_at_ms: at_ms };
                vec![TouchAction::DrawPress { pos }]
            }
            TouchPhase::SingleFingerDraw { finger_id: first, .. } => {
                self.begin_transform(first, finger_id);
                vec![TouchAction::CancelStrokeAndStartTransform]
            }
            _ => Vec::new(),
        }
    }
    fn on_moved(&mut self, finger_id: u64, pos: Point) -> Vec<TouchAction> {
        let phase = self.phase.clone();
        match phase {
            TouchPhase::SingleFingerDraw { finger_id: active, .. } if active == finger_id => {
                vec![TouchAction::DrawMove { pos }]
            }
            TouchPhase::TwoFingerTransform {
                f1,
                f2,
                prev_mid,
                prev_dist,
                prev_angle,
                rotation_unlocked,
                cumulative_twist,
            } if finger_id == f1 || finger_id == f2 => {
                // Always derive geometry from f1 -> f2: using "other -> moved" would flip the
                // angle by PI when the *other* finger moves and unlock rotation spuriously.
                let p1 = self.fingers.get(&f1).copied().unwrap_or(pos);
                let p2 = self.fingers.get(&f2).copied().unwrap_or(pos);
                let (mid, dist, angle) = geometry(p1, p2);
                let zoom_factor =
                    if prev_dist >= MIN_PINCH_DIST_PX && dist >= MIN_PINCH_DIST_PX { dist / prev_dist } else { 1.0 };
                let twist = wrap_angle(angle - prev_angle);
                let (rotate_rad, unlocked) = Self::rotation_delta(rotation_unlocked, cumulative_twist, twist);
                self.update_transform_baseline(mid, dist, angle, unlocked, cumulative_twist + twist);
                vec![TouchAction::TransformDelta {
                    pan_dx: mid.x - prev_mid.x,
                    pan_dy: mid.y - prev_mid.y,
                    zoom_factor,
                    pivot: mid,
                    rotate_rad,
                }]
            }
            _ => Vec::new(),
        }
    }
    fn rotation_delta(rotation_unlocked: bool, cumulative_twist: f32, twist: f32) -> (f32, bool) {
        let total = cumulative_twist + twist;
        let unlocked = rotation_unlocked || total.abs() > ROTATION_UNLOCK_RAD;
        (
            if rotation_unlocked {
                twist
            } else if unlocked {
                total
            } else {
                0.0
            },
            unlocked,
        )
    }
    fn update_transform_baseline(&mut self, mid: Point, dist: f32, angle: f32, unlocked: bool, twist_total: f32) {
        if let TouchPhase::TwoFingerTransform {
            prev_mid,
            prev_dist,
            prev_angle,
            rotation_unlocked,
            cumulative_twist,
            ..
        } = &mut self.phase
        {
            (*prev_mid, *prev_dist, *prev_angle, *rotation_unlocked) = (mid, dist, angle, unlocked);
            *cumulative_twist = if unlocked { 0.0 } else { twist_total };
        }
    }
    fn on_lifted(&mut self, finger_id: u64, pos: Point) -> Vec<TouchAction> {
        self.fingers.remove(&finger_id);
        match self.phase.clone() {
            TouchPhase::SingleFingerDraw { finger_id: active, .. } if active == finger_id => {
                self.phase = TouchPhase::Idle;
                vec![TouchAction::DrawRelease { pos }]
            }
            TouchPhase::TwoFingerTransform { f1, f2, .. } if finger_id == f1 || finger_id == f2 => {
                self.phase = TouchPhase::AwaitingAllLift;
                Vec::new()
            }
            TouchPhase::AwaitingAllLift if self.fingers.is_empty() => {
                self.phase = TouchPhase::Idle;
                Vec::new()
            }
            _ => Vec::new(),
        }
    }
    fn begin_transform(&mut self, f1: u64, f2: u64) {
        let p1 = self.fingers.get(&f1).copied().unwrap_or(Point::ORIGIN);
        let p2 = self.fingers.get(&f2).copied().unwrap_or(Point::ORIGIN);
        let (prev_mid, prev_dist, prev_angle) = geometry(p1, p2);
        self.phase = TouchPhase::TwoFingerTransform {
            f1,
            f2,
            prev_mid,
            prev_dist,
            prev_angle,
            rotation_unlocked: false,
            cumulative_twist: 0.0,
        };
    }
}

fn geometry(a: Point, b: Point) -> (Point, f32, f32) {
    let mid = Point::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    (mid, dx.hypot(dy), dy.atan2(dx))
}

fn wrap_angle(delta: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    let mut wrapped = delta % tau;
    if wrapped > std::f32::consts::PI {
        wrapped -= tau;
    }
    if wrapped <= -std::f32::consts::PI {
        wrapped += tau;
    }
    wrapped
}

#[cfg(test)]
mod tests {
    use super::{TouchAction, TouchGestureTracker, TouchInput};
    use iced::Point;
    type Delta = (f32, f32, f32, Point, f32);
    fn press(t: &mut TouchGestureTracker, id: u64, x: f32, y: f32) -> Vec<TouchAction> {
        t.update(TouchInput::FingerPressed { finger_id: id, position: Point::new(x, y), at_ms: 0, inside: true })
    }
    fn move_to(t: &mut TouchGestureTracker, id: u64, x: f32, y: f32) -> Vec<TouchAction> {
        t.update(TouchInput::FingerMoved { finger_id: id, position: Point::new(x, y) })
    }
    fn delta(a: &[TouchAction]) -> Delta {
        match a.first() {
            Some(TouchAction::TransformDelta { pan_dx, pan_dy, zoom_factor, pivot, rotate_rad }) => {
                (*pan_dx, *pan_dy, *zoom_factor, *pivot, *rotate_rad)
            }
            _ => (f32::NAN, f32::NAN, f32::NAN, Point::new(f32::NAN, f32::NAN), f32::NAN),
        }
    }
    #[test]
    fn single_finger_press_move_release_draws() {
        let mut t = TouchGestureTracker::default();
        assert_eq!(press(&mut t, 1, 10.0, 20.0), vec![TouchAction::DrawPress { pos: Point::new(10.0, 20.0) }]);
        assert_eq!(move_to(&mut t, 1, 12.0, 22.0), vec![TouchAction::DrawMove { pos: Point::new(12.0, 22.0) }]);
        let release = t.update(TouchInput::FingerLifted { finger_id: 1, position: Point::new(12.0, 22.0) });
        assert_eq!(release, vec![TouchAction::DrawRelease { pos: Point::new(12.0, 22.0) }]);
        assert!(!t.is_active());
    }
    #[test]
    fn second_finger_cancels_stroke_and_enters_transform() {
        let mut t = TouchGestureTracker::default();
        let _ = press(&mut t, 1, 100.0, 100.0);
        assert_eq!(press(&mut t, 2, 300.0, 100.0), vec![TouchAction::CancelStrokeAndStartTransform]);
        assert!(matches!(t.phase(), super::TouchPhase::TwoFingerTransform { f1: 1, f2: 2, .. }));
        assert!(matches!(&move_to(&mut t, 2, 320.0, 100.0)[0], TouchAction::TransformDelta { .. }));
    }
    #[test]
    fn pinch_zoom_uses_midpoint_without_rotation_below_threshold() {
        let mut t = TouchGestureTracker::default();
        let _ = (press(&mut t, 1, 100.0, 100.0), press(&mut t, 2, 300.0, 100.0));
        let (dx, dy, zoom, pivot, rot) = delta(&move_to(&mut t, 2, 400.0, 100.0));
        assert!((zoom - 1.5).abs() < 1e-5 && (dx - 50.0).abs() < 1e-5 && dy.abs() < 1e-5 && rot.abs() < 1e-6);
        assert!((pivot.x - 250.0).abs() < 1e-5 && (pivot.y - 100.0).abs() < 1e-5);
        let (dx, _, zoom, pivot, rot) = delta(&move_to(&mut t, 1, 200.0, 100.0));
        assert!((dx - 50.0).abs() < 1e-3 && (zoom - (200.0 / 300.0)).abs() < 1e-5);
        assert!((pivot.x - 300.0).abs() < 1e-5 && rot.abs() < 1e-6, "moving f1 must not twist");
        let mut tiny = TouchGestureTracker::default();
        let outside = TouchInput::FingerPressed { finger_id: 1, position: Point::ORIGIN, at_ms: 0, inside: false };
        assert!(tiny.update(outside).is_empty() && !tiny.is_active());
        let _ = (press(&mut tiny, 1, 100.0, 100.0), press(&mut tiny, 2, 104.0, 100.0));
        assert_eq!(delta(&move_to(&mut tiny, 2, 106.0, 100.0)).2, 1.0);
    }
    #[test]
    fn twist_beyond_threshold_unlocks_rotation() {
        let mut t = TouchGestureTracker::default();
        let _ = (press(&mut t, 1, 100.0, 100.0), press(&mut t, 2, 300.0, 100.0));
        let small = std::f32::consts::PI / 90.0;
        let (dx, dy) = (small.cos() * 200.0, small.sin() * 200.0);
        assert!(delta(&move_to(&mut t, 2, 100.0 + dx, 100.0 + dy)).4.abs() < 1e-6);
        let big = 0.3_f32;
        let (dx, dy) = (big.cos() * 200.0, big.sin() * 200.0);
        assert!((delta(&move_to(&mut t, 2, 100.0 + dx, 100.0 + dy)).4 - big).abs() < 1e-4);
        assert!(delta(&move_to(&mut t, 2, 100.0 + dx, 100.0 + dy)).4.abs() < 1e-6);
    }
    #[test]
    fn lifting_one_finger_emits_no_stray_draw_until_all_lift() {
        let mut t = TouchGestureTracker::default();
        let _ = (press(&mut t, 1, 100.0, 100.0), press(&mut t, 2, 300.0, 100.0));
        assert!(t.update(TouchInput::FingerLifted { finger_id: 2, position: Point::new(300.0, 100.0) }).is_empty());
        assert!(move_to(&mut t, 1, 500.0, 500.0).is_empty());
        assert!(t.update(TouchInput::FingerLifted { finger_id: 1, position: Point::new(500.0, 500.0) }).is_empty());
        assert!(!t.is_active());
        assert_eq!(press(&mut t, 3, 10.0, 20.0), vec![TouchAction::DrawPress { pos: Point::new(10.0, 20.0) }]);
    }
    #[test]
    fn finger_lost_cleans_up_both_phases() {
        let mut t = TouchGestureTracker::default();
        let _ = press(&mut t, 1, 10.0, 20.0);
        let lost = t.update(TouchInput::FingerLost { finger_id: 1, position: Point::new(30.0, 40.0) });
        assert_eq!(lost, vec![TouchAction::DrawRelease { pos: Point::new(30.0, 40.0) }]);
        let _ = (press(&mut t, 2, 100.0, 100.0), press(&mut t, 3, 300.0, 100.0));
        let _ = t.update(TouchInput::FingerLost { finger_id: 2, position: Point::new(100.0, 100.0) });
        let _ = t.update(TouchInput::FingerLost { finger_id: 3, position: Point::new(300.0, 100.0) });
        assert!(!t.is_active());
    }
}

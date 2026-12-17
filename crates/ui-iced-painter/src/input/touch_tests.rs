//! Touch gesture integration tests: stroke rollback and direct viewport camera updates (`L6`).

use std::sync::{Arc, Mutex};

use iced::{Point, Size, mouse};
use photon_painter_engine::{CanvasControlScheme, CommandInvocation, LayerKind, PainterDocumentSlot, Session};
use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind};
use serde_json::json;

use crate::{PainterApp, SharedSession};

fn pointer(app: &mut PainterApp, kind: StagePointerKind, doc_pos: [f64; 2]) {
    let _ = app.handle_stage_pointer(StagePointerEvent {
        kind,
        doc_pos,
        stage_pos: Point::new(doc_pos[0] as f32, doc_pos[1] as f32),
        stage_size: Size::new(1000.0, 800.0),
    });
}

fn pixel(session: &SharedSession, x: i32, y: i32) -> Option<[u8; 4]> {
    session.lock().ok().and_then(|g| {
        g.slot::<PainterDocumentSlot>().ok().and_then(|docs| {
            docs.active_doc().and_then(|doc| {
                doc.active_layer().and_then(|layer| match &layer.kind {
                    LayerKind::Raster(surface) => Some(surface.read_pixel(x, y)),
                    _ => None,
                })
            })
        })
    })
}

#[test]
fn touch_cancel_rolls_back_the_first_finger_dab_without_a_stray_dot() {
    let session = Arc::new(Mutex::new(Session::painter()));
    let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
    app.exec(
        "test.new",
        CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64, "transparent": true })),
    );
    app.exec("test.brush", CommandInvocation::new("painter.tool.select", json!({ "tool": "brush" })));

    let before = pixel(&session, 12, 12);
    assert_eq!(before, Some([0, 0, 0, 0]));
    let history_before = session.lock().map_or(0, |g| g.history_entries().len());

    // 1st finger begins a stroke: the initial dab is stamped immediately (0 ms lag).
    pointer(&mut app, StagePointerKind::Pressed(mouse::Button::Left), [12.0, 12.0]);
    let during = pixel(&session, 12, 12);
    assert!(during.is_some_and(|rgba| rgba[3] > 0), "the first finger should paint instantly");

    // 2nd finger interrupts: the L5 tracker emits TouchCancelStroke instead of a draw release.
    pointer(&mut app, StagePointerKind::TouchCancelStroke, [40.0, 12.0]);
    assert_eq!(pixel(&session, 12, 12), before, "pre_tiles are restored on cancel");
    assert!(!app.painting, "the cancelled stroke cannot be ended again");

    // A late release (or synthesized mouse-up) must not commit any stray mark.
    pointer(&mut app, StagePointerKind::Released(mouse::Button::Left), [40.0, 12.0]);
    assert_eq!(pixel(&session, 12, 12), before);
    assert_eq!(session.lock().map_or(0, |g| g.history_entries().len()), history_before);
}

#[test]
fn touch_transform_updates_camera_hot_path_in_all_control_schemes() {
    let session = Arc::new(Mutex::new(Session::painter()));
    let (mut app, _) = PainterApp::boot(Arc::clone(&session), 0, [1000.0, 800.0]);
    app.exec("test.new", CommandInvocation::new("painter.doc.new", json!({ "width": 64, "height": 64 })));

    for scheme in CanvasControlScheme::ALL {
        app.exec(
            "test.scheme",
            CommandInvocation::new("settings.apply", json!({ "canvas_control_scheme": scheme.id() })),
        );
        app.exec("test.reset", CommandInvocation::new("painter.view.resetAll", json!({})));
        assert_eq!(app.snapshot.canvas_control_scheme, *scheme);

        // Pivot at stage center keeps anchored zoom from perturbing the asserted pan delta.
        pointer(
            &mut app,
            StagePointerKind::TouchTransform {
                pan_dx: 12.0,
                pan_dy: -5.0,
                zoom_factor: 1.25,
                pivot: Point::new(500.0, 400.0),
                rotate_rad: 0.2,
            },
            [0.0, 0.0],
        );

        let view = app.snapshot.active_doc.as_ref();
        let pan = view.map_or([0.0, 0.0], |d| d.pan);
        let zoom = view.and_then(|d| d.zoom_override);
        let rotation = view.map_or(0.0, |d| d.view_rotation_deg);
        assert!((pan[0] - 12.0).abs() < 0.01 && (pan[1] + 5.0).abs() < 0.01, "{scheme:?}: pan");
        assert!((zoom.unwrap_or(0.0) - 5.0).abs() < 0.01, "{scheme:?}: zoom");
        assert!((rotation - 0.2_f32.to_degrees()).abs() < 0.01, "{scheme:?}: rotation");
    }
}

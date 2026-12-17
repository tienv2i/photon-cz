//! Headless unit tests for Step 4.4 Inline Text Editing (`L2`, zero GUI).

use photon_painter_engine_core::registry::Install;
use photon_painter_engine_core::{CommandInvocation, Session};
use photon_painter_engine_ui::Rgba8;
use serde_json::json;

use crate::doc::{LayerKind, PainterDocumentSlot};
use crate::text::TextAlign;
use crate::tools::PainterState;
use crate::transform::compute_surface_bounds;

fn painter_session() -> Session {
    let mut install = Install::new();
    photon_painter_engine_ui::register(&mut install);
    crate::register(&mut install);
    let mut s = Session::from_install(install);
    let _ = s.execute(CommandInvocation::new(
        "painter.doc.new",
        json!({ "title": "InlineTextTest", "width": 320, "height": 200, "background": [255, 255, 255, 255] }),
    ));
    s
}

fn active_text_layer(session: &Session) -> Option<crate::text::TextLayerData> {
    let docs = session.slot::<PainterDocumentSlot>().ok()?;
    let doc = docs.active_doc()?;
    let layer = doc.active_layer()?;
    match &layer.kind {
        LayerKind::Text(t) => Some(t.clone()),
        _ => None,
    }
}

fn layer_count(session: &Session) -> usize {
    session.slot::<PainterDocumentSlot>().ok().and_then(|d| d.active_doc()).map_or(0, |doc| doc.layers.len())
}

#[test]
fn inline_text_new_layer_begin_commit_and_single_undo() {
    let mut s = painter_session();
    let initial_layers = layer_count(&s);
    let undo_before = s.history_entries().len();

    assert!(s.execute(CommandInvocation::new("painter.text.inline.begin", json!({ "x": 24.0, "y": 24.0 }))).is_ok());
    assert_eq!(layer_count(&s), initial_layers + 1);
    assert_eq!(s.history_entries().len(), undo_before);
    assert!(s.slot::<PainterState>().ok().is_some_and(|ws| ws.active_inline_text.is_some()));

    assert!(s.execute(CommandInvocation::new("painter.text.inline.update", json!({ "body": "Hello\nWorld" }))).is_ok());
    assert_eq!(s.history_entries().len(), undo_before);

    // Commit -> 1 atomic Undo step.
    assert!(s.execute(CommandInvocation::new("painter.text.inline.commit", json!({}))).is_ok());
    assert!(s.slot::<PainterState>().ok().is_some_and(|ws| ws.active_inline_text.is_none()));
    assert_eq!(s.history_entries().len(), undo_before + 1);
    assert_eq!(layer_count(&s), initial_layers + 1);

    // Single Undo cleanly removes the newly created Text layer; Redo restores it.
    assert!(s.undo().is_ok());
    assert_eq!(layer_count(&s), initial_layers);
    assert!(active_text_layer(&s).is_none());

    assert!(s.redo().is_ok());
    assert_eq!(layer_count(&s), initial_layers + 1);
    assert_eq!(active_text_layer(&s).map(|t| t.body), Some("Hello\nWorld".to_string()));
}

#[test]
fn inline_text_live_update_tracking_leading_align_and_color() {
    let mut s = painter_session();
    assert!(s.execute(CommandInvocation::new("painter.text.inline.begin", json!({ "x": 160.0, "y": 24.0 }))).is_ok());
    assert!(
        s.execute(CommandInvocation::new(
            "painter.text.inline.update",
            json!({
                "body": "Hello\nWorld",
                "size_pt": 28.0,
                "line_height_mul": 1.2,
                "tracking": 0.0,
                "align": "left",
                "color": [200, 30, 40, 255],
            }),
        ))
        .is_ok()
    );
    let base_bounds = active_text_layer(&s).and_then(|t| compute_surface_bounds(&t.cache));
    assert!(base_bounds.is_some());

    // Increase tracking & leading and change alignment + color -> bounds must expand.
    assert!(
        s.execute(CommandInvocation::new(
            "painter.text.inline.update",
            json!({
                "line_height_mul": 2.0,
                "tracking": 12.0,
                "align": "center",
                "color": [20, 120, 230, 255],
            }),
        ))
        .is_ok()
    );

    let data_wide = active_text_layer(&s);
    if let (Some(t), Some(b0), Some(b1)) =
        (data_wide.as_ref(), base_bounds, data_wide.as_ref().and_then(|t| compute_surface_bounds(&t.cache)))
    {
        assert_eq!(t.align, TextAlign::Center);
        assert_eq!(t.color, Rgba8::rgb(20, 120, 230));
        assert!((t.line_height_mul - 2.0).abs() < 1e-4);
        assert!((t.tracking - 12.0).abs() < 1e-4);
        assert!(b1[2] - b1[0] > b0[2] - b0[0], "positive tracking must widen rasterized text");
        assert!(b1[3] - b1[1] > b0[3] - b0[1], "larger leading must increase multi-line height");
    } else {
        assert!(data_wide.is_some());
    }
}

#[test]
fn inline_text_existing_layer_hit_test_edit_commit_and_cancel() {
    let mut s = painter_session();
    let create = s
        .execute(CommandInvocation::new(
            "painter.text.create",
            json!({ "body": "Original", "x": 40.0, "y": 40.0, "size_pt": 32.0 }),
        ))
        .ok();
    assert!(create.is_some());
    let created_id = create.as_ref().and_then(|o| o.data.get("layer_id")).and_then(serde_json::Value::as_u64);
    assert!(created_id.is_some());
    let layers_before = layer_count(&s);
    let undo_before = s.history_entries().len();

    // Click inside the existing Text layer bounds -> edits in-place without adding a layer.
    let begin = s.execute(CommandInvocation::new("painter.text.inline.begin", json!({ "x": 55.0, "y": 55.0 }))).ok();
    assert!(begin.is_some());
    assert_eq!(layer_count(&s), layers_before);
    assert_eq!(
        begin.as_ref().and_then(|o| o.data.get("is_new_layer")).and_then(serde_json::Value::as_bool),
        Some(false)
    );
    assert_eq!(begin.as_ref().and_then(|o| o.data.get("layer_id")).and_then(serde_json::Value::as_u64), created_id);

    // Live edit then cancel -> restores pristine Original text with 0 Undo entries added.
    assert!(
        s.execute(CommandInvocation::new(
            "painter.text.inline.update",
            json!({ "body": "Discarded", "tracking": 15.0 })
        ))
        .is_ok()
    );
    assert_eq!(active_text_layer(&s).map(|t| t.body), Some("Discarded".to_string()));
    assert!(s.execute(CommandInvocation::new("painter.text.inline.cancel", json!({}))).is_ok());
    assert!(s.slot::<PainterState>().ok().is_some_and(|ws| ws.active_inline_text.is_none()));
    assert_eq!(active_text_layer(&s).map(|t| t.body), Some("Original".to_string()));
    assert_eq!(active_text_layer(&s).map(|t| t.tracking), Some(0.0));
    assert_eq!(s.history_entries().len(), undo_before);

    // Edit again and commit -> 1 atomic Undo step restores Original.
    assert!(s.execute(CommandInvocation::new("painter.text.inline.begin", json!({ "layer_id": created_id }))).is_ok());
    assert!(
        s.execute(CommandInvocation::new(
            "painter.text.inline.update",
            json!({ "body": "Edited\nLine 2", "size_pt": 24.0 })
        ))
        .is_ok()
    );
    assert!(s.execute(CommandInvocation::new("painter.text.inline.commit", json!({}))).is_ok());
    assert_eq!(s.history_entries().len(), undo_before + 1);
    assert_eq!(active_text_layer(&s).map(|t| t.body), Some("Edited\nLine 2".to_string()));

    assert!(s.undo().is_ok());
    assert_eq!(active_text_layer(&s).map(|t| t.body), Some("Original".to_string()));
}

#[test]
fn inline_text_cancel_new_layer_and_style_sync() {
    let mut s = painter_session();
    let initial_layers = layer_count(&s);
    let undo_before = s.history_entries().len();

    assert!(s.execute(CommandInvocation::new("painter.text.inline.begin", json!({ "x": 20.0, "y": 20.0 }))).is_ok());
    assert!(s.execute(CommandInvocation::new("painter.text.inline.update", json!({ "body": "Temp" }))).is_ok());

    // Calling setStyle & colors.set while inline text is active updates draft live.
    assert!(
        s.execute(CommandInvocation::new(
            "painter.text.setStyle",
            json!({ "size_pt": 42.0, "line_height": 1.6, "tracking": 8.0, "align": "right" })
        ))
        .is_ok()
    );
    assert!(s.execute(CommandInvocation::new("painter.colors.set", json!({ "color": [12, 180, 90, 255] }))).is_ok());
    let synced = active_text_layer(&s);
    assert!(synced.is_some());
    if let Some(t) = synced {
        assert!((t.size_pt - 42.0).abs() < 1e-4);
        assert!((t.line_height_mul - 1.6).abs() < 1e-4);
        assert!((t.tracking - 8.0).abs() < 1e-4);
        assert_eq!(t.align, TextAlign::Right);
        assert_eq!(t.color, Rgba8::rgb(12, 180, 90));
    }

    // Cancel removes the newly created draft layer and leaves Undo stack untouched.
    assert!(s.execute(CommandInvocation::new("painter.text.inline.cancel", json!({}))).is_ok());
    assert_eq!(layer_count(&s), initial_layers);
    assert_eq!(s.history_entries().len(), undo_before);
}

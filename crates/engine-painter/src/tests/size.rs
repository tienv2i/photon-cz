use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use photon_painter_engine_ui::{DialogFieldKind, Locale, UiState};
use serde_json::json;

use super::boot_painter_session;
use crate::{PainterDocumentSlot, compose::flatten_document};

const ANCHORS: [&str; 9] =
    ["top_left", "top", "top_right", "left", "center", "right", "bottom_left", "bottom", "bottom_right"];

fn sample() -> Result<Session> {
    let mut session = boot_painter_session();
    session.execute(CommandInvocation::new("painter.doc.new", json!({"width":12,"height":10,"bg_preset":"black"})))?;
    Ok(session)
}

fn pixels(session: &Session) -> Result<Vec<u8>> {
    let doc =
        session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("no document".into()))?;
    Ok(flatten_document(doc))
}

#[test]
fn canvas_anchor_places_pixels_and_round_trips_odd_offsets() -> Result<()> {
    let mut session = sample()?;
    let orig = pixels(&session)?;
    for (i, anchor) in ANCHORS.iter().enumerate() {
        let left = [0, 10, 21][i % 3];
        let top = [0, 7, 15][i / 3];
        session.execute(CommandInvocation::new(
            "painter.doc.canvasSize",
            json!({"width":33,"height":25,"anchor":anchor}),
        ))?;
        let expanded = pixels(&session)?;
        assert_eq!(expanded.len(), 33 * 25 * 4);
        for (index, px) in expanded.as_chunks::<4>().0.iter().enumerate() {
            let inside = (left..left + 12).contains(&(index % 33)) && (top..top + 10).contains(&(index / 33));
            assert_eq!(px[3], if inside { 255 } else { 0 }, "{anchor} at {index}");
        }
        session.execute(CommandInvocation::new(
            "painter.doc.canvasSize",
            json!({"width":12,"height":10,"anchor":anchor}),
        ))?;
        assert_eq!(pixels(&session)?, orig);
        session.undo()?;
        assert_eq!(pixels(&session)?, expanded);
        session.undo()?;
        assert_eq!(pixels(&session)?, orig);
    }
    Ok(())
}

#[test]
fn canvas_anchor_invalid_input_is_atomic() -> Result<()> {
    let mut session = sample()?;
    let orig = pixels(&session)?;
    for invalid in [json!("northwestish"), json!(1), json!(null)] {
        let result =
            session.execute(CommandInvocation::new("painter.doc.canvasSize", json!({"width":9,"anchor":invalid})));
        assert!(matches!(result, Err(EngineError::InvalidParams { .. })));
        assert_eq!(pixels(&session)?, orig);
    }
    Ok(())
}

#[test]
fn size_dialog_schema_and_grid_match_in_both_locales() -> Result<()> {
    for (dialog, cmd) in
        [("painter.dialog.imageSize", "painter.doc.resize"), ("painter.dialog.canvasSize", "painter.doc.canvasSize")]
    {
        let mut session = sample()?;
        session.execute(CommandInvocation::new(dialog, json!({})))?;
        let spec = session.registry().find(cmd).ok_or_else(|| EngineError::Failed(cmd.into()))?;
        let props = &spec.params_schema["properties"];
        let ui = session.slot::<UiState>()?;
        let form = ui.dialogs.last().ok_or_else(|| EngineError::Failed(dialog.into()))?;
        for locale in [Locale::En, Locale::Vi] {
            let fields = form.resolved_fields(&ui.i18n, locale);
            for field in &fields[..2] {
                assert_eq!(props[&field.key]["maximum"], 32768);
                assert!(matches!(field.kind, DialogFieldKind::Number { max: 32768.0, .. }));
            }
            if cmd == "painter.doc.canvasSize" {
                assert_eq!(props["anchor"]["enum"], json!(ANCHORS));
                assert_eq!(form.fields["anchor"], "center");
                let DialogFieldKind::AnchorGrid { options } = &fields[2].kind else {
                    return Err(EngineError::Failed("missing 3x3 grid".into()));
                };
                for (choice, id) in options.iter().zip(ANCHORS) {
                    assert_eq!(choice.value, id);
                    assert!(!choice.label.is_empty() && !choice.label.starts_with("painter."));
                }
            }
        }
    }
    Ok(())
}

#[test]
fn canvas_dialog_invalid_anchor_shows_local_error_and_reset_restores_center() -> Result<()> {
    for (locale, expected) in [("en", "Choose an anchor point."), ("vi", "Hãy chọn một điểm neo.")] {
        let mut session = sample()?;
        session.execute(CommandInvocation::new("ui.locale.set", json!({"locale":locale})))?;
        session.execute(CommandInvocation::new("painter.dialog.canvasSize", json!({})))?;
        session.execute(CommandInvocation::new("ui.dialog.setField", json!({"field":"anchor","value":"invalid"})))?;
        let result = session.execute(CommandInvocation::new("ui.dialog.confirm", json!({})));
        assert!(matches!(result, Err(EngineError::InvalidParams { .. })));
        let dialog =
            session.slot::<UiState>()?.dialogs.last().ok_or_else(|| EngineError::Failed("missing dialog".into()))?;
        assert_eq!(dialog.error.as_deref(), Some(expected));
        session.execute(CommandInvocation::new("ui.dialog.reset", json!({})))?;
        let dialog =
            session.slot::<UiState>()?.dialogs.last().ok_or_else(|| EngineError::Failed("missing dialog".into()))?;
        assert_eq!(dialog.fields["anchor"], "center");
        assert!(dialog.error.is_none());
    }
    Ok(())
}

#[test]
fn canvas_size_translates_and_clips_selection_guides_and_matches_preview() -> Result<()> {
    let mut session = sample()?;
    // Create a selection, a guide, and resize with bottom-right anchor (expands top/left).
    session.execute(CommandInvocation::new("painter.select.rect", json!({"x":2,"y":3,"width":4,"height":3})))?;
    session.execute(CommandInvocation::new("painter.guides.add", json!({"horizontal":true,"pos_px":5.0})))?;
    session.execute(CommandInvocation::new("painter.guides.add", json!({"horizontal":false,"pos_px":6.0})))?;
    let expected_preview = crate::preview_canvas_size(
        crate::PixelSize { width: 12, height: 10 },
        20,
        18,
        crate::CanvasAnchor::BottomRight,
    );
    assert_eq!((expected_preview.offset_x, expected_preview.offset_y), (8, 8));
    assert!(!expected_preview.clipped);

    let res = session.execute(CommandInvocation::new(
        "painter.doc.canvasSize",
        json!({"width":20,"height":18,"anchor":"bottom_right","bg_choice":"custom","bg_color":"#112233"}),
    ))?;
    assert_eq!(res.data["offset_x"], 8);
    assert_eq!(res.data["offset_y"], 8);
    assert_eq!(res.data["bg_rgba"], json!([0x11, 0x22, 0x33, 0xFF]));

    {
        let doc =
            session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        let sel = doc.selection.as_ref().ok_or_else(|| EngineError::Failed("selection lost on expand".into()))?;
        assert_eq!(sel.byte_at(2 + 8, 3 + 8), 255);
        assert_eq!(sel.byte_at(2, 3), 0);
        assert_eq!(doc.guides.len(), 2);
        assert_eq!(doc.guides[0].pos_px, 13.0);
        assert_eq!(doc.guides[1].pos_px, 14.0);
        assert_eq!(doc.background_rgba, [0x11, 0x22, 0x33, 0xFF]);
    }

    // Crop from top_left so the shifted selection is partially clipped and guides outside vanish.
    session.execute(CommandInvocation::new(
        "painter.doc.canvasSize",
        json!({"width":12,"height":12,"anchor":"top_left"}),
    ))?;
    {
        let doc =
            session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        let sel = doc
            .selection
            .as_ref()
            .ok_or_else(|| EngineError::Failed("selection should survive partial crop".into()))?;
        assert_eq!(sel.byte_at(10, 11), 255);
        assert_eq!(sel.bounds().map(|b| (b.x0, b.y0, b.x1, b.y1)), Some((10, 11, 12, 12)));
        assert!(doc.guides.is_empty());
    }

    // Undo restores previous background_rgba, selection, and guides.
    session.undo()?;
    session.undo()?;
    {
        let doc =
            session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        assert_eq!(doc.size, crate::PixelSize { width: 12, height: 10 });
        assert_eq!(doc.background_rgba, [0, 0, 0, 0]);
        assert_eq!(doc.selection.as_ref().and_then(|s| s.bounds()).map(|b| (b.x0, b.y0)), Some((2, 3)));
    }
    Ok(())
}

#[test]
fn canvas_size_rejects_invalid_bg_choice_and_color() -> Result<()> {
    let mut session = sample()?;
    let orig = pixels(&session)?;
    for args in [
        json!({"bg_choice":"neon"}),
        json!({"bg_choice":"custom"}),
        json!({"bg_choice":"custom","bg_color":"#123"}),
        json!({"bg_choice":"custom","bg_color":"nothex"}),
    ] {
        let res = session.execute(CommandInvocation::new("painter.doc.canvasSize", args));
        assert!(matches!(res, Err(EngineError::InvalidParams { .. })));
        assert_eq!(pixels(&session)?, orig);
    }
    Ok(())
}

#[test]
fn image_size_supports_all_filters_and_preserves_transparent_edges() -> Result<()> {
    use crate::resample::{ResampleFilter, resample_surface};
    use crate::{PixelSize, TiledSurface};

    let old = PixelSize { width: 4, height: 4 };
    let new = PixelSize { width: 8, height: 8 };
    let mut src = TiledSurface::empty();
    // Place pure red opaque pixels on left half, transparent on right half.
    for y in 0..4 {
        for x in 0..2 {
            src.write_pixel(x, y, [255, 0, 0, 255]);
        }
    }
    for filter in ResampleFilter::ALL {
        let out = resample_surface(&src, old, new, filter);
        for y in 0..8 {
            for x in 0..8 {
                let px = out.read_pixel(x, y);
                if px[3] > 0 {
                    // Premultiplied resampling must keep pure red hue with no dark fringe.
                    assert!(px[0] >= 250 && px[1] == 0 && px[2] == 0, "{filter:?} at ({x},{y}) = {px:?}");
                }
            }
        }
    }
    assert_eq!(ResampleFilter::BicubicAutomatic.resolve(old, new), ResampleFilter::BicubicSmoother);
    assert_eq!(ResampleFilter::BicubicAutomatic.resolve(new, old), ResampleFilter::BicubicSharper);
    assert_eq!(ResampleFilter::BicubicAutomatic.resolve(old, old), ResampleFilter::Bicubic);
    Ok(())
}

#[test]
fn image_size_pad_fill_resamples_selection_and_rejects_invalid_options() -> Result<()> {
    let mut session = sample()?;
    session.execute(CommandInvocation::new("painter.select.rect", json!({"x":0,"y":0,"width":6,"height":10})))?;
    let expected =
        crate::preview_image_size(crate::PixelSize { width: 12, height: 10 }, 24, 30, crate::ImageResizeMode::PadFill);
    assert_eq!(
        (
            expected.content_rect.x0,
            expected.content_rect.y0,
            expected.content_rect.width(),
            expected.content_rect.height()
        ),
        (0, 5, 24, 20)
    );

    let res = session.execute(CommandInvocation::new(
        "painter.doc.resize",
        json!({"width":24,"height":30,"mode":"pad_fill","filter":"lanczos","bg_choice":"custom","bg_color":"#224466"}),
    ))?;
    assert_eq!(res.data["mode"], "pad_fill");
    assert_eq!(res.data["filter"], "lanczos");
    assert_eq!(res.data["content_rect"]["y"], 5);
    assert_eq!(res.data["bg_rgba"], json!([0x22, 0x44, 0x66, 0xFF]));

    {
        let doc =
            session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        let sel = doc.selection.as_ref().ok_or_else(|| EngineError::Failed("selection lost on resize".into()))?;
        // Left half of the padded content area (y=5..25) should remain selected, padding (y=0..4) unselected.
        assert_eq!(sel.byte_at(2, 10), 255);
        assert_eq!(sel.byte_at(2, 1), 0);
        assert_eq!(sel.byte_at(20, 10), 0);
    }

    // Invalid mode / filter must fail atomically.
    let before = pixels(&session)?;
    for args in [json!({"mode":"skew"}), json!({"filter":"sinc99"})] {
        let err = session.execute(CommandInvocation::new("painter.doc.resize", args));
        assert!(matches!(err, Err(EngineError::InvalidParams { .. })));
        assert_eq!(pixels(&session)?, before);
    }

    // Undo restores original 12×10 document and selection.
    session.undo()?;
    let doc =
        session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
    assert_eq!(doc.size, crate::PixelSize { width: 12, height: 10 });
    assert_eq!(doc.selection.as_ref().and_then(|s| s.bounds()).map(|b| (b.x0, b.y0, b.x1, b.y1)), Some((0, 0, 6, 10)));
    Ok(())
}

#[test]
fn crop_options_accept_fractions_decimals_units_locks_and_reject_invalid() -> Result<()> {
    let mut session = sample()?;
    for valid in ["free", "original", "1:1", "4:3", "3:2", "16:9", "16/9", "7:11", "1.5", "2.39:1"] {
        let out = session.execute(CommandInvocation::new("painter.crop.set", json!({"ratio": valid})))?;
        assert_eq!(out.data["ratio"], valid);
    }
    for bad in ["0:1", "16/0", "-4:3", "abc", "1:2:3"] {
        let err = session.execute(CommandInvocation::new("painter.crop.set", json!({"ratio": bad})));
        assert!(matches!(err, Err(EngineError::InvalidParams { .. })), "expected error for {bad}");
    }
    let err = session.execute(CommandInvocation::new("painter.crop.set", json!({"ratio": 16})));
    assert!(matches!(err, Err(EngineError::InvalidParams { .. })));

    // Units, locks, and X/Y/W/H updates (unlock ratio first for independent W/H)
    let out = session.execute(CommandInvocation::new(
        "painter.crop.set",
        json!({
            "lock_ratio": false,
            "allow_outside": true,
            "width_unit": "percent",
            "x": -2,
            "y": -3,
            "width": 50.0,
            "height": 8.0
        }),
    ))?;
    assert_eq!(out.data["allow_outside"], true);
    assert_eq!(out.data["width_unit"], "percent");
    // sample doc is 12x10 -> 50% width = 6px, rect = [-2, -3, 4, 5]
    assert_eq!(out.data["rect"], json!([-2.0, -3.0, 4.0, 5.0]));

    // Locked ratio scales width automatically when height changes
    let locked = session.execute(CommandInvocation::new(
        "painter.crop.set",
        json!({"ratio": "2:1", "lock_ratio": true, "height": 4.0}),
    ))?;
    assert_eq!(locked.data["lock_ratio"], true);
    let r = locked.data["rect"].as_array().ok_or_else(|| EngineError::Failed("missing rect".into()))?;
    assert!((r[2].as_f64().unwrap_or(0.0) - r[0].as_f64().unwrap_or(0.0) - 8.0).abs() < 1e-6);
    assert!((r[3].as_f64().unwrap_or(0.0) - r[1].as_f64().unwrap_or(0.0) - 4.0).abs() < 1e-6);

    // Disabling allow_outside clamps rect back into canvas bounds
    let clamped = session.execute(CommandInvocation::new("painter.crop.set", json!({"allow_outside": false})))?;
    assert_eq!(clamped.data["rect"], json!([0.0, 0.0, 8.0, 4.0]));
    Ok(())
}

#[test]
fn crop_allow_outside_expands_canvas_and_shifts_pixels_with_undo() -> Result<()> {
    let mut session = sample()?;
    let orig = pixels(&session)?;
    let out = session.execute(CommandInvocation::new(
        "painter.doc.crop",
        json!({"x0": -2, "y0": -3, "x1": 14, "y1": 13, "allow_outside": true}),
    ))?;
    assert_eq!(out.data["width"], 16);
    assert_eq!(out.data["height"], 16);
    assert_eq!(out.data["allow_outside"], true);
    let expanded = pixels(&session)?;
    // Top-left margin pixel (0,0) is transparent; old (0,0) moved to (2,3)
    assert_eq!(expanded[0..4], [0, 0, 0, 0]);
    let shifted_idx = ((3 * 16) + 2) * 4;
    assert_eq!(expanded[shifted_idx..shifted_idx + 4], orig[0..4]);

    session.undo()?;
    assert_eq!(pixels(&session)?, orig);
    Ok(())
}

#[test]
fn crop_preserve_pixels_recovers_on_canvas_expand_and_supports_undo() -> Result<()> {
    let mut session = sample()?;
    let orig = pixels(&session)?;
    session.execute(CommandInvocation::new("painter.select.rect", json!({"x":3,"y":2,"width":6,"height":5})))?;

    // Non-destructive crop to (3,2)-(9,7) => 6×5
    let out = session.execute(CommandInvocation::new(
        "painter.doc.crop",
        json!({"x0":3,"y0":2,"x1":9,"y1":7,"preserve_pixels":true}),
    ))?;
    assert_eq!(out.data["width"], 6);
    assert_eq!(out.data["height"], 5);
    assert_eq!(out.data["preserve_pixels"], true);
    {
        let doc =
            session.slot::<PainterDocumentSlot>()?.active_doc().ok_or_else(|| EngineError::Failed("no doc".into()))?;
        assert_eq!(
            doc.selection.as_ref().and_then(|s| s.bounds()).map(|b| (b.x0, b.y0, b.x1, b.y1)),
            Some((0, 0, 6, 5))
        );
    }

    // Expanding back to 12×10 with matching offset (bottom_right to shift +3,+2? do two steps or center)
    // Shift left-top back by expanding to 12×10 from bottom_right gives dx=+6,dy=+5; let's use exact check via pixel at (0,0) -> (3,2):
    session
        .execute(CommandInvocation::new("painter.doc.canvasSize", json!({"width":12,"height":10,"anchor":"center"})))?;
    let expanded = pixels(&session)?;
    // Because original layer was solid black (alpha=255) and preserve_pixels=true retained out-of-bounds tiles,
    // expanding back to 12×10 around center reveals the preserved black pixels in margins (e.g. (0,2) and (11,2)).
    assert_eq!(expanded[(2 * 12) * 4 + 3], 255);
    assert_eq!(expanded[(2 * 12 + 11) * 4 + 3], 255);

    // Undo crop + canvasSize restores original 12×10 document identically.
    session.undo()?;
    session.undo()?;
    assert_eq!(pixels(&session)?, orig);

    // Destructive crop discards out-of-bounds pixels; expanding back leaves margins transparent.
    session.execute(CommandInvocation::new(
        "painter.doc.crop",
        json!({"x0":3,"y0":2,"x1":9,"y1":7,"preserve_pixels":false}),
    ))?;
    session
        .execute(CommandInvocation::new("painter.doc.canvasSize", json!({"width":12,"height":10,"anchor":"center"})))?;
    let destructive = pixels(&session)?;
    assert_eq!(destructive[3], 0);
    assert_eq!(destructive[(2 * 12) * 4 + 3], 0);

    // Invalid preserve_pixels type is rejected.
    let err = session.execute(CommandInvocation::new(
        "painter.doc.crop",
        json!({"x0":0,"y0":0,"x1":4,"y1":4,"preserve_pixels":"yes"}),
    ));
    assert!(matches!(err, Err(EngineError::InvalidParams { .. })));
    Ok(())
}

#[test]
fn size_and_crop_commands_have_schema_parity_large_doc_safety_and_i18n() -> Result<()> {
    let session = sample()?;
    let ui = session.slot::<UiState>()?;

    // Every size/crop command exposes non-empty metadata and explicit schema properties for CLI/MCP parity.
    for cmd_id in ["painter.doc.resize", "painter.doc.canvasSize", "painter.doc.crop", "painter.crop.set"] {
        let spec = session.registry().find(cmd_id).ok_or_else(|| EngineError::Failed(format!("missing {cmd_id}")))?;
        assert!(!spec.label.is_empty(), "{cmd_id} missing label");
        assert!(!spec.summary.is_empty(), "{cmd_id} missing summary");
        assert!(spec.params_schema["properties"].is_object(), "{cmd_id} missing properties");
    }

    // Large-image (32,768 × 32,768) preview math must never overflow.
    let max_size = crate::PixelSize { width: 32_768, height: 32_768 };
    let canvas_prev = crate::preview_canvas_size(max_size, 32_768, 16_384, crate::CanvasAnchor::BottomRight);
    assert_eq!(canvas_prev.offset_x, 0);
    assert_eq!(canvas_prev.offset_y, -16_384);
    assert!(canvas_prev.clipped);

    let img_prev = crate::preview_image_size(max_size, 32_768, 16_384, crate::ImageResizeMode::PadFill);
    assert_eq!(img_prev.content_rect.width(), 16_384);
    assert_eq!(img_prev.content_rect.height(), 16_384);
    assert_eq!(img_prev.content_rect.x0, 8_192);
    assert!(!img_prev.is_upscale);

    // Every new i18n key resolves cleanly in both English and Vietnamese.
    let keys = [
        "painter.dialog.bg_fill",
        "painter.dialog.bg_color",
        "painter.dialog.bg_keep_current",
        "painter.dialog.bg_transparent",
        "painter.dialog.bg_white",
        "painter.dialog.bg_black",
        "painter.dialog.bg_custom",
        "painter.dialog.invalid_bg_choice",
        "painter.dialog.invalid_bg_color",
        "painter.resize.mode",
        "painter.resize.mode.exact",
        "painter.resize.mode.pad_fill",
        "painter.resize.filter",
        "painter.resize.filter.nearest",
        "painter.resize.filter.bilinear",
        "painter.resize.filter.bicubic",
        "painter.resize.filter.bicubic_smoother",
        "painter.resize.filter.bicubic_sharper",
        "painter.resize.filter.bicubic_automatic",
        "painter.resize.filter.gaussian",
        "painter.resize.filter.lanczos",
        "painter.resize.invalid_mode",
        "painter.resize.invalid_filter",
        "painter.crop.ratio_original",
        "painter.crop.preserve_pixels",
    ];
    for locale in [Locale::En, Locale::Vi] {
        for key in keys {
            let val = ui.i18n.get(locale, key).unwrap_or_default();
            assert!(!val.is_empty() && !val.starts_with("painter."), "missing {locale:?} translation for {key}");
        }
    }
    Ok(())
}

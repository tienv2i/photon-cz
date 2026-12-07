//! Domain module `L2` (`photon-cz-engine-painter`, `0%` GUI): documents, compositor, OpenRaster/image I/O, tools, and lazy font catalog.

pub mod color;
pub mod compose;
pub mod doc;
pub mod geom;
pub mod handlers;
pub mod i18n;
pub mod io;
pub mod paint;
pub mod paint_handlers;
pub mod selection;
pub mod selection_handlers;
pub mod surface;
pub mod tools;

use photon_cz_engine_core::registry::{CommandSpec, EnabledFn, Install, RunFn, always_enabled};
use photon_cz_engine_core::{Result, Session};
use photon_cz_engine_ui::{ButtonVariant, ControlSpec, IconId, UiState};
use serde_json::{Value, json};

pub use color::BlendMode;
pub use compose::{CompositeOutput, build_document_composite, flatten_document, flatten_document_region};
pub use doc::{
    ColorMode, DocumentPreset, LayerKind, LayerNode, LazyFontCatalog, PainterDocument, PainterDocumentSlot,
    RecentEntry, SharedRgbaBuffer, built_in_presets,
};
pub use geom::{PixelRect, PixelSize};
pub use io::{ExportDocumentReport, ImportDocumentReport, open_document_from_path, save_document_to_path};
pub use paint::{BrushParams, StrokePoint};
pub use selection::{SelectOp, SelectionMask};
pub use surface::{TILE_BYTES, TILE_SIZE, TiledSurface};
pub use tools::{PainterState, PainterTool, ScreenMode, SwatchColor, TOOL_SECTIONS, WorkspacePreset};

fn has_active_doc(s: &Session) -> std::result::Result<(), String> {
    if s.slot::<PainterDocumentSlot>().is_ok_and(|d| d.active_doc().is_some()) {
        Ok(())
    } else {
        Err("no active painter document".to_string())
    }
}

fn empty_schema() -> Value {
    json!({ "type": "object" })
}

fn cmd(
    id: &'static str,
    label: &'static str,
    summary: &'static str,
    enabled: EnabledFn,
    run: RunFn,
    undoable: bool,
) -> CommandSpec {
    CommandSpec { id, label, summary, params_schema: empty_schema(), enabled, run, journal: true, undoable }
}

/// Registers Painter slots, commands, controls, and EN/VI i18n translations into `Install`.
pub fn register(install: &mut Install) {
    install.add_undoable_slot::<PainterDocumentSlot>();
    install.add_slot::<PainterState>();
    install.add_table(("painter", build_painter_commands));
    install.add_init(init_painter_ui);
}

fn build_painter_commands() -> Vec<CommandSpec> {
    vec![
        cmd(
            "painter.doc.new",
            "New Document",
            "Create a new layered document",
            always_enabled,
            handlers::handle_doc_new,
            true,
        ),
        cmd(
            "painter.doc.open",
            "Open Image/ORA",
            "Open an image or OpenRaster (.ora) file",
            always_enabled,
            handlers::handle_doc_open,
            true,
        ),
        cmd(
            "painter.doc.export",
            "Export Image/ORA",
            "Export active document to .ora or PNG/JPEG/WebP/BMP/TIFF",
            has_active_doc,
            handlers::handle_doc_export,
            false,
        ),
        cmd(
            "painter.doc.composite",
            "Composite Document",
            "Flatten active document layers bottom-to-top",
            has_active_doc,
            handlers::handle_doc_composite,
            false,
        ),
        cmd(
            "painter.doc.close",
            "Close Document",
            "Close the active document",
            has_active_doc,
            handlers::handle_doc_close,
            true,
        ),
        cmd(
            "painter.doc.openSplash",
            "Home Screen",
            "Show the Splash/Home workspace",
            always_enabled,
            handlers::handle_doc_open_splash,
            false,
        ),
        cmd(
            "painter.layer.add",
            "New Layer",
            "Append a blank raster layer on top",
            has_active_doc,
            handlers::handle_layer_add,
            true,
        ),
        cmd(
            "painter.layer.select",
            "Select Layer",
            "Set active layer by id",
            has_active_doc,
            handlers::handle_layer_select,
            false,
        ),
        cmd(
            "painter.layer.setVisibility",
            "Toggle Visibility",
            "Set or toggle layer visibility",
            has_active_doc,
            handlers::handle_layer_set_visibility,
            true,
        ),
        cmd(
            "painter.layer.setOpacity",
            "Layer Opacity",
            "Set layer opacity in [0, 1]",
            has_active_doc,
            handlers::handle_layer_set_opacity,
            true,
        ),
        cmd(
            "painter.layer.setBlend",
            "Layer Blend Mode",
            "Set layer blend mode",
            has_active_doc,
            handlers::handle_layer_set_blend,
            true,
        ),
        cmd(
            "painter.layer.delete",
            "Delete Layer",
            "Remove layer by id",
            has_active_doc,
            handlers::handle_layer_delete,
            true,
        ),
        cmd(
            "painter.tool.select",
            "Select Tool",
            "Select active painter tool",
            always_enabled,
            handlers::handle_tool_select,
            false,
        ),
        cmd(
            "painter.tool.toggleTwoColumn",
            "Toggle Tool Columns",
            "Toggle 1-col / 2-col tool rail",
            always_enabled,
            handlers::handle_tool_toggle_two_col,
            false,
        ),
        cmd(
            "painter.colors.swap",
            "Swap FG/BG",
            "Swap foreground and background colors",
            always_enabled,
            handlers::handle_colors_swap,
            false,
        ),
        cmd(
            "painter.colors.reset",
            "Reset Colors",
            "Reset foreground/background colors to black/white",
            always_enabled,
            handlers::handle_colors_reset,
            false,
        ),
        cmd(
            "painter.colors.set",
            "Set Color",
            "Set foreground or background RGBA/hex color",
            always_enabled,
            handlers::handle_colors_set,
            false,
        ),
        cmd(
            "painter.swatches.add",
            "Add Swatch",
            "Save foreground or explicit color into Studio Swatches",
            always_enabled,
            handlers::handle_swatches_add,
            false,
        ),
        cmd(
            "painter.view.toggleQuickMask",
            "Quick Mask",
            "Toggle quick mask mode",
            always_enabled,
            handlers::handle_toggle_quick_mask,
            false,
        ),
        cmd(
            "painter.view.cycleScreenMode",
            "Screen Mode",
            "Cycle Standard / Menu / Full Screen",
            always_enabled,
            handlers::handle_cycle_screen_mode,
            false,
        ),
        cmd(
            "painter.view.toggleSidebar",
            "Toggle Sidebar",
            "Show or hide right dock sidebar",
            always_enabled,
            handlers::handle_view_toggle_sidebar,
            false,
        ),
        cmd(
            "painter.view.selectSidebarTab",
            "Select Sidebar Tab",
            "Switch dock tab in right sidebar",
            always_enabled,
            handlers::handle_view_select_sidebar_tab,
            false,
        ),
        cmd(
            "painter.view.toggleSidebarFlyout",
            "Toggle Flyout",
            "Toggle collapsed sidebar flyout panel",
            always_enabled,
            handlers::handle_view_toggle_sidebar_flyout,
            false,
        ),
        cmd(
            "painter.view.zoomStep",
            "Zoom Step",
            "Adjust canvas zoom relative to viewport",
            has_active_doc,
            handlers::handle_view_zoom_step,
            false,
        ),
        cmd(
            "painter.view.zoomSet",
            "Set Zoom",
            "Set explicit canvas zoom scale",
            has_active_doc,
            handlers::handle_view_zoom_set,
            false,
        ),
        cmd(
            "painter.view.zoomReset",
            "Reset Zoom",
            "Fit canvas to view or reset 100%",
            has_active_doc,
            handlers::handle_view_zoom_reset,
            false,
        ),
        cmd("painter.view.pan", "Pan View", "Pan viewport offset", has_active_doc, handlers::handle_view_pan, false),
        cmd(
            "painter.fonts.loadSystem",
            "Load System Fonts",
            "Lazily index OS fonts for text tool",
            always_enabled,
            handlers::handle_fonts_load_system,
            false,
        ),
        cmd(
            "painter.menu.saveStub",
            "Save Document",
            "Save document back to its source path",
            has_active_doc,
            handlers::handle_menu_save_stub,
            false,
        ),
        cmd(
            "painter.menu.placeholder",
            "Menu Action",
            "Placeholder menu item",
            always_enabled,
            handlers::handle_menu_placeholder,
            false,
        ),
        cmd(
            "painter.stroke.begin",
            "Begin Stroke",
            "Start an interactive paint/eraser stroke on active raster layer",
            has_active_doc,
            paint_handlers::handle_stroke_begin,
            false,
        ),
        cmd(
            "painter.stroke.move",
            "Continue Stroke",
            "Extend active stroke across pointer points",
            has_active_doc,
            paint_handlers::handle_stroke_move,
            false,
        ),
        cmd(
            "painter.stroke.end",
            "Paint Stroke",
            "Commit active stroke as a single Undo step",
            has_active_doc,
            paint_handlers::handle_stroke_end,
            true,
        ),
        cmd(
            "painter.stroke.cancel",
            "Cancel Stroke",
            "Restore pre-stroke tiles without recording history",
            has_active_doc,
            paint_handlers::handle_stroke_cancel,
            false,
        ),
        cmd(
            "painter.stroke.apply",
            "Apply Stroke",
            "Execute a complete stroke from a point array in one undoable step",
            has_active_doc,
            paint_handlers::handle_stroke_apply,
            true,
        ),
        cmd(
            "painter.tool.fill",
            "Paint Bucket Fill",
            "Flood fill contiguous pixels on the active raster layer",
            has_active_doc,
            paint_handlers::handle_tool_fill,
            true,
        ),
        cmd(
            "painter.tool.eyedrop",
            "Eyedropper",
            "Sample document pixel color into Foreground Color",
            has_active_doc,
            paint_handlers::handle_tool_eyedrop,
            false,
        ),
        cmd(
            "painter.brush.set",
            "Set Brush Options",
            "Update brush size, hardness, opacity, flow, spacing, or FG color",
            always_enabled,
            paint_handlers::handle_brush_set,
            false,
        ),
        cmd(
            "painter.select.all",
            "Select All",
            "Select entire document bounds",
            has_active_doc,
            selection_handlers::handle_select_all,
            true,
        ),
        cmd(
            "painter.select.deselect",
            "Deselect",
            "Clear active selection mask",
            has_active_doc,
            selection_handlers::handle_select_deselect,
            true,
        ),
        cmd(
            "painter.select.invert",
            "Invert Selection",
            "Invert active selection mask",
            has_active_doc,
            selection_handlers::handle_select_invert,
            true,
        ),
        cmd(
            "painter.select.rect",
            "Rectangular Marquee",
            "Set or combine rectangular selection region",
            has_active_doc,
            selection_handlers::handle_select_rect,
            true,
        ),
        cmd(
            "painter.select.lasso",
            "Lasso Selection",
            "Set or combine polygon lasso selection",
            has_active_doc,
            selection_handlers::handle_select_lasso,
            true,
        ),
        cmd(
            "painter.select.delete",
            "Clear Selection",
            "Erase selected pixels on active raster layer",
            has_active_doc,
            selection_handlers::handle_select_delete,
            true,
        ),
        cmd(
            "painter.edit.copy",
            "Copy",
            "Copy selected pixels from active raster layer to clipboard",
            has_active_doc,
            selection_handlers::handle_edit_copy,
            false,
        ),
        cmd(
            "painter.edit.cut",
            "Cut",
            "Copy selected pixels and erase them from active raster layer",
            has_active_doc,
            selection_handlers::handle_edit_cut,
            true,
        ),
        cmd(
            "painter.edit.paste",
            "Paste",
            "Paste clipboard pixels as a new raster layer",
            has_active_doc,
            selection_handlers::handle_edit_paste,
            true,
        ),
        cmd(
            "painter.layer.move",
            "Move Layer",
            "Translate active raster layer by integer delta",
            has_active_doc,
            selection_handlers::handle_layer_move,
            true,
        ),
        cmd(
            "painter.layer.moveBegin",
            "Begin Layer Move",
            "Start interactive raster layer drag",
            has_active_doc,
            selection_handlers::handle_layer_move_begin,
            false,
        ),
        cmd(
            "painter.layer.moveStep",
            "Step Layer Move",
            "Incrementally translate active raster layer",
            has_active_doc,
            selection_handlers::handle_layer_move_step,
            false,
        ),
        cmd(
            "painter.layer.moveEnd",
            "Move Layer",
            "Commit interactive raster layer drag as one Undo step",
            has_active_doc,
            selection_handlers::handle_layer_move_end,
            true,
        ),
        cmd(
            "painter.layer.moveCancel",
            "Cancel Layer Move",
            "Restore pre-drag raster layer surface",
            has_active_doc,
            selection_handlers::handle_layer_move_cancel,
            false,
        ),
        cmd(
            "painter.doc.crop",
            "Crop Canvas",
            "Crop canvas and all raster layers to rectangle",
            has_active_doc,
            selection_handlers::handle_doc_crop,
            true,
        ),
    ]
}

fn init_painter_ui(session: &mut Session) -> Result<()> {
    let ui = session.slot_mut::<UiState>()?;
    ui.i18n.insert_batch(i18n::PAINTER_TRANSLATIONS);

    ui.controls.insert(
        "painter.doc.new".to_string(),
        ControlSpec {
            control_id: "painter.doc.new".to_string(),
            label: "New Document".to_string(),
            label_key: Some("painter.splash.new_doc".to_string()),
            tooltip_key: None,
            icon: Some(IconId::NewFile),
            variant: ButtonVariant::Primary,
            command_id: "painter.doc.new".to_string(),
            params: json!({ "width": 1920, "height": 1080 }),
        },
    );
    ui.controls.insert(
        "painter.layer.add".to_string(),
        ControlSpec {
            control_id: "painter.layer.add".to_string(),
            label: "New Layer".to_string(),
            label_key: Some("painter.layers.add".to_string()),
            tooltip_key: None,
            icon: Some(IconId::Layers),
            variant: ButtonVariant::Secondary,
            command_id: "painter.layer.add".to_string(),
            params: json!({}),
        },
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use photon_cz_engine_core::registry::Install;
    use photon_cz_engine_core::{CommandInvocation, EngineError, Result, Session};
    use serde_json::json;

    use crate::{PainterDocumentSlot, PainterState, PainterTool, register};

    fn boot_painter_session() -> Session {
        let mut install = Install::new();
        photon_cz_engine_ui::register(&mut install);
        register(&mut install);
        Session::from_install(install)
    }

    #[test]
    fn startup_defers_system_font_scan_until_type_tool_and_undo_works() -> Result<()> {
        let mut session = boot_painter_session();

        let docs = session.slot::<PainterDocumentSlot>()?;
        assert!(docs.splash_open);
        assert!(!docs.fonts.system_loaded);
        assert_eq!(docs.fonts.families, vec!["Noto Sans".to_string()]);

        session.execute(CommandInvocation::new(
            "painter.doc.new",
            json!({ "width": 800, "height": 600, "title": "Hero" }),
        ))?;
        session.execute(CommandInvocation::new("painter.layer.add", json!({ "name": "Ink" })))?;
        {
            let docs = session.slot::<PainterDocumentSlot>()?;
            assert!(!docs.splash_open);
            let doc = docs.active_doc().ok_or_else(|| EngineError::Failed("missing active doc".into()))?;
            assert_eq!(doc.layers.len(), 2);
            assert_eq!(doc.layers[1].name, "Ink");
        }

        session.execute(CommandInvocation::new("painter.layer.setBlend", json!({ "id": 2, "blend": "multiply" })))?;
        session.execute(CommandInvocation::new("painter.layer.setOpacity", json!({ "id": 2, "opacity": 0.6 })))?;
        session.execute(CommandInvocation::new("painter.view.zoomSet", json!({ "zoom": 2.0 })))?;

        session.undo()?;
        session.execute(CommandInvocation::new("painter.doc.composite", json!({})))?;

        session.execute(CommandInvocation::new("painter.tool.select", json!({ "tool": "type" })))?;
        let ws = session.slot::<PainterState>()?;
        assert_eq!(ws.active_tool, PainterTool::Type);
        let docs_after = session.slot::<PainterDocumentSlot>()?;
        assert!(docs_after.fonts.system_loaded);
        Ok(())
    }

    #[test]
    fn interactive_stroke_is_single_undo_step_and_fill_eyedrop_work() -> Result<()> {
        let mut session = boot_painter_session();
        session.execute(CommandInvocation::new(
            "painter.doc.new",
            json!({ "width": 128, "height": 128, "title": "PaintTest" }),
        ))?;
        session.execute(CommandInvocation::new(
            "painter.brush.set",
            json!({ "size": 10.0, "hardness": 100.0, "opacity": 100.0, "color": [10, 200, 30, 255] }),
        ))?;

        let history_before = session.history_entries().len();
        session.execute(CommandInvocation::new("painter.stroke.begin", json!({ "x": 20.0, "y": 20.0 })))?;
        session.execute(CommandInvocation::new(
            "painter.stroke.move",
            json!({ "points": [{ "x": 30.0, "y": 20.0 }, { "x": 40.0, "y": 20.0 }] }),
        ))?;
        // Mid-stroke moves must NOT pollute Undo stack yet.
        assert_eq!(session.history_entries().len(), history_before);
        session.execute(CommandInvocation::new("painter.stroke.end", json!({})))?;
        assert_eq!(session.history_entries().len(), history_before + 1);

        // Eyedrop painted pixel -> green; undo -> white canvas again!
        let drop = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 30.0, "y": 20.0 })))?;
        assert_eq!(drop.data.get("color"), Some(&json!([10, 200, 30, 255])));

        session.undo()?;
        let after_undo =
            session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 30.0, "y": 20.0 })))?;
        assert_eq!(after_undo.data.get("color"), Some(&json!([255, 255, 255, 255])));

        // Redo restores the stroke cleanly.
        session.redo()?;
        let after_redo =
            session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 30.0, "y": 20.0 })))?;
        assert_eq!(after_redo.data.get("color"), Some(&json!([10, 200, 30, 255])));

        // Paint bucket fills background cleanly with new FG color (stays white -> red on untouched corner).
        session.execute(CommandInvocation::new("painter.brush.set", json!({ "color": [200, 40, 80, 255] })))?;
        session.execute(CommandInvocation::new("painter.tool.fill", json!({ "x": 100.0, "y": 100.0 })))?;
        let filled =
            session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 100.0, "y": 100.0 })))?;
        assert_eq!(filled.data.get("color"), Some(&json!([200, 40, 80, 255])));

        // Color set accepts hex, preserves chromatic hue, and swatches.add stores unique entry.
        session.execute(CommandInvocation::new("painter.colors.set", json!({ "color": "#1188EE" })))?;
        let before_swatches = session.slot::<PainterState>()?.swatches.len();
        session.execute(CommandInvocation::new("painter.swatches.add", json!({ "name": "Azure" })))?;
        session.execute(CommandInvocation::new("painter.swatches.add", json!({ "name": "Dup" })))?;
        assert_eq!(session.slot::<PainterState>()?.swatches.len(), before_swatches + 1);
        Ok(())
    }

    #[test]
    fn selection_clipboard_move_and_crop_work_headlessly() -> Result<()> {
        let mut session = boot_painter_session();
        session.execute(CommandInvocation::new(
            "painter.doc.new",
            json!({ "width": 100, "height": 100, "title": "SelCrop" }),
        ))?;
        session.execute(CommandInvocation::new(
            "painter.brush.set",
            json!({ "size": 30.0, "hardness": 100.0, "opacity": 100.0, "color": [12, 120, 220, 255] }),
        ))?;

        // Select `[20, 40) x [20, 40)` then stroke across `[10..40]` -> outside selection stays white.
        session.execute(CommandInvocation::new(
            "painter.select.rect",
            json!({ "x0": 20.0, "y0": 20.0, "x1": 40.0, "y1": 40.0 }),
        ))?;
        session.execute(CommandInvocation::new("painter.stroke.apply", json!({ "x": 20.0, "y": 30.0 })))?;
        let inside =
            session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 25.0, "y": 30.0 })))?;
        let outside =
            session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 15.0, "y": 30.0 })))?;
        assert_eq!(inside.data.get("color"), Some(&json!([12, 120, 220, 255])));
        assert_eq!(outside.data.get("color"), Some(&json!([255, 255, 255, 255])));

        // Copy & Paste creates layer 2, Move shifts layer 2 pixels right by 30 px.
        session.execute(CommandInvocation::new("painter.edit.copy", json!({})))?;
        session.execute(CommandInvocation::new("painter.select.deselect", json!({})))?;
        session.execute(CommandInvocation::new("painter.edit.paste", json!({})))?;
        session.execute(CommandInvocation::new("painter.layer.move", json!({ "dx": 30, "dy": 0 })))?;
        let moved = session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 55.0, "y": 30.0 })))?;
        assert_eq!(moved.data.get("color"), Some(&json!([12, 120, 220, 255])));

        // Crop to `[50, 20) .. [90, 60)` (40x40) -> pixel at `(55, 30)` moves to `(5, 10)`, Undo restores 100x100.
        session
            .execute(CommandInvocation::new("painter.doc.crop", json!({ "x0": 50, "y0": 20, "x1": 90, "y1": 60 })))?;
        assert_eq!(
            session.slot::<PainterDocumentSlot>()?.active_doc().map(|d| (d.size.width, d.size.height)),
            Some((40, 40))
        );
        let cropped =
            session.execute(CommandInvocation::new("painter.tool.eyedrop", json!({ "x": 5.0, "y": 10.0 })))?;
        assert_eq!(cropped.data.get("color"), Some(&json!([12, 120, 220, 255])));

        session.undo()?;
        assert_eq!(
            session.slot::<PainterDocumentSlot>()?.active_doc().map(|d| (d.size.width, d.size.height)),
            Some((100, 100))
        );
        Ok(())
    }
}

use photon_painter_engine_core::registry::{CommandSpec, always_enabled};
use serde_json::json;

use super::{cmd, cmd_schema, has_active_doc};
use crate::{handlers, new_doc_handlers, selection_handlers, sidebar_ops_handlers, spill};

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        cmd_schema(
            "painter.view.grid",
            "Canvas grids",
            "Toggle automatic pixel grid at 800% zoom and isometric grid overlays",
            json!({"type":"object","properties":{"pixel":{"type":"boolean"},"isometric":{"type":"boolean"}}}),
            always_enabled,
            crate::canvas_options::grid,
            false,
        ),
        cmd_schema(
            "painter.view.splitView",
            "Split View",
            "Toggle or configure a second independent canvas viewport sharing the GPU tile cache (multi-view)",
            json!({
                "type": "object",
                "properties": {
                    "enabled": { "type": "boolean" },
                    "toggle": { "type": "boolean" },
                    "orientation": { "type": "string", "enum": ["vertical", "horizontal"] },
                    "zoom": { "type": ["number", "null"], "minimum": 0.05, "maximum": 32.0 },
                    "pan": {
                        "type": "array",
                        "items": { "type": "number" },
                        "minItems": 2,
                        "maxItems": 2
                    },
                    "rotation_deg": { "type": "number" },
                    "reset": { "type": "boolean" }
                }
            }),
            always_enabled,
            crate::canvas_options::split_view,
            false,
        ),
        cmd_schema(
            "painter.doc.new",
            "New Document",
            "Create a new layered document",
            json!({
                "type": "object",
                "properties": {
                    "width": { "type": "integer", "minimum": 1, "maximum": 32768 },
                    "height": { "type": "integer", "minimum": 1, "maximum": 32768 },
                    "dpi": { "type": "integer", "minimum": 1, "maximum": 2400 },
                    "title": { "type": "string" },
                    "transparent": { "type": "boolean" },
                    "bg_preset": { "type": "string", "enum": ["white", "black", "transparent", "custom"] },
                    "bg_mode": { "type": "string", "enum": ["as_first_layer", "locked_background", "none"] },
                    "color_mode": { "type": "string", "enum": ["rgb8", "rgb16", "cmyk", "grayscale"] },
                    "add_empty_layer": { "type": "boolean" }
                }
            }),
            always_enabled,
            handlers::handle_doc_new,
            true,
        ),
        cmd(
            "painter.doc.newFromClipboard",
            "New Document from Clipboard",
            "Create a new document from current raster clipboard image",
            always_enabled,
            new_doc_handlers::handle_doc_new_from_clipboard,
            true,
        ),
        cmd_schema(
            "painter.doc.removeRecent",
            "Remove Recent Document",
            "Remove one path from the recent files list",
            json!({
                "type": "object",
                "required": ["path"],
                "properties": { "path": { "type": "string" } }
            }),
            always_enabled,
            new_doc_handlers::handle_doc_remove_recent,
            false,
        ),
        cmd(
            "painter.doc.clearRecent",
            "Clear Recent Documents",
            "Clear the recent files list",
            always_enabled,
            new_doc_handlers::handle_doc_clear_recent,
            false,
        ),
        cmd(
            "painter.newDocDialog.open",
            "Open New Document Dialog",
            "Open the two-pane New Document modal dialog",
            always_enabled,
            new_doc_handlers::handle_new_dialog_open,
            false,
        ),
        cmd(
            "painter.newDocDialog.close",
            "Close New Document Dialog",
            "Cancel and close the New Document modal dialog",
            always_enabled,
            new_doc_handlers::handle_new_dialog_close,
            false,
        ),
        cmd(
            "painter.newDocDialog.reset",
            "Reset New Document Dialog",
            "Reset New Document draft settings to defaults",
            always_enabled,
            new_doc_handlers::handle_new_dialog_reset,
            false,
        ),
        cmd(
            "painter.newDocDialog.selectCategory",
            "Select New Document Category",
            "Switch active preset category tab in New Document dialog",
            always_enabled,
            new_doc_handlers::handle_new_dialog_select_category,
            false,
        ),
        cmd(
            "painter.newDocDialog.selectPreset",
            "Select New Document Preset",
            "Apply a built-in, recent, or saved preset to New Document draft",
            always_enabled,
            new_doc_handlers::handle_new_dialog_select_preset,
            false,
        ),
        cmd(
            "painter.newDocDialog.update",
            "Update New Document Draft",
            "Update New Document dimensions, units, DPI, color model, or background",
            always_enabled,
            new_doc_handlers::handle_new_dialog_update,
            false,
        ),
        cmd(
            "painter.newDocDialog.savePreset",
            "Save New Document Preset",
            "Save current New Document configuration as a reusable user preset",
            always_enabled,
            new_doc_handlers::handle_new_dialog_save_preset,
            false,
        ),
        cmd(
            "painter.newDocDialog.deletePreset",
            "Delete New Document Preset",
            "Remove a user saved preset from New Document dialog",
            always_enabled,
            new_doc_handlers::handle_new_dialog_delete_preset,
            false,
        ),
        cmd(
            "painter.newDocDialog.confirm",
            "Confirm New Document",
            "Create document from the active New Document modal draft",
            always_enabled,
            new_doc_handlers::handle_new_dialog_confirm,
            true,
        ),
        cmd_schema(
            "painter.doc.open",
            "Open Image/Project",
            "Open a .pcz, .ora, .psd, .svg, or raster image file as a tab",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "focus": { "type": "boolean" }
                },
                "required": ["path"]
            }),
            always_enabled,
            handlers::handle_doc_open,
            false,
        ),
        cmd_schema(
            "painter.doc.export",
            "Export Image/ORA",
            "Export active document to .ora or PNG/JPEG/WebP/BMP/TIFF",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "quality": { "type": "integer", "minimum": 1, "maximum": 100 },
                    "mark_saved": { "type": "boolean" }
                },
                "required": ["path"]
            }),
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
        cmd_schema(
            "painter.doc.close",
            "Close Document",
            "Close the active or specified document tab (prompts if unsaved unless `force: true`)",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "force": { "type": "boolean" },
                    "for_app_exit": { "type": "boolean" }
                }
            }),
            always_enabled,
            handlers::handle_doc_close,
            true,
        ),
        cmd_schema(
            "painter.doc.closeOthers",
            "Close Other Documents",
            "Close every open document tab except the active or specified one",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "force": { "type": "boolean" }
                }
            }),
            always_enabled,
            handlers::handle_doc_close_others,
            false,
        ),
        cmd_schema(
            "painter.doc.closeRight",
            "Close Documents to Right",
            "Close all document tabs to the right of the active or specified tab",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "force": { "type": "boolean" }
                }
            }),
            always_enabled,
            handlers::handle_doc_close_right,
            false,
        ),
        cmd(
            "painter.doc.closeSaved",
            "Close Saved Documents",
            "Close all unmodified open document tabs",
            always_enabled,
            handlers::handle_doc_close_saved,
            false,
        ),
        cmd_schema(
            "painter.doc.closeAll",
            "Close All Documents",
            "Close every open document tab and return to Home",
            json!({
                "type": "object",
                "properties": {
                    "force": { "type": "boolean" },
                    "for_app_exit": { "type": "boolean" }
                }
            }),
            always_enabled,
            handlers::handle_doc_close_all,
            false,
        ),
        cmd_schema(
            "painter.doc.unsavedResolve",
            "Resolve Unsaved Close",
            "Confirm Save or Don't Save for the pending unsaved-changes close operation",
            json!({
                "type": "object",
                "properties": { "action": { "type": "string", "enum": ["save", "discard"] } },
                "required": ["action"]
            }),
            always_enabled,
            handlers::handle_doc_unsaved_resolve,
            false,
        ),
        cmd(
            "painter.doc.unsavedCancel",
            "Cancel Unsaved Close",
            "Abort the pending unsaved-changes close operation",
            always_enabled,
            handlers::handle_doc_unsaved_cancel,
            false,
        ),
        cmd_schema(
            "painter.doc.select",
            "Select Document Tab",
            "Switch active document tab and hide Home screen",
            json!({
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "integer", "minimum": 1 } }
            }),
            always_enabled,
            handlers::handle_doc_select,
            false,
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
        cmd_schema(
            "painter.view.canvasOnly",
            "Canvas-Only Mode",
            "Toggle distraction-free canvas-only workspace (Krita Tab mode)",
            json!({
                "type": "object",
                "properties": {
                    "enabled": { "type": "boolean" }
                }
            }),
            always_enabled,
            handlers::handle_view_canvas_only,
            false,
        ),
        cmd_schema(
            "painter.view.popupPalette",
            "Pop-up Palette",
            "Open or close the Krita-style radial Pop-up Palette on canvas",
            json!({
                "type": "object",
                "properties": {
                    "open": { "type": "boolean" }
                }
            }),
            has_active_doc,
            handlers::handle_view_popup_palette,
            false,
        ),
        cmd_schema(
            "painter.palette.toggleFavorite",
            "Toggle Favorite Brush",
            "Add or remove a brush preset from the Pop-up Palette favorite slots",
            json!({
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string" }
                }
            }),
            always_enabled,
            handlers::handle_palette_toggle_favorite,
            false,
        ),
        cmd_schema(
            "painter.assistant.add",
            "Add Drawing Assistant",
            "Add a geometric Krita-style drawing assistant (ruler, parallel, ellipse, concentric_ellipse, fisheye, vanishing_point, two_point, perspective, spline)",
            json!({
                "type": "object",
                "required": ["kind"],
                "properties": {
                    "kind": { "type": "string", "enum": ["ruler", "parallel", "ellipse", "concentric_ellipse", "fisheye", "vanishing_point", "two_point", "perspective", "spline"] },
                    "x0": { "type": "number" },
                    "y0": { "type": "number" },
                    "x1": { "type": "number" },
                    "y1": { "type": "number" },
                    "x2": { "type": "number" },
                    "y2": { "type": "number" },
                    "x3": { "type": "number" },
                    "y3": { "type": "number" },
                    "cx": { "type": "number" },
                    "cy": { "type": "number" },
                    "rx": { "type": "number" },
                    "ry": { "type": "number" },
                    "rotation_deg": { "type": "number" },
                    "subdivisions": { "type": "integer", "minimum": 1, "maximum": 16 },
                    "x": { "type": "number" },
                    "y": { "type": "number" }
                }
            }),
            has_active_doc,
            handlers::handle_assistant_add,
            false,
        ),
        cmd_schema(
            "painter.assistant.remove",
            "Remove Drawing Assistant",
            "Remove a drawing assistant by id",
            json!({
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "integer", "minimum": 1 } }
            }),
            has_active_doc,
            handlers::handle_assistant_remove,
            false,
        ),
        cmd(
            "painter.assistant.clear",
            "Clear Drawing Assistants",
            "Remove all drawing assistants from the active document",
            has_active_doc,
            handlers::handle_assistant_clear,
            false,
        ),
        cmd_schema(
            "painter.assistant.setOptions",
            "Set Assistant Options",
            "Toggle or set visibility and snapping for drawing assistants",
            json!({
                "type": "object",
                "properties": {
                    "visible": { "type": "boolean" },
                    "snap": { "type": "boolean" },
                    "toggle_visible": { "type": "boolean" },
                    "toggle_snap": { "type": "boolean" }
                }
            }),
            has_active_doc,
            handlers::handle_assistant_set_options,
            false,
        ),
        cmd_schema(
            "painter.view.toggleWrapAround",
            "Wrap-Around Mode",
            "Toggle seamless Krita Wrap-Around Mode for tileable textures",
            json!({
                "type": "object",
                "properties": {
                    "enabled": { "type": "boolean" }
                }
            }),
            has_active_doc,
            handlers::handle_view_toggle_wrap_around,
            false,
        ),
        cmd_schema(
            "painter.reference.add",
            "Add Reference Image",
            "Add a floating Krita-style reference image beside or over the canvas (excluded from export)",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "label": { "type": "string" },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "scale": { "type": "number", "minimum": 0.05, "maximum": 16.0 },
                    "opacity": { "type": "number", "minimum": 0.05, "maximum": 1.0 },
                    "width": { "type": "integer", "minimum": 1, "maximum": 1024 },
                    "height": { "type": "integer", "minimum": 1, "maximum": 1024 },
                    "color": {}
                }
            }),
            has_active_doc,
            handlers::handle_reference_add,
            false,
        ),
        cmd_schema(
            "painter.reference.update",
            "Update Reference Image",
            "Move, scale, adjust opacity, or toggle visibility of a reference image",
            json!({
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "scale": { "type": "number", "minimum": 0.05, "maximum": 16.0 },
                    "opacity": { "type": "number", "minimum": 0.05, "maximum": 1.0 },
                    "visible": { "type": "boolean" }
                }
            }),
            has_active_doc,
            handlers::handle_reference_update,
            false,
        ),
        cmd_schema(
            "painter.reference.remove",
            "Remove Reference Image",
            "Remove a reference image by id",
            json!({
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "integer", "minimum": 1 } }
            }),
            has_active_doc,
            handlers::handle_reference_remove,
            false,
        ),
        cmd(
            "painter.reference.clear",
            "Clear Reference Images",
            "Remove all reference images from the active document",
            has_active_doc,
            handlers::handle_reference_clear,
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
        cmd_schema(
            "painter.view.setSidebarMode",
            "Set Right Sidebar Mode",
            "Switch right sidebar between Docked and Floating overlay mode",
            json!({
                "type": "object",
                "required": ["mode"],
                "properties": { "mode": { "type": "string", "enum": ["docked", "floating"] } }
            }),
            always_enabled,
            handlers::handle_view_set_sidebar_mode,
            false,
        ),
        cmd(
            "painter.view.toggleSidebarFloating",
            "Toggle Floating Right Sidebar",
            "Toggle right sidebar between Docked and Floating overlay mode",
            always_enabled,
            handlers::handle_view_toggle_sidebar_floating,
            false,
        ),
        cmd(
            "painter.view.toggleSidebarPinned",
            "Pin Floating Right Sidebar",
            "Keep the floating right sidebar open while painting on canvas",
            always_enabled,
            handlers::handle_view_toggle_sidebar_pinned,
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
        cmd_schema(
            "painter.view.toggleMirror",
            "Mirror Canvas View",
            "Flip the active canvas view horizontally without modifying document pixels",
            json!({ "type": "object", "properties": { "enabled": { "type": "boolean" } } }),
            has_active_doc,
            handlers::handle_view_toggle_mirror,
            false,
        ),
        cmd(
            "painter.view.resetAll",
            "Reset View",
            "Reset canvas zoom, pan, rotation, and horizontal mirror",
            has_active_doc,
            handlers::handle_view_reset_all,
            false,
        ),
        cmd(
            "painter.fonts.loadSystem",
            "Load System Fonts",
            "Lazily index OS fonts for text tool",
            always_enabled,
            handlers::handle_fonts_load_system,
            false,
        ),
        cmd_schema(
            "painter.doc.save",
            "Save Document",
            "Save document back to its source path (fails if untitled; use `painter.doc.export` instead)",
            json!({ "type": "object" }),
            has_active_doc,
            handlers::handle_doc_save,
            false,
        ),
        cmd_schema(
            "painter.doc.autosave",
            "Auto-Save Recovery Snapshots",
            "Write lossless `.pcz` recovery snapshots for all dirty documents",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "dir": { "type": "string" }
                }
            }),
            always_enabled,
            crate::autosave::handle_doc_autosave,
            false,
        ),
        cmd_schema(
            "painter.doc.listRecovery",
            "List Recovery Snapshots",
            "List available `.pcz` crash-recovery snapshots",
            json!({
                "type": "object",
                "properties": { "dir": { "type": "string" } }
            }),
            always_enabled,
            crate::autosave::handle_doc_list_recovery,
            false,
        ),
        cmd_schema(
            "painter.doc.recover",
            "Recover Auto-Saved Documents",
            "Restore one or all `.pcz` crash-recovery snapshots as open documents",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "dir": { "type": "string" }
                }
            }),
            always_enabled,
            crate::autosave::handle_doc_recover,
            false,
        ),
        cmd_schema(
            "painter.doc.discardRecovery",
            "Discard Recovery Snapshots",
            "Delete one or all `.pcz` crash-recovery snapshots",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "dir": { "type": "string" }
                }
            }),
            always_enabled,
            crate::autosave::handle_doc_discard_recovery,
            false,
        ),
        cmd_schema(
            "painter.snapshot.create",
            "Create Document Snapshot",
            "Capture a named in-session snapshot of the active document layers",
            json!({
                "type": "object",
                "properties": { "name": { "type": "string" } }
            }),
            has_active_doc,
            crate::snapshots::handle_snapshot_create,
            false,
        ),
        cmd_schema(
            "painter.snapshot.restore",
            "Restore Document Snapshot",
            "Restore the active document layers from a saved in-session snapshot (undoable)",
            json!({
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "integer", "minimum": 1 } }
            }),
            has_active_doc,
            crate::snapshots::handle_snapshot_restore,
            true,
        ),
        cmd_schema(
            "painter.snapshot.delete",
            "Delete Document Snapshot",
            "Delete a saved in-session snapshot by id",
            json!({
                "type": "object",
                "required": ["id"],
                "properties": { "id": { "type": "integer", "minimum": 1 } }
            }),
            has_active_doc,
            crate::snapshots::handle_snapshot_delete,
            false,
        ),
        cmd_schema(
            "painter.snapshot.rename",
            "Rename Document Snapshot",
            "Rename a saved in-session snapshot by id",
            json!({
                "type": "object",
                "required": ["id", "name"],
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "name": { "type": "string", "minLength": 1 }
                }
            }),
            has_active_doc,
            crate::snapshots::handle_snapshot_rename,
            false,
        ),
        cmd_schema(
            "painter.snapshot.list",
            "List Document Snapshots",
            "List all saved in-session snapshots for the active document",
            json!({ "type": "object" }),
            has_active_doc,
            crate::snapshots::handle_snapshot_list,
            false,
        ),
        cmd_schema(
            "painter.recorder.start",
            "Start Timelapse Recorder",
            "Start saving numbered PNG timelapse frames into a directory on stroke commit",
            json!({
                "type": "object",
                "required": ["dir"],
                "properties": {
                    "dir": { "type": "string", "minLength": 1 },
                    "max_side": { "type": "integer", "minimum": 64, "maximum": 4096 },
                    "every_n_strokes": { "type": "integer", "minimum": 1, "maximum": 100 },
                    "resume": { "type": "boolean" },
                    "capture_initial": { "type": "boolean" }
                }
            }),
            always_enabled,
            crate::recorder::handle_recorder_start,
            false,
        ),
        cmd_schema(
            "painter.recorder.stop",
            "Stop Timelapse Recorder",
            "Stop automatic timelapse frame recording",
            json!({ "type": "object" }),
            always_enabled,
            crate::recorder::handle_recorder_stop,
            false,
        ),
        cmd_schema(
            "painter.recorder.capture",
            "Capture Timelapse Frame",
            "Manually write one flattened PNG frame to the timelapse output directory",
            json!({
                "type": "object",
                "properties": {
                    "dir": { "type": "string", "minLength": 1 }
                }
            }),
            has_active_doc,
            crate::recorder::handle_recorder_capture,
            false,
        ),
        cmd_schema(
            "painter.recorder.status",
            "Timelapse Recorder Status",
            "Inspect current timelapse recording state, output directory, and frame count",
            json!({ "type": "object" }),
            always_enabled,
            crate::recorder::handle_recorder_status,
            false,
        ),
        cmd_schema(
            "painter.doc.setColorMode",
            "Set Color Mode",
            "Change active document color mode (RGB 8/16, CMYK, Grayscale)",
            json!({
                "type": "object",
                "required": ["mode"],
                "properties": { "mode": { "type": "string", "enum": ["rgb8", "rgb16", "cmyk", "grayscale"] } }
            }),
            has_active_doc,
            handlers::handle_doc_set_color_mode,
            true,
        ),
        cmd_schema(
            "painter.doc.setBackground",
            "Set Document Background",
            "Set the hard-locked document background backdrop color (`[r, g, b, a]`)",
            json!({
                "type": "object",
                "required": ["rgba"],
                "properties": {
                    "rgba": {
                        "type": "array",
                        "minItems": 4,
                        "maxItems": 4,
                        "items": { "type": "integer", "minimum": 0, "maximum": 255 }
                    }
                }
            }),
            has_active_doc,
            handlers::handle_doc_set_background,
            true,
        ),
        cmd(
            "painter.doc.cloneBackgroundToLayer",
            "Clone Background to Layer",
            "Create an editable raster layer filled with the document background color",
            has_active_doc,
            handlers::handle_doc_clone_background_to_layer,
            true,
        ),
        cmd_schema(
            "painter.doc.resize",
            "Image Size",
            "Resample active document layers, masks, selections, and dimensions using Exact or Pad & Fill mode",
            json!({
                "type": "object",
                "properties": {
                    "width": { "type": "integer", "minimum": 1, "maximum": crate::doc::MAX_CANVAS_SIDE },
                    "height": { "type": "integer", "minimum": 1, "maximum": crate::doc::MAX_CANVAS_SIDE },
                    "dpi": { "type": "integer", "minimum": 1, "maximum": 2400 },
                    "mode": { "type": "string", "enum": ["exact", "pad_fill"] },
                    "filter": {
                        "type": "string",
                        "enum": [
                            "nearest",
                            "bilinear",
                            "bicubic",
                            "bicubic_smoother",
                            "bicubic_sharper",
                            "bicubic_automatic",
                            "gaussian",
                            "lanczos"
                        ]
                    },
                    "bg_choice": {
                        "type": "string",
                        "enum": ["keep_current", "transparent", "white", "black", "custom"]
                    },
                    "bg_color": { "type": "string", "description": "Hex RGB color (#RRGGBB) when bg_choice is custom" }
                }
            }),
            has_active_doc,
            handlers::handle_doc_resize,
            true,
        ),
        cmd_schema(
            "painter.doc.canvasSize",
            "Canvas Size",
            "Expand or crop canvas width and height around one of nine anchor positions without scaling pixels",
            json!({
                "type": "object",
                "properties": {
                    "width": { "type": "integer", "minimum": 1, "maximum": crate::doc::MAX_CANVAS_SIDE },
                    "height": { "type": "integer", "minimum": 1, "maximum": crate::doc::MAX_CANVAS_SIDE },
                    "anchor": { "type": "string", "enum": crate::doc::CanvasAnchor::ALL },
                    "bg_choice": {
                        "type": "string",
                        "enum": ["keep_current", "transparent", "white", "black", "custom"]
                    },
                    "bg_color": { "type": "string", "description": "Hex RGB color (#RRGGBB) when bg_choice is custom" }
                }
            }),
            has_active_doc,
            handlers::handle_doc_canvas_size,
            true,
        ),
        cmd(
            "painter.dialog.imageSize",
            "Image Size Dialog",
            "Open modal Image Size dialog",
            has_active_doc,
            handlers::handle_dialog_image_size,
            false,
        ),
        cmd(
            "painter.dialog.canvasSize",
            "Canvas Size Dialog",
            "Open modal Canvas Size dialog",
            has_active_doc,
            handlers::handle_dialog_canvas_size,
            false,
        ),
        cmd(
            "painter.dialog.about",
            "About Photon Painter",
            "Open About Photon Painter info dialog",
            always_enabled,
            handlers::handle_dialog_about,
            false,
        ),
        cmd_schema(
            "painter.doc.crop",
            "Crop Canvas",
            "Crop canvas and all raster layers to rectangle (or active selection when omitted). Set preserve_pixels=true for non-destructive crop and allow_outside=true to expand canvas beyond original bounds.",
            json!({
                "type": "object",
                "properties": {
                    "x0": { "type": "integer" },
                    "y0": { "type": "integer" },
                    "x1": { "type": "integer" },
                    "y1": { "type": "integer" },
                    "x": { "type": "integer" },
                    "y": { "type": "integer" },
                    "width": { "type": "integer", "minimum": 1 },
                    "height": { "type": "integer", "minimum": 1 },
                    "preserve_pixels": { "type": "boolean" },
                    "allow_outside": { "type": "boolean" }
                }
            }),
            has_active_doc,
            selection_handlers::handle_doc_crop,
            true,
        ),
        cmd_schema(
            "painter.history.jump",
            "Jump to History State",
            "Jump directly to any entry in the session undo/redo history by index",
            json!({
                "type": "object",
                "properties": { "index": { "type": "integer", "minimum": 0 } },
                "required": ["index"]
            }),
            always_enabled,
            sidebar_ops_handlers::handle_history_jump,
            false,
        ),
        cmd_schema(
            "painter.channels.toggle",
            "Toggle Color Channel",
            "Toggle visibility/editing of a color or alpha channel (r, g, b, a, rgb, all, alpha)",
            json!({
                "type": "object",
                "properties": {
                    "channel": { "type": "string" },
                    "id": { "type": "integer", "minimum": 1 },
                    "index": { "type": "integer", "minimum": 0 },
                    "enabled": { "type": "boolean" }
                },
                "required": ["channel"]
            }),
            has_active_doc,
            sidebar_ops_handlers::handle_channels_toggle,
            true,
        ),
        cmd(
            "painter.channels.reset",
            "Reset Channels",
            "Enable all RGBA channels on the active document",
            has_active_doc,
            sidebar_ops_handlers::handle_channels_reset,
            true,
        ),
        cmd_schema(
            "painter.channels.target",
            "Target Channel",
            "Select the active color channel(s), composite, layer mask, quick mask, or alpha channel",
            json!({
                "type": "object",
                "properties": {
                    "target": { "type": "string", "enum": ["composite", "rgb", "gray", "r", "g", "b", "mask", "quick_mask", "alpha"] },
                    "id": { "type": "integer", "minimum": 1 },
                    "index": { "type": "integer", "minimum": 0 },
                    "extend": { "type": "boolean" }
                },
                "required": ["target"]
            }),
            has_active_doc,
            crate::channels::handle_channels_target,
            true,
        ),
        cmd_schema(
            "painter.channels.new",
            "New Alpha Channel",
            "Create a new persistent 8-bit Alpha or Spot channel on the active document",
            json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "from_selection": { "type": "boolean" },
                    "target": { "type": "boolean" },
                    "color": { "type": "array", "items": { "type": "integer" } },
                    "opacity": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                    "indicates": { "type": "string", "enum": ["masked_areas", "selected_areas"] },
                    "spot": { "type": ["object", "null"] }
                }
            }),
            has_active_doc,
            crate::alpha_channel_handlers::handle_channels_new,
            true,
        ),
        cmd_schema(
            "painter.channels.duplicate",
            "Duplicate Alpha Channel",
            "Duplicate an Alpha or Spot channel",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "index": { "type": "integer", "minimum": 0 },
                    "name": { "type": "string" }
                }
            }),
            has_active_doc,
            crate::alpha_channel_handlers::handle_channels_duplicate,
            true,
        ),
        cmd_schema(
            "painter.channels.delete",
            "Delete Alpha Channel",
            "Delete an Alpha or Spot channel by id, index, or active target",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "index": { "type": "integer", "minimum": 0 }
                }
            }),
            has_active_doc,
            crate::alpha_channel_handlers::handle_channels_delete,
            true,
        ),
        cmd_schema(
            "painter.channels.rename",
            "Rename Alpha Channel",
            "Rename an Alpha or Spot channel",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "index": { "type": "integer", "minimum": 0 },
                    "name": { "type": "string" }
                },
                "required": ["name"]
            }),
            has_active_doc,
            crate::alpha_channel_handlers::handle_channels_rename,
            true,
        ),
        cmd_schema(
            "painter.channels.reorder",
            "Reorder Alpha Channel",
            "Move an Alpha or Spot channel to a new position",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "index": { "type": "integer", "minimum": 0 },
                    "to_index": { "type": "integer", "minimum": 0 }
                },
                "required": ["to_index"]
            }),
            has_active_doc,
            crate::alpha_channel_handlers::handle_channels_reorder,
            true,
        ),
        cmd_schema(
            "painter.channels.options",
            "Channel Options",
            "Configure name, display color, opacity, masked/selected mode, or spot ink",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "index": { "type": "integer", "minimum": 0 },
                    "name": { "type": "string" },
                    "color": { "type": "array", "items": { "type": "integer" } },
                    "opacity": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                    "indicates": { "type": "string", "enum": ["masked_areas", "selected_areas"] },
                    "spot": { "type": ["object", "null"] }
                }
            }),
            has_active_doc,
            crate::alpha_channel_handlers::handle_channels_options,
            true,
        ),
        cmd_schema(
            "painter.dialog.channelOptions",
            "Channel Options Dialog",
            "Open modal dialog to edit Alpha or Spot channel options",
            json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "index": { "type": "integer", "minimum": 0 }
                }
            }),
            has_active_doc,
            crate::alpha_channel_handlers::handle_dialog_channel_options,
            false,
        ),
        cmd_schema(
            "painter.guides.add",
            "Add Guide",
            "Add a horizontal or vertical alignment guide to the active document",
            json!({
                "type": "object",
                "properties": {
                    "horizontal": { "type": "boolean" },
                    "orientation": { "type": "string", "enum": ["horizontal", "vertical"] },
                    "pos_px": { "type": "number" }
                }
            }),
            has_active_doc,
            sidebar_ops_handlers::handle_guides_add,
            true,
        ),
        cmd_schema(
            "painter.guides.remove",
            "Remove Guide",
            "Remove an alignment guide by ID",
            json!({
                "type": "object",
                "properties": { "id": { "type": "integer" } },
                "required": ["id"]
            }),
            has_active_doc,
            sidebar_ops_handlers::handle_guides_remove,
            true,
        ),
        cmd_schema(
            "painter.guides.move",
            "Move Guide",
            "Reposition an existing canvas guide by ID",
            json!({
                "type": "object",
                "required": ["id", "pos_px"],
                "properties": {
                    "id": { "type": "integer", "minimum": 1 },
                    "pos_px": { "type": "number" },
                    "horizontal": { "type": "boolean" }
                }
            }),
            has_active_doc,
            sidebar_ops_handlers::handle_guides_move,
            true,
        ),
        cmd(
            "painter.guides.clear",
            "Clear Guides",
            "Remove all alignment guides from the active document",
            has_active_doc,
            sidebar_ops_handlers::handle_guides_clear,
            true,
        ),
        cmd_schema(
            "painter.guides.toggleLock",
            "Lock Guides",
            "Lock or unlock canvas guides against edits",
            json!({ "type": "object", "properties": { "locked": { "type": "boolean" } } }),
            has_active_doc,
            sidebar_ops_handlers::handle_guides_toggle_lock,
            true,
        ),
        cmd_schema(
            "painter.view.toggleRulers",
            "Toggle Rulers",
            "Show or hide canvas edge pixel rulers",
            json!({ "type": "object", "properties": { "enabled": { "type": "boolean" } } }),
            always_enabled,
            sidebar_ops_handlers::handle_view_toggle_rulers,
            false,
        ),
        cmd_schema(
            "painter.view.toggleGuides",
            "Toggle Guides",
            "Show or hide alignment guides overlay",
            json!({ "type": "object", "properties": { "enabled": { "type": "boolean" } } }),
            always_enabled,
            sidebar_ops_handlers::handle_view_toggle_guides,
            false,
        ),
        cmd_schema(
            "painter.view.toggleSnap",
            "Toggle Snap",
            "Enable or disable snapping to guides",
            json!({ "type": "object", "properties": { "enabled": { "type": "boolean" } } }),
            always_enabled,
            sidebar_ops_handlers::handle_view_toggle_snap,
            false,
        ),
        cmd(
            "painter.memory.stats",
            "Memory Statistics",
            "Report active tile count, RAM bytes, spill store usage, and undo history depth",
            always_enabled,
            spill::handle_memory_stats,
            false,
        ),
        cmd(
            "painter.memory.purgeHistory",
            "Purge History",
            "Clear undo/redo history snapshots and purge spilled history tiles from disk",
            always_enabled,
            spill::handle_memory_purge_history,
            false,
        ),
    ]
}

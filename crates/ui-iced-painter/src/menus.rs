//! Top studio menu bar (`File / Edit / Image / Layer / Select / Filter / View / Window / Help`)
//! dispatching directly to `painter.*` engine commands or shell file dialogs.

use photon_cz_engine::{ColorMode, I18nCatalog, Locale, TOOL_SECTIONS, TextAlign};
use photon_cz_ui_kit::{MenuBarModel, MenuNode, TopMenuSpec, truncate_filename_preserving_ext};
use serde_json::json;

/// Live enablement flags projected from `Session` to Painter's top MenuBar.
#[derive(Clone, Debug, Default)]
pub struct MenuEnableFlags {
    pub has_doc: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub has_selection: bool,
    pub has_clipboard: bool,
    pub has_recent: bool,
    pub has_vector_layer: bool,
    pub has_path_node: bool,
    pub can_rasterize: bool,
    pub type_align: TextAlign,
    pub tool_rail_two_columns: bool,
    pub quick_mask: bool,
    pub color_mode: Option<ColorMode>,
    pub recent_files: Vec<(String, String)>,
    pub open_tabs: Vec<(u64, String, bool)>,
}

/// Builds the full 10-menu Painter Studio menu bar with 100% UI parity and EN/VI i18n.
pub fn build_painter_menu_bar(i18n: &I18nCatalog, locale: Locale, flags: MenuEnableFlags) -> MenuBarModel {
    let has_doc = flags.has_doc;
    let can_undo = flags.can_undo;
    let can_redo = flags.can_redo;
    let tr = |k: &str| i18n.tr(locale, k);
    let act = |id: &str, label_key: &str, shortcut: &str, cmd: &str, params: serde_json::Value, enabled: bool| {
        MenuBarModel::action(id, tr(label_key), shortcut, cmd, params, enabled)
    };

    MenuBarModel {
        menus: vec![
            TopMenuSpec {
                id: "file".to_string(),
                label: tr("painter.menu.file"),
                items: vec![
                    act("file.new", "painter.menu.file.new", "Ctrl+N", "painter.newDocDialog.open", json!({}), true),
                    act(
                        "file.new_clipboard",
                        "painter.menu.file.new_clipboard",
                        "",
                        "painter.doc.newFromClipboard",
                        json!({}),
                        flags.has_clipboard,
                    ),
                    act("file.open", "painter.menu.file.open", "Ctrl+O", "painter.dialog.open", json!({}), true),
                    MenuNode::Submenu {
                        id: "file.recent".to_string(),
                        label: tr("painter.menu.file.open_recent"),
                        enabled: !flags.recent_files.is_empty(),
                        children: {
                            let mut children: Vec<MenuNode> = flags
                                .recent_files
                                .iter()
                                .enumerate()
                                .map(|(idx, (path, name))| {
                                    MenuBarModel::action(
                                        format!("file.recent.{idx}"),
                                        truncate_filename_preserving_ext(name, 24),
                                        "",
                                        "painter.doc.open",
                                        json!({ "path": path }),
                                        true,
                                    )
                                })
                                .collect();
                            if !children.is_empty() {
                                children.push(MenuNode::Separator);
                            }
                            children.push(act(
                                "file.clear_recent",
                                "painter.menu.file.clear_recent",
                                "",
                                "painter.doc.clearRecent",
                                json!({}),
                                flags.has_recent,
                            ));
                            children
                        },
                    },
                    MenuNode::Separator,
                    act("file.close", "painter.tabs.close_tab", "Ctrl+W", "painter.doc.close", json!({}), has_doc),
                    act(
                        "file.close_others",
                        "painter.tabs.close_others",
                        "",
                        "painter.doc.closeOthers",
                        json!({}),
                        has_doc && flags.open_tabs.len() > 1,
                    ),
                    act(
                        "file.close_all",
                        "painter.tabs.close_all",
                        "Ctrl+Alt+W",
                        "painter.doc.closeAll",
                        json!({}),
                        !flags.open_tabs.is_empty(),
                    ),
                    act("file.save", "painter.menu.file.save", "Ctrl+S", "painter.menu.saveStub", json!({}), has_doc),
                    act(
                        "file.export",
                        "painter.menu.file.export",
                        "Ctrl+Shift+S",
                        "painter.dialog.export",
                        json!({}),
                        has_doc,
                    ),
                    MenuNode::Separator,
                    act("file.home", "painter.menu.file.home", "", "painter.doc.openSplash", json!({}), true),
                ],
            },
            TopMenuSpec {
                id: "edit".to_string(),
                label: tr("painter.menu.edit"),
                items: vec![
                    act("edit.undo", "painter.menu.edit.undo", "Ctrl+Z", "engine.history.undo", json!({}), can_undo),
                    act("edit.redo", "painter.menu.edit.redo", "Ctrl+Y", "engine.history.redo", json!({}), can_redo),
                    MenuNode::Separator,
                    act("edit.cut", "painter.menu.edit.cut", "Ctrl+X", "painter.edit.cut", json!({}), has_doc),
                    act("edit.copy", "painter.menu.edit.copy", "Ctrl+C", "painter.edit.copy", json!({}), has_doc),
                    act(
                        "edit.paste",
                        "painter.menu.edit.paste",
                        "Ctrl+V",
                        "painter.edit.paste",
                        json!({}),
                        has_doc && flags.has_clipboard,
                    ),
                    MenuNode::Separator,
                    act("edit.swap", "painter.menu.edit.swap_colors", "X", "painter.colors.swap", json!({}), true),
                    act(
                        "edit.reset_colors",
                        "painter.menu.edit.reset_colors",
                        "D",
                        "painter.colors.reset",
                        json!({}),
                        true,
                    ),
                    act("edit.add_swatch", "painter.menu.edit.add_swatch", "", "painter.swatches.add", json!({}), true),
                    act("edit.save_brush", "painter.menu.edit.save_brush", "", "painter.brushes.add", json!({}), true),
                    act(
                        "edit.reset_brushes",
                        "painter.menu.edit.reset_brushes",
                        "",
                        "painter.brushes.reset",
                        json!({}),
                        true,
                    ),
                    MenuNode::Separator,
                    act("edit.prefs", "painter.menu.edit.prefs", "Ctrl+K", "settings.open", json!({}), true),
                ],
            },
            TopMenuSpec {
                id: "image".to_string(),
                label: tr("painter.menu.image"),
                items: vec![
                    MenuNode::Submenu {
                        id: "image.mode".to_string(),
                        label: tr("painter.menu.image.mode"),
                        enabled: has_doc,
                        children: vec![
                            MenuBarModel::check(
                                "image.mode.rgb8",
                                tr("painter.menu.image.mode.rgb8"),
                                "",
                                "painter.doc.setColorMode",
                                json!({ "mode": "rgb8" }),
                                has_doc,
                                flags.color_mode == Some(ColorMode::Rgb8),
                            ),
                            MenuBarModel::check(
                                "image.mode.rgb16",
                                tr("painter.menu.image.mode.rgb16"),
                                "",
                                "painter.doc.setColorMode",
                                json!({ "mode": "rgb16" }),
                                has_doc,
                                flags.color_mode == Some(ColorMode::Rgb16),
                            ),
                            MenuBarModel::check(
                                "image.mode.cmyk",
                                tr("painter.menu.image.mode.cmyk"),
                                "",
                                "painter.doc.setColorMode",
                                json!({ "mode": "cmyk8" }),
                                has_doc,
                                flags.color_mode == Some(ColorMode::Cmyk8),
                            ),
                            MenuBarModel::check(
                                "image.mode.gray",
                                tr("painter.menu.image.mode.gray"),
                                "",
                                "painter.doc.setColorMode",
                                json!({ "mode": "gray8" }),
                                has_doc,
                                flags.color_mode == Some(ColorMode::Grayscale8),
                            ),
                        ],
                    },
                    MenuNode::Separator,
                    MenuNode::Submenu {
                        id: "image.adjustments".to_string(),
                        label: tr("painter.menu.image.adjustments"),
                        enabled: has_doc,
                        children: vec![
                            act(
                                "image.adj.bc",
                                "painter.menu.image.adj_bc",
                                "",
                                "painter.dialog.brightnessContrast",
                                json!({}),
                                has_doc,
                            ),
                            act(
                                "image.adj.levels",
                                "painter.menu.image.adj_levels",
                                "Ctrl+L",
                                "painter.dialog.levels",
                                json!({}),
                                has_doc,
                            ),
                            act(
                                "image.adj.hsl",
                                "painter.menu.image.adj_hsl",
                                "Ctrl+U",
                                "painter.dialog.hueSaturation",
                                json!({}),
                                has_doc,
                            ),
                            MenuNode::Separator,
                            act(
                                "image.adj.invert",
                                "painter.menu.image.adj_invert",
                                "Ctrl+I",
                                "painter.adjust.invert",
                                json!({}),
                                has_doc,
                            ),
                            act(
                                "image.adj.desat",
                                "painter.menu.image.adj_desat",
                                "Ctrl+Shift+U",
                                "painter.adjust.desaturate",
                                json!({}),
                                has_doc,
                            ),
                        ],
                    },
                    MenuNode::Separator,
                    act(
                        "image.crop",
                        "painter.menu.image.crop",
                        "",
                        "painter.doc.crop",
                        json!({}),
                        has_doc && flags.has_selection,
                    ),
                    act(
                        "image.size",
                        "painter.menu.image.size",
                        "Ctrl+Alt+I",
                        "painter.dialog.imageSize",
                        json!({}),
                        has_doc,
                    ),
                    act(
                        "image.canvas_size",
                        "painter.menu.image.canvas_size",
                        "Ctrl+Alt+C",
                        "painter.dialog.canvasSize",
                        json!({}),
                        has_doc,
                    ),
                ],
            },
            TopMenuSpec {
                id: "layer".to_string(),
                label: tr("painter.menu.layer"),
                items: vec![
                    act("layer.new", "painter.menu.layer.new", "Ctrl+Shift+N", "painter.layer.add", json!({}), has_doc),
                    act(
                        "layer.vis",
                        "painter.menu.layer.visibility",
                        "",
                        "painter.layer.setVisibility",
                        json!({}),
                        has_doc,
                    ),
                    MenuNode::Separator,
                    act(
                        "layer.rasterize",
                        "painter.menu.layer.rasterize",
                        "",
                        "painter.layer.rasterize",
                        json!({}),
                        has_doc && flags.can_rasterize,
                    ),
                    act(
                        "layer.to_selection",
                        "painter.menu.layer.to_selection",
                        "",
                        "painter.path.toSelection",
                        json!({}),
                        has_doc && flags.has_vector_layer,
                    ),
                    act(
                        "layer.smooth_node",
                        "painter.path.toggle_smooth",
                        "",
                        "painter.path.toggleSmooth",
                        json!({}),
                        has_doc && flags.has_vector_layer && flags.has_path_node,
                    ),
                    act(
                        "layer.delete_node",
                        "painter.path.delete_node",
                        "",
                        "painter.path.deleteNode",
                        json!({}),
                        has_doc && flags.has_vector_layer && flags.has_path_node,
                    ),
                    MenuNode::Separator,
                    act("layer.delete", "painter.menu.layer.delete", "", "painter.layer.delete", json!({}), has_doc),
                ],
            },
            TopMenuSpec {
                id: "type".to_string(),
                label: tr("painter.menu.type"),
                items: vec![
                    act("type.tool", "painter.tool.type", "T", "painter.tool.select", json!({ "tool": "type" }), true),
                    act("type.create", "painter.menu.type.create", "", "painter.dialog.type", json!({}), has_doc),
                    act(
                        "type.load_fonts",
                        "painter.cmd.load_system_fonts",
                        "",
                        "painter.fonts.loadSystem",
                        json!({}),
                        true,
                    ),
                    MenuNode::Separator,
                    MenuNode::Submenu {
                        id: "type.align".to_string(),
                        label: tr("painter.type.align"),
                        enabled: true,
                        children: TextAlign::ALL
                            .iter()
                            .map(|&a| {
                                MenuBarModel::check(
                                    format!("type.align.{}", a.id()),
                                    a.label(),
                                    "",
                                    "painter.text.setStyle",
                                    json!({ "align": a.id() }),
                                    true,
                                    flags.type_align == a,
                                )
                            })
                            .collect(),
                    },
                    act(
                        "type.rasterize",
                        "painter.menu.layer.rasterize",
                        "",
                        "painter.layer.rasterize",
                        json!({}),
                        has_doc && flags.can_rasterize,
                    ),
                ],
            },
            TopMenuSpec {
                id: "select".to_string(),
                label: tr("painter.menu.select"),
                items: vec![
                    act("select.all", "painter.cmd.select_all", "Ctrl+A", "painter.select.all", json!({}), has_doc),
                    act(
                        "select.deselect",
                        "painter.cmd.deselect",
                        "Ctrl+D",
                        "painter.select.deselect",
                        json!({}),
                        has_doc && flags.has_selection,
                    ),
                    act(
                        "select.inverse",
                        "painter.menu.select.inverse",
                        "Ctrl+Shift+I",
                        "painter.select.invert",
                        json!({}),
                        has_doc,
                    ),
                    MenuNode::Separator,
                    MenuNode::Submenu {
                        id: "select.modify".to_string(),
                        label: tr("painter.menu.select.modify"),
                        enabled: has_doc && flags.has_selection,
                        children: vec![
                            act(
                                "select.modify.feather",
                                "painter.menu.select.modify.feather",
                                "",
                                "painter.dialog.select.feather",
                                json!({}),
                                has_doc && flags.has_selection,
                            ),
                            act(
                                "select.modify.expand",
                                "painter.menu.select.modify.expand",
                                "",
                                "painter.dialog.select.expand",
                                json!({}),
                                has_doc && flags.has_selection,
                            ),
                            act(
                                "select.modify.contract",
                                "painter.menu.select.modify.contract",
                                "",
                                "painter.dialog.select.contract",
                                json!({}),
                                has_doc && flags.has_selection,
                            ),
                            act(
                                "select.modify.smooth",
                                "painter.menu.select.modify.smooth",
                                "",
                                "painter.dialog.select.smooth",
                                json!({}),
                                has_doc && flags.has_selection,
                            ),
                            act(
                                "select.modify.border",
                                "painter.menu.select.modify.border",
                                "",
                                "painter.dialog.select.border",
                                json!({}),
                                has_doc && flags.has_selection,
                            ),
                        ],
                    },
                    MenuNode::Separator,
                    MenuBarModel::check(
                        "select.qmask",
                        tr("painter.menu.select.quick_mask"),
                        "Q",
                        "painter.select.quick_mask.toggle",
                        json!({}),
                        true,
                        flags.quick_mask,
                    ),
                    act(
                        "select.delete",
                        "painter.menu.layer.delete",
                        "Del",
                        "painter.select.delete",
                        json!({}),
                        has_doc && flags.has_selection,
                    ),
                ],
            },
            TopMenuSpec {
                id: "filter".to_string(),
                label: tr("painter.menu.filter"),
                items: vec![
                    act(
                        "filter.blur",
                        "painter.menu.filter.blur",
                        "",
                        "painter.dialog.gaussianBlur",
                        json!({}),
                        has_doc,
                    ),
                    act(
                        "filter.sharpen",
                        "painter.menu.filter.sharpen",
                        "",
                        "painter.dialog.sharpen",
                        json!({}),
                        has_doc,
                    ),
                ],
            },
            TopMenuSpec {
                id: "view".to_string(),
                label: tr("painter.menu.view"),
                items: vec![
                    act(
                        "view.zoom_in",
                        "painter.menu.view.zoom_in",
                        "Ctrl++",
                        "painter.view.zoomStep",
                        json!({ "delta": 120.0 }),
                        has_doc,
                    ),
                    act(
                        "view.zoom_out",
                        "painter.menu.view.zoom_out",
                        "Ctrl+-",
                        "painter.view.zoomStep",
                        json!({ "delta": -120.0 }),
                        has_doc,
                    ),
                    act(
                        "view.fit",
                        "painter.menu.view.fit",
                        "Ctrl+0",
                        "painter.view.zoomReset",
                        json!({ "fit": true }),
                        has_doc,
                    ),
                    act(
                        "view.actual",
                        "painter.menu.view.actual",
                        "Ctrl+1",
                        "painter.view.zoomReset",
                        json!({ "fit": false }),
                        has_doc,
                    ),
                    act(
                        "view.rotate_reset",
                        "painter.menu.view.rotate_reset",
                        "",
                        "painter.view.rotate.reset",
                        json!({}),
                        has_doc,
                    ),
                    MenuNode::Separator,
                    act(
                        "view.screen_mode",
                        "painter.menu.view.screen_mode",
                        "F",
                        "painter.view.cycleScreenMode",
                        json!({}),
                        true,
                    ),
                ],
            },
            TopMenuSpec {
                id: "window".to_string(),
                label: tr("painter.menu.window"),
                items: vec![
                    MenuBarModel::check(
                        "window.tool_cols",
                        tr("painter.menu.window.tool_columns"),
                        "",
                        "painter.tool.toggleTwoColumn",
                        json!({}),
                        true,
                        flags.tool_rail_two_columns,
                    ),
                    act(
                        "window.sidebar",
                        "painter.menu.window.layers",
                        "F7",
                        "painter.view.toggleSidebar",
                        json!({}),
                        true,
                    ),
                    MenuNode::Separator,
                    act(
                        "window.color",
                        "painter.menu.window.color",
                        "",
                        "painter.view.selectSidebarTab",
                        json!({ "group_id": "top", "tab_index": 0 }),
                        true,
                    ),
                    act(
                        "window.swatches",
                        "painter.menu.window.swatches",
                        "",
                        "painter.view.selectSidebarTab",
                        json!({ "group_id": "top", "tab_index": 1 }),
                        true,
                    ),
                    act(
                        "window.panel_layers",
                        "painter.panel.layers",
                        "",
                        "painter.view.selectSidebarTab",
                        json!({ "group_id": "bottom", "tab_index": 0 }),
                        true,
                    ),
                    act(
                        "window.properties",
                        "painter.menu.window.properties",
                        "",
                        "painter.view.toggleSidebarFlyout",
                        json!({ "id": "properties" }),
                        true,
                    ),
                    act(
                        "window.brushes",
                        "painter.menu.window.brushes",
                        "",
                        "painter.view.toggleSidebarFlyout",
                        json!({ "id": "brushes" }),
                        true,
                    ),
                    act(
                        "window.history",
                        "painter.menu.window.history",
                        "",
                        "painter.view.toggleSidebarFlyout",
                        json!({ "id": "history" }),
                        true,
                    ),
                    act(
                        "window.histogram",
                        "painter.menu.window.histogram",
                        "",
                        "painter.view.toggleSidebarFlyout",
                        json!({ "id": "histogram" }),
                        true,
                    ),
                    MenuNode::Separator,
                    MenuNode::Submenu {
                        id: "window.tools".to_string(),
                        label: tr("painter.menu.window.tools"),
                        enabled: true,
                        children: TOOL_SECTIONS
                            .iter()
                            .flat_map(|sec| sec.iter())
                            .map(|t| {
                                MenuBarModel::action(
                                    format!("window.tool.{}", t.id()),
                                    tr(t.label_key()),
                                    t.shortcut(),
                                    "painter.tool.select",
                                    json!({ "tool": t.id() }),
                                    true,
                                )
                            })
                            .collect(),
                    },
                    MenuNode::Submenu {
                        id: "window.docs".to_string(),
                        label: tr("painter.menu.window.docs"),
                        enabled: !flags.open_tabs.is_empty(),
                        children: flags
                            .open_tabs
                            .iter()
                            .map(|(id, title, active)| {
                                MenuBarModel::check(
                                    format!("window.doc.{id}"),
                                    truncate_filename_preserving_ext(title, 24),
                                    "",
                                    "painter.doc.select",
                                    json!({ "id": id }),
                                    true,
                                    *active,
                                )
                            })
                            .collect(),
                    },
                ],
            },
            TopMenuSpec {
                id: "help".to_string(),
                label: tr("painter.menu.help"),
                items: vec![act("help.about", "painter.menu.help.about", "", "painter.dialog.about", json!({}), true)],
            },
        ],
    }
}

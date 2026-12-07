//! Top studio menu bar (`File / Edit / Image / Layer / Select / Filter / View / Window / Help`)
//! dispatching directly to `painter.*` engine commands or shell file dialogs.

use photon_cz_engine::{I18nCatalog, Locale};
use photon_cz_ui_kit::{MenuBarModel, MenuNode, TopMenuSpec};
use serde_json::json;

fn placeholder(id: &str, label: &str, item_key: &str) -> MenuNode {
    MenuBarModel::action(id, label, "", "painter.menu.placeholder", json!({ "item": item_key }), true)
}

/// Live enablement flags projected from `Session` to Painter's top MenuBar.
#[derive(Clone, Copy, Debug, Default)]
pub struct MenuEnableFlags {
    pub has_doc: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub has_selection: bool,
    pub has_clipboard: bool,
}

/// Builds the full Painter Studio menu bar translated for `locale`.
pub fn build_painter_menu_bar(i18n: &I18nCatalog, locale: Locale, flags: MenuEnableFlags) -> MenuBarModel {
    let has_doc = flags.has_doc;
    let can_undo = flags.can_undo;
    let can_redo = flags.can_redo;
    let tr = |k: &str| i18n.tr(locale, k);
    let ph = |id: &str, label_key: &str| placeholder(id, &tr(label_key), id);
    let act = |id: &str, label_key: &str, shortcut: &str, cmd: &str, params: serde_json::Value, enabled: bool| {
        MenuBarModel::action(id, tr(label_key), shortcut, cmd, params, enabled)
    };

    MenuBarModel {
        menus: vec![
            TopMenuSpec {
                id: "file".to_string(),
                label: tr("painter.menu.file"),
                items: vec![
                    act(
                        "file.new",
                        "painter.menu.file.new",
                        "Ctrl+N",
                        "painter.doc.new",
                        json!({ "width": 1920, "height": 1080, "title": "Untitled Canvas" }),
                        true,
                    ),
                    act("file.open", "painter.menu.file.open", "Ctrl+O", "painter.dialog.open", json!({}), true),
                    MenuNode::Separator,
                    act("file.close", "painter.menu.file.close", "Ctrl+W", "painter.doc.close", json!({}), has_doc),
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
                        enabled: true,
                        children: vec![
                            ph("image.mode.rgb8", "painter.menu.image.mode.rgb8"),
                            ph("image.mode.rgb16", "painter.menu.image.mode.rgb16"),
                            ph("image.mode.cmyk", "painter.menu.image.mode.cmyk"),
                            ph("image.mode.gray", "painter.menu.image.mode.gray"),
                        ],
                    },
                    MenuNode::Separator,
                    ph("image.size", "painter.menu.image.size"),
                    ph("image.canvas_size", "painter.menu.image.canvas_size"),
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
                    act("layer.delete", "painter.menu.layer.delete", "Del", "painter.layer.delete", json!({}), has_doc),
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
                    ph("filter.blur", "painter.menu.filter.blur"),
                    ph("filter.sharpen", "painter.menu.filter.sharpen"),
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
                    act(
                        "window.sidebar",
                        "painter.menu.window.layers",
                        "F7",
                        "painter.view.toggleSidebar",
                        json!({}),
                        true,
                    ),
                    ph("window.brushes", "painter.menu.window.brushes"),
                    ph("window.history", "painter.menu.window.history"),
                ],
            },
            TopMenuSpec {
                id: "help".to_string(),
                label: tr("painter.menu.help"),
                items: vec![ph("help.about", "painter.menu.help.about")],
            },
        ],
    }
}

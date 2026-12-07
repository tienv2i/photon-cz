//! Lightweight snapshot projecting engine `Session` state into pure `ui-kit` studio specs.

use iced::widget::image::Handle;
use photon_cz_engine::{
    BlendMode, CoreSession, DesignTokens, IconId, LayerNode, PainterDocument, PainterDocumentSlot, PainterState,
    PainterTool, ScreenMode, TOOL_SECTIONS, UiState, UiThemeMode, built_in_presets,
};
use photon_cz_ui_kit::{
    ColorPanelSpec, LayerRowSpec, LayersPanelSpec, MenuBarModel, OptionControlSpec, OptionsBarSpec, RecentFileItem,
    RightSidebarSpec, SidebarGroupSpec, SidebarPanelTab, SplashPresetSpec, SplashSpec, SwatchEntrySpec,
    SwatchesPanelSpec, ToolItemSpec, ToolRailSpec, ToolSectionSpec, ToolSlotSpec, format_hex_rgb, rgb_to_hsv,
};
use serde_json::json;

use crate::menus::{MenuEnableFlags, build_painter_menu_bar};

/// Metadata projected for the active painting canvas without cloning layer pixels.
#[derive(Clone, Debug)]
pub struct ActiveDocSummary {
    pub id: u64,
    pub title: String,
    pub file_path: Option<String>,
    pub width: u32,
    pub height: u32,
    pub dpi: u16,
    pub layer_count: usize,
    pub active_layer_name: String,
    pub revision: u64,
    pub zoom_override: Option<f32>,
    pub pan: [f32; 2],
    pub dirty: bool,
    pub has_selection: bool,
}

/// Complete view-model rendered each frame by `PainterApp`.
#[derive(Clone, Debug)]
pub struct PainterSnapshot {
    pub theme: UiThemeMode,
    pub splash_open: bool,
    pub active_tool: PainterTool,
    pub window_title: String,
    pub active_doc: Option<ActiveDocSummary>,
    pub menu_bar: MenuBarModel,
    pub splash: SplashSpec,
    pub options_bar: OptionsBarSpec,
    pub tool_rail: ToolRailSpec,
    pub right_sidebar: RightSidebarSpec,
    pub open_menu_id: Option<String>,
    pub hovered_submenu_id: Option<String>,
    pub open_tool_flyout_id: Option<String>,
    pub status_message: Option<String>,
    /// Populated by `PainterApp` GPU cache when `active_doc` has pixels ready.
    pub overview_handle: Option<Handle>,
    pub overview_width: u32,
    pub overview_height: u32,
    pub selection_outline: Option<Handle>,
}

impl Default for PainterSnapshot {
    fn default() -> Self {
        let ui = UiState::default();
        Self {
            theme: ui.theme,
            splash_open: true,
            active_tool: PainterTool::Brush,
            window_title: "Photon Painter".to_string(),
            active_doc: None,
            menu_bar: build_painter_menu_bar(&ui.i18n, ui.locale, MenuEnableFlags::default()),
            splash: SplashSpec {
                app_title: "Photon Painter".to_string(),
                subtitle: String::new(),
                new_doc_label: "New Document".to_string(),
                open_file_label: "Open...".to_string(),
                presets_heading: "Canvas Presets".to_string(),
                recent_heading: "Recent Documents".to_string(),
                empty_recent_label: String::new(),
                font_status_label: String::new(),
                presets: Vec::new(),
                recent: Vec::new(),
            },
            options_bar: OptionsBarSpec {
                home_tooltip: "Home".to_string(),
                active_tool_icon: IconId::Brush,
                active_tool_label: "Brush".to_string(),
                controls: Vec::new(),
                show_commit_cancel: false,
                commit_label: "Commit".to_string(),
                cancel_label: "Cancel".to_string(),
            },
            tool_rail: ToolRailSpec {
                two_columns: false,
                toggle_tooltip: String::new(),
                sections: Vec::new(),
                fg_color: DesignTokens::from_mode(ui.theme).text,
                bg_color: DesignTokens::from_mode(ui.theme).surface,
                quick_mask_active: false,
                quick_mask_label: "Quick Mask".to_string(),
                screen_mode_label: "Screen Mode".to_string(),
            },
            right_sidebar: RightSidebarSpec {
                visible: true,
                workspace_label: "Essentials".to_string(),
                expanded_groups: Vec::new(),
                collapsed_icons: Vec::new(),
                active_flyout_id: None,
            },
            open_menu_id: None,
            hovered_submenu_id: None,
            open_tool_flyout_id: None,
            status_message: None,
            overview_handle: None,
            overview_width: 0,
            overview_height: 0,
            selection_outline: None,
        }
    }
}

impl PainterSnapshot {
    pub fn from_session(
        session: &CoreSession,
        open_menu_id: Option<String>,
        hovered_submenu_id: Option<String>,
        open_tool_flyout_id: Option<String>,
        status_message: Option<String>,
    ) -> Self {
        let ui = session.slot::<UiState>().cloned().unwrap_or_default();
        let docs = session.slot::<PainterDocumentSlot>().cloned().unwrap_or_default();
        let ws = session.slot::<PainterState>().cloned().unwrap_or_default();
        let tr = |k: &str| ui.i18n.tr(ui.locale, k);

        let active_doc = docs.active_doc().map(|doc| ActiveDocSummary {
            id: doc.id,
            title: doc.title.clone(),
            file_path: doc.file_path.clone(),
            width: doc.size.width,
            height: doc.size.height,
            dpi: doc.dpi,
            layer_count: doc.layers.len(),
            active_layer_name: doc.active_layer().map_or_else(|| "-".to_string(), |l| l.name.clone()),
            revision: doc.revision,
            zoom_override: doc.zoom_override,
            pan: doc.pan,
            dirty: doc.dirty,
            has_selection: doc.selection.as_ref().is_some_and(|s| !s.is_empty()),
        });

        let has_selection = active_doc.as_ref().is_some_and(|d| d.has_selection);
        let menu_bar = build_painter_menu_bar(
            &ui.i18n,
            ui.locale,
            MenuEnableFlags {
                has_doc: active_doc.is_some(),
                can_undo: session.can_undo(),
                can_redo: session.can_redo(),
                has_selection,
                has_clipboard: ws.clipboard.is_some(),
            },
        );
        let splash = build_splash_spec(&docs, &tr);
        let options_bar = build_options_bar(&ws, active_doc.as_ref(), &tr);
        let tool_rail = build_tool_rail(&ws, &tr);
        let right_sidebar = build_right_sidebar(&docs, &ws, &tr);

        let splash_open = docs.splash_open || active_doc.is_none();
        let window_title = match &active_doc {
            Some(doc) if !splash_open => {
                let dirty_mark = if doc.dirty { " *" } else { "" };
                format!("Photon Painter — {} ({}x{}){}", doc.title, doc.width, doc.height, dirty_mark)
            }
            _ => "Photon Painter".to_string(),
        };

        Self {
            theme: ui.theme,
            splash_open,
            active_tool: ws.active_tool,
            window_title,
            active_doc,
            menu_bar,
            splash,
            options_bar,
            tool_rail,
            right_sidebar,
            open_menu_id,
            hovered_submenu_id,
            open_tool_flyout_id,
            status_message,
            overview_handle: None,
            overview_width: 0,
            overview_height: 0,
            selection_outline: None,
        }
    }

    pub fn window_title(&self) -> String {
        match &self.active_doc {
            Some(doc) if !self.splash_open => {
                let dirty_mark = if doc.dirty { " *" } else { "" };
                format!("Photon Painter — {} ({}x{}){}", doc.title, doc.width, doc.height, dirty_mark)
            }
            _ => "Photon Painter".to_string(),
        }
    }
}

fn build_splash_spec(docs: &PainterDocumentSlot, tr: &dyn Fn(&str) -> String) -> SplashSpec {
    let presets = built_in_presets()
        .iter()
        .map(|p| SplashPresetSpec {
            id: p.id.to_string(),
            title: p.title.to_string(),
            dimensions_label: format!("{} × {} px · {} DPI", p.size.width, p.size.height, p.dpi),
            width: p.size.width,
            height: p.size.height,
        })
        .collect();

    let recent = docs
        .recent_files
        .iter()
        .map(|r| RecentFileItem { path: r.path.clone(), file_name: r.file_name.clone() })
        .collect();

    let font_status_label = if docs.fonts.system_loaded {
        format!("Fonts ready ({} families indexed lazily)", docs.fonts.families.len())
    } else {
        "Startup font: Noto Sans (system fonts lazy-loaded on Type tool)".to_string()
    };

    SplashSpec {
        app_title: "Photon Painter".to_string(),
        subtitle: tr("painter.splash.subtitle"),
        new_doc_label: tr("painter.splash.new_doc"),
        open_file_label: tr("painter.splash.open"),
        presets_heading: tr("painter.splash.presets"),
        recent_heading: tr("painter.splash.recent"),
        empty_recent_label: tr("painter.splash.empty_recent"),
        font_status_label,
        presets,
        recent,
    }
}

fn build_options_bar(ws: &PainterState, doc: Option<&ActiveDocSummary>, tr: &dyn Fn(&str) -> String) -> OptionsBarSpec {
    let has_doc = doc.is_some();
    let zoom_label = match doc.and_then(|d| d.zoom_override) {
        Some(z) => format!("{:.0}%", z * 100.0),
        None => "Fit".to_string(),
    };
    let mut controls = match ws.active_tool {
        PainterTool::Brush | PainterTool::Eraser | PainterTool::CloneStamp => {
            vec![
                brush_slider(
                    "brush.size",
                    tr("painter.options.size"),
                    format!("{:.0} px", ws.brush_size),
                    ws.brush_size,
                    (1.0, 200.0, 1.0),
                    "size",
                ),
                brush_slider(
                    "brush.hardness",
                    tr("painter.options.hardness"),
                    format!("{:.0}%", ws.brush_hardness),
                    ws.brush_hardness,
                    (0.0, 100.0, 1.0),
                    "hardness",
                ),
                brush_slider(
                    "brush.opacity",
                    tr("painter.options.opacity"),
                    format!("{:.0}%", ws.brush_opacity),
                    ws.brush_opacity,
                    (1.0, 100.0, 1.0),
                    "opacity",
                ),
                brush_slider(
                    "brush.flow",
                    tr("painter.options.flow"),
                    format!("{:.0}%", ws.brush_flow),
                    ws.brush_flow,
                    (1.0, 100.0, 1.0),
                    "flow",
                ),
            ]
        }
        PainterTool::FillBucket => vec![brush_slider(
            "fill.opacity",
            tr("painter.options.opacity"),
            format!("{:.0}%", ws.brush_opacity),
            ws.brush_opacity,
            (1.0, 100.0, 1.0),
            "opacity",
        )],
        PainterTool::MarqueeRect | PainterTool::Lasso | PainterTool::QuickSelect => {
            let has_sel = doc.is_some_and(|d| d.has_selection);
            vec![
                OptionControlSpec::Action {
                    id: "sel.all".to_string(),
                    label: tr("painter.cmd.select_all"),
                    command_id: "painter.select.all".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_doc,
                },
                OptionControlSpec::Action {
                    id: "sel.invert".to_string(),
                    label: tr("painter.menu.select.inverse"),
                    command_id: "painter.select.invert".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_doc,
                },
                OptionControlSpec::Action {
                    id: "sel.deselect".to_string(),
                    label: tr("painter.cmd.deselect"),
                    command_id: "painter.select.deselect".to_string(),
                    params: json!({}),
                    active: false,
                    enabled: has_sel,
                },
            ]
        }
        PainterTool::Type => vec![OptionControlSpec::Label { text: "Noto Sans · System fonts active".to_string() }],
        _ => vec![OptionControlSpec::Label { text: tr(ws.active_tool.label_key()) }],
    };
    controls.push(OptionControlSpec::Divider);
    controls.push(OptionControlSpec::Action {
        id: "zoom.out".to_string(),
        label: "-".to_string(),
        command_id: "painter.view.zoomStep".to_string(),
        params: json!({ "delta": -120.0 }),
        active: false,
        enabled: has_doc,
    });
    controls.push(OptionControlSpec::Label { text: zoom_label });
    controls.push(OptionControlSpec::Action {
        id: "zoom.in".to_string(),
        label: "+".to_string(),
        command_id: "painter.view.zoomStep".to_string(),
        params: json!({ "delta": 120.0 }),
        active: false,
        enabled: has_doc,
    });
    controls.push(OptionControlSpec::Action {
        id: "zoom.fit".to_string(),
        label: "Fit".to_string(),
        command_id: "painter.view.zoomReset".to_string(),
        params: json!({ "fit": true }),
        active: doc.is_some_and(|d| d.zoom_override.is_none()),
        enabled: has_doc,
    });
    controls.push(OptionControlSpec::Action {
        id: "zoom.100".to_string(),
        label: "100%".to_string(),
        command_id: "painter.view.zoomReset".to_string(),
        params: json!({ "fit": false }),
        active: doc.is_some_and(|d| d.zoom_override.is_some_and(|z| (z - 1.0).abs() < 0.01)),
        enabled: has_doc,
    });
    controls.push(OptionControlSpec::Divider);
    controls.push(OptionControlSpec::Action {
        id: "doc.export".to_string(),
        label: tr("painter.menu.file.export"),
        command_id: "painter.dialog.export".to_string(),
        params: json!({}),
        active: false,
        enabled: has_doc,
    });

    OptionsBarSpec {
        home_tooltip: tr("painter.splash.home"),
        active_tool_icon: ws.active_tool.icon(),
        active_tool_label: tr(ws.active_tool.label_key()),
        controls,
        show_commit_cancel: matches!(ws.active_tool, PainterTool::Crop | PainterTool::Type),
        commit_label: "Commit".to_string(),
        cancel_label: "Cancel".to_string(),
    }
}

fn build_tool_rail(ws: &PainterState, tr: &dyn Fn(&str) -> String) -> ToolRailSpec {
    let sections = TOOL_SECTIONS
        .iter()
        .map(|sec| {
            let slots = sec
                .iter()
                .map(|&t| {
                    let item = ToolItemSpec {
                        id: t.id().to_string(),
                        label: tr(t.label_key()),
                        shortcut: t.shortcut().to_string(),
                        icon: t.icon(),
                    };
                    ToolSlotSpec { active: t == ws.active_tool, active_item: item.clone(), group_items: vec![item] }
                })
                .collect();
            ToolSectionSpec { slots }
        })
        .collect();

    let screen_mode_label = match ws.screen_mode {
        ScreenMode::Standard => "Standard Screen Mode (F)",
        ScreenMode::FullScreenWithMenu => "Full Screen with Menu Bar (F)",
        ScreenMode::FullScreen => "Full Screen Mode (F)",
    };

    ToolRailSpec {
        two_columns: ws.tool_rail_two_columns,
        toggle_tooltip: tr("painter.rail.columns_tip"),
        sections,
        fg_color: ws.fg_color,
        bg_color: ws.bg_color,
        quick_mask_active: ws.quick_mask,
        quick_mask_label: "Quick Mask Mode (Q)".to_string(),
        screen_mode_label: screen_mode_label.to_string(),
    }
}

fn build_layers_panel(doc: Option<&PainterDocument>, tr: &dyn Fn(&str) -> String) -> LayersPanelSpec {
    let Some(doc) = doc else {
        return LayersPanelSpec {
            add_label: tr("painter.layers.add"),
            delete_label: tr("painter.menu.layer.delete"),
            active_blend_label: BlendMode::Normal.label().to_string(),
            active_opacity_pct: 100,
            active_layer_id: None,
            can_delete: false,
            rows: Vec::new(),
        };
    };

    let active_layer = doc.active_layer();
    let active_blend_label = active_layer.map_or("Normal", |l| l.blend.label()).to_string();
    let active_opacity_pct = active_layer.map_or(100, |l| (l.opacity * 100.0).round().clamp(0.0, 100.0) as u8);
    let mut rows = Vec::new();
    collect_layer_rows(&doc.layers, doc.active_layer_id, 0, &mut rows);

    LayersPanelSpec {
        add_label: tr("painter.layers.add"),
        delete_label: tr("painter.menu.layer.delete"),
        active_blend_label,
        active_opacity_pct,
        active_layer_id: doc.active_layer_id,
        can_delete: doc.layers.len() > 1 && doc.active_layer_id.is_some(),
        rows,
    }
}

fn collect_layer_rows(layers: &[LayerNode], active_id: Option<u64>, depth: usize, out: &mut Vec<LayerRowSpec>) {
    let prefix = if depth > 0 { "  ".repeat(depth) } else { String::new() };
    for l in layers.iter().rev() {
        out.push(LayerRowSpec {
            id: l.id,
            name: format!("{prefix}{}", l.name),
            kind_label: l.kind.kind_name().to_string(),
            blend_label: l.blend.label().to_string(),
            opacity_pct: (l.opacity * 100.0).round().clamp(0.0, 100.0) as u8,
            visible: l.visible,
            active: Some(l.id) == active_id,
        });
        if let photon_cz_engine::LayerKind::Group { children, .. } = &l.kind {
            collect_layer_rows(children, active_id, depth + 1, out);
        }
    }
}

fn brush_slider(
    id: &str,
    label: String,
    value_text: String,
    value: f32,
    range: (f32, f32, f32),
    param_key: &str,
) -> OptionControlSpec {
    OptionControlSpec::Slider {
        id: id.to_string(),
        label,
        value_text,
        value,
        min: range.0,
        max: range.1,
        step: range.2,
        command_id: "painter.brush.set".to_string(),
        param_key: param_key.to_string(),
        enabled: true,
    }
}

fn summary_tab(id: &str, label: String, icon: IconId, summary_lines: Vec<String>) -> SidebarPanelTab {
    SidebarPanelTab {
        id: id.to_string(),
        label,
        icon,
        summary_lines,
        layers_panel: None,
        color_panel: None,
        swatches_panel: None,
    }
}

fn build_right_sidebar(docs: &PainterDocumentSlot, ws: &PainterState, tr: &dyn Fn(&str) -> String) -> RightSidebarSpec {
    let [_computed_hue, sat, val] = rgb_to_hsv(ws.fg_color);
    let color_spec = ColorPanelSpec {
        fg_color: ws.fg_color,
        bg_color: ws.bg_color,
        hue_deg: ws.picker_hue_deg,
        sat,
        val,
        hex_label: format_hex_rgb(ws.fg_color),
        fg_label: tr("painter.colors.fg"),
        bg_label: tr("painter.colors.bg"),
        swap_label: tr("painter.colors.swap"),
    };
    let swatches_spec = SwatchesPanelSpec {
        active_fg: ws.fg_color,
        add_current_label: tr("painter.swatches.add"),
        swatches: ws.swatches.iter().map(|s| SwatchEntrySpec { name: s.name.clone(), color: s.color }).collect(),
    };

    let doc = docs.active_doc();
    let props_lines = match doc {
        Some(d) => vec![
            format!("Canvas: {} × {} px", d.size.width, d.size.height),
            format!("Resolution: {} DPI", d.dpi),
            format!("Layers: {}", d.layers.len()),
        ],
        None => vec!["Open or create a canvas to inspect properties.".to_string()],
    };

    let layers_tab = SidebarPanelTab {
        id: "layers".to_string(),
        label: tr("painter.panel.layers"),
        icon: IconId::Layers,
        summary_lines: Vec::new(),
        layers_panel: Some(build_layers_panel(doc, tr)),
        color_panel: None,
        swatches_panel: None,
    };

    let history_tab = summary_tab(
        "history",
        tr("painter.panel.history"),
        IconId::History,
        vec!["Undo/Redo stack tracked in Engine Session".to_string()],
    );

    let expanded_groups = vec![
        SidebarGroupSpec {
            group_id: "top".to_string(),
            active_tab: docs.right_active_group_tab[0].min(1),
            tabs: vec![
                SidebarPanelTab {
                    id: "color".to_string(),
                    label: tr("painter.panel.color"),
                    icon: IconId::ColorPalette,
                    summary_lines: Vec::new(),
                    layers_panel: None,
                    color_panel: Some(color_spec),
                    swatches_panel: None,
                },
                SidebarPanelTab {
                    id: "swatches".to_string(),
                    label: tr("painter.panel.swatches"),
                    icon: IconId::Swatches,
                    summary_lines: Vec::new(),
                    layers_panel: None,
                    color_panel: None,
                    swatches_panel: Some(swatches_spec),
                },
            ],
        },
        SidebarGroupSpec {
            group_id: "bottom".to_string(),
            active_tab: docs.right_active_group_tab[1].min(2),
            tabs: vec![
                layers_tab.clone(),
                summary_tab(
                    "channels",
                    tr("painter.panel.channels"),
                    IconId::Channels,
                    vec!["Composite RGBA · Red · Green · Blue".to_string()],
                ),
                summary_tab(
                    "paths",
                    tr("painter.panel.paths"),
                    IconId::Paths,
                    vec!["Vector Work Path (kurbo Bezier)".to_string()],
                ),
            ],
        },
    ];

    let collapsed_icons = vec![
        history_tab,
        summary_tab("properties", tr("painter.panel.properties"), IconId::Properties, props_lines),
        summary_tab(
            "brushes",
            tr("painter.panel.brushes"),
            IconId::Brushes,
            vec![
                format!("Size: {:.0} px", ws.brush_size),
                format!("Hardness: {:.0}%", ws.brush_hardness),
                format!("Opacity: {:.0}%", ws.brush_opacity),
                format!("Flow: {:.0}%", ws.brush_flow),
            ],
        ),
        layers_tab,
    ];

    RightSidebarSpec {
        visible: docs.right_sidebar_open,
        workspace_label: "Essentials".to_string(),
        expanded_groups,
        collapsed_icons,
        active_flyout_id: docs.right_flyout.clone(),
    }
}

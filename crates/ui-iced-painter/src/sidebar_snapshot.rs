//! Tool rail and right sidebar snapshot builders.

use photon_painter_engine::painter::{BlurBrushMode, RetouchState, ToneMode};
use photon_painter_engine::{
    AdjustmentData, BlendMode, CanvasControlScheme, ChannelMask, ChannelTarget, ColorMode, IconId, LassoMode,
    LayerEditTarget, LayerKind, LayerNode, MarqueeMode, PainterDocument, PainterDocumentSlot, PainterState,
    PainterTool, RgbHistogram256, Rgba8, ScreenMode, TOOL_SECTIONS, TOOL_SECTIONS_KRITA, flatten_document,
};
use photon_painter_ui_kit::{
    BrushDynamicsUiSpec, BrushPresetEntrySpec, BrushesPanelSpec, ChannelRowKind, ChannelRowSpec, ChannelsPanelSpec,
    ColorPanelSpec, HistoryEntrySpec, HistoryPanelSpec, LayerRowSpec, LayersPanelSpec, NavigatorPanelSpec,
    OptionControlSpec, PathRowSpec, PathsPanelSpec, RightSidebarSpec, SidebarGroupSpec, SidebarPanelTab,
    SwatchEntrySpec, SwatchesPanelSpec, ToolItemSpec, ToolRailSpec, ToolSectionSpec, ToolSlotSpec, format_hex_rgb,
    rgb_to_hsv,
};
use serde_json::json;

fn tool_item(id: &str, sub: Option<&str>, icon: IconId, label: String, shortcut: &str) -> ToolItemSpec {
    ToolItemSpec { id: id.to_string(), label, shortcut: shortcut.to_string(), icon, sub_mode: sub.map(str::to_string) }
}

fn build_tool_slot(
    t: PainterTool,
    ws: &PainterState,
    retouch: &RetouchState,
    scheme: CanvasControlScheme,
    tr: &dyn Fn(&str) -> String,
) -> ToolSlotSpec {
    match t {
        PainterTool::MarqueeRect => {
            let sc = if scheme.m_key_mirrors_canvas() { "" } else { "M" };
            let items = vec![
                tool_item("marquee_rect", Some("rect"), IconId::Marquee, tr("painter.tool.marquee"), sc),
                tool_item(
                    "marquee_rect",
                    Some("ellipse"),
                    IconId::MarqueeEllipse,
                    tr("painter.tool.marquee_ellipse"),
                    sc,
                ),
            ];
            let idx = usize::from(ws.marquee_mode == MarqueeMode::Ellipse);
            ToolSlotSpec { active: ws.active_tool == t, active_item: items[idx].clone(), group_items: items }
        }
        PainterTool::Lasso => {
            let items = vec![
                tool_item("lasso", Some("freehand"), IconId::Lasso, tr("painter.tool.lasso"), "L"),
                tool_item("lasso", Some("polygonal"), IconId::LassoPoly, tr("painter.tool.lasso_poly"), "L"),
                tool_item("lasso", Some("magnetic"), IconId::LassoMagnetic, tr("painter.tool.lasso_magnetic"), "L"),
            ];
            let idx = match ws.lasso_mode {
                LassoMode::Freehand => 0,
                LassoMode::Polygonal => 1,
                LassoMode::Magnetic => 2,
            };
            ToolSlotSpec { active: ws.active_tool == t, active_item: items[idx].clone(), group_items: items }
        }
        PainterTool::QuickSelect => {
            use photon_painter_engine::WandToolMode;
            let wand_key = if scheme.w_key_toggles_wrap_around() { "" } else { "W" };
            let items = vec![
                tool_item(
                    "quick_select",
                    Some("quick_select"),
                    IconId::QuickSelect,
                    tr("painter.tool.quick_select"),
                    wand_key,
                ),
                tool_item("quick_select", Some("magic_wand"), IconId::Wand, tr("painter.tool.magic_wand"), wand_key),
                tool_item(
                    "quick_select",
                    Some("object_selection"),
                    IconId::ObjectSelection,
                    tr("painter.tool.object_selection"),
                    wand_key,
                ),
                tool_item("selection_brush", None, IconId::SelectionBrush, tr("painter.tool.selection_brush"), ""),
            ];
            let idx = if ws.active_tool == PainterTool::SelectionBrush {
                3
            } else {
                match ws.wand_mode {
                    WandToolMode::QuickSelect => 0,
                    WandToolMode::MagicWand => 1,
                    WandToolMode::ObjectSelection => 2,
                }
            };
            ToolSlotSpec {
                active: matches!(ws.active_tool, PainterTool::QuickSelect | PainterTool::SelectionBrush),
                active_item: items[idx].clone(),
                group_items: items,
            }
        }
        PainterTool::Blur => {
            let items = vec![
                tool_item("blur", Some("blur"), IconId::Blur, tr("painter.retouch.blur.blur"), ""),
                tool_item("blur", Some("sharpen"), IconId::Sharpen, tr("painter.retouch.blur.sharpen"), ""),
                tool_item("blur", Some("smudge"), IconId::Smudge, tr("painter.retouch.blur.smudge"), ""),
            ];
            let idx = match retouch.blur_mode {
                BlurBrushMode::Blur => 0,
                BlurBrushMode::Sharpen => 1,
                BlurBrushMode::Smudge => 2,
            };
            ToolSlotSpec { active: ws.active_tool == t, active_item: items[idx].clone(), group_items: items }
        }
        PainterTool::Dodge => {
            let items = vec![
                tool_item("dodge", Some("dodge"), IconId::Dodge, tr("painter.retouch.tone.dodge"), "O"),
                tool_item("dodge", Some("burn"), IconId::Burn, tr("painter.retouch.tone.burn"), "O"),
                tool_item("dodge", Some("sponge"), IconId::Sponge, tr("painter.retouch.tone.sponge"), "O"),
            ];
            let idx = match retouch.dodge_mode {
                ToneMode::Dodge => 0,
                ToneMode::Burn => 1,
                ToneMode::Sponge => 2,
            };
            ToolSlotSpec { active: ws.active_tool == t, active_item: items[idx].clone(), group_items: items }
        }
        PainterTool::Move => {
            let item = tool_item(
                "move",
                None,
                IconId::Move,
                tr("painter.tool.move"),
                if scheme.v_draws_brush_line() { "" } else { "V" },
            );
            ToolSlotSpec { active: ws.active_tool == t, active_item: item.clone(), group_items: vec![item] }
        }
        PainterTool::Pen => {
            let items = vec![
                tool_item("pen", None, IconId::Pen, tr("painter.tool.pen"), "P"),
                tool_item("curvature_pen", None, IconId::CurvaturePen, tr("painter.tool.curvature_pen"), "Shift+P"),
                tool_item("width", None, IconId::StrokeWidth, tr("painter.tool.width"), "Shift+P"),
                tool_item("add_anchor", None, IconId::AddAnchor, tr("painter.tool.add_anchor"), "Shift+P"),
                tool_item("delete_anchor", None, IconId::DeleteAnchor, tr("painter.tool.delete_anchor"), "Shift+P"),
                tool_item("convert_point", None, IconId::ConvertPoint, tr("painter.tool.convert_point"), "Shift+P"),
            ];
            let shown = if matches!(
                ws.active_tool,
                PainterTool::Pen
                    | PainterTool::CurvaturePen
                    | PainterTool::Width
                    | PainterTool::AddAnchor
                    | PainterTool::DeleteAnchor
                    | PainterTool::ConvertPoint
            ) {
                ws.active_tool
            } else {
                ws.last_pen_slot_tool
            };
            let idx = match shown {
                PainterTool::CurvaturePen => 1,
                PainterTool::Width => 2,
                PainterTool::AddAnchor => 3,
                PainterTool::DeleteAnchor => 4,
                PainterTool::ConvertPoint => 5,
                _ => 0,
            };
            ToolSlotSpec {
                active: matches!(
                    ws.active_tool,
                    PainterTool::Pen
                        | PainterTool::CurvaturePen
                        | PainterTool::Width
                        | PainterTool::AddAnchor
                        | PainterTool::DeleteAnchor
                        | PainterTool::ConvertPoint
                ),
                active_item: items[idx].clone(),
                group_items: items,
            }
        }
        PainterTool::PathSelect => {
            let items = vec![
                tool_item("path_select", None, IconId::PathSelect, tr("painter.tool.path_select"), "A"),
                tool_item("direct_select", None, IconId::DirectSelect, tr("painter.tool.direct_select"), "Shift+A"),
                tool_item("blend", None, IconId::BlendTool, tr("painter.tool.blend"), "Shift+A"),
            ];
            let shown =
                if matches!(ws.active_tool, PainterTool::PathSelect | PainterTool::DirectSelect | PainterTool::Blend) {
                    ws.active_tool
                } else {
                    ws.last_path_slot_tool
                };
            let idx = match shown {
                PainterTool::DirectSelect => 1,
                PainterTool::Blend => 2,
                _ => 0,
            };
            ToolSlotSpec {
                active: matches!(
                    ws.active_tool,
                    PainterTool::PathSelect | PainterTool::DirectSelect | PainterTool::Blend
                ),
                active_item: items[idx].clone(),
                group_items: items,
            }
        }
        PainterTool::Brush => {
            let items = vec![
                tool_item("brush", None, IconId::Brush, tr("painter.tool.brush"), "B"),
                tool_item("vector_brush", None, IconId::VectorBrush, tr("painter.tool.vector_brush"), "Shift+B"),
            ];
            let shown = if matches!(ws.active_tool, PainterTool::Brush | PainterTool::VectorBrush) {
                ws.active_tool
            } else {
                ws.last_brush_slot_tool
            };
            let idx = usize::from(shown == PainterTool::VectorBrush);
            ToolSlotSpec {
                active: matches!(ws.active_tool, PainterTool::Brush | PainterTool::VectorBrush),
                active_item: items[idx].clone(),
                group_items: items,
            }
        }
        PainterTool::FillBucket => {
            let items = vec![
                tool_item("fill_bucket", None, IconId::Fill, tr("painter.tool.fill"), "G"),
                tool_item("outline_fill", None, IconId::OutlineFill, tr("painter.tool.outline_fill"), ""),
            ];
            let idx = usize::from(ws.active_tool == PainterTool::OutlineFill);
            ToolSlotSpec {
                active: matches!(ws.active_tool, PainterTool::FillBucket | PainterTool::OutlineFill),
                active_item: items[idx].clone(),
                group_items: items,
            }
        }
        PainterTool::Shape => {
            use photon_painter_engine::painter::ShapeKind;
            let shape_icon = |kind: ShapeKind| match kind {
                ShapeKind::Ellipse => IconId::MarqueeEllipse,
                ShapeKind::Line => IconId::Paths,
                _ => IconId::Shape,
            };
            let items: Vec<ToolItemSpec> = ShapeKind::ALL
                .iter()
                .enumerate()
                .map(|(i, &kind)| {
                    let shortcut = if i == 0 { "U" } else { "Shift+U" };
                    tool_item(
                        "shape",
                        Some(kind.id()),
                        shape_icon(kind),
                        tr(&format!("painter.shape.kind.{}", kind.id())),
                        shortcut,
                    )
                })
                .collect();
            let idx = ShapeKind::ALL.iter().position(|&k| k == ws.shape_kind).unwrap_or(0);
            ToolSlotSpec {
                active: ws.active_tool == PainterTool::Shape,
                active_item: items[idx].clone(),
                group_items: items,
            }
        }
        _ => {
            let item = tool_item(t.id(), None, t.icon(), tr(t.label_key()), t.shortcut());
            ToolSlotSpec { active: t == ws.active_tool, active_item: item.clone(), group_items: vec![item] }
        }
    }
}

fn build_transform_slot(tr: &dyn Fn(&str) -> String) -> ToolSlotSpec {
    let items = vec![
        ToolItemSpec::command_action(
            "move.free_transform",
            tr("painter.menu.edit.free_transform"),
            "Ctrl+T",
            IconId::FreeTransform,
            "painter.transform.begin",
            json!({ "mode": "free_transform" }),
        ),
        ToolItemSpec::command_action(
            "move.transform.skew",
            tr("painter.transform.mode.skew"),
            "",
            IconId::TransformSkew,
            "painter.transform.begin",
            json!({ "mode": "skew" }),
        ),
        ToolItemSpec::command_action(
            "move.transform.distort",
            tr("painter.transform.mode.distort"),
            "",
            IconId::TransformDistort,
            "painter.transform.begin",
            json!({ "mode": "distort" }),
        ),
        ToolItemSpec::command_action(
            "move.transform.perspective",
            tr("painter.transform.mode.perspective"),
            "",
            IconId::TransformPerspective,
            "painter.transform.begin",
            json!({ "mode": "perspective" }),
        ),
        ToolItemSpec::command_action(
            "move.transform.warp",
            tr("painter.transform.mode.warp"),
            "",
            IconId::TransformWarp,
            "painter.transform.begin",
            json!({ "mode": "warp" }),
        ),
    ];
    ToolSlotSpec { active: false, active_item: items[0].clone(), group_items: items }
}

pub(crate) fn build_tool_rail(
    ws: &PainterState,
    retouch: &RetouchState,
    scheme: CanvasControlScheme,
    tr: &dyn Fn(&str) -> String,
) -> ToolRailSpec {
    let layout = if scheme == CanvasControlScheme::Krita { TOOL_SECTIONS_KRITA } else { TOOL_SECTIONS };
    let sections = layout
        .iter()
        .map(|sec| {
            let mut slots = Vec::with_capacity(sec.len() + 1);
            for &t in *sec {
                slots.push(build_tool_slot(t, ws, retouch, scheme, tr));
                if t == PainterTool::Move {
                    slots.push(build_transform_slot(tr));
                }
            }
            ToolSectionSpec { slots }
        })
        .collect();

    let screen_mode_label = match ws.screen_mode {
        ScreenMode::Standard => tr("painter.rail.screen.standard"),
        ScreenMode::FullScreenWithMenu => tr("painter.rail.screen.menu_fs"),
        ScreenMode::FullScreen => tr("painter.rail.screen.fullscreen"),
    };

    ToolRailSpec {
        two_columns: ws.tool_rail_two_columns,
        toggle_tooltip: tr("painter.rail.columns_tip"),
        sections,
        fg_color: ws.fg_color,
        bg_color: ws.bg_color,
        swatches_tooltip: tr("painter.rail.swatches_tip"),
        swap_colors_tooltip: tr("painter.rail.swap_tip"),
        reset_colors_tooltip: tr("painter.rail.reset_tip"),
        quick_mask_active: ws.quick_mask,
        quick_mask_label: tr("painter.rail.quick_mask_tip"),
        screen_mode_label,
    }
}

fn format_background_tag(bg: [u8; 4], tr: &dyn Fn(&str) -> String) -> String {
    if bg[3] == 0 {
        tr("painter.layers.bg_transparent")
    } else if bg == [255, 255, 255, 255] {
        tr("painter.layers.bg_white")
    } else if bg == [0, 0, 0, 255] {
        tr("painter.layers.bg_black")
    } else {
        format!("#{:02X}{:02X}{:02X}", bg[0], bg[1], bg[2])
    }
}

fn label_options(tr: &dyn Fn(&str) -> String) -> Vec<(String, String)> {
    let mut items = vec![("all".into(), tr("painter.layers.all_colors"))];
    items.extend(
        photon_painter_engine::LayerLabelColor::ALL
            .map(|v| (v.key().into(), tr(&format!("painter.layers.color.{}", v.key())))),
    );
    items
}

pub(crate) fn build_layers_panel(
    doc: Option<&PainterDocument>,
    ws: &PainterState,
    tr: &dyn Fn(&str) -> String,
) -> LayersPanelSpec {
    let fg_rgba = [ws.fg_color.r, ws.fg_color.g, ws.fg_color.b, ws.fg_color.a];
    let Some(doc) = doc else {
        return LayersPanelSpec {
            add_label: tr("painter.layers.add"),
            delete_label: tr("painter.layers.delete_tip"),
            new_vector_tooltip: tr("painter.layers.new_vector_tip"),
            new_group_tooltip: tr("painter.layers.new_group_tip"),
            mask_link_tooltip: tr("painter.layers.mask_link_tip"),
            layer_thumb_tooltip: tr("painter.layers.layer_thumb_tip"),
            mask_thumb_tooltip: tr("painter.layers.mask_thumb_tip"),
            search_placeholder: tr("painter.layers.search_placeholder"),
            filter_tooltip: tr("painter.layers.filter_tip"),
            opacity_label: tr("painter.layers.opacity_label"),
            lock_label: tr("painter.layers.lock_label"),
            visibility_tooltip: tr("painter.layers.visibility_tip"),
            blend_prev_tooltip: tr("painter.layers.blend_prev_tip"),
            blend_next_tooltip: tr("painter.layers.blend_next_tip"),
            opacity_dec_tooltip: tr("painter.layers.opacity_dec_tip"),
            opacity_inc_tooltip: tr("painter.layers.opacity_inc_tip"),
            add_mask_tooltip: tr("painter.layers.add_mask_tip"),
            toggle_clip_tooltip: tr("painter.menu.layer.clipping_mask"),
            add_adjustment_tooltip: tr("painter.menu.layer.new_adjustment"),
            effects_tooltip: tr("painter.menu.layer.style"),
            lock_tooltip: tr("painter.layers.lock_tip"),
            lock_alpha_tooltip: tr("painter.layers.lock_alpha_tip"),
            inherit_alpha_tooltip: tr("painter.layers.inherit_alpha_tip"),
            move_up_tooltip: tr("painter.layers.move_up_tip"),
            move_down_tooltip: tr("painter.layers.move_down_tip"),
            group_tooltip: tr("painter.layers.group_tip"),
            ungroup_tooltip: tr("painter.layers.ungroup_tip"),
            blend_options: BlendMode::all().iter().map(|b| tr(b.i18n_key())).collect(),
            active_is_group: false,
            active_has_mask: false,
            active_clipped: false,
            active_locked: false,
            active_lock_alpha: false,
            active_inherit_alpha: false,
            active_can_ungroup: false,
            active_blend_label: tr(BlendMode::Normal.i18n_key()),
            active_opacity_pct: 100,
            active_layer_id: None,
            can_delete: false,
            filter_query: String::new(),
            label_options: label_options(tr),
            filter_label: ws.layer_label_filter.map_or("all", |v| v.key()).into(),
            show_filter: false,
            renaming_layer_id: None,
            rename_draft: String::new(),
            background_rgba: [0, 0, 0, 0],
            background_label: tr("painter.layers.background_row"),
            background_tag: tr("painter.layers.bg_transparent"),
            background_tooltip: tr("painter.layers.background_tip"),
            bg_popup_open: false,
            bg_transparent_label: tr("painter.layers.bg_transparent"),
            bg_white_label: tr("painter.layers.bg_white"),
            bg_black_label: tr("painter.layers.bg_black"),
            bg_use_fg_label: tr("painter.layers.bg_use_fg"),
            bg_clone_label: tr("painter.layers.bg_clone"),
            fg_rgba,
            add_kind_tooltip: tr("painter.layers.add_kind_tip"),
            rows: Vec::new(),
        };
    };

    let active_layer = doc.active_layer();
    let active_is_group = active_layer.is_some_and(|l| matches!(l.kind, LayerKind::Group { .. }));
    let mut blend_options: Vec<String> = Vec::with_capacity(BlendMode::all().len() + 1);
    if active_is_group {
        blend_options.push(tr(BlendMode::PassThrough.i18n_key()));
    }
    blend_options.extend(BlendMode::all().iter().map(|b| tr(b.i18n_key())));
    let active_blend_label = tr(active_layer.map_or(BlendMode::Normal, |l| l.blend).i18n_key());
    let active_opacity_pct = active_layer.map_or(100, |l| (l.opacity * 100.0).round().clamp(0.0, 100.0) as u8);
    let editing_mask = doc.edit_target == LayerEditTarget::Mask;
    let active_can_ungroup = active_is_group
        || doc.active_layer_id.is_some_and(|id| photon_painter_engine::painter::is_layer_in_group(doc, id));
    let mut rows = Vec::new();
    collect_layer_rows(doc, &doc.layers, ws.layer_label_filter.is_some(), editing_mask, 0, tr, &mut rows);
    if let Some(label) = ws.layer_label_filter {
        rows.retain(|row| row.label_color == label.rgba());
    }

    LayersPanelSpec {
        add_label: tr("painter.layers.add"),
        delete_label: tr("painter.layers.delete_tip"),
        new_vector_tooltip: tr("painter.layers.new_vector_tip"),
        new_group_tooltip: tr("painter.layers.new_group_tip"),
        mask_link_tooltip: tr("painter.layers.mask_link_tip"),
        layer_thumb_tooltip: tr("painter.layers.layer_thumb_tip"),
        mask_thumb_tooltip: tr("painter.layers.mask_thumb_tip"),
        search_placeholder: tr("painter.layers.search_placeholder"),
        filter_tooltip: tr("painter.layers.filter_tip"),
        opacity_label: tr("painter.layers.opacity_label"),
        lock_label: tr("painter.layers.lock_label"),
        visibility_tooltip: tr("painter.layers.visibility_tip"),
        blend_prev_tooltip: tr("painter.layers.blend_prev_tip"),
        blend_next_tooltip: tr("painter.layers.blend_next_tip"),
        opacity_dec_tooltip: tr("painter.layers.opacity_dec_tip"),
        opacity_inc_tooltip: tr("painter.layers.opacity_inc_tip"),
        add_mask_tooltip: tr("painter.layers.add_mask_tip"),
        toggle_clip_tooltip: tr("painter.menu.layer.clipping_mask"),
        add_adjustment_tooltip: tr("painter.menu.layer.new_adjustment"),
        effects_tooltip: tr("painter.menu.layer.style"),
        lock_tooltip: tr("painter.layers.lock_tip"),
        lock_alpha_tooltip: tr("painter.layers.lock_alpha_tip"),
        inherit_alpha_tooltip: tr("painter.layers.inherit_alpha_tip"),
        move_up_tooltip: tr("painter.layers.move_up_tip"),
        move_down_tooltip: tr("painter.layers.move_down_tip"),
        group_tooltip: tr("painter.layers.group_tip"),
        ungroup_tooltip: tr("painter.layers.ungroup_tip"),
        blend_options,
        active_is_group,
        active_has_mask: active_layer.is_some_and(|l| l.mask.is_some()),
        active_clipped: active_layer.is_some_and(|l| l.clip_to_below),
        active_locked: active_layer.is_some_and(|l| l.locked),
        active_lock_alpha: active_layer.is_some_and(|l| l.lock_alpha),
        active_inherit_alpha: active_layer.is_some_and(|l| l.inherit_alpha),
        active_can_ungroup,
        active_blend_label,
        active_opacity_pct,
        active_layer_id: doc.active_layer_id,
        can_delete: doc.layers.len() > 1 && doc.active_layer_id.is_some() && !active_layer.is_some_and(|l| l.locked),
        filter_query: String::new(),
        label_options: label_options(tr),
        filter_label: ws.layer_label_filter.map_or("all", |v| v.key()).into(),
        show_filter: false,
        renaming_layer_id: None,
        rename_draft: String::new(),
        background_rgba: doc.background_rgba,
        background_label: tr("painter.layers.background_row"),
        background_tag: format_background_tag(doc.background_rgba, tr),
        background_tooltip: tr("painter.layers.background_tip"),
        bg_popup_open: false,
        bg_transparent_label: tr("painter.layers.bg_transparent"),
        bg_white_label: tr("painter.layers.bg_white"),
        bg_black_label: tr("painter.layers.bg_black"),
        bg_use_fg_label: tr("painter.layers.bg_use_fg"),
        bg_clone_label: tr("painter.layers.bg_clone"),
        fg_rgba,
        add_kind_tooltip: tr("painter.layers.add_kind_tip"),
        rows,
    }
}

fn has_selected_descendant(node: &LayerNode, selected: &[u64]) -> bool {
    match &node.kind {
        LayerKind::Group { children, .. } => {
            children.iter().any(|c| selected.contains(&c.id) || has_selected_descendant(c, selected))
        }
        _ => false,
    }
}

pub(crate) fn collect_layer_rows(
    doc: &PainterDocument,
    layers: &[LayerNode],
    include_collapsed: bool,
    editing_mask: bool,
    depth: usize,
    tr: &dyn Fn(&str) -> String,
    out: &mut Vec<LayerRowSpec>,
) {
    for (rev_idx, l) in layers.iter().rev().enumerate() {
        let orig_idx = layers.len() - 1 - rev_idx;
        let above = layers.get(orig_idx + 1);
        let is_clipping_base = !l.clip_to_below && above.is_some_and(|a| a.clip_to_below);
        let is_active = Some(l.id) == doc.active_layer_id;
        let is_group = matches!(l.kind, LayerKind::Group { .. } | LayerKind::Blend(_));
        let is_vector_layer = l.kind.is_vector_layer();
        let child_count = match &l.kind {
            LayerKind::Group { children, .. } => children.len().min(u16::MAX as usize) as u16,
            LayerKind::Blend(b) => b.keys.len().min(u16::MAX as usize) as u16,
            _ => 0,
        };
        let kind_icon = match &l.kind {
            LayerKind::Raster(_) => IconId::Layers,
            LayerKind::Vector(_) => IconId::Shape,
            LayerKind::Blend(_) => IconId::Shape,
            LayerKind::Text(_) => IconId::Text,
            LayerKind::Group { vector_layer: true, .. } => IconId::Paths,
            LayerKind::Group { vector_layer: false, .. } => {
                if l.expanded {
                    IconId::FolderOpen
                } else {
                    IconId::Folder
                }
            }
            LayerKind::SolidFill { .. } => IconId::Fill,
            LayerKind::GradientFill(_) => IconId::Gradient,
            LayerKind::Adjustment(_) => IconId::Adjustments,
            LayerKind::Clone { .. } => IconId::CloneStamp,
            LayerKind::File(_) => IconId::FolderOpen,
        };
        let fill_swatch = match &l.kind {
            LayerKind::SolidFill { color } => Some(*color),
            _ => None,
        };
        out.push(LayerRowSpec {
            id: l.id,
            name: l.name.clone(),
            kind_label: l.kind.kind_name().to_string(),
            blend_label: tr(l.blend.i18n_key()),
            opacity_pct: (l.opacity * 100.0).round().clamp(0.0, 100.0) as u8,
            visible: l.visible,
            active: {
                let sel = doc.move_layer_ids();
                sel.contains(&l.id) || (!l.expanded && has_selected_descendant(l, sel))
            },
            locked: l.locked,
            lock_alpha: l.lock_alpha,
            is_group,
            is_vector_layer,
            child_count,
            expanded: l.expanded,
            depth: depth.min(255) as u8,
            has_mask: l.mask.is_some(),
            mask_enabled: l.mask.as_ref().is_some_and(|m| m.enabled),
            mask_linked: l.mask.as_ref().is_none_or(|m| m.linked),
            editing_mask: is_active && editing_mask && l.mask.is_some(),
            clip_to_below: l.clip_to_below,
            inherit_alpha: l.inherit_alpha,
            is_clipping_base,
            has_effects: l.effects.has_any_enabled()
                || l.filter_mask.as_ref().is_some_and(|f| f.enabled && f.opacity > 0.0)
                || l.transform_mask.as_ref().is_some_and(|t| t.enabled && !t.is_identity()),
            label_color: l.label_color.rgba(),
            fill_swatch,
            kind_icon,
            can_rasterize: matches!(
                l.kind,
                LayerKind::Vector(_)
                    | LayerKind::Blend(_)
                    | LayerKind::Text(_)
                    | LayerKind::Group { vector_layer: true, .. }
            ),
            can_merge_down: photon_painter_engine::painter::can_merge_down(doc, l.id),
        });
        match &l.kind {
            LayerKind::Group { children, .. } if l.expanded || include_collapsed => {
                collect_layer_rows(doc, children, include_collapsed, editing_mask, depth + 1, tr, out);
            }
            LayerKind::Blend(blend) if l.expanded || include_collapsed => {
                collect_layer_rows(doc, &blend.keys, include_collapsed, editing_mask, depth + 1, tr, out);
            }
            _ => {}
        }
    }
}

pub(crate) fn summary_tab(id: &str, label: String, icon: IconId, summary_lines: Vec<String>) -> SidebarPanelTab {
    SidebarPanelTab {
        id: id.to_string(),
        label,
        icon,
        summary_lines,
        histogram_bars: Vec::new(),
        layers_panel: None,
        color_panel: None,
        swatches_panel: None,
        brushes_panel: None,
        brush_settings_panel: None,
        history_panel: None,
        channels_panel: None,
        paths_panel: None,
        navigator_panel: None,
        controls: Vec::new(),
    }
}

fn prop_slider(
    id: &str,
    label: String,
    value_text: String,
    value: f32,
    range: (f32, f32, f32),
    command_id: &str,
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
        command_id: command_id.to_string(),
        param_key: param_key.to_string(),
        enabled: true,
    }
}

pub(crate) fn build_properties_controls(
    doc: Option<&PainterDocument>,
    tr: &dyn Fn(&str) -> String,
) -> Vec<OptionControlSpec> {
    let Some(d) = doc else {
        return Vec::new();
    };
    let Some(layer) = d.active_layer() else {
        return Vec::new();
    };
    let mut controls = Vec::new();

    // 1. Live non-destructive Adjustment Layer parameters
    if let LayerKind::Adjustment(ref adj) = layer.kind {
        controls.push(OptionControlSpec::Divider);
        match adj {
            AdjustmentData::BrightnessContrast { brightness, contrast } => {
                controls.push(prop_slider(
                    "prop.adj.b",
                    tr("painter.filter.brightness"),
                    format!("{brightness:.0}"),
                    *brightness,
                    (-100.0, 100.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "brightness",
                ));
                controls.push(prop_slider(
                    "prop.adj.c",
                    tr("painter.filter.contrast"),
                    format!("{contrast:.0}"),
                    *contrast,
                    (-100.0, 100.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "contrast",
                ));
            }
            AdjustmentData::Levels { black_in, gamma, white_in, black_out, white_out, .. } => {
                controls.push(prop_slider(
                    "prop.adj.blk",
                    tr("painter.filter.black_in"),
                    format!("{black_in:.0}"),
                    *black_in,
                    (0.0, 253.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "black_in",
                ));
                controls.push(prop_slider(
                    "prop.adj.gam",
                    tr("painter.filter.gamma"),
                    format!("{gamma:.2}"),
                    *gamma,
                    (0.1, 9.99, 0.05),
                    "painter.layer.updateAdjustment",
                    "gamma",
                ));
                controls.push(prop_slider(
                    "prop.adj.wht",
                    tr("painter.filter.white_in"),
                    format!("{white_in:.0}"),
                    *white_in,
                    (2.0, 255.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "white_in",
                ));
                controls.push(prop_slider(
                    "prop.adj.out_blk",
                    tr("painter.adjust.black_out"),
                    format!("{black_out:.0}"),
                    *black_out,
                    (0.0, 255.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "black_out",
                ));
                controls.push(prop_slider(
                    "prop.adj.out_wht",
                    tr("painter.adjust.white_out"),
                    format!("{white_out:.0}"),
                    *white_out,
                    (0.0, 255.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "white_out",
                ));
            }
            AdjustmentData::HueSaturation { hue, saturation, lightness } => {
                controls.push(prop_slider(
                    "prop.adj.hue",
                    tr("painter.filter.hue"),
                    format!("{hue:.0}°"),
                    *hue,
                    (-180.0, 180.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "hue",
                ));
                controls.push(prop_slider(
                    "prop.adj.sat",
                    tr("painter.filter.saturation"),
                    format!("{saturation:.0}%"),
                    *saturation,
                    (-100.0, 100.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "saturation",
                ));
                controls.push(prop_slider(
                    "prop.adj.lgt",
                    tr("painter.filter.lightness"),
                    format!("{lightness:.0}%"),
                    *lightness,
                    (-100.0, 100.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "lightness",
                ));
            }
            AdjustmentData::Curves { points, .. } => {
                let s = points.first().map_or(0.0, |p| p[1]);
                let m = points.get(1).map_or(0.5, |p| p[1]);
                let h = points.last().map_or(1.0, |p| p[1]);
                controls.push(prop_slider(
                    "prop.adj.c0",
                    tr("painter.props.shadows"),
                    format!("{:.0}%", s * 100.0),
                    s,
                    (0.0, 1.0, 0.02),
                    "painter.layer.updateAdjustment",
                    "shadows",
                ));
                controls.push(prop_slider(
                    "prop.adj.c1",
                    tr("painter.props.midtones"),
                    format!("{:.0}%", m * 100.0),
                    m,
                    (0.0, 1.0, 0.02),
                    "painter.layer.updateAdjustment",
                    "midtones",
                ));
                controls.push(prop_slider(
                    "prop.adj.c2",
                    tr("painter.props.highlights"),
                    format!("{:.0}%", h * 100.0),
                    h,
                    (0.0, 1.0, 0.02),
                    "painter.layer.updateAdjustment",
                    "highlights",
                ));
            }
            AdjustmentData::Vibrance { vibrance, saturation, temperature, tint } => {
                controls.push(prop_slider(
                    "prop.adj.vib",
                    tr("painter.adjust.vibrance"),
                    format!("{vibrance:+.0}"),
                    *vibrance,
                    (-100.0, 100.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "vibrance",
                ));
                controls.push(prop_slider(
                    "prop.adj.sat",
                    tr("painter.adjust.saturation"),
                    format!("{saturation:+.0}"),
                    *saturation,
                    (-100.0, 100.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "saturation",
                ));
                controls.push(prop_slider(
                    "prop.adj.temp",
                    tr("painter.adjust.temperature"),
                    format!("{temperature:+.0}"),
                    *temperature,
                    (-100.0, 100.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "temperature",
                ));
                controls.push(prop_slider(
                    "prop.adj.tint",
                    tr("painter.adjust.tint"),
                    format!("{tint:+.0}"),
                    *tint,
                    (-100.0, 100.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "tint",
                ));
            }
            AdjustmentData::Exposure { exposure, offset, gamma } => {
                controls.push(prop_slider(
                    "prop.adj.exp",
                    tr("painter.adjust.exposure"),
                    format!("{exposure:+.2}"),
                    *exposure,
                    (-20.0, 20.0, 0.05),
                    "painter.layer.updateAdjustment",
                    "exposure",
                ));
                controls.push(prop_slider(
                    "prop.adj.off",
                    tr("painter.adjust.offset"),
                    format!("{offset:+.2}"),
                    *offset,
                    (-0.5, 0.5, 0.01),
                    "painter.layer.updateAdjustment",
                    "offset",
                ));
                controls.push(prop_slider(
                    "prop.adj.gam",
                    tr("painter.adjust.gamma"),
                    format!("{gamma:.2}"),
                    *gamma,
                    (0.01, 9.99, 0.02),
                    "painter.layer.updateAdjustment",
                    "gamma",
                ));
            }
            AdjustmentData::ColorBalance { shadows, midtones, highlights, preserve_luminosity } => {
                for (id, key, val, param) in [
                    ("prop.adj.cb_sh_r", "painter.adjust.cb_sh_r", shadows[0], "shadows_r"),
                    ("prop.adj.cb_sh_g", "painter.adjust.cb_sh_g", shadows[1], "shadows_g"),
                    ("prop.adj.cb_sh_b", "painter.adjust.cb_sh_b", shadows[2], "shadows_b"),
                    ("prop.adj.cb_r", "painter.adjust.cb_mid_r", midtones[0], "midtones_r"),
                    ("prop.adj.cb_g", "painter.adjust.cb_mid_g", midtones[1], "midtones_g"),
                    ("prop.adj.cb_b", "painter.adjust.cb_mid_b", midtones[2], "midtones_b"),
                    ("prop.adj.cb_hi_r", "painter.adjust.cb_hi_r", highlights[0], "highlights_r"),
                    ("prop.adj.cb_hi_g", "painter.adjust.cb_hi_g", highlights[1], "highlights_g"),
                    ("prop.adj.cb_hi_b", "painter.adjust.cb_hi_b", highlights[2], "highlights_b"),
                ] {
                    controls.push(prop_slider(
                        id,
                        tr(key),
                        format!("{val:+.0}"),
                        val,
                        (-100.0, 100.0, 1.0),
                        "painter.layer.updateAdjustment",
                        param,
                    ));
                }
                controls.push(OptionControlSpec::Toggle {
                    id: "prop.adj.cb_luma".to_string(),
                    label: tr("painter.adjust.preserve_luma"),
                    command_id: "painter.layer.updateAdjustment".to_string(),
                    params: json!({ "preserve_luminosity": !preserve_luminosity }),
                    checked: *preserve_luminosity,
                    enabled: true,
                });
            }
            AdjustmentData::Posterize { levels } => {
                controls.push(prop_slider(
                    "prop.adj.post",
                    tr("painter.adjust.posterize_levels"),
                    format!("{levels}"),
                    *levels as f32,
                    (2.0, 255.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "levels",
                ));
            }
            AdjustmentData::Threshold { level } => {
                controls.push(prop_slider(
                    "prop.adj.thrs",
                    tr("painter.adjust.threshold_level"),
                    format!("{level}"),
                    f32::from(*level),
                    (1.0, 255.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "level",
                ));
            }
            AdjustmentData::BlackAndWhite { reds, yellows, greens, cyans, blues, magentas, tint_enabled, .. } => {
                for (id, key, val, param) in [
                    ("prop.adj.bw_r", "painter.adj.bw.reds", *reds, "reds"),
                    ("prop.adj.bw_y", "painter.adj.bw.yellows", *yellows, "yellows"),
                    ("prop.adj.bw_g", "painter.adj.bw.greens", *greens, "greens"),
                    ("prop.adj.bw_c", "painter.adj.bw.cyans", *cyans, "cyans"),
                    ("prop.adj.bw_b", "painter.adj.bw.blues", *blues, "blues"),
                    ("prop.adj.bw_m", "painter.adj.bw.magentas", *magentas, "magentas"),
                ] {
                    controls.push(prop_slider(
                        id,
                        tr(key),
                        format!("{val:.0}%"),
                        val,
                        (-200.0, 300.0, 1.0),
                        "painter.layer.updateAdjustment",
                        param,
                    ));
                }
                controls.push(OptionControlSpec::Toggle {
                    id: "prop.adj.bw_tint".to_string(),
                    label: tr("painter.adj.bw.tint"),
                    command_id: "painter.layer.updateAdjustment".to_string(),
                    params: json!({ "tint_enabled": !tint_enabled }),
                    checked: *tint_enabled,
                    enabled: true,
                });
            }
            AdjustmentData::PhotoFilter { color, density, preserve_luminosity } => {
                let selected_preset = match *color {
                    [0, 109, 255] => "cooling_80",
                    [172, 122, 51] => "sepia",
                    [0, 194, 177] => "underwater",
                    [234, 26, 26] => "red",
                    [0, 141, 0] => "emerald",
                    _ => "warming_85",
                };
                controls.push(OptionControlSpec::Dropdown {
                    id: "prop.adj.pf_preset".to_string(),
                    options: vec![
                        ("warming_85".to_string(), tr("painter.adj.photo.warming_85")),
                        ("cooling_80".to_string(), tr("painter.adj.photo.cooling_80")),
                        ("sepia".to_string(), tr("painter.adj.photo.sepia")),
                        ("underwater".to_string(), tr("painter.adj.photo.underwater")),
                        ("red".to_string(), tr("painter.adj.photo.red")),
                        ("emerald".to_string(), tr("painter.adj.photo.emerald")),
                    ],
                    selected: selected_preset.to_string(),
                    command_id: "painter.layer.updateAdjustment".to_string(),
                    param_key: "preset".to_string(),
                    width: 150.0,
                    tooltip: tr("painter.adj.photo.preset"),
                    enabled: true,
                });
                controls.push(prop_slider(
                    "prop.adj.pf_dens",
                    tr("painter.adj.photo.density"),
                    format!("{density:.0}%"),
                    *density,
                    (0.0, 100.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "density",
                ));
                controls.push(OptionControlSpec::Toggle {
                    id: "prop.adj.pf_luma".to_string(),
                    label: tr("painter.adj.preserve_luma"),
                    command_id: "painter.layer.updateAdjustment".to_string(),
                    params: json!({ "preserve_luminosity": !preserve_luminosity }),
                    checked: *preserve_luminosity,
                    enabled: true,
                });
            }
            AdjustmentData::GradientMap { shadow_color, highlight_color, reverse } => {
                let selected_preset = match (*shadow_color, *highlight_color) {
                    ([44, 26, 12], [242, 224, 186]) => "sepia",
                    ([38, 12, 74], [255, 190, 92]) => "sunset",
                    ([8, 32, 64], [140, 238, 255]) => "ocean",
                    ([32, 10, 56], [255, 130, 210]) => "violet",
                    _ => "bw",
                };
                controls.push(OptionControlSpec::Dropdown {
                    id: "prop.adj.gmap_preset".to_string(),
                    options: vec![
                        ("bw".to_string(), tr("painter.adj.gmap.bw")),
                        ("sepia".to_string(), tr("painter.adj.gmap.sepia")),
                        ("sunset".to_string(), tr("painter.adj.gmap.sunset")),
                        ("ocean".to_string(), tr("painter.adj.gmap.ocean")),
                        ("violet".to_string(), tr("painter.adj.gmap.violet")),
                    ],
                    selected: selected_preset.to_string(),
                    command_id: "painter.layer.updateAdjustment".to_string(),
                    param_key: "preset".to_string(),
                    width: 150.0,
                    tooltip: tr("painter.adj.gmap.preset"),
                    enabled: true,
                });
                controls.push(OptionControlSpec::Toggle {
                    id: "prop.adj.gmap_rev".to_string(),
                    label: tr("painter.adj.gmap.reverse"),
                    command_id: "painter.layer.updateAdjustment".to_string(),
                    params: json!({ "reverse": !reverse }),
                    checked: *reverse,
                    enabled: true,
                });
            }
            AdjustmentData::ChannelMixer { red, green, blue, monochrome } => {
                for (id, key, val, param) in [
                    ("prop.adj.cm_rr", "painter.adj.cm.red_r", red[0], "red_r"),
                    ("prop.adj.cm_rg", "painter.adj.cm.red_g", red[1], "red_g"),
                    ("prop.adj.cm_rb", "painter.adj.cm.red_b", red[2], "red_b"),
                    ("prop.adj.cm_gg", "painter.adj.cm.green_g", green[1], "green_g"),
                    ("prop.adj.cm_bb", "painter.adj.cm.blue_b", blue[2], "blue_b"),
                ] {
                    controls.push(prop_slider(
                        id,
                        tr(key),
                        format!("{val:.0}%"),
                        val,
                        (-200.0, 200.0, 1.0),
                        "painter.layer.updateAdjustment",
                        param,
                    ));
                }
                controls.push(OptionControlSpec::Toggle {
                    id: "prop.adj.cm_mono".to_string(),
                    label: tr("painter.adj.cm.monochrome"),
                    command_id: "painter.layer.updateAdjustment".to_string(),
                    params: json!({ "monochrome": !monochrome }),
                    checked: *monochrome,
                    enabled: true,
                });
            }
            AdjustmentData::ShadowsHighlights { shadows, highlights } => {
                controls.push(prop_slider(
                    "prop.adj.sh_s",
                    tr("painter.adj.sh.shadows"),
                    format!("{shadows:.0}%"),
                    *shadows,
                    (0.0, 100.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "shadows",
                ));
                controls.push(prop_slider(
                    "prop.adj.sh_h",
                    tr("painter.adj.sh.highlights"),
                    format!("{highlights:.0}%"),
                    *highlights,
                    (0.0, 100.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "highlights",
                ));
            }
            AdjustmentData::GaussianBlur { radius } => {
                controls.push(prop_slider(
                    "prop.adj.blur_radius",
                    tr("painter.filter.radius"),
                    format!("{radius:.1} px"),
                    *radius,
                    (0.0, 64.0, 0.5),
                    "painter.layer.updateAdjustment",
                    "radius",
                ));
            }
            AdjustmentData::Sharpen { amount, radius } => {
                controls.push(prop_slider(
                    "prop.adj.sharpen_amount",
                    tr("painter.filter.amount"),
                    format!("{amount:.0}%"),
                    *amount,
                    (0.0, 300.0, 5.0),
                    "painter.layer.updateAdjustment",
                    "amount",
                ));
                controls.push(prop_slider(
                    "prop.adj.sharpen_radius",
                    tr("painter.filter.radius"),
                    format!("{radius:.1} px"),
                    *radius,
                    (0.2, 16.0, 0.2),
                    "painter.layer.updateAdjustment",
                    "radius",
                ));
            }
            AdjustmentData::Pixelate { cell_size } => {
                controls.push(prop_slider(
                    "prop.adj.pixelate_cell",
                    tr("painter.filter.cell_size"),
                    format!("{cell_size} px"),
                    *cell_size as f32,
                    (2.0, 128.0, 1.0),
                    "painter.layer.updateAdjustment",
                    "cell_size",
                ));
            }
            AdjustmentData::Invert => {
                controls.push(OptionControlSpec::Label { text: tr("painter.menu.image.adj_invert") });
            }
        }
    }

    // 2. Layer Mask live controls
    if let Some(ref mask) = layer.mask {
        controls.push(OptionControlSpec::Divider);
        controls.push(prop_slider(
            "prop.mask.density",
            tr("painter.mask.density"),
            format!("{:.0}%", mask.density * 100.0),
            mask.density * 100.0,
            (0.0, 100.0, 1.0),
            "painter.mask.update",
            "density",
        ));
        controls.push(OptionControlSpec::Toggle {
            id: "prop.mask.enabled".to_string(),
            label: tr("painter.menu.layer.mask.enable"),
            command_id: "painter.mask.toggle".to_string(),
            params: json!({ "enabled": !mask.enabled }),
            checked: mask.enabled,
            enabled: true,
        });
        controls.push(OptionControlSpec::Action {
            id: "prop.mask.invert".to_string(),
            label: tr("painter.menu.layer.mask.invert"),
            command_id: "painter.mask.invert".to_string(),
            params: json!({}),
            active: false,
            enabled: true,
        });
        controls.push(OptionControlSpec::Action {
            id: "prop.mask.apply".to_string(),
            label: tr("painter.menu.layer.mask.apply"),
            command_id: "painter.mask.apply".to_string(),
            params: json!({}),
            active: false,
            enabled: matches!(layer.kind, LayerKind::Raster(_) | LayerKind::Vector(_) | LayerKind::Text(_)),
        });
        controls.push(OptionControlSpec::Action {
            id: "prop.mask.remove".to_string(),
            label: tr("painter.menu.layer.mask.remove"),
            command_id: "painter.mask.remove".to_string(),
            params: json!({}),
            active: false,
            enabled: true,
        });
    }

    // 3. Clipping Mask & Layer Style quick actions
    controls.push(OptionControlSpec::Divider);
    controls.push(OptionControlSpec::Toggle {
        id: "prop.clip".to_string(),
        label: tr("painter.menu.layer.clipping_mask"),
        command_id: "painter.layer.toggleClippingMask".to_string(),
        params: json!({}),
        checked: layer.clip_to_below,
        enabled: true,
    });
    controls.push(OptionControlSpec::Toggle {
        id: "prop.inherit_alpha".to_string(),
        label: tr("painter.menu.layer.inherit_alpha"),
        command_id: "painter.layer.setInheritAlpha".to_string(),
        params: json!({}),
        checked: layer.inherit_alpha,
        enabled: true,
    });
    controls.push(OptionControlSpec::Action {
        id: "prop.fx".to_string(),
        label: tr("painter.menu.layer.style"),
        command_id: "painter.effectsDialog.open".to_string(),
        params: json!({}),
        active: layer.effects.has_any_enabled(),
        enabled: true,
    });
    controls
}

pub(crate) fn build_right_sidebar(
    docs: &PainterDocumentSlot,
    ws: &PainterState,
    history_entries: &[photon_painter_engine::HistoryEntryInfo],
    cached_histogram: Option<&RgbHistogram256>,
    brushes_spec: BrushesPanelSpec,
    tr: &dyn Fn(&str) -> String,
) -> RightSidebarSpec {
    let active_color = if ws.picker_target_bg { ws.bg_color } else { ws.fg_color };
    let [_computed_hue, sat, val] = rgb_to_hsv(active_color);
    let selector_mode = photon_painter_ui_kit::ColorSelectorMode::from_id(&ws.color_selector_mode).unwrap_or_default();
    let gamut_mask = photon_painter_ui_kit::GamutMaskPreset::from_id(&ws.gamut_mask).unwrap_or_default();
    let gamut_options: Vec<String> =
        photon_painter_ui_kit::GamutMaskPreset::ALL.iter().map(|p| tr(p.i18n_key())).collect();
    let color_spec = ColorPanelSpec {
        fg_color: ws.fg_color,
        bg_color: ws.bg_color,
        target_bg: ws.picker_target_bg,
        hue_deg: ws.picker_hue_deg,
        sat,
        val,
        hex_label: format_hex_rgb(active_color),
        fg_label: tr("painter.colors.fg"),
        bg_label: tr("painter.colors.bg"),
        swap_label: tr("painter.colors.swap"),
        selector_mode,
        gamut_mask,
        wheel_mode_label: tr("painter.colors.mode.wheel"),
        box_mode_label: tr("painter.colors.mode.box"),
        gamut_options,
        active_gamut_label: tr(gamut_mask.i18n_key()),
        recent_label: tr("painter.popup.recent_colors"),
        recent_colors: ws.recent_colors.iter().copied().take(8).collect(),
        shade_label: tr("painter.colors.shades"),
        shade_colors: photon_painter_engine::painter::color_mix::minimal_shades(active_color).to_vec(),
        mixer_label: tr("painter.colors.mixer"),
        mixer_mode_label: match ws.color_mix_mode {
            photon_painter_engine::painter::color_mix::ColorMixMode::Rgb => tr("painter.colors.mix_rgb"),
            photon_painter_engine::painter::color_mix::ColorMixMode::Pigment => tr("painter.colors.mix_pigment"),
        },
        pigment_mix: ws.color_mix_mode == photon_painter_engine::painter::color_mix::ColorMixMode::Pigment,
        mixer_colors: photon_painter_engine::painter::color_mix::digital_mixer_ramp(
            ws.fg_color,
            ws.bg_color,
            ws.color_mix_mode,
            7,
        ),
    };
    let swatches_spec = SwatchesPanelSpec {
        active_fg: ws.fg_color,
        add_current_label: tr("painter.swatches.add"),
        import_tooltip: tr("painter.swatches.import"),
        export_tooltip: tr("painter.swatches.export"),
        swatches: ws.swatches.iter().map(|s| SwatchEntrySpec { name: s.name.clone(), color: s.color }).collect(),
    };

    let doc = docs.active_doc();
    let props_lines = match doc {
        Some(d) => vec![
            format!("{}: {} × {} px", tr("painter.props.canvas"), d.size.width, d.size.height),
            format!("{}: {} DPI", tr("painter.props.resolution"), d.dpi),
            format!("{}: {}", tr("painter.props.color"), d.color_mode.label()),
            format!("{}: {}", tr("painter.props.layers"), d.total_layer_count()),
        ],
        None => vec![tr("painter.props.empty")],
    };

    let layers_tab = SidebarPanelTab {
        layers_panel: Some(build_layers_panel(doc, ws, tr)),
        ..summary_tab("layers", tr("painter.panel.layers"), IconId::Layers, Vec::new())
    };

    let brush_settings_tab = SidebarPanelTab {
        brush_settings_panel: Some(brushes_spec.dynamics.clone()),
        ..summary_tab("brush_settings", tr("painter.panel.brush_settings"), IconId::Settings, Vec::new())
    };
    let brushes_tab = SidebarPanelTab {
        brushes_panel: Some(brushes_spec),
        ..summary_tab("brushes", tr("painter.panel.brushes"), IconId::Brushes, Vec::new())
    };

    let cur_hist_idx = history_entries.iter().position(|h| h.is_current).unwrap_or(0);
    let snapshots = doc.map_or_else(Vec::new, |d| {
        let mut out = Vec::new();
        if let Some(orig) = d.original_snapshot.as_ref() {
            out.push(photon_painter_ui_kit::SnapshotEntrySpec {
                id: orig.id,
                name: tr("painter.history.original"),
                layer_count: orig.layer_count,
                pinned: true,
            });
        }
        if let Some(saved) = d.last_saved_snapshot.as_ref() {
            out.push(photon_painter_ui_kit::SnapshotEntrySpec {
                id: saved.id,
                name: tr("painter.history.last_saved"),
                layer_count: saved.layer_count,
                pinned: true,
            });
        }
        out.extend(d.snapshots.iter().map(|s| photon_painter_ui_kit::SnapshotEntrySpec {
            id: s.id,
            name: s.name.clone(),
            layer_count: s.layer_count,
            pinned: false,
        }));
        out
    });
    let history_spec = HistoryPanelSpec {
        empty_label: tr("painter.history.empty"),
        entries: history_entries
            .iter()
            .enumerate()
            .map(|(index, h)| HistoryEntrySpec {
                index,
                label: h.label.clone(),
                is_current: h.is_current,
                is_future: index > cur_hist_idx,
            })
            .collect(),
        has_doc: doc.is_some(),
        snapshots_title: tr("painter.history.snapshots"),
        create_snapshot_tooltip: tr("painter.history.snapshot_create_tip"),
        delete_snapshot_tooltip: tr("painter.history.snapshot_delete_tip"),
        restore_snapshot_tooltip: tr("painter.history.snapshot_restore_tip"),
        snapshots,
    };
    let history_tab = SidebarPanelTab {
        history_panel: Some(history_spec),
        ..summary_tab("history", tr("painter.panel.history"), IconId::History, Vec::new())
    };

    let channels_spec = build_channels_panel_spec(doc, ws, tr);
    let channels_tab = SidebarPanelTab {
        channels_panel: Some(channels_spec),
        ..summary_tab("channels", tr("painter.panel.channels"), IconId::Channels, Vec::new())
    };

    let paths_spec = PathsPanelSpec {
        has_doc: doc.is_some(),
        empty_label: tr("painter.paths.empty"),
        save_tooltip: tr("painter.paths.save_tip"),
        fill_tooltip: tr("painter.paths.fill_tip"),
        stroke_tooltip: tr("painter.paths.stroke_tip"),
        to_selection_tooltip: tr("painter.paths.to_selection_tip"),
        delete_tooltip: tr("painter.paths.delete_tip"),
        vis_tooltip: tr("painter.paths.vis_tip"),
        active_path_id: doc.and_then(|d| d.active_path_id),
        rows: doc
            .map(|d| {
                d.saved_paths
                    .iter()
                    .map(|p| PathRowSpec {
                        id: p.id,
                        name: p.name.clone(),
                        visible: p.visible,
                        active: d.active_path_id == Some(p.id),
                        subpath_count: p.path.subpaths.len(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
    };
    let paths_tab = SidebarPanelTab {
        paths_panel: Some(paths_spec),
        ..summary_tab("paths", tr("painter.panel.paths"), IconId::Paths, Vec::new())
    };

    let nav_zoom = doc.and_then(|d| d.zoom_override).unwrap_or(1.0);
    let nav_zoom_label =
        doc.and_then(|d| d.zoom_override).map_or_else(|| tr("painter.options.fit"), |z| format!("{:.0}%", z * 100.0));
    let navigator_spec = NavigatorPanelSpec {
        has_doc: doc.is_some(),
        doc_width: doc.map_or(0, |d| d.size.width),
        doc_height: doc.map_or(0, |d| d.size.height),
        zoom: nav_zoom,
        zoom_label: nav_zoom_label,
        pan: doc.map_or([0.0, 0.0], |d| d.pan),
        zoom_in_tooltip: tr("painter.menu.view.zoom_in"),
        zoom_out_tooltip: tr("painter.menu.view.zoom_out"),
        zoom_fit_tooltip: tr("painter.menu.view.fit"),
        zoom_actual_tooltip: tr("painter.menu.view.actual"),
        center_tooltip: tr("painter.navigator.center_tip"),
    };
    let navigator_tab = SidebarPanelTab {
        navigator_panel: Some(navigator_spec),
        ..summary_tab("navigator", tr("painter.panel.navigator"), IconId::Navigator, Vec::new())
    };

    let histogram_tab = if docs.right_flyout.as_deref() == Some("histogram")
        && let Some(d) = doc
    {
        let owned_hist;
        let hist = match cached_histogram {
            Some(h) => h,
            None => {
                let rgba = flatten_document(d);
                owned_hist = RgbHistogram256::from_rgba8(&rgba);
                &owned_hist
            }
        };
        SidebarPanelTab {
            histogram_bars: hist.normalized_luma_bars(32),
            ..summary_tab(
                "histogram",
                tr("painter.sidebar.histogram"),
                IconId::Histogram,
                vec![
                    format!("{}: {} px", tr("painter.hist.samples"), hist.sample_count),
                    format!("{}: {:.1}", tr("painter.hist.mean_luma"), hist.mean_luma),
                    format!(
                        "{}: {:.1}% / {:.1}%",
                        tr("painter.hist.clip_sh"),
                        hist.shadow_clip_pct,
                        hist.highlight_clip_pct
                    ),
                ],
            )
        }
    } else {
        summary_tab("histogram", tr("painter.sidebar.histogram"), IconId::Histogram, vec![tr("painter.hist.empty")])
    };

    let expanded_groups = vec![
        SidebarGroupSpec {
            group_id: "top".to_string(),
            active_tab: docs.right_active_group_tab[0].min(1),
            tabs: vec![
                SidebarPanelTab {
                    color_panel: Some(color_spec),
                    ..summary_tab("color", tr("painter.panel.color"), IconId::ColorPalette, Vec::new())
                },
                SidebarPanelTab {
                    swatches_panel: Some(swatches_spec),
                    ..summary_tab("swatches", tr("painter.panel.swatches"), IconId::Swatches, Vec::new())
                },
            ],
        },
        SidebarGroupSpec {
            group_id: "bottom".to_string(),
            active_tab: docs.right_active_group_tab[1].min(2),
            tabs: vec![layers_tab.clone(), channels_tab, paths_tab],
        },
    ];

    let props_tab = SidebarPanelTab {
        controls: build_properties_controls(doc, tr),
        ..summary_tab("properties", tr("painter.panel.properties"), IconId::Properties, props_lines)
    };

    let collapsed_icons =
        vec![navigator_tab, history_tab, histogram_tab, props_tab, brushes_tab, brush_settings_tab, layers_tab];

    RightSidebarSpec {
        visible: docs.right_sidebar_open,
        workspace_label: tr("painter.workspace.essentials"),
        expanded_groups,
        collapsed_icons,
        active_flyout_id: docs.right_flyout.clone(),
        floating: ws.right_sidebar_mode == photon_painter_engine::RightSidebarMode::Floating,
        pinned: ws.floating_sidebar_pinned,
        toggle_floating_tooltip: tr("painter.sidebar.toggle_floating_tip"),
        pin_tooltip: tr("painter.sidebar.pin_tip"),
    }
}

pub(crate) fn build_brushes_spec(ws: &PainterState, tr: &dyn Fn(&str) -> String) -> BrushesPanelSpec {
    BrushesPanelSpec {
        workflow: photon_painter_ui_kit::BrushWorkflowSpec {
            recent: ws
                .workflow
                .recent
                .iter()
                .filter_map(|id| ws.brush_presets.iter().find(|p| p.id == *id))
                .map(|p| {
                    (
                        p.id.clone(),
                        p.name.clone(),
                        photon_painter_ui_kit::BrushTipPreviewSpec {
                            tip_shape: p.tip_shape.id().into(),
                            hardness: p.hardness / 100.0,
                            roundness: p.roundness,
                            angle_deg: p.angle_deg,
                            size_px: p.size,
                            is_eraser: false,
                        },
                    )
                })
                .collect(),
            slots: ws
                .workflow
                .slots
                .iter()
                .map(|id| ws.brush_presets.iter().find(|p| Some(&p.id) == id.as_ref()).map(|p| p.name.clone()))
                .collect(),
            remember: ws.workflow.remember,
            save_tip: tr("painter.workflow.save"),
            reset_tip: tr("painter.workflow.reset"),
            remember_tip: tr("painter.workflow.remember"),
            slot_tip: tr("painter.workflow.slot"),
            recent_tip: tr("painter.workflow.recent"),
            clear_tip: tr("painter.workflow.clear"),
            pad_tip: tr("painter.workflow.pad"),
        },
        add_tooltip: tr("painter.brushes.add_tip"),
        delete_tooltip: tr("painter.brushes.delete_tip"),
        reset_tooltip: tr("painter.brushes.reset_tip"),
        active_summary: format!(
            "{:.0}px · {:.0}% · {:.0}%",
            ws.brush_size,
            ws.brush_hardness,
            ws.brush_spacing * 100.0
        ),
        dynamics: BrushDynamicsUiSpec {
            material: photon_painter_ui_kit::BrushMaterialSpec {
                section: tr("painter.material.section"),
                pressure: tr("painter.material.pressure"),
                images: [tr("painter.material.gray"), tr("painter.material.rgba"), tr("painter.material.pattern")],
                load: tr("painter.material.load"),
                sample: tr("painter.material.sample"),
                reset: tr("painter.material.reset"),
                amounts: [
                    (tr("painter.material.texture"), ws.material.texture),
                    (tr("painter.material.wet"), ws.material.wet),
                    (tr("painter.material.dual"), ws.material.dual),
                ],
                curves: [
                    (tr("painter.options.size"), ws.material.curves[0]),
                    (tr("painter.options.opacity"), ws.material.curves[1]),
                    (tr("painter.options.flow"), ws.material.curves[2]),
                    (tr("painter.brush.spacing"), ws.material.curves[3]),
                ],
                curve_tip: tr("painter.material.curve_tip"),
                loaded: [
                    ws.material.tip.as_ref().is_some_and(|im| !im.color),
                    ws.material.tip.as_ref().is_some_and(|im| im.color),
                    ws.material.pattern.is_some(),
                ],
            },
            size: ws.brush_size,
            hardness: ws.brush_hardness,
            opacity: ws.brush_opacity,
            flow: ws.brush_flow,
            spacing_pct: ws.brush_spacing * 100.0,
            tip_shape: ws.brush_tip_shape.id().to_string(),
            tip_options: vec![
                ("round".to_string(), tr("painter.brush.tip.round")),
                ("square".to_string(), tr("painter.brush.tip.square")),
                ("soft_star".to_string(), tr("painter.brush.tip.soft_star")),
                ("chalk".to_string(), tr("painter.brush.tip.chalk")),
            ],
            angle_deg: ws.brush_angle_deg,
            roundness_pct: ws.brush_roundness * 100.0,
            scatter: ws.brush_scatter,
            scatter_count: ws.brush_scatter_count,
            size_jitter: ws.brush_size_jitter,
            opacity_jitter: ws.brush_opacity_jitter,
            angle_jitter: ws.brush_angle_jitter,
            roundness_jitter: ws.brush_roundness_jitter,
            follow_direction: ws.brush_follow_direction,
            hue_jitter: ws.brush_hue_jitter,
            fg_bg_jitter: ws.brush_fg_bg_jitter,
            catch_up: ws.brush_catch_up,
            taper_start: ws.brush_taper_start,
            taper_end: ws.brush_taper_end,
            taper_tip_size_pct: ws.brush_taper_tip_size * 100.0,
            taper_opacity: ws.brush_taper_opacity,
            smoothing: ws.brush_smoothing,
            taper_enabled: ws.brush_taper_enabled,
            shape_dynamics_enabled: ws.brush_shape_dynamics_enabled,
            scattering_enabled: ws.brush_scattering_enabled,
            color_dynamics_enabled: ws.brush_color_dynamics_enabled,
            transfer_enabled: ws.brush_transfer_enabled,
            smoothing_enabled: ws.brush_smoothing_enabled,
            sec_tip_label: tr("painter.brush_panel.sec_tip"),
            sec_taper_label: tr("painter.brush_panel.sec_taper"),
            sec_shape_label: tr("painter.brush_panel.sec_shape"),
            sec_scatter_label: tr("painter.brush_panel.sec_scatter"),
            sec_color_label: tr("painter.brush_panel.sec_color"),
            sec_transfer_label: tr("painter.brush_panel.sec_transfer"),
            sec_smoothing_label: tr("painter.brush_panel.sec_smoothing"),
            tab_settings_label: tr("painter.brush_panel.tab_settings"),
            tab_presets_label: tr("painter.brush_panel.tab_presets"),
            smoothing_label: tr("painter.options.smoothing"),
            size_label: tr("painter.options.size"),
            hardness_label: tr("painter.options.hardness"),
            opacity_label: tr("painter.options.opacity"),
            smudge_label: tr("painter.options.smudge"),
            smudge: ws.brush_smudge_length,
            flow_label: tr("painter.options.flow"),
            tip_label: tr("painter.brush.tip_shape"),
            spacing_label: tr("painter.brush.spacing"),
            angle_label: tr("painter.options.angle"),
            roundness_label: tr("painter.options.roundness"),
            scatter_label: tr("painter.options.scatter"),
            scatter_count_label: tr("painter.brush.scatter_count"),
            size_jitter_label: tr("painter.brush.size_jitter"),
            opacity_jitter_label: tr("painter.brush.opacity_jitter"),
            angle_jitter_label: tr("painter.brush.angle_jitter"),
            roundness_jitter_label: tr("painter.brush.round_jitter"),
            follow_dir_label: tr("painter.brush.follow_dir"),
            hue_jitter_label: tr("painter.brush.hue_jitter"),
            fg_bg_jitter_label: tr("painter.brush.fg_bg_jitter"),
            catch_up_label: tr("painter.brush.catch_up"),
            taper_start_label: tr("painter.brush.taper_start"),
            taper_end_label: tr("painter.brush.taper_end"),
            taper_tip_size_label: tr("painter.brush.taper_tip_size"),
            taper_opacity_label: tr("painter.brush.taper_opacity"),
            section_tip_label: tr("painter.brush.section.tip"),
            section_taper_label: tr("painter.brush.section.taper"),
            section_shape_label: tr("painter.brush.section.shape_dynamics"),
            section_scatter_label: tr("painter.brush.section.scattering"),
            section_color_label: tr("painter.brush.section.color_transfer"),
            preview_label: tr("painter.brush.preview_label"),
            duplicate_tooltip: tr("painter.brushes.duplicate_tip"),
            builtin_label: tr("painter.brushes.builtin"),
            custom_label: tr("painter.brushes.custom"),
        },
        active_tag: ws.brush_tag_filter.clone().unwrap_or_else(|| "all".to_string()),
        tag_chips: vec![
            ("all".to_string(), tr("painter.brushes.tag.all")),
            ("favorites".to_string(), tr("painter.brushes.tag.favorites")),
            ("sketch".to_string(), tr("painter.brushes.tag.sketch")),
            ("ink".to_string(), tr("painter.brushes.tag.ink")),
            ("paint".to_string(), tr("painter.brushes.tag.paint")),
            ("smudge".to_string(), tr("painter.brushes.tag.smudge")),
            ("eraser".to_string(), tr("painter.brushes.tag.eraser")),
        ],
        presets: ws
            .brush_presets
            .iter()
            .filter(|p| ws.preset_matches_tag_filter(p))
            .map(|p| BrushPresetEntrySpec {
                id: p.id.clone(),
                name: p.name.clone(),
                size: p.size,
                hardness: p.hardness,
                opacity: p.opacity,
                flow: p.flow,
                spacing: p.spacing,
                tip_shape: p.tip_shape.id().to_string(),
                roundness: p.roundness,
                selected: ws.active_brush_preset_id.as_deref() == Some(p.id.as_str()),
                builtin: p.builtin,
            })
            .collect(),
    }
}

fn build_channels_panel_spec(
    doc: Option<&PainterDocument>,
    ws: &PainterState,
    tr: &dyn Fn(&str) -> String,
) -> ChannelsPanelSpec {
    let mask = doc.map_or(ChannelMask::all(), |d| d.channel_mask);
    let target = doc.map_or(ChannelTarget::Composite, |d| d.channel_target);
    let is_gray = doc.is_some_and(|d| matches!(d.color_mode, ColorMode::Grayscale8));
    let is_cmyk = doc.is_some_and(|d| matches!(d.color_mode, ColorMode::Cmyk8));
    let mut rows = Vec::new();

    // 1. Composite (RGB, CMYK, or Gray)
    rows.push(ChannelRowSpec {
        id: 0,
        key: "composite".to_string(),
        kind: ChannelRowKind::Composite,
        alpha_id: None,
        label: tr(if is_gray {
            "painter.channels.composite_gray"
        } else if is_cmyk {
            "painter.channels.composite_cmyk"
        } else {
            "painter.channels.composite_rgb"
        }),
        shortcut: "Ctrl+2".to_string(),
        visible: if is_gray { mask.r } else { mask.r && mask.g && mask.b },
        active: target == ChannelTarget::Composite,
        swatch: Rgba8::rgb(200, 204, 214),
        is_spot: false,
    });

    // 2. Per-mode color channels
    let bits = target.active_color_bits();
    if is_gray {
        rows.push(ChannelRowSpec {
            id: 1,
            key: "r".to_string(),
            kind: ChannelRowKind::Color,
            alpha_id: None,
            label: tr("painter.channels.gray"),
            shortcut: "Ctrl+3".to_string(),
            visible: mask.r,
            active: (bits & 0b0001) != 0,
            swatch: Rgba8::rgb(190, 194, 204),
            is_spot: false,
        });
    } else if is_cmyk {
        let cmyk_rows = [
            (1u64, "c", "painter.channels.cyan", "Ctrl+3", mask.r, 0b0001u8, Rgba8::rgb(0, 174, 239)),
            (2u64, "m", "painter.channels.magenta", "Ctrl+4", mask.g, 0b0010u8, Rgba8::rgb(236, 0, 140)),
            (3u64, "y", "painter.channels.yellow", "Ctrl+5", mask.b, 0b0100u8, Rgba8::rgb(245, 224, 39)),
            (
                4u64,
                "k",
                "painter.channels.black",
                "Ctrl+6",
                mask.r && mask.g && mask.b,
                0b1000u8,
                Rgba8::rgb(42, 44, 50),
            ),
        ];
        for (id, key, label_key, sc, vis, bit, swatch) in cmyk_rows {
            rows.push(ChannelRowSpec {
                id,
                key: key.to_string(),
                kind: ChannelRowKind::Color,
                alpha_id: None,
                label: tr(label_key),
                shortcut: sc.to_string(),
                visible: vis,
                active: (bits & bit) != 0,
                swatch,
                is_spot: false,
            });
        }
    } else {
        let color_rows = [
            (1u64, "r", "painter.channels.red", "Ctrl+3", mask.r, 0b001u8, Rgba8::rgb(232, 68, 68)),
            (2u64, "g", "painter.channels.green", "Ctrl+4", mask.g, 0b010u8, Rgba8::rgb(64, 198, 96)),
            (3u64, "b", "painter.channels.blue", "Ctrl+5", mask.b, 0b100u8, Rgba8::rgb(68, 136, 240)),
        ];
        for (id, key, label_key, sc, vis, bit, swatch) in color_rows {
            rows.push(ChannelRowSpec {
                id,
                key: key.to_string(),
                kind: ChannelRowKind::Color,
                alpha_id: None,
                label: tr(label_key),
                shortcut: sc.to_string(),
                visible: vis,
                active: (bits & bit) != 0,
                swatch,
                is_spot: false,
            });
        }
    }

    // 3. Active Layer Mask (when layer has mask)
    if let Some(d) = doc
        && let Some(layer) = d.active_layer()
        && let Some(lmask) = layer.mask.as_ref()
    {
        rows.push(ChannelRowSpec {
            id: 10,
            key: "mask".to_string(),
            kind: ChannelRowKind::LayerMask,
            alpha_id: None,
            label: format!("{} {}", layer.name, tr("painter.channels.mask_suffix")),
            shortcut: "Ctrl+\\".to_string(),
            visible: lmask.enabled,
            active: target == ChannelTarget::LayerMask || d.is_editing_mask(),
            swatch: Rgba8::rgb(220, 224, 232),
            is_spot: false,
        });
    }

    // 4. Persistent Alpha / Spot channels
    if let Some(d) = doc {
        for (idx, ch) in d.alpha_channels.iter().enumerate() {
            let shortcut = if idx < 4 { format!("Ctrl+{}", idx + 6) } else { String::new() };
            rows.push(ChannelRowSpec {
                id: 1000u64.saturating_add(ch.id),
                key: "alpha".to_string(),
                kind: ChannelRowKind::Alpha,
                alpha_id: Some(ch.id),
                label: ch.name.clone(),
                shortcut,
                visible: ch.visible,
                active: target == ChannelTarget::Alpha(idx),
                swatch: ch.spot.map_or(ch.color, |s| s.color),
                is_spot: ch.spot.is_some(),
            });
        }
    }

    // 5. Quick Mask (when active)
    if ws.quick_mask {
        rows.push(ChannelRowSpec {
            id: 11,
            key: "quick_mask".to_string(),
            kind: ChannelRowKind::QuickMask,
            alpha_id: None,
            label: tr("painter.channels.quick_mask"),
            shortcut: "Q".to_string(),
            visible: true,
            active: true,
            swatch: Rgba8::rgb(220, 60, 60),
            is_spot: false,
        });
    }

    ChannelsPanelSpec {
        has_doc: doc.is_some(),
        has_selection: doc.is_some_and(|d| d.selection.is_some()),
        has_active_alpha: doc.is_some_and(|d| d.active_alpha_index().is_some()),
        channels: rows,
        reset_tooltip: tr("painter.channels.reset"),
        load_selection_tooltip: tr("painter.channels.load_sel_tip"),
        save_selection_tooltip: tr("painter.channels.save_sel_tip"),
        new_channel_tooltip: tr("painter.channels.new_tip"),
        delete_channel_tooltip: tr("painter.channels.delete_tip"),
        options_tooltip: tr("painter.channels.options"),
        eye_tooltip: tr("painter.channels.eye_tip"),
    }
}

//! Root Painter workspace layout shell (`L6`, assembling shared `ui-iced-kit::studio` & `ImageStage`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use iced::widget::{column, container, mouse_area, opaque, pin, responsive, row, space, stack, text, text_editor};
use iced::{Alignment, Background, Element, Length, Point, Size, keyboard, mouse};
use photon_painter_engine::{MipLevel, PainterTool, choose_lod};
use photon_painter_system_dialog::{SystemDialogFilesResult, SystemDialogResult};
use photon_painter_ui_iced_kit::{
    DebugScreenshotOutcome, GRADIENT_POPOVER_WIDTH, ImageStage, InteractiveImageStage, KitEvent, LayerThumbMap,
    NewDocDraftInputs, StageAnchorMarker, StageLayerQuad, StageOverlay, StagePointerEvent, StageTransformQuad,
    StudioEvent, ThemeTokens, TileQuad, brush_popover_content, brush_popover_list_height,
    color_picker::color_picker_dialog_card, curves_dialog_card, floating_tone_dialog_overlay,
    gradient_editor_dialog_card, gradient_popover_content, gradient_popover_list_height, inline_text_editor_card,
    kit::dialog_model_overlay, kit::dialog_model_panel, kit::divider, kit::modal_overlay, kit::v_divider,
    levels_dialog_card, new_document_dialog_overlay, studio, tool_flyout_overlay, toolbar_popover_max_height,
    toolbar_popover_overlay,
};

use crate::snapshot::{ActiveDocSummary, PainterSnapshot};

/// Events forwarded from [`photon_painter_automation::LiveControlServer`] into the `iced` loop.
#[derive(Clone, Debug)]
pub enum RpcWakeEvent {
    SessionChanged(u64),
    OpenFiles(Vec<String>),
    PointerWake,
}

/// High-level painter workspace messages (`no raw widgets outside ui-iced-kit`).
#[derive(Clone, Debug)]
pub enum PainterMsg {
    Studio(StudioEvent),
    Kit(KitEvent),
    StagePointer(StagePointerEvent),
    SplitStagePointer(StagePointerEvent),
    InlineTextAction(text_editor::Action),
    InlineTextCommit,
    InlineTextCancel,
    KeyPressed {
        key: keyboard::Key,
        physical_key: keyboard::key::Physical,
        modifiers: keyboard::Modifiers,
    },
    KeyReleased {
        key: keyboard::Key,
        physical_key: keyboard::key::Physical,
        modifiers: keyboard::Modifiers,
    },
    ModifiersChanged(keyboard::Modifiers),
    SelectionAnimationTick,
    AutosaveTick,
    RecoverSnapshots,
    DiscardRecoverySnapshots,
    PreviewReady,
    WindowFocused(bool),
    StageResized(Size),
    WindowRescaled(iced::window::Id),
    WindowCloseRequested(iced::window::Id),
    SystemScaleChanged(f32),
    WindowChrome(photon_painter_ui_iced_kit::WindowChromeEvent),
    SystemDialogFinished(SystemDialogResult),
    OpenFilesDialogFinished(SystemDialogFilesResult),
    ExternalOpenFiles(Vec<PathBuf>),
    FileDropped(PathBuf),
    FlushDroppedFiles(u64),
    BatchOpenFinished(crate::file_open::DecodedOpenBatch),
    ScreenColorPicked(Option<[u8; 4]>),
    RpcWakeReady(iced::futures::channel::mpsc::Sender<RpcWakeEvent>),
    EngineWake,
    DebugScreenshotFrame,
    DebugScreenshotFallback(u64),
    DebugScreenshotDone(DebugScreenshotOutcome),
    GlobalPointerMove(Point),
    GlobalPointerReleased,
    DialogPreviewDebounceTick {
        dialog_id: u64,
        seq: u64,
    },
    LevelsDialog(photon_painter_ui_iced_kit::LevelsDialogEvent),
    CurvesDialog(photon_painter_ui_iced_kit::CurvesDialogEvent),
    SizeDialog(super::size_dialog::SizeDialogMsg),
    LiquifyDialog(photon_painter_ui_iced_kit::StudioDialogEvent),
    LiquifyGlobal(String),
    LiquifyStagePointer(StagePointerEvent),
    CameraRawDialog(photon_painter_ui_iced_kit::StudioDialogEvent),
    CameraRawPanel(crate::camera_raw_dialog::CameraRawPanelAction),
    CameraRawStagePointer(StagePointerEvent),
    AiStudioDialog(photon_painter_ui_iced_kit::StudioDialogEvent),
    AiStudioAction(String),
    AiStudioStagePointer(StagePointerEvent),
    AiModels(crate::ai_models_dialog::AiModelsAction),
    BrushImageFinished(
        &'static str,
        &'static str,
        u64,
        Option<photon_painter_engine::painter::brush_material::PreparedPng>,
    ),
    SwatchesGplFinished {
        import: bool,
        id: u64,
        path: Option<std::path::PathBuf>,
    },
    RecorderFolderFinished(u64, Option<std::path::PathBuf>),
    FileLayerOpenFinished(u64, Option<std::path::PathBuf>),
    AiModelImportFinished(&'static str, photon_painter_system_dialog::SystemDialogResult),
    VirtualPointerWake,
    VirtualPointerFrame,
}

/// Map `(lod, tx, ty) -> (content_w, content_h, gpu_handle)` for large tiled canvases.
pub type TileHandleMap = BTreeMap<(u8, u32, u32), (u32, u32, iced::widget::image::Handle)>;

/// Optional GPU tile pyramid and live rubber-band overlays passed to `workspace::view`.
pub struct CanvasGpuView<'a> {
    pub scratch: Option<(&'a iced::widget::image::Handle, bool)>,
    pub mip_levels: Option<&'a [MipLevel]>,
    pub tile_handles: Option<&'a TileHandleMap>,
    pub move_quads: Vec<StageLayerQuad>,
    pub above_quads: Vec<StageLayerQuad>,
    pub transform_quad: Option<StageTransformQuad>,
    pub layer_thumbs: Option<&'a LayerThumbMap>,
    pub channel_thumbs: Option<&'a LayerThumbMap>,
    pub preview_rect_uv: Option<[f32; 4]>,
    pub crop_overlay_uv: Option<[f32; 4]>,
    pub size_dialog: Option<&'a super::size_dialog::SizeDialogState>,
    pub preview_rect_border_only: bool,
    pub preview_line_uv: Option<([f32; 2], [f32; 2])>,
    pub gradient_widget: Option<photon_painter_ui_iced_kit::StageGradientWidget>,
    pub preview_poly_uv: Vec<[f32; 2]>,
    pub preview_poly_dashed: bool,
    pub selection_phase: f32,
    pub vector_lines_uv: Vec<([f32; 2], [f32; 2])>,
    pub vector_handle_arms_uv: Vec<([f32; 2], [f32; 2])>,
    pub vector_markers_uv: Vec<StageAnchorMarker>,
    pub hovered_vector_lines_uv: Vec<([f32; 2], [f32; 2])>,
    pub new_doc_inputs: &'a NewDocDraftInputs,
    pub inline_text_content: &'a text_editor::Content,
    pub cursor_override: Option<mouse::Interaction>,
    pub preview_guide: Option<photon_painter_ui_iced_kit::StageGuide>,
    pub brush_resize_anchor_stage: Option<[f32; 2]>,
    pub brush_resize_label: Option<String>,
    pub chrome: &'a photon_painter_ui_kit::WindowChromeConfig,
}

fn build_shell_column<'a>(
    tokens: ThemeTokens,
    menu_bar: Element<'a, PainterMsg>,
    recovery_banner: Option<&'a crate::snapshot::RecoveryBannerSpec>,
    body: Element<'a, PainterMsg>,
) -> iced::widget::Column<'a, PainterMsg> {
    let mut r = column![menu_bar].width(Length::Fill).height(Length::Fill);
    if let Some(banner) = recovery_banner {
        r = r.push(photon_painter_ui_iced_kit::recovery_banner(
            tokens,
            banner.message.clone(),
            banner.recover_label.clone(),
            banner.discard_label.clone(),
            PainterMsg::RecoverSnapshots,
            PainterMsg::DiscardRecoverySnapshots,
        ));
    }
    r.push(body)
}

fn wrap_brush_panel<'a>(
    tokens: ThemeTokens,
    center_with_overlay: Element<'a, PainterMsg>,
    scratch: Option<(&'a iced::widget::image::Handle, bool)>,
    snap: &'a PainterSnapshot,
    window_size: Size,
) -> Element<'a, PainterMsg> {
    let brush_right_inset = photon_painter_ui_iced_kit::brush_panel::workspace_inset(window_size, &snap.right_sidebar);
    match snap.right_sidebar.active_flyout_id.as_deref() {
        Some(id)
            if id == photon_painter_ui_kit::BRUSH_SETTINGS_FLYOUT_ID
                || id == photon_painter_ui_kit::BRUSHES_FLYOUT_ID =>
        {
            let tab = if id == photon_painter_ui_kit::BRUSHES_FLYOUT_ID {
                photon_painter_ui_kit::BrushPanelTab::Presets
            } else {
                photon_painter_ui_kit::BrushPanelTab::Settings
            };
            photon_painter_ui_iced_kit::floating_brush_panel_overlay_with_right_inset(
                tokens,
                center_with_overlay,
                &snap.brushes_panel,
                tab,
                snap.brush_panel_section,
                window_size,
                scratch,
                brush_right_inset,
                PainterMsg::Studio,
            )
        }
        _ => center_with_overlay,
    }
}

/// Renders the maximized Photoshop/PhotoCraft Studio workspace or centered Splash screen.
pub fn view<'a>(
    tokens: ThemeTokens,
    snap: &'a PainterSnapshot,
    gpu: CanvasGpuView<'a>,
    window_size: Size,
) -> Element<'a, PainterMsg> {
    let menu_bar = studio::themed_menubar_with_chrome(
        tokens,
        &snap.menu_bar,
        snap.open_menu_id.as_deref(),
        &snap.window_title,
        gpu.chrome,
        PainterMsg::Studio,
        PainterMsg::WindowChrome,
    );
    let show_chrome_tips = snap.open_menu_id.is_none()
        && snap.open_tool_flyout_id.is_none()
        && snap.tab_context_menu.is_none()
        && snap.layer_context_menu.is_none()
        && snap.brush_picker_anchor.is_none()
        && snap.active_toolbar_popover.is_none();
    let options_bar =
        studio::themed_options_bar_with_tooltips(tokens, &snap.options_bar, show_chrome_tips).map(PainterMsg::Studio);
    let tool_rail =
        studio::themed_tool_rail_with_tooltips(tokens, &snap.tool_rail, show_chrome_tips).map(PainterMsg::Studio);
    let tab_bar =
        studio::themed_document_tab_bar_with_tooltips(tokens, &snap.doc_tabs, show_chrome_tips).map(PainterMsg::Studio);
    let scratch = gpu.scratch;
    let layer_thumbs = gpu.layer_thumbs;
    let channel_thumbs = gpu.channel_thumbs;
    let right_dock =
        studio::themed_right_sidebar_with_panel_thumbs(tokens, &snap.right_sidebar, layer_thumbs, channel_thumbs)
            .map(PainterMsg::Studio);

    let new_doc_inputs = gpu.new_doc_inputs;
    let size_dlg_opt = gpu.size_dialog;
    let center_surface: Element<'a, PainterMsg> = if snap.splash_open {
        studio::splash_workspace_screen(tokens, &snap.splash).map(PainterMsg::Studio)
    } else {
        canvas_stage(tokens, snap, gpu)
    };
    let mut root = if snap.canvas_only && !snap.splash_open {
        column![center_surface].width(Length::Fill).height(Length::Fill)
    } else {
        // Match photon-painter & photocraft layout: MenuBar -> Options Toolbar -> [ToolRail | (TabBar / Canvas) | Sidebar].
        // Non-reflowing overlay attaches to `center_surface` (below `tab_bar`) so it never covers DocumentTabBar.
        let center_with_overlay = photon_painter_ui_iced_kit::right_sidebar_overlay(
            tokens,
            center_surface,
            &snap.right_sidebar,
            layer_thumbs,
            channel_thumbs,
            window_size,
            PainterMsg::Studio,
        );
        let center_pane = column![tab_bar, center_with_overlay].width(Length::Fill).height(Length::Fill);
        let main_row = if snap.right_sidebar.floating {
            row![tool_rail, center_pane].height(Length::Fill).width(Length::Fill)
        } else {
            row![tool_rail, center_pane, right_dock].height(Length::Fill).width(Length::Fill)
        };
        let main_row = wrap_brush_panel(tokens, main_row.into(), scratch, snap, window_size);
        let body = column![options_bar, main_row].width(Length::Fill).height(Length::Fill);
        let mut r = build_shell_column(tokens, menu_bar, snap.recovery_banner.as_ref(), body.into());
        if let Some(msg) = snap.status_message.as_deref()
            && !msg.is_empty()
        {
            let status_footer =
                container(row![text(msg.to_string()).size(11.0).color(tokens.text_muted), space::horizontal()])
                    .padding([4, 10])
                    .width(Length::Fill)
                    .style(move |_| tokens.toolbar_style());
            r = r.push(divider(tokens)).push(status_footer);
        }
        r
    };
    let _ = &mut root;

    let base_with_tab_menu: Element<'a, PainterMsg> = if let Some((_, anchor)) = snap.tab_context_menu {
        studio::tab_context_menu_overlay(
            tokens,
            root.into(),
            anchor,
            &snap.tab_context_items,
            window_size,
            PainterMsg::Studio,
        )
    } else if let Some((_, anchor)) = snap.layer_context_menu {
        studio::context_menu_overlay(
            tokens,
            root.into(),
            anchor,
            &snap.layer_context_items,
            snap.hovered_submenu_id.as_deref(),
            window_size,
            PainterMsg::Studio,
        )
    } else if let Some(anchor) = snap.brush_picker_anchor {
        if snap.canvas_control_scheme == photon_painter_engine::CanvasControlScheme::Photoshop {
            studio::brush_picker_overlay(
                tokens,
                root.into(),
                anchor,
                &snap.brushes_spec,
                window_size,
                PainterMsg::Studio,
            )
        } else {
            photon_painter_ui_iced_kit::popup_palette_overlay(
                tokens,
                root.into(),
                anchor,
                &snap.popup_palette,
                window_size,
                PainterMsg::Studio,
            )
        }
    } else if snap.popup_palette_open {
        let center = Point::new(window_size.width * 0.5, window_size.height * 0.5);
        photon_painter_ui_iced_kit::popup_palette_overlay(
            tokens,
            root.into(),
            center,
            &snap.popup_palette,
            window_size,
            PainterMsg::Studio,
        )
    } else if let Some(slot_id) = snap.open_tool_flyout_id.as_deref() {
        tool_flyout_overlay(
            tokens,
            root.into(),
            &snap.tool_rail,
            slot_id,
            snap.open_tool_flyout_anchor,
            window_size,
            PainterMsg::Studio,
        )
    } else {
        root.into()
    };

    let base: Element<'a, PainterMsg> = if let Some(open_id) = snap.open_menu_id.as_deref() {
        studio::menubar_dropdown_overlay(
            tokens,
            base_with_tab_menu,
            &snap.menu_bar,
            open_id,
            snap.hovered_submenu_id.as_deref(),
            window_size,
            PainterMsg::Studio,
        )
    } else {
        base_with_tab_menu
    };

    let base: Element<'a, PainterMsg> =
        if let Some((popover_id, anchor, anchor_h)) = snap.active_toolbar_popover.as_ref() {
            let max_popover_h = toolbar_popover_max_height(anchor.y, *anchor_h, window_size.height);
            if popover_id == "brush.preset" {
                toolbar_popover_overlay(
                    tokens,
                    base,
                    *anchor,
                    *anchor_h,
                    photon_painter_ui_iced_kit::brush_popover::brush_picker_width(window_size.width),
                    max_popover_h,
                    brush_popover_content(
                        tokens,
                        &snap.brushes_spec,
                        &snap.brush_popover_spec,
                        brush_popover_list_height(max_popover_h),
                    )
                    .map(PainterMsg::Studio),
                    window_size,
                    PainterMsg::Studio(StudioEvent::CloseToolbarPopover),
                )
            } else if let Some(content) = studio::option_group_content(tokens, &snap.options_bar, popover_id) {
                toolbar_popover_overlay(
                    tokens,
                    base,
                    *anchor,
                    *anchor_h,
                    224.0,
                    max_popover_h,
                    content.map(PainterMsg::Studio),
                    window_size,
                    PainterMsg::Studio(StudioEvent::CloseToolbarPopover),
                )
            } else if popover_id == "grad.preset" {
                toolbar_popover_overlay(
                    tokens,
                    base,
                    *anchor,
                    *anchor_h,
                    GRADIENT_POPOVER_WIDTH,
                    max_popover_h,
                    gradient_popover_content(
                        tokens,
                        &snap.gradient_popover_spec,
                        gradient_popover_list_height(max_popover_h),
                    )
                    .map(PainterMsg::Studio),
                    window_size,
                    PainterMsg::Studio(StudioEvent::CloseToolbarPopover),
                )
            } else {
                base
            }
        } else {
            // Keep the workspace at the same tree depth so opening a toolbar
            // popover preserves the horizontal scroll offset on compact windows.
            stack![base].width(Length::Fill).height(Length::Fill).into()
        };

    if let Some(dialog_spec) = snap.new_doc_dialog.as_ref() {
        return new_document_dialog_overlay(
            tokens,
            base,
            dialog_spec,
            new_doc_inputs,
            snap.dialog_pos,
            snap.dialog_size,
            window_size,
            PainterMsg::Studio,
        );
    }

    if snap.gradient_editor.is_some() || snap.color_picker.is_some() {
        let metrics = photon_painter_ui_kit::DialogMetrics::from_tokens(&tokens.raw);
        let avail = [window_size.width.max(200.0), window_size.height.max(160.0)];
        let [_, cap_h] = metrics.max_viewport_size(avail);
        let mut stacked = base;
        if let Some(editor) = snap.gradient_editor.as_ref() {
            let (ed_pos, ed_size) =
                if snap.color_picker.is_some() { (None, None) } else { (snap.dialog_pos, snap.dialog_size) };
            let max_card_h = ed_pos.map_or(cap_h, |pos| cap_h.min((avail[1] - pos[1] - 12.0).max(160.0)));
            stacked = modal_overlay(
                tokens,
                stacked,
                gradient_editor_dialog_card(tokens, editor, Some(max_card_h)).map(PainterMsg::Studio),
                ed_pos,
                ed_size,
                window_size,
            );
        }
        if let Some(picker) = snap.color_picker.as_ref() {
            let max_card_h = snap.dialog_pos.map_or(cap_h, |pos| cap_h.min((avail[1] - pos[1] - 12.0).max(120.0)));
            stacked = modal_overlay(
                tokens,
                stacked,
                color_picker_dialog_card(tokens, picker, snap.dialog_size.is_some(), Some(max_card_h))
                    .map(PainterMsg::Kit),
                snap.dialog_pos,
                snap.dialog_size,
                window_size,
            );
        }
        return stacked;
    }

    if let Some(levels) = snap.levels_dialog.as_ref() {
        let max_h = (window_size.height - 24.0).max(200.0);
        let card = levels_dialog_card(tokens, levels, Some(max_h), PainterMsg::LevelsDialog);
        return floating_tone_dialog_overlay(tokens, base, card, snap.dialog_pos, window_size);
    }

    if let Some(curves) = snap.curves_dialog.as_ref() {
        let max_h = (window_size.height - 24.0).max(200.0);
        let card = curves_dialog_card(tokens, curves, Some(max_h), PainterMsg::CurvesDialog);
        return floating_tone_dialog_overlay(tokens, base, card, snap.dialog_pos, window_size);
    }

    if let Some(size_dlg) = size_dlg_opt {
        let max_h = (window_size.height - 24.0).max(200.0);
        let card =
            super::size_dialog::size_dialog_card(tokens, size_dlg, max_h, |k| size_dlg.tr(k), PainterMsg::SizeDialog);
        return iced::widget::stack![
            base,
            photon_painter_ui_iced_kit::inspect_occluder(
                "dialog.size.backdrop",
                photon_painter_ui_iced_kit::InspectLayer::Modal,
                iced::widget::opaque(
                    iced::widget::container(
                        iced::widget::container(card).center_x(Length::Fill).center_y(Length::Fill)
                    )
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(move |_| iced::widget::container::Style {
                        background: Some(iced::Color::from_rgba(0.0, 0.0, 0.0, 0.45).into()),
                        ..Default::default()
                    }),
                ),
            ),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    }

    if let Some(model) = snap.ui_dialog.clone() {
        if snap.refine_controls.is_some() {
            use photon_painter_engine::IconId;
            let tools = [
                ("quick_select", IconId::Wand),
                ("edge_brush", IconId::LassoMagnetic),
                ("brush", IconId::Brush),
                ("lasso", IconId::Lasso),
                ("pan", IconId::Hand),
                ("zoom", IconId::ZoomIn),
            ];
            return dialog_model_panel(
                tokens,
                base,
                model,
                1,
                window_size,
                PainterMsg::Kit,
                snap.refine_image.as_ref().map(|image| image.thumbnail.clone()),
                &tools,
            );
        }
        if snap.color_range_active {
            return dialog_model_panel(
                tokens,
                base,
                model,
                1,
                window_size,
                PainterMsg::Kit,
                snap.color_range_thumbnail.clone(),
                &[],
            );
        }
        return dialog_model_overlay(
            tokens,
            base,
            model,
            1,
            snap.dialog_pos,
            snap.dialog_size,
            window_size,
            PainterMsg::Kit,
        );
    }

    if snap.system_dialog_open {
        let lock_shield: Element<'a, PainterMsg> = opaque(
            mouse_area(
                container(space()).width(Length::Fill).height(Length::Fill).style(move |_| tokens.backdrop_style()),
            )
            .on_press(PainterMsg::EngineWake)
            .on_right_press(PainterMsg::EngineWake),
        );
        return stack![base, lock_shield].width(Length::Fill).height(Length::Fill).into();
    }

    base
}

fn canvas_stage<'a>(tokens: ThemeTokens, snap: &'a PainterSnapshot, gpu: CanvasGpuView<'a>) -> Element<'a, PainterMsg> {
    let active_tool = snap.active_tool;
    let stage: Element<'a, PainterMsg> = match (&snap.active_doc, &snap.overview_handle) {
        (Some(doc), Some(handle)) => {
            let handle_clone = handle.clone();
            let doc_owned = doc.clone();
            let sel_outline = snap.show_selection_edges.then(|| snap.selection_outline.clone()).flatten();
            let sel_offset_uv = snap.selection_offset_uv;
            let sel_edges_uv = if let Some(image) = snap.refine_image.as_ref() {
                image.edges.clone()
            } else if snap.show_selection_edges
                && snap.quick_mask_tiles.is_none()
                && snap.active_tool != PainterTool::SelectionBrush
                && snap.refine_controls.is_none()
            {
                snap.selection_edges_uv.clone()
            } else {
                Default::default()
            };
            let quick_mask_overlay = snap
                .refine_image
                .as_ref()
                .and_then(|image| image.overlay.clone())
                .or_else(|| snap.color_range_overlay.clone());
            let quick_mask_tiles = snap
                .selection_tint
                .clone()
                .or_else(|| snap.object_tint.clone())
                .or_else(|| snap.quick_mask_tiles.clone());
            let clone_source_uv = snap.clone_source_uv;
            let transform_box = snap.transform_overlay.map(|t| t.overlay_uv).or_else(|| snap.move_transform_controls());
            let warp_overlay = snap.warp_overlay.clone();
            let brush_resize_anchor_stage = gpu.brush_resize_anchor_stage;
            let brush_resize_label = gpu.brush_resize_label;
            let brush_cursor = if let Some(refine) = snap.refine_controls.as_ref() {
                matches!(refine.tool.as_str(), "brush" | "edge_brush" | "quick_select").then_some(
                    photon_painter_ui_kit::BrushCursorSpec {
                        diameter_px: refine.brush_size,
                        angle_deg: 0.0,
                        roundness: 1.0,
                        is_square: false,
                    },
                )
            } else if gpu.cursor_override.is_some() && brush_resize_anchor_stage.is_none() {
                None
            } else {
                snap.brush_cursor
            };
            let symmetry_lines_uv = snap.symmetry_lines_uv.clone();
            let symmetry_center_uv = snap.symmetry_center_uv;
            let assistant_polylines_uv = snap.assistant_polylines_uv.clone();
            let assistant_handles_uv = snap.assistant_handles_uv.clone();
            let (pixel_grid, iso_grid) = (snap.pixel_grid, snap.iso_grid);
            let split_view = snap.split_view;
            let wrap_around = snap.wrap_around;
            let reference_images = snap.reference_images.clone();
            let stabilizer_tether = snap.stabilizer_tether;
            let show_rulers = snap.show_rulers;
            let show_guides = snap.show_guides || gpu.preview_guide.is_some();
            let mut guides = snap.guides.clone();
            if let Some(pg) = gpu.preview_guide {
                guides.push(pg);
            }
            let preview_rect_uv = gpu.preview_rect_uv;
            let crop_overlay_uv = gpu.crop_overlay_uv;
            let preview_rect_border_only = gpu.preview_rect_border_only;
            let preview_line_uv = gpu.preview_line_uv;
            let gradient_widget = gpu.gradient_widget.clone();
            let preview_poly_uv = gpu.preview_poly_uv;
            let vector_lines_uv = gpu.vector_lines_uv;
            let vector_handle_arms_uv = gpu.vector_handle_arms_uv;
            let vector_markers_uv = gpu.vector_markers_uv;
            let hovered_vector_lines_uv = gpu.hovered_vector_lines_uv;
            let mips = gpu.mip_levels;
            let tiles_map = gpu.tile_handles;
            let move_quads = gpu.move_quads;
            let above_quads = gpu.above_quads;
            let transform_quad = gpu.transform_quad;
            let inline_spec = snap.inline_text.clone();
            let inline_content = gpu.inline_text_content;
            let cursor_override = gpu.cursor_override;

            responsive(move |bounds| {
                let ov = StageOverlay {
                    selection_outline: sel_outline.clone(),
                    selection_edges_uv: sel_edges_uv.clone(),
                    selection_offset_uv: sel_offset_uv,
                    selection_phase: gpu.selection_phase,
                    preview_rect_uv,
                    crop_overlay_uv,
                    preview_rect_border_only,
                    preview_line_uv,
                    gradient_widget: gradient_widget.clone(),
                    preview_poly_uv: preview_poly_uv.clone(),
                    preview_poly_dashed: gpu.preview_poly_dashed,
                    vector_lines_uv: vector_lines_uv.clone(),
                    vector_handle_arms_uv: vector_handle_arms_uv.clone(),
                    vector_markers_uv: vector_markers_uv.clone(),
                    hovered_vector_lines_uv: hovered_vector_lines_uv.clone(),
                    accent: Some(tokens.accent),
                    quick_mask_overlay: quick_mask_overlay.clone(),
                    quick_mask_tiles: quick_mask_tiles.clone(),
                    clone_source_uv,
                    transform_box,
                    warp_overlay: warp_overlay.clone(),
                    brush_cursor,
                    brush_resize_anchor_stage,
                    brush_resize_label: brush_resize_label.clone(),
                    symmetry_lines_uv: symmetry_lines_uv.clone(),
                    symmetry_center_uv,
                    assistant_polylines_uv: assistant_polylines_uv.clone(),
                    assistant_handles_uv: assistant_handles_uv.clone(),
                    pixel_grid,
                    iso_grid,
                    wrap_around,
                    reference_images: reference_images.clone(),
                    stabilizer_tether,
                    show_rulers,
                    show_guides,
                    guides: guides.clone(),
                    doc_width: doc_owned.width,
                    doc_height: doc_owned.height,
                };
                let interaction = cursor_override.unwrap_or_else(|| cursor_interaction(active_tool));
                let pane_bounds = if split_view.enabled {
                    if split_view.horizontal {
                        Size::new(bounds.width, ((bounds.height - 1.0) * 0.5).max(1.0))
                    } else {
                        Size::new(((bounds.width - 1.0) * 0.5).max(1.0), bounds.height)
                    }
                } else {
                    bounds
                };
                let stage_el = render_pixel_stage(
                    &doc_owned,
                    interaction,
                    &handle_clone,
                    Some(ov),
                    mips,
                    tiles_map,
                    move_quads.clone(),
                    above_quads.clone(),
                    transform_quad.clone(),
                    pane_bounds,
                    PainterMsg::StagePointer,
                );
                let primary: Element<'_, PainterMsg> = if let Some(spec) = inline_spec.as_ref() {
                    let [px, py] = project_doc_to_stage_clamped(&doc_owned, spec.origin_doc, pane_bounds);
                    let card = inline_text_editor_card(
                        tokens,
                        spec,
                        inline_content,
                        PainterMsg::InlineTextAction,
                        PainterMsg::InlineTextCommit,
                        PainterMsg::InlineTextCancel,
                    );
                    stack![stage_el, pin(card).x(px).y(py)].width(Length::Fill).height(Length::Fill).into()
                } else {
                    stage_el
                };
                if split_view.enabled {
                    let mut secondary_doc = doc_owned.clone();
                    secondary_doc.zoom_override = split_view.zoom;
                    secondary_doc.pan = split_view.pan;
                    secondary_doc.view_rotation_deg = split_view.rotation_deg;
                    secondary_doc.view_rotation_rad = split_view.rotation_deg.to_radians();
                    let secondary = render_pixel_stage(
                        &secondary_doc,
                        mouse::Interaction::Grab,
                        &handle_clone,
                        None,
                        mips,
                        tiles_map,
                        move_quads.clone(),
                        above_quads.clone(),
                        transform_quad.clone(),
                        pane_bounds,
                        PainterMsg::SplitStagePointer,
                    );
                    let p_box = container(primary).width(Length::Fill).height(Length::Fill).clip(true);
                    let s_box = container(secondary).width(Length::Fill).height(Length::Fill).clip(true);
                    if split_view.horizontal {
                        column![p_box, divider(tokens), s_box].width(Length::Fill).height(Length::Fill).into()
                    } else {
                        row![p_box, v_divider(tokens), s_box].width(Length::Fill).height(Length::Fill).into()
                    }
                } else {
                    primary
                }
            })
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        }
        (Some(doc), None) => {
            let summary = format!("{}  ({} × {} px · {})", doc.title, doc.width, doc.height, doc.active_layer_name);
            container(text(summary).size(tokens.raw.font_size_md).color(tokens.text_muted)).center(Length::Fill).into()
        }
        _ => space().width(Length::Fill).height(Length::Fill).into(),
    };

    let bg = iced::Color::from_rgba8(
        tokens.raw.canvas_backdrop.r,
        tokens.raw.canvas_backdrop.g,
        tokens.raw.canvas_backdrop.b,
        tokens.raw.canvas_backdrop.a as f32 / 255.0,
    );

    let footer_hint = snap.active_doc.as_ref().map_or_else(String::new, |doc| {
        let zoom_pct = doc.zoom_override.map_or_else(|| snap.fit_label.clone(), |z| format!("{:.0}%", z * 100.0));
        let rot = if doc.view_rotation_deg.abs() > 0.05 {
            format!("  ·  {:.1}°", doc.view_rotation_deg)
        } else {
            String::new()
        };
        let mir = if doc.view_mirror_h { format!("  ·  {}", snap.mirrored_label) } else { String::new() };
        let layer_unit = if doc.layer_count == 1 { &snap.layer_unit_singular_label } else { &snap.layers_unit_label };
        format!(
            "{}  ·  {} × {} px ({} {})  ·  {} {zoom_pct}{rot}{mir}",
            doc.title, doc.width, doc.height, doc.layer_count, layer_unit, snap.zoom_prefix_label
        )
    });

    let canvas_box = container(stage)
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(move |_| container::Style { background: Some(Background::Color(bg)), ..container::Style::default() });

    if snap.canvas_only {
        return canvas_box.into();
    }

    let info_bar = container(
        row![
            text(footer_hint).size(11.0).color(tokens.text_muted),
            space::horizontal(),
            text(snap.options_bar.active_tool_label.clone()).size(11.0).color(tokens.accent),
        ]
        .align_y(Alignment::Center),
    )
    .padding([4, 10])
    .width(Length::Fill)
    .style(move |_| tokens.toolbar_style());

    column![canvas_box, divider(tokens), info_bar].width(Length::Fill).height(Length::Fill).into()
}

#[allow(clippy::too_many_arguments)]
fn render_pixel_stage<'a>(
    doc: &ActiveDocSummary,
    interaction: mouse::Interaction,
    overview: &iced::widget::image::Handle,
    overlay: Option<StageOverlay>,
    mip_levels: Option<&[MipLevel]>,
    tile_handles: Option<&TileHandleMap>,
    move_quads: Vec<StageLayerQuad>,
    above_quads: Vec<StageLayerQuad>,
    transform_quad: Option<StageTransformQuad>,
    bounds: Size,
    on_pointer: fn(StagePointerEvent) -> PainterMsg,
) -> Element<'a, PainterMsg> {
    let w = doc.width.max(1) as f32;
    let h = doc.height.max(1) as f32;
    let pad_w = (bounds.width - 32.0).max(64.0);
    let pad_h = (bounds.height - 32.0).max(64.0);
    let fit_zoom = (pad_w / w).min(pad_h / h).min(4.0);
    let zoom = doc.zoom_override.unwrap_or(fit_zoom).max(0.05);

    let draw_w = w * zoom;
    let draw_h = h * zoom;
    let img_x = (bounds.width - draw_w) * 0.5 + doc.pan[0];
    let img_y = (bounds.height - draw_h) * 0.5 + doc.pan[1];
    let img_cx = img_x + draw_w * 0.5;
    let img_cy = img_y + draw_h * 0.5;
    let rad = doc.view_rotation_rad;
    let (sin, cos) = rad.sin_cos();

    let mut tiles = Vec::new();
    if let Some(tile_map) = tile_handles.filter(|map| !map.is_empty()) {
        let mips = mip_levels.unwrap_or_default();
        let lod = choose_lod(zoom, mips.len() + 1);
        let (lw, lh) =
            mips.iter().find(|mip| mip.level == lod).map_or((w, h), |mip| (mip.width as f32, mip.height as f32));
        for (&(_, tx, ty), (cw, ch, handle)) in tile_map.range((lod, 0, 0)..=(lod, u32::MAX, u32::MAX)) {
            let u0 = (tx * crate::gpu_cache::GPU_TILE_PX) as f32 / lw;
            let v0 = (ty * crate::gpu_cache::GPU_TILE_PX) as f32 / lh;
            let uw = *cw as f32 / lw;
            let vh = *ch as f32 / lh;
            let u0 = if doc.view_mirror_h { 1.0 - u0 - uw } else { u0 };
            let tw = draw_w * uw;
            let th = draw_h * vh;
            let local_cx = (u0 + uw * 0.5 - 0.5) * draw_w;
            let local_cy = (v0 + vh * 0.5 - 0.5) * draw_h;
            let tile_x = img_cx + local_cx * cos - local_cy * sin - tw * 0.5;
            let tile_y = img_cy + local_cx * sin + local_cy * cos - th * 0.5;
            let radius = tw.hypot(th) * 0.5;
            let center_x = tile_x + tw * 0.5;
            let center_y = tile_y + th * 0.5;
            if center_x - radius > bounds.width
                || center_y - radius > bounds.height
                || center_x + radius < 0.0
                || center_y + radius < 0.0
            {
                continue;
            }
            tiles.push(TileQuad { handle: handle.clone(), rel_x: tile_x, rel_y: tile_y, width: tw, height: th });
        }
    }

    let stage = ImageStage {
        overview: overview.clone(),
        draw_w,
        draw_h,
        pan: doc.pan,
        rad,
        mirror_h: doc.view_mirror_h,
        tiles,
        move_quads,
        above_quads,
        split_view: None,
    };
    photon_painter_ui_iced_kit::inspect_target(
        photon_painter_ui_iced_kit::InspectMeta::new("canvas.stage", "canvas"),
        InteractiveImageStage {
            stage,
            doc_width: doc.width,
            doc_height: doc.height,
            interaction,
            overlay,
            transform_quad,
            on_pointer: Box::new(on_pointer),
        },
    )
}

fn project_doc_to_stage_clamped(doc: &ActiveDocSummary, origin_doc: [f64; 2], bounds: Size) -> [f32; 2] {
    let w = doc.width.max(1) as f32;
    let h = doc.height.max(1) as f32;
    let pad_w = (bounds.width - 32.0).max(64.0);
    let pad_h = (bounds.height - 32.0).max(64.0);
    let fit_zoom = (pad_w / w).min(pad_h / h).min(4.0);
    let zoom = doc.zoom_override.unwrap_or(fit_zoom).max(0.05);
    let draw_w = w * zoom;
    let draw_h = h * zoom;
    let img_cx = (bounds.width - draw_w) * 0.5 + doc.pan[0] + draw_w * 0.5;
    let img_cy = (bounds.height - draw_h) * 0.5 + doc.pan[1] + draw_h * 0.5;
    let (sin, cos) = doc.view_rotation_rad.sin_cos();
    let u_raw = origin_doc[0] as f32 / w;
    let u = if doc.view_mirror_h { 1.0 - u_raw } else { u_raw };
    let local_x = (u - 0.5) * draw_w;
    let local_y = (origin_doc[1] as f32 / h - 0.5) * draw_h;
    let sx = img_cx + local_x * cos - local_y * sin;
    let sy = img_cy + local_x * sin + local_y * cos;
    let max_x = (bounds.width - 312.0).max(8.0);
    let max_y = (bounds.height - 152.0).max(8.0);
    [sx.clamp(8.0, max_x), sy.clamp(8.0, max_y)]
}

fn cursor_interaction(tool: PainterTool) -> mouse::Interaction {
    match tool {
        PainterTool::Hand => mouse::Interaction::Grab,
        PainterTool::Brush
        | PainterTool::VectorBrush
        | PainterTool::Eraser
        | PainterTool::FillBucket
        | PainterTool::OutlineFill
        | PainterTool::Eyedropper
        | PainterTool::SpotHealing
        | PainterTool::CloneStamp
        | PainterTool::Blur
        | PainterTool::Dodge
        | PainterTool::Gradient
        | PainterTool::MarqueeRect
        | PainterTool::Lasso
        | PainterTool::QuickSelect
        | PainterTool::SelectionBrush
        | PainterTool::Crop
        | PainterTool::Pen
        | PainterTool::CurvaturePen
        | PainterTool::Width
        | PainterTool::AddAnchor
        | PainterTool::DeleteAnchor
        | PainterTool::ConvertPoint
        | PainterTool::Shape => mouse::Interaction::Crosshair,
        PainterTool::Type => mouse::Interaction::Text,
        PainterTool::Zoom => mouse::Interaction::ZoomIn,
        PainterTool::Move => mouse::Interaction::Move,
        PainterTool::PathSelect | PainterTool::DirectSelect | PainterTool::Blend | PainterTool::RotateView => {
            mouse::Interaction::Idle
        }
    }
}

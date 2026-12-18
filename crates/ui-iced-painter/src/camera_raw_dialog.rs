//! `L6` Camera Raw / Raw Develop Studio dialog wiring (`CanvasStudioDialog` + `StudioDialogGpuCache`).
//!
//! Renders the 5-region modal workspace with Left Presets + Local Masks panel, Top Mask Brush /
//! White Balance toolbar, Center GPU tiled stage with Split Before/After & Mask Overlay, and
//! Right Live RGB Histogram + Accordion controls (`Light`, `Color`, `Tone Curve`, `Detail`, `Effects`).

use iced::widget::{Column, button, center, column, container, row, space, text};
use iced::{Alignment, Element, Length, Point, Size, Task, keyboard, mouse};
use photon_painter_engine::painter::camera_raw::{CameraRawPreset, LocalMaskKind, render_local_mask_tile_rgba8};
use photon_painter_engine::painter::camera_raw_session::CameraRawTool;
use photon_painter_engine::{
    ButtonVariant, CommandInvocation, DIRTY_TILE_SIZE, IconId, PainterState, PixelRect, StudioViewMode, UiState,
};
use photon_painter_ui_iced_kit::{
    InteractiveImageStage, RectPx, StageOverlay, StagePointerEvent, StagePointerKind, StudioDialogEvent,
    StudioDialogSlots, StudioHistogramData, ThemeTokens, canvas_studio_dialog_overlay, kit::divider,
    pill::vector_icon_widget, studio_histogram_widget,
};
use photon_painter_ui_kit::{BrushCursorSpec, ButtonSize, StudioDialogViewModel};

use crate::PainterApp;
use crate::components::workspace::PainterMsg;
use crate::studio_dialog_cache::StudioDialogGpuCache;

/// Local mask row rendered in Camera Raw's Left Sidebar panel.
#[derive(Clone, Debug)]
pub(crate) struct CameraRawMaskRow {
    pub id: u64,
    pub name: String,
    pub enabled: bool,
    pub active: bool,
}

/// Localized labels for Camera Raw's Left Sidebar panel (Presets + Local Masks).
#[derive(Clone, Debug)]
pub(crate) struct CameraRawPanelLabels {
    pub presets_title: String,
    pub masks_title: String,
    pub add_brush: String,
    pub add_linear: String,
    pub add_radial: String,
}

/// Actions emitted by Camera Raw's custom Left Sidebar panel.
#[derive(Clone, Debug)]
pub enum CameraRawPanelAction {
    ApplyPreset(String),
    AddMask(String),
    SelectMask(u64),
    ToggleMask(u64),
    InvertMask(u64),
    RemoveMask(u64),
}

/// Active `L6` UI & GPU state for Camera Raw Studio.
pub(crate) struct CameraRawUiState {
    pub gpu_cache: StudioDialogGpuCache,
    pub vm: StudioDialogViewModel,
    pub histogram: StudioHistogramData,
    pub presets: Vec<(String, String)>,
    pub active_preset_id: Option<String>,
    pub masks: Vec<CameraRawMaskRow>,
    pub labels: CameraRawPanelLabels,
    pub doc_id: u64,
    pub layer_id: u64,
    pub active_tool: CameraRawTool,
    pub brush_size: f64,
    pub view_mode: StudioViewMode,
    pub split_ratio: f32,
    pub live_preview: bool,
    pub peek_before: bool,
    pub session_rev: u64,
    pub dragging: bool,
    pub panning: bool,
    pub last_stage_pt: Option<Point>,
    pub last_stage_size: Size,
}

impl CameraRawUiState {
    fn effective_view_mode(&self) -> StudioViewMode {
        if self.peek_before || !self.live_preview { StudioViewMode::Before } else { self.view_mode }
    }

    fn sync_active_mask_tiles(
        &mut self,
        mask: Option<&photon_painter_engine::painter::camera_raw::CameraRawMask>,
        dirty: PixelRect,
    ) {
        let Some(m) = mask else {
            return;
        };
        let bounds = PixelRect::new(0, 0, m.width as i32, m.height as i32);
        let clipped = dirty.intersect(&bounds);
        if clipped.is_empty() {
            return;
        }
        let ts = DIRTY_TILE_SIZE as i32;
        let tx0 = clipped.x0 / ts;
        let ty0 = clipped.y0 / ts;
        let tx1 = (clipped.x1 - 1) / ts;
        let ty1 = (clipped.y1 - 1) / ts;
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                match render_local_mask_tile_rgba8(m, tx, ty, DIRTY_TILE_SIZE) {
                    Some((tw, th, rgba)) => self.gpu_cache.patch_mask_tile(tx, ty, tw, th, rgba),
                    None => self.gpu_cache.remove_mask_tile(tx, ty),
                }
            }
        }
    }
}

/// Renders the 5-region Camera Raw Studio modal overlay over `underlay`.
pub(crate) fn view_camera_raw_overlay<'a>(
    tokens: ThemeTokens,
    raw: &'a CameraRawUiState,
    window_size: Size,
    underlay: Element<'a, PainterMsg>,
) -> Element<'a, PainterMsg> {
    let stage_size = if raw.last_stage_size.width > 16.0 && raw.last_stage_size.height > 16.0 {
        raw.last_stage_size
    } else {
        Size::new((window_size.width - 500.0).max(240.0), (window_size.height - 140.0).max(180.0))
    };

    let frame = raw.gpu_cache.build_stage_frame(stage_size, raw.effective_view_mode(), raw.split_ratio, 0.55);

    let interaction = match raw.active_tool {
        CameraRawTool::Hand => {
            if raw.panning {
                mouse::Interaction::Grabbing
            } else {
                mouse::Interaction::Grab
            }
        }
        CameraRawTool::Zoom => mouse::Interaction::ZoomIn,
        CameraRawTool::WhiteBalance | CameraRawTool::MaskBrushAdd | CameraRawTool::MaskBrushSub => {
            mouse::Interaction::Crosshair
        }
        CameraRawTool::Adjust => mouse::Interaction::Idle,
    };

    let brush_cursor =
        matches!(raw.active_tool, CameraRawTool::MaskBrushAdd | CameraRawTool::MaskBrushSub).then(|| {
            let diameter_px = ((raw.brush_size as f32) * raw.gpu_cache.zoom).clamp(4.0, 4000.0);
            BrushCursorSpec { diameter_px, roundness: 1.0, angle_deg: 0.0, is_square: false }
        });
    let overlay = brush_cursor.map(|bc| StageOverlay { brush_cursor: Some(bc), ..StageOverlay::default() });

    let stage: Element<'a, PainterMsg> = InteractiveImageStage {
        stage: frame.stage,
        doc_width: frame.doc_width,
        doc_height: frame.doc_height,
        interaction,
        overlay,
        transform_quad: None,
        on_pointer: Box::new(PainterMsg::CameraRawStagePointer),
    }
    .into();

    let left_panel = build_left_panel(tokens, raw);
    let right_header = studio_histogram_widget(tokens, raw.histogram.clone(), 74.0);

    canvas_studio_dialog_overlay(
        tokens,
        &raw.vm,
        window_size,
        underlay,
        StudioDialogSlots { stage, left_panel: Some(left_panel), right_header: Some(right_header) },
        PainterMsg::CameraRawDialog,
    )
}

fn build_left_panel<'a>(tokens: ThemeTokens, raw: &'a CameraRawUiState) -> Element<'a, PainterMsg> {
    let mut preset_col = Column::new().spacing(3).width(Length::Fill);
    preset_col =
        preset_col.push(text(raw.labels.presets_title.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted));
    for (id, label) in &raw.presets {
        let pid = id.clone();
        let is_active = raw.active_preset_id.as_deref() == Some(id.as_str());
        let pad = ButtonSize::Compact.padding();
        preset_col = preset_col.push(
            button(
                container(
                    text(label.clone()).size(ButtonSize::Compact.font_size(&tokens.raw)).wrapping(text::Wrapping::None),
                )
                .width(Length::Fill)
                .height(Length::Fill)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fixed(ButtonSize::Compact.min_height()))
            .padding([0, pad[0] as u16])
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, is_active))
            .on_press(PainterMsg::CameraRawPanel(CameraRawPanelAction::ApplyPreset(pid))),
        );
    }

    let add_btn = |label: String, kind: &'static str| -> Element<'a, PainterMsg> {
        button(
            container(text(label).size(10.5).wrapping(text::Wrapping::None))
                .width(Length::Fill)
                .height(Length::Fill)
                .clip(true)
                .align_x(Alignment::Center)
                .align_y(Alignment::Center),
        )
        .width(Length::FillPortion(1))
        .height(Length::Fixed(22.0))
        .padding([0, 3])
        .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, false))
        .on_press(PainterMsg::CameraRawPanel(CameraRawPanelAction::AddMask(kind.to_string())))
        .into()
    };

    let mut mask_col = Column::new().spacing(4).width(Length::Fill);
    mask_col = mask_col
        .push(text(raw.labels.masks_title.clone()).size(tokens.raw.font_size_sm).color(tokens.text_muted))
        .push(
            row![
                add_btn(raw.labels.add_brush.clone(), "brush"),
                add_btn(raw.labels.add_linear.clone(), "linear"),
                add_btn(raw.labels.add_radial.clone(), "radial"),
            ]
            .spacing(3)
            .width(Length::Fill),
        );

    for m in &raw.masks {
        let mid = m.id;
        let vis_icon = if m.enabled { IconId::Eye } else { IconId::EyeOff };
        let fg = if m.enabled { tokens.text } else { tokens.text_muted };
        let row_el = row![
            button(center(vector_icon_widget(vis_icon, 12.0, fg)))
                .width(Length::Fixed(22.0))
                .height(Length::Fixed(22.0))
                .padding(0)
                .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
                .on_press(PainterMsg::CameraRawPanel(CameraRawPanelAction::ToggleMask(mid))),
            button(
                container(text(m.name.clone()).size(tokens.raw.font_size_sm).color(fg).wrapping(text::Wrapping::None))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fixed(22.0))
            .padding([0, 4])
            .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, m.active))
            .on_press(PainterMsg::CameraRawPanel(CameraRawPanelAction::SelectMask(mid))),
            button(center(vector_icon_widget(IconId::Swap, 12.0, tokens.text_muted)))
                .width(Length::Fixed(22.0))
                .height(Length::Fixed(22.0))
                .padding(0)
                .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
                .on_press(PainterMsg::CameraRawPanel(CameraRawPanelAction::InvertMask(mid))),
            button(center(vector_icon_widget(IconId::Trash, 12.0, tokens.text_muted)))
                .width(Length::Fixed(22.0))
                .height(Length::Fixed(22.0))
                .padding(0)
                .style(move |_, st| tokens.button_style(st, ButtonVariant::Ghost, false))
                .on_press(PainterMsg::CameraRawPanel(CameraRawPanelAction::RemoveMask(mid))),
        ]
        .spacing(2)
        .align_y(Alignment::Center)
        .width(Length::Fill);
        mask_col = mask_col.push(row_el);
    }

    column![preset_col, divider(tokens), mask_col, space::vertical()].spacing(8).width(Length::Fill).into()
}

fn histogram_data_from(h: &photon_painter_engine::RgbHistogram256) -> StudioHistogramData {
    let to_arr = |src: &[u32]| -> [u32; 256] {
        let mut out = [0u32; 256];
        let n = src.len().min(256);
        out[..n].copy_from_slice(&src[..n]);
        out
    };
    StudioHistogramData {
        red: to_arr(&h.bins_r),
        green: to_arr(&h.bins_g),
        blue: to_arr(&h.bins_b),
        luma: to_arr(&h.bins_luma),
    }
}

impl PainterApp {
    pub(crate) fn sync_camera_raw_ui_from_session(&mut self) {
        let Ok(guard) = self.session.lock() else {
            return;
        };
        let Ok(ps) = guard.slot::<PainterState>() else {
            return;
        };
        let Ok(ui) = guard.slot::<UiState>() else {
            return;
        };
        let Some(sess) = ps.active_camera_raw.as_ref() else {
            if let Some(mut old) = self.camera_raw_ui.take() {
                old.gpu_cache.clear();
            }
            return;
        };
        let st = sess.to_studio_dialog_state();
        let vm = StudioDialogViewModel::from_state(&st, &ui.i18n, ui.locale);
        let histogram = histogram_data_from(&sess.histogram);
        let presets: Vec<(String, String)> =
            CameraRawPreset::ALL.iter().map(|p| (p.id().to_string(), ui.i18n.tr(ui.locale, p.label_key()))).collect();
        let masks: Vec<CameraRawMaskRow> = sess
            .masks
            .iter()
            .map(|m| CameraRawMaskRow {
                id: m.id,
                name: m.name.clone(),
                enabled: m.enabled,
                active: sess.active_mask_id == Some(m.id),
            })
            .collect();
        let labels = CameraRawPanelLabels {
            presets_title: ui.i18n.tr(ui.locale, "painter.camera_raw.presets"),
            masks_title: ui.i18n.tr(ui.locale, "painter.camera_raw.masks"),
            add_brush: ui.i18n.tr(ui.locale, "painter.camera_raw.add_brush"),
            add_linear: ui.i18n.tr(ui.locale, "painter.camera_raw.add_linear"),
            add_radial: ui.i18n.tr(ui.locale, "painter.camera_raw.add_radial"),
        };

        let same = self.camera_raw_ui.as_ref().is_some_and(|r| r.doc_id == sess.doc_id && r.layer_id == sess.layer_id);

        if let Some(existing) = self.camera_raw_ui.as_mut().filter(|_| same) {
            let needs_gpu_sync = existing.session_rev != sess.revision;
            existing.vm = vm;
            existing.histogram = histogram;
            existing.presets = presets;
            existing.active_preset_id = sess.active_preset_id.clone();
            existing.masks = masks;
            existing.labels = labels;
            existing.active_tool = sess.active_tool;
            existing.brush_size = sess.brush_size;
            existing.view_mode = sess.view_mode;
            existing.split_ratio = sess.split_ratio;
            existing.live_preview = sess.live_preview;
            if needs_gpu_sync {
                let full = RectPx::new(0, 0, sess.doc_width as i32, sess.doc_height as i32);
                let _ = existing.gpu_cache.patch_after_dirty_rect(&sess.preview_rgba, full);
                existing.sync_active_mask_tiles(sess.active_mask(), sess.full_rect());
                existing.session_rev = sess.revision;
            }
            return;
        }

        let mut gpu_cache = StudioDialogGpuCache::from_rgba8(sess.doc_width, sess.doc_height, &sess.source_rgba);
        let est_stage =
            Size::new((self.window_size.width - 500.0).max(240.0), (self.window_size.height - 140.0).max(180.0));
        gpu_cache.zoom_to_fit(est_stage);
        let mut vm_init = vm;
        vm_init.zoom_pct = (gpu_cache.zoom * 100.0).clamp(5.0, 3200.0);
        let mut created = CameraRawUiState {
            gpu_cache,
            vm: vm_init,
            histogram,
            presets,
            active_preset_id: sess.active_preset_id.clone(),
            masks,
            labels,
            doc_id: sess.doc_id,
            layer_id: sess.layer_id,
            active_tool: sess.active_tool,
            brush_size: sess.brush_size,
            view_mode: sess.view_mode,
            split_ratio: sess.split_ratio,
            live_preview: sess.live_preview,
            peek_before: false,
            session_rev: sess.revision,
            dragging: false,
            panning: false,
            last_stage_pt: None,
            last_stage_size: est_stage,
        };
        if !sess.params.is_identity() || sess.masks.iter().any(|m| m.enabled) {
            let full = RectPx::new(0, 0, sess.doc_width as i32, sess.doc_height as i32);
            let _ = created.gpu_cache.patch_after_dirty_rect(&sess.preview_rgba, full);
            created.sync_active_mask_tiles(sess.active_mask(), sess.full_rect());
        }
        self.camera_raw_ui = Some(created);
    }

    fn refresh_camera_raw_ui_only(&mut self, patch_rect: Option<PixelRect>) {
        let Some(raw) = self.camera_raw_ui.as_mut() else {
            return;
        };
        let Ok(guard) = self.session.lock() else {
            return;
        };
        if let (Ok(ps), Ok(ui)) = (guard.slot::<PainterState>(), guard.slot::<UiState>())
            && let Some(sess) = ps.active_camera_raw.as_ref()
        {
            if let Some(dirty) = patch_rect {
                let r = RectPx::new(dirty.x0, dirty.y0, dirty.x1, dirty.y1);
                let _ = raw.gpu_cache.patch_after_dirty_rect(&sess.preview_rgba, r);
                raw.sync_active_mask_tiles(sess.active_mask(), dirty);
            }
            let mut st = sess.to_studio_dialog_state();
            st.zoom_pct = (raw.gpu_cache.zoom * 100.0).clamp(5.0, 3200.0);
            raw.vm = StudioDialogViewModel::from_state(&st, &ui.i18n, ui.locale);
            raw.histogram = histogram_data_from(&sess.histogram);
            raw.masks = sess
                .masks
                .iter()
                .map(|m| CameraRawMaskRow {
                    id: m.id,
                    name: m.name.clone(),
                    enabled: m.enabled,
                    active: sess.active_mask_id == Some(m.id),
                })
                .collect();
            raw.active_preset_id = sess.active_preset_id.clone();
            raw.active_tool = sess.active_tool;
            raw.brush_size = sess.brush_size;
            raw.view_mode = sess.view_mode;
            raw.split_ratio = sess.split_ratio;
            raw.live_preview = sess.live_preview;
            raw.session_rev = sess.revision;
        }
    }

    pub(crate) fn handle_camera_raw_event(&mut self, ev: StudioDialogEvent) -> Task<PainterMsg> {
        let mut dirty: Option<PixelRect> = None;
        match ev {
            StudioDialogEvent::Close | StudioDialogEvent::Cancel => {
                if let Some(mut raw) = self.camera_raw_ui.take() {
                    raw.gpu_cache.clear();
                }
                self.exec(
                    "camera_raw.cancel",
                    CommandInvocation::new("painter.filter.cameraRaw.cancel", serde_json::json!({})),
                );
                return Task::none();
            }
            StudioDialogEvent::Apply => {
                if let Some(mut raw) = self.camera_raw_ui.take() {
                    raw.gpu_cache.clear();
                }
                self.exec(
                    "camera_raw.apply",
                    CommandInvocation::new("painter.filter.cameraRaw.apply", serde_json::json!({})),
                );
                return Task::none();
            }
            StudioDialogEvent::Reset => {
                if let (Ok(mut guard), Some(raw)) = (self.session.lock(), self.camera_raw_ui.as_mut())
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_camera_raw.as_mut()
                {
                    sess.reset_all();
                    raw.gpu_cache.reset_to_before();
                }
            }
            StudioDialogEvent::Undo => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_camera_raw.as_mut()
                    && sess.undo()
                {
                    dirty = Some(sess.full_rect());
                }
            }
            StudioDialogEvent::Redo => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_camera_raw.as_mut()
                    && sess.redo()
                {
                    dirty = Some(sess.full_rect());
                }
            }
            StudioDialogEvent::FieldChanged(key, val) => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_camera_raw.as_mut()
                    && sess.apply_field_value(&key, &val)
                {
                    dirty = Some(sess.full_rect());
                }
            }
            StudioDialogEvent::SetViewMode(mode) => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_camera_raw.as_mut()
                {
                    sess.view_mode = mode;
                }
            }
            StudioDialogEvent::TogglePreview(enabled) => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_camera_raw.as_mut()
                {
                    sess.live_preview = enabled;
                }
            }
            StudioDialogEvent::ToggleLeftSidebar => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_camera_raw.as_mut()
                {
                    sess.left_collapsed = !sess.left_collapsed;
                }
            }
            StudioDialogEvent::ToggleRightSidebar => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_camera_raw.as_mut()
                {
                    sess.right_collapsed = !sess.right_collapsed;
                }
            }
            StudioDialogEvent::ToggleMaximize => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_camera_raw.as_mut()
                {
                    sess.maximized = !sess.maximized;
                }
            }
            StudioDialogEvent::ToggleSection(sec_id) => {
                if let Some(raw) = self.camera_raw_ui.as_mut()
                    && let Some(sec) = raw.vm.sections.iter_mut().find(|s| s.id == sec_id)
                {
                    sec.expanded = !sec.expanded;
                }
                return Task::none();
            }
            StudioDialogEvent::ZoomStep(factor) => {
                if let Some(raw) = self.camera_raw_ui.as_mut() {
                    raw.gpu_cache.zoom = (raw.gpu_cache.zoom * factor).clamp(0.05, 32.0);
                }
            }
            StudioDialogEvent::ZoomFit => {
                if let Some(raw) = self.camera_raw_ui.as_mut() {
                    let sz = raw.last_stage_size;
                    raw.gpu_cache.zoom_to_fit(sz);
                }
            }
            StudioDialogEvent::SelectTool(_) => {}
        }
        self.refresh_camera_raw_ui_only(dirty);
        Task::none()
    }

    pub(crate) fn handle_camera_raw_panel_action(&mut self, action: CameraRawPanelAction) -> Task<PainterMsg> {
        let mut dirty: Option<PixelRect> = None;
        if let Ok(mut guard) = self.session.lock()
            && let Ok(ps) = guard.slot_mut::<PainterState>()
            && let Some(sess) = ps.active_camera_raw.as_mut()
        {
            match action {
                CameraRawPanelAction::ApplyPreset(id) => {
                    if let Some(preset) = CameraRawPreset::from_id(&id) {
                        sess.apply_preset(preset);
                        dirty = Some(sess.full_rect());
                    }
                }
                CameraRawPanelAction::AddMask(kind_str) => {
                    let kind = match kind_str.as_str() {
                        "linear" => LocalMaskKind::LinearGradient { p0_uv: [0.5, 0.0], p1_uv: [0.5, 0.65] },
                        "radial" => LocalMaskKind::RadialGradient {
                            center_uv: [0.5, 0.5],
                            radius_uv: [0.35, 0.35],
                            feather: 0.5,
                        },
                        _ => LocalMaskKind::Brush,
                    };
                    let _ = sess.add_mask(kind, None);
                    if kind_str == "brush" {
                        sess.active_tool = CameraRawTool::MaskBrushAdd;
                    }
                    dirty = Some(sess.full_rect());
                }
                CameraRawPanelAction::SelectMask(id) => {
                    sess.active_mask_id = Some(id);
                    dirty = Some(sess.full_rect());
                }
                CameraRawPanelAction::ToggleMask(id) => {
                    if sess.toggle_mask(id) {
                        dirty = Some(sess.full_rect());
                    }
                }
                CameraRawPanelAction::InvertMask(id) => {
                    if sess.invert_mask(id) {
                        dirty = Some(sess.full_rect());
                    }
                }
                CameraRawPanelAction::RemoveMask(id) => {
                    if sess.remove_mask(id) {
                        dirty = Some(sess.full_rect());
                    }
                }
            }
        }
        self.refresh_camera_raw_ui_only(dirty);
        Task::none()
    }

    pub(crate) fn handle_camera_raw_stage_pointer(&mut self, ev: StagePointerEvent) -> Task<PainterMsg> {
        let Some(raw) = self.camera_raw_ui.as_mut() else {
            return Task::none();
        };
        raw.last_stage_size = ev.stage_size;

        let mut dirty: Option<PixelRect> = None;
        match ev.kind {
            StagePointerKind::SplitDividerDragged(ratio) => {
                raw.split_ratio = ratio;
                raw.vm.split_ratio = ratio;
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_camera_raw.as_mut()
                {
                    sess.split_ratio = ratio;
                }
            }
            StagePointerKind::Scrolled(delta) => {
                let dy = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => y,
                    mouse::ScrollDelta::Pixels { y, .. } => y / 24.0,
                };
                if dy.abs() > 1e-4 {
                    let factor = if dy > 0.0 { 1.15 } else { 1.0 / 1.15 };
                    raw.gpu_cache.zoom = (raw.gpu_cache.zoom * factor).clamp(0.05, 32.0);
                    raw.vm.zoom_pct = (raw.gpu_cache.zoom * 100.0).clamp(5.0, 3200.0);
                }
            }
            StagePointerKind::Pressed(btn) => {
                if btn == mouse::Button::Middle
                    || (btn == mouse::Button::Left && (self.space_held || raw.active_tool == CameraRawTool::Hand))
                {
                    raw.panning = true;
                    raw.last_stage_pt = Some(ev.stage_pos);
                } else if btn == mouse::Button::Left && raw.active_tool == CameraRawTool::Zoom {
                    let factor = if self.modifiers.alt() { 0.8 } else { 1.25 };
                    raw.gpu_cache.zoom = (raw.gpu_cache.zoom * factor).clamp(0.05, 32.0);
                    raw.vm.zoom_pct = (raw.gpu_cache.zoom * 100.0).clamp(5.0, 3200.0);
                } else if btn == mouse::Button::Left && raw.active_tool == CameraRawTool::WhiteBalance {
                    if let Ok(mut guard) = self.session.lock()
                        && let Ok(ps) = guard.slot_mut::<PainterState>()
                        && let Some(sess) = ps.active_camera_raw.as_mut()
                        && sess.pick_white_balance(ev.doc_pos[0].round() as i32, ev.doc_pos[1].round() as i32)
                    {
                        dirty = Some(sess.full_rect());
                    }
                } else if btn == mouse::Button::Left
                    && matches!(raw.active_tool, CameraRawTool::MaskBrushAdd | CameraRawTool::MaskBrushSub)
                {
                    raw.dragging = true;
                    let sub = raw.active_tool == CameraRawTool::MaskBrushSub || self.modifiers.alt();
                    if let Ok(mut guard) = self.session.lock()
                        && let Ok(ps) = guard.slot_mut::<PainterState>()
                        && let Some(sess) = ps.active_camera_raw.as_mut()
                    {
                        sess.push_undo();
                        let d = sess.paint_mask_dab(ev.doc_pos[0], ev.doc_pos[1], sub);
                        if !d.is_empty() {
                            dirty = Some(d);
                        }
                    }
                }
            }
            StagePointerKind::Moved => {
                if raw.panning {
                    if let Some(prev) = raw.last_stage_pt {
                        raw.gpu_cache.pan[0] += ev.stage_pos.x - prev.x;
                        raw.gpu_cache.pan[1] += ev.stage_pos.y - prev.y;
                    }
                    raw.last_stage_pt = Some(ev.stage_pos);
                } else if raw.dragging
                    && matches!(raw.active_tool, CameraRawTool::MaskBrushAdd | CameraRawTool::MaskBrushSub)
                {
                    let sub = raw.active_tool == CameraRawTool::MaskBrushSub || self.modifiers.alt();
                    if let Ok(mut guard) = self.session.lock()
                        && let Ok(ps) = guard.slot_mut::<PainterState>()
                        && let Some(sess) = ps.active_camera_raw.as_mut()
                    {
                        let d = sess.paint_mask_dab(ev.doc_pos[0], ev.doc_pos[1], sub);
                        if !d.is_empty() {
                            dirty = Some(d);
                        }
                    }
                }
            }
            StagePointerKind::Released(_) => {
                raw.panning = false;
                raw.dragging = false;
            }
            StagePointerKind::ScrollbarPan([dx, dy]) => {
                raw.gpu_cache.pan[0] += dx;
                raw.gpu_cache.pan[1] += dy;
            }
            StagePointerKind::TouchTransform { pan_dx, pan_dy, zoom_factor, .. } => {
                raw.gpu_cache.pan[0] += pan_dx;
                raw.gpu_cache.pan[1] += pan_dy;
                raw.gpu_cache.zoom = (raw.gpu_cache.zoom * zoom_factor).clamp(0.05, 32.0);
                raw.vm.zoom_pct = (raw.gpu_cache.zoom * 100.0).clamp(5.0, 3200.0);
            }
            StagePointerKind::TouchCancelStroke => {
                raw.dragging = false;
            }
        }
        if dirty.is_some() {
            self.refresh_camera_raw_ui_only(dirty);
        }
        Task::none()
    }

    pub(crate) fn try_camera_raw_key(&mut self, key: &keyboard::Key, modifiers: keyboard::Modifiers) -> bool {
        if self.camera_raw_ui.is_none() {
            return false;
        }
        match key {
            keyboard::Key::Named(keyboard::key::Named::Escape) => {
                let _ = self.handle_camera_raw_event(StudioDialogEvent::Cancel);
                return true;
            }
            keyboard::Key::Named(keyboard::key::Named::Enter) => {
                let _ = self.handle_camera_raw_event(StudioDialogEvent::Apply);
                return true;
            }
            keyboard::Key::Character(c) => {
                let lower = c.to_ascii_lowercase();
                if modifiers.command() {
                    if lower == "z" {
                        let ev = if modifiers.shift() { StudioDialogEvent::Redo } else { StudioDialogEvent::Undo };
                        let _ = self.handle_camera_raw_event(ev);
                        return true;
                    }
                    if lower == "y" {
                        let _ = self.handle_camera_raw_event(StudioDialogEvent::Redo);
                        return true;
                    }
                } else if !modifiers.alt() && lower == "\\" {
                    if let Some(raw) = self.camera_raw_ui.as_mut() {
                        raw.peek_before = true;
                    }
                    return true;
                }
            }
            _ => {}
        }
        true
    }

    pub(crate) fn try_camera_raw_key_release(&mut self, key: &keyboard::Key) -> bool {
        if let (Some(raw), keyboard::Key::Character(c)) = (self.camera_raw_ui.as_mut(), key)
            && c.as_str() == "\\"
        {
            raw.peek_before = false;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use iced::{Size, keyboard};
    use photon_painter_engine::{CommandInvocation, Locale, Session, StudioViewMode, UiThemeMode};
    use photon_painter_ui_iced_kit::{StudioDialogEvent, ThemeTokens};

    use super::{CameraRawPanelAction, view_camera_raw_overlay};
    use crate::PainterApp;

    #[test]
    fn camera_raw_studio_preset_mask_peek_and_view_render_cleanly() {
        let mut session = Session::painter();
        let _ = session.execute(CommandInvocation::new(
            "painter.doc.new",
            serde_json::json!({ "width": 128, "height": 128, "name": "CameraRawUiTest" }),
        ));
        let (mut app, _) = PainterApp::boot(Arc::new(Mutex::new(session)), 0, [1280.0, 800.0]);
        app.exec("test.open_raw", CommandInvocation::new("painter.filter.cameraRaw.open", serde_json::json!({})));
        assert!(app.camera_raw_ui.is_some());

        let _ = app.handle_camera_raw_panel_action(CameraRawPanelAction::ApplyPreset("vivid".into()));
        let _ = app.handle_camera_raw_panel_action(CameraRawPanelAction::AddMask("radial".into()));
        assert_eq!(app.camera_raw_ui.as_ref().map(|r| r.masks.len()), Some(1));

        assert!(app.try_camera_raw_key(&keyboard::Key::Character("\\".into()), keyboard::Modifiers::empty()));
        assert_eq!(app.camera_raw_ui.as_ref().map(|r| r.effective_view_mode()), Some(StudioViewMode::Before));
        assert!(app.try_camera_raw_key_release(&keyboard::Key::Character("\\".into())));
        assert_eq!(app.camera_raw_ui.as_ref().map(|r| r.effective_view_mode()), Some(StudioViewMode::Result));

        for locale in [Locale::En, Locale::Vi] {
            let loc_str = match locale {
                Locale::En => "en",
                Locale::Vi => "vi",
            };
            app.exec("test.locale", CommandInvocation::new("ui.locale.set", serde_json::json!({ "locale": loc_str })));
            for theme in [UiThemeMode::Dark, UiThemeMode::Light] {
                let tokens = ThemeTokens::from_mode(theme);
                if let Some(raw) = app.camera_raw_ui.as_ref() {
                    let underlay = iced::widget::space::horizontal().into();
                    let _el = view_camera_raw_overlay(tokens, raw, Size::new(640.0, 420.0), underlay);
                }
            }
        }

        let _ = app.handle_camera_raw_event(StudioDialogEvent::Cancel);
        assert!(app.camera_raw_ui.is_none());
    }
}

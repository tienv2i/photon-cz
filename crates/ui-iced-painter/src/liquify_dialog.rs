//! `L6` Liquify Studio interactive dialog wiring (`CanvasStudioDialog` + `StudioDialogGpuCache`).
//!
//! Runs brush strokes, freeze/thaw masks, pan/zoom, and Before/After split dragging on a
//! dedicated 60 fps hot-path that patches only touched `256×256` GPU tiles without ever calling
//! full `refresh_snapshot()`.

use std::time::Instant;

use iced::widget::{button, column, container, row, text};
use iced::{Alignment, Element, Length, Point, Size, Task, keyboard, mouse};
use photon_painter_engine::painter::liquify::{LiquifyTool, render_freeze_mask_tile_rgba8};
use photon_painter_engine::{
    ButtonVariant, CommandInvocation, DIRTY_TILE_SIZE, PainterState, PixelRect, StudioViewMode, UiState,
};
use photon_painter_ui_iced_kit::{
    InteractiveImageStage, RectPx, StageOverlay, StagePointerEvent, StagePointerKind, StudioDialogEvent,
    StudioDialogSlots, ThemeTokens, canvas_studio_dialog_overlay,
};
use photon_painter_ui_kit::{BrushCursorSpec, ButtonSize, StudioDialogViewModel};

use crate::PainterApp;
use crate::components::workspace::PainterMsg;
use crate::studio_dialog_cache::StudioDialogGpuCache;

/// Localized quick-action button labels pinned at the top of Liquify's right sidebar.
#[derive(Clone, Debug)]
pub(crate) struct LiquifyQuickLabels {
    pub restore_all: String,
    pub mask_all: String,
    pub mask_none: String,
    pub mask_invert: String,
}

/// Active `L6` UI & GPU state for the Liquify Studio modal workspace.
pub(crate) struct LiquifyUiState {
    pub gpu_cache: StudioDialogGpuCache,
    pub vm: StudioDialogViewModel,
    pub quick_labels: LiquifyQuickLabels,
    pub doc_id: u64,
    pub layer_id: u64,
    pub active_tool: LiquifyTool,
    pub brush_size: f64,
    pub mask_opacity: f32,
    pub view_mode: StudioViewMode,
    pub split_ratio: f32,
    pub live_preview: bool,
    pub peek_before: bool,
    pub session_rev: u64,
    pub dragging: bool,
    pub panning: bool,
    pub last_doc_pt: Option<[f64; 2]>,
    pub last_stage_pt: Option<Point>,
    pub last_at: Option<Instant>,
    pub last_stage_size: Size,
}

impl LiquifyUiState {
    fn sync_mask_tiles(&mut self, field: &photon_painter_engine::painter::liquify::LiquifyField, dirty: PixelRect) {
        let clipped = dirty.intersect(&field.bounds);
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
                match render_freeze_mask_tile_rgba8(field, tx, ty, DIRTY_TILE_SIZE) {
                    Some((tw, th, rgba)) => self.gpu_cache.patch_mask_tile(tx, ty, tw, th, rgba),
                    None => self.gpu_cache.remove_mask_tile(tx, ty),
                }
            }
        }
    }

    fn effective_view_mode(&self) -> StudioViewMode {
        if self.peek_before || !self.live_preview { StudioViewMode::Before } else { self.view_mode }
    }
}

/// Renders the 5-region Liquify Studio modal overlay over `underlay`.
pub(crate) fn view_liquify_overlay<'a>(
    tokens: ThemeTokens,
    liq: &'a LiquifyUiState,
    window_size: Size,
    underlay: Element<'a, PainterMsg>,
) -> Element<'a, PainterMsg> {
    let stage_size = if liq.last_stage_size.width > 16.0 && liq.last_stage_size.height > 16.0 {
        liq.last_stage_size
    } else {
        Size::new((window_size.width - 340.0).max(240.0), (window_size.height - 140.0).max(180.0))
    };

    let frame =
        liq.gpu_cache.build_stage_frame(stage_size, liq.effective_view_mode(), liq.split_ratio, liq.mask_opacity);

    let interaction = match liq.active_tool {
        LiquifyTool::Hand => {
            if liq.panning {
                mouse::Interaction::Grabbing
            } else {
                mouse::Interaction::Grab
            }
        }
        LiquifyTool::Zoom => mouse::Interaction::ZoomIn,
        _ => mouse::Interaction::Crosshair,
    };

    let brush_cursor = (!liq.active_tool.is_navigation() && !liq.active_tool.is_global()).then(|| {
        let diameter_px = ((liq.brush_size as f32) * liq.gpu_cache.zoom).clamp(4.0, 4000.0);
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
        on_pointer: Box::new(PainterMsg::LiquifyStagePointer),
    }
    .into();

    let right_header = build_quick_actions(tokens, &liq.quick_labels);

    canvas_studio_dialog_overlay(
        tokens,
        &liq.vm,
        window_size,
        underlay,
        StudioDialogSlots { stage, left_panel: None, right_header: Some(right_header) },
        PainterMsg::LiquifyDialog,
    )
}

fn build_quick_actions<'a>(tokens: ThemeTokens, labels: &LiquifyQuickLabels) -> Element<'a, PainterMsg> {
    let quick_btn = |label: String, action: &'static str| -> Element<'a, PainterMsg> {
        let pad = ButtonSize::Compact.padding();
        button(
            container(text(label).size(ButtonSize::Compact.font_size(&tokens.raw)).wrapping(text::Wrapping::None))
                .height(Length::Fill)
                .align_y(Alignment::Center),
        )
        .width(Length::FillPortion(1))
        .height(Length::Fixed(ButtonSize::Compact.min_height()))
        .padding([0, pad[0] as u16])
        .style(move |_, st| tokens.button_style(st, ButtonVariant::Secondary, false))
        .on_press(PainterMsg::LiquifyGlobal(action.to_string()))
        .into()
    };

    column![
        row![
            quick_btn(labels.restore_all.clone(), "restore_all"),
            quick_btn(labels.mask_invert.clone(), "invert_mask"),
        ]
        .spacing(4)
        .width(Length::Fill),
        row![quick_btn(labels.mask_all.clone(), "freeze_all"), quick_btn(labels.mask_none.clone(), "thaw_all"),]
            .spacing(4)
            .width(Length::Fill),
    ]
    .spacing(4)
    .width(Length::Fill)
    .into()
}

impl PainterApp {
    /// Synchronizes `self.liquify_ui` with `PainterState::active_liquify` (called on open/close/locale change).
    pub(crate) fn sync_liquify_ui_from_session(&mut self) {
        let Ok(guard) = self.session.lock() else {
            return;
        };
        let Ok(ps) = guard.slot::<PainterState>() else {
            return;
        };
        let Ok(ui) = guard.slot::<UiState>() else {
            return;
        };
        let Some(sess) = ps.active_liquify.as_ref() else {
            if let Some(mut old) = self.liquify_ui.take() {
                old.gpu_cache.clear();
            }
            return;
        };
        let st = sess.to_studio_dialog_state();
        let vm = StudioDialogViewModel::from_state(&st, &ui.i18n, ui.locale);
        let quick_labels = LiquifyQuickLabels {
            restore_all: ui.i18n.tr(ui.locale, "painter.liquify.restore_all"),
            mask_all: ui.i18n.tr(ui.locale, "painter.liquify.mask_all"),
            mask_none: ui.i18n.tr(ui.locale, "painter.liquify.mask_none"),
            mask_invert: ui.i18n.tr(ui.locale, "painter.liquify.mask_invert"),
        };

        let same_session =
            self.liquify_ui.as_ref().is_some_and(|l| l.doc_id == sess.doc_id && l.layer_id == sess.layer_id);

        if let Some(existing) = self.liquify_ui.as_mut().filter(|_| same_session) {
            let needs_gpu_sync = existing.session_rev != sess.revision;
            existing.vm = vm;
            existing.quick_labels = quick_labels;
            existing.active_tool = sess.active_tool;
            existing.brush_size = sess.brush_size;
            existing.mask_opacity = sess.mask_opacity;
            existing.view_mode = sess.view_mode;
            existing.split_ratio = sess.split_ratio;
            existing.live_preview = sess.live_preview;
            if needs_gpu_sync {
                let full = RectPx::new(0, 0, sess.doc_width as i32, sess.doc_height as i32);
                let _ = existing.gpu_cache.patch_after_dirty_rect(&sess.preview_rgba, full);
                existing.sync_mask_tiles(&sess.field, sess.field.bounds);
                existing.session_rev = sess.revision;
            }
            return;
        }

        let mut gpu_cache = StudioDialogGpuCache::from_rgba8(sess.doc_width, sess.doc_height, &sess.source_rgba);
        let est_stage =
            Size::new((self.window_size.width - 340.0).max(240.0), (self.window_size.height - 140.0).max(180.0));
        gpu_cache.zoom_to_fit(est_stage);
        let mut vm_init = vm;
        vm_init.zoom_pct = (gpu_cache.zoom * 100.0).clamp(5.0, 3200.0);
        let mut created = LiquifyUiState {
            gpu_cache,
            vm: vm_init,
            quick_labels,
            doc_id: sess.doc_id,
            layer_id: sess.layer_id,
            active_tool: sess.active_tool,
            brush_size: sess.brush_size,
            mask_opacity: sess.mask_opacity,
            view_mode: sess.view_mode,
            split_ratio: sess.split_ratio,
            live_preview: sess.live_preview,
            peek_before: false,
            session_rev: sess.revision,
            dragging: false,
            panning: false,
            last_doc_pt: None,
            last_stage_pt: None,
            last_at: None,
            last_stage_size: est_stage,
        };
        if !sess.field.is_identity() {
            let full = RectPx::new(0, 0, sess.doc_width as i32, sess.doc_height as i32);
            let _ = created.gpu_cache.patch_after_dirty_rect(&sess.preview_rgba, full);
        }
        if sess.field.has_freeze_mask() {
            created.sync_mask_tiles(&sess.field, sess.field.bounds);
        }
        self.liquify_ui = Some(created);
    }

    fn refresh_liquify_vm_only(&mut self) {
        let Some(liq) = self.liquify_ui.as_mut() else {
            return;
        };
        let Ok(guard) = self.session.lock() else {
            return;
        };
        if let (Ok(ps), Ok(ui)) = (guard.slot::<PainterState>(), guard.slot::<UiState>())
            && let Some(sess) = ps.active_liquify.as_ref()
        {
            let mut st = sess.to_studio_dialog_state();
            st.zoom_pct = (liq.gpu_cache.zoom * 100.0).clamp(5.0, 3200.0);
            liq.vm = StudioDialogViewModel::from_state(&st, &ui.i18n, ui.locale);
            liq.active_tool = sess.active_tool;
            liq.brush_size = sess.brush_size;
            liq.mask_opacity = sess.mask_opacity;
            liq.view_mode = sess.view_mode;
            liq.split_ratio = sess.split_ratio;
            liq.live_preview = sess.live_preview;
            liq.session_rev = sess.revision;
        }
    }

    pub(crate) fn handle_liquify_event(&mut self, ev: StudioDialogEvent) -> Task<PainterMsg> {
        match ev {
            StudioDialogEvent::Close | StudioDialogEvent::Cancel => {
                if let Some(mut liq) = self.liquify_ui.take() {
                    liq.gpu_cache.clear();
                }
                self.exec(
                    "liquify.cancel",
                    CommandInvocation::new("painter.filter.liquify.cancel", serde_json::json!({})),
                );
                return Task::none();
            }
            StudioDialogEvent::Apply => {
                if let Some(mut liq) = self.liquify_ui.take() {
                    liq.gpu_cache.clear();
                }
                self.exec(
                    "liquify.apply",
                    CommandInvocation::new("painter.filter.liquify.apply", serde_json::json!({})),
                );
                return Task::none();
            }
            StudioDialogEvent::Reset => {
                if let (Ok(mut guard), Some(liq)) = (self.session.lock(), self.liquify_ui.as_mut())
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_liquify.as_mut()
                {
                    let _ = sess.reset_all();
                    liq.gpu_cache.reset_to_before();
                }
            }
            StudioDialogEvent::Undo => {
                self.run_liquify_history(true);
            }
            StudioDialogEvent::Redo => {
                self.run_liquify_history(false);
            }
            StudioDialogEvent::SelectTool(tool_id) => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_liquify.as_mut()
                    && let Some(tool) = LiquifyTool::from_id(&tool_id)
                {
                    sess.active_tool = tool;
                }
            }
            StudioDialogEvent::FieldChanged(key, val) => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_liquify.as_mut()
                {
                    sess.apply_field_value(&key, &val);
                }
            }
            StudioDialogEvent::SetViewMode(mode) => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_liquify.as_mut()
                {
                    sess.view_mode = mode;
                }
            }
            StudioDialogEvent::TogglePreview(enabled) => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_liquify.as_mut()
                {
                    sess.live_preview = enabled;
                }
            }
            StudioDialogEvent::ToggleLeftSidebar => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_liquify.as_mut()
                {
                    sess.left_collapsed = !sess.left_collapsed;
                }
            }
            StudioDialogEvent::ToggleRightSidebar => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_liquify.as_mut()
                {
                    sess.right_collapsed = !sess.right_collapsed;
                }
            }
            StudioDialogEvent::ToggleMaximize => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_liquify.as_mut()
                {
                    sess.maximized = !sess.maximized;
                }
            }
            StudioDialogEvent::ToggleSection(sec_id) => {
                if let Some(liq) = self.liquify_ui.as_mut()
                    && let Some(sec) = liq.vm.sections.iter_mut().find(|s| s.id == sec_id)
                {
                    sec.expanded = !sec.expanded;
                }
                return Task::none();
            }
            StudioDialogEvent::ZoomStep(factor) => {
                if let Some(liq) = self.liquify_ui.as_mut() {
                    liq.gpu_cache.zoom = (liq.gpu_cache.zoom * factor).clamp(0.05, 32.0);
                }
            }
            StudioDialogEvent::ZoomFit => {
                if let Some(liq) = self.liquify_ui.as_mut() {
                    let sz = liq.last_stage_size;
                    liq.gpu_cache.zoom_to_fit(sz);
                }
            }
        }
        self.refresh_liquify_vm_only();
        Task::none()
    }

    pub(crate) fn handle_liquify_global_action(&mut self, action: String) -> Task<PainterMsg> {
        let tool = match action.as_str() {
            "restore_all" => {
                return self.handle_liquify_event(StudioDialogEvent::Reset);
            }
            "freeze_all" => LiquifyTool::FreezeAll,
            "thaw_all" => LiquifyTool::ThawAll,
            "invert_mask" => LiquifyTool::InvertFreeze,
            "reconstruct_all" => LiquifyTool::ReconstructAll,
            _ => return Task::none(),
        };
        if let (Ok(mut guard), Some(liq)) = (self.session.lock(), self.liquify_ui.as_mut())
            && let Ok(ps) = guard.slot_mut::<PainterState>()
            && let Some(sess) = ps.active_liquify.as_mut()
        {
            let dirty = sess.apply_global(tool, None);
            if tool.edits_mask() {
                liq.sync_mask_tiles(&sess.field, dirty);
                if sess.show_mask && sess.field.has_freeze_mask() && sess.view_mode == StudioViewMode::Result {
                    sess.view_mode = StudioViewMode::MaskOverlay;
                }
            } else {
                let r = RectPx::new(dirty.x0, dirty.y0, dirty.x1, dirty.y1);
                let _ = liq.gpu_cache.patch_after_dirty_rect(&sess.preview_rgba, r);
            }
        }
        self.refresh_liquify_vm_only();
        Task::none()
    }

    fn run_liquify_history(&mut self, is_undo: bool) {
        if let (Ok(mut guard), Some(liq)) = (self.session.lock(), self.liquify_ui.as_mut())
            && let Ok(ps) = guard.slot_mut::<PainterState>()
            && let Some(sess) = ps.active_liquify.as_mut()
        {
            let changed = if is_undo { sess.undo() } else { sess.redo() };
            if let Some(dirty) = changed {
                let r = RectPx::new(dirty.x0, dirty.y0, dirty.x1, dirty.y1);
                let _ = liq.gpu_cache.patch_after_dirty_rect(&sess.preview_rgba, r);
                liq.sync_mask_tiles(&sess.field, dirty);
            }
        }
    }

    /// 60 fps hot-path pointer handler for the Liquify canvas stage (never calls `refresh_snapshot`).
    pub(crate) fn handle_liquify_stage_pointer(&mut self, ev: StagePointerEvent) -> Task<PainterMsg> {
        let Some(liq) = self.liquify_ui.as_mut() else {
            return Task::none();
        };
        liq.last_stage_size = ev.stage_size;

        match ev.kind {
            StagePointerKind::SplitDividerDragged(ratio) => {
                liq.split_ratio = ratio;
                liq.vm.split_ratio = ratio;
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_liquify.as_mut()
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
                    liq.gpu_cache.zoom = (liq.gpu_cache.zoom * factor).clamp(0.05, 32.0);
                    liq.vm.zoom_pct = (liq.gpu_cache.zoom * 100.0).clamp(5.0, 3200.0);
                }
            }
            StagePointerKind::Pressed(btn) => {
                if btn == mouse::Button::Middle
                    || (btn == mouse::Button::Left && (self.space_held || liq.active_tool == LiquifyTool::Hand))
                {
                    liq.panning = true;
                    liq.last_stage_pt = Some(ev.stage_pos);
                } else if btn == mouse::Button::Left && liq.active_tool == LiquifyTool::Zoom {
                    let factor = if self.modifiers.alt() { 0.8 } else { 1.25 };
                    liq.gpu_cache.zoom = (liq.gpu_cache.zoom * factor).clamp(0.05, 32.0);
                    liq.vm.zoom_pct = (liq.gpu_cache.zoom * 100.0).clamp(5.0, 3200.0);
                } else if btn == mouse::Button::Left {
                    liq.dragging = true;
                    liq.last_doc_pt = Some(ev.doc_pos);
                    liq.last_at = Some(Instant::now());
                    let alt = self.modifiers.alt();
                    if let Ok(mut guard) = self.session.lock()
                        && let Ok(ps) = guard.slot_mut::<PainterState>()
                        && let Some(sess) = ps.active_liquify.as_mut()
                    {
                        let dirty = sess.begin_stroke([ev.doc_pos[0], ev.doc_pos[1], 1.0], alt);
                        patch_liquify_dirty_gpu(liq, sess, dirty);
                        liq.vm.can_undo = sess.can_undo();
                        liq.vm.can_redo = sess.can_redo();
                    }
                }
            }
            StagePointerKind::Moved => {
                if liq.panning {
                    if let Some(prev) = liq.last_stage_pt {
                        liq.gpu_cache.pan[0] += ev.stage_pos.x - prev.x;
                        liq.gpu_cache.pan[1] += ev.stage_pos.y - prev.y;
                    }
                    liq.last_stage_pt = Some(ev.stage_pos);
                } else if liq.dragging {
                    let prev = liq.last_doc_pt.unwrap_or(ev.doc_pos);
                    let dt_ms = liq.last_at.map_or(16.0, |t| t.elapsed().as_secs_f64() * 1000.0);
                    liq.last_doc_pt = Some(ev.doc_pos);
                    liq.last_at = Some(Instant::now());
                    let alt = self.modifiers.alt();
                    if let Ok(mut guard) = self.session.lock()
                        && let Ok(ps) = guard.slot_mut::<PainterState>()
                        && let Some(sess) = ps.active_liquify.as_mut()
                    {
                        let dirty = sess.continue_stroke(
                            [prev[0], prev[1], 1.0],
                            [ev.doc_pos[0], ev.doc_pos[1], 1.0],
                            dt_ms,
                            alt,
                        );
                        patch_liquify_dirty_gpu(liq, sess, dirty);
                    }
                }
            }
            StagePointerKind::Released(_) => {
                liq.panning = false;
                if liq.dragging {
                    liq.dragging = false;
                    liq.last_doc_pt = None;
                    liq.last_at = None;
                    if let Ok(mut guard) = self.session.lock()
                        && let Ok(ps) = guard.slot_mut::<PainterState>()
                        && let Some(sess) = ps.active_liquify.as_mut()
                    {
                        sess.end_stroke();
                    }
                }
            }
            StagePointerKind::ScrollbarPan([dx, dy]) => {
                liq.gpu_cache.pan[0] += dx;
                liq.gpu_cache.pan[1] += dy;
            }
            StagePointerKind::TouchTransform { pan_dx, pan_dy, zoom_factor, .. } => {
                liq.gpu_cache.pan[0] += pan_dx;
                liq.gpu_cache.pan[1] += pan_dy;
                liq.gpu_cache.zoom = (liq.gpu_cache.zoom * zoom_factor).clamp(0.05, 32.0);
                liq.vm.zoom_pct = (liq.gpu_cache.zoom * 100.0).clamp(5.0, 3200.0);
            }
            StagePointerKind::TouchCancelStroke => {
                liq.dragging = false;
            }
        }
        Task::none()
    }

    /// Intercepts keyboard shortcuts while Liquify Studio is open.
    pub(crate) fn try_liquify_key(&mut self, key: &keyboard::Key, modifiers: keyboard::Modifiers) -> bool {
        if self.liquify_ui.is_none() {
            return false;
        }
        match key {
            keyboard::Key::Named(keyboard::key::Named::Escape) => {
                let _ = self.handle_liquify_event(StudioDialogEvent::Cancel);
                return true;
            }
            keyboard::Key::Named(keyboard::key::Named::Enter) => {
                let _ = self.handle_liquify_event(StudioDialogEvent::Apply);
                return true;
            }
            keyboard::Key::Character(c) => {
                let lower = c.to_ascii_lowercase();
                if modifiers.command() {
                    if lower == "z" {
                        let ev = if modifiers.shift() { StudioDialogEvent::Redo } else { StudioDialogEvent::Undo };
                        let _ = self.handle_liquify_event(ev);
                        return true;
                    }
                    if lower == "y" {
                        let _ = self.handle_liquify_event(StudioDialogEvent::Redo);
                        return true;
                    }
                } else if !modifiers.alt() {
                    match lower.as_str() {
                        "\\" => {
                            if let Some(liq) = self.liquify_ui.as_mut() {
                                liq.peek_before = true;
                            }
                            return true;
                        }
                        "[" | "]" => {
                            let step = if lower == "[" { 0.85 } else { 1.18 };
                            if let Some(liq) = self.liquify_ui.as_ref() {
                                let next = (liq.brush_size * step).clamp(1.0, 2000.0).round();
                                let _ = self.handle_liquify_event(StudioDialogEvent::FieldChanged(
                                    "size".to_string(),
                                    serde_json::json!(next),
                                ));
                            }
                            return true;
                        }
                        "w" => return self.select_liquify_tool(LiquifyTool::ForwardWarp),
                        "r" => return self.select_liquify_tool(LiquifyTool::Reconstruct),
                        "e" => return self.select_liquify_tool(LiquifyTool::Smooth),
                        "c" => return self.select_liquify_tool(LiquifyTool::TwirlCw),
                        "s" => return self.select_liquify_tool(LiquifyTool::Pucker),
                        "b" => return self.select_liquify_tool(LiquifyTool::Bloat),
                        "o" => return self.select_liquify_tool(LiquifyTool::PushLeft),
                        "f" => return self.select_liquify_tool(LiquifyTool::Freeze),
                        "d" => return self.select_liquify_tool(LiquifyTool::Thaw),
                        "h" => return self.select_liquify_tool(LiquifyTool::Hand),
                        "z" => return self.select_liquify_tool(LiquifyTool::Zoom),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        true
    }

    pub(crate) fn try_liquify_key_release(&mut self, key: &keyboard::Key) -> bool {
        if let (Some(liq), keyboard::Key::Character(c)) = (self.liquify_ui.as_mut(), key)
            && c.as_str() == "\\"
        {
            liq.peek_before = false;
            return true;
        }
        false
    }

    fn select_liquify_tool(&mut self, tool: LiquifyTool) -> bool {
        let _ = self.handle_liquify_event(StudioDialogEvent::SelectTool(tool.id().to_string()));
        true
    }
}

fn patch_liquify_dirty_gpu(
    liq: &mut LiquifyUiState,
    sess: &mut photon_painter_engine::painter::liquify_session::LiquifySession,
    dirty: PixelRect,
) {
    if dirty.is_empty() {
        return;
    }
    if sess.active_tool.edits_mask() {
        liq.sync_mask_tiles(&sess.field, dirty);
        if sess.show_mask && sess.view_mode == StudioViewMode::Result {
            sess.view_mode = StudioViewMode::MaskOverlay;
            liq.view_mode = StudioViewMode::MaskOverlay;
            liq.vm.view_mode = StudioViewMode::MaskOverlay;
        }
    } else {
        let r = RectPx::new(dirty.x0, dirty.y0, dirty.x1, dirty.y1);
        let _ = liq.gpu_cache.patch_after_dirty_rect(&sess.preview_rgba, r);
    }
    liq.session_rev = sess.revision;
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use iced::{Point, Size, keyboard, mouse};
    use photon_painter_engine::{CommandInvocation, Locale, Session, StudioViewMode, UiThemeMode};
    use photon_painter_ui_iced_kit::{StagePointerEvent, StagePointerKind, StudioDialogEvent, ThemeTokens};

    use super::view_liquify_overlay;
    use crate::PainterApp;

    fn open_liquify_app() -> PainterApp {
        let mut session = Session::painter();
        let _ = session.execute(CommandInvocation::new(
            "painter.doc.new",
            serde_json::json!({ "width": 256, "height": 256, "name": "LiqUiTest" }),
        ));
        let (mut app, _) = PainterApp::boot(Arc::new(Mutex::new(session)), 0, [1280.0, 800.0]);
        app.exec("test.open_liquify", CommandInvocation::new("painter.filter.liquify.open", serde_json::json!({})));
        app
    }

    #[test]
    fn liquify_studio_hot_path_stroke_split_peek_and_view_renders_in_en_vi_dark_light_640x420() {
        let mut app = open_liquify_app();
        assert!(app.liquify_ui.is_some(), "LiquifyUiState must initialize on open");

        let rev_before = app.liquify_ui.as_ref().map_or(0, |l| l.gpu_cache.revision());
        let stage_size = Size::new(640.0, 480.0);

        // 1. Hot-path Forward Warp drag updates GPU tiles directly without full refresh_snapshot.
        let _ = app.handle_liquify_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Pressed(mouse::Button::Left),
            doc_pos: [100.0, 128.0],
            stage_pos: Point::new(200.0, 200.0),
            stage_size,
        });
        let _ = app.handle_liquify_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Moved,
            doc_pos: [150.0, 128.0],
            stage_pos: Point::new(250.0, 200.0),
            stage_size,
        });
        let _ = app.handle_liquify_stage_pointer(StagePointerEvent {
            kind: StagePointerKind::Released(mouse::Button::Left),
            doc_pos: [150.0, 128.0],
            stage_pos: Point::new(250.0, 200.0),
            stage_size,
        });
        let rev_after = app.liquify_ui.as_ref().map_or(0, |l| l.gpu_cache.revision());
        assert!(rev_after > rev_before, "hot-path stroke must patch GPU after_tiles");

        // 2. Backslash key peeks Before mode and releases cleanly.
        assert!(app.try_liquify_key(&keyboard::Key::Character("\\".into()), keyboard::Modifiers::empty()));
        assert_eq!(app.liquify_ui.as_ref().map(|l| l.effective_view_mode()), Some(StudioViewMode::Before));
        assert!(app.try_liquify_key_release(&keyboard::Key::Character("\\".into())));
        assert_eq!(app.liquify_ui.as_ref().map(|l| l.effective_view_mode()), Some(StudioViewMode::Result));

        // 3. Verify view builds cleanly in En + Vi, Dark + Light, and compact 640x420.
        for locale in [Locale::En, Locale::Vi] {
            let loc_str = match locale {
                Locale::En => "en",
                Locale::Vi => "vi",
            };
            app.exec("test.locale", CommandInvocation::new("ui.locale.set", serde_json::json!({ "locale": loc_str })));
            for theme in [UiThemeMode::Dark, UiThemeMode::Light] {
                let tokens = ThemeTokens::from_mode(theme);
                if let Some(liq) = app.liquify_ui.as_ref() {
                    let underlay = iced::widget::space::horizontal().into();
                    let _el = view_liquify_overlay(tokens, liq, Size::new(640.0, 420.0), underlay);
                }
            }
        }

        // 4. Cancel closes Liquify and releases GPU cache.
        let _ = app.handle_liquify_event(StudioDialogEvent::Cancel);
        assert!(app.liquify_ui.is_none());
    }
}

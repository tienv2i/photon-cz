//! `L6` AI Studio interactive dialog wiring (`CanvasStudioDialog` + `StudioDialogGpuCache`).
//!
//! Hosts Gemini Dewatermark, Normal Watermark Remover, and Remove Background (rembg) on the
//! reusable 5-region `CanvasStudioDialog` with tiled `256×256` Before/After/Split GPU previews.

use iced::widget::{button, column, container, row, text};
use iced::{Alignment, Element, Length, Point, Size, Task, keyboard, mouse};
use photon_painter_engine::painter::ai_runtime_slot::{AiModelLifecycle, AiRuntimeSlot, collect_ai_model_rows};
use photon_painter_engine::painter::ai_studio_session::{AiStudioMode, AiStudioTool};
use photon_painter_engine::painter::gemini_dewatermark::GeminiDetectionReport;
use photon_painter_engine::painter::watermark_remover::render_ai_mask_tile_rgba8;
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

/// Localized quick-action button labels and status strings for AI Studio's right sidebar header.
#[derive(Clone, Debug)]
pub(crate) struct AiStudioQuickLabels {
    pub run_watermark: String,
    pub run_rembg: String,
    pub clear_mask: String,
    pub find_repeating: String,
    pub download_model: String,
    pub warmup_model: String,
    pub unload_model: String,
    pub manage_models: String,
    pub status_detected: String,
    pub status_not_detected: String,
    pub status_applied: String,
}

/// Active `L6` UI & GPU state for the AI Studio modal workspace.
pub(crate) struct AiStudioUiState {
    pub gpu_cache: StudioDialogGpuCache,
    pub vm: StudioDialogViewModel,
    pub labels: AiStudioQuickLabels,
    pub doc_id: u64,
    pub layer_id: u64,
    pub active_mode: AiStudioMode,
    pub active_tool: AiStudioTool,
    pub brush_size: f64,
    pub mask_opacity: f32,
    pub view_mode: StudioViewMode,
    pub split_ratio: f32,
    pub live_preview: bool,
    pub peek_before: bool,
    pub session_rev: u64,
    pub last_gemini_report: Option<GeminiDetectionReport>,
    pub active_model_id: Option<String>,
    pub model_status_line: String,
    pub model_can_run: bool,
    pub model_can_warmup: bool,
    pub model_can_unload: bool,
    pub has_mask: bool,
    pub dragging_mask: bool,
    pub last_doc_pt: Option<[f64; 2]>,
    pub panning: bool,
    pub last_stage_pt: Option<Point>,
    pub last_stage_size: Size,
}

impl AiStudioUiState {
    fn sync_mask_tiles(&mut self, mask: &[u8], doc_w: u32, doc_h: u32, dirty: PixelRect) {
        if mask.is_empty() {
            return;
        }
        let bounds = PixelRect::new(0, 0, doc_w as i32, doc_h as i32);
        let clipped = dirty.intersect(&bounds);
        if clipped.is_empty() {
            return;
        }
        let ts = DIRTY_TILE_SIZE as i32;
        let (tx0, ty0) = (clipped.x0 / ts, clipped.y0 / ts);
        let (tx1, ty1) = ((clipped.x1 - 1) / ts, (clipped.y1 - 1) / ts);
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                match render_ai_mask_tile_rgba8(mask, doc_w, doc_h, tx, ty, DIRTY_TILE_SIZE) {
                    Some((tw, th, rgba)) => self.gpu_cache.patch_mask_tile(tx, ty, tw, th, rgba),
                    None => self.gpu_cache.remove_mask_tile(tx, ty),
                }
            }
        }
    }

    fn effective_view_mode(&self) -> StudioViewMode {
        if self.peek_before || !self.live_preview { StudioViewMode::Before } else { self.view_mode }
    }

    fn status_text(&self) -> String {
        if !self.model_status_line.is_empty() {
            return self.model_status_line.clone();
        }
        match self.last_gemini_report {
            Some(r) if r.applied => format!("{} ({})", self.labels.status_applied, r.resolved_size.id()),
            Some(r) if r.detected => format!("{} ({:.0})", self.labels.status_detected, r.score),
            Some(_) => self.labels.status_not_detected.clone(),
            None => String::new(),
        }
    }
}

/// Renders the 5-region AI Studio modal overlay over `underlay`.
pub(crate) fn view_ai_studio_overlay<'a>(
    tokens: ThemeTokens,
    ai: &'a AiStudioUiState,
    window_size: Size,
    underlay: Element<'a, PainterMsg>,
) -> Element<'a, PainterMsg> {
    let stage_size = if ai.last_stage_size.width > 16.0 && ai.last_stage_size.height > 16.0 {
        ai.last_stage_size
    } else {
        Size::new((window_size.width - 340.0).max(240.0), (window_size.height - 140.0).max(180.0))
    };

    let frame = ai.gpu_cache.build_stage_frame(stage_size, ai.effective_view_mode(), ai.split_ratio, ai.mask_opacity);

    let interaction = match ai.active_tool {
        AiStudioTool::Hand => {
            if ai.panning {
                mouse::Interaction::Grabbing
            } else {
                mouse::Interaction::Grab
            }
        }
        AiStudioTool::Zoom => mouse::Interaction::ZoomIn,
        AiStudioTool::WatermarkBrush | AiStudioTool::WatermarkEraser => mouse::Interaction::Crosshair,
        _ => mouse::Interaction::Pointer,
    };

    let brush_cursor = ai.active_tool.is_mask_brush().then(|| {
        let diameter_px = ((ai.brush_size as f32) * ai.gpu_cache.zoom).clamp(4.0, 4000.0);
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
        on_pointer: Box::new(PainterMsg::AiStudioStagePointer),
    }
    .into();

    let has_model = ai.active_model_id.is_some();
    let can_run = match ai.active_mode {
        AiStudioMode::GeminiDewatermark => false,
        AiStudioMode::WatermarkRemover => ai.has_mask && (!has_model || ai.model_can_run),
        AiStudioMode::RemoveBackground => ai.model_can_run,
    };
    let flags = QuickActionFlags {
        mode: ai.active_mode,
        has_model,
        has_mask: ai.has_mask,
        can_run,
        can_apply: ai.vm.can_apply,
        can_warmup: ai.model_can_warmup,
        can_unload: ai.model_can_unload,
    };
    let right_header = build_quick_actions(tokens, &ai.labels, flags, ai.status_text());

    canvas_studio_dialog_overlay(
        tokens,
        &ai.vm,
        window_size,
        underlay,
        StudioDialogSlots { stage, left_panel: None, right_header: Some(right_header) },
        PainterMsg::AiStudioDialog,
    )
}

#[derive(Clone, Copy)]
struct QuickActionFlags {
    mode: AiStudioMode,
    has_model: bool,
    has_mask: bool,
    can_run: bool,
    can_apply: bool,
    can_warmup: bool,
    can_unload: bool,
}

fn build_quick_actions<'a>(
    tokens: ThemeTokens,
    labels: &AiStudioQuickLabels,
    flags: QuickActionFlags,
    status: String,
) -> Element<'a, PainterMsg> {
    let quick_btn =
        |label: String, action: &'static str, variant: ButtonVariant, enabled: bool| -> Element<'a, PainterMsg> {
            let pad = ButtonSize::Compact.padding();
            button(
                container(text(label).size(ButtonSize::Compact.font_size(&tokens.raw)).wrapping(text::Wrapping::None))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .width(Length::FillPortion(1))
            .height(Length::Fixed(ButtonSize::Compact.min_height()))
            .padding([0, pad[0] as u16])
            .style(move |_, st| tokens.button_style(st, variant, false))
            .on_press_maybe(enabled.then(|| PainterMsg::AiStudioAction(action.to_string())))
            .into()
        };

    let mut col = column![].spacing(4).width(Length::Fill);
    let run_variant = if flags.can_apply { ButtonVariant::Secondary } else { ButtonVariant::Primary };
    match flags.mode {
        AiStudioMode::GeminiDewatermark => {}
        AiStudioMode::WatermarkRemover => {
            col = col.push(row![quick_btn(labels.run_watermark.clone(), "run", run_variant, flags.can_run)].spacing(4));
            col = col.push(
                row![
                    quick_btn(
                        labels.find_repeating.clone(),
                        "find_repeating",
                        ButtonVariant::Secondary,
                        flags.has_mask
                    ),
                    quick_btn(labels.clear_mask.clone(), "clear_mask", ButtonVariant::Secondary, flags.has_mask),
                ]
                .spacing(4),
            );
        }
        AiStudioMode::RemoveBackground => {
            col = col.push(row![quick_btn(labels.run_rembg.clone(), "run", run_variant, flags.can_run)].spacing(4));
        }
    }

    if flags.has_model {
        col = col.push(
            row![quick_btn(labels.download_model.clone(), "model_download", ButtonVariant::Secondary, true)].spacing(4),
        );
        col = col.push(
            row![
                quick_btn(labels.warmup_model.clone(), "model_warmup", ButtonVariant::Secondary, flags.can_warmup),
                quick_btn(labels.unload_model.clone(), "model_unload", ButtonVariant::Secondary, flags.can_unload),
            ]
            .spacing(4),
        );
        col = col.push(
            row![quick_btn(labels.manage_models.clone(), "open_models", ButtonVariant::Secondary, true)].spacing(4),
        );
    }

    if !status.is_empty() {
        col = col.push(
            container(text(status).size(11.0).color(tokens.text_muted).wrapping(text::Wrapping::None))
                .padding([2, 4])
                .width(Length::Fill),
        );
    }
    col.into()
}

fn inspect_model_status(rt: &AiRuntimeSlot, mid: &str, tr: &dyn Fn(&str) -> String) -> (String, bool, bool, bool) {
    let Some(row) = collect_ai_model_rows(rt).into_iter().find(|r| r.id == mid) else {
        return (String::new(), false, false, false);
    };
    let label = tr(row.status_key);
    let line = match row.status_detail.as_deref() {
        Some(d) => format!("{mid}: {label} ({d})"),
        None => format!("{mid}: {label}"),
    };
    let can_run = matches!(row.lifecycle, AiModelLifecycle::Cold | AiModelLifecycle::Ready | AiModelLifecycle::Failed);
    let can_warmup = matches!(row.lifecycle, AiModelLifecycle::Cold | AiModelLifecycle::Failed);
    let can_unload = matches!(row.lifecycle, AiModelLifecycle::Ready);
    (line, can_run, can_warmup, can_unload)
}

impl PainterApp {
    /// Lightweight per-tick poll updating live model download % and warm-up status in AI tool dialogs.
    pub(crate) fn poll_ai_studio_status(&mut self) {
        let Some(ai) = self.ai_studio_ui.as_mut() else { return };
        let Some(mid) = ai.active_model_id.as_deref() else { return };
        let Ok(guard) = self.session.lock() else { return };
        let Ok(rt) = guard.slot::<AiRuntimeSlot>() else { return };
        let Ok(ui) = guard.slot::<UiState>() else { return };
        let tr = |k: &str| ui.i18n.tr(ui.locale, k);
        let (next, can_run, can_warmup, can_unload) = inspect_model_status(rt, mid, &tr);
        if ai.model_status_line != next {
            ai.model_status_line = next;
        }
        ai.model_can_run = can_run;
        ai.model_can_warmup = can_warmup;
        ai.model_can_unload = can_unload;
    }

    /// Synchronizes `self.ai_studio_ui` with `PainterState::active_ai_studio`.
    pub(crate) fn sync_ai_studio_ui_from_session(&mut self) {
        let Ok(guard) = self.session.lock() else { return };
        let Ok(ps) = guard.slot::<PainterState>() else { return };
        let Ok(ui) = guard.slot::<UiState>() else { return };

        let Some(sess) = ps.active_ai_studio.as_ref() else {
            if let Some(mut old) = self.ai_studio_ui.take() {
                old.gpu_cache.clear();
            }
            return;
        };

        let tr = |k: &str| ui.i18n.tr(ui.locale, k);
        let state = sess.to_studio_dialog_state();
        let vm = StudioDialogViewModel::from_state(&state, &ui.i18n, ui.locale);
        let labels = AiStudioQuickLabels {
            run_watermark: tr("painter.ai_tool.watermark.run"),
            run_rembg: tr("painter.ai_tool.rembg.run"),
            clear_mask: tr("painter.ai_studio.clear_mask"),
            find_repeating: tr("painter.ai_studio.find_repeating"),
            download_model: tr("painter.ai_studio.model.download"),
            warmup_model: tr("painter.ai_studio.model.warmup"),
            unload_model: tr("painter.ai_studio.model.unload"),
            manage_models: tr("painter.ai_models.manage"),
            status_detected: tr("painter.ai_studio.status.detected"),
            status_not_detected: tr("painter.ai_studio.status.not_detected"),
            status_applied: tr("painter.ai_studio.status.applied"),
        };

        let active_model_id = sess.active_model_id().map(str::to_string);
        let (model_status_line, model_can_run, model_can_warmup, model_can_unload) = active_model_id
            .as_deref()
            .and_then(|mid| guard.slot::<AiRuntimeSlot>().ok().map(|rt| inspect_model_status(rt, mid, &tr)))
            .unwrap_or_else(|| (String::new(), false, false, false));
        let has_mask = sess.has_mask();

        let same_session = self.ai_studio_ui.as_ref().is_some_and(|a| {
            a.doc_id == sess.doc_id && a.layer_id == sess.layer_id && a.active_mode == sess.active_mode
        });

        let full_rect = RectPx::new(0, 0, sess.doc_width as i32, sess.doc_height as i32);
        if let Some(existing) = self.ai_studio_ui.as_mut().filter(|_| same_session) {
            if existing.session_rev != sess.revision {
                existing.gpu_cache.patch_after_dirty_rect(&sess.preview_rgba, full_rect);
                existing.sync_mask_tiles(&sess.mask_alpha, sess.doc_width, sess.doc_height, sess.bounds());
                existing.session_rev = sess.revision;
            }
            existing.vm = vm;
            existing.labels = labels;
            existing.active_mode = sess.active_mode;
            existing.active_tool = sess.active_tool;
            existing.brush_size = sess.brush_size;
            existing.mask_opacity = sess.mask_opacity;
            existing.view_mode = sess.view_mode;
            existing.split_ratio = sess.split_ratio;
            existing.live_preview = sess.live_preview;
            existing.last_gemini_report = sess.last_gemini_report;
            existing.active_model_id = active_model_id;
            existing.model_status_line = model_status_line;
            existing.model_can_run = model_can_run;
            existing.model_can_warmup = model_can_warmup;
            existing.model_can_unload = model_can_unload;
            existing.has_mask = has_mask;
            return;
        }

        let mut gpu_cache = StudioDialogGpuCache::from_rgba8(sess.doc_width, sess.doc_height, &sess.source_rgba);
        gpu_cache.patch_after_dirty_rect(&sess.preview_rgba, full_rect);
        let fit_stage =
            Size::new((self.window_size.width - 340.0).max(240.0), (self.window_size.height - 140.0).max(180.0));
        gpu_cache.zoom_to_fit(fit_stage);

        self.ai_studio_ui = Some(AiStudioUiState {
            gpu_cache,
            vm,
            labels,
            doc_id: sess.doc_id,
            layer_id: sess.layer_id,
            active_mode: sess.active_mode,
            active_tool: sess.active_tool,
            brush_size: sess.brush_size,
            mask_opacity: sess.mask_opacity,
            view_mode: sess.view_mode,
            split_ratio: sess.split_ratio,
            live_preview: sess.live_preview,
            peek_before: false,
            session_rev: sess.revision,
            last_gemini_report: sess.last_gemini_report,
            active_model_id,
            model_status_line,
            model_can_run,
            model_can_warmup,
            model_can_unload,
            has_mask,
            dragging_mask: false,
            last_doc_pt: None,
            panning: false,
            last_stage_pt: None,
            last_stage_size: fit_stage,
        });
    }

    pub(crate) fn handle_ai_studio_event(&mut self, ev: StudioDialogEvent) -> Task<PainterMsg> {
        if self.ai_studio_ui.is_none() {
            return Task::none();
        }
        match ev {
            StudioDialogEvent::Close | StudioDialogEvent::Cancel => {
                if let Some(mut old) = self.ai_studio_ui.take() {
                    old.gpu_cache.clear();
                }
                self.exec(
                    "ai_studio.cancel",
                    CommandInvocation::new("painter.filter.aiStudio.cancel", serde_json::json!({})),
                );
            }
            StudioDialogEvent::Apply => {
                if let Some(mut old) = self.ai_studio_ui.take() {
                    old.gpu_cache.clear();
                }
                self.exec(
                    "ai_studio.apply",
                    CommandInvocation::new("painter.filter.aiStudio.apply", serde_json::json!({})),
                );
            }
            StudioDialogEvent::Reset => {
                return self.handle_ai_studio_action("reset".to_string());
            }
            StudioDialogEvent::Undo => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_ai_studio.as_mut()
                {
                    let _ = sess.undo();
                }
                self.sync_ai_studio_ui_from_session();
            }
            StudioDialogEvent::Redo => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_ai_studio.as_mut()
                {
                    let _ = sess.redo();
                }
                self.sync_ai_studio_ui_from_session();
            }
            StudioDialogEvent::SelectTool(tool_id) => {
                if let Some(tool) = AiStudioTool::from_id(&tool_id)
                    && let Ok(mut guard) = self.session.lock()
                {
                    let prewarm = if let Ok(ps) = guard.slot_mut::<PainterState>()
                        && let Some(sess) = ps.active_ai_studio.as_mut()
                    {
                        let _ = sess.select_tool(tool);
                        sess.active_model_id().map(str::to_string)
                    } else {
                        None
                    };
                    if let Some(mid) = prewarm
                        && let Ok(rt) = guard.slot::<AiRuntimeSlot>()
                        && rt.runtime.policy().id() == "on_studio_open"
                    {
                        let _ = rt.runtime.warmup_async(&mid);
                    }
                }
                self.sync_ai_studio_ui_from_session();
            }
            StudioDialogEvent::FieldChanged(key, value) => {
                if let Ok(mut guard) = self.session.lock() {
                    let prewarm = if let Ok(ps) = guard.slot_mut::<PainterState>()
                        && let Some(sess) = ps.active_ai_studio.as_mut()
                    {
                        let _ = sess.apply_field_value(&key, &value);
                        if matches!(key.as_str(), "rembg_model" | "inpaint_model" | "wm_algorithm") {
                            sess.active_model_id().map(str::to_string)
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if key == "warmup_policy"
                        && let Some(raw) = value.as_str()
                    {
                        let _ = guard.execute(CommandInvocation::new(
                            "painter.ai.setWarmupPolicy",
                            serde_json::json!({ "policy": raw }),
                        ));
                    }
                    if let Some(mid) = prewarm
                        && let Ok(rt) = guard.slot::<AiRuntimeSlot>()
                        && rt.runtime.policy().id() == "on_studio_open"
                    {
                        let _ = rt.runtime.warmup_async(&mid);
                    }
                }
                self.sync_ai_studio_ui_from_session();
            }
            StudioDialogEvent::ToggleSection(sec_id) => {
                if let Some(ai) = self.ai_studio_ui.as_mut()
                    && let Some(sec) = ai.vm.sections.iter_mut().find(|s| s.id == sec_id)
                {
                    sec.expanded = !sec.expanded;
                }
            }
            StudioDialogEvent::SetViewMode(mode) => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_ai_studio.as_mut()
                {
                    sess.view_mode = mode;
                }
                self.sync_ai_studio_ui_from_session();
            }
            StudioDialogEvent::TogglePreview(lp) => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_ai_studio.as_mut()
                {
                    sess.live_preview = lp;
                }
                self.sync_ai_studio_ui_from_session();
            }
            StudioDialogEvent::ToggleLeftSidebar => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_ai_studio.as_mut()
                {
                    sess.left_collapsed = !sess.left_collapsed;
                }
                self.sync_ai_studio_ui_from_session();
            }
            StudioDialogEvent::ToggleRightSidebar => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_ai_studio.as_mut()
                {
                    sess.right_collapsed = !sess.right_collapsed;
                }
                self.sync_ai_studio_ui_from_session();
            }
            StudioDialogEvent::ToggleMaximize => {
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_ai_studio.as_mut()
                {
                    sess.maximized = !sess.maximized;
                }
                self.sync_ai_studio_ui_from_session();
            }
            StudioDialogEvent::ZoomStep(factor) => {
                if let Some(ai) = self.ai_studio_ui.as_mut() {
                    ai.gpu_cache.zoom = (ai.gpu_cache.zoom * factor).clamp(0.05, 32.0);
                    ai.vm.zoom_pct = (ai.gpu_cache.zoom * 100.0).clamp(5.0, 3200.0).round();
                }
            }
            StudioDialogEvent::ZoomFit => {
                if let Some(ai) = self.ai_studio_ui.as_mut() {
                    let st = ai.last_stage_size;
                    ai.gpu_cache.zoom_to_fit(st);
                    ai.vm.zoom_pct = (ai.gpu_cache.zoom * 100.0).clamp(5.0, 3200.0).round();
                }
            }
        }
        Task::none()
    }

    pub(crate) fn handle_ai_studio_action(&mut self, action: String) -> Task<PainterMsg> {
        let active_mid = self.ai_studio_ui.as_ref().and_then(|a| a.active_model_id.clone());
        if let Ok(mut guard) = self.session.lock() {
            match action.as_str() {
                "model_download" => {
                    if let Some(mid) = active_mid {
                        let _ = guard.execute(CommandInvocation::new(
                            "painter.ai.model.download",
                            serde_json::json!({ "model_id": mid }),
                        ));
                    }
                }
                "model_warmup" => {
                    if let Some(mid) = active_mid {
                        let _ = guard.execute(CommandInvocation::new(
                            "painter.ai.warmup",
                            serde_json::json!({ "model_id": mid }),
                        ));
                    }
                }
                "model_unload" => {
                    let params = match active_mid {
                        Some(mid) => serde_json::json!({ "model_id": mid }),
                        None => serde_json::json!({}),
                    };
                    let _ = guard.execute(CommandInvocation::new("painter.ai.unload", params));
                }
                "open_models" => {
                    let _ = guard.execute(CommandInvocation::new("painter.dialog.aiModels", serde_json::json!({})));
                }
                _ => {
                    let _ = guard.execute(CommandInvocation::new(
                        "painter.filter.aiStudio.action",
                        serde_json::json!({ "action": action }),
                    ));
                }
            }
        }
        self.sync_ai_studio_ui_from_session();
        self.sync_ai_models_ui_from_session();
        Task::none()
    }

    pub(crate) fn handle_ai_studio_stage_pointer(&mut self, ev: StagePointerEvent) -> Task<PainterMsg> {
        let Some(ai) = self.ai_studio_ui.as_mut() else {
            return Task::none();
        };
        ai.last_stage_size = ev.stage_size;
        match ev.kind {
            StagePointerKind::SplitDividerDragged(ratio) => {
                ai.split_ratio = ratio;
                ai.vm.split_ratio = ratio;
                if let Ok(mut guard) = self.session.lock()
                    && let Ok(ps) = guard.slot_mut::<PainterState>()
                    && let Some(sess) = ps.active_ai_studio.as_mut()
                {
                    sess.split_ratio = ratio;
                }
            }
            StagePointerKind::Pressed(btn) => {
                if btn == mouse::Button::Middle
                    || (btn == mouse::Button::Left && (self.space_held || ai.active_tool == AiStudioTool::Hand))
                {
                    ai.panning = true;
                    ai.last_stage_pt = Some(ev.stage_pos);
                } else if btn == mouse::Button::Left && ai.active_tool == AiStudioTool::Zoom {
                    let factor = if self.modifiers.alt() { 0.8 } else { 1.25 };
                    ai.gpu_cache.zoom = (ai.gpu_cache.zoom * factor).clamp(0.05, 32.0);
                    ai.vm.zoom_pct = (ai.gpu_cache.zoom * 100.0).clamp(5.0, 3200.0).round();
                } else if btn == mouse::Button::Left && ai.active_tool.is_mask_brush() {
                    ai.dragging_mask = true;
                    ai.last_doc_pt = Some(ev.doc_pos);
                    if let Ok(mut guard) = self.session.lock()
                        && let Ok(ps) = guard.slot_mut::<PainterState>()
                        && let Some(sess) = ps.active_ai_studio.as_mut()
                    {
                        let dirty = sess.paint_mask_begin(ev.doc_pos[0], ev.doc_pos[1]);
                        ai.sync_mask_tiles(&sess.mask_alpha, sess.doc_width, sess.doc_height, dirty);
                        ai.live_preview = sess.live_preview;
                        ai.vm.live_preview = sess.live_preview;
                        ai.has_mask = sess.has_mask();
                        ai.view_mode = sess.view_mode;
                        ai.vm.view_mode = sess.view_mode;
                        ai.session_rev = sess.revision;
                    }
                }
            }
            StagePointerKind::Moved => {
                if ai.panning
                    && let Some(prev) = ai.last_stage_pt
                {
                    ai.gpu_cache.pan[0] += ev.stage_pos.x - prev.x;
                    ai.gpu_cache.pan[1] += ev.stage_pos.y - prev.y;
                    ai.last_stage_pt = Some(ev.stage_pos);
                } else if ai.dragging_mask {
                    let prev = ai.last_doc_pt.unwrap_or(ev.doc_pos);
                    ai.last_doc_pt = Some(ev.doc_pos);
                    if let Ok(mut guard) = self.session.lock()
                        && let Ok(ps) = guard.slot_mut::<PainterState>()
                        && let Some(sess) = ps.active_ai_studio.as_mut()
                    {
                        let dirty = sess.paint_mask_continue(prev, ev.doc_pos);
                        ai.sync_mask_tiles(&sess.mask_alpha, sess.doc_width, sess.doc_height, dirty);
                        ai.has_mask = sess.has_mask();
                        ai.session_rev = sess.revision;
                    }
                }
            }
            StagePointerKind::Released(_) => {
                ai.panning = false;
                ai.dragging_mask = false;
                ai.last_stage_pt = None;
                ai.last_doc_pt = None;
            }
            StagePointerKind::Scrolled(delta) => {
                let dy = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => y,
                    mouse::ScrollDelta::Pixels { y, .. } => y / 24.0,
                };
                if dy.abs() > 1e-4 {
                    let factor = if dy > 0.0 { 1.15 } else { 1.0 / 1.15 };
                    ai.gpu_cache.zoom = (ai.gpu_cache.zoom * factor).clamp(0.05, 32.0);
                    ai.vm.zoom_pct = (ai.gpu_cache.zoom * 100.0).clamp(5.0, 3200.0).round();
                }
            }
            StagePointerKind::ScrollbarPan(delta) => {
                ai.gpu_cache.pan[0] += delta[0];
                ai.gpu_cache.pan[1] += delta[1];
            }
            StagePointerKind::TouchCancelStroke | StagePointerKind::TouchTransform { .. } => {
                ai.panning = false;
                ai.last_stage_pt = None;
            }
        }
        Task::none()
    }

    pub(crate) fn try_ai_studio_key(&mut self, key: &keyboard::Key, modifiers: keyboard::Modifiers) -> bool {
        if self.ai_studio_ui.is_none() {
            return false;
        }
        match key {
            keyboard::Key::Named(keyboard::key::Named::Escape) => {
                let _ = self.handle_ai_studio_event(StudioDialogEvent::Cancel);
                return true;
            }
            keyboard::Key::Named(keyboard::key::Named::Enter) => {
                if self.ai_studio_ui.as_ref().is_some_and(|a| a.vm.can_apply) {
                    let _ = self.handle_ai_studio_event(StudioDialogEvent::Apply);
                }
                return true;
            }
            keyboard::Key::Character(c) => {
                let ch = c.as_str();
                if ch == "\\" {
                    if let Some(ai) = self.ai_studio_ui.as_mut() {
                        ai.peek_before = true;
                    }
                    return true;
                }
                if modifiers.command() && ch.eq_ignore_ascii_case("z") {
                    let ev = if modifiers.shift() { StudioDialogEvent::Redo } else { StudioDialogEvent::Undo };
                    let _ = self.handle_ai_studio_event(ev);
                    return true;
                }
                if !modifiers.command() && !modifiers.alt() {
                    let tool = match ch.to_ascii_lowercase().as_str() {
                        "b" => Some(AiStudioTool::WatermarkBrush),
                        "e" => Some(AiStudioTool::WatermarkEraser),
                        "h" => Some(AiStudioTool::Hand),
                        "z" => Some(AiStudioTool::Zoom),
                        _ => None,
                    };
                    if let Some(t) = tool
                        && self.ai_studio_ui.as_ref().is_some_and(|a| a.active_mode.allows_tool(t))
                    {
                        let _ = self.handle_ai_studio_event(StudioDialogEvent::SelectTool(t.id().to_string()));
                        return true;
                    }
                }
            }
            _ => {}
        }
        true
    }

    pub(crate) fn try_ai_studio_key_release(&mut self, key: &keyboard::Key) -> bool {
        if let (Some(ai), keyboard::Key::Character(c)) = (self.ai_studio_ui.as_mut(), key)
            && c.as_str() == "\\"
        {
            ai.peek_before = false;
            return true;
        }
        false
    }
}

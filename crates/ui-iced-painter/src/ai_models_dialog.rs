//! Standalone `L6` `AI Models…` manager modal overlay.
//!
//! Lists all cataloged ONNX models grouped by category with live download progress / warm-up
//! status, warm-up policy selector, offline `.onnx` import, and per-model lifecycle actions.

use iced::widget::{Space, button, column, container, pick_list, row, scrollable, text};
use iced::{Alignment, Element, Length, Padding, Size, Task, keyboard};
use photon_painter_engine::painter::ai_runtime_slot::{
    AiModelLifecycle, AiModelRow, AiRuntimeSlot, collect_ai_model_rows, warmup_policy_id,
};
use photon_painter_engine::{ButtonVariant, CommandInvocation, IconId, UiState, format_bytes_human};
use photon_painter_system_dialog::{SystemDialogKind, SystemDialogResult, SystemDialogSpec, run_open_file_async};
use photon_painter_ui_iced_kit::{ThemeTokens, kit::modal_overlay, vector_icon_widget};
use photon_painter_ui_kit::{ButtonSize, DialogMetrics};

use crate::PainterApp;
use crate::components::workspace::PainterMsg;

/// User actions emitted by the `AI Models…` modal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AiModelsAction {
    Close,
    SetPolicy(&'static str),
    UnloadAll,
    Download(&'static str),
    Cancel(&'static str),
    Warmup(&'static str),
    Unload(&'static str),
    Delete(&'static str),
    Import(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PolicyChoice {
    id: &'static str,
    label: String,
}

impl std::fmt::Display for PolicyChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

#[derive(Clone, Debug)]
struct AiModelsLabels {
    title: String,
    group_rembg: String,
    group_inpaint: String,
    policy_label: String,
    policy_on_open: String,
    policy_idle: String,
    policy_on_demand: String,
    unload_all: String,
    download: String,
    import: String,
    cancel: String,
    warmup: String,
    unload: String,
    delete: String,
    retry: String,
    close: String,
    import_title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RenderedModelRow {
    id: &'static str,
    name: String,
    meta: String,
    status: String,
    is_rembg: bool,
    lifecycle: AiModelLifecycle,
}

/// Active `L6` UI state for the `AI Models…` modal dialog.
pub(crate) struct AiModelsUiState {
    rows: Vec<RenderedModelRow>,
    policy_id: &'static str,
    labels: AiModelsLabels,
    error: Option<String>,
}

fn compact_btn<'a>(
    tokens: ThemeTokens,
    label: String,
    variant: ButtonVariant,
    action: AiModelsAction,
) -> Element<'a, PainterMsg> {
    let pad = ButtonSize::Compact.padding();
    button(
        container(text(label).size(ButtonSize::Compact.font_size(&tokens.raw)).wrapping(text::Wrapping::None))
            .height(Length::Fill)
            .align_y(Alignment::Center),
    )
    .height(Length::Fixed(ButtonSize::Compact.min_height()))
    .padding([0, pad[0] as u16])
    .style(move |_, st| tokens.button_style(st, variant, false))
    .on_press(PainterMsg::AiModels(action))
    .into()
}

fn row_actions<'a>(tokens: ThemeTokens, labels: &AiModelsLabels, item: &RenderedModelRow) -> Element<'a, PainterMsg> {
    let id = item.id;
    match item.lifecycle {
        AiModelLifecycle::NotInstalled => row![
            compact_btn(tokens, labels.download.clone(), ButtonVariant::Primary, AiModelsAction::Download(id)),
            compact_btn(tokens, labels.import.clone(), ButtonVariant::Secondary, AiModelsAction::Import(id)),
        ]
        .spacing(4)
        .into(),
        AiModelLifecycle::Downloading(_) => {
            compact_btn(tokens, labels.cancel.clone(), ButtonVariant::Secondary, AiModelsAction::Cancel(id))
        }
        AiModelLifecycle::Busy => Space::new().width(Length::Shrink).into(),
        AiModelLifecycle::Cold => row![
            compact_btn(tokens, labels.warmup.clone(), ButtonVariant::Secondary, AiModelsAction::Warmup(id)),
            compact_btn(tokens, labels.delete.clone(), ButtonVariant::Danger, AiModelsAction::Delete(id)),
        ]
        .spacing(4)
        .into(),
        AiModelLifecycle::Ready => row![
            compact_btn(tokens, labels.unload.clone(), ButtonVariant::Secondary, AiModelsAction::Unload(id)),
            compact_btn(tokens, labels.delete.clone(), ButtonVariant::Danger, AiModelsAction::Delete(id)),
        ]
        .spacing(4)
        .into(),
        AiModelLifecycle::Failed => row![
            compact_btn(tokens, labels.retry.clone(), ButtonVariant::Secondary, AiModelsAction::Warmup(id)),
            compact_btn(tokens, labels.delete.clone(), ButtonVariant::Danger, AiModelsAction::Delete(id)),
        ]
        .spacing(4)
        .into(),
    }
}

fn model_group<'a>(
    tokens: ThemeTokens,
    labels: &AiModelsLabels,
    heading: String,
    items: &[RenderedModelRow],
    is_rembg: bool,
) -> Element<'a, PainterMsg> {
    let mut col = column![text(heading).size(12.0).color(tokens.text_muted)].spacing(6).width(Length::Fill);
    for item in items.iter().filter(|r| r.is_rembg == is_rembg) {
        let info = column![
            text(item.name.clone()).size(13.0).color(tokens.text).wrapping(text::Wrapping::None),
            text(format!("{} · {}", item.meta, item.status)).size(11.0).color(tokens.text_muted),
        ]
        .spacing(2)
        .width(Length::Fill);
        let card_row = container(
            row![info, row_actions(tokens, labels, item)].spacing(8).align_y(Alignment::Center).width(Length::Fill),
        )
        .padding([8, 10])
        .width(Length::Fill)
        .style(move |_| tokens.dialog_header_style());
        col = col.push(card_row);
    }
    col.into()
}

/// Renders the `AI Models…` modal over `underlay` inside an input-blocking backdrop.
pub(crate) fn view_ai_models_overlay<'a>(
    tokens: ThemeTokens,
    st: &'a AiModelsUiState,
    window_size: Size,
    underlay: Element<'a, PainterMsg>,
) -> Element<'a, PainterMsg> {
    let max_w = (window_size.width - 24.0).max(280.0);
    let max_h = (window_size.height - 24.0).max(220.0);
    let dlg_w = (window_size.width - 48.0).min(640.0).max(320.0_f32.min(max_w)).min(max_w);
    let dlg_h = (window_size.height - 48.0).min(520.0).max(260.0_f32.min(max_h)).min(max_h);
    let metrics = DialogMetrics::from_tokens(&tokens.raw);

    let close_icon = button(vector_icon_widget(IconId::Close, 14.0, tokens.text))
        .width(Length::Fixed(24.0))
        .height(Length::Fixed(24.0))
        .padding(4)
        .style(move |_, s| tokens.button_style(s, ButtonVariant::Ghost, false))
        .on_press(PainterMsg::AiModels(AiModelsAction::Close));

    let header = container(
        row![
            text(st.labels.title.clone()).size(metrics.title_font_size).color(tokens.text).width(Length::Fill),
            close_icon,
        ]
        .align_y(Alignment::Center)
        .spacing(8),
    )
    .padding(Padding { top: 8.0, right: 10.0, bottom: 8.0, left: 14.0 })
    .width(Length::Fill)
    .style(move |_| tokens.dialog_header_style());

    let choices = vec![
        PolicyChoice { id: "on_studio_open", label: st.labels.policy_on_open.clone() },
        PolicyChoice { id: "idle_after_startup", label: st.labels.policy_idle.clone() },
        PolicyChoice { id: "on_demand", label: st.labels.policy_on_demand.clone() },
    ];
    let selected = choices.iter().find(|c| c.id == st.policy_id).cloned();
    let policy_picker = pick_list(choices, selected, |c| PainterMsg::AiModels(AiModelsAction::SetPolicy(c.id)))
        .text_size(12.0)
        .padding([4, 8])
        .width(Length::Fill)
        .style(move |_, s| tokens.pick_list_style(s))
        .menu_style(move |_| tokens.pick_menu_style());

    let controls = container(
        row![
            text(st.labels.policy_label.clone()).size(12.0).color(tokens.text_muted),
            policy_picker,
            compact_btn(tokens, st.labels.unload_all.clone(), ButtonVariant::Secondary, AiModelsAction::UnloadAll),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([8, 14])
    .width(Length::Fill);

    let mut body_col = column![
        model_group(tokens, &st.labels, st.labels.group_rembg.clone(), &st.rows, true),
        model_group(tokens, &st.labels, st.labels.group_inpaint.clone(), &st.rows, false),
    ]
    .spacing(12)
    .padding(Padding { top: 4.0, right: 14.0, bottom: 10.0, left: 14.0 })
    .width(Length::Fill);

    if let Some(err) = st.error.as_ref() {
        body_col = column![
            container(text(err.clone()).size(12.0).color(tokens.text))
                .padding([6, 10])
                .width(Length::Fill)
                .style(move |_| tokens.popup_style()),
            body_col,
        ]
        .spacing(6);
    }

    let body = scrollable(body_col).width(Length::Fill).height(Length::Fill);

    let close_btn = button(
        container(text(st.labels.close.clone()).size(12.5).wrapping(text::Wrapping::None))
            .height(Length::Fill)
            .align_y(Alignment::Center),
    )
    .height(Length::Fixed(ButtonSize::Standard.min_height()))
    .padding([0, 14])
    .style(move |_, s| tokens.button_style(s, ButtonVariant::Secondary, false))
    .on_press(PainterMsg::AiModels(AiModelsAction::Close));

    let footer = container(row![Space::new().width(Length::Fill), close_btn].align_y(Alignment::Center))
        .padding([8, 14])
        .width(Length::Fill)
        .style(move |_| tokens.dialog_footer_style());

    let div = || container(Space::new().height(1.0)).width(Length::Fill).style(move |_| tokens.divider_style());
    let card = container(column![header, div(), controls, body, div(), footer].height(Length::Fill))
        .width(Length::Fixed(dlg_w))
        .height(Length::Fixed(dlg_h))
        .style(move |_| tokens.dialog_style())
        .into();

    modal_overlay(tokens, underlay, card, None, Some([dlg_w, dlg_h]), window_size)
}

fn render_rows(raw: &[AiModelRow], tr: &dyn Fn(&str) -> String) -> Vec<RenderedModelRow> {
    raw.iter()
        .map(|r| {
            let st_label = tr(r.status_key);
            let status = match r.status_detail.as_deref() {
                Some(d) => format!("{st_label} ({d})"),
                None => st_label,
            };
            RenderedModelRow {
                id: r.id,
                name: tr(r.name_key),
                meta: format!("{} · {}", format_bytes_human(r.size_bytes), r.license),
                status,
                is_rembg: r.is_rembg,
                lifecycle: r.lifecycle,
            }
        })
        .collect()
}

fn build_labels(tr: &dyn Fn(&str) -> String) -> AiModelsLabels {
    AiModelsLabels {
        title: tr("painter.ai_models.title"),
        group_rembg: tr("painter.ai_models.group.rembg"),
        group_inpaint: tr("painter.ai_models.group.inpaint"),
        policy_label: tr("painter.ai_studio.warmup.policy"),
        policy_on_open: tr("painter.ai_studio.warmup.on_studio_open"),
        policy_idle: tr("painter.ai_studio.warmup.idle_after_startup"),
        policy_on_demand: tr("painter.ai_studio.warmup.on_demand"),
        unload_all: tr("painter.ai_models.unload_all"),
        download: tr("painter.ai_models.download"),
        import: tr("painter.ai_models.import"),
        cancel: tr("painter.ai_models.cancel"),
        warmup: tr("painter.ai_studio.model.warmup"),
        unload: tr("painter.ai_studio.model.unload"),
        delete: tr("painter.ai_models.delete"),
        retry: tr("painter.ai_models.retry"),
        close: tr("painter.ai_models.close"),
        import_title: tr("painter.ai_models.import_title"),
    }
}

impl PainterApp {
    pub(crate) fn sync_ai_models_ui_from_session(&mut self) {
        let Ok(guard) = self.session.lock() else { return };
        let Ok(rt) = guard.slot::<AiRuntimeSlot>() else { return };
        if !rt.dialog_open {
            self.ai_models_ui = None;
            return;
        }
        let Ok(ui) = guard.slot::<UiState>() else { return };
        let tr = |k: &str| ui.i18n.tr(ui.locale, k);
        let rows = render_rows(&collect_ai_model_rows(rt), &tr);
        let policy_id = warmup_policy_id(rt);
        let labels = build_labels(&tr);
        let error = self.ai_models_ui.as_ref().and_then(|s| s.error.clone());
        self.ai_models_ui = Some(AiModelsUiState { rows, policy_id, labels, error });
    }

    pub(crate) fn poll_ai_models_status(&mut self) {
        let Some(current) = self.ai_models_ui.as_mut() else { return };
        let Ok(guard) = self.session.lock() else { return };
        let Ok(rt) = guard.slot::<AiRuntimeSlot>() else { return };
        let Ok(ui) = guard.slot::<UiState>() else { return };
        let tr = |k: &str| ui.i18n.tr(ui.locale, k);
        let next_rows = render_rows(&collect_ai_model_rows(rt), &tr);
        if current.rows != next_rows {
            current.rows = next_rows;
        }
    }

    pub(crate) fn handle_ai_models_action(&mut self, action: AiModelsAction) -> Task<PainterMsg> {
        if let AiModelsAction::Close = action {
            if let Ok(mut guard) = self.session.lock()
                && let Ok(rt) = guard.slot_mut::<AiRuntimeSlot>()
            {
                rt.dialog_open = false;
            }
            self.ai_models_ui = None;
            return Task::none();
        }
        if let AiModelsAction::Import(model_id) = action {
            let Some(req_id) = self.system_dialogs.begin(SystemDialogKind::OpenFile) else {
                return Task::none();
            };
            let title = self.ai_models_ui.as_ref().map(|s| s.labels.import_title.clone());
            return Task::perform(run_open_file_async(req_id, SystemDialogSpec::onnx_model(title)), move |res| {
                PainterMsg::AiModelImportFinished(model_id, res)
            });
        }
        let cmd = match action {
            AiModelsAction::SetPolicy(p) => {
                CommandInvocation::new("painter.ai.setWarmupPolicy", serde_json::json!({ "policy": p }))
            }
            AiModelsAction::UnloadAll => CommandInvocation::new("painter.ai.unload", serde_json::json!({})),
            AiModelsAction::Download(id) => {
                CommandInvocation::new("painter.ai.model.download", serde_json::json!({ "model_id": id }))
            }
            AiModelsAction::Cancel(id) => {
                CommandInvocation::new("painter.ai.model.cancelDownload", serde_json::json!({ "model_id": id }))
            }
            AiModelsAction::Warmup(id) => {
                CommandInvocation::new("painter.ai.warmup", serde_json::json!({ "model_id": id }))
            }
            AiModelsAction::Unload(id) => {
                CommandInvocation::new("painter.ai.unload", serde_json::json!({ "model_id": id }))
            }
            AiModelsAction::Delete(id) => {
                CommandInvocation::new("painter.ai.model.delete", serde_json::json!({ "model_id": id }))
            }
            AiModelsAction::Close | AiModelsAction::Import(_) => return Task::none(),
        };
        let err = self.session.lock().ok().and_then(|mut g| g.execute(cmd).err().map(|e| e.to_string()));
        if let Some(st) = self.ai_models_ui.as_mut() {
            st.error = err;
        }
        self.sync_ai_models_ui_from_session();
        self.poll_ai_studio_status();
        Task::none()
    }

    pub(crate) fn handle_ai_model_import_finished(&mut self, model_id: &'static str, res: SystemDialogResult) {
        if !self.system_dialogs.complete(res.id) {
            return;
        }
        let Some(path) = res.path else { return };
        let cmd = CommandInvocation::new(
            "painter.ai.model.import",
            serde_json::json!({ "model_id": model_id, "path": path }),
        );
        let err = self.session.lock().ok().and_then(|mut g| g.execute(cmd).err().map(|e| e.to_string()));
        if let Some(st) = self.ai_models_ui.as_mut() {
            st.error = err;
        }
        self.sync_ai_models_ui_from_session();
        self.poll_ai_studio_status();
    }

    pub(crate) fn try_ai_models_key(&mut self, key: &keyboard::Key) -> bool {
        if self.ai_models_ui.is_none() {
            return false;
        }
        if matches!(key, keyboard::Key::Named(keyboard::key::Named::Escape)) {
            let _ = self.handle_ai_models_action(AiModelsAction::Close);
        }
        true
    }
}

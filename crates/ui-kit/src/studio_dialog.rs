//! Pure layout metrics & localized view-model for 5-region Canvas Studio Dialogs (`L4`, zero GUI).

use photon_painter_engine_ui::{
    DesignTokens, DialogChoice, DialogFieldKind, DialogFieldSpec, I18nCatalog, IconId, Locale, StudioDialogState,
    StudioLeftMode, StudioViewMode,
};
use serde_json::Value;

use crate::dialog::DialogFieldModel;

/// Minimum guaranteed canvas stage width in pixels before sidebars auto-collapse.
pub const STUDIO_MIN_CANVAS_W: f32 = 300.0;
/// Viewport width below which wide sidebars auto-collapse to keep the canvas usable (`640×420`).
pub const STUDIO_COMPACT_BREAKPOINT_W: f32 = 720.0;
/// Viewport width below which sidebars switch from full desktop width to medium width.
pub const STUDIO_MEDIUM_BREAKPOINT_W: f32 = 960.0;

/// Standardized dimensions for 5-region Canvas Studio Dialogs (`Titlebar`, `Top Toolbar`,
/// `Left Sidebar`, `Center Stage`, `Right Accordion Sidebar`, `Footer`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StudioDialogMetrics {
    pub outer_margin: f32,
    pub compact_margin: f32,
    pub titlebar_height: f32,
    pub toolbar_height: f32,
    pub footer_height: f32,
    pub tool_rail_width: f32,
    pub left_panel_width: f32,
    pub left_panel_width_medium: f32,
    pub right_sidebar_width: f32,
    pub right_sidebar_width_medium: f32,
    pub radius: f32,
    pub border_width: f32,
    pub section_spacing: f32,
}

impl StudioDialogMetrics {
    pub const fn from_tokens(tokens: &DesignTokens) -> Self {
        Self {
            outer_margin: 16.0,
            compact_margin: 8.0,
            titlebar_height: 32.0,
            toolbar_height: 34.0,
            footer_height: 40.0,
            tool_rail_width: 44.0,
            left_panel_width: 216.0,
            left_panel_width_medium: 184.0,
            right_sidebar_width: 260.0,
            right_sidebar_width_medium: 212.0,
            radius: tokens.radius_md,
            border_width: 1.0,
            section_spacing: 6.0,
        }
    }

    /// Computes exact responsive geometry for all 5 regions inside `window_size`.
    ///
    /// Guarantees Titlebar + Top Toolbar + Footer remain 100% intact and the center canvas
    /// retains a positive, usable size even in compact `640×420` windows.
    pub fn resolve_layout(
        self,
        window_size: [f32; 2],
        left_mode: StudioLeftMode,
        left_collapsed: bool,
        right_collapsed: bool,
        maximized: bool,
    ) -> StudioDialogLayout {
        let win_w = window_size[0].max(320.0);
        let win_h = window_size[1].max(240.0);
        let compact = win_w < STUDIO_COMPACT_BREAKPOINT_W || win_h < 500.0;
        let medium = win_w < STUDIO_MEDIUM_BREAKPOINT_W;

        let margin = if maximized {
            0.0
        } else if compact {
            self.compact_margin
        } else {
            self.outer_margin
        };
        let outer_w = (win_w - margin * 2.0).max(280.0);
        let outer_h = (win_h - margin * 2.0).max(220.0);

        let desired_left = match left_mode {
            StudioLeftMode::ToolRail => self.tool_rail_width,
            StudioLeftMode::Panel => {
                if medium {
                    self.left_panel_width_medium
                } else {
                    self.left_panel_width
                }
            }
        };
        let desired_right = if medium { self.right_sidebar_width_medium } else { self.right_sidebar_width };

        let mut eff_left = if left_collapsed { 0.0 } else { desired_left };
        let mut eff_right = if right_collapsed { 0.0 } else { desired_right };
        let mut auto_collapsed_left = false;
        let mut auto_collapsed_right = false;

        // Auto-collapse right sidebar first on narrow/compact viewports to protect canvas width.
        if (compact || outer_w - eff_left - eff_right < STUDIO_MIN_CANVAS_W) && eff_right > 0.0 {
            eff_right = 0.0;
            auto_collapsed_right = true;
        }
        // Auto-collapse wide left Panel on compact viewports; compact ToolRail (44 px) fits if room allows.
        if eff_left > 0.0
            && ((compact && left_mode == StudioLeftMode::Panel) || outer_w - eff_left - eff_right < STUDIO_MIN_CANVAS_W)
        {
            eff_left = 0.0;
            auto_collapsed_left = true;
        }

        let chrome_h = self.titlebar_height + self.toolbar_height + self.footer_height + 3.0;
        let canvas_w = (outer_w - eff_left - eff_right).max(120.0);
        let canvas_h = (outer_h - chrome_h).max(80.0);

        StudioDialogLayout {
            outer_origin: [margin, margin],
            outer_size: [outer_w, outer_h],
            titlebar_height: self.titlebar_height,
            toolbar_height: self.toolbar_height,
            footer_height: self.footer_height,
            left_width: eff_left,
            right_width: eff_right,
            canvas_size: [canvas_w, canvas_h],
            auto_collapsed_left,
            auto_collapsed_right,
            radius: if maximized { 0.0 } else { self.radius },
        }
    }
}

/// Resolved pixel geometry for a 5-region Canvas Studio Dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StudioDialogLayout {
    pub outer_origin: [f32; 2],
    pub outer_size: [f32; 2],
    pub titlebar_height: f32,
    pub toolbar_height: f32,
    pub footer_height: f32,
    pub left_width: f32,
    pub right_width: f32,
    pub canvas_size: [f32; 2],
    pub auto_collapsed_left: bool,
    pub auto_collapsed_right: bool,
    pub radius: f32,
}

/// Localized tool button entry inside the left sidebar tool rail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StudioToolModel {
    pub id: String,
    pub icon: IconId,
    pub label: String,
    pub tooltip: String,
    pub active: bool,
    pub enabled: bool,
}

/// Localized collapsible accordion section inside the right sidebar.
#[derive(Clone, Debug, PartialEq)]
pub struct StudioSectionModel {
    pub id: String,
    pub title: String,
    pub expanded: bool,
    pub fields: Vec<DialogFieldModel>,
}

/// Localized static chrome labels for the 5-region Canvas Studio Dialog shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StudioDialogChromeLabels {
    pub reset: String,
    pub preview: String,
    pub apply: String,
    pub cancel: String,
    pub undo: String,
    pub redo: String,
    pub toggle_left: String,
    pub toggle_right: String,
    pub maximize: String,
    pub close: String,
    pub zoom_fit: String,
    pub view_modes: Vec<(StudioViewMode, String)>,
}

impl StudioDialogChromeLabels {
    pub fn resolve(i18n: &I18nCatalog, locale: Locale) -> Self {
        let tr = |k: &str| i18n.tr(locale, k);
        Self {
            reset: tr("painter.studio.reset"),
            preview: tr("painter.studio.preview"),
            apply: tr("painter.studio.apply"),
            cancel: tr("painter.studio.cancel"),
            undo: tr("ui.history.undo"),
            redo: tr("ui.history.redo"),
            toggle_left: tr("painter.studio.toggle_left"),
            toggle_right: tr("painter.studio.toggle_right"),
            maximize: tr("painter.studio.maximize"),
            close: tr("ui.button.close"),
            zoom_fit: tr("painter.studio.zoom_fit"),
            view_modes: StudioViewMode::ALL.iter().map(|&m| (m, tr(m.label_key()))).collect(),
        }
    }
}

/// Complete localized view-model for rendering a 5-region Canvas Studio Dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct StudioDialogViewModel {
    pub id: u64,
    pub kind: String,
    pub title: String,
    pub left_mode: StudioLeftMode,
    pub left_collapsed: bool,
    pub right_collapsed: bool,
    pub maximized: bool,
    pub view_mode: StudioViewMode,
    pub split_ratio: f32,
    pub live_preview: bool,
    pub zoom_pct: f32,
    pub can_undo: bool,
    pub can_redo: bool,
    pub can_apply: bool,
    pub error: Option<String>,
    pub tools: Vec<StudioToolModel>,
    pub top_controls: Vec<DialogFieldModel>,
    pub sections: Vec<StudioSectionModel>,
    pub labels: StudioDialogChromeLabels,
}

impl StudioDialogViewModel {
    /// Builds a localized view-model from [`StudioDialogState`] + [`I18nCatalog`].
    pub fn from_state(state: &StudioDialogState, i18n: &I18nCatalog, locale: Locale) -> Self {
        let title = state.resolved_title(i18n, locale);
        let tools = state
            .tools
            .iter()
            .map(|t| {
                let label = t.resolved_label(i18n, locale);
                let tooltip = match &t.shortcut {
                    Some(sc) if !sc.is_empty() => format!("{label} ({sc})"),
                    _ => label.clone(),
                };
                StudioToolModel {
                    id: t.id.clone(),
                    icon: t.icon,
                    label,
                    tooltip,
                    active: t.active || t.id == state.active_tool_id,
                    enabled: t.enabled,
                }
            })
            .collect();

        let top_controls =
            state.top_controls.iter().map(|spec| resolve_field_model(spec, &state.fields, i18n, locale)).collect();

        let sections = state
            .sections
            .iter()
            .map(|sec| StudioSectionModel {
                id: sec.id.clone(),
                title: sec.resolved_title(i18n, locale),
                expanded: sec.expanded,
                fields: sec.fields.iter().map(|spec| resolve_field_model(spec, &state.fields, i18n, locale)).collect(),
            })
            .collect();

        let error = state.error.as_ref().map(|e| format!("{}: {e}", i18n.tr(locale, "ui.error.prefix")));

        Self {
            id: state.id,
            kind: state.kind.clone(),
            title,
            left_mode: state.left_mode,
            left_collapsed: state.left_collapsed,
            right_collapsed: state.right_collapsed,
            maximized: state.maximized,
            view_mode: state.view_mode,
            split_ratio: StudioDialogState::clamp_split_ratio(state.split_ratio),
            live_preview: state.live_preview,
            zoom_pct: state.zoom_pct.clamp(5.0, 3200.0),
            can_undo: state.can_undo,
            can_redo: state.can_redo,
            can_apply: state.can_apply,
            error,
            tools,
            top_controls,
            sections,
            labels: StudioDialogChromeLabels::resolve(i18n, locale),
        }
    }
}

fn resolve_field_model(
    spec: &DialogFieldSpec,
    values: &std::collections::BTreeMap<String, Value>,
    i18n: &I18nCatalog,
    locale: Locale,
) -> DialogFieldModel {
    let label = spec.label_key.as_deref().map_or_else(|| spec.label.clone(), |k| i18n.tr(locale, k));
    let kind = match &spec.kind {
        DialogFieldKind::LocalizedSelect { options } => DialogFieldKind::LocalizedSelect {
            options: options
                .iter()
                .map(|o| DialogChoice { value: o.value.clone(), label: i18n.tr(locale, &o.label) })
                .collect(),
        },
        other => other.clone(),
    };
    let raw = values.get(&spec.key);
    let text_value = match raw {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    };
    let bool_value = raw.and_then(Value::as_bool).unwrap_or(false);
    let default_num = match kind {
        DialogFieldKind::Number { min, .. } => min,
        _ => 0.0,
    };
    let number_value = raw
        .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok())))
        .unwrap_or(default_num);
    DialogFieldModel {
        key: spec.key.clone(),
        label,
        kind,
        disabled: spec.disabled,
        text_value,
        bool_value,
        number_value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use photon_painter_engine_ui::{StudioSectionSpec, StudioToolItemSpec, UiThemeMode};
    use serde_json::json;

    #[test]
    fn studio_layout_desktop_keeps_all_five_regions_open() {
        let tokens = DesignTokens::from_mode(UiThemeMode::Dark);
        let m = StudioDialogMetrics::from_tokens(&tokens);
        let lay = m.resolve_layout([1440.0, 900.0], StudioLeftMode::ToolRail, false, false, false);
        assert_eq!(lay.outer_origin, [16.0, 16.0]);
        assert_eq!(lay.left_width, m.tool_rail_width);
        assert_eq!(lay.right_width, m.right_sidebar_width);
        assert!(!lay.auto_collapsed_left && !lay.auto_collapsed_right);
        assert!(lay.canvas_size[0] > 1000.0);
        assert!(lay.canvas_size[1] > 700.0);
    }

    #[test]
    fn studio_layout_compact_640x420_protects_chrome_and_canvas() {
        let tokens = DesignTokens::from_mode(UiThemeMode::Dark);
        let m = StudioDialogMetrics::from_tokens(&tokens);

        // ToolRail mode at 640x420: right sidebar auto-collapses, ToolRail (44px) stays, canvas >= 500px wide.
        let rail = m.resolve_layout([640.0, 420.0], StudioLeftMode::ToolRail, false, false, false);
        assert_eq!(rail.titlebar_height, m.titlebar_height);
        assert_eq!(rail.toolbar_height, m.toolbar_height);
        assert_eq!(rail.footer_height, m.footer_height);
        assert!(rail.auto_collapsed_right);
        assert_eq!(rail.right_width, 0.0);
        assert_eq!(rail.left_width, m.tool_rail_width);
        assert!(rail.canvas_size[0] >= 500.0);
        assert!(rail.canvas_size[1] >= 280.0);

        // Panel mode at 640x420: both wide sidebars auto-collapse so canvas spans full width.
        let panel = m.resolve_layout([640.0, 420.0], StudioLeftMode::Panel, false, false, false);
        assert!(panel.auto_collapsed_left && panel.auto_collapsed_right);
        assert_eq!(panel.left_width, 0.0);
        assert_eq!(panel.right_width, 0.0);
        assert!(panel.canvas_size[0] >= 600.0);
    }

    #[test]
    fn studio_layout_maximized_uses_full_viewport_with_zero_radius() {
        let tokens = DesignTokens::from_mode(UiThemeMode::Light);
        let m = StudioDialogMetrics::from_tokens(&tokens);
        let lay = m.resolve_layout([1280.0, 720.0], StudioLeftMode::Panel, false, false, true);
        assert_eq!(lay.outer_origin, [0.0, 0.0]);
        assert_eq!(lay.outer_size, [1280.0, 720.0]);
        assert_eq!(lay.radius, 0.0);
    }

    #[test]
    fn studio_view_model_resolves_tools_sections_and_fields() {
        let mut i18n = I18nCatalog::default();
        i18n.insert_batch(&[("test.title", "Liquify Studio", "Biến dạng ảnh"), ("test.size", "Brush Size", "Cỡ cọ")]);
        let mut st = StudioDialogState::new(1, "liquify", "Liquify", Some("test.title".into()), "cmd.apply");
        st.tools.push(StudioToolItemSpec {
            id: "warp".into(),
            icon: IconId::TransformWarp,
            label: "Warp".into(),
            label_key: None,
            shortcut: Some("W".into()),
            active: true,
            enabled: true,
        });
        st.sections.push(StudioSectionSpec {
            id: "brush".into(),
            title: "Brush".into(),
            title_key: None,
            expanded: true,
            fields: vec![DialogFieldSpec {
                key: "size".into(),
                label: "Size".into(),
                label_key: Some("test.size".into()),
                kind: DialogFieldKind::Number { min: 1.0, max: 500.0, step: 1.0 },
                disabled: false,
            }],
        });
        st.fields.insert("size".into(), json!(80.0));

        let vm_en = StudioDialogViewModel::from_state(&st, &i18n, Locale::En);
        assert_eq!(vm_en.title, "Liquify Studio");
        assert_eq!(vm_en.tools[0].tooltip, "Warp (W)");
        assert_eq!(vm_en.sections[0].fields[0].label, "Brush Size");
        assert!((vm_en.sections[0].fields[0].number_value - 80.0).abs() < 1e-6);

        let vm_vi = StudioDialogViewModel::from_state(&st, &i18n, Locale::Vi);
        assert_eq!(vm_vi.title, "Biến dạng ảnh");
        assert_eq!(vm_vi.sections[0].fields[0].label, "Cỡ cọ");
    }
}

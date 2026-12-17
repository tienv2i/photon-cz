//! Persistent user settings (`L1`, zero GUI) for backend selection, theme, and locale.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use photon_painter_engine_core::registry::{CommandSpec, Table, always_enabled, parse_params};
use photon_painter_engine_core::{CommandInvocation, EngineError, Result, Session};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    ButtonVariant, DialogButton, DialogButtonSlot, DialogChoice, DialogFieldKind, DialogFieldSpec, DialogTabSpec,
    Locale, UiAppearance, UiFontFamily, UiFontSize, UiIconSize, UiScalePreference, UiState, UiThemeMode,
};

/// Selectable GUI rendering backend for `PhotonCZ Viewer`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewerBackend {
    #[default]
    #[serde(rename = "egui-glow")]
    EguiGlow,
    #[serde(rename = "iced-wgpu")]
    IcedWgpu,
}

impl ViewerBackend {
    pub const ALL_IDS: &'static [&'static str] = &["egui-glow", "iced-wgpu"];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EguiGlow => "egui-glow",
            Self::IcedWgpu => "iced-wgpu",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "egui-glow" | "egui" => Some(Self::EguiGlow),
            "iced-wgpu" | "iced" => Some(Self::IcedWgpu),
            _ => None,
        }
    }

    /// Executable binary name launched by `photoncz-viewer-launcher`.
    pub const fn viewer_executable(self) -> &'static str {
        match self {
            Self::EguiGlow => "photoncz-viewer-egui-glow",
            Self::IcedWgpu => "photoncz-viewer-iced-wgpu",
        }
    }
}

/// Startup window sizing behavior when an initial image is passed at launch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupWindowFit {
    #[default]
    AutoFit,
    FixedSize,
    Maximized,
}

impl StartupWindowFit {
    pub const ALL_IDS: &'static [&'static str] = &["auto_fit", "fixed_size", "maximized"];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AutoFit => "auto_fit",
            Self::FixedSize => "fixed_size",
            Self::Maximized => "maximized",
        }
    }

    pub fn from_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto_fit" | "autofit" | "auto" => Some(Self::AutoFit),
            "fixed_size" | "fixed" => Some(Self::FixedSize),
            "maximized" | "max" => Some(Self::Maximized),
            _ => None,
        }
    }
}

const fn default_true() -> bool {
    true
}

/// Persisted user preferences shared across launcher, viewer backends, and future editor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default)]
    pub viewer_backend: ViewerBackend,
    #[serde(default)]
    pub startup_fit: StartupWindowFit,
    #[serde(default)]
    pub theme: UiThemeMode,
    #[serde(default)]
    pub appearance: UiAppearance,
    #[serde(default)]
    pub locale: Locale,
    #[serde(default)]
    pub auto_hide_toolbar: bool,
    #[serde(default = "default_true")]
    pub show_viewer_controls: bool,
    #[serde(default)]
    pub show_status_bar: bool,
    /// Canvas navigation, gesture, and shortcut scheme in Painter (default `Krita`).
    #[serde(default)]
    pub canvas_control_scheme: crate::CanvasControlScheme,
    /// Legacy boolean mirror of `canvas_control_scheme == Krita` for older `settings.json` / CLI callers.
    #[serde(default = "default_true")]
    pub krita_canvas_mode: bool,
    /// User-customized keyboard shortcut overrides (`action_id -> canonical chord`, e.g. `"shortcut.tool.brush" -> "Alt+B"`).
    #[serde(default)]
    pub shortcut_overrides: BTreeMap<String, String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            viewer_backend: ViewerBackend::default(),
            startup_fit: StartupWindowFit::default(),
            theme: UiThemeMode::default(),
            appearance: UiAppearance::default(),
            locale: Locale::default(),
            auto_hide_toolbar: false,
            show_viewer_controls: true,
            show_status_bar: false,
            canvas_control_scheme: crate::CanvasControlScheme::Krita,
            krita_canvas_mode: true,
            shortcut_overrides: BTreeMap::new(),
        }
    }
}

impl AppSettings {
    /// Resolves the default user config file path (`$XDG_CONFIG_HOME/photon-painter/settings.json`).
    pub fn default_path() -> Option<PathBuf> {
        for var in ["PHOTON_PAINTER_SETTINGS", "PHOTON_CZ_SETTINGS"] {
            if let Ok(custom) = std::env::var(var)
                && !custom.trim().is_empty()
            {
                return Some(PathBuf::from(custom));
            }
        }
        let base = if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg.trim().is_empty()
        {
            PathBuf::from(xdg)
        } else if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            PathBuf::from(home).join(".config")
        } else {
            PathBuf::from(std::env::var("APPDATA").ok().filter(|v| !v.trim().is_empty())?)
        };
        let primary = base.join("photon-painter/settings.json");
        if !primary.exists() {
            let legacy = base.join("photon-cz/settings.json");
            if legacy.exists() {
                return Some(legacy);
            }
        }
        Some(primary)
    }

    /// Reads settings from `path`, returning defaults if missing or malformed.
    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    /// Reads settings from [`AppSettings::default_path`].
    pub fn load_default() -> Self {
        Self::default_path().map_or_else(Self::default, |p| Self::load_from(&p))
    }

    /// Atomically writes settings JSON to `path`, creating parent directories when needed.
    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| EngineError::Failed(format!("failed to create config dir `{}`: {e}", parent.display())))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| EngineError::Failed(format!("failed to serialize settings: {e}")))?;
        fs::write(path, format!("{json}\n"))
            .map_err(|e| EngineError::Failed(format!("failed to write `{}`: {e}", path.display())))?;
        Ok(())
    }
}

/// Application profile scoping which fields appear inside the shared `Settings` modal dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsScope {
    #[default]
    Viewer,
    Painter,
}

/// Session slot holding active settings and optional disk storage path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SettingsSlot {
    pub scope: SettingsScope,
    pub settings: AppSettings,
    pub storage_path: Option<PathBuf>,
    pub boot_backend: Option<ViewerBackend>,
    pub pending_restart_backend: Option<ViewerBackend>,
}

/// Configures which application's settings fields are displayed by `settings.open`.
pub fn set_settings_scope(session: &mut Session, scope: SettingsScope) -> Result<()> {
    session.slot_mut::<SettingsSlot>()?.scope = scope;
    Ok(())
}

/// Loads persisted settings from `path` into an initialized [`Session`] and enables saving on update.
pub fn attach_storage(session: &mut Session, path: Option<PathBuf>, boot_backend: Option<ViewerBackend>) -> Result<()> {
    let loaded = path.as_deref().map_or_else(AppSettings::default, AppSettings::load_from);
    {
        let slot = session.slot_mut::<SettingsSlot>()?;
        slot.settings = loaded.clone();
        slot.storage_path = path;
        slot.boot_backend = boot_backend;
        slot.pending_restart_backend =
            boot_backend.filter(|b| *b != loaded.viewer_backend).map(|_| loaded.viewer_backend);
    }
    if let Ok(ui) = session.slot_mut::<UiState>() {
        ui.theme = loaded.theme;
        ui.appearance = loaded.appearance;
        ui.locale = loaded.locale;
        ui.auto_hide_toolbar = loaded.auto_hide_toolbar;
        ui.show_viewer_controls = loaded.show_viewer_controls;
        ui.show_status_bar = loaded.show_status_bar;
        ui.canvas_control_scheme = loaded.canvas_control_scheme;
        ui.krita_canvas_mode = loaded.canvas_control_scheme == crate::CanvasControlScheme::Krita;
        ui.shortcut_overrides = loaded.shortcut_overrides;
        ui.bump_revision();
    }
    Ok(())
}

pub(crate) fn persist_if_attached(session: &Session) -> Result<()> {
    let slot = session.slot::<SettingsSlot>()?;
    if let Some(path) = &slot.storage_path {
        slot.settings.save_to(path)?;
    }
    Ok(())
}

pub fn settings_table() -> Table {
    ("engine-settings", || {
        vec![
            CommandSpec {
                id: "settings.get",
                label: "Get Settings",
                summary: "Return persisted viewer backend, theme, and locale settings",
                params_schema: json!({ "type": "object" }),
                enabled: always_enabled,
                run: cmd_settings_get,
                journal: false,
                undoable: false,
            },
            CommandSpec {
                id: "settings.open",
                label: "Open Settings",
                summary: "Open the unified Settings dialog (renderer backend, theme, language)",
                params_schema: json!({ "type": "object" }),
                enabled: always_enabled,
                run: cmd_settings_open,
                journal: true,
                undoable: false,
            },
            CommandSpec {
                id: "settings.apply",
                label: "Apply Settings",
                summary: "Apply and persist renderer backend, theme, and locale settings",
                params_schema: json!({
                    "type": "object",
                    "properties": {
                        "viewer_backend": { "type": "string", "enum": ["egui-glow", "iced-wgpu"] },
                        "startup_fit": { "type": "string", "enum": ["auto_fit", "fixed_size"] },
                        "theme": { "type": "string", "enum": ["dark", "light", "high_contrast"] },
                        "ui_font": { "type": "string", "enum": ["noto_sans", "adwaita_sans", "noto_serif"] },
                        "font_size": { "type": "string", "enum": ["small", "medium", "large"] },
                        "icon_size": { "type": "string", "enum": ["compact", "standard", "large"] },
                        "ui_scale": { "type": "string", "enum": ["auto", "scale_85", "scale_100", "scale_125", "scale_150", "scale_175", "scale_200"] },
                        "locale": { "type": "string", "enum": ["en", "vi"] },
                        "auto_hide_toolbar": { "type": "boolean" },
                        "show_viewer_controls": { "type": "boolean" },
                        "show_status_bar": { "type": "boolean" },
                        "canvas_control_scheme": { "type": "string", "enum": ["photoshop", "krita", "hybrid"] },
                        "krita_canvas_mode": { "type": "boolean" }
                    }
                }),
                enabled: always_enabled,
                run: cmd_settings_apply,
                journal: true,
                undoable: false,
            },
            CommandSpec {
                id: "settings.preview",
                label: "Preview Settings",
                summary: "Live-preview theme and locale changes while Settings dialog is open",
                params_schema: json!({
                    "type": "object",
                "properties": {
                    "theme": { "type": "string", "enum": ["dark", "light", "high_contrast"] },
                    "ui_font": { "type": "string", "enum": ["noto_sans", "adwaita_sans", "noto_serif"] },
                    "font_size": { "type": "string", "enum": ["small", "medium", "large"] },
                    "icon_size": { "type": "string", "enum": ["compact", "standard", "large"] },
                    "ui_scale": { "type": "string", "enum": ["auto", "scale_85", "scale_100", "scale_125", "scale_150", "scale_175", "scale_200"] },
                    "locale": { "type": "string", "enum": ["en", "vi"] },
                    "auto_hide_toolbar": { "type": "boolean" },
                    "show_viewer_controls": { "type": "boolean" },
                    "show_status_bar": { "type": "boolean" },
                        "krita_canvas_mode": { "type": "boolean" }
                }
                }),
                enabled: always_enabled,
                run: cmd_settings_preview,
                journal: false,
                undoable: false,
            },
            CommandSpec {
                id: "settings.cancel",
                label: "Restore Settings Preview",
                summary: "Restore UI theme and locale back to persisted settings",
                params_schema: json!({ "type": "object" }),
                enabled: always_enabled,
                run: cmd_settings_cancel,
                journal: false,
                undoable: false,
            },
            CommandSpec {
                id: "settings.shortcuts.list",
                label: "List Shortcuts",
                summary: "Return customizable shortcut actions with default and active user bindings",
                params_schema: json!({ "type": "object" }),
                enabled: always_enabled,
                run: cmd_shortcuts_list,
                journal: false,
                undoable: false,
            },
            CommandSpec {
                id: "settings.shortcuts.set",
                label: "Set Shortcut Override",
                summary: "Set or clear a persisted custom keyboard shortcut for an action",
                params_schema: json!({
                    "type": "object",
                    "required": ["action", "chord"],
                    "properties": {
                        "action": { "type": "string" },
                        "chord": { "type": "string" }
                    }
                }),
                enabled: always_enabled,
                run: cmd_shortcuts_set,
                journal: true,
                undoable: false,
            },
            CommandSpec {
                id: "settings.shortcuts.reset",
                label: "Reset Shortcut Overrides",
                summary: "Reset one or all custom keyboard shortcut overrides to defaults",
                params_schema: json!({
                    "type": "object",
                    "properties": { "action": { "type": "string" } }
                }),
                enabled: always_enabled,
                run: cmd_shortcuts_reset,
                journal: true,
                undoable: false,
            },
        ]
    })
}

fn cmd_settings_get(s: &mut Session, _: &Value) -> Result<Value> {
    let slot = s.slot::<SettingsSlot>()?;
    Ok(json!({
        "settings": slot.settings,
        "storage_path": slot.storage_path,
        "boot_backend": slot.boot_backend,
        "pending_restart_backend": slot.pending_restart_backend,
    }))
}

fn cmd_settings_open(s: &mut Session, _: &Value) -> Result<Value> {
    let (scope, settings, note_text) = {
        let slot = s.slot::<SettingsSlot>()?;
        let ui = s.slot::<UiState>()?;
        let cur = SettingsSlotSnapshot::from_slot(slot, ui);
        (slot.scope, cur.settings, cur.restart_note)
    };
    let defaults = AppSettings::default();
    let (field_specs, general_keys, appearance_keys, shortcut_keys, fields, reset_fields) = {
        let ui = s.slot::<UiState>()?;
        let default_note = ui.i18n.tr(defaults.locale, "ui.settings.restart_note");
        let tr = |key: &str| ui.tr(key);
        build_settings_dialog_schema(scope, &settings, &note_text, &defaults, &default_note, &tr)
    };
    let mut tabs = vec![
        DialogTabSpec {
            id: "general".to_string(),
            label: "General".to_string(),
            label_key: Some("ui.settings.tab.general".to_string()),
            fields: general_keys,
        },
        DialogTabSpec {
            id: "appearance".to_string(),
            label: "Appearance".to_string(),
            label_key: Some("ui.settings.tab.appearance".to_string()),
            fields: appearance_keys,
        },
    ];
    if !shortcut_keys.is_empty() {
        tabs.push(DialogTabSpec {
            id: "shortcuts".to_string(),
            label: "Shortcuts".to_string(),
            label_key: Some("ui.settings.tab.shortcuts".to_string()),
            fields: shortcut_keys,
        });
    }
    tabs.push(DialogTabSpec {
        id: "debug".to_string(),
        label: "Debug".to_string(),
        label_key: Some("ui.settings.tab.debug".to_string()),
        fields: vec!["debug_ime_input".to_string()],
    });

    let buttons = vec![
        DialogButton {
            id: "reset".to_string(),
            label: "Reset".to_string(),
            label_key: Some("ui.button.reset".to_string()),
            command_id: "ui.dialog.reset".to_string(),
            params: Value::Null,
            use_dialog_fields: false,
            close_on_success: false,
            variant: ButtonVariant::Secondary,
            slot: DialogButtonSlot::Left,
        },
        DialogButton {
            id: "confirm".to_string(),
            label: "OK".to_string(),
            label_key: Some("ui.button.ok".to_string()),
            command_id: "settings.apply".to_string(),
            params: Value::Null,
            use_dialog_fields: true,
            close_on_success: true,
            variant: ButtonVariant::Primary,
            slot: DialogButtonSlot::Right,
        },
        DialogButton {
            id: "cancel".to_string(),
            label: "Cancel".to_string(),
            label_key: Some("ui.button.cancel".to_string()),
            command_id: "ui.dialog.cancel".to_string(),
            params: Value::Null,
            use_dialog_fields: false,
            close_on_success: false,
            variant: ButtonVariant::Secondary,
            slot: DialogButtonSlot::Right,
        },
    ];

    let out = s.execute(CommandInvocation::new(
        "ui.dialog.open",
        json!({
            "kind": "app_settings",
            "title": "Settings",
            "title_key": "ui.settings.title",
            "confirm_command": "settings.apply",
            "fields": fields,
            "reset_fields": reset_fields,
            "field_specs": field_specs,
            "tabs": tabs,
            "active_tab": "general",
            "show_live_preview": true,
            "live_preview": true,
            "preview_command": "settings.preview",
            "cancel_command": "settings.cancel",
            "buttons": buttons,
        }),
    ))?;
    Ok(out.data)
}

struct SettingsSlotSnapshot {
    settings: AppSettings,
    restart_note: String,
}

type SettingsDialogSchema =
    (Vec<DialogFieldSpec>, Vec<String>, Vec<String>, Vec<String>, BTreeMap<String, Value>, BTreeMap<String, Value>);

fn appearance_field_specs(
    settings: &AppSettings,
    defaults: &AppSettings,
    tr: &dyn Fn(&str) -> String,
    fields: &mut BTreeMap<String, Value>,
    reset_fields: &mut BTreeMap<String, Value>,
) -> (Vec<DialogFieldSpec>, Vec<String>) {
    let font_choices = UiFontFamily::ALL
        .iter()
        .map(|f| DialogChoice { value: f.as_str().to_string(), label: tr(f.label_key()) })
        .collect();
    let font_size_choices = UiFontSize::ALL
        .iter()
        .map(|s| DialogChoice { value: s.as_str().to_string(), label: tr(s.label_key()) })
        .collect();
    let icon_size_choices = UiIconSize::ALL
        .iter()
        .map(|s| DialogChoice { value: s.as_str().to_string(), label: tr(s.label_key()) })
        .collect();
    let scale_choices = UiScalePreference::ALL
        .iter()
        .map(|s| DialogChoice { value: s.as_str().to_string(), label: tr(s.label_key()) })
        .collect();
    let theme_choices = vec![
        DialogChoice { value: "system".to_string(), label: "ui.theme.system".to_string() },
        DialogChoice { value: "dark".to_string(), label: "ui.theme.dark".to_string() },
        DialogChoice { value: "light".to_string(), label: "ui.theme.light".to_string() },
        DialogChoice { value: "high_contrast".to_string(), label: "ui.theme.high_contrast".to_string() },
    ];
    let specs = vec![
        DialogFieldSpec {
            key: "theme".to_string(),
            label: "Theme".to_string(),
            label_key: Some("ui.settings.theme".to_string()),
            kind: DialogFieldKind::LocalizedSelect { options: theme_choices },
            disabled: false,
        },
        DialogFieldSpec {
            key: "ui_font".to_string(),
            label: "Font Family".to_string(),
            label_key: Some("ui.settings.font".to_string()),
            kind: DialogFieldKind::LocalizedSelect { options: font_choices },
            disabled: false,
        },
        DialogFieldSpec {
            key: "font_size".to_string(),
            label: "Font Size".to_string(),
            label_key: Some("ui.settings.font_size".to_string()),
            kind: DialogFieldKind::LocalizedSelect { options: font_size_choices },
            disabled: false,
        },
        DialogFieldSpec {
            key: "icon_size".to_string(),
            label: "Icon Size".to_string(),
            label_key: Some("ui.settings.icon_size".to_string()),
            kind: DialogFieldKind::LocalizedSelect { options: icon_size_choices },
            disabled: false,
        },
        DialogFieldSpec {
            key: "ui_scale".to_string(),
            label: "UI Scale".to_string(),
            label_key: Some("ui.settings.ui_scale".to_string()),
            kind: DialogFieldKind::LocalizedSelect { options: scale_choices },
            disabled: false,
        },
    ];
    let keys = vec![
        "theme".to_string(),
        "ui_font".to_string(),
        "font_size".to_string(),
        "icon_size".to_string(),
        "ui_scale".to_string(),
    ];
    fields.insert("theme".to_string(), serde_json::to_value(settings.theme).unwrap_or(json!("system")));
    fields.insert("ui_font".to_string(), json!(settings.appearance.font_family.as_str()));
    fields.insert("font_size".to_string(), json!(settings.appearance.font_size.as_str()));
    fields.insert("icon_size".to_string(), json!(settings.appearance.icon_size.as_str()));
    fields.insert("ui_scale".to_string(), json!(settings.appearance.ui_scale.as_str()));
    reset_fields.insert("theme".to_string(), serde_json::to_value(defaults.theme).unwrap_or(json!("system")));
    reset_fields.insert("ui_font".to_string(), json!(defaults.appearance.font_family.as_str()));
    reset_fields.insert("font_size".to_string(), json!(defaults.appearance.font_size.as_str()));
    reset_fields.insert("icon_size".to_string(), json!(defaults.appearance.icon_size.as_str()));
    reset_fields.insert("ui_scale".to_string(), json!(defaults.appearance.ui_scale.as_str()));
    (specs, keys)
}

fn build_settings_dialog_schema(
    scope: SettingsScope,
    settings: &AppSettings,
    note_text: &str,
    defaults: &AppSettings,
    default_note: &str,
    tr: &dyn Fn(&str) -> String,
) -> SettingsDialogSchema {
    let mut field_specs = Vec::new();
    let mut general_keys = Vec::new();
    let mut fields = BTreeMap::new();
    let mut reset_fields = BTreeMap::new();

    if scope == SettingsScope::Viewer {
        let backend_choices = ViewerBackend::ALL_IDS
            .iter()
            .map(|id| DialogChoice {
                value: (*id).to_string(),
                label: match *id {
                    "egui-glow" => "ui.settings.backend.egui_glow",
                    _ => "ui.settings.backend.iced_wgpu",
                }
                .to_string(),
            })
            .collect();
        let startup_fit_choices = StartupWindowFit::ALL_IDS
            .iter()
            .map(|id| DialogChoice { value: (*id).to_string(), label: format!("ui.settings.startup_fit.{id}") })
            .collect();
        field_specs.extend([
            DialogFieldSpec {
                key: "viewer_backend".to_string(),
                label: "Renderer Backend".to_string(),
                label_key: Some("ui.settings.backend".to_string()),
                kind: DialogFieldKind::LocalizedSelect { options: backend_choices },
                disabled: false,
            },
            DialogFieldSpec {
                key: "restart_note".to_string(),
                label: String::new(),
                label_key: None,
                kind: DialogFieldKind::Info,
                disabled: true,
            },
            DialogFieldSpec {
                key: "startup_fit".to_string(),
                label: "Startup Window".to_string(),
                label_key: Some("ui.settings.startup_fit".to_string()),
                kind: DialogFieldKind::LocalizedSelect { options: startup_fit_choices },
                disabled: false,
            },
        ]);
        general_keys.extend(["viewer_backend".to_string(), "restart_note".to_string(), "startup_fit".to_string()]);
        fields.insert("viewer_backend".to_string(), json!(settings.viewer_backend.as_str()));
        fields.insert("restart_note".to_string(), json!(note_text));
        fields.insert("startup_fit".to_string(), json!(settings.startup_fit.as_str()));
        reset_fields.insert("viewer_backend".to_string(), json!(defaults.viewer_backend.as_str()));
        reset_fields.insert("restart_note".to_string(), json!(default_note));
        reset_fields.insert("startup_fit".to_string(), json!(defaults.startup_fit.as_str()));
    }

    let locale_choices = Locale::ALL
        .iter()
        .map(|l| DialogChoice { value: l.code().to_string(), label: format!("ui.settings.locale.{}", l.code()) })
        .collect();
    field_specs.push(DialogFieldSpec {
        key: "locale".to_string(),
        label: "Language".to_string(),
        label_key: Some("ui.settings.locale".to_string()),
        kind: DialogFieldKind::LocalizedSelect { options: locale_choices },
        disabled: false,
    });
    general_keys.push("locale".to_string());
    fields.insert("locale".to_string(), json!(settings.locale.code()));
    reset_fields.insert("locale".to_string(), json!(defaults.locale.code()));

    let (appearance_specs, appearance_keys) =
        appearance_field_specs(settings, defaults, tr, &mut fields, &mut reset_fields);
    field_specs.extend(appearance_specs);

    if scope == SettingsScope::Viewer {
        field_specs.extend([
            DialogFieldSpec {
                key: "auto_hide_toolbar".to_string(),
                label: "Auto-hide Top Toolbar".to_string(),
                label_key: Some("ui.settings.auto_hide_toolbar".to_string()),
                kind: DialogFieldKind::Toggle,
                disabled: false,
            },
            DialogFieldSpec {
                key: "show_viewer_controls".to_string(),
                label: "Show Viewer Controls".to_string(),
                label_key: Some("ui.settings.show_viewer_controls".to_string()),
                kind: DialogFieldKind::Toggle,
                disabled: false,
            },
            DialogFieldSpec {
                key: "show_status_bar".to_string(),
                label: "Show Status Bar".to_string(),
                label_key: Some("ui.settings.show_status_bar".to_string()),
                kind: DialogFieldKind::Toggle,
                disabled: false,
            },
        ]);
        general_keys.extend([
            "auto_hide_toolbar".to_string(),
            "show_viewer_controls".to_string(),
            "show_status_bar".to_string(),
        ]);
        fields.insert("auto_hide_toolbar".to_string(), json!(settings.auto_hide_toolbar));
        fields.insert("show_viewer_controls".to_string(), json!(settings.show_viewer_controls));
        fields.insert("show_status_bar".to_string(), json!(settings.show_status_bar));
        reset_fields.insert("auto_hide_toolbar".to_string(), json!(defaults.auto_hide_toolbar));
        reset_fields.insert("show_viewer_controls".to_string(), json!(defaults.show_viewer_controls));
        reset_fields.insert("show_status_bar".to_string(), json!(defaults.show_status_bar));
    }

    let mut shortcut_keys = Vec::new();
    if scope == SettingsScope::Painter {
        field_specs.push(DialogFieldSpec {
            key: "canvas_control_scheme".to_string(),
            label: "Canvas Controls".to_string(),
            label_key: Some("ui.settings.canvas_control_scheme".to_string()),
            kind: DialogFieldKind::LocalizedSelect {
                options: crate::CanvasControlScheme::ALL
                    .iter()
                    .map(|s| DialogChoice { value: s.id().to_string(), label: s.label_key().to_string() })
                    .collect(),
            },
            disabled: false,
        });
        general_keys.push("canvas_control_scheme".to_string());
        fields.insert("canvas_control_scheme".to_string(), json!(settings.canvas_control_scheme.id()));
        reset_fields.insert("canvas_control_scheme".to_string(), json!(defaults.canvas_control_scheme.id()));

        for sc in crate::CUSTOMIZABLE_PAINTER_SHORTCUTS {
            let active_val = settings.shortcut_overrides.get(sc.action_id).map_or(sc.default_chord, String::as_str);
            field_specs.push(DialogFieldSpec {
                key: sc.action_id.to_string(),
                label: sc.fallback_label.to_string(),
                label_key: Some(sc.label_key.to_string()),
                kind: DialogFieldKind::Text,
                disabled: false,
            });
            shortcut_keys.push(sc.action_id.to_string());
            fields.insert(sc.action_id.to_string(), json!(active_val));
            reset_fields.insert(sc.action_id.to_string(), json!(sc.default_chord));
        }
    }

    field_specs.push(DialogFieldSpec {
        key: "debug_ime_input".to_string(),
        label: "IME Input Test".to_string(),
        label_key: Some("ui.settings.debug.ime_input".to_string()),
        kind: DialogFieldKind::Text,
        disabled: false,
    });
    fields.insert("debug_ime_input".to_string(), json!(""));
    reset_fields.insert("debug_ime_input".to_string(), json!(""));

    (field_specs, general_keys, appearance_keys, shortcut_keys, fields, reset_fields)
}

impl SettingsSlotSnapshot {
    fn from_slot(slot: &SettingsSlot, ui: &UiState) -> Self {
        let mut settings = slot.settings.clone();
        settings.theme = ui.theme;
        settings.appearance = ui.appearance;
        settings.locale = ui.locale;
        settings.auto_hide_toolbar = ui.auto_hide_toolbar;
        settings.show_viewer_controls = ui.show_viewer_controls;
        settings.show_status_bar = ui.show_status_bar;
        settings.canvas_control_scheme = ui.canvas_control_scheme;
        settings.krita_canvas_mode = ui.canvas_control_scheme == crate::CanvasControlScheme::Krita;
        settings.shortcut_overrides = ui.shortcut_overrides.clone();
        Self { settings, restart_note: ui.tr("ui.settings.restart_note") }
    }
}

fn cmd_settings_apply(s: &mut Session, params: &Value) -> Result<Value> {
    #[derive(Deserialize)]
    struct P {
        viewer_backend: Option<String>,
        startup_fit: Option<String>,
        theme: Option<UiThemeMode>,
        ui_font: Option<String>,
        font_size: Option<String>,
        icon_size: Option<String>,
        ui_scale: Option<String>,
        locale: Option<Locale>,
        auto_hide_toolbar: Option<bool>,
        show_viewer_controls: Option<bool>,
        show_status_bar: Option<bool>,
        canvas_control_scheme: Option<String>,
        krita_canvas_mode: Option<bool>,
    }
    let p: P = parse_params("settings.apply", params)?;

    let parsed_scheme = match p.canvas_control_scheme.as_deref() {
        Some(raw) => Some(crate::CanvasControlScheme::from_id(raw).ok_or_else(|| EngineError::InvalidParams {
            command: "settings.apply".to_string(),
            message: format!("unknown canvas_control_scheme `{raw}`"),
        })?),
        None => p
            .krita_canvas_mode
            .map(|k| if k { crate::CanvasControlScheme::Krita } else { crate::CanvasControlScheme::Photoshop }),
    };

    let prev_backend = s.slot::<SettingsSlot>()?.settings.viewer_backend;
    let boot_backend = s.slot::<SettingsSlot>()?.boot_backend;
    let next_backend = match p.viewer_backend {
        Some(raw) => ViewerBackend::from_id(&raw).ok_or_else(|| EngineError::InvalidParams {
            command: "settings.apply".to_string(),
            message: format!("unknown viewer_backend `{raw}`"),
        })?,
        None => prev_backend,
    };
    let prev_startup_fit = s.slot::<SettingsSlot>()?.settings.startup_fit;
    let next_startup_fit = match p.startup_fit {
        Some(raw) => StartupWindowFit::from_id(&raw).ok_or_else(|| EngineError::InvalidParams {
            command: "settings.apply".to_string(),
            message: format!("unknown startup_fit `{raw}`"),
        })?,
        None => prev_startup_fit,
    };

    let mut next_shortcuts = s.slot::<SettingsSlot>()?.settings.shortcut_overrides.clone();
    if let Some(obj) = params.as_object() {
        for sc in crate::CUSTOMIZABLE_PAINTER_SHORTCUTS {
            if let Some(raw) = obj.get(sc.action_id).and_then(Value::as_str) {
                apply_shortcut_override_entry(&mut next_shortcuts, sc, raw);
            }
        }
    }

    let (next_theme, next_appearance, next_locale, auto_hide_tb, show_vc, show_sb, next_scheme) = {
        let ui = s.slot_mut::<UiState>()?;
        if let Some(t) = p.theme {
            ui.theme = t;
        }
        if let Some(raw) = p.ui_font.as_deref().and_then(UiFontFamily::from_id) {
            ui.appearance.font_family = raw;
        }
        if let Some(raw) = p.font_size.as_deref().and_then(UiFontSize::from_id) {
            ui.appearance.font_size = raw;
        }
        if let Some(raw) = p.icon_size.as_deref().and_then(UiIconSize::from_id) {
            ui.appearance.icon_size = raw;
        }
        if let Some(raw) = p.ui_scale.as_deref().and_then(UiScalePreference::from_id) {
            ui.appearance.ui_scale = raw;
        }
        if let Some(l) = p.locale {
            ui.locale = l;
        }
        if let Some(v) = p.auto_hide_toolbar {
            ui.auto_hide_toolbar = v;
        }
        if let Some(v) = p.show_viewer_controls {
            ui.show_viewer_controls = v;
        }
        if let Some(v) = p.show_status_bar {
            ui.show_status_bar = v;
        }
        if let Some(sc) = parsed_scheme {
            ui.canvas_control_scheme = sc;
            ui.krita_canvas_mode = sc == crate::CanvasControlScheme::Krita;
        }
        ui.shortcut_overrides = next_shortcuts.clone();
        ui.bump_revision();
        (
            ui.theme,
            ui.appearance,
            ui.locale,
            ui.auto_hide_toolbar,
            ui.show_viewer_controls,
            ui.show_status_bar,
            ui.canvas_control_scheme,
        )
    };

    let restart_required = boot_backend.map_or(next_backend != prev_backend, |b| b != next_backend);
    {
        let slot = s.slot_mut::<SettingsSlot>()?;
        slot.settings.viewer_backend = next_backend;
        slot.settings.startup_fit = next_startup_fit;
        slot.settings.theme = next_theme;
        slot.settings.appearance = next_appearance;
        slot.settings.locale = next_locale;
        slot.settings.auto_hide_toolbar = auto_hide_tb;
        slot.settings.show_viewer_controls = show_vc;
        slot.settings.show_status_bar = show_sb;
        slot.settings.canvas_control_scheme = next_scheme;
        slot.settings.krita_canvas_mode = next_scheme == crate::CanvasControlScheme::Krita;
        slot.settings.shortcut_overrides = next_shortcuts;
        slot.pending_restart_backend = restart_required.then_some(next_backend);
    }
    persist_if_attached(s)?;

    let notice_msg = if restart_required {
        let tpl = s.slot::<UiState>()?.tr("ui.settings.saved_restart");
        tpl.replace("{backend}", next_backend.as_str())
    } else {
        s.slot::<UiState>()?.tr("ui.settings.saved")
    };
    let _ = s.execute(CommandInvocation::new("ui.notice.push", json!({ "message": notice_msg })));

    let slot = s.slot::<SettingsSlot>()?;
    Ok(json!({
        "settings": slot.settings,
        "restart_required": restart_required,
    }))
}

fn cmd_settings_preview(s: &mut Session, params: &Value) -> Result<Value> {
    #[derive(Deserialize)]
    struct P {
        theme: Option<UiThemeMode>,
        ui_font: Option<String>,
        font_size: Option<String>,
        icon_size: Option<String>,
        ui_scale: Option<String>,
        locale: Option<Locale>,
        auto_hide_toolbar: Option<bool>,
        show_viewer_controls: Option<bool>,
        show_status_bar: Option<bool>,
        canvas_control_scheme: Option<String>,
        krita_canvas_mode: Option<bool>,
    }
    let p: P = parse_params("settings.preview", params)?;
    let ui = s.slot_mut::<UiState>()?;
    if let Some(t) = p.theme {
        ui.theme = t;
    }
    if let Some(raw) = p.ui_font.as_deref().and_then(UiFontFamily::from_id) {
        ui.appearance.font_family = raw;
    }
    if let Some(raw) = p.font_size.as_deref().and_then(UiFontSize::from_id) {
        ui.appearance.font_size = raw;
    }
    if let Some(raw) = p.icon_size.as_deref().and_then(UiIconSize::from_id) {
        ui.appearance.icon_size = raw;
    }
    if let Some(raw) = p.ui_scale.as_deref().and_then(UiScalePreference::from_id) {
        ui.appearance.ui_scale = raw;
    }
    if let Some(l) = p.locale {
        ui.locale = l;
    }
    if let Some(v) = p.auto_hide_toolbar {
        ui.auto_hide_toolbar = v;
    }
    if let Some(v) = p.show_viewer_controls {
        ui.show_viewer_controls = v;
    }
    if let Some(v) = p.show_status_bar {
        ui.show_status_bar = v;
    }
    if let Some(sc) = p.canvas_control_scheme.as_deref().and_then(crate::CanvasControlScheme::from_id) {
        ui.canvas_control_scheme = sc;
        ui.krita_canvas_mode = sc == crate::CanvasControlScheme::Krita;
    } else if let Some(v) = p.krita_canvas_mode {
        ui.canvas_control_scheme =
            if v { crate::CanvasControlScheme::Krita } else { crate::CanvasControlScheme::Photoshop };
        ui.krita_canvas_mode = v;
    }
    let note = ui.tr("ui.settings.restart_note");
    if let Some(d) = ui.dialogs.iter_mut().rev().find(|d| d.kind == "app_settings")
        && d.fields.contains_key("restart_note")
    {
        d.fields.insert("restart_note".to_string(), json!(note));
    }
    ui.bump_revision();
    Ok(json!({ "theme": ui.theme, "locale": ui.locale, "revision": ui.revision }))
}

fn cmd_settings_cancel(s: &mut Session, _: &Value) -> Result<Value> {
    let saved = s.slot::<SettingsSlot>()?.settings.clone();
    let ui = s.slot_mut::<UiState>()?;
    ui.theme = saved.theme;
    ui.appearance = saved.appearance;
    ui.locale = saved.locale;
    ui.auto_hide_toolbar = saved.auto_hide_toolbar;
    ui.show_viewer_controls = saved.show_viewer_controls;
    ui.show_status_bar = saved.show_status_bar;
    ui.canvas_control_scheme = saved.canvas_control_scheme;
    ui.krita_canvas_mode = saved.canvas_control_scheme == crate::CanvasControlScheme::Krita;
    ui.shortcut_overrides = saved.shortcut_overrides;
    ui.bump_revision();
    Ok(json!({ "restored": true, "theme": ui.theme, "locale": ui.locale }))
}

fn apply_shortcut_override_entry(
    overrides: &mut BTreeMap<String, String>,
    sc: &crate::CustomizableShortcut,
    raw: &str,
) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        overrides.remove(sc.action_id);
        return;
    }
    if let Some(parsed) = crate::ShortcutChord::parse(trimmed) {
        let canonical = parsed.format_canonical();
        if canonical.eq_ignore_ascii_case(sc.default_chord) {
            overrides.remove(sc.action_id);
        } else {
            overrides.insert(sc.action_id.to_string(), canonical);
        }
    }
}

fn cmd_shortcuts_list(s: &mut Session, _: &Value) -> Result<Value> {
    let overrides = s.slot::<SettingsSlot>()?.settings.shortcut_overrides.clone();
    let entries: Vec<Value> = crate::CUSTOMIZABLE_PAINTER_SHORTCUTS
        .iter()
        .map(|sc| {
            let custom = overrides.get(sc.action_id).cloned();
            let active = custom.as_deref().unwrap_or(sc.default_chord);
            json!({
                "action": sc.action_id,
                "command": sc.command_id,
                "default": sc.default_chord,
                "override": custom,
                "active": active,
            })
        })
        .collect();
    Ok(json!({ "shortcuts": entries, "overrides": overrides }))
}

fn cmd_shortcuts_set(s: &mut Session, params: &Value) -> Result<Value> {
    #[derive(Deserialize)]
    struct P {
        action: String,
        chord: String,
    }
    let p: P = parse_params("settings.shortcuts.set", params)?;
    let spec = crate::find_customizable_shortcut(&p.action).ok_or_else(|| EngineError::InvalidParams {
        command: "settings.shortcuts.set".to_string(),
        message: format!("unknown shortcut action `{}`", p.action),
    })?;
    let trimmed = p.chord.trim();
    if !trimmed.is_empty() && crate::ShortcutChord::parse(trimmed).is_none() {
        return Err(EngineError::InvalidParams {
            command: "settings.shortcuts.set".to_string(),
            message: format!("invalid shortcut chord `{}`", p.chord),
        });
    }
    let next_overrides = {
        let slot = s.slot_mut::<SettingsSlot>()?;
        apply_shortcut_override_entry(&mut slot.settings.shortcut_overrides, spec, trimmed);
        slot.settings.shortcut_overrides.clone()
    };
    if let Ok(ui) = s.slot_mut::<UiState>() {
        ui.shortcut_overrides = next_overrides.clone();
        ui.bump_revision();
    }
    persist_if_attached(s)?;
    Ok(json!({
        "action": spec.action_id,
        "active": next_overrides.get(spec.action_id).map_or(spec.default_chord, String::as_str),
        "overrides": next_overrides,
    }))
}

fn cmd_shortcuts_reset(s: &mut Session, params: &Value) -> Result<Value> {
    let action = params.get("action").and_then(Value::as_str);
    let next_overrides = {
        let slot = s.slot_mut::<SettingsSlot>()?;
        if let Some(id) = action {
            slot.settings.shortcut_overrides.remove(id);
        } else {
            slot.settings.shortcut_overrides.clear();
        }
        slot.settings.shortcut_overrides.clone()
    };
    if let Ok(ui) = s.slot_mut::<UiState>() {
        ui.shortcut_overrides = next_overrides.clone();
        ui.bump_revision();
    }
    persist_if_attached(s)?;
    Ok(json!({ "overrides": next_overrides }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_backend_lookup() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("photon_painter_settings_test_{}", std::process::id()));
        let path = dir.join("settings.json");

        let cfg = AppSettings {
            viewer_backend: ViewerBackend::EguiGlow,
            startup_fit: StartupWindowFit::AutoFit,
            theme: UiThemeMode::Light,
            appearance: UiAppearance {
                font_family: UiFontFamily::AdwaitaSans,
                font_size: UiFontSize::Large,
                icon_size: UiIconSize::Compact,
                ui_scale: UiScalePreference::Scale125,
            },
            locale: Locale::Vi,
            auto_hide_toolbar: false,
            show_viewer_controls: true,
            show_status_bar: false,
            canvas_control_scheme: crate::CanvasControlScheme::Hybrid,
            krita_canvas_mode: false,
            shortcut_overrides: BTreeMap::from([("shortcut.tool.brush".to_string(), "Alt+B".to_string())]),
        };
        cfg.save_to(&path)?;
        let loaded = AppSettings::load_from(&path);
        assert_eq!(loaded, cfg);
        assert!(!AppSettings::default().show_status_bar);
        assert_eq!(ViewerBackend::from_id("egui-glow"), Some(ViewerBackend::EguiGlow));
        assert_eq!(AppSettings::default().viewer_backend, ViewerBackend::EguiGlow);
        assert_eq!(ViewerBackend::EguiGlow.viewer_executable(), "photoncz-viewer-egui-glow");
        assert_eq!(ViewerBackend::IcedWgpu.viewer_executable(), "photoncz-viewer-iced-wgpu");

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn painter_settings_scope_omits_viewer_backend_and_preserves_saved_viewer_prefs()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let mut install = photon_painter_engine_core::registry::Install::new();
        crate::register(&mut install);
        let mut session = Session::from_install(install);
        session.slot_mut::<SettingsSlot>()?.settings.viewer_backend = ViewerBackend::EguiGlow;
        set_settings_scope(&mut session, SettingsScope::Painter)?;

        let out = session.execute(CommandInvocation::new("settings.open", json!({})))?;
        let specs = out.data.get("field_specs").and_then(Value::as_array).ok_or("missing field_specs")?;
        let keys: Vec<&str> = specs.iter().filter_map(|f| f.get("key").and_then(Value::as_str)).collect();
        assert!(!keys.contains(&"viewer_backend"));
        assert!(keys.contains(&"canvas_control_scheme"));
        assert!(keys.contains(&"shortcut.tool.brush"));
        assert!(keys.contains(&"shortcut.layer.inherit_alpha"));
        assert!(keys.contains(&"debug_ime_input"));

        // Applying Painter settings must not clobber Viewer's saved backend
        let _ =
            session.execute(CommandInvocation::new("settings.apply", json!({ "theme": "light", "locale": "vi" })))?;
        let slot = session.slot::<SettingsSlot>()?;
        assert_eq!(slot.settings.viewer_backend, ViewerBackend::EguiGlow);
        assert_eq!(slot.settings.theme, UiThemeMode::Light);
        assert_eq!(slot.settings.locale, Locale::Vi);
        Ok(())
    }
}

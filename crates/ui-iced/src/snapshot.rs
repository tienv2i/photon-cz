//! Read-only UI + Viewer snapshot extracted from Engine Core and message types emitted by views.

use std::collections::BTreeMap;
use std::path::PathBuf;

use iced::futures::channel::mpsc;
use iced::widget::image::Handle;
use iced::{Point, Size, mouse, window};
use photon_cz_engine::{AppConfig, ControlStatus, DebugLogEntry, Session, UiState, ViewerState};
use photon_cz_system_dialog::SystemDialogResult;
use photon_cz_ui_iced_kit::{ControlLookup, KitEvent};
use photon_cz_ui_kit::ShortcutAction;
use serde_json::Value;

pub type TileKey = (u64, u8, u32, u32);
pub type TileEntry = (u32, u32, Handle);
pub type TileHandleMap = BTreeMap<TileKey, TileEntry>;
pub type ThumbHandleMap = BTreeMap<PathBuf, (u64, Handle)>;

/// Immutable view-model snapshot rendered by every synchronized GUI window.
#[derive(Clone)]
pub struct UiSnapshot {
    pub revision: u64,
    pub ui: UiState,
    pub viewer: ViewerState,
    pub image_handle: Option<Handle>,
    pub tile_handles: TileHandleMap,
    pub thumb_handles: ThumbHandleMap,
    pub canvas_pointer: Option<Point>,
    pub dialog_offset: [f32; 2],
    pub dialog_size: Option<[f32; 2]>,
    pub context_menu: Option<Point>,
    pub controls: Vec<ControlStatus>,
    pub config: AppConfig,
    pub debug_logs: Vec<DebugLogEntry>,
    pub dialog_field_values: BTreeMap<(u64, String), Value>,
    pub dialog_field_strings: BTreeMap<(u64, String), String>,
}

impl Default for UiSnapshot {
    fn default() -> Self {
        Self {
            revision: 1,
            ui: UiState::default(),
            viewer: ViewerState::default(),
            image_handle: None,
            tile_handles: BTreeMap::new(),
            thumb_handles: BTreeMap::new(),
            canvas_pointer: None,
            dialog_offset: [0.0, 0.0],
            dialog_size: None,
            context_menu: None,
            controls: Vec::new(),
            config: AppConfig::default(),
            debug_logs: Vec::new(),
            dialog_field_values: BTreeMap::new(),
            dialog_field_strings: BTreeMap::new(),
        }
    }
}

impl UiSnapshot {
    pub fn from_session(
        session: &Session,
        prev_handle: Option<(u64, Handle)>,
        tile_handles: TileHandleMap,
        prev_thumbs: &ThumbHandleMap,
        canvas_pointer: Option<Point>,
        dialog_offset: [f32; 2],
        dialog_size: Option<[f32; 2]>,
    ) -> Self {
        let ui = session.slot::<UiState>().cloned().unwrap_or_default();
        let viewer = session.slot::<ViewerState>().cloned().unwrap_or_default();
        let controls = ui.control_statuses(session);
        let config = session.slot::<AppConfig>().cloned().unwrap_or_default();
        let debug_logs = session.debug_logs().iter().cloned().collect();

        let image_handle = viewer.image.as_ref().map(|img| {
            if let Some((prev_gen, h)) = prev_handle
                && prev_gen == img.generation
            {
                return h;
            }
            Handle::from_rgba(img.overview_width, img.overview_height, img.rgba8.as_ref().clone())
        });

        let thumb_handles = prev_thumbs.clone();

        let mut dialog_field_values = BTreeMap::new();
        let mut dialog_field_strings = BTreeMap::new();
        for d in &ui.dialogs {
            for (k, v) in &d.fields {
                let s = match v {
                    Value::String(text) => text.clone(),
                    Value::Null => String::new(),
                    other => other.to_string(),
                };
                dialog_field_values.insert((d.id, k.clone()), v.clone());
                dialog_field_strings.insert((d.id, k.clone()), s);
            }
        }
        Self {
            revision: session.revision(),
            ui,
            viewer,
            image_handle,
            tile_handles,
            thumb_handles,
            canvas_pointer,
            dialog_offset,
            dialog_size,
            context_menu: None,
            controls,
            config,
            debug_logs,
            dialog_field_values,
            dialog_field_strings,
        }
    }

    pub fn control(&self, control_id: &str) -> Option<&ControlStatus> {
        self.controls.iter().find(|c| c.control_id == control_id)
    }

    pub fn is_ui_locked(&self) -> bool {
        !self.ui.dialogs.is_empty()
    }

    pub fn dialog_field_text(&self, dialog_id: u64, field: &str) -> &str {
        self.dialog_field_strings.get(&(dialog_id, field.to_string())).map_or("", String::as_str)
    }

    pub fn dialog_field_bool(&self, dialog_id: u64, field: &str) -> bool {
        self.dialog_field_values.get(&(dialog_id, field.to_string())).and_then(Value::as_bool).unwrap_or(false)
    }

    /// Formats the native OS window title synchronized with Engine Core state.
    pub fn window_title(&self, backend_tag: &str) -> String {
        match &self.viewer.image {
            Some(img) => format!(
                "PhotonCZ Viewer ({backend_tag}) — {} ({}x{}, {}) | {:.0}% | {:.0}°",
                img.name,
                img.width,
                img.height,
                img.mime_type,
                self.viewer.zoom * 100.0,
                self.viewer.rotation_deg
            ),
            None => format!("PhotonCZ Viewer ({backend_tag})"),
        }
    }
}

impl ControlLookup for UiSnapshot {
    fn control(&self, control_id: &str) -> Option<&ControlStatus> {
        self.control(control_id)
    }

    fn is_ui_locked(&self) -> bool {
        self.is_ui_locked()
    }
}

/// Messages produced by pure UI components and runtime subscriptions.
#[derive(Debug, Clone)]
pub enum UiMessage {
    Kit(KitEvent),
    SelectPlaylist { window_id: u64, index: usize },
    OpenContextMenu,
    ShortcutPressed { action: ShortcutAction, repeat: bool },
    AutoHidePointerMove(Point),
    CanvasScroll(mouse::ScrollDelta),
    CanvasDragStart,
    CanvasPointerMove(Point),
    CanvasPointerExit,
    CanvasDragEnd,
    DialogLivePreviewToggled { window_id: u64, dialog_id: u64, enabled: bool },
    DialogCancel { window_id: u64, dialog_id: u64 },
    GlobalPointerMove(Point),
    GlobalPointerReleased,
    DismissNotices { window_id: u64 },
    FilePicked(SystemDialogResult),
    SlideshowTick,
    RpcWakeReady(mpsc::Sender<u64>),
    EngineUpdated(u64),
    WindowOpened(window::Id),
    WindowResized(Size),
    WindowRescaled(window::Id),
    SystemScaleChanged(f32),
    WindowChrome(window::Id, photon_cz_ui_iced_kit::WindowChromeEvent),
    WindowClosed(window::Id),
    FrameTick,
    DebugScreenshotDone(photon_cz_ui_iced_kit::DebugScreenshotOutcome),
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use photon_cz_engine::{CommandInvocation, Session};
    use serde_json::json;

    use super::UiSnapshot;

    #[test]
    fn ui_snapshot_locks_background_while_modal_dialog_is_open() -> Result<(), Box<dyn std::error::Error>> {
        let mut session = Session::viewer();
        let empty = BTreeMap::new();
        assert!(
            !UiSnapshot::from_session(&session, None, BTreeMap::new(), &empty, None, [0.0, 0.0], None).is_ui_locked()
        );

        let _ = session
            .execute(CommandInvocation::new("ui.control.trigger", json!({ "control_id": "viewer.settings" })))?;
        assert!(
            UiSnapshot::from_session(&session, None, BTreeMap::new(), &empty, None, [0.0, 0.0], None).is_ui_locked()
        );

        let _ = session.execute(CommandInvocation::new("ui.dialog.cancel", json!({})))?;
        assert!(
            !UiSnapshot::from_session(&session, None, BTreeMap::new(), &empty, None, [0.0, 0.0], None).is_ui_locked()
        );
        Ok(())
    }
}

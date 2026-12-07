//! Shared domain-agnostic `iced` UI-Kit (`L5`) for `PhotonCZ Viewer (iced+wgpu)` and future `photon-cz-editor`.
//!
//! Provides unified [`ThemeTokens`], embedded `Noto Sans` font (zero system `fontdb`), [`ImageStage`],
//! modal dialog chrome, floating capsule pill bar, and `ui-kit`-backed controls with zero Viewer/Editor coupling.

pub mod color_picker;
pub mod image_stage;
pub mod kit;
pub mod pill;
pub mod studio;
pub mod theme;

use iced::Font;
use photon_cz_engine_ui::ControlStatus;
use serde_json::Value;

pub use image_stage::{
    ImageStage, InteractiveImageStage, StageCoordSpace, StageOverlay, StagePointerEvent, StagePointerKind, TileQuad,
};
pub use pill::{action_icon_button, floating_pill_bar, vector_icon_widget};
pub use studio::{
    StudioEvent, menubar_dropdown_overlay, splash_workspace_screen, themed_menubar, themed_options_bar,
    themed_right_sidebar, themed_tool_rail,
};
pub use theme::{ThemeTokens, to_iced_color};

/// Single embedded Noto Sans font (`NotoSans-Regular.ttf`) — no system `fontdb` scan is performed.
pub const NOTO_SANS_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/NotoSans-Regular.ttf");

/// Default font configured on the `iced` runtime.
pub const DEFAULT_FONT: Font = Font::with_name("Noto Sans");

/// Domain-agnostic trait supplying `ControlStatus` and UI lock state to shared `kit` controls.
pub trait ControlLookup {
    fn control(&self, id: &str) -> Option<&ControlStatus>;
    fn is_ui_locked(&self) -> bool;
}

/// Generic intent events emitted by `photon-cz-ui-iced-kit` widgets for the host shell to dispatch.
#[derive(Clone, Debug)]
pub enum KitEvent {
    TriggerControl { window_id: u64, control_id: String },
    RunCommand { window_id: u64, control_id: String, command_id: String },
    DialogButtonPressed { window_id: u64, dialog_id: u64, button_id: String },
    DialogFieldChanged { window_id: u64, dialog_id: u64, field: String, value: Value },
    DialogDragStart,
    DialogResizeStart,
    CloseContextMenu,
}

//! Shared hierarchical menu-bar model & layout metrics (`L4`, zero GUI).
//!
//! Ported from `photocraft`'s unified MenuBar architecture so all apps (`photoncz-painter`,
//! future multi-pane views) drive their top menu bar and dropdown submenus strictly from
//! engine state, command specs, and localized labels.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Metrics defining seamless IDE top menubar & dropdown popovers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuBarMetrics {
    pub strip_height: f32,
    pub item_pad_x: f32,
    pub item_pad_y: f32,
    pub dropdown_width: f32,
    pub row_height: f32,
    pub font_size: f32,
}

impl Default for MenuBarMetrics {
    fn default() -> Self {
        Self {
            strip_height: 28.0,
            item_pad_x: 10.0,
            item_pad_y: 4.0,
            dropdown_width: 248.0,
            row_height: 26.0,
            font_size: 12.0,
        }
    }
}

/// Action/checkbox/submenu node inside a top-level menu dropdown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MenuNode {
    Action {
        id: String,
        label: String,
        #[serde(default)]
        shortcut: String,
        command_id: String,
        #[serde(default)]
        params: Value,
        enabled: bool,
        #[serde(default)]
        checked: Option<bool>,
    },
    Submenu {
        id: String,
        label: String,
        enabled: bool,
        children: Vec<MenuNode>,
    },
    Separator,
}

/// One top-level menu header (`File`, `Edit`, `Image`, ...) and its child items.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TopMenuSpec {
    pub id: String,
    pub label: String,
    pub items: Vec<MenuNode>,
}

/// Complete hierarchical menu-bar specification rendered uniformly by `ui-iced-kit`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MenuBarModel {
    pub menus: Vec<TopMenuSpec>,
}

impl MenuBarModel {
    pub fn find_menu(&self, id: &str) -> Option<&TopMenuSpec> {
        self.menus.iter().find(|m| m.id == id)
    }

    pub fn action(
        id: impl Into<String>,
        label: impl Into<String>,
        shortcut: impl Into<String>,
        command_id: impl Into<String>,
        params: Value,
        enabled: bool,
    ) -> MenuNode {
        MenuNode::Action {
            id: id.into(),
            label: label.into(),
            shortcut: shortcut.into(),
            command_id: command_id.into(),
            params,
            enabled,
            checked: None,
        }
    }

    pub fn check(
        id: impl Into<String>,
        label: impl Into<String>,
        shortcut: impl Into<String>,
        command_id: impl Into<String>,
        params: Value,
        enabled: bool,
        checked: bool,
    ) -> MenuNode {
        MenuNode::Action {
            id: id.into(),
            label: label.into(),
            shortcut: shortcut.into(),
            command_id: command_id.into(),
            params,
            enabled,
            checked: Some(checked),
        }
    }
}

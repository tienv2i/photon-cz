//! Customizable keyboard shortcut chords & registry (`L1`, zero GUI).

use std::collections::BTreeMap;

use serde_json::{Value, json};

/// Normalized keyboard chord (`Ctrl`/`Cmd` + `Shift` + `Alt` + key token).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShortcutChord {
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: String,
}

impl ShortcutChord {
    /// Parses user-entered chords like `"Ctrl+Shift+M"`, `"Alt+B"`, `"B"`, `"F5"`, `"Tab"`.
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let mut command = false;
        let mut shift = false;
        let mut alt = false;
        let mut key: Option<String> = None;

        for part in trimmed.split('+').map(str::trim).filter(|s| !s.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "cmd" | "command" | "super" | "meta" => command = true,
                "shift" => shift = true,
                "alt" | "option" | "opt" => alt = true,
                other => {
                    let norm = normalize_key_token(other)?;
                    key = Some(norm);
                }
            }
        }
        Some(Self { command, shift, alt, key: key? })
    }

    /// Formats the chord in canonical display form (`Ctrl+Shift+M`, `B`, `Tab`, `F5`).
    pub fn format_canonical(&self) -> String {
        let mut parts: Vec<&str> = Vec::with_capacity(4);
        if self.command {
            parts.push("Ctrl");
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.alt {
            parts.push("Alt");
        }
        parts.push(&self.key);
        parts.join("+")
    }
}

fn normalize_key_token(lower: &str) -> Option<String> {
    if lower.len() == 1 {
        let ch = lower.chars().next()?;
        if ch.is_ascii_alphanumeric() || matches!(ch, '[' | ']' | ',' | '.' | '/' | ';' | '\'' | '-' | '=') {
            return Some(ch.to_ascii_uppercase().to_string());
        }
        return None;
    }
    match lower {
        "tab" => Some("Tab".to_string()),
        "space" => Some("Space".to_string()),
        "enter" | "return" => Some("Enter".to_string()),
        "esc" | "escape" => Some("Escape".to_string()),
        "delete" | "del" => Some("Delete".to_string()),
        "backspace" => Some("Backspace".to_string()),
        "f1" | "f2" | "f3" | "f4" | "f5" | "f6" | "f7" | "f8" | "f9" | "f10" | "f11" | "f12" => {
            Some(lower.to_ascii_uppercase())
        }
        _ => None,
    }
}

/// Metadata for a user-customizable Painter shortcut action exposed in Settings & CLI.
#[derive(Clone, Copy, Debug)]
pub struct CustomizableShortcut {
    pub action_id: &'static str,
    pub label_key: &'static str,
    pub fallback_label: &'static str,
    pub default_chord: &'static str,
    pub command_id: &'static str,
    pub tool_arg: Option<&'static str>,
}

impl CustomizableShortcut {
    pub fn params(self) -> Value {
        match self.tool_arg {
            Some(tool) => json!({ "tool": tool }),
            None => json!({}),
        }
    }
}

/// Curated set of high-frequency Painter actions customizable via Settings → Shortcuts or `settings.shortcuts.set`.
pub const CUSTOMIZABLE_PAINTER_SHORTCUTS: &[CustomizableShortcut] = &[
    CustomizableShortcut {
        action_id: "shortcut.tool.brush",
        label_key: "ui.settings.shortcut.tool.brush",
        fallback_label: "Brush Tool",
        default_chord: "B",
        command_id: "painter.tool.select",
        tool_arg: Some("brush"),
    },
    CustomizableShortcut {
        action_id: "shortcut.tool.eraser",
        label_key: "ui.settings.shortcut.tool.eraser",
        fallback_label: "Eraser Tool",
        default_chord: "E",
        command_id: "painter.tool.select",
        tool_arg: Some("eraser"),
    },
    CustomizableShortcut {
        action_id: "shortcut.tool.move",
        label_key: "ui.settings.shortcut.tool.move",
        fallback_label: "Move Tool",
        default_chord: "V",
        command_id: "painter.tool.select",
        tool_arg: Some("move"),
    },
    CustomizableShortcut {
        action_id: "shortcut.tool.pen",
        label_key: "ui.settings.shortcut.tool.pen",
        fallback_label: "Pen Tool",
        default_chord: "P",
        command_id: "painter.tool.select",
        tool_arg: Some("pen"),
    },
    CustomizableShortcut {
        action_id: "shortcut.tool.text",
        label_key: "ui.settings.shortcut.tool.text",
        fallback_label: "Type Tool",
        default_chord: "T",
        command_id: "painter.tool.select",
        tool_arg: Some("type"),
    },
    CustomizableShortcut {
        action_id: "shortcut.view.mirror",
        label_key: "ui.settings.shortcut.view.mirror",
        fallback_label: "Mirror Canvas Horizontal",
        default_chord: "M",
        command_id: "painter.view.toggleMirror",
        tool_arg: None,
    },
    CustomizableShortcut {
        action_id: "shortcut.view.canvas_only",
        label_key: "ui.settings.shortcut.view.canvas_only",
        fallback_label: "Canvas-Only Mode",
        default_chord: "Tab",
        command_id: "painter.view.canvasOnly",
        tool_arg: None,
    },
    CustomizableShortcut {
        action_id: "shortcut.layer.inherit_alpha",
        label_key: "ui.settings.shortcut.layer.inherit_alpha",
        fallback_label: "Inherit Alpha (α)",
        default_chord: "Ctrl+Shift+A",
        command_id: "painter.layer.setInheritAlpha",
        tool_arg: None,
    },
    CustomizableShortcut {
        action_id: "shortcut.color.swap",
        label_key: "ui.settings.shortcut.color.swap",
        fallback_label: "Swap FG/BG Colors",
        default_chord: "X",
        command_id: "painter.colors.swap",
        tool_arg: None,
    },
];

/// Looks up a customizable action definition by `action_id`.
pub fn find_customizable_shortcut(action_id: &str) -> Option<&'static CustomizableShortcut> {
    CUSTOMIZABLE_PAINTER_SHORTCUTS.iter().find(|s| s.action_id == action_id)
}

/// Resolves a pressed `chord` against persisted user `overrides`, returning `(command_id, params)` on match.
pub fn resolve_shortcut_override(
    overrides: &BTreeMap<String, String>,
    chord: &ShortcutChord,
) -> Option<(&'static str, Value)> {
    for (action_id, raw_chord) in overrides {
        let Some(parsed) = ShortcutChord::parse(raw_chord) else { continue };
        if parsed == *chord
            && let Some(spec) = find_customizable_shortcut(action_id)
        {
            return Some((spec.command_id, spec.params()));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_chords_canonically() {
        let c = ShortcutChord::parse("ctrl + shift + m");
        assert_eq!(c, Some(ShortcutChord { command: true, shift: true, alt: false, key: "M".to_string() }));
        assert_eq!(c.as_ref().map(ShortcutChord::format_canonical).as_deref(), Some("Ctrl+Shift+M"));

        let simple = ShortcutChord::parse(" b ");
        assert_eq!(simple.as_ref().map(ShortcutChord::format_canonical).as_deref(), Some("B"));
        assert!(ShortcutChord::parse("").is_none());
    }

    #[test]
    fn resolves_user_override_to_command_invocation() {
        let mut overrides = BTreeMap::new();
        overrides.insert("shortcut.tool.brush".to_string(), "Alt+Q".to_string());
        let pressed = ShortcutChord { command: false, shift: false, alt: true, key: "Q".to_string() };
        let resolved = resolve_shortcut_override(&overrides, &pressed);
        assert_eq!(resolved, Some(("painter.tool.select", json!({ "tool": "brush" }))));

        let other = ShortcutChord { command: false, shift: false, alt: false, key: "B".to_string() };
        assert_eq!(resolve_shortcut_override(&overrides, &other), None);
    }
}

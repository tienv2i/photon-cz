//! Workspace dependency layering and GUI boundary enforcement (`cargo xtask layers`).

use std::fmt;

use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Layer(u8),
    ExemptNoGui,
    ExemptUi,
}

impl Class {
    const fn layer(self) -> Option<u8> {
        match self {
            Self::Layer(l) => Some(l),
            Self::ExemptNoGui | Self::ExemptUi => None,
        }
    }

    const fn allows_gui(self) -> bool {
        match self {
            Self::Layer(l) => l >= UI_MIN_LAYER,
            Self::ExemptUi => true,
            Self::ExemptNoGui => false,
        }
    }
}

/// First layer allowed to depend on a GUI toolkit (`iced`, `egui`, `eframe`).
pub const UI_MIN_LAYER: u8 = 5;

/// Workspace crate layer table (package names without `photon-cz-` prefix).
pub const TABLE: &[(&str, Class)] = &[
    ("engine-core", Class::Layer(0)),
    ("ai-runtime", Class::Layer(1)),
    ("codecs", Class::Layer(1)),
    ("engine-ui", Class::Layer(1)),
    ("engine-viewer", Class::Layer(2)),
    ("engine-painter", Class::Layer(2)),
    ("engine", Class::Layer(3)),
    ("automation", Class::Layer(4)),
    ("mcp", Class::Layer(4)),
    ("ui-kit", Class::Layer(4)),
    ("system-dialog", Class::Layer(5)),
    ("ui-iced-kit", Class::Layer(5)),
    ("ui-iced", Class::Layer(6)),
    ("ui-iced-painter", Class::Layer(6)),
    ("ui-egui", Class::Layer(6)),
    ("cli", Class::ExemptNoGui),
    ("photoncz-viewer-launcher", Class::ExemptNoGui),
    ("photoncz-viewer-iced-wgpu", Class::ExemptUi),
    ("photoncz-viewer-egui-glow", Class::ExemptUi),
    ("photoncz-painter", Class::ExemptUi),
    ("gui", Class::ExemptUi),
    ("egui-wgpu", Class::ExemptUi),
    ("egui-glow", Class::ExemptUi),
    ("xtask", Class::ExemptNoGui),
];

/// GUI / windowing toolkits forbidden in all non-UI layers (`L0`-`L3`, `cli`, `xtask`).
pub const GUI_CRATES: &[&str] =
    &["iced", "egui", "eframe", "winit", "rfd", "slint", "tauri", "gtk", "gtk4", "fltk", "druid", "dioxus", "relm4"];

pub fn short_name(pkg: &str) -> &str {
    pkg.strip_prefix("photon-cz-").unwrap_or(pkg)
}

pub fn classify(pkg: &str) -> Option<Class> {
    let s = short_name(pkg);
    TABLE.iter().find(|(n, _)| *n == s).map(|(_, c)| *c)
}

fn matches_prefix_list(dep_name: &str, list: &[&str]) -> bool {
    list.iter().any(|&g| dep_name == g || dep_name.starts_with(&format!("{g}-")))
}

#[derive(Debug, Clone)]
pub struct Dep {
    pub name: String,
    pub workspace: bool,
}

#[derive(Debug, Clone)]
pub struct Crate {
    pub name: String,
    pub deps: Vec<Dep>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Violation {
    Unregistered { krate: String },
    UpwardOrSideways { krate: String, dep: String, from: u8, to: u8 },
    GuiInHeadlessCrate { krate: String, dep: String },
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unregistered { krate } => {
                write!(f, "{krate}: unregistered workspace crate; add it to xtask/src/layers.rs TABLE")
            }
            Self::UpwardOrSideways { krate, dep, from, to } => {
                write!(f, "{krate} (L{from}) -> {dep} (L{to}): may only depend on strictly lower layers")
            }
            Self::GuiInHeadlessCrate { krate, dep } => {
                write!(f, "{krate}: depends on GUI crate `{dep}`, but must remain 100% headless")
            }
        }
    }
}

pub fn check(crates: &[Crate]) -> Vec<Violation> {
    let mut out = Vec::new();
    for c in crates {
        let Some(class) = classify(&c.name) else {
            out.push(Violation::Unregistered { krate: c.name.clone() });
            continue;
        };
        for d in &c.deps {
            if !class.allows_gui() && matches_prefix_list(&d.name, GUI_CRATES) {
                out.push(Violation::GuiInHeadlessCrate { krate: c.name.clone(), dep: d.name.clone() });
            }
            if !d.workspace || d.name == c.name {
                continue;
            }
            if let (Some(from), Some(to)) = (class.layer(), classify(&d.name).and_then(Class::layer))
                && to >= from
            {
                out.push(Violation::UpwardOrSideways { krate: c.name.clone(), dep: d.name.clone(), from, to });
            }
        }
    }
    out.sort_by_key(ToString::to_string);
    out.dedup();
    out
}

pub fn from_metadata(meta: &Value) -> Result<Vec<Crate>, String> {
    let pkgs = meta["packages"].as_array().ok_or("cargo metadata missing `packages` array")?;
    let members: Vec<&str> = pkgs.iter().filter_map(|p| p["name"].as_str()).collect();
    let mut out = Vec::with_capacity(pkgs.len());
    for p in pkgs {
        let name = p["name"].as_str().ok_or("package missing `name`")?.to_owned();
        let mut deps = Vec::new();
        for d in p["dependencies"].as_array().into_iter().flatten() {
            let dname = d["name"].as_str().unwrap_or_default().to_owned();
            let workspace = members.contains(&dname.as_str()) || d["path"].is_string();
            deps.push(Dep { name: dname, workspace });
        }
        out.push(Crate { name, deps });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(name: &str, deps: &[(&str, bool)]) -> Crate {
        Crate {
            name: name.to_string(),
            deps: deps.iter().map(|(n, w)| Dep { name: (*n).to_string(), workspace: *w }).collect(),
        }
    }

    #[test]
    fn valid_downward_graph_passes() {
        let graph = [
            c("photon-cz-engine-core", &[("serde", false)]),
            c("photon-cz-engine-ui", &[("photon-cz-engine-core", true)]),
            c("photon-cz-engine-viewer", &[("photon-cz-engine-core", true), ("photon-cz-engine-ui", true)]),
            c(
                "photon-cz-engine",
                &[("photon-cz-engine-core", true), ("photon-cz-engine-ui", true), ("photon-cz-engine-viewer", true)],
            ),
            c("photon-cz-automation", &[("photon-cz-engine", true)]),
            c("photon-cz-ui-kit", &[("photon-cz-engine-ui", true), ("photon-cz-engine-core", true)]),
            c("photon-cz-ui-iced", &[("photon-cz-engine", true), ("photon-cz-ui-kit", true), ("iced", false)]),
            c(
                "photon-cz-ui-egui",
                &[("photon-cz-engine", true), ("photon-cz-ui-kit", true), ("egui", false), ("eframe", false)],
            ),
            c("photon-cz-cli", &[("photon-cz-automation", true)]),
            c("photoncz-viewer-launcher", &[("photon-cz-engine-ui", true)]),
            c("photoncz-viewer-iced-wgpu", &[("photon-cz-ui-iced", true)]),
            c("photoncz-viewer-egui-glow", &[("photon-cz-ui-egui", true)]),
            c("photon-cz-gui", &[("photon-cz-ui-iced", true)]),
            c("photon-cz-egui-wgpu", &[("photon-cz-ui-egui", true)]),
            c("photon-cz-egui-glow", &[("photon-cz-ui-egui", true)]),
        ];
        assert!(check(&graph).is_empty());
    }

    #[test]
    fn gui_in_core_or_cli_and_sideways_ui_are_rejected() {
        let v = check(&[
            c("photon-cz-engine-core", &[("iced", false)]),
            c("photon-cz-engine-viewer", &[("egui", false)]),
            c("photon-cz-cli", &[("eframe", false)]),
            c("photoncz-viewer-launcher", &[("iced", false)]),
            c("photon-cz-ui-iced", &[("photon-cz-ui-egui", true)]),
        ]);
        assert_eq!(v.len(), 5);
    }
}

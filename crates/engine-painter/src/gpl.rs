//! GIMP/Krita `.gpl` color palette parser, formatter, and command handlers (`L2`, zero GUI).

use std::path::Path;

use photon_painter_engine_core::{EngineError, Result, Session};
use photon_painter_engine_ui::Rgba8;
use serde_json::{Value, json};

use crate::tools::{PainterState, SwatchColor};

const MAX_GPL_BYTES: u64 = 4 * 1024 * 1024;
const MAX_GPL_SWATCHES: usize = 4096;

/// Parses a GIMP/Krita `.gpl` palette text into [`SwatchColor`] entries.
pub fn parse_gpl(text: &str) -> Result<Vec<SwatchColor>> {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    let header = lines.find(|l| !l.trim().is_empty()).map(str::trim).unwrap_or("");
    if header != "GIMP Palette" {
        return Err(EngineError::InvalidParams {
            command: "painter.swatches.import".to_string(),
            message: "invalid GPL palette header (expected `GIMP Palette`)".to_string(),
        });
    }
    let mut out = Vec::new();
    for raw in lines {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("Name:") || line.starts_with("Columns:") {
            continue;
        }
        let mut parts = line.split_whitespace();
        let (Some(rs), Some(gs), Some(bs)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let (Ok(r), Ok(g), Ok(b)) = (rs.parse::<u16>(), gs.parse::<u16>(), bs.parse::<u16>()) else {
            continue;
        };
        if r > 255 || g > 255 || b > 255 {
            continue;
        }
        let (r, g, b) = (r as u8, g as u8, b as u8);
        let rest = parts.collect::<Vec<_>>().join(" ");
        let name = if rest.is_empty() { format!("#{r:02X}{g:02X}{b:02X}") } else { rest };
        out.push(SwatchColor { name, color: Rgba8 { r, g, b, a: 255 } });
        if out.len() >= MAX_GPL_SWATCHES {
            break;
        }
    }
    Ok(out)
}

/// Formats [`SwatchColor`] entries into a standard GIMP/Krita `.gpl` palette string.
pub fn format_gpl(palette_name: &str, swatches: &[SwatchColor]) -> String {
    let clean_title: String = palette_name.chars().filter(|&c| c != '\r' && c != '\n').collect();
    let title = if clean_title.trim().is_empty() { "Photon Painter" } else { clean_title.trim() };
    let mut buf = format!("GIMP Palette\nName: {title}\nColumns: 7\n#\n");
    for s in swatches {
        let clean_name: String = s.name.chars().filter(|&c| c != '\r' && c != '\n' && c != '\t').collect();
        let label = if clean_name.trim().is_empty() { "Untitled" } else { clean_name.trim() };
        buf.push_str(&format!("{:3} {:3} {:3}\t{label}\n", s.color.r, s.color.g, s.color.b));
    }
    buf
}

fn read_gpl_file(path: &Path) -> Result<String> {
    let meta = std::fs::metadata(path).map_err(|e| EngineError::Failed(format!("read GPL metadata: {e}")))?;
    if meta.len() > MAX_GPL_BYTES {
        return Err(EngineError::InvalidParams {
            command: "painter.swatches.import".to_string(),
            message: format!("GPL palette exceeds {} bytes limit", MAX_GPL_BYTES),
        });
    }
    std::fs::read_to_string(path).map_err(|e| EngineError::Failed(format!("read GPL file: {e}")))
}

/// Command `painter.swatches.import`: imports swatches from a GIMP/Krita `.gpl` file.
pub fn handle_swatches_import(session: &mut Session, args: &Value) -> Result<Value> {
    let path_str =
        args.get("path").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| {
            EngineError::InvalidParams {
                command: "painter.swatches.import".to_string(),
                message: "missing required `path` parameter".to_string(),
            }
        })?;
    let replace = args.get("replace").and_then(Value::as_bool).unwrap_or(false);
    let content = read_gpl_file(Path::new(path_str))?;
    let parsed = parse_gpl(&content)?;
    let ws = session.slot_mut::<PainterState>()?;
    if replace {
        ws.swatches.clear();
    }
    let mut imported = 0usize;
    for item in parsed {
        if ws.swatches.len() >= MAX_GPL_SWATCHES {
            break;
        }
        if replace || !ws.swatches.iter().any(|s| s.color == item.color) {
            ws.swatches.push(item);
            imported += 1;
        }
    }
    Ok(json!({ "imported": imported, "total": ws.swatches.len() }))
}

/// Command `painter.swatches.export`: exports current swatches to a GIMP/Krita `.gpl` file.
pub fn handle_swatches_export(session: &mut Session, args: &Value) -> Result<Value> {
    let path_str =
        args.get("path").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| {
            EngineError::InvalidParams {
                command: "painter.swatches.export".to_string(),
                message: "missing required `path` parameter".to_string(),
            }
        })?;
    let name = args.get("name").and_then(Value::as_str).unwrap_or("Photon Painter");
    let (exported, body) = {
        let ws = session.slot::<PainterState>()?;
        (ws.swatches.len(), format_gpl(name, &ws.swatches))
    };
    std::fs::write(Path::new(path_str), body).map_err(|e| EngineError::Failed(format!("write GPL file: {e}")))?;
    Ok(json!({ "exported": exported, "path": path_str }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format_gpl_roundtrip() {
        let sample = "GIMP Palette\nName: Warm\nColumns: 4\n#\n255   0 128\tRose Pink\n 10 20 30\n999 0 0 Invalid\n";
        let parsed = parse_gpl(sample);
        assert!(parsed.is_ok());
        if let Ok(items) = parsed {
            assert_eq!(items.len(), 2);
            assert_eq!(items[0].name, "Rose Pink");
            assert_eq!(items[0].color, Rgba8 { r: 255, g: 0, b: 128, a: 255 });
            assert_eq!(items[1].name, "#0A141E");
            let formatted = format_gpl("Warm", &items);
            assert!(formatted.starts_with("GIMP Palette\nName: Warm\n"));
            let reparsed = parse_gpl(&formatted);
            assert_eq!(reparsed.ok(), Some(items));
        }
    }

    #[test]
    fn parse_gpl_rejects_bad_header() {
        assert!(parse_gpl("Not a palette\n0 0 0 Black\n").is_err());
    }

    #[test]
    fn command_export_and_import_roundtrip() {
        use photon_painter_engine_core::{CommandInvocation, Install, Session};
        let mut install = Install::default();
        crate::register(&mut install);
        let mut session = Session::from_install(install);
        let _ = session.execute(CommandInvocation::new(
            "painter.swatches.add",
            json!({ "color": [12, 34, 56, 255], "name": "Midnight" }),
        ));
        let tmp = std::env::temp_dir().join(format!("photon_painter_test_{}.gpl", std::process::id()));
        let exp = session.execute(CommandInvocation::new(
            "painter.swatches.export",
            json!({ "path": tmp.to_string_lossy(), "name": "TestPal" }),
        ));
        assert!(exp.is_ok());
        let imp = session.execute(CommandInvocation::new(
            "painter.swatches.import",
            json!({ "path": tmp.to_string_lossy(), "replace": true }),
        ));
        assert!(imp.is_ok());
        let _ = std::fs::remove_file(&tmp);
        if let Ok(ws) = session.slot::<PainterState>() {
            assert!(
                ws.swatches.iter().any(|s| s.name == "Midnight" && s.color == Rgba8 { r: 12, g: 34, b: 56, a: 255 })
            );
        }
    }
}

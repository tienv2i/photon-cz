//! Timelapse frame recorder (`L2`, zero GUI).
//!
//! Captures numbered PNG frames (`frame_000001.png`, ...) on stroke commit (never on
//! hot-path pointer moves) or manual `painter.recorder.capture`, downscaling with
//! `codecs::downsample_2x_rgba8` until both sides fit within `max_side`.

use std::path::{Path, PathBuf};

use photon_painter_codecs::{downsample_2x_rgba8, save_rgba8_png};
use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

use crate::compose::flatten_document;
use crate::doc::PainterDocumentSlot;

const DEFAULT_MAX_SIDE: u32 = 1024;
const MIN_MAX_SIDE: u32 = 64;
const MAX_MAX_SIDE: u32 = 4096;

/// Session-local timelapse recorder state (excluded from undo history).
#[derive(Clone, Debug)]
pub struct RecorderState {
    pub recording: bool,
    pub output_dir: Option<PathBuf>,
    pub frame_count: u64,
    pub max_side: u32,
    pub every_n_strokes: u32,
    pub strokes_since_capture: u32,
}

impl Default for RecorderState {
    fn default() -> Self {
        Self {
            recording: false,
            output_dir: None,
            frame_count: 0,
            max_side: DEFAULT_MAX_SIDE,
            every_n_strokes: 1,
            strokes_since_capture: 0,
        }
    }
}

impl RecorderState {
    fn to_json(&self) -> Value {
        json!({
            "recording": self.recording,
            "dir": self.output_dir.as_ref().map(|p| p.to_string_lossy().into_owned()),
            "frame_count": self.frame_count,
            "max_side": self.max_side,
            "every_n_strokes": self.every_n_strokes,
        })
    }
}

fn bad(command: &str, msg: &str) -> EngineError {
    EngineError::InvalidParams { command: command.into(), message: msg.into() }
}

fn capture_to_dir(session: &Session, dir: &Path, frame_idx: u64, max_side: u32) -> Result<PathBuf> {
    let doc = session
        .slot::<PainterDocumentSlot>()?
        .active_doc()
        .ok_or_else(|| EngineError::Failed("no active document".into()))?;
    let mut w = doc.size.width;
    let mut h = doc.size.height;
    let mut rgba = flatten_document(doc);
    while w.max(h) > max_side && w > 1 && h > 1 {
        (w, h, rgba) = downsample_2x_rgba8(w, h, &rgba);
    }
    let path = dir.join(format!("frame_{frame_idx:06}.png"));
    save_rgba8_png(&path, w, h, &rgba)?;
    Ok(path)
}

/// Command `painter.recorder.start`: begins timelapse recording into `dir`.
pub fn handle_recorder_start(session: &mut Session, args: &Value) -> Result<Value> {
    let cmd = "painter.recorder.start";
    let dir_str = args
        .get("dir")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad(cmd, "missing non-empty string `dir`"))?;
    let max_side = match args.get("max_side") {
        None => None,
        Some(v) => {
            let n = u32::try_from(v.as_u64().ok_or_else(|| bad(cmd, "invalid `max_side`"))?)
                .map_err(|_| bad(cmd, "invalid `max_side`"))?;
            if !(MIN_MAX_SIDE..=MAX_MAX_SIDE).contains(&n) {
                return Err(bad(cmd, "`max_side` must be in 64..=4096"));
            }
            Some(n)
        }
    };
    let every_n = match args.get("every_n_strokes") {
        None => None,
        Some(v) => {
            let n = u32::try_from(v.as_u64().ok_or_else(|| bad(cmd, "invalid `every_n_strokes`"))?)
                .map_err(|_| bad(cmd, "invalid `every_n_strokes`"))?;
            if !(1..=100).contains(&n) {
                return Err(bad(cmd, "`every_n_strokes` must be in 1..=100"));
            }
            Some(n)
        }
    };
    let resume = match args.get("resume") {
        None => false,
        Some(v) => v.as_bool().ok_or_else(|| bad(cmd, "invalid `resume`"))?,
    };
    let capture_initial = match args.get("capture_initial") {
        None => true,
        Some(v) => v.as_bool().ok_or_else(|| bad(cmd, "invalid `capture_initial`"))?,
    };
    let dir = PathBuf::from(dir_str);
    std::fs::create_dir_all(&dir).map_err(|e| EngineError::Failed(format!("failed creating `{dir_str}`: {e}")))?;

    let (eff_max, next_idx) = {
        let rec = session.slot_mut::<RecorderState>()?;
        if let Some(m) = max_side {
            rec.max_side = m;
        }
        if let Some(n) = every_n {
            rec.every_n_strokes = n;
        }
        if !resume || rec.output_dir.as_deref() != Some(dir.as_path()) {
            rec.frame_count = 0;
        }
        rec.output_dir = Some(dir.clone());
        rec.recording = true;
        rec.strokes_since_capture = 0;
        (rec.max_side, rec.frame_count + 1)
    };
    if capture_initial && capture_to_dir(session, &dir, next_idx, eff_max).is_ok() {
        session.slot_mut::<RecorderState>()?.frame_count = next_idx;
    }
    Ok(session.slot::<RecorderState>()?.to_json())
}

/// Command `painter.recorder.stop`: pauses/stops timelapse recording.
pub fn handle_recorder_stop(session: &mut Session, _args: &Value) -> Result<Value> {
    let rec = session.slot_mut::<RecorderState>()?;
    rec.recording = false;
    rec.strokes_since_capture = 0;
    Ok(rec.to_json())
}

/// Command `painter.recorder.capture`: manually writes one timelapse frame.
pub fn handle_recorder_capture(session: &mut Session, args: &Value) -> Result<Value> {
    let cmd = "painter.recorder.capture";
    let override_dir = match args.get("dir") {
        None => None,
        Some(v) => Some(PathBuf::from(
            v.as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| bad(cmd, "invalid `dir`"))?,
        )),
    };
    let (dir, next_idx, max_side) = {
        let rec = session.slot::<RecorderState>()?;
        let d =
            override_dir.or_else(|| rec.output_dir.clone()).ok_or_else(|| bad(cmd, "recorder has no output `dir`"))?;
        (d, rec.frame_count + 1, rec.max_side)
    };
    let path = capture_to_dir(session, &dir, next_idx, max_side)?;
    let rec = session.slot_mut::<RecorderState>()?;
    rec.frame_count = next_idx;
    Ok(json!({ "frame_count": next_idx, "path": path.to_string_lossy() }))
}

/// Command `painter.recorder.status`: inspects current recorder configuration and frame count.
pub fn handle_recorder_status(session: &mut Session, _args: &Value) -> Result<Value> {
    Ok(session.slot::<RecorderState>()?.to_json())
}

/// Invoked once when a brush stroke commits (`painter.stroke.end`). Zero-cost when idle.
pub(crate) fn on_stroke_committed(session: &mut Session) {
    let Ok(rec) = session.slot_mut::<RecorderState>() else { return };
    if !rec.recording {
        return;
    }
    rec.strokes_since_capture = rec.strokes_since_capture.saturating_add(1);
    if rec.strokes_since_capture < rec.every_n_strokes {
        return;
    }
    rec.strokes_since_capture = 0;
    let Some(dir) = rec.output_dir.clone() else { return };
    let next_idx = rec.frame_count + 1;
    let max_side = rec.max_side;
    if capture_to_dir(session, &dir, next_idx, max_side).is_ok()
        && let Ok(rec) = session.slot_mut::<RecorderState>()
    {
        rec.frame_count = next_idx;
    }
}

#[cfg(test)]
mod tests {
    use photon_painter_engine_core::{CommandInvocation, Session, registry::Install};
    use serde_json::json;

    fn setup() -> Session {
        let mut install = Install::new();
        photon_painter_engine_ui::register(&mut install);
        crate::register(&mut install);
        let mut s = Session::from_install(install);
        let _ = s.execute(CommandInvocation::new("painter.doc.new", json!({ "width": 32, "height": 32 })));
        s
    }

    #[test]
    fn recorder_captures_initial_strokes_and_manual_frames() -> Result<(), Box<dyn std::error::Error>> {
        let mut s = setup();
        let tmp = std::env::temp_dir().join(format!("pp_rec_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let started = s.execute(CommandInvocation::new(
            "painter.recorder.start",
            json!({ "dir": tmp.to_string_lossy(), "every_n_strokes": 2, "max_side": 128 }),
        ))?;
        assert_eq!(started.data["recording"], true);
        assert_eq!(started.data["frame_count"], 1);
        assert!(tmp.join("frame_000001.png").is_file());

        // 2 strokes → 1 auto-captured frame (frame_000002.png)
        for _ in 0..2 {
            s.execute(CommandInvocation::new("painter.stroke.begin", json!({ "x": 8.0, "y": 8.0 })))?;
            s.execute(CommandInvocation::new("painter.stroke.end", json!({})))?;
        }
        assert!(tmp.join("frame_000002.png").is_file());

        let cap = s.execute(CommandInvocation::new("painter.recorder.capture", json!({})))?;
        assert_eq!(cap.data["frame_count"], 3);
        assert!(tmp.join("frame_000003.png").is_file());

        let stopped = s.execute(CommandInvocation::new("painter.recorder.stop", json!({})))?;
        assert_eq!(stopped.data["recording"], false);

        assert!(s.execute(CommandInvocation::new("painter.recorder.start", json!({ "dir": "" }))).is_err());
        let _ = std::fs::remove_dir_all(&tmp);
        Ok(())
    }
}

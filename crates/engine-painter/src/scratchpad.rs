//! Independent, bounded brush test surface. Never participates in document history.
use crate::{
    PainterState, PainterTool, PixelSize, TiledSurface, paint::ActiveStrokeSession, paint_handlers,
    tools::hash_rgba8_payload,
};
use photon_painter_engine_core::{EngineError, Result, Session};
use serde_json::{Value, json};

pub const WIDTH: u32 = 432;
pub const HEIGHT: u32 = 64;
#[derive(Default, Clone)]
pub struct Scratchpad {
    pub surface: TiledSurface,
    pub revision: u64,
}
pub(crate) fn run(session: &mut Session, args: &Value) -> Result<Value> {
    const CMD: &str = "painter.brush.scratchpad";
    let invalid = || EngineError::InvalidParams {
        command: CMD.into(),
        message: "expected clear, inspect or stroke with scratchpad points".into(),
    };
    let mut dabs = 0;
    match args.get("action").and_then(Value::as_str) {
        Some("clear") => {
            let pad = session.slot_mut::<Scratchpad>()?;
            pad.surface = TiledSurface::empty();
            pad.revision += 1;
        }
        Some("inspect") => {}
        Some("stroke") => {
            let pts = paint_handlers::parse_points_arg(args, CMD)?;
            if pts.is_empty()
                || pts.len() > 4096
                || pts
                    .iter()
                    .any(|p| !(0.0..=f64::from(WIDTH)).contains(&p.x) || !(0.0..=f64::from(HEIGHT)).contains(&p.y))
            {
                return Err(invalid());
            }
            let params = paint_handlers::resolve_brush_params(
                session.slot_mut::<PainterState>()?,
                &json!({"seed":crate::DEFAULT_BRUSH_SEED}),
            );
            let mut stroke = ActiveStrokeSession::begin(
                0,
                0,
                if params.erase { PainterTool::Eraser } else { PainterTool::Brush },
                params,
                PixelSize::new(WIDTH, HEIGHT),
                None,
            );
            stroke.material = session.slot::<PainterState>()?.material.clone();
            let pad = session.slot_mut::<Scratchpad>()?;
            stroke.push_points(&pts, &mut pad.surface);
            stroke.finish(&mut pad.surface);
            dabs = stroke.dab_count;
            pad.revision += 1;
        }
        _ => return Err(invalid()),
    }
    let pad = session.slot::<Scratchpad>()?;
    let rgba = pad.surface.to_rgba8(WIDTH, HEIGHT);
    Ok(
        json!({"revision":pad.revision,"width":WIDTH,"height":HEIGHT,"dabs":dabs,"hash":hash_rgba8_payload(WIDTH,HEIGHT,&rgba)}),
    )
}

use super::cmd_schema;
use crate::brush_material::{self, ATTRIBUTES, IMAGE, SET};
use photon_painter_engine_core::registry::{CommandSpec, always_enabled};
use serde_json::json;

pub(super) fn commands() -> Vec<CommandSpec> {
    let unit = json!({"type":"number","minimum":0,"maximum":1});
    vec![
        cmd_schema(
            SET,
            "Brush material and pressure",
            "Inspect with {} or set texture strength, wet edges, dual brush mask and size, opacity, flow or spacing pressure curve at 0, 25, 50, 75, 100 percent. Null restores the default curve.",
            json!({"type":"object","additionalProperties":false,"properties":{
            "wet":unit,"texture":unit,"dual":unit,"attribute":{"type":"string","enum":ATTRIBUTES},
            "curve":{"type":["array","null"],"items":unit,"minItems":5,"maxItems":5}
        },"dependentRequired":{"attribute":["curve"],"curve":["attribute"]}}),
            always_enabled,
            brush_material::set,
            false,
        ),
        cmd_schema(
            IMAGE,
            "Brush image",
            "Load PNG, GIMP .gbr/.gih, Photoshop .abr brush, or sample the active raster layer selection as a grayscale (black ink) or RGBA brush tip, or a tiling grayscale pattern. Clear restores defaults.",
            json!({"type":"object","additionalProperties":false,"required":["target","source"],"properties":{
            "target":{"type":"string","enum":["tip","pattern"]},"source":{"type":"string","enum":["png","gbr","gih","abr","file","sample","clear"]},
            "path":{"type":"string","minLength":1},"mode":{"type":"string","enum":["grayscale","rgba"]}
        },"allOf":[{"if":{"properties":{"source":{"enum":["png","gbr","gih","abr","file"]}}},"then":{"required":["path"]},"else":{"not":{"required":["path"]}}},
        {"if":{"properties":{"target":{"const":"pattern"}}},"then":{"properties":{"mode":{"const":"grayscale"}}}},
        {"if":{"properties":{"source":{"const":"clear"}}},"then":{"not":{"required":["mode"]}}}]}),
            always_enabled,
            brush_material::image,
            false,
        ),
    ]
}

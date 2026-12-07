//! Root Painter workspace layout shell (`L6`, assembling shared `ui-iced-kit::studio` & `ImageStage`).

use std::collections::BTreeMap;

use iced::widget::{column, container, responsive, row, space, text};
use iced::{Alignment, Background, Element, Length, Size, keyboard, mouse};
use photon_cz_engine::{MipLevel, PainterTool, TILE_CONTENT_PX, choose_lod};
use photon_cz_ui_iced_kit::{
    ImageStage, InteractiveImageStage, StageOverlay, StagePointerEvent, StudioEvent, ThemeTokens, TileQuad,
    kit::divider, studio,
};

use crate::snapshot::{ActiveDocSummary, PainterSnapshot};

/// High-level painter workspace messages (`no raw widgets outside ui-iced-kit`).
#[derive(Clone, Debug)]
pub enum PainterMsg {
    Studio(StudioEvent),
    StagePointer(StagePointerEvent),
    KeyPressed { key: keyboard::Key, modifiers: keyboard::Modifiers },
    StageResized(Size),
    OpenPickedPath(Option<String>),
    ExportPickedPath(Option<String>),
    EngineWake,
}

/// Map `(lod, tx, ty) -> (content_w, content_h, gpu_handle)` for large tiled canvases.
pub type TileHandleMap = BTreeMap<(u8, u32, u32), (u32, u32, iced::widget::image::Handle)>;

/// Optional GPU tile pyramid and live rubber-band overlays passed to `workspace::view`.
pub struct CanvasGpuView<'a> {
    pub mip_levels: Option<&'a [MipLevel]>,
    pub tile_handles: Option<&'a TileHandleMap>,
    pub preview_rect_uv: Option<[f32; 4]>,
    pub preview_poly_uv: Vec<[f32; 2]>,
}

/// Renders the maximized Photoshop/PhotoCraft Studio workspace or centered Splash screen.
pub fn view<'a>(
    tokens: ThemeTokens,
    snap: &'a PainterSnapshot,
    gpu: CanvasGpuView<'a>,
    window_size: Size,
) -> Element<'a, PainterMsg> {
    let menu_bar =
        studio::themed_menubar(tokens, &snap.menu_bar, snap.open_menu_id.as_deref(), &snap.window_title, 1, None)
            .map(PainterMsg::Studio);

    let body: Element<'a, PainterMsg> = if snap.splash_open {
        studio::splash_workspace_screen(tokens, &snap.splash).map(PainterMsg::Studio)
    } else {
        let options_bar = studio::themed_options_bar(tokens, &snap.options_bar).map(PainterMsg::Studio);
        let tool_rail = studio::themed_tool_rail(tokens, &snap.tool_rail).map(PainterMsg::Studio);
        let center_stage = canvas_stage(tokens, snap, gpu);
        let right_dock = studio::themed_right_sidebar(tokens, &snap.right_sidebar).map(PainterMsg::Studio);

        column![
            options_bar,
            divider(tokens),
            row![tool_rail, center_stage, right_dock].height(Length::Fill).width(Length::Fill),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    };

    let status_footer: Element<'a, PainterMsg> = match snap.status_message.as_deref() {
        Some(msg) if !msg.is_empty() => {
            container(row![text(msg.to_string()).size(11.0).color(tokens.text_muted), space::horizontal()])
                .padding([3, 10])
                .width(Length::Fill)
                .style(move |_| tokens.toolbar_style())
                .into()
        }
        _ => space().height(0).into(),
    };

    let root = column![menu_bar, divider(tokens), body, divider(tokens), status_footer]
        .width(Length::Fill)
        .height(Length::Fill);

    if let Some(open_id) = snap.open_menu_id.as_deref() {
        return studio::menubar_dropdown_overlay(
            tokens,
            root.into(),
            &snap.menu_bar,
            open_id,
            snap.hovered_submenu_id.as_deref(),
            window_size,
            PainterMsg::Studio,
        );
    }

    root.into()
}

fn canvas_stage<'a>(tokens: ThemeTokens, snap: &'a PainterSnapshot, gpu: CanvasGpuView<'a>) -> Element<'a, PainterMsg> {
    let active_tool = snap.active_tool;
    let stage: Element<'a, PainterMsg> = match (&snap.active_doc, &snap.overview_handle) {
        (Some(doc), Some(handle)) => {
            let handle_clone = handle.clone();
            let doc_owned = doc.clone();
            let sel_outline = snap.selection_outline.clone();
            let preview_rect_uv = gpu.preview_rect_uv;
            let preview_poly_uv = gpu.preview_poly_uv;
            let mips = gpu.mip_levels;
            let tiles_map = gpu.tile_handles;

            responsive(move |bounds| {
                let ov = StageOverlay {
                    selection_outline: sel_outline.clone(),
                    preview_rect_uv,
                    preview_poly_uv: preview_poly_uv.clone(),
                    accent: Some(tokens.accent),
                };
                render_pixel_stage(&doc_owned, active_tool, &handle_clone, Some(ov), mips, tiles_map, bounds)
            })
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        }
        (Some(doc), None) => {
            let summary = format!("{}  ({} × {} px · {})", doc.title, doc.width, doc.height, doc.active_layer_name);
            container(text(summary).size(tokens.raw.font_size_md).color(tokens.text_muted)).center(Length::Fill).into()
        }
        _ => space().width(Length::Fill).height(Length::Fill).into(),
    };

    let bg = iced::Color::from_rgba8(
        tokens.raw.canvas_backdrop.r,
        tokens.raw.canvas_backdrop.g,
        tokens.raw.canvas_backdrop.b,
        tokens.raw.canvas_backdrop.a as f32 / 255.0,
    );

    let footer_hint = snap.active_doc.as_ref().map_or_else(String::new, |doc| {
        let zoom_pct = doc.zoom_override.map_or("Fit".to_string(), |z| format!("{:.0}%", z * 100.0));
        format!("{}  ·  {} × {} px ({} layers)  ·  Zoom {zoom_pct}", doc.title, doc.width, doc.height, doc.layer_count)
    });

    let canvas_box = container(stage)
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .style(move |_| container::Style { background: Some(Background::Color(bg)), ..container::Style::default() });

    let info_bar = container(
        row![
            text(footer_hint).size(11.0).color(tokens.text_muted),
            space::horizontal(),
            text(snap.options_bar.active_tool_label.clone()).size(11.0).color(tokens.accent),
        ]
        .align_y(Alignment::Center),
    )
    .padding([4, 10])
    .width(Length::Fill)
    .style(move |_| tokens.toolbar_style());

    column![canvas_box, divider(tokens), info_bar].width(Length::Fill).height(Length::Fill).into()
}

fn render_pixel_stage<'a>(
    doc: &ActiveDocSummary,
    active_tool: PainterTool,
    overview: &iced::widget::image::Handle,
    overlay: Option<StageOverlay>,
    mip_levels: Option<&[MipLevel]>,
    tile_handles: Option<&TileHandleMap>,
    bounds: Size,
) -> Element<'a, PainterMsg> {
    let w = doc.width.max(1) as f32;
    let h = doc.height.max(1) as f32;
    let pad_w = (bounds.width - 32.0).max(64.0);
    let pad_h = (bounds.height - 32.0).max(64.0);
    let fit_zoom = (pad_w / w).min(pad_h / h).min(4.0);
    let zoom = doc.zoom_override.unwrap_or(fit_zoom).max(0.05);

    let draw_w = w * zoom;
    let draw_h = h * zoom;
    let img_x = (bounds.width - draw_w) * 0.5 + doc.pan[0];
    let img_y = (bounds.height - draw_h) * 0.5 + doc.pan[1];

    let mut tiles = Vec::new();
    if let (Some(levels), Some(tile_map)) = (mip_levels, tile_handles)
        && !levels.is_empty()
    {
        let lod = choose_lod(zoom, levels.len());
        if let Some(mip) = levels.iter().find(|m| m.level == lod).or_else(|| levels.first()) {
            let lvl_w = mip.width.max(1) as f32;
            let lvl_h = mip.height.max(1) as f32;
            for (&(k_lod, tx, ty), (cw, ch, handle)) in tile_map {
                if k_lod != mip.level {
                    continue;
                }
                let u0 = (tx * TILE_CONTENT_PX) as f32 / lvl_w;
                let v0 = (ty * TILE_CONTENT_PX) as f32 / lvl_h;
                let uw = (*cw as f32) / lvl_w;
                let vh = (*ch as f32) / lvl_h;
                let tile_x = img_x + u0 * draw_w;
                let tile_y = img_y + v0 * draw_h;
                let tw = draw_w * uw;
                let th = draw_h * vh;
                if tile_x > bounds.width + 64.0
                    || tile_y > bounds.height + 64.0
                    || tile_x + tw < -64.0
                    || tile_y + th < -64.0
                {
                    continue;
                }
                tiles.push(TileQuad { handle: handle.clone(), rel_x: tile_x, rel_y: tile_y, width: tw, height: th });
            }
        }
    }

    let stage = ImageStage { overview: overview.clone(), draw_w, draw_h, pan: doc.pan, rad: 0.0, tiles };
    InteractiveImageStage {
        stage,
        doc_width: doc.width,
        doc_height: doc.height,
        interaction: cursor_interaction(active_tool),
        overlay,
        on_pointer: Box::new(PainterMsg::StagePointer),
    }
    .into()
}

fn cursor_interaction(tool: PainterTool) -> mouse::Interaction {
    match tool {
        PainterTool::Hand => mouse::Interaction::Grab,
        PainterTool::Brush
        | PainterTool::Eraser
        | PainterTool::FillBucket
        | PainterTool::Eyedropper
        | PainterTool::SpotHealing
        | PainterTool::CloneStamp
        | PainterTool::Blur
        | PainterTool::Dodge
        | PainterTool::Gradient
        | PainterTool::MarqueeRect
        | PainterTool::Lasso
        | PainterTool::QuickSelect
        | PainterTool::Crop
        | PainterTool::Pen
        | PainterTool::Shape => mouse::Interaction::Crosshair,
        PainterTool::Type => mouse::Interaction::Text,
        PainterTool::Zoom => mouse::Interaction::Pointer,
        PainterTool::Move | PainterTool::PathSelect | PainterTool::RotateView => mouse::Interaction::Idle,
    }
}

//! Shared interactive `iced` widgets for Levels (histogram + Input/Output handles)
//! and Curves (spline/pencil graph + histogram + point editing) (`L5`).

use iced::widget::Canvas;
use iced::widget::canvas::{self, Path, Stroke};
use iced::{Color, Element, Event, Length, Point, Rectangle, Size, Theme, keyboard, mouse};
use photon_painter_ui_kit::{
    CurvesGraphSpec, LevelsGraphSpec, LevelsHandle, ToneChannel, clamp_levels_input_drag, hit_test_curve_point,
    hit_test_levels_input_handle, hit_test_levels_output_handle, insert_or_select_curve_point, levels_gamma_pos_norm,
    move_curve_point, paint_pencil_curve, remove_curve_point,
};

use crate::theme::{ThemeTokens, to_iced_color};

fn channel_iced_color(channel: ToneChannel, fallback: Color) -> Color {
    match channel {
        ToneChannel::Rgb => fallback,
        _ => to_iced_color(channel.stroke_rgba(photon_painter_engine_ui::Rgba8::rgb(220, 220, 220))),
    }
}

/// Events emitted by [`levels_graph_widget`].
#[derive(Clone, Debug, PartialEq)]
pub enum LevelsGraphEvent {
    InputChanged {
        in_black: f32,
        gamma: f32,
        in_white: f32,
        /// Set while dragging `InputBlack` or `InputWhite` with `Alt` held for canvas clipping preview.
        clipping: Option<LevelsHandle>,
        dragging: bool,
    },
    OutputChanged {
        out_black: f32,
        out_white: f32,
        dragging: bool,
    },
}

/// Events emitted by [`curves_graph_widget`].
#[derive(Clone, Debug, PartialEq)]
pub enum CurvesGraphEvent {
    PointsChanged { points: Vec<[f32; 2]>, selected: Option<usize>, dragging: bool },
    SelectPoint(Option<usize>),
}

const HANDLE_ROW_H: f32 = 14.0;
const GRAD_BAR_H: f32 = 10.0;
const SECTION_GAP: f32 = 8.0;
const PAD_X: f32 = 7.0;

/// Interactive Levels widget: Histogram well + Input handles (Black/Gamma/White) + Output gradient bar & handles.
pub fn levels_graph_widget<'a, Message: 'a>(
    tokens: ThemeTokens,
    spec: LevelsGraphSpec,
    on_event: impl Fn(LevelsGraphEvent) -> Message + 'a,
) -> Element<'a, Message> {
    let total_h = spec.histogram_height.max(64.0) + HANDLE_ROW_H + SECTION_GAP + GRAD_BAR_H + HANDLE_ROW_H + 4.0;
    Canvas::new(LevelsProgram { tokens, spec, on_event: Box::new(on_event) })
        .width(Length::Fill)
        .height(Length::Fixed(total_h))
        .into()
}

/// Interactive Curves widget: full-width spline/pencil graph with background histogram and control points.
pub fn curves_graph_widget<'a, Message: 'a>(
    tokens: ThemeTokens,
    spec: CurvesGraphSpec,
    on_event: impl Fn(CurvesGraphEvent) -> Message + 'a,
) -> Element<'a, Message> {
    let h = spec.graph_size.clamp(150.0, 260.0);
    Canvas::new(CurvesProgram { tokens, spec, on_event: Box::new(on_event) })
        .width(Length::Fill)
        .height(Length::Fixed(h))
        .into()
}

#[derive(Default)]
struct LevelsCanvasState {
    dragging: Option<LevelsHandle>,
    alt_held: bool,
}

struct LevelsProgram<'a, Message> {
    tokens: ThemeTokens,
    spec: LevelsGraphSpec,
    on_event: Box<dyn Fn(LevelsGraphEvent) -> Message + 'a>,
}

impl<Message> LevelsProgram<'_, Message> {
    fn emit_drag(&self, handle: LevelsHandle, x_norm: f32, alt_held: bool, dragging: bool) -> Message {
        let s = &self.spec;
        match handle {
            LevelsHandle::InputBlack | LevelsHandle::InputGamma | LevelsHandle::InputWhite => {
                let (in_black, gamma, in_white) =
                    clamp_levels_input_drag(handle, x_norm, s.in_black, s.gamma, s.in_white);
                let clipping =
                    (dragging && alt_held && matches!(handle, LevelsHandle::InputBlack | LevelsHandle::InputWhite))
                        .then_some(handle);
                (self.on_event)(LevelsGraphEvent::InputChanged { in_black, gamma, in_white, clipping, dragging })
            }
            LevelsHandle::OutputBlack => {
                let out_black = (x_norm.clamp(0.0, 1.0) * 255.0).round();
                (self.on_event)(LevelsGraphEvent::OutputChanged { out_black, out_white: s.out_white, dragging })
            }
            LevelsHandle::OutputWhite => {
                let out_white = (x_norm.clamp(0.0, 1.0) * 255.0).round();
                (self.on_event)(LevelsGraphEvent::OutputChanged { out_black: s.out_black, out_white, dragging })
            }
        }
    }
}

impl<Message> canvas::Program<Message> for LevelsProgram<'_, Message> {
    type State = LevelsCanvasState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        if let Event::Keyboard(keyboard::Event::ModifiersChanged(mods)) = event {
            state.alt_held = mods.alt();
            if let Some(handle) = state.dragging
                && let Some(local) = cursor.position_in(bounds)
            {
                let x_norm = ((local.x - PAD_X) / (bounds.width - PAD_X * 2.0).max(1.0)).clamp(0.0, 1.0);
                return Some(canvas::Action::publish(self.emit_drag(handle, x_norm, state.alt_held, true)));
            }
            return None;
        }
        let Event::Mouse(mev) = event else {
            return None;
        };
        let track_w = (bounds.width - PAD_X * 2.0).max(1.0);
        let hist_h = self.spec.histogram_height.max(64.0);
        let out_top = hist_h + HANDLE_ROW_H + SECTION_GAP;

        match mev {
            mouse::Event::ButtonPressed(mouse::Button::Left) => {
                let local = cursor.position_in(bounds)?;
                let x_norm = ((local.x - PAD_X) / track_w).clamp(0.0, 1.0);
                let handle = if local.y < out_top {
                    hit_test_levels_input_handle(x_norm, self.spec.in_black, self.spec.gamma, self.spec.in_white)
                } else {
                    hit_test_levels_output_handle(x_norm, self.spec.out_black, self.spec.out_white)
                };
                state.dragging = Some(handle);
                Some(canvas::Action::publish(self.emit_drag(handle, x_norm, state.alt_held, true)).and_capture())
            }
            mouse::Event::CursorMoved { .. } => {
                let handle = state.dragging?;
                let pos = cursor.position()?;
                let x_norm = ((pos.x - bounds.x - PAD_X) / track_w).clamp(0.0, 1.0);
                Some(canvas::Action::publish(self.emit_drag(handle, x_norm, state.alt_held, true)).and_capture())
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) => {
                let handle = state.dragging.take()?;
                let x_norm =
                    cursor.position().map_or(0.0, |pos| ((pos.x - bounds.x - PAD_X) / track_w).clamp(0.0, 1.0));
                Some(canvas::Action::publish(self.emit_drag(handle, x_norm, false, false)).and_capture())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let s = &self.spec;
        let track_w = (bounds.width - PAD_X * 2.0).max(1.0);
        let hist_h = s.histogram_height.max(64.0);
        let well_bg = self.tokens.background;
        let border = self.tokens.border;
        let grid_col = Color { a: 0.25, ..border };

        // 1. Histogram well & quarter grid lines
        frame.fill_rectangle(Point::new(PAD_X, 0.0), Size::new(track_w, hist_h), well_bg);
        for q in 1..4 {
            let x = PAD_X + track_w * (q as f32 / 4.0);
            let line = Path::line(Point::new(x, 0.0), Point::new(x, hist_h));
            frame.stroke(&line, Stroke::default().with_color(grid_col).with_width(1.0));
        }
        draw_histogram_bars(
            &mut frame,
            &s.histogram,
            Rectangle::new(Point::new(PAD_X, 1.0), Size::new(track_w, hist_h - 2.0)),
            s.channel,
            self.tokens,
            0.85,
        );
        frame.stroke(
            &Path::rectangle(Point::new(PAD_X + 0.5, 0.5), Size::new(track_w - 1.0, hist_h - 1.0)),
            Stroke::default().with_color(border).with_width(1.0),
        );

        // 2. Input handles (Black, Gamma, White)
        let handle_stroke = Color { a: 0.85, ..self.tokens.text };
        let in_y = hist_h + 2.0;
        let bx = PAD_X + (s.in_black / 255.0).clamp(0.0, 1.0) * track_w;
        let gx = PAD_X + levels_gamma_pos_norm(s.in_black, s.gamma, s.in_white) * track_w;
        let wx = PAD_X + (s.in_white / 255.0).clamp(0.0, 1.0) * track_w;
        draw_triangle_handle(&mut frame, bx, in_y, Color::from_rgb(0.10, 0.10, 0.10), handle_stroke);
        draw_triangle_handle(&mut frame, gx, in_y, Color::from_rgb(0.52, 0.52, 0.52), handle_stroke);
        draw_triangle_handle(&mut frame, wx, in_y, Color::from_rgb(0.96, 0.96, 0.96), handle_stroke);

        // 3. Output gradient bar & handles
        let bar_y = hist_h + HANDLE_ROW_H + SECTION_GAP;
        let steps = 32usize;
        let sw = track_w / steps as f32;
        for i in 0..steps {
            let t = i as f32 / (steps - 1) as f32;
            frame.fill_rectangle(
                Point::new(PAD_X + i as f32 * sw, bar_y),
                Size::new(sw + 0.6, GRAD_BAR_H),
                Color::from_rgb(t, t, t),
            );
        }
        frame.stroke(
            &Path::rectangle(Point::new(PAD_X + 0.5, bar_y + 0.5), Size::new(track_w - 1.0, GRAD_BAR_H - 1.0)),
            Stroke::default().with_color(border).with_width(1.0),
        );
        let out_y = bar_y + GRAD_BAR_H + 2.0;
        let obx = PAD_X + (s.out_black / 255.0).clamp(0.0, 1.0) * track_w;
        let owx = PAD_X + (s.out_white / 255.0).clamp(0.0, 1.0) * track_w;
        draw_triangle_handle(&mut frame, obx, out_y, Color::from_rgb(0.10, 0.10, 0.10), handle_stroke);
        draw_triangle_handle(&mut frame, owx, out_y, Color::from_rgb(0.96, 0.96, 0.96), handle_stroke);

        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, state: &Self::State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.dragging.is_some() {
            return mouse::Interaction::Grabbing;
        }
        if cursor.is_over(bounds) { mouse::Interaction::Pointer } else { mouse::Interaction::default() }
    }
}

#[derive(Default)]
struct CurvesCanvasState {
    dragging_idx: Option<usize>,
    dragging_pencil: bool,
}

struct CurvesProgram<'a, Message> {
    tokens: ThemeTokens,
    spec: CurvesGraphSpec,
    on_event: Box<dyn Fn(CurvesGraphEvent) -> Message + 'a>,
}

impl<Message> canvas::Program<Message> for CurvesProgram<'_, Message> {
    type State = CurvesCanvasState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let Event::Mouse(mev) = event else {
            return None;
        };
        const CURVE_PAD: f32 = 6.0;
        let inner_w = (bounds.width - CURVE_PAD * 2.0).max(1.0);
        let inner_h = (bounds.height - CURVE_PAD * 2.0).max(1.0);
        let to_norm = |pt: Point| -> (f32, f32) {
            let x = ((pt.x - bounds.x - CURVE_PAD) / inner_w).clamp(0.0, 1.0);
            let y = (1.0 - (pt.y - bounds.y - CURVE_PAD) / inner_h).clamp(0.0, 1.0);
            (x, y)
        };

        match mev {
            mouse::Event::ButtonPressed(mouse::Button::Left) => {
                let local = cursor.position_in(bounds)?;
                let (xn, yn) = to_norm(Point::new(bounds.x + local.x, bounds.y + local.y));
                if self.spec.pencil {
                    state.dragging_pencil = true;
                    let pts = paint_pencil_curve(&self.spec.points, xn, yn);
                    return Some(
                        canvas::Action::publish((self.on_event)(CurvesGraphEvent::PointsChanged {
                            points: pts,
                            selected: None,
                            dragging: true,
                        }))
                        .and_capture(),
                    );
                }
                let (pts, idx) = insert_or_select_curve_point(&self.spec.points, xn, yn, 0.055);
                state.dragging_idx = Some(idx);
                Some(
                    canvas::Action::publish((self.on_event)(CurvesGraphEvent::PointsChanged {
                        points: pts,
                        selected: Some(idx),
                        dragging: true,
                    }))
                    .and_capture(),
                )
            }
            mouse::Event::ButtonPressed(mouse::Button::Right) => {
                if self.spec.pencil {
                    return None;
                }
                let local = cursor.position_in(bounds)?;
                let (xn, yn) = to_norm(Point::new(bounds.x + local.x, bounds.y + local.y));
                let idx = hit_test_curve_point(&self.spec.points, xn, yn, 0.06)?;
                let pts = remove_curve_point(&self.spec.points, idx)?;
                Some(
                    canvas::Action::publish((self.on_event)(CurvesGraphEvent::PointsChanged {
                        points: pts,
                        selected: None,
                        dragging: false,
                    }))
                    .and_capture(),
                )
            }
            mouse::Event::CursorMoved { .. } => {
                let pos = cursor.position()?;
                if state.dragging_pencil {
                    let (xn, yn) = to_norm(pos);
                    let pts = paint_pencil_curve(&self.spec.points, xn, yn);
                    return Some(
                        canvas::Action::publish((self.on_event)(CurvesGraphEvent::PointsChanged {
                            points: pts,
                            selected: None,
                            dragging: true,
                        }))
                        .and_capture(),
                    );
                }
                let idx = state.dragging_idx?;
                // Dragging an interior point > 18px outside the graph removes it (Photoshop behavior).
                let margin = 18.0;
                let far_out = pos.x < bounds.x - margin
                    || pos.x > bounds.x + bounds.width + margin
                    || pos.y < bounds.y - margin
                    || pos.y > bounds.y + bounds.height + margin;
                if far_out && let Some(pts) = remove_curve_point(&self.spec.points, idx) {
                    state.dragging_idx = None;
                    return Some(
                        canvas::Action::publish((self.on_event)(CurvesGraphEvent::PointsChanged {
                            points: pts,
                            selected: None,
                            dragging: false,
                        }))
                        .and_capture(),
                    );
                }
                let (xn, yn) = to_norm(pos);
                let (pts, next_idx) = move_curve_point(&self.spec.points, idx, xn, yn);
                state.dragging_idx = Some(next_idx);
                Some(
                    canvas::Action::publish((self.on_event)(CurvesGraphEvent::PointsChanged {
                        points: pts,
                        selected: Some(next_idx),
                        dragging: true,
                    }))
                    .and_capture(),
                )
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) => {
                if state.dragging_pencil {
                    state.dragging_pencil = false;
                    return Some(
                        canvas::Action::publish((self.on_event)(CurvesGraphEvent::PointsChanged {
                            points: self.spec.points.clone(),
                            selected: None,
                            dragging: false,
                        }))
                        .and_capture(),
                    );
                }
                let idx = state.dragging_idx.take()?;
                Some(
                    canvas::Action::publish((self.on_event)(CurvesGraphEvent::PointsChanged {
                        points: self.spec.points.clone(),
                        selected: Some(idx),
                        dragging: false,
                    }))
                    .and_capture(),
                )
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        const CURVE_PAD: f32 = 6.0;
        let w = bounds.width;
        let h = bounds.height;
        let pw = (w - CURVE_PAD * 2.0).max(1.0);
        let ph = (h - CURVE_PAD * 2.0).max(1.0);
        let bg = self.tokens.background;
        let border = self.tokens.border;
        let grid_col = Color { a: 0.28, ..border };
        let diag_col = Color { a: 0.35, ..self.tokens.text_muted };

        frame.fill_rectangle(Point::ORIGIN, bounds.size(), bg);

        // Background histogram
        draw_histogram_bars(
            &mut frame,
            &self.spec.histogram,
            Rectangle::new(Point::new(CURVE_PAD, CURVE_PAD), Size::new(pw, ph)),
            self.spec.channel,
            self.tokens,
            0.42,
        );

        // Grid divisions (4x4 or 10x10)
        let divs = self.spec.grid_divisions.clamp(2, 10) as usize;
        for i in 0..=divs {
            let t = i as f32 / divs as f32;
            frame.stroke(
                &Path::line(Point::new(CURVE_PAD + t * pw, CURVE_PAD), Point::new(CURVE_PAD + t * pw, CURVE_PAD + ph)),
                Stroke::default().with_color(grid_col).with_width(1.0),
            );
            frame.stroke(
                &Path::line(Point::new(CURVE_PAD, CURVE_PAD + t * ph), Point::new(CURVE_PAD + pw, CURVE_PAD + t * ph)),
                Stroke::default().with_color(grid_col).with_width(1.0),
            );
        }

        // Reference diagonal
        frame.stroke(
            &Path::line(Point::new(CURVE_PAD, CURVE_PAD + ph), Point::new(CURVE_PAD + pw, CURVE_PAD)),
            Stroke::default().with_color(diag_col).with_width(1.0),
        );

        // Curve polyline sampled from 256-entry LUT
        let curve_col = channel_iced_color(self.spec.channel, self.tokens.text);
        let path = Path::new(|b| {
            for (k, &v) in self.spec.lut.iter().enumerate() {
                let pt = Point::new(CURVE_PAD + (k as f32 / 255.0) * pw, CURVE_PAD + (1.0 - f32::from(v) / 255.0) * ph);
                if k == 0 {
                    b.move_to(pt);
                } else {
                    b.line_to(pt);
                }
            }
        });
        frame.stroke(&path, Stroke::default().with_color(curve_col).with_width(1.75));

        // Control points (Point mode only)
        if !self.spec.pencil {
            let accent = self.tokens.accent;
            for (i, p) in self.spec.points.iter().enumerate() {
                let c =
                    Point::new(CURVE_PAD + p[0].clamp(0.0, 1.0) * pw, CURVE_PAD + (1.0 - p[1].clamp(0.0, 1.0)) * ph);
                let selected = self.spec.selected_idx == Some(i);
                let circle = Path::circle(c, if selected { 4.5 } else { 3.5 });
                frame.fill(&circle, if selected { accent } else { bg });
                frame.stroke(
                    &circle,
                    Stroke::default().with_color(if selected { Color::WHITE } else { curve_col }).with_width(1.5),
                );
            }
        }

        // Outer border
        frame.stroke(
            &Path::rectangle(Point::new(0.5, 0.5), Size::new(w - 1.0, h - 1.0)),
            Stroke::default().with_color(border).with_width(1.0),
        );

        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, state: &Self::State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        if state.dragging_idx.is_some() || state.dragging_pencil {
            return mouse::Interaction::Grabbing;
        }
        if cursor.is_over(bounds) { mouse::Interaction::Crosshair } else { mouse::Interaction::default() }
    }
}

fn draw_histogram_bars(
    frame: &mut canvas::Frame,
    bins: &[u32],
    rect: Rectangle,
    channel: ToneChannel,
    tokens: ThemeTokens,
    alpha: f32,
) {
    if bins.is_empty() || rect.width <= 1.0 || rect.height <= 1.0 {
        return;
    }
    let max_bin = bins.iter().copied().max().unwrap_or(0);
    if max_bin == 0 {
        return;
    }
    let log_max = (max_bin as f32 + 1.0).ln().max(1e-4);
    let base_col = channel_iced_color(channel, tokens.text_muted);
    let bar_col = Color { a: alpha, ..base_col };
    let n = bins.len();
    let step = rect.width / n as f32;
    for (i, &count) in bins.iter().enumerate() {
        if count == 0 {
            continue;
        }
        let h_norm = ((count as f32 + 1.0).ln() / log_max).clamp(0.0, 1.0);
        let bh = h_norm * rect.height;
        frame.fill_rectangle(
            Point::new(rect.x + i as f32 * step, rect.y + rect.height - bh),
            Size::new(step.max(1.0), bh),
            bar_col,
        );
    }
}

fn draw_triangle_handle(frame: &mut canvas::Frame, cx: f32, top_y: f32, fill: Color, stroke: Color) {
    let half = 5.0;
    let h = 9.0;
    let tri = Path::new(|b| {
        b.move_to(Point::new(cx, top_y));
        b.line_to(Point::new(cx + half, top_y + h));
        b.line_to(Point::new(cx - half, top_y + h));
        b.close();
    });
    frame.fill(&tri, fill);
    frame.stroke(&tri, Stroke::default().with_color(stroke).with_width(1.0));
}

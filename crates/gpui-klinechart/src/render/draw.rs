use gpui_kit::{
    App, Bounds, Corners, FontWeight, Hsla, PathBuilder, Pixels, TextAlign, Window, fill, point,
    px, size,
};

use crate::style::{LinePattern, LineStyle, PointShape};

use super::context::RenderContext;

pub(super) fn paint_text(
    window: &mut Window,
    cx: &mut App,
    text: &str,
    origin: (f32, f32),
    style: (f32, Hsla, FontWeight),
    ctx: &RenderContext<'_>,
) {
    paint_text_aligned(
        window,
        cx,
        text,
        origin,
        (TextAlign::Left, None),
        style,
        ctx,
    );
}

pub(super) fn paint_text_aligned(
    window: &mut Window,
    cx: &mut App,
    text: &str,
    (x, y): (f32, f32),
    (align, align_width): (TextAlign, Option<Pixels>),
    (font_size, color, weight): (f32, Hsla, FontWeight),
    ctx: &RenderContext<'_>,
) {
    let shaped = ctx.shape_label(
        window,
        text,
        font_size,
        color,
        weight,
        &ctx.style.font_family,
    );
    let _ = shaped.paint(
        point(px(x), px(y)),
        px(font_size * 1.25),
        align,
        align_width,
        window,
        cx,
    );
}

/// Paints a horizontal or vertical line with explicit logical width and
/// [`LinePattern`]. When `width` is `1.0` and `pattern` is `Solid`, uses a
/// crisp single physical pixel (`hairline`) matching the 0.1.0 defaults.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_styled_line(
    window: &mut Window,
    start: (f64, f64),
    end: (f64, f64),
    width: f32,
    pattern: LinePattern,
    color: Hsla,
    hairline: f64,
) {
    let is_default_width = (width - 1.0).abs() <= f32::EPSILON;
    match pattern {
        LinePattern::Solid => {
            let thickness = if is_default_width {
                hairline
            } else {
                hairline.max(f64::from(width))
            };
            let is_horizontal = (end.1 - start.1).abs() <= (end.0 - start.0).abs();
            let (x, y, w, h) = if is_horizontal {
                let x = start.0.min(end.0);
                let w = (end.0 - start.0).abs().max(thickness);
                let y = start.1.min(end.1)
                    - if is_default_width {
                        0.0
                    } else {
                        thickness * 0.5
                    };
                (x, y, w, thickness)
            } else {
                let y = start.1.min(end.1);
                let h = (end.1 - start.1).abs().max(thickness);
                let x = start.0.min(end.0)
                    - if is_default_width {
                        0.0
                    } else {
                        thickness * 0.5
                    };
                (x, y, thickness, h)
            };
            window.paint_quad(fill(
                Bounds::new(
                    point(px(x as f32), px(y as f32)),
                    size(px(w as f32), px(h as f32)),
                ),
                color,
            ));
        }
        LinePattern::Dashed { dash, gap } => {
            let mut builder = new_dashed_stroke(width, dash, gap, hairline);
            builder.move_to(point(px(start.0 as f32), px(start.1 as f32)));
            builder.line_to(point(px(end.0 as f32), px(end.1 as f32)));
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        }
    }
}

/// Creates a dashed stroke [`PathBuilder`] matching [`paint_styled_line`]'s
/// hairline/dash clamping rules so callers can batch multiple grid lines sharing
/// one style into a single GPU draw call.
pub(super) fn new_dashed_stroke(width: f32, dash: f32, gap: f32, hairline: f64) -> PathBuilder {
    let is_default_width = (width - 1.0).abs() <= f32::EPSILON;
    let stroke_w = if is_default_width {
        hairline.max(1.0) as f32
    } else {
        width.max(hairline as f32)
    };
    let min_seg = hairline.max(0.5) as f32;
    PathBuilder::stroke(px(stroke_w)).dash_array(&[px(dash.max(min_seg)), px(gap.max(min_seg))])
}

/// Appends one diamond marker polygon into a shared fill [`PathBuilder`] so all
/// visible diamond markers in a series render in a single GPU draw call.
pub(super) fn append_diamond(builder: &mut PathBuilder, x: f64, y: f64, radius: f64) {
    builder.move_to(point(px(x as f32), px((y - radius) as f32)));
    builder.line_to(point(px((x + radius) as f32), px(y as f32)));
    builder.line_to(point(px(x as f32), px((y + radius) as f32)));
    builder.line_to(point(px((x - radius) as f32), px(y as f32)));
    builder.close();
}

pub(super) fn paint_point_marker(
    window: &mut Window,
    x: f64,
    y: f64,
    style: &LineStyle,
    color: Hsla,
) {
    let radius = f64::from(style.point_radius);
    match style.point_shape {
        PointShape::Diamond => {
            let mut diamond = PathBuilder::fill();
            append_diamond(&mut diamond, x, y, radius);
            if let Ok(path) = diamond.build() {
                window.paint_path(path, color);
            }
        }
        shape => {
            let marker_size = (radius * 2.0) as f32;
            let mut marker = fill(
                Bounds::new(
                    point(px((x - radius) as f32), px((y - radius) as f32)),
                    size(px(marker_size), px(marker_size)),
                ),
                color,
            );
            if shape == PointShape::Circle {
                marker.corner_radii = Corners::all(px(marker_size * 0.5));
            }
            window.paint_quad(marker);
        }
    }
}

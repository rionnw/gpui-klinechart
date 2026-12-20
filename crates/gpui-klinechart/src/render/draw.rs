use gpui_kit::{
    App, Bounds, Corners, FontWeight, Hsla, PathBuilder, Pixels, TextAlign, Window, fill, point,
    px, size,
};

use crate::style::{LineStyle, PointShape};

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
            diamond.move_to(point(px(x as f32), px((y - radius) as f32)));
            diamond.line_to(point(px((x + radius) as f32), px(y as f32)));
            diamond.line_to(point(px(x as f32), px((y + radius) as f32)));
            diamond.line_to(point(px((x - radius) as f32), px(y as f32)));
            diamond.close();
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

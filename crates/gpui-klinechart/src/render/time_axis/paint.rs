//! Vertical grid and time-axis tick/label canvas rendering.

use gpui_kit::{App, Bounds, ContentMask, FontWeight, TextAlign, Window, fill, point, px, size};
use gpui_klinechart_core::TimeTickWeight;

use crate::render::context::RenderContext;
use crate::render::draw::{new_dashed_stroke, paint_styled_line, paint_text_aligned};
use crate::style::LinePattern;

use super::{SelectedTimeTick, format_weighted_time_label_into};

pub(in crate::render) fn paint_vertical_grid(
    window: &mut Window,
    selected: &[SelectedTimeTick],
    ctx: &RenderContext<'_>,
) {
    if selected.is_empty() {
        return;
    }
    let stack_height = (ctx.stack_bottom - ctx.layout.plot_y).max(0.0);
    if stack_height <= 0.0 {
        return;
    }
    window.with_content_mask(
        Some(ContentMask {
            bounds: ctx.stack_bounds,
        }),
        |window| match ctx.style.grid_line_pattern {
            LinePattern::Solid => {
                for &(_, _, center_x) in selected {
                    if center_x < ctx.layout.plot_x || center_x > ctx.layout.plot_right {
                        continue;
                    }
                    let snapped_x = ctx.snap(center_x);
                    paint_styled_line(
                        window,
                        (snapped_x, ctx.layout.plot_y),
                        (snapped_x, ctx.stack_bottom),
                        1.0,
                        LinePattern::Solid,
                        ctx.palette.grid_line,
                        ctx.hairline,
                    );
                }
            }
            LinePattern::Dashed { dash, gap } => {
                let mut builder = new_dashed_stroke(1.0, dash, gap, ctx.hairline);
                let mut has_segment = false;
                let top = ctx.layout.plot_y as f32;
                let bottom = ctx.stack_bottom as f32;
                for &(_, _, center_x) in selected {
                    if center_x < ctx.layout.plot_x || center_x > ctx.layout.plot_right {
                        continue;
                    }
                    let sx = ctx.snap(center_x) as f32;
                    builder.move_to(point(px(sx), px(top)));
                    builder.line_to(point(px(sx), px(bottom)));
                    has_segment = true;
                }
                if has_segment && let Ok(path) = builder.build() {
                    window.paint_path(path, ctx.palette.grid_line);
                }
            }
        },
    );
}

pub(in crate::render) fn paint_time_axis(
    window: &mut Window,
    cx: &mut App,
    selected: &[SelectedTimeTick],
    max_label_width: f64,
    label_buf: &mut String,
    ctx: &RenderContext<'_>,
) {
    if selected.is_empty() {
        return;
    }
    let font_size = ctx.style.small_font_size;
    let ticks_top = ctx.stack_bottom;
    window.with_content_mask(
        Some(ContentMask {
            bounds: ctx.time_axis_bounds,
        }),
        |window| {
            for &(timestamp, weight, center_x) in selected {
                if center_x < ctx.layout.plot_x - max_label_width
                    || center_x > ctx.layout.plot_right + max_label_width
                {
                    continue;
                }
                let snapped_x = ctx.snap(center_x);
                window.paint_quad(fill(
                    Bounds::new(
                        point(px(snapped_x as f32), px(ticks_top as f32)),
                        size(px(ctx.hairline as f32), px(4.0)),
                    ),
                    ctx.palette.border,
                ));
                format_weighted_time_label_into(label_buf, timestamp, weight, ctx.style);
                let font_weight = if weight >= TimeTickWeight::Month {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                };
                paint_text_aligned(
                    window,
                    cx,
                    label_buf,
                    (center_x as f32, (ticks_top + 6.0) as f32),
                    (TextAlign::Center, Some(px(0.0))),
                    (font_size, ctx.palette.muted_text, font_weight),
                    ctx,
                );
            }
        },
    );
}

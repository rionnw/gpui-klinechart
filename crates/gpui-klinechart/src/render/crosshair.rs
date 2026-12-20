//! Read-only GPUI canvas renderer for a pre-resolved crosshair and its axis
//! badges. All magnet snapping and coordinate resolution lives in
//! `runtime::crosshair`.

use gpui_kit::{App, Bounds, FontWeight, PathBuilder, TextAlign, Window, fill, point, px, size};

use crate::runtime::crosshair::ResolvedCrosshair;
use crate::style::{LinePattern, format_pane_label, format_time_label};

use super::axis::{centered_text_y, paint_value_tag};
use super::context::RenderContext;

fn paint_crosshair_line(
    window: &mut Window,
    start: (f64, f64),
    end: (f64, f64),
    color: gpui_kit::Hsla,
    ctx: &RenderContext<'_>,
) {
    match ctx.style.crosshair_pattern {
        LinePattern::Solid => {
            let x = start.0.min(end.0);
            let y = start.1.min(end.1);
            let w = (end.0 - start.0).abs().max(ctx.hairline);
            let h = (end.1 - start.1).abs().max(ctx.hairline);
            window.paint_quad(fill(
                Bounds::new(
                    point(px(x as f32), px(y as f32)),
                    size(px(w as f32), px(h as f32)),
                ),
                color,
            ));
        }
        LinePattern::Dashed { dash, gap } => {
            let mut builder = PathBuilder::stroke(px(ctx.hairline.max(1.0) as f32))
                .dash_array(&[px(dash), px(gap)]);
            builder.move_to(point(px(start.0 as f32), px(start.1 as f32)));
            builder.line_to(point(px(end.0 as f32), px(end.1 as f32)));
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        }
    }
}

pub(super) fn paint_crosshair(
    window: &mut Window,
    cx: &mut App,
    resolved: Option<ResolvedCrosshair>,
    ctx: &RenderContext<'_>,
) {
    let Some(resolved) = resolved else {
        return;
    };
    let show_vertical = ctx.style.show_crosshair_vertical;
    let show_horizontal = ctx.style.show_crosshair_horizontal;
    if !show_vertical && !show_horizontal {
        return;
    }
    let layout = ctx.layout;
    let line_color = ctx.crosshair_color;
    let sx = ctx.snap(resolved.x);

    if show_vertical && resolved.in_plot_x {
        paint_crosshair_line(
            window,
            (sx, layout.plot_y),
            (sx, ctx.stack_bottom),
            line_color,
            ctx,
        );
    }

    if show_horizontal && resolved.show_horizontal {
        let sy = ctx.snap(resolved.y);
        paint_crosshair_line(
            window,
            (layout.plot_x, sy),
            (layout.plot_right, sy),
            line_color,
            ctx,
        );

        if ctx.style.show_value_axis
            && layout.axis_w > 0.0
            && let Some(value) = resolved.value
            && let Some(pane) = ctx.panes.get(resolved.pane_index)
        {
            let value_format = ctx
                .pane_axes
                .get(resolved.pane_index)
                .and_then(|axis| axis.value_format.as_ref());
            let label = format_pane_label(
                value,
                pane.value_step,
                pane.scale_mode,
                pane.scale_base,
                ctx.style.value_min_move,
                value_format,
                ctx.style.value_formatter.as_ref(),
            );
            paint_value_tag(
                window,
                cx,
                &label,
                sy,
                pane.axis_bounds,
                ctx.palette.border,
                ctx.palette.text,
                ctx,
            );
        }
    }

    let time_h = f32::from(ctx.time_axis_bounds.size.height) as f64;
    if !show_vertical || !resolved.in_plot_x || !ctx.style.show_time_axis || time_h <= 0.0 {
        return;
    }
    if let Some(timestamp) = resolved.timestamp {
        let label = format_time_label(timestamp, ctx.style);
        let small_font = ctx.style.small_font_size;
        let shaped = ctx.shape_label(
            window,
            &label,
            small_font,
            ctx.palette.text,
            FontWeight::NORMAL,
            &ctx.style.font_family,
        );
        let text_w = f32::from(shaped.width) as f64;
        let badge_w = (text_w + 14.0).max(46.0);
        let badge_h = (time_h - 4.0).clamp(18.0, 22.0);
        let badge_x =
            (resolved.x - badge_w * 0.5).clamp(layout.plot_x, layout.plot_right - badge_w);
        let badge_y = ctx.stack_bottom + (time_h - badge_h) * 0.5;
        window.paint_quad(fill(
            Bounds::new(
                point(px(badge_x as f32), px(badge_y as f32)),
                size(px(badge_w as f32), px(badge_h as f32)),
            ),
            ctx.palette.border,
        ));
        let text_y = centered_text_y(badge_y, badge_h, small_font);
        let text_x = badge_x + (badge_w - text_w) * 0.5;
        let _ = shaped.paint(
            point(px(text_x as f32), px(text_y as f32)),
            px(small_font * 1.25),
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }
}

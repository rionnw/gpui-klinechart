//! Area series renderer: vertical gradient fill below the curve plus stroke.

use std::ops::Range;

use gpui_kit::{Hsla, PathBuilder, Window, linear_color_stop, linear_gradient, point, px};
use gpui_klinechart_core::ValueProjection;

use crate::style::{AreaStyle, LinePattern, LineType};

use super::context::{RenderContext, ScalarSlice};
use super::line::{for_each_polyline_point, line_stroke_visible_range, paint_line_points};

pub(super) fn paint_area_series(
    window: &mut Window,
    values: ScalarSlice<'_>,
    style_and_colors: (&AreaStyle, (Hsla, Hsla, Hsla, Hsla)),
    pane_bottom: f64,
    projection: &ValueProjection,
    visible: Range<usize>,
    ctx: &RenderContext<'_>,
) {
    let (style, (top_color, bottom_color, line_color, point_color)) = style_and_colors;
    let stroke_visible = line_stroke_visible_range(visible.clone(), ctx.model.view_len());
    let draw_fill = pane_bottom.is_finite();
    let mut fill_builder = PathBuilder::fill();
    let mut stroke_builder = PathBuilder::stroke(px(style.line.width));
    if let LinePattern::Dashed { dash, gap } = style.line.pattern {
        stroke_builder = stroke_builder.dash_array(&[px(dash), px(gap)]);
    }
    let mut run_count = 0usize;
    let mut first_pt: Option<(f64, f64)> = None;
    let mut last_x = 0.0_f64;
    let mut prev_y = 0.0_f64;
    let mut has_polygon = false;
    let mut has_stroke = false;
    let mut segment_open = false;
    let is_step = style.line.line_type == LineType::Step;

    let close_run = |builder: &mut PathBuilder,
                     run_count: &mut usize,
                     first_pt: &mut Option<(f64, f64)>,
                     last_x: f64,
                     has_polygon: &mut bool| {
        if draw_fill && *run_count >= 2 {
            builder.line_to(point(px(last_x as f32), px(pane_bottom as f32)));
            builder.close();
            *has_polygon = true;
        }
        *run_count = 0;
        *first_pt = None;
    };

    for_each_polyline_point(values, projection, stroke_visible, ctx, |pt| match pt {
        Some((x, y)) => {
            if segment_open {
                if is_step {
                    stroke_builder.line_to(point(px(x as f32), px(prev_y as f32)));
                }
                stroke_builder.line_to(point(px(x as f32), px(y as f32)));
                has_stroke = true;
            } else {
                stroke_builder.move_to(point(px(x as f32), px(y as f32)));
                segment_open = true;
            }
            if draw_fill {
                if run_count == 0 {
                    first_pt = Some((x, y));
                    last_x = x;
                    run_count = 1;
                } else {
                    if run_count == 1
                        && let Some((fx, fy)) = first_pt
                    {
                        fill_builder.move_to(point(px(fx as f32), px(pane_bottom as f32)));
                        fill_builder.line_to(point(px(fx as f32), px(fy as f32)));
                    }
                    if is_step {
                        fill_builder.line_to(point(px(x as f32), px(prev_y as f32)));
                    }
                    fill_builder.line_to(point(px(x as f32), px(y as f32)));
                    last_x = x;
                    run_count += 1;
                }
            }
            prev_y = y;
        }
        None => {
            segment_open = false;
            close_run(
                &mut fill_builder,
                &mut run_count,
                &mut first_pt,
                last_x,
                &mut has_polygon,
            );
        }
    });
    close_run(
        &mut fill_builder,
        &mut run_count,
        &mut first_pt,
        last_x,
        &mut has_polygon,
    );

    if has_polygon && let Ok(path) = fill_builder.build() {
        let gradient = linear_gradient(
            180.0,
            linear_color_stop(top_color, 0.0),
            linear_color_stop(bottom_color, 1.0),
        );
        window.paint_path(path, gradient);
    }
    if has_stroke && let Ok(path) = stroke_builder.build() {
        window.paint_path(path, line_color);
    }
    if style.line.show_points {
        paint_line_points(
            window,
            values,
            &style.line,
            point_color,
            projection,
            visible,
            ctx,
        );
    }
}

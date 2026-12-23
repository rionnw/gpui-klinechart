use std::ops::Range;

use gpui_kit::{Hsla, PathBuilder, Window, point, px};
use gpui_klinechart_core::ValueProjection;

use crate::style::{LinePattern, LineStyle, LineType, PointShape};

use super::conflation::conflation_iteration_range;
use super::context::{RenderContext, ScalarSlice};
use super::draw::{append_diamond, paint_point_marker};

pub(super) fn paint_line_series(
    window: &mut Window,
    values: ScalarSlice<'_>,
    style: &LineStyle,
    colors: (Hsla, Hsla),
    projection: &ValueProjection,
    visible: Range<usize>,
    ctx: &RenderContext<'_>,
) {
    let (stroke_color, point_color) = colors;
    let stroke_visible = line_stroke_visible_range(visible.clone(), ctx.model.view_len());
    paint_line_stroke(
        window,
        values,
        style,
        stroke_color,
        projection,
        stroke_visible,
        ctx,
    );
    if style.show_points {
        paint_line_points(window, values, style, point_color, projection, visible, ctx);
    }
}

fn paint_line_stroke(
    window: &mut Window,
    values: ScalarSlice<'_>,
    style: &LineStyle,
    color: Hsla,
    projection: &ValueProjection,
    visible: Range<usize>,
    ctx: &RenderContext<'_>,
) {
    let mut path_builder = PathBuilder::stroke(px(style.width));
    if let LinePattern::Dashed { dash, gap } = style.pattern {
        path_builder = path_builder.dash_array(&[px(dash), px(gap)]);
    }
    let mut segment_open = false;
    let mut prev_y: Option<f64> = None;
    let is_step = style.line_type == LineType::Step;
    for_each_polyline_point(values, projection, visible, ctx, |pt| match pt {
        Some((x, y)) => {
            if segment_open {
                if is_step && let Some(py) = prev_y {
                    path_builder.line_to(point(px(x as f32), px(py as f32)));
                }
                path_builder.line_to(point(px(x as f32), px(y as f32)));
            } else {
                path_builder.move_to(point(px(x as f32), px(y as f32)));
                segment_open = true;
            }
            prev_y = Some(y);
        }
        None => {
            segment_open = false;
            prev_y = None;
        }
    });
    if let Ok(path) = path_builder.build() {
        window.paint_path(path, color);
    }
}

/// Visits screen-space polyline vertices `(x, y)` for a scalar series, using
/// `line_bucket_envelope_points` automatically when conflation is active.
/// Yields `None` whenever a gap breaks the polyline.
pub(super) fn for_each_polyline_point(
    values: ScalarSlice<'_>,
    projection: &ValueProjection,
    visible: Range<usize>,
    ctx: &RenderContext<'_>,
    mut visit: impl FnMut(Option<(f64, f64)>),
) {
    let Some(time_projection) = ctx.time_projection else {
        return;
    };
    let step = ctx.conflation_step();
    if step <= 1 {
        ctx.model
            .for_each_source_index_in_view(visible, |view_index, source_index| {
                let Some(value) = values.get(source_index) else {
                    visit(None);
                    return;
                };
                if !value.is_finite() {
                    visit(None);
                    return;
                }
                let (Some(x), Some(y)) = (
                    time_projection.bar_center_x(view_index),
                    projection.value_to_y(value),
                ) else {
                    visit(None);
                    return;
                };
                visit(Some((x, y)));
            });
        return;
    }
    let range = conflation_iteration_range(visible, ctx.model.view_len(), step);
    if range.is_empty() {
        return;
    }
    let mut current_bucket = usize::MAX;
    let mut has_value = false;
    let mut first = (0usize, 0.0_f64);
    let mut last = (0usize, 0.0_f64);
    let mut min = (0usize, 0.0_f64);
    let mut max = (0usize, 0.0_f64);
    let mut emit = |points: [(usize, f64); 4], count: usize| {
        if count == 0 {
            visit(None);
            return;
        }
        for &(index, value) in &points[..count] {
            let (Some(x), Some(y)) = (
                time_projection.bar_center_x(index),
                projection.value_to_y(value),
            ) else {
                visit(None);
                continue;
            };
            visit(Some((x, y)));
        }
    };
    ctx.model
        .for_each_source_index_in_view(range, |view_index, source_index| {
            let bucket = view_index / step;
            if bucket != current_bucket {
                if current_bucket != usize::MAX {
                    let (points, count) =
                        line_bucket_envelope_points(has_value, first, min, max, last);
                    emit(points, count);
                }
                current_bucket = bucket;
                has_value = false;
            }
            let Some(value) = values.get(source_index) else {
                return;
            };
            if !value.is_finite() {
                return;
            }
            let point = (view_index, value);
            if has_value {
                last = point;
                if value < min.1 {
                    min = point;
                }
                if value > max.1 {
                    max = point;
                }
            } else {
                has_value = true;
                first = point;
                last = point;
                min = point;
                max = point;
            }
        });
    if current_bucket != usize::MAX {
        let (points, count) = line_bucket_envelope_points(has_value, first, min, max, last);
        emit(points, count);
    }
}

fn line_bucket_envelope_points(
    has_value: bool,
    first: (usize, f64),
    min: (usize, f64),
    max: (usize, f64),
    last: (usize, f64),
) -> ([(usize, f64); 4], usize) {
    let mut points = [(0usize, 0.0_f64); 4];
    if !has_value {
        return (points, 0);
    }
    let ordered = if min.0 <= max.0 {
        [first, min, max, last]
    } else {
        [first, max, min, last]
    };
    let mut count = 0usize;
    for point in ordered {
        if count == 0 || points[count - 1].0 != point.0 {
            points[count] = point;
            count += 1;
        }
    }
    (points, count)
}

pub(super) fn paint_line_points(
    window: &mut Window,
    values: ScalarSlice<'_>,
    style: &LineStyle,
    color: Hsla,
    projection: &ValueProjection,
    visible: Range<usize>,
    ctx: &RenderContext<'_>,
) {
    let Some(time_projection) = ctx.time_projection else {
        return;
    };
    let is_diamond = style.point_shape == PointShape::Diamond;
    let radius = f64::from(style.point_radius);
    let mut diamond_builder = is_diamond.then(PathBuilder::fill);
    let mut has_diamond = false;
    let mut emit_point = |window: &mut Window, x: f64, y: f64| {
        if let Some(ref mut builder) = diamond_builder {
            append_diamond(builder, x, y, radius);
            has_diamond = true;
        } else {
            paint_point_marker(window, x, y, style, color);
        }
    };
    let step = ctx.conflation_step();
    if step <= 1 {
        ctx.model
            .for_each_source_index_in_view(visible, |view_index, source_index| {
                let Some(value) = values.get(source_index) else {
                    return;
                };
                let (Some(x), Some(y)) = (
                    time_projection.bar_center_x(view_index),
                    projection.value_to_y(value),
                ) else {
                    return;
                };
                emit_point(window, x, y);
            });
    } else {
        let range = conflation_iteration_range(visible, ctx.model.view_len(), step);
        if range.is_empty() {
            return;
        }
        let mut current_bucket = usize::MAX;
        let mut representative: Option<(usize, f64)> = None;
        let mut paint_representative =
            |window: &mut Window, representative: &mut Option<(usize, f64)>| {
                let Some((view_index, value)) = representative.take() else {
                    return;
                };
                let (Some(x), Some(y)) = (
                    time_projection.bar_center_x(view_index),
                    projection.value_to_y(value),
                ) else {
                    return;
                };
                emit_point(window, x, y);
            };
        ctx.model
            .for_each_source_index_in_view(range, |view_index, source_index| {
                let bucket = view_index / step;
                if bucket != current_bucket {
                    paint_representative(window, &mut representative);
                    current_bucket = bucket;
                }
                let Some(value) = values.get(source_index) else {
                    return;
                };
                if !value.is_finite() {
                    return;
                }
                representative = Some((view_index, value));
            });
        paint_representative(window, &mut representative);
    }
    if has_diamond
        && let Some(builder) = diamond_builder
        && let Ok(path) = builder.build()
    {
        window.paint_path(path, color);
    }
}

pub(super) fn line_stroke_visible_range(visible: Range<usize>, total: usize) -> Range<usize> {
    let start = visible.start.saturating_sub(1).min(total);
    let end = visible.end.saturating_add(1).min(total);
    start..end.max(start)
}

#[cfg(test)]
mod tests {
    use super::{line_bucket_envelope_points, line_stroke_visible_range};

    #[test]
    fn line_stroke_range_overscans_edges_and_clamps_to_view() {
        assert_eq!(line_stroke_visible_range(0..10, 20), 0..11);
        assert_eq!(line_stroke_visible_range(5..10, 20), 4..11);
        assert_eq!(line_stroke_visible_range(0..20, 20), 0..20);
        assert_eq!(line_stroke_visible_range(19..20, 20), 18..20);
        assert_eq!(line_stroke_visible_range(10..10, 5), 5..5);
    }

    #[test]
    fn line_bucket_envelope_preserves_extremes_in_index_order() {
        let (points, count) =
            line_bucket_envelope_points(true, (0, 10.0), (1, 4.0), (3, 20.0), (5, 12.0));
        assert_eq!(
            &points[..count],
            &[(0, 10.0), (1, 4.0), (3, 20.0), (5, 12.0)]
        );

        let (points, count) =
            line_bucket_envelope_points(true, (0, 10.0), (2, 3.0), (1, 18.0), (4, 9.0));
        assert_eq!(
            &points[..count],
            &[(0, 10.0), (1, 18.0), (2, 3.0), (4, 9.0)]
        );

        let (points, count) =
            line_bucket_envelope_points(true, (0, 5.0), (0, 5.0), (1, 9.0), (1, 9.0));
        assert_eq!(&points[..count], &[(0, 5.0), (1, 9.0)]);

        let (_, count) = line_bucket_envelope_points(false, (0, 0.0), (0, 0.0), (0, 0.0), (0, 0.0));
        assert_eq!(count, 0);
    }
}

//! Layout geometry, coordinate mapping, time formatting, and dual-pane canvas
//! painting for [`super::EquityCurveChart`] and [`paint_equity_curve`].

use gpui_kit::{
    App, Bounds, ContentMask, Corners, Edges, FontWeight, PathBuilder, Pixels, Window, fill,
    linear_color_stop, linear_gradient, point, px, size,
};
use gpui_klinechart::core::{ValueConstraint, civil_time_parts, fitted_value_range};
use gpui_klinechart::{ChartRenderCache, Color, LinePattern, LineStyle};

use super::{
    DrawdownSummary, EquityCurveStyle, EquityFillMode, EquityHoverState, EquityPoint,
    EquitySelection, EquitySeries, EquitySeriesRole, PeriodMetrics, compute_period_metrics,
    underwater_drawdown,
};
use std::rc::Rc;

use crate::color_scale::relative_luminance;
use crate::render_util::{
    bounds_cache_key, color_to_hsla, for_each_lttb_point, format_compact_number, format_signed_pct,
    make_line, nice_axis_ticks, paint_dot, paint_horizontal_line, paint_pill_badge, paint_text,
    paint_tooltip_card, paint_vertical_line, resolve_dash_array, shape_text,
};

const OUTER_PAD_LEFT: f64 = 10.0;
const OUTER_PAD_TOP: f64 = 6.0;
const OUTER_PAD_RIGHT: f64 = 4.0;
const LEGEND_HEIGHT: f64 = 24.0;
const TIME_AXIS_HEIGHT: f64 = 22.0;
const PANE_GAP: f64 = 8.0;
const Y_AXIS_MIN_WIDTH: f64 = 54.0;
const Y_AXIS_MAX_WIDTH: f64 = 84.0;
const PLOT_VERTICAL_PAD_PX: f64 = 10.0;
const DD_MIN_FLOOR: f64 = -0.02;
const MS_PER_DAY: i128 = 86_400_000;

/// Hit-test rectangle for an interactive series toggle chip in the legend strip.
#[derive(Debug, Clone)]
pub(super) struct LegendChipHit {
    pub(super) series_id: String,
    pub(super) bounds: Bounds<Pixels>,
}

/// Pre-resolved pixel layout for the dual-pane equity chart inside `bounds`.
#[derive(Debug, Clone, Copy)]
pub(super) struct EquityLayout {
    pub(super) container: Bounds<Pixels>,
    pub(super) legend_rect: Option<Bounds<Pixels>>,
    pub(super) upper_plot: Bounds<Pixels>,
    pub(super) lower_plot: Option<Bounds<Pixels>>,
    pub(super) time_axis: Option<Bounds<Pixels>>,
    pub(super) y_axis_width: f64,
    pub(super) t_min: i64,
    pub(super) t_max: i64,
}

impl EquityLayout {
    pub(super) fn compute(
        bounds: Bounds<Pixels>,
        series: &[EquitySeries],
        style: &EquityCurveStyle,
        t_range: Option<(i64, i64)>,
        y_axis_width: f64,
        has_drawdown: bool,
    ) -> Option<Self> {
        let x0 = f32::from(bounds.origin.x) as f64;
        let y0 = f32::from(bounds.origin.y) as f64;
        let total_w = f32::from(bounds.size.width) as f64;
        let total_h = f32::from(bounds.size.height) as f64;
        if !x0.is_finite()
            || !y0.is_finite()
            || !total_w.is_finite()
            || !total_h.is_finite()
            || total_w <= 24.0
            || total_h <= 24.0
        {
            return None;
        }

        let max_axis_w = Y_AXIS_MAX_WIDTH.min(total_w * 0.35);
        let axis_w = if total_w < 160.0 || max_axis_w < Y_AXIS_MIN_WIDTH {
            0.0
        } else {
            y_axis_width.clamp(Y_AXIS_MIN_WIDTH.min(max_axis_w), max_axis_w)
        };
        let pad_left = if total_w < 80.0 { 4.0 } else { OUTER_PAD_LEFT };
        let pad_right = if total_w < 80.0 { 4.0 } else { OUTER_PAD_RIGHT };
        let plot_x = x0 + pad_left;
        let plot_w = (total_w - pad_left - pad_right - axis_w).max(0.0);
        if plot_w <= 4.0 {
            return None;
        }

        let show_legend = style.show_legend && !series.is_empty() && total_h >= 96.0;
        let legend_h = if show_legend { LEGEND_HEIGHT } else { 0.0 };
        let legend_rect = show_legend.then(|| {
            Bounds::new(
                point(px(plot_x as f32), px((y0 + OUTER_PAD_TOP) as f32)),
                size(px((plot_w + axis_w) as f32), px(LEGEND_HEIGHT as f32)),
            )
        });

        let show_time_axis = total_h >= 72.0;
        let time_h = if show_time_axis {
            TIME_AXIS_HEIGHT
        } else {
            0.0
        };
        let content_top = y0 + OUTER_PAD_TOP + legend_h;
        let content_bottom = y0 + total_h - time_h;
        let content_h = (content_bottom - content_top).max(0.0);
        if content_h <= 4.0 {
            return None;
        }

        let want_dd = has_drawdown
            && style.show_drawdown
            && style.drawdown_height_ratio > 0.0
            && content_h >= 90.0;
        let (upper_h, lower_plot) = if want_dd {
            let ratio = f64::from(style.drawdown_height_ratio).clamp(0.0, 0.5);
            let avail = (content_h - PANE_GAP).max(2.0);
            let dd_h = (avail * ratio).max(24.0).min(avail * 0.5);
            let up_h = (avail - dd_h).max(24.0);
            let dd_y = content_top + up_h + PANE_GAP;
            (
                up_h,
                Some(Bounds::new(
                    point(px(plot_x as f32), px(dd_y as f32)),
                    size(px(plot_w as f32), px(dd_h as f32)),
                )),
            )
        } else {
            (content_h, None)
        };

        let upper_plot = Bounds::new(
            point(px(plot_x as f32), px(content_top as f32)),
            size(px(plot_w as f32), px(upper_h as f32)),
        );
        let time_axis = show_time_axis.then(|| {
            Bounds::new(
                point(px(plot_x as f32), px(content_bottom as f32)),
                size(px(plot_w as f32), px(TIME_AXIS_HEIGHT as f32)),
            )
        });
        let (t_min, t_max) = t_range.unwrap_or((0, 0));

        Some(Self {
            container: bounds,
            legend_rect,
            upper_plot,
            lower_plot,
            time_axis,
            y_axis_width: axis_w,
            t_min,
            t_max,
        })
    }

    #[inline]
    pub(super) fn plot_x0(&self) -> f64 {
        f32::from(self.upper_plot.origin.x) as f64
    }

    #[inline]
    pub(super) fn plot_w(&self) -> f64 {
        f32::from(self.upper_plot.size.width) as f64
    }

    #[inline]
    pub(super) fn map_x(&self, ts: i64) -> f64 {
        let x0 = self.plot_x0();
        let w = self.plot_w();
        let span = i128::from(self.t_max) - i128::from(self.t_min);
        if span <= 0 {
            x0 + w * 0.5
        } else {
            let rel = (i128::from(ts) - i128::from(self.t_min)) as f64 / span as f64;
            x0 + rel * w
        }
    }

    #[inline]
    pub(super) fn unmap_x_timestamp(&self, abs_x: f64) -> i64 {
        let x0 = self.plot_x0();
        let w = self.plot_w();
        if w <= 0.0 {
            return self.t_min;
        }
        let ratio = ((abs_x - x0) / w).clamp(0.0, 1.0);
        let span = i128::from(self.t_max) - i128::from(self.t_min);
        if span <= 0 {
            return self.t_min;
        }
        let ts = i128::from(self.t_min) + (span as f64 * ratio).round() as i128;
        ts.clamp(i64::MIN as i128, i64::MAX as i128) as i64
    }

    #[inline]
    pub(super) fn contains_plot_x_y(&self, abs_x: f32, abs_y: f32) -> bool {
        let in_rect = |b: Bounds<Pixels>| {
            let x0 = f32::from(b.origin.x);
            let y0 = f32::from(b.origin.y);
            let x1 = x0 + f32::from(b.size.width);
            let y1 = y0 + f32::from(b.size.height);
            abs_x >= x0 && abs_x <= x1 && abs_y >= y0 && abs_y <= y1
        };
        in_rect(self.upper_plot) || self.lower_plot.is_some_and(in_rect)
    }
}

pub(super) fn find_primary_index(series: &[EquitySeries]) -> Option<usize> {
    series
        .iter()
        .position(|s| s.role == EquitySeriesRole::Primary)
        .or_else(|| (!series.is_empty()).then_some(0))
}

pub(super) fn find_benchmark_index(series: &[EquitySeries]) -> Option<usize> {
    series
        .iter()
        .position(|s| s.role == EquitySeriesRole::Benchmark)
}

pub(super) fn find_visible_ref_index(
    series: &[EquitySeries],
    primary_idx: Option<usize>,
) -> Option<usize> {
    primary_idx
        .filter(|&i| series[i].visible && !series[i].points.is_empty())
        .or_else(|| {
            series
                .iter()
                .position(|s| s.visible && !s.points.is_empty())
        })
}

pub(super) fn time_bounds(series: &[EquitySeries]) -> Option<(i64, i64)> {
    let mut min_t = i64::MAX;
    let mut max_t = i64::MIN;
    let mut found = false;

    for s in series {
        if !s.visible {
            continue;
        }
        for p in &s.points {
            if p.value.is_finite() {
                min_t = min_t.min(p.timestamp);
                max_t = max_t.max(p.timestamp);
                found = true;
            }
        }
    }
    found.then_some((min_t, max_t))
}

fn upper_value_range(series: &[EquitySeries], style: &EquityCurveStyle) -> Option<(f64, f64, f64)> {
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    let mut first_primary = None;

    for s in series {
        if !s.visible {
            continue;
        }
        for p in &s.points {
            if p.value.is_finite() {
                min_v = min_v.min(p.value);
                max_v = max_v.max(p.value);
                if first_primary.is_none() && s.role == EquitySeriesRole::Primary {
                    first_primary = Some(p.value);
                }
            }
        }
    }
    if !min_v.is_finite() || !max_v.is_finite() || min_v > max_v {
        return None;
    }

    let baseline = if style.input_is_return || style.as_percentage {
        0.0
    } else {
        first_primary.unwrap_or(min_v)
    };
    let fit_baseline = if (style.show_zero_line || style.fill_mode == EquityFillMode::ZeroBaseline)
        && (style.input_is_return || style.as_percentage)
    {
        Some(0.0)
    } else {
        None
    };

    let (low, high) = fitted_value_range(min_v, max_v, fit_baseline, 0.08, ValueConstraint::Any)?;
    Some((low, high, baseline))
}

fn format_equity_value(value: f64, style: &EquityCurveStyle, decimals: usize) -> String {
    if !value.is_finite() {
        return "—".to_owned();
    }
    if let Some(ref fmt) = style.value_formatter {
        return fmt(value);
    }
    if style.as_percentage {
        format_signed_pct(value, !style.input_is_return, decimals)
    } else {
        format_compact_number(value)
    }
}

fn format_drawdown_label(dd: f64, decimals: usize) -> String {
    let clamped = if dd.is_finite() { dd.min(0.0) } else { dd };
    format_signed_pct(clamped, false, decimals)
}

fn zero_crossing_fraction(v0: f64, v1: f64, baseline_val: f64) -> f64 {
    let d0 = v0 - baseline_val;
    let d1 = v1 - baseline_val;
    let scale = d0.abs().max(d1.abs());
    if scale.is_finite() && scale > 0.0 {
        let nd0 = d0 / scale;
        let nd1 = d1 / scale;
        let denom = nd1 - nd0;
        if denom.is_finite() && denom != 0.0 {
            return ((-nd0) / denom).clamp(0.0, 1.0);
        }
    }
    0.5
}

pub(super) fn format_time_label(ts: i64, span_ms: i128, style: &EquityCurveStyle) -> String {
    if let Some(ref fmt) = style.time_formatter {
        return fmt(ts);
    }
    let (year, month, day, hour, minute, _, _) =
        civil_time_parts(ts, style.time_zone_offset_seconds);
    if span_ms > 180 * MS_PER_DAY {
        format!("{year:04}-{month:02}")
    } else if span_ms > 2 * MS_PER_DAY {
        format!("{month:02}-{day:02}")
    } else {
        format!("{hour:02}:{minute:02}")
    }
}

fn format_tooltip_timestamp(ts: i64, span_ms: i128, style: &EquityCurveStyle) -> String {
    if let Some(ref fmt) = style.time_formatter {
        return fmt(ts);
    }
    let (year, month, day, hour, minute, _, _) =
        civil_time_parts(ts, style.time_zone_offset_seconds);
    if span_ms > 2 * MS_PER_DAY {
        format!("{year:04}-{month:02}-{day:02}")
    } else {
        format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
    }
}

fn estimate_y_axis_width(
    upper_range: Option<(f64, f64, f64)>,
    dd_floor: Option<f64>,
    style: &EquityCurveStyle,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
) -> f64 {
    let mut widest = Y_AXIS_MIN_WIDTH;
    let axis_hsla = color_to_hsla(style.axis_text_color);
    let mut measure = |label: &str| {
        let shaped = shape_text(
            window,
            label,
            style.label_font_size,
            axis_hsla,
            FontWeight::NORMAL,
            &style.font_family,
            text_cache,
        );
        widest = widest.max(f32::from(shaped.width) as f64 + 14.0);
    };
    if let Some((low, high, _)) = upper_range {
        measure(&format_equity_value(low, style, 1));
        measure(&format_equity_value(high, style, 1));
    }
    if let Some(floor) = dd_floor {
        measure(&format_drawdown_label(floor, 1));
    }
    widest.clamp(Y_AXIS_MIN_WIDTH, Y_AXIS_MAX_WIDTH)
}

/// Samples finite points of `points` into `(timestamp, value)` vertices,
/// invoking `for_each_lttb_point` per contiguous finite run when dense.
fn sample_finite_runs(points: &[EquityPoint], target: usize) -> Vec<Vec<(i64, f64)>> {
    let mut runs: Vec<Vec<(i64, f64)>> = Vec::new();
    let mut i = 0usize;
    let mut ts_buf: Vec<i64> = Vec::new();
    let mut val_buf: Vec<f64> = Vec::new();

    while i < points.len() {
        while i < points.len() && !points[i].value.is_finite() {
            i += 1;
        }
        if i >= points.len() {
            break;
        }
        ts_buf.clear();
        val_buf.clear();
        while i < points.len() && points[i].value.is_finite() {
            ts_buf.push(points[i].timestamp);
            val_buf.push(points[i].value);
            i += 1;
        }
        let mut sampled = Vec::with_capacity(val_buf.len().min(target.max(2)));
        for_each_lttb_point(&val_buf, 0..val_buf.len(), target, |idx, value| {
            sampled.push((ts_buf[idx], value));
        });
        if !sampled.is_empty() {
            runs.push(sampled);
        }
    }
    runs
}

/// Returns the nearest point index in `points` matching `target_ts`.
/// Uses binary search when timestamps are non-decreasing, else linear scan.
pub(super) fn nearest_point_index(
    points: &[EquityPoint],
    target_ts: i64,
    sorted: bool,
) -> Option<usize> {
    if points.is_empty() {
        return None;
    }
    if sorted {
        let pos = points.partition_point(|p| p.timestamp < target_ts);
        let candidate = if pos == 0 {
            0
        } else if pos >= points.len() {
            points.len() - 1
        } else {
            let d_prev = (i128::from(target_ts) - i128::from(points[pos - 1].timestamp)).abs();
            let d_next = (i128::from(points[pos].timestamp) - i128::from(target_ts)).abs();
            if d_prev <= d_next { pos - 1 } else { pos }
        };
        return Some(candidate);
    }
    points
        .iter()
        .enumerate()
        .min_by_key(|(_, p)| (i128::from(p.timestamp) - i128::from(target_ts)).abs())
        .map(|(idx, _)| idx)
}

fn find_point_by_ts(points: &[EquityPoint], target_ts: i64, sorted: bool) -> Option<EquityPoint> {
    if points.is_empty() {
        return None;
    }
    let idx = nearest_point_index(points, target_ts, sorted)?;
    let p = points[idx];
    // Require exact timestamp or very tight match so missing benchmark dates do not misreport.
    (p.timestamp == target_ts && p.value.is_finite()).then_some(p)
}

/// Paints a split baseline-crossed area fill (green/up above `baseline_val`,
/// red/down below `baseline_val`) with exact linear zero-crossing interpolation.
#[allow(clippy::too_many_arguments)]
fn paint_zero_baseline_fill(
    window: &mut Window,
    runs: &[Vec<(i64, f64)>],
    baseline_val: f64,
    baseline_y: f64,
    map_x: impl Fn(i64) -> f64,
    map_y: impl Fn(f64) -> f64,
    up_color: Color,
    down_color: Color,
    top_alpha: u8,
) {
    if top_alpha == 0 {
        return;
    }
    let mut pos_builder = PathBuilder::fill();
    let mut neg_builder = PathBuilder::fill();
    let mut has_pos = false;
    let mut has_neg = false;

    for run in runs {
        if run.len() < 2 {
            continue;
        }
        // Build maximal same-sign sub-polygons split cleanly at baseline crossings.
        let mut active_sign: i8 = 0; // 1 = above, -1 = below, 0 = none open
        let mut last_x = 0.0_f64;

        let close_active = |sign: i8,
                            end_x: f64,
                            pos: &mut PathBuilder,
                            neg: &mut PathBuilder,
                            has_p: &mut bool,
                            has_n: &mut bool| {
            if sign > 0 {
                pos.line_to(point(px(end_x as f32), px(baseline_y as f32)));
                pos.close();
                *has_p = true;
            } else if sign < 0 {
                neg.line_to(point(px(end_x as f32), px(baseline_y as f32)));
                neg.close();
                *has_n = true;
            }
        };

        let open_active =
            |sign: i8, start_x: f64, start_y: f64, pos: &mut PathBuilder, neg: &mut PathBuilder| {
                if sign > 0 {
                    pos.move_to(point(px(start_x as f32), px(baseline_y as f32)));
                    pos.line_to(point(px(start_x as f32), px(start_y as f32)));
                } else if sign < 0 {
                    neg.move_to(point(px(start_x as f32), px(baseline_y as f32)));
                    neg.line_to(point(px(start_x as f32), px(start_y as f32)));
                }
            };

        for window_pair in run.windows(2) {
            let (t0, v0) = window_pair[0];
            let (t1, v1) = window_pair[1];
            let x0 = map_x(t0);
            let y0 = map_y(v0);
            let x1 = map_x(t1);
            let y1 = map_y(v1);
            if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
                close_active(
                    active_sign,
                    last_x,
                    &mut pos_builder,
                    &mut neg_builder,
                    &mut has_pos,
                    &mut has_neg,
                );
                active_sign = 0;
                continue;
            }
            let d0 = v0 - baseline_val;
            let d1 = v1 - baseline_val;
            let seg_sign = if d0 > 0.0 || (d0 == 0.0 && d1 > 0.0) {
                1
            } else if d0 < 0.0 || (d0 == 0.0 && d1 < 0.0) {
                -1
            } else {
                0
            };

            if seg_sign == 0 {
                close_active(
                    active_sign,
                    x0,
                    &mut pos_builder,
                    &mut neg_builder,
                    &mut has_pos,
                    &mut has_neg,
                );
                active_sign = 0;
                last_x = x1;
                continue;
            }

            if active_sign != seg_sign {
                close_active(
                    active_sign,
                    x0,
                    &mut pos_builder,
                    &mut neg_builder,
                    &mut has_pos,
                    &mut has_neg,
                );
                open_active(seg_sign, x0, y0, &mut pos_builder, &mut neg_builder);
                active_sign = seg_sign;
            }

            if (d0 > 0.0 && d1 < 0.0) || (d0 < 0.0 && d1 > 0.0) {
                let frac = zero_crossing_fraction(v0, v1, baseline_val);
                let xc = x0 + (x1 - x0) * frac;
                close_active(
                    active_sign,
                    xc,
                    &mut pos_builder,
                    &mut neg_builder,
                    &mut has_pos,
                    &mut has_neg,
                );
                let next_sign = if d1 > 0.0 { 1 } else { -1 };
                open_active(
                    next_sign,
                    xc,
                    baseline_y,
                    &mut pos_builder,
                    &mut neg_builder,
                );
                if next_sign > 0 {
                    pos_builder.line_to(point(px(x1 as f32), px(y1 as f32)));
                } else {
                    neg_builder.line_to(point(px(x1 as f32), px(y1 as f32)));
                }
                active_sign = next_sign;
            } else if active_sign > 0 {
                pos_builder.line_to(point(px(x1 as f32), px(y1 as f32)));
            } else {
                neg_builder.line_to(point(px(x1 as f32), px(y1 as f32)));
            }
            last_x = x1;
        }

        close_active(
            active_sign,
            last_x,
            &mut pos_builder,
            &mut neg_builder,
            &mut has_pos,
            &mut has_neg,
        );
    }

    if has_pos && let Ok(path) = pos_builder.build() {
        let gradient = linear_gradient(
            180.0,
            linear_color_stop(color_to_hsla(up_color.with_alpha(top_alpha)), 0.0),
            linear_color_stop(color_to_hsla(up_color.with_alpha(0)), 1.0),
        );
        window.paint_path(path, gradient);
    }
    if has_neg && let Ok(path) = neg_builder.build() {
        let gradient = linear_gradient(
            180.0,
            linear_color_stop(color_to_hsla(down_color.with_alpha(0)), 0.0),
            linear_color_stop(color_to_hsla(down_color.with_alpha(top_alpha)), 1.0),
        );
        window.paint_path(path, gradient);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_area_fill(
    window: &mut Window,
    runs: &[Vec<(i64, f64)>],
    anchor_y: f64,
    map_x: impl Fn(i64) -> f64,
    map_y: impl Fn(f64) -> f64,
    top_color: Color,
    bottom_color: Color,
) {
    let mut builder = PathBuilder::fill();
    let mut has_polygon = false;
    for run in runs {
        if run.len() < 2 {
            continue;
        }
        let mut started = false;
        let mut last_x = 0.0_f64;
        for &(ts, val) in run {
            let x = map_x(ts);
            let y = map_y(val);
            if !x.is_finite() || !y.is_finite() {
                if started {
                    builder.line_to(point(px(last_x as f32), px(anchor_y as f32)));
                    builder.close();
                    has_polygon = true;
                    started = false;
                }
                continue;
            }
            if !started {
                builder.move_to(point(px(x as f32), px(anchor_y as f32)));
                builder.line_to(point(px(x as f32), px(y as f32)));
                started = true;
            } else {
                builder.line_to(point(px(x as f32), px(y as f32)));
            }
            last_x = x;
        }
        if started {
            builder.line_to(point(px(last_x as f32), px(anchor_y as f32)));
            builder.close();
            has_polygon = true;
        }
    }
    if has_polygon && let Ok(path) = builder.build() {
        let gradient = linear_gradient(
            180.0,
            linear_color_stop(color_to_hsla(top_color), 0.0),
            linear_color_stop(color_to_hsla(bottom_color), 1.0),
        );
        window.paint_path(path, gradient);
    }
}

fn paint_runs_stroke(
    window: &mut Window,
    runs: &[Vec<(i64, f64)>],
    line: &LineStyle,
    map_x: impl Fn(i64) -> f64,
    map_y: impl Fn(f64) -> f64,
) {
    let color = color_to_hsla(line.color);
    let width = line.width.max(0.5);
    let mut has_stroke = false;
    let mut builder = PathBuilder::stroke(px(width));
    if matches!(line.pattern, LinePattern::Dashed { .. }) {
        let mut span = 0.0_f64;
        for run in runs {
            for pair in run.windows(2) {
                let dx = map_x(pair[1].0) - map_x(pair[0].0);
                let dy = map_y(pair[1].1) - map_y(pair[0].1);
                if dx.is_finite() && dy.is_finite() {
                    span += dx.hypot(dy);
                }
            }
        }
        if let Some((dash, gap)) = resolve_dash_array(line.pattern, span) {
            builder = builder.dash_array(&[px(dash), px(gap)]);
        }
    }

    for run in runs {
        if run.is_empty() {
            continue;
        }
        if run.len() == 1 {
            let (ts, val) = run[0];
            let x = map_x(ts);
            let y = map_y(val);
            if x.is_finite() && y.is_finite() {
                let d = (width * 2.0).max(3.5);
                let r = d * 0.5;
                window.paint_quad(
                    fill(
                        Bounds::new(
                            point(px(x as f32 - r), px(y as f32 - r)),
                            size(px(d), px(d)),
                        ),
                        color,
                    )
                    .corner_radii(Corners::all(px(r))),
                );
            }
            continue;
        }
        let mut started = false;
        for &(ts, val) in run {
            let x = map_x(ts);
            let y = map_y(val);
            if !x.is_finite() || !y.is_finite() {
                started = false;
                continue;
            }
            if !started {
                builder.move_to(point(px(x as f32), px(y as f32)));
                started = true;
            } else {
                builder.line_to(point(px(x as f32), px(y as f32)));
            }
            has_stroke = true;
        }
    }
    if has_stroke && let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn compute_legend_hits(
    window: &mut Window,
    legend_rect: Bounds<Pixels>,
    series: &[EquitySeries],
    style: &EquityCurveStyle,
    text_cache: Option<&ChartRenderCache>,
) -> Vec<LegendChipHit> {
    let mut hits = Vec::with_capacity(series.len());
    let mut x = f32::from(legend_rect.origin.x);
    let y = f32::from(legend_rect.origin.y);
    let max_x = x + f32::from(legend_rect.size.width);
    let h = f32::from(legend_rect.size.height);
    let fs = (style.label_font_size).max(9.5);

    for s in series {
        let latest_val = s
            .points
            .iter()
            .rev()
            .find(|p| p.value.is_finite())
            .map(|p| p.value);
        let label_text = match latest_val {
            Some(v) => format!("{}  {}", s.name, format_equity_value(v, style, 2)),
            None => s.name.clone(),
        };
        let text_color = if s.visible {
            style.legend_text_color
        } else {
            style.legend_text_color.with_alpha(96)
        };
        let shaped = shape_text(
            window,
            &label_text,
            fs,
            color_to_hsla(text_color),
            FontWeight::MEDIUM,
            &style.font_family,
            text_cache,
        );
        let chip_w = 18.0 + f32::from(shaped.width) + 12.0;
        if x + chip_w > max_x && !hits.is_empty() {
            break;
        }
        let clamped_chip_w = chip_w.min((max_x - x).max(0.0));
        if clamped_chip_w <= 0.0 {
            break;
        }
        let chip_bounds = Bounds::new(
            point(px(x), px(y + 1.0)),
            size(px(clamped_chip_w), px(h - 2.0)),
        );
        hits.push(LegendChipHit {
            series_id: s.id.clone(),
            bounds: chip_bounds,
        });
        x += chip_w + 6.0;
    }
    hits
}

#[allow(clippy::too_many_arguments)]
fn paint_legend_strip(
    window: &mut Window,
    cx: &mut App,
    legend_rect: Bounds<Pixels>,
    series: &[EquitySeries],
    style: &EquityCurveStyle,
    text_cache: Option<&ChartRenderCache>,
) {
    let mut painted = 0usize;
    window.with_content_mask(
        Some(ContentMask {
            bounds: legend_rect,
        }),
        |window| {
            let mut x = f32::from(legend_rect.origin.x);
            let y = f32::from(legend_rect.origin.y);
            let max_x = x + f32::from(legend_rect.size.width);
            let h = f32::from(legend_rect.size.height);
            let fs = (style.label_font_size).max(9.5);

            for s in series {
                let latest_val = s
                    .points
                    .iter()
                    .rev()
                    .find(|p| p.value.is_finite())
                    .map(|p| p.value);
                let label_text = match latest_val {
                    Some(v) => format!("{}  {}", s.name, format_equity_value(v, style, 2)),
                    None => s.name.clone(),
                };
                let text_color = if s.visible {
                    style.legend_text_color
                } else {
                    style.legend_text_color.with_alpha(96)
                };
                let swatch_color = if s.visible {
                    s.line.color
                } else {
                    s.line.color.with_alpha(72)
                };
                let shaped = shape_text(
                    window,
                    &label_text,
                    fs,
                    color_to_hsla(text_color),
                    FontWeight::MEDIUM,
                    &style.font_family,
                    text_cache,
                );
                let chip_w = 18.0 + f32::from(shaped.width) + 12.0;
                if x + chip_w > max_x && painted > 0 {
                    break;
                }
                let clamped_chip_w = chip_w.min((max_x - x).max(0.0));
                if clamped_chip_w <= 0.0 {
                    break;
                }
                let chip_bounds = Bounds::new(
                    point(px(x), px(y + 1.0)),
                    size(px(clamped_chip_w), px(h - 2.0)),
                );
                let chip_bg = if s.visible {
                    style.background.with_alpha(0)
                } else {
                    style.grid_color.with_alpha(64)
                };
                window.paint_quad(
                    fill(chip_bounds, color_to_hsla(chip_bg))
                        .corner_radii(Corners::all(px(4.0)))
                        .border_color(color_to_hsla(style.grid_color.with_alpha(if s.visible {
                            120
                        } else {
                            60
                        })))
                        .border_widths(Edges::all(px(1.0))),
                );
                let mid_y = (y + h * 0.5) as f64;
                let mut swatch_line = s.line;
                swatch_line.color = swatch_color;
                swatch_line.width = 2.0;
                paint_horizontal_line(
                    window,
                    f64::from(x + 6.0),
                    f64::from(x + 18.0),
                    mid_y,
                    &swatch_line,
                );
                let ty = y + (h - fs * 1.25) * 0.5;
                let _ = shaped.paint(
                    point(px(x + 22.0), px(ty)),
                    px(fs * 1.25),
                    gpui_kit::TextAlign::Left,
                    None,
                    window,
                    cx,
                );
                painted += 1;
                x += chip_w + 6.0;
            }
        },
    );
}

fn choose_time_ticks(
    layout: &EquityLayout,
    ref_series: Option<(&EquitySeries, bool)>,
    style: &EquityCurveStyle,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
) -> Vec<(i64, String)> {
    let span_ms = i128::from(layout.t_max) - i128::from(layout.t_min);
    let plot_w = layout.plot_w();
    if plot_w <= 20.0 {
        return Vec::new();
    }
    if span_ms <= 0 {
        let lbl = format_time_label(layout.t_min, 0, style);
        return vec![(layout.t_min, lbl)];
    }

    let sample_lbl = format_time_label(layout.t_min, span_ms, style);
    let shaped = shape_text(
        window,
        &sample_lbl,
        style.label_font_size,
        color_to_hsla(style.axis_text_color),
        FontWeight::NORMAL,
        &style.font_family,
        text_cache,
    );
    let est_w = (f32::from(shaped.width) as f64).max(36.0) + 22.0;
    let max_ticks = (plot_w / est_w).floor().clamp(2.0, 10.0) as usize;

    let mut ticks = Vec::with_capacity(max_ticks);
    let mut last_x = f64::NEG_INFINITY;

    for i in 0..max_ticks {
        let frac = if max_ticks == 1 {
            0.5
        } else {
            i as f64 / (max_ticks - 1) as f64
        };
        let approx_ts = (i128::from(layout.t_min) + (span_ms as f64 * frac).round() as i128)
            .clamp(i64::MIN as i128, i64::MAX as i128) as i64;
        let ts = if let Some((s, sorted)) = ref_series {
            nearest_point_index(&s.points, approx_ts, sorted)
                .map_or(approx_ts, |idx| s.points[idx].timestamp)
        } else {
            approx_ts
        };
        let x = layout.map_x(ts);
        if x - last_x >= est_w * 0.72 {
            ticks.push((ts, format_time_label(ts, span_ms, style)));
            last_x = x;
        }
    }
    ticks
}

#[allow(clippy::too_many_arguments)]
fn paint_selection_summary(
    window: &mut Window,
    cx: &mut App,
    metrics: &PeriodMetrics,
    center_x: f32,
    upper_plot: Bounds<Pixels>,
    style: &EquityCurveStyle,
    text_cache: Option<&ChartRenderCache>,
) {
    let ret_text = format!(
        "Return: {}",
        format_signed_pct(metrics.period_return, false, 2)
    );
    let ret_color = style.palette.for_change(metrics.period_return);
    let dd_text = format!("Max DD: {}", format_drawdown_label(metrics.max_drawdown, 2));

    let mut owned_lines: Vec<(String, Color, FontWeight)> = vec![
        (
            format!("Range ({} pts)", metrics.point_count),
            style.axis_text_color,
            FontWeight::MEDIUM,
        ),
        (ret_text, ret_color, FontWeight::SEMIBOLD),
    ];
    if let Some(bench_ret) = metrics.benchmark_return {
        owned_lines.push((
            format!("Bench: {}", format_signed_pct(bench_ret, false, 2)),
            style.legend_text_color,
            FontWeight::NORMAL,
        ));
    }
    if let Some(excess) = metrics.excess_return {
        owned_lines.push((
            format!("Excess: {}", format_signed_pct(excess, false, 2)),
            style.palette.for_change(excess),
            FontWeight::MEDIUM,
        ));
    }
    owned_lines.push((dd_text, style.palette.down, FontWeight::MEDIUM));

    let c_x0 = f32::from(upper_plot.origin.x);
    let c_y0 = f32::from(upper_plot.origin.y);
    let c_w = f32::from(upper_plot.size.width);
    let c_h = f32::from(upper_plot.size.height);
    if !center_x.is_finite() || !c_x0.is_finite() || !c_y0.is_finite() || c_w <= 4.0 || c_h <= 4.0 {
        return;
    }

    let font_size = (style.label_font_size - 0.5).max(9.5);
    let pad_x = 10.0_f32;
    let pad_y = 7.0_f32;
    let line_h = (font_size * 1.38).ceil();
    let mut max_text_w = 0.0_f32;
    let mut shaped_lines = Vec::with_capacity(owned_lines.len());
    for (text, color, weight) in &owned_lines {
        let shaped = shape_text(
            window,
            text,
            font_size,
            color_to_hsla(*color),
            *weight,
            &style.font_family,
            text_cache,
        );
        max_text_w = max_text_w.max(f32::from(shaped.width));
        shaped_lines.push(shaped);
    }

    let card_w = (max_text_w + pad_x * 2.0).min((c_w - 8.0).max(20.0));
    let card_h = (line_h * shaped_lines.len() as f32 + pad_y * 2.0).min((c_h - 8.0).max(20.0));
    let tx =
        (center_x - card_w * 0.5).clamp(c_x0 + 4.0, (c_x0 + c_w - card_w - 4.0).max(c_x0 + 4.0));
    let ty = (c_y0 + 6.0).clamp(c_y0 + 4.0, (c_y0 + c_h - card_h - 4.0).max(c_y0 + 4.0));

    let card_bounds = Bounds::new(point(px(tx), px(ty)), size(px(card_w), px(card_h)));
    window.paint_quad(
        fill(card_bounds, color_to_hsla(style.tooltip_bg))
            .corner_radii(Corners::all(px(5.0)))
            .border_color(color_to_hsla(style.tooltip_border))
            .border_widths(Edges::all(px(1.0))),
    );
    window.with_content_mask(
        Some(ContentMask {
            bounds: card_bounds,
        }),
        |window| {
            for (i, shaped) in shaped_lines.into_iter().enumerate() {
                let ly = ty + pad_y + i as f32 * line_h;
                let _ = shaped.paint(
                    point(px(tx + pad_x), px(ly)),
                    px(line_h),
                    gpui_kit::TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        },
    );
}

type TimeRuns = Vec<Vec<(i64, f64)>>;

pub(super) struct EquityCacheRef<'a> {
    pub(super) cache: &'a std::cell::RefCell<Option<EquityRenderCache>>,
    pub(super) data_revision: u64,
    pub(super) style_revision: u64,
    pub(super) visibility_mask: &'a Rc<[bool]>,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct EquityRenderCacheKey {
    pub(super) data_revision: u64,
    pub(super) style_revision: u64,
    pub(super) visibility_mask: Rc<[bool]>,
    pub(super) bounds_key: [u32; 4],
}

pub(super) struct EquityPreparedFrame {
    pub(super) layout: Option<EquityLayout>,
    pub(super) legend_hits: Vec<LegendChipHit>,
    pub(super) primary_idx: Option<usize>,
    pub(super) benchmark_idx: Option<usize>,
    pub(super) ref_series_idx: Option<usize>,
    pub(super) primary_visible: bool,
    pub(super) upper_range: Option<(f64, f64, f64)>,
    pub(super) dd_floor: f64,
    pub(super) series_sorted: Vec<bool>,
    pub(super) dd_sorted: bool,
    pub(super) series_runs: Vec<Option<TimeRuns>>,
    pub(super) dd_runs: TimeRuns,
}

pub(super) struct EquityRenderCache {
    pub(super) key: EquityRenderCacheKey,
    pub(super) frame: EquityPreparedFrame,
}

#[allow(clippy::too_many_arguments)]
fn prepare_equity_frame(
    series: &[EquitySeries],
    style: &EquityCurveStyle,
    dd_points: &[EquityPoint],
    dd_summary: Option<&DrawdownSummary>,
    bounds: Bounds<Pixels>,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
) -> EquityPreparedFrame {
    let primary_idx = find_primary_index(series);
    let benchmark_idx = find_benchmark_index(series);
    let primary_visible = primary_idx.is_some_and(|i| series[i].visible);
    let dd_points_eff = if primary_visible { dd_points } else { &[][..] };
    let dd_summary_eff = if primary_visible { dd_summary } else { None };

    let dd_floor = dd_summary_eff.map_or(DD_MIN_FLOOR, |s| s.max_drawdown.min(DD_MIN_FLOOR)) * 1.08;
    let dd_floor = if dd_floor.is_finite() && dd_floor < 0.0 {
        dd_floor.max(-1.0)
    } else {
        DD_MIN_FLOOR
    };

    let series_sorted: Vec<bool> = series
        .iter()
        .map(|s| {
            s.points
                .windows(2)
                .all(|w| w[0].timestamp <= w[1].timestamp)
        })
        .collect();
    let dd_sorted = dd_points_eff
        .windows(2)
        .all(|w| w[0].timestamp <= w[1].timestamp);
    let ref_series_idx = find_visible_ref_index(series, primary_idx);

    let upper_range = upper_value_range(series, style);
    let t_range = time_bounds(series);
    let dd_axis_floor = (primary_visible && style.show_drawdown).then_some(dd_floor);
    let y_axis_w = estimate_y_axis_width(upper_range, dd_axis_floor, style, text_cache, window);
    let layout = EquityLayout::compute(bounds, series, style, t_range, y_axis_w, primary_visible);

    let (series_runs, dd_runs) = if let Some(ref l) = layout {
        let uw = f32::from(l.upper_plot.size.width) as f64;
        let target_pts = (uw * 0.5).max(32.0) as usize;
        let s_runs = series
            .iter()
            .map(|s| s.visible.then(|| sample_finite_runs(&s.points, target_pts)))
            .collect();
        let d_runs = if primary_visible && l.lower_plot.is_some() && !dd_points_eff.is_empty() {
            sample_finite_runs(dd_points_eff, target_pts)
        } else {
            Vec::new()
        };
        (s_runs, d_runs)
    } else {
        (Vec::new(), Vec::new())
    };

    let legend_hits = layout
        .and_then(|l| l.legend_rect)
        .map(|rect| compute_legend_hits(window, rect, series, style, text_cache))
        .unwrap_or_default();

    EquityPreparedFrame {
        layout,
        legend_hits,
        primary_idx,
        benchmark_idx,
        ref_series_idx,
        primary_visible,
        upper_range,
        dd_floor,
        series_sorted,
        dd_sorted,
        series_runs,
        dd_runs,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn ensure_equity_frame(
    series: &[EquitySeries],
    style: &EquityCurveStyle,
    cached_dd: Option<&[EquityPoint]>,
    cached_summary: Option<&DrawdownSummary>,
    cache_ref: EquityCacheRef<'_>,
    text_cache: Option<&ChartRenderCache>,
    #[cfg(test)] rebuild_counter: Option<&std::cell::Cell<usize>>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) -> (Option<EquityLayout>, Vec<LegendChipHit>) {
    if style.validate().is_err() {
        *cache_ref.cache.borrow_mut() = None;
        return (None, Vec::new());
    }
    let bx0 = f32::from(bounds.origin.x) as f64;
    let by0 = f32::from(bounds.origin.y) as f64;
    let bw = f32::from(bounds.size.width) as f64;
    let bh = f32::from(bounds.size.height) as f64;
    if !bx0.is_finite()
        || !by0.is_finite()
        || !bw.is_finite()
        || !bh.is_finite()
        || bw <= 0.0
        || bh <= 0.0
    {
        *cache_ref.cache.borrow_mut() = None;
        return (None, Vec::new());
    }

    let key = EquityRenderCacheKey {
        data_revision: cache_ref.data_revision,
        style_revision: cache_ref.style_revision,
        visibility_mask: Rc::clone(cache_ref.visibility_mask),
        bounds_key: bounds_cache_key(bounds),
    };
    let is_hit = {
        let borrow = cache_ref.cache.borrow();
        borrow.as_ref().is_some_and(|entry| entry.key == key)
    };
    if !is_hit {
        #[cfg(test)]
        if let Some(counter) = rebuild_counter {
            counter.set(counter.get() + 1);
        }
        let primary_idx = find_primary_index(series);
        let primary_visible = primary_idx.is_some_and(|i| series[i].visible);
        let owned_dd;
        let (dd_points, dd_summary) = if !primary_visible {
            (&[][..], None)
        } else if let Some(dd) = cached_dd {
            (dd, cached_summary)
        } else if let Some(p_idx) = primary_idx {
            owned_dd = underwater_drawdown(&series[p_idx].points, style.input_is_return);
            (owned_dd.0.as_slice(), owned_dd.1.as_ref())
        } else {
            (&[][..], None)
        };
        let frame = prepare_equity_frame(
            series, style, dd_points, dd_summary, bounds, text_cache, window,
        );
        *cache_ref.cache.borrow_mut() = Some(EquityRenderCache { key, frame });
    }
    let borrow = cache_ref.cache.borrow();
    let entry = borrow.as_ref().expect("cache populated above");
    (entry.frame.layout, entry.frame.legend_hits.clone())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_equity_from_cache(
    series: &[EquitySeries],
    style: &EquityCurveStyle,
    hover: Option<&EquityHoverState>,
    selection: Option<EquitySelection>,
    cached_dd: Option<&[EquityPoint]>,
    cached_summary: Option<&DrawdownSummary>,
    cached_metrics: Option<&PeriodMetrics>,
    cache: &std::cell::RefCell<Option<EquityRenderCache>>,
    text_cache: Option<&ChartRenderCache>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let borrow = cache.borrow();
    let Some(entry) = borrow.as_ref() else {
        return;
    };
    let dd_points = if entry.frame.primary_visible {
        cached_dd.unwrap_or(&[][..])
    } else {
        &[][..]
    };
    let dd_summary = if entry.frame.primary_visible {
        cached_summary
    } else {
        None
    };
    paint_equity_prepared(
        series,
        style,
        hover,
        selection,
        dd_points,
        dd_summary,
        cached_metrics,
        &entry.frame,
        bounds,
        text_cache,
        window,
        cx,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_equity_curve_cached(
    series: &[EquitySeries],
    style: &EquityCurveStyle,
    hover: Option<&EquityHoverState>,
    selection: Option<EquitySelection>,
    cached_dd: Option<&[EquityPoint]>,
    cached_summary: Option<&DrawdownSummary>,
    cached_metrics: Option<&PeriodMetrics>,
    render_cache: Option<EquityCacheRef<'_>>,
    text_cache: Option<&ChartRenderCache>,
    #[cfg(test)] rebuild_counter: Option<&std::cell::Cell<usize>>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(cache_ref) = render_cache {
        let cache = cache_ref.cache;
        let _ = ensure_equity_frame(
            series,
            style,
            cached_dd,
            cached_summary,
            cache_ref,
            text_cache,
            #[cfg(test)]
            rebuild_counter,
            bounds,
            window,
        );
        paint_equity_from_cache(
            series,
            style,
            hover,
            selection,
            cached_dd,
            cached_summary,
            cached_metrics,
            cache,
            text_cache,
            bounds,
            window,
            cx,
        );
        return;
    }

    if style.validate().is_err() {
        return;
    }
    let bx0 = f32::from(bounds.origin.x) as f64;
    let by0 = f32::from(bounds.origin.y) as f64;
    let bw = f32::from(bounds.size.width) as f64;
    let bh = f32::from(bounds.size.height) as f64;
    if !bx0.is_finite()
        || !by0.is_finite()
        || !bw.is_finite()
        || !bh.is_finite()
        || bw <= 0.0
        || bh <= 0.0
    {
        return;
    }

    let primary_idx = find_primary_index(series);
    let primary_visible = primary_idx.is_some_and(|i| series[i].visible);
    let owned_dd;
    let (dd_points, dd_summary) = if !primary_visible {
        (&[][..], None)
    } else if let Some(dd) = cached_dd {
        (dd, cached_summary)
    } else if let Some(p_idx) = primary_idx {
        owned_dd = underwater_drawdown(&series[p_idx].points, style.input_is_return);
        (owned_dd.0.as_slice(), owned_dd.1.as_ref())
    } else {
        (&[][..], None)
    };

    let frame = prepare_equity_frame(
        series, style, dd_points, dd_summary, bounds, text_cache, window,
    );
    paint_equity_prepared(
        series,
        style,
        hover,
        selection,
        dd_points,
        dd_summary,
        cached_metrics,
        &frame,
        bounds,
        text_cache,
        window,
        cx,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_equity_prepared(
    series: &[EquitySeries],
    style: &EquityCurveStyle,
    hover: Option<&EquityHoverState>,
    selection: Option<EquitySelection>,
    dd_points: &[EquityPoint],
    dd_summary: Option<&DrawdownSummary>,
    cached_metrics: Option<&PeriodMetrics>,
    prepared: &EquityPreparedFrame,
    bounds: Bounds<Pixels>,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(layout) = prepared.layout else {
        return;
    };

    let primary_idx = prepared.primary_idx;
    let benchmark_idx = prepared.benchmark_idx;
    let primary_visible = prepared.primary_visible;
    let active_primary = primary_idx.filter(|_| primary_visible).map(|i| &series[i]);
    let benchmark_series = benchmark_idx.map(|i| &series[i]);
    let dd_points = if primary_visible { dd_points } else { &[][..] };
    let dd_summary = if primary_visible { dd_summary } else { None };
    let dd_floor = prepared.dd_floor;
    let upper_range = prepared.upper_range;
    let series_sorted = &prepared.series_sorted;
    let dd_sorted = prepared.dd_sorted;
    let ref_series = prepared
        .ref_series_idx
        .map(|i| (&series[i], series_sorted[i]));

    let is_dark = relative_luminance(style.background) < 0.42;
    let selection_base = if is_dark {
        Color::from_rgb_hex(0x58a6ff)
    } else {
        Color::from_rgb_hex(0x0969da)
    };
    let selection_fill = color_to_hsla(selection_base.with_alpha(if is_dark { 38 } else { 30 }));
    let selection_border = make_line(
        selection_base.with_alpha(if is_dark { 170 } else { 150 }),
        1.0,
        LinePattern::Solid,
    );

    let span_ms = i128::from(layout.t_max) - i128::from(layout.t_min);

    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        // Background surface.
        window.paint_quad(fill(bounds, color_to_hsla(style.background)));

        // Optional top legend strip with clickable series chips.
        if let Some(legend_rect) = layout.legend_rect {
            paint_legend_strip(window, cx, legend_rect, series, style, text_cache);
        }

        let time_ticks = choose_time_ticks(&layout, ref_series, style, text_cache, window);
        let grid_line = make_line(style.grid_color, 1.0, LinePattern::Solid);
        let zero_line = make_line(
            style.zero_line_color,
            1.0,
            LinePattern::Dashed {
                dash: 4.0,
                gap: 3.0,
            },
        );

        let upper = layout.upper_plot;
        let ux0 = f32::from(upper.origin.x) as f64;
        let uy0 = f32::from(upper.origin.y) as f64;
        let uw = f32::from(upper.size.width) as f64;
        let uh = f32::from(upper.size.height) as f64;
        let pad_v = PLOT_VERTICAL_PAD_PX.min(uh * 0.15);
        let usable_uh = (uh - pad_v * 2.0).max(1.0);

        // Precompute max drawdown highlight pixel span (shared across both panes).
        let max_dd_band = if style.highlight_max_drawdown
            && let (Some(primary), Some(dd)) = (active_primary, dd_summary)
            && dd.max_drawdown < -1e-6
            && let (Some(pk), Some(tr)) = (
                primary.points.get(dd.peak_index),
                primary.points.get(dd.trough_index),
            ) {
            let x_a = layout.map_x(pk.timestamp);
            let x_b = layout.map_x(tr.timestamp);
            let left = x_a.min(x_b);
            let width = (x_b - x_a).abs().max(2.0);
            Some((
                left,
                width,
                pk.timestamp,
                pk.value,
                tr.timestamp,
                tr.value,
                dd.max_drawdown,
            ))
        } else {
            None
        };

        // Precompute range selection pixel span (shared across both panes).
        let selection_span = if let (Some(sel), Some(primary)) = (selection, active_primary)
            && sel.is_non_empty()
            && !primary.points.is_empty()
        {
            let lo = sel
                .start_index
                .min(sel.end_index)
                .min(primary.points.len() - 1);
            let hi = sel
                .start_index
                .max(sel.end_index)
                .min(primary.points.len() - 1);
            if hi > lo {
                let x_a = layout.map_x(primary.points[lo].timestamp);
                let x_b = layout.map_x(primary.points[hi].timestamp);
                Some((lo, hi, x_a.min(x_b), (x_b - x_a).abs().max(2.0)))
            } else {
                None
            }
        } else {
            None
        };

        // --- Upper Equity / Return Pane ---
        window.with_content_mask(Some(ContentMask { bounds: upper }), |window| {
            // Vertical grid lines.
            if style.show_grid {
                for &(ts, _) in &time_ticks {
                    let gx = layout.map_x(ts);
                    paint_vertical_line(window, gx, uy0, uy0 + uh, &grid_line);
                }
            }

            if let Some((y_min, y_max, baseline_val)) = upper_range {
                let y_span = y_max - y_min;
                if y_span.is_finite() && y_span > 0.0 {
                    let map_y = |v: f64| uy0 + pad_v + ((y_max - v) / y_span) * usable_uh;

                    // Horizontal grid lines.
                    if style.show_grid {
                        for tick in nice_axis_ticks(y_min, y_max, 5) {
                            let gy = map_y(tick);
                            paint_horizontal_line(window, ux0, ux0 + uw, gy, &grid_line);
                        }
                    }

                    // Max drawdown shaded band.
                    if let Some((left, width, _, _, _, _, _)) = max_dd_band {
                        window.paint_quad(fill(
                            Bounds::new(
                                point(px(left as f32), px(uy0 as f32)),
                                size(px(width as f32), px(uh as f32)),
                            ),
                            color_to_hsla(style.palette.down.with_alpha(style.max_dd_band_alpha)),
                        ));
                    }

                    // Selection highlight band.
                    if let Some((_, _, left, width)) = selection_span {
                        window.paint_quad(fill(
                            Bounds::new(
                                point(px(left as f32), px(uy0 as f32)),
                                size(px(width as f32), px(uh as f32)),
                            ),
                            selection_fill,
                        ));
                    }

                    // Dashed zero baseline.
                    if style.show_zero_line && baseline_val >= y_min && baseline_val <= y_max {
                        paint_horizontal_line(
                            window,
                            ux0,
                            ux0 + uw,
                            map_y(baseline_val),
                            &zero_line,
                        );
                    }

                    // Draw non-primary series behind/with primary, primary fill first then benchmark/excess then primary stroke on top.
                    let primary_runs = primary_idx
                        .filter(|_| primary_visible)
                        .and_then(|i| prepared.series_runs.get(i))
                        .and_then(Option::as_deref);

                    if let Some(runs) = primary_runs {
                        let base_y = map_y(baseline_val).clamp(uy0, uy0 + uh);
                        match style.fill_mode {
                            EquityFillMode::ZeroBaseline => {
                                paint_zero_baseline_fill(
                                    window,
                                    runs,
                                    baseline_val,
                                    base_y,
                                    |ts| layout.map_x(ts),
                                    map_y,
                                    style.palette.up,
                                    style.palette.down,
                                    style.fill_top_alpha,
                                );
                            }
                            EquityFillMode::Area => {
                                let base_col =
                                    active_primary.map_or(style.palette.up, |s| s.line.color);
                                paint_area_fill(
                                    window,
                                    runs,
                                    uy0 + uh,
                                    |ts| layout.map_x(ts),
                                    map_y,
                                    base_col.with_alpha(style.fill_top_alpha),
                                    base_col.with_alpha(0),
                                );
                            }
                            EquityFillMode::None => {}
                        }
                    }

                    for (idx, s) in series.iter().enumerate() {
                        if !s.visible || Some(idx) == primary_idx {
                            continue;
                        }
                        if let Some(Some(runs)) = prepared.series_runs.get(idx) {
                            paint_runs_stroke(window, runs, &s.line, |ts| layout.map_x(ts), map_y);
                        }
                    }

                    if let (Some(primary), Some(runs)) = (active_primary, primary_runs) {
                        paint_runs_stroke(
                            window,
                            runs,
                            &primary.line,
                            |ts| layout.map_x(ts),
                            map_y,
                        );
                    }

                    // Max drawdown markers + compact pill badge.
                    if let Some((left, width, pk_ts, pk_val, tr_ts, tr_val, max_dd)) = max_dd_band {
                        let pk_x = layout.map_x(pk_ts);
                        let pk_y = map_y(pk_val);
                        let tr_x = layout.map_x(tr_ts);
                        let tr_y = map_y(tr_val);
                        paint_dot(
                            window,
                            pk_x,
                            pk_y,
                            3.2,
                            style.palette.up,
                            style.background,
                            1.5,
                        );
                        paint_dot(
                            window,
                            tr_x,
                            tr_y,
                            3.5,
                            style.palette.down,
                            style.background,
                            1.5,
                        );
                        let badge = format!("Max DD {}", format_drawdown_label(max_dd, 1));
                        let badge_top = (tr_y as f32 + 8.0).min((uy0 + uh) as f32 - 22.0);
                        paint_pill_badge(
                            window,
                            cx,
                            &badge,
                            (left + width * 0.5) as f32,
                            badge_top,
                            upper,
                            style.tooltip_bg,
                            style.palette.down.with_alpha(150),
                            style.palette.down,
                            (style.label_font_size - 1.0).max(9.0),
                            &style.font_family,
                            text_cache,
                        );
                    }

                    // Crosshair hover dots on upper pane.
                    if let Some(h) = hover {
                        let hx = layout.map_x(h.timestamp);
                        let cross_line = make_line(
                            style.crosshair_color,
                            1.0,
                            LinePattern::Dashed {
                                dash: 3.0,
                                gap: 3.0,
                            },
                        );
                        paint_vertical_line(window, hx, uy0, uy0 + uh, &cross_line);
                        for (idx, s) in series.iter().enumerate() {
                            if !s.visible {
                                continue;
                            }
                            if let Some(p) =
                                find_point_by_ts(&s.points, h.timestamp, series_sorted[idx])
                            {
                                let py = map_y(p.value);
                                paint_dot(window, hx, py, 3.6, s.line.color, style.background, 1.5);
                            }
                        }
                    }

                    // Selection border lines inside upper pane.
                    if let Some((_, _, left, width)) = selection_span {
                        paint_vertical_line(window, left, uy0, uy0 + uh, &selection_border);
                        paint_vertical_line(window, left + width, uy0, uy0 + uh, &selection_border);
                    }
                }
            }

            // Crisp bottom & right divider border around upper plot.
            paint_horizontal_line(window, ux0, ux0 + uw, uy0 + uh - 0.5, &grid_line);
            paint_vertical_line(window, ux0 + uw - 0.5, uy0, uy0 + uh, &grid_line);
        });

        // Upper right Y-axis labels.
        if layout.y_axis_width > 0.0
            && let Some((y_min, y_max, _)) = upper_range
            && (y_max - y_min).is_finite()
            && y_max > y_min
        {
            let axis_bounds = Bounds::new(
                point(px((ux0 + uw) as f32), px(uy0 as f32)),
                size(px(layout.y_axis_width as f32), px(uh as f32)),
            );
            let y_span = y_max - y_min;
            let map_y = |v: f64| uy0 + pad_v + ((y_max - v) / y_span) * usable_uh;
            let axis_color = color_to_hsla(style.axis_text_color);
            window.with_content_mask(
                Some(ContentMask {
                    bounds: axis_bounds,
                }),
                |window| {
                    let min_y = uy0 as f32 + 1.0;
                    let max_y = ((uy0 + uh) as f32 - style.label_font_size * 1.25).max(min_y);
                    for tick in nice_axis_ticks(y_min, y_max, 5) {
                        let gy = map_y(tick) as f32;
                        let ly = (gy - style.label_font_size * 0.6).clamp(min_y, max_y);
                        paint_text(
                            window,
                            cx,
                            &format_equity_value(tick, style, 1),
                            ((ux0 + uw + 6.0) as f32, ly),
                            gpui_kit::TextAlign::Left,
                            None,
                            style.label_font_size,
                            axis_color,
                            FontWeight::NORMAL,
                            &style.font_family,
                            text_cache,
                        );
                    }
                },
            );
        }

        // --- Lower Underwater Drawdown Pane ---
        if let Some(lower) = layout.lower_plot {
            let dx0 = f32::from(lower.origin.x) as f64;
            let dy0 = f32::from(lower.origin.y) as f64;
            let dw = f32::from(lower.size.width) as f64;
            let dh = f32::from(lower.size.height) as f64;
            let dd_top_pad = 4.0_f64.min(dh * 0.12);
            let dd_bot_pad = 6.0_f64.min(dh * 0.15);
            let usable_dh = (dh - dd_top_pad - dd_bot_pad).max(1.0);
            let map_dd_y = |dd: f64| dy0 + dd_top_pad + ((0.0 - dd) / (0.0 - dd_floor)) * usable_dh;
            let dd_zero_y = map_dd_y(0.0);

            window.with_content_mask(Some(ContentMask { bounds: lower }), |window| {
                if style.show_grid {
                    for &(ts, _) in &time_ticks {
                        paint_vertical_line(window, layout.map_x(ts), dy0, dy0 + dh, &grid_line);
                    }
                    for tick in nice_axis_ticks(dd_floor, 0.0, 4) {
                        paint_horizontal_line(window, dx0, dx0 + dw, map_dd_y(tick), &grid_line);
                    }
                }

                // Synced max-DD band.
                if let Some((left, width, _, _, _, _, _)) = max_dd_band {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(px(left as f32), px(dy0 as f32)),
                            size(px(width as f32), px(dh as f32)),
                        ),
                        color_to_hsla(style.palette.down.with_alpha(style.max_dd_band_alpha)),
                    ));
                }

                // Synced selection band.
                if let Some((_, _, left, width)) = selection_span {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(px(left as f32), px(dy0 as f32)),
                            size(px(width as f32), px(dh as f32)),
                        ),
                        selection_fill,
                    ));
                }

                // Top 0% baseline.
                paint_horizontal_line(window, dx0, dx0 + dw, dd_zero_y, &zero_line);

                // Drawdown underwater area + stroke.
                if !prepared.dd_runs.is_empty() {
                    paint_area_fill(
                        window,
                        &prepared.dd_runs,
                        dd_zero_y,
                        |ts| layout.map_x(ts),
                        map_dd_y,
                        style.palette.down.with_alpha(style.drawdown_fill_alpha / 3),
                        style.palette.down.with_alpha(style.drawdown_fill_alpha),
                    );
                    let dd_line = make_line(style.palette.down, 1.2, LinePattern::Solid);
                    paint_runs_stroke(
                        window,
                        &prepared.dd_runs,
                        &dd_line,
                        |ts| layout.map_x(ts),
                        map_dd_y,
                    );
                }

                // Trough marker synced with upper pane.
                if let Some((_, _, _, _, tr_ts, _, max_dd)) = max_dd_band {
                    paint_dot(
                        window,
                        layout.map_x(tr_ts),
                        map_dd_y(max_dd),
                        3.0,
                        style.palette.down,
                        style.background,
                        1.5,
                    );
                }

                // Subtle pane caption "Drawdown" in top-left corner.
                paint_text(
                    window,
                    cx,
                    "Drawdown",
                    ((dx0 + 6.0) as f32, (dy0 + 4.0) as f32),
                    gpui_kit::TextAlign::Left,
                    None,
                    (style.label_font_size - 1.0).max(9.0),
                    color_to_hsla(style.axis_text_color.with_alpha(180)),
                    FontWeight::MEDIUM,
                    &style.font_family,
                    text_cache,
                );

                // Synced hover crosshair + dot.
                if let Some(h) = hover {
                    let hx = layout.map_x(h.timestamp);
                    let cross_line = make_line(
                        style.crosshair_color,
                        1.0,
                        LinePattern::Dashed {
                            dash: 3.0,
                            gap: 3.0,
                        },
                    );
                    paint_vertical_line(window, hx, dy0, dy0 + dh, &cross_line);
                    if let Some(p) = find_point_by_ts(dd_points, h.timestamp, dd_sorted) {
                        paint_dot(
                            window,
                            hx,
                            map_dd_y(p.value),
                            3.2,
                            style.palette.down,
                            style.background,
                            1.5,
                        );
                    }
                }

                // Selection border lines inside lower pane.
                if let Some((_, _, left, width)) = selection_span {
                    paint_vertical_line(window, left, dy0, dy0 + dh, &selection_border);
                    paint_vertical_line(window, left + width, dy0, dy0 + dh, &selection_border);
                }

                paint_horizontal_line(window, dx0, dx0 + dw, dy0 + dh - 0.5, &grid_line);
                paint_vertical_line(window, dx0 + dw - 0.5, dy0, dy0 + dh, &grid_line);
            });

            // Lower right drawdown Y-axis labels.
            if layout.y_axis_width > 0.0 {
                let dd_axis_bounds = Bounds::new(
                    point(px((dx0 + dw) as f32), px(dy0 as f32)),
                    size(px(layout.y_axis_width as f32), px(dh as f32)),
                );
                let axis_color = color_to_hsla(style.axis_text_color);
                window.with_content_mask(
                    Some(ContentMask {
                        bounds: dd_axis_bounds,
                    }),
                    |window| {
                        let mut ticks = nice_axis_ticks(dd_floor, 0.0, 4);
                        if ticks.last().is_none_or(|&t| t.abs() > 1e-9) {
                            ticks.push(0.0);
                        }
                        let min_y = dy0 as f32 + 1.0;
                        let max_y = ((dy0 + dh) as f32 - style.label_font_size * 1.25).max(min_y);
                        for tick in ticks {
                            let gy = map_dd_y(tick) as f32;
                            let ly = (gy - style.label_font_size * 0.6).clamp(min_y, max_y);
                            paint_text(
                                window,
                                cx,
                                &format_drawdown_label(tick, 1),
                                ((dx0 + dw + 6.0) as f32, ly),
                                gpui_kit::TextAlign::Left,
                                None,
                                style.label_font_size,
                                axis_color,
                                FontWeight::NORMAL,
                                &style.font_family,
                                text_cache,
                            );
                        }
                    },
                );
            }
        }

        // --- Shared Bottom Time Axis ---
        if let Some(time_rect) = layout.time_axis {
            let tx0 = f32::from(time_rect.origin.x) as f64;
            let ty0 = f32::from(time_rect.origin.y) as f64;
            let axis_color = color_to_hsla(style.axis_text_color);
            window.with_content_mask(Some(ContentMask { bounds: time_rect }), |window| {
                for (ts, label) in &time_ticks {
                    let x = layout.map_x(*ts) as f32;
                    let shaped = shape_text(
                        window,
                        label,
                        style.label_font_size,
                        axis_color,
                        FontWeight::NORMAL,
                        &style.font_family,
                        text_cache,
                    );
                    let lw = f32::from(shaped.width);
                    let min_x = tx0 as f32;
                    let max_x = ((tx0 + layout.plot_w()) as f32 - lw).max(min_x);
                    let lx = (x - lw * 0.5).clamp(min_x, max_x);
                    let _ = shaped.paint(
                        point(px(lx), px(ty0 as f32 + 4.0)),
                        px(style.label_font_size * 1.25),
                        gpui_kit::TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }

                if let Some(h) = hover {
                    let hx = layout.map_x(h.timestamp) as f32;
                    let label = format_time_label(h.timestamp, span_ms, style);
                    paint_pill_badge(
                        window,
                        cx,
                        &label,
                        hx,
                        ty0 as f32 + 1.0,
                        time_rect,
                        style.tooltip_bg,
                        style.crosshair_color,
                        style.legend_text_color,
                        (style.label_font_size - 0.5).max(9.0),
                        &style.font_family,
                        text_cache,
                    );
                }
            });
        }

        // --- Range Selection Summary Card ---
        if let Some((lo, hi, left, width)) = selection_span {
            let owned_metrics;
            let metrics_ref = if let Some(m) = cached_metrics {
                Some(m)
            } else if let Some(primary) = active_primary {
                let bench_pts = benchmark_series.map(|s| s.points.as_slice());
                owned_metrics = compute_period_metrics(
                    &primary.points,
                    bench_pts,
                    lo,
                    hi,
                    style.input_is_return,
                );
                owned_metrics.as_ref()
            } else {
                None
            };
            if let Some(metrics) = metrics_ref {
                paint_selection_summary(
                    window,
                    cx,
                    metrics,
                    (left + width * 0.5) as f32,
                    upper,
                    style,
                    text_cache,
                );
            }
        }

        // --- Hover Tooltip Card ---
        if style.show_tooltip
            && let Some(h) = hover
        {
            let mut owned_lines: Vec<(String, Color, FontWeight)> =
                Vec::with_capacity(series.len() + 2);
            owned_lines.push((
                format_tooltip_timestamp(h.timestamp, span_ms, style),
                style.axis_text_color,
                FontWeight::MEDIUM,
            ));
            for (idx, s) in series.iter().enumerate() {
                if !s.visible {
                    continue;
                }
                if let Some(p) = find_point_by_ts(&s.points, h.timestamp, series_sorted[idx]) {
                    owned_lines.push((
                        format!("{}: {}", s.name, format_equity_value(p.value, style, 2)),
                        s.line.color,
                        FontWeight::MEDIUM,
                    ));
                }
            }
            if primary_visible && let Some(p) = find_point_by_ts(dd_points, h.timestamp, dd_sorted)
            {
                owned_lines.push((
                    format!("Drawdown: {}", format_drawdown_label(p.value, 2)),
                    style.palette.down,
                    FontWeight::NORMAL,
                ));
            }
            if owned_lines.len() > 1 {
                let refs: Vec<(&str, Color, FontWeight)> = owned_lines
                    .iter()
                    .map(|(text, color, weight)| (text.as_str(), *color, *weight))
                    .collect();
                let anchor_x = layout.map_x(h.timestamp) as f32;
                let anchor_y = f32::from(bounds.origin.y) + h.cursor_local.1;
                paint_tooltip_card(
                    window,
                    cx,
                    anchor_x,
                    anchor_y,
                    upper,
                    &refs,
                    style.tooltip_bg,
                    style.tooltip_border,
                    style.label_font_size,
                    &style.font_family,
                    text_cache,
                );
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_crossing_fraction_handles_extreme_finite_values() {
        assert!((zero_crossing_fraction(-1e308, 1e308, 0.0) - 0.5).abs() < 1e-12);
        assert!((zero_crossing_fraction(1e308, -1e308, 0.0) - 0.5).abs() < 1e-12);
        assert!((zero_crossing_fraction(-1.0, 3.0, 0.0) - 0.25).abs() < 1e-12);
        assert!((zero_crossing_fraction(-1e308, f64::MAX, 1e308)).is_finite());
    }

    #[test]
    fn format_drawdown_label_matches_signed_pct_and_preserves_nan() {
        assert_eq!(format_drawdown_label(-0.1425, 2), "-14.25%");
        assert_eq!(format_drawdown_label(0.0, 1), "0.0%");
        assert_eq!(format_drawdown_label(0.05, 1), "0.0%");
        assert_eq!(format_drawdown_label(f64::NAN, 2), "—");
    }

    #[test]
    fn layout_narrow_widths_disable_y_axis_without_panicking() {
        let style = EquityCurveStyle::dark();
        for w in [80.0_f32, 120.0, 140.0, 154.0, 160.0, 220.0] {
            let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(w), px(200.0)));
            let layout = EquityLayout::compute(bounds, &[], &style, Some((0, 1000)), 64.0, true)
                .expect("valid layout");
            if f64::from(w) < 160.0 {
                assert_eq!(layout.y_axis_width, 0.0, "width={w}");
            } else {
                assert!(layout.y_axis_width >= Y_AXIS_MIN_WIDTH, "width={w}");
            }
        }
    }
}

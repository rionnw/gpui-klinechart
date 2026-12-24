//! Layout geometry, coordinate mapping, zero-baseline split fill, summary bar,
//! legend toggle chips, breakeven collision avoidance, and canvas painting for
//! [`super::OptionPayoffChart`] and [`paint_option_payoff`].

use std::rc::Rc;

use gpui_kit::{
    App, Bounds, ContentMask, Corners, Edges, FontWeight, PathBuilder, Pixels, TextAlign, Window,
    fill, linear_color_stop, linear_gradient, point, px, size,
};
use gpui_klinechart::{ChartRenderCache, Color, LinePattern, LineStyle};

use super::math::{
    collect_breakpoints, compute_payoff_summary, default_price_range, expiration_pnl_at,
    theoretical_pnl_and_greeks_at,
};
use super::{
    OptionGreeks, OptionPayoffStyle, PayoffCurve, PayoffEvalParams, PayoffHoverInfo, PayoffLeg,
    PayoffLimit, PayoffPlotMetric, PayoffReferenceLine, PayoffSummary,
};
use crate::render_util::{
    bounds_cache_key, color_to_hsla, format_compact_number, format_signed_pct, make_line,
    nice_axis_ticks, paint_dot, paint_horizontal_line, paint_pill_badge, paint_text,
    paint_tooltip_card, paint_vertical_line, resolve_dash_array, shape_text,
};

const OUTER_PAD_LEFT: f64 = 10.0;
const OUTER_PAD_RIGHT: f64 = 4.0;
const OUTER_PAD_TOP: f64 = 4.0;
const SUMMARY_BAR_HEIGHT: f64 = 26.0;
const LEGEND_HEIGHT: f64 = 24.0;
const X_AXIS_HEIGHT: f64 = 24.0;
const Y_AXIS_MIN_WIDTH: f64 = 58.0;
const Y_AXIS_MAX_WIDTH: f64 = 92.0;

pub(super) const EXPIRATION_LABEL: &str = "Expiration";

/// Hit-test rectangle for a clickable curve visibility chip in the legend bar.
#[derive(Debug, Clone)]
pub(super) struct PayoffLegendHit {
    pub(super) label: String,
    pub(super) bounds: Bounds<Pixels>,
}

/// Pre-resolved pixel layout inside container `bounds`.
#[derive(Debug, Clone, Copy)]
pub(super) struct PayoffLayout {
    pub(super) summary_rect: Option<Bounds<Pixels>>,
    pub(super) legend_rect: Option<Bounds<Pixels>>,
    pub(super) plot: Bounds<Pixels>,
    pub(super) x_axis: Option<Bounds<Pixels>>,
    pub(super) y_axis_width: f64,
    pub(super) x_min: f64,
    pub(super) x_max: f64,
    pub(super) y_min: f64,
    pub(super) y_max: f64,
}

impl PayoffLayout {
    #[allow(clippy::too_many_arguments)]
    fn compute(
        bounds: Bounds<Pixels>,
        style: &OptionPayoffStyle,
        has_summary: bool,
        has_legend: bool,
        y_axis_width: f64,
        x_min: f64,
        x_max: f64,
        y_min: f64,
        y_max: f64,
    ) -> Option<Self> {
        let bx0 = f32::from(bounds.origin.x) as f64;
        let by0 = f32::from(bounds.origin.y) as f64;
        let bw = f32::from(bounds.size.width) as f64;
        let bh = f32::from(bounds.size.height) as f64;
        if !bx0.is_finite()
            || !by0.is_finite()
            || !bw.is_finite()
            || !bh.is_finite()
            || bw <= 24.0
            || bh <= 24.0
        {
            return None;
        }

        let max_axis_w = Y_AXIS_MAX_WIDTH.min(bw * 0.35);
        let axis_w = if bw < 180.0 || max_axis_w < Y_AXIS_MIN_WIDTH {
            0.0
        } else {
            y_axis_width.clamp(Y_AXIS_MIN_WIDTH.min(max_axis_w), max_axis_w)
        };
        let pad_left = if bw < 80.0 { 4.0 } else { OUTER_PAD_LEFT };
        let pad_right = if bw < 80.0 { 4.0 } else { OUTER_PAD_RIGHT };
        let plot_x = bx0 + pad_left;
        let plot_w = (bw - pad_left - pad_right - axis_w).max(0.0);
        if plot_w <= 4.0 {
            return None;
        }

        let show_summary = style.show_summary_bar && has_summary && bh >= 140.0;
        let summary_h = if show_summary {
            SUMMARY_BAR_HEIGHT
        } else {
            0.0
        };
        let summary_rect = show_summary.then(|| {
            Bounds::new(
                point(px(plot_x as f32), px((by0 + OUTER_PAD_TOP) as f32)),
                size(px((plot_w + axis_w) as f32), px(SUMMARY_BAR_HEIGHT as f32)),
            )
        });

        let show_legend = style.show_legend && has_legend && bh >= 112.0;
        let legend_h = if show_legend { LEGEND_HEIGHT } else { 0.0 };
        let legend_top = by0 + OUTER_PAD_TOP + summary_h;
        let legend_rect = show_legend.then(|| {
            Bounds::new(
                point(px(plot_x as f32), px(legend_top as f32)),
                size(px((plot_w + axis_w) as f32), px(LEGEND_HEIGHT as f32)),
            )
        });

        let show_x_axis = bh >= 72.0;
        let x_axis_h = if show_x_axis { X_AXIS_HEIGHT } else { 0.0 };
        let plot_y = by0 + OUTER_PAD_TOP + summary_h + legend_h + 2.0;
        let plot_h = (by0 + bh - x_axis_h - plot_y).max(0.0);
        if plot_h <= 4.0 {
            return None;
        }

        let plot = Bounds::new(
            point(px(plot_x as f32), px(plot_y as f32)),
            size(px(plot_w as f32), px(plot_h as f32)),
        );
        let x_axis = show_x_axis.then(|| {
            Bounds::new(
                point(px(plot_x as f32), px((plot_y + plot_h) as f32)),
                size(px(plot_w as f32), px(X_AXIS_HEIGHT as f32)),
            )
        });

        Some(Self {
            summary_rect,
            legend_rect,
            plot,
            x_axis,
            y_axis_width: axis_w,
            x_min,
            x_max,
            y_min,
            y_max,
        })
    }

    #[inline]
    pub(super) fn plot_x0(&self) -> f64 {
        f32::from(self.plot.origin.x) as f64
    }

    #[inline]
    pub(super) fn plot_y0(&self) -> f64 {
        f32::from(self.plot.origin.y) as f64
    }

    #[inline]
    pub(super) fn plot_w(&self) -> f64 {
        f32::from(self.plot.size.width) as f64
    }

    #[inline]
    pub(super) fn plot_h(&self) -> f64 {
        f32::from(self.plot.size.height) as f64
    }

    #[inline]
    pub(super) fn map_x(&self, price: f64) -> f64 {
        let span = self.x_max - self.x_min;
        if !span.is_finite() || span <= 0.0 {
            self.plot_x0() + self.plot_w() * 0.5
        } else {
            self.plot_x0() + ((price - self.x_min) / span) * self.plot_w()
        }
    }

    #[inline]
    pub(super) fn unmap_x(&self, abs_x: f64) -> f64 {
        let w = self.plot_w();
        if w <= 0.0 {
            return self.x_min;
        }
        let t = ((abs_x - self.plot_x0()) / w).clamp(0.0, 1.0);
        self.x_min + (self.x_max - self.x_min) * t
    }

    #[inline]
    pub(super) fn map_y(&self, pnl: f64) -> f64 {
        let span = self.y_max - self.y_min;
        if !span.is_finite() || span <= 0.0 {
            self.plot_y0() + self.plot_h() * 0.5
        } else {
            self.plot_y0() + ((self.y_max - pnl) / span) * self.plot_h()
        }
    }

    #[inline]
    pub(super) fn contains_plot(&self, abs_x: f32, abs_y: f32) -> bool {
        let x0 = f32::from(self.plot.origin.x);
        let y0 = f32::from(self.plot.origin.y);
        let x1 = x0 + f32::from(self.plot.size.width);
        let y1 = y0 + f32::from(self.plot.size.height);
        abs_x >= x0 && abs_x <= x1 && abs_y >= y0 && abs_y <= y1
    }
}

pub(super) struct PayoffCacheRef<'a> {
    pub(super) cache: &'a std::cell::RefCell<Option<PayoffRenderCache>>,
    pub(super) data_revision: u64,
    pub(super) style_revision: u64,
    pub(super) view_range_key: [u64; 2],
    pub(super) visibility_key: Rc<[bool]>,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct PayoffRenderCacheKey {
    data_revision: u64,
    style_revision: u64,
    view_range_key: [u64; 2],
    visibility_key: Rc<[bool]>,
    bounds_key: [u32; 4],
}

pub(super) struct PayoffPreparedFrame {
    pub(super) layout: Option<PayoffLayout>,
    pub(super) legend_hits: Vec<PayoffLegendHit>,
    pub(super) summary: Option<PayoffSummary>,
    pub(super) exp_vertices: Vec<(f64, f64)>,
    pub(super) theo_label: Option<String>,
    pub(super) theo_points: Vec<(f64, f64)>,
    pub(super) theo_greeks: Vec<OptionGreeks>,
    pub(super) metric_points: Vec<(f64, f64)>,
    pub(super) strikes: Vec<f64>,
}

pub(super) struct PayoffRenderCache {
    key: PayoffRenderCacheKey,
    pub(super) frame: PayoffPreparedFrame,
}

#[inline]
pub(super) fn view_range_cache_key(view_range: Option<(f64, f64)>) -> [u64; 2] {
    match view_range {
        Some((lo, hi)) => [norm_f64_bits(lo), norm_f64_bits(hi)],
        None => [u64::MAX, u64::MAX],
    }
}

#[inline]
fn norm_f64_bits(v: f64) -> u64 {
    if v == 0.0 {
        0.0_f64.to_bits()
    } else {
        v.to_bits()
    }
}

pub(super) fn theoretical_curve_label(legs: &[PayoffLeg], params: &PayoffEvalParams) -> String {
    let min_leg_dte = legs
        .iter()
        .filter_map(|leg| match *leg {
            PayoffLeg::Option { days_to_expiry, .. } => days_to_expiry,
            PayoffLeg::Underlying { .. } => None,
        })
        .fold(None::<f64>, |acc, d| match acc {
            Some(cur) => Some(cur.min(d)),
            None => Some(d),
        });
    let base_dte = min_leg_dte.unwrap_or(params.default_days_to_expiry);
    let rem_dte = (base_dte - params.eval_days_elapsed).max(0.0);
    if params.eval_days_elapsed <= 1e-6 {
        format!("T+0 ({rem_dte:.0}d)")
    } else if rem_dte <= 1e-6 {
        "At Expiry (BSM)".to_owned()
    } else {
        format!("T+{:.0} ({rem_dte:.0}d)", params.eval_days_elapsed)
    }
}

pub(super) fn has_remaining_time(legs: &[PayoffLeg], params: &PayoffEvalParams) -> bool {
    legs.iter().any(|leg| match *leg {
        PayoffLeg::Option { days_to_expiry, .. } => {
            days_to_expiry.unwrap_or(params.default_days_to_expiry) - params.eval_days_elapsed
                > 1e-6
        }
        PayoffLeg::Underlying { .. } => false,
    })
}

fn format_price(price: f64, style: &OptionPayoffStyle) -> String {
    if !price.is_finite() {
        return "—".to_owned();
    }
    if let Some(ref fmt) = style.price_formatter {
        return fmt(price);
    }
    if price.abs() >= 1000.0 {
        format!("{price:.0}")
    } else if price.abs() >= 10.0 {
        format!("{price:.2}")
    } else {
        format!("{price:.3}")
    }
}

fn format_pnl(pnl: f64, style: &OptionPayoffStyle) -> String {
    if !pnl.is_finite() {
        return "—".to_owned();
    }
    if let Some(ref fmt) = style.pnl_formatter {
        return fmt(pnl);
    }
    let abs = pnl.abs();
    if abs < 0.005 {
        return "0".to_owned();
    }
    let sign = if pnl > 0.0 { "+" } else { "-" };
    format!("{sign}{}", format_compact_number(abs))
}

fn format_greek_value(metric: PayoffPlotMetric, value: f64) -> String {
    if !value.is_finite() {
        return "—".to_owned();
    }
    match metric {
        PayoffPlotMetric::Pnl => format_compact_number(value),
        PayoffPlotMetric::Gamma => {
            if value.abs() < 5e-5 {
                "0".to_owned()
            } else if value.abs() < 1.0 {
                format!("{value:+.4}")
            } else {
                format!("{value:+.3}")
            }
        }
        PayoffPlotMetric::Theta => {
            if value.abs() < 5e-4 {
                "0/d".to_owned()
            } else {
                format!("{value:+.2}/d")
            }
        }
        PayoffPlotMetric::Delta | PayoffPlotMetric::Vega | PayoffPlotMetric::Rho => {
            if value.abs() < 5e-4 {
                "0".to_owned()
            } else if value.abs() >= 1_000.0 {
                let sign = if value > 0.0 { "+" } else { "-" };
                format!("{sign}{}", format_compact_number(value.abs()))
            } else {
                format!("{value:+.2}")
            }
        }
    }
}

fn format_y_tick(value: f64, style: &OptionPayoffStyle) -> String {
    match style.plot_metric {
        PayoffPlotMetric::Pnl => format_pnl(value, style),
        other => format_greek_value(other, value),
    }
}

fn format_limit(limit: PayoffLimit, style: &OptionPayoffStyle) -> String {
    match limit {
        PayoffLimit::Finite(v) => format_pnl(v, style),
        PayoffLimit::Unlimited => "Unlimited".to_owned(),
    }
}

fn interpolate_polyline(points: &[(f64, f64)], x: f64, clamp_ends: bool) -> Option<f64> {
    if points.is_empty() || !x.is_finite() {
        return None;
    }
    if points.len() == 1 {
        let (px0, py0) = points[0];
        return py0.is_finite().then_some(py0).filter(|_| {
            // Always allow single-point fallback only near x.
            (px0 - x).abs() <= 1e-9
        });
    }
    if x < points[0].0 {
        if !clamp_ends {
            return None;
        }
        let (_, y0) = points[0];
        return y0.is_finite().then_some(y0);
    }
    if x == points[0].0 {
        let (_, y0) = points[0];
        return y0.is_finite().then_some(y0);
    }
    let last = points.len() - 1;
    if x > points[last].0 {
        if !clamp_ends {
            return None;
        }
        let (_, yl) = points[last];
        return yl.is_finite().then_some(yl);
    }
    if x == points[last].0 {
        let (_, yl) = points[last];
        return yl.is_finite().then_some(yl);
    }
    let pos = points.partition_point(|&(px0, _)| px0 < x);
    let i1 = pos.clamp(1, last);
    let i0 = i1 - 1;
    let (x0, y0) = points[i0];
    let (x1, y1) = points[i1];
    if !y0.is_finite() || !y1.is_finite() || !x0.is_finite() || !x1.is_finite() {
        return None;
    }
    let span = x1 - x0;
    if span <= 0.0 {
        return Some(y0);
    }
    let t = ((x - x0) / span).clamp(0.0, 1.0);
    let y = y0 + (y1 - y0) * t;
    y.is_finite().then_some(y)
}

pub(super) fn interpolate_greeks(
    points: &[(f64, f64)],
    greeks: &[OptionGreeks],
    x: f64,
) -> Option<OptionGreeks> {
    if points.is_empty() || points.len() != greeks.len() || !x.is_finite() {
        return None;
    }
    if x <= points[0].0 {
        return Some(greeks[0]);
    }
    let last = points.len() - 1;
    if x >= points[last].0 {
        return Some(greeks[last]);
    }
    let pos = points.partition_point(|&(px0, _)| px0 < x);
    let i1 = pos.clamp(1, last);
    let i0 = i1 - 1;
    let span = points[i1].0 - points[i0].0;
    let t = if span > 0.0 {
        ((x - points[i0].0) / span).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let a = greeks[i0];
    let b = greeks[i1];
    Some(OptionGreeks {
        delta: a.delta + (b.delta - a.delta) * t,
        gamma: a.gamma + (b.gamma - a.gamma) * t,
        theta: a.theta + (b.theta - a.theta) * t,
        vega: a.vega + (b.vega - a.vega) * t,
        rho: a.rho + (b.rho - a.rho) * t,
    })
}

/// Builds exact sorted expiration vertices across `[x_min, x_max]`, inserting
/// every option strike inside the interval so piecewise kinks are exact.
fn build_expiration_vertices(
    legs: &[PayoffLeg],
    params: &PayoffEvalParams,
    x_min: f64,
    x_max: f64,
) -> Vec<(f64, f64)> {
    let mut xs = Vec::with_capacity(legs.len() + 2);
    xs.push(x_min);
    for x in collect_breakpoints(legs) {
        if x > x_min && x < x_max {
            xs.push(x);
        }
    }
    xs.push(x_max);
    xs.sort_by(f64::total_cmp);
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(xs.len());
    for x in xs {
        if let Some(&(prev_x, _)) = out.last()
            && (x - prev_x).abs() <= 1e-10 * x.abs().max(1.0)
        {
            continue;
        }
        out.push((x, expiration_pnl_at(legs, x, params.fee_offset)));
    }
    out
}

fn estimate_y_axis_width(
    y_min: f64,
    y_max: f64,
    style: &OptionPayoffStyle,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
) -> f64 {
    let mut widest = Y_AXIS_MIN_WIDTH;
    let axis_hsla = color_to_hsla(style.axis_text);
    for tick in [y_min, 0.0, y_max] {
        let lbl = format_y_tick(tick, style);
        let shaped = shape_text(
            window,
            &lbl,
            style.small_font_size,
            axis_hsla,
            FontWeight::NORMAL,
            &style.font_family,
            text_cache,
        );
        widest = widest.max(f32::from(shaped.width) as f64 + 14.0);
    }
    widest.clamp(Y_AXIS_MIN_WIDTH, Y_AXIS_MAX_WIDTH)
}

#[allow(clippy::too_many_arguments)]
fn prepare_payoff_frame(
    legs: &[PayoffLeg],
    params: &PayoffEvalParams,
    custom_curves: &[PayoffCurve],
    style: &OptionPayoffStyle,
    view_range: Option<(f64, f64)>,
    show_expiration: bool,
    show_theoretical: bool,
    precomputed_summary: Option<&PayoffSummary>,
    bounds: Bounds<Pixels>,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
) -> PayoffPreparedFrame {
    let summary = precomputed_summary
        .cloned()
        .or_else(|| compute_payoff_summary(legs, params).ok());

    let auto_range = if let Some(explicit) = params.price_range {
        explicit
    } else if let Some(ref s) = summary {
        default_price_range(legs, params, s)
    } else {
        let spot = if params.spot.is_finite() && params.spot > 0.0 {
            params.spot
        } else {
            100.0
        };
        ((spot * 0.8).max(0.0), spot * 1.2)
    };

    let (raw_min, raw_max) = view_range.unwrap_or(auto_range);
    let (x_min, x_max) = if raw_min.is_finite() && raw_max.is_finite() && raw_max > raw_min {
        (raw_min.max(0.0), raw_max)
    } else {
        auto_range
    };

    let exp_vertices = build_expiration_vertices(legs, params, x_min, x_max);

    let want_theo = !legs.is_empty() && has_remaining_time(legs, params);
    let need_greeks_grid =
        !legs.is_empty() && (want_theo || style.plot_metric != PayoffPlotMetric::Pnl);
    let (theo_label, theo_points, theo_greeks) = if need_greeks_grid {
        let label = want_theo.then(|| theoretical_curve_label(legs, params));
        let n = params.sample_count.max(2);
        let mut pts = Vec::with_capacity(n);
        let mut gs = Vec::with_capacity(n);
        for i in 0..n {
            let t = i as f64 / (n - 1) as f64;
            let x = x_min + (x_max - x_min) * t;
            let (pnl, g) = theoretical_pnl_and_greeks_at(legs, params, x, params.eval_days_elapsed);
            pts.push((x, pnl));
            gs.push(g);
        }
        (label, pts, gs)
    } else {
        (None, Vec::new(), Vec::new())
    };

    let metric_points: Vec<(f64, f64)> = if style.plot_metric == PayoffPlotMetric::Pnl {
        Vec::new()
    } else {
        theo_points
            .iter()
            .zip(&theo_greeks)
            .filter_map(|(&(x, _), &g)| style.plot_metric.extract_greek(g).map(|v| (x, v)))
            .collect()
    };

    let mut y_lo = 0.0_f64;
    let mut y_hi = 0.0_f64;
    let mut include_y = |v: f64| {
        if v.is_finite() {
            y_lo = y_lo.min(v);
            y_hi = y_hi.max(v);
        }
    };

    if style.plot_metric == PayoffPlotMetric::Pnl {
        if show_expiration {
            for &(_, y) in &exp_vertices {
                include_y(y);
            }
        }
        if show_theoretical && want_theo {
            for &(_, y) in &theo_points {
                include_y(y);
            }
        }
        for curve in custom_curves {
            if !curve.visible {
                continue;
            }
            for &(x, y) in &curve.points {
                if x >= x_min && x <= x_max {
                    include_y(y);
                }
            }
        }
    } else {
        for &(_, y) in &metric_points {
            include_y(y);
        }
    }

    let raw_y_span = y_hi - y_lo;
    let (y_min, y_max) = if !raw_y_span.is_finite() || raw_y_span <= 1e-9 {
        let min_pad = if style.plot_metric == PayoffPlotMetric::Pnl {
            10.0
        } else {
            1.0
        };
        let pad = y_hi.abs().max(y_lo.abs()).max(min_pad) * 0.25;
        (y_lo - pad, y_hi + pad)
    } else {
        let pad_frac = style.padding_fraction.clamp(0.0, 0.49);
        let eff_pad = if pad_frac > 0.0 { pad_frac } else { 0.06 };
        let pad = raw_y_span * eff_pad;
        (y_lo - pad, y_hi + pad)
    };

    let mut strikes: Vec<f64> = legs
        .iter()
        .filter_map(|leg| match *leg {
            PayoffLeg::Option { strike, .. } if strike >= x_min && strike <= x_max => Some(strike),
            _ => None,
        })
        .collect();
    strikes.sort_by(f64::total_cmp);
    strikes.dedup_by(|a, b| (*a - *b).abs() <= 1e-9 * a.abs().max(1.0));

    let has_legend = !legs.is_empty() || !custom_curves.is_empty();
    let y_axis_w = estimate_y_axis_width(y_min, y_max, style, text_cache, window);
    let layout = PayoffLayout::compute(
        bounds,
        style,
        summary.is_some(),
        has_legend,
        y_axis_w,
        x_min,
        x_max,
        y_min,
        y_max,
    );

    let legend_hits = layout
        .and_then(|l| l.legend_rect)
        .map(|rect| {
            compute_legend_hits(
                window,
                rect,
                style,
                show_expiration,
                theo_label.as_deref(),
                show_theoretical,
                custom_curves,
                text_cache,
            )
        })
        .unwrap_or_default();

    PayoffPreparedFrame {
        layout,
        legend_hits,
        summary,
        exp_vertices,
        theo_label,
        theo_points,
        theo_greeks,
        metric_points,
        strikes,
    }
}

/// Paints split zero-crossing gradient fills above (`profit_color`) and below
/// (`loss_color`) the `y = 0` baseline for a piecewise-linear payoff curve.
#[allow(clippy::too_many_arguments)]
fn paint_zero_split_fill(
    window: &mut Window,
    vertices: &[(f64, f64)],
    layout: &PayoffLayout,
    profit_color: Color,
    loss_color: Color,
    profit_alpha: u8,
    loss_alpha: u8,
) {
    if vertices.len() < 2 || (profit_alpha == 0 && loss_alpha == 0) {
        return;
    }
    let zero_y = layout.map_y(0.0);
    let mut pos_builder = PathBuilder::fill();
    let mut neg_builder = PathBuilder::fill();
    let mut has_pos = false;
    let mut has_neg = false;

    for pair in vertices.windows(2) {
        let (x0, y0) = pair[0];
        let (x1, y1) = pair[1];
        if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
            continue;
        }
        let px0 = layout.map_x(x0);
        let py0 = layout.map_y(y0);
        let px1 = layout.map_x(x1);
        let py1 = layout.map_y(y1);

        let emit_trap =
            |builder: &mut PathBuilder, flag: &mut bool, ax: f64, ay: f64, bx: f64, by: f64| {
                builder.move_to(point(px(ax as f32), px(zero_y as f32)));
                builder.line_to(point(px(ax as f32), px(ay as f32)));
                builder.line_to(point(px(bx as f32), px(by as f32)));
                builder.line_to(point(px(bx as f32), px(zero_y as f32)));
                builder.close();
                *flag = true;
            };

        if (y0 > 0.0 && y1 < 0.0) || (y0 < 0.0 && y1 > 0.0) {
            let scale = y0.abs().max(y1.abs());
            let frac = if scale > 0.0 {
                ((-y0 / scale) / ((y1 - y0) / scale)).clamp(0.0, 1.0)
            } else {
                0.5
            };
            let xc = px0 + (px1 - px0) * frac;
            if y0 > 0.0 {
                if profit_alpha > 0 {
                    emit_trap(&mut pos_builder, &mut has_pos, px0, py0, xc, zero_y);
                }
                if loss_alpha > 0 {
                    emit_trap(&mut neg_builder, &mut has_neg, xc, zero_y, px1, py1);
                }
            } else {
                if loss_alpha > 0 {
                    emit_trap(&mut neg_builder, &mut has_neg, px0, py0, xc, zero_y);
                }
                if profit_alpha > 0 {
                    emit_trap(&mut pos_builder, &mut has_pos, xc, zero_y, px1, py1);
                }
            }
        } else if y0 >= 0.0 && y1 >= 0.0 {
            if (y0 > 0.0 || y1 > 0.0) && profit_alpha > 0 {
                emit_trap(&mut pos_builder, &mut has_pos, px0, py0, px1, py1);
            }
        } else if (y0 < 0.0 || y1 < 0.0) && loss_alpha > 0 {
            emit_trap(&mut neg_builder, &mut has_neg, px0, py0, px1, py1);
        }
    }

    if has_pos && let Ok(path) = pos_builder.build() {
        let grad = linear_gradient(
            180.0,
            linear_color_stop(color_to_hsla(profit_color.with_alpha(profit_alpha)), 0.0),
            linear_color_stop(
                color_to_hsla(profit_color.with_alpha(profit_alpha / 5)),
                1.0,
            ),
        );
        window.paint_path(path, grad);
    }
    if has_neg && let Ok(path) = neg_builder.build() {
        let grad = linear_gradient(
            180.0,
            linear_color_stop(color_to_hsla(loss_color.with_alpha(loss_alpha / 5)), 0.0),
            linear_color_stop(color_to_hsla(loss_color.with_alpha(loss_alpha)), 1.0),
        );
        window.paint_path(path, grad);
    }
}

fn paint_polyline(
    window: &mut Window,
    points: &[(f64, f64)],
    line: &LineStyle,
    layout: &PayoffLayout,
) {
    if points.len() < 2 {
        return;
    }
    let color = color_to_hsla(line.color);
    let width = line.width.max(0.5);
    let mut builder = PathBuilder::stroke(px(width));
    if matches!(line.pattern, LinePattern::Dashed { .. }) {
        let mut span = 0.0_f64;
        for pair in points.windows(2) {
            let dx = layout.map_x(pair[1].0) - layout.map_x(pair[0].0);
            let dy = layout.map_y(pair[1].1) - layout.map_y(pair[0].1);
            if dx.is_finite() && dy.is_finite() {
                span += dx.hypot(dy);
            }
        }
        if let Some((dash, gap)) = resolve_dash_array(line.pattern, span) {
            builder = builder.dash_array(&[px(dash), px(gap)]);
        }
    }

    let mut started = false;
    let mut drew = false;
    for &(x, y) in points {
        let px0 = layout.map_x(x);
        let py0 = layout.map_y(y);
        if !px0.is_finite() || !py0.is_finite() {
            started = false;
            continue;
        }
        if !started {
            builder.move_to(point(px(px0 as f32), px(py0 as f32)));
            started = true;
        } else {
            builder.line_to(point(px(px0 as f32), px(py0 as f32)));
            drew = true;
        }
    }
    if drew && let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn paint_summary_bar(
    window: &mut Window,
    cx: &mut App,
    rect: Bounds<Pixels>,
    summary: &PayoffSummary,
    style: &OptionPayoffStyle,
    text_cache: Option<&ChartRenderCache>,
) {
    let x0 = f32::from(rect.origin.x);
    let y0 = f32::from(rect.origin.y);
    let w = f32::from(rect.size.width);
    let h = f32::from(rect.size.height);
    let max_x = x0 + w;
    let fs = style.small_font_size.max(9.0);
    let ty = y0 + (h - fs * 1.25) * 0.5;

    let be_text = if summary.breakevens.is_empty() {
        "—".to_owned()
    } else {
        summary
            .breakevens
            .iter()
            .take(3)
            .map(|&b| format_price(b, style))
            .collect::<Vec<_>>()
            .join(" / ")
    };
    let pop_text = summary
        .probability_of_profit
        .map_or_else(|| "—".to_owned(), |p| format!("{:.1}%", p * 100.0));

    let max_profit_color = match summary.max_profit {
        PayoffLimit::Unlimited => style.profit_color,
        PayoffLimit::Finite(v) if v >= 0.0 => style.profit_color,
        PayoffLimit::Finite(_) => style.loss_color,
    };
    let max_loss_color = match summary.max_loss {
        PayoffLimit::Unlimited => style.loss_color,
        PayoffLimit::Finite(v) if v < 0.0 => style.loss_color,
        PayoffLimit::Finite(_) => style.profit_color,
    };

    let mut items: Vec<(&str, String, Color)> = vec![
        (
            "Max Profit",
            format_limit(summary.max_profit, style),
            max_profit_color,
        ),
        (
            "Max Loss",
            format_limit(summary.max_loss, style),
            max_loss_color,
        ),
        ("BE", be_text, style.breakeven_color),
        ("PoP", pop_text, style.text),
    ];
    if let Some(g) = summary.spot_greeks {
        items.push(("Δ", format!("{:+.2}", g.delta), style.text));
        items.push(("Γ", format!("{:+.3}", g.gamma), style.text));
        items.push(("Θ", format!("{:+.2}/d", g.theta), style.text));
        items.push(("ν", format!("{:+.2}", g.vega), style.text));
        items.push(("ρ", format!("{:+.2}", g.rho), style.text));
    }

    window.with_content_mask(Some(ContentMask { bounds: rect }), |window| {
        let mut x = x0;
        for (idx, (label, val, val_color)) in items.iter().enumerate() {
            let lbl_text = format!("{label} ");
            let lbl_shaped = shape_text(
                window,
                &lbl_text,
                fs,
                color_to_hsla(style.muted_text),
                FontWeight::NORMAL,
                &style.font_family,
                text_cache,
            );
            let val_shaped = shape_text(
                window,
                val,
                fs,
                color_to_hsla(*val_color),
                FontWeight::SEMIBOLD,
                &style.font_family,
                text_cache,
            );
            let total_item_w = f32::from(lbl_shaped.width) + f32::from(val_shaped.width);
            if x + total_item_w > max_x && idx > 0 {
                break;
            }
            let _ = lbl_shaped.paint(
                point(px(x), px(ty)),
                px(fs * 1.25),
                TextAlign::Left,
                None,
                window,
                cx,
            );
            let vx = x + f32::from(lbl_shaped.width);
            let _ = val_shaped.paint(
                point(px(vx), px(ty)),
                px(fs * 1.25),
                TextAlign::Left,
                None,
                window,
                cx,
            );
            x = vx + f32::from(val_shaped.width) + 14.0;
        }
        let divider = make_line(style.grid, 1.0, LinePattern::Solid);
        paint_horizontal_line(
            window,
            f64::from(x0),
            f64::from(max_x),
            f64::from(y0 + h - 0.5),
            &divider,
        );
    });
}

fn build_legend_entries(
    style: &OptionPayoffStyle,
    show_expiration: bool,
    theo_label: Option<&str>,
    show_theoretical: bool,
    custom_curves: &[PayoffCurve],
) -> Vec<(String, LineStyle, bool)> {
    let mut entries: Vec<(String, LineStyle, bool)> = Vec::with_capacity(custom_curves.len() + 2);
    if style.plot_metric == PayoffPlotMetric::Pnl {
        entries.push((
            EXPIRATION_LABEL.to_owned(),
            style.expiration_line,
            show_expiration,
        ));
        if let Some(lbl) = theo_label {
            entries.push((lbl.to_owned(), style.theoretical_line, show_theoretical));
        }
        for curve in custom_curves {
            entries.push((curve.label.clone(), curve.line, curve.visible));
        }
    } else {
        let mut line = style.theoretical_line;
        line.pattern = LinePattern::Solid;
        let lbl = match theo_label {
            Some(t_lbl) => format!("{} · {t_lbl}", style.plot_metric.label()),
            None => style.plot_metric.label().to_owned(),
        };
        entries.push((lbl, line, true));
    }
    entries
}

#[allow(clippy::too_many_arguments)]
fn compute_legend_hits(
    window: &mut Window,
    rect: Bounds<Pixels>,
    style: &OptionPayoffStyle,
    show_expiration: bool,
    theo_label: Option<&str>,
    show_theoretical: bool,
    custom_curves: &[PayoffCurve],
    text_cache: Option<&ChartRenderCache>,
) -> Vec<PayoffLegendHit> {
    let mut hits = Vec::new();
    let entries = build_legend_entries(
        style,
        show_expiration,
        theo_label,
        show_theoretical,
        custom_curves,
    );
    let mut x = f32::from(rect.origin.x);
    let y = f32::from(rect.origin.y);
    let max_x = x + f32::from(rect.size.width);
    let h = f32::from(rect.size.height);
    let fs = style.small_font_size.max(9.0);

    for (label, _line, visible) in entries {
        let fg = if visible {
            style.text
        } else {
            style.muted_text.with_alpha(120)
        };
        let shaped = shape_text(
            window,
            &label,
            fs,
            color_to_hsla(fg),
            FontWeight::MEDIUM,
            &style.font_family,
            text_cache,
        );
        let chip_w = 22.0 + f32::from(shaped.width) + 8.0;
        if x + chip_w > max_x && !hits.is_empty() {
            break;
        }
        let clamped_w = chip_w.min((max_x - x).max(0.0));
        if clamped_w <= 2.0 {
            break;
        }
        let chip = Bounds::new(point(px(x), px(y + 2.0)), size(px(clamped_w), px(h - 4.0)));
        hits.push(PayoffLegendHit {
            label,
            bounds: chip,
        });
        x += clamped_w + 6.0;
    }
    hits
}

#[allow(clippy::too_many_arguments)]
fn paint_legend_bar(
    window: &mut Window,
    cx: &mut App,
    rect: Bounds<Pixels>,
    style: &OptionPayoffStyle,
    show_expiration: bool,
    theo_label: Option<&str>,
    show_theoretical: bool,
    custom_curves: &[PayoffCurve],
    text_cache: Option<&ChartRenderCache>,
) {
    let entries = build_legend_entries(
        style,
        show_expiration,
        theo_label,
        show_theoretical,
        custom_curves,
    );
    let mut painted = 0usize;

    window.with_content_mask(Some(ContentMask { bounds: rect }), |window| {
        let mut x = f32::from(rect.origin.x);
        let y = f32::from(rect.origin.y);
        let max_x = x + f32::from(rect.size.width);
        let h = f32::from(rect.size.height);
        let fs = style.small_font_size.max(9.0);

        for (label, line, visible) in entries {
            let fg = if visible {
                style.text
            } else {
                style.muted_text.with_alpha(120)
            };
            let swatch_color = if visible {
                line.color
            } else {
                line.color.with_alpha(80)
            };
            let shaped = shape_text(
                window,
                &label,
                fs,
                color_to_hsla(fg),
                FontWeight::MEDIUM,
                &style.font_family,
                text_cache,
            );
            let chip_w = 22.0 + f32::from(shaped.width) + 8.0;
            if x + chip_w > max_x && painted > 0 {
                break;
            }
            let clamped_w = chip_w.min((max_x - x).max(0.0));
            if clamped_w <= 2.0 {
                break;
            }
            let chip = Bounds::new(point(px(x), px(y + 2.0)), size(px(clamped_w), px(h - 4.0)));
            let chip_bg = if visible {
                style.background.with_alpha(0)
            } else {
                style.grid.with_alpha(64)
            };
            window.paint_quad(
                fill(chip, color_to_hsla(chip_bg))
                    .corner_radii(Corners::all(px(4.0)))
                    .border_color(color_to_hsla(style.grid.with_alpha(if visible {
                        150
                    } else {
                        70
                    })))
                    .border_widths(Edges::all(px(1.0))),
            );
            let mut swatch = line;
            swatch.color = swatch_color;
            swatch.width = 2.0;
            paint_horizontal_line(
                window,
                f64::from(x + 6.0),
                f64::from(x + 18.0),
                f64::from(y + h * 0.5),
                &swatch,
            );
            let ty = y + (h - fs * 1.25) * 0.5;
            let _ = shaped.paint(
                point(px(x + 22.0), px(ty)),
                px(fs * 1.25),
                TextAlign::Left,
                None,
                window,
                cx,
            );
            painted += 1;
            x += clamped_w + 6.0;
        }
    });
}

/// Resolves horizontal breakeven badge positions with greedy left-to-right
/// collision avoidance inside `[x0, x1]`.
fn layout_breakeven_pills(raw: &[(f32, String, f32)], x0: f32, x1: f32) -> Vec<(f32, String, f32)> {
    let mut placed: Vec<(f32, String, f32)> = Vec::with_capacity(raw.len());
    let gap = 4.0_f32;
    for (desired_cx, text, width) in raw {
        let half = width * 0.5;
        let min_cx = x0 + half + 2.0;
        let max_cx = (x1 - half - 2.0).max(min_cx);
        let mut cx = desired_cx.clamp(min_cx, max_cx);
        if let Some(&(prev_cx, _, prev_w)) = placed.last() {
            let min_allowed = prev_cx + prev_w * 0.5 + gap + half;
            if cx < min_allowed {
                cx = min_allowed.min(max_cx);
            }
        }
        placed.push((cx, text.clone(), *width));
    }
    // Second pass backwards in case the rightmost pill hit the right boundary.
    if placed.len() >= 2 {
        for i in (0..placed.len() - 1).rev() {
            let right_left_edge = placed[i + 1].0 - placed[i + 1].2 * 0.5 - gap;
            let half = placed[i].2 * 0.5;
            let min_cx = x0 + half + 2.0;
            if placed[i].0 + half > right_left_edge {
                placed[i].0 = (right_left_edge - half).max(min_cx);
            }
        }
    }
    placed
}

pub(super) fn build_hover_info(
    legs: &[PayoffLeg],
    params: &PayoffEvalParams,
    custom_curves: &[PayoffCurve],
    prepared: &PayoffPreparedFrame,
    _show_expiration: bool,
    show_theoretical: bool,
    price: f64,
) -> PayoffHoverInfo {
    let p = price.max(0.0);
    let pct_from_spot = if params.spot.is_finite() && params.spot > 0.0 {
        (p - params.spot) / params.spot
    } else {
        0.0
    };
    let expiration_pnl = expiration_pnl_at(legs, p, params.fee_offset);
    let mut curve_pnls = Vec::with_capacity(custom_curves.len() + 1);
    if show_theoretical
        && let Some(ref lbl) = prepared.theo_label
        && let Some(val) = interpolate_polyline(&prepared.theo_points, p, true)
    {
        curve_pnls.push((lbl.clone(), val));
    }
    for curve in custom_curves {
        if curve.visible
            && let Some(val) = interpolate_polyline(&curve.points, p, false)
        {
            curve_pnls.push((curve.label.clone(), val));
        }
    }
    let greeks = interpolate_greeks(&prepared.theo_points, &prepared.theo_greeks, p);

    PayoffHoverInfo {
        underlying_price: p,
        pct_from_spot,
        expiration_pnl,
        curve_pnls,
        greeks,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn ensure_payoff_frame(
    legs: &[PayoffLeg],
    params: &PayoffEvalParams,
    custom_curves: &[PayoffCurve],
    style: &OptionPayoffStyle,
    view_range: Option<(f64, f64)>,
    show_expiration: bool,
    show_theoretical: bool,
    precomputed_summary: Option<&PayoffSummary>,
    cache_ref: PayoffCacheRef<'_>,
    text_cache: Option<&ChartRenderCache>,
    #[cfg(test)] rebuild_counter: Option<&std::cell::Cell<usize>>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
) -> (Option<PayoffLayout>, Vec<PayoffLegendHit>) {
    if style.validate().is_err()
        || params.validate().is_err()
        || legs.iter().any(|leg| leg.validate().is_err())
    {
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
        || bw <= 2.0
        || bh <= 2.0
    {
        *cache_ref.cache.borrow_mut() = None;
        return (None, Vec::new());
    }

    let key = PayoffRenderCacheKey {
        data_revision: cache_ref.data_revision,
        style_revision: cache_ref.style_revision,
        view_range_key: cache_ref.view_range_key,
        visibility_key: Rc::clone(&cache_ref.visibility_key),
        bounds_key: bounds_cache_key(bounds),
    };
    let is_hit = cache_ref
        .cache
        .borrow()
        .as_ref()
        .is_some_and(|entry| entry.key == key);
    if !is_hit {
        #[cfg(test)]
        if let Some(counter) = rebuild_counter {
            counter.set(counter.get() + 1);
        }
        let frame = prepare_payoff_frame(
            legs,
            params,
            custom_curves,
            style,
            view_range,
            show_expiration,
            show_theoretical,
            precomputed_summary,
            bounds,
            text_cache,
            window,
        );
        *cache_ref.cache.borrow_mut() = Some(PayoffRenderCache { key, frame });
    }
    let borrow = cache_ref.cache.borrow();
    let entry = borrow.as_ref().expect("cache populated above");
    (entry.frame.layout, entry.frame.legend_hits.clone())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_option_payoff_from_cache(
    params: &PayoffEvalParams,
    custom_curves: &[PayoffCurve],
    reference_lines: &[PayoffReferenceLine],
    style: &OptionPayoffStyle,
    show_expiration: bool,
    show_theoretical: bool,
    hover: Option<&PayoffHoverInfo>,
    cache: &std::cell::RefCell<Option<PayoffRenderCache>>,
    text_cache: Option<&ChartRenderCache>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let borrow = cache.borrow();
    let Some(entry) = borrow.as_ref() else {
        return;
    };
    paint_prepared(
        params,
        custom_curves,
        reference_lines,
        style,
        show_expiration,
        show_theoretical,
        hover,
        &entry.frame,
        bounds,
        text_cache,
        window,
        cx,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_option_payoff_cached(
    legs: &[PayoffLeg],
    params: &PayoffEvalParams,
    custom_curves: &[PayoffCurve],
    reference_lines: &[PayoffReferenceLine],
    style: &OptionPayoffStyle,
    view_range: Option<(f64, f64)>,
    show_expiration: bool,
    show_theoretical: bool,
    hover: Option<&PayoffHoverInfo>,
    precomputed_summary: Option<&PayoffSummary>,
    render_cache: Option<PayoffCacheRef<'_>>,
    text_cache: Option<&ChartRenderCache>,
    #[cfg(test)] rebuild_counter: Option<&std::cell::Cell<usize>>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    if let Some(cache_ref) = render_cache {
        let cache = cache_ref.cache;
        let _ = ensure_payoff_frame(
            legs,
            params,
            custom_curves,
            style,
            view_range,
            show_expiration,
            show_theoretical,
            precomputed_summary,
            cache_ref,
            text_cache,
            #[cfg(test)]
            rebuild_counter,
            bounds,
            window,
        );
        paint_option_payoff_from_cache(
            params,
            custom_curves,
            reference_lines,
            style,
            show_expiration,
            show_theoretical,
            hover,
            cache,
            text_cache,
            bounds,
            window,
            cx,
        );
        return;
    }

    // Validate style, params, and legs FIRST so invalid inputs paint zero quads
    // (not even background), matching stateless `paint_option_payoff`.
    if style.validate().is_err()
        || params.validate().is_err()
        || legs.iter().any(|leg| leg.validate().is_err())
    {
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
        || bw <= 2.0
        || bh <= 2.0
    {
        return;
    }

    let frame = prepare_payoff_frame(
        legs,
        params,
        custom_curves,
        style,
        view_range,
        show_expiration,
        show_theoretical,
        precomputed_summary,
        bounds,
        text_cache,
        window,
    );
    paint_prepared(
        params,
        custom_curves,
        reference_lines,
        style,
        show_expiration,
        show_theoretical,
        hover,
        &frame,
        bounds,
        text_cache,
        window,
        cx,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_prepared(
    params: &PayoffEvalParams,
    custom_curves: &[PayoffCurve],
    reference_lines: &[PayoffReferenceLine],
    style: &OptionPayoffStyle,
    show_expiration: bool,
    show_theoretical: bool,
    hover: Option<&PayoffHoverInfo>,
    prepared: &PayoffPreparedFrame,
    bounds: Bounds<Pixels>,
    text_cache: Option<&ChartRenderCache>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(layout) = prepared.layout else {
        return;
    };

    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        window.paint_quad(fill(bounds, color_to_hsla(style.background)));

        if let (Some(summary_rect), Some(summary)) =
            (layout.summary_rect, prepared.summary.as_ref())
        {
            paint_summary_bar(window, cx, summary_rect, summary, style, text_cache);
        }

        if let Some(legend_rect) = layout.legend_rect {
            paint_legend_bar(
                window,
                cx,
                legend_rect,
                style,
                show_expiration,
                prepared.theo_label.as_deref(),
                show_theoretical,
                custom_curves,
                text_cache,
            );
        }

        let px0 = layout.plot_x0();
        let py0 = layout.plot_y0();
        let pw = layout.plot_w();
        let ph = layout.plot_h();
        let x_ticks = nice_axis_ticks(layout.x_min, layout.x_max, 7);
        let y_ticks = nice_axis_ticks(layout.y_min, layout.y_max, 6);
        let grid_line = make_line(style.grid, 1.0, LinePattern::Solid);
        let zero_line = make_line(
            style.zero_line,
            1.0,
            LinePattern::Dashed {
                dash: 4.0,
                gap: 3.0,
            },
        );

        window.with_content_mask(
            Some(ContentMask {
                bounds: layout.plot,
            }),
            |window| {
                // Expected move bands (±2σ outer, ±1σ inner).
                if style.show_expected_move
                    && let Some(ref summary) = prepared.summary
                {
                    let paint_band = |window: &mut Window, lo: f64, hi: f64, color: Color| {
                        let bl = layout.map_x(lo).clamp(px0, px0 + pw);
                        let br = layout.map_x(hi).clamp(px0, px0 + pw);
                        if br > bl + 0.5 {
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(px(bl as f32), px(py0 as f32)),
                                    size(px((br - bl) as f32), px(ph as f32)),
                                ),
                                color_to_hsla(color),
                            ));
                        }
                    };
                    if let Some((lo2, hi2)) = summary.expected_move_2sd {
                        paint_band(window, lo2, hi2, style.sigma2_fill);
                    }
                    if let Some((lo1, hi1)) = summary.expected_move_1sd {
                        paint_band(window, lo1, hi1, style.sigma1_fill);
                        if pw >= 260.0 && ph >= 90.0 {
                            let lbl_color = color_to_hsla(style.muted_text.with_alpha(180));
                            let fs = (style.small_font_size - 1.0).max(8.5);
                            let lx = layout.map_x(lo1) as f32;
                            let hx = layout.map_x(hi1) as f32;
                            if lx > px0 as f32 + 12.0 && lx < (px0 + pw) as f32 - 20.0 {
                                paint_text(
                                    window,
                                    cx,
                                    "-1σ",
                                    (lx + 3.0, py0 as f32 + 4.0),
                                    TextAlign::Left,
                                    None,
                                    fs,
                                    lbl_color,
                                    FontWeight::NORMAL,
                                    &style.font_family,
                                    text_cache,
                                );
                            }
                            if hx > px0 as f32 + 20.0 && hx < (px0 + pw) as f32 - 12.0 {
                                paint_text(
                                    window,
                                    cx,
                                    "+1σ",
                                    (hx - 21.0, py0 as f32 + 4.0),
                                    TextAlign::Left,
                                    None,
                                    fs,
                                    lbl_color,
                                    FontWeight::NORMAL,
                                    &style.font_family,
                                    text_cache,
                                );
                            }
                        }
                    }
                }

                // Grid lines.
                if style.show_grid {
                    for &tx in &x_ticks {
                        paint_vertical_line(window, layout.map_x(tx), py0, py0 + ph, &grid_line);
                    }
                    for &ty in &y_ticks {
                        paint_horizontal_line(window, px0, px0 + pw, layout.map_y(ty), &grid_line);
                    }
                }

                // Reference lines.
                for rline in reference_lines {
                    if rline.price.is_finite()
                        && rline.price >= layout.x_min
                        && rline.price <= layout.x_max
                        && rline.line.validate().is_ok()
                    {
                        let rx = layout.map_x(rline.price);
                        paint_vertical_line(window, rx, py0, py0 + ph, &rline.line);
                        if !rline.label.is_empty() {
                            paint_pill_badge(
                                window,
                                cx,
                                &rline.label,
                                rx as f32,
                                py0 as f32 + 4.0,
                                layout.plot,
                                style.tooltip_background,
                                rline.line.color,
                                rline.line.color,
                                (style.small_font_size - 1.0).max(8.5),
                                &style.font_family,
                                text_cache,
                            );
                        }
                    }
                }

                // Dashed zero line.
                if layout.y_min <= 0.0 && layout.y_max >= 0.0 {
                    paint_horizontal_line(window, px0, px0 + pw, layout.map_y(0.0), &zero_line);
                }

                // Optional strike markers along bottom edge.
                if style.show_strikes {
                    let tick_line =
                        make_line(style.muted_text.with_alpha(150), 1.0, LinePattern::Solid);
                    for &strike in &prepared.strikes {
                        let sx = layout.map_x(strike);
                        paint_vertical_line(window, sx, py0 + ph - 6.0, py0 + ph, &tick_line);
                    }
                }

                if style.plot_metric == PayoffPlotMetric::Pnl {
                    // Zero-crossing split gradient fill and expiration curve stroke.
                    if show_expiration {
                        paint_zero_split_fill(
                            window,
                            &prepared.exp_vertices,
                            &layout,
                            style.profit_color,
                            style.loss_color,
                            style.profit_fill_alpha,
                            style.loss_fill_alpha,
                        );
                        paint_polyline(
                            window,
                            &prepared.exp_vertices,
                            &style.expiration_line,
                            &layout,
                        );
                    }

                    // Built-in BSM theoretical curve.
                    if show_theoretical
                        && prepared.theo_label.is_some()
                        && !prepared.theo_points.is_empty()
                    {
                        paint_polyline(
                            window,
                            &prepared.theo_points,
                            &style.theoretical_line,
                            &layout,
                        );
                    }

                    // Visible custom host-injected curves.
                    for curve in custom_curves {
                        if curve.visible
                            && !curve.points.is_empty()
                            && curve.line.validate().is_ok()
                        {
                            paint_polyline(window, &curve.points, &curve.line, &layout);
                        }
                    }
                } else if !prepared.metric_points.is_empty() {
                    paint_zero_split_fill(
                        window,
                        &prepared.metric_points,
                        &layout,
                        style.profit_color,
                        style.loss_color,
                        style.profit_fill_alpha,
                        style.loss_fill_alpha,
                    );
                    let mut metric_line = style.theoretical_line;
                    metric_line.pattern = LinePattern::Solid;
                    metric_line.width = style.expiration_line.width.max(1.8);
                    paint_polyline(window, &prepared.metric_points, &metric_line, &layout);
                }

                // Spot vertical line and top pill badge.
                if params.spot.is_finite()
                    && params.spot >= layout.x_min
                    && params.spot <= layout.x_max
                {
                    let sx = layout.map_x(params.spot);
                    paint_vertical_line(window, sx, py0, py0 + ph, &style.spot_line);
                    let spot_lbl = format!("Spot {}", format_price(params.spot, style));
                    paint_pill_badge(
                        window,
                        cx,
                        &spot_lbl,
                        sx as f32,
                        py0 as f32 + 4.0,
                        layout.plot,
                        style.tooltip_background,
                        style.spot_line.color,
                        style.text,
                        (style.small_font_size - 0.5).max(9.0),
                        &style.font_family,
                        text_cache,
                    );
                }

                // Breakeven dots and bottom pill badges with horizontal collision avoidance.
                if style.plot_metric == PayoffPlotMetric::Pnl
                    && style.show_breakevens
                    && let Some(ref summary) = prepared.summary
                {
                    let zero_y = layout.map_y(0.0);
                    let pill_fs = (style.small_font_size - 0.5).max(9.0);
                    let mut raw_pills: Vec<(f32, String, f32)> = Vec::new();
                    for &be in &summary.breakevens {
                        if be < layout.x_min || be > layout.x_max {
                            continue;
                        }
                        let bx = layout.map_x(be);
                        paint_dot(
                            window,
                            bx,
                            zero_y,
                            4.0,
                            style.breakeven_color,
                            style.background,
                            1.5,
                        );
                        let lbl = format!("BE {}", format_price(be, style));
                        let shaped = shape_text(
                            window,
                            &lbl,
                            pill_fs,
                            color_to_hsla(style.breakeven_color),
                            FontWeight::MEDIUM,
                            &style.font_family,
                            text_cache,
                        );
                        let pill_w = f32::from(shaped.width) + 12.0;
                        raw_pills.push((bx as f32, lbl, pill_w));
                    }
                    let placed = layout_breakeven_pills(&raw_pills, px0 as f32, (px0 + pw) as f32);
                    let pill_top =
                        ((py0 + ph) as f32 - (pill_fs * 1.3).ceil() - 10.0).max(py0 as f32 + 2.0);
                    for (cx_pos, lbl, _) in placed {
                        paint_pill_badge(
                            window,
                            cx,
                            &lbl,
                            cx_pos,
                            pill_top,
                            layout.plot,
                            style.tooltip_background,
                            style.breakeven_color.with_alpha(180),
                            style.breakeven_color,
                            pill_fs,
                            &style.font_family,
                            text_cache,
                        );
                    }
                }

                // Hover crosshair and curve dots.
                if let Some(h) = hover
                    && h.underlying_price >= layout.x_min
                    && h.underlying_price <= layout.x_max
                {
                    let hx = layout.map_x(h.underlying_price);
                    let cross = make_line(
                        style.muted_text.with_alpha(170),
                        1.0,
                        LinePattern::Dashed {
                            dash: 3.0,
                            gap: 3.0,
                        },
                    );
                    paint_vertical_line(window, hx, py0, py0 + ph, &cross);

                    if style.plot_metric == PayoffPlotMetric::Pnl {
                        if show_expiration {
                            let ey = layout.map_y(h.expiration_pnl);
                            let dot_color = if h.expiration_pnl >= 0.0 {
                                style.profit_color
                            } else {
                                style.loss_color
                            };
                            paint_dot(window, hx, ey, 4.0, dot_color, style.background, 1.5);
                        }
                        for (lbl, val) in &h.curve_pnls {
                            let color = if prepared.theo_label.as_deref() == Some(lbl.as_str()) {
                                style.theoretical_line.color
                            } else {
                                custom_curves
                                    .iter()
                                    .find(|c| c.label == *lbl)
                                    .map_or(style.text, |c| c.line.color)
                            };
                            paint_dot(
                                window,
                                hx,
                                layout.map_y(*val),
                                3.5,
                                color,
                                style.background,
                                1.5,
                            );
                        }
                    } else if let Some(val) =
                        h.greeks.and_then(|g| style.plot_metric.extract_greek(g))
                    {
                        let dot_color = if val >= 0.0 {
                            style.profit_color
                        } else {
                            style.loss_color
                        };
                        paint_dot(
                            window,
                            hx,
                            layout.map_y(val),
                            4.0,
                            dot_color,
                            style.background,
                            1.5,
                        );
                    }
                }

                // Crisp plot border.
                paint_horizontal_line(window, px0, px0 + pw, py0 + ph - 0.5, &grid_line);
                paint_vertical_line(window, px0 + pw - 0.5, py0, py0 + ph, &grid_line);
            },
        );

        // Right Y-axis (PnL) labels.
        if layout.y_axis_width > 0.0 {
            let axis_bounds = Bounds::new(
                point(px((px0 + pw) as f32), px(py0 as f32)),
                size(px(layout.y_axis_width as f32), px(ph as f32)),
            );
            let axis_color = color_to_hsla(style.axis_text);
            let min_y = py0 as f32 + 1.0;
            let max_y = ((py0 + ph) as f32 - style.small_font_size * 1.25).max(min_y);
            window.with_content_mask(
                Some(ContentMask {
                    bounds: axis_bounds,
                }),
                |window| {
                    for &tick in &y_ticks {
                        let ly = (layout.map_y(tick) as f32 - style.small_font_size * 0.6)
                            .clamp(min_y, max_y);
                        paint_text(
                            window,
                            cx,
                            &format_y_tick(tick, style),
                            ((px0 + pw + 6.0) as f32, ly),
                            TextAlign::Left,
                            None,
                            style.small_font_size,
                            axis_color,
                            FontWeight::NORMAL,
                            &style.font_family,
                            text_cache,
                        );
                    }
                },
            );
        }

        // Bottom X-axis (underlying price) labels.
        if let Some(x_rect) = layout.x_axis {
            let tx0 = f32::from(x_rect.origin.x) as f64;
            let ty0 = f32::from(x_rect.origin.y) as f64;
            let axis_color = color_to_hsla(style.axis_text);
            window.with_content_mask(Some(ContentMask { bounds: x_rect }), |window| {
                let mut last_right = f32::NEG_INFINITY;
                for &tick in &x_ticks {
                    let lbl = format_price(tick, style);
                    let shaped = shape_text(
                        window,
                        &lbl,
                        style.small_font_size,
                        axis_color,
                        FontWeight::NORMAL,
                        &style.font_family,
                        text_cache,
                    );
                    let lw = f32::from(shaped.width);
                    let min_x = tx0 as f32;
                    let max_x = ((tx0 + pw) as f32 - lw).max(min_x);
                    let lx = (layout.map_x(tick) as f32 - lw * 0.5).clamp(min_x, max_x);
                    if lx > last_right + 10.0 {
                        let _ = shaped.paint(
                            point(px(lx), px(ty0 as f32 + 5.0)),
                            px(style.small_font_size * 1.25),
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                        last_right = lx + lw;
                    }
                }
                if let Some(h) = hover
                    && h.underlying_price >= layout.x_min
                    && h.underlying_price <= layout.x_max
                {
                    let hx = layout.map_x(h.underlying_price) as f32;
                    paint_pill_badge(
                        window,
                        cx,
                        &format_price(h.underlying_price, style),
                        hx,
                        ty0 as f32 + 2.0,
                        x_rect,
                        style.tooltip_background,
                        style.spot_line.color,
                        style.text,
                        (style.small_font_size - 0.5).max(9.0),
                        &style.font_family,
                        text_cache,
                    );
                }
            });
        }

        // Hover tooltip card.
        if let Some(h) = hover
            && h.underlying_price >= layout.x_min
            && h.underlying_price <= layout.x_max
        {
            let mut owned: Vec<(String, Color, FontWeight)> =
                Vec::with_capacity(h.curve_pnls.len() + 4);
            owned.push((
                format!(
                    "Price {} ({})",
                    format_price(h.underlying_price, style),
                    format_signed_pct(h.pct_from_spot, false, 2)
                ),
                style.tooltip_text,
                FontWeight::SEMIBOLD,
            ));
            if style.plot_metric == PayoffPlotMetric::Pnl {
                if show_expiration {
                    let exp_color = if h.expiration_pnl >= 0.0 {
                        style.profit_color
                    } else {
                        style.loss_color
                    };
                    owned.push((
                        format!("Exp P&L: {}", format_pnl(h.expiration_pnl, style)),
                        exp_color,
                        FontWeight::MEDIUM,
                    ));
                }
                for (lbl, val) in &h.curve_pnls {
                    let col = if prepared.theo_label.as_deref() == Some(lbl.as_str()) {
                        style.theoretical_line.color
                    } else {
                        custom_curves
                            .iter()
                            .find(|c| c.label == *lbl)
                            .map_or(style.tooltip_text, |c| c.line.color)
                    };
                    owned.push((
                        format!("{lbl}: {}", format_pnl(*val, style)),
                        col,
                        FontWeight::NORMAL,
                    ));
                }
            } else if let Some(val) = h.greeks.and_then(|g| style.plot_metric.extract_greek(g)) {
                let m_color = if val >= 0.0 {
                    style.profit_color
                } else {
                    style.loss_color
                };
                owned.push((
                    format!(
                        "{}: {}",
                        style.plot_metric.label(),
                        format_greek_value(style.plot_metric, val)
                    ),
                    m_color,
                    FontWeight::MEDIUM,
                ));
                owned.push((
                    format!("Exp P&L: {}", format_pnl(h.expiration_pnl, style)),
                    style.tooltip_muted_text,
                    FontWeight::NORMAL,
                ));
            }
            if let Some(g) = h.greeks {
                owned.push((
                    format!(
                        "Δ {:+.2} · Γ {:+.3} · Θ {:+.2}/d · ν {:+.2} · ρ {:+.2}",
                        g.delta, g.gamma, g.theta, g.vega, g.rho
                    ),
                    style.tooltip_muted_text,
                    FontWeight::NORMAL,
                ));
            }
            let refs: Vec<(&str, Color, FontWeight)> =
                owned.iter().map(|(t, c, w)| (t.as_str(), *c, *w)).collect();
            let hx = layout.map_x(h.underlying_price) as f32;
            let anchor_pnl_y = if style.plot_metric == PayoffPlotMetric::Pnl {
                if show_expiration {
                    layout.map_y(h.expiration_pnl)
                } else if let Some(&(_, first_val)) = h.curve_pnls.first() {
                    layout.map_y(first_val)
                } else {
                    py0 + ph * 0.5
                }
            } else if let Some(val) = h.greeks.and_then(|g| style.plot_metric.extract_greek(g)) {
                layout.map_y(val)
            } else {
                py0 + ph * 0.5
            };
            let hy = anchor_pnl_y.clamp(py0, py0 + ph) as f32;
            paint_tooltip_card(
                window,
                cx,
                hx,
                hy,
                layout.plot,
                &refs,
                style.tooltip_background,
                style.tooltip_border,
                style.small_font_size,
                &style.font_family,
                text_cache,
            );
        }
    });
}

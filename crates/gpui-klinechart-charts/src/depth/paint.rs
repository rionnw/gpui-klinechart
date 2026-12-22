//! Canvas layout, step-curve rendering, mirror hover overlay, and tooltip
//! painting for the order-book market depth chart.

use gpui_kit::{
    App, Bounds, ContentMask, Corners, FontWeight, PathBuilder, Pixels, TextAlign, Window, fill,
    linear_color_stop, linear_gradient, point, px, size,
};
use gpui_klinechart::{Color, LinePattern, LineStyle};

use super::{
    DepthCumulativePoint, DepthCurve, DepthHoverInfo, DepthSide, DepthStyle, DepthValueMode,
};
use crate::render_util::{
    color_to_hsla, format_compact_number, format_signed_pct, nice_axis_ticks,
    paint_horizontal_line, paint_text, paint_tooltip_card, paint_vertical_line, shape_text,
};

const PAD_LEFT: f64 = 12.0;
const PAD_BOTTOM: f64 = 26.0;
const PAD_TOP_WITH_SPREAD: f64 = 34.0;
const PAD_TOP_COMPACT: f64 = 14.0;
const Y_AXIS_MIN_WIDTH: f64 = 52.0;
const Y_AXIS_MAX_WIDTH: f64 = 96.0;
const Y_HEADROOM_FACTOR: f64 = 1.12;
const MIN_PLOT_DIM: f64 = 8.0;

#[derive(Debug, Clone, Copy)]
pub(super) struct DepthLayout {
    pub(super) container: Bounds<Pixels>,
    pub(super) plot_left: f64,
    pub(super) plot_top: f64,
    pub(super) plot_right: f64,
    pub(super) plot_bottom: f64,
    pub(super) x_min: f64,
    pub(super) x_max: f64,
    pub(super) y_max: f64,
    pub(super) x_axis_decimals: usize,
    pub(super) price_decimals: usize,
}

impl DepthLayout {
    pub(super) fn compute(
        curve: &DepthCurve,
        style: &DepthStyle,
        bounds: Bounds<Pixels>,
        window: &mut Window,
    ) -> Option<Self> {
        let ox = f32::from(bounds.origin.x) as f64;
        let oy = f32::from(bounds.origin.y) as f64;
        let cw = f32::from(bounds.size.width) as f64;
        let ch = f32::from(bounds.size.height) as f64;
        if !ox.is_finite()
            || !oy.is_finite()
            || !cw.is_finite()
            || !ch.is_finite()
            || cw <= 0.0
            || ch <= 0.0
        {
            return None;
        }

        let (x_min, x_max) = resolve_price_domain(curve)?;
        let y_max = if curve.max_cumulative.is_finite() && curve.max_cumulative > 0.0 {
            curve.max_cumulative * Y_HEADROOM_FACTOR
        } else {
            1.0
        };

        let y_axis_w = estimate_y_axis_width(y_max, style, window);
        let fs = style.label_font_size as f64;
        let pad_bottom = (fs * 1.25 + 12.0).max(PAD_BOTTOM);
        let spread_fs = (style.label_font_size - 0.5).max(9.5);
        let spread_badge_h = (spread_fs * 1.7).ceil() as f64;
        let pad_top = if style.show_spread && curve.spread.is_some() {
            (spread_badge_h + 14.0).max(PAD_TOP_WITH_SPREAD)
        } else {
            PAD_TOP_COMPACT
        };

        let plot_left = ox + PAD_LEFT;
        let plot_top = oy + pad_top;
        let plot_right = ox + cw - y_axis_w;
        let plot_bottom = oy + ch - pad_bottom;
        if plot_right - plot_left < MIN_PLOT_DIM || plot_bottom - plot_top < MIN_PLOT_DIM {
            return None;
        }

        let span = x_max - x_min;
        let x_ticks = nice_axis_ticks(x_min, x_max, 7);
        let step = if x_ticks.len() >= 2 {
            (x_ticks[1] - x_ticks[0]).abs()
        } else {
            span * 0.2
        };
        let x_axis_decimals = infer_price_decimals(step);
        let price_decimals = infer_price_decimals(span / 40.0).max(x_axis_decimals);

        Some(Self {
            container: bounds,
            plot_left,
            plot_top,
            plot_right,
            plot_bottom,
            x_min,
            x_max,
            y_max,
            x_axis_decimals,
            price_decimals,
        })
    }

    #[inline]
    pub(super) fn map_x(&self, price: f64) -> f64 {
        let span = self.x_max - self.x_min;
        if !span.is_finite() || span <= 0.0 {
            return (self.plot_left + self.plot_right) * 0.5;
        }
        let t = (price - self.x_min) / span;
        self.plot_left + t * (self.plot_right - self.plot_left)
    }

    #[inline]
    pub(super) fn map_y(&self, value: f64) -> f64 {
        if !self.y_max.is_finite() || self.y_max <= 0.0 {
            return self.plot_bottom;
        }
        let t = (value / self.y_max).clamp(0.0, 1.0);
        self.plot_bottom - t * (self.plot_bottom - self.plot_top)
    }

    #[inline]
    pub(super) fn unmap_x(&self, abs_x: f64) -> f64 {
        let w = self.plot_right - self.plot_left;
        if !w.is_finite() || w <= 0.0 {
            return self.x_min + (self.x_max - self.x_min) * 0.5;
        }
        let t = ((abs_x - self.plot_left) / w).clamp(0.0, 1.0);
        self.x_min + t * (self.x_max - self.x_min)
    }

    #[inline]
    pub(super) fn contains_plot(&self, abs_x: f32, abs_y: f32) -> bool {
        let x = f64::from(abs_x);
        let y = f64::from(abs_y);
        x.is_finite()
            && y.is_finite()
            && x >= self.plot_left
            && x <= self.plot_right
            && y >= self.plot_top
            && y <= self.plot_bottom
    }

    pub(super) fn resolve_hover(
        &self,
        curve: &DepthCurve,
        mirror_hover: bool,
        abs_x: f32,
        abs_y: f32,
    ) -> Option<DepthHoverInfo> {
        if curve.bids.is_empty() && curve.asks.is_empty() {
            return None;
        }
        let cursor_price = self.unmap_x(f64::from(abs_x));
        if !cursor_price.is_finite() {
            return None;
        }

        let side = match (
            curve.bids.is_empty(),
            curve.asks.is_empty(),
            curve.mid_price,
        ) {
            (false, true, _) => DepthSide::Bid,
            (true, false, _) => DepthSide::Ask,
            (false, false, Some(mid)) if cursor_price <= mid => DepthSide::Bid,
            (false, false, Some(_)) => DepthSide::Ask,
            _ => DepthSide::Bid,
        };

        let (effective_price, active_point) = match side {
            DepthSide::Bid => lookup_bid_point(&curve.bids, cursor_price)?,
            DepthSide::Ask => lookup_ask_point(&curve.asks, cursor_price)?,
        };

        let delta_pct = curve
            .mid_price
            .filter(|&m| m.is_finite() && m > 0.0)
            .map(|m| (effective_price - m) / m * 100.0)
            .filter(|d| d.is_finite());

        let (mirror_price, mirror_cumulative) = if mirror_hover
            && let Some(mid) = curve.mid_price
            && mid.is_finite()
        {
            let raw_mirror = mid + (mid - effective_price);
            if raw_mirror.is_finite() {
                match side {
                    DepthSide::Bid => lookup_ask_point(&curve.asks, raw_mirror)
                        .map(|(mp, pt)| (Some(mp), Some(pt.cumulative_value)))
                        .unwrap_or((None, None)),
                    DepthSide::Ask => lookup_bid_point(&curve.bids, raw_mirror)
                        .map(|(mp, pt)| (Some(mp), Some(pt.cumulative_value)))
                        .unwrap_or((None, None)),
                }
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };

        let cx_local = abs_x - f32::from(self.container.origin.x);
        let cy_local = abs_y - f32::from(self.container.origin.y);

        Some(DepthHoverInfo {
            side,
            price: effective_price,
            delta_pct,
            cumulative_quantity: active_point.cumulative_quantity,
            cumulative_notional: active_point.cumulative_notional,
            mirror_price,
            mirror_cumulative,
            cursor_local: (cx_local, cy_local),
        })
    }
}

/// Resolves the horizontal price domain `[x_min, x_max]`.
///
/// Two-sided books center around `mid_price` so `mid_line` bisects the plot
/// and mirrored hover points stay visually equidistant from center.
fn resolve_price_domain(curve: &DepthCurve) -> Option<(f64, f64)> {
    let bid_min = curve.bids.first().map(|p| p.price);
    let bid_max = curve.bids.last().map(|p| p.price);
    let ask_min = curve.asks.first().map(|p| p.price);
    let ask_max = curve.asks.last().map(|p| p.price);

    let (raw_min, raw_max) = match (bid_min, bid_max, ask_min, ask_max) {
        (Some(b0), Some(b1), Some(a0), Some(a1)) => (b0.min(a0), b1.max(a1)),
        (Some(b0), Some(b1), None, None) => (b0, b1),
        (None, None, Some(a0), Some(a1)) => (a0, a1),
        _ => return None,
    };
    if !raw_min.is_finite() || !raw_max.is_finite() {
        return None;
    }

    if let Some(mid) = curve.mid_price
        && mid.is_finite()
        && !curve.bids.is_empty()
        && !curve.asks.is_empty()
    {
        let half = (mid - raw_min).max(raw_max - mid);
        let pad = if half > 0.0 && half.is_finite() {
            if curve.bids.len() <= 1 && curve.asks.len() <= 1 {
                half * 1.15
            } else {
                half * 1.02
            }
        } else {
            (mid.abs() * 0.005).max(0.5)
        };
        let lo = mid - pad;
        let hi = mid + pad;
        if lo.is_finite() && hi.is_finite() && hi > lo && (hi - lo).is_finite() {
            return Some((lo, hi));
        }
    }

    if raw_max > raw_min && (raw_max - raw_min).is_finite() {
        Some((raw_min, raw_max))
    } else {
        let pad = (raw_min.abs() * 0.005).max(0.5);
        let lo = raw_min - pad;
        let hi = raw_max + pad;
        if lo.is_finite() && hi.is_finite() && hi > lo && (hi - lo).is_finite() {
            Some((lo, hi))
        } else {
            None
        }
    }
}

/// Finds the bid depth point active at `price` (cumulative bid liquidity at
/// prices `>= price`). Returns `(snapped_price, point)`.
///
/// Inside the spread (`price > best_bid`), snaps to `best_bid` so hover markers
/// stay anchored to the book edge instead of floating at zero.
fn lookup_bid_point(
    bids: &[DepthCumulativePoint],
    price: f64,
) -> Option<(f64, DepthCumulativePoint)> {
    let best = bids.last()?;
    if price > best.price {
        return Some((best.price, *best));
    }
    let idx = bids.partition_point(|p| p.price < price);
    let pt = bids.get(idx).unwrap_or(best);
    Some((price, *pt))
}

/// Finds the ask depth point active at `price` (cumulative ask liquidity at
/// prices `<= price`). Returns `(snapped_price, point)`.
///
/// Inside the spread (`price < best_ask`), snaps to `best_ask` so hover markers
/// stay anchored to the book edge instead of floating at zero.
fn lookup_ask_point(
    asks: &[DepthCumulativePoint],
    price: f64,
) -> Option<(f64, DepthCumulativePoint)> {
    let best = asks.first()?;
    if price < best.price {
        return Some((best.price, *best));
    }
    let pos = asks.partition_point(|p| p.price <= price);
    let idx = pos.saturating_sub(1);
    let pt = asks.get(idx).unwrap_or(best);
    Some((price, *pt))
}

fn infer_price_decimals(step: f64) -> usize {
    if !step.is_finite() || step <= 0.0 {
        return 2;
    }
    if step >= 10.0 {
        0
    } else if step >= 1.0 {
        1
    } else if step >= 0.1 {
        2
    } else if step >= 0.01 {
        3
    } else if step >= 0.001 {
        4
    } else if step >= 0.0001 {
        5
    } else {
        6
    }
}

pub(super) fn format_fixed_with_commas(value: f64, decimals: usize) -> String {
    if !value.is_finite() {
        return "—".to_owned();
    }
    let raw = format!("{value:.decimals$}");
    let (neg, rest) = match raw.strip_prefix('-') {
        Some(r) => (!r.bytes().all(|b| b == b'0' || b == b'.'), r),
        None => (false, raw.as_str()),
    };
    let (int_part, frac_part) = match rest.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (rest, None),
    };
    let mut out = String::with_capacity(raw.len() + int_part.len() / 3);
    if neg {
        out.push('-');
    }
    for (idx, ch) in int_part.chars().enumerate() {
        if idx > 0 && (int_part.len() - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    if let Some(frac) = frac_part {
        out.push('.');
        out.push_str(frac);
    }
    out
}

fn format_price(value: f64, decimals: usize, style: &DepthStyle) -> String {
    if !value.is_finite() {
        return "—".to_owned();
    }
    if let Some(ref fmt) = style.price_formatter {
        return fmt(value);
    }
    format_fixed_with_commas(value, decimals)
}

fn format_spread(value: f64, style: &DepthStyle) -> String {
    if !value.is_finite() {
        return "—".to_owned();
    }
    if let Some(ref fmt) = style.price_formatter {
        return fmt(value);
    }
    let abs = value.abs();
    let decimals = if abs == 0.0 {
        2
    } else if abs >= 10.0 {
        1
    } else if abs >= 0.01 {
        2
    } else if abs >= 0.0001 {
        4
    } else {
        6
    };
    format_fixed_with_commas(value, decimals)
}

fn format_volume(value: f64, style: &DepthStyle) -> String {
    if !value.is_finite() {
        return "—".to_owned();
    }
    if let Some(ref fmt) = style.volume_formatter {
        return fmt(value);
    }
    format_compact_number(value)
}

fn estimate_y_axis_width(y_max: f64, style: &DepthStyle, window: &mut Window) -> f64 {
    let axis_hsla = color_to_hsla(style.axis_text_color);
    let mut widest = Y_AXIS_MIN_WIDTH;
    let mut measure = |label: &str| {
        let shaped = shape_text(
            window,
            label,
            style.label_font_size,
            axis_hsla,
            FontWeight::NORMAL,
            &style.font_family,
        );
        widest = widest.max(f32::from(shaped.width) as f64 + 16.0);
    };
    for tick in nice_axis_ticks(0.0, y_max, 5) {
        measure(&format_volume(tick, style));
    }
    measure(&format_volume(y_max, style));
    widest.clamp(Y_AXIS_MIN_WIDTH, Y_AXIS_MAX_WIDTH)
}

fn line_style(color: Color, width: f32, pattern: LinePattern) -> LineStyle {
    let mut style = LineStyle::default();
    style.color = color;
    style.width = width;
    style.pattern = pattern;
    style
}

pub(super) fn paint_depth_with_layout(
    curve: &DepthCurve,
    style: &DepthStyle,
    hover: Option<&DepthHoverInfo>,
    layout: Option<&DepthLayout>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let cw = f32::from(bounds.size.width);
    let ch = f32::from(bounds.size.height);
    if !cw.is_finite() || !ch.is_finite() || cw <= 0.0 || ch <= 0.0 {
        return;
    }

    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        window.paint_quad(fill(bounds, color_to_hsla(style.background)));

        if style.validate().is_err() {
            return;
        }
        let Some(layout) = layout else {
            return;
        };

        let y_ticks = nice_axis_ticks(0.0, layout.y_max, 5);
        let x_ticks = nice_axis_ticks(layout.x_min, layout.x_max, 7);

        // 1. Grid lines and axis frames.
        let grid_line = line_style(style.grid_color, 1.0, LinePattern::Solid);
        if style.show_grid {
            for &y_val in &y_ticks {
                let y = layout.map_y(y_val);
                if y >= layout.plot_top && y <= layout.plot_bottom {
                    paint_horizontal_line(
                        window,
                        layout.plot_left,
                        layout.plot_right,
                        y,
                        &grid_line,
                    );
                }
            }
            for &x_val in &x_ticks {
                let x = layout.map_x(x_val);
                if x >= layout.plot_left && x <= layout.plot_right {
                    paint_vertical_line(window, x, layout.plot_top, layout.plot_bottom, &grid_line);
                }
            }
        }
        paint_horizontal_line(
            window,
            layout.plot_left,
            layout.plot_right,
            layout.plot_bottom,
            &grid_line,
        );
        paint_vertical_line(
            window,
            layout.plot_right,
            layout.plot_top,
            layout.plot_bottom,
            &grid_line,
        );

        // 2. Bid and ask step-area fills + strokes, clipped strictly to the plot region.
        let plot_bounds = Bounds::new(
            point(px(layout.plot_left as f32), px(layout.plot_top as f32)),
            size(
                px((layout.plot_right - layout.plot_left) as f32),
                px((layout.plot_bottom - layout.plot_top) as f32),
            ),
        );
        window.with_content_mask(
            Some(ContentMask {
                bounds: plot_bounds,
            }),
            |window| {
                paint_bid_step_area(&curve.bids, layout, style, window);
                paint_ask_step_area(&curve.asks, layout, style, window);

                // 3. Optional mid-price vertical dashed line.
                if style.show_mid_line
                    && let Some(mid) = curve.mid_price
                    && mid.is_finite()
                {
                    let mx = layout.map_x(mid);
                    if mx >= layout.plot_left && mx <= layout.plot_right {
                        let mid_line = line_style(
                            style.mid_line_color,
                            1.0,
                            LinePattern::Dashed {
                                dash: 4.0,
                                gap: 4.0,
                            },
                        );
                        paint_vertical_line(
                            window,
                            mx,
                            layout.plot_top,
                            layout.plot_bottom,
                            &mid_line,
                        );
                    }
                }

                // 4. Hover guide lines and active/mirror dots.
                if let Some(h) = hover {
                    paint_hover_guides(h, curve, layout, style, window);
                }
            },
        );

        // 5. Axis labels.
        paint_axes(layout, &x_ticks, &y_ticks, style, window, cx);

        // 6. Spread pill badge above plot centered on mid line.
        if style.show_spread
            && let Some(spread) = curve.spread
            && spread.is_finite()
        {
            paint_spread_badge(curve, spread, layout, style, window, cx);
        }

        // 7. Edge-clamped hover tooltip card.
        if style.show_tooltip
            && let Some(h) = hover
        {
            paint_depth_tooltip(h, curve.mode, layout, style, window, cx);
        }
    });
}

fn paint_bid_step_area(
    bids: &[DepthCumulativePoint],
    layout: &DepthLayout,
    style: &DepthStyle,
    window: &mut Window,
) {
    if bids.is_empty() {
        return;
    }
    let color = style.palette.up;
    let baseline = layout.plot_bottom;

    // Collect step vertices left-to-right from plot_left down to best_bid at baseline.
    let mut vertices: Vec<(f64, f64)> = Vec::with_capacity(bids.len() * 2 + 2);
    let first_y = layout.map_y(bids[0].cumulative_value);
    vertices.push((layout.plot_left, first_y));
    for (i, pt) in bids.iter().enumerate() {
        let x = layout.map_x(pt.price);
        let y = layout.map_y(pt.cumulative_value);
        vertices.push((x, y));
        let next_y = bids
            .get(i + 1)
            .map_or(baseline, |next| layout.map_y(next.cumulative_value));
        vertices.push((x, next_y));
    }

    paint_step_fill_and_stroke(&vertices, baseline, color, style, window);
}

fn paint_ask_step_area(
    asks: &[DepthCumulativePoint],
    layout: &DepthLayout,
    style: &DepthStyle,
    window: &mut Window,
) {
    if asks.is_empty() {
        return;
    }
    let color = style.palette.down;
    let baseline = layout.plot_bottom;

    // Collect step vertices left-to-right from best_ask at baseline out to plot_right.
    let mut vertices: Vec<(f64, f64)> = Vec::with_capacity(asks.len() * 2 + 2);
    for (i, pt) in asks.iter().enumerate() {
        let x = layout.map_x(pt.price);
        let prev_y = if i == 0 {
            baseline
        } else {
            layout.map_y(asks[i - 1].cumulative_value)
        };
        let y = layout.map_y(pt.cumulative_value);
        vertices.push((x, prev_y));
        vertices.push((x, y));
    }
    let last_y = layout.map_y(asks[asks.len() - 1].cumulative_value);
    vertices.push((layout.plot_right, last_y));

    paint_step_fill_and_stroke(&vertices, baseline, color, style, window);
}

fn paint_step_fill_and_stroke(
    vertices: &[(f64, f64)],
    baseline: f64,
    color: Color,
    style: &DepthStyle,
    window: &mut Window,
) {
    if vertices.len() < 2 {
        return;
    }

    if style.fill_top_alpha > 0 || style.fill_bottom_alpha > 0 {
        let mut fill_builder = PathBuilder::fill();
        fill_builder.move_to(point(px(vertices[0].0 as f32), px(baseline as f32)));
        for &(x, y) in vertices {
            fill_builder.line_to(point(px(x as f32), px(y as f32)));
        }
        fill_builder.line_to(point(
            px(vertices[vertices.len() - 1].0 as f32),
            px(baseline as f32),
        ));
        fill_builder.close();
        if let Ok(path) = fill_builder.build() {
            let gradient = linear_gradient(
                180.0,
                linear_color_stop(color_to_hsla(color.with_alpha(style.fill_top_alpha)), 0.0),
                linear_color_stop(
                    color_to_hsla(color.with_alpha(style.fill_bottom_alpha)),
                    1.0,
                ),
            );
            window.paint_path(path, gradient);
        }
    }

    let mut stroke_builder = PathBuilder::stroke(px(style.line_width));
    stroke_builder.move_to(point(px(vertices[0].0 as f32), px(vertices[0].1 as f32)));
    for &(x, y) in &vertices[1..] {
        stroke_builder.line_to(point(px(x as f32), px(y as f32)));
    }
    if let Ok(path) = stroke_builder.build() {
        window.paint_path(path, color_to_hsla(color));
    }
}

fn paint_hover_guides(
    hover: &DepthHoverInfo,
    curve: &DepthCurve,
    layout: &DepthLayout,
    style: &DepthStyle,
    window: &mut Window,
) {
    let active_color = match hover.side {
        DepthSide::Bid => style.palette.up,
        DepthSide::Ask => style.palette.down,
    };
    let mirror_color = match hover.side {
        DepthSide::Bid => style.palette.down,
        DepthSide::Ask => style.palette.up,
    };
    let active_cum = match curve.mode {
        super::DepthValueMode::Quantity => hover.cumulative_quantity,
        super::DepthValueMode::Notional => hover.cumulative_notional,
    };

    let active_x = layout.map_x(hover.price);
    let active_y = layout.map_y(active_cum);

    let guide = line_style(
        style.crosshair_color.with_alpha(190),
        1.0,
        LinePattern::Dashed {
            dash: 3.0,
            gap: 3.0,
        },
    );
    paint_vertical_line(
        window,
        active_x,
        layout.plot_top,
        layout.plot_bottom,
        &guide,
    );

    let h_guide = line_style(
        style.crosshair_color.with_alpha(110),
        1.0,
        LinePattern::Dashed {
            dash: 3.0,
            gap: 3.0,
        },
    );
    paint_horizontal_line(window, active_x, layout.plot_right, active_y, &h_guide);

    if style.mirror_hover
        && let (Some(mp), Some(mc)) = (hover.mirror_price, hover.mirror_cumulative)
        && mp.is_finite()
        && mc.is_finite()
    {
        let mx = layout.map_x(mp);
        let my = layout.map_y(mc);
        let mirror_guide = line_style(
            style.crosshair_color.with_alpha(130),
            1.0,
            LinePattern::Dashed {
                dash: 3.0,
                gap: 4.0,
            },
        );
        if mx >= layout.plot_left && mx <= layout.plot_right {
            paint_vertical_line(
                window,
                mx,
                layout.plot_top,
                layout.plot_bottom,
                &mirror_guide,
            );
            paint_dot(window, mx, my, 4.0, mirror_color, style.background);
        }
    }

    paint_dot(
        window,
        active_x,
        active_y,
        5.0,
        active_color,
        style.background,
    );
}

fn paint_dot(window: &mut Window, x: f64, y: f64, radius: f32, color: Color, ring_color: Color) {
    let xf = x as f32;
    let yf = y as f32;
    if !xf.is_finite() || !yf.is_finite() {
        return;
    }
    let outer = radius + 2.0;
    window.paint_quad(
        fill(
            Bounds::new(
                point(px(xf - outer), px(yf - outer)),
                size(px(outer * 2.0), px(outer * 2.0)),
            ),
            color_to_hsla(ring_color.with_alpha(230)),
        )
        .corner_radii(Corners::all(px(outer))),
    );
    window.paint_quad(
        fill(
            Bounds::new(
                point(px(xf - radius), px(yf - radius)),
                size(px(radius * 2.0), px(radius * 2.0)),
            ),
            color_to_hsla(color),
        )
        .corner_radii(Corners::all(px(radius))),
    );
}

fn paint_axes(
    layout: &DepthLayout,
    x_ticks: &[f64],
    y_ticks: &[f64],
    style: &DepthStyle,
    window: &mut Window,
    cx: &mut App,
) {
    let text_color = color_to_hsla(style.axis_text_color);
    let fs = style.label_font_size;

    // Right Y-axis ticks.
    let y_axis_w = (f32::from(layout.container.origin.x) + f32::from(layout.container.size.width)
        - layout.plot_right as f32)
        .max(0.0);
    let y_axis_bounds = Bounds::new(
        point(px(layout.plot_right as f32), px(layout.plot_top as f32)),
        size(
            px(y_axis_w),
            px((layout.plot_bottom - layout.plot_top).max(0.0) as f32),
        ),
    );
    window.with_content_mask(
        Some(ContentMask {
            bounds: y_axis_bounds,
        }),
        |window| {
            let min_y = layout.plot_top as f32 + 1.0;
            let max_y = (layout.plot_bottom as f32 - fs * 1.25).max(min_y);
            for &y_val in y_ticks {
                let y = layout.map_y(y_val);
                if y < layout.plot_top - 2.0 || y > layout.plot_bottom + 2.0 {
                    continue;
                }
                let label = format_volume(y_val, style);
                let ly = (y as f32 - fs * 0.65).clamp(min_y, max_y);
                paint_text(
                    window,
                    cx,
                    &label,
                    (layout.plot_right as f32 + 8.0, ly),
                    TextAlign::Left,
                    None,
                    fs,
                    text_color,
                    FontWeight::NORMAL,
                    &style.font_family,
                );
            }
        },
    );

    // Bottom X-axis ticks, skipping labels that would overlap neighbors.
    let mut last_right_edge = f32::NEG_INFINITY;
    let min_gap = 10.0_f32;
    let label_y = layout.plot_bottom as f32 + 6.0;
    for &x_val in x_ticks {
        let x = layout.map_x(x_val) as f32;
        if x < layout.plot_left as f32 || x > layout.plot_right as f32 {
            continue;
        }
        let label = format_price(x_val, layout.x_axis_decimals, style);
        let shaped = shape_text(
            window,
            &label,
            fs,
            text_color,
            FontWeight::NORMAL,
            &style.font_family,
        );
        let w = f32::from(shaped.width);
        let left = (x - w * 0.5).clamp(
            layout.plot_left as f32,
            (layout.plot_right as f32 - w).max(layout.plot_left as f32),
        );
        if left < last_right_edge + min_gap {
            continue;
        }
        let _ = shaped.paint(
            point(px(left), px(label_y)),
            px(fs * 1.25),
            TextAlign::Left,
            None,
            window,
            cx,
        );
        last_right_edge = left + w;
    }
}

fn paint_spread_badge(
    curve: &DepthCurve,
    spread: f64,
    layout: &DepthLayout,
    style: &DepthStyle,
    window: &mut Window,
    cx: &mut App,
) {
    let text = match curve.spread_bps {
        Some(bps) if bps.is_finite() => {
            format!("Spread {} ({bps:.1} bps)", format_spread(spread, style))
        }
        _ => format!("Spread {}", format_spread(spread, style)),
    };
    let text_color = if spread < 0.0 {
        color_to_hsla(style.palette.down)
    } else {
        color_to_hsla(style.spread_text_color)
    };
    let fs = (style.label_font_size - 0.5).max(9.5);
    let shaped = shape_text(
        window,
        &text,
        fs,
        text_color,
        FontWeight::MEDIUM,
        &style.font_family,
    );
    let pad_x = 9.0_f32;
    let badge_w = f32::from(shaped.width) + pad_x * 2.0;
    let badge_h = (fs * 1.7).ceil();
    let center_x = curve
        .mid_price
        .filter(|m| m.is_finite())
        .map_or((layout.plot_left + layout.plot_right) * 0.5, |m| {
            layout.map_x(m)
        }) as f32;
    let left_lim = layout.plot_left as f32 + 4.0;
    let right_lim = (layout.plot_right as f32 - badge_w - 4.0).max(left_lim);
    let bx = (center_x - badge_w * 0.5).clamp(left_lim, right_lim);
    let by = f32::from(layout.container.origin.y) + 7.0;

    let badge_bounds = Bounds::new(point(px(bx), px(by)), size(px(badge_w), px(badge_h)));
    let badge_clip = Bounds::new(
        point(px(layout.plot_left as f32), layout.container.origin.y),
        size(
            px((layout.plot_right - layout.plot_left).max(0.0) as f32),
            px((layout.plot_top - f32::from(layout.container.origin.y) as f64).max(0.0) as f32),
        ),
    );
    window.with_content_mask(Some(ContentMask { bounds: badge_clip }), |window| {
        window.paint_quad(
            fill(badge_bounds, color_to_hsla(style.spread_bg))
                .corner_radii(Corners::all(px(badge_h * 0.5))),
        );
        let _ = shaped.paint(
            point(px(bx + pad_x), px(by + (badge_h - fs * 1.2) * 0.5)),
            px(fs * 1.2),
            TextAlign::Left,
            None,
            window,
            cx,
        );
    });
}

pub(super) fn format_tooltip_metrics(
    hover: &DepthHoverInfo,
    mode: DepthValueMode,
    style: &DepthStyle,
) -> (String, String) {
    match mode {
        DepthValueMode::Quantity => (
            format_volume(hover.cumulative_quantity, style),
            format_compact_number(hover.cumulative_notional),
        ),
        DepthValueMode::Notional => (
            format_compact_number(hover.cumulative_quantity),
            format_volume(hover.cumulative_notional, style),
        ),
    }
}

fn paint_depth_tooltip(
    hover: &DepthHoverInfo,
    mode: DepthValueMode,
    layout: &DepthLayout,
    style: &DepthStyle,
    window: &mut Window,
    cx: &mut App,
) {
    let (side_label, side_color, mirror_label) = match hover.side {
        DepthSide::Bid => ("BID", style.palette.up, "Mirror ASK"),
        DepthSide::Ask => ("ASK", style.palette.down, "Mirror BID"),
    };
    let price_str = format_price(hover.price, layout.price_decimals, style);
    let header = match hover.delta_pct {
        Some(pct) => format!(
            "{side_label}  {price_str}  ({})",
            format_signed_pct(pct, true, 2)
        ),
        None => format!("{side_label}  {price_str}"),
    };
    let (qty_str, notional_str) = format_tooltip_metrics(hover, mode, style);
    let qty_line = format!("Cum Qty: {qty_str}");
    let notional_line = format!("Cum Notional: {notional_str}");
    let mirror_line = if style.mirror_hover
        && let (Some(mp), Some(mc)) = (hover.mirror_price, hover.mirror_cumulative)
    {
        Some(format!(
            "{mirror_label} {}: {}",
            format_price(mp, layout.price_decimals, style),
            format_volume(mc, style)
        ))
    } else {
        None
    };

    let mut lines: Vec<(&str, Color, FontWeight)> = Vec::with_capacity(4);
    lines.push((&header, side_color, FontWeight::SEMIBOLD));
    lines.push((&qty_line, style.spread_text_color, FontWeight::NORMAL));
    lines.push((&notional_line, style.axis_text_color, FontWeight::NORMAL));
    if let Some(ref ml) = mirror_line {
        lines.push((ml, style.axis_text_color, FontWeight::NORMAL));
    }

    let anchor_x = f32::from(layout.container.origin.x) + hover.cursor_local.0;
    let anchor_y = f32::from(layout.container.origin.y) + hover.cursor_local.1;
    paint_tooltip_card(
        window,
        cx,
        anchor_x,
        anchor_y,
        layout.container,
        &lines,
        style.tooltip_bg,
        style.tooltip_border,
        style.label_font_size,
        &style.font_family,
    );
}

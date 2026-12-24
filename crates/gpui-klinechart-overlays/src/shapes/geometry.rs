//! Pure geometry, zero-alloc hit-testing, screen-space `Shift` constraint math,
//! Ramer–Douglas–Peucker freehand simplification, Anchored VWAP computation, and
//! screen bounding-box helpers for [`ShapesPrimitive`](super::ShapesPrimitive).

use std::fmt::{self, Write as _};

use gpui_kit::{Bounds, CursorStyle, Pixels, point, px, size};
use gpui_klinechart::core::BarStore;
use gpui_klinechart::{ChartPointerEvent, PrimitivePaintContext};

use crate::stroke::bounds_contains;

use super::types::{
    ELLIPSE_SEGMENTS, LINE_HIT_TOLERANCE, ShapeAnchor, ShapeEntity, ShapeKind, ShapeStyle,
    VwapPriceSource,
};

/// Tiny fixed-capacity UTF-8 buffer avoiding heap allocations in hot hover hit-tests.
pub(super) struct StackBuf<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackBuf<N> {
    pub(super) const fn new() -> Self {
        Self {
            buf: [0; N],
            len: 0,
        }
    }

    pub(super) fn as_str(&self) -> &str {
        // SAFETY: only valid UTF-8 slices are ever pushed via `fmt::Write`.
        // Use safe conversion to avoid any `unsafe`.
        std::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl<const N: usize> fmt::Write for StackBuf<N> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let bytes = s.as_bytes();
        let avail = N.saturating_sub(self.len);
        if bytes.len() <= avail {
            self.buf[self.len..self.len + bytes.len()].copy_from_slice(bytes);
            self.len += bytes.len();
            Ok(())
        } else {
            // Truncate cleanly on a UTF-8 boundary without failing.
            let mut end = avail;
            while end > 0 && !s.is_char_boundary(end) {
                end -= 1;
            }
            if end > 0 {
                self.buf[self.len..self.len + end].copy_from_slice(&bytes[..end]);
                self.len += end;
            }
            Ok(())
        }
    }
}

pub(super) fn resolved_label_font_size(style: &ShapeStyle, ctx: &PrimitivePaintContext<'_>) -> f32 {
    style
        .label_font_size
        .unwrap_or_else(|| (ctx.style().label_font_size - 1.0).max(9.0))
}

pub(super) fn mid_timestamp(a: i64, b: i64) -> i64 {
    ((i128::from(a) + i128::from(b)) / 2) as i64
}

pub(super) fn channel_midpoint(
    start: ShapeAnchor,
    end: ShapeAnchor,
    offset_price: f64,
) -> ShapeAnchor {
    ShapeAnchor::new(
        mid_timestamp(start.timestamp, end.timestamp),
        0.5 * (start.price + end.price) + offset_price,
    )
}

pub(super) fn parallel_channel_offset(
    start: ShapeAnchor,
    end: ShapeAnchor,
    ts: i64,
    price: f64,
) -> f64 {
    if end.timestamp == start.timestamp {
        return price - start.price;
    }
    let num = (i128::from(ts) - i128::from(start.timestamp)) as f64;
    let den = (i128::from(end.timestamp) - i128::from(start.timestamp)) as f64;
    let t = num / den;
    let base_price = start.price + (end.price - start.price) * t;
    let offset = price - base_price;
    if offset.is_finite() {
        offset
    } else {
        price - start.price
    }
}

pub(super) fn extend_fib_price_bounds(
    anchors: &[f64],
    base_price: f64,
    span: f64,
    levels: &[f64],
) -> Option<(f64, f64)> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for &p in anchors {
        if p.is_finite() {
            lo = lo.min(p);
            hi = hi.max(p);
        }
    }
    if span.is_finite() {
        for &lvl in levels {
            let p = base_price + span * lvl;
            if p.is_finite() {
                lo = lo.min(p);
                hi = hi.max(p);
            }
        }
    }
    (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
}

pub(super) fn fib_extension_right(
    x_start: f64,
    x_end: f64,
    x_ret: f64,
    plot_x1: f64,
    extend_right: bool,
) -> f64 {
    if extend_right {
        plot_x1
    } else {
        (x_ret + (x_end - x_start).abs().max(120.0)).min(plot_x1)
    }
}

pub(super) fn extend_segment_to_bounds(
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    extend_left: bool,
    extend_right: bool,
    plot: Bounds<Pixels>,
) -> (f64, f64, f64, f64) {
    let min_x = f32::from(plot.origin.x) as f64;
    let max_x = min_x + f32::from(plot.size.width) as f64;
    let dx = x1 - x0;
    let dy = y1 - y0;
    if dx.abs() < 1e-6 {
        let min_y = f32::from(plot.origin.y) as f64;
        let max_y = min_y + f32::from(plot.size.height) as f64;
        let (sy, ey) = if y0 <= y1 {
            (
                if extend_left { min_y } else { y0 },
                if extend_right { max_y } else { y1 },
            )
        } else {
            (
                if extend_left { max_y } else { y0 },
                if extend_right { min_y } else { y1 },
            )
        };
        return (x0, sy, x1, ey);
    }
    let slope = dy / dx;
    let (mut sx, mut sy, mut ex, mut ey) = (x0, y0, x1, y1);
    if extend_left {
        let target_x = if dx > 0.0 { min_x } else { max_x };
        sy = y0 + (target_x - x0) * slope;
        sx = target_x;
    }
    if extend_right {
        let target_x = if dx > 0.0 { max_x } else { min_x };
        ey = y0 + (target_x - x0) * slope;
        ex = target_x;
    }
    (sx, sy, ex, ey)
}

pub(super) fn distance_point_to_segment(px_pt: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let vx = b.0 - a.0;
    let vy = b.1 - a.1;
    let len_sq = vx * vx + vy * vy;
    if len_sq <= 1e-9 {
        return (px_pt.0 - a.0).hypot(px_pt.1 - a.1);
    }
    let t = (((px_pt.0 - a.0) * vx + (px_pt.1 - a.1) * vy) / len_sq).clamp(0.0, 1.0);
    let proj_x = a.0 + t * vx;
    let proj_y = a.1 + t * vy;
    (px_pt.0 - proj_x).hypot(px_pt.1 - proj_y)
}

pub(super) fn point_in_triangle(
    pt: (f64, f64),
    a: (f64, f64),
    b: (f64, f64),
    c: (f64, f64),
) -> bool {
    let area2 = ((b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1)).abs();
    if !area2.is_finite() || area2 <= 1e-6 {
        return false;
    }
    let sign = |p1: (f64, f64), p2: (f64, f64), p3: (f64, f64)| {
        (p1.0 - p3.0) * (p2.1 - p3.1) - (p2.0 - p3.0) * (p1.1 - p3.1)
    };
    let d1 = sign(pt, a, b);
    let d2 = sign(pt, b, c);
    let d3 = sign(pt, c, a);
    let has_neg = (d1 < 0.0) || (d2 < 0.0) || (d3 < 0.0);
    let has_pos = (d1 > 0.0) || (d2 > 0.0) || (d3 > 0.0);
    !(has_neg && has_pos)
}

#[cfg(test)]
pub(super) fn callout_box_dimensions(text_w: f64, font_size: f32) -> (f64, f64) {
    let line_h = f64::from(font_size * 1.25);
    (text_w + 12.0, line_h + 4.0)
}

pub(super) fn callout_multiline_dimensions(
    text: &str,
    font_size: f32,
    ctx: &PrimitivePaintContext<'_>,
) -> (f64, f64, f64) {
    let line_h = f64::from(font_size * 1.25);
    let mut max_w = 0.0_f64;
    let mut lines = 0usize;
    for line in text.split('\n') {
        max_w = max_w.max(ctx.measure_text_width(line, font_size));
        lines += 1;
    }
    let lines = lines.max(1);
    (max_w + 12.0, line_h * lines as f64 + 4.0, line_h)
}

pub(super) fn callout_box_bounds(
    anchor_x: f64,
    anchor_y: f64,
    text: &str,
    font_size: f32,
    ctx: &PrimitivePaintContext<'_>,
) -> Bounds<Pixels> {
    let (w, h, _) = callout_multiline_dimensions(text, font_size, ctx);
    Bounds::new(
        point(px(anchor_x as f32), px((anchor_y - h * 0.5) as f32)),
        size(px(w as f32), px(h as f32)),
    )
}

pub(super) fn format_elapsed_duration_into<const N: usize>(delta_ms: u64, out: &mut StackBuf<N>) {
    if delta_ms >= 86_400_000 {
        let days = delta_ms / 86_400_000;
        let hours = (delta_ms % 86_400_000) / 3_600_000;
        if hours > 0 {
            let _ = write!(out, "{days}d {hours}h");
        } else {
            let _ = write!(out, "{days}d");
        }
    } else if delta_ms >= 3_600_000 {
        let hours = delta_ms / 3_600_000;
        let mins = (delta_ms % 3_600_000) / 60_000;
        if mins > 0 {
            let _ = write!(out, "{hours}h {mins}m");
        } else {
            let _ = write!(out, "{hours}h");
        }
    } else if delta_ms >= 60_000 {
        let mins = delta_ms / 60_000;
        let secs = (delta_ms % 60_000) / 1_000;
        if secs > 0 {
            let _ = write!(out, "{mins}m {secs}s");
        } else {
            let _ = write!(out, "{mins}m");
        }
    } else if delta_ms >= 1_000 {
        let secs = delta_ms / 1_000;
        let ms = delta_ms % 1_000;
        if ms > 0 {
            let _ = write!(out, "{secs}.{ms:03}s");
        } else {
            let _ = write!(out, "{secs}s");
        }
    } else {
        let _ = write!(out, "{delta_ms}ms");
    }
}

#[cfg(test)]
pub(super) fn format_elapsed_duration(delta_ms: u64) -> String {
    let mut buf = StackBuf::<32>::new();
    format_elapsed_duration_into(delta_ms, &mut buf);
    buf.as_str().to_owned()
}

pub(super) fn format_volume_compact<const N: usize>(vol: f64, out: &mut StackBuf<N>) {
    let abs = vol.abs();
    if !abs.is_finite() {
        let _ = write!(out, "0");
    } else if abs >= 1_000_000_000.0 {
        let _ = write!(out, "{:.2}B", vol / 1_000_000_000.0);
    } else if abs >= 1_000_000.0 {
        let _ = write!(out, "{:.2}M", vol / 1_000_000.0);
    } else if abs >= 1_000.0 {
        let _ = write!(out, "{:.2}K", vol / 1_000.0);
    } else if abs >= 10.0 {
        let _ = write!(out, "{vol:.0}");
    } else {
        let _ = write!(out, "{vol:.2}");
    }
}

pub(super) fn format_risk_reward_badge_into<const N: usize>(
    entry: f64,
    stop_loss: f64,
    take_profit: f64,
    is_long: bool,
    quantity: Option<f64>,
    account_size: Option<f64>,
    out: &mut StackBuf<N>,
) {
    let dir = if is_long { 1.0 } else { -1.0 };
    let risk = (entry - stop_loss) * dir;
    let reward = (take_profit - entry) * dir;
    if risk.is_finite() && reward.is_finite() && risk > 1e-12 && (reward / risk).is_finite() {
        let _ = write!(out, "R:R {:.2}", reward / risk);
    } else {
        let _ = write!(out, "R:R —");
    }
    if entry.is_finite() && entry.abs() > 1e-12 && reward.is_finite() && risk.is_finite() {
        let target_pct = (reward / entry) * 100.0;
        let stop_pct = (risk / entry) * 100.0;
        if target_pct.is_finite() && stop_pct.is_finite() {
            let _ = write!(out, " · T {target_pct:+.2}% · S {stop_pct:.2}%");
        }
    }
    if let Some(qty) = quantity.filter(|q| q.is_finite() && *q > 0.0) {
        let target_pnl = reward * qty;
        let stop_pnl = risk * qty;
        if target_pnl.is_finite() && stop_pnl.is_finite() {
            let _ = write!(out, " · +{target_pnl:.2}/-{stop_pnl:.2}");
            if let Some(acct) = account_size.filter(|a| a.is_finite() && *a > 0.0) {
                let acct_pct = (stop_pnl / acct) * 100.0;
                if acct_pct.is_finite() {
                    let _ = write!(out, " ({acct_pct:.2}% acct)");
                }
            }
        }
    }
}

#[cfg(test)]
pub(super) fn format_risk_reward_badge(
    entry: f64,
    stop_loss: f64,
    take_profit: f64,
    is_long: bool,
) -> String {
    let mut buf = StackBuf::<160>::new();
    format_risk_reward_badge_into(entry, stop_loss, take_profit, is_long, None, None, &mut buf);
    buf.as_str().to_owned()
}

pub(super) fn sum_volume_between(
    model: &gpui_klinechart::core::ChartModel,
    ts_a: i64,
    ts_b: i64,
) -> f64 {
    let view_len = model.view_len();
    if view_len == 0 {
        return 0.0;
    }
    let lo = ts_a.min(ts_b);
    let hi = ts_a.max(ts_b);
    let i0 = model.view_lower_bound_timestamp(lo);
    let vols = model.store().volumes();
    let mut sum = 0.0_f64;
    for vi in i0..view_len {
        let Some(ts) = model.view_timestamp(vi) else {
            break;
        };
        if ts > hi {
            break;
        }
        if let Some(src_idx) = model.view_source_index(vi) {
            let v = vols[src_idx];
            if v.is_finite() && v > 0.0 {
                sum += v;
            }
        }
    }
    sum
}

/// Zero-allocation stack lines for `PriceDateRange`, `PriceRange`, `DateRange`,
/// and `MeasureOverlay` callout cards.
pub(super) struct RangeLines {
    pub(super) lines: [StackBuf<96>; 3],
    pub(super) count: usize,
}

impl RangeLines {
    pub(super) fn iter(&self) -> impl Iterator<Item = &str> {
        self.lines[..self.count].iter().map(StackBuf::as_str)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.count == 0
    }
}

#[allow(clippy::too_many_arguments)]
fn format_range_lines_inner(
    ctx: &PrimitivePaintContext<'_>,
    start: ShapeAnchor,
    end: ShapeAnchor,
    show_price_delta: bool,
    show_percent: bool,
    show_bars: bool,
    show_duration: bool,
    show_volume: bool,
    zero_alloc: bool,
) -> RangeLines {
    let mut out = RangeLines {
        lines: [StackBuf::new(), StackBuf::new(), StackBuf::new()],
        count: 0,
    };
    if show_price_delta || show_percent {
        let delta = end.price - start.price;
        let sign = if delta >= 0.0 { "+" } else { "-" };
        let line = &mut out.lines[out.count];
        if show_price_delta {
            if zero_alloc {
                let abs = delta.abs();
                if abs < 1.0 {
                    let _ = write!(line, "{sign}{abs:.4}");
                } else {
                    let _ = write!(line, "{sign}{abs:.2}");
                }
            } else {
                let formatted = ctx.format_raw_value(delta.abs());
                let _ = write!(line, "{sign}{formatted}");
            }
        }
        if show_percent {
            let pct = if start.price.abs() > 1e-12 {
                (delta / start.price) * 100.0
            } else {
                0.0
            };
            if !line.is_empty() {
                let _ = line.write_str(" ");
            }
            let _ = write!(line, "({pct:+.2}%)");
        }
        if !line.is_empty() {
            out.count += 1;
        }
    }
    if show_bars || show_duration {
        let line = &mut out.lines[out.count];
        if show_bars {
            let model = ctx.model();
            let i0 = model.view_lower_bound_timestamp(start.timestamp);
            let i1 = model.view_lower_bound_timestamp(end.timestamp);
            let bars = i1.abs_diff(i0);
            let noun = if bars == 1 { "bar" } else { "bars" };
            let _ = write!(line, "{bars} {noun}");
        }
        if show_duration {
            if !line.is_empty() {
                let _ = line.write_str(" · ");
            }
            format_elapsed_duration_into(end.timestamp.abs_diff(start.timestamp), line);
        }
        if !line.is_empty() {
            out.count += 1;
        }
    }
    if show_volume {
        let vol = sum_volume_between(ctx.model(), start.timestamp, end.timestamp);
        let line = &mut out.lines[out.count];
        let _ = line.write_str("Vol ");
        format_volume_compact(vol, line);
        out.count += 1;
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub(super) fn format_range_lines(
    ctx: &PrimitivePaintContext<'_>,
    start: ShapeAnchor,
    end: ShapeAnchor,
    show_price_delta: bool,
    show_percent: bool,
    show_bars: bool,
    show_duration: bool,
    show_volume: bool,
) -> RangeLines {
    format_range_lines_inner(
        ctx,
        start,
        end,
        show_price_delta,
        show_percent,
        show_bars,
        show_duration,
        show_volume,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn range_card_bounds(
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
    place_below: bool,
    lines: &RangeLines,
    font_size: f32,
    ctx: &PrimitivePaintContext<'_>,
) -> Bounds<Pixels> {
    let plot = ctx.plot_bounds();
    let plot_x0 = f32::from(plot.origin.x) as f64;
    let plot_y0 = f32::from(plot.origin.y) as f64;
    let plot_x1 = plot_x0 + f32::from(plot.size.width) as f64;
    let plot_y1 = plot_y0 + f32::from(plot.size.height) as f64;

    let max_text_w = lines
        .iter()
        .map(|l| ctx.measure_text_width(l, font_size))
        .fold(0.0_f64, f64::max);
    let line_h = f64::from(font_size * 1.25);
    let card_w = max_text_w + 16.0;
    let card_h = line_h * lines.count as f64 + 8.0;
    let mid_x = (left + right) * 0.5;
    let max_x = (plot_x1 - card_w - 4.0).max(plot_x0 + 4.0);
    let max_y = (plot_y1 - card_h - 4.0).max(plot_y0 + 4.0);
    let x = (mid_x - card_w * 0.5).clamp(plot_x0 + 4.0, max_x);
    let raw_y = if place_below {
        bottom + 6.0
    } else {
        top - card_h - 6.0
    };
    let y = raw_y.clamp(plot_y0 + 4.0, max_y);
    Bounds::new(
        point(px(x as f32), px(y as f32)),
        size(px(card_w as f32), px(card_h as f32)),
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn risk_reward_badge_bounds(
    entry: ShapeAnchor,
    stop_loss: ShapeAnchor,
    take_profit: ShapeAnchor,
    is_long: bool,
    quantity: Option<f64>,
    account_size: Option<f64>,
    style: &ShapeStyle,
    left: f64,
    right: f64,
    y_entry: f64,
    font_size: f32,
    ctx: &PrimitivePaintContext<'_>,
) -> (Bounds<Pixels>, StackBuf<192>) {
    let mut text = StackBuf::<192>::new();
    if let Some(ref label) = style.label
        && !label.is_empty()
    {
        let _ = write!(text, "{label} · ");
    }
    format_risk_reward_badge_into(
        entry.price,
        stop_loss.price,
        take_profit.price,
        is_long,
        quantity,
        account_size,
        &mut text,
    );
    let plot = ctx.plot_bounds();
    let plot_x0 = f32::from(plot.origin.x) as f64;
    let plot_y0 = f32::from(plot.origin.y) as f64;
    let plot_x1 = plot_x0 + f32::from(plot.size.width) as f64;
    let plot_y1 = plot_y0 + f32::from(plot.size.height) as f64;
    let pill_w = ctx.measure_text_width(text.as_str(), font_size) + 12.0;
    let pill_h = f64::from(font_size * 1.25) + 4.0;
    let max_x = (plot_x1 - pill_w - 4.0).max(plot_x0 + 4.0);
    let max_y = (plot_y1 - pill_h - 4.0).max(plot_y0 + 4.0);
    let badge_x = ((left + right) * 0.5 - pill_w * 0.5).clamp(plot_x0 + 4.0, max_x);
    let badge_y = (y_entry - pill_h * 0.5).clamp(plot_y0 + 4.0, max_y);
    (
        Bounds::new(
            point(px(badge_x as f32), px(badge_y as f32)),
            size(px(pill_w as f32), px(pill_h as f32)),
        ),
        text,
    )
}

pub(super) fn resolve_horizontal_pill_pair(
    x0: f64,
    w0: f64,
    x1: f64,
    w1: f64,
    min_x: f64,
    max_x: f64,
    gap: f64,
) -> (f64, Option<f64>) {
    let clamp_center = |x: f64, w: f64| {
        let lo = min_x + w * 0.5;
        let hi = max_x - w * 0.5;
        if lo <= hi {
            x.clamp(lo, hi)
        } else {
            (min_x + max_x) * 0.5
        }
    };
    let c0 = clamp_center(x0, w0);
    let c1 = clamp_center(x1, w1);
    if c1 - c0 >= (w0 + w1) * 0.5 + gap {
        return (c0, Some(c1));
    }
    let span = (max_x - min_x).max(0.0);
    let total_w = w0 + gap + w1;
    if total_w > span {
        return (c0, None);
    }
    let mid = (c0 + c1) * 0.5;
    let left = (mid - total_w * 0.5).clamp(min_x, max_x - total_w);
    (left + w0 * 0.5, Some(left + w0 + gap + w1 * 0.5))
}

pub(super) fn format_trend_stats_into<const N: usize>(
    ctx: &PrimitivePaintContext<'_>,
    start: ShapeAnchor,
    end: ShapeAnchor,
    p0: (f64, f64),
    p1: (f64, f64),
    out: &mut StackBuf<N>,
) {
    let delta = end.price - start.price;
    let sign = if delta >= 0.0 { "+" } else { "-" };
    let pct = if start.price.abs() > 1e-12 {
        (delta / start.price) * 100.0
    } else {
        0.0
    };
    let model = ctx.model();
    let i0 = model.view_lower_bound_timestamp(start.timestamp);
    let i1 = model.view_lower_bound_timestamp(end.timestamp);
    let bars = i1.abs_diff(i0);
    // Invert screen y so upward lines report positive angles.
    let angle_deg = (-(p1.1 - p0.1)).atan2(p1.0 - p0.0).to_degrees();
    let formatted_delta = ctx.format_raw_value(delta.abs());
    let _ = write!(
        out,
        "{sign}{formatted_delta} ({pct:+.2}%) · {bars}b · {angle_deg:.0}°"
    );
}

/// Zero-alloc handle enumerator for every shape variant.
pub(super) fn for_each_handle(
    kind: &ShapeKind,
    ctx: &PrimitivePaintContext<'_>,
    mut f: impl FnMut(usize, (f64, f64)),
) {
    let plot = ctx.plot_bounds();
    let mid_x = f32::from(plot.origin.x) as f64 + f32::from(plot.size.width) as f64 * 0.5;
    let mid_y = f32::from(plot.origin.y) as f64 + f32::from(plot.size.height) as f64 * 0.5;
    match kind {
        ShapeKind::TrendLine { start, end, .. }
        | ShapeKind::FibRetracement { start, end, .. }
        | ShapeKind::PriceRange { start, end, .. }
        | ShapeKind::DateRange { start, end, .. }
        | ShapeKind::Arrow { start, end, .. } => {
            if let (Some(x), Some(y)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
            ) {
                f(0, (x, y));
            }
            if let (Some(x), Some(y)) =
                (ctx.timestamp_to_x(end.timestamp), ctx.value_to_y(end.price))
            {
                f(1, (x, y));
            }
        }
        ShapeKind::Rect { start, end, .. }
        | ShapeKind::PriceDateRange { start, end, .. }
        | ShapeKind::Ellipse { start, end, .. } => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
                ctx.timestamp_to_x(end.timestamp),
                ctx.value_to_y(end.price),
            ) {
                let mx = 0.5 * (x0 + x1);
                let my = 0.5 * (y0 + y1);
                f(0, (x0, y0));
                f(1, (x1, y1));
                f(2, (x0, y1));
                f(3, (x1, y0));
                f(4, (mx, y0));
                f(5, (mx, y1));
                f(6, (x0, my));
                f(7, (x1, my));
            }
        }
        ShapeKind::HorizontalRay { anchor } | ShapeKind::CrossLine { anchor } => {
            if let (Some(x), Some(y)) = (
                ctx.timestamp_to_x(anchor.timestamp),
                ctx.value_to_y(anchor.price),
            ) {
                f(0, (x, y));
            }
        }
        ShapeKind::TextCallout { anchor, leader, .. } => {
            if let (Some(x), Some(y)) = (
                ctx.timestamp_to_x(anchor.timestamp),
                ctx.value_to_y(anchor.price),
            ) {
                f(0, (x, y));
            }
            if let Some(l) = leader
                && let (Some(x), Some(y)) =
                    (ctx.timestamp_to_x(l.timestamp), ctx.value_to_y(l.price))
            {
                f(1, (x, y));
            }
        }
        ShapeKind::HorizontalLine { price } => {
            if let Some(y) = ctx.value_to_y(*price) {
                f(0, (mid_x, y));
            }
        }
        ShapeKind::VerticalLine { timestamp } => {
            if let Some(x) = ctx.timestamp_to_x(*timestamp) {
                f(0, (x, mid_y));
            }
        }
        ShapeKind::AnchoredVwap {
            anchor_timestamp,
            source,
            ..
        } => {
            if let Some(x) = ctx.timestamp_to_x(*anchor_timestamp) {
                let y = vwap_value_at_anchor(ctx.model().store(), *anchor_timestamp, *source)
                    .and_then(|p| ctx.value_to_y(p))
                    .unwrap_or(mid_y);
                f(0, (x, y));
            }
        }
        ShapeKind::ParallelChannel {
            start,
            end,
            offset_price,
            ..
        } => {
            if let (Some(x), Some(y)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
            ) {
                f(0, (x, y));
            }
            if let (Some(x), Some(y)) =
                (ctx.timestamp_to_x(end.timestamp), ctx.value_to_y(end.price))
            {
                f(1, (x, y));
            }
            let mid = channel_midpoint(*start, *end, *offset_price);
            if let (Some(x), Some(y)) =
                (ctx.timestamp_to_x(mid.timestamp), ctx.value_to_y(mid.price))
            {
                f(2, (x, y));
            }
        }
        ShapeKind::FibExtension {
            start,
            end,
            retracement,
            ..
        } => {
            for (idx, anchor) in [start, end, retracement].into_iter().enumerate() {
                if let (Some(x), Some(y)) = (
                    ctx.timestamp_to_x(anchor.timestamp),
                    ctx.value_to_y(anchor.price),
                ) {
                    f(idx, (x, y));
                }
            }
        }
        ShapeKind::RiskReward {
            entry,
            stop_loss,
            take_profit,
            ..
        } => {
            for (idx, ts, price) in [
                (0, entry.timestamp, entry.price),
                (1, entry.timestamp, stop_loss.price),
                (2, take_profit.timestamp, take_profit.price),
                (3, take_profit.timestamp, entry.price),
            ] {
                if let (Some(x), Some(y)) = (ctx.timestamp_to_x(ts), ctx.value_to_y(price)) {
                    f(idx, (x, y));
                }
            }
        }
        ShapeKind::Triangle { a, b, c, .. } => {
            for (idx, anchor) in [a, b, c].into_iter().enumerate() {
                if let (Some(x), Some(y)) = (
                    ctx.timestamp_to_x(anchor.timestamp),
                    ctx.value_to_y(anchor.price),
                ) {
                    f(idx, (x, y));
                }
            }
        }
        ShapeKind::Polyline { points, .. } => {
            for (idx, anchor) in points.iter().enumerate() {
                if let (Some(x), Some(y)) = (
                    ctx.timestamp_to_x(anchor.timestamp),
                    ctx.value_to_y(anchor.price),
                ) {
                    f(idx, (x, y));
                }
            }
        }
        ShapeKind::Brush { points, .. } => {
            if let Some(first) = points.first()
                && let (Some(x), Some(y)) = (
                    ctx.timestamp_to_x(first.timestamp),
                    ctx.value_to_y(first.price),
                )
            {
                f(0, (x, y));
            }
            if points.len() >= 2
                && let Some(last) = points.last()
                && let (Some(x), Some(y)) = (
                    ctx.timestamp_to_x(last.timestamp),
                    ctx.value_to_y(last.price),
                )
            {
                f(1, (x, y));
            }
        }
    }
}

/// Returns the semantic cursor style for a shape handle or body.
pub(super) fn handle_cursor(
    entity: &ShapeEntity,
    index: usize,
    ctx: &PrimitivePaintContext<'_>,
) -> CursorStyle {
    if entity.locked {
        return CursorStyle::OperationNotAllowed;
    }
    match &entity.kind {
        ShapeKind::HorizontalLine { .. } => CursorStyle::ResizeUpDown,
        ShapeKind::VerticalLine { .. } | ShapeKind::AnchoredVwap { .. } => {
            CursorStyle::ResizeLeftRight
        }
        ShapeKind::Rect { start, end, .. }
        | ShapeKind::PriceDateRange { start, end, .. }
        | ShapeKind::Ellipse { start, end, .. } => match index {
            4 | 5 => CursorStyle::ResizeUpDown,
            6 | 7 => CursorStyle::ResizeLeftRight,
            0..=3 => {
                let (x0, y0, x1, y1) = match (
                    ctx.timestamp_to_x(start.timestamp),
                    ctx.value_to_y(start.price),
                    ctx.timestamp_to_x(end.timestamp),
                    ctx.value_to_y(end.price),
                ) {
                    (Some(a), Some(b), Some(c), Some(d)) => (a, b, c, d),
                    _ => return CursorStyle::PointingHand,
                };
                let (hx, hy) = match index {
                    0 => (x0, y0),
                    1 => (x1, y1),
                    2 => (x0, y1),
                    _ => (x1, y0),
                };
                let (ox, oy) = (x0 + x1 - hx, y0 + y1 - hy);
                let is_main_diag = (hx <= ox) == (hy <= oy);
                if is_main_diag {
                    // CSS nwse-resize (top-left <-> bottom-right)
                    CursorStyle::ResizeUpLeftDownRight
                } else {
                    // CSS nesw-resize (top-right <-> bottom-left)
                    CursorStyle::ResizeUpRightDownLeft
                }
            }
            _ => CursorStyle::PointingHand,
        },
        ShapeKind::RiskReward { .. } => match index {
            1 => CursorStyle::ResizeUpDown,
            3 => CursorStyle::ResizeLeftRight,
            _ => CursorStyle::PointingHand,
        },
        _ => CursorStyle::PointingHand,
    }
}

pub(super) fn body_cursor(entity: &ShapeEntity) -> CursorStyle {
    if entity.locked {
        return CursorStyle::OperationNotAllowed;
    }
    match &entity.kind {
        ShapeKind::HorizontalLine { .. } => CursorStyle::ResizeUpDown,
        ShapeKind::VerticalLine { .. } | ShapeKind::AnchoredVwap { .. } => {
            CursorStyle::ResizeLeftRight
        }
        _ => CursorStyle::OpenHand,
    }
}

/// Evaluates ellipse perimeter points into `out` (`ELLIPSE_SEGMENTS + 1` closed loop).
pub(super) fn sample_ellipse_points(
    cx_pt: f64,
    cy_pt: f64,
    rx: f64,
    ry: f64,
    out: &mut [(f64, f64); ELLIPSE_SEGMENTS + 1],
) {
    let step = std::f64::consts::TAU / ELLIPSE_SEGMENTS as f64;
    for (i, slot) in out.iter_mut().enumerate().take(ELLIPSE_SEGMENTS) {
        let theta = i as f64 * step;
        *slot = (cx_pt + rx * theta.cos(), cy_pt + ry * theta.sin());
    }
    out[ELLIPSE_SEGMENTS] = out[0];
}

pub(super) fn vwap_value_at_anchor(
    store: &BarStore,
    anchor_timestamp: i64,
    source: VwapPriceSource,
) -> Option<f64> {
    let ts = store.timestamps();
    let start_idx = ts.partition_point(|&t| t < anchor_timestamp);
    let opens = store.opens();
    let highs = store.highs();
    let lows = store.lows();
    let closes = store.closes();
    let volumes = store.volumes();
    for i in start_idx..ts.len() {
        let vol = volumes[i];
        let price = source.price_from_ohlc(opens[i], highs[i], lows[i], closes[i]);
        if price.is_finite() && vol.is_finite() && vol > 0.0 {
            return Some(price);
        }
    }
    None
}

/// Output sample of [`compute_anchored_vwap`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct AnchoredVwapPoint {
    /// Bar Unix millisecond timestamp.
    pub timestamp: i64,
    /// Cumulative volume-weighted average price at `timestamp`.
    pub vwap: f64,
    /// Volume-weighted standard deviation around `vwap` at `timestamp`.
    pub std_dev: f64,
}

/// Computes cumulative Anchored VWAP and volume-weighted standard deviation
/// from `anchor_timestamp` forward using numerically stable weighted Welford
/// variance. Returns an empty `Vec` on empty store, anchor past last bar, or
/// when all volumes are zero/non-finite.
#[must_use]
pub fn compute_anchored_vwap(
    store: &BarStore,
    anchor_timestamp: i64,
    source: VwapPriceSource,
) -> Vec<AnchoredVwapPoint> {
    let ts = store.timestamps();
    if ts.is_empty() {
        return Vec::new();
    }
    let start_idx = ts.partition_point(|&t| t < anchor_timestamp);
    if start_idx >= ts.len() {
        return Vec::new();
    }
    let opens = store.opens();
    let highs = store.highs();
    let lows = store.lows();
    let closes = store.closes();
    let volumes = store.volumes();

    let mut out = Vec::with_capacity(ts.len() - start_idx);
    let mut cum_vol = 0.0_f64;
    let mut mean = 0.0_f64;
    let mut m2 = 0.0_f64;
    for i in start_idx..ts.len() {
        let price = source.price_from_ohlc(opens[i], highs[i], lows[i], closes[i]);
        let vol = volumes[i];
        if price.is_finite() && vol.is_finite() && vol > 0.0 {
            let next_vol = cum_vol + vol;
            if next_vol.is_finite() && next_vol > 0.0 {
                let delta = price - mean;
                let next_mean = mean + (vol / next_vol) * delta;
                let delta2 = price - next_mean;
                let next_m2 = m2 + vol * delta * delta2;
                if next_mean.is_finite() && next_m2.is_finite() {
                    cum_vol = next_vol;
                    mean = next_mean;
                    m2 = next_m2.max(0.0);
                }
            }
        }
        if cum_vol > 0.0 && mean.is_finite() {
            let std_dev = (m2 / cum_vol).max(0.0).sqrt();
            out.push(AnchoredVwapPoint {
                timestamp: ts[i],
                vwap: mean,
                std_dev: if std_dev.is_finite() { std_dev } else { 0.0 },
            });
        }
    }
    out
}

/// Zero-allocation hit test against a shape's body geometry.
pub(super) fn hit_test_shape_body(
    entity: &ShapeEntity,
    pt: (f64, f64),
    ctx: &PrimitivePaintContext<'_>,
) -> bool {
    let plot = ctx.plot_bounds();
    let plot_x0 = f32::from(plot.origin.x) as f64;
    let plot_x1 = plot_x0 + f32::from(plot.size.width) as f64;
    let plot_y0 = f32::from(plot.origin.y) as f64;
    let plot_y1 = plot_y0 + f32::from(plot.size.height) as f64;

    match &entity.kind {
        ShapeKind::TrendLine {
            start,
            end,
            extend_left,
            extend_right,
            ..
        } => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
                ctx.timestamp_to_x(end.timestamp),
                ctx.value_to_y(end.price),
            ) {
                let (sx, sy, ex, ey) =
                    extend_segment_to_bounds(x0, y0, x1, y1, *extend_left, *extend_right, plot);
                if (ex - sx).hypot(ey - sy) <= 1e-6 {
                    return false;
                }
                return distance_point_to_segment(pt, (sx, sy), (ex, ey)) <= LINE_HIT_TOLERANCE;
            }
            false
        }
        ShapeKind::HorizontalRay { anchor } => {
            if let (Some(x0), Some(y)) = (
                ctx.timestamp_to_x(anchor.timestamp),
                ctx.value_to_y(anchor.price),
            ) {
                return pt.0 >= x0.max(plot_x0) - LINE_HIT_TOLERANCE
                    && pt.0 <= plot_x1
                    && (pt.1 - y).abs() <= LINE_HIT_TOLERANCE;
            }
            false
        }
        ShapeKind::HorizontalLine { price } => {
            if let Some(y) = ctx.value_to_y(*price) {
                return pt.0 >= plot_x0
                    && pt.0 <= plot_x1
                    && (pt.1 - y).abs() <= LINE_HIT_TOLERANCE;
            }
            false
        }
        ShapeKind::VerticalLine { timestamp } => {
            if let Some(x) = ctx.timestamp_to_x(*timestamp) {
                return pt.1 >= plot_y0
                    && pt.1 <= plot_y1
                    && (pt.0 - x).abs() <= LINE_HIT_TOLERANCE;
            }
            false
        }
        ShapeKind::CrossLine { anchor } => {
            let hit_h = ctx.value_to_y(anchor.price).is_some_and(|y| {
                pt.0 >= plot_x0 && pt.0 <= plot_x1 && (pt.1 - y).abs() <= LINE_HIT_TOLERANCE
            });
            let hit_v = ctx.timestamp_to_x(anchor.timestamp).is_some_and(|x| {
                pt.1 >= plot_y0 && pt.1 <= plot_y1 && (pt.0 - x).abs() <= LINE_HIT_TOLERANCE
            });
            hit_h || hit_v
        }
        ShapeKind::Rect { start, end, .. } => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
                ctx.timestamp_to_x(end.timestamp),
                ctx.value_to_y(end.price),
            ) {
                let left = x0.min(x1);
                let right = x0.max(x1);
                let top = y0.min(y1);
                let bottom = y0.max(y1);
                return pt.0 >= left - LINE_HIT_TOLERANCE
                    && pt.0 <= right + LINE_HIT_TOLERANCE
                    && pt.1 >= top - LINE_HIT_TOLERANCE
                    && pt.1 <= bottom + LINE_HIT_TOLERANCE;
            }
            false
        }
        ShapeKind::Ellipse { start, end, .. } => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
                ctx.timestamp_to_x(end.timestamp),
                ctx.value_to_y(end.price),
            ) {
                let cx_pt = 0.5 * (x0 + x1);
                let cy_pt = 0.5 * (y0 + y1);
                let rx = (0.5 * (x1 - x0).abs()).max(1.0) + LINE_HIT_TOLERANCE;
                let ry = (0.5 * (y1 - y0).abs()).max(1.0) + LINE_HIT_TOLERANCE;
                let nx = (pt.0 - cx_pt) / rx;
                let ny = (pt.1 - cy_pt) / ry;
                return nx * nx + ny * ny <= 1.0;
            }
            false
        }
        ShapeKind::Triangle { a, b, c, .. } => {
            if let (Some(ax), Some(ay), Some(bx), Some(by), Some(cx_p), Some(cy_p)) = (
                ctx.timestamp_to_x(a.timestamp),
                ctx.value_to_y(a.price),
                ctx.timestamp_to_x(b.timestamp),
                ctx.value_to_y(b.price),
                ctx.timestamp_to_x(c.timestamp),
                ctx.value_to_y(c.price),
            ) {
                let pa = (ax, ay);
                let pb = (bx, by);
                let pc = (cx_p, cy_p);
                if point_in_triangle(pt, pa, pb, pc) {
                    return true;
                }
                return distance_point_to_segment(pt, pa, pb) <= LINE_HIT_TOLERANCE
                    || distance_point_to_segment(pt, pb, pc) <= LINE_HIT_TOLERANCE
                    || distance_point_to_segment(pt, pc, pa) <= LINE_HIT_TOLERANCE;
            }
            false
        }
        ShapeKind::ParallelChannel {
            start,
            end,
            offset_price,
            extend_left,
            extend_right,
            ..
        } => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1), Some(y2), Some(y3)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
                ctx.timestamp_to_x(end.timestamp),
                ctx.value_to_y(end.price),
                ctx.value_to_y(start.price + *offset_price),
                ctx.value_to_y(end.price + *offset_price),
            ) {
                let (ax0, ay0, ax1, ay1) =
                    extend_segment_to_bounds(x0, y0, x1, y1, *extend_left, *extend_right, plot);
                let (bx0, by0, bx1, by1) =
                    extend_segment_to_bounds(x0, y2, x1, y3, *extend_left, *extend_right, plot);
                if distance_point_to_segment(pt, (ax0, ay0), (ax1, ay1)) <= LINE_HIT_TOLERANCE
                    || distance_point_to_segment(pt, (bx0, by0), (bx1, by1)) <= LINE_HIT_TOLERANCE
                {
                    return true;
                }
                let min_x = ax0.min(ax1).min(bx0.min(bx1));
                let max_x = ax0.max(ax1).max(bx0.max(bx1));
                if pt.0 >= min_x && pt.0 <= max_x && (ax1 - ax0).abs() > 1e-6 {
                    let t = (pt.0 - ax0) / (ax1 - ax0);
                    let rail_a = ay0 + (ay1 - ay0) * t;
                    let rail_b = by0 + (by1 - by0) * t;
                    let lo = rail_a.min(rail_b);
                    let hi = rail_a.max(rail_b);
                    return pt.1 >= lo && pt.1 <= hi;
                }
            }
            false
        }
        ShapeKind::FibRetracement {
            start,
            end,
            levels,
            extend_right,
        } => {
            if let (Some(x0), Some(x1)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.timestamp_to_x(end.timestamp),
            ) {
                let left = x0.min(x1);
                let right = if *extend_right { plot_x1 } else { x0.max(x1) };
                if pt.0 < left - LINE_HIT_TOLERANCE || pt.0 > right + LINE_HIT_TOLERANCE {
                    return false;
                }
                let span = start.price - end.price;
                for &lvl in levels {
                    if let Some(y) = ctx.value_to_y(end.price + span * lvl)
                        && (pt.1 - y).abs() <= LINE_HIT_TOLERANCE
                    {
                        return true;
                    }
                }
            }
            false
        }
        ShapeKind::FibExtension {
            start,
            end,
            retracement,
            levels,
            extend_right,
        } => {
            if let (
                Some(x_start),
                Some(y_start),
                Some(x_end),
                Some(y_end),
                Some(x_ret),
                Some(y_ret),
            ) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
                ctx.timestamp_to_x(end.timestamp),
                ctx.value_to_y(end.price),
                ctx.timestamp_to_x(retracement.timestamp),
                ctx.value_to_y(retracement.price),
            ) {
                if distance_point_to_segment(pt, (x_start, y_start), (x_end, y_end))
                    <= LINE_HIT_TOLERANCE
                    || distance_point_to_segment(pt, (x_end, y_end), (x_ret, y_ret))
                        <= LINE_HIT_TOLERANCE
                {
                    return true;
                }
                let right = fib_extension_right(x_start, x_end, x_ret, plot_x1, *extend_right);
                if pt.0 >= x_ret.max(plot_x0) - LINE_HIT_TOLERANCE
                    && pt.0 <= right + LINE_HIT_TOLERANCE
                {
                    let span = end.price - start.price;
                    for &lvl in levels {
                        if let Some(y) = ctx.value_to_y(retracement.price + span * lvl)
                            && (pt.1 - y).abs() <= LINE_HIT_TOLERANCE
                        {
                            return true;
                        }
                    }
                }
            }
            false
        }
        ShapeKind::TextCallout {
            anchor,
            text,
            leader,
            ..
        } => {
            if let (Some(x), Some(y)) = (
                ctx.timestamp_to_x(anchor.timestamp),
                ctx.value_to_y(anchor.price),
            ) {
                let callout_fs = entity
                    .style
                    .label_font_size
                    .unwrap_or(ctx.style().label_font_size);
                if bounds_contains(callout_box_bounds(x, y, text, callout_fs, ctx), pt) {
                    return true;
                }
                if let Some(l) = leader
                    && let (Some(lx), Some(ly)) =
                        (ctx.timestamp_to_x(l.timestamp), ctx.value_to_y(l.price))
                {
                    return distance_point_to_segment(pt, (x, y), (lx, ly)) <= LINE_HIT_TOLERANCE;
                }
            }
            false
        }
        ShapeKind::PriceDateRange {
            start,
            end,
            show_price_delta,
            show_percent,
            show_bars,
            show_duration,
            ..
        } => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
                ctx.timestamp_to_x(end.timestamp),
                ctx.value_to_y(end.price),
            ) {
                let left = x0.min(x1);
                let right = x0.max(x1);
                let top = y0.min(y1);
                let bottom = y0.max(y1);
                if pt.0 >= left - LINE_HIT_TOLERANCE
                    && pt.0 <= right + LINE_HIT_TOLERANCE
                    && pt.1 >= top - LINE_HIT_TOLERANCE
                    && pt.1 <= bottom + LINE_HIT_TOLERANCE
                {
                    return true;
                }
                let lines = format_range_lines_inner(
                    ctx,
                    *start,
                    *end,
                    *show_price_delta,
                    *show_percent,
                    *show_bars,
                    *show_duration,
                    false,
                    true,
                );
                if !lines.is_empty() {
                    let card_fs = resolved_label_font_size(&entity.style, ctx);
                    let card =
                        range_card_bounds(left, right, top, bottom, y1 >= y0, &lines, card_fs, ctx);
                    return bounds_contains(card, pt);
                }
            }
            false
        }
        ShapeKind::PriceRange { start, end, .. } => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
                ctx.timestamp_to_x(end.timestamp),
                ctx.value_to_y(end.price),
            ) {
                let left = x0.min(x1);
                let right = x0.max(x1);
                let top = y0.min(y1);
                let bottom = y0.max(y1);
                if pt.0 >= left - LINE_HIT_TOLERANCE
                    && pt.0 <= right + LINE_HIT_TOLERANCE
                    && pt.1 >= top - LINE_HIT_TOLERANCE
                    && pt.1 <= bottom + LINE_HIT_TOLERANCE
                {
                    return true;
                }
                let lines = format_range_lines_inner(
                    ctx, *start, *end, true, true, false, false, false, true,
                );
                if !lines.is_empty() {
                    let card_fs = resolved_label_font_size(&entity.style, ctx);
                    let card =
                        range_card_bounds(left, right, top, bottom, y1 >= y0, &lines, card_fs, ctx);
                    return bounds_contains(card, pt);
                }
            }
            false
        }
        ShapeKind::DateRange { start, end, .. } => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
                ctx.timestamp_to_x(end.timestamp),
                ctx.value_to_y(end.price),
            ) {
                let left = x0.min(x1);
                let right = x0.max(x1);
                let top = y0.min(y1);
                let bottom = y0.max(y1);
                if pt.0 >= left - LINE_HIT_TOLERANCE
                    && pt.0 <= right + LINE_HIT_TOLERANCE
                    && pt.1 >= top - LINE_HIT_TOLERANCE
                    && pt.1 <= bottom + LINE_HIT_TOLERANCE
                {
                    return true;
                }
                let lines = format_range_lines_inner(
                    ctx, *start, *end, false, false, true, true, true, true,
                );
                if !lines.is_empty() {
                    let card_fs = resolved_label_font_size(&entity.style, ctx);
                    let card =
                        range_card_bounds(left, right, top, bottom, y1 >= y0, &lines, card_fs, ctx);
                    return bounds_contains(card, pt);
                }
            }
            false
        }
        ShapeKind::RiskReward {
            entry,
            stop_loss,
            take_profit,
            is_long,
            quantity,
            account_size,
            ..
        } => {
            if let (Some(x_entry), Some(y_entry), Some(y_sl), Some(x_tp), Some(y_tp)) = (
                ctx.timestamp_to_x(entry.timestamp),
                ctx.value_to_y(entry.price),
                ctx.value_to_y(stop_loss.price),
                ctx.timestamp_to_x(take_profit.timestamp),
                ctx.value_to_y(take_profit.price),
            ) {
                let left = x_entry.min(x_tp);
                let right = x_entry.max(x_tp).max(left + 1.0);
                let top = y_entry.min(y_sl).min(y_tp);
                let bottom = y_entry.max(y_sl).max(y_tp);
                if pt.0 >= left - LINE_HIT_TOLERANCE
                    && pt.0 <= right + LINE_HIT_TOLERANCE
                    && pt.1 >= top - LINE_HIT_TOLERANCE
                    && pt.1 <= bottom + LINE_HIT_TOLERANCE
                {
                    return true;
                }
                let font_size = resolved_label_font_size(&entity.style, ctx);
                let (badge_bounds, _) = risk_reward_badge_bounds(
                    *entry,
                    *stop_loss,
                    *take_profit,
                    *is_long,
                    *quantity,
                    *account_size,
                    &entity.style,
                    left,
                    right,
                    y_entry,
                    font_size,
                    ctx,
                );
                return bounds_contains(badge_bounds, pt);
            }
            false
        }
        ShapeKind::Arrow {
            start,
            end,
            head_length,
        } => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
                ctx.timestamp_to_x(end.timestamp),
                ctx.value_to_y(end.price),
            ) {
                if (x1 - x0).hypot(y1 - y0) <= 1e-6 {
                    return false;
                }
                let tol = LINE_HIT_TOLERANCE.max(f64::from(*head_length) * 0.35);
                return distance_point_to_segment(pt, (x0, y0), (x1, y1)) <= tol;
            }
            false
        }
        ShapeKind::Polyline { points, closed } => {
            if points.len() < 2 {
                return false;
            }
            for pair in points.windows(2) {
                if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                    ctx.timestamp_to_x(pair[0].timestamp),
                    ctx.value_to_y(pair[0].price),
                    ctx.timestamp_to_x(pair[1].timestamp),
                    ctx.value_to_y(pair[1].price),
                ) && distance_point_to_segment(pt, (x0, y0), (x1, y1)) <= LINE_HIT_TOLERANCE
                {
                    return true;
                }
            }
            if *closed
                && points.len() >= 3
                && let (Some(first), Some(last)) = (points.first(), points.last())
                && let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                    ctx.timestamp_to_x(last.timestamp),
                    ctx.value_to_y(last.price),
                    ctx.timestamp_to_x(first.timestamp),
                    ctx.value_to_y(first.price),
                )
            {
                return distance_point_to_segment(pt, (x0, y0), (x1, y1)) <= LINE_HIT_TOLERANCE;
            }
            false
        }
        ShapeKind::Brush {
            points,
            highlighter,
        } => {
            if points.len() < 2 {
                return false;
            }
            let tol = if *highlighter {
                LINE_HIT_TOLERANCE.max(
                    f64::from(entity.style.width.max(super::types::HIGHLIGHTER_MIN_WIDTH)) * 0.5,
                )
            } else {
                LINE_HIT_TOLERANCE.max(f64::from(entity.style.width) * 0.5)
            };
            for pair in points.windows(2) {
                if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                    ctx.timestamp_to_x(pair[0].timestamp),
                    ctx.value_to_y(pair[0].price),
                    ctx.timestamp_to_x(pair[1].timestamp),
                    ctx.value_to_y(pair[1].price),
                ) && distance_point_to_segment(pt, (x0, y0), (x1, y1)) <= tol
                {
                    return true;
                }
            }
            false
        }
        ShapeKind::AnchoredVwap {
            anchor_timestamp,
            source,
            ..
        } => {
            let store = ctx.model().store();
            let ts = store.timestamps();
            let start_idx = ts.partition_point(|&t| t < *anchor_timestamp);
            let opens = store.opens();
            let highs = store.highs();
            let lows = store.lows();
            let closes = store.closes();
            let volumes = store.volumes();
            let mut cum_vol = 0.0_f64;
            let mut mean = 0.0_f64;
            let mut prev_screen: Option<(f64, f64)> = None;
            let mut emitted_count = 0usize;
            for i in start_idx..ts.len() {
                let price = source.price_from_ohlc(opens[i], highs[i], lows[i], closes[i]);
                let vol = volumes[i];
                if price.is_finite() && vol.is_finite() && vol > 0.0 {
                    let next_vol = cum_vol + vol;
                    if next_vol.is_finite() && next_vol > 0.0 {
                        let next_mean = mean + (vol / next_vol) * (price - mean);
                        if next_mean.is_finite() {
                            cum_vol = next_vol;
                            mean = next_mean;
                        }
                    }
                }
                if cum_vol > 0.0
                    && mean.is_finite()
                    && let (Some(x), Some(y)) = (ctx.timestamp_to_x(ts[i]), ctx.value_to_y(mean))
                {
                    emitted_count += 1;
                    if let Some(prev) = prev_screen {
                        if distance_point_to_segment(pt, prev, (x, y)) <= LINE_HIT_TOLERANCE {
                            return true;
                        }
                    } else if (pt.0 - x).hypot(pt.1 - y) <= LINE_HIT_TOLERANCE {
                        return true;
                    }
                    prev_screen = Some((x, y));
                }
            }
            if emitted_count < 2
                && let Some(x) = ctx.timestamp_to_x(*anchor_timestamp)
            {
                return pt.1 >= plot_y0
                    && pt.1 <= plot_y1
                    && (pt.0 - x).abs() <= LINE_HIT_TOLERANCE;
            }
            false
        }
    }
}

/// Computes the screen-space bounding box `(left, top, right, bottom)` for a
/// shape using arbitrary projection closures (reusable by both marquee
/// hit-testing and `ShapesPrimitive::selected_screen_bounds`).
pub(super) fn shape_screen_rect(
    kind: &ShapeKind,
    pane_rect: (f64, f64, f64, f64),
    time_to_x: impl Fn(i64) -> Option<f64>,
    value_to_y: impl Fn(f64) -> Option<f64>,
    store: Option<&BarStore>,
) -> Option<(f64, f64, f64, f64)> {
    let (px0, py0, px1, py1) = pane_rect;
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut expand = |x: f64, y: f64| {
        if x.is_finite() && y.is_finite() {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    };
    match kind {
        ShapeKind::HorizontalLine { price } => {
            if let Some(y) = value_to_y(*price) {
                expand(px0, y);
                expand(px1, y);
            }
        }
        ShapeKind::VerticalLine { timestamp } => {
            if let Some(x) = time_to_x(*timestamp) {
                expand(x, py0);
                expand(x, py1);
            }
        }
        ShapeKind::CrossLine { anchor } => {
            if let (Some(x), Some(y)) = (time_to_x(anchor.timestamp), value_to_y(anchor.price)) {
                expand(px0, y);
                expand(px1, y);
                expand(x, py0);
                expand(x, py1);
            }
        }
        ShapeKind::HorizontalRay { anchor } => {
            if let (Some(x), Some(y)) = (time_to_x(anchor.timestamp), value_to_y(anchor.price)) {
                expand(x.max(px0), y);
                expand(px1, y);
            }
        }
        ShapeKind::TrendLine {
            start,
            end,
            extend_left,
            extend_right,
            ..
        } => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                time_to_x(start.timestamp),
                value_to_y(start.price),
                time_to_x(end.timestamp),
                value_to_y(end.price),
            ) {
                expand(x0, y0);
                expand(x1, y1);
                if *extend_left {
                    expand(px0, y0);
                }
                if *extend_right {
                    expand(px1, y1);
                }
            }
        }
        ShapeKind::Rect { start, end, .. }
        | ShapeKind::FibRetracement { start, end, .. }
        | ShapeKind::PriceDateRange { start, end, .. }
        | ShapeKind::PriceRange { start, end, .. }
        | ShapeKind::DateRange { start, end, .. }
        | ShapeKind::Arrow { start, end, .. }
        | ShapeKind::Ellipse { start, end, .. } => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                time_to_x(start.timestamp),
                value_to_y(start.price),
                time_to_x(end.timestamp),
                value_to_y(end.price),
            ) {
                expand(x0, y0);
                expand(x1, y1);
            }
        }
        ShapeKind::ParallelChannel {
            start,
            end,
            offset_price,
            ..
        } => {
            if let (Some(x0), Some(x1)) = (time_to_x(start.timestamp), time_to_x(end.timestamp)) {
                for (x, p) in [
                    (x0, start.price),
                    (x1, end.price),
                    (x0, start.price + *offset_price),
                    (x1, end.price + *offset_price),
                ] {
                    if let Some(y) = value_to_y(p) {
                        expand(x, y);
                    }
                }
            }
        }
        ShapeKind::FibExtension {
            start,
            end,
            retracement,
            ..
        } => {
            for a in [start, end, retracement] {
                if let (Some(x), Some(y)) = (time_to_x(a.timestamp), value_to_y(a.price)) {
                    expand(x, y);
                }
            }
        }
        ShapeKind::TextCallout { anchor, leader, .. } => {
            if let (Some(x), Some(y)) = (time_to_x(anchor.timestamp), value_to_y(anchor.price)) {
                expand(x, y - 10.0);
                expand(x + 40.0, y + 10.0);
            }
            if let Some(l) = leader
                && let (Some(x), Some(y)) = (time_to_x(l.timestamp), value_to_y(l.price))
            {
                expand(x, y);
            }
        }
        ShapeKind::RiskReward {
            entry,
            stop_loss,
            take_profit,
            ..
        } => {
            if let (Some(x0), Some(x1), Some(ye), Some(ys), Some(yt)) = (
                time_to_x(entry.timestamp),
                time_to_x(take_profit.timestamp),
                value_to_y(entry.price),
                value_to_y(stop_loss.price),
                value_to_y(take_profit.price),
            ) {
                expand(x0, ye);
                expand(x1, ye);
                expand(x0, ys);
                expand(x1, yt);
            }
        }
        ShapeKind::Triangle { a, b, c, .. } => {
            for pt in [a, b, c] {
                if let (Some(x), Some(y)) = (time_to_x(pt.timestamp), value_to_y(pt.price)) {
                    expand(x, y);
                }
            }
        }
        ShapeKind::Polyline { points, .. } | ShapeKind::Brush { points, .. } => {
            for pt in points {
                if let (Some(x), Some(y)) = (time_to_x(pt.timestamp), value_to_y(pt.price)) {
                    expand(x, y);
                }
            }
        }
        ShapeKind::AnchoredVwap {
            anchor_timestamp,
            source,
            ..
        } => {
            if let Some(store) = store {
                for vp in compute_anchored_vwap(store, *anchor_timestamp, *source) {
                    if let (Some(x), Some(y)) = (time_to_x(vp.timestamp), value_to_y(vp.vwap)) {
                        expand(x, y);
                    }
                }
            } else if let Some(x) = time_to_x(*anchor_timestamp) {
                expand(x, py0);
                expand(x, py1);
            }
        }
    }
    if min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite() {
        Some((min_x, min_y, max_x, max_y))
    } else {
        None
    }
}

/// Returns `true` when rect `a` is enclosed inside rect `b` (`(l, t, r, b)`).
pub(super) fn rect_enclosed_or_intersects(
    shape: (f64, f64, f64, f64),
    marquee: (f64, f64, f64, f64),
) -> bool {
    shape.0 >= marquee.0 && shape.2 <= marquee.2 && shape.1 >= marquee.1 && shape.3 <= marquee.3
}

/// Iterative screen-space Ramer–Douglas–Peucker polyline simplification.
/// Returns the surviving indices in strictly ascending order, always keeping
/// the first and last indices when `points.len() >= 2`.
pub(super) fn rdp_simplify_indices(points: &[(f64, f64)], epsilon: f64) -> Vec<usize> {
    let n = points.len();
    if n <= 2 {
        return (0..n).collect();
    }
    let eps = epsilon.max(0.0);
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    let mut stack = Vec::with_capacity(64);
    stack.push((0usize, n - 1));
    while let Some((start, end)) = stack.pop() {
        if end <= start + 1 {
            continue;
        }
        let a = points[start];
        let b = points[end];
        let mut max_dist = -1.0_f64;
        let mut split_idx = start;
        for (i, &p) in points.iter().enumerate().take(end).skip(start + 1) {
            let d = distance_point_to_segment(p, a, b);
            if d > max_dist {
                max_dist = d;
                split_idx = i;
            }
        }
        if max_dist > eps {
            keep[split_idx] = true;
            stack.push((start, split_idx));
            stack.push((split_idx, end));
        }
    }
    keep.into_iter()
        .enumerate()
        .filter_map(|(i, kept)| kept.then_some(i))
        .collect()
}

/// Projects a target window-space `y` back to a domain price using `value_to_y`.
///
/// Exact in 3 calls for linear/percentage/indexed scales, 4 calls for positive
/// logarithmic scales, and falls back to bounded exponential bracketing +
/// bisection for any other monotone scale.
pub(super) fn invert_value_y(
    target_y: f64,
    ref_price: f64,
    ref_y: f64,
    cur_price: f64,
    cur_y: f64,
    value_to_y: impl Fn(f64) -> Option<f64>,
) -> Option<f64> {
    if !target_y.is_finite()
        || !ref_price.is_finite()
        || !ref_y.is_finite()
        || !cur_price.is_finite()
        || !cur_y.is_finite()
    {
        return None;
    }
    if (target_y - ref_y).abs() <= 1e-6 {
        return Some(ref_price);
    }
    if (target_y - cur_y).abs() <= 1e-6 {
        return Some(cur_price);
    }
    let dy = cur_y - ref_y;
    if dy.abs() <= 1e-9 || (cur_price - ref_price).abs() <= 1e-12 {
        return Some(ref_price);
    }
    let t = (target_y - ref_y) / dy;

    // 1. Check linear exactness using midpoint and verify candidate projection.
    let mid_p = ref_price + (cur_price - ref_price) * 0.5;
    if mid_p.is_finite()
        && let Some(mid_y) = value_to_y(mid_p).filter(|y| y.is_finite())
        && (mid_y - (ref_y + (cur_y - ref_y) * 0.5)).abs() <= 1e-3
    {
        let p = ref_price + (cur_price - ref_price) * t;
        if p.is_finite()
            && let Some(y_check) = value_to_y(p).filter(|y| y.is_finite())
            && (y_check - target_y).abs() <= 1e-2
        {
            return Some(p);
        }
    }

    // 2. Check logarithmic exactness for positive prices and verify candidate projection.
    if ref_price > 0.0 && cur_price > 0.0 {
        let log_cand = ref_price * (cur_price / ref_price).powf(t);
        if log_cand.is_finite()
            && log_cand > 0.0
            && let Some(y_check) = value_to_y(log_cand).filter(|y| y.is_finite())
            && (y_check - target_y).abs() <= 1e-2
        {
            return Some(log_cand);
        }
    }

    // 3. Monotone bisection fallback with safe bracket expansion.
    let y_increases = cur_y > ref_y;
    let p_increases = cur_price > ref_price;
    let mut lo_p = ref_price.min(cur_price);
    let mut hi_p = ref_price.max(cur_price);
    let mut lo_y = if p_increases { ref_y } else { cur_y };
    let mut hi_y = if p_increases { cur_y } else { ref_y };
    let ascending_y_with_p = y_increases == p_increases;

    let mut step = (hi_p - lo_p).max(ref_price.abs() * 0.01).max(1e-6);
    if !step.is_finite() {
        return None;
    }
    for _ in 0..16 {
        let below = if ascending_y_with_p {
            target_y < lo_y
        } else {
            target_y > lo_y
        };
        let above = if ascending_y_with_p {
            target_y > hi_y
        } else {
            target_y < hi_y
        };
        if !below && !above {
            break;
        }
        if below {
            let next_lo = lo_p - step;
            if !next_lo.is_finite() {
                break;
            }
            let Some(next_y) = value_to_y(next_lo).filter(|y| y.is_finite()) else {
                break;
            };
            lo_p = next_lo;
            lo_y = next_y;
        } else {
            let next_hi = hi_p + step;
            if !next_hi.is_finite() {
                break;
            }
            let Some(next_y) = value_to_y(next_hi).filter(|y| y.is_finite()) else {
                break;
            };
            hi_p = next_hi;
            hi_y = next_y;
        }
        let next_step = step * 2.0;
        if !next_step.is_finite() {
            break;
        }
        step = next_step;
    }

    for _ in 0..28 {
        let mid = lo_p + (hi_p - lo_p) * 0.5;
        if !mid.is_finite() {
            break;
        }
        let Some(mid_y) = value_to_y(mid).filter(|y| y.is_finite()) else {
            break;
        };
        if (mid_y - target_y).abs() <= 1e-4 {
            return Some(mid);
        }
        let move_lo = if ascending_y_with_p {
            mid_y < target_y
        } else {
            mid_y > target_y
        };
        if move_lo {
            lo_p = mid;
        } else {
            hi_p = mid;
        }
    }
    let final_p = lo_p + (hi_p - lo_p) * 0.5;
    final_p.is_finite().then_some(final_p)
}

/// Projects a target window-space `x` back to a timestamp relative to `(ref_ts, ref_x)`
/// and `(cur_ts, cur_x)`.
pub(super) fn invert_time_x(
    target_x: f64,
    ref_ts: i64,
    ref_x: f64,
    cur_ts: i64,
    cur_x: f64,
) -> i64 {
    if (target_x - ref_x).abs() <= 1e-6 {
        return ref_ts;
    }
    if (target_x - cur_x).abs() <= 1e-6 {
        return cur_ts;
    }
    let dx = cur_x - ref_x;
    if dx.abs() <= 1e-9 || cur_ts == ref_ts {
        return ref_ts;
    }
    let t = (target_x - ref_x) / dx;
    let dt = (i128::from(cur_ts) - i128::from(ref_ts)) as f64;
    let delta = (dt * t).round();
    if !delta.is_finite() {
        return if delta.is_sign_negative() {
            i64::MIN
        } else {
            i64::MAX
        };
    }
    let next = i128::from(ref_ts).saturating_add(delta as i128);
    next.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

/// Snaps `(dx_px, dy_px)` to the nearest 45° screen-space increment preserving
/// radius (`0°`, `45°`, `90°`, `135°`, ...).
pub(super) fn snap_delta_to_45_deg(dx: f64, dy: f64) -> (f64, f64) {
    let dist = dx.hypot(dy);
    if !dist.is_finite() || dist <= 1e-6 {
        return (dx, dy);
    }
    let angle = dy.atan2(dx);
    let step = std::f64::consts::FRAC_PI_4;
    let snapped = (angle / step).round() * step;
    // Exact axis values avoid floating-point drift like 1e-16 on 0/90/180 deg.
    let sector = ((angle / step).round() as i64).rem_euclid(8);
    match sector {
        0 => (dist, 0.0),
        2 => (0.0, dist),
        4 => (-dist, 0.0),
        6 => (0.0, -dist),
        _ => (dist * snapped.cos(), dist * snapped.sin()),
    }
}

/// Screen-space 45° angle lock using `ChartPointerEvent` projections, with a
/// graceful domain fallback when projections are unavailable (e.g. unit tests).
pub(super) fn constrain_line_anchor_with_shift(
    reference: ShapeAnchor,
    snapped: ShapeAnchor,
    event: &ChartPointerEvent,
    shift: bool,
) -> ShapeAnchor {
    if !shift {
        return snapped;
    }
    if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
        event.time_to_x(reference.timestamp),
        event.value_to_y(reference.price),
        event.time_to_x(snapped.timestamp),
        event.value_to_y(snapped.price),
    ) {
        let dx = x1 - x0;
        let dy = y1 - y0;
        if dx.hypot(dy) <= 1e-6 {
            return snapped;
        }
        let step = std::f64::consts::FRAC_PI_4;
        let sector = ((dy.atan2(dx) / step).round() as i64).rem_euclid(8);
        return match sector {
            // Horizontal (0° / 180°): preserve exact cursor timestamp and lock price.
            0 | 4 => ShapeAnchor::new(snapped.timestamp, reference.price),
            // Vertical (90° / 270°): lock timestamp and preserve exact cursor price.
            2 | 6 => ShapeAnchor::new(reference.timestamp, snapped.price),
            // Diagonals (45° / 135° / 225° / 315°): equalize screen |dx| and |dy|.
            _ => {
                let (sdx, sdy) = snap_delta_to_45_deg(dx, dy);
                let tx = x0 + sdx;
                let ty = y0 + sdy;
                let ts = invert_time_x(tx, reference.timestamp, x0, snapped.timestamp, x1);
                let price = invert_value_y(ty, reference.price, y0, snapped.price, y1, |p| {
                    event.value_to_y(p)
                })
                .unwrap_or(snapped.price);
                ShapeAnchor::new(ts, price)
            }
        };
    }
    // Fallback when projections are unavailable.
    let rel_dp = (snapped.price - reference.price).abs() / reference.price.abs().max(1.0);
    if rel_dp <= 0.05 {
        ShapeAnchor::new(snapped.timestamp, reference.price)
    } else {
        ShapeAnchor::new(reference.timestamp, snapped.price)
    }
}

/// Screen-space circle constraint for `Ellipse` when `Shift` is held.
pub(super) fn constrain_ellipse_anchor_with_shift(
    reference: ShapeAnchor,
    snapped: ShapeAnchor,
    event: &ChartPointerEvent,
    shift: bool,
) -> ShapeAnchor {
    if !shift {
        return snapped;
    }
    if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
        event.time_to_x(reference.timestamp),
        event.value_to_y(reference.price),
        event.time_to_x(snapped.timestamp),
        event.value_to_y(snapped.price),
    ) {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let side = dx.abs().max(dy.abs());
        if side <= 1e-6 {
            return snapped;
        }
        let sx = if dx < 0.0 { -side } else { side };
        let sy = if dy < 0.0 { -side } else { side };
        let tx = x0 + sx;
        let ty = y0 + sy;
        let ts = invert_time_x(tx, reference.timestamp, x0, snapped.timestamp, x1);
        let price = invert_value_y(ty, reference.price, y0, snapped.price, y1, |p| {
            event.value_to_y(p)
        })
        .unwrap_or(snapped.price);
        return ShapeAnchor::new(ts, price);
    }
    snapped
}

/// Screen-space dominant-axis lock for whole-shape body drags when `Shift` is held.
pub(super) fn constrain_body_delta_with_shift(
    origin_ts: i64,
    origin_price: f64,
    cur_ts: i64,
    cur_price: f64,
    event: &ChartPointerEvent,
    shift: bool,
) -> (i64, f64) {
    let dt = cur_ts.saturating_sub(origin_ts);
    let dp = cur_price - origin_price;
    if !shift {
        return (dt, dp);
    }
    if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
        event.time_to_x(origin_ts),
        event.value_to_y(origin_price),
        event.time_to_x(cur_ts),
        event.value_to_y(cur_price),
    ) {
        if (x1 - x0).abs() >= (y1 - y0).abs() {
            return (dt, 0.0);
        }
        return (0, dp);
    }
    let price_scale = origin_price.abs().max(1.0);
    if (dp.abs() / price_scale) > 0.02 {
        (0, dp)
    } else {
        (dt, 0.0)
    }
}

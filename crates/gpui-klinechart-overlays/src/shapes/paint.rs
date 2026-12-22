//! Pure geometry, duration formatting, rendering, and hit-testing helpers for
//! [`ShapesPrimitive`](super::ShapesPrimitive).

use gpui_kit::{App, Bounds, Corners, Hsla, PathBuilder, Pixels, Window, fill, point, px, size};
use gpui_klinechart::{LinePattern, PrimitivePaintContext};

use crate::color::contrasting_text_color_over;
use crate::error::ShapeId;
use crate::stroke::{bounds_contains, paint_horizontal_line, paint_pill_label, paint_segment};

use super::{
    CHANNEL_DEFAULT_FILL_ALPHA, LINE_HIT_TOLERANCE, PRICE_DATE_RANGE_DEFAULT_FILL_ALPHA,
    RECT_DEFAULT_FILL_ALPHA, RISK_REWARD_DEFAULT_FILL_ALPHA, ShapeAnchor, ShapeEntity, ShapeKind,
    ShapeStyle, TIME_AXIS_TAG_GAP,
};

fn resolved_label_font_size(style: &ShapeStyle, ctx: &PrimitivePaintContext<'_>) -> f32 {
    style
        .label_font_size
        .unwrap_or_else(|| (ctx.style().label_font_size - 1.0).max(9.0))
}

fn resolved_label_color(style: &ShapeStyle, bg: Hsla, ctx: &PrimitivePaintContext<'_>) -> Hsla {
    style
        .label_color
        .map(|c| ctx.resolve_color(c))
        .unwrap_or_else(|| contrasting_text_color_over(bg, ctx.palette().panel_background))
}

fn resolve_zone_fill(
    explicit: Option<gpui_klinechart::Color>,
    fallback: Hsla,
    fill_alpha: Option<u8>,
    default_alpha: f32,
    multiply_default: bool,
    ctx: &PrimitivePaintContext<'_>,
) -> Hsla {
    match explicit {
        Some(c) => {
            let mut h = ctx.resolve_color(c);
            if let Some(a) = fill_alpha {
                h.a = f32::from(a) / 255.0;
            }
            h
        }
        None => {
            let mut h = fallback;
            if let Some(a) = fill_alpha {
                h.a = f32::from(a) / 255.0;
            } else if multiply_default {
                h.a *= default_alpha;
            } else {
                h.a = default_alpha;
            }
            h
        }
    }
}

pub(super) fn format_risk_reward_badge(
    entry: f64,
    stop_loss: f64,
    take_profit: f64,
    is_long: bool,
) -> String {
    let dir = if is_long { 1.0 } else { -1.0 };
    let risk = (entry - stop_loss) * dir;
    let reward = (take_profit - entry) * dir;
    let rr_part =
        if risk.is_finite() && reward.is_finite() && risk > 1e-12 && (reward / risk).is_finite() {
            format!("R:R {:.2}", reward / risk)
        } else {
            "R:R —".to_owned()
        };
    if entry.is_finite() && entry.abs() > 1e-12 && reward.is_finite() && risk.is_finite() {
        let target_pct = (reward / entry) * 100.0;
        let stop_pct = (risk / entry) * 100.0;
        if target_pct.is_finite() && stop_pct.is_finite() {
            return format!("{rr_part} · T {target_pct:+.2}% · S {stop_pct:.2}%");
        }
    }
    rr_part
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

fn fib_extension_right(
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

pub(super) fn push_time_axis_pair(
    shape_id: ShapeId,
    ts_a: i64,
    ts_b: i64,
    time_span: (f64, f64),
    accent: Hsla,
    ctx: &PrimitivePaintContext<'_>,
    out: &mut Vec<(ShapeId, f64, String, Hsla)>,
) {
    let (time_x, time_right) = time_span;
    let mut visible_anchors: Vec<(f64, String)> = Vec::with_capacity(2);
    for ts in if ts_a == ts_b {
        [Some(ts_a), None]
    } else {
        [Some(ts_a), Some(ts_b)]
    }
    .into_iter()
    .flatten()
    {
        if let Some(x) = ctx.timestamp_to_x(ts)
            && x >= time_x
            && x <= time_right
        {
            visible_anchors.push((x, ctx.format_time(ts)));
        }
    }
    if visible_anchors.len() == 1 {
        let (x, label) = visible_anchors.remove(0);
        out.push((shape_id, x, label, accent));
    } else if visible_anchors.len() == 2 {
        if visible_anchors[0].0 > visible_anchors[1].0 {
            visible_anchors.swap(0, 1);
        }
        let (x0, label0) = visible_anchors.remove(0);
        let (x1, label1) = visible_anchors.remove(0);
        let w0 = f32::from(ctx.time_axis_tag_bounds(x0, &label0).size.width) as f64;
        let w1 = f32::from(ctx.time_axis_tag_bounds(x1, &label1).size.width) as f64;
        let (c0, opt_c1) =
            resolve_horizontal_pill_pair(x0, w0, x1, w1, time_x, time_right, TIME_AXIS_TAG_GAP);
        out.push((shape_id, c0, label0, accent));
        if let Some(c1) = opt_c1 {
            out.push((shape_id, c1, label1, accent));
        }
    }
}

pub(super) fn shape_accent_color(entity: &ShapeEntity, ctx: &PrimitivePaintContext<'_>) -> Hsla {
    entity
        .style
        .color
        .map(|c| ctx.resolve_color(c))
        .unwrap_or_else(|| match &entity.kind {
            ShapeKind::PriceDateRange { start, end, .. } => {
                if end.price >= start.price {
                    ctx.palette().up_candle
                } else {
                    ctx.palette().down_candle
                }
            }
            ShapeKind::RiskReward { is_long, .. } => {
                if *is_long {
                    ctx.palette().up_candle
                } else {
                    ctx.palette().down_candle
                }
            }
            _ => ctx.palette().text,
        })
}

pub(super) fn apply_highlight_alpha(mut color: Hsla, alpha: u8) -> Hsla {
    color.a = (color.a * (f32::from(alpha) / 255.0)).clamp(0.0, 1.0);
    color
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

pub(super) fn format_elapsed_duration(delta_ms: u64) -> String {
    if delta_ms >= 86_400_000 {
        let days = delta_ms / 86_400_000;
        let hours = (delta_ms % 86_400_000) / 3_600_000;
        if hours > 0 {
            format!("{days}d {hours}h")
        } else {
            format!("{days}d")
        }
    } else if delta_ms >= 3_600_000 {
        let hours = delta_ms / 3_600_000;
        let mins = (delta_ms % 3_600_000) / 60_000;
        if mins > 0 {
            format!("{hours}h {mins}m")
        } else {
            format!("{hours}h")
        }
    } else if delta_ms >= 60_000 {
        let mins = delta_ms / 60_000;
        let secs = (delta_ms % 60_000) / 1_000;
        if secs > 0 {
            format!("{mins}m {secs}s")
        } else {
            format!("{mins}m")
        }
    } else if delta_ms >= 1_000 {
        let secs = delta_ms / 1_000;
        let ms = delta_ms % 1_000;
        if ms > 0 {
            format!("{secs}.{ms:03}s")
        } else {
            format!("{secs}s")
        }
    } else {
        format!("{delta_ms}ms")
    }
}

fn price_date_range_lines(
    ctx: &PrimitivePaintContext<'_>,
    start: ShapeAnchor,
    end: ShapeAnchor,
    show_price_delta: bool,
    show_percent: bool,
    show_bars: bool,
    show_duration: bool,
) -> Vec<String> {
    let mut lines = Vec::with_capacity(2);
    let delta = end.price - start.price;
    let sign = if delta >= 0.0 { "+" } else { "-" };
    let mut line1 = Vec::with_capacity(2);
    if show_price_delta {
        line1.push(format!("{sign}{}", ctx.format_raw_value(delta.abs())));
    }
    if show_percent {
        let pct = if start.price.abs() > 1e-12 {
            (delta / start.price) * 100.0
        } else {
            0.0
        };
        line1.push(format!("({pct:+.2}%)"));
    }
    if !line1.is_empty() {
        lines.push(line1.join(" "));
    }

    let mut line2 = Vec::with_capacity(2);
    if show_bars {
        let model = ctx.model();
        let i0 = model.view_lower_bound_timestamp(start.timestamp);
        let i1 = model.view_lower_bound_timestamp(end.timestamp);
        let bars = i1.abs_diff(i0);
        let noun = if bars == 1 { "bar" } else { "bars" };
        line2.push(format!("{bars} {noun}"));
    }
    if show_duration {
        line2.push(format_elapsed_duration(
            end.timestamp.abs_diff(start.timestamp),
        ));
    }
    if !line2.is_empty() {
        lines.push(line2.join(" · "));
    }
    lines
}

#[allow(clippy::too_many_arguments)]
fn price_date_range_card_bounds(
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
    place_below: bool,
    lines: &[String],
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
    let card_h = line_h * lines.len() as f64 + 8.0;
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

fn extend_segment_to_bounds(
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

fn distance_point_to_segment(px_pt: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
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

pub(super) fn callout_box_dimensions(text_w: f64, font_size: f32) -> (f64, f64) {
    let line_h = f64::from(font_size * 1.25);
    (text_w + 12.0, line_h + 4.0)
}

fn callout_box_bounds(
    anchor_x: f64,
    anchor_y: f64,
    text: &str,
    font_size: f32,
    ctx: &PrimitivePaintContext<'_>,
) -> Bounds<Pixels> {
    let text_w = ctx.measure_text_width(text, font_size);
    let (w, h) = callout_box_dimensions(text_w, font_size);
    Bounds::new(
        point(px(anchor_x as f32), px((anchor_y - h * 0.5) as f32)),
        size(px(w as f32), px(h as f32)),
    )
}

#[allow(clippy::too_many_arguments)]
fn paint_fib_levels(
    base_price: f64,
    span: f64,
    levels: &[f64],
    left: f64,
    right: f64,
    style: &ShapeStyle,
    stroke_color: Hsla,
    font_size: f32,
    ctx: &PrimitivePaintContext<'_>,
    window: &mut Window,
    cx: &mut App,
) {
    let plot = ctx.plot_bounds();
    let plot_x0 = f32::from(plot.origin.x) as f64;
    let plot_y0 = f32::from(plot.origin.y) as f64;
    let plot_x1 = plot_x0 + f32::from(plot.size.width) as f64;
    let plot_y1 = plot_y0 + f32::from(plot.size.height) as f64;
    let draw_left = left.max(plot_x0);
    let draw_right = right.min(plot_x1);
    if draw_right <= draw_left {
        return;
    }

    let mut resolved: Vec<(f64, f64, f64)> = Vec::with_capacity(levels.len());
    for &lvl in levels {
        let price = base_price + span * lvl;
        if !price.is_finite() {
            continue;
        }
        let Some(y) = ctx.value_to_y(price) else {
            continue;
        };
        if y.is_finite() {
            resolved.push((lvl, price, y));
        }
    }
    resolved.sort_by(|a, b| a.2.total_cmp(&b.2));

    // Paint subtle translucent zone tint (~6% alpha, alternating 3% for adjacent band clarity).
    let (even_a, odd_a) = match style.fill_alpha {
        Some(a) => {
            let base = f32::from(a) / 255.0;
            (base, base * 0.5)
        }
        None => (0.06, 0.025),
    };
    for (idx, pair) in resolved.windows(2).enumerate() {
        let y_top = pair[0].2.max(plot_y0);
        let y_bottom = pair[1].2.min(plot_y1);
        if y_bottom - y_top <= 0.5 {
            continue;
        }
        let mut zone = stroke_color;
        zone.a *= if idx % 2 == 0 { even_a } else { odd_a };
        window.paint_quad(fill(
            Bounds::new(
                point(px(draw_left as f32), px(y_top as f32)),
                size(
                    px((draw_right - draw_left) as f32),
                    px((y_bottom - y_top) as f32),
                ),
            ),
            zone,
        ));
    }

    let fg = resolved_label_color(style, stroke_color, ctx);
    for (lvl, price, y) in resolved {
        if y < plot_y0 - 20.0 || y > plot_y1 + 20.0 {
            continue;
        }
        paint_horizontal_line(
            window,
            draw_left,
            draw_right,
            y,
            style.width,
            style.pattern,
            stroke_color,
            ctx,
        );
        let lbl = format!("{lvl:.3} ({})", ctx.format_value(price));
        paint_pill_label(
            ctx,
            window,
            cx,
            draw_left + 4.0,
            y - f64::from(font_size * 1.25) - 5.0,
            &lbl,
            font_size,
            stroke_color,
            fg,
        );
    }
}

pub(super) fn paint_shape(
    entity: &ShapeEntity,
    ctx: &PrimitivePaintContext<'_>,
    window: &mut Window,
    cx: &mut App,
) {
    let plot = ctx.plot_bounds();
    let plot_x0 = f32::from(plot.origin.x) as f64;
    let plot_y0 = f32::from(plot.origin.y) as f64;
    let plot_x1 = plot_x0 + f32::from(plot.size.width) as f64;
    let plot_y1 = plot_y0 + f32::from(plot.size.height) as f64;

    let stroke_color = entity
        .style
        .color
        .map(|c| ctx.resolve_color(c))
        .unwrap_or(ctx.palette().text);
    let font_size = resolved_label_font_size(&entity.style, ctx);

    match &entity.kind {
        ShapeKind::TrendLine {
            start,
            end,
            extend_left,
            extend_right,
        } => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
                ctx.timestamp_to_x(end.timestamp),
                ctx.value_to_y(end.price),
            ) {
                let (sx, sy, ex, ey) =
                    extend_segment_to_bounds(x0, y0, x1, y1, *extend_left, *extend_right, plot);
                paint_segment(
                    window,
                    sx,
                    sy,
                    ex,
                    ey,
                    entity.style.width,
                    entity.style.pattern,
                    stroke_color,
                    plot,
                );
                if let Some(ref label) = entity.style.label
                    && !label.is_empty()
                {
                    let fg = resolved_label_color(&entity.style, stroke_color, ctx);
                    paint_pill_label(
                        ctx,
                        window,
                        cx,
                        (x0 + x1) * 0.5 + 4.0,
                        (y0 + y1) * 0.5 - 18.0,
                        label,
                        font_size,
                        stroke_color,
                        fg,
                    );
                }
            }
        }
        ShapeKind::HorizontalRay { anchor } => {
            if let (Some(x0), Some(y)) = (
                ctx.timestamp_to_x(anchor.timestamp),
                ctx.value_to_y(anchor.price),
            ) {
                paint_horizontal_line(
                    window,
                    x0.max(plot_x0),
                    plot_x1,
                    y,
                    entity.style.width,
                    entity.style.pattern,
                    stroke_color,
                    ctx,
                );
                if let Some(ref label) = entity.style.label
                    && !label.is_empty()
                {
                    let fg = resolved_label_color(&entity.style, stroke_color, ctx);
                    paint_pill_label(
                        ctx,
                        window,
                        cx,
                        x0.max(plot_x0) + 6.0,
                        y - 20.0,
                        label,
                        font_size,
                        stroke_color,
                        fg,
                    );
                }
            }
        }
        ShapeKind::HorizontalLine { price } => {
            if let Some(y) = ctx.value_to_y(*price) {
                paint_horizontal_line(
                    window,
                    plot_x0,
                    plot_x1,
                    y,
                    entity.style.width,
                    entity.style.pattern,
                    stroke_color,
                    ctx,
                );
                if let Some(ref label) = entity.style.label
                    && !label.is_empty()
                {
                    let fg = resolved_label_color(&entity.style, stroke_color, ctx);
                    paint_pill_label(
                        ctx,
                        window,
                        cx,
                        plot_x0 + 6.0,
                        y - 20.0,
                        label,
                        font_size,
                        stroke_color,
                        fg,
                    );
                }
            }
        }
        ShapeKind::VerticalLine { timestamp } => {
            if let Some(x) = ctx.timestamp_to_x(*timestamp) {
                let snapped_x = ctx.snap(x);
                paint_segment(
                    window,
                    snapped_x,
                    plot_y0,
                    snapped_x,
                    plot_y1,
                    entity.style.width,
                    entity.style.pattern,
                    stroke_color,
                    plot,
                );
                if let Some(ref label) = entity.style.label
                    && !label.is_empty()
                {
                    let fg = resolved_label_color(&entity.style, stroke_color, ctx);
                    paint_pill_label(
                        ctx,
                        window,
                        cx,
                        snapped_x + 4.0,
                        plot_y0 + 6.0,
                        label,
                        font_size,
                        stroke_color,
                        fg,
                    );
                }
            }
        }
        ShapeKind::Rect {
            start,
            end,
            fill_color,
            border_color,
            border_width,
        } => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
                ctx.timestamp_to_x(end.timestamp),
                ctx.value_to_y(end.price),
            ) {
                let left = x0.min(x1);
                let top = y0.min(y1);
                let w = (x1 - x0).abs().max(1.0);
                let h = (y1 - y0).abs().max(1.0);
                let fill_hsla = resolve_zone_fill(
                    *fill_color,
                    stroke_color,
                    entity.style.fill_alpha,
                    RECT_DEFAULT_FILL_ALPHA,
                    true,
                    ctx,
                );
                let border_hsla = border_color
                    .map(|c| ctx.resolve_color(c))
                    .unwrap_or(stroke_color);
                window.paint_quad(fill(
                    Bounds::new(
                        point(px(left as f32), px(top as f32)),
                        size(px(w as f32), px(h as f32)),
                    ),
                    fill_hsla,
                ));
                let right = left + w;
                let bottom = top + h;
                paint_segment(
                    window,
                    left,
                    top,
                    right,
                    top,
                    *border_width,
                    entity.style.pattern,
                    border_hsla,
                    plot,
                );
                paint_segment(
                    window,
                    right,
                    top,
                    right,
                    bottom,
                    *border_width,
                    entity.style.pattern,
                    border_hsla,
                    plot,
                );
                paint_segment(
                    window,
                    right,
                    bottom,
                    left,
                    bottom,
                    *border_width,
                    entity.style.pattern,
                    border_hsla,
                    plot,
                );
                paint_segment(
                    window,
                    left,
                    bottom,
                    left,
                    top,
                    *border_width,
                    entity.style.pattern,
                    border_hsla,
                    plot,
                );
                if let Some(ref label) = entity.style.label
                    && !label.is_empty()
                {
                    let fg = resolved_label_color(&entity.style, border_hsla, ctx);
                    paint_pill_label(
                        ctx,
                        window,
                        cx,
                        left + 4.0,
                        top + 4.0,
                        label,
                        font_size,
                        border_hsla,
                        fg,
                    );
                }
            }
        }
        ShapeKind::ParallelChannel {
            start,
            end,
            offset_price,
            fill_color,
        } => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1), Some(y2), Some(y3)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
                ctx.timestamp_to_x(end.timestamp),
                ctx.value_to_y(end.price),
                ctx.value_to_y(start.price + *offset_price),
                ctx.value_to_y(end.price + *offset_price),
            ) {
                let fill_hsla = resolve_zone_fill(
                    *fill_color,
                    stroke_color,
                    entity.style.fill_alpha,
                    CHANNEL_DEFAULT_FILL_ALPHA,
                    true,
                    ctx,
                );
                let mut builder = PathBuilder::fill();
                builder.move_to(point(px(x0 as f32), px(y0 as f32)));
                builder.line_to(point(px(x1 as f32), px(y1 as f32)));
                builder.line_to(point(px(x1 as f32), px(y3 as f32)));
                builder.line_to(point(px(x0 as f32), px(y2 as f32)));
                builder.close();
                if let Ok(path) = builder.build() {
                    window.paint_path(path, fill_hsla);
                }
                paint_segment(
                    window,
                    x0,
                    y0,
                    x1,
                    y1,
                    entity.style.width,
                    entity.style.pattern,
                    stroke_color,
                    plot,
                );
                paint_segment(
                    window,
                    x0,
                    y2,
                    x1,
                    y3,
                    entity.style.width,
                    entity.style.pattern,
                    stroke_color,
                    plot,
                );
                if let Some(ref label) = entity.style.label
                    && !label.is_empty()
                {
                    let fg = resolved_label_color(&entity.style, stroke_color, ctx);
                    paint_pill_label(
                        ctx,
                        window,
                        cx,
                        (x0 + x1) * 0.5 + 4.0,
                        (y0 + y1) * 0.5 - 18.0,
                        label,
                        font_size,
                        stroke_color,
                        fg,
                    );
                }
            }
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
                paint_fib_levels(
                    end.price,
                    start.price - end.price,
                    levels,
                    left,
                    right,
                    &entity.style,
                    stroke_color,
                    font_size,
                    ctx,
                    window,
                    cx,
                );
            }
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
                let leg_pattern = LinePattern::Dashed {
                    dash: 4.0,
                    gap: 4.0,
                };
                let leg_width = entity.style.width.min(1.25);
                paint_segment(
                    window,
                    x_start,
                    y_start,
                    x_end,
                    y_end,
                    leg_width,
                    leg_pattern,
                    stroke_color,
                    plot,
                );
                paint_segment(
                    window,
                    x_end,
                    y_end,
                    x_ret,
                    y_ret,
                    leg_width,
                    leg_pattern,
                    stroke_color,
                    plot,
                );
                let right = fib_extension_right(x_start, x_end, x_ret, plot_x1, *extend_right);
                paint_fib_levels(
                    retracement.price,
                    end.price - start.price,
                    levels,
                    x_ret,
                    right,
                    &entity.style,
                    stroke_color,
                    font_size,
                    ctx,
                    window,
                    cx,
                );
            }
        }
        ShapeKind::TextCallout {
            anchor,
            text,
            fill_color,
        } => {
            if let (Some(x), Some(y)) = (
                ctx.timestamp_to_x(anchor.timestamp),
                ctx.value_to_y(anchor.price),
            ) {
                let bg = fill_color
                    .map(|c| ctx.resolve_color(c))
                    .unwrap_or(ctx.palette().panel_background);
                let fg = entity
                    .style
                    .label_color
                    .or(entity.style.color)
                    .map(|c| ctx.resolve_color(c))
                    .unwrap_or_else(|| {
                        contrasting_text_color_over(bg, ctx.palette().panel_background)
                    });
                let callout_fs = entity
                    .style
                    .label_font_size
                    .unwrap_or(ctx.style().label_font_size);
                let box_bounds = callout_box_bounds(x, y, text, callout_fs, ctx);
                paint_pill_label(
                    ctx,
                    window,
                    cx,
                    f32::from(box_bounds.origin.x) as f64,
                    f32::from(box_bounds.origin.y) as f64,
                    text,
                    callout_fs,
                    bg,
                    fg,
                );
            }
        }
        ShapeKind::PriceDateRange {
            start,
            end,
            fill_color,
            show_price_delta,
            show_percent,
            show_bars,
            show_duration,
        } => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
                ctx.timestamp_to_x(end.timestamp),
                ctx.value_to_y(end.price),
            ) {
                let delta = end.price - start.price;
                let accent = entity
                    .style
                    .color
                    .map(|c| ctx.resolve_color(c))
                    .unwrap_or_else(|| {
                        if delta >= 0.0 {
                            ctx.palette().up_candle
                        } else {
                            ctx.palette().down_candle
                        }
                    });
                let fill_hsla = resolve_zone_fill(
                    *fill_color,
                    accent,
                    entity.style.fill_alpha,
                    PRICE_DATE_RANGE_DEFAULT_FILL_ALPHA,
                    false,
                    ctx,
                );
                let left = x0.min(x1);
                let top = y0.min(y1);
                let w = (x1 - x0).abs().max(1.0);
                let h = (y1 - y0).abs().max(1.0);
                let right = left + w;
                let bottom = top + h;
                window.paint_quad(fill(
                    Bounds::new(
                        point(px(left as f32), px(top as f32)),
                        size(px(w as f32), px(h as f32)),
                    ),
                    fill_hsla,
                ));
                let mut border_color = accent;
                border_color.a = (border_color.a * 0.85).clamp(0.0, 1.0);
                paint_segment(
                    window,
                    left,
                    top,
                    right,
                    top,
                    1.0,
                    entity.style.pattern,
                    border_color,
                    plot,
                );
                paint_segment(
                    window,
                    left,
                    bottom,
                    right,
                    bottom,
                    1.0,
                    entity.style.pattern,
                    border_color,
                    plot,
                );
                paint_segment(
                    window,
                    left,
                    top,
                    left,
                    bottom,
                    1.0,
                    entity.style.pattern,
                    border_color,
                    plot,
                );
                paint_segment(
                    window,
                    right,
                    top,
                    right,
                    bottom,
                    1.0,
                    entity.style.pattern,
                    border_color,
                    plot,
                );

                // Internal vertical & horizontal crosshair axes inside the ruler box.
                let mid_x = (left + right) * 0.5;
                let mid_y = (top + bottom) * 0.5;
                paint_segment(
                    window,
                    mid_x,
                    y0,
                    mid_x,
                    y1,
                    1.25,
                    LinePattern::Solid,
                    accent,
                    plot,
                );
                paint_segment(
                    window,
                    x0,
                    mid_y,
                    x1,
                    mid_y,
                    1.25,
                    LinePattern::Solid,
                    accent,
                    plot,
                );

                // Stats card pill.
                let lines = price_date_range_lines(
                    ctx,
                    *start,
                    *end,
                    *show_price_delta,
                    *show_percent,
                    *show_bars,
                    *show_duration,
                );
                if !lines.is_empty() {
                    let card_fs = font_size;
                    let card_bounds = price_date_range_card_bounds(
                        left,
                        right,
                        top,
                        bottom,
                        y1 >= y0,
                        &lines,
                        card_fs,
                        ctx,
                    );
                    let fg = resolved_label_color(&entity.style, accent, ctx);
                    window
                        .paint_quad(fill(card_bounds, accent).corner_radii(Corners::all(px(4.0))));
                    let line_h = f64::from(card_fs * 1.25);
                    let tx = f32::from(card_bounds.origin.x) as f64 + 8.0;
                    let mut ty = f32::from(card_bounds.origin.y) as f64 + 4.0;
                    for line in &lines {
                        let shaped =
                            ctx.shape_text(window, line, card_fs, fg, gpui_kit::FontWeight::MEDIUM);
                        let _ = shaped.paint(
                            point(px(tx as f32), px(ty as f32)),
                            px(line_h as f32),
                            gpui_kit::TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                        ty += line_h;
                    }
                }
            }
        }
        ShapeKind::RiskReward {
            entry,
            stop_loss,
            take_profit,
            is_long,
            profit_fill_color,
            loss_fill_color,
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
                let box_w = right - left;

                let profit_fill = resolve_zone_fill(
                    *profit_fill_color,
                    ctx.palette().up_candle,
                    entity.style.fill_alpha,
                    RISK_REWARD_DEFAULT_FILL_ALPHA,
                    false,
                    ctx,
                );
                let loss_fill = resolve_zone_fill(
                    *loss_fill_color,
                    ctx.palette().down_candle,
                    entity.style.fill_alpha,
                    RISK_REWARD_DEFAULT_FILL_ALPHA,
                    false,
                    ctx,
                );

                let profit_top = y_entry.min(y_tp);
                let profit_h = (y_tp - y_entry).abs();
                if profit_h > 0.5 {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(px(left as f32), px(profit_top as f32)),
                            size(px(box_w as f32), px(profit_h as f32)),
                        ),
                        profit_fill,
                    ));
                }

                let loss_top = y_entry.min(y_sl);
                let loss_h = (y_sl - y_entry).abs();
                if loss_h > 0.5 {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(px(left as f32), px(loss_top as f32)),
                            size(px(box_w as f32), px(loss_h as f32)),
                        ),
                        loss_fill,
                    ));
                }

                let profit_line = profit_fill_color
                    .map(|c| ctx.resolve_color(c))
                    .unwrap_or(ctx.palette().up_candle);
                let loss_line = loss_fill_color
                    .map(|c| ctx.resolve_color(c))
                    .unwrap_or(ctx.palette().down_candle);

                paint_horizontal_line(
                    window,
                    left,
                    right,
                    y_tp,
                    1.0,
                    entity.style.pattern,
                    profit_line,
                    ctx,
                );
                paint_horizontal_line(
                    window,
                    left,
                    right,
                    y_sl,
                    1.0,
                    entity.style.pattern,
                    loss_line,
                    ctx,
                );
                paint_horizontal_line(
                    window,
                    left,
                    right,
                    y_entry,
                    entity.style.width,
                    entity.style.pattern,
                    stroke_color,
                    ctx,
                );

                let badge_text = {
                    let core = format_risk_reward_badge(
                        entry.price,
                        stop_loss.price,
                        take_profit.price,
                        *is_long,
                    );
                    if let Some(ref label) = entity.style.label
                        && !label.is_empty()
                    {
                        format!("{label} · {core}")
                    } else {
                        core
                    }
                };
                let pill_bg = shape_accent_color(entity, ctx);
                let fg = resolved_label_color(&entity.style, pill_bg, ctx);
                let pill_w = ctx.measure_text_width(&badge_text, font_size) + 12.0;
                let pill_h = f64::from(font_size * 1.25) + 4.0;
                let max_x = (plot_x1 - pill_w - 4.0).max(plot_x0 + 4.0);
                let max_y = (plot_y1 - pill_h - 4.0).max(plot_y0 + 4.0);
                let badge_x = ((left + right) * 0.5 - pill_w * 0.5).clamp(plot_x0 + 4.0, max_x);
                let badge_y = (y_entry - pill_h * 0.5).clamp(plot_y0 + 4.0, max_y);
                paint_pill_label(
                    ctx,
                    window,
                    cx,
                    badge_x,
                    badge_y,
                    &badge_text,
                    font_size,
                    pill_bg,
                    fg,
                );
            }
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
                let dx = x1 - x0;
                let dy = y1 - y0;
                let len = dx.hypot(dy);
                if len.is_finite() && len > 1e-6 {
                    let ux = dx / len;
                    let uy = dy / len;
                    let head_len = f64::from(*head_length).min(len);
                    let half_w = head_len * 0.45;
                    let bx = x1 - ux * head_len;
                    let by = y1 - uy * head_len;
                    if len > head_len + 1e-6 {
                        paint_segment(
                            window,
                            x0,
                            y0,
                            bx,
                            by,
                            entity.style.width,
                            entity.style.pattern,
                            stroke_color,
                            plot,
                        );
                    }
                    let px_u = -uy;
                    let py_u = ux;
                    let mut builder = PathBuilder::fill();
                    builder.move_to(point(px(x1 as f32), px(y1 as f32)));
                    builder.line_to(point(
                        px((bx + px_u * half_w) as f32),
                        px((by + py_u * half_w) as f32),
                    ));
                    builder.line_to(point(
                        px((bx - px_u * half_w) as f32),
                        px((by - py_u * half_w) as f32),
                    ));
                    builder.close();
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, stroke_color);
                    }
                    if let Some(ref label) = entity.style.label
                        && !label.is_empty()
                    {
                        let fg = resolved_label_color(&entity.style, stroke_color, ctx);
                        paint_pill_label(
                            ctx,
                            window,
                            cx,
                            (x0 + x1) * 0.5 + 4.0,
                            (y0 + y1) * 0.5 - 18.0,
                            label,
                            font_size,
                            stroke_color,
                            fg,
                        );
                    }
                }
            }
        }
        ShapeKind::Polyline { points, closed } => {
            if points.len() >= 2 {
                let mut first_valid: Option<(f64, f64)> = None;
                for pair in points.windows(2) {
                    if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                        ctx.timestamp_to_x(pair[0].timestamp),
                        ctx.value_to_y(pair[0].price),
                        ctx.timestamp_to_x(pair[1].timestamp),
                        ctx.value_to_y(pair[1].price),
                    ) {
                        if first_valid.is_none() {
                            first_valid = Some((x0, y0));
                        }
                        paint_segment(
                            window,
                            x0,
                            y0,
                            x1,
                            y1,
                            entity.style.width,
                            entity.style.pattern,
                            stroke_color,
                            plot,
                        );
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
                    paint_segment(
                        window,
                        x0,
                        y0,
                        x1,
                        y1,
                        entity.style.width,
                        entity.style.pattern,
                        stroke_color,
                        plot,
                    );
                }
                if let Some((lx, ly)) = first_valid
                    && let Some(ref label) = entity.style.label
                    && !label.is_empty()
                {
                    let fg = resolved_label_color(&entity.style, stroke_color, ctx);
                    paint_pill_label(
                        ctx,
                        window,
                        cx,
                        lx + 4.0,
                        ly - 20.0,
                        label,
                        font_size,
                        stroke_color,
                        fg,
                    );
                }
            }
        }
    }
}

pub(super) fn paint_handles(
    window: &mut Window,
    handles: &[(f64, f64)],
    radius: f64,
    border: Hsla,
    fill_inner: Hsla,
) {
    let outer_d = (radius * 2.0) as f32;
    let inner_r = (radius - 1.5).max(0.5);
    let inner_d = (inner_r * 2.0) as f32;
    for &(hx, hy) in handles {
        window.paint_quad(
            fill(
                Bounds::new(
                    point(px((hx - radius) as f32), px((hy - radius) as f32)),
                    size(px(outer_d), px(outer_d)),
                ),
                border,
            )
            .corner_radii(Corners::all(px(radius as f32))),
        );
        window.paint_quad(
            fill(
                Bounds::new(
                    point(px((hx - inner_r) as f32), px((hy - inner_r) as f32)),
                    size(px(inner_d), px(inner_d)),
                ),
                fill_inner,
            )
            .corner_radii(Corners::all(px(inner_r as f32))),
        );
    }
}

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
        ShapeKind::ParallelChannel {
            start,
            end,
            offset_price,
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
                if distance_point_to_segment(pt, (x0, y0), (x1, y1)) <= LINE_HIT_TOLERANCE
                    || distance_point_to_segment(pt, (x0, y2), (x1, y3)) <= LINE_HIT_TOLERANCE
                {
                    return true;
                }
                let min_x = x0.min(x1);
                let max_x = x0.max(x1);
                if pt.0 >= min_x && pt.0 <= max_x && (x1 - x0).abs() > 1e-6 {
                    let t = (pt.0 - x0) / (x1 - x0);
                    let rail_a = y0 + (y1 - y0) * t;
                    let rail_b = y2 + (y3 - y2) * t;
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
        ShapeKind::TextCallout { anchor, text, .. } => {
            if let (Some(x), Some(y)) = (
                ctx.timestamp_to_x(anchor.timestamp),
                ctx.value_to_y(anchor.price),
            ) {
                let callout_fs = entity
                    .style
                    .label_font_size
                    .unwrap_or(ctx.style().label_font_size);
                return bounds_contains(callout_box_bounds(x, y, text, callout_fs, ctx), pt);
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
                let lines = price_date_range_lines(
                    ctx,
                    *start,
                    *end,
                    *show_price_delta,
                    *show_percent,
                    *show_bars,
                    *show_duration,
                );
                if !lines.is_empty() {
                    let card_fs = resolved_label_font_size(&entity.style, ctx);
                    let card = price_date_range_card_bounds(
                        left,
                        right,
                        top,
                        bottom,
                        y1 >= y0,
                        &lines,
                        card_fs,
                        ctx,
                    );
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
                let badge_text = {
                    let core = format_risk_reward_badge(
                        entry.price,
                        stop_loss.price,
                        take_profit.price,
                        *is_long,
                    );
                    if let Some(ref label) = entity.style.label
                        && !label.is_empty()
                    {
                        format!("{label} · {core}")
                    } else {
                        core
                    }
                };
                let pill_w = ctx.measure_text_width(&badge_text, font_size) + 12.0;
                let pill_h = f64::from(font_size * 1.25) + 4.0;
                let max_x = (plot_x1 - pill_w - 4.0).max(plot_x0 + 4.0);
                let max_y = (plot_y1 - pill_h - 4.0).max(plot_y0 + 4.0);
                let badge_x = ((left + right) * 0.5 - pill_w * 0.5).clamp(plot_x0 + 4.0, max_x);
                let badge_y = (y_entry - pill_h * 0.5).clamp(plot_y0 + 4.0, max_y);
                let badge_bounds = Bounds::new(
                    point(px(badge_x as f32), px(badge_y as f32)),
                    size(px(pill_w as f32), px(pill_h as f32)),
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
    }
}

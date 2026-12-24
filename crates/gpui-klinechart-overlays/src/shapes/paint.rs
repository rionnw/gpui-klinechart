//! Batched rendering helpers for [`ShapesPrimitive`](super::ShapesPrimitive),
//! hover halos, marquee selection boxes, ephemeral `Shift+Click` measure
//! overlays, and axis tags/highlights.

use gpui_kit::{
    App, Bounds, Corners, FontWeight, Hsla, PathBuilder, TextAlign, Window, fill, point, px, size,
};
use gpui_klinechart::{Color, LinePattern, PrimitivePaintContext};

use crate::color::contrasting_text_color_over;
use crate::stroke::{
    paint_horizontal_line, paint_pill_label, paint_polyline, paint_segment, stroke_builder,
};

use super::geometry::{
    RangeLines, StackBuf, callout_box_bounds, callout_multiline_dimensions, compute_anchored_vwap,
    extend_segment_to_bounds, fib_extension_right, format_range_lines, format_trend_stats_into,
    range_card_bounds, resolve_horizontal_pill_pair, risk_reward_badge_bounds,
    sample_ellipse_points,
};
use super::types::{
    CHANNEL_DEFAULT_FILL_ALPHA, ELLIPSE_SEGMENTS, HIGHLIGHTER_ALPHA, HIGHLIGHTER_MIN_WIDTH,
    MEASURE_ACCENT_HEX, MEASURE_DEFAULT_FILL_ALPHA, MarqueeSelection, MeasureOverlay,
    PRICE_DATE_RANGE_DEFAULT_FILL_ALPHA, RECT_DEFAULT_FILL_ALPHA, RISK_REWARD_DEFAULT_FILL_ALPHA,
    ShapeEntity, ShapeKind, ShapeStyle, TIME_AXIS_TAG_GAP,
};

const MAX_ANALYTIC_ELLIPSE_RADIUS: f64 = 1e5;

fn build_ellipse_path(
    mut builder: PathBuilder,
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
) -> Option<gpui_kit::Path> {
    let radii = point(px(rx as f32), px(ry as f32));
    let left = point(px((cx - rx) as f32), px(cy as f32));
    let right = point(px((cx + rx) as f32), px(cy as f32));
    builder.move_to(left);
    builder.arc_to(radii, px(0.0), false, true, right);
    builder.arc_to(radii, px(0.0), false, true, left);
    builder.close();
    builder.build().ok()
}

fn approx_ellipse_perimeter(rx: f64, ry: f64) -> f64 {
    let h = ((rx - ry) / (rx + ry)).powi(2);
    std::f64::consts::PI * (rx + ry) * (1.0 + (3.0 * h) / (10.0 + (4.0 - 3.0 * h).sqrt()))
}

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
    explicit: Option<Color>,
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

pub(super) fn measure_accent_color(ctx: &PrimitivePaintContext<'_>) -> Hsla {
    ctx.resolve_color(Color::from_rgb_hex(MEASURE_ACCENT_HEX))
}

pub(super) fn shape_accent_color(entity: &ShapeEntity, ctx: &PrimitivePaintContext<'_>) -> Hsla {
    entity
        .style
        .color
        .map(|c| ctx.resolve_color(c))
        .unwrap_or_else(|| match &entity.kind {
            ShapeKind::PriceDateRange { start, end, .. }
            | ShapeKind::PriceRange { start, end, .. } => {
                if end.price >= start.price {
                    ctx.palette().up_candle
                } else {
                    ctx.palette().down_candle
                }
            }
            ShapeKind::DateRange { .. } => {
                ctx.resolve_color(Color::from_rgb_hex(MEASURE_ACCENT_HEX))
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

pub(super) fn push_time_axis_pair(
    record_idx: usize,
    ts_a: i64,
    ts_b: i64,
    time_span: (f64, f64),
    accent: Hsla,
    ctx: &PrimitivePaintContext<'_>,
    out: &mut Vec<(usize, f64, String, Hsla)>,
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
        out.push((record_idx, x, label, accent));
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
        out.push((record_idx, c0, label0, accent));
        if let Some(c1) = opt_c1 {
            out.push((record_idx, c1, label1, accent));
        }
    }
}

fn paint_arrow_head(
    window: &mut Window,
    tip: (f64, f64),
    from: (f64, f64),
    head_len: f64,
    color: Hsla,
) {
    let dx = tip.0 - from.0;
    let dy = tip.1 - from.1;
    let len = dx.hypot(dy);
    if !len.is_finite() || len <= 1e-6 {
        return;
    }
    let ux = dx / len;
    let uy = dy / len;
    let h = head_len.min(len);
    let half_w = h * 0.45;
    let bx = tip.0 - ux * h;
    let by = tip.1 - uy * h;
    let px_u = -uy;
    let py_u = ux;
    let mut builder = PathBuilder::fill();
    builder.move_to(point(px(tip.0 as f32), px(tip.1 as f32)));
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
        window.paint_path(path, color);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_range_card(
    ctx: &PrimitivePaintContext<'_>,
    window: &mut Window,
    cx: &mut App,
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
    place_below: bool,
    lines: &RangeLines,
    font_size: f32,
    bg: Hsla,
    fg: Hsla,
) {
    if lines.is_empty() {
        return;
    }
    let card_bounds =
        range_card_bounds(left, right, top, bottom, place_below, lines, font_size, ctx);
    window.paint_quad(fill(card_bounds, bg).corner_radii(Corners::all(px(4.0))));
    let line_h = f64::from(font_size * 1.25);
    let tx = f32::from(card_bounds.origin.x) as f64 + 8.0;
    let mut ty = f32::from(card_bounds.origin.y) as f64 + 4.0;
    for line in lines.iter() {
        let shaped = ctx.shape_text(window, line, font_size, fg, FontWeight::MEDIUM);
        let _ = shaped.paint(
            point(px(tx as f32), px(ty as f32)),
            px(line_h as f32),
            TextAlign::Left,
            None,
            window,
            cx,
        );
        ty += line_h;
    }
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

/// Paints a subtle translucent halo behind a hovered shape to telegraph interactivity.
pub(super) fn paint_hover_halo(
    entity: &ShapeEntity,
    ctx: &PrimitivePaintContext<'_>,
    window: &mut Window,
) {
    let mut halo = shape_accent_color(entity, ctx);
    halo.a = (halo.a * 0.22).clamp(0.05, 0.28);
    let halo_w = (entity.style.width + 6.0).max(6.0);
    let plot = ctx.plot_bounds();
    let plot_x0 = f32::from(plot.origin.x) as f64;
    let plot_y0 = f32::from(plot.origin.y) as f64;
    let plot_x1 = plot_x0 + f32::from(plot.size.width) as f64;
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
                paint_segment(
                    window,
                    sx,
                    sy,
                    ex,
                    ey,
                    halo_w,
                    LinePattern::Solid,
                    halo,
                    plot,
                );
            }
        }
        ShapeKind::HorizontalLine { price } => {
            if let Some(y) = ctx.value_to_y(*price) {
                paint_segment(
                    window,
                    plot_x0,
                    y,
                    plot_x1,
                    y,
                    halo_w,
                    LinePattern::Solid,
                    halo,
                    plot,
                );
            }
        }
        ShapeKind::HorizontalRay { anchor } => {
            if let (Some(x), Some(y)) = (
                ctx.timestamp_to_x(anchor.timestamp),
                ctx.value_to_y(anchor.price),
            ) {
                paint_segment(
                    window,
                    x.max(plot_x0),
                    y,
                    plot_x1,
                    y,
                    halo_w,
                    LinePattern::Solid,
                    halo,
                    plot,
                );
            }
        }
        ShapeKind::VerticalLine { timestamp } => {
            if let Some(x) = ctx.timestamp_to_x(*timestamp) {
                paint_segment(
                    window,
                    x,
                    plot_y0,
                    x,
                    plot_y1,
                    halo_w,
                    LinePattern::Solid,
                    halo,
                    plot,
                );
            }
        }
        ShapeKind::CrossLine { anchor } => {
            if let (Some(x), Some(y)) = (
                ctx.timestamp_to_x(anchor.timestamp),
                ctx.value_to_y(anchor.price),
            ) {
                paint_segment(
                    window,
                    plot_x0,
                    y,
                    plot_x1,
                    y,
                    halo_w,
                    LinePattern::Solid,
                    halo,
                    plot,
                );
                paint_segment(
                    window,
                    x,
                    plot_y0,
                    x,
                    plot_y1,
                    halo_w,
                    LinePattern::Solid,
                    halo,
                    plot,
                );
            }
        }
        ShapeKind::Arrow { start, end, .. } => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
                ctx.timestamp_to_x(end.timestamp),
                ctx.value_to_y(end.price),
            ) {
                paint_segment(
                    window,
                    x0,
                    y0,
                    x1,
                    y1,
                    halo_w,
                    LinePattern::Solid,
                    halo,
                    plot,
                );
            }
        }
        ShapeKind::Polyline { points, closed } => {
            let mut pts = Vec::with_capacity(points.len() + usize::from(*closed));
            for p in points {
                if let (Some(x), Some(y)) =
                    (ctx.timestamp_to_x(p.timestamp), ctx.value_to_y(p.price))
                {
                    pts.push((x, y));
                }
            }
            if *closed && pts.len() >= 3 {
                pts.push(pts[0]);
            }
            paint_polyline(window, &pts, halo_w, LinePattern::Solid, halo, plot);
        }
        ShapeKind::Brush {
            points,
            highlighter,
        } => {
            let w = if *highlighter {
                entity.style.width.max(HIGHLIGHTER_MIN_WIDTH) + 6.0
            } else {
                halo_w
            };
            let mut pts = Vec::with_capacity(points.len());
            for p in points {
                if let (Some(x), Some(y)) =
                    (ctx.timestamp_to_x(p.timestamp), ctx.value_to_y(p.price))
                {
                    pts.push((x, y));
                }
            }
            paint_polyline(window, &pts, w, LinePattern::Solid, halo, plot);
        }
        ShapeKind::Rect { start, end, .. } => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
                ctx.timestamp_to_x(end.timestamp),
                ctx.value_to_y(end.price),
            ) {
                let (l, r, t, b) = (x0.min(x1), x0.max(x1), y0.min(y1), y0.max(y1));
                paint_polyline(
                    window,
                    &[(l, t), (r, t), (r, b), (l, b), (l, t)],
                    halo_w,
                    LinePattern::Solid,
                    halo,
                    plot,
                );
            }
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
                let rx = 0.5 * (x1 - x0).abs().max(1.0);
                let ry = 0.5 * (y1 - y0).abs().max(1.0);
                if rx <= MAX_ANALYTIC_ELLIPSE_RADIUS && ry <= MAX_ANALYTIC_ELLIPSE_RADIUS {
                    if let Some(path) =
                        build_ellipse_path(PathBuilder::stroke(px(halo_w)), cx_pt, cy_pt, rx, ry)
                    {
                        window.paint_path(path, halo);
                    }
                } else {
                    let mut ring = [(0.0, 0.0); ELLIPSE_SEGMENTS + 1];
                    sample_ellipse_points(cx_pt, cy_pt, rx, ry, &mut ring);
                    paint_polyline(window, &ring, halo_w, LinePattern::Solid, halo, plot);
                }
            }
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
                paint_polyline(
                    window,
                    &[(ax, ay), (bx, by), (cx_p, cy_p), (ax, ay)],
                    halo_w,
                    LinePattern::Solid,
                    halo,
                    plot,
                );
            }
        }
        _ => {}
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
            show_stats,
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
                let fg = resolved_label_color(&entity.style, stroke_color, ctx);
                if let Some(ref label) = entity.style.label
                    && !label.is_empty()
                {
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
                if *show_stats {
                    let mut buf = StackBuf::<128>::new();
                    format_trend_stats_into(ctx, *start, *end, (x0, y0), (x1, y1), &mut buf);
                    let w = ctx.measure_text_width(buf.as_str(), font_size) + 12.0;
                    let lx = ((x0 + x1) * 0.5 - w * 0.5)
                        .clamp(plot_x0 + 4.0, (plot_x1 - w - 4.0).max(plot_x0 + 4.0));
                    let ly = ((y0 + y1) * 0.5 + 6.0)
                        .clamp(plot_y0 + 4.0, (plot_y1 - 24.0).max(plot_y0 + 4.0));
                    paint_pill_label(
                        ctx,
                        window,
                        cx,
                        lx,
                        ly,
                        buf.as_str(),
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
        ShapeKind::CrossLine { anchor } => {
            if let Some(y) = ctx.value_to_y(anchor.price) {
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
            }
            if let Some(x) = ctx.timestamp_to_x(anchor.timestamp) {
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
                if let (Some(y), Some(label)) =
                    (ctx.value_to_y(anchor.price), entity.style.label.as_ref())
                    && !label.is_empty()
                {
                    let fg = resolved_label_color(&entity.style, stroke_color, ctx);
                    paint_pill_label(
                        ctx,
                        window,
                        cx,
                        snapped_x + 6.0,
                        y - 20.0,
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
                paint_polyline(
                    window,
                    &[
                        (left, top),
                        (right, top),
                        (right, bottom),
                        (left, bottom),
                        (left, top),
                    ],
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
        ShapeKind::Ellipse {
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
                let cx_pt = 0.5 * (x0 + x1);
                let cy_pt = 0.5 * (y0 + y1);
                let rx = 0.5 * (x1 - x0).abs().max(1.0);
                let ry = 0.5 * (y1 - y0).abs().max(1.0);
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
                if rx <= MAX_ANALYTIC_ELLIPSE_RADIUS && ry <= MAX_ANALYTIC_ELLIPSE_RADIUS {
                    if let Some(path) =
                        build_ellipse_path(PathBuilder::fill(), cx_pt, cy_pt, rx, ry)
                    {
                        window.paint_path(path, fill_hsla);
                    }
                    let perimeter = approx_ellipse_perimeter(rx, ry);
                    if let Some(builder) =
                        stroke_builder(*border_width, entity.style.pattern, perimeter)
                        && let Some(path) = build_ellipse_path(builder, cx_pt, cy_pt, rx, ry)
                    {
                        window.paint_path(path, border_hsla);
                    }
                } else {
                    let mut ring = [(0.0, 0.0); ELLIPSE_SEGMENTS + 1];
                    sample_ellipse_points(cx_pt, cy_pt, rx, ry, &mut ring);
                    let mut builder = PathBuilder::fill();
                    builder.move_to(point(px(ring[0].0 as f32), px(ring[0].1 as f32)));
                    for &(px_i, py_i) in &ring[1..ELLIPSE_SEGMENTS] {
                        builder.line_to(point(px(px_i as f32), px(py_i as f32)));
                    }
                    builder.close();
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, fill_hsla);
                    }
                    paint_polyline(
                        window,
                        &ring,
                        *border_width,
                        entity.style.pattern,
                        border_hsla,
                        plot,
                    );
                }
                if let Some(ref label) = entity.style.label
                    && !label.is_empty()
                {
                    let fg = resolved_label_color(&entity.style, border_hsla, ctx);
                    let lbl_w = ctx.measure_text_width(label, font_size) + 12.0;
                    paint_pill_label(
                        ctx,
                        window,
                        cx,
                        cx_pt - lbl_w * 0.5,
                        cy_pt - ry - 20.0,
                        label,
                        font_size,
                        border_hsla,
                        fg,
                    );
                }
            }
        }
        ShapeKind::Triangle {
            a,
            b,
            c,
            fill_color,
            border_color,
            border_width,
        } => {
            if let (Some(ax), Some(ay), Some(bx), Some(by), Some(cx_p), Some(cy_p)) = (
                ctx.timestamp_to_x(a.timestamp),
                ctx.value_to_y(a.price),
                ctx.timestamp_to_x(b.timestamp),
                ctx.value_to_y(b.price),
                ctx.timestamp_to_x(c.timestamp),
                ctx.value_to_y(c.price),
            ) {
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
                let mut builder = PathBuilder::fill();
                builder.move_to(point(px(ax as f32), px(ay as f32)));
                builder.line_to(point(px(bx as f32), px(by as f32)));
                builder.line_to(point(px(cx_p as f32), px(cy_p as f32)));
                builder.close();
                if let Ok(path) = builder.build() {
                    window.paint_path(path, fill_hsla);
                }
                paint_polyline(
                    window,
                    &[(ax, ay), (bx, by), (cx_p, cy_p), (ax, ay)],
                    *border_width,
                    entity.style.pattern,
                    border_hsla,
                    plot,
                );
                if let Some(ref label) = entity.style.label
                    && !label.is_empty()
                {
                    let fg = resolved_label_color(&entity.style, border_hsla, ctx);
                    let lbl_w = ctx.measure_text_width(label, font_size) + 12.0;
                    paint_pill_label(
                        ctx,
                        window,
                        cx,
                        (ax + bx + cx_p) / 3.0 - lbl_w * 0.5,
                        (ay + by + cy_p) / 3.0 - 10.0,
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
            show_midline,
            extend_left,
            extend_right,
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
                let fill_hsla = resolve_zone_fill(
                    *fill_color,
                    stroke_color,
                    entity.style.fill_alpha,
                    CHANNEL_DEFAULT_FILL_ALPHA,
                    true,
                    ctx,
                );
                let mut builder = PathBuilder::fill();
                builder.move_to(point(px(ax0 as f32), px(ay0 as f32)));
                builder.line_to(point(px(ax1 as f32), px(ay1 as f32)));
                builder.line_to(point(px(bx1 as f32), px(by1 as f32)));
                builder.line_to(point(px(bx0 as f32), px(by0 as f32)));
                builder.close();
                if let Ok(path) = builder.build() {
                    window.paint_path(path, fill_hsla);
                }
                paint_segment(
                    window,
                    ax0,
                    ay0,
                    ax1,
                    ay1,
                    entity.style.width,
                    entity.style.pattern,
                    stroke_color,
                    plot,
                );
                paint_segment(
                    window,
                    bx0,
                    by0,
                    bx1,
                    by1,
                    entity.style.width,
                    entity.style.pattern,
                    stroke_color,
                    plot,
                );
                if *show_midline {
                    let mut mid_color = stroke_color;
                    mid_color.a = (mid_color.a * 0.7).clamp(0.0, 1.0);
                    paint_segment(
                        window,
                        0.5 * (ax0 + bx0),
                        0.5 * (ay0 + by0),
                        0.5 * (ax1 + bx1),
                        0.5 * (ay1 + by1),
                        entity.style.width.min(1.25),
                        LinePattern::Dashed {
                            dash: 4.0,
                            gap: 4.0,
                        },
                        mid_color,
                        plot,
                    );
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
                paint_polyline(
                    window,
                    &[(x_start, y_start), (x_end, y_end), (x_ret, y_ret)],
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
            leader,
        } => {
            if let (Some(x), Some(y)) = (
                ctx.timestamp_to_x(anchor.timestamp),
                ctx.value_to_y(anchor.price),
            ) {
                if let Some(l) = leader
                    && let (Some(lx), Some(ly)) =
                        (ctx.timestamp_to_x(l.timestamp), ctx.value_to_y(l.price))
                {
                    paint_segment(
                        window,
                        x,
                        y,
                        lx,
                        ly,
                        entity.style.width.min(1.5),
                        entity.style.pattern,
                        stroke_color,
                        plot,
                    );
                    window.paint_quad(
                        fill(
                            Bounds::new(
                                point(px((lx - 2.5) as f32), px((ly - 2.5) as f32)),
                                size(px(5.0), px(5.0)),
                            ),
                            stroke_color,
                        )
                        .corner_radii(Corners::all(px(2.5))),
                    );
                }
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
                let (_, _, line_h) = callout_multiline_dimensions(text, callout_fs, ctx);
                window.paint_quad(fill(box_bounds, bg).corner_radii(Corners::all(px(3.0))));
                let tx = f32::from(box_bounds.origin.x) as f64 + 6.0;
                let mut ty = f32::from(box_bounds.origin.y) as f64 + 2.0;
                for line in text.split('\n') {
                    let shaped = ctx.shape_text(window, line, callout_fs, fg, FontWeight::MEDIUM);
                    let _ = shaped.paint(
                        point(px(tx as f32), px(ty as f32)),
                        px(line_h as f32),
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                    ty += line_h;
                }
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
                let accent = shape_accent_color(entity, ctx);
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
                paint_polyline(
                    window,
                    &[
                        (left, top),
                        (right, top),
                        (right, bottom),
                        (left, bottom),
                        (left, top),
                    ],
                    1.0,
                    entity.style.pattern,
                    border_color,
                    plot,
                );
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
                let lines = format_range_lines(
                    ctx,
                    *start,
                    *end,
                    *show_price_delta,
                    *show_percent,
                    *show_bars,
                    *show_duration,
                    false,
                );
                let fg = resolved_label_color(&entity.style, accent, ctx);
                paint_range_card(
                    ctx,
                    window,
                    cx,
                    left,
                    right,
                    top,
                    bottom,
                    y1 >= y0,
                    &lines,
                    font_size,
                    accent,
                    fg,
                );
            }
        }
        ShapeKind::PriceRange {
            start,
            end,
            fill_color,
        } => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
                ctx.timestamp_to_x(end.timestamp),
                ctx.value_to_y(end.price),
            ) {
                let accent = shape_accent_color(entity, ctx);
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
                paint_horizontal_line(
                    window,
                    left,
                    right,
                    y0,
                    1.0,
                    entity.style.pattern,
                    accent,
                    ctx,
                );
                paint_horizontal_line(
                    window,
                    left,
                    right,
                    y1,
                    1.0,
                    entity.style.pattern,
                    accent,
                    ctx,
                );
                let mid_x = (left + right) * 0.5;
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
                paint_arrow_head(window, (mid_x, y1), (mid_x, y0), 8.0, accent);
                let lines = format_range_lines(ctx, *start, *end, true, true, false, false, false);
                let fg = resolved_label_color(&entity.style, accent, ctx);
                paint_range_card(
                    ctx,
                    window,
                    cx,
                    left,
                    right,
                    top,
                    bottom,
                    y1 >= y0,
                    &lines,
                    font_size,
                    accent,
                    fg,
                );
            }
        }
        ShapeKind::DateRange {
            start,
            end,
            fill_color,
        } => {
            if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
                ctx.timestamp_to_x(start.timestamp),
                ctx.value_to_y(start.price),
                ctx.timestamp_to_x(end.timestamp),
                ctx.value_to_y(end.price),
            ) {
                let accent = shape_accent_color(entity, ctx);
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
                paint_segment(
                    window,
                    x0,
                    top,
                    x0,
                    bottom,
                    1.0,
                    entity.style.pattern,
                    accent,
                    plot,
                );
                paint_segment(
                    window,
                    x1,
                    top,
                    x1,
                    bottom,
                    1.0,
                    entity.style.pattern,
                    accent,
                    plot,
                );
                let mid_y = (top + bottom) * 0.5;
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
                paint_arrow_head(window, (x1, mid_y), (x0, mid_y), 8.0, accent);
                let lines = format_range_lines(ctx, *start, *end, false, false, true, true, true);
                let fg = resolved_label_color(&entity.style, accent, ctx);
                paint_range_card(
                    ctx,
                    window,
                    cx,
                    left,
                    right,
                    top,
                    bottom,
                    y1 >= y0,
                    &lines,
                    font_size,
                    accent,
                    fg,
                );
            }
        }
        ShapeKind::RiskReward {
            entry,
            stop_loss,
            take_profit,
            is_long,
            profit_fill_color,
            loss_fill_color,
            quantity,
            account_size,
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

                let pill_bg = shape_accent_color(entity, ctx);
                let fg = resolved_label_color(&entity.style, pill_bg, ctx);
                let (badge_bounds, badge_text) = risk_reward_badge_bounds(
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
                paint_pill_label(
                    ctx,
                    window,
                    cx,
                    f32::from(badge_bounds.origin.x) as f64,
                    f32::from(badge_bounds.origin.y) as f64,
                    badge_text.as_str(),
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
                    let head_len = f64::from(*head_length).min(len);
                    let bx = x1 - (dx / len) * head_len;
                    let by = y1 - (dy / len) * head_len;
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
                    paint_arrow_head(window, (x1, y1), (x0, y0), head_len, stroke_color);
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
                let mut screen_pts = Vec::with_capacity(points.len() + usize::from(*closed));
                for p in points {
                    if let (Some(x), Some(y)) =
                        (ctx.timestamp_to_x(p.timestamp), ctx.value_to_y(p.price))
                    {
                        screen_pts.push((x, y));
                    }
                }
                if *closed && screen_pts.len() >= 3 {
                    screen_pts.push(screen_pts[0]);
                }
                paint_polyline(
                    window,
                    &screen_pts,
                    entity.style.width,
                    entity.style.pattern,
                    stroke_color,
                    plot,
                );
                if let Some(&(lx, ly)) = screen_pts.first()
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
        ShapeKind::Brush {
            points,
            highlighter,
        } => {
            if points.len() >= 2 {
                let mut screen_pts = Vec::with_capacity(points.len());
                for p in points {
                    if let (Some(x), Some(y)) =
                        (ctx.timestamp_to_x(p.timestamp), ctx.value_to_y(p.price))
                    {
                        screen_pts.push((x, y));
                    }
                }
                let (width, mut color) = if *highlighter {
                    (entity.style.width.max(HIGHLIGHTER_MIN_WIDTH), stroke_color)
                } else {
                    (entity.style.width, stroke_color)
                };
                if *highlighter {
                    color.a = (color.a * HIGHLIGHTER_ALPHA).clamp(0.0, 1.0);
                }
                paint_polyline(window, &screen_pts, width, LinePattern::Solid, color, plot);
                if let Some(&(lx, ly)) = screen_pts.first()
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
        ShapeKind::AnchoredVwap {
            anchor_timestamp,
            source,
            std_dev_bands,
        } => {
            let vwap_pts = compute_anchored_vwap(ctx.model().store(), *anchor_timestamp, *source);
            if vwap_pts.len() >= 2 {
                let mut main_pts = Vec::with_capacity(vwap_pts.len());
                for vp in &vwap_pts {
                    if let (Some(x), Some(y)) =
                        (ctx.timestamp_to_x(vp.timestamp), ctx.value_to_y(vp.vwap))
                    {
                        main_pts.push((x, y));
                    }
                }
                paint_polyline(
                    window,
                    &main_pts,
                    entity.style.width,
                    entity.style.pattern,
                    stroke_color,
                    plot,
                );
                let mut band_color = stroke_color;
                band_color.a = (band_color.a * 0.6).clamp(0.0, 1.0);
                let band_pattern = LinePattern::Dashed {
                    dash: 4.0,
                    gap: 3.0,
                };
                let mut upper_pts = Vec::with_capacity(vwap_pts.len());
                let mut lower_pts = Vec::with_capacity(vwap_pts.len());
                for &k in std_dev_bands {
                    upper_pts.clear();
                    lower_pts.clear();
                    for vp in &vwap_pts {
                        let Some(x) = ctx.timestamp_to_x(vp.timestamp) else {
                            continue;
                        };
                        let offset = k * vp.std_dev;
                        if let Some(y_hi) = ctx.value_to_y(vp.vwap + offset) {
                            upper_pts.push((x, y_hi));
                        }
                        if let Some(y_lo) = ctx.value_to_y(vp.vwap - offset) {
                            lower_pts.push((x, y_lo));
                        }
                    }
                    paint_polyline(
                        window,
                        &upper_pts,
                        entity.style.width.min(1.0),
                        band_pattern,
                        band_color,
                        plot,
                    );
                    paint_polyline(
                        window,
                        &lower_pts,
                        entity.style.width.min(1.0),
                        band_pattern,
                        band_color,
                        plot,
                    );
                }
                if let Some(&(ax, ay)) = main_pts.first() {
                    let lbl = entity.style.label.as_deref().unwrap_or("AVWAP");
                    if !lbl.is_empty() {
                        let fg = resolved_label_color(&entity.style, stroke_color, ctx);
                        paint_pill_label(
                            ctx,
                            window,
                            cx,
                            ax + 4.0,
                            ay - 20.0,
                            lbl,
                            font_size,
                            stroke_color,
                            fg,
                        );
                    }
                }
            } else if let Some(x) = ctx.timestamp_to_x(*anchor_timestamp) {
                paint_segment(
                    window,
                    x,
                    plot_y0,
                    x,
                    plot_y1,
                    1.0,
                    LinePattern::Dashed {
                        dash: 3.0,
                        gap: 3.0,
                    },
                    stroke_color,
                    plot,
                );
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

pub(super) fn paint_marquee_box(
    window: &mut Window,
    marquee: MarqueeSelection,
    ctx: &PrimitivePaintContext<'_>,
) {
    let (l, t, r, b) = marquee.normalized();
    let w = (r - l).max(1.0);
    let h = (b - t).max(1.0);
    let accent = measure_accent_color(ctx);
    let mut fill_color = accent;
    fill_color.a = 0.14;
    window.paint_quad(fill(
        Bounds::new(
            point(px(l as f32), px(t as f32)),
            size(px(w as f32), px(h as f32)),
        ),
        fill_color,
    ));
    paint_polyline(
        window,
        &[(l, t), (r, t), (r, b), (l, b), (l, t)],
        1.0,
        LinePattern::Dashed {
            dash: 4.0,
            gap: 3.0,
        },
        accent,
        ctx.plot_bounds(),
    );
}

/// Paints the ephemeral TradingView-style `Shift+Click` quick measure ruler.
pub(super) fn paint_measure_overlay(
    measure: MeasureOverlay,
    ctx: &PrimitivePaintContext<'_>,
    window: &mut Window,
    cx: &mut App,
) {
    let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
        ctx.timestamp_to_x(measure.start.timestamp),
        ctx.value_to_y(measure.start.price),
        ctx.timestamp_to_x(measure.end.timestamp),
        ctx.value_to_y(measure.end.price),
    ) else {
        return;
    };
    let plot = ctx.plot_bounds();
    let accent = measure_accent_color(ctx);
    let mut fill_color = accent;
    fill_color.a = MEASURE_DEFAULT_FILL_ALPHA;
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
        fill_color,
    ));
    let mut border = accent;
    border.a = 0.85;
    paint_polyline(
        window,
        &[
            (left, top),
            (right, top),
            (right, bottom),
            (left, bottom),
            (left, top),
        ],
        1.0,
        LinePattern::Solid,
        border,
        plot,
    );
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
    paint_arrow_head(window, (mid_x, y1), (mid_x, y0), 8.0, accent);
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
    paint_arrow_head(window, (x1, mid_y), (x0, mid_y), 8.0, accent);

    let font_size = (ctx.style().label_font_size - 1.0).max(9.0);
    let lines = format_range_lines(
        ctx,
        measure.start,
        measure.end,
        true,
        true,
        true,
        true,
        true,
    );
    let fg = contrasting_text_color_over(accent, ctx.palette().panel_background);
    paint_range_card(
        ctx,
        window,
        cx,
        left,
        right,
        top,
        bottom,
        y1 >= y0,
        &lines,
        font_size,
        accent,
        fg,
    );
}

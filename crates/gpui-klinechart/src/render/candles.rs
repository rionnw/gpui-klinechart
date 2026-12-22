use std::ops::Range;

use gpui_kit::{Bounds, Window, fill, point, px, size};
use gpui_klinechart_core::ValueProjection;

use crate::style::{BarColorOverride, MainSeriesStyle};

use super::conflation::{
    conflation_bucket_center_index, for_each_conflated_bar_bucket_with_colors,
};
use super::context::{RenderContext, to_hsla};

pub(super) fn paint_candles(
    window: &mut Window,
    projection: &ValueProjection,
    visible: Range<usize>,
    ctx: &RenderContext<'_>,
) {
    let Some(time_projection) = ctx.time_projection else {
        return;
    };
    let step = ctx.conflation_step();
    let slot = time_projection.bar_spacing() * step as f64;
    let raw_ratio = f64::from(ctx.style.candle_width_ratio);
    let width_ratio = if raw_ratio.is_finite() && raw_ratio > 0.0 && raw_ratio <= 1.0 {
        raw_ratio
    } else {
        0.64
    };
    let min_body_width = if step > 1 { ctx.hairline } else { 1.0 };
    let body_w = (slot * width_ratio).max(min_body_width).min(slot);
    for_each_conflated_bar_bucket_with_colors(
        ctx.model,
        ctx.bar_colors,
        visible,
        step,
        |bucket, open, high, low, close, color_override| {
            let Some(center) =
                time_projection.logical_to_x(conflation_bucket_center_index(bucket, step))
            else {
                return;
            };
            paint_candle_at(
                window,
                center,
                (open, high, low, close),
                color_override,
                body_w,
                projection,
                ctx,
            );
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_candle_at(
    window: &mut Window,
    center: f64,
    (open, high, low, close): (f64, f64, f64, f64),
    color_override: Option<BarColorOverride>,
    body_w: f64,
    projection: &ValueProjection,
    ctx: &RenderContext<'_>,
) {
    let (Some(y_high), Some(y_low), Some(y_open), Some(y_close)) = (
        projection.value_to_y(high),
        projection.value_to_y(low),
        projection.value_to_y(open),
        projection.value_to_y(close),
    ) else {
        return;
    };
    let is_up = close >= open;
    let is_flat = close == open;
    let (mut body_color, mut wick_color, mut border_color) =
        if is_flat && let Some(flat) = ctx.flat_candle {
            (flat, flat, None)
        } else if is_up {
            (ctx.palette.up_candle, ctx.up_wick, ctx.up_border)
        } else {
            (ctx.palette.down_candle, ctx.down_wick, ctx.down_border)
        };
    if let Some(ovr) = color_override {
        if let Some(c) = ovr.body {
            body_color = to_hsla(c);
        }
        if let Some(c) = ovr.wick {
            wick_color = to_hsla(c);
        }
        if let Some(c) = ovr.border {
            border_color = Some(to_hsla(c));
        }
    }
    let y_high = ctx.snap(y_high);
    let y_low = ctx.snap(y_low);
    let y_open = ctx.snap(y_open);
    let y_close = ctx.snap(y_close);

    let wick_w = ctx.hairline;
    let center_phys = (center * ctx.sf).round();

    let wick_x = (center_phys - (wick_w * ctx.sf * 0.5).floor()) / ctx.sf;
    let wick_top = y_high.min(y_low);
    let wick_bottom = y_high.max(y_low);
    let body_x = (center_phys - ((body_w * ctx.sf) * 0.5).floor()) / ctx.sf;
    let body_top = y_open.min(y_close);
    let body_h = (y_open - y_close).abs().max(ctx.hairline);
    let body_bottom = body_top + body_h;
    let hollow_up = matches!(ctx.main_series_style, MainSeriesStyle::HollowCandlestick)
        || ctx.style.hollow_up_candles;
    let draw_hollow = is_up && hollow_up && body_w >= 3.0 && body_h >= 3.0;
    let paint_border = |window: &mut Window, border: gpui_kit::Hsla| {
        let t = 1.0_f64.max(ctx.hairline);
        // Top & bottom horizontal edges.
        window.paint_quad(fill(
            Bounds::new(
                point(px(body_x as f32), px(body_top as f32)),
                size(px(body_w as f32), px(t as f32)),
            ),
            border,
        ));
        window.paint_quad(fill(
            Bounds::new(
                point(px(body_x as f32), px((body_bottom - t) as f32)),
                size(px(body_w as f32), px(t as f32)),
            ),
            border,
        ));
        // Left & right vertical edges spanning between top/bottom edges.
        let inner_h = (body_h - 2.0 * t).max(0.0);
        if inner_h > 0.0 {
            window.paint_quad(fill(
                Bounds::new(
                    point(px(body_x as f32), px((body_top + t) as f32)),
                    size(px(t as f32), px(inner_h as f32)),
                ),
                border,
            ));
            window.paint_quad(fill(
                Bounds::new(
                    point(px((body_x + body_w - t) as f32), px((body_top + t) as f32)),
                    size(px(t as f32), px(inner_h as f32)),
                ),
                border,
            ));
        }
    };

    if draw_hollow {
        if body_top > wick_top {
            window.paint_quad(fill(
                Bounds::new(
                    point(px(wick_x as f32), px(wick_top as f32)),
                    size(px(wick_w as f32), px((body_top - wick_top) as f32)),
                ),
                wick_color,
            ));
        }
        if wick_bottom > body_bottom {
            window.paint_quad(fill(
                Bounds::new(
                    point(px(wick_x as f32), px(body_bottom as f32)),
                    size(px(wick_w as f32), px((wick_bottom - body_bottom) as f32)),
                ),
                wick_color,
            ));
        }
        paint_border(window, border_color.unwrap_or(body_color));
    } else {
        let wick_h = (wick_bottom - wick_top).max(ctx.hairline);
        window.paint_quad(fill(
            Bounds::new(
                point(px(wick_x as f32), px(wick_top as f32)),
                size(px(wick_w as f32), px(wick_h as f32)),
            ),
            wick_color,
        ));
        let fill_color = if is_up && hollow_up {
            border_color.unwrap_or(body_color)
        } else {
            body_color
        };
        window.paint_quad(fill(
            Bounds::new(
                point(px(body_x as f32), px(body_top as f32)),
                size(px(body_w as f32), px(body_h as f32)),
            ),
            fill_color,
        ));
        if let Some(border) = border_color
            && body_w >= 3.0
            && body_h >= 3.0
        {
            paint_border(window, border);
        }
    }
}

pub(super) fn paint_ohlc_bars(
    window: &mut Window,
    projection: &ValueProjection,
    visible: Range<usize>,
    ctx: &RenderContext<'_>,
) {
    let Some(time_projection) = ctx.time_projection else {
        return;
    };
    let step = ctx.conflation_step();
    let slot = time_projection.bar_spacing() * step as f64;
    let stem_w = if step > 1 {
        ctx.hairline
    } else {
        (slot * 0.14).clamp(ctx.hairline, 2.0)
    };
    let show_ticks = slot >= 2.0;
    let tick_w = (slot * 0.35).max(ctx.hairline);
    for_each_conflated_bar_bucket_with_colors(
        ctx.model,
        ctx.bar_colors,
        visible,
        step,
        |bucket, open, high, low, close, color_override| {
            let Some(center) =
                time_projection.logical_to_x(conflation_bucket_center_index(bucket, step))
            else {
                return;
            };
            let (Some(y_high), Some(y_low), Some(y_open), Some(y_close)) = (
                projection.value_to_y(high),
                projection.value_to_y(low),
                projection.value_to_y(open),
                projection.value_to_y(close),
            ) else {
                return;
            };
            let color = color_override
                .and_then(|ovr| ovr.body.or(ovr.wick).or(ovr.border))
                .map(to_hsla)
                .unwrap_or_else(|| {
                    if close == open
                        && let Some(flat) = ctx.flat_candle
                    {
                        flat
                    } else if close >= open {
                        ctx.palette.up_candle
                    } else {
                        ctx.palette.down_candle
                    }
                });
            let y_high = ctx.snap(y_high);
            let y_low = ctx.snap(y_low);
            let y_open = ctx.snap(y_open);
            let y_close = ctx.snap(y_close);
            let center_phys = (center * ctx.sf).round();
            let stem_x = (center_phys - (stem_w * ctx.sf * 0.5).floor()) / ctx.sf;
            let stem_top = y_high.min(y_low);
            let stem_h = (y_high - y_low).abs().max(ctx.hairline);
            window.paint_quad(fill(
                Bounds::new(
                    point(px(stem_x as f32), px(stem_top as f32)),
                    size(px(stem_w as f32), px(stem_h as f32)),
                ),
                color,
            ));

            if show_ticks {
                let tick_h = stem_w.max(ctx.hairline);
                let open_left = ctx.snap(center - tick_w);
                let open_right = stem_x + stem_w;
                if open_right > open_left {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(px(open_left as f32), px((y_open - tick_h * 0.5) as f32)),
                            size(px((open_right - open_left) as f32), px(tick_h as f32)),
                        ),
                        color,
                    ));
                }
                let close_left = stem_x;
                let close_right = ctx.snap(center + tick_w);
                if close_right > close_left {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(px(close_left as f32), px((y_close - tick_h * 0.5) as f32)),
                            size(px((close_right - close_left) as f32), px(tick_h as f32)),
                        ),
                        color,
                    ));
                }
            }
        },
    );
}

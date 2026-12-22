//! Series dispatch across candlestick, OHLC bar, line, area, baseline, and
//! histogram renderers.

use std::ops::Range;

use gpui_kit::{App, ContentMask, Window};
use gpui_klinechart_core::{ValueConstraint, ValueProjection};

use crate::primitive::PrimitiveLayer;
use crate::style::{Color, MainSeriesStyle, SeriesStyle};

use super::area::paint_area_series;
use super::baseline::paint_baseline_series;
use super::cache::ResolvedSeriesColors;
use super::candles::{paint_candles, paint_ohlc_bars};
use super::context::{RenderContext, ResolvedPane, ScalarSlice, to_hsla};
use super::histogram::paint_histogram_series;
use super::line::paint_line_series;
use super::overlay::paint_pane_overlays;

pub(super) fn paint_series(
    window: &mut Window,
    cx: &mut App,
    visible: Range<usize>,
    ctx: &RenderContext<'_>,
) {
    for (pane_slot, resolved) in ctx.panes.iter().enumerate() {
        if !resolved.rect.height.is_finite() || resolved.rect.height <= 0.0 {
            continue;
        }
        let Some(ref projection) = resolved.projection else {
            continue;
        };
        let pane_bottom = resolved.rect.bottom();
        window.with_content_mask(
            Some(ContentMask {
                bounds: resolved.bounds,
            }),
            |window| {
                paint_pane_overlays(
                    window,
                    cx,
                    pane_slot,
                    PrimitiveLayer::BehindSeries,
                    resolved,
                    visible.clone(),
                    ctx,
                );
                if !visible.is_empty() {
                    if resolved.is_primary {
                        paint_main_series(window, pane_bottom, projection, visible.clone(), ctx);
                    }
                    paint_pane_external_series(
                        window,
                        pane_slot,
                        pane_bottom,
                        resolved,
                        visible.clone(),
                        ctx,
                    );
                }
                paint_pane_overlays(
                    window,
                    cx,
                    pane_slot,
                    PrimitiveLayer::AboveSeries,
                    resolved,
                    visible.clone(),
                    ctx,
                );
            },
        );
    }
}

fn paint_main_series(
    window: &mut Window,
    pane_bottom: f64,
    projection: &ValueProjection,
    visible: Range<usize>,
    ctx: &RenderContext<'_>,
) {
    if !ctx.main_series_visible {
        return;
    }
    match ctx.main_series_style {
        MainSeriesStyle::Candlestick | MainSeriesStyle::HollowCandlestick => {
            if !ctx.model.is_scalar_main() {
                paint_candles(window, projection, visible, ctx);
            }
        }
        MainSeriesStyle::OhlcBar => {
            if !ctx.model.is_scalar_main() {
                paint_ohlc_bars(window, projection, visible, ctx);
            }
        }
        MainSeriesStyle::Scalar(style) => {
            let (values, domain) = match ctx.model.main_series() {
                Some(series) => (ScalarSlice::Direct(series.values()), series.constraint()),
                None => (
                    ScalarSlice::Dense(ctx.model.store().closes()),
                    ValueConstraint::Any,
                ),
            };
            paint_scalar_series(
                window,
                (values, domain, &[]),
                style,
                ctx.main_series_colors,
                pane_bottom,
                projection,
                visible,
                ctx,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_scalar_series(
    window: &mut Window,
    series: (ScalarSlice<'_>, ValueConstraint, &[Option<Color>]),
    style: SeriesStyle,
    cached_colors: Option<ResolvedSeriesColors>,
    pane_bottom: f64,
    projection: &ValueProjection,
    visible: Range<usize>,
    ctx: &RenderContext<'_>,
) {
    let (values, domain, point_colors) = series;
    match style {
        SeriesStyle::Line(style) => {
            let colors = match cached_colors {
                Some(ResolvedSeriesColors::Line(line, point)) => (line, point),
                _ => (to_hsla(style.color), to_hsla(style.resolved_point_color())),
            };
            paint_line_series(window, values, &style, colors, projection, visible, ctx);
        }
        SeriesStyle::Area(style) => {
            let colors = match cached_colors {
                Some(ResolvedSeriesColors::Area {
                    top,
                    bottom,
                    line,
                    point,
                }) => (top, bottom, line, point),
                _ => (
                    to_hsla(style.top_color),
                    to_hsla(style.bottom_color),
                    to_hsla(style.line.color),
                    to_hsla(style.line.resolved_point_color()),
                ),
            };
            paint_area_series(
                window,
                values,
                (&style, colors),
                pane_bottom,
                projection,
                visible,
                ctx,
            );
        }
        SeriesStyle::Baseline(style) => {
            let colors = match cached_colors {
                Some(ResolvedSeriesColors::Baseline {
                    top_line,
                    top_fill1,
                    top_fill2,
                    bottom_line,
                    bottom_fill1,
                    bottom_fill2,
                }) => (
                    top_line,
                    top_fill1,
                    top_fill2,
                    bottom_line,
                    bottom_fill1,
                    bottom_fill2,
                ),
                _ => (
                    to_hsla(style.top_line_color),
                    to_hsla(style.top_fill_color1),
                    to_hsla(style.top_fill_color2),
                    to_hsla(style.bottom_line_color),
                    to_hsla(style.bottom_fill_color1),
                    to_hsla(style.bottom_fill_color2),
                ),
            };
            paint_baseline_series(window, values, &style, colors, projection, visible, ctx);
        }
        SeriesStyle::Histogram(style) => {
            let colors = match cached_colors {
                Some(ResolvedSeriesColors::Histogram(pos, neg, neut)) => (pos, neg, neut),
                _ => (
                    to_hsla(style.positive_color),
                    to_hsla(style.negative_color),
                    to_hsla(style.neutral_color),
                ),
            };
            paint_histogram_series(
                window,
                (values, domain, point_colors),
                (&style, colors),
                projection,
                visible,
                ctx,
            );
        }
    }
}

fn paint_pane_external_series(
    window: &mut Window,
    pane_slot: usize,
    pane_bottom: f64,
    resolved: &ResolvedPane,
    visible: Range<usize>,
    ctx: &RenderContext<'_>,
) {
    let extra_axes = ctx
        .pane_axes
        .get(pane_slot)
        .map_or(&[][..], |axis| axis.extra_scales.as_slice());
    ctx.external_series.for_each_in_pane(
        pane_slot,
        ctx.pane_axes,
        |series_index, value_scale, domain, values, style, point_colors| {
            let projection = if value_scale.is_right() {
                resolved.projection.as_ref()
            } else {
                extra_axes
                    .iter()
                    .position(|sec| sec.id == *value_scale)
                    .and_then(|idx| ctx.extra_scales.get(resolved.extra_scale_start + idx))
                    .and_then(|extra| extra.projection.as_ref())
            };
            let Some(projection) = projection else {
                return;
            };
            let cached_colors = ctx
                .series_colors
                .and_then(|colors| colors.get(series_index))
                .copied();
            paint_scalar_series(
                window,
                (values, domain, point_colors),
                style,
                cached_colors,
                pane_bottom,
                projection,
                visible.clone(),
                ctx,
            );
        },
    );
}

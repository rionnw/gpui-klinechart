//! GPUI canvas renderer for [`ChartModel`], homogeneous [`PaneAxis`] panes,
//! mounted `ValueSeries`, and [`crate::Primitive`] overlays.
//!
//! [`paint_chart`] and [`paint_chart_frame`] are read-only paint passes: they
//! never mutate data/styles or recompute indicators, and emit current-frame
//! primitives through GPUI `Window` calls.

mod area;
mod axis;
mod baseline;
mod cache;
mod candles;
mod conflation;
mod context;
mod crosshair;
mod draw;
mod frame;
mod histogram;
mod line;
mod overlay;
mod primitive_paint;
mod series;
mod text;
mod time_axis;

use std::borrow::Cow;

use gpui_kit::{App, Bounds, Pixels, Window, fill, point, px, size};
use gpui_klinechart_core::ChartModel;

use crate::interaction::ActiveDrag;
use crate::layout::{
    PANE_SEPARATOR_HIT_RADIUS, PANE_SEPARATOR_HOVER_THICKNESS, PaneRect, pane_rects_into,
    plot_area_for_dual_layout, separator_index_at_y, time_axis_height,
};
use crate::pane::{PaneAxis, ValueScaleId, compute_pane_policies};
use crate::primitive::{PrimitiveLayer, RenderPalette, SeriesList};
use crate::runtime::ChartRuntime;
use crate::runtime::crosshair::{
    ResolvedCrosshair, resolve_crosshair, resolve_external_crosshair, resolve_pinned_crosshair,
};
use crate::style::{ChartStyle, value_tick_metrics};

pub(crate) use axis::{measure_runtime_left_value_axis_width, measure_runtime_value_axis_width};
pub use cache::ChartRenderCache;
pub(crate) use cache::RenderCache;
pub use context::{PrimitiveFrame, SeriesFrame};
pub use frame::ChartFrame;
#[cfg(test)]
pub(crate) use text::TextShapeCache;

use context::{
    PlotLayout, PrimitiveSource, RenderContext, ResolvedExtraScale, ResolvedPane, SeriesSource,
};

/// Paints a single-pane K-line chart inside `bounds` with no extra series or
/// primitives.
///
/// For multi-pane layouts, mounted series, or custom primitives outside
/// [`crate::KLineChart`], build a [`ChartFrame`] and call
/// [`paint_chart_frame`].
pub fn paint_chart(
    model: &ChartModel,
    main_axis: &PaneAxis,
    style: &ChartStyle,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    paint_chart_frame(
        ChartFrame::new(model, std::slice::from_ref(main_axis), style),
        bounds,
        window,
        cx,
    );
}

/// Single stateless paint entry accepting a borrowed [`ChartFrame`].
pub fn paint_chart_frame(
    frame: ChartFrame<'_>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    paint_core(
        frame,
        SeriesSource::Frame(frame.external_series),
        PrimitiveSource::Frame(frame.primitives),
        None,
        None,
        bounds,
        window,
        cx,
    );
}

/// Zero-collection paint entry called by [`crate::KLineChart::render`],
/// sharing [`paint_core`] directly with [`paint_chart_frame`].
pub(crate) fn paint_runtime(
    state: &ChartRuntime,
    cache: &ChartRenderCache,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let frame = ChartFrame::new(&state.model, &state.panes, &state.style)
        .with_main_series_style(state.main_series_style)
        .with_main_series_visible(state.main_series_visible)
        .with_bar_colors(&state.bar_colors)
        .with_last_price_subtitle(state.last_price_subtitle.as_deref())
        .with_cursor(state.pointer.cursor_local)
        .with_pinned_crosshair(state.pinned_crosshair.as_ref())
        .with_external_crosshair(state.external_crosshair_timestamp)
        .with_crosshair_mode(state.effective_crosshair_mode())
        .with_cache(cache, state.style_revision)
        .with_conflation(state.options.enable_conflation)
        .with_value_axis_width(state.effective_value_axis_width())
        .with_left_value_axis_width(state.effective_left_axis_width());
    let active_separator = match state.pointer.drag {
        ActiveDrag::ResizePane { boundary, .. } => Some(boundary),
        _ => None,
    };
    let pre_resolved_crosshair = if state.pinned_crosshair.is_none() {
        let width = f32::from(bounds.size.width) as f64;
        let height = f32::from(bounds.size.height) as f64;
        state
            .pointer
            .cursor_local
            .filter(|&(lx, ly)| lx >= 0.0 && lx <= width && ly >= 0.0 && ly <= height)
            .map(|local| state.resolve_crosshair_at(local, state.effective_crosshair_mode()))
    } else {
        None
    };
    paint_core(
        frame,
        SeriesSource::Runtime(&state.external_series),
        PrimitiveSource::Runtime(&state.primitives),
        active_separator,
        pre_resolved_crosshair,
        bounds,
        window,
        cx,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_core(
    frame: ChartFrame<'_>,
    series_source: SeriesSource<'_>,
    primitive_source: PrimitiveSource<'_>,
    active_separator: Option<usize>,
    pre_resolved_crosshair: Option<Option<ResolvedCrosshair>>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let sf = f64::from(window.scale_factor().max(1.0));
    let x0 = f32::from(bounds.origin.x) as f64;
    let y0 = f32::from(bounds.origin.y) as f64;
    let width = f32::from(bounds.size.width) as f64;
    let height = f32::from(bounds.size.height) as f64;

    let mut fallback_cache;
    let mut cache_guard = frame.cache.map(|cache| cache.render_slot().borrow_mut());
    let cache: &mut RenderCache = match cache_guard.as_deref_mut() {
        Some(slot) => slot.get_or_insert_with(|| Box::new(RenderCache::new())),
        None => {
            fallback_cache = RenderCache::new();
            &mut fallback_cache
        }
    };
    let text_cache = frame.cache.map(ChartRenderCache::text_cache);
    cache.sync(
        frame.style_revision,
        frame.style,
        frame.main_series_style,
        series_source,
    );
    let palette = cache
        .palette
        .unwrap_or_else(|| RenderPalette::from_style(frame.style));
    let up_wick = cache.up_wick;
    let down_wick = cache.down_wick;
    let up_border = cache.up_border;
    let down_border = cache.down_border;
    let pane_separator_color = cache.pane_separator_color;
    let flat_candle = cache.flat_candle;
    let crosshair_color = cache.crosshair_color;
    let crosshair_label_background = cache.crosshair_label_background;
    let crosshair_label_text = cache.crosshair_label_text;
    let last_price_line_color = cache.last_price_line_color;
    let main_series_colors = cache.main_series_colors;
    let effective_panes: Cow<'_, [PaneAxis]> = match series_source {
        SeriesSource::Runtime(_) => Cow::Borrowed(frame.panes),
        SeriesSource::Frame(frames) => {
            let mut panes = frame.panes.to_vec();
            let main_slot = panes.iter().position(|axis| axis.id.is_main());
            let visible_series = frames.iter().filter(|f| f.visible).filter_map(|f| {
                let slot = frame.panes.iter().position(|axis| axis.id == *f.pane)?;
                Some((slot, f.value_scale, f.constraint, f.style))
            });
            compute_pane_policies(
                &mut panes,
                main_slot,
                frame.model,
                frame.main_series_style,
                frame.main_series_visible,
                visible_series,
            );
            Cow::Owned(panes)
        }
    };
    let panes: &[PaneAxis] = effective_panes.as_ref();
    let time_h = if frame.style.show_time_axis {
        time_axis_height(frame.style.small_font_size)
    } else {
        0.0
    };
    let stack_h = (height - time_h).max(0.0);
    let left_axis_w = if frame.style.show_value_axis && panes.iter().any(PaneAxis::has_left_scale) {
        frame.left_value_axis_width.unwrap_or_else(|| {
            if let Some(shared) = frame.cache {
                let sig = axis::frame_left_axis_width_signature(&frame, panes, stack_h, sf);
                if let Some((cached_sig, w)) = shared.frame_left_axis_width().get()
                    && cached_sig == sig
                {
                    return w;
                }
                let measured =
                    axis::measure_frame_left_value_axis_width(&frame, panes, stack_h, window);
                shared.frame_left_axis_width().set(Some((sig, measured)));
                measured
            } else {
                axis::measure_frame_left_value_axis_width(&frame, panes, stack_h, window)
            }
        })
    } else {
        0.0
    };
    let axis_w = if frame.style.show_value_axis {
        frame.value_axis_width.unwrap_or_else(|| {
            if let Some(shared) = frame.cache {
                let sig = axis::frame_right_axis_width_signature(&frame, panes, stack_h, sf);
                if let Some((cached_sig, w)) = shared.frame_right_axis_width().get()
                    && cached_sig == sig
                {
                    return w;
                }
                let measured = axis::measure_frame_value_axis_width(&frame, panes, stack_h, window);
                shared.frame_right_axis_width().set(Some((sig, measured)));
                measured
            } else {
                axis::measure_frame_value_axis_width(&frame, panes, stack_h, window)
            }
        })
    } else {
        0.0
    };
    let Some((local_plot_x, local_plot_y, plot_w, stack_height)) =
        plot_area_for_dual_layout(width, height, left_axis_w, axis_w, time_h)
    else {
        window.paint_quad(fill(
            Bounds::new(bounds.origin, bounds.size),
            palette.background,
        ));
        return;
    };
    let plot_x = x0 + local_plot_x;
    let stack_top = y0 + local_plot_y;
    let stack_bottom = stack_top + stack_height;

    // Stage 1: Whole-view and panel backgrounds.
    paint_background(window, bounds, palette);
    if panes.is_empty() {
        return;
    }
    paint_plot_panel(
        window,
        x0,
        stack_top,
        left_axis_w + plot_w + axis_w,
        stack_bottom - stack_top,
        palette,
    );

    let time_projection = frame.model.time_projection(plot_x, plot_w);
    let visible = time_projection
        .as_ref()
        .map_or(0..0, |proj| proj.visible_range());
    pane_rects_into(stack_top, stack_height, panes, &mut cache.rects_scratch);
    let main_pane_slot = panes.iter().position(|axis| axis.id.is_main());
    let (mark_height, _) = value_tick_metrics(frame.style);
    let plot_right = plot_x + plot_w;

    cache.resolved_panes_scratch.clear();
    cache.resolved_panes_scratch.reserve(panes.len());
    cache.resolved_extra_scales_scratch.clear();
    cache.pane_bounds_scratch.clear();
    cache.pane_bounds_scratch.reserve(panes.len());
    for (slot, (axis, rect)) in panes
        .iter()
        .zip(cache.rects_scratch.iter().copied())
        .enumerate()
    {
        let is_primary = Some(slot) == main_pane_slot;
        let non_negative = axis.is_non_negative(
            frame.model,
            frame.main_series_style,
            frame.main_series_visible,
        );
        let (proj_h, bottom_inset) = axis.scale_effective_height_and_inset(
            &ValueScaleId::Right,
            frame.model,
            frame.main_series_style,
            frame.main_series_visible,
            rect.height,
            frame.style.label_font_size,
        );
        let projection = axis.scale.projection(rect.top, proj_h);
        let min_move = axis.min_move(frame.style.value_min_move);
        let value_step = axis.scale.tick_step(proj_h, mark_height, min_move);
        let p_bounds = Bounds::new(
            point(px(plot_x as f32), px(rect.top as f32)),
            size(px(plot_w as f32), px(rect.height as f32)),
        );
        let axis_bounds = Bounds::new(
            point(px(plot_right as f32), px(rect.top as f32)),
            size(px(axis_w as f32), px(rect.height as f32)),
        );
        let left_axis_bounds = (left_axis_w > 0.0 && axis.has_left_scale()).then(|| {
            Bounds::new(
                point(px(x0 as f32), px(rect.top as f32)),
                size(px(left_axis_w as f32), px(rect.height as f32)),
            )
        });
        let extra_scale_start = cache.resolved_extra_scales_scratch.len();
        cache
            .resolved_extra_scales_scratch
            .reserve(axis.extra_scales.len());
        for sec in &axis.extra_scales {
            let (sec_proj_h, sec_bottom_inset) = axis.scale_effective_height_and_inset(
                &sec.id,
                frame.model,
                frame.main_series_style,
                frame.main_series_visible,
                rect.height,
                frame.style.label_font_size,
            );
            let sec_proj = sec.scale.projection(rect.top, sec_proj_h);
            let sec_min_move = sec.min_move(frame.style.value_min_move);
            let sec_step = sec.scale.tick_step(sec_proj_h, mark_height, sec_min_move);
            cache
                .resolved_extra_scales_scratch
                .push(ResolvedExtraScale {
                    projection: sec_proj,
                    proj_h: sec_proj_h,
                    bottom_inset: sec_bottom_inset,
                    value_step: sec_step,
                });
        }
        cache.pane_bounds_scratch.push(p_bounds);
        cache.resolved_panes_scratch.push(ResolvedPane {
            rect,
            bounds: p_bounds,
            axis_bounds,
            left_axis_bounds,
            projection,
            proj_h,
            bottom_inset,
            scale_mode: axis.scale.mode(),
            scale_base: axis.scale.base(),
            value_step,
            non_negative,
            is_primary,
            extra_scale_start,
        });
    }

    let time_tick_count = if frame.style.show_time_axis || frame.style.show_vertical_grid {
        time_axis::prepare_time_ticks(
            frame.model,
            time_projection.as_ref(),
            plot_x,
            frame.style,
            &mut cache.time_ticks_scratch,
        )
    } else {
        0
    };
    let rects = cache.rects_scratch.as_slice();
    let resolved_panes = cache.resolved_panes_scratch.as_slice();
    let resolved_extra_scales = cache.resolved_extra_scales_scratch.as_slice();
    let pane_bounds = cache.pane_bounds_scratch.as_slice();
    let series_colors = Some(cache.series_colors.as_slice());
    let time_ticks = &cache.time_ticks_scratch.cached_ticks[..time_tick_count];
    let time_tick_max_label_width = cache.time_ticks_scratch.cached_max_label_width;
    let value_ticks_scratch = &mut cache.value_ticks_scratch;
    let axis_tags_scratch = &mut cache.axis_tags_scratch;
    let label_scratch = &mut cache.label_scratch;

    let stack_bounds = Bounds::new(
        point(px(plot_x as f32), px(stack_top as f32)),
        size(px(plot_w as f32), px(stack_height as f32)),
    );
    let time_axis_bounds = Bounds::new(
        point(px(plot_x as f32), px(stack_bottom as f32)),
        size(px(plot_w as f32), px(time_h as f32)),
    );
    let layout = PlotLayout {
        x0,
        plot_x,
        plot_y: stack_top,
        plot_w,
        plot_right,
        left_axis_w,
        axis_w,
    };

    let cursor_in_bounds = frame
        .cursor_local
        .filter(|&(lx, ly)| lx >= 0.0 && lx <= width && ly >= 0.0 && ly <= height);
    let mut crosshair_pinned = false;
    let resolved_crosshair = frame
        .pinned_crosshair
        .and_then(|pinned| {
            let resolved = resolve_pinned_crosshair(
                pinned,
                frame.crosshair_mode,
                plot_x,
                plot_w,
                frame.model,
                time_projection.as_ref(),
                panes,
                rects,
                frame.main_series_style,
                frame.main_series_visible,
                frame.style.label_font_size,
                |slot| {
                    resolved_panes
                        .get(slot)
                        .and_then(|pane| pane.projection.map(|proj| (proj, pane.non_negative)))
                },
            );
            if resolved.is_some() {
                crosshair_pinned = true;
            }
            resolved
        })
        .or_else(|| {
            if let Some(pre) = pre_resolved_crosshair {
                return pre;
            }
            cursor_in_bounds.and_then(|(local_x, local_y)| {
                resolve_crosshair(
                    (local_x - local_plot_x, local_y - local_plot_y),
                    frame.crosshair_mode,
                    plot_x,
                    stack_top,
                    plot_w,
                    plot_right + axis_w,
                    stack_bottom,
                    frame.model,
                    time_projection.as_ref(),
                    panes,
                    rects,
                    main_pane_slot,
                    frame.main_series_style,
                    frame.main_series_visible,
                    frame.style.label_font_size,
                    |slot| {
                        resolved_panes
                            .get(slot)
                            .and_then(|pane| pane.projection.map(|proj| (proj, pane.non_negative)))
                    },
                    |pane_slot, source_index, visit| {
                        series_source.for_each_in_pane(
                            pane_slot,
                            panes,
                            |_, value_scale, _, values, _, _| {
                                if value_scale.is_right()
                                    && let Some(value) = values.get(source_index)
                                {
                                    visit(value);
                                }
                            },
                        );
                    },
                )
            })
        })
        .or_else(|| {
            let timestamp = frame.external_crosshair_timestamp?;
            resolve_external_crosshair(
                timestamp,
                frame.crosshair_mode,
                plot_x,
                plot_w,
                frame.model,
                time_projection.as_ref(),
            )
        });
    let cursor_position =
        cursor_in_bounds.map(|(lx, ly)| point(px((x0 + lx) as f32), px((y0 + ly) as f32)));

    let primitive_series: &dyn SeriesList = match &series_source {
        SeriesSource::Frame(frames) => frames,
        SeriesSource::Runtime(entries) => entries,
    };

    let ctx = RenderContext {
        model: frame.model,
        main_series_colors,
        series_colors,
        pane_axes: panes,
        panes: resolved_panes,
        extra_scales: resolved_extra_scales,
        main_pane_slot,
        pane_bounds,
        stack_bounds,
        time_axis_bounds,
        text_cache,
        time_projection: time_projection.as_ref(),
        style: frame.style,
        palette,
        up_wick,
        down_wick,
        up_border,
        down_border,
        pane_separator_color,
        flat_candle,
        crosshair_color,
        crosshair_label_background,
        crosshair_label_text,
        last_price_line_color,
        layout,
        stack_bottom,
        sf,
        hairline: 1.0 / sf,
        main_series_style: frame.main_series_style,
        main_series_visible: frame.main_series_visible,
        bar_colors: frame.bar_colors,
        last_price_subtitle: frame.last_price_subtitle,
        external_series: series_source,
        primitives: primitive_source,
        primitive_series,
        resolved_crosshair,
        crosshair_pinned,
        cursor_position,
        enable_conflation: frame.enable_conflation,
    };

    // Stage 2: BehindGrid.
    overlay::paint_fullstack_layer(
        window,
        cx,
        PrimitiveLayer::BehindGrid,
        visible.clone(),
        &ctx,
    );
    overlay::paint_pane_layer(
        window,
        cx,
        PrimitiveLayer::BehindGrid,
        visible.clone(),
        &ctx,
    );

    // Stage 3: Grid lines and Y-axis ticks.
    if ctx.style.show_vertical_grid {
        time_axis::paint_vertical_grid(window, time_ticks, &ctx);
    }
    axis::paint_axes(window, cx, &ctx, value_ticks_scratch, label_scratch);

    // Stages 4–6: BehindSeries -> Series -> AboveSeries.
    overlay::paint_fullstack_layer(
        window,
        cx,
        PrimitiveLayer::BehindSeries,
        visible.clone(),
        &ctx,
    );
    series::paint_series(window, cx, visible.clone(), &ctx);
    overlay::paint_fullstack_layer(
        window,
        cx,
        PrimitiveLayer::AboveSeries,
        visible.clone(),
        &ctx,
    );

    let highlighted_separator = active_separator.or_else(|| {
        frame.cursor_local.and_then(|(lx, ly)| {
            let wx = x0 + lx;
            let wy = y0 + ly;
            (wx >= x0 && wx <= plot_right + axis_w)
                .then(|| {
                    separator_index_at_y(
                        stack_top,
                        stack_height,
                        panes,
                        wy,
                        PANE_SEPARATOR_HIT_RADIUS,
                    )
                })
                .flatten()
        })
    });
    paint_pane_separators(window, rects, highlighted_separator, &ctx);

    // Stage 7: Pane-scoped value-axis overlays.
    if ctx.style.show_value_axis && layout.axis_w > 0.0 {
        overlay::paint_overlay_axes(window, cx, visible.clone(), &ctx, axis_tags_scratch);
    }
    // Stage 8: Primary pane last-price line and right-axis badge.
    axis::paint_last_price(window, cx, &ctx, label_scratch);
    // Stage 9: Time axis ticks and labels.
    if ctx.style.show_time_axis && time_h > 0.0 {
        time_axis::paint_time_axis(
            window,
            cx,
            time_ticks,
            time_tick_max_label_width,
            label_scratch,
            &ctx,
        );
        // Stage 10: Time-axis primitive overlays.
        overlay::paint_time_axis_primitives(window, cx, visible.clone(), &ctx);
    }
    // Stage 11: Local crosshair (or external synchronized vertical crosshair).
    crosshair::paint_crosshair(window, cx, resolved_crosshair, label_scratch, &ctx);
    // Stage 12: AboveCrosshair overlays (pane-scoped clipped to pane bounds, then FullStack).
    overlay::paint_pane_layer(
        window,
        cx,
        PrimitiveLayer::AboveCrosshair,
        visible.clone(),
        &ctx,
    );
    overlay::paint_fullstack_layer(window, cx, PrimitiveLayer::AboveCrosshair, visible, &ctx);
}

fn paint_background(window: &mut Window, bounds: Bounds<Pixels>, palette: RenderPalette) {
    window.paint_quad(fill(
        Bounds::new(bounds.origin, bounds.size),
        palette.background,
    ));
}

fn paint_plot_panel(
    window: &mut Window,
    x: f64,
    stack_top: f64,
    total_w: f64,
    stack_height: f64,
    palette: RenderPalette,
) {
    window.paint_quad(fill(
        Bounds::new(
            point(px(x as f32), px(stack_top as f32)),
            size(px(total_w as f32), px(stack_height as f32)),
        ),
        palette.panel_background,
    ));
}

fn paint_pane_separators(
    window: &mut Window,
    rects: &[PaneRect],
    highlighted_separator: Option<usize>,
    ctx: &RenderContext<'_>,
) {
    let layout = ctx.layout;
    let width = layout.left_axis_w + layout.plot_w + layout.axis_w;
    let count = rects.len();
    let base_thickness = f64::from(ctx.style.pane_separator_thickness);
    for (idx, rect) in rects.iter().enumerate() {
        if idx + 1 < count {
            let is_highlighted = highlighted_separator == Some(idx);
            let thickness = ctx.hairline.max(if is_highlighted {
                base_thickness.max(PANE_SEPARATOR_HOVER_THICKNESS)
            } else {
                base_thickness
            });
            let y = ctx.snap(rect.bottom() - thickness * 0.5);
            let sep_bounds = Bounds::new(
                point(px(layout.x0 as f32), px(y as f32)),
                size(px(width as f32), px(thickness as f32)),
            );
            window.paint_quad(fill(sep_bounds, ctx.pane_separator_color));
            if is_highlighted {
                let mut hi = ctx.palette.muted_text;
                hi.a = (hi.a * 0.45).clamp(0.0, 1.0);
                window.paint_quad(fill(sep_bounds, hi));
            }
        } else if ctx.style.show_time_axis {
            let thickness = ctx.hairline.max(1.0);
            window.paint_quad(fill(
                Bounds::new(
                    point(px(layout.x0 as f32), px(ctx.snap(rect.bottom()) as f32)),
                    size(px(width as f32), px(thickness as f32)),
                ),
                ctx.palette.border,
            ));
        }
    }
}

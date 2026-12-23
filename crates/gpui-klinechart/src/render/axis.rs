//! Value axes, grid lines, and latest-price marker painting.

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use gpui_kit::{
    App, Bounds, ContentMask, Corners, FontWeight, Hsla, Pixels, TextAlign, Window, fill, point,
    px, size,
};
use gpui_klinechart_core::{ChartModel, ValueConstraint, ValueProjection, ValueSeries};

use crate::layout::{pane_effective_height, pane_rects_into, quantize_value_axis_width};
use crate::pane::{PaneAxis, ValueScaleId, main_pane_is_non_negative, main_pane_last_value};
use crate::primitive::{last_price_tag_height, value_axis_tag_height};
use crate::runtime::ChartRuntime;
use crate::style::{
    ChartStyle, LinePattern, MainSeriesStyle, format_pane_label_into, hash_value_format,
    value_tick_metrics,
};

use super::cache::ChartRenderCache;
use super::context::{RenderContext, to_hsla};
use super::draw::{new_dashed_stroke, paint_styled_line, paint_text, paint_text_aligned};
use super::frame::ChartFrame;
use super::text::{TextShapeCache, shape_line_uncached};

#[allow(clippy::too_many_arguments)]
fn measure_label_width(
    window: &mut Window,
    text: &str,
    font_size: f32,
    color: Hsla,
    weight: FontWeight,
    font_family: &str,
    tabular_nums: bool,
    text_cache: Option<&RefCell<TextShapeCache>>,
) -> f64 {
    let shaped = match text_cache {
        Some(cache) => cache.borrow_mut().shape(
            window,
            text,
            font_size,
            color,
            weight,
            font_family,
            tabular_nums,
        ),
        None => shape_line_uncached(
            window,
            text,
            font_size,
            color,
            weight,
            font_family,
            tabular_nums,
        ),
    };
    f32::from(shaped.width) as f64
}

#[allow(clippy::too_many_arguments)]
fn measure_optimal_value_axis_width(
    model: &ChartModel,
    style: &ChartStyle,
    panes: &[PaneAxis],
    main_series_style: MainSeriesStyle,
    main_series_visible: bool,
    last_price_subtitle: Option<&str>,
    stack_height: f64,
    text_cache: Option<&RefCell<TextShapeCache>>,
    window: &mut Window,
) -> f64 {
    if !stack_height.is_finite() || stack_height <= 0.0 || panes.is_empty() {
        return crate::layout::DEFAULT_VALUE_AXIS_WIDTH;
    }
    let font_size = style.label_font_size;
    let text_color = to_hsla(style.muted_text);
    let (mark_height, edge_margin) = value_tick_metrics(style);
    let mut rects = Vec::new();
    pane_rects_into(0.0, stack_height, panes, &mut rects);
    let mut ticks = Vec::new();
    let main_non_neg = main_series_visible && main_pane_is_non_negative(model, main_series_style);
    let mut max_w = 0.0_f64;
    let mut label_buf = String::with_capacity(24);
    let mut digit_buf = String::with_capacity(24);
    let normalize_digits = |src: &str, buf: &mut String| {
        buf.clear();
        for ch in src.chars() {
            buf.push(if ch.is_ascii_digit() { '8' } else { ch });
        }
    };

    for (axis, rect) in panes.iter().zip(rects.iter().copied()) {
        let non_neg = axis.all_non_negative || (axis.id.is_main() && main_non_neg);
        let (proj_h, bottom_inset) = pane_effective_height(
            rect.height,
            non_neg,
            axis.scale.is_inverted(),
            axis.scale.mode(),
            axis.scale.min(),
            font_size,
        );
        let bottom_margin = if bottom_inset > 0.0 { 0.0 } else { edge_margin };
        let min_move = axis.min_move(style.value_min_move);
        axis.scale.ticks_with_edge_margins_into(
            proj_h,
            mark_height,
            min_move,
            edge_margin,
            bottom_margin,
            &mut ticks,
        );
        let step = if ticks.len() >= 2 {
            tick_step_from(&ticks)
        } else {
            axis.scale.tick_step(proj_h, mark_height, min_move)
        };
        let mode = axis.scale.mode();
        let base = axis.scale.base();
        for &tick in &ticks {
            format_pane_label_into(
                &mut label_buf,
                tick,
                step,
                mode,
                base,
                style.value_min_move,
                axis.value_format.as_ref(),
                style.value_formatter.as_ref(),
            );
            normalize_digits(&label_buf, &mut digit_buf);
            max_w = max_w.max(measure_label_width(
                window,
                &digit_buf,
                font_size,
                text_color,
                FontWeight::NORMAL,
                &style.font_family,
                style.tabular_nums,
                text_cache,
            ));
        }
        if axis.id.is_main()
            && main_series_visible
            && style.show_last_price_label
            && let Some(last_value) = main_pane_last_value(model, main_series_style)
        {
            format_pane_label_into(
                &mut label_buf,
                last_value,
                step,
                mode,
                base,
                style.value_min_move,
                axis.value_format.as_ref(),
                style.value_formatter.as_ref(),
            );
            normalize_digits(&label_buf, &mut digit_buf);
            max_w = max_w.max(measure_label_width(
                window,
                &digit_buf,
                font_size,
                text_color,
                FontWeight::BOLD,
                &style.font_family,
                style.tabular_nums,
                text_cache,
            ));
            if let Some(sub) = last_price_subtitle {
                normalize_digits(sub, &mut digit_buf);
                max_w = max_w.max(measure_label_width(
                    window,
                    &digit_buf,
                    style.small_font_size,
                    text_color,
                    FontWeight::MEDIUM,
                    &style.font_family,
                    style.tabular_nums,
                    text_cache,
                ));
            }
        }
    }

    quantize_value_axis_width(max_w)
}

pub(crate) fn measure_runtime_value_axis_width(
    state: &ChartRuntime,
    text_cache: &RefCell<TextShapeCache>,
    window: &mut Window,
) -> f64 {
    let Some((_, _, _, stack_height)) = state.plot_area() else {
        return state.value_axis_width;
    };
    measure_optimal_value_axis_width(
        &state.model,
        &state.style,
        &state.panes,
        state.main_series_style,
        state.main_series_visible,
        state.last_price_subtitle.as_deref(),
        stack_height,
        Some(text_cache),
        window,
    )
}

pub(super) fn frame_right_axis_width_signature(
    frame: &ChartFrame<'_>,
    panes: &[PaneAxis],
    stack_height: f64,
    scale_factor: f64,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    stack_height.to_bits().hash(&mut hasher);
    scale_factor.to_bits().hash(&mut hasher);
    frame.style_revision.hash(&mut hasher);
    frame.style.font_family.hash(&mut hasher);
    frame.style.label_font_size.to_bits().hash(&mut hasher);
    frame.style.small_font_size.to_bits().hash(&mut hasher);
    frame.style.tabular_nums.hash(&mut hasher);
    frame.style.value_min_move.to_bits().hash(&mut hasher);
    frame.style.tick_mark_density.to_bits().hash(&mut hasher);
    frame.style.entire_text_only.hash(&mut hasher);
    frame.style.show_last_price_label.hash(&mut hasher);
    frame
        .style
        .value_formatter
        .as_ref()
        .map(|f| Arc::as_ptr(f) as *const () as usize)
        .hash(&mut hasher);
    frame.main_series_visible.hash(&mut hasher);
    std::mem::discriminant(&frame.main_series_style).hash(&mut hasher);
    frame.model.view_len().hash(&mut hasher);
    frame.model.store().revision().hash(&mut hasher);
    if let Some(sub) = frame.last_price_subtitle {
        1u8.hash(&mut hasher);
        for ch in sub.chars() {
            (if ch.is_ascii_digit() { '8' } else { ch }).hash(&mut hasher);
        }
    } else {
        0u8.hash(&mut hasher);
    }
    (frame.main_series_visible && main_pane_is_non_negative(frame.model, frame.main_series_style))
        .hash(&mut hasher);
    panes.len().hash(&mut hasher);
    for axis in panes {
        axis.id.is_main().hash(&mut hasher);
        axis.weight.to_bits().hash(&mut hasher);
        axis.all_non_negative.hash(&mut hasher);
        axis.has_histogram.hash(&mut hasher);
        axis.scale.is_inverted().hash(&mut hasher);
        std::mem::discriminant(&axis.scale.mode()).hash(&mut hasher);
        axis.scale.min().to_bits().hash(&mut hasher);
        axis.scale.max().to_bits().hash(&mut hasher);
        axis.scale.base().to_bits().hash(&mut hasher);
        hash_value_format(axis.value_format.as_ref(), &mut hasher);
    }
    main_pane_last_value(frame.model, frame.main_series_style)
        .map(f64::to_bits)
        .hash(&mut hasher);
    hasher.finish()
}

pub(super) fn frame_left_axis_width_signature(
    frame: &ChartFrame<'_>,
    panes: &[PaneAxis],
    stack_height: f64,
    scale_factor: f64,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    stack_height.to_bits().hash(&mut hasher);
    scale_factor.to_bits().hash(&mut hasher);
    frame.style_revision.hash(&mut hasher);
    frame.style.font_family.hash(&mut hasher);
    frame.style.label_font_size.to_bits().hash(&mut hasher);
    frame.style.tabular_nums.hash(&mut hasher);
    frame.style.value_min_move.to_bits().hash(&mut hasher);
    frame.style.tick_mark_density.to_bits().hash(&mut hasher);
    frame.style.entire_text_only.hash(&mut hasher);
    frame
        .style
        .value_formatter
        .as_ref()
        .map(|f| Arc::as_ptr(f) as *const () as usize)
        .hash(&mut hasher);
    frame.main_series_visible.hash(&mut hasher);
    panes.len().hash(&mut hasher);
    for axis in panes {
        axis.weight.to_bits().hash(&mut hasher);
        let Some(sec) = axis.secondary_scale(&ValueScaleId::Left) else {
            0u8.hash(&mut hasher);
            continue;
        };
        1u8.hash(&mut hasher);
        sec.mirrored_to_right.hash(&mut hasher);
        if sec.mirrored_to_right {
            axis.id.is_main().hash(&mut hasher);
            axis.is_non_negative(
                frame.model,
                frame.main_series_style,
                frame.main_series_visible,
            )
            .hash(&mut hasher);
            axis.scale.is_inverted().hash(&mut hasher);
            std::mem::discriminant(&axis.scale.mode()).hash(&mut hasher);
            axis.scale.min().to_bits().hash(&mut hasher);
        }
        sec.all_non_negative.hash(&mut hasher);
        sec.has_histogram.hash(&mut hasher);
        sec.scale.is_inverted().hash(&mut hasher);
        std::mem::discriminant(&sec.scale.mode()).hash(&mut hasher);
        sec.scale.min().to_bits().hash(&mut hasher);
        sec.scale.max().to_bits().hash(&mut hasher);
        sec.scale.base().to_bits().hash(&mut hasher);
        hash_value_format(sec.value_format.as_ref(), &mut hasher);
    }
    hasher.finish()
}

pub(super) fn measure_frame_value_axis_width(
    frame: &ChartFrame<'_>,
    panes: &[PaneAxis],
    stack_height: f64,
    window: &mut Window,
) -> f64 {
    measure_optimal_value_axis_width(
        frame.model,
        frame.style,
        panes,
        frame.main_series_style,
        frame.main_series_visible,
        frame.last_price_subtitle,
        stack_height,
        frame.cache.map(ChartRenderCache::text_cache),
        window,
    )
}

#[allow(clippy::too_many_arguments)]
fn measure_optimal_left_value_axis_width(
    model: &ChartModel,
    style: &ChartStyle,
    panes: &[PaneAxis],
    main_series_style: MainSeriesStyle,
    main_series_visible: bool,
    stack_height: f64,
    text_cache: Option<&RefCell<TextShapeCache>>,
    window: &mut Window,
) -> f64 {
    if !stack_height.is_finite() || stack_height <= 0.0 || panes.is_empty() {
        return crate::layout::DEFAULT_VALUE_AXIS_WIDTH;
    }
    let font_size = style.label_font_size;
    let text_color = to_hsla(style.muted_text);
    let (mark_height, edge_margin) = value_tick_metrics(style);
    let mut rects = Vec::new();
    pane_rects_into(0.0, stack_height, panes, &mut rects);
    let mut ticks = Vec::new();
    let mut max_w = 0.0_f64;
    let mut label_buf = String::with_capacity(24);
    let mut digit_buf = String::with_capacity(24);

    for (axis, rect) in panes.iter().zip(rects.iter().copied()) {
        let Some(sec) = axis.secondary_scale(&ValueScaleId::Left) else {
            continue;
        };
        let (proj_h, bottom_inset) = axis.scale_effective_height_and_inset(
            &ValueScaleId::Left,
            model,
            main_series_style,
            main_series_visible,
            rect.height,
            font_size,
        );
        let bottom_margin = if bottom_inset > 0.0 { 0.0 } else { edge_margin };
        let min_move = sec.min_move(style.value_min_move);
        sec.scale.ticks_with_edge_margins_into(
            proj_h,
            mark_height,
            min_move,
            edge_margin,
            bottom_margin,
            &mut ticks,
        );
        let step = if ticks.len() >= 2 {
            tick_step_from(&ticks)
        } else {
            sec.scale.tick_step(proj_h, mark_height, min_move)
        };
        let mode = sec.scale.mode();
        let base = sec.scale.base();
        for &tick in &ticks {
            format_pane_label_into(
                &mut label_buf,
                tick,
                step,
                mode,
                base,
                style.value_min_move,
                sec.value_format.as_ref(),
                style.value_formatter.as_ref(),
            );
            digit_buf.clear();
            for ch in label_buf.chars() {
                digit_buf.push(if ch.is_ascii_digit() { '8' } else { ch });
            }
            max_w = max_w.max(measure_label_width(
                window,
                &digit_buf,
                font_size,
                text_color,
                FontWeight::NORMAL,
                &style.font_family,
                style.tabular_nums,
                text_cache,
            ));
        }
    }

    quantize_value_axis_width(max_w)
}

pub(crate) fn measure_runtime_left_value_axis_width(
    state: &ChartRuntime,
    text_cache: &RefCell<TextShapeCache>,
    window: &mut Window,
) -> f64 {
    let Some((_, _, _, stack_height)) = state.plot_area() else {
        return state.left_value_axis_width;
    };
    measure_optimal_left_value_axis_width(
        &state.model,
        &state.style,
        &state.panes,
        state.main_series_style,
        state.main_series_visible,
        stack_height,
        Some(text_cache),
        window,
    )
}

pub(super) fn measure_frame_left_value_axis_width(
    frame: &ChartFrame<'_>,
    panes: &[PaneAxis],
    stack_height: f64,
    window: &mut Window,
) -> f64 {
    measure_optimal_left_value_axis_width(
        frame.model,
        frame.style,
        panes,
        frame.main_series_style,
        frame.main_series_visible,
        stack_height,
        frame.cache.map(ChartRenderCache::text_cache),
        window,
    )
}

pub(super) fn tick_step_from(ticks: &[f64]) -> f64 {
    let step = ticks
        .windows(2)
        .filter_map(|pair| {
            let diff = (pair[1] - pair[0]).abs();
            (diff.is_finite() && diff > 0.0).then_some(diff)
        })
        .fold(f64::INFINITY, f64::min);
    if step.is_finite() && step > 0.0 {
        step
    } else {
        0.01
    }
}

pub(super) fn paint_axes(
    window: &mut Window,
    cx: &mut App,
    ctx: &RenderContext<'_>,
    ticks_buf: &mut Vec<f64>,
    label_buf: &mut String,
) {
    let layout = ctx.layout;
    let show_axis = ctx.style.show_value_axis && layout.axis_w > 0.0;
    let show_left_axis = ctx.style.show_value_axis && layout.left_axis_w > 0.0;
    if show_axis {
        // Vertical right value-axis border line (crisp 1 physical pixel).
        let border_x = ctx.snap(layout.plot_right);
        let stack_height = (ctx.stack_bottom - layout.plot_y).max(0.0);
        window.paint_quad(fill(
            Bounds::new(
                point(px(border_x as f32), px(layout.plot_y as f32)),
                size(px(ctx.hairline as f32), px(stack_height as f32)),
            ),
            ctx.palette.border,
        ));
    }
    if show_left_axis {
        // Vertical left value-axis border line (crisp 1 physical pixel).
        let border_x = ctx.snap(layout.plot_x - ctx.hairline);
        let stack_height = (ctx.stack_bottom - layout.plot_y).max(0.0);
        window.paint_quad(fill(
            Bounds::new(
                point(px(border_x as f32), px(layout.plot_y as f32)),
                size(px(ctx.hairline as f32), px(stack_height as f32)),
            ),
            ctx.palette.border,
        ));
    }
    if !ctx.style.show_horizontal_grid && !show_axis && !show_left_axis {
        return;
    }

    let (mark_height, edge_margin) = value_tick_metrics(ctx.style);
    for (axis, resolved) in ctx.pane_axes.iter().zip(ctx.panes.iter()) {
        if let Some(ref projection) = resolved.projection {
            let bottom_margin = if resolved.bottom_inset > 0.0 {
                0.0
            } else {
                edge_margin
            };
            let min_move = axis.min_move(ctx.style.value_min_move);
            axis.scale.ticks_with_edge_margins_into(
                resolved.proj_h,
                mark_height,
                min_move,
                edge_margin,
                bottom_margin,
                ticks_buf,
            );
            let step = if ticks_buf.len() >= 2 {
                tick_step_from(ticks_buf)
            } else {
                resolved.value_step
            };
            paint_axis_ticks(
                window,
                cx,
                ticks_buf,
                resolved.rect.top,
                resolved.rect.height,
                projection,
                label_buf,
                ctx,
                |out, tick| {
                    format_pane_label_into(
                        out,
                        tick,
                        step,
                        resolved.scale_mode,
                        resolved.scale_base,
                        ctx.style.value_min_move,
                        axis.value_format.as_ref(),
                        ctx.style.value_formatter.as_ref(),
                    );
                },
            );
        }

        if show_left_axis
            && let Some(left_bounds) = resolved.left_axis_bounds
            && let Some((sec_idx, sec)) = axis
                .extra_scales
                .iter()
                .enumerate()
                .find(|(_, sec)| sec.id.is_left())
            && let Some(extra) = ctx.extra_scales.get(resolved.extra_scale_start + sec_idx)
            && let Some(ref left_proj) = extra.projection
        {
            let bottom_margin = if extra.bottom_inset > 0.0 {
                0.0
            } else {
                edge_margin
            };
            let min_move = sec.min_move(ctx.style.value_min_move);
            sec.scale.ticks_with_edge_margins_into(
                extra.proj_h,
                mark_height,
                min_move,
                edge_margin,
                bottom_margin,
                ticks_buf,
            );
            let step = if ticks_buf.len() >= 2 {
                tick_step_from(ticks_buf)
            } else {
                extra.value_step
            };
            paint_left_axis_ticks(
                window,
                cx,
                ticks_buf,
                left_bounds,
                left_proj,
                label_buf,
                ctx,
                |out, tick| {
                    format_pane_label_into(
                        out,
                        tick,
                        step,
                        sec.scale.mode(),
                        sec.scale.base(),
                        ctx.style.value_min_move,
                        sec.value_format.as_ref(),
                        ctx.style.value_formatter.as_ref(),
                    );
                },
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_axis_ticks(
    window: &mut Window,
    cx: &mut App,
    ticks: &[f64],
    pane_top: f64,
    pane_height: f64,
    projection: &ValueProjection,
    label_buf: &mut String,
    ctx: &RenderContext<'_>,
    format: impl Fn(&mut String, f64),
) {
    let layout = ctx.layout;
    let font_size = ctx.style.label_font_size;
    // Grid lines across the plot area (batch dashed lines into one PathBuilder).
    if ctx.style.show_horizontal_grid {
        match ctx.style.grid_line_pattern {
            LinePattern::Solid => {
                for &tick in ticks {
                    let Some(y) = projection.value_to_y(tick) else {
                        continue;
                    };
                    let yy = ctx.snap(y);
                    paint_styled_line(
                        window,
                        (layout.plot_x, yy),
                        (layout.plot_right, yy),
                        1.0,
                        LinePattern::Solid,
                        ctx.palette.grid_line,
                        ctx.hairline,
                    );
                }
            }
            LinePattern::Dashed { dash, gap } => {
                let mut builder = new_dashed_stroke(1.0, dash, gap, ctx.hairline);
                let mut has_segment = false;
                for &tick in ticks {
                    let Some(y) = projection.value_to_y(tick) else {
                        continue;
                    };
                    let yy = ctx.snap(y) as f32;
                    builder.move_to(point(px(layout.plot_x as f32), px(yy)));
                    builder.line_to(point(px(layout.plot_right as f32), px(yy)));
                    has_segment = true;
                }
                if has_segment && let Ok(path) = builder.build() {
                    window.paint_path(path, ctx.palette.grid_line);
                }
            }
        }
    }
    if !ctx.style.show_value_axis || layout.axis_w <= 0.0 {
        return;
    }
    // Right-axis ticks & left-aligned labels clipped to this pane's axis rect.
    let axis_bounds = Bounds::new(
        point(px(layout.plot_right as f32), px(pane_top as f32)),
        size(px(layout.axis_w as f32), px(pane_height as f32)),
    );
    window.with_content_mask(
        Some(ContentMask {
            bounds: axis_bounds,
        }),
        |window| {
            let label_x = (layout.plot_right + 7.0) as f32;
            let label_y_offset = f64::from(font_size) * 0.62;
            for &tick in ticks {
                let Some(y) = projection.value_to_y(tick) else {
                    continue;
                };
                let yy = ctx.snap(y);
                window.paint_quad(fill(
                    Bounds::new(
                        point(px(layout.plot_right as f32), px(yy as f32)),
                        size(px(4.0), px(ctx.hairline as f32)),
                    ),
                    ctx.palette.border,
                ));
                format(label_buf, tick);
                paint_text_aligned(
                    window,
                    cx,
                    label_buf,
                    (label_x, (yy - label_y_offset) as f32),
                    (TextAlign::Left, None),
                    (font_size, ctx.palette.muted_text, FontWeight::NORMAL),
                    ctx,
                );
            }
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_left_axis_ticks(
    window: &mut Window,
    cx: &mut App,
    ticks: &[f64],
    axis_bounds: Bounds<Pixels>,
    projection: &ValueProjection,
    label_buf: &mut String,
    ctx: &RenderContext<'_>,
    format: impl Fn(&mut String, f64),
) {
    let layout = ctx.layout;
    let font_size = ctx.style.label_font_size;
    let label_y_offset = f64::from(font_size) * 0.62;
    let right_edge = (layout.plot_x - 7.0) as f32;
    window.with_content_mask(
        Some(ContentMask {
            bounds: axis_bounds,
        }),
        |window| {
            for &tick in ticks {
                let Some(y) = projection.value_to_y(tick) else {
                    continue;
                };
                let yy = ctx.snap(y);
                window.paint_quad(fill(
                    Bounds::new(
                        point(px((layout.plot_x - 4.0) as f32), px(yy as f32)),
                        size(px(4.0), px(ctx.hairline as f32)),
                    ),
                    ctx.palette.border,
                ));
                format(label_buf, tick);
                let shaped = ctx.shape_label(
                    window,
                    label_buf,
                    font_size,
                    ctx.palette.muted_text,
                    FontWeight::NORMAL,
                    &ctx.style.font_family,
                );
                let text_x = right_edge - f32::from(shaped.width);
                let _ = shaped.paint(
                    point(px(text_x), px((yy - label_y_offset) as f32)),
                    px(font_size * 1.25),
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        },
    );
}

pub(super) fn paint_last_price(
    window: &mut Window,
    cx: &mut App,
    ctx: &RenderContext<'_>,
    label_buf: &mut String,
) {
    if !ctx.main_series_visible {
        return;
    }
    let show_line = ctx.style.show_last_price_line;
    let show_label =
        ctx.style.show_last_price_label && ctx.style.show_value_axis && ctx.layout.axis_w > 0.0;
    if !show_line && !show_label {
        return;
    }
    let layout = ctx.layout;
    let (last_value, base_color) = match ctx.main_series_style {
        MainSeriesStyle::Candlestick
        | MainSeriesStyle::HollowCandlestick
        | MainSeriesStyle::OhlcBar => {
            let Some(last_bar) = ctx.model.view_last_bar() else {
                return;
            };
            let color = if last_bar.close == last_bar.open {
                ctx.style.flat_candle.unwrap_or(ctx.style.up_candle)
            } else if last_bar.close > last_bar.open {
                ctx.style.up_candle
            } else {
                ctx.style.down_candle
            };
            (last_bar.close, color)
        }
        MainSeriesStyle::Scalar(style) => {
            let Some(value) = ctx.model.view_last_scalar() else {
                return;
            };
            let constraint = ctx
                .model
                .main_series()
                .map_or(ValueConstraint::Any, ValueSeries::constraint);
            let bar_open_close = ctx
                .model
                .view_last_bar()
                .map(|last_bar| (last_bar.open, last_bar.close));
            let color = style.resolve_color_at(Some(value), bar_open_close, constraint);
            (value, color)
        }
    };
    let Some(primary) = ctx.main_pane_slot.and_then(|slot| ctx.panes.get(slot)) else {
        return;
    };
    let Some(ref projection) = primary.projection else {
        return;
    };
    let Some(last_y) = projection.value_to_y(last_value) else {
        return;
    };
    if last_y < primary.rect.top || last_y > primary.rect.bottom() {
        return;
    }
    let color = to_hsla(base_color);
    let yy = ctx.snap(last_y);
    if show_line {
        let line_color = ctx
            .last_price_line_color
            .unwrap_or_else(|| to_hsla(base_color.with_alpha(ctx.style.last_price_line_alpha)));
        window.with_content_mask(
            Some(ContentMask {
                bounds: primary.bounds,
            }),
            |window| {
                paint_styled_line(
                    window,
                    (layout.plot_x, yy),
                    (layout.plot_right, yy),
                    ctx.style.last_price_line_width,
                    ctx.style.last_price_line_pattern,
                    line_color,
                    ctx.hairline,
                );
            },
        );
    }
    if show_label {
        let primary_format = ctx
            .main_pane_slot
            .and_then(|slot| ctx.pane_axes.get(slot))
            .and_then(|axis| axis.value_format.as_ref());
        format_pane_label_into(
            label_buf,
            last_value,
            primary.value_step,
            primary.scale_mode,
            primary.scale_base,
            ctx.style.value_min_move,
            primary_format,
            ctx.style.value_formatter.as_ref(),
        );
        paint_last_price_tag(
            window,
            cx,
            label_buf,
            ctx.last_price_subtitle,
            yy,
            primary.axis_bounds,
            color,
            ctx.palette.background,
            ctx,
        );
    }
}

pub(super) fn centered_text_y(badge_top: f64, badge_height: f64, font_size: f32) -> f64 {
    let line_height = f64::from(font_size * 1.25);
    badge_top + (badge_height - line_height) * 0.5
}

#[allow(clippy::too_many_arguments)]
fn paint_last_price_tag(
    window: &mut Window,
    cx: &mut App,
    label: &str,
    subtitle: Option<&str>,
    y_center: f64,
    axis_bounds: Bounds<Pixels>,
    background: Hsla,
    foreground: Hsla,
    ctx: &RenderContext<'_>,
) {
    let Some(sub) = subtitle else {
        paint_value_tag(
            window,
            cx,
            label,
            y_center,
            axis_bounds,
            background,
            foreground,
            0.0,
            ctx,
        );
        return;
    };
    let layout = ctx.layout;
    let font_size = ctx.style.label_font_size;
    let small_font_size = ctx.style.small_font_size;
    let badge_x = layout.plot_right + 1.0;
    let badge_w = (layout.axis_w - 1.0).max(1.0);
    let badge_h = last_price_tag_height(font_size, small_font_size, true);
    let badge_y = y_center - badge_h * 0.5;
    let line1_h = f64::from(font_size * 1.2);
    let line2_h = f64::from(small_font_size * 1.15);
    let line1_y = badge_y + (badge_h - (line1_h + line2_h)) * 0.5;
    let line2_y = line1_y + line1_h;
    let mut sub_fg = foreground;
    sub_fg.a *= 0.88;
    window.with_content_mask(
        Some(ContentMask {
            bounds: axis_bounds,
        }),
        |window| {
            window.paint_quad(fill(
                Bounds::new(
                    point(px(badge_x as f32), px(badge_y as f32)),
                    size(px(badge_w as f32), px(badge_h as f32)),
                ),
                background,
            ));
            paint_text(
                window,
                cx,
                label,
                (badge_x as f32 + 6.0, line1_y as f32),
                (font_size, foreground, FontWeight::BOLD),
                ctx,
            );
            paint_text(
                window,
                cx,
                sub,
                (badge_x as f32 + 6.0, line2_y as f32),
                (small_font_size, sub_fg, FontWeight::MEDIUM),
                ctx,
            );
        },
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_value_tag(
    window: &mut Window,
    cx: &mut App,
    label: &str,
    y_center: f64,
    axis_bounds: Bounds<Pixels>,
    background: Hsla,
    foreground: Hsla,
    corner_radius: f32,
    ctx: &RenderContext<'_>,
) {
    let layout = ctx.layout;
    let font_size = ctx.style.label_font_size;
    let badge_x = layout.plot_right + 1.0;
    let badge_w = (layout.axis_w - 1.0).max(1.0);
    let badge_h = value_axis_tag_height(font_size);
    let badge_y = y_center - badge_h * 0.5;
    window.with_content_mask(
        Some(ContentMask {
            bounds: axis_bounds,
        }),
        |window| {
            let mut quad = fill(
                Bounds::new(
                    point(px(badge_x as f32), px(badge_y as f32)),
                    size(px(badge_w as f32), px(badge_h as f32)),
                ),
                background,
            );
            if corner_radius > 0.0 {
                quad.corner_radii = Corners::all(px(corner_radius));
            }
            window.paint_quad(quad);
            let text_y = centered_text_y(badge_y, badge_h, font_size);
            paint_text(
                window,
                cx,
                label,
                (badge_x as f32 + 6.0, text_y as f32),
                (font_size, foreground, FontWeight::BOLD),
                ctx,
            );
        },
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_left_value_tag(
    window: &mut Window,
    cx: &mut App,
    label: &str,
    y_center: f64,
    axis_bounds: Bounds<Pixels>,
    background: Hsla,
    foreground: Hsla,
    corner_radius: f32,
    ctx: &RenderContext<'_>,
) {
    let layout = ctx.layout;
    let font_size = ctx.style.label_font_size;
    let badge_x = layout.x0;
    let badge_w = (layout.left_axis_w - 1.0).max(1.0);
    let badge_h = value_axis_tag_height(font_size);
    let badge_y = y_center - badge_h * 0.5;
    window.with_content_mask(
        Some(ContentMask {
            bounds: axis_bounds,
        }),
        |window| {
            let mut quad = fill(
                Bounds::new(
                    point(px(badge_x as f32), px(badge_y as f32)),
                    size(px(badge_w as f32), px(badge_h as f32)),
                ),
                background,
            );
            if corner_radius > 0.0 {
                quad.corner_radii = Corners::all(px(corner_radius));
            }
            window.paint_quad(quad);
            let text_y = centered_text_y(badge_y, badge_h, font_size);
            let shaped = ctx.shape_label(
                window,
                label,
                font_size,
                foreground,
                FontWeight::BOLD,
                &ctx.style.font_family,
            );
            let text_x = badge_x + badge_w - 6.0 - f32::from(shaped.width) as f64;
            let _ = shaped.paint(
                point(px(text_x as f32), px(text_y as f32)),
                px(font_size * 1.25),
                TextAlign::Left,
                None,
                window,
                cx,
            );
        },
    );
}

#[cfg(test)]
mod tests {
    use super::centered_text_y;
    use crate::layout::pane_effective_height;
    use gpui_klinechart_core::{ValueScale, ValueScaleMode};

    #[test]
    fn price_label_text_is_vertically_centered_in_badge() {
        let text_y = centered_text_y(10.0, 22.0, 12.0);
        assert!((text_y - 13.5).abs() < 1e-12);
        assert!(((text_y + text_y + 15.0) * 0.5 - 21.0).abs() < 1e-12);
    }

    #[test]
    fn non_negative_pane_bottom_inset_keeps_zero_tick_visible() {
        let scale = ValueScale::new(ValueScaleMode::Linear, 0.0, 100.0).unwrap();
        let (proj_h, inset) =
            pane_effective_height(120.0, true, false, scale.mode(), scale.min(), 12.0);
        assert!(inset >= 8.0);
        let ticks = scale.ticks_with_edge_margins(proj_h, 36.0, 1.0, 6.0, 0.0);
        assert!(ticks.contains(&0.0), "expected 0.0 tick, got {ticks:?}");
        assert!(ticks.iter().all(|&t| t >= 0.0));
    }
}

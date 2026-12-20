//! Unified [`crate::Primitive`] overlay rendering passes.

use std::ops::Range;

use gpui_kit::{App, Bounds, ContentMask, Window, point, px, size};

use crate::pane::{PaneId, main_pane_last_value};
use crate::primitive::{
    PrimitiveContextSpec, PrimitiveLayer, PrimitivePaintContext, VALUE_AXIS_TAG_GAP,
    ValueAxisTagScratch, last_price_tag_height, value_axis_tag_height,
};

use super::context::{RenderContext, ResolvedPane};

fn build_fullstack_context<'a>(
    visible: Range<usize>,
    ctx: &'a RenderContext<'a>,
) -> Option<PrimitivePaintContext<'a>> {
    let (primary_slot, primary) = ctx
        .main_pane_slot
        .and_then(|slot| ctx.panes.get(slot).map(|pane| (slot, pane)))
        .filter(|(_, pane)| pane.projection.is_some())
        .or_else(|| {
            ctx.panes
                .iter()
                .enumerate()
                .find(|(_, pane)| pane.projection.is_some())
        })?;
    let projection = primary.projection.as_ref()?;
    let primary_format = ctx
        .pane_axes
        .get(primary_slot)
        .and_then(|axis| axis.value_format.as_ref());
    let full_axis_bounds = Bounds::new(
        point(
            px(ctx.layout.plot_right as f32),
            px(ctx.layout.plot_y as f32),
        ),
        size(
            px(ctx.layout.axis_w as f32),
            px((ctx.stack_bottom - ctx.layout.plot_y).max(0.0) as f32),
        ),
    );
    let full_left_axis_bounds = (ctx.layout.left_axis_w > 0.0).then(|| {
        Bounds::new(
            point(px(ctx.layout.x0 as f32), px(ctx.layout.plot_y as f32)),
            size(
                px(ctx.layout.left_axis_w as f32),
                px((ctx.stack_bottom - ctx.layout.plot_y).max(0.0) as f32),
            ),
        )
    });
    let primary_extra_scales = ctx
        .pane_axes
        .get(primary_slot)
        .map_or(&[][..], |axis| axis.extra_scales.as_slice());
    Some(PrimitivePaintContext::from_spec(PrimitiveContextSpec {
        model: ctx.model,
        time_projection: ctx.time_projection,
        value_projection: projection,
        style: ctx.style,
        palette: ctx.palette,
        pane: None,
        plot_bounds: ctx.stack_bounds,
        stack_bounds: ctx.stack_bounds,
        pane_bounds: ctx.pane_bounds,
        value_axis_bounds: full_axis_bounds,
        left_value_axis_bounds: full_left_axis_bounds,
        extra_scales: primary_extra_scales,
        pane_rect_top: primary.rect.top,
        pane_rect_height: primary.rect.height,
        time_axis_bounds: ctx.time_axis_bounds,
        visible_range: visible,
        scale_factor: ctx.sf,
        hairline: ctx.hairline,
        value_mode: primary.scale_mode,
        value_base: primary.scale_base,
        value_step: primary.value_step,
        value_format: primary_format,
        text_cache: ctx.text_cache,
        main_series_style: ctx.main_series_style,
        main_series_visible: ctx.main_series_visible,
        crosshair_index: ctx.crosshair_index,
        series: ctx.primitive_series,
        resolved_axis_tag_ys: &[],
    }))
}

fn build_pane_context<'a>(
    pane_slot: usize,
    pane: &'a PaneId,
    resolved: &'a ResolvedPane,
    visible: Range<usize>,
    ctx: &'a RenderContext<'a>,
) -> Option<PrimitivePaintContext<'a>> {
    let projection = resolved.projection.as_ref()?;
    let value_format = ctx
        .pane_axes
        .get(pane_slot)
        .and_then(|axis| axis.value_format.as_ref());
    let extra_scales = ctx
        .pane_axes
        .get(pane_slot)
        .map_or(&[][..], |axis| axis.extra_scales.as_slice());
    Some(PrimitivePaintContext::from_spec(PrimitiveContextSpec {
        model: ctx.model,
        time_projection: ctx.time_projection,
        value_projection: projection,
        style: ctx.style,
        palette: ctx.palette,
        pane: Some(pane),
        plot_bounds: resolved.bounds,
        stack_bounds: ctx.stack_bounds,
        pane_bounds: ctx.pane_bounds,
        value_axis_bounds: resolved.axis_bounds,
        left_value_axis_bounds: resolved.left_axis_bounds,
        extra_scales,
        pane_rect_top: resolved.rect.top,
        pane_rect_height: resolved.rect.height,
        time_axis_bounds: ctx.time_axis_bounds,
        visible_range: visible,
        scale_factor: ctx.sf,
        hairline: ctx.hairline,
        value_mode: resolved.scale_mode,
        value_base: resolved.scale_base,
        value_step: resolved.value_step,
        value_format,
        text_cache: ctx.text_cache,
        main_series_style: ctx.main_series_style,
        main_series_visible: ctx.main_series_visible,
        crosshair_index: ctx.crosshair_index,
        series: ctx.primitive_series,
        resolved_axis_tag_ys: &[],
    }))
}

pub(super) fn paint_fullstack_layer(
    window: &mut Window,
    cx: &mut App,
    layer: PrimitiveLayer,
    visible: Range<usize>,
    ctx: &RenderContext<'_>,
) {
    if ctx.primitives.is_empty() {
        return;
    }
    let Some(prim_ctx) = build_fullstack_context(visible, ctx) else {
        return;
    };
    let bounds = ctx.stack_bounds;
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        ctx.primitives.for_each_fullstack(|primitive| {
            if primitive.layer() == layer {
                primitive.paint_plot(&prim_ctx, window, cx);
            }
        });
    });
}

pub(super) fn paint_behind_grid_panes(
    window: &mut Window,
    cx: &mut App,
    visible: Range<usize>,
    ctx: &RenderContext<'_>,
) {
    if ctx.primitives.is_empty() {
        return;
    }
    for (pane_slot, resolved) in ctx.panes.iter().enumerate() {
        if !resolved.rect.height.is_finite()
            || resolved.rect.height <= 0.0
            || resolved.projection.is_none()
        {
            continue;
        }
        window.with_content_mask(
            Some(ContentMask {
                bounds: resolved.bounds,
            }),
            |window| {
                paint_pane_overlays(
                    window,
                    cx,
                    pane_slot,
                    PrimitiveLayer::BehindGrid,
                    resolved,
                    visible.clone(),
                    ctx,
                );
            },
        );
    }
}

pub(super) fn paint_pane_overlays(
    window: &mut Window,
    cx: &mut App,
    pane_slot: usize,
    layer: PrimitiveLayer,
    resolved: &ResolvedPane,
    visible: Range<usize>,
    ctx: &RenderContext<'_>,
) {
    if resolved.projection.is_none() {
        return;
    }
    ctx.primitives
        .for_each_in_pane(pane_slot, ctx.pane_axes, |pane, primitive| {
            if primitive.layer() == layer
                && let Some(prim_ctx) =
                    build_pane_context(pane_slot, pane, resolved, visible.clone(), ctx)
            {
                primitive.paint_plot(&prim_ctx, window, cx);
            }
        });
}

pub(super) fn paint_overlay_axes(
    window: &mut Window,
    cx: &mut App,
    visible: Range<usize>,
    ctx: &RenderContext<'_>,
    tag_scratch: &mut ValueAxisTagScratch,
) {
    if ctx.primitives.is_empty() {
        return;
    }
    let badge_h = value_axis_tag_height(ctx.style.label_font_size);
    for (pane_slot, resolved) in ctx.panes.iter().enumerate() {
        if !resolved.rect.height.is_finite()
            || resolved.rect.height <= 0.0
            || resolved.projection.is_none()
        {
            continue;
        }
        let Some(ref projection) = resolved.projection else {
            continue;
        };
        let value_format = ctx
            .pane_axes
            .get(pane_slot)
            .and_then(|axis| axis.value_format.as_ref());

        // Pass 1: Collect desired tag centers from all pane-scoped primitives
        // in registration order (independent of layer).
        tag_scratch.clear();
        ctx.primitives
            .for_each_in_pane(pane_slot, ctx.pane_axes, |pane, primitive| {
                let extra_scales = ctx
                    .pane_axes
                    .get(pane_slot)
                    .map_or(&[][..], |axis| axis.extra_scales.as_slice());
                let base_ctx = PrimitivePaintContext::from_spec(PrimitiveContextSpec {
                    model: ctx.model,
                    time_projection: ctx.time_projection,
                    value_projection: projection,
                    style: ctx.style,
                    palette: ctx.palette,
                    pane: Some(pane),
                    plot_bounds: resolved.bounds,
                    stack_bounds: ctx.stack_bounds,
                    pane_bounds: ctx.pane_bounds,
                    value_axis_bounds: resolved.axis_bounds,
                    left_value_axis_bounds: resolved.left_axis_bounds,
                    extra_scales,
                    pane_rect_top: resolved.rect.top,
                    pane_rect_height: resolved.rect.height,
                    time_axis_bounds: ctx.time_axis_bounds,
                    visible_range: visible.clone(),
                    scale_factor: ctx.sf,
                    hairline: ctx.hairline,
                    value_mode: resolved.scale_mode,
                    value_base: resolved.scale_base,
                    value_step: resolved.value_step,
                    value_format,
                    text_cache: ctx.text_cache,
                    main_series_style: ctx.main_series_style,
                    main_series_visible: ctx.main_series_visible,
                    crosshair_index: ctx.crosshair_index,
                    series: ctx.primitive_series,
                    resolved_axis_tag_ys: &[],
                });
                let start = tag_scratch.raw_ys.len();
                primitive.collect_value_axis_tags(&base_ctx, &mut tag_scratch.raw_ys);
                let end = tag_scratch.raw_ys.len();
                tag_scratch.ranges.push((start, end));
            });
        if tag_scratch.ranges.is_empty() {
            continue;
        }
        if !tag_scratch.raw_ys.is_empty() {
            let fixed_obstacle = if resolved.is_primary
                && ctx.main_series_visible
                && ctx.style.show_last_price_label
            {
                let fixed_h = last_price_tag_height(
                    ctx.style.label_font_size,
                    ctx.style.small_font_size,
                    ctx.last_price_subtitle.is_some(),
                );
                main_pane_last_value(ctx.model, ctx.main_series_style)
                    .and_then(|value| projection.value_to_y(value))
                    .filter(|&y| y >= resolved.rect.top && y <= resolved.rect.bottom())
                    .map(|y| (ctx.snap(y), fixed_h))
            } else {
                None
            };
            tag_scratch.resolve(
                resolved.rect.top,
                resolved.rect.bottom(),
                fixed_obstacle,
                badge_h,
                VALUE_AXIS_TAG_GAP,
            );
        }

        // Pass 2: Paint value-axis overlays with each primitive's resolved slice.
        let mut prim_idx = 0usize;
        window.with_content_mask(
            Some(ContentMask {
                bounds: resolved.axis_bounds,
            }),
            |window| {
                // Stage 7: Pane-scoped primitives only, in registration order (independent of layer).
                ctx.primitives
                    .for_each_in_pane(pane_slot, ctx.pane_axes, |pane, primitive| {
                        let range = tag_scratch.ranges.get(prim_idx).copied().unwrap_or((0, 0));
                        prim_idx += 1;
                        let slice = tag_scratch.resolved_ys.get(range.0..range.1).unwrap_or(&[]);
                        if let Some(prim_ctx) =
                            build_pane_context(pane_slot, pane, resolved, visible.clone(), ctx)
                        {
                            primitive.paint_value_axis(
                                &prim_ctx.with_resolved_axis_tag_ys(slice),
                                window,
                                cx,
                            );
                        }
                    });
            },
        );
    }
}

pub(super) fn paint_time_axis_primitives(
    window: &mut Window,
    cx: &mut App,
    visible: Range<usize>,
    ctx: &RenderContext<'_>,
) {
    if ctx.primitives.is_empty() {
        return;
    }
    let bounds = ctx.time_axis_bounds;
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        // Stage 10: FullStack (0..N) then Pane (0..N).
        if let Some(full_ctx) = build_fullstack_context(visible.clone(), ctx) {
            ctx.primitives.for_each_fullstack(|primitive| {
                primitive.paint_time_axis(&full_ctx, window, cx);
            });
        }
        for (pane_slot, resolved) in ctx.panes.iter().enumerate() {
            if !resolved.rect.height.is_finite()
                || resolved.rect.height <= 0.0
                || resolved.projection.is_none()
            {
                continue;
            }
            ctx.primitives
                .for_each_in_pane(pane_slot, ctx.pane_axes, |pane, primitive| {
                    if let Some(prim_ctx) =
                        build_pane_context(pane_slot, pane, resolved, visible.clone(), ctx)
                    {
                        primitive.paint_time_axis(&prim_ctx, window, cx);
                    }
                });
        }
    });
}

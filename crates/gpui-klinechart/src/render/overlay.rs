//! Unified [`crate::Primitive`] overlay rendering passes.

use std::ops::Range;

use gpui_kit::{App, Bounds, ContentMask, Window, point, px, size};

use crate::pane::main_pane_last_value;
use crate::primitive::{
    PrimitiveLayer, PrimitivePaintContext, TextShaper, VALUE_AXIS_TAG_GAP, last_price_tag_height,
    value_axis_tag_height,
};
use crate::runtime::axis_tags::ValueAxisTagScratch;
use crate::runtime::overlay::{build_fullstack_primitive_context, build_pane_primitive_context};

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
    build_fullstack_primitive_context(
        ctx.model,
        ctx.time_projection,
        projection,
        ctx.style,
        ctx.palette,
        ctx.pane_axes,
        primary_slot,
        primary.rect,
        ctx.stack_bounds,
        ctx.pane_bounds,
        full_axis_bounds,
        full_left_axis_bounds,
        ctx.time_axis_bounds,
        visible,
        ctx.sf,
        primary.value_step,
        ctx.text_cache.map(|c| c as &dyn TextShaper),
        ctx.main_series_style,
        ctx.main_series_visible,
        ctx.resolved_crosshair,
        ctx.crosshair_pinned,
        ctx.cursor_position,
        ctx.primitive_series,
    )
}

fn build_pane_context<'a>(
    pane_slot: usize,
    resolved: &'a ResolvedPane,
    visible: Range<usize>,
    ctx: &'a RenderContext<'a>,
) -> Option<PrimitivePaintContext<'a>> {
    let projection = resolved.projection.as_ref()?;
    build_pane_primitive_context(
        ctx.model,
        ctx.time_projection,
        projection,
        ctx.style,
        ctx.palette,
        ctx.pane_axes,
        pane_slot,
        resolved.rect,
        ctx.stack_bounds,
        ctx.pane_bounds,
        resolved.axis_bounds,
        resolved.left_axis_bounds,
        ctx.time_axis_bounds,
        visible,
        ctx.sf,
        resolved.value_step,
        ctx.text_cache.map(|c| c as &dyn TextShaper),
        ctx.main_series_style,
        ctx.main_series_visible,
        ctx.resolved_crosshair,
        ctx.crosshair_pinned,
        ctx.cursor_position,
        ctx.primitive_series,
    )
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
        ctx.primitives
            .for_each_fullstack_in_layer(layer, |primitive| {
                primitive.paint_plot(&prim_ctx, window, cx);
            });
    });
}

pub(super) fn paint_pane_layer(
    window: &mut Window,
    cx: &mut App,
    layer: PrimitiveLayer,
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
                paint_pane_overlays(window, cx, pane_slot, layer, resolved, visible.clone(), ctx);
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
        .for_each_in_pane_layer(pane_slot, ctx.pane_axes, layer, |primitive| {
            if let Some(prim_ctx) = build_pane_context(pane_slot, resolved, visible.clone(), ctx) {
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

        // Pass 1: Collect desired tag centers from all pane-scoped primitives
        // in registration order (independent of layer).
        tag_scratch.clear();
        ctx.primitives
            .for_each_in_pane(pane_slot, ctx.pane_axes, |primitive| {
                let start = tag_scratch.raw_ys.len();
                if let Some(base_ctx) =
                    build_pane_context(pane_slot, resolved, visible.clone(), ctx)
                {
                    primitive.collect_value_axis_tags(&base_ctx, &mut tag_scratch.raw_ys);
                }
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
                    .for_each_in_pane(pane_slot, ctx.pane_axes, |primitive| {
                        let range = tag_scratch.ranges.get(prim_idx).copied().unwrap_or((0, 0));
                        prim_idx += 1;
                        let slice = tag_scratch.resolved_ys.get(range.0..range.1).unwrap_or(&[]);
                        if let Some(prim_ctx) =
                            build_pane_context(pane_slot, resolved, visible.clone(), ctx)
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
                .for_each_in_pane(pane_slot, ctx.pane_axes, |primitive| {
                    if let Some(prim_ctx) =
                        build_pane_context(pane_slot, resolved, visible.clone(), ctx)
                    {
                        primitive.paint_time_axis(&prim_ctx, window, cx);
                    }
                });
        }
    });
}

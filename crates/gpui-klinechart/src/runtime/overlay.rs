//! Unified [`Primitive`] registry, pane-slot binding, and strict 12-stage
//! reverse hit-testing.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::{App, Bounds, Pixels, Point, Window, point, px, size};
use gpui_klinechart_core::{ChartModel, TimeProjection, ValueProjection};

use crate::error::ChartError;
use crate::layout::{PaneRect, pane_effective_height, pane_index_at_y, pane_rects_into};
use crate::options::CrosshairMode;
use crate::pane::{PaneAxis, PaneId, main_pane_last_value};
use crate::primitive::{
    Primitive, PrimitiveContextSpec, PrimitiveHit, PrimitiveHitPass, PrimitiveId, PrimitiveLayer,
    PrimitivePaintContext, PrimitiveScope, RenderPalette, SeriesList, TextShaper,
    VALUE_AXIS_TAG_GAP, last_price_tag_height, value_axis_tag_height,
};
use crate::style::{ChartStyle, MainSeriesStyle, value_tick_metrics};

use super::ChartRuntime;
use super::crosshair::{ResolvedCrosshair, resolve_external_crosshair, resolve_pinned_crosshair};

pub(crate) struct PrimitiveEntry {
    pub(crate) id: PrimitiveId,
    /// Cached at [`ChartRuntime::try_add_primitive`] and refreshed on
    /// [`ChartRuntime::invalidate_primitives`] so render and hit-test loops
    /// never re-query `primitive.scope()`.
    pub(crate) scope: PrimitiveScope,
    /// Cached at [`ChartRuntime::try_add_primitive`] and refreshed on
    /// [`ChartRuntime::invalidate_primitives`] so render and hit-test loops
    /// never re-query `primitive.layer()`.
    pub(crate) layer: PrimitiveLayer,
    pub(crate) primitive: Box<dyn Primitive>,
    /// Cached at [`ChartRuntime::try_add_primitive`] and refreshed on
    /// [`ChartRuntime::invalidate_primitives`] so non-interactive overlays
    /// skip hit-test geometry setup and traversal on pointer move.
    pub(crate) hit_testable: bool,
    /// When `false`, skipped by painting, autoscale, and hit-testing without
    /// losing registration order or [`PrimitiveId`].
    pub(crate) visible: bool,
    /// `None` for `FullStack` or an unresolved pane; `Some(slot)` indexing
    /// [`ChartRuntime::panes`].
    pub(crate) pane_slot: Option<usize>,
}

#[allow(clippy::too_many_arguments)]
fn build_primitive_context_inner<'a>(
    model: &'a ChartModel,
    time_projection: Option<&'a TimeProjection>,
    value_projection: &'a ValueProjection,
    style: &'a ChartStyle,
    palette: RenderPalette,
    pane_axes: &'a [PaneAxis],
    slot: usize,
    pane: Option<&'a PaneId>,
    plot_bounds: Bounds<Pixels>,
    rect: PaneRect,
    stack_bounds: Bounds<Pixels>,
    pane_bounds: &'a [Bounds<Pixels>],
    value_axis_bounds: Bounds<Pixels>,
    left_value_axis_bounds: Option<Bounds<Pixels>>,
    time_axis_bounds: Bounds<Pixels>,
    visible_range: Range<usize>,
    scale_factor: f64,
    value_step: f64,
    text_shaper: Option<&'a dyn TextShaper>,
    main_series_style: MainSeriesStyle,
    main_series_visible: bool,
    resolved_crosshair: Option<ResolvedCrosshair>,
    crosshair_pinned: bool,
    cursor_position: Option<Point<Pixels>>,
    series: &'a dyn SeriesList,
) -> Option<PrimitivePaintContext<'a>> {
    let axis = pane_axes.get(slot)?;
    let horiz_crosshair = resolved_crosshair.filter(|c| c.show_horizontal);
    let crosshair_pane =
        horiz_crosshair.and_then(|c| pane_axes.get(c.pane_index).map(|axis| &axis.id));
    let scoped_crosshair = match pane {
        None => horiz_crosshair,
        Some(_) => horiz_crosshair.filter(|c| c.pane_index == slot),
    };
    Some(PrimitivePaintContext::from_spec(PrimitiveContextSpec {
        model,
        time_projection,
        value_projection,
        style,
        palette,
        pane,
        plot_bounds,
        stack_bounds,
        pane_bounds,
        value_axis_bounds,
        left_value_axis_bounds,
        pane_axis: axis,
        pane_rect_top: rect.top,
        pane_rect_height: rect.height,
        time_axis_bounds,
        visible_range,
        scale_factor,
        hairline: 1.0 / scale_factor,
        value_mode: axis.scale.mode(),
        value_base: axis.scale.base(),
        value_step,
        value_format: axis.value_format.as_ref(),
        text_shaper,
        main_series_style,
        main_series_visible,
        crosshair_index: resolved_crosshair.and_then(|c| c.nearest_index),
        crosshair_pane,
        crosshair_y: scoped_crosshair.map(|c| c.y),
        crosshair_value: scoped_crosshair.and_then(|c| c.value),
        crosshair_pinned,
        cursor_position,
        series,
        resolved_axis_tag_ys: &[],
    }))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_fullstack_primitive_context<'a>(
    model: &'a ChartModel,
    time_projection: Option<&'a TimeProjection>,
    value_projection: &'a ValueProjection,
    style: &'a ChartStyle,
    palette: RenderPalette,
    pane_axes: &'a [PaneAxis],
    primary_slot: usize,
    primary_rect: PaneRect,
    stack_bounds: Bounds<Pixels>,
    pane_bounds: &'a [Bounds<Pixels>],
    value_axis_bounds: Bounds<Pixels>,
    left_value_axis_bounds: Option<Bounds<Pixels>>,
    time_axis_bounds: Bounds<Pixels>,
    visible_range: Range<usize>,
    scale_factor: f64,
    value_step: f64,
    text_shaper: Option<&'a dyn TextShaper>,
    main_series_style: MainSeriesStyle,
    main_series_visible: bool,
    resolved_crosshair: Option<ResolvedCrosshair>,
    crosshair_pinned: bool,
    cursor_position: Option<Point<Pixels>>,
    series: &'a dyn SeriesList,
) -> Option<PrimitivePaintContext<'a>> {
    build_primitive_context_inner(
        model,
        time_projection,
        value_projection,
        style,
        palette,
        pane_axes,
        primary_slot,
        None,
        stack_bounds,
        primary_rect,
        stack_bounds,
        pane_bounds,
        value_axis_bounds,
        left_value_axis_bounds,
        time_axis_bounds,
        visible_range,
        scale_factor,
        value_step,
        text_shaper,
        main_series_style,
        main_series_visible,
        resolved_crosshair,
        crosshair_pinned,
        cursor_position,
        series,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_pane_primitive_context<'a>(
    model: &'a ChartModel,
    time_projection: Option<&'a TimeProjection>,
    value_projection: &'a ValueProjection,
    style: &'a ChartStyle,
    palette: RenderPalette,
    pane_axes: &'a [PaneAxis],
    pane_slot: usize,
    pane_rect: PaneRect,
    stack_bounds: Bounds<Pixels>,
    pane_bounds: &'a [Bounds<Pixels>],
    value_axis_bounds: Bounds<Pixels>,
    left_value_axis_bounds: Option<Bounds<Pixels>>,
    time_axis_bounds: Bounds<Pixels>,
    visible_range: Range<usize>,
    scale_factor: f64,
    value_step: f64,
    text_shaper: Option<&'a dyn TextShaper>,
    main_series_style: MainSeriesStyle,
    main_series_visible: bool,
    resolved_crosshair: Option<ResolvedCrosshair>,
    crosshair_pinned: bool,
    cursor_position: Option<Point<Pixels>>,
    series: &'a dyn SeriesList,
) -> Option<PrimitivePaintContext<'a>> {
    let axis = pane_axes.get(pane_slot)?;
    let plot_bounds = *pane_bounds.get(pane_slot)?;
    build_primitive_context_inner(
        model,
        time_projection,
        value_projection,
        style,
        palette,
        pane_axes,
        pane_slot,
        Some(&axis.id),
        plot_bounds,
        pane_rect,
        stack_bounds,
        pane_bounds,
        value_axis_bounds,
        left_value_axis_bounds,
        time_axis_bounds,
        visible_range,
        scale_factor,
        value_step,
        text_shaper,
        main_series_style,
        main_series_visible,
        resolved_crosshair,
        crosshair_pinned,
        cursor_position,
        series,
    )
}

fn bounds_contains(bounds: Bounds<Pixels>, pt: Point<Pixels>) -> bool {
    let x = f32::from(pt.x);
    let y = f32::from(pt.y);
    let x0 = f32::from(bounds.origin.x);
    let y0 = f32::from(bounds.origin.y);
    let x1 = x0 + f32::from(bounds.size.width);
    let y1 = y0 + f32::from(bounds.size.height);
    x >= x0 && x <= x1 && y >= y0 && y <= y1
}

fn pane_slot_in(panes: &[crate::pane::PaneAxis], main_slot: usize, pane: &PaneId) -> Option<usize> {
    if pane.is_main() {
        Some(main_slot)
    } else {
        panes.iter().position(|axis| axis.id == *pane)
    }
}

impl ChartRuntime {
    pub(crate) fn resolve_pane_slot(&self, pane: &PaneId) -> Option<usize> {
        pane_slot_in(&self.panes, self.main_pane_slot, pane)
    }

    pub(crate) fn resolve_scope_slot(&self, scope: &PrimitiveScope) -> Option<usize> {
        match scope {
            PrimitiveScope::FullStack => None,
            PrimitiveScope::Pane(pane) => self.resolve_pane_slot(pane),
        }
    }

    pub(crate) fn resolve_overlay_pane_slots(&mut self) {
        let panes = &self.panes;
        let main_slot = self.main_pane_slot;
        for entry in &mut self.primitives {
            entry.pane_slot = match &entry.scope {
                PrimitiveScope::FullStack => None,
                PrimitiveScope::Pane(pane) => pane_slot_in(panes, main_slot, pane),
            };
        }
    }

    pub(crate) fn primitive_count(&self) -> usize {
        self.primitives.len()
    }

    pub(crate) fn has_hit_testable_primitives(&self) -> bool {
        self.primitives
            .iter()
            .any(|entry| entry.visible && entry.hit_testable)
    }

    pub(crate) fn is_primitive_visible(&self, id: PrimitiveId) -> Option<bool> {
        self.primitives
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.visible)
    }

    pub(crate) fn try_set_primitive_visible(
        &mut self,
        id: PrimitiveId,
        visible: bool,
    ) -> Result<bool, ChartError> {
        let Some(entry) = self.primitives.iter_mut().find(|entry| entry.id == id) else {
            return Err(ChartError::PrimitiveNotFound { primitive_id: id });
        };
        if entry.visible == visible {
            return Ok(false);
        }
        entry.visible = visible;
        self.invalidate_crosshair_cache();
        let _ = self.refit_auto_panes();
        Ok(true)
    }

    pub(crate) fn primitive_ids(&self) -> Vec<PrimitiveId> {
        self.primitives.iter().map(|entry| entry.id).collect()
    }

    pub(crate) fn try_add_primitive(
        &mut self,
        primitive: Box<dyn Primitive>,
    ) -> Result<PrimitiveId, ChartError> {
        let scope = primitive.scope();
        if let PrimitiveScope::Pane(ref pane) = scope {
            Self::validate_pane(pane)?;
        }
        let layer = primitive.layer();
        let hit_testable = primitive.is_hit_testable();
        let id = PrimitiveId::new(self.next_primitive_id);
        self.next_primitive_id = self.next_primitive_id.wrapping_add(1);
        let pane_slot = self.resolve_scope_slot(&scope);
        self.primitives.push(PrimitiveEntry {
            id,
            scope,
            layer,
            primitive,
            hit_testable,
            visible: true,
            pane_slot,
        });
        let _ = self.refit_auto_panes();
        Ok(id)
    }

    pub(crate) fn try_remove_primitive(&mut self, id: PrimitiveId) -> Result<(), ChartError> {
        let Some(index) = self.primitives.iter().position(|e| e.id == id) else {
            return Err(ChartError::PrimitiveNotFound { primitive_id: id });
        };
        self.primitives.remove(index);
        let _ = self.refit_auto_panes();
        Ok(())
    }

    pub(crate) fn clear_primitives(&mut self) -> bool {
        if self.primitives.is_empty() {
            return false;
        }
        self.primitives.clear();
        let _ = self.refit_auto_panes();
        true
    }

    pub(crate) fn invalidate_primitives(&mut self) -> bool {
        let panes = &self.panes;
        let main_slot = self.main_pane_slot;
        for entry in &mut self.primitives {
            let scope = entry.primitive.scope();
            let valid_scope = match &scope {
                PrimitiveScope::FullStack => true,
                PrimitiveScope::Pane(pane) => Self::validate_pane(pane).is_ok(),
            };
            if valid_scope {
                entry.pane_slot = match &scope {
                    PrimitiveScope::FullStack => None,
                    PrimitiveScope::Pane(pane) => pane_slot_in(panes, main_slot, pane),
                };
                entry.scope = scope;
            }
            entry.layer = entry.primitive.layer();
            entry.hit_testable = entry.primitive.is_hit_testable();
        }
        self.invalidate_crosshair_cache();
        self.refit_auto_panes()
    }

    /// Hit-tests mounted primitives at `window_pos` in exact reverse of the
    /// 12-stage draw order using half-open `[top, bottom)` pane selection
    /// matching `ChartPointerEvent` and `resolve_crosshair`.
    pub(crate) fn hit_test_primitives(
        &self,
        window_pos: Point<Pixels>,
    ) -> Option<(PrimitiveId, PrimitiveHit)> {
        if !self.has_hit_testable_primitives() || self.panes.is_empty() {
            return None;
        }
        let bounds = self.bounds?;
        let (local_plot_x, local_plot_y, plot_w, stack_height) = self.plot_area()?;
        let x0 = f32::from(bounds.origin.x) as f64;
        let y0 = f32::from(bounds.origin.y) as f64;
        let plot_x = x0 + local_plot_x;
        let stack_top = y0 + local_plot_y;
        let stack_bottom = stack_top + stack_height;
        let plot_right = plot_x + plot_w;
        let left_axis_w = self.effective_left_axis_width();
        let axis_w = self.effective_value_axis_width();
        let time_h = self.effective_time_axis_height();

        let time_projection = self.model.time_projection(plot_x, plot_w);
        let visible = time_projection
            .as_ref()
            .map_or(0..0, |proj| proj.visible_range());
        let mut rects = self.hit_rects_scratch.borrow_mut();
        pane_rects_into(stack_top, stack_height, &self.panes, &mut rects);
        let rects: &[PaneRect] = &rects;
        let (mark_height, _) = value_tick_metrics(&self.style);

        let stack_bounds = Bounds::new(
            point(px(plot_x as f32), px(stack_top as f32)),
            size(px(plot_w as f32), px(stack_height as f32)),
        );
        let full_axis_bounds = Bounds::new(
            point(px(plot_right as f32), px(stack_top as f32)),
            size(px(axis_w as f32), px(stack_height as f32)),
        );
        let full_left_axis_bounds = (left_axis_w > 0.0).then(|| {
            Bounds::new(
                point(px(x0 as f32), px(stack_top as f32)),
                size(px(left_axis_w as f32), px(stack_height as f32)),
            )
        });
        let time_axis_bounds = Bounds::new(
            point(px(plot_x as f32), px(stack_bottom as f32)),
            size(px(plot_w as f32), px(time_h as f32)),
        );
        let mut pane_bounds = self.hit_pane_bounds_scratch.borrow_mut();
        pane_bounds.clear();
        pane_bounds.reserve(rects.len());
        for rect in rects {
            pane_bounds.push(Bounds::new(
                point(px(plot_x as f32), px(rect.top as f32)),
                size(px(plot_w as f32), px(rect.height as f32)),
            ));
        }
        let pane_bounds: &[Bounds<Pixels>] = &pane_bounds;

        let palette = self.cached_palette;
        let sf = self.scale_factor.max(1.0);
        let series_slice = self.external_series.as_slice();
        let series_list: &dyn crate::primitive::SeriesList = &series_slice;
        let crosshair_mode = self.effective_crosshair_mode();
        let local_at_pos = self
            .local_from_window(window_pos)
            .filter(|&pt| self.point_in_bounds(pt));
        let cursor_position = local_at_pos.map(|_| window_pos);
        let mut crosshair_pinned = false;
        let resolved_crosshair = if crosshair_mode == CrosshairMode::Hidden {
            None
        } else {
            self.pinned_crosshair
                .as_ref()
                .and_then(|pinned| {
                    let resolved = resolve_pinned_crosshair(
                        pinned,
                        crosshair_mode,
                        plot_x,
                        plot_w,
                        &self.model,
                        time_projection.as_ref(),
                        &self.panes,
                        rects,
                        self.main_series_style,
                        self.main_series_visible,
                        self.style.label_font_size,
                        |_| None,
                    );
                    if resolved.is_some() {
                        crosshair_pinned = true;
                    }
                    resolved
                })
                .or_else(|| {
                    local_at_pos.and_then(|local| {
                        self.resolve_crosshair_cached_with_rects(
                            local,
                            crosshair_mode,
                            rects,
                            time_projection.as_ref(),
                        )
                    })
                })
                .or_else(|| {
                    let ts = self.external_crosshair_timestamp?;
                    resolve_external_crosshair(
                        ts,
                        crosshair_mode,
                        plot_x,
                        plot_w,
                        &self.model,
                        time_projection.as_ref(),
                    )
                })
        };

        let pane_proj_and_step = |slot: usize| {
            let rect = *rects.get(slot)?;
            let axis = self.panes.get(slot)?;
            if !rect.height.is_finite() || rect.height <= 0.0 {
                return None;
            }
            let non_neg = axis.is_non_negative(
                &self.model,
                self.main_series_style,
                self.main_series_visible,
            );
            let (proj_h, _) = pane_effective_height(
                rect.height,
                non_neg,
                axis.scale.is_inverted(),
                axis.scale.mode(),
                axis.scale.min(),
                self.style.label_font_size,
            );
            let proj = axis.scale.projection(rect.top, proj_h)?;
            let step = axis.scale.tick_step(
                proj_h,
                mark_height,
                axis.min_move(self.style.value_min_move),
            );
            Some((slot, rect, proj, step))
        };

        // Pick primary pane projection for FullStack; fall back to any valid pane so a
        // collapsed primary pane does not block FullStack hit-testing on sibling panes.
        let full_axis_info = pane_proj_and_step(self.main_pane_slot)
            .or_else(|| (0..self.panes.len()).find_map(pane_proj_and_step));

        let hit_fullstack = |pass: PrimitiveHitPass,
                             layer: Option<PrimitiveLayer>|
         -> Option<(PrimitiveId, PrimitiveHit)> {
            if !self.primitives.iter().any(|entry| {
                entry.visible
                    && entry.hit_testable
                    && entry.scope == PrimitiveScope::FullStack
                    && layer.is_none_or(|l| entry.layer == l)
            }) {
                return None;
            }
            let (primary_slot, rect, proj, step) = full_axis_info.as_ref()?;
            let ctx = build_fullstack_primitive_context(
                &self.model,
                time_projection.as_ref(),
                proj,
                &self.style,
                palette,
                &self.panes,
                *primary_slot,
                *rect,
                stack_bounds,
                pane_bounds,
                full_axis_bounds,
                full_left_axis_bounds,
                time_axis_bounds,
                visible.clone(),
                sf,
                *step,
                None,
                self.main_series_style,
                self.main_series_visible,
                resolved_crosshair,
                crosshair_pinned,
                cursor_position,
                series_list,
            )?;
            for entry in self.primitives.iter().rev() {
                if entry.visible
                    && entry.hit_testable
                    && entry.scope == PrimitiveScope::FullStack
                    && layer.is_none_or(|l| entry.layer == l)
                    && let Some(hit) = entry.primitive.hit_test(window_pos, pass, &ctx)
                {
                    return Some((entry.id, hit));
                }
            }
            None
        };

        // Precompute projection and context once per pane slot rather than per primitive.
        let hit_pane = |pane_slot: usize,
                        pass: PrimitiveHitPass,
                        layer: Option<PrimitiveLayer>|
         -> Option<(PrimitiveId, PrimitiveHit)> {
            if !self.primitives.iter().any(|entry| {
                entry.visible
                    && entry.hit_testable
                    && entry.pane_slot == Some(pane_slot)
                    && layer.is_none_or(|l| entry.layer == l)
            }) {
                return None;
            }
            let (_, rect, proj, step) = pane_proj_and_step(pane_slot)?;
            let axis = self.panes.get(pane_slot)?;
            let p_axis = Bounds::new(
                point(px(plot_right as f32), px(rect.top as f32)),
                size(px(axis_w as f32), px(rect.height as f32)),
            );
            let p_left_axis = (left_axis_w > 0.0 && axis.has_left_scale()).then(|| {
                Bounds::new(
                    point(px(x0 as f32), px(rect.top as f32)),
                    size(px(left_axis_w as f32), px(rect.height as f32)),
                )
            });
            let ctx = build_pane_primitive_context(
                &self.model,
                time_projection.as_ref(),
                &proj,
                &self.style,
                palette,
                &self.panes,
                pane_slot,
                rect,
                stack_bounds,
                pane_bounds,
                p_axis,
                p_left_axis,
                time_axis_bounds,
                visible.clone(),
                sf,
                step,
                None,
                self.main_series_style,
                self.main_series_visible,
                resolved_crosshair,
                crosshair_pinned,
                cursor_position,
                series_list,
            )?;
            if pass == PrimitiveHitPass::ValueAxis {
                let mut tag_scratch = self.hit_axis_tags_scratch.borrow_mut();
                tag_scratch.clear();
                // Collect tags from ALL pane-scoped primitives (including
                // non-hit-testable ones) so resolved slots match paint_overlay_axes.
                for entry in &self.primitives {
                    if entry.visible && entry.pane_slot == Some(pane_slot) {
                        let start = tag_scratch.raw_ys.len();
                        entry
                            .primitive
                            .collect_value_axis_tags(&ctx, &mut tag_scratch.raw_ys);
                        let end = tag_scratch.raw_ys.len();
                        tag_scratch.ranges.push((start, end));
                    }
                }
                if !tag_scratch.raw_ys.is_empty() {
                    let fixed_obstacle = if pane_slot == self.main_pane_slot
                        && self.main_series_visible
                        && self.style.show_last_price_label
                    {
                        let fixed_h = last_price_tag_height(
                            self.style.label_font_size,
                            self.style.small_font_size,
                            self.last_price_subtitle.is_some(),
                        );
                        main_pane_last_value(&self.model, self.main_series_style)
                            .and_then(|value| proj.value_to_y(value))
                            .filter(|&y| y >= rect.top && y <= rect.bottom())
                            .map(|y| ((y * sf).round() / sf, fixed_h))
                    } else {
                        None
                    };
                    tag_scratch.resolve(
                        rect.top,
                        rect.bottom(),
                        fixed_obstacle,
                        value_axis_tag_height(self.style.label_font_size),
                        VALUE_AXIS_TAG_GAP,
                    );
                }
                let mut range_idx = tag_scratch.ranges.len();
                for entry in self.primitives.iter().rev() {
                    if !entry.visible || entry.pane_slot != Some(pane_slot) {
                        continue;
                    }
                    range_idx = range_idx.saturating_sub(1);
                    if !entry.hit_testable || layer.is_some_and(|l| entry.layer != l) {
                        continue;
                    }
                    let range = tag_scratch.ranges.get(range_idx).copied().unwrap_or((0, 0));
                    let slice = tag_scratch.resolved_ys.get(range.0..range.1).unwrap_or(&[]);
                    if let Some(hit) = entry.primitive.hit_test(
                        window_pos,
                        pass,
                        &ctx.with_resolved_axis_tag_ys(slice),
                    ) {
                        return Some((entry.id, hit));
                    }
                }
                return None;
            }
            for entry in self.primitives.iter().rev() {
                if entry.visible
                    && entry.hit_testable
                    && entry.pane_slot == Some(pane_slot)
                    && layer.is_none_or(|l| entry.layer == l)
                    && let Some(hit) = entry.primitive.hit_test(window_pos, pass, &ctx)
                {
                    return Some((entry.id, hit));
                }
            }
            None
        };

        let wx = f32::from(window_pos.x) as f64;
        let wy = f32::from(window_pos.y) as f64;
        let above_crosshair_pane = pane_index_at_y(stack_top, stack_height, &self.panes, wy);

        // Stage 12 reverse: AboveCrosshair Plot hit-testing is topmost (FullStack -> pane),
        // checked before TimeAxis/ValueAxis/LeftValueAxis so controls near or straddling axis
        // borders remain clickable.
        if let Some(hit) =
            hit_fullstack(PrimitiveHitPass::Plot, Some(PrimitiveLayer::AboveCrosshair)).or_else(
                || {
                    above_crosshair_pane.and_then(|pane_slot| {
                        hit_pane(
                            pane_slot,
                            PrimitiveHitPass::Plot,
                            Some(PrimitiveLayer::AboveCrosshair),
                        )
                    })
                },
            )
        {
            return Some(hit);
        }

        // Stage 10 reverse: TimeAxis hit-testing (Pane slot N..0 → FullStack N..0).
        if time_h > 0.0 && bounds_contains(time_axis_bounds, window_pos) {
            for pane_slot in (0..rects.len()).rev() {
                if let Some(hit) = hit_pane(pane_slot, PrimitiveHitPass::TimeAxis, None) {
                    return Some(hit);
                }
            }
            return hit_fullstack(PrimitiveHitPass::TimeAxis, None);
        }

        // Stage 7 reverse: ValueAxis hit-testing using half-open [top, bottom) pane split.
        if axis_w > 0.0 && wx >= plot_right && wx <= plot_right + axis_w {
            let pane_slot = above_crosshair_pane?;
            return hit_pane(pane_slot, PrimitiveHitPass::ValueAxis, None);
        }

        // Stage 7 reverse (Left): LeftValueAxis hit-testing when pane owns a Left scale.
        if left_axis_w > 0.0 && wx >= x0 && wx < plot_x {
            let pane_slot = above_crosshair_pane?;
            if self
                .panes
                .get(pane_slot)
                .is_some_and(PaneAxis::has_left_scale)
            {
                return hit_pane(pane_slot, PrimitiveHitPass::LeftValueAxis, None);
            }
            return None;
        }

        // Stages 6 → 4 → 2 reverse: Plot hit-testing inside target pane's half-open band.
        if wx < plot_x || wx > plot_right {
            return None;
        }
        let target_pane = above_crosshair_pane?;

        hit_fullstack(PrimitiveHitPass::Plot, Some(PrimitiveLayer::AboveSeries))
            .or_else(|| {
                hit_pane(
                    target_pane,
                    PrimitiveHitPass::Plot,
                    Some(PrimitiveLayer::AboveSeries),
                )
            })
            .or_else(|| {
                hit_pane(
                    target_pane,
                    PrimitiveHitPass::Plot,
                    Some(PrimitiveLayer::BehindSeries),
                )
            })
            .or_else(|| hit_fullstack(PrimitiveHitPass::Plot, Some(PrimitiveLayer::BehindSeries)))
            .or_else(|| {
                hit_pane(
                    target_pane,
                    PrimitiveHitPass::Plot,
                    Some(PrimitiveLayer::BehindGrid),
                )
            })
            .or_else(|| hit_fullstack(PrimitiveHitPass::Plot, Some(PrimitiveLayer::BehindGrid)))
    }
}

impl<T: Primitive> Primitive for Rc<RefCell<T>> {
    fn scope(&self) -> PrimitiveScope {
        match self.try_borrow() {
            Ok(inner) => inner.scope(),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during scope()"
                );
                PrimitiveScope::Pane(PaneId::Main)
            }
        }
    }

    fn layer(&self) -> PrimitiveLayer {
        match self.try_borrow() {
            Ok(inner) => inner.layer(),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during layer()"
                );
                PrimitiveLayer::AboveSeries
            }
        }
    }

    fn is_hit_testable(&self) -> bool {
        match self.try_borrow() {
            Ok(inner) => inner.is_hit_testable(),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during is_hit_testable()"
                );
                false
            }
        }
    }

    fn autoscale_info(
        &self,
        model: &ChartModel,
        visible_range: Range<usize>,
    ) -> Option<(f64, f64)> {
        match self.try_borrow() {
            Ok(inner) => inner.autoscale_info(model, visible_range),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during autoscale_info()"
                );
                None
            }
        }
    }

    fn autoscale_margins(
        &self,
        model: &ChartModel,
        visible_range: Range<usize>,
        style: &ChartStyle,
        inverted: bool,
    ) -> (f64, f64) {
        match self.try_borrow() {
            Ok(inner) => inner.autoscale_margins(model, visible_range, style, inverted),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during autoscale_margins()"
                );
                (0.0, 0.0)
            }
        }
    }

    fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        match self.try_borrow() {
            Ok(inner) => inner.paint_plot(ctx, window, cx),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during paint_plot()"
                );
            }
        }
    }

    fn collect_value_axis_tags(&self, ctx: &PrimitivePaintContext<'_>, out: &mut Vec<f64>) {
        match self.try_borrow() {
            Ok(inner) => inner.collect_value_axis_tags(ctx, out),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during collect_value_axis_tags()"
                );
            }
        }
    }

    fn paint_value_axis(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        match self.try_borrow() {
            Ok(inner) => inner.paint_value_axis(ctx, window, cx),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during paint_value_axis()"
                );
            }
        }
    }

    fn paint_time_axis(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        match self.try_borrow() {
            Ok(inner) => inner.paint_time_axis(ctx, window, cx),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during paint_time_axis()"
                );
            }
        }
    }

    fn hit_test(
        &self,
        point: Point<Pixels>,
        pass: PrimitiveHitPass,
        ctx: &PrimitivePaintContext<'_>,
    ) -> Option<PrimitiveHit> {
        match self.try_borrow() {
            Ok(inner) => inner.hit_test(point, pass, ctx),
            Err(_) => {
                debug_assert!(
                    false,
                    "Primitive Rc<RefCell<T>> was mutably borrowed during hit_test()"
                );
                None
            }
        }
    }
}

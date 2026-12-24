//! Viewport interaction state: pan/zoom, kinetic scrolling, crosshair
//! snapshots, fitting, and pointer routing.

use std::ops::Range;

use gpui_kit::{Bounds, CursorStyle, Modifiers, MouseButton, Pixels, Point, point, px};
use gpui_klinechart_core::{TimeScale, TimeScaleError, ValueProjection};

use super::ChartRuntime;
use crate::callbacks::{ChartHitRegion, ChartPointerEvent, PointerEventKind};
use crate::error::ChartError;
use crate::interaction::ActiveDrag;
use crate::options::CrosshairMode;
use crate::pane::{PaneId, ValueScaleId};
use crate::primitive::{PrimitiveHit, PrimitiveId};

impl ChartRuntime {
    pub(crate) fn set_bounds(&mut self, bounds: Bounds<Pixels>) {
        if self.bounds == Some(bounds) {
            return;
        }
        let had_bounds = self.bounds.is_some();
        let old_plot_w = self.plot_area().map(|(_, _, plot_w, _)| plot_w);
        self.bounds = Some(bounds);
        if self.fit_content_pending {
            self.fit_content();
        } else {
            if !had_bounds {
                self.enforce_time_scale_bounds();
            } else if let Some((_, _, new_plot_w, _)) = self.plot_area() {
                let total = self.model.view_len();
                self.model.time_scale_mut().handle_resize(
                    old_plot_w.unwrap_or(0.0),
                    new_plot_w,
                    total,
                    self.options.lock_visible_time_range_on_resize,
                );
            }
            self.refit_auto_panes();
        }
    }

    pub(crate) fn set_value_axis_width(&mut self, width: f64) -> bool {
        if !width.is_finite() || width <= 0.0 || (width - self.value_axis_width).abs() <= 1e-6 {
            return false;
        }
        let old_plot_w = self.plot_area().map(|(_, _, plot_w, _)| plot_w);
        self.value_axis_width = width;
        if self.bounds.is_some()
            && !self.fit_content_pending
            && let Some((_, _, new_plot_w, _)) = self.plot_area()
        {
            let total = self.model.view_len();
            self.model.time_scale_mut().handle_resize(
                old_plot_w.unwrap_or(0.0),
                new_plot_w,
                total,
                self.options.lock_visible_time_range_on_resize,
            );
            self.refit_auto_panes();
        }
        true
    }

    pub(crate) fn set_left_value_axis_width(&mut self, width: f64) -> bool {
        if !width.is_finite() || width <= 0.0 || (width - self.left_value_axis_width).abs() <= 1e-6
        {
            return false;
        }
        let old_plot_w = self.plot_area().map(|(_, _, plot_w, _)| plot_w);
        self.left_value_axis_width = width;
        if self.bounds.is_some()
            && !self.fit_content_pending
            && let Some((_, _, new_plot_w, _)) = self.plot_area()
        {
            let total = self.model.view_len();
            self.model.time_scale_mut().handle_resize(
                old_plot_w.unwrap_or(0.0),
                new_plot_w,
                total,
                self.options.lock_visible_time_range_on_resize,
            );
            self.refit_auto_panes();
        }
        true
    }

    pub(crate) fn point_in_time_axis(&self, (x, y): (f64, f64)) -> bool {
        if !self.style.show_time_axis {
            return false;
        }
        let Some(bounds) = self.bounds else {
            return false;
        };
        let Some((_, plot_y, _, plot_h)) = self.plot_area() else {
            return false;
        };
        let width = f32::from(bounds.size.width) as f64;
        let height = f32::from(bounds.size.height) as f64;
        let plot_bottom = plot_y + plot_h;
        x >= 0.0 && x <= width && y >= plot_bottom && y <= height
    }

    pub(crate) fn set_cursor_override(&mut self, cursor: Option<CursorStyle>) -> bool {
        if self.cursor_override == cursor {
            return false;
        }
        self.cursor_override = cursor;
        true
    }

    pub(crate) fn cursor_style(&self) -> CursorStyle {
        match self.pointer.drag {
            ActiveDrag::ScaleTime { .. } => return CursorStyle::ResizeLeftRight,
            ActiveDrag::ScaleValue { .. } | ActiveDrag::ResizePane { .. } => {
                return CursorStyle::ResizeUpDown;
            }
            ActiveDrag::PanTime { engaged: true, .. } => return CursorStyle::ClosedHand,
            ActiveDrag::PanTime { engaged: false, .. } => {}
            ActiveDrag::ExternalCapture { .. } => {
                return self
                    .pointer
                    .hover_cursor
                    .or(self.cursor_override)
                    .unwrap_or(CursorStyle::Arrow);
            }
            ActiveDrag::None => {}
        }
        if let Some(cursor) = self.pointer.hover_cursor {
            return cursor;
        }
        let Some(local) = self.pointer.cursor_local else {
            return CursorStyle::Arrow;
        };
        if self.point_in_time_axis(local) {
            CursorStyle::ResizeLeftRight
        } else if self.separator_at(local).is_some()
            || self.axis_pane_at(local).is_some()
            || self.left_axis_pane_at(local).is_some()
        {
            CursorStyle::ResizeUpDown
        } else if self.point_in_left_axis_strip(local) {
            CursorStyle::Arrow
        } else if self.point_in_bounds(local) {
            self.cursor_override.unwrap_or(CursorStyle::Crosshair)
        } else {
            CursorStyle::Arrow
        }
    }

    pub(crate) fn logical_to_timestamp(&self, logical_index: f64) -> Option<i64> {
        crate::primitive::logical_to_timestamp(&self.model, logical_index)
    }

    pub(crate) fn build_pointer_event(
        &self,
        kind: PointerEventKind,
        button: Option<MouseButton>,
        modifiers: Modifiers,
        window_position: Point<Pixels>,
        hit: Option<(PrimitiveId, PrimitiveHit)>,
    ) -> ChartPointerEvent {
        let local = self.local_from_window(window_position);
        let (region, pane_index) = match local {
            Some(pt) if self.point_in_bounds(pt) => {
                if self.point_in_time_axis(pt) {
                    (ChartHitRegion::TimeAxis, None)
                } else if self.separator_at(pt).is_some() {
                    (ChartHitRegion::Separator, None)
                } else if let Some(pane) = self.left_axis_pane_at(pt) {
                    (ChartHitRegion::LeftValueAxis, Some(pane))
                } else if let Some(pane) = self.axis_pane_at(pt) {
                    (ChartHitRegion::ValueAxis, Some(pane))
                } else if let Some((plot_x, plot_y, plot_w, plot_h)) = self.plot_area()
                    && pt.0 >= plot_x
                    && pt.0 <= plot_x + plot_w
                    && pt.1 >= plot_y
                    && pt.1 <= plot_y + plot_h
                {
                    (ChartHitRegion::Plot, self.pane_at_y(pt.1))
                } else {
                    (ChartHitRegion::Outside, None)
                }
            }
            _ => (ChartHitRegion::Outside, None),
        };

        let pane = pane_index.and_then(|idx| self.panes.get(idx).map(|axis| axis.id.clone()));

        let time_projection = self.bounds.and_then(|bounds| {
            let (plot_x, _, plot_w, _) = self.plot_area()?;
            let origin_x = f32::from(bounds.origin.x) as f64;
            self.model.time_projection(origin_x + plot_x, plot_w)
        });
        let (mut logical_index, mut timestamp) = time_projection
            .as_ref()
            .and_then(|proj| {
                let logical = proj.x_to_logical(f32::from(window_position.x) as f64)?;
                let ts = self.logical_to_timestamp(logical);
                Some((Some(logical), ts))
            })
            .unwrap_or((None, None));

        let (value_projection, mut value) = pane_index
            .and_then(|idx| {
                let bounds = self.bounds?;
                let rect = self.pane_rect(idx)?;
                let axis = self.panes.get(idx)?;
                let origin_y = f32::from(bounds.origin.y) as f64;
                let wy = f32::from(window_position.y) as f64;
                let (scale, scale_id, non_negative) = if region == ChartHitRegion::LeftValueAxis {
                    let sec = axis.secondary_scale(&ValueScaleId::Left)?;
                    let non_neg = if sec.mirrored_to_right {
                        axis.is_non_negative(
                            &self.model,
                            self.main_series_style,
                            self.main_series_visible,
                        )
                    } else {
                        sec.all_non_negative
                    };
                    (&sec.scale, &ValueScaleId::Left, non_neg)
                } else {
                    let non_neg = axis.is_non_negative(
                        &self.model,
                        self.main_series_style,
                        self.main_series_visible,
                    );
                    (&axis.scale, &ValueScaleId::Right, non_neg)
                };
                let (proj_h, _) = axis.scale_effective_height_and_inset(
                    scale_id,
                    &self.model,
                    self.main_series_style,
                    self.main_series_visible,
                    rect.height,
                    self.style.label_font_size,
                );
                let proj = scale.projection(origin_y + rect.top, proj_h)?;
                let v = proj
                    .y_to_value(wy)
                    .map(|raw| if non_negative { raw.max(0.0) } else { raw });
                Some((Some(proj), v))
            })
            .unwrap_or((None, None));

        let effective_mode = self.effective_crosshair_mode();
        if region == ChartHitRegion::Plot
            && effective_mode.is_magnet()
            && let Some(local) = local
            && let Some(resolved) = self.resolve_crosshair_at(local, effective_mode)
            && resolved.snapped
        {
            logical_index = resolved.nearest_index.map(|i| i as f64);
            timestamp = resolved.timestamp;
            value = resolved.value;
        }

        let local_position = local.map(|(lx, ly)| point(px(lx as f32), px(ly as f32)));
        let container_origin_x = self.bounds.map(|b| f32::from(b.origin.x) as f64);
        let container_origin_y = self.bounds.map(|b| f32::from(b.origin.y) as f64);
        let view_timestamps = time_projection
            .as_ref()
            .map(|_| self.cached_view_timestamps());
        let inferred_bar_step_ms = view_timestamps
            .as_deref()
            .and_then(|(_, (first_step, last_step))| last_step.or(*first_step));
        let nearest_bar = if self.model.is_scalar_main() {
            None
        } else {
            let view_len = self.model.view_len();
            logical_index
                .filter(|v| v.is_finite() && view_len > 0)
                .and_then(|logical| {
                    let clamped = logical.round().clamp(0.0, (view_len - 1) as f64) as usize;
                    self.model.view_bar(clamped)
                })
        };

        ChartPointerEvent {
            kind,
            button,
            modifiers,
            region,
            pane,
            window_position,
            local_position,
            logical_index,
            timestamp,
            value,
            hit,
            value_projection,
            container_origin_y,
            time_projection,
            container_origin_x,
            view_timestamps,
            nearest_bar,
            inferred_bar_step_ms,
            effective_crosshair_mode: effective_mode,
        }
    }

    pub(crate) fn clamp_bar_spacing(&self, spacing: f64) -> f64 {
        let width = self.plot_area().map_or(0.0, |(_, _, plot_w, _)| plot_w);
        let total = self.model.view_len();
        let ts = self.model.time_scale();
        let min_s = ts.effective_min_bar_spacing(width, total);
        let max_s = ts.effective_max_bar_spacing(width, total).max(min_s);
        spacing.clamp(min_s, max_s)
    }

    pub(crate) fn correct_time_offset(&mut self) {
        let width = self.plot_area().map_or(0.0, |(_, _, plot_w, _)| plot_w);
        let total = self.model.view_len();
        self.model.time_scale_mut().correct_offset(width, total);
    }

    pub(crate) fn enforce_time_scale_bounds(&mut self) {
        let width = self.plot_area().map_or(0.0, |(_, _, plot_w, _)| plot_w);
        let total = self.model.view_len();
        let ts = self.model.time_scale_mut();
        ts.correct_bar_spacing(width, total);
        ts.correct_offset(width, total);
        ts.do_fix_left_edge(width, total);
    }

    pub(crate) fn reconcile_time_scale_after_append(
        &mut self,
        old_view_len: usize,
        added_right: usize,
        old_strict: Option<(i64, i64)>,
    ) {
        if added_right > 0 && old_view_len > 0 {
            let prev_bi = (old_view_len - 1) as i64;
            let is_last_bar_visible =
                old_strict.is_some_and(|(left, right)| left <= prev_bi && prev_bi <= right);
            let need_shift = is_last_bar_visible && self.options.shift_visible_range_on_new_bar;
            if !need_shift {
                let delta = added_right as f64;
                let next = self.model.time_scale().right_offset() - delta;
                let _ = self.model.time_scale_mut().try_set_right_offset(next);
                if let ActiveDrag::ScaleTime {
                    snapshot_offset, ..
                } = &mut self.pointer.drag
                {
                    *snapshot_offset -= delta;
                }
            }
        }
        let width = self.plot_area().map_or(0.0, |(_, _, plot_w, _)| plot_w);
        let total = self.model.view_len();
        if self.options.fix_left_edge && self.options.fix_right_edge {
            self.model
                .time_scale_mut()
                .correct_bar_spacing(width, total);
        }
        self.model.time_scale_mut().do_fix_left_edge(width, total);
        self.model.time_scale_mut().correct_offset(width, total);
    }

    pub(crate) fn visible_logical_range(&self) -> Option<(f64, f64)> {
        let (_, _, plot_w, _) = self.plot_area()?;
        self.model
            .time_scale()
            .visible_logical_range(plot_w, self.model.view_len())
    }

    pub(crate) fn visible_strict_range(&self) -> Option<(i64, i64)> {
        let (_, _, plot_w, _) = self.plot_area()?;
        self.model
            .time_scale()
            .visible_strict_range(plot_w, self.model.view_len())
    }

    pub(crate) fn visible_time_range(&self) -> Option<(i64, i64)> {
        let (left, right) = self.visible_strict_range()?;
        let total = self.model.view_len();
        let max_i = (total.checked_sub(1)?) as i64;
        if right < 0 || left > max_i {
            return None;
        }
        let lo = left.clamp(0, max_i) as usize;
        let hi = right.clamp(0, max_i) as usize;
        if lo > hi {
            return None;
        }
        Some((
            self.model.view_timestamp(lo)?,
            self.model.view_timestamp(hi)?,
        ))
    }

    pub(crate) fn try_set_logical_range(&mut self, from: f64, to: f64) -> Result<(), ChartError> {
        self.pointer.kinetic.reset();
        let Some((_, _, plot_w, _)) = self.plot_area() else {
            if !from.is_finite() || !to.is_finite() || to < from {
                return Err(TimeScaleError::InvalidBarSpacing { value: to - from }.into());
            }
            return Ok(());
        };
        let total = self.model.view_len();
        self.model
            .time_scale_mut()
            .try_set_logical_range(from, to, plot_w, total)?;
        self.refit_auto_panes();
        Ok(())
    }

    fn view_containing_index(&self, timestamp: i64, total: usize) -> usize {
        let last = total - 1;
        let lb = self.model.view_lower_bound_timestamp(timestamp);
        if lb < total && self.model.view_timestamp(lb) == Some(timestamp) {
            lb
        } else if lb > 0 {
            lb - 1
        } else {
            0
        }
        .min(last)
    }

    pub(crate) fn try_set_visible_time_range(
        &mut self,
        from: i64,
        to: i64,
    ) -> Result<(), ChartError> {
        if from > to {
            return Err(ChartError::InvalidTimeRange { from, to });
        }
        self.pointer.kinetic.reset();
        let total = self.model.view_len();
        if total == 0 {
            return Ok(());
        }
        let from_idx = self.view_containing_index(from, total);
        let to_idx = self.view_containing_index(to, total);
        let lo = from_idx.min(to_idx) as f64;
        let hi = from_idx.max(to_idx) as f64;
        self.try_set_logical_range(lo - 0.5, hi + 0.5)
    }

    pub(crate) fn scroll_to_realtime(&mut self) {
        self.pointer.kinetic.reset();
        let default_offset = self.options.default_right_offset;
        let _ = self
            .model
            .time_scale_mut()
            .try_set_right_offset(default_offset);
        self.correct_time_offset();
        self.refit_auto_panes();
    }

    pub(crate) fn scroll_to_time_preserving_zoom(&mut self, timestamp: i64) -> bool {
        self.pointer.kinetic.reset();
        let Some((_, _, plot_w, _)) = self.plot_area() else {
            return false;
        };
        let total = self.model.view_len();
        if total == 0 {
            return false;
        }
        let spacing = self.model.time_scale().bar_spacing();
        if !spacing.is_finite() || spacing <= 0.0 {
            return false;
        }
        let last = total - 1;
        let idx = self.view_containing_index(timestamp, total);
        let visible_bars = (plot_w / spacing).max(2.0);
        let right_offset = (idx as f64 + visible_bars * 0.5) - (last as f64);
        let _ = self
            .model
            .time_scale_mut()
            .try_set_right_offset(right_offset);
        self.correct_time_offset();
        self.refit_auto_panes();
        true
    }

    pub(crate) fn set_time_spacing_around(&mut self, anchor_x: f64, spacing: f64) -> bool {
        let Some((plot_x, _, plot_w, _)) = self.plot_area() else {
            return false;
        };
        let total = self.model.view_len();
        if total == 0 {
            return false;
        }
        let clamped_x = anchor_x.clamp(plot_x + 1.0, (plot_x + plot_w).max(plot_x + 1.0));
        let logical_before = self
            .model
            .time_scale()
            .projection(plot_x, plot_w, total)
            .and_then(|proj| proj.x_to_logical(clamped_x));
        let next = self.clamp_bar_spacing(spacing);
        if self
            .model
            .time_scale_mut()
            .try_set_bar_spacing(next)
            .is_err()
        {
            return false;
        }
        self.correct_time_offset();
        if !self.options.right_bar_stays_on_scroll
            && let Some(before) = logical_before
            && let Some(after) = self
                .model
                .time_scale()
                .projection(plot_x, plot_w, total)
                .and_then(|proj| proj.x_to_logical(clamped_x))
        {
            let shifted = self.model.time_scale().right_offset() + (before - after);
            if shifted.is_finite() {
                let _ = self.model.time_scale_mut().try_set_right_offset(shifted);
                self.correct_time_offset();
            }
        }
        true
    }

    pub(crate) fn scale_time_to(
        &mut self,
        start_x: f64,
        snapshot_spacing: f64,
        snapshot_offset: f64,
        current_x: f64,
    ) -> bool {
        let Some((plot_x, _, plot_w, _)) = self.plot_area() else {
            return false;
        };
        let total = self.model.view_len();
        if total == 0 || !current_x.is_finite() {
            return false;
        }
        let anchor_x = start_x.clamp(plot_x + 1.0, (plot_x + plot_w).max(plot_x + 1.0));
        let anchor_logical = TimeScale::new(snapshot_spacing).ok().and_then(|mut snap| {
            snap.try_set_right_offset(snapshot_offset).ok()?;
            snap.projection(plot_x, plot_w, total)?
                .x_to_logical(anchor_x)
        });
        let factor = ((start_x - current_x) / self.options.time_drag_scale_px).exp();
        if !factor.is_finite() || factor <= 0.0 {
            return false;
        }
        let next = self.clamp_bar_spacing(snapshot_spacing * factor);
        if self
            .model
            .time_scale_mut()
            .try_set_bar_spacing(next)
            .is_err()
        {
            return false;
        }
        self.correct_time_offset();
        if !self.options.right_bar_stays_on_scroll
            && let Some(anchor) = anchor_logical
            && let Some(cur) = self
                .model
                .time_scale()
                .projection(plot_x, plot_w, total)
                .and_then(|proj| proj.x_to_logical(anchor_x))
        {
            let shifted = self.model.time_scale().right_offset() + (anchor - cur);
            if shifted.is_finite() {
                let _ = self.model.time_scale_mut().try_set_right_offset(shifted);
                self.correct_time_offset();
            }
        }
        self.refit_auto_panes();
        true
    }

    pub(crate) fn refit_auto_panes(&mut self) -> bool {
        let base_changed = self.sync_auto_scale_bases();
        let range = self.autoscale_bar_range();
        if range.is_empty() && !self.panes[self.main_pane_slot].auto_scale {
            return base_changed;
        }
        base_changed | self.fit_auto_panes(&range, None)
    }

    pub(crate) fn refit_after_tail_mutation(
        &mut self,
        old_range: Option<Range<usize>>,
        appended_in_view: bool,
        updated_ts: Option<i64>,
    ) {
        let new_range = self.visible_bar_range();
        let view_len = self.model.view_len();
        let tail_visible = view_len > 0
            && match &new_range {
                Some(r) => r.contains(&(view_len - 1)),
                None => self.bounds.is_none(),
            };
        if appended_in_view {
            if new_range != old_range || tail_visible {
                let _ = self.refit_auto_panes();
            }
        } else if let Some(ts) = updated_ts {
            let tail_matches = view_len > 0 && self.model.view_timestamp(view_len - 1) == Some(ts);
            if tail_visible && tail_matches {
                let _ = self.sync_auto_scale_bases();
                if self.panes[self.main_pane_slot].auto_scale {
                    let padding = self.pane_padding(self.main_pane_slot);
                    let _ = self.fit_primary_pane(padding);
                }
            }
        }
    }

    pub(crate) fn window_to_local(&self, position: Point<Pixels>) -> Option<Point<Pixels>> {
        let (x, y) = self.local_from_window(position)?;
        Some(point(px(x as f32), px(y as f32)))
    }

    pub(crate) fn local_to_window(&self, position: Point<Pixels>) -> Option<Point<Pixels>> {
        let bounds = self.bounds?;
        Some(point(
            bounds.origin.x + position.x,
            bounds.origin.y + position.y,
        ))
    }

    pub(crate) fn time_to_local_x(&self, timestamp: i64) -> Option<f64> {
        let (local_plot_x, _, plot_w, _) = self.plot_area()?;
        let proj = self.model.time_projection(local_plot_x, plot_w)?;
        crate::primitive::timestamp_to_screen_x(&self.model, &proj, timestamp)
    }

    pub(crate) fn logical_to_local_x(&self, logical_index: f64) -> Option<f64> {
        let (local_plot_x, _, plot_w, _) = self.plot_area()?;
        self.model
            .time_projection(local_plot_x, plot_w)?
            .logical_to_x(logical_index)
    }

    pub(crate) fn local_x_to_logical(&self, local_x: f64) -> Option<f64> {
        let (local_plot_x, _, plot_w, _) = self.plot_area()?;
        self.model
            .time_projection(local_plot_x, plot_w)?
            .x_to_logical(local_x)
    }

    pub(crate) fn local_x_to_time(&self, local_x: f64) -> Option<i64> {
        self.logical_to_timestamp(self.local_x_to_logical(local_x)?)
    }

    fn pane_value_projection(
        &self,
        pane: &PaneId,
        scale_id: &ValueScaleId,
        origin_y: f64,
    ) -> Option<ValueProjection> {
        let slot = self.pane_slot(pane)?;
        let rect = self.pane_rect(slot)?;
        let axis = self.panes.get(slot)?;
        let scale = axis.scale_for(scale_id)?;
        let (proj_h, _) = axis.scale_effective_height_and_inset(
            scale_id,
            &self.model,
            self.main_series_style,
            self.main_series_visible,
            rect.height,
            self.style.label_font_size,
        );
        scale.projection(origin_y + rect.top, proj_h)
    }

    pub(crate) fn value_to_local_y(&self, pane: &PaneId, value: f64) -> Option<f64> {
        self.value_to_local_y_for(pane, &ValueScaleId::Right, value)
    }

    pub(crate) fn value_to_local_y_for(
        &self,
        pane: &PaneId,
        scale_id: &ValueScaleId,
        value: f64,
    ) -> Option<f64> {
        self.pane_value_projection(pane, scale_id, 0.0)?
            .value_to_y(value)
    }

    pub(crate) fn local_y_to_value(&self, pane: &PaneId, local_y: f64) -> Option<f64> {
        self.local_y_to_value_for(pane, &ValueScaleId::Right, local_y)
    }

    pub(crate) fn local_y_to_value_for(
        &self,
        pane: &PaneId,
        scale_id: &ValueScaleId,
        local_y: f64,
    ) -> Option<f64> {
        self.pane_value_projection(pane, scale_id, 0.0)?
            .y_to_value(local_y)
    }

    pub(crate) fn pane_at_local_y(&self, local_y: f64) -> Option<PaneId> {
        let slot = self.pane_at_y(local_y)?;
        self.panes.get(slot).map(|axis| axis.id.clone())
    }

    pub(crate) fn time_to_x(&self, timestamp: i64) -> Option<f64> {
        let bounds = self.bounds?;
        Some(f32::from(bounds.origin.x) as f64 + self.time_to_local_x(timestamp)?)
    }

    pub(crate) fn logical_to_x(&self, logical_index: f64) -> Option<f64> {
        let bounds = self.bounds?;
        Some(f32::from(bounds.origin.x) as f64 + self.logical_to_local_x(logical_index)?)
    }

    pub(crate) fn x_to_logical(&self, window_x: f64) -> Option<f64> {
        let bounds = self.bounds?;
        self.local_x_to_logical(window_x - f32::from(bounds.origin.x) as f64)
    }

    pub(crate) fn x_to_time(&self, window_x: f64) -> Option<i64> {
        self.logical_to_timestamp(self.x_to_logical(window_x)?)
    }

    pub(crate) fn value_to_y(&self, pane: &PaneId, value: f64) -> Option<f64> {
        self.value_to_y_for(pane, &ValueScaleId::Right, value)
    }

    pub(crate) fn value_to_y_for(
        &self,
        pane: &PaneId,
        scale_id: &ValueScaleId,
        value: f64,
    ) -> Option<f64> {
        let bounds = self.bounds?;
        let origin_y = f32::from(bounds.origin.y) as f64;
        self.pane_value_projection(pane, scale_id, origin_y)?
            .value_to_y(value)
    }

    pub(crate) fn y_to_value(&self, pane: &PaneId, window_y: f64) -> Option<f64> {
        self.y_to_value_for(pane, &ValueScaleId::Right, window_y)
    }

    pub(crate) fn y_to_value_for(
        &self,
        pane: &PaneId,
        scale_id: &ValueScaleId,
        window_y: f64,
    ) -> Option<f64> {
        let bounds = self.bounds?;
        let origin_y = f32::from(bounds.origin.y) as f64;
        self.pane_value_projection(pane, scale_id, origin_y)?
            .y_to_value(window_y)
    }

    pub(crate) fn pane_at_window_y(&self, window_y: f64) -> Option<crate::pane::PaneId> {
        let bounds = self.bounds?;
        let local_y = window_y - f32::from(bounds.origin.y) as f64;
        self.pane_at_local_y(local_y)
    }

    pub(crate) fn try_zoom_by(
        &mut self,
        factor: f64,
        anchor_window_x: Option<f64>,
    ) -> Result<bool, ChartError> {
        if !factor.is_finite() || factor <= 0.0 {
            return Err(ChartError::InvalidOption {
                field: "zoom_factor",
                value: factor,
            });
        }
        self.pointer.kinetic.reset();
        let current = self.model.time_scale().bar_spacing();
        let next = self.clamp_bar_spacing(current * factor);
        let changed = if let Some(bounds) = self.bounds
            && let Some((local_plot_x, _, plot_w, _)) = self.plot_area()
            && self.model.view_len() > 0
        {
            let plot_x = f32::from(bounds.origin.x) as f64 + local_plot_x;
            let anchor_x = anchor_window_x
                .filter(|x| x.is_finite())
                .unwrap_or(plot_x + plot_w * 0.5)
                .clamp(plot_x + 1.0, (plot_x + plot_w).max(plot_x + 1.0));
            // `set_time_spacing_around` expects plot-relative/local coords matching `plot_area()`.
            let local_anchor = anchor_x - f32::from(bounds.origin.x) as f64;
            self.set_time_spacing_around(local_anchor, next)
        } else if (next - current).abs() > 1e-12 {
            let _ = self.model.time_scale_mut().try_set_bar_spacing(next);
            self.enforce_time_scale_bounds();
            true
        } else {
            false
        };
        if changed {
            self.refit_auto_panes();
        }
        Ok(changed)
    }

    pub(crate) fn current_view_range(&self) -> Range<usize> {
        self.visible_bar_range().unwrap_or(0..self.model.view_len())
    }

    pub(crate) fn autoscale_bar_range(&self) -> Range<usize> {
        let range = self.current_view_range();
        if !range.is_empty() && self.options.enable_conflation {
            let step = crate::layout::conflation_step(
                self.model.time_scale().bar_spacing(),
                self.scale_factor,
            );
            if step > 1 {
                return crate::layout::conflation_iteration_range(
                    range,
                    self.model.view_len(),
                    step,
                );
            }
        }
        range
    }

    pub(crate) fn pan_by_bars(&mut self, delta_bars: f64) -> bool {
        if !delta_bars.is_finite() || delta_bars == 0.0 {
            return false;
        }
        self.pointer.kinetic.reset();
        let current_offset = self.model.time_scale().right_offset();
        let candidate = current_offset + delta_bars;
        if !candidate.is_finite() {
            return false;
        }
        let _ = self.model.time_scale_mut().try_set_right_offset(candidate);
        self.correct_time_offset();
        let actual = self.model.time_scale().right_offset();
        if (actual - current_offset).abs() <= 1e-12 {
            return false;
        }
        self.refit_auto_panes();
        true
    }

    pub(crate) fn scroll_to_oldest(&mut self) -> bool {
        self.pointer.kinetic.reset();
        let total = self.model.view_len();
        if total == 0 {
            return false;
        }
        let Some((_, _, plot_w, _)) = self.plot_area() else {
            return false;
        };
        let spacing = self.model.time_scale().bar_spacing();
        if !spacing.is_finite() || spacing <= 0.0 {
            return false;
        }
        let current_offset = self.model.time_scale().right_offset();
        let target = (plot_w / spacing) - total as f64;
        if !target.is_finite() {
            return false;
        }
        let _ = self.model.time_scale_mut().try_set_right_offset(target);
        self.correct_time_offset();
        let changed = (self.model.time_scale().right_offset() - current_offset).abs() > 1e-12;
        if changed {
            self.refit_auto_panes();
        }
        changed
    }

    /// Dispatches built-in keyboard navigation when enabled. Returns `true`
    /// when `key` matched a navigation shortcut (so callers stop propagation),
    /// regardless of whether the viewport hit an edge clamp.
    pub(crate) fn handle_key_navigation(&mut self, key: &str, shift: bool, alt: bool) -> bool {
        if !self.options.enable_keyboard_navigation {
            return false;
        }
        if alt {
            if key.eq_ignore_ascii_case("r") {
                self.fit_content();
                return true;
            }
            return false;
        }
        let pan_bars = if shift {
            1.0
        } else {
            self.options.keyboard_pan_bars
        };
        let page_bars = self
            .visible_logical_range()
            .map(|(from, to)| ((to - from).abs() * 0.8).max(1.0))
            .unwrap_or(self.options.keyboard_pan_bars);
        if key.eq_ignore_ascii_case("left") || key.eq_ignore_ascii_case("arrowleft") {
            let _ = self.pan_by_bars(-pan_bars);
            true
        } else if key.eq_ignore_ascii_case("right") || key.eq_ignore_ascii_case("arrowright") {
            let _ = self.pan_by_bars(pan_bars);
            true
        } else if key.eq_ignore_ascii_case("pageup") {
            let _ = self.pan_by_bars(-page_bars);
            true
        } else if key.eq_ignore_ascii_case("pagedown") {
            let _ = self.pan_by_bars(page_bars);
            true
        } else if key == "0" {
            self.fit_content();
            true
        } else if key == "+" || key == "=" {
            let factor = self.options.keyboard_zoom_factor;
            let _ = self.try_zoom_by(factor, None);
            true
        } else if key == "-" {
            let factor = 1.0 / self.options.keyboard_zoom_factor;
            let _ = self.try_zoom_by(factor, None);
            true
        } else if key.eq_ignore_ascii_case("home") {
            let _ = self.scroll_to_oldest();
            true
        } else if key.eq_ignore_ascii_case("end") {
            self.scroll_to_realtime();
            true
        } else {
            false
        }
    }

    pub(crate) fn pan_by_pixels(&mut self, dx: f64) -> bool {
        if !dx.is_finite() || dx == 0.0 {
            return false;
        }
        let (spacing, current_offset) = {
            let scale = self.model.time_scale();
            (scale.bar_spacing(), scale.right_offset())
        };
        if !spacing.is_finite() || spacing <= 0.0 {
            return false;
        }
        let candidate = current_offset - dx / spacing;
        if !candidate.is_finite() {
            return false;
        }
        let _ = self.model.time_scale_mut().try_set_right_offset(candidate);
        self.correct_time_offset();
        let actual = self.model.time_scale().right_offset();
        if (actual - current_offset).abs() <= 1e-12 {
            return false;
        }
        self.refit_auto_panes();
        true
    }

    pub(crate) fn zoom_time_around(&mut self, anchor_x: f64, steps: f64) -> bool {
        if !steps.is_finite() || steps == 0.0 {
            return false;
        }
        let Some((plot_x, _, plot_w, _)) = self.plot_area() else {
            return false;
        };
        if self.model.view_len() == 0 {
            return false;
        }
        let current = self.model.time_scale().bar_spacing();
        let next =
            current + steps.clamp(-3.0, 3.0) * (current * self.options.time_zoom_step_fraction);
        let anchor = anchor_x.clamp(plot_x + 1.0, (plot_x + plot_w).max(plot_x + 1.0));
        if self.set_time_spacing_around(anchor, next) {
            self.refit_auto_panes();
            true
        } else {
            false
        }
    }

    pub(crate) fn restore_default_time_scale(&mut self) {
        self.pointer.kinetic.reset();
        let _ = self
            .model
            .time_scale_mut()
            .try_set_bar_spacing(self.options.default_bar_spacing);
        let _ = self
            .model
            .time_scale_mut()
            .try_set_right_offset(self.options.default_right_offset);
        self.enforce_time_scale_bounds();
        self.refit_auto_panes();
    }

    pub(crate) fn fit_content(&mut self) {
        self.pointer.kinetic.reset();
        for axis in &mut self.panes {
            axis.auto_scale = true;
            for sec in &mut axis.extra_scales {
                sec.auto_scale = true;
            }
        }
        let total = self.model.view_len();
        if total == 0 {
            self.fit_content_pending = false;
            return;
        }
        if let Some((_, _, plot_w, _)) = self.plot_area() {
            let count = (total as f64) + self.options.default_right_offset.max(0.0);
            if count.is_finite() && count > 0.0 {
                let spacing = self.clamp_bar_spacing(plot_w / count);
                let _ = self.model.time_scale_mut().try_set_bar_spacing(spacing);
                let _ = self
                    .model
                    .time_scale_mut()
                    .try_set_right_offset(self.options.default_right_offset);
                self.enforce_time_scale_bounds();
            }
            self.fit_content_pending = false;
        } else {
            self.fit_content_pending = true;
        }
        let range = self.autoscale_bar_range();
        let _ = self.fit_auto_panes(&range, None);
    }

    pub(crate) fn viewport_snapshot(&self) -> (f64, f64) {
        let scale = self.model.time_scale();
        (scale.bar_spacing(), scale.right_offset())
    }

    pub(crate) fn visible_bar_range(&self) -> Option<Range<usize>> {
        let (_, _, plot_w, _) = self.plot_area()?;
        let total = self.model.view_len();
        if total == 0 {
            return None;
        }
        let (left, right) = self
            .model
            .time_scale()
            .visible_strict_range(plot_w, total)?;
        let max_i = (total - 1) as i64;
        if right < 0 || left > max_i {
            return None;
        }
        let start = left.clamp(0, max_i) as usize;
        let end = right.clamp(0, max_i) as usize + 1;
        (start < end).then_some(start..end)
    }

    pub(crate) fn try_autoscale_panes(
        &mut self,
        padding_fraction: f64,
    ) -> Result<bool, ChartError> {
        crate::options::validate_padding(padding_fraction)?;
        let main_slot = self.main_pane_slot;
        let mut changed = false;
        if self.panes[main_slot].auto_scale {
            changed |= self.fit_pane_slot(main_slot, padding_fraction)?;
            self.value_padding = padding_fraction;
        }
        let range = self.autoscale_bar_range();
        if !range.is_empty() {
            for slot in 0..self.panes.len() {
                if slot != main_slot
                    && self.panes[slot].auto_scale
                    && let Ok(c) = self.fit_pane_slot(slot, padding_fraction)
                {
                    changed |= c;
                }
                let sec_count = self.panes[slot].extra_scales.len();
                for sec_idx in 0..sec_count {
                    let (scale_id, auto_scale, mirrored) = {
                        let sec = &self.panes[slot].extra_scales[sec_idx];
                        (sec.id.clone(), sec.auto_scale, sec.mirrored_to_right)
                    };
                    if !mirrored
                        && auto_scale
                        && let Ok(c) = self.fit_pane_scale(slot, &scale_id, padding_fraction)
                    {
                        changed |= c;
                    }
                }
                changed |= self.sync_mirrored_left_from_right(slot);
            }
        }
        Ok(changed)
    }

    pub(crate) fn try_set_bar_spacing(&mut self, spacing: f64) -> Result<(), ChartError> {
        if !spacing.is_finite() || spacing <= 0.0 {
            return Err(TimeScaleError::InvalidBarSpacing { value: spacing }.into());
        }
        let next = self.clamp_bar_spacing(spacing);
        self.model.time_scale_mut().try_set_bar_spacing(next)?;
        self.correct_time_offset();
        self.refit_auto_panes();
        Ok(())
    }

    pub(crate) fn try_set_right_offset(&mut self, offset: f64) -> Result<(), ChartError> {
        if !offset.is_finite() {
            return Err(TimeScaleError::InvalidRightOffset { value: offset }.into());
        }
        self.model.time_scale_mut().try_set_right_offset(offset)?;
        self.correct_time_offset();
        self.refit_auto_panes();
        Ok(())
    }

    pub(crate) fn reset_view_after_filter_change(&mut self) {
        self.pointer.reset_for_view_change();
        self.fit_content();
    }

    pub(crate) fn try_set_view_time_ranges(
        &mut self,
        ranges: &[(i64, i64)],
    ) -> Result<(), ChartError> {
        self.model.try_set_view_time_ranges(ranges)?;
        self.reset_view_after_filter_change();
        Ok(())
    }

    pub(crate) fn clear_view_time_ranges(&mut self) {
        self.model.clear_view_time_ranges();
        self.reset_view_after_filter_change();
    }

    pub(crate) fn handle_double_click(&mut self, local: (f64, f64)) -> bool {
        self.pointer.kinetic.reset();
        if !self.point_in_bounds(local) {
            return false;
        }
        self.pointer.cursor_local = Some(local);
        if self.point_in_time_axis(local) {
            if self.options.handle_scale.axis_double_click_reset_time {
                self.restore_default_time_scale();
                true
            } else {
                false
            }
        } else if self.separator_at(local).is_some() {
            false
        } else if let Some(pane) = self.left_axis_pane_at(local) {
            if self.options.handle_scale.axis_double_click_reset_price {
                self.reset_pane_scale_for(pane, &ValueScaleId::Left);
                true
            } else {
                false
            }
        } else if self.point_in_left_axis_strip(local) {
            false
        } else if let Some(pane) = self.axis_pane_at(local) {
            if self.options.handle_scale.axis_double_click_reset_price {
                self.reset_pane_scale(pane);
                true
            } else {
                false
            }
        } else if self.options.handle_scale.plot_double_click_fit {
            self.fit_content();
            true
        } else {
            false
        }
    }

    pub(crate) fn begin_pointer_press(
        &mut self,
        local: (f64, f64),
        _click_count: usize,
        now_ms: f64,
    ) -> bool {
        self.pointer.kinetic.reset();
        if !self.point_in_bounds(local) {
            return false;
        }
        self.pointer.cursor_local = Some(local);
        if self.point_in_time_axis(local) {
            if !self.options.handle_scale.axis_pressed_mouse_move_time {
                return false;
            }
            self.pointer.drag = ActiveDrag::ScaleTime {
                start_x: local.0,
                snapshot_spacing: self.model.time_scale().bar_spacing(),
                snapshot_offset: self.model.time_scale().right_offset(),
            };
        } else if let Some(boundary) = self.separator_at(local) {
            if !self.options.handle_scale.pane_separator_drag {
                return false;
            }
            if let Some((upper_slot, lower_slot)) = self.resize_pair_for_boundary(boundary) {
                let upper_weight =
                    crate::layout::sanitize_weight(self.pane_weight(upper_slot).unwrap_or(1.0));
                let lower_weight =
                    crate::layout::sanitize_weight(self.pane_weight(lower_slot).unwrap_or(1.0));
                self.pointer.drag = ActiveDrag::ResizePane {
                    boundary,
                    start_y: local.1,
                    upper_weight,
                    lower_weight,
                };
            }
        } else if let Some(pane) = self.left_axis_pane_at(local) {
            if !self.options.handle_scale.axis_pressed_mouse_move_price {
                return false;
            }
            if let Some(snapshot) = self.pane_drag_snapshot_for(pane, &ValueScaleId::Left, local.1)
            {
                self.pointer.drag = ActiveDrag::ScaleValue {
                    pane,
                    is_left: true,
                    snapshot,
                };
            }
        } else if let Some(pane) = self.axis_pane_at(local) {
            if !self.options.handle_scale.axis_pressed_mouse_move_price {
                return false;
            }
            if let Some(snapshot) = self.pane_drag_snapshot(pane, local.1) {
                self.pointer.drag = ActiveDrag::ScaleValue {
                    pane,
                    is_left: false,
                    snapshot,
                };
            }
        } else if self.point_in_left_axis_strip(local) {
            // Blank gutter beside panes without a Left scale must not start a plot pan.
            return false;
        } else {
            if !self.options.handle_scroll.pressed_mouse_move {
                return false;
            }
            let pane = self.pane_at_y(local.1).unwrap_or(self.main_pane_slot);
            let value_scroll = if self.pane_auto_scale(pane) || self.pane_is_zero_locked(pane) {
                None
            } else {
                self.pane_drag_snapshot(pane, local.1)
            };
            let left_value_scroll = self
                .panes
                .get(pane)
                .filter(|axis| axis.has_left_scale() && !axis.is_left_scale_mirrored())
                .and_then(|_| {
                    let auto = self.is_pane_scale_auto_enabled(pane, &ValueScaleId::Left);
                    let zero_locked = matches!(
                        self.pane_scale_policy_for(pane, &ValueScaleId::Left),
                        Some((_, Some(_)))
                    );
                    (!auto && !zero_locked)
                        .then(|| self.pane_drag_snapshot_for(pane, &ValueScaleId::Left, local.1))
                        .flatten()
                });
            let engaged = self.options.handle_scroll.drag_deadzone_px <= 0.0;
            self.pointer.drag = ActiveDrag::PanTime {
                origin_x: local.0,
                origin_y: local.1,
                press_time_ms: now_ms,
                last_x: local.0,
                pane,
                engaged,
                value_scroll,
                left_value_scroll,
            };
            if engaged && self.options.handle_scroll.kinetic {
                self.pointer.kinetic.add_position(local.0, now_ms);
            }
        }
        true
    }

    pub(crate) fn pointer_move(&mut self, local: (f64, f64), now_ms: f64) -> bool {
        let new_cursor = self.point_in_bounds(local).then_some(local);
        let cursor_changed = self.pointer.cursor_local != new_cursor;
        let prev_cursor_style = (self.effective_crosshair_mode() == CrosshairMode::Hidden
            && self.pointer.drag.is_none())
        .then(|| self.cursor_style());
        self.pointer.cursor_local = new_cursor;
        let mut changed = if let Some(prev_style) = prev_cursor_style {
            self.cursor_style() != prev_style
        } else {
            cursor_changed
        };
        match self.pointer.drag {
            ActiveDrag::None | ActiveDrag::ExternalCapture { .. } => {}
            ActiveDrag::PanTime {
                origin_x,
                origin_y,
                press_time_ms,
                last_x,
                pane,
                mut engaged,
                value_scroll,
                left_value_scroll,
            } => {
                if !engaged {
                    let dist = (local.0 - origin_x).hypot(local.1 - origin_y);
                    if !dist.is_finite() || dist <= self.options.handle_scroll.drag_deadzone_px {
                        return changed;
                    }
                    engaged = true;
                    if self.options.handle_scroll.kinetic {
                        self.pointer.kinetic.add_position(origin_x, press_time_ms);
                    }
                }
                let dx = local.0 - last_x;
                if dx != 0.0 && dx.is_finite() && self.pan_by_pixels(dx) {
                    changed = true;
                }
                if self.options.handle_scroll.kinetic {
                    self.pointer.kinetic.add_position(local.0, now_ms);
                }
                if let Some(snapshot) = value_scroll
                    && self.pan_pane_value_from_snapshot(pane, snapshot, local.1)
                {
                    changed = true;
                }
                if let Some(left_snapshot) = left_value_scroll
                    && self.pan_pane_scale_from_snapshot(
                        pane,
                        &ValueScaleId::Left,
                        left_snapshot,
                        local.1,
                    )
                {
                    changed = true;
                }
                self.pointer.drag = ActiveDrag::PanTime {
                    origin_x,
                    origin_y,
                    press_time_ms,
                    last_x: local.0,
                    pane,
                    engaged,
                    value_scroll,
                    left_value_scroll,
                };
            }
            ActiveDrag::ScaleValue {
                pane,
                is_left,
                snapshot,
            } => {
                let scale = if is_left {
                    &ValueScaleId::Left
                } else {
                    &ValueScaleId::Right
                };
                if self.scale_pane_value_to(
                    pane,
                    scale,
                    snapshot.start_y,
                    snapshot.min,
                    snapshot.max,
                    local.1,
                ) {
                    changed = true;
                }
            }
            ActiveDrag::ScaleTime {
                start_x,
                snapshot_spacing,
                snapshot_offset,
            } => {
                if self.scale_time_to(start_x, snapshot_spacing, snapshot_offset, local.0) {
                    changed = true;
                }
            }
            ActiveDrag::ResizePane {
                boundary,
                start_y,
                upper_weight,
                lower_weight,
            } => {
                if self.resize_pane_boundary(
                    boundary,
                    local.1 - start_y,
                    upper_weight,
                    lower_weight,
                ) {
                    changed = true;
                }
            }
        }
        changed
    }

    pub(crate) fn pointer_release(
        &mut self,
        local_x: Option<f64>,
        now_ms: f64,
        reduce_motion: bool,
    ) -> bool {
        let drag = std::mem::replace(&mut self.pointer.drag, ActiveDrag::None);
        match drag {
            ActiveDrag::PanTime {
                last_x, engaged, ..
            } if !reduce_motion && engaged && self.options.handle_scroll.kinetic => {
                let position = local_x.unwrap_or(last_x);
                let started = self.pointer.kinetic.begin(
                    position,
                    now_ms,
                    self.options.handle_scroll.kinetic_damping,
                );
                if !started {
                    self.pointer.kinetic.reset();
                }
                started
            }
            _ => {
                self.pointer.kinetic.reset();
                false
            }
        }
    }

    pub(crate) fn step_kinetic(&mut self, now_ms: f64) -> bool {
        let (dx, active) = self.pointer.kinetic.step(now_ms);
        if dx != 0.0 && !self.pan_by_pixels(dx) {
            self.pointer.kinetic.reset();
            return false;
        }
        active
    }

    pub(crate) fn scroll_wheel(
        &mut self,
        local: Option<(f64, f64)>,
        dx: f64,
        dy: f64,
        zoom_modifier_held: bool,
    ) -> bool {
        self.pointer.kinetic.reset();
        let Some(local) = local else {
            return false;
        };
        if !self.point_in_bounds(local) || !dx.is_finite() || !dy.is_finite() {
            return false;
        }
        self.pointer.cursor_local = Some(local);
        let mut changed = false;
        if self.point_in_time_axis(local) {
            if !self.options.handle_scale.axis_wheel_time {
                return false;
            }
            let scale_delta = if dy.abs() >= dx.abs() { dy } else { -dx };
            if scale_delta.abs() > 0.1 {
                let steps = (scale_delta / self.options.time_axis_wheel_step_px).clamp(-3.0, 3.0);
                if self.zoom_time_around(local.0, steps) {
                    changed = true;
                }
            }
        } else if let Some(pane) = self.left_axis_pane_at(local) {
            if !self.options.handle_scale.axis_wheel_price {
                return false;
            }
            if dy.abs() > 0.1 {
                let clamped = dy.clamp(
                    -self.options.value_wheel_max_pixels,
                    self.options.value_wheel_max_pixels,
                );
                let factor = (-clamped * self.options.value_wheel_zoom_per_pixel).exp();
                if self.zoom_pane_scale(pane, &ValueScaleId::Left, factor) {
                    changed = true;
                }
            }
        } else if self.point_in_left_axis_strip(local) {
            return false;
        } else if let Some(pane) = self.axis_pane_at(local) {
            if !self.options.handle_scale.axis_wheel_price {
                return false;
            }
            if dy.abs() > 0.1 {
                let clamped = dy.clamp(
                    -self.options.value_wheel_max_pixels,
                    self.options.value_wheel_max_pixels,
                );
                let factor = (-clamped * self.options.value_wheel_zoom_per_pixel).exp();
                if self.zoom_pane_axis(pane, factor) {
                    changed = true;
                }
            }
        } else {
            let allow_pan = self.options.handle_scroll.mouse_wheel_pan;
            let allow_zoom = self.options.handle_scale.mouse_wheel
                && (!self.options.handle_scale.wheel_zoom_requires_modifier || zoom_modifier_held);
            let has_dx = dx.abs() > 0.1;
            let has_dy = dy.abs() > 0.1;
            let (do_pan, do_zoom) =
                if self.options.handle_scroll.dominant_axis_lock && has_dx && has_dy {
                    if dx.abs() >= dy.abs() {
                        (allow_pan, false)
                    } else {
                        (false, allow_zoom)
                    }
                } else {
                    (allow_pan && has_dx, allow_zoom && has_dy)
                };
            if do_pan && self.pan_by_pixels(dx) {
                changed = true;
            }
            if do_zoom {
                let steps = (dy / self.options.time_axis_wheel_step_px).clamp(-3.0, 3.0);
                if self.zoom_time_around(local.0, steps) {
                    changed = true;
                }
            }
        }
        changed
    }
}

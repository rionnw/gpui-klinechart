//! Homogeneous pane layout geometry, hit testing, ordering, scaling mode,
//! formatting, and lifecycle management.

use gpui_kit::{Bounds, Pixels, point, px, size};
use gpui_klinechart_core::{ValueScale, ValueScaleMode};

use crate::error::ChartError;
use crate::layout::{
    ChartLayoutMetrics, DEFAULT_SUBPANE_WEIGHT, PANE_SEPARATOR_HIT_RADIUS, PaneRect,
    pane_index_at_y, pane_rect_at, pane_rects, separator_index_at_y,
};
use crate::options::validate_padding;
use crate::pane::{PaneAxis, PaneId, ValueScaleId};
use crate::style::ValueFormat;

use super::ChartRuntime;

impl ChartRuntime {
    #[cfg(test)]
    pub(crate) fn pane_layout(&self) -> Option<Vec<PaneRect>> {
        let (_, plot_y, _, plot_h) = self.plot_area()?;
        Some(pane_rects(plot_y, plot_h, &self.panes))
    }

    pub(crate) fn pane_rect(&self, slot: usize) -> Option<PaneRect> {
        let (_, plot_y, _, plot_h) = self.plot_area()?;
        pane_rect_at(plot_y, plot_h, &self.panes, slot)
    }

    pub(crate) fn pane_at_y(&self, y: f64) -> Option<usize> {
        let (_, plot_y, _, plot_h) = self.plot_area()?;
        pane_index_at_y(plot_y, plot_h, &self.panes, y)
    }

    /// Returns window plot bounds for every pane in visual top-to-bottom order.
    pub(crate) fn pane_rects_window(&self) -> Option<Vec<(PaneId, Bounds<Pixels>)>> {
        let bounds = self.bounds?;
        let (local_plot_x, local_plot_y, plot_w, plot_h) = self.plot_area()?;
        let x0 = f32::from(bounds.origin.x) as f64 + local_plot_x;
        let y0 = f32::from(bounds.origin.y) as f64 + local_plot_y;
        let rects = pane_rects(y0, plot_h, &self.panes);
        Some(
            self.panes
                .iter()
                .zip(rects)
                .map(|(axis, rect)| {
                    (
                        axis.id.clone(),
                        Bounds::new(
                            point(px(x0 as f32), px(rect.top as f32)),
                            size(px(plot_w as f32), px(rect.height as f32)),
                        ),
                    )
                })
                .collect(),
        )
    }

    /// Returns a post-layout geometry snapshot with `container_bounds` in
    /// window coordinates and all sub-regions in chart-local coordinates.
    pub(crate) fn layout_metrics(&self) -> Option<ChartLayoutMetrics> {
        let container_bounds = self.bounds?;
        let (local_plot_x, local_plot_y, plot_w, plot_h) = self.plot_area()?;
        let plot_bounds = Bounds::new(
            point(px(local_plot_x as f32), px(local_plot_y as f32)),
            size(px(plot_w as f32), px(plot_h as f32)),
        );
        let right_w = self.effective_value_axis_width();
        let value_axis_bounds = (self.style.show_value_axis && right_w > 0.0).then(|| {
            Bounds::new(
                point(px((local_plot_x + plot_w) as f32), px(local_plot_y as f32)),
                size(px(right_w as f32), px(plot_h as f32)),
            )
        });
        let left_w = self.effective_left_axis_width();
        let left_value_axis_bounds = (self.has_left_value_axis() && left_w > 0.0).then(|| {
            Bounds::new(
                point(px(0.0), px(local_plot_y as f32)),
                size(px(left_w as f32), px(plot_h as f32)),
            )
        });
        let time_h = self.effective_time_axis_height();
        let time_axis_bounds = (self.style.show_time_axis && time_h > 0.0).then(|| {
            Bounds::new(
                point(px(local_plot_x as f32), px((local_plot_y + plot_h) as f32)),
                size(px(plot_w as f32), px(time_h as f32)),
            )
        });
        let rects = pane_rects(local_plot_y, plot_h, &self.panes);
        let pane_rects = self
            .panes
            .iter()
            .zip(rects)
            .map(|(axis, r)| {
                (
                    axis.id.clone(),
                    Bounds::new(
                        point(px(local_plot_x as f32), px(r.top as f32)),
                        size(px(plot_w as f32), px(r.height as f32)),
                    ),
                )
            })
            .collect();
        Some(ChartLayoutMetrics {
            container_bounds,
            plot_bounds,
            value_axis_bounds,
            left_value_axis_bounds,
            time_axis_bounds,
            pane_rects,
        })
    }

    /// Returns `true` when `local` falls horizontally inside the active left
    /// value-axis strip (whether or not the pane at `local.1` owns a `Left`
    /// scale).
    pub(crate) fn point_in_left_axis_strip(&self, local: (f64, f64)) -> bool {
        if !self.has_left_value_axis() {
            return false;
        }
        let Some((plot_x, plot_y, _, plot_h)) = self.plot_area() else {
            return false;
        };
        local.0 >= 0.0 && local.0 < plot_x && local.1 >= plot_y && local.1 <= plot_y + plot_h
    }

    /// Returns the pane slot whose left-side value axis contains `local`.
    pub(crate) fn left_axis_pane_at(&self, local: (f64, f64)) -> Option<usize> {
        if !self.point_in_left_axis_strip(local) {
            return None;
        }
        let slot = self.pane_at_y(local.1)?;
        self.panes
            .get(slot)
            .is_some_and(PaneAxis::has_left_scale)
            .then_some(slot)
    }

    /// Returns the pane slot whose right-side value axis contains `local`.
    pub(crate) fn axis_pane_at(&self, local: (f64, f64)) -> Option<usize> {
        if !self.style.show_value_axis {
            return None;
        }
        let bounds = self.bounds?;
        let (plot_x, _, plot_w, _) = self.plot_area()?;
        let width = f32::from(bounds.size.width) as f64;
        let plot_right = plot_x + plot_w;
        if local.0 < plot_right || local.0 > width {
            return None;
        }
        self.pane_at_y(local.1)
    }

    /// Returns the pane boundary index (upper pane slot) near `local`.
    pub(crate) fn separator_at(&self, local: (f64, f64)) -> Option<usize> {
        let bounds = self.bounds?;
        let (_, plot_y, _, plot_h) = self.plot_area()?;
        let width = f32::from(bounds.size.width) as f64;
        if local.0 < 0.0 || local.0 > width {
            return None;
        }
        separator_index_at_y(
            plot_y,
            plot_h,
            &self.panes,
            local.1,
            PANE_SEPARATOR_HIT_RADIUS,
        )
    }

    /// Reconciles active panes after series changes while preserving existing
    /// visual order (including wherever [`PaneId::Main`] was moved).
    pub(crate) fn sync_panes(&mut self) {
        let existing = std::mem::take(&mut self.panes);
        let mut next: Vec<PaneAxis> = Vec::with_capacity(existing.len().max(1));
        for axis in existing {
            let referenced = self.external_series.iter().any(|e| e.pane == axis.id);
            if axis.id.is_main() || axis.pinned || referenced {
                next.push(axis);
            }
        }
        if !next.iter().any(|axis| axis.id.is_main()) {
            next.insert(0, PaneAxis::default_main());
        }
        for entry in &self.external_series {
            if !next.iter().any(|axis| axis.id == entry.pane) {
                next.push(PaneAxis::default_auto(
                    entry.pane.clone(),
                    DEFAULT_SUBPANE_WEIGHT,
                ));
            }
        }
        if next.len() == 1 {
            next[0].weight = 1.0;
        }
        for axis in &mut next {
            axis.extra_scales.retain(|sec| {
                sec.pinned
                    || sec.mirrored_to_right
                    || self
                        .external_series
                        .iter()
                        .any(|e| e.pane == axis.id && e.value_scale == sec.id)
            });
            for entry in &self.external_series {
                if entry.pane == axis.id
                    && !entry.value_scale.is_right()
                    && !axis
                        .extra_scales
                        .iter()
                        .any(|sec| sec.id == entry.value_scale)
                {
                    axis.extra_scales
                        .push(crate::pane::SecondaryScaleAxis::default_auto(
                            entry.value_scale.clone(),
                        ));
                }
            }
        }
        self.panes = next;
        self.rebind_pane_slots();
        self.refresh_pane_policies();
        self.resolve_overlay_pane_slots();
    }

    pub(crate) fn rebind_pane_slots(&mut self) {
        self.main_pane_slot = self
            .panes
            .iter()
            .position(|axis| axis.id.is_main())
            .unwrap_or(0);
        for entry in &mut self.external_series {
            if let Some(slot) = self.panes.iter().position(|axis| axis.id == entry.pane) {
                entry.pane_slot = slot;
            }
        }
    }

    pub(crate) fn validate_pane(pane: &PaneId) -> Result<(), ChartError> {
        if let PaneId::Named(id) = pane
            && id.trim().is_empty()
        {
            return Err(ChartError::InvalidPaneId);
        }
        Ok(())
    }

    fn validate_pane_weight(weight: f64) -> Result<(), ChartError> {
        if !weight.is_finite() || weight <= 0.0 {
            return Err(ChartError::InvalidOption {
                field: "pane_weight",
                value: weight,
            });
        }
        Ok(())
    }

    pub(crate) fn pane_count(&self) -> usize {
        self.panes.len()
    }

    pub(crate) fn pane_ids(&self) -> Vec<PaneId> {
        self.panes.iter().map(|axis| axis.id.clone()).collect()
    }

    pub(crate) fn pane_scale_for(
        &self,
        pane: &PaneId,
        scale: &ValueScaleId,
    ) -> Option<&ValueScale> {
        self.pane_by_id(pane).and_then(|axis| axis.scale_for(scale))
    }

    pub(crate) fn pane_scale_range(&self, pane: &PaneId) -> Option<(f64, f64)> {
        self.pane_by_id(pane)
            .map(|axis| (axis.scale.min(), axis.scale.max()))
    }

    pub(crate) fn pane_scale_mode(&self, pane: &PaneId) -> Option<ValueScaleMode> {
        self.pane_by_id(pane).map(|axis| axis.scale.mode())
    }

    pub(crate) fn is_pane_auto_scale_enabled(&self, pane: &PaneId) -> Option<bool> {
        self.pane_by_id(pane).map(|axis| axis.auto_scale)
    }

    pub(crate) fn pane_weight_by_id(&self, pane: &PaneId) -> Option<f64> {
        self.pane_by_id(pane).map(|axis| axis.weight)
    }

    pub(crate) fn has_pane_value_format(&self, pane: &PaneId) -> bool {
        self.pane_by_id(pane)
            .is_some_and(|axis| axis.value_format.is_some())
    }

    pub(crate) fn try_ensure_pane(&mut self, pane: PaneId, weight: f64) -> Result<(), ChartError> {
        Self::validate_pane(&pane)?;
        Self::validate_pane_weight(weight)?;
        if let Some(axis) = self.pane_by_id_mut(&pane) {
            axis.pinned = true;
            let weight_changed = (axis.weight - weight).abs() > f64::EPSILON;
            axis.weight = weight;
            if weight_changed {
                self.invalidate_axis_width_sigs();
                let _ = self.refit_auto_panes();
            }
        } else {
            let mut axis = PaneAxis::default_auto(pane, weight);
            axis.pinned = true;
            self.panes.push(axis);
            self.rebind_pane_slots();
            self.invalidate_axis_width_sigs();
            self.refresh_pane_policies();
            self.resolve_overlay_pane_slots();
            let range = self.autoscale_bar_range();
            if !range.is_empty() {
                let _ = self.fit_auto_panes(&range, None);
            }
        }
        Ok(())
    }

    pub(crate) fn try_move_pane(
        &mut self,
        pane: &PaneId,
        target_index: usize,
    ) -> Result<(), ChartError> {
        Self::validate_pane(pane)?;
        let Some(current_index) = self.pane_slot(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        if target_index >= self.panes.len() {
            return Err(ChartError::InvalidPaneIndex {
                index: target_index,
                count: self.panes.len(),
            });
        }
        if current_index != target_index {
            let axis = self.panes.remove(current_index);
            self.panes.insert(target_index, axis);
            self.rebind_pane_slots();
            self.invalidate_axis_width_sigs();
            self.resolve_overlay_pane_slots();
        }
        Ok(())
    }

    pub(crate) fn try_remove_pane(&mut self, pane: &PaneId) -> Result<(), ChartError> {
        Self::validate_pane(pane)?;
        if pane.is_main() {
            return Err(ChartError::CannotRemoveMainPane);
        }
        let Some(slot) = self.pane_slot(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        let series_in_use = self
            .external_series
            .iter()
            .filter(|e| e.pane_slot == slot)
            .count();
        if series_in_use > 0 {
            return Err(ChartError::PaneInUse {
                pane: pane.clone(),
                series_count: series_in_use,
            });
        }
        let primitives_in_use = self
            .primitives
            .iter()
            .filter(|e| e.pane_slot == Some(slot))
            .count();
        if primitives_in_use > 0 {
            return Err(ChartError::PaneHasPrimitives {
                pane: pane.clone(),
                primitive_count: primitives_in_use,
            });
        }
        self.panes.remove(slot);
        if self.panes.len() == 1 {
            self.panes[0].weight = 1.0;
        }
        self.rebind_pane_slots();
        self.invalidate_axis_width_sigs();
        self.resolve_overlay_pane_slots();
        let _ = self.refit_auto_panes();
        Ok(())
    }

    pub(crate) fn is_pane_left_scale_mirrored(&self, pane: &PaneId) -> bool {
        self.pane_by_id(pane)
            .is_some_and(PaneAxis::is_left_scale_mirrored)
    }

    pub(crate) fn try_ensure_pane_scale(
        &mut self,
        pane: &PaneId,
        scale: ValueScaleId,
    ) -> Result<(), ChartError> {
        Self::validate_pane(pane)?;
        PaneAxis::validate_scale_id(&scale)?;
        let Some(slot) = self.pane_slot(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        if scale.is_right() {
            return Ok(());
        }
        let is_left = scale.is_left();
        if let Some(sec) = self.panes[slot].secondary_scale_mut(&scale) {
            sec.pinned = true;
            return Ok(());
        }
        let mut sec = crate::pane::SecondaryScaleAxis::default_auto(scale.clone());
        sec.pinned = true;
        self.panes[slot].extra_scales.push(sec);
        if is_left {
            self.invalidate_axis_width_sigs();
        }
        let range = self.autoscale_bar_range();
        if !range.is_empty() {
            let padding = self.pane_scale_padding(slot, &scale);
            let _ = self.fit_pane_scale(slot, &scale, padding);
        }
        Ok(())
    }

    pub(crate) fn try_remove_pane_scale(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
    ) -> Result<(), ChartError> {
        Self::validate_pane(pane)?;
        PaneAxis::validate_scale_id(scale)?;
        if scale.is_right() {
            return Err(ChartError::CannotRemoveRightScale);
        }
        let Some(slot) = self.pane_slot(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        let Some(sec_idx) = self.panes[slot]
            .extra_scales
            .iter()
            .position(|sec| sec.id == *scale)
        else {
            return Err(ChartError::ValueScaleNotFound {
                pane: pane.clone(),
                scale: scale.clone(),
            });
        };
        let series_count = self
            .external_series
            .iter()
            .filter(|e| e.pane_slot == slot && e.value_scale == *scale)
            .count();
        if series_count > 0 {
            return Err(ChartError::ValueScaleInUse {
                pane: pane.clone(),
                scale: scale.clone(),
                series_count,
            });
        }
        let old_plot_w = self.plot_area().map(|(_, _, plot_w, _)| plot_w);
        self.panes[slot].extra_scales.remove(sec_idx);
        if scale.is_left() {
            self.invalidate_axis_width_sigs();
            if self.bounds.is_some()
                && !self.fit_content_pending
                && let Some((_, _, new_plot_w, _)) = self.plot_area()
                && old_plot_w.is_none_or(|old_w| (new_plot_w - old_w).abs() > 1e-6)
            {
                let total = self.model.view_len();
                self.model.time_scale_mut().handle_resize(
                    old_plot_w.unwrap_or(0.0),
                    new_plot_w,
                    total,
                    self.options.lock_visible_time_range_on_resize,
                );
            }
            let _ = self.refit_auto_panes();
        }
        Ok(())
    }

    pub(crate) fn try_set_pane_left_scale_mirrored(
        &mut self,
        pane: &PaneId,
        mirrored: bool,
    ) -> Result<(), ChartError> {
        Self::validate_pane(pane)?;
        let Some(slot) = self.pane_slot(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        if !mirrored {
            if let Some(sec) = self.panes[slot].secondary_scale_mut(&ValueScaleId::Left) {
                sec.mirrored_to_right = false;
                sec.pinned = true;
            }
            return Ok(());
        }
        let right_min = self.panes[slot].scale.min();
        let right_max = self.panes[slot].scale.max();
        let right_auto = self.panes[slot].auto_scale;
        let inserted = if self.panes[slot]
            .secondary_scale(&ValueScaleId::Left)
            .is_none()
        {
            let mut sec = crate::pane::SecondaryScaleAxis::default_auto(ValueScaleId::Left);
            sec.pinned = true;
            self.panes[slot].extra_scales.push(sec);
            true
        } else {
            false
        };
        let result = self.panes[slot]
            .secondary_scale_mut(&ValueScaleId::Left)
            .expect("left scale ensured")
            .scale
            .try_set_range(right_min, right_max);
        if let Err(err) = result {
            if inserted {
                self.panes[slot].extra_scales.pop();
            }
            return Err(err.into());
        }
        let sec = self.panes[slot]
            .secondary_scale_mut(&ValueScaleId::Left)
            .expect("left scale ensured");
        sec.pinned = true;
        sec.mirrored_to_right = true;
        sec.auto_scale = right_auto;
        self.invalidate_axis_width_sigs();
        let _ = self.sync_auto_scale_bases();
        Ok(())
    }

    pub(crate) fn try_set_pane_range(
        &mut self,
        pane: &PaneId,
        min: f64,
        max: f64,
    ) -> Result<(), ChartError> {
        self.try_set_pane_scale_range_for(pane, &ValueScaleId::Right, min, max)
    }

    pub(crate) fn try_set_pane_scale_range_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        min: f64,
        max: f64,
    ) -> Result<(), ChartError> {
        Self::validate_pane(pane)?;
        PaneAxis::validate_scale_id(scale)?;
        let Some(slot) = self.pane_slot(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        let is_mirrored_left = scale.is_left() && self.panes[slot].is_left_scale_mirrored();
        if scale.is_right() || is_mirrored_left {
            if self.panes[slot].is_left_scale_mirrored() {
                // Validate Left accepts (min, max) before mutating Right so failures stay atomic.
                let mut probe = self.panes[slot]
                    .secondary_scale(&ValueScaleId::Left)
                    .expect("mirrored left scale exists")
                    .scale
                    .clone();
                probe.try_set_range(min, max)?;
            }
            self.panes[slot].scale.try_set_range(min, max)?;
            self.panes[slot].auto_scale = false;
            self.axis_width_sig = None;
            let _ = self.sync_mirrored_left_from_right(slot);
        } else {
            let Some(sec) = self.panes[slot].secondary_scale_mut(scale) else {
                return Err(ChartError::ValueScaleNotFound {
                    pane: pane.clone(),
                    scale: scale.clone(),
                });
            };
            sec.scale.try_set_range(min, max)?;
            sec.auto_scale = false;
            if scale.is_left() {
                self.left_axis_width_sig = None;
            }
        }
        Ok(())
    }

    pub(crate) fn try_set_pane_auto_scale(
        &mut self,
        pane: &PaneId,
        enabled: bool,
    ) -> Result<(), ChartError> {
        self.try_set_pane_auto_scale_for(pane, &ValueScaleId::Right, enabled)
    }

    pub(crate) fn try_set_pane_auto_scale_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        enabled: bool,
    ) -> Result<(), ChartError> {
        Self::validate_pane(pane)?;
        PaneAxis::validate_scale_id(scale)?;
        let Some(slot) = self.pane_slot(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        let target_is_right =
            scale.is_right() || (scale.is_left() && self.panes[slot].is_left_scale_mirrored());
        if target_is_right {
            self.panes[slot].auto_scale = enabled;
            let _ = self.sync_mirrored_left_from_right(slot);
        } else {
            let Some(sec) = self.panes[slot].secondary_scale_mut(scale) else {
                return Err(ChartError::ValueScaleNotFound {
                    pane: pane.clone(),
                    scale: scale.clone(),
                });
            };
            sec.auto_scale = enabled;
        }
        if enabled {
            let range = self.autoscale_bar_range();
            let fit_scale = if target_is_right {
                &ValueScaleId::Right
            } else {
                scale
            };
            if !range.is_empty() {
                let padding = self.pane_scale_padding(slot, fit_scale);
                let _ = self.fit_pane_scale(slot, fit_scale, padding);
            }
            if target_is_right {
                self.axis_width_sig = None;
                let _ = self.sync_mirrored_left_from_right(slot);
            } else if scale.is_left() {
                self.left_axis_width_sig = None;
            }
        }
        Ok(())
    }

    pub(crate) fn try_set_pane_padding(
        &mut self,
        pane: &PaneId,
        padding_fraction: Option<f64>,
    ) -> Result<(), ChartError> {
        self.try_set_pane_scale_padding_for(pane, &ValueScaleId::Right, padding_fraction)
    }

    pub(crate) fn try_set_pane_scale_padding_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        padding_fraction: Option<f64>,
    ) -> Result<(), ChartError> {
        Self::validate_pane(pane)?;
        PaneAxis::validate_scale_id(scale)?;
        if let Some(padding) = padding_fraction {
            validate_padding(padding)?;
        }
        let Some(slot) = self.pane_slot(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        let target_is_right =
            scale.is_right() || (scale.is_left() && self.panes[slot].is_left_scale_mirrored());
        let auto_scale = if target_is_right {
            self.panes[slot].padding_fraction = padding_fraction;
            self.panes[slot].auto_scale
        } else {
            let Some(sec) = self.panes[slot].secondary_scale_mut(scale) else {
                return Err(ChartError::ValueScaleNotFound {
                    pane: pane.clone(),
                    scale: scale.clone(),
                });
            };
            sec.padding_fraction = padding_fraction;
            sec.auto_scale
        };
        if auto_scale {
            let range = self.autoscale_bar_range();
            let fit_scale = if target_is_right {
                &ValueScaleId::Right
            } else {
                scale
            };
            if !range.is_empty() {
                let padding = self.pane_scale_padding(slot, fit_scale);
                let _ = self.fit_pane_scale(slot, fit_scale, padding);
            }
        }
        Ok(())
    }

    pub(crate) fn try_reset_pane_scale(
        &mut self,
        pane: &PaneId,
        padding_fraction: f64,
    ) -> Result<(), ChartError> {
        Self::validate_pane(pane)?;
        validate_padding(padding_fraction)?;
        let Some(slot) = self.pane_slot(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        self.fit_pane_slot(slot, padding_fraction)?;
        self.panes[slot].auto_scale = true;
        self.panes[slot].padding_fraction = Some(padding_fraction);
        let _ = self.sync_mirrored_left_from_right(slot);
        Ok(())
    }

    pub(crate) fn try_reset_pane_scale_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
    ) -> Result<(), ChartError> {
        Self::validate_pane(pane)?;
        PaneAxis::validate_scale_id(scale)?;
        let Some(slot) = self.pane_slot(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        if !scale.is_right() && self.panes[slot].secondary_scale(scale).is_none() {
            return Err(ChartError::ValueScaleNotFound {
                pane: pane.clone(),
                scale: scale.clone(),
            });
        }
        let target_is_right =
            scale.is_right() || (scale.is_left() && self.panes[slot].is_left_scale_mirrored());
        let fit_scale = if target_is_right {
            &ValueScaleId::Right
        } else {
            scale
        };
        let padding = self.pane_scale_padding(slot, fit_scale);
        self.fit_pane_scale(slot, fit_scale, padding)?;
        if target_is_right {
            self.panes[slot].auto_scale = true;
            self.axis_width_sig = None;
            let _ = self.sync_mirrored_left_from_right(slot);
        } else if let Some(sec) = self.panes[slot].secondary_scale_mut(scale) {
            sec.auto_scale = true;
            if scale.is_left() {
                self.left_axis_width_sig = None;
            }
        }
        Ok(())
    }

    fn first_visible_positive_value(&self, slot: usize, scale: &ValueScaleId) -> Option<f64> {
        let range = self.current_view_range();
        if range.is_empty() {
            return None;
        }
        let effective_scale = if scale.is_left()
            && self
                .panes
                .get(slot)
                .is_some_and(PaneAxis::is_left_scale_mirrored)
        {
            &ValueScaleId::Right
        } else {
            scale
        };
        if slot == self.main_pane_slot && effective_scale.is_right() && self.main_series_visible {
            let primary = if let Some(series) = self.model.main_series() {
                let values = series.values();
                let mut found = None;
                self.model
                    .for_each_source_index_in_view(range.clone(), |_, source_index| {
                        if found.is_none()
                            && let Some(Some(v)) = values.get(source_index).copied()
                            && v.is_finite()
                            && v > 0.0
                        {
                            found = Some(v);
                        }
                    });
                found
            } else {
                let mut found = None;
                for view_index in range.clone() {
                    if let Some(bar) = self.model.view_bar(view_index)
                        && bar.close.is_finite()
                        && bar.close > 0.0
                    {
                        found = Some(bar.close);
                        break;
                    }
                }
                found
            };
            if primary.is_some() {
                return primary;
            }
        }
        for entry in &self.external_series {
            if !entry.visible || entry.pane_slot != slot || entry.value_scale != *effective_scale {
                continue;
            }
            let values = entry.series.values();
            let index_map = &entry.index_map;
            let mut found = None;
            self.model
                .for_each_source_index_in_view(range.clone(), |_, source_index| {
                    if found.is_none()
                        && let Some(series_index) = index_map.get(source_index).copied().flatten()
                        && let Some(Some(v)) = values.get(series_index).copied()
                        && v.is_finite()
                        && v > 0.0
                    {
                        found = Some(v);
                    }
                });
            if found.is_some() {
                return found;
            }
        }
        None
    }

    pub(crate) fn try_set_pane_scale_mode(
        &mut self,
        pane: &PaneId,
        mode: ValueScaleMode,
    ) -> Result<(), ChartError> {
        self.try_set_pane_scale_mode_for(pane, &ValueScaleId::Right, mode)
    }

    pub(crate) fn try_set_pane_scale_mode_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        mode: ValueScaleMode,
    ) -> Result<(), ChartError> {
        Self::validate_pane(pane)?;
        PaneAxis::validate_scale_id(scale)?;
        let Some(slot) = self.pane_slot(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        let (
            prev_mode,
            prev_min,
            prev_max,
            prev_base,
            prev_base_explicit,
            auto_scale,
            all_nn,
            has_hist,
        ) = if scale.is_right() {
            let axis = &self.panes[slot];
            (
                axis.scale.mode(),
                axis.scale.min(),
                axis.scale.max(),
                axis.scale.base(),
                axis.base_explicit,
                axis.auto_scale,
                axis.all_non_negative,
                axis.has_histogram,
            )
        } else {
            let Some(sec) = self.panes[slot].secondary_scale(scale) else {
                return Err(ChartError::ValueScaleNotFound {
                    pane: pane.clone(),
                    scale: scale.clone(),
                });
            };
            (
                sec.scale.mode(),
                sec.scale.min(),
                sec.scale.max(),
                sec.scale.base(),
                sec.base_explicit,
                sec.auto_scale,
                sec.all_non_negative,
                sec.has_histogram,
            )
        };
        let padding = self.pane_scale_padding(slot, scale);
        let rollback = |axis: &mut PaneAxis| {
            let (s, be) = if scale.is_right() {
                (&mut axis.scale, &mut axis.base_explicit)
            } else if let Some(sec) = axis.secondary_scale_mut(scale) {
                (&mut sec.scale, &mut sec.base_explicit)
            } else {
                return;
            };
            let _ = s.try_set_mode(prev_mode);
            let _ = s.try_set_base(prev_base);
            let _ = s.try_set_range(prev_min, prev_max);
            *be = prev_base_explicit;
        };

        let is_mirrored_left = scale.is_left() && self.panes[slot].is_left_scale_mirrored();
        if mode == ValueScaleMode::Logarithmic {
            if all_nn && has_hist {
                return Err(ChartError::UnsupportedPaneScaleMode { mode });
            }
            let will_refit = !is_mirrored_left
                && auto_scale
                && self.model.view_len() > 0
                && ((slot == self.main_pane_slot && scale.is_right()) || {
                    let range = self.current_view_range();
                    !range.is_empty()
                        && self.collect_scale_bounds(slot, scale, &range).0.is_finite()
                });
            if will_refit {
                if prev_min <= 0.0
                    && let Err(err) = self
                        .pane_scale_mut(slot, scale)
                        .expect("scale exists")
                        .try_set_range(1.0, 2.0)
                {
                    rollback(&mut self.panes[slot]);
                    return Err(err.into());
                }
                if let Err(err) = self
                    .pane_scale_mut(slot, scale)
                    .expect("scale exists")
                    .try_set_mode(mode)
                {
                    rollback(&mut self.panes[slot]);
                    return Err(err.into());
                }
                if let Err(err) = self.fit_pane_scale(slot, scale, padding) {
                    rollback(&mut self.panes[slot]);
                    return Err(err);
                }
            } else {
                self.pane_scale_mut(slot, scale)
                    .expect("scale exists")
                    .try_set_mode(mode)?;
            }
        } else {
            if matches!(
                mode,
                ValueScaleMode::Percentage | ValueScaleMode::IndexedTo100
            ) && !prev_base_explicit
                && let Some(auto_base) = self.first_visible_positive_value(slot, scale)
                && let Err(err) = self
                    .pane_scale_mut(slot, scale)
                    .expect("scale exists")
                    .try_set_base(auto_base)
            {
                rollback(&mut self.panes[slot]);
                return Err(err.into());
            }
            if let Err(err) = self
                .pane_scale_mut(slot, scale)
                .expect("scale exists")
                .try_set_mode(mode)
            {
                rollback(&mut self.panes[slot]);
                return Err(err.into());
            }
            if !is_mirrored_left
                && auto_scale
                && self.model.view_len() > 0
                && let Err(err) = self.fit_pane_scale(slot, scale, padding)
            {
                rollback(&mut self.panes[slot]);
                return Err(err);
            }
        }
        if scale.is_right() {
            self.axis_width_sig = None;
            let _ = self.sync_mirrored_left_from_right(slot);
        } else if scale.is_left() {
            if is_mirrored_left {
                let _ = self.sync_mirrored_left_from_right(slot);
            }
            self.left_axis_width_sig = None;
        }
        Ok(())
    }

    pub(crate) fn sync_auto_scale_bases(&mut self) -> bool {
        let mut changed = false;
        for slot in 0..self.panes.len() {
            let mode = self.panes[slot].scale.mode();
            if matches!(
                mode,
                ValueScaleMode::Percentage | ValueScaleMode::IndexedTo100
            ) && !self.panes[slot].base_explicit
                && let Some(auto_base) =
                    self.first_visible_positive_value(slot, &ValueScaleId::Right)
            {
                let prev = self.panes[slot].scale.base();
                if (auto_base - prev).abs() > 1e-12
                    && self.panes[slot].scale.try_set_base(auto_base).is_ok()
                {
                    self.axis_width_sig = None;
                    changed = true;
                }
            }
            let extra_count = self.panes[slot].extra_scales.len();
            for sec_idx in 0..extra_count {
                let (sec_id, sec_mode, sec_explicit, prev) = {
                    let sec = &self.panes[slot].extra_scales[sec_idx];
                    (
                        sec.id.clone(),
                        sec.scale.mode(),
                        sec.base_explicit,
                        sec.scale.base(),
                    )
                };
                if !matches!(
                    sec_mode,
                    ValueScaleMode::Percentage | ValueScaleMode::IndexedTo100
                ) || sec_explicit
                {
                    continue;
                }
                if let Some(auto_base) = self.first_visible_positive_value(slot, &sec_id)
                    && (auto_base - prev).abs() > 1e-12
                    && self.panes[slot].extra_scales[sec_idx]
                        .scale
                        .try_set_base(auto_base)
                        .is_ok()
                {
                    if sec_id.is_left() {
                        self.left_axis_width_sig = None;
                    }
                    changed = true;
                }
            }
        }
        changed
    }

    pub(crate) fn pane_scale_base(&self, pane: &PaneId) -> Option<f64> {
        self.pane_by_id(pane).map(|axis| axis.scale.base())
    }

    pub(crate) fn is_pane_scale_base_explicit(&self, pane: &PaneId) -> Option<bool> {
        self.pane_by_id(pane).map(|axis| axis.base_explicit)
    }

    pub(crate) fn is_pane_inverted(&self, pane: &PaneId) -> Option<bool> {
        self.pane_by_id(pane).map(|axis| axis.scale.is_inverted())
    }

    pub(crate) fn try_set_pane_inverted(
        &mut self,
        pane: &PaneId,
        inverted: bool,
    ) -> Result<bool, ChartError> {
        self.try_set_pane_scale_inverted_for(pane, &ValueScaleId::Right, inverted)
    }

    pub(crate) fn try_set_pane_scale_inverted_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        inverted: bool,
    ) -> Result<bool, ChartError> {
        Self::validate_pane(pane)?;
        PaneAxis::validate_scale_id(scale)?;
        let Some(axis) = self.pane_by_id_mut(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        let target = if scale.is_right() {
            &mut axis.scale
        } else {
            let Some(sec) = axis.secondary_scale_mut(scale) else {
                return Err(ChartError::ValueScaleNotFound {
                    pane: pane.clone(),
                    scale: scale.clone(),
                });
            };
            &mut sec.scale
        };
        if target.is_inverted() == inverted {
            return Ok(false);
        }
        target.set_inverted(inverted);
        if scale.is_right() {
            self.axis_width_sig = None;
        } else if scale.is_left() {
            self.left_axis_width_sig = None;
        }
        let _ = self.refit_auto_panes();
        Ok(true)
    }

    pub(crate) fn try_set_pane_scale_base(
        &mut self,
        pane: &PaneId,
        base: Option<f64>,
    ) -> Result<(), ChartError> {
        self.try_set_pane_scale_base_for(pane, &ValueScaleId::Right, base)
    }

    pub(crate) fn try_set_pane_scale_base_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        base: Option<f64>,
    ) -> Result<(), ChartError> {
        Self::validate_pane(pane)?;
        PaneAxis::validate_scale_id(scale)?;
        let Some(slot) = self.pane_slot(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        if !scale.is_right() && self.panes[slot].secondary_scale(scale).is_none() {
            return Err(ChartError::ValueScaleNotFound {
                pane: pane.clone(),
                scale: scale.clone(),
            });
        }
        match base {
            Some(value) => {
                if scale.is_right() {
                    self.panes[slot].scale.try_set_base(value)?;
                    self.panes[slot].base_explicit = true;
                } else if let Some(sec) = self.panes[slot].secondary_scale_mut(scale) {
                    sec.scale.try_set_base(value)?;
                    sec.base_explicit = true;
                }
            }
            None => {
                let mode = if scale.is_right() {
                    self.panes[slot].base_explicit = false;
                    self.panes[slot].scale.mode()
                } else if let Some(sec) = self.panes[slot].secondary_scale_mut(scale) {
                    sec.base_explicit = false;
                    sec.scale.mode()
                } else {
                    ValueScaleMode::Linear
                };
                if matches!(
                    mode,
                    ValueScaleMode::Percentage | ValueScaleMode::IndexedTo100
                ) && let Some(auto_base) = self.first_visible_positive_value(slot, scale)
                    && let Some(target) = self.pane_scale_mut(slot, scale)
                {
                    let _ = target.try_set_base(auto_base);
                }
            }
        }
        if scale.is_right() {
            self.axis_width_sig = None;
        } else if scale.is_left() {
            self.left_axis_width_sig = None;
        }
        Ok(())
    }

    pub(crate) fn try_set_pane_weight(
        &mut self,
        pane: &PaneId,
        weight: f64,
    ) -> Result<(), ChartError> {
        Self::validate_pane(pane)?;
        Self::validate_pane_weight(weight)?;
        let Some(axis) = self.pane_by_id_mut(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        if (axis.weight - weight).abs() > f64::EPSILON {
            axis.weight = weight;
            self.invalidate_axis_width_sigs();
        } else {
            axis.weight = weight;
        }
        let _ = self.refit_auto_panes();
        Ok(())
    }

    pub(crate) fn try_set_pane_value_format(
        &mut self,
        pane: &PaneId,
        format: Option<ValueFormat>,
    ) -> Result<(), ChartError> {
        self.try_set_pane_value_format_for(pane, &ValueScaleId::Right, format)
    }

    pub(crate) fn try_set_pane_value_format_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        format: Option<ValueFormat>,
    ) -> Result<(), ChartError> {
        Self::validate_pane(pane)?;
        PaneAxis::validate_scale_id(scale)?;
        if let Some(ref fmt) = format {
            fmt.validate()?;
        }
        let Some(axis) = self.pane_by_id_mut(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        if scale.is_right() {
            axis.value_format = format;
            self.axis_width_sig = None;
        } else {
            let Some(sec) = axis.secondary_scale_mut(scale) else {
                return Err(ChartError::ValueScaleNotFound {
                    pane: pane.clone(),
                    scale: scale.clone(),
                });
            };
            sec.value_format = format;
            if scale.is_left() {
                self.left_axis_width_sig = None;
            }
        }
        Ok(())
    }
}

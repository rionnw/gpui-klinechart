//! Homogeneous pane layout geometry, hit testing, ordering, scaling mode,
//! formatting, and lifecycle management.

use gpui_kit::{Bounds, Pixels, point, px, size};
use gpui_klinechart_core::ValueScaleMode;

use crate::error::ChartError;
use crate::layout::{
    DEFAULT_SUBPANE_WEIGHT, PANE_SEPARATOR_HIT_RADIUS, PaneRect, pane_index_at_y, pane_rect_at,
    pane_rects, separator_index_at_y,
};
use crate::options::validate_padding;
use crate::pane::{PaneAxis, PaneId};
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
        let (plot_x, plot_y, _, plot_h) = self.plot_area()?;
        let width = f32::from(bounds.size.width) as f64;
        if local.0 < plot_x || local.0 > width {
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
                let _ = self.refit_auto_panes();
            }
        } else {
            let mut axis = PaneAxis::default_auto(pane, weight);
            axis.pinned = true;
            self.panes.push(axis);
            self.rebind_pane_slots();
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
            self.resolve_overlay_pane_slots();
        }
        Ok(())
    }

    pub(crate) fn try_remove_pane(&mut self, pane: &PaneId) -> Result<(), ChartError> {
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
        self.panes.remove(slot);
        if self.panes.len() == 1 {
            self.panes[0].weight = 1.0;
        }
        self.rebind_pane_slots();
        self.resolve_overlay_pane_slots();
        let _ = self.refit_auto_panes();
        Ok(())
    }

    pub(crate) fn try_set_pane_range(
        &mut self,
        pane: &PaneId,
        min: f64,
        max: f64,
    ) -> Result<(), ChartError> {
        let Some(axis) = self.pane_by_id_mut(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        axis.scale.try_set_range(min, max)?;
        axis.auto_scale = false;
        Ok(())
    }

    pub(crate) fn try_set_pane_auto_scale(
        &mut self,
        pane: &PaneId,
        enabled: bool,
    ) -> Result<(), ChartError> {
        let Some(slot) = self.pane_slot(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        self.panes[slot].auto_scale = enabled;
        if enabled {
            let range = self.autoscale_bar_range();
            if !range.is_empty() {
                let _ = self.fit_auto_panes(&range, None);
            }
        }
        Ok(())
    }

    pub(crate) fn try_set_pane_padding(
        &mut self,
        pane: &PaneId,
        padding_fraction: Option<f64>,
    ) -> Result<(), ChartError> {
        if let Some(padding) = padding_fraction {
            validate_padding(padding)?;
        }
        let Some(slot) = self.pane_slot(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        self.panes[slot].padding_fraction = padding_fraction;
        if self.panes[slot].auto_scale {
            let range = self.autoscale_bar_range();
            if !range.is_empty() {
                let padding = self.pane_padding(slot);
                let _ = self.fit_pane_slot(slot, padding);
            }
        }
        Ok(())
    }

    pub(crate) fn try_reset_pane_scale(
        &mut self,
        pane: &PaneId,
        padding_fraction: f64,
    ) -> Result<(), ChartError> {
        validate_padding(padding_fraction)?;
        let Some(slot) = self.pane_slot(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        self.fit_pane_slot(slot, padding_fraction)?;
        self.panes[slot].auto_scale = true;
        self.panes[slot].padding_fraction = Some(padding_fraction);
        Ok(())
    }

    fn first_visible_positive_value(&self, slot: usize) -> Option<f64> {
        let range = self.current_view_range();
        if range.is_empty() {
            return None;
        }
        if slot == self.main_pane_slot {
            if let Some(series) = self.model.main_series() {
                let values = series.values();
                let mut found = None;
                self.model
                    .for_each_source_index_in_view(range, |_, source_index| {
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
                for view_index in range {
                    if let Some(bar) = self.model.view_bar(view_index)
                        && bar.close.is_finite()
                        && bar.close > 0.0
                    {
                        return Some(bar.close);
                    }
                }
                None
            }
        } else {
            for entry in &self.external_series {
                if !entry.visible || entry.pane_slot != slot {
                    continue;
                }
                let values = entry.series.values();
                let index_map = &entry.index_map;
                let mut found = None;
                self.model
                    .for_each_source_index_in_view(range.clone(), |_, source_index| {
                        if found.is_none()
                            && let Some(series_index) =
                                index_map.get(source_index).copied().flatten()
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
    }

    pub(crate) fn try_set_pane_scale_mode(
        &mut self,
        pane: &PaneId,
        mode: ValueScaleMode,
    ) -> Result<(), ChartError> {
        let Some(slot) = self.pane_slot(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        let prev_mode = self.panes[slot].scale.mode();
        let prev_min = self.panes[slot].scale.min();
        let prev_max = self.panes[slot].scale.max();
        let prev_base = self.panes[slot].scale.base();
        let prev_base_explicit = self.panes[slot].base_explicit;
        let auto_scale = self.panes[slot].auto_scale;
        let padding = self.pane_padding(slot);

        let rollback = |axis: &mut PaneAxis| {
            let _ = axis.scale.try_set_mode(prev_mode);
            let _ = axis.scale.try_set_base(prev_base);
            let _ = axis.scale.try_set_range(prev_min, prev_max);
            axis.base_explicit = prev_base_explicit;
        };

        if mode == ValueScaleMode::Logarithmic {
            if self.panes[slot].all_non_negative && self.panes[slot].has_histogram {
                return Err(ChartError::UnsupportedPaneScaleMode { mode });
            }
            let will_refit = auto_scale
                && self.model.view_len() > 0
                && (slot == self.main_pane_slot || {
                    let range = self.current_view_range();
                    !range.is_empty() && self.collect_pane_bounds(slot, &range).0.is_finite()
                });
            if will_refit {
                if prev_min <= 0.0
                    && let Err(err) = self.panes[slot].scale.try_set_range(1.0, 2.0)
                {
                    rollback(&mut self.panes[slot]);
                    return Err(err.into());
                }
                if let Err(err) = self.panes[slot].scale.try_set_mode(mode) {
                    rollback(&mut self.panes[slot]);
                    return Err(err.into());
                }
                if let Err(err) = self.fit_pane_slot(slot, padding) {
                    rollback(&mut self.panes[slot]);
                    return Err(err);
                }
            } else {
                self.panes[slot].scale.try_set_mode(mode)?;
            }
        } else {
            if matches!(
                mode,
                ValueScaleMode::Percentage | ValueScaleMode::IndexedTo100
            ) && !prev_base_explicit
                && let Some(auto_base) = self.first_visible_positive_value(slot)
                && let Err(err) = self.panes[slot].scale.try_set_base(auto_base)
            {
                rollback(&mut self.panes[slot]);
                return Err(err.into());
            }
            if let Err(err) = self.panes[slot].scale.try_set_mode(mode) {
                rollback(&mut self.panes[slot]);
                return Err(err.into());
            }
            if auto_scale
                && self.model.view_len() > 0
                && let Err(err) = self.fit_pane_slot(slot, padding)
            {
                rollback(&mut self.panes[slot]);
                return Err(err);
            }
        }
        Ok(())
    }

    pub(crate) fn sync_auto_scale_bases(&mut self) -> bool {
        let mut changed = false;
        for slot in 0..self.panes.len() {
            let mode = self.panes[slot].scale.mode();
            if !matches!(
                mode,
                ValueScaleMode::Percentage | ValueScaleMode::IndexedTo100
            ) || self.panes[slot].base_explicit
            {
                continue;
            }
            if let Some(auto_base) = self.first_visible_positive_value(slot) {
                let prev = self.panes[slot].scale.base();
                if (auto_base - prev).abs() > 1e-12
                    && self.panes[slot].scale.try_set_base(auto_base).is_ok()
                {
                    self.axis_width_sig = None;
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
        let Some(axis) = self.pane_by_id_mut(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        if axis.scale.is_inverted() == inverted {
            return Ok(false);
        }
        axis.scale.set_inverted(inverted);
        self.axis_width_sig = None;
        let _ = self.refit_auto_panes();
        Ok(true)
    }

    pub(crate) fn try_set_pane_scale_base(
        &mut self,
        pane: &PaneId,
        base: Option<f64>,
    ) -> Result<(), ChartError> {
        let Some(slot) = self.pane_slot(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        match base {
            Some(value) => {
                self.panes[slot].scale.try_set_base(value)?;
                self.panes[slot].base_explicit = true;
            }
            None => {
                self.panes[slot].base_explicit = false;
                let mode = self.panes[slot].scale.mode();
                if matches!(
                    mode,
                    ValueScaleMode::Percentage | ValueScaleMode::IndexedTo100
                ) && let Some(auto_base) = self.first_visible_positive_value(slot)
                {
                    let _ = self.panes[slot].scale.try_set_base(auto_base);
                }
            }
        }
        self.axis_width_sig = None;
        Ok(())
    }

    pub(crate) fn try_set_pane_weight(
        &mut self,
        pane: &PaneId,
        weight: f64,
    ) -> Result<(), ChartError> {
        Self::validate_pane_weight(weight)?;
        let Some(axis) = self.pane_by_id_mut(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        axis.weight = weight;
        let _ = self.refit_auto_panes();
        Ok(())
    }

    pub(crate) fn try_set_pane_value_format(
        &mut self,
        pane: &PaneId,
        format: Option<ValueFormat>,
    ) -> Result<(), ChartError> {
        Self::validate_pane(pane)?;
        if let Some(ref fmt) = format {
            fmt.validate()?;
        }
        let Some(axis) = self.pane_by_id_mut(pane) else {
            return Err(ChartError::PaneNotFound { pane: pane.clone() });
        };
        axis.value_format = format;
        self.axis_width_sig = None;
        Ok(())
    }
}

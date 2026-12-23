//! Homogeneous pane, vertical-scale, external-series, and primitive methods on [`KLineChart`].

use gpui_kit::{Bounds, Context, Pixels};
use gpui_klinechart_core::{LastUpdate, ValueScale, ValueScaleMode, ValueSeries};

use crate::error::ChartError;
use crate::pane::{PaneId, SeriesId, ValueScaleId};
use crate::primitive::{Primitive, PrimitiveId};
use crate::style::{Color, SeriesAppearance, SeriesStyle, ValueFormat};

use super::KLineChart;

/// Panes & vertical scales.
impl KLineChart {
    /// Total number of panes currently present (including [`PaneId::Main`]).
    #[must_use]
    pub fn pane_count(&self) -> usize {
        self.state.borrow().pane_count()
    }

    /// Stable identifiers of all panes in visual top-to-bottom order.
    #[must_use]
    pub fn pane_ids(&self) -> Vec<PaneId> {
        self.state.borrow().pane_ids()
    }

    /// Window plot bounds for every pane in visual top-to-bottom order, or
    /// `None` before layout.
    #[must_use]
    pub fn pane_rects(&self) -> Option<Vec<(PaneId, Bounds<Pixels>)>> {
        self.state.borrow().pane_rects_window()
    }

    /// Current visible vertical range `(min, max)` for `pane`.
    #[must_use]
    pub fn pane_scale_range(&self, pane: &PaneId) -> Option<(f64, f64)> {
        self.state.borrow().pane_scale_range(pane)
    }

    /// Current vertical scale mode for `pane`, or `None` when absent.
    #[must_use]
    pub fn pane_scale_mode(&self, pane: &PaneId) -> Option<ValueScaleMode> {
        self.state.borrow().pane_scale_mode(pane)
    }

    /// Returns a snapshot clone of the [`ValueScale`] registered under `scale`
    /// on `pane`, or `None` when the pane or scale is unregistered.
    #[must_use]
    pub fn pane_scale_for(&self, pane: &PaneId, scale: &ValueScaleId) -> Option<ValueScale> {
        self.state.borrow().pane_scale_for(pane, scale).cloned()
    }

    /// Ensures `scale` exists on `pane` and pins it so `sync_panes` retains it
    /// even when zero external series reference it.
    ///
    /// Calling with [`ValueScaleId::Right`] succeeds cleanly as a no-op when
    /// `pane` exists.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// or [`ChartError::PaneNotFound`].
    pub fn try_ensure_pane_scale(
        &mut self,
        pane: &PaneId,
        scale: ValueScaleId,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_ensure_pane_scale(pane, scale))
    }

    /// Removes a secondary (`Left` or `Overlay`) scale from `pane`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// [`ChartError::CannotRemoveRightScale`], [`ChartError::PaneNotFound`],
    /// [`ChartError::ValueScaleNotFound`], or [`ChartError::ValueScaleInUse`].
    pub fn try_remove_pane_scale(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_remove_pane_scale(pane, scale))
    }

    /// Enables or disables mirroring `pane`'s [`ValueScaleId::Left`] raw
    /// `(min, max)` bounds and `auto_scale` state to its primary
    /// [`ValueScaleId::Right`] scale.
    ///
    /// When `true`, ensures and pins `Left`, copies `Right`'s raw `(min, max)`
    /// and `auto_scale` state, and preserves `Left`'s own `ValueScaleMode`,
    /// `base`, `inverted`, and `value_format`. Dragging, wheeling, panning, or
    /// resetting either axis updates both symmetrically. When `false`, clears
    /// mirroring and leaves `Left` pinned independently.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::PaneNotFound`], or
    /// [`ChartError::ValueScale`] when `Left` cannot accept `Right`'s bounds
    /// (for example a `Logarithmic` left scale with non-positive right bounds).
    pub fn try_set_pane_left_scale_mirrored(
        &mut self,
        pane: &PaneId,
        mirrored: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_left_scale_mirrored(pane, mirrored)
        })
    }

    /// Returns `true` when `pane`'s [`ValueScaleId::Left`] scale is currently
    /// mirrored to its primary [`ValueScaleId::Right`] scale.
    #[must_use]
    pub fn is_pane_left_scale_mirrored(&self, pane: &PaneId) -> bool {
        self.state.borrow().is_pane_left_scale_mirrored(pane)
    }

    /// Switches the vertical scale mode of `scale` on `pane` while preserving
    /// raw bounds.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// [`ChartError::PaneNotFound`], [`ChartError::ValueScaleNotFound`],
    /// [`ChartError::UnsupportedPaneScaleMode`], or [`ChartError::ValueScale`].
    pub fn try_set_pane_scale_mode_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        mode: ValueScaleMode,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_scale_mode_for(pane, scale, mode)
        })
    }

    /// Inverts or restores `scale` on `pane` and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// [`ChartError::PaneNotFound`], or [`ChartError::ValueScaleNotFound`].
    pub fn try_set_pane_scale_inverted_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        inverted: bool,
        cx: &mut Context<Self>,
    ) -> Result<bool, ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_scale_inverted_for(pane, scale, inverted)
        })
    }

    /// Sets or clears the explicit [`ValueFormat`] for `scale` on `pane` and
    /// repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// [`ChartError::PaneNotFound`], [`ChartError::ValueScaleNotFound`], or
    /// [`ChartError::Style`].
    pub fn try_set_pane_value_format_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        format: Option<ValueFormat>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_value_format_for(pane, scale, format)
        })
    }

    /// Sets or clears the vertical auto-scale padding fraction for `scale` on
    /// `pane`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// [`ChartError::Model`], [`ChartError::PaneNotFound`], or
    /// [`ChartError::ValueScaleNotFound`].
    pub fn try_set_pane_scale_padding_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        padding: Option<f64>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_scale_padding_for(pane, scale, padding)
        })
    }

    /// Sets an explicit vertical range on `scale` of `pane` and disables
    /// auto-scaling for that scale.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// [`ChartError::PaneNotFound`], [`ChartError::ValueScaleNotFound`], or
    /// [`ChartError::ValueScale`].
    pub fn try_set_pane_scale_range_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        min: f64,
        max: f64,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_scale_range_for(pane, scale, min, max)
        })
    }

    /// Switches the vertical scale mode of `pane` while preserving raw bounds.
    ///
    /// If automatic scaling is enabled and the pane has visible data, the range
    /// is refitted in the requested mode; on error the previous mode and range
    /// are preserved atomically.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::PaneNotFound`],
    /// [`ChartError::UnsupportedPaneScaleMode`], or [`ChartError::ValueScale`].
    pub fn try_set_pane_scale_mode(
        &mut self,
        pane: &PaneId,
        mode: ValueScaleMode,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_pane_scale_mode(pane, mode))
    }

    /// Whether automatic vertical scaling is currently active on `pane`, or
    /// `None` when `pane` does not exist.
    #[must_use]
    pub fn is_pane_auto_scale_enabled(&self, pane: &PaneId) -> Option<bool> {
        self.state.borrow().is_pane_auto_scale_enabled(pane)
    }

    /// Enables or disables automatic scaling on `pane`; enabling immediately
    /// refits enabled auto panes to the active visible range.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`] for a blank named pane id or
    /// [`ChartError::PaneNotFound`] when `pane` is not registered.
    pub fn try_set_pane_auto_scale(
        &mut self,
        pane: &PaneId,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_pane_auto_scale(pane, enabled))
    }

    /// Enables or disables automatic scaling on `scale` of `pane`; enabling
    /// immediately refits that scale to its active visible range.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// [`ChartError::PaneNotFound`], or [`ChartError::ValueScaleNotFound`].
    pub fn try_set_pane_auto_scale_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        auto_scale: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_auto_scale_for(pane, scale, auto_scale)
        })
    }

    /// Fits all auto-scaled panes to the visible view bars and repaints.
    ///
    /// Panes with manual scaling enabled are left unchanged so live ticks do
    /// not overwrite user zoom. Use [`KLineChart::try_reset_pane_scale`] to
    /// re-enable automatic fitting on a specific pane.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] for invalid padding or when the main auto-scaled
    /// pane fails to fit (for example empty store or range rejected by scale
    /// mode).
    pub fn try_autoscale_panes(
        &mut self,
        padding_fraction: f64,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        let result = self
            .state
            .borrow_mut()
            .try_autoscale_panes(padding_fraction);
        match result {
            Ok(true) => {
                self.mark_dirty(cx, true);
                Ok(())
            }
            Ok(false) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Sets or clears the per-pane vertical auto-scale padding fraction.
    ///
    /// Pass `None` to revert to the chart's default value padding. When `pane`
    /// has auto-scaling enabled and visible data, its vertical range is
    /// refitted immediately.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`] for a blank named pane id,
    /// [`ChartError::Model`] when `padding_fraction` is non-finite or
    /// negative, or [`ChartError::PaneNotFound`] when `pane` does not exist.
    pub fn try_set_pane_padding(
        &mut self,
        pane: &PaneId,
        padding_fraction: Option<f64>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_padding(pane, padding_fraction)
        })
    }

    /// Re-enables automatic fitting on `pane`, fits it to the visible view
    /// bars, and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::PaneNotFound`],
    /// [`ChartError::InvalidOption`], or [`ChartError::ValueScale`] /
    /// [`ChartError::Model`] when fitting fails.
    pub fn try_reset_pane_scale(
        &mut self,
        pane: &PaneId,
        padding_fraction: f64,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_reset_pane_scale(pane, padding_fraction)
        })
    }

    /// Re-enables automatic fitting on `scale` of `pane` using that scale's
    /// active padding fraction, fits it to visible view bars, and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// [`ChartError::PaneNotFound`], [`ChartError::ValueScaleNotFound`],
    /// [`ChartError::ValueScale`], or [`ChartError::Model`] when fitting fails.
    pub fn try_reset_pane_scale_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_reset_pane_scale_for(pane, scale))
    }

    /// Returns the active reference base value used by `Percentage` /
    /// `IndexedTo100` modes on `pane`.
    #[must_use]
    pub fn pane_scale_base(&self, pane: &PaneId) -> Option<f64> {
        self.state.borrow().pane_scale_base(pane)
    }

    /// Returns `true` when `pane` uses an explicit caller-provided reference
    /// base instead of tracking the first visible positive value.
    #[must_use]
    pub fn is_pane_scale_base_explicit(&self, pane: &PaneId) -> Option<bool> {
        self.state.borrow().is_pane_scale_base_explicit(pane)
    }

    /// Sets or clears the explicit reference base used by `Percentage` /
    /// `IndexedTo100` modes on `pane`.
    ///
    /// Pass `Some(base)` to lock a fixed reference (for example previous
    /// session close or open price) across panning, zooming, and mode switches.
    /// Pass `None` to revert to automatic anchoring on the first visible
    /// positive value.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::PaneNotFound`], or
    /// [`ChartError::ValueScale`] for a non-finite or non-positive base.
    pub fn try_set_pane_scale_base(
        &mut self,
        pane: &PaneId,
        base: Option<f64>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_pane_scale_base(pane, base))
    }

    /// Sets or clears the explicit reference base used by `Percentage` /
    /// `IndexedTo100` modes on `scale` of `pane`.
    ///
    /// Pass `Some(base)` to lock a fixed reference value, or `None` to revert
    /// to automatic anchoring on the first visible positive value on `scale`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// [`ChartError::PaneNotFound`], [`ChartError::ValueScaleNotFound`], or
    /// [`ChartError::ValueScale`] for a non-finite or non-positive base.
    pub fn try_set_pane_scale_base_for(
        &mut self,
        pane: &PaneId,
        scale: &ValueScaleId,
        base: Option<f64>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_scale_base_for(pane, scale, base)
        })
    }

    /// Returns `true` when `pane`'s vertical axis is inverted (smaller values
    /// at the top).
    #[must_use]
    pub fn is_pane_inverted(&self, pane: &PaneId) -> Option<bool> {
        self.state.borrow().is_pane_inverted(pane)
    }

    /// Inverts or restores `pane`'s vertical value axis and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`] or [`ChartError::PaneNotFound`]
    /// when `pane` does not exist.
    pub fn try_set_pane_inverted(
        &mut self,
        pane: &PaneId,
        inverted: bool,
        cx: &mut Context<Self>,
    ) -> Result<bool, ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_pane_inverted(pane, inverted))
    }

    /// Whether `pane` currently has an explicit [`ValueFormat`] configured.
    #[must_use]
    pub fn has_pane_value_format(&self, pane: &PaneId) -> bool {
        self.state.borrow().has_pane_value_format(pane)
    }

    /// Sets or clears the explicit [`ValueFormat`] (`min_move` and axis label
    /// formatting) for `pane` and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`] for an empty named pane id or
    /// [`ChartError::Style`] when `format` has an invalid `min_move`.
    pub fn try_set_pane_value_format(
        &mut self,
        pane: &PaneId,
        format: Option<ValueFormat>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_pane_value_format(pane, format)
        })
    }

    /// Ensures `pane` exists and pins it so it persists even with zero mounted
    /// series.
    ///
    /// If `pane` already exists, it is marked pinned and its `weight` is
    /// updated while preserving any existing scale range, mode, `auto_scale`,
    /// and `value_format`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`] for an empty named pane id or
    /// [`ChartError::InvalidOption`] for a non-finite/non-positive weight.
    pub fn try_ensure_pane(
        &mut self,
        pane: PaneId,
        weight: f64,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_ensure_pane(pane, weight))
    }

    /// Moves `pane` to visual slot `target_index` (0 = top) while keeping all
    /// series, overlays, axis formats, and scale state attached to it.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::PaneNotFound`] when
    /// `pane` does not exist, or [`ChartError::InvalidPaneIndex`] when
    /// `target_index >= pane_count()`.
    pub fn try_move_pane(
        &mut self,
        pane: &PaneId,
        target_index: usize,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_move_pane(pane, target_index))
    }

    /// Sets an explicit vertical range on `pane` and disables auto-scaling for
    /// that pane (for example fixed `0.0..=100.0` for RSI).
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::PaneNotFound`], or
    /// [`ChartError::ValueScale`].
    pub fn try_set_pane_range(
        &mut self,
        pane: &PaneId,
        min: f64,
        max: f64,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_pane_range(pane, min, max))
    }

    /// Relative height weight of `pane`, or `None` when absent.
    #[must_use]
    pub fn pane_weight(&self, pane: &PaneId) -> Option<f64> {
        self.state.borrow().pane_weight_by_id(pane)
    }

    /// Updates the relative height weight of `pane`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::PaneNotFound`], or
    /// [`ChartError::InvalidOption`].
    pub fn try_set_pane_weight(
        &mut self,
        pane: &PaneId,
        weight: f64,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_pane_weight(pane, weight))
    }

    /// Removes a named `pane` and clears its associated value-format state.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`],
    /// [`ChartError::CannotRemoveMainPane`] for [`PaneId::Main`],
    /// [`ChartError::PaneNotFound`] when absent, [`ChartError::PaneInUse`]
    /// while series are still mounted on it, or
    /// [`ChartError::PaneHasPrimitives`] while pane-scoped primitives are still
    /// attached to it.
    pub fn try_remove_pane(
        &mut self,
        pane: &PaneId,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_remove_pane(pane))
    }
}

/// Overlay series & primitives.
impl KLineChart {
    /// Number of mounted external scalar series.
    #[must_use]
    pub fn series_count(&self) -> usize {
        self.state.borrow().series_count()
    }

    /// Stable identifiers of all mounted external series in registration order.
    #[must_use]
    pub fn series_ids(&self) -> Vec<SeriesId> {
        self.state.borrow().series_ids()
    }

    /// Whether a mounted external series with `id` currently exists.
    #[must_use]
    pub fn has_series(&self, id: SeriesId) -> bool {
        self.state.borrow().has_series(id)
    }

    /// Returns the pane hosting external series `id`, or `None` when absent.
    #[must_use]
    pub fn series_pane(&self, id: SeriesId) -> Option<PaneId> {
        self.state.borrow().series_pane(id)
    }

    /// Returns the vertical value scale bound to external series `id`, or
    /// `None` when absent.
    #[must_use]
    pub fn series_scale(&self, series_id: SeriesId) -> Option<ValueScaleId> {
        self.state.borrow().series_scale(series_id).cloned()
    }

    /// Returns the resolved [`SeriesStyle`] of external series `id`, or `None`
    /// when absent.
    #[must_use]
    pub fn series_style(&self, id: SeriesId) -> Option<SeriesStyle> {
        self.state.borrow().series_style(id)
    }

    /// Returns the optional display title configured on mounted series `id`.
    #[must_use]
    pub fn series_title(&self, id: SeriesId) -> Option<String> {
        self.state.borrow().series_title(id).map(str::to_owned)
    }

    /// Returns whether external series `id` is currently visible, or `None` if
    /// unregistered.
    #[must_use]
    pub fn is_series_visible(&self, id: SeriesId) -> Option<bool> {
        self.state.borrow().is_series_visible(id)
    }

    /// Mounts an external timestamped [`ValueSeries`] onto `pane` with explicit
    /// or theme-bound [`SeriesAppearance`] and repaints.
    ///
    /// Points are aligned to the base bar timeline by exact timestamp match.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`] for an empty named pane id or
    /// [`ChartError::Style`] when `appearance` fails validation (including
    /// negative histogram baselines on [`gpui_klinechart_core::ValueConstraint::NonNegative`]
    /// series).
    pub fn try_add_series(
        &mut self,
        series: ValueSeries,
        pane: PaneId,
        appearance: impl Into<SeriesAppearance>,
        cx: &mut Context<Self>,
    ) -> Result<SeriesId, ChartError> {
        let appearance = appearance.into();
        self.mutate_result(cx, |runtime| {
            runtime.try_add_series(series, pane, appearance)
        })
    }

    /// Mounts an external timestamped [`ValueSeries`] onto `pane` bound to an
    /// explicit vertical `scale` (`Right`, `Left`, or `Overlay`) and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`], [`ChartError::InvalidScaleId`],
    /// or [`ChartError::Style`].
    pub fn try_add_series_on_scale(
        &mut self,
        pane: PaneId,
        scale: ValueScaleId,
        series: ValueSeries,
        appearance: impl Into<SeriesAppearance>,
        cx: &mut Context<Self>,
    ) -> Result<SeriesId, ChartError> {
        let appearance = appearance.into();
        self.mutate_result(cx, |runtime| {
            runtime.try_add_series_on_scale(pane, scale, series, appearance)
        })
    }

    /// Atomically replaces all points of a mounted external series, clears any
    /// previous per-point color overrides, re-aligns timestamps, refits auto
    /// axes, and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] or [`ChartError::Series`].
    pub fn try_replace_series_points(
        &mut self,
        id: SeriesId,
        points: &[(i64, Option<f64>)],
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_replace_series_points(id, points))
    }

    /// Applies an incremental tail update (`try_upsert_last`) on a mounted
    /// external series, updates timestamp alignment, refits its pane when
    /// auto-scaled, and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] or [`ChartError::Series`].
    pub fn try_upsert_series_last(
        &mut self,
        id: SeriesId,
        timestamp: i64,
        value: Option<f64>,
        cx: &mut Context<Self>,
    ) -> Result<LastUpdate, ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_upsert_series_last(id, timestamp, value)
        })
    }

    /// Sets optional per-point color overrides aligned with the external
    /// series's own point indices (pass an empty `Vec` to clear overrides).
    ///
    /// When a point has `Some(color)`, it takes precedence over
    /// `HistogramColorMode` for histogram series.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] when `id` is not registered, or
    /// [`ChartError::IndexOutOfBounds`] when `colors.len()` exceeds the series
    /// length.
    pub fn try_set_series_point_colors(
        &mut self,
        id: SeriesId,
        colors: Vec<Option<Color>>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| {
            runtime.try_set_series_point_colors(id, colors)
        })
    }

    /// Sets or clears one per-point color override on external series `id` in
    /// `O(1)` time without replacing the entire override vector.
    ///
    /// Lazily grows the override buffer only when `color.is_some()` and returns
    /// `Ok(false)` on no-op updates.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] when `id` is not registered, or
    /// [`ChartError::IndexOutOfBounds`] when `series_index` exceeds the series
    /// length.
    pub fn try_set_series_point_color_at(
        &mut self,
        id: SeriesId,
        series_index: usize,
        color: Option<Color>,
        cx: &mut Context<Self>,
    ) -> Result<bool, ChartError> {
        let changed =
            self.state
                .borrow_mut()
                .try_set_series_point_color_at(id, series_index, color)?;
        if changed {
            self.mark_dirty(cx, false);
        }
        Ok(changed)
    }

    /// Clears all per-point color overrides on external series `id` and
    /// repaints only when overrides were present.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] when `id` is not registered.
    pub fn try_clear_series_point_colors(
        &mut self,
        id: SeriesId,
        cx: &mut Context<Self>,
    ) -> Result<bool, ChartError> {
        let changed = self.state.borrow_mut().try_clear_series_point_colors(id)?;
        if changed {
            self.mark_dirty(cx, false);
        }
        Ok(changed)
    }

    /// Updates the drawing appearance (explicit [`crate::SeriesStyle`] or
    /// theme-bound [`SeriesAppearance`]) of a mounted external series and
    /// repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] or [`ChartError::Style`].
    pub fn try_set_series_style(
        &mut self,
        id: SeriesId,
        appearance: impl Into<SeriesAppearance>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        let appearance = appearance.into();
        self.mutate_result(cx, |runtime| runtime.try_set_series_style(id, appearance))
    }

    /// Sets or clears the optional display title for mounted series `id`
    /// (empty/whitespace-only titles normalize to `None`) and repaints only
    /// when the title changed.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] when `id` is not registered.
    pub fn try_set_series_title(
        &mut self,
        id: SeriesId,
        title: Option<String>,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        let changed = self.state.borrow_mut().try_set_series_title(id, title)?;
        if changed {
            self.mark_dirty(cx, false);
        }
        Ok(())
    }

    /// Moves a mounted external series to `pane`, synchronizes panes, refits
    /// auto axes, and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] or [`ChartError::InvalidPaneId`].
    pub fn try_set_series_pane(
        &mut self,
        id: SeriesId,
        pane: PaneId,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_series_pane(id, pane))
    }

    /// Rebinds a mounted external series to a different vertical `scale` within
    /// its current pane, synchronizes secondary scales, refits auto axes, and
    /// repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidScaleId`] or [`ChartError::SeriesNotFound`].
    pub fn try_set_series_scale(
        &mut self,
        series_id: SeriesId,
        scale: ValueScaleId,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_series_scale(series_id, scale))
    }

    /// Shows or hides external series `id` on canvas, legends, magnet snapping,
    /// and autoscale without removing it or losing its style slot.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] when `id` is not registered.
    pub fn try_set_series_visible(
        &mut self,
        id: SeriesId,
        visible: bool,
        cx: &mut Context<Self>,
    ) -> Result<bool, ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_series_visible(id, visible))
    }

    /// Removes a mounted external series by stable [`SeriesId`] and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::SeriesNotFound`] when `id` is not registered.
    pub fn try_remove_series(
        &mut self,
        id: SeriesId,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_remove_series(id))
    }

    /// Removes every mounted external series and repaints.
    pub fn clear_series(&mut self, cx: &mut Context<Self>) {
        if self.state.borrow_mut().clear_series() {
            self.notify_after_change(cx);
        }
    }

    /// Number of mounted custom chart primitives.
    #[must_use]
    pub fn primitive_count(&self) -> usize {
        self.state.borrow().primitive_count()
    }

    /// Stable identifiers of all mounted primitives in registration order.
    #[must_use]
    pub fn primitive_ids(&self) -> Vec<PrimitiveId> {
        self.state.borrow().primitive_ids()
    }

    /// Returns whether primitive `id` is currently visible, or `None` if
    /// unregistered.
    #[must_use]
    pub fn is_primitive_visible(&self, id: PrimitiveId) -> Option<bool> {
        self.state.borrow().is_primitive_visible(id)
    }

    /// Mounts a [`Primitive`] using its [`Primitive::scope`], refits auto
    /// scales if it contributes bounds, and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::InvalidPaneId`] when `scope` names an empty
    /// subpane id.
    pub fn try_add_primitive(
        &mut self,
        primitive: Box<dyn Primitive>,
        cx: &mut Context<Self>,
    ) -> Result<PrimitiveId, ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_add_primitive(primitive))
    }

    /// Removes a mounted [`Primitive`] by stable [`PrimitiveId`] and repaints.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::PrimitiveNotFound`] when `id` is not registered.
    pub fn try_remove_primitive(
        &mut self,
        id: PrimitiveId,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_remove_primitive(id))
    }

    /// Shows or hides primitive `id` across painting, autoscale, and
    /// hit-testing without removing it or losing its Z-order slot.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError::PrimitiveNotFound`] when `id` is not registered.
    pub fn try_set_primitive_visible(
        &mut self,
        id: PrimitiveId,
        visible: bool,
        cx: &mut Context<Self>,
    ) -> Result<bool, ChartError> {
        self.mutate_result(cx, |runtime| runtime.try_set_primitive_visible(id, visible))
    }

    /// Removes every mounted [`Primitive`] and repaints.
    pub fn clear_primitives(&mut self, cx: &mut Context<Self>) {
        if self.state.borrow_mut().clear_primitives() {
            self.notify_after_change(cx);
        }
    }

    /// Notifies the chart that interior-mutable primitives (for example
    /// `Rc<RefCell<T>>`) have changed: refreshes cached `scope()`, `layer()`,
    /// `is_hit_testable()`, and pane-slot bindings on all mounted primitives,
    /// re-runs auto-scale refit on main and auto subpanes, and unconditionally
    /// calls `cx.notify()`.
    ///
    /// Returns `true` if any pane's vertical scale range changed.
    pub fn invalidate_primitives(&mut self, cx: &mut Context<Self>) -> bool {
        let changed = self.state.borrow_mut().invalidate_primitives();
        self.notify_after_change(cx);
        changed
    }
}

//! Thin GPUI adapter mounting [`IndicatorManager`] plots onto
//! [`gpui_klinechart::KLineChart`] via theme-bound [`ValueSeries`] and
//! borrow-safe, dirty-tracked two-phase syncing.

use gpui_kit::Context;
use gpui_klinechart::{
    ChartError, HistogramStyleOverrides, KLineChart, LineStyleOverrides, PaneId, SeriesAppearance,
    SeriesId, ValueFormat,
};
use gpui_klinechart_core::{ValueConstraint, ValueSeries, ValueSeriesError};
use thiserror::Error;

use crate::{Indicator, IndicatorId, IndicatorManager, IndicatorPlotKind, IndicatorUpdate};

/// Errors returned by [`IndicatorOverlayController`] operations.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum IndicatorChartError {
    /// Underlying chart mutation error.
    #[error(transparent)]
    Chart(#[from] ChartError),
    /// The requested indicator identifier is not registered.
    #[error("indicator {indicator_id} is not registered")]
    IndicatorNotFound {
        /// Requested indicator identifier.
        indicator_id: IndicatorId,
    },
    /// The requested plot identifier does not exist on the indicator.
    #[error("indicator {indicator_id} has no plot with id {plot_id}")]
    PlotNotFound {
        /// Owning indicator identifier.
        indicator_id: IndicatorId,
        /// Requested plot identifier.
        plot_id: String,
    },
}

struct PlotBinding {
    indicator_id: IndicatorId,
    plot_id: String,
    series_id: SeriesId,
    constraint: ValueConstraint,
    /// When `Some(pane)`, this binding owns an auto-applied `ValueFormat::volume()`
    /// on the stored subpane and clears it on removal/clear if no other
    /// binding owns it.
    auto_volume_pane: Option<PaneId>,
    /// When `true`, the next `try_sync_into` forces a full `ReplaceAll` even if
    /// `Indicator::sync` returns `Unchanged`.
    dirty: bool,
    /// `(store_generation, store_revision, store_len)` last applied to `chart`.
    last_applied: Option<(u64, u64, usize)>,
}

fn validate_sync_sample(
    timestamp: i64,
    value: Option<f64>,
    constraint: ValueConstraint,
) -> Result<(), ValueSeriesError> {
    if let Some(v) = value {
        if !v.is_finite() {
            return Err(ValueSeriesError::NonFiniteValue {
                timestamp,
                value: v,
            });
        }
        if constraint == ValueConstraint::NonNegative && v < 0.0 {
            return Err(ValueSeriesError::NegativeValue {
                timestamp,
                value: v,
            });
        }
    }
    Ok(())
}

fn validate_sync_op(
    op: &SeriesSyncOp,
    constraint: ValueConstraint,
) -> Result<(), ValueSeriesError> {
    match op {
        SeriesSyncOp::TailUpsert {
            timestamp, value, ..
        } => validate_sync_sample(*timestamp, *value, constraint),
        SeriesSyncOp::ReplaceAll { points, .. } => {
            let mut prev_ts: Option<i64> = None;
            for &(ts, value) in points {
                if let Some(last_timestamp) = prev_ts
                    && ts <= last_timestamp
                {
                    return Err(ValueSeriesError::OutOfOrder {
                        timestamp: ts,
                        last_timestamp,
                    });
                }
                validate_sync_sample(ts, value, constraint)?;
                prev_ts = Some(ts);
            }
            Ok(())
        }
        SeriesSyncOp::Clear { .. } => Ok(()),
    }
}

enum SeriesSyncOp {
    TailUpsert {
        binding_index: usize,
        series_id: SeriesId,
        timestamp: i64,
        value: Option<f64>,
    },
    ReplaceAll {
        binding_index: usize,
        series_id: SeriesId,
        points: Vec<(i64, Option<f64>)>,
    },
    Clear {
        binding_index: usize,
        series_id: SeriesId,
    },
}

/// Thin adapter owning an [`IndicatorManager`] and synchronizing its outputs
/// into mounted [`ValueSeries`] on a [`KLineChart`].
///
/// Mounted series use [`SeriesAppearance::ThemeLine`] /
/// [`SeriesAppearance::ThemeHistogram`], so calling `chart.try_set_style(...)`
/// re-resolves all indicator colors atomically with zero controller callbacks.
///
/// Hosts should call [`Self::try_sync_into`] after any bar mutation on `chart`.
/// The controller owns write access to the `SeriesId`s it creates.
#[derive(Default)]
pub struct IndicatorOverlayController {
    manager: IndicatorManager,
    bindings: Vec<PlotBinding>,
    next_palette_slot: usize,
    sync_updates_scratch: Vec<(IndicatorId, IndicatorUpdate)>,
    sync_ops_scratch: Vec<SeriesSyncOp>,
}

impl IndicatorOverlayController {
    /// Creates an empty indicator controller.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Read-only access to the underlying pure [`IndicatorManager`].
    #[must_use]
    pub fn manager(&self) -> &IndicatorManager {
        &self.manager
    }

    /// Returns the mounted [`SeriesId`] for `(id, plot_id)`, if present.
    #[must_use]
    pub fn series_id(&self, id: IndicatorId, plot_id: &str) -> Option<SeriesId> {
        self.bindings
            .iter()
            .find(|b| b.indicator_id == id && b.plot_id == plot_id)
            .map(|b| b.series_id)
    }

    /// Returns the owning [`IndicatorId`] for a mounted [`SeriesId`], or
    /// `None` if `series_id` is not managed by this controller.
    #[must_use]
    pub fn indicator_id_for_series(&self, series_id: SeriesId) -> Option<IndicatorId> {
        self.bindings
            .iter()
            .find(|b| b.series_id == series_id)
            .map(|b| b.indicator_id)
    }

    /// Returns whether all mounted plots for `id` are currently visible, or
    /// `None` when `id` is not registered or has no live series on `chart`.
    #[must_use]
    pub fn is_indicator_visible(&self, chart: &KLineChart, id: IndicatorId) -> Option<bool> {
        let mut found = false;
        let mut all_visible = true;
        for binding in self.bindings.iter().filter(|b| b.indicator_id == id) {
            let visible = chart.is_series_visible(binding.series_id)?;
            found = true;
            all_visible &= visible;
        }
        found.then_some(all_visible)
    }

    /// Atomically shows or hides every series plot belonging to indicator `id`.
    ///
    /// Pre-checks that `id` is registered and all bound [`SeriesId`]s still
    /// exist on `chart` before mutating inside a single [`KLineChart::batch`].
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorChartError::IndicatorNotFound`] if `id` is unknown,
    /// or [`IndicatorChartError::Chart`] (`SeriesNotFound`) if any bound
    /// series was externally removed.
    pub fn try_set_indicator_visible(
        &mut self,
        chart: &mut KLineChart,
        id: IndicatorId,
        visible: bool,
        cx: &mut Context<KLineChart>,
    ) -> Result<(), IndicatorChartError> {
        if self.manager.get_by_id(id).is_none() {
            return Err(IndicatorChartError::IndicatorNotFound { indicator_id: id });
        }
        let series_ids: Vec<SeriesId> = self
            .bindings
            .iter()
            .filter(|b| b.indicator_id == id)
            .map(|b| b.series_id)
            .collect();
        for &sid in &series_ids {
            if !chart.has_series(sid) {
                return Err(IndicatorChartError::Chart(ChartError::SeriesNotFound {
                    series_id: sid,
                }));
            }
        }
        chart.batch(cx, |chart, cx| {
            for sid in series_ids {
                chart.try_set_series_visible(sid, visible, cx)?;
            }
            Ok(())
        })
    }

    /// Registers `indicator`, mounts each of its plots onto `chart` at `pane`
    /// with theme-bound [`SeriesAppearance`], and runs initial sync.
    ///
    /// - `Line` plots receive strictly monotonic `palette_slot`s (removing an
    ///   earlier indicator never reshuffles colors of remaining indicators).
    /// - `NonNegative` `Histogram` plots receive candle-colored volume styling;
    ///   when `plot.id() == "volume"` on a subpane without an explicit format,
    ///   sets [`ValueFormat::volume`].
    /// - **Atomic rollback**: if mounting any plot fails, already-mounted plots
    ///   and the indicator entry are rolled back cleanly.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorChartError::Chart`] if `pane` or series mounting
    /// fails.
    pub fn try_add_indicator(
        &mut self,
        chart: &mut KLineChart,
        mut indicator: Box<dyn Indicator>,
        pane: PaneId,
        cx: &mut Context<KLineChart>,
    ) -> Result<IndicatorId, IndicatorChartError> {
        let scalar_main = chart.is_main_series_scalar();
        let (store_key, plot_specs): ((u64, u64, usize), Vec<InitialPlotSpec>) = chart
            .with_bar_store(|store| {
                let _ = indicator.sync(store);
                let key = (store.generation(), store.revision(), store.len());
                let timestamps = store.timestamps();
                let specs = indicator
                    .plots()
                    .iter()
                    .map(|plot| {
                        let points = if scalar_main {
                            Vec::new()
                        } else {
                            let len = timestamps.len().min(plot.values().len());
                            timestamps[..len]
                                .iter()
                                .copied()
                                .zip(plot.values()[..len].iter().copied())
                                .collect()
                        };
                        InitialPlotSpec {
                            plot_id: plot.id().to_owned(),
                            title: plot.title().to_owned(),
                            kind: plot.kind(),
                            constraint: plot.value_constraint(),
                            points,
                        }
                    })
                    .collect();
                (key, specs)
            });

        let saved_slot = self.next_palette_slot;
        let mut mounted_ids: Vec<(String, SeriesId, ValueConstraint)> =
            Vec::with_capacity(plot_specs.len());
        let mut volume_subpane_to_format: Option<PaneId> = None;

        let mount_result: Result<(), IndicatorChartError> = chart.batch(cx, |chart, cx| {
            for spec in plot_specs {
                let mut series = ValueSeries::with_constraint(spec.constraint);
                if !spec.points.is_empty()
                    && let Err(err) = series.try_replace_all(&spec.points)
                {
                    rollback_mounted(chart, &mounted_ids, cx);
                    self.next_palette_slot = saved_slot;
                    return Err(IndicatorChartError::Chart(ChartError::Series(err)));
                }
                let appearance = match spec.kind {
                    IndicatorPlotKind::Line => {
                        let slot = self.next_palette_slot;
                        self.next_palette_slot = self.next_palette_slot.wrapping_add(1);
                        SeriesAppearance::ThemeLine {
                            palette_slot: slot,
                            overrides: LineStyleOverrides::default(),
                        }
                    }
                    IndicatorPlotKind::Histogram => {
                        let non_neg = spec.constraint == ValueConstraint::NonNegative;
                        if non_neg
                            && spec.plot_id == "volume"
                            && matches!(pane, PaneId::Named(_))
                            && !chart.has_pane_value_format(&pane)
                        {
                            volume_subpane_to_format = Some(pane.clone());
                        }
                        SeriesAppearance::ThemeHistogram {
                            use_candle_colors: non_neg,
                            overrides: HistogramStyleOverrides::default(),
                        }
                    }
                };
                let series_id = match chart.try_add_series(series, pane.clone(), appearance, cx) {
                    Ok(id) => id,
                    Err(err) => {
                        rollback_mounted(chart, &mounted_ids, cx);
                        self.next_palette_slot = saved_slot;
                        return Err(IndicatorChartError::Chart(err));
                    }
                };
                mounted_ids.push((spec.plot_id, series_id, spec.constraint));
                if let Err(err) = chart.try_set_series_title(series_id, Some(spec.title), cx) {
                    rollback_mounted(chart, &mounted_ids, cx);
                    self.next_palette_slot = saved_slot;
                    return Err(IndicatorChartError::Chart(err));
                }
            }

            if let Some(ref vol_pane) = volume_subpane_to_format
                && let Err(err) =
                    chart.try_set_pane_value_format(vol_pane, Some(ValueFormat::volume()), cx)
            {
                rollback_mounted(chart, &mounted_ids, cx);
                self.next_palette_slot = saved_slot;
                return Err(IndicatorChartError::Chart(err));
            }
            Ok(())
        });
        mount_result?;

        let indicator_id = self.manager.add(indicator);
        for (plot_id, series_id, constraint) in mounted_ids {
            let owns_vol_fmt = if plot_id == "volume" {
                volume_subpane_to_format.clone()
            } else {
                None
            };
            self.bindings.push(PlotBinding {
                indicator_id,
                plot_id,
                series_id,
                constraint,
                auto_volume_pane: owns_vol_fmt,
                dirty: scalar_main,
                last_applied: if scalar_main { None } else { Some(store_key) },
            });
        }
        Ok(indicator_id)
    }

    /// Replaces a registered indicator's calculation engine in-place while
    /// preserving every mounted [`SeriesId`], [`SeriesAppearance`], visibility,
    /// and pane placement.
    ///
    /// Useful when updating indicator parameters (for example changing
    /// `Boll(20, 2.0)` to `Boll(20, 2.5)` or `Sma(20)` to `Sma(50)`) without
    /// breaking downstream `SeriesId` bindings such as `BandFillPrimitive`.
    ///
    /// All existing bound `plot_id`s must be present on `indicator` with
    /// matching [`ValueConstraint`]s and the same plot count; validation runs
    /// atomically before mutating `chart` or controller state.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorChartError::IndicatorNotFound`] when `id` is unknown,
    /// [`IndicatorChartError::PlotNotFound`] when the replacement indicator's
    /// plot schema does not match the existing bindings, or
    /// [`IndicatorChartError::Chart`] if a bound series is missing or point
    /// validation fails.
    pub fn try_replace_indicator(
        &mut self,
        chart: &mut KLineChart,
        id: IndicatorId,
        mut indicator: Box<dyn Indicator>,
        cx: &mut Context<KLineChart>,
    ) -> Result<(), IndicatorChartError> {
        if self.manager.get_by_id(id).is_none() {
            return Err(IndicatorChartError::IndicatorNotFound { indicator_id: id });
        }
        let binding_indices: Vec<usize> = self
            .bindings
            .iter()
            .enumerate()
            .filter_map(|(idx, b)| (b.indicator_id == id).then_some(idx))
            .collect();
        for &bi in &binding_indices {
            let sid = self.bindings[bi].series_id;
            if !chart.has_series(sid) {
                return Err(IndicatorChartError::Chart(ChartError::SeriesNotFound {
                    series_id: sid,
                }));
            }
        }
        if indicator.plots().len() != binding_indices.len() {
            let extra_plot = indicator
                .plots()
                .iter()
                .find(|p| {
                    !binding_indices
                        .iter()
                        .any(|&bi| self.bindings[bi].plot_id == p.id())
                })
                .map(|p| p.id().to_owned())
                .or_else(|| {
                    binding_indices
                        .iter()
                        .find(|&&bi| indicator.plot(&self.bindings[bi].plot_id).is_none())
                        .map(|&bi| self.bindings[bi].plot_id.clone())
                })
                .unwrap_or_default();
            return Err(IndicatorChartError::PlotNotFound {
                indicator_id: id,
                plot_id: extra_plot,
            });
        }
        for &bi in &binding_indices {
            let binding = &self.bindings[bi];
            let Some(plot) = indicator.plot(&binding.plot_id) else {
                return Err(IndicatorChartError::PlotNotFound {
                    indicator_id: id,
                    plot_id: binding.plot_id.clone(),
                });
            };
            if plot.value_constraint() != binding.constraint {
                return Err(IndicatorChartError::PlotNotFound {
                    indicator_id: id,
                    plot_id: binding.plot_id.clone(),
                });
            }
        }

        let scalar_main = chart.is_main_series_scalar();
        struct ReplacementPlotOp {
            binding_index: usize,
            series_id: SeriesId,
            title: String,
            points: Vec<(i64, Option<f64>)>,
        }
        let (store_key, updates) = chart.with_bar_store(|store| {
            let _ = indicator.sync(store);
            let key = (store.generation(), store.revision(), store.len());
            let timestamps = store.timestamps();
            let mut ops = Vec::with_capacity(binding_indices.len());
            for &bi in &binding_indices {
                let binding = &self.bindings[bi];
                let plot = indicator
                    .plot(&binding.plot_id)
                    .expect("plot existence pre-validated");
                let points = if scalar_main {
                    Vec::new()
                } else {
                    let len = timestamps.len().min(plot.values().len());
                    timestamps[..len]
                        .iter()
                        .copied()
                        .zip(plot.values()[..len].iter().copied())
                        .collect()
                };
                ops.push(ReplacementPlotOp {
                    binding_index: bi,
                    series_id: binding.series_id,
                    title: plot.title().to_owned(),
                    points,
                });
            }
            (key, ops)
        });

        // Pre-validate every replacement series payload before mutating chart.
        for op in &updates {
            let constraint = self.bindings[op.binding_index].constraint;
            let mut prev_ts: Option<i64> = None;
            for &(ts, value) in &op.points {
                if let Some(last_timestamp) = prev_ts
                    && ts <= last_timestamp
                {
                    return Err(IndicatorChartError::Chart(ChartError::Series(
                        ValueSeriesError::OutOfOrder {
                            timestamp: ts,
                            last_timestamp,
                        },
                    )));
                }
                validate_sync_sample(ts, value, constraint)
                    .map_err(|e| IndicatorChartError::Chart(ChartError::Series(e)))?;
                prev_ts = Some(ts);
            }
        }

        chart.batch(cx, |chart, cx| {
            for op in &updates {
                chart.try_replace_series_points(op.series_id, &op.points, cx)?;
                chart.try_set_series_title(op.series_id, Some(op.title.clone()), cx)?;
            }
            Ok::<(), ChartError>(())
        })?;

        let _ = self.manager.replace(id, indicator);
        for op in updates {
            self.bindings[op.binding_index].dirty = scalar_main;
            self.bindings[op.binding_index].last_applied =
                if scalar_main { None } else { Some(store_key) };
        }
        Ok(())
    }

    /// Removes `id` and all of its mounted series from `chart`.
    ///
    /// Tolerates [`ChartError::SeriesNotFound`] if the host already removed a
    /// series manually. Clears any auto-applied volume price format owned
    /// exclusively by the removed indicator. Fails without mutating controller
    /// state if `id` is unknown or removing a series fails with another error.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorChartError::IndicatorNotFound`] when `id` is not
    /// registered, or [`IndicatorChartError::Chart`] if removing a series or
    /// clearing the auto-applied format fails.
    pub fn try_remove_indicator(
        &mut self,
        chart: &mut KLineChart,
        id: IndicatorId,
        cx: &mut Context<KLineChart>,
    ) -> Result<(), IndicatorChartError> {
        if self.manager.get_by_id(id).is_none() {
            return Err(IndicatorChartError::IndicatorNotFound { indicator_id: id });
        }
        let to_remove: Vec<SeriesId> = self
            .bindings
            .iter()
            .filter(|b| b.indicator_id == id)
            .map(|b| b.series_id)
            .collect();
        let panes_to_clear: Vec<PaneId> = self
            .bindings
            .iter()
            .filter(|b| b.indicator_id == id)
            .filter_map(|b| b.auto_volume_pane.clone())
            .filter(|pane| {
                !self.bindings.iter().any(|other| {
                    other.indicator_id != id && other.auto_volume_pane.as_ref() == Some(pane)
                })
            })
            .collect();
        chart.batch(cx, |chart, cx| {
            for series_id in to_remove {
                match chart.try_remove_series(series_id, cx) {
                    Ok(()) | Err(ChartError::SeriesNotFound { .. }) => {}
                    Err(err) => return Err(IndicatorChartError::Chart(err)),
                }
            }
            for pane in panes_to_clear {
                match chart.try_set_pane_value_format(&pane, None, cx) {
                    Ok(()) | Err(ChartError::PaneNotFound { .. }) => {}
                    Err(err) => return Err(IndicatorChartError::Chart(err)),
                }
            }
            Ok(())
        })?;
        let _ = self.manager.remove(id);
        self.bindings.retain(|b| b.indicator_id != id);
        Ok(())
    }

    /// Borrow-safe, dirty-tracked, atomic two-phase sync of all managed
    /// indicators into `chart`.
    ///
    /// 1. Checks `chart.is_main_series_scalar()` (not `store.is_empty()`!): in
    ///    pure scalar mode, clears mounted indicator series and marks bindings
    ///    `dirty = true` so switching back to OHLC bars forces full rebuild.
    /// 2. Pre-validates that every bound `SeriesId` still exists in `chart`
    ///    before mutating any series (zero partial mutation on missing series).
    /// 3. **Phase 1** (inside `chart.with_bar_store`): syncs all indicators
    ///    into reusable scratch buffers and builds minimal delta ops (forcing
    ///    `ReplaceAll` for any `dirty` or out-of-date binding even when
    ///    `Indicator::sync` returns `Unchanged`).
    /// 4. **Phase 2** (after releasing `BarStore` borrow): applies ops to
    ///    `chart`; any `OutOfOrder` tail upsert automatically falls back to
    ///    full `ReplaceAll`. On any unexpected failure, marks remaining
    ///    bindings `dirty = true` so the next `try_sync_into` self-heals.
    ///
    /// Returns `Ok(true)` if any mounted series changed.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorChartError::Chart`] if a bound series was removed
    /// externally or a point replacement fails validation.
    pub fn try_sync_into(
        &mut self,
        chart: &mut KLineChart,
        cx: &mut Context<KLineChart>,
    ) -> Result<bool, IndicatorChartError> {
        if self.bindings.is_empty() {
            return Ok(false);
        }

        // Pre-validate every bound SeriesId BEFORE mutating anything.
        if let Some(missing_id) = self
            .bindings
            .iter()
            .find(|b| !chart.has_series(b.series_id))
            .map(|b| b.series_id)
        {
            for b in &mut self.bindings {
                b.dirty = true;
            }
            return Err(IndicatorChartError::Chart(ChartError::SeriesNotFound {
                series_id: missing_id,
            }));
        }

        // Pure scalar main series mode: clear indicator series & mark dirty so
        // switching back to OHLC bar mode always forces full rebuild.
        if chart.is_main_series_scalar() {
            return chart.batch(cx, |chart, cx| {
                let mut changed = false;
                for binding in &mut self.bindings {
                    let needs_clear = binding.last_applied.is_some();
                    if needs_clear {
                        chart.try_replace_series_points(binding.series_id, &[], cx)?;
                        changed = true;
                    }
                    binding.dirty = true;
                    binding.last_applied = None;
                }
                Ok(changed)
            });
        }

        // Phase 1: scoped read-only borrow of BarStore.
        let store_key = chart.with_bar_store(|store| {
            self.manager
                .sync_all_into(store, &mut self.sync_updates_scratch);
            let key = (store.generation(), store.revision(), store.len());
            let timestamps = store.timestamps();
            self.sync_ops_scratch.clear();

            for (binding_index, binding) in self.bindings.iter().enumerate() {
                let update = self
                    .sync_updates_scratch
                    .iter()
                    .find(|(id, _)| *id == binding.indicator_id)
                    .map(|(_, u)| *u)
                    .unwrap_or(IndicatorUpdate::Unchanged);
                let Some(indicator) = self.manager.get_by_id(binding.indicator_id) else {
                    continue;
                };
                let Some(plot) = indicator.plot(&binding.plot_id) else {
                    continue;
                };
                let values = plot.values();
                let len = timestamps.len().min(values.len());
                let force_rebuild = binding.dirty || binding.last_applied != Some(key);

                if len == 0 {
                    if binding
                        .last_applied
                        .is_none_or(|(_, _, prev_len)| prev_len > 0)
                        || binding.dirty
                    {
                        self.sync_ops_scratch.push(SeriesSyncOp::Clear {
                            binding_index,
                            series_id: binding.series_id,
                        });
                    }
                    continue;
                }

                match update {
                    IndicatorUpdate::Unchanged if !force_rebuild => {}
                    IndicatorUpdate::UpdatedLast | IndicatorUpdate::Appended
                        if !binding.dirty
                            && binding.last_applied.is_some_and(|(g, prev_rev, prev_len)| {
                                g == store.generation()
                                    && match update {
                                        IndicatorUpdate::UpdatedLast => prev_len == len,
                                        IndicatorUpdate::Appended => {
                                            prev_len + 1 == len
                                                && prev_rev.wrapping_add(1) == store.revision()
                                        }
                                        _ => false,
                                    }
                            }) =>
                    {
                        self.sync_ops_scratch.push(SeriesSyncOp::TailUpsert {
                            binding_index,
                            series_id: binding.series_id,
                            timestamp: timestamps[len - 1],
                            value: values[len - 1],
                        });
                    }
                    _ => {
                        let points: Vec<(i64, Option<f64>)> = timestamps[..len]
                            .iter()
                            .copied()
                            .zip(values[..len].iter().copied())
                            .collect();
                        self.sync_ops_scratch.push(SeriesSyncOp::ReplaceAll {
                            binding_index,
                            series_id: binding.series_id,
                            points,
                        });
                    }
                }
            }
            key
        });

        if self.sync_ops_scratch.is_empty() {
            return Ok(false);
        }

        // Pre-validate EVERY op before mutating any chart series (atomic Phase 2).
        for op in &self.sync_ops_scratch {
            let binding_index = match op {
                SeriesSyncOp::TailUpsert { binding_index, .. }
                | SeriesSyncOp::ReplaceAll { binding_index, .. }
                | SeriesSyncOp::Clear { binding_index, .. } => *binding_index,
            };
            if let Err(err) = validate_sync_op(op, self.bindings[binding_index].constraint) {
                for binding in &mut self.bindings {
                    binding.dirty = true;
                }
                self.sync_ops_scratch.clear();
                return Err(IndicatorChartError::Chart(ChartError::Series(err)));
            }
        }

        // Phase 2: BarStore borrow is released; apply ops safely to `&mut KLineChart`.
        let mut changed = false;
        let mut ops = std::mem::take(&mut self.sync_ops_scratch);
        let mut error_out: Option<IndicatorChartError> = None;
        chart.batch(cx, |chart, cx| {
            let mut drain = ops.drain(..);
            while let Some(op) = drain.next() {
                let apply_result: Result<usize, (usize, ChartError)> = match op {
                    SeriesSyncOp::TailUpsert {
                        binding_index,
                        series_id,
                        timestamp,
                        value,
                    } => match chart.try_upsert_series_last(series_id, timestamp, value, cx) {
                        Ok(_) => Ok(binding_index),
                        Err(ChartError::Series(ValueSeriesError::OutOfOrder { .. })) => {
                            // Self-heal via full snapshot rebuild for this binding.
                            let points = self.snapshot_binding_points(chart, binding_index);
                            chart
                                .try_replace_series_points(series_id, &points, cx)
                                .map(|()| binding_index)
                                .map_err(|err| (binding_index, err))
                        }
                        Err(err) => Err((binding_index, err)),
                    },
                    SeriesSyncOp::ReplaceAll {
                        binding_index,
                        series_id,
                        points,
                    } => chart
                        .try_replace_series_points(series_id, &points, cx)
                        .map(|()| binding_index)
                        .map_err(|err| (binding_index, err)),
                    SeriesSyncOp::Clear {
                        binding_index,
                        series_id,
                    } => chart
                        .try_replace_series_points(series_id, &[], cx)
                        .map(|()| binding_index)
                        .map_err(|err| (binding_index, err)),
                };
                match apply_result {
                    Ok(binding_index) => {
                        self.bindings[binding_index].dirty = false;
                        self.bindings[binding_index].last_applied = Some(store_key);
                        changed = true;
                    }
                    Err((failed_index, err)) => {
                        self.bindings[failed_index].dirty = true;
                        for remaining in drain {
                            let idx = match remaining {
                                SeriesSyncOp::TailUpsert { binding_index, .. }
                                | SeriesSyncOp::ReplaceAll { binding_index, .. }
                                | SeriesSyncOp::Clear { binding_index, .. } => binding_index,
                            };
                            self.bindings[idx].dirty = true;
                        }
                        error_out = Some(IndicatorChartError::Chart(err));
                        break;
                    }
                }
            }
        });
        ops.clear();
        self.sync_ops_scratch = ops;
        if let Some(err) = error_out {
            return Err(err);
        }
        Ok(changed)
    }

    /// Updates the [`SeriesAppearance`] of one plot of a managed indicator.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorChartError::IndicatorNotFound`],
    /// [`IndicatorChartError::PlotNotFound`], or [`IndicatorChartError::Chart`].
    pub fn try_set_plot_appearance(
        &mut self,
        chart: &mut KLineChart,
        id: IndicatorId,
        plot_id: &str,
        appearance: impl Into<SeriesAppearance>,
        cx: &mut Context<KLineChart>,
    ) -> Result<(), IndicatorChartError> {
        let series_id = self.require_binding_series_id(id, plot_id)?;
        chart.try_set_series_style(series_id, appearance, cx)?;
        Ok(())
    }

    /// Moves one plot of a managed indicator to `pane`.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorChartError::IndicatorNotFound`],
    /// [`IndicatorChartError::PlotNotFound`], or [`IndicatorChartError::Chart`].
    pub fn try_set_plot_pane(
        &mut self,
        chart: &mut KLineChart,
        id: IndicatorId,
        plot_id: &str,
        pane: PaneId,
        cx: &mut Context<KLineChart>,
    ) -> Result<(), IndicatorChartError> {
        let series_id = self.require_binding_series_id(id, plot_id)?;
        chart.try_set_series_pane(series_id, pane, cx)?;
        Ok(())
    }

    /// Best-effort removes all managed indicators and their mounted series from
    /// `chart` (ignoring [`ChartError::SeriesNotFound`]), leaving the controller
    /// empty and consistent.
    pub fn clear(&mut self, chart: &mut KLineChart, cx: &mut Context<KLineChart>) {
        self.manager.clear();
        let bindings = std::mem::take(&mut self.bindings);
        chart.batch(cx, |chart, cx| {
            for binding in bindings {
                let _ = chart.try_remove_series(binding.series_id, cx);
                if let Some(pane) = binding.auto_volume_pane {
                    let _ = chart.try_set_pane_value_format(&pane, None, cx);
                }
            }
        });
        self.sync_updates_scratch.clear();
        self.sync_ops_scratch.clear();
    }

    fn require_binding_series_id(
        &self,
        id: IndicatorId,
        plot_id: &str,
    ) -> Result<SeriesId, IndicatorChartError> {
        if self.manager.get_by_id(id).is_none() {
            return Err(IndicatorChartError::IndicatorNotFound { indicator_id: id });
        }
        self.series_id(id, plot_id)
            .ok_or_else(|| IndicatorChartError::PlotNotFound {
                indicator_id: id,
                plot_id: plot_id.to_owned(),
            })
    }

    fn snapshot_binding_points(
        &self,
        chart: &KLineChart,
        binding_index: usize,
    ) -> Vec<(i64, Option<f64>)> {
        let binding = &self.bindings[binding_index];
        let Some(indicator) = self.manager.get_by_id(binding.indicator_id) else {
            return Vec::new();
        };
        let Some(plot) = indicator.plot(&binding.plot_id) else {
            return Vec::new();
        };
        chart.with_bar_store(|store| {
            let timestamps = store.timestamps();
            let values = plot.values();
            let len = timestamps.len().min(values.len());
            timestamps[..len]
                .iter()
                .copied()
                .zip(values[..len].iter().copied())
                .collect()
        })
    }
}

struct InitialPlotSpec {
    plot_id: String,
    title: String,
    kind: IndicatorPlotKind,
    constraint: ValueConstraint,
    points: Vec<(i64, Option<f64>)>,
}

fn rollback_mounted(
    chart: &mut KLineChart,
    mounted: &[(String, SeriesId, ValueConstraint)],
    cx: &mut Context<KLineChart>,
) {
    for &(_, series_id, _) in mounted.iter().rev() {
        let _ = chart.try_remove_series(series_id, cx);
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, Window, div, px, size,
    };
    use gpui_klinechart::{
        ChartError, ChartStyle, KLineChart, LineStyle, PaneId, SeriesAppearance, SeriesStyle,
    };
    use gpui_klinechart_core::{Bar, ValueSeries};

    use super::{IndicatorChartError, IndicatorOverlayController};
    use crate::{Boll, Indicator, Sma, Volume};

    struct Host {
        chart: Entity<KLineChart>,
    }

    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.chart.clone())
        }
    }

    fn sample_bars(count: usize) -> Vec<Bar> {
        (0..count)
            .map(|i| {
                let close = 100.0 + i as f64;
                Bar::new(
                    i as i64 * 60,
                    close,
                    close + 1.0,
                    close - 1.0,
                    close,
                    1_000.0 + i as f64 * 100.0,
                )
                .unwrap()
            })
            .collect()
    }

    #[gpui_kit::gpui::test]
    fn controller_two_phase_sync_scalar_mode_recovery_and_volume_format(cx: &mut TestAppContext) {
        let bars = sample_bars(20);
        let chart = cx.update(|cx| cx.new(|_| KLineChart::new()));
        let win_chart = chart.clone();
        let handle = cx.open_window(size(px(800.0), px(600.0)), move |_, _| Host {
            chart: win_chart,
        });
        let win: gpui_kit::AnyWindowHandle = handle.into();

        win.update(cx, |_, window, cx| {
            let mut controller = IndicatorOverlayController::new();
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.07, cx).unwrap();

                // Add SMA(3), Boll(5, 2.0), and Volume on dedicated subpane.
                let sma_id = controller
                    .try_add_indicator(chart, Box::new(Sma::new(3).unwrap()), PaneId::Main, cx)
                    .unwrap();
                let boll_id = controller
                    .try_add_indicator(
                        chart,
                        Box::new(Boll::new(5, 2.0).unwrap()),
                        PaneId::Main,
                        cx,
                    )
                    .unwrap();
                let vol_id = controller
                    .try_add_indicator(chart, Box::new(Volume::new()), PaneId::named("vol"), cx)
                    .unwrap();

                assert_eq!(chart.series_count(), 5);
                // Indicator plot titles propagate automatically for legends.
                assert_eq!(
                    chart.series_title(controller.series_id(sma_id, "sma").unwrap()),
                    Some("SMA(3)".to_owned())
                );
                assert_eq!(
                    chart.series_title(controller.series_id(boll_id, "basis").unwrap()),
                    Some("BOLL(5) Basis".to_owned())
                );
                assert_eq!(
                    chart.series_title(controller.series_id(boll_id, "upper").unwrap()),
                    Some("BOLL(5) Upper".to_owned())
                );
                assert_eq!(
                    chart.series_title(controller.series_id(boll_id, "lower").unwrap()),
                    Some("BOLL(5) Lower".to_owned())
                );
                assert_eq!(
                    chart.series_title(controller.series_id(vol_id, "volume").unwrap()),
                    Some("Volume".to_owned())
                );
                // Volume subpane receives explicit ValueFormat::volume().
                assert!(chart.has_pane_value_format(&PaneId::named("vol")));

                // Incremental append + tail update via borrow-safe two-phase sync_into.
                let next_bar = Bar::new(20 * 60, 125.0, 126.0, 124.0, 125.0, 3_500.0).unwrap();
                chart.try_append(next_bar, cx).unwrap();
                assert!(controller.try_sync_into(chart, cx).unwrap());
                assert!(controller.sync_ops_scratch.capacity() > 0);
                assert!(!controller.try_sync_into(chart, cx).unwrap());
                assert!(controller.sync_ops_scratch.capacity() > 0);

                // Live tail update.
                let updated = Bar::new(20 * 60, 125.0, 128.0, 124.0, 127.0, 4_200.0).unwrap();
                chart.try_upsert_last(updated, cx).unwrap();
                assert!(controller.try_sync_into(chart, cx).unwrap());

                // Theme switching updates all mounted indicator series atomically.
                chart.try_set_style(ChartStyle::light(), cx).unwrap();

                // Switch to pure scalar main series while BarStore is still non-empty!
                let mut scalar = ValueSeries::new();
                scalar
                    .try_replace_all(&[(0, Some(10.0)), (60, Some(12.0))])
                    .unwrap();
                chart
                    .try_set_main_series(scalar, SeriesStyle::Line(LineStyle::default()), 0.05, cx)
                    .unwrap();
                assert!(chart.is_main_series_scalar());
                assert!(controller.try_sync_into(chart, cx).unwrap());
                // Switching back to OHLC bars forces full rebuild via dirty flags.
                chart.try_set_bars(&bars, 0.07, cx).unwrap();
                assert!(controller.try_sync_into(chart, cx).unwrap());

                // Phase-2 pre-check: if host deletes one series externally, sync_into
                // fails atomically with SeriesNotFound without mutating other series.
                let sma_sid = controller.series_id(sma_id, "sma").unwrap();
                chart.try_remove_series(sma_sid, cx).unwrap();
                assert!(matches!(
                    controller.try_sync_into(chart, cx),
                    Err(IndicatorChartError::Chart(ChartError::SeriesNotFound {
                        series_id
                    })) if series_id == sma_sid
                ));

                // Removing SMA tolerates the already-deleted series; remaining indicators heal.
                controller.try_remove_indicator(chart, sma_id, cx).unwrap();
                assert!(controller.try_sync_into(chart, cx).unwrap());

                // Adding a new indicator does not reshuffle colors; rollback on empty pane id.
                assert!(matches!(
                    controller.try_add_indicator(
                        chart,
                        Box::new(Sma::new(5).unwrap()),
                        PaneId::named("   "),
                        cx,
                    ),
                    Err(IndicatorChartError::Chart(ChartError::InvalidPaneId))
                ));
                assert_eq!(chart.series_count(), 4);

                controller.try_remove_indicator(chart, boll_id, cx).unwrap();
                controller.try_remove_indicator(chart, vol_id, cx).unwrap();
                assert!(
                    !chart.has_pane_value_format(&PaneId::named("vol")),
                    "removing auto-formatted Volume indicator must clear its volume price format"
                );
                assert_eq!(chart.series_count(), 0);
                controller.clear(chart, cx);
            });
            window.render_frame(cx);
        })
        .unwrap();
    }

    struct ConditionalFaultyIndicator {
        plots: [crate::IndicatorPlot; 2],
        fault_above_len: usize,
    }

    impl crate::Indicator for ConditionalFaultyIndicator {
        fn name(&self) -> &str {
            "CondFaulty"
        }

        fn plots(&self) -> &[crate::IndicatorPlot] {
            &self.plots
        }

        fn sync(&mut self, store: &gpui_klinechart_core::BarStore) -> crate::IndicatorUpdate {
            let len = store.len();
            let fault = len > self.fault_above_len;
            self.plots[0].values_mut().clear();
            self.plots[1].values_mut().clear();
            for i in 0..len {
                self.plots[0]
                    .values_mut()
                    .push(Some(if fault && i == len - 1 {
                        1_000.0
                    } else {
                        10.0 + i as f64
                    }));
                self.plots[1]
                    .values_mut()
                    .push(Some(if fault && i == len - 1 { f64::NAN } else { 5.0 }));
            }
            crate::IndicatorUpdate::Rebuilt
        }
    }

    #[gpui_kit::gpui::test]
    fn controller_sync_into_upsert_then_append_and_atomic_phase2_validation(
        cx: &mut TestAppContext,
    ) {
        let bars = sample_bars(10);
        let chart = cx.update(|cx| cx.new(|_| KLineChart::new()));
        let win_chart = chart.clone();
        let handle = cx.open_window(size(px(800.0), px(600.0)), move |_, _| Host {
            chart: win_chart,
        });
        let win: gpui_kit::AnyWindowHandle = handle.into();

        win.update(cx, |_, window, cx| {
            let mut controller = IndicatorOverlayController::new();
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.07, cx).unwrap();

                let sma_id = controller
                    .try_add_indicator(chart, Box::new(Sma::new(3).unwrap()), PaneId::Main, cx)
                    .unwrap();
                // Mutate tail AND append before a single sync_into (rev +2, len +1).
                let last_ts = bars.last().unwrap().timestamp;
                chart
                    .try_upsert_last(
                        Bar::new(last_ts, 109.0, 125.0, 108.0, 124.0, 2_000.0).unwrap(),
                        cx,
                    )
                    .unwrap();
                chart
                    .try_append(
                        Bar::new(last_ts + 60, 124.0, 126.0, 120.0, 122.0, 2_100.0).unwrap(),
                        cx,
                    )
                    .unwrap();
                assert!(controller.try_sync_into(chart, cx).unwrap());

                let mut fresh_sma = Sma::new(3).unwrap();
                chart.with_bar_store(|store| {
                    fresh_sma.sync(store);
                });
                let sma_vals = controller.manager().get_by_id(sma_id).unwrap().plots()[0].values();
                assert_eq!(sma_vals, fresh_sma.values());

                // Atomic Phase 2 validation: plot 0 emits 1000.0 while plot 1 emits NaN.
                let mut controller2 = IndicatorOverlayController::new();
                let cid = controller2
                    .try_add_indicator(
                        chart,
                        Box::new(ConditionalFaultyIndicator {
                            plots: [
                                crate::IndicatorPlot::line("good", "Good"),
                                crate::IndicatorPlot::non_negative_histogram("bad", "Bad"),
                            ],
                            fault_above_len: 11,
                        }),
                        PaneId::named("atom"),
                        cx,
                    )
                    .unwrap();
                let range_before = chart.pane_scale_range(&PaneId::named("atom")).unwrap();
                let applied_before = controller2
                    .bindings
                    .iter()
                    .find(|b| b.indicator_id == cid && b.plot_id == "good")
                    .unwrap()
                    .last_applied;
                chart
                    .try_append(
                        Bar::new(last_ts + 120, 123.0, 125.0, 121.0, 124.0, 2_300.0).unwrap(),
                        cx,
                    )
                    .unwrap();
                assert!(matches!(
                    controller2.try_sync_into(chart, cx),
                    Err(IndicatorChartError::Chart(ChartError::Series(
                        gpui_klinechart_core::ValueSeriesError::NonFiniteValue { .. }
                    )))
                ));
                // First plot was NOT mutated, its last_applied stayed unchanged, and it is marked dirty.
                assert_eq!(
                    chart.pane_scale_range(&PaneId::named("atom")).unwrap(),
                    range_before
                );
                let good_binding = controller2
                    .bindings
                    .iter()
                    .find(|b| b.indicator_id == cid && b.plot_id == "good")
                    .unwrap();
                assert_eq!(good_binding.last_applied, applied_before);
                assert!(good_binding.dirty);
            });
            window.render_frame(cx);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn indicator_controller_mounts_macd_kdj_vwap_and_rebuilds_on_prepend(cx: &mut TestAppContext) {
        use crate::{IndicatorPlotKind, Kdj, Macd, Vwap};
        use gpui_klinechart_core::ValueConstraint;

        struct Host {
            chart: Entity<KLineChart>,
        }
        impl Render for Host {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div().size_full().child(self.chart.clone())
            }
        }

        let start = 1_764_518_400_000_i64;
        let all_bars: Vec<Bar> = (0..60)
            .map(|i| {
                let close = 100.0 + (i as f64 * 0.4).sin() * 3.0 + i as f64 * 0.1;
                Bar::new(
                    start + i * 300_000,
                    close,
                    close + 0.8,
                    close - 0.8,
                    close,
                    200.0 + i as f64 * 10.0,
                )
                .unwrap()
            })
            .collect();

        let chart = cx.update(|cx| cx.new(|_| KLineChart::new()));
        let mut controller = IndicatorOverlayController::new();
        let w_chart = chart.clone();
        let handle = cx.open_window(size(px(900.0), px(600.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = handle.into();
        win.update(cx, |_, window, cx| {
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&all_bars[30..], 0.08, cx).unwrap();
                let vwap_id = controller
                    .try_add_indicator(
                        chart,
                        Box::new(Vwap::try_with_reset_interval(3_600_000).unwrap()),
                        PaneId::Main,
                        cx,
                    )
                    .unwrap();
                let macd_id = controller
                    .try_add_indicator(
                        chart,
                        Box::new(Macd::new(3, 6, 3).unwrap()),
                        PaneId::named("macd"),
                        cx,
                    )
                    .unwrap();
                let kdj_id = controller
                    .try_add_indicator(
                        chart,
                        Box::new(Kdj::new(5, 3, 3).unwrap()),
                        PaneId::named("kdj"),
                        cx,
                    )
                    .unwrap();

                assert!(controller.series_id(vwap_id, "vwap").is_some());
                assert!(controller.series_id(kdj_id, "k").is_some());
                assert!(controller.series_id(kdj_id, "d").is_some());
                assert!(controller.series_id(kdj_id, "j").is_some());

                let hist_sid = controller.series_id(macd_id, "histogram").unwrap();
                let macd_sid = controller.series_id(macd_id, "macd").unwrap();
                let sig_sid = controller.series_id(macd_id, "signal").unwrap();
                assert!(chart.has_series(hist_sid));
                assert!(chart.has_series(macd_sid));
                assert!(chart.has_series(sig_sid));
                assert_eq!(
                    chart.series_title(hist_sid).as_deref(),
                    Some("MACD(3,6,3) Hist")
                );
                assert_eq!(chart.series_title(macd_sid).as_deref(), Some("MACD(3,6)"));
                assert_eq!(chart.series_title(sig_sid).as_deref(), Some("Signal(3)"));
                let macd_ind = controller.manager().get_by_id(macd_id).unwrap();
                assert_eq!(
                    macd_ind.plot("histogram").unwrap().kind(),
                    IndicatorPlotKind::Histogram
                );
                assert_eq!(
                    macd_ind.plot("histogram").unwrap().value_constraint(),
                    ValueConstraint::Any
                );
                assert!(chart.pane_scale_range(&PaneId::named("macd")).is_some());

                // Prepend older half and verify full rebuild succeeds.
                chart.try_prepend_bars(&all_bars[..30], cx).unwrap();
                controller.try_sync_into(chart, cx).unwrap();
                assert_eq!(chart.bar_count(), 60);
                let macd_ind = controller.manager().get_by_id(macd_id).unwrap();
                assert_eq!(macd_ind.plot("histogram").unwrap().values().len(), 60);
                assert!(macd_ind.plot("histogram").unwrap().values()[59].is_some());

                // Indicator visibility toggles all bound plots atomically.
                assert_eq!(controller.is_indicator_visible(chart, macd_id), Some(true));
                controller
                    .try_set_indicator_visible(chart, macd_id, false, cx)
                    .unwrap();
                assert_eq!(controller.is_indicator_visible(chart, macd_id), Some(false));
                assert_eq!(chart.is_series_visible(hist_sid), Some(false));
                assert_eq!(chart.is_series_visible(macd_sid), Some(false));
                assert_eq!(chart.is_series_visible(sig_sid), Some(false));
                controller
                    .try_set_indicator_visible(chart, macd_id, true, cx)
                    .unwrap();
                assert_eq!(controller.is_indicator_visible(chart, macd_id), Some(true));
            });
            window.render_frame(cx);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn five_new_indicators_mount_and_ichimoku_chikou_stays_current_on_live_updates(
        cx: &mut TestAppContext,
    ) {
        use std::cell::RefCell;
        use std::rc::Rc;

        use gpui_kit::App;
        use gpui_klinechart::{Primitive, PrimitivePaintContext, PrimitiveScope, SeriesId};

        use crate::{Cci, Donchian, Ichimoku, Obv, SuperTrend};

        struct ChikouSpy {
            sid: SeriesId,
            snapshot: Rc<RefCell<Vec<Option<f64>>>>,
        }

        impl Primitive for ChikouSpy {
            fn scope(&self) -> PrimitiveScope {
                PrimitiveScope::Pane(PaneId::Main)
            }

            fn paint_plot(
                &self,
                ctx: &PrimitivePaintContext<'_>,
                _window: &mut Window,
                _cx: &mut App,
            ) {
                if let Some(frame) = ctx.pane_series().find(|s| s.id == Some(self.sid)) {
                    *self.snapshot.borrow_mut() = frame.values.to_vec();
                }
            }
        }

        let all_bars: Vec<Bar> = (0..65)
            .map(|i| {
                let c = 100.0 + (i as f64 * 0.25).sin() * 6.0 + i as f64 * 0.2;
                Bar::new(
                    i as i64 * 500,
                    c - 0.3,
                    c + 1.5,
                    c - 1.2,
                    c + 0.4,
                    500.0 + i as f64 * 15.0,
                )
                .unwrap()
            })
            .collect();

        let chikou_seen = Rc::new(RefCell::new(Vec::<Option<f64>>::new()));
        let (chart, mut controller, st_id, ich_id, cci_id, obv_id, dc_id) = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            let mut controller = IndicatorOverlayController::new();
            let spy_buf = chikou_seen.clone();
            let ids = chart.update(cx, |chart, cx| {
                chart.try_set_bars(&all_bars[..60], 0.08, cx).unwrap();
                let st_id = controller
                    .try_add_indicator(
                        chart,
                        Box::new(SuperTrend::new(10, 3.0).unwrap()),
                        PaneId::Main,
                        cx,
                    )
                    .unwrap();
                let ich_id = controller
                    .try_add_indicator(chart, Box::new(Ichimoku::standard()), PaneId::Main, cx)
                    .unwrap();
                let chikou_sid = controller.series_id(ich_id, "chikou").unwrap();
                chart
                    .try_add_primitive(
                        Box::new(ChikouSpy {
                            sid: chikou_sid,
                            snapshot: spy_buf,
                        }),
                        cx,
                    )
                    .unwrap();
                let dc_id = controller
                    .try_add_indicator(
                        chart,
                        Box::new(Donchian::new(20).unwrap()),
                        PaneId::Main,
                        cx,
                    )
                    .unwrap();
                let cci_id = controller
                    .try_add_indicator(
                        chart,
                        Box::new(Cci::new(20).unwrap()),
                        PaneId::named("cci"),
                        cx,
                    )
                    .unwrap();
                let obv_id = controller
                    .try_add_indicator(chart, Box::new(Obv::new()), PaneId::named("obv"), cx)
                    .unwrap();
                (st_id, ich_id, cci_id, obv_id, dc_id)
            });
            (chart, controller, ids.0, ids.1, ids.2, ids.3, ids.4)
        });

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(900.0), px(620.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);

            chart.update(cx, |chart, cx| {
                assert!(controller.series_id(st_id, "up").is_some());
                assert!(controller.series_id(st_id, "down").is_some());
                assert!(controller.series_id(ich_id, "chikou").is_some());
                assert!(controller.series_id(dc_id, "middle").is_some());
                assert!(controller.series_id(cci_id, "cci").is_some());
                assert!(controller.series_id(obv_id, "obv").is_some());

                // Append bar 60 -> chikou at index 60 - 26 = 34 must equal bar 60 close.
                let bar60 = all_bars[60];
                chart.try_upsert_last(bar60, cx).unwrap();
                assert!(controller.try_sync_into(chart, cx).unwrap());
            });
            window.render_frame(cx);
            assert_eq!(chikou_seen.borrow()[34], Some(all_bars[60].close));
            assert_eq!(chikou_seen.borrow()[60], None);

            // Upsert bar 60 with revised close -> chikou at index 34 must update immediately!
            let bar60 = all_bars[60];
            let bar60_revised = Bar::new(
                bar60.timestamp,
                bar60.open,
                bar60.high + 5.0,
                bar60.low,
                bar60.close + 4.5,
                999.0,
            )
            .unwrap();
            chart.update(cx, |chart, cx| {
                chart.try_upsert_last(bar60_revised, cx).unwrap();
                assert!(controller.try_sync_into(chart, cx).unwrap());
            });
            window.render_frame(cx);
            assert_eq!(chikou_seen.borrow()[34], Some(bar60_revised.close));
            assert_eq!(chikou_seen.borrow()[60], None);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn v02_indicators_and_derived_mount_and_sync_in_controller(cx: &mut TestAppContext) {
        use crate::{
            Adx, DerivedIndicator, KeltnerChannel, ParabolicSar, Rsi, SmoothingMethod, StochRsi,
            WilliamsR,
        };

        let all_bars: Vec<Bar> = (0..45)
            .map(|i| {
                let c = 100.0 + (i as f64 * 0.3).sin() * 5.0 + i as f64 * 0.15;
                Bar::new(
                    i as i64 * 60_000,
                    c - 0.2,
                    c + 1.4,
                    c - 1.3,
                    c + 0.3,
                    400.0 + i as f64 * 10.0,
                )
                .unwrap()
            })
            .collect();

        let (chart, mut controller, ids) = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            let mut controller = IndicatorOverlayController::new();
            let ids = chart.update(cx, |chart, cx| {
                chart.try_set_bars(&all_bars[..40], 0.08, cx).unwrap();
                let stoch_id = controller
                    .try_add_indicator(
                        chart,
                        Box::new(StochRsi::try_new(14, 14, 3, 3).unwrap()),
                        PaneId::named("stoch_rsi"),
                        cx,
                    )
                    .unwrap();
                let adx_id = controller
                    .try_add_indicator(
                        chart,
                        Box::new(Adx::try_new(14).unwrap()),
                        PaneId::named("adx"),
                        cx,
                    )
                    .unwrap();
                let psar_id = controller
                    .try_add_indicator(
                        chart,
                        Box::new(ParabolicSar::try_new(0.02, 0.2).unwrap()),
                        PaneId::Main,
                        cx,
                    )
                    .unwrap();
                let kc_id = controller
                    .try_add_indicator(
                        chart,
                        Box::new(KeltnerChannel::try_new(20, 10, 2.0).unwrap()),
                        PaneId::Main,
                        cx,
                    )
                    .unwrap();
                let wr_id = controller
                    .try_add_indicator(
                        chart,
                        Box::new(WilliamsR::try_new(14).unwrap()),
                        PaneId::named("williams_r"),
                        cx,
                    )
                    .unwrap();
                let derived_id = controller
                    .try_add_indicator(
                        chart,
                        Box::new(
                            DerivedIndicator::try_new(
                                Box::new(Rsi::new(14).unwrap()),
                                "rsi",
                                SmoothingMethod::Sma,
                                9,
                            )
                            .unwrap(),
                        ),
                        PaneId::named("rsi"),
                        cx,
                    )
                    .unwrap();
                (stoch_id, adx_id, psar_id, kc_id, wr_id, derived_id)
            });
            (chart, controller, ids)
        });

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(900.0), px(620.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);

            let (stoch_id, adx_id, psar_id, kc_id, wr_id, derived_id) = ids;
            chart.update(cx, |chart, cx| {
                assert!(controller.series_id(stoch_id, "k").is_some());
                assert!(controller.series_id(stoch_id, "d").is_some());
                assert!(controller.series_id(adx_id, "adx").is_some());
                assert!(controller.series_id(adx_id, "plus_di").is_some());
                assert!(controller.series_id(adx_id, "minus_di").is_some());
                assert!(controller.series_id(psar_id, "psar").is_some());
                assert!(controller.series_id(kc_id, "upper").is_some());
                assert!(controller.series_id(kc_id, "middle").is_some());
                assert!(controller.series_id(kc_id, "lower").is_some());
                assert!(controller.series_id(wr_id, "wr").is_some());
                assert!(controller.series_id(derived_id, "smoothed").is_some());

                // Live append and tail revision.
                let bar40 = all_bars[40];
                chart.try_upsert_last(bar40, cx).unwrap();
                assert!(controller.try_sync_into(chart, cx).unwrap());
                assert_eq!(
                    controller
                        .manager()
                        .get_by_id(derived_id)
                        .unwrap()
                        .values()
                        .len(),
                    41
                );
                assert!(controller.manager().get_by_id(derived_id).unwrap().values()[40].is_some());

                let revised = Bar::new(
                    bar40.timestamp,
                    bar40.open,
                    bar40.high + 3.0,
                    bar40.low - 1.0,
                    bar40.close + 2.5,
                    900.0,
                )
                .unwrap();
                chart.try_upsert_last(revised, cx).unwrap();
                assert!(controller.try_sync_into(chart, cx).unwrap());
                assert_eq!(chart.bar_count(), 41);
                for id in [stoch_id, adx_id, psar_id, kc_id, wr_id, derived_id] {
                    assert_eq!(
                        controller.manager().get_by_id(id).unwrap().values().len(),
                        41
                    );
                }
            });
            window.render_frame(cx);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn indicator_id_for_series_maps_all_boll_plots_and_clears_on_remove(cx: &mut TestAppContext) {
        let bars = sample_bars(30);
        let chart = cx.new(|_| KLineChart::new());
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.05, cx).unwrap();
            let mut controller = IndicatorOverlayController::new();
            let boll_id = controller
                .try_add_indicator(
                    chart,
                    Box::new(crate::Boll::new(20, 2.0).unwrap()),
                    PaneId::Main,
                    cx,
                )
                .unwrap();

            let mut external = ValueSeries::new();
            let pts: Vec<(i64, Option<f64>)> =
                bars.iter().map(|b| (b.timestamp, Some(b.close))).collect();
            external.try_replace_all(&pts).unwrap();
            let ext_id = chart
                .try_add_series(external, PaneId::Main, SeriesAppearance::ThemeArea, cx)
                .unwrap();

            let basis_id = controller.series_id(boll_id, "basis").unwrap();
            let upper_id = controller.series_id(boll_id, "upper").unwrap();
            let lower_id = controller.series_id(boll_id, "lower").unwrap();
            assert_eq!(controller.indicator_id_for_series(basis_id), Some(boll_id));
            assert_eq!(controller.indicator_id_for_series(upper_id), Some(boll_id));
            assert_eq!(controller.indicator_id_for_series(lower_id), Some(boll_id));
            assert_eq!(controller.indicator_id_for_series(ext_id), None);

            controller.try_remove_indicator(chart, boll_id, cx).unwrap();
            assert_eq!(controller.indicator_id_for_series(basis_id), None);
            assert_eq!(controller.indicator_id_for_series(upper_id), None);
            assert_eq!(controller.indicator_id_for_series(lower_id), None);
        });
    }

    #[gpui_kit::gpui::test]
    fn controller_try_replace_indicator_preserves_series_ids_style_and_visibility(
        cx: &mut TestAppContext,
    ) {
        let bars = sample_bars(30);
        let chart = cx.update(|cx| cx.new(|_| KLineChart::new()));
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.05, cx).unwrap();
            let mut controller = IndicatorOverlayController::new();
            let boll_id = controller
                .try_add_indicator(
                    chart,
                    Box::new(Boll::try_new(5, 2.0).unwrap()),
                    PaneId::Main,
                    cx,
                )
                .unwrap();

            let basis_sid = controller.series_id(boll_id, Boll::PLOT_BASIS).unwrap();
            let upper_sid = controller.series_id(boll_id, Boll::PLOT_UPPER).unwrap();
            let lower_sid = controller.series_id(boll_id, Boll::PLOT_LOWER).unwrap();

            // Customize appearance and visibility before replacing.
            let mut custom_line = LineStyle::default();
            custom_line.width = 2.5;
            controller
                .try_set_plot_appearance(
                    chart,
                    boll_id,
                    Boll::PLOT_UPPER,
                    SeriesStyle::Line(custom_line),
                    cx,
                )
                .unwrap();
            controller
                .try_set_indicator_visible(chart, boll_id, false, cx)
                .unwrap();

            // Replace in-place with new period & multiplier.
            controller
                .try_replace_indicator(
                    chart,
                    boll_id,
                    Box::new(Boll::try_new(10, 2.5).unwrap()),
                    cx,
                )
                .unwrap();

            // SeriesIds, custom appearance, and visibility must be preserved verbatim.
            assert_eq!(
                controller.series_id(boll_id, Boll::PLOT_BASIS),
                Some(basis_sid)
            );
            assert_eq!(
                controller.series_id(boll_id, Boll::PLOT_UPPER),
                Some(upper_sid)
            );
            assert_eq!(
                controller.series_id(boll_id, Boll::PLOT_LOWER),
                Some(lower_sid)
            );
            assert_eq!(
                chart.series_style(upper_sid),
                Some(SeriesStyle::Line(custom_line))
            );
            assert_eq!(controller.is_indicator_visible(chart, boll_id), Some(false));
            assert_eq!(
                chart.series_title(basis_sid).as_deref(),
                Some("BOLL(10) Basis")
            );
            assert_eq!(
                chart.series_title(upper_sid).as_deref(),
                Some("BOLL(10) Upper")
            );

            // Replacing with an incompatible plot schema fails atomically.
            let err = controller
                .try_replace_indicator(chart, boll_id, Box::new(Sma::try_new(5).unwrap()), cx)
                .unwrap_err();
            assert!(matches!(err, IndicatorChartError::PlotNotFound { .. }));
            assert_eq!(
                chart.series_title(basis_sid).as_deref(),
                Some("BOLL(10) Basis")
            );
        });
    }
}

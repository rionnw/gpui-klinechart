//! `gpui-klinechart-indicators` — pure incremental technical indicators over
//! [`gpui_klinechart_core::BarStore`] plus an optional GPUI chart adapter
//! (`chart` feature).
//!
//! # Invariants
//!
//! - Default features pull **zero** UI/GPUI dependencies — only
//!   `gpui-klinechart-core` and `thiserror`.
//! - [`Indicator`] requires `Send`, so boxed indicators and [`IndicatorManager`]
//!   can run on background compute threads or headless backtesting pipelines.
//! - Enabling the optional `chart` feature adds `IndicatorOverlayController`
//!   for borrow-safe two-phase syncing into `gpui-klinechart`.

#![forbid(unsafe_op_in_unsafe_fn)]
#![cfg_attr(docsrs, feature(doc_cfg))]

mod adx;
mod atr;
mod boll;
mod bridge;
mod cci;
#[cfg(feature = "chart")]
mod chart;
mod derived;
mod donchian;
mod ema;
mod ichimoku;
mod kdj;
mod keltner;
mod macd;
mod obv;
mod psar;
mod rsi;
mod sma;
mod stoch_rsi;
mod supertrend;
mod volume;
mod vwap;
mod williams_r;

#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::fmt;

use gpui_klinechart_core::{BarStore, ValueConstraint};
use thiserror::Error;

pub use adx::Adx;
pub use atr::Atr;
pub use boll::Boll;
pub use bridge::try_sync_plot_to_value_series;
pub use cci::Cci;
#[cfg(feature = "chart")]
pub use chart::{IndicatorChartError, IndicatorOverlayController};
pub use derived::{DerivedIndicator, SmoothingMethod, try_ema_series, try_sma_series};
pub use donchian::Donchian;
pub use ema::Ema;
pub use ichimoku::Ichimoku;
pub use kdj::Kdj;
pub use keltner::KeltnerChannel;
pub use macd::Macd;
pub use obv::Obv;
pub use psar::ParabolicSar;
pub use rsi::Rsi;
pub use sma::Sma;
pub use stoch_rsi::StochRsi;
pub use supertrend::SuperTrend;
pub use volume::Volume;
pub use vwap::{Vwap, VwapSessionBucket};
pub use williams_r::WilliamsR;

/// Errors returned by built-in indicator constructors and derived helpers.
#[derive(Debug, Clone, PartialEq, Error)]
#[non_exhaustive]
pub enum IndicatorError {
    /// Indicator period must be at least 1.
    #[error("indicator period must be at least 1, got {period}")]
    InvalidPeriod {
        /// Rejected period.
        period: usize,
    },
    /// A numeric indicator parameter (for example Bollinger multiplier) must be
    /// finite and positive.
    #[error("indicator parameter {field} must be finite and positive, got {value}")]
    InvalidParameter {
        /// Name of the rejected parameter.
        field: &'static str,
        /// Rejected value.
        value: f64,
    },
    /// Requested source plot identifier does not exist on the indicator.
    #[error("indicator plot {plot_id:?} not found")]
    PlotNotFound {
        /// Missing plot identifier.
        plot_id: String,
    },
}

/// Stable opaque identifier for a registered indicator instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IndicatorId(u64);

impl IndicatorId {
    /// Returns the underlying numeric identifier.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for IndicatorId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Visual kind of one [`IndicatorPlot`] output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndicatorPlotKind {
    /// Connected line plot.
    Line,
    /// Vertical histogram bars around a baseline.
    Histogram,
}

/// One named, index-aligned output series produced by an [`Indicator`].
///
/// `values.len()` always matches [`BarStore::len`] after [`Indicator::sync`];
/// `None` marks warm-up entries. Computation carries no UI color or style data.
#[derive(Debug, Clone, PartialEq)]
pub struct IndicatorPlot {
    id: String,
    title: String,
    kind: IndicatorPlotKind,
    value_constraint: ValueConstraint,
    values: Vec<Option<f64>>,
}

impl IndicatorPlot {
    /// Creates an empty plot with explicit id, title, and kind.
    #[must_use]
    pub fn new(id: impl Into<String>, title: impl Into<String>, kind: IndicatorPlotKind) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            kind,
            value_constraint: ValueConstraint::Any,
            values: Vec::new(),
        }
    }

    /// Creates an empty line plot.
    #[must_use]
    pub fn line(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self::new(id, title, IndicatorPlotKind::Line)
    }

    /// Creates an empty histogram plot.
    #[must_use]
    pub fn histogram(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self::new(id, title, IndicatorPlotKind::Histogram)
    }

    /// Creates an empty histogram plot constrained to non-negative values.
    #[must_use]
    pub fn non_negative_histogram(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self::histogram(id, title).with_value_constraint(ValueConstraint::NonNegative)
    }

    /// Replaces the value constraint used for vertical scaling.
    #[must_use]
    pub fn with_value_constraint(mut self, constraint: ValueConstraint) -> Self {
        self.value_constraint = constraint;
        self
    }

    /// Stable plot identifier.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Human-readable plot title.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Plot drawing kind.
    #[must_use]
    pub fn kind(&self) -> IndicatorPlotKind {
        self.kind
    }

    /// Value constraint used for vertical scaling.
    #[must_use]
    pub fn value_constraint(&self) -> ValueConstraint {
        self.value_constraint
    }

    /// Index-aligned output values.
    #[must_use]
    pub fn values(&self) -> &[Option<f64>] {
        &self.values
    }

    /// Mutable output values for custom indicator implementations.
    pub fn values_mut(&mut self) -> &mut Vec<Option<f64>> {
        &mut self.values
    }
}

/// Outcome of [`Indicator::sync`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndicatorUpdate {
    /// Store revision and output length were unchanged.
    Unchanged,
    /// Only the last output value was recomputed in place.
    UpdatedLast,
    /// One output value was appended at the tail.
    Appended,
    /// Outputs were rebuilt from scratch.
    Rebuilt,
}

/// Common interface implemented by incremental technical indicators.
///
/// Requires `Send` so boxed indicators and [`IndicatorManager`] can execute on
/// background threads.
pub trait Indicator: Send {
    /// Short indicator name, e.g. `"SMA"`, `"EMA"`, `"RSI"`, `"BOLL"`, `"Volume"`.
    fn name(&self) -> &str;

    /// Named output plots; each plot's values align 1:1 with [`BarStore::len`].
    fn plots(&self) -> &[IndicatorPlot];

    /// Convenience accessor for the first plot's values (empty when no plots exist).
    fn values(&self) -> &[Option<f64>] {
        self.plots()
            .first()
            .map(IndicatorPlot::values)
            .unwrap_or(&[])
    }

    /// Looks up a plot by its stable identifier.
    fn plot(&self, id: &str) -> Option<&IndicatorPlot> {
        self.plots().iter().find(|plot| plot.id() == id)
    }

    /// Brings outputs up to date with `store`, choosing O(1)/O(period) tail
    /// updates whenever only the tail changed and full rebuilds otherwise.
    fn sync(&mut self, store: &BarStore) -> IndicatorUpdate;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SyncPlan {
    Unchanged,
    UpdatedLast,
    Appended,
    Rebuilt,
}

fn plan_sync(
    last_store_id: Option<u64>,
    last_revision: Option<u64>,
    last_generation: Option<u64>,
    values_len: usize,
    store: &BarStore,
) -> SyncPlan {
    let store_id = store.id();
    if last_store_id != Some(store_id) {
        return SyncPlan::Rebuilt;
    }
    let len = store.len();
    let revision = store.revision();
    let generation = store.generation();

    if values_len == len && last_revision == Some(revision) && last_generation == Some(generation) {
        return SyncPlan::Unchanged;
    }
    match (last_revision, last_generation) {
        (Some(_), Some(prev_generation))
            if prev_generation == generation && len > 0 && len == values_len =>
        {
            SyncPlan::UpdatedLast
        }
        (Some(prev_revision), Some(prev_generation))
            if prev_generation == generation
                && len == values_len + 1
                && prev_revision.wrapping_add(1) == revision =>
        {
            SyncPlan::Appended
        }
        _ => SyncPlan::Rebuilt,
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SyncState {
    last_store_id: Option<u64>,
    last_revision: Option<u64>,
    last_generation: Option<u64>,
}

impl SyncState {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn plan(&self, store: &BarStore, values_len: usize) -> SyncPlan {
        plan_sync(
            self.last_store_id,
            self.last_revision,
            self.last_generation,
            values_len,
            store,
        )
    }

    pub(crate) fn record(&mut self, store: &BarStore) {
        self.last_store_id = Some(store.id());
        self.last_revision = Some(store.revision());
        self.last_generation = Some(store.generation());
    }

    pub(crate) fn sync(
        &mut self,
        store: &BarStore,
        values_len: usize,
        mut apply: impl FnMut(SyncPlan) -> bool,
    ) -> IndicatorUpdate {
        let plan = self.plan(store, values_len);
        if matches!(plan, SyncPlan::Unchanged) {
            return IndicatorUpdate::Unchanged;
        }
        let update = if apply(plan) {
            match plan {
                SyncPlan::UpdatedLast => IndicatorUpdate::UpdatedLast,
                SyncPlan::Appended => IndicatorUpdate::Appended,
                SyncPlan::Rebuilt | SyncPlan::Unchanged => IndicatorUpdate::Rebuilt,
            }
        } else {
            let _ = apply(SyncPlan::Rebuilt);
            IndicatorUpdate::Rebuilt
        };
        self.record(store);
        update
    }
}

/// Computes rolling window `[i + 1 - period ..= i]` maximum (`is_max = true`)
/// or minimum (`is_max = false`) in `O(N)` time using a monotonic deque.
pub(crate) fn fill_rolling_extrema(
    values: &[f64],
    period: usize,
    is_max: bool,
    deque: &mut VecDeque<usize>,
    out: &mut Vec<f64>,
) {
    debug_assert!(period >= 1, "rolling extrema period must be >= 1");
    deque.clear();
    out.clear();
    out.reserve(values.len());
    for (i, &v) in values.iter().enumerate() {
        while let Some(&back) = deque.back() {
            let dominated = if is_max {
                values[back] <= v
            } else {
                values[back] >= v
            };
            if dominated {
                deque.pop_back();
            } else {
                break;
            }
        }
        deque.push_back(i);
        if let Some(&front) = deque.front()
            && i >= period
            && front <= i - period
        {
            deque.pop_front();
        }
        out.push(values[*deque.front().expect("non-empty monotonic deque")]);
    }
}

/// Scans `[end_index + 1 - period ..= end_index]` in `O(period)` time and
/// returns `(highest_high, lowest_low)`, or `None` when inside warm-up.
pub(crate) fn window_high_low(
    highs: &[f64],
    lows: &[f64],
    end_index: usize,
    period: usize,
) -> Option<(f64, f64)> {
    if end_index + 1 < period || end_index >= highs.len() || end_index >= lows.len() {
        return None;
    }
    let start = end_index + 1 - period;
    let mut hi = f64::NEG_INFINITY;
    let mut lo = f64::INFINITY;
    for i in start..=end_index {
        hi = hi.max(highs[i]);
        lo = lo.min(lows[i]);
    }
    Some((hi, lo))
}

/// Returns the midpoint `(highest_high + lowest_low) * 0.5` over `period` bars
/// ending at `end_index`, or `None` when inside warm-up.
pub(crate) fn window_midpoint(
    highs: &[f64],
    lows: &[f64],
    end_index: usize,
    period: usize,
) -> Option<f64> {
    window_high_low(highs, lows, end_index, period).map(|(hi, lo)| (hi + lo) * 0.5)
}

/// Owns multiple heterogeneous [`Indicator`] instances.
#[derive(Default)]
pub struct IndicatorManager {
    indicators: Vec<ManagedIndicator>,
    next_id: u64,
}

struct ManagedIndicator {
    id: IndicatorId,
    indicator: Box<dyn Indicator>,
}

impl IndicatorManager {
    /// Creates an empty indicator manager.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a boxed indicator and returns its stable identifier.
    pub fn add(&mut self, indicator: Box<dyn Indicator>) -> IndicatorId {
        let mut candidate = self.next_id;
        while self.indicators.iter().any(|entry| entry.id.0 == candidate) {
            candidate = candidate.checked_add(1).unwrap_or(1);
        }
        let id = IndicatorId(candidate);
        self.next_id = candidate.checked_add(1).unwrap_or(1);
        self.indicators.push(ManagedIndicator { id, indicator });
        id
    }

    /// Number of managed indicators.
    #[must_use]
    pub fn len(&self) -> usize {
        self.indicators.len()
    }

    /// Returns `true` when no indicators are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.indicators.is_empty()
    }

    /// Returns the indicator at registration `index`, if present.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&(dyn Indicator + 'static)> {
        self.indicators
            .get(index)
            .map(|entry| entry.indicator.as_ref())
    }

    /// Returns mutable access to the indicator at registration `index`, if present.
    #[must_use]
    pub fn get_mut(&mut self, index: usize) -> Option<&mut (dyn Indicator + 'static)> {
        self.indicators
            .get_mut(index)
            .map(|entry| entry.indicator.as_mut())
    }

    /// Returns the indicator with stable `id`, if present.
    #[must_use]
    pub fn get_by_id(&self, id: IndicatorId) -> Option<&(dyn Indicator + 'static)> {
        self.indicators
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.indicator.as_ref())
    }

    /// Returns mutable access to the indicator with stable `id`, if present.
    #[must_use]
    pub fn get_by_id_mut(&mut self, id: IndicatorId) -> Option<&mut (dyn Indicator + 'static)> {
        self.indicators
            .iter_mut()
            .find(|entry| entry.id == id)
            .map(|entry| entry.indicator.as_mut())
    }

    /// Removes and returns the indicator with stable `id`, if present.
    pub fn remove(&mut self, id: IndicatorId) -> Option<Box<dyn Indicator>> {
        let index = self.indicators.iter().position(|entry| entry.id == id)?;
        Some(self.indicators.remove(index).indicator)
    }

    /// Replaces the indicator stored under `id` in-place while preserving
    /// registration order and returns the previous indicator, or `None` if
    /// `id` is not registered.
    pub fn replace(
        &mut self,
        id: IndicatorId,
        indicator: Box<dyn Indicator>,
    ) -> Option<Box<dyn Indicator>> {
        let entry = self.indicators.iter_mut().find(|entry| entry.id == id)?;
        Some(std::mem::replace(&mut entry.indicator, indicator))
    }

    /// Removes and drops all registered indicators.
    pub fn clear(&mut self) {
        self.indicators.clear();
    }

    /// Iterates over all indicators in registration order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &dyn Indicator> + '_ {
        self.indicators.iter().map(|entry| entry.indicator.as_ref())
    }

    /// Iterates over `(IndicatorId, indicator)` pairs in registration order.
    pub fn iter_with_ids(
        &self,
    ) -> impl ExactSizeIterator<Item = (IndicatorId, &dyn Indicator)> + '_ {
        self.indicators
            .iter()
            .map(|entry| (entry.id, entry.indicator.as_ref()))
    }

    /// Syncs every registered indicator into caller-owned scratch buffer `out`
    /// with zero heap allocation once `out` has sufficient capacity.
    pub fn sync_all_into(
        &mut self,
        store: &BarStore,
        out: &mut Vec<(IndicatorId, IndicatorUpdate)>,
    ) {
        out.clear();
        out.reserve(self.indicators.len());
        for entry in &mut self.indicators {
            let update = entry.indicator.sync(store);
            out.push((entry.id, update));
        }
    }

    /// Brings every registered indicator up to date with `store`, returning the
    /// per-indicator update outcomes in registration order.
    pub fn sync_all(&mut self, store: &BarStore) -> Vec<IndicatorUpdate> {
        self.indicators
            .iter_mut()
            .map(|entry| entry.indicator.sync(store))
            .collect()
    }

    /// Brings every registered indicator up to date with `store`, returning
    /// `(IndicatorId, IndicatorUpdate)` pairs in registration order.
    pub fn sync_all_with_ids(&mut self, store: &BarStore) -> Vec<(IndicatorId, IndicatorUpdate)> {
        let mut out = Vec::with_capacity(self.indicators.len());
        self.sync_all_into(store, &mut out);
        out
    }
}

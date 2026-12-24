use std::collections::VecDeque;

use gpui_klinechart_core::{BarStore, ValueConstraint};

use crate::{
    Indicator, IndicatorError, IndicatorPlot, IndicatorUpdate, SyncPlan, SyncState,
    fill_rolling_extrema, window_high_low,
};

/// Donchian Channels emitting three line plots (`"upper"`, `"middle"`, `"lower"`).
///
/// Uses a shared monotonic deque for `O(N)` full rebuilds and `O(period)` tail
/// updates matching rebuild output bit-for-bit.
#[derive(Debug, Clone)]
pub struct Donchian {
    period: usize,
    plots: [IndicatorPlot; 3],
    deque: VecDeque<usize>,
    hi_buf: Vec<f64>,
    lo_buf: Vec<f64>,
    state: SyncState,
}

impl Donchian {
    /// Lookback channel period in bars.
    #[must_use]
    pub fn period(&self) -> usize {
        self.period
    }

    /// Plot identifier for the Donchian upper band (`"upper"`).
    pub const PLOT_UPPER: &'static str = "upper";
    /// Plot identifier for the Donchian middle band (`"middle"`).
    pub const PLOT_MIDDLE: &'static str = "middle";
    /// Plot identifier for the Donchian lower band (`"lower"`).
    pub const PLOT_LOWER: &'static str = "lower";

    /// Creates a Donchian Channel indicator with `period >= 1`.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] when `period == 0`.
    pub fn try_new(period: usize) -> Result<Self, IndicatorError> {
        Self::new(period)
    }

    /// Creates a Donchian Channel indicator with `period >= 1`.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] when `period == 0`.
    pub fn new(period: usize) -> Result<Self, IndicatorError> {
        if period == 0 {
            return Err(IndicatorError::InvalidPeriod { period });
        }
        Ok(Self {
            period,
            plots: [
                IndicatorPlot::line(Self::PLOT_UPPER, format!("DC({period}) Upper"))
                    .with_value_constraint(ValueConstraint::Any),
                IndicatorPlot::line(Self::PLOT_MIDDLE, format!("DC({period}) Mid"))
                    .with_value_constraint(ValueConstraint::Any),
                IndicatorPlot::line(Self::PLOT_LOWER, format!("DC({period}) Lower"))
                    .with_value_constraint(ValueConstraint::Any),
            ],
            deque: VecDeque::new(),
            hi_buf: Vec::new(),
            lo_buf: Vec::new(),
            state: SyncState::new(),
        })
    }

    fn rebuild(&mut self, highs: &[f64], lows: &[f64]) {
        let len = highs.len().min(lows.len());
        for plot in &mut self.plots {
            plot.values.clear();
            plot.values.reserve(len);
        }
        if len == 0 {
            return;
        }
        fill_rolling_extrema(
            &highs[..len],
            self.period,
            true,
            &mut self.deque,
            &mut self.hi_buf,
        );
        fill_rolling_extrema(
            &lows[..len],
            self.period,
            false,
            &mut self.deque,
            &mut self.lo_buf,
        );
        for i in 0..len {
            if i + 1 < self.period {
                self.plots[0].values.push(None);
                self.plots[1].values.push(None);
                self.plots[2].values.push(None);
            } else {
                let hi = self.hi_buf[i];
                let lo = self.lo_buf[i];
                self.plots[0].values.push(Some(hi));
                self.plots[1].values.push(Some((hi + lo) * 0.5));
                self.plots[2].values.push(Some(lo));
            }
        }
    }

    fn update_last(&mut self, highs: &[f64], lows: &[f64]) -> bool {
        let len = highs.len().min(lows.len());
        let Some(index) = len.checked_sub(1) else {
            return false;
        };
        if self.plots.iter().any(|p| p.values.len() != len) {
            return false;
        }
        if let Some((hi, lo)) = window_high_low(highs, lows, index, self.period) {
            self.plots[0].values[index] = Some(hi);
            self.plots[1].values[index] = Some((hi + lo) * 0.5);
            self.plots[2].values[index] = Some(lo);
        } else {
            self.plots[0].values[index] = None;
            self.plots[1].values[index] = None;
            self.plots[2].values[index] = None;
        }
        true
    }

    fn append_one(&mut self, highs: &[f64], lows: &[f64]) -> bool {
        let len = highs.len().min(lows.len());
        if self.plots.iter().any(|p| p.values.len() + 1 != len) {
            return false;
        }
        let index = len - 1;
        if let Some((hi, lo)) = window_high_low(highs, lows, index, self.period) {
            self.plots[0].values.push(Some(hi));
            self.plots[1].values.push(Some((hi + lo) * 0.5));
            self.plots[2].values.push(Some(lo));
        } else {
            self.plots[0].values.push(None);
            self.plots[1].values.push(None);
            self.plots[2].values.push(None);
        }
        true
    }
}

impl Indicator for Donchian {
    fn name(&self) -> &str {
        "Donchian"
    }

    fn plots(&self) -> &[IndicatorPlot] {
        &self.plots
    }

    fn sync(&mut self, store: &BarStore) -> IndicatorUpdate {
        let highs = store.highs();
        let lows = store.lows();
        let values_len = self.plots[0].values.len();
        let mut state = self.state;
        let update = state.sync(store, values_len, |plan| match plan {
            SyncPlan::UpdatedLast => self.update_last(highs, lows),
            SyncPlan::Appended => self.append_one(highs, lows),
            SyncPlan::Rebuilt | SyncPlan::Unchanged => {
                self.rebuild(highs, lows);
                true
            }
        });
        self.state = state;
        update
    }
}

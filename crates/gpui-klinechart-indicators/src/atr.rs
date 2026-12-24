use gpui_klinechart_core::{BarStore, ValueConstraint};

use crate::{Indicator, IndicatorError, IndicatorPlot, IndicatorUpdate, SyncPlan, SyncState};

/// Average True Range using Wilder's smoothing.
#[derive(Debug, Clone)]
pub struct Atr {
    period: usize,
    plot: IndicatorPlot,
    state: SyncState,
}

impl Atr {
    /// Lookback period in bars.
    #[must_use]
    pub fn period(&self) -> usize {
        self.period
    }

    /// Plot identifier for the ATR line (`"atr"`).
    pub const PLOT_ATR: &'static str = "atr";

    /// Creates an ATR indicator with the given lookback period (must be `>= 1`).
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] when `period == 0`.
    pub fn try_new(period: usize) -> Result<Self, IndicatorError> {
        Self::new(period)
    }

    /// Creates an ATR indicator with the given lookback period (must be `>= 1`).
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
            plot: IndicatorPlot::line(Self::PLOT_ATR, format!("ATR({period})"))
                .with_value_constraint(ValueConstraint::NonNegative),
            state: SyncState::new(),
        })
    }

    pub(crate) fn true_range(highs: &[f64], lows: &[f64], closes: &[f64], index: usize) -> f64 {
        let high = highs[index];
        let low = lows[index];
        if index == 0 {
            return high - low;
        }
        let prev_close = closes[index - 1];
        (high - low)
            .max((high - prev_close).abs())
            .max((low - prev_close).abs())
    }

    fn rebuild(&mut self, store: &BarStore) {
        let highs = store.highs();
        let lows = store.lows();
        let closes = store.closes();
        self.plot.values.clear();
        self.plot.values.reserve(closes.len());
        if closes.len() < self.period {
            self.plot.values.resize(closes.len(), None);
            return;
        }
        let period = self.period;
        let n = period as f64;
        let mut sum = 0.0;
        for i in 0..period {
            sum += Self::true_range(highs, lows, closes, i);
        }
        let first = sum / n;
        self.plot.values.resize(period - 1, None);
        self.plot.values.push(Some(first));
        let mut prev = first;
        for i in period..closes.len() {
            let tr = Self::true_range(highs, lows, closes, i);
            prev = (prev * (n - 1.0) + tr) / n;
            self.plot.values.push(Some(prev));
        }
    }

    fn update_last(&mut self, store: &BarStore) -> bool {
        let highs = store.highs();
        let lows = store.lows();
        let closes = store.closes();
        let Some(index) = closes.len().checked_sub(1) else {
            return false;
        };
        if self.plot.values.len() != closes.len() {
            return false;
        }
        if index + 1 < self.period {
            self.plot.values[index] = None;
            return true;
        }
        let n = self.period as f64;
        if index + 1 == self.period {
            let mut sum = 0.0;
            for i in 0..self.period {
                sum += Self::true_range(highs, lows, closes, i);
            }
            self.plot.values[index] = Some(sum / n);
            return true;
        }
        let Some(prev) = self.plot.values[index - 1] else {
            return false;
        };
        let tr = Self::true_range(highs, lows, closes, index);
        self.plot.values[index] = Some((prev * (n - 1.0) + tr) / n);
        true
    }

    fn append_one(&mut self, store: &BarStore) -> bool {
        let highs = store.highs();
        let lows = store.lows();
        let closes = store.closes();
        if self.plot.values.len() + 1 != closes.len() {
            return false;
        }
        let index = closes.len() - 1;
        if index + 1 < self.period {
            self.plot.values.push(None);
            return true;
        }
        let n = self.period as f64;
        if index + 1 == self.period {
            let mut sum = 0.0;
            for i in 0..self.period {
                sum += Self::true_range(highs, lows, closes, i);
            }
            self.plot.values.push(Some(sum / n));
            return true;
        }
        let Some(prev) = self.plot.values[index - 1] else {
            return false;
        };
        let tr = Self::true_range(highs, lows, closes, index);
        self.plot.values.push(Some((prev * (n - 1.0) + tr) / n));
        true
    }
}

impl Indicator for Atr {
    fn name(&self) -> &str {
        "ATR"
    }

    fn plots(&self) -> &[IndicatorPlot] {
        std::slice::from_ref(&self.plot)
    }

    fn sync(&mut self, store: &BarStore) -> IndicatorUpdate {
        let values_len = self.plot.values.len();
        let mut state = self.state;
        let update = state.sync(store, values_len, |plan| match plan {
            SyncPlan::UpdatedLast => self.update_last(store),
            SyncPlan::Appended => self.append_one(store),
            SyncPlan::Rebuilt | SyncPlan::Unchanged => {
                self.rebuild(store);
                true
            }
        });
        self.state = state;
        update
    }
}

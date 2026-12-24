use gpui_klinechart_core::{BarStore, ValueConstraint};

use crate::{Indicator, IndicatorError, IndicatorPlot, IndicatorUpdate, SyncPlan, SyncState};

const CCI_CONSTANT: f64 = 0.015;

/// Commodity Channel Index oscillator emitting one line plot (`"cci"`).
///
/// Computes typical price `tp = (high + low + close) / 3.0` and evaluates
/// `(tp[i] - sma_tp) / (0.015 * mean_dev)` over `period` bars (`0.0` when
/// `mean_dev == 0.0`). Full rebuild runs in `O(N * period)` time using a
/// reusable typical-price buffer and sliding mean sum; tail updates run in
/// `O(period)` directly from store slices.
#[derive(Debug, Clone)]
pub struct Cci {
    period: usize,
    plot: IndicatorPlot,
    tp_buf: Vec<f64>,
    state: SyncState,
}

impl Cci {
    /// Lookback period in bars.
    #[must_use]
    pub fn period(&self) -> usize {
        self.period
    }

    /// Plot identifier for the CCI line (`"cci"`).
    pub const PLOT_CCI: &'static str = "cci";

    /// Creates a CCI indicator with `period >= 1`.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] when `period == 0`.
    pub fn try_new(period: usize) -> Result<Self, IndicatorError> {
        Self::new(period)
    }

    /// Creates a CCI indicator with `period >= 1`.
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
            plot: IndicatorPlot::line(Self::PLOT_CCI, format!("CCI({period})"))
                .with_value_constraint(ValueConstraint::Any),
            tp_buf: Vec::new(),
            state: SyncState::new(),
        })
    }

    #[inline]
    fn typical_price(highs: &[f64], lows: &[f64], closes: &[f64], index: usize) -> f64 {
        (highs[index] + lows[index] + closes[index]) / 3.0
    }

    fn value_at(&self, highs: &[f64], lows: &[f64], closes: &[f64], index: usize) -> Option<f64> {
        if index + 1 < self.period {
            return None;
        }
        let start = index + 1 - self.period;
        let n = self.period as f64;
        let mut sum = 0.0;
        for i in start..=index {
            sum += Self::typical_price(highs, lows, closes, i);
        }
        let sma_tp = sum / n;
        let mut dev_sum = 0.0;
        for i in start..=index {
            dev_sum += (Self::typical_price(highs, lows, closes, i) - sma_tp).abs();
        }
        let mean_dev = dev_sum / n;
        if mean_dev > 0.0 {
            let tp = Self::typical_price(highs, lows, closes, index);
            Some((tp - sma_tp) / (CCI_CONSTANT * mean_dev))
        } else {
            Some(0.0)
        }
    }

    fn rebuild(&mut self, highs: &[f64], lows: &[f64], closes: &[f64]) {
        let len = closes.len();
        self.plot.values.clear();
        self.plot.values.reserve(len);
        self.tp_buf.clear();
        self.tp_buf.reserve(len);
        for i in 0..len {
            self.tp_buf
                .push(Self::typical_price(highs, lows, closes, i));
        }
        if len < self.period {
            self.plot.values.resize(len, None);
            return;
        }
        let period = self.period;
        let n = period as f64;
        self.plot.values.resize(period - 1, None);
        let mut sum: f64 = self.tp_buf[..period].iter().sum();
        for i in (period - 1)..len {
            if i >= period {
                sum += self.tp_buf[i] - self.tp_buf[i - period];
            }
            let sma_tp = sum / n;
            let start = i + 1 - period;
            let mut dev_sum = 0.0;
            for &tp in &self.tp_buf[start..=i] {
                dev_sum += (tp - sma_tp).abs();
            }
            let mean_dev = dev_sum / n;
            let val = if mean_dev > 0.0 {
                (self.tp_buf[i] - sma_tp) / (CCI_CONSTANT * mean_dev)
            } else {
                0.0
            };
            self.plot.values.push(Some(val));
        }
    }

    fn update_last(&mut self, highs: &[f64], lows: &[f64], closes: &[f64]) -> bool {
        let Some(index) = closes.len().checked_sub(1) else {
            return false;
        };
        if self.plot.values.len() != closes.len() {
            return false;
        }
        self.plot.values[index] = self.value_at(highs, lows, closes, index);
        true
    }

    fn append_one(&mut self, highs: &[f64], lows: &[f64], closes: &[f64]) -> bool {
        if self.plot.values.len() + 1 != closes.len() {
            return false;
        }
        let index = closes.len() - 1;
        self.plot
            .values
            .push(self.value_at(highs, lows, closes, index));
        true
    }
}

impl Indicator for Cci {
    fn name(&self) -> &str {
        "CCI"
    }

    fn plots(&self) -> &[IndicatorPlot] {
        std::slice::from_ref(&self.plot)
    }

    fn sync(&mut self, store: &BarStore) -> IndicatorUpdate {
        let highs = store.highs();
        let lows = store.lows();
        let closes = store.closes();
        let values_len = self.plot.values.len();
        let mut state = self.state;
        let update = state.sync(store, values_len, |plan| match plan {
            SyncPlan::UpdatedLast => self.update_last(highs, lows, closes),
            SyncPlan::Appended => self.append_one(highs, lows, closes),
            SyncPlan::Rebuilt | SyncPlan::Unchanged => {
                self.rebuild(highs, lows, closes);
                true
            }
        });
        self.state = state;
        update
    }
}

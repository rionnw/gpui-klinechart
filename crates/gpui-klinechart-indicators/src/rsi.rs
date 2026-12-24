use gpui_klinechart_core::BarStore;

use crate::{Indicator, IndicatorError, IndicatorPlot, IndicatorUpdate, SyncPlan, SyncState};

/// Relative Strength Index using Wilder's smoothing.
#[derive(Debug, Clone)]
pub struct Rsi {
    period: usize,
    plot: IndicatorPlot,
    last_avg_gain: f64,
    last_avg_loss: f64,
    prev_avg_gain: f64,
    prev_avg_loss: f64,
    state: SyncState,
}

impl Rsi {
    /// Lookback period in bars.
    #[must_use]
    pub fn period(&self) -> usize {
        self.period
    }

    /// Plot identifier for the RSI line (`"rsi"`).
    pub const PLOT_RSI: &'static str = "rsi";

    /// Creates an RSI indicator with the given lookback period (must be `>= 1`).
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] when `period == 0`.
    pub fn try_new(period: usize) -> Result<Self, IndicatorError> {
        Self::new(period)
    }

    /// Creates an RSI indicator with the given lookback period (must be `>= 1`).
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
            plot: IndicatorPlot::line(Self::PLOT_RSI, format!("RSI({period})")),
            last_avg_gain: 0.0,
            last_avg_loss: 0.0,
            prev_avg_gain: 0.0,
            prev_avg_loss: 0.0,
            state: SyncState::new(),
        })
    }

    fn rsi_value(avg_gain: f64, avg_loss: f64) -> f64 {
        if avg_loss == 0.0 {
            if avg_gain == 0.0 { 50.0 } else { 100.0 }
        } else {
            let rs = avg_gain / avg_loss;
            100.0 - 100.0 / (1.0 + rs)
        }
    }

    fn initial_averages(&self, closes: &[f64]) -> (f64, f64) {
        let mut gain = 0.0;
        let mut loss = 0.0;
        for i in 1..=self.period {
            let diff = closes[i] - closes[i - 1];
            if diff >= 0.0 {
                gain += diff;
            } else {
                loss -= diff;
            }
        }
        let n = self.period as f64;
        (gain / n, loss / n)
    }

    fn step(&self, prev_gain: f64, prev_loss: f64, diff: f64) -> (f64, f64) {
        let gain = if diff > 0.0 { diff } else { 0.0 };
        let loss = if diff < 0.0 { -diff } else { 0.0 };
        let n = self.period as f64;
        (
            (prev_gain * (n - 1.0) + gain) / n,
            (prev_loss * (n - 1.0) + loss) / n,
        )
    }

    fn rebuild(&mut self, closes: &[f64]) {
        self.plot.values.clear();
        self.plot.values.reserve(closes.len());
        self.last_avg_gain = 0.0;
        self.last_avg_loss = 0.0;
        self.prev_avg_gain = 0.0;
        self.prev_avg_loss = 0.0;

        if closes.len() <= self.period {
            self.plot.values.resize(closes.len(), None);
            return;
        }
        self.plot.values.resize(self.period, None);

        let (mut gain, mut loss) = self.initial_averages(closes);
        self.last_avg_gain = gain;
        self.last_avg_loss = loss;
        self.plot.values.push(Some(Self::rsi_value(gain, loss)));
        for i in (self.period + 1)..closes.len() {
            let diff = closes[i] - closes[i - 1];
            let (next_gain, next_loss) = self.step(gain, loss, diff);
            gain = next_gain;
            loss = next_loss;
            self.prev_avg_gain = self.last_avg_gain;
            self.prev_avg_loss = self.last_avg_loss;
            self.last_avg_gain = gain;
            self.last_avg_loss = loss;
            self.plot.values.push(Some(Self::rsi_value(gain, loss)));
        }
    }

    fn update_last(&mut self, closes: &[f64]) -> bool {
        let Some(index) = closes.len().checked_sub(1) else {
            return false;
        };
        if self.plot.values.len() != closes.len() {
            return false;
        }
        if index < self.period {
            self.plot.values[index] = None;
            return true;
        }
        if index == self.period {
            let (gain, loss) = self.initial_averages(closes);
            self.prev_avg_gain = 0.0;
            self.prev_avg_loss = 0.0;
            self.last_avg_gain = gain;
            self.last_avg_loss = loss;
            self.plot.values[index] = Some(Self::rsi_value(gain, loss));
            return true;
        }
        let diff = closes[index] - closes[index - 1];
        let (gain, loss) = self.step(self.prev_avg_gain, self.prev_avg_loss, diff);
        self.last_avg_gain = gain;
        self.last_avg_loss = loss;
        self.plot.values[index] = Some(Self::rsi_value(gain, loss));
        true
    }

    fn append_one(&mut self, closes: &[f64]) -> bool {
        if self.plot.values.len() + 1 != closes.len() {
            return false;
        }
        let index = closes.len() - 1;
        if index < self.period {
            self.plot.values.push(None);
            return true;
        }
        if index == self.period {
            let (gain, loss) = self.initial_averages(closes);
            self.prev_avg_gain = 0.0;
            self.prev_avg_loss = 0.0;
            self.last_avg_gain = gain;
            self.last_avg_loss = loss;
            self.plot.values.push(Some(Self::rsi_value(gain, loss)));
            return true;
        }
        let diff = closes[index] - closes[index - 1];
        let (gain, loss) = self.step(self.last_avg_gain, self.last_avg_loss, diff);
        self.prev_avg_gain = self.last_avg_gain;
        self.prev_avg_loss = self.last_avg_loss;
        self.last_avg_gain = gain;
        self.last_avg_loss = loss;
        self.plot.values.push(Some(Self::rsi_value(gain, loss)));
        true
    }
}

impl Indicator for Rsi {
    fn name(&self) -> &str {
        "RSI"
    }

    fn plots(&self) -> &[IndicatorPlot] {
        std::slice::from_ref(&self.plot)
    }

    fn sync(&mut self, store: &BarStore) -> IndicatorUpdate {
        let closes = store.closes();
        let values_len = self.plot.values.len();
        let mut state = self.state;
        let update = state.sync(store, values_len, |plan| match plan {
            SyncPlan::UpdatedLast => self.update_last(closes),
            SyncPlan::Appended => self.append_one(closes),
            SyncPlan::Rebuilt | SyncPlan::Unchanged => {
                self.rebuild(closes);
                true
            }
        });
        self.state = state;
        update
    }
}

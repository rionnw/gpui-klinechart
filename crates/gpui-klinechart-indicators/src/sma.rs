use gpui_klinechart_core::BarStore;

use crate::{Indicator, IndicatorError, IndicatorPlot, IndicatorUpdate, SyncPlan, SyncState};

/// Simple Moving Average over closing prices.
///
/// # Examples
///
/// ```
/// use gpui_klinechart_core::{Bar, BarStore};
/// use gpui_klinechart_indicators::{Indicator, Sma};
///
/// let mut store = BarStore::new();
/// for (i, close) in [1.0, 2.0, 3.0, 4.0, 5.0].into_iter().enumerate() {
///     store
///         .try_append(Bar::new(i as i64, close, close, close, close, 1.0).unwrap())
///         .unwrap();
/// }
/// let mut sma = Sma::new(3).expect("valid period");
/// sma.sync(&store);
/// assert_eq!(sma.values()[2], Some(2.0));
/// ```
#[derive(Debug, Clone)]
pub struct Sma {
    period: usize,
    plot: IndicatorPlot,
    tail_sum: f64,
    last_close: f64,
    updates_since_recompute: usize,
    state: SyncState,
}

impl Sma {
    /// Lookback period in bars.
    #[must_use]
    pub fn period(&self) -> usize {
        self.period
    }

    /// Plot identifier for the SMA line (`"sma"`).
    pub const PLOT_SMA: &'static str = "sma";

    /// Creates an SMA indicator with the given lookback period (must be `>= 1`).
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] when `period == 0`.
    pub fn try_new(period: usize) -> Result<Self, IndicatorError> {
        Self::new(period)
    }

    /// Creates an SMA indicator with the given lookback period (must be `>= 1`).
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
            plot: IndicatorPlot::line(Self::PLOT_SMA, format!("SMA({period})")),
            tail_sum: 0.0,
            last_close: 0.0,
            updates_since_recompute: 0,
            state: SyncState::new(),
        })
    }

    fn rebuild(&mut self, closes: &[f64]) {
        self.plot.values.clear();
        self.plot.values.reserve(closes.len());
        let mut sum = 0.0;
        for (i, &close) in closes.iter().enumerate() {
            sum += close;
            if i >= self.period {
                sum -= closes[i - self.period];
            }
            if i + 1 >= self.period {
                self.plot.values.push(Some(sum / self.period as f64));
            } else {
                self.plot.values.push(None);
            }
        }
        self.tail_sum = sum;
        self.last_close = closes.last().copied().unwrap_or(0.0);
        self.updates_since_recompute = 0;
    }

    fn recompute_interval(&self) -> usize {
        self.period.max(64)
    }

    fn maybe_recompute_tail_sum(&mut self, closes: &[f64], index: usize) {
        self.updates_since_recompute += 1;
        if self.updates_since_recompute >= self.recompute_interval() {
            let start = (index + 1).saturating_sub(self.period);
            self.tail_sum = closes[start..=index].iter().sum();
            self.updates_since_recompute = 0;
        }
    }

    fn update_last(&mut self, closes: &[f64]) -> bool {
        let Some(index) = closes.len().checked_sub(1) else {
            return false;
        };
        if self.plot.values.len() != closes.len() {
            return false;
        }
        let new_close = closes[index];
        self.tail_sum += new_close - self.last_close;
        self.last_close = new_close;
        self.maybe_recompute_tail_sum(closes, index);
        if index + 1 >= self.period {
            self.plot.values[index] = Some(self.tail_sum / self.period as f64);
        } else {
            self.plot.values[index] = None;
        }
        true
    }

    fn append_one(&mut self, closes: &[f64]) -> bool {
        if self.plot.values.len() + 1 != closes.len() {
            return false;
        }
        let index = closes.len() - 1;
        let new_close = closes[index];
        if index >= self.period {
            self.tail_sum += new_close - closes[index - self.period];
        } else {
            self.tail_sum += new_close;
        }
        self.last_close = new_close;
        self.maybe_recompute_tail_sum(closes, index);
        if index + 1 >= self.period {
            self.plot
                .values
                .push(Some(self.tail_sum / self.period as f64));
        } else {
            self.plot.values.push(None);
        }
        true
    }
}

impl Indicator for Sma {
    fn name(&self) -> &str {
        "SMA"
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

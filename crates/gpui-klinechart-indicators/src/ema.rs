use gpui_klinechart_core::BarStore;

use crate::{Indicator, IndicatorError, IndicatorPlot, IndicatorUpdate, SyncPlan, SyncState};

/// Exponential Moving Average over closing prices.
///
/// # Examples
///
/// ```
/// use gpui_klinechart_core::{Bar, BarStore};
/// use gpui_klinechart_indicators::{Ema, Indicator};
///
/// let mut store = BarStore::new();
/// for (i, close) in [10.0, 11.0, 12.0, 20.0, 18.0].into_iter().enumerate() {
///     store
///         .try_append(Bar::new(i as i64, close, close, close, close, 1.0).unwrap())
///         .unwrap();
/// }
/// let mut ema = Ema::new(3).expect("valid period");
/// ema.sync(&store);
/// assert_eq!(ema.values()[2], Some(11.0));
/// assert_eq!(ema.values()[3], Some(15.5));
/// assert_eq!(ema.values()[4], Some(16.75));
/// ```
#[derive(Debug, Clone)]
pub struct Ema {
    period: usize,
    plot: IndicatorPlot,
    state: SyncState,
}

impl Ema {
    /// Lookback period in bars.
    #[must_use]
    pub fn period(&self) -> usize {
        self.period
    }

    /// Plot identifier for the EMA line (`"ema"`).
    pub const PLOT_EMA: &'static str = "ema";

    /// Creates an EMA indicator with the given lookback period (must be `>= 1`).
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] when `period == 0`.
    pub fn try_new(period: usize) -> Result<Self, IndicatorError> {
        Self::new(period)
    }

    /// Creates an EMA indicator with the given lookback period (must be `>= 1`).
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
            plot: IndicatorPlot::line(Self::PLOT_EMA, format!("EMA({period})")),
            state: SyncState::new(),
        })
    }

    fn alpha(&self) -> f64 {
        2.0 / (self.period as f64 + 1.0)
    }

    fn seed(&self, closes: &[f64]) -> f64 {
        let sum: f64 = closes[..self.period].iter().sum();
        sum / self.period as f64
    }

    fn rebuild(&mut self, closes: &[f64]) {
        self.plot.values.clear();
        self.plot.values.reserve(closes.len());
        if closes.len() < self.period {
            self.plot.values.resize(closes.len(), None);
            return;
        }
        self.plot.values.resize(self.period - 1, None);
        let seed = self.seed(closes);
        self.plot.values.push(Some(seed));
        let alpha = self.alpha();
        let mut prev = seed;
        for &close in &closes[self.period..] {
            prev = close.mul_add(alpha, prev * (1.0 - alpha));
            self.plot.values.push(Some(prev));
        }
    }

    fn update_last(&mut self, closes: &[f64]) -> bool {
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
        if index + 1 == self.period {
            self.plot.values[index] = Some(self.seed(closes));
            return true;
        }
        let Some(prev) = self.plot.values[index - 1] else {
            return false;
        };
        let alpha = self.alpha();
        self.plot.values[index] = Some(closes[index].mul_add(alpha, prev * (1.0 - alpha)));
        true
    }

    fn append_one(&mut self, closes: &[f64]) -> bool {
        if self.plot.values.len() + 1 != closes.len() {
            return false;
        }
        let index = closes.len() - 1;
        if index + 1 < self.period {
            self.plot.values.push(None);
            return true;
        }
        if index + 1 == self.period {
            self.plot.values.push(Some(self.seed(closes)));
            return true;
        }
        let Some(prev) = self.plot.values[index - 1] else {
            return false;
        };
        let alpha = self.alpha();
        self.plot
            .values
            .push(Some(closes[index].mul_add(alpha, prev * (1.0 - alpha))));
        true
    }
}

impl Indicator for Ema {
    fn name(&self) -> &str {
        "EMA"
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

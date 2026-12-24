use gpui_klinechart_core::BarStore;

use crate::{Indicator, IndicatorError, IndicatorPlot, IndicatorUpdate, SyncPlan, SyncState};

/// Bollinger Bands over closing prices.
///
/// Emits three line plots with stable ids: `"basis"` (SMA), `"upper"`, and
/// `"lower"` (`basis ± multiplier * population_stdev`).
#[derive(Debug, Clone)]
pub struct Boll {
    period: usize,
    multiplier: f64,
    plots: [IndicatorPlot; 3],
    anchor: f64,
    tail_sum: f64,
    tail_sum_sq: f64,
    last_close: f64,
    state: SyncState,
}

impl Boll {
    /// Lookback period in bars.
    #[must_use]
    pub fn period(&self) -> usize {
        self.period
    }

    /// Standard deviation multiplier.
    #[must_use]
    pub fn multiplier(&self) -> f64 {
        self.multiplier
    }

    /// Plot identifier for the Bollinger middle basis line (`"basis"`).
    pub const PLOT_BASIS: &'static str = "basis";
    /// Plot identifier for the Bollinger upper band (`"upper"`).
    pub const PLOT_UPPER: &'static str = "upper";
    /// Plot identifier for the Bollinger lower band (`"lower"`).
    pub const PLOT_LOWER: &'static str = "lower";

    /// Creates Bollinger Bands with `period >= 1` and finite positive
    /// `multiplier` (commonly `2.0`).
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] or
    /// [`IndicatorError::InvalidParameter`].
    pub fn try_new(period: usize, multiplier: f64) -> Result<Self, IndicatorError> {
        Self::new(period, multiplier)
    }

    /// Creates Bollinger Bands with `period >= 1` and finite positive
    /// `multiplier` (commonly `2.0`).
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] or
    /// [`IndicatorError::InvalidParameter`].
    pub fn new(period: usize, multiplier: f64) -> Result<Self, IndicatorError> {
        if period == 0 {
            return Err(IndicatorError::InvalidPeriod { period });
        }
        if !multiplier.is_finite() || multiplier <= 0.0 {
            return Err(IndicatorError::InvalidParameter {
                field: "multiplier",
                value: multiplier,
            });
        }
        Ok(Self {
            period,
            multiplier,
            plots: [
                IndicatorPlot::line(Self::PLOT_BASIS, format!("BOLL({period}) Basis")),
                IndicatorPlot::line(Self::PLOT_UPPER, format!("BOLL({period}) Upper")),
                IndicatorPlot::line(Self::PLOT_LOWER, format!("BOLL({period}) Lower")),
            ],
            anchor: 0.0,
            tail_sum: 0.0,
            tail_sum_sq: 0.0,
            last_close: 0.0,
            state: SyncState::new(),
        })
    }

    fn band_values(&self) -> (f64, f64, f64) {
        let n = self.period as f64;
        let mean_offset = self.tail_sum / n;
        let basis = self.anchor + mean_offset;
        let variance = (self.tail_sum_sq / n - mean_offset * mean_offset).max(0.0);
        let offset = self.multiplier * variance.sqrt();
        (basis, basis + offset, basis - offset)
    }

    fn push_none(&mut self) {
        for plot in &mut self.plots {
            plot.values.push(None);
        }
    }

    fn push_band(&mut self) {
        let (basis, upper, lower) = self.band_values();
        self.plots[0].values.push(Some(basis));
        self.plots[1].values.push(Some(upper));
        self.plots[2].values.push(Some(lower));
    }

    fn set_none(&mut self, index: usize) {
        for plot in &mut self.plots {
            plot.values[index] = None;
        }
    }

    fn set_band(&mut self, index: usize) {
        let (basis, upper, lower) = self.band_values();
        self.plots[0].values[index] = Some(basis);
        self.plots[1].values[index] = Some(upper);
        self.plots[2].values[index] = Some(lower);
    }

    fn rebuild(&mut self, closes: &[f64]) {
        for plot in &mut self.plots {
            plot.values.clear();
            plot.values.reserve(closes.len());
        }
        self.anchor = closes.first().copied().unwrap_or(0.0);
        self.tail_sum = 0.0;
        self.tail_sum_sq = 0.0;
        for (i, &close) in closes.iter().enumerate() {
            let deviation = close - self.anchor;
            self.tail_sum += deviation;
            self.tail_sum_sq += deviation * deviation;
            if i >= self.period {
                let old = closes[i - self.period] - self.anchor;
                self.tail_sum -= old;
                self.tail_sum_sq -= old * old;
            }
            if i + 1 >= self.period {
                self.push_band();
            } else {
                self.push_none();
            }
        }
        self.last_close = closes.last().copied().unwrap_or(0.0);
    }

    fn update_last(&mut self, closes: &[f64]) -> bool {
        let Some(index) = closes.len().checked_sub(1) else {
            return false;
        };
        if self
            .plots
            .iter()
            .any(|plot| plot.values.len() != closes.len())
        {
            return false;
        }
        let new_close = closes[index];
        let new_deviation = new_close - self.anchor;
        let old_deviation = self.last_close - self.anchor;
        self.tail_sum += new_deviation - old_deviation;
        self.tail_sum_sq += new_deviation * new_deviation - old_deviation * old_deviation;
        self.last_close = new_close;
        if index + 1 >= self.period {
            self.set_band(index);
        } else {
            self.set_none(index);
        }
        true
    }

    fn append_one(&mut self, closes: &[f64]) -> bool {
        if self
            .plots
            .iter()
            .any(|plot| plot.values.len() + 1 != closes.len())
        {
            return false;
        }
        let index = closes.len() - 1;
        let old_len = index;
        let new_close = closes[index];
        if old_len == 0 {
            self.anchor = new_close;
            self.tail_sum = 0.0;
            self.tail_sum_sq = 0.0;
            self.last_close = new_close;
            if self.period == 1 {
                self.push_band();
            } else {
                self.push_none();
            }
            return true;
        }
        let new_deviation = new_close - self.anchor;
        if old_len < self.period {
            self.tail_sum += new_deviation;
            self.tail_sum_sq += new_deviation * new_deviation;
        } else {
            let old_deviation = closes[old_len - self.period] - self.anchor;
            self.tail_sum += new_deviation - old_deviation;
            self.tail_sum_sq += new_deviation * new_deviation - old_deviation * old_deviation;
        }
        self.last_close = new_close;
        if index + 1 >= self.period {
            self.push_band();
        } else {
            self.push_none();
        }
        true
    }
}

impl Indicator for Boll {
    fn name(&self) -> &str {
        "BOLL"
    }

    fn plots(&self) -> &[IndicatorPlot] {
        &self.plots
    }

    fn sync(&mut self, store: &BarStore) -> IndicatorUpdate {
        let closes = store.closes();
        let values_len = self.plots[0].values.len();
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

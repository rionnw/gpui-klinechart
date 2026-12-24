use gpui_klinechart_core::BarStore;

use crate::atr::Atr;
use crate::{Indicator, IndicatorError, IndicatorPlot, IndicatorUpdate, SyncPlan, SyncState};

#[derive(Debug, Clone, Copy)]
struct SuperTrendStep {
    atr: f64,
    final_upper: f64,
    final_lower: f64,
    is_up: bool,
}

/// SuperTrend trend-following overlay using Wilder ATR bands.
///
/// Emits three index-aligned line plots:
/// - `"supertrend"`: active trailing band (`final_lower` in uptrend, `final_upper` in downtrend)
/// - `"up"`: `Some(final_lower)` during uptrends, `None` otherwise
/// - `"down"`: `Some(final_upper)` during downtrends, `None` otherwise
#[derive(Debug, Clone)]
pub struct SuperTrend {
    period: usize,
    multiplier: f64,
    plots: [IndicatorPlot; 3],
    prev_step: Option<SuperTrendStep>,
    last_step: Option<SuperTrendStep>,
    state: SyncState,
}

impl SuperTrend {
    /// ATR lookback period in bars.
    #[must_use]
    pub fn period(&self) -> usize {
        self.period
    }

    /// ATR band multiplier.
    #[must_use]
    pub fn multiplier(&self) -> f64 {
        self.multiplier
    }

    /// Plot identifier for the combined SuperTrend line (`"supertrend"`).
    pub const PLOT_SUPERTREND: &'static str = "supertrend";
    /// Plot identifier for the bullish SuperTrend segments (`"up"`).
    pub const PLOT_UP: &'static str = "up";
    /// Plot identifier for the bearish SuperTrend segments (`"down"`).
    pub const PLOT_DOWN: &'static str = "down";

    /// Creates a SuperTrend indicator with `period >= 1` and finite positive
    /// `multiplier`.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] when `period == 0`, or
    /// [`IndicatorError::InvalidParameter`] when `multiplier` is non-finite or
    /// `<= 0.0`.
    pub fn try_new(period: usize, multiplier: f64) -> Result<Self, IndicatorError> {
        Self::new(period, multiplier)
    }

    /// Creates a SuperTrend indicator with `period >= 1` and finite positive
    /// `multiplier`.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] when `period == 0`, or
    /// [`IndicatorError::InvalidParameter`] when `multiplier` is non-finite or
    /// `<= 0.0`.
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
                IndicatorPlot::line(
                    Self::PLOT_SUPERTREND,
                    format!("SuperTrend({period},{multiplier})"),
                ),
                IndicatorPlot::line(Self::PLOT_UP, "SuperTrend Up"),
                IndicatorPlot::line(Self::PLOT_DOWN, "SuperTrend Down"),
            ],
            prev_step: None,
            last_step: None,
            state: SyncState::new(),
        })
    }

    fn step_at(
        &self,
        highs: &[f64],
        lows: &[f64],
        closes: &[f64],
        index: usize,
        prev: Option<SuperTrendStep>,
    ) -> Option<SuperTrendStep> {
        if index + 1 < self.period {
            return None;
        }
        let n = self.period as f64;
        let hl2 = (highs[index] + lows[index]) * 0.5;
        if index + 1 == self.period {
            let mut sum = 0.0;
            for i in 0..self.period {
                sum += Atr::true_range(highs, lows, closes, i);
            }
            let atr = sum / n;
            let final_upper = hl2 + self.multiplier * atr;
            let final_lower = hl2 - self.multiplier * atr;
            let is_up = closes[index] >= hl2;
            return Some(SuperTrendStep {
                atr,
                final_upper,
                final_lower,
                is_up,
            });
        }
        let prev = prev?;
        let tr = Atr::true_range(highs, lows, closes, index);
        let atr = (prev.atr * (n - 1.0) + tr) / n;
        let basic_upper = hl2 + self.multiplier * atr;
        let basic_lower = hl2 - self.multiplier * atr;
        let prev_close = closes[index - 1];
        let final_upper = if basic_upper < prev.final_upper || prev_close > prev.final_upper {
            basic_upper
        } else {
            prev.final_upper
        };
        let final_lower = if basic_lower > prev.final_lower || prev_close < prev.final_lower {
            basic_lower
        } else {
            prev.final_lower
        };
        let is_up = if prev.is_up {
            closes[index] >= final_lower
        } else {
            closes[index] > final_upper
        };
        Some(SuperTrendStep {
            atr,
            final_upper,
            final_lower,
            is_up,
        })
    }

    fn outputs(step: Option<SuperTrendStep>) -> (Option<f64>, Option<f64>, Option<f64>) {
        let Some(s) = step else {
            return (None, None, None);
        };
        if s.is_up {
            (Some(s.final_lower), Some(s.final_lower), None)
        } else {
            (Some(s.final_upper), None, Some(s.final_upper))
        }
    }

    fn rebuild(&mut self, highs: &[f64], lows: &[f64], closes: &[f64]) {
        for plot in &mut self.plots {
            plot.values.clear();
            plot.values.reserve(closes.len());
        }
        self.prev_step = None;
        self.last_step = None;

        for i in 0..closes.len() {
            let prev = self.last_step;
            let step = self.step_at(highs, lows, closes, i, prev);
            self.prev_step = prev;
            self.last_step = step;
            let (st, up, down) = Self::outputs(step);
            self.plots[0].values.push(st);
            self.plots[1].values.push(up);
            self.plots[2].values.push(down);
        }
    }

    fn update_last(&mut self, highs: &[f64], lows: &[f64], closes: &[f64]) -> bool {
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
        if index + 1 > self.period && self.prev_step.is_none() {
            return false;
        }
        let step = self.step_at(highs, lows, closes, index, self.prev_step);
        self.last_step = step;
        let (st, up, down) = Self::outputs(step);
        self.plots[0].values[index] = st;
        self.plots[1].values[index] = up;
        self.plots[2].values[index] = down;
        true
    }

    fn append_one(&mut self, highs: &[f64], lows: &[f64], closes: &[f64]) -> bool {
        if self
            .plots
            .iter()
            .any(|plot| plot.values.len() + 1 != closes.len())
        {
            return false;
        }
        let index = closes.len() - 1;
        if index + 1 > self.period && self.last_step.is_none() {
            return false;
        }
        let prev = self.last_step;
        let step = self.step_at(highs, lows, closes, index, prev);
        self.prev_step = prev;
        self.last_step = step;
        let (st, up, down) = Self::outputs(step);
        self.plots[0].values.push(st);
        self.plots[1].values.push(up);
        self.plots[2].values.push(down);
        true
    }
}

impl Indicator for SuperTrend {
    fn name(&self) -> &str {
        "SuperTrend"
    }

    fn plots(&self) -> &[IndicatorPlot] {
        &self.plots
    }

    fn sync(&mut self, store: &BarStore) -> IndicatorUpdate {
        let highs = store.highs();
        let lows = store.lows();
        let closes = store.closes();
        let values_len = self.plots[0].values.len();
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

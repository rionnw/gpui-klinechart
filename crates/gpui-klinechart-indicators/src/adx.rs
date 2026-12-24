use gpui_klinechart_core::BarStore;

use crate::atr::Atr;
use crate::{Indicator, IndicatorError, IndicatorPlot, IndicatorUpdate, SyncPlan, SyncState};

#[derive(Debug, Clone, Copy, Default)]
struct AdxStepState {
    smooth_tr: f64,
    smooth_plus_dm: f64,
    smooth_minus_dm: f64,
    dx_sum: f64,
    dx_count: usize,
    adx: Option<f64>,
}

/// Average Directional Index (ADX) with directional indicators using Wilder's
/// smoothing.
///
/// Emits three index-aligned line plots:
/// - `"adx"`: Wilder-smoothed DX (first valid at bar index `2 * period - 1`)
/// - `"plus_di"`: positive directional indicator `+DI` (first valid at bar index `period`)
/// - `"minus_di"`: negative directional indicator `-DI` (first valid at bar index `period`)
///
/// When smoothed `TR == 0.0`, both `+DI` and `-DI` emit `0.0`. When
/// `+DI + -DI == 0.0`, `DX` emits `0.0`.
#[derive(Debug, Clone)]
pub struct Adx {
    period: usize,
    plots: [IndicatorPlot; 3],
    prev_state: AdxStepState,
    last_state: AdxStepState,
    state: SyncState,
}

impl Adx {
    /// Wilder smoothing period in bars.
    #[must_use]
    pub fn period(&self) -> usize {
        self.period
    }

    /// Plot identifier for the ADX line (`"adx"`).
    pub const PLOT_ADX: &'static str = "adx";
    /// Plot identifier for the `+DI` line (`"plus_di"`).
    pub const PLOT_PLUS_DI: &'static str = "plus_di";
    /// Plot identifier for the `-DI` line (`"minus_di"`).
    pub const PLOT_MINUS_DI: &'static str = "minus_di";

    /// Creates an ADX indicator with `period >= 1`.
    ///
    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidPeriod`] when `period == 0`.
    pub fn try_new(period: usize) -> Result<Self, IndicatorError> {
        if period == 0 {
            return Err(IndicatorError::InvalidPeriod { period });
        }
        Ok(Self {
            period,
            plots: [
                IndicatorPlot::line(Self::PLOT_ADX, format!("ADX({period})")),
                IndicatorPlot::line(Self::PLOT_PLUS_DI, "+DI"),
                IndicatorPlot::line(Self::PLOT_MINUS_DI, "-DI"),
            ],
            prev_state: AdxStepState::default(),
            last_state: AdxStepState::default(),
            state: SyncState::new(),
        })
    }

    fn tr_and_dm(highs: &[f64], lows: &[f64], closes: &[f64], index: usize) -> (f64, f64, f64) {
        let tr = Atr::true_range(highs, lows, closes, index);
        let up_move = highs[index] - highs[index - 1];
        let down_move = lows[index - 1] - lows[index];
        let plus_dm = if up_move > down_move && up_move > 0.0 {
            up_move
        } else {
            0.0
        };
        let minus_dm = if down_move > up_move && down_move > 0.0 {
            down_move
        } else {
            0.0
        };
        (tr, plus_dm, minus_dm)
    }

    fn di_and_dx(smooth_tr: f64, smooth_plus_dm: f64, smooth_minus_dm: f64) -> (f64, f64, f64) {
        let (plus_di, minus_di) = if smooth_tr <= 0.0 {
            (0.0, 0.0)
        } else {
            (
                100.0 * (smooth_plus_dm / smooth_tr),
                100.0 * (smooth_minus_dm / smooth_tr),
            )
        };
        let di_sum = plus_di + minus_di;
        let dx = if di_sum == 0.0 {
            0.0
        } else {
            100.0 * (plus_di - minus_di).abs() / di_sum
        };
        (plus_di, minus_di, dx)
    }

    fn step_at(
        &self,
        highs: &[f64],
        lows: &[f64],
        closes: &[f64],
        index: usize,
        prev: AdxStepState,
    ) -> (AdxStepState, Option<f64>, Option<f64>, Option<f64>) {
        if index < self.period {
            return (AdxStepState::default(), None, None, None);
        }
        let n = self.period as f64;
        if index == self.period {
            let mut smooth_tr = 0.0;
            let mut smooth_plus_dm = 0.0;
            let mut smooth_minus_dm = 0.0;
            for i in 1..=self.period {
                let (tr, plus_dm, minus_dm) = Self::tr_and_dm(highs, lows, closes, i);
                smooth_tr += tr;
                smooth_plus_dm += plus_dm;
                smooth_minus_dm += minus_dm;
            }
            let (plus_di, minus_di, dx) =
                Self::di_and_dx(smooth_tr, smooth_plus_dm, smooth_minus_dm);
            let adx = if self.period == 1 { Some(dx) } else { None };
            let next = AdxStepState {
                smooth_tr,
                smooth_plus_dm,
                smooth_minus_dm,
                dx_sum: dx,
                dx_count: 1,
                adx,
            };
            return (next, adx, Some(plus_di), Some(minus_di));
        }

        let (tr, plus_dm, minus_dm) = Self::tr_and_dm(highs, lows, closes, index);
        let smooth_tr = prev.smooth_tr - prev.smooth_tr / n + tr;
        let smooth_plus_dm = prev.smooth_plus_dm - prev.smooth_plus_dm / n + plus_dm;
        let smooth_minus_dm = prev.smooth_minus_dm - prev.smooth_minus_dm / n + minus_dm;
        let (plus_di, minus_di, dx) = Self::di_and_dx(smooth_tr, smooth_plus_dm, smooth_minus_dm);

        let (dx_sum, dx_count, adx) = if let Some(prev_adx) = prev.adx {
            let next_adx = (prev_adx * (n - 1.0) + dx) / n;
            (prev.dx_sum, prev.dx_count, Some(next_adx))
        } else {
            let next_sum = prev.dx_sum + dx;
            let next_count = prev.dx_count + 1;
            let next_adx = if next_count == self.period {
                Some(next_sum / n)
            } else {
                None
            };
            (next_sum, next_count, next_adx)
        };
        let next = AdxStepState {
            smooth_tr,
            smooth_plus_dm,
            smooth_minus_dm,
            dx_sum,
            dx_count,
            adx,
        };
        (next, adx, Some(plus_di), Some(minus_di))
    }

    fn rebuild(&mut self, highs: &[f64], lows: &[f64], closes: &[f64]) {
        let len = closes.len();
        for plot in &mut self.plots {
            plot.values.clear();
            plot.values.reserve(len);
        }
        self.prev_state = AdxStepState::default();
        self.last_state = AdxStepState::default();

        for i in 0..len {
            let prev = self.last_state;
            let (next, adx, plus_di, minus_di) = self.step_at(highs, lows, closes, i, prev);
            self.prev_state = prev;
            self.last_state = next;
            self.plots[0].values.push(adx);
            self.plots[1].values.push(plus_di);
            self.plots[2].values.push(minus_di);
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
        if index > self.period && self.prev_state.dx_count == 0 {
            return false;
        }
        let (next, adx, plus_di, minus_di) =
            self.step_at(highs, lows, closes, index, self.prev_state);
        self.last_state = next;
        self.plots[0].values[index] = adx;
        self.plots[1].values[index] = plus_di;
        self.plots[2].values[index] = minus_di;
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
        if index > self.period && self.last_state.dx_count == 0 {
            return false;
        }
        let prev = self.last_state;
        let (next, adx, plus_di, minus_di) = self.step_at(highs, lows, closes, index, prev);
        self.prev_state = prev;
        self.last_state = next;
        self.plots[0].values.push(adx);
        self.plots[1].values.push(plus_di);
        self.plots[2].values.push(minus_di);
        true
    }
}

impl Indicator for Adx {
    fn name(&self) -> &str {
        "ADX"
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

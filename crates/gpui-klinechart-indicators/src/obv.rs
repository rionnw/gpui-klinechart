use gpui_klinechart_core::{BarStore, ValueConstraint};

use crate::{Indicator, IndicatorPlot, IndicatorUpdate, SyncPlan, SyncState};

/// On-Balance Volume cumulative flow indicator emitting one line plot (`"obv"`).
///
/// Starts at `0.0` on bar `0`; for `i > 0`, adds `volume[i]` when
/// `close[i] > close[i - 1]`, subtracts `volume[i]` when
/// `close[i] < close[i - 1]`, and carries forward unchanged on equal closes.
#[derive(Debug, Clone)]
pub struct Obv {
    plot: IndicatorPlot,
    state: SyncState,
}

impl Default for Obv {
    fn default() -> Self {
        Self::new()
    }
}

impl Obv {
    /// Plot identifier for the OBV line (`"obv"`).
    pub const PLOT_OBV: &'static str = "obv";

    /// Creates an OBV indicator.
    #[must_use]
    pub fn new() -> Self {
        Self {
            plot: IndicatorPlot::line(Self::PLOT_OBV, "OBV")
                .with_value_constraint(ValueConstraint::Any),
            state: SyncState::new(),
        }
    }

    #[inline]
    fn step(prev: f64, prev_close: f64, close: f64, volume: f64) -> f64 {
        if close > prev_close {
            prev + volume
        } else if close < prev_close {
            prev - volume
        } else {
            prev
        }
    }

    fn rebuild(&mut self, closes: &[f64], volumes: &[f64]) {
        self.plot.values.clear();
        self.plot.values.reserve(closes.len());
        if closes.is_empty() {
            return;
        }
        let mut acc = 0.0;
        self.plot.values.push(Some(acc));
        for i in 1..closes.len() {
            acc = Self::step(acc, closes[i - 1], closes[i], volumes[i]);
            self.plot.values.push(Some(acc));
        }
    }

    fn update_last(&mut self, closes: &[f64], volumes: &[f64]) -> bool {
        let Some(index) = closes.len().checked_sub(1) else {
            return false;
        };
        if self.plot.values.len() != closes.len() {
            return false;
        }
        if index == 0 {
            self.plot.values[0] = Some(0.0);
            return true;
        }
        let Some(prev) = self.plot.values[index - 1] else {
            return false;
        };
        self.plot.values[index] = Some(Self::step(
            prev,
            closes[index - 1],
            closes[index],
            volumes[index],
        ));
        true
    }

    fn append_one(&mut self, closes: &[f64], volumes: &[f64]) -> bool {
        if self.plot.values.len() + 1 != closes.len() {
            return false;
        }
        let index = closes.len() - 1;
        if index == 0 {
            self.plot.values.push(Some(0.0));
            return true;
        }
        let Some(prev) = self.plot.values[index - 1] else {
            return false;
        };
        self.plot.values.push(Some(Self::step(
            prev,
            closes[index - 1],
            closes[index],
            volumes[index],
        )));
        true
    }
}

impl Indicator for Obv {
    fn name(&self) -> &str {
        "OBV"
    }

    fn plots(&self) -> &[IndicatorPlot] {
        std::slice::from_ref(&self.plot)
    }

    fn sync(&mut self, store: &BarStore) -> IndicatorUpdate {
        let closes = store.closes();
        let volumes = store.volumes();
        let values_len = self.plot.values.len();
        let mut state = self.state;
        let update = state.sync(store, values_len, |plan| match plan {
            SyncPlan::UpdatedLast => self.update_last(closes, volumes),
            SyncPlan::Appended => self.append_one(closes, volumes),
            SyncPlan::Rebuilt | SyncPlan::Unchanged => {
                self.rebuild(closes, volumes);
                true
            }
        });
        self.state = state;
        update
    }
}

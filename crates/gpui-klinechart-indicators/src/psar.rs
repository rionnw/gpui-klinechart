use gpui_klinechart_core::BarStore;

use crate::{Indicator, IndicatorError, IndicatorPlot, IndicatorUpdate, SyncPlan, SyncState};

#[derive(Debug, Clone, Copy)]
struct SarStepState {
    uptrend: bool,
    sar: f64,
    ep: f64,
    af: f64,
}

/// Welles Wilder's Parabolic Stop and Reverse (PSAR) trend-following overlay.
///
/// Emits a single line plot `"psar"`:
/// - Bar `0` emits `None` while establishing initial direction.
/// - Bar `1` initializes `uptrend = closes[1] >= closes[0]`, `af = step`,
///   `sar = lows[0]` / `ep = highs[1]` (uptrend) or `sar = highs[0]` /
///   `ep = lows[1]` (downtrend).
/// - Subsequent bars advance `sar + af * (ep - sar)`, clamp against the prior
///   two bars' lows (uptrend) or highs (downtrend), flip direction on breach
///   (clamping reversal SAR to include the prior and current bar extremes), and
///   step `af` by `step` up to `max_step` whenever a new extreme point is hit.
#[derive(Debug, Clone)]
pub struct ParabolicSar {
    step: f64,
    max_step: f64,
    plot: IndicatorPlot,
    prev_state: Option<SarStepState>,
    last_state: Option<SarStepState>,
    state: SyncState,
}

impl ParabolicSar {
    /// Acceleration factor increment applied on each new extreme point.
    #[must_use]
    pub fn step(&self) -> f64 {
        self.step
    }

    /// Maximum acceleration factor cap.
    #[must_use]
    pub fn max_step(&self) -> f64 {
        self.max_step
    }

    /// Creates a Parabolic SAR indicator requiring finite positive `step` and
    /// `max_step` with `step <= max_step`.
    ///
    /// Plot identifier for the Parabolic SAR line (`"psar"`).
    pub const PLOT_PSAR: &'static str = "psar";

    /// # Errors
    ///
    /// Returns [`IndicatorError::InvalidParameter`] when `step` or `max_step`
    /// is non-finite or `<= 0.0`, or when `step > max_step`.
    pub fn try_new(step: f64, max_step: f64) -> Result<Self, IndicatorError> {
        if !step.is_finite() || step <= 0.0 {
            return Err(IndicatorError::InvalidParameter {
                field: "step",
                value: step,
            });
        }
        if !max_step.is_finite() || max_step <= 0.0 {
            return Err(IndicatorError::InvalidParameter {
                field: "max_step",
                value: max_step,
            });
        }
        if step > max_step {
            return Err(IndicatorError::InvalidParameter {
                field: "step",
                value: step,
            });
        }
        Ok(Self {
            step,
            max_step,
            plot: IndicatorPlot::line(Self::PLOT_PSAR, format!("PSAR({step},{max_step})")),
            prev_state: None,
            last_state: None,
            state: SyncState::new(),
        })
    }

    fn step_at(
        &self,
        highs: &[f64],
        lows: &[f64],
        closes: &[f64],
        index: usize,
        prev: Option<SarStepState>,
    ) -> Option<SarStepState> {
        if index == 0 {
            return None;
        }
        if index == 1 {
            let uptrend = closes[1] >= closes[0];
            let (sar, ep) = if uptrend {
                (lows[0], highs[1])
            } else {
                (highs[0], lows[1])
            };
            return Some(SarStepState {
                uptrend,
                sar,
                ep,
                af: self.step,
            });
        }
        let prev = prev?;
        let candidate = prev.sar + prev.af * (prev.ep - prev.sar);
        if prev.uptrend {
            let clamped = candidate.min(lows[index - 1]).min(lows[index - 2]);
            if lows[index] < clamped {
                Some(SarStepState {
                    uptrend: false,
                    sar: prev.ep.max(highs[index - 1]).max(highs[index]),
                    ep: lows[index],
                    af: self.step,
                })
            } else {
                let (ep, af) = if highs[index] > prev.ep {
                    (highs[index], (prev.af + self.step).min(self.max_step))
                } else {
                    (prev.ep, prev.af)
                };
                Some(SarStepState {
                    uptrend: true,
                    sar: clamped,
                    ep,
                    af,
                })
            }
        } else {
            let clamped = candidate.max(highs[index - 1]).max(highs[index - 2]);
            if highs[index] > clamped {
                Some(SarStepState {
                    uptrend: true,
                    sar: prev.ep.min(lows[index - 1]).min(lows[index]),
                    ep: highs[index],
                    af: self.step,
                })
            } else {
                let (ep, af) = if lows[index] < prev.ep {
                    (lows[index], (prev.af + self.step).min(self.max_step))
                } else {
                    (prev.ep, prev.af)
                };
                Some(SarStepState {
                    uptrend: false,
                    sar: clamped,
                    ep,
                    af,
                })
            }
        }
    }

    fn rebuild(&mut self, highs: &[f64], lows: &[f64], closes: &[f64]) {
        let len = closes.len();
        self.plot.values.clear();
        self.plot.values.reserve(len);
        self.prev_state = None;
        self.last_state = None;

        for i in 0..len {
            let prev = self.last_state;
            let next = self.step_at(highs, lows, closes, i, prev);
            self.prev_state = prev;
            self.last_state = next;
            self.plot.values.push(next.map(|s| s.sar));
        }
    }

    fn update_last(&mut self, highs: &[f64], lows: &[f64], closes: &[f64]) -> bool {
        let Some(index) = closes.len().checked_sub(1) else {
            return false;
        };
        if self.plot.values.len() != closes.len() {
            return false;
        }
        if index >= 2 && self.prev_state.is_none() {
            return false;
        }
        let next = self.step_at(highs, lows, closes, index, self.prev_state);
        self.last_state = next;
        self.plot.values[index] = next.map(|s| s.sar);
        true
    }

    fn append_one(&mut self, highs: &[f64], lows: &[f64], closes: &[f64]) -> bool {
        if self.plot.values.len() + 1 != closes.len() {
            return false;
        }
        let index = closes.len() - 1;
        if index >= 2 && self.last_state.is_none() {
            return false;
        }
        let prev = self.last_state;
        let next = self.step_at(highs, lows, closes, index, prev);
        self.prev_state = prev;
        self.last_state = next;
        self.plot.values.push(next.map(|s| s.sar));
        true
    }
}

impl Indicator for ParabolicSar {
    fn name(&self) -> &str {
        "PSAR"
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

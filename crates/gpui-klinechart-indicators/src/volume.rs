use gpui_klinechart_core::BarStore;

use crate::{Indicator, IndicatorPlot, IndicatorUpdate, SyncPlan, SyncState};

/// Histogram of traded volume per bar (`ValueConstraint::NonNegative`).
#[derive(Debug, Clone)]
pub struct Volume {
    plot: IndicatorPlot,
    state: SyncState,
}

impl Default for Volume {
    fn default() -> Self {
        Self::new()
    }
}

impl Volume {
    /// Plot identifier for the volume histogram (`"volume"`).
    pub const PLOT_VOLUME: &'static str = "volume";

    /// Creates an empty volume histogram indicator.
    #[must_use]
    pub fn new() -> Self {
        Self {
            plot: IndicatorPlot::non_negative_histogram(Self::PLOT_VOLUME, "Volume"),
            state: SyncState::new(),
        }
    }

    fn rebuild(&mut self, store: &BarStore) {
        self.plot.values.clear();
        self.plot.values.reserve(store.len());
        self.plot
            .values
            .extend(store.volumes().iter().map(|&volume| Some(volume)));
    }

    fn update_last(&mut self, store: &BarStore) -> bool {
        let Some(index) = store.len().checked_sub(1) else {
            return false;
        };
        if self.plot.values.len() != store.len() {
            return false;
        }
        self.plot.values[index] = Some(store.volumes()[index]);
        true
    }

    fn append_one(&mut self, store: &BarStore) -> bool {
        if self.plot.values.len() + 1 != store.len() {
            return false;
        }
        let Some(&volume) = store.volumes().last() else {
            return false;
        };
        self.plot.values.push(Some(volume));
        true
    }
}

impl Indicator for Volume {
    fn name(&self) -> &str {
        "Volume"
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

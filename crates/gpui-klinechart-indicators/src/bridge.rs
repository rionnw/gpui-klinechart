//! Headless bridge syncing an [`IndicatorPlot`] into a [`ValueSeries`].

use gpui_klinechart_core::{BarStore, ValueSeries, ValueSeriesError};

use crate::{IndicatorPlot, IndicatorUpdate};

/// Syncs one [`IndicatorPlot`] into a standalone [`ValueSeries`].
///
/// Self-healing across all branches (including [`IndicatorUpdate::Unchanged`]):
/// - On `Unchanged`: performs an O(1) alignment check (length + first/last
///   timestamps + tail value); if aligned returns `Ok(false)`, otherwise
///   rebuilds via `target.try_replace_all`.
/// - On `UpdatedLast` / `Appended`: uses O(1) `target.try_upsert_last` when
///   `target` is aligned, falling back to `target.try_replace_all` on mismatch
///   or `OutOfOrder`.
/// - On `Rebuilt` or empty `store`: replaces all points atomically.
///
/// # Errors
///
/// Returns [`ValueSeriesError`] if `target.try_replace_all` rejects invalid
/// values (for example a negative value on a non-negative series).
pub fn try_sync_plot_to_value_series(
    plot: &IndicatorPlot,
    store: &BarStore,
    update: IndicatorUpdate,
    target: &mut ValueSeries,
) -> Result<bool, ValueSeriesError> {
    let timestamps = store.timestamps();
    let values = plot.values();
    let len = timestamps.len().min(values.len());

    if len == 0 {
        if target.is_empty() {
            return Ok(false);
        }
        target.try_replace_all(&[])?;
        return Ok(true);
    }

    match update {
        IndicatorUpdate::Unchanged => {
            let aligned = target.len() == len
                && target.timestamps().first() == timestamps.first()
                && target.timestamps().last() == Some(&timestamps[len - 1])
                && target.values().last() == Some(&values[len - 1]);
            if aligned {
                return Ok(false);
            }
            replace_all(timestamps, values, len, target)?;
            Ok(true)
        }
        IndicatorUpdate::UpdatedLast => {
            let aligned = target.len() == len
                && target.timestamps().first() == timestamps.first()
                && target.timestamps().last() == Some(&timestamps[len - 1]);
            if aligned
                && target
                    .try_upsert_last(timestamps[len - 1], values[len - 1])
                    .is_ok()
            {
                return Ok(true);
            }
            replace_all(timestamps, values, len, target)?;
            Ok(true)
        }
        IndicatorUpdate::Appended => {
            let aligned = target.len() + 1 == len
                && (target.is_empty()
                    || (target.timestamps().first() == timestamps.first()
                        && target.timestamps().last() == Some(&timestamps[len - 2])));
            if aligned
                && target
                    .try_upsert_last(timestamps[len - 1], values[len - 1])
                    .is_ok()
            {
                return Ok(true);
            }
            replace_all(timestamps, values, len, target)?;
            Ok(true)
        }
        IndicatorUpdate::Rebuilt => {
            replace_all(timestamps, values, len, target)?;
            Ok(true)
        }
    }
}

fn replace_all(
    timestamps: &[i64],
    values: &[Option<f64>],
    len: usize,
    target: &mut ValueSeries,
) -> Result<(), ValueSeriesError> {
    let points: Vec<(i64, Option<f64>)> = timestamps[..len]
        .iter()
        .copied()
        .zip(values[..len].iter().copied())
        .collect();
    target.try_replace_all(&points)
}

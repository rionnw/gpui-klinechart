//! Columnar scalar time-series storage, value constraints, and vertical
//! range fitting.
//!
//! At the core model layer, line, area, baseline, and histogram plots all share
//! the same scalar time-series data model: strictly increasing timestamps paired
//! with optional finite values (`None` represents explicit whitespace/gaps) and
//! a [`ValueConstraint`]. Presentation choices (line vs histogram,
//! colors, bar width) belong exclusively to the UI crate.

use thiserror::Error;

use crate::bar_store::LastUpdate;

/// Constraint on the allowed numeric values and vertical axis lower bound of a
/// scalar series.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ValueConstraint {
    /// Any finite value is allowed (positive, negative, or zero; for example
    /// prices, MACD histograms, or signed oscillators).
    #[default]
    Any,
    /// Values and the resulting vertical axis must stay at or above zero (for
    /// example traded volume or ATR).
    NonNegative,
}

/// Errors returned by [`ValueSeries`] mutations.
#[derive(Debug, Clone, Copy, PartialEq, Error)]
#[non_exhaustive]
pub enum ValueSeriesError {
    /// A sample value is NaN or infinite.
    #[error("non-finite value {value} at timestamp {timestamp}")]
    NonFiniteValue {
        /// Timestamp of the rejected sample.
        timestamp: i64,
        /// Non-finite sample value.
        value: f64,
    },
    /// A non-negative series received a negative sample value.
    #[error("negative value {value} at timestamp {timestamp} in non-negative series")]
    NegativeValue {
        /// Timestamp of the rejected sample.
        timestamp: i64,
        /// Negative sample value.
        value: f64,
    },
    /// The timestamp is not greater than the last stored timestamp.
    #[error("timestamp {timestamp} is out of order relative to last timestamp {last_timestamp}")]
    OutOfOrder {
        /// Timestamp of the rejected sample.
        timestamp: i64,
        /// Timestamp currently stored at the tail.
        last_timestamp: i64,
    },
    /// A prepended sample is not older than the current first stored sample.
    #[error("prepend timestamp {timestamp} must be older than first timestamp {first_timestamp}")]
    PrependNotOlder {
        /// Timestamp of the rejected prepend sample.
        timestamp: i64,
        /// Timestamp currently stored at the head.
        first_timestamp: i64,
    },
    /// The requested batch would overflow capacity calculation.
    #[error("value series capacity overflow")]
    CapacityOverflow,
}

/// Columnar storage for a time-ordered scalar series (`timestamps` + `values`).
///
/// `values[i] == None` marks explicit whitespace/missing data at `timestamps[i]`.
/// All columns always share length [`ValueSeries::len`].
///
/// Two monotonic counters mirror [`crate::BarStore`]:
/// - [`ValueSeries::revision`] increments on every visible mutation;
/// - [`ValueSeries::generation`] increments only on structural resets
///   ([`ValueSeries::try_replace_all`], [`ValueSeries::try_prepend_points`],
///   non-empty [`ValueSeries::clear`]), allowing consumers to rebuild alignment
///   maps only on structural resets while keeping tail updates O(1).
#[derive(Debug, Clone, PartialEq)]
pub struct ValueSeries {
    timestamps: Vec<i64>,
    values: Vec<Option<f64>>,
    constraint: ValueConstraint,
    revision: u64,
    generation: u64,
}

impl Default for ValueSeries {
    fn default() -> Self {
        Self::new()
    }
}

impl ValueSeries {
    /// Creates an empty unconstrained (`ValueConstraint::Any`) scalar series.
    #[must_use]
    pub fn new() -> Self {
        Self::with_constraint(ValueConstraint::Any)
    }

    /// Creates an empty non-negative (`ValueConstraint::NonNegative`) scalar series.
    #[must_use]
    pub fn non_negative() -> Self {
        Self::with_constraint(ValueConstraint::NonNegative)
    }

    /// Creates an empty scalar series with an explicit [`ValueConstraint`].
    #[must_use]
    pub fn with_constraint(constraint: ValueConstraint) -> Self {
        Self {
            timestamps: Vec::new(),
            values: Vec::new(),
            constraint,
            revision: 0,
            generation: 0,
        }
    }

    /// Creates an empty scalar series with preallocated column capacity.
    #[must_use]
    pub fn with_capacity(constraint: ValueConstraint, capacity: usize) -> Self {
        Self {
            timestamps: Vec::with_capacity(capacity),
            values: Vec::with_capacity(capacity),
            constraint,
            revision: 0,
            generation: 0,
        }
    }

    /// Returns the series value constraint.
    #[must_use]
    pub fn constraint(&self) -> ValueConstraint {
        self.constraint
    }

    /// Returns the number of stored points.
    #[must_use]
    pub fn len(&self) -> usize {
        self.timestamps.len()
    }

    /// Returns `true` when no points are stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.timestamps.is_empty()
    }

    /// Monotonic counter bumped on every visible mutation.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Monotonic counter bumped only on structural resets.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Contiguous timestamps column.
    #[must_use]
    pub fn timestamps(&self) -> &[i64] {
        &self.timestamps
    }

    /// Contiguous optional scalar values column.
    #[must_use]
    pub fn values(&self) -> &[Option<f64>] {
        &self.values
    }

    /// Returns `(timestamp, value)` at `index`.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<(i64, Option<f64>)> {
        Some((*self.timestamps.get(index)?, *self.values.get(index)?))
    }

    /// Returns the oldest `(timestamp, value)` point.
    #[must_use]
    pub fn first(&self) -> Option<(i64, Option<f64>)> {
        self.get(0)
    }

    /// Returns the newest `(timestamp, value)` point.
    #[must_use]
    pub fn last(&self) -> Option<(i64, Option<f64>)> {
        self.len().checked_sub(1).and_then(|idx| self.get(idx))
    }

    /// Returns the oldest timestamp, or `None` when empty.
    #[must_use]
    pub fn first_timestamp(&self) -> Option<i64> {
        self.timestamps.first().copied()
    }

    /// Returns the newest timestamp, or `None` when empty.
    #[must_use]
    pub fn last_timestamp(&self) -> Option<i64> {
        self.timestamps.last().copied()
    }

    /// Atomically replaces all points, reusing existing column capacity.
    ///
    /// Bumps both `revision` and `generation`. On validation failure the
    /// existing series and counters are preserved.
    ///
    /// # Errors
    ///
    /// Returns [`ValueSeriesError`] if any point is non-finite, violates
    /// [`ValueConstraint::NonNegative`], or has non-increasing timestamps.
    pub fn try_replace_all(
        &mut self,
        points: &[(i64, Option<f64>)],
    ) -> Result<(), ValueSeriesError> {
        if points.is_empty() && self.is_empty() {
            return Ok(());
        }
        validate_point_slice(points, self.constraint, None)?;
        self.timestamps.clear();
        self.values.clear();
        self.timestamps.reserve(points.len());
        self.values.reserve(points.len());
        for &(ts, val) in points {
            self.timestamps.push(ts);
            self.values.push(val);
        }
        self.revision = self.revision.wrapping_add(1);
        self.generation = self.generation.wrapping_add(1);
        Ok(())
    }

    /// Appends one strictly newer point at the tail.
    ///
    /// Bumps `revision` only.
    ///
    /// # Errors
    ///
    /// Returns [`ValueSeriesError`] on invalid value or non-increasing timestamp.
    pub fn try_append(
        &mut self,
        timestamp: i64,
        value: Option<f64>,
    ) -> Result<usize, ValueSeriesError> {
        validate_point(timestamp, value, self.constraint)?;
        if let Some(&last_timestamp) = self.timestamps.last()
            && timestamp <= last_timestamp
        {
            return Err(ValueSeriesError::OutOfOrder {
                timestamp,
                last_timestamp,
            });
        }
        let index = self.timestamps.len();
        self.timestamps.push(timestamp);
        self.values.push(value);
        self.revision = self.revision.wrapping_add(1);
        Ok(index)
    }

    /// Atomically appends a strictly increasing batch newer than the current tail.
    ///
    /// Bumps `revision` only when `points` is non-empty.
    ///
    /// # Errors
    ///
    /// Returns [`ValueSeriesError`] on invalid values, ordering failure, or
    /// capacity overflow.
    pub fn try_append_points(
        &mut self,
        points: &[(i64, Option<f64>)],
    ) -> Result<(), ValueSeriesError> {
        if points.is_empty() {
            return Ok(());
        }
        let Some(_) = self.timestamps.len().checked_add(points.len()) else {
            return Err(ValueSeriesError::CapacityOverflow);
        };
        validate_point_slice(points, self.constraint, self.timestamps.last().copied())?;
        self.timestamps.reserve(points.len());
        self.values.reserve(points.len());
        for &(ts, val) in points {
            self.timestamps.push(ts);
            self.values.push(val);
        }
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    /// Atomically prepends strictly older history before the current head.
    ///
    /// Bumps both `revision` and `generation` when `points` is non-empty.
    ///
    /// # Errors
    ///
    /// Returns [`ValueSeriesError`] on invalid values, internal ordering errors,
    /// a newest point not older than the current first timestamp, or overflow.
    pub fn try_prepend_points(
        &mut self,
        points: &[(i64, Option<f64>)],
    ) -> Result<(), ValueSeriesError> {
        if points.is_empty() {
            return Ok(());
        }
        let Some(new_len) = self.timestamps.len().checked_add(points.len()) else {
            return Err(ValueSeriesError::CapacityOverflow);
        };
        validate_point_slice(points, self.constraint, None)?;
        if let (Some(&(newest_ts, _)), Some(&first_timestamp)) =
            (points.last(), self.timestamps.first())
            && newest_ts >= first_timestamp
        {
            return Err(ValueSeriesError::PrependNotOlder {
                timestamp: newest_ts,
                first_timestamp,
            });
        }
        let mut next_ts = Vec::with_capacity(new_len);
        let mut next_vals = Vec::with_capacity(new_len);
        for &(ts, val) in points {
            next_ts.push(ts);
            next_vals.push(val);
        }
        next_ts.extend_from_slice(&self.timestamps);
        next_vals.extend_from_slice(&self.values);
        self.timestamps = next_ts;
        self.values = next_vals;
        self.revision = self.revision.wrapping_add(1);
        self.generation = self.generation.wrapping_add(1);
        Ok(())
    }

    /// Updates the tail point in place if `timestamp` matches the last stored
    /// timestamp, or appends if strictly newer.
    ///
    /// Bumps `revision` only.
    ///
    /// # Errors
    ///
    /// Returns [`ValueSeriesError`] on invalid value or when `timestamp` is
    /// strictly older than the tail.
    pub fn try_upsert_last(
        &mut self,
        timestamp: i64,
        value: Option<f64>,
    ) -> Result<LastUpdate, ValueSeriesError> {
        validate_point(timestamp, value, self.constraint)?;
        if let Some(&last_timestamp) = self.timestamps.last() {
            if timestamp < last_timestamp {
                return Err(ValueSeriesError::OutOfOrder {
                    timestamp,
                    last_timestamp,
                });
            }
            if timestamp == last_timestamp {
                let last_index = self.values.len() - 1;
                self.values[last_index] = value;
                self.revision = self.revision.wrapping_add(1);
                return Ok(LastUpdate::Updated(last_index));
            }
        }
        let index = self.timestamps.len();
        self.timestamps.push(timestamp);
        self.values.push(value);
        self.revision = self.revision.wrapping_add(1);
        Ok(LastUpdate::Appended(index))
    }

    /// Prepends one strictly older point before the current head.
    ///
    /// Bumps both `revision` and `generation`; on an empty series it installs
    /// the point at index `0`.
    ///
    /// # Errors
    ///
    /// Returns [`ValueSeriesError`] on invalid values or when `timestamp` is
    /// not strictly older than the current first timestamp.
    pub fn try_prepend(
        &mut self,
        timestamp: i64,
        value: Option<f64>,
    ) -> Result<usize, ValueSeriesError> {
        self.try_prepend_points(&[(timestamp, value)])?;
        Ok(0)
    }

    /// Keeps only the first `len` points, dropping the rest.
    ///
    /// Does nothing (and does not bump any counter) when `len` is already at
    /// least [`ValueSeries::len`]. A non-empty truncation bumps both
    /// `revision` and `generation`.
    pub fn truncate(&mut self, len: usize) {
        if len >= self.len() {
            return;
        }
        self.timestamps.truncate(len);
        self.values.truncate(len);
        self.revision = self.revision.wrapping_add(1);
        self.generation = self.generation.wrapping_add(1);
    }

    /// Removes the last point, or returns `None` when empty.
    ///
    /// Bumps both `revision` and `generation` when a point is removed.
    pub fn pop(&mut self) -> Option<(i64, Option<f64>)> {
        let timestamp = self.timestamps.pop()?;
        let value = self.values.pop().expect("column lengths stay in sync");
        self.revision = self.revision.wrapping_add(1);
        self.generation = self.generation.wrapping_add(1);
        Some((timestamp, value))
    }

    /// Removes all stored points. Bumps `revision` and `generation` only if the
    /// series was non-empty.
    pub fn clear(&mut self) {
        if self.timestamps.is_empty() {
            return;
        }
        self.timestamps.clear();
        self.values.clear();
        self.revision = self.revision.wrapping_add(1);
        self.generation = self.generation.wrapping_add(1);
    }
}

fn validate_point(
    timestamp: i64,
    value: Option<f64>,
    constraint: ValueConstraint,
) -> Result<(), ValueSeriesError> {
    if let Some(v) = value {
        if !v.is_finite() {
            return Err(ValueSeriesError::NonFiniteValue {
                timestamp,
                value: v,
            });
        }
        if constraint == ValueConstraint::NonNegative && v < 0.0 {
            return Err(ValueSeriesError::NegativeValue {
                timestamp,
                value: v,
            });
        }
    }
    Ok(())
}

fn validate_point_slice(
    points: &[(i64, Option<f64>)],
    constraint: ValueConstraint,
    mut prev_ts: Option<i64>,
) -> Result<(), ValueSeriesError> {
    for &(ts, val) in points {
        validate_point(ts, val, constraint)?;
        if let Some(last_timestamp) = prev_ts
            && ts <= last_timestamp
        {
            return Err(ValueSeriesError::OutOfOrder {
                timestamp: ts,
                last_timestamp,
            });
        }
        prev_ts = Some(ts);
    }
    Ok(())
}

/// Maps each timestamp in `base_timestamps` (strictly increasing) to its exact
/// matching index in `series_timestamps` (strictly increasing) in `O(N + M)`
/// time, reusing `out`'s allocation.
pub fn align_timestamps_to_base(
    base_timestamps: &[i64],
    series_timestamps: &[i64],
    out: &mut Vec<Option<usize>>,
) {
    out.clear();
    out.reserve(base_timestamps.len());
    let mut j = 0usize;
    let series_len = series_timestamps.len();
    for &base_ts in base_timestamps {
        while j < series_len && series_timestamps[j] < base_ts {
            j += 1;
        }
        if j < series_len && series_timestamps[j] == base_ts {
            out.push(Some(j));
            j += 1;
        } else {
            out.push(None);
        }
    }
}

/// Computes a padded vertical range for a scalar series or pane.
///
/// - When `baseline` is `Some(b)` (e.g. histograms or baseline plots), the
///   resulting range includes `b`.
/// - When `baseline` is `None` (e.g. line or area plots), the range hugs
///   `min..=max` directly.
/// - For [`ValueConstraint::NonNegative`], both baseline and lower bound are
///   clamped to `>= 0.0`, and an all-zero series falls back to `(0.0, 1.0)`.
#[must_use]
pub fn fitted_value_range(
    min: f64,
    max: f64,
    baseline: Option<f64>,
    padding_fraction: f64,
    constraint: ValueConstraint,
) -> Option<(f64, f64)> {
    if !min.is_finite()
        || !max.is_finite()
        || min > max
        || !padding_fraction.is_finite()
        || padding_fraction < 0.0
    {
        return None;
    }
    let (mut raw_min, mut raw_max) = match baseline {
        Some(b) => {
            if !b.is_finite() {
                return None;
            }
            let effective_b = match constraint {
                ValueConstraint::Any => b,
                ValueConstraint::NonNegative => b.max(0.0),
            };
            (min.min(effective_b), max.max(effective_b))
        }
        None => (min, max),
    };
    if constraint == ValueConstraint::NonNegative {
        raw_min = raw_min.max(0.0);
        raw_max = raw_max.max(0.0);
    }
    if !raw_min.is_finite() || !raw_max.is_finite() || raw_min > raw_max {
        return None;
    }
    let (mut low, mut high) = padded_raw_range(raw_min, raw_max, padding_fraction)?;
    if constraint == ValueConstraint::NonNegative {
        low = low.max(0.0);
        if high <= low {
            high = if low == 0.0 { 1.0 } else { low * 1.01 };
        }
    }
    (low.is_finite() && high.is_finite() && high > low).then_some((low, high))
}

pub(crate) fn padded_raw_range(min: f64, max: f64, padding_fraction: f64) -> Option<(f64, f64)> {
    if !min.is_finite()
        || !max.is_finite()
        || min > max
        || !padding_fraction.is_finite()
        || padding_fraction < 0.0
    {
        return None;
    }
    let span = max - min;
    let pad = if span > 0.0 {
        span * padding_fraction
    } else {
        0.0
    };
    let mut low = min - pad;
    let mut high = max + pad;
    if high <= low {
        let around = if min != 0.0 {
            min.abs() * 0.01
        } else if max != 0.0 {
            max.abs() * 0.01
        } else {
            1.0
        };
        low = min - around;
        high = max + around;
    }
    (low.is_finite() && high.is_finite() && low < high).then_some((low, high))
}

#[cfg(test)]
mod tests {
    use crate::LastUpdate;

    use super::{
        ValueConstraint, ValueSeries, ValueSeriesError, align_timestamps_to_base,
        fitted_value_range,
    };

    #[test]
    fn fitted_value_range_handles_baseline_none_and_non_negative_constraint() {
        let (low, high) =
            fitted_value_range(10.0, 20.0, Some(0.0), 0.1, ValueConstraint::NonNegative).unwrap();
        assert_eq!(low, 0.0);
        assert!((high - 22.0).abs() < 1e-12);

        let (low, high) = fitted_value_range(10.0, 20.0, None, 0.1, ValueConstraint::Any).unwrap();
        assert!((low - 9.0).abs() < 1e-12);
        assert!((high - 21.0).abs() < 1e-12);

        let (low, high) =
            fitted_value_range(0.0, 0.0, Some(0.0), 0.1, ValueConstraint::NonNegative).unwrap();
        assert_eq!((low, high), (0.0, 1.0));

        let (low, high) =
            fitted_value_range(-5.0, 5.0, Some(0.0), 0.0, ValueConstraint::Any).unwrap();
        assert_eq!((low, high), (-5.0, 5.0));

        let (low, high) =
            fitted_value_range(2.0, 2.0, Some(-10.0), 0.0, ValueConstraint::NonNegative).unwrap();
        assert!(low >= 0.0 && high > low);

        assert_eq!(
            fitted_value_range(2.0, 1.0, Some(0.0), 0.1, ValueConstraint::Any),
            None
        );
        assert_eq!(
            fitted_value_range(1.0, 2.0, Some(f64::NAN), 0.1, ValueConstraint::Any),
            None
        );
    }

    #[test]
    fn value_series_mutations_preserve_counters_and_atomicity() {
        let mut series = ValueSeries::non_negative();
        assert!(series.is_empty());
        assert_eq!((series.revision(), series.generation()), (0, 0));

        // Replacing an empty series with an empty slice is a no-op (matches BarStore).
        series.try_replace_all(&[]).unwrap();
        assert_eq!((series.revision(), series.generation()), (0, 0));

        series
            .try_replace_all(&[(10, Some(1.0)), (20, None), (30, Some(3.0))])
            .unwrap();
        assert_eq!(series.len(), 3);
        assert_eq!(series.timestamps(), &[10, 20, 30]);
        assert_eq!(series.values(), &[Some(1.0), None, Some(3.0)]);
        assert_eq!((series.revision(), series.generation()), (1, 1));

        // Reject negative value atomically without mutating state or counters.
        assert_eq!(
            series.try_append(40, Some(-0.5)),
            Err(ValueSeriesError::NegativeValue {
                timestamp: 40,
                value: -0.5,
            })
        );
        assert_eq!(series.len(), 3);
        assert_eq!((series.revision(), series.generation()), (1, 1));

        // Upsert tail updates in place without bumping generation.
        assert_eq!(
            series.try_upsert_last(30, Some(3.5)),
            Ok(LastUpdate::Updated(2))
        );
        assert_eq!(series.last(), Some((30, Some(3.5))));
        assert_eq!((series.revision(), series.generation()), (2, 1));

        // Upsert newer appends without bumping generation.
        assert_eq!(
            series.try_upsert_last(40, Some(4.0)),
            Ok(LastUpdate::Appended(3))
        );
        assert_eq!((series.revision(), series.generation()), (3, 1));

        // Prepend bumps both revision and generation.
        series
            .try_prepend_points(&[(0, Some(0.0)), (5, Some(0.5))])
            .unwrap();
        assert_eq!(series.timestamps(), &[0, 5, 10, 20, 30, 40]);
        assert_eq!((series.revision(), series.generation()), (4, 2));

        // Non-older prepend fails atomically.
        assert_eq!(
            series.try_prepend_points(&[(0, Some(0.0))]),
            Err(ValueSeriesError::PrependNotOlder {
                timestamp: 0,
                first_timestamp: 0,
            })
        );
        assert_eq!((series.revision(), series.generation()), (4, 2));

        series.clear();
        assert!(series.is_empty());
        assert_eq!((series.revision(), series.generation()), (5, 3));
        // Clearing an already-empty series is a no-op.
        series.clear();
        assert_eq!((series.revision(), series.generation()), (5, 3));
    }

    #[test]
    fn value_series_first_last_timestamp_prepend_pop_truncate() {
        let mut series = ValueSeries::new();
        assert_eq!(series.first_timestamp(), None);
        assert_eq!(series.last_timestamp(), None);
        assert_eq!(series.pop(), None);
        series.truncate(5);
        assert_eq!((series.revision(), series.generation()), (0, 0));

        assert_eq!(series.try_prepend(20_000, Some(2.0)), Ok(0));
        assert_eq!(series.first_timestamp(), Some(20_000));
        assert_eq!(series.last_timestamp(), Some(20_000));
        assert_eq!((series.revision(), series.generation()), (1, 1));

        assert_eq!(series.try_prepend(10_000, None), Ok(0));
        assert_eq!(series.timestamps(), &[10_000, 20_000]);
        assert_eq!(series.values(), &[None, Some(2.0)]);
        assert_eq!((series.revision(), series.generation()), (2, 2));

        assert_eq!(
            series.try_prepend(10_000, Some(1.0)),
            Err(ValueSeriesError::PrependNotOlder {
                timestamp: 10_000,
                first_timestamp: 10_000,
            })
        );
        assert_eq!((series.revision(), series.generation()), (2, 2));

        series.try_append(30_000, Some(3.0)).unwrap();
        series.try_append(40_000, Some(4.0)).unwrap();
        assert_eq!((series.revision(), series.generation()), (4, 2));

        assert_eq!(series.pop(), Some((40_000, Some(4.0))));
        assert_eq!(series.last_timestamp(), Some(30_000));
        assert_eq!((series.revision(), series.generation()), (5, 3));

        // Truncating to >= len is a no-op.
        series.truncate(3);
        series.truncate(10);
        assert_eq!((series.revision(), series.generation()), (5, 3));

        series.truncate(1);
        assert_eq!(series.timestamps(), &[10_000]);
        assert_eq!(series.values(), &[None]);
        assert_eq!(series.first_timestamp(), Some(10_000));
        assert_eq!(series.last_timestamp(), Some(10_000));
        assert_eq!((series.revision(), series.generation()), (6, 4));
    }

    #[test]
    fn align_timestamps_handles_sparse_overlap_and_prepend() {
        let base = [10, 20, 30, 40, 50];
        let series = [5, 20, 35, 40, 60];
        let mut map = Vec::new();
        align_timestamps_to_base(&base, &series, &mut map);
        assert_eq!(map, vec![None, Some(1), None, Some(3), None]);

        // After prepending older bars to base, matching timestamps stay pinned.
        let prepended_base = [0, 5, 10, 20, 30, 40, 50];
        align_timestamps_to_base(&prepended_base, &series, &mut map);
        assert_eq!(map, vec![None, Some(0), None, Some(1), None, Some(3), None]);
    }
}

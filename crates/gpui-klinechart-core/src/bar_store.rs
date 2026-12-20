//! Columnar (structure-of-arrays) storage for time-ordered K-line bars.

use std::sync::atomic::{AtomicU64, Ordering};

use thiserror::Error;

use crate::bar::{Bar, BarError};

fn next_bar_store_id() -> u64 {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

/// Errors returned by [`BarStore`] mutations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum BarStoreError {
    /// The bar failed OHLCV validation.
    #[error("invalid bar: {0}")]
    InvalidBar(#[from] BarError),
    /// The timestamp is not greater than the last stored timestamp.
    #[error("timestamp {timestamp} is out of order relative to last timestamp {last_timestamp}")]
    OutOfOrder {
        /// Timestamp of the rejected bar.
        timestamp: i64,
        /// Timestamp currently stored at the tail of the store.
        last_timestamp: i64,
    },
    /// A prepended bar is not older than the current first stored bar.
    #[error("prepend timestamp {timestamp} must be older than first timestamp {first_timestamp}")]
    PrependNotOlder {
        /// Timestamp of the rejected prepend bar.
        timestamp: i64,
        /// Timestamp currently stored at the head of the store.
        first_timestamp: i64,
    },
    /// The requested batch would overflow the store's capacity calculation.
    #[error("bar store capacity overflow")]
    CapacityOverflow,
}

/// Outcome of [`BarStore::try_upsert_last`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LastUpdate {
    /// A new bar was appended at the returned index.
    Appended(usize),
    /// The existing tail bar at the returned index was replaced in place.
    Updated(usize),
}

/// Columnar storage for K-line bars with strictly increasing Unix millisecond timestamps.
///
/// Each field is stored in its own contiguous `Vec` so renderers and indicators
/// can scan one column without loading the others. All columns always have the
/// same length as [`BarStore::len`].
///
/// Two monotonic counters describe changes:
/// - [`BarStore::revision`] increments on every visible mutation;
/// - [`BarStore::generation`] increments only on structural resets
///   ([`BarStore::try_replace_all`], [`BarStore::clear`], [`BarStore::try_prepend_bars`]),
///   so consumers can clear full caches and recompute indicators while tail
///   updates stay incremental.
///
/// # Examples
///
/// ```
/// use gpui_klinechart_core::{Bar, BarStore};
///
/// let mut store = BarStore::new();
/// let bar = Bar::new(1, 10.0, 12.0, 9.0, 11.0, 100.0).expect("valid OHLCV");
/// store.try_append(bar).expect("newer timestamp");
/// assert_eq!(store.len(), 1);
/// assert_eq!(store.closes(), &[11.0]);
/// ```
#[derive(Debug)]
pub struct BarStore {
    id: u64,
    timestamps: Vec<i64>,
    opens: Vec<f64>,
    highs: Vec<f64>,
    lows: Vec<f64>,
    closes: Vec<f64>,
    volumes: Vec<f64>,
    revision: u64,
    generation: u64,
}

impl Default for BarStore {
    fn default() -> Self {
        Self {
            id: next_bar_store_id(),
            timestamps: Vec::new(),
            opens: Vec::new(),
            highs: Vec::new(),
            lows: Vec::new(),
            closes: Vec::new(),
            volumes: Vec::new(),
            revision: 0,
            generation: 0,
        }
    }
}

impl Clone for BarStore {
    fn clone(&self) -> Self {
        Self {
            id: next_bar_store_id(),
            timestamps: self.timestamps.clone(),
            opens: self.opens.clone(),
            highs: self.highs.clone(),
            lows: self.lows.clone(),
            closes: self.closes.clone(),
            volumes: self.volumes.clone(),
            revision: self.revision,
            generation: self.generation,
        }
    }
}

impl BarStore {
    /// Creates an empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates an empty store with preallocated capacity for every column.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            id: next_bar_store_id(),
            timestamps: Vec::with_capacity(capacity),
            opens: Vec::with_capacity(capacity),
            highs: Vec::with_capacity(capacity),
            lows: Vec::with_capacity(capacity),
            closes: Vec::with_capacity(capacity),
            volumes: Vec::with_capacity(capacity),
            revision: 0,
            generation: 0,
        }
    }

    /// Unique runtime identity of this store instance (never shared across
    /// distinct or cloned stores).
    #[must_use]
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Number of stored bars.
    #[must_use]
    pub fn len(&self) -> usize {
        self.timestamps.len()
    }

    /// Returns `true` when no bars are stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.timestamps.is_empty()
    }

    /// Revision counter incremented on every visible mutation (`try_append`,
    /// `try_upsert_last`, `try_append_bars`, `try_replace_all`, `try_prepend_bars`, `truncate`,
    /// `pop`, or a non-empty `clear`). Starts at `0`.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Generation counter incremented on structural resets (`try_replace_all`,
    /// `try_prepend_bars`, `truncate`, `pop`, or a non-empty `clear`) that
    /// change bar indexes or replace the whole series. In-place tail updates do
    /// not change it. Starts at `0`.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Timestamp column as a contiguous slice.
    #[must_use]
    pub fn timestamps(&self) -> &[i64] {
        &self.timestamps
    }

    /// Open-price column as a contiguous slice.
    #[must_use]
    pub fn opens(&self) -> &[f64] {
        &self.opens
    }

    /// High-price column as a contiguous slice.
    #[must_use]
    pub fn highs(&self) -> &[f64] {
        &self.highs
    }

    /// Low-price column as a contiguous slice.
    #[must_use]
    pub fn lows(&self) -> &[f64] {
        &self.lows
    }

    /// Close-price column as a contiguous slice.
    #[must_use]
    pub fn closes(&self) -> &[f64] {
        &self.closes
    }

    /// Volume column as a contiguous slice.
    #[must_use]
    pub fn volumes(&self) -> &[f64] {
        &self.volumes
    }

    /// Returns the bar at `index`, or `None` when out of bounds.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<Bar> {
        Some(Bar {
            timestamp: *self.timestamps.get(index)?,
            open: *self.opens.get(index)?,
            high: *self.highs.get(index)?,
            low: *self.lows.get(index)?,
            close: *self.closes.get(index)?,
            volume: *self.volumes.get(index)?,
        })
    }

    /// Returns the first bar, or `None` when empty.
    #[must_use]
    pub fn first(&self) -> Option<Bar> {
        self.get(0)
    }

    /// Returns the last bar, or `None` when empty.
    #[must_use]
    pub fn last(&self) -> Option<Bar> {
        self.get(self.len().checked_sub(1)?)
    }

    /// Returns the first timestamp, or `None` when empty.
    #[must_use]
    pub fn first_timestamp(&self) -> Option<i64> {
        self.timestamps.first().copied()
    }

    /// Returns the last timestamp, or `None` when empty.
    #[must_use]
    pub fn last_timestamp(&self) -> Option<i64> {
        self.timestamps.last().copied()
    }

    /// Iterates over all bars in timestamp order.
    pub fn iter(&self) -> BarIter<'_> {
        BarIter {
            store: self,
            index: 0,
        }
    }

    /// Replaces the entire series with `bars`, reusing column allocations.
    ///
    /// Timestamps must be strictly increasing and every bar must pass OHLCV
    /// validation. Validation happens before any mutation, so an error leaves
    /// the existing data and counters untouched. On success both
    /// [`BarStore::revision`] and [`BarStore::generation`] increment.
    ///
    /// # Errors
    ///
    /// Returns [`BarStoreError::InvalidBar`] if any bar fails OHLCV validation,
    /// or [`BarStoreError::OutOfOrder`] if timestamps are not strictly
    /// increasing.
    ///
    /// # Examples
    ///
    /// ```
    /// use gpui_klinechart_core::{Bar, BarStore};
    ///
    /// let bars = [
    ///     Bar::new(1, 10.0, 12.0, 9.0, 11.0, 100.0).expect("valid OHLCV"),
    ///     Bar::new(2, 11.0, 13.0, 10.0, 12.0, 150.0).expect("valid OHLCV"),
    /// ];
    /// let mut store = BarStore::new();
    /// store.try_replace_all(&bars).expect("valid series");
    /// assert_eq!(store.len(), 2);
    /// assert_eq!(store.generation(), 1);
    /// ```
    pub fn try_replace_all(&mut self, bars: &[Bar]) -> Result<(), BarStoreError> {
        validate_sequence(bars, None)?;
        self.replace_all_validated(bars);
        Ok(())
    }

    /// Replaces columns with an already validated strictly increasing batch.
    pub(crate) fn replace_all_validated(&mut self, bars: &[Bar]) {
        if bars.is_empty() && self.is_empty() {
            return;
        }
        self.clear_columns();
        self.reserve_columns(bars.len());
        for bar in bars {
            self.push_columns(*bar);
        }
        self.bump_revision();
        self.bump_generation();
    }

    /// Appends one validated bar with a timestamp strictly greater than the
    /// last stored timestamp.
    ///
    /// Use [`BarStore::try_upsert_last`] for live updates that may also replace the
    /// current tail bar, or [`BarStore::try_append_bars`] for a batch append.
    ///
    /// Returns the index of the appended bar.
    ///
    /// # Errors
    ///
    /// Returns [`BarStoreError::InvalidBar`] if OHLCV validation fails, or
    /// [`BarStoreError::OutOfOrder`] if `bar.timestamp` is not greater than the
    /// last stored timestamp.
    pub fn try_append(&mut self, bar: Bar) -> Result<usize, BarStoreError> {
        bar.validate()?;
        if let Some(last_timestamp) = self.last_timestamp()
            && bar.timestamp <= last_timestamp
        {
            return Err(BarStoreError::OutOfOrder {
                timestamp: bar.timestamp,
                last_timestamp,
            });
        }
        let index = self.len();
        self.push_columns(bar);
        self.bump_revision();
        Ok(index)
    }

    /// Prepends one validated bar with a timestamp strictly older than the
    /// first stored timestamp.
    ///
    /// Prepending shifts all existing indexes and increments both
    /// [`BarStore::revision`] and [`BarStore::generation`]; on an empty store it
    /// installs the bar at index `0`.
    ///
    /// # Errors
    ///
    /// Returns [`BarStoreError::InvalidBar`] if OHLCV validation fails, or
    /// [`BarStoreError::PrependNotOlder`] if `bar.timestamp` is not older than
    /// the current first timestamp.
    pub fn try_prepend(&mut self, bar: Bar) -> Result<usize, BarStoreError> {
        self.try_prepend_bars(std::slice::from_ref(&bar))?;
        Ok(0)
    }

    /// Appends a new bar or replaces the last bar when the timestamp matches.
    ///
    /// This is the live-update path: a forming candle keeps the same timestamp
    /// and replaces the tail in place, while a new bucket appends one bar.
    /// Timestamps older than the tail are rejected without mutation. Only
    /// [`BarStore::revision`] changes; [`BarStore::generation`] stays the same
    /// so downstream caches can update incrementally.
    ///
    /// # Errors
    ///
    /// Returns [`BarStoreError::InvalidBar`] if OHLCV validation fails, or
    /// [`BarStoreError::OutOfOrder`] if `bar.timestamp` is older than the last
    /// stored timestamp.
    pub fn try_upsert_last(&mut self, bar: Bar) -> Result<LastUpdate, BarStoreError> {
        bar.validate()?;
        match self.last_timestamp() {
            Some(last_timestamp) if bar.timestamp < last_timestamp => {
                Err(BarStoreError::OutOfOrder {
                    timestamp: bar.timestamp,
                    last_timestamp,
                })
            }
            Some(last_timestamp) if bar.timestamp == last_timestamp => {
                let index = self.len() - 1;
                self.write_columns(index, bar);
                self.bump_revision();
                Ok(LastUpdate::Updated(index))
            }
            _ => {
                let index = self.len();
                self.push_columns(bar);
                self.bump_revision();
                Ok(LastUpdate::Appended(index))
            }
        }
    }

    /// Atomically appends multiple validated bars after the current tail.
    ///
    /// All bars are validated before any mutation. Only [`BarStore::revision`]
    /// increments; existing indexes are unchanged, so [`BarStore::generation`]
    /// stays the same.
    ///
    /// # Errors
    ///
    /// Returns [`BarStoreError::InvalidBar`] if any bar fails OHLCV validation,
    /// or [`BarStoreError::OutOfOrder`] if the batch is not strictly increasing
    /// or starts at or before the current last timestamp.
    pub fn try_append_bars(&mut self, bars: &[Bar]) -> Result<(), BarStoreError> {
        if bars.is_empty() {
            return Ok(());
        }
        validate_sequence(bars, self.last_timestamp())?;
        self.reserve_columns(bars.len());
        for bar in bars {
            self.push_columns(*bar);
        }
        self.bump_revision();
        Ok(())
    }

    /// Prepends older history bars before the current first bar.
    ///
    /// `older` must be strictly increasing and its last timestamp must be older
    /// than the current first timestamp. Validation happens before allocation
    /// or mutation, so errors leave the store untouched. On success all
    /// existing bar indexes shift; both [`BarStore::revision`] and
    /// [`BarStore::generation`] increment. Prepending to an empty store simply
    /// installs the bars.
    ///
    /// # Errors
    ///
    /// Returns [`BarStoreError::InvalidBar`] if any history bar fails OHLCV
    /// validation, [`BarStoreError::OutOfOrder`] if `older` is not strictly
    /// increasing, or [`BarStoreError::PrependNotOlder`] if the newest prepended
    /// bar is not older than the current first timestamp.
    pub fn try_prepend_bars(&mut self, older: &[Bar]) -> Result<(), BarStoreError> {
        if older.is_empty() {
            return Ok(());
        }
        validate_sequence(older, None)?;
        if let Some(first_timestamp) = self.first_timestamp() {
            let newest_older = older[older.len() - 1].timestamp;
            if newest_older >= first_timestamp {
                return Err(BarStoreError::PrependNotOlder {
                    timestamp: newest_older,
                    first_timestamp,
                });
            }
        }

        let added = older.len();
        let Some(total) = self.len().checked_add(added) else {
            return Err(BarStoreError::CapacityOverflow);
        };
        let mut timestamps = Vec::with_capacity(total);
        let mut opens = Vec::with_capacity(total);
        let mut highs = Vec::with_capacity(total);
        let mut lows = Vec::with_capacity(total);
        let mut closes = Vec::with_capacity(total);
        let mut volumes = Vec::with_capacity(total);

        for bar in older {
            timestamps.push(bar.timestamp);
            opens.push(bar.open);
            highs.push(bar.high);
            lows.push(bar.low);
            closes.push(bar.close);
            volumes.push(bar.volume);
        }
        timestamps.extend_from_slice(&self.timestamps);
        opens.extend_from_slice(&self.opens);
        highs.extend_from_slice(&self.highs);
        lows.extend_from_slice(&self.lows);
        closes.extend_from_slice(&self.closes);
        volumes.extend_from_slice(&self.volumes);

        self.timestamps = timestamps;
        self.opens = opens;
        self.highs = highs;
        self.lows = lows;
        self.closes = closes;
        self.volumes = volumes;
        self.bump_revision();
        self.bump_generation();
        Ok(())
    }

    /// Keeps only the first `len` bars, dropping the rest.
    ///
    /// Does nothing (and does not bump any counter) when `len` is already at
    /// least [`BarStore::len`]. A non-empty truncation bumps both
    /// [`BarStore::revision`] and [`BarStore::generation`] because removing
    /// tail bars changes index alignment for incremental indicators.
    pub fn truncate(&mut self, len: usize) {
        if len >= self.len() {
            return;
        }
        self.timestamps.truncate(len);
        self.opens.truncate(len);
        self.highs.truncate(len);
        self.lows.truncate(len);
        self.closes.truncate(len);
        self.volumes.truncate(len);
        self.bump_revision();
        self.bump_generation();
    }

    /// Removes the last bar, or returns `None` when empty.
    ///
    /// Bumps both [`BarStore::revision`] and [`BarStore::generation`] because
    /// removing a tail bar changes index alignment for incremental indicators.
    pub fn pop(&mut self) -> Option<Bar> {
        let timestamp = self.timestamps.pop()?;
        // All mutating paths update every column together, so the remaining
        // columns are guaranteed to hold a matching element.
        let open = self.opens.pop().expect("column lengths stay in sync");
        let high = self.highs.pop().expect("column lengths stay in sync");
        let low = self.lows.pop().expect("column lengths stay in sync");
        let close = self.closes.pop().expect("column lengths stay in sync");
        let volume = self.volumes.pop().expect("column lengths stay in sync");
        self.bump_revision();
        self.bump_generation();
        Some(Bar {
            timestamp,
            open,
            high,
            low,
            close,
            volume,
        })
    }

    /// Removes all bars, preserving column allocations.
    ///
    /// A non-empty clear increments both [`BarStore::revision`] and
    /// [`BarStore::generation`]; clearing an already empty store is a no-op.
    pub fn clear(&mut self) {
        if self.is_empty() {
            return;
        }
        self.clear_columns();
        self.bump_revision();
        self.bump_generation();
    }

    fn clear_columns(&mut self) {
        self.timestamps.clear();
        self.opens.clear();
        self.highs.clear();
        self.lows.clear();
        self.closes.clear();
        self.volumes.clear();
    }

    fn reserve_columns(&mut self, additional: usize) {
        self.timestamps.reserve(additional);
        self.opens.reserve(additional);
        self.highs.reserve(additional);
        self.lows.reserve(additional);
        self.closes.reserve(additional);
        self.volumes.reserve(additional);
    }

    fn push_columns(&mut self, bar: Bar) {
        self.timestamps.push(bar.timestamp);
        self.opens.push(bar.open);
        self.highs.push(bar.high);
        self.lows.push(bar.low);
        self.closes.push(bar.close);
        self.volumes.push(bar.volume);
    }

    fn write_columns(&mut self, index: usize, bar: Bar) {
        self.timestamps[index] = bar.timestamp;
        self.opens[index] = bar.open;
        self.highs[index] = bar.high;
        self.lows[index] = bar.low;
        self.closes[index] = bar.close;
        self.volumes[index] = bar.volume;
    }

    fn bump_revision(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    fn bump_generation(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }
}

pub(crate) fn validate_sequence(
    bars: &[Bar],
    mut previous: Option<i64>,
) -> Result<(), BarStoreError> {
    for bar in bars {
        bar.validate()?;
        if let Some(last_timestamp) = previous
            && bar.timestamp <= last_timestamp
        {
            return Err(BarStoreError::OutOfOrder {
                timestamp: bar.timestamp,
                last_timestamp,
            });
        }
        previous = Some(bar.timestamp);
    }
    Ok(())
}

impl<'a> IntoIterator for &'a BarStore {
    type Item = Bar;
    type IntoIter = BarIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Iterator over the bars in a [`BarStore`], yielding owned [`Bar`] values.
#[derive(Debug, Clone)]
pub struct BarIter<'a> {
    store: &'a BarStore,
    index: usize,
}

impl Iterator for BarIter<'_> {
    type Item = Bar;

    fn next(&mut self) -> Option<Self::Item> {
        let bar = self.store.get(self.index)?;
        self.index += 1;
        Some(bar)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.store.len().saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for BarIter<'_> {}

#[cfg(test)]
mod tests {
    use super::{BarIter, BarStore, BarStoreError, LastUpdate};
    use crate::bar::{Bar, BarError};

    fn bar(timestamp: i64, close: f64) -> Bar {
        Bar::new(timestamp, close, close + 1.0, close - 1.0, close, 10.0).unwrap()
    }

    #[test]
    fn new_store_is_empty() {
        let store = BarStore::new();
        assert!(store.is_empty());
        assert_eq!(store.len(), 0);
        assert_eq!(store.revision(), 0);
        assert_eq!(store.generation(), 0);
        assert_eq!(store.first(), None);
        assert_eq!(store.last(), None);
        assert_eq!(store.first_timestamp(), None);
        assert_eq!(store.last_timestamp(), None);
        assert_eq!(store.get(0), None);
        assert!(store.timestamps().is_empty());
    }

    #[test]
    fn with_capacity_keeps_columns_empty() {
        let store = BarStore::with_capacity(8);
        assert!(store.is_empty());
        assert_eq!(store.revision(), 0);
        assert_eq!(store.generation(), 0);
    }

    #[test]
    fn try_append_stores_columns_in_order() {
        let mut store = BarStore::new();
        let first = bar(1, 10.0);
        let second = bar(2, 11.0);

        assert_eq!(store.try_append(first), Ok(0));
        assert_eq!(store.try_append(second), Ok(1));

        assert_eq!(store.len(), 2);
        assert_eq!(store.timestamps(), &[1, 2]);
        assert_eq!(store.opens(), &[10.0, 11.0]);
        assert_eq!(store.highs(), &[11.0, 12.0]);
        assert_eq!(store.lows(), &[9.0, 10.0]);
        assert_eq!(store.closes(), &[10.0, 11.0]);
        assert_eq!(store.volumes(), &[10.0, 10.0]);
        assert_eq!(store.first(), Some(first));
        assert_eq!(store.last(), Some(second));
        assert_eq!(store.first_timestamp(), Some(1));
        assert_eq!(store.last_timestamp(), Some(2));
        assert_eq!(store.revision(), 2);
        assert_eq!(store.generation(), 0);
    }

    #[test]
    fn try_append_rejects_non_increasing_timestamps() {
        let mut store = BarStore::new();
        store.try_append(bar(10, 10.0)).unwrap();

        for timestamp in [9, 10] {
            let err = store.try_append(bar(timestamp, 11.0)).unwrap_err();
            assert_eq!(
                err,
                BarStoreError::OutOfOrder {
                    timestamp,
                    last_timestamp: 10,
                }
            );
            assert_eq!(
                err.to_string(),
                format!("timestamp {timestamp} is out of order relative to last timestamp 10")
            );
        }
        // Rejected pushes leave the store untouched.
        assert_eq!(store.len(), 1);
        assert_eq!(store.revision(), 1);
        assert_eq!(store.generation(), 0);
    }

    #[test]
    fn try_append_validates_ohlcv_before_order() {
        let mut store = BarStore::new();
        store.try_append(bar(10, 10.0)).unwrap();
        let invalid = Bar {
            timestamp: 1,
            open: 10.0,
            high: 8.0,
            low: 9.0,
            close: 10.0,
            volume: 1.0,
        };
        assert_eq!(
            store.try_append(invalid).unwrap_err(),
            BarStoreError::InvalidBar(BarError::InvalidRange)
        );
        assert_eq!(store.len(), 1);
        assert_eq!(store.revision(), 1);
    }

    #[test]
    fn try_upsert_last_updates_tail_or_appends() {
        let mut store = BarStore::new();
        let first = bar(1, 10.0);
        assert_eq!(store.try_upsert_last(first), Ok(LastUpdate::Appended(0)));
        assert_eq!(store.revision(), 1);
        assert_eq!(store.generation(), 0);

        // Same timestamp replaces the tail in place.
        let updated = bar(1, 12.0);
        assert_eq!(store.try_upsert_last(updated), Ok(LastUpdate::Updated(0)));
        assert_eq!(store.len(), 1);
        assert_eq!(store.last(), Some(updated));
        assert_eq!(store.revision(), 2);
        assert_eq!(store.generation(), 0);

        // Newer timestamp appends.
        let second = bar(2, 13.0);
        assert_eq!(store.try_upsert_last(second), Ok(LastUpdate::Appended(1)));
        assert_eq!(store.len(), 2);
        assert_eq!(store.last(), Some(second));
        assert_eq!(store.revision(), 3);
        assert_eq!(store.generation(), 0);

        // Older timestamp is rejected without mutation.
        let err = store.try_upsert_last(bar(1, 9.0)).unwrap_err();
        assert_eq!(
            err,
            BarStoreError::OutOfOrder {
                timestamp: 1,
                last_timestamp: 2,
            }
        );
        assert_eq!(store.len(), 2);
        assert_eq!(store.revision(), 3);
        assert_eq!(store.generation(), 0);
    }

    #[test]
    fn try_upsert_last_rejects_invalid_bar() {
        let mut store = BarStore::new();
        let invalid = Bar {
            timestamp: 1,
            open: 10.0,
            high: 12.0,
            low: 9.0,
            close: 11.0,
            volume: f64::NAN,
        };
        assert_eq!(
            store.try_upsert_last(invalid).unwrap_err(),
            BarStoreError::InvalidBar(BarError::NonFinite)
        );
        assert!(store.is_empty());
        assert_eq!(store.revision(), 0);
        assert_eq!(store.generation(), 0);
    }

    #[test]
    fn try_replace_all_replaces_content_and_bumps_generation() {
        let mut store = BarStore::new();
        store.try_append(bar(100, 1.0)).unwrap();
        let revision = store.revision();
        let generation = store.generation();

        let bars = [bar(10, 20.0), bar(20, 21.0), bar(30, 22.0)];
        store.try_replace_all(&bars).unwrap();

        assert_eq!(store.len(), 3);
        assert_eq!(store.timestamps(), &[10, 20, 30]);
        assert_eq!(store.closes(), &[20.0, 21.0, 22.0]);
        assert_eq!(store.first_timestamp(), Some(10));
        assert_eq!(store.last_timestamp(), Some(30));
        assert_eq!(store.revision(), revision + 1);
        assert_eq!(store.generation(), generation + 1);

        let empty: [Bar; 0] = [];
        store.try_replace_all(&empty).unwrap();
        assert!(store.is_empty());
        assert_eq!(store.revision(), revision + 2);
        assert_eq!(store.generation(), generation + 2);
    }

    #[test]
    fn try_replace_all_is_atomic_on_error() {
        let mut store = BarStore::new();
        store
            .try_replace_all(&[bar(10, 20.0), bar(20, 21.0)])
            .unwrap();
        let revision = store.revision();
        let generation = store.generation();

        // Duplicate timestamp inside the new series.
        let invalid_order = [bar(30, 30.0), bar(30, 31.0)];
        assert_eq!(
            store.try_replace_all(&invalid_order),
            Err(BarStoreError::OutOfOrder {
                timestamp: 30,
                last_timestamp: 30,
            })
        );

        // Invalid OHLCV inside the new series.
        let mut invalid_bar = bar(40, 40.0);
        invalid_bar.volume = -1.0;
        assert_eq!(
            store.try_replace_all(&[bar(30, 30.0), invalid_bar]),
            Err(BarStoreError::InvalidBar(BarError::NegativeVolume))
        );

        // Old data and counters remain untouched.
        assert_eq!(store.timestamps(), &[10, 20]);
        assert_eq!(store.closes(), &[20.0, 21.0]);
        assert_eq!(store.revision(), revision);
        assert_eq!(store.generation(), generation);
    }

    #[test]
    fn try_append_bars_appends_atomically_without_generation_bump() {
        let mut store = BarStore::new();
        store.try_append(bar(1, 10.0)).unwrap();
        let revision = store.revision();
        let generation = store.generation();

        store
            .try_append_bars(&[bar(2, 11.0), bar(3, 12.0)])
            .unwrap();
        assert_eq!(store.timestamps(), &[1, 2, 3]);
        assert_eq!(store.closes(), &[10.0, 11.0, 12.0]);
        assert_eq!(store.revision(), revision + 1);
        assert_eq!(store.generation(), generation);

        // Empty batch is a no-op.
        store.try_append_bars(&[]).unwrap();
        assert_eq!(store.revision(), revision + 1);
        assert_eq!(store.generation(), generation);

        // A bad batch leaves the store and counters untouched.
        let bad = [bar(4, 14.0), bar(4, 15.0)];
        assert_eq!(
            store.try_append_bars(&bad),
            Err(BarStoreError::OutOfOrder {
                timestamp: 4,
                last_timestamp: 4,
            })
        );
        let overlap = [bar(3, 13.0), bar(4, 14.0)];
        assert_eq!(
            store.try_append_bars(&overlap),
            Err(BarStoreError::OutOfOrder {
                timestamp: 3,
                last_timestamp: 3,
            })
        );
        assert_eq!(store.timestamps(), &[1, 2, 3]);
        assert_eq!(store.revision(), revision + 1);
        assert_eq!(store.generation(), generation);
    }

    #[test]
    fn try_prepend_bars_prepends_and_bumps_generation() {
        let mut store = BarStore::new();
        store.try_append(bar(10, 10.0)).unwrap();
        store.try_append(bar(20, 20.0)).unwrap();
        let revision = store.revision();
        let generation = store.generation();

        store.try_prepend_bars(&[bar(1, 1.0), bar(5, 5.0)]).unwrap();

        assert_eq!(store.timestamps(), &[1, 5, 10, 20]);
        assert_eq!(store.closes(), &[1.0, 5.0, 10.0, 20.0]);
        assert_eq!(store.first_timestamp(), Some(1));
        assert_eq!(store.last_timestamp(), Some(20));
        assert_eq!(store.revision(), revision + 1);
        assert_eq!(store.generation(), generation + 1);

        // Empty history is a no-op.
        store.try_prepend_bars(&[]).unwrap();
        assert_eq!(store.revision(), revision + 1);
        assert_eq!(store.generation(), generation + 1);
    }

    #[test]
    fn try_prepend_bars_rejects_overlap_or_unordered_history() {
        let mut store = BarStore::new();
        store.try_replace_all(&[bar(10, 10.0)]).unwrap();
        let revision = store.revision();
        let generation = store.generation();

        assert_eq!(
            store.try_prepend_bars(&[bar(5, 5.0), bar(10, 10.0)]),
            Err(BarStoreError::PrependNotOlder {
                timestamp: 10,
                first_timestamp: 10,
            })
        );
        assert_eq!(
            store.try_prepend_bars(&[bar(5, 5.0), bar(4, 4.0)]),
            Err(BarStoreError::OutOfOrder {
                timestamp: 4,
                last_timestamp: 5,
            })
        );

        let mut invalid = bar(1, 1.0);
        invalid.high = 0.0;
        assert_eq!(
            store.try_prepend_bars(&[invalid]),
            Err(BarStoreError::InvalidBar(BarError::InvalidRange))
        );

        assert_eq!(store.timestamps(), &[10]);
        assert_eq!(store.revision(), revision);
        assert_eq!(store.generation(), generation);
    }

    #[test]
    fn prepend_single_bar_requires_older_timestamp() {
        let mut store = BarStore::new();
        store.try_append(bar(10, 10.0)).unwrap();
        store.try_append(bar(20, 20.0)).unwrap();
        let revision = store.revision();
        let generation = store.generation();

        assert_eq!(store.try_prepend(bar(5, 5.0)), Ok(0));
        assert_eq!(store.timestamps(), &[5, 10, 20]);
        assert_eq!(store.closes(), &[5.0, 10.0, 20.0]);
        assert_eq!(store.revision(), revision + 1);
        assert_eq!(store.generation(), generation + 1);

        let err = store.try_prepend(bar(5, 6.0)).unwrap_err();
        assert_eq!(
            err,
            BarStoreError::PrependNotOlder {
                timestamp: 5,
                first_timestamp: 5,
            }
        );
        assert_eq!(store.timestamps(), &[5, 10, 20]);
        assert_eq!(store.revision(), revision + 1);
        assert_eq!(store.generation(), generation + 1);

        let mut empty = BarStore::new();
        assert_eq!(empty.try_prepend(bar(1, 1.0)), Ok(0));
        assert_eq!(empty.timestamps(), &[1]);
        assert_eq!(empty.revision(), 1);
        assert_eq!(empty.generation(), 1);
    }

    #[test]
    fn try_prepend_bars_installs_into_empty_store() {
        let mut store = BarStore::new();
        store.try_prepend_bars(&[bar(1, 1.0), bar(2, 2.0)]).unwrap();
        assert_eq!(store.timestamps(), &[1, 2]);
        assert_eq!(store.revision(), 1);
        assert_eq!(store.generation(), 1);
    }

    #[test]
    fn replace_all_with_empty_on_empty_store_is_noop() {
        let mut store = BarStore::new();
        let revision = store.revision();
        let generation = store.generation();
        store.try_replace_all(&[]).unwrap();
        assert_eq!(store.revision(), revision);
        assert_eq!(store.generation(), generation);
    }

    #[test]
    fn truncate_and_pop_update_all_columns() {
        let mut store = BarStore::new();
        for timestamp in 1..=4 {
            store.try_append(bar(timestamp, timestamp as f64)).unwrap();
        }
        let revision = store.revision();
        let generation = store.generation();

        store.truncate(2);
        assert_eq!(store.len(), 2);
        assert_eq!(store.timestamps(), &[1, 2]);
        assert_eq!(store.closes(), &[1.0, 2.0]);
        assert_eq!(store.revision(), revision + 1);
        assert_eq!(store.generation(), generation + 1);

        // Truncating to the same or larger length is a no-op.
        store.truncate(2);
        store.truncate(10);
        assert_eq!(store.revision(), revision + 1);

        let popped = store.pop().expect("second bar exists");
        assert_eq!(popped, bar(2, 2.0));
        assert_eq!(store.len(), 1);
        assert_eq!(store.revision(), revision + 2);
        assert_eq!(store.generation(), generation + 2);

        store.clear();
        assert!(store.is_empty());
        assert_eq!(store.revision(), revision + 3);
        assert_eq!(store.generation(), generation + 3);
        assert!(store.timestamps().is_empty());
        assert!(store.opens().is_empty());
        assert!(store.highs().is_empty());
        assert!(store.lows().is_empty());
        assert!(store.closes().is_empty());
        assert!(store.volumes().is_empty());

        // Empty clear/pop are no-ops.
        store.clear();
        assert_eq!(store.pop(), None);
        assert_eq!(store.revision(), revision + 3);
        assert_eq!(store.generation(), generation + 3);
    }

    #[test]
    fn get_out_of_bounds_returns_none() {
        let mut store = BarStore::new();
        store.try_append(bar(1, 10.0)).unwrap();
        assert_eq!(store.get(0), Some(bar(1, 10.0)));
        assert_eq!(store.get(1), None);
        assert_eq!(store.get(usize::MAX), None);
    }

    #[test]
    fn iter_yields_all_bars_with_exact_size() {
        let mut store = BarStore::new();
        for timestamp in 1..=3 {
            store.try_append(bar(timestamp, timestamp as f64)).unwrap();
        }

        let iter = store.iter();
        assert_eq!(iter.len(), 3);
        let collected: Vec<Bar> = iter.collect();
        assert_eq!(collected, vec![bar(1, 1.0), bar(2, 2.0), bar(3, 3.0)]);

        // `&BarStore` also iterates via IntoIterator.
        let via_into: Vec<Bar> = (&store).into_iter().collect();
        assert_eq!(via_into, collected);

        let empty: Vec<Bar> = BarStore::new().iter().collect();
        assert!(empty.is_empty());
    }

    #[test]
    fn iterator_type_is_reusable_after_clone() {
        let mut store = BarStore::new();
        store.try_append(bar(1, 10.0)).unwrap();
        let iter: BarIter<'_> = store.iter();
        let cloned = iter.clone();
        assert_eq!(iter.count(), 1);
        assert_eq!(cloned.count(), 1);
    }

    #[test]
    fn error_source_chains_to_bar_error() {
        use std::error::Error;

        let err = BarStoreError::InvalidBar(BarError::NegativeVolume);
        assert_eq!(err.to_string(), "invalid bar: volume must be non-negative");
        assert!(err.source().is_some());

        let out_of_order = BarStoreError::from(BarError::NonFinite);
        assert_eq!(out_of_order, BarStoreError::InvalidBar(BarError::NonFinite));
        assert!(out_of_order.source().is_some());

        let order_err = BarStoreError::OutOfOrder {
            timestamp: 1,
            last_timestamp: 2,
        };
        assert!(order_err.source().is_none());

        let prepend_err = BarStoreError::PrependNotOlder {
            timestamp: 5,
            first_timestamp: 10,
        };
        assert_eq!(
            prepend_err.to_string(),
            "prepend timestamp 5 must be older than first timestamp 10"
        );
        assert!(prepend_err.source().is_none());
    }
}

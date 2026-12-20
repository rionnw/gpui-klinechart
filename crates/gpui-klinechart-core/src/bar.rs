//! Single K-line bar type and OHLCV validation.

use thiserror::Error;

/// Price and volume data for one time bucket.
///
/// Timestamps are Unix milliseconds (`i64`); ordering is the core requirement.
/// The UI layer's built-in time labels interpret them as Unix milliseconds
/// (with sub-second, second, minute, hour, day, month, and year tick weights),
/// and hosts needing custom formatting can supply `ChartStyle::time_formatter`.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "BarSerde"))]
pub struct Bar {
    /// Unix millisecond timestamp for this bar; ordering is defined by [`BarStore`](crate::BarStore).
    pub timestamp: i64,
    /// First traded price in the bucket.
    pub open: f64,
    /// Highest traded price in the bucket.
    pub high: f64,
    /// Lowest traded price in the bucket.
    pub low: f64,
    /// Last traded price in the bucket.
    pub close: f64,
    /// Traded volume in the bucket; must be non-negative and finite.
    pub volume: f64,
}

/// Reasons a [`Bar`] fails OHLCV validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum BarError {
    /// At least one of `open`, `high`, `low`, `close`, or `volume` is NaN or
    /// infinite.
    #[error("OHLCV values must be finite")]
    NonFinite,
    /// `volume` is negative.
    #[error("volume must be non-negative")]
    NegativeVolume,
    /// `high` is below `low`, or `open`/`close` lie outside `[low, high]`.
    #[error("high must be >= low and open/close must lie within [low, high]")]
    InvalidRange,
}

impl Bar {
    /// Creates a bar after checking the OHLCV invariants.
    ///
    /// # Errors
    ///
    /// Returns [`BarError`] when any price/volume is non-finite, `volume` is
    /// negative, or the high/low range does not contain `open` and `close`.
    ///
    /// # Examples
    ///
    /// ```
    /// use gpui_klinechart_core::Bar;
    ///
    /// let bar = Bar::new(1, 10.0, 12.0, 9.0, 11.0, 100.0).expect("valid OHLCV");
    /// assert_eq!(bar.close, 11.0);
    /// ```
    pub fn new(
        timestamp: i64,
        open: f64,
        high: f64,
        low: f64,
        close: f64,
        volume: f64,
    ) -> Result<Self, BarError> {
        let bar = Self {
            timestamp,
            open,
            high,
            low,
            close,
            volume,
        };
        bar.validate()?;
        Ok(bar)
    }

    /// Validates the OHLCV invariants without allocating.
    ///
    /// # Errors
    ///
    /// Returns [`BarError`] under the same conditions as [`Bar::new`].
    pub fn validate(&self) -> Result<(), BarError> {
        if !self.open.is_finite()
            || !self.high.is_finite()
            || !self.low.is_finite()
            || !self.close.is_finite()
            || !self.volume.is_finite()
        {
            return Err(BarError::NonFinite);
        }
        if self.volume < 0.0 {
            return Err(BarError::NegativeVolume);
        }
        let range_is_valid = self.high >= self.low
            && self.open >= self.low
            && self.open <= self.high
            && self.close >= self.low
            && self.close <= self.high;
        if !range_is_valid {
            return Err(BarError::InvalidRange);
        }
        Ok(())
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
struct BarSerde {
    timestamp: i64,
    open: f64,
    high: f64,
    low: f64,
    close: f64,
    volume: f64,
}

#[cfg(feature = "serde")]
impl TryFrom<BarSerde> for Bar {
    type Error = BarError;

    fn try_from(raw: BarSerde) -> Result<Self, Self::Error> {
        Self::new(
            raw.timestamp,
            raw.open,
            raw.high,
            raw.low,
            raw.close,
            raw.volume,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Bar, BarError};

    fn valid_bar() -> Bar {
        Bar::new(100, 10.0, 12.0, 9.0, 11.0, 500.0).unwrap()
    }

    #[test]
    fn accepts_valid_ohlcv() {
        let bar = valid_bar();
        assert_eq!(bar.timestamp, 100);
        assert_eq!(bar.open, 10.0);
        assert_eq!(bar.high, 12.0);
        assert_eq!(bar.low, 9.0);
        assert_eq!(bar.close, 11.0);
        assert_eq!(bar.volume, 500.0);
    }

    #[test]
    fn accepts_flat_bar_and_zero_volume() {
        // A bar with no movement is valid, and zero volume is allowed.
        let bar = Bar::new(1, 10.0, 10.0, 10.0, 10.0, 0.0).unwrap();
        assert_eq!(bar.high, bar.low);
        assert_eq!(bar.volume, 0.0);
    }

    #[test]
    fn rejects_non_finite_values() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                Bar::new(1, bad, 12.0, 9.0, 11.0, 1.0).unwrap_err(),
                BarError::NonFinite
            );
            assert_eq!(
                Bar::new(1, 10.0, bad, 9.0, 11.0, 1.0).unwrap_err(),
                BarError::NonFinite
            );
            assert_eq!(
                Bar::new(1, 10.0, 12.0, bad, 11.0, 1.0).unwrap_err(),
                BarError::NonFinite
            );
            assert_eq!(
                Bar::new(1, 10.0, 12.0, 9.0, bad, 1.0).unwrap_err(),
                BarError::NonFinite
            );
            assert_eq!(
                Bar::new(1, 10.0, 12.0, 9.0, 11.0, bad).unwrap_err(),
                BarError::NonFinite
            );
        }
    }

    #[test]
    fn rejects_negative_volume() {
        let err = Bar::new(1, 10.0, 12.0, 9.0, 11.0, -0.1).unwrap_err();
        assert_eq!(err, BarError::NegativeVolume);
        assert_eq!(err.to_string(), "volume must be non-negative");
    }

    #[test]
    fn rejects_inverted_or_inconsistent_range() {
        // high < low
        assert_eq!(
            Bar::new(1, 10.0, 8.0, 9.0, 10.0, 1.0).unwrap_err(),
            BarError::InvalidRange
        );
        // open above high
        assert_eq!(
            Bar::new(1, 13.0, 12.0, 9.0, 11.0, 1.0).unwrap_err(),
            BarError::InvalidRange
        );
        // close below low
        assert_eq!(
            Bar::new(1, 10.0, 12.0, 9.0, 8.0, 1.0).unwrap_err(),
            BarError::InvalidRange
        );
    }

    #[test]
    fn validate_matches_constructor() {
        let mut bar = valid_bar();
        bar.high = 8.0;
        assert_eq!(bar.validate().unwrap_err(), BarError::InvalidRange);
    }

    #[test]
    fn error_messages_are_specific() {
        assert_eq!(
            BarError::NonFinite.to_string(),
            "OHLCV values must be finite"
        );
        assert_eq!(
            BarError::InvalidRange.to_string(),
            "high must be >= low and open/close must lie within [low, high]"
        );
    }
}

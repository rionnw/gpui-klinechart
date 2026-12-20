//! `gpui-klinechart-core` — framework-agnostic K-line engine.
//!
//! This crate is the pure model/math layer behind `gpui-klinechart`. It owns
//! the data model and coordinate projections — columnar bar storage, generic
//! scalar [`ValueSeries`], time/value scales and projections, and view-time
//! filtering — while leaving indicators, overlays, rendering, and windowing to
//! upper crates.
//! Keeping the engine UI-free lets the same model back GPUI views, headless
//! tests, and background analytics crates.
//!
//! # Invariants
//!
//! - No `gpui-kit`, `gpui`, or UI framework dependency (enforced by
//!   `scripts/check-boundaries.py`); `thiserror` is the only required
//!   third-party dependency, with optional default-off `serde` support.
//! - Timestamps across the workspace are Unix milliseconds (`i64`).
//! - No network, storage, runtime, broker, or product-specific dependency.
//! - No known panics on malformed or untrusted input; fallible public APIs
//!   return `Result` and internal invariants use `debug_assert!`.
//!
//! # Concurrency
//!
//! Model types target a single UI thread: `Rc`/`RefCell` may be used internally
//! where the interaction model requires it. Any such thread-affinity constraint
//! is documented at the API boundary.
//!
//! # Stability
//!
//! The crate is under active development (`0.1.0`); public APIs are not
//! stable before `1.0.0`.

// Deny unsafe operations inside `unsafe fn` across the crate; new `unsafe`
// blocks require review.
#![forbid(unsafe_op_in_unsafe_fn)]
#![cfg_attr(docsrs, feature(doc_cfg))]

mod bar;
mod bar_store;
mod chart_model;
mod time_scale;
mod value_scale;
mod value_series;

pub use bar::{Bar, BarError};
pub use bar_store::{BarIter, BarStore, BarStoreError, LastUpdate};
pub use chart_model::{ChartModel, ChartModelError};
pub use time_scale::{TimeProjection, TimeScale, TimeScaleError, TimeTickWeight, civil_time_parts};
pub use value_scale::{ValueProjection, ValueScale, ValueScaleError, ValueScaleMode};
pub use value_series::{
    ValueConstraint, ValueSeries, ValueSeriesError, align_timestamps_to_base, fitted_value_range,
};

#[cfg(all(test, feature = "serde"))]
mod serde_tests {
    use super::{Bar, TimeTickWeight, ValueConstraint, ValueScaleMode};

    #[test]
    fn core_types_round_trip_json() {
        let bar = Bar::new(1_767_225_600_000, 100.0, 105.5, 99.0, 104.25, 250.0).unwrap();
        let json = serde_json::to_string(&bar).unwrap();
        let decoded: Bar = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, bar);

        for mode in [
            ValueScaleMode::Linear,
            ValueScaleMode::Logarithmic,
            ValueScaleMode::Percentage,
            ValueScaleMode::IndexedTo100,
        ] {
            let s = serde_json::to_string(&mode).unwrap();
            assert_eq!(serde_json::from_str::<ValueScaleMode>(&s).unwrap(), mode);
        }

        for constraint in [ValueConstraint::Any, ValueConstraint::NonNegative] {
            let s = serde_json::to_string(&constraint).unwrap();
            assert_eq!(
                serde_json::from_str::<ValueConstraint>(&s).unwrap(),
                constraint
            );
        }

        for weight in [
            TimeTickWeight::Millisecond1,
            TimeTickWeight::Second,
            TimeTickWeight::Minute1,
            TimeTickWeight::Hour1,
            TimeTickWeight::Day,
            TimeTickWeight::Month,
            TimeTickWeight::Year,
        ] {
            let s = serde_json::to_string(&weight).unwrap();
            assert_eq!(serde_json::from_str::<TimeTickWeight>(&s).unwrap(), weight);
        }
    }

    #[test]
    fn bar_deserialize_rejects_invalid_ohlcv() {
        // high < low
        assert!(
            serde_json::from_str::<Bar>(
                r#"{"timestamp":1,"open":10.0,"high":8.0,"low":9.0,"close":9.5,"volume":1.0}"#
            )
            .is_err()
        );
        // negative volume
        assert!(
            serde_json::from_str::<Bar>(
                r#"{"timestamp":1,"open":10.0,"high":12.0,"low":9.0,"close":11.0,"volume":-1.0}"#
            )
            .is_err()
        );
        // open outside [low, high]
        assert!(
            serde_json::from_str::<Bar>(
                r#"{"timestamp":1,"open":13.0,"high":12.0,"low":9.0,"close":11.0,"volume":1.0}"#
            )
            .is_err()
        );
    }
}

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
//!   `scripts/check-boundaries.py`); `thiserror` is the only allowed third-party
//!   dependency.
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
//! The crate is under active development (`0.1.0-alpha`); public APIs are not
//! stable before `1.0.0`.

// Deny unsafe operations inside `unsafe fn` across the crate; new `unsafe`
// blocks require review.
#![forbid(unsafe_op_in_unsafe_fn)]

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

/// Returns the crate version compiled into this build.
///
/// The value is captured from `CARGO_PKG_VERSION` at compile time, so it always
/// matches the package version in `Cargo.toml`.
///
/// # Examples
///
/// ```
/// use gpui_klinechart_core::crate_version;
///
/// assert!(!crate_version().is_empty());
/// ```
#[must_use]
pub fn crate_version() -> &'static str {
    // Resolved by Cargo at compile time; no runtime lookup or allocation.
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::crate_version;

    // Smoke test for the scaffold: `crate_version` must expose the non-empty
    // package version so downstream diagnostics can report it.
    #[test]
    fn version_is_not_empty() {
        assert!(!crate_version().is_empty());
    }
}

//! `gpui-klinechart` — standalone, cross-platform GPUI K-line chart component
//! library.
//!
//! This crate is the GPUI layer built on top of `gpui-klinechart-core`: it adds
//! the renderer, input handling, and the public style system. Its API is
//! platform-agnostic and relies on GPUI for windowing and GPU rendering on each
//! supported desktop platform, so consumers use the same Rust code everywhere.
//!
//! # Planned public surface
//!
//! - K-line chart widget backed by the pure core model
//! - Public `ChartStyle` / `ChartStyleOverrides` and built-in dark/light themes
//! - Extension contracts for custom series, primitives, and studies
//! - Optional `analytics` feature for payoff / vol curve / equity charts
//!
//! # Invariants
//!
//! - Only `gpui-klinechart-core` and `gpui-kit` (without the `component`
//!   feature) may be normal dependencies; never `gpui-component` or other UI
//!   component libraries.
//! - Visual styling is injected explicitly through public style types; the
//!   library never reads host application theme globals.
//!
//! # Stability
//!
//! Early development: APIs are not stable before `1.0.0`.

// Deny unsafe operations inside `unsafe fn` across the crate; new `unsafe`
// blocks require review.
#![forbid(unsafe_op_in_unsafe_fn)]

// Re-export the pure engine as `gpui_klinechart::core` so downstream crates can
// use model types without adding a separate dependency. This re-export does not
// pull in any GPUI or UI component crate.
pub use gpui_klinechart_core as core;

/// Returns the crate version compiled into this build.
///
/// The value is captured from `CARGO_PKG_VERSION` at compile time, so it always
/// matches the package version in `Cargo.toml`.
///
/// # Examples
///
/// ```
/// use gpui_klinechart::crate_version;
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

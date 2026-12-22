//! `gpui-klinechart-charts` — standalone companion financial charts built
//! alongside `gpui-klinechart`.
//!
//! These widgets are intentionally separate from the interactive `KLineChart`
//! entity so hosts can embed lightweight, stateless visualizations directly in
//! tables, watchlists, and dense dashboards without spinning up a chart model
//! or overlay runtime.
//!
//! # Features
//!
//! - `sparkline` (enabled by default): stateless transparent `Sparkline`
//!   element, `SparklineStyle`, and low-level `paint_sparkline` renderer.
//! - `serde` (disabled by default): enables serialization for style structs
//!   (forwarding `gpui-klinechart/serde`).
//! - Planned future modules: `treemap` and `depth`.
//!
//! # Example
//!
//! ```
//! # #[cfg(feature = "sparkline")]
//! # {
//! use gpui_klinechart::TrendPalette;
//! use gpui_klinechart_charts::{SparklineStyle, sparkline};
//!
//! let prices = [100.0, 101.2, 100.8, 102.5, 103.1];
//! let style = SparklineStyle::area_for_change(3.1, TrendPalette::green_up_dark())
//!     .with_total_slots(10);
//! assert!(style.validate().is_ok());
//!
//! let _element = sparkline(prices, style);
//! # }
//! ```

#![forbid(unsafe_op_in_unsafe_fn)]
#![cfg_attr(docsrs, feature(doc_cfg))]

mod error;

#[cfg(feature = "sparkline")]
pub mod sparkline;

pub use error::ChartsError;
#[cfg(feature = "sparkline")]
pub use sparkline::{Sparkline, SparklineDownsample, SparklineStyle, paint_sparkline, sparkline};

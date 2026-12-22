//! `gpui-klinechart-charts` — standalone companion financial charts built
//! alongside `gpui-klinechart`.
//!
//! These widgets are intentionally separate from the interactive `KLineChart`
//! entity so hosts can embed purpose-built financial visualizations directly in
//! watchlists, dashboards, backtest reports, and order-book panels without
//! spinning up a K-line model or overlay runtime.
//!
//! # Features
//!
//! - `sparkline` (default): stateless transparent `Sparkline` element,
//!   `SparklineStyle`, and low-level `paint_sparkline` renderer.
//! - `treemap` (default): squarified market/portfolio treemap chart.
//! - `equity` (default): equity/return curve and linked underwater drawdown chart.
//! - `depth` (default): order-book market depth chart.
//! - `heatmap` (default): monthly and daily calendar returns heatmap chart.
//! - `term-structure` (default): term structure, yield curve, and IV smile chart.
//! - `serde` (disabled by default): enables serialization for style and data
//!   structs (forwarding `gpui-klinechart/serde`).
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

mod color_scale;
mod error;
#[cfg(any(
    feature = "sparkline",
    feature = "treemap",
    feature = "equity",
    feature = "depth",
    feature = "heatmap",
    feature = "term-structure"
))]
mod render_util;

#[cfg(feature = "depth")]
pub mod depth;
#[cfg(feature = "equity")]
pub mod equity;
#[cfg(feature = "heatmap")]
pub mod heatmap;
#[cfg(feature = "sparkline")]
pub mod sparkline;
#[cfg(feature = "term-structure")]
pub mod term_structure;
#[cfg(feature = "treemap")]
pub mod treemap;

pub use color_scale::DivergingColorScale;
pub use error::ChartsError;
#[cfg(feature = "sparkline")]
pub use sparkline::{Sparkline, SparklineDownsample, SparklineStyle, paint_sparkline, sparkline};

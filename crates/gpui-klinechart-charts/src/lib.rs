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
//! - `sparkline` (default): stateless transparent [`Sparkline`] element,
//!   [`SparklineStyle`], [`SparklineDownsample`], and [`paint_sparkline`].
//! - `treemap` (default): squarified market/portfolio treemap layout,
//!   [`paint_treemap`], and interactive [`TreemapChart`].
//! - `equity` (default): equity/return curve math helpers,
//!   [`paint_equity_curve`], and interactive [`EquityCurveChart`] with linked
//!   underwater drawdown and range measurement.
//! - `depth` (default): order-book depth curve aggregation,
//!   [`paint_depth_chart`], and interactive [`DepthChart`].
//! - `heatmap` (default): monthly and daily calendar returns heatmap,
//!   [`monthly_returns_from_daily`], [`paint_returns_heatmap`], and interactive
//!   [`ReturnsHeatmapChart`].
//! - `term-structure` (default): yield curve, futures term structure, and IV
//!   smile chart with Fritsch–Carlson [`sample_monotone_cubic`],
//!   [`paint_term_structure`], and interactive [`TermStructureChart`].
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

#[cfg(feature = "depth")]
pub use depth::{
    DepthChart, DepthCumulativePoint, DepthCurve, DepthHoverInfo, DepthLevel, DepthSide,
    DepthStyle, DepthValueMode, compute_depth_curve, paint_depth_chart,
};
#[cfg(feature = "equity")]
pub use equity::{
    DrawdownSummary, EquityCurveChart, EquityCurveStyle, EquityFillMode, EquityHoverState,
    EquityPoint, EquitySelection, EquitySeries, EquitySeriesRole, PeriodMetrics,
    compute_period_metrics, cumulative_returns_from_nav, excess_returns, paint_equity_curve,
    underwater_drawdown,
};
#[cfg(feature = "heatmap")]
pub use heatmap::{
    DailyReturnCell, HeatmapCellHit, HeatmapStyle, MonthlyReturnCell, ReturnsHeatmapChart,
    ReturnsHeatmapData, monthly_returns_from_daily, paint_returns_heatmap,
};
#[cfg(feature = "sparkline")]
pub use sparkline::{Sparkline, SparklineDownsample, SparklineStyle, paint_sparkline, sparkline};
#[cfg(feature = "term-structure")]
pub use term_structure::{
    CurveInterpolation, TermHoverInfo, TermPoint, TermReferenceX, TermSeries, TermStructureChart,
    TermStructureStyle, TermXAxisMode, paint_term_structure, sample_monotone_cubic,
};
#[cfg(feature = "treemap")]
pub use treemap::{
    TreemapChart, TreemapLayout, TreemapNode, TreemapRect, TreemapStyle, TreemapTile,
    compute_treemap_layout, paint_treemap,
};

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
//! - `payoff` (default): multi-leg option payoff/P&L chart with custom legs,
//!   strategy constructors, zero-dep BSM, Greeks, expected-move bands,
//!   [`compute_payoff_summary`], [`paint_option_payoff`], and interactive
//!   [`OptionPayoffChart`].
//! - `allocation` (default): portfolio donut allocation and diverging
//!   long/short exposure bar chart with [`compute_allocation_layout`],
//!   [`paint_allocation`], and interactive [`AllocationChart`].
//! - `distribution` (default): return distribution histogram with Normal PDF,
//!   Silverman KDE, historical VaR/CVaR ([`compute_distribution`],
//!   [`paint_return_distribution`], and interactive [`ReturnDistributionChart`]).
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
    feature = "term-structure",
    feature = "payoff",
    feature = "allocation",
    feature = "distribution"
))]
mod render_util;

#[cfg(feature = "allocation")]
pub mod allocation;
#[cfg(feature = "depth")]
pub mod depth;
#[cfg(feature = "distribution")]
pub mod distribution;
#[cfg(feature = "equity")]
pub mod equity;
#[cfg(feature = "heatmap")]
pub mod heatmap;
#[cfg(feature = "payoff")]
pub mod payoff;
#[cfg(feature = "sparkline")]
pub mod sparkline;
#[cfg(feature = "term-structure")]
pub mod term_structure;
#[cfg(feature = "treemap")]
pub mod treemap;

pub use color_scale::DivergingColorScale;
pub use error::ChartsError;

#[cfg(feature = "allocation")]
pub use allocation::{
    AllocationChart, AllocationEvent, AllocationHoverInfo, AllocationItem, AllocationLayout,
    AllocationLayoutMode, AllocationSlice, AllocationStyle, compute_allocation_layout,
    paint_allocation, paint_allocation_with_cache,
};
#[cfg(feature = "depth")]
pub use depth::{
    DepthChart, DepthChartEvent, DepthCumulativePoint, DepthCurve, DepthHoverInfo, DepthLevel,
    DepthSide, DepthStyle, DepthValueMode, compute_depth_curve, paint_depth_chart,
};
#[cfg(feature = "distribution")]
pub use distribution::{
    DistributionData, DistributionHoverInfo, DistributionOverlayMode, DistributionStats,
    HistogramBin, ReturnDistributionChart, ReturnDistributionEvent, ReturnDistributionStyle,
    VarMetric, compute_distribution, paint_distribution_data, paint_return_distribution,
    paint_return_distribution_with_cache,
};
#[cfg(feature = "equity")]
pub use equity::{
    DrawdownSummary, EquityCurveChart, EquityCurveEvent, EquityCurveStyle, EquityFillMode,
    EquityHoverState, EquityPoint, EquitySelection, EquitySeries, EquitySeriesRole, PeriodMetrics,
    compute_period_metrics, cumulative_returns_from_nav, excess_returns, paint_equity_curve,
    underwater_drawdown,
};
#[cfg(feature = "heatmap")]
pub use heatmap::{
    DailyReturnCell, HeatmapCellHit, HeatmapStyle, MonthlyReturnCell, ReturnsHeatmapChart,
    ReturnsHeatmapData, ReturnsHeatmapEvent, monthly_returns_from_daily, paint_returns_heatmap,
};
#[cfg(feature = "payoff")]
pub use payoff::{
    OptionGreeks, OptionPayoffChart, OptionPayoffEvent, OptionPayoffStyle, OptionRight,
    PayoffCurve, PayoffEvalParams, PayoffHoverInfo, PayoffLeg, PayoffLimit, PayoffPlotMetric,
    PayoffReferenceLine, PayoffScenarioPoint, PayoffSummary, bear_put_spread, bsm_price_and_greeks,
    bull_call_spread, compute_payoff_summary, covered_call, default_price_range,
    evaluate_payoff_scenarios, expiration_pnl_at, iron_condor, long_butterfly, long_call,
    long_straddle, long_strangle, paint_option_payoff, paint_option_payoff_with_cache,
    protective_put, sample_payoff_curve, short_put,
};
#[cfg(feature = "sparkline")]
pub use sparkline::{Sparkline, SparklineDownsample, SparklineStyle, paint_sparkline, sparkline};
#[cfg(feature = "term-structure")]
pub use term_structure::{
    CurveInterpolation, TermBandFill, TermHoverInfo, TermPoint, TermReferenceX, TermReferenceY,
    TermSeries, TermStructureChart, TermStructureEvent, TermStructureStyle, TermXAxisMode,
    paint_term_structure, sample_monotone_cubic,
};
#[cfg(feature = "treemap")]
pub use treemap::{
    TreemapChart, TreemapEvent, TreemapLayout, TreemapNode, TreemapRect, TreemapStyle, TreemapTile,
    compute_treemap_layout, paint_treemap, paint_treemap_with_cache,
};

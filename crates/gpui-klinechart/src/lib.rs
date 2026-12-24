//! `gpui-klinechart` — standalone, cross-platform GPUI K-line chart component
//! library.
//!
//! This crate is the GPUI layer built on top of `gpui-klinechart-core`: it adds
//! the renderer, input handling, and the public style system. Its API is
//! platform-agnostic and relies on GPUI for windowing and GPU rendering on each
//! supported desktop platform, so consumers use the same Rust code everywhere.
//!
//! # Public API Overview
//!
//! - **Chart widget & prelude**: [`KLineChart`] and [`prelude`] (`gpui_klinechart::prelude::*`)
//! - **Core model re-export**: [`core`] (`Bar`, `BarStore`, `ChartModel`, `ValueSeries`, scales)
//! - **Styling & formatters**: [`ChartStyle`], [`ChartStyleOverrides`], [`LineStyle`],
//!   [`SeriesAppearance`], and `Arc`-shared `Send + Sync` [`TimeFormatter`] / [`ValueFormatter`]
//! - **Options & interaction**: [`ChartOptions`], [`CrosshairMode`], [`callbacks`], [`PaneId`], [`SeriesId`]
//! - **Extensions & stateless rendering**: [`Primitive`] traits/contexts, [`ChartFrame`],
//!   [`paint_chart`], and [`paint_chart_frame`]
//! - **Serialization**: optional default-off `serde` feature (enables `gpui-klinechart-core/serde`)
//!
//! # Invariants
//!
//! - Normal dependencies are limited to `gpui-klinechart-core`, `gpui-kit`
//!   (without the `component` feature), and `thiserror`, plus optional
//!   default-off `serde` support; never `gpui-component` or other UI component
//!   libraries.
//! - Visual styling is injected explicitly through public style types; the
//!   library never reads host application theme globals.
//!
//! # Stability
//!
//! Early development: APIs are not stable before `1.0.0`.

// Deny unsafe operations inside `unsafe fn` across the crate; new `unsafe`
// blocks require review.
#![forbid(unsafe_op_in_unsafe_fn)]
#![cfg_attr(docsrs, feature(doc_cfg))]

// Re-export the pure engine as `gpui_klinechart::core` so downstream crates can
// use model types without adding a separate dependency. This re-export does not
// pull in any GPUI or UI component crate.
pub use gpui_klinechart_core as core;

pub mod callbacks;
mod chart;
mod error;
mod interaction;
mod layout;
pub mod options;
pub mod pane;
pub mod prelude;
pub mod primitive;
pub mod render;
mod runtime;
pub mod style;

pub use callbacks::{
    ChartEvent, ChartHitRegion, ChartPointerEvent, CrosshairCallback, KeyCallback, PointerAction,
    PointerCallback, PointerEventKind, PointerInterceptCallback, ViewportCallback,
    ViewportChangeSource,
};
pub use chart::{KLineChart, actions};
pub use error::ChartError;
pub use layout::ChartLayoutMetrics;
pub use options::{
    ChartOptions, CrosshairMode, HandleScaleOptions, HandleScrollOptions, PinnedCrosshair,
};
pub use pane::{PaneAxis, PaneId, SeriesId, ValueScaleId};
pub use primitive::{
    Primitive, PrimitiveHit, PrimitiveHitPass, PrimitiveId, PrimitiveLayer, PrimitivePaintContext,
    PrimitiveScope, RenderPalette,
};
pub use render::{
    ChartFrame, ChartRenderCache, PrimitiveFrame, SeriesFrame, paint_chart, paint_chart_frame,
};
pub use style::{
    AreaStyle, BarColorOverride, BaselineStyle, ChartStyle, ChartStyleOverrides, Color,
    HistogramColorMode, HistogramStyle, HistogramStyleOverrides, LinePattern, LineStyle,
    LineStyleOverrides, LineType, MainSeriesAppearance, MainSeriesStyle, PointShape,
    SeriesAppearance, SeriesStyle, StyleError, TimeFormatter, TimeZoneOffsetResolver, TrendPalette,
    ValueFormat, ValueFormatter,
};

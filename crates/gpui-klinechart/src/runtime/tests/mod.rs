//! Runtime unit tests (interaction, view, subpane and style state).

mod panes_and_scales;
mod primitives_and_crosshair;
mod series_and_main;
mod viewport_and_input;

use crate::error::ChartError;
use crate::interaction::ActiveDrag;
use crate::options::{ChartOptions, DEFAULT_BAR_SPACING, DEFAULT_RIGHT_OFFSET};
use crate::pane::PaneId;
use crate::runtime::ChartRuntime;
use crate::runtime::pane_policy::scaled_range_anchored;
use crate::style::{
    ChartStyle, ChartStyleOverrides, Color, HistogramStyle, HistogramStyleOverrides, LinePattern,
    LineStyleOverrides, SeriesAppearance, SeriesStyle, StyleError,
};
use gpui_kit::CursorStyle;
use gpui_klinechart_core::{
    Bar, ChartModel, ChartModelError, LastUpdate, TimeScale, ValueScale, ValueScaleError,
    ValueScaleMode, ValueSeries,
};

fn bar(timestamp: i64, close: f64) -> Bar {
    Bar::new(timestamp, close, close + 1.0, close - 1.0, close, 10.0).unwrap()
}

fn volume_series(bars: &[Bar]) -> ValueSeries {
    let mut series = ValueSeries::non_negative();
    let points: Vec<(i64, Option<f64>)> = bars
        .iter()
        .map(|bar| (bar.timestamp, Some(bar.volume)))
        .collect();
    series.try_replace_all(&points).unwrap();
    series
}

fn signed_histogram_series(bars: &[Bar]) -> ValueSeries {
    let mut series = ValueSeries::new();
    let points: Vec<(i64, Option<f64>)> = bars
        .iter()
        .enumerate()
        .map(|(i, bar)| (bar.timestamp, Some(if i % 2 == 0 { -5.0 } else { 5.0 })))
        .collect();
    series.try_replace_all(&points).unwrap();
    series
}

fn asymmetric_signed_series(bars: &[Bar]) -> ValueSeries {
    let mut series = ValueSeries::new();
    let points: Vec<(i64, Option<f64>)> = bars
        .iter()
        .enumerate()
        .map(|(i, bar)| (bar.timestamp, Some(if i % 2 == 0 { -2.0 } else { 10.0 })))
        .collect();
    series.try_replace_all(&points).unwrap();
    series
}

fn negative_line_series(bars: &[Bar]) -> ValueSeries {
    let mut series = ValueSeries::new();
    let points: Vec<(i64, Option<f64>)> = bars
        .iter()
        .enumerate()
        .map(|(i, bar)| (bar.timestamp, Some(i as f64 - 4.0)))
        .collect();
    series.try_replace_all(&points).unwrap();
    series
}

fn big_line_series(bars: &[Bar]) -> ValueSeries {
    let mut series = ValueSeries::new();
    let points: Vec<(i64, Option<f64>)> = bars
        .iter()
        .enumerate()
        .map(|(i, bar)| (bar.timestamp, Some(100_000.0 + i as f64)))
        .collect();
    series.try_replace_all(&points).unwrap();
    series
}

fn sma2_series(bars: &[Bar]) -> ValueSeries {
    let mut series = ValueSeries::new();
    let points: Vec<(i64, Option<f64>)> = bars
        .iter()
        .enumerate()
        .map(|(i, bar)| {
            let val = if i == 0 {
                None
            } else {
                Some((bars[i - 1].close + bar.close) * 0.5)
            };
            (bar.timestamp, val)
        })
        .collect();
    series.try_replace_all(&points).unwrap();
    series
}

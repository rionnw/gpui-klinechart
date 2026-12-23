//! Headless GPUI entity-level interaction tests for [`KLineChart`].

mod interaction;
mod panes_and_scales;
mod primitives_and_events;
mod series_and_rendering;

use gpui_kit::test::{ClickOptions, TestEventExt as _, TestSupportExt as _, TestWindowExt as _};
use gpui_kit::{
    AppContext as _, Context, CursorStyle, Entity, InputEvent as _, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Pixels, Point, Render, ScrollDelta, ScrollEvent,
    Styled as _, TestAppContext, Window, div, point, px, size,
};
use std::cell::RefCell;
use std::rc::Rc;

use gpui_klinechart_core::{Bar, ValueScaleMode, ValueSeries};

use crate::{
    ChartError, HistogramStyleOverrides, LineStyleOverrides, PaneId, SeriesAppearance, SeriesId,
};

use super::KLineChart;
use super::events::scroll_delta_pixels;

fn theme_hist() -> SeriesAppearance {
    SeriesAppearance::ThemeHistogram {
        use_candle_colors: true,
        overrides: HistogramStyleOverrides::default(),
    }
}

fn theme_line(slot: usize) -> SeriesAppearance {
    SeriesAppearance::ThemeLine {
        palette_slot: slot,
        overrides: LineStyleOverrides::default(),
    }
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

struct ChartHost {
    chart: Entity<KLineChart>,
}

impl Render for ChartHost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("chart-host")
            .test_support()
            .size_full()
            .child(self.chart.clone())
    }
}

fn demo_bars() -> Vec<Bar> {
    (0..100)
        .map(|i| {
            let close = 100.0 + i as f64 * 0.1;
            Bar::new(
                i * 10,
                close,
                close + 0.8,
                close - 0.8,
                close,
                1_000.0 + i as f64 * 50.0,
            )
            .unwrap()
        })
        .collect()
}

struct Harness {
    window: gpui_kit::WindowHandle<ChartHost>,
    chart: Entity<KLineChart>,
}

fn open_chart(cx: &mut TestAppContext) -> Harness {
    let bars = demo_bars();
    let chart = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.07, cx).unwrap();
        });
        chart
    });
    let window_chart = chart.clone();
    let window = cx.open_window(size(px(800.0), px(600.0)), move |_, _| ChartHost {
        chart: window_chart,
    });
    Harness { window, chart }
}

fn with_window<R>(
    cx: &mut TestAppContext,
    harness: &Harness,
    f: impl FnOnce(&mut Window, &mut gpui_kit::App, Entity<KLineChart>) -> R,
) -> R {
    let window = harness.window.into();
    let chart = harness.chart.clone();
    cx.update_window(window, move |_, window, cx| {
        window.render_frame(cx);
        f(window, cx, chart)
    })
    .expect("test window remains open")
}

fn chart_origin(window: &Window, _chart: &Entity<KLineChart>) -> Point<Pixels> {
    window.find("chart-host").bounds().origin
}

fn scroll_at(
    window: &mut Window,
    position: Point<Pixels>,
    dx: f32,
    dy: f32,
    cx: &mut gpui_kit::App,
) {
    window.dispatch_event(
        ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
            modifiers: window.modifiers(),
            ..Default::default()
        }
        .to_platform_input(),
        cx,
    );
    window.render_frame(cx);
}

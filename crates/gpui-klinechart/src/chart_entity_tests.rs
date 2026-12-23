//! Headless GPUI entity-level interaction tests for [`KLineChart`].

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

#[gpui_kit::test]
fn entity_wheel_on_price_axis_disables_auto_scale_and_double_click_resets(cx: &mut TestAppContext) {
    let harness = open_chart(cx);
    with_window(cx, &harness, |window, cx, chart| {
        let origin = chart_origin(window, &chart);
        let price_axis = origin + point(px(770.0), px(200.0));

        assert!(
            chart
                .read(cx)
                .is_pane_auto_scale_enabled(&PaneId::Main)
                .unwrap()
        );
        let before = (
            chart.read(cx).state.borrow().panes[0].scale.min(),
            chart.read(cx).state.borrow().panes[0].scale.max(),
        );
        scroll_at(window, price_axis, 0.0, 38.0, cx);
        assert!(
            !chart
                .read(cx)
                .is_pane_auto_scale_enabled(&PaneId::Main)
                .unwrap()
        );
        let after = (
            chart.read(cx).state.borrow().panes[0].scale.min(),
            chart.read(cx).state.borrow().panes[0].scale.max(),
        );
        assert!((after.1 - after.0) < (before.1 - before.0));

        window.click_with_options(
            "chart-host",
            ClickOptions::new()
                .with_offset(point(px(770.0), px(200.0)))
                .with_count(2),
            cx,
        );
        assert!(
            chart
                .read(cx)
                .is_pane_auto_scale_enabled(&PaneId::Main)
                .unwrap()
        );
    });
}

#[gpui_kit::test]
fn entity_plot_drag_time_wheel_and_hover_cursors_work(cx: &mut TestAppContext) {
    let harness = open_chart(cx);
    with_window(cx, &harness, |window, cx, chart| {
        let origin = chart_origin(window, &chart);
        let plot = origin + point(px(300.0), px(200.0));
        let time_axis = origin + point(px(300.0), px(585.0));
        let price_axis = origin + point(px(770.0), px(200.0));

        // Hover zones drive cursor styles.
        window.pointer_move(price_axis, None, cx);
        assert_eq!(
            chart.read(cx).state.borrow().cursor_style(),
            CursorStyle::ResizeUpDown
        );
        window.pointer_move(time_axis, None, cx);
        assert_eq!(
            chart.read(cx).state.borrow().cursor_style(),
            CursorStyle::ResizeLeftRight
        );
        window.pointer_move(plot, None, cx);
        assert_eq!(
            chart.read(cx).state.borrow().cursor_style(),
            CursorStyle::Crosshair
        );

        // Plot drag pans the time axis into history (drag right -> negative offset).
        let offset_before = chart
            .read(cx)
            .state
            .borrow()
            .model
            .time_scale()
            .right_offset();
        window.pointer_down(plot, MouseButton::Left, cx);
        window.pointer_move(plot + point(px(40.0), px(0.0)), Some(MouseButton::Left), cx);
        window.pointer_up(plot + point(px(40.0), px(0.0)), MouseButton::Left, cx);
        let offset_after = chart
            .read(cx)
            .state
            .borrow()
            .model
            .time_scale()
            .right_offset();
        assert!(offset_after < offset_before);

        // Scrolling over the time axis zooms time spacing.
        let spacing_before = chart
            .read(cx)
            .state
            .borrow()
            .model
            .time_scale()
            .bar_spacing();
        scroll_at(window, time_axis, 0.0, 38.0, cx);
        let spacing_after = chart
            .read(cx)
            .state
            .borrow()
            .model
            .time_scale()
            .bar_spacing();
        assert!(spacing_after > spacing_before);

        // Double-click the time axis restores default spacing and offset.
        window.click_with_options(
            "chart-host",
            ClickOptions::new()
                .with_offset(point(px(300.0), px(585.0)))
                .with_count(2),
            cx,
        );
        let state = chart.read(cx);
        let state = state.state.borrow();
        assert_eq!(
            state.model.time_scale().bar_spacing(),
            state.options.default_bar_spacing
        );
        assert_eq!(
            state.model.time_scale().right_offset(),
            state.options.default_right_offset
        );
    });
}

#[gpui_kit::test]
fn entity_scroll_in_plot_pans_and_time_axis_drag_scales(cx: &mut TestAppContext) {
    let harness = open_chart(cx);
    with_window(cx, &harness, |window, cx, chart| {
        let origin = chart_origin(window, &chart);
        let plot = origin + point(px(300.0), px(200.0));
        let time_axis = origin + point(px(300.0), px(585.0));

        // Horizontal wheel over the plot pans time.
        let offset_before = chart
            .read(cx)
            .state
            .borrow()
            .model
            .time_scale()
            .right_offset();
        scroll_at(window, plot, 20.0, 0.0, cx);
        let offset_after = chart
            .read(cx)
            .state
            .borrow()
            .model
            .time_scale()
            .right_offset();
        assert!(offset_after < offset_before);

        // Dragging left on time axis stretches bars around the press anchor.
        let spacing_before = chart
            .read(cx)
            .state
            .borrow()
            .model
            .time_scale()
            .bar_spacing();
        window.pointer_down(time_axis, MouseButton::Left, cx);
        window.pointer_move(
            time_axis - point(px(100.0), px(0.0)),
            Some(MouseButton::Left),
            cx,
        );
        window.pointer_up(time_axis - point(px(100.0), px(0.0)), MouseButton::Left, cx);
        assert!(
            chart
                .read(cx)
                .state
                .borrow()
                .model
                .time_scale()
                .bar_spacing()
                > spacing_before
        );
    });
}

#[gpui_kit::test]
fn entity_left_drag_vertical_on_plot_scrolls_manual_price_range(cx: &mut TestAppContext) {
    let harness = open_chart(cx);
    with_window(cx, &harness, |window, cx, chart| {
        let origin = chart_origin(window, &chart);
        let price_axis = origin + point(px(770.0), px(200.0));
        let plot = origin + point(px(300.0), px(200.0));

        // Enter manual price mode via price-axis wheel.
        scroll_at(window, price_axis, 0.0, 38.0, cx);
        let before = {
            let state = chart.read(cx);
            let state = state.state.borrow();
            (state.panes[0].scale.min(), state.panes[0].scale.max())
        };
        // Vertical drag in manual mode pans the price range.
        window.pointer_down(plot, MouseButton::Left, cx);
        window.pointer_move(plot + point(px(0.0), px(30.0)), Some(MouseButton::Left), cx);
        window.pointer_up(plot + point(px(0.0), px(30.0)), MouseButton::Left, cx);
        let after = {
            let state = chart.read(cx);
            let state = state.state.borrow();
            (state.panes[0].scale.min(), state.panes[0].scale.max())
        };
        assert!(after.0 > before.0);
        assert!(after.1 > before.1);
    });
}

#[gpui_kit::test]
fn entity_volume_histogram_renders_with_non_negative_axis(cx: &mut TestAppContext) {
    let bars = demo_bars();
    let chart = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.07, cx).unwrap();
            chart
                .try_add_series(
                    volume_series(&bars),
                    PaneId::named("volume"),
                    theme_hist(),
                    cx,
                )
                .unwrap();
        });
        chart
    });
    let window_chart = chart.clone();
    let window = cx.open_window(size(px(800.0), px(600.0)), move |_, _| ChartHost {
        chart: window_chart,
    });
    let harness = Harness { window, chart };
    with_window(cx, &harness, |window, cx, chart| {
        let origin = chart_origin(window, &chart);
        window.pointer_move(origin + point(px(300.0), px(200.0)), None, cx);
        window.render_frame(cx);
        let state = chart.read(cx);
        let state = state.state.borrow();
        assert_eq!(state.external_series.len(), 1);
        assert_eq!((state.panes.len() - 1), 1);
        assert!(state.panes[1].scale.min() >= 0.0);
        assert!(state.panes[1].scale.max() > 5_000.0);
        assert!(state.panes[0].scale.min() > 0.0);
        assert!(state.panes[0].scale.max() < 200.0);
    });
}

#[gpui_kit::test]
fn entity_multiple_histogram_subpanes_render_and_follow_panel_changes(cx: &mut TestAppContext) {
    let bars = demo_bars();
    let (chart, first_id) = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        let mut first_id = None;
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.07, cx).unwrap();
            first_id = Some(
                chart
                    .try_add_series(
                        volume_series(&bars),
                        PaneId::named("vol1"),
                        theme_hist(),
                        cx,
                    )
                    .unwrap(),
            );
            chart
                .try_add_series(
                    volume_series(&bars),
                    PaneId::named("vol2"),
                    theme_hist(),
                    cx,
                )
                .unwrap();
        });
        (chart, first_id.unwrap())
    });
    let window_chart = chart.clone();
    let window = cx.open_window(size(px(800.0), px(600.0)), move |_, _| ChartHost {
        chart: window_chart,
    });
    let harness = Harness { window, chart };
    with_window(cx, &harness, |window, cx, chart| {
        let origin = chart_origin(window, &chart);
        window.pointer_move(origin + point(px(300.0), px(530.0)), None, cx);
        window.render_frame(cx);
        {
            let state = chart.read(cx);
            let state = state.state.borrow();
            assert_eq!((state.panes.len() - 1), 2);
            assert_eq!((state.panes.len() - 1) + 1, 3);
            let rects = state.pane_layout().unwrap();
            assert_eq!(rects.len(), 3);
            assert!(rects[0].height > rects[1].height);
            assert!((rects[1].height - rects[2].height).abs() < 1e-9);
            for axis in &state.panes[1..] {
                assert!(axis.scale.min() >= 0.0);
                assert!(axis.scale.max() > 5_000.0);
            }
            assert!(state.panes[0].scale.max() < 200.0);
        }

        // Removing one histogram collapses its layout pane cleanly.
        chart.update(cx, |chart, cx| {
            chart.try_remove_series(first_id, cx).unwrap();
        });
        window.render_frame(cx);
        {
            let state = chart.read(cx);
            let state = state.state.borrow();
            assert_eq!((state.panes.len() - 1), 1);
            assert_eq!((state.panes.len() - 1) + 1, 2);
            assert_eq!(state.pane_layout().unwrap().len(), 2);
        }

        // Adding a new histogram grows the layout again.
        chart.update(cx, |chart, cx| {
            chart
                .try_add_series(
                    volume_series(&bars),
                    PaneId::named("vol3"),
                    theme_hist(),
                    cx,
                )
                .unwrap();
        });
        window.render_frame(cx);
        {
            let state = chart.read(cx);
            let state = state.state.borrow();
            assert_eq!((state.panes.len() - 1), 2);
            assert_eq!(state.pane_layout().unwrap().len(), 3);
        }

        // Clearing series returns to the single main pane.
        chart.update(cx, |chart, cx| {
            chart.clear_series(cx);
        });
        window.render_frame(cx);
        {
            let state = chart.read(cx);
            let state = state.state.borrow();
            assert!(state.panes.len() == 1);
            assert_eq!(state.panes[0].weight, 1.0);
            assert_eq!(state.pane_layout().unwrap().len(), 1);
        }
    });
}

#[gpui_kit::test]
fn entity_generalized_panes_and_listeners_work(cx: &mut TestAppContext) {
    let bars = demo_bars();
    let (chart, volume_id, sma_id) = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        let mut ids = None;
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.07, cx).unwrap();
            let volume_id = chart
                .try_add_series(
                    volume_series(&bars),
                    PaneId::named("volume"),
                    theme_hist(),
                    cx,
                )
                .unwrap();
            let sma_id = chart
                .try_add_series(sma2_series(&bars), PaneId::Main, theme_line(0), cx)
                .unwrap();
            ids = Some((volume_id, sma_id));
        });
        let (volume_id, sma_id) = ids.unwrap();
        (chart, volume_id, sma_id)
    });
    let window_chart = chart.clone();
    let window = cx.open_window(size(px(800.0), px(600.0)), move |_, _| ChartHost {
        chart: window_chart,
    });
    let harness = Harness { window, chart };
    with_window(cx, &harness, |window, cx, chart| {
        let origin = chart_origin(window, &chart);
        let plot = origin + point(px(300.0), px(200.0));
        let time_axis = origin + point(px(300.0), px(585.0));

        // Assign the line-only SMA series into its own subpane.
        chart.update(cx, |chart, cx| {
            chart
                .try_set_series_pane(sma_id, PaneId::named("sma"), cx)
                .unwrap();
        });
        window.render_frame(cx);
        {
            let state = chart.read(cx);
            let state = state.state.borrow();
            assert_eq!((state.panes.len() - 1), 2);
            assert!(
                state
                    .pane_ids()
                    .into_iter()
                    .filter_map(|p| p.named_id().map(str::to_owned))
                    .collect::<Vec<_>>()
                    .contains(&"sma".to_owned())
            );
            assert_eq!(state.series_pane(sma_id), Some(PaneId::named("sma")));
            let sma_range = state.pane_scale_range(&PaneId::named("sma")).unwrap();
            assert!(sma_range.0 > 50.0);
            assert_eq!(state.series_pane(volume_id), Some(PaneId::named("volume")));
        }
        chart.update(cx, |chart, cx| {
            chart.try_set_series_pane(sma_id, PaneId::Main, cx).unwrap();
        });
        window.render_frame(cx);
        assert_eq!((chart.read(cx).pane_count() - 1), 1);

        // Register viewport/crosshair callbacks after setup.
        let viewport_events = Rc::new(RefCell::new(Vec::new()));
        let crosshair_events = Rc::new(RefCell::new(Vec::new()));
        {
            let viewport_events = viewport_events.clone();
            let crosshair_events = crosshair_events.clone();
            chart.update(cx, |chart, _| {
                chart.set_on_viewport_change(Some(Rc::new(move |spacing, offset| {
                    viewport_events.borrow_mut().push((spacing, offset));
                })));
                chart.set_on_crosshair_change(Some(Rc::new(move |info| {
                    crosshair_events.borrow_mut().push(info);
                })));
            });
        }
        window.pointer_move(plot, None, cx);
        window.render_frame(cx);
        {
            let events = crosshair_events.borrow();
            let last = events.last().unwrap().as_ref().unwrap();
            assert_eq!(last.0, crate::PaneId::Main);
        }
        window.pointer_move(time_axis, None, cx);
        window.render_frame(cx);
        assert!(crosshair_events.borrow().last().unwrap().is_none());

        let spacing_before = chart
            .read(cx)
            .state
            .borrow()
            .model
            .time_scale()
            .bar_spacing();
        scroll_at(window, time_axis, 0.0, 38.0, cx);
        let spacing_after = chart
            .read(cx)
            .state
            .borrow()
            .model
            .time_scale()
            .bar_spacing();
        assert!(spacing_after > spacing_before);
        assert!(
            viewport_events
                .borrow()
                .iter()
                .any(|&(spacing, _)| (spacing - spacing_after).abs() < 1e-9)
        );
    });
}

#[gpui_kit::test]
fn entity_public_view_and_data_apis_work(cx: &mut TestAppContext) {
    let harness = open_chart(cx);
    with_window(cx, &harness, |window, cx, chart| {
        chart.update(cx, |chart, cx| {
            chart
                .try_set_pane_scale_mode(&PaneId::Main, ValueScaleMode::Percentage, cx)
                .unwrap();
        });
        {
            let state = chart.read(cx);
            let state = state.state.borrow();
            assert_eq!(state.panes[0].scale.mode(), ValueScaleMode::Percentage);
        }
        chart.update(cx, |chart, cx| {
            chart
                .try_set_pane_scale_mode(&PaneId::Main, ValueScaleMode::Linear, cx)
                .unwrap();
            chart.try_set_bar_spacing(20.0, cx).unwrap();
            assert!((chart.state.borrow().model.time_scale().bar_spacing() - 20.0).abs() < 1e-9);
            chart.try_set_right_offset(-2.0, cx).unwrap();
            chart.fit_content(cx);
            chart.restore_default_time_scale(cx);
            let next_ts = 1000;
            let append_bar = Bar::new(next_ts, 120.0, 121.0, 119.0, 120.0, 10.0).unwrap();
            assert_eq!(chart.try_append(append_bar, cx).unwrap(), 100);
            let batch = [
                Bar::new(1010, 121.0, 122.0, 120.0, 121.0, 10.0).unwrap(),
                Bar::new(1020, 122.0, 123.0, 121.0, 122.0, 10.0).unwrap(),
            ];
            chart.try_append_bars(&batch, cx).unwrap();
            assert_eq!(chart.bar_count(), 103);
            let older = [
                Bar::new(-20, 90.0, 91.0, 89.0, 90.0, 10.0).unwrap(),
                Bar::new(-10, 91.0, 92.0, 90.0, 91.0, 10.0).unwrap(),
            ];
            chart.try_prepend_bars(&older, cx).unwrap();
            assert_eq!(chart.bar_count(), 105);
        });
        window.render_frame(cx);
    });
}

#[gpui_kit::test]
fn entity_combined_line_and_histogram_pane_renders_signed(cx: &mut TestAppContext) {
    let bars = demo_bars();
    let chart = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        let mut signal = ValueSeries::new();
        let signal_pts: Vec<(i64, Option<f64>)> = bars
            .iter()
            .enumerate()
            .map(|(i, bar)| (bar.timestamp, Some(i as f64 - 5.0)))
            .collect();
        signal.try_replace_all(&signal_pts).unwrap();

        let mut delta = ValueSeries::non_negative();
        let delta_pts: Vec<(i64, Option<f64>)> = bars
            .iter()
            .enumerate()
            .map(|(i, bar)| (bar.timestamp, Some(if i % 2 == 0 { 2.0 } else { 4.0 })))
            .collect();
        delta.try_replace_all(&delta_pts).unwrap();

        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.07, cx).unwrap();
            chart
                .try_add_series(signal, PaneId::named("combined"), theme_line(0), cx)
                .unwrap();
            chart
                .try_add_series(delta, PaneId::named("combined"), theme_hist(), cx)
                .unwrap();
        });
        chart
    });
    let window_chart = chart.clone();
    let window = cx.open_window(size(px(800.0), px(600.0)), move |_, _| ChartHost {
        chart: window_chart,
    });
    let harness = Harness { window, chart };
    with_window(cx, &harness, |window, cx, chart| {
        let origin = chart_origin(window, &chart);
        window.pointer_move(origin + point(px(300.0), px(500.0)), None, cx);
        window.render_frame(cx);
        let state = chart.read(cx);
        let state = state.state.borrow();
        assert_eq!((state.panes.len() - 1), 1);
        assert_eq!(state.panes[1].id, PaneId::named("combined"));
        assert!(state.panes[1].scale.min() < -5.0);
        assert!(state.panes[1].scale.max() > 4.0);
        assert_eq!(state.external_series.len(), 2);
    });
}

#[gpui_kit::test]
fn entity_prepaint_bounds_refit_notifies_viewport_listener(cx: &mut TestAppContext) {
    let bars = demo_bars();
    let events = Rc::new(RefCell::new(Vec::new()));
    let event_sink = events.clone();
    let chart = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.07, cx).unwrap();
            chart.fit_content(cx);
            chart.set_on_viewport_change(Some(Rc::new(move |spacing, offset| {
                event_sink.borrow_mut().push((spacing, offset));
            })));
        });
        chart
    });
    let window_chart = chart.clone();
    let window = cx.open_window(size(px(800.0), px(600.0)), move |_, _| ChartHost {
        chart: window_chart,
    });
    let harness = Harness { window, chart };
    with_window(cx, &harness, |window, cx, _chart| {
        window.render_frame(cx);
        assert!(!events.borrow().is_empty());
        assert!(events.borrow()[0].0 < 10.0);
    });
}

#[gpui_kit::test]
fn entity_external_series_and_price_format_render_end_to_end(cx: &mut TestAppContext) {
    use crate::style::{
        Color, HistogramColorMode, HistogramStyle, LineStyle, SeriesStyle, ValueFormat,
    };
    use gpui_klinechart_core::ValueSeries;

    let bars = demo_bars();
    let (chart, line_id, hist_id) = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        let mut ids = None;
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.07, cx).unwrap();

            let mut vwap = ValueSeries::new();
            let vwap_points: Vec<(i64, Option<f64>)> = bars
                .iter()
                .step_by(2)
                .map(|b| (b.timestamp, Some(b.close + 0.5)))
                .collect();
            vwap.try_replace_all(&vwap_points).unwrap();
            let line_id = chart
                .try_add_series(
                    vwap,
                    PaneId::Main,
                    SeriesStyle::Line(LineStyle::default()),
                    cx,
                )
                .unwrap();

            let mut crypto_vol = ValueSeries::non_negative();
            let vol_points: Vec<(i64, Option<f64>)> = bars
                .iter()
                .map(|b| (b.timestamp, Some(0.05 + (b.timestamp % 35) as f64 * 0.01)))
                .collect();
            crypto_vol.try_replace_all(&vol_points).unwrap();
            let hist_id = chart
                .try_add_series(
                    crypto_vol,
                    PaneId::Named("ext_vol".into()),
                    SeriesStyle::Histogram(HistogramStyle {
                        color_mode: HistogramColorMode::ByBarDirection,
                        ..HistogramStyle::default()
                    }),
                    cx,
                )
                .unwrap();
            chart
                .try_set_series_point_colors(
                    hist_id,
                    vec![Some(Color::rgb(0x38, 0xbd, 0xf8)), None],
                    cx,
                )
                .unwrap();
            chart
                .try_set_pane_value_format(
                    &PaneId::Named("ext_vol".into()),
                    Some(ValueFormat::Compact {
                        precision: 3,
                        min_move: 0.001,
                    }),
                    cx,
                )
                .unwrap();
            ids = Some((line_id, hist_id));
        });
        let (line_id, hist_id) = ids.unwrap();
        (chart, line_id, hist_id)
    });

    let window_chart = chart.clone();
    let window = cx.open_window(size(px(800.0), px(600.0)), move |_, _| ChartHost {
        chart: window_chart,
    });
    let harness = Harness { window, chart };
    with_window(cx, &harness, |window, cx, chart| {
        let origin = chart_origin(window, &chart);
        window.pointer_move(origin + point(px(300.0), px(500.0)), None, cx);
        window.render_frame(cx);

        assert_eq!(chart.read(cx).series_count(), 2);
        assert_eq!(
            chart
                .read(cx)
                .pane_ids()
                .into_iter()
                .filter_map(|p| p.named_id().map(str::to_owned))
                .collect::<Vec<_>>(),
            vec!["ext_vol".to_owned()]
        );
        assert_eq!(
            chart
                .read(cx)
                .pane_scale_range(&PaneId::named("ext_vol"))
                .unwrap()
                .0,
            0.0
        );

        // Live tail upsert, history prepend, and view range filtering all render cleanly.
        chart.update(cx, |chart, cx| {
            let next_ts = bars.last().unwrap().timestamp + 10;
            chart
                .try_append(
                    Bar::new(next_ts, 120.0, 121.0, 119.0, 120.5, 50.0).unwrap(),
                    cx,
                )
                .unwrap();
            chart
                .try_upsert_series_last(hist_id, next_ts, Some(0.85), cx)
                .unwrap();
            chart
                .try_prepend_bars(&[Bar::new(-10, 95.0, 96.0, 94.0, 95.5, 25.0).unwrap()], cx)
                .unwrap();
            chart.try_set_view_time_ranges(&[(0, 500)], cx).unwrap();
        });
        window.render_frame(cx);
        assert_eq!(
            chart
                .read(cx)
                .pane_scale_range(&PaneId::named("ext_vol"))
                .unwrap()
                .0,
            0.0
        );

        // Moving series, removing one, and clearing the rest.
        chart.update(cx, |chart, cx| {
            chart.clear_view_time_ranges(cx);
            chart
                .try_set_series_pane(line_id, PaneId::Named("overlay".into()), cx)
                .unwrap();
            chart
                .try_set_series_style(hist_id, SeriesStyle::Line(LineStyle::default()), cx)
                .unwrap();
            chart
                .try_replace_series_points(line_id, &[(0, Some(100.0)), (10, Some(101.0))], cx)
                .unwrap();
        });
        window.render_frame(cx);
        assert_eq!((chart.read(cx).pane_count() - 1), 2);

        chart.update(cx, |chart, cx| {
            chart.try_remove_series(line_id, cx).unwrap();
            assert_eq!(chart.series_count(), 1);
            chart.clear_series(cx);
            assert_eq!(chart.series_count(), 0);
        });
        window.render_frame(cx);
        assert_eq!((chart.read(cx).pane_count() - 1), 0);
    });
}

#[gpui_kit::test]
fn entity_main_series_modes_and_pure_scalar_chart_render_end_to_end(cx: &mut TestAppContext) {
    use crate::style::{
        AreaStyle, BaselineStyle, HistogramStyle, LineStyle, MainSeriesStyle, SeriesStyle,
    };
    use gpui_klinechart_core::ValueSeries;

    let bars = demo_bars();
    let chart = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.07, cx).unwrap();
            // Mount external Area and Baseline series on a subpane as well.
            let mut ext_area = ValueSeries::new();
            let pts: Vec<(i64, Option<f64>)> = bars
                .iter()
                .map(|b| (b.timestamp, Some(b.close - 105.0)))
                .collect();
            ext_area.try_replace_all(&pts).unwrap();
            chart
                .try_add_series(
                    ext_area.clone(),
                    PaneId::Named("sub_area".into()),
                    SeriesStyle::Area(AreaStyle::dark()),
                    cx,
                )
                .unwrap();
            chart
                .try_add_series(
                    ext_area,
                    PaneId::Named("sub_base".into()),
                    SeriesStyle::Baseline(BaselineStyle::dark(0.0)),
                    cx,
                )
                .unwrap();
        });
        chart
    });

    let window_chart = chart.clone();
    let window = cx.open_window(size(px(800.0), px(600.0)), move |_, _| ChartHost {
        chart: window_chart,
    });
    let harness = Harness { window, chart };
    with_window(cx, &harness, |window, cx, chart| {
        // Render every main series mode on OHLC bars (both normal and conflated zoom).
        let modes = [
            MainSeriesStyle::Candlestick,
            MainSeriesStyle::OhlcBar,
            MainSeriesStyle::Scalar(SeriesStyle::Line(LineStyle::default())),
            MainSeriesStyle::Scalar(SeriesStyle::Area(AreaStyle::dark())),
            MainSeriesStyle::Scalar(SeriesStyle::Baseline(BaselineStyle::dark(110.0))),
            MainSeriesStyle::Scalar(SeriesStyle::Histogram(HistogramStyle::default())),
        ];
        for mode in modes {
            chart.update(cx, |chart, cx| {
                chart.try_set_main_series_style(mode, cx).unwrap();
                assert_eq!(chart.main_series_style(), mode);
            });
            window.render_frame(cx);
        }

        // High-density conflation pass on OhlcBar and Baseline.
        chart.update(cx, |chart, cx| {
            chart.try_set_bar_spacing(0.5, cx).unwrap();
            chart
                .try_set_main_series_style(MainSeriesStyle::OhlcBar, cx)
                .unwrap();
        });
        window.render_frame(cx);
        chart.update(cx, |chart, cx| {
            chart
                .try_set_main_series_style(
                    MainSeriesStyle::Scalar(SeriesStyle::Baseline(BaselineStyle::dark(110.0))),
                    cx,
                )
                .unwrap();
        });
        window.render_frame(cx);

        // Switch main timeline to a pure scalar ValueSeries with whitespace gaps.
        chart.update(cx, |chart, cx| {
            let mut scalar = ValueSeries::new();
            let pts: Vec<(i64, Option<f64>)> = bars
                .iter()
                .enumerate()
                .map(|(idx, b)| {
                    if idx % 10 == 5 {
                        (b.timestamp, None)
                    } else {
                        (b.timestamp, Some((idx as f64 - 40.0) * 1.5))
                    }
                })
                .collect();
            scalar.try_replace_all(&pts).unwrap();
            chart
                .try_set_main_series(scalar, SeriesStyle::Area(AreaStyle::light()), 0.07, cx)
                .unwrap();
            assert!(chart.is_main_series_scalar());
            assert_eq!(chart.bar_count(), 0);
            assert_eq!(chart.main_point_count(), bars.len());
            let next_ts = bars.last().unwrap().timestamp + 10;
            chart
                .try_upsert_main_series_last(next_ts, Some(25.0), cx)
                .unwrap();
            chart
                .try_prepend_main_series_points(&[(-10, Some(-45.0))], cx)
                .unwrap();
        });
        window.render_frame(cx);

        // Switch back to OHLC bars cleanly.
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.07, cx).unwrap();
            chart
                .try_set_main_series_style(MainSeriesStyle::Candlestick, cx)
                .unwrap();
            assert!(!chart.is_main_series_scalar());
        });
        window.render_frame(cx);
    });
}

#[gpui_kit::test]
fn entity_custom_primitives_paint_layers_and_axis(cx: &mut TestAppContext) {
    use std::cell::Cell;

    use crate::primitive::{Primitive, PrimitiveLayer, PrimitivePaintContext, PrimitiveScope};
    use gpui_kit::{App, Bounds, Window, fill};

    struct CountingPrimitive {
        layer: PrimitiveLayer,
        target_ts: i64,
        target_price: f64,
        plot_hits: Rc<Cell<usize>>,
        axis_hits: Rc<Cell<usize>>,
    }

    impl Primitive for CountingPrimitive {
        fn scope(&self) -> PrimitiveScope {
            PrimitiveScope::Pane(PaneId::Main)
        }

        fn layer(&self) -> PrimitiveLayer {
            self.layer
        }

        fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, _cx: &mut App) {
            self.plot_hits.set(self.plot_hits.get() + 1);
            let x = ctx.timestamp_to_x(self.target_ts).unwrap();
            let y = ctx.value_to_y(self.target_price).unwrap();
            assert!(x.is_finite() && y.is_finite());
            assert!(ctx.y_to_value(y).is_some());
            assert!(!ctx.format_value(self.target_price).is_empty());
            assert!(!ctx.format_time(self.target_ts).is_empty());
            window.paint_quad(fill(
                Bounds::new(point(px(x as f32), px(y as f32)), size(px(4.0), px(4.0))),
                ctx.palette().up_candle,
            ));
        }

        fn paint_value_axis(
            &self,
            ctx: &PrimitivePaintContext<'_>,
            window: &mut Window,
            cx: &mut App,
        ) {
            self.axis_hits.set(self.axis_hits.get() + 1);
            let y = ctx.value_to_y(self.target_price).unwrap();
            let expected = ctx.value_axis_tag_bounds(y);
            let painted = ctx.paint_value_axis_tag(
                y,
                &ctx.format_value(self.target_price),
                ctx.palette().up_candle,
                ctx.palette().background,
                window,
                cx,
            );
            assert_eq!(painted, expected);
        }
    }

    let bars = demo_bars();
    let plot_hits = Rc::new(Cell::new(0usize));
    let axis_hits = Rc::new(Cell::new(0usize));
    let target_ts = bars[50].timestamp;
    let target_price = bars[50].close;

    let (chart, prim_id) = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        let mut id = None;
        let plot_hits = plot_hits.clone();
        let axis_hits = axis_hits.clone();
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.07, cx).unwrap();
            chart
                .try_add_series(
                    volume_series(&bars),
                    PaneId::named("volume"),
                    theme_hist(),
                    cx,
                )
                .unwrap();

            id = Some(
                chart
                    .try_add_primitive(
                        Box::new(CountingPrimitive {
                            layer: PrimitiveLayer::BehindSeries,
                            target_ts,
                            target_price,
                            plot_hits,
                            axis_hits,
                        }),
                        cx,
                    )
                    .unwrap(),
            );
        });
        (chart, id.unwrap())
    });

    let window_chart = chart.clone();
    let window = cx.open_window(size(px(800.0), px(600.0)), move |_, _| ChartHost {
        chart: window_chart,
    });
    let harness = Harness { window, chart };
    with_window(cx, &harness, |window, cx, chart| {
        window.render_frame(cx);
        assert!(plot_hits.get() >= 1);
        assert!(axis_hits.get() >= 1);
        assert_eq!(chart.read(cx).primitive_count(), 1);

        chart.update(cx, |chart, cx| {
            chart.try_remove_primitive(prim_id, cx).unwrap();
            assert_eq!(chart.primitive_count(), 0);
        });
        window.render_frame(cx);

        chart.update(cx, |chart, cx| {
            chart.clear_primitives(cx);
        });
        window.render_frame(cx);
    });
}

#[gpui_kit::gpui::test]
fn with_bar_store_and_explicit_subpane_theme_switching_work_end_to_end(cx: &mut TestAppContext) {
    use crate::{ChartStyle, LineStyleOverrides, MainSeriesAppearance, SeriesAppearance};
    use gpui_klinechart_core::ValueSeries;

    let harness = open_chart(cx);
    with_window(cx, &harness, |window, cx, chart| {
        window.render_frame(cx);

        chart.update(cx, |chart, cx| {
            // Two-phase borrow-safe pattern: inspect BarStore via closure, then mutate chart.
            let points: Vec<(i64, Option<f64>)> = chart.with_bar_store(|store| {
                store
                    .timestamps()
                    .iter()
                    .zip(store.closes().iter())
                    .map(|(&ts, &close)| (ts, Some(close * 0.5)))
                    .collect()
            });
            let mut series = ValueSeries::new();
            series.try_replace_all(&points).unwrap();

            chart
                .try_ensure_pane(PaneId::named("rsi"), 0.35, cx)
                .unwrap();
            chart
                .try_set_pane_range(&PaneId::named("rsi"), 0.0, 100.0, cx)
                .unwrap();
            let sid = chart
                .try_add_series(
                    series,
                    PaneId::named("rsi"),
                    SeriesAppearance::ThemeLine {
                        palette_slot: 0,
                        overrides: LineStyleOverrides::default(),
                    },
                    cx,
                )
                .unwrap();
            assert!(chart.has_series(sid));

            chart
                .try_set_main_series_style(
                    MainSeriesAppearance::Scalar(SeriesAppearance::ThemeArea),
                    cx,
                )
                .unwrap();
            chart.try_set_style(ChartStyle::light(), cx).unwrap();
            assert_eq!(
                chart.pane_scale_range(&PaneId::named("rsi")),
                Some((0.0, 100.0))
            );
        });
        window.render_frame(cx);
    });
}

#[gpui_kit::gpui::test]
fn primitive_v2_11_stage_paint_order_and_stateless_frame_parity(cx: &mut TestAppContext) {
    use crate::{
        ChartFrame, ChartStyle, LineStyle, Primitive, PrimitiveFrame, PrimitiveLayer,
        PrimitivePaintContext, PrimitiveScope, SeriesFrame, SeriesStyle, paint_chart_frame,
    };
    use gpui_kit::{App, Window, canvas};
    use gpui_klinechart_core::{ChartModel, ValueSeries, align_timestamps_to_base};

    struct OrderRecorder {
        tag: &'static str,
        scope: PrimitiveScope,
        layer: PrimitiveLayer,
        band_h: f64,
        log: Rc<RefCell<Vec<String>>>,
    }

    impl Primitive for OrderRecorder {
        fn scope(&self) -> PrimitiveScope {
            self.scope.clone()
        }
        fn layer(&self) -> PrimitiveLayer {
            self.layer
        }
        fn paint_plot(
            &self,
            _ctx: &PrimitivePaintContext<'_>,
            _window: &mut Window,
            _cx: &mut App,
        ) {
            let _ = self.band_h;
            self.log.borrow_mut().push(format!("plot:{}", self.tag));
        }
        fn paint_value_axis(
            &self,
            _ctx: &PrimitivePaintContext<'_>,
            _window: &mut Window,
            _cx: &mut App,
        ) {
            self.log.borrow_mut().push(format!("paxis:{}", self.tag));
        }
        fn paint_time_axis(
            &self,
            _ctx: &PrimitivePaintContext<'_>,
            _window: &mut Window,
            _cx: &mut App,
        ) {
            self.log.borrow_mut().push(format!("taxis:{}", self.tag));
        }
    }

    let runtime_log = Rc::new(RefCell::new(Vec::<String>::new()));
    let harness = open_chart(cx);
    with_window(cx, &harness, |window, cx, chart| {
        chart.update(cx, |chart, cx| {
            chart
                .try_add_primitive(
                    Box::new(OrderRecorder {
                        tag: "full-bg",
                        scope: PrimitiveScope::FullStack,
                        layer: PrimitiveLayer::BehindGrid,
                        band_h: 0.0,
                        log: runtime_log.clone(),
                    }),
                    cx,
                )
                .unwrap();
            chart
                .try_add_primitive(
                    Box::new(OrderRecorder {
                        tag: "pane-bg",
                        scope: PrimitiveScope::Pane(PaneId::Main),
                        layer: PrimitiveLayer::BehindGrid,
                        band_h: 0.0,
                        log: runtime_log.clone(),
                    }),
                    cx,
                )
                .unwrap();
            chart
                .try_add_primitive(
                    Box::new(OrderRecorder {
                        tag: "pane-above",
                        scope: PrimitiveScope::Pane(PaneId::Main),
                        layer: PrimitiveLayer::AboveSeries,
                        band_h: 20.0,
                        log: runtime_log.clone(),
                    }),
                    cx,
                )
                .unwrap();
            chart
                .try_add_primitive(
                    Box::new(OrderRecorder {
                        tag: "full-above",
                        scope: PrimitiveScope::FullStack,
                        layer: PrimitiveLayer::AboveSeries,
                        band_h: 0.0,
                        log: runtime_log.clone(),
                    }),
                    cx,
                )
                .unwrap();
            assert_eq!(chart.primitive_ids().len(), 4);
        });
        window.render_frame(cx);
    });

    let expected_order = vec![
        "plot:full-bg",
        "plot:pane-bg",
        "plot:pane-above",
        "plot:full-above",
        // Stage 7: Pane-scoped price axis in registration order (FullStack skipped)
        "paxis:pane-bg",
        "paxis:pane-above",
        // Stage 10: Time axis FullStack -> Pane
        "taxis:full-bg",
        "taxis:full-above",
        "taxis:pane-bg",
        "taxis:pane-above",
    ];
    assert_eq!(*runtime_log.borrow(), expected_order);

    // Verify stateless `paint_chart_frame` produces the exact same 11-stage order.
    let frame_log = Rc::new(RefCell::new(Vec::<String>::new()));
    let frame_log_render = frame_log.clone();
    struct StatelessHost {
        log: Rc<RefCell<Vec<String>>>,
    }
    impl Render for StatelessHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let log = self.log.clone();
            div().size_full().child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        let bars = demo_bars();
                        let mut model = ChartModel::default();
                        let mut main_axis = crate::pane::PaneAxis::default_main();
                        model
                            .try_replace_bars_and_autoscale(&bars, &mut main_axis.scale, 0.07, None)
                            .unwrap();
                        let panes = [main_axis];
                        let style = ChartStyle::dark();
                        let mut s = ValueSeries::new();
                        s.try_replace_all(&[(bars[0].timestamp, Some(bars[0].close))])
                            .unwrap();
                        let mut index_map = Vec::new();
                        align_timestamps_to_base(
                            model.primary_timestamps(),
                            s.timestamps(),
                            &mut index_map,
                        );
                        let series_frames = [SeriesFrame::from_aligned(
                            &PaneId::Main,
                            &s,
                            &index_map,
                            SeriesStyle::Line(LineStyle::default()),
                            &[],
                        )];
                        let p1 = OrderRecorder {
                            tag: "full-bg",
                            scope: PrimitiveScope::FullStack,
                            layer: PrimitiveLayer::BehindGrid,
                            band_h: 0.0,
                            log: log.clone(),
                        };
                        let p2 = OrderRecorder {
                            tag: "pane-bg",
                            scope: PrimitiveScope::Pane(PaneId::Main),
                            layer: PrimitiveLayer::BehindGrid,
                            band_h: 0.0,
                            log: log.clone(),
                        };
                        let p3 = OrderRecorder {
                            tag: "pane-above",
                            scope: PrimitiveScope::Pane(PaneId::Main),
                            layer: PrimitiveLayer::AboveSeries,
                            band_h: 20.0,
                            log: log.clone(),
                        };
                        let p4 = OrderRecorder {
                            tag: "full-above",
                            scope: PrimitiveScope::FullStack,
                            layer: PrimitiveLayer::AboveSeries,
                            band_h: 0.0,
                            log: log.clone(),
                        };
                        let s1 = PrimitiveScope::FullStack;
                        let s2 = PrimitiveScope::Pane(PaneId::Main);
                        let prim_frames = [
                            PrimitiveFrame {
                                scope: &s1,
                                primitive: &p1,
                            },
                            PrimitiveFrame {
                                scope: &s2,
                                primitive: &p2,
                            },
                            PrimitiveFrame {
                                scope: &s2,
                                primitive: &p3,
                            },
                            PrimitiveFrame {
                                scope: &s1,
                                primitive: &p4,
                            },
                        ];
                        let frame = ChartFrame::new(&model, &panes, &style)
                            .with_series(&series_frames)
                            .with_primitives(&prim_frames);
                        paint_chart_frame(frame, bounds, window, cx);
                    },
                )
                .size_full(),
            )
        }
    }
    let handle = cx.open_window(size(px(800.0), px(600.0)), move |_, _| StatelessHost {
        log: frame_log_render,
    });
    let win: gpui_kit::AnyWindowHandle = handle.into();
    frame_log.borrow_mut().clear();
    win.update(cx, |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
    assert_eq!(*frame_log.borrow(), expected_order);
}

#[gpui_kit::gpui::test]
fn pointer_event_pipeline_capture_right_click_leave_scroll_and_double_click(
    cx: &mut TestAppContext,
) {
    use crate::{
        ChartHitRegion, PointerAction, PointerEventKind, Primitive, PrimitiveHit, PrimitiveHitPass,
        PrimitivePaintContext, PrimitiveScope,
    };
    use gpui_kit::{App, Window};

    struct DraggablePrim {
        price: f64,
    }
    impl Primitive for DraggablePrim {
        fn scope(&self) -> PrimitiveScope {
            PrimitiveScope::Pane(PaneId::Main)
        }
        fn autoscale_info(
            &self,
            _model: &gpui_klinechart_core::ChartModel,
            _visible_range: std::ops::Range<usize>,
        ) -> Option<(f64, f64)> {
            Some((self.price, self.price))
        }
        fn paint_plot(
            &self,
            _ctx: &PrimitivePaintContext<'_>,
            _window: &mut Window,
            _cx: &mut App,
        ) {
        }
        fn hit_test(
            &self,
            _point: Point<Pixels>,
            pass: PrimitiveHitPass,
            _ctx: &PrimitivePaintContext<'_>,
        ) -> Option<PrimitiveHit> {
            (pass == PrimitiveHitPass::Plot)
                .then(|| PrimitiveHit::new("drag-handle", Some(CursorStyle::PointingHand)))
        }
    }

    let harness = open_chart(cx);
    let prim = Rc::new(RefCell::new(DraggablePrim { price: 105.0 }));
    let events = Rc::new(RefCell::new(
        Vec::<(PointerEventKind, ChartHitRegion)>::new(),
    ));
    let clicks = Rc::new(RefCell::new(Vec::<PointerEventKind>::new()));
    let ctx_menus = Rc::new(RefCell::new(0usize));
    let consume_mode = Rc::new(RefCell::new("none"));

    with_window(cx, &harness, |window, cx, chart| {
        window.render_frame(cx);
        let origin = window.find("chart-host").bounds().origin;
        let plot = origin + point(px(300.0), px(240.0));
        let outside = origin + point(px(950.0), px(240.0));
        let outside2 = origin + point(px(980.0), px(240.0));

        chart.update(cx, |chart, cx| {
            chart.try_add_primitive(Box::new(prim.clone()), cx).unwrap();
            let events_cb = events.clone();
            let prim_cb = prim.clone();
            let mode_cb = consume_mode.clone();
            chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                events_cb.borrow_mut().push((ev.kind, ev.region));
                let mode = *mode_cb.borrow();
                match mode {
                    "drag" => {
                        if matches!(ev.kind, PointerEventKind::Down | PointerEventKind::Move) {
                            prim_cb.borrow_mut().price = 180.0;
                            PointerAction::Consume
                        } else {
                            PointerAction::Propagate
                        }
                    }
                    "consume_right" => {
                        if ev.kind == PointerEventKind::ContextMenu
                            && ev.button == Some(MouseButton::Right)
                        {
                            PointerAction::Consume
                        } else {
                            PointerAction::Propagate
                        }
                    }
                    "consume_scroll" => {
                        if matches!(ev.kind, PointerEventKind::Scroll { .. }) {
                            PointerAction::Consume
                        } else {
                            PointerAction::Propagate
                        }
                    }
                    _ => PointerAction::Propagate,
                }
            })));
            let clicks_cb = clicks.clone();
            chart.set_on_click(Some(Rc::new(move |ev| {
                clicks_cb.borrow_mut().push(ev.kind);
            })));
            let ctx_cb = ctx_menus.clone();
            chart.set_on_context_menu(Some(Rc::new(move |_ev| {
                *ctx_cb.borrow_mut() += 1;
            })));
        });

        // 1. Hover over primitive updates hover cursor override.
        window.pointer_move(plot, None, cx);
        window.render_frame(cx);
        assert_eq!(
            chart.read(cx).state.borrow().cursor_style(),
            CursorStyle::PointingHand
        );

        // 2. Edge-triggered Leave fires ONCE when moving outside, not twice.
        events.borrow_mut().clear();
        window.pointer_move(outside, None, cx);
        window.pointer_move(outside2, None, cx);
        let leave_count = events
            .borrow()
            .iter()
            .filter(|(k, _)| *k == PointerEventKind::Leave)
            .count();
        assert_eq!(leave_count, 1);

        // 3. ExternalCapture: Consume on Down suppresses built-in pan, triggers
        //    immediate autoscale refit (price -> 180.0), and keeps receiving
        //    Move + Up even when dragging OUTSIDE the chart bounds.
        *consume_mode.borrow_mut() = "drag";
        events.borrow_mut().clear();
        let viewport_before = chart.read(cx).state.borrow().viewport_snapshot();
        window.pointer_down(plot, MouseButton::Left, cx);
        assert!(chart.read(cx).state.borrow().panes[0].scale.max() >= 180.0);
        window.pointer_move(outside, Some(MouseButton::Left), cx);
        window.pointer_up(outside, MouseButton::Left, cx);
        assert_eq!(
            chart.read(cx).state.borrow().viewport_snapshot(),
            viewport_before
        );
        let kinds: Vec<PointerEventKind> = events.borrow().iter().map(|(k, _)| *k).collect();
        assert!(kinds.contains(&PointerEventKind::Down));
        assert!(kinds.contains(&PointerEventKind::Move));
        let up_pos = kinds
            .iter()
            .position(|k| *k == PointerEventKind::Up)
            .expect("expected Up on external capture release");
        let leave_pos = kinds
            .iter()
            .position(|k| *k == PointerEventKind::Leave)
            .expect("expected Leave after releasing external capture outside bounds");
        assert!(leave_pos > up_pos);

        // 4. Right click: unconsumed fires ContextMenu; consumed suppresses it.
        *consume_mode.borrow_mut() = "none";
        window.pointer_down(plot, MouseButton::Right, cx);
        window.pointer_up(plot, MouseButton::Right, cx);
        assert_eq!(*ctx_menus.borrow(), 1);

        *consume_mode.borrow_mut() = "consume_right";
        window.pointer_down(plot, MouseButton::Right, cx);
        window.pointer_up(plot, MouseButton::Right, cx);
        assert_eq!(*ctx_menus.borrow(), 1);

        // 5. Scroll consume suppresses built-in time pan/zoom.
        *consume_mode.borrow_mut() = "consume_scroll";
        let vp_before_scroll = chart.read(cx).state.borrow().viewport_snapshot();
        scroll_at(window, plot, 0.0, -60.0, cx);
        assert_eq!(
            chart.read(cx).state.borrow().viewport_snapshot(),
            vp_before_scroll
        );

        // 6. Click vs DoubleClick mutual exclusion:
        //    single click -> [Click]; double click (2 presses) -> [Click, DoubleClick]
        //    (second release emits DoubleClick only, never a duplicate Click).
        *consume_mode.borrow_mut() = "none";
        clicks.borrow_mut().clear();
        window.click_with_options(
            "chart-host",
            ClickOptions::new()
                .with_offset(point(px(300.0), px(240.0)))
                .with_count(1),
            cx,
        );
        assert_eq!(*clicks.borrow(), vec![PointerEventKind::Click]);
        clicks.borrow_mut().clear();
        window.click_with_options(
            "chart-host",
            ClickOptions::new()
                .with_offset(point(px(300.0), px(240.0)))
                .with_count(2),
            cx,
        );
        assert_eq!(
            *clicks.borrow(),
            vec![PointerEventKind::Click, PointerEventKind::DoubleClick]
        );
    });
}

#[gpui_kit::test]
fn entity_dynamic_price_axis_width_compacts_and_expands_for_wide_prices(cx: &mut TestAppContext) {
    let harness = open_chart(cx);
    let compact_width = with_window(cx, &harness, |window, cx, chart| {
        window.render_frame(cx);
        chart.read(cx).state.borrow().value_axis_width
    });
    assert!(
        (58.0..88.0).contains(&compact_width),
        "expected compact dynamic width for ~100.00 prices, got {compact_width}"
    );

    let wide_bars: Vec<Bar> = (0..30)
        .map(|i| {
            let p = 65_432.5 + i as f64 * 12.25;
            Bar::new(i * 60, p, p + 5.0, p - 5.0, p + 2.0, 100.0).unwrap()
        })
        .collect();
    let wide_width = with_window(cx, &harness, |window, cx, chart| {
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&wide_bars, 0.07, cx).unwrap();
        });
        window.render_frame(cx);
        chart.read(cx).state.borrow().value_axis_width
    });
    assert!(
        wide_width > compact_width,
        "expected axis to expand for 65432.50 prices ({wide_width} <= {compact_width})"
    );
}

#[gpui_kit::test]
fn entity_pane_primitives_paint_when_visible_range_is_empty(cx: &mut TestAppContext) {
    struct CountingPanePrimitive {
        scope: crate::primitive::PrimitiveScope,
        layer: crate::primitive::PrimitiveLayer,
        hits: Rc<RefCell<usize>>,
    }
    impl crate::primitive::Primitive for CountingPanePrimitive {
        fn scope(&self) -> crate::primitive::PrimitiveScope {
            self.scope.clone()
        }
        fn layer(&self) -> crate::primitive::PrimitiveLayer {
            self.layer
        }
        fn paint_plot(
            &self,
            _ctx: &crate::primitive::PrimitivePaintContext<'_>,
            _window: &mut Window,
            _cx: &mut gpui_kit::App,
        ) {
            *self.hits.borrow_mut() += 1;
        }
    }

    let behind_hits = Rc::new(RefCell::new(0usize));
    let above_hits = Rc::new(RefCell::new(0usize));
    let harness = open_chart(cx);
    with_window(cx, &harness, |window, cx, chart| {
        chart.update(cx, |chart, cx| {
            chart
                .try_add_primitive(
                    Box::new(CountingPanePrimitive {
                        scope: crate::primitive::PrimitiveScope::Pane(PaneId::Main),
                        layer: crate::primitive::PrimitiveLayer::BehindSeries,
                        hits: behind_hits.clone(),
                    }),
                    cx,
                )
                .unwrap();
            chart
                .try_add_primitive(
                    Box::new(CountingPanePrimitive {
                        scope: crate::primitive::PrimitiveScope::Pane(PaneId::Main),
                        layer: crate::primitive::PrimitiveLayer::AboveSeries,
                        hits: above_hits.clone(),
                    }),
                    cx,
                )
                .unwrap();
            // Force visible range to be empty while keeping a valid TimeProjection.
            chart
                .state
                .borrow_mut()
                .model
                .time_scale_mut()
                .try_set_right_offset(10_000.0)
                .unwrap();
        });
        window.render_frame(cx);
        assert!(
            *behind_hits.borrow() > 0,
            "BehindSeries pane primitive must paint even when visible range is empty"
        );
        assert!(
            *above_hits.borrow() > 0,
            "AboveSeries pane primitive must paint even when visible range is empty"
        );
    });
}

#[gpui_kit::test]
fn entity_empty_bar_store_paints_and_hits_pane_primitives(cx: &mut TestAppContext) {
    struct EmptyStorePrimitive {
        paint_calls: Rc<RefCell<usize>>,
        hit_calls: Rc<RefCell<usize>>,
    }
    impl crate::primitive::Primitive for EmptyStorePrimitive {
        fn scope(&self) -> crate::primitive::PrimitiveScope {
            crate::primitive::PrimitiveScope::Pane(PaneId::Main)
        }
        fn layer(&self) -> crate::primitive::PrimitiveLayer {
            crate::primitive::PrimitiveLayer::BehindSeries
        }
        fn paint_plot(
            &self,
            _ctx: &crate::primitive::PrimitivePaintContext<'_>,
            _window: &mut Window,
            _cx: &mut gpui_kit::App,
        ) {
            *self.paint_calls.borrow_mut() += 1;
        }
        fn hit_test(
            &self,
            _point: Point<Pixels>,
            pass: crate::primitive::PrimitiveHitPass,
            _ctx: &crate::primitive::PrimitivePaintContext<'_>,
        ) -> Option<crate::primitive::PrimitiveHit> {
            if pass == crate::primitive::PrimitiveHitPass::Plot {
                *self.hit_calls.borrow_mut() += 1;
                Some(crate::primitive::PrimitiveHit::new(
                    std::borrow::Cow::Borrowed("empty_prim"),
                    Some(CursorStyle::PointingHand),
                ))
            } else {
                None
            }
        }
    }

    let paint_calls = Rc::new(RefCell::new(0usize));
    let hit_calls = Rc::new(RefCell::new(0usize));
    let chart = cx.update(|cx| cx.new(|_| KLineChart::new()));
    let win_chart = chart.clone();
    let window = cx.open_window(size(px(800.0), px(600.0)), move |_, _| ChartHost {
        chart: win_chart,
    });
    let harness = Harness { window, chart };
    with_window(cx, &harness, |window, cx, chart| {
        chart.update(cx, |chart, cx| {
            assert_eq!(chart.bar_count(), 0);
            chart
                .try_add_primitive(
                    Box::new(EmptyStorePrimitive {
                        paint_calls: paint_calls.clone(),
                        hit_calls: hit_calls.clone(),
                    }),
                    cx,
                )
                .unwrap();
        });
        window.render_frame(cx);
        assert!(
            *paint_calls.borrow() > 0,
            "Pane primitive must paint on empty BarStore"
        );
        let origin = chart_origin(window, &chart);
        window.pointer_move(origin + point(px(200.0), px(200.0)), None, cx);
        assert!(
            *hit_calls.borrow() > 0,
            "Pane primitive must receive hit_test on empty BarStore"
        );
    });
}

#[gpui_kit::test]
fn entity_crosshair_modes_and_shift_temporary_magnet_work_end_to_end(cx: &mut TestAppContext) {
    use gpui_kit::Modifiers;

    use crate::CrosshairMode;

    let harness = open_chart(cx);
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    harness.chart.update(cx, |chart, _| {
        chart.set_on_crosshair_change(Some(Rc::new(move |info| {
            sink.borrow_mut().push(info);
        })));
    });

    with_window(cx, &harness, |window, cx, chart| {
        window.render_frame(cx);
        let origin = chart_origin(window, &chart);
        let (bar_x, bar, y_near, y_far) = {
            let state = chart.read(cx);
            let state = state.state.borrow();
            let (local_px, local_py, plot_w, _) = state.plot_area().unwrap();
            let plot_x = f32::from(origin.x) as f64 + local_px;
            let plot_y = f32::from(origin.y) as f64 + local_py;
            let panes = state.pane_layout().unwrap();
            let main_rect = panes[0];
            let time_proj = state
                .model
                .time_scale()
                .projection(plot_x, plot_w, state.model.view_len())
                .unwrap();
            let price_proj = state.panes[0]
                .scale
                .projection(main_rect.top, main_rect.height)
                .unwrap();
            // Pick a bar near the horizontal center where high/low sit far from pane edges.
            let target_x = plot_x + plot_w * 0.4;
            let idx = time_proj.x_to_nearest_index(target_x).unwrap();
            let bar_x = time_proj.bar_center_x(idx).unwrap();
            let bar = state.model.view_bar(idx).unwrap();
            let y_close = price_proj.value_to_y(bar.close).unwrap();
            let y_high = price_proj.value_to_y(bar.high).unwrap();
            let y_near = y_close - 10.0;
            let y_far = (y_high - 60.0).max(plot_y + 4.0);
            assert!((y_near - y_close).abs() <= 28.0);
            assert!((y_far - y_high).abs() > 28.0);
            (bar_x, bar, y_near, y_far)
        };
        let near_pt = point(px(bar_x as f32), px(y_near as f32));
        let far_pt = point(px(bar_x as f32), px(y_far as f32));

        // 1. Default Normal mode reports free price.
        assert_eq!(chart.read(cx).crosshair_mode(), CrosshairMode::Normal);
        window.pointer_move(near_pt, None, cx);
        window.render_frame(cx);
        let normal_price = events.borrow().last().unwrap().as_ref().unwrap().2;
        assert!((normal_price - bar.close).abs() > 1e-4);

        // 2. Magnet snaps even far away (> 28px).
        chart.update(cx, |chart, cx| {
            chart.set_crosshair_mode(CrosshairMode::Magnet, cx);
        });
        window.pointer_move(far_pt, None, cx);
        window.render_frame(cx);
        let magnet_price = events.borrow().last().unwrap().as_ref().unwrap().2;
        assert!((magnet_price - bar.high).abs() < 1e-9);

        // 3. MagnetWeak snaps within 28px and stays free beyond 28px.
        chart.update(cx, |chart, cx| {
            chart.set_crosshair_mode(CrosshairMode::MagnetWeak, cx);
        });
        window.pointer_move(near_pt, None, cx);
        window.render_frame(cx);
        let weak_near = events.borrow().last().unwrap().as_ref().unwrap().2;
        assert!((weak_near - bar.close).abs() < 1e-9);

        window.pointer_move(far_pt, None, cx);
        window.render_frame(cx);
        let weak_far = events.borrow().last().unwrap().as_ref().unwrap().2;
        assert!((weak_far - bar.high).abs() > 1e-3);

        // 4. Hidden emits None even while Shift is held.
        chart.update(cx, |chart, cx| {
            chart.set_crosshair_mode(CrosshairMode::Hidden, cx);
        });
        window.pointer_move(near_pt, None, cx);
        window.render_frame(cx);
        assert!(events.borrow().last().unwrap().is_none());
        window.change_modifiers(
            Modifiers {
                shift: true,
                ..Default::default()
            },
            cx,
        );
        window.render_frame(cx);
        assert_eq!(
            chart.read(cx).effective_crosshair_mode(),
            CrosshairMode::Hidden
        );
        assert!(events.borrow().last().unwrap().is_none());
        window.change_modifiers(Modifiers::default(), cx);
        window.render_frame(cx);

        // 5. Cmd/Ctrl temporary magnet in Normal mode while focused and hovering stationary.
        // Shift must NOT engage temporary magnet snapping (reserved for line-drawing axis lock).
        chart.update(cx, |chart, cx| {
            chart.set_crosshair_mode(CrosshairMode::Normal, cx);
        });
        window.pointer_move(near_pt, None, cx);
        window.pointer_down(near_pt, MouseButton::Left, cx);
        window.pointer_up(near_pt, MouseButton::Left, cx);
        window.render_frame(cx);
        assert!(!chart.read(cx).temporary_magnet_active());
        assert_eq!(
            chart.read(cx).effective_crosshair_mode(),
            CrosshairMode::Normal
        );
        let before_magnet = events.borrow().last().unwrap().as_ref().unwrap().2;
        assert!((before_magnet - bar.close).abs() > 1e-4);

        window.change_modifiers(
            Modifiers {
                shift: true,
                ..Default::default()
            },
            cx,
        );
        window.render_frame(cx);
        assert!(!chart.read(cx).temporary_magnet_active());
        assert_eq!(
            chart.read(cx).effective_crosshair_mode(),
            CrosshairMode::Normal
        );
        let during_shift = events.borrow().last().unwrap().as_ref().unwrap().2;
        assert!((during_shift - bar.close).abs() > 1e-4);

        // Non-secondary modifier (Ctrl on macOS, Cmd on Windows/Linux) must NOT
        // engage temporary magnet snapping to avoid misleading macOS Ctrl+Click
        // users whose clicks AppKit/GPUI converts into right-click ContextMenu.
        let non_secondary = if cx.platform_info().is_mac() {
            Modifiers::control()
        } else {
            Modifiers::super_key()
        };
        let secondary = Modifiers::secondary_key(cx);

        window.change_modifiers(non_secondary, cx);
        window.render_frame(cx);
        assert!(!chart.read(cx).temporary_magnet_active());
        assert_eq!(
            chart.read(cx).effective_crosshair_mode(),
            CrosshairMode::Normal
        );
        let during_non_secondary = events.borrow().last().unwrap().as_ref().unwrap().2;
        assert!((during_non_secondary - bar.close).abs() > 1e-4);

        window.change_modifiers(secondary, cx);
        window.render_frame(cx);
        assert!(chart.read(cx).temporary_magnet_active());
        assert_eq!(
            chart.read(cx).effective_crosshair_mode(),
            CrosshairMode::Magnet
        );
        let during_magnet = events.borrow().last().unwrap().as_ref().unwrap().2;
        assert!((during_magnet - bar.close).abs() < 1e-9);

        window.change_modifiers(Modifiers::default(), cx);
        window.render_frame(cx);
        assert!(!chart.read(cx).temporary_magnet_active());
        assert_eq!(
            chart.read(cx).effective_crosshair_mode(),
            CrosshairMode::Normal
        );
        let after_magnet = events.borrow().last().unwrap().as_ref().unwrap().2;
        assert!((after_magnet - bar.close).abs() > 1e-4);
    });
}

#[gpui_kit::test]
fn entity_reordering_pane_above_main_renders_and_reports_pane_rects(cx: &mut TestAppContext) {
    let harness = open_chart(cx);
    let bars = demo_bars();
    let rsi = PaneId::named("rsi");
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();

    harness.chart.update(cx, |chart, cx| {
        let mut s = ValueSeries::new();
        let pts: Vec<(i64, Option<f64>)> = bars
            .iter()
            .enumerate()
            .map(|(i, b)| (b.timestamp, Some(30.0 + (i % 40) as f64)))
            .collect();
        s.try_replace_all(&pts).unwrap();
        chart
            .try_add_series(s, rsi.clone(), theme_line(0), cx)
            .unwrap();
        chart.try_move_pane(&rsi, 0, cx).unwrap();
        chart.set_on_crosshair_change(Some(Rc::new(move |info| {
            sink.borrow_mut().push(info);
        })));
    });

    with_window(cx, &harness, |window, cx, chart| {
        window.render_frame(cx);
        assert_eq!(chart.read(cx).pane_ids(), vec![rsi.clone(), PaneId::Main]);
        let rects = chart.read(cx).pane_rects().unwrap();
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[0].0, rsi);
        assert_eq!(rects[1].0, PaneId::Main);
        assert!(rects[0].1.origin.y < rects[1].1.origin.y);

        let rsi_center = point(
            rects[0].1.origin.x + px(f32::from(rects[0].1.size.width) * 0.5),
            rects[0].1.origin.y + px(f32::from(rects[0].1.size.height) * 0.5),
        );
        let main_center = point(
            rects[1].1.origin.x + px(f32::from(rects[1].1.size.width) * 0.5),
            rects[1].1.origin.y + px(f32::from(rects[1].1.size.height) * 0.5),
        );

        window.pointer_move(rsi_center, None, cx);
        window.render_frame(cx);
        assert_eq!(
            events.borrow().last().unwrap().as_ref().map(|e| &e.0),
            Some(&rsi)
        );

        window.pointer_move(main_center, None, cx);
        window.render_frame(cx);
        assert_eq!(
            events.borrow().last().unwrap().as_ref().map(|e| &e.0),
            Some(&PaneId::Main)
        );
    });
}

#[gpui_kit::test]
fn entity_external_crosshair_renders_without_loop_and_yields_to_local_cursor(
    cx: &mut TestAppContext,
) {
    use crate::CrosshairMode;

    let harness = open_chart(cx);
    let bars = demo_bars();
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();

    harness.chart.update(cx, |chart, _| {
        chart.set_on_crosshair_change(Some(Rc::new(move |info| {
            sink.borrow_mut().push(info);
        })));
    });

    with_window(cx, &harness, |window, cx, chart| {
        window.render_frame(cx);
        let target_ts = bars[80].timestamp;
        chart.update(cx, |chart, cx| {
            chart.set_external_crosshair(Some(target_ts), cx);
        });
        window.render_frame(cx);
        assert_eq!(chart.read(cx).external_crosshair(), Some(target_ts));
        assert!(
            events.borrow().is_empty(),
            "set_external_crosshair must never emit on_crosshair_change"
        );

        // Local cursor overrides external crosshair and fires callback.
        let rects = chart.read(cx).pane_rects().unwrap();
        let inside = point(
            rects[0].1.origin.x + px(f32::from(rects[0].1.size.width) * 0.5),
            rects[0].1.origin.y + px(f32::from(rects[0].1.size.height) * 0.5),
        );
        window.pointer_move(inside, None, cx);
        window.render_frame(cx);
        assert!(events.borrow().last().unwrap().is_some());
        assert_eq!(chart.read(cx).external_crosshair(), Some(target_ts));

        // Leaving restores external crosshair without clearing it.
        window.pointer_move(point(px(2000.0), px(2000.0)), None, cx);
        window.render_frame(cx);
        assert!(events.borrow().last().unwrap().is_none());
        assert_eq!(chart.read(cx).external_crosshair(), Some(target_ts));

        // Hidden mode suppresses drawing while keeping timestamp stored.
        chart.update(cx, |chart, cx| {
            chart.set_crosshair_mode(CrosshairMode::Hidden, cx);
        });
        window.render_frame(cx);
        assert_eq!(chart.read(cx).external_crosshair(), Some(target_ts));

        chart.update(cx, |chart, cx| {
            chart.set_external_crosshair(None, cx);
        });
        window.render_frame(cx);
        assert_eq!(chart.read(cx).external_crosshair(), None);
    });
}

#[gpui_kit::test]
fn entity_multi_chart_cross_timeframe_sync_has_no_callback_loop(cx: &mut TestAppContext) {
    struct DualChartHost {
        c15m: Entity<KLineChart>,
        c1h: Entity<KLineChart>,
    }
    impl Render for DualChartHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("dual-host")
                .test_support()
                .flex()
                .flex_col()
                .size_full()
                .child(
                    div()
                        .id("top-15m")
                        .w_full()
                        .h(px(300.0))
                        .child(self.c15m.clone()),
                )
                .child(
                    div()
                        .id("bot-1h")
                        .w_full()
                        .h(px(300.0))
                        .child(self.c1h.clone()),
                )
        }
    }

    let bars_15m: Vec<Bar> = (0..80)
        .map(|i| {
            let close = 100.0 + i as f64 * 0.2;
            Bar::new(i * 900, close, close + 0.5, close - 0.5, close, 100.0).unwrap()
        })
        .collect();
    let bars_1h: Vec<Bar> = (0..20)
        .map(|i| {
            let close = 100.0 + i as f64 * 0.8;
            Bar::new(i * 3600, close, close + 1.0, close - 1.0, close, 400.0).unwrap()
        })
        .collect();

    let (c15m, c1h) = cx.update(|cx| {
        let c15m = cx.new(|_| KLineChart::new());
        let c1h = cx.new(|_| KLineChart::new());
        c15m.update(cx, |c, cx| c.try_set_bars(&bars_15m, 0.07, cx).unwrap());
        c1h.update(cx, |c, cx| c.try_set_bars(&bars_1h, 0.07, cx).unwrap());
        (c15m, c1h)
    });

    let captured_15m = Rc::new(RefCell::new(Vec::new()));
    let sink_15m = captured_15m.clone();
    let captured_1h = Rc::new(RefCell::new(Vec::new()));
    let sink_1h = captured_1h.clone();
    let vp_events_15m = Rc::new(RefCell::new(0usize));
    let vp_sink = vp_events_15m.clone();
    c15m.update(cx, |c, _| {
        c.set_on_crosshair_change(Some(Rc::new(move |info| {
            sink_15m.borrow_mut().push(info);
        })));
        c.set_on_viewport_change(Some(Rc::new(move |_, _| {
            *vp_sink.borrow_mut() += 1;
        })));
    });
    c1h.update(cx, |c, _| {
        c.set_on_crosshair_change(Some(Rc::new(move |info| {
            sink_1h.borrow_mut().push(info);
        })));
    });

    let w_c15m = c15m.clone();
    let w_c1h = c1h.clone();
    let handle = cx.open_window(size(px(800.0), px(600.0)), move |_, _| DualChartHost {
        c15m: w_c15m,
        c1h: w_c1h,
    });
    let window_handle: gpui_kit::AnyWindowHandle = handle.into();
    cx.update_window(window_handle, move |_, window, cx| {
        window.render_frame(cx);

        // 1. Sync visible_time_range from 15m zoom/pan into 1h.
        c15m.update(cx, |c, cx| {
            c.try_set_visible_time_range(3600, 3600 * 10, cx).unwrap();
        });
        window.render_frame(cx);
        let (from, to) = c15m.read(cx).visible_time_range().unwrap();
        assert!(*vp_events_15m.borrow() >= 1);
        c1h.update(cx, |c, cx| {
            c.try_set_visible_time_range(from, to, cx).unwrap();
        });
        window.render_frame(cx);
        let (h_from, h_to) = c1h.read(cx).visible_time_range().unwrap();
        assert!(h_from <= to && h_to >= from);

        // 2. Hover 15m at an intra-hour timestamp (e.g. 5 * 3600 + 1800) and propagate to 1h.
        let (target_ts, target_x) = {
            let chart = c15m.read(cx);
            let st = chart.state.borrow();
            let (plot_x, _, plot_w, _) = st.plot_area().unwrap();
            let proj = st
                .model
                .time_scale()
                .projection(plot_x, plot_w, st.model.view_len())
                .unwrap();
            let idx = 22usize; // 22 * 900 = 19800 = 5 * 3600 + 1800
            let ts = bars_15m[idx].timestamp;
            assert_eq!(ts % 3600, 1800);
            (ts, proj.bar_center_x(idx).unwrap())
        };
        let top_rects = c15m.read(cx).pane_rects().unwrap();
        let top_pt = point(
            px(target_x as f32),
            top_rects[0].1.origin.y + px(f32::from(top_rects[0].1.size.height) * 0.5),
        );
        window.pointer_move(top_pt, None, cx);
        window.render_frame(cx);
        let synced_ts = captured_15m
            .borrow()
            .last()
            .and_then(|o| o.as_ref().map(|e| e.1))
            .unwrap();
        assert_eq!(synced_ts, target_ts);

        c1h.update(cx, |c, cx| {
            c.set_external_crosshair(Some(synced_ts), cx);
        });
        window.render_frame(cx);
        assert_eq!(c1h.read(cx).external_crosshair(), Some(target_ts));
        assert!(
            captured_1h.borrow().is_empty(),
            "external crosshair sync into 1h must not trigger 1h's on_crosshair_change"
        );

        // Verify containing-bar snap resolves 19800 -> 18000 (5h bar) in 1h chart.
        let chart_1h = c1h.read(cx);
        let st_1h = chart_1h.state.borrow();
        let (px1, _, pw1, _) = st_1h.plot_area().unwrap();
        let proj_1h = st_1h
            .model
            .time_scale()
            .projection(px1, pw1, st_1h.model.view_len())
            .unwrap();
        let resolved = crate::runtime::crosshair::resolve_external_crosshair(
            target_ts,
            st_1h.crosshair_mode(),
            px1,
            pw1,
            &st_1h.model,
            Some(&proj_1h),
        )
        .unwrap();
        assert_eq!(resolved.timestamp, Some(18000));
    })
    .unwrap();
}

#[gpui_kit::test]
fn entity_multi_chart_observer_bidirectional_sync_handles_handoff_and_prevents_echo(
    cx: &mut TestAppContext,
) {
    struct SyncHub {
        syncing: bool,
        local_crosshair: [Option<i64>; 3],
        last_crosshair_source: Option<usize>,
        crosshair_dirty: bool,
        viewport_source: Option<usize>,
        last_pushed_range: [Option<(i64, i64)>; 3],
        crosshair_events: [usize; 3],
        viewport_sync_passes: usize,
    }

    struct TripleSyncHost {
        charts: [Entity<KLineChart>; 3],
        hub: Rc<RefCell<SyncHub>>,
    }

    impl TripleSyncHost {
        fn new(
            charts: [Entity<KLineChart>; 3],
            hub: Rc<RefCell<SyncHub>>,
            cx: &mut Context<Self>,
        ) -> Self {
            for idx in 0..3 {
                let hub_ch = hub.clone();
                let hub_vp = hub.clone();
                charts[idx].update(cx, |c, _| {
                    c.set_on_crosshair_change(Some(Rc::new(move |info| {
                        let mut st = hub_ch.borrow_mut();
                        st.crosshair_events[idx] += 1;
                        let next_ts = info.map(|(_, ts, _)| ts);
                        if st.local_crosshair[idx] != next_ts {
                            st.local_crosshair[idx] = next_ts;
                            if next_ts.is_some() {
                                st.last_crosshair_source = Some(idx);
                            }
                            st.crosshair_dirty = true;
                        }
                    })));
                    c.set_on_viewport_change(Some(Rc::new(move |_, _| {
                        let mut st = hub_vp.borrow_mut();
                        if !st.syncing {
                            st.viewport_source = Some(idx);
                        }
                    })));
                });
                cx.observe(&charts[idx], |this, _, cx| {
                    this.on_chart_notified(cx);
                })
                .detach();
            }
            Self { charts, hub }
        }

        fn on_chart_notified(&mut self, cx: &mut Context<Self>) {
            let (crosshair_action, viewport_src) = {
                let mut st = self.hub.borrow_mut();
                if st.syncing {
                    return;
                }
                let ch = if st.crosshair_dirty {
                    st.crosshair_dirty = false;
                    let active = st
                        .last_crosshair_source
                        .filter(|&i| st.local_crosshair[i].is_some())
                        .or_else(|| (0..3).find(|&i| st.local_crosshair[i].is_some()))
                        .map(|i| (i, st.local_crosshair[i].unwrap()));
                    Some(active)
                } else {
                    None
                };
                let vp = st.viewport_source.take();
                (ch, vp)
            };

            if let Some(active) = crosshair_action {
                self.hub.borrow_mut().syncing = true;
                for (idx, chart) in self.charts.iter().enumerate() {
                    let target = match active {
                        Some((src, _)) if src == idx => None,
                        Some((_, ts)) => Some(ts),
                        None => None,
                    };
                    chart.update(cx, |c, cx| {
                        c.set_external_crosshair(target, cx);
                    });
                }
                self.hub.borrow_mut().syncing = false;
            }

            if let Some(src) = viewport_src
                && let Some((from, to)) = self.charts[src].read(cx).visible_time_range()
            {
                let is_echo = {
                    let mut st = self.hub.borrow_mut();
                    if st.last_pushed_range[src] == Some((from, to)) {
                        true
                    } else {
                        st.last_pushed_range[src] = None;
                        st.syncing = true;
                        st.viewport_sync_passes += 1;
                        false
                    }
                };
                if !is_echo {
                    for idx in 0..3 {
                        if idx == src {
                            continue;
                        }
                        self.charts[idx].update(cx, |c, cx| {
                            let _ = c.try_set_visible_time_range(from, to, cx);
                        });
                        let settled = self.charts[idx].read(cx).visible_time_range();
                        self.hub.borrow_mut().last_pushed_range[idx] = settled;
                    }
                    self.hub.borrow_mut().syncing = false;
                }
            }
        }
    }

    impl Render for TripleSyncHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("triple-sync-host")
                .test_support()
                .flex()
                .flex_col()
                .size_full()
                .child(
                    div()
                        .id("chart-5m")
                        .w_full()
                        .h(px(280.0))
                        .child(self.charts[0].clone()),
                )
                .child(
                    div()
                        .id("bottom-row")
                        .flex()
                        .flex_row()
                        .w_full()
                        .h(px(280.0))
                        .child(
                            div()
                                .id("chart-15m")
                                .w(px(450.0))
                                .h_full()
                                .child(self.charts[1].clone()),
                        )
                        .child(
                            div()
                                .id("chart-1h")
                                .w(px(450.0))
                                .h_full()
                                .child(self.charts[2].clone()),
                        ),
                )
        }
    }

    let make_bars = |count: i64, step: i64| -> Vec<Bar> {
        (0..count)
            .map(|i| {
                let close = 100.0 + i as f64 * (step as f64 / 3600.0);
                Bar::new(i * step, close, close + 0.8, close - 0.8, close, 100.0).unwrap()
            })
            .collect()
    };
    let bars_5m = make_bars(480, 300); // 40h
    let bars_15m = make_bars(160, 900); // 40h
    let bars_1h = make_bars(40, 3600); // 40h

    let charts = cx.update(|cx| {
        let c5 = cx.new(|_| KLineChart::new());
        let c15 = cx.new(|_| KLineChart::new());
        let c1h = cx.new(|_| KLineChart::new());
        c5.update(cx, |c, cx| c.try_set_bars(&bars_5m, 0.07, cx).unwrap());
        c15.update(cx, |c, cx| c.try_set_bars(&bars_15m, 0.07, cx).unwrap());
        c1h.update(cx, |c, cx| c.try_set_bars(&bars_1h, 0.07, cx).unwrap());
        [c5, c15, c1h]
    });

    let hub = Rc::new(RefCell::new(SyncHub {
        syncing: false,
        local_crosshair: [None; 3],
        last_crosshair_source: None,
        crosshair_dirty: false,
        viewport_source: None,
        last_pushed_range: [None; 3],
        crosshair_events: [0; 3],
        viewport_sync_passes: 0,
    }));

    let host_charts = charts.clone();
    let host_hub = hub.clone();
    let handle = cx.open_window(size(px(900.0), px(600.0)), move |_, cx| {
        TripleSyncHost::new(host_charts, host_hub, cx)
    });
    let window_handle: gpui_kit::AnyWindowHandle = handle.into();

    cx.update_window(window_handle, move |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();

    // Reset counters after initial layout/fit.
    {
        let mut st = hub.borrow_mut();
        st.crosshair_events = [0; 3];
        st.viewport_sync_passes = 0;
        st.viewport_source = None;
        st.last_pushed_range = [None; 3];
    }

    // 1. Hover 5m bar at an intra-hour timestamp -> 15m and 1h receive external_crosshair.
    let (ts_5m, pt_5m, ts_1h, pt_1h) = cx
        .update_window(window_handle, |_, _, cx| {
            let (ts_5m, x_5m_rel) = {
                let c = charts[0].read(cx);
                let st = c.state.borrow();
                let (px0, _, pw0, _) = st.plot_area().unwrap();
                let proj = st
                    .model
                    .time_scale()
                    .projection(px0, pw0, st.model.view_len())
                    .unwrap();
                let (left, right) = st.visible_strict_range().unwrap();
                let mid = ((left + right) / 2).clamp(0, (bars_5m.len() - 1) as i64) as usize;
                let idx = if bars_5m[mid].timestamp % 3600 == 0 && mid + 1 < bars_5m.len() {
                    mid + 1
                } else {
                    mid
                };
                assert_ne!(bars_5m[idx].timestamp % 3600, 0);
                (
                    bars_5m[idx].timestamp,
                    proj.bar_center_x(idx).unwrap() - px0,
                )
            };
            let rects_5m = charts[0].read(cx).pane_rects().unwrap();
            let pt_5m = point(
                rects_5m[0].1.origin.x + px(x_5m_rel as f32),
                rects_5m[0].1.origin.y + px(f32::from(rects_5m[0].1.size.height) * 0.5),
            );

            let (ts_1h, x_1h_rel) = {
                let c = charts[2].read(cx);
                let st = c.state.borrow();
                let (px2, _, pw2, _) = st.plot_area().unwrap();
                let proj = st
                    .model
                    .time_scale()
                    .projection(px2, pw2, st.model.view_len())
                    .unwrap();
                let (left, right) = st.visible_strict_range().unwrap();
                let idx = ((left + right) / 2).clamp(0, (bars_1h.len() - 1) as i64) as usize;
                (
                    bars_1h[idx].timestamp,
                    proj.bar_center_x(idx).unwrap() - px2,
                )
            };
            let rects_1h = charts[2].read(cx).pane_rects().unwrap();
            let pt_1h = point(
                rects_1h[0].1.origin.x + px(x_1h_rel as f32),
                rects_1h[0].1.origin.y + px(f32::from(rects_1h[0].1.size.height) * 0.5),
            );
            (ts_5m, pt_5m, ts_1h, pt_1h)
        })
        .unwrap();

    cx.update_window(window_handle, |_, window, cx| {
        window.pointer_move(pt_5m, None, cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window_handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(charts[0].read(cx).external_crosshair(), None);
        assert_eq!(charts[1].read(cx).external_crosshair(), Some(ts_5m));
        assert_eq!(charts[2].read(cx).external_crosshair(), Some(ts_5m));
    })
    .unwrap();
    {
        let st = hub.borrow();
        assert!(st.crosshair_events[0] >= 1);
        assert_eq!(st.crosshair_events[1], 0);
        assert_eq!(st.crosshair_events[2], 0);
    }

    // 2. Direct handoff from 5m straight into 1h in a single pointer_move must not wipe peer crosshairs.
    cx.update_window(window_handle, |_, window, cx| {
        window.pointer_move(pt_1h, None, cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window_handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(charts[0].read(cx).external_crosshair(), Some(ts_1h));
        assert_eq!(charts[1].read(cx).external_crosshair(), Some(ts_1h));
        assert_eq!(charts[2].read(cx).external_crosshair(), None);
    })
    .unwrap();

    // 3. Leaving all charts clears external_crosshair everywhere.
    cx.update_window(window_handle, |_, window, cx| {
        window.pointer_move(point(px(450.0), px(590.0)), None, cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window_handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(charts[0].read(cx).external_crosshair(), None);
        assert_eq!(charts[1].read(cx).external_crosshair(), None);
        assert_eq!(charts[2].read(cx).external_crosshair(), None);
    })
    .unwrap();

    // 4. Bidirectional viewport sync: 5m -> 15m/1h with bounded passes and no echo overwrite.
    hub.borrow_mut().viewport_sync_passes = 0;
    let range_5m = cx
        .update_window(window_handle, |_, _, cx| {
            charts[0].update(cx, |c, cx| {
                c.try_set_visible_time_range(10 * 3600, 20 * 3600, cx)
                    .unwrap();
            });
            charts[0].read(cx).visible_time_range().unwrap()
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(window_handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window_handle, |_, _, cx| {
        let after_5m = charts[0].read(cx).visible_time_range().unwrap();
        let after_15m = charts[1].read(cx).visible_time_range().unwrap();
        let after_1h = charts[2].read(cx).visible_time_range().unwrap();
        assert_eq!(
            after_5m, range_5m,
            "5m range must not be overwritten by peer echo"
        );
        assert!(after_15m.0 <= range_5m.1 && after_15m.1 >= range_5m.0);
        assert!(after_1h.0 <= range_5m.1 && after_1h.1 >= range_5m.0);
        assert!(
            hub.borrow().viewport_sync_passes <= 2,
            "viewport sync echoed too many times: {}",
            hub.borrow().viewport_sync_passes
        );
    })
    .unwrap();

    // 5. Reverse direction: 1h -> 5m/15m with wider 24h window.
    hub.borrow_mut().viewport_sync_passes = 0;
    let range_1h = cx
        .update_window(window_handle, |_, _, cx| {
            charts[2].update(cx, |c, cx| {
                c.try_set_visible_time_range(5 * 3600, 29 * 3600, cx)
                    .unwrap();
            });
            charts[2].read(cx).visible_time_range().unwrap()
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(window_handle, |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window_handle, |_, _, cx| {
        let after_5m = charts[0].read(cx).visible_time_range().unwrap();
        let after_15m = charts[1].read(cx).visible_time_range().unwrap();
        let after_1h = charts[2].read(cx).visible_time_range().unwrap();
        assert_eq!(
            after_1h, range_1h,
            "1h range must not be overwritten by peer echo"
        );
        assert!(after_5m.0 <= range_1h.1 && after_5m.1 >= range_1h.0);
        assert!(after_15m.0 <= range_1h.1 && after_15m.1 >= range_1h.0);
        assert!(
            hub.borrow().viewport_sync_passes <= 2,
            "reverse viewport sync echoed too many times: {}",
            hub.borrow().viewport_sync_passes
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn entity_collapsed_pane_and_stateless_frame_without_main_render_cleanly(cx: &mut TestAppContext) {
    use crate::pane::PaneAxis;
    use crate::render::{ChartFrame, SeriesFrame, paint_chart_frame};
    use crate::style::{ChartStyle, LineStyle, SeriesStyle};
    use gpui_kit::canvas;
    use gpui_klinechart_core::{ChartModel, ValueScale, align_timestamps_to_base};

    struct StatelessNoMainHost;
    impl Render for StatelessNoMainHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                canvas(
                    |_, _, _| {},
                    |bounds, _, window, cx| {
                        let bars = demo_bars();
                        let mut model = ChartModel::default();
                        model.store_mut().try_replace_all(&bars).unwrap();
                        let rsi_id = PaneId::named("rsi");
                        let mut rsi = ValueSeries::new();
                        let pts: Vec<(i64, Option<f64>)> =
                            bars.iter().map(|b| (b.timestamp, Some(50.0))).collect();
                        rsi.try_replace_all(&pts).unwrap();
                        let mut index_map = Vec::new();
                        align_timestamps_to_base(
                            model.primary_timestamps(),
                            rsi.timestamps(),
                            &mut index_map,
                        );
                        let series_frames = [SeriesFrame::from_aligned(
                            &rsi_id,
                            &rsi,
                            &index_map,
                            SeriesStyle::Line(LineStyle::default()),
                            &[],
                        )];
                        // Include one normal named pane and one zero-weight collapsed pane, with no Main pane.
                        let panes = [
                            PaneAxis::new(
                                rsi_id.clone(),
                                ValueScale::new(ValueScaleMode::Linear, 0.0, 100.0).unwrap(),
                                1.0,
                            ),
                            PaneAxis::new(
                                PaneId::named("collapsed"),
                                ValueScale::new(ValueScaleMode::Linear, 0.0, 1.0).unwrap(),
                                0.0001,
                            ),
                        ];
                        let style = ChartStyle::dark();
                        let frame = ChartFrame::new(&model, &panes, &style)
                            .with_series(&series_frames)
                            .with_cursor(Some((40.0, 40.0)));
                        paint_chart_frame(frame, bounds, window, cx);
                    },
                )
                .size_full(),
            )
        }
    }

    // Tiny window forces tiny/collapsed pane heights while still rendering without panic.
    let handle = cx.open_window(size(px(240.0), px(40.0)), |_, _| StatelessNoMainHost);
    let win: gpui_kit::AnyWindowHandle = handle.into();
    win.update(cx, |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn primitive_context_exposes_crosshair_series_titles_and_raw_format(cx: &mut TestAppContext) {
    use std::cell::RefCell;
    use std::rc::Rc;

    use crate::error::ChartError;
    use crate::options::CrosshairMode;
    use crate::pane::{PaneAxis, SeriesId};
    use crate::primitive::{Primitive, PrimitivePaintContext, PrimitiveScope};
    use crate::render::{ChartFrame, PrimitiveFrame, SeriesFrame, paint_chart_frame};
    use crate::style::{
        ChartStyle, Color, HistogramColorMode, HistogramStyle, MainSeriesStyle, SeriesStyle,
    };
    use gpui_kit::{App, canvas};
    use gpui_klinechart_core::{ChartModel, ValueConstraint, ValueScale, align_timestamps_to_base};

    #[derive(Default)]
    struct Snapshot {
        crosshair_index: Option<usize>,
        main_style: Option<MainSeriesStyle>,
        titles: Vec<Option<String>>,
        values: Vec<Option<f64>>,
        formatted_raw: String,
    }

    struct Inspector {
        pane: PaneId,
        snap: Rc<RefCell<Snapshot>>,
    }

    impl Primitive for Inspector {
        fn scope(&self) -> PrimitiveScope {
            PrimitiveScope::Pane(self.pane.clone())
        }

        fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, _window: &mut Window, _cx: &mut App) {
            let mut snap = self.snap.borrow_mut();
            snap.crosshair_index = ctx.crosshair_index();
            snap.main_style = Some(ctx.main_series_style());
            snap.titles = ctx
                .pane_series()
                .map(|s| s.title.map(str::to_owned))
                .collect();
            let idx = ctx
                .crosshair_index()
                .or_else(|| ctx.model().view_len().checked_sub(1));
            snap.values = ctx
                .pane_series()
                .map(|s| idx.and_then(|i| s.value_at(ctx.model(), i)))
                .collect();
            snap.formatted_raw = ctx.format_raw_value(123.45);
        }
    }

    let bars = demo_bars();
    let main_snap = Rc::new(RefCell::new(Snapshot::default()));
    let main_inspector = Inspector {
        pane: PaneId::Main,
        snap: main_snap.clone(),
    };
    let chart = cx.update(|cx| {
        cx.new(|cx| {
            let mut chart = KLineChart::new();
            chart.try_set_bars(&bars, 0.05, cx).unwrap();
            let mut s = ValueSeries::new();
            let pts: Vec<(i64, Option<f64>)> = bars
                .iter()
                .enumerate()
                .map(|(i, b)| (b.timestamp, Some(100.0 + i as f64)))
                .collect();
            s.try_replace_all(&pts).unwrap();
            let sid = chart
                .try_add_series(
                    s,
                    PaneId::Main,
                    SeriesStyle::Line(crate::style::LineStyle::default()),
                    cx,
                )
                .unwrap();
            assert_eq!(chart.series_title(sid), None);
            chart
                .try_set_series_title(sid, Some("  SMA(5)  ".to_owned()), cx)
                .unwrap();
            assert_eq!(chart.series_title(sid), Some("SMA(5)".to_owned()));
            chart
                .try_set_series_title(sid, Some("   ".to_owned()), cx)
                .unwrap();
            assert_eq!(chart.series_title(sid), None);
            chart
                .try_set_series_title(sid, Some("EMA(5)".to_owned()), cx)
                .unwrap();
            assert_eq!(
                chart.try_set_series_title(SeriesId::new(999_999), Some("X".to_owned()), cx),
                Err(ChartError::SeriesNotFound {
                    series_id: SeriesId::new(999_999),
                })
            );
            assert_eq!(chart.series_title(sid), Some("EMA(5)".to_owned()));
            chart
                .try_set_pane_scale_mode(&PaneId::Main, ValueScaleMode::Percentage, cx)
                .unwrap();
            chart
                .try_add_primitive(Box::new(main_inspector), cx)
                .unwrap();
            chart
        })
    });

    let win_chart = chart.clone();
    let handle = cx.open_window(size(px(800.0), px(500.0)), move |_, _| ChartHost {
        chart: win_chart,
    });
    let win: gpui_kit::AnyWindowHandle = handle.into();
    win.update(cx, |_, window, cx| {
        window.render_frame(cx);
        {
            let snap = main_snap.borrow();
            assert_eq!(snap.crosshair_index, None);
            assert_eq!(snap.main_style, Some(MainSeriesStyle::Candlestick));
            assert_eq!(snap.titles, vec![Some("EMA(5)".to_owned())]);
            assert_eq!(snap.values, vec![Some(100.0 + (bars.len() - 1) as f64)]);
            assert_eq!(snap.formatted_raw, "123.45");
        }

        // Local hover sets crosshair_index.
        window.pointer_move(point(px(300.0), px(200.0)), None, cx);
        window.render_frame(cx);
        let hovered_idx = main_snap.borrow().crosshair_index;
        assert!(hovered_idx.is_some());

        // Value-axis cursor suppresses crosshair_index (even with external crosshair set).
        chart.update(cx, |chart, cx| {
            chart.set_external_crosshair(Some(bars[2].timestamp), cx);
        });
        window.pointer_move(point(px(770.0), px(200.0)), None, cx);
        window.render_frame(cx);
        assert_eq!(main_snap.borrow().crosshair_index, None);

        // Moving outside plot reveals external crosshair index.
        window.pointer_move(point(px(-20.0), px(-20.0)), None, cx);
        window.render_frame(cx);
        assert_eq!(main_snap.borrow().crosshair_index, Some(2));

        // Hidden mode suppresses crosshair_index.
        chart.update(cx, |chart, cx| {
            chart.set_crosshair_mode(CrosshairMode::Hidden, cx);
        });
        window.render_frame(cx);
        assert_eq!(main_snap.borrow().crosshair_index, None);
    })
    .unwrap();

    // Verify stateless paint_chart_frame forwards SeriesFrame metadata + view range + point override.
    let stateless_snap = Rc::new(RefCell::new(Snapshot::default()));
    let stateless_snap_render = stateless_snap.clone();
    struct StatelessLegendHost(Rc<RefCell<Snapshot>>);
    impl Render for StatelessLegendHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let snap_out = self.0.clone();
            div().size_full().child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        let bars = demo_bars();
                        let mut model = ChartModel::default();
                        model.store_mut().try_replace_all(&bars).unwrap();
                        model
                            .try_set_view_time_ranges(&[(bars[1].timestamp, bars[4].timestamp)])
                            .unwrap();
                        let mut hist = ValueSeries::non_negative();
                        let pts: Vec<(i64, Option<f64>)> = bars
                            .iter()
                            .enumerate()
                            .map(|(i, b)| (b.timestamp, Some(10.0 + i as f64)))
                            .collect();
                        hist.try_replace_all(&pts).unwrap();
                        let mut index_map = Vec::new();
                        align_timestamps_to_base(
                            model.primary_timestamps(),
                            hist.timestamps(),
                            &mut index_map,
                        );
                        let override_color = Color::from_rgb_hex(0xff00ff);
                        let mut point_colors = vec![None; pts.len()];
                        point_colors[2] = Some(override_color);
                        let sf = SeriesFrame::from_aligned(
                            &PaneId::Main,
                            &hist,
                            &index_map,
                            SeriesStyle::Histogram(HistogramStyle {
                                color_mode: HistogramColorMode::ByBaseline,
                                ..HistogramStyle::default()
                            }),
                            &point_colors,
                        )
                        .with_id(SeriesId::new(7))
                        .with_title("CustomHist");
                        assert_eq!(sf.constraint, ValueConstraint::NonNegative);
                        assert_eq!(sf.value_at(&model, 1), Some(12.0));
                        assert_eq!(sf.resolved_color_at(&model, Some(1)), override_color);
                        let series_frames = [sf];
                        let inspector = Inspector {
                            pane: PaneId::Main,
                            snap: snap_out.clone(),
                        };
                        let prim_frames = [PrimitiveFrame {
                            scope: &PrimitiveScope::Pane(PaneId::Main),
                            primitive: &inspector,
                        }];
                        let panes = [PaneAxis::main(
                            ValueScale::new(ValueScaleMode::Linear, 0.0, 200.0).unwrap(),
                        )];
                        let style = ChartStyle::dark();
                        let frame = ChartFrame::new(&model, &panes, &style)
                            .with_series(&series_frames)
                            .with_primitives(&prim_frames);
                        paint_chart_frame(frame, bounds, window, cx);
                    },
                )
                .size_full(),
            )
        }
    }
    let handle2 = cx.open_window(size(px(640.0), px(360.0)), move |_, _| {
        StatelessLegendHost(stateless_snap_render)
    });
    let win2: gpui_kit::AnyWindowHandle = handle2.into();
    win2.update(cx, |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
    assert_eq!(
        stateless_snap.borrow().titles,
        vec![Some("CustomHist".to_owned())]
    );
    assert_eq!(stateless_snap.borrow().values, vec![Some(13.0)]);
}

#[gpui_kit::test]
fn entity_try_upsert_series_last_only_fits_target_subpane_not_main(cx: &mut TestAppContext) {
    use crate::style::{LineStyle, SeriesStyle};

    let bars = demo_bars();
    let (chart, vol_id) = cx.update(|cx| {
        let mut sid = None;
        let chart = cx.new(|cx| {
            let mut chart = KLineChart::new();
            chart.try_set_bars(&bars, 0.07, cx).unwrap();
            let mut vol = ValueSeries::non_negative();
            let pts: Vec<(i64, Option<f64>)> =
                bars.iter().map(|b| (b.timestamp, Some(100.0))).collect();
            vol.try_replace_all(&pts).unwrap();
            sid = Some(
                chart
                    .try_add_series(
                        vol,
                        PaneId::named("volume"),
                        SeriesStyle::Line(LineStyle::default()),
                        cx,
                    )
                    .unwrap(),
            );
            chart
        });
        (chart, sid.unwrap())
    });

    let win_chart = chart.clone();
    let handle = cx.open_window(size(px(800.0), px(600.0)), move |_, _| ChartHost {
        chart: win_chart,
    });
    let win: gpui_kit::AnyWindowHandle = handle.into();
    win.update(cx, |_, window, cx| {
        window.render_frame(cx);
        let vol_before = chart
            .read(cx)
            .pane_scale_range(&PaneId::named("volume"))
            .unwrap();
        let last = chart.read(cx).last_bar().unwrap();

        // Lock main pane auto-scale so the spiked main bar does not refit main;
        // assert subpane upsert only refits its own auto-scaled pane.
        chart.update(cx, |chart, cx| {
            chart
                .try_set_pane_auto_scale(&PaneId::Main, false, cx)
                .unwrap();
        });
        let main_before = chart.read(cx).pane_scale_range(&PaneId::Main).unwrap();
        let spiked = Bar::new(
            last.timestamp,
            last.open,
            last.high + 500.0,
            last.low,
            last.close + 400.0,
            last.volume,
        )
        .unwrap();
        chart.update(cx, |chart, cx| {
            chart.try_upsert_last(spiked, cx).unwrap();
            // Upsert a much higher peak into the auto-scaled volume subpane.
            chart
                .try_upsert_series_last(vol_id, last.timestamp, Some(5_000.0), cx)
                .unwrap();
        });
        let main_after = chart.read(cx).pane_scale_range(&PaneId::Main).unwrap();
        let vol_after = chart
            .read(cx)
            .pane_scale_range(&PaneId::named("volume"))
            .unwrap();
        assert_eq!(
            main_after, main_before,
            "subpane upsert must not refit the main pane"
        );
        assert!(
            vol_after.1 > vol_before.1,
            "subpane upsert should refit its own auto-scaled pane ({vol_after:?} vs {vol_before:?})"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn entity_batch_coalesces_notifications_and_supports_nesting(cx: &mut TestAppContext) {
    use std::cell::Cell;

    use crate::pane::SeriesId;

    let bars = demo_bars();
    let notifies = Rc::new(Cell::new(0usize));
    let notifies_obs = notifies.clone();
    let chart = cx.update(|cx| {
        let chart = cx.new(|cx| {
            let mut chart = KLineChart::new();
            chart.try_set_bars(&bars, 0.07, cx).unwrap();
            chart
        });
        cx.observe(&chart, move |_, _| {
            notifies_obs.set(notifies_obs.get() + 1);
        })
        .detach();
        chart
    });

    cx.update(|cx| {
        notifies.set(0);
        // No-op / error-only batch emits zero notifications.
        chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                let _ = chart.try_set_series_title(SeriesId::new(999), Some("X".to_owned()), cx);
            });
        });
        assert_eq!(notifies.get(), 0);

        // Nested mutating batch coalesces all inner updates into a single notification.
        let last = chart.read(cx).last_bar().unwrap();
        let updated = Bar::new(
            last.timestamp,
            last.open,
            last.high + 1.0,
            last.low,
            last.close + 0.5,
            last.volume + 10.0,
        )
        .unwrap();
        let viewport_hits = Rc::new(Cell::new(0usize));
        let vp_sink = viewport_hits.clone();
        chart.update(cx, |chart, cx| {
            chart.set_on_viewport_change(Some(Rc::new(move |_, _| {
                vp_sink.set(vp_sink.get() + 1);
            })));
            chart.batch(cx, |chart, cx| {
                chart.try_upsert_last(updated, cx).unwrap();
                chart.batch(cx, |chart, cx| {
                    chart.try_set_bar_spacing(8.0, cx).unwrap();
                    assert_eq!(viewport_hits.get(), 0, "listeners must not flush mid-batch");
                    chart.try_set_bar_spacing(9.0, cx).unwrap();
                    chart.set_external_crosshair(Some(bars[1].timestamp), cx);
                });
                // Exiting inner nested batch must not flush or clear dirty flag.
                assert_eq!(chart.batch_depth, 1);
                assert!(chart.batch_dirty);
                assert_eq!(viewport_hits.get(), 0);
                chart.try_autoscale_panes(0.08, cx).unwrap();
                chart.invalidate_primitives(cx);
            });
            assert_eq!(chart.batch_depth, 0);
            assert!(!chart.batch_dirty);
            assert_eq!(viewport_hits.get(), 1, "outer batch flushes listeners once");
        });
    });
    cx.run_until_parked();
    assert_eq!(notifies.get(), 1);
}

#[gpui_kit::test]
fn entity_value_axis_width_hysteresis_and_dirty_check(cx: &mut TestAppContext) {
    let compact: Vec<Bar> = (0..20)
        .map(|i| Bar::new(i * 60, 100.0, 101.0, 99.0, 100.2, 100.0).unwrap())
        .collect();
    let wide: Vec<Bar> = (0..20)
        .map(|i| {
            let p = 12_345_678.5 + i as f64 * 10.0;
            Bar::new(i * 60, p, p + 5.0, p - 5.0, p + 1.0, 100.0).unwrap()
        })
        .collect();

    let harness = open_chart(cx);
    with_window(cx, &harness, |window, cx, chart| {
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&compact, 0.07, cx).unwrap();
        });
        window.render_frame(cx);
        let (compact_w, sig_before) = {
            let state = chart.read(cx).state.borrow();
            (state.value_axis_width, state.axis_width_sig)
        };
        assert!(sig_before.is_some());

        // Same-magnitude tail update and pointer move keep axis_width_sig identical.
        let last = chart.read(cx).last_bar().unwrap();
        chart.update(cx, |chart, cx| {
            chart
                .try_upsert_last(
                    Bar::new(last.timestamp, 100.0, 101.0, 99.0, 100.88, 100.0).unwrap(),
                    cx,
                )
                .unwrap();
        });
        window.pointer_move(point(px(300.0), px(200.0)), None, cx);
        window.render_frame(cx);
        assert_eq!(chart.read(cx).state.borrow().axis_width_sig, sig_before);
        assert_eq!(chart.read(cx).state.borrow().value_axis_width, compact_w);

        // Wide dataset resets signature and expands width immediately.
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&wide, 0.07, cx).unwrap();
        });
        window.render_frame(cx);
        let wide_w = chart.read(cx).state.borrow().value_axis_width;
        assert!(
            wide_w > compact_w,
            "expected expansion: {wide_w} > {compact_w}"
        );

        // Small manual shrink (1 step = 8px) must hold steady due to 16px hysteresis.
        chart.update(cx, |chart, cx| {
            chart.state.borrow_mut().value_axis_width = compact_w + 8.0;
            chart.state.borrow_mut().axis_width_sig = Some(0); // force re-measure with had_prev=true
            // Keep compact dataset so measured == compact_w while current == compact_w + 8.0.
            let _ = chart
                .state
                .borrow_mut()
                .model
                .store_mut()
                .try_replace_all(&compact);
            let _ = chart.state.borrow_mut().refit_auto_panes();
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(
            chart.read(cx).state.borrow().value_axis_width,
            compact_w + 8.0,
            "1-step shrink should hold steady under 16px hysteresis"
        );

        // Full try_set_bars reset clears axis_width_sig so width compacts cleanly.
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&compact, 0.07, cx).unwrap();
        });
        window.render_frame(cx);
        assert_eq!(chart.read(cx).state.borrow().value_axis_width, compact_w);
    });
}

#[gpui_kit::test]
fn entity_text_shape_cache_two_generation_keeps_hot_entries(cx: &mut TestAppContext) {
    use crate::render::TextShapeCache;
    use gpui_kit::{FontWeight, hsla};

    struct Dummy;
    impl Render for Dummy {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    let handle = cx.open_window(size(px(200.0), px(100.0)), |_, _| Dummy);
    let win: gpui_kit::AnyWindowHandle = handle.into();
    win.update(cx, |_, window, _cx| {
        let mut cache = TextShapeCache::new();
        let color = hsla(0.0, 0.0, 1.0, 1.0);
        let weight = FontWeight::NORMAL;
        let _ = cache.shape(window, "HOT", 12.0, color, weight, ".SystemUIFont", true);
        // Distinct tabular_nums flag creates a separate cache entry.
        let _ = cache.shape(window, "HOT", 12.0, color, weight, ".SystemUIFont", false);
        assert_eq!(cache.len(), 2);
        assert!(cache.contains_in_current("HOT", 12.0, color, weight, ".SystemUIFont", true));
        assert!(cache.contains_in_current("HOT", 12.0, color, weight, ".SystemUIFont", false));
        // Push 600 cold labels -> rotates "HOT" into `previous`.
        for i in 0..600 {
            let s = format!("cold-a-{i}");
            let _ = cache.shape(window, &s, 12.0, color, weight, ".SystemUIFont", true);
        }
        assert!(cache.len() <= 1024);
        assert!(!cache.contains_in_current("HOT", 12.0, color, weight, ".SystemUIFont", true));
        // Touching "HOT" promotes it back into `current`!
        let _ = cache.shape(window, "HOT", 12.0, color, weight, ".SystemUIFont", true);
        assert!(cache.contains_in_current("HOT", 12.0, color, weight, ".SystemUIFont", true));
        assert!(!cache.contains_in_current("HOT", 12.0, color, weight, ".SystemUIFont", false));
        // Push 350 more cold labels (current has 88 + 1 + 350 = 439 < 512) ->
        // "HOT" stays in `current` across 950 cold insertions within the 1024 cap.
        for i in 0..350 {
            let s = format!("cold-b-{i}");
            let _ = cache.shape(window, &s, 12.0, color, weight, ".SystemUIFont", true);
        }
        assert!(cache.len() <= 1024);
        assert!(cache.contains_in_current("HOT", 12.0, color, weight, ".SystemUIFont", true));
    })
    .unwrap();
}

#[gpui_kit::test]
fn entity_key_down_callback_routes_when_focused_and_respects_propagation(cx: &mut TestAppContext) {
    struct KeyHost {
        chart: Entity<KLineChart>,
        parent_keys: Rc<RefCell<Vec<String>>>,
    }
    impl Render for KeyHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let parent_keys = self.parent_keys.clone();
            div()
                .id("key-parent")
                .test_support()
                .size_full()
                .on_key_down(move |ev: &gpui_kit::KeyDownEvent, _, _| {
                    parent_keys.borrow_mut().push(ev.keystroke.key.clone());
                })
                .child(self.chart.clone())
        }
    }

    let bars = vec![
        Bar::new(0, 100.0, 102.0, 99.0, 101.0, 100.0).unwrap(),
        Bar::new(60, 101.0, 103.0, 100.0, 102.0, 120.0).unwrap(),
    ];
    let chart_keys = Rc::new(RefCell::new(Vec::<String>::new()));
    let parent_keys = Rc::new(RefCell::new(Vec::<String>::new()));
    let chart_keys_cb = chart_keys.clone();

    let chart = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        chart.update(cx, |c, cx| {
            c.try_set_bars(&bars, 0.08, cx).unwrap();
            c.set_on_key_down(Some(Rc::new(move |ev| {
                let key = ev.keystroke.key.as_str();
                chart_keys_cb.borrow_mut().push(key.to_owned());
                key == "escape"
            })));
        });
        chart
    });

    let w_chart = chart.clone();
    let w_parent_keys = parent_keys.clone();
    let handle = cx.open_window(size(px(640.0), px(400.0)), move |_, _| KeyHost {
        chart: w_chart,
        parent_keys: w_parent_keys,
    });
    let win: gpui_kit::AnyWindowHandle = handle.into();
    win.update(cx, |_, window, cx| {
        window.render_frame(cx);
        let focus_pt = point(px(200.0), px(150.0));
        window.pointer_down(focus_pt, MouseButton::Left, cx);
        window.pointer_up(focus_pt, MouseButton::Left, cx);
        window.render_frame(cx);

        window.key_down("escape", false, cx);
        assert_eq!(chart_keys.borrow().as_slice(), &["escape"]);
        assert!(
            parent_keys.borrow().is_empty(),
            "handled key returning true must stop propagation to parent"
        );

        window.key_down("a", false, cx);
        assert_eq!(chart_keys.borrow().as_slice(), &["escape", "a"]);
        assert_eq!(
            parent_keys.borrow().as_slice(),
            &["a"],
            "unhandled key returning false must propagate to parent"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn entity_non_hit_testable_primitives_skip_hit_test_and_hidden_crosshair_skips_plot_repaints(
    cx: &mut TestAppContext,
) {
    use crate::options::CrosshairMode;
    use crate::primitive::{Primitive, PrimitiveHit, PrimitiveHitPass, PrimitivePaintContext};
    use std::cell::Cell;

    struct DecorativePrimitive {
        hit_calls: Rc<Cell<usize>>,
    }
    impl Primitive for DecorativePrimitive {
        fn is_hit_testable(&self) -> bool {
            false
        }
        fn paint_plot(
            &self,
            _ctx: &PrimitivePaintContext<'_>,
            _window: &mut Window,
            _cx: &mut gpui_kit::App,
        ) {
        }
        fn hit_test(
            &self,
            _point: Point<Pixels>,
            _pass: PrimitiveHitPass,
            _ctx: &PrimitivePaintContext<'_>,
        ) -> Option<PrimitiveHit> {
            self.hit_calls.set(self.hit_calls.get() + 1);
            Some(PrimitiveHit::new("never", None))
        }
    }

    struct Host {
        chart: Entity<KLineChart>,
    }
    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.chart.clone())
        }
    }

    let bars: Vec<Bar> = (0..60)
        .map(|i| Bar::new(i * 300, 100.0, 102.0, 99.0, 101.0, 50.0).unwrap())
        .collect();
    let hit_calls = Rc::new(Cell::new(0usize));
    let notify_count = Rc::new(Cell::new(0usize));

    let chart = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        let counter = hit_calls.clone();
        chart.update(cx, |c, cx| {
            c.try_set_bars(&bars, 0.08, cx).unwrap();
            c.set_crosshair_mode(CrosshairMode::Hidden, cx);
            c.try_add_primitive(Box::new(DecorativePrimitive { hit_calls: counter }), cx)
                .unwrap();
        });
        chart
    });

    let n_count = notify_count.clone();
    cx.update(|cx| {
        cx.observe(&chart, move |_, _| {
            n_count.set(n_count.get() + 1);
        })
        .detach();
    });

    let w_chart = chart.clone();
    let handle = cx.open_window(size(px(800.0), px(500.0)), move |_, _| Host {
        chart: w_chart,
    });
    let win: gpui_kit::AnyWindowHandle = handle.into();

    win.update(cx, |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    notify_count.set(0);

    // Enter plot once (Arrow -> Crosshair notifies once), then sweep 5 interior
    // positions -> zero additional notifications & zero hit_test calls.
    win.update(cx, |_, window, cx| {
        window.pointer_move(point(px(100.0), px(200.0)), None, cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    notify_count.set(0);

    win.update(cx, |_, window, cx| {
        for x in [120.0_f32, 180.0, 240.0, 300.0, 360.0] {
            window.pointer_move(point(px(x), px(200.0)), None, cx);
        }
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(hit_calls.get(), 0);
    assert_eq!(
        notify_count.get(),
        0,
        "CrosshairMode::Hidden hover inside plot must not repaint"
    );

    // Moving onto the value axis and time axis must still skip DecorativePrimitive::hit_test
    // while updating cursor style and notifying once on the axis transition.
    win.update(cx, |_, window, cx| {
        let axis_x = 790.0_f32;
        window.pointer_move(point(px(axis_x), px(200.0)), None, cx);
        window.render_frame(cx);
        assert_eq!(
            chart.read(cx).state.borrow().cursor_style(),
            CursorStyle::ResizeUpDown
        );
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(hit_calls.get(), 0);
    assert_eq!(notify_count.get(), 1);

    win.update(cx, |_, window, cx| {
        window.pointer_move(point(px(300.0), px(492.0)), None, cx);
        window.render_frame(cx);
    })
    .unwrap();
    assert_eq!(hit_calls.get(), 0);
}

#[gpui_kit::test]
fn entity_time_tick_cache_hits_during_hover_sweep(cx: &mut TestAppContext) {
    struct Host {
        chart: Entity<KLineChart>,
    }
    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.chart.clone())
        }
    }

    let bars: Vec<Bar> = (0..500)
        .map(|i| {
            let c = 100.0 + (i as f64 * 0.1).sin() * 4.0;
            Bar::new(
                1_764_518_400_000 + i * 300_000,
                c,
                c + 0.5,
                c - 0.5,
                c,
                100.0,
            )
            .unwrap()
        })
        .collect();
    let chart = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        chart.update(cx, |c, cx| c.try_set_bars(&bars, 0.08, cx).unwrap());
        chart
    });
    let w_chart = chart.clone();
    let handle = cx.open_window(size(px(900.0), px(520.0)), move |_, _| Host {
        chart: w_chart,
    });
    let win: gpui_kit::AnyWindowHandle = handle.into();
    win.update(cx, |_, window, cx| {
        window.render_frame(cx);
        let (misses_after_init, hits_after_init) =
            chart.read(cx).render_cache.time_tick_cache_stats();
        assert_eq!(misses_after_init, 1);

        for x in [120.0_f32, 200.0, 280.0, 360.0, 440.0] {
            window.pointer_move(point(px(x), px(220.0)), None, cx);
            window.render_frame(cx);
        }
        let (misses_after_hover, hits_after_hover) =
            chart.read(cx).render_cache.time_tick_cache_stats();
        assert_eq!(
            misses_after_hover, 1,
            "hover sweep must not recompute time ticks"
        );
        assert!(
            hits_after_hover >= hits_after_init + 5,
            "expected >= 5 time tick cache hits, got {hits_after_hover}"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
#[ignore = "performance smoke test; run in release with --ignored --nocapture"]
fn entity_multi_pane_10k_bars_hover_and_hit_test_performance(cx: &mut TestAppContext) {
    use crate::primitive::{Primitive, PrimitiveHit, PrimitiveHitPass, PrimitivePaintContext};
    use std::hint::black_box;
    use std::time::Instant;

    struct DummyPrim {
        hit_testable: bool,
    }
    impl Primitive for DummyPrim {
        fn is_hit_testable(&self) -> bool {
            self.hit_testable
        }
        fn paint_plot(
            &self,
            _ctx: &PrimitivePaintContext<'_>,
            _window: &mut Window,
            _cx: &mut gpui_kit::App,
        ) {
        }
        fn hit_test(
            &self,
            _point: Point<Pixels>,
            _pass: PrimitiveHitPass,
            _ctx: &PrimitivePaintContext<'_>,
        ) -> Option<PrimitiveHit> {
            None
        }
    }

    struct Host {
        chart: Entity<KLineChart>,
    }
    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.chart.clone())
        }
    }

    let start = 1_764_518_400_000_i64;
    let bars: Vec<Bar> = (0..10_000)
        .map(|i| {
            let c = 100.0 + (i as f64 * 0.03).sin() * 12.0 + i as f64 * 0.002;
            Bar::new(
                start + i * 300_000,
                c,
                c + 0.8,
                c - 0.8,
                c,
                500.0 + (i % 97) as f64 * 10.0,
            )
            .unwrap()
        })
        .collect();
    let make_series = |offset: f64| {
        let mut s = ValueSeries::new();
        let pts: Vec<(i64, Option<f64>)> = bars
            .iter()
            .map(|b| (b.timestamp, Some(b.close + offset)))
            .collect();
        s.try_replace_all(&pts).unwrap();
        s
    };

    let chart = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        chart.update(cx, |c, cx| {
            c.try_set_bars(&bars, 0.08, cx).unwrap();
            c.try_add_series(make_series(1.5), PaneId::Main, theme_line(0), cx)
                .unwrap();
            c.try_add_series(make_series(-1.5), PaneId::Main, theme_line(1), cx)
                .unwrap();
            c.try_add_series(
                volume_series(&bars),
                PaneId::named("volume"),
                theme_hist(),
                cx,
            )
            .unwrap();
            c.try_add_series(make_series(0.0), PaneId::named("osc"), theme_line(2), cx)
                .unwrap();
            for _ in 0..3 {
                c.try_add_primitive(
                    Box::new(DummyPrim {
                        hit_testable: false,
                    }),
                    cx,
                )
                .unwrap();
            }
            c.try_add_primitive(Box::new(DummyPrim { hit_testable: true }), cx)
                .unwrap();
        });
        chart
    });

    let w_chart = chart.clone();
    let handle = cx.open_window(size(px(1200.0), px(760.0)), move |_, _| Host {
        chart: w_chart,
    });
    let win: gpui_kit::AnyWindowHandle = handle.into();
    win.update(cx, |_, window, cx| {
        window.render_frame(cx);

        let hover_iters = 100usize;
        let t_hover = Instant::now();
        for i in 0..hover_iters {
            let x = 100.0 + ((i * 9) % 900) as f32;
            window.pointer_move(point(px(x), px(250.0)), None, cx);
            window.render_frame(cx);
        }
        let hover_ms = t_hover.elapsed().as_secs_f64() * 1_000.0 / hover_iters as f64;

        let hit_iters = 500usize;
        let mut hits = 0usize;
        let t_hit = Instant::now();
        {
            let c = chart.read(cx);
            let st = c.state.borrow();
            for i in 0..hit_iters {
                let x = 100.0 + ((i * 7) % 900) as f32;
                let y = 100.0 + ((i * 5) % 500) as f32;
                if st.hit_test_primitives(point(px(x), px(y))).is_some() {
                    hits += 1;
                }
            }
        }
        let hit_us = t_hit.elapsed().as_secs_f64() * 1_000_000.0 / hit_iters as f64;
        black_box(hits);
        eprintln!(
            "10k bars 3-pane hover render: {hover_ms:.3} ms/frame; hit_test: {hit_us:.2} us/call"
        );
        assert!(hover_ms < 50.0, "hover frame regressed to {hover_ms:.3} ms");
        assert!(hit_us < 500.0, "hit_test regressed to {hit_us:.2} us");
    })
    .unwrap();
}

#[gpui_kit::gpui::test]
fn entity_value_axis_tags_avoid_last_price_and_sibling_primitives_with_hit_parity(
    cx: &mut TestAppContext,
) {
    use crate::primitive::{
        Primitive, PrimitiveHit, PrimitiveHitPass, PrimitivePaintContext, value_axis_tag_height,
    };
    use gpui_kit::{App, Bounds};

    type PaintedTags = Rc<RefCell<Vec<(&'static str, Bounds<Pixels>)>>>;

    struct TagPrim {
        part: &'static str,
        prices: Vec<f64>,
        hit_testable: bool,
        painted: PaintedTags,
        axis_bounds: Rc<RefCell<Option<Bounds<Pixels>>>>,
        last_price_bounds: Option<Rc<RefCell<Option<Bounds<Pixels>>>>>,
        last_price: f64,
    }

    impl Primitive for TagPrim {
        fn is_hit_testable(&self) -> bool {
            self.hit_testable
        }

        fn collect_value_axis_tags(&self, ctx: &PrimitivePaintContext<'_>, out: &mut Vec<f64>) {
            for &price in &self.prices {
                if let Some(y) = ctx.value_to_y(price) {
                    out.push(y);
                }
            }
        }

        fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, _window: &mut Window, _cx: &mut App) {
            *self.axis_bounds.borrow_mut() = Some(ctx.value_axis_bounds());
            if let Some(ref lp_slot) = self.last_price_bounds
                && let Some(y) = ctx.value_to_y(self.last_price)
            {
                *lp_slot.borrow_mut() = Some(ctx.value_axis_tag_bounds(ctx.snap(y)));
            }
        }

        fn paint_value_axis(
            &self,
            ctx: &PrimitivePaintContext<'_>,
            window: &mut Window,
            cx: &mut App,
        ) {
            for (idx, &price) in self.prices.iter().enumerate() {
                let Some(raw_y) = ctx.value_to_y(price) else {
                    continue;
                };
                let resolved_y = ctx.resolved_value_axis_tag_y(idx).unwrap_or(raw_y);
                let bounds = ctx.paint_value_axis_tag(
                    resolved_y,
                    &ctx.format_value(price),
                    ctx.palette().up_candle,
                    ctx.palette().background,
                    window,
                    cx,
                );
                self.painted.borrow_mut().push((self.part, bounds));
            }
        }

        fn hit_test(
            &self,
            pt: Point<Pixels>,
            pass: PrimitiveHitPass,
            ctx: &PrimitivePaintContext<'_>,
        ) -> Option<PrimitiveHit> {
            if pass != PrimitiveHitPass::ValueAxis {
                return None;
            }
            let x = f32::from(pt.x);
            let y = f32::from(pt.y);
            for (idx, &price) in self.prices.iter().enumerate().rev() {
                let Some(raw_y) = ctx.value_to_y(price) else {
                    continue;
                };
                let resolved_y = ctx.resolved_value_axis_tag_y(idx).unwrap_or(raw_y);
                let b = ctx.value_axis_tag_bounds(resolved_y);
                let x0 = f32::from(b.origin.x);
                let y0 = f32::from(b.origin.y);
                let x1 = x0 + f32::from(b.size.width);
                let y1 = y0 + f32::from(b.size.height);
                if x >= x0 && x <= x1 && y >= y0 && y <= y1 {
                    return Some(PrimitiveHit::new(
                        self.part,
                        Some(CursorStyle::PointingHand),
                    ));
                }
            }
            None
        }
    }

    let bars = demo_bars();
    let last_price = bars.last().unwrap().close;
    let painted = Rc::new(RefCell::new(Vec::new()));
    let axis_bounds = Rc::new(RefCell::new(None));
    let last_price_bounds = Rc::new(RefCell::new(None));

    let (chart, id_b, id_c) = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        let mut id_b = None;
        let mut id_c = None;
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.1, cx).unwrap();
            // Non-hit-testable primitive must still reserve its slot during hit_test!
            chart
                .try_add_primitive(
                    Box::new(TagPrim {
                        part: "deco",
                        prices: vec![last_price],
                        hit_testable: false,
                        painted: painted.clone(),
                        axis_bounds: axis_bounds.clone(),
                        last_price_bounds: Some(last_price_bounds.clone()),
                        last_price,
                    }),
                    cx,
                )
                .unwrap();
            id_b = Some(
                chart
                    .try_add_primitive(
                        Box::new(TagPrim {
                            part: "tag_b",
                            prices: vec![last_price],
                            hit_testable: true,
                            painted: painted.clone(),
                            axis_bounds: axis_bounds.clone(),
                            last_price_bounds: None,
                            last_price,
                        }),
                        cx,
                    )
                    .unwrap(),
            );
            id_c = Some(
                chart
                    .try_add_primitive(
                        Box::new(TagPrim {
                            part: "tag_c",
                            prices: vec![last_price],
                            hit_testable: true,
                            painted: painted.clone(),
                            axis_bounds: axis_bounds.clone(),
                            last_price_bounds: None,
                            last_price,
                        }),
                        cx,
                    )
                    .unwrap(),
            );
        });
        (chart, id_b.unwrap(), id_c.unwrap())
    });

    let window_chart = chart.clone();
    let window = cx.open_window(size(px(800.0), px(600.0)), move |_, _| ChartHost {
        chart: window_chart,
    });
    let harness = Harness { window, chart };
    with_window(cx, &harness, |window, cx, chart| {
        // First render settles layout bounds and dynamic value-axis width.
        window.render_frame(cx);
        painted.borrow_mut().clear();
        window.render_frame(cx);

        let all_painted = painted.borrow();
        assert_eq!(all_painted.len(), 3, "expected 3 painted overlay pills");
        let axis_b = axis_bounds.borrow().expect("axis bounds captured");
        let lp_b = last_price_bounds
            .borrow()
            .expect("last-price bounds captured");
        let axis_top = f32::from(axis_b.origin.y) as f64;
        let axis_bottom = axis_top + f32::from(axis_b.size.height) as f64;
        let lp_top = f32::from(lp_b.origin.y) as f64;
        let lp_bottom = lp_top + f32::from(lp_b.size.height) as f64;
        let badge_h = value_axis_tag_height(chart.read(cx).style().label_font_size);

        // Verify containment inside axis bounds and non-overlap with last_price.
        for (name, b) in all_painted.iter() {
            let top = f32::from(b.origin.y) as f64;
            let bottom = top + f32::from(b.size.height) as f64;
            assert!(
                top >= axis_top - 1e-3 && bottom <= axis_bottom + 1e-3,
                "{name} pill [{top}, {bottom}] escaped axis [{axis_top}, {axis_bottom}]"
            );
            assert!(
                bottom <= lp_top + 1e-3 || top >= lp_bottom - 1e-3,
                "{name} pill [{top}, {bottom}] overlapped last-price [{lp_top}, {lp_bottom}]"
            );
            assert!((bottom - top - badge_h).abs() < 1e-3);
        }

        // Verify pairwise non-overlap across all 3 overlay pills (including decorative one).
        for i in 0..all_painted.len() {
            let t0 = f32::from(all_painted[i].1.origin.y) as f64;
            let b0 = t0 + f32::from(all_painted[i].1.size.height) as f64;
            for j in (i + 1)..all_painted.len() {
                let t1 = f32::from(all_painted[j].1.origin.y) as f64;
                let b1 = t1 + f32::from(all_painted[j].1.size.height) as f64;
                assert!(
                    b0 <= t1 + 1e-3 || b1 <= t0 + 1e-3,
                    "pills {} and {} overlapped: [{t0}, {b0}] vs [{t1}, {b1}]",
                    all_painted[i].0,
                    all_painted[j].0
                );
            }
        }

        // Verify hit-test parity against painted pill centers (non-hit-testable deco stays None).
        let c = chart.read(cx);
        let st = c.state.borrow();
        let center_of = |b: Bounds<Pixels>| {
            point(
                px(f32::from(b.origin.x) + f32::from(b.size.width) * 0.5),
                px(f32::from(b.origin.y) + f32::from(b.size.height) * 0.5),
            )
        };
        assert_eq!(st.hit_test_primitives(center_of(lp_b)), None);
        for (name, b) in all_painted.iter() {
            let hit = st.hit_test_primitives(center_of(*b));
            match *name {
                "deco" => assert_eq!(hit, None, "non-hit-testable pill must return None"),
                "tag_b" => assert_eq!(
                    hit.map(|(id, h)| (id, h.part_id)),
                    Some((id_b, "tag_b".into()))
                ),
                "tag_c" => assert_eq!(
                    hit.map(|(id, h)| (id, h.part_id)),
                    Some((id_c, "tag_c".into()))
                ),
                other => unreachable!("unexpected pill {other}"),
            }
        }
    });
}

#[gpui_kit::gpui::test]
fn entity_hollow_candles_grid_crosshair_last_price_axes_and_visibility_work_end_to_end(
    cx: &mut TestAppContext,
) {
    use crate::primitive::{Primitive, PrimitiveHit, PrimitiveHitPass, PrimitivePaintContext};
    use crate::{ChartStyleOverrides, LinePattern, LineStyle, SeriesStyle};
    use gpui_kit::{App, Bounds};

    struct ProbeTag {
        price: f64,
        painted_y: Rc<RefCell<Option<f64>>>,
    }
    impl Primitive for ProbeTag {
        fn collect_value_axis_tags(&self, ctx: &PrimitivePaintContext<'_>, out: &mut Vec<f64>) {
            if let Some(y) = ctx.value_to_y(self.price) {
                out.push(y);
            }
        }
        fn paint_plot(
            &self,
            _ctx: &PrimitivePaintContext<'_>,
            _window: &mut Window,
            _cx: &mut App,
        ) {
        }
        fn paint_value_axis(
            &self,
            ctx: &PrimitivePaintContext<'_>,
            window: &mut Window,
            cx: &mut App,
        ) {
            if let Some(raw_y) = ctx.value_to_y(self.price) {
                let y = ctx.resolved_value_axis_tag_y(0).unwrap_or(raw_y);
                *self.painted_y.borrow_mut() = Some(y);
                ctx.paint_value_axis_tag(
                    y,
                    "T",
                    ctx.palette().up_candle,
                    ctx.palette().background,
                    window,
                    cx,
                );
            }
        }
        fn hit_test(
            &self,
            _pt: Point<Pixels>,
            _pass: PrimitiveHitPass,
            _ctx: &PrimitivePaintContext<'_>,
        ) -> Option<PrimitiveHit> {
            None
        }
    }

    let bars = demo_bars();
    let last_close = bars.last().unwrap().close;
    let painted_y = Rc::new(RefCell::new(None));

    let (chart, sid, pid) = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        let mut sid = None;
        let mut pid = None;
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.08, cx).unwrap();
            let mut line = ValueSeries::new();
            let pts: Vec<(i64, Option<f64>)> =
                bars.iter().map(|b| (b.timestamp, Some(b.close))).collect();
            line.try_replace_all(&pts).unwrap();
            sid = Some(
                chart
                    .try_add_series(
                        line,
                        PaneId::Main,
                        SeriesStyle::Line(LineStyle::default()),
                        cx,
                    )
                    .unwrap(),
            );
            pid = Some(
                chart
                    .try_add_primitive(
                        Box::new(ProbeTag {
                            price: last_close,
                            painted_y: painted_y.clone(),
                        }),
                        cx,
                    )
                    .unwrap(),
            );
        });
        (chart, sid.unwrap(), pid.unwrap())
    });

    let window_chart = chart.clone();
    let window = cx.open_window(size(px(800.0), px(600.0)), move |_, _| ChartHost {
        chart: window_chart,
    });
    let harness = Harness { window, chart };
    with_window(cx, &harness, |window, cx, chart| {
        window.render_frame(cx);
        let raw_y = chart
            .read(cx)
            .value_to_y(&PaneId::Main, last_close)
            .unwrap();
        let displaced_y = painted_y.borrow().expect("tag painted");
        assert!(
            (displaced_y - raw_y).abs() >= 18.0,
            "expected tag displaced away from visible last-price pill"
        );

        // Hide last-price line/label, enable hollow candles + dashed single-axis crosshair + no grid.
        chart.update(cx, |c, cx| {
            c.try_apply_style_overrides(
                &ChartStyleOverrides {
                    hollow_up_candles: Some(true),
                    up_border: Some(Some(crate::Color::from_rgb_hex(0x00ff88))),
                    show_horizontal_grid: Some(false),
                    show_vertical_grid: Some(false),
                    crosshair_pattern: Some(LinePattern::Dashed {
                        dash: 4.0,
                        gap: 3.0,
                    }),
                    show_crosshair_horizontal: Some(false),
                    show_last_price_line: Some(false),
                    show_last_price_label: Some(false),
                    ..Default::default()
                },
                cx,
            )
            .unwrap();
        });
        window.pointer_move(point(px(300.0), px(250.0)), None, cx);
        window.render_frame(cx);
        let unblocked_y = painted_y.borrow().expect("tag repainted");
        assert!(
            (unblocked_y - raw_y).abs() < 1.0,
            "expected tag back at raw_y {raw_y} when last-price pill is hidden, got {unblocked_y}"
        );

        // Toggle visibility, inverted scale, custom base, zoom, and hidden axes cleanly.
        chart.update(cx, |c, cx| {
            assert!(c.try_set_series_visible(sid, false, cx).unwrap());
            assert_eq!(c.is_series_visible(sid), Some(false));
            assert!(c.try_set_primitive_visible(pid, false, cx).unwrap());
            assert_eq!(c.is_primitive_visible(pid), Some(false));
            assert!(c.try_set_pane_inverted(&PaneId::Main, true, cx).unwrap());
            assert_eq!(c.is_pane_inverted(&PaneId::Main), Some(true));
            c.try_set_pane_scale_base(&PaneId::Main, Some(last_close), cx)
                .unwrap();
            assert_eq!(c.pane_scale_base(&PaneId::Main), Some(last_close));
            assert!(c.try_zoom_by(1.25, Some(350.0), cx).unwrap());
            c.try_apply_style_overrides(
                &ChartStyleOverrides {
                    show_value_axis: Some(false),
                    show_time_axis: Some(false),
                    ..Default::default()
                },
                cx,
            )
            .unwrap();
            let rects: Vec<(PaneId, Bounds<Pixels>)> = c.pane_rects().unwrap();
            assert_eq!(f32::from(rects[0].1.size.width), 800.0);
            assert_eq!(f32::from(rects[0].1.size.height), 600.0);
        });
        window.render_frame(cx);
    });
}

#[gpui_kit::test]
fn entity_live_upsert_keeps_new_kline_highs_inside_visible_pane(cx: &mut TestAppContext) {
    let bars = demo_bars();
    let harness = open_chart(cx);
    with_window(cx, &harness, |window, cx, chart| {
        chart.update(cx, |c, cx| {
            c.try_set_bars(&bars, 0.08, cx).unwrap();
        });
        window.render_frame(cx);

        let pane_rect = chart
            .read(cx)
            .pane_rects()
            .unwrap()
            .into_iter()
            .find(|(id, _)| id.is_main())
            .unwrap()
            .1;
        let pane_top = f32::from(pane_rect.origin.y) as f64;
        let pane_bottom = pane_top + f32::from(pane_rect.size.height) as f64;

        let last = chart.read(cx).last_bar().unwrap();
        let spiked = Bar::new(
            last.timestamp,
            last.open,
            last.high + 500.0,
            last.low,
            last.close + 400.0,
            last.volume,
        )
        .unwrap();
        chart.update(cx, |c, cx| {
            c.try_upsert_last(spiked, cx).unwrap();
        });
        let y_spiked = chart
            .read(cx)
            .value_to_y(&PaneId::Main, spiked.high)
            .unwrap();
        assert!(
            y_spiked >= pane_top && y_spiked <= pane_bottom,
            "spiked high y={y_spiked} escaped [{pane_top}, {pane_bottom}]"
        );

        let appended = Bar::new(
            spiked.timestamp + 60,
            spiked.close,
            spiked.high + 900.0,
            spiked.low,
            spiked.close + 100.0,
            spiked.volume,
        )
        .unwrap();
        chart.update(cx, |c, cx| {
            c.try_append(appended, cx).unwrap();
        });
        let y_appended = chart
            .read(cx)
            .value_to_y(&PaneId::Main, appended.high)
            .unwrap();
        assert!(
            y_appended >= pane_top && y_appended <= pane_bottom,
            "appended high y={y_appended} escaped [{pane_top}, {pane_bottom}]"
        );

        // Manual zoom must remain frozen even on much higher live highs.
        chart.update(cx, |c, cx| {
            c.try_set_pane_auto_scale(&PaneId::Main, false, cx).unwrap();
        });
        let manual_range = chart.read(cx).pane_scale_range(&PaneId::Main).unwrap();
        let higher = Bar::new(
            appended.timestamp,
            appended.open,
            appended.high + 2_000.0,
            appended.low,
            appended.close,
            appended.volume,
        )
        .unwrap();
        chart.update(cx, |c, cx| {
            c.try_upsert_last(higher, cx).unwrap();
        });
        assert_eq!(
            chart.read(cx).pane_scale_range(&PaneId::Main),
            Some(manual_range)
        );
    });
}

#[gpui_kit::test]
fn entity_batch1_step_line_bar_colors_visibility_and_subtitle_clearance(cx: &mut TestAppContext) {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::{App, Bounds};

    use crate::primitive::{last_price_tag_height, value_axis_tag_height};
    use crate::{
        AreaStyle, BarColorOverride, Color, LineStyle, LineStyleOverrides, LineType,
        MainSeriesStyle, Primitive, PrimitiveHit, PrimitiveHitPass, PrimitivePaintContext,
        PrimitiveScope, SeriesAppearance, SeriesStyle,
    };

    struct AnchorProbe {
        price: f64,
        painted_y: Rc<Cell<Option<f64>>>,
        painted_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    }

    impl Primitive for AnchorProbe {
        fn scope(&self) -> PrimitiveScope {
            PrimitiveScope::Pane(PaneId::Main)
        }

        fn paint_plot(
            &self,
            _ctx: &PrimitivePaintContext<'_>,
            _window: &mut Window,
            _cx: &mut App,
        ) {
        }

        fn collect_value_axis_tags(&self, ctx: &PrimitivePaintContext<'_>, out: &mut Vec<f64>) {
            if let Some(y) = ctx.value_to_y(self.price) {
                out.push(y);
            }
        }

        fn paint_value_axis(
            &self,
            ctx: &PrimitivePaintContext<'_>,
            _window: &mut Window,
            _cx: &mut App,
        ) {
            self.painted_y.set(ctx.resolved_value_axis_tag_y(0));
            self.painted_bounds.set(
                ctx.resolved_value_axis_tag_y(0)
                    .map(|y| ctx.value_axis_tag_bounds(y)),
            );
        }

        fn hit_test(
            &self,
            point: Point<Pixels>,
            pass: PrimitiveHitPass,
            ctx: &PrimitivePaintContext<'_>,
        ) -> Option<PrimitiveHit> {
            if pass != PrimitiveHitPass::ValueAxis {
                return None;
            }
            let y = ctx.resolved_value_axis_tag_y(0)?;
            let bounds = ctx.value_axis_tag_bounds(y);
            let px_x = f32::from(point.x);
            let px_y = f32::from(point.y);
            (px_x >= f32::from(bounds.origin.x)
                && px_x <= f32::from(bounds.origin.x + bounds.size.width)
                && px_y >= f32::from(bounds.origin.y)
                && px_y <= f32::from(bounds.origin.y + bounds.size.height))
            .then(|| PrimitiveHit::new("probe", None))
        }
    }

    let bars = demo_bars();
    let last_close = bars.last().unwrap().close;
    let painted_y = Rc::new(Cell::new(None));
    let painted_bounds = Rc::new(Cell::new(None));
    let harness = open_chart(cx);
    with_window(cx, &harness, |window, cx, chart| {
        let mut step_line = ValueSeries::new();
        step_line
            .try_replace_all(
                &bars
                    .iter()
                    .map(|b| (b.timestamp, Some(b.close)))
                    .collect::<Vec<_>>(),
            )
            .unwrap();
        let mut step_area = ValueSeries::new();
        step_area
            .try_replace_all(
                &bars
                    .iter()
                    .map(|b| (b.timestamp, Some(b.close - 1.0)))
                    .collect::<Vec<_>>(),
            )
            .unwrap();
        let mut colors = vec![None; bars.len()];
        colors[bars.len() - 1] = Some(BarColorOverride {
            body: Some(Color::from_rgb_hex(0xf59e0b)),
            wick: Some(Color::from_rgb_hex(0x06b6d4)),
            border: Some(Color::from_rgb_hex(0xffffff)),
        });

        chart.update(cx, |c, cx| {
            c.try_set_bars(&bars, 0.08, cx).unwrap();
            c.try_add_series(
                step_line,
                PaneId::Main,
                SeriesAppearance::ThemeLine {
                    palette_slot: 0,
                    overrides: LineStyleOverrides {
                        line_type: Some(LineType::Step),
                        ..Default::default()
                    },
                },
                cx,
            )
            .unwrap();
            let area = AreaStyle {
                line: LineStyle {
                    line_type: LineType::Step,
                    ..LineStyle::default()
                },
                ..AreaStyle::dark()
            };
            c.try_add_series(step_area, PaneId::Main, SeriesStyle::Area(area), cx)
                .unwrap();
            c.try_set_bar_colors(colors, cx).unwrap();
            c.try_add_primitive(
                Box::new(AnchorProbe {
                    price: last_close,
                    painted_y: painted_y.clone(),
                    painted_bounds: painted_bounds.clone(),
                }),
                cx,
            )
            .unwrap();
            assert!(c.set_last_price_subtitle(Some("04:59".to_owned()), cx));
        });
        window.render_frame(cx);

        let raw_y = chart
            .read(cx)
            .value_to_y(&PaneId::Main, last_close)
            .unwrap();
        let two_line_h = last_price_tag_height(12.0, 11.5, true);
        let tag_h = value_axis_tag_height(12.0);
        let min_gap = two_line_h * 0.5 + tag_h * 0.5 + 1.0;
        let cleared_y = painted_y.get().expect("probe tag painted");
        assert!(
            (cleared_y - raw_y).abs() >= min_gap - 1.5,
            "expected tag {cleared_y} to dodge 2-line last-price pill at {raw_y} by {min_gap}"
        );

        // Paint <-> hit-test parity on the cleared tag slot.
        let b = painted_bounds.get().expect("probe bounds captured");
        let hit_pt = point(
            px(f32::from(b.origin.x) + f32::from(b.size.width) * 0.5),
            px(f32::from(b.origin.y) + f32::from(b.size.height) * 0.5),
        );
        let hit = chart.read(cx).state.borrow().hit_test_primitives(hit_pt);
        assert_eq!(
            hit.map(|(_, h)| h.part_id.into_owned()),
            Some("probe".to_owned())
        );

        // Hiding main series refits autoscale to visible external series and removes
        // the last-price obstacle so the probe returns to the updated raw_y.
        chart.update(cx, |c, cx| {
            c.try_set_main_series_style(MainSeriesStyle::OhlcBar, cx)
                .unwrap();
            assert!(c.set_main_series_visible(false, cx));
        });
        window.render_frame(cx);
        let raw_y_hidden = chart
            .read(cx)
            .value_to_y(&PaneId::Main, last_close)
            .unwrap();
        let unblocked_y = painted_y.get().expect("probe repainted");
        assert!(
            (unblocked_y - raw_y_hidden).abs() < 1.0,
            "expected unblocked tag {unblocked_y} at refitted raw_y {raw_y_hidden}"
        );
    });
}

#[gpui_kit::test]
fn entity_pane_separators_thicker_highlight_and_preserve_sibling_height(cx: &mut TestAppContext) {
    let bars = demo_bars();
    let harness = open_chart(cx);
    with_window(cx, &harness, |window, cx, chart| {
        let vol = PaneId::named("volume");
        let rsi = PaneId::named("rsi");
        let mut s_vol = ValueSeries::non_negative();
        s_vol
            .try_replace_all(
                &bars
                    .iter()
                    .map(|b| (b.timestamp, Some(b.volume)))
                    .collect::<Vec<_>>(),
            )
            .unwrap();
        let mut s_rsi = ValueSeries::new();
        s_rsi
            .try_replace_all(
                &bars
                    .iter()
                    .enumerate()
                    .map(|(i, b)| (b.timestamp, Some(30.0 + (i % 40) as f64)))
                    .collect::<Vec<_>>(),
            )
            .unwrap();

        chart.update(cx, |c, cx| {
            c.try_set_bars(&bars, 0.08, cx).unwrap();
            c.try_add_series(
                s_vol,
                vol.clone(),
                SeriesAppearance::ThemeHistogram {
                    use_candle_colors: true,
                    overrides: Default::default(),
                },
                cx,
            )
            .unwrap();
            c.try_add_series(
                s_rsi,
                rsi.clone(),
                SeriesAppearance::ThemeLine {
                    palette_slot: 0,
                    overrides: Default::default(),
                },
                cx,
            )
            .unwrap();
        });

        let origin = point(px(0.0), px(0.0));
        window.pointer_move(origin + point(px(200.0), px(80.0)), None, cx);
        window.render_frame(cx);

        let rects_before = chart.read(cx).pane_rects().unwrap();
        assert_eq!(rects_before.len(), 3);
        let main_h0 = f32::from(rects_before[0].1.size.height);
        let vol_h0 = f32::from(rects_before[1].1.size.height);
        let rsi_h0 = f32::from(rects_before[2].1.size.height);
        let sep0_y = f32::from(rects_before[0].1.origin.y) + main_h0;
        let sep1_y = f32::from(rects_before[1].1.origin.y) + vol_h0;
        let stack_bot = f32::from(rects_before[2].1.origin.y) + rsi_h0;
        let sf = window.scale_factor().max(1.0);

        let full_width_heights_near = |window: &gpui_kit::Window, target_y: f32| -> Vec<f32> {
            let mut heights = Vec::new();
            for q in window.painted_quads() {
                let qw = q.bounds.size.width.0 / sf;
                let qh = q.bounds.size.height.0 / sf;
                let qy = q.bounds.origin.y.0 / sf;
                let q_mid = qy + qh * 0.5;
                if qw >= 790.0 && qh <= 10.0 && (q_mid - target_y).abs() <= 4.0 {
                    heights.push(qh);
                }
            }
            heights
        };

        // Idle: inter-pane separators render at 3.0px; bottom time-axis divider stays 1.0px.
        let s0_idle = full_width_heights_near(window, sep0_y);
        let s1_idle = full_width_heights_near(window, sep1_y);
        let bot_idle = full_width_heights_near(window, stack_bot);
        assert!(
            s0_idle.iter().any(|&h| (h - 3.0).abs() < 0.25),
            "expected 3.0px sep0, got {s0_idle:?}"
        );
        assert!(
            s1_idle.iter().any(|&h| (h - 3.0).abs() < 0.25),
            "expected 3.0px sep1, got {s1_idle:?}"
        );
        assert!(
            bot_idle.iter().any(|&h| (h - 1.0).abs() < 0.25),
            "expected 1.0px bottom divider, got {bot_idle:?}"
        );

        // Hover at sep1_y + 6.0 (inside 8.0px capture radius): sep1 thickens to 4.0px with highlight.
        let grab = origin + point(px(300.0), px(sep1_y + 6.0));
        window.pointer_move(grab, None, cx);
        window.render_frame(cx);
        let s1_hover = full_width_heights_near(window, sep1_y);
        assert!(
            s1_hover.iter().any(|&h| (h - 4.0).abs() < 0.25),
            "expected 4.0px hovered sep1, got {s1_hover:?}"
        );

        // Drag sep1 upward by 35px from +6.0px offset: RSI grows, Main shrinks, Volume stays fixed.
        let drag_end = origin + point(px(300.0), px(sep1_y + 6.0 - 35.0));
        window.pointer_down(grab, MouseButton::Left, cx);
        window.pointer_move(drag_end, Some(MouseButton::Left), cx);
        window.pointer_up(drag_end, MouseButton::Left, cx);
        window.render_frame(cx);

        let rects_after = chart.read(cx).pane_rects().unwrap();
        let main_h1 = f32::from(rects_after[0].1.size.height);
        let vol_h1 = f32::from(rects_after[1].1.size.height);
        let rsi_h1 = f32::from(rects_after[2].1.size.height);
        assert!(
            (rsi_h1 - (rsi_h0 + 35.0)).abs() < 0.5,
            "expected RSI to grow by 35px: {rsi_h0} -> {rsi_h1}"
        );
        assert!(
            (main_h1 - (main_h0 - 35.0)).abs() < 0.5,
            "expected Main to shrink by 35px: {main_h0} -> {main_h1}"
        );
        assert!(
            (vol_h1 - vol_h0).abs() < 0.01,
            "expected Volume height unchanged: {vol_h0} -> {vol_h1}"
        );
    });
}

#[gpui_kit::test]
fn occluded_sibling_overlay_clears_crosshair_suppresses_hit_and_emits_leave(
    cx: &mut TestAppContext,
) {
    use std::cell::RefCell;
    use std::rc::Rc;

    use crate::callbacks::{PointerAction, PointerEventKind};
    use crate::primitive::{Primitive, PrimitiveHit, PrimitiveHitPass, PrimitivePaintContext};

    struct FullPlotHit;
    impl Primitive for FullPlotHit {
        fn paint_plot(
            &self,
            _ctx: &PrimitivePaintContext<'_>,
            _window: &mut Window,
            _cx: &mut gpui_kit::App,
        ) {
        }
        fn hit_test(
            &self,
            _point: Point<Pixels>,
            pass: PrimitiveHitPass,
            _ctx: &PrimitivePaintContext<'_>,
        ) -> Option<PrimitiveHit> {
            (pass == PrimitiveHitPass::Plot).then(|| PrimitiveHit::new("plot-target", None))
        }
    }

    struct Host {
        chart: Entity<KLineChart>,
    }
    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("occlude-host")
                .test_support()
                .relative()
                .size_full()
                .child(self.chart.clone())
                .child(
                    div()
                        .id("modal-overlay")
                        .occlude()
                        .absolute()
                        .left(px(300.0))
                        .top(px(100.0))
                        .w(px(220.0))
                        .h(px(220.0)),
                )
        }
    }

    let events: Rc<RefCell<Vec<(PointerEventKind, bool)>>> = Rc::new(RefCell::new(Vec::new()));
    let events_cb = events.clone();
    let crosshair_log: Rc<RefCell<Vec<Option<i64>>>> = Rc::new(RefCell::new(Vec::new()));
    let crosshair_cb = crosshair_log.clone();
    let bars: Vec<Bar> = demo_bars().into_iter().take(60).collect();

    let chart = cx.update(|cx| {
        cx.new(|cx| {
            let mut chart = KLineChart::new();
            chart.try_set_bars(&bars, 0.08, cx).unwrap();
            chart.try_add_primitive(Box::new(FullPlotHit), cx).unwrap();
            chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                events_cb.borrow_mut().push((ev.kind, ev.hit.is_some()));
                PointerAction::Propagate
            })));
            chart.set_on_crosshair_change(Some(Rc::new(move |snap| {
                crosshair_cb.borrow_mut().push(snap.map(|(_, ts, _)| ts));
            })));
            chart
        })
    });

    let w_chart = chart.clone();
    let handle = cx.open_window(size(px(800.0), px(500.0)), move |_, _| Host {
        chart: w_chart,
    });
    let win: gpui_kit::AnyWindowHandle = handle.into();
    win.update(cx, |_, window, cx| {
        window.render_frame(cx);

        // 1. Move onto unoccluded chart plot (over stored bars) -> crosshair & primitive hit activate.
        window.pointer_move(point(px(600.0), px(200.0)), None, cx);
        window.render_frame(cx);
        assert!(
            events
                .borrow()
                .iter()
                .any(|&(kind, hit)| kind == PointerEventKind::Move && hit),
            "expected primitive hit on unoccluded move: {:?}",
            events.borrow()
        );
        assert!(
            crosshair_log.borrow().last().copied().flatten().is_some(),
            "expected active crosshair on unoccluded chart"
        );

        // 2. Move onto sibling `.occlude()` overlay -> Leave emitted, crosshair & hit cleared.
        events.borrow_mut().clear();
        window.pointer_move(point(px(360.0), px(200.0)), None, cx);
        window.render_frame(cx);
        let occluded_events = events.borrow().clone();
        assert!(
            occluded_events
                .iter()
                .any(|&(kind, hit)| kind == PointerEventKind::Leave && !hit),
            "expected Leave without hit when entering occluded overlay: {occluded_events:?}"
        );
        assert!(
            !occluded_events
                .iter()
                .any(|&(kind, hit)| kind == PointerEventKind::Move && hit),
            "expected no primitive hit under occluded overlay: {occluded_events:?}"
        );
        assert_eq!(
            crosshair_log.borrow().last().copied().flatten(),
            None,
            "expected crosshair cleared under occluded overlay"
        );

        // 2b. Second move inside the same `.occlude()` overlay must keep crosshair
        //     cleared and emit neither a Move hit nor a duplicate Leave.
        events.borrow_mut().clear();
        window.pointer_move(point(px(400.0), px(220.0)), None, cx);
        window.render_frame(cx);
        let second_occluded = events.borrow().clone();
        assert!(
            second_occluded.is_empty(),
            "expected no bounce events on subsequent occluded moves: {second_occluded:?}"
        );
        assert_eq!(chart.read(cx).state.borrow().pointer.cursor_local, None);
        assert_eq!(chart.read(cx).state.borrow().pointer.hover_cursor, None);
        assert!(!chart.read(cx).state.borrow().pointer.was_inside_bounds);
        assert_eq!(crosshair_log.borrow().last().copied().flatten(), None);

        // 3. Move back to unoccluded chart -> crosshair resumes normally.
        events.borrow_mut().clear();
        window.pointer_move(point(px(580.0), px(200.0)), None, cx);
        window.render_frame(cx);
        assert!(
            events
                .borrow()
                .iter()
                .any(|&(kind, hit)| kind == PointerEventKind::Move && hit),
            "expected primitive hit to resume after leaving occluded overlay"
        );
        assert!(
            crosshair_log.borrow().last().copied().flatten().is_some(),
            "expected crosshair to resume after leaving occluded overlay"
        );

        // 4. Direct on_hover(false) with no drag clears pointer state and emits Leave once.
        events.borrow_mut().clear();
        chart.update(cx, |c, cx| {
            let _ = c.state.borrow_mut().set_temporary_magnet(true);
            c.on_hover(&false, window, cx);
        });
        assert_eq!(
            events.borrow().as_slice(),
            &[(PointerEventKind::Leave, false)]
        );
        {
            let state = chart.read(cx).state.borrow();
            assert!(!state.pointer.was_inside_bounds);
            assert_eq!(state.pointer.cursor_local, None);
            assert_eq!(state.pointer.hover_cursor, None);
            assert!(!state.temporary_magnet_active());
        }
        // Calling on_hover(false) again is a no-op with no duplicate Leave.
        events.borrow_mut().clear();
        chart.update(cx, |c, cx| {
            c.on_hover(&false, window, cx);
        });
        assert!(events.borrow().is_empty());

        // 5. ExternalCapture implicit release via move outside/occluded emits Up then Leave.
        let kinds_log: Rc<RefCell<Vec<PointerEventKind>>> = Rc::new(RefCell::new(Vec::new()));
        let kinds_cb = kinds_log.clone();
        chart.update(cx, |c, _| {
            c.set_on_pointer_event(Some(Rc::new(move |ev| {
                kinds_cb.borrow_mut().push(ev.kind);
                if ev.kind == PointerEventKind::Down {
                    PointerAction::Consume
                } else {
                    PointerAction::Propagate
                }
            })));
        });
        window.pointer_down(point(px(580.0), px(200.0)), MouseButton::Left, cx);
        kinds_log.borrow_mut().clear();
        window.pointer_move(point(px(360.0), px(200.0)), None, cx);
        assert_eq!(
            kinds_log.borrow().as_slice(),
            &[PointerEventKind::Up, PointerEventKind::Leave]
        );
        assert!(chart.read(cx).state.borrow().pointer.drag.is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn incremental_bar_and_series_point_coloring_is_lazy_atomic_and_shifts_on_prepend(
    cx: &mut TestAppContext,
) {
    use crate::style::{BarColorOverride, Color};

    let bars: Vec<Bar> = demo_bars().into_iter().take(10).collect();
    let chart = cx.update(|cx| cx.new(|_| KLineChart::new()));
    let c_yellow = Color::from_rgb_hex(0xffcc00);
    let c_cyan = Color::from_rgb_hex(0x00ccff);

    chart.update(cx, |c, cx| {
        c.try_set_bars(&bars[2..], 0.08, cx).unwrap(); // 8 bars (timestamps bars[2..10])
        assert!(!c.has_bar_colors());

        // Clearing an already-unset index is a no-op and does not allocate/grow bar_colors.
        assert_eq!(c.try_set_bar_color_at(3, None, cx), Ok(false));
        assert!(!c.has_bar_colors());

        // Out-of-bounds fails atomically.
        assert_eq!(
            c.try_set_bar_color_at(8, Some(BarColorOverride::solid(c_yellow)), cx),
            Err(ChartError::IndexOutOfBounds { index: 8, len: 8 })
        );
        assert_eq!(
            c.try_set_bar_colors(vec![Some(BarColorOverride::solid(c_yellow)); 9], cx),
            Err(ChartError::IndexOutOfBounds { index: 9, len: 8 })
        );
        assert!(!c.has_bar_colors());

        // Setting a valid index lazily grows and returns Ok(true); repeating is Ok(false).
        let ov = BarColorOverride::solid(c_yellow);
        assert_eq!(c.try_set_bar_color_at(3, Some(ov), cx), Ok(true));
        assert_eq!(c.try_set_bar_color_at(3, Some(ov), cx), Ok(false));
        assert_eq!(c.bar_color(3), Some(ov));
        assert_eq!(c.bar_color(0), None);

        // Prepending 2 bars shifts the override from index 3 -> 5.
        c.try_prepend_bars(&bars[..2], cx).unwrap();
        assert_eq!(c.bar_color(3), None);
        assert_eq!(c.bar_color(5), Some(ov));

        // Clearing the override returns Ok(true) once, then Ok(false).
        assert_eq!(c.try_set_bar_color_at(5, None, cx), Ok(true));
        assert_eq!(c.try_set_bar_color_at(5, None, cx), Ok(false));

        // External series point colors.
        let mut s = ValueSeries::new();
        let pts: Vec<(i64, Option<f64>)> =
            bars.iter().map(|b| (b.timestamp, Some(b.close))).collect();
        s.try_replace_all(&pts).unwrap();
        let sid = c
            .try_add_series(s, PaneId::named("hist"), theme_hist(), cx)
            .unwrap();

        assert_eq!(
            c.try_set_series_point_color_at(SeriesId::new(999), 0, Some(c_cyan), cx),
            Err(ChartError::SeriesNotFound {
                series_id: SeriesId::new(999)
            })
        );
        assert_eq!(
            c.try_clear_series_point_colors(SeriesId::new(999), cx),
            Err(ChartError::SeriesNotFound {
                series_id: SeriesId::new(999)
            })
        );
        assert_eq!(c.try_set_series_point_color_at(sid, 2, None, cx), Ok(false));
        assert_eq!(c.try_clear_series_point_colors(sid, cx), Ok(false));
        assert_eq!(
            c.try_set_series_point_color_at(sid, 10, Some(c_cyan), cx),
            Err(ChartError::IndexOutOfBounds { index: 10, len: 10 })
        );
        assert_eq!(
            c.try_set_series_point_colors(sid, vec![Some(c_cyan); 11], cx),
            Err(ChartError::IndexOutOfBounds { index: 11, len: 10 })
        );
        assert!(c.state.borrow().external_series[0].point_colors.is_empty());
        assert_eq!(
            c.try_set_series_point_color_at(sid, 4, Some(c_cyan), cx),
            Ok(true)
        );
        assert_eq!(
            c.try_set_series_point_color_at(sid, 4, Some(c_cyan), cx),
            Ok(false)
        );
        assert_eq!(
            c.state.borrow().external_series[0].point_colors.len(),
            5,
            "lazy resize must grow only to index + 1"
        );
        assert_eq!(c.try_clear_series_point_colors(sid, cx), Ok(true));
        assert_eq!(c.try_clear_series_point_colors(sid, cx), Ok(false));

        // Scalar main mode rejects per-bar candle coloring.
        let mut scalar = ValueSeries::new();
        scalar
            .try_replace_all(&[(0, Some(10.0)), (1_000, Some(12.0))])
            .unwrap();
        c.try_set_main_series(scalar, theme_line(0), 0.08, cx)
            .unwrap();
        assert_eq!(
            c.try_set_bar_color_at(0, Some(ov), cx),
            Err(ChartError::MainSeriesRequiresBars)
        );
    });
}

#[gpui_kit::test]
fn symmetric_accessors_clear_bars_pane_padding_and_time_axis_tag_bounds_parity(
    cx: &mut TestAppContext,
) {
    use crate::primitive::{Primitive, PrimitivePaintContext};
    use std::cell::Cell;
    use std::rc::Rc;

    let bars: Vec<Bar> = demo_bars().into_iter().take(20).collect();
    let chart = cx.update(|cx| cx.new(|_| KLineChart::new()));
    let tag_bounds_match = Rc::new(Cell::new(false));
    let tag_flag = tag_bounds_match.clone();

    struct TagProbe {
        matched: Rc<Cell<bool>>,
    }
    impl Primitive for TagProbe {
        fn paint_plot(
            &self,
            _ctx: &PrimitivePaintContext<'_>,
            _window: &mut Window,
            _cx: &mut gpui_kit::App,
        ) {
        }
        fn paint_time_axis(
            &self,
            ctx: &PrimitivePaintContext<'_>,
            window: &mut Window,
            cx: &mut gpui_kit::App,
        ) {
            let label = "2026-01-01 13:05:09.427";
            let expected = ctx.time_axis_tag_bounds(240.0, label);
            let actual = ctx.paint_time_axis_tag(
                240.0,
                label,
                ctx.palette().border,
                ctx.palette().text,
                window,
                cx,
            );
            self.matched.set(expected == actual);
        }
    }

    struct Host {
        chart: Entity<KLineChart>,
    }
    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("sym-host")
                .test_support()
                .size_full()
                .child(self.chart.clone())
        }
    }

    chart.update(cx, |c, cx| {
        assert!(!c.clear_bars(cx));
        assert_eq!(
            c.with_style(|s| s.label_font_size),
            c.style().label_font_size
        );
        assert_eq!(
            c.with_options(|o| o.default_bar_spacing),
            c.options().default_bar_spacing
        );

        c.try_set_bars(&bars, 0.08, cx).unwrap();
        let mut s = ValueSeries::new();
        let pts: Vec<(i64, Option<f64>)> =
            bars.iter().map(|b| (b.timestamp, Some(b.close))).collect();
        s.try_replace_all(&pts).unwrap();
        let sub = PaneId::named("sub");
        let sid = c.try_add_series(s, sub.clone(), theme_line(0), cx).unwrap();
        assert_eq!(c.series_ids(), vec![sid]);
        assert_eq!(c.series_pane(sid), Some(sub.clone()));
        assert!(c.series_style(sid).is_some());
        assert_eq!(c.series_pane(SeriesId::new(999)), None);
        assert_eq!(c.series_style(SeriesId::new(999)), None);

        // try_set_pane_padding validates atomically and updates auto-scaled pane range.
        assert!(
            c.try_set_pane_padding(&PaneId::Main, Some(-0.1), cx)
                .is_err()
        );
        assert!(matches!(
            c.try_set_pane_padding(&PaneId::named("missing"), Some(0.1), cx),
            Err(ChartError::PaneNotFound { .. })
        ));
        let (min0, max0) = c.pane_scale_range(&PaneId::Main).unwrap();
        c.try_set_pane_padding(&PaneId::Main, Some(0.5), cx)
            .unwrap();
        let (min1, max1) = c.pane_scale_range(&PaneId::Main).unwrap();
        assert!(max1 - min1 > max0 - min0);
        c.try_set_pane_padding(&PaneId::Main, None, cx).unwrap();

        c.try_add_primitive(Box::new(TagProbe { matched: tag_flag }), cx)
            .unwrap();
    });

    let w_chart = chart.clone();
    let handle = cx.open_window(size(px(800.0), px(500.0)), move |_, _| Host {
        chart: w_chart,
    });
    let win: gpui_kit::AnyWindowHandle = handle.into();
    win.update(cx, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            tag_bounds_match.get(),
            "paint_time_axis_tag must return bit-for-bit identical bounds to time_axis_tag_bounds"
        );
        chart.update(cx, |c, cx| {
            // clear_bars clears OHLC bars and returns false on repeat.
            assert!(c.clear_bars(cx));
            assert_eq!(c.bar_count(), 0);
            assert!(!c.clear_bars(cx));

            // clear_bars in scalar main mode exits scalar mode cleanly back to empty OHLC mode.
            let mut scalar = ValueSeries::new();
            scalar
                .try_replace_all(&[(0, Some(10.0)), (1_000, Some(12.0))])
                .unwrap();
            c.try_set_main_series(scalar, theme_line(0), 0.08, cx)
                .unwrap();
            assert!(c.is_main_series_scalar());
            assert!(c.clear_bars(cx));
            assert!(!c.is_main_series_scalar());
            assert_eq!(c.bar_count(), 0);
            assert_eq!(c.main_point_count(), 0);
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn entity_multi_value_scales_layout_autofit_projection_and_left_axis_interaction(
    cx: &mut TestAppContext,
) {
    use crate::{
        ChartHitRegion, ChartPointerEvent, PointerAction, Primitive, PrimitivePaintContext,
        PrimitiveScope, ValueFormat, ValueScaleId,
    };

    let harness = open_chart(cx);
    let win: gpui_kit::AnyWindowHandle = harness.window.into();
    let chart = harness.chart.clone();

    let left_bounds_seen: Rc<RefCell<Option<gpui_kit::Bounds<Pixels>>>> =
        Rc::new(RefCell::new(None));
    let left_y_seen: Rc<RefCell<Option<f64>>> = Rc::new(RefCell::new(None));
    let ovr_y_seen: Rc<RefCell<Option<f64>>> = Rc::new(RefCell::new(None));
    type LeftHit = (ChartHitRegion, Option<PaneId>, Option<f64>);
    let left_region_seen: Rc<RefCell<Option<LeftHit>>> = Rc::new(RefCell::new(None));

    struct ScaleProbe {
        left_bounds: Rc<RefCell<Option<gpui_kit::Bounds<Pixels>>>>,
        left_y: Rc<RefCell<Option<f64>>>,
        ovr_y: Rc<RefCell<Option<f64>>>,
    }

    impl Primitive for ScaleProbe {
        fn scope(&self) -> PrimitiveScope {
            PrimitiveScope::Pane(PaneId::Main)
        }

        fn paint_plot(
            &self,
            ctx: &PrimitivePaintContext<'_>,
            _window: &mut Window,
            _cx: &mut gpui_kit::App,
        ) {
            *self.left_bounds.borrow_mut() = ctx.left_value_axis_bounds();
            *self.left_y.borrow_mut() = ctx.value_to_y_on(&ValueScaleId::Left, 5_000.0);
            *self.ovr_y.borrow_mut() = ctx.value_to_y_on(&ValueScaleId::overlay("custom"), 50.0);
        }
    }

    win.update(cx, |_, window, cx| {
        window.render_frame(cx);
        let initial_rect = chart
            .read(cx)
            .pane_rects()
            .unwrap()
            .into_iter()
            .find(|(p, _)| p.is_main())
            .unwrap()
            .1;
        assert_eq!(f32::from(initial_rect.origin.x), 0.0);
        let initial_right_range = chart.read(cx).pane_scale_range(&PaneId::Main).unwrap();

        let bars = demo_bars();
        let mut left_series = ValueSeries::new();
        let left_pts: Vec<(i64, Option<f64>)> = bars
            .iter()
            .enumerate()
            .map(|(i, b)| (b.timestamp, Some(4_000.0 + i as f64 * 20.0)))
            .collect();
        left_series.try_replace_all(&left_pts).unwrap();

        let mut ovr_series = ValueSeries::new();
        let ovr_pts: Vec<(i64, Option<f64>)> = bars
            .iter()
            .enumerate()
            .map(|(i, b)| (b.timestamp, Some(i as f64)))
            .collect();
        ovr_series.try_replace_all(&ovr_pts).unwrap();

        let ovr_id = ValueScaleId::overlay("custom");
        let (left_sid, ovr_sid) = chart.update(cx, |c, cx| {
            // Blank overlay scale id fails atomically.
            let before_count = c.series_count();
            assert_eq!(
                c.try_add_series_on_scale(
                    PaneId::Main,
                    ValueScaleId::overlay("   "),
                    left_series.clone(),
                    theme_line(0),
                    cx
                ),
                Err(ChartError::InvalidScaleId)
            );
            assert_eq!(c.series_count(), before_count);

            // Unregistered scale query returns ValueScaleNotFound.
            assert_eq!(
                c.try_set_pane_scale_mode_for(
                    &PaneId::Main,
                    &ValueScaleId::Left,
                    ValueScaleMode::Logarithmic,
                    cx
                ),
                Err(ChartError::ValueScaleNotFound {
                    pane: PaneId::Main,
                    scale: ValueScaleId::Left,
                })
            );

            let left_sid = c
                .try_add_series_on_scale(
                    PaneId::Main,
                    ValueScaleId::Left,
                    left_series,
                    theme_line(1),
                    cx,
                )
                .unwrap();
            let ovr_sid = c
                .try_add_series_on_scale(
                    PaneId::Main,
                    ovr_id.clone(),
                    ovr_series,
                    theme_line(2),
                    cx,
                )
                .unwrap();
            assert_eq!(c.series_scale(left_sid), Some(ValueScaleId::Left));
            assert_eq!(c.series_scale(ovr_sid), Some(ovr_id.clone()));

            // Independent per-scale configuration does not disturb Right scale.
            c.try_set_pane_scale_mode_for(
                &PaneId::Main,
                &ValueScaleId::Left,
                ValueScaleMode::Logarithmic,
                cx,
            )
            .unwrap();
            c.try_set_pane_scale_inverted_for(&PaneId::Main, &ValueScaleId::Left, true, cx)
                .unwrap();
            c.try_set_pane_value_format_for(
                &PaneId::Main,
                &ValueScaleId::Left,
                Some(ValueFormat::volume()),
                cx,
            )
            .unwrap();
            c.try_set_pane_scale_padding_for(&PaneId::Main, &ovr_id, Some(0.1), cx)
                .unwrap();
            c.try_set_pane_scale_range_for(&PaneId::Main, &ovr_id, 0.0, 100.0, cx)
                .unwrap();

            let left_scale = c
                .pane_scale_for(&PaneId::Main, &ValueScaleId::Left)
                .unwrap();
            assert_eq!(left_scale.mode(), ValueScaleMode::Logarithmic);
            assert!(left_scale.is_inverted());

            let ovr_scale = c.pane_scale_for(&PaneId::Main, &ovr_id).unwrap();
            assert_eq!((ovr_scale.min(), ovr_scale.max()), (0.0, 100.0));

            let region_seen = left_region_seen.clone();
            c.set_on_pointer_event(Some(Rc::new(move |ev: &ChartPointerEvent| {
                *region_seen.borrow_mut() = Some((ev.region, ev.pane.clone(), ev.value));
                PointerAction::Propagate
            })));
            c.try_add_primitive(
                Box::new(ScaleProbe {
                    left_bounds: left_bounds_seen.clone(),
                    left_y: left_y_seen.clone(),
                    ovr_y: ovr_y_seen.clone(),
                }),
                cx,
            )
            .unwrap();
            (left_sid, ovr_sid)
        });

        window.render_frame(cx);
        let dual_rect = chart
            .read(cx)
            .pane_rects()
            .unwrap()
            .into_iter()
            .find(|(p, _)| p.is_main())
            .unwrap()
            .1;
        let left_w = f32::from(dual_rect.origin.x) as f64;
        assert!(
            left_w > 0.0,
            "expected active left axis strip, got {left_w}"
        );
        assert!(
            f32::from(dual_rect.size.width) < f32::from(initial_rect.size.width),
            "plot width should shrink when left axis appears"
        );
        // Right scale range must remain isolated from Left/Overlay series.
        assert_eq!(
            chart.read(cx).pane_scale_range(&PaneId::Main).unwrap(),
            initial_right_range
        );
        let left_axis_bounds = left_bounds_seen.borrow().expect("left axis bounds");
        assert!((f32::from(left_axis_bounds.size.width) as f64 - left_w).abs() < 1e-3);
        let ctx_left_y = left_y_seen.borrow().expect("left value_to_y_on");
        let ctx_ovr_y = ovr_y_seen.borrow().expect("overlay value_to_y_on");
        let chart_left_y = chart
            .read(cx)
            .value_to_y_for(&PaneId::Main, &ValueScaleId::Left, 5_000.0)
            .unwrap();
        let chart_ovr_y = chart
            .read(cx)
            .value_to_y_for(&PaneId::Main, &ovr_id, 50.0)
            .unwrap();
        assert!((ctx_left_y - chart_left_y).abs() < 1e-6);
        assert!((ctx_ovr_y - chart_ovr_y).abs() < 1e-6);
        let roundtrip_ovr = chart
            .read(cx)
            .y_to_value_for(&PaneId::Main, &ovr_id, chart_ovr_y)
            .unwrap();
        assert!((roundtrip_ovr - 50.0).abs() < 1e-6);

        // Hit-test & drag on LeftValueAxis scales Left independently of Right.
        let left_mid_x = (left_w * 0.5) as f32;
        let mid_y = 200.0_f32;
        let before_left = chart
            .read(cx)
            .pane_scale_for(&PaneId::Main, &ValueScaleId::Left)
            .unwrap();
        window.pointer_down(point(px(left_mid_x), px(mid_y)), MouseButton::Left, cx);
        assert_eq!(
            left_region_seen.borrow().as_ref().map(|t| t.0),
            Some(ChartHitRegion::LeftValueAxis)
        );
        window.pointer_move(
            point(px(left_mid_x), px(mid_y + 80.0)),
            Some(MouseButton::Left),
            cx,
        );
        window.pointer_up(
            point(px(left_mid_x), px(mid_y + 80.0)),
            MouseButton::Left,
            cx,
        );
        let after_drag_left = chart
            .read(cx)
            .pane_scale_for(&PaneId::Main, &ValueScaleId::Left)
            .unwrap();
        assert_ne!(
            (before_left.min(), before_left.max()),
            (after_drag_left.min(), after_drag_left.max())
        );
        assert_eq!(
            chart.read(cx).is_pane_auto_scale_enabled(&PaneId::Main),
            Some(true),
            "dragging left axis must not disable right scale auto-fit"
        );

        // Double-click left axis resets Left scale back to auto-scale.
        window.click_with_options(
            "chart-host",
            ClickOptions::new()
                .with_offset(point(px(left_mid_x), px(mid_y)))
                .with_count(2),
            cx,
        );
        let reset_left = chart
            .read(cx)
            .pane_scale_for(&PaneId::Main, &ValueScaleId::Left)
            .unwrap();
        assert!((reset_left.min() - before_left.min()).abs() < 1e-6);
        assert!((reset_left.max() - before_left.max()).abs() < 1e-6);

        // Moving left series to Overlay removes the Left axis strip cleanly.
        chart.update(cx, |c, cx| {
            c.try_set_series_scale(left_sid, ovr_id.clone(), cx)
                .unwrap();
            assert_eq!(c.series_scale(left_sid), Some(ovr_id.clone()));
            assert_eq!(c.series_scale(ovr_sid), Some(ovr_id.clone()));
            assert_eq!(c.pane_scale_for(&PaneId::Main, &ValueScaleId::Left), None);
        });
        window.render_frame(cx);
        let restored_rect = chart
            .read(cx)
            .pane_rects()
            .unwrap()
            .into_iter()
            .find(|(p, _)| p.is_main())
            .unwrap()
            .1;
        assert_eq!(f32::from(restored_rect.origin.x), 0.0);
        assert!(left_bounds_seen.borrow().is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn entity_keyboard_navigation_respects_shift_modifiers_host_callback_and_option(
    cx: &mut TestAppContext,
) {
    use gpui_kit::Modifiers;

    let harness = open_chart(cx);
    let win: gpui_kit::AnyWindowHandle = harness.window.into();
    let chart = harness.chart.clone();
    let viewport_events = Rc::new(RefCell::new(Vec::<(f64, f64)>::new()));
    let vp_cb = viewport_events.clone();
    let consume_escape = Rc::new(RefCell::new(true));
    let host_key_calls = Rc::new(RefCell::new(Vec::<String>::new()));
    let host_calls_cb = host_key_calls.clone();
    let consume_cb = consume_escape.clone();

    win.update(cx, |_, window, cx| {
        window.render_frame(cx);
        chart.update(cx, |c, cx| {
            c.try_set_bar_spacing(10.0, cx).unwrap();
            c.scroll_to_realtime(cx);
            c.set_on_viewport_change(Some(Rc::new(move |s, o| {
                vp_cb.borrow_mut().push((s, o));
            })));
            c.set_on_key_down(Some(Rc::new(move |ev| {
                host_calls_cb.borrow_mut().push(ev.keystroke.key.clone());
                *consume_cb.borrow() && ev.keystroke.key == "left"
            })));
        });
        let send_key =
            |window: &mut Window, key: &str, modifiers: Modifiers, cx: &mut gpui_kit::App| {
                window.dispatch_event(
                    gpui_kit::KeyDownEvent {
                        keystroke: gpui_kit::Keystroke {
                            modifiers,
                            key: key.to_owned(),
                            key_char: None,
                        },
                        is_held: false,
                        prefer_character_input: false,
                    }
                    .to_platform_input(),
                    cx,
                );
                window.render_frame(cx);
            };

        // Focus chart by clicking inside the plot.
        window.pointer_down(point(px(300.0), px(200.0)), MouseButton::Left, cx);
        window.pointer_up(point(px(300.0), px(200.0)), MouseButton::Left, cx);
        window.render_frame(cx);

        let before = chart.read(cx).visible_logical_range().unwrap();
        let before_events = viewport_events.borrow().len();

        // Host callback consumes "left" -> built-in pan must not run.
        send_key(window, "left", Modifiers::default(), cx);
        assert_eq!(chart.read(cx).visible_logical_range().unwrap(), before);
        assert_eq!(
            host_key_calls.borrow().last().map(String::as_str),
            Some("left")
        );

        // Release host capture -> "left" pans left by 5 bars (default).
        *consume_escape.borrow_mut() = false;
        send_key(window, "left", Modifiers::default(), cx);
        let after_left = chart.read(cx).visible_logical_range().unwrap();
        assert!((after_left.1 - (before.1 - 5.0)).abs() < 1e-6);
        assert!(viewport_events.borrow().len() > before_events);

        // Shift+right pans right by exactly 1 bar.
        send_key(
            window,
            "right",
            Modifiers {
                shift: true,
                ..Default::default()
            },
            cx,
        );
        let after_shift_right = chart.read(cx).visible_logical_range().unwrap();
        assert!((after_shift_right.1 - (after_left.1 + 1.0)).abs() < 1e-6);

        // ArrowRight pans right by 5 bars (clamped near realtime).
        send_key(window, "arrowright", Modifiers::default(), cx);
        let after_arrow_right = chart.read(cx).visible_logical_range().unwrap();
        assert!(after_arrow_right.1 > after_shift_right.1);

        // Ctrl/Cmd/Alt modifiers bypass built-in navigation.
        let before_mod = chart.read(cx).visible_logical_range().unwrap();
        send_key(
            window,
            "left",
            Modifiers {
                control: true,
                ..Default::default()
            },
            cx,
        );
        assert_eq!(chart.read(cx).visible_logical_range().unwrap(), before_mod);
        send_key(
            window,
            "left",
            Modifiers {
                platform: true,
                ..Default::default()
            },
            cx,
        );
        assert_eq!(chart.read(cx).visible_logical_range().unwrap(), before_mod);
        send_key(
            window,
            "left",
            Modifiers {
                alt: true,
                ..Default::default()
            },
            cx,
        );
        assert_eq!(chart.read(cx).visible_logical_range().unwrap(), before_mod);

        // "+" zooms in, "-" zooms out.
        let spacing_before = chart.read(cx).visible_logical_range().unwrap();
        let width_before = spacing_before.1 - spacing_before.0;
        send_key(window, "=", Modifiers::default(), cx);
        let after_zoom_in = chart.read(cx).visible_logical_range().unwrap();
        assert!((after_zoom_in.1 - after_zoom_in.0) < width_before);
        send_key(window, "-", Modifiers::default(), cx);
        let after_zoom_out = chart.read(cx).visible_logical_range().unwrap();
        assert!(((after_zoom_out.1 - after_zoom_out.0) - width_before).abs() < 1e-6);

        // "home" scrolls to oldest bar (logical 0 at left edge), "end" returns to realtime.
        send_key(window, "home", Modifiers::default(), cx);
        let at_home = chart.read(cx).visible_logical_range().unwrap();
        assert!(
            at_home.0.abs() < 1e-6,
            "expected bar 0 at left edge, got {at_home:?}"
        );
        send_key(window, "end", Modifiers::default(), cx);
        let at_end = chart.read(cx).visible_logical_range().unwrap();
        assert!((at_end.1 - before.1).abs() < 1e-6);

        // Disabling enable_keyboard_navigation ignores navigation keys.
        chart.update(cx, |c, cx| {
            let opts = c.options().with_enable_keyboard_navigation(false);
            c.try_set_options(opts, cx).unwrap();
        });
        send_key(window, "home", Modifiers::default(), cx);
        let still_end = chart.read(cx).visible_logical_range().unwrap();
        assert!((still_end.1 - at_end.1).abs() < 1e-6);
    })
    .unwrap();
}

#[test]
fn scroll_delta_lines_calibration_clamps_high_line_heights() {
    let (dx, dy) = super::scroll_delta_pixels(ScrollDelta::Lines(point(0.0, 2.0)), px(48.0));
    assert_eq!(dx, 0.0);
    assert_eq!(dy, 40.0);

    let (dx, dy) = super::scroll_delta_pixels(ScrollDelta::Lines(point(0.0, -2.0)), px(10.0));
    assert_eq!(dx, 0.0);
    assert_eq!(dy, -32.0);

    let (dx, dy) = super::scroll_delta_pixels(ScrollDelta::Lines(point(0.0, 100.0)), px(20.0));
    assert_eq!(dx, 0.0);
    assert_eq!(dy, 120.0);

    let (dx, dy) = super::scroll_delta_pixels(ScrollDelta::Lines(point(-100.0, 1.0)), px(f32::NAN));
    assert_eq!(dx, -120.0);
    assert_eq!(dy, 18.0);

    let (dx, dy) = super::scroll_delta_pixels(
        ScrollDelta::Lines(point(f32::NAN, f32::INFINITY)),
        px(f32::INFINITY),
    );
    assert_eq!((dx, dy), (0.0, 0.0));

    let (dx, dy) =
        super::scroll_delta_pixels(ScrollDelta::Pixels(point(px(12.5), px(-7.5))), px(48.0));
    assert_eq!((dx, dy), (12.5, -7.5));

    let (dx, dy) = super::scroll_delta_pixels(
        ScrollDelta::Pixels(point(px(f32::NAN), px(f32::NEG_INFINITY))),
        px(18.0),
    );
    assert_eq!((dx, dy), (0.0, 0.0));
}

#[gpui_kit::test]
fn entity_blank_left_axis_gutter_ignores_pointer_and_scroll(cx: &mut TestAppContext) {
    use crate::ValueScaleId;

    let harness = open_chart(cx);
    let win: gpui_kit::AnyWindowHandle = harness.window.into();
    let chart = harness.chart.clone();

    win.update(cx, |_, window, cx| {
        let bars = demo_bars();
        let mut left_series = ValueSeries::new();
        let left_pts: Vec<(i64, Option<f64>)> = bars
            .iter()
            .enumerate()
            .map(|(i, b)| (b.timestamp, Some(1_000.0 + i as f64 * 10.0)))
            .collect();
        left_series.try_replace_all(&left_pts).unwrap();

        let sub = PaneId::named("sub");
        let mut sub_series = ValueSeries::new();
        let sub_pts: Vec<(i64, Option<f64>)> = bars
            .iter()
            .enumerate()
            .map(|(i, b)| (b.timestamp, Some(50.0 + i as f64 * 0.5)))
            .collect();
        sub_series.try_replace_all(&sub_pts).unwrap();

        chart.update(cx, |c, cx| {
            c.try_add_series_on_scale(
                PaneId::Main,
                ValueScaleId::Left,
                left_series,
                theme_line(0),
                cx,
            )
            .unwrap();
            c.try_add_series(sub_series, sub.clone(), theme_line(1), cx)
                .unwrap();
            c.try_set_bar_spacing(10.0, cx).unwrap();
        });
        window.render_frame(cx);

        let rects = chart.read(cx).pane_rects().unwrap();
        let main_rect = rects.iter().find(|(p, _)| p.is_main()).unwrap().1;
        let sub_rect = rects.iter().find(|(p, _)| *p == sub).unwrap().1;
        let left_w = f32::from(main_rect.origin.x) as f64;
        assert!(left_w > 0.0);

        let gutter_x = left_w * 0.5;
        let gutter_y =
            (f32::from(sub_rect.origin.y) + f32::from(sub_rect.size.height) * 0.5) as f64;
        let before_vp = chart.read(cx).visible_logical_range().unwrap();

        {
            let mut state = chart.read(cx).state.borrow_mut();
            assert!(state.point_in_left_axis_strip((gutter_x, gutter_y)));
            assert_eq!(state.left_axis_pane_at((gutter_x, gutter_y)), None);
            state.pointer.cursor_local = Some((gutter_x, gutter_y));
            assert_eq!(state.cursor_style(), CursorStyle::Arrow);
            assert!(!state.begin_pointer_press((gutter_x, gutter_y), 1, 0.0));
            assert!(state.pointer.drag.is_none());
            assert!(!state.begin_pointer_press((gutter_x, gutter_y), 2, 10.0));
            assert!(!state.scroll_wheel(Some((gutter_x, gutter_y)), 40.0, 40.0));
            assert!(!state.scroll_wheel(Some((gutter_x, gutter_y)), f64::NAN, 10.0));
        }

        assert_eq!(chart.read(cx).visible_logical_range().unwrap(), before_vp);
    })
    .unwrap();
}

#[gpui_kit::test]
fn entity_secondary_scale_auto_reset_and_base_api_symmetry(cx: &mut TestAppContext) {
    use crate::ValueScaleId;

    let harness = open_chart(cx);
    let win: gpui_kit::AnyWindowHandle = harness.window.into();
    let chart = harness.chart.clone();

    win.update(cx, |_, window, cx| {
        let bars = demo_bars();
        let mut left_series = ValueSeries::new();
        let left_pts: Vec<(i64, Option<f64>)> = bars
            .iter()
            .enumerate()
            .map(|(i, b)| (b.timestamp, Some(100.0 + i as f64 * 2.0)))
            .collect();
        left_series.try_replace_all(&left_pts).unwrap();

        let mut ovr_series = ValueSeries::new();
        let ovr_pts: Vec<(i64, Option<f64>)> = bars
            .iter()
            .enumerate()
            .map(|(i, b)| (b.timestamp, Some(200.0 + i as f64 * 5.0)))
            .collect();
        ovr_series.try_replace_all(&ovr_pts).unwrap();

        let ovr = ValueScaleId::overlay("ovr");
        chart.update(cx, |c, cx| {
            assert_eq!(
                c.try_set_pane_auto_scale_for(
                    &PaneId::Main,
                    &ValueScaleId::overlay("  "),
                    true,
                    cx
                ),
                Err(ChartError::InvalidScaleId)
            );
            assert_eq!(
                c.try_reset_pane_scale_for(&PaneId::Main, &ValueScaleId::Left, cx),
                Err(ChartError::ValueScaleNotFound {
                    pane: PaneId::Main,
                    scale: ValueScaleId::Left,
                })
            );
            assert_eq!(
                c.try_set_pane_scale_base_for(&PaneId::Main, &ovr, Some(250.0), cx),
                Err(ChartError::ValueScaleNotFound {
                    pane: PaneId::Main,
                    scale: ovr.clone(),
                })
            );

            c.try_add_series_on_scale(
                PaneId::Main,
                ValueScaleId::Left,
                left_series,
                theme_line(0),
                cx,
            )
            .unwrap();
            c.try_add_series_on_scale(PaneId::Main, ovr.clone(), ovr_series, theme_line(1), cx)
                .unwrap();

            // Lock overlay range, then restore via try_set_pane_auto_scale_for(true).
            c.try_set_pane_scale_range_for(&PaneId::Main, &ovr, 0.0, 10_000.0, cx)
                .unwrap();
            let locked = c.pane_scale_for(&PaneId::Main, &ovr).unwrap();
            assert_eq!((locked.min(), locked.max()), (0.0, 10_000.0));
            c.try_set_pane_auto_scale_for(&PaneId::Main, &ovr, true, cx)
                .unwrap();
            let auto_restored = c.pane_scale_for(&PaneId::Main, &ovr).unwrap();
            assert!(auto_restored.max() < 1_000.0);

            // Lock again and restore via try_reset_pane_scale_for.
            c.try_set_pane_scale_range_for(&PaneId::Main, &ovr, -500.0, 5_000.0, cx)
                .unwrap();
            c.try_reset_pane_scale_for(&PaneId::Main, &ovr, cx).unwrap();
            let reset = c.pane_scale_for(&PaneId::Main, &ovr).unwrap();
            assert!((reset.min() - auto_restored.min()).abs() < 1e-6);
            assert!((reset.max() - auto_restored.max()).abs() < 1e-6);

            // Explicit base override and clear on both Left and Overlay Percentage scales.
            c.try_set_pane_scale_mode_for(
                &PaneId::Main,
                &ValueScaleId::Left,
                ValueScaleMode::Percentage,
                cx,
            )
            .unwrap();
            c.try_set_pane_scale_base_for(&PaneId::Main, &ValueScaleId::Left, Some(150.0), cx)
                .unwrap();
            assert_eq!(
                c.pane_scale_for(&PaneId::Main, &ValueScaleId::Left)
                    .unwrap()
                    .base(),
                150.0
            );
            c.try_set_pane_scale_base_for(&PaneId::Main, &ValueScaleId::Left, None, cx)
                .unwrap();
            assert_eq!(
                c.pane_scale_for(&PaneId::Main, &ValueScaleId::Left)
                    .unwrap()
                    .base(),
                100.0
            );

            c.try_set_pane_scale_mode_for(&PaneId::Main, &ovr, ValueScaleMode::IndexedTo100, cx)
                .unwrap();
            c.try_set_pane_scale_base_for(&PaneId::Main, &ovr, Some(300.0), cx)
                .unwrap();
            assert_eq!(c.pane_scale_for(&PaneId::Main, &ovr).unwrap().base(), 300.0);
            c.try_set_pane_scale_base_for(&PaneId::Main, &ovr, None, cx)
                .unwrap();
            assert_eq!(c.pane_scale_for(&PaneId::Main, &ovr).unwrap().base(), 200.0);
        });
        window.render_frame(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn entity_layout_metrics_and_local_coords_with_nonzero_origin(cx: &mut TestAppContext) {
    use crate::{ChartStyleOverrides, ValueScaleId};

    struct OffsetHost {
        chart: Entity<KLineChart>,
    }
    impl Render for OffsetHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("offset-host")
                .test_support()
                .size_full()
                .pl(px(120.0))
                .pt(px(80.0))
                .child(div().w(px(600.0)).h(px(400.0)).child(self.chart.clone()))
        }
    }

    let bars = demo_bars();
    let chart = cx.update(|cx| cx.new(|_| KLineChart::new()));
    // Before layout, layout_metrics and local coordinate helpers return None.
    cx.update(|cx| {
        let c = chart.read(cx);
        assert!(c.layout_metrics().is_none());
        assert!(c.window_to_local(point(px(150.0), px(120.0))).is_none());
        assert!(c.local_to_window(point(px(30.0), px(40.0))).is_none());
        assert!(c.time_to_local_x(bars[0].timestamp).is_none());
        assert!(c.logical_to_local_x(0.0).is_none());
        assert!(c.local_x_to_logical(10.0).is_none());
        assert!(c.local_x_to_time(10.0).is_none());
        assert!(c.value_to_local_y(&PaneId::Main, 100.0).is_none());
        assert!(c.local_y_to_value(&PaneId::Main, 50.0).is_none());
        assert!(c.pane_at_local_y(50.0).is_none());
    });

    chart.update(cx, |c, cx| {
        c.try_set_bars(&bars, 0.07, cx).unwrap();
    });
    let wc = chart.clone();
    let window = cx.open_window(size(px(900.0), px(700.0)), move |_, _| OffsetHost {
        chart: wc,
    });
    let wh: gpui_kit::AnyWindowHandle = window.into();
    cx.update_window(wh, move |_, window, cx| {
        window.render_frame(cx);
        let c = chart.read(cx);
        let m = c.layout_metrics().expect("layout metrics after prepaint");
        let ox = f32::from(m.container_bounds.origin.x);
        let oy = f32::from(m.container_bounds.origin.y);
        assert!((ox - 120.0).abs() < 1e-3);
        assert!((oy - 80.0).abs() < 1e-3);
        assert!((f32::from(m.container_bounds.size.width) - 600.0).abs() < 1e-3);
        assert!((f32::from(m.container_bounds.size.height) - 400.0).abs() < 1e-3);
        assert!((f32::from(m.plot_bounds.origin.x)).abs() < 1e-3);
        assert!((f32::from(m.plot_bounds.origin.y)).abs() < 1e-3);
        assert!(m.value_axis_bounds.is_some());
        assert!(m.left_value_axis_bounds.is_none());
        assert!(m.time_axis_bounds.is_some());
        assert_eq!(m.pane_rects.len(), 1);
        assert_eq!(m.pane_rect(&PaneId::Main), Some(m.plot_bounds));
        assert_eq!(m.pane_rect(&PaneId::named("missing")), None);

        // Local <-> window round-trip and projection parity.
        let win_pt = point(px(250.0), px(200.0));
        let loc_pt = c.window_to_local(win_pt).unwrap();
        assert!((f32::from(loc_pt.x) - 130.0).abs() < 1e-3);
        assert!((f32::from(loc_pt.y) - 120.0).abs() < 1e-3);
        let round_trip = c.local_to_window(loc_pt).unwrap();
        assert!((f32::from(round_trip.x) - 250.0).abs() < 1e-3);
        assert!((f32::from(round_trip.y) - 200.0).abs() < 1e-3);

        let ts = bars[50].timestamp;
        let wx = c.time_to_x(ts).unwrap();
        let lx = c.time_to_local_x(ts).unwrap();
        assert!(((wx - ox as f64) - lx).abs() < 1e-6);
        assert!(
            ((c.logical_to_x(50.0).unwrap() - ox as f64) - c.logical_to_local_x(50.0).unwrap())
                .abs()
                < 1e-6
        );
        assert!((c.x_to_logical(wx).unwrap() - c.local_x_to_logical(lx).unwrap()).abs() < 1e-6);
        assert_eq!(c.x_to_time(wx), c.local_x_to_time(lx));

        let wy = c.value_to_y(&PaneId::Main, 105.0).unwrap();
        let ly = c.value_to_local_y(&PaneId::Main, 105.0).unwrap();
        assert!(((wy - oy as f64) - ly).abs() < 1e-6);
        assert!(
            (c.y_to_value(&PaneId::Main, wy).unwrap()
                - c.local_y_to_value(&PaneId::Main, ly).unwrap())
            .abs()
                < 1e-6
        );
        assert_eq!(c.pane_at_local_y(ly), Some(PaneId::Main));

        // Add Left scale and subpane "rsi", then reorder "rsi" above Main.
        let left_series = sma2_series(&bars);
        let rsi_series = volume_series(&bars);
        let rsi_id = PaneId::named("rsi");
        chart.update(cx, |c, cx| {
            c.try_add_series_on_scale(
                PaneId::Main,
                ValueScaleId::Left,
                left_series,
                theme_line(0),
                cx,
            )
            .unwrap();
            c.try_add_series(rsi_series, rsi_id.clone(), theme_hist(), cx)
                .unwrap();
        });
        window.render_frame(cx);
        window.render_frame(cx);
        let c = chart.read(cx);
        let m2 = c.layout_metrics().unwrap();
        assert!(m2.left_value_axis_bounds.is_some());
        assert!(f32::from(m2.plot_bounds.origin.x) > 0.0);
        assert_eq!(
            m2.pane_rects
                .iter()
                .map(|(id, _)| id.clone())
                .collect::<Vec<_>>(),
            vec![PaneId::Main, rsi_id.clone()]
        );
        let left_wy = c
            .value_to_y_for(&PaneId::Main, &ValueScaleId::Left, 105.0)
            .unwrap();
        let left_ly = c
            .value_to_local_y_for(&PaneId::Main, &ValueScaleId::Left, 105.0)
            .unwrap();
        assert!(((left_wy - oy as f64) - left_ly).abs() < 1e-6);
        assert!(
            (c.y_to_value_for(&PaneId::Main, &ValueScaleId::Left, left_wy)
                .unwrap()
                - c.local_y_to_value_for(&PaneId::Main, &ValueScaleId::Left, left_ly)
                    .unwrap())
            .abs()
                < 1e-6
        );
        let rsi_rect = m2.pane_rect(&rsi_id).unwrap();
        assert_eq!(
            c.pane_at_local_y((f32::from(rsi_rect.origin.y) + 5.0) as f64),
            Some(rsi_id.clone())
        );

        chart.update(cx, |c, cx| {
            c.try_move_pane(&rsi_id, 0, cx).unwrap();
        });
        window.render_frame(cx);
        let m3 = chart.read(cx).layout_metrics().unwrap();
        assert_eq!(
            m3.pane_rects
                .iter()
                .map(|(id, _)| id.clone())
                .collect::<Vec<_>>(),
            vec![rsi_id, PaneId::Main]
        );

        // Hide value & time axes -> optional axis bounds become None.
        chart.update(cx, |c, cx| {
            c.try_apply_style_overrides(
                &ChartStyleOverrides::default()
                    .with_show_value_axis(false)
                    .with_show_time_axis(false),
                cx,
            )
            .unwrap();
        });
        window.render_frame(cx);
        let m4 = chart.read(cx).layout_metrics().unwrap();
        assert!(m4.value_axis_bounds.is_none());
        assert!(m4.left_value_axis_bounds.is_none());
        assert!(m4.time_axis_bounds.is_none());
        assert!((f32::from(m4.plot_bounds.size.width) - 600.0).abs() < 1e-3);
        assert!((f32::from(m4.plot_bounds.size.height) - 400.0).abs() < 1e-3);
    })
    .unwrap();
}

#[gpui_kit::test]
fn entity_event_emitter_emits_all_events_without_legacy_callbacks_or_reentrancy_panics(
    cx: &mut TestAppContext,
) {
    use crate::{ChartEvent, ChartStyleOverrides};

    let bars = demo_bars();
    let seen = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let seen_cb = seen.clone();
    let reads_ok = Rc::new(RefCell::new(0usize));
    let reads_cb = reads_ok.clone();

    let chart = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        // Subscribe with ZERO legacy callbacks installed!
        cx.subscribe(&chart, move |emitter, event: &ChartEvent, cx| {
            let _ = emitter.read(cx).bar_count();
            let _ = emitter.read(cx).layout_metrics();
            *reads_cb.borrow_mut() += 1;
            let tag = match event {
                ChartEvent::ViewportChanged { .. } => "viewport",
                ChartEvent::CrosshairChanged(Some(_)) => "crosshair_some",
                ChartEvent::CrosshairChanged(None) => "crosshair_none",
                ChartEvent::Clicked(_) => "clicked",
                ChartEvent::DoubleClicked(_) => "double_clicked",
                ChartEvent::ContextMenu(_) => "context_menu",
                ChartEvent::PointerMoved(_) => "pointer_moved",
                ChartEvent::PointerLeft => "pointer_left",
            };
            seen_cb.borrow_mut().push(tag);
        })
        .detach();
        chart
    });

    // Unrelated style change must NOT emit a bogus initial ViewportChanged.
    cx.update(|cx| {
        chart.update(cx, |c, cx| {
            c.try_apply_style_overrides(&ChartStyleOverrides::default().with_show_grid(false), cx)
                .unwrap();
        });
    });
    cx.run_until_parked();
    assert!(
        seen.borrow().is_empty(),
        "got spurious events: {:?}",
        *seen.borrow()
    );

    // Prepaint bounds refit emits ViewportChanged even with no on_viewport_change installed.
    cx.update(|cx| {
        chart.update(cx, |c, cx| {
            c.try_set_bars(&bars, 0.07, cx).unwrap();
            c.fit_content(cx);
        });
    });
    cx.run_until_parked();
    seen.borrow_mut().clear();

    let wc = chart.clone();
    let window = cx.open_window(size(px(800.0), px(600.0)), move |_, _| ChartHost {
        chart: wc,
    });
    let harness = Harness { window, chart };
    with_window(cx, &harness, |window, cx, _chart| {
        window.render_frame(cx);
        window.render_frame(cx);
    });
    cx.run_until_parked();
    assert!(
        seen.borrow().contains(&"viewport"),
        "expected ViewportChanged from prepaint refit, got {:?}",
        *seen.borrow()
    );

    // batch() coalesces multiple viewport changes into a single ViewportChanged.
    seen.borrow_mut().clear();
    with_window(cx, &harness, |_window, cx, chart| {
        chart.update(cx, |c, cx| {
            c.batch(cx, |c, cx| {
                c.try_set_bar_spacing(8.0, cx).unwrap();
                c.try_set_bar_spacing(10.0, cx).unwrap();
                c.try_set_bar_spacing(12.0, cx).unwrap();
            });
        });
    });
    cx.run_until_parked();
    assert_eq!(
        seen.borrow().iter().filter(|&&t| t == "viewport").count(),
        1
    );

    // set_external_crosshair must NOT emit CrosshairChanged.
    seen.borrow_mut().clear();
    with_window(cx, &harness, |window, cx, chart| {
        chart.update(cx, |c, cx| {
            c.set_external_crosshair(Some(bars[20].timestamp), cx);
        });
        window.render_frame(cx);
    });
    cx.run_until_parked();
    assert!(
        !seen.borrow().iter().any(|t| t.starts_with("crosshair")),
        "set_external_crosshair must not emit CrosshairChanged"
    );

    // Local move emits CrosshairChanged(Some); leaving emits PointerLeft ONCE + CrosshairChanged(None).
    let inside = with_window(cx, &harness, |_window, cx, chart| {
        let rects = chart.read(cx).pane_rects().unwrap();
        point(
            rects[0].1.origin.x + px(f32::from(rects[0].1.size.width) * 0.5),
            rects[0].1.origin.y + px(f32::from(rects[0].1.size.height) * 0.5),
        )
    });
    let outside = point(px(1500.0), px(1500.0));
    seen.borrow_mut().clear();
    with_window(cx, &harness, |window, cx, _chart| {
        window.pointer_move(inside, None, cx);
    });
    cx.run_until_parked();
    assert!(
        seen.borrow().contains(&"crosshair_some"),
        "expected CrosshairChanged(Some), got {:?}",
        *seen.borrow()
    );

    seen.borrow_mut().clear();
    with_window(cx, &harness, |window, cx, _chart| {
        window.pointer_move(outside, None, cx);
        window.pointer_move(point(px(1600.0), px(1600.0)), None, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        seen.borrow()
            .iter()
            .filter(|&&t| t == "pointer_left")
            .count(),
        1
    );
    assert!(seen.borrow().contains(&"crosshair_none"));

    // Right-button press emits ContextMenu even without on_context_menu or on_pointer_event.
    seen.borrow_mut().clear();
    with_window(cx, &harness, |window, cx, _chart| {
        window.pointer_down(inside, MouseButton::Right, cx);
        window.pointer_up(inside, MouseButton::Right, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        seen.borrow()
            .iter()
            .filter(|&&t| t == "context_menu")
            .count(),
        1
    );

    // Left single click emits Clicked; double click emits DoubleClicked.
    seen.borrow_mut().clear();
    with_window(cx, &harness, |window, cx, _chart| {
        window.click_with_options(
            "chart-host",
            ClickOptions::new()
                .with_offset(point(px(300.0), px(240.0)))
                .with_count(1),
            cx,
        );
    });
    cx.run_until_parked();
    assert_eq!(seen.borrow().iter().filter(|&&t| t == "clicked").count(), 1);
    assert_eq!(
        seen.borrow()
            .iter()
            .filter(|&&t| t == "double_clicked")
            .count(),
        0
    );

    seen.borrow_mut().clear();
    with_window(cx, &harness, |window, cx, _chart| {
        window.click_with_options(
            "chart-host",
            ClickOptions::new()
                .with_offset(point(px(300.0), px(240.0)))
                .with_count(2),
            cx,
        );
    });
    cx.run_until_parked();
    assert_eq!(
        seen.borrow()
            .iter()
            .filter(|&&t| t == "double_clicked")
            .count(),
        1
    );
    assert!(*reads_ok.borrow() > 0);
}

#[gpui_kit::test]
fn entity_pinned_crosshair_validation_precedence_and_clear(cx: &mut TestAppContext) {
    use crate::runtime::crosshair::resolve_pinned_crosshair;
    use crate::{ChartEvent, CrosshairMode, PinnedCrosshair};

    let harness = open_chart(cx);
    let bars = demo_bars();
    let crosshair_events = Rc::new(RefCell::new(0usize));
    let ce_cb = crosshair_events.clone();
    cx.update(|cx| {
        cx.subscribe(&harness.chart, move |_, ev: &ChartEvent, _| {
            if matches!(ev, ChartEvent::CrosshairChanged(_)) {
                *ce_cb.borrow_mut() += 1;
            }
        })
        .detach();
    });

    with_window(cx, &harness, |window, cx, chart| {
        window.render_frame(cx);

        // Validation errors are atomic and preserve existing pinned state.
        let valid = PinnedCrosshair::new(PaneId::Main, Some(bars[40].timestamp), 105.0);
        chart.update(cx, |c, cx| {
            c.try_set_pinned_crosshair(Some(valid.clone()), cx).unwrap();
            assert_eq!(c.pinned_crosshair(), Some(valid.clone()));

            for bad_val in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                let err = c.try_set_pinned_crosshair(
                    Some(PinnedCrosshair::at_value(PaneId::Main, bad_val)),
                    cx,
                );
                assert!(matches!(
                    err,
                    Err(ChartError::InvalidOption {
                        field: "pinned_crosshair.value",
                        ..
                    })
                ));
                assert_eq!(c.pinned_crosshair(), Some(valid.clone()));
            }
            let err_pane = c.try_set_pinned_crosshair(
                Some(PinnedCrosshair::at_value(PaneId::named("   "), 105.0)),
                cx,
            );
            assert_eq!(err_pane, Err(ChartError::InvalidPaneId));
            assert_eq!(c.pinned_crosshair(), Some(valid.clone()));
        });
        window.render_frame(cx);
        assert_eq!(
            *crosshair_events.borrow(),
            0,
            "pinning must not emit CrosshairChanged"
        );

        // Verify resolve_pinned_crosshair handles full and value-only pins, plus Hidden mode.
        {
            let state = chart.read(cx).state.borrow();
            let (local_px, local_py, plot_w, plot_h) = state.plot_area().unwrap();
            let rects = crate::layout::pane_rects(local_py, plot_h, &state.panes);
            let tproj = state.model.time_projection(local_px, plot_w);

            let full = resolve_pinned_crosshair(
                &valid,
                CrosshairMode::Normal,
                local_px,
                plot_w,
                &state.model,
                tproj.as_ref(),
                &state.panes,
                &rects,
                state.main_series_style,
                state.main_series_visible,
                state.style.label_font_size,
                |_| None,
            )
            .unwrap();
            assert!(full.in_plot_x);
            assert!(full.show_horizontal);
            assert_eq!(full.timestamp, Some(bars[40].timestamp));
            assert_eq!(full.value, Some(105.0));

            let val_only = PinnedCrosshair::at_value(PaneId::Main, 105.0);
            let resolved_vo = resolve_pinned_crosshair(
                &val_only,
                CrosshairMode::Normal,
                local_px,
                plot_w,
                &state.model,
                tproj.as_ref(),
                &state.panes,
                &rects,
                state.main_series_style,
                state.main_series_visible,
                state.style.label_font_size,
                |_| None,
            )
            .unwrap();
            assert!(!resolved_vo.in_plot_x);
            assert!(resolved_vo.show_horizontal);
            assert_eq!(resolved_vo.nearest_index, None);
            assert_eq!(resolved_vo.timestamp, None);
            assert_eq!(resolved_vo.value, Some(105.0));

            assert!(
                resolve_pinned_crosshair(
                    &valid,
                    CrosshairMode::Hidden,
                    local_px,
                    plot_w,
                    &state.model,
                    tproj.as_ref(),
                    &state.panes,
                    &rects,
                    state.main_series_style,
                    state.main_series_visible,
                    state.style.label_font_size,
                    |_| None,
                )
                .is_none()
            );
        }

        // Value-only pin and clearing restore live tracking cleanly.
        chart.update(cx, |c, cx| {
            c.set_external_crosshair(Some(bars[10].timestamp), cx);
            c.try_set_pinned_crosshair(Some(PinnedCrosshair::at_value(PaneId::Main, 105.0)), cx)
                .unwrap();
        });
        let rects = chart.read(cx).pane_rects().unwrap();
        let inside = point(
            rects[0].1.origin.x + px(f32::from(rects[0].1.size.width) * 0.5),
            rects[0].1.origin.y + px(f32::from(rects[0].1.size.height) * 0.5),
        );
        window.pointer_move(inside, None, cx);
        window.render_frame(cx);
        assert_eq!(
            chart.read(cx).pinned_crosshair(),
            Some(PinnedCrosshair::at_value(PaneId::Main, 105.0))
        );

        chart.update(cx, |c, cx| {
            assert!(c.clear_pinned_crosshair(cx));
            assert!(!c.clear_pinned_crosshair(cx));
            assert!(c.pinned_crosshair().is_none());
        });
        window.render_frame(cx);
    });
}

#[gpui_kit::test]
fn entity_pointer_leave_consume_external_double_click_and_subpane_pin(cx: &mut TestAppContext) {
    use crate::runtime::crosshair::resolve_pinned_crosshair;
    use crate::{ChartEvent, CrosshairMode, PinnedCrosshair, PointerAction, PointerEventKind};

    let harness = open_chart(cx);
    let bars = demo_bars();
    let emitted = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let emitted_cb = emitted.clone();
    let intercepted = Rc::new(RefCell::new(Vec::<PointerEventKind>::new()));
    let intercepted_cb = intercepted.clone();
    let intercept_mode = Rc::new(RefCell::new("none"));
    let im_cb = intercept_mode.clone();

    cx.update(|cx| {
        cx.subscribe(&harness.chart, move |_, ev: &ChartEvent, _| {
            let tag = match ev {
                ChartEvent::ViewportChanged { .. } => "viewport",
                ChartEvent::CrosshairChanged(_) => "crosshair",
                ChartEvent::Clicked(_) => "clicked",
                ChartEvent::DoubleClicked(_) => "double_clicked",
                ChartEvent::ContextMenu(_) => "context_menu",
                ChartEvent::PointerMoved(_) => "pointer_moved",
                ChartEvent::PointerLeft => "pointer_left",
            };
            emitted_cb.borrow_mut().push(tag);
        })
        .detach();
        harness.chart.update(cx, |c, _| {
            c.set_on_pointer_event(Some(Rc::new(move |ev| {
                intercepted_cb.borrow_mut().push(ev.kind);
                let mode = *im_cb.borrow();
                match mode {
                    "consume_up" if ev.kind == PointerEventKind::Up => PointerAction::Consume,
                    "consume_right"
                        if ev.kind == PointerEventKind::ContextMenu
                            && ev.button == Some(MouseButton::Right) =>
                    {
                        PointerAction::Consume
                    }
                    "external_capture" if ev.kind == PointerEventKind::Down => {
                        PointerAction::Consume
                    }
                    _ => PointerAction::Propagate,
                }
            })));
        });
    });

    let (inside, outside, outside2) = with_window(cx, &harness, |_window, cx, chart| {
        let rects = chart.read(cx).pane_rects().unwrap();
        let inside = point(
            rects[0].1.origin.x + px(f32::from(rects[0].1.size.width) * 0.5),
            rects[0].1.origin.y + px(f32::from(rects[0].1.size.height) * 0.5),
        );
        (
            inside,
            point(px(1400.0), px(1400.0)),
            point(px(1500.0), px(1500.0)),
        )
    });

    // (a) Normal drag exiting bounds + mouse_up_out emits PointerLeft/Leave exactly once.
    emitted.borrow_mut().clear();
    intercepted.borrow_mut().clear();
    with_window(cx, &harness, |window, cx, _chart| {
        window.pointer_down(inside, MouseButton::Left, cx);
        window.pointer_move(outside, Some(MouseButton::Left), cx);
        window.pointer_up(outside, MouseButton::Left, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        emitted
            .borrow()
            .iter()
            .filter(|&&t| t == "pointer_left")
            .count(),
        1
    );
    assert_eq!(
        intercepted
            .borrow()
            .iter()
            .filter(|&&k| k == PointerEventKind::Leave)
            .count(),
        1
    );

    // (b) Implicit release outside during on_mouse_move emits PointerLeft/Leave exactly once.
    emitted.borrow_mut().clear();
    intercepted.borrow_mut().clear();
    with_window(cx, &harness, |window, cx, _chart| {
        window.pointer_down(inside, MouseButton::Left, cx);
        window.pointer_move(outside, Some(MouseButton::Left), cx);
        window.pointer_move(outside2, None, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        emitted
            .borrow()
            .iter()
            .filter(|&&t| t == "pointer_left")
            .count(),
        1
    );
    assert_eq!(
        intercepted
            .borrow()
            .iter()
            .filter(|&&k| k == PointerEventKind::Leave)
            .count(),
        1
    );

    // (c) ExternalCapture release-out + subsequent hover-leave emits PointerLeft exactly once.
    *intercept_mode.borrow_mut() = "external_capture";
    emitted.borrow_mut().clear();
    intercepted.borrow_mut().clear();
    with_window(cx, &harness, |window, cx, chart| {
        window.pointer_down(inside, MouseButton::Left, cx);
        window.pointer_move(outside, Some(MouseButton::Left), cx);
        window.pointer_up(outside, MouseButton::Left, cx);
        chart.update(cx, |c, cx| {
            c.on_hover(&false, window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(
        emitted
            .borrow()
            .iter()
            .filter(|&&t| t == "pointer_left")
            .count(),
        1
    );
    assert_eq!(
        intercepted
            .borrow()
            .iter()
            .filter(|&&k| k == PointerEventKind::Leave)
            .count(),
        1
    );

    // (d) Clicked / DoubleClicked suppressed when on_pointer_event consumes Up.
    *intercept_mode.borrow_mut() = "consume_up";
    emitted.borrow_mut().clear();
    with_window(cx, &harness, |window, cx, _chart| {
        window.click_with_options(
            "chart-host",
            ClickOptions::new()
                .with_offset(point(px(300.0), px(240.0)))
                .with_count(1),
            cx,
        );
        window.click_with_options(
            "chart-host",
            ClickOptions::new()
                .with_offset(point(px(300.0), px(240.0)))
                .with_count(2),
            cx,
        );
    });
    cx.run_until_parked();
    assert!(!emitted.borrow().contains(&"clicked"));
    assert!(!emitted.borrow().contains(&"double_clicked"));

    // (e) ContextMenu suppressed when on_pointer_event consumes right-button Down.
    *intercept_mode.borrow_mut() = "consume_right";
    emitted.borrow_mut().clear();
    with_window(cx, &harness, |window, cx, _chart| {
        window.pointer_down(inside, MouseButton::Right, cx);
        window.pointer_up(inside, MouseButton::Right, cx);
    });
    cx.run_until_parked();
    assert!(!emitted.borrow().contains(&"context_menu"));

    // (f) ExternalCapture delivers DoubleClick to on_pointer_event on count >= 2 within 3px,
    //     and NOT when dragged > 3px (and never emits observer DoubleClicked).
    *intercept_mode.borrow_mut() = "external_capture";
    emitted.borrow_mut().clear();
    intercepted.borrow_mut().clear();
    with_window(cx, &harness, |window, cx, _chart| {
        window.click_with_options(
            "chart-host",
            ClickOptions::new()
                .with_offset(point(px(300.0), px(240.0)))
                .with_count(2),
            cx,
        );
    });
    cx.run_until_parked();
    assert!(
        intercepted
            .borrow()
            .contains(&PointerEventKind::DoubleClick)
    );
    assert!(!emitted.borrow().contains(&"double_clicked"));

    intercepted.borrow_mut().clear();
    with_window(cx, &harness, |window, cx, _chart| {
        window.dispatch_event(
            gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent {
                button: MouseButton::Left,
                position: inside,
                click_count: 2,
                ..Default::default()
            }),
            cx,
        );
        let dragged = point(inside.x + px(12.0), inside.y);
        window.pointer_move(dragged, Some(MouseButton::Left), cx);
        window.pointer_up(dragged, MouseButton::Left, cx);
    });
    cx.run_until_parked();
    assert!(
        !intercepted
            .borrow()
            .contains(&PointerEventKind::DoubleClick)
    );

    // Re-installing legacy viewport callback inside batch() must not suppress ViewportChanged.
    emitted.borrow_mut().clear();
    with_window(cx, &harness, |_window, cx, chart| {
        chart.update(cx, |c, cx| {
            c.batch(cx, |c, cx| {
                c.try_set_bar_spacing(11.0, cx).unwrap();
                c.set_on_viewport_change(Some(Rc::new(|_, _| {})));
            });
        });
    });
    cx.run_until_parked();
    assert_eq!(
        emitted
            .borrow()
            .iter()
            .filter(|&&t| t == "viewport")
            .count(),
        1
    );

    // (g) resolve_pinned_crosshair on subpane, horizontal-only (ts out of range),
    //     and vertical-only (value out of pane range).
    let sub_id = PaneId::named("vol");
    with_window(cx, &harness, |window, cx, chart| {
        chart.update(cx, |c, cx| {
            c.try_add_series(volume_series(&bars), sub_id.clone(), theme_hist(), cx)
                .unwrap();
        });
        window.render_frame(cx);
        let state = chart.read(cx).state.borrow();
        let (local_px, local_py, plot_w, plot_h) = state.plot_area().unwrap();
        let rects = crate::layout::pane_rects(local_py, plot_h, &state.panes);
        let tproj = state.model.time_projection(local_px, plot_w);
        let sub_slot = state.pane_slot(&sub_id).unwrap();
        let mid_vol = (state.panes[sub_slot].scale.min() + state.panes[sub_slot].scale.max()) * 0.5;

        let sub_pin = PinnedCrosshair::new(sub_id.clone(), Some(bars[40].timestamp), mid_vol);
        let sub_res = resolve_pinned_crosshair(
            &sub_pin,
            CrosshairMode::Normal,
            local_px,
            plot_w,
            &state.model,
            tproj.as_ref(),
            &state.panes,
            &rects,
            state.main_series_style,
            state.main_series_visible,
            state.style.label_font_size,
            |_| None,
        )
        .unwrap();
        assert_eq!(sub_res.pane_index, sub_slot);
        assert!(sub_res.in_plot_x);
        assert!(sub_res.show_horizontal);
        assert_eq!(sub_res.value, Some(mid_vol));

        // Out-of-range timestamp -> horizontal-only.
        let horiz_pin =
            PinnedCrosshair::new(sub_id.clone(), Some(bars[0].timestamp - 99_999), mid_vol);
        let horiz_res = resolve_pinned_crosshair(
            &horiz_pin,
            CrosshairMode::Normal,
            local_px,
            plot_w,
            &state.model,
            tproj.as_ref(),
            &state.panes,
            &rects,
            state.main_series_style,
            state.main_series_visible,
            state.style.label_font_size,
            |_| None,
        )
        .unwrap();
        assert!(!horiz_res.in_plot_x);
        assert!(horiz_res.show_horizontal);

        // Out-of-range value -> vertical-only.
        let vert_pin = PinnedCrosshair::new(sub_id, Some(bars[40].timestamp), 1_000_000_000.0);
        let vert_res = resolve_pinned_crosshair(
            &vert_pin,
            CrosshairMode::Normal,
            local_px,
            plot_w,
            &state.model,
            tproj.as_ref(),
            &state.panes,
            &rects,
            state.main_series_style,
            state.main_series_visible,
            state.style.label_font_size,
            |_| None,
        )
        .unwrap();
        assert!(vert_res.in_plot_x);
        assert!(!vert_res.show_horizontal);
        assert_eq!(vert_res.value, None);
        assert_eq!(vert_res.timestamp, Some(bars[40].timestamp));
    });
}

#[gpui_kit::test]
fn entity_hollow_candlestick_mode_leaves_chart_style_unchanged(cx: &mut TestAppContext) {
    use crate::{LineStyle, MainSeriesAppearance, MainSeriesStyle, SeriesStyle};

    let harness = open_chart(cx);
    let bars = demo_bars();
    with_window(cx, &harness, |window, cx, chart| {
        window.render_frame(cx);
        chart.update(cx, |c, cx| {
            assert!(!c.style().hollow_up_candles);

            c.try_set_main_series_style(MainSeriesAppearance::HollowCandlestick, cx)
                .unwrap();
            assert_eq!(c.main_series_style(), MainSeriesStyle::HollowCandlestick);
            assert!(!c.style().hollow_up_candles);
        });
        window.render_frame(cx);

        chart.update(cx, |c, cx| {
            c.try_set_main_series_style(
                MainSeriesStyle::Scalar(SeriesStyle::Line(LineStyle::default())),
                cx,
            )
            .unwrap();
            assert!(!c.style().hollow_up_candles);

            c.try_set_main_series_style(MainSeriesStyle::HollowCandlestick, cx)
                .unwrap();
            assert_eq!(c.main_series_style(), MainSeriesStyle::HollowCandlestick);
            assert!(!c.style().hollow_up_candles);

            c.try_set_main_series_style(MainSeriesAppearance::Candlestick, cx)
                .unwrap();
            assert_eq!(c.main_series_style(), MainSeriesStyle::Candlestick);
            assert!(!c.style().hollow_up_candles);

            // Pure scalar main series must reject HollowCandlestick.
            let mut scalar = ValueSeries::new();
            let pts: Vec<(i64, Option<f64>)> =
                bars.iter().map(|b| (b.timestamp, Some(b.close))).collect();
            scalar.try_replace_all(&pts).unwrap();
            c.try_set_main_series(scalar, SeriesStyle::Line(LineStyle::default()), 0.05, cx)
                .unwrap();
            assert_eq!(
                c.try_set_main_series_style(MainSeriesAppearance::HollowCandlestick, cx),
                Err(ChartError::MainSeriesRequiresBars)
            );
        });
        window.render_frame(cx);
    });
}

#[gpui_kit::test]
fn entity_pointer_event_local_position_and_value_projections_match_chart_methods(
    cx: &mut TestAppContext,
) {
    use crate::callbacks::{ChartHitRegion, ChartPointerEvent, PointerAction, PointerEventKind};
    use crate::pane::ValueScaleId;

    struct OffsetHost {
        chart: Entity<KLineChart>,
    }
    impl Render for OffsetHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .pl(px(120.0))
                .pt(px(80.0))
                .child(div().w(px(600.0)).h(px(400.0)).child(self.chart.clone()))
        }
    }

    let bars = demo_bars();
    let left_series = sma2_series(&bars);
    let captured = Rc::new(RefCell::new(Vec::<ChartPointerEvent>::new()));
    let captured_cb = captured.clone();

    let chart = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        chart.update(cx, |c, cx| {
            c.try_set_bars(&bars, 0.07, cx).unwrap();
            c.try_add_series_on_scale(
                PaneId::Main,
                ValueScaleId::Left,
                left_series,
                theme_line(0),
                cx,
            )
            .unwrap();
            c.set_on_pointer_event(Some(Rc::new(move |ev: &ChartPointerEvent| {
                captured_cb.borrow_mut().push(ev.clone());
                PointerAction::Propagate
            })));
        });
        chart
    });

    let w_chart = chart.clone();
    let handle = cx.open_window(size(px(900.0), px(700.0)), move |_, _| OffsetHost {
        chart: w_chart,
    });
    let win: gpui_kit::AnyWindowHandle = handle.into();
    win.update(cx, |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);

        let (m, right_wy, right_ly, left_wy, left_ly) = {
            let c = chart.read(cx);
            let m = c.layout_metrics().unwrap();
            let right_wy = c.value_to_y(&PaneId::Main, 105.0).unwrap();
            let right_ly = c.value_to_local_y(&PaneId::Main, 105.0).unwrap();
            let left_wy = c
                .value_to_y_for(&PaneId::Main, &ValueScaleId::Left, 105.0)
                .unwrap();
            let left_ly = c
                .value_to_local_y_for(&PaneId::Main, &ValueScaleId::Left, 105.0)
                .unwrap();
            (m, right_wy, right_ly, left_wy, left_ly)
        };
        let ox = f32::from(m.container_bounds.origin.x);
        let oy = f32::from(m.container_bounds.origin.y);
        assert!((ox - 120.0).abs() < 1e-3);
        assert!((oy - 80.0).abs() < 1e-3);

        // Plot hit uses Right scale.
        let plot_pt = point(
            px(ox + f32::from(m.plot_bounds.origin.x) + 80.0),
            px(oy + f32::from(m.plot_bounds.origin.y) + 80.0),
        );
        window.pointer_move(plot_pt, None, cx);

        // Right ValueAxis hit also uses Right scale.
        let right_axis = m.value_axis_bounds.unwrap();
        let right_axis_pt = point(
            px(ox + f32::from(right_axis.origin.x) + 12.0),
            px(oy + f32::from(right_axis.origin.y) + 80.0),
        );
        window.pointer_move(right_axis_pt, None, cx);

        // LeftValueAxis hit uses Left scale.
        let left_axis = m.left_value_axis_bounds.unwrap();
        let left_axis_pt = point(
            px(ox + f32::from(left_axis.origin.x) + 12.0),
            px(oy + f32::from(left_axis.origin.y) + 80.0),
        );
        window.pointer_move(left_axis_pt, None, cx);

        // TimeAxis hit has no value projection.
        let time_axis = m.time_axis_bounds.unwrap();
        let time_axis_pt = point(
            px(ox + f32::from(time_axis.origin.x) + 80.0),
            px(oy + f32::from(time_axis.origin.y) + 8.0),
        );
        window.pointer_move(time_axis_pt, None, cx);

        let events = captured.borrow();
        let find_move = |region: ChartHitRegion| {
            events
                .iter()
                .find(|ev| ev.kind == PointerEventKind::Move && ev.region == region)
                .expect("expected pointer move event for region")
        };

        let plot_ev = find_move(ChartHitRegion::Plot);
        let plot_lp = plot_ev.local_position.unwrap();
        assert!((f32::from(plot_lp.x) - (f32::from(plot_pt.x) - ox)).abs() < 1e-3);
        assert!((f32::from(plot_lp.y) - (f32::from(plot_pt.y) - oy)).abs() < 1e-3);
        assert!((plot_ev.value_to_y(105.0).unwrap() - right_wy).abs() < 1e-6);
        assert!((plot_ev.value_to_local_y(105.0).unwrap() - right_ly).abs() < 1e-6);
        let dbg = format!("{plot_ev:?}");
        assert!(dbg.contains("local_position"));
        assert!(!dbg.contains("value_projection"));
        assert!(!dbg.contains("container_origin_y"));

        let right_ev = find_move(ChartHitRegion::ValueAxis);
        assert!((right_ev.value_to_y(105.0).unwrap() - right_wy).abs() < 1e-6);
        assert!((right_ev.value_to_local_y(105.0).unwrap() - right_ly).abs() < 1e-6);

        let left_ev = find_move(ChartHitRegion::LeftValueAxis);
        assert!((left_ev.value_to_y(105.0).unwrap() - left_wy).abs() < 1e-6);
        assert!((left_ev.value_to_local_y(105.0).unwrap() - left_ly).abs() < 1e-6);

        let time_ev = find_move(ChartHitRegion::TimeAxis);
        assert!(time_ev.local_position.is_some());
        assert_eq!(time_ev.value_to_y(105.0), None);
        assert_eq!(time_ev.value_to_local_y(105.0), None);
    })
    .unwrap();
}

#[gpui_kit::test]
fn entity_pointer_moved_event_respects_option_intercept_drag_and_reentrancy(
    cx: &mut TestAppContext,
) {
    use crate::callbacks::{ChartEvent, ChartPointerEvent, PointerAction, PointerEventKind};
    use crate::options::ChartOptions;

    let bars = demo_bars();
    let moved_events = Rc::new(RefCell::new(Vec::<ChartPointerEvent>::new()));
    let moved_cb = moved_events.clone();
    let intercept_action = Rc::new(RefCell::new(PointerAction::Propagate));
    let intercept_cb = intercept_action.clone();
    let saw_bar_count = Rc::new(RefCell::new(Vec::<usize>::new()));
    let saw_bar_count_cb = saw_bar_count.clone();

    let harness = open_chart(cx);
    with_window(cx, &harness, |window, cx, chart| {
        chart.update(cx, |c, cx| {
            c.try_set_bars(&bars, 0.07, cx).unwrap();
            let entity = cx.entity();
            cx.subscribe(&entity, move |this, _emitter, ev: &ChartEvent, _cx| {
                if let ChartEvent::PointerMoved(pe) = ev {
                    moved_cb.borrow_mut().push(pe.clone());
                    // Reading chart entity inside subscriber must never panic with RefCell borrow error.
                    saw_bar_count_cb.borrow_mut().push(this.bar_count());
                }
            })
            .detach();
            c.set_on_pointer_event(Some(Rc::new(move |_| *intercept_cb.borrow())));
        });
        window.render_frame(cx);
    });
    cx.run_until_parked();

    // Default emit_pointer_move_events == false -> silent.
    with_window(cx, &harness, |window, cx, _chart| {
        window.pointer_move(point(px(220.0), px(160.0)), None, cx);
    });
    cx.run_until_parked();
    assert!(moved_events.borrow().is_empty());

    // Enable emit_pointer_move_events -> emits populated ChartPointerEvent.
    with_window(cx, &harness, |window, cx, chart| {
        chart.update(cx, |c, cx| {
            c.try_set_options(
                ChartOptions::default().with_emit_pointer_move_events(true),
                cx,
            )
            .unwrap();
        });
        window.pointer_move(point(px(240.0), px(170.0)), None, cx);
    });
    cx.run_until_parked();
    assert_eq!(moved_events.borrow().len(), 1);
    assert_eq!(saw_bar_count.borrow().as_slice(), &[bars.len()]);
    {
        let ev = &moved_events.borrow()[0];
        assert_eq!(ev.kind, PointerEventKind::Move);
        assert!(ev.local_position.is_some());
        assert!(ev.logical_index.is_some());
        assert!(ev.timestamp.is_some());
        assert!(ev.value.is_some());
        assert!(ev.value_to_y(100.0).is_some());
        assert!(ev.value_to_local_y(100.0).is_some());
    }

    // PropagateAndRepaint still emits PointerMoved.
    *intercept_action.borrow_mut() = PointerAction::PropagateAndRepaint;
    with_window(cx, &harness, |window, cx, _chart| {
        window.pointer_move(point(px(250.0), px(170.0)), None, cx);
    });
    cx.run_until_parked();
    assert_eq!(moved_events.borrow().len(), 2);

    // Consume suppresses PointerMoved.
    *intercept_action.borrow_mut() = PointerAction::Consume;
    with_window(cx, &harness, |window, cx, _chart| {
        window.pointer_move(point(px(260.0), px(170.0)), None, cx);
    });
    cx.run_until_parked();
    assert_eq!(moved_events.borrow().len(), 2);

    // ExternalCapture suppresses PointerMoved.
    with_window(cx, &harness, |window, cx, _chart| {
        window.pointer_down(point(px(260.0), px(170.0)), MouseButton::Left, cx);
        window.pointer_move(point(px(280.0), px(170.0)), Some(MouseButton::Left), cx);
        window.pointer_up(point(px(280.0), px(170.0)), MouseButton::Left, cx);
    });
    cx.run_until_parked();
    assert_eq!(moved_events.borrow().len(), 2);

    // Built-in pan drag suppresses PointerMoved.
    *intercept_action.borrow_mut() = PointerAction::Propagate;
    with_window(cx, &harness, |window, cx, _chart| {
        window.pointer_down(point(px(280.0), px(170.0)), MouseButton::Left, cx);
        window.pointer_move(point(px(320.0), px(170.0)), Some(MouseButton::Left), cx);
        window.pointer_up(point(px(320.0), px(170.0)), MouseButton::Left, cx);
    });
    cx.run_until_parked();
    assert_eq!(moved_events.borrow().len(), 2);

    // Outside move suppresses PointerMoved.
    with_window(cx, &harness, |window, cx, _chart| {
        window.pointer_move(point(px(900.0), px(900.0)), None, cx);
    });
    cx.run_until_parked();
    assert_eq!(moved_events.borrow().len(), 2);
}

#[gpui_kit::test]
fn entity_above_crosshair_layer_paint_order_hit_priority_and_context_getters(
    cx: &mut TestAppContext,
) {
    use crate::options::{CrosshairMode, PinnedCrosshair};
    use crate::primitive::{
        Primitive, PrimitiveHit, PrimitiveHitPass, PrimitiveLayer, PrimitivePaintContext,
        PrimitiveScope,
    };

    #[derive(Clone, Default, PartialEq)]
    struct CtxSnap {
        crosshair_pane: Option<PaneId>,
        crosshair_y: Option<f64>,
        crosshair_value: Option<f64>,
        pinned: bool,
        cursor: Option<Point<Pixels>>,
    }

    impl CtxSnap {
        fn capture(ctx: &PrimitivePaintContext<'_>) -> Self {
            Self {
                crosshair_pane: ctx.crosshair_pane().cloned(),
                crosshair_y: ctx.crosshair_y(),
                crosshair_value: ctx.crosshair_value(),
                pinned: ctx.is_crosshair_pinned(),
                cursor: ctx.cursor_position(),
            }
        }
    }

    struct ProbePrim {
        tag: &'static str,
        scope: PrimitiveScope,
        layer: PrimitiveLayer,
        accept_plot: bool,
        accept_axis: bool,
        accept_time: bool,
        order: Rc<RefCell<Vec<&'static str>>>,
        paint_snap: Rc<RefCell<CtxSnap>>,
        hit_snap: Rc<RefCell<CtxSnap>>,
    }

    impl Primitive for ProbePrim {
        fn scope(&self) -> PrimitiveScope {
            self.scope.clone()
        }
        fn layer(&self) -> PrimitiveLayer {
            self.layer
        }
        fn paint_plot(
            &self,
            ctx: &PrimitivePaintContext<'_>,
            _window: &mut Window,
            _cx: &mut gpui_kit::App,
        ) {
            self.order.borrow_mut().push(self.tag);
            *self.paint_snap.borrow_mut() = CtxSnap::capture(ctx);
        }
        fn paint_time_axis(
            &self,
            _ctx: &PrimitivePaintContext<'_>,
            _window: &mut Window,
            _cx: &mut gpui_kit::App,
        ) {
            if self.accept_time {
                self.order.borrow_mut().push("taxis");
            }
        }
        fn hit_test(
            &self,
            _point: Point<Pixels>,
            pass: PrimitiveHitPass,
            ctx: &PrimitivePaintContext<'_>,
        ) -> Option<PrimitiveHit> {
            *self.hit_snap.borrow_mut() = CtxSnap::capture(ctx);
            match pass {
                PrimitiveHitPass::Plot if self.accept_plot => {
                    Some(PrimitiveHit::new(self.tag, None))
                }
                PrimitiveHitPass::ValueAxis if self.accept_axis => {
                    Some(PrimitiveHit::new(self.tag, None))
                }
                PrimitiveHitPass::TimeAxis if self.accept_time => {
                    Some(PrimitiveHit::new(self.tag, None))
                }
                _ => None,
            }
        }
    }

    let bars = demo_bars();
    let sub_id = PaneId::named("sub");
    let order = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let main_paint = Rc::new(RefCell::new(CtxSnap::default()));
    let main_hit = Rc::new(RefCell::new(CtxSnap::default()));
    let sub_paint = Rc::new(RefCell::new(CtxSnap::default()));
    let sub_hit = Rc::new(RefCell::new(CtxSnap::default()));
    let full_paint = Rc::new(RefCell::new(CtxSnap::default()));
    let full_hit = Rc::new(RefCell::new(CtxSnap::default()));

    let harness = open_chart(cx);
    with_window(cx, &harness, |window, cx, chart| {
        let mut p_full_above_xhair = None;
        let mut p_main_above_xhair = None;
        chart.update(cx, |c, cx| {
            c.try_set_bars(&bars, 0.07, cx).unwrap();
            c.try_add_series(volume_series(&bars), sub_id.clone(), theme_hist(), cx)
                .unwrap();
            // AboveSeries primitive that accepts Plot, ValueAxis, and TimeAxis.
            c.try_add_primitive(
                Box::new(ProbePrim {
                    tag: "main-above-series",
                    scope: PrimitiveScope::Pane(PaneId::Main),
                    layer: PrimitiveLayer::AboveSeries,
                    accept_plot: true,
                    accept_axis: true,
                    accept_time: true,
                    order: order.clone(),
                    paint_snap: Rc::new(RefCell::new(CtxSnap::default())),
                    hit_snap: Rc::new(RefCell::new(CtxSnap::default())),
                }),
                cx,
            )
            .unwrap();
            p_main_above_xhair = Some(
                c.try_add_primitive(
                    Box::new(ProbePrim {
                        tag: "main-above-xhair",
                        scope: PrimitiveScope::Pane(PaneId::Main),
                        layer: PrimitiveLayer::AboveCrosshair,
                        accept_plot: true,
                        accept_axis: false,
                        accept_time: false,
                        order: order.clone(),
                        paint_snap: main_paint.clone(),
                        hit_snap: main_hit.clone(),
                    }),
                    cx,
                )
                .unwrap(),
            );
            c.try_add_primitive(
                Box::new(ProbePrim {
                    tag: "sub-above-xhair",
                    scope: PrimitiveScope::Pane(sub_id.clone()),
                    layer: PrimitiveLayer::AboveCrosshair,
                    accept_plot: true,
                    accept_axis: false,
                    accept_time: false,
                    order: order.clone(),
                    paint_snap: sub_paint.clone(),
                    hit_snap: sub_hit.clone(),
                }),
                cx,
            )
            .unwrap();
            p_full_above_xhair = Some(
                c.try_add_primitive(
                    Box::new(ProbePrim {
                        tag: "full-above-xhair",
                        scope: PrimitiveScope::FullStack,
                        layer: PrimitiveLayer::AboveCrosshair,
                        accept_plot: true,
                        accept_axis: false,
                        accept_time: false,
                        order: order.clone(),
                        paint_snap: full_paint.clone(),
                        hit_snap: full_hit.clone(),
                    }),
                    cx,
                )
                .unwrap(),
            );
        });
        window.render_frame(cx);
        order.borrow_mut().clear();
        window.render_frame(cx);

        // 1. Paint order: AboveSeries -> TimeAxis -> Stage 12 AboveCrosshair (Pane -> FullStack).
        assert_eq!(
            *order.borrow(),
            vec![
                "main-above-series",
                "taxis",
                "main-above-xhair",
                "sub-above-xhair",
                "full-above-xhair",
            ]
        );

        let m = chart.read(cx).layout_metrics().unwrap();
        let main_rect = m.pane_rect(&PaneId::Main).unwrap();
        let sub_rect = m.pane_rect(&sub_id).unwrap();
        let right_axis = m.value_axis_bounds.unwrap();
        let main_pt = point(
            px(f32::from(main_rect.origin.x) + 100.0),
            px(f32::from(main_rect.origin.y) + 60.0),
        );
        let sub_pt = point(
            px(f32::from(sub_rect.origin.x) + 100.0),
            px(f32::from(sub_rect.origin.y) + 30.0),
        );
        let axis_pt = point(
            px(f32::from(right_axis.origin.x) + 10.0),
            px(f32::from(main_rect.origin.y) + 60.0),
        );

        // 2. Topmost hit-test priority: FullStack AboveCrosshair beats Main AboveCrosshair,
        //    AboveSeries, and ValueAxis; hiding FullStack lets pane AboveCrosshair win on axis!
        {
            let state = chart.read(cx).state.borrow();
            let (id, hit) = state.hit_test_primitives(main_pt).unwrap();
            assert_eq!(Some(id), p_full_above_xhair);
            assert_eq!(hit.part_id.as_ref(), "full-above-xhair");
            let (id_axis, hit_axis) = state.hit_test_primitives(axis_pt).unwrap();
            assert_eq!(Some(id_axis), p_full_above_xhair);
            assert_eq!(hit_axis.part_id.as_ref(), "full-above-xhair");
        }
        chart.update(cx, |c, cx| {
            c.try_set_primitive_visible(p_full_above_xhair.unwrap(), false, cx)
                .unwrap();
        });
        {
            let state = chart.read(cx).state.borrow();
            let (id_axis, hit_axis) = state.hit_test_primitives(axis_pt).unwrap();
            assert_eq!(Some(id_axis), p_main_above_xhair);
            assert_eq!(hit_axis.part_id.as_ref(), "main-above-xhair");
        }
        chart.update(cx, |c, cx| {
            c.try_set_primitive_visible(p_full_above_xhair.unwrap(), true, cx)
                .unwrap();
        });

        // 3. Live hover on Main pane: zero-lag match between hit_test and paint_plot,
        //    and subpane stays isolated.
        window.pointer_move(main_pt, None, cx);
        window.render_frame(cx);
        let expected_main_val = chart
            .read(cx)
            .y_to_value(&PaneId::Main, f32::from(main_pt.y) as f64)
            .unwrap();
        {
            let mp = main_paint.borrow();
            let sp = sub_paint.borrow();
            let fp = full_paint.borrow();
            let fh = full_hit.borrow();
            assert_eq!(mp.crosshair_pane, Some(PaneId::Main));
            assert!((mp.crosshair_y.unwrap() - f32::from(main_pt.y) as f64).abs() < 1e-4);
            assert!((mp.crosshair_value.unwrap() - expected_main_val).abs() < 1e-6);
            assert!(!mp.pinned);
            assert_eq!(mp.cursor, Some(main_pt));
            // Subpane sees owning pane but None for Y/value.
            assert_eq!(sp.crosshair_pane, Some(PaneId::Main));
            assert_eq!(sp.crosshair_y, None);
            assert_eq!(sp.crosshair_value, None);
            // FullStack sees active pane and matches hit_test with zero lag.
            assert_eq!(fp.crosshair_pane, Some(PaneId::Main));
            assert_eq!(fh.crosshair_pane, fp.crosshair_pane);
            assert!((fh.crosshair_y.unwrap() - fp.crosshair_y.unwrap()).abs() < 1e-6);
            assert_eq!(fh.cursor, Some(main_pt));
        }

        // 4. Live hover on subpane: subpane owns horizontal crosshair, Main is isolated.
        window.pointer_move(sub_pt, None, cx);
        window.render_frame(cx);
        assert_eq!(main_paint.borrow().crosshair_pane, Some(sub_id.clone()));
        assert_eq!(main_paint.borrow().crosshair_y, None);
        assert_eq!(main_paint.borrow().crosshair_value, None);
        assert_eq!(sub_paint.borrow().crosshair_pane, Some(sub_id.clone()));
        assert!(
            (sub_paint.borrow().crosshair_y.unwrap() - f32::from(sub_pt.y) as f64).abs() < 1e-4
        );

        // 5. Pinned crosshair overrides live hover and sets is_crosshair_pinned().
        let pin_y = chart.read(cx).value_to_y(&PaneId::Main, 102.5).unwrap();
        chart.update(cx, |c, cx| {
            c.try_set_pinned_crosshair(
                Some(PinnedCrosshair::new(
                    PaneId::Main,
                    Some(bars[20].timestamp),
                    102.5,
                )),
                cx,
            )
            .unwrap();
        });
        window.render_frame(cx);
        assert!(main_paint.borrow().pinned);
        assert_eq!(main_paint.borrow().crosshair_pane, Some(PaneId::Main));
        assert!((main_paint.borrow().crosshair_y.unwrap() - pin_y).abs() < 1e-6);
        assert_eq!(main_paint.borrow().crosshair_value, Some(102.5));
        assert!(sub_paint.borrow().pinned);
        assert_eq!(sub_paint.borrow().crosshair_y, None);
        {
            let state = chart.read(cx).state.borrow();
            let _ = state.hit_test_primitives(sub_pt);
        }
        assert!(full_hit.borrow().pinned);
        assert_eq!(full_hit.borrow().crosshair_value, Some(102.5));

        // 6. Hidden crosshair clears crosshair getters while preserving cursor_position.
        chart.update(cx, |c, cx| {
            c.set_crosshair_mode(CrosshairMode::Hidden, cx);
        });
        window.render_frame(cx);
        let mp = main_paint.borrow();
        assert_eq!(mp.crosshair_pane, None);
        assert_eq!(mp.crosshair_y, None);
        assert_eq!(mp.crosshair_value, None);
        assert!(!mp.pinned);
        assert_eq!(mp.cursor, Some(sub_pt));
    });
}

#[gpui_kit::test]
fn entity_pane_weight_reports_main_subpane_updates_and_missing(cx: &mut TestAppContext) {
    let harness = open_chart(cx);
    let sub_id = PaneId::named("rsi");
    with_window(cx, &harness, |_window, cx, chart| {
        chart.update(cx, |c, cx| {
            assert_eq!(c.pane_weight(&PaneId::Main), Some(1.0));
            assert_eq!(c.pane_weight(&sub_id), None);
            c.try_ensure_pane(sub_id.clone(), 0.35, cx).unwrap();
            assert_eq!(c.pane_weight(&sub_id), Some(0.35));
            c.try_set_pane_weight(&sub_id, 0.6, cx).unwrap();
            assert_eq!(c.pane_weight(&sub_id), Some(0.6));
            c.try_remove_pane(&sub_id, cx).unwrap();
            assert_eq!(c.pane_weight(&sub_id), None);
            assert_eq!(c.pane_weight(&PaneId::Main), Some(1.0));
        });
    });
}

#[gpui_kit::test]
fn entity_read_only_bar_and_visible_range_queries_cover_all_modes(cx: &mut TestAppContext) {
    use crate::{ChartStyleOverrides, SeriesStyle};

    // 1. Empty / pre-layout chart returns None for all range/bar queries.
    let empty_chart = cx.update(|cx| cx.new(|_| KLineChart::new()));
    cx.update(|cx| {
        let c = empty_chart.read(cx);
        assert_eq!(c.bar_at_timestamp(0), None);
        assert_eq!(c.bar_at_view_index(0), None);
        assert_eq!(c.visible_bar_range(), None);
        assert_eq!(c.visible_value_range(&PaneId::Main), None);
        assert_eq!(c.visible_value_range(&PaneId::named("missing")), None);
    });

    // 2. Populated OHLCV chart with view-time filtering, subpane, hidden main, and manual zoom.
    let bars = demo_bars();
    let harness = open_chart(cx);
    let sub_id = PaneId::named("vol");
    with_window(cx, &harness, |window, cx, chart| {
        // Exact timestamp lookup, miss, and view index match before filtering.
        {
            let c = chart.read(cx);
            assert_eq!(c.bar_at_timestamp(bars[10].timestamp), Some(bars[10]));
            assert_eq!(c.bar_at_timestamp(bars[10].timestamp + 1), None);
            assert_eq!(c.bar_at_view_index(10), Some(bars[10]));
            assert_eq!(c.bar_at_view_index(bars.len()), None);
        }

        // Visible bar range and raw unpadded visible value range vs padded scale range.
        chart.update(cx, |c, cx| {
            c.try_set_bar_spacing(20.0, cx).unwrap();
            c.try_set_right_offset(0.0, cx).unwrap();
        });
        window.render_frame(cx);
        let vis_range = chart.read(cx).visible_bar_range().expect("visible range");
        assert!(!vis_range.is_empty());
        assert!(vis_range.end <= bars.len());
        let expected_lo = bars[vis_range.clone()]
            .iter()
            .map(|b| b.low)
            .fold(f64::INFINITY, f64::min);
        let expected_hi = bars[vis_range.clone()]
            .iter()
            .map(|b| b.high)
            .fold(f64::NEG_INFINITY, f64::max);
        let raw = chart
            .read(cx)
            .visible_value_range(&PaneId::Main)
            .expect("main visible value range");
        assert!((raw.0 - expected_lo).abs() < 1e-9);
        assert!((raw.1 - expected_hi).abs() < 1e-9);
        let scale = chart
            .read(cx)
            .pane_scale_range(&PaneId::Main)
            .expect("main scale range");
        assert!(scale.0 < raw.0);
        assert!(scale.1 > raw.1);
        assert_eq!(
            chart.read(cx).visible_value_range(&PaneId::named("absent")),
            None
        );

        // Manual vertical zoom changes pane_scale_range while visible_value_range stays raw.
        chart.update(cx, |c, cx| {
            c.try_set_pane_range(&PaneId::Main, 50.0, 200.0, cx)
                .unwrap();
        });
        window.render_frame(cx);
        assert_eq!(
            chart.read(cx).pane_scale_range(&PaneId::Main),
            Some((50.0, 200.0))
        );
        assert_eq!(chart.read(cx).visible_value_range(&PaneId::Main), Some(raw));

        // Secondary subpane reports raw series bounds across visible_bar_range.
        chart.update(cx, |c, cx| {
            c.try_add_series(volume_series(&bars), sub_id.clone(), theme_hist(), cx)
                .unwrap();
        });
        window.render_frame(cx);
        let sub_vis_range = chart
            .read(cx)
            .visible_bar_range()
            .expect("subpane visible range");
        let sub_expected_lo = bars[sub_vis_range.clone()]
            .iter()
            .map(|b| b.volume)
            .fold(f64::INFINITY, f64::min);
        let sub_expected_hi = bars[sub_vis_range]
            .iter()
            .map(|b| b.volume)
            .fold(f64::NEG_INFINITY, f64::max);
        let sub_raw = chart
            .read(cx)
            .visible_value_range(&sub_id)
            .expect("subpane visible value range");
        assert!((sub_raw.0 - sub_expected_lo).abs() < 1e-9);
        assert!((sub_raw.1 - sub_expected_hi).abs() < 1e-9);

        // Hiding main series excludes candles from Main visible_value_range.
        chart.update(cx, |c, cx| {
            assert!(c.set_main_series_visible(false, cx));
        });
        window.render_frame(cx);
        assert_eq!(chart.read(cx).visible_value_range(&PaneId::Main), None);

        // Restore main series visibility and verify view-time filter divergence.
        chart.update(cx, |c, cx| {
            c.set_main_series_visible(true, cx);
            c.try_set_view_time_ranges(&[(bars[50].timestamp, bars[60].timestamp)], cx)
                .unwrap();
        });
        window.render_frame(cx);
        {
            let c = chart.read(cx);
            assert_eq!(c.bar_at_timestamp(bars[10].timestamp), Some(bars[10]));
            assert_eq!(c.bar_at_view_index(0), Some(bars[50]));
            assert_eq!(c.bar_at_view_index(10), None);
        }

        // Hiding time axis renders cleanly without error.
        chart.update(cx, |c, cx| {
            c.try_apply_style_overrides(
                &ChartStyleOverrides::default().with_show_time_axis(false),
                cx,
            )
            .unwrap();
        });
        window.render_frame(cx);

        // 3. Pure scalar main mode: bar lookups return None, visible_value_range uses scalar values.
        let mut scalar = ValueSeries::new();
        let pts: Vec<(i64, Option<f64>)> = (0..20)
            .map(|i| (1_000 + i * 10, Some(10.0 + i as f64 * 2.0)))
            .collect();
        scalar.try_replace_all(&pts).unwrap();
        chart.update(cx, |c, cx| {
            c.clear_view_time_ranges(cx);
            c.try_set_main_series(
                scalar,
                SeriesStyle::Line(crate::LineStyle::default()),
                0.07,
                cx,
            )
            .unwrap();
            c.fit_content(cx);
        });
        window.render_frame(cx);
        let c = chart.read(cx);
        assert_eq!(c.bar_at_timestamp(1_000), None);
        assert_eq!(c.bar_at_view_index(0), None);
        let scalar_range = c.visible_bar_range().expect("scalar visible range");
        assert_eq!(scalar_range, 0..20);
        let scalar_vals = c
            .visible_value_range(&PaneId::Main)
            .expect("scalar visible value range");
        assert!((scalar_vals.0 - 10.0).abs() < 1e-9);
        assert!((scalar_vals.1 - 48.0).abs() < 1e-9);
    });
}

#[gpui_kit::test]
fn entity_candle_width_ratio_renders_and_rejects_invalid_atomically(cx: &mut TestAppContext) {
    use crate::ChartStyleOverrides;

    let harness = open_chart(cx);
    with_window(cx, &harness, |window, cx, chart| {
        window.render_frame(cx);
        assert_eq!(chart.read(cx).style().candle_width_ratio, 0.64);

        chart.update(cx, |c, cx| {
            c.try_apply_style_overrides(
                &ChartStyleOverrides::default().with_candle_width_ratio(0.8),
                cx,
            )
            .unwrap();
        });
        window.render_frame(cx);
        assert_eq!(chart.read(cx).style().candle_width_ratio, 0.8);

        chart.update(cx, |c, cx| {
            c.try_apply_style_overrides(
                &ChartStyleOverrides::default().with_candle_width_ratio(0.35),
                cx,
            )
            .unwrap();
        });
        window.render_frame(cx);
        assert_eq!(chart.read(cx).style().candle_width_ratio, 0.35);

        chart.update(cx, |c, cx| {
            assert!(
                c.try_apply_style_overrides(
                    &ChartStyleOverrides::default().with_candle_width_ratio(0.0),
                    cx,
                )
                .is_err()
            );
            assert!(
                c.try_apply_style_overrides(
                    &ChartStyleOverrides::default().with_candle_width_ratio(1.5),
                    cx,
                )
                .is_err()
            );
        });
        assert_eq!(chart.read(cx).style().candle_width_ratio, 0.35);
    });
}

#[gpui_kit::test]
fn entity_chart_frame_volume_policy_and_cursor_bounds_parity(cx: &mut TestAppContext) {
    use crate::render::{ChartFrame, PrimitiveFrame, SeriesFrame, paint_chart_frame};
    use crate::{
        ChartStyle, MainSeriesStyle, PaneAxis, Primitive, PrimitiveLayer, PrimitivePaintContext,
        PrimitiveScope, ValueScaleId,
    };
    use gpui_kit::{Bounds, Window, canvas};

    #[derive(Clone, Debug, PartialEq)]
    struct Snapshot {
        pane: Option<PaneId>,
        plot_bounds: gpui_kit::Bounds<Pixels>,
        formatted_tick: String,
        y_zero: Option<f64>,
        crosshair_value: Option<f64>,
        cursor_present: bool,
    }

    struct CapturePrim {
        scope: PrimitiveScope,
        out: Rc<RefCell<Option<Snapshot>>>,
    }

    impl Primitive for CapturePrim {
        fn scope(&self) -> PrimitiveScope {
            self.scope.clone()
        }
        fn layer(&self) -> PrimitiveLayer {
            PrimitiveLayer::AboveSeries
        }
        fn paint_plot(
            &self,
            ctx: &PrimitivePaintContext<'_>,
            _w: &mut Window,
            _cx: &mut gpui_kit::App,
        ) {
            *self.out.borrow_mut() = Some(Snapshot {
                pane: ctx.pane().cloned(),
                plot_bounds: ctx.plot_bounds(),
                formatted_tick: ctx.format_value(1234.0),
                y_zero: ctx.value_to_y(0.0),
                crosshair_value: ctx.crosshair_value(),
                cursor_present: ctx.cursor_position().is_some(),
            });
        }
    }

    let bars = demo_bars();
    let vol = volume_series(&bars);
    let vol_id = PaneId::named("volume");
    let rt_snap = Rc::new(RefCell::new(None));
    let frame_snap = Rc::new(RefCell::new(None));
    let overshoot_snap = Rc::new(RefCell::new(None));

    // Stateful KLineChart capture.
    let chart = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        chart.update(cx, |c, cx| {
            c.try_set_bars(&bars, 0.07, cx).unwrap();
            c.try_add_series(vol.clone(), vol_id.clone(), theme_hist(), cx)
                .unwrap();
            c.try_add_primitive(
                Box::new(CapturePrim {
                    scope: PrimitiveScope::Pane(vol_id.clone()),
                    out: rt_snap.clone(),
                }),
                cx,
            )
            .unwrap();
        });
        chart
    });
    let wc = chart.clone();
    let handle = cx.open_window(size(px(800.0), px(600.0)), move |_, _| ChartHost {
        chart: wc,
    });
    let (model_clone, panes_fresh, style_clone, vol_style, vol_index_map, cursor_in_vol) = {
        let window = handle.into();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let rect = chart
                .read(cx)
                .pane_rects()
                .unwrap()
                .into_iter()
                .find(|(id, _)| id == &vol_id)
                .unwrap()
                .1;
            let cursor = (
                f32::from(rect.origin.x + rect.size.width * 0.5) as f64,
                f32::from(rect.origin.y + rect.size.height - px(2.0)) as f64,
            );
            let state = chart.read(cx).state.borrow();
            let panes_fresh = vec![
                PaneAxis::new(
                    PaneId::Main,
                    state.panes[0].scale.clone(),
                    state.panes[0].weight,
                ),
                PaneAxis::new(
                    vol_id.clone(),
                    state.panes[1].scale.clone(),
                    state.panes[1].weight,
                ),
            ];
            (
                state.model.clone(),
                panes_fresh,
                state.style.clone(),
                state.external_series[0].style,
                state.external_series[0].index_map.clone(),
                cursor,
            )
        })
        .unwrap()
    };
    let rt_captured = {
        let mut s = chart.read_with(cx, |c, _| c.state.borrow().pointer.cursor_local);
        let _ = s.take();
        let window = handle.into();
        cx.update_window(window, |_, window, cx| {
            chart.update(cx, |c, cx| {
                c.state.borrow_mut().pointer.cursor_local = Some(cursor_in_vol);
                cx.notify();
            });
            window.render_frame(cx);
        })
        .unwrap();
        rt_snap.borrow().clone().expect("runtime capture")
    };

    // Stateless ChartFrame capture with fresh un-refreshed PaneAxis descriptors.
    struct FrameView {
        model: gpui_klinechart_core::ChartModel,
        panes: Vec<PaneAxis>,
        style: ChartStyle,
        vol_values: Vec<Option<f64>>,
        vol_index_map: Vec<Option<usize>>,
        vol_style: crate::SeriesStyle,
        vol_id: PaneId,
        cursor: (f64, f64),
        out: Rc<RefCell<Option<Snapshot>>>,
    }
    impl Render for FrameView {
        fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let model = self.model.clone();
            let panes = self.panes.clone();
            let style = self.style.clone();
            let vol_values = self.vol_values.clone();
            let vol_index_map = self.vol_index_map.clone();
            let vol_style = self.vol_style;
            let vol_id = self.vol_id.clone();
            let cursor = self.cursor;
            let out = self.out.clone();
            canvas(
                |bounds, _, _| bounds,
                move |bounds: Bounds<Pixels>, _, window, cx| {
                    let scale_id = ValueScaleId::Right;
                    let series_frames = [SeriesFrame {
                        id: None,
                        title: None,
                        pane: &vol_id,
                        value_scale: &scale_id,
                        constraint: gpui_klinechart_core::ValueConstraint::NonNegative,
                        values: &vol_values,
                        index_map: &vol_index_map,
                        style: vol_style,
                        point_colors: &[],
                        visible: true,
                    }];
                    let scope = PrimitiveScope::Pane(vol_id.clone());
                    let prim = CapturePrim {
                        scope: scope.clone(),
                        out: out.clone(),
                    };
                    let prim_frames = [PrimitiveFrame::new(&scope, &prim)];
                    let frame = ChartFrame::new(&model, &panes, &style)
                        .with_main_series_style(MainSeriesStyle::Candlestick)
                        .with_series(&series_frames)
                        .with_primitives(&prim_frames)
                        .with_cursor(Some(cursor));
                    paint_chart_frame(frame, bounds, window, cx);
                },
            )
            .size_full()
        }
    }

    let frame_out = frame_snap.clone();
    let fv_handle = cx.open_window(size(px(800.0), px(600.0)), move |_, _| FrameView {
        model: model_clone.clone(),
        panes: panes_fresh.clone(),
        style: style_clone.clone(),
        vol_values: vol.values().to_vec(),
        vol_index_map: vol_index_map.clone(),
        vol_style,
        vol_id: vol_id.clone(),
        cursor: cursor_in_vol,
        out: frame_out.clone(),
    });
    cx.update_window(fv_handle.into(), |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
    let frame_captured = frame_snap.borrow().clone().expect("frame capture");
    assert_eq!(frame_captured, rt_captured);
    assert!(frame_captured.crosshair_value.unwrap_or(-1.0) >= 0.0);

    // Overshooting cursor beyond window width must produce no crosshair / cursor_position.
    let (ov_model, ov_panes, ov_style) = chart.read_with(cx, |c, _| {
        let s = c.state.borrow();
        (
            s.model.clone(),
            vec![PaneAxis::new(
                PaneId::Main,
                s.panes[0].scale.clone(),
                s.panes[0].weight,
            )],
            s.style.clone(),
        )
    });
    let ov_out = overshoot_snap.clone();
    let ov_handle = cx.open_window(size(px(800.0), px(600.0)), move |_, _| FrameView {
        model: ov_model.clone(),
        panes: ov_panes.clone(),
        style: ov_style.clone(),
        vol_values: Vec::new(),
        vol_index_map: Vec::new(),
        vol_style,
        vol_id: PaneId::Main,
        cursor: (900.0, 300.0),
        out: ov_out.clone(),
    });
    cx.update_window(ov_handle.into(), |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
    let overshoot = overshoot_snap.borrow().clone().expect("overshoot capture");
    assert_eq!(overshoot.crosshair_value, None);
    assert!(!overshoot.cursor_present);
}

#[gpui_kit::test]
fn entity_primitive_layer_cached_and_paint_matches_hit_test_context(cx: &mut TestAppContext) {
    use crate::{
        Primitive, PrimitiveHit, PrimitiveHitPass, PrimitiveLayer, PrimitivePaintContext,
        PrimitiveScope,
    };
    use gpui_kit::{App, Window};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Clone, Debug, PartialEq)]
    struct CtxSnapshot {
        pane: Option<PaneId>,
        plot_bounds: gpui_kit::Bounds<Pixels>,
        stack_bounds: gpui_kit::Bounds<Pixels>,
        value_axis_bounds: gpui_kit::Bounds<Pixels>,
        time_axis_bounds: gpui_kit::Bounds<Pixels>,
        y_probe: Option<f64>,
        formatted_probe: String,
        crosshair_index: Option<usize>,
        crosshair_pane: Option<PaneId>,
        crosshair_y: Option<f64>,
        crosshair_value: Option<f64>,
        crosshair_pinned: bool,
    }

    fn capture(ctx: &PrimitivePaintContext<'_>) -> CtxSnapshot {
        CtxSnapshot {
            pane: ctx.pane().cloned(),
            plot_bounds: ctx.plot_bounds(),
            stack_bounds: ctx.stack_bounds(),
            value_axis_bounds: ctx.value_axis_bounds(),
            time_axis_bounds: ctx.time_axis_bounds(),
            y_probe: ctx.value_to_y(100.0),
            formatted_probe: ctx.format_value(100.0),
            crosshair_index: ctx.crosshair_index(),
            crosshair_pane: ctx.crosshair_pane().cloned(),
            crosshair_y: ctx.crosshair_y(),
            crosshair_value: ctx.crosshair_value(),
            crosshair_pinned: ctx.is_crosshair_pinned(),
        }
    }

    struct ParityPrim {
        scope: PrimitiveScope,
        layer_calls: Arc<AtomicUsize>,
        paint_snap: Rc<RefCell<Option<CtxSnapshot>>>,
        hit_snap: Rc<RefCell<Option<CtxSnapshot>>>,
    }
    impl Primitive for ParityPrim {
        fn scope(&self) -> PrimitiveScope {
            self.scope.clone()
        }
        fn layer(&self) -> PrimitiveLayer {
            self.layer_calls.fetch_add(1, Ordering::Relaxed);
            PrimitiveLayer::AboveSeries
        }
        fn is_hit_testable(&self) -> bool {
            true
        }
        fn hit_test(
            &self,
            _pos: Point<Pixels>,
            pass: PrimitiveHitPass,
            ctx: &PrimitivePaintContext<'_>,
        ) -> Option<PrimitiveHit> {
            if pass == PrimitiveHitPass::Plot {
                *self.hit_snap.borrow_mut() = Some(capture(ctx));
            }
            None
        }
        fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, _w: &mut Window, _cx: &mut App) {
            *self.paint_snap.borrow_mut() = Some(capture(ctx));
        }
    }

    let harness = open_chart(cx);
    let layer_calls_main = Arc::new(AtomicUsize::new(0));
    let paint_main = Rc::new(RefCell::new(None));
    let hit_main = Rc::new(RefCell::new(None));
    let layer_calls_full = Arc::new(AtomicUsize::new(0));
    let paint_full = Rc::new(RefCell::new(None));
    let hit_full = Rc::new(RefCell::new(None));

    with_window(cx, &harness, |window, cx, chart| {
        chart.update(cx, |c, cx| {
            c.try_add_primitive(
                Box::new(ParityPrim {
                    scope: PrimitiveScope::Pane(PaneId::Main),
                    layer_calls: layer_calls_main.clone(),
                    paint_snap: paint_main.clone(),
                    hit_snap: hit_main.clone(),
                }),
                cx,
            )
            .unwrap();
            c.try_add_primitive(
                Box::new(ParityPrim {
                    scope: PrimitiveScope::FullStack,
                    layer_calls: layer_calls_full.clone(),
                    paint_snap: paint_full.clone(),
                    hit_snap: hit_full.clone(),
                }),
                cx,
            )
            .unwrap();
        });
        assert_eq!(layer_calls_main.load(Ordering::Relaxed), 1);
        assert_eq!(layer_calls_full.load(Ordering::Relaxed), 1);

        window.render_frame(cx);
        let probe = {
            let rect = chart.read(cx).pane_rects().unwrap()[0].1;
            point(
                rect.origin.x + rect.size.width * 0.5,
                rect.origin.y + rect.size.height * 0.5,
            )
        };
        chart.update(cx, |c, cx| {
            let local = (f32::from(probe.x) as f64, f32::from(probe.y) as f64);
            c.state.borrow_mut().pointer.cursor_local = Some(local);
            cx.notify();
        });
        window.render_frame(cx);
        chart.read(cx).state.borrow().hit_test_primitives(probe);

        assert_eq!(layer_calls_main.load(Ordering::Relaxed), 1);
        assert_eq!(layer_calls_full.load(Ordering::Relaxed), 1);
        assert_eq!(paint_main.borrow().clone(), hit_main.borrow().clone());
        assert_eq!(paint_full.borrow().clone(), hit_full.borrow().clone());
    });
}

#[gpui_kit::test]
fn entity_chart_render_cache_reuses_text_shapes_and_frame_axis_widths(cx: &mut TestAppContext) {
    use crate::PaneAxis;
    use crate::render::{ChartFrame, ChartRenderCache, paint_chart_frame};
    use crate::style::{ChartStyle, ValueFormat};
    use gpui_kit::canvas;
    use gpui_klinechart_core::{ChartModel, ValueScale, ValueScaleMode};
    use std::cell::Cell;

    let bars = demo_bars();
    let mut model = ChartModel::default();
    model.store_mut().try_replace_all(&bars).unwrap();
    let _ = model.time_scale_mut().try_set_bar_spacing(8.0);
    let _ = model.time_scale_mut().try_set_right_offset(1.0);
    let right_scale = ValueScale::new(ValueScaleMode::Linear, 90.0, 120.0).unwrap();
    let mut left_scale = ValueScale::new(ValueScaleMode::Percentage, 90.0, 120.0).unwrap();
    left_scale.try_set_base(100.0).unwrap();
    let axis = PaneAxis::new(PaneId::Main, right_scale, 1.0)
        .with_left_scale(left_scale)
        .with_left_value_format(Some(ValueFormat::Percent {
            precision: 2,
            min_move: 0.01,
        }));
    let style = ChartStyle::dark();
    let cache = ChartRenderCache::new();
    assert!(!cache.has_render_cache());
    assert_eq!(cache.text_cache_len(), 0);
    assert!(cache.cached_frame_right_axis_width().is_none());
    assert!(cache.cached_frame_left_axis_width().is_none());

    struct FrameHost {
        model: ChartModel,
        axis: PaneAxis,
        style: ChartStyle,
        cache: Rc<ChartRenderCache>,
        style_rev: Cell<u64>,
    }
    impl Render for FrameHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let model = self.model.clone();
            let axis = self.axis.clone();
            let style = self.style.clone();
            let cache = self.cache.clone();
            let rev = self.style_rev.get();
            canvas(
                |_, _, _| (),
                move |bounds, (), window, cx| {
                    let frame = ChartFrame::new(&model, std::slice::from_ref(&axis), &style)
                        .with_cache(&cache, rev);
                    paint_chart_frame(frame, bounds, window, cx);
                },
            )
            .size_full()
        }
    }

    let cache_rc = Rc::new(cache);
    let host_cache = cache_rc.clone();
    let handle = cx.open_window(size(px(800.0), px(480.0)), move |_, _| FrameHost {
        model,
        axis,
        style,
        cache: host_cache,
        style_rev: Cell::new(0),
    });
    let win: gpui_kit::AnyWindowHandle = handle.into();
    win.update(cx, |_, window, cx| {
        window.render_frame(cx);
        assert!(cache_rc.has_render_cache());
        let text_len_first = cache_rc.text_cache_len();
        let hits_first = cache_rc.text_cache_hits();
        let misses_first = cache_rc.text_cache_misses();
        let right_entry_first = cache_rc
            .cached_frame_right_axis_width()
            .expect("right axis width cached");
        let left_entry_first = cache_rc
            .cached_frame_left_axis_width()
            .expect("left axis width cached");
        assert!(text_len_first > 0);
        assert!(right_entry_first.1 > 0.0);
        assert!(left_entry_first.1 > 0.0);

        // Second identical frame hits both TextShapeCache and cached axis widths.
        window.render_frame(cx);
        assert_eq!(cache_rc.text_cache_misses(), misses_first);
        assert!(cache_rc.text_cache_hits() > hits_first);
        assert_eq!(
            cache_rc.cached_frame_right_axis_width(),
            Some(right_entry_first)
        );
        assert_eq!(
            cache_rc.cached_frame_left_axis_width(),
            Some(left_entry_first)
        );

        // Clearing resets lazy render cache, text cache, and cached axis widths.
        cache_rc.clear();
        assert!(!cache_rc.has_render_cache());
        assert_eq!(cache_rc.text_cache_len(), 0);
        assert!(cache_rc.cached_frame_right_axis_width().is_none());
        assert!(cache_rc.cached_frame_left_axis_width().is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn entity_mirrored_dual_axis_syncs_drag_wheel_reset_and_left_axis_hit_pass(
    cx: &mut TestAppContext,
) {
    use crate::ValueScaleId;
    use crate::primitive::{
        Primitive, PrimitiveHit, PrimitiveHitPass, PrimitiveLayer, PrimitivePaintContext,
        PrimitiveScope,
    };
    use crate::style::ValueFormat;
    use gpui_kit::App;
    use gpui_klinechart_core::ValueScaleMode;
    use std::cell::Cell;

    struct LeftAxisProbe {
        left_hits: Rc<Cell<usize>>,
    }
    impl Primitive for LeftAxisProbe {
        fn scope(&self) -> PrimitiveScope {
            PrimitiveScope::Pane(PaneId::Main)
        }
        fn layer(&self) -> PrimitiveLayer {
            PrimitiveLayer::AboveSeries
        }
        fn hit_test(
            &self,
            pt: Point<Pixels>,
            pass: PrimitiveHitPass,
            ctx: &PrimitivePaintContext<'_>,
        ) -> Option<PrimitiveHit> {
            if pass != PrimitiveHitPass::LeftValueAxis {
                return None;
            }
            let bounds = ctx.left_value_axis_bounds()?;
            if bounds.contains(&pt) {
                self.left_hits.set(self.left_hits.get() + 1);
                Some(PrimitiveHit::new(
                    "left-axis",
                    Some(CursorStyle::PointingHand),
                ))
            } else {
                None
            }
        }
        fn paint_plot(&self, _ctx: &PrimitivePaintContext<'_>, _w: &mut Window, _cx: &mut App) {}
    }

    let left_hits = Rc::new(Cell::new(0));
    let left_hits_probe = left_hits.clone();
    let harness = open_chart(cx);
    with_window(cx, &harness, |window, cx, chart| {
        chart.update(cx, |c, cx| {
            assert_eq!(
                c.try_ensure_pane_scale(&PaneId::Main, ValueScaleId::Right, cx),
                Ok(())
            );
            assert_eq!(
                c.try_ensure_pane_scale(&PaneId::Main, ValueScaleId::overlay("  "), cx),
                Err(ChartError::InvalidScaleId)
            );
            assert_eq!(
                c.try_remove_pane_scale(&PaneId::Main, &ValueScaleId::Right, cx),
                Err(ChartError::CannotRemoveRightScale)
            );
            assert_eq!(
                c.try_remove_pane_scale(&PaneId::Main, &ValueScaleId::Left, cx),
                Err(ChartError::ValueScaleNotFound {
                    pane: PaneId::Main,
                    scale: ValueScaleId::Left,
                })
            );
            c.try_set_pane_left_scale_mirrored(&PaneId::Main, true, cx)
                .unwrap();
            assert!(c.is_pane_left_scale_mirrored(&PaneId::Main));
            c.try_set_pane_scale_mode_for(
                &PaneId::Main,
                &ValueScaleId::Left,
                ValueScaleMode::Percentage,
                cx,
            )
            .unwrap();
            c.try_set_pane_scale_base_for(&PaneId::Main, &ValueScaleId::Left, Some(100.0), cx)
                .unwrap();
            c.try_set_pane_value_format_for(
                &PaneId::Main,
                &ValueScaleId::Left,
                Some(ValueFormat::Percent {
                    precision: 2,
                    min_move: 0.01,
                }),
                cx,
            )
            .unwrap();
            c.try_add_primitive(
                Box::new(LeftAxisProbe {
                    left_hits: left_hits_probe,
                }),
                cx,
            )
            .unwrap();
        });
        window.render_frame(cx);
        window.render_frame(cx);

        let (m, right_range, left_scale) = {
            let c = chart.read(cx);
            (
                c.layout_metrics().unwrap(),
                c.pane_scale_range(&PaneId::Main).unwrap(),
                c.pane_scale_for(&PaneId::Main, &ValueScaleId::Left)
                    .unwrap(),
            )
        };
        assert_eq!(left_scale.mode(), ValueScaleMode::Percentage);
        assert!((left_scale.base() - 100.0).abs() < 1e-12);
        assert!((left_scale.min() - right_range.0).abs() < 1e-12);
        assert!((left_scale.max() - right_range.1).abs() < 1e-12);
        let left_axis = m.left_value_axis_bounds.expect("left axis visible");
        let right_axis = m.value_axis_bounds.expect("right axis visible");
        let origin = chart_origin(window, &chart);

        // Hit-test triggers PrimitiveHitPass::LeftValueAxis.
        let left_mid_local = point(
            left_axis.origin.x + left_axis.size.width * 0.5,
            left_axis.origin.y + left_axis.size.height * 0.5,
        );
        let left_mid = origin + left_mid_local;
        let hit = chart.read(cx).state.borrow().hit_test_primitives(left_mid);
        assert_eq!(
            hit.map(|(_, h)| h.part_id.into_owned()),
            Some("left-axis".to_owned())
        );
        assert_eq!(left_hits.get(), 1);

        // Drag Left axis -> both Right and Left update identically and exit auto_scale.
        window.pointer_down(left_mid, MouseButton::Left, cx);
        window.pointer_move(
            point(left_mid.x, left_mid.y + px(40.0)),
            Some(MouseButton::Left),
            cx,
        );
        window.pointer_up(
            point(left_mid.x, left_mid.y + px(40.0)),
            MouseButton::Left,
            cx,
        );
        window.render_frame(cx);
        let (r_after_left_drag, l_after_left_drag, auto_after_drag) = {
            let c = chart.read(cx);
            let l = c
                .pane_scale_for(&PaneId::Main, &ValueScaleId::Left)
                .unwrap();
            (
                c.pane_scale_range(&PaneId::Main).unwrap(),
                (l.min(), l.max()),
                c.is_pane_auto_scale_enabled(&PaneId::Main),
            )
        };
        assert_eq!(auto_after_drag, Some(false));
        assert_ne!(r_after_left_drag, right_range);
        assert!((r_after_left_drag.0 - l_after_left_drag.0).abs() < 1e-12);
        assert!((r_after_left_drag.1 - l_after_left_drag.1).abs() < 1e-12);

        // Wheel zoom on Right axis -> both Right and Left update identically.
        let right_mid = origin
            + point(
                right_axis.origin.x + right_axis.size.width * 0.5,
                right_axis.origin.y + right_axis.size.height * 0.5,
            );
        scroll_at(window, right_mid, 0.0, -30.0, cx);
        let (r_after_right_wheel, l_after_right_wheel) = {
            let c = chart.read(cx);
            let l = c
                .pane_scale_for(&PaneId::Main, &ValueScaleId::Left)
                .unwrap();
            (
                c.pane_scale_range(&PaneId::Main).unwrap(),
                (l.min(), l.max()),
            )
        };
        assert_ne!(r_after_right_wheel, r_after_left_drag);
        assert!((r_after_right_wheel.0 - l_after_right_wheel.0).abs() < 1e-12);
        assert!((r_after_right_wheel.1 - l_after_right_wheel.1).abs() < 1e-12);

        // Double-click Left axis resets both Right and Left back to auto_scale.
        window.click_with_options(
            "chart-host",
            ClickOptions::new()
                .with_offset(left_mid_local)
                .with_count(2),
            cx,
        );
        window.render_frame(cx);
        let (r_reset, l_reset, auto_reset) = {
            let c = chart.read(cx);
            let l = c
                .pane_scale_for(&PaneId::Main, &ValueScaleId::Left)
                .unwrap();
            (
                c.pane_scale_range(&PaneId::Main).unwrap(),
                (l.min(), l.max()),
                c.is_pane_auto_scale_enabled(&PaneId::Main),
            )
        };
        assert_eq!(auto_reset, Some(true));
        assert!((r_reset.0 - l_reset.0).abs() < 1e-12);
        assert!((r_reset.1 - l_reset.1).abs() < 1e-12);
        assert!((r_reset.0 - right_range.0).abs() < 1e-9);
        assert!((r_reset.1 - right_range.1).abs() < 1e-9);

        // Unmirror leaves Left pinned independently; explicit range on Right diverges.
        chart.update(cx, |c, cx| {
            c.try_set_pane_left_scale_mirrored(&PaneId::Main, false, cx)
                .unwrap();
            assert!(!c.is_pane_left_scale_mirrored(&PaneId::Main));
            c.try_set_pane_range(&PaneId::Main, 50.0, 200.0, cx)
                .unwrap();
        });
        let l_after_unmirror = chart
            .read(cx)
            .pane_scale_for(&PaneId::Main, &ValueScaleId::Left)
            .unwrap();
        assert!((l_after_unmirror.min() - r_reset.0).abs() < 1e-12);
        assert!((l_after_unmirror.max() - r_reset.1).abs() < 1e-12);

        // Removing Left clears the left axis strip cleanly.
        chart.update(cx, |c, cx| {
            c.try_remove_pane_scale(&PaneId::Main, &ValueScaleId::Left, cx)
                .unwrap();
        });
        window.render_frame(cx);
        assert!(
            chart
                .read(cx)
                .layout_metrics()
                .unwrap()
                .left_value_axis_bounds
                .is_none()
        );
    });
}

#[gpui_kit::test]
fn entity_invalidate_primitives_refreshes_scope_layer_and_hit_testable(cx: &mut TestAppContext) {
    use crate::primitive::{
        Primitive, PrimitiveHit, PrimitiveHitPass, PrimitiveLayer, PrimitivePaintContext,
        PrimitiveScope,
    };
    use gpui_kit::App;

    struct DynamicPrim {
        scope: PrimitiveScope,
        layer: PrimitiveLayer,
        hit_testable: bool,
        tag: &'static str,
    }
    impl Primitive for DynamicPrim {
        fn scope(&self) -> PrimitiveScope {
            self.scope.clone()
        }
        fn layer(&self) -> PrimitiveLayer {
            self.layer
        }
        fn is_hit_testable(&self) -> bool {
            self.hit_testable
        }
        fn hit_test(
            &self,
            _pt: Point<Pixels>,
            pass: PrimitiveHitPass,
            _ctx: &PrimitivePaintContext<'_>,
        ) -> Option<PrimitiveHit> {
            (pass == PrimitiveHitPass::Plot).then(|| PrimitiveHit::new(self.tag, None))
        }
        fn paint_plot(&self, _ctx: &PrimitivePaintContext<'_>, _w: &mut Window, _cx: &mut App) {}
    }

    let sub_pane = PaneId::named("sub");
    let dynamic = Rc::new(RefCell::new(DynamicPrim {
        scope: PrimitiveScope::Pane(PaneId::Main),
        layer: PrimitiveLayer::BehindSeries,
        hit_testable: false,
        tag: "dynamic",
    }));
    let fixed_above = Rc::new(RefCell::new(DynamicPrim {
        scope: PrimitiveScope::Pane(sub_pane.clone()),
        layer: PrimitiveLayer::AboveSeries,
        hit_testable: true,
        tag: "fixed-above",
    }));
    let dyn_mount = dynamic.clone();
    let fixed_mount = fixed_above.clone();
    let sub_mount = sub_pane.clone();
    let harness = open_chart(cx);
    with_window(cx, &harness, |window, cx, chart| {
        chart.update(cx, |c, cx| {
            c.try_ensure_pane(sub_mount, 0.5, cx).unwrap();
            c.try_add_primitive(Box::new(fixed_mount), cx).unwrap();
            c.try_add_primitive(Box::new(dyn_mount), cx).unwrap();
        });
        window.render_frame(cx);
        let rects = chart.read(cx).pane_rects().unwrap();
        let main_rect = rects.iter().find(|(id, _)| id.is_main()).unwrap().1;
        let sub_rect = rects.iter().find(|(id, _)| *id == sub_pane).unwrap().1;
        let main_mid = point(
            main_rect.origin.x + main_rect.size.width * 0.5,
            main_rect.origin.y + main_rect.size.height * 0.5,
        );
        let sub_mid = point(
            sub_rect.origin.x + sub_rect.size.width * 0.5,
            sub_rect.origin.y + sub_rect.size.height * 0.5,
        );

        // Initially dynamic is non-hit-testable on Main; fixed-above hits on sub.
        assert!(
            chart
                .read(cx)
                .state
                .borrow()
                .hit_test_primitives(main_mid)
                .is_none()
        );
        assert_eq!(
            chart
                .read(cx)
                .state
                .borrow()
                .hit_test_primitives(sub_mid)
                .map(|(_, h)| h.part_id.into_owned()),
            Some("fixed-above".to_owned())
        );

        // Flip hit_testable -> true, layer -> AboveCrosshair, scope -> sub_pane and invalidate.
        {
            let mut prim = dynamic.borrow_mut();
            prim.hit_testable = true;
            prim.layer = PrimitiveLayer::AboveCrosshair;
            prim.scope = PrimitiveScope::Pane(sub_pane.clone());
        }
        chart.update(cx, |c, cx| {
            c.invalidate_primitives(cx);
        });
        assert!(
            chart
                .read(cx)
                .state
                .borrow()
                .hit_test_primitives(main_mid)
                .is_none()
        );
        assert_eq!(
            chart
                .read(cx)
                .state
                .borrow()
                .hit_test_primitives(sub_mid)
                .map(|(_, h)| h.part_id.into_owned()),
            Some("dynamic".to_owned())
        );
    });
}

#[gpui_kit::test]
fn entity_mirrored_left_projection_matches_right_when_right_has_bottom_inset(
    cx: &mut TestAppContext,
) {
    use crate::ValueScaleId;
    use crate::callbacks::{ChartHitRegion, PointerAction};
    use crate::primitive::{Primitive, PrimitivePaintContext, PrimitiveScope};
    use crate::style::{ChartStyle, LineStyle, SeriesStyle};
    use gpui_kit::App;
    use gpui_klinechart_core::ValueScaleMode;
    use std::cell::Cell;

    let prim_left_y = Rc::new(Cell::new(None::<f64>));
    let prim_right_y = Rc::new(Cell::new(None::<f64>));
    let prim_left_clone = prim_left_y.clone();
    let prim_right_clone = prim_right_y.clone();

    struct ProjProbe {
        left_y: Rc<Cell<Option<f64>>>,
        right_y: Rc<Cell<Option<f64>>>,
    }
    impl Primitive for ProjProbe {
        fn scope(&self) -> PrimitiveScope {
            PrimitiveScope::Pane(PaneId::Main)
        }
        fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, _w: &mut Window, _cx: &mut App) {
            self.right_y.set(ctx.value_to_y(50.0));
            self.left_y
                .set(ctx.value_to_y_on(&ValueScaleId::Left, 50.0));
        }
    }

    let bars = demo_bars();
    let mut main_series = ValueSeries::non_negative();
    let pts: Vec<(i64, Option<f64>)> = bars
        .iter()
        .map(|b| (b.timestamp, Some((b.close - 100.0).max(0.0) * 10.0)))
        .collect();
    main_series.try_replace_all(&pts).unwrap();

    let captured_event_val = Rc::new(Cell::new(None::<f64>));
    let captured_ev_clone = captured_event_val.clone();
    let harness = open_chart(cx);
    with_window(cx, &harness, |window, cx, chart| {
        chart.update(cx, |c, cx| {
            let mut opts = c.options();
            opts.emit_pointer_move_events = true;
            c.try_set_options(opts, cx).unwrap();
            c.try_set_main_series(
                main_series,
                SeriesStyle::Line(LineStyle::default()),
                0.1,
                cx,
            )
            .unwrap();
            c.try_set_pane_left_scale_mirrored(&PaneId::Main, true, cx)
                .unwrap();
            c.try_set_pane_scale_mode_for(
                &PaneId::Main,
                &ValueScaleId::Left,
                ValueScaleMode::Percentage,
                cx,
            )
            .unwrap();
            c.try_set_pane_scale_base_for(&PaneId::Main, &ValueScaleId::Left, Some(50.0), cx)
                .unwrap();
            c.try_add_primitive(
                Box::new(ProjProbe {
                    left_y: prim_left_clone,
                    right_y: prim_right_clone,
                }),
                cx,
            )
            .unwrap();
            c.set_on_pointer_event(Some(Rc::new(move |pe| {
                if pe.region == ChartHitRegion::LeftValueAxis
                    && let Some(proj) = pe.value_projection
                {
                    captured_ev_clone.set(proj.value_to_y(50.0));
                }
                PointerAction::Propagate
            })));
        });
        window.render_frame(cx);
        window.render_frame(cx);

        // Sanity: Right really has a non-zero bottom_inset (non-negative Linear with min == 0.0).
        let (inset, metrics) = {
            let c = chart.read(cx);
            let m = c.layout_metrics().unwrap();
            let main_rect = m.pane_rect(&PaneId::Main).unwrap();
            let state = c.state.borrow();
            let (_, inset) = state.panes[0].scale_effective_height_and_inset(
                &ValueScaleId::Right,
                &state.model,
                state.main_series_style,
                state.main_series_visible,
                f32::from(main_rect.size.height) as f64,
                ChartStyle::dark().label_font_size,
            );
            (inset, m)
        };
        assert!(
            inset > 0.0,
            "expected non-zero bottom_inset on Right, got {inset}"
        );

        let right_y = prim_right_y.get().expect("right y");
        let left_y = prim_left_y.get().expect("left y");
        assert!(
            (right_y - left_y).abs() < 1e-9,
            "PrimitivePaintContext Left ({left_y}) must match Right ({right_y})"
        );

        let left_axis = metrics.left_value_axis_bounds.expect("left axis");
        let origin = chart_origin(window, &chart);
        let probe = origin
            + point(
                left_axis.origin.x + left_axis.size.width * 0.5,
                left_axis.origin.y + left_axis.size.height * 0.5,
            );
        window.pointer_move(probe, None, cx);
        window.render_frame(cx);

        let event_y = captured_event_val
            .get()
            .expect("ChartPointerEvent projection on LeftValueAxis");
        assert!(
            (event_y - right_y).abs() < 1e-9,
            "ChartPointerEvent Left projection ({event_y}) must match Right ({right_y})"
        );
    });
}

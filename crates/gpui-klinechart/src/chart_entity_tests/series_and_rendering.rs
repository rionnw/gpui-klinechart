use super::*;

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

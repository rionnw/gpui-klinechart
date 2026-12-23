use super::*;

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

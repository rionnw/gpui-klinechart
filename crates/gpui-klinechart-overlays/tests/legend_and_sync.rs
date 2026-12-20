//! Entity integration tests for `LegendPrimitive` and multi-chart sync behavior.

#![cfg(feature = "legend")]

mod legend_entity_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::test::{TestEventExt as _, TestSupportExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
        Render, Styled as _, TestAppContext, Window, div, point, px, size,
    };
    use gpui_klinechart::core::{Bar, ValueScaleMode, ValueSeries};
    use gpui_klinechart::{ChartStyle, KLineChart, LineStyle, PaneId, SeriesStyle};
    use gpui_klinechart_indicators::{Boll, IndicatorOverlayController, Rsi, Sma, Volume};

    use gpui_klinechart_overlays::{LegendLayout, LegendPrimitive};

    struct Host {
        chart: Entity<KLineChart>,
    }

    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("legend-host")
                .test_support()
                .size_full()
                .child(self.chart.clone())
        }
    }

    #[gpui_kit::test]
    fn legend_handles_empty_bars_hover_external_themes_modes_and_narrow_windows(
        cx: &mut TestAppContext,
    ) {
        let bars: Vec<Bar> = (0..40)
            .map(|i| {
                let c = 100.0 + i as f64 * 0.5;
                Bar::new(
                    i * 300_000,
                    c,
                    c + 1.5,
                    c - 1.5,
                    c + 0.3,
                    1_200.0 + i as f64 * 50.0,
                )
                .unwrap()
            })
            .collect();

        let main_legend = Rc::new(RefCell::new(LegendPrimitive::new()));
        {
            let mut l = main_legend.borrow_mut();
            l.set_title(Some("BTCUSDT · 5m".to_owned()));
            l.set_show_volume(true);
        }
        let vol_legend = Rc::new(RefCell::new(
            LegendPrimitive::try_new(PaneId::named("volume")).unwrap(),
        ));
        let rsi_legend = Rc::new(RefCell::new(
            LegendPrimitive::try_new(PaneId::named("rsi")).unwrap(),
        ));
        let mut indicators = IndicatorOverlayController::new();

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |chart, cx| {
                // Empty store renders cleanly without panicking.
                chart
                    .try_add_primitive(Box::new(main_legend.clone()), cx)
                    .unwrap();
                chart
                    .try_add_primitive(Box::new(vol_legend.clone()), cx)
                    .unwrap();
                chart
                    .try_add_primitive(Box::new(rsi_legend.clone()), cx)
                    .unwrap();
            });
            chart
        });

        let window_chart = chart.clone();
        let window = cx.open_window(size(px(900.0), px(620.0)), move |_, _| Host {
            chart: window_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            // 1. Empty store frame.
            window.render_frame(cx);

            // 2. Populated bars + indicators + label override/hidden toggle.
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.07, cx).unwrap();
                let sma_id = indicators
                    .try_add_indicator(chart, Box::new(Sma::new(5).unwrap()), PaneId::Main, cx)
                    .unwrap();
                indicators
                    .try_add_indicator(
                        chart,
                        Box::new(Boll::new(10, 2.0).unwrap()),
                        PaneId::Main,
                        cx,
                    )
                    .unwrap();
                indicators
                    .try_add_indicator(chart, Box::new(Volume::new()), PaneId::named("volume"), cx)
                    .unwrap();
                indicators
                    .try_add_indicator(
                        chart,
                        Box::new(Rsi::new(7).unwrap()),
                        PaneId::named("rsi"),
                        cx,
                    )
                    .unwrap();
                let sma_sid = indicators.series_id(sma_id, "sma").unwrap();
                main_legend
                    .borrow_mut()
                    .set_series_label(sma_sid, Some("FastMA".to_owned()));
                assert_eq!(main_legend.borrow().series_label(sma_sid), Some("FastMA"));
                main_legend.borrow_mut().set_series_hidden(sma_sid, true);
                assert!(main_legend.borrow().is_series_hidden(sma_sid));
                main_legend.borrow_mut().set_series_hidden(sma_sid, false);
                // Chart-level series visibility also hides the series from legend cleanly.
                assert!(chart.try_set_series_visible(sma_sid, false, cx).unwrap());
                assert_eq!(chart.is_series_visible(sma_sid), Some(false));
                assert!(chart.try_set_series_visible(sma_sid, true, cx).unwrap());
            });
            window.render_frame(cx);

            // 3. Hover over historical bar, then switch to external crosshair.
            window.pointer_move(point(px(300.0), px(180.0)), None, cx);
            window.render_frame(cx);
            window.pointer_move(point(px(10.0), px(-10.0)), None, cx);
            chart.update(cx, |chart, cx| {
                chart.set_external_crosshair(Some(bars[12].timestamp), cx);
            });
            window.render_frame(cx);

            // 4. Light theme, Percentage mode, Stacked layout, and reordered panes.
            main_legend.borrow_mut().set_layout(LegendLayout::Stacked);
            chart.update(cx, |chart, cx| {
                chart.try_set_style(ChartStyle::light(), cx).unwrap();
                chart
                    .try_set_pane_scale_mode(&PaneId::Main, ValueScaleMode::Percentage, cx)
                    .unwrap();
                chart
                    .try_move_pane(&PaneId::named("volume"), 0, cx)
                    .unwrap();
            });
            window.render_frame(cx);

            // 5. Pure scalar main series mode.
            let mut scalar = ValueSeries::new();
            let pts: Vec<(i64, Option<f64>)> =
                bars.iter().map(|b| (b.timestamp, Some(b.close))).collect();
            scalar.try_replace_all(&pts).unwrap();
            chart.update(cx, |chart, cx| {
                chart
                    .try_set_pane_scale_mode(&PaneId::Main, ValueScaleMode::Linear, cx)
                    .unwrap();
                chart
                    .try_set_main_series(scalar, SeriesStyle::Line(LineStyle::default()), 0.05, cx)
                    .unwrap();
                indicators.try_sync_into(chart, cx).unwrap();
            });
            window.render_frame(cx);
        })
        .unwrap();

        // 6. Narrow and collapsed windows must wrap/skip cleanly without panicking.
        for (w, h) in [(220.0_f32, 180.0_f32), (40.0_f32, 40.0_f32)] {
            let narrow_chart = chart.clone();
            let nw = cx.open_window(size(px(w), px(h)), move |_, _| Host {
                chart: narrow_chart,
            });
            let nwh: gpui_kit::AnyWindowHandle = nw.into();
            nwh.update(cx, |_, window, cx| {
                window.render_frame(cx);
            })
            .unwrap();
        }
    }

    #[gpui_kit::test]
    fn multi_chart_linked_legends_render_on_sync_and_live_batch(cx: &mut TestAppContext) {
        use gpui_klinechart_indicators::{Ema, IndicatorOverlayController, Sma, Volume};

        struct DualHost {
            c5m: Entity<KLineChart>,
            c1h: Entity<KLineChart>,
        }
        impl Render for DualHost {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div()
                    .flex()
                    .flex_col()
                    .size_full()
                    .child(div().h(px(300.0)).w_full().child(self.c5m.clone()))
                    .child(div().h(px(300.0)).w_full().child(self.c1h.clone()))
            }
        }

        let start = 1_764_518_400_000_i64;
        let bars_5m: Vec<Bar> = (0..120)
            .map(|i| {
                let close = 100.0 + (i as f64) * 0.1;
                Bar::new(
                    start + i * 300_000,
                    close,
                    close + 0.4,
                    close - 0.4,
                    close,
                    100.0,
                )
                .unwrap()
            })
            .collect();
        let bars_1h: Vec<Bar> = (0..10)
            .map(|i| {
                let close = 100.0 + (i as f64) * 1.2;
                Bar::new(
                    start + i * 3_600_000,
                    close,
                    close + 1.0,
                    close - 1.0,
                    close,
                    1200.0,
                )
                .unwrap()
            })
            .collect();

        let (c5m, c1h, mut ind_5m, mut ind_1h) = cx.update(|cx| {
            let c5m = cx.new(|_| KLineChart::new());
            let c1h = cx.new(|_| KLineChart::new());
            let mut ind_5m = IndicatorOverlayController::new();
            let mut ind_1h = IndicatorOverlayController::new();

            c5m.update(cx, |chart, cx| {
                chart.try_set_bars(&bars_5m, 0.07, cx).unwrap();
                ind_5m
                    .try_add_indicator(chart, Box::new(Sma::new(5).unwrap()), PaneId::Main, cx)
                    .unwrap();
                ind_5m
                    .try_add_indicator(chart, Box::new(Volume::new()), PaneId::named("volume"), cx)
                    .unwrap();
                let mut main_l = LegendPrimitive::new();
                main_l.set_title(Some("5m".to_owned()));
                main_l.set_show_volume(true);
                chart.try_add_primitive(Box::new(main_l), cx).unwrap();
                chart
                    .try_add_primitive(
                        Box::new(LegendPrimitive::try_new(PaneId::named("volume")).unwrap()),
                        cx,
                    )
                    .unwrap();
            });
            c1h.update(cx, |chart, cx| {
                chart.try_set_bars(&bars_1h, 0.07, cx).unwrap();
                ind_1h
                    .try_add_indicator(chart, Box::new(Ema::new(5).unwrap()), PaneId::Main, cx)
                    .unwrap();
                let mut main_l = LegendPrimitive::new();
                main_l.set_title(Some("1h".to_owned()));
                chart.try_add_primitive(Box::new(main_l), cx).unwrap();
            });

            (c5m, c1h, ind_5m, ind_1h)
        });

        let w_c5m = c5m.clone();
        let w_c1h = c1h.clone();
        let window = cx.open_window(size(px(900.0), px(600.0)), move |_, _| DualHost {
            c5m: w_c5m,
            c1h: w_c1h,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);

            let (from, to) = c5m.read(cx).visible_time_range().unwrap();
            let intra_hour_ts = bars_5m[25].timestamp;
            assert_ne!(intra_hour_ts % 3_600_000, 0);
            c1h.update(cx, |chart, cx| {
                chart.try_set_visible_time_range(from, to, cx).unwrap();
                chart.set_external_crosshair(Some(intra_hour_ts), cx);
            });
            window.render_frame(cx);
            assert_eq!(c1h.read(cx).external_crosshair(), Some(intra_hour_ts));
            let (h_from, h_to) = c1h.read(cx).visible_time_range().unwrap();
            assert!(h_from <= to && h_to >= from);

            let last_5m = bars_5m.last().unwrap();
            let next_5m = Bar::new(
                last_5m.timestamp + 300_000,
                last_5m.close,
                last_5m.close + 0.5,
                last_5m.close - 0.2,
                last_5m.close + 0.3,
                150.0,
            )
            .unwrap();
            let last_1h = bars_1h.last().unwrap();
            let next_1h = Bar::new(
                last_1h.timestamp,
                last_1h.open,
                last_1h.high.max(next_5m.high),
                last_1h.low.min(next_5m.low),
                next_5m.close,
                last_1h.volume + next_5m.volume,
            )
            .unwrap();

            c5m.update(cx, |chart, cx| {
                chart.batch(cx, |chart, cx| {
                    chart.try_upsert_last(next_5m, cx).unwrap();
                    ind_5m.try_sync_into(chart, cx).unwrap();
                    chart.try_set_style(ChartStyle::light(), cx).unwrap();
                });
            });
            c1h.update(cx, |chart, cx| {
                chart.batch(cx, |chart, cx| {
                    chart.try_upsert_last(next_1h, cx).unwrap();
                    ind_1h.try_sync_into(chart, cx).unwrap();
                    chart.try_set_style(ChartStyle::light(), cx).unwrap();
                });
            });
            window.render_frame(cx);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn history_prepend_with_macd_kdj_vwap_preserves_viewport_and_view_filter(
        cx: &mut TestAppContext,
    ) {
        use gpui_klinechart_indicators::{IndicatorOverlayController, Kdj, Macd, Vwap};

        struct Host {
            chart: Entity<KLineChart>,
        }
        impl Render for Host {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div().size_full().child(self.chart.clone())
            }
        }

        let start = 1_764_518_400_000_i64;
        let archive: Vec<Bar> = (0..360)
            .map(|i| {
                let close = 100.0 + (i as f64 * 0.25).sin() * 4.0 + i as f64 * 0.05;
                Bar::new(
                    start + i * 300_000,
                    close,
                    close + 0.6,
                    close - 0.6,
                    close,
                    300.0 + i as f64 * 5.0,
                )
                .unwrap()
            })
            .collect();

        let (chart, mut indicators) = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            let mut indicators = IndicatorOverlayController::new();
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&archive[240..], 0.08, cx).unwrap();
                indicators
                    .try_add_indicator(
                        chart,
                        Box::new(Vwap::try_with_reset_interval(86_400_000).unwrap()),
                        PaneId::Main,
                        cx,
                    )
                    .unwrap();
                indicators
                    .try_add_indicator(
                        chart,
                        Box::new(Macd::new(12, 26, 9).unwrap()),
                        PaneId::named("macd"),
                        cx,
                    )
                    .unwrap();
                indicators
                    .try_add_indicator(
                        chart,
                        Box::new(Kdj::new(9, 3, 3).unwrap()),
                        PaneId::named("kdj"),
                        cx,
                    )
                    .unwrap();
                chart
                    .try_add_primitive(Box::new(LegendPrimitive::new()), cx)
                    .unwrap();
                chart
                    .try_add_primitive(
                        Box::new(LegendPrimitive::try_new(PaneId::named("macd")).unwrap()),
                        cx,
                    )
                    .unwrap();
                chart
                    .try_add_primitive(
                        Box::new(LegendPrimitive::try_new(PaneId::named("kdj")).unwrap()),
                        cx,
                    )
                    .unwrap();
            });
            (chart, indicators)
        });

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(900.0), px(600.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);

            // 1. Scroll near left edge of initial 120 bars (left_logical = 4.5, no index-0 clamp)
            //    and prepend 120 older bars.
            chart.update(cx, |chart, cx| {
                chart
                    .try_set_visible_time_range(archive[245].timestamp, archive[284].timestamp, cx)
                    .unwrap();
            });
            window.render_frame(cx);
            let before_range = chart.read(cx).visible_time_range().unwrap();

            chart.update(cx, |chart, cx| {
                chart.batch(cx, |chart, cx| {
                    chart.try_prepend_bars(&archive[120..240], cx).unwrap();
                    indicators.try_sync_into(chart, cx).unwrap();
                });
            });
            window.render_frame(cx);
            assert_eq!(chart.read(cx).bar_count(), 240);
            assert_eq!(
                chart.read(cx).visible_time_range().unwrap(),
                before_range,
                "prepending older bars must preserve visible_time_range"
            );

            // 2. Apply multi-day UTC session filter, scroll left (past bar 0), prepend remaining 120 bars.
            let mut day = archive[0].timestamp.div_euclid(86_400_000) * 86_400_000;
            let last_day = archive[359].timestamp.div_euclid(86_400_000) * 86_400_000;
            let mut ranges = Vec::new();
            while day <= last_day {
                ranges.push((day, day + 12 * 3_600_000));
                day += 86_400_000;
            }
            chart.update(cx, |chart, cx| {
                chart.try_set_view_time_ranges(&ranges, cx).unwrap();
            });
            window.render_frame(cx);
            let view_before = chart.read(cx).view_bar_count();
            let (first_vis, last_vis) = chart.read(cx).visible_time_range().unwrap();
            let inner_from = first_vis + 5 * 300_000;
            let mid_ts = inner_from + (last_vis - inner_from) / 2;
            chart.update(cx, |chart, cx| {
                chart
                    .try_set_visible_time_range(inner_from, mid_ts, cx)
                    .unwrap();
            });
            window.render_frame(cx);
            let filtered_range_before = chart.read(cx).visible_time_range().unwrap();

            chart.update(cx, |chart, cx| {
                chart.batch(cx, |chart, cx| {
                    chart.try_prepend_bars(&archive[..120], cx).unwrap();
                    indicators.try_sync_into(chart, cx).unwrap();
                });
            });
            window.render_frame(cx);
            assert_eq!(chart.read(cx).bar_count(), 360);
            assert!(
                chart.read(cx).view_bar_count() > view_before,
                "older bars matching active view_time_ranges must enter view"
            );
            assert_eq!(
                chart.read(cx).visible_time_range().unwrap(),
                filtered_range_before,
                "prepending older bars under active view_time_ranges must preserve visible_time_range"
            );
        })
        .unwrap();
    }
}

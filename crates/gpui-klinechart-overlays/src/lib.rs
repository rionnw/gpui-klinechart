//! `gpui-klinechart-overlays` — official [`gpui_klinechart::Primitive`]
//! overlays built exclusively on the public chart extension surface.
//!
//! Each overlay group is gated behind a default-enabled Cargo feature:
//! - `background`: `BackgroundBandsPrimitive`
//! - `watermark`: `WatermarkPrimitive`
//! - `legend`: `LegendPrimitive` & `LegendLayout`
//! - `price-line`: `PriceLinePrimitive`
//! - `marks`: `MarksPrimitive`
//! - `shapes`: `ShapesPrimitive`, `ShapesInteractionHelper`, & `DrawingTool`
//! - `trading`: `TradingPrimitive`
//! - `extremes`: `ExtremesPrimitive`
//! - `band-fill`: `BandFillPrimitive` & `BandFillSpec`
//! - `volume-profile`: `VolumeProfilePrimitive`, `VolumeProfileStyle`, & `VolumeProfileSnapshot`
//!
//! An optional default-off `serde` feature enables serialization for overlay
//! data and style structs (enabling `gpui-klinechart/serde`).

#![forbid(unsafe_op_in_unsafe_fn)]

mod color;
mod error;
mod stroke;

#[cfg(feature = "background")]
pub mod background;
#[cfg(feature = "band-fill")]
pub mod band_fill;
#[cfg(feature = "extremes")]
pub mod extremes;
#[cfg(feature = "legend")]
pub mod legend;
#[cfg(feature = "marks")]
pub mod marks;
#[cfg(feature = "price-line")]
pub mod price_line;
#[cfg(feature = "shapes")]
pub mod shapes;
#[cfg(feature = "trading")]
pub mod trading;
#[cfg(feature = "volume-profile")]
pub mod volume_profile;
#[cfg(feature = "watermark")]
pub mod watermark;

pub use color::{contrasting_text_color, contrasting_text_color_over};
pub use error::{BandFillId, OverlayError, PriceLineId, ShapeId};

#[cfg(feature = "background")]
pub use background::{BackgroundBand, BackgroundBandsPrimitive};
#[cfg(feature = "band-fill")]
pub use band_fill::{BandFillPrimitive, BandFillSpec};
#[cfg(feature = "extremes")]
pub use extremes::ExtremesPrimitive;
#[cfg(feature = "legend")]
pub use legend::{LegendLayout, LegendPrimitive};
#[cfg(feature = "marks")]
pub use marks::{BarMark, MarkHit, MarkPosition, MarkShape, MarksPrimitive, TimescaleMark};
#[cfg(feature = "price-line")]
pub use price_line::{PriceLineHit, PriceLinePrimitive, PriceLineSpec};
#[cfg(feature = "shapes")]
pub use shapes::{
    DrawingTool, ShapeAnchor, ShapeEntity, ShapeHit, ShapeKind, ShapeStyle,
    ShapesInteractionHelper, ShapesPrimitive,
};
#[cfg(feature = "trading")]
pub use trading::{
    ExecutionMark, OrderLine, PositionLine, TradeSide, TradingHit, TradingPrimitive,
};
#[cfg(feature = "volume-profile")]
pub use volume_profile::{
    VolumeProfileBin, VolumeProfilePlacement, VolumeProfilePrimitive, VolumeProfileScope,
    VolumeProfileSnapshot, VolumeProfileStyle, compute_volume_profile,
};
#[cfg(feature = "watermark")]
pub use watermark::{WatermarkAnchor, WatermarkLine, WatermarkPrimitive};

#[cfg(all(test, feature = "legend"))]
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

    use crate::{LegendLayout, LegendPrimitive};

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

#[cfg(all(
    test,
    feature = "background",
    feature = "watermark",
    feature = "price-line",
    feature = "marks"
))]
mod m3a_entity_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::test::{TestEventExt as _, TestSupportExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
        Render, Styled as _, TestAppContext, Window, div, point, px, size,
    };
    use gpui_klinechart::core::Bar;
    use gpui_klinechart::{ChartStyle, Color, KLineChart, PaneId, PointerAction, PointerEventKind};

    use crate::{
        BackgroundBand, BackgroundBandsPrimitive, BarMark, MarkHit, MarkPosition, MarkShape,
        MarksPrimitive, PriceLineHit, PriceLinePrimitive, PriceLineSpec, TimescaleMark,
        WatermarkLine, WatermarkPrimitive,
    };

    struct Host {
        chart: Entity<KLineChart>,
    }

    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("overlay-host")
                .test_support()
                .size_full()
                .child(self.chart.clone())
        }
    }

    #[gpui_kit::test]
    fn m3a_overlays_render_theme_switch_and_hit_test_end_to_end(cx: &mut TestAppContext) {
        let bars: Vec<Bar> = (0..40)
            .map(|i| {
                let c = 100.0 + i as f64 * 0.5;
                Bar::new(i * 60, c, c + 1.5, c - 1.5, c + 0.2, 1000.0).unwrap()
            })
            .collect();

        let bands = Rc::new(RefCell::new(BackgroundBandsPrimitive::new()));
        bands
            .borrow_mut()
            .try_set_bands(&[BackgroundBand::new(
                bars[5].timestamp,
                bars[15].timestamp,
                Color::rgba(0x58, 0xa6, 0xff, 32),
            )])
            .unwrap();

        let watermark = Rc::new(RefCell::new(WatermarkPrimitive::new()));
        watermark
            .borrow_mut()
            .try_set_lines(vec![WatermarkLine::new("BTCUSDT", 32.0)])
            .unwrap();

        let price_lines = Rc::new(RefCell::new(
            PriceLinePrimitive::try_new(PaneId::Main).unwrap(),
        ));
        let mut pl_spec = PriceLineSpec::new(bars[20].close);
        pl_spec.label = Some("Entry".to_owned());
        pl_spec.include_in_autoscale = true;
        let line_id = price_lines.borrow_mut().try_add(pl_spec).unwrap();

        let marks = Rc::new(RefCell::new(MarksPrimitive::try_new(PaneId::Main).unwrap()));
        marks
            .borrow_mut()
            .try_set_bar_marks(vec![BarMark {
                id: "sig:buy".to_owned(),
                timestamp: bars[25].timestamp,
                position: MarkPosition::BelowBar,
                shape: MarkShape::ArrowUp,
                color: None,
                size: 10.0,
                text: Some("B".to_owned()),
                tooltip: None,
            }])
            .unwrap();
        marks
            .borrow_mut()
            .try_set_timescale_marks(vec![
                TimescaleMark {
                    id: "evt:1".to_owned(),
                    timestamp: bars[20].timestamp,
                    label: "E".to_owned(),
                    color: None,
                    tooltip: Some("Earnings".to_owned()),
                    priority: 5,
                },
                TimescaleMark {
                    id: "evt:2".to_owned(),
                    timestamp: bars[20].timestamp,
                    label: "D".to_owned(),
                    color: None,
                    tooltip: None,
                    priority: 1,
                },
            ])
            .unwrap();

        let hits: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let hits_cb = hits.clone();

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.07, cx).unwrap();
                chart
                    .try_add_primitive(Box::new(bands.clone()), cx)
                    .unwrap();
                chart
                    .try_add_primitive(Box::new(watermark.clone()), cx)
                    .unwrap();
                chart
                    .try_add_primitive(Box::new(price_lines.clone()), cx)
                    .unwrap();
                chart
                    .try_add_primitive(Box::new(marks.clone()), cx)
                    .unwrap();
                chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                    if ev.kind == PointerEventKind::Move
                        && let Some((_, ref hit)) = ev.hit
                    {
                        if let Some(id) = PriceLineHit::parse(hit) {
                            hits_cb.borrow_mut().push(format!("pl:{}", id.get()));
                        } else if let Some(MarkHit::Timescale(id)) = MarkHit::parse(hit) {
                            hits_cb.borrow_mut().push(format!("ts:{id}"));
                        } else if let Some(MarkHit::Bar(id)) = MarkHit::parse(hit) {
                            hits_cb.borrow_mut().push(format!("bar:{id}"));
                        }
                    }
                    PointerAction::Propagate
                })));
            });
            chart
        });

        let window_chart = chart.clone();
        let window = cx.open_window(size(px(800.0), px(600.0)), move |_, _| Host {
            chart: window_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);

            // Light theme switch renders cleanly with semantic fallbacks.
            chart.update(cx, |chart, cx| {
                chart.try_set_style(ChartStyle::light(), cx).unwrap();
            });
            window.render_frame(cx);

            // Sweep across right axis to hit the price line tag.
            for step in 0..30 {
                let y = 40.0 + step as f32 * 16.0;
                window.pointer_move(point(px(760.0), px(y)), None, cx);
            }
            // Sweep along the bottom strip inside the main pane to hit the
            // clustered timescale bubble (higher priority "evt:1" wins).
            for step in 0..40 {
                let x = 20.0 + step as f32 * 18.0;
                window.pointer_move(point(px(x), px(562.0)), None, cx);
            }
            window.render_frame(cx);
        })
        .unwrap();

        assert!(
            hits.borrow()
                .iter()
                .any(|h| h == &format!("pl:{}", line_id.get())),
            "expected right-axis hit on PriceLinePrimitive, got {:?}",
            hits.borrow()
        );
        assert!(
            hits.borrow().iter().any(|h| h == "ts:evt:1"),
            "expected in-plot clustered hit on higher-priority evt:1, got {:?}",
            hits.borrow()
        );
        assert!(
            !hits.borrow().iter().any(|h| h == "ts:evt:2"),
            "lower-priority evt:2 should be clustered under evt:1, got {:?}",
            hits.borrow()
        );
    }
}

#[cfg(all(test, feature = "shapes", feature = "trading"))]
mod m3b_entity_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::test::{TestEventExt as _, TestSupportExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, MouseButton,
        ParentElement as _, Render, Styled as _, TestAppContext, Window, div, point, px, size,
    };
    use gpui_klinechart::core::Bar;
    use gpui_klinechart::{ChartStyle, KLineChart, PaneId, PointerEventKind};

    use crate::{
        ExecutionMark, OrderLine, PositionLine, ShapeAnchor, ShapeEntity, ShapeKind,
        ShapesInteractionHelper, ShapesPrimitive, TradeSide, TradingHit, TradingPrimitive,
    };

    struct Host {
        chart: Entity<KLineChart>,
    }

    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("m3b-host")
                .test_support()
                .size_full()
                .child(self.chart.clone())
        }
    }

    #[gpui_kit::test]
    fn m3b_shapes_drag_prepend_zero_drift_and_trading_hits_work_end_to_end(
        cx: &mut TestAppContext,
    ) {
        let bars: Vec<Bar> = (0..40)
            .map(|i| {
                let c = 100.0 + i as f64 * 0.4;
                Bar::new(1000 + i * 60, c, c + 1.5, c - 1.5, c + 0.2, 1000.0).unwrap()
            })
            .collect();

        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).unwrap(),
        ));
        let ray_id;
        {
            let mut s = shapes.borrow_mut();
            s.try_add(ShapeEntity::new(ShapeKind::TrendLine {
                start: ShapeAnchor::new(bars[5].timestamp, bars[5].low),
                end: ShapeAnchor::new(bars[25].timestamp, bars[25].high),
                extend_left: false,
                extend_right: true,
            }))
            .unwrap();
            ray_id = s
                .try_add(ShapeEntity::new(ShapeKind::HorizontalRay {
                    anchor: ShapeAnchor::new(bars[10].timestamp, bars[20].close),
                }))
                .unwrap();
            s.try_add(ShapeEntity::new(ShapeKind::VerticalLine {
                timestamp: bars[15].timestamp,
            }))
            .unwrap();
            s.try_add(ShapeEntity::new(ShapeKind::Rect {
                start: ShapeAnchor::new(bars[8].timestamp, bars[8].low),
                end: ShapeAnchor::new(bars[18].timestamp, bars[18].high),
                fill_color: None,
                border_color: None,
                border_width: 1.0,
            }))
            .unwrap();
            s.try_add(ShapeEntity::new(ShapeKind::ParallelChannel {
                start: ShapeAnchor::new(bars[10].timestamp, bars[10].low),
                end: ShapeAnchor::new(bars[30].timestamp, bars[30].low),
                offset_price: 4.0,
                fill_color: None,
            }))
            .unwrap();
            s.try_add(ShapeEntity::new(ShapeKind::FibRetracement {
                start: ShapeAnchor::new(bars[5].timestamp, bars[5].low),
                end: ShapeAnchor::new(bars[35].timestamp, bars[35].high),
                levels: vec![0.0, 0.382, 0.5, 0.618, 1.0],
                extend_right: true,
            }))
            .unwrap();
            s.try_add(ShapeEntity::new(ShapeKind::TextCallout {
                anchor: ShapeAnchor::new(bars[22].timestamp, bars[22].high + 1.0),
                text: "Breakout".to_owned(),
                fill_color: None,
            }))
            .unwrap();
            s.set_selected(Some(ray_id));
        }

        let trading = Rc::new(RefCell::new(TradingPrimitive::new()));
        let order_id = "EX:BTC:ORD:77";
        {
            let mut t = trading.borrow_mut();
            t.set_include_in_autoscale(true);
            t.try_upsert_order(OrderLine {
                id: order_id.to_owned(),
                side: TradeSide::Buy,
                price: bars[25].close,
                quantity_text: "0.5".to_owned(),
                label: "LMT".to_owned(),
                color: None,
                draggable: true,
                cancellable: true,
            })
            .unwrap();
            t.try_upsert_position(PositionLine {
                id: "EX:BTC:POS:1".to_owned(),
                side: TradeSide::Buy,
                entry_price: bars[15].close,
                quantity_text: "1.0".to_owned(),
                pnl_text: "+25.0".to_owned(),
                color: None,
                closable: true,
                reversible: true,
            })
            .unwrap();
            t.try_set_executions(vec![ExecutionMark {
                id: "EX:FILL:1".to_owned(),
                timestamp: bars[15].timestamp,
                side: TradeSide::Buy,
                price: bars[15].close,
                quantity_text: "1.0".to_owned(),
                color: None,
            }])
            .unwrap();
        }

        let helper = Rc::new(RefCell::new(ShapesInteractionHelper::new()));
        let trading_hits = Rc::new(RefCell::new(Vec::<String>::new()));

        let shapes_cb = shapes.clone();
        let helper_cb = helper.clone();
        let trading_hits_cb = trading_hits.clone();

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.07, cx).unwrap();
                chart
                    .try_add_primitive(Box::new(shapes.clone()), cx)
                    .unwrap();
                chart
                    .try_add_primitive(Box::new(trading.clone()), cx)
                    .unwrap();
                chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                    if let Some((_, ref hit)) = ev.hit
                        && let Some(th) = TradingHit::parse(hit)
                        && ev.kind == PointerEventKind::Move
                    {
                        match th {
                            TradingHit::OrderBody(id) => {
                                trading_hits_cb.borrow_mut().push(format!("order:{id}"));
                            }
                            TradingHit::PositionBody(id) => {
                                trading_hits_cb.borrow_mut().push(format!("pos:{id}"));
                            }
                            _ => {}
                        }
                    }
                    let mut s = shapes_cb.borrow_mut();
                    helper_cb.borrow_mut().handle_pointer_event(ev, &mut s)
                })));
            });
            chart
        });

        let window_chart = chart.clone();
        let window = cx.open_window(size(px(800.0), px(600.0)), move |_, _| Host {
            chart: window_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);

            // Prepending older history must keep domain anchors untouched (zero drift).
            let older: Vec<Bar> = (1..=5)
                .rev()
                .map(|k| Bar::new(1000 - k * 60, 95.0, 96.0, 94.0, 95.5, 500.0).unwrap())
                .collect();
            chart.update(cx, |chart, cx| {
                chart.try_prepend_bars(&older, cx).unwrap();
                chart.try_set_style(ChartStyle::light(), cx).unwrap();
            });
            window.render_frame(cx);

            let ShapeKind::HorizontalRay { anchor } = shapes.borrow().get(ray_id).unwrap().kind
            else {
                panic!("expected horizontal ray");
            };
            assert_eq!(anchor.timestamp, bars[10].timestamp);

            // Sweep across right axis to hit the order/position price tags (with `:` IDs).
            for step in 0..30 {
                let y = 40.0 + step as f32 * 16.0;
                window.pointer_move(point(px(760.0), px(y)), None, cx);
            }
            window.render_frame(cx);

            // Clicking blank space deselects via ShapesInteractionHelper.
            window.pointer_down(point(px(40.0), px(40.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(40.0), px(40.0)), MouseButton::Left, cx);
            window.render_frame(cx);
        })
        .unwrap();

        assert!(
            trading_hits
                .borrow()
                .iter()
                .any(|h| h == &format!("order:{order_id}")),
            "expected TradingHit on colon-containing order id, got {:?}",
            trading_hits.borrow()
        );
    }

    #[gpui_kit::test]
    fn m3b_shapes_cross_pane_drag_ignores_foreign_pane_price(cx: &mut TestAppContext) {
        use gpui_klinechart::core::ValueSeries;
        use gpui_klinechart::{HistogramStyleOverrides, PointerAction, SeriesAppearance};

        let bars: Vec<Bar> = (0..40)
            .map(|i| {
                let c = 100.0 + i as f64 * 0.4;
                Bar::new(1000 + i * 60, c, c + 1.5, c - 1.5, c + 0.2, 2_000.0).unwrap()
            })
            .collect();
        let initial_price = bars[20].close;

        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).unwrap(),
        ));
        let ray_id = shapes
            .borrow_mut()
            .try_add(ShapeEntity::new(ShapeKind::HorizontalRay {
                anchor: ShapeAnchor::new(bars[5].timestamp, initial_price),
            }))
            .unwrap();
        shapes.borrow_mut().set_selected(Some(ray_id));

        let helper = Rc::new(RefCell::new(ShapesInteractionHelper::new()));
        let move_actions = Rc::new(RefCell::new(Vec::<(Option<PaneId>, PointerAction)>::new()));
        let shapes_cb = shapes.clone();
        let helper_cb = helper.clone();
        let actions_cb = move_actions.clone();

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.07, cx).unwrap();
                let mut vol = ValueSeries::non_negative();
                let pts: Vec<(i64, Option<f64>)> =
                    bars.iter().map(|b| (b.timestamp, Some(b.volume))).collect();
                vol.try_replace_all(&pts).unwrap();
                chart
                    .try_add_series(
                        vol,
                        PaneId::named("volume"),
                        SeriesAppearance::ThemeHistogram {
                            use_candle_colors: true,
                            overrides: HistogramStyleOverrides::default(),
                        },
                        cx,
                    )
                    .unwrap();
                chart
                    .try_add_primitive(Box::new(shapes.clone()), cx)
                    .unwrap();
                chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                    let action = helper_cb
                        .borrow_mut()
                        .handle_pointer_event(ev, &mut shapes_cb.borrow_mut());
                    if ev.kind == PointerEventKind::Move {
                        actions_cb.borrow_mut().push((ev.pane.clone(), action));
                    }
                    action
                })));
            });
            chart
        });

        let window_chart = chart.clone();
        let window = cx.open_window(size(px(800.0), px(600.0)), move |_, _| Host {
            chart: window_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);

            // Find the ray's handle/body in Main pane by sweeping vertically across x = 600.
            let mut grabbed = false;
            for step in 0..40 {
                let y = 40.0 + step as f32 * 8.0;
                window.pointer_down(point(px(600.0), px(y)), MouseButton::Left, cx);
                if helper.borrow().is_dragging() {
                    grabbed = true;
                    break;
                }
                window.pointer_up(point(px(600.0), px(y)), MouseButton::Left, cx);
            }
            assert!(grabbed, "expected to grab HorizontalRay in Main pane");

            // Drag down into the volume subpane (y = 500 in 600px tall window).
            window.pointer_move(point(px(600.0), px(500.0)), Some(MouseButton::Left), cx);
            window.pointer_up(point(px(600.0), px(500.0)), MouseButton::Left, cx);
        })
        .unwrap();

        assert!(
            move_actions
                .borrow()
                .iter()
                .any(|(pane, action)| *pane == Some(PaneId::named("volume"))
                    && *action == PointerAction::Consume),
            "expected cross-pane move into volume subpane to be consumed, got {:?}",
            move_actions.borrow()
        );
        let ShapeKind::HorizontalRay { anchor } = shapes.borrow().get(ray_id).unwrap().kind else {
            panic!("expected horizontal ray");
        };
        assert_eq!(
            anchor.price, initial_price,
            "main-pane shape price must not be corrupted by subpane Y coordinate"
        );
    }
}

#[cfg(all(
    test,
    feature = "background",
    feature = "watermark",
    feature = "legend",
    feature = "price-line",
    feature = "marks",
    feature = "shapes",
    feature = "trading"
))]
mod hit_testable_tests {
    use gpui_klinechart::{PaneId, Primitive};

    use crate::{
        BackgroundBandsPrimitive, LegendPrimitive, MarksPrimitive, PriceLinePrimitive,
        ShapesPrimitive, TradingPrimitive, WatermarkPrimitive,
    };

    #[test]
    fn decorative_overlays_skip_hit_testing_and_interactive_overlays_opt_in() {
        assert!(!BackgroundBandsPrimitive::new().is_hit_testable());
        assert!(!WatermarkPrimitive::new().is_hit_testable());
        assert!(!LegendPrimitive::new().is_hit_testable());

        assert!(
            PriceLinePrimitive::try_new(PaneId::Main)
                .unwrap()
                .is_hit_testable()
        );
        assert!(
            MarksPrimitive::try_new(PaneId::Main)
                .unwrap()
                .is_hit_testable()
        );
        assert!(
            ShapesPrimitive::try_new(PaneId::Main)
                .unwrap()
                .is_hit_testable()
        );
        assert!(TradingPrimitive::new().is_hit_testable());
    }
}

#[cfg(all(test, feature = "price-line", feature = "trading"))]
mod value_axis_tag_avoidance_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::test::{TestEventExt as _, TestSupportExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
        Render, Styled as _, TestAppContext, Window, div, point, px, size,
    };
    use gpui_klinechart::core::Bar;
    use gpui_klinechart::{
        KLineChart, PaneId, PointerAction, PointerEventKind, Primitive, PrimitivePaintContext,
    };

    use crate::{
        OrderLine, PositionLine, PriceLineHit, PriceLinePrimitive, PriceLineSpec, TradeSide,
        TradingHit, TradingPrimitive,
    };

    struct Host {
        chart: Entity<KLineChart>,
    }

    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("axis-tag-host")
                .test_support()
                .size_full()
                .child(self.chart.clone())
        }
    }

    #[gpui_kit::test]
    fn clustered_price_line_and_trading_tags_stay_distinct_and_hittable(cx: &mut TestAppContext) {
        let bars: Vec<Bar> = (0..40)
            .map(|i| {
                let c = 100.0 + i as f64 * 0.5;
                Bar::new(i * 60, c, c + 3.0, c - 3.0, c, 1000.0).unwrap()
            })
            .collect();
        let last_close = bars.last().unwrap().close;

        let price_lines = Rc::new(RefCell::new(
            PriceLinePrimitive::try_new(PaneId::Main).unwrap(),
        ));
        let line_id = price_lines
            .borrow_mut()
            .try_add(PriceLineSpec::new(last_close))
            .unwrap();

        let trading = Rc::new(RefCell::new(TradingPrimitive::new()));
        trading
            .borrow_mut()
            .try_upsert_position(PositionLine {
                id: "pos-1".to_owned(),
                side: TradeSide::Buy,
                entry_price: last_close,
                quantity_text: "1".to_owned(),
                pnl_text: "+0".to_owned(),
                color: None,
                closable: false,
                reversible: false,
            })
            .unwrap();
        trading
            .borrow_mut()
            .try_upsert_order(OrderLine {
                id: "ord-1".to_owned(),
                side: TradeSide::Sell,
                price: last_close,
                quantity_text: "1".to_owned(),
                label: "LMT".to_owned(),
                color: None,
                draggable: true,
                cancellable: false,
            })
            .unwrap();

        struct AxisProbe {
            last_close: f64,
            last_price_y: Rc<RefCell<Option<f64>>>,
            axis_x: Rc<RefCell<Option<f64>>>,
        }
        impl Primitive for AxisProbe {
            fn is_hit_testable(&self) -> bool {
                false
            }
            fn paint_plot(
                &self,
                ctx: &PrimitivePaintContext<'_>,
                _window: &mut Window,
                _cx: &mut gpui_kit::App,
            ) {
                if let Some(y) = ctx.value_to_y(self.last_close) {
                    *self.last_price_y.borrow_mut() = Some(ctx.snap(y));
                }
                let axis = ctx.value_axis_bounds();
                *self.axis_x.borrow_mut() =
                    Some(f32::from(axis.origin.x) as f64 + f32::from(axis.size.width) as f64 * 0.5);
            }
        }

        let last_price_y = Rc::new(RefCell::new(None));
        let axis_x = Rc::new(RefCell::new(None));
        let seen_hits: Rc<RefCell<Vec<(String, f32)>>> = Rc::new(RefCell::new(Vec::new()));
        let seen_cb = seen_hits.clone();

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.1, cx).unwrap();
                chart
                    .try_add_primitive(
                        Box::new(AxisProbe {
                            last_close,
                            last_price_y: last_price_y.clone(),
                            axis_x: axis_x.clone(),
                        }),
                        cx,
                    )
                    .unwrap();
                chart
                    .try_add_primitive(Box::new(price_lines.clone()), cx)
                    .unwrap();
                chart
                    .try_add_primitive(Box::new(trading.clone()), cx)
                    .unwrap();
                chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                    if ev.kind == PointerEventKind::Move
                        && let Some((_, ref hit)) = ev.hit
                    {
                        let tag = if let Some(id) = PriceLineHit::parse(hit) {
                            Some(format!("pl:{}", id.get()))
                        } else {
                            match TradingHit::parse(hit) {
                                Some(TradingHit::PositionBody(id)) => Some(format!("pos:{id}")),
                                Some(TradingHit::OrderBody(id)) => Some(format!("ord:{id}")),
                                _ => None,
                            }
                        };
                        if let Some(tag) = tag {
                            seen_cb
                                .borrow_mut()
                                .push((tag, f32::from(ev.window_position.y)));
                        }
                    }
                    PointerAction::Propagate
                })));
            });
            chart
        });

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(800.0), px(600.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);

            let ax = axis_x.borrow().expect("axis_x captured") as f32;
            let lp_y = last_price_y.borrow().expect("last_price_y captured") as f32;

            // Hovering directly on the built-in last-price pill must NOT hit any overlay tag.
            seen_hits.borrow_mut().clear();
            window.pointer_move(point(px(ax), px(lp_y)), None, cx);
            assert!(
                seen_hits.borrow().is_empty(),
                "expected last-price center ({lp_y}) to stay clear of overlay tags, got {:?}",
                seen_hits.borrow()
            );

            // Sweep every 2px down the right value axis and record average Y per hit tag.
            seen_hits.borrow_mut().clear();
            let mut y = 10.0_f32;
            while y < 560.0 {
                window.pointer_move(point(px(ax), px(y)), None, cx);
                y += 2.0;
            }
        })
        .unwrap();

        let expected = [
            format!("pl:{}", line_id.get()),
            "pos:pos-1".to_owned(),
            "ord:ord-1".to_owned(),
        ];
        let mut centers = Vec::new();
        for name in &expected {
            let ys: Vec<f32> = seen_hits
                .borrow()
                .iter()
                .filter(|(tag, _)| tag == name)
                .map(|(_, y)| *y)
                .collect();
            assert!(
                !ys.is_empty(),
                "expected right-axis hit on {name}, got {:?}",
                seen_hits.borrow()
            );
            let center = (ys.first().copied().unwrap() + ys.last().copied().unwrap()) * 0.5;
            centers.push((name.clone(), center));
        }
        // Every tag center must be separated from the others.
        for i in 0..centers.len() {
            for j in (i + 1)..centers.len() {
                assert!(
                    (centers[i].1 - centers[j].1).abs() >= 18.0,
                    "expected separated hit centers, got {centers:?}"
                );
            }
        }
    }
}

#[cfg(all(
    test,
    feature = "extremes",
    feature = "band-fill",
    feature = "marks",
    feature = "shapes",
    feature = "price-line",
    feature = "trading",
    feature = "legend"
))]
mod batch2_entity_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::test::{TestEventExt as _, TestSupportExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
        Render, Styled as _, TestAppContext, Window, div, point, px, size,
    };
    use gpui_klinechart::core::{Bar, ValueSeries};
    use gpui_klinechart::{
        ChartStyle, Color, KLineChart, LinePattern, LineStyleOverrides, LineType, PaneId,
        PointerAction, SeriesAppearance,
    };

    use crate::{
        BandFillId, BandFillPrimitive, BandFillSpec, BarMark, ExtremesPrimitive, LegendPrimitive,
        MarkPosition, MarkShape, MarksPrimitive, OrderLine, OverlayError, PositionLine,
        PriceLinePrimitive, PriceLineSpec, ShapeAnchor, ShapeEntity, ShapeHit, ShapeKind,
        ShapesPrimitive, TimescaleMark, TradeSide, TradingPrimitive,
    };

    struct Host {
        chart: Entity<KLineChart>,
    }

    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("batch2-host")
                .test_support()
                .size_full()
                .child(self.chart.clone())
        }
    }

    #[gpui_kit::test]
    fn batch2_overlays_render_toggle_and_hit_test_end_to_end(cx: &mut TestAppContext) {
        let bars: Vec<Bar> = (0..40)
            .map(|i| {
                let wave = (i as f64 * 0.28).sin() * 4.0;
                let base = 100.0 + wave;
                Bar::new(
                    1_700_000_000_000 + i * 300_000,
                    base - 0.5,
                    base + 2.2,
                    base - 2.0,
                    base + 0.6,
                    1_000.0 + i as f64 * 30.0,
                )
                .unwrap()
            })
            .collect();
        let last = *bars.last().unwrap();

        let extremes = Rc::new(RefCell::new(ExtremesPrimitive::new()));
        let sub_extremes = Rc::new(RefCell::new(
            ExtremesPrimitive::try_new(PaneId::named("osc")).unwrap(),
        ));
        let band_fill = Rc::new(RefCell::new(
            BandFillPrimitive::try_new(PaneId::Main).unwrap(),
        ));
        let marks = Rc::new(RefCell::new(MarksPrimitive::try_new(PaneId::Main).unwrap()));
        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).unwrap(),
        ));
        let price_lines = Rc::new(RefCell::new(
            PriceLinePrimitive::try_new(PaneId::Main).unwrap(),
        ));
        let trading = Rc::new(RefCell::new(TradingPrimitive::new()));
        let legend = Rc::new(RefCell::new(LegendPrimitive::new()));
        let shape_axis_hits = Rc::new(RefCell::new(Vec::<ShapeHit>::new()));

        let mut band_id_slot = None;
        let mut hline_id_slot = None;
        let mut upper_id_slot = None;
        let mut pivot_id_slot = None;

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |c, cx| {
                c.try_set_bars(&bars, 0.08, cx).unwrap();

                let mut upper = ValueSeries::new();
                let mut lower = ValueSeries::new();
                let mut osc = ValueSeries::new();
                upper
                    .try_replace_all(
                        &bars
                            .iter()
                            .enumerate()
                            .map(|(i, b)| {
                                (b.timestamp, Some(b.close + (i as f64 * 0.25).cos() * 3.0))
                            })
                            .collect::<Vec<_>>(),
                    )
                    .unwrap();
                lower
                    .try_replace_all(
                        &bars
                            .iter()
                            .enumerate()
                            .map(|(i, b)| {
                                (b.timestamp, Some(b.close - (i as f64 * 0.25).cos() * 3.0))
                            })
                            .collect::<Vec<_>>(),
                    )
                    .unwrap();
                osc.try_replace_all(
                    &bars
                        .iter()
                        .enumerate()
                        .map(|(i, b)| (b.timestamp, Some(50.0 + (i as f64 * 0.3).sin() * 20.0)))
                        .collect::<Vec<_>>(),
                )
                .unwrap();

                let mut step_override = LineStyleOverrides::default();
                step_override.line_type = Some(LineType::Step);
                let uid = c
                    .try_add_series(
                        upper,
                        PaneId::Main,
                        SeriesAppearance::ThemeLine {
                            palette_slot: 0,
                            overrides: step_override,
                        },
                        cx,
                    )
                    .unwrap();
                let lid = c
                    .try_add_series(
                        lower,
                        PaneId::Main,
                        SeriesAppearance::ThemeLine {
                            palette_slot: 1,
                            overrides: LineStyleOverrides::default(),
                        },
                        cx,
                    )
                    .unwrap();
                c.try_add_series(
                    osc,
                    PaneId::named("osc"),
                    SeriesAppearance::ThemeLine {
                        palette_slot: 2,
                        overrides: LineStyleOverrides::default(),
                    },
                    cx,
                )
                .unwrap();
                upper_id_slot = Some(uid);

                // Verify BandFillPrimitive CRUD with real SeriesIds.
                {
                    let mut bf = band_fill.borrow_mut();
                    let bid = bf.add(BandFillSpec::new(uid, lid));
                    assert_eq!(bf.len(), 1);
                    assert!(bf.try_set_band_visible(bid, false).unwrap());
                    assert!(bf.try_set_band_visible(bid, true).unwrap());
                    bf.try_update(
                        bid,
                        BandFillSpec::uniform(uid, lid, Color::rgba(0x38, 0xbd, 0xf8, 0x40)),
                    )
                    .unwrap();
                    assert_eq!(
                        bf.try_update(BandFillId(99), BandFillSpec::new(uid, lid)),
                        Err(OverlayError::BandFillNotFound {
                            band_id: BandFillId(99)
                        })
                    );
                    band_id_slot = Some(bid);
                }

                {
                    let mut m = marks.borrow_mut();
                    m.try_set_bar_marks(vec![BarMark {
                        id: "bm-1".to_owned(),
                        timestamp: bars[15].timestamp,
                        position: MarkPosition::BelowBar,
                        shape: MarkShape::ArrowUp,
                        color: None,
                        size: 10.0,
                        text: Some("B".to_owned()),
                        tooltip: Some("Breakout Buy\nVol +120%".to_owned()),
                    }])
                    .unwrap();
                    m.try_set_timescale_marks(vec![TimescaleMark {
                        id: "ts-1".to_owned(),
                        timestamp: bars[25].timestamp,
                        label: "E".to_owned(),
                        color: None,
                        tooltip: Some("Earnings Call\nEPS +0.18".to_owned()),
                        priority: 5,
                    }])
                    .unwrap();
                    m.set_hovered_bar_mark(Some("bm-1".to_owned()));
                }

                {
                    let mut sh = shapes.borrow_mut();
                    sh.set_show_axis_labels(true);
                    let hid = sh
                        .try_add(ShapeEntity::new(ShapeKind::HorizontalLine {
                            price: last.close - 1.5,
                        }))
                        .unwrap();
                    let rid = sh
                        .try_add(ShapeEntity::new(ShapeKind::price_date_range(
                            ShapeAnchor::new(bars[10].timestamp, bars[10].low),
                            ShapeAnchor::new(bars[22].timestamp, bars[22].high),
                        )))
                        .unwrap();
                    sh.set_selected(Some(rid));
                    hline_id_slot = Some(hid);
                }

                {
                    let mut pl = price_lines.borrow_mut();
                    let mut spec = PriceLineSpec::new(last.close + 1.8);
                    spec.label = Some("Pivot".to_owned());
                    pivot_id_slot = Some(pl.try_add(spec).unwrap());
                }

                {
                    let mut tr = trading.borrow_mut();
                    tr.try_upsert_order(OrderLine {
                        id: "ord-1".to_owned(),
                        side: TradeSide::Buy,
                        price: last.close - 3.0,
                        quantity_text: "0.5".to_owned(),
                        label: "LMT".to_owned(),
                        color: None,
                        draggable: true,
                        cancellable: true,
                    })
                    .unwrap();
                    tr.try_upsert_position(PositionLine {
                        id: "pos-1".to_owned(),
                        side: TradeSide::Buy,
                        entry_price: last.close - 0.5,
                        quantity_text: "1.0".to_owned(),
                        pnl_text: "+50".to_owned(),
                        color: None,
                        closable: true,
                        reversible: true,
                    })
                    .unwrap();
                    tr.try_set_executions(vec![crate::ExecutionMark {
                        id: "ex-1".to_owned(),
                        timestamp: bars[20].timestamp,
                        side: TradeSide::Buy,
                        price: bars[20].close,
                        quantity_text: "1.0".to_owned(),
                        color: None,
                    }])
                    .unwrap();
                    tr.try_set_order_line_style(1.5, LinePattern::Solid)
                        .unwrap();
                }

                let hits = shape_axis_hits.clone();
                c.set_on_pointer_event(Some(Rc::new(move |ev| {
                    if let Some((_, hit)) = &ev.hit
                        && let Some(sh) = ShapeHit::parse(hit)
                    {
                        hits.borrow_mut().push(sh);
                    }
                    PointerAction::Propagate
                })));

                c.try_add_primitive(Box::new(band_fill.clone()), cx)
                    .unwrap();
                c.try_add_primitive(Box::new(extremes.clone()), cx).unwrap();
                c.try_add_primitive(Box::new(sub_extremes.clone()), cx)
                    .unwrap();
                c.try_add_primitive(Box::new(marks.clone()), cx).unwrap();
                c.try_add_primitive(Box::new(shapes.clone()), cx).unwrap();
                c.try_add_primitive(Box::new(price_lines.clone()), cx)
                    .unwrap();
                c.try_add_primitive(Box::new(trading.clone()), cx).unwrap();
                c.try_add_primitive(Box::new(legend.clone()), cx).unwrap();
            });
            chart
        });

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(960.0), px(640.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            // Render with every overlay enabled (including bar mark tooltip).
            window.render_frame(cx);

            // Switch to timescale tooltip + light theme + verify shape right-axis hit.
            marks.borrow_mut().set_hovered_bar_mark(None);
            marks
                .borrow_mut()
                .set_hovered_timescale_mark(Some("ts-1".to_owned()));
            chart.update(cx, |c, cx| {
                c.try_set_style(ChartStyle::light(), cx).unwrap();
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);

            // Deselect ruler so only HorizontalLine emits an axis tag, then sweep right axis.
            shapes.borrow_mut().set_selected(None);
            price_lines
                .borrow_mut()
                .try_set_visible(pivot_id_slot.unwrap(), false)
                .unwrap();
            trading.borrow_mut().set_show_orders(false);
            trading.borrow_mut().set_show_positions(false);
            trading.borrow_mut().set_show_executions(false);
            chart.update(cx, |c, cx| {
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);

            let rects = chart.read(cx).pane_rects().unwrap();
            let main_rect = rects.into_iter().find(|(id, _)| id.is_main()).unwrap().1;
            let axis_x = f32::from(main_rect.origin.x + main_rect.size.width) + 20.0;
            shape_axis_hits.borrow_mut().clear();
            let mut y = f32::from(main_rect.origin.y) + 4.0;
            let end_y = f32::from(main_rect.origin.y + main_rect.size.height) - 4.0;
            while y <= end_y {
                window.pointer_move(point(px(axis_x), px(y)), None, cx);
                y += 4.0;
            }
            assert!(
                shape_axis_hits
                    .borrow()
                    .iter()
                    .any(|h| matches!(h, ShapeHit::Body(id) if Some(*id) == hline_id_slot)),
                "expected right-axis hit on HorizontalLine, got {:?}",
                shape_axis_hits.borrow()
            );

            // Hiding main series & referenced band series renders cleanly without panicking.
            extremes.borrow_mut().set_show_high(false);
            band_fill
                .borrow_mut()
                .remove(band_id_slot.unwrap())
                .unwrap();
            chart.update(cx, |c, cx| {
                assert!(c.set_main_series_visible(false, cx));
                assert!(
                    c.try_set_series_visible(upper_id_slot.unwrap(), false, cx)
                        .unwrap()
                );
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn showcase_pointer_and_key_drawing_flows_never_double_borrow(cx: &mut TestAppContext) {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
        enum Tool {
            #[default]
            Select,
            HorizontalLine,
            PriceDateRange,
            TrendLine,
        }
        #[derive(Debug, Clone, Copy)]
        struct Draft {
            shape_id: crate::ShapeId,
            tool: Tool,
            start: ShapeAnchor,
        }
        #[derive(Default)]
        struct UiState {
            tool: Tool,
            draft: Option<Draft>,
        }

        let bars: Vec<Bar> = (0..60)
            .map(|i| {
                let c = 100.0 + (i as f64 * 0.2).sin() * 3.0;
                Bar::new(
                    1_700_000_000_000 + i * 300_000,
                    c - 0.3,
                    c + 1.5,
                    c - 1.5,
                    c,
                    900.0,
                )
                .unwrap()
            })
            .collect();
        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).unwrap(),
        ));
        let marks = Rc::new(RefCell::new(MarksPrimitive::try_new(PaneId::Main).unwrap()));
        let trading = Rc::new(RefCell::new(TradingPrimitive::new()));
        let ui = Rc::new(RefCell::new(UiState::default()));
        let actions = Rc::new(RefCell::new(Vec::<(
            gpui_klinechart::PointerEventKind,
            PointerAction,
        )>::new()));

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |c, cx| {
                c.try_set_bars(&bars, 0.08, cx).unwrap();
                c.try_add_primitive(Box::new(marks.clone()), cx).unwrap();
                c.try_add_primitive(Box::new(shapes.clone()), cx).unwrap();
                c.try_add_primitive(Box::new(trading.clone()), cx).unwrap();

                let shapes_ptr = shapes.clone();
                let ui_ptr = ui.clone();
                let actions_ptr = actions.clone();
                c.set_on_pointer_event(Some(Rc::new(move |ev| {
                    let (tool, draft) = {
                        let st = ui_ptr.borrow();
                        (st.tool, st.draft)
                    };
                    let action = if tool != Tool::Select || draft.is_some() {
                        match ev.kind {
                            gpui_klinechart::PointerEventKind::Down
                                if ev.button == Some(gpui_kit::MouseButton::Left) =>
                            {
                                if draft.is_some() {
                                    ui_ptr.borrow_mut().draft = None;
                                    ui_ptr.borrow_mut().tool = Tool::Select;
                                    PointerAction::Consume
                                } else if ev.pane.as_ref() == Some(&PaneId::Main)
                                    && let (Some(ts), Some(price)) = (ev.timestamp, ev.value)
                                    && price.is_finite()
                                {
                                    if tool == Tool::HorizontalLine {
                                        let entity =
                                            ShapeEntity::new(ShapeKind::HorizontalLine { price });
                                        let _ = shapes_ptr.borrow_mut().try_add_selected(entity);
                                        ui_ptr.borrow_mut().tool = Tool::Select;
                                        PointerAction::Consume
                                    } else {
                                        let start = ShapeAnchor::new(ts, price);
                                        let kind = if tool == Tool::PriceDateRange {
                                            ShapeKind::price_date_range(start, start)
                                        } else {
                                            ShapeKind::TrendLine {
                                                start,
                                                end: start,
                                                extend_left: false,
                                                extend_right: false,
                                            }
                                        };
                                        let added = shapes_ptr
                                            .borrow_mut()
                                            .try_add_selected(ShapeEntity::new(kind));
                                        if let Ok(shape_id) = added {
                                            ui_ptr.borrow_mut().draft = Some(Draft {
                                                shape_id,
                                                tool,
                                                start,
                                            });
                                            PointerAction::Consume
                                        } else {
                                            PointerAction::Propagate
                                        }
                                    }
                                } else {
                                    PointerAction::Propagate
                                }
                            }
                            gpui_klinechart::PointerEventKind::Up if draft.is_some() => {
                                PointerAction::Consume
                            }
                            gpui_klinechart::PointerEventKind::Move if draft.is_some() => {
                                if let Some(d) = draft
                                    && let (Some(ts), Some(price)) = (ev.timestamp, ev.value)
                                    && price.is_finite()
                                {
                                    let end = ShapeAnchor::new(ts, price);
                                    let kind = if d.tool == Tool::PriceDateRange {
                                        ShapeKind::price_date_range(d.start, end)
                                    } else {
                                        ShapeKind::TrendLine {
                                            start: d.start,
                                            end,
                                            extend_left: false,
                                            extend_right: false,
                                        }
                                    };
                                    let _ = shapes_ptr
                                        .borrow_mut()
                                        .try_update(d.shape_id, ShapeEntity::new(kind));
                                    PointerAction::PropagateAndRepaint
                                } else {
                                    PointerAction::Propagate
                                }
                            }
                            _ => PointerAction::Propagate,
                        }
                    } else {
                        PointerAction::Propagate
                    };
                    actions_ptr.borrow_mut().push((ev.kind, action));
                    action
                })));

                let shapes_key = shapes.clone();
                let ui_key = ui.clone();
                c.set_on_key_down(Some(Rc::new(move |ev| match ev.keystroke.key.as_str() {
                    "escape" => {
                        let draft = ui_key.borrow_mut().draft.take();
                        if let Some(d) = draft {
                            shapes_key.borrow_mut().remove(d.shape_id);
                            ui_key.borrow_mut().tool = Tool::Select;
                            return true;
                        }
                        if shapes_key.borrow().selected().is_some() {
                            shapes_key.borrow_mut().set_selected(None);
                            return true;
                        }
                        false
                    }
                    "delete" | "backspace" => {
                        let selected = shapes_key.borrow().selected();
                        if let Some(id) = selected {
                            shapes_key.borrow_mut().remove(id);
                            return true;
                        }
                        false
                    }
                    _ => false,
                })));
            });
            chart
        });

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(960.0), px(640.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);

            // 1. + H-Line click places and selects atomically without double-borrow panic.
            ui.borrow_mut().tool = Tool::HorizontalLine;
            window.pointer_down(point(px(320.0), px(220.0)), gpui_kit::MouseButton::Left, cx);
            window.pointer_up(point(px(320.0), px(220.0)), gpui_kit::MouseButton::Left, cx);
            window.render_frame(cx);
            assert_eq!(shapes.borrow().len(), 1);
            let h_id = shapes
                .borrow()
                .selected()
                .expect("H-Line should be selected");
            assert!(matches!(
                shapes.borrow().get(h_id).unwrap().kind,
                ShapeKind::HorizontalLine { .. }
            ));

            // 2. + Ruler Click -> Move -> Click commits, and Move returns PropagateAndRepaint.
            actions.borrow_mut().clear();
            ui.borrow_mut().tool = Tool::PriceDateRange;
            window.pointer_down(point(px(220.0), px(260.0)), gpui_kit::MouseButton::Left, cx);
            window.pointer_up(point(px(220.0), px(260.0)), gpui_kit::MouseButton::Left, cx);
            window.pointer_move(point(px(420.0), px(180.0)), None, cx);
            assert!(
                actions.borrow().iter().any(|&(k, a)| {
                    k == gpui_klinechart::PointerEventKind::Move
                        && a == PointerAction::PropagateAndRepaint
                }),
                "draft Move must return PropagateAndRepaint so crosshair keeps tracking, got {:?}",
                actions.borrow()
            );
            window.pointer_down(point(px(420.0), px(180.0)), gpui_kit::MouseButton::Left, cx);
            window.pointer_up(point(px(420.0), px(180.0)), gpui_kit::MouseButton::Left, cx);
            window.render_frame(cx);
            assert_eq!(shapes.borrow().len(), 2);
            let ruler_id = shapes
                .borrow()
                .selected()
                .expect("Ruler should be selected");
            assert!(matches!(
                shapes.borrow().get(ruler_id).unwrap().kind,
                ShapeKind::PriceDateRange { .. }
            ));

            // 3. + Trend Click -> Move -> Esc cancels draft cleanly.
            actions.borrow_mut().clear();
            ui.borrow_mut().tool = Tool::TrendLine;
            window.pointer_down(point(px(240.0), px(300.0)), gpui_kit::MouseButton::Left, cx);
            window.pointer_up(point(px(240.0), px(300.0)), gpui_kit::MouseButton::Left, cx);
            window.pointer_move(point(px(460.0), px(240.0)), None, cx);
            assert!(
                actions.borrow().iter().any(|&(k, a)| {
                    k == gpui_klinechart::PointerEventKind::Move
                        && a == PointerAction::PropagateAndRepaint
                }),
                "trend draft Move must return PropagateAndRepaint"
            );
            assert_eq!(shapes.borrow().len(), 3);
            window.key_down("escape", false, cx);
            window.render_frame(cx);
            assert_eq!(shapes.borrow().len(), 2, "Esc must remove active draft");

            // 4. + Trend Click -> Move -> Click commits, then Delete removes selected shape.
            ui.borrow_mut().tool = Tool::TrendLine;
            window.pointer_down(point(px(260.0), px(310.0)), gpui_kit::MouseButton::Left, cx);
            window.pointer_up(point(px(260.0), px(310.0)), gpui_kit::MouseButton::Left, cx);
            window.pointer_move(point(px(480.0), px(210.0)), None, cx);
            window.pointer_down(point(px(480.0), px(210.0)), gpui_kit::MouseButton::Left, cx);
            window.pointer_up(point(px(480.0), px(210.0)), gpui_kit::MouseButton::Left, cx);
            window.render_frame(cx);
            assert_eq!(shapes.borrow().len(), 3);
            assert!(matches!(
                shapes
                    .borrow()
                    .get(shapes.borrow().selected().unwrap())
                    .unwrap()
                    .kind,
                ShapeKind::TrendLine { .. }
            ));
            window.key_down("delete", false, cx);
            window.render_frame(cx);
            assert_eq!(
                shapes.borrow().len(),
                2,
                "Delete must remove selected shape"
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn showcase_vertical_drag_subpane_stability_diagnostic(cx: &mut TestAppContext) {
        use gpui_kit::{InputEvent as _, MouseButton, ScrollDelta, ScrollEvent};
        use gpui_klinechart::BarColorOverride;
        use gpui_klinechart::core::Bar;
        use gpui_klinechart_indicators::{Boll, IndicatorOverlayController, Rsi, Volume, Vwap};

        use crate::{
            BackgroundBand, BackgroundBandsPrimitive, ExecutionMark, WatermarkLine,
            WatermarkPrimitive,
        };

        struct ToolbarHost {
            chart: Entity<KLineChart>,
        }
        impl Render for ToolbarHost {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                div()
                    .id("diag-host")
                    .test_support()
                    .flex()
                    .flex_col()
                    .size_full()
                    .child(div().h(px(95.0)).w_full())
                    .child(div().flex_1().min_h_0().w_full().child(self.chart.clone()))
            }
        }

        fn next_rand(state: &mut u64) -> f64 {
            *state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let unit = ((*state >> 33) as f64) / ((1_u64 << 31) as f64);
            unit * 2.0 - 1.0
        }

        let bar_period = 300_000_i64;
        let mut rng = 0x51a7_c0de_cafe_2026_u64;
        let mut price = 104.0_f64;
        let mut bars = Vec::with_capacity(180);
        for i in 0..180 {
            let open = price;
            let drift = (i as f64 * 0.08).sin() * 0.35;
            let close = (open + drift + next_rand(&mut rng) * 1.1).clamp(92.0, 126.0);
            let high = open.max(close) + (next_rand(&mut rng).abs() * 0.7 + 0.15);
            let low = open.min(close) - (next_rand(&mut rng).abs() * 0.7 + 0.15);
            let volume = 500.0 + next_rand(&mut rng).abs() * 1_650.0;
            bars.push(
                Bar::new(
                    1_764_518_400_000_i64 + i as i64 * bar_period,
                    open,
                    high,
                    low,
                    close,
                    volume,
                )
                .unwrap(),
            );
            price = close;
        }
        let last = *bars.last().unwrap();

        let bg_bands = Rc::new(RefCell::new(BackgroundBandsPrimitive::new()));
        bg_bands
            .borrow_mut()
            .try_set_bands(&[
                BackgroundBand::new(
                    bars[25].timestamp,
                    bars[60].timestamp,
                    Color::rgba(0x58, 0xa6, 0xff, 20),
                ),
                BackgroundBand::new(
                    bars[110].timestamp,
                    bars[150].timestamp,
                    Color::rgba(0x26, 0xa6, 0x9a, 18),
                ),
            ])
            .unwrap();
        let watermark = Rc::new(RefCell::new(WatermarkPrimitive::new()));
        watermark
            .borrow_mut()
            .try_set_lines(vec![
                WatermarkLine::new("BTCUSDT · 5m", 34.0),
                WatermarkLine::new("Pro Features Showcase", 14.0),
            ])
            .unwrap();
        let band_fill = Rc::new(RefCell::new(
            BandFillPrimitive::try_new(PaneId::Main).unwrap(),
        ));
        let extremes = Rc::new(RefCell::new(ExtremesPrimitive::new()));
        let rsi_extremes = Rc::new(RefCell::new(
            ExtremesPrimitive::try_new(PaneId::named("rsi")).unwrap(),
        ));
        let marks = Rc::new(RefCell::new(MarksPrimitive::try_new(PaneId::Main).unwrap()));
        marks
            .borrow_mut()
            .try_set_bar_marks(vec![BarMark {
                id: "sig:buy-1".to_owned(),
                timestamp: bars[95].timestamp,
                position: MarkPosition::BelowBar,
                shape: MarkShape::ArrowUp,
                color: None,
                size: 11.0,
                text: Some("BUY".to_owned()),
                tooltip: Some("Breakout".to_owned()),
            }])
            .unwrap();
        marks
            .borrow_mut()
            .try_set_timescale_marks(vec![TimescaleMark {
                id: "evt:earnings".to_owned(),
                timestamp: bars[105].timestamp,
                label: "E".to_owned(),
                color: None,
                tooltip: Some("Earnings".to_owned()),
                priority: 5,
            }])
            .unwrap();
        let price_lines = Rc::new(RefCell::new(
            PriceLinePrimitive::try_new(PaneId::Main).unwrap(),
        ));
        price_lines
            .borrow_mut()
            .try_add(PriceLineSpec::new(bars[130].close + 1.8))
            .unwrap();
        let rsi_lines = Rc::new(RefCell::new(
            PriceLinePrimitive::try_new(PaneId::named("rsi")).unwrap(),
        ));
        rsi_lines
            .borrow_mut()
            .try_add(PriceLineSpec::new(70.0))
            .unwrap();
        rsi_lines
            .borrow_mut()
            .try_add(PriceLineSpec::new(30.0))
            .unwrap();
        let trading = Rc::new(RefCell::new(TradingPrimitive::new()));
        trading
            .borrow_mut()
            .try_upsert_order(OrderLine {
                id: "ord:1".to_owned(),
                side: TradeSide::Buy,
                price: last.close - 2.6,
                quantity_text: "0.50".to_owned(),
                label: "LMT".to_owned(),
                color: None,
                draggable: true,
                cancellable: true,
            })
            .unwrap();
        trading
            .borrow_mut()
            .try_upsert_position(PositionLine {
                id: "pos:1".to_owned(),
                side: TradeSide::Buy,
                entry_price: last.close - 0.9,
                quantity_text: "1.00".to_owned(),
                pnl_text: "+240".to_owned(),
                color: None,
                closable: true,
                reversible: true,
            })
            .unwrap();
        trading
            .borrow_mut()
            .try_set_executions(vec![ExecutionMark {
                id: "exec:1".to_owned(),
                timestamp: bars[118].timestamp,
                side: TradeSide::Buy,
                price: bars[118].low + 0.2,
                quantity_text: "0.50".to_owned(),
                color: None,
            }])
            .unwrap();
        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).unwrap(),
        ));
        {
            let mut s = shapes.borrow_mut();
            s.set_show_axis_labels(true);
            s.try_add(ShapeEntity::new(ShapeKind::HorizontalLine {
                price: bars[125].low - 0.4,
            }))
            .unwrap();
            s.try_add(ShapeEntity::new(ShapeKind::price_date_range(
                ShapeAnchor::new(bars[115].timestamp, bars[115].low),
                ShapeAnchor::new(bars[142].timestamp, bars[142].high),
            )))
            .unwrap();
            s.try_add(ShapeEntity::new(ShapeKind::TrendLine {
                start: ShapeAnchor::new(bars[135].timestamp, bars[135].low),
                end: ShapeAnchor::new(bars[168].timestamp, bars[168].close),
                extend_left: false,
                extend_right: true,
            }))
            .unwrap();
        }
        let main_legend = Rc::new(RefCell::new(LegendPrimitive::new()));
        let vol_legend = Rc::new(RefCell::new(
            LegendPrimitive::try_new(PaneId::named("volume")).unwrap(),
        ));
        let rsi_legend = Rc::new(RefCell::new(
            LegendPrimitive::try_new(PaneId::named("rsi")).unwrap(),
        ));

        let mut indicators = IndicatorOverlayController::new();
        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |c, cx| {
                c.try_set_bars(&bars, 0.08, cx).unwrap();
                let gold = BarColorOverride::solid(Color::from_rgb_hex(0xf59e0b));
                let cyan = BarColorOverride::solid(Color::from_rgb_hex(0x06b6d4));
                let bar_colors = bars
                    .iter()
                    .map(|b| {
                        if b.volume > 1_850.0 {
                            Some(if b.close >= b.open { gold } else { cyan })
                        } else {
                            None
                        }
                    })
                    .collect();
                c.try_set_bar_colors(bar_colors, cx).unwrap();
                c.set_last_price_subtitle(Some("04:59".to_owned()), cx);

                let boll_id = indicators
                    .try_add_indicator(c, Box::new(Boll::new(20, 2.0).unwrap()), PaneId::Main, cx)
                    .unwrap();
                let vwap_id = indicators
                    .try_add_indicator(c, Box::new(Vwap::new()), PaneId::Main, cx)
                    .unwrap();
                let mut vwap_override = LineStyleOverrides::default();
                vwap_override.width = Some(2.0);
                vwap_override.line_type = Some(LineType::Step);
                indicators
                    .try_set_plot_appearance(
                        c,
                        vwap_id,
                        "vwap",
                        SeriesAppearance::ThemeLine {
                            palette_slot: 2,
                            overrides: vwap_override,
                        },
                        cx,
                    )
                    .unwrap();
                indicators
                    .try_add_indicator(c, Box::new(Volume::new()), PaneId::named("volume"), cx)
                    .unwrap();
                indicators
                    .try_add_indicator(c, Box::new(Rsi::new(14).unwrap()), PaneId::named("rsi"), cx)
                    .unwrap();
                c.try_set_pane_range(&PaneId::named("rsi"), 0.0, 100.0, cx)
                    .unwrap();

                let boll_upper = indicators.series_id(boll_id, "upper").unwrap();
                let boll_lower = indicators.series_id(boll_id, "lower").unwrap();
                band_fill
                    .borrow_mut()
                    .add(BandFillSpec::new(boll_upper, boll_lower));

                c.try_add_primitive(Box::new(bg_bands), cx).unwrap();
                c.try_add_primitive(Box::new(watermark), cx).unwrap();
                c.try_add_primitive(Box::new(band_fill), cx).unwrap();
                c.try_add_primitive(Box::new(extremes), cx).unwrap();
                c.try_add_primitive(Box::new(rsi_extremes), cx).unwrap();
                c.try_add_primitive(Box::new(rsi_lines), cx).unwrap();
                c.try_add_primitive(Box::new(price_lines), cx).unwrap();
                c.try_add_primitive(Box::new(marks), cx).unwrap();
                c.try_add_primitive(Box::new(shapes), cx).unwrap();
                c.try_add_primitive(Box::new(trading), cx).unwrap();
                c.try_add_primitive(Box::new(main_legend), cx).unwrap();
                c.try_add_primitive(Box::new(vol_legend), cx).unwrap();
                c.try_add_primitive(Box::new(rsi_legend), cx).unwrap();
            });
            chart
        });

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(1280.0), px(800.0)), move |_, _| ToolbarHost {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();

        #[derive(Debug, Clone)]
        struct FrameSnap {
            main_y: (f32, f32),
            vol_y: (f32, f32),
            rsi_y: (f32, f32),
            axis_w: f32,
            vol_range: (f64, f64),
            rsi_range: (f64, f64),
            vol_quads: usize,
            rsi_quads: usize,
            main_bleed_into_sub: usize,
            unmasked_sub_overlaps: usize,
            vol_quad_y_span: (f32, f32),
        }

        let sample = |window: &mut Window, cx: &mut gpui_kit::App| -> FrameSnap {
            window.render_frame(cx);
            let sf = window.scale_factor();
            let rects = chart.read(cx).pane_rects().unwrap();
            let get = |id: PaneId| {
                rects
                    .iter()
                    .find(|(p, _)| *p == id)
                    .map(|(_, b)| *b)
                    .unwrap()
            };
            let main_b = get(PaneId::Main);
            let vol_b = get(PaneId::named("volume"));
            let rsi_b = get(PaneId::named("rsi"));
            let plot_right = f32::from(main_b.origin.x + main_b.size.width);
            let axis_w = 1280.0 - plot_right;
            let main_top = f32::from(main_b.origin.y);
            let main_bot = main_top + f32::from(main_b.size.height);
            let vol_top = f32::from(vol_b.origin.y);
            let vol_bot = vol_top + f32::from(vol_b.size.height);
            let rsi_top = f32::from(rsi_b.origin.y);
            let rsi_bot = rsi_top + f32::from(rsi_b.size.height);

            let mut vol_quads = 0usize;
            let mut rsi_quads = 0usize;
            let mut main_bleed_into_sub = 0usize;
            let mut unmasked_sub_overlaps = 0usize;
            let mut vol_min_y = f32::INFINITY;
            let mut vol_max_y = f32::NEG_INFINITY;

            for q in window.painted_quads() {
                let qx = q.bounds.origin.x.0 / sf;
                let qw = q.bounds.size.width.0 / sf;
                let qy = q.bounds.origin.y.0 / sf;
                let qh = q.bounds.size.height.0 / sf;
                let q_bot = qy + qh;
                let my = q.content_mask.bounds.origin.y.0 / sf;
                let mh = q.content_mask.bounds.size.height.0 / sf;
                let m_bot = my + mh;

                // Ignore full-window background / plot-panel / value-axis column.
                let is_full_pane_bg = qw >= plot_right - 1.0 && qh >= 20.0;
                if is_full_pane_bg || qx >= plot_right - 0.5 {
                    continue;
                }
                let is_vol_mask = (my - vol_top).abs() < 1.5 && (m_bot - vol_bot).abs() < 1.5;
                let is_rsi_mask = (my - rsi_top).abs() < 1.5 && (m_bot - rsi_bot).abs() < 1.5;
                let is_main_mask = (my - main_top).abs() < 1.5 && (m_bot - main_bot).abs() < 1.5;
                let is_stack_mask = (my - main_top).abs() < 1.5 && (m_bot - rsi_bot).abs() < 1.5;
                // GPUI splits rounded/bordered quads (e.g. Legend rows and swatches) into
                // interior + edge strips whose content_mask is narrowed inside the owning pane.
                let in_vol_mask = my >= vol_top - 1.5 && m_bot <= vol_bot + 1.5;
                let in_rsi_mask = my >= rsi_top - 1.5 && m_bot <= rsi_bot + 1.5;
                let in_main_mask = my >= main_top - 1.5 && m_bot <= main_bot + 1.5;
                if is_vol_mask {
                    vol_quads += 1;
                    vol_min_y = vol_min_y.min(qy);
                    vol_max_y = vol_max_y.max(q_bot);
                } else if is_rsi_mask {
                    rsi_quads += 1;
                } else if is_main_mask || in_main_mask {
                    if m_bot > vol_top + 1.5 {
                        main_bleed_into_sub += 1;
                    }
                } else if !in_vol_mask
                    && !in_rsi_mask
                    && !is_stack_mask
                    && qy >= vol_top
                    && q_bot <= rsi_bot
                    && qh > 2.0
                    && qw < plot_right - 2.0
                {
                    unmasked_sub_overlaps += 1;
                }
            }

            FrameSnap {
                main_y: (main_top, main_bot),
                vol_y: (vol_top, vol_bot),
                rsi_y: (rsi_top, rsi_bot),
                axis_w,
                vol_range: chart
                    .read(cx)
                    .pane_scale_range(&PaneId::named("volume"))
                    .unwrap(),
                rsi_range: chart
                    .read(cx)
                    .pane_scale_range(&PaneId::named("rsi"))
                    .unwrap(),
                vol_quads,
                rsi_quads,
                main_bleed_into_sub,
                unmasked_sub_overlaps,
                vol_quad_y_span: (vol_min_y, vol_max_y),
            }
        };

        win.update(cx, |_, window, cx| {
            let base = sample(window, cx);
            assert!(
                (base.main_y.0 - 95.0).abs() < 1.0,
                "expected toolbar offset ~95px, got {:?}",
                base.main_y
            );
            assert!(
                base.vol_quads > 20,
                "expected volume histogram quads, got {}",
                base.vol_quads
            );
            assert_eq!(base.main_bleed_into_sub, 0);
            assert_eq!(base.unmasked_sub_overlaps, 0);

            let run_drag = |_name: &str,
                            start: (f32, f32),
                            steps: &[(f32, f32)],
                            tick_every: Option<usize>,
                            window: &mut Window,
                            cx: &mut gpui_kit::App,
                            indicators: &mut IndicatorOverlayController,
                            rng: &mut u64|
             -> Vec<FrameSnap> {
                let mut snaps = Vec::new();
                window.pointer_down(point(px(start.0), px(start.1)), MouseButton::Left, cx);
                for (i, &(dx, dy)) in steps.iter().enumerate() {
                    if let Some(n) = tick_every
                        && (i + 1) % n == 0
                    {
                        let last = chart.read(cx).last_bar().unwrap();
                        let close = (last.close + next_rand(rng) * 0.5).clamp(90.0, 128.0);
                        let bar = Bar::new(
                            last.timestamp,
                            last.open,
                            last.high.max(close),
                            last.low.min(close),
                            close,
                            last.volume + 35.0,
                        )
                        .unwrap();
                        chart.update(cx, |c, cx| {
                            c.batch(cx, |c, cx| {
                                let _ = c.try_upsert_last(bar, cx);
                                let _ = indicators.try_sync_into(c, cx);
                                c.set_last_price_subtitle(
                                    Some(format!("04:{:02}", 59 - (i % 50))),
                                    cx,
                                );
                            });
                        });
                    }
                    window.pointer_move(
                        point(px(start.0 + dx), px(start.1 + dy)),
                        Some(MouseButton::Left),
                        cx,
                    );
                    snaps.push(sample(window, cx));
                }
                let last_pt = steps.last().copied().unwrap_or((0.0, 0.0));
                window.pointer_up(
                    point(px(start.0 + last_pt.0), px(start.1 + last_pt.1)),
                    MouseButton::Left,
                    cx,
                );
                let after = sample(window, cx);
                let _ = (after.vol_range, after.rsi_range, after.axis_w);
                snaps
            };

            let vert_steps: Vec<(f32, f32)> = (1..=24)
                .map(|i| (0.0, (i as f32 * 0.35).sin() * 140.0))
                .collect();
            let jitter_steps: Vec<(f32, f32)> = (1..=24)
                .map(|i| {
                    (
                        (i as f32 * 1.7).sin() * 3.0,
                        (i as f32 * 0.35).sin() * 140.0,
                    )
                })
                .collect();

            let main_mid = (600.0, (base.main_y.0 + base.main_y.1) * 0.5);
            let vol_mid = (600.0, (base.vol_y.0 + base.vol_y.1) * 0.5);
            let rsi_mid = (600.0, (base.rsi_y.0 + base.rsi_y.1) * 0.5);
            let axis_x = 1280.0 - base.axis_w * 0.5;

            // G1: Left-drag vertically in Main (auto_scale = true), pure & jittered.
            let g1 = run_drag(
                "G1a_main_auto_vert",
                main_mid,
                &vert_steps,
                None,
                window,
                cx,
                &mut indicators,
                &mut rng,
            );
            let g1j = run_drag(
                "G1b_main_auto_jitter",
                main_mid,
                &jitter_steps,
                None,
                window,
                cx,
                &mut indicators,
                &mut rng,
            );
            for snap in g1.iter().chain(&g1j) {
                assert_eq!(snap.main_bleed_into_sub, 0);
                assert_eq!(snap.unmasked_sub_overlaps, 0);
                assert_eq!(snap.vol_quads, base.vol_quads);
                assert_eq!(snap.rsi_quads, base.rsi_quads);
                assert_eq!(snap.vol_range, base.vol_range);
                assert_eq!(snap.rsi_range, base.rsi_range);
                assert!((snap.axis_w - base.axis_w).abs() < 1e-3);
                assert!((snap.vol_y.0 - base.vol_y.0).abs() < 1e-3);
                assert!((snap.vol_y.1 - base.vol_y.1).abs() < 1e-3);
            }

            // G2: Scale Main right axis to disable auto_scale, then drag Main vertically past bottom.
            let _ = run_drag(
                "G2_pre_scale_main_axis",
                (axis_x, main_mid.1),
                &[(0.0, -40.0), (0.0, -80.0)],
                None,
                window,
                cx,
                &mut indicators,
                &mut rng,
            );
            let down_past: Vec<(f32, f32)> = (1..=20).map(|i| (0.0, i as f32 * 18.0)).collect();
            let g2 = run_drag(
                "G2_main_manual_vert",
                main_mid,
                &down_past,
                None,
                window,
                cx,
                &mut indicators,
                &mut rng,
            );
            for snap in &g2 {
                assert_eq!(snap.main_bleed_into_sub, 0);
                assert_eq!(snap.unmasked_sub_overlaps, 0);
                assert_eq!(snap.vol_quads, base.vol_quads);
                assert_eq!(snap.rsi_quads, base.rsi_quads);
                assert_eq!(snap.vol_range, base.vol_range);
                assert_eq!(snap.rsi_range, base.rsi_range);
            }

            // G3: Left-drag vertically in volume (auto_scale = true, zero-locked).
            let g3 = run_drag(
                "G3_vol_vert_jitter",
                vol_mid,
                &jitter_steps,
                None,
                window,
                cx,
                &mut indicators,
                &mut rng,
            );
            for snap in &g3 {
                assert_eq!(snap.main_bleed_into_sub, 0);
                assert_eq!(snap.unmasked_sub_overlaps, 0);
                assert_eq!(snap.vol_quads, base.vol_quads);
                assert_eq!(snap.vol_range, base.vol_range);
            }

            // G4: Left-drag vertically in rsi (auto_scale = false, pan across 0..100).
            let rsi_pan: Vec<(f32, f32)> = (1..=24)
                .map(|i| (0.0, (i as f32 * 0.4).sin() * 120.0))
                .collect();
            let g4 = run_drag(
                "G4_rsi_manual_vert",
                rsi_mid,
                &rsi_pan,
                None,
                window,
                cx,
                &mut indicators,
                &mut rng,
            );
            for snap in &g4 {
                assert_eq!(snap.main_bleed_into_sub, 0);
                assert_eq!(snap.unmasked_sub_overlaps, 0);
                assert_eq!(snap.vol_quads, base.vol_quads);
                assert_eq!(snap.vol_range, base.vol_range);
            }

            // G5: ResizePane dragging Main/volume separator and volume/rsi separator.
            let sep1 = (600.0, base.main_y.1);
            let sep2 = (600.0, base.vol_y.1);
            let sep_steps: Vec<(f32, f32)> = (1..=20)
                .map(|i| (0.0, (i as f32 * 0.35).sin() * 45.0))
                .collect();
            let g5a = run_drag(
                "G5a_resize_main_vol",
                sep1,
                &sep_steps,
                None,
                window,
                cx,
                &mut indicators,
                &mut rng,
            );
            let g5b = run_drag(
                "G5b_resize_vol_rsi",
                sep2,
                &sep_steps,
                None,
                window,
                cx,
                &mut indicators,
                &mut rng,
            );
            for snap in g5a.iter().chain(&g5b) {
                assert_eq!(snap.main_bleed_into_sub, 0);
                assert_eq!(snap.unmasked_sub_overlaps, 0);
                assert_eq!(snap.vol_quads, base.vol_quads);
                assert_eq!(snap.vol_range, base.vol_range);
            }

            // G6: ScaleValue dragging right axis of volume and rsi.
            let cur = sample(window, cx);
            let vol_axis = (1280.0 - cur.axis_w * 0.5, (cur.vol_y.0 + cur.vol_y.1) * 0.5);
            let rsi_axis = (1280.0 - cur.axis_w * 0.5, (cur.rsi_y.0 + cur.rsi_y.1) * 0.5);
            let g6a = run_drag(
                "G6a_scale_vol_axis",
                vol_axis,
                &sep_steps,
                None,
                window,
                cx,
                &mut indicators,
                &mut rng,
            );
            let g6b = run_drag(
                "G6b_scale_rsi_axis",
                rsi_axis,
                &sep_steps,
                None,
                window,
                cx,
                &mut indicators,
                &mut rng,
            );
            for snap in g6a.iter().chain(&g6b) {
                assert_eq!(snap.main_bleed_into_sub, 0);
                assert_eq!(snap.unmasked_sub_overlaps, 0);
                assert_eq!(snap.vol_quads, base.vol_quads);
            }

            // G7a: Drag vertically with live tick() interleaved every 2 frames.
            let g7a = run_drag(
                "G7a_main_manual_with_ticks",
                main_mid,
                &jitter_steps,
                Some(2),
                window,
                cx,
                &mut indicators,
                &mut rng,
            );
            for snap in &g7a {
                assert_eq!(snap.main_bleed_into_sub, 0);
                assert_eq!(snap.unmasked_sub_overlaps, 0);
                assert_eq!(snap.vol_quads, base.vol_quads);
                assert!((snap.axis_w - base.axis_w).abs() < 1e-3);
            }

            // G7b: Vertical trackpad scroll (ScrollEvent dy != 0 with small dx).
            for i in 1..=24 {
                let dy = if i % 2 == 0 { 18.0 } else { -18.0 };
                let dx = if i % 3 == 0 { 2.0 } else { -1.0 };
                window.dispatch_event(
                    ScrollEvent {
                        position: point(px(main_mid.0), px(main_mid.1)),
                        delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
                        modifiers: window.modifiers(),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
                let snap = sample(window, cx);
                assert_eq!(snap.main_bleed_into_sub, 0);
                assert_eq!(snap.unmasked_sub_overlaps, 0);
                assert_eq!(snap.vol_quads, base.vol_quads);
                assert!((snap.axis_w - base.axis_w).abs() < 1e-3);
            }

            // G7c: Same-direction vertical trackpad scroll (zoom out then zoom in).
            for i in 1..=24 {
                let dy = if i <= 12 { 24.0 } else { -24.0 };
                window.dispatch_event(
                    ScrollEvent {
                        position: point(px(main_mid.0), px(main_mid.1)),
                        delta: ScrollDelta::Pixels(point(px(0.0), px(dy))),
                        modifiers: window.modifiers(),
                        ..Default::default()
                    }
                    .to_platform_input(),
                    cx,
                );
                let snap = sample(window, cx);
                assert_eq!(snap.main_bleed_into_sub, 0);
                assert_eq!(snap.unmasked_sub_overlaps, 0);
                assert!(snap.vol_quads >= 90);
                assert!((snap.axis_w - base.axis_w).abs() < 1e-3);
            }

            // G7d: Zoomed-in (bar_spacing = 12.0) vertical drag with realistic horizontal hand jitter.
            chart.update(cx, |c, cx| {
                c.try_set_bar_spacing(12.0, cx).unwrap();
            });
            let zoomed_base = sample(window, cx);
            let zoomed_jitter: Vec<(f32, f32)> = (1..=24)
                .map(|i| {
                    (
                        (i as f32 * 0.9).sin() * 6.0,
                        (i as f32 * 0.35).sin() * 140.0,
                    )
                })
                .collect();
            let g7d = run_drag(
                "G7d_zoomed_vert_jitter",
                main_mid,
                &zoomed_jitter,
                None,
                window,
                cx,
                &mut indicators,
                &mut rng,
            );
            for snap in &g7d {
                assert_eq!(snap.main_bleed_into_sub, 0);
                assert_eq!(snap.unmasked_sub_overlaps, 0);
                // ±6px horizontal jitter at 12px/bar shifts the visible edge by at most 1 bar.
                assert!(
                    snap.vol_quads.abs_diff(zoomed_base.vol_quads) <= 2,
                    "unexpected volume quad jump: {} vs {}",
                    snap.vol_quads,
                    zoomed_base.vol_quads
                );
                assert!((snap.axis_w - zoomed_base.axis_w).abs() < 1e-3);
                assert!(
                    snap.vol_range.0 == 0.0
                        && (snap.vol_range.1 - zoomed_base.vol_range.1).abs()
                            / zoomed_base.vol_range.1.max(1.0)
                            < 0.25,
                    "unexpected volume range jump: {:?} vs {:?}",
                    snap.vol_range,
                    zoomed_base.vol_range
                );
            }
            let _ = zoomed_base.vol_quad_y_span;
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn extremes_and_marks_autoscale_margins_keep_extremes_clear_in_headless_entity(
        cx: &mut TestAppContext,
    ) {
        let bars: Vec<Bar> = (0..30)
            .map(|i| {
                let c = 100.0 + (i as f64 * 0.4).sin() * 10.0;
                Bar::new(
                    1_700_000_000_000 + i * 300_000,
                    c,
                    c + 5.0,
                    c - 5.0,
                    c,
                    100.0,
                )
                .unwrap()
            })
            .collect();
        let vis_high = bars
            .iter()
            .map(|b| b.high)
            .fold(f64::NEG_INFINITY, f64::max);
        let vis_low = bars.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);

        let rsi_pane = PaneId::named("rsi");
        let mut rsi_series = ValueSeries::new();
        let rsi_pts: Vec<(i64, Option<f64>)> = bars
            .iter()
            .enumerate()
            .map(|(i, b)| (b.timestamp, Some(if i % 2 == 0 { 25.0 } else { 75.0 })))
            .collect();
        rsi_series.try_replace_all(&rsi_pts).unwrap();

        let main_ext = Rc::new(RefCell::new(ExtremesPrimitive::new()));
        let rsi_ext = Rc::new(RefCell::new(
            ExtremesPrimitive::try_new(rsi_pane.clone()).unwrap(),
        ));
        let marks = Rc::new(RefCell::new(MarksPrimitive::try_new(PaneId::Main).unwrap()));
        let style = ChartStyle::dark();
        let expected_ext = (style.label_font_size - 1.0).max(9.0);
        let expected_ext_clearance = {
            let line_h = f64::from(expected_ext * 1.25);
            let tip_offset_y = (2.0_f64 + 7.0_f64).max(2.0_f64 + line_h * 0.5);
            (tip_offset_y + line_h * 0.5 + 2.0).ceil() + 1.0
        };

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |c, cx| {
                c.try_set_style(style.clone(), cx).unwrap();
                c.try_set_bars(&bars, 0.0, cx).unwrap();
                c.try_add_series(
                    rsi_series,
                    rsi_pane.clone(),
                    SeriesAppearance::ThemeLine {
                        palette_slot: 0,
                        overrides: LineStyleOverrides::default(),
                    },
                    cx,
                )
                .unwrap();
                c.try_set_pane_weight(&rsi_pane, 0.25, cx).unwrap();
                c.try_add_primitive(Box::new(main_ext.clone()), cx).unwrap();
                c.try_add_primitive(Box::new(rsi_ext.clone()), cx).unwrap();
            });
            chart
        });

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(900.0), px(520.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            chart.update(cx, |c, cx| {
                c.try_autoscale_panes(0.0, cx).unwrap();
            });
            window.render_frame(cx);

            let check_clearance = |c: &KLineChart, pane: &PaneId, lo: f64, hi: f64, inv: bool| {
                let rects = c.pane_rects().unwrap();
                let rect = rects.iter().find(|(id, _)| id == pane).unwrap().1;
                let top = f32::from(rect.origin.y) as f64;
                let bottom = top + f32::from(rect.size.height) as f64;
                let y_hi = c.value_to_y(pane, hi).unwrap();
                let y_lo = c.value_to_y(pane, lo).unwrap();
                if inv {
                    assert!(
                        y_lo - top >= expected_ext_clearance - 0.5,
                        "inverted {pane}: low clearance {} < {expected_ext_clearance}",
                        y_lo - top
                    );
                    assert!(
                        bottom - y_hi >= expected_ext_clearance - 0.5,
                        "inverted {pane}: high clearance {} < {expected_ext_clearance}",
                        bottom - y_hi
                    );
                } else {
                    assert!(
                        y_hi - top >= expected_ext_clearance - 0.5,
                        "{pane}: high clearance {} < {expected_ext_clearance}",
                        y_hi - top
                    );
                    assert!(
                        bottom - y_lo >= expected_ext_clearance - 0.5,
                        "{pane}: low clearance {} < {expected_ext_clearance}",
                        bottom - y_lo
                    );
                }
            };

            // Linear normal mode on both main and short rsi subpane.
            chart.read_with(cx, |c, _| {
                check_clearance(c, &PaneId::Main, vis_low, vis_high, false);
                check_clearance(c, &rsi_pane, 25.0, 75.0, false);
            });

            // Inverted mode.
            chart.update(cx, |c, cx| {
                c.try_set_pane_inverted(&PaneId::Main, true, cx).unwrap();
                c.try_set_pane_inverted(&rsi_pane, true, cx).unwrap();
                c.try_autoscale_panes(0.0, cx).unwrap();
            });
            window.render_frame(cx);
            chart.read_with(cx, |c, _| {
                check_clearance(c, &PaneId::Main, vis_low, vis_high, true);
                check_clearance(c, &rsi_pane, 25.0, 75.0, true);
            });

            // Logarithmic mode (normal direction).
            chart.update(cx, |c, cx| {
                c.try_set_pane_inverted(&PaneId::Main, false, cx).unwrap();
                c.try_set_pane_scale_mode(
                    &PaneId::Main,
                    gpui_klinechart::core::ValueScaleMode::Logarithmic,
                    cx,
                )
                .unwrap();
                c.try_autoscale_panes(0.0, cx).unwrap();
            });
            window.render_frame(cx);
            chart.read_with(cx, |c, _| {
                check_clearance(c, &PaneId::Main, vis_low, vis_high, false);
            });

            // Back to linear with MarksPrimitive (AboveBar + BelowBar + TimescaleMark).
            marks
                .borrow_mut()
                .try_set_bar_marks(vec![
                    BarMark {
                        id: "b-hi".to_owned(),
                        timestamp: bars[10].timestamp,
                        position: MarkPosition::AboveBar,
                        shape: MarkShape::ArrowDown,
                        color: None,
                        size: 12.0,
                        text: Some("SELL".to_owned()),
                        tooltip: None,
                    },
                    BarMark {
                        id: "b-lo".to_owned(),
                        timestamp: bars[15].timestamp,
                        position: MarkPosition::BelowBar,
                        shape: MarkShape::ArrowUp,
                        color: None,
                        size: 12.0,
                        text: Some("BUY".to_owned()),
                        tooltip: None,
                    },
                ])
                .unwrap();
            marks
                .borrow_mut()
                .try_set_timescale_marks(vec![TimescaleMark {
                    id: "t-1".to_owned(),
                    timestamp: bars[20].timestamp,
                    label: "E".to_owned(),
                    color: None,
                    tooltip: None,
                    priority: 5,
                }])
                .unwrap();
            chart.update(cx, |c, cx| {
                c.try_set_pane_scale_mode(
                    &PaneId::Main,
                    gpui_klinechart::core::ValueScaleMode::Linear,
                    cx,
                )
                .unwrap();
                c.try_add_primitive(Box::new(marks.clone()), cx).unwrap();
                c.try_autoscale_panes(0.0, cx).unwrap();
            });
            window.render_frame(cx);
            let line_h = f64::from((style.label_font_size - 1.0).max(9.0) * 1.25);
            let expected_mark_margin = (12.0 + 10.0 + line_h + 2.0).ceil();
            chart.read_with(cx, |c, _| {
                let rects = c.pane_rects().unwrap();
                let rect = rects.iter().find(|(id, _)| *id == PaneId::Main).unwrap().1;
                let top = f32::from(rect.origin.y) as f64;
                let bottom = top + f32::from(rect.size.height) as f64;
                let y_hi = c.value_to_y(&PaneId::Main, vis_high).unwrap();
                let y_lo = c.value_to_y(&PaneId::Main, vis_low).unwrap();
                assert!(
                    y_hi - top >= expected_mark_margin - 0.5,
                    "expected mark top clearance >= {expected_mark_margin}, got {}",
                    y_hi - top
                );
                assert!(
                    bottom - y_lo >= expected_mark_margin - 0.5,
                    "expected mark bottom clearance >= {expected_mark_margin}, got {}",
                    bottom - y_lo
                );
            });
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn shapes_selection_and_draft_drawing_tint_value_and_time_axes(cx: &mut TestAppContext) {
        let bars: Vec<Bar> = (0..40)
            .map(|i| {
                let c = 100.0 + (i as f64 * 0.25).sin() * 6.0;
                Bar::new(
                    1_700_000_000_000 + i * 300_000,
                    c - 0.4,
                    c + 2.0,
                    c - 2.0,
                    c,
                    100.0,
                )
                .unwrap()
            })
            .collect();

        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).unwrap(),
        ));
        {
            let mut s = shapes.borrow_mut();
            s.set_show_axis_labels(true);
            s.set_show_axis_highlights(true);
        }

        let time_hits = Rc::new(RefCell::new(Vec::<ShapeHit>::new()));
        let hits_cb = time_hits.clone();
        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |c, cx| {
                c.try_set_bars(&bars, 0.08, cx).unwrap();
                c.try_add_primitive(Box::new(shapes.clone()), cx).unwrap();
                c.set_on_pointer_event(Some(Rc::new(move |ev| {
                    if let Some((_, hit)) = &ev.hit
                        && let Some(sh) = ShapeHit::parse(hit)
                    {
                        hits_cb.borrow_mut().push(sh);
                    }
                    PointerAction::Propagate
                })));
            });
            chart
        });

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(900.0), px(520.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);

            // Simulate Click-Move-Click drawing of a blue Rect.
            let start = ShapeAnchor::new(bars[8].timestamp, bars[8].low);
            let end = ShapeAnchor::new(bars[26].timestamp, bars[26].high);
            let mut draft = ShapeEntity::new(ShapeKind::Rect {
                start,
                end: start,
                fill_color: None,
                border_color: None,
                border_width: 2.0,
            });
            draft.style.color = Some(Color::from_rgb_hex(0x2962ff));
            let rect_id = shapes.borrow_mut().try_add_selected(draft.clone()).unwrap();
            draft.kind = ShapeKind::Rect {
                start,
                end,
                fill_color: None,
                border_color: None,
                border_width: 2.0,
            };
            shapes.borrow_mut().try_update(rect_id, draft).unwrap();
            chart.update(cx, |c, cx| {
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);

            let (plot_right, stack_bottom, x_left, x_right, y_top, y_bottom) =
                chart.read_with(cx, |c, _| {
                    let rect = c.pane_rects().unwrap()[0].1;
                    let pr = f32::from(rect.origin.x + rect.size.width);
                    let sb = f32::from(rect.origin.y + rect.size.height);
                    let xa = c.time_to_x(start.timestamp).unwrap() as f32;
                    let xb = c.time_to_x(end.timestamp).unwrap() as f32;
                    let ya = c.value_to_y(&PaneId::Main, start.price).unwrap() as f32;
                    let yb = c.value_to_y(&PaneId::Main, end.price).unwrap() as f32;
                    (pr, sb, xa.min(xb), xa.max(xb), ya.min(yb), ya.max(yb))
                });
            let sf = window.scale_factor().max(1.0);
            let expected_h = (y_bottom - y_top).abs();
            let expected_w = (x_right - x_left).abs();

            let expected_solid_hsla =
                gpui_kit::Hsla::from(gpui_kit::rgba(Color::from_rgb_hex(0x2962ff).to_rgba_u32()));
            let mut expected_tint_hsla = expected_solid_hsla;
            expected_tint_hsla.a = (expected_tint_hsla.a * (56.0 / 255.0)).clamp(0.0, 1.0);
            let expected_solid_bg = gpui_kit::Background::from(expected_solid_hsla);
            let expected_tint_bg = gpui_kit::Background::from(expected_tint_hsla);

            let count_axis_quads =
                |window: &Window| -> (usize, usize, usize, usize, Option<(f32, f32)>) {
                    let mut val_tints = 0usize;
                    let mut val_pills = 0usize;
                    let mut time_tints = 0usize;
                    let mut time_pills = 0usize;
                    let mut first_time_pill_center = None;
                    for q in window.painted_quads() {
                        let is_tint = q.background == expected_tint_bg;
                        let is_solid = q.background == expected_solid_bg;
                        if !is_tint && !is_solid {
                            continue;
                        }
                        let qx = q.bounds.origin.x.0 / sf;
                        let qy = q.bounds.origin.y.0 / sf;
                        let qw = q.bounds.size.width.0 / sf;
                        let qh = q.bounds.size.height.0 / sf;
                        if qx >= plot_right - 0.5 {
                            if is_tint && (qh - expected_h).abs() < 2.0 {
                                val_tints += 1;
                            } else if is_solid {
                                val_pills += 1;
                            }
                        } else if qy >= stack_bottom - 0.5 {
                            if is_tint && (qw - expected_w).abs() < 2.0 {
                                time_tints += 1;
                            } else if is_solid {
                                time_pills += 1;
                                if first_time_pill_center.is_none() {
                                    first_time_pill_center = Some((qx + qw * 0.5, qy + qh * 0.5));
                                }
                            }
                        }
                    }
                    (
                        val_tints,
                        val_pills,
                        time_tints,
                        time_pills,
                        first_time_pill_center,
                    )
                };

            let (vt, vp, tt, tp, time_pill_pt) = count_axis_quads(window);
            assert_eq!(vt, 1, "expected 1 translucent value-axis tint band");
            assert_eq!(vp, 2, "expected 2 solid value-axis endpoint pills");
            assert_eq!(tt, 1, "expected 1 translucent time-axis tint band");
            assert_eq!(tp, 2, "expected 2 solid time-axis endpoint pills");

            // Hit-testing on a bottom time-axis endpoint pill reports ShapeHit::Body(rect_id).
            let (hx, hy) = time_pill_pt.expect("time-axis pill center");
            time_hits.borrow_mut().clear();
            window.pointer_move(point(px(hx), px(hy)), None, cx);
            assert!(
                time_hits.borrow().contains(&ShapeHit::Body(rect_id)),
                "expected ShapeHit::Body({rect_id}) on time-axis pill, got {:?}",
                *time_hits.borrow()
            );

            // Disabling highlights removes both translucent bands while retaining solid pills.
            shapes.borrow_mut().set_show_axis_highlights(false);
            chart.update(cx, |c, cx| {
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            let (vt, vp, tt, tp, _) = count_axis_quads(window);
            assert_eq!((vt, vp, tt, tp), (0, 2, 0, 2));

            // Enabling highlights with labels disabled keeps both bands and removes solid pills.
            {
                let mut s = shapes.borrow_mut();
                s.set_show_axis_highlights(true);
                s.set_show_axis_labels(false);
            }
            chart.update(cx, |c, cx| {
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            let (vt, vp, tt, tp, _) = count_axis_quads(window);
            assert_eq!((vt, vp, tt, tp), (1, 0, 1, 0));

            // Clearing selection removes both translucent bands.
            shapes.borrow_mut().set_selected(None);
            chart.update(cx, |c, cx| {
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            let (vt, vp, tt, tp, _) = count_axis_quads(window);
            assert_eq!((vt, vp, tt, tp), (0, 0, 0, 0));
        })
        .unwrap();
    }
}

#[cfg(all(test, feature = "shapes"))]
mod drawing_controller_entity_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::test::{TestEventExt as _, TestSupportExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, MouseButton,
        ParentElement as _, Render, Styled as _, TestAppContext, Window, div, point, px, size,
    };
    use gpui_klinechart::core::Bar;
    use gpui_klinechart::{KLineChart, PaneId};

    use crate::{DrawingTool, ShapeKind, ShapesInteractionHelper, ShapesPrimitive};

    struct Host {
        chart: Entity<KLineChart>,
    }

    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("drawing-controller-host")
                .test_support()
                .size_full()
                .child(self.chart.clone())
        }
    }

    #[gpui_kit::test]
    fn shapes_controller_1_2_3_click_stay_mode_esc_rollback_and_delete(cx: &mut TestAppContext) {
        let bars: Vec<Bar> = (0..60)
            .map(|i| {
                let c = 100.0 + i as f64 * 0.5;
                Bar::new(1_000_000 + i * 500, c, c + 1.5, c - 1.5, c + 0.2, 500.0).unwrap()
            })
            .collect();

        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).unwrap(),
        ));
        shapes.borrow_mut().set_show_axis_labels(true);
        let helper = Rc::new(RefCell::new(ShapesInteractionHelper::new()));

        let s_ptr = shapes.clone();
        let h_ptr = helper.clone();
        let s_key = shapes.clone();
        let h_key = helper.clone();

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.08, cx).unwrap();
                chart
                    .try_add_primitive(Box::new(shapes.clone()), cx)
                    .unwrap();
                chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                    let mut s = s_ptr.borrow_mut();
                    h_ptr.borrow_mut().handle_pointer_event(ev, &mut s)
                })));
                chart.set_on_key_down(Some(Rc::new(move |ev| {
                    let mut s = s_key.borrow_mut();
                    h_key.borrow_mut().handle_key_down(ev, &mut s)
                })));
            });
            chart
        });

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(900.0), px(540.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);

            // 1. Focus chart by clicking inside plot.
            window.pointer_down(point(px(200.0), px(200.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(200.0), px(200.0)), MouseButton::Left, cx);
            window.render_frame(cx);

            // 2. 1-click HorizontalLine tool.
            {
                let mut s = shapes.borrow_mut();
                helper
                    .borrow_mut()
                    .set_tool(DrawingTool::HorizontalLine, &mut s);
            }
            window.pointer_down(point(px(300.0), px(240.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(300.0), px(240.0)), MouseButton::Left, cx);
            window.render_frame(cx);
            assert_eq!(shapes.borrow().len(), 1);
            assert_eq!(helper.borrow().tool(), DrawingTool::Select);
            let hline_id = shapes.borrow().selected().unwrap();
            assert!(matches!(
                shapes.borrow().get(hline_id).unwrap().kind,
                ShapeKind::HorizontalLine { .. }
            ));

            // 3. Delete removes selected unlocked shape.
            window.key_down("delete", false, cx);
            window.render_frame(cx);
            assert_eq!(shapes.borrow().len(), 0);

            // 4. 2-click Ray with stay_in_drawing_mode = true keeps tool armed.
            helper.borrow_mut().set_stay_in_drawing_mode(true);
            {
                let mut s = shapes.borrow_mut();
                helper.borrow_mut().set_tool(DrawingTool::Ray, &mut s);
            }
            window.pointer_down(point(px(180.0), px(280.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(180.0), px(280.0)), MouseButton::Left, cx);
            assert!(helper.borrow().is_placing());
            window.pointer_move(point(px(320.0), px(180.0)), None, cx);
            window.pointer_down(point(px(320.0), px(180.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(320.0), px(180.0)), MouseButton::Left, cx);
            window.render_frame(cx);
            assert!(!helper.borrow().is_placing());
            assert_eq!(helper.borrow().tool(), DrawingTool::Ray);
            assert_eq!(shapes.borrow().len(), 1);

            // 5. Right-click context menu cancels in-progress draft.
            window.pointer_down(point(px(220.0), px(240.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(220.0), px(240.0)), MouseButton::Left, cx);
            assert_eq!(shapes.borrow().len(), 2);
            window.pointer_down(point(px(300.0), px(200.0)), MouseButton::Right, cx);
            window.pointer_up(point(px(300.0), px(200.0)), MouseButton::Right, cx);
            window.render_frame(cx);
            assert_eq!(shapes.borrow().len(), 1);
            assert_eq!(helper.borrow().tool(), DrawingTool::Select);

            // 6. 3-click ParallelChannel creation.
            helper.borrow_mut().set_stay_in_drawing_mode(false);
            {
                let mut s = shapes.borrow_mut();
                helper
                    .borrow_mut()
                    .set_tool(DrawingTool::ParallelChannel, &mut s);
            }
            window.pointer_down(point(px(160.0), px(300.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(160.0), px(300.0)), MouseButton::Left, cx);
            window.pointer_move(point(px(360.0), px(220.0)), None, cx);
            window.pointer_down(point(px(360.0), px(220.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(360.0), px(220.0)), MouseButton::Left, cx);
            assert!(helper.borrow().is_placing());
            window.pointer_move(point(px(260.0), px(190.0)), None, cx);
            window.pointer_down(point(px(260.0), px(190.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(260.0), px(190.0)), MouseButton::Left, cx);
            window.render_frame(cx);
            assert!(!helper.borrow().is_placing());
            assert_eq!(helper.borrow().tool(), DrawingTool::Select);
            let ch_id = shapes.borrow().selected().unwrap();
            let ShapeKind::ParallelChannel { offset_price, .. } =
                shapes.borrow().get(ch_id).unwrap().kind
            else {
                panic!("expected ParallelChannel");
            };
            assert!(offset_price.abs() > 0.0, "expected non-zero channel offset");

            // 7. 3-click FibExtension creation and Escape cancellation mid-placement.
            {
                let mut s = shapes.borrow_mut();
                helper
                    .borrow_mut()
                    .set_tool(DrawingTool::FibExtension, &mut s);
            }
            window.pointer_down(point(px(140.0), px(320.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(140.0), px(320.0)), MouseButton::Left, cx);
            window.pointer_move(point(px(260.0), px(180.0)), None, cx);
            window.pointer_down(point(px(260.0), px(180.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(260.0), px(180.0)), MouseButton::Left, cx);
            window.pointer_move(point(px(340.0), px(250.0)), None, cx);
            window.pointer_down(point(px(340.0), px(250.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(340.0), px(250.0)), MouseButton::Left, cx);
            window.render_frame(cx);
            let fib_id = shapes.borrow().selected().unwrap();
            assert!(matches!(
                shapes.borrow().get(fib_id).unwrap().kind,
                ShapeKind::FibExtension { .. }
            ));

            // 8. Locked shape survives Delete key.
            let mut locked = shapes.borrow().get(fib_id).unwrap().clone();
            locked.locked = true;
            shapes.borrow_mut().try_update(fib_id, locked).unwrap();
            let count_before_del = shapes.borrow().len();
            window.key_down("delete", false, cx);
            window.render_frame(cx);
            assert_eq!(shapes.borrow().len(), count_before_del);

            // 9. Escape cancels active drag and restores initial_entity coordinates.
            shapes.borrow_mut().clear();
            let orig_hline = ShapeKind::HorizontalLine { price: 115.0 };
            let drag_id = shapes
                .borrow_mut()
                .try_add_selected(crate::ShapeEntity::new(orig_hline.clone()))
                .unwrap();
            chart.update(cx, |c, cx| {
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            // Drag handle/body by sweeping vertically near the horizontal line.
            let mut dragged_y = None;
            for step in 0..50 {
                let y = 30.0 + step as f32 * 10.0;
                window.pointer_down(point(px(400.0), px(y)), MouseButton::Left, cx);
                if helper.borrow().is_dragging() && shapes.borrow().selected() == Some(drag_id) {
                    dragged_y = Some(y);
                    break;
                }
                window.pointer_up(point(px(400.0), px(y)), MouseButton::Left, cx);
                shapes.borrow_mut().set_selected(Some(drag_id));
            }
            let y = dragged_y.expect("should hit horizontal line to start drag");
            window.pointer_move(point(px(400.0), px(y - 60.0)), Some(MouseButton::Left), cx);
            assert_ne!(
                shapes.borrow().get(drag_id).unwrap().kind,
                orig_hline,
                "drag must move the shape before Escape"
            );
            window.key_down("escape", false, cx);
            assert!(!helper.borrow().is_dragging());
            assert_eq!(
                shapes.borrow().get(drag_id).unwrap().kind,
                orig_hline,
                "Escape during drag must restore initial_entity"
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn shapes_controller_ignores_foreign_pane_clicks_and_recovers_from_external_remove(
        cx: &mut TestAppContext,
    ) {
        use gpui_klinechart::core::ValueSeries;
        use gpui_klinechart::{HistogramStyleOverrides, SeriesAppearance};

        let bars: Vec<Bar> = (0..60)
            .map(|i| {
                let c = 100.0 + i as f64 * 0.5;
                Bar::new(1_000_000 + i * 500, c, c + 1.5, c - 1.5, c + 0.2, 500.0).unwrap()
            })
            .collect();

        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).unwrap(),
        ));
        let helper = Rc::new(RefCell::new(ShapesInteractionHelper::new()));

        let s_ptr = shapes.clone();
        let h_ptr = helper.clone();
        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.08, cx).unwrap();
                let mut vol = ValueSeries::non_negative();
                let pts: Vec<(i64, Option<f64>)> =
                    bars.iter().map(|b| (b.timestamp, Some(b.volume))).collect();
                vol.try_replace_all(&pts).unwrap();
                chart
                    .try_add_series(
                        vol,
                        PaneId::named("volume"),
                        SeriesAppearance::ThemeHistogram {
                            use_candle_colors: true,
                            overrides: HistogramStyleOverrides::default(),
                        },
                        cx,
                    )
                    .unwrap();
                chart
                    .try_add_primitive(Box::new(shapes.clone()), cx)
                    .unwrap();
                chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                    let mut s = s_ptr.borrow_mut();
                    h_ptr.borrow_mut().handle_pointer_event(ev, &mut s)
                })));
            });
            chart
        });

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(900.0), px(600.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);

            // 1. 2-click TrendLine: click in volume subpane (y = 500) must preserve draft!
            {
                let mut s = shapes.borrow_mut();
                helper.borrow_mut().set_tool(DrawingTool::TrendLine, &mut s);
            }
            window.pointer_down(point(px(200.0), px(180.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(200.0), px(180.0)), MouseButton::Left, cx);
            let draft_id = helper.borrow().draft_shape_id().unwrap();
            window.pointer_down(point(px(400.0), px(500.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(400.0), px(500.0)), MouseButton::Left, cx);
            assert!(
                helper.borrow().is_placing(),
                "clicking outside target pane must not commit 2-click draft"
            );
            assert_eq!(helper.borrow().draft_shape_id(), Some(draft_id));

            // 2. External removal mid-placement recovers cleanly on next Move!
            shapes.borrow_mut().remove(draft_id);
            window.pointer_move(point(px(300.0), px(200.0)), None, cx);
            assert!(!helper.borrow().is_placing());
            assert_eq!(helper.borrow().tool(), DrawingTool::Select);

            // 3. 3-click FibExtension: foreign-pane click in stage 2 & stage 3 preserves draft.
            {
                let mut s = shapes.borrow_mut();
                helper
                    .borrow_mut()
                    .set_tool(DrawingTool::FibExtension, &mut s);
            }
            window.pointer_down(point(px(160.0), px(220.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(160.0), px(220.0)), MouseButton::Left, cx);
            window.pointer_down(point(px(260.0), px(500.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(260.0), px(500.0)), MouseButton::Left, cx);
            assert!(helper.borrow().is_placing());
            window.pointer_down(point(px(280.0), px(140.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(280.0), px(140.0)), MouseButton::Left, cx);
            window.pointer_down(point(px(360.0), px(500.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(360.0), px(500.0)), MouseButton::Left, cx);
            assert!(
                helper.borrow().is_placing(),
                "clicking outside target pane in stage 3 must not commit 3-click draft"
            );
            window.pointer_down(point(px(380.0), px(200.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(380.0), px(200.0)), MouseButton::Left, cx);
            assert!(!helper.borrow().is_placing());
            assert_eq!(helper.borrow().tool(), DrawingTool::Select);

            // 4. External removal mid-drag recovers cleanly on next Move!
            shapes.borrow_mut().clear();
            let drag_id = shapes
                .borrow_mut()
                .try_add_selected(crate::ShapeEntity::new(ShapeKind::HorizontalLine {
                    price: 115.0,
                }))
                .unwrap();
            chart.update(cx, |c, cx| {
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            let mut grabbed = false;
            for step in 0..45 {
                let y = 30.0 + step as f32 * 8.0;
                window.pointer_down(point(px(400.0), px(y)), MouseButton::Left, cx);
                if helper.borrow().is_dragging() && shapes.borrow().selected() == Some(drag_id) {
                    grabbed = true;
                    break;
                }
                window.pointer_up(point(px(400.0), px(y)), MouseButton::Left, cx);
                shapes.borrow_mut().set_selected(Some(drag_id));
            }
            assert!(grabbed, "expected to grab HorizontalLine");
            shapes.borrow_mut().remove(drag_id);
            window.pointer_move(point(px(400.0), px(150.0)), Some(MouseButton::Left), cx);
            assert!(
                !helper.borrow().is_dragging(),
                "drag must clear when target shape is removed externally"
            );
        })
        .unwrap();
    }
}

#[cfg(all(test, feature = "volume-profile"))]
mod volume_profile_entity_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::test::{TestSupportExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
        Render, Styled as _, TestAppContext, Window, div, px, size,
    };
    use gpui_klinechart::core::{Bar, ValueScaleMode, ValueSeries};
    use gpui_klinechart::{ChartStyle, KLineChart, LineStyle, PaneId, SeriesStyle};

    use crate::{VolumeProfilePlacement, VolumeProfilePrimitive, VolumeProfileScope};

    struct Host {
        chart: Entity<KLineChart>,
    }

    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("vpvr-host")
                .test_support()
                .size_full()
                .child(self.chart.clone())
        }
    }

    #[gpui_kit::test]
    fn volume_profile_renders_across_scales_scopes_themes_and_poc_tag(cx: &mut TestAppContext) {
        let bars: Vec<Bar> = (0..80)
            .map(|i| {
                let c = 100.0 + (i as f64 * 0.15).sin() * 6.0 + i as f64 * 0.25;
                Bar::new(
                    1_700_000_000_000 + i * 500,
                    c - 0.3,
                    c + 1.5,
                    c - 1.2,
                    c + 0.4,
                    800.0 + (i as f64 * 0.3).cos().abs() * 1_500.0,
                )
                .unwrap()
            })
            .collect();

        let vp = Rc::new(RefCell::new(VolumeProfilePrimitive::new()));
        {
            let mut v = vp.borrow_mut();
            let mut style = v.style().clone();
            style.show_poc_axis_tag = true;
            style.row_count = 16;
            v.try_set_style(style).unwrap();
        }

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |chart, cx| {
                chart.try_add_primitive(Box::new(vp.clone()), cx).unwrap();
            });
            chart
        });

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(900.0), px(540.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            // 1. Empty store renders cleanly.
            window.render_frame(cx);

            // 2. Populated bars in Linear / Right + POC tag.
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.08, cx).unwrap();
            });
            window.render_frame(cx);
            let poc_quads = window.painted_quads().len();
            assert!(poc_quads > 0);
            let sf = window.scale_factor();
            let expected_poc_bg: gpui_kit::Background =
                gpui_kit::Hsla::from(gpui_kit::rgba(0xf59e_0bff)).into();
            let poc_color_tag_count = window
                .painted_quads()
                .iter()
                .filter(|q| {
                    let qx = q.bounds.origin.x.0 / sf;
                    let qw = q.bounds.size.width.0 / sf;
                    let qh = q.bounds.size.height.0 / sf;
                    q.background == expected_poc_bg
                        && qx > 800.0
                        && qw > 40.0
                        && (16.0..=28.0).contains(&qh)
                })
                .count();
            assert_eq!(
                poc_color_tag_count, 1,
                "expected 1 amber POC right-axis tag quad"
            );

            // 3. Logarithmic + Inverted + Left placement + Light theme.
            vp.borrow_mut().set_placement(VolumeProfilePlacement::Left);
            chart.update(cx, |chart, cx| {
                chart
                    .try_set_pane_scale_mode(&PaneId::Main, ValueScaleMode::Logarithmic, cx)
                    .unwrap();
                chart
                    .try_set_pane_inverted(&PaneId::Main, true, cx)
                    .unwrap();
                chart.try_set_style(ChartStyle::light(), cx).unwrap();
                chart.invalidate_primitives(cx);
            });
            window.render_frame(cx);

            // 4. Fixed Range and Sessions scopes.
            vp.borrow_mut()
                .try_set_profile_scope(VolumeProfileScope::Range {
                    start: bars[10].timestamp,
                    end: bars[45].timestamp,
                })
                .unwrap();
            chart.update(cx, |chart, cx| {
                chart
                    .try_set_pane_inverted(&PaneId::Main, false, cx)
                    .unwrap();
                chart
                    .try_set_pane_scale_mode(&PaneId::Main, ValueScaleMode::Linear, cx)
                    .unwrap();
                chart.invalidate_primitives(cx);
            });
            window.render_frame(cx);

            vp.borrow_mut()
                .try_set_profile_scope(VolumeProfileScope::Sessions(vec![
                    (bars[0].timestamp, bars[25].timestamp),
                    (bars[30].timestamp, bars[60].timestamp),
                ]))
                .unwrap();
            chart.update(cx, |chart, cx| {
                chart.invalidate_primitives(cx);
            });
            window.render_frame(cx);

            // 5. Pure scalar main series mode cleanly no-ops.
            let mut scalar = ValueSeries::new();
            let pts: Vec<(i64, Option<f64>)> =
                bars.iter().map(|b| (b.timestamp, Some(b.close))).collect();
            scalar.try_replace_all(&pts).unwrap();
            chart.update(cx, |chart, cx| {
                chart
                    .try_set_main_series(scalar, SeriesStyle::Line(LineStyle::default()), 0.05, cx)
                    .unwrap();
            });
            window.render_frame(cx);
        })
        .unwrap();
    }
}

#[cfg(test)]
mod builders_and_serde_tests {
    #[cfg(any(feature = "price-line", feature = "shapes", feature = "volume-profile"))]
    use gpui_klinechart::Color;
    #[cfg(any(feature = "price-line", feature = "shapes"))]
    use gpui_klinechart::LinePattern;

    #[test]
    #[cfg(all(feature = "price-line", feature = "shapes", feature = "volume-profile"))]
    fn overlay_builders_set_fields() {
        use crate::{
            PriceLineSpec, ShapeAnchor, ShapeEntity, ShapeKind, ShapeStyle, VolumeProfileStyle,
        };

        let c = Color::from_rgb_hex(0x22c55e);
        let dashed = LinePattern::Dashed {
            dash: 3.0,
            gap: 2.0,
        };
        let line = PriceLineSpec::new(105.0)
            .with_color(c)
            .with_width(2.0)
            .with_pattern(dashed)
            .with_label("Target")
            .with_show_axis_label(false)
            .with_include_in_autoscale(true)
            .with_visible(false);
        assert_eq!(line.color, Some(c));
        assert_eq!(line.width, 2.0);
        assert_eq!(line.pattern, dashed);
        assert_eq!(line.label.as_deref(), Some("Target"));
        assert!(!line.show_axis_label);
        assert!(line.include_in_autoscale);
        assert!(!line.visible);

        let style = ShapeStyle::default()
            .with_color(c)
            .with_width(2.5)
            .with_pattern(dashed)
            .with_label("Support");
        let entity = ShapeEntity::new(ShapeKind::HorizontalRay {
            anchor: ShapeAnchor::new(100, 50.0),
        })
        .with_style(style.clone())
        .with_locked(true)
        .with_visible(false)
        .with_include_in_autoscale(true);
        assert_eq!(entity.style, style);
        assert!(entity.locked);
        assert!(!entity.visible);
        assert!(entity.include_in_autoscale);

        let vp = VolumeProfileStyle::default()
            .with_row_count(32)
            .with_width_ratio(0.45)
            .with_value_area_percent(68.0)
            .with_show_up_down_split(false)
            .with_show_poc_line(false)
            .with_show_value_area(false)
            .with_show_value_area_lines(false)
            .with_show_poc_axis_tag(true)
            .with_up_color(c)
            .with_down_color(Color::from_rgb_hex(0xef4444))
            .with_poc_color(Color::from_rgb_hex(0xf59e0b))
            .with_row_gap(2.0);
        assert_eq!(vp.row_count, 32);
        assert_eq!(vp.width_ratio, 0.45);
        assert_eq!(vp.value_area_percent, 68.0);
        assert!(!vp.show_up_down_split);
        assert!(!vp.show_poc_line);
        assert!(!vp.show_value_area);
        assert!(!vp.show_value_area_lines);
        assert!(vp.show_poc_axis_tag);
        assert_eq!(vp.up_color, Some(c));
        assert_eq!(vp.down_color, Some(Color::from_rgb_hex(0xef4444)));
        assert_eq!(vp.poc_color, Some(Color::from_rgb_hex(0xf59e0b)));
        assert_eq!(vp.row_gap, 2.0);
    }

    #[cfg(all(
        feature = "serde",
        feature = "background",
        feature = "watermark",
        feature = "legend",
        feature = "price-line",
        feature = "marks",
        feature = "shapes",
        feature = "trading",
        feature = "volume-profile"
    ))]
    #[test]
    fn overlay_types_round_trip_json() {
        use crate::{
            BackgroundBand, BarMark, DrawingTool, ExecutionMark, LegendLayout, MarkPosition,
            MarkShape, OrderLine, PositionLine, PriceLineSpec, ShapeAnchor, ShapeEntity, ShapeKind,
            ShapeStyle, TimescaleMark, TradeSide, VolumeProfileBin, VolumeProfilePlacement,
            VolumeProfileScope, VolumeProfileSnapshot, VolumeProfileStyle, WatermarkAnchor,
            WatermarkLine,
        };

        let c = Color::from_rgb_hex(0x38bdf8);

        let band = BackgroundBand::new(10, 20, c);
        assert_eq!(
            serde_json::from_str::<BackgroundBand>(&serde_json::to_string(&band).unwrap()).unwrap(),
            band
        );

        let wm = WatermarkLine::new("BTCUSDT", 24.0);
        assert_eq!(
            serde_json::from_str::<WatermarkLine>(&serde_json::to_string(&wm).unwrap()).unwrap(),
            wm
        );
        assert_eq!(
            serde_json::from_str::<WatermarkAnchor>(
                &serde_json::to_string(&WatermarkAnchor::BottomRight).unwrap()
            )
            .unwrap(),
            WatermarkAnchor::BottomRight
        );

        assert_eq!(
            serde_json::from_str::<LegendLayout>(
                &serde_json::to_string(&LegendLayout::Stacked).unwrap()
            )
            .unwrap(),
            LegendLayout::Stacked
        );

        let price_line = PriceLineSpec::new(42.5).with_color(c).with_label("Entry");
        assert_eq!(
            serde_json::from_str::<PriceLineSpec>(&serde_json::to_string(&price_line).unwrap())
                .unwrap(),
            price_line
        );

        let bar_mark = BarMark {
            id: "m1".to_owned(),
            timestamp: 1_000,
            position: MarkPosition::AtPrice(101.25),
            shape: MarkShape::Diamond,
            color: Some(c),
            size: 8.0,
            text: Some("B".to_owned()),
            tooltip: Some("Buy".to_owned()),
        };
        assert_eq!(
            serde_json::from_str::<BarMark>(&serde_json::to_string(&bar_mark).unwrap()).unwrap(),
            bar_mark
        );
        let ts_mark = TimescaleMark {
            id: "t1".to_owned(),
            timestamp: 2_000,
            label: "E".to_owned(),
            color: None,
            tooltip: None,
            priority: 5,
        };
        assert_eq!(
            serde_json::from_str::<TimescaleMark>(&serde_json::to_string(&ts_mark).unwrap())
                .unwrap(),
            ts_mark
        );

        let shape = ShapeEntity::new(ShapeKind::fib_retracement(
            ShapeAnchor::new(10, 100.0),
            ShapeAnchor::new(20, 120.0),
        ))
        .with_style(ShapeStyle::default().with_color(c).with_label("Fib"));
        assert_eq!(
            serde_json::from_str::<ShapeEntity>(&serde_json::to_string(&shape).unwrap()).unwrap(),
            shape
        );
        assert_eq!(
            serde_json::from_str::<DrawingTool>(
                &serde_json::to_string(&DrawingTool::ExtendedLine).unwrap()
            )
            .unwrap(),
            DrawingTool::ExtendedLine
        );

        let order = OrderLine {
            id: "o1".to_owned(),
            side: TradeSide::Buy,
            price: 99.5,
            quantity_text: "1.0".to_owned(),
            label: "LMT".to_owned(),
            color: Some(c),
            draggable: true,
            cancellable: true,
        };
        assert_eq!(
            serde_json::from_str::<OrderLine>(&serde_json::to_string(&order).unwrap()).unwrap(),
            order
        );
        let pos = PositionLine {
            id: "p1".to_owned(),
            side: TradeSide::Sell,
            entry_price: 105.0,
            quantity_text: "2.0".to_owned(),
            pnl_text: "+10.0".to_owned(),
            color: None,
            closable: true,
            reversible: false,
        };
        assert_eq!(
            serde_json::from_str::<PositionLine>(&serde_json::to_string(&pos).unwrap()).unwrap(),
            pos
        );
        let exec = ExecutionMark {
            id: "e1".to_owned(),
            timestamp: 3_000,
            side: TradeSide::Buy,
            price: 100.0,
            quantity_text: "0.5".to_owned(),
            color: None,
        };
        assert_eq!(
            serde_json::from_str::<ExecutionMark>(&serde_json::to_string(&exec).unwrap()).unwrap(),
            exec
        );

        assert_eq!(
            serde_json::from_str::<VolumeProfilePlacement>(
                &serde_json::to_string(&VolumeProfilePlacement::Left).unwrap()
            )
            .unwrap(),
            VolumeProfilePlacement::Left
        );
        let scope = VolumeProfileScope::Sessions(vec![(0, 100), (200, 300)]);
        assert_eq!(
            serde_json::from_str::<VolumeProfileScope>(&serde_json::to_string(&scope).unwrap())
                .unwrap(),
            scope
        );
        let vp_style = VolumeProfileStyle::default().with_row_count(16);
        assert_eq!(
            serde_json::from_str::<VolumeProfileStyle>(&serde_json::to_string(&vp_style).unwrap())
                .unwrap(),
            vp_style
        );
        assert_eq!(
            serde_json::from_str::<VolumeProfileStyle>("{}").unwrap(),
            VolumeProfileStyle::default()
        );
        let snap = crate::compute_volume_profile(
            &{
                let mut s = gpui_klinechart::core::BarStore::new();
                s.try_append(
                    gpui_klinechart::core::Bar::new(100, 10.0, 12.0, 9.0, 11.0, 50.0).unwrap(),
                )
                .unwrap();
                s
            },
            0..1,
            4,
            70.0,
        )
        .unwrap();
        let snap_round: VolumeProfileSnapshot =
            serde_json::from_str(&serde_json::to_string(&snap).unwrap()).unwrap();
        assert_eq!(snap_round, snap);
        let bin: VolumeProfileBin = snap.bins[0];
        assert_eq!(
            serde_json::from_str::<VolumeProfileBin>(&serde_json::to_string(&bin).unwrap())
                .unwrap(),
            bin
        );
    }
}

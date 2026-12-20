//! Entity integration tests for background bands, watermark, price-line, and marks overlays.

#[cfg(all(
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

    use gpui_klinechart_overlays::{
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

#[cfg(all(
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

    use gpui_klinechart_overlays::{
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

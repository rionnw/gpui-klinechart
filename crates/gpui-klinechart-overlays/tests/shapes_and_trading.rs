//! Entity integration tests for `ShapesPrimitive` and `TradingPrimitive`.

#[cfg(all(feature = "shapes", feature = "trading"))]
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

    use gpui_klinechart_overlays::{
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

#[cfg(all(feature = "price-line", feature = "trading"))]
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

    use gpui_klinechart_overlays::{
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

#[cfg(feature = "shapes")]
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

    use gpui_klinechart_overlays::{
        DrawingTool, ShapeKind, ShapesInteractionHelper, ShapesPrimitive,
    };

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
                .try_add_selected(gpui_klinechart_overlays::ShapeEntity::new(
                    orig_hline.clone(),
                ))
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
                .try_add_selected(gpui_klinechart_overlays::ShapeEntity::new(
                    ShapeKind::HorizontalLine { price: 115.0 },
                ))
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

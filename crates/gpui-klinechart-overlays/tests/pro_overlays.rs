//! Entity integration tests for extremes, band-fill, volume-profile, and combined overlays.

#[cfg(all(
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

    use gpui_klinechart_overlays::{
        BandFillPrimitive, BandFillSpec, BarMark, ExtremesPrimitive, LegendPrimitive, MarkPosition,
        MarkShape, MarksPrimitive, OrderLine, OverlayError, PositionLine, PriceLinePrimitive,
        PriceLineSpec, ShapeAnchor, ShapeEntity, ShapeHit, ShapeKind, ShapesPrimitive,
        TimescaleMark, TradeSide, TradingPrimitive,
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
                    let missing = bf.add(BandFillSpec::new(uid, lid));
                    assert!(bf.remove(missing).is_some());
                    assert_eq!(
                        bf.try_update(missing, BandFillSpec::new(uid, lid)),
                        Err(OverlayError::BandFillNotFound { band_id: missing })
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
                    tr.try_set_executions(vec![gpui_klinechart_overlays::ExecutionMark {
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
            shape_id: gpui_klinechart_overlays::ShapeId,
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

        use gpui_klinechart_overlays::{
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

#[cfg(feature = "volume-profile")]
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

    use gpui_klinechart_overlays::{
        VolumeProfilePlacement, VolumeProfilePrimitive, VolumeProfileScope,
    };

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

mod builders_and_serde_tests {
    #[cfg(any(feature = "price-line", feature = "shapes", feature = "volume-profile"))]
    use gpui_klinechart::Color;
    #[cfg(any(feature = "price-line", feature = "shapes"))]
    use gpui_klinechart::LinePattern;

    #[test]
    #[cfg(all(feature = "price-line", feature = "shapes", feature = "volume-profile"))]
    fn overlay_builders_set_fields() {
        use gpui_klinechart_overlays::{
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
        use gpui_klinechart_overlays::{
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
        let snap = gpui_klinechart_overlays::compute_volume_profile(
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

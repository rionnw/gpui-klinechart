use super::*;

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
    // Fit first: earlier drags moved away from bar 40, and step (d)'s consume_up
    // now properly suppresses the built-in double-click fit_content().
    let sub_id = PaneId::named("vol");
    with_window(cx, &harness, |window, cx, chart| {
        chart.update(cx, |c, cx| {
            c.fit_content(cx);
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
fn kline_chart_implements_focusable_before_first_render(cx: &mut TestAppContext) {
    use gpui_kit::Focusable;

    fn get_focus_handle<V: Focusable>(view: &V, cx: &gpui_kit::App) -> gpui_kit::FocusHandle {
        view.focus_handle(cx)
    }

    let bars = demo_bars();
    let chart = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        chart.update(cx, |c, cx| {
            c.try_set_bars(&bars, 0.07, cx).unwrap();
        });
        chart
    });

    // Focusable::focus_handle works before the first render and matches inherent focus_handle.
    let pre_render_handle = cx.update(|cx| {
        let h_trait = get_focus_handle(chart.read(cx), cx);
        let h_inherent = chart.read(cx).focus_handle(cx);
        assert_eq!(h_trait, h_inherent);
        h_trait
    });

    let win_chart = chart.clone();
    let window = cx.open_window(size(px(640.0), px(360.0)), move |_, _| ChartHost {
        chart: win_chart,
    });

    // Focus via the pre-render handle before drawing; after draw, the handle remains focused.
    cx.update_window(window.into(), |_, window, cx| {
        window.focus(&pre_render_handle, cx);
        let _ = window.draw(cx);
        assert!(
            pre_render_handle.is_focused(window),
            "pre-render Focusable handle must match rendered track_focus handle"
        );
        let after_draw = get_focus_handle(chart.read(cx), cx);
        assert_eq!(pre_render_handle, after_draw);
    })
    .expect("focusable draw");
}

#[gpui_kit::test]
fn prepaint_viewport_change_schedules_next_frame_notify(cx: &mut TestAppContext) {
    use std::cell::RefCell;

    let bars = demo_bars();
    let chart = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        chart.update(cx, |c, cx| {
            c.try_set_bars(&bars, 0.07, cx).unwrap();
            // Request fit_content before any window bounds exist so prepaint
            // computes and updates the actual bar_spacing/right_offset.
            c.fit_content(cx);
        });
        chart
    });

    let events: Rc<RefCell<Vec<(f64, f64)>>> = Rc::new(RefCell::new(Vec::new()));
    let events_cb = events.clone();
    chart.update(cx, |c, _| {
        c.set_on_viewport_change(Some(Rc::new(move |bs, ro| {
            events_cb.borrow_mut().push((bs, ro));
        })));
    });

    let win_chart = chart.clone();
    let window = cx.open_window(size(px(640.0), px(360.0)), move |_, _| ChartHost {
        chart: win_chart,
    });

    // Frame 1: prepaint resolves bounds + pending fit_content and schedules
    // `window.on_next_frame` rather than calling `cx.notify` synchronously
    // (which GPUI's `Window::draw` would wipe via `dirty_views.clear()`).
    cx.update_window(window.into(), |_, window, cx| {
        let _ = window.draw(cx);
    })
    .expect("frame 1");

    // Frame 2: next-frame callback fires `cx.notify`, causing `render` -> `flush_listeners`
    // to emit the viewport change caused during frame 1's prepaint.
    cx.update_window(window.into(), |_, window, cx| {
        let _ = window.draw(cx);
    })
    .expect("frame 2");

    assert!(
        !events.borrow().is_empty(),
        "viewport change from prepaint must survive dirty_views.clear() and flush on next frame"
    );
}

#[gpui_kit::test]
fn viewport_change_source_distinguishes_programmatic_user_and_resize(cx: &mut TestAppContext) {
    use crate::{ChartEvent, ViewportChangeSource};
    use std::cell::RefCell;

    let bars = demo_bars();
    let chart = cx.update(|cx| cx.new(|_| KLineChart::new()));
    let sources: Rc<RefCell<Vec<ViewportChangeSource>>> = Rc::new(RefCell::new(Vec::new()));
    let sources_sub = sources.clone();
    let _sub = cx.update(|cx| {
        cx.subscribe(&chart, move |_, event: &ChartEvent, _| {
            if let ChartEvent::ViewportChanged { source, .. } = event {
                sources_sub.borrow_mut().push(*source);
            }
        })
    });

    let win_chart = chart.clone();
    let window = cx.open_window(size(px(640.0), px(360.0)), move |_, _| ChartHost {
        chart: win_chart,
    });

    cx.update_window(window.into(), |_, window, cx| {
        chart.update(cx, |c, cx| {
            c.try_set_bars(&bars, 0.07, cx).unwrap();
        });
        window.render_frame(cx);
        assert!(chart.read(cx).pane_local_rect(&PaneId::Main).is_some());
        sources.borrow_mut().clear();

        // 1. Programmatic spacing change -> Programmatic.
        chart.update(cx, |c, cx| {
            c.try_set_bar_spacing(24.0, cx).unwrap();
        });
    })
    .expect("programmatic viewport update");
    assert_eq!(
        sources.borrow().as_slice(),
        &[ViewportChangeSource::Programmatic]
    );
    sources.borrow_mut().clear();

    // 2. User wheel zoom -> User.
    cx.update_window(window.into(), |_, window, cx| {
        scroll_at(window, point(px(260.0), px(150.0)), 0.0, -40.0, cx);
    })
    .expect("user wheel zoom");
    assert_eq!(sources.borrow().as_slice(), &[ViewportChangeSource::User]);
}

#[gpui_kit::test]
fn pointer_event_exposes_nearest_bar_step_and_effective_crosshair_mode(cx: &mut TestAppContext) {
    use crate::{CrosshairMode, PointerAction, PointerEventKind};
    use std::cell::RefCell;

    let bars = demo_bars();
    let chart = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        chart.update(cx, |c, cx| {
            c.try_set_bars(&bars, 0.07, cx).unwrap();
            c.set_crosshair_mode(CrosshairMode::MagnetWeak, cx);
        });
        chart
    });

    type CapturedPointerSnap = (Option<Bar>, Option<i64>, CrosshairMode);
    let captured: Rc<RefCell<Option<CapturedPointerSnap>>> = Rc::new(RefCell::new(None));
    let cap_cb = captured.clone();
    chart.update(cx, |c, _| {
        c.set_on_pointer_event(Some(Rc::new(move |ev| {
            if ev.kind == PointerEventKind::Move {
                *cap_cb.borrow_mut() = Some((
                    ev.nearest_bar(),
                    ev.inferred_bar_step_ms(),
                    ev.effective_crosshair_mode(),
                ));
            }
            PointerAction::Propagate
        })));
    });

    let win_chart = chart.clone();
    let window = cx.open_window(size(px(640.0), px(360.0)), move |_, _| ChartHost {
        chart: win_chart,
    });

    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.pointer_move(point(px(260.0), px(150.0)), None, cx);
    })
    .expect("pointer nearest bar test");

    let (nearest_bar, step_ms, mode) = captured
        .borrow()
        .expect("Move pointer event should have been captured");
    assert!(nearest_bar.is_some());
    assert!(step_ms.is_some_and(|s| s > 0));
    assert_eq!(mode, CrosshairMode::MagnetWeak);
}

#[test]
fn color_to_and_from_hsla_round_trip() {
    use crate::Color;

    let orig = Color::rgba(0x26, 0xa6, 0x9a, 0xcc);
    let hsla: gpui_kit::Hsla = orig.into();
    let back: Color = hsla.into();
    assert!((i16::from(back.r()) - i16::from(orig.r())).abs() <= 1);
    assert!((i16::from(back.g()) - i16::from(orig.g())).abs() <= 1);
    assert!((i16::from(back.b()) - i16::from(orig.b())).abs() <= 1);
    assert!((i16::from(back.a()) - i16::from(orig.a())).abs() <= 1);
}

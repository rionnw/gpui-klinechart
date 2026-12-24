use super::*;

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
            assert!(!state.handle_double_click((gutter_x, gutter_y)));
            assert!(!state.scroll_wheel(Some((gutter_x, gutter_y)), 40.0, 40.0, false));
            assert!(!state.scroll_wheel(Some((gutter_x, gutter_y)), f64::NAN, 10.0, false));
        }

        assert_eq!(chart.read(cx).visible_logical_range().unwrap(), before_vp);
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
fn entity_double_click_runs_after_intercept_and_honors_scale_options(cx: &mut TestAppContext) {
    use crate::callbacks::{PointerAction, PointerEventKind};
    use crate::options::{ChartOptions, HandleScaleOptions};
    use std::cell::Cell;

    let harness = open_chart(cx);
    let consume_dbl = Rc::new(Cell::new(true));
    let seen_dbl = Rc::new(Cell::new(0usize));
    with_window(cx, &harness, |window, cx, chart| {
        let origin = chart_origin(window, &chart);
        let plot = origin + point(px(300.0), px(200.0));
        let consume_cb = consume_dbl.clone();
        let seen_cb = seen_dbl.clone();
        chart.update(cx, |c, cx| {
            c.try_set_bar_spacing(20.0, cx).unwrap();
            c.set_on_pointer_event(Some(Rc::new(move |ev| {
                if ev.kind == PointerEventKind::DoubleClick {
                    seen_cb.set(seen_cb.get() + 1);
                    if consume_cb.get() {
                        return PointerAction::Consume;
                    }
                }
                PointerAction::Propagate
            })));
        });

        // Host consumes DoubleClick -> built-in fit_content() does NOT run.
        window.click_with_options(
            "chart-host",
            ClickOptions::new()
                .with_offset(point(px(300.0), px(200.0)))
                .with_count(2),
            cx,
        );
        assert_eq!(seen_dbl.get(), 1);
        assert!(
            (chart
                .read(cx)
                .state
                .borrow()
                .model
                .time_scale()
                .bar_spacing()
                - 20.0)
                .abs()
                < 1e-6
        );

        // Disabling plot_double_click_fit suppresses fit even when host propagates.
        consume_dbl.set(false);
        chart.update(cx, |c, cx| {
            c.try_set_options(
                ChartOptions::default().with_handle_scale(
                    HandleScaleOptions::default().with_plot_double_click_fit(false),
                ),
                cx,
            )
            .unwrap();
        });
        window.click_with_options(
            "chart-host",
            ClickOptions::new()
                .with_offset(point(px(300.0), px(200.0)))
                .with_count(2),
            cx,
        );
        assert_eq!(seen_dbl.get(), 2);
        assert!(
            (chart
                .read(cx)
                .state
                .borrow()
                .model
                .time_scale()
                .bar_spacing()
                - 20.0)
                .abs()
                < 1e-6
        );

        // Re-enabling plot_double_click_fit runs fit_content() after DoubleClick propagates.
        chart.update(cx, |c, cx| {
            c.try_set_options(ChartOptions::default(), cx).unwrap();
        });
        window.click_with_options(
            "chart-host",
            ClickOptions::new()
                .with_offset(point(px(300.0), px(200.0)))
                .with_count(2),
            cx,
        );
        assert_eq!(seen_dbl.get(), 3);
        assert!(
            chart
                .read(cx)
                .state
                .borrow()
                .model
                .time_scale()
                .bar_spacing()
                < 20.0
        );

        // Verify ChartPointerEvent time/logical projections match KLineChart methods.
        let got_coords = Rc::new(RefCell::new(None));
        let got_cb = got_coords.clone();
        let target_ts = demo_bars()[50].timestamp;
        chart.update(cx, |c, _cx| {
            c.set_on_pointer_event(Some(Rc::new(move |ev| {
                if ev.kind == PointerEventKind::Down {
                    *got_cb.borrow_mut() = Some((
                        ev.time_to_x(target_ts),
                        ev.time_to_local_x(target_ts),
                        ev.logical_to_x(50.0),
                        ev.logical_to_local_x(50.0),
                    ));
                }
                PointerAction::Propagate
            })));
        });
        window.pointer_down(plot, MouseButton::Left, cx);
        window.pointer_up(plot, MouseButton::Left, cx);
        let c = chart.read(cx);
        let (tx, tlx, lx, llx) = got_coords.borrow().unwrap();
        assert!((tx.unwrap() - c.time_to_x(target_ts).unwrap()).abs() < 1e-9);
        assert!((tlx.unwrap() - c.time_to_local_x(target_ts).unwrap()).abs() < 1e-9);
        assert!((lx.unwrap() - c.logical_to_x(50.0).unwrap()).abs() < 1e-9);
        assert!((llx.unwrap() - c.logical_to_local_x(50.0).unwrap()).abs() < 1e-9);

        // Verify KLineChart::set_cursor_override updates empty plot cursor only.
        chart.update(cx, |c, cx| {
            c.set_cursor_override(Some(CursorStyle::PointingHand), cx);
        });
        window.pointer_move(plot, None, cx);
        assert_eq!(
            chart.read(cx).state.borrow().cursor_style(),
            CursorStyle::PointingHand
        );
        let price_axis = origin + point(px(770.0), px(200.0));
        window.pointer_move(price_axis, None, cx);
        assert_eq!(
            chart.read(cx).state.borrow().cursor_style(),
            CursorStyle::ResizeUpDown
        );
    });
}

#[gpui_kit::test]
fn entity_gpui_actions_and_custom_keybindings_work_and_respect_option(cx: &mut TestAppContext) {
    use crate::actions::{
        KLINE_CHART_KEY_CONTEXT, PageLeft, PageRight, PanLeft, PanLeftStep, PanRight, PanRightStep,
        ResetView, ScrollToOldest, ScrollToRealtime, ZoomIn, ZoomOut, bind_default_keybindings,
    };
    use crate::{ChartEvent, ViewportChangeSource};
    use gpui_kit::{KeyBinding, KeyDownEvent, Keystroke};

    let bars = demo_bars();
    let (chart, view_sources) = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        let sources: Rc<RefCell<Vec<ViewportChangeSource>>> = Rc::new(RefCell::new(Vec::new()));
        let sources_sub = sources.clone();
        cx.subscribe(&chart, move |_entity, event: &ChartEvent, _cx| {
            if let ChartEvent::ViewportChanged { source, .. } = event {
                sources_sub.borrow_mut().push(*source);
            }
        })
        .detach();
        chart.update(cx, |c, cx| {
            c.try_set_bars(&bars, 0.07, cx).unwrap();
            c.try_set_bar_spacing(12.0, cx).unwrap();
            c.try_set_right_offset(0.0, cx).unwrap();
        });
        (chart, sources)
    });

    let ro = |cx: &gpui_kit::App| {
        chart
            .read(cx)
            .state
            .borrow()
            .model
            .time_scale()
            .right_offset()
    };
    let bs = |cx: &gpui_kit::App| {
        chart
            .read(cx)
            .state
            .borrow()
            .model
            .time_scale()
            .bar_spacing()
    };

    let win_chart = chart.clone();
    let window = cx.open_window(size(px(800.0), px(420.0)), move |_, _| ChartHost {
        chart: win_chart,
    });

    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let fh = chart.read(cx).focus_handle(cx);
        window.focus(&fh, cx);
        window.render_frame(cx);
        view_sources.borrow_mut().clear();

        // 1. Direct GPUI action dispatch works for every chart navigation action.
        let ro0 = ro(cx);
        fh.dispatch_action(&PanLeft, window, cx);
        window.render_frame(cx);
        let ro_after_left = ro(cx);
        assert!(ro_after_left < ro0, "PanLeft must pan older");

        fh.dispatch_action(&PanRightStep, window, cx);
        window.render_frame(cx);
        assert!((ro(cx) - (ro_after_left + 1.0)).abs() < 1e-6);

        fh.dispatch_action(&PanLeftStep, window, cx);
        window.render_frame(cx);
        assert!((ro(cx) - ro_after_left).abs() < 1e-6);

        fh.dispatch_action(&PanRight, window, cx);
        window.render_frame(cx);
        assert!((ro(cx) - ro0).abs() < 1e-6);

        fh.dispatch_action(&PageLeft, window, cx);
        window.render_frame(cx);
        let ro_after_page_left = ro(cx);
        assert!(ro_after_page_left < ro0);

        fh.dispatch_action(&PageRight, window, cx);
        window.render_frame(cx);
        assert!(ro(cx) > ro_after_page_left);

        let bs0 = bs(cx);
        fh.dispatch_action(&ZoomIn, window, cx);
        window.render_frame(cx);
        let bs_in = bs(cx);
        assert!(bs_in > bs0);

        fh.dispatch_action(&ZoomOut, window, cx);
        window.render_frame(cx);
        assert!((bs(cx) - bs0).abs() < 1e-6);

        fh.dispatch_action(&ScrollToOldest, window, cx);
        window.render_frame(cx);
        let ro_oldest = ro(cx);
        assert!(ro_oldest < ro0);

        fh.dispatch_action(&ScrollToRealtime, window, cx);
        window.render_frame(cx);
        assert!(ro(cx) > ro_oldest);

        fh.dispatch_action(&ResetView, window, cx);
        window.render_frame(cx);

        // 2. Host custom keybinding scoped to KLINE_CHART_KEY_CONTEXT overrides default keys
        //    without double-triggering fallback on_key_down.
        bind_default_keybindings(cx);
        cx.bind_keys([
            KeyBinding::new("h", PanLeft, Some(KLINE_CHART_KEY_CONTEXT)),
            KeyBinding::new("left", ZoomOut, Some(KLINE_CHART_KEY_CONTEXT)),
        ]);
        chart.update(cx, |c, cx| {
            c.try_set_bar_spacing(14.0, cx).unwrap();
            c.try_set_right_offset(0.0, cx).unwrap();
        });
        window.render_frame(cx);

        // Pressing "h" invokes custom-bound PanLeft.
        let before_h = ro(cx);
        window.dispatch_event(
            KeyDownEvent {
                keystroke: Keystroke::parse("h").unwrap(),
                is_held: false,
                prefer_character_input: false,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        assert!(ro(cx) < before_h);

        // Pressing "left" invokes custom-bound ZoomOut and does NOT also trigger fallback PanLeft.
        chart.update(cx, |c, cx| {
            c.try_set_bar_spacing(14.0, cx).unwrap();
            c.try_set_right_offset(0.0, cx).unwrap();
        });
        window.render_frame(cx);
        fh.dispatch_action(&ZoomOut, window, cx);
        window.render_frame(cx);
        let expected_bs = bs(cx);
        let expected_ro = ro(cx);

        chart.update(cx, |c, cx| {
            c.try_set_bar_spacing(14.0, cx).unwrap();
            c.try_set_right_offset(0.0, cx).unwrap();
        });
        window.render_frame(cx);
        let bs_before_left = bs(cx);
        window.dispatch_event(
            KeyDownEvent {
                keystroke: Keystroke::parse("left").unwrap(),
                is_held: false,
                prefer_character_input: false,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        assert!(
            bs(cx) < bs_before_left,
            "rebound 'left' must dispatch ZoomOut"
        );
        assert!(
            (bs(cx) - expected_bs).abs() < 1e-9 && (ro(cx) - expected_ro).abs() < 1e-9,
            "rebound 'left' must match ZoomOut exactly without double-firing fallback PanLeft"
        );

        // 3. Disabling enable_keyboard_navigation causes actions to propagate without mutating.
        chart.update(cx, |c, cx| {
            let mut opts = c.options();
            opts.enable_keyboard_navigation = false;
            c.try_set_options(opts, cx).unwrap();
        });
        window.render_frame(cx);
        let ro_locked = ro(cx);
        let bs_locked = bs(cx);
        fh.dispatch_action(&PanLeft, window, cx);
        fh.dispatch_action(&ZoomIn, window, cx);
        window.render_frame(cx);
        assert!((ro(cx) - ro_locked).abs() < 1e-9);
        assert!((bs(cx) - bs_locked).abs() < 1e-9);
    })
    .expect("gpui actions test");

    assert!(
        view_sources.borrow().contains(&ViewportChangeSource::User),
        "dispatched GPUI navigation actions must emit ViewportChangeSource::User"
    );
}

#[gpui_kit::test]
fn entity_trackpad_ongoing_scroll_locks_axis_across_frames(cx: &mut TestAppContext) {
    use gpui_kit::{ScrollDelta, ScrollEvent, TouchPhase};

    let bars = demo_bars();
    let chart = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        chart.update(cx, |c, cx| {
            c.try_set_bars(&bars, 0.07, cx).unwrap();
            c.try_set_bar_spacing(12.0, cx).unwrap();
            c.try_set_right_offset(0.0, cx).unwrap();
            let mut opts = c.options();
            opts.handle_scroll.dominant_axis_lock = true;
            opts.handle_scale.wheel_zoom_requires_modifier = false;
            c.try_set_options(opts, cx).unwrap();
        });
        chart
    });

    let ro = |cx: &gpui_kit::App| {
        chart
            .read(cx)
            .state
            .borrow()
            .model
            .time_scale()
            .right_offset()
    };
    let bs = |cx: &gpui_kit::App| {
        chart
            .read(cx)
            .state
            .borrow()
            .model
            .time_scale()
            .bar_spacing()
    };

    let win_chart = chart.clone();
    let window = cx.open_window(size(px(800.0), px(420.0)), move |_, _| ChartHost {
        chart: win_chart,
    });

    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let plot_pos = point(px(360.0), px(200.0));
        let bs0 = bs(cx);
        let ro0 = ro(cx);

        // Frame 1 (Started): horizontal-dominant gesture locks axis to Horizontal.
        window.dispatch_event(
            ScrollEvent {
                position: plot_pos,
                delta: ScrollDelta::Pixels(point(px(24.0), px(2.0))),
                modifiers: gpui_kit::Modifiers::default(),
                touch_phase: TouchPhase::Started,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        let ro1 = ro(cx);
        assert!(ro1 < ro0, "horizontal trackpad start must pan");
        assert!((bs(cx) - bs0).abs() < 1e-9);

        // Frame 2 (Moved): slight vertical drift (dx=3, dy=4) within OngoingScroll
        // hysteresis must stay locked to Horizontal pan rather than flipping into zoom.
        window.dispatch_event(
            ScrollEvent {
                position: plot_pos,
                delta: ScrollDelta::Pixels(point(px(3.0), px(4.0))),
                modifiers: gpui_kit::Modifiers::default(),
                touch_phase: TouchPhase::Moved,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        assert!(
            ro(cx) < ro1,
            "locked horizontal gesture must continue panning"
        );
        assert!(
            (bs(cx) - bs0).abs() < 1e-9,
            "slight vertical drift inside locked horizontal gesture must not zoom"
        );

        // Frame 3 (Ended) unlocks; new vertical gesture zooms cleanly.
        window.dispatch_event(
            ScrollEvent {
                position: plot_pos,
                delta: ScrollDelta::Pixels(point(px(0.0), px(0.0))),
                modifiers: gpui_kit::Modifiers::default(),
                touch_phase: TouchPhase::Ended,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            ScrollEvent {
                position: plot_pos,
                delta: ScrollDelta::Pixels(point(px(1.0), px(18.0))),
                modifiers: gpui_kit::Modifiers::default(),
                touch_phase: TouchPhase::Started,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        assert!(
            (bs(cx) - bs0).abs() > 1e-6,
            "new vertical gesture after TouchPhase::Ended must zoom"
        );
    })
    .expect("ongoing scroll axis lock test");
}

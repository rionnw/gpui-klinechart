//! Validation, serde round-trip, and headless GPUI entity tests for 0.2.0
//! trading and overlay style customization APIs.

#[cfg(all(
    feature = "serde",
    feature = "trading",
    feature = "price-line",
    feature = "volume-profile"
))]
mod serde_tests {
    use gpui_klinechart::{Color, LinePattern};
    use gpui_klinechart_overlays::{
        ExecutionMark, OrderLine, PositionLine, PriceLineLabelAlign, PriceLineSpec, TradeSide,
        TradingCardAlign, TradingCardStyle, TradingStyle, VolumeProfileStyle,
    };

    #[test]
    fn style_and_item_types_round_trip_json_and_support_defaults() {
        let pos_col = Color::from_rgb_hex(0x22c55e);
        let neg_col = Color::from_rgb_hex(0xef4444);
        let dashed = LinePattern::Dashed {
            dash: 6.0,
            gap: 2.0,
        };

        assert_eq!(
            serde_json::from_str::<TradingCardStyle>(
                &serde_json::to_string(&TradingCardStyle::Outlined).unwrap()
            )
            .unwrap(),
            TradingCardStyle::Outlined
        );
        assert_eq!(
            serde_json::from_str::<TradingCardAlign>(
                &serde_json::to_string(&TradingCardAlign::Center).unwrap()
            )
            .unwrap(),
            TradingCardAlign::Center
        );

        let ts = TradingStyle::default()
            .with_card_style(TradingCardStyle::Outlined)
            .with_card_align(TradingCardAlign::Left)
            .with_card_height(26.0)
            .with_card_corner_radius(5.0)
            .with_card_font_size(12.5)
            .with_card_margin(14.0)
            .with_button_width(22.0)
            .with_reverse_label("REV")
            .with_close_label("CLS")
            .with_cancel_label("CNL")
            .with_show_axis_tags(false)
            .with_pnl_positive_color(pos_col)
            .with_pnl_negative_color(neg_col)
            .with_order_line_width(2.0)
            .with_order_line_pattern(LinePattern::Solid)
            .with_position_line_width(2.5)
            .with_position_line_pattern(dashed)
            .with_execution_size(11.0);
        assert_eq!(
            serde_json::from_str::<TradingStyle>(&serde_json::to_string(&ts).unwrap()).unwrap(),
            ts
        );
        assert_eq!(
            serde_json::from_str::<TradingStyle>("{}").unwrap(),
            TradingStyle::default()
        );

        let order = OrderLine::new("ord:1", TradeSide::Buy, 101.25)
            .with_quantity_text("0.5")
            .with_label("LMT")
            .with_color(pos_col)
            .with_draggable(true)
            .with_cancellable(true)
            .with_line_width(2.0)
            .with_line_pattern(LinePattern::Solid)
            .with_show_axis_tag(false);
        assert_eq!(
            serde_json::from_str::<OrderLine>(&serde_json::to_string(&order).unwrap()).unwrap(),
            order
        );
        // Pre-0.2.0 JSON lacking the new optional fields still deserializes, while `{}` fails.
        assert!(serde_json::from_str::<OrderLine>("{}").is_err());
        let legacy_order: OrderLine = serde_json::from_str(
            r#"{"id":"o-leg","side":"Buy","price":10.0,"quantity_text":"","label":"","color":null,"draggable":false,"cancellable":false}"#,
        )
        .unwrap();
        assert_eq!(legacy_order, OrderLine::new("o-leg", TradeSide::Buy, 10.0));

        let pos = PositionLine::new("pos:1", TradeSide::Sell, 99.5)
            .with_quantity_text("1.0")
            .with_pnl_text("-12.50")
            .with_color(neg_col)
            .with_closable(true)
            .with_reversible(true)
            .with_line_width(2.5)
            .with_line_pattern(dashed)
            .with_show_axis_tag(true);
        assert_eq!(
            serde_json::from_str::<PositionLine>(&serde_json::to_string(&pos).unwrap()).unwrap(),
            pos
        );
        assert!(serde_json::from_str::<PositionLine>("{}").is_err());
        let legacy_pos: PositionLine = serde_json::from_str(
            r#"{"id":"p-leg","side":"Sell","entry_price":20.0,"quantity_text":"","pnl_text":"","color":null,"closable":false,"reversible":false}"#,
        )
        .unwrap();
        assert_eq!(
            legacy_pos,
            PositionLine::new("p-leg", TradeSide::Sell, 20.0)
        );

        let exec = ExecutionMark::new("exec:1", 123_456, TradeSide::Buy, 100.0)
            .with_quantity_text("0.25")
            .with_color(pos_col);
        assert_eq!(
            serde_json::from_str::<ExecutionMark>(&serde_json::to_string(&exec).unwrap()).unwrap(),
            exec
        );
        assert!(serde_json::from_str::<ExecutionMark>("{}").is_err());

        assert_eq!(
            serde_json::from_str::<PriceLineLabelAlign>(
                &serde_json::to_string(&PriceLineLabelAlign::Right).unwrap()
            )
            .unwrap(),
            PriceLineLabelAlign::Right
        );
        let pl = PriceLineSpec::new(105.0)
            .with_label("Entry")
            .with_label_align(PriceLineLabelAlign::Center)
            .with_label_font_size(14.0);
        assert_eq!(
            serde_json::from_str::<PriceLineSpec>(&serde_json::to_string(&pl).unwrap()).unwrap(),
            pl
        );
        assert!(serde_json::from_str::<PriceLineSpec>("{}").is_err());
        let legacy_pl: PriceLineSpec = serde_json::from_str(
            r#"{"price":42.5,"color":null,"width":1.0,"pattern":"Solid","label":null,"show_axis_label":true,"include_in_autoscale":false,"visible":true}"#,
        )
        .unwrap();
        assert_eq!(
            legacy_pl,
            PriceLineSpec::new(42.5).with_pattern(LinePattern::Solid)
        );

        let vp = VolumeProfileStyle::default()
            .with_poc_line_width(2.5)
            .with_poc_line_pattern(dashed)
            .with_value_area_line_width(2.0)
            .with_value_area_line_pattern(LinePattern::Solid);
        assert_eq!(
            serde_json::from_str::<VolumeProfileStyle>(&serde_json::to_string(&vp).unwrap())
                .unwrap(),
            vp
        );
        assert_eq!(
            serde_json::from_str::<VolumeProfileStyle>("{}").unwrap(),
            VolumeProfileStyle::default()
        );
    }
}

#[cfg(feature = "trading")]
mod trading_style_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::test::{TestEventExt as _, TestSupportExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Background, Context, Entity, Hsla, InteractiveElement as _, IntoElement,
        ParentElement as _, Render, Styled as _, TestAppContext, Window, div, point, px, rgba,
        size,
    };
    use gpui_klinechart::core::Bar;
    use gpui_klinechart::{
        ChartStyle, Color, KLineChart, LinePattern, PointerAction, PointerEventKind, Primitive,
        PrimitivePaintContext,
    };
    use gpui_klinechart_overlays::{
        OrderLine, PositionLine, TradeSide, TradingCardAlign, TradingCardStyle, TradingHit,
        TradingPrimitive, TradingStyle,
    };

    struct Host {
        chart: Entity<KLineChart>,
    }

    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("trading-style-host")
                .test_support()
                .size_full()
                .child(self.chart.clone())
        }
    }

    fn bg_of(color: Color) -> Background {
        Hsla::from(rgba(color.to_rgba_u32())).into()
    }

    #[test]
    fn trading_style_and_item_overrides_validate_atomically() {
        let mut trading = TradingPrimitive::new();
        let baseline = TradingStyle::default().with_card_height(24.0);
        trading.try_set_style(baseline.clone()).unwrap();

        let bad_cases = [
            baseline.clone().with_card_height(0.0),
            baseline.clone().with_card_height(3.9),
            baseline.clone().with_card_height(96.1),
            baseline.clone().with_card_height(f32::NAN),
            baseline.clone().with_card_corner_radius(-1.0),
            baseline.clone().with_card_font_size(0.0),
            baseline.clone().with_card_font_size(64.5),
            baseline.clone().with_card_font_size(f32::INFINITY),
            baseline.clone().with_card_margin(-0.1),
            baseline.clone().with_button_width(0.0),
            baseline.clone().with_reverse_label(""),
            baseline.clone().with_reverse_label("   "),
            baseline.clone().with_close_label(""),
            baseline.clone().with_cancel_label(" \t "),
            baseline.clone().with_order_line_width(-1.0),
            baseline
                .clone()
                .with_order_line_pattern(LinePattern::Dashed {
                    dash: 0.0,
                    gap: 2.0,
                }),
            baseline.clone().with_position_line_width(0.0),
            baseline
                .clone()
                .with_position_line_pattern(LinePattern::Dashed {
                    dash: 2.0,
                    gap: -1.0,
                }),
            baseline.clone().with_execution_size(0.0),
        ];
        for bad in bad_cases {
            assert!(bad.validate().is_err());
            assert!(trading.try_set_style(bad).is_err());
            assert_eq!(trading.style(), &baseline);
        }

        // autoscale_margins tracks custom card_height.
        trading.set_include_in_autoscale(true);
        trading
            .try_upsert_order(OrderLine::new("o-margin", TradeSide::Buy, 100.0))
            .unwrap();
        trading
            .try_set_style(TradingStyle::default().with_card_height(32.0))
            .unwrap();
        assert_eq!(
            gpui_klinechart::Primitive::autoscale_margins(
                &trading,
                &gpui_klinechart::core::ChartModel::default(),
                0..10,
                &ChartStyle::dark(),
                false,
            ),
            (18.0, 18.0)
        );
        trading.remove_order("o-margin");
        trading.set_include_in_autoscale(false);
        trading.try_set_style(baseline.clone()).unwrap();

        // Per-item validation is atomic too.
        trading
            .try_upsert_order(OrderLine::new("o1", TradeSide::Buy, 100.0))
            .unwrap();
        assert!(
            trading
                .try_upsert_order(OrderLine::new("o1", TradeSide::Buy, 101.0).with_line_width(0.0))
                .is_err()
        );
        assert!(
            trading
                .try_upsert_order(
                    OrderLine::new("o1", TradeSide::Buy, 101.0).with_line_pattern(
                        LinePattern::Dashed {
                            dash: 2.0,
                            gap: 0.0,
                        }
                    )
                )
                .is_err()
        );
        assert_eq!(trading.orders()[0].price, 100.0);

        trading
            .try_upsert_position(PositionLine::new("p1", TradeSide::Sell, 102.0))
            .unwrap();
        assert!(
            trading
                .try_upsert_position(
                    PositionLine::new("p1", TradeSide::Sell, 103.0).with_line_width(-2.0)
                )
                .is_err()
        );
        assert!(
            trading
                .try_upsert_position(
                    PositionLine::new("p1", TradeSide::Sell, 103.0).with_line_pattern(
                        LinePattern::Dashed {
                            dash: f32::NAN,
                            gap: 2.0,
                        }
                    )
                )
                .is_err()
        );
        assert_eq!(trading.positions()[0].entry_price, 102.0);
    }

    #[gpui_kit::test]
    fn trading_outlined_alignments_labels_pnl_and_axis_tag_overrides_have_hit_parity(
        cx: &mut TestAppContext,
    ) {
        let bars: Vec<Bar> = (0..40)
            .map(|i| {
                let c = 100.0 + i as f64 * 0.25;
                Bar::new(1_000_000 + i * 60_000, c, c + 4.0, c - 4.0, c, 500.0).unwrap()
            })
            .collect();
        let order_price = 108.0;
        let pos_price = 102.0;
        let order_color = Color::from_rgb_hex(0x38bdf8);
        let pos_color = Color::from_rgb_hex(0xf59e0b);
        let pnl_pos_color = Color::from_rgb_hex(0x22c55e);
        let pnl_neg_color = Color::from_rgb_hex(0xf43f5e);

        let trading = Rc::new(RefCell::new(TradingPrimitive::new()));
        {
            let mut t = trading.borrow_mut();
            t.try_upsert_order(
                OrderLine::new("ord:1", TradeSide::Buy, order_price)
                    .with_quantity_text("0.50")
                    .with_label("LIMIT")
                    .with_color(order_color)
                    .with_draggable(true)
                    .with_cancellable(true)
                    .with_line_width(3.0)
                    .with_line_pattern(LinePattern::Solid),
            )
            .unwrap();
            t.try_upsert_position(
                PositionLine::new("pos:1", TradeSide::Sell, pos_price)
                    .with_quantity_text("1.00")
                    .with_pnl_text("+120.50")
                    .with_color(pos_color)
                    .with_closable(true)
                    .with_reversible(true)
                    .with_line_width(2.0)
                    .with_line_pattern(LinePattern::Dashed {
                        dash: 4.0,
                        gap: 3.0,
                    }),
            )
            .unwrap();
            t.try_upsert_position(
                PositionLine::new("pos:neg", TradeSide::Buy, 100.0)
                    .with_quantity_text("2.00")
                    .with_pnl_text("-45.00")
                    .with_color(Color::from_rgb_hex(0x8b5cf6)),
            )
            .unwrap();
            t.try_upsert_position(
                PositionLine::new("pos:bare", TradeSide::Buy, 104.5)
                    .with_pnl_text("88.00")
                    .with_color(Color::from_rgb_hex(0x06b6d4)),
            )
            .unwrap();
            t.try_upsert_position(
                PositionLine::new("pos:flat", TradeSide::Buy, 106.0)
                    .with_quantity_text("1.00")
                    .with_pnl_text("0.00")
                    .with_color(Color::from_rgb_hex(0x94a3b8)),
            )
            .unwrap();
        }

        struct AxisProbe {
            axis_x: Rc<RefCell<Option<f32>>>,
            plot_span: Rc<RefCell<Option<(f32, f32)>>>,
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
                let plot = ctx.plot_bounds();
                let x0 = f32::from(plot.origin.x);
                let x1 = x0 + f32::from(plot.size.width);
                *self.plot_span.borrow_mut() = Some((x0, x1));
                let axis = ctx.value_axis_bounds();
                *self.axis_x.borrow_mut() =
                    Some(f32::from(axis.origin.x) + f32::from(axis.size.width) * 0.5);
            }
        }

        let axis_x = Rc::new(RefCell::new(None));
        let plot_span = Rc::new(RefCell::new(None));
        let last_hit = Rc::new(RefCell::new(None::<String>));
        let last_hit_cb = last_hit.clone();
        let axis_hits = Rc::new(RefCell::new(Vec::<String>::new()));
        let axis_hits_cb = axis_hits.clone();

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |c, cx| {
                c.try_set_style(ChartStyle::dark(), cx).unwrap();
                c.try_set_bars(&bars, 0.1, cx).unwrap();
                c.try_add_primitive(
                    Box::new(AxisProbe {
                        axis_x: axis_x.clone(),
                        plot_span: plot_span.clone(),
                    }),
                    cx,
                )
                .unwrap();
                c.try_add_primitive(Box::new(trading.clone()), cx).unwrap();
                c.set_on_pointer_event(Some(Rc::new(move |ev| {
                    if ev.kind == PointerEventKind::Move {
                        let parsed = ev.hit.as_ref().and_then(|(_, hit)| {
                            TradingHit::parse(hit).map(|th| format!("{th:?}"))
                        });
                        *last_hit_cb.borrow_mut() = parsed.clone();
                        if let Some(p) = parsed
                            && ev.window_position.x > px(700.0)
                        {
                            axis_hits_cb.borrow_mut().push(p);
                        }
                    }
                    PointerAction::Propagate
                })));
            });
            chart
        });

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(900.0), px(560.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();

        win.update(cx, |_, window, cx| {
            let sf = window.scale_factor();
            let order_bg = bg_of(order_color);
            let pos_bg = bg_of(pos_color);
            let panel_bg = bg_of(ChartStyle::dark().panel_background);

            for align in [
                TradingCardAlign::Left,
                TradingCardAlign::Center,
                TradingCardAlign::Right,
            ] {
                let style = TradingStyle::default()
                    .with_card_style(TradingCardStyle::Outlined)
                    .with_card_align(align)
                    .with_card_height(28.0)
                    .with_card_corner_radius(6.0)
                    .with_card_font_size(13.0)
                    .with_card_margin(16.0)
                    .with_button_width(20.0)
                    .with_reverse_label("REV")
                    .with_close_label("CLS")
                    .with_cancel_label("CNL")
                    .with_pnl_positive_color(pnl_pos_color)
                    .with_pnl_negative_color(pnl_neg_color)
                    .with_show_axis_tags(false);
                trading.borrow_mut().try_set_style(style).unwrap();
                chart.update(cx, |c, cx| {
                    c.invalidate_primitives(cx);
                });
                window.render_frame(cx);

                let (plot_x0, plot_x1) = plot_span.borrow().expect("plot bounds captured");
                let plot_w = plot_x1 - plot_x0;

                // GPUI may tessellate rounded quads into multiple strips with the same
                // background, so union matching tiles (excluding full-width lines and
                // narrow button dividers) to recover the exact painted card bounds.
                let card_union = |window: &Window, target_bg: Background| -> (f32, f32, f32, f32) {
                    let mut min_x = f32::INFINITY;
                    let mut min_y = f32::INFINITY;
                    let mut max_x = f32::NEG_INFINITY;
                    let mut max_y = f32::NEG_INFINITY;
                    for q in window.painted_quads() {
                        let qx = q.bounds.origin.x.0 / sf;
                        let qy = q.bounds.origin.y.0 / sf;
                        let qw = q.bounds.size.width.0 / sf;
                        let qh = q.bounds.size.height.0 / sf;
                        if q.background == target_bg && qw > 2.5 && qw < plot_w - 2.0 && qh >= 12.0
                        {
                            min_x = min_x.min(qx);
                            min_y = min_y.min(qy);
                            max_x = max_x.max(qx + qw);
                            max_y = max_y.max(qy + qh);
                        }
                    }
                    assert!(min_x.is_finite(), "expected painted card tiles");
                    (min_x, min_y, max_x - min_x, max_y - min_y)
                };

                let (ox, oy, ow, oh) = card_union(window, order_bg);
                assert!(
                    (oh - 28.0).abs() < 1.0,
                    "expected order card height 28, got {oh}"
                );

                // Verify panel_background fill inside outlined order card (intersected with card).
                let mut inner_min_x = f32::INFINITY;
                let mut inner_min_y = f32::INFINITY;
                let mut inner_max_x = f32::NEG_INFINITY;
                let mut inner_max_y = f32::NEG_INFINITY;
                for q in window.painted_quads() {
                    let qx = q.bounds.origin.x.0 / sf;
                    let qy = q.bounds.origin.y.0 / sf;
                    let qw = q.bounds.size.width.0 / sf;
                    let qh = q.bounds.size.height.0 / sf;
                    if q.background == panel_bg
                        && qx >= ox + 0.5
                        && qy >= oy + 0.5
                        && qx + qw <= ox + ow - 0.5
                        && qy + qh <= oy + oh - 0.5
                    {
                        inner_min_x = inner_min_x.min(qx);
                        inner_min_y = inner_min_y.min(qy);
                        inner_max_x = inner_max_x.max(qx + qw);
                        inner_max_y = inner_max_y.max(qy + qh);
                    }
                }
                assert!(
                    (inner_min_x - (ox + 1.0)).abs() < 1.0
                        && (inner_min_y - (oy + 1.0)).abs() < 1.0
                        && ((inner_max_x - inner_min_x) - (ow - 2.0)).abs() < 1.0
                        && ((inner_max_y - inner_min_y) - (oh - 2.0)).abs() < 1.0,
                    "expected outlined order card inner panel_background fill"
                );

                // Verify alignment position.
                match align {
                    TradingCardAlign::Left => assert!((ox - (plot_x0 + 16.0)).abs() < 1.5),
                    TradingCardAlign::Center => {
                        let expected_mid = (plot_x0 + plot_x1) * 0.5;
                        assert!((ox + ow * 0.5 - expected_mid).abs() < 1.5);
                    }
                    TradingCardAlign::Right => {
                        assert!(((ox + ow) - (plot_x1 - 16.0)).abs() < 1.5);
                    }
                    _ => unreachable!(),
                }

                // Order line override Solid width=3.0 must paint a full-width quad.
                assert!(window.painted_quads().iter().any(|q| {
                    q.background == order_bg
                        && (q.bounds.size.width.0 / sf - plot_w).abs() < 2.0
                        && (q.bounds.size.height.0 / sf - 3.0).abs() < 0.75
                }));

                // Verify inset order divider quad (26px inside 28px card) and exact hit parity.
                let order_dividers: Vec<f32> = window
                    .painted_quads()
                    .iter()
                    .filter(|q| {
                        let qh = q.bounds.size.height.0 / sf;
                        q.background == order_bg
                            && (qh - 26.0).abs() < 1.5
                            && (q.bounds.size.width.0 / sf) <= 2.5
                    })
                    .map(|q| q.bounds.origin.x.0 / sf)
                    .collect();
                assert_eq!(order_dividers.len(), 1, "expected 1 inset cancel divider");
                let odiv = order_dividers[0];
                let o_mid_y = oy + oh * 0.5;
                assert!(
                    (ox + ow) - odiv > 20.0,
                    "wider CNL label should widen cancel button beyond 20px, got {}",
                    (ox + ow) - odiv
                );

                window.pointer_move(point(px((ox + odiv) * 0.5), px(o_mid_y)), None, cx);
                assert_eq!(
                    last_hit.borrow().as_deref(),
                    Some(r#"OrderBody("ord:1")"#),
                    "align {align:?}: order body hit mismatch"
                );
                window.pointer_move(point(px((odiv + ox + ow) * 0.5), px(o_mid_y)), None, cx);
                assert_eq!(
                    last_hit.borrow().as_deref(),
                    Some(r#"OrderCancel("ord:1")"#),
                    "align {align:?}: order cancel hit mismatch"
                );

                // Position card outlined dividers & hit parity (REV + CLS).
                let (px0, py0, pw, ph) = card_union(window, pos_bg);
                assert!(
                    (ph - 28.0).abs() < 1.0,
                    "expected position card height 28, got {ph}"
                );
                // Position line override Dashed must NOT paint a full-width solid quad.
                assert!(!window.painted_quads().iter().any(|q| {
                    q.background == pos_bg
                        && (q.bounds.size.width.0 / sf - plot_w).abs() < 2.0
                        && (q.bounds.size.height.0 / sf) <= 4.0
                }));

                let mut pos_dividers: Vec<f32> = window
                    .painted_quads()
                    .iter()
                    .filter(|q| {
                        let qh = q.bounds.size.height.0 / sf;
                        q.background == pos_bg
                            && (qh - 26.0).abs() < 1.5
                            && (q.bounds.size.width.0 / sf) <= 2.5
                    })
                    .map(|q| q.bounds.origin.x.0 / sf)
                    .collect();
                pos_dividers.sort_by(f32::total_cmp);
                assert_eq!(pos_dividers.len(), 2, "expected reverse + close dividers");
                let p_mid_y = py0 + ph * 0.5;

                window.pointer_move(
                    point(px((px0 + pos_dividers[0]) * 0.5), px(p_mid_y)),
                    None,
                    cx,
                );
                assert_eq!(
                    last_hit.borrow().as_deref(),
                    Some(r#"PositionBody("pos:1")"#),
                    "align {align:?}: pos body hit mismatch"
                );
                window.pointer_move(
                    point(px((pos_dividers[0] + pos_dividers[1]) * 0.5), px(p_mid_y)),
                    None,
                    cx,
                );
                assert_eq!(
                    last_hit.borrow().as_deref(),
                    Some(r#"PositionReverse("pos:1")"#),
                    "align {align:?}: pos reverse hit mismatch"
                );
                window.pointer_move(
                    point(px((pos_dividers[1] + px0 + pw) * 0.5), px(p_mid_y)),
                    None,
                    cx,
                );
                assert_eq!(
                    last_hit.borrow().as_deref(),
                    Some(r#"PositionClose("pos:1")"#),
                    "align {align:?}: pos close hit mismatch"
                );
            }

            // Global show_axis_tags = false suppresses all axis hits.
            let ax = axis_x.borrow().expect("axis x captured");
            axis_hits.borrow_mut().clear();
            let mut y = 10.0_f32;
            while y < 520.0 {
                window.pointer_move(point(px(ax), px(y)), None, cx);
                y += 4.0;
            }
            assert!(
                axis_hits.borrow().is_empty(),
                "expected no axis hits when show_axis_tags=false, got {:?}",
                axis_hits.borrow()
            );

            // Per-item show_axis_tag = Some(true) overrides global false.
            {
                let mut t = trading.borrow_mut();
                let mut ord = t.orders()[0].clone().with_show_axis_tag(true);
                ord.price = order_price;
                t.try_upsert_order(ord).unwrap();
            }
            chart.update(cx, |c, cx| {
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            axis_hits.borrow_mut().clear();
            let mut y = 10.0_f32;
            while y < 520.0 {
                window.pointer_move(point(px(ax), px(y)), None, cx);
                y += 4.0;
            }
            assert!(
                axis_hits
                    .borrow()
                    .iter()
                    .any(|h| h == r#"OrderBody("ord:1")"#),
                "expected per-order axis tag hit when show_axis_tag=Some(true)"
            );
            assert!(
                !axis_hits
                    .borrow()
                    .iter()
                    .any(|h| h == r#"PositionBody("pos:1")"#),
                "expected pos:1 axis tag to stay hidden"
            );

            // Global show_axis_tags = true with per-order show_axis_tag = Some(false).
            {
                let mut t = trading.borrow_mut();
                let mut style = t.style().clone();
                style.show_axis_tags = true;
                style.card_style = TradingCardStyle::Solid;
                t.try_set_style(style).unwrap();
                let ord = t.orders()[0].clone().with_show_axis_tag(false);
                t.try_upsert_order(ord).unwrap();
            }
            chart.update(cx, |c, cx| {
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            axis_hits.borrow_mut().clear();
            let mut y = 10.0_f32;
            while y < 520.0 {
                window.pointer_move(point(px(ax), px(y)), None, cx);
                y += 4.0;
            }
            assert!(
                !axis_hits
                    .borrow()
                    .iter()
                    .any(|h| h == r#"OrderBody("ord:1")"#),
                "expected ord:1 axis tag suppressed when show_axis_tag=Some(false)"
            );
            assert!(
                axis_hits
                    .borrow()
                    .iter()
                    .any(|h| h == r#"PositionBody("pos:1")"#),
                "expected pos:1 axis tag visible when show_axis_tags=true"
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn trading_solid_alignments_have_hit_parity(cx: &mut TestAppContext) {
        let bars: Vec<Bar> = (0..40)
            .map(|i| {
                let c = 100.0 + i as f64 * 0.25;
                Bar::new(1_000_000 + i * 60_000, c, c + 4.0, c - 4.0, c, 500.0).unwrap()
            })
            .collect();
        let order_color = Color::from_rgb_hex(0x38bdf8);
        let pos_color = Color::from_rgb_hex(0xf59e0b);

        let trading = Rc::new(RefCell::new(TradingPrimitive::new()));
        {
            let mut t = trading.borrow_mut();
            t.try_upsert_order(
                OrderLine::new("ord:solid", TradeSide::Buy, 108.0)
                    .with_quantity_text("0.50")
                    .with_label("LMT")
                    .with_color(order_color)
                    .with_draggable(true)
                    .with_cancellable(true),
            )
            .unwrap();
            t.try_upsert_position(
                PositionLine::new("pos:solid", TradeSide::Sell, 102.0)
                    .with_quantity_text("1.00")
                    .with_pnl_text("+80.00")
                    .with_color(pos_color)
                    .with_closable(true)
                    .with_reversible(true),
            )
            .unwrap();
        }

        let last_hit = Rc::new(RefCell::new(None::<String>));
        let last_hit_cb = last_hit.clone();
        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |c, cx| {
                c.try_set_style(ChartStyle::dark(), cx).unwrap();
                c.try_set_bars(&bars, 0.1, cx).unwrap();
                c.try_add_primitive(Box::new(trading.clone()), cx).unwrap();
                c.set_on_pointer_event(Some(Rc::new(move |ev| {
                    if ev.kind == PointerEventKind::Move {
                        *last_hit_cb.borrow_mut() = ev.hit.as_ref().and_then(|(_, hit)| {
                            TradingHit::parse(hit).map(|th| format!("{th:?}"))
                        });
                    }
                    PointerAction::Propagate
                })));
            });
            chart
        });

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(900.0), px(560.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            let sf = window.scale_factor();
            let darkened_bg = |base: Color, factor: f32| -> Background {
                let mut h = Hsla::from(rgba(base.to_rgba_u32()));
                h.l = (h.l * factor).clamp(0.0, 1.0);
                h.into()
            };
            let order_bg = bg_of(order_color);
            let order_cancel_bg = darkened_bg(order_color, 0.72);
            let pos_bg = bg_of(pos_color);
            let pos_rev_bg = darkened_bg(pos_color, 0.82);
            let pos_close_bg = darkened_bg(pos_color, 0.72);

            let union_matching = |window: &Window, bg: Background| -> (f32, f32, f32, f32) {
                let mut min_x = f32::INFINITY;
                let mut min_y = f32::INFINITY;
                let mut max_x = f32::NEG_INFINITY;
                let mut max_y = f32::NEG_INFINITY;
                for q in window.painted_quads() {
                    let qx = q.bounds.origin.x.0 / sf;
                    let qy = q.bounds.origin.y.0 / sf;
                    let qw = q.bounds.size.width.0 / sf;
                    let qh = q.bounds.size.height.0 / sf;
                    if q.background == bg && qh >= 12.0 && qw < 700.0 {
                        min_x = min_x.min(qx);
                        min_y = min_y.min(qy);
                        max_x = max_x.max(qx + qw);
                        max_y = max_y.max(qy + qh);
                    }
                }
                assert!(min_x.is_finite(), "expected painted solid card/button quad");
                (min_x, min_y, max_x - min_x, max_y - min_y)
            };

            for align in [
                TradingCardAlign::Left,
                TradingCardAlign::Center,
                TradingCardAlign::Right,
            ] {
                trading
                    .borrow_mut()
                    .try_set_style(
                        TradingStyle::default()
                            .with_card_style(TradingCardStyle::Solid)
                            .with_card_align(align)
                            .with_card_height(26.0)
                            .with_card_margin(12.0)
                            .with_button_width(22.0),
                    )
                    .unwrap();
                chart.update(cx, |c, cx| {
                    c.invalidate_primitives(cx);
                });
                window.render_frame(cx);

                let (ox, oy, _ow, oh) = union_matching(window, order_bg);
                let (ocx, ocy, ocw, och) = union_matching(window, order_cancel_bg);
                let (px0, py0, _pw, ph) = union_matching(window, pos_bg);
                let (prx, pry, prw, prh) = union_matching(window, pos_rev_bg);
                let (pcx, pcy, pcw, pch) = union_matching(window, pos_close_bg);

                window.pointer_move(point(px((ox + ocx) * 0.5), px(oy + oh * 0.5)), None, cx);
                assert_eq!(
                    last_hit.borrow().as_deref(),
                    Some(r#"OrderBody("ord:solid")"#)
                );
                window.pointer_move(point(px(ocx + ocw * 0.5), px(ocy + och * 0.5)), None, cx);
                assert_eq!(
                    last_hit.borrow().as_deref(),
                    Some(r#"OrderCancel("ord:solid")"#)
                );
                window.pointer_move(point(px((px0 + prx) * 0.5), px(py0 + ph * 0.5)), None, cx);
                assert_eq!(
                    last_hit.borrow().as_deref(),
                    Some(r#"PositionBody("pos:solid")"#)
                );
                window.pointer_move(point(px(prx + prw * 0.5), px(pry + prh * 0.5)), None, cx);
                assert_eq!(
                    last_hit.borrow().as_deref(),
                    Some(r#"PositionReverse("pos:solid")"#)
                );
                window.pointer_move(point(px(pcx + pcw * 0.5), px(pcy + pch * 0.5)), None, cx);
                assert_eq!(
                    last_hit.borrow().as_deref(),
                    Some(r#"PositionClose("pos:solid")"#)
                );
            }
        })
        .unwrap();
    }
}

#[cfg(feature = "price-line")]
mod price_line_style_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::test::{TestSupportExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Background, Context, Entity, Hsla, InteractiveElement as _, IntoElement,
        ParentElement as _, Render, Styled as _, TestAppContext, Window, div, px, rgba, size,
    };
    use gpui_klinechart::core::{Bar, ChartModel};
    use gpui_klinechart::{
        ChartStyle, Color, KLineChart, PaneId, Primitive, PrimitivePaintContext,
    };
    use gpui_klinechart_overlays::{PriceLineLabelAlign, PriceLinePrimitive, PriceLineSpec};

    struct Host {
        chart: Entity<KLineChart>,
    }

    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("price-line-style-host")
                .test_support()
                .size_full()
                .child(self.chart.clone())
        }
    }

    fn bg_of(color: Color) -> Background {
        Hsla::from(rgba(color.to_rgba_u32())).into()
    }

    #[test]
    fn price_line_label_font_size_validates_atomically_and_updates_margins() {
        let mut pl = PriceLinePrimitive::try_new(PaneId::Main).unwrap();
        let valid = PriceLineSpec::new(100.0)
            .with_label("Entry")
            .with_include_in_autoscale(true)
            .with_label_font_size(20.0);
        let id = pl.try_add(valid.clone()).unwrap();
        assert!(
            pl.try_add(PriceLineSpec::new(101.0).with_label_font_size(0.0))
                .is_err()
        );
        assert!(
            pl.try_add(PriceLineSpec::new(101.0).with_label_font_size(65.0))
                .is_err()
        );
        assert!(
            pl.try_update(id, PriceLineSpec::new(102.0).with_label_font_size(f32::NAN))
                .is_err()
        );
        assert_eq!(pl.len(), 1);
        assert_eq!(pl.get(id), Some(&valid));

        let model = ChartModel::default();
        let style = ChartStyle::dark();
        let expected_top = (f64::from(20.0_f32 * 1.25) + 8.0).ceil();
        assert_eq!(
            pl.autoscale_margins(&model, 0..10, &style, false),
            (expected_top, 0.0)
        );
    }

    #[gpui_kit::test]
    fn price_line_label_alignments_and_font_size_paint_at_expected_positions(
        cx: &mut TestAppContext,
    ) {
        let bars: Vec<Bar> = (0..30)
            .map(|i| {
                let c = 100.0 + i as f64 * 0.2;
                Bar::new(1_000_000 + i * 60_000, c, c + 3.0, c - 3.0, c, 500.0).unwrap()
            })
            .collect();
        let left_c = Color::from_rgb_hex(0x22c55e);
        let mid_c = Color::from_rgb_hex(0x38bdf8);
        let right_c = Color::from_rgb_hex(0xf59e0b);

        let pl = Rc::new(RefCell::new(
            PriceLinePrimitive::try_new(PaneId::Main).unwrap(),
        ));
        {
            let mut p = pl.borrow_mut();
            p.try_add(
                PriceLineSpec::new(101.0)
                    .with_color(left_c)
                    .with_label("LEFT")
                    .with_label_align(PriceLineLabelAlign::Left),
            )
            .unwrap();
            p.try_add(
                PriceLineSpec::new(103.0)
                    .with_color(mid_c)
                    .with_label("MID")
                    .with_label_align(PriceLineLabelAlign::Center)
                    .with_label_font_size(18.0),
            )
            .unwrap();
            p.try_add(
                PriceLineSpec::new(105.0)
                    .with_color(right_c)
                    .with_label("RIGHT")
                    .with_label_align(PriceLineLabelAlign::Right),
            )
            .unwrap();
        }

        let plot_span = Rc::new(RefCell::new(None::<(f32, f32)>));
        struct Probe(Rc<RefCell<Option<(f32, f32)>>>);
        impl Primitive for Probe {
            fn is_hit_testable(&self) -> bool {
                false
            }
            fn paint_plot(
                &self,
                ctx: &PrimitivePaintContext<'_>,
                _window: &mut Window,
                _cx: &mut gpui_kit::App,
            ) {
                let plot = ctx.plot_bounds();
                let x0 = f32::from(plot.origin.x);
                *self.0.borrow_mut() = Some((x0, x0 + f32::from(plot.size.width)));
            }
        }

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |c, cx| {
                c.try_set_bars(&bars, 0.1, cx).unwrap();
                c.try_add_primitive(Box::new(Probe(plot_span.clone())), cx)
                    .unwrap();
                c.try_add_primitive(Box::new(pl.clone()), cx).unwrap();
            });
            chart
        });

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(860.0), px(500.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);
            let sf = window.scale_factor();
            let (x0, x1) = plot_span.borrow().unwrap();

            let find_pill = |color: Color| -> (f32, f32, f32) {
                let target = bg_of(color);
                window
                    .painted_quads()
                    .iter()
                    .filter(|q| {
                        let qx = q.bounds.origin.x.0 / sf;
                        let qw = q.bounds.size.width.0 / sf;
                        let qh = q.bounds.size.height.0 / sf;
                        q.background == target && qx < x1 && qw > 15.0 && qw < 200.0 && qh > 10.0
                    })
                    .map(|q| {
                        (
                            q.bounds.origin.x.0 / sf,
                            q.bounds.size.width.0 / sf,
                            q.bounds.size.height.0 / sf,
                        )
                    })
                    .next()
                    .expect("expected painted pill quad")
            };

            let (lx, _lw, lh) = find_pill(left_c);
            let (mx, mw, mh) = find_pill(mid_c);
            let (rx, rw, _rh) = find_pill(right_c);

            assert!((lx - (x0 + 6.0)).abs() < 1.5);
            assert!(((mx + mw * 0.5) - (x0 + x1) * 0.5).abs() < 1.5);
            assert!(((rx + rw) - (x1 - 6.0)).abs() < 1.5);
            assert!(
                mh > lh + 6.0,
                "expected 18px label pill ({mh}) taller than default ({lh})"
            );
        })
        .unwrap();
    }
}

#[cfg(feature = "marks")]
mod marks_style_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::test::{TestEventExt as _, TestSupportExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
        Render, Styled as _, TestAppContext, Window, div, point, px, size,
    };
    use gpui_klinechart::core::{Bar, ChartModel};
    use gpui_klinechart::{
        ChartStyle, Color, KLineChart, PaneId, PointerAction, PointerEventKind, Primitive,
        PrimitivePaintContext,
    };
    use gpui_klinechart_overlays::{
        BarMark, MarkHit, MarkPosition, MarkShape, MarksPrimitive, TimescaleMark,
    };

    struct Host {
        chart: Entity<KLineChart>,
    }

    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("marks-style-host")
                .test_support()
                .size_full()
                .child(self.chart.clone())
        }
    }

    #[test]
    fn marks_style_setters_validate_atomically() {
        let mut marks = MarksPrimitive::try_new(PaneId::Main).unwrap();
        assert_eq!(marks.timescale_bubble_radius(), 9.0);
        assert_eq!(marks.bar_mark_font_size(), None);
        assert_eq!(marks.bar_mark_text_color(), None);

        assert!(marks.try_set_timescale_bubble_radius(3.9).is_err());
        assert!(marks.try_set_timescale_bubble_radius(32.1).is_err());
        assert!(marks.try_set_timescale_bubble_radius(f32::NAN).is_err());
        assert_eq!(marks.timescale_bubble_radius(), 9.0);
        marks.try_set_timescale_bubble_radius(18.0).unwrap();
        assert_eq!(marks.timescale_bubble_radius(), 18.0);

        assert!(marks.try_set_bar_mark_font_size(Some(0.0)).is_err());
        assert!(marks.try_set_bar_mark_font_size(Some(65.0)).is_err());
        assert!(marks.try_set_bar_mark_font_size(Some(f32::NAN)).is_err());
        assert_eq!(marks.bar_mark_font_size(), None);
        marks.try_set_bar_mark_font_size(Some(14.0)).unwrap();
        assert_eq!(marks.bar_mark_font_size(), Some(14.0));

        let c = Color::from_rgb_hex(0xf59e0b);
        marks.set_bar_mark_text_color(Some(c));
        assert_eq!(marks.bar_mark_text_color(), Some(c));
        marks.set_bar_mark_text_color(None);
        assert_eq!(marks.bar_mark_text_color(), None);

        let mut model = ChartModel::default();
        model
            .store_mut()
            .try_append(Bar::new(100, 10.0, 12.0, 9.0, 11.0, 100.0).unwrap())
            .unwrap();
        marks
            .try_set_timescale_marks(vec![TimescaleMark {
                id: "evt:1".to_owned(),
                timestamp: 100,
                label: "E".to_owned(),
                color: None,
                tooltip: None,
                priority: 1,
            }])
            .unwrap();
        let (_, bot) = marks.autoscale_margins(&model, 0..1, &ChartStyle::dark(), false);
        assert!(bot >= (18.0 + 3.0 + 18.0 + 4.0));

        // Bar mark autoscale_margins tracks custom bar_mark_font_size.
        marks
            .try_set_bar_marks(vec![BarMark {
                id: "bm:m".to_owned(),
                timestamp: 100,
                position: MarkPosition::AboveBar,
                shape: MarkShape::ArrowDown,
                color: None,
                size: 10.0,
                text: Some("TP".to_owned()),
                tooltip: None,
            }])
            .unwrap();
        let (top_14, _) = marks.autoscale_margins(&model, 0..1, &ChartStyle::dark(), false);
        marks.try_set_bar_mark_font_size(Some(22.0)).unwrap();
        let (top_22, _) = marks.autoscale_margins(&model, 0..1, &ChartStyle::dark(), false);
        assert_eq!(top_14, 40.0);
        assert_eq!(top_22, 50.0);
    }

    #[gpui_kit::test]
    fn marks_timescale_bubble_radius_matches_hit_test_and_renders_bar_text_overrides(
        cx: &mut TestAppContext,
    ) {
        let bars: Vec<Bar> = (0..30)
            .map(|i| {
                let c = 100.0 + i as f64 * 0.2;
                Bar::new(1_000_000 + i * 60_000, c, c + 2.0, c - 2.0, c, 500.0).unwrap()
            })
            .collect();
        let evt_ts = bars[15].timestamp;
        let evt_color = Color::from_rgb_hex(0x38bdf8);

        let marks = Rc::new(RefCell::new(MarksPrimitive::try_new(PaneId::Main).unwrap()));
        {
            let mut m = marks.borrow_mut();
            m.try_set_bar_marks(vec![BarMark {
                id: "bm:1".to_owned(),
                timestamp: bars[10].timestamp,
                position: MarkPosition::BelowBar,
                shape: MarkShape::ArrowUp,
                color: None,
                size: 10.0,
                text: Some("BUY".to_owned()),
                tooltip: None,
            }])
            .unwrap();
            m.try_set_timescale_marks(vec![TimescaleMark {
                id: "evt:1".to_owned(),
                timestamp: evt_ts,
                label: "E".to_owned(),
                color: Some(evt_color),
                tooltip: None,
                priority: 5,
            }])
            .unwrap();
            m.try_set_bar_mark_font_size(Some(14.0)).unwrap();
            m.set_bar_mark_text_color(Some(Color::from_rgb_hex(0xf59e0b)));
            m.try_set_timescale_bubble_radius(18.0).unwrap();
        }

        let evt_x = Rc::new(RefCell::new(None::<f32>));
        let plot_bottom = Rc::new(RefCell::new(None::<f32>));
        struct Probe {
            ts: i64,
            evt_x: Rc<RefCell<Option<f32>>>,
            plot_bottom: Rc<RefCell<Option<f32>>>,
        }
        impl Primitive for Probe {
            fn is_hit_testable(&self) -> bool {
                false
            }
            fn paint_plot(
                &self,
                ctx: &PrimitivePaintContext<'_>,
                _window: &mut Window,
                _cx: &mut gpui_kit::App,
            ) {
                *self.evt_x.borrow_mut() = ctx.timestamp_to_x(self.ts).map(|x| x as f32);
                let plot = ctx.plot_bounds();
                *self.plot_bottom.borrow_mut() =
                    Some(f32::from(plot.origin.y) + f32::from(plot.size.height));
            }
        }

        let last_hit = Rc::new(RefCell::new(None::<String>));
        let last_hit_cb = last_hit.clone();
        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |c, cx| {
                c.try_set_bars(&bars, 0.1, cx).unwrap();
                c.try_add_primitive(
                    Box::new(Probe {
                        ts: evt_ts,
                        evt_x: evt_x.clone(),
                        plot_bottom: plot_bottom.clone(),
                    }),
                    cx,
                )
                .unwrap();
                c.try_add_primitive(Box::new(marks.clone()), cx).unwrap();
                c.set_on_pointer_event(Some(Rc::new(move |ev| {
                    if ev.kind == PointerEventKind::Move {
                        *last_hit_cb.borrow_mut() = ev
                            .hit
                            .as_ref()
                            .and_then(|(_, h)| MarkHit::parse(h).map(|mh| format!("{mh:?}")));
                    }
                    PointerAction::Propagate
                })));
            });
            chart
        });

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(800.0), px(500.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);
            let sf = window.scale_factor();
            let bx = evt_x.borrow().unwrap();
            let bottom = plot_bottom.borrow().unwrap();
            let by_large = bottom - 21.0;

            // Painted bubble diameter equals 2 * 18 = 36px.
            assert!(window.painted_quads().iter().any(|q| {
                (q.bounds.size.width.0 / sf - 36.0).abs() < 1.0
                    && (q.bounds.size.height.0 / sf - 36.0).abs() < 1.0
            }));

            window.pointer_move(point(px(bx), px(by_large - 16.0)), None, cx);
            assert_eq!(last_hit.borrow().as_deref(), Some(r#"Timescale("evt:1")"#));

            // Shrink radius to 5.0; 16px above the center must miss now.
            marks
                .borrow_mut()
                .try_set_timescale_bubble_radius(5.0)
                .unwrap();
            chart.update(cx, |c, cx| {
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            let by_small = bottom - 12.0;
            assert!(window.painted_quads().iter().any(|q| {
                (q.bounds.size.width.0 / sf - 10.0).abs() < 1.0
                    && (q.bounds.size.height.0 / sf - 10.0).abs() < 1.0
            }));

            window.pointer_move(point(px(bx), px(by_small - 16.0)), None, cx);
            assert_eq!(last_hit.borrow().as_deref(), None);

            // Adding a second mark ~2 bars away (~30px at bar_spacing): separate at r=9 (gap 26),
            // clustered into a single bubble at r=18 (gap 44).
            let evt_color_bg: gpui_kit::Background =
                gpui_kit::Hsla::from(gpui_kit::rgba(evt_color.to_rgba_u32())).into();
            marks
                .borrow_mut()
                .try_set_timescale_marks(vec![
                    TimescaleMark {
                        id: "evt:1".to_owned(),
                        timestamp: bars[14].timestamp,
                        label: "A".to_owned(),
                        color: Some(evt_color),
                        tooltip: None,
                        priority: 5,
                    },
                    TimescaleMark {
                        id: "evt:2".to_owned(),
                        timestamp: bars[16].timestamp,
                        label: "B".to_owned(),
                        color: Some(evt_color),
                        tooltip: None,
                        priority: 3,
                    },
                ])
                .unwrap();
            let count_bubbles = |window: &Window, diam: f32| -> usize {
                window
                    .painted_quads()
                    .iter()
                    .filter(|q| {
                        let mut c = gpui_kit::Hsla::from(gpui_kit::rgba(evt_color.to_rgba_u32()));
                        c.a *= 0.86;
                        let bg: gpui_kit::Background = c.into();
                        (q.background == evt_color_bg || q.background == bg)
                            && (q.bounds.size.width.0 / sf - diam).abs() < 1.0
                            && (q.bounds.size.height.0 / sf - diam).abs() < 1.0
                    })
                    .count()
            };
            // Ensure ~32px horizontal separation between bars[14] and bars[16].
            marks
                .borrow_mut()
                .try_set_timescale_bubble_radius(9.0)
                .unwrap();
            chart.update(cx, |c, cx| {
                c.try_set_bar_spacing(16.0, cx).unwrap();
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            let count_r9 = count_bubbles(window, 18.0);
            assert!(
                count_r9 >= 2,
                "expected 2 distinct bubbles at r=9 with 32px spacing, got {count_r9}"
            );

            marks
                .borrow_mut()
                .try_set_timescale_bubble_radius(18.0)
                .unwrap();
            chart.update(cx, |c, cx| {
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            let count_r18 = count_bubbles(window, 36.0);
            assert!(
                count_r18 < count_r9,
                "expected enlarged cluster gap at r=18 to merge bubbles: {count_r18} vs {count_r9}"
            );
        })
        .unwrap();
    }
}

#[cfg(feature = "extremes")]
mod extremes_style_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::test::{TestSupportExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
        Render, Styled as _, TestAppContext, Window, div, px, size,
    };
    use gpui_klinechart::KLineChart;
    use gpui_klinechart::core::Bar;
    use gpui_klinechart_overlays::ExtremesPrimitive;

    struct Host {
        chart: Entity<KLineChart>,
    }

    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("extremes-style-host")
                .test_support()
                .size_full()
                .child(self.chart.clone())
        }
    }

    #[gpui_kit::test]
    fn extremes_stem_width_validates_atomically_and_renders(cx: &mut TestAppContext) {
        use gpui_klinechart::ChartStyle;
        use gpui_klinechart::Primitive as _;
        use gpui_klinechart::core::ChartModel;

        let mut ext = ExtremesPrimitive::new();
        assert_eq!(ext.stem_width(), 1.25);
        for bad in [0.0, -1.0, 16.1, f32::NAN, f32::INFINITY] {
            assert!(ext.try_set_stem_width(bad).is_err());
            assert_eq!(ext.stem_width(), 1.25);
        }
        let model = ChartModel::default();
        let style = ChartStyle::dark();
        let margins_default = ext.autoscale_margins(&model, 0..10, &style, false);
        ext.try_set_stem_width(16.0).unwrap();
        assert_eq!(ext.stem_width(), 16.0);
        ext.try_set_stem_width(4.0).unwrap();
        assert_eq!(ext.stem_width(), 4.0);
        assert_eq!(
            ext.autoscale_margins(&model, 0..10, &style, false),
            margins_default
        );

        let bars: Vec<Bar> = (0..25)
            .map(|i| {
                let c = 100.0 + (i as f64 * 0.3).sin() * 5.0;
                Bar::new(1_000_000 + i * 60_000, c, c + 1.5, c - 1.5, c, 200.0).unwrap()
            })
            .collect();
        let ext = Rc::new(RefCell::new(ext));
        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |c, cx| {
                c.try_set_bars(&bars, 0.1, cx).unwrap();
                c.try_add_primitive(Box::new(ext.clone()), cx).unwrap();
            });
            chart
        });
        let w_chart = chart.clone();
        let window = cx.open_window(size(px(800.0), px(480.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);
            assert!(!window.painted_quads().is_empty());
        })
        .unwrap();
    }
}

#[cfg(feature = "volume-profile")]
mod volume_profile_style_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::test::{TestSupportExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Background, Context, Entity, Hsla, InteractiveElement as _, IntoElement,
        ParentElement as _, Render, Styled as _, TestAppContext, Window, div, px, rgba, size,
    };
    use gpui_klinechart::core::Bar;
    use gpui_klinechart::{Color, KLineChart, LinePattern, Primitive, PrimitivePaintContext};
    use gpui_klinechart_overlays::{VolumeProfilePrimitive, VolumeProfileStyle};

    struct Host {
        chart: Entity<KLineChart>,
    }

    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("vp-style-host")
                .test_support()
                .size_full()
                .child(self.chart.clone())
        }
    }

    fn bg_of(color: Color) -> Background {
        Hsla::from(rgba(color.to_rgba_u32())).into()
    }

    #[test]
    fn volume_profile_line_styles_validate_atomically() {
        let mut vp = VolumeProfilePrimitive::new();
        let orig = vp.style().clone();
        assert_eq!(orig.poc_line_width, 1.5);
        assert_eq!(orig.poc_line_pattern, LinePattern::Solid);
        assert_eq!(orig.value_area_line_width, 1.0);
        assert_eq!(
            orig.value_area_line_pattern,
            LinePattern::Dashed {
                dash: 4.0,
                gap: 4.0
            }
        );

        let bad_cases = [
            orig.clone().with_poc_line_width(0.0),
            orig.clone().with_poc_line_width(f32::NAN),
            orig.clone().with_poc_line_pattern(LinePattern::Dashed {
                dash: 0.0,
                gap: 2.0,
            }),
            orig.clone().with_value_area_line_width(-1.0),
            orig.clone()
                .with_value_area_line_pattern(LinePattern::Dashed {
                    dash: 2.0,
                    gap: 0.0,
                }),
        ];
        for bad in bad_cases {
            assert!(bad.validate().is_err());
            assert!(vp.try_set_style(bad).is_err());
            assert_eq!(vp.style(), &orig);
        }
    }

    #[gpui_kit::test]
    fn volume_profile_poc_and_va_line_width_and_pattern_render_correctly(cx: &mut TestAppContext) {
        let bars: Vec<Bar> = (0..40)
            .map(|i| {
                let c = 100.0 + (i as f64 * 0.25).sin() * 4.0;
                Bar::new(1_000_000 + i * 60_000, c, c + 2.0, c - 2.0, c + 0.3, 800.0).unwrap()
            })
            .collect();
        let poc_c = Color::from_rgb_hex(0xf59e0b);
        let va_c = Color::from_rgb_hex(0x38bdf8);

        let vp = Rc::new(RefCell::new(VolumeProfilePrimitive::new()));
        let style = VolumeProfileStyle::default()
            .with_poc_color(poc_c)
            .with_value_area_line_color(va_c)
            .with_poc_line_width(3.0)
            .with_poc_line_pattern(LinePattern::Solid)
            .with_value_area_line_width(2.0)
            .with_value_area_line_pattern(LinePattern::Solid);
        vp.borrow_mut().try_set_style(style).unwrap();

        let plot_w = Rc::new(RefCell::new(None::<f32>));
        struct Probe(Rc<RefCell<Option<f32>>>);
        impl Primitive for Probe {
            fn is_hit_testable(&self) -> bool {
                false
            }
            fn paint_plot(
                &self,
                ctx: &PrimitivePaintContext<'_>,
                _window: &mut Window,
                _cx: &mut gpui_kit::App,
            ) {
                *self.0.borrow_mut() = Some(f32::from(ctx.plot_bounds().size.width));
            }
        }

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |c, cx| {
                c.try_set_bars(&bars, 0.1, cx).unwrap();
                c.try_add_primitive(Box::new(Probe(plot_w.clone())), cx)
                    .unwrap();
                c.try_add_primitive(Box::new(vp.clone()), cx).unwrap();
            });
            chart
        });
        let w_chart = chart.clone();
        let window = cx.open_window(size(px(860.0), px(500.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);
            let sf = window.scale_factor();
            let pw = plot_w.borrow().unwrap();
            let poc_bg = bg_of(poc_c);
            let va_bg = bg_of(va_c);

            let poc_solid_count = window
                .painted_quads()
                .iter()
                .filter(|q| {
                    q.background == poc_bg
                        && (q.bounds.size.width.0 / sf - pw).abs() < 2.0
                        && (q.bounds.size.height.0 / sf - 3.0).abs() < 0.75
                })
                .count();
            assert_eq!(poc_solid_count, 1, "expected 1 solid 3px POC line quad");

            let va_solid_count = window
                .painted_quads()
                .iter()
                .filter(|q| {
                    q.background == va_bg
                        && (q.bounds.size.width.0 / sf - pw).abs() < 2.0
                        && (q.bounds.size.height.0 / sf - 2.0).abs() < 0.75
                })
                .count();
            assert_eq!(va_solid_count, 2, "expected 2 solid 2px VA line quads");

            // Switching POC line to Dashed removes the solid POC quad.
            let mut dashed_style = vp.borrow().style().clone();
            dashed_style.poc_line_pattern = LinePattern::Dashed {
                dash: 5.0,
                gap: 3.0,
            };
            vp.borrow_mut().try_set_style(dashed_style).unwrap();
            chart.update(cx, |c, cx| {
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            let poc_solid_after = window
                .painted_quads()
                .iter()
                .filter(|q| q.background == poc_bg && (q.bounds.size.width.0 / sf - pw).abs() < 2.0)
                .count();
            assert_eq!(
                poc_solid_after, 0,
                "expected dashed POC line to use path, not solid quad"
            );
        })
        .unwrap();
    }
}

//! Integration tests for `CrosshairActionPrimitive`.

mod rfc_common;

#[cfg(feature = "crosshair-action")]
mod crosshair_action_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
    use gpui_kit::{AppContext as _, MouseButton, TestAppContext, point, px, size};
    use gpui_klinechart::core::ValueSeries;
    use gpui_klinechart::{
        Color, KLineChart, PaneId, PinnedCrosshair, PointerAction, PointerEventKind, Primitive,
        PrimitiveHit, PrimitiveLayer, PrimitiveScope, SeriesAppearance,
    };
    use gpui_klinechart_overlays::{
        CrosshairActionHit, CrosshairActionPrimitive, CrosshairActionStyle, OverlayError,
    };

    use super::rfc_common::{Host, sample_bars};

    #[test]
    fn crosshair_action_style_validation_is_atomic_and_parses_exact_hit() {
        assert_eq!(
            CrosshairActionHit::parse(&PrimitiveHit::new("crosshair_action:button", None)),
            Some(CrosshairActionHit::Button)
        );
        assert_eq!(
            CrosshairActionHit::parse(&PrimitiveHit::new("crosshair_action:button:extra", None)),
            None
        );
        assert_eq!(
            CrosshairActionHit::parse(&PrimitiveHit::new("other:button", None)),
            None
        );

        assert!(matches!(
            CrosshairActionPrimitive::try_new(PaneId::named("   ")),
            Err(OverlayError::InvalidPaneId { .. })
        ));

        let mut prim = CrosshairActionPrimitive::new();
        assert_eq!(prim.pane(), &PaneId::Main);
        assert!(prim.is_visible());
        assert_eq!(prim.scope(), PrimitiveScope::Pane(PaneId::Main));
        assert_eq!(prim.layer(), PrimitiveLayer::AboveCrosshair);
        assert!(prim.is_hit_testable());

        let valid = CrosshairActionStyle::default()
            .with_size(22.0)
            .with_right_margin(6.0)
            .with_corner_radius(4.0)
            .with_label("Alert")
            .with_font_size(12.0)
            .with_background(Color::from_rgb_hex(0x112233))
            .with_hover_background(Color::from_rgb_hex(0x22aa88))
            .with_active_background(Color::from_rgb_hex(0x3366ff))
            .with_text_color(Color::from_rgb_hex(0xffffff))
            .with_active_text_color(Color::from_rgb_hex(0x000000))
            .with_border_color(Color::from_rgb_hex(0x445566));
        prim.try_set_style(valid.clone()).unwrap();
        assert_eq!(prim.style(), &valid);

        let invalids = [
            valid.clone().with_size(7.5),
            valid.clone().with_size(49.0),
            valid.clone().with_size(f32::NAN),
            valid.clone().with_right_margin(-1.0),
            valid.clone().with_right_margin(65.0),
            valid.clone().with_corner_radius(-0.5),
            valid.clone().with_corner_radius(f32::INFINITY),
            valid.clone().with_label("   "),
            valid.clone().with_font_size(0.0),
            valid.clone().with_font_size(49.0),
        ];
        for bad in invalids {
            assert!(prim.try_set_style(bad).is_err());
            assert_eq!(prim.style(), &valid);
        }
    }

    #[gpui_kit::test]
    fn crosshair_action_hit_hover_pin_visibility_subpane_and_consume_without_pan(
        cx: &mut TestAppContext,
    ) {
        let bars = sample_bars();
        let sub_pane = PaneId::named("sub");
        let mut sub_series = ValueSeries::new();
        let sub_points: Vec<(i64, Option<f64>)> =
            bars.iter().map(|b| (b.timestamp, Some(b.volume))).collect();
        sub_series.try_replace_all(&sub_points).unwrap();

        let action_prim = Rc::new(RefCell::new(CrosshairActionPrimitive::new()));
        let seen_hits = Rc::new(RefCell::new(Vec::<Option<CrosshairActionHit>>::new()));
        let seen_cb = seen_hits.clone();
        let consumed_click = Rc::new(RefCell::new(false));
        let consumed_cb = consumed_click.clone();

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.08, cx).unwrap();
                chart
                    .try_add_series(
                        sub_series,
                        sub_pane.clone(),
                        SeriesAppearance::ThemeLine {
                            palette_slot: 0,
                            overrides: Default::default(),
                        },
                        cx,
                    )
                    .unwrap();
                chart
                    .try_add_primitive(Box::new(action_prim.clone()), cx)
                    .unwrap();
                chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                    let parsed = ev
                        .hit
                        .as_ref()
                        .and_then(|(_, hit)| CrosshairActionHit::parse(hit));
                    if ev.kind == PointerEventKind::Move {
                        seen_cb.borrow_mut().push(parsed);
                    }
                    if ev.kind == PointerEventKind::Down
                        && ev.button == Some(MouseButton::Left)
                        && parsed == Some(CrosshairActionHit::Button)
                    {
                        *consumed_cb.borrow_mut() = true;
                        return PointerAction::Consume;
                    }
                    PointerAction::Propagate
                })));
            });
            chart
        });

        let w_chart = chart.clone();
        let win: gpui_kit::AnyWindowHandle = cx
            .open_window(size(px(900.0), px(540.0)), move |_, _| Host {
                chart: w_chart,
            })
            .into();

        let (btn_x, main_y, sub_y) = win
            .update(cx, |_, window, cx| {
                window.render_frame(cx);
                let metrics = chart.read(cx).layout_metrics().unwrap();
                let ox = f32::from(metrics.container_bounds.origin.x);
                let oy = f32::from(metrics.container_bounds.origin.y);
                let main_rect = metrics
                    .pane_rects
                    .iter()
                    .find(|(p, _)| p == &PaneId::Main)
                    .unwrap()
                    .1;
                let sub_rect = metrics
                    .pane_rects
                    .iter()
                    .find(|(p, _)| p == &sub_pane)
                    .unwrap()
                    .1;
                let btn_x =
                    ox + f32::from(main_rect.origin.x) + f32::from(main_rect.size.width) - 11.0;
                let main_y =
                    oy + f32::from(main_rect.origin.y) + f32::from(main_rect.size.height) * 0.5;
                let sub_y =
                    oy + f32::from(sub_rect.origin.y) + f32::from(sub_rect.size.height) * 0.5;
                (btn_x, main_y, sub_y)
            })
            .unwrap();

        // Hover over button on Main hits CrosshairActionHit::Button and renders hover state.
        win.update(cx, |_, window, cx| {
            seen_hits.borrow_mut().clear();
            window.pointer_move(point(px(btn_x), px(main_y)), None, cx);
            window.render_frame(cx);
        })
        .unwrap();
        assert!(
            seen_hits
                .borrow()
                .contains(&Some(CrosshairActionHit::Button)),
            "expected button hit while hovering Main right edge: {:?}",
            seen_hits.borrow()
        );

        // Clicking `+` and dragging horizontally consumes without panning the chart.
        let before_range = cx.update(|cx| chart.read(cx).visible_logical_range().unwrap());
        win.update(cx, |_, window, cx| {
            window.pointer_down(point(px(btn_x), px(main_y)), MouseButton::Left, cx);
            window.pointer_move(
                point(px(btn_x - 120.0), px(main_y)),
                Some(MouseButton::Left),
                cx,
            );
            window.pointer_up(point(px(btn_x - 120.0), px(main_y)), MouseButton::Left, cx);
            window.render_frame(cx);
        })
        .unwrap();
        assert!(*consumed_click.borrow());
        let after_range = cx.update(|cx| chart.read(cx).visible_logical_range().unwrap());
        assert_eq!(before_range, after_range, "clicking `+` must not pan");

        // Subpane isolation: moving cursor onto subpane hides Main's `+` button.
        win.update(cx, |_, window, cx| {
            seen_hits.borrow_mut().clear();
            window.pointer_move(point(px(btn_x), px(sub_y)), None, cx);
            window.render_frame(cx);
        })
        .unwrap();
        assert!(
            seen_hits.borrow().iter().all(Option::is_none),
            "Main's button must not hit while crosshair is on subpane: {:?}",
            seen_hits.borrow()
        );

        // set_visible(false) suppresses hits even on Main.
        action_prim.borrow_mut().set_visible(false);
        win.update(cx, |_, window, cx| {
            chart.update(cx, |c, cx| {
                let _ = c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            seen_hits.borrow_mut().clear();
            window.pointer_move(point(px(btn_x), px(main_y)), None, cx);
            window.render_frame(cx);
        })
        .unwrap();
        assert!(seen_hits.borrow().iter().all(Option::is_none));
        action_prim.borrow_mut().set_visible(true);

        // Pinned highlight path: pin crosshair on Main, render, and verify button hit at pinned y.
        let pin_price = bars[30].close;
        let pin_y = win
            .update(cx, |_, window, cx| {
                chart.update(cx, |c, cx| {
                    let _ = c.invalidate_primitives(cx);
                    c.try_set_pinned_crosshair(
                        Some(PinnedCrosshair::at_value(PaneId::Main, pin_price)),
                        cx,
                    )
                    .unwrap();
                });
                window.render_frame(cx);
                let py = chart.read(cx).value_to_y(&PaneId::Main, pin_price).unwrap() as f32;
                seen_hits.borrow_mut().clear();
                window.pointer_move(point(px(btn_x), px(py)), None, cx);
                window.render_frame(cx);
                py
            })
            .unwrap();
        assert!(pin_y.is_finite());
        assert!(
            seen_hits
                .borrow()
                .contains(&Some(CrosshairActionHit::Button)),
            "pinned crosshair must keep button hit-testable at pinned y"
        );
    }

    #[cfg(feature = "serde")]
    #[test]
    fn crosshair_action_style_serde_roundtrip() {
        let style = CrosshairActionStyle::default()
            .with_size(20.0)
            .with_right_margin(4.0)
            .with_corner_radius(3.0)
            .with_label("×")
            .with_font_size(14.0)
            .with_background(Color::from_rgb_hex(0x101820))
            .with_hover_background(Color::from_rgb_hex(0x26a69a))
            .with_active_background(Color::from_rgb_hex(0x58a6ff))
            .with_text_color(Color::from_rgb_hex(0xffffff))
            .with_active_text_color(Color::from_rgb_hex(0x0d1117))
            .with_border_color(Color::from_rgb_hex(0x30363d));
        let json = serde_json::to_string(&style).unwrap();
        let back: CrosshairActionStyle = serde_json::from_str(&json).unwrap();
        assert_eq!(back, style);
        let defaulted: CrosshairActionStyle = serde_json::from_str("{}").unwrap();
        assert_eq!(defaulted, CrosshairActionStyle::default());
    }

    #[gpui_kit::test]
    fn crosshair_action_plus_icon_is_geometrically_centered(cx: &mut TestAppContext) {
        let bars = sample_bars();
        let action_prim = Rc::new(RefCell::new(CrosshairActionPrimitive::new()));
        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.08, cx).unwrap();
                chart
                    .try_add_primitive(Box::new(action_prim.clone()), cx)
                    .unwrap();
                chart
                    .try_set_pinned_crosshair(
                        Some(PinnedCrosshair::at_value(PaneId::Main, bars[25].close)),
                        cx,
                    )
                    .unwrap();
            });
            chart
        });

        let win = cx.open_window(size(px(800.0), px(480.0)), |_w, _cx| Host {
            chart: chart.clone(),
        });
        cx.update_window(win.into(), |_, window, cx| {
            window.render_frame(cx);
            let sf = window.scale_factor();
            let quads = window.painted_quads();
            let btn_idx = quads
                .iter()
                .rposition(|q| {
                    (q.bounds.size.width.0 / sf - 18.0).abs() < 0.25
                        && (q.bounds.size.height.0 / sf - 18.0).abs() < 0.25
                })
                .expect("expected 18x18 crosshair action button quad");
            assert!(
                btn_idx + 2 < quads.len(),
                "expected 2 plus icon bar quads immediately after button frame"
            );
            let btn = quads[btn_idx].bounds;
            let h_bar = quads[btn_idx + 1].bounds;
            let v_bar = quads[btn_idx + 2].bounds;

            let btn_cx = btn.origin.x.0 + btn.size.width.0 * 0.5;
            let btn_cy = btn.origin.y.0 + btn.size.height.0 * 0.5;
            let h_cx = h_bar.origin.x.0 + h_bar.size.width.0 * 0.5;
            let h_cy = h_bar.origin.y.0 + h_bar.size.height.0 * 0.5;
            let v_cx = v_bar.origin.x.0 + v_bar.size.width.0 * 0.5;
            let v_cy = v_bar.origin.y.0 + v_bar.size.height.0 * 0.5;

            assert!((h_cx - btn_cx).abs() < 1e-3, "h_cx={h_cx} btn_cx={btn_cx}");
            assert!((h_cy - btn_cy).abs() < 1e-3, "h_cy={h_cy} btn_cy={btn_cy}");
            assert!((v_cx - btn_cx).abs() < 1e-3, "v_cx={v_cx} btn_cx={btn_cx}");
            assert!((v_cy - btn_cy).abs() < 1e-3, "v_cy={v_cy} btn_cy={btn_cy}");
            assert!((h_bar.size.width.0 - v_bar.size.height.0).abs() < 1e-3);
            assert!((h_bar.size.height.0 - v_bar.size.width.0).abs() < 1e-3);
        })
        .unwrap();
    }
}

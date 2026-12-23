//! Integration tests for `TradingInteractionHelper` and `TradingAction`.

mod rfc_common;

#[cfg(feature = "trading")]
mod trading_helper_tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, KeyDownEvent, Keystroke, Modifiers, MouseButton, TestAppContext, point,
        px, size,
    };
    use gpui_klinechart::{
        ChartPointerEvent, KLineChart, PaneId, PointerAction, PointerEventKind, PrimitiveHit,
    };
    use gpui_klinechart_overlays::{
        ExecutionMark, OrderLine, PositionLine, TradeSide, TradingAction, TradingHit,
        TradingInteractionHelper, TradingPrimitive,
    };

    use super::rfc_common::{Host, sample_bars};

    fn esc_event() -> KeyDownEvent {
        KeyDownEvent {
            keystroke: Keystroke {
                modifiers: Modifiers::default(),
                key: "escape".to_owned(),
                key_char: None,
            },
            is_held: false,
            prefer_character_input: false,
        }
    }

    fn find_x_for_hit(
        win: &gpui_kit::AnyWindowHandle,
        cx: &mut TestAppContext,
        y: f32,
        last_hit: &Rc<RefCell<Option<String>>>,
        predicate: impl Fn(&TradingHit<'_>) -> bool,
    ) -> Option<f32> {
        let mut found = None;
        win.update(cx, |_, window, cx| {
            let mut x = 860.0_f32;
            while x >= 100.0 {
                last_hit.borrow_mut().take();
                window.pointer_move(point(px(x), px(y)), None, cx);
                let hit_str = last_hit.borrow().clone();
                if let Some(raw) = hit_str {
                    let ph = gpui_klinechart::PrimitiveHit::new(raw, None);
                    if let Some(th) = TradingHit::parse(&ph)
                        && predicate(&th)
                    {
                        found = Some(x);
                        break;
                    }
                }
                x -= 4.0;
            }
        })
        .unwrap();
        found
    }

    #[gpui_kit::test]
    fn trading_helper_drag_snap_rollback_buttons_and_external_delete(cx: &mut TestAppContext) {
        let bars = sample_bars();
        let trading = Rc::new(RefCell::new(TradingPrimitive::new()));
        let ord_drag_price = bars[30].close;
        let ord_fixed_price = bars[10].close;
        let pos_price = bars[20].close;
        let pos_locked_price = bars[40].close;
        {
            let mut t = trading.borrow_mut();
            t.set_include_in_autoscale(true);
            t.try_upsert_order(
                OrderLine::new("ord:drag", TradeSide::Buy, ord_drag_price)
                    .with_quantity_text("1.0")
                    .with_label("LMT")
                    .with_draggable(true)
                    .with_cancellable(true),
            )
            .unwrap();
            t.try_upsert_order(
                OrderLine::new("ord:fixed", TradeSide::Sell, ord_fixed_price)
                    .with_quantity_text("2.0")
                    .with_label("FIX")
                    .with_draggable(false)
                    .with_cancellable(false),
            )
            .unwrap();
            t.try_upsert_position(
                PositionLine::new("pos:open", TradeSide::Buy, pos_price)
                    .with_quantity_text("1.0")
                    .with_pnl_text("+15.0")
                    .with_closable(true)
                    .with_reversible(true),
            )
            .unwrap();
            t.try_upsert_position(
                PositionLine::new("pos:locked", TradeSide::Sell, pos_locked_price)
                    .with_quantity_text("0.5")
                    .with_pnl_text("-5.0")
                    .with_closable(false)
                    .with_reversible(false),
            )
            .unwrap();
            t.try_set_executions(vec![
                ExecutionMark::new(
                    "exec:1",
                    bars[25].timestamp,
                    TradeSide::Buy,
                    bars[25].low - 0.2,
                )
                .with_quantity_text("0.5"),
            ])
            .unwrap();
        }

        let helper = Rc::new(RefCell::new(TradingInteractionHelper::new()));
        assert!(!helper.borrow().is_dragging());
        assert_eq!(helper.borrow().dragging_order_id(), None);
        assert_eq!(helper.borrow().dragging_original_price(), None);
        assert!(format!("{:?}", helper.borrow()).contains("TradingInteractionHelper"));

        let actions = Rc::new(RefCell::new(Vec::<TradingAction>::new()));
        let last_action = Rc::new(RefCell::new(None::<PointerAction>));
        let last_hit = Rc::new(RefCell::new(None::<String>));
        let event_template = Rc::new(RefCell::new(None::<ChartPointerEvent>));
        let snap_bad = Arc::new(AtomicBool::new(false));

        let snap_bad_fn = snap_bad.clone();
        helper.borrow_mut().set_price_snap(Some(Arc::new(move |p| {
            if snap_bad_fn.load(Ordering::Relaxed) {
                f64::NAN
            } else {
                (p * 2.0).round() * 0.5
            }
        })));

        let t_ptr = trading.clone();
        let h_ptr = helper.clone();
        let a_ptr = actions.clone();
        let la_ptr = last_action.clone();
        let lh_ptr = last_hit.clone();
        let tpl_ptr = event_template.clone();
        let t_key = trading.clone();
        let h_key = helper.clone();
        let a_key = actions.clone();

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.08, cx).unwrap();
                chart
                    .try_add_primitive(Box::new(trading.clone()), cx)
                    .unwrap();
                chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                    if ev.hit.is_some() || tpl_ptr.borrow().is_none() {
                        *tpl_ptr.borrow_mut() = Some(ev.clone());
                    }
                    if let Some((_, ref hit)) = ev.hit {
                        *lh_ptr.borrow_mut() = Some(hit.part_id.to_string());
                    }
                    let (pa, ta) = {
                        let mut t = t_ptr.borrow_mut();
                        h_ptr.borrow_mut().handle_pointer_event(ev, &mut t)
                    };
                    *la_ptr.borrow_mut() = Some(pa);
                    if let Some(action) = ta {
                        a_ptr.borrow_mut().push(action);
                    }
                    pa
                })));
                chart.set_on_key_down(Some(Rc::new(move |ev| {
                    let (handled, ta) = {
                        let mut t = t_key.borrow_mut();
                        h_key.borrow_mut().handle_key_down(ev, &mut t)
                    };
                    if let Some(action) = ta {
                        a_key.borrow_mut().push(action);
                    }
                    handled
                })));
            });
            chart
        });

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(900.0), px(540.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();

        let (drag_y, fixed_y, pos_y, locked_pos_y) = win
            .update(cx, |_, window, cx| {
                window.render_frame(cx);
                let c = chart.read(cx);
                (
                    c.value_to_y(&PaneId::Main, ord_drag_price).unwrap() as f32,
                    c.value_to_y(&PaneId::Main, ord_fixed_price).unwrap() as f32,
                    c.value_to_y(&PaneId::Main, pos_price).unwrap() as f32,
                    c.value_to_y(&PaneId::Main, pos_locked_price).unwrap() as f32,
                )
            })
            .unwrap();

        // 1. Focus chart and confirm idle Esc returns (false, None).
        win.update(cx, |_, window, cx| {
            window.pointer_down(point(px(120.0), px(80.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(120.0), px(80.0)), MouseButton::Left, cx);
            window.render_frame(cx);
        })
        .unwrap();
        assert_eq!(
            helper
                .borrow_mut()
                .handle_key_down(&esc_event(), &mut trading.borrow_mut()),
            (false, None)
        );

        // 2. Non-draggable order body propagates without starting a drag.
        win.update(cx, |_, window, cx| {
            window.pointer_down(point(px(200.0), px(fixed_y)), MouseButton::Left, cx);
            window.pointer_up(point(px(200.0), px(fixed_y)), MouseButton::Left, cx);
        })
        .unwrap();
        assert!(!helper.borrow().is_dragging());
        assert_eq!(*last_action.borrow(), Some(PointerAction::Propagate));

        // 3. Draggable order: drag with tick snapping -> drop emits OrderMoved.
        actions.borrow_mut().clear();
        win.update(cx, |_, window, cx| {
            window.pointer_down(point(px(200.0), px(drag_y)), MouseButton::Left, cx);
            assert!(helper.borrow().is_dragging());
            assert_eq!(helper.borrow().dragging_order_id(), Some("ord:drag"));
            window.pointer_move(
                point(px(200.0), px(drag_y - 36.0)),
                Some(MouseButton::Left),
                cx,
            );
            window.pointer_up(point(px(200.0), px(drag_y - 36.0)), MouseButton::Left, cx);
            window.render_frame(cx);
        })
        .unwrap();
        assert!(!helper.borrow().is_dragging());
        let snapped_price = trading
            .borrow()
            .orders()
            .iter()
            .find(|o| o.id == "ord:drag")
            .unwrap()
            .price;
        assert!(((snapped_price * 2.0) - (snapped_price * 2.0).round()).abs() < 1e-9);
        assert_eq!(
            actions.borrow().as_slice(),
            &[TradingAction::OrderMoved {
                order_id: "ord:drag".to_owned(),
                original_price: ord_drag_price,
                new_price: snapped_price,
            }]
        );

        // 4. Drop at same price emits NO OrderMoved.
        actions.borrow_mut().clear();
        let cur_y = win
            .update(cx, |_, _, cx| {
                chart
                    .read(cx)
                    .value_to_y(&PaneId::Main, snapped_price)
                    .unwrap() as f32
            })
            .unwrap();
        win.update(cx, |_, window, cx| {
            window.pointer_down(point(px(200.0), px(cur_y)), MouseButton::Left, cx);
            window.pointer_up(point(px(200.0), px(cur_y)), MouseButton::Left, cx);
            window.render_frame(cx);
        })
        .unwrap();
        assert!(actions.borrow().is_empty());

        // 5. Non-finite snap result falls back to raw finite price; Esc restores original.
        actions.borrow_mut().clear();
        snap_bad.store(true, Ordering::Relaxed);
        win.update(cx, |_, window, cx| {
            window.pointer_down(point(px(200.0), px(cur_y)), MouseButton::Left, cx);
            window.pointer_move(
                point(px(200.0), px(cur_y - 28.0)),
                Some(MouseButton::Left),
                cx,
            );
            let live_price = trading
                .borrow()
                .orders()
                .iter()
                .find(|o| o.id == "ord:drag")
                .unwrap()
                .price;
            assert!(live_price.is_finite());
            assert!((live_price - snapped_price).abs() > 0.1);
            window.key_down("escape", false, cx);
            window.pointer_up(point(px(200.0), px(cur_y - 28.0)), MouseButton::Left, cx);
            window.render_frame(cx);
        })
        .unwrap();
        snap_bad.store(false, Ordering::Relaxed);
        let restored = trading
            .borrow()
            .orders()
            .iter()
            .find(|o| o.id == "ord:drag")
            .unwrap()
            .price;
        assert!((restored - snapped_price).abs() <= 1e-12);
        assert_eq!(
            actions.borrow().as_slice(),
            &[TradingAction::OrderMoveCancelled {
                order_id: "ord:drag".to_owned(),
                original_price: snapped_price,
            }]
        );

        // 6. Right-click (ContextMenu) during drag cancels and restores original price.
        actions.borrow_mut().clear();
        win.update(cx, |_, window, cx| {
            window.pointer_down(point(px(200.0), px(cur_y)), MouseButton::Left, cx);
            window.pointer_move(
                point(px(200.0), px(cur_y + 24.0)),
                Some(MouseButton::Left),
                cx,
            );
            window.pointer_down(point(px(200.0), px(cur_y + 24.0)), MouseButton::Right, cx);
            window.pointer_up(point(px(200.0), px(cur_y + 24.0)), MouseButton::Right, cx);
            window.pointer_up(point(px(200.0), px(cur_y + 24.0)), MouseButton::Left, cx);
            window.render_frame(cx);
        })
        .unwrap();
        let after_ctx = trading
            .borrow()
            .orders()
            .iter()
            .find(|o| o.id == "ord:drag")
            .unwrap()
            .price;
        assert!((after_ctx - snapped_price).abs() <= 1e-12);
        assert_eq!(
            actions.borrow().as_slice(),
            &[TradingAction::OrderMoveCancelled {
                order_id: "ord:drag".to_owned(),
                original_price: snapped_price,
            }]
        );

        // 7. Cancel, Close, and Reverse inline buttons emit actions WITHOUT mutating state.
        let cancel_x = find_x_for_hit(&win, cx, cur_y, &last_hit, |th| {
            matches!(th, TradingHit::OrderCancel("ord:drag"))
        })
        .expect("order cancel button hit");
        let close_x = find_x_for_hit(&win, cx, pos_y, &last_hit, |th| {
            matches!(th, TradingHit::PositionClose("pos:open"))
        })
        .expect("position close button hit");
        let reverse_x = find_x_for_hit(&win, cx, pos_y, &last_hit, |th| {
            matches!(th, TradingHit::PositionReverse("pos:open"))
        })
        .expect("position reverse button hit");

        actions.borrow_mut().clear();
        win.update(cx, |_, window, cx| {
            for pt in [
                point(px(cancel_x), px(cur_y)),
                point(px(close_x), px(pos_y)),
                point(px(reverse_x), px(pos_y)),
                // Non-actionable position body propagates.
                point(px(200.0), px(locked_pos_y)),
            ] {
                window.pointer_down(pt, MouseButton::Left, cx);
                window.pointer_up(pt, MouseButton::Left, cx);
            }
            window.render_frame(cx);
        })
        .unwrap();
        assert_eq!(
            actions.borrow().as_slice(),
            &[
                TradingAction::OrderCancelClicked {
                    order_id: "ord:drag".to_owned(),
                },
                TradingAction::PositionCloseClicked {
                    position_id: "pos:open".to_owned(),
                },
                TradingAction::PositionReverseClicked {
                    position_id: "pos:open".to_owned(),
                },
            ]
        );
        // Host owns removal/reversal: items remain untouched.
        assert_eq!(trading.borrow().orders().len(), 2);
        assert_eq!(trading.borrow().positions().len(), 2);
        assert_eq!(trading.borrow().positions()[0].side, TradeSide::Buy);

        // 8. Order deleted mid-drag: Move clears drag and propagates; Esc returns (true, None).
        actions.borrow_mut().clear();
        win.update(cx, |_, window, cx| {
            window.pointer_down(point(px(200.0), px(cur_y)), MouseButton::Left, cx);
            assert!(helper.borrow().is_dragging());
            trading.borrow_mut().remove_order("ord:drag");
            window.pointer_move(
                point(px(200.0), px(cur_y - 10.0)),
                Some(MouseButton::Left),
                cx,
            );
            assert!(!helper.borrow().is_dragging());
            assert_eq!(*last_action.borrow(), Some(PointerAction::Propagate));
            window.pointer_up(point(px(200.0), px(cur_y - 10.0)), MouseButton::Left, cx);
        })
        .unwrap();

        // Re-add and verify Escape after external deletion returns (true, None).
        trading
            .borrow_mut()
            .try_upsert_order(
                OrderLine::new("ord:tmp", TradeSide::Buy, snapped_price)
                    .with_label("TMP")
                    .with_draggable(true),
            )
            .unwrap();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);
            window.pointer_down(point(px(200.0), px(cur_y)), MouseButton::Left, cx);
            assert!(helper.borrow().is_dragging());
            trading.borrow_mut().remove_order("ord:tmp");
            let res = helper
                .borrow_mut()
                .handle_key_down(&esc_event(), &mut trading.borrow_mut());
            assert_eq!(res, (true, None));
            assert!(!helper.borrow().is_dragging());
            window.pointer_up(point(px(200.0), px(cur_y)), MouseButton::Left, cx);
        })
        .unwrap();

        // 9. Hidden trading primitive ignores idle hits cleanly.
        trading.borrow_mut().set_visible(false);
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);
            window.pointer_down(point(px(200.0), px(fixed_y)), MouseButton::Left, cx);
            assert!(!helper.borrow().is_dragging());
            window.pointer_up(point(px(200.0), px(fixed_y)), MouseButton::Left, cx);
        })
        .unwrap();
        trading.borrow_mut().set_visible(true);

        // 10. Direct synthetic checks: Leave mid-drag, cancel_drag states, and
        //     mid-drag visibility/shows_orders/draggable guards on Move and Up.
        trading
            .borrow_mut()
            .try_upsert_order(
                OrderLine::new("ord:tmp", TradeSide::Buy, snapped_price)
                    .with_label("TMP")
                    .with_draggable(true),
            )
            .unwrap();
        let hit_ev_tpl = event_template
            .borrow()
            .clone()
            .expect("captured real ChartPointerEvent");
        let prim_id = hit_ev_tpl.hit.as_ref().expect("captured hit event").0;
        let mk = |kind: PointerEventKind,
                  button: Option<MouseButton>,
                  value: Option<f64>,
                  hit: Option<&str>| {
            let mut ev = hit_ev_tpl.clone();
            ev.kind = kind;
            ev.button = button;
            ev.pane = Some(PaneId::Main);
            ev.value = value;
            ev.hit = hit.map(|h| (prim_id, PrimitiveHit::new(h.to_owned(), None)));
            ev
        };

        // Idle cancel_drag returns None.
        assert_eq!(
            helper.borrow_mut().cancel_drag(&mut trading.borrow_mut()),
            None
        );

        // Leave mid-drag consumes without cancelling drag.
        let down = mk(
            PointerEventKind::Down,
            Some(MouseButton::Left),
            Some(snapped_price),
            Some("trading:order:ord:tmp:body"),
        );
        let mv = mk(
            PointerEventKind::Move,
            Some(MouseButton::Left),
            Some(snapped_price + 2.0),
            None,
        );
        let leave = mk(PointerEventKind::Leave, None, None, None);
        let up = mk(
            PointerEventKind::Up,
            Some(MouseButton::Left),
            Some(snapped_price + 2.0),
            None,
        );

        assert_eq!(
            helper
                .borrow_mut()
                .handle_pointer_event(&down, &mut trading.borrow_mut()),
            (PointerAction::Consume, None)
        );
        assert_eq!(
            helper.borrow().dragging_original_price(),
            Some(snapped_price)
        );
        assert_eq!(
            helper
                .borrow_mut()
                .handle_pointer_event(&mv, &mut trading.borrow_mut()),
            (PointerAction::Consume, None)
        );
        assert_eq!(
            helper
                .borrow_mut()
                .handle_pointer_event(&leave, &mut trading.borrow_mut()),
            (PointerAction::Consume, None)
        );
        assert!(helper.borrow().is_dragging());
        assert_eq!(
            helper.borrow_mut().cancel_drag(&mut trading.borrow_mut()),
            Some(TradingAction::OrderMoveCancelled {
                order_id: "ord:tmp".to_owned(),
                original_price: snapped_price,
            })
        );
        assert_eq!(helper.borrow().dragging_original_price(), None);
        assert_eq!(
            trading
                .borrow()
                .orders()
                .iter()
                .find(|o| o.id == "ord:tmp")
                .unwrap()
                .price,
            snapped_price
        );

        // Mid-drag guard: set_visible(false) on Move cancels and restores.
        assert_eq!(
            helper
                .borrow_mut()
                .handle_pointer_event(&down, &mut trading.borrow_mut()),
            (PointerAction::Consume, None)
        );
        let _ = helper
            .borrow_mut()
            .handle_pointer_event(&mv, &mut trading.borrow_mut());
        trading.borrow_mut().set_visible(false);
        assert_eq!(
            helper
                .borrow_mut()
                .handle_pointer_event(&mv, &mut trading.borrow_mut()),
            (
                PointerAction::Consume,
                Some(TradingAction::OrderMoveCancelled {
                    order_id: "ord:tmp".to_owned(),
                    original_price: snapped_price,
                })
            )
        );
        assert!(!helper.borrow().is_dragging());
        trading.borrow_mut().set_visible(true);

        // Mid-drag guard: set_show_orders(false) on Up cancels and restores.
        let _ = helper
            .borrow_mut()
            .handle_pointer_event(&down, &mut trading.borrow_mut());
        let _ = helper
            .borrow_mut()
            .handle_pointer_event(&mv, &mut trading.borrow_mut());
        trading.borrow_mut().set_show_orders(false);
        assert_eq!(
            helper
                .borrow_mut()
                .handle_pointer_event(&up, &mut trading.borrow_mut()),
            (
                PointerAction::Consume,
                Some(TradingAction::OrderMoveCancelled {
                    order_id: "ord:tmp".to_owned(),
                    original_price: snapped_price,
                })
            )
        );
        assert!(!helper.borrow().is_dragging());
        trading.borrow_mut().set_show_orders(true);

        // Mid-drag guard: order.draggable = false on Move cancels and restores.
        let _ = helper
            .borrow_mut()
            .handle_pointer_event(&down, &mut trading.borrow_mut());
        let _ = helper
            .borrow_mut()
            .handle_pointer_event(&mv, &mut trading.borrow_mut());
        {
            let mut t = trading.borrow_mut();
            let mut ord = t
                .orders()
                .iter()
                .find(|o| o.id == "ord:tmp")
                .unwrap()
                .clone();
            ord.draggable = false;
            t.try_upsert_order(ord).unwrap();
        }
        assert_eq!(
            helper
                .borrow_mut()
                .handle_pointer_event(&mv, &mut trading.borrow_mut()),
            (
                PointerAction::Consume,
                Some(TradingAction::OrderMoveCancelled {
                    order_id: "ord:tmp".to_owned(),
                    original_price: snapped_price,
                })
            )
        );
        assert!(!helper.borrow().is_dragging());
        // cancel_drag after external deletion returns None and clears drag.
        {
            let mut t = trading.borrow_mut();
            let mut ord = t
                .orders()
                .iter()
                .find(|o| o.id == "ord:tmp")
                .unwrap()
                .clone();
            ord.draggable = true;
            t.try_upsert_order(ord).unwrap();
        }
        let _ = helper
            .borrow_mut()
            .handle_pointer_event(&down, &mut trading.borrow_mut());
        trading.borrow_mut().remove_order("ord:tmp");
        assert_eq!(
            helper.borrow_mut().cancel_drag(&mut trading.borrow_mut()),
            None
        );
        assert!(!helper.borrow().is_dragging());
    }
}

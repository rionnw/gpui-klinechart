//! Integration tests for `ShapesPrimitive` and `ShapesInteractionHelper` RFC features.

mod rfc_common;

#[cfg(feature = "shapes")]
mod shapes_rfc_tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::Arc;

    use gpui_kit::test::{ClickOptions, TestEventExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, KeyDownEvent, Keystroke, Modifiers, MouseButton, TestAppContext, point,
        px, size,
    };
    use gpui_klinechart::core::{Bar, BarStore, ChartModel};
    use gpui_klinechart::{
        ChartPointerEvent, ChartStyle, Color, KLineChart, PaneId, PointerAction, PointerEventKind,
        Primitive, PrimitiveHit,
    };
    use gpui_klinechart_overlays::{
        DrawingTool, MagnetMode, OverlayError, ShapeAnchor, ShapeEntity, ShapeInteractionOutcome,
        ShapeKind, ShapeStyle, ShapesInteractionHelper, ShapesPrimitive, snap_anchor_to_store_weak,
    };

    use super::rfc_common::{Host, sample_bars};

    fn key_event(key: &str, platform: bool, control: bool, shift: bool) -> KeyDownEvent {
        KeyDownEvent {
            keystroke: Keystroke {
                modifiers: Modifiers {
                    platform,
                    control,
                    shift,
                    ..Modifiers::default()
                },
                key: key.to_owned(),
                key_char: None,
            },
            is_held: false,
            prefer_character_input: false,
        }
    }

    #[test]
    fn shape_entity_accessors_try_mutate_and_duplicate() {
        let fill = Color::from_rgb_hex(0x112233);
        let fill2 = Color::from_rgb_hex(0x445566);
        let a = ShapeAnchor::new(100, 10.0);
        let b = ShapeAnchor::new(200, 20.0);
        let c = ShapeAnchor::new(300, 15.0);

        let all_kinds = vec![
            ShapeKind::TrendLine {
                start: a,
                end: b,
                extend_left: false,
                extend_right: false,
                show_stats: false,
            },
            ShapeKind::HorizontalRay { anchor: a },
            ShapeKind::HorizontalLine { price: 10.0 },
            ShapeKind::VerticalLine { timestamp: 100 },
            ShapeKind::Rect {
                start: a,
                end: b,
                fill_color: Some(fill),
                border_color: None,
                border_width: 1.5,
            },
            ShapeKind::ParallelChannel {
                start: a,
                end: b,
                offset_price: 5.0,
                fill_color: Some(fill),
                show_midline: false,
                extend_left: false,
                extend_right: false,
            },
            ShapeKind::FibRetracement {
                start: a,
                end: b,
                levels: vec![0.0, 1.0],
                extend_right: false,
            },
            ShapeKind::FibExtension {
                start: a,
                end: b,
                retracement: c,
                levels: vec![0.0, 1.0],
                extend_right: true,
            },
            ShapeKind::TextCallout {
                anchor: a,
                text: "Initial".to_owned(),
                fill_color: Some(fill),
                leader: None,
            },
            ShapeKind::PriceDateRange {
                start: a,
                end: b,
                fill_color: Some(fill),
                show_price_delta: true,
                show_percent: true,
                show_bars: true,
                show_duration: true,
            },
            ShapeKind::long_position(a, c, b),
            ShapeKind::arrow(a, b),
            ShapeKind::polyline(vec![a, b]),
        ];

        for kind in all_kinds {
            let mut entity = ShapeEntity::new(kind.clone());
            let expects_fill = matches!(
                kind,
                ShapeKind::Rect { .. }
                    | ShapeKind::ParallelChannel { .. }
                    | ShapeKind::TextCallout { .. }
                    | ShapeKind::PriceDateRange { .. }
            );
            assert_eq!(entity.fill_color(), expects_fill.then_some(fill));
            assert_eq!(entity.set_fill_color(Some(fill2)), expects_fill);
            assert_eq!(entity.fill_color(), expects_fill.then_some(fill2));

            let is_callout = matches!(kind, ShapeKind::TextCallout { .. });
            if is_callout {
                assert_eq!(entity.label_text(), Some("Initial"));
                entity.set_label_text(None);
                assert_eq!(entity.label_text(), Some(""));
                entity.set_label_text(Some("Updated".to_owned()));
                assert_eq!(entity.label_text(), Some("Updated"));
            } else {
                assert_eq!(entity.label_text(), None);
                entity.set_label_text(Some("Note".to_owned()));
                assert_eq!(entity.label_text(), Some("Note"));
                assert_eq!(entity.style.label.as_deref(), Some("Note"));
                entity.set_label_text(None);
                assert_eq!(entity.label_text(), None);
            }

            let expects_horiz = matches!(
                kind,
                ShapeKind::HorizontalLine { .. } | ShapeKind::HorizontalRay { .. }
            );
            assert_eq!(entity.horizontal_price(), expects_horiz.then_some(10.0));
            assert!(!entity.set_horizontal_price(f64::NAN));
            assert_eq!(entity.horizontal_price(), expects_horiz.then_some(10.0));
            assert_eq!(entity.set_horizontal_price(42.5), expects_horiz);
            assert_eq!(entity.horizontal_price(), expects_horiz.then_some(42.5));
        }

        // Atomic try_mutate and duplicate.
        let mut shapes = ShapesPrimitive::try_new(PaneId::Main).unwrap();
        let id = shapes
            .try_add_selected(
                ShapeEntity::new(ShapeKind::HorizontalLine { price: 100.0 })
                    .with_style(ShapeStyle::default().with_width(2.0)),
            )
            .unwrap();

        let called = Cell::new(false);
        // Invalid mutation rolls back atomically.
        assert!(matches!(
            shapes.try_mutate(id, |e| {
                e.style.width = -3.0;
                e.set_horizontal_price(999.0);
            }),
            Err(OverlayError::InvalidPositiveValue {
                field: "shape.width",
                ..
            })
        ));
        assert_eq!(shapes.get(id).unwrap().style.width, 2.0);
        assert_eq!(shapes.get(id).unwrap().horizontal_price(), Some(100.0));

        // Valid mutation commits atomically.
        shapes
            .try_mutate(id, |e| {
                assert!(e.set_horizontal_price(105.0));
                e.style.width = 3.5;
            })
            .unwrap();
        assert_eq!(shapes.get(id).unwrap().horizontal_price(), Some(105.0));
        assert_eq!(shapes.get(id).unwrap().style.width, 3.5);

        // Missing ID returns ShapeNotFound without running closure.
        shapes.remove(id);
        assert!(matches!(
            shapes.try_mutate(id, |_| called.set(true)),
            Err(OverlayError::ShapeNotFound { shape_id }) if shape_id == id
        ));
        assert!(!called.get());

        let orig = shapes
            .try_add_selected(ShapeEntity::new(ShapeKind::HorizontalLine { price: 50.0 }))
            .unwrap();
        let dup = shapes.duplicate(orig).unwrap();
        assert_ne!(orig, dup);
        assert_eq!(shapes.selected(), Some(orig));
        assert_eq!(shapes.get(dup), shapes.get(orig));
        assert_eq!(shapes.duplicate(id), None);
    }

    #[test]
    fn magnet_mode_validation_and_weak_pixel_threshold() {
        let mut store = BarStore::new();
        // open=low=90, high=110, close=105 so close is the unique nearest OHLC near 102..104.
        store
            .try_append(Bar::new(1_000, 90.0, 110.0, 90.0, 105.0, 10.0).unwrap())
            .unwrap();
        let price_to_y = |p: f64| Some(500.0 - p * 2.0); // 2 px per price unit

        // Inside threshold (cursor 104.0 -> 2px from close 105.0 <= 6px).
        assert_eq!(
            snap_anchor_to_store_weak(ShapeAnchor::new(900, 104.0), &store, 6.0, price_to_y),
            ShapeAnchor::new(1_000, 105.0)
        );
        // Exact boundary (cursor 102.0 -> 6px from close 105.0 == 6px).
        assert_eq!(
            snap_anchor_to_store_weak(ShapeAnchor::new(900, 102.0), &store, 6.0, price_to_y),
            ShapeAnchor::new(1_000, 105.0)
        );
        // Outside threshold (cursor 101.9 -> 6.2px from close 105.0 > 6px).
        let far = ShapeAnchor::new(900, 101.9);
        assert_eq!(snap_anchor_to_store_weak(far, &store, 6.0, price_to_y), far);
        // None / non-finite projection and empty store leave anchor untouched.
        assert_eq!(snap_anchor_to_store_weak(far, &store, 6.0, |_| None), far);
        assert_eq!(
            snap_anchor_to_store_weak(far, &store, 6.0, |_| Some(f64::NAN)),
            far
        );
        assert_eq!(
            snap_anchor_to_store_weak(far, &BarStore::new(), 6.0, price_to_y),
            far
        );
        assert_eq!(snap_anchor_to_store_weak(far, &store, 0.0, price_to_y), far);

        let mut helper = ShapesInteractionHelper::new();
        assert_eq!(helper.magnet_mode(), MagnetMode::Off);
        assert!(!helper.is_magnet_enabled());
        helper.set_magnet_enabled(true);
        assert_eq!(helper.magnet_mode(), MagnetMode::Strong);
        assert!(helper.is_magnet_enabled());
        helper.set_magnet_enabled(false);
        assert_eq!(helper.magnet_mode(), MagnetMode::Off);
        assert!(
            helper
                .try_set_magnet_mode(MagnetMode::Weak {
                    max_distance_px: 12.0
                })
                .is_ok()
        );
        for bad in [0.0, -5.0, f64::NAN, f64::INFINITY] {
            assert!(
                helper
                    .try_set_magnet_mode(MagnetMode::Weak {
                        max_distance_px: bad
                    })
                    .is_err()
            );
        }
        // Failed validations must leave previous valid mode untouched.
        assert_eq!(
            helper.magnet_mode(),
            MagnetMode::Weak {
                max_distance_px: 12.0
            }
        );
    }

    #[gpui_kit::test]
    fn shapes_callout_eraser_double_click_outcome_weak_magnet_and_visibility_filter(
        cx: &mut TestAppContext,
    ) {
        let bars = sample_bars();
        let mut store = BarStore::new();
        store.try_replace_all(&bars).unwrap();
        let store = Rc::new(store);

        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).unwrap(),
        ));
        shapes.borrow_mut().set_show_axis_labels(true);
        let helper = Rc::new(RefCell::new(ShapesInteractionHelper::new()));
        let outcomes = Rc::new(RefCell::new(Vec::<ShapeInteractionOutcome>::new()));
        let event_template = Rc::new(RefCell::new(None::<ChartPointerEvent>));
        let provide_price_to_y = Rc::new(RefCell::new(true));

        let s_ptr = shapes.clone();
        let h_ptr = helper.clone();
        let bs_ptr = store.clone();
        let o_ptr = outcomes.clone();
        let tpl_ptr = event_template.clone();
        let pty_ptr = provide_price_to_y.clone();

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.08, cx).unwrap();
                chart
                    .try_add_primitive(Box::new(shapes.clone()), cx)
                    .unwrap();
                chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                    if ev.hit.is_some() || tpl_ptr.borrow().is_none() {
                        *tpl_ptr.borrow_mut() = Some(ev.clone());
                    }
                    let price_to_y_fn = |p: f64| Some(500.0 - p * 2.0);
                    let to_y: Option<&dyn Fn(f64) -> Option<f64>> = if *pty_ptr.borrow() {
                        Some(&price_to_y_fn)
                    } else {
                        None
                    };
                    let outcome = {
                        let mut s = s_ptr.borrow_mut();
                        h_ptr.borrow_mut().handle_pointer_event_outcome(
                            ev,
                            &mut s,
                            Some(&bs_ptr),
                            to_y,
                        )
                    };
                    let action = outcome.action;
                    if outcome.handled()
                        || outcome.tool_changed_to.is_some()
                        || outcome.selection_changed.is_some()
                        || outcome.text_edit_requested.is_some()
                    {
                        o_ptr.borrow_mut().push(outcome);
                    }
                    action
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

            // 1. TextCallout 1-click placement emits created + text_edit_requested.
            let target_x = chart.read(cx).time_to_x(bars[30].timestamp).unwrap() as f32;
            let target_y = chart
                .read(cx)
                .value_to_y(&PaneId::Main, bars[30].close)
                .unwrap() as f32;
            assert_eq!(helper.borrow().default_callout_text(), "Text");
            helper.borrow_mut().set_default_callout_text("Breakout!");
            {
                let mut s = shapes.borrow_mut();
                helper
                    .borrow_mut()
                    .set_tool(DrawingTool::TextCallout, &mut s);
            }
            outcomes.borrow_mut().clear();
            window.pointer_down(point(px(target_x), px(target_y)), MouseButton::Left, cx);
            window.pointer_up(point(px(target_x), px(target_y)), MouseButton::Left, cx);
            window.render_frame(cx);
            let callout_id = shapes.borrow().selected().unwrap();
            assert_eq!(
                shapes.borrow().get(callout_id).unwrap().label_text(),
                Some("Breakout!")
            );
            assert!(outcomes.borrow().iter().any(|o| {
                o.created == Some(callout_id)
                    && o.text_edit_requested == Some(callout_id)
                    && o.tool_changed_to == Some(DrawingTool::Select)
                    && o.selection_changed == Some(Some(callout_id))
                    && o.action == PointerAction::Consume
            }));

            // 2. Verify DoubleClick on locked shape body does not request editing.
            shapes
                .borrow_mut()
                .try_mutate(callout_id, |e| e.locked = true)
                .unwrap();
            outcomes.borrow_mut().clear();
            window.click_with_options(
                "overlays-rfc-host",
                ClickOptions::new()
                    .with_offset(point(px(target_x), px(target_y)))
                    .with_count(1),
                cx,
            );
            window.click_with_options(
                "overlays-rfc-host",
                ClickOptions::new()
                    .with_offset(point(px(target_x), px(target_y)))
                    .with_count(2),
                cx,
            );
            assert!(
                outcomes
                    .borrow()
                    .iter()
                    .all(|o| o.text_edit_requested.is_none()),
                "locked shape must not request text edit: {:?}",
                outcomes.borrow()
            );
            shapes
                .borrow_mut()
                .try_mutate(callout_id, |e| e.locked = false)
                .unwrap();

            // 3. Visibility filter hides shape without mutating entity.visible.
            shapes
                .borrow_mut()
                .set_visibility_filter(Some(Arc::new(move |id, _| id != callout_id)));
            assert!(shapes.borrow().has_visibility_filter());
            assert!(shapes.borrow().get(callout_id).unwrap().visible);
            assert!(!shapes.borrow().is_shape_effectively_visible(callout_id));
            shapes
                .borrow_mut()
                .try_mutate(callout_id, |e| e.include_in_autoscale = true)
                .unwrap();
            let model = ChartModel::default();
            assert_eq!(shapes.borrow().autoscale_info(&model, 0..10), None);
            assert_eq!(
                shapes
                    .borrow()
                    .autoscale_margins(&model, 0..10, &ChartStyle::dark(), false),
                (0.0, 0.0)
            );
            window.render_frame(cx);
            // Filtered shape must NOT be hit-testable via Eraser.
            let ShapeKind::TextCallout { anchor, .. } =
                shapes.borrow().get(callout_id).unwrap().kind.clone()
            else {
                panic!("expected TextCallout");
            };
            {
                let mut s = shapes.borrow_mut();
                helper.borrow_mut().set_tool(DrawingTool::Eraser, &mut s);
            }
            let fx = chart.read(cx).time_to_x(anchor.timestamp).unwrap() as f32;
            let fy = chart
                .read(cx)
                .value_to_y(&PaneId::Main, anchor.price)
                .unwrap() as f32;
            window.pointer_down(point(px(fx), px(fy)), MouseButton::Left, cx);
            window.pointer_up(point(px(fx), px(fy)), MouseButton::Left, cx);
            assert!(shapes.borrow().get(callout_id).is_some());

            // Clear visibility filter -> shape is visible and erasable again.
            shapes.borrow_mut().set_visibility_filter(None);
            assert!(!shapes.borrow().has_visibility_filter());
            assert!(shapes.borrow().is_shape_effectively_visible(callout_id));
            assert!(shapes.borrow().autoscale_info(&model, 0..10).is_some());
            window.render_frame(cx);

            // 4. Eraser deletes unlocked shape, emits deleted, supports undo/redo outcomes.
            let ShapeKind::TextCallout { anchor, .. } =
                shapes.borrow().get(callout_id).unwrap().kind.clone()
            else {
                panic!("expected TextCallout");
            };
            chart.update(cx, |c, cx| {
                let _ = c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            let cx_px = chart.read(cx).time_to_x(anchor.timestamp).unwrap() as f32;
            let cy_px = chart
                .read(cx)
                .value_to_y(&PaneId::Main, anchor.price)
                .unwrap() as f32;
            outcomes.borrow_mut().clear();
            window.pointer_down(point(px(cx_px), px(cy_px)), MouseButton::Left, cx);
            window.pointer_up(point(px(cx_px), px(cy_px)), MouseButton::Left, cx);
            assert!(
                shapes.borrow().get(callout_id).is_none(),
                "expected Eraser to delete callout at ({cx_px}, {cy_px}), tool={:?}, outcomes={:?}",
                helper.borrow().tool(),
                outcomes.borrow()
            );
            assert!(outcomes.borrow().iter().any(|o| {
                o.deleted == Some(callout_id)
                    && o.selection_changed == Some(None)
                    && o.tool_changed_to == Some(DrawingTool::Select)
                    && o.action == PointerAction::Consume
            }));

            let undo_out = helper.borrow_mut().handle_key_down_outcome(
                &key_event("z", true, false, false),
                &mut shapes.borrow_mut(),
            );
            assert_eq!(undo_out.created, Some(callout_id));
            assert_eq!(undo_out.selection_changed, Some(Some(callout_id)));
            assert!(undo_out.handled());

            let redo_out = helper.borrow_mut().handle_key_down_outcome(
                &key_event("z", true, false, true),
                &mut shapes.borrow_mut(),
            );
            assert_eq!(redo_out.deleted, Some(callout_id));
            assert_eq!(redo_out.selection_changed, Some(None));
            assert!(redo_out.handled());

            // Undo back, lock shape, verify Eraser ignores locked shape and stays armed.
            let _ = helper.borrow_mut().handle_key_down_outcome(
                &key_event("z", true, false, false),
                &mut shapes.borrow_mut(),
            );
            shapes
                .borrow_mut()
                .try_mutate(callout_id, |e| e.locked = true)
                .unwrap();
            {
                let mut s = shapes.borrow_mut();
                helper.borrow_mut().set_tool(DrawingTool::Eraser, &mut s);
            }
            window.render_frame(cx);
            let lx = chart.read(cx).time_to_x(anchor.timestamp).unwrap() as f32;
            let ly = chart
                .read(cx)
                .value_to_y(&PaneId::Main, anchor.price)
                .unwrap() as f32;
            window.pointer_down(point(px(lx), px(ly)), MouseButton::Left, cx);
            window.pointer_up(point(px(lx), px(ly)), MouseButton::Left, cx);
            assert!(shapes.borrow().get(callout_id).is_some());
            assert_eq!(helper.borrow().tool(), DrawingTool::Eraser);

            // 5. Draft cancel via Esc does NOT emit deleted.
            outcomes.borrow_mut().clear();
            {
                let mut s = shapes.borrow_mut();
                helper.borrow_mut().set_tool(DrawingTool::TrendLine, &mut s);
            }
            window.pointer_down(point(px(200.0), px(200.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(200.0), px(200.0)), MouseButton::Left, cx);
            assert!(helper.borrow().is_placing());
            assert!(outcomes.borrow().iter().all(|o| o.created.is_none()));
            let esc_out = helper.borrow_mut().handle_key_down_outcome(
                &key_event("escape", false, false, false),
                &mut shapes.borrow_mut(),
            );
            assert_eq!(esc_out.deleted, None);
            assert_eq!(esc_out.created, None);
            assert_eq!(esc_out.tool_changed_to, Some(DrawingTool::Select));
            assert_eq!(esc_out.selection_changed, Some(None));
            assert!(esc_out.handled());

            // 6. MagnetMode::Weak without explicit price_to_y auto-falls back to event.value_to_y.
            *provide_price_to_y.borrow_mut() = false;
            helper
                .borrow_mut()
                .try_set_magnet_mode(MagnetMode::Weak {
                    max_distance_px: 500.0,
                })
                .unwrap();
            let raw_price = chart.read(cx).y_to_value(&PaneId::Main, 260.0).unwrap();
            {
                let mut s = shapes.borrow_mut();
                helper
                    .borrow_mut()
                    .set_tool(DrawingTool::HorizontalLine, &mut s);
            }
            window.pointer_down(point(px(350.0), px(260.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(350.0), px(260.0)), MouseButton::Left, cx);
            let hline_id = shapes.borrow().selected().unwrap();
            let placed_price = shapes
                .borrow()
                .get(hline_id)
                .unwrap()
                .horizontal_price()
                .unwrap();
            let store_snap = chart.read(cx).with_bar_store(|store| {
                gpui_klinechart_overlays::snap_anchor_to_store(
                    ShapeAnchor::new(chart.read(cx).x_to_time(350.0).unwrap(), raw_price),
                    store,
                )
            });
            assert!((placed_price - store_snap.price).abs() < 1e-9);

            // 7. Delete + Undo + Redo on committed HorizontalLine emits exact outcomes.
            let del_out = helper.borrow_mut().handle_key_down_outcome(
                &key_event("delete", false, false, false),
                &mut shapes.borrow_mut(),
            );
            assert_eq!(del_out.deleted, Some(hline_id));
            assert_eq!(del_out.selection_changed, Some(None));

            // 8. Undo/Redo of Modify emits modified = Some(id), Move emits modified = None,
            //    and ContextMenu draft cancel emits deleted = None.
            let _ = helper.borrow_mut().handle_key_down_outcome(
                &key_event("z", true, false, false),
                &mut shapes.borrow_mut(),
            );
            let hy = chart
                .read(cx)
                .value_to_y(&PaneId::Main, placed_price)
                .unwrap() as f32;
            outcomes.borrow_mut().clear();
            window.pointer_down(point(px(350.0), px(hy)), MouseButton::Left, cx);
            window.pointer_move(point(px(350.0), px(hy - 24.0)), Some(MouseButton::Left), cx);
            assert!(
                outcomes.borrow().iter().all(|o| o.modified.is_none()),
                "drag Move must not emit modified: {:?}",
                outcomes.borrow()
            );
            window.pointer_up(point(px(350.0), px(hy - 24.0)), MouseButton::Left, cx);
            assert!(
                outcomes
                    .borrow()
                    .iter()
                    .any(|o| o.modified == Some(hline_id)),
                "drag Up must emit modified: {:?}",
                outcomes.borrow()
            );
            let undo_mod = helper.borrow_mut().handle_key_down_outcome(
                &key_event("z", true, false, false),
                &mut shapes.borrow_mut(),
            );
            assert_eq!(undo_mod.modified, Some(hline_id));
            let redo_mod = helper.borrow_mut().handle_key_down_outcome(
                &key_event("y", false, true, false),
                &mut shapes.borrow_mut(),
            );
            assert_eq!(redo_mod.modified, Some(hline_id));

            {
                let mut s = shapes.borrow_mut();
                helper.borrow_mut().set_tool(DrawingTool::TrendLine, &mut s);
            }
            outcomes.borrow_mut().clear();
            window.pointer_down(point(px(200.0), px(200.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(200.0), px(200.0)), MouseButton::Left, cx);
            window.pointer_down(point(px(250.0), px(210.0)), MouseButton::Right, cx);
            window.pointer_up(point(px(250.0), px(210.0)), MouseButton::Right, cx);
            assert!(
                outcomes.borrow().iter().any(|o| {
                    o.action == PointerAction::Consume
                        && o.deleted.is_none()
                        && o.created.is_none()
                        && o.tool_changed_to == Some(DrawingTool::Select)
                }),
                "ContextMenu draft cancel must clear draft without deleted: {:?}",
                outcomes.borrow()
            );

            // 9. Synthetic DoubleClick, Eraser handle/stay mode, cross-pane ShapeId(0)
            //    isolation, and effective-visibility guards across Delete/DoubleClick/Eraser.
            let tpl = event_template
                .borrow()
                .clone()
                .expect("captured real ChartPointerEvent");
            let prim_id = tpl.hit.as_ref().expect("captured hit event").0;
            let mk_ev = |kind: PointerEventKind,
                         button: Option<MouseButton>,
                         pane: Option<PaneId>,
                         ts: Option<i64>,
                         val: Option<f64>,
                         hit: Option<&str>| {
                let mut ev = tpl.clone();
                ev.kind = kind;
                ev.button = button;
                ev.pane = pane;
                ev.timestamp = ts;
                ev.value = val;
                ev.hit = hit.map(|h| (prim_id, PrimitiveHit::new(h.to_owned(), None)));
                ev
            };

            let mut s = ShapesPrimitive::try_new(PaneId::Main).unwrap();
            let mut h = ShapesInteractionHelper::new();
            let sid = s
                .try_add_selected(ShapeEntity::new(ShapeKind::TextCallout {
                    anchor: ShapeAnchor::new(bars[10].timestamp, bars[10].close),
                    text: "Hello".to_owned(),
                    fill_color: None,
                    leader: None,
                }))
                .unwrap();
            assert_eq!(sid.get(), 0);
            let body_hit = format!("shape:{}:body", sid.get());
            let handle_hit = format!("shape:{}:handle:0", sid.get());

            // (a) Unlocked DoubleClick -> Consume + text_edit_requested.
            let dbl_unlocked = h.handle_pointer_event_outcome(
                &mk_ev(
                    PointerEventKind::DoubleClick,
                    Some(MouseButton::Left),
                    Some(PaneId::Main),
                    Some(bars[10].timestamp),
                    Some(bars[10].close),
                    Some(&body_hit),
                ),
                &mut s,
                None,
                None,
            );
            assert_eq!(dbl_unlocked.action, PointerAction::Consume);
            assert_eq!(dbl_unlocked.text_edit_requested, Some(sid));

            // (b) Locked DoubleClick -> Propagate + None.
            s.try_mutate(sid, |e| e.locked = true).unwrap();
            let dbl_locked = h.handle_pointer_event_outcome(
                &mk_ev(
                    PointerEventKind::DoubleClick,
                    Some(MouseButton::Left),
                    Some(PaneId::Main),
                    Some(bars[10].timestamp),
                    Some(bars[10].close),
                    Some(&body_hit),
                ),
                &mut s,
                None,
                None,
            );
            assert_eq!(dbl_locked.action, PointerAction::Propagate);
            assert_eq!(dbl_locked.text_edit_requested, None);
            s.try_mutate(sid, |e| e.locked = false).unwrap();

            // (c) DoubleClick during Polyline placement commits polyline without text edit.
            h.set_tool(DrawingTool::Polyline, &mut s);
            let _ = h.handle_pointer_event_outcome(
                &mk_ev(
                    PointerEventKind::Down,
                    Some(MouseButton::Left),
                    Some(PaneId::Main),
                    Some(bars[5].timestamp),
                    Some(bars[5].low),
                    None,
                ),
                &mut s,
                None,
                None,
            );
            let _ = h.handle_pointer_event_outcome(
                &mk_ev(
                    PointerEventKind::Down,
                    Some(MouseButton::Left),
                    Some(PaneId::Main),
                    Some(bars[12].timestamp),
                    Some(bars[12].high),
                    None,
                ),
                &mut s,
                None,
                None,
            );
            let poly_out = h.handle_pointer_event_outcome(
                &mk_ev(
                    PointerEventKind::DoubleClick,
                    Some(MouseButton::Left),
                    Some(PaneId::Main),
                    Some(bars[12].timestamp),
                    Some(bars[12].high),
                    None,
                ),
                &mut s,
                None,
                None,
            );
            assert_eq!(poly_out.action, PointerAction::Consume);
            assert!(poly_out.created.is_some());
            assert_eq!(poly_out.text_edit_requested, None);
            assert!(!h.is_placing());

            // (d) Cross-pane ShapeId(0) collision must NOT select, edit, or erase Main's ShapeId(0).
            let other_pane = Some(PaneId::named("rsi"));
            s.set_selected(Some(sid));
            let cross_down = h.handle_pointer_event_outcome(
                &mk_ev(
                    PointerEventKind::Down,
                    Some(MouseButton::Left),
                    other_pane.clone(),
                    Some(bars[10].timestamp),
                    Some(bars[10].close),
                    Some(&body_hit),
                ),
                &mut s,
                None,
                None,
            );
            assert_eq!(cross_down.action, PointerAction::Propagate);
            assert_eq!(s.selected(), Some(sid));
            let cross_dbl = h.handle_pointer_event_outcome(
                &mk_ev(
                    PointerEventKind::DoubleClick,
                    Some(MouseButton::Left),
                    other_pane.clone(),
                    Some(bars[10].timestamp),
                    Some(bars[10].close),
                    Some(&body_hit),
                ),
                &mut s,
                None,
                None,
            );
            assert_eq!(cross_dbl.action, PointerAction::Propagate);
            assert_eq!(cross_dbl.text_edit_requested, None);
            h.set_tool(DrawingTool::Eraser, &mut s);
            let cross_erase = h.handle_pointer_event_outcome(
                &mk_ev(
                    PointerEventKind::Down,
                    Some(MouseButton::Left),
                    other_pane,
                    Some(bars[10].timestamp),
                    Some(bars[10].close),
                    Some(&body_hit),
                ),
                &mut s,
                None,
                None,
            );
            assert_eq!(cross_erase.action, PointerAction::Propagate);
            assert!(s.get(sid).is_some());

            // TimeAxis hits (pane: None) remain selectable/editable/erasable.
            h.set_tool(DrawingTool::Select, &mut s);
            let time_axis_dbl = h.handle_pointer_event_outcome(
                &mk_ev(
                    PointerEventKind::DoubleClick,
                    Some(MouseButton::Left),
                    None,
                    None,
                    None,
                    Some(&body_hit),
                ),
                &mut s,
                None,
                None,
            );
            assert_eq!(time_axis_dbl.action, PointerAction::Consume);
            assert_eq!(time_axis_dbl.text_edit_requested, Some(sid));

            // (e) Hidden shapes (entity.visible, primitive visible, visibility_filter)
            //     ignore Delete/Backspace, DoubleClick, and Eraser.
            for mode in ["entity", "primitive", "filter"] {
                match mode {
                    "entity" => s.try_mutate(sid, |e| e.visible = false).unwrap(),
                    "primitive" => s.set_visible(false),
                    "filter" => s.set_visibility_filter(Some(Arc::new(move |id, _| id != sid))),
                    _ => unreachable!(),
                }
                s.set_selected(Some(sid));
                h.set_tool(DrawingTool::Select, &mut s);
                let del_hidden =
                    h.handle_key_down_outcome(&key_event("delete", false, false, false), &mut s);
                assert_eq!(del_hidden.action, PointerAction::Propagate, "mode={mode}");
                assert_eq!(del_hidden.deleted, None, "mode={mode}");
                let dbl_hidden = h.handle_pointer_event_outcome(
                    &mk_ev(
                        PointerEventKind::DoubleClick,
                        Some(MouseButton::Left),
                        Some(PaneId::Main),
                        Some(bars[10].timestamp),
                        Some(bars[10].close),
                        Some(&body_hit),
                    ),
                    &mut s,
                    None,
                    None,
                );
                assert_eq!(dbl_hidden.action, PointerAction::Propagate, "mode={mode}");
                assert_eq!(dbl_hidden.text_edit_requested, None, "mode={mode}");
                h.set_tool(DrawingTool::Eraser, &mut s);
                let erase_hidden = h.handle_pointer_event_outcome(
                    &mk_ev(
                        PointerEventKind::Down,
                        Some(MouseButton::Left),
                        Some(PaneId::Main),
                        Some(bars[10].timestamp),
                        Some(bars[10].close),
                        Some(&body_hit),
                    ),
                    &mut s,
                    None,
                    None,
                );
                assert_eq!(erase_hidden.action, PointerAction::Propagate, "mode={mode}");
                assert!(s.get(sid).is_some(), "mode={mode}");

                s.try_mutate(sid, |e| e.visible = true).unwrap();
                s.set_visible(true);
                s.set_visibility_filter(None);
            }

            // (f) Eraser on ShapeHit::Handle with stay_in_drawing_mode = true keeps Eraser armed.
            h.set_stay_in_drawing_mode(true);
            h.set_tool(DrawingTool::Eraser, &mut s);
            let erase_handle = h.handle_pointer_event_outcome(
                &mk_ev(
                    PointerEventKind::Down,
                    Some(MouseButton::Left),
                    Some(PaneId::Main),
                    Some(bars[10].timestamp),
                    Some(bars[10].close),
                    Some(&handle_hit),
                ),
                &mut s,
                None,
                None,
            );
            assert_eq!(erase_handle.action, PointerAction::Consume);
            assert_eq!(erase_handle.deleted, Some(sid));
            assert_eq!(erase_handle.tool_changed_to, None);
            assert_eq!(h.tool(), DrawingTool::Eraser);
            assert!(s.get(sid).is_none());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn shapes_recorded_edit_methods_undo_redo_drag_draft_and_edge_cases(cx: &mut TestAppContext) {
        let bars = sample_bars();
        let dummy_prim = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).unwrap(),
        ));
        let event_template = Rc::new(RefCell::new(None::<ChartPointerEvent>));
        let tpl_cb = event_template.clone();
        let prim_id = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            let mut pid = None;
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.08, cx).unwrap();
                pid = Some(
                    chart
                        .try_add_primitive(Box::new(dummy_prim.clone()), cx)
                        .unwrap(),
                );
                chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                    if tpl_cb.borrow().is_none() {
                        *tpl_cb.borrow_mut() = Some(ev.clone());
                    }
                    PointerAction::Propagate
                })));
            });
            (chart, pid.unwrap())
        });
        let (chart, prim_id) = prim_id;
        let w_chart = chart.clone();
        let window = cx.open_window(size(px(800.0), px(480.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);
            window.pointer_move(point(px(200.0), px(200.0)), None, cx);
        })
        .unwrap();
        let tpl = event_template
            .borrow()
            .clone()
            .expect("captured real ChartPointerEvent");
        let mk_ev = |kind: PointerEventKind,
                     button: Option<MouseButton>,
                     ts: Option<i64>,
                     price: Option<f64>,
                     hit: Option<&str>| {
            let mut ev = tpl.clone();
            ev.kind = kind;
            ev.button = button;
            ev.pane = Some(PaneId::Main);
            ev.timestamp = ts;
            ev.value = price;
            ev.hit = hit.map(|h| (prim_id, PrimitiveHit::new(h.to_owned(), None)));
            ev
        };

        let mut shapes = ShapesPrimitive::try_new(PaneId::Main).unwrap();
        let mut helper = ShapesInteractionHelper::new();
        let missing = shapes
            .try_add(ShapeEntity::new(ShapeKind::HorizontalLine { price: 1.0 }))
            .unwrap();
        let _ = shapes.remove(missing);

        // Seed initial selection so we can verify try_add_recorded/try_mutate_recorded/duplicate_recorded
        // do not alter shapes.selected().
        let initial = shapes
            .try_add_selected(ShapeEntity::new(ShapeKind::HorizontalLine { price: 90.0 }))
            .unwrap();
        assert_eq!(shapes.selected(), Some(initial));

        // 1. try_add_recorded: valid (including locked) and invalid (atomic).
        let locked_line = ShapeEntity::new(ShapeKind::HorizontalLine { price: 100.0 })
            .with_locked(true)
            .with_style(ShapeStyle::default().with_label("L1"));
        let (id1, add_out) = helper
            .try_add_recorded(&mut shapes, locked_line.clone())
            .unwrap();
        assert_eq!(add_out.action, PointerAction::Consume);
        assert_eq!(add_out.created, Some(id1));
        assert_eq!(add_out.modified, None);
        assert_eq!(add_out.deleted, None);
        assert_eq!(add_out.selection_changed, None);
        assert_eq!(add_out.tool_changed_to, None);
        assert_eq!(shapes.selected(), Some(initial));
        assert!(helper.can_undo());
        assert!(!helper.can_redo());

        // Undo then check redo is preserved across failed try_add_recorded.
        assert!(helper.undo(&mut shapes));
        assert!(shapes.get(id1).is_none());
        assert!(helper.can_redo());

        let invalid_add = helper.try_add_recorded(
            &mut shapes,
            ShapeEntity::new(ShapeKind::HorizontalLine { price: f64::NAN }),
        );
        assert!(matches!(
            invalid_add,
            Err(OverlayError::InvalidFiniteValue {
                field: "horizontal_line.price",
                ..
            })
        ));
        assert!(helper.can_redo());
        assert!(helper.redo(&mut shapes));
        assert_eq!(shapes.get(id1), Some(&locked_line));

        // 2. try_mutate_recorded: normal edit (even when locked), no-op, missing ID, validation error.
        let mut_out = helper
            .try_mutate_recorded(&mut shapes, id1, |e| {
                let _ = e.set_horizontal_price(105.0);
            })
            .unwrap();
        assert_eq!(mut_out.action, PointerAction::Consume);
        assert_eq!(mut_out.modified, Some(id1));
        assert_eq!(mut_out.created, None);
        assert_eq!(mut_out.deleted, None);
        assert_eq!(shapes.get(id1).unwrap().horizontal_price(), Some(105.0));

        // Undo mutation to populate redo stack, then verify no-op does not push undo or clear redo.
        assert!(helper.undo(&mut shapes));
        assert_eq!(shapes.get(id1).unwrap().horizontal_price(), Some(100.0));
        assert!(helper.can_redo());

        let noop_out = helper
            .try_mutate_recorded(&mut shapes, id1, |_| {})
            .unwrap();
        assert_eq!(noop_out, ShapeInteractionOutcome::default());
        assert!(helper.can_redo());

        // Missing ID returns ShapeNotFound without calling closure or clearing redo.
        let called = Cell::new(false);
        let missing_err = helper.try_mutate_recorded(&mut shapes, missing, |_| {
            called.set(true);
        });
        assert_eq!(
            missing_err,
            Err(OverlayError::ShapeNotFound { shape_id: missing })
        );
        assert!(!called.get());
        assert!(helper.can_redo());

        // Validation error on try_mutate_recorded leaves shape and redo intact.
        let bad_mut = helper.try_mutate_recorded(&mut shapes, id1, |e| {
            e.style.width = -1.0;
        });
        assert!(matches!(
            bad_mut,
            Err(OverlayError::InvalidPositiveValue {
                field: "shape.width",
                ..
            })
        ));
        assert_eq!(shapes.get(id1).unwrap().horizontal_price(), Some(100.0));
        assert_eq!(shapes.get(id1).unwrap().style.width, 1.5);
        assert!(helper.can_redo());

        // Redo brings mutation back.
        assert!(helper.redo(&mut shapes));
        assert_eq!(shapes.get(id1).unwrap().horizontal_price(), Some(105.0));

        // 3. duplicate_recorded: works on locked shape, keeps selection, supports undo/redo.
        shapes.set_selected(Some(initial));
        let (dup_id, dup_out) = helper.duplicate_recorded(&mut shapes, id1).unwrap();
        assert_ne!(dup_id, id1);
        assert_eq!(dup_out.action, PointerAction::Consume);
        assert_eq!(dup_out.created, Some(dup_id));
        assert_eq!(dup_out.selection_changed, None);
        assert_eq!(shapes.selected(), Some(initial));
        assert_eq!(shapes.get(dup_id), shapes.get(id1));

        assert!(helper.undo(&mut shapes));
        assert!(shapes.get(dup_id).is_none());
        assert!(shapes.get(id1).is_some());
        assert!(helper.redo(&mut shapes));
        assert_eq!(shapes.get(dup_id), shapes.get(id1));

        // Missing ID returns None without clearing redo.
        assert!(helper.undo(&mut shapes));
        assert!(helper.can_redo());
        assert_eq!(helper.duplicate_recorded(&mut shapes, missing), None);
        assert!(helper.can_redo());

        // 4. remove_recorded: missing returns None; selected emits selection_changed = Some(None);
        //    locked shapes are still removable programmatically; undo restores exact ShapeId.
        assert_eq!(helper.remove_recorded(&mut shapes, missing), None);
        assert!(helper.can_redo());

        shapes.set_selected(Some(id1));
        let rem_out = helper.remove_recorded(&mut shapes, id1).unwrap();
        assert_eq!(rem_out.action, PointerAction::Consume);
        assert_eq!(rem_out.deleted, Some(id1));
        assert_eq!(rem_out.selection_changed, Some(None));
        assert!(shapes.get(id1).is_none());

        assert!(helper.undo(&mut shapes));
        assert_eq!(shapes.get(id1).unwrap().horizontal_price(), Some(105.0));
        assert!(helper.redo(&mut shapes));
        assert!(shapes.get(id1).is_none());

        // 5. Active drag interactions:
        //    (a) validation error preserves active drag, shape, and redo stack.
        //    (b) try_mutate_recorded returning to pre-drag snapshot clears drag without pushing undo.
        //    (c) try_mutate_recorded to new value clears drag and undo restores PRE-drag snapshot.
        //    (d) remove_recorded during drag clears drag and undo restores PRE-drag snapshot.
        let drag_orig = ShapeEntity::new(ShapeKind::HorizontalLine { price: 120.0 });
        let (drag_id, _) = helper
            .try_add_recorded(&mut shapes, drag_orig.clone())
            .unwrap();
        let drag_body = format!("shape:{}:body", drag_id.get());
        let start_drag = |helper: &mut ShapesInteractionHelper,
                          shapes: &mut ShapesPrimitive,
                          moved_price: f64| {
            let down = helper.handle_pointer_event_outcome(
                &mk_ev(
                    PointerEventKind::Down,
                    Some(MouseButton::Left),
                    Some(100),
                    Some(120.0),
                    Some(&drag_body),
                ),
                shapes,
                None,
                None,
            );
            assert_eq!(down.action, PointerAction::Consume);
            let mv = helper.handle_pointer_event_outcome(
                &mk_ev(
                    PointerEventKind::Move,
                    Some(MouseButton::Left),
                    Some(100),
                    Some(moved_price),
                    None,
                ),
                shapes,
                None,
                None,
            );
            assert_eq!(mv.action, PointerAction::Consume);
            assert!(helper.is_dragging());
            assert_eq!(
                shapes.get(drag_id).unwrap().horizontal_price(),
                Some(moved_price)
            );
        };

        // (a) + (b): revert back to pre-drag snapshot preserves redo and does not push undo.
        assert!(helper.undo(&mut shapes));
        assert!(helper.redo(&mut shapes));
        // Create a redo entry so we can verify redo survives error and revert-to-initial.
        let _ = helper
            .try_mutate_recorded(&mut shapes, drag_id, |e| {
                let _ = e.set_horizontal_price(121.0);
            })
            .unwrap();
        assert!(helper.undo(&mut shapes));
        assert!(helper.can_redo());
        start_drag(&mut helper, &mut shapes, 130.0);

        assert!(matches!(
            helper.try_mutate_recorded(&mut shapes, drag_id, |e| {
                e.style.width = f32::NAN;
            }),
            Err(OverlayError::InvalidPositiveValue {
                field: "shape.width",
                ..
            })
        ));
        assert!(helper.is_dragging());
        assert_eq!(shapes.get(drag_id).unwrap().horizontal_price(), Some(130.0));
        assert!(helper.can_redo());

        let revert_out = helper
            .try_mutate_recorded(&mut shapes, drag_id, |e| {
                let _ = e.set_horizontal_price(120.0);
            })
            .unwrap();
        assert_eq!(revert_out.action, PointerAction::Consume);
        assert_eq!(revert_out.modified, None);
        assert!(!helper.is_dragging());
        assert!(helper.can_redo());

        // (c): mutate to new value during drag -> undo restores 120.0 (pre-drag), not 135.0.
        start_drag(&mut helper, &mut shapes, 135.0);
        let drag_mut_out = helper
            .try_mutate_recorded(&mut shapes, drag_id, |e| {
                let _ = e.set_horizontal_price(140.0);
            })
            .unwrap();
        assert_eq!(drag_mut_out.action, PointerAction::Consume);
        assert_eq!(drag_mut_out.modified, Some(drag_id));
        assert!(!helper.is_dragging());
        assert!(!helper.can_redo());
        assert!(helper.undo(&mut shapes));
        assert_eq!(shapes.get(drag_id).unwrap().horizontal_price(), Some(120.0));
        assert!(helper.redo(&mut shapes));
        assert_eq!(shapes.get(drag_id).unwrap().horizontal_price(), Some(140.0));

        // Reset drag_id back to 120.0 for (d).
        assert!(helper.undo(&mut shapes));
        assert_eq!(shapes.get(drag_id).unwrap().horizontal_price(), Some(120.0));
        start_drag(&mut helper, &mut shapes, 150.0);
        let drag_rem_out = helper.remove_recorded(&mut shapes, drag_id).unwrap();
        assert_eq!(drag_rem_out.action, PointerAction::Consume);
        assert_eq!(drag_rem_out.deleted, Some(drag_id));
        assert_eq!(drag_rem_out.selection_changed, Some(None));
        assert!(!helper.is_dragging());
        assert!(shapes.get(drag_id).is_none());
        assert!(helper.undo(&mut shapes));
        assert_eq!(shapes.get(drag_id).unwrap().horizontal_price(), Some(120.0));

        // 6. Uncommitted draft interactions:
        //    keep a redo entry alive to prove draft mutations/removals/duplicates leave redo untouched.
        assert!(helper.undo(&mut shapes));
        assert!(helper.can_redo());

        helper.set_tool(DrawingTool::TrendLine, &mut shapes);
        let _ = helper.handle_pointer_event_outcome(
            &mk_ev(
                PointerEventKind::Down,
                Some(MouseButton::Left),
                Some(1_000),
                Some(100.0),
                None,
            ),
            &mut shapes,
            None,
            None,
        );
        let draft_id = helper.draft_shape_id().expect("active trendline draft");
        assert!(helper.is_placing());
        assert_eq!(shapes.selected(), Some(draft_id));

        // duplicate_recorded rejects uncommitted draft.
        assert_eq!(helper.duplicate_recorded(&mut shapes, draft_id), None);
        assert!(helper.can_redo());

        // try_mutate_recorded on invalid draft fails atomically.
        assert!(matches!(
            helper.try_mutate_recorded(&mut shapes, draft_id, |e| {
                e.style.width = 0.0;
            }),
            Err(OverlayError::InvalidPositiveValue {
                field: "shape.width",
                ..
            })
        ));
        assert!(helper.is_placing());
        assert!(helper.can_redo());

        // try_mutate_recorded on valid draft mutates without recording undo or clearing redo.
        let draft_mut = helper
            .try_mutate_recorded(&mut shapes, draft_id, |e| {
                e.set_label_text(Some("Draft".to_owned()));
            })
            .unwrap();
        assert_eq!(draft_mut, ShapeInteractionOutcome::default());
        assert_eq!(shapes.get(draft_id).unwrap().label_text(), Some("Draft"));
        assert!(helper.can_redo());

        // remove_recorded cancels placement, deletes draft, leaves redo intact, and reports deleted: None.
        let draft_rem = helper.remove_recorded(&mut shapes, draft_id).unwrap();
        assert_eq!(draft_rem.action, PointerAction::Consume);
        assert_eq!(draft_rem.deleted, None);
        assert_eq!(draft_rem.selection_changed, Some(None));
        assert_eq!(draft_rem.tool_changed_to, None);
        assert_eq!(helper.tool(), DrawingTool::TrendLine);
        assert!(!helper.is_placing());
        assert_eq!(helper.draft_shape_id(), None);
        assert!(shapes.get(draft_id).is_none());
        assert!(helper.can_redo());
    }

    #[test]
    fn shape_metadata_and_effective_fill_color_cover_all_variants() {
        let a = ShapeAnchor::new(100, 100.0);
        let b_up = ShapeAnchor::new(200, 120.0);
        let b_flat = ShapeAnchor::new(200, 100.0);
        let b_down = ShapeAnchor::new(200, 80.0);
        let c = ShapeAnchor::new(300, 110.0);
        let explicit_fill = Color::rgba(0x11, 0x22, 0x33, 200);
        let custom_stroke = Color::rgba(0xAA, 0x55, 0x22, 200);

        let all_cases = vec![
            (
                "TrendLine",
                ShapeKind::TrendLine {
                    start: a,
                    end: b_up,
                    extend_left: false,
                    extend_right: false,
                    show_stats: false,
                },
                false,
                false,
                true,
            ),
            (
                "HorizontalRay",
                ShapeKind::HorizontalRay { anchor: a },
                false,
                false,
                true,
            ),
            (
                "HorizontalLine",
                ShapeKind::HorizontalLine { price: 100.0 },
                false,
                false,
                true,
            ),
            (
                "VerticalLine",
                ShapeKind::VerticalLine { timestamp: 100 },
                false,
                false,
                true,
            ),
            (
                "Rect",
                ShapeKind::Rect {
                    start: a,
                    end: b_up,
                    fill_color: None,
                    border_color: None,
                    border_width: 1.5,
                },
                true,
                true,
                true,
            ),
            (
                "ParallelChannel",
                ShapeKind::parallel_channel(a, b_up, 5.0),
                true,
                true,
                true,
            ),
            (
                "FibRetracement",
                ShapeKind::fib_retracement(a, b_up),
                false,
                true,
                false,
            ),
            (
                "FibExtension",
                ShapeKind::fib_extension(a, b_up, c),
                false,
                true,
                false,
            ),
            (
                "TextCallout",
                ShapeKind::TextCallout {
                    anchor: a,
                    text: "Note".to_owned(),
                    fill_color: None,
                    leader: None,
                },
                true,
                false,
                true,
            ),
            (
                "PriceDateRange",
                ShapeKind::price_date_range(a, b_up),
                true,
                true,
                false,
            ),
            (
                "RiskReward",
                ShapeKind::long_position(a, c, b_up),
                false,
                true,
                true,
            ),
            ("Arrow", ShapeKind::arrow(a, b_up), false, false, true),
            (
                "Polyline",
                ShapeKind::polyline(vec![a, b_up]),
                false,
                false,
                true,
            ),
        ];

        assert_eq!(all_cases.len(), 13);
        let dark = ChartStyle::dark();
        let light = ChartStyle::light();

        for (name, kind, exp_fill, exp_alpha, exp_label) in all_cases {
            assert_eq!(kind.supports_fill(), exp_fill, "{name} supports_fill");
            assert_eq!(
                kind.supports_fill_alpha(),
                exp_alpha,
                "{name} supports_fill_alpha"
            );
            assert_eq!(kind.supports_label(), exp_label, "{name} supports_label");

            let mut entity = ShapeEntity::new(kind).with_style(
                ShapeStyle::default()
                    .with_color(custom_stroke)
                    .with_fill_alpha(90),
            );
            assert_eq!(entity.supports_fill(), exp_fill, "{name} entity fill");
            assert_eq!(
                entity.supports_fill_alpha(),
                exp_alpha,
                "{name} entity fill_alpha"
            );
            assert_eq!(entity.supports_label(), exp_label, "{name} entity label");
            assert_eq!(
                entity.set_fill_color(Some(explicit_fill)),
                exp_fill,
                "{name} set_fill_color matches supports_fill"
            );
            if !exp_fill {
                assert_eq!(entity.effective_fill_color(&dark), None, "{name} dark");
                assert_eq!(entity.effective_fill_color(&light), None, "{name} light");
            } else {
                assert!(entity.effective_fill_color(&dark).is_some(), "{name} dark");
                assert!(
                    entity.effective_fill_color(&light).is_some(),
                    "{name} light"
                );
            }
        }

        for style in [&dark, &light] {
            // Rect: default multiplies fallback alpha by 0.18.
            let rect_default = ShapeEntity::new(ShapeKind::Rect {
                start: a,
                end: b_up,
                fill_color: None,
                border_color: None,
                border_width: 1.5,
            });
            assert_eq!(
                rect_default.effective_fill_color(style),
                Some(
                    style
                        .text
                        .with_alpha((f32::from(style.text.a()) * 0.18).round() as u8)
                )
            );
            let rect_styled = rect_default
                .clone()
                .with_style(ShapeStyle::default().with_color(custom_stroke));
            assert_eq!(
                rect_styled.effective_fill_color(style),
                Some(custom_stroke.with_alpha((200.0_f32 * 0.18).round() as u8))
            );
            let rect_alpha_override = rect_default
                .clone()
                .with_style(ShapeStyle::default().with_fill_alpha(77));
            assert_eq!(
                rect_alpha_override.effective_fill_color(style),
                Some(style.text.with_alpha(77))
            );
            let mut rect_explicit = rect_default;
            assert!(rect_explicit.set_fill_color(Some(explicit_fill)));
            assert_eq!(
                rect_explicit.effective_fill_color(style),
                Some(explicit_fill)
            );
            rect_explicit.style.fill_alpha = Some(55);
            assert_eq!(
                rect_explicit.effective_fill_color(style),
                Some(explicit_fill.with_alpha(55))
            );

            // ParallelChannel: default multiplies fallback alpha by 0.14.
            let chan_default = ShapeEntity::new(ShapeKind::parallel_channel(a, b_up, 5.0));
            assert_eq!(
                chan_default.effective_fill_color(style),
                Some(
                    style
                        .text
                        .with_alpha((f32::from(style.text.a()) * 0.14).round() as u8)
                )
            );
            let mut chan_custom =
                chan_default.with_style(ShapeStyle::default().with_color(custom_stroke));
            assert_eq!(
                chan_custom.effective_fill_color(style),
                Some(custom_stroke.with_alpha((200.0_f32 * 0.14).round() as u8))
            );
            chan_custom.style.fill_alpha = Some(42);
            assert_eq!(
                chan_custom.effective_fill_color(style),
                Some(custom_stroke.with_alpha(42))
            );
            assert!(chan_custom.set_fill_color(Some(explicit_fill)));
            assert_eq!(
                chan_custom.effective_fill_color(style),
                Some(explicit_fill.with_alpha(42))
            );

            // TextCallout: ignores fill_alpha completely.
            let callout_default = ShapeEntity::new(ShapeKind::TextCallout {
                anchor: a,
                text: "Hi".to_owned(),
                fill_color: None,
                leader: None,
            })
            .with_style(ShapeStyle::default().with_fill_alpha(12));
            assert_eq!(
                callout_default.effective_fill_color(style),
                Some(style.panel_background)
            );
            let mut callout_explicit = callout_default;
            assert!(callout_explicit.set_fill_color(Some(explicit_fill)));
            assert_eq!(
                callout_explicit.effective_fill_color(style),
                Some(explicit_fill)
            );

            // PriceDateRange: semantic up/down/flat with non-multiplied default alpha 0.16.
            let mut translucent_style = style.clone();
            translucent_style.up_candle = style.up_candle.with_alpha(128);
            translucent_style.down_candle = style.down_candle.with_alpha(100);
            let expected_alpha = (0.16_f32 * 255.0).round() as u8;

            let pdr_up = ShapeEntity::new(ShapeKind::price_date_range(a, b_up));
            assert_eq!(
                pdr_up.effective_fill_color(&translucent_style),
                Some(translucent_style.up_candle.with_alpha(expected_alpha))
            );
            let pdr_flat = ShapeEntity::new(ShapeKind::price_date_range(a, b_flat));
            assert_eq!(
                pdr_flat.effective_fill_color(&translucent_style),
                Some(translucent_style.up_candle.with_alpha(expected_alpha))
            );
            let pdr_down = ShapeEntity::new(ShapeKind::price_date_range(a, b_down));
            assert_eq!(
                pdr_down.effective_fill_color(&translucent_style),
                Some(translucent_style.down_candle.with_alpha(expected_alpha))
            );
            let pdr_color = pdr_down
                .clone()
                .with_style(ShapeStyle::default().with_color(custom_stroke));
            assert_eq!(
                pdr_color.effective_fill_color(&translucent_style),
                Some(custom_stroke.with_alpha(expected_alpha))
            );
            let pdr_alpha = pdr_color.with_style(
                ShapeStyle::default()
                    .with_color(custom_stroke)
                    .with_fill_alpha(88),
            );
            assert_eq!(
                pdr_alpha.effective_fill_color(&translucent_style),
                Some(custom_stroke.with_alpha(88))
            );
            let mut pdr_explicit = pdr_down;
            assert!(pdr_explicit.set_fill_color(Some(explicit_fill)));
            assert_eq!(
                pdr_explicit.effective_fill_color(&translucent_style),
                Some(explicit_fill)
            );
            pdr_explicit.style.fill_alpha = Some(33);
            assert_eq!(
                pdr_explicit.effective_fill_color(&translucent_style),
                Some(explicit_fill.with_alpha(33))
            );
        }
    }

    #[gpui_kit::test]
    fn weak_magnet_auto_fallback_via_handle_pointer_event_with_store(cx: &mut TestAppContext) {
        let bars = sample_bars();
        let mut store = BarStore::new();
        store.try_replace_all(&bars).unwrap();
        let store = Rc::new(store);

        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).unwrap(),
        ));
        let helper = Rc::new(RefCell::new(ShapesInteractionHelper::new()));
        let s_cb = shapes.clone();
        let h_cb = helper.clone();
        let st_cb = store.clone();

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.08, cx).unwrap();
                chart
                    .try_add_primitive(Box::new(shapes.clone()), cx)
                    .unwrap();
                chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                    let mut s = s_cb.borrow_mut();
                    h_cb.borrow_mut()
                        .handle_pointer_event_with_store(ev, &mut s, &st_cb)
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

        win.update(cx, |_, window, cx| {
            window.render_frame(cx);
            let target_x = 350.0_f32;
            let ts = chart.read(cx).x_to_time(f64::from(target_x)).unwrap();
            let nearest = bars
                .iter()
                .min_by_key(|b| b.timestamp.abs_diff(ts))
                .unwrap();
            // Pick a price strictly away from all OHLC levels of the nearest bar.
            let candidate_price = nearest.high + 1.25;
            let target_y = chart
                .read(cx)
                .value_to_y(&PaneId::Main, candidate_price)
                .unwrap() as f32;
            let high_y = chart
                .read(cx)
                .value_to_y(&PaneId::Main, nearest.high)
                .unwrap();
            let dist_px = (high_y - f64::from(target_y)).abs();
            assert!(
                dist_px > 2.0,
                "test point must sit cleanly above nearest high (dist={dist_px})"
            );

            // Outside max_distance_px: keeps raw price without explicit price_to_y.
            helper
                .borrow_mut()
                .try_set_magnet_mode(MagnetMode::Weak {
                    max_distance_px: (dist_px * 0.4).max(0.5),
                })
                .unwrap();
            {
                let mut s = shapes.borrow_mut();
                helper
                    .borrow_mut()
                    .set_tool(DrawingTool::HorizontalLine, &mut s);
            }
            window.pointer_down(point(px(target_x), px(target_y)), MouseButton::Left, cx);
            window.pointer_up(point(px(target_x), px(target_y)), MouseButton::Left, cx);
            let raw_id = shapes.borrow().selected().unwrap();
            let raw_placed = shapes
                .borrow()
                .get(raw_id)
                .unwrap()
                .horizontal_price()
                .unwrap();
            let expected_raw = chart
                .read(cx)
                .y_to_value(&PaneId::Main, f64::from(target_y))
                .unwrap();
            assert!(
                (raw_placed - expected_raw).abs() < 1e-6,
                "outside max_distance_px must keep raw price: placed={raw_placed}, raw={expected_raw}"
            );

            // Inside max_distance_px: auto-falls back to event.value_to_y and snaps to nearest OHLC.
            helper
                .borrow_mut()
                .try_set_magnet_mode(MagnetMode::Weak {
                    max_distance_px: dist_px + 4.0,
                })
                .unwrap();
            {
                let mut s = shapes.borrow_mut();
                helper
                    .borrow_mut()
                    .set_tool(DrawingTool::HorizontalLine, &mut s);
            }
            window.pointer_down(point(px(target_x), px(target_y)), MouseButton::Left, cx);
            window.pointer_up(point(px(target_x), px(target_y)), MouseButton::Left, cx);
            let snapped_id = shapes.borrow().selected().unwrap();
            let snapped_placed = shapes
                .borrow()
                .get(snapped_id)
                .unwrap()
                .horizontal_price()
                .unwrap();
            assert!(
                (snapped_placed - nearest.high).abs() < 1e-9,
                "inside max_distance_px must snap to nearest high: placed={snapped_placed}, high={}",
                nearest.high
            );
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn weak_magnet_skips_snapping_on_left_axis_and_without_projection(cx: &mut TestAppContext) {
        use gpui_klinechart::core::ValueSeries;
        use gpui_klinechart::{ChartHitRegion, SeriesAppearance, ValueScaleId};

        let bars = sample_bars();
        let mut store = BarStore::new();
        store.try_replace_all(&bars).unwrap();
        let mut left_series = ValueSeries::new();
        let left_pts: Vec<(i64, Option<f64>)> = bars
            .iter()
            .enumerate()
            .map(|(i, b)| (b.timestamp, Some(50.0 + i as f64)))
            .collect();
        left_series.try_replace_all(&left_pts).unwrap();

        let captured_left = Rc::new(RefCell::new(None::<ChartPointerEvent>));
        let captured_time_axis = Rc::new(RefCell::new(None::<ChartPointerEvent>));
        let left_cb = captured_left.clone();
        let time_cb = captured_time_axis.clone();

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.08, cx).unwrap();
                chart
                    .try_add_series_on_scale(
                        PaneId::Main,
                        ValueScaleId::Left,
                        left_series,
                        SeriesAppearance::ThemeLine {
                            palette_slot: 0,
                            overrides: Default::default(),
                        },
                        cx,
                    )
                    .unwrap();
                chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                    if ev.region == ChartHitRegion::LeftValueAxis {
                        *left_cb.borrow_mut() = Some(ev.clone());
                    } else if ev.region == ChartHitRegion::TimeAxis {
                        *time_cb.borrow_mut() = Some(ev.clone());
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

        win.update(cx, |_, window, cx| {
            window.render_frame(cx);
            let metrics = chart.read(cx).layout_metrics().unwrap();
            let ox = f32::from(metrics.container_bounds.origin.x);
            let oy = f32::from(metrics.container_bounds.origin.y);
            let left_axis = metrics
                .left_value_axis_bounds
                .expect("left value axis must be visible");
            let time_axis = metrics.time_axis_bounds.expect("time axis must be visible");
            window.pointer_move(
                point(
                    px(ox + f32::from(left_axis.origin.x) + f32::from(left_axis.size.width) * 0.5),
                    px(oy + f32::from(left_axis.origin.y) + f32::from(left_axis.size.height) * 0.5),
                ),
                None,
                cx,
            );
            window.pointer_move(
                point(
                    px(ox + f32::from(time_axis.origin.x) + f32::from(time_axis.size.width) * 0.5),
                    px(oy + f32::from(time_axis.origin.y) + f32::from(time_axis.size.height) * 0.5),
                ),
                None,
                cx,
            );
        })
        .unwrap();

        let target_bar = &bars[30];
        let raw_price = target_bar.high + 1.25;
        let mut shapes = ShapesPrimitive::try_new(PaneId::Main).unwrap();
        let mut helper = ShapesInteractionHelper::new();
        helper
            .try_set_magnet_mode(MagnetMode::Weak {
                max_distance_px: 500.0,
            })
            .unwrap();

        // LeftValueAxis carries a Left-scale projection: fallback must NOT use it.
        let mut left_ev = captured_left
            .borrow()
            .clone()
            .expect("captured LeftValueAxis event");
        assert!(left_ev.value_to_y(raw_price).is_some());
        left_ev.kind = PointerEventKind::Down;
        left_ev.button = Some(MouseButton::Left);
        left_ev.pane = Some(PaneId::Main);
        left_ev.timestamp = Some(target_bar.timestamp);
        left_ev.value = Some(raw_price);
        helper.set_tool(DrawingTool::HorizontalLine, &mut shapes);
        let _ = helper.handle_pointer_event_with_store(&left_ev, &mut shapes, &store);
        let left_id = shapes.selected().unwrap();
        let left_price = shapes.get(left_id).unwrap().horizontal_price().unwrap();
        assert!(
            (left_price - raw_price).abs() < 1e-12,
            "LeftValueAxis must skip weak-magnet fallback: placed={left_price}, raw={raw_price}"
        );

        // Event with value_to_y == None must skip snapping (never strong-snap).
        let mut no_proj_ev = captured_time_axis
            .borrow()
            .clone()
            .expect("captured TimeAxis event");
        assert_eq!(no_proj_ev.value_to_y(raw_price), None);
        no_proj_ev.kind = PointerEventKind::Down;
        no_proj_ev.button = Some(MouseButton::Left);
        no_proj_ev.pane = Some(PaneId::Main);
        no_proj_ev.timestamp = Some(target_bar.timestamp);
        no_proj_ev.value = Some(raw_price);
        helper.set_tool(DrawingTool::HorizontalLine, &mut shapes);
        let _ = helper.handle_pointer_event_with_store(&no_proj_ev, &mut shapes, &store);
        let no_proj_id = shapes.selected().unwrap();
        let no_proj_price = shapes.get(no_proj_id).unwrap().horizontal_price().unwrap();
        assert!(
            (no_proj_price - raw_price).abs() < 1e-12,
            "missing projection must skip weak-magnet snapping: placed={no_proj_price}, raw={raw_price}"
        );
    }

    #[cfg(feature = "serde")]
    #[test]
    fn new_drawing_tools_and_magnet_mode_serde_roundtrip() {
        for tool in [DrawingTool::TextCallout, DrawingTool::Eraser] {
            let json = serde_json::to_string(&tool).unwrap();
            assert_eq!(serde_json::from_str::<DrawingTool>(&json).unwrap(), tool);
        }
        for mode in [
            MagnetMode::Off,
            MagnetMode::Weak {
                max_distance_px: 12.5,
            },
            MagnetMode::Strong,
        ] {
            let json = serde_json::to_string(&mode).unwrap();
            assert_eq!(serde_json::from_str::<MagnetMode>(&json).unwrap(), mode);
        }
    }
}

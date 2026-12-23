//! Unit and GPUI entity integration tests for v0.2 `LegendPrimitive` styling
//! and interactive hit-testing, `ShapesPrimitive` style/handle customization,
//! `RiskReward`/`Arrow`/`Polyline` shapes, undo/redo history, and OHLC magnet
//! snapping.

#[cfg(feature = "legend")]
mod legend_v2_tests {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    use gpui_kit::test::{TestEventExt as _, TestSupportExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Context, CursorStyle, Entity, InteractiveElement as _, IntoElement,
        ParentElement as _, Render, Styled as _, TestAppContext, Window, div, point, px, size,
    };
    use gpui_klinechart::core::{Bar, ValueSeries};
    use gpui_klinechart::{
        Color, KLineChart, PaneId, PointerAction, PointerEventKind, Primitive, PrimitiveHit,
        SeriesAppearance, SeriesId,
    };
    use gpui_klinechart_overlays::{
        LegendAnchor, LegendHit, LegendLayout, LegendPrimitive, LegendStyle, OverlayError,
    };

    struct Host {
        chart: Entity<KLineChart>,
    }

    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("legend-v2-host")
                .test_support()
                .size_full()
                .child(self.chart.clone())
        }
    }

    fn sample_bars() -> Vec<Bar> {
        (0..40)
            .map(|i| {
                let c = 100.0 + i as f64 * 0.5;
                Bar::new(1_000_000 + i * 60_000, c, c + 1.5, c - 1.5, c + 0.2, 1000.0).unwrap()
            })
            .collect()
    }

    #[test]
    fn legend_style_validation_and_atomic_setter() {
        let mut legend = LegendPrimitive::new();
        assert_eq!(legend.style().anchor, LegendAnchor::TopLeft);
        assert_eq!(legend.style().font_size, 11.5);
        assert_eq!(legend.style().background_alpha, 0.72);
        assert_eq!(legend.style().corner_radius, 3.0);
        assert_eq!(legend.style().padding_x, 8.0);
        assert_eq!(legend.style().padding_y, 6.0);
        assert!(!legend.is_interactive());
        assert!(!legend.is_hit_testable());

        let valid = LegendStyle::default()
            .with_anchor(LegendAnchor::BottomRight)
            .with_font_size(13.0)
            .with_background_alpha(0.85)
            .with_background_color(Color::from_rgb_hex(0x112233))
            .with_border_color(Color::from_rgb_hex(0x445566))
            .with_text_color(Color::from_rgb_hex(0xffffff))
            .with_muted_text_color(Color::from_rgb_hex(0xaaaaaa))
            .with_corner_radius(5.0)
            .with_padding_x(12.0)
            .with_padding_y(9.0);
        legend.try_set_style(valid.clone()).unwrap();
        assert_eq!(legend.style(), &valid);
        assert_eq!(legend.font_size(), 13.0);
        assert_eq!(legend.background_alpha(), 0.85);

        let bad_cases = [
            LegendStyle::default().with_font_size(0.0),
            LegendStyle::default().with_font_size(f32::NAN),
            LegendStyle::default().with_font_size(64.5),
            LegendStyle::default().with_background_alpha(-0.1),
            LegendStyle::default().with_background_alpha(1.1),
            LegendStyle::default().with_corner_radius(-1.0),
            LegendStyle::default().with_corner_radius(f32::INFINITY),
            LegendStyle::default().with_padding_x(-2.0),
            LegendStyle::default().with_padding_y(f32::NAN),
        ];
        for bad in bad_cases {
            assert!(matches!(
                legend.try_set_style(bad),
                Err(OverlayError::InvalidPositiveValue { .. } | OverlayError::InvalidRange { .. })
            ));
            // Must remain untouched after every failed mutation.
            assert_eq!(legend.style(), &valid);
        }

        // Delegation keeps existing setter contracts intact.
        assert!(legend.try_set_font_size(12.0).is_ok());
        assert_eq!(legend.style().font_size, 12.0);
        assert!(legend.try_set_background_alpha(0.5).is_ok());
        assert_eq!(legend.style().background_alpha, 0.5);
    }

    #[gpui_kit::test]
    fn legend_hit_parse_with_and_all_anchors_inline_stacked_dimmed_toggle_remove(
        cx: &mut TestAppContext,
    ) {
        let bars = sample_bars();
        let legend = Rc::new(RefCell::new(LegendPrimitive::new()));
        // Passive legend must stay non-hit-testable until interactive is enabled.
        assert!(!legend.borrow().is_hit_testable());
        legend.borrow_mut().set_interactive(true);
        assert!(legend.borrow().is_hit_testable());
        // Opting in before mount keeps hit-testing enabled even when temporarily hidden.
        legend.borrow_mut().set_visible(false);
        assert!(legend.borrow().is_hit_testable());
        legend.borrow_mut().set_visible(true);
        // Start toggled off at runtime to confirm runtime suppression after mounting.
        let passive_legend = Rc::new(RefCell::new(LegendPrimitive::new()));
        let known_ids: Rc<RefCell<HashMap<u64, SeriesId>>> = Rc::new(RefCell::new(HashMap::new()));
        type HitLog = Rc<RefCell<Vec<(LegendHit, Option<CursorStyle>)>>>;
        let seen_hits: HitLog = Rc::new(RefCell::new(Vec::new()));

        let ids_cb = known_ids.clone();
        let seen_cb = seen_hits.clone();
        let mut s1_id = None;
        let mut passive_prim_id = None;

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.08, cx).unwrap();

                let mut s1 = ValueSeries::new();
                let pts: Vec<(i64, Option<f64>)> =
                    bars.iter().map(|b| (b.timestamp, Some(b.close))).collect();
                s1.try_replace_all(&pts).unwrap();
                let id1 = chart
                    .try_add_series(
                        s1,
                        PaneId::Main,
                        SeriesAppearance::ThemeLine {
                            palette_slot: 0,
                            overrides: Default::default(),
                        },
                        cx,
                    )
                    .unwrap();
                chart
                    .try_set_series_title(id1, Some("EMA".to_owned()), cx)
                    .unwrap();
                s1_id = Some(id1);
                known_ids.borrow_mut().insert(id1.get(), id1);

                let mut s2 = ValueSeries::new();
                let pts2: Vec<(i64, Option<f64>)> = bars
                    .iter()
                    .map(|b| (b.timestamp, Some(b.close - 1.0)))
                    .collect();
                s2.try_replace_all(&pts2).unwrap();
                let id2 = chart
                    .try_add_series(
                        s2,
                        PaneId::Main,
                        SeriesAppearance::ThemeLine {
                            palette_slot: 1,
                            overrides: Default::default(),
                        },
                        cx,
                    )
                    .unwrap();
                chart
                    .try_set_series_title(id2, Some("SMA".to_owned()), cx)
                    .unwrap();
                known_ids.borrow_mut().insert(id2.get(), id2);

                passive_prim_id = Some(
                    chart
                        .try_add_primitive(Box::new(passive_legend.clone()), cx)
                        .unwrap(),
                );
                chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                    if ev.kind == PointerEventKind::Move
                        && let Some((_, ref hit)) = ev.hit
                    {
                        let parsed =
                            LegendHit::parse_with(hit, |raw| ids_cb.borrow().get(&raw).copied());
                        if let Some(parsed) = parsed {
                            seen_cb.borrow_mut().push((parsed, hit.cursor));
                        }
                    }
                    PointerAction::Propagate
                })));
            });
            chart
        });
        let passive_prim_id = passive_prim_id.unwrap();

        let s1_id = s1_id.unwrap();
        // Verify LegendHit::parse (via SeriesId::from_raw) and parse_with directly
        // for valid, unknown, and malformed ids.
        let toggle_hit = PrimitiveHit::new(
            format!("legend:toggle:{}", s1_id.get()),
            Some(CursorStyle::PointingHand),
        );
        assert_eq!(
            LegendHit::parse(&toggle_hit),
            Some(LegendHit::ToggleSeries(s1_id))
        );
        assert_eq!(
            LegendHit::parse_with(&toggle_hit, |raw| (raw == s1_id.get()).then_some(s1_id)),
            Some(LegendHit::ToggleSeries(s1_id))
        );
        assert_eq!(LegendHit::parse_with(&toggle_hit, |_| None), None);
        let remove_hit = PrimitiveHit::new(format!("legend:remove:{}", s1_id.get()), None);
        assert_eq!(
            LegendHit::parse(&remove_hit),
            Some(LegendHit::RemoveSeries(s1_id))
        );
        assert_eq!(
            LegendHit::parse_with(&remove_hit, |raw| (raw == s1_id.get()).then_some(s1_id)),
            Some(LegendHit::RemoveSeries(s1_id))
        );
        assert_eq!(
            LegendHit::parse(&PrimitiveHit::new("legend:toggle:not-a-num", None)),
            None
        );
        assert_eq!(
            LegendHit::parse(&PrimitiveHit::new("other:toggle:1", None)),
            None
        );
        assert_eq!(
            LegendHit::parse_with(&PrimitiveHit::new("legend:toggle:not-a-num", None), |_| {
                Some(s1_id)
            }),
            None
        );
        assert_eq!(
            LegendHit::parse_with(&PrimitiveHit::new("other:toggle:1", None), |_| Some(s1_id)),
            None
        );

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(820.0), px(520.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            // Passive legend (default) must NOT be hit-testable or intercept hovers.
            window.render_frame(cx);
            seen_hits.borrow_mut().clear();
            for y in (10..80).step_by(8) {
                for x in (10..260).step_by(8) {
                    window.pointer_move(point(px(x as f32), px(y as f32)), None, cx);
                }
            }
            assert!(
                seen_hits.borrow().is_empty(),
                "passive legend must never emit LegendHit"
            );

            // Replace passive legend with interactive legend (mounted with interactive = true).
            chart.update(cx, |c, cx| {
                c.try_remove_primitive(passive_prim_id, cx).unwrap();
                c.try_add_primitive(Box::new(legend.clone()), cx).unwrap();
            });
            for layout in [LegendLayout::Inline, LegendLayout::Stacked] {
                for anchor in [
                    LegendAnchor::TopLeft,
                    LegendAnchor::TopRight,
                    LegendAnchor::BottomLeft,
                    LegendAnchor::BottomRight,
                ] {
                    {
                        let mut l = legend.borrow_mut();
                        l.set_layout(layout);
                        l.try_set_style(
                            LegendStyle::default()
                                .with_anchor(anchor)
                                .with_border_color(Color::from_rgb_hex(0x38bdf8)),
                        )
                        .unwrap();
                        l.set_series_hidden(s1_id, false);
                    }
                    chart.update(cx, |c, cx| {
                        c.invalidate_primitives(cx);
                    });
                    window.render_frame(cx);
                    seen_hits.borrow_mut().clear();

                    let (x_range, y_range) = match anchor {
                        LegendAnchor::TopLeft => (8..320, 6..120),
                        LegendAnchor::TopRight => (420..760, 6..120),
                        LegendAnchor::BottomLeft => (8..320, 380..500),
                        LegendAnchor::BottomRight => (420..760, 380..500),
                        _ => unreachable!(),
                    };
                    for y in y_range.step_by(6) {
                        for x in x_range.clone().step_by(6) {
                            window.pointer_move(point(px(x as f32), px(y as f32)), None, cx);
                        }
                    }

                    let saw_toggle = seen_hits.borrow().iter().any(|(h, c)| {
                        *h == LegendHit::ToggleSeries(s1_id)
                            && *c == Some(CursorStyle::PointingHand)
                    });
                    let saw_remove = seen_hits.borrow().iter().any(|(h, c)| {
                        *h == LegendHit::RemoveSeries(s1_id)
                            && *c == Some(CursorStyle::PointingHand)
                    });
                    assert!(
                        saw_toggle && saw_remove,
                        "expected toggle and remove hits for {anchor:?} / {layout:?}, got {:?}",
                        seen_hits.borrow()
                    );
                }
            }

            // Dimmed hidden row must stay clickable when interactive so users can unhide it.
            {
                let mut l = legend.borrow_mut();
                l.set_layout(LegendLayout::Inline);
                l.try_set_style(LegendStyle::default().with_anchor(LegendAnchor::TopLeft))
                    .unwrap();
                l.set_series_hidden(s1_id, true);
            }
            chart.update(cx, |c, cx| {
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            seen_hits.borrow_mut().clear();
            for y in (6..90).step_by(5) {
                for x in (8..320).step_by(5) {
                    window.pointer_move(point(px(x as f32), px(y as f32)), None, cx);
                }
            }
            assert!(
                seen_hits
                    .borrow()
                    .iter()
                    .any(|(h, _)| *h == LegendHit::ToggleSeries(s1_id)),
                "dimmed hidden series row must still emit ToggleSeries when interactive"
            );

            // When passive, hidden series omits the row cleanly.
            legend.borrow_mut().set_interactive(false);
            chart.update(cx, |c, cx| {
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            seen_hits.borrow_mut().clear();
            for y in (6..90).step_by(5) {
                for x in (8..320).step_by(5) {
                    window.pointer_move(point(px(x as f32), px(y as f32)), None, cx);
                }
            }
            assert!(seen_hits.borrow().is_empty());

            // Also verify chart-level hidden series stays clickable while interactive.
            legend.borrow_mut().set_interactive(true);
            legend.borrow_mut().set_series_hidden(s1_id, false);
            chart.update(cx, |c, cx| {
                c.try_set_series_visible(s1_id, false, cx).unwrap();
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            seen_hits.borrow_mut().clear();
            for y in (6..90).step_by(5) {
                for x in (8..320).step_by(5) {
                    window.pointer_move(point(px(x as f32), px(y as f32)), None, cx);
                }
            }
            assert!(
                seen_hits
                    .borrow()
                    .iter()
                    .any(|(h, _)| *h == LegendHit::ToggleSeries(s1_id)),
                "chart-hidden series must still be toggleable in interactive legend"
            );

            // Border-only legend (background_alpha = 0.0 + border_color) renders cleanly.
            {
                let mut l = legend.borrow_mut();
                l.try_set_style(
                    LegendStyle::default()
                        .with_background_alpha(0.0)
                        .with_border_color(Color::from_rgb_hex(0xf59e0b)),
                )
                .unwrap();
                l.set_interactive(true);
            }
            chart.update(cx, |c, cx| {
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);

            // Removing all series causes hit_test to early-return None cleanly.
            chart.update(cx, |c, cx| {
                for sid in c.series_ids() {
                    c.try_remove_series(sid, cx).unwrap();
                }
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            seen_hits.borrow_mut().clear();
            for y in (6..80).step_by(6) {
                for x in (8..260).step_by(6) {
                    window.pointer_move(point(px(x as f32), px(y as f32)), None, cx);
                }
            }
            assert!(seen_hits.borrow().is_empty());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn legend_narrow_pane_clips_remove_hit_and_key_tracks_crosshair_and_visibility(
        cx: &mut TestAppContext,
    ) {
        let bars = sample_bars();
        let legend = Rc::new(RefCell::new(LegendPrimitive::new()));
        legend.borrow_mut().set_interactive(true);
        legend
            .borrow_mut()
            .try_set_style(LegendStyle::default().with_padding_x(8.0))
            .unwrap();
        let known_ids: Rc<RefCell<HashMap<u64, SeriesId>>> = Rc::new(RefCell::new(HashMap::new()));
        type HitLog = Rc<RefCell<Vec<(LegendHit, f32)>>>;
        let seen_hits: HitLog = Rc::new(RefCell::new(Vec::new()));
        let ids_cb = known_ids.clone();
        let seen_cb = seen_hits.clone();
        let mut s_id = None;

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.08, cx).unwrap();
                let mut s = ValueSeries::new();
                let pts: Vec<(i64, Option<f64>)> =
                    bars.iter().map(|b| (b.timestamp, Some(b.close))).collect();
                s.try_replace_all(&pts).unwrap();
                let id = chart
                    .try_add_series(
                        s,
                        PaneId::Main,
                        SeriesAppearance::ThemeLine {
                            palette_slot: 0,
                            overrides: Default::default(),
                        },
                        cx,
                    )
                    .unwrap();
                chart
                    .try_set_series_title(
                        id,
                        Some("VERY_LONG_SERIES_LABEL_FOR_CLIPPING".to_owned()),
                        cx,
                    )
                    .unwrap();
                s_id = Some(id);
                known_ids.borrow_mut().insert(id.get(), id);
                chart
                    .try_add_primitive(Box::new(legend.clone()), cx)
                    .unwrap();
                chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                    if ev.kind == PointerEventKind::Move
                        && let Some((_, ref hit)) = ev.hit
                    {
                        let parsed =
                            LegendHit::parse_with(hit, |raw| ids_cb.borrow().get(&raw).copied());
                        if let Some(parsed) = parsed {
                            seen_cb
                                .borrow_mut()
                                .push((parsed, f32::from(ev.window_position.x)));
                        }
                    }
                    PointerAction::Propagate
                })));
            });
            chart
        });
        let s_id = s_id.unwrap();

        // Narrow window where the long series label pushes the `×` button past row.bounds.
        let w_chart = chart.clone();
        let window = cx.open_window(size(px(170.0), px(220.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);
            seen_hits.borrow_mut().clear();
            // First verify the toggle button is visible while the clipped `×` button is not.
            for y in (6..190).step_by(4) {
                for x in (8..168).step_by(4) {
                    window.pointer_move(point(px(x as f32), px(y as f32)), None, cx);
                }
            }
            assert!(
                seen_hits
                    .borrow()
                    .iter()
                    .any(|(h, _)| *h == LegendHit::ToggleSeries(s_id)),
                "toggle button on narrow pane must remain hit-testable, got {:?}",
                seen_hits.borrow()
            );
            // The clipped-off `×` button beyond the narrow row must never register as clickable.
            assert!(
                !seen_hits
                    .borrow()
                    .iter()
                    .any(|(h, _)| *h == LegendHit::RemoveSeries(s_id)),
                "clipped remove button on narrow pane must not be hit-testable, got {:?}",
                seen_hits.borrow()
            );

            // Moving crosshair updates crosshair_index (invalidating CachedHitKey) and
            // toggling series.visible updates meta_hash without panics or stale hits.
            window.pointer_move(point(px(60.0), px(120.0)), None, cx);
            chart.update(cx, |c, cx| {
                c.try_set_series_visible(s_id, false, cx).unwrap();
            });
            seen_hits.borrow_mut().clear();
            for y in (6..190).step_by(6) {
                for x in (8..160).step_by(6) {
                    window.pointer_move(point(px(x as f32), px(y as f32)), None, cx);
                }
            }
            assert!(
                seen_hits
                    .borrow()
                    .iter()
                    .any(|(h, _)| *h == LegendHit::ToggleSeries(s_id)),
                "toggle button must stay hit-testable after cache-key invalidation, got {:?}",
                seen_hits.borrow()
            );
            assert!(
                !seen_hits
                    .borrow()
                    .iter()
                    .any(|(h, _)| *h == LegendHit::RemoveSeries(s_id))
            );
        })
        .unwrap();
    }
}

#[cfg(feature = "shapes")]
mod shapes_v2_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::test::{TestEventExt as _, TestSupportExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, KeyDownEvent,
        Keystroke, Modifiers, MouseButton, ParentElement as _, Render, Styled as _, TestAppContext,
        Window, div, point, px, size,
    };
    use gpui_klinechart::core::{Bar, BarStore};
    use gpui_klinechart::{Color, KLineChart, PaneId, PointerAction, PointerEventKind};
    use gpui_klinechart_overlays::{
        DrawingTool, OverlayError, ShapeAnchor, ShapeEntity, ShapeHit, ShapeKind, ShapeStyle,
        ShapesInteractionHelper, ShapesPrimitive, snap_anchor_to_store,
    };

    struct Host {
        chart: Entity<KLineChart>,
    }

    impl Render for Host {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("shapes-v2-host")
                .test_support()
                .size_full()
                .child(self.chart.clone())
        }
    }

    fn key_event(key: &str, control: bool, platform: bool, shift: bool) -> KeyDownEvent {
        KeyDownEvent {
            keystroke: Keystroke {
                modifiers: Modifiers {
                    control,
                    platform,
                    shift,
                    alt: false,
                    function: false,
                },
                key: key.to_owned(),
                key_char: None,
            },
            is_held: false,
            prefer_character_input: false,
        }
    }

    fn sample_bars() -> Vec<Bar> {
        (0..60)
            .map(|i| {
                let c = 100.0 + i as f64 * 0.5;
                Bar::new(1_000_000 + i * 1_000, c, c + 2.0, c - 2.0, c + 0.5, 500.0).unwrap()
            })
            .collect()
    }

    #[test]
    fn shape_style_handle_customization_and_new_shape_validation() {
        let mut shapes = ShapesPrimitive::try_new(PaneId::Main).unwrap();
        assert_eq!(shapes.handle_radius(), 4.5);
        assert_eq!(shapes.handle_fill_color(), None);
        assert_eq!(shapes.handle_border_color(), None);

        assert!(matches!(
            shapes.try_set_handle_radius(0.5),
            Err(OverlayError::InvalidRange {
                field: "handle_radius",
                ..
            })
        ));
        assert!(matches!(
            shapes.try_set_handle_radius(25.0),
            Err(OverlayError::InvalidRange {
                field: "handle_radius",
                ..
            })
        ));
        assert!(matches!(
            shapes.try_set_handle_radius(f32::NAN),
            Err(OverlayError::InvalidRange {
                field: "handle_radius",
                ..
            })
        ));
        assert_eq!(shapes.handle_radius(), 4.5);
        shapes.try_set_handle_radius(8.0).unwrap();
        assert_eq!(shapes.handle_radius(), 8.0);
        let fill = Color::from_rgb_hex(0x010203);
        let border = Color::from_rgb_hex(0x040506);
        shapes.set_handle_colors(Some(fill), Some(border));
        assert_eq!(shapes.handle_fill_color(), Some(fill));
        assert_eq!(shapes.handle_border_color(), Some(border));

        // ShapeStyle extensions validate atomically.
        let bad_font = ShapeStyle::default().with_label_font_size(0.0);
        assert!(matches!(
            bad_font.validate(),
            Err(OverlayError::InvalidPositiveValue {
                field: "shape.label_font_size",
                ..
            })
        ));
        let huge_font = ShapeStyle::default().with_label_font_size(70.0);
        assert!(matches!(
            huge_font.validate(),
            Err(OverlayError::InvalidRange {
                field: "shape.label_font_size",
                ..
            })
        ));
        let good_style = ShapeStyle::default()
            .with_label_font_size(14.0)
            .with_label_color(Color::from_rgb_hex(0xf8fafc))
            .with_fill_alpha(80);
        assert!(good_style.validate().is_ok());

        // New shape validation.
        assert!(matches!(
            shapes.try_add(ShapeEntity::new(ShapeKind::long_position(
                ShapeAnchor::new(0, f64::NAN),
                ShapeAnchor::new(0, 95.0),
                ShapeAnchor::new(10, 110.0),
            ))),
            Err(OverlayError::InvalidFiniteValue {
                field: "risk_reward.entry.price",
                ..
            })
        ));
        assert!(matches!(
            shapes.try_add(ShapeEntity::new(ShapeKind::Arrow {
                start: ShapeAnchor::new(0, 100.0),
                end: ShapeAnchor::new(10, 110.0),
                head_length: 0.0,
            })),
            Err(OverlayError::InvalidPositiveValue {
                field: "arrow.head_length",
                ..
            })
        ));
        assert!(matches!(
            shapes.try_add(ShapeEntity::new(ShapeKind::polyline(vec![
                ShapeAnchor::new(0, 100.0),
            ]))),
            Err(OverlayError::InvalidCount {
                field: "polyline.points",
                value: 1,
                min: 2,
                ..
            })
        ));
        // ShapesPrimitive::try_add rejects invalid ShapeStyle::label_font_size atomically.
        assert!(matches!(
            shapes.try_add(
                ShapeEntity::new(ShapeKind::HorizontalLine { price: 100.0 })
                    .with_style(ShapeStyle::default().with_label_font_size(0.0))
            ),
            Err(OverlayError::InvalidPositiveValue {
                field: "shape.label_font_size",
                ..
            })
        ));
        assert!(matches!(
            shapes.try_add(
                ShapeEntity::new(ShapeKind::HorizontalLine { price: 100.0 })
                    .with_style(ShapeStyle::default().with_label_font_size(99.0))
            ),
            Err(OverlayError::InvalidRange {
                field: "shape.label_font_size",
                ..
            })
        ));
        assert!(shapes.is_empty());
    }

    #[test]
    fn snap_anchor_to_store_handles_empty_nan_exact_midpoint_and_edges() {
        let mut store = BarStore::new();
        let raw = ShapeAnchor::new(1_050, 102.0);
        assert_eq!(snap_anchor_to_store(raw, &store), raw);

        let b0 = Bar::new(1_000, 100.0, 105.0, 98.0, 104.0, 10.0).unwrap();
        let b1 = Bar::new(2_000, 110.0, 120.0, 108.0, 118.0, 10.0).unwrap();
        store.try_replace_all(&[b0, b1]).unwrap();

        // Non-finite price returns unchanged.
        let nan_anchor = ShapeAnchor::new(1_000, f64::NAN);
        let snapped_nan = snap_anchor_to_store(nan_anchor, &store);
        assert_eq!(snapped_nan.timestamp, 1_000);
        assert!(snapped_nan.price.is_nan());

        // Exact timestamp picks nearest OHLC (104.0 close is closest to 103.6).
        assert_eq!(
            snap_anchor_to_store(ShapeAnchor::new(1_000, 103.6), &store),
            ShapeAnchor::new(1_000, 104.0)
        );
        // Before first clamps to b0 and picks low (98.0).
        assert_eq!(
            snap_anchor_to_store(ShapeAnchor::new(0, 90.0), &store),
            ShapeAnchor::new(1_000, 98.0)
        );
        // After last clamps to b1 and picks high (120.0).
        assert_eq!(
            snap_anchor_to_store(ShapeAnchor::new(9_000, 150.0), &store),
            ShapeAnchor::new(2_000, 120.0)
        );
        // Exact midpoint (1_500) picks left bar b0 deterministically.
        assert_eq!(
            snap_anchor_to_store(ShapeAnchor::new(1_500, 100.2), &store),
            ShapeAnchor::new(1_000, 100.0)
        );
        // Closer to b1 (1_600) picks b1 open (110.0).
        assert_eq!(
            snap_anchor_to_store(ShapeAnchor::new(1_600, 109.7), &store),
            ShapeAnchor::new(2_000, 110.0)
        );
        // ±Inf returns unchanged.
        assert_eq!(
            snap_anchor_to_store(ShapeAnchor::new(1_000, f64::INFINITY), &store),
            ShapeAnchor::new(1_000, f64::INFINITY)
        );
        assert_eq!(
            snap_anchor_to_store(ShapeAnchor::new(1_000, f64::NEG_INFINITY), &store),
            ShapeAnchor::new(1_000, f64::NEG_INFINITY)
        );
        // OHLC tie prefers earliest candidate in [open, high, low, close].
        let tie_bar = Bar::new(5_000, 100.0, 110.0, 90.0, 105.0, 1.0).unwrap();
        let mut single = BarStore::new();
        single.try_replace_all(&[tie_bar]).unwrap();
        // Single bar snaps out-of-range timestamp to 5_000, and price 105.0 equidistant from 100/110 picks 105.0 (close).
        assert_eq!(
            snap_anchor_to_store(ShapeAnchor::new(0, 102.5), &single),
            ShapeAnchor::new(5_000, 100.0) // equidistant between open=100 and close=105 -> open wins
        );
        assert_eq!(
            snap_anchor_to_store(ShapeAnchor::new(9_999, 107.5), &single),
            ShapeAnchor::new(5_000, 110.0) // equidistant between high=110 and close=105 -> high wins
        );
    }

    #[gpui_kit::test]
    fn shapes_new_tools_magnet_undo_redo_and_shortcuts_end_to_end(cx: &mut TestAppContext) {
        let bars = sample_bars();
        let mut store = BarStore::new();
        store.try_replace_all(&bars).unwrap();
        let store = Rc::new(store);

        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).unwrap(),
        ));
        shapes.borrow_mut().set_show_axis_labels(true);
        shapes.borrow_mut().try_set_handle_radius(9.0).unwrap();
        shapes.borrow_mut().set_handle_colors(
            Some(Color::from_rgb_hex(0x001122)),
            Some(Color::from_rgb_hex(0xffaa00)),
        );
        let helper = Rc::new(RefCell::new(ShapesInteractionHelper::new()));

        let s_ptr = shapes.clone();
        let h_ptr = helper.clone();
        let bs_ptr = store.clone();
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
                    h_ptr
                        .borrow_mut()
                        .handle_pointer_event_with_store(ev, &mut s, &bs_ptr)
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

            // Focus chart.
            window.pointer_down(point(px(200.0), px(200.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(200.0), px(200.0)), MouseButton::Left, cx);

            // 1. Place LongPosition with 2 clicks and verify symmetric 1:2 default SL.
            {
                let mut s = shapes.borrow_mut();
                helper
                    .borrow_mut()
                    .set_tool(DrawingTool::LongPosition, &mut s);
            }
            window.pointer_down(point(px(200.0), px(300.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(200.0), px(300.0)), MouseButton::Left, cx);
            window.pointer_move(point(px(360.0), px(180.0)), None, cx);
            window.pointer_down(point(px(360.0), px(180.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(360.0), px(180.0)), MouseButton::Left, cx);
            window.render_frame(cx);
            let long_id = shapes.borrow().selected().unwrap();
            let ShapeKind::RiskReward {
                entry,
                stop_loss,
                take_profit,
                is_long,
                ..
            } = shapes.borrow().get(long_id).unwrap().kind.clone()
            else {
                panic!("expected LongPosition RiskReward");
            };
            assert!(is_long);
            let expected_sl = entry.price - (take_profit.price - entry.price) * 0.5;
            assert!((stop_loss.price - expected_sl).abs() < 1e-9);

            // 2. Place ShortPosition with 2 clicks.
            {
                let mut s = shapes.borrow_mut();
                helper
                    .borrow_mut()
                    .set_tool(DrawingTool::ShortPosition, &mut s);
            }
            window.pointer_down(point(px(220.0), px(200.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(220.0), px(200.0)), MouseButton::Left, cx);
            window.pointer_down(point(px(340.0), px(320.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(340.0), px(320.0)), MouseButton::Left, cx);
            window.render_frame(cx);
            let short_id = shapes.borrow().selected().unwrap();
            assert!(matches!(
                shapes.borrow().get(short_id).unwrap().kind,
                ShapeKind::RiskReward { is_long: false, .. }
            ));

            // 3. Place Arrow with Magnet enabled -> anchors must snap exactly onto store bar OHLC.
            helper.borrow_mut().set_magnet_enabled(true);
            assert!(helper.borrow().is_magnet_enabled());
            {
                let mut s = shapes.borrow_mut();
                helper.borrow_mut().set_tool(DrawingTool::Arrow, &mut s);
            }
            window.pointer_down(point(px(260.0), px(250.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(260.0), px(250.0)), MouseButton::Left, cx);
            window.pointer_down(point(px(400.0), px(190.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(400.0), px(190.0)), MouseButton::Left, cx);
            window.render_frame(cx);
            let arrow_id = shapes.borrow().selected().unwrap();
            let ShapeKind::Arrow { start, end, .. } =
                shapes.borrow().get(arrow_id).unwrap().kind.clone()
            else {
                panic!("expected Arrow");
            };
            assert_eq!(snap_anchor_to_store(start, &store), start);
            assert_eq!(snap_anchor_to_store(end, &store), end);
            helper.borrow_mut().set_magnet_enabled(false);

            // 4. Multi-click Polyline committed via Enter (3 vertices).
            {
                let mut s = shapes.borrow_mut();
                helper.borrow_mut().set_tool(DrawingTool::Polyline, &mut s);
            }
            window.pointer_down(point(px(140.0), px(300.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(140.0), px(300.0)), MouseButton::Left, cx);
            window.pointer_down(point(px(240.0), px(210.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(240.0), px(210.0)), MouseButton::Left, cx);
            window.pointer_down(point(px(340.0), px(260.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(340.0), px(260.0)), MouseButton::Left, cx);
            assert!(helper.borrow().is_placing());
            let enter_handled = helper.borrow_mut().handle_key_down(
                &key_event("enter", false, false, false),
                &mut shapes.borrow_mut(),
            );
            assert!(enter_handled);
            assert!(!helper.borrow().is_placing());
            let poly_id = shapes.borrow().selected().unwrap();
            let poly_len = {
                let s = shapes.borrow();
                let ShapeKind::Polyline { points, .. } = &s.get(poly_id).unwrap().kind else {
                    panic!("expected Polyline");
                };
                points.len()
            };
            assert_eq!(poly_len, 3);

            // 5. Polyline draft cancelled with Esc must NOT push an undo entry.
            {
                let mut s = shapes.borrow_mut();
                helper.borrow_mut().set_tool(DrawingTool::Polyline, &mut s);
            }
            window.pointer_down(point(px(180.0), px(240.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(180.0), px(240.0)), MouseButton::Left, cx);
            window.key_down("escape", false, cx);
            assert_eq!(shapes.borrow().len(), 4);

            // 6. Undo / Redo preserves exact ShapeId across Add and Remove.
            assert!(helper.borrow().can_undo());
            assert!(!helper.borrow().can_redo());
            // Cmd+Z removes poly_id.
            assert!(helper.borrow_mut().handle_key_down(
                &key_event("z", false, true, false),
                &mut shapes.borrow_mut()
            ));
            assert!(shapes.borrow().get(poly_id).is_none());
            assert_eq!(shapes.borrow().len(), 3);
            // Cmd+Shift+Z restores poly_id verbatim.
            assert!(
                helper
                    .borrow_mut()
                    .handle_key_down(&key_event("z", false, true, true), &mut shapes.borrow_mut())
            );
            assert!(shapes.borrow().get(poly_id).is_some());
            assert_eq!(shapes.borrow().len(), 4);
            // Ctrl+Z then Ctrl+Y also undo/redo cleanly.
            assert!(helper.borrow_mut().handle_key_down(
                &key_event("Z", true, false, false),
                &mut shapes.borrow_mut()
            ));
            assert!(shapes.borrow().get(poly_id).is_none());
            assert!(helper.borrow_mut().handle_key_down(
                &key_event("y", true, false, false),
                &mut shapes.borrow_mut()
            ));
            assert!(shapes.borrow().get(poly_id).is_some());

            // Delete selected poly_id -> undo restores exact id.
            shapes.borrow_mut().set_selected(Some(poly_id));
            window.key_down("delete", false, cx);
            assert!(shapes.borrow().get(poly_id).is_none());
            assert!(helper.borrow_mut().undo(&mut shapes.borrow_mut()));
            assert!(shapes.borrow().get(poly_id).is_some());

            // 7. Edge-case shapes (zero-risk RiskReward + zero-length Arrow) render cleanly.
            let zero_rr = shapes
                .borrow_mut()
                .try_add(ShapeEntity::new(ShapeKind::long_position(
                    ShapeAnchor::new(bars[10].timestamp, 110.0),
                    ShapeAnchor::new(bars[10].timestamp, 110.0),
                    ShapeAnchor::new(bars[20].timestamp, 120.0),
                )))
                .unwrap();
            let zero_arrow = shapes
                .borrow_mut()
                .try_add(ShapeEntity::new(ShapeKind::arrow(
                    ShapeAnchor::new(bars[15].timestamp, 112.0),
                    ShapeAnchor::new(bars[15].timestamp, 112.0),
                )))
                .unwrap();
            shapes.borrow_mut().set_selected(Some(zero_rr));
            chart.update(cx, |c, cx| {
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            assert!(shapes.borrow().get(zero_arrow).is_some());
            let _ = ShapeHit::Body(zero_rr);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn shapes_undo_history_is_bounded_and_clears_redo_on_new_edit(cx: &mut TestAppContext) {
        let bars = sample_bars();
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
        let window = cx.open_window(size(px(700.0), px(420.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);
            helper.borrow_mut().set_stay_in_drawing_mode(true);
            {
                let mut s = shapes.borrow_mut();
                helper
                    .borrow_mut()
                    .set_tool(DrawingTool::HorizontalLine, &mut s);
            }
            for i in 0..105 {
                let y = 60.0 + (i % 40) as f32 * 6.0;
                window.pointer_down(point(px(260.0), px(y)), MouseButton::Left, cx);
                window.pointer_up(point(px(260.0), px(y)), MouseButton::Left, cx);
            }
            assert_eq!(shapes.borrow().len(), 105);

            // Bounded at 100 undo entries.
            let mut undone = 0usize;
            while helper.borrow_mut().undo(&mut shapes.borrow_mut()) {
                undone += 1;
            }
            assert_eq!(undone, 100);
            assert_eq!(shapes.borrow().len(), 5);
            assert!(helper.borrow().can_redo());

            // New edit clears redo stack.
            window.pointer_down(point(px(260.0), px(150.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(260.0), px(150.0)), MouseButton::Left, cx);
            assert!(!helper.borrow().can_redo());

            helper.borrow_mut().clear_history();
            assert!(!helper.borrow().can_undo());
            assert!(!helper.borrow().can_redo());

            // Drag + Esc rollback must NOT push an undo command.
            let h_id = shapes
                .borrow_mut()
                .try_add_selected(ShapeEntity::new(ShapeKind::HorizontalLine { price: 115.0 }))
                .unwrap();
            {
                let mut s = shapes.borrow_mut();
                helper.borrow_mut().set_tool(DrawingTool::Select, &mut s);
            }
            chart.update(cx, |c, cx| {
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            let mut grabbed_y = None;
            for step in 0..45 {
                let y = 30.0 + step as f32 * 8.0;
                window.pointer_down(point(px(300.0), px(y)), MouseButton::Left, cx);
                if helper.borrow().is_dragging() && shapes.borrow().selected() == Some(h_id) {
                    grabbed_y = Some(y);
                    break;
                }
                window.pointer_up(point(px(300.0), px(y)), MouseButton::Left, cx);
                shapes.borrow_mut().set_selected(Some(h_id));
            }
            let y = grabbed_y.expect("grab HorizontalLine");
            window.pointer_move(point(px(300.0), px(y - 50.0)), Some(MouseButton::Left), cx);
            assert!(helper.borrow_mut().cancel_active(&mut shapes.borrow_mut()));
            assert!(!helper.borrow().can_undo());

            // Actual drag release DOES record Modify; undo restores original price.
            window.pointer_down(point(px(300.0), px(y)), MouseButton::Left, cx);
            window.pointer_move(point(px(300.0), px(y - 40.0)), Some(MouseButton::Left), cx);
            window.pointer_up(point(px(300.0), px(y - 40.0)), MouseButton::Left, cx);
            assert!(helper.borrow().can_undo());
            assert_ne!(
                shapes.borrow().get(h_id).unwrap().kind,
                ShapeKind::HorizontalLine { price: 115.0 }
            );
            assert!(helper.borrow_mut().undo(&mut shapes.borrow_mut()));
            assert_eq!(
                shapes.borrow().get(h_id).unwrap().kind,
                ShapeKind::HorizontalLine { price: 115.0 }
            );
            assert!(helper.borrow_mut().redo(&mut shapes.borrow_mut()));
            assert_ne!(
                shapes.borrow().get(h_id).unwrap().kind,
                ShapeKind::HorizontalLine { price: 115.0 }
            );
            // handle_key_down undo/redo of Modify (Alt modifier must be ignored).
            assert!(!helper.borrow_mut().handle_key_down(
                &KeyDownEvent {
                    keystroke: Keystroke {
                        modifiers: Modifiers {
                            control: true,
                            alt: true,
                            ..Default::default()
                        },
                        key: "z".to_owned(),
                        key_char: None,
                    },
                    is_held: false,
                    prefer_character_input: false,
                },
                &mut shapes.borrow_mut()
            ));
            assert!(helper.borrow_mut().handle_key_down(
                &key_event("z", false, true, false),
                &mut shapes.borrow_mut()
            ));
            assert_eq!(
                shapes.borrow().get(h_id).unwrap().kind,
                ShapeKind::HorizontalLine { price: 115.0 }
            );
            assert!(
                helper
                    .borrow_mut()
                    .handle_key_down(&key_event("z", false, true, true), &mut shapes.borrow_mut())
            );
            assert_ne!(
                shapes.borrow().get(h_id).unwrap().kind,
                ShapeKind::HorizontalLine { price: 115.0 }
            );
            let _ = PointerEventKind::Up;
            let _ = PointerAction::Consume;
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn polyline_double_click_short_cancel_mid_draft_guard_switch_and_closed_hit(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::test::ClickOptions;
        use gpui_klinechart::core::ValueScaleMode;

        let bars = sample_bars();
        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).unwrap(),
        ));
        let helper = Rc::new(RefCell::new(ShapesInteractionHelper::new()));
        let seen_hits: Rc<RefCell<Vec<ShapeHit>>> = Rc::new(RefCell::new(Vec::new()));
        let s_ptr = shapes.clone();
        let h_ptr = helper.clone();
        let hits_cb = seen_hits.clone();

        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.08, cx).unwrap();
                chart
                    .try_add_primitive(Box::new(shapes.clone()), cx)
                    .unwrap();
                chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                    if let Some((_, ref hit)) = ev.hit
                        && let Some(sh) = ShapeHit::parse(hit)
                    {
                        hits_cb.borrow_mut().push(sh);
                    }
                    let mut s = s_ptr.borrow_mut();
                    h_ptr.borrow_mut().handle_pointer_event(ev, &mut s)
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

            // 1. Seed a polyline draft, verify direct undo()/redo() return false while placing.
            {
                let mut s = shapes.borrow_mut();
                helper
                    .borrow_mut()
                    .set_tool(DrawingTool::HorizontalLine, &mut s);
            }
            window.pointer_down(point(px(200.0), px(200.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(200.0), px(200.0)), MouseButton::Left, cx);
            assert!(helper.borrow().can_undo());

            {
                let mut s = shapes.borrow_mut();
                helper.borrow_mut().set_tool(DrawingTool::Polyline, &mut s);
            }
            window.pointer_down(point(px(150.0), px(260.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(150.0), px(260.0)), MouseButton::Left, cx);
            assert!(helper.borrow().is_placing());
            assert!(!helper.borrow_mut().undo(&mut shapes.borrow_mut()));
            assert!(!helper.borrow_mut().redo(&mut shapes.borrow_mut()));

            // 2. Enter with only 1 vertex cancels cleanly without leaving draft or undo entry.
            let len_before = shapes.borrow().len();
            assert!(helper.borrow_mut().handle_key_down(
                &key_event("enter", false, false, false),
                &mut shapes.borrow_mut()
            ));
            assert!(!helper.borrow().is_placing());
            assert_eq!(shapes.borrow().len(), len_before - 1);

            // 3. Mid-draft set_tool removes draft cleanly.
            {
                let mut s = shapes.borrow_mut();
                helper.borrow_mut().set_tool(DrawingTool::Polyline, &mut s);
            }
            window.pointer_down(point(px(160.0), px(260.0)), MouseButton::Left, cx);
            window.pointer_up(point(px(160.0), px(260.0)), MouseButton::Left, cx);
            assert_eq!(shapes.borrow().len(), len_before);
            {
                let mut s = shapes.borrow_mut();
                helper.borrow_mut().set_tool(DrawingTool::Select, &mut s);
            }
            assert!(!helper.borrow().is_placing());
            assert_eq!(shapes.borrow().len(), len_before - 1);

            // 4. Double-clicking the second vertex commits a 2-vertex Polyline end-to-end.
            {
                let mut s = shapes.borrow_mut();
                helper.borrow_mut().set_tool(DrawingTool::Polyline, &mut s);
            }
            window.click_with_options(
                "shapes-v2-host",
                ClickOptions::new()
                    .with_offset(point(px(160.0), px(260.0)))
                    .with_count(1),
                cx,
            );
            window.click_with_options(
                "shapes-v2-host",
                ClickOptions::new()
                    .with_offset(point(px(280.0), px(180.0)))
                    .with_count(1),
                cx,
            );
            window.click_with_options(
                "shapes-v2-host",
                ClickOptions::new()
                    .with_offset(point(px(280.0), px(180.0)))
                    .with_count(2),
                cx,
            );
            assert!(!helper.borrow().is_placing());
            let dbl_id = shapes.borrow().selected().unwrap();
            let dbl_len = {
                let s = shapes.borrow();
                let ShapeKind::Polyline { points, .. } = &s.get(dbl_id).unwrap().kind else {
                    panic!("expected Polyline");
                };
                points.len()
            };
            assert_eq!(dbl_len, 2);

            // 5. Closed polyline hits on its closing segment.
            shapes.borrow_mut().clear();
            let closed_id = shapes
                .borrow_mut()
                .try_add(ShapeEntity::new(ShapeKind::Polyline {
                    points: vec![
                        ShapeAnchor::new(bars[10].timestamp, bars[10].low),
                        ShapeAnchor::new(bars[10].timestamp, bars[30].high),
                        ShapeAnchor::new(bars[35].timestamp, bars[30].high),
                    ],
                    closed: true,
                }))
                .unwrap();
            chart.update(cx, |c, cx| {
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            seen_hits.borrow_mut().clear();
            for y in (40..440).step_by(6) {
                for x in (40..720).step_by(24) {
                    window.pointer_move(point(px(x as f32), px(y as f32)), None, cx);
                }
            }
            assert!(seen_hits.borrow().contains(&ShapeHit::Body(closed_id)));

            // 7. On Logarithmic scale, skipping unprojectable non-positive anchor 0 keeps handle index 1 intact.
            shapes.borrow_mut().clear();
            let log_id = shapes
                .borrow_mut()
                .try_add_selected(ShapeEntity::new(ShapeKind::TrendLine {
                    start: ShapeAnchor::new(bars[10].timestamp, -5.0),
                    end: ShapeAnchor::new(bars[30].timestamp, bars[30].close),
                    extend_left: false,
                    extend_right: false,
                    show_stats: false,
                }))
                .unwrap();
            chart.update(cx, |c, cx| {
                c.try_set_pane_scale_mode(&PaneId::Main, ValueScaleMode::Logarithmic, cx)
                    .unwrap();
                c.invalidate_primitives(cx);
            });
            window.render_frame(cx);
            seen_hits.borrow_mut().clear();
            for y in (20..440).step_by(4) {
                for x in (20..760).step_by(4) {
                    window.pointer_move(point(px(x as f32), px(y as f32)), None, cx);
                }
            }
            assert!(seen_hits.borrow().contains(&ShapeHit::Handle {
                shape_id: log_id,
                index: 1,
            }));
            assert!(!seen_hits.borrow().contains(&ShapeHit::Handle {
                shape_id: log_id,
                index: 0,
            }));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn cmd_magnet_snaps_both_anchors_while_shift_locks_lines_only(cx: &mut TestAppContext) {
        let bars = (0..30)
            .map(|i| {
                let close = 100.0 + i as f64 * 0.8;
                Bar::new(
                    1_000_000 + i * 60_000,
                    close - 0.5,
                    close + 2.0,
                    close - 2.0,
                    close,
                    1_000.0,
                )
                .unwrap()
            })
            .collect::<Vec<_>>();
        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).unwrap(),
        ));
        let helper = Rc::new(RefCell::new(ShapesInteractionHelper::new()));
        let chart = cx.new(|_| KLineChart::new());
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.08, cx).unwrap();
            chart
                .try_add_primitive(Box::new(shapes.clone()), cx)
                .unwrap();
            let s_cb = shapes.clone();
            let h_cb = helper.clone();
            chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                let mut s = s_cb.borrow_mut();
                h_cb.borrow_mut().handle_pointer_event(ev, &mut s)
            })));
        });

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(800.0), px(500.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);
            let (p1, p2) = {
                let c = chart.read(cx);
                let x1 = c.time_to_x(bars[10].timestamp).unwrap();
                let y1 = c.value_to_y(&PaneId::Main, bars[10].high - 0.35).unwrap();
                let x2 = c.time_to_x(bars[20].timestamp).unwrap();
                let y2 = c.value_to_y(&PaneId::Main, bars[20].low + 0.35).unwrap();
                (
                    point(px(x1 as f32), px(y1 as f32)),
                    point(px(x2 as f32), px(y2 as f32)),
                )
            };

            // 1. Platform secondary modifier (Cmd on macOS, Ctrl on Windows/Linux)
            //    engages temporary magnet snapping for BOTH anchors of TrendLine
            //    without forcing horizontal/vertical axis lock. The non-secondary
            //    modifier must NOT engage temporary magnet.
            let (non_secondary, secondary) = {
                let non_sec = if cx.platform_info().is_mac() {
                    Modifiers::control()
                } else {
                    Modifiers::super_key()
                };
                (non_sec, Modifiers::secondary_key(cx))
            };
            helper
                .borrow_mut()
                .set_tool(DrawingTool::TrendLine, &mut shapes.borrow_mut());
            window.pointer_move(p1, None, cx);
            window.change_modifiers(non_secondary, cx);
            window.render_frame(cx);
            assert!(!chart.read(cx).temporary_magnet_active());

            window.change_modifiers(secondary, cx);
            window.pointer_move(p1, None, cx);
            assert!(chart.read(cx).temporary_magnet_active());
            window.pointer_down(p1, MouseButton::Left, cx);
            window.pointer_up(p1, MouseButton::Left, cx);
            window.pointer_move(p2, None, cx);
            window.pointer_down(p2, MouseButton::Left, cx);
            window.pointer_up(p2, MouseButton::Left, cx);
            window.change_modifiers(Modifiers::default(), cx);
            assert_eq!(shapes.borrow().len(), 1);
            let first_kind = {
                let s = shapes.borrow();
                let id = s.ids()[0];
                s.get(id).unwrap().kind.clone()
            };
            let ShapeKind::TrendLine { start, end, .. } = first_kind else {
                panic!("expected TrendLine");
            };
            assert_eq!(start.timestamp, bars[10].timestamp);
            assert!((start.price - bars[10].high).abs() < 1e-9);
            assert_eq!(end.timestamp, bars[20].timestamp);
            assert!((end.price - bars[20].low).abs() < 1e-9);
            assert!((end.price - start.price).abs() > 1.0);

            // 2. Shift snaps TrendLine second anchor to the nearest 45° screen-space angle.
            shapes.borrow_mut().clear();
            helper
                .borrow_mut()
                .set_tool(DrawingTool::TrendLine, &mut shapes.borrow_mut());
            window.pointer_move(p1, None, cx);
            window.pointer_down(p1, MouseButton::Left, cx);
            window.pointer_up(p1, MouseButton::Left, cx);
            window.change_modifiers(
                Modifiers {
                    shift: true,
                    ..Default::default()
                },
                cx,
            );
            window.pointer_move(p2, None, cx);
            window.pointer_down(p2, MouseButton::Left, cx);
            window.pointer_up(p2, MouseButton::Left, cx);
            window.change_modifiers(Modifiers::default(), cx);
            let second_kind = {
                let s = shapes.borrow();
                let id = s.ids()[0];
                s.get(id).unwrap().kind.clone()
            };
            let ShapeKind::TrendLine { start, end, .. } = second_kind else {
                panic!("expected TrendLine");
            };
            {
                let c = chart.read(cx);
                let sx0 = c.time_to_x(start.timestamp).unwrap();
                let sy0 = c.value_to_y(&PaneId::Main, start.price).unwrap();
                let sx1 = c.time_to_x(end.timestamp).unwrap();
                let sy1 = c.value_to_y(&PaneId::Main, end.price).unwrap();
                let angle_deg = (sy1 - sy0).atan2(sx1 - sx0).to_degrees().abs();
                let nearest_45 = (angle_deg / 45.0).round() * 45.0;
                assert!(
                    (angle_deg - nearest_45).abs() < 2.0,
                    "expected screen angle near a 45° multiple, got {angle_deg}° (dx={}, dy={})",
                    sx1 - sx0,
                    sy1 - sy0
                );
                // Ensure Shift actually changed the unconstrained endpoint (diagonal 45° or horizontal/vertical).
                let orig_dx = f32::from(p2.x) as f64 - f32::from(p1.x) as f64;
                let orig_dy = f32::from(p2.y) as f64 - f32::from(p1.y) as f64;
                let orig_angle = orig_dy.atan2(orig_dx).to_degrees().abs();
                assert!((orig_angle - angle_deg).abs() > 1.0);
            }

            // 3. Shift does NOT flatten Rect into a zero-height horizontal line.
            shapes.borrow_mut().clear();
            helper
                .borrow_mut()
                .set_tool(DrawingTool::Rect, &mut shapes.borrow_mut());
            window.pointer_move(p1, None, cx);
            window.pointer_down(p1, MouseButton::Left, cx);
            window.pointer_up(p1, MouseButton::Left, cx);
            window.change_modifiers(
                Modifiers {
                    shift: true,
                    ..Default::default()
                },
                cx,
            );
            window.pointer_move(p2, None, cx);
            window.pointer_down(p2, MouseButton::Left, cx);
            window.pointer_up(p2, MouseButton::Left, cx);
            window.change_modifiers(Modifiers::default(), cx);
            let third_kind = {
                let s = shapes.borrow();
                let id = s.ids()[0];
                s.get(id).unwrap().kind.clone()
            };
            let ShapeKind::Rect { start, end, .. } = third_kind else {
                panic!("expected Rect");
            };
            assert!((end.price - start.price).abs() > 1.0);
            assert_eq!(end.timestamp, bars[20].timestamp);
        })
        .unwrap();
    }
}

#[cfg(all(feature = "serde", feature = "legend", feature = "shapes"))]
mod serde_v2_tests {
    use gpui_klinechart::Color;
    use gpui_klinechart_overlays::{
        DrawingTool, LegendAnchor, LegendStyle, ShapeAnchor, ShapeEntity, ShapeKind, ShapeStyle,
    };

    #[test]
    fn legend_and_shapes_v2_round_trip_and_default_serde() {
        let style = LegendStyle::default()
            .with_anchor(LegendAnchor::BottomLeft)
            .with_font_size(12.5)
            .with_background_color(Color::from_rgb_hex(0x112233))
            .with_border_color(Color::from_rgb_hex(0x445566))
            .with_text_color(Color::from_rgb_hex(0xffffff))
            .with_muted_text_color(Color::from_rgb_hex(0x999999))
            .with_corner_radius(4.0)
            .with_padding_x(10.0)
            .with_padding_y(8.0);
        assert_eq!(
            serde_json::from_str::<LegendStyle>(&serde_json::to_string(&style).unwrap()).unwrap(),
            style
        );
        // Empty JSON object fills defaults cleanly.
        assert_eq!(
            serde_json::from_str::<LegendStyle>("{}").unwrap(),
            LegendStyle::default()
        );
        assert_eq!(
            serde_json::from_str::<ShapeStyle>("{}").unwrap(),
            ShapeStyle::default()
        );

        let shape_style = ShapeStyle::default()
            .with_label("Entry")
            .with_label_font_size(13.0)
            .with_label_color(Color::from_rgb_hex(0xf8fafc))
            .with_fill_alpha(64);
        for kind in [
            ShapeKind::long_position(
                ShapeAnchor::new(10, 100.0),
                ShapeAnchor::new(10, 95.0),
                ShapeAnchor::new(20, 110.0),
            ),
            ShapeKind::short_position(
                ShapeAnchor::new(10, 100.0),
                ShapeAnchor::new(10, 105.0),
                ShapeAnchor::new(20, 90.0),
            ),
            ShapeKind::arrow(ShapeAnchor::new(10, 100.0), ShapeAnchor::new(20, 115.0)),
            ShapeKind::Polyline {
                points: vec![
                    ShapeAnchor::new(10, 100.0),
                    ShapeAnchor::new(15, 105.0),
                    ShapeAnchor::new(20, 102.0),
                ],
                closed: true,
            },
            ShapeKind::polyline(vec![
                ShapeAnchor::new(10, 100.0),
                ShapeAnchor::new(15, 105.0),
                ShapeAnchor::new(20, 102.0),
            ]),
        ] {
            let entity = ShapeEntity::new(kind).with_style(shape_style.clone());
            assert_eq!(
                serde_json::from_str::<ShapeEntity>(&serde_json::to_string(&entity).unwrap())
                    .unwrap(),
                entity
            );
        }

        for tool in [
            DrawingTool::LongPosition,
            DrawingTool::ShortPosition,
            DrawingTool::Arrow,
            DrawingTool::Polyline,
        ] {
            assert_eq!(
                serde_json::from_str::<DrawingTool>(&serde_json::to_string(&tool).unwrap())
                    .unwrap(),
                tool
            );
        }
    }
}

use super::*;

#[test]
fn runtime_crosshair_snapshot_reports_pane_context() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..10).map(|i| bar(i, 100.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    runtime.fit_content();
    runtime.sync_panes();
    let rects = runtime.pane_layout().unwrap();
    let (plot_x, _, plot_w, _) = runtime.plot_area().unwrap();
    runtime.pointer.cursor_local = Some((plot_x + plot_w * 0.5, rects[0].top + 20.0));
    let (pane, timestamp, value) = runtime.crosshair_snapshot().unwrap();
    assert_eq!(pane, PaneId::Main);
    assert!(timestamp >= 0);
    assert!(value.is_finite());

    runtime
        .try_add_series(
            volume_series(&bars),
            PaneId::named("volume"),
            SeriesAppearance::ThemeHistogram {
                use_candle_colors: true,
                overrides: HistogramStyleOverrides::default(),
            },
        )
        .unwrap();
    runtime.refit_auto_panes();
    let rects = runtime.pane_layout().unwrap();
    runtime.pointer.cursor_local =
        Some((plot_x + plot_w * 0.5, rects[1].top + rects[1].height * 0.5));
    let (pane, _, value) = runtime.crosshair_snapshot().unwrap();
    assert_eq!(pane, PaneId::named("volume"));
    assert!(value.is_finite());
}

#[test]
fn runtime_primitives_bind_pane_slots_and_validate_atomically() {
    use crate::pane::PaneId;
    use crate::primitive::{Primitive, PrimitivePaintContext, PrimitiveScope};
    use crate::style::{LineStyle, SeriesStyle};
    use gpui_kit::{App, Window};
    use gpui_klinechart_core::ValueSeries;

    struct NoopPrimitive {
        scope: PrimitiveScope,
    }
    impl Primitive for NoopPrimitive {
        fn scope(&self) -> PrimitiveScope {
            self.scope.clone()
        }
        fn paint_plot(
            &self,
            _ctx: &PrimitivePaintContext<'_>,
            _window: &mut Window,
            _cx: &mut App,
        ) {
        }
    }

    let mut runtime = ChartRuntime::new();

    // Empty pane id is rejected atomically.
    assert_eq!(
        runtime.try_add_primitive(Box::new(NoopPrimitive {
            scope: PrimitiveScope::Pane(PaneId::named("   ")),
        })),
        Err(ChartError::InvalidPaneId)
    );
    assert_eq!(runtime.primitive_count(), 0);

    // Mounting onto a subpane that does not exist yet leaves pane_slot = None
    // without creating a ghost subpane; once a series creates that subpane,
    // sync_panes binds pane_slot automatically.
    let prim_id = runtime
        .try_add_primitive(Box::new(NoopPrimitive {
            scope: PrimitiveScope::Pane(PaneId::named("osc")),
        }))
        .unwrap();
    assert_eq!((runtime.pane_count() - 1), 0);
    assert_eq!(runtime.primitives[0].pane_slot, None);

    let mut osc = ValueSeries::new();
    osc.try_replace_all(&[(100, Some(50.0))]).unwrap();
    let series_id = runtime
        .try_add_series(
            osc,
            PaneId::named("osc"),
            SeriesStyle::Line(LineStyle::default()),
        )
        .unwrap();
    assert_eq!(runtime.primitives[0].pane_slot, Some(1));

    // Removing the series clears the subpane and unbinds overlay slots cleanly.
    runtime.try_remove_series(series_id).unwrap();
    assert_eq!(runtime.primitives[0].pane_slot, None);

    runtime.try_remove_primitive(prim_id).unwrap();
    assert_eq!(
        runtime.try_remove_primitive(prim_id),
        Err(ChartError::PrimitiveNotFound {
            primitive_id: prim_id,
        })
    );
    assert!(!runtime.clear_primitives());
}

#[test]
fn primitive_v2_hit_test_mirrors_11_stage_draw_order_and_autoscale() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use crate::pane::PaneId;
    use crate::primitive::{
        Primitive, PrimitiveHit, PrimitiveHitPass, PrimitiveLayer, PrimitivePaintContext,
        PrimitiveScope,
    };
    use gpui_kit::{App, Bounds, Pixels, Point, Window, point, px, size};

    struct TestPrim {
        name: &'static str,
        scope: PrimitiveScope,
        layer: PrimitiveLayer,
        auto_bounds: Option<(f64, f64)>,
        accept_plot: bool,
        accept_price_axis: bool,
        accept_time_axis: bool,
    }

    impl Primitive for TestPrim {
        fn scope(&self) -> PrimitiveScope {
            self.scope.clone()
        }

        fn layer(&self) -> PrimitiveLayer {
            self.layer
        }

        fn autoscale_info(
            &self,
            _model: &ChartModel,
            _visible_range: std::ops::Range<usize>,
        ) -> Option<(f64, f64)> {
            self.auto_bounds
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
            _pt: Point<Pixels>,
            pass: PrimitiveHitPass,
            ctx: &PrimitivePaintContext<'_>,
        ) -> Option<PrimitiveHit> {
            // Verify FullStack never receives PriceAxis pass and pane() matches scope.
            match &self.scope {
                PrimitiveScope::FullStack => {
                    assert!(ctx.pane().is_none());
                    assert_ne!(pass, PrimitiveHitPass::ValueAxis);
                }
                PrimitiveScope::Pane(expected) => {
                    assert_eq!(ctx.pane(), Some(expected));
                }
            }
            let matched = match pass {
                PrimitiveHitPass::Plot => self.accept_plot,
                PrimitiveHitPass::ValueAxis => self.accept_price_axis,
                PrimitiveHitPass::LeftValueAxis => false,
                PrimitiveHitPass::TimeAxis => self.accept_time_axis,
            };
            matched.then(|| PrimitiveHit::new(self.name, Some(CursorStyle::PointingHand)))
        }
    }

    let mut runtime = ChartRuntime::new();
    let bars: Vec<Bar> = (0..20).map(|i| bar(i * 60, 100.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.05).unwrap();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));

    // Register primitives across layers & scopes.
    let _p_behind_grid = runtime
        .try_add_primitive(Box::new(TestPrim {
            name: "pane-behind-grid",
            scope: PrimitiveScope::Pane(PaneId::Main),
            layer: PrimitiveLayer::BehindGrid,
            auto_bounds: None,
            accept_plot: true,
            accept_price_axis: true,
            accept_time_axis: false,
        }))
        .unwrap();
    let p_above_pane = runtime
        .try_add_primitive(Box::new(TestPrim {
            name: "pane-above",
            scope: PrimitiveScope::Pane(PaneId::Main),
            layer: PrimitiveLayer::AboveSeries,
            auto_bounds: None,
            accept_plot: true,
            accept_price_axis: true,
            accept_time_axis: true,
        }))
        .unwrap();
    let p_behind_series_later = runtime
        .try_add_primitive(Box::new(TestPrim {
            name: "pane-behind-later",
            scope: PrimitiveScope::Pane(PaneId::Main),
            layer: PrimitiveLayer::BehindSeries,
            auto_bounds: None,
            accept_plot: true,
            accept_price_axis: true,
            accept_time_axis: false,
        }))
        .unwrap();
    let p_full_above = runtime
        .try_add_primitive(Box::new(TestPrim {
            name: "full-above",
            scope: PrimitiveScope::FullStack,
            layer: PrimitiveLayer::AboveSeries,
            auto_bounds: Some((1.0, 9999.0)), // FullStack must be ignored by autoscale
            accept_plot: true,
            accept_price_axis: true, // must never be invoked on PriceAxis!
            accept_time_axis: true,
        }))
        .unwrap();

    // FullStack autoscale_info must have been ignored.
    assert!(runtime.panes[0].scale.max() < 500.0);

    // 1. Plot pass: Stage 6 reverse hits FullStack AboveSeries first.
    let plot_pt = point(px(200.0), px(200.0));
    let (hit_id, hit) = runtime.hit_test_primitives(plot_pt).unwrap();
    assert_eq!(hit_id, p_full_above);
    assert_eq!(hit.part_id.as_ref(), "full-above");

    // 2. PriceAxis pass: Stage 7 reverse hits last-registered Pane primitive
    //    regardless of PrimitiveLayer (and never invokes FullStack!).
    let axis_pt = point(px(770.0), px(200.0));
    let (hit_id, hit) = runtime.hit_test_primitives(axis_pt).unwrap();
    assert_eq!(hit_id, p_behind_series_later);
    assert_eq!(hit.part_id.as_ref(), "pane-behind-later");

    // 3. TimeAxis pass: Stage 10 reverse hits Pane before FullStack.
    let (_, plot_y, _, stack_h) = runtime.plot_area().unwrap();
    let time_pt = point(px(200.0), px((plot_y + stack_h + 10.0) as f32));
    let (hit_id, hit) = runtime.hit_test_primitives(time_pt).unwrap();
    assert_eq!(hit_id, p_above_pane);
    assert_eq!(hit.part_id.as_ref(), "pane-above");

    // 4. Autoscale via interior-mutable Rc<RefCell<T>> + invalidate_primitives.
    let target = Rc::new(RefCell::new(TestPrim {
        name: "tp-line",
        scope: PrimitiveScope::Pane(PaneId::Main),
        layer: PrimitiveLayer::AboveSeries,
        auto_bounds: Some((150.0, 150.0)),
        accept_plot: false,
        accept_price_axis: false,
        accept_time_axis: false,
    }));
    let tp_id = runtime.try_add_primitive(Box::new(target.clone())).unwrap();
    assert!(runtime.panes[0].scale.max() >= 150.0);

    target.borrow_mut().auto_bounds = Some((200.0, 200.0));
    assert!(runtime.invalidate_primitives());
    assert!(runtime.panes[0].scale.max() >= 200.0);

    runtime.try_remove_primitive(tp_id).unwrap();
    assert!(runtime.panes[0].scale.max() < 150.0);

    // 5. Stage 10 TimeAxis hit-test mirrors paint order: higher pane_slot
    //    paints on top even if registered earlier than a Main-pane primitive.
    let mut sub_runtime = ChartRuntime::new();
    sub_runtime.try_set_bars(&bars, 0.05).unwrap();
    sub_runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    sub_runtime
        .try_ensure_pane(PaneId::named("sub"), 0.3)
        .unwrap();
    let p_sub_first = sub_runtime
        .try_add_primitive(Box::new(TestPrim {
            name: "sub-taxis-first",
            scope: PrimitiveScope::Pane(PaneId::named("sub")),
            layer: PrimitiveLayer::AboveSeries,
            auto_bounds: None,
            accept_plot: false,
            accept_price_axis: false,
            accept_time_axis: true,
        }))
        .unwrap();
    let _p_main_second = sub_runtime
        .try_add_primitive(Box::new(TestPrim {
            name: "main-taxis-second",
            scope: PrimitiveScope::Pane(PaneId::Main),
            layer: PrimitiveLayer::AboveSeries,
            auto_bounds: None,
            accept_plot: false,
            accept_price_axis: false,
            accept_time_axis: true,
        }))
        .unwrap();
    let (_, sub_plot_y, _, sub_stack_h) = sub_runtime.plot_area().unwrap();
    let sub_time_pt = point(px(200.0), px((sub_plot_y + sub_stack_h + 10.0) as f32));
    let (hit_id, hit) = sub_runtime.hit_test_primitives(sub_time_pt).unwrap();
    assert_eq!(hit_id, p_sub_first);
    assert_eq!(hit.part_id.as_ref(), "sub-taxis-first");
}

#[test]
fn primitive_reversed_autoscale_bounds_normalize_both_endpoints() {
    use crate::style::LineStyle;
    use gpui_kit::{Bounds, point, px, size};

    struct ReversedBoundsPrimitive {
        scope: crate::primitive::PrimitiveScope,
    }
    impl crate::primitive::Primitive for ReversedBoundsPrimitive {
        fn scope(&self) -> crate::primitive::PrimitiveScope {
            self.scope.clone()
        }
        fn autoscale_info(
            &self,
            _model: &gpui_klinechart_core::ChartModel,
            _visible_range: std::ops::Range<usize>,
        ) -> Option<(f64, f64)> {
            Some((200.0, 50.0))
        }
        fn paint_plot(
            &self,
            _ctx: &crate::primitive::PrimitivePaintContext<'_>,
            _window: &mut gpui_kit::Window,
            _cx: &mut gpui_kit::App,
        ) {
        }
    }

    let bars: Vec<Bar> = (0..5).map(|i| bar(i * 60, 100.0 + i as f64)).collect();
    let mut runtime = ChartRuntime::new();
    runtime.try_set_bars(&bars, 0.0).unwrap();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(500.0)),
    ));
    runtime
        .try_add_primitive(Box::new(ReversedBoundsPrimitive {
            scope: crate::primitive::PrimitiveScope::Pane(PaneId::Main),
        }))
        .unwrap();
    let scale = &runtime.panes[0].scale;
    assert!(
        scale.min() <= 50.0 && scale.max() >= 200.0,
        "expected reversed bounds (200, 50) to expand main scale to include [50, 200], got ({}, {})",
        scale.min(),
        scale.max()
    );

    let mut sub = ValueSeries::new();
    sub.try_replace_all(&[
        (bars[0].timestamp, Some(100.0)),
        (bars[4].timestamp, Some(110.0)),
    ])
    .unwrap();
    runtime
        .try_add_series(
            sub,
            PaneId::named("p"),
            SeriesStyle::Line(LineStyle::default()),
        )
        .unwrap();
    runtime
        .try_add_primitive(Box::new(ReversedBoundsPrimitive {
            scope: crate::primitive::PrimitiveScope::Pane(PaneId::named("p")),
        }))
        .unwrap();
    let (sub_min, sub_max) = runtime.pane_scale_range(&PaneId::named("p")).unwrap();
    assert!(
        sub_min <= 50.0 && sub_max >= 200.0,
        "expected reversed bounds (200, 50) to expand subpane scale to include [50, 200], got ({sub_min}, {sub_max})"
    );
}

#[test]
fn runtime_reordering_named_pane_above_main_preserves_interaction_and_primitives() {
    use crate::primitive::{
        Primitive, PrimitiveHit, PrimitiveHitPass, PrimitiveLayer, PrimitivePaintContext,
        PrimitiveScope,
    };
    use gpui_kit::{App, Bounds, Pixels, Point, Window, point, px, size};

    struct SlotPrim {
        name: &'static str,
        scope: PrimitiveScope,
    }
    impl Primitive for SlotPrim {
        fn scope(&self) -> PrimitiveScope {
            self.scope.clone()
        }
        fn layer(&self) -> PrimitiveLayer {
            PrimitiveLayer::AboveSeries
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
            _pt: Point<Pixels>,
            pass: PrimitiveHitPass,
            ctx: &PrimitivePaintContext<'_>,
        ) -> Option<PrimitiveHit> {
            assert_eq!(
                ctx.pane(),
                match &self.scope {
                    PrimitiveScope::Pane(p) => Some(p),
                    PrimitiveScope::FullStack => None,
                }
            );
            (pass == PrimitiveHitPass::Plot).then(|| PrimitiveHit::new(self.name, None))
        }
    }

    let bars: Vec<Bar> = (0..20).map(|i| bar(i * 60, 100.0 + i as f64)).collect();
    let mut runtime = ChartRuntime::new();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let rsi = PaneId::named("rsi");
    let mut rsi_series = ValueSeries::new();
    let pts: Vec<(i64, Option<f64>)> = bars
        .iter()
        .enumerate()
        .map(|(i, b)| (b.timestamp, Some(30.0 + i as f64)))
        .collect();
    rsi_series.try_replace_all(&pts).unwrap();
    runtime
        .try_add_series(
            rsi_series,
            rsi.clone(),
            SeriesStyle::Line(crate::style::LineStyle::default()),
        )
        .unwrap();
    let main_prim = runtime
        .try_add_primitive(Box::new(SlotPrim {
            name: "main-hit",
            scope: PrimitiveScope::Pane(PaneId::Main),
        }))
        .unwrap();
    let rsi_prim = runtime
        .try_add_primitive(Box::new(SlotPrim {
            name: "rsi-hit",
            scope: PrimitiveScope::Pane(rsi.clone()),
        }))
        .unwrap();

    runtime.try_move_pane(&rsi, 0).unwrap();
    assert_eq!(runtime.pane_ids(), vec![rsi.clone(), PaneId::Main]);
    assert_eq!(runtime.main_pane_slot, 1);

    let rects = runtime.pane_rects_window().unwrap();
    assert_eq!(rects.len(), 2);
    assert_eq!(rects[0].0, rsi);
    assert_eq!(rects[1].0, PaneId::Main);
    assert!(rects[0].1.origin.y < rects[1].1.origin.y);

    // Crosshair resolves `rsi` at slot 0 and `Main` (with magnet snap) at slot 1.
    let (plot_x, _, plot_w, _) = runtime.plot_area().unwrap();
    let time_proj = runtime
        .model
        .time_scale()
        .projection(plot_x, plot_w, runtime.model.view_len())
        .unwrap();
    let sample_bar = bars[15];
    let sample_x = time_proj.bar_center_x(15).unwrap();
    let rsi_local_rect = runtime.pane_rect(0).unwrap();
    let main_local_rect = runtime.pane_rect(1).unwrap();
    let rsi_mid_y = rsi_local_rect.top + rsi_local_rect.height * 0.5;
    let main_mid_y = main_local_rect.top + main_local_rect.height * 0.5;

    runtime.set_crosshair_mode(crate::options::CrosshairMode::Magnet);
    runtime.pointer.cursor_local = Some((sample_x, rsi_mid_y));
    assert_eq!(
        runtime.crosshair_snapshot().map(|(p, t, _)| (p, t)),
        Some((rsi.clone(), sample_bar.timestamp))
    );
    runtime.pointer.cursor_local = Some((sample_x, main_mid_y));
    let (snap_pane, snap_ts, snap_val) = runtime.crosshair_snapshot().unwrap();
    assert_eq!(snap_pane, PaneId::Main);
    assert_eq!(snap_ts, sample_bar.timestamp);
    assert!(
        [
            sample_bar.open,
            sample_bar.high,
            sample_bar.low,
            sample_bar.close
        ]
        .iter()
        .any(|v| (*v - snap_val).abs() < 1e-9),
        "expected magnet snap on moved Main pane at slot 1, got {snap_val}"
    );

    // Primitive hit-testing follows reordered slots.
    let hit0 = runtime
        .hit_test_primitives(point(px(sample_x as f32), px(rsi_mid_y as f32)))
        .unwrap();
    assert_eq!(hit0.0, rsi_prim);
    assert_eq!(hit0.1.part_id.as_ref(), "rsi-hit");
    let hit1 = runtime
        .hit_test_primitives(point(px(sample_x as f32), px(main_mid_y as f32)))
        .unwrap();
    assert_eq!(hit1.0, main_prim);
    assert_eq!(hit1.1.part_id.as_ref(), "main-hit");

    // Right-axis drag scales each slot independently.
    let rsi_snap = runtime.pane_drag_snapshot(0, rsi_mid_y).unwrap();
    assert!(runtime.scale_pane_value_to(
        0,
        &crate::pane::ValueScaleId::Right,
        rsi_mid_y,
        rsi_snap.min,
        rsi_snap.max,
        rsi_mid_y + 40.0
    ));
    assert_eq!(runtime.is_pane_auto_scale_enabled(&rsi), Some(false));
    assert_eq!(
        runtime.is_pane_auto_scale_enabled(&PaneId::Main),
        Some(true)
    );

    let main_snap = runtime.pane_drag_snapshot(1, main_mid_y).unwrap();
    assert!(runtime.scale_pane_value_to(
        1,
        &crate::pane::ValueScaleId::Right,
        main_mid_y,
        main_snap.min,
        main_snap.max,
        main_mid_y + 40.0
    ));
    assert_eq!(
        runtime.is_pane_auto_scale_enabled(&PaneId::Main),
        Some(false)
    );
}

#[test]
fn runtime_hit_test_and_pointer_event_agree_on_pane_boundary() {
    use crate::primitive::{
        Primitive, PrimitiveHit, PrimitiveHitPass, PrimitiveLayer, PrimitivePaintContext,
        PrimitiveScope,
    };
    use crate::style::LineStyle;
    use gpui_kit::{App, Bounds, Modifiers, Pixels, Point, Window, point, px, size};

    struct BoundaryPrim {
        name: &'static str,
        scope: PrimitiveScope,
    }
    impl Primitive for BoundaryPrim {
        fn scope(&self) -> PrimitiveScope {
            self.scope.clone()
        }
        fn layer(&self) -> PrimitiveLayer {
            PrimitiveLayer::AboveSeries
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
            _pt: Point<Pixels>,
            pass: PrimitiveHitPass,
            _ctx: &PrimitivePaintContext<'_>,
        ) -> Option<PrimitiveHit> {
            (pass == PrimitiveHitPass::Plot).then(|| PrimitiveHit::new(self.name, None))
        }
    }

    let bars: Vec<Bar> = (0..10).map(|i| bar(i * 60, 100.0 + i as f64)).collect();
    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    runtime.try_set_bars(&bars, 0.05).unwrap();
    let sub = PaneId::named("sub");
    let mut s = ValueSeries::new();
    s.try_replace_all(&[(0, Some(1.0)), (60, Some(2.0))])
        .unwrap();
    runtime
        .try_add_series(s, sub.clone(), SeriesStyle::Line(LineStyle::default()))
        .unwrap();
    runtime
        .try_add_primitive(Box::new(BoundaryPrim {
            name: "main-part",
            scope: PrimitiveScope::Pane(PaneId::Main),
        }))
        .unwrap();
    runtime
        .try_add_primitive(Box::new(BoundaryPrim {
            name: "sub-part",
            scope: PrimitiveScope::Pane(sub.clone()),
        }))
        .unwrap();

    let rect0 = runtime.pane_rect(0).unwrap();
    let boundary_y = rect0.bottom() as f32 as f64;
    let boundary_pos = point(px(100.0), px(boundary_y as f32));
    let hit = runtime.hit_test_primitives(boundary_pos).unwrap();
    let crosshair = runtime
        .resolve_crosshair_at((100.0, boundary_y), crate::options::CrosshairMode::Normal)
        .unwrap();
    let event = runtime.build_pointer_event(
        crate::callbacks::PointerEventKind::Move,
        None,
        Modifiers::default(),
        boundary_pos,
        Some(hit.clone()),
    );
    // All half-open pane selectors agree on slot 1 (`sub`), while pointer_event marks the separator band.
    assert_eq!(runtime.pane_at_y(boundary_y), Some(1));
    assert_eq!(crosshair.pane_index, 1);
    assert_eq!(hit.1.part_id.as_ref(), "sub-part");
    assert_eq!(event.region, crate::callbacks::ChartHitRegion::Separator);
}

#[test]
fn try_remove_pane_rejects_attached_primitives_and_allows_clean_recreate() {
    use crate::primitive::{Primitive, PrimitivePaintContext, PrimitiveScope};
    use gpui_kit::{App, Window};

    struct PaneStub(PaneId);
    impl Primitive for PaneStub {
        fn scope(&self) -> PrimitiveScope {
            PrimitiveScope::Pane(self.0.clone())
        }
        fn paint_plot(&self, _ctx: &PrimitivePaintContext<'_>, _w: &mut Window, _cx: &mut App) {}
    }

    let mut runtime = ChartRuntime::new();
    let pane = PaneId::named("osc");
    runtime.try_ensure_pane(pane.clone(), 0.3).unwrap();
    let prim_id = runtime
        .try_add_primitive(Box::new(PaneStub(pane.clone())))
        .unwrap();
    // Even a hidden pane-scoped primitive stays attached and blocks removal.
    runtime.try_set_primitive_visible(prim_id, false).unwrap();

    assert_eq!(
        runtime.try_remove_pane(&pane),
        Err(ChartError::PaneHasPrimitives {
            pane: pane.clone(),
            primitive_count: 1,
        })
    );
    assert!(runtime.pane_by_id(&pane).is_some());

    runtime.try_remove_primitive(prim_id).unwrap();
    runtime.try_remove_pane(&pane).unwrap();
    assert!(runtime.pane_by_id(&pane).is_none());

    runtime.try_ensure_pane(pane.clone(), 0.4).unwrap();
    assert_eq!(runtime.primitive_count(), 0);
    assert!(
        runtime
            .primitives
            .iter()
            .all(|entry| entry.pane_slot.is_none())
    );
}

#[test]
fn resolve_crosshair_rejects_cursor_beyond_axis_right() {
    use crate::layout::pane_rects;
    use crate::options::CrosshairMode;
    use crate::runtime::crosshair::resolve_crosshair;
    use crate::style::MainSeriesStyle;
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..10).map(|i| bar(i * 60, 100.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    let (plot_x, plot_y, plot_w, stack_h) = runtime.plot_area().unwrap();
    let axis_w = runtime.effective_value_axis_width();
    let axis_right = plot_x + plot_w + axis_w;
    let rects = pane_rects(plot_y, stack_h, &runtime.panes);
    let tproj = runtime.model.time_projection(plot_x, plot_w);

    let on_axis = resolve_crosshair(
        (plot_w + axis_w * 0.5, stack_h * 0.5),
        CrosshairMode::Normal,
        plot_x,
        plot_y,
        plot_w,
        axis_right,
        plot_y + stack_h,
        &runtime.model,
        tproj.as_ref(),
        &runtime.panes,
        &rects,
        Some(0),
        MainSeriesStyle::Candlestick,
        true,
        12.0,
        |_| None,
        |_, _, _| {},
    );
    assert!(on_axis.is_some());
    assert!(!on_axis.unwrap().in_plot_x);

    let beyond_axis = resolve_crosshair(
        (plot_w + axis_w + 10.0, stack_h * 0.5),
        CrosshairMode::Normal,
        plot_x,
        plot_y,
        plot_w,
        axis_right,
        plot_y + stack_h,
        &runtime.model,
        tproj.as_ref(),
        &runtime.panes,
        &rects,
        Some(0),
        MainSeriesStyle::Candlestick,
        true,
        12.0,
        |_| None,
        |_, _, _| {},
    );
    assert_eq!(beyond_axis, None);

    // When axis_right == plot_right (hidden value axis), right-side overshoot returns None.
    let hidden_axis = resolve_crosshair(
        (plot_w + 4.0, stack_h * 0.5),
        CrosshairMode::Normal,
        plot_x,
        plot_y,
        plot_w,
        plot_x + plot_w,
        plot_y + stack_h,
        &runtime.model,
        tproj.as_ref(),
        &runtime.panes,
        &rects,
        Some(0),
        MainSeriesStyle::Candlestick,
        true,
        12.0,
        |_| None,
        |_, _, _| {},
    );
    assert_eq!(hidden_axis, None);
}

#[test]
fn primitive_layer_cached_once_at_registration_for_hit_test() {
    use crate::primitive::{
        Primitive, PrimitiveHit, PrimitiveHitPass, PrimitiveLayer, PrimitivePaintContext,
        PrimitiveScope,
    };
    use gpui_kit::{App, Bounds, Pixels, Point, Window, point, px, size};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingPrim {
        layer_calls: Arc<AtomicUsize>,
    }
    impl Primitive for CountingPrim {
        fn scope(&self) -> PrimitiveScope {
            PrimitiveScope::Pane(PaneId::Main)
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
            _pass: PrimitiveHitPass,
            _ctx: &PrimitivePaintContext<'_>,
        ) -> Option<PrimitiveHit> {
            Some(PrimitiveHit::new("hit", None))
        }
        fn paint_plot(&self, _ctx: &PrimitivePaintContext<'_>, _w: &mut Window, _cx: &mut App) {}
    }

    let calls = Arc::new(AtomicUsize::new(0));
    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..10).map(|i| bar(i * 60, 100.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    runtime
        .try_add_primitive(Box::new(CountingPrim {
            layer_calls: calls.clone(),
        }))
        .unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), 1);

    let (plot_x, plot_y, plot_w, plot_h) = runtime.plot_area().unwrap();
    let mid = point(
        px((plot_x + plot_w * 0.5) as f32),
        px((plot_y + plot_h * 0.5) as f32),
    );
    for _ in 0..5 {
        assert!(runtime.hit_test_primitives(mid).is_some());
    }
    assert_eq!(calls.load(Ordering::Relaxed), 1);
}

#[test]
fn mirrored_left_scale_rejects_log_non_positive_and_mirrors_autoscale_primitives() {
    use crate::pane::ValueScaleId;
    use crate::primitive::{Primitive, PrimitivePaintContext, PrimitiveScope};
    use gpui_kit::{App, Bounds, Window, point, px, size};
    use std::ops::Range;

    struct BoundsPrim;
    impl Primitive for BoundsPrim {
        fn scope(&self) -> PrimitiveScope {
            PrimitiveScope::Pane(PaneId::Main)
        }
        fn autoscale_info(
            &self,
            _model: &ChartModel,
            _visible_range: Range<usize>,
        ) -> Option<(f64, f64)> {
            Some((-10.0, 250.0))
        }
        fn paint_plot(&self, _ctx: &PrimitivePaintContext<'_>, _w: &mut Window, _cx: &mut App) {}
    }

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..10).map(|i| bar(i * 60, 100.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.08).unwrap();
    runtime.try_add_primitive(Box::new(BoundsPrim)).unwrap();
    runtime
        .try_set_pane_left_scale_mirrored(&PaneId::Main, true)
        .unwrap();

    // Right's fitted range includes BoundsPrim (-10..250) and Left mirrors it exactly.
    let right = runtime.pane_scale_range(&PaneId::Main).unwrap();
    let left = runtime
        .pane_scale_for(&PaneId::Main, &ValueScaleId::Left)
        .unwrap();
    assert!(right.0 <= -10.0 && right.1 >= 250.0);
    assert!((left.min() - right.0).abs() < 1e-12);
    assert!((left.max() - right.1).abs() < 1e-12);

    // Switching mirrored Left to Logarithmic fails atomically when Right has min <= 0.
    assert!(
        runtime
            .try_set_pane_scale_mode_for(
                &PaneId::Main,
                &ValueScaleId::Left,
                ValueScaleMode::Logarithmic,
            )
            .is_err()
    );
    let left_after = runtime
        .pane_scale_for(&PaneId::Main, &ValueScaleId::Left)
        .unwrap();
    assert_eq!(left_after.mode(), ValueScaleMode::Linear);
    assert!((left_after.min() - right.0).abs() < 1e-12);
}

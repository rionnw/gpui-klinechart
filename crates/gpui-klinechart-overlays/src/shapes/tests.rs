use gpui_klinechart::core::ChartModel;
use gpui_klinechart::{PaneId, Primitive, PrimitiveHit};

use crate::error::{OverlayError, ShapeId};

use super::controller::{
    DrawingTool, ShapesInteractionHelper, apply_body_shift, apply_handle_drag,
    parallel_channel_offset,
};
use super::paint::{
    callout_box_dimensions, format_elapsed_duration, format_risk_reward_badge,
    resolve_horizontal_pill_pair,
};
use super::{
    DEFAULT_AXIS_HIGHLIGHT_ALPHA, ShapeAnchor, ShapeEntity, ShapeHit, ShapeKind, ShapesPrimitive,
};

#[test]
fn shapes_crud_validation_hit_parsing_and_drag_math() {
    let mut shapes = ShapesPrimitive::try_new(PaneId::Main).unwrap();
    let trend = ShapeEntity::new(ShapeKind::TrendLine {
        start: ShapeAnchor::new(100, 50.0),
        end: ShapeAnchor::new(200, 60.0),
        extend_left: false,
        extend_right: true,
    });
    let id = shapes.try_add(trend.clone()).unwrap();
    assert_eq!(shapes.len(), 1);
    assert_eq!(shapes.ids(), vec![id]);

    // Missing ID fails with ShapeNotFound.
    let missing = ShapeId(42);
    assert_eq!(
        shapes.try_update(missing, trend.clone()),
        Err(OverlayError::ShapeNotFound { shape_id: missing })
    );

    // NaN fails atomically.
    assert!(matches!(
        shapes.try_add(ShapeEntity::new(ShapeKind::HorizontalRay {
            anchor: ShapeAnchor::new(10, f64::NAN),
        })),
        Err(OverlayError::InvalidFiniteValue { .. })
    ));
    assert_eq!(shapes.len(), 1);

    // Hit parsing handles handles and bodies cleanly.
    assert_eq!(
        ShapeHit::parse(&PrimitiveHit::new(format!("shape:{}:body", id.get()), None)),
        Some(ShapeHit::Body(id))
    );
    assert_eq!(
        ShapeHit::parse(&PrimitiveHit::new(
            format!("shape:{}:handle:1", id.get()),
            None
        )),
        Some(ShapeHit::Handle {
            shape_id: id,
            index: 1
        })
    );

    // Shift constraint snaps near-horizontal handle drag to reference price
    // for line-like tools (TrendLine, Arrow, Polyline).
    let mut kind = trend.kind.clone();
    apply_handle_drag(&mut kind, 1, 260, 50.5, true);
    let ShapeKind::TrendLine { end, .. } = kind else {
        panic!("expected trendline");
    };
    assert_eq!(end, ShapeAnchor::new(260, 50.0));

    let mut arrow = ShapeKind::arrow(ShapeAnchor::new(100, 50.0), ShapeAnchor::new(200, 50.0));
    apply_handle_drag(&mut arrow, 1, 260, 50.5, true);
    let ShapeKind::Arrow { end, .. } = arrow else {
        panic!("expected arrow");
    };
    assert_eq!(end, ShapeAnchor::new(260, 50.0));

    let mut poly = ShapeKind::polyline(vec![
        ShapeAnchor::new(100, 50.0),
        ShapeAnchor::new(200, 52.0),
    ]);
    apply_handle_drag(&mut poly, 1, 260, 50.5, true);
    let ShapeKind::Polyline { points, .. } = poly else {
        panic!("expected polyline");
    };
    assert_eq!(points[1], ShapeAnchor::new(260, 50.0));

    // 2D area/range/retracement tools ignore Shift so they never flatten to a line.
    let mut rect = ShapeKind::Rect {
        start: ShapeAnchor::new(100, 50.0),
        end: ShapeAnchor::new(200, 60.0),
        fill_color: None,
        border_color: None,
        border_width: 1.5,
    };
    apply_handle_drag(&mut rect, 1, 260, 50.5, true);
    let ShapeKind::Rect { end, .. } = rect else {
        panic!("expected rect");
    };
    assert_eq!(end, ShapeAnchor::new(260, 50.5));

    let mut range =
        ShapeKind::price_date_range(ShapeAnchor::new(100, 50.0), ShapeAnchor::new(200, 60.0));
    apply_handle_drag(&mut range, 1, 260, 50.5, true);
    let ShapeKind::PriceDateRange { end, .. } = range else {
        panic!("expected range");
    };
    assert_eq!(end, ShapeAnchor::new(260, 50.5));

    let mut fib =
        ShapeKind::fib_retracement(ShapeAnchor::new(100, 50.0), ShapeAnchor::new(200, 60.0));
    apply_handle_drag(&mut fib, 1, 260, 50.5, true);
    let ShapeKind::FibRetracement { end, .. } = fib else {
        panic!("expected fib");
    };
    assert_eq!(end, ShapeAnchor::new(260, 50.5));

    let mut rr = ShapeKind::long_position(
        ShapeAnchor::new(100, 50.0),
        ShapeAnchor::new(100, 45.0),
        ShapeAnchor::new(200, 60.0),
    );
    apply_handle_drag(&mut rr, 2, 260, 50.5, true);
    let ShapeKind::RiskReward { take_profit, .. } = rr else {
        panic!("expected risk reward");
    };
    assert_eq!(take_profit, ShapeAnchor::new(260, 50.5));

    // Body shift translates both anchors equally.
    apply_body_shift(&mut kind, 10, 5.0);
    let ShapeKind::TrendLine { start, end, .. } = kind else {
        panic!("expected trendline");
    };
    assert_eq!(start, ShapeAnchor::new(110, 55.0));
    assert_eq!(end, ShapeAnchor::new(270, 55.0));
}

#[test]
fn overflowing_channel_and_fib_do_not_drop_sibling_autoscale_bounds() {
    use gpui_klinechart::core::TimeScale;

    let with_autoscale = |kind| {
        let mut entity = ShapeEntity::new(kind);
        entity.include_in_autoscale = true;
        entity
    };
    let mut shapes = ShapesPrimitive::try_new(PaneId::Main).unwrap();
    shapes
        .try_add(with_autoscale(ShapeKind::HorizontalRay {
            anchor: ShapeAnchor::new(10, 120.0),
        }))
        .unwrap();
    shapes
        .try_add(with_autoscale(ShapeKind::ParallelChannel {
            start: ShapeAnchor::new(0, f64::MAX * 0.8),
            end: ShapeAnchor::new(10, f64::MAX * 0.9),
            offset_price: f64::MAX * 0.8,
            fill_color: None,
        }))
        .unwrap();
    shapes
        .try_add(with_autoscale(ShapeKind::FibRetracement {
            start: ShapeAnchor::new(0, f64::MAX * 0.8),
            end: ShapeAnchor::new(10, -f64::MAX * 0.8),
            levels: vec![2.0],
            extend_right: false,
        }))
        .unwrap();
    let model = ChartModel::new(TimeScale::new(6.0).unwrap());
    let (lo, hi) = shapes.autoscale_info(&model, 0..0).unwrap();
    assert!(lo.is_finite() && hi.is_finite());
    assert!(lo <= 120.0 && hi >= 120.0);
}

#[test]
fn callout_box_dimensions_match_pill_padding_without_min_width_clamp() {
    // Short text width 5.0 at font size 12.0 -> line_h = 15.0, pad = (6, 2) -> (17.0, 19.0).
    let (w, h) = callout_box_dimensions(5.0, 12.0);
    assert!((w - 17.0).abs() < 1e-9);
    assert!((h - 19.0).abs() < 1e-9);
}

#[test]
fn horizontal_line_and_price_date_range_validate_drag_and_format_duration() {
    assert_eq!(format_elapsed_duration(0), "0ms");
    assert_eq!(format_elapsed_duration(250), "250ms");
    assert_eq!(format_elapsed_duration(1_000), "1s");
    assert_eq!(format_elapsed_duration(1_042), "1.042s");
    assert_eq!(format_elapsed_duration(45_000), "45s");
    assert_eq!(format_elapsed_duration(125_000), "2m 5s");
    assert_eq!(format_elapsed_duration(900_000), "15m");
    assert_eq!(format_elapsed_duration(5_100_000), "1h 25m");
    assert_eq!(format_elapsed_duration(7_200_000), "2h");
    assert_eq!(format_elapsed_duration(187_200_000), "2d 4h");
    assert_eq!(format_elapsed_duration(172_800_000), "2d");

    let mut shapes = ShapesPrimitive::try_new(PaneId::Main).unwrap();
    assert!(!shapes.shows_axis_labels());
    shapes.set_show_axis_labels(true);
    assert!(shapes.shows_axis_labels());

    assert!(matches!(
        shapes.try_add(ShapeEntity::new(ShapeKind::HorizontalLine {
            price: f64::NAN
        })),
        Err(OverlayError::InvalidFiniteValue {
            field: "horizontal_line.price",
            ..
        })
    ));
    let h_id = shapes
        .try_add(ShapeEntity::new(ShapeKind::HorizontalLine { price: 105.0 }))
        .unwrap();
    let mut h_kind = shapes.get(h_id).unwrap().kind.clone();
    apply_handle_drag(&mut h_kind, 0, 500, 112.5, false);
    assert_eq!(h_kind, ShapeKind::HorizontalLine { price: 112.5 });
    apply_body_shift(&mut h_kind, 60, -2.5);
    assert_eq!(h_kind, ShapeKind::HorizontalLine { price: 110.0 });

    let ruler =
        ShapeKind::price_date_range(ShapeAnchor::new(1000, 100.0), ShapeAnchor::new(4600, 110.0));
    let r_id = shapes.try_add(ShapeEntity::new(ruler)).unwrap();
    let mut r_kind = shapes.get(r_id).unwrap().kind.clone();
    assert_eq!(r_kind.price_bounds(), Some((100.0, 110.0)));
    apply_handle_drag(&mut r_kind, 1, 8200, 120.0, false);
    apply_body_shift(&mut r_kind, 300, 5.0);
    let ShapeKind::PriceDateRange { start, end, .. } = r_kind else {
        panic!("expected PriceDateRange");
    };
    assert_eq!(start, ShapeAnchor::new(1300, 105.0));
    assert_eq!(end, ShapeAnchor::new(8500, 125.0));
}

#[test]
fn try_add_selected_is_atomic_on_validation_error() {
    let mut shapes = ShapesPrimitive::try_new(PaneId::Main).unwrap();
    let first_id = shapes
        .try_add_selected(ShapeEntity::new(ShapeKind::HorizontalLine { price: 100.0 }))
        .unwrap();
    assert_eq!(shapes.len(), 1);
    assert_eq!(shapes.selected(), Some(first_id));

    let err = shapes.try_add_selected(ShapeEntity::new(ShapeKind::HorizontalLine {
        price: f64::NAN,
    }));
    assert!(matches!(
        err,
        Err(OverlayError::InvalidFiniteValue {
            field: "horizontal_line.price",
            ..
        })
    ));
    assert_eq!(shapes.len(), 1);
    assert_eq!(shapes.selected(), Some(first_id));

    let second_id = shapes
        .try_add_selected(ShapeEntity::new(ShapeKind::HorizontalLine { price: 105.0 }))
        .unwrap();
    assert_ne!(first_id, second_id);
    assert_eq!(shapes.len(), 2);
    assert_eq!(shapes.selected(), Some(second_id));
}

#[test]
fn axis_highlights_defaults_setters_and_horizontal_pill_pair_layout() {
    let mut shapes = ShapesPrimitive::try_new(PaneId::Main).unwrap();
    assert!(shapes.shows_axis_highlights());
    assert_eq!(shapes.axis_highlight_alpha(), DEFAULT_AXIS_HIGHLIGHT_ALPHA);
    shapes.set_show_axis_highlights(false);
    assert!(!shapes.shows_axis_highlights());
    shapes.set_axis_highlight_alpha(96);
    assert_eq!(shapes.axis_highlight_alpha(), 96);

    // Well-separated pills stay at their natural centers.
    let (c0, c1) = resolve_horizontal_pill_pair(80.0, 46.0, 220.0, 46.0, 0.0, 400.0, 2.0);
    assert_eq!((c0, c1), (80.0, Some(220.0)));

    // Overlapping pills separate symmetrically with exact gap.
    let (c0, c1) = resolve_horizontal_pill_pair(100.0, 46.0, 110.0, 46.0, 0.0, 400.0, 2.0);
    let c1 = c1.expect("both pills fit");
    assert!((c1 - c0 - 48.0).abs() < 1e-9);
    assert!((c0 + c1 - 210.0).abs() < 1e-9);

    // Left-edge clamping keeps both pills inside [min_x, max_x].
    let (c0, c1) = resolve_horizontal_pill_pair(2.0, 46.0, 10.0, 46.0, 0.0, 400.0, 2.0);
    let c1 = c1.expect("both pills fit");
    assert!((c0 - 23.0).abs() < 1e-9);
    assert!((c1 - 71.0).abs() < 1e-9);

    // Right-edge clamping keeps both pills inside [min_x, max_x].
    let (c0, c1) = resolve_horizontal_pill_pair(390.0, 46.0, 398.0, 46.0, 0.0, 400.0, 2.0);
    let c1 = c1.expect("both pills fit");
    assert!((c1 - 377.0).abs() < 1e-9);
    assert!((c0 - 329.0).abs() < 1e-9);

    // Too narrow for both pills drops the second cleanly without panicking.
    let (c0, c1) = resolve_horizontal_pill_pair(10.0, 46.0, 20.0, 46.0, 0.0, 60.0, 2.0);
    assert!((c0 - 23.0).abs() < 1e-9);
    assert_eq!(c1, None);
}

#[test]
fn fib_extension_constructors_validation_bounds_handles_and_shift() {
    let mut shapes = ShapesPrimitive::try_new(PaneId::Main).unwrap();

    // Ergonomic constructors preserve expected flags and default ratios.
    assert_eq!(
        ShapeKind::ray(ShapeAnchor::new(0, 10.0), ShapeAnchor::new(10, 20.0)),
        ShapeKind::TrendLine {
            start: ShapeAnchor::new(0, 10.0),
            end: ShapeAnchor::new(10, 20.0),
            extend_left: false,
            extend_right: true,
        }
    );
    assert_eq!(
        ShapeKind::extended_line(ShapeAnchor::new(0, 10.0), ShapeAnchor::new(10, 20.0)),
        ShapeKind::TrendLine {
            start: ShapeAnchor::new(0, 10.0),
            end: ShapeAnchor::new(10, 20.0),
            extend_left: true,
            extend_right: true,
        }
    );
    assert_eq!(
        ShapeKind::parallel_channel(ShapeAnchor::new(0, 10.0), ShapeAnchor::new(10, 20.0), 5.0),
        ShapeKind::ParallelChannel {
            start: ShapeAnchor::new(0, 10.0),
            end: ShapeAnchor::new(10, 20.0),
            offset_price: 5.0,
            fill_color: None,
        }
    );
    let ShapeKind::FibRetracement {
        levels: ret_levels,
        extend_right: ret_ext,
        ..
    } = ShapeKind::fib_retracement(ShapeAnchor::new(0, 100.0), ShapeAnchor::new(10, 120.0))
    else {
        panic!("expected FibRetracement");
    };
    assert_eq!(ret_levels, ShapeKind::DEFAULT_FIB_RETRACEMENT_LEVELS);
    assert!(!ret_ext);

    let ext = ShapeKind::fib_extension(
        ShapeAnchor::new(100, 100.0),
        ShapeAnchor::new(200, 120.0),
        ShapeAnchor::new(300, 110.0),
    );
    let (lo, hi) = ext.price_bounds().unwrap();
    assert!((lo - 100.0).abs() < 1e-9);
    // 110.0 + (120.0 - 100.0) * 2.618 = 162.36
    assert!((hi - 162.36).abs() < 1e-9);

    // Validation rejects non-finite anchor prices and extension ratios atomically.
    assert!(matches!(
        shapes.try_add(ShapeEntity::new(ShapeKind::FibExtension {
            start: ShapeAnchor::new(0, f64::NAN),
            end: ShapeAnchor::new(10, 120.0),
            retracement: ShapeAnchor::new(20, 110.0),
            levels: vec![1.0],
            extend_right: true,
        })),
        Err(OverlayError::InvalidFiniteValue {
            field: "fib_ext.start.price",
            ..
        })
    ));
    assert!(matches!(
        shapes.try_add(ShapeEntity::new(ShapeKind::FibExtension {
            start: ShapeAnchor::new(0, 100.0),
            end: ShapeAnchor::new(10, 120.0),
            retracement: ShapeAnchor::new(20, 110.0),
            levels: vec![1.0, f64::INFINITY],
            extend_right: true,
        })),
        Err(OverlayError::InvalidFiniteValue {
            field: "fib_ext.level",
            ..
        })
    ));
    assert!(shapes.is_empty());

    // Overflowing extension span does not poison sibling autoscale bounds.
    let mut sibling = ShapeEntity::new(ShapeKind::HorizontalRay {
        anchor: ShapeAnchor::new(10, 120.0),
    });
    sibling.include_in_autoscale = true;
    shapes.try_add(sibling).unwrap();
    let mut overflowing = ShapeEntity::new(ShapeKind::FibExtension {
        start: ShapeAnchor::new(0, -f64::MAX * 0.8),
        end: ShapeAnchor::new(10, f64::MAX * 0.8),
        retracement: ShapeAnchor::new(20, 0.0),
        levels: vec![2.0],
        extend_right: true,
    });
    overflowing.include_in_autoscale = true;
    shapes.try_add(overflowing).unwrap();
    let model = ChartModel::default();
    let (lo, hi) = shapes.autoscale_info(&model, 0..0).unwrap();
    assert!(lo.is_finite() && hi.is_finite());
    assert!(lo <= 120.0 && hi >= 120.0);

    // Handle drag supports all 3 anchors; body shift translates all 3.
    let mut kind = ext;
    apply_handle_drag(&mut kind, 0, 110, 105.0, false);
    apply_handle_drag(&mut kind, 1, 210, 125.0, false);
    apply_handle_drag(&mut kind, 2, 310, 126.0, true); // 2D fib extension ignores Shift axis lock
    apply_body_shift(&mut kind, 50, -5.0);
    let ShapeKind::FibExtension {
        start,
        end,
        retracement,
        ..
    } = kind
    else {
        panic!("expected FibExtension");
    };
    assert_eq!(start, ShapeAnchor::new(160, 100.0));
    assert_eq!(end, ShapeAnchor::new(260, 120.0));
    assert_eq!(retracement, ShapeAnchor::new(360, 121.0));
}

#[test]
fn parallel_channel_offset_interpolates_and_falls_back_on_vertical_base() {
    let off = parallel_channel_offset(
        ShapeAnchor::new(0, 100.0),
        ShapeAnchor::new(100, 120.0),
        50,
        118.0,
    );
    // Base at ts=50 is 110.0, cursor at 118.0 -> offset +8.0.
    assert!((off - 8.0).abs() < 1e-9);

    let vertical = parallel_channel_offset(
        ShapeAnchor::new(100, 100.0),
        ShapeAnchor::new(100, 120.0),
        150,
        107.0,
    );
    assert!((vertical - 7.0).abs() < 1e-9);
}

#[test]
fn shapes_interaction_helper_style_validation_and_cancel_active() {
    let mut shapes = ShapesPrimitive::try_new(PaneId::Main).unwrap();
    let mut helper = ShapesInteractionHelper::new();
    assert_eq!(helper.tool(), DrawingTool::Select);
    assert!(!helper.stay_in_drawing_mode());
    assert!(!helper.is_placing());
    assert_eq!(helper.draft_shape_id(), None);

    // Invalid default style fails atomically without mutating existing style.
    let orig_style = helper.default_style().clone();
    let mut bad_style = orig_style.clone();
    bad_style.width = 0.0;
    assert!(matches!(
        helper.try_set_default_style(bad_style),
        Err(OverlayError::InvalidPositiveValue {
            field: "shape.width",
            ..
        })
    ));
    assert_eq!(helper.default_style(), &orig_style);

    helper.set_stay_in_drawing_mode(true);
    assert!(helper.stay_in_drawing_mode());
    helper.set_tool(DrawingTool::FibExtension, &mut shapes);
    assert_eq!(helper.tool(), DrawingTool::FibExtension);

    // cancel_active resets armed tool when nothing is placed/dragged/selected.
    assert!(helper.cancel_active(&mut shapes));
    assert_eq!(helper.tool(), DrawingTool::Select);
    assert!(!helper.cancel_active(&mut shapes));
}

#[test]
fn risk_reward_arrow_and_polyline_badge_drag_and_shift() {
    // Long 1:2 R:R.
    assert_eq!(
        format_risk_reward_badge(100.0, 95.0, 110.0, true),
        "R:R 2.00 · T +10.00% · S 5.00%"
    );
    // Short 1:2 R:R.
    assert_eq!(
        format_risk_reward_badge(100.0, 105.0, 90.0, false),
        "R:R 2.00 · T +10.00% · S 5.00%"
    );
    // Zero risk produces no NaN or Inf.
    let zero_risk = format_risk_reward_badge(100.0, 100.0, 110.0, true);
    assert!(zero_risk.contains("R:R —"));
    assert!(!zero_risk.contains("NaN") && !zero_risk.contains("inf"));
    // Zero entry price omits percentage division cleanly.
    assert_eq!(format_risk_reward_badge(0.0, -5.0, 10.0, true), "R:R 2.00");

    // RiskReward handles 0/1/2 and body shift.
    let mut rr = ShapeKind::long_position(
        ShapeAnchor::new(100, 100.0),
        ShapeAnchor::new(100, 95.0),
        ShapeAnchor::new(200, 110.0),
    );
    assert_eq!(rr.price_bounds(), Some((95.0, 110.0)));
    assert_eq!(rr.time_bounds(), Some((100, 200)));
    apply_handle_drag(&mut rr, 1, 110, 94.0, false);
    apply_handle_drag(&mut rr, 2, 220, 112.0, false);
    apply_body_shift(&mut rr, 10, 5.0);
    let ShapeKind::RiskReward {
        entry,
        stop_loss,
        take_profit,
        ..
    } = rr
    else {
        panic!("expected RiskReward");
    };
    assert_eq!(entry, ShapeAnchor::new(110, 105.0));
    assert_eq!(stop_loss, ShapeAnchor::new(110, 99.0));
    assert_eq!(take_profit, ShapeAnchor::new(230, 117.0));

    // Arrow handles 0/1 and body shift.
    let mut arrow = ShapeKind::arrow(ShapeAnchor::new(10, 20.0), ShapeAnchor::new(30, 40.0));
    apply_handle_drag(&mut arrow, 0, 15, 25.0, false);
    apply_handle_drag(&mut arrow, 1, 35, 45.0, false);
    apply_body_shift(&mut arrow, 5, -5.0);
    let ShapeKind::Arrow { start, end, .. } = arrow else {
        panic!("expected Arrow");
    };
    assert_eq!(start, ShapeAnchor::new(20, 20.0));
    assert_eq!(end, ShapeAnchor::new(40, 40.0));

    // Polyline handle drag and body shift.
    let mut poly = ShapeKind::polyline(vec![
        ShapeAnchor::new(0, 10.0),
        ShapeAnchor::new(10, 20.0),
        ShapeAnchor::new(20, 15.0),
    ]);
    assert_eq!(poly.price_bounds(), Some((10.0, 20.0)));
    assert_eq!(poly.time_bounds(), Some((0, 20)));
    apply_handle_drag(&mut poly, 1, 12, 25.0, false);
    apply_body_shift(&mut poly, 100, 1.0);
    let ShapeKind::Polyline { points, closed } = poly else {
        panic!("expected Polyline");
    };
    assert!(!closed);
    assert_eq!(
        points,
        vec![
            ShapeAnchor::new(100, 11.0),
            ShapeAnchor::new(112, 26.0),
            ShapeAnchor::new(120, 16.0),
        ]
    );
}

#[test]
fn polyline_respects_max_point_limit_and_overflow_safe_risk_reward_sl() {
    use super::MAX_POLYLINE_POINTS;
    use super::controller::default_risk_reward_stop_loss;

    let mut shapes = ShapesPrimitive::try_new(PaneId::Main).unwrap();
    let too_many: Vec<ShapeAnchor> = (0..=MAX_POLYLINE_POINTS)
        .map(|i| ShapeAnchor::new(i as i64, 100.0))
        .collect();
    assert!(matches!(
        shapes.try_add(ShapeEntity::new(ShapeKind::polyline(too_many))),
        Err(OverlayError::InvalidCount {
            field: "polyline.points",
            value,
            min: 2,
            max: MAX_POLYLINE_POINTS,
        }) if value == MAX_POLYLINE_POINTS + 1
    ));

    let ok_points: Vec<ShapeAnchor> = (0..MAX_POLYLINE_POINTS)
        .map(|i| ShapeAnchor::new(i as i64, 100.0))
        .collect();
    let poly_id = shapes
        .try_add(ShapeEntity::new(ShapeKind::polyline(ok_points)))
        .unwrap();
    let mut over_cap = Vec::with_capacity(MAX_POLYLINE_POINTS + 1);
    for i in 0..=MAX_POLYLINE_POINTS {
        over_cap.push(ShapeAnchor::new(i as i64, 101.0));
    }
    assert!(matches!(
        shapes.try_update_polyline_draft(poly_id, over_cap),
        Err(OverlayError::InvalidCount {
            field: "polyline.points",
            ..
        })
    ));

    // Extreme finite prices must never produce NaN/Inf stop-loss.
    let sl = default_risk_reward_stop_loss(
        ShapeAnchor::new(10, -f64::MAX * 0.6),
        ShapeAnchor::new(20, f64::MAX * 0.6),
    );
    assert!(sl.price.is_finite());
    assert_eq!(sl.timestamp, 10);
}

use gpui_klinechart::core::ChartModel;
use gpui_klinechart::{PaneId, Primitive, PrimitiveHit};

use crate::error::{OverlayError, ShapeId};

use super::ShapesPrimitive;
use super::controller::{
    DrawingTool, ShapesInteractionHelper, apply_body_shift, apply_handle_drag,
};
use super::geometry::{
    callout_box_dimensions, compute_anchored_vwap, format_elapsed_duration,
    format_risk_reward_badge, invert_time_x, invert_value_y, parallel_channel_offset,
    point_in_triangle, rdp_simplify_indices, resolve_horizontal_pill_pair, snap_delta_to_45_deg,
    vwap_value_at_anchor,
};
use super::types::{
    DEFAULT_AXIS_HIGHLIGHT_ALPHA, MarqueeSelection, MeasureOverlay, ShapeAnchor, ShapeEntity,
    ShapeHit, ShapeKind, VwapPriceSource,
};

#[test]
fn shapes_crud_validation_hit_parsing_and_drag_math() {
    let mut shapes = ShapesPrimitive::try_new(PaneId::Main).unwrap();
    let trend = ShapeEntity::new(ShapeKind::TrendLine {
        start: ShapeAnchor::new(100, 50.0),
        end: ShapeAnchor::new(200, 60.0),
        extend_left: false,
        extend_right: true,
        show_stats: false,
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
            show_midline: false,
            extend_left: false,
            extend_right: false,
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
            show_stats: false,
        }
    );
    assert_eq!(
        ShapeKind::extended_line(ShapeAnchor::new(0, 10.0), ShapeAnchor::new(10, 20.0)),
        ShapeKind::TrendLine {
            start: ShapeAnchor::new(0, 10.0),
            end: ShapeAnchor::new(10, 20.0),
            extend_left: true,
            extend_right: true,
            show_stats: false,
        }
    );
    assert_eq!(
        ShapeKind::parallel_channel(ShapeAnchor::new(0, 10.0), ShapeAnchor::new(10, 20.0), 5.0),
        ShapeKind::ParallelChannel {
            start: ShapeAnchor::new(0, 10.0),
            end: ShapeAnchor::new(10, 20.0),
            offset_price: 5.0,
            fill_color: None,
            show_midline: true,
            extend_left: false,
            extend_right: false,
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

#[test]
fn screen_space_shift_math_rdp_and_inverse_projections() {
    // 45° snapping.
    let (dx, dy) = snap_delta_to_45_deg(100.0, 10.0);
    assert!((dy).abs() < 1e-9 && dx > 0.0);
    let (dx, dy) = snap_delta_to_45_deg(10.0, 100.0);
    assert!((dx).abs() < 1e-9 && dy > 0.0);
    let (dx, dy) = snap_delta_to_45_deg(80.0, 75.0);
    assert!((dx.abs() - dy.abs()).abs() < 1e-6);

    // Linear scale exact inverse.
    let lin = |p: f64| Some(500.0 - (p - 100.0) * 4.0);
    let inv_lin = invert_value_y(300.0, 100.0, 500.0, 120.0, 420.0, lin).unwrap();
    assert!((inv_lin - 150.0).abs() < 1e-9);

    // Logarithmic scale exact inverse (both inside and outside bracket).
    let log_scale = |p: f64| (p > 0.0).then(|| 600.0 - p.ln() * 100.0);
    let p_target = 250.0;
    let y_target = log_scale(p_target).unwrap();
    let inv_log = invert_value_y(
        y_target,
        100.0,
        log_scale(100.0).unwrap(),
        200.0,
        log_scale(200.0).unwrap(),
        log_scale,
    )
    .unwrap();
    assert!((inv_log - p_target).abs() < 1e-6);

    // Nonlinear monotone curve (sqrt) converges via bisection.
    let sqrt_scale = |p: f64| (p >= 0.0).then(|| 500.0 - p.sqrt() * 20.0);
    let y_sq = sqrt_scale(144.0).unwrap();
    let inv_sq = invert_value_y(
        y_sq,
        64.0,
        sqrt_scale(64.0).unwrap(),
        100.0,
        sqrt_scale(100.0).unwrap(),
        sqrt_scale,
    )
    .unwrap();
    assert!((sqrt_scale(inv_sq).unwrap() - y_sq).abs() < 1e-3);

    // Inverse time extrapolation.
    assert_eq!(invert_time_x(150.0, 1000, 100.0, 2000, 200.0), 1500);
    assert_eq!(invert_time_x(300.0, 1000, 100.0, 2000, 200.0), 3000);

    // Iterative RDP simplifies collinear points to endpoints and survives large strokes.
    let line: Vec<(f64, f64)> = (0..100).map(|i| (i as f64, i as f64 * 0.5)).collect();
    assert_eq!(rdp_simplify_indices(&line, 1.0), vec![0, 99]);

    let wave: Vec<(f64, f64)> = (0..5_000)
        .map(|i| (i as f64, (i as f64 * 0.05).sin() * 20.0))
        .collect();
    let kept = rdp_simplify_indices(&wave, 1.5);
    assert!(kept.len() >= 2 && kept.len() < wave.len());
    assert_eq!(kept[0], 0);
    assert_eq!(*kept.last().unwrap(), wave.len() - 1);
}

#[test]
fn anchored_vwap_handles_high_prices_zero_volume_and_past_anchor() {
    use gpui_klinechart::core::{Bar, BarStore};

    let mut store = BarStore::new();
    // Empty store returns empty.
    assert!(compute_anchored_vwap(&store, 0, VwapPriceSource::Hlc3).is_empty());

    let bars = vec![
        Bar::new(1_000, 100_000.0, 100_010.0, 99_990.0, 100_000.0, 0.0).unwrap(),
        Bar::new(2_000, 100_000.0, 100_000.0, 100_000.0, 100_000.0, 10.0).unwrap(),
        Bar::new(3_000, 100_020.0, 100_020.0, 100_020.0, 100_020.0, 30.0).unwrap(),
    ];
    store.try_replace_all(&bars).unwrap();

    // Anchor past last bar returns empty.
    assert!(compute_anchored_vwap(&store, 9_999, VwapPriceSource::Close).is_empty());

    // Zero-volume first bar skipped; weighted mean = (10*100000 + 30*100020)/40 = 100015.0.
    let pts = compute_anchored_vwap(&store, 1_000, VwapPriceSource::Close);
    assert_eq!(pts.len(), 2);
    assert_eq!(pts[0].timestamp, 2_000);
    assert!((pts[0].vwap - 100_000.0).abs() < 1e-9);
    assert!((pts[0].std_dev).abs() < 1e-9);
    assert!((pts[1].vwap - 100_015.0).abs() < 1e-9);
    // Variance = (10*(100000-100015)^2 + 30*(100020-100015)^2) / 40 = (2250 + 750) / 40 = 75.
    assert!((pts[1].std_dev - 75.0_f64.sqrt()).abs() < 1e-6);
}

#[test]
fn multi_select_z_order_undo_redo_and_upgraded_handles() {
    use gpui_kit::{KeyDownEvent, Keystroke, Modifiers};

    let mut shapes = ShapesPrimitive::try_new(PaneId::Main).unwrap();
    let mut helper = ShapesInteractionHelper::new();
    helper.try_set_nudge_price_step(Some(0.5)).unwrap();
    helper.set_nudge_time_step_ms(Some(5_000));
    assert!(helper.try_set_nudge_price_step(Some(0.0)).is_err());

    let (id_a, _) = helper
        .try_add_recorded(
            &mut shapes,
            ShapeEntity::new(ShapeKind::trend_line(
                ShapeAnchor::new(10_000, 100.0),
                ShapeAnchor::new(20_000, 110.0),
            )),
        )
        .unwrap();
    let (id_b, _) = helper
        .try_add_recorded(
            &mut shapes,
            ShapeEntity::new(ShapeKind::ellipse(
                ShapeAnchor::new(15_000, 95.0),
                ShapeAnchor::new(25_000, 105.0),
            )),
        )
        .unwrap();
    let (id_c, _) = helper
        .try_add_recorded(
            &mut shapes,
            ShapeEntity::new(ShapeKind::triangle(
                ShapeAnchor::new(10_000, 90.0),
                ShapeAnchor::new(20_000, 95.0),
                ShapeAnchor::new(15_000, 100.0),
            )),
        )
        .unwrap();

    assert_eq!(shapes.ids(), vec![id_a, id_b, id_c]);

    // Z-order reorder + undo/redo preserves exact order.
    assert!(helper.bring_to_front_recorded(&mut shapes, id_a).is_some());
    assert_eq!(shapes.ids(), vec![id_b, id_c, id_a]);
    assert!(helper.undo(&mut shapes));
    assert_eq!(shapes.ids(), vec![id_a, id_b, id_c]);
    assert!(helper.redo(&mut shapes));
    assert_eq!(shapes.ids(), vec![id_b, id_c, id_a]);
    assert!(helper.send_to_back_recorded(&mut shapes, id_a).is_some());
    assert_eq!(shapes.ids(), vec![id_a, id_b, id_c]);
    assert!(helper.move_forward_recorded(&mut shapes, id_a).is_some());
    assert_eq!(shapes.ids(), vec![id_b, id_a, id_c]);
    assert!(helper.move_backward_recorded(&mut shapes, id_a).is_some());
    assert_eq!(shapes.ids(), vec![id_a, id_b, id_c]);

    // Remove middle item and undo restores exact middle Z-index.
    assert!(helper.remove_recorded(&mut shapes, id_b).is_some());
    assert_eq!(shapes.ids(), vec![id_a, id_c]);
    assert!(helper.undo(&mut shapes));
    assert_eq!(shapes.ids(), vec![id_a, id_b, id_c]);

    // Multi-select + arrow key nudge + batch undo.
    shapes.set_selected_ids(&[id_a, id_b]);
    assert_eq!(shapes.selected_ids(), &[id_a, id_b]);
    assert_eq!(shapes.selected(), Some(id_b));
    let key = |k: &str, ctrl: bool| KeyDownEvent {
        keystroke: Keystroke {
            modifiers: Modifiers {
                control: ctrl,
                ..Modifiers::default()
            },
            key: k.to_owned(),
            key_char: None,
        },
        is_held: false,
        prefer_character_input: false,
    };
    assert!(helper.handle_key_down(&key("arrowup", false), &mut shapes));
    assert!(helper.handle_key_down(&key("arrowright", false), &mut shapes));
    let ShapeKind::TrendLine { start, .. } = shapes.get(id_a).unwrap().kind else {
        panic!("expected trendline");
    };
    assert_eq!(start, ShapeAnchor::new(15_000, 100.5));
    assert!(helper.undo(&mut shapes));
    assert!(helper.undo(&mut shapes));
    let ShapeKind::TrendLine { start, .. } = shapes.get(id_a).unwrap().kind else {
        panic!("expected trendline");
    };
    assert_eq!(start, ShapeAnchor::new(10_000, 100.0));

    // Cmd/Ctrl+D duplicates all selected shapes as a batch.
    assert!(helper.handle_key_down(&key("d", true), &mut shapes));
    assert_eq!(shapes.len(), 5);
    assert!(helper.undo(&mut shapes));
    assert_eq!(shapes.len(), 3);

    // Measure overlay and marquee state accessors + Esc clearing without touching Undo.
    shapes.set_measure_overlay(Some(MeasureOverlay::new(
        ShapeAnchor::new(10_000, 100.0),
        ShapeAnchor::new(20_000, 110.0),
        true,
    )));
    shapes.set_marquee(Some(MarqueeSelection::new((10.0, 20.0), (50.0, 80.0))));
    assert!(helper.cancel_active(&mut shapes));
    assert!(shapes.measure_overlay().is_none());
    assert!(helper.cancel_active(&mut shapes));
    assert!(shapes.marquee().is_none());

    // 8-handle Rect & RiskReward handle 3 & TextCallout leader handle & ParallelChannel midpoint.
    let mut rect = ShapeKind::Rect {
        start: ShapeAnchor::new(100, 10.0),
        end: ShapeAnchor::new(200, 20.0),
        fill_color: None,
        border_color: None,
        border_width: 1.5,
    };
    apply_handle_drag(&mut rect, 2, 90, 25.0, false);
    apply_handle_drag(&mut rect, 4, 150, 8.0, false);
    apply_handle_drag(&mut rect, 7, 220, 15.0, false);
    let ShapeKind::Rect { start, end, .. } = rect else {
        panic!("expected rect");
    };
    assert_eq!(start, ShapeAnchor::new(90, 8.0));
    assert_eq!(end, ShapeAnchor::new(220, 25.0));

    let mut rr = ShapeKind::long_position(
        ShapeAnchor::new(100, 100.0),
        ShapeAnchor::new(100, 95.0),
        ShapeAnchor::new(200, 110.0),
    );
    apply_handle_drag(&mut rr, 3, 260, 50.0, false);
    let ShapeKind::RiskReward { take_profit, .. } = rr else {
        panic!("expected rr");
    };
    assert_eq!(take_profit, ShapeAnchor::new(260, 110.0));

    let mut callout = ShapeKind::TextCallout {
        anchor: ShapeAnchor::new(100, 100.0),
        text: "Line 1\nLine 2".to_owned(),
        fill_color: None,
        leader: Some(ShapeAnchor::new(120, 90.0)),
    };
    apply_handle_drag(&mut callout, 1, 130, 85.0, false);
    let ShapeKind::TextCallout { leader, .. } = callout else {
        panic!("expected callout");
    };
    assert_eq!(leader, Some(ShapeAnchor::new(130, 85.0)));

    // desired_cursor follows tool state.
    assert_eq!(helper.desired_cursor(), None);
    helper.set_tool(DrawingTool::CrossLine, &mut shapes);
    assert_eq!(
        helper.desired_cursor(),
        Some(gpui_kit::CursorStyle::Crosshair)
    );
    helper.set_tool(DrawingTool::Eraser, &mut shapes);
    assert_eq!(
        helper.desired_cursor(),
        Some(gpui_kit::CursorStyle::PointingHand)
    );
}

#[test]
fn new_shapes_validation_rejects_bad_parameters() {
    let mut shapes = ShapesPrimitive::try_new(PaneId::Main).unwrap();
    assert!(
        shapes
            .try_add(ShapeEntity::new(ShapeKind::AnchoredVwap {
                anchor_timestamp: 1_000,
                source: VwapPriceSource::Hlc3,
                std_dev_bands: vec![0.0],
            }))
            .is_err()
    );
    assert!(
        shapes
            .try_add(ShapeEntity::new(ShapeKind::RiskReward {
                entry: ShapeAnchor::new(0, 100.0),
                stop_loss: ShapeAnchor::new(0, 95.0),
                take_profit: ShapeAnchor::new(10, 110.0),
                is_long: true,
                profit_fill_color: None,
                loss_fill_color: None,
                quantity: Some(-1.0),
                account_size: None,
            }))
            .is_err()
    );
    assert!(
        shapes
            .try_add(ShapeEntity::new(ShapeKind::Brush {
                points: vec![ShapeAnchor::new(0, 100.0)],
                highlighter: false,
            }))
            .is_err()
    );
    assert!(
        shapes
            .try_add(ShapeEntity::new(ShapeKind::Ellipse {
                start: ShapeAnchor::new(0, 100.0),
                end: ShapeAnchor::new(10, 110.0),
                fill_color: None,
                border_color: None,
                border_width: 0.0,
            }))
            .is_err()
    );
    assert!(
        shapes
            .try_add(ShapeEntity::new(ShapeKind::Triangle {
                a: ShapeAnchor::new(0, f64::NAN),
                b: ShapeAnchor::new(10, 110.0),
                c: ShapeAnchor::new(20, 100.0),
                fill_color: None,
                border_color: None,
                border_width: 1.5,
            }))
            .is_err()
    );
}

#[cfg(feature = "serde")]
#[test]
fn v0_3_0_legacy_shape_json_deserializes_with_defaults_and_new_tools_roundtrip() {
    let legacy_trend = r#"{"TrendLine":{"start":{"timestamp":100,"price":10.0},"end":{"timestamp":200,"price":20.0},"extend_left":false,"extend_right":true}}"#;
    let parsed_trend: ShapeKind = serde_json::from_str(legacy_trend).unwrap();
    assert!(matches!(
        parsed_trend,
        ShapeKind::TrendLine {
            show_stats: false,
            extend_right: true,
            ..
        }
    ));

    let legacy_channel = r#"{"ParallelChannel":{"start":{"timestamp":100,"price":10.0},"end":{"timestamp":200,"price":20.0},"offset_price":5.0,"fill_color":null}}"#;
    let parsed_channel: ShapeKind = serde_json::from_str(legacy_channel).unwrap();
    assert!(matches!(
        parsed_channel,
        ShapeKind::ParallelChannel {
            show_midline: false,
            extend_left: false,
            extend_right: false,
            ..
        }
    ));

    let legacy_rr = r#"{"RiskReward":{"entry":{"timestamp":100,"price":100.0},"stop_loss":{"timestamp":100,"price":95.0},"take_profit":{"timestamp":200,"price":110.0},"is_long":true,"profit_fill_color":null,"loss_fill_color":null}}"#;
    let parsed_rr: ShapeKind = serde_json::from_str(legacy_rr).unwrap();
    assert!(matches!(
        parsed_rr,
        ShapeKind::RiskReward {
            quantity: None,
            account_size: None,
            ..
        }
    ));

    let legacy_callout = r#"{"TextCallout":{"anchor":{"timestamp":100,"price":100.0},"text":"Hi","fill_color":null}}"#;
    let parsed_callout: ShapeKind = serde_json::from_str(legacy_callout).unwrap();
    assert!(matches!(
        parsed_callout,
        ShapeKind::TextCallout { leader: None, .. }
    ));

    // New variants and DrawingTool round-trip cleanly.
    for kind in [
        ShapeKind::CrossLine {
            anchor: ShapeAnchor::new(100, 50.0),
        },
        ShapeKind::price_range(ShapeAnchor::new(0, 10.0), ShapeAnchor::new(10, 20.0)),
        ShapeKind::date_range(ShapeAnchor::new(0, 10.0), ShapeAnchor::new(10, 20.0)),
        ShapeKind::AnchoredVwap {
            anchor_timestamp: 100,
            source: VwapPriceSource::Ohlc4,
            std_dev_bands: vec![1.0, 2.0],
        },
        ShapeKind::Brush {
            points: vec![ShapeAnchor::new(0, 10.0), ShapeAnchor::new(10, 12.0)],
            highlighter: true,
        },
        ShapeKind::ellipse(ShapeAnchor::new(0, 10.0), ShapeAnchor::new(20, 30.0)),
        ShapeKind::triangle(
            ShapeAnchor::new(0, 10.0),
            ShapeAnchor::new(10, 20.0),
            ShapeAnchor::new(20, 10.0),
        ),
    ] {
        let json = serde_json::to_string(&kind).unwrap();
        let back: ShapeKind = serde_json::from_str(&json).unwrap();
        assert_eq!(back, kind);
    }

    for tool in [
        DrawingTool::CrossLine,
        DrawingTool::PriceRange,
        DrawingTool::DateRange,
        DrawingTool::AnchoredVwap,
        DrawingTool::Brush,
        DrawingTool::Highlighter,
        DrawingTool::Ellipse,
        DrawingTool::Triangle,
    ] {
        let json = serde_json::to_string(&tool).unwrap();
        let back: DrawingTool = serde_json::from_str(&json).unwrap();
        assert_eq!(back, tool);
    }
}

#[test]
fn review_regression_triangle_invert_vwap_brush_batch_and_duplicate_guards() {
    use gpui_kit::{KeyDownEvent, Keystroke, Modifiers};
    use gpui_klinechart::core::{Bar, BarStore};

    // #1: Degenerate/collinear triangles must return false in point_in_triangle.
    assert!(!point_in_triangle(
        (5.0, 5.0),
        (0.0, 0.0),
        (5.0, 5.0),
        (10.0, 10.0)
    ));
    assert!(!point_in_triangle(
        (50.0, 50.0),
        (0.0, 0.0),
        (10.0, 10.0),
        (20.0, 20.0)
    ));
    assert!(point_in_triangle(
        (5.0, 3.0),
        (0.0, 0.0),
        (10.0, 0.0),
        (5.0, 10.0)
    ));

    // #3: invert_value_y guards non-finite inputs, extreme f64::MAX, and verifies log candidate.
    assert_eq!(
        invert_value_y(f64::NAN, 100.0, 500.0, 120.0, 400.0, Some),
        None
    );
    assert_eq!(
        invert_value_y(300.0, 100.0, f64::INFINITY, 120.0, 400.0, Some),
        None
    );
    let max_res = invert_value_y(10.0, f64::MAX * 0.5, 100.0, f64::MAX * 0.75, 50.0, |_| None);
    assert!(max_res.is_none_or(f64::is_finite));
    // Close positive log span must converge accurately without false linear acceptance.
    let log_fn = |p: f64| (p > 0.0).then(|| 600.0 - p.ln() * 1000.0);
    let y_mid = log_fn(100.5).unwrap();
    let inv = invert_value_y(
        y_mid,
        100.0,
        log_fn(100.0).unwrap(),
        101.0,
        log_fn(101.0).unwrap(),
        log_fn,
    )
    .unwrap();
    assert!((inv - 100.5).abs() < 1e-4);

    // #7: invert_time_x handles huge delta without overflow.
    let clamped = invert_time_x(1e20, i64::MAX - 10, 0.0, i64::MAX, 1.0);
    assert_eq!(clamped, i64::MAX);

    // #10: vwap_value_at_anchor skips zero-volume bars and respects VwapPriceSource.
    let mut store = BarStore::new();
    store
        .try_replace_all(&[
            Bar::new(1_000, 10.0, 20.0, 5.0, 15.0, 0.0).unwrap(),
            Bar::new(2_000, 100.0, 110.0, 90.0, 104.0, 25.0).unwrap(),
        ])
        .unwrap();
    assert_eq!(
        vwap_value_at_anchor(&store, 1_000, VwapPriceSource::Close),
        Some(104.0)
    );
    assert_eq!(
        vwap_value_at_anchor(&store, 1_000, VwapPriceSource::Hl2),
        Some(100.0)
    );

    // #6: Brush incremental tail append validates finiteness and appends O(1).
    let mut shapes = ShapesPrimitive::try_new(PaneId::Main).unwrap();
    let brush_id = shapes
        .try_add(ShapeEntity::new(ShapeKind::Brush {
            points: vec![ShapeAnchor::new(0, 10.0), ShapeAnchor::new(10, 11.0)],
            highlighter: false,
        }))
        .unwrap();
    assert!(
        shapes
            .try_append_brush_draft_point(brush_id, ShapeAnchor::new(20, f64::NAN))
            .is_err()
    );
    shapes
        .try_append_brush_draft_point(brush_id, ShapeAnchor::new(20, 12.0))
        .unwrap();
    let ShapeKind::Brush { points, .. } = &shapes.get(brush_id).unwrap().kind else {
        panic!("expected brush");
    };
    assert_eq!(points.len(), 3);

    // #4, #8, #9, #12: multi-item drag delete snapshot, batch undo multi-select,
    // Cmd/Ctrl+Click micro-jitter toggle, and duplicate_selected locked/hidden guard.
    let mut helper = ShapesInteractionHelper::new();
    shapes.clear();
    let (id1, _) = helper
        .try_add_recorded(
            &mut shapes,
            ShapeEntity::new(ShapeKind::HorizontalLine { price: 100.0 }),
        )
        .unwrap();
    let (id2, _) = helper
        .try_add_recorded(
            &mut shapes,
            ShapeEntity::new(ShapeKind::HorizontalLine { price: 110.0 }),
        )
        .unwrap();
    let (id_locked, _) = helper
        .try_add_recorded(
            &mut shapes,
            ShapeEntity::new(ShapeKind::HorizontalLine { price: 120.0 }).with_locked(true),
        )
        .unwrap();
    let (id_hidden, _) = helper
        .try_add_recorded(
            &mut shapes,
            ShapeEntity::new(ShapeKind::HorizontalLine { price: 130.0 }).with_visible(false),
        )
        .unwrap();
    shapes.set_selected_ids(&[id1, id2, id_locked, id_hidden]);

    let key = |k: &str, ctrl: bool| KeyDownEvent {
        keystroke: Keystroke {
            modifiers: Modifiers {
                control: ctrl,
                ..Modifiers::default()
            },
            key: k.to_owned(),
            key_char: None,
        },
        is_held: false,
        prefer_character_input: false,
    };

    // #12: Cmd/Ctrl+D skips locked and hidden shapes (only duplicates id1, id2).
    assert!(helper.handle_key_down(&key("d", true), &mut shapes));
    assert_eq!(shapes.len(), 6);
    assert!(helper.undo(&mut shapes));
    assert_eq!(shapes.len(), 4);
}

#[gpui_kit::test]
fn review_regression_diagonal_cursors_jitter_toggle_drag_delete_and_measure_tags(
    cx: &mut gpui_kit::TestAppContext,
) {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Context, CursorStyle, IntoElement, KeyDownEvent, Keystroke, Modifiers,
        MouseButton, ParentElement as _, Render, Styled as _, Window, point, px, size,
    };
    use gpui_klinechart::core::Bar;
    use gpui_klinechart::{KLineChart, PaneId};

    struct Host {
        chart: gpui_kit::Entity<KLineChart>,
    }
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            gpui_kit::div().size_full().child(self.chart.clone())
        }
    }

    let bars: Vec<Bar> = (0..40)
        .map(|i| {
            let p = 100.0 + i as f64 * 0.5;
            Bar::new(1_000_000 + i * 60_000, p, p + 2.0, p - 2.0, p + 0.2, 100.0).unwrap()
        })
        .collect();
    let shapes = Rc::new(RefCell::new(
        ShapesPrimitive::try_new(PaneId::Main).unwrap(),
    ));
    let helper = Rc::new(RefCell::new(ShapesInteractionHelper::new()));
    let last_cursor = Rc::new(RefCell::new(None::<CursorStyle>));
    let chart = cx.new(|_| KLineChart::new());

    chart.update(cx, |c, cx| {
        c.try_set_bars(&bars, 0.08, cx).unwrap();
        c.try_add_primitive(Box::new(shapes.clone()), cx).unwrap();
        let s_cb = shapes.clone();
        let h_cb = helper.clone();
        let cur_cb = last_cursor.clone();
        c.set_on_pointer_event(Some(Rc::new(move |ev| {
            *cur_cb.borrow_mut() = ev.hit.as_ref().and_then(|(_, h)| h.cursor);
            let mut s = s_cb.borrow_mut();
            h_cb.borrow_mut().handle_pointer_event(ev, &mut s)
        })));
    });

    let win: gpui_kit::AnyWindowHandle = cx
        .open_window(size(px(800.0), px(500.0)), {
            let ch = chart.clone();
            move |_, _| Host { chart: ch }
        })
        .into();

    win.update(cx, |_, window, cx| {
        window.render_frame(cx);

        // #2: Rect diagonal corner cursors match CSS nwse-resize / nesw-resize.
        let rect_id = shapes
            .borrow_mut()
            .try_add_selected(ShapeEntity::new(ShapeKind::Rect {
                start: ShapeAnchor::new(bars[10].timestamp, 105.0),
                end: ShapeAnchor::new(bars[20].timestamp, 115.0),
                fill_color: None,
                border_color: None,
                border_width: 1.5,
            }))
            .unwrap();
        chart.update(cx, |c, cx| {
            c.invalidate_primitives(cx);
        });
        window.render_frame(cx);
        let (tl, tr) = {
            let c = chart.read(cx);
            let x0 = c.time_to_x(bars[10].timestamp).unwrap();
            let x1 = c.time_to_x(bars[20].timestamp).unwrap();
            let y_top = c.value_to_y(&PaneId::Main, 115.0).unwrap();
            (
                point(px(x0 as f32), px(y_top as f32)),
                point(px(x1 as f32), px(y_top as f32)),
            )
        };
        window.pointer_move(tl, None, cx);
        assert_eq!(
            *last_cursor.borrow(),
            Some(CursorStyle::ResizeUpLeftDownRight)
        );
        window.pointer_move(tr, None, cx);
        assert_eq!(
            *last_cursor.borrow(),
            Some(CursorStyle::ResizeUpRightDownLeft)
        );

        // #9: Cmd/Ctrl+Click with 1.5px micro-jitter toggles selection off instead of cloning.
        let center = {
            let c = chart.read(cx);
            let xm = 0.5
                * (c.time_to_x(bars[10].timestamp).unwrap()
                    + c.time_to_x(bars[20].timestamp).unwrap());
            let ym = 0.5
                * (c.value_to_y(&PaneId::Main, 105.0).unwrap()
                    + c.value_to_y(&PaneId::Main, 115.0).unwrap());
            point(px(xm as f32), px(ym as f32))
        };
        let ctrl = Modifiers {
            control: true,
            ..Default::default()
        };
        window.change_modifiers(ctrl, cx);
        window.pointer_down(center, MouseButton::Left, cx);
        window.pointer_move(
            point(center.x + px(1.5), center.y),
            Some(MouseButton::Left),
            cx,
        );
        window.pointer_up(point(center.x + px(1.5), center.y), MouseButton::Left, cx);
        window.change_modifiers(Modifiers::default(), cx);
        assert_eq!(shapes.borrow().len(), 1);
        assert!(!shapes.borrow().is_selected(rect_id));

        // #4 + #8: Multi-item body drag + Delete preserves pre-drag snapshots and restores multi-select on Undo.
        shapes.borrow_mut().clear();
        let (h1, h2) = {
            let mut s = shapes.borrow_mut();
            let mut h = helper.borrow_mut();
            h.clear_history();
            let (a, _) = h
                .try_add_recorded(
                    &mut s,
                    ShapeEntity::new(ShapeKind::HorizontalLine { price: 108.0 }),
                )
                .unwrap();
            let (b, _) = h
                .try_add_recorded(
                    &mut s,
                    ShapeEntity::new(ShapeKind::HorizontalLine { price: 112.0 }),
                )
                .unwrap();
            s.set_selected_ids(&[a, b]);
            (a, b)
        };
        chart.update(cx, |c, cx| {
            c.invalidate_primitives(cx);
        });
        window.render_frame(cx);
        let (p_h1, p_drag) = {
            let c = chart.read(cx);
            let x = c.time_to_x(bars[15].timestamp).unwrap();
            let y1 = c.value_to_y(&PaneId::Main, 108.0).unwrap();
            let yd = c.value_to_y(&PaneId::Main, 110.0).unwrap();
            (
                point(px(x as f32), px(y1 as f32)),
                point(px(x as f32), px(yd as f32)),
            )
        };
        window.pointer_move(p_h1, None, cx);
        let hit_cursor = *last_cursor.borrow();
        window.pointer_down(p_h1, MouseButton::Left, cx);
        window.pointer_move(p_drag, Some(MouseButton::Left), cx);
        assert!(
            helper.borrow().is_dragging(),
            "expected drag after pointer_down at {p_h1:?} (hover cursor: {hit_cursor:?})"
        );
        let del = KeyDownEvent {
            keystroke: Keystroke {
                modifiers: Modifiers::default(),
                key: "delete".to_owned(),
                key_char: None,
            },
            is_held: false,
            prefer_character_input: false,
        };
        {
            let mut s = shapes.borrow_mut();
            assert!(helper.borrow_mut().handle_key_down(&del, &mut s));
            assert!(s.is_empty());
            assert!(helper.borrow_mut().undo(&mut s));
            assert_eq!(s.len(), 2);
            assert_eq!(s.selected_ids(), &[h1, h2]);
            assert_eq!(s.get(h1).unwrap().horizontal_price(), Some(108.0));
            assert_eq!(s.get(h2).unwrap().horizontal_price(), Some(112.0));
        }

        // #4b: remove_recorded on 1 of 2 dragged items keeps remaining sibling drag active.
        window.pointer_move(p_h1, None, cx);
        let hit_cursor = *last_cursor.borrow();
        window.pointer_down(p_h1, MouseButton::Left, cx);
        window.pointer_move(p_drag, Some(MouseButton::Left), cx);
        assert!(
            helper.borrow().is_dragging(),
            "expected drag after pointer_down at {p_h1:?} (hover cursor: {hit_cursor:?})"
        );
        {
            let mut s = shapes.borrow_mut();
            assert!(helper.borrow_mut().remove_recorded(&mut s, h1).is_some());
            assert!(helper.borrow().is_dragging());
            assert!(helper.borrow_mut().undo(&mut s));
            assert_eq!(s.get(h1).unwrap().horizontal_price(), Some(108.0));
        }

        // #13: Measure overlay emits value-axis tags for collision avoidance even with show_axis_labels=false.
        struct TagSpy(Rc<RefCell<ShapesPrimitive>>, Rc<RefCell<usize>>);
        impl Primitive for TagSpy {
            fn scope(&self) -> gpui_klinechart::PrimitiveScope {
                self.0.borrow().scope()
            }
            fn layer(&self) -> gpui_klinechart::PrimitiveLayer {
                self.0.borrow().layer()
            }
            fn paint_plot(
                &self,
                _: &gpui_klinechart::PrimitivePaintContext<'_>,
                _: &mut Window,
                _: &mut gpui_kit::App,
            ) {
            }
            fn collect_value_axis_tags(
                &self,
                ctx: &gpui_klinechart::PrimitivePaintContext<'_>,
                out: &mut Vec<f64>,
            ) {
                let before = out.len();
                self.0.borrow().collect_value_axis_tags(ctx, out);
                *self.1.borrow_mut() = out.len() - before;
            }
        }
        let spy_count = Rc::new(RefCell::new(0usize));
        shapes.borrow_mut().set_show_axis_labels(false);
        shapes
            .borrow_mut()
            .set_measure_overlay(Some(MeasureOverlay::new(
                ShapeAnchor::new(bars[10].timestamp, 106.0),
                ShapeAnchor::new(bars[20].timestamp, 114.0),
                true,
            )));
        chart.update(cx, |c, cx| {
            c.try_add_primitive(Box::new(TagSpy(shapes.clone(), spy_count.clone())), cx)
                .unwrap();
        });
        window.render_frame(cx);
        let saw_tags = *spy_count.borrow();
        assert_eq!(saw_tags, 2);
    })
    .unwrap();
}

#[test]
fn shape_interaction_outcome_reports_all_batch_created_modified_deleted_ids() {
    use gpui_kit::{KeyDownEvent, Keystroke};

    let mut shapes = ShapesPrimitive::new();
    let mut helper = ShapesInteractionHelper::new();
    let id1 = shapes
        .try_add(ShapeEntity::new(ShapeKind::HorizontalLine { price: 100.0 }))
        .unwrap();
    let id2 = shapes
        .try_add(ShapeEntity::new(ShapeKind::HorizontalLine { price: 110.0 }))
        .unwrap();
    let id3 = shapes
        .try_add(ShapeEntity::new(ShapeKind::HorizontalLine { price: 120.0 }))
        .unwrap();
    shapes.set_selected_ids(&[id1, id2, id3]);

    // Multi-select nudge modifies all 3 shapes and reports all 3 in modified_ids.
    let up_ev = KeyDownEvent {
        keystroke: Keystroke::parse("up").unwrap(),
        is_held: false,
        prefer_character_input: false,
    };
    let nudge_out = helper.handle_key_down_outcome(&up_ev, &mut shapes);
    assert_eq!(nudge_out.modified_ids, vec![id1, id2, id3]);
    assert_eq!(nudge_out.modified, Some(id3));

    // Multi-select delete deletes all 3 shapes and reports all 3 in deleted_ids.
    let del_ev = KeyDownEvent {
        keystroke: Keystroke::parse("delete").unwrap(),
        is_held: false,
        prefer_character_input: false,
    };
    let del_out = helper.handle_key_down_outcome(&del_ev, &mut shapes);
    assert_eq!(del_out.deleted_ids, vec![id1, id2, id3]);
    assert_eq!(del_out.deleted, Some(id3));
    assert!(shapes.is_empty());

    // Batch undo restores all 3 shapes and reports all 3 in created_ids.
    let undo_ev = KeyDownEvent {
        keystroke: Keystroke::parse("ctrl-z").unwrap(),
        is_held: false,
        prefer_character_input: false,
    };
    let undo_out = helper.handle_key_down_outcome(&undo_ev, &mut shapes);
    assert_eq!(undo_out.created_ids.len(), 3);
    assert!(undo_out.created_ids.contains(&id1));
    assert!(undo_out.created_ids.contains(&id2));
    assert!(undo_out.created_ids.contains(&id3));

    // Multi-select duplicate creates 3 new shapes and reports all 3 in created_ids.
    let dup_ev = KeyDownEvent {
        keystroke: Keystroke::parse("ctrl-d").unwrap(),
        is_held: false,
        prefer_character_input: false,
    };
    let dup_out = helper.handle_key_down_outcome(&dup_ev, &mut shapes);
    assert_eq!(dup_out.created_ids.len(), 3);
    assert_eq!(shapes.len(), 6);
}

#[gpui_kit::test]
fn shapes_helper_magnet_snaps_via_pointer_event_without_external_bar_store(
    cx: &mut gpui_kit::TestAppContext,
) {
    use super::MagnetMode;
    use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, IntoElement, ParentElement as _, Render, Styled as _, div, point, px, size,
    };
    use gpui_klinechart::core::Bar;
    use gpui_klinechart::{KLineChart, PointerAction};
    use std::cell::RefCell;
    use std::rc::Rc;

    struct Host {
        chart: gpui_kit::Entity<KLineChart>,
    }
    impl Render for Host {
        fn render(
            &mut self,
            _window: &mut gpui_kit::Window,
            _cx: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            div().size_full().child(self.chart.clone())
        }
    }

    let bars: Vec<Bar> = (0..25)
        .map(|i| {
            let base = 100.0 + i as f64 * 2.0;
            Bar::new(
                1_000_000 + i as i64 * 60_000,
                base,
                base + 5.0,
                base - 5.0,
                base + 1.0,
                100.0,
            )
            .unwrap()
        })
        .collect();

    let shapes = Rc::new(RefCell::new(ShapesPrimitive::new()));
    let helper = Rc::new(RefCell::new(ShapesInteractionHelper::new()));
    helper
        .borrow_mut()
        .try_set_magnet_mode(MagnetMode::Strong)
        .unwrap();
    helper
        .borrow_mut()
        .set_tool(DrawingTool::HorizontalLine, &mut shapes.borrow_mut());

    let chart = cx.update(|cx| {
        let c = cx.new(|_| KLineChart::new());
        c.update(cx, |ch, cx| {
            ch.try_set_bars(&bars, 0.08, cx).unwrap();
            ch.try_add_primitive(Box::new(shapes.clone()), cx).unwrap();
        });
        c
    });

    let shapes_cb = shapes.clone();
    let helper_cb = helper.clone();
    chart.update(cx, |ch, _| {
        ch.set_on_pointer_event(Some(Rc::new(move |ev| {
            // Deliberately pass `store = None` to prove magnet snapping works via
            // `ChartPointerEvent::nearest_bar()` with zero shadow BarStore!
            let mut s = shapes_cb.borrow_mut();
            let mut h = helper_cb.borrow_mut();
            h.handle_pointer_event_outcome(ev, &mut s, None, None)
                .action
        })));
    });

    let win_chart = chart.clone();
    let win: gpui_kit::AnyWindowHandle = cx
        .open_window(size(px(640.0), px(360.0)), move |_, _| Host {
            chart: win_chart,
        })
        .into();

    win.update(cx, |_, window, cx| {
        window.render_frame(cx);
        let x = chart.read(cx).time_to_x(bars[12].timestamp).unwrap();
        // Aim slightly off the high price (within the bar's range); strong magnet must snap to exact OHLC.
        let y = chart
            .read(cx)
            .value_to_y(&PaneId::Main, bars[12].high - 0.3)
            .unwrap();
        window.pointer_down(
            point(px(x as f32), px(y as f32)),
            gpui_kit::MouseButton::Left,
            cx,
        );
    })
    .unwrap();

    let s = shapes.borrow();
    assert_eq!(s.len(), 1);
    let entity = s.get(s.ids()[0]).unwrap();
    let expected_ohlc = [bars[12].open, bars[12].high, bars[12].low, bars[12].close];
    match &entity.kind {
        ShapeKind::HorizontalLine { price } => {
            assert!(
                expected_ohlc.iter().any(|&p| (p - *price).abs() <= 1e-9),
                "expected snapped OHLC price from {:?}, got {price}",
                expected_ohlc
            );
        }
        other => panic!("expected HorizontalLine, got {other:?}"),
    }
    let _ = PointerAction::Propagate;
}

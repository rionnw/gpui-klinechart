use super::*;

#[test]
fn runtime_reports_errors_without_corrupting_state() {
    let mut runtime = ChartRuntime::new();
    assert_eq!(
        runtime.try_autoscale_panes(0.1),
        Err(ChartError::Model(ChartModelError::EmptyStore))
    );

    let initial_bars = [bar(0, 10.0)];
    runtime.try_set_bars(&initial_bars, 0.0).unwrap();
    assert_eq!(
        runtime.try_set_bars(&[bar(0, 20.0)], -1.0),
        Err(ChartError::Model(ChartModelError::InvalidPadding {
            value: -1.0
        }))
    );
    // Rejected padding leaves existing bars untouched.
    assert_eq!(runtime.model.store().len(), 1);
    assert_eq!(runtime.model.store().last().unwrap().close, 10.0);

    assert_eq!(
        runtime.try_upsert_last(bar(0, 11.0)).unwrap(),
        LastUpdate::Updated(0)
    );
    assert_eq!(runtime.model.store().last().unwrap().close, 11.0);
}

#[test]
fn runtime_handles_pan_zoom_and_cursor_geometry() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(100.0), px(50.0)),
        size(px(800.0), px(600.0)),
    ));
    assert_eq!(
        runtime.local_from_window(point(px(130.0), px(80.0))),
        Some((30.0, 30.0))
    );
    let (plot_x, plot_y, plot_w, plot_h) = runtime.plot_area().unwrap();
    let plot_right = plot_x + plot_w;
    let plot_bottom = plot_y + plot_h;
    assert_eq!(
        runtime.axis_pane_at((plot_right + 4.0, plot_y + 10.0)),
        Some(0)
    );
    assert_eq!(runtime.axis_pane_at((5.0, 5.0)), None);
    assert!(runtime.point_in_time_axis((plot_x + 10.0, plot_bottom + 5.0)));

    let bars: Vec<Bar> = (0..100).map(|i| bar(i, 100.0 + i as f64 * 0.1)).collect();
    runtime.try_set_bars(&bars, 0.0).unwrap();
    // Default spacing is 6px and default right_offset is 5; dragging right by 18px scrolls 3 bars into history.
    runtime.pan_by_pixels(18.0);
    assert!((runtime.model.time_scale().right_offset() - 2.0).abs() < 1e-9);
    let spacing_before = runtime.model.time_scale().bar_spacing();
    let plot_left = runtime.plot_area().unwrap().0;
    assert!(runtime.zoom_time_around(plot_left + 100.0, 1.0));
    assert!(runtime.model.time_scale().bar_spacing() > spacing_before);
    for _ in 0..20 {
        runtime.zoom_time_around(plot_left + 100.0, 3.0);
    }
    let zoomed_in = runtime.model.time_scale().bar_spacing();
    let max_spacing = plot_w * 0.5;
    assert!(zoomed_in > spacing_before && zoomed_in <= max_spacing + 1e-9);
    for _ in 0..80 {
        runtime.zoom_time_around(plot_left + 100.0, -3.0);
    }
    let zoomed_out = runtime.model.time_scale().bar_spacing();
    assert!(zoomed_out < zoomed_in && zoomed_out >= 0.005 - 1e-9);

    // Hover zones choose axis resize cursors, crosshair in the plot, and
    // vertical-axis zoom around the range center.
    let (plot_x, plot_y, plot_w, plot_h) = runtime.plot_area().unwrap();
    let plot_right = plot_x + plot_w;
    runtime.pointer.cursor_local = Some((30.0, 30.0));
    assert_eq!(runtime.cursor_style(), gpui_kit::CursorStyle::Crosshair);
    runtime.pointer.cursor_local = Some((plot_right + 4.0, plot_y + 10.0));
    assert_eq!(runtime.cursor_style(), gpui_kit::CursorStyle::ResizeUpDown);
    runtime.pointer.cursor_local = Some((plot_x + 10.0, plot_y + plot_h + 5.0));
    assert_eq!(
        runtime.cursor_style(),
        gpui_kit::CursorStyle::ResizeLeftRight
    );
    runtime.pointer.cursor_local = None;
    assert_eq!(runtime.cursor_style(), gpui_kit::CursorStyle::Arrow);

    let (before_min, before_max) = (runtime.panes[0].scale.min(), runtime.panes[0].scale.max());
    assert!(runtime.zoom_main_value_axis(0.5));
    let (after_min, after_max) = (runtime.panes[0].scale.min(), runtime.panes[0].scale.max());
    assert!((after_max - after_min) < (before_max - before_min));
    assert!((after_min + after_max - before_min - before_max).abs() < 1e-9);
}

#[test]
fn runtime_routes_press_move_and_double_click_by_zone() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let (plot_x, plot_y, plot_w, plot_h) = runtime.plot_area().unwrap();
    let plot_right = plot_x + plot_w;
    let plot_bottom = plot_y + plot_h;
    let plot_point = (plot_x + 100.0, plot_y + 100.0);
    let price_axis_point = (plot_right + 4.0, plot_y + 100.0);
    let time_axis_point = (plot_x + 100.0, plot_bottom + 5.0);
    let bars: Vec<Bar> = (0..100).map(|i| bar(i, 100.0 + i as f64 * 0.1)).collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();

    assert!(!runtime.begin_pointer_press((-5.0, 5.0), 1, 0.0));
    assert!(runtime.pointer.drag.is_none());

    // Plot drag waits for deadzone before showing ClosedHand and panning.
    assert!(runtime.begin_pointer_press(plot_point, 1, 0.0));
    assert!(matches!(runtime.pointer.drag, ActiveDrag::PanTime { .. }));
    assert_eq!(runtime.cursor_style(), CursorStyle::Crosshair);
    assert!(runtime.pointer_move((plot_point.0 + 18.0, plot_point.1 + 15.0), 10.0));
    assert_eq!(runtime.cursor_style(), CursorStyle::ClosedHand);
    assert!(
        (runtime.model.time_scale().right_offset() - (DEFAULT_RIGHT_OFFSET - 3.0)).abs() < 1e-9
    );
    assert!(!runtime.pointer_release(Some(plot_point.0 + 18.0), 20.0, true));
    assert!(runtime.pointer.drag.is_none());
    assert_eq!(runtime.cursor_style(), CursorStyle::Crosshair);

    // Dragging up on the price axis stretches the meant range and pauses auto.
    let before_span = runtime.panes[0].scale.max() - runtime.panes[0].scale.min();
    assert!(runtime.begin_pointer_press(price_axis_point, 1, 0.0));
    assert!(matches!(
        runtime.pointer.drag,
        ActiveDrag::ScaleValue { .. }
    ));
    assert_eq!(runtime.cursor_style(), CursorStyle::ResizeUpDown);
    assert!(runtime.pointer_move((price_axis_point.0, price_axis_point.1 - 40.0), 10.0));
    assert!(!runtime.panes[0].auto_scale);
    let after_span = runtime.panes[0].scale.max() - runtime.panes[0].scale.min();
    assert!(after_span < before_span);
    assert!(!runtime.pointer_release(Some(price_axis_point.0), 20.0, true));
    assert!(runtime.pointer.drag.is_none());

    // Dragging left on the time axis stretches bars around the press anchor.
    let spacing_before = runtime.model.time_scale().bar_spacing();
    assert!(runtime.begin_pointer_press(time_axis_point, 1, 0.0));
    assert!(matches!(runtime.pointer.drag, ActiveDrag::ScaleTime { .. }));
    assert_eq!(runtime.cursor_style(), CursorStyle::ResizeLeftRight);
    assert!(runtime.pointer_move((time_axis_point.0 - 100.0, time_axis_point.1), 10.0));
    assert!(runtime.model.time_scale().bar_spacing() > spacing_before);
    assert!(!runtime.pointer_release(Some(time_axis_point.0 - 100.0), 20.0, true));
    assert!(runtime.pointer.drag.is_none());

    // Double-click time axis restores default spacing/offset.
    runtime
        .model
        .time_scale_mut()
        .try_set_bar_spacing(30.0)
        .unwrap();
    runtime
        .model
        .time_scale_mut()
        .try_set_right_offset(-10.0)
        .unwrap();
    assert!(runtime.handle_double_click(time_axis_point));
    assert_eq!(
        runtime.model.time_scale().bar_spacing(),
        DEFAULT_BAR_SPACING
    );
    assert_eq!(
        runtime.model.time_scale().right_offset(),
        DEFAULT_RIGHT_OFFSET
    );
    assert!(runtime.pointer.drag.is_none());

    // Double-click price axis re-enables automatic price fitting.
    runtime.zoom_main_value_axis(0.5);
    assert!(!runtime.panes[0].auto_scale);
    assert!(runtime.handle_double_click(price_axis_point));
    assert!(runtime.panes[0].auto_scale);
    assert!(runtime.pointer.drag.is_none());

    // Double-click empty plot fits all bars and resets automatic price fit.
    runtime
        .model
        .time_scale_mut()
        .try_set_bar_spacing(30.0)
        .unwrap();
    runtime
        .model
        .time_scale_mut()
        .try_set_right_offset(-10.0)
        .unwrap();
    runtime.zoom_main_value_axis(0.5);
    assert!(runtime.handle_double_click(plot_point));
    assert!(
        (runtime.model.time_scale().bar_spacing() - plot_w / (100.0 + DEFAULT_RIGHT_OFFSET)).abs()
            < 1e-9
    );
    assert_eq!(
        runtime.model.time_scale().right_offset(),
        DEFAULT_RIGHT_OFFSET
    );
    assert!(runtime.panes[0].auto_scale);
    assert!(runtime.pointer.drag.is_none());
}

#[test]
fn runtime_scroll_zooms_price_center_and_time_anchors_and_plot_pans() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let (plot_x, plot_y, plot_w, plot_h) = runtime.plot_area().unwrap();
    let plot_right = plot_x + plot_w;
    let plot_bottom = plot_y + plot_h;
    let plot_point = (plot_x + 200.0, plot_y + 200.0);
    let price_axis_point = (plot_right + 4.0, plot_y + 100.0);
    let time_axis_point = (plot_x + 200.0, plot_bottom + 5.0);
    let bars: Vec<Bar> = (0..100).map(|i| bar(i, 100.0 + i as f64 * 0.1)).collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();

    let before_min = runtime.panes[0].scale.min();
    let before_max = runtime.panes[0].scale.max();
    let before_center = (before_min + before_max) * 0.5;
    let before_span = before_max - before_min;
    assert!(runtime.scroll_wheel(Some(price_axis_point), 0.0, 60.0, false));
    assert!(!runtime.panes[0].auto_scale);
    let after_min = runtime.panes[0].scale.min();
    let after_max = runtime.panes[0].scale.max();
    assert!((after_max - after_min) < before_span);
    assert!(((after_min + after_max) * 0.5 - before_center).abs() < 1e-9);

    // Horizontal wheel over the price axis is ignored.
    let span_after_price_wheel = after_max - after_min;
    assert!(!runtime.scroll_wheel(Some(price_axis_point), 60.0, 0.0, false));
    assert!(
        ((runtime.panes[0].scale.max() - runtime.panes[0].scale.min()) - span_after_price_wheel)
            .abs()
            < 1e-9
    );

    // Vertical wheel over the time axis zooms horizontally around cursor X.
    let spacing_before = runtime.model.time_scale().bar_spacing();
    assert!(runtime.scroll_wheel(Some(time_axis_point), 0.0, 38.0, false));
    let spacing_after_vertical = runtime.model.time_scale().bar_spacing();
    assert!((spacing_after_vertical - spacing_before * 1.1).abs() < 1e-9);

    // Horizontal trackpad swipe left on the time axis stretches like wheel up.
    assert!(runtime.scroll_wheel(Some(time_axis_point), -38.0, 0.0, false));
    let spacing_after_swipe = runtime.model.time_scale().bar_spacing();
    assert!((spacing_after_swipe - spacing_after_vertical * 1.1).abs() < 1e-9);

    // Plot horizontal scroll pans time; vertical wheel zooms time.
    let offset_before = runtime.model.time_scale().right_offset();
    assert!(runtime.scroll_wheel(Some(plot_point), 20.0, 0.0, false));
    assert!(
        (runtime.model.time_scale().right_offset() - (offset_before - 20.0 / spacing_after_swipe))
            .abs()
            < 1e-9
    );
    let spacing_before_plot_zoom = runtime.model.time_scale().bar_spacing();
    assert!(runtime.scroll_wheel(Some(plot_point), 0.0, 38.0, false));
    assert!(
        (runtime.model.time_scale().bar_spacing() - spacing_before_plot_zoom * 1.1).abs() < 1e-9
    );
}

#[test]
fn runtime_manual_price_drag_pans_vertically_and_kinetic_pan_continues() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let (plot_x, plot_y, _, _) = runtime.plot_area().unwrap();
    let bars: Vec<Bar> = (0..100).map(|i| bar(i, 100.0 + i as f64 * 0.1)).collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();

    runtime.zoom_main_value_axis(0.5);
    let before_min = runtime.panes[0].scale.min();
    let before_max = runtime.panes[0].scale.max();
    let start = (plot_x + 200.0, plot_y + 200.0);
    assert!(runtime.begin_pointer_press(start, 1, 0.0));
    assert!(runtime.pointer_move((start.0, start.1 + 30.0), 10.0));
    assert!(!runtime.panes[0].auto_scale);
    assert!(runtime.panes[0].scale.min() > before_min);
    assert!(runtime.panes[0].scale.max() > before_max);
    assert_eq!(
        runtime.model.time_scale().right_offset(),
        DEFAULT_RIGHT_OFFSET
    );
    assert!(!runtime.pointer_release(Some(start.0), 20.0, true));

    // Plot horizontal drag release spawns damped kinetic scrolling.
    runtime.try_reset_pane_scale(&PaneId::Main, 0.07).unwrap();
    runtime
        .model
        .time_scale_mut()
        .try_set_right_offset(0.0)
        .unwrap();
    assert!(runtime.begin_pointer_press(start, 1, 0.0));
    assert!(runtime.pointer_move((start.0 + 20.0, start.1), 10.0));
    assert!(runtime.pointer_move((start.0 + 60.0, start.1), 20.0));
    let offset_at_release = runtime.model.time_scale().right_offset();
    assert!((offset_at_release + 60.0 / DEFAULT_BAR_SPACING).abs() < 1e-9);
    assert!(runtime.pointer_release(Some(start.0 + 60.0), 25.0, false));
    assert!(runtime.pointer.drag.is_none());
    assert!(runtime.step_kinetic(41.0));
    assert!(runtime.model.time_scale().right_offset() < offset_at_release);
    assert!(!runtime.step_kinetic(100_000.0));
}

#[test]
fn runtime_view_filter_maps_bars_fits_view_and_keeps_source_data() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let mut bars: Vec<Bar> = (0..10).map(|i| bar(i * 10, 100.0 + i as f64)).collect();
    bars[9] = Bar::new(90, 1000.0, 2000.0, 1000.0, 1000.0, 10.0).unwrap();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    runtime.zoom_main_value_axis(0.5);
    assert!(!runtime.panes[0].auto_scale);

    assert!(
        runtime
            .try_set_view_time_ranges(&[(10, 40), (30, 60)])
            .is_ok()
    );
    assert_eq!(runtime.model.store().len(), 10);
    assert_eq!(runtime.model.view_len(), 5);
    assert_eq!(runtime.model.view_time_ranges(), Some(&[(10, 60)][..]));
    assert_eq!(runtime.model.view_timestamp(0), Some(10));
    assert_eq!(runtime.model.view_timestamp(4), Some(50));
    assert_eq!(runtime.model.view_last_bar().unwrap().timestamp, 50);
    assert_eq!(runtime.model.view_len(), 5);
    assert!(runtime.panes[0].auto_scale);
    assert!(runtime.panes[0].scale.max() < 500.0);
    let plot_w = runtime.plot_area().unwrap().2;
    assert!(
        (runtime.model.time_scale().bar_spacing() - plot_w / (5.0 + DEFAULT_RIGHT_OFFSET)).abs()
            < 1e-9
    );
    assert_eq!(
        runtime.model.time_scale().right_offset(),
        DEFAULT_RIGHT_OFFSET
    );
    assert!(runtime.pointer.drag.is_none());
    assert!(runtime.pointer.cursor_local.is_none());

    // Invalid filter is rejected without changing the existing view.
    assert_eq!(
        runtime.try_set_view_time_ranges(&[(0, 20), (50, 50)]),
        Err(ChartError::Model(ChartModelError::InvalidTimeRange {
            index: 1,
            start: 50,
            end: 50,
        }))
    );
    assert_eq!(runtime.model.view_time_ranges(), Some(&[(10, 60)][..]));
    assert_eq!(runtime.model.view_len(), 5);

    // Source data updates keep the filter and mapping cache consistent.
    runtime
        .model
        .store_mut()
        .try_append(bar(100, 200.0))
        .unwrap();
    assert_eq!(runtime.model.view_len(), 5);
    runtime.try_upsert_last(bar(100, 210.0)).unwrap();
    assert_eq!(runtime.model.view_len(), 5);
    assert_eq!(runtime.model.view_len(), 5);
    assert_eq!(runtime.model.store().len(), 11);

    runtime.clear_view_time_ranges();
    assert_eq!(runtime.model.view_len(), 11);
    assert_eq!(runtime.model.view_time_ranges(), None);
    assert_eq!(runtime.model.view_len(), 11);
    assert_eq!(
        runtime.model.time_scale().right_offset(),
        DEFAULT_RIGHT_OFFSET
    );

    // Empty filter yields an empty view; set_bars must not leak EmptyView.
    runtime.try_set_view_time_ranges(&[]).unwrap();
    assert_eq!(runtime.model.view_len(), 0);
    runtime.try_set_bars(&[bar(100, 50.0)], 0.07).unwrap();
    assert_eq!(runtime.model.store().len(), 1);
    assert_eq!(runtime.model.view_len(), 0);
    assert!(runtime.try_autoscale_panes(0.07).is_err());
}

#[test]
fn runtime_pan_clamp_keeps_oldest_bar_visible_and_kinetic_stops_at_edge() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..4).map(|i| bar(i, 10.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.0).unwrap();
    runtime.pan_by_pixels(10_000.0);
    // With 4 bars (base = 3) and MIN_VISIBLE_BARS_COUNT = 2, min_right_offset = -3 - 1 + 2 = -2.
    assert_eq!(runtime.model.time_scale().right_offset(), -2.0);
    assert!(!runtime.pan_by_pixels(10.0));
    assert_eq!(runtime.model.time_scale().right_offset(), -2.0);
}

#[test]
fn runtime_anchored_scaling_caps_extreme_zoom_out() {
    assert_eq!(
        scaled_range_anchored(0.0, 100.0, 0.0, Some(0.0), 1e300),
        Some((0.0, 1e12))
    );
    let (low, high) = scaled_range_anchored(-50.0, 50.0, 0.0, None, 1e300).unwrap();
    assert!(low.is_finite() && high.is_finite());
    assert!(high <= 1e12);
    assert!(low >= -1e12);
    assert!(scaled_range_anchored(0.0, 100.0, 0.0, Some(0.0), 1e-300).is_some());
}

#[test]
fn runtime_time_axis_drag_zoom_snapshot_prevents_anchor_drift_after_boundary_hit() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..200)
        .map(|i| bar(i * 60, 100.0 + i as f64 * 0.1))
        .collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    runtime.try_set_bar_spacing(10.0).unwrap();
    runtime.try_set_right_offset(-40.0).unwrap();

    let (plot_x, plot_y, plot_w, plot_h) = runtime.plot_area().unwrap();
    let start = (plot_x + plot_w * 0.5, plot_y + plot_h + 10.0);
    let initial_spacing = runtime.model.time_scale().bar_spacing();
    let initial_offset = runtime.model.time_scale().right_offset();

    assert!(runtime.begin_pointer_press(start, 1, 0.0));
    // Drag far right to hit extreme zoom-out / offset clamping, then drag back to start.
    assert!(runtime.pointer_move((start.0 + 3_000.0, start.1), 10.0));
    assert!(runtime.pointer_move((start.0, start.1), 20.0));
    assert!((runtime.model.time_scale().bar_spacing() - initial_spacing).abs() < 1e-9);
    assert!((runtime.model.time_scale().right_offset() - initial_offset).abs() < 1e-9);
    let _ = runtime.pointer_release(Some(start.0), 30.0, true);
}

#[test]
fn runtime_zoom_respects_right_bar_stays_on_scroll_and_edge_locks() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::with_options(ChartOptions {
        right_bar_stays_on_scroll: true,
        fix_right_edge: true,
        ..Default::default()
    });
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..200)
        .map(|i| bar(i * 60, 100.0 + i as f64 * 0.1))
        .collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    // fix_right_edge clamps default_right_offset (5.0) to 0.0.
    assert_eq!(runtime.model.time_scale().right_offset(), 0.0);

    let (plot_x, _, _, _) = runtime.plot_area().unwrap();
    assert!(runtime.zoom_time_around(plot_x + 50.0, 2.0));
    // right_bar_stays_on_scroll keeps right_offset pinned even when zooming near the left edge.
    assert_eq!(runtime.model.time_scale().right_offset(), 0.0);

    // Enabling both fix_left_edge and fix_right_edge locks min_bar_spacing to plot_w / total_bars.
    runtime
        .try_set_options(ChartOptions {
            fix_left_edge: true,
            fix_right_edge: true,
            ..Default::default()
        })
        .unwrap();
    let (_, _, plot_w, _) = runtime.plot_area().unwrap();
    let expected_min = plot_w / 200.0;
    runtime.try_set_bar_spacing(0.1).unwrap();
    assert!((runtime.model.time_scale().bar_spacing() - expected_min).abs() < 1e-9);
    assert_eq!(runtime.model.time_scale().right_offset(), 0.0);
}

#[test]
fn runtime_resize_lock_visible_time_range_and_live_append_preservation() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::with_options(ChartOptions {
        lock_visible_time_range_on_resize: true,
        ..Default::default()
    });
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(500.0), px(400.0)),
    ));
    let bars: Vec<Bar> = (0..200)
        .map(|i| bar(i * 60, 100.0 + i as f64 * 0.1))
        .collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    let before_range = runtime.visible_logical_range().unwrap();
    let before_spacing = runtime.model.time_scale().bar_spacing();

    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(900.0), px(400.0)),
    ));
    let after_range = runtime.visible_logical_range().unwrap();
    assert!(runtime.model.time_scale().bar_spacing() > before_spacing);
    assert!((after_range.0 - before_range.0).abs() < 1e-6);
    assert!((after_range.1 - before_range.1).abs() < 1e-6);

    // Scroll back into history so the newest bar is off-screen; live append
    // must decrement right_offset so visible bars stay pinned.
    runtime.try_set_bar_spacing(10.0).unwrap();
    runtime.try_set_right_offset(-120.0).unwrap();
    let visible_before = runtime.visible_time_range().unwrap();
    runtime.try_append(bar(200 * 60, 120.0)).unwrap();
    assert_eq!(runtime.model.time_scale().right_offset(), -121.0);
    assert_eq!(runtime.visible_time_range().unwrap(), visible_before);

    // When shift_visible_range_on_new_bar is false, even while viewing realtime
    // the visible bars stay pinned on new bar arrival.
    runtime
        .try_set_options(ChartOptions {
            shift_visible_range_on_new_bar: false,
            ..Default::default()
        })
        .unwrap();
    runtime.scroll_to_realtime();
    let offset_before = runtime.model.time_scale().right_offset();
    runtime.try_upsert_last(bar(201 * 60, 121.0)).unwrap();
    assert_eq!(
        runtime.model.time_scale().right_offset(),
        offset_before - 1.0
    );
}

#[test]
fn runtime_programmatic_range_and_scroll_apis_match_reference() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..100).map(|i| bar(i * 60, 100.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();

    runtime
        .try_set_visible_time_range(20 * 60, 40 * 60)
        .unwrap();
    let (from_ts, to_ts) = runtime.visible_time_range().unwrap();
    assert!(from_ts <= 20 * 60);
    assert!(to_ts >= 40 * 60);
    let (logical_from, logical_to) = runtime.visible_logical_range().unwrap();
    assert!((logical_from - 19.5).abs() < 1e-9);
    assert!((logical_to - 40.5).abs() < 1e-9);
    let plot_w = runtime.plot_area().unwrap().2;
    assert!((runtime.model.time_scale().bar_spacing() - plot_w / 22.0).abs() < 1e-9);

    // scroll_to_time_preserving_zoom keeps bar_spacing unchanged while centering target timestamp.
    let spacing_before = runtime.model.time_scale().bar_spacing();
    assert!(runtime.scroll_to_time_preserving_zoom(60 * 60));
    assert_eq!(runtime.model.time_scale().bar_spacing(), spacing_before);
    let (from_ts, to_ts) = runtime.visible_time_range().unwrap();
    assert!(from_ts <= 60 * 60 && to_ts >= 60 * 60);

    // scroll_to_realtime restores default_right_offset while keeping bar_spacing unchanged.
    runtime.scroll_to_realtime();
    assert_eq!(runtime.model.time_scale().bar_spacing(), spacing_before);
    assert_eq!(
        runtime.model.time_scale().right_offset(),
        DEFAULT_RIGHT_OFFSET
    );
}

#[test]
fn runtime_visible_time_range_uses_containing_bars_for_cross_timeframe_inputs() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..24)
        .map(|i| bar(i * 3600, 100.0 + i as f64 * 0.5))
        .collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();

    // [05:15, 08:45] resolves to containing 1h bars [5, 8] (logical [4.5, 8.5]).
    runtime
        .try_set_visible_time_range(5 * 3600 + 900, 8 * 3600 + 2700)
        .unwrap();
    let (logical_from, logical_to) = runtime.visible_logical_range().unwrap();
    assert!(
        (logical_from - 4.5).abs() < 1e-9,
        "expected logical_from=4.5, got {logical_from}"
    );
    assert!(
        (logical_to - 8.5).abs() < 1e-9,
        "expected logical_to=8.5, got {logical_to}"
    );

    // Intra-hour [05:15, 05:45] resolves both endpoints to containing bar 5.
    runtime
        .try_set_visible_time_range(5 * 3600 + 900, 5 * 3600 + 2700)
        .unwrap();
    let (logical_from, logical_to) = runtime.visible_logical_range().unwrap();
    assert!(logical_from <= 5.0 && logical_to >= 5.0);
    let center = (logical_from + logical_to) * 0.5;
    assert!(
        (center - 5.0).abs() < 1e-6,
        "expected intra-hour range centered near bar 5, got {center}"
    );
    let (vis_from, vis_to) = runtime.visible_time_range().unwrap();
    assert!(vis_from <= 5 * 3600 && vis_to >= 5 * 3600);

    // Before-start / after-end clamps cleanly to [0, 23].
    runtime
        .try_set_visible_time_range(-1000, 100 * 3600)
        .unwrap();
    let (logical_from, logical_to) = runtime.visible_logical_range().unwrap();
    assert!((logical_from - (-0.5)).abs() < 1e-9);
    assert!((logical_to - 23.5).abs() < 1e-9);
}

#[test]
fn try_set_visible_time_range_rejects_inverted_and_extreme_bounds_atomically() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..50).map(|i| bar(i * 60, 100.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    runtime
        .try_set_visible_time_range(10 * 60, 30 * 60)
        .unwrap();
    let before = runtime.viewport_snapshot();

    // Start kinetic pan state and verify invalid range returns error without resetting kinetic or viewport.
    let (plot_x, plot_y, _, _) = runtime.plot_area().unwrap();
    let start = (plot_x + 200.0, plot_y + 200.0);
    assert!(runtime.begin_pointer_press(start, 1, 0.0));
    assert!(runtime.pointer_move((start.0 + 30.0, start.1), 10.0));
    assert!(runtime.pointer_move((start.0 + 80.0, start.1), 20.0));
    assert!(runtime.pointer_release(Some(start.0 + 80.0), 25.0, false));
    let before_after_drag = runtime.viewport_snapshot();
    assert_ne!(before_after_drag, before);

    // Extreme (i64::MAX, i64::MIN) must NOT overflow or panic.
    let extreme = runtime.try_set_visible_time_range(i64::MAX, i64::MIN);
    assert_eq!(
        extreme,
        Err(ChartError::InvalidTimeRange {
            from: i64::MAX,
            to: i64::MIN,
        })
    );
    assert_eq!(runtime.viewport_snapshot(), before_after_drag);

    // Ordinary inverted range returns InvalidTimeRange and preserves kinetic scroll state.
    let rev = runtime.try_set_visible_time_range(500, 100);
    assert_eq!(
        rev,
        Err(ChartError::InvalidTimeRange { from: 500, to: 100 })
    );
    assert_eq!(runtime.viewport_snapshot(), before_after_drag);
    assert!(runtime.step_kinetic(41.0));
}

#[test]
fn handle_scroll_and_scale_options_validate_and_gate_interactions() {
    use crate::options::{HandleScaleOptions, HandleScrollOptions};
    use gpui_kit::{Bounds, point, px, size};

    for bad_damping in [0.0, 1.0, -0.5, f64::NAN, f64::INFINITY] {
        assert!(matches!(
            ChartOptions::default()
                .with_handle_scroll(
                    HandleScrollOptions::default().with_kinetic_damping(bad_damping)
                )
                .validate(),
            Err(ChartError::InvalidOption {
                field: "handle_scroll.kinetic_damping",
                ..
            })
        ));
    }
    for bad_deadzone in [-0.1, f64::NAN, f64::INFINITY] {
        assert!(matches!(
            ChartOptions::default()
                .with_handle_scroll(
                    HandleScrollOptions::default().with_drag_deadzone_px(bad_deadzone)
                )
                .validate(),
            Err(ChartError::InvalidOption {
                field: "handle_scroll.drag_deadzone_px",
                ..
            })
        ));
    }

    let mut runtime = ChartRuntime::with_options(
        ChartOptions::default()
            .with_handle_scroll(
                HandleScrollOptions::default()
                    .with_dominant_axis_lock(true)
                    .with_drag_deadzone_px(3.0),
            )
            .with_handle_scale(
                HandleScaleOptions::default().with_wheel_zoom_requires_modifier(true),
            ),
    );
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let (plot_x, plot_y, plot_w, plot_h) = runtime.plot_area().unwrap();
    let plot_point = (plot_x + 200.0, plot_y + 200.0);
    let bars: Vec<Bar> = (0..100).map(|i| bar(i, 100.0 + i as f64 * 0.1)).collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();

    // Diagonal scroll with dominant_axis_lock: horizontal dominates -> pan only.
    let ro0 = runtime.model.time_scale().right_offset();
    let sp0 = runtime.model.time_scale().bar_spacing();
    assert!(runtime.scroll_wheel(Some(plot_point), 30.0, 10.0, true));
    assert!(runtime.model.time_scale().right_offset() < ro0);
    assert_eq!(runtime.model.time_scale().bar_spacing(), sp0);

    // Vertical dominates without modifier -> blocked by wheel_zoom_requires_modifier.
    let ro1 = runtime.model.time_scale().right_offset();
    assert!(!runtime.scroll_wheel(Some(plot_point), 10.0, 30.0, false));
    assert_eq!(runtime.model.time_scale().right_offset(), ro1);
    assert_eq!(runtime.model.time_scale().bar_spacing(), sp0);

    // Vertical dominates WITH modifier -> zoom only (pin right bar to verify dx=10 did not pan).
    runtime.options.right_bar_stays_on_scroll = true;
    assert!(runtime.scroll_wheel(Some(plot_point), 10.0, 30.0, true));
    assert_eq!(runtime.model.time_scale().right_offset(), ro1);
    assert!(runtime.model.time_scale().bar_spacing() > sp0);

    // Disabling dominant_axis_lock allows simultaneous pan + zoom.
    runtime.options.handle_scroll.dominant_axis_lock = false;
    let ro2 = runtime.model.time_scale().right_offset();
    let sp2 = runtime.model.time_scale().bar_spacing();
    assert!(runtime.scroll_wheel(Some(plot_point), 20.0, 20.0, true));
    assert!(runtime.model.time_scale().right_offset() < ro2);
    assert!(runtime.model.time_scale().bar_spacing() > sp2);

    // Axis wheel flags gate axis zooming independently.
    let time_pt = (plot_x + 200.0, plot_y + plot_h + 6.0);
    let price_pt = (plot_x + plot_w + 6.0, plot_y + 100.0);
    runtime.options.handle_scale.axis_wheel_time = false;
    assert!(!runtime.scroll_wheel(Some(time_pt), 0.0, 40.0, true));
    runtime.options.handle_scale.axis_wheel_price = false;
    assert!(!runtime.scroll_wheel(Some(price_pt), 0.0, 40.0, true));

    // Drag deadzone hysteresis: <= 3px does not shift bars or start kinetic.
    let ro3 = runtime.model.time_scale().right_offset();
    assert!(runtime.begin_pointer_press(plot_point, 1, 0.0));
    let _ = runtime.pointer_move((plot_point.0 + 2.0, plot_point.1), 5.0);
    assert_eq!(runtime.model.time_scale().right_offset(), ro3);
    assert!(!runtime.pointer_release(Some(plot_point.0 + 2.0), 10.0, false));

    // Crossing > 3px engages and pans cleanly from press origin, and starts kinetic.
    assert!(runtime.begin_pointer_press(plot_point, 1, 0.0));
    let _ = runtime.pointer_move((plot_point.0 + 30.0, plot_point.1), 10.0);
    assert!(runtime.model.time_scale().right_offset() < ro3);
    assert!(runtime.pointer_release(Some(plot_point.0 + 30.0), 15.0, false));

    // kinetic = false suppresses coasting even after a fast drag.
    runtime.options.handle_scroll.kinetic = false;
    assert!(runtime.begin_pointer_press(plot_point, 1, 0.0));
    let _ = runtime.pointer_move((plot_point.0 + 40.0, plot_point.1), 10.0);
    assert!(!runtime.pointer_release(Some(plot_point.0 + 40.0), 15.0, false));

    // drag_deadzone_px = 0.0 pans immediately on a 1px drag.
    runtime.options.handle_scroll.drag_deadzone_px = 0.0;
    let ro4 = runtime.model.time_scale().right_offset();
    assert!(runtime.begin_pointer_press(plot_point, 1, 0.0));
    assert!(runtime.pointer_move((plot_point.0 + 1.0, plot_point.1), 10.0));
    assert!(runtime.model.time_scale().right_offset() < ro4);
    let _ = runtime.pointer_release(Some(plot_point.0 + 1.0), 20.0, true);
}

#[test]
fn exponential_axis_scaling_keyboard_nav_cursor_override_and_left_vertical_pan() {
    use crate::pane::ValueScaleId;
    use gpui_kit::{Bounds, MouseButton, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..100).map(|i| bar(i, 100.0 + i as f64 * 0.1)).collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();

    // Symmetric exponential scaling: up 40px then down 40px restores span.
    let (plot_x, plot_y, _, _) = runtime.plot_area().unwrap();
    let snap = runtime.pane_drag_snapshot(0, plot_y + 200.0).unwrap();
    let init_span = snap.max - snap.min;
    assert!(runtime.scale_pane_value_to(
        0,
        &ValueScaleId::Right,
        snap.start_y,
        snap.min,
        snap.max,
        snap.start_y - 40.0
    ));
    let up_span = runtime.panes[0].scale.max() - runtime.panes[0].scale.min();
    assert!(up_span < init_span);
    assert!(runtime.scale_pane_value_to(
        0,
        &ValueScaleId::Right,
        snap.start_y,
        snap.min,
        snap.max,
        snap.start_y + 40.0
    ));
    let down_span = runtime.panes[0].scale.max() - runtime.panes[0].scale.min();
    assert!(down_span > init_span);
    assert!(((up_span / init_span) * (down_span / init_span) - 1.0).abs() < 1e-9);

    // Keyboard PageUp/PageDown, 0, Alt+R.
    runtime.fit_content();
    let sp_fit = runtime.model.time_scale().bar_spacing();
    runtime.try_set_bar_spacing(15.0).unwrap();
    let ro_before = runtime.model.time_scale().right_offset();
    assert!(runtime.handle_key_navigation("pageup", false, false));
    assert!(runtime.model.time_scale().right_offset() < ro_before);
    assert!(runtime.handle_key_navigation("pagedown", false, false));
    assert!((runtime.model.time_scale().right_offset() - ro_before).abs() < 1e-9);
    assert!(runtime.handle_key_navigation("0", false, false));
    assert!((runtime.model.time_scale().bar_spacing() - sp_fit).abs() < 1e-9);
    runtime.try_set_bar_spacing(15.0).unwrap();
    assert!(!runtime.handle_key_navigation("r", false, false));
    assert!(!runtime.handle_key_navigation("x", false, true));
    assert!(runtime.handle_key_navigation("r", false, true));
    assert!((runtime.model.time_scale().bar_spacing() - sp_fit).abs() < 1e-9);

    // ExternalCapture cursor never falls back to ClosedHand.
    runtime.pointer.drag = ActiveDrag::ExternalCapture {
        button: MouseButton::Left,
    };
    assert_eq!(runtime.cursor_style(), CursorStyle::Arrow);
    assert!(runtime.set_cursor_override(Some(CursorStyle::Crosshair)));
    assert_eq!(runtime.cursor_style(), CursorStyle::Crosshair);
    runtime.pointer.hover_cursor = Some(CursorStyle::PointingHand);
    assert_eq!(runtime.cursor_style(), CursorStyle::PointingHand);
    runtime.pointer.drag = ActiveDrag::None;
    runtime.pointer.hover_cursor = None;

    // Independent non-auto Left scale pans vertically with plot drag.
    runtime
        .try_ensure_pane_scale(&PaneId::Main, ValueScaleId::Left)
        .unwrap();
    runtime
        .try_set_pane_scale_range_for(&PaneId::Main, &ValueScaleId::Left, 10.0, 20.0)
        .unwrap();
    let start = (plot_x + 200.0, plot_y + 200.0);
    let left_before = runtime.pane_axis_range_for(0, &ValueScaleId::Left).unwrap();
    assert!(runtime.begin_pointer_press(start, 1, 0.0));
    assert!(runtime.pointer_move((start.0, start.1 + 40.0), 10.0));
    let left_after = runtime.pane_axis_range_for(0, &ValueScaleId::Left).unwrap();
    assert!(left_after.0 > left_before.0);
    assert!(left_after.1 > left_before.1);
}

#[test]
fn crosshair_cache_deduplicates_and_invalidates_and_primitive_refit_is_selective() {
    use crate::options::CrosshairMode;
    use crate::primitive::{Primitive, PrimitivePaintContext, PrimitiveScope};
    use gpui_kit::{App, Bounds, Window, point, px, size};
    use std::cell::Cell;
    use std::ops::Range;
    use std::rc::Rc;

    struct CountingAutoscalePrimitive {
        calls: Rc<Cell<usize>>,
        bounds: Rc<Cell<Option<(f64, f64)>>>,
    }
    impl Primitive for CountingAutoscalePrimitive {
        fn scope(&self) -> PrimitiveScope {
            PrimitiveScope::Pane(PaneId::Main)
        }
        fn autoscale_info(
            &self,
            _model: &ChartModel,
            _visible_range: Range<usize>,
        ) -> Option<(f64, f64)> {
            self.calls.set(self.calls.get() + 1);
            self.bounds.get()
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
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..30).map(|i| bar(i * 60, 100.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.05).unwrap();
    let (plot_x, plot_y, _, _) = runtime.plot_area().unwrap();
    let pt = (plot_x + 150.0, plot_y + 150.0);

    // Repeated resolve hits cache and updates immediately after invalidating mutation.
    let r1 = runtime.resolve_crosshair_at(pt, CrosshairMode::Normal);
    assert!(runtime.crosshair_cache.borrow().is_some());
    let r2 = runtime.resolve_crosshair_at(pt, CrosshairMode::Normal);
    assert_eq!(r1, r2);
    let r_hidden = runtime.resolve_crosshair_at(pt, CrosshairMode::Hidden);
    assert!(r_hidden.is_none());
    runtime.try_set_bar_spacing(20.0).unwrap();
    let r3 = runtime.resolve_crosshair_at(pt, CrosshairMode::Normal);
    assert_ne!(r1.and_then(|r| r.timestamp), r3.and_then(|r| r.timestamp));

    // Selective refit: no contributing primitive -> no pane fit; contributing -> refits;
    // transitioning from contributing back to None clears stale bounds once.
    let calls_none = Rc::new(Cell::new(0));
    let id_none = runtime
        .try_add_primitive(Box::new(CountingAutoscalePrimitive {
            calls: calls_none.clone(),
            bounds: Rc::new(Cell::new(None)),
        }))
        .unwrap();
    assert!(!runtime.refit_auto_panes_for_primitives());
    runtime.try_remove_primitive(id_none).unwrap();

    let calls_some = Rc::new(Cell::new(0));
    let dynamic_bounds = Rc::new(Cell::new(Some((50.0, 250.0))));
    let _id_some = runtime
        .try_add_primitive(Box::new(CountingAutoscalePrimitive {
            calls: calls_some,
            bounds: dynamic_bounds.clone(),
        }))
        .unwrap();
    assert!(runtime.panes[0].scale.max() >= 250.0);
    assert!(runtime.panes[0].scale.min() <= 50.0);
    assert!(runtime.panes[0].had_primitive_autoscale);

    // Flipping back to None must refit once to drop the stale [50, 250] range.
    dynamic_bounds.set(None);
    assert!(runtime.refit_auto_panes_for_primitives());
    assert!(runtime.panes[0].scale.max() < 200.0);
    assert!(runtime.panes[0].scale.min() > 80.0);
    assert!(!runtime.panes[0].had_primitive_autoscale);
    // Subsequent call skips refit since no pane contributes or had prior contributions.
    assert!(!runtime.refit_auto_panes_for_primitives());
}

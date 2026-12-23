//! Runtime unit tests (interaction, view, subpane and style state).

use crate::error::ChartError;
use crate::interaction::ActiveDrag;
use crate::options::{ChartOptions, DEFAULT_BAR_SPACING, DEFAULT_RIGHT_OFFSET};
use crate::pane::PaneId;
use crate::runtime::ChartRuntime;
use crate::runtime::pane_policy::scaled_range_anchored;
use crate::style::{
    ChartStyle, ChartStyleOverrides, Color, HistogramStyle, HistogramStyleOverrides, LinePattern,
    LineStyleOverrides, SeriesAppearance, SeriesStyle, StyleError,
};
use gpui_kit::CursorStyle;
use gpui_klinechart_core::{
    Bar, ChartModel, ChartModelError, LastUpdate, TimeScale, ValueScale, ValueScaleError,
    ValueScaleMode, ValueSeries,
};

fn bar(timestamp: i64, close: f64) -> Bar {
    Bar::new(timestamp, close, close + 1.0, close - 1.0, close, 10.0).unwrap()
}

fn volume_series(bars: &[Bar]) -> ValueSeries {
    let mut series = ValueSeries::non_negative();
    let points: Vec<(i64, Option<f64>)> = bars
        .iter()
        .map(|bar| (bar.timestamp, Some(bar.volume)))
        .collect();
    series.try_replace_all(&points).unwrap();
    series
}

fn signed_histogram_series(bars: &[Bar]) -> ValueSeries {
    let mut series = ValueSeries::new();
    let points: Vec<(i64, Option<f64>)> = bars
        .iter()
        .enumerate()
        .map(|(i, bar)| (bar.timestamp, Some(if i % 2 == 0 { -5.0 } else { 5.0 })))
        .collect();
    series.try_replace_all(&points).unwrap();
    series
}

fn asymmetric_signed_series(bars: &[Bar]) -> ValueSeries {
    let mut series = ValueSeries::new();
    let points: Vec<(i64, Option<f64>)> = bars
        .iter()
        .enumerate()
        .map(|(i, bar)| (bar.timestamp, Some(if i % 2 == 0 { -2.0 } else { 10.0 })))
        .collect();
    series.try_replace_all(&points).unwrap();
    series
}

fn negative_line_series(bars: &[Bar]) -> ValueSeries {
    let mut series = ValueSeries::new();
    let points: Vec<(i64, Option<f64>)> = bars
        .iter()
        .enumerate()
        .map(|(i, bar)| (bar.timestamp, Some(i as f64 - 4.0)))
        .collect();
    series.try_replace_all(&points).unwrap();
    series
}

fn big_line_series(bars: &[Bar]) -> ValueSeries {
    let mut series = ValueSeries::new();
    let points: Vec<(i64, Option<f64>)> = bars
        .iter()
        .enumerate()
        .map(|(i, bar)| (bar.timestamp, Some(100_000.0 + i as f64)))
        .collect();
    series.try_replace_all(&points).unwrap();
    series
}

fn sma2_series(bars: &[Bar]) -> ValueSeries {
    let mut series = ValueSeries::new();
    let points: Vec<(i64, Option<f64>)> = bars
        .iter()
        .enumerate()
        .map(|(i, bar)| {
            let val = if i == 0 {
                None
            } else {
                Some((bars[i - 1].close + bar.close) * 0.5)
            };
            (bar.timestamp, val)
        })
        .collect();
    series.try_replace_all(&points).unwrap();
    series
}

#[test]
fn runtime_validates_styles_and_preserves_theme_line_overrides() {
    let mut runtime = ChartRuntime::new();
    let bars: Vec<Bar> = (0..6).map(|i| bar(i, 10.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.1).unwrap();
    let series_id = runtime
        .try_add_series(
            sma2_series(&bars),
            PaneId::Main,
            SeriesAppearance::ThemeLine {
                palette_slot: 0,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();

    let before = runtime.style.clone();
    let mut invalid = ChartStyle::dark();
    invalid.default_line.width = 0.0;
    assert_eq!(
        runtime.try_set_style(invalid),
        Err(ChartError::Style(StyleError::InvalidPositiveValue {
            field: "line_width",
            value: 0.0,
        }))
    );
    assert_eq!(runtime.style, before);
    assert_eq!(runtime.style_revision, 1);

    let override_style = LineStyleOverrides {
        width: Some(3.0),
        show_points: Some(true),
        pattern: Some(LinePattern::Dashed {
            dash: 2.0,
            gap: 1.0,
        }),
        ..Default::default()
    };
    runtime
        .try_set_series_style(
            series_id,
            SeriesAppearance::ThemeLine {
                palette_slot: 0,
                overrides: override_style,
            },
        )
        .unwrap();
    let SeriesStyle::Line(line) = runtime.external_series[0].style else {
        panic!("expected line style");
    };
    assert_eq!(line.width, 3.0);
    assert!(line.show_points);
    assert_eq!(runtime.style_revision, 2);

    let next_style = ChartStyle::light();
    runtime.try_set_style(next_style.clone()).unwrap();
    assert_eq!(runtime.style, next_style);
    assert_eq!(runtime.style_revision, 3);
    // Explicit per-series overrides survive a theme switch.
    let SeriesStyle::Line(line_after) = runtime.external_series[0].style else {
        panic!("expected line style");
    };
    assert_eq!(line_after.width, 3.0);
    assert_eq!(line_after.color, next_style.line_palette[0]);

    runtime
        .try_apply_style_overrides(&ChartStyleOverrides {
            up_candle: Some(Color::from_rgb_hex(0x123456)),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(runtime.style.up_candle, Color::from_rgb_hex(0x123456));
    assert_eq!(runtime.style_revision, 4);
}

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
fn runtime_manual_price_zoom_pauses_auto_scale_until_reset() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..20).map(|i| bar(i, 100.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    assert!(runtime.panes[0].auto_scale);

    let before = (runtime.panes[0].scale.min(), runtime.panes[0].scale.max());
    runtime.zoom_main_value_axis(0.5);
    let zoomed = (runtime.panes[0].scale.min(), runtime.panes[0].scale.max());
    assert!((zoomed.1 - zoomed.0) < (before.1 - before.0));
    assert!(!runtime.panes[0].auto_scale);

    // Live-tick autoscale calls must not overwrite the manual zoom range.
    runtime.try_autoscale_panes(0.5).unwrap();
    assert_eq!(
        (runtime.panes[0].scale.min(), runtime.panes[0].scale.max(),),
        zoomed
    );

    // Explicit reset re-enables automatic fitting.
    runtime.try_reset_pane_scale(&PaneId::Main, 0.07).unwrap();
    assert!(runtime.panes[0].auto_scale);
    assert!((runtime.panes[0].scale.min() - before.0).abs() < 1e-9);
    assert!((runtime.panes[0].scale.max() - before.1).abs() < 1e-9);

    // A full data replacement also re-enables automatic fitting.
    runtime.zoom_main_value_axis(0.5);
    assert!(!runtime.panes[0].auto_scale);
    runtime.try_set_bars(&bars, 0.07).unwrap();
    assert!(runtime.panes[0].auto_scale);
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

    // Plot drag pans time and shows the closed-hand cursor while held.
    assert!(runtime.begin_pointer_press(plot_point, 1, 0.0));
    assert!(matches!(runtime.pointer.drag, ActiveDrag::PanTime { .. }));
    assert_eq!(runtime.cursor_style(), CursorStyle::ClosedHand);
    assert!(runtime.pointer_move((plot_point.0 + 18.0, plot_point.1 + 15.0), 10.0));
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
    assert!(runtime.begin_pointer_press(time_axis_point, 2, 0.0));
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
    assert!(runtime.begin_pointer_press(price_axis_point, 2, 0.0));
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
    assert!(runtime.begin_pointer_press(plot_point, 2, 0.0));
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
    assert!(runtime.scroll_wheel(Some(price_axis_point), 0.0, 60.0));
    assert!(!runtime.panes[0].auto_scale);
    let after_min = runtime.panes[0].scale.min();
    let after_max = runtime.panes[0].scale.max();
    assert!((after_max - after_min) < before_span);
    assert!(((after_min + after_max) * 0.5 - before_center).abs() < 1e-9);

    // Horizontal wheel over the price axis is ignored.
    let span_after_price_wheel = after_max - after_min;
    assert!(!runtime.scroll_wheel(Some(price_axis_point), 60.0, 0.0));
    assert!(
        ((runtime.panes[0].scale.max() - runtime.panes[0].scale.min()) - span_after_price_wheel)
            .abs()
            < 1e-9
    );

    // Vertical wheel over the time axis zooms horizontally around cursor X.
    let spacing_before = runtime.model.time_scale().bar_spacing();
    assert!(runtime.scroll_wheel(Some(time_axis_point), 0.0, 38.0));
    let spacing_after_vertical = runtime.model.time_scale().bar_spacing();
    assert!((spacing_after_vertical - spacing_before * 1.1).abs() < 1e-9);

    // Horizontal trackpad swipe left on the time axis stretches like wheel up.
    assert!(runtime.scroll_wheel(Some(time_axis_point), -38.0, 0.0));
    let spacing_after_swipe = runtime.model.time_scale().bar_spacing();
    assert!((spacing_after_swipe - spacing_after_vertical * 1.1).abs() < 1e-9);

    // Plot horizontal scroll pans time; vertical wheel zooms time.
    let offset_before = runtime.model.time_scale().right_offset();
    assert!(runtime.scroll_wheel(Some(plot_point), 20.0, 0.0));
    assert!(
        (runtime.model.time_scale().right_offset() - (offset_before - 20.0 / spacing_after_swipe))
            .abs()
            < 1e-9
    );
    let spacing_before_plot_zoom = runtime.model.time_scale().bar_spacing();
    assert!(runtime.scroll_wheel(Some(plot_point), 0.0, 38.0));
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
fn runtime_autoscale_fits_visible_bars_and_follows_view_changes() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    let mut bars: Vec<Bar> = (0..200).map(|i| bar(i, 100.0 + i as f64 * 0.01)).collect();
    bars[0] = Bar::new(0, 100.0, 1000.0, 10.0, 100.0, 10.0).unwrap();

    // Before layout the runtime has no viewport, so it falls back to all
    // bars; once bounds are known it fits only the visible bars.
    runtime.try_set_bars(&bars, 0.07).unwrap();
    assert!(runtime.panes[0].scale.max() > 1000.0);
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    assert!(runtime.panes[0].scale.max() < 200.0);

    // Panning into history brings the outlier into view and refits the
    // visible range; panning back drops it again.
    runtime.pan_by_pixels(1_000.0);
    assert!(runtime.panes[0].scale.max() > 1000.0);
    runtime.pan_by_pixels(-1_000.0);
    assert!(runtime.panes[0].scale.max() < 200.0);

    // Manual zoom still pauses auto-fit; reset refits only visible bars.
    runtime.pan_by_pixels(1_000.0);
    runtime.zoom_main_value_axis(0.5);
    assert!(!runtime.panes[0].auto_scale);
    runtime.try_reset_pane_scale(&PaneId::Main, 0.07).unwrap();
    assert!(runtime.panes[0].auto_scale);
    assert!(runtime.panes[0].scale.max() > 1000.0);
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
fn runtime_set_bars_and_add_series_are_atomic_on_failure() {
    let mut runtime = ChartRuntime::new();
    runtime.model = ChartModel::new(TimeScale::new(10.0).unwrap());
    runtime.panes[0].scale = ValueScale::new(ValueScaleMode::Logarithmic, 10.0, 20.0).unwrap();
    let initial = [bar(0, 10.0)];
    runtime.try_set_bars(&initial, 0.07).unwrap();
    runtime.panes[0].auto_scale = false;
    runtime.value_padding = 0.11;
    let invalid_log_bar = Bar::new(1, -1.0, 2.0, -1.0, 1.0, 10.0).unwrap();

    assert_eq!(
        runtime.try_set_bars(&[invalid_log_bar], 0.5),
        Err(ChartError::Model(ChartModelError::ValueScale(
            ValueScaleError::NonPositiveValue { value: -1.0 }
        )))
    );
    assert_eq!(runtime.model.store().len(), 1);
    assert_eq!(runtime.model.store().last().unwrap().close, 10.0);
    assert!(!runtime.panes[0].auto_scale);
    assert_eq!(runtime.value_padding, 0.11);

    let mut invalid_runtime = ChartRuntime::new();
    invalid_runtime.style.default_line.width = 0.0;
    assert_eq!(
        invalid_runtime.try_add_series(
            sma2_series(&initial),
            PaneId::Main,
            SeriesAppearance::ThemeLine {
                palette_slot: 0,
                overrides: LineStyleOverrides::default(),
            },
        ),
        Err(ChartError::Style(StyleError::InvalidPositiveValue {
            field: "line_width",
            value: 0.0,
        }))
    );
    assert!(invalid_runtime.external_series.is_empty());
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
fn runtime_histogram_styles_and_volume_axis_stay_non_negative() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..40)
        .map(|i| {
            let close = 100.0 + i as f64 * 0.2;
            Bar::new(
                i * 10,
                close,
                close + 1.0,
                close - 1.0,
                close,
                1000.0 + i as f64 * 50.0,
            )
            .unwrap()
        })
        .collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    let volume_id = runtime
        .try_add_series(
            volume_series(&bars),
            PaneId::named("volume"),
            SeriesAppearance::ThemeHistogram {
                use_candle_colors: true,
                overrides: HistogramStyleOverrides::default(),
            },
        )
        .unwrap();
    assert_eq!(runtime.external_series.len(), 1);
    assert_eq!((runtime.panes.len() - 1), 1);
    assert!(runtime.panes[0].scale.min() > 50.0);
    assert!(runtime.panes[0].scale.max() < 200.0);
    assert!(runtime.panes[1].scale.min() >= 0.0);
    assert!(runtime.panes[1].scale.max() > 2950.0);
    runtime.try_reset_pane_scale(&PaneId::Main, 0.07).unwrap();
    assert!(runtime.panes[1].scale.min() >= 0.0);
    assert!(runtime.panes[1].scale.max() > 2950.0);

    let custom_color = Color::from_rgb_hex(0x123456);
    runtime
        .try_set_series_style(
            volume_id,
            SeriesStyle::Histogram(HistogramStyle {
                positive_color: custom_color,
                negative_color: custom_color,
                width_ratio: 0.5,
                baseline: 0.0,
                ..HistogramStyle::default()
            }),
        )
        .unwrap();
    let SeriesStyle::Histogram(hist) = runtime.external_series[0].style else {
        panic!("expected histogram style");
    };
    assert_eq!(hist.positive_color, custom_color);
    assert_eq!(hist.negative_color, custom_color);
    assert_eq!(hist.width_ratio, 0.5);

    runtime.try_remove_series(volume_id).unwrap();
    assert!(runtime.external_series.is_empty());
    assert!(runtime.panes.len() == 1);
}

#[test]
fn runtime_signed_histogram_keeps_negative_axis_range() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..8).map(|i| bar(i, 100.0)).collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    runtime
        .try_add_series(
            signed_histogram_series(&bars),
            PaneId::named("signed"),
            SeriesAppearance::ThemeHistogram {
                use_candle_colors: true,
                overrides: HistogramStyleOverrides::default(),
            },
        )
        .unwrap();
    assert_eq!((runtime.panes.len() - 1), 1);
    assert!(runtime.panes[1].scale.min() < 0.0);
    assert!(runtime.panes[1].scale.max() > 0.0);
    // Main price axis is not stretched by signed histogram values.
    assert!(runtime.panes[0].scale.min() > 90.0);
    assert!(runtime.panes[0].scale.max() < 110.0);
}

#[test]
fn runtime_subpanes_keep_independent_axes_and_state_across_series_changes() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..40)
        .map(|i| {
            let close = 100.0 + i as f64 * 0.5;
            Bar::new(
                i * 10,
                close,
                close + 1.0,
                close - 1.0,
                close,
                1000.0 + i as f64 * 25.0,
            )
            .unwrap()
        })
        .collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    let volume_id = runtime
        .try_add_series(
            volume_series(&bars),
            PaneId::named("volume"),
            SeriesAppearance::ThemeHistogram {
                use_candle_colors: true,
                overrides: HistogramStyleOverrides::default(),
            },
        )
        .unwrap();
    let _signed_id = runtime
        .try_add_series(
            signed_histogram_series(&bars),
            PaneId::named("signed"),
            SeriesAppearance::ThemeHistogram {
                use_candle_colors: true,
                overrides: HistogramStyleOverrides::default(),
            },
        )
        .unwrap();
    assert_eq!((runtime.panes.len() - 1), 2);
    let rects = runtime.pane_layout().unwrap();
    assert_eq!(rects.len(), 3);
    assert!(rects[0].height > rects[1].height);
    assert!((rects[1].height - rects[2].height).abs() < 1e-9);
    let volume_range = (runtime.panes[1].scale.min(), runtime.panes[1].scale.max());
    let signed_range = (runtime.panes[2].scale.min(), runtime.panes[2].scale.max());
    assert!(volume_range.0 >= 0.0 && volume_range.1 > 1975.0);
    assert!(signed_range.0 < 0.0 && signed_range.1 > 0.0);
    let main_range = (runtime.panes[0].scale.min(), runtime.panes[0].scale.max());
    assert!(main_range.0 > 80.0 && main_range.1 < 130.0);

    let (plot_x, _, plot_w, _) = runtime.plot_area().unwrap();
    let plot_right = plot_x + plot_w;
    let signed_axis = (plot_right + 4.0, rects[2].top + rects[2].height * 0.5);
    assert!(runtime.scroll_wheel(Some(signed_axis), 0.0, 60.0));
    assert!(!runtime.panes[2].auto_scale);
    assert!(runtime.panes[1].auto_scale);
    let signed_manual = (runtime.panes[2].scale.min(), runtime.panes[2].scale.max());
    assert!((signed_manual.1 - signed_manual.0) < (signed_range.1 - signed_range.0));

    // Shared time zoom refits main + auto subpanes, leaving manual subpane.
    for _ in 0..6 {
        runtime.zoom_time_around(plot_x + 1.0, 3.0);
    }
    assert!(
        (runtime.panes[0].scale.max() - runtime.panes[0].scale.min())
            < (main_range.1 - main_range.0)
    );
    assert_eq!(
        (runtime.panes[2].scale.min(), runtime.panes[2].scale.max()),
        signed_manual
    );
    assert!(runtime.panes[1].scale.max() < volume_range.1);

    // Removing the first histogram preserves the remaining subpane's
    // manual scale and weight while reindexing pane weights.
    runtime.panes[1].weight = 0.5;
    runtime.panes[2].weight = 0.4;
    runtime.try_remove_series(volume_id).unwrap();
    assert_eq!((runtime.panes.len() - 1), 1);
    assert!((runtime.panes[1].weight - 0.4).abs() < 1e-12);
    assert!(!runtime.panes[1].auto_scale);
    assert_eq!(
        (runtime.panes[1].scale.min(), runtime.panes[1].scale.max()),
        signed_manual
    );

    // Adding a new histogram appends an auto-fitted subpane with the
    // default weight and keeps the existing manual axis intact.
    runtime
        .try_add_series(
            volume_series(&bars),
            PaneId::named("volume2"),
            SeriesAppearance::ThemeHistogram {
                use_candle_colors: true,
                overrides: HistogramStyleOverrides::default(),
            },
        )
        .unwrap();
    assert_eq!((runtime.panes.len() - 1), 2);
    assert!(!runtime.panes[1].auto_scale);
    assert!(runtime.panes[2].auto_scale);
    assert_eq!(
        (runtime.panes[1].scale.min(), runtime.panes[1].scale.max()),
        signed_manual
    );
    assert!(runtime.panes[2].scale.min() >= 0.0);
    assert!((runtime.panes[2].weight - crate::layout::DEFAULT_SUBPANE_WEIGHT).abs() < 1e-12);
}

#[test]
fn runtime_scroll_and_double_click_target_subpane_axis_only() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..40)
        .map(|i| {
            let close = 100.0 + i as f64 * 0.2;
            Bar::new(
                i * 10,
                close,
                close + 1.0,
                close - 1.0,
                close,
                1000.0 + i as f64 * 50.0,
            )
            .unwrap()
        })
        .collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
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
    let rects = runtime.pane_layout().unwrap();
    let (plot_x, _, plot_w, _) = runtime.plot_area().unwrap();
    let plot_right = plot_x + plot_w;
    let main_axis = (plot_right + 4.0, rects[0].top + 10.0);
    let sub_axis = (plot_right + 4.0, rects[1].top + rects[1].height * 0.5);
    let main_before = (runtime.panes[0].scale.min(), runtime.panes[0].scale.max());
    let sub_before = (runtime.panes[1].scale.min(), runtime.panes[1].scale.max());

    assert!(runtime.scroll_wheel(Some(sub_axis), 0.0, 60.0));
    assert!(!runtime.panes[1].auto_scale);
    assert!(runtime.panes[0].auto_scale);
    assert_eq!(
        (runtime.panes[0].scale.min(), runtime.panes[0].scale.max()),
        main_before
    );
    let sub_zoomed = (runtime.panes[1].scale.min(), runtime.panes[1].scale.max());
    assert!((sub_zoomed.1 - sub_zoomed.0) < (sub_before.1 - sub_before.0));

    // Horizontal wheel over a subpane axis is ignored.
    assert!(!runtime.scroll_wheel(Some(sub_axis), 60.0, 0.0));
    assert_eq!(
        (runtime.panes[1].scale.min(), runtime.panes[1].scale.max()),
        sub_zoomed
    );

    runtime.pointer.cursor_local = Some(sub_axis);
    assert_eq!(runtime.cursor_style(), CursorStyle::ResizeUpDown);
    assert!(runtime.begin_pointer_press(sub_axis, 2, 0.0));
    assert!(runtime.panes[1].auto_scale);
    assert_eq!(
        (runtime.panes[0].scale.min(), runtime.panes[0].scale.max()),
        main_before
    );
    assert!(
        (runtime.panes[1].scale.min() - sub_before.0).abs() < 1e-9
            && (runtime.panes[1].scale.max() - sub_before.1).abs() < 1e-9
    );

    assert!(runtime.scroll_wheel(Some(main_axis), 0.0, 60.0));
    assert!(!runtime.panes[0].auto_scale);
    assert!(runtime.panes[1].auto_scale);
    assert!(
        (runtime.panes[1].scale.min() - sub_before.0).abs() < 1e-9
            && (runtime.panes[1].scale.max() - sub_before.1).abs() < 1e-9
    );
}

#[test]
fn runtime_separator_drag_and_zero_locked_subpane_ignore_vertical_pan() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..40)
        .map(|i| {
            let close = 100.0 + i as f64 * 0.2;
            Bar::new(
                i * 10,
                close,
                close + 1.0,
                close - 1.0,
                close,
                1000.0 + i as f64 * 50.0,
            )
            .unwrap()
        })
        .collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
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
    let rects = runtime.pane_layout().unwrap();
    let (plot_x, _, plot_w, _) = runtime.plot_area().unwrap();
    let plot_right = plot_x + plot_w;
    let separator = (plot_x + 100.0, rects[0].bottom());
    runtime.pointer.cursor_local = Some(separator);
    assert_eq!(runtime.cursor_style(), CursorStyle::ResizeUpDown);
    assert!(runtime.begin_pointer_press(separator, 1, 0.0));
    assert!(matches!(
        runtime.pointer.drag,
        ActiveDrag::ResizePane { boundary: 0, .. }
    ));
    assert!(runtime.pointer_move((separator.0, separator.1 + 30.0), 10.0));
    assert!(!runtime.pointer_release(Some(separator.0), 20.0, true));
    let resized = runtime.pane_layout().unwrap();
    assert!((resized[0].height - rects[0].height - 30.0).abs() < 1e-9);
    assert!((resized[1].height - (rects[1].height - 30.0)).abs() < 1e-9);
    assert!((resized[1].bottom() - rects[1].bottom()).abs() < 1e-9);

    let separator = (plot_x + 100.0, resized[0].bottom());
    assert!(runtime.begin_pointer_press(separator, 1, 0.0));
    assert!(runtime.pointer_move((separator.0, separator.1 + 10_000.0), 10.0));
    assert!(!runtime.pointer_release(Some(separator.0), 20.0, true));
    let clamped = runtime.pane_layout().unwrap();
    assert!((clamped[1].height - crate::layout::MIN_PANE_HEIGHT).abs() < 1e-9);

    let sub_axis = (plot_right + 4.0, clamped[1].top + 10.0);
    assert!(runtime.scroll_wheel(Some(sub_axis), 0.0, 60.0));
    assert!(!runtime.panes[1].auto_scale);
    let main_before = (runtime.panes[0].scale.min(), runtime.panes[0].scale.max());
    let sub_before = (runtime.panes[1].scale.min(), runtime.panes[1].scale.max());
    assert_eq!(sub_before.0, 0.0);
    let sub_plot = (plot_x + 100.0, clamped[1].top + clamped[1].height * 0.5);
    assert!(runtime.begin_pointer_press(sub_plot, 1, 0.0));
    assert!(matches!(
        runtime.pointer.drag,
        ActiveDrag::PanTime { pane: 1, .. }
    ));
    assert!(runtime.pointer_move((sub_plot.0, sub_plot.1 + 20.0), 10.0));
    assert!(!runtime.pointer_release(Some(sub_plot.0), 20.0, true));
    let sub_after = (runtime.panes[1].scale.min(), runtime.panes[1].scale.max());
    assert_eq!(sub_after, sub_before);
    assert_eq!(
        (runtime.panes[0].scale.min(), runtime.panes[0].scale.max()),
        main_before
    );
}

#[test]
fn runtime_histogram_y_scale_anchors_zero_and_respects_pane_domain() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..20)
        .map(|i| {
            let close = 100.0 + i as f64;
            Bar::new(
                i,
                close,
                close + 1.0,
                close - 1.0,
                close,
                1000.0 + i as f64 * 50.0,
            )
            .unwrap()
        })
        .collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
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
    runtime
        .try_add_series(
            asymmetric_signed_series(&bars),
            PaneId::named("asymmetric"),
            SeriesAppearance::ThemeHistogram {
                use_candle_colors: true,
                overrides: HistogramStyleOverrides::default(),
            },
        )
        .unwrap();
    let rects = runtime.pane_layout().unwrap();
    assert_eq!(rects.len(), 3);
    let (plot_x, _, plot_w, _) = runtime.plot_area().unwrap();
    let plot_right = plot_x + plot_w;
    let volume_axis = (plot_right + 4.0, rects[1].top + rects[1].height * 0.5);
    let signed_axis = (plot_right + 4.0, rects[2].top + rects[2].height * 0.5);

    // Non-negative histogram: auto fit starts at 0 and zoom keeps 0 pinned
    // at the pane bottom while only the upper bound changes.
    let volume_before = (runtime.panes[1].scale.min(), runtime.panes[1].scale.max());
    assert_eq!(volume_before.0, 0.0);
    let volume_zero_y = runtime.panes[1]
        .scale
        .projection(rects[1].top, rects[1].height)
        .unwrap()
        .value_to_y(0.0)
        .unwrap();
    assert!((volume_zero_y - rects[1].bottom()).abs() < 1e-9);
    assert!(runtime.scroll_wheel(Some(volume_axis), 0.0, 60.0));
    let volume_zoomed = (runtime.panes[1].scale.min(), runtime.panes[1].scale.max());
    assert_eq!(volume_zoomed.0, 0.0);
    assert!(volume_zoomed.1 < volume_before.1);
    let volume_zero_after = runtime.panes[1]
        .scale
        .projection(rects[1].top, rects[1].height)
        .unwrap()
        .value_to_y(0.0)
        .unwrap();
    assert!((volume_zero_after - volume_zero_y).abs() < 1e-9);
    for _ in 0..8 {
        let _ = runtime.scroll_wheel(Some(volume_axis), 0.0, -120.0);
        assert!(runtime.panes[1].scale.min() >= 0.0);
        assert!(runtime.panes[1].scale.min().is_finite());
    }

    // Signed histogram: asymmetric bounds zoom around baseline 0 so the
    // zero line stays at the same pixel; negative values remain allowed.
    let signed_before = (runtime.panes[2].scale.min(), runtime.panes[2].scale.max());
    assert!(signed_before.0 < 0.0 && signed_before.1 > 0.0);
    let signed_zero_y = runtime.panes[2]
        .scale
        .projection(rects[2].top, rects[2].height)
        .unwrap()
        .value_to_y(0.0)
        .unwrap();
    assert!(runtime.scroll_wheel(Some(signed_axis), 0.0, 60.0));
    let signed_zoomed = (runtime.panes[2].scale.min(), runtime.panes[2].scale.max());
    assert!(signed_zoomed.0 > signed_before.0);
    assert!(signed_zoomed.1 < signed_before.1);
    assert!(!runtime.panes[2].auto_scale);
    let signed_zero_after = runtime.panes[2]
        .scale
        .projection(rects[2].top, rects[2].height)
        .unwrap()
        .value_to_y(0.0)
        .unwrap();
    assert!((signed_zero_after - signed_zero_y).abs() < 1e-9);

    // Signed panes still support vertical drag panning; non-negative
    // panes ignore it (covered in the separator test above).
    let signed_plot = (plot_x + 100.0, rects[2].top + rects[2].height * 0.5);
    assert!(runtime.begin_pointer_press(signed_plot, 1, 0.0));
    assert!(runtime.pointer_move((signed_plot.0, signed_plot.1 + 20.0), 10.0));
    assert!(!runtime.pointer_release(Some(signed_plot.0), 20.0, true));
    assert!(runtime.panes[2].scale.min() > signed_zoomed.0);
    assert!(runtime.panes[2].scale.max() > signed_zoomed.1);
}

#[test]
fn runtime_set_bars_reuses_store_columns_without_cloning_old_store() {
    let mut runtime = ChartRuntime::new();
    let bars: Vec<Bar> = (0..64).map(|i| bar(i, 100.0 + i as f64 * 0.1)).collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    let old_timestamps = runtime.model.store().timestamps().as_ptr();
    let old_closes = runtime.model.store().closes().as_ptr();
    let old_volumes = runtime.model.store().volumes().as_ptr();

    let replacement: Vec<Bar> = (0..32).map(|i| bar(1000 + i, 50.0 + i as f64)).collect();
    runtime.try_set_bars(&replacement, 0.07).unwrap();
    assert_eq!(runtime.model.store().len(), 32);
    assert_eq!(runtime.model.store().timestamps().as_ptr(), old_timestamps);
    assert_eq!(runtime.model.store().closes().as_ptr(), old_closes);
    assert_eq!(runtime.model.store().volumes().as_ptr(), old_volumes);
}

#[test]
fn runtime_try_autoscale_price_reports_subpane_change_while_main_manual() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..12)
        .map(|i| {
            let close = 100.0 + i as f64;
            Bar::new(i, close, close + 1.0, close - 1.0, close, 1000.0).unwrap()
        })
        .collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    let vol_id = runtime
        .try_add_series(
            volume_series(&bars),
            PaneId::named("volume"),
            SeriesAppearance::ThemeHistogram {
                use_candle_colors: true,
                overrides: HistogramStyleOverrides::default(),
            },
        )
        .unwrap();
    runtime.zoom_main_value_axis(0.5);
    assert!(!runtime.panes[0].auto_scale);
    let main_before = (runtime.panes[0].scale.min(), runtime.panes[0].scale.max());
    let sub_before = (runtime.panes[1].scale.min(), runtime.panes[1].scale.max());

    let last = Bar::new(11, 111.0, 112.0, 110.0, 111.0, 9_000.0).unwrap();
    runtime.try_upsert_last(last).unwrap();
    runtime
        .try_upsert_series_last(vol_id, 11, Some(9_000.0))
        .unwrap();
    assert!(runtime.panes[1].scale.max() > sub_before.1);
    assert_eq!(
        (runtime.panes[0].scale.min(), runtime.panes[0].scale.max()),
        main_before
    );
    assert!(!runtime.try_autoscale_panes(0.07).unwrap());
}

#[test]
fn runtime_non_negative_histogram_with_negative_line_stays_signed() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..10)
        .map(|i| {
            let close = 100.0 + i as f64;
            Bar::new(i, close, close + 1.0, close - 1.0, close, 500.0).unwrap()
        })
        .collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    runtime
        .try_add_series(
            volume_series(&bars),
            PaneId::named("mixed"),
            SeriesAppearance::ThemeHistogram {
                use_candle_colors: true,
                overrides: HistogramStyleOverrides::default(),
            },
        )
        .unwrap();
    runtime
        .try_add_series(
            negative_line_series(&bars),
            PaneId::named("mixed"),
            SeriesAppearance::ThemeLine {
                palette_slot: 0,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();
    assert_eq!((runtime.panes.len() - 1), 1);
    assert_eq!(runtime.panes[1].id, PaneId::named("mixed"));
    assert!(runtime.panes[1].scale.min() < -4.0);
    assert!(runtime.panes[1].scale.max() > 500.0);

    let rects = runtime.pane_layout().unwrap();
    let (plot_x, _, plot_w, _) = runtime.plot_area().unwrap();
    let axis_point = (plot_x + plot_w + 4.0, rects[1].top + rects[1].height * 0.5);
    assert!(runtime.scroll_wheel(Some(axis_point), 0.0, 60.0));
    let before = (runtime.panes[1].scale.min(), runtime.panes[1].scale.max());
    let plot_point = (plot_x + 50.0, rects[1].top + rects[1].height * 0.5);
    assert!(runtime.begin_pointer_press(plot_point, 1, 0.0));
    assert!(runtime.pointer_move((plot_point.0, plot_point.1 + 20.0), 10.0));
    assert!(!runtime.pointer_release(Some(plot_point.0), 20.0, true));
    assert!(runtime.panes[1].scale.min() > before.0);
    assert!(runtime.panes[1].scale.max() > before.1);
}

#[test]
fn runtime_generalized_panes_group_series_and_aggregate_domains() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..10)
        .map(|i| {
            let close = 100.0 + i as f64;
            Bar::new(i, close, close + 1.0, close - 1.0, close, 500.0).unwrap()
        })
        .collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();

    let mut fast = ValueSeries::new();
    let fast_pts: Vec<(i64, Option<f64>)> = bars
        .iter()
        .enumerate()
        .map(|(i, bar)| (bar.timestamp, Some(i as f64 - 5.0)))
        .collect();
    fast.try_replace_all(&fast_pts).unwrap();
    let mut hist = ValueSeries::new();
    let hist_pts: Vec<(i64, Option<f64>)> = bars
        .iter()
        .enumerate()
        .map(|(i, bar)| (bar.timestamp, Some(if i % 2 == 0 { -2.0 } else { 3.0 })))
        .collect();
    hist.try_replace_all(&hist_pts).unwrap();

    let fast_id = runtime
        .try_add_series(
            fast,
            PaneId::named("macd"),
            SeriesAppearance::ThemeLine {
                palette_slot: 0,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();
    runtime
        .try_add_series(
            hist,
            PaneId::named("macd"),
            SeriesAppearance::ThemeHistogram {
                use_candle_colors: true,
                overrides: HistogramStyleOverrides::default(),
            },
        )
        .unwrap();
    assert_eq!((runtime.panes.len() - 1), 1);
    assert_eq!(runtime.panes[1].id, PaneId::named("macd"));
    assert!(runtime.panes[1].scale.min() < -5.0);
    assert!(runtime.panes[1].scale.max() > 4.0);

    // Signed pane with negative lines remains vertically pannable.
    let rects = runtime.pane_layout().unwrap();
    let (plot_x, _, plot_w, _) = runtime.plot_area().unwrap();
    let plot_right = plot_x + plot_w;
    let axis_point = (plot_right + 4.0, rects[1].top + rects[1].height * 0.5);
    assert!(runtime.scroll_wheel(Some(axis_point), 0.0, 60.0));
    assert!(!runtime.panes[1].auto_scale);
    let before_pan = (runtime.panes[1].scale.min(), runtime.panes[1].scale.max());
    let plot_point = (plot_x + 50.0, rects[1].top + rects[1].height * 0.5);
    assert!(runtime.begin_pointer_press(plot_point, 1, 0.0));
    assert!(runtime.pointer_move((plot_point.0, plot_point.1 + 20.0), 10.0));
    assert!(!runtime.pointer_release(Some(plot_point.0), 20.0, true));
    assert!(runtime.panes[1].scale.min() > before_pan.0);
    assert!(runtime.panes[1].scale.max() > before_pan.1);

    // Adding a line-only subpane fits its own span without disturbing manual MACD.
    let macd_manual = (runtime.panes[1].scale.min(), runtime.panes[1].scale.max());
    let sma_id = runtime
        .try_add_series(
            sma2_series(&bars),
            PaneId::named("sma"),
            SeriesAppearance::ThemeLine {
                palette_slot: 1,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();
    assert_eq!((runtime.panes.len() - 1), 2);
    let sma_axis = runtime.panes[1..]
        .iter()
        .find(|axis| axis.id == PaneId::named("sma"))
        .unwrap();
    assert!(sma_axis.scale.min() > 5.0);
    assert_eq!(
        (runtime.panes[1].scale.min(), runtime.panes[1].scale.max()),
        macd_manual
    );
    assert_eq!(runtime.series_pane(sma_id), Some(PaneId::named("sma")));
    assert_eq!(
        runtime.pane_scale_range(&PaneId::named("sma")),
        Some((sma_axis.scale.min(), sma_axis.scale.max()))
    );
    assert_eq!(
        runtime.try_set_series_pane(fast_id, PaneId::named("  ")),
        Err(ChartError::InvalidPaneId)
    );
}

#[test]
fn runtime_options_validate_and_apply_thresholds() {
    use crate::options::ChartOptions;

    assert_eq!(
        ChartOptions {
            min_bar_spacing: 0.0,
            ..Default::default()
        }
        .validate(),
        Err(ChartError::InvalidOption {
            field: "min_bar_spacing",
            value: 0.0,
        })
    );
    let mut runtime = ChartRuntime::with_options(ChartOptions {
        default_bar_spacing: 12.0,
        default_right_offset: 3.0,
        ..Default::default()
    });
    assert_eq!(runtime.model.time_scale().bar_spacing(), 12.0);
    assert_eq!(runtime.model.time_scale().right_offset(), 3.0);
    runtime.restore_default_time_scale();
    assert_eq!(runtime.model.time_scale().bar_spacing(), 12.0);
    assert_eq!(runtime.model.time_scale().right_offset(), 3.0);
    assert!(matches!(
        ChartOptions {
            default_bar_spacing: 0.001,
            min_bar_spacing: 0.005,
            ..Default::default()
        }
        .validate(),
        Err(ChartError::InvalidOption {
            field: "default_bar_spacing",
            ..
        })
    ));
    assert!(matches!(
        ChartOptions {
            max_bar_spacing: 0.001,
            min_bar_spacing: 0.005,
            ..Default::default()
        }
        .validate(),
        Err(ChartError::InvalidOption {
            field: "max_bar_spacing",
            ..
        })
    ));
    assert!(matches!(
        ChartOptions {
            time_zoom_step_fraction: 1.0,
            ..Default::default()
        }
        .validate(),
        Err(ChartError::InvalidOption {
            field: "time_zoom_step_fraction",
            ..
        })
    ));
    runtime.set_bounds(gpui_kit::Bounds::new(
        gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(0.0)),
        gpui_kit::size(gpui_kit::px(300.0), gpui_kit::px(200.0)),
    ));
    let bars: Vec<Bar> = (0..5).map(|i| bar(i, 10.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.0).unwrap();
    let (_, _, plot_w, _) = runtime.plot_area().unwrap();
    let expected_max_ro = plot_w / 12.0 - 2.0;
    runtime.pan_by_pixels(-10_000.0);
    assert!((runtime.model.time_scale().right_offset() - expected_max_ro).abs() < 1e-9);
    runtime.pan_by_pixels(10_000.0);
    // With 5 bars (base = 4) and MIN_VISIBLE_BARS_COUNT = 2, min_right_offset = -4 - 1 + 2 = -3.
    assert_eq!(runtime.model.time_scale().right_offset(), -3.0);
    assert!(matches!(
        runtime.try_set_options(ChartOptions {
            time_axis_wheel_step_px: f64::NAN,
            ..Default::default()
        }),
        Err(ChartError::InvalidOption { field: "time_axis_wheel_step_px", value }) if value.is_nan()
    ));
}

#[test]
fn runtime_set_bars_clamps_right_offset_when_switching_to_shorter_series() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let long: Vec<Bar> = (0..1000).map(|i| bar(i, 100.0 + (i % 50) as f64)).collect();
    runtime.try_set_bars(&long, 0.07).unwrap();
    runtime
        .model
        .time_scale_mut()
        .try_set_right_offset(-500.0)
        .unwrap();
    let short: Vec<Bar> = (0..20).map(|i| bar(i, 200.0 + i as f64)).collect();
    runtime.try_set_bars(&short, 0.07).unwrap();
    // With 20 bars (base = 19) and MIN_VISIBLE_BARS_COUNT = 2, min_right_offset = -19 - 1 + 2 = -18.
    assert_eq!(runtime.model.time_scale().right_offset(), -18.0);
    assert!(runtime.visible_bar_range().is_some());
    assert!(runtime.panes[0].scale.min() < 210.0);

    // Empty replacement also resets the stale offset.
    runtime
        .model
        .time_scale_mut()
        .try_set_right_offset(-10.0)
        .unwrap();
    runtime.try_set_bars(&[], 0.07).unwrap();
    assert_eq!(runtime.model.time_scale().right_offset(), 0.0);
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
fn runtime_remove_series_refits_remaining_auto_subpane() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..10).map(|i| bar(i, 100.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    let _small_id = runtime
        .try_add_series(
            negative_line_series(&bars),
            PaneId::named("shared"),
            SeriesAppearance::ThemeLine {
                palette_slot: 0,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();
    let big_id = runtime
        .try_add_series(
            big_line_series(&bars),
            PaneId::named("shared"),
            SeriesAppearance::ThemeLine {
                palette_slot: 1,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();
    assert_eq!((runtime.panes.len() - 1), 1);
    assert!(runtime.panes[1].scale.max() > 100_000.0);
    runtime.try_remove_series(big_id).unwrap();
    assert_eq!((runtime.panes.len() - 1), 1);
    assert!(runtime.panes[1].scale.max() < 100.0);
    assert!(runtime.panes[1].scale.min() < -4.0);
}

#[test]
fn runtime_pane_includes_all_histogram_baselines_and_line_only_non_negative() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..10).map(|i| bar(i, 100.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    let _first = runtime
        .try_add_series(
            signed_histogram_series(&bars),
            PaneId::named("multi"),
            SeriesAppearance::ThemeHistogram {
                use_candle_colors: true,
                overrides: HistogramStyleOverrides::default(),
            },
        )
        .unwrap();
    let _second = runtime
        .try_add_series(
            signed_histogram_series(&bars),
            PaneId::named("multi"),
            SeriesStyle::Histogram(HistogramStyle {
                baseline: 50.0,
                ..HistogramStyle::default()
            }),
        )
        .unwrap();
    assert_eq!((runtime.panes.len() - 1), 1);
    assert!(runtime.panes[1].scale.max() > 50.0);
    assert!(runtime.panes[1].scale.min() < -5.0);

    let mut nn_line = ValueSeries::non_negative();
    let nn_pts: Vec<(i64, Option<f64>)> = bars
        .iter()
        .enumerate()
        .map(|(i, bar)| (bar.timestamp, Some(10.0 + i as f64)))
        .collect();
    nn_line.try_replace_all(&nn_pts).unwrap();
    runtime
        .try_add_series(
            nn_line,
            PaneId::named("nn"),
            SeriesAppearance::ThemeLine {
                palette_slot: 0,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();
    let axis = runtime.panes[1..]
        .iter()
        .find(|axis| axis.id == PaneId::named("nn"))
        .unwrap();
    assert_eq!(axis.scale.min(), 0.0);
    assert!(axis.scale.max() > 19.0);
    let rects = runtime.pane_layout().unwrap();
    let (plot_x, _, plot_w, _) = runtime.plot_area().unwrap();
    let axis_point = (plot_x + plot_w + 4.0, rects[2].top + rects[2].height * 0.5);
    assert!(runtime.scroll_wheel(Some(axis_point), 0.0, 60.0));
    assert_eq!(runtime.panes[2].scale.min(), 0.0);
}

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
fn runtime_external_series_mount_prepend_view_filter_and_incremental_alignment() {
    use crate::pane::PaneId;
    use crate::style::{Color, HistogramColorMode, HistogramStyle, SeriesStyle};
    use gpui_kit::{Bounds, point, px, size};
    use gpui_klinechart_core::{LastUpdate, ValueSeries, align_timestamps_to_base};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..10)
        .map(|i| bar(100 + i * 10, 100.0 + i as f64))
        .collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();

    // External Line mounted on Main pane with sparse timestamps.
    let mut main_line = ValueSeries::new();
    main_line
        .try_replace_all(&[
            (100, Some(101.0)),
            (130, Some(104.0)),
            (160, Some(107.0)),
            (190, Some(110.0)),
        ])
        .unwrap();
    let line_id = runtime
        .try_add_series(
            main_line,
            PaneId::Main,
            SeriesStyle::Line(runtime.style.line_style(0)),
        )
        .unwrap();

    // External NonNegative Histogram mounted on named subpane.
    let mut flow = ValueSeries::non_negative();
    flow.try_replace_all(&[
        (100, Some(10.0)),
        (120, Some(20.0)),
        (150, Some(500.0)),
        (180, Some(30.0)),
    ])
    .unwrap();
    let flow_id = runtime
        .try_add_series(
            flow,
            PaneId::Named("flow".into()),
            SeriesStyle::Histogram(HistogramStyle {
                color_mode: HistogramColorMode::ByBarDirection,
                ..HistogramStyle::default()
            }),
        )
        .unwrap();
    assert_eq!(runtime.series_count(), 2);
    assert_eq!((runtime.pane_count() - 1), 1);
    assert_eq!(
        runtime
            .pane_ids()
            .into_iter()
            .filter_map(|p| p.named_id().map(str::to_owned))
            .collect::<Vec<_>>(),
        vec!["flow".to_owned()]
    );
    assert_eq!(runtime.external_series[0].pane_slot, 0);
    assert_eq!(runtime.external_series[1].pane_slot, 1);

    // Late-arriving series point matching an already-existing bar timestamp (190)
    // and live tail append matching a new bar (200).
    assert_eq!(
        runtime
            .try_upsert_series_last(flow_id, 190, Some(40.0))
            .unwrap(),
        LastUpdate::Appended(4)
    );
    let mut expected = Vec::new();
    align_timestamps_to_base(
        runtime.model.store().timestamps(),
        runtime.external_series[1].series.timestamps(),
        &mut expected,
    );
    assert_eq!(runtime.external_series[1].index_map, expected);
    assert_eq!(runtime.external_series[1].index_map[9], Some(4));

    runtime.try_append(bar(200, 111.0)).unwrap();
    assert_eq!(runtime.external_series[1].index_map.len(), 11);
    assert_eq!(runtime.external_series[1].index_map[10], None);
    runtime
        .try_upsert_series_last(flow_id, 200, Some(60.0))
        .unwrap();
    assert_eq!(runtime.external_series[1].index_map[10], Some(5));

    // Prepending older bars keeps every external point pinned to its exact timestamp.
    let older = [bar(80, 98.0), bar(90, 99.0)];
    runtime.try_prepend_bars(&older).unwrap();
    assert_eq!(runtime.model.store().len(), 13);
    for entry in &runtime.external_series {
        align_timestamps_to_base(
            runtime.model.store().timestamps(),
            entry.series.timestamps(),
            &mut expected,
        );
        assert_eq!(entry.index_map, expected);
    }
    // Timestamp 150 moved from source index 5 to 7 after prepending 2 bars.
    assert_eq!(runtime.model.store().timestamps()[7], 150);
    assert_eq!(runtime.external_series[1].index_map[7], Some(2));
    assert_eq!(runtime.external_series[1].index_map[0], None);
    assert_eq!(runtime.external_series[1].index_map[1], None);

    // View time-range filter narrows subpane auto-scale to visible points only,
    // without mutating the underlying source ValueSeries.
    runtime.try_set_view_time_ranges(&[(100, 140)]).unwrap();
    let filtered_range = runtime.pane_scale_range(&PaneId::named("flow")).unwrap();
    assert_eq!(filtered_range.0, 0.0);
    assert!(
        filtered_range.1 < 50.0,
        "expected peak 500 outside view range to be excluded, got {filtered_range:?}"
    );
    assert_eq!(runtime.external_series[1].series.len(), 6);
    runtime.clear_view_time_ranges();
    assert!(runtime.pane_scale_range(&PaneId::named("flow")).unwrap().1 > 500.0);

    // Per-point colors and domain aggregation on the same subpane.
    runtime
        .try_set_series_point_colors(flow_id, vec![Some(Color::rgb(0x38, 0xbd, 0xf8)), None])
        .unwrap();
    let signed_line_id = runtime
        .try_add_series(
            sma2_series(&bars),
            PaneId::named("flow"),
            SeriesAppearance::ThemeLine {
                palette_slot: 1,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();
    // Mixing a signed series into the non-negative subpane flips the pane to signed.
    assert!(!runtime.panes[1].all_non_negative);
    runtime.try_remove_series(signed_line_id).unwrap();
    assert_eq!(
        runtime
            .pane_ids()
            .into_iter()
            .filter_map(|p| p.named_id().map(str::to_owned))
            .collect::<Vec<_>>(),
        vec!["flow".to_owned()]
    );
    assert!(runtime.panes[1].all_non_negative);
    assert_eq!(
        runtime.external_series[1].series.constraint(),
        gpui_klinechart_core::ValueConstraint::NonNegative
    );

    runtime.try_remove_series(line_id).unwrap();
    assert_eq!(runtime.series_count(), 1);
    assert!(runtime.clear_series());
    assert_eq!(runtime.series_count(), 0);
    assert_eq!((runtime.pane_count() - 1), 0);
}

#[test]
fn runtime_external_non_negative_histogram_locks_zero_and_rejects_negative_updates() {
    use crate::pane::PaneId;
    use crate::style::{HistogramStyle, SeriesStyle, ValueFormat};
    use gpui_kit::{Bounds, point, px, size};
    use gpui_klinechart_core::{ValueSeries, ValueSeriesError};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..10).map(|i| bar(i * 10, 100.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();

    let mut crypto_vol = ValueSeries::non_negative();
    crypto_vol
        .try_replace_all(&[(0, Some(0.05)), (10, Some(0.15)), (20, Some(0.40))])
        .unwrap();

    // Negative histogram baseline on NonNegative series is rejected atomically.
    assert_eq!(
        runtime.try_add_series(
            crypto_vol.clone(),
            PaneId::Named("ext_vol".into()),
            SeriesStyle::Histogram(HistogramStyle {
                baseline: -1.0,
                ..HistogramStyle::default()
            }),
        ),
        Err(ChartError::Style(StyleError::NegativeHistogramBaseline {
            value: -1.0,
        }))
    );
    assert_eq!(runtime.series_count(), 0);

    let id = runtime
        .try_add_series(
            crypto_vol,
            PaneId::Named("ext_vol".into()),
            SeriesStyle::Histogram(HistogramStyle::default()),
        )
        .unwrap();
    assert!(runtime.pane_is_zero_locked(1));
    assert_eq!(
        runtime
            .pane_scale_range(&PaneId::named("ext_vol"))
            .unwrap()
            .0,
        0.0
    );

    // Zooming keeps 0.0 pinned; vertical drag panning is ignored.
    assert!(runtime.zoom_pane_axis(1, 0.5));
    assert_eq!(
        runtime
            .pane_scale_range(&PaneId::named("ext_vol"))
            .unwrap()
            .0,
        0.0
    );
    let snapshot = runtime.pane_drag_snapshot(1, 450.0).unwrap();
    assert!(!runtime.pan_pane_value_from_snapshot(1, snapshot, 490.0));

    // Negative point update is rejected atomically without mutating series or range.
    let range_before = runtime.pane_scale_range(&PaneId::named("ext_vol")).unwrap();
    assert_eq!(
        runtime.try_upsert_series_last(id, 30, Some(-0.2)),
        Err(ChartError::Series(ValueSeriesError::NegativeValue {
            timestamp: 30,
            value: -0.2,
        }))
    );
    assert_eq!(runtime.external_series[0].series.len(), 3);
    assert_eq!(
        runtime.pane_scale_range(&PaneId::named("ext_vol")).unwrap(),
        range_before
    );

    // Invalid ValueFormat is rejected atomically; valid fractional crypto format applies.
    assert!(matches!(
        runtime.try_set_pane_value_format(
            &PaneId::Named("ext_vol".into()),
            Some(ValueFormat::Compact {
                precision: 3,
                min_move: 0.0,
            }),
        ),
        Err(ChartError::Style(StyleError::InvalidPositiveNumber {
            field: "min_move",
            ..
        }))
    ));
    let fmt = ValueFormat::Compact {
        precision: 3,
        min_move: 0.001,
    };
    runtime
        .try_set_pane_value_format(&PaneId::Named("ext_vol".into()), Some(fmt.clone()))
        .unwrap();
    assert_eq!(runtime.panes[1].value_format.as_ref(), Some(&fmt));

    let main_fmt = ValueFormat::Decimal {
        precision: 4,
        min_move: 0.0001,
    };
    runtime
        .try_set_pane_value_format(&PaneId::Main, Some(main_fmt.clone()))
        .unwrap();
    assert_eq!(runtime.panes[0].value_format.as_ref(), Some(&main_fmt));
}

#[test]
fn runtime_main_series_kind_switching_preserves_bars_and_refits_close_range() {
    use crate::style::{AreaStyle, BaselineStyle, HistogramStyle, MainSeriesStyle, SeriesStyle};
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    // Wide wicks [80, 140], tight closes [100, 105].
    let bars: Vec<Bar> = (0..6)
        .map(|i| Bar::new(i * 60, 101.0, 140.0, 80.0, 100.0 + i as f64, 100.0).unwrap())
        .collect();
    runtime.try_set_bars(&bars, 0.0).unwrap();
    runtime
        .try_add_series(
            sma2_series(&bars),
            PaneId::Main,
            SeriesAppearance::ThemeLine {
                palette_slot: 0,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();

    assert_eq!(runtime.main_series_style(), MainSeriesStyle::Candlestick);
    assert_eq!(runtime.panes[0].scale.min(), 80.0);
    assert_eq!(runtime.panes[0].scale.max(), 140.0);

    // Switching to OhlcBar keeps OHLC bounds.
    runtime
        .try_set_main_series_style(MainSeriesStyle::OhlcBar)
        .unwrap();
    assert_eq!(runtime.panes[0].scale.min(), 80.0);
    assert_eq!(runtime.panes[0].scale.max(), 140.0);

    // Switching to scalar Line / Area / Baseline refits to close range [100, 105]
    // while keeping BarStore and mounted series completely intact.
    for scalar in [
        SeriesStyle::Line(runtime.style.line_style(0)),
        SeriesStyle::Area(AreaStyle::dark()),
        SeriesStyle::Baseline(BaselineStyle::dark(102.5)),
    ] {
        runtime
            .try_set_main_series_style(MainSeriesStyle::Scalar(scalar))
            .unwrap();
        assert_eq!(runtime.model.store().len(), 6);
        assert_eq!(runtime.external_series.len(), 1);
        assert_eq!(runtime.panes[0].scale.min(), 100.0);
        assert_eq!(runtime.panes[0].scale.max(), 105.0);
    }

    // Switching to Histogram around baseline 0 includes 0.0.
    runtime
        .try_set_main_series_style(MainSeriesStyle::Scalar(SeriesStyle::Histogram(
            HistogramStyle::default(),
        )))
        .unwrap();
    assert_eq!(runtime.panes[0].scale.min(), 0.0);
    assert_eq!(runtime.panes[0].scale.max(), 105.0);

    // Switching back to Candlestick restores full OHLC bounds immediately.
    runtime
        .try_set_main_series_style(MainSeriesStyle::Candlestick)
        .unwrap();
    assert_eq!(runtime.panes[0].scale.min(), 80.0);
    assert_eq!(runtime.panes[0].scale.max(), 140.0);

    // Scalar-only mutation errors cleanly while in OHLC bar mode.
    assert_eq!(
        runtime.try_upsert_main_series_last(360, Some(106.0)),
        Err(ChartError::MainSeriesNotScalar)
    );
    assert_eq!(
        runtime.try_prepend_main_series_points(&[(-60, Some(99.0))]),
        Err(ChartError::MainSeriesNotScalar)
    );
}

#[test]
fn runtime_pure_scalar_main_series_supports_live_updates_prepend_external_alignment_and_zero_lock()
{
    use crate::pane::PaneId;
    use crate::style::{AreaStyle, BaselineStyle, HistogramStyle, MainSeriesStyle, SeriesStyle};
    use gpui_kit::{Bounds, point, px, size};
    use gpui_klinechart_core::{LastUpdate, ValueSeries, align_timestamps_to_base};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));

    let mut equity = ValueSeries::new();
    equity
        .try_replace_all(&[
            (100, Some(10.0)),
            (200, None),
            (300, Some(25.0)),
            (400, Some(18.0)),
        ])
        .unwrap();
    runtime
        .try_set_main_series(equity, SeriesStyle::Area(AreaStyle::dark()), 0.0)
        .unwrap();
    assert!(runtime.is_main_series_scalar());
    assert_eq!(runtime.model.store().len(), 0);
    assert_eq!(runtime.model.primary_len(), 4);
    assert_eq!(runtime.panes[0].scale.min(), 10.0);
    assert_eq!(runtime.panes[0].scale.max(), 25.0);

    // OHLC-only styles and bar mutations are rejected cleanly in pure scalar mode.
    assert_eq!(
        runtime.try_set_main_series_style(MainSeriesStyle::Candlestick),
        Err(ChartError::MainSeriesRequiresBars)
    );
    assert_eq!(
        runtime.try_set_main_series_style(MainSeriesStyle::OhlcBar),
        Err(ChartError::MainSeriesRequiresBars)
    );
    assert_eq!(
        runtime.try_append(bar(500, 20.0)),
        Err(ChartError::MainSeriesRequiresBars)
    );

    // Mount an external Baseline subpane aligned to the pure scalar main timeline.
    let mut spread = ValueSeries::new();
    spread
        .try_replace_all(&[(100, Some(-2.0)), (300, Some(3.0)), (500, Some(1.0))])
        .unwrap();
    runtime
        .try_add_series(
            spread,
            PaneId::Named("spread".into()),
            SeriesStyle::Baseline(BaselineStyle::dark(0.0)),
        )
        .unwrap();
    assert_eq!(
        runtime.external_series[0].index_map,
        vec![Some(0), None, Some(1), None]
    );

    // Live tail append and prepend re-align external series without bar shift.
    assert_eq!(
        runtime
            .try_upsert_main_series_last(500, Some(30.0))
            .unwrap(),
        LastUpdate::Appended(4)
    );
    assert_eq!(
        runtime.external_series[0].index_map,
        vec![Some(0), None, Some(1), None, Some(2)]
    );
    runtime
        .try_prepend_main_series_points(&[(50, Some(8.0))])
        .unwrap();
    let mut expected = Vec::new();
    align_timestamps_to_base(
        runtime.model.primary_timestamps(),
        runtime.external_series[0].series.timestamps(),
        &mut expected,
    );
    assert_eq!(runtime.external_series[0].index_map, expected);

    // NonNegative pure scalar main series as Histogram locks main Y-axis at 0.0.
    let mut flow = ValueSeries::non_negative();
    flow.try_replace_all(&[(100, Some(5.0)), (200, Some(20.0))])
        .unwrap();
    assert_eq!(
        runtime.try_set_main_series(
            flow.clone(),
            SeriesStyle::Histogram(HistogramStyle {
                baseline: -1.0,
                ..HistogramStyle::default()
            }),
            0.0,
        ),
        Err(ChartError::Style(StyleError::NegativeHistogramBaseline {
            value: -1.0,
        }))
    );
    runtime
        .try_set_main_series(flow, SeriesStyle::Histogram(HistogramStyle::default()), 0.0)
        .unwrap();
    assert!(runtime.pane_is_zero_locked(0));
    assert_eq!(runtime.panes[0].scale.min(), 0.0);
    assert_eq!(runtime.panes[0].scale.max(), 20.0);
    assert!(runtime.zoom_pane_axis(0, 0.5));
    assert_eq!(runtime.panes[0].scale.min(), 0.0);
    let snapshot = runtime.pane_drag_snapshot(0, 200.0).unwrap();
    assert!(!runtime.pan_pane_value_from_snapshot(0, snapshot, 240.0));

    // Switching back to OHLC bars exits scalar mode and re-aligns external series.
    let bars = [bar(100, 100.0), bar(300, 102.0)];
    runtime.try_set_bars(&bars, 0.0).unwrap();
    assert!(!runtime.is_main_series_scalar());
    assert_eq!(runtime.external_series[0].index_map, vec![Some(0), Some(1)]);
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
fn chart_style_derivations_cover_fallbacks_and_validation() {
    use crate::style::HistogramColorMode;

    let mut style = ChartStyle::dark();
    let area = style.area_style();
    assert_eq!(area.line.color, style.line_palette[0]);
    assert_eq!(area.top_color, style.line_palette[0].with_alpha(72));
    assert_eq!(area.bottom_color, style.line_palette[0].with_alpha(8));

    // Empty line_palette falls back to default_line.color.
    style.line_palette.clear();
    let fallback_area = style.area_style();
    assert_eq!(fallback_area.line.color, style.default_line.color);

    // try_baseline_style rejects NaN / Inf and accepts finite values.
    assert!(matches!(
        style.try_baseline_style(f64::NAN),
        Err(StyleError::InvalidFiniteValue {
            field: "baseline_base_value",
            ..
        })
    ));
    assert!(matches!(
        style.try_baseline_style(f64::INFINITY),
        Err(StyleError::InvalidFiniteValue {
            field: "baseline_base_value",
            ..
        })
    ));
    let baseline = style.try_baseline_style(100.0).unwrap();
    assert_eq!(baseline.base_value, 100.0);
    assert_eq!(baseline.top_line_color, style.up_candle);
    assert_eq!(baseline.bottom_line_color, style.down_candle);

    // volume_histogram_style inherits width_ratio & neutral_color, forces
    // baseline = 0.0 and ByBarDirection tinted by candle colors.
    style.default_histogram.width_ratio = 0.6;
    style.default_histogram.neutral_color = Color::rgb(11, 22, 33);
    let vol = style.volume_histogram_style();
    assert_eq!(vol.baseline, 0.0);
    assert_eq!(vol.color_mode, HistogramColorMode::ByBarDirection);
    assert_eq!(vol.width_ratio, 0.6);
    assert_eq!(vol.neutral_color, Color::rgb(11, 22, 33));
    assert_eq!(
        vol.positive_color,
        style
            .up_candle
            .with_alpha(style.default_histogram.positive_color.a())
    );
    assert_eq!(
        vol.negative_color,
        style
            .down_candle
            .with_alpha(style.default_histogram.negative_color.a())
    );
}

#[test]
fn theme_bound_appearances_re_resolve_atomically_on_try_set_style() {
    use crate::pane::PaneId;
    use crate::style::{MainSeriesAppearance, MainSeriesStyle, SeriesAppearance, SeriesStyle};
    use gpui_klinechart_core::ValueSeries;

    let mut runtime = ChartRuntime::new();
    let bars: Vec<Bar> = (0..10).map(|i| bar(i, 100.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.05).unwrap();

    // Main scalar series bound to ThemeArea.
    runtime
        .try_set_main_series_style(MainSeriesAppearance::Scalar(SeriesAppearance::ThemeArea))
        .unwrap();

    // External line & volume histogram bound to theme.
    let mut line_series = ValueSeries::new();
    line_series
        .try_replace_all(&[(0, Some(100.0)), (1, Some(102.0))])
        .unwrap();
    let line_id = runtime
        .try_add_series(
            line_series,
            PaneId::Main,
            SeriesAppearance::ThemeLine {
                palette_slot: 1,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();

    let mut vol_series = ValueSeries::non_negative();
    vol_series
        .try_replace_all(&[(0, Some(0.25)), (1, Some(0.75))])
        .unwrap();
    let vol_id = runtime
        .try_add_series(
            vol_series,
            PaneId::named("ratio"),
            SeriesAppearance::ThemeHistogram {
                use_candle_colors: true,
                overrides: HistogramStyleOverrides::default(),
            },
        )
        .unwrap();

    let dark = ChartStyle::dark();
    assert_eq!(
        runtime.main_series_style(),
        MainSeriesStyle::Scalar(SeriesStyle::Area(dark.area_style()))
    );
    assert_eq!(
        runtime.external_series[0].style,
        SeriesStyle::Line(dark.line_style(1))
    );
    assert_eq!(
        runtime.external_series[1].style,
        SeriesStyle::Histogram(dark.volume_histogram_style())
    );
    // Fractional NonNegative histogram must NOT be forced to ValueFormat::volume().
    assert_eq!(runtime.panes[1].value_format, None);

    // Invalid style must fail atomically without touching main or external series.
    let mut bad_style = ChartStyle::light();
    bad_style.label_font_size = 0.0;
    let rev_before = runtime.style_revision;
    assert!(runtime.try_set_style(bad_style).is_err());
    assert_eq!(runtime.style_revision, rev_before);
    assert_eq!(
        runtime.external_series[0].style,
        SeriesStyle::Line(dark.line_style(1))
    );

    // Switching to light theme updates BOTH main scalar and external series atomically.
    let light = ChartStyle::light();
    runtime.try_set_style(light.clone()).unwrap();
    assert_eq!(
        runtime.main_series_style(),
        MainSeriesStyle::Scalar(SeriesStyle::Area(light.area_style()))
    );
    assert_eq!(
        runtime.external_series[0].style,
        SeriesStyle::Line(light.line_style(1))
    );
    assert_eq!(
        runtime.external_series[1].style,
        SeriesStyle::Histogram(light.volume_histogram_style())
    );

    // Point color update does NOT bump style_revision (keeps RenderCache decoupled).
    let rev_before_pts = runtime.style_revision;
    runtime
        .try_set_series_point_colors(vol_id, vec![Some(Color::rgb(255, 0, 0)), None])
        .unwrap();
    assert_eq!(runtime.style_revision, rev_before_pts);
    assert!(runtime.has_series(line_id));
    assert!(runtime.has_series(vol_id));
}

#[test]
fn explicit_subpane_lifecycle_range_mode_and_cleanup() {
    use crate::pane::PaneId;
    use crate::style::{HistogramStyle, SeriesStyle, ValueFormat};
    use gpui_klinechart_core::ValueSeries;

    let mut runtime = ChartRuntime::new();
    let bars: Vec<Bar> = (0..10).map(|i| bar(i, 100.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.05).unwrap();

    // Reject empty id and non-positive weight.
    assert_eq!(
        runtime.try_ensure_pane(PaneId::named("   "), 0.3),
        Err(ChartError::InvalidPaneId)
    );
    assert!(matches!(
        runtime.try_ensure_pane(PaneId::named("rsi"), 0.0),
        Err(ChartError::InvalidOption {
            field: "pane_weight",
            ..
        })
    ));

    // Pinned subpane persists with 0 series.
    runtime.try_ensure_pane(PaneId::named("rsi"), 0.3).unwrap();
    assert_eq!((runtime.pane_count() - 1), 1);
    runtime.sync_panes();
    assert_eq!((runtime.pane_count() - 1), 1);

    // Fixed range & custom price format preserved on idempotent re-ensure.
    runtime
        .try_set_pane_range(&PaneId::named("rsi"), 0.0, 100.0)
        .unwrap();
    assert_eq!(
        runtime.pane_scale_range(&PaneId::named("rsi")),
        Some((0.0, 100.0))
    );
    assert!(!runtime.panes[1].auto_scale);
    let fmt = ValueFormat::Percent {
        precision: 1,
        min_move: 0.1,
    };
    runtime
        .try_set_pane_value_format(&PaneId::named("rsi"), Some(fmt.clone()))
        .unwrap();
    assert!(runtime.has_pane_value_format(&PaneId::named("rsi")));

    runtime.try_ensure_pane(PaneId::named("rsi"), 0.45).unwrap();
    assert_eq!(runtime.panes[1].weight, 0.45);
    assert_eq!(
        runtime.pane_scale_range(&PaneId::named("rsi")),
        Some((0.0, 100.0))
    );
    assert!(!runtime.panes[1].auto_scale);
    assert_eq!(runtime.panes[1].value_format, Some(fmt));

    // Named panes support the exact same scale modes as PaneId::Main.
    runtime
        .try_set_pane_scale_base(&PaneId::named("rsi"), Some(50.0))
        .unwrap();
    runtime
        .try_set_pane_scale_mode(&PaneId::named("rsi"), ValueScaleMode::Percentage)
        .unwrap();
    assert_eq!(
        runtime.pane_scale_mode(&PaneId::named("rsi")),
        Some(ValueScaleMode::Percentage)
    );
    runtime
        .try_set_pane_scale_mode(&PaneId::named("rsi"), ValueScaleMode::IndexedTo100)
        .unwrap();
    assert_eq!(
        runtime.pane_scale_mode(&PaneId::named("rsi")),
        Some(ValueScaleMode::IndexedTo100)
    );

    // Positive fixed range accepts Logarithmic.
    runtime
        .try_set_pane_range(&PaneId::named("rsi"), 10.0, 100.0)
        .unwrap();
    runtime
        .try_set_pane_scale_mode(&PaneId::named("rsi"), ValueScaleMode::Logarithmic)
        .unwrap();
    assert_eq!(runtime.panes[1].scale.mode(), ValueScaleMode::Logarithmic);
    runtime
        .try_set_pane_scale_mode(&PaneId::named("rsi"), ValueScaleMode::Linear)
        .unwrap();

    // NonNegative histogram subpane rejects Logarithmic.
    let mut vol = ValueSeries::non_negative();
    vol.try_replace_all(&[(0, Some(10.0)), (1, Some(20.0))])
        .unwrap();
    let vol_id = runtime
        .try_add_series(
            vol,
            PaneId::named("vol"),
            SeriesStyle::Histogram(HistogramStyle::default()),
        )
        .unwrap();
    assert_eq!(
        runtime.try_set_pane_scale_mode(&PaneId::named("vol"), ValueScaleMode::Logarithmic),
        Err(ChartError::UnsupportedPaneScaleMode {
            mode: ValueScaleMode::Logarithmic,
        })
    );
    // Cannot remove subpane while series is mounted.
    assert_eq!(
        runtime.try_remove_pane(&PaneId::named("vol")),
        Err(ChartError::PaneInUse {
            pane: PaneId::named("vol"),
            series_count: 1,
        })
    );
    runtime.try_remove_series(vol_id).unwrap();
    assert_eq!(runtime.pane_scale_range(&PaneId::named("vol")), None);

    // Removing pinned subpane cleans up its price_format so recreating starts fresh.
    runtime.try_remove_pane(&PaneId::named("rsi")).unwrap();
    assert!(!runtime.has_pane_value_format(&PaneId::named("rsi")));
    assert_eq!(
        runtime.try_remove_pane(&PaneId::named("rsi")),
        Err(ChartError::PaneNotFound {
            pane: PaneId::named("rsi"),
        })
    );
    runtime.try_ensure_pane(PaneId::named("rsi"), 0.3).unwrap();
    assert_eq!(runtime.panes[1].value_format, None);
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
fn subpane_autoscale_stays_stable_at_edge_and_ignores_offscreen_tail_upsert() {
    use gpui_kit::{Bounds, point, px, size};
    use gpui_klinechart_core::ValueConstraint;

    let mut runtime = ChartRuntime::new();
    let bars: Vec<Bar> = (0..40).map(|i| bar(i * 60, 100.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.05).unwrap();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));

    let mut vol = ValueSeries::with_constraint(ValueConstraint::NonNegative);
    let points: Vec<(i64, Option<f64>)> = bars
        .iter()
        .enumerate()
        .map(|(i, b)| {
            // Make index 37 drastically larger so leaking a 3rd bar at max_ro is obvious.
            let v = if i == 37 { 9_000.0 } else { 100.0 + i as f64 };
            (b.timestamp, Some(v))
        })
        .collect();
    vol.try_replace_all(&points).unwrap();
    let vol_id = runtime
        .try_add_series(
            vol,
            PaneId::named("vol"),
            SeriesAppearance::ThemeHistogram {
                use_candle_colors: false,
                overrides: HistogramStyleOverrides::default(),
            },
        )
        .unwrap();

    // Pan all the way to the right edge (only last 2 bars: 38 and 39).
    runtime.try_set_bar_spacing(11.3).unwrap();
    runtime.pan_by_pixels(-10_000.0);
    assert_eq!(runtime.visible_bar_range(), Some(38..40));
    let range_at_edge = runtime.pane_scale_range(&PaneId::named("vol")).unwrap();
    assert!(
        range_at_edge.1 < 500.0,
        "bar 37 leaked into 2-bar edge range: {range_at_edge:?}"
    );
    // Repeated drags past the edge must not mutate or flicker the subpane scale.
    for _ in 0..5 {
        assert!(!runtime.pan_by_pixels(-25.0));
        assert_eq!(
            runtime.pane_scale_range(&PaneId::named("vol")),
            Some(range_at_edge)
        );
    }

    // Pan into history so tail bar 39 is off-screen; upserting tail must not refit subpane.
    runtime.pan_by_pixels(10_000.0);
    assert_eq!(runtime.visible_bar_range(), Some(0..2));
    let history_range = runtime.pane_scale_range(&PaneId::named("vol")).unwrap();
    runtime
        .try_upsert_series_last(vol_id, bars[39].timestamp, Some(99_999.0))
        .unwrap();
    assert_eq!(
        runtime.pane_scale_range(&PaneId::named("vol")),
        Some(history_range)
    );
}

#[test]
fn try_set_subpane_scale_mode_log_failure_preserves_prior_range() {
    use crate::style::LineStyle;
    use gpui_kit::{Bounds, point, px, size};

    let bars: Vec<Bar> = (0..10).map(|i| bar(i * 60, 100.0 + i as f64)).collect();
    let mut runtime = ChartRuntime::new();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(500.0)),
    ));

    let mut osc = ValueSeries::new();
    osc.try_replace_all(&[
        (bars[0].timestamp, Some(-5.0)),
        (bars[9].timestamp, Some(10.0)),
    ])
    .unwrap();
    runtime
        .try_add_series(
            osc,
            PaneId::named("osc"),
            SeriesStyle::Line(LineStyle::default()),
        )
        .unwrap();
    runtime
        .try_set_pane_range(&PaneId::named("osc"), 1.0, 50.0)
        .unwrap();
    runtime
        .try_set_pane_auto_scale(&PaneId::named("osc"), true)
        .unwrap();
    let before_range = runtime.pane_scale_range(&PaneId::named("osc")).unwrap();
    // Overwrite scale range while keeping auto_scale = true to detect any clobbering on error.
    runtime.panes[1].scale.try_set_range(1.0, 50.0).unwrap();
    let sentinel_range = runtime.pane_scale_range(&PaneId::named("osc")).unwrap();
    assert_ne!(sentinel_range, before_range);
    assert_eq!(
        runtime.try_set_pane_scale_mode(&PaneId::named("osc"), ValueScaleMode::Logarithmic),
        Err(ChartError::ValueScale(ValueScaleError::NonPositiveValue {
            value: -5.0,
        }))
    );
    assert_eq!(runtime.panes[1].scale.mode(), ValueScaleMode::Linear);
    assert_eq!(
        runtime.pane_scale_range(&PaneId::named("osc")),
        Some(sentinel_range)
    );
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
fn runtime_pane_error_paths_and_symmetric_scale_modes() {
    use gpui_kit::{Bounds, point, px, size};

    let bars: Vec<Bar> = (0..10).map(|i| bar(i * 60, 100.0 + i as f64)).collect();
    let mut runtime = ChartRuntime::new();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(500.0)),
    ));

    // Main pane cannot be removed; out-of-bounds move fails cleanly.
    assert_eq!(
        runtime.try_remove_pane(&PaneId::Main),
        Err(ChartError::CannotRemoveMainPane)
    );
    assert_eq!(
        runtime.try_move_pane(&PaneId::Main, 99),
        Err(ChartError::InvalidPaneIndex {
            index: 99,
            count: 1,
        })
    );

    let missing = PaneId::named("missing");
    let expected_missing = Err(ChartError::PaneNotFound {
        pane: missing.clone(),
    });
    assert_eq!(runtime.try_move_pane(&missing, 0), expected_missing);
    assert_eq!(runtime.try_remove_pane(&missing), expected_missing);
    assert_eq!(
        runtime.try_set_pane_range(&missing, 0.0, 1.0),
        expected_missing
    );
    assert_eq!(
        runtime.try_set_pane_auto_scale(&missing, true),
        expected_missing
    );
    assert_eq!(
        runtime.try_reset_pane_scale(&missing, 0.07),
        expected_missing
    );
    assert_eq!(
        runtime.try_set_pane_scale_mode(&missing, ValueScaleMode::Logarithmic),
        expected_missing
    );
    assert_eq!(
        runtime.try_set_pane_scale_base(&missing, Some(50.0)),
        expected_missing
    );
    assert_eq!(runtime.try_set_pane_weight(&missing, 0.5), expected_missing);

    // Positive NonNegative line pane supports Percentage, IndexedTo100, explicit base,
    // and Logarithmic even when its linear floor starts at 0.0 and padding is large (0.5).
    let rsi = PaneId::named("rsi");
    let mut rsi_series = ValueSeries::non_negative();
    rsi_series
        .try_replace_all(&[
            (bars[0].timestamp, Some(20.0)),
            (bars[5].timestamp, Some(50.0)),
            (bars[9].timestamp, Some(80.0)),
        ])
        .unwrap();
    runtime
        .try_add_series(
            rsi_series,
            rsi.clone(),
            SeriesStyle::Line(crate::style::LineStyle::default()),
        )
        .unwrap();
    runtime.try_set_pane_scale_base(&rsi, Some(50.0)).unwrap();
    runtime
        .try_set_pane_scale_mode(&rsi, ValueScaleMode::Percentage)
        .unwrap();
    assert_eq!(
        runtime.pane_scale_mode(&rsi),
        Some(ValueScaleMode::Percentage)
    );
    runtime
        .try_set_pane_scale_mode(&rsi, ValueScaleMode::IndexedTo100)
        .unwrap();
    assert_eq!(
        runtime.pane_scale_mode(&rsi),
        Some(ValueScaleMode::IndexedTo100)
    );
    runtime
        .try_set_pane_scale_mode(&rsi, ValueScaleMode::Linear)
        .unwrap();
    runtime.value_padding = 0.5;
    assert_eq!(runtime.pane_scale_range(&rsi).unwrap().0, 0.0);
    runtime
        .try_set_pane_scale_mode(&rsi, ValueScaleMode::Logarithmic)
        .unwrap();
    assert_eq!(
        runtime.pane_scale_mode(&rsi),
        Some(ValueScaleMode::Logarithmic)
    );
    assert!(runtime.pane_scale_range(&rsi).unwrap().0 > 0.0);

    // Zero-locked histogram pane rejects Logarithmic atomically.
    let vol = PaneId::named("vol");
    let mut vol_series = ValueSeries::non_negative();
    vol_series
        .try_replace_all(&[
            (bars[0].timestamp, Some(100.0)),
            (bars[9].timestamp, Some(500.0)),
        ])
        .unwrap();
    runtime
        .try_add_series(
            vol_series,
            vol.clone(),
            SeriesStyle::Histogram(HistogramStyle::default()),
        )
        .unwrap();
    let vol_range_before = runtime.pane_scale_range(&vol);
    assert_eq!(
        runtime.try_set_pane_scale_mode(&vol, ValueScaleMode::Logarithmic),
        Err(ChartError::UnsupportedPaneScaleMode {
            mode: ValueScaleMode::Logarithmic,
        })
    );
    assert_eq!(runtime.pane_scale_mode(&vol), Some(ValueScaleMode::Linear));
    assert_eq!(runtime.pane_scale_range(&vol), vol_range_before);

    // Signed pane with negative visible data rejects Logarithmic atomically.
    let osc = PaneId::named("osc");
    let mut osc_series = ValueSeries::new();
    osc_series
        .try_replace_all(&[
            (bars[0].timestamp, Some(-5.0)),
            (bars[9].timestamp, Some(10.0)),
        ])
        .unwrap();
    runtime
        .try_add_series(
            osc_series,
            osc.clone(),
            SeriesStyle::Line(crate::style::LineStyle::default()),
        )
        .unwrap();
    let osc_range_before = runtime.pane_scale_range(&osc);
    assert_eq!(
        runtime.try_set_pane_scale_mode(&osc, ValueScaleMode::Logarithmic),
        Err(ChartError::ValueScale(ValueScaleError::NonPositiveValue {
            value: -5.0,
        }))
    );
    assert_eq!(runtime.pane_scale_mode(&osc), Some(ValueScaleMode::Linear));
    assert_eq!(runtime.pane_scale_range(&osc), osc_range_before);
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
fn runtime_try_set_main_series_style_refreshes_pane_policies() {
    use crate::style::MainSeriesAppearance;

    let bars: Vec<Bar> = (0..10).map(|i| bar(i * 60, 100.0 + i as f64)).collect();
    let mut runtime = ChartRuntime::new();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    assert!(!runtime.panes[0].has_histogram);
    assert!(!runtime.panes[0].all_non_negative);

    runtime
        .try_set_main_series_style(MainSeriesAppearance::Scalar(SeriesAppearance::Explicit(
            SeriesStyle::Histogram(HistogramStyle::default()),
        )))
        .unwrap();
    assert!(runtime.panes[0].has_histogram);

    // Switching back to Candlestick must clear histogram policy immediately.
    runtime
        .try_set_main_series_style(MainSeriesAppearance::Candlestick)
        .unwrap();
    assert!(!runtime.panes[0].has_histogram);
    assert!(!runtime.panes[0].all_non_negative);
    runtime
        .try_set_pane_scale_mode(&PaneId::Main, ValueScaleMode::Logarithmic)
        .unwrap();
    assert_eq!(
        runtime.pane_scale_mode(&PaneId::Main),
        Some(ValueScaleMode::Logarithmic)
    );
}

#[test]
fn runtime_non_negative_scalar_main_line_locks_linear_floor_and_allows_log() {
    use crate::pane::main_pane_is_non_negative;
    use crate::style::LineStyle;

    let mut series = ValueSeries::non_negative();
    series
        .try_replace_all(&[(0, Some(50.0)), (60, Some(100.0))])
        .unwrap();
    let mut runtime = ChartRuntime::new();
    runtime
        .try_set_main_series(series, SeriesStyle::Line(LineStyle::default()), 0.07)
        .unwrap();

    assert!(main_pane_is_non_negative(
        &runtime.model,
        runtime.main_series_style()
    ));
    assert!(runtime.panes[0].all_non_negative);
    assert!(runtime.pane_is_zero_locked(0));
    assert_eq!(runtime.panes[0].scale.min(), 0.0);

    // Zooming the linear axis keeps floor pinned at 0.0 with no jump.
    assert!(runtime.zoom_main_value_axis(0.5));
    assert_eq!(runtime.panes[0].scale.min(), 0.0);

    // Re-enable auto-scale and switch positive NonNegative line to Logarithmic.
    runtime.try_reset_pane_scale(&PaneId::Main, 0.07).unwrap();
    runtime
        .try_set_pane_scale_mode(&PaneId::Main, ValueScaleMode::Logarithmic)
        .unwrap();
    assert_eq!(
        runtime.pane_scale_mode(&PaneId::Main),
        Some(ValueScaleMode::Logarithmic)
    );
    assert!(runtime.panes[0].scale.min() > 0.0);
}

#[test]
fn runtime_per_pane_padding_persists_and_percentage_auto_anchors_base() {
    use crate::style::LineStyle;
    use gpui_kit::{Bounds, point, px, size};

    let bars: Vec<Bar> = (0..20).map(|i| bar(i * 60, 100.0 + i as f64)).collect();
    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    runtime.try_set_bars(&bars, 0.05).unwrap();

    let rsi = PaneId::named("rsi");
    let mut rsi_series = ValueSeries::new();
    let pts: Vec<(i64, Option<f64>)> = bars
        .iter()
        .enumerate()
        .map(|(i, b)| (b.timestamp, Some(40.0 + i as f64)))
        .collect();
    rsi_series.try_replace_all(&pts).unwrap();
    runtime
        .try_add_series(
            rsi_series,
            rsi.clone(),
            SeriesStyle::Line(LineStyle::default()),
        )
        .unwrap();

    // Resetting named pane with custom 0.25 padding must persist across refit without changing Main.
    runtime.try_reset_pane_scale(&rsi, 0.25).unwrap();
    assert_eq!(runtime.value_padding, 0.05);
    assert_eq!(runtime.panes[1].padding_fraction, Some(0.25));
    let expected_rsi_span = (59.0 - 40.0) * 1.5;
    let rsi_range_before = runtime.pane_scale_range(&rsi).unwrap();
    assert!(((rsi_range_before.1 - rsi_range_before.0) - expected_rsi_span).abs() < 1e-6);
    runtime.refit_auto_panes();
    assert_eq!(runtime.pane_scale_range(&rsi), Some(rsi_range_before));

    // Switching Main to Percentage without explicit base auto-anchors to first visible close.
    let first_vis_idx = runtime.current_view_range().start;
    let expected_base = bars[first_vis_idx].close;
    runtime
        .try_set_pane_scale_mode(&PaneId::Main, ValueScaleMode::Percentage)
        .unwrap();
    assert!((runtime.panes[0].scale.base() - expected_base).abs() < 1e-9);
    assert!(!runtime.panes[0].base_explicit);

    // Explicit base overrides auto-anchoring and persists across mode switches.
    runtime
        .try_set_pane_scale_base(&PaneId::Main, Some(1.0))
        .unwrap();
    assert!(runtime.panes[0].base_explicit);
    runtime
        .try_set_pane_scale_mode(&PaneId::Main, ValueScaleMode::Linear)
        .unwrap();
    runtime
        .try_set_pane_scale_mode(&PaneId::Main, ValueScaleMode::Percentage)
        .unwrap();
    assert_eq!(runtime.panes[0].scale.base(), 1.0);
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
fn runtime_percentage_base_explicit_vs_auto_and_visibility_invert_zoom_coords() {
    use crate::primitive::{
        Primitive, PrimitiveHit, PrimitiveHitPass, PrimitivePaintContext, PrimitiveScope,
    };
    use crate::style::{ChartStyleOverrides, LineStyle};
    use gpui_kit::{App, Bounds, Window, point, px, size};

    struct AutoscalePrim {
        scope: PrimitiveScope,
        lo: f64,
        hi: f64,
    }
    impl Primitive for AutoscalePrim {
        fn scope(&self) -> PrimitiveScope {
            self.scope.clone()
        }
        fn autoscale_info(
            &self,
            _model: &ChartModel,
            _range: std::ops::Range<usize>,
        ) -> Option<(f64, f64)> {
            Some((self.lo, self.hi))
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
            _pt: gpui_kit::Point<gpui_kit::Pixels>,
            _pass: PrimitiveHitPass,
            _ctx: &PrimitivePaintContext<'_>,
        ) -> Option<PrimitiveHit> {
            Some(PrimitiveHit::new("hit", None))
        }
    }

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(20.0), px(10.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..120)
        .map(|i| {
            let c = 100.0 + i as f64;
            Bar::new(1000 + i * 60, c, c + 2.0, c - 2.0, c, 100.0).unwrap()
        })
        .collect();
    runtime.try_set_bars(&bars, 0.05).unwrap();
    runtime.try_set_bar_spacing(16.0).unwrap();

    // 1. Dynamic auto-base follows leftmost visible bar while panning; explicit base stays pinned.
    runtime
        .try_set_pane_scale_mode(&PaneId::Main, ValueScaleMode::Percentage)
        .unwrap();
    let base_before_pan = runtime.pane_scale_base(&PaneId::Main).unwrap();
    assert_eq!(
        runtime.is_pane_scale_base_explicit(&PaneId::Main),
        Some(false)
    );
    assert!(runtime.pan_by_pixels(240.0));
    let base_after_pan = runtime.pane_scale_base(&PaneId::Main).unwrap();
    assert!(base_after_pan < base_before_pan);

    runtime
        .try_set_pane_scale_base(&PaneId::Main, Some(95.0))
        .unwrap();
    assert_eq!(
        runtime.is_pane_scale_base_explicit(&PaneId::Main),
        Some(true)
    );
    assert_eq!(runtime.pane_scale_base(&PaneId::Main), Some(95.0));
    assert!(runtime.pan_by_pixels(160.0));
    assert_eq!(runtime.pane_scale_base(&PaneId::Main), Some(95.0));

    // Reverting to None immediately restores dynamic anchoring.
    runtime
        .try_set_pane_scale_base(&PaneId::Main, None)
        .unwrap();
    assert_eq!(
        runtime.is_pane_scale_base_explicit(&PaneId::Main),
        Some(false)
    );
    let expected_first = bars[runtime.current_view_range().start].close;
    assert!((runtime.pane_scale_base(&PaneId::Main).unwrap() - expected_first).abs() < 1e-9);

    runtime
        .try_set_pane_scale_mode(&PaneId::Main, ValueScaleMode::Linear)
        .unwrap();

    // 2. Host coordinate round-trips + try_zoom_by validation and behavior.
    let ts = bars[100].timestamp;
    let x = runtime.time_to_x(ts).unwrap();
    assert_eq!(runtime.x_to_time(x), Some(ts));
    assert!(
        (runtime
            .x_to_logical(runtime.logical_to_x(100.0).unwrap())
            .unwrap()
            - 100.0)
            .abs()
            < 1e-9
    );
    let y = runtime.value_to_y(&PaneId::Main, 150.0).unwrap();
    assert!((runtime.y_to_value(&PaneId::Main, y).unwrap() - 150.0).abs() < 1e-9);
    assert_eq!(runtime.pane_at_window_y(y), Some(PaneId::Main));

    assert!(matches!(
        runtime.try_zoom_by(0.0, None),
        Err(ChartError::InvalidOption {
            field: "zoom_factor",
            value: 0.0,
        })
    ));
    let spacing_before = runtime.viewport_snapshot().0;
    assert!(runtime.try_zoom_by(1.5, Some(x)).unwrap());
    assert!(runtime.viewport_snapshot().0 > spacing_before);

    // 3. Inverted pane reverses Y coordinates.
    let y_low_normal = runtime.value_to_y(&PaneId::Main, 100.0).unwrap();
    let y_high_normal = runtime.value_to_y(&PaneId::Main, 200.0).unwrap();
    assert!(y_high_normal < y_low_normal);
    assert!(runtime.try_set_pane_inverted(&PaneId::Main, true).unwrap());
    assert!(!runtime.try_set_pane_inverted(&PaneId::Main, true).unwrap());
    assert_eq!(runtime.is_pane_inverted(&PaneId::Main), Some(true));
    let y_low_inv = runtime.value_to_y(&PaneId::Main, 100.0).unwrap();
    let y_high_inv = runtime.value_to_y(&PaneId::Main, 200.0).unwrap();
    assert!(y_low_inv < y_high_inv);
    runtime.try_set_pane_inverted(&PaneId::Main, false).unwrap();

    // 4. Series visibility excludes hidden series from autoscale and magnet snapping.
    let sub = PaneId::named("sub");
    let mut s_low = ValueSeries::new();
    let mut s_high = ValueSeries::new();
    let pts_low: Vec<(i64, Option<f64>)> = bars.iter().map(|b| (b.timestamp, Some(10.0))).collect();
    let pts_high: Vec<(i64, Option<f64>)> =
        bars.iter().map(|b| (b.timestamp, Some(500.0))).collect();
    s_low.try_replace_all(&pts_low).unwrap();
    s_high.try_replace_all(&pts_high).unwrap();
    runtime
        .try_add_series(s_low, sub.clone(), SeriesStyle::Line(LineStyle::default()))
        .unwrap();
    let sid_high = runtime
        .try_add_series(s_high, sub.clone(), SeriesStyle::Line(LineStyle::default()))
        .unwrap();
    runtime.refit_auto_panes();
    assert!(runtime.pane_scale_range(&sub).unwrap().1 >= 500.0);
    assert_eq!(runtime.is_series_visible(sid_high), Some(true));
    assert!(runtime.try_set_series_visible(sid_high, false).unwrap());
    assert!(!runtime.try_set_series_visible(sid_high, false).unwrap());
    assert_eq!(runtime.is_series_visible(sid_high), Some(false));
    assert!(runtime.pane_scale_range(&sub).unwrap().1 < 100.0);
    let sub_rect = runtime.pane_rect(1).unwrap();
    let snap = runtime
        .resolve_crosshair_at(
            (400.0, sub_rect.top + sub_rect.height * 0.5),
            crate::options::CrosshairMode::Magnet,
        )
        .unwrap();
    assert_eq!(snap.value, Some(10.0));

    // 5. Primitive visibility excludes hidden primitive from autoscale and hit-testing.
    let pid = runtime
        .try_add_primitive(Box::new(AutoscalePrim {
            scope: PrimitiveScope::Pane(PaneId::Main),
            lo: 1.0,
            hi: 1000.0,
        }))
        .unwrap();
    assert!(runtime.pane_scale_range(&PaneId::Main).unwrap().1 >= 1000.0);
    assert!(
        runtime
            .hit_test_primitives(point(px(200.0), px(120.0)))
            .is_some()
    );
    assert!(runtime.try_set_primitive_visible(pid, false).unwrap());
    assert_eq!(runtime.is_primitive_visible(pid), Some(false));
    assert!(runtime.pane_scale_range(&PaneId::Main).unwrap().1 < 500.0);
    assert_eq!(
        runtime.hit_test_primitives(point(px(200.0), px(120.0))),
        None
    );

    // 6. Hiding value and time axes expands plot_area to fill bounds and suppresses axis hits.
    let (_, _, w_with_axes, h_with_axes) = runtime.plot_area().unwrap();
    runtime
        .try_apply_style_overrides(&ChartStyleOverrides {
            show_value_axis: Some(false),
            show_time_axis: Some(false),
            ..Default::default()
        })
        .unwrap();
    let (_, _, w_hidden, h_hidden) = runtime.plot_area().unwrap();
    assert!(w_hidden > w_with_axes && h_hidden > h_with_axes);
    assert_eq!((w_hidden, h_hidden), (800.0, 600.0));
    assert_eq!(runtime.axis_pane_at((790.0, 100.0)), None);
    assert!(!runtime.point_in_time_axis((100.0, 595.0)));
}

#[test]
fn runtime_live_upsert_and_append_refit_auto_scale_and_respect_manual_or_history_view() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..60)
        .map(|i| bar(i * 60, 100.0 + (i % 5) as f64))
        .collect();
    runtime.try_set_bars(&bars, 0.08).unwrap();

    // 1. try_upsert_last (UpdatedLast) with new high refits auto-scaled main pane.
    let last = *bars.last().unwrap();
    let spiked = Bar::new(
        last.timestamp,
        last.open,
        last.high + 150.0,
        last.low,
        last.close + 100.0,
        last.volume,
    )
    .unwrap();
    runtime.try_upsert_last(spiked).unwrap();
    assert!(
        runtime.pane_scale_range(&PaneId::Main).unwrap().1 >= spiked.high,
        "UpdatedLast spike must expand auto-scaled main pane"
    );

    // 2. try_upsert_last (Appended) with new high refits auto-scaled main pane.
    let appended_upsert = Bar::new(
        last.timestamp + 60,
        spiked.close,
        spiked.high + 120.0,
        spiked.low,
        spiked.close + 50.0,
        last.volume,
    )
    .unwrap();
    runtime.try_upsert_last(appended_upsert).unwrap();
    assert!(
        runtime.pane_scale_range(&PaneId::Main).unwrap().1 >= appended_upsert.high,
        "Appended upsert spike must expand auto-scaled main pane"
    );

    // 3. try_append and try_append_bars refit auto-scaled main pane.
    let appended = Bar::new(
        appended_upsert.timestamp + 60,
        appended_upsert.close,
        appended_upsert.high + 200.0,
        appended_upsert.low,
        appended_upsert.close + 20.0,
        last.volume,
    )
    .unwrap();
    runtime.try_append(appended).unwrap();
    assert!(runtime.pane_scale_range(&PaneId::Main).unwrap().1 >= appended.high);

    let batch = [
        Bar::new(
            appended.timestamp + 60,
            appended.close,
            appended.high + 300.0,
            appended.low,
            appended.close + 10.0,
            last.volume,
        )
        .unwrap(),
        Bar::new(
            appended.timestamp + 120,
            appended.close,
            appended.high + 400.0,
            appended.low,
            appended.close + 10.0,
            last.volume,
        )
        .unwrap(),
    ];
    runtime.try_append_bars(&batch).unwrap();
    assert!(runtime.pane_scale_range(&PaneId::Main).unwrap().1 >= batch[1].high);

    // 4. Scrolled back into history: offscreen tail upsert/append must not alter visible range.
    runtime.try_set_bar_spacing(30.0).unwrap();
    runtime.pan_by_pixels(10_000.0);
    let hist_range = runtime.pane_scale_range(&PaneId::Main).unwrap();
    let tail = runtime.model.store().last().unwrap();
    runtime
        .try_upsert_last(
            Bar::new(
                tail.timestamp,
                tail.open,
                tail.high + 2_000.0,
                tail.low,
                tail.close,
                tail.volume,
            )
            .unwrap(),
        )
        .unwrap();
    assert_eq!(runtime.pane_scale_range(&PaneId::Main), Some(hist_range));

    // 5. Manual scale (auto_scale == false) stays untouched on visible live updates.
    runtime.scroll_to_realtime();
    runtime
        .try_set_pane_auto_scale(&PaneId::Main, false)
        .unwrap();
    let manual_range = runtime.pane_scale_range(&PaneId::Main).unwrap();
    let tail2 = runtime.model.store().last().unwrap();
    runtime
        .try_upsert_last(
            Bar::new(
                tail2.timestamp,
                tail2.open,
                tail2.high + 5_000.0,
                tail2.low,
                tail2.close,
                tail2.volume,
            )
            .unwrap(),
        )
        .unwrap();
    assert_eq!(runtime.pane_scale_range(&PaneId::Main), Some(manual_range));

    // 6. Scalar main series live upsert refits auto-scaled main pane.
    let mut scalar = ValueSeries::new();
    let pts: Vec<(i64, Option<f64>)> = (0..20).map(|i| (i * 60, Some(50.0 + i as f64))).collect();
    scalar.try_replace_all(&pts).unwrap();
    runtime
        .try_set_main_series(scalar, SeriesAppearance::ThemeArea, 0.08)
        .unwrap();
    runtime
        .try_upsert_main_series_last(19 * 60, Some(400.0))
        .unwrap();
    assert!(runtime.pane_scale_range(&PaneId::Main).unwrap().1 >= 400.0);
    runtime
        .try_upsert_main_series_last(20 * 60, Some(700.0))
        .unwrap();
    assert!(runtime.pane_scale_range(&PaneId::Main).unwrap().1 >= 700.0);
}

#[test]
fn runtime_main_pane_autoscale_includes_visible_external_series_and_conflation_buckets() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..20).map(|i| bar(i * 60, 100.0)).collect();
    runtime.try_set_bars(&bars, 0.08).unwrap();

    // Visible external series on Main above candle highs expands Main scale; hiding contracts it.
    let mut upper = ValueSeries::new();
    let upper_pts: Vec<(i64, Option<f64>)> =
        bars.iter().map(|b| (b.timestamp, Some(300.0))).collect();
    upper.try_replace_all(&upper_pts).unwrap();
    let sid = runtime
        .try_add_series(
            upper,
            PaneId::Main,
            SeriesAppearance::ThemeLine {
                palette_slot: 0,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();
    assert!(runtime.pane_scale_range(&PaneId::Main).unwrap().1 >= 300.0);

    runtime
        .try_upsert_series_last(sid, bars.last().unwrap().timestamp, Some(600.0))
        .unwrap();
    assert!(runtime.pane_scale_range(&PaneId::Main).unwrap().1 >= 600.0);

    runtime.try_set_series_visible(sid, false).unwrap();
    assert!(runtime.pane_scale_range(&PaneId::Main).unwrap().1 < 200.0);

    // Zoomed-out conflation bucket spanning past visible_bar_range includes the bucket spike high.
    let mut dense: Vec<Bar> = (0..2_000).map(|i| bar(i * 60, 100.0)).collect();
    runtime.scale_factor = 1.0;
    runtime.try_set_bars(&dense, 0.05).unwrap();
    runtime.try_set_bar_spacing(0.45).unwrap(); // conflation_step == 4
    let vis = runtime.visible_bar_range().unwrap();
    // Ensure a spike sits strictly before vis.start inside the same 4-bar bucket.
    let bucket_start = (vis.start / 4) * 4;
    let spike_idx = if bucket_start < vis.start {
        bucket_start
    } else {
        runtime.pan_by_pixels(-1.0);
        let vis2 = runtime.visible_bar_range().unwrap();
        let b2 = (vis2.start / 4) * 4;
        assert!(b2 < vis2.start, "expected partial edge bucket");
        b2
    };
    dense[spike_idx] = Bar::new(spike_idx as i64 * 60, 100.0, 999.0, 99.0, 100.0, 10.0).unwrap();
    let offset = runtime.model.time_scale().right_offset();
    let spacing = runtime.model.time_scale().bar_spacing();
    runtime.try_set_bars(&dense, 0.05).unwrap();
    runtime.try_set_bar_spacing(spacing).unwrap();
    runtime.try_set_right_offset(offset).unwrap();
    let vis_after = runtime.visible_bar_range().unwrap();
    assert!(spike_idx < vis_after.start);
    let main_range = runtime.pane_scale_range(&PaneId::Main).unwrap();
    assert!(
        main_range.1 >= 999.0,
        "conflated edge bucket spike at {spike_idx} (visible {vis_after:?}) must stay inside {main_range:?}"
    );
}

#[test]
fn runtime_bar_colors_main_visibility_and_last_price_subtitle() {
    use gpui_kit::{Bounds, point, px, size};

    use crate::CrosshairMode;
    use crate::style::{BarColorOverride, Color};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..10)
        .map(|i| Bar::new(1000 + i * 60, 100.0, 105.0, 95.0, 102.0, 50.0).unwrap())
        .collect();
    runtime.try_set_bars(&bars, 0.05).unwrap();
    runtime.fit_content();

    // Per-bar color overrides: set, prepend shifts alignment, replace clears.
    let gold = BarColorOverride::solid(Color::from_rgb_hex(0xf59e0b));
    let mut colors = vec![None; bars.len()];
    colors[2] = Some(gold);
    runtime.try_set_bar_colors(colors).unwrap();
    assert!(runtime.has_bar_colors());
    assert_eq!(runtime.bar_color(2), Some(gold));

    let older: Vec<Bar> = (0..3)
        .map(|i| Bar::new(820 + i * 60, 98.0, 101.0, 96.0, 99.0, 20.0).unwrap())
        .collect();
    runtime.try_prepend_bars(&older).unwrap();
    assert_eq!(runtime.bar_color(2), None);
    assert_eq!(runtime.bar_color(5), Some(gold));

    runtime.try_set_bars(&bars, 0.05).unwrap();
    assert!(!runtime.has_bar_colors());
    assert!(!runtime.clear_bar_colors());

    // Subtitle trims whitespace and keeps axis_width_signature stable across same-length digits.
    let sig_none = runtime.axis_width_signature().unwrap();
    assert!(!runtime.set_last_price_subtitle(Some("   ".to_owned())));
    assert!(runtime.set_last_price_subtitle(Some(" 04:59 ".to_owned())));
    assert_eq!(runtime.last_price_subtitle(), Some("04:59"));
    let sig_a = runtime.axis_width_signature().unwrap();
    assert_ne!(sig_none, sig_a);
    assert!(runtime.set_last_price_subtitle(Some("04:58".to_owned())));
    assert_eq!(runtime.axis_width_signature().unwrap(), sig_a);
    assert!(runtime.set_last_price_subtitle(Some("1:04:58".to_owned())));
    assert_ne!(runtime.axis_width_signature().unwrap(), sig_a);

    // Hiding main series suppresses primary magnet snap and falls back autoscale to main-pane series.
    let (plot_x, plot_y, plot_w, plot_h) = runtime.plot_area().unwrap();
    let tproj = runtime.model.time_projection(plot_x, plot_w).unwrap();
    let bx = tproj.bar_center_x(2).unwrap();
    let snapped_before = runtime
        .resolve_crosshair_at((bx, plot_y + plot_h * 0.1), CrosshairMode::Magnet)
        .unwrap();
    assert!(snapped_before.snapped);

    let prev_range = runtime.pane_scale_range(&PaneId::Main).unwrap();
    assert!(runtime.set_main_series_visible(false));
    assert!(!runtime.set_main_series_visible(false));
    // With nothing else on main pane, previous range is preserved.
    assert_eq!(runtime.pane_scale_range(&PaneId::Main), Some(prev_range));
    let snapped_hidden = runtime
        .resolve_crosshair_at((bx, plot_y + plot_h * 0.1), CrosshairMode::Magnet)
        .unwrap();
    assert!(!snapped_hidden.snapped);

    // Adding an external series on main pane takes over main autoscale while main bars are hidden.
    let mut ext = ValueSeries::new();
    ext.try_replace_all(
        &bars
            .iter()
            .map(|b| (b.timestamp, Some(500.0)))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    runtime
        .try_add_series(
            ext,
            PaneId::Main,
            SeriesAppearance::ThemeLine {
                palette_slot: 0,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();
    let ext_range = runtime.pane_scale_range(&PaneId::Main).unwrap();
    assert!(ext_range.0 <= 500.0 && ext_range.1 >= 500.0 && ext_range.0 > 200.0);

    // Scalar main series rejects bar color overrides.
    let mut scalar = ValueSeries::new();
    scalar
        .try_replace_all(&[(0, Some(10.0)), (60, Some(12.0))])
        .unwrap();
    runtime
        .try_set_main_series(scalar, SeriesAppearance::ThemeArea, 0.05)
        .unwrap();
    assert_eq!(
        runtime.try_set_bar_colors(vec![Some(gold)]),
        Err(ChartError::MainSeriesRequiresBars)
    );
}

#[test]
fn apply_autoscale_pixel_margins_preserves_exact_clearance_across_modes() {
    use crate::runtime::pane_policy::apply_autoscale_pixel_margins;

    // 1. Linear with zero padding expands exactly to requested (top_px, bottom_px).
    let (lo, hi) = apply_autoscale_pixel_margins(
        100.0,
        200.0,
        100.0,
        200.0,
        ValueScaleMode::Linear,
        false,
        false,
        false,
        200.0,
        0.0,
        20.0,
        30.0,
    );
    let scale = ValueScale::new(ValueScaleMode::Linear, lo, hi).unwrap();
    let proj = scale.projection(0.0, 200.0).unwrap();
    assert!((proj.value_to_y(200.0).unwrap() - 20.0).abs() < 1e-9);
    assert!((200.0 - proj.value_to_y(100.0).unwrap() - 30.0).abs() < 1e-9);

    // 2. No-op when existing padding already supplies sufficient clearance.
    let same = apply_autoscale_pixel_margins(
        100.0,
        200.0,
        80.0,
        220.0,
        ValueScaleMode::Linear,
        false,
        false,
        false,
        200.0,
        0.0,
        20.0,
        20.0,
    );
    assert_eq!(same, (80.0, 220.0));

    // 3. Non-finite and negative margins are ignored.
    let ignored = apply_autoscale_pixel_margins(
        100.0,
        200.0,
        100.0,
        200.0,
        ValueScaleMode::Linear,
        false,
        false,
        false,
        200.0,
        0.0,
        f64::NAN,
        -10.0,
    );
    assert_eq!(ignored, (100.0, 200.0));

    // 4. Logarithmic keeps strictly positive bounds and exact log-space pixel clearance.
    let (lo, hi) = apply_autoscale_pixel_margins(
        10.0,
        100.0,
        10.0,
        100.0,
        ValueScaleMode::Logarithmic,
        false,
        false,
        false,
        200.0,
        0.0,
        20.0,
        30.0,
    );
    assert!(lo > 0.0 && hi > lo);
    let log_scale = ValueScale::new(ValueScaleMode::Logarithmic, lo, hi).unwrap();
    let log_proj = log_scale.projection(0.0, 200.0).unwrap();
    assert!((log_proj.value_to_y(100.0).unwrap() - 20.0).abs() < 1e-9);
    assert!((200.0 - log_proj.value_to_y(10.0).unwrap() - 30.0).abs() < 1e-9);

    // 5. Percentage and IndexedTo100 preserve exact pixel ratios.
    for mode in [ValueScaleMode::Percentage, ValueScaleMode::IndexedTo100] {
        let (lo, hi) = apply_autoscale_pixel_margins(
            100.0, 200.0, 100.0, 200.0, mode, false, false, false, 200.0, 0.0, 24.0, 16.0,
        );
        let mut s = ValueScale::new(mode, lo, hi).unwrap();
        s.try_set_base(120.0).unwrap();
        let p = s.projection(0.0, 200.0).unwrap();
        assert!((p.value_to_y(200.0).unwrap() - 24.0).abs() < 1e-9);
        assert!((200.0 - p.value_to_y(100.0).unwrap() - 16.0).abs() < 1e-9);
    }

    // 6. Inverted scale maps asymmetric (top_px, bottom_px) to (low_px, high_px).
    let (lo, hi) = apply_autoscale_pixel_margins(
        100.0,
        200.0,
        100.0,
        200.0,
        ValueScaleMode::Linear,
        true,
        false,
        false,
        200.0,
        0.0,
        15.0,
        45.0,
    );
    let mut inv_scale = ValueScale::new(ValueScaleMode::Linear, lo, hi).unwrap();
    inv_scale.set_inverted(true);
    let inv_proj = inv_scale.projection(0.0, 200.0).unwrap();
    assert!((inv_proj.value_to_y(100.0).unwrap() - 15.0).abs() < 1e-9);
    assert!((200.0 - inv_proj.value_to_y(200.0).unwrap() - 45.0).abs() < 1e-9);

    // 7. Zero-locked NonNegative pane with bottom_inset keeps low == 0.0 and expands high.
    let (lo, hi) = apply_autoscale_pixel_margins(
        0.0,
        100.0,
        0.0,
        100.0,
        ValueScaleMode::Linear,
        false,
        true,
        true,
        190.0,
        10.0,
        19.0,
        25.0,
    );
    assert_eq!(lo, 0.0);
    let nn_scale = ValueScale::new(ValueScaleMode::Linear, lo, hi).unwrap();
    let nn_proj = nn_scale.projection(0.0, 190.0).unwrap();
    assert!((nn_proj.value_to_y(100.0).unwrap() - 19.0).abs() < 1e-9);

    // 8. Flat data expands symmetrically/asymmetrically without NaN or collapse.
    let (lo, hi) = apply_autoscale_pixel_margins(
        100.0,
        100.0,
        99.0,
        101.0,
        ValueScaleMode::Linear,
        false,
        false,
        false,
        100.0,
        0.0,
        65.0,
        0.0,
    );
    assert!(lo.is_finite() && hi.is_finite() && hi > lo);
    let flat_scale = ValueScale::new(ValueScaleMode::Linear, lo, hi).unwrap();
    let flat_proj = flat_scale.projection(0.0, 100.0).unwrap();
    assert!((flat_proj.value_to_y(100.0).unwrap() - 65.0).abs() < 1e-9);

    // 9. Short pane caps requested margins to 70% of proj_h.
    let (lo, hi) = apply_autoscale_pixel_margins(
        100.0,
        200.0,
        100.0,
        200.0,
        ValueScaleMode::Linear,
        false,
        false,
        false,
        100.0,
        0.0,
        80.0,
        80.0,
    );
    let cap_scale = ValueScale::new(ValueScaleMode::Linear, lo, hi).unwrap();
    let cap_proj = cap_scale.projection(0.0, 100.0).unwrap();
    assert!((cap_proj.value_to_y(200.0).unwrap() - 35.0).abs() < 1e-9);
    assert!((100.0 - cap_proj.value_to_y(100.0).unwrap() - 35.0).abs() < 1e-9);
}

#[test]
fn runtime_autoscale_margins_refit_on_mount_invert_resize_and_hide() {
    use crate::primitive::{Primitive, PrimitivePaintContext, PrimitiveScope};
    use gpui_kit::{App, Bounds, Window, point, px, size};

    struct MarginPrim {
        scope: PrimitiveScope,
        normal_margins: (f64, f64),
    }

    impl Primitive for MarginPrim {
        fn scope(&self) -> PrimitiveScope {
            self.scope.clone()
        }
        fn autoscale_margins(
            &self,
            _model: &ChartModel,
            _visible_range: std::ops::Range<usize>,
            _style: &ChartStyle,
            inverted: bool,
        ) -> (f64, f64) {
            if inverted {
                (self.normal_margins.1, self.normal_margins.0)
            } else {
                self.normal_margins
            }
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
        size(px(800.0), px(400.0)),
    ));
    let bars: Vec<Bar> = (0..20)
        .map(|i| Bar::new(1000 + i * 60, 100.0, 200.0, 100.0, 150.0, 10.0).unwrap())
        .collect();
    runtime.try_set_bars(&bars, 0.0).unwrap();
    runtime.value_padding = 0.0;

    let main_prim = runtime
        .try_add_primitive(Box::new(MarginPrim {
            scope: PrimitiveScope::Pane(PaneId::Main),
            normal_margins: (24.0, 48.0),
        }))
        .unwrap();

    let main_rect = runtime.pane_rect(runtime.main_pane_slot).unwrap();
    let y_hi = runtime.value_to_y(&PaneId::Main, 200.0).unwrap();
    let y_lo = runtime.value_to_y(&PaneId::Main, 100.0).unwrap();
    assert!((y_hi - main_rect.top - 24.0).abs() < 1e-6);
    assert!((main_rect.bottom() - y_lo - 48.0).abs() < 1e-6);

    // Inverting refits with swapped asymmetric margins.
    assert!(runtime.try_set_pane_inverted(&PaneId::Main, true).unwrap());
    let y_lo_inv = runtime.value_to_y(&PaneId::Main, 100.0).unwrap();
    let y_hi_inv = runtime.value_to_y(&PaneId::Main, 200.0).unwrap();
    assert!((y_lo_inv - main_rect.top - 48.0).abs() < 1e-6);
    assert!((main_rect.bottom() - y_hi_inv - 24.0).abs() < 1e-6);
    runtime.try_set_pane_inverted(&PaneId::Main, false).unwrap();

    // Hiding the primitive immediately drops its margin reservation.
    assert!(runtime.try_set_primitive_visible(main_prim, false).unwrap());
    assert_eq!(
        runtime.pane_scale_range(&PaneId::Main),
        Some((100.0, 200.0))
    );

    // Subpane fit_auto_panes, try_set_pane_weight, and resize_pane_boundary refit cleanly.
    let sub = PaneId::named("osc");
    let mut osc = ValueSeries::new();
    let pts: Vec<(i64, Option<f64>)> = bars
        .iter()
        .enumerate()
        .map(|(i, b)| (b.timestamp, Some(if i % 2 == 0 { 10.0 } else { 90.0 })))
        .collect();
    osc.try_replace_all(&pts).unwrap();
    runtime
        .try_add_series(
            osc,
            sub.clone(),
            SeriesAppearance::ThemeLine {
                palette_slot: 0,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();
    runtime
        .try_add_primitive(Box::new(MarginPrim {
            scope: PrimitiveScope::Pane(sub.clone()),
            normal_margins: (20.0, 30.0),
        }))
        .unwrap();

    let sub_slot = runtime.pane_slot(&sub).unwrap();
    let sub_rect_1 = runtime.pane_rect(sub_slot).unwrap();
    let sub_hi_1 = runtime.value_to_y(&sub, 90.0).unwrap();
    let sub_lo_1 = runtime.value_to_y(&sub, 10.0).unwrap();
    assert!((sub_hi_1 - sub_rect_1.top - 20.0).abs() < 1e-6);
    assert!((sub_rect_1.bottom() - sub_lo_1 - 30.0).abs() < 1e-6);

    runtime.try_set_pane_weight(&sub, 1.0).unwrap();
    let sub_rect_2 = runtime.pane_rect(sub_slot).unwrap();
    assert!(sub_rect_2.height > sub_rect_1.height + 10.0);
    let sub_hi_2 = runtime.value_to_y(&sub, 90.0).unwrap();
    let sub_lo_2 = runtime.value_to_y(&sub, 10.0).unwrap();
    assert!((sub_hi_2 - sub_rect_2.top - 20.0).abs() < 1e-6);
    assert!((sub_rect_2.bottom() - sub_lo_2 - 30.0).abs() < 1e-6);

    let main_w = runtime.pane_weight(runtime.main_pane_slot).unwrap();
    let sub_w = runtime.pane_weight(sub_slot).unwrap();
    assert!(runtime.resize_pane_boundary(0, 60.0, main_w, sub_w));
    let sub_rect_3 = runtime.pane_rect(sub_slot).unwrap();
    let sub_hi_3 = runtime.value_to_y(&sub, 90.0).unwrap();
    let sub_lo_3 = runtime.value_to_y(&sub, 10.0).unwrap();
    assert!((sub_hi_3 - sub_rect_3.top - 20.0).abs() < 1e-6);
    assert!((sub_rect_3.bottom() - sub_lo_3 - 30.0).abs() < 1e-6);
}

#[test]
fn runtime_multi_subpane_separator_drag_preserves_sibling_subpane_height() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..40).map(|i| bar(1000 + i * 60, 100.0)).collect();
    runtime.try_set_bars(&bars, 0.08).unwrap();

    let vol = PaneId::named("volume");
    let rsi = PaneId::named("rsi");
    runtime
        .try_add_series(
            volume_series(&bars),
            vol.clone(),
            SeriesAppearance::ThemeHistogram {
                use_candle_colors: true,
                overrides: HistogramStyleOverrides::default(),
            },
        )
        .unwrap();
    let rsi_series = signed_histogram_series(&bars);
    runtime
        .try_add_series(
            rsi_series,
            rsi.clone(),
            SeriesAppearance::ThemeLine {
                palette_slot: 0,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();

    let rects = runtime.pane_layout().unwrap();
    assert_eq!(rects.len(), 3);
    let (plot_x, _, _, _) = runtime.plot_area().unwrap();

    // 1. Grab Volume | RSI separator at +7.0px (inside widened 8px hit radius) and drag UP by 40px.
    let grab = (plot_x + 120.0, rects[1].bottom() + 7.0);
    runtime.pointer.cursor_local = Some(grab);
    assert_eq!(runtime.cursor_style(), CursorStyle::ResizeUpDown);
    assert!(runtime.begin_pointer_press(grab, 1, 0.0));
    assert!(matches!(
        runtime.pointer.drag,
        ActiveDrag::ResizePane { boundary: 1, .. }
    ));
    assert!(runtime.pointer_move((grab.0, grab.1 - 40.0), 10.0));
    assert!(!runtime.pointer_release(Some(grab.0), 20.0, true));

    let after_up = runtime.pane_layout().unwrap();
    assert!((after_up[2].height - (rects[2].height + 40.0)).abs() < 1e-6);
    assert!((after_up[0].height - (rects[0].height - 40.0)).abs() < 1e-6);
    assert!((after_up[1].height - rects[1].height).abs() < 1e-9);
    assert!((after_up[1].bottom() - (rects[1].bottom() - 40.0)).abs() < 1e-6);

    // 2. Drag further UP until Main hits MIN_PANE_HEIGHT: Volume still never shrinks.
    let grab2 = (plot_x + 120.0, after_up[1].bottom());
    assert!(runtime.begin_pointer_press(grab2, 1, 0.0));
    assert!(runtime.pointer_move((grab2.0, grab2.1 - 10_000.0), 10.0));
    assert!(!runtime.pointer_release(Some(grab2.0), 20.0, true));

    let clamped = runtime.pane_layout().unwrap();
    assert!((clamped[0].height - crate::layout::MIN_PANE_HEIGHT).abs() < 1e-6);
    assert!((clamped[1].height - rects[1].height).abs() < 1e-9);

    // 3. Drag Volume | RSI separator DOWN by 30px: RSI shrinks, Main grows, Volume unchanged.
    let grab3 = (plot_x + 120.0, clamped[1].bottom());
    assert!(runtime.begin_pointer_press(grab3, 1, 0.0));
    assert!(runtime.pointer_move((grab3.0, grab3.1 + 30.0), 10.0));
    assert!(!runtime.pointer_release(Some(grab3.0), 20.0, true));

    let after_down = runtime.pane_layout().unwrap();
    assert!((after_down[2].height - (clamped[2].height - 30.0)).abs() < 1e-6);
    assert!((after_down[0].height - (clamped[0].height + 30.0)).abs() < 1e-6);
    assert!((after_down[1].height - rects[1].height).abs() < 1e-9);

    // 4. Drag Main | Volume separator (boundary 0): Main and Volume trade height; RSI unchanged.
    let grab_top = (plot_x + 120.0, after_down[0].bottom());
    assert!(runtime.begin_pointer_press(grab_top, 1, 0.0));
    assert!(runtime.pointer_move((grab_top.0, grab_top.1 + 20.0), 10.0));
    assert!(!runtime.pointer_release(Some(grab_top.0), 20.0, true));

    let after_b0 = runtime.pane_layout().unwrap();
    assert!((after_b0[0].height - (after_down[0].height + 20.0)).abs() < 1e-6);
    assert!((after_b0[1].height - (after_down[1].height - 20.0)).abs() < 1e-6);
    assert!((after_b0[2].height - after_down[2].height).abs() < 1e-9);

    // 5. Add a 3rd subpane (`macd`): dragging RSI | MACD (boundary 2) preserves BOTH Volume and RSI.
    let macd = PaneId::named("macd");
    runtime
        .try_add_series(
            signed_histogram_series(&bars),
            macd,
            SeriesAppearance::ThemeLine {
                palette_slot: 1,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();
    let rects4 = runtime.pane_layout().unwrap();
    assert_eq!(rects4.len(), 4);
    let grab_b2 = (plot_x + 120.0, rects4[2].bottom());
    assert!(runtime.begin_pointer_press(grab_b2, 1, 0.0));
    assert!(runtime.pointer_move((grab_b2.0, grab_b2.1 - 15.0), 10.0));
    assert!(!runtime.pointer_release(Some(grab_b2.0), 20.0, true));

    let after_b2 = runtime.pane_layout().unwrap();
    assert!((after_b2[3].height - (rects4[3].height + 15.0)).abs() < 1e-6);
    assert!((after_b2[0].height - (rects4[0].height - 15.0)).abs() < 1e-6);
    assert!((after_b2[1].height - rects4[1].height).abs() < 1e-9);
    assert!((after_b2[2].height - rects4[2].height).abs() < 1e-9);

    // 6. Move Main to bottom ([vol, rsi, macd, main]); dragging Volume | RSI trades with Main.
    runtime.try_move_pane(&PaneId::Main, 3).unwrap();
    runtime.try_set_pane_weight(&PaneId::Main, 1.0).unwrap();
    let rects_bot = runtime.pane_layout().unwrap();
    let grab_bot_b0 = (plot_x + 120.0, rects_bot[0].bottom());
    assert!(runtime.begin_pointer_press(grab_bot_b0, 1, 0.0));
    assert!(runtime.pointer_move((grab_bot_b0.0, grab_bot_b0.1 + 25.0), 10.0));
    assert!(!runtime.pointer_release(Some(grab_bot_b0.0), 20.0, true));

    let after_bot_b0 = runtime.pane_layout().unwrap();
    assert!((after_bot_b0[0].height - (rects_bot[0].height + 25.0)).abs() < 1e-6);
    assert!((after_bot_b0[3].height - (rects_bot[3].height - 25.0)).abs() < 1e-6);
    assert!((after_bot_b0[1].height - rects_bot[1].height).abs() < 1e-9);
    assert!((after_bot_b0[2].height - rects_bot[2].height).abs() < 1e-9);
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
fn left_axis_width_signature_tracks_weight_changes_on_panes_without_left_scale() {
    use crate::pane::ValueScaleId;
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..10).map(|i| bar(i * 60, 100.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    runtime
        .try_add_series_on_scale(
            PaneId::Main,
            ValueScaleId::Left,
            volume_series(&bars),
            SeriesAppearance::ThemeLine {
                palette_slot: 0,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();
    let pane_b = PaneId::named("pane_b");
    runtime
        .try_add_series(
            sma2_series(&bars),
            pane_b.clone(),
            SeriesAppearance::ThemeLine {
                palette_slot: 1,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();

    let sig_before = runtime
        .left_axis_width_signature()
        .expect("main pane has a left scale");
    runtime.left_axis_width_sig = Some(sig_before);
    runtime.axis_width_sig = Some(runtime.axis_width_signature().unwrap());

    runtime.try_set_pane_weight(&pane_b, 2.5).unwrap();
    assert_eq!(runtime.left_axis_width_sig, None);
    assert_eq!(runtime.axis_width_sig, None);
    let sig_after = runtime.left_axis_width_signature().unwrap();
    assert_ne!(sig_before, sig_after);

    runtime.left_axis_width_sig = Some(sig_after);
    runtime.axis_width_sig = Some(runtime.axis_width_signature().unwrap());
    runtime.try_ensure_pane(pane_b.clone(), 0.75).unwrap();
    assert_eq!(runtime.left_axis_width_sig, None);
    assert_eq!(runtime.axis_width_sig, None);
    assert_ne!(sig_after, runtime.left_axis_width_signature().unwrap());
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
fn first_visible_positive_value_falls_back_to_external_series_on_main_pane() {
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let mut main_zero = ValueSeries::new();
    main_zero
        .try_replace_all(&[(0, Some(0.0)), (60, Some(-5.0)), (120, Some(0.0))])
        .unwrap();
    runtime
        .try_set_main_series(
            main_zero,
            SeriesAppearance::ThemeLine {
                palette_slot: 0,
                overrides: LineStyleOverrides::default(),
            },
            0.07,
        )
        .unwrap();
    let mut ext = ValueSeries::new();
    ext.try_replace_all(&[(0, Some(42.5)), (60, Some(50.0)), (120, Some(60.0))])
        .unwrap();
    runtime
        .try_add_series(
            ext,
            PaneId::Main,
            SeriesAppearance::ThemeLine {
                palette_slot: 1,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();
    runtime.fit_content();

    runtime
        .try_set_pane_scale_mode(&PaneId::Main, ValueScaleMode::Percentage)
        .unwrap();
    assert_eq!(runtime.pane_scale_base(&PaneId::Main), Some(42.5));

    runtime
        .try_set_pane_scale_mode(&PaneId::Main, ValueScaleMode::IndexedTo100)
        .unwrap();
    assert_eq!(runtime.pane_scale_base(&PaneId::Main), Some(42.5));

    // Also falls through when a positive main series is hidden.
    let mut rt2 = ChartRuntime::new();
    rt2.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars = [bar(0, 100.0), bar(60, 110.0)];
    rt2.try_set_bars(&bars, 0.07).unwrap();
    let mut ext2 = ValueSeries::new();
    ext2.try_replace_all(&[(0, Some(25.0)), (60, Some(30.0))])
        .unwrap();
    rt2.try_add_series(
        ext2,
        PaneId::Main,
        SeriesAppearance::ThemeLine {
            palette_slot: 1,
            overrides: LineStyleOverrides::default(),
        },
    )
    .unwrap();
    rt2.set_main_series_visible(false);
    rt2.fit_content();
    rt2.try_set_pane_scale_mode(&PaneId::Main, ValueScaleMode::Percentage)
        .unwrap();
    assert_eq!(rt2.pane_scale_base(&PaneId::Main), Some(25.0));
}

#[test]
fn blank_pane_and_scale_ids_fail_consistently_across_try_apis() {
    use crate::options::PinnedCrosshair;
    use crate::pane::ValueScaleId;
    use crate::primitive::{Primitive, PrimitivePaintContext, PrimitiveScope};
    use gpui_kit::{App, Window};

    struct BlankScopePrim(PaneId);
    impl Primitive for BlankScopePrim {
        fn scope(&self) -> PrimitiveScope {
            PrimitiveScope::Pane(self.0.clone())
        }
        fn paint_plot(&self, _ctx: &PrimitivePaintContext<'_>, _w: &mut Window, _cx: &mut App) {}
    }

    let mut runtime = ChartRuntime::new();
    let bars = [bar(0, 100.0), bar(60, 105.0)];
    runtime.try_set_bars(&bars, 0.07).unwrap();
    let sid = runtime
        .try_add_series(
            sma2_series(&bars),
            PaneId::Main,
            SeriesAppearance::ThemeLine {
                palette_slot: 0,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();

    for blank_pane in [PaneId::named(""), PaneId::named("   ")] {
        assert_eq!(
            runtime.try_ensure_pane(blank_pane.clone(), 1.0),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_move_pane(&blank_pane, 0),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_remove_pane(&blank_pane),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_set_pane_weight(&blank_pane, -1.0),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_set_pane_range(&blank_pane, 0.0, 1.0),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_set_pane_scale_range_for(&blank_pane, &ValueScaleId::Right, 0.0, 1.0),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_set_pane_auto_scale(&blank_pane, true),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_set_pane_auto_scale_for(&blank_pane, &ValueScaleId::Right, true),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_set_pane_padding(&blank_pane, Some(-1.0)),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_set_pane_scale_padding_for(&blank_pane, &ValueScaleId::Right, Some(-1.0)),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_reset_pane_scale(&blank_pane, -1.0),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_reset_pane_scale_for(&blank_pane, &ValueScaleId::Right),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_set_pane_scale_mode(&blank_pane, ValueScaleMode::Linear),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_set_pane_scale_mode_for(
                &blank_pane,
                &ValueScaleId::Right,
                ValueScaleMode::Linear,
            ),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_set_pane_inverted(&blank_pane, true),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_set_pane_scale_inverted_for(&blank_pane, &ValueScaleId::Right, true),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_set_pane_scale_base(&blank_pane, Some(10.0)),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_set_pane_scale_base_for(&blank_pane, &ValueScaleId::Right, Some(10.0)),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_set_pane_value_format(&blank_pane, None),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_set_pane_value_format_for(&blank_pane, &ValueScaleId::Right, None),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_set_pinned_crosshair(Some(PinnedCrosshair::new(
                blank_pane.clone(),
                None,
                100.0
            ))),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_add_series_on_scale(
                blank_pane.clone(),
                ValueScaleId::Right,
                sma2_series(&bars),
                SeriesAppearance::ThemeLine {
                    palette_slot: 0,
                    overrides: LineStyleOverrides::default(),
                },
            ),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_set_series_pane(sid, blank_pane.clone()),
            Err(ChartError::InvalidPaneId)
        );
        assert_eq!(
            runtime.try_add_primitive(Box::new(BlankScopePrim(blank_pane))),
            Err(ChartError::InvalidPaneId)
        );
    }

    for blank_scale in [ValueScaleId::overlay(""), ValueScaleId::overlay("  ")] {
        assert_eq!(
            runtime.try_set_pane_scale_range_for(&PaneId::Main, &blank_scale, 0.0, 1.0),
            Err(ChartError::InvalidScaleId)
        );
        assert_eq!(
            runtime.try_set_pane_auto_scale_for(&PaneId::Main, &blank_scale, true),
            Err(ChartError::InvalidScaleId)
        );
        assert_eq!(
            runtime.try_set_pane_scale_padding_for(&PaneId::Main, &blank_scale, Some(0.1)),
            Err(ChartError::InvalidScaleId)
        );
        assert_eq!(
            runtime.try_reset_pane_scale_for(&PaneId::Main, &blank_scale),
            Err(ChartError::InvalidScaleId)
        );
        assert_eq!(
            runtime.try_set_pane_scale_mode_for(
                &PaneId::Main,
                &blank_scale,
                ValueScaleMode::Linear
            ),
            Err(ChartError::InvalidScaleId)
        );
        assert_eq!(
            runtime.try_set_pane_scale_inverted_for(&PaneId::Main, &blank_scale, true),
            Err(ChartError::InvalidScaleId)
        );
        assert_eq!(
            runtime.try_set_pane_scale_base_for(&PaneId::Main, &blank_scale, Some(10.0)),
            Err(ChartError::InvalidScaleId)
        );
        assert_eq!(
            runtime.try_set_pane_value_format_for(&PaneId::Main, &blank_scale, None),
            Err(ChartError::InvalidScaleId)
        );
        assert_eq!(
            runtime.try_add_series_on_scale(
                PaneId::Main,
                blank_scale.clone(),
                sma2_series(&bars),
                SeriesAppearance::ThemeLine {
                    palette_slot: 0,
                    overrides: LineStyleOverrides::default(),
                },
            ),
            Err(ChartError::InvalidScaleId)
        );
        assert_eq!(
            runtime.try_set_series_scale(sid, blank_scale),
            Err(ChartError::InvalidScaleId)
        );
    }
}

#[test]
fn frame_pane_policy_matches_runtime_for_non_negative_histogram_pane() {
    use crate::pane::{PaneAxis, ValueScaleId, compute_pane_policies};
    use crate::style::MainSeriesStyle;

    let bars: Vec<Bar> = (0..10).map(|i| bar(i * 60, 100.0 + i as f64)).collect();
    let vol = volume_series(&bars);
    let vol_pane_id = PaneId::named("volume");
    let mut runtime = ChartRuntime::new();
    runtime.try_set_bars(&bars, 0.07).unwrap();
    runtime
        .try_add_series(
            vol.clone(),
            vol_pane_id.clone(),
            SeriesAppearance::ThemeHistogram {
                use_candle_colors: true,
                overrides: HistogramStyleOverrides::default(),
            },
        )
        .unwrap();
    let rt_vol = runtime.pane_by_id(&vol_pane_id).unwrap();
    let vol_style = runtime.external_series[0].style;

    // Fresh uninitialized PaneAxis fed through the shared helper used by paint_core for ChartFrame.
    let mut frame_panes = vec![
        PaneAxis::new(PaneId::Main, runtime.panes[0].scale.clone(), 1.0),
        PaneAxis::new(vol_pane_id.clone(), rt_vol.scale.clone(), 0.3),
    ];
    compute_pane_policies(
        &mut frame_panes,
        Some(0),
        &runtime.model,
        MainSeriesStyle::Candlestick,
        true,
        [(1usize, &ValueScaleId::Right, vol.constraint(), vol_style)],
    );

    let frame_vol = &frame_panes[1];
    assert_eq!(frame_vol.has_histogram, rt_vol.has_histogram);
    assert_eq!(frame_vol.all_non_negative, rt_vol.all_non_negative);
    assert_eq!(frame_vol.baseline, rt_vol.baseline);
    assert_eq!(frame_vol.baseline_low, rt_vol.baseline_low);
    assert_eq!(frame_vol.baseline_high, rt_vol.baseline_high);
    assert_eq!(
        frame_vol.min_move(runtime.style.value_min_move),
        rt_vol.min_move(runtime.style.value_min_move)
    );
    assert_eq!(frame_vol.min_move(runtime.style.value_min_move), 1.0);
    assert!(frame_vol.all_non_negative);
    assert!(frame_vol.has_histogram);
    assert_eq!(
        frame_vol.is_non_negative(&runtime.model, MainSeriesStyle::Candlestick, true),
        rt_vol.is_non_negative(&runtime.model, MainSeriesStyle::Candlestick, true)
    );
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
fn sync_panes_retains_pinned_and_mirrored_secondary_scales() {
    use crate::pane::ValueScaleId;

    let mut runtime = ChartRuntime::new();
    let bars: Vec<Bar> = (0..10).map(|i| bar(i * 60, 100.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.08).unwrap();

    // Unpinned overlay scale bound to a series is removed when series is removed.
    let sid = runtime
        .try_add_series_on_scale(
            PaneId::Main,
            ValueScaleId::overlay("temp"),
            sma2_series(&bars),
            SeriesAppearance::ThemeLine {
                palette_slot: 0,
                overrides: LineStyleOverrides::default(),
            },
        )
        .unwrap();
    // Pinned overlay scale survives with zero series.
    runtime
        .try_ensure_pane_scale(&PaneId::Main, ValueScaleId::overlay("pinned"))
        .unwrap();
    // Mirrored Left scale survives with zero series.
    runtime
        .try_set_pane_left_scale_mirrored(&PaneId::Main, true)
        .unwrap();

    // Rejects removing a scale still referenced by an external series.
    assert_eq!(
        runtime.try_remove_pane_scale(&PaneId::Main, &ValueScaleId::overlay("temp")),
        Err(ChartError::ValueScaleInUse {
            pane: PaneId::Main,
            scale: ValueScaleId::overlay("temp"),
            series_count: 1,
        })
    );

    runtime.try_remove_series(sid).unwrap();
    assert!(
        runtime
            .pane_scale_for(&PaneId::Main, &ValueScaleId::overlay("temp"))
            .is_none()
    );
    assert!(
        runtime
            .pane_scale_for(&PaneId::Main, &ValueScaleId::overlay("pinned"))
            .is_some()
    );
    assert!(
        runtime
            .pane_scale_for(&PaneId::Main, &ValueScaleId::Left)
            .is_some()
    );
    assert!(runtime.is_pane_left_scale_mirrored(&PaneId::Main));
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

#[test]
fn mirrored_log_left_rejects_non_positive_manual_and_preserves_autoscale_flag() {
    use crate::interaction::AxisDragSnapshot;
    use crate::pane::ValueScaleId;
    use gpui_kit::{Bounds, point, px, size};

    let mut runtime = ChartRuntime::new();
    runtime.set_bounds(Bounds::new(
        point(px(0.0), px(0.0)),
        size(px(800.0), px(600.0)),
    ));
    let bars: Vec<Bar> = (0..10).map(|i| bar(i * 60, 100.0 + i as f64)).collect();
    runtime.try_set_bars(&bars, 0.08).unwrap();
    runtime
        .try_set_pane_left_scale_mirrored(&PaneId::Main, true)
        .unwrap();
    runtime
        .try_set_pane_scale_mode_for(
            &PaneId::Main,
            &ValueScaleId::Left,
            ValueScaleMode::Logarithmic,
        )
        .unwrap();

    // Put Right in a tight positive range and verify zoom/scale/pan to <= 0 fail atomically.
    runtime
        .try_set_pane_scale_range_for(&PaneId::Main, &ValueScaleId::Right, 1.0, 10.0)
        .unwrap();
    let saved = runtime.pane_scale_range(&PaneId::Main).unwrap();
    assert!(!runtime.zoom_pane_scale(0, &ValueScaleId::Right, 5.0));
    assert_eq!(runtime.pane_scale_range(&PaneId::Main), Some(saved));
    assert_eq!(
        runtime
            .pane_scale_for(&PaneId::Main, &ValueScaleId::Left)
            .map(|s| (s.min(), s.max())),
        Some(saved)
    );

    assert!(!runtime.scale_pane_value_to(0, &ValueScaleId::Right, 200.0, 1.0, 10.0, 480.0));
    assert_eq!(runtime.pane_scale_range(&PaneId::Main), Some(saved));

    let snap = AxisDragSnapshot {
        start_y: 100.0,
        min: 1.0,
        max: 10.0,
    };
    assert!(!runtime.pan_pane_value_from_snapshot(0, snap, -300.0));
    assert_eq!(runtime.pane_scale_range(&PaneId::Main), Some(saved));

    // When autoscale pushes Right to <= 0, sync_mirrored_left_from_right leaves Left's range
    // and auto_scale consistent (does NOT flip Left's auto_scale to true).
    runtime.panes[0].scale.try_set_range(-5.0, 10.0).unwrap();
    runtime.panes[0].auto_scale = true;
    assert!(!runtime.sync_mirrored_left_from_right(0));
    let left_sec = runtime.panes[0]
        .secondary_scale(&ValueScaleId::Left)
        .unwrap();
    assert_eq!((left_sec.scale.min(), left_sec.scale.max()), saved);
    assert!(!left_sec.auto_scale);
}

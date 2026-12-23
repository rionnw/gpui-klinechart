use super::*;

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

    assert!(runtime.scroll_wheel(Some(sub_axis), 0.0, 60.0, false));
    assert!(!runtime.panes[1].auto_scale);
    assert!(runtime.panes[0].auto_scale);
    assert_eq!(
        (runtime.panes[0].scale.min(), runtime.panes[0].scale.max()),
        main_before
    );
    let sub_zoomed = (runtime.panes[1].scale.min(), runtime.panes[1].scale.max());
    assert!((sub_zoomed.1 - sub_zoomed.0) < (sub_before.1 - sub_before.0));

    // Horizontal wheel over a subpane axis is ignored.
    assert!(!runtime.scroll_wheel(Some(sub_axis), 60.0, 0.0, false));
    assert_eq!(
        (runtime.panes[1].scale.min(), runtime.panes[1].scale.max()),
        sub_zoomed
    );

    runtime.pointer.cursor_local = Some(sub_axis);
    assert_eq!(runtime.cursor_style(), CursorStyle::ResizeUpDown);
    assert!(runtime.handle_double_click(sub_axis));
    assert!(runtime.panes[1].auto_scale);
    assert_eq!(
        (runtime.panes[0].scale.min(), runtime.panes[0].scale.max()),
        main_before
    );
    assert!(
        (runtime.panes[1].scale.min() - sub_before.0).abs() < 1e-9
            && (runtime.panes[1].scale.max() - sub_before.1).abs() < 1e-9
    );

    assert!(runtime.scroll_wheel(Some(main_axis), 0.0, 60.0, false));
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
    assert!(runtime.scroll_wheel(Some(sub_axis), 0.0, 60.0, false));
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
    assert!(runtime.scroll_wheel(Some(volume_axis), 0.0, 60.0, false));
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
        let _ = runtime.scroll_wheel(Some(volume_axis), 0.0, -120.0, false);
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
    assert!(runtime.scroll_wheel(Some(signed_axis), 0.0, 60.0, false));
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
    assert!(runtime.scroll_wheel(Some(axis_point), 0.0, 60.0, false));
    let before = (runtime.panes[1].scale.min(), runtime.panes[1].scale.max());
    let plot_point = (plot_x + 50.0, rects[1].top + rects[1].height * 0.5);
    assert!(runtime.begin_pointer_press(plot_point, 1, 0.0));
    assert!(runtime.pointer_move((plot_point.0, plot_point.1 + 20.0), 10.0));
    assert!(!runtime.pointer_release(Some(plot_point.0), 20.0, true));
    assert!(runtime.panes[1].scale.min() > before.0);
    assert!(runtime.panes[1].scale.max() > before.1);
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
    assert!(runtime.scroll_wheel(Some(axis_point), 0.0, 60.0, false));
    assert_eq!(runtime.panes[2].scale.min(), 0.0);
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

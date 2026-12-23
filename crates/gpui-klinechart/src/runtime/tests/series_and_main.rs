use super::*;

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
    assert!(runtime.scroll_wheel(Some(signed_axis), 0.0, 60.0, false));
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
    assert!(runtime.scroll_wheel(Some(axis_point), 0.0, 60.0, false));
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

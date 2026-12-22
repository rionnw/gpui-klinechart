//! External-consumer smoke tests for the public crate surface.

use std::sync::Arc;

use gpui_klinechart::{
    AreaStyle, BaselineStyle, ChartError, ChartFrame, ChartOptions, ChartStyle, Color,
    CrosshairMode, HistogramColorMode, HistogramStyle, HistogramStyleOverrides, KLineChart,
    LineStyle, LineStyleOverrides, MainSeriesAppearance, MainSeriesStyle, PaneAxis, PaneId,
    Primitive, PrimitiveFrame, PrimitiveHit, PrimitiveHitPass, PrimitiveId, PrimitiveLayer,
    PrimitivePaintContext, PrimitiveScope, RenderPalette, SeriesAppearance, SeriesFrame, SeriesId,
    SeriesStyle, StyleError, ValueFormat,
};
use gpui_klinechart_core::{
    Bar, ChartModel, ChartModelError, TimeScale, TimeTickWeight, ValueConstraint, ValueScale,
    ValueScaleError, ValueScaleMode, ValueSeries, ValueSeriesError, align_timestamps_to_base,
    civil_time_parts, fitted_value_range,
};

#[test]
fn public_chart_options_and_style_surface_work() {
    let chart = KLineChart::new();
    assert_eq!(chart.bar_count(), 0);
    assert_eq!(chart.view_bar_count(), 0);
    assert_eq!(chart.options(), ChartOptions::default());
    assert_eq!(chart.options().crosshair_mode, CrosshairMode::Normal);
    assert_eq!(chart.crosshair_mode(), CrosshairMode::Normal);
    assert_eq!(chart.effective_crosshair_mode(), CrosshairMode::Normal);
    assert!(!chart.temporary_magnet_active());
    assert!(chart.style().validate().is_ok());

    let mut options = ChartOptions::default();
    options.default_bar_spacing = 9.0;
    options.min_bar_spacing = 0.25;
    let custom = KLineChart::try_with_options(options.clone()).expect("valid options");
    assert_eq!(custom.options(), options);

    let mut invalid = ChartOptions::default();
    invalid.time_drag_scale_px = 0.0;
    assert!(matches!(
        KLineChart::try_with_options(invalid),
        Err(ChartError::InvalidOption {
            field: "time_drag_scale_px",
            value,
        }) if value == 0.0
    ));

    let mut invalid_default_max = ChartOptions::default();
    invalid_default_max.max_bar_spacing = 4.0;
    invalid_default_max.default_bar_spacing = 6.0;
    assert!(matches!(
        KLineChart::try_with_options(invalid_default_max),
        Err(ChartError::InvalidOption {
            field: "default_bar_spacing",
            value,
        }) if value == 6.0
    ));

    let base = LineStyle::new(Color::from_rgb_hex(0x112233), 2.0).expect("valid line");
    let mut line_overrides = LineStyleOverrides::default();
    line_overrides.width = Some(3.0);
    let overridden = line_overrides.try_apply(&base).expect("valid override");
    assert_eq!(overridden.width, 3.0);
    assert_eq!(overridden.color, base.color);

    let mut font_override = gpui_klinechart::ChartStyleOverrides::default();
    font_override.font_family = Some("Inter".to_owned());
    let style = ChartStyle::dark()
        .try_with_overrides(&font_override)
        .expect("valid overrides");
    assert_eq!(style.font_family, "Inter");
    let mut empty_font_override = gpui_klinechart::ChartStyleOverrides::default();
    empty_font_override.font_family = Some(String::new());
    assert_eq!(
        ChartStyle::dark().try_with_overrides(&empty_font_override),
        Err(StyleError::EmptyFontFamily)
    );

    let offset = 28_800_000_i64;
    let formatter: gpui_klinechart::TimeFormatter =
        Arc::new(move |timestamp| format!("T{}", timestamp + offset));
    let mut fmt_override = gpui_klinechart::ChartStyleOverrides::default();
    fmt_override.time_formatter = Some(Some(formatter));
    let formatted = ChartStyle::dark()
        .try_with_overrides(&fmt_override)
        .expect("valid formatter");
    let time_formatter = formatted.time_formatter.as_ref().unwrap();
    assert_eq!(time_formatter(0), "T28800000");
    assert!(formatted.validate().is_ok());

    let mut tz_override = gpui_klinechart::ChartStyleOverrides::default();
    tz_override.time_zone_offset_seconds = Some(8 * 3_600);
    let offset_style = ChartStyle::dark()
        .try_with_overrides(&tz_override)
        .expect("valid timezone offset");
    assert_eq!(offset_style.time_zone_offset_seconds, 8 * 3_600);

    let mut tick_override = gpui_klinechart::ChartStyleOverrides::default();
    tick_override.tick_mark_density = Some(2.5);
    tick_override.entire_text_only = Some(false);
    tick_override.value_min_move = Some(0.001);
    let tick_style = ChartStyle::dark()
        .try_with_overrides(&tick_override)
        .expect("valid tick style overrides");
    assert_eq!(tick_style.tick_mark_density, 2.5);
    assert!(!tick_style.entire_text_only);
    assert_eq!(tick_style.value_min_move, 0.001);
}

#[test]
fn public_chart_frame_and_pane_surface_work() {
    let mut model = ChartModel::default();
    let bars: Vec<Bar> = (0..5)
        .map(|i| {
            Bar::new(
                i,
                10.0 + i as f64,
                11.0 + i as f64,
                9.0,
                10.5 + i as f64,
                100.0,
            )
            .unwrap()
        })
        .collect();
    model.store_mut().try_replace_all(&bars).unwrap();

    let style = ChartStyle::dark();
    let panes = [
        PaneAxis::main(ValueScale::new(ValueScaleMode::Linear, 9.0, 15.0).unwrap()),
        PaneAxis::new(
            PaneId::named("volume"),
            ValueScale::new(ValueScaleMode::Linear, 0.0, 200.0).unwrap(),
            0.3,
        ),
    ];
    let plot_panes = [PaneId::named("volume")];
    let _frame = ChartFrame::new(&model, &panes, &style)
        .with_cursor(Some((20.0, 20.0)))
        .with_crosshair_mode(CrosshairMode::Magnet)
        .with_conflation(false);
    assert_eq!(panes[1].id, PaneId::named("volume"));
    assert_eq!(panes[1].weight, 0.3);
    assert_eq!(plot_panes[0], PaneId::named("volume"));
    assert_eq!(PaneId::Main, PaneId::Main);

    let chart = KLineChart::new();
    assert_eq!(chart.pane_count(), 1);
    assert_eq!(chart.pane_ids(), vec![PaneId::Main]);
    assert_eq!(chart.pane_scale_range(&PaneId::named("missing")), None);
    assert_eq!(chart.external_crosshair(), None);
}

#[test]
fn public_core_view_filter_and_scale_surface_work() {
    let mut model = ChartModel::default();
    let bars: Vec<Bar> = (0..10)
        .map(|i| Bar::new(i * 10, 100.0, 101.0, 99.0, 100.0 + i as f64 * 0.1, 10.0).unwrap())
        .collect();
    model.store_mut().try_replace_all(&bars).unwrap();
    model.try_set_view_time_ranges(&[(20, 50)]).unwrap();
    assert_eq!(model.view_len(), 3);
    assert_eq!(model.view_timestamp(0), Some(20));
    assert_eq!(model.view_last_bar().unwrap().timestamp, 40);
    let mut scale = ValueScale::new(ValueScaleMode::Linear, 90.0, 120.0).unwrap();
    model.try_autoscale_value_scale(&mut scale, 0.0).unwrap();
    model.clear_view_time_ranges();
    assert_eq!(model.view_len(), 10);

    let ticks = scale.ticks(300.0, 36.0, 0.01, 0.0);
    assert!(ticks.len() >= 2);
    assert!(ticks.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(scale.tick_step(300.0, 36.0, 0.01) > 0.0);
    scale.try_set_range(80.0, 130.0).unwrap();
    scale.try_set_base(100.0).unwrap();
    assert_eq!((scale.min(), scale.max()), (80.0, 130.0));
    assert_eq!(
        scale.try_set_range(120.0, 90.0),
        Err(ValueScaleError::InvalidRange {
            min: 120.0,
            max: 90.0,
        })
    );
    let mut time = TimeScale::new(10.0).unwrap();
    time.try_set_bar_spacing(12.0).unwrap();
    time.try_set_right_offset(-2.0).unwrap();
    time.try_set_spacing_bounds(0.005, 80.0).unwrap();
    time.set_edge_locking(true, true);
    time.set_conflation_enabled(false);
    assert_eq!(time.bar_spacing(), 12.0);
    assert_eq!(time.right_offset(), -2.0);
    assert_eq!(time.effective_min_bar_spacing(800.0, 100), 8.0);
    assert_eq!(time.effective_max_bar_spacing(800.0, 100), 80.0);
    assert!(time.visible_logical_range(800.0, 100).is_some());

    let options = ChartOptions::default();
    assert_eq!(options.default_bar_spacing, 6.0);
    assert_eq!(options.default_right_offset, 5.0);
    assert!(options.shift_visible_range_on_new_bar);
    assert!(options.enable_conflation);
    model.try_set_view_time_ranges(&[(0, 0)]).unwrap_err();
    assert_eq!(
        model.try_autoscale_value_scale(&mut scale, -1.0),
        Err(ChartModelError::InvalidPadding { value: -1.0 })
    );

    assert_eq!(
        TimeTickWeight::between(1_767_225_599_999, 1_767_225_600_000, 0),
        Some(TimeTickWeight::Year)
    );
    assert_eq!(
        TimeTickWeight::between(1_767_225_600_000, 1_767_225_660_000, 0),
        Some(TimeTickWeight::Minute1)
    );
    assert_eq!(
        TimeTickWeight::between(1_767_225_660_000, 1_767_225_660_000, 0),
        None
    );
    assert_eq!(
        civil_time_parts(1_767_225_600_000, 8 * 3_600),
        (2026, 1, 1, 8, 0, 0, 0)
    );
}

#[test]
fn public_histogram_surface_works() {
    let style = HistogramStyle::default();
    assert!(style.validate().is_ok());
    assert_eq!(style.color_mode, HistogramColorMode::ByBaseline);
    let mut hist_overrides = HistogramStyleOverrides::default();
    hist_overrides.baseline = Some(2.0);
    hist_overrides.width_ratio = Some(0.5);
    hist_overrides.color_mode = Some(HistogramColorMode::ByBarDirection);
    let custom = hist_overrides
        .try_apply(&style)
        .expect("valid histogram overrides");
    assert_eq!(custom.baseline, 2.0);
    assert_eq!(custom.width_ratio, 0.5);
    assert_eq!(custom.color_mode, HistogramColorMode::ByBarDirection);

    let mut series = ValueSeries::non_negative();
    series
        .try_replace_all(&[(10, Some(1.0)), (20, Some(2.5))])
        .unwrap();
    assert_eq!(
        series.try_upsert_last(30, Some(-1.0)),
        Err(ValueSeriesError::NegativeValue {
            timestamp: 30,
            value: -1.0,
        })
    );
    let mut index_map = Vec::new();
    align_timestamps_to_base(&[10, 15, 20], series.timestamps(), &mut index_map);
    assert_eq!(index_map, vec![Some(0), None, Some(1)]);
    assert_eq!(
        fitted_value_range(1.0, 2.5, Some(0.0), 0.0, ValueConstraint::NonNegative),
        Some((0.0, 2.5))
    );

    let line_series_style = SeriesStyle::Line(LineStyle::default());
    let area_series_style = SeriesStyle::Area(AreaStyle::default());
    let baseline_series_style = SeriesStyle::Baseline(BaselineStyle::dark(100.0));
    let hist_series_style = SeriesStyle::Histogram(custom);
    assert!(line_series_style.validate().is_ok());
    assert!(area_series_style.validate().is_ok());
    assert!(baseline_series_style.validate().is_ok());
    assert!(hist_series_style.validate().is_ok());

    let main_style = MainSeriesStyle::Scalar(area_series_style);
    assert!(main_style.validate().is_ok());
    assert_eq!(MainSeriesStyle::default(), MainSeriesStyle::Candlestick);

    let vol_fmt = ValueFormat::volume();
    assert!(vol_fmt.validate().is_ok());
    assert_eq!(vol_fmt.min_move(), 1.0);
    assert_eq!(vol_fmt.format_value(1_500.0, 100.0), "1.5K");

    let chart = KLineChart::new();
    assert_eq!(chart.series_count(), 0);
    assert_eq!(chart.primitive_count(), 0);
    assert_eq!(chart.main_point_count(), 0);
    assert!(!chart.is_main_series_scalar());
    assert_eq!(chart.main_series_style(), MainSeriesStyle::Candlestick);
    let _: fn(&KLineChart, SeriesId, PrimitiveId) -> bool = |_, _, _| true;

    assert_eq!(PrimitiveLayer::default(), PrimitiveLayer::AboveSeries);
    let _scope = PrimitiveScope::FullStack;
    let _pass = PrimitiveHitPass::Plot;
    let _hit = PrimitiveHit::new("body", None);
    let _palette = RenderPalette::from_style(&ChartStyle::dark());
    let _app: SeriesAppearance = SeriesStyle::Line(LineStyle::default()).into();
    let _main_app: MainSeriesAppearance = MainSeriesStyle::Candlestick.into();
    let _frame_series = SeriesFrame::from_aligned(
        &PaneId::Main,
        &series,
        &index_map,
        SeriesStyle::Line(LineStyle::default()),
        &[],
    )
    .with_title("Demo");
    let _ = SeriesFrame::with_id;
    let _check_batch: fn(&mut KLineChart, &mut gpui_kit::Context<KLineChart>) = |c, cx| {
        c.batch(cx, |_, _| {});
    };
    let _key_cb: Option<gpui_klinechart::KeyCallback> = None;
    let _ = KLineChart::set_on_key_down;
    let _ = KLineChart::series_title;
    let _ = KLineChart::try_set_series_title;
    let _ = ChartModel::view_revision;
    let _ = ValueScale::ticks_with_edge_margins_into;
    let _ = KLineChart::try_set_series_title;
    let _ = SeriesStyle::resolve_color_at;
    let _ = SeriesFrame::value_at;
    let _ = SeriesFrame::resolved_color_at;
    let _ = PrimitivePaintContext::crosshair_index;
    let _ = PrimitivePaintContext::main_series_style;
    let _ = PrimitivePaintContext::format_raw_value;
    let _ = PrimitivePaintContext::resolved_value_axis_tag_y;
    let _ = PrimitivePaintContext::resolved_value_axis_tag_count;
    let _ = SeriesFrame::with_visible;
    let _ = ValueScale::is_inverted;
    let _ = ValueScale::set_inverted;
    let _ = KLineChart::is_series_visible;
    let _ = KLineChart::try_set_series_visible;
    let _ = KLineChart::is_primitive_visible;
    let _ = KLineChart::try_set_primitive_visible;
    let _ = KLineChart::time_to_x;
    let _ = KLineChart::logical_to_x;
    let _ = KLineChart::x_to_logical;
    let _ = KLineChart::x_to_time;
    let _ = KLineChart::value_to_y;
    let _ = KLineChart::y_to_value;
    let _ = KLineChart::pane_at_y;
    let _ = KLineChart::layout_metrics;
    let _ = KLineChart::window_to_local;
    let _ = KLineChart::local_to_window;
    let _ = KLineChart::time_to_local_x;
    let _ = KLineChart::logical_to_local_x;
    let _ = KLineChart::local_x_to_logical;
    let _ = KLineChart::local_x_to_time;
    let _ = KLineChart::value_to_local_y;
    let _ = KLineChart::local_y_to_value;
    let _ = KLineChart::value_to_local_y_for;
    let _ = KLineChart::local_y_to_value_for;
    let _ = KLineChart::pane_at_local_y;
    let _ = KLineChart::pinned_crosshair;
    let _ = KLineChart::try_set_pinned_crosshair;
    let _ = KLineChart::clear_pinned_crosshair;
    let _ = MainSeriesStyle::HollowCandlestick;
    let _ = MainSeriesAppearance::HollowCandlestick;
    let _tz_res: Option<gpui_klinechart::TimeZoneOffsetResolver> = None;
    let _ = KLineChart::try_zoom_by;
    let _ = KLineChart::pane_scale_base;
    let _ = KLineChart::is_pane_scale_base_explicit;
    let _ = KLineChart::try_set_pane_scale_base;
    let _ = KLineChart::is_pane_inverted;
    let _ = KLineChart::try_set_pane_inverted;
    assert_eq!(
        chart.with_style(|s| s.label_font_size),
        chart.style().label_font_size
    );
    assert_eq!(
        chart.with_options(|o| o.default_bar_spacing),
        chart.options().default_bar_spacing
    );
    let _ = KLineChart::clear_bars;
    let _ = KLineChart::try_set_bar_color_at;
    let _ = KLineChart::series_ids;
    let _ = KLineChart::series_pane;
    let _ = KLineChart::series_style;
    let _ = KLineChart::try_set_series_point_color_at;
    let _ = KLineChart::try_clear_series_point_colors;
    let _ = KLineChart::try_set_pane_padding;
    let _ = PrimitiveFrame::new;
    fn _check_primitive<T: Primitive>(
        p: &T,
        ctx: Option<&PrimitivePaintContext<'_>>,
        _: Option<&PrimitiveFrame<'_>>,
    ) {
        let _ = p.is_hit_testable();
        if let Some(ctx) = ctx {
            let mut tags = Vec::new();
            p.collect_value_axis_tags(ctx, &mut tags);
        }
    }
}

#[test]
fn prelude_exports_expected_core_and_chart_types() {
    use gpui_klinechart::prelude::*;

    fn assert_exists<T>() {}
    fn assert_primitive(_: Option<&dyn Primitive>) {}

    assert_exists::<Bar>();
    assert_exists::<BarStore>();
    assert_exists::<ChartModel>();
    assert_exists::<ValueConstraint>();
    assert_exists::<ValueScaleMode>();
    assert_exists::<ValueSeries>();
    assert_exists::<BarColorOverride>();
    assert_exists::<ChartError>();
    assert_exists::<ChartEvent>();
    assert_exists::<ChartLayoutMetrics>();
    assert_exists::<ChartOptions>();
    assert_exists::<ChartStyle>();
    assert_exists::<ChartStyleOverrides>();
    assert_exists::<Color>();
    assert_exists::<CrosshairMode>();
    assert_exists::<PinnedCrosshair>();
    assert_exists::<HistogramStyle>();
    assert_exists::<HistogramStyleOverrides>();
    assert_exists::<KLineChart>();
    assert_exists::<LinePattern>();
    assert_exists::<LineStyle>();
    assert_exists::<LineStyleOverrides>();
    assert_exists::<LineType>();
    assert_exists::<MainSeriesAppearance>();
    assert_exists::<MainSeriesStyle>();
    assert_exists::<PaneId>();
    assert_exists::<PointerAction>();
    assert_exists::<PointerEventKind>();
    assert_exists::<PrimitiveId>();
    assert_exists::<PrimitiveLayer>();
    assert_exists::<PrimitiveScope>();
    assert_exists::<SeriesAppearance>();
    assert_exists::<SeriesId>();
    assert_exists::<SeriesStyle>();
    assert_exists::<ValueFormat>();
    assert_primitive(None);
    let _ = ChartStyle::dark();
}

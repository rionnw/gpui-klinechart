//! External public-API integration tests for `gpui-klinechart-charts`.
//!
//! Exercises the crate solely through its public surface across every feature
//! combination (`--no-default-features`, each chart feature standalone,
//! `serde`, and `--all-features`).

use std::error::Error;
use std::fmt::Debug;

use gpui_klinechart::{Color, LineStyle, TrendPalette};
use gpui_klinechart_charts::{ChartsError, DivergingColorScale};

fn assert_error_traits<T: Error + Clone + PartialEq + Debug + Send + Sync + 'static>() {}

fn describe_charts_error(err: &ChartsError) -> &'static str {
    match err {
        ChartsError::InvalidPositiveValue { .. } => "positive",
        ChartsError::InvalidNonNegativeValue { .. } => "non_negative",
        ChartsError::InvalidFiniteValue { .. } => "finite",
        ChartsError::InvalidPaddingFraction { .. } => "padding",
        ChartsError::InvalidRatio { .. } => "ratio",
        ChartsError::InvalidValueRange { .. } => "range",
        ChartsError::InvalidColorDomain { .. } => "color_domain",
        ChartsError::InvalidTotalSlots { .. } => "slots",
        ChartsError::Style(_) => "style",
        _ => "other",
    }
}

#[test]
fn charts_error_public_surface_and_style_conversion() {
    assert_error_traits::<ChartsError>();

    let mut bad_line = LineStyle::default();
    bad_line.width = 0.0;
    let style_err: ChartsError = bad_line
        .validate()
        .expect_err("zero line width must fail style validation")
        .into();
    assert!(matches!(style_err, ChartsError::Style(_)));
    assert_eq!(describe_charts_error(&style_err), "style");
    let style_msg = style_err.to_string();
    assert!(!style_msg.is_empty());
    assert!(!style_msg.ends_with('.'));

    let cases = [
        (
            ChartsError::InvalidPositiveValue {
                field: "downsample_min_spacing_px",
                value: -1.0,
            },
            "positive",
        ),
        (
            ChartsError::InvalidNonNegativeValue {
                field: "cell_gap",
                value: -0.5,
            },
            "non_negative",
        ),
        (
            ChartsError::InvalidFiniteValue {
                field: "reference_line_value",
                value: f64::NAN,
            },
            "finite",
        ),
        (
            ChartsError::InvalidPaddingFraction { value: 0.5 },
            "padding",
        ),
        (
            ChartsError::InvalidRatio {
                field: "drawdown_height_ratio",
                value: 0.8,
            },
            "ratio",
        ),
        (
            ChartsError::InvalidValueRange {
                min: 10.0,
                max: 5.0,
            },
            "range",
        ),
        (
            ChartsError::InvalidColorDomain {
                min: 1.0,
                center: 0.0,
                max: 2.0,
            },
            "color_domain",
        ),
        (ChartsError::InvalidTotalSlots { slots: 0 }, "slots"),
    ];

    for (err, expected_kind) in cases {
        assert_eq!(describe_charts_error(&err), expected_kind);
        let msg = err.to_string();
        assert!(!msg.is_empty());
        assert!(!msg.ends_with('.'));
        assert!(msg.chars().next().is_some_and(|c| c.is_ascii_lowercase()));
    }
}

#[test]
fn diverging_color_scale_public_surface() {
    let dark = DivergingColorScale::dark(TrendPalette::green_up_dark(), 4.0);
    let light = DivergingColorScale::light(TrendPalette::red_up_light(), 5.0)
        .with_domain(-5.0, 0.0, 5.0)
        .with_trend_palette(TrendPalette::red_up_dark())
        .with_neutral_background(Color::from_rgb_hex(0x334155));

    assert!(dark.validate().is_ok());
    assert!(light.validate().is_ok());
    assert_eq!(dark.sample(0.0), dark.neutral_background);
    assert_eq!(dark.sample(4.0), TrendPalette::green_up_dark().up);
    assert_eq!(dark.sample(-4.0), TrendPalette::green_up_dark().down);
    assert!(
        dark.with_domain(2.0, 1.0, 3.0).validate().is_err(),
        "unordered color domain must fail validation"
    );
    let _fg = DivergingColorScale::contrast_text_color(light.sample(3.0));
}

#[cfg(feature = "sparkline")]
mod sparkline_public_api {
    use std::fmt::Debug;
    use std::sync::Arc;

    use gpui_kit::{
        AppContext as _, Bounds, Context, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, Window, canvas, div, point, px, size,
    };
    use gpui_klinechart::{Color, LinePattern, LineStyle, LineType, TrendPalette};
    use gpui_klinechart_charts::sparkline as sparkline_mod;
    use gpui_klinechart_charts::{
        ChartsError, Sparkline, SparklineDownsample, SparklineStyle, paint_sparkline, sparkline,
    };

    static STATIC_PRICES: [f64; 5] = [100.0, 102.5, 101.0, 104.2, 103.8];

    fn assert_value_traits<T: Copy + Clone + Debug + PartialEq + Send + Sync + 'static>() {}

    fn assert_into_element<T: IntoElement>(_elem: T) {}

    fn downsample_kind(mode: SparklineDownsample) -> &'static str {
        match mode {
            SparklineDownsample::None => "none",
            SparklineDownsample::Lttb { .. } => "lttb",
            SparklineDownsample::MinMax { .. } => "min_max",
            _ => "other",
        }
    }

    #[test]
    fn sparkline_style_constructors_builders_and_validation() {
        assert_value_traits::<SparklineStyle>();
        assert_value_traits::<SparklineDownsample>();

        let root_style: SparklineStyle = SparklineStyle::default();
        let mod_style: sparkline_mod::SparklineStyle = sparkline_mod::SparklineStyle::default();
        assert_eq!(root_style, mod_style);
        assert_eq!(
            SparklineDownsample::default(),
            sparkline_mod::SparklineDownsample::Lttb {
                min_spacing_px: 2.5
            }
        );
        assert_eq!(downsample_kind(SparklineDownsample::None), "none");
        assert_eq!(
            downsample_kind(SparklineDownsample::Lttb {
                min_spacing_px: 2.5
            }),
            "lttb"
        );
        assert_eq!(
            downsample_kind(SparklineDownsample::MinMax { bucket_px: 1.5 }),
            "min_max"
        );

        let palettes = [
            TrendPalette::green_up_dark(),
            TrendPalette::green_up_light(),
            TrendPalette::red_up_dark(),
            TrendPalette::red_up_light(),
        ];
        for palette in palettes {
            let area_up = SparklineStyle::area_for_change(1.5, palette);
            assert_eq!(area_up.line.color, palette.up);
            assert_eq!(area_up.fill_bottom_color.map(Color::a), Some(0));
            assert!(area_up.validate().is_ok());

            let area_down = SparklineStyle::area_for_change(-1.5, palette);
            assert_eq!(area_down.line.color, palette.down);
            assert_eq!(area_down.fill_bottom_color.map(Color::a), Some(0));

            let area_flat = SparklineStyle::area_for_change(0.0, palette);
            assert_eq!(area_flat.line.color, palette.neutral);
            assert_eq!(area_flat.fill_bottom_color.map(Color::a), Some(0));

            let line_up = SparklineStyle::line_for_change(2.0, palette);
            assert_eq!(line_up.line.color, palette.up);
            assert_eq!(line_up.fill_top_color, None);
            assert_eq!(line_up.fill_bottom_color, None);
            assert!(line_up.validate().is_ok());
        }

        let base_color = Color::from_rgb_hex(0x26a69a);
        let top_rgb = Color::from_rgb_hex(0x112233);
        let bottom_rgb = Color::from_rgb_hex(0x445566);
        let mut ref_line = LineStyle::default();
        ref_line.pattern = LinePattern::Dashed {
            dash: 4.0,
            gap: 2.0,
        };

        let built = SparklineStyle::area(base_color)
            .with_line_width(2.0)
            .with_fill_colors(top_rgb, bottom_rgb)
            .with_fill_alpha(110, 8)
            .with_padding(0.1)
            .with_value_range(90.0, 120.0)
            .with_reference_line(100.0, ref_line)
            .with_total_slots(240)
            .with_downsample(SparklineDownsample::MinMax { bucket_px: 1.5 });
        assert!(built.validate().is_ok());
        assert_eq!(built.without_fill().fill_top_color, None);

        let mut step_style = SparklineStyle::line(Color::from_rgb_hex(0x58a6ff));
        step_style.line.line_type = LineType::Step;
        assert!(step_style.validate().is_ok());

        assert!(matches!(
            root_style.with_line_width(0.0).validate(),
            Err(ChartsError::Style(_))
        ));
        assert!(matches!(
            root_style.with_total_slots(0).validate(),
            Err(ChartsError::InvalidTotalSlots { slots: 0 })
        ));
    }

    #[test]
    fn sparkline_accepts_multiple_container_types() {
        let style = SparklineStyle::default();
        let vec_elem: Sparkline<Vec<f64>> = sparkline(vec![1.0, 2.0, 3.0], style);
        let arc_data: Arc<[f64]> = Arc::from([1.0, 2.0, 3.0]);
        let arc_elem: Sparkline<Arc<[f64]>> = sparkline(arc_data, style);
        let array_elem: Sparkline<[f64; 4]> = sparkline([1.0, 2.0, 3.0, 4.0], style);
        let slice_elem: Sparkline<&'static [f64]> =
            sparkline_mod::sparkline(&STATIC_PRICES[..], style);

        assert_into_element(vec_elem);
        assert_into_element(arc_elem);
        assert_into_element(array_elem);
        assert_into_element(slice_elem);
    }

    struct PublicApiView {
        dense_arc: Arc<[f64]>,
        gapped_vec: Vec<f64>,
        ref_line: LineStyle,
    }

    impl Render for PublicApiView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let lttb_style = SparklineStyle::area_for_change(2.5, TrendPalette::red_up_dark())
                .with_reference_line(100.0, self.ref_line)
                .with_total_slots(240)
                .with_downsample(SparklineDownsample::Lttb {
                    min_spacing_px: 2.5,
                });

            let mut step_minmax_style =
                SparklineStyle::area_for_change(-1.5, TrendPalette::green_up_dark())
                    .with_downsample(SparklineDownsample::MinMax { bucket_px: 1.0 });
            step_minmax_style.line.line_type = LineType::Step;
            step_minmax_style.line.pattern = LinePattern::Dashed {
                dash: 4.0,
                gap: 2.0,
            };

            let raw_line_style = SparklineStyle::line(Color::from_rgb_hex(0x58a6ff))
                .without_fill()
                .with_value_range(98.0, 106.0)
                .with_downsample(SparklineDownsample::None);

            let ref_line = self.ref_line;
            let direct_paint = canvas(
                |_, _, _| (),
                move |bounds, (), window, _cx| {
                    let normal = SparklineStyle::area(Color::from_rgb_hex(0x26a69a))
                        .with_reference_line(100.0, ref_line);
                    paint_sparkline(&[98.0, 101.0, 99.5, 103.0], &normal, bounds, window);
                    sparkline_mod::paint_sparkline(&[], &normal, bounds, window);
                    paint_sparkline(&[42.0], &normal, bounds, window);
                    paint_sparkline(&[-f64::MAX, 0.0, f64::MAX], &normal, bounds, window);

                    let zero_bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(0.0), px(0.0)));
                    paint_sparkline(&[1.0, 2.0], &normal, zero_bounds, window);
                },
            )
            .size_full();

            div()
                .flex()
                .flex_col()
                .size_full()
                .child(
                    div()
                        .w(px(220.0))
                        .h(px(64.0))
                        .child(sparkline(Arc::clone(&self.dense_arc), lttb_style)),
                )
                .child(
                    div()
                        .w(px(220.0))
                        .h(px(64.0))
                        .child(sparkline(self.gapped_vec.clone(), step_minmax_style)),
                )
                .child(
                    div()
                        .w(px(220.0))
                        .h(px(64.0))
                        .child(sparkline(&STATIC_PRICES[..], raw_line_style)),
                )
                .child(div().w(px(220.0)).h(px(64.0)).child(direct_paint))
        }
    }

    #[gpui_kit::test]
    fn headless_sparkline_element_and_paint_sparkline_end_to_end(cx: &mut TestAppContext) {
        let dense: Vec<f64> = (0..160)
            .map(|i| 100.0 + (i as f64 * 0.12).sin() * 4.0)
            .collect();
        let dense_arc: Arc<[f64]> = Arc::from(dense);
        let gapped_vec = vec![100.0, 102.0, f64::NAN, 101.0, f64::INFINITY, 99.0, 97.5];
        let mut ref_line = LineStyle::default();
        ref_line.pattern = LinePattern::Dashed {
            dash: 3.0,
            gap: 3.0,
        };

        let window = cx.open_window(size(px(260.0), px(360.0)), |_w, _cx| PublicApiView {
            dense_arc,
            gapped_vec,
            ref_line,
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("draw public API sparkline window");
    }

    #[gpui_kit::test]
    fn sparkline_invalid_style_paints_no_quads(cx: &mut TestAppContext) {
        struct InvalidSparklineView;
        impl Render for InvalidSparklineView {
            fn render(
                &mut self,
                _window: &mut Window,
                _cx: &mut Context<Self>,
            ) -> impl IntoElement {
                let bad = SparklineStyle::default().with_line_width(0.0);
                assert!(bad.validate().is_err());
                sparkline(vec![1.0, 2.0, 3.0], bad)
            }
        }
        let window = cx.open_window(size(px(200.0), px(60.0)), |_w, _cx| InvalidSparklineView);
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
            assert!(window.painted_quads().is_empty());
        })
        .expect("draw invalid sparkline window");
    }
}

#[cfg(feature = "treemap")]
mod treemap_public_api {
    use gpui_kit::{AppContext as _, TestAppContext, px, size};
    use gpui_klinechart::TrendPalette;
    use gpui_klinechart_charts::{
        TreemapChart, TreemapLayout, TreemapNode, TreemapRect, TreemapStyle, compute_treemap_layout,
    };

    #[gpui_kit::test]
    fn treemap_layout_and_entity_smoke(cx: &mut TestAppContext) {
        let nodes = vec![
            TreemapNode::group(
                "tech",
                "Technology",
                vec![
                    TreemapNode::leaf("nvda", "NVDA", 300.0, 4.2).with_secondary_label("NVIDIA"),
                    TreemapNode::leaf("aapl", "AAPL", 260.0, -0.8),
                ],
            ),
            TreemapNode::group(
                "fin",
                "Financials",
                vec![TreemapNode::leaf("jpm", "JPM", 180.0, 1.1)],
            ),
        ];
        let style = TreemapStyle::dark()
            .with_trend_palette(TrendPalette::red_up_dark())
            .with_color_domain(-5.0, 0.0, 5.0);
        assert!(style.validate().is_ok());

        let layout: TreemapLayout =
            compute_treemap_layout(&nodes, TreemapRect::new(0.0, 0.0, 640.0, 360.0), &style);
        assert!(!layout.tiles.is_empty());
        assert!(layout.hit_test(100.0, 100.0).is_some());

        let window = cx.open_window(size(px(640.0), px(360.0)), |_w, cx| {
            TreemapChart::new(nodes, style, cx)
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("draw treemap window");
    }

    #[gpui_kit::test]
    fn treemap_invalid_style_construction_paints_no_background(cx: &mut TestAppContext) {
        let nodes = vec![TreemapNode::leaf("aapl", "AAPL", 100.0, 1.0)];
        let bad_style = TreemapStyle::dark().with_gaps(-1.0, 0.0);
        assert!(bad_style.validate().is_err());

        let window = cx.open_window(size(px(320.0), px(200.0)), |_w, cx| {
            TreemapChart::new(nodes, bad_style, cx)
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
            assert!(window.painted_quads().is_empty());
        })
        .expect("draw invalid treemap window");
    }
}

#[cfg(feature = "equity")]
mod equity_public_api {
    use gpui_kit::{AppContext as _, TestAppContext, px, size};
    use gpui_klinechart_charts::{
        EquityCurveChart, EquityCurveStyle, EquityFillMode, EquityPoint, EquitySeries,
        compute_period_metrics, cumulative_returns_from_nav, excess_returns, underwater_drawdown,
    };

    #[gpui_kit::test]
    fn equity_helpers_and_entity_smoke(cx: &mut TestAppContext) {
        let day = 86_400_000_i64;
        let nav = vec![
            EquityPoint::new(0, 100.0),
            EquityPoint::new(day, 110.0),
            EquityPoint::new(day * 2, 99.0),
            EquityPoint::new(day * 3, 115.0),
        ];
        let bench_nav = vec![
            EquityPoint::new(0, 100.0),
            EquityPoint::new(day, 102.0),
            EquityPoint::new(day * 2, 101.0),
            EquityPoint::new(day * 3, 105.0),
        ];
        let ret = cumulative_returns_from_nav(&nav);
        let bench = cumulative_returns_from_nav(&bench_nav);
        let (dd, summary) = underwater_drawdown(&ret, true);
        assert_eq!(dd.len(), ret.len());
        assert!(summary.expect("drawdown summary").max_drawdown < 0.0);

        let alpha = excess_returns(&ret, &bench);
        assert_eq!(alpha.len(), ret.len());
        assert!(compute_period_metrics(&ret, Some(&bench), 0, 3, true).is_some());

        let series = vec![
            EquitySeries::primary("strat", "Strategy", ret),
            EquitySeries::benchmark("bench", "SPY", bench),
        ];
        let style = EquityCurveStyle::dark()
            .with_fill_mode(EquityFillMode::ZeroBaseline)
            .with_show_drawdown(true);
        assert!(style.validate().is_ok());

        let window = cx.open_window(size(px(720.0), px(420.0)), |_w, cx| {
            EquityCurveChart::new(series, style, cx)
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("draw equity curve window");
    }

    #[gpui_kit::test]
    fn equity_invalid_style_construction_paints_no_background(cx: &mut TestAppContext) {
        let series = vec![EquitySeries::primary(
            "strat",
            "Strategy",
            vec![EquityPoint::new(0, 0.0), EquityPoint::new(86_400_000, 0.1)],
        )];
        let bad_style = EquityCurveStyle::dark().with_drawdown_height_ratio(0.9);
        assert!(bad_style.validate().is_err());

        let window = cx.open_window(size(px(320.0), px(200.0)), |_w, cx| {
            EquityCurveChart::new(series, bad_style, cx)
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
            assert!(window.painted_quads().is_empty());
        })
        .expect("draw invalid equity window");
    }
}

#[cfg(feature = "depth")]
mod depth_public_api {
    use gpui_kit::{AppContext as _, TestAppContext, px, size};
    use gpui_klinechart_charts::{
        DepthChart, DepthLevel, DepthStyle, DepthValueMode, compute_depth_curve,
    };

    #[gpui_kit::test]
    fn depth_curve_and_entity_smoke(cx: &mut TestAppContext) {
        let bids = vec![
            DepthLevel::new(99.5, 10.0),
            DepthLevel::new(99.0, 20.0),
            DepthLevel::new(98.5, 30.0),
        ];
        let asks = vec![
            DepthLevel::new(100.5, 12.0),
            DepthLevel::new(101.0, 18.0),
            DepthLevel::new(101.5, 25.0),
        ];
        let curve = compute_depth_curve(&bids, &asks, DepthValueMode::Quantity);
        assert_eq!(curve.mid_price, Some(100.0));
        assert!(curve.max_cumulative > 0.0);

        let style = DepthStyle::dark().with_value_mode(DepthValueMode::Quantity);
        assert!(style.validate().is_ok());

        let window = cx.open_window(size(px(720.0), px(420.0)), |_w, cx| {
            DepthChart::new(bids, asks, style, cx)
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("draw depth window");
    }

    #[gpui_kit::test]
    fn depth_invalid_style_construction_paints_no_background(cx: &mut TestAppContext) {
        let bids = vec![DepthLevel::new(99.5, 10.0)];
        let asks = vec![DepthLevel::new(100.5, 10.0)];
        let bad_style = DepthStyle::dark().with_line_width(0.0);
        assert!(bad_style.validate().is_err());

        let window = cx.open_window(size(px(320.0), px(200.0)), |_w, cx| {
            DepthChart::new(bids, asks, bad_style, cx)
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
            assert!(window.painted_quads().is_empty());
        })
        .expect("draw invalid depth window");
    }
}

#[cfg(feature = "heatmap")]
mod heatmap_public_api {
    use gpui_kit::{AppContext as _, TestAppContext, px, size};
    use gpui_klinechart_charts::{
        DailyReturnCell, HeatmapStyle, ReturnsHeatmapChart, ReturnsHeatmapData,
        monthly_returns_from_daily,
    };

    #[gpui_kit::test]
    fn heatmap_aggregation_and_entity_smoke(cx: &mut TestAppContext) {
        let day = 86_400_000_i64;
        let daily = vec![
            DailyReturnCell::new(1_735_689_600_000, 0.01),
            DailyReturnCell::new(1_735_689_600_000 + day, 0.02),
            DailyReturnCell::new(1_735_689_600_000 + day * 35, -0.015),
        ];
        let monthly = monthly_returns_from_daily(&daily, 0);
        assert_eq!(monthly.len(), 2);

        let style = HeatmapStyle::dark()
            .with_color_domain(-0.08, 0.0, 0.08)
            .with_show_ytd(true);
        assert!(style.validate().is_ok());

        let window = cx.open_window(size(px(720.0), px(360.0)), |_w, cx| {
            ReturnsHeatmapChart::new(ReturnsHeatmapData::Monthly { cells: monthly }, style, cx)
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("draw heatmap window");
    }

    #[gpui_kit::test]
    fn heatmap_invalid_style_construction_paints_no_background(cx: &mut TestAppContext) {
        let data = ReturnsHeatmapData::Monthly { cells: Vec::new() };
        let bad_style = HeatmapStyle::dark().with_cell_gap(-1.0);
        assert!(bad_style.validate().is_err());

        let window = cx.open_window(size(px(320.0), px(200.0)), |_w, cx| {
            ReturnsHeatmapChart::new(data, bad_style, cx)
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
            assert!(window.painted_quads().is_empty());
        })
        .expect("draw invalid heatmap window");
    }
}

#[cfg(feature = "term-structure")]
mod term_structure_public_api {
    use gpui_kit::{AppContext as _, TestAppContext, px, size};
    use gpui_klinechart::LineStyle;
    use gpui_klinechart_charts::{
        CurveInterpolation, TermPoint, TermReferenceX, TermSeries, TermStructureChart,
        TermStructureStyle, TermXAxisMode, sample_monotone_cubic,
    };

    #[gpui_kit::test]
    fn term_structure_spline_and_entity_smoke(cx: &mut TestAppContext) {
        let samples = sample_monotone_cubic(&[0.0, 1.0, 2.0, 3.0], &[4.0, 4.5, 4.2, 4.8], 8);
        assert!(samples.len() > 4);

        let series = vec![
            TermSeries::new(
                "today",
                "Today",
                vec![
                    TermPoint::new(1.0, "1Y", 4.4),
                    TermPoint::new(2.0, "2Y", 4.2),
                    TermPoint::new(10.0, "10Y", 4.5),
                ],
                LineStyle::default(),
            ),
            TermSeries::new(
                "prev",
                "1Y Ago",
                vec![
                    TermPoint::new(1.0, "1Y", 4.9),
                    TermPoint::new(2.0, "2Y", 4.7),
                    TermPoint::new(10.0, "10Y", 4.3),
                ],
                LineStyle::default(),
            ),
        ];
        let style = TermStructureStyle::dark()
            .with_x_axis_mode(TermXAxisMode::Proportional)
            .with_interpolation(CurveInterpolation::MonotoneCubic)
            .with_spread_fill(0, 1)
            .with_reference_x(Some(TermReferenceX::new(2.0, "2Y", LineStyle::default())));
        assert!(style.validate().is_ok());

        let window = cx.open_window(size(px(720.0), px(420.0)), |_w, cx| {
            TermStructureChart::new(series, style, cx)
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
        })
        .expect("draw term structure window");
    }

    #[gpui_kit::test]
    fn term_structure_invalid_style_construction_paints_no_background(cx: &mut TestAppContext) {
        let series = vec![TermSeries::new(
            "a",
            "A",
            vec![TermPoint::new(1.0, "1Y", 4.0)],
            LineStyle::default(),
        )];
        let bad_style = TermStructureStyle::dark().with_padding(0.8);
        assert!(bad_style.validate().is_err());

        let window = cx.open_window(size(px(320.0), px(200.0)), |_w, cx| {
            TermStructureChart::new(series, bad_style, cx)
        });
        cx.update_window(window.into(), |_, window, cx| {
            let _ = window.draw(cx);
            assert!(window.painted_quads().is_empty());
        })
        .expect("draw invalid term structure window");
    }
}

#[cfg(feature = "serde")]
mod serde_public_api {
    use gpui_klinechart_charts::DivergingColorScale;

    #[test]
    fn diverging_color_scale_json_round_trip() {
        let scale = DivergingColorScale::default().with_domain(-4.0, 0.0, 6.0);
        let json = serde_json::to_string(&scale).expect("serialize DivergingColorScale");
        let decoded: DivergingColorScale =
            serde_json::from_str(&json).expect("deserialize DivergingColorScale");
        assert_eq!(decoded, scale);
    }
}

#[cfg(all(feature = "sparkline", feature = "serde"))]
mod sparkline_serde_public_api {
    use gpui_klinechart::{Color, LinePattern, LineStyle};
    use gpui_klinechart_charts::{SparklineDownsample, SparklineStyle};

    #[test]
    fn sparkline_style_and_downsample_json_round_trip() {
        let mut ref_line = LineStyle::default();
        ref_line.pattern = LinePattern::Dashed {
            dash: 4.0,
            gap: 2.0,
        };
        let style = SparklineStyle::area(Color::from_rgb_hex(0x26a69a))
            .with_fill_colors(
                Color::from_rgb_hex(0x112233).with_alpha(96),
                Color::from_rgb_hex(0x445566).with_alpha(0),
            )
            .with_padding(0.12)
            .with_value_range(90.0, 110.0)
            .with_reference_line(100.0, ref_line)
            .with_total_slots(240)
            .with_downsample(SparklineDownsample::MinMax { bucket_px: 1.5 });

        let encoded = serde_json::to_string(&style).expect("serialize SparklineStyle");
        let decoded: SparklineStyle =
            serde_json::from_str(&encoded).expect("deserialize SparklineStyle");
        assert_eq!(decoded, style);

        let default_decoded: SparklineStyle =
            serde_json::from_str("{}").expect("deserialize default SparklineStyle");
        assert_eq!(default_decoded, SparklineStyle::default());
    }
}

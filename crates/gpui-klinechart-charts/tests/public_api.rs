//! External public-API integration tests for `gpui-klinechart-charts`.
//!
//! Exercises the crate solely through its public surface across every feature
//! combination (`--no-default-features`, `sparkline`, `serde`, and
//! `--all-features`).

use std::error::Error;
use std::fmt::Debug;

use gpui_klinechart::LineStyle;
use gpui_klinechart_charts::ChartsError;

fn assert_error_traits<T: Error + Clone + PartialEq + Debug + Send + Sync + 'static>() {}

fn describe_charts_error(err: &ChartsError) -> &'static str {
    match err {
        ChartsError::InvalidPositiveValue { .. } => "positive",
        ChartsError::InvalidFiniteValue { .. } => "finite",
        ChartsError::InvalidPaddingFraction { .. } => "padding",
        ChartsError::InvalidValueRange { .. } => "range",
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
            ChartsError::InvalidValueRange {
                min: 10.0,
                max: 5.0,
            },
            "range",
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

        // Verify crate-root re-exports match `sparkline` submodule exports.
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

            let line_down = SparklineStyle::line_for_change(-2.0, palette);
            assert_eq!(line_down.line.color, palette.down);
            assert_eq!(line_down.fill_top_color, None);
            assert_eq!(line_down.fill_bottom_color, None);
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
        assert_eq!(built.line.width, 2.0);
        assert_eq!(built.fill_top_color, Some(top_rgb.with_alpha(110)));
        assert_eq!(built.fill_bottom_color, Some(bottom_rgb.with_alpha(8)));
        assert_eq!(built.padding_fraction, 0.1);
        assert_eq!(built.value_range, Some((90.0, 120.0)));
        assert_eq!(built.reference_line, Some((100.0, ref_line)));
        assert_eq!(built.total_slots, Some(240));
        assert_eq!(
            built.downsample,
            SparklineDownsample::MinMax { bucket_px: 1.5 }
        );
        assert!(built.validate().is_ok());

        let cleared = built.without_fill();
        assert_eq!(cleared.fill_top_color, None);
        assert_eq!(cleared.fill_bottom_color, None);

        let mut step_style = SparklineStyle::line(Color::from_rgb_hex(0x58a6ff));
        step_style.line.line_type = LineType::Step;
        step_style.line.pattern = LinePattern::Dashed {
            dash: 3.0,
            gap: 2.0,
        };
        assert!(step_style.validate().is_ok());

        assert!(matches!(
            root_style.with_line_width(0.0).validate(),
            Err(ChartsError::Style(_))
        ));
        for bad_pad in [-0.01, 0.5, f64::NAN] {
            assert!(matches!(
                root_style.with_padding(bad_pad).validate(),
                Err(ChartsError::InvalidPaddingFraction { .. })
            ));
        }
        assert!(matches!(
            root_style.with_value_range(10.0, 10.0).validate(),
            Err(ChartsError::InvalidValueRange {
                min: 10.0,
                max: 10.0
            })
        ));
        assert!(matches!(
            root_style.with_value_range(f64::NAN, 10.0).validate(),
            Err(ChartsError::InvalidValueRange { .. })
        ));
        assert!(matches!(
            root_style
                .with_reference_line(f64::INFINITY, LineStyle::default())
                .validate(),
            Err(ChartsError::InvalidFiniteValue {
                field: "reference_line_value",
                ..
            })
        ));
        let mut bad_ref = LineStyle::default();
        bad_ref.width = -1.0;
        assert!(matches!(
            root_style.with_reference_line(100.0, bad_ref).validate(),
            Err(ChartsError::Style(_))
        ));
        assert!(matches!(
            root_style.with_total_slots(0).validate(),
            Err(ChartsError::InvalidTotalSlots { slots: 0 })
        ));
        for bad in [0.0_f32, -1.0, f32::NAN, f32::INFINITY] {
            assert!(matches!(
                root_style
                    .with_downsample(SparklineDownsample::Lttb {
                        min_spacing_px: bad
                    })
                    .validate(),
                Err(ChartsError::InvalidPositiveValue {
                    field: "downsample_min_spacing_px",
                    ..
                })
            ));
            assert!(matches!(
                root_style
                    .with_downsample(SparklineDownsample::MinMax { bucket_px: bad })
                    .validate(),
                Err(ChartsError::InvalidPositiveValue {
                    field: "downsample_bucket_px",
                    ..
                })
            ));
        }
        assert!(
            root_style
                .with_downsample(SparklineDownsample::None)
                .validate()
                .is_ok()
        );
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
                    paint_sparkline(&[100.0, 100.0, 100.0], &normal, bounds, window);
                    paint_sparkline(&[-f64::MAX, 0.0, f64::MAX], &normal, bounds, window);

                    let zero_bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(0.0), px(0.0)));
                    paint_sparkline(&[1.0, 2.0], &normal, zero_bounds, window);

                    let invalid = normal.with_line_width(0.0);
                    paint_sparkline(&[1.0, 2.0], &invalid, bounds, window);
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
        let gapped_vec = vec![
            100.0,
            102.0,
            f64::NAN,
            101.0,
            103.5,
            f64::INFINITY,
            99.0,
            97.5,
        ];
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

        for mode in [
            SparklineDownsample::None,
            SparklineDownsample::Lttb {
                min_spacing_px: 3.0,
            },
            SparklineDownsample::MinMax { bucket_px: 2.0 },
        ] {
            let json = serde_json::to_string(&mode).expect("serialize SparklineDownsample");
            let round_tripped: SparklineDownsample =
                serde_json::from_str(&json).expect("deserialize SparklineDownsample");
            assert_eq!(round_tripped, mode);
        }

        let default_decoded: SparklineStyle =
            serde_json::from_str("{}").expect("deserialize default SparklineStyle");
        assert_eq!(default_decoded, SparklineStyle::default());

        let partial: SparklineStyle =
            serde_json::from_str(r#"{"padding_fraction": 0.15, "total_slots": 120}"#)
                .expect("deserialize partial SparklineStyle");
        let expected = SparklineStyle::default()
            .with_padding(0.15)
            .with_total_slots(120);
        assert_eq!(partial, expected);
    }
}

//! Style unit tests covering colors, presets, overrides, validation, and formatters.

use super::{
    ChartStyle, ChartStyleOverrides, Color, HistogramStyle, HistogramStyleOverrides, LinePattern,
    LineStyle, LineStyleOverrides, PointShape, StyleError,
};

#[test]
fn color_hex_roundtrips_preserve_channels() {
    let rgb = Color::from_rgb_hex(0x26a69a);
    assert_eq!(
        (rgb.r(), rgb.g(), rgb.b(), rgb.a()),
        (0x26, 0xa6, 0x9a, 255)
    );
    assert_eq!(rgb.to_rgba_u32(), 0x26a69aff);

    let rgba = Color::from_rgba_hex(0x11223344);
    assert_eq!(
        (rgba.r(), rgba.g(), rgba.b(), rgba.a()),
        (0x11, 0x22, 0x33, 0x44)
    );
    assert_eq!(rgba.to_rgba_u32(), 0x11223344);
    assert_eq!(rgba.with_alpha(0xff), Color::rgb(0x11, 0x22, 0x33));
}

#[test]
fn presets_are_valid_and_distinct() {
    let dark = ChartStyle::dark();
    let light = ChartStyle::light();
    assert!(dark.validate().is_ok());
    assert!(light.validate().is_ok());
    assert_eq!(ChartStyle::default(), dark);
    assert_ne!(dark.background, light.background);
    assert_ne!(dark.up_candle, light.up_candle);
    assert!(!dark.line_palette.is_empty());
    assert_eq!(dark.default_line.width, 1.5);
    assert_eq!(dark.default_line.pattern, LinePattern::Solid);
}

#[test]
fn font_family_and_formatter_overrides_validate_and_clear() {
    let offset = 3_600_i64;
    let time_fmt = std::rc::Rc::new(move |value: i64| format!("T{}", value + offset));
    let value_fmt = std::rc::Rc::new(|value: f64| format!("V{value}"));
    let style = ChartStyle::dark()
        .try_with_overrides(&ChartStyleOverrides {
            font_family: Some("Inter".to_owned()),
            time_formatter: Some(Some(time_fmt)),
            time_zone_offset_seconds: Some(8 * 3_600),
            value_formatter: Some(Some(value_fmt)),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(style.font_family, "Inter");
    assert_eq!(style.time_zone_offset_seconds, 8 * 3_600);
    let time_formatter = style.time_formatter.as_ref().unwrap();
    assert_eq!(time_formatter(5), "T3605");
    let value_formatter = style.value_formatter.as_ref().unwrap();
    assert_eq!(value_formatter(1.5), "V1.5");
    assert_eq!(style.clone(), style);
    assert_ne!(style, ChartStyle::dark());
    assert!(format!("{style:?}").contains("time_formatter"));

    let cleared = style
        .try_with_overrides(&ChartStyleOverrides {
            time_formatter: Some(None),
            value_formatter: Some(None),
            ..Default::default()
        })
        .unwrap();
    assert!(cleared.time_formatter.is_none());
    assert!(cleared.value_formatter.is_none());

    assert_eq!(
        ChartStyle::dark().try_with_overrides(&ChartStyleOverrides {
            font_family: Some("   ".to_owned()),
            ..Default::default()
        }),
        Err(StyleError::EmptyFontFamily)
    );

    let tick_style = ChartStyle::dark()
        .try_with_overrides(&ChartStyleOverrides {
            tick_mark_density: Some(2.5),
            entire_text_only: Some(false),
            value_min_move: Some(0.001),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(tick_style.tick_mark_density, 2.5);
    assert!(!tick_style.entire_text_only);
    assert_eq!(tick_style.value_min_move, 0.001);

    assert_eq!(
        ChartStyle::dark().try_with_overrides(&ChartStyleOverrides {
            tick_mark_density: Some(0.0),
            ..Default::default()
        }),
        Err(StyleError::InvalidPositiveValue {
            field: "tick_mark_density",
            value: 0.0,
        })
    );
    for bad in [0.0, -0.01, f64::INFINITY] {
        assert_eq!(
            ChartStyle::dark().try_with_overrides(&ChartStyleOverrides {
                value_min_move: Some(bad),
                ..Default::default()
            }),
            Err(StyleError::InvalidPositiveNumber {
                field: "value_min_move",
                value: bad,
            })
        );
    }
    assert!(matches!(
        ChartStyle::dark().try_with_overrides(&ChartStyleOverrides {
            value_min_move: Some(f64::NAN),
            ..Default::default()
        }),
        Err(StyleError::InvalidPositiveNumber {
            field: "value_min_move",
            value,
        }) if value.is_nan()
    ));
}

#[test]
fn histogram_style_presets_overrides_and_validation() {
    let dark = ChartStyle::dark();
    let light = ChartStyle::light();
    assert!(dark.default_histogram.validate().is_ok());
    assert!(light.default_histogram.validate().is_ok());
    assert_ne!(
        dark.default_histogram.positive_color,
        light.default_histogram.positive_color
    );

    let merged = HistogramStyleOverrides {
        baseline: Some(1.5),
        width_ratio: Some(0.5),
        ..Default::default()
    }
    .try_apply(&dark.default_histogram)
    .unwrap();
    assert_eq!(merged.baseline, 1.5);
    assert_eq!(merged.width_ratio, 0.5);

    let overridden = dark
        .try_with_overrides(&ChartStyleOverrides {
            default_histogram: Some(HistogramStyleOverrides {
                positive_color: Some(Color::from_rgb_hex(0x123456)),
                ..Default::default()
            }),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        overridden.default_histogram.positive_color,
        Color::from_rgb_hex(0x123456)
    );

    assert!(matches!(
        HistogramStyle {
            baseline: f64::NAN,
            ..HistogramStyle::default()
        }
        .validate(),
        Err(StyleError::InvalidFiniteValue { field: "histogram_baseline", value })
            if value.is_nan()
    ));
    assert_eq!(
        HistogramStyle {
            width_ratio: 1.5,
            ..HistogramStyle::default()
        }
        .validate(),
        Err(StyleError::InvalidWidthRatio { value: 1.5 })
    );
    assert_eq!(
        HistogramStyle {
            width_ratio: 0.0,
            ..HistogramStyle::default()
        }
        .validate(),
        Err(StyleError::InvalidWidthRatio { value: 0.0 })
    );
}

#[test]
fn line_style_cycles_palette_and_falls_back_to_default_line() {
    let style = ChartStyle::dark();
    let len = style.line_palette.len();
    let first = style.line_style(0);
    let wrapped = style.line_style(len);
    assert_eq!(first.color, style.line_palette[0]);
    assert_eq!(wrapped, first);
    assert_eq!(style.line_style(len + 1).color, style.line_palette[1]);
    assert_eq!(first.width, style.default_line.width);

    let mut custom = style;
    custom.line_palette.clear();
    custom.default_line.color = Color::from_rgb_hex(0xabcdef);
    assert_eq!(custom.line_style(0).color, Color::from_rgb_hex(0xabcdef));
    assert_eq!(custom.line_style(3).color, Color::from_rgb_hex(0xabcdef));
    assert!(custom.validate().is_ok());
}

#[test]
fn line_style_new_and_overrides_validate_inputs() {
    let style = LineStyle::new(Color::from_rgb_hex(0x123456), 2.0).unwrap();
    assert_eq!(style.color, Color::from_rgb_hex(0x123456));
    assert_eq!(style.width, 2.0);
    assert_eq!(style.pattern, LinePattern::Solid);
    assert!(!style.show_points);
    assert_eq!(style.point_shape, PointShape::Circle);
    assert_eq!(style.resolved_point_color(), style.color);
    assert_eq!(
        LineStyle::new(style.color, 0.0),
        Err(StyleError::InvalidPositiveValue {
            field: "line_width",
            value: 0.0,
        })
    );

    let overrides = LineStyleOverrides {
        color: Some(Color::from_rgb_hex(0xff0000)),
        width: Some(3.0),
        pattern: Some(LinePattern::Dashed {
            dash: 4.0,
            gap: 2.0,
        }),
        line_type: Some(super::LineType::Step),
        show_points: Some(true),
        point_radius: Some(2.5),
        point_shape: Some(PointShape::Diamond),
        point_color: Some(Some(Color::from_rgb_hex(0x00ff00))),
    };
    let merged = overrides.try_apply(&style).unwrap();
    assert_eq!(merged.color, Color::from_rgb_hex(0xff0000));
    assert_eq!(merged.width, 3.0);
    assert_eq!(
        merged.pattern,
        LinePattern::Dashed {
            dash: 4.0,
            gap: 2.0,
        }
    );
    assert_eq!(merged.line_type, super::LineType::Step);
    assert!(merged.show_points);
    assert_eq!(merged.point_radius, 2.5);
    assert_eq!(merged.point_shape, PointShape::Diamond);
    assert_eq!(merged.resolved_point_color(), Color::from_rgb_hex(0x00ff00));
    let cleared = LineStyleOverrides {
        point_color: Some(None),
        ..Default::default()
    }
    .try_apply(&merged)
    .unwrap();
    assert_eq!(cleared.point_color, None);
    assert_eq!(cleared.resolved_point_color(), merged.color);

    let bad_point = LineStyleOverrides {
        point_radius: Some(-1.0),
        ..Default::default()
    };
    assert_eq!(
        bad_point.try_apply(&style),
        Err(StyleError::InvalidPositiveValue {
            field: "line_point_radius",
            value: -1.0,
        })
    );
    let bad_dash = LineStyleOverrides {
        pattern: Some(LinePattern::Dashed {
            dash: 2.0,
            gap: 0.0,
        }),
        ..Default::default()
    };
    assert_eq!(
        bad_dash.try_apply(&style),
        Err(StyleError::InvalidPositiveValue {
            field: "line_gap",
            value: 0.0,
        })
    );
}

#[test]
fn overrides_apply_only_specified_fields() {
    let base = ChartStyle::dark();
    let overrides = ChartStyleOverrides {
        up_candle: Some(Color::from_rgb_hex(0x00c896)),
        line_palette: Some(vec![
            Color::from_rgb_hex(0xffffff),
            Color::from_rgb_hex(0x000000),
        ]),
        default_line: Some(LineStyleOverrides {
            width: Some(2.25),
            show_points: Some(true),
            ..Default::default()
        }),
        ..Default::default()
    };
    let style = base.try_with_overrides(&overrides).unwrap();
    assert_eq!(style.up_candle, Color::from_rgb_hex(0x00c896));
    assert_eq!(style.line_palette.len(), 2);
    assert_eq!(style.line_style(0).color, Color::from_rgb_hex(0xffffff));
    assert_eq!(style.line_style(1).color, Color::from_rgb_hex(0x000000));
    assert_eq!(style.default_line.width, 2.25);
    assert!(style.default_line.show_points);
    assert_eq!(style.down_candle, base.down_candle);
    assert_eq!(style.background, base.background);
    assert_eq!(style.label_font_size, base.label_font_size);
    // Base is unchanged.
    assert_eq!(base, ChartStyle::dark());
}

#[test]
fn invalid_overrides_are_rejected_without_mutating_base() {
    let base = ChartStyle::dark();
    let bad_size = ChartStyleOverrides {
        label_font_size: Some(0.0),
        ..Default::default()
    };
    assert_eq!(
        base.try_with_overrides(&bad_size),
        Err(StyleError::InvalidPositiveValue {
            field: "label_font_size",
            value: 0.0,
        })
    );

    let bad_line = ChartStyleOverrides {
        default_line: Some(LineStyleOverrides {
            width: Some(-1.0),
            ..Default::default()
        }),
        ..Default::default()
    };
    assert_eq!(
        base.try_with_overrides(&bad_line),
        Err(StyleError::InvalidPositiveValue {
            field: "line_width",
            value: -1.0,
        })
    );

    let nan_size = ChartStyleOverrides {
        small_font_size: Some(f32::NAN),
        ..Default::default()
    };
    assert!(matches!(
        base.try_with_overrides(&nan_size),
        Err(StyleError::InvalidPositiveValue { field: "small_font_size", value }) if value.is_nan()
    ));
    assert_eq!(base, ChartStyle::dark());
}

#[test]
fn line_style_with_overrides_merges_and_validates() {
    let base = ChartStyle::dark();
    let line = base
        .try_line_style_with_overrides(
            2,
            &LineStyleOverrides {
                width: Some(2.5),
                show_points: Some(true),
                point_shape: Some(PointShape::Diamond),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(line.color, base.line_palette[2]);
    assert_eq!(line.width, 2.5);
    assert!(line.show_points);
    assert_eq!(line.point_shape, PointShape::Diamond);
    assert_eq!(line.pattern, LinePattern::Solid);

    let bad = base.try_line_style_with_overrides(
        0,
        &LineStyleOverrides {
            pattern: Some(LinePattern::Dashed {
                dash: 0.0,
                gap: 2.0,
            }),
            ..Default::default()
        },
    );
    assert_eq!(
        bad,
        Err(StyleError::InvalidPositiveValue {
            field: "line_dash",
            value: 0.0,
        })
    );
}

#[test]
fn error_messages_are_specific() {
    assert_eq!(
        StyleError::InvalidPositiveValue {
            field: "line_width",
            value: 0.0,
        }
        .to_string(),
        "style field line_width must be finite and positive, got 0"
    );
}

#[test]
fn histogram_color_mode_series_style_and_value_format_validate_and_format() {
    use super::{HistogramColorMode, SeriesStyle, ValueFormat};

    let hist = HistogramStyleOverrides {
        color_mode: Some(HistogramColorMode::ByBarDirection),
        ..Default::default()
    }
    .try_apply(&HistogramStyle::default())
    .unwrap();
    assert_eq!(hist.color_mode, HistogramColorMode::ByBarDirection);
    assert!(SeriesStyle::Histogram(hist).validate().is_ok());
    assert!(SeriesStyle::Line(LineStyle::default()).validate().is_ok());

    let default_fmt = ValueFormat::default();
    assert_eq!(default_fmt.min_move(), 0.01);
    assert_eq!(default_fmt.format_value(102.5, 2.5), "102.50");
    assert_eq!(default_fmt.format_value(100.4, 0.01), "100.40");
    assert_eq!(default_fmt.format_value(100.125, 0.125), "100.125");

    let fixed_price = ValueFormat::price(3, 0.001);
    assert_eq!(fixed_price.format_value(1.2, 0.5), "1.200");

    let vol = ValueFormat::volume();
    assert_eq!(vol.min_move(), 1.0);
    assert_eq!(vol.format_value(1_200.0, 100.0), "1.2K");
    assert_eq!(vol.format_value(2_500_000.0, 100_000.0), "2.5M");
    assert_eq!(vol.format_value(-1_500.0, 100.0), "-1.5K");
    assert_eq!(vol.format_value(999.0, 1.0), "999");

    // Fractional crypto volume preserves decimals when min_move < 1.0.
    let crypto_vol = ValueFormat::Compact {
        precision: 3,
        min_move: 0.001,
    };
    assert_eq!(crypto_vol.format_value(0.25, 0.05), "0.250");

    let pct = ValueFormat::Percent {
        precision: 1,
        min_move: 0.1,
    };
    assert_eq!(pct.format_value(-0.0001, 0.1), "0.0%");
    assert_eq!(pct.format_value(12.34, 0.1), "12.3%");

    let custom_cb: super::ValueFormatter = std::rc::Rc::new(|v| format!("${v:.1}"));
    let custom = ValueFormat::Custom {
        min_move: 0.05,
        formatter: custom_cb.clone(),
    };
    assert_eq!(custom.format_value(42.0, 1.0), "$42.0");
    assert_eq!(
        custom,
        ValueFormat::Custom {
            min_move: 0.05,
            formatter: custom_cb,
        }
    );

    assert_eq!(
        ValueFormat::Decimal {
            precision: 2,
            min_move: 0.0,
        }
        .validate(),
        Err(StyleError::InvalidPositiveNumber {
            field: "min_move",
            value: 0.0,
        })
    );
}

#[test]
fn area_baseline_and_main_series_styles_validate() {
    use super::{AreaStyle, BaselineStyle, MainSeriesStyle, SeriesStyle};

    assert!(AreaStyle::dark().validate().is_ok());
    assert!(AreaStyle::light().validate().is_ok());
    assert_eq!(AreaStyle::default(), AreaStyle::dark());
    assert!(
        SeriesStyle::Area(AreaStyle {
            line: LineStyle {
                width: 0.0,
                ..LineStyle::default()
            },
            ..AreaStyle::default()
        })
        .validate()
        .is_err()
    );

    let baseline = BaselineStyle::dark(100.0);
    assert!(baseline.validate().is_ok());
    assert!(BaselineStyle::light(100.0).validate().is_ok());
    assert_eq!(BaselineStyle::default().base_value, 0.0);
    assert!(matches!(
        BaselineStyle {
            base_value: f64::NAN,
            ..BaselineStyle::default()
        }
        .validate(),
        Err(StyleError::InvalidFiniteValue {
            field: "baseline_value",
            value,
        }) if value.is_nan()
    ));
    assert_eq!(
        BaselineStyle {
            line_width: -1.0,
            ..BaselineStyle::default()
        }
        .validate(),
        Err(StyleError::InvalidPositiveValue {
            field: "line_width",
            value: -1.0,
        })
    );
    assert_eq!(
        BaselineStyle {
            pattern: LinePattern::Dashed {
                dash: 2.0,
                gap: 0.0,
            },
            ..BaselineStyle::default()
        }
        .validate(),
        Err(StyleError::InvalidPositiveValue {
            field: "line_gap",
            value: 0.0,
        })
    );

    assert_eq!(MainSeriesStyle::default(), MainSeriesStyle::Candlestick);
    assert!(MainSeriesStyle::Candlestick.validate().is_ok());
    assert!(MainSeriesStyle::OhlcBar.validate().is_ok());
    assert!(
        MainSeriesStyle::Scalar(SeriesStyle::Area(AreaStyle::default()))
            .validate()
            .is_ok()
    );
    assert!(
        MainSeriesStyle::Scalar(SeriesStyle::Baseline(baseline))
            .validate()
            .is_ok()
    );
}

#[test]
fn series_style_resolve_color_at_matches_all_variants() {
    use gpui_klinechart_core::ValueConstraint;

    use super::{AreaStyle, BaselineStyle, HistogramColorMode, SeriesStyle};

    let line = LineStyle {
        color: Color::from_rgb_hex(0x112233),
        ..LineStyle::default()
    };
    assert_eq!(
        SeriesStyle::Line(line).resolve_color_at(None, None, ValueConstraint::Any),
        line.color
    );

    let area = AreaStyle::dark();
    assert_eq!(
        SeriesStyle::Area(area).resolve_color_at(Some(10.0), None, ValueConstraint::Any),
        area.line.color
    );

    let baseline = BaselineStyle::dark(100.0);
    assert_eq!(
        SeriesStyle::Baseline(baseline).resolve_color_at(Some(105.0), None, ValueConstraint::Any),
        baseline.top_line_color
    );
    assert_eq!(
        SeriesStyle::Baseline(baseline).resolve_color_at(Some(100.0), None, ValueConstraint::Any),
        baseline.top_line_color
    );
    assert_eq!(
        SeriesStyle::Baseline(baseline).resolve_color_at(Some(99.5), None, ValueConstraint::Any),
        baseline.bottom_line_color
    );

    let by_dir = HistogramStyle {
        positive_color: Color::from_rgb_hex(0x00aa00),
        negative_color: Color::from_rgb_hex(0xaa0000),
        neutral_color: Color::from_rgb_hex(0x888888),
        color_mode: HistogramColorMode::ByBarDirection,
        baseline: -5.0,
        ..HistogramStyle::default()
    };
    assert_eq!(
        SeriesStyle::Histogram(by_dir).resolve_color_at(
            Some(10.0),
            Some((10.0, 11.0)),
            ValueConstraint::NonNegative
        ),
        by_dir.positive_color
    );
    assert_eq!(
        SeriesStyle::Histogram(by_dir).resolve_color_at(
            Some(10.0),
            Some((11.0, 10.0)),
            ValueConstraint::NonNegative
        ),
        by_dir.negative_color
    );
    assert_eq!(
        SeriesStyle::Histogram(by_dir).resolve_color_at(
            Some(10.0),
            Some((10.0, 10.0)),
            ValueConstraint::NonNegative
        ),
        by_dir.neutral_color
    );
    // Without bar open/close, falls back to clamped baseline (0.0 for NonNegative).
    assert_eq!(
        SeriesStyle::Histogram(by_dir).resolve_color_at(
            Some(0.0),
            None,
            ValueConstraint::NonNegative
        ),
        by_dir.neutral_color
    );
    assert_eq!(
        SeriesStyle::Histogram(by_dir).resolve_color_at(Some(-1.0), None, ValueConstraint::Any),
        by_dir.positive_color
    );

    let by_base = HistogramStyle {
        color_mode: HistogramColorMode::ByBaseline,
        baseline: 2.0,
        ..by_dir
    };
    assert_eq!(
        SeriesStyle::Histogram(by_base).resolve_color_at(Some(3.0), None, ValueConstraint::Any),
        by_base.positive_color
    );
    assert_eq!(
        SeriesStyle::Histogram(by_base).resolve_color_at(Some(2.0), None, ValueConstraint::Any),
        by_base.neutral_color
    );
    assert_eq!(
        SeriesStyle::Histogram(by_base).resolve_color_at(Some(1.0), None, ValueConstraint::Any),
        by_base.negative_color
    );
    assert_eq!(
        SeriesStyle::Histogram(by_base).resolve_color_at(None, None, ValueConstraint::Any),
        by_base.positive_color
    );
}

#[test]
fn candle_grid_crosshair_last_price_and_axis_style_overrides_validate_and_clear() {
    let dark = ChartStyle::dark();
    assert!(!dark.hollow_up_candles);
    assert!(dark.show_horizontal_grid);
    assert!(dark.show_vertical_grid);
    assert!(dark.show_crosshair_horizontal);
    assert!(dark.show_crosshair_vertical);
    assert!(dark.show_last_price_line);
    assert!(dark.show_last_price_label);
    assert!(dark.show_value_axis);
    assert!(dark.show_time_axis);
    assert_eq!(dark.crosshair_pattern, LinePattern::Solid);

    let custom_wick = Color::from_rgb_hex(0x00ff00);
    let custom_border = Color::from_rgb_hex(0x123456);
    let custom_cross = Color::from_rgb_hex(0xabcdef);
    let updated = dark
        .try_with_overrides(&ChartStyleOverrides {
            hollow_up_candles: Some(true),
            up_wick: Some(Some(custom_wick)),
            up_border: Some(Some(custom_border)),
            show_vertical_grid: Some(false),
            show_horizontal_grid: Some(false),
            crosshair_color: Some(Some(custom_cross)),
            crosshair_pattern: Some(LinePattern::Dashed {
                dash: 5.0,
                gap: 3.0,
            }),
            show_crosshair_horizontal: Some(false),
            show_crosshair_vertical: Some(true),
            show_last_price_line: Some(false),
            show_last_price_label: Some(false),
            show_value_axis: Some(false),
            show_time_axis: Some(false),
            ..Default::default()
        })
        .unwrap();
    assert!(updated.hollow_up_candles);
    assert_eq!(updated.up_wick, Some(custom_wick));
    assert_eq!(updated.up_border, Some(custom_border));
    assert!(!updated.show_vertical_grid);
    assert!(!updated.show_horizontal_grid);
    assert_eq!(updated.crosshair_color, Some(custom_cross));
    assert!(!updated.show_crosshair_horizontal);
    assert!(!updated.show_last_price_line);
    assert!(!updated.show_last_price_label);
    assert!(!updated.show_value_axis);
    assert!(!updated.show_time_axis);

    let cleared = updated
        .try_with_overrides(&ChartStyleOverrides {
            up_wick: Some(None),
            up_border: Some(None),
            crosshair_color: Some(None),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(cleared.up_wick, None);
    assert_eq!(cleared.up_border, None);
    assert_eq!(cleared.crosshair_color, None);

    assert!(matches!(
        dark.try_with_overrides(&ChartStyleOverrides {
            crosshair_pattern: Some(LinePattern::Dashed {
                dash: 0.0,
                gap: 3.0,
            }),
            ..Default::default()
        }),
        Err(StyleError::InvalidPositiveValue {
            field: "crosshair_dash",
            value: 0.0,
        })
    ));
    assert!(matches!(
        dark.try_with_overrides(&ChartStyleOverrides {
            crosshair_pattern: Some(LinePattern::Dashed {
                dash: 4.0,
                gap: -1.0,
            }),
            ..Default::default()
        }),
        Err(StyleError::InvalidPositiveValue {
            field: "crosshair_gap",
            value: -1.0,
        })
    ));
}

#[test]
fn bar_color_override_and_line_type_defaults() {
    use super::{BarColorOverride, LineType};

    assert_eq!(LineType::default(), LineType::Simple);
    assert_eq!(LineStyle::default().line_type, LineType::Simple);

    let empty = BarColorOverride::default();
    assert!(empty.is_empty());

    let c = Color::from_rgb_hex(0xf59e0b);
    let solid = BarColorOverride::solid(c);
    assert!(!solid.is_empty());
    assert_eq!(solid.body, Some(c));
    assert_eq!(solid.wick, Some(c));
    assert_eq!(solid.border, None);

    let body = BarColorOverride::body(c);
    assert_eq!(body.body, Some(c));
    assert_eq!(body.wick, None);
    assert_eq!(body.border, None);

    let c2 = Color::from_rgb_hex(0x38bdf8);
    let c3 = Color::from_rgb_hex(0xf43f5e);
    let custom = BarColorOverride::body(c).with_wick(c2).with_border(c3);
    assert_eq!(custom.body, Some(c));
    assert_eq!(custom.wick, Some(c2));
    assert_eq!(custom.border, Some(c3));
}

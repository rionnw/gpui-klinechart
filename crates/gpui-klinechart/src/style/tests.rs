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
    let time_fmt = std::sync::Arc::new(move |value: i64| format!("T{}", value + offset));
    let value_fmt = std::sync::Arc::new(|value: f64| format!("V{value}"));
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

    let custom_cb: super::ValueFormatter = std::sync::Arc::new(|v| format!("${v:.1}"));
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
    assert!(MainSeriesStyle::HollowCandlestick.validate().is_ok());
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

#[test]
fn style_and_options_types_are_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}

    assert_send_sync::<ChartStyle>();
    assert_send_sync::<ChartStyleOverrides>();
    assert_send_sync::<super::ValueFormat>();
    assert_send_sync::<crate::PaneAxis>();
    assert_send_sync::<crate::ChartOptions>();
}

#[test]
fn chainable_override_and_option_builders_set_fields() {
    use crate::{ChartOptions, CrosshairMode};

    let options = ChartOptions::default()
        .with_default_value_padding(0.15)
        .with_default_bar_spacing(10.0)
        .with_default_right_offset(3.0)
        .with_min_bar_spacing(0.5)
        .with_max_bar_spacing(40.0)
        .with_fix_left_edge(true)
        .with_fix_right_edge(true)
        .with_lock_visible_time_range_on_resize(true)
        .with_right_bar_stays_on_scroll(true)
        .with_shift_visible_range_on_new_bar(false)
        .with_enable_conflation(false)
        .with_crosshair_mode(CrosshairMode::Magnet)
        .with_emit_pointer_move_events(true);
    assert_eq!(options.default_value_padding, 0.15);
    assert_eq!(options.default_bar_spacing, 10.0);
    assert_eq!(options.default_right_offset, 3.0);
    assert_eq!(options.min_bar_spacing, 0.5);
    assert_eq!(options.max_bar_spacing, 40.0);
    assert!(options.fix_left_edge);
    assert!(options.fix_right_edge);
    assert!(options.lock_visible_time_range_on_resize);
    assert!(options.right_bar_stays_on_scroll);
    assert!(!options.shift_visible_range_on_new_bar);
    assert!(!options.enable_conflation);
    assert_eq!(options.crosshair_mode, CrosshairMode::Magnet);
    assert!(options.emit_pointer_move_events);
    assert!(!ChartOptions::default().emit_pointer_move_events);

    let line_ov = LineStyleOverrides::default()
        .with_color(Color::from_rgb_hex(0x112233))
        .with_width(2.5)
        .with_pattern(LinePattern::Dashed {
            dash: 4.0,
            gap: 2.0,
        })
        .with_line_type(super::LineType::Step)
        .with_show_points(true)
        .with_point_radius(3.5)
        .with_point_shape(PointShape::Square)
        .with_point_color(Some(Color::from_rgb_hex(0x445566)));
    assert_eq!(
        line_ov.point_color,
        Some(Some(Color::from_rgb_hex(0x445566)))
    );
    let line_cleared = line_ov.with_point_color(None);
    assert_eq!(line_cleared.point_color, Some(None));
    assert!(line_ov.try_apply(&LineStyle::default()).is_ok());

    let hist_ov = HistogramStyleOverrides::default()
        .with_positive_color(Color::from_rgb_hex(0x00ff00))
        .with_negative_color(Color::from_rgb_hex(0xff0000))
        .with_neutral_color(Color::from_rgb_hex(0x888888))
        .with_baseline(1.0)
        .with_width_ratio(0.5)
        .with_color_mode(super::HistogramColorMode::ByBarDirection);
    assert_eq!(hist_ov.baseline, Some(1.0));
    assert!(hist_ov.try_apply(&HistogramStyle::default()).is_ok());

    let time_fmt: super::TimeFormatter = std::sync::Arc::new(|ts| format!("{ts}"));
    let val_fmt: super::ValueFormatter = std::sync::Arc::new(|v| format!("{v}"));
    let chart_ov = ChartStyleOverrides::default()
        .with_background(Color::from_rgb_hex(0x010203))
        .with_panel_background(Color::from_rgb_hex(0x040506))
        .with_grid_line(Color::from_rgb_hex(0x070809))
        .with_border(Color::from_rgb_hex(0x0a0b0c))
        .with_text(Color::from_rgb_hex(0xd0d1d2))
        .with_muted_text(Color::from_rgb_hex(0x808182))
        .with_up_candle(Color::from_rgb_hex(0x00aa55))
        .with_down_candle(Color::from_rgb_hex(0xaa0055))
        .with_hollow_up_candles(true)
        .with_show_grid(false)
        .with_show_value_axis(false)
        .with_show_time_axis(false)
        .with_crosshair_pattern(LinePattern::Dashed {
            dash: 3.0,
            gap: 3.0,
        })
        .with_time_zone_offset_seconds(3_600)
        .with_time_formatter(Some(time_fmt))
        .with_value_formatter(Some(val_fmt))
        .with_font_family("JetBrains Mono")
        .with_tabular_nums(false)
        .with_label_font_size(13.0)
        .with_value_min_move(0.001);
    let applied = ChartStyle::dark().try_with_overrides(&chart_ov).unwrap();
    assert_eq!(applied.background, Color::from_rgb_hex(0x010203));
    assert!(!applied.show_horizontal_grid);
    assert!(!applied.show_vertical_grid);
    assert!(!applied.show_value_axis);
    assert!(!applied.show_time_axis);
    assert_eq!(applied.font_family, "JetBrains Mono");
    assert!(!applied.tabular_nums);
    assert!(ChartStyle::dark().tabular_nums);
    assert!(ChartStyle::light().tabular_nums);
    assert_ne!(
        ChartStyle::dark()
            .try_with_overrides(&ChartStyleOverrides::default().with_tabular_nums(false))
            .unwrap(),
        ChartStyle::dark()
    );
    assert!(format!("{:?}", ChartStyle::dark()).contains("tabular_nums"));
    assert_eq!(applied.label_font_size, 13.0);
    assert_eq!(applied.value_min_move, 0.001);
    assert!(applied.time_formatter.is_some());
    assert!(applied.value_formatter.is_some());
}

#[cfg(feature = "serde")]
#[test]
fn serde_round_trips_style_options_and_skips_formatters() {
    use crate::{ChartOptions, CrosshairMode, PaneId};

    let mut style = ChartStyle::light();
    style.time_formatter = Some(std::sync::Arc::new(|ts| format!("T{ts}")));
    style.value_formatter = Some(std::sync::Arc::new(|v| format!("V{v}")));
    let style_json = serde_json::to_string(&style).unwrap();
    assert!(!style_json.contains("time_formatter"));
    assert!(!style_json.contains("value_formatter"));
    let decoded_style: ChartStyle = serde_json::from_str(&style_json).unwrap();
    assert!(decoded_style.time_formatter.is_none());
    assert!(decoded_style.value_formatter.is_none());
    assert_eq!(decoded_style.background, style.background);
    assert_eq!(decoded_style.up_candle, style.up_candle);

    let ov = ChartStyleOverrides::default()
        .with_background(Color::from_rgb_hex(0x102030))
        .with_time_formatter(Some(std::sync::Arc::new(|ts| format!("{ts}"))))
        .with_value_formatter(Some(std::sync::Arc::new(|v| format!("{v}"))));
    let ov_json = serde_json::to_string(&ov).unwrap();
    assert!(!ov_json.contains("time_formatter"));
    assert!(!ov_json.contains("value_formatter"));
    let decoded_ov: ChartStyleOverrides = serde_json::from_str(&ov_json).unwrap();
    assert_eq!(decoded_ov.background, Some(Color::from_rgb_hex(0x102030)));
    assert!(decoded_ov.time_formatter.is_none());
    assert!(decoded_ov.value_formatter.is_none());

    // Partial JSON fills defaults from ChartStyle::dark().
    let partial: ChartStyle = serde_json::from_str(r#"{"hollow_up_candles":true}"#).unwrap();
    assert!(partial.hollow_up_candles);
    assert!(partial.tabular_nums);
    assert_eq!(partial.background, ChartStyle::dark().background);

    let non_tab = ChartStyle::dark()
        .try_with_overrides(&ChartStyleOverrides::default().with_tabular_nums(false))
        .unwrap();
    let non_tab_json = serde_json::to_string(&non_tab).unwrap();
    assert!(
        !serde_json::from_str::<ChartStyle>(&non_tab_json)
            .unwrap()
            .tabular_nums
    );

    let opts = ChartOptions::default()
        .with_crosshair_mode(CrosshairMode::MagnetWeak)
        .with_emit_pointer_move_events(true);
    let opts_json = serde_json::to_string(&opts).unwrap();
    assert_eq!(
        serde_json::from_str::<ChartOptions>(&opts_json).unwrap(),
        opts
    );

    for pane in [PaneId::Main, PaneId::named("rsi")] {
        let pane_json = serde_json::to_string(&pane).unwrap();
        assert_eq!(serde_json::from_str::<PaneId>(&pane_json).unwrap(), pane);
    }
    assert!(serde_json::from_str::<PaneId>(r#"{"Named":""}"#).is_err());
    assert!(serde_json::from_str::<PaneId>(r#"{"Named":"   "}"#).is_err());

    // Double-option fields preserve all 3 states: None (absent), Some(None) (null), Some(Some(c)).
    let c = Color::from_rgb_hex(0xabcdef);
    let chart_tri = ChartStyleOverrides {
        up_wick: None,
        down_wick: Some(None),
        up_border: Some(Some(c)),
        down_border: Some(None),
        crosshair_color: Some(Some(c)),
        ..Default::default()
    };
    let chart_tri_json = serde_json::to_string(&chart_tri).unwrap();
    assert!(!chart_tri_json.contains("\"up_wick\""));
    assert!(chart_tri_json.contains("\"down_wick\":null"));
    let chart_tri_decoded: ChartStyleOverrides = serde_json::from_str(&chart_tri_json).unwrap();
    assert_eq!(chart_tri_decoded.up_wick, None);
    assert_eq!(chart_tri_decoded.down_wick, Some(None));
    assert_eq!(chart_tri_decoded.up_border, Some(Some(c)));
    assert_eq!(chart_tri_decoded.down_border, Some(None));
    assert_eq!(chart_tri_decoded.crosshair_color, Some(Some(c)));

    for point_color in [None, Some(None), Some(Some(c))] {
        let line_ov = LineStyleOverrides {
            point_color,
            ..Default::default()
        };
        let line_ov_json = serde_json::to_string(&line_ov).unwrap();
        assert_eq!(
            line_ov_json.contains("\"point_color\""),
            point_color.is_some()
        );
        let decoded: LineStyleOverrides = serde_json::from_str(&line_ov_json).unwrap();
        assert_eq!(decoded.point_color, point_color);
    }

    // Empty JSON objects deserialize to Default::default() for #[non_exhaustive] structs.
    assert_eq!(
        serde_json::from_str::<ChartOptions>("{}").unwrap(),
        ChartOptions::default()
    );
    assert_eq!(
        serde_json::from_str::<LineStyle>("{}").unwrap(),
        LineStyle::default()
    );
    assert_eq!(
        serde_json::from_str::<LineStyleOverrides>("{}").unwrap(),
        LineStyleOverrides::default()
    );
    assert_eq!(
        serde_json::from_str::<HistogramStyle>("{}").unwrap(),
        HistogramStyle::default()
    );
    assert_eq!(
        serde_json::from_str::<HistogramStyleOverrides>("{}").unwrap(),
        HistogramStyleOverrides::default()
    );
    assert_eq!(
        serde_json::from_str::<super::AreaStyle>("{}").unwrap(),
        super::AreaStyle::default()
    );
    assert_eq!(
        serde_json::from_str::<super::BaselineStyle>("{}").unwrap(),
        super::BaselineStyle::default()
    );
    assert_eq!(
        serde_json::from_str::<super::BarColorOverride>("{}").unwrap(),
        super::BarColorOverride::default()
    );

    let appearance = super::MainSeriesAppearance::Scalar(super::SeriesAppearance::ThemeLine {
        palette_slot: 2,
        overrides: LineStyleOverrides::default().with_width(2.0),
    });
    let app_json = serde_json::to_string(&appearance).unwrap();
    assert_eq!(
        serde_json::from_str::<super::MainSeriesAppearance>(&app_json).unwrap(),
        appearance
    );

    let bar_ov = super::BarColorOverride::solid(Color::from_rgb_hex(0xffaa00));
    let bar_ov_json = serde_json::to_string(&bar_ov).unwrap();
    assert_eq!(
        serde_json::from_str::<super::BarColorOverride>(&bar_ov_json).unwrap(),
        bar_ov
    );

    // ValueScaleId round-trip and blank Overlay rejection.
    use crate::ValueScaleId;
    for scale in [
        ValueScaleId::Right,
        ValueScaleId::Left,
        ValueScaleId::overlay("vol-ovr"),
    ] {
        let json = serde_json::to_string(&scale).unwrap();
        assert_eq!(serde_json::from_str::<ValueScaleId>(&json).unwrap(), scale);
    }
    assert!(serde_json::from_str::<ValueScaleId>(r#"{"Overlay":""}"#).is_err());
    assert!(serde_json::from_str::<ValueScaleId>(r#"{"Overlay":"   "}"#).is_err());

    // All 5 new double-option fields on ChartStyleOverrides preserve None / Some(None) / Some(Some(c)).
    let sep = Color::from_rgb_hex(0x111213);
    let flat = Color::from_rgb_hex(0x212223);
    let xbg = Color::from_rgb_hex(0x313233);
    let xfg = Color::from_rgb_hex(0x414243);
    let lpl = Color::from_rgb_hex(0x515253);
    let new_tri = ChartStyleOverrides {
        pane_separator_color: None,
        flat_candle: Some(None),
        crosshair_label_background: Some(Some(xbg)),
        crosshair_label_text: Some(None),
        last_price_line_color: Some(Some(lpl)),
        grid_line_pattern: Some(LinePattern::Dashed {
            dash: 2.0,
            gap: 4.0,
        }),
        pane_separator_thickness: Some(2.5),
        crosshair_width: Some(1.5),
        crosshair_label_corner_radius: Some(4.0),
        last_price_line_width: Some(2.0),
        last_price_line_pattern: Some(LinePattern::Dashed {
            dash: 6.0,
            gap: 3.0,
        }),
        ..Default::default()
    };
    let new_tri_json = serde_json::to_string(&new_tri).unwrap();
    assert!(!new_tri_json.contains("\"pane_separator_color\""));
    assert!(new_tri_json.contains("\"flat_candle\":null"));
    assert!(new_tri_json.contains("\"crosshair_label_text\":null"));
    let new_tri_decoded: ChartStyleOverrides = serde_json::from_str(&new_tri_json).unwrap();
    assert_eq!(new_tri_decoded, new_tri);

    let full_style = ChartStyle::dark()
        .try_with_overrides(
            &ChartStyleOverrides::default()
                .with_pane_separator_color(Some(sep))
                .with_flat_candle(Some(flat))
                .with_crosshair_label_background(Some(xbg))
                .with_crosshair_label_text(Some(xfg))
                .with_last_price_line_color(Some(lpl))
                .with_grid_line_pattern(LinePattern::Dashed {
                    dash: 3.0,
                    gap: 3.0,
                })
                .with_pane_separator_thickness(2.0)
                .with_crosshair_width(1.75)
                .with_crosshair_label_corner_radius(3.0)
                .with_last_price_line_width(2.0)
                .with_last_price_line_pattern(LinePattern::Dashed {
                    dash: 5.0,
                    gap: 2.0,
                }),
        )
        .unwrap();
    let full_json = serde_json::to_string(&full_style).unwrap();
    assert_eq!(
        serde_json::from_str::<ChartStyle>(&full_json).unwrap(),
        full_style
    );

    // ChartOptions keyboard navigation defaults and round-trip.
    let kb_opts = ChartOptions::default()
        .with_enable_keyboard_navigation(false)
        .with_keyboard_pan_bars(10.0)
        .with_keyboard_zoom_factor(1.5);
    let kb_json = serde_json::to_string(&kb_opts).unwrap();
    assert_eq!(
        serde_json::from_str::<ChartOptions>(&kb_json).unwrap(),
        kb_opts
    );
}

#[test]
fn new_style_fields_and_keyboard_options_validate_and_clear() {
    use crate::{ChartError, ChartOptions};

    let dark = ChartStyle::dark();
    assert_eq!(dark.grid_line_pattern, LinePattern::Solid);
    assert_eq!(dark.pane_separator_color, None);
    assert_eq!(dark.pane_separator_thickness, 3.0);
    assert_eq!(dark.flat_candle, None);
    assert_eq!(dark.crosshair_width, 1.0);
    assert_eq!(dark.crosshair_label_background, None);
    assert_eq!(dark.crosshair_label_text, None);
    assert_eq!(dark.crosshair_label_corner_radius, 0.0);
    assert_eq!(dark.last_price_line_color, None);
    assert_eq!(dark.last_price_line_width, 1.0);
    assert_eq!(dark.last_price_line_pattern, LinePattern::Solid);

    let c1 = Color::from_rgb_hex(0x112233);
    let c2 = Color::from_rgb_hex(0x445566);
    let c3 = Color::from_rgb_hex(0x778899);
    let c4 = Color::from_rgb_hex(0xaabbcc);
    let c5 = Color::from_rgb_hex(0xddeeff);
    let ov = ChartStyleOverrides::default()
        .with_grid_line_pattern(LinePattern::Dashed {
            dash: 2.0,
            gap: 4.0,
        })
        .with_pane_separator_color(Some(c1))
        .with_pane_separator_thickness(2.0)
        .with_flat_candle(Some(c2))
        .with_crosshair_width(1.5)
        .with_crosshair_label_background(Some(c3))
        .with_crosshair_label_text(Some(c4))
        .with_crosshair_label_corner_radius(3.5)
        .with_last_price_line_color(Some(c5))
        .with_last_price_line_width(2.0)
        .with_last_price_line_pattern(LinePattern::Dashed {
            dash: 6.0,
            gap: 2.0,
        });
    assert!(format!("{ov:?}").contains("pane_separator_color"));
    assert!(format!("{ov:?}").contains("last_price_line_pattern"));
    let styled = dark.try_with_overrides(&ov).unwrap();
    assert_eq!(styled.pane_separator_color, Some(c1));
    assert_eq!(styled.flat_candle, Some(c2));
    assert_eq!(styled.crosshair_label_background, Some(c3));
    assert_eq!(styled.crosshair_label_text, Some(c4));
    assert_eq!(styled.last_price_line_color, Some(c5));
    assert_eq!(styled.crosshair_label_corner_radius, 3.5);
    assert!(format!("{styled:?}").contains("flat_candle"));
    assert_ne!(styled, dark);

    let cleared = styled
        .try_with_overrides(
            &ChartStyleOverrides::default()
                .with_pane_separator_color(None)
                .with_flat_candle(None)
                .with_crosshair_label_background(None)
                .with_crosshair_label_text(None)
                .with_last_price_line_color(None),
        )
        .unwrap();
    assert_eq!(cleared.pane_separator_color, None);
    assert_eq!(cleared.flat_candle, None);
    assert_eq!(cleared.crosshair_label_background, None);
    assert_eq!(cleared.crosshair_label_text, None);
    assert_eq!(cleared.last_price_line_color, None);

    // Validation errors for every new numeric/pattern field.
    assert_eq!(
        dark.try_with_overrides(&ChartStyleOverrides::default().with_grid_line_pattern(
            LinePattern::Dashed {
                dash: 0.0,
                gap: 2.0
            }
        )),
        Err(StyleError::InvalidPositiveValue {
            field: "grid_line_dash",
            value: 0.0
        })
    );
    assert_eq!(
        dark.try_with_overrides(&ChartStyleOverrides::default().with_grid_line_pattern(
            LinePattern::Dashed {
                dash: 2.0,
                gap: -1.0
            }
        )),
        Err(StyleError::InvalidPositiveValue {
            field: "grid_line_gap",
            value: -1.0
        })
    );
    assert_eq!(
        dark.try_with_overrides(&ChartStyleOverrides::default().with_pane_separator_thickness(0.0)),
        Err(StyleError::InvalidPositiveValue {
            field: "pane_separator_thickness",
            value: 0.0
        })
    );
    assert_eq!(
        dark.try_with_overrides(&ChartStyleOverrides::default().with_crosshair_width(-2.0)),
        Err(StyleError::InvalidPositiveValue {
            field: "crosshair_width",
            value: -2.0
        })
    );
    assert_eq!(
        dark.try_with_overrides(
            &ChartStyleOverrides::default().with_crosshair_label_corner_radius(-0.5)
        ),
        Err(StyleError::InvalidNonNegativeValue {
            field: "crosshair_label_corner_radius",
            value: -0.5
        })
    );
    assert_eq!(
        dark.try_with_overrides(&ChartStyleOverrides::default().with_last_price_line_width(0.0)),
        Err(StyleError::InvalidPositiveValue {
            field: "last_price_line_width",
            value: 0.0
        })
    );
    assert_eq!(
        dark.try_with_overrides(
            &ChartStyleOverrides::default().with_last_price_line_pattern(LinePattern::Dashed {
                dash: 3.0,
                gap: 0.0
            })
        ),
        Err(StyleError::InvalidPositiveValue {
            field: "last_price_line_gap",
            value: 0.0
        })
    );
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(matches!(
            dark.try_with_overrides(
                &ChartStyleOverrides::default().with_pane_separator_thickness(bad)
            ),
            Err(StyleError::InvalidPositiveValue {
                field: "pane_separator_thickness",
                ..
            })
        ));
        assert!(matches!(
            dark.try_with_overrides(&ChartStyleOverrides::default().with_crosshair_width(bad)),
            Err(StyleError::InvalidPositiveValue {
                field: "crosshair_width",
                ..
            })
        ));
        assert!(matches!(
            dark.try_with_overrides(
                &ChartStyleOverrides::default().with_crosshair_label_corner_radius(bad)
            ),
            Err(StyleError::InvalidNonNegativeValue {
                field: "crosshair_label_corner_radius",
                ..
            })
        ));
        assert!(matches!(
            dark.try_with_overrides(
                &ChartStyleOverrides::default().with_last_price_line_width(bad)
            ),
            Err(StyleError::InvalidPositiveValue {
                field: "last_price_line_width",
                ..
            })
        ));
        assert!(matches!(
            dark.try_with_overrides(&ChartStyleOverrides::default().with_grid_line_pattern(
                LinePattern::Dashed {
                    dash: bad,
                    gap: 2.0
                }
            )),
            Err(StyleError::InvalidPositiveValue {
                field: "grid_line_dash",
                ..
            })
        ));
        assert!(matches!(
            dark.try_with_overrides(
                &ChartStyleOverrides::default().with_last_price_line_pattern(LinePattern::Dashed {
                    dash: 2.0,
                    gap: bad
                })
            ),
            Err(StyleError::InvalidPositiveValue {
                field: "last_price_line_gap",
                ..
            })
        ));
    }

    // ChartOptions keyboard navigation validation.
    let opts = ChartOptions::default();
    assert!(opts.enable_keyboard_navigation);
    assert_eq!(opts.keyboard_pan_bars, 5.0);
    assert_eq!(opts.keyboard_zoom_factor, 1.2);
    assert!(opts.validate().is_ok());
    assert_eq!(
        opts.clone().with_keyboard_pan_bars(0.0).validate(),
        Err(ChartError::InvalidOption {
            field: "keyboard_pan_bars",
            value: 0.0
        })
    );
    assert_eq!(
        opts.clone().with_keyboard_zoom_factor(1.0).validate(),
        Err(ChartError::InvalidOption {
            field: "keyboard_zoom_factor",
            value: 1.0
        })
    );
    assert!(matches!(
        opts.with_keyboard_zoom_factor(f64::NAN).validate(),
        Err(ChartError::InvalidOption { field: "keyboard_zoom_factor", value }) if value.is_nan()
    ));
}

#[test]
fn time_zone_offset_resolver_and_hollow_candlestick_and_pinned_crosshair() {
    use std::sync::Arc;

    use gpui_klinechart_core::ValueConstraint;

    use super::{
        ChartStyle, ChartStyleOverrides, MainSeriesAppearance, MainSeriesStyle,
        TimeZoneOffsetResolver, format_time_label,
    };
    use crate::{PaneId, PinnedCrosshair};

    // Resolver fallback vs active override, Debug, PartialEq (Arc::ptr_eq), and clear.
    let mut base = ChartStyle::dark();
    base.time_zone_offset_seconds = 3_600;
    assert_eq!(base.resolve_time_zone_offset_seconds(0), 3_600);

    let r1: TimeZoneOffsetResolver = Arc::new(|ts| if ts < 1_000 { -18_000 } else { -14_400 });
    let r2: TimeZoneOffsetResolver = Arc::new(|ts| if ts < 1_000 { -18_000 } else { -14_400 });
    let with_r1 = base
        .try_with_overrides(
            &ChartStyleOverrides::default().with_time_zone_offset_resolver(Some(r1.clone())),
        )
        .unwrap();
    let with_r1_clone = base
        .try_with_overrides(
            &ChartStyleOverrides::default().with_time_zone_offset_resolver(Some(r1.clone())),
        )
        .unwrap();
    let with_r2 = base
        .try_with_overrides(
            &ChartStyleOverrides::default().with_time_zone_offset_resolver(Some(r2)),
        )
        .unwrap();
    assert_eq!(with_r1, with_r1_clone);
    assert_ne!(with_r1, with_r2);
    assert_ne!(with_r1, base);
    assert!(format!("{with_r1:?}").contains("time_zone_offset_resolver"));
    assert!(format!("{with_r1:?}").contains("<resolver>"));
    assert_eq!(with_r1.resolve_time_zone_offset_seconds(0), -18_000);
    assert_eq!(with_r1.resolve_time_zone_offset_seconds(1_000), -14_400);

    let ts_utc = 1_767_225_600_000_i64 + 12 * 3_600_000; // 2026-01-01 12:00 UTC
    let resolver_noon: TimeZoneOffsetResolver = Arc::new(|ts| {
        if ts < 1_767_225_600_000_i64 + 12 * 3_600_000 {
            -18_000
        } else {
            -14_400
        }
    });
    let styled = base
        .try_with_overrides(
            &ChartStyleOverrides::default().with_time_zone_offset_resolver(Some(resolver_noon)),
        )
        .unwrap();
    assert_eq!(format_time_label(ts_utc - 60_000, &styled), "06:59");
    assert_eq!(format_time_label(ts_utc, &styled), "08:00");

    let cleared_ov = ChartStyleOverrides::default().with_time_zone_offset_resolver(None);
    assert!(!format!("{cleared_ov:?}").contains("Some(\"<resolver>\")"));
    let cleared = styled.try_with_overrides(&cleared_ov).unwrap();
    assert!(cleared.time_zone_offset_resolver.is_none());
    assert_eq!(cleared.resolve_time_zone_offset_seconds(ts_utc), 3_600);

    // MainSeriesAppearance / MainSeriesStyle HollowCandlestick conversion & resolve.
    let hollow_app: MainSeriesAppearance = MainSeriesStyle::HollowCandlestick.into();
    assert_eq!(hollow_app, MainSeriesAppearance::HollowCandlestick);
    assert_eq!(
        hollow_app
            .try_resolve(&ChartStyle::dark(), ValueConstraint::Any)
            .unwrap(),
        MainSeriesStyle::HollowCandlestick
    );

    // PinnedCrosshair constructors.
    let p_full = PinnedCrosshair::new(PaneId::Main, Some(42), 100.5);
    assert_eq!(p_full.pane, PaneId::Main);
    assert_eq!(p_full.timestamp, Some(42));
    assert_eq!(p_full.value, 100.5);
    let p_val = PinnedCrosshair::at_value(PaneId::named("rsi"), 50.0);
    assert_eq!(p_val.timestamp, None);
    assert_eq!(p_val.value, 50.0);

    #[cfg(feature = "serde")]
    {
        let s_json = serde_json::to_string(&styled).unwrap();
        assert!(!s_json.contains("time_zone_offset_resolver"));
        let s_dec: ChartStyle = serde_json::from_str(&s_json).unwrap();
        assert!(s_dec.time_zone_offset_resolver.is_none());

        let ov = ChartStyleOverrides::default().with_time_zone_offset_resolver(Some(r1));
        let ov_json = serde_json::to_string(&ov).unwrap();
        assert!(!ov_json.contains("time_zone_offset_resolver"));
        let ov_dec: ChartStyleOverrides = serde_json::from_str(&ov_json).unwrap();
        assert!(ov_dec.time_zone_offset_resolver.is_none());

        let hs = MainSeriesStyle::HollowCandlestick;
        let hs_json = serde_json::to_string(&hs).unwrap();
        assert_eq!(
            serde_json::from_str::<MainSeriesStyle>(&hs_json).unwrap(),
            hs
        );

        let ha = MainSeriesAppearance::HollowCandlestick;
        let ha_json = serde_json::to_string(&ha).unwrap();
        assert_eq!(
            serde_json::from_str::<MainSeriesAppearance>(&ha_json).unwrap(),
            ha
        );

        let p_json = serde_json::to_string(&p_full).unwrap();
        assert_eq!(
            serde_json::from_str::<PinnedCrosshair>(&p_json).unwrap(),
            p_full
        );
    }
}

#[test]
fn trend_palette_presets_mapping_and_style_integrations() {
    use super::{BaselineStyle, HistogramColorMode, TrendPalette};

    let dark = ChartStyle::dark();
    let light = ChartStyle::light();

    // Presets match ChartStyle::dark() / ChartStyle::light().
    let g_dark = TrendPalette::green_up_dark();
    let g_light = TrendPalette::green_up_light();
    assert_eq!(TrendPalette::default(), g_dark);
    assert_eq!(g_dark.up, dark.up_candle);
    assert_eq!(g_dark.down, dark.down_candle);
    assert_eq!(g_dark.neutral, dark.default_histogram.neutral_color);
    assert_eq!(g_light.up, light.up_candle);
    assert_eq!(g_light.down, light.down_candle);
    assert_eq!(g_light.neutral, light.default_histogram.neutral_color);

    let r_dark = TrendPalette::red_up_dark();
    let r_light = TrendPalette::red_up_light();
    assert_eq!(r_dark, g_dark.swapped());
    assert_eq!(r_light, g_light.swapped());
    assert_eq!(r_dark.up, g_dark.down);
    assert_eq!(r_dark.down, g_dark.up);
    assert_eq!(r_dark.neutral, g_dark.neutral);

    // for_change and for_values edge cases.
    assert_eq!(g_dark.for_change(1.5), g_dark.up);
    assert_eq!(g_dark.for_change(-0.25), g_dark.down);
    assert_eq!(g_dark.for_change(0.0), g_dark.neutral);
    assert_eq!(g_dark.for_change(-0.0), g_dark.neutral);
    assert_eq!(g_dark.for_change(f64::NAN), g_dark.neutral);
    assert_eq!(g_dark.for_change(f64::INFINITY), g_dark.neutral);
    assert_eq!(g_dark.for_change(f64::NEG_INFINITY), g_dark.neutral);

    assert_eq!(g_dark.for_values(105.0, 100.0), g_dark.up);
    assert_eq!(g_dark.for_values(95.0, 100.0), g_dark.down);
    assert_eq!(g_dark.for_values(100.0, 100.0), g_dark.neutral);
    assert_eq!(g_dark.for_values(f64::MAX, -f64::MAX), g_dark.up);
    assert_eq!(g_dark.for_values(-f64::MAX, f64::MAX), g_dark.down);
    assert_eq!(g_dark.for_values(f64::NAN, 100.0), g_dark.neutral);
    assert_eq!(g_dark.for_values(100.0, f64::NAN), g_dark.neutral);
    assert_eq!(g_dark.for_values(f64::INFINITY, 100.0), g_dark.neutral);
    assert_eq!(g_dark.for_values(100.0, f64::NEG_INFINITY), g_dark.neutral);
    assert_eq!(
        g_dark.for_values(f64::INFINITY, f64::INFINITY),
        g_dark.neutral
    );

    // HistogramStyle and HistogramStyleOverrides.
    let custom = TrendPalette::new(
        Color::from_rgb_hex(0x11aa22),
        Color::from_rgb_hex(0xcc3344),
        Color::from_rgb_hex(0x778899),
    );
    let hist = HistogramStyle {
        baseline: 5.0,
        width_ratio: 0.5,
        color_mode: HistogramColorMode::ByBarDirection,
        ..HistogramStyle::default()
    }
    .with_trend_palette(custom);
    assert_eq!(hist.positive_color, custom.up);
    assert_eq!(hist.negative_color, custom.down);
    assert_eq!(hist.neutral_color, custom.neutral);
    assert_eq!(hist.baseline, 5.0);
    assert_eq!(hist.width_ratio, 0.5);
    assert_eq!(hist.color_mode, HistogramColorMode::ByBarDirection);

    let hist_ov = HistogramStyleOverrides::default()
        .with_baseline(2.5)
        .with_width_ratio(0.4)
        .with_color_mode(HistogramColorMode::ByBarDirection)
        .with_trend_palette(custom);
    assert_eq!(hist_ov.positive_color, Some(custom.up));
    assert_eq!(hist_ov.negative_color, Some(custom.down));
    assert_eq!(hist_ov.neutral_color, Some(custom.neutral));
    assert_eq!(hist_ov.baseline, Some(2.5));
    assert_eq!(hist_ov.width_ratio, Some(0.4));
    assert_eq!(hist_ov.color_mode, Some(HistogramColorMode::ByBarDirection));

    // BaselineStyle preserves all 4 gradient stop alphas.
    let baseline = BaselineStyle::dark(100.0);
    let b_alphas = (
        baseline.top_fill_color1.a(),
        baseline.top_fill_color2.a(),
        baseline.bottom_fill_color1.a(),
        baseline.bottom_fill_color2.a(),
    );
    let b_updated = baseline.with_trend_palette(custom);
    assert_eq!(b_updated.top_line_color, custom.up);
    assert_eq!(b_updated.bottom_line_color, custom.down);
    assert_eq!(b_updated.top_fill_color1, custom.up.with_alpha(b_alphas.0));
    assert_eq!(b_updated.top_fill_color2, custom.up.with_alpha(b_alphas.1));
    assert_eq!(
        b_updated.bottom_fill_color1,
        custom.down.with_alpha(b_alphas.2)
    );
    assert_eq!(
        b_updated.bottom_fill_color2,
        custom.down.with_alpha(b_alphas.3)
    );

    // ChartStyle::with_trend_palette leaves explicit wick/border/flat untouched.
    let explicit_wick = Color::from_rgb_hex(0x010101);
    let explicit_border = Color::from_rgb_hex(0x020202);
    let explicit_flat = Color::from_rgb_hex(0x030303);
    let mut styled = dark.clone();
    styled.up_wick = Some(explicit_wick);
    styled.down_wick = Some(explicit_wick);
    styled.up_border = Some(explicit_border);
    styled.down_border = Some(explicit_border);
    styled.flat_candle = Some(explicit_flat);
    assert_eq!(dark.trend_palette(), g_dark);
    let recolored = styled.with_trend_palette(r_dark);
    assert_eq!(recolored.up_candle, r_dark.up);
    assert_eq!(recolored.down_candle, r_dark.down);
    assert_eq!(recolored.default_histogram.positive_color, r_dark.up);
    assert_eq!(recolored.default_histogram.negative_color, r_dark.down);
    assert_eq!(recolored.default_histogram.neutral_color, r_dark.neutral);
    assert_eq!(recolored.up_wick, Some(explicit_wick));
    assert_eq!(recolored.down_wick, Some(explicit_wick));
    assert_eq!(recolored.up_border, Some(explicit_border));
    assert_eq!(recolored.down_border, Some(explicit_border));
    assert_eq!(recolored.flat_candle, Some(explicit_flat));
    assert_eq!(
        recolored.trend_palette(),
        TrendPalette::new(r_dark.up, r_dark.down, explicit_flat)
    );

    // ChartStyleOverrides::with_trend_palette preserves existing histogram fields.
    let ov = ChartStyleOverrides {
        default_histogram: Some(
            HistogramStyleOverrides::default()
                .with_baseline(10.0)
                .with_width_ratio(0.75)
                .with_color_mode(HistogramColorMode::ByBarDirection),
        ),
        ..Default::default()
    }
    .with_trend_palette(r_light);
    assert_eq!(ov.up_candle, Some(r_light.up));
    assert_eq!(ov.down_candle, Some(r_light.down));
    let merged = ov.try_apply(&light).unwrap();
    assert_eq!(merged.up_candle, r_light.up);
    assert_eq!(merged.down_candle, r_light.down);
    assert_eq!(merged.default_histogram.positive_color, r_light.up);
    assert_eq!(merged.default_histogram.negative_color, r_light.down);
    assert_eq!(merged.default_histogram.neutral_color, r_light.neutral);
    assert_eq!(merged.default_histogram.baseline, 10.0);
    assert_eq!(merged.default_histogram.width_ratio, 0.75);
    assert_eq!(
        merged.default_histogram.color_mode,
        HistogramColorMode::ByBarDirection
    );

    // Also works when default_histogram starts as None.
    let fresh_ov = ChartStyleOverrides::default().with_trend_palette(r_dark);
    let fresh_merged = fresh_ov.try_apply(&dark).unwrap();
    assert_eq!(fresh_merged.trend_palette(), r_dark);

    #[cfg(feature = "serde")]
    {
        let json = serde_json::to_string(&custom).unwrap();
        assert_eq!(serde_json::from_str::<TrendPalette>(&json).unwrap(), custom);
        assert_eq!(
            serde_json::from_str::<TrendPalette>("{}").unwrap(),
            TrendPalette::default()
        );
    }
}

#[test]
fn candle_width_ratio_defaults_validates_overrides_and_serde() {
    let dark = ChartStyle::dark();
    let light = ChartStyle::light();
    assert_eq!(dark.candle_width_ratio, 0.64);
    assert_eq!(light.candle_width_ratio, 0.64);

    for valid in [0.01_f32, 0.5, 0.64, 0.85, 1.0] {
        let mut style = dark.clone();
        style.candle_width_ratio = valid;
        assert!(style.validate().is_ok(), "expected {valid} to be valid");
    }

    for invalid in [0.0_f32, -0.2, 1.01, f32::NAN, f32::INFINITY] {
        let err = ChartStyleOverrides::default()
            .with_candle_width_ratio(invalid)
            .try_apply(&dark)
            .unwrap_err();
        assert!(
            matches!(err, StyleError::InvalidWidthRatio { .. }),
            "expected InvalidWidthRatio for {invalid}, got {err:?}"
        );
    }

    let ov = ChartStyleOverrides::default().with_candle_width_ratio(0.8);
    let updated = ov.try_apply(&dark).unwrap();
    assert_eq!(updated.candle_width_ratio, 0.8);
    assert_ne!(updated, dark);

    #[cfg(feature = "serde")]
    {
        let json = serde_json::to_string(&updated).unwrap();
        let decoded: ChartStyle = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.candle_width_ratio, 0.8);

        let default_decoded: ChartStyle = serde_json::from_str("{}").unwrap();
        assert_eq!(default_decoded.candle_width_ratio, 0.64);
    }
}

#[test]
fn chart_style_overrides_all_with_builders_apply_and_compare() {
    use std::sync::Arc;

    let base = ChartStyle::dark();
    let c = |hex| Color::from_rgb_hex(hex);
    let time_fmt: crate::style::TimeFormatter = Arc::new(|ts| format!("t{ts}"));
    let tz_resolver: crate::style::TimeZoneOffsetResolver = Arc::new(|_| 3_600);
    let value_fmt: crate::style::ValueFormatter = Arc::new(|v| format!("{v:.3}"));
    let dashed_grid = LinePattern::Dashed {
        dash: 4.0,
        gap: 2.0,
    };
    let dashed_cross = LinePattern::Dashed {
        dash: 3.0,
        gap: 3.0,
    };
    let dashed_last = LinePattern::Dashed {
        dash: 2.0,
        gap: 1.0,
    };
    let palette = vec![c(0x111111), c(0x222222)];
    let line_ov = LineStyleOverrides::default().with_width(2.5);
    let hist_ov = HistogramStyleOverrides::default()
        .with_baseline(1.5)
        .with_width_ratio(0.5);

    let ov = ChartStyleOverrides::default()
        .with_background(c(0x010203))
        .with_panel_background(c(0x040506))
        .with_grid_line(c(0x070809))
        .with_border(c(0x0a0b0c))
        .with_text(c(0x0d0e0f))
        .with_muted_text(c(0x101112))
        .with_up_candle(c(0x131415))
        .with_down_candle(c(0x161718))
        .with_hollow_up_candles(true)
        .with_up_wick(Some(c(0x191a1b)))
        .with_down_wick(Some(c(0x1c1d1e)))
        .with_up_border(Some(c(0x1f2021)))
        .with_down_border(Some(c(0x222324)))
        .with_candle_width_ratio(0.8)
        .with_show_horizontal_grid(false)
        .with_show_vertical_grid(false)
        .with_grid_line_pattern(dashed_grid)
        .with_pane_separator_color(Some(c(0x252627)))
        .with_pane_separator_thickness(5.0)
        .with_flat_candle(Some(c(0x28292a)))
        .with_crosshair_color(Some(c(0x2b2c2d)))
        .with_crosshair_width(2.0)
        .with_crosshair_pattern(dashed_cross)
        .with_crosshair_label_background(Some(c(0x2e2f30)))
        .with_crosshair_label_text(Some(c(0x313233)))
        .with_crosshair_label_corner_radius(4.0)
        .with_show_crosshair_horizontal(false)
        .with_show_crosshair_vertical(false)
        .with_show_last_price_line(false)
        .with_last_price_line_color(Some(c(0x343536)))
        .with_last_price_line_width(1.75)
        .with_last_price_line_pattern(dashed_last)
        .with_show_last_price_label(false)
        .with_show_value_axis(false)
        .with_show_time_axis(false)
        .with_line_palette(palette.clone())
        .with_default_line(line_ov)
        .with_default_histogram(hist_ov)
        .with_last_price_line_alpha(123)
        .with_label_font_size(14.0)
        .with_small_font_size(10.0)
        .with_font_family("JetBrains Mono")
        .with_tabular_nums(false)
        .with_time_formatter(Some(time_fmt.clone()))
        .with_time_zone_offset_seconds(7_200)
        .with_time_zone_offset_resolver(Some(tz_resolver.clone()))
        .with_value_formatter(Some(value_fmt.clone()))
        .with_tick_mark_density(4.5)
        .with_entire_text_only(false)
        .with_value_min_move(0.001);

    let applied = ov.try_apply(&base).expect("all overrides must be valid");
    assert_eq!(applied.background, c(0x010203));
    assert_eq!(applied.panel_background, c(0x040506));
    assert_eq!(applied.grid_line, c(0x070809));
    assert_eq!(applied.border, c(0x0a0b0c));
    assert_eq!(applied.text, c(0x0d0e0f));
    assert_eq!(applied.muted_text, c(0x101112));
    assert_eq!(applied.up_candle, c(0x131415));
    assert_eq!(applied.down_candle, c(0x161718));
    assert!(applied.hollow_up_candles);
    assert_eq!(applied.up_wick, Some(c(0x191a1b)));
    assert_eq!(applied.down_wick, Some(c(0x1c1d1e)));
    assert_eq!(applied.up_border, Some(c(0x1f2021)));
    assert_eq!(applied.down_border, Some(c(0x222324)));
    assert_eq!(applied.candle_width_ratio, 0.8);
    assert!(!applied.show_horizontal_grid);
    assert!(!applied.show_vertical_grid);
    assert_eq!(applied.grid_line_pattern, dashed_grid);
    assert_eq!(applied.pane_separator_color, Some(c(0x252627)));
    assert_eq!(applied.pane_separator_thickness, 5.0);
    assert_eq!(applied.flat_candle, Some(c(0x28292a)));
    assert_eq!(applied.crosshair_color, Some(c(0x2b2c2d)));
    assert_eq!(applied.crosshair_width, 2.0);
    assert_eq!(applied.crosshair_pattern, dashed_cross);
    assert_eq!(applied.crosshair_label_background, Some(c(0x2e2f30)));
    assert_eq!(applied.crosshair_label_text, Some(c(0x313233)));
    assert_eq!(applied.crosshair_label_corner_radius, 4.0);
    assert!(!applied.show_crosshair_horizontal);
    assert!(!applied.show_crosshair_vertical);
    assert!(!applied.show_last_price_line);
    assert_eq!(applied.last_price_line_color, Some(c(0x343536)));
    assert_eq!(applied.last_price_line_width, 1.75);
    assert_eq!(applied.last_price_line_pattern, dashed_last);
    assert!(!applied.show_last_price_label);
    assert!(!applied.show_value_axis);
    assert!(!applied.show_time_axis);
    assert_eq!(applied.line_palette, palette);
    assert_eq!(applied.default_line.width, 2.5);
    assert_eq!(applied.default_histogram.baseline, 1.5);
    assert_eq!(applied.default_histogram.width_ratio, 0.5);
    assert_eq!(applied.last_price_line_alpha, 123);
    assert_eq!(applied.label_font_size, 14.0);
    assert_eq!(applied.small_font_size, 10.0);
    assert_eq!(applied.font_family, "JetBrains Mono");
    assert!(!applied.tabular_nums);
    assert!(Arc::ptr_eq(
        applied.time_formatter.as_ref().unwrap(),
        &time_fmt
    ));
    assert_eq!(applied.time_zone_offset_seconds, 7_200);
    assert!(Arc::ptr_eq(
        applied.time_zone_offset_resolver.as_ref().unwrap(),
        &tz_resolver
    ));
    assert!(Arc::ptr_eq(
        applied.value_formatter.as_ref().unwrap(),
        &value_fmt
    ));
    assert_eq!(applied.tick_mark_density, 4.5);
    assert!(!applied.entire_text_only);
    assert_eq!(applied.value_min_move, 0.001);
    assert_ne!(applied, base);

    // Individual grid toggles operate independently.
    let horiz_only = ChartStyleOverrides::default()
        .with_show_horizontal_grid(false)
        .try_apply(&base)
        .unwrap();
    assert!(!horiz_only.show_horizontal_grid);
    assert!(horiz_only.show_vertical_grid);
    assert_ne!(horiz_only, base);

    // Clearing optional color fields with Some(None) distinguishes from default None.
    let cleared_ov = ChartStyleOverrides::default()
        .with_up_wick(None)
        .with_down_wick(None)
        .with_up_border(None)
        .with_down_border(None)
        .with_crosshair_color(None);
    assert_ne!(cleared_ov, ChartStyleOverrides::default());
    let cleared = cleared_ov.try_apply(&applied).unwrap();
    assert_eq!(cleared.up_wick, None);
    assert_eq!(cleared.down_wick, None);
    assert_eq!(cleared.up_border, None);
    assert_eq!(cleared.down_border, None);
    assert_eq!(cleared.crosshair_color, None);
    assert_ne!(cleared, applied);
}

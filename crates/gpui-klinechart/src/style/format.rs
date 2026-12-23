//! Pure Layer-1 value and timestamp label formatting helpers plus axis tick
//! spacing metrics shared across `primitive`, `runtime`, and `render`.

use std::fmt::Write as _;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use gpui_klinechart_core::{TimeTickWeight, ValueScaleMode, civil_time_parts};

use super::{ChartStyle, ValueFormat, ValueFormatter, decimals_for_step};

/// Shared per-timestamp timezone offset resolver (returns offset in seconds
/// for Unix millisecond `timestamp`, enabling DST-aware time-axis boundaries
/// and labels without external chrono/tz dependencies).
pub type TimeZoneOffsetResolver = Arc<dyn Fn(i64) -> i64 + Send + Sync>;

const MONTH_ABBREVIATIONS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Returns `(min_mark_height, edge_margin)` derived from `style`.
pub(crate) fn value_tick_metrics(style: &ChartStyle) -> (f64, f64) {
    let font_size = f64::from(style.label_font_size);
    let mark_height = (font_size * f64::from(style.tick_mark_density))
        .ceil()
        .max(12.0);
    let edge_margin = if style.entire_text_only {
        font_size * 0.5
    } else {
        0.0
    };
    (mark_height, edge_margin)
}

/// Formats a pane axis or crosshair label obeying scale-mode semantics and
/// per-pane overrides:
/// 1. In `Percentage` / `IndexedTo100` mode, a per-pane `ValueFormat::Custom`
///    takes precedence; otherwise the mode-transformed percentage/index label
///    is used so a chart-level raw formatter never corrupts transformed axes.
/// 2. In `Linear` / `Logarithmic` mode, an explicit per-pane `ValueFormat`
///    takes precedence over `ChartStyle::value_formatter`.
/// 3. Otherwise `ChartStyle::value_formatter` runs, falling back to built-in
///    step-aware decimal formatting.
#[allow(clippy::too_many_arguments)]
pub(crate) fn format_pane_label(
    value: f64,
    step: f64,
    mode: ValueScaleMode,
    base: f64,
    default_min_move: f64,
    value_format: Option<&ValueFormat>,
    formatter: Option<&ValueFormatter>,
) -> String {
    let mut out = String::new();
    format_pane_label_into(
        &mut out,
        value,
        step,
        mode,
        base,
        default_min_move,
        value_format,
        formatter,
    );
    out
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn format_pane_label_into(
    out: &mut String,
    value: f64,
    step: f64,
    mode: ValueScaleMode,
    base: f64,
    default_min_move: f64,
    value_format: Option<&ValueFormat>,
    formatter: Option<&ValueFormatter>,
) {
    out.clear();
    if matches!(
        mode,
        ValueScaleMode::Percentage | ValueScaleMode::IndexedTo100
    ) {
        if let Some(ValueFormat::Custom {
            formatter: pane_fmt,
            ..
        }) = value_format
        {
            out.push_str(&pane_fmt(value));
            return;
        }
        format_value_into(out, value, step, mode, base, default_min_move);
        return;
    }
    if let Some(format) = value_format {
        format.format_value_into(out, value, step);
        return;
    }
    if let Some(formatter) = formatter {
        out.push_str(&formatter(value));
        return;
    }
    format_value_into(out, value, step, mode, base, default_min_move);
}

#[cfg(test)]
pub(crate) fn format_value(
    raw_value: f64,
    step: f64,
    mode: ValueScaleMode,
    base: f64,
    default_min_move: f64,
) -> String {
    let mut out = String::new();
    format_value_into(&mut out, raw_value, step, mode, base, default_min_move);
    out
}

pub(crate) fn format_value_into(
    out: &mut String,
    raw_value: f64,
    step: f64,
    mode: ValueScaleMode,
    base: f64,
    default_min_move: f64,
) {
    out.clear();
    if !raw_value.is_finite() {
        out.push('—');
        return;
    }
    let base = safe_base(base);
    let percentage = mode == ValueScaleMode::Percentage;
    let (value, display_step) = match mode {
        ValueScaleMode::Percentage => ((raw_value / base - 1.0) * 100.0, step * (100.0 / base)),
        ValueScaleMode::IndexedTo100 => (raw_value / base * 100.0, step * (100.0 / base)),
        ValueScaleMode::Linear | ValueScaleMode::Logarithmic | _ => (raw_value, step),
    };
    let decimals = match mode {
        ValueScaleMode::Percentage | ValueScaleMode::IndexedTo100 => {
            2usize.max(decimals_for_step(display_step)).min(10)
        }
        ValueScaleMode::Linear | ValueScaleMode::Logarithmic | _ => {
            let base_precision = decimals_for_step(default_min_move);
            base_precision.max(decimals_for_step(display_step)).min(10)
        }
    };
    let normalized = if value.abs() < 0.5 * 10.0_f64.powi(-(decimals as i32)) {
        0.0
    } else {
        value
    };
    let _ = write!(out, "{normalized:.decimals$}");
    if percentage {
        out.push('%');
    }
}

#[cfg(test)]
pub(crate) fn format_time_tick_label(
    timestamp: i64,
    weight: TimeTickWeight,
    tz_offset_seconds: i64,
) -> String {
    let mut out = String::new();
    format_time_tick_label_into(&mut out, timestamp, weight, tz_offset_seconds);
    out
}

pub(crate) fn format_time_tick_label_into(
    out: &mut String,
    timestamp: i64,
    weight: TimeTickWeight,
    tz_offset_seconds: i64,
) {
    out.clear();
    let (year, month, day, hour, minute, second, millis) =
        civil_time_parts(timestamp, tz_offset_seconds);
    match weight {
        TimeTickWeight::Year => {
            let _ = write!(out, "{year:04}");
        }
        TimeTickWeight::Month => {
            out.push_str(
                MONTH_ABBREVIATIONS
                    .get(month.saturating_sub(1) as usize)
                    .copied()
                    .unwrap_or("?"),
            );
        }
        TimeTickWeight::Day => {
            let _ = write!(out, "{day}");
        }
        TimeTickWeight::Hour12
        | TimeTickWeight::Hour6
        | TimeTickWeight::Hour3
        | TimeTickWeight::Hour1
        | TimeTickWeight::Minute30
        | TimeTickWeight::Minute5
        | TimeTickWeight::Minute1 => {
            let _ = write!(out, "{hour:02}:{minute:02}");
        }
        TimeTickWeight::Second30
        | TimeTickWeight::Second15
        | TimeTickWeight::Second5
        | TimeTickWeight::Second => {
            let _ = write!(out, "{hour:02}:{minute:02}:{second:02}");
        }
        TimeTickWeight::Millisecond500
        | TimeTickWeight::Millisecond100
        | TimeTickWeight::Millisecond10
        | TimeTickWeight::Millisecond1 => {
            let _ = write!(out, "{hour:02}:{minute:02}:{second:02}.{millis:03}");
        }
        _ => {
            let _ = write!(out, "{hour:02}:{minute:02}");
        }
    }
}

pub(crate) fn format_time_label(timestamp: i64, style: &ChartStyle) -> String {
    let mut out = String::new();
    format_time_label_into(&mut out, timestamp, style);
    out
}

pub(crate) fn format_time_label_into(out: &mut String, timestamp: i64, style: &ChartStyle) {
    out.clear();
    match &style.time_formatter {
        Some(formatter) => out.push_str(&formatter(timestamp)),
        None => {
            let tz_offset = style.resolve_time_zone_offset_seconds(timestamp);
            let (_, _, _, hour, minute, second, millis) = civil_time_parts(timestamp, tz_offset);
            if millis != 0 {
                let _ = write!(out, "{hour:02}:{minute:02}:{second:02}.{millis:03}");
            } else if second != 0 {
                let _ = write!(out, "{hour:02}:{minute:02}:{second:02}");
            } else {
                let _ = write!(out, "{hour:02}:{minute:02}");
            }
        }
    }
}

pub(crate) fn hash_value_format<H: Hasher>(format: Option<&ValueFormat>, hasher: &mut H) {
    match format {
        None => 0u8.hash(hasher),
        Some(ValueFormat::Decimal {
            precision,
            min_move,
        }) => {
            (1u8, *precision, min_move.to_bits()).hash(hasher);
        }
        Some(ValueFormat::Compact {
            precision,
            min_move,
        }) => {
            (2u8, *precision, min_move.to_bits()).hash(hasher);
        }
        Some(ValueFormat::Percent {
            precision,
            min_move,
        }) => {
            (3u8, *precision, min_move.to_bits()).hash(hasher);
        }
        Some(ValueFormat::Custom {
            min_move,
            formatter,
        }) => {
            let addr = Arc::as_ptr(formatter) as *const () as usize;
            (4u8, min_move.to_bits(), addr).hash(hasher);
        }
    }
}

fn safe_base(base: f64) -> f64 {
    if base.is_finite() && base > 0.0 {
        base
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui_klinechart_core::{ValueScale, ValueScaleMode};

    use super::{format_pane_label, format_value, value_tick_metrics};
    use crate::pane::{PaneAxis, PaneId};
    use crate::style::{ChartStyle, ValueFormat, ValueFormatter};

    #[test]
    fn labels_keep_configured_precision_and_never_abbreviate_values() {
        assert_eq!(
            format_value(100.4, 5.0, ValueScaleMode::Linear, 1.0, 0.01),
            "100.40"
        );
        assert_eq!(
            format_value(100.4, 0.5, ValueScaleMode::Linear, 1.0, 0.01),
            "100.40"
        );
        assert_eq!(
            format_value(100.4, 0.01, ValueScaleMode::Linear, 1.0, 0.01),
            "100.40"
        );
        assert_eq!(
            format_value(65_432.5, 500.0, ValueScaleMode::Linear, 1.0, 0.01),
            "65432.50"
        );
        assert_eq!(
            format_value(100.4, 5.0, ValueScaleMode::Linear, 1.0, 1.0),
            "100"
        );
        assert_eq!(
            format_value(110.0, 5.0, ValueScaleMode::Percentage, 100.0, 0.01),
            "10.00%"
        );
        assert_eq!(
            format_value(10020.0, 50.0, ValueScaleMode::Percentage, 10_000.0, 0.01),
            "0.20%"
        );
        assert_eq!(
            format_value(110.0, 5.0, ValueScaleMode::IndexedTo100, 100.0, 0.01),
            "110.00"
        );
        assert_eq!(
            format_value(10020.0, 50.0, ValueScaleMode::IndexedTo100, 10_000.0, 0.01),
            "100.20"
        );
        assert_eq!(
            format_value(0.00001234, 0.000002, ValueScaleMode::Linear, 1.0, 0.01),
            "0.000012"
        );
        assert_eq!(
            format_value(102.5, 2.5, ValueScaleMode::Linear, 1.0, 0.01),
            "102.50"
        );
        assert_eq!(
            format_value(100.25, 0.25, ValueScaleMode::Linear, 1.0, 0.01),
            "100.25"
        );
        assert_eq!(
            format_value(100.125, 0.125, ValueScaleMode::Linear, 1.0, 0.01),
            "100.125"
        );
    }

    #[test]
    fn value_tick_metrics_match_lwc_defaults_and_overrides() {
        let mut style = ChartStyle::dark();
        assert_eq!(value_tick_metrics(&style), (36.0, 6.0));
        style.entire_text_only = false;
        style.tick_mark_density = 2.0;
        assert_eq!(value_tick_metrics(&style), (24.0, 0.0));
        style.label_font_size = 4.0;
        assert_eq!(value_tick_metrics(&style), (12.0, 0.0));
    }

    #[test]
    fn pane_format_precedence_respects_per_pane_and_transformed_modes() {
        let vol_fmt = ValueFormat::volume();
        let chart_fmt: ValueFormatter = Arc::new(|v| format!("${v:.2}"));
        let custom_fmt = ValueFormat::Custom {
            min_move: 0.1,
            formatter: Arc::new(|v| format!("{v:.1}x")),
        };

        // Per-pane ValueFormat overrides chart-level value_formatter in Linear/Log modes.
        assert_eq!(
            format_pane_label(
                1_500.0,
                100.0,
                ValueScaleMode::Linear,
                1.0,
                0.01,
                Some(&vol_fmt),
                Some(&chart_fmt)
            ),
            "1.5K"
        );
        assert_eq!(
            format_pane_label(
                1_500.0,
                100.0,
                ValueScaleMode::Logarithmic,
                1.0,
                0.01,
                Some(&vol_fmt),
                Some(&chart_fmt)
            ),
            "1.5K"
        );

        // Chart-level value_formatter applies when the pane has no explicit ValueFormat.
        assert_eq!(
            format_pane_label(
                123.45,
                1.0,
                ValueScaleMode::Linear,
                1.0,
                0.01,
                None,
                Some(&chart_fmt)
            ),
            "$123.45"
        );

        // Transformed modes (Percentage / IndexedTo100) ignore raw chart_fmt and non-custom formats.
        assert_eq!(
            format_pane_label(
                110.0,
                5.0,
                ValueScaleMode::Percentage,
                100.0,
                0.01,
                Some(&vol_fmt),
                Some(&chart_fmt)
            ),
            "10.00%"
        );
        assert_eq!(
            format_pane_label(
                120.0,
                5.0,
                ValueScaleMode::IndexedTo100,
                100.0,
                0.01,
                None,
                Some(&chart_fmt)
            ),
            "120.00"
        );

        // Explicit per-pane Custom formatter overrides even transformed modes.
        assert_eq!(
            format_pane_label(
                120.0,
                5.0,
                ValueScaleMode::Percentage,
                100.0,
                0.01,
                Some(&custom_fmt),
                Some(&chart_fmt)
            ),
            "120.0x"
        );

        let crypto_vol = ValueFormat::Compact {
            precision: 3,
            min_move: 0.001,
        };
        let scale = ValueScale::new(ValueScaleMode::Linear, 0.0, 0.4).unwrap();
        let mut pane = PaneAxis::new(PaneId::named("vol"), scale, 0.25);
        pane.all_non_negative = true;
        pane.has_histogram = true;
        pane.value_format = Some(crypto_vol.clone());
        let min_move = pane.min_move(0.01);
        assert_eq!(min_move, 0.001);
        let ticks = pane.scale.ticks(160.0, 36.0, min_move, 6.0);
        assert!(
            ticks.len() >= 3,
            "expected multiple fractional ticks for 0.0..0.4, got {ticks:?}"
        );
        assert!(ticks.iter().any(|&t| t > 0.0 && t < 0.4));
        assert_eq!(
            format_pane_label(
                0.25,
                0.05,
                ValueScaleMode::Linear,
                1.0,
                0.01,
                Some(&crypto_vol),
                None
            ),
            "0.250"
        );
    }

    #[test]
    fn time_label_formatting_handles_subsecond_second_and_minute_resolution() {
        use super::{format_time_label, format_time_tick_label};
        use gpui_klinechart_core::TimeTickWeight;

        let base = 1_767_225_600_000_i64 + 13 * 3_600_000 + 5 * 60_000; // 2026-01-01 13:05:00.000 UTC
        let style = ChartStyle::dark();
        assert_eq!(format_time_label(base, &style), "13:05");
        assert_eq!(format_time_label(base + 9_000, &style), "13:05:09");
        assert_eq!(format_time_label(base + 9_427, &style), "13:05:09.427");
        assert_eq!(format_time_label(base + 42, &style), "13:05:00.042");

        assert_eq!(
            format_time_tick_label(base + 9_427, TimeTickWeight::Millisecond1, 0),
            "13:05:09.427"
        );
        assert_eq!(
            format_time_tick_label(base + 9_427, TimeTickWeight::Millisecond10, 0),
            "13:05:09.427"
        );
        assert_eq!(
            format_time_tick_label(base + 9_427, TimeTickWeight::Millisecond100, 0),
            "13:05:09.427"
        );
        assert_eq!(
            format_time_tick_label(base + 9_500, TimeTickWeight::Millisecond500, 0),
            "13:05:09.500"
        );
        assert_eq!(
            format_time_tick_label(base + 15_000, TimeTickWeight::Second15, 0),
            "13:05:15"
        );
        assert_eq!(
            format_time_tick_label(base + 30_000, TimeTickWeight::Second30, 0),
            "13:05:30"
        );
        assert_eq!(
            format_time_tick_label(base + 5_000, TimeTickWeight::Second5, 0),
            "13:05:05"
        );
        assert_eq!(
            format_time_tick_label(base, TimeTickWeight::Minute1, 0),
            "13:05"
        );
    }

    #[test]
    fn format_into_helpers_reuse_buffer_and_match_allocating_wrappers() {
        use super::{format_pane_label_into, format_time_label_into, format_time_tick_label_into};
        use gpui_klinechart_core::TimeTickWeight;

        let style = ChartStyle::dark();
        let mut buf = String::with_capacity(64);
        let cap = buf.capacity();
        buf.push_str("stale-prefix-to-clear");

        format_pane_label_into(
            &mut buf,
            123.45,
            0.5,
            ValueScaleMode::Linear,
            1.0,
            0.01,
            None,
            None,
        );
        assert_eq!(buf, "123.45");
        assert_eq!(buf.capacity(), cap);

        format_pane_label_into(
            &mut buf,
            1_500.0,
            100.0,
            ValueScaleMode::Linear,
            1.0,
            0.01,
            Some(&ValueFormat::volume()),
            None,
        );
        assert_eq!(buf, "1.5K");
        assert_eq!(buf.capacity(), cap);

        let ts = 1_767_225_600_000_i64 + 13 * 3_600_000 + 5 * 60_000 + 9_427;
        format_time_label_into(&mut buf, ts, &style);
        assert_eq!(buf, "13:05:09.427");
        assert_eq!(buf.capacity(), cap);

        format_time_tick_label_into(&mut buf, ts, TimeTickWeight::Hour1, 0);
        assert_eq!(buf, "13:05");
        assert_eq!(buf.capacity(), cap);
    }
}

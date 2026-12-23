//! Term structure, yield curve, and options implied-volatility smile workbench.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-charts --features term-structure --example term_structure`

use std::sync::Arc;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::{Color, LinePattern, LineStyle, TrendPalette, ValueFormatter};
use gpui_klinechart_charts::term_structure::{
    CurveInterpolation, TermPoint, TermReferenceX, TermSeries, TermStructureChart,
    TermStructureStyle, TermXAxisMode,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CurvePreset {
    YieldCurve,
    Futures,
    IvSmile,
}

impl CurvePreset {
    fn title(self) -> &'static str {
        match self {
            Self::YieldCurve => "US Treasury Yield Curve — 2s10s Inversion & Shift",
            Self::Futures => "WTI Crude Oil Futures Term Structure — Contango vs Backwardation",
            Self::IvSmile => "SPX Index Options Implied Volatility Smile / Skew",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Self::YieldCurve => {
                "1M to 30Y par yields · Spread fill highlights Today vs 1Y Ago shifts (bps)"
            }
            Self::Futures => {
                "Front 12 monthly contracts · Spread fill contrasts Current vs 6M Prior ($/bbl)"
            }
            Self::IvSmile => {
                "Strikes 5400–6200 · Proportional X axis with ATM 5800 reference line (vol pts)"
            }
        }
    }

    fn default_axis_mode(self) -> TermXAxisMode {
        match self {
            Self::YieldCurve | Self::Futures => TermXAxisMode::Categorical,
            Self::IvSmile => TermXAxisMode::Proportional,
        }
    }
}

struct TermStructureDemoView {
    chart: Entity<TermStructureChart>,
    preset: CurvePreset,
    interpolation: CurveInterpolation,
    x_axis_mode: TermXAxisMode,
    dark: bool,
}

impl TermStructureDemoView {
    fn new(cx: &mut Context<Self>) -> Self {
        let preset = CurvePreset::YieldCurve;
        let interpolation = CurveInterpolation::MonotoneCubic;
        let x_axis_mode = preset.default_axis_mode();
        let dark = true;
        let (series, style) = build_preset(preset, interpolation, x_axis_mode, dark);
        let chart = cx.new(|cx| TermStructureChart::new(series, style, cx));
        // Keep the comparison footer synced whenever hover or legend visibility changes.
        cx.observe(&chart, |_this, _chart, cx| cx.notify()).detach();

        Self {
            chart,
            preset,
            interpolation,
            x_axis_mode,
            dark,
        }
    }

    fn sync_chart(&mut self, rebuild_series: bool, cx: &mut Context<Self>) {
        let (series, style) =
            build_preset(self.preset, self.interpolation, self.x_axis_mode, self.dark);
        self.chart.update(cx, |chart, cx| {
            let _ = chart.try_set_style(style, cx);
            if rebuild_series {
                chart.set_series(series, cx);
            }
        });
        cx.notify();
    }

    fn select_preset(&mut self, preset: CurvePreset, cx: &mut Context<Self>) {
        if self.preset != preset {
            self.preset = preset;
            self.x_axis_mode = preset.default_axis_mode();
            self.sync_chart(true, cx);
        }
    }

    fn toggle_interp(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.interpolation = match self.interpolation {
            CurveInterpolation::MonotoneCubic => CurveInterpolation::Linear,
            CurveInterpolation::Linear | _ => CurveInterpolation::MonotoneCubic,
        };
        self.sync_chart(false, cx);
    }

    fn toggle_axis(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.x_axis_mode = match self.x_axis_mode {
            TermXAxisMode::Categorical => TermXAxisMode::Proportional,
            TermXAxisMode::Proportional | _ => TermXAxisMode::Categorical,
        };
        self.sync_chart(false, cx);
    }

    fn toggle_theme(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        let (mut series, style) =
            build_preset(self.preset, self.interpolation, self.x_axis_mode, self.dark);
        self.chart.update(cx, |chart, cx| {
            for s in &mut series {
                if let Some(prev) = chart.series().iter().find(|p| p.id == s.id) {
                    s.visible = prev.visible;
                }
            }
            let _ = chart.try_set_style(style, cx);
            chart.set_series(series, cx);
        });
        cx.notify();
    }
}

fn c(color: Color) -> Hsla {
    rgba(color.to_rgba_u32()).into()
}

fn make_line(hex: u32, width: f32, dashed: bool) -> LineStyle {
    let mut line = LineStyle::default();
    line.color = Color::from_rgb_hex(hex);
    line.width = width;
    if dashed {
        line.pattern = LinePattern::Dashed {
            dash: 5.0,
            gap: 3.5,
        };
    }
    line
}

fn build_preset(
    preset: CurvePreset,
    interpolation: CurveInterpolation,
    x_axis_mode: TermXAxisMode,
    dark: bool,
) -> (Vec<TermSeries>, TermStructureStyle) {
    let palette = if dark {
        TrendPalette::green_up_dark()
    } else {
        TrendPalette::green_up_light()
    };
    let base = if dark {
        TermStructureStyle::dark()
    } else {
        TermStructureStyle::light()
    }
    .with_trend_palette(palette)
    .with_interpolation(interpolation)
    .with_x_axis_mode(x_axis_mode);

    let (primary_hex, second_hex, third_hex, ref_hex) = if dark {
        (0x58a6ff, 0xe3b341, 0xf0883e, 0xa371f7)
    } else {
        (0x0969da, 0x9a6700, 0xbc4c00, 0x8250df)
    };

    match preset {
        CurvePreset::YieldCurve => {
            let tenors: &[(f64, &str, f64, f64, f64)] = &[
                (1.0 / 12.0, "1M", 4.34, 4.52, 5.38),
                (0.25, "3M", 4.31, 4.49, 5.41),
                (0.5, "6M", 4.24, 4.41, 5.34),
                (1.0, "1Y", 4.08, 4.24, 5.04),
                (2.0, "2Y", 3.92, 4.06, 4.62),
                (3.0, "3Y", 3.94, 4.01, 4.38),
                (5.0, "5Y", 4.04, 3.98, 4.18),
                (7.0, "7Y", 4.18, 4.05, 4.15),
                (10.0, "10Y", 4.34, 4.16, 4.12),
                (20.0, "20Y", 4.68, 4.48, 4.40),
                (30.0, "30Y", 4.60, 4.42, 4.30),
            ];
            let mk = |idx: usize| -> Vec<TermPoint> {
                tenors
                    .iter()
                    .map(|&(x, lbl, t, m, y)| {
                        let v = match idx {
                            0 => t,
                            1 => m,
                            _ => y,
                        };
                        TermPoint::new(x, lbl, v)
                    })
                    .collect()
            };
            let fmt: ValueFormatter = Arc::new(|v| format!("{v:.2}%"));
            let series = vec![
                TermSeries::new("today", "Today", mk(0), make_line(primary_hex, 2.2, false)),
                TermSeries::new("1m", "1M Ago", mk(1), make_line(second_hex, 1.6, true)),
                TermSeries::new("1y", "1Y Ago", mk(2), make_line(third_hex, 1.7, false)),
            ];
            let style = base
                .with_spread_fill(0, 2)
                .with_delta_unit("bps", 100.0)
                .with_value_formatter(Some(fmt));
            (series, style)
        }
        CurvePreset::Futures => {
            let contracts: &[(f64, &str, f64, f64, f64)] = &[
                (1.0, "M1", 68.40, 74.85, 71.10),
                (2.0, "M2", 68.95, 73.60, 71.45),
                (3.0, "M3", 69.55, 72.45, 71.60),
                (4.0, "M4", 70.10, 71.50, 71.55),
                (5.0, "M5", 70.62, 70.72, 71.35),
                (6.0, "M6", 71.08, 70.10, 71.05),
                (7.0, "M7", 71.46, 69.58, 70.70),
                (8.0, "M8", 71.78, 69.14, 70.35),
                (9.0, "M9", 72.02, 68.78, 70.05),
                (10.0, "M10", 72.22, 68.46, 69.80),
                (11.0, "M11", 72.38, 68.20, 69.60),
                (12.0, "M12", 72.52, 67.98, 69.44),
            ];
            let mk = |idx: usize| -> Vec<TermPoint> {
                contracts
                    .iter()
                    .map(|&(x, lbl, cur, prior, yr)| {
                        let v = match idx {
                            0 => cur,
                            1 => prior,
                            _ => yr,
                        };
                        TermPoint::new(x, lbl, v)
                    })
                    .collect()
            };
            let fmt: ValueFormatter = Arc::new(|v| format!("${v:.2}"));
            let series = vec![
                TermSeries::new(
                    "current",
                    "Current (Contango)",
                    mk(0),
                    make_line(primary_hex, 2.2, false),
                ),
                TermSeries::new(
                    "6m",
                    "6M Prior (Backw.)",
                    mk(1),
                    make_line(third_hex, 1.8, false),
                ),
                TermSeries::new("1y", "1Y Prior", mk(2), make_line(second_hex, 1.5, true)),
            ];
            let style = base
                .with_spread_fill(0, 1)
                .with_delta_unit("$/bbl", 1.0)
                .with_value_formatter(Some(fmt));
            (series, style)
        }
        CurvePreset::IvSmile => {
            let strikes: &[(f64, &str, f64, f64, f64)] = &[
                (5400.0, "5400", 29.8, 25.4, 23.6),
                (5500.0, "5500", 25.6, 22.9, 21.8),
                (5600.0, "5600", 21.9, 20.6, 20.2),
                (5700.0, "5700", 18.6, 18.6, 18.9),
                (5750.0, "5750", 17.2, 17.8, 18.4),
                (5800.0, "5800", 16.0, 17.1, 18.0),
                (5850.0, "5850", 15.1, 16.6, 17.7),
                (5900.0, "5900", 14.6, 16.4, 17.6),
                (6000.0, "6000", 14.8, 16.5, 17.7),
                (6100.0, "6100", 15.9, 17.0, 18.1),
                (6200.0, "6200", 17.4, 17.9, 18.8),
            ];
            let mk = |idx: usize| -> Vec<TermPoint> {
                strikes
                    .iter()
                    .map(|&(x, lbl, d30, d60, d90)| {
                        let v = match idx {
                            0 => d30,
                            1 => d60,
                            _ => d90,
                        };
                        TermPoint::new(x, lbl, v)
                    })
                    .collect()
            };
            let fmt: ValueFormatter = Arc::new(|v| format!("{v:.1}%"));
            let ref_line = make_line(ref_hex, 1.3, true);
            let band_stroke = make_line(if dark { 0x6e7681 } else { 0x8c959f }, 1.0, true);
            let band_fill_color =
                Color::from_rgb_hex(primary_hex).with_alpha(if dark { 34 } else { 28 });
            let mk_env = |delta: f64| -> Vec<TermPoint> {
                strikes
                    .iter()
                    .map(|&(x, lbl, d30, _, _)| TermPoint::new(x, lbl, (d30 + delta).max(5.0)))
                    .collect()
            };
            let series = vec![
                TermSeries::new("30d", "30D IV", mk(0), make_line(primary_hex, 2.2, false)),
                TermSeries::new("60d", "60D IV", mk(1), make_line(second_hex, 1.6, true)),
                TermSeries::new("90d", "90D IV", mk(2), make_line(third_hex, 1.7, false)),
                TermSeries::new("52w-lo", "52W Low", mk_env(-4.2), band_stroke).with_markers(false),
                TermSeries::new("52w-hi", "52W High", mk_env(5.6), band_stroke).with_markers(false),
            ];
            let style = base
                .with_band_fill(3, 4, band_fill_color, "52W IV Range")
                .with_spread_fill(0, 2)
                .with_reference_x(Some(TermReferenceX::new(5800.0, "ATM 5800", ref_line)))
                .with_delta_unit("vol pts", 1.0)
                .with_value_formatter(Some(fmt));
            (series, style)
        }
    }
}

#[derive(Clone, Copy)]
struct UiPalette {
    border: Hsla,
    active_border: Hsla,
    btn_bg: Hsla,
    active_bg: Hsla,
    text: Hsla,
    active_text: Hsla,
}

fn toolbar_button(
    id: &'static str,
    label: impl Into<SharedString>,
    active: bool,
    ui: UiPalette,
    handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .px(px(10.0))
        .py(px(4.0))
        .rounded(px(5.0))
        .border_1()
        .border_color(if active { ui.active_border } else { ui.border })
        .bg(if active { ui.active_bg } else { ui.btn_bg })
        .text_size(px(12.0))
        .text_color(if active { ui.active_text } else { ui.text })
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, handler)
        .child(label.into())
}

fn format_footer_summary(chart: &TermStructureChart) -> Vec<(String, Color)> {
    let style = chart.style();
    let Some(hover) = chart.hovered_slot() else {
        return vec![(
            "Hover the curve to compare tenors / strikes · Click legend chips to toggle series"
                .to_owned(),
            style.axis_text_color,
        )];
    };

    let mut parts: Vec<(String, Color)> = Vec::new();
    parts.push((format!("Slot: {}", hover.label), style.legend_text_color));

    let mut base_val: Option<f64> = None;
    for s in chart.series() {
        if !s.visible {
            continue;
        }
        let mut match_pt: Option<&TermPoint> = None;
        for p in &s.points {
            let p_tol = 1e-9 * p.x.abs().max(hover.x.abs()).max(1.0);
            if p.x.is_finite() && (p.x - hover.x).abs() <= p_tol {
                match_pt = match match_pt {
                    Some(prev) if p.x < prev.x => Some(prev),
                    _ => Some(p),
                };
            }
        }
        let Some(p) = match_pt.filter(|p| p.value.is_finite()) else {
            continue;
        };
        let formatted = style
            .value_formatter
            .as_ref()
            .map_or_else(|| format!("{:.2}", p.value), |fmt| fmt(p.value));
        if let Some(bv) = base_val {
            let delta = (p.value - bv) * style.delta_scale;
            let dec = if style.delta_scale >= 10.0 { 1 } else { 2 };
            let eps = 0.5 * 10.0_f64.powi(-(dec as i32));
            let d_norm = if delta.abs() < eps { 0.0 } else { delta };
            let sign = if d_norm > 0.0 { "+" } else { "" };
            parts.push((
                format!(
                    "{}: {formatted} ({sign}{d_norm:.dec$} {})",
                    s.name, style.delta_unit
                ),
                s.line.color,
            ));
        } else {
            base_val = Some(p.value);
            parts.push((format!("{}: {formatted}", s.name), s.line.color));
        }
    }
    parts
}

impl Render for TermStructureDemoView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (win_bg, chrome_bg, border, text, muted, btn_bg, accent, active_bg) = if self.dark {
            (
                c(Color::from_rgb_hex(0x0d1117)),
                c(Color::from_rgb_hex(0x131922)),
                c(Color::from_rgb_hex(0x232d3b)),
                c(Color::from_rgb_hex(0xe6edf3)),
                c(Color::from_rgb_hex(0x8b98ab)),
                c(Color::from_rgb_hex(0x18202c)),
                c(Color::from_rgb_hex(0x58a6ff)),
                c(Color::from_rgb_hex(0x1d2d44)),
            )
        } else {
            (
                c(Color::from_rgb_hex(0xf6f8fa)),
                c(Color::from_rgb_hex(0xffffff)),
                c(Color::from_rgb_hex(0xd8dee4)),
                c(Color::from_rgb_hex(0x1f2328)),
                c(Color::from_rgb_hex(0x656d76)),
                c(Color::from_rgb_hex(0xf3f6fa)),
                c(Color::from_rgb_hex(0x0969da)),
                c(Color::from_rgb_hex(0xe8f0fb)),
            )
        };
        let ui = UiPalette {
            border,
            active_border: accent,
            btn_bg,
            active_bg,
            text,
            active_text: accent,
        };

        let interp_label = match self.interpolation {
            CurveInterpolation::MonotoneCubic => "Interp: Monotone",
            CurveInterpolation::Linear | _ => "Interp: Linear",
        };
        let axis_label = match self.x_axis_mode {
            TermXAxisMode::Categorical => "Axis: Categorical",
            TermXAxisMode::Proportional | _ => "Axis: Proportional",
        };
        let theme_label = if self.dark { "Light" } else { "Dark" };
        let footer_items = format_footer_summary(self.chart.read(cx));

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(win_bg)
            .text_color(text)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px(px(16.0))
                    .py(px(10.0))
                    .bg(chrome_bg)
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(self.preset.title()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(self.preset.subtitle()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(toolbar_button(
                                "preset-yield",
                                "Yield Curve",
                                self.preset == CurvePreset::YieldCurve,
                                ui,
                                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                    this.select_preset(CurvePreset::YieldCurve, cx);
                                }),
                            ))
                            .child(toolbar_button(
                                "preset-futures",
                                "Futures",
                                self.preset == CurvePreset::Futures,
                                ui,
                                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                    this.select_preset(CurvePreset::Futures, cx);
                                }),
                            ))
                            .child(toolbar_button(
                                "preset-iv",
                                "IV Smile",
                                self.preset == CurvePreset::IvSmile,
                                ui,
                                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                    this.select_preset(CurvePreset::IvSmile, cx);
                                }),
                            ))
                            .child(div().w(px(6.0)))
                            .child(toolbar_button(
                                "toggle-interp",
                                interp_label,
                                self.interpolation == CurveInterpolation::MonotoneCubic,
                                ui,
                                cx.listener(Self::toggle_interp),
                            ))
                            .child(toolbar_button(
                                "toggle-axis",
                                axis_label,
                                self.x_axis_mode == TermXAxisMode::Proportional,
                                ui,
                                cx.listener(Self::toggle_axis),
                            ))
                            .child(toolbar_button(
                                "toggle-theme",
                                theme_label,
                                !self.dark,
                                ui,
                                cx.listener(Self::toggle_theme),
                            )),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .mx(px(16.0))
                    .my(px(12.0))
                    .rounded(px(6.0))
                    .overflow_hidden()
                    .border_1()
                    .border_color(border)
                    .child(self.chart.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(16.0))
                    .px(px(16.0))
                    .py(px(8.0))
                    .bg(chrome_bg)
                    .border_t_1()
                    .border_color(border)
                    .text_size(px(12.0))
                    .children(
                        footer_items
                            .into_iter()
                            .map(|(label, color)| div().text_color(c(color)).child(label)),
                    ),
            )
    }
}

fn main() {
    gpui_kit::application().run(|cx: &mut App| {
        gpui_kit::init(cx);
        cx.activate(true);

        let bounds = Bounds::centered(None, size(px(1160.0), px(680.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart-charts · term_structure".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| {
            cx.new(TermStructureDemoView::new)
        })
        .detach_and_log_err(cx);
    });
}

//! Quantitative backtest equity curve showcase featuring cumulative returns,
//! benchmark comparison, excess alpha, linked underwater drawdown, interactive
//! legend toggling, crosshair tooltip, and drag-to-measure range selection.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-charts --features equity --example equity_curve`

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::{Color, LinePattern, LineStyle, TrendPalette};
use gpui_klinechart_charts::equity::{
    EquityCurveChart, EquityCurveStyle, EquityFillMode, EquityPoint, EquitySeries,
    cumulative_returns_from_nav, excess_returns,
};

const DAY_MS: i64 = 86_400_000;
const START_TS: i64 = 1_696_118_400_000; // 2023-10-01 00:00:00 UTC

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TimeRange {
    Months3,
    Year1,
    All,
}

impl TimeRange {
    fn slice_len(self, total: usize) -> usize {
        match self {
            Self::Months3 => 63.min(total),
            Self::Year1 => 252.min(total),
            Self::All => total,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Months3 => "3M",
            Self::Year1 => "1Y",
            Self::All => "All",
        }
    }
}

struct EquityDemoView {
    full_strategy_nav: Vec<EquityPoint>,
    full_benchmark_nav: Vec<EquityPoint>,
    chart: Entity<EquityCurveChart>,
    range: TimeRange,
    fill_mode: EquityFillMode,
    show_drawdown: bool,
    red_up: bool,
    dark: bool,
}

impl EquityDemoView {
    fn new(cx: &mut Context<Self>) -> Self {
        let (full_strategy_nav, full_benchmark_nav) = build_synthetic_nav_history();
        let style = EquityCurveStyle::dark();
        let series = slice_and_build_series(
            &full_strategy_nav,
            &full_benchmark_nav,
            TimeRange::All,
            &style,
        );
        let chart = cx.new(|cx| EquityCurveChart::new(series, style, cx));
        // Re-render KPI strip when drag selection updates inside the chart entity.
        cx.observe(&chart, |_this, _chart, cx| cx.notify()).detach();

        Self {
            full_strategy_nav,
            full_benchmark_nav,
            chart,
            range: TimeRange::All,
            fill_mode: EquityFillMode::ZeroBaseline,
            show_drawdown: true,
            red_up: false,
            dark: true,
        }
    }

    fn current_style(&self) -> EquityCurveStyle {
        let palette = match (self.dark, self.red_up) {
            (true, false) => TrendPalette::green_up_dark(),
            (true, true) => TrendPalette::red_up_dark(),
            (false, false) => TrendPalette::green_up_light(),
            (false, true) => TrendPalette::red_up_light(),
        };
        let base = if self.dark {
            EquityCurveStyle::dark()
        } else {
            EquityCurveStyle::light()
        };
        base.with_trend_palette(palette)
            .with_fill_mode(self.fill_mode)
            .with_show_drawdown(self.show_drawdown)
    }

    fn sync_chart(&mut self, rebuild_series: bool, cx: &mut Context<Self>) {
        let style = self.current_style();
        let next_series = if rebuild_series {
            Some(slice_and_build_series(
                &self.full_strategy_nav,
                &self.full_benchmark_nav,
                self.range,
                &style,
            ))
        } else {
            None
        };
        let (primary_line, bench_line, alpha_line) = series_lines(&style);
        self.chart.update(cx, |chart, cx| {
            let _ = chart.try_set_style(style.clone(), cx);
            if let Some(series) = next_series {
                chart.set_series(series, cx);
            } else {
                chart.set_series_line("strategy", primary_line, cx);
                chart.set_series_line("spy", bench_line, cx);
                chart.set_series_line("excess", alpha_line, cx);
            }
        });
        cx.notify();
    }

    fn set_range(&mut self, range: TimeRange, cx: &mut Context<Self>) {
        if self.range != range {
            self.range = range;
            self.sync_chart(true, cx);
        }
    }

    fn toggle_fill(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.fill_mode = match self.fill_mode {
            EquityFillMode::ZeroBaseline => EquityFillMode::Area,
            EquityFillMode::Area => EquityFillMode::None,
            _ => EquityFillMode::ZeroBaseline,
        };
        self.sync_chart(false, cx);
    }

    fn toggle_drawdown(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.show_drawdown = !self.show_drawdown;
        self.sync_chart(false, cx);
    }

    fn toggle_trend(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.red_up = !self.red_up;
        self.sync_chart(false, cx);
    }

    fn toggle_theme(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        self.sync_chart(false, cx);
    }
}

fn c(color: Color) -> Hsla {
    rgba(color.to_rgba_u32()).into()
}

fn format_pct(v: f64, signed: bool) -> String {
    if !v.is_finite() {
        return "—".to_owned();
    }
    let pct = v * 100.0;
    if signed && pct > 0.0 {
        format!("+{pct:.2}%")
    } else {
        format!("{pct:.2}%")
    }
}

fn series_lines(style: &EquityCurveStyle) -> (LineStyle, LineStyle, LineStyle) {
    let mut primary_line = LineStyle::default();
    primary_line.color = style.palette.up;
    primary_line.width = 1.9;

    let mut bench_line = LineStyle::default();
    bench_line.color = if style.background.r() < 128 {
        Color::from_rgb_hex(0x58a6ff)
    } else {
        Color::from_rgb_hex(0x0969da)
    };
    bench_line.width = 1.35;

    let mut alpha_line = LineStyle::default();
    alpha_line.color = if style.background.r() < 128 {
        Color::from_rgb_hex(0xe3b341)
    } else {
        Color::from_rgb_hex(0x9a6700)
    };
    alpha_line.width = 1.25;
    alpha_line.pattern = LinePattern::Dashed {
        dash: 4.0,
        gap: 3.0,
    };
    (primary_line, bench_line, alpha_line)
}

fn slice_and_build_series(
    strat_nav: &[EquityPoint],
    bench_nav: &[EquityPoint],
    range: TimeRange,
    style: &EquityCurveStyle,
) -> Vec<EquitySeries> {
    let n = range.slice_len(strat_nav.len().min(bench_nav.len()));
    let strat_slice = &strat_nav[strat_nav.len() - n..];
    let bench_slice = &bench_nav[bench_nav.len() - n..];

    let strat_ret = cumulative_returns_from_nav(strat_slice);
    let bench_ret = cumulative_returns_from_nav(bench_slice);
    let alpha_ret = excess_returns(&strat_ret, &bench_ret);

    let (primary_line, bench_line, alpha_line) = series_lines(style);

    vec![
        EquitySeries::primary("strategy", "Quant Alpha", strat_ret).with_line(primary_line),
        EquitySeries::benchmark("spy", "SPY", bench_ret).with_line(bench_line),
        EquitySeries::excess("excess", "Excess", alpha_ret).with_line(alpha_line),
    ]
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

fn kpi_card(
    label: &'static str,
    value: String,
    value_color: Hsla,
    detail: Option<String>,
    card_bg: Hsla,
    border: Hsla,
    muted: Hsla,
) -> impl IntoElement {
    let mut card = div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .px(px(12.0))
        .py(px(8.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(border)
        .bg(card_bg)
        .min_w(px(150.0))
        .child(div().text_size(px(11.0)).text_color(muted).child(label))
        .child(
            div()
                .text_size(px(16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(value_color)
                .child(value),
        );
    if let Some(sub) = detail {
        card = card.child(div().text_size(px(10.5)).text_color(muted).child(sub));
    }
    card
}

impl Render for EquityDemoView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.current_style();
        let palette = style.palette;
        let (win_bg, header_bg, card_bg, border, text, muted, btn_bg, accent) = if self.dark {
            (
                c(Color::from_rgb_hex(0x0d1117)),
                c(Color::from_rgb_hex(0x131922)),
                c(Color::from_rgb_hex(0x101620)),
                c(Color::from_rgb_hex(0x232d3b)),
                c(Color::from_rgb_hex(0xe6edf3)),
                c(Color::from_rgb_hex(0x8b98ab)),
                c(Color::from_rgb_hex(0x18202c)),
                c(Color::from_rgb_hex(0x58a6ff)),
            )
        } else {
            (
                c(Color::from_rgb_hex(0xf6f8fa)),
                c(Color::from_rgb_hex(0xffffff)),
                c(Color::from_rgb_hex(0xffffff)),
                c(Color::from_rgb_hex(0xd8dee4)),
                c(Color::from_rgb_hex(0x1f2328)),
                c(Color::from_rgb_hex(0x656d76)),
                c(Color::from_rgb_hex(0xf3f6fa)),
                c(Color::from_rgb_hex(0x0969da)),
            )
        };

        let chart_read = self.chart.read(cx);
        let strat_last = chart_read
            .series()
            .first()
            .and_then(|s| s.points.last())
            .map_or(0.0, |p| p.value);
        let bench_last = chart_read
            .series()
            .get(1)
            .and_then(|s| s.points.last())
            .map_or(0.0, |p| p.value);
        let excess_last = strat_last - bench_last;
        let dd_sum = chart_read.drawdown_summary().copied();
        let selected = chart_read.selected_metrics().copied();

        let (dd_val, dd_detail) = match dd_sum {
            Some(s) => {
                let status = if s.recovery_index.is_some() {
                    "Recovered"
                } else {
                    "Open"
                };
                (
                    format_pct(s.max_drawdown, false),
                    Some(format!(
                        "Peak #{} → #{} ({status})",
                        s.peak_index, s.trough_index
                    )),
                )
            }
            None => ("0.00%".to_owned(), None),
        };
        let (sel_val, sel_color, sel_detail) = match selected {
            Some(m) => {
                let ex_txt = m
                    .excess_return
                    .map(|e| format!("Excess {}", format_pct(e, true)))
                    .unwrap_or_else(|| format!("{} sessions", m.point_count));
                (
                    format_pct(m.period_return, true),
                    c(palette.for_change(m.period_return)),
                    Some(format!(
                        "{ex_txt} · DD {}",
                        format_pct(m.max_drawdown, false)
                    )),
                )
            }
            None => (
                "Drag to measure".to_owned(),
                muted,
                Some("Click plot to clear".to_owned()),
            ),
        };

        let fill_label = match self.fill_mode {
            EquityFillMode::ZeroBaseline => "Fill: Zero Split",
            EquityFillMode::Area => "Fill: Area",
            _ => "Fill: Line Only",
        };
        let dd_btn_label = if self.show_drawdown {
            "Drawdown: On"
        } else {
            "Drawdown: Off"
        };
        let trend_label = if self.red_up { "Red Up" } else { "Green Up" };
        let theme_label = if self.dark { "Light" } else { "Dark" };

        let active_bg = c(Color::from_rgb_hex(if self.dark {
            0x1d2d44
        } else {
            0xe8f0fb
        }));
        let ui = UiPalette {
            border,
            active_border: accent,
            btn_bg,
            active_bg,
            text,
            active_text: accent,
        };
        let n_days = self.range.slice_len(self.full_strategy_nav.len());

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(win_bg)
            .text_color(text)
            .child(
                // Header & toolbar
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px(px(16.0))
                    .py(px(10.0))
                    .bg(header_bg)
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
                                    .child("Quant Alpha Backtest — Equity Curve & Drawdown"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(format!(
                                        "{n_days} trading days · Click legend chips to toggle · Drag chart to measure period"
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(toolbar_button(
                                "range-3m",
                                TimeRange::Months3.label(),
                                self.range == TimeRange::Months3,
                                ui,
                                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                    this.set_range(TimeRange::Months3, cx);
                                }),
                            ))
                            .child(toolbar_button(
                                "range-1y",
                                TimeRange::Year1.label(),
                                self.range == TimeRange::Year1,
                                ui,
                                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                    this.set_range(TimeRange::Year1, cx);
                                }),
                            ))
                            .child(toolbar_button(
                                "range-all",
                                TimeRange::All.label(),
                                self.range == TimeRange::All,
                                ui,
                                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                    this.set_range(TimeRange::All, cx);
                                }),
                            ))
                            .child(div().w(px(6.0)))
                            .child(toolbar_button(
                                "toggle-fill",
                                fill_label,
                                false,
                                ui,
                                cx.listener(Self::toggle_fill),
                            ))
                            .child(toolbar_button(
                                "toggle-drawdown",
                                dd_btn_label,
                                self.show_drawdown,
                                ui,
                                cx.listener(Self::toggle_drawdown),
                            ))
                            .child(toolbar_button(
                                "toggle-trend",
                                trend_label,
                                false,
                                ui,
                                cx.listener(Self::toggle_trend),
                            ))
                            .child(toolbar_button(
                                "toggle-theme",
                                theme_label,
                                false,
                                ui,
                                cx.listener(Self::toggle_theme),
                            )),
                    ),
            )
            .child(
                // KPI summary strip
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(16.0))
                    .py(px(10.0))
                    .child(kpi_card(
                        "Total Return",
                        format_pct(strat_last, true),
                        c(palette.for_change(strat_last)),
                        Some(format!("SPY {}", format_pct(bench_last, true))),
                        card_bg,
                        border,
                        muted,
                    ))
                    .child(kpi_card(
                        "Excess vs SPY",
                        format_pct(excess_last, true),
                        c(palette.for_change(excess_last)),
                        Some("Cumulative active spread".to_owned()),
                        card_bg,
                        border,
                        muted,
                    ))
                    .child(kpi_card(
                        "Max Drawdown",
                        dd_val,
                        c(palette.down),
                        dd_detail,
                        card_bg,
                        border,
                        muted,
                    ))
                    .child(kpi_card(
                        "Selected Range",
                        sel_val,
                        sel_color,
                        sel_detail,
                        card_bg,
                        border,
                        muted,
                    )),
            )
            .child(
                // Main interactive dual-pane equity chart
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .mx(px(16.0))
                    .mb(px(14.0))
                    .rounded(px(6.0))
                    .overflow_hidden()
                    .border_1()
                    .border_color(border)
                    .child(self.chart.clone()),
            )
    }
}

/// Generates 560 trading days (~2.2 years) of synthetic NAV history with a
/// brief early dip below 0%, strong trend, realistic ~14% drawdown, and recovery.
fn build_synthetic_nav_history() -> (Vec<EquityPoint>, Vec<EquityPoint>) {
    let mut strat_nav = Vec::with_capacity(560);
    let mut bench_nav = Vec::with_capacity(560);

    let mut ts = START_TS;
    let mut s_eq = 1_000_000.0_f64;
    let mut b_eq = 1_000_000.0_f64;
    let mut rng_state = 0x51a7_beef_cafe_1234_u64;

    for i in 0..560_usize {
        if i > 0 {
            ts += DAY_MS;
            // Skip weekends.
            let weekday = (ts / DAY_MS + 4).rem_euclid(7);
            if weekday == 6 {
                ts += 2 * DAY_MS;
            } else if weekday == 0 {
                ts += DAY_MS;
            }
        }

        let r1 = next_signed(&mut rng_state);
        let r2 = next_signed(&mut rng_state);

        // Regime-based daily returns producing an initial wobble, ~14.2% drawdown around day 260-325, then recovery.
        let s_drift = if i < 28 {
            -0.0014
        } else if (245..295).contains(&i) {
            -0.0031
        } else if (295..380).contains(&i) {
            0.0024
        } else {
            0.00095
        };
        let b_drift = if i < 28 {
            -0.0008
        } else if (245..295).contains(&i) {
            -0.0018
        } else {
            0.00055
        };

        let s_ret = s_drift + r1 * 0.0075;
        let b_ret = b_drift + r1 * 0.0042 + r2 * 0.0035;
        s_eq *= 1.0 + s_ret;
        b_eq *= 1.0 + b_ret;

        strat_nav.push(EquityPoint::new(ts, s_eq));
        bench_nav.push(EquityPoint::new(ts, b_eq));
    }

    (strat_nav, bench_nav)
}

fn next_signed(state: &mut u64) -> f64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    let unit = ((*state >> 33) as f64) / ((1_u64 << 31) as f64);
    unit * 2.0 - 1.0
}

fn main() {
    gpui_kit::application().run(|cx: &mut App| {
        gpui_kit::init(cx);
        cx.activate(true);

        let bounds = Bounds::centered(None, size(px(1160.0), px(700.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart-charts · equity_curve".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(EquityDemoView::new))
            .detach_and_log_err(cx);
    });
}

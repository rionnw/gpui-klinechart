//! Multi-leg option payoff analyzer showcasing Iron Condor, Bull Call Spread,
//! Long Straddle, Covered Call, and Custom 3-Leg strategies with DTE/IV sliders,
//! custom host-injected valuation curves, TrendPalette & theme switching,
//! cursor-anchored wheel zoom, drag pan, double-click reset, and hover Greeks.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-charts --features payoff --example option_payoff`

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::{Color, LinePattern, LineStyle, TrendPalette};
use gpui_klinechart_charts::payoff::{
    OptionPayoffChart, OptionPayoffStyle, PayoffCurve, PayoffEvalParams, PayoffLeg,
    PayoffPlotMetric, PayoffReferenceLine, bsm_price_and_greeks, bull_call_spread,
    compute_payoff_summary, covered_call, default_price_range, evaluate_payoff_scenarios,
    iron_condor, long_straddle,
};

const SPOT: f64 = 100.0;
const BASE_DTE: f64 = 30.0;
const BASE_IV: f64 = 0.28;
const MULTIPLIER: f64 = 100.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StrategyPreset {
    IronCondor,
    BullCallSpread,
    LongStraddle,
    CoveredCall,
    Custom3Leg,
}

impl StrategyPreset {
    const ALL: [Self; 5] = [
        Self::IronCondor,
        Self::BullCallSpread,
        Self::LongStraddle,
        Self::CoveredCall,
        Self::Custom3Leg,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::IronCondor => "Iron Condor",
            Self::BullCallSpread => "Bull Call Spread",
            Self::LongStraddle => "Long Straddle",
            Self::CoveredCall => "Covered Call",
            Self::Custom3Leg => "Custom 3-Leg",
        }
    }

    fn legs(self) -> Vec<PayoffLeg> {
        match self {
            Self::IronCondor => {
                iron_condor(85.0, 0.55, 92.0, 1.85, 108.0, 1.75, 115.0, 0.50, MULTIPLIER)
            }
            Self::BullCallSpread => bull_call_spread(95.0, 7.60, 108.0, 1.90, MULTIPLIER),
            Self::LongStraddle => long_straddle(100.0, 4.10, 3.80, MULTIPLIER),
            Self::CoveredCall => covered_call(SPOT, 108.0, 2.05, MULTIPLIER),
            // Jade-lizard inspired 3-leg: short 95 put + short 107 call + long 113 call.
            Self::Custom3Leg => vec![
                PayoffLeg::put(95.0, 2.40, -1.0, MULTIPLIER).with_iv(0.32),
                PayoffLeg::call(107.0, 2.15, -1.0, MULTIPLIER).with_iv(0.25),
                PayoffLeg::call(113.0, 0.75, 1.0, MULTIPLIER).with_iv(0.24),
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DteStage {
    T0,
    Mid,
    Expiry,
}

impl DteStage {
    fn elapsed_days(self) -> f64 {
        match self {
            Self::T0 => 0.0,
            Self::Mid => BASE_DTE * 0.5,
            Self::Expiry => BASE_DTE,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::T0 => "T+0",
            Self::Mid => "T+50%",
            Self::Expiry => "Expiry",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IvShift {
    Down10,
    Base,
    Up10,
}

impl IvShift {
    fn shock(self) -> f64 {
        match self {
            Self::Down10 => -0.10,
            Self::Base => 0.0,
            Self::Up10 => 0.10,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Down10 => "IV -10%",
            Self::Base => "IV Base",
            Self::Up10 => "IV +10%",
        }
    }
}

const METRIC_TABS: [(PayoffPlotMetric, &str, &str); 6] = [
    (PayoffPlotMetric::Pnl, "metric-pnl", "P&L"),
    (PayoffPlotMetric::Delta, "metric-delta", "Δ Delta"),
    (PayoffPlotMetric::Gamma, "metric-gamma", "Γ Gamma"),
    (PayoffPlotMetric::Vega, "metric-vega", "ν Vega"),
    (PayoffPlotMetric::Theta, "metric-theta", "Θ Theta"),
    (PayoffPlotMetric::Rho, "metric-rho", "ρ Rho"),
];

const SCENARIO_SHOCKS: [f64; 5] = [-0.10, -0.05, 0.0, 0.05, 0.10];

struct PayoffDemoView {
    chart: Entity<OptionPayoffChart>,
    preset: StrategyPreset,
    metric: PayoffPlotMetric,
    dte: DteStage,
    iv: IvShift,
    show_custom_curve: bool,
    red_up: bool,
    dark: bool,
}

impl PayoffDemoView {
    fn new(cx: &mut Context<Self>) -> Self {
        let preset = StrategyPreset::IronCondor;
        let metric = PayoffPlotMetric::Pnl;
        let dte = DteStage::T0;
        let iv = IvShift::Base;
        let legs = preset.legs();
        let params = build_params(dte, iv);
        let style = build_style(true, false, metric);
        let refs = build_reference_lines(true);
        let chart = cx.new(|cx| {
            let mut chart = OptionPayoffChart::new(legs, params, style, cx);
            chart.set_reference_lines(refs, cx);
            chart
        });

        Self {
            chart,
            preset,
            metric,
            dte,
            iv,
            show_custom_curve: false,
            red_up: false,
            dark: true,
        }
    }

    fn sync_chart(&mut self, rebuild_legs: bool, cx: &mut Context<Self>) {
        let legs = self.preset.legs();
        let params = build_params(self.dte, self.iv);
        let style = build_style(self.dark, self.red_up, self.metric);
        let refs = build_reference_lines(self.dark);
        let custom = if self.show_custom_curve {
            vec![build_vol_smile_curve(&legs, &params, self.dark)]
        } else {
            Vec::new()
        };
        self.chart.update(cx, |chart, cx| {
            let _ = chart.try_set_style(style, cx);
            if rebuild_legs {
                chart.set_legs(legs, cx);
            }
            let _ = chart.try_set_eval_params(params, cx);
            chart.set_custom_curves(custom, cx);
            chart.set_reference_lines(refs, cx);
        });
        cx.notify();
    }
}

fn build_params(dte: DteStage, iv: IvShift) -> PayoffEvalParams {
    PayoffEvalParams::new(SPOT)
        .with_risk_free_rate(0.045)
        .with_dividend_yield(0.012)
        .with_default_iv(BASE_IV)
        .with_iv_shock(iv.shock())
        .with_default_days_to_expiry(BASE_DTE)
        .with_eval_days_elapsed(dte.elapsed_days())
        .with_fee_offset(-5.20)
        .with_sample_count(180)
}

fn build_style(dark: bool, red_up: bool, metric: PayoffPlotMetric) -> OptionPayoffStyle {
    let palette = match (dark, red_up) {
        (true, false) => TrendPalette::green_up_dark(),
        (true, true) => TrendPalette::red_up_dark(),
        (false, false) => TrendPalette::green_up_light(),
        (false, true) => TrendPalette::red_up_light(),
    };
    let base = if dark {
        OptionPayoffStyle::dark()
    } else {
        OptionPayoffStyle::light()
    };
    base.with_trend_palette(palette).with_plot_metric(metric)
}

fn build_reference_lines(dark: bool) -> Vec<PayoffReferenceLine> {
    let mut line = LineStyle::default();
    line.color = Color::from_rgb_hex(if dark { 0x8b949e } else { 0x57606a });
    line.width = 1.0;
    line.pattern = LinePattern::Dashed {
        dash: 2.0,
        gap: 3.0,
    };
    vec![PayoffReferenceLine::new(105.0, "Target 105", line)]
}

/// Simulates a host-injected valuation curve with negative equity skew (higher IV on
/// downside strikes, slightly lower IV on upside strikes).
fn build_vol_smile_curve(legs: &[PayoffLeg], params: &PayoffEvalParams, dark: bool) -> PayoffCurve {
    let summary = compute_payoff_summary(legs, params).expect("valid preset");
    let (base_min, base_max) = default_price_range(legs, params, &summary);
    let span = (base_max - base_min).max(1.0);
    let x_min = (base_min - span * 0.5).max(0.0);
    let x_max = base_max + span * 0.5;
    let n = 120usize;
    let rem_t = (params.default_days_to_expiry - params.eval_days_elapsed).max(0.0) / 365.0;
    let mut points = Vec::with_capacity(n);

    for i in 0..n {
        let x = x_min + (x_max - x_min) * (i as f64 / (n - 1) as f64);
        let mut pnl = params.fee_offset;
        for leg in legs {
            match *leg {
                PayoffLeg::Option {
                    right,
                    strike,
                    premium,
                    quantity,
                    multiplier,
                    iv,
                    ..
                } => {
                    let moneyness = (strike / x.max(1.0)).ln();
                    let skew = (moneyness * 0.42).clamp(-0.08, 0.16);
                    let leg_iv =
                        (iv.unwrap_or(params.default_iv) + params.iv_shock + skew).max(0.05);
                    let (theo, _) = bsm_price_and_greeks(
                        right,
                        x,
                        strike,
                        rem_t,
                        params.risk_free_rate,
                        params.dividend_yield,
                        leg_iv,
                    );
                    pnl += (theo - premium) * quantity * multiplier;
                }
                PayoffLeg::Underlying {
                    entry_price,
                    quantity,
                    multiplier,
                } => {
                    pnl += (x - entry_price) * quantity * multiplier;
                }
                _ => {}
            }
        }
        points.push((x, pnl));
    }

    let mut line = LineStyle::default();
    line.color = Color::from_rgb_hex(if dark { 0xc084fc } else { 0x8250df });
    line.width = 1.6;
    line.pattern = LinePattern::Dashed {
        dash: 5.0,
        gap: 3.0,
    };
    PayoffCurve::new("Vol Smile Model", points, line)
}

fn c(color: Color) -> Hsla {
    rgba(color.to_rgba_u32()).into()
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
        .px(px(9.0))
        .py(px(4.0))
        .rounded(px(5.0))
        .border_1()
        .border_color(if active { ui.active_border } else { ui.border })
        .bg(if active { ui.active_bg } else { ui.btn_bg })
        .text_size(px(11.5))
        .text_color(if active { ui.active_text } else { ui.text })
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, handler)
        .child(label.into())
}

impl Render for PayoffDemoView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (win_bg, header_bg, border, text, muted, btn_bg, active_bg, accent) = if self.dark {
            (
                c(Color::from_rgb_hex(0x0d1117)),
                c(Color::from_rgb_hex(0x131922)),
                c(Color::from_rgb_hex(0x232d3b)),
                c(Color::from_rgb_hex(0xe6edf3)),
                c(Color::from_rgb_hex(0x8b98ab)),
                c(Color::from_rgb_hex(0x18202c)),
                c(Color::from_rgb_hex(0x1d2d44)),
                c(Color::from_rgb_hex(0x58a6ff)),
            )
        } else {
            (
                c(Color::from_rgb_hex(0xf6f8fa)),
                c(Color::from_rgb_hex(0xffffff)),
                c(Color::from_rgb_hex(0xd8dee4)),
                c(Color::from_rgb_hex(0x1f2328)),
                c(Color::from_rgb_hex(0x656d76)),
                c(Color::from_rgb_hex(0xf3f6fa)),
                c(Color::from_rgb_hex(0xe8f0fb)),
                c(Color::from_rgb_hex(0x0969da)),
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

        let mut preset_row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(5.0));
        for p in StrategyPreset::ALL {
            let id = match p {
                StrategyPreset::IronCondor => "preset-iron-condor",
                StrategyPreset::BullCallSpread => "preset-bull-call",
                StrategyPreset::LongStraddle => "preset-long-straddle",
                StrategyPreset::CoveredCall => "preset-covered-call",
                StrategyPreset::Custom3Leg => "preset-custom-3leg",
            };
            preset_row = preset_row.child(toolbar_button(
                id,
                p.label(),
                self.preset == p,
                ui,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    if this.preset != p {
                        this.preset = p;
                        this.sync_chart(true, cx);
                    }
                }),
            ));
        }

        let trend_label = if self.red_up { "Red Up" } else { "Green Up" };
        let theme_label = if self.dark { "Light" } else { "Dark" };

        let mut metric_row = div().flex().flex_row().items_center().gap(px(4.0));
        for (metric, id, label) in METRIC_TABS {
            metric_row = metric_row.child(toolbar_button(
                id,
                label,
                self.metric == metric,
                ui,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    if this.metric != metric {
                        this.metric = metric;
                        this.chart.update(cx, |c, cx| c.set_plot_metric(metric, cx));
                        cx.notify();
                    }
                }),
            ));
        }

        let scenario_legs = self.preset.legs();
        let scenario_params = build_params(self.dte, self.iv);
        let scenarios =
            evaluate_payoff_scenarios(&scenario_legs, &scenario_params, &SCENARIO_SHOCKS)
                .unwrap_or_default();
        let palette = match (self.dark, self.red_up) {
            (true, false) => TrendPalette::green_up_dark(),
            (true, true) => TrendPalette::red_up_dark(),
            (false, false) => TrendPalette::green_up_light(),
            (false, true) => TrendPalette::red_up_light(),
        };
        let mut scenario_strip = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .px(px(16.0))
            .py(px(6.0))
            .bg(header_bg)
            .border_t_1()
            .border_color(border)
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(muted)
                    .child("Scenario Stress (Spot Shock → Theo P&L / Δ / ρ):"),
            );
        let mut cells = div().flex().flex_row().items_center().gap(px(12.0));
        for pt in scenarios {
            let pnl_col = c(palette.for_values(pt.theoretical_pnl, 0.0));
            cells = cells.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .text_size(px(11.0))
                    .child(
                        div()
                            .text_color(muted)
                            .child(format!("{:+.0}%:", pt.spot_shock_pct * 100.0)),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pnl_col)
                            .child(format!("{:+.0}", pt.theoretical_pnl)),
                    )
                    .child(
                        div()
                            .text_color(muted)
                            .child(format!("(Δ{:+.1} ρ{:+.1})", pt.greeks.delta, pt.greeks.rho)),
                    ),
            );
        }
        scenario_strip = scenario_strip.child(cells);

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(win_bg)
            .text_color(text)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .px(px(16.0))
                    .py(px(10.0))
                    .bg(header_bg)
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(15.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("Option Payoff Analyzer"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(muted)
                                            .child("Spot $100 · Scroll to zoom · Drag to pan · Double-click to reset · Click legend to toggle"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(toolbar_button(
                                        "toggle-custom-curve",
                                        "Custom Curve",
                                        self.show_custom_curve,
                                        ui,
                                        cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                            this.show_custom_curve = !this.show_custom_curve;
                                            this.sync_chart(false, cx);
                                        }),
                                    ))
                                    .child(toolbar_button(
                                        "toggle-trend",
                                        trend_label,
                                        false,
                                        ui,
                                        cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                            this.red_up = !this.red_up;
                                            this.sync_chart(false, cx);
                                        }),
                                    ))
                                    .child(toolbar_button(
                                        "toggle-theme",
                                        theme_label,
                                        false,
                                        ui,
                                        cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                            this.dark = !this.dark;
                                            this.sync_chart(false, cx);
                                        }),
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(preset_row)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(toolbar_button(
                                        "dte-t0",
                                        DteStage::T0.label(),
                                        self.dte == DteStage::T0,
                                        ui,
                                        cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                            this.dte = DteStage::T0;
                                            this.sync_chart(false, cx);
                                        }),
                                    ))
                                    .child(toolbar_button(
                                        "dte-mid",
                                        DteStage::Mid.label(),
                                        self.dte == DteStage::Mid,
                                        ui,
                                        cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                            this.dte = DteStage::Mid;
                                            this.sync_chart(false, cx);
                                        }),
                                    ))
                                    .child(toolbar_button(
                                        "dte-exp",
                                        DteStage::Expiry.label(),
                                        self.dte == DteStage::Expiry,
                                        ui,
                                        cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                            this.dte = DteStage::Expiry;
                                            this.sync_chart(false, cx);
                                        }),
                                    ))
                                    .child(div().w(px(6.0)))
                                    .child(toolbar_button(
                                        "iv-down",
                                        IvShift::Down10.label(),
                                        self.iv == IvShift::Down10,
                                        ui,
                                        cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                            this.iv = IvShift::Down10;
                                            this.sync_chart(false, cx);
                                        }),
                                    ))
                                    .child(toolbar_button(
                                        "iv-base",
                                        IvShift::Base.label(),
                                        self.iv == IvShift::Base,
                                        ui,
                                        cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                            this.iv = IvShift::Base;
                                            this.sync_chart(false, cx);
                                        }),
                                    ))
                                    .child(toolbar_button(
                                        "iv-up",
                                        IvShift::Up10.label(),
                                        self.iv == IvShift::Up10,
                                        ui,
                                        cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                            this.iv = IvShift::Up10;
                                            this.sync_chart(false, cx);
                                        }),
                                    )),
                            ),
                    )
                    .child(metric_row),
            )
            .child(
                div()
                    .id("payoff-chart-host")
                    .test_support()
                    .flex_1()
                    .min_h(px(0.0))
                    .mx(px(16.0))
                    .my(px(10.0))
                    .rounded(px(6.0))
                    .overflow_hidden()
                    .border_1()
                    .border_color(border)
                    .child(self.chart.clone()),
            )
            .child(scenario_strip)
    }
}

fn main() {
    gpui_kit::application().run(|cx: &mut App| {
        gpui_kit::init(cx);
        cx.activate(true);

        let bounds = Bounds::centered(None, size(px(1160.0), px(700.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart-charts · option_payoff".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(PayoffDemoView::new))
            .detach_and_log_err(cx);
    });
}

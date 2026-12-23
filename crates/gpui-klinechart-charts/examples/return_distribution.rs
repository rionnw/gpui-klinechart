//! Return distribution histogram workbench with Normal PDF, KDE, and VaR/CVaR.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-charts --features distribution --example return_distribution`

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::{Color, TrendPalette};
use gpui_klinechart_charts::distribution::{
    DistributionOverlayMode, ReturnDistributionChart, ReturnDistributionStyle,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DistributionPreset {
    FatTailEquity,
    TrendFollowing,
    ShortVol,
}

impl DistributionPreset {
    fn title(self) -> &'static str {
        match self {
            Self::FatTailEquity => "Fat-Tail Equity Strategy — Daily Returns",
            Self::TrendFollowing => "Trend-Following CTA — Positive Skew Profile",
            Self::ShortVol => "Short-Vol Carry — Negative Skew & Left-Tail Risk",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Self::FatTailEquity => {
                "600 simulated sessions · Regime mixture produces leptokurtic tails vs Normal fit"
            }
            Self::TrendFollowing => {
                "600 simulated sessions · Frequent small stops offset by right-tail breakout trends"
            }
            Self::ShortVol => {
                "600 simulated sessions · High win rate harvesting carry with sharp left-tail drawdowns"
            }
        }
    }
}

/// Deterministic SplitMix64 PRNG so rendered screenshots remain reproducible.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn uniform(&mut self) -> f64 {
        // Strictly inside (0.0, 1.0) so ln() never hits -inf.
        let v = (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64);
        v.clamp(1e-12, 1.0 - 1e-12)
    }

    fn normal(&mut self) -> f64 {
        let u1 = self.uniform();
        let u2 = self.uniform();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }
}

fn generate_returns(preset: DistributionPreset) -> Vec<f64> {
    let n = 600;
    let mut out = Vec::with_capacity(n);
    match preset {
        DistributionPreset::FatTailEquity => {
            let mut rng = Rng(0x2026_0001_f471_a11e);
            for _ in 0..n {
                let p = rng.uniform();
                let r = if p < 0.06 {
                    // Occasional crisis / crash shocks.
                    -0.012 + rng.normal() * 0.026
                } else if p < 0.11 {
                    // Relief rallies / earnings gap-ups.
                    0.015 + rng.normal() * 0.020
                } else {
                    0.0006 + rng.normal() * 0.0095
                };
                out.push(r);
            }
        }
        DistributionPreset::TrendFollowing => {
            let mut rng = Rng(0x2026_0002_72e9_d001);
            for _ in 0..n {
                let p = rng.uniform();
                let r = if p < 0.58 {
                    // Tight stopped-out chops.
                    -0.0055 + rng.normal() * 0.0045
                } else if p < 0.88 {
                    0.0075 + rng.normal() * 0.0075
                } else {
                    // Extended breakout runners.
                    0.024 + rng.normal().abs() * 0.016
                };
                out.push(r);
            }
        }
        DistributionPreset::ShortVol => {
            let mut rng = Rng(0x2026_0003_5b02_7010);
            for _ in 0..n {
                let p = rng.uniform();
                let r = if p < 0.07 {
                    // Sharp volatility-spike left tail.
                    -0.028 - rng.normal().abs() * 0.022
                } else {
                    // Steady daily theta carry.
                    0.0042 + rng.normal() * 0.0048
                };
                out.push(r);
            }
        }
    }
    out
}

fn c(color: Color) -> Hsla {
    rgba(color.to_rgba_u32()).into()
}

fn build_style(
    overlay: DistributionOverlayMode,
    dark: bool,
    red_up: bool,
) -> ReturnDistributionStyle {
    let palette = match (dark, red_up) {
        (true, false) => TrendPalette::green_up_dark(),
        (true, true) => TrendPalette::red_up_dark(),
        (false, false) => TrendPalette::green_up_light(),
        (false, true) => TrendPalette::red_up_light(),
    };
    let base = if dark {
        ReturnDistributionStyle::dark()
    } else {
        ReturnDistributionStyle::light()
    };
    base.with_trend_palette(palette).with_overlay_mode(overlay)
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

struct DistributionDemoView {
    chart: Entity<ReturnDistributionChart>,
    preset: DistributionPreset,
    overlay: DistributionOverlayMode,
    red_up: bool,
    dark: bool,
}

impl DistributionDemoView {
    fn new(cx: &mut Context<Self>) -> Self {
        let preset = DistributionPreset::FatTailEquity;
        let overlay = DistributionOverlayMode::Both;
        let red_up = false;
        let dark = true;
        let returns = generate_returns(preset);
        let style = build_style(overlay, dark, red_up);
        let chart = cx.new(|cx| ReturnDistributionChart::new(returns, style, cx));
        cx.observe(&chart, |_this, _chart, cx| cx.notify()).detach();

        Self {
            chart,
            preset,
            overlay,
            red_up,
            dark,
        }
    }

    fn select_preset(&mut self, preset: DistributionPreset, cx: &mut Context<Self>) {
        if self.preset != preset {
            self.preset = preset;
            let returns = generate_returns(preset);
            self.chart.update(cx, |chart, cx| {
                chart.set_returns(returns, cx);
            });
            cx.notify();
        }
    }

    fn toggle_overlay(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.overlay = match self.overlay {
            DistributionOverlayMode::Both => DistributionOverlayMode::Kde,
            DistributionOverlayMode::Kde => DistributionOverlayMode::Normal,
            DistributionOverlayMode::Normal => DistributionOverlayMode::None,
            DistributionOverlayMode::None | _ => DistributionOverlayMode::Both,
        };
        let style = build_style(self.overlay, self.dark, self.red_up);
        self.chart.update(cx, |chart, cx| {
            let _ = chart.try_set_style(style, cx);
        });
        cx.notify();
    }

    fn toggle_trend(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.red_up = !self.red_up;
        let style = build_style(self.overlay, self.dark, self.red_up);
        self.chart.update(cx, |chart, cx| {
            let _ = chart.try_set_style(style, cx);
        });
        cx.notify();
    }

    fn toggle_theme(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        let style = build_style(self.overlay, self.dark, self.red_up);
        self.chart.update(cx, |chart, cx| {
            let _ = chart.try_set_style(style, cx);
        });
        cx.notify();
    }
}

impl Render for DistributionDemoView {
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

        let overlay_label = match self.overlay {
            DistributionOverlayMode::Both => "Overlay: Both",
            DistributionOverlayMode::Kde => "Overlay: KDE",
            DistributionOverlayMode::Normal => "Overlay: Normal",
            DistributionOverlayMode::None | _ => "Overlay: None",
        };
        let trend_label = if self.red_up {
            "Trend: Red-Up"
        } else {
            "Trend: Green-Up"
        };
        let theme_label = if self.dark { "Light" } else { "Dark" };

        let footer_text = {
            let chart = self.chart.read(cx);
            if let Some(h) = chart.hover_info() {
                format!(
                    "Bin #{}: [{:+.2}%, {:+.2}%] · Count: {} · Share: {:.2}%",
                    h.bin_index + 1,
                    h.range_start * 100.0,
                    h.range_end * 100.0,
                    h.count,
                    h.frequency * 100.0
                )
            } else {
                let s = chart.stats();
                format!(
                    "Hover any histogram bin to inspect range, count, share, and density · Range: [{:+.2}%, {:+.2}%]",
                    s.min * 100.0,
                    s.max * 100.0
                )
            }
        };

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
                                "preset-fat-tail",
                                "Fat-Tail",
                                self.preset == DistributionPreset::FatTailEquity,
                                ui,
                                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                    this.select_preset(DistributionPreset::FatTailEquity, cx);
                                }),
                            ))
                            .child(toolbar_button(
                                "preset-trend",
                                "Trend-Following",
                                self.preset == DistributionPreset::TrendFollowing,
                                ui,
                                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                    this.select_preset(DistributionPreset::TrendFollowing, cx);
                                }),
                            ))
                            .child(toolbar_button(
                                "preset-short-vol",
                                "Short-Vol",
                                self.preset == DistributionPreset::ShortVol,
                                ui,
                                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                    this.select_preset(DistributionPreset::ShortVol, cx);
                                }),
                            ))
                            .child(div().w(px(6.0)))
                            .child(toolbar_button(
                                "toggle-overlay",
                                overlay_label,
                                self.overlay != DistributionOverlayMode::None,
                                ui,
                                cx.listener(Self::toggle_overlay),
                            ))
                            .child(toolbar_button(
                                "toggle-trend",
                                trend_label,
                                self.red_up,
                                ui,
                                cx.listener(Self::toggle_trend),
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
                    .id("distribution-chart-host")
                    .test_support()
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
                    .items_center()
                    .px(px(16.0))
                    .py(px(8.0))
                    .bg(chrome_bg)
                    .border_t_1()
                    .border_color(border)
                    .text_size(px(12.0))
                    .text_color(muted)
                    .child(footer_text),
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
                title: Some("gpui-klinechart-charts · return_distribution".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(DistributionDemoView::new))
            .detach_and_log_err(cx);
    });
}

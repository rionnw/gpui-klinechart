//! Portfolio allocation showcase combining `Donut` and diverging
//! `ExposureBar` modes with dataset presets, trend palette toggle, dark/light
//! theme toggle, hover tooltips, and click selection.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-charts --example portfolio_allocation`

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::{Color, TrendPalette};
use gpui_klinechart_charts::allocation::{
    AllocationChart, AllocationItem, AllocationLayoutMode, AllocationStyle,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AllocationPreset {
    MultiAsset,
    EquitySectors,
    LongShortExposure,
}

impl AllocationPreset {
    fn title(self) -> &'static str {
        match self {
            Self::MultiAsset => "Multi-Asset Portfolio",
            Self::EquitySectors => "Equity Sectors",
            Self::LongShortExposure => "Long/Short Exposure",
        }
    }

    fn items(self) -> Vec<AllocationItem> {
        match self {
            Self::MultiAsset => vec![
                AllocationItem::new("us-eq", "US Equities", 420_000.0)
                    .with_subtitle("S&P 500 & Nasdaq core"),
                AllocationItem::new("intl-eq", "Intl Equities", 165_000.0)
                    .with_subtitle("Developed & EM ex-US"),
                AllocationItem::new("bonds", "Treasuries & IG", 210_000.0)
                    .with_subtitle("Duration 5.4y"),
                AllocationItem::new("reits", "Real Estate", 95_000.0)
                    .with_subtitle("Industrial & residential REITs"),
                AllocationItem::new("gold", "Commodities", 65_000.0)
                    .with_subtitle("Gold & broad basket"),
                AllocationItem::new("cash", "Cash & T-Bills", 45_000.0)
                    .with_subtitle("3m Treasury liquidity"),
            ],
            Self::EquitySectors => vec![
                AllocationItem::new("tech", "Technology", 315_000.0)
                    .with_subtitle("Semis, cloud, software"),
                AllocationItem::new("fin", "Financials", 162_000.0)
                    .with_subtitle("Money-center banks & insurers"),
                AllocationItem::new("health", "Healthcare", 148_000.0)
                    .with_subtitle("Biotech & med-tech"),
                AllocationItem::new("cons", "Consumer", 124_000.0)
                    .with_subtitle("Discretionary & staples"),
                AllocationItem::new("ind", "Industrials", 102_000.0)
                    .with_subtitle("Aerospace & automation"),
                AllocationItem::new("energy", "Energy", 74_000.0)
                    .with_subtitle("Integrated oil & gas"),
                AllocationItem::new("util", "Utilities", 42_000.0).with_subtitle("Regulated grid"),
                AllocationItem::new("mat", "Materials", 33_000.0)
                    .with_subtitle("Metals & specialty chem"),
            ],
            Self::LongShortExposure => vec![
                AllocationItem::new("l-tech", "US Tech", 340_000.0)
                    .with_subtitle("Core AI & cloud longs"),
                AllocationItem::new("l-hc", "Healthcare", 185_000.0)
                    .with_subtitle("GLP-1 & med-tech"),
                AllocationItem::new("l-tsy", "Treasuries", 150_000.0)
                    .with_subtitle("10y rate duration"),
                AllocationItem::new("l-fin", "Financials", 115_000.0)
                    .with_subtitle("Regional & capital markets"),
                AllocationItem::new("s-es", "Index Hedge", -220_000.0)
                    .with_subtitle("Short S&P 500 futures"),
                AllocationItem::new("s-energy", "Energy Short", -95_000.0)
                    .with_subtitle("Short crude beta"),
                AllocationItem::new("s-fx", "FX Hedge", -75_000.0)
                    .with_subtitle("Short EUR/USD overlay"),
                AllocationItem::new("s-small", "Small Cap Short", -55_000.0)
                    .with_subtitle("Short Russell 2000"),
            ],
        }
    }

    fn default_mode(self) -> AllocationLayoutMode {
        match self {
            Self::LongShortExposure => AllocationLayoutMode::ExposureBar,
            Self::MultiAsset | Self::EquitySectors => AllocationLayoutMode::Donut,
        }
    }
}

struct PortfolioAllocationView {
    chart: Entity<AllocationChart>,
    preset: AllocationPreset,
    mode: AllocationLayoutMode,
    dark: bool,
    red_up: bool,
    last_selection: Rc<RefCell<String>>,
}

impl PortfolioAllocationView {
    fn new(cx: &mut Context<Self>) -> Self {
        let preset = AllocationPreset::MultiAsset;
        let mode = AllocationLayoutMode::Donut;
        let last_selection = Rc::new(RefCell::new(
            "Click any slice, bar, or legend row to select".to_owned(),
        ));
        let sel_log = last_selection.clone();

        let style = build_style(true, false, mode);
        let chart = cx.new(|cx| {
            let mut chart = AllocationChart::new(preset.items(), style, cx);
            chart.on_select(move |info| {
                let text = match info {
                    Some(item) => format!(
                        "Selected: {}  ·  {} ({:.1}% gross)",
                        item.label,
                        format_usd(item.value),
                        item.share * 100.0,
                    ),
                    None => "Selection cleared · Click any slice, bar, or legend row".to_owned(),
                };
                *sel_log.borrow_mut() = text;
            });
            chart
        });
        cx.observe(&chart, |_, _, cx| cx.notify()).detach();

        Self {
            chart,
            preset,
            mode,
            dark: true,
            red_up: false,
            last_selection,
        }
    }

    fn apply_style(&self, cx: &mut Context<Self>) {
        let style = build_style(self.dark, self.red_up, self.mode);
        let _ = self
            .chart
            .update(cx, |chart, cx| chart.try_set_style(style, cx));
    }

    fn select_preset(&mut self, preset: AllocationPreset, cx: &mut Context<Self>) {
        self.preset = preset;
        self.mode = preset.default_mode();
        let items = preset.items();
        self.chart.update(cx, |chart, cx| {
            chart.set_items(items, cx);
        });
        self.apply_style(cx);
        *self.last_selection.borrow_mut() = format!("Loaded preset: {}", preset.title());
        cx.notify();
    }

    fn toggle_mode(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.mode = match self.mode {
            AllocationLayoutMode::Donut => AllocationLayoutMode::ExposureBar,
            _ => AllocationLayoutMode::Donut,
        };
        self.apply_style(cx);
        cx.notify();
    }

    fn toggle_trend(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.red_up = !self.red_up;
        self.apply_style(cx);
        cx.notify();
    }

    fn toggle_theme(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        self.apply_style(cx);
        cx.notify();
    }
}

fn build_style(dark: bool, red_up: bool, mode: AllocationLayoutMode) -> AllocationStyle {
    let palette = match (dark, red_up) {
        (true, false) => TrendPalette::green_up_dark(),
        (true, true) => TrendPalette::red_up_dark(),
        (false, false) => TrendPalette::green_up_light(),
        (false, true) => TrendPalette::red_up_light(),
    };
    let base = if dark {
        AllocationStyle::dark()
    } else {
        AllocationStyle::light()
    };
    base.with_layout_mode(mode)
        .with_trend_palette(palette)
        .with_value_formatter(Some(std::sync::Arc::new(format_usd)))
}

fn format_usd(value: f64) -> String {
    if !value.is_finite() {
        return "—".to_owned();
    }
    let sign = if value < 0.0 { "-" } else { "" };
    let abs = value.abs();
    if abs >= 1e6 {
        format!("{sign}${:.2}M", abs / 1e6)
    } else if abs >= 1e3 {
        format!("{sign}${:.0}K", abs / 1e3)
    } else {
        format!("{sign}${abs:.0}")
    }
}

fn c(color: Color) -> Hsla {
    rgba(color.to_rgba_u32()).into()
}

#[allow(clippy::too_many_arguments)]
fn toolbar_button(
    id: &'static str,
    label: &'static str,
    active: bool,
    border: Hsla,
    bg: Hsla,
    active_bg: Hsla,
    text: Hsla,
    handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .px(px(10.0))
        .py(px(4.0))
        .rounded(px(5.0))
        .border_1()
        .border_color(border)
        .bg(if active { active_bg } else { bg })
        .text_size(px(12.0))
        .text_color(text)
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, handler)
        .child(label)
}

impl Render for PortfolioAllocationView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (window_bg, header_bg, border, text, muted, btn_bg, active_bg) = if self.dark {
            (
                c(Color::from_rgb_hex(0x0d1117)),
                c(Color::from_rgb_hex(0x131922)),
                c(Color::from_rgb_hex(0x232d3b)),
                c(Color::from_rgb_hex(0xe6edf3)),
                c(Color::from_rgb_hex(0x8b98ab)),
                c(Color::from_rgb_hex(0x18202c)),
                c(Color::from_rgb_hex(0x263549)),
            )
        } else {
            (
                c(Color::from_rgb_hex(0xf6f8fa)),
                c(Color::from_rgb_hex(0xffffff)),
                c(Color::from_rgb_hex(0xd8dee4)),
                c(Color::from_rgb_hex(0x1f2328)),
                c(Color::from_rgb_hex(0x656d76)),
                c(Color::from_rgb_hex(0xf6f8fa)),
                c(Color::from_rgb_hex(0xdfe7f2)),
            )
        };

        let mode_label = match self.mode {
            AllocationLayoutMode::Donut => "Exposure Bar",
            _ => "Donut",
        };
        let trend_label = if self.red_up { "Red Up" } else { "Green Up" };
        let theme_label = if self.dark { "Light" } else { "Dark" };

        let status_text = self.last_selection.borrow().clone();
        let right_hint = format!(
            "{}  ·  {}",
            self.preset.title(),
            match self.mode {
                AllocationLayoutMode::Donut => "Donut",
                _ => "Exposure Bar",
            }
        );

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(window_bg)
            .text_color(text)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(16.0))
                    .h(px(56.0))
                    .border_b_1()
                    .border_color(border)
                    .bg(header_bg)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(1.0))
                            .child(
                                div()
                                    .text_size(px(14.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Portfolio Allocation"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child("Interactive donut & long/short exposure bar breakdown"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(toolbar_button(
                                "preset-multi-asset",
                                "Multi-Asset Portfolio",
                                self.preset == AllocationPreset::MultiAsset,
                                border,
                                btn_bg,
                                active_bg,
                                text,
                                cx.listener(|view, _, _, cx| {
                                    view.select_preset(AllocationPreset::MultiAsset, cx);
                                }),
                            ))
                            .child(toolbar_button(
                                "preset-sectors",
                                "Equity Sectors",
                                self.preset == AllocationPreset::EquitySectors,
                                border,
                                btn_bg,
                                active_bg,
                                text,
                                cx.listener(|view, _, _, cx| {
                                    view.select_preset(AllocationPreset::EquitySectors, cx);
                                }),
                            ))
                            .child(toolbar_button(
                                "preset-exposure",
                                "Long/Short Exposure",
                                self.preset == AllocationPreset::LongShortExposure,
                                border,
                                btn_bg,
                                active_bg,
                                text,
                                cx.listener(|view, _, _, cx| {
                                    view.select_preset(AllocationPreset::LongShortExposure, cx);
                                }),
                            ))
                            .child(div().w(px(6.0)))
                            .child(toolbar_button(
                                "toggle-mode",
                                mode_label,
                                false,
                                border,
                                btn_bg,
                                active_bg,
                                text,
                                cx.listener(Self::toggle_mode),
                            ))
                            .child(toolbar_button(
                                "toggle-trend",
                                trend_label,
                                false,
                                border,
                                btn_bg,
                                active_bg,
                                text,
                                cx.listener(Self::toggle_trend),
                            ))
                            .child(toolbar_button(
                                "toggle-theme",
                                theme_label,
                                false,
                                border,
                                btn_bg,
                                active_bg,
                                text,
                                cx.listener(Self::toggle_theme),
                            )),
                    ),
            )
            .child(
                div()
                    .id("allocation-chart-host")
                    .test_support()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .p(px(12.0))
                    .child(self.chart.clone()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(16.0))
                    .h(px(32.0))
                    .bg(header_bg)
                    .border_t_1()
                    .border_color(border)
                    .text_size(px(11.0))
                    .text_color(muted)
                    .child(status_text)
                    .child(right_hint),
            )
    }
}

fn main() {
    gpui_kit::application().run(|cx: &mut App| {
        gpui_kit::init(cx);
        cx.activate(true);

        let bounds = Bounds::centered(None, size(px(1120.0), px(680.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart-charts · portfolio_allocation".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| {
            cx.new(PortfolioAllocationView::new)
        })
        .detach_and_log_err(cx);
    });
}

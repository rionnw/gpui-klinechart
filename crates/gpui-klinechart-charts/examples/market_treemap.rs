//! Finviz-style market heatmap showcasing [`TreemapChart`], [`TreemapNode`],
//! and [`TreemapStyle`] with 5 sectors and 40 tickers, theme/trend toggles,
//! header toggling, hover tooltips, and sector drill-down breadcrumbs.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-charts --example market_treemap`

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::{Color, TrendPalette};
use gpui_klinechart_charts::treemap::{TreemapChart, TreemapNode, TreemapStyle};

struct MarketTreemapView {
    chart: Entity<TreemapChart>,
    dark: bool,
    red_up: bool,
    show_headers: bool,
    last_selected: Rc<RefCell<Option<String>>>,
}

impl MarketTreemapView {
    fn new(cx: &mut Context<Self>) -> Self {
        let last_selected = Rc::new(RefCell::new(None));
        let click_selected = last_selected.clone();

        let style = TreemapStyle::dark().with_color_domain(-4.0, 0.0, 4.0);
        let chart = cx.new(|cx| {
            let mut chart = TreemapChart::new(build_market_tree(), style, cx);
            chart.on_click(move |tile| {
                let msg = if tile.is_group {
                    format!("Drilled into sector: {}", tile.label)
                } else {
                    format!("Selected {} ({:+.2}%)", tile.label, tile.change)
                };
                *click_selected.borrow_mut() = Some(msg);
            });
            chart
        });
        cx.observe(&chart, |_, _, cx| cx.notify()).detach();

        Self {
            chart,
            dark: true,
            red_up: false,
            show_headers: true,
            last_selected,
        }
    }

    fn apply_style(&self, cx: &mut Context<Self>) {
        let palette = match (self.dark, self.red_up) {
            (true, false) => TrendPalette::green_up_dark(),
            (true, true) => TrendPalette::red_up_dark(),
            (false, false) => TrendPalette::green_up_light(),
            (false, true) => TrendPalette::red_up_light(),
        };
        let style = if self.dark {
            TreemapStyle::dark()
        } else {
            TreemapStyle::light()
        }
        .with_trend_palette(palette)
        .with_color_domain(-4.0, 0.0, 4.0)
        .with_show_group_headers(self.show_headers);
        let _ = self
            .chart
            .update(cx, |chart, cx| chart.try_set_style(style, cx));
    }

    fn toggle_theme(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        self.apply_style(cx);
        cx.notify();
    }

    fn toggle_trend(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.red_up = !self.red_up;
        self.apply_style(cx);
        cx.notify();
    }

    fn toggle_headers(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.show_headers = !self.show_headers;
        self.apply_style(cx);
        cx.notify();
    }

    fn reset_drill(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.chart.update(cx, |chart, cx| chart.reset_drill(cx));
        *self.last_selected.borrow_mut() =
            Some("Returned to full market view · Click a sector header to drill down".to_owned());
        cx.notify();
    }
}

fn c(color: Color) -> Hsla {
    rgba(color.to_rgba_u32()).into()
}

fn compact_cap(value: f64) -> String {
    if value >= 1e12 {
        format!("${:.2}T", value / 1e12)
    } else if value >= 1e9 {
        format!("${:.1}B", value / 1e9)
    } else {
        format!("${value:.0}")
    }
}

fn toolbar_button(
    id: &'static str,
    label: &'static str,
    border: Hsla,
    bg: Hsla,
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
        .bg(bg)
        .text_size(px(12.0))
        .text_color(text)
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, handler)
        .child(label)
}

impl Render for MarketTreemapView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (window_bg, header_bg, border, text, muted, btn_bg) = if self.dark {
            (
                c(Color::from_rgb_hex(0x0d1117)),
                c(Color::from_rgb_hex(0x131922)),
                c(Color::from_rgb_hex(0x232d3b)),
                c(Color::from_rgb_hex(0xe6edf3)),
                c(Color::from_rgb_hex(0x8b98ab)),
                c(Color::from_rgb_hex(0x18202c)),
            )
        } else {
            (
                c(Color::from_rgb_hex(0xf6f8fa)),
                c(Color::from_rgb_hex(0xffffff)),
                c(Color::from_rgb_hex(0xd8dee4)),
                c(Color::from_rgb_hex(0x1f2328)),
                c(Color::from_rgb_hex(0x656d76)),
                c(Color::from_rgb_hex(0xf6f8fa)),
            )
        };

        let theme_label = if self.dark { "Light" } else { "Dark" };
        let trend_label = if self.red_up { "Red Up" } else { "Green Up" };
        let headers_label = if self.show_headers {
            "Headers: On"
        } else {
            "Headers: Off"
        };
        let status_text = {
            let chart_ref = self.chart.read(cx);
            match chart_ref.hovered_tile() {
                Some(t) if t.is_group => format!(
                    "Sector: {}  ·  Avg {:+.2}%  ·  Cap {}  (click header to drill in)",
                    t.label,
                    t.change,
                    compact_cap(t.weight),
                ),
                Some(t) => {
                    let name = t.secondary_label.as_deref().unwrap_or("");
                    let sector = t.group_label.as_deref().unwrap_or("Market");
                    format!(
                        "{sector}  ›  {} ({name})  ·  {:+.2}%  ·  Cap {} ({:.1}%)",
                        t.label,
                        t.change,
                        compact_cap(t.weight),
                        t.weight_share * 100.0,
                    )
                }
                None => self.last_selected.borrow().clone().unwrap_or_else(|| {
                    "Hover any tile for details · Click a sector header to drill down".to_owned()
                }),
            }
        };
        let drill_hint = {
            let path = self.chart.read(cx).drill_path();
            if path.is_empty() {
                "5 sectors · 40 tickers · Scale ±4.0%".to_owned()
            } else {
                format!(
                    "Drilled: {} · Click Reset Drill to zoom out",
                    path.join(" / ")
                )
            }
        };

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
                    .h(px(52.0))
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
                                    .child("Market Treemap"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child("Squarified market-cap heatmap · Click any sector header to drill down"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(toolbar_button(
                                "toggle-headers",
                                headers_label,
                                border,
                                btn_bg,
                                text,
                                cx.listener(Self::toggle_headers),
                            ))
                            .child(toolbar_button(
                                "toggle-trend",
                                trend_label,
                                border,
                                btn_bg,
                                text,
                                cx.listener(Self::toggle_trend),
                            ))
                            .child(toolbar_button(
                                "toggle-theme",
                                theme_label,
                                border,
                                btn_bg,
                                text,
                                cx.listener(Self::toggle_theme),
                            ))
                            .child(toolbar_button(
                                "reset-drill",
                                "Reset Drill",
                                border,
                                btn_bg,
                                text,
                                cx.listener(Self::reset_drill),
                            )),
                    ),
            )
            .child(
                div()
                    .id("treemap-chart-host")
                    .test_support()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .p(px(8.0))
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
                    .child(drill_hint),
            )
    }
}

fn stock(ticker: &str, name: &str, cap_billions: f64, change_pct: f64) -> TreemapNode {
    TreemapNode::leaf(ticker, ticker, cap_billions * 1e9, change_pct).with_secondary_label(name)
}

fn build_market_tree() -> Vec<TreemapNode> {
    vec![
        TreemapNode::group(
            "tech",
            "Technology",
            vec![
                stock("AAPL", "Apple", 3_420.0, 1.42),
                stock("NVDA", "NVIDIA", 3_180.0, 4.85),
                stock("MSFT", "Microsoft", 3_090.0, 0.74),
                stock("AVGO", "Broadcom", 860.0, 2.91),
                stock("ORCL", "Oracle", 495.0, -1.65),
                stock("CRM", "Salesforce", 315.0, -0.42),
                stock("AMD", "AMD", 245.0, -3.78),
                stock("ADBE", "Adobe", 215.0, 0.00),
                stock("INTC", "Intel", 102.0, -5.40),
                stock("SNOW", "Snowflake", 54.0, 6.20),
            ],
        ),
        TreemapNode::group(
            "fin",
            "Financials",
            vec![
                stock("BRK.B", "Berkshire", 985.0, 0.58),
                stock("JPM", "JPMorgan", 685.0, 1.84),
                stock("V", "Visa", 615.0, -0.25),
                stock("MA", "Mastercard", 475.0, 0.92),
                stock("BAC", "Bank of America", 340.0, -1.36),
                stock("GS", "Goldman Sachs", 185.0, 2.35),
                stock("MS", "Morgan Stanley", 205.0, 1.12),
                stock("C", "Citigroup", 132.0, -2.48),
            ],
        ),
        TreemapNode::group(
            "health",
            "Healthcare",
            vec![
                stock("LLY", "Eli Lilly", 785.0, 3.15),
                stock("UNH", "UnitedHealth", 540.0, -2.85),
                stock("JNJ", "J&J", 375.0, 0.18),
                stock("ABBV", "AbbVie", 328.0, 1.24),
                stock("MRK", "Merck", 265.0, -1.10),
                stock("TMO", "Thermo Fisher", 212.0, 0.00),
                stock("PFE", "Pfizer", 148.0, -4.12),
                stock("ISRG", "Intuitive Surg", 192.0, 2.67),
            ],
        ),
        TreemapNode::group(
            "energy",
            "Energy",
            vec![
                stock("XOM", "ExxonMobil", 515.0, -1.94),
                stock("CVX", "Chevron", 285.0, -1.22),
                stock("COP", "ConocoPhillips", 138.0, -2.65),
                stock("EOG", "EOG Resources", 76.0, 0.45),
                stock("SLB", "SLB", 64.0, -3.55),
                stock("OXY", "Occidental", 49.0, 1.78),
                stock("KMI", "Kinder Morgan", 58.0, 0.96),
            ],
        ),
        TreemapNode::group(
            "consumer",
            "Consumer",
            vec![
                stock("AMZN", "Amazon", 2_190.0, 2.18),
                stock("TSLA", "Tesla", 1_080.0, -4.65),
                stock("WMT", "Walmart", 725.0, 0.88),
                stock("COST", "Costco", 418.0, 1.54),
                stock("HD", "Home Depot", 392.0, -0.68),
                stock("MCD", "McDonald's", 214.0, 0.34),
                stock("NKE", "Nike", 118.0, -2.92),
            ],
        ),
    ]
}

fn main() {
    gpui_kit::application().run(|cx: &mut App| {
        gpui_kit::init(cx);
        cx.activate(true);

        let bounds = Bounds::centered(None, size(px(1180.0), px(720.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart-charts · market_treemap".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(MarketTreemapView::new))
            .detach_and_log_err(cx);
    });
}

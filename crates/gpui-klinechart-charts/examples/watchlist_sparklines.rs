//! Broker-style watchlist table showcasing stateless transparent sparklines
//! via [`Sparkline`] and [`SparklineStyle`].
//!
//! Run with:
//! `cargo run -p gpui-klinechart-charts --example watchlist_sparklines`

use std::sync::Arc;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::{Color, LinePattern, LineStyle, TrendPalette};
use gpui_klinechart_charts::{SparklineDownsample, SparklineStyle, sparkline};

const INTRADAY_TOTAL_SLOTS: usize = 240;

#[derive(Clone, Copy)]
enum SampleMode {
    Lttb,
    MinMax,
    Raw,
}

impl SampleMode {
    fn next(self) -> Self {
        match self {
            Self::Lttb => Self::MinMax,
            Self::MinMax => Self::Raw,
            Self::Raw => Self::Lttb,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Lttb => "Sample: LTTB",
            Self::MinMax => "Sample: MinMax",
            Self::Raw => "Sample: Raw",
        }
    }

    fn downsample(self) -> SparklineDownsample {
        match self {
            Self::Lttb => SparklineDownsample::default(),
            Self::MinMax => SparklineDownsample::MinMax { bucket_px: 1.0 },
            Self::Raw => SparklineDownsample::None,
        }
    }
}

struct WatchlistRow {
    symbol: &'static str,
    name: &'static str,
    subtitle: &'static str,
    price_text: &'static str,
    change_amt: f64,
    change_text: &'static str,
    change_pct_text: &'static str,
    period_pct: f64,
    period_text: &'static str,
    prev_close: f64,
    prices: Arc<[f64]>,
    intraday_slots: Option<usize>,
    highlighted: bool,
}

struct WatchlistView {
    rows: Vec<WatchlistRow>,
    dark: bool,
    red_up: bool,
    show_ref_line: bool,
    show_intraday_slots: bool,
    sample_mode: SampleMode,
}

impl WatchlistView {
    fn new(_cx: &mut Context<Self>) -> Self {
        Self {
            rows: build_rows(),
            dark: true,
            red_up: true,
            show_ref_line: true,
            show_intraday_slots: true,
            sample_mode: SampleMode::Lttb,
        }
    }

    fn toggle_theme(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        cx.notify();
    }

    fn toggle_trend(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.red_up = !self.red_up;
        cx.notify();
    }

    fn toggle_ref(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.show_ref_line = !self.show_ref_line;
        cx.notify();
    }

    fn toggle_intraday(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.show_intraday_slots = !self.show_intraday_slots;
        cx.notify();
    }

    fn toggle_sample(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.sample_mode = self.sample_mode.next();
        cx.notify();
    }

    fn palette(&self) -> TrendPalette {
        match (self.dark, self.red_up) {
            (true, false) => TrendPalette::green_up_dark(),
            (true, true) => TrendPalette::red_up_dark(),
            (false, false) => TrendPalette::green_up_light(),
            (false, true) => TrendPalette::red_up_light(),
        }
    }
}

fn c(color: Color) -> Hsla {
    rgba(color.to_rgba_u32()).into()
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

impl Render for WatchlistView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.palette();
        let (window_bg, header_bg, row_even, row_odd, row_highlight, border, text, muted, btn_bg) =
            if self.dark {
                (
                    c(Color::from_rgb_hex(0x0d1117)),
                    c(Color::from_rgb_hex(0x131922)),
                    c(Color::from_rgb_hex(0x10151d)),
                    c(Color::from_rgb_hex(0x141b25)),
                    c(Color::from_rgb_hex(0x1d2736)),
                    c(Color::from_rgb_hex(0x232d3b)),
                    c(Color::from_rgb_hex(0xe6edf3)),
                    c(Color::from_rgb_hex(0x8b98ab)),
                    c(Color::from_rgb_hex(0x18202c)),
                )
            } else {
                (
                    c(Color::from_rgb_hex(0xf6f8fa)),
                    c(Color::from_rgb_hex(0xffffff)),
                    c(Color::from_rgb_hex(0xffffff)),
                    c(Color::from_rgb_hex(0xf3f6fa)),
                    c(Color::from_rgb_hex(0xe8f0fb)),
                    c(Color::from_rgb_hex(0xd8dee4)),
                    c(Color::from_rgb_hex(0x1f2328)),
                    c(Color::from_rgb_hex(0x656d76)),
                    c(Color::from_rgb_hex(0xf6f8fa)),
                )
            };

        let ref_color = if self.dark {
            Color::rgba(0x8b, 0x98, 0xab, 128)
        } else {
            Color::rgba(0x65, 0x6d, 0x76, 128)
        };
        let mut ref_line_style = LineStyle::default();
        ref_line_style.color = ref_color;
        ref_line_style.width = 1.0;
        ref_line_style.pattern = LinePattern::Dashed {
            dash: 3.0,
            gap: 3.0,
        };

        let ref_label = if self.show_ref_line {
            "Ref Line: On"
        } else {
            "Ref Line: Off"
        };
        let intraday_label = if self.show_intraday_slots {
            "Intraday: On"
        } else {
            "Intraday: Off"
        };
        let trend_label = if self.red_up { "Red Up" } else { "Green Up" };
        let theme_label = if self.dark { "Light" } else { "Dark" };

        let mut list = div()
            .id("watchlist-host")
            .test_support()
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .overflow_hidden();

        // Column header row.
        list = list.child(
            div()
                .flex()
                .items_center()
                .px(px(18.0))
                .h(px(34.0))
                .border_b_1()
                .border_color(border)
                .bg(header_bg)
                .text_size(px(11.5))
                .text_color(muted)
                .child(div().flex_1().min_w_0().child("Symbol"))
                .child(div().w(px(124.0)).text_center().child("Trend"))
                .child(div().w(px(118.0)).text_right().child("Price"))
                .child(div().w(px(96.0)).text_right().child("Chg %"))
                .child(div().w(px(88.0)).text_right().child("Chg"))
                .child(div().w(px(92.0)).text_right().child("30D %")),
        );

        for (idx, row) in self.rows.iter().enumerate() {
            let row_bg = if row.highlighted {
                row_highlight
            } else if idx % 2 == 0 {
                row_even
            } else {
                row_odd
            };
            let trend_color = palette.for_change(row.change_amt);
            let period_color = c(palette.for_change(row.period_pct));
            let badge_bg = c(trend_color.with_alpha(if self.dark { 40 } else { 28 }));
            let badge_fg = c(trend_color);

            let mut spark_style = SparklineStyle::area_for_change(row.change_amt, palette)
                .with_downsample(self.sample_mode.downsample());
            if self.show_ref_line {
                spark_style = spark_style.with_reference_line(row.prev_close, ref_line_style);
            }
            if self.show_intraday_slots
                && let Some(slots) = row.intraday_slots
            {
                spark_style = spark_style.with_total_slots(slots);
            }

            list =
                list.child(
                    div()
                        .flex()
                        .items_center()
                        .px(px(18.0))
                        .h(px(58.0))
                        .bg(row_bg)
                        .border_b_1()
                        .border_color(border)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(px(14.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(text)
                                                .child(row.symbol),
                                        )
                                        .when(row.highlighted, |this| {
                                            this.child(
                                                div()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(3.0))
                                                    .bg(badge_bg)
                                                    .text_size(px(9.5))
                                                    .text_color(badge_fg)
                                                    .child("GAP UP"),
                                            )
                                        }),
                                )
                                .child(div().text_size(px(11.5)).text_color(muted).child(row.name)),
                        )
                        .child(
                            div()
                                .w(px(124.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(div().w(px(108.0)).h(px(38.0)).child(
                                    sparkline(row.prices.clone(), spark_style).id(row.symbol),
                                )),
                        )
                        .child(
                            div()
                                .w(px(118.0))
                                .flex()
                                .flex_col()
                                .items_end()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(text)
                                        .child(row.price_text),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.5))
                                        .text_color(muted)
                                        .child(row.subtitle),
                                ),
                        )
                        .child(
                            div().w(px(96.0)).flex().justify_end().child(
                                div()
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .bg(badge_bg)
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(badge_fg)
                                    .child(row.change_pct_text),
                            ),
                        )
                        .child(
                            div()
                                .w(px(88.0))
                                .text_right()
                                .text_size(px(12.5))
                                .text_color(badge_fg)
                                .child(row.change_text),
                        )
                        .child(
                            div()
                                .w(px(92.0))
                                .text_right()
                                .text_size(px(12.5))
                                .text_color(period_color)
                                .child(row.period_text),
                        ),
                );
        }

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
                    .px(px(18.0))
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
                                    .child("Watchlist Sparklines"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child("Transparent alpha-0 gradient blending across zebra & highlighted rows"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(toolbar_button(
                                "toggle-sample",
                                self.sample_mode.label(),
                                border,
                                btn_bg,
                                text,
                                cx.listener(Self::toggle_sample),
                            ))
                            .child(toolbar_button(
                                "toggle-ref",
                                ref_label,
                                border,
                                btn_bg,
                                text,
                                cx.listener(Self::toggle_ref),
                            ))
                            .child(toolbar_button(
                                "toggle-intraday",
                                intraday_label,
                                border,
                                btn_bg,
                                text,
                                cx.listener(Self::toggle_intraday),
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
                            )),
                    ),
            )
            .child(list)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(18.0))
                    .h(px(34.0))
                    .bg(header_bg)
                    .border_t_1()
                    .border_color(border)
                    .text_size(px(11.0))
                    .text_color(muted)
                    .child("ANDD opens higher than prev close and fades intraday — still colored UP vs prev close.")
                    .child("TSLA demonstrates mid-session NaN gaps + intraday total_slots whitespace."),
            )
    }
}

fn build_rows() -> Vec<WatchlistRow> {
    vec![
        WatchlistRow {
            symbol: "KO",
            name: "Coca-Cola Co",
            subtitle: "Prev 62.88",
            price_text: "62.48",
            change_amt: -0.40,
            change_text: "-0.40",
            change_pct_text: "-0.64%",
            period_pct: 4.12,
            period_text: "+4.12%",
            prev_close: 62.88,
            prices: gen_series(0x101, 160, 62.92, 62.48, 0.16),
            intraday_slots: Some(INTRADAY_TOTAL_SLOTS),
            highlighted: false,
        },
        WatchlistRow {
            symbol: "ANDD",
            name: "2x Short Anth ETF",
            subtitle: "Prev 12.18",
            price_text: "13.00",
            change_amt: 0.82,
            change_text: "+0.82",
            change_pct_text: "+6.73%",
            period_pct: 18.40,
            period_text: "+18.40%",
            prev_close: 12.18,
            // Opens well above prev close (13.68) and fades lower intraday to 13.00,
            // while remaining strongly positive vs prev close (12.18).
            prices: gen_series(0x202, 168, 13.68, 13.00, 0.12),
            intraday_slots: Some(INTRADAY_TOTAL_SLOTS),
            highlighted: true,
        },
        WatchlistRow {
            symbol: "GLD",
            name: "SPDR Gold ETF",
            subtitle: "Prev 243.32",
            price_text: "241.35",
            change_amt: -1.97,
            change_text: "-1.97",
            change_pct_text: "-0.81%",
            period_pct: 12.60,
            period_text: "+12.60%",
            prev_close: 243.32,
            prices: gen_series(0x303, 160, 243.10, 241.35, 0.45),
            intraday_slots: Some(INTRADAY_TOTAL_SLOTS),
            highlighted: false,
        },
        WatchlistRow {
            symbol: "NVDA",
            name: "NVIDIA Corp",
            subtitle: "Prev 134.33",
            price_text: "138.92",
            change_amt: 4.59,
            change_text: "+4.59",
            change_pct_text: "+3.42%",
            period_pct: 28.75,
            period_text: "+28.75%",
            prev_close: 134.33,
            prices: gen_series(0x404, 160, 134.50, 138.92, 0.72),
            intraday_slots: Some(INTRADAY_TOTAL_SLOTS),
            highlighted: false,
        },
        WatchlistRow {
            symbol: "AAPL",
            name: "Apple Inc",
            subtitle: "Prev 226.92",
            price_text: "229.60",
            change_amt: 2.68,
            change_text: "+2.68",
            change_pct_text: "+1.18%",
            period_pct: 9.34,
            period_text: "+9.34%",
            prev_close: 226.92,
            prices: gen_series(0x505, 160, 227.10, 229.60, 0.58),
            intraday_slots: Some(INTRADAY_TOTAL_SLOTS),
            highlighted: false,
        },
        WatchlistRow {
            symbol: "BTC-USD",
            name: "Bitcoin · 24h",
            subtitle: "Prev 94,391",
            price_text: "96,420.50",
            change_amt: 2029.40,
            change_text: "+2,029.4",
            change_pct_text: "+2.15%",
            period_pct: 41.80,
            period_text: "+41.80%",
            prev_close: 94_391.10,
            prices: gen_series(0x606, 240, 94_420.0, 96_420.5, 420.0),
            intraday_slots: None,
            highlighted: false,
        },
        WatchlistRow {
            symbol: "TSLA",
            name: "Tesla Inc",
            subtitle: "Prev 347.21",
            price_text: "342.18",
            change_amt: -5.03,
            change_text: "-5.03",
            change_pct_text: "-1.45%",
            period_pct: -3.20,
            period_text: "-3.20%",
            prev_close: 347.21,
            prices: gen_gapped_series(0x707, 148, 347.0, 342.18, 1.15, 62..74),
            intraday_slots: Some(INTRADAY_TOTAL_SLOTS),
            highlighted: false,
        },
        WatchlistRow {
            symbol: "FLAT",
            name: "Money Market",
            subtitle: "Prev 1.000",
            price_text: "1.000",
            change_amt: 0.0,
            change_text: "0.00",
            change_pct_text: "0.00%",
            period_pct: 4.85,
            period_text: "+4.85%",
            prev_close: 1.000,
            prices: Arc::from(vec![1.000_f64; 160]),
            intraday_slots: Some(INTRADAY_TOTAL_SLOTS),
            highlighted: false,
        },
    ]
}

fn gen_series(seed: u64, len: usize, start: f64, end: f64, amp: f64) -> Arc<[f64]> {
    let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut walk = 0.0_f64;
    let mut raw = Vec::with_capacity(len);
    for _ in 0..len {
        walk += next_rand(&mut state) * 0.35;
        raw.push(walk);
    }
    let first_w = raw[0];
    let last_w = raw[len - 1];
    let mut out = Vec::with_capacity(len);
    for (i, w) in raw.into_iter().enumerate() {
        let t = i as f64 / (len.saturating_sub(1).max(1) as f64);
        let drift = start + (end - start) * t;
        let wobble = (w - (first_w + (last_w - first_w) * t)) * amp;
        let wave = (t * std::f64::consts::TAU * 2.5).sin() * amp * 0.35 * (t * (1.0 - t) * 4.0);
        out.push(drift + wobble + wave);
    }
    Arc::from(out)
}

fn gen_gapped_series(
    seed: u64,
    len: usize,
    start: f64,
    end: f64,
    amp: f64,
    gap: std::ops::Range<usize>,
) -> Arc<[f64]> {
    let mut data: Vec<f64> = gen_series(seed, len, start, end, amp).to_vec();
    for slot in gap {
        if let Some(cell) = data.get_mut(slot) {
            *cell = f64::NAN;
        }
    }
    Arc::from(data)
}

fn next_rand(state: &mut u64) -> f64 {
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

        let bounds = Bounds::centered(None, size(px(1040.0), px(620.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart-charts · watchlist_sparklines".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(WatchlistView::new))
            .detach_and_log_err(cx);
    });
}

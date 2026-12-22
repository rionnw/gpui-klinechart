//! Exchange-style L2 order-book market depth showcase featuring 48 bid and 48
//! ask resting levels with visible liquidity walls, mirrored hover inspection,
//! Quantity / Notional mode switching, TrendPalette toggle, and theme switching.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-charts --features depth --example orderbook_depth`

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::{Color, TrendPalette};
use gpui_klinechart_charts::depth::{
    DepthChart, DepthLevel, DepthSide, DepthStyle, DepthValueMode,
};

struct OrderBookDepthView {
    chart: Entity<DepthChart>,
    value_mode: DepthValueMode,
    mirror_hover: bool,
    red_up: bool,
    dark: bool,
    last_clicked: Rc<Cell<Option<(DepthSide, f64, f64)>>>,
}

impl OrderBookDepthView {
    fn new(cx: &mut Context<Self>) -> Self {
        let (bids, asks) = build_synthetic_order_book();
        let style = DepthStyle::dark();
        let chart = cx.new(|cx| DepthChart::new(bids, asks, style, cx));
        let last_clicked = Rc::new(Cell::new(None));
        let last_clicked_cb = Rc::clone(&last_clicked);

        chart.update(cx, |chart, _cx| {
            chart.on_click(move |info| {
                last_clicked_cb.set(Some((info.side, info.price, info.cumulative_quantity)));
            });
        });

        cx.observe(&chart, |_this, _chart, cx| cx.notify()).detach();

        Self {
            chart,
            value_mode: DepthValueMode::Quantity,
            mirror_hover: true,
            red_up: false,
            dark: true,
            last_clicked,
        }
    }

    fn current_palette(&self) -> TrendPalette {
        match (self.dark, self.red_up) {
            (true, false) => TrendPalette::green_up_dark(),
            (true, true) => TrendPalette::red_up_dark(),
            (false, false) => TrendPalette::green_up_light(),
            (false, true) => TrendPalette::red_up_light(),
        }
    }

    fn sync_style(&mut self, cx: &mut Context<Self>) {
        let base = if self.dark {
            DepthStyle::dark()
        } else {
            DepthStyle::light()
        };
        let style = base
            .with_trend_palette(self.current_palette())
            .with_value_mode(self.value_mode)
            .with_mirror_hover(self.mirror_hover);
        self.chart.update(cx, |chart, cx| {
            let _ = chart.try_set_style(style, cx);
        });
        cx.notify();
    }

    fn toggle_mode(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.value_mode = match self.value_mode {
            DepthValueMode::Quantity => DepthValueMode::Notional,
            DepthValueMode::Notional => DepthValueMode::Quantity,
            _ => DepthValueMode::Quantity,
        };
        self.sync_style(cx);
    }

    fn toggle_mirror(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.mirror_hover = !self.mirror_hover;
        self.sync_style(cx);
    }

    fn toggle_trend(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.red_up = !self.red_up;
        self.sync_style(cx);
    }

    fn toggle_theme(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        self.sync_style(cx);
    }
}

fn c(color: Color) -> Hsla {
    rgba(color.to_rgba_u32()).into()
}

fn fmt_price(price: f64) -> String {
    let raw = format!("{price:.2}");
    let (neg, rest) = match raw.strip_prefix('-') {
        Some(r) => (!r.bytes().all(|b| b == b'0' || b == b'.'), r),
        None => (false, raw.as_str()),
    };
    let (int_part, frac) = rest.split_once('.').unwrap_or((rest, "00"));
    let mut out = String::with_capacity(raw.len() + int_part.len() / 3);
    if neg {
        out.push('-');
    }
    for (i, ch) in int_part.chars().enumerate() {
        if i > 0 && (int_part.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out.push('.');
    out.push_str(frac);
    out
}

fn fmt_notional(value: f64) -> String {
    if value >= 1e6 {
        format!("${:.2}M", value / 1e6)
    } else if value >= 1e3 {
        format!("${:.1}K", value / 1e3)
    } else {
        format!("${value:.0}")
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
    label: &'static str,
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
        .child(label)
}

fn stat_pill(
    label: &'static str,
    value: String,
    value_color: Hsla,
    muted: Hsla,
    card_bg: Hsla,
    border: Hsla,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(6.0))
        .bg(card_bg)
        .border_1()
        .border_color(border)
        .child(div().text_size(px(10.0)).text_color(muted).child(label))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(value_color)
                .child(value),
        )
}

impl Render for OrderBookDepthView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.current_palette();
        let up = c(palette.up);
        let down = c(palette.down);
        let (window_bg, header_bg, card_bg, border, text, muted, ui) = if self.dark {
            (
                c(Color::from_rgb_hex(0x0d1117)),
                c(Color::from_rgb_hex(0x131922)),
                c(Color::from_rgb_hex(0x0f151e)),
                c(Color::from_rgb_hex(0x222c3c)),
                c(Color::from_rgb_hex(0xe6edf3)),
                c(Color::from_rgb_hex(0x8b98ab)),
                UiPalette {
                    border: c(Color::from_rgb_hex(0x2a3648)),
                    active_border: c(Color::from_rgb_hex(0x3b82f6)),
                    btn_bg: c(Color::from_rgb_hex(0x1a2230)),
                    active_bg: c(Color::rgba(0x3b, 0x82, 0xf6, 46)),
                    text: c(Color::from_rgb_hex(0xd0d8e4)),
                    active_text: c(Color::from_rgb_hex(0x93c5fd)),
                },
            )
        } else {
            (
                c(Color::from_rgb_hex(0xf6f8fa)),
                c(Color::from_rgb_hex(0xffffff)),
                c(Color::from_rgb_hex(0xf8fafc)),
                c(Color::from_rgb_hex(0xd0d7de)),
                c(Color::from_rgb_hex(0x1f2328)),
                c(Color::from_rgb_hex(0x656d76)),
                UiPalette {
                    border: c(Color::from_rgb_hex(0xc8d1da)),
                    active_border: c(Color::from_rgb_hex(0x0969da)),
                    btn_bg: c(Color::from_rgb_hex(0xf3f4f6)),
                    active_bg: c(Color::rgba(0x09, 0x69, 0xda, 26)),
                    text: c(Color::from_rgb_hex(0x24292f)),
                    active_text: c(Color::from_rgb_hex(0x0969da)),
                },
            )
        };

        let (
            best_bid,
            best_ask,
            mid,
            spread,
            spread_bps,
            total_bid,
            total_ask,
            hovered,
            bid_count,
            ask_count,
        ) = self.chart.read_with(cx, |chart, _| {
            let curve = chart.curve();
            let total_bid = curve.bids.first().map_or(0.0, |p| p.cumulative_value);
            let total_ask = curve.asks.last().map_or(0.0, |p| p.cumulative_value);
            (
                curve.best_bid,
                curve.best_ask,
                curve.mid_price,
                curve.spread,
                curve.spread_bps,
                total_bid,
                total_ask,
                chart.hovered().copied(),
                curve.bids.len(),
                curve.asks.len(),
            )
        });

        let total_both = total_bid + total_ask;
        let bid_share = if total_both > 0.0 {
            (total_bid / total_both) * 100.0
        } else {
            50.0
        };
        let ask_share = 100.0 - bid_share;
        let spread_text = match (spread, spread_bps) {
            (Some(s), Some(bps)) => format!("${s:.2} ({bps:.1} bps)"),
            (Some(s), None) => format!("${s:.2}"),
            _ => "—".to_owned(),
        };

        let mode_label = match self.value_mode {
            DepthValueMode::Quantity => "Mode: Qty",
            DepthValueMode::Notional => "Mode: Notional",
            _ => "Mode: Qty",
        };
        let mirror_label = if self.mirror_hover {
            "Mirror: On"
        } else {
            "Mirror: Off"
        };
        let trend_label = if self.red_up { "Red Up" } else { "Green Up" };
        let theme_label = if self.dark { "Light" } else { "Dark" };

        let footer_content = match hovered {
            Some(h) => {
                let (side_str, side_color) = match h.side {
                    DepthSide::Bid => ("BID", up),
                    DepthSide::Ask => ("ASK", down),
                    _ => ("LEVEL", text),
                };
                let delta = h
                    .delta_pct
                    .map_or_else(String::new, |d| format!(" ({d:+.2}%)"));
                let mirror = match (h.mirror_price, h.mirror_cumulative) {
                    (Some(mp), Some(mc)) => {
                        let unit = match self.value_mode {
                            DepthValueMode::Notional => fmt_notional(mc),
                            _ => format!("{mc:.2} BTC"),
                        };
                        format!("  ·  Mirror ${} → {unit}", fmt_price(mp))
                    }
                    _ => String::new(),
                };
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(11.5))
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(side_color.opacity(0.18))
                            .text_color(side_color)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(side_str),
                    )
                    .child(
                        div()
                            .text_color(text)
                            .font_weight(FontWeight::MEDIUM)
                            .child(format!("${}{delta}", fmt_price(h.price))),
                    )
                    .child(
                        div().text_color(muted).child(format!(
                            "Cum {:.2} BTC  ·  {}{mirror}",
                            h.cumulative_quantity,
                            fmt_notional(h.cumulative_notional)
                        )),
                    )
                    .into_any_element()
            }
            None => div()
                .text_size(px(11.5))
                .text_color(muted)
                .child(match self.last_clicked.get() {
                    Some((side, price, qty)) => format!(
                        "Pinned {side:?} ${} (cum {qty:.2} BTC) · Hover curve to inspect mirrored liquidity",
                        fmt_price(price)
                    ),
                    None => "Hover either curve to inspect cumulative depth & equidistant mirror liquidity · Click a level to pin".to_owned(),
                })
                .into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(window_bg)
            .text_color(text)
            .child(
                // Header + KPI strip + toolbar.
                div()
                    .flex()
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
                            .items_center()
                            .gap(px(14.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(15.0))
                                            .font_weight(FontWeight::BOLD)
                                            .child("BTC / USDT · Order-Book Depth"),
                                    )
                                    .child(div().text_size(px(11.0)).text_color(muted).child(
                                        format!("{bid_count} bid / {ask_count} ask resting levels"),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(stat_pill(
                                        "Best Bid",
                                        best_bid.map_or("—".to_owned(), |v| {
                                            format!("${}", fmt_price(v))
                                        }),
                                        up,
                                        muted,
                                        card_bg,
                                        border,
                                    ))
                                    .child(stat_pill(
                                        "Mid",
                                        mid.map_or("—".to_owned(), |v| {
                                            format!("${}", fmt_price(v))
                                        }),
                                        text,
                                        muted,
                                        card_bg,
                                        border,
                                    ))
                                    .child(stat_pill(
                                        "Spread",
                                        spread_text,
                                        text,
                                        muted,
                                        card_bg,
                                        border,
                                    ))
                                    .child(stat_pill(
                                        "Best Ask",
                                        best_ask.map_or("—".to_owned(), |v| {
                                            format!("${}", fmt_price(v))
                                        }),
                                        down,
                                        muted,
                                        card_bg,
                                        border,
                                    ))
                                    .child(stat_pill(
                                        "Imbalance",
                                        format!("B {bid_share:.1}% / A {ask_share:.1}%"),
                                        if bid_share >= ask_share { up } else { down },
                                        muted,
                                        card_bg,
                                        border,
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(toolbar_button(
                                "toggle-mode",
                                mode_label,
                                self.value_mode == DepthValueMode::Notional,
                                ui,
                                cx.listener(Self::toggle_mode),
                            ))
                            .child(toolbar_button(
                                "toggle-mirror",
                                mirror_label,
                                self.mirror_hover,
                                ui,
                                cx.listener(Self::toggle_mirror),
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
            // Main depth chart canvas.
            .child(div().flex_1().w_full().min_h_0().child(self.chart.clone()))
            // Footer with imbalance bar and live hover readout.
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(16.0))
                    .py(px(7.0))
                    .bg(header_bg)
                    .border_t_1()
                    .border_color(border)
                    .child(footer_content)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(up)
                                    .child(format!("{bid_share:.1}%")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .w(px(110.0))
                                    .h(px(6.0))
                                    .rounded(px(3.0))
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative((bid_share / 100.0) as f32))
                                            .bg(up),
                                    )
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative((ask_share / 100.0) as f32))
                                            .bg(down),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(down)
                                    .child(format!("{ask_share:.1}%")),
                            ),
                    ),
            )
    }
}

fn next_unit(state: &mut u64) -> f64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    ((*state >> 33) as f64) / ((1_u64 << 31) as f64)
}

fn build_synthetic_order_book() -> (Vec<DepthLevel>, Vec<DepthLevel>) {
    let mid = 64_250.0_f64;
    let half_spread = 3.5_f64;
    let step = 4.5_f64;
    let levels = 48usize;
    let mut rng = 0x5EED_D397_u64;

    let mut bids = Vec::with_capacity(levels);
    let mut asks = Vec::with_capacity(levels);

    for i in 0..levels {
        let i_f = i as f64;
        let bid_price = ((mid - half_spread - i_f * step) * 100.0).round() / 100.0;
        let ask_price = ((mid + half_spread + i_f * step) * 100.0).round() / 100.0;

        // Resting size tapers gently near the touch with periodic institutional liquidity walls.
        let base_bid = 0.8 + 0.08 * i_f + next_unit(&mut rng) * 1.4;
        let bid_wall = match i {
            11 => 16.5,
            24 => 22.0,
            37 => 18.0,
            _ => 0.0,
        };
        let bid_qty = ((base_bid + bid_wall) * 100.0).round() / 100.0;

        let base_ask = 0.75 + 0.075 * i_f + next_unit(&mut rng) * 1.3;
        let ask_wall = match i {
            9 => 13.0,
            22 => 20.5,
            35 => 15.5,
            _ => 0.0,
        };
        let ask_qty = ((base_ask + ask_wall) * 100.0).round() / 100.0;

        bids.push(DepthLevel::new(bid_price, bid_qty));
        asks.push(DepthLevel::new(ask_price, ask_qty));
    }

    (bids, asks)
}

fn main() {
    gpui_kit::application().run(|cx: &mut App| {
        gpui_kit::init(cx);
        cx.activate(true);

        let bounds = Bounds::centered(None, size(px(1140.0), px(680.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart-charts · orderbook_depth".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(OrderBookDepthView::new))
            .detach_and_log_err(cx);
    });
}

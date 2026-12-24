//! Full 4-crate showcase example combining `gpui-klinechart-core`,
//! `gpui-klinechart`, `gpui-klinechart-indicators`, and
//! `gpui-klinechart-overlays`.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-overlays --example full_kline`

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::core::Bar;
use gpui_klinechart::{
    ChartStyle, Color, KLineChart, PaneId, PointerAction, PointerEventKind, TrendPalette,
};
use gpui_klinechart_indicators::{Boll, IndicatorOverlayController, Rsi, Volume};
use gpui_klinechart_overlays::{
    BackgroundBand, BackgroundBandsPrimitive, BandFillPrimitive, BandFillSpec, BarMark,
    ExecutionMark, LegendPrimitive, MarkPosition, MarkShape, MarksPrimitive, OrderLine,
    PositionLine, ShapeAnchor, ShapeEntity, ShapeKind, ShapeStyle, ShapesInteractionHelper,
    ShapesPrimitive, TimescaleMark, TradeSide, TradingHit, TradingPrimitive, WatermarkLine,
    WatermarkPrimitive,
};

struct FullShowcaseView {
    chart: Entity<KLineChart>,
    indicators: IndicatorOverlayController,
    trading: Rc<RefCell<TradingPrimitive>>,
    open_ref: f64,
    dark: bool,
    red_up: bool,
    rng: u64,
    ticks_in_bar: u32,
    _task: Task<()>,
}

impl FullShowcaseView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut rng = 0x1234_5678_9abc_def0_u64;
        let bars = build_bars(&mut rng, 180);
        let open_ref = bars.first().map_or(104.0, |b| b.open);

        // Subtle single session window shading so candlesticks remain the clear focal point.
        let bands = Rc::new(RefCell::new(BackgroundBandsPrimitive::new()));
        bands
            .borrow_mut()
            .try_set_bands(&[BackgroundBand::new(
                bars[56].timestamp,
                bars[104].timestamp,
                Color::rgba(0x58, 0xa6, 0xff, 16),
            )])
            .expect("valid background bands");

        let watermark = Rc::new(RefCell::new(WatermarkPrimitive::new()));
        watermark
            .borrow_mut()
            .try_set_lines(vec![
                WatermarkLine::new("BTCUSDT · 5m", 32.0),
                WatermarkLine::new("gpui-klinechart", 13.0),
            ])
            .expect("valid watermark lines");

        // Locate true swing points so bar marks point accurately at a dip and rally.
        let buy_idx = (70..118)
            .min_by(|&a, &b| bars[a].low.total_cmp(&bars[b].low))
            .unwrap_or(95);
        let tp_idx = (122..156)
            .max_by(|&a, &b| bars[a].high.total_cmp(&bars[b].high))
            .unwrap_or(142);

        let marks = Rc::new(RefCell::new(
            MarksPrimitive::try_new(PaneId::Main).expect("valid pane"),
        ));
        marks
            .borrow_mut()
            .try_set_bar_marks(vec![
                BarMark {
                    id: "sig:1".to_owned(),
                    timestamp: bars[buy_idx].timestamp,
                    position: MarkPosition::BelowBar,
                    shape: MarkShape::ArrowUp,
                    color: None,
                    size: 10.0,
                    text: Some("BUY".to_owned()),
                    tooltip: None,
                },
                BarMark {
                    id: "sig:2".to_owned(),
                    timestamp: bars[tp_idx].timestamp,
                    position: MarkPosition::AboveBar,
                    shape: MarkShape::ArrowDown,
                    color: None,
                    size: 10.0,
                    text: Some("TP".to_owned()),
                    tooltip: None,
                },
            ])
            .expect("valid bar marks");
        marks
            .borrow_mut()
            .try_set_timescale_marks(vec![
                TimescaleMark {
                    id: "evt:fomc".to_owned(),
                    timestamp: bars[84].timestamp,
                    label: "F".to_owned(),
                    color: None,
                    tooltip: Some("FOMC".to_owned()),
                    priority: 5,
                },
                TimescaleMark {
                    id: "evt:cpi".to_owned(),
                    timestamp: bars[144].timestamp,
                    label: "C".to_owned(),
                    color: None,
                    tooltip: Some("CPI".to_owned()),
                    priority: 3,
                },
            ])
            .expect("valid timescale marks");

        // Single clean trendline on the left/mid rally — zero overlap with right-side orders.
        let trend_start = (12..44)
            .min_by(|&a, &b| bars[a].low.total_cmp(&bars[b].low))
            .unwrap_or(24);
        let trend_end = (50..88)
            .max_by(|&a, &b| bars[a].high.total_cmp(&bars[b].high))
            .unwrap_or(68);
        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).expect("valid pane"),
        ));
        {
            let mut s = shapes.borrow_mut();
            let mut trend = ShapeEntity::new(ShapeKind::TrendLine {
                start: ShapeAnchor::new(bars[trend_start].timestamp, bars[trend_start].low),
                end: ShapeAnchor::new(bars[trend_end].timestamp, bars[trend_end].high),
                extend_left: false,
                extend_right: false,
                show_stats: false,
            });
            trend.style = ShapeStyle::default()
                .with_color(Color::from_rgb_hex(0x38bdf8))
                .with_width(1.75);
            s.try_add(trend).expect("valid trendline");
        }

        // Well-spaced position and take-profit order so right-axis tags never crowd the last price.
        let trading = Rc::new(RefCell::new(TradingPrimitive::new()));
        let last_close = bars.last().expect("non-empty bars").close;
        let entry_price = last_close - 2.6;
        let tp_price = last_close + 2.8;
        {
            let mut t = trading.borrow_mut();
            t.try_upsert_position(
                PositionLine::new("POS:BTC:1", TradeSide::Buy, entry_price)
                    .with_quantity_text("0.50 BTC")
                    .with_pnl_text("+612.40")
                    .with_closable(true)
                    .with_reversible(true),
            )
            .expect("valid position");
            t.try_upsert_order(
                OrderLine::new("ORD:BTC:TP", TradeSide::Sell, tp_price)
                    .with_quantity_text("0.50")
                    .with_label("TP LMT")
                    .with_draggable(true)
                    .with_cancellable(true),
            )
            .expect("valid order");
            t.try_set_executions(vec![
                ExecutionMark::new("EXEC:1", bars[162].timestamp, TradeSide::Buy, entry_price)
                    .with_quantity_text("0.50"),
            ])
            .expect("valid execution");
        }

        let band_fill = Rc::new(RefCell::new(
            BandFillPrimitive::try_new(PaneId::Main).expect("valid pane"),
        ));

        let main_legend = Rc::new(RefCell::new(LegendPrimitive::new()));
        main_legend
            .borrow_mut()
            .set_title(Some("BTCUSDT · 5m".to_owned()));
        let vol_legend = Rc::new(RefCell::new(
            LegendPrimitive::try_new(PaneId::named("volume")).expect("valid volume pane"),
        ));
        let rsi_legend = Rc::new(RefCell::new(
            LegendPrimitive::try_new(PaneId::named("rsi")).expect("valid rsi pane"),
        ));

        let helper = Rc::new(RefCell::new(ShapesInteractionHelper::new()));
        let mut indicators = IndicatorOverlayController::new();
        let chart = cx.new(|_| KLineChart::new());

        let shapes_cb = shapes.clone();
        let helper_cb = helper.clone();
        let trading_cb = trading.clone();
        chart.update(cx, |chart, cx| {
            chart
                .try_set_bars(&bars, 0.08, cx)
                .expect("demo bars are valid");

            let boll_id = indicators
                .try_add_indicator(
                    chart,
                    Box::new(Boll::new(20, 2.0).expect("valid boll")),
                    PaneId::Main,
                    cx,
                )
                .expect("add boll");
            let boll_up = indicators.series_id(boll_id, "upper").expect("boll upper");
            let boll_lo = indicators.series_id(boll_id, "lower").expect("boll lower");
            band_fill.borrow_mut().add(BandFillSpec::uniform(
                boll_up,
                boll_lo,
                Color::rgba(0x38, 0xbd, 0xf8, 18),
            ));

            indicators
                .try_add_indicator(chart, Box::new(Volume::new()), PaneId::named("volume"), cx)
                .expect("add volume");
            indicators
                .try_add_indicator(
                    chart,
                    Box::new(Rsi::new(14).expect("valid rsi")),
                    PaneId::named("rsi"),
                    cx,
                )
                .expect("add rsi");
            chart
                .try_set_pane_range(&PaneId::named("rsi"), 0.0, 100.0, cx)
                .expect("fix rsi 0..100");
            chart
                .try_set_pane_weight(&PaneId::Main, 0.62, cx)
                .expect("main pane weight");
            chart
                .try_set_pane_weight(&PaneId::named("volume"), 0.19, cx)
                .expect("volume pane weight");
            chart
                .try_set_pane_weight(&PaneId::named("rsi"), 0.19, cx)
                .expect("rsi pane weight");

            // Give the right edge breathing room so order/position cards sit cleanly beside candles.
            let _ = chart.try_set_right_offset(12.0, cx);

            chart.try_add_primitive(Box::new(bands), cx).unwrap();
            chart.try_add_primitive(Box::new(watermark), cx).unwrap();
            chart.try_add_primitive(Box::new(band_fill), cx).unwrap();
            chart.try_add_primitive(Box::new(marks), cx).unwrap();
            chart.try_add_primitive(Box::new(shapes), cx).unwrap();
            chart
                .try_add_primitive(Box::new(trading.clone()), cx)
                .unwrap();
            chart.try_add_primitive(Box::new(main_legend), cx).unwrap();
            chart.try_add_primitive(Box::new(vol_legend), cx).unwrap();
            chart.try_add_primitive(Box::new(rsi_legend), cx).unwrap();

            chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                if ev.kind == PointerEventKind::Down
                    && let Some((_, ref hit)) = ev.hit
                    && let Some(th) = TradingHit::parse(hit)
                {
                    match th {
                        TradingHit::OrderCancel(id) => {
                            trading_cb.borrow_mut().remove_order(id);
                            return PointerAction::Consume;
                        }
                        TradingHit::PositionClose(id) => {
                            trading_cb.borrow_mut().remove_position(id);
                            return PointerAction::Consume;
                        }
                        _ => {}
                    }
                }
                let mut s = shapes_cb.borrow_mut();
                helper_cb.borrow_mut().handle_pointer_event(ev, &mut s)
            })));
        });

        let _task = cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(220))
                    .await;
                if weak.update(cx, |this, cx| this.tick(cx)).is_err() {
                    break;
                }
            }
        });

        Self {
            chart,
            indicators,
            trading,
            open_ref,
            dark: true,
            red_up: false,
            rng,
            ticks_in_bar: 0,
            _task,
        }
    }

    fn toggle_theme(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        let style = build_chart_style(self.dark, self.red_up);
        self.chart.update(cx, |chart, cx| {
            chart.try_set_style(style, cx).expect("valid chart style");
        });
        cx.notify();
    }

    fn toggle_trend(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.red_up = !self.red_up;
        let style = build_chart_style(self.dark, self.red_up);
        self.chart.update(cx, |chart, cx| {
            chart.try_set_style(style, cx).expect("valid chart style");
        });
        cx.notify();
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.ticks_in_bar += 1;
        let Some(last) = self.chart.read(cx).last_bar() else {
            return;
        };
        let bar = if self.ticks_in_bar >= 12 {
            self.ticks_in_bar = 0;
            let open = last.close;
            let close = (open + next_rand(&mut self.rng) * 0.6).clamp(90.0, 125.0);
            Bar::new(
                last.timestamp + 300_000,
                open,
                open.max(close) + 0.25,
                open.min(close) - 0.25,
                close,
                150.0,
            )
            .expect("valid new bar")
        } else {
            let close = (last.close + next_rand(&mut self.rng) * 0.5).clamp(90.0, 125.0);
            Bar::new(
                last.timestamp,
                last.open,
                last.high.max(close),
                last.low.min(close),
                close,
                last.volume + 18.0,
            )
            .expect("valid tail bar")
        };

        let _ = &self.trading;
        self.chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                chart.try_upsert_last(bar, cx).expect("upsert bar");
                self.indicators
                    .try_sync_into(chart, cx)
                    .expect("two-phase indicator sync");
            });
        });
        cx.notify();
    }
}

impl Render for FullShowcaseView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.chart.read(cx).style().clone();
        let last_close = self
            .chart
            .read(cx)
            .last_bar()
            .map_or(self.open_ref, |b| b.close);
        let pct = (last_close - self.open_ref) / self.open_ref.max(1e-9) * 100.0;
        let palette = current_palette(self.dark, self.red_up);
        let change_color = rgba(palette.for_change(pct).to_rgba_u32());

        let (header_bg, btn_bg, badge_bg) = if self.dark {
            (
                rgba(Color::from_rgb_hex(0x131922).to_rgba_u32()),
                rgba(Color::from_rgb_hex(0x1b2330).to_rgba_u32()),
                rgba(Color::from_rgb_hex(0x232d3b).to_rgba_u32()),
            )
        } else {
            (
                rgba(Color::from_rgb_hex(0xf8fafc).to_rgba_u32()),
                rgba(Color::from_rgb_hex(0xffffff).to_rgba_u32()),
                rgba(Color::from_rgb_hex(0xe2e8f0).to_rgba_u32()),
            )
        };
        let bg = rgba(style.background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());
        let muted = rgba(style.muted_text.to_rgba_u32());

        let theme_label = if self.dark { "Light" } else { "Dark" };
        let trend_label = if self.red_up {
            "Trend: Red↑"
        } else {
            "Trend: Green↑"
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(bg)
            .text_color(text)
            .child(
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
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(14.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("BTC / USDT"),
                            )
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.5))
                                    .rounded(px(4.0))
                                    .bg(badge_bg)
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child("5m"),
                            )
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(change_color)
                                    .child(format!("{last_close:.2}")),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(change_color)
                                    .child(format!("{pct:+.2}%")),
                            )
                            .child(
                                div()
                                    .pl(px(6.0))
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child("BOLL + Cloud · Volume · RSI(14) · Drawings · Trading"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("toggle-trend")
                                    .test_support()
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .border_1()
                                    .border_color(border)
                                    .bg(btn_bg)
                                    .text_size(px(12.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(Self::toggle_trend))
                                    .child(trend_label),
                            )
                            .child(
                                div()
                                    .id("toggle-theme")
                                    .test_support()
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .border_1()
                                    .border_color(border)
                                    .bg(btn_bg)
                                    .text_size(px(12.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(Self::toggle_theme))
                                    .child(theme_label),
                            ),
                    ),
            )
            .child(
                div()
                    .id("chart-host")
                    .test_support()
                    .flex_1()
                    .w_full()
                    .child(self.chart.clone()),
            )
    }
}

fn current_palette(dark: bool, red_up: bool) -> TrendPalette {
    match (dark, red_up) {
        (true, false) => TrendPalette::green_up_dark(),
        (true, true) => TrendPalette::red_up_dark(),
        (false, false) => TrendPalette::green_up_light(),
        (false, true) => TrendPalette::red_up_light(),
    }
}

fn build_chart_style(dark: bool, red_up: bool) -> ChartStyle {
    let base = if dark {
        ChartStyle::dark()
    } else {
        ChartStyle::light()
    };
    base.with_trend_palette(current_palette(dark, red_up))
}

fn build_bars(rng: &mut u64, count: usize) -> Vec<Bar> {
    let start_ts = 1_764_518_400_000_i64;
    let mut price = 104.0_f64;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let open = price;
        let close = (open + next_rand(rng) * 1.1).clamp(92.0, 122.0);
        let high = open.max(close) + (next_rand(rng).abs() * 0.7 + 0.15);
        let low = open.min(close) - (next_rand(rng).abs() * 0.7 + 0.15);
        let volume = 500.0 + next_rand(rng).abs() * 1_800.0;
        out.push(
            Bar::new(
                start_ts + i as i64 * 300_000,
                open,
                high,
                low,
                close,
                volume,
            )
            .unwrap(),
        );
        price = close;
    }
    out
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

        let bounds = Bounds::centered(None, size(px(1200.0), px(760.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart · full_kline (4-crate showcase)".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(FullShowcaseView::new))
            .detach_and_log_err(cx);
    });
}

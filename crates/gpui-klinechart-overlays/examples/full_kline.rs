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
use gpui_klinechart_indicators::{Boll, IndicatorOverlayController, Rsi, Sma, Volume};
use gpui_klinechart_overlays::{
    BackgroundBand, BackgroundBandsPrimitive, BarMark, ExecutionMark, LegendPrimitive,
    MarkPosition, MarkShape, MarksPrimitive, OrderLine, PositionLine, PriceLinePrimitive,
    PriceLineSpec, ShapeAnchor, ShapeEntity, ShapeKind, ShapesInteractionHelper, ShapesPrimitive,
    TimescaleMark, TradeSide, TradingHit, TradingPrimitive, WatermarkLine, WatermarkPrimitive,
};

struct FullShowcaseView {
    chart: Entity<KLineChart>,
    indicators: IndicatorOverlayController,
    trading: Rc<RefCell<TradingPrimitive>>,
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

        let bands = Rc::new(RefCell::new(BackgroundBandsPrimitive::new()));
        bands
            .borrow_mut()
            .try_set_bands(&[
                BackgroundBand::new(
                    bars[20].timestamp,
                    bars[50].timestamp,
                    Color::rgba(0x58, 0xa6, 0xff, 24),
                ),
                BackgroundBand::new(
                    bars[100].timestamp,
                    bars[135].timestamp,
                    Color::rgba(0x26, 0xa6, 0x9a, 20),
                ),
            ])
            .expect("valid background bands");

        let watermark = Rc::new(RefCell::new(WatermarkPrimitive::new()));
        watermark
            .borrow_mut()
            .try_set_lines(vec![
                WatermarkLine::new("BTCUSDT · 5m", 34.0),
                WatermarkLine::new("gpui-klinechart 4-crate showcase", 14.0),
            ])
            .expect("valid watermark lines");

        let price_lines = Rc::new(RefCell::new(
            PriceLinePrimitive::try_new(PaneId::Main).expect("valid pane"),
        ));
        let mut alert = PriceLineSpec::new(bars[140].close + 2.5);
        alert.label = Some("Alert".to_owned());
        price_lines
            .borrow_mut()
            .try_add(alert)
            .expect("valid price line");

        let marks = Rc::new(RefCell::new(
            MarksPrimitive::try_new(PaneId::Main).expect("valid pane"),
        ));
        marks
            .borrow_mut()
            .try_set_bar_marks(vec![
                BarMark {
                    id: "sig:1".to_owned(),
                    timestamp: bars[110].timestamp,
                    position: MarkPosition::BelowBar,
                    shape: MarkShape::ArrowUp,
                    color: None,
                    size: 10.0,
                    text: Some("BUY".to_owned()),
                    tooltip: None,
                },
                BarMark {
                    id: "sig:2".to_owned(),
                    timestamp: bars[150].timestamp,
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
                    timestamp: bars[90].timestamp,
                    label: "F".to_owned(),
                    color: None,
                    tooltip: Some("FOMC".to_owned()),
                    priority: 5,
                },
                TimescaleMark {
                    id: "evt:cpi".to_owned(),
                    timestamp: bars[145].timestamp,
                    label: "C".to_owned(),
                    color: None,
                    tooltip: Some("CPI".to_owned()),
                    priority: 3,
                },
            ])
            .expect("valid timescale marks");

        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).expect("valid pane"),
        ));
        {
            let mut s = shapes.borrow_mut();
            s.try_add(ShapeEntity::new(ShapeKind::TrendLine {
                start: ShapeAnchor::new(bars[95].timestamp, bars[95].low),
                end: ShapeAnchor::new(bars[160].timestamp, bars[160].high),
                extend_left: false,
                extend_right: true,
                show_stats: false,
            }))
            .expect("valid trendline");
            s.try_add(ShapeEntity::new(ShapeKind::Rect {
                start: ShapeAnchor::new(bars[125].timestamp, bars[125].low - 0.5),
                end: ShapeAnchor::new(bars[145].timestamp, bars[145].high + 0.5),
                fill_color: None,
                border_color: None,
                border_width: 1.0,
            }))
            .expect("valid rect");
        }

        let trading = Rc::new(RefCell::new(TradingPrimitive::new()));
        let last_close = bars.last().expect("non-empty bars").close;
        {
            let mut t = trading.borrow_mut();
            t.try_upsert_position(
                PositionLine::new("POS:BTC:1", TradeSide::Buy, last_close - 1.2)
                    .with_quantity_text("0.50 BTC")
                    .with_pnl_text("+612.40")
                    .with_closable(true)
                    .with_reversible(true),
            )
            .expect("valid position");
            t.try_upsert_order(
                OrderLine::new("ORD:BTC:TP", TradeSide::Sell, last_close + 2.0)
                    .with_quantity_text("0.50")
                    .with_label("TP LMT")
                    .with_draggable(true)
                    .with_cancellable(true),
            )
            .expect("valid order");
            t.try_set_executions(vec![
                ExecutionMark::new(
                    "EXEC:1",
                    bars[165].timestamp,
                    TradeSide::Buy,
                    last_close - 1.2,
                )
                .with_quantity_text("0.50"),
            ])
            .expect("valid execution");
        }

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

            indicators
                .try_add_indicator(
                    chart,
                    Box::new(Sma::new(10).expect("valid sma")),
                    PaneId::Main,
                    cx,
                )
                .expect("add sma");
            indicators
                .try_add_indicator(
                    chart,
                    Box::new(Boll::new(20, 2.0).expect("valid boll")),
                    PaneId::Main,
                    cx,
                )
                .expect("add boll");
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

            chart.try_add_primitive(Box::new(bands), cx).unwrap();
            chart.try_add_primitive(Box::new(watermark), cx).unwrap();
            chart.try_add_primitive(Box::new(price_lines), cx).unwrap();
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
            dark: true,
            red_up: false,
            rng,
            ticks_in_bar: 0,
            _task,
        }
    }

    fn toggle_theme(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        let style = build_chart_style(self.dark, self.red_up);
        self.chart.update(cx, |chart, cx| {
            chart.try_set_style(style, cx).expect("valid chart style");
        });
        cx.notify();
    }

    fn toggle_trend(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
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
    }
}

impl Render for FullShowcaseView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.chart.read(cx).style().clone();
        let bg = rgba(style.background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());
        let theme_label = if self.dark {
            "Switch to Light Theme"
        } else {
            "Switch to Dark Theme"
        };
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
                    .px(px(14.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(border)
                    .child("gpui-klinechart · Full 4-Crate Showcase (Drag shapes, click X on order/pos)")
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
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(border)
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(Self::toggle_trend),
                                    )
                                    .child(trend_label),
                            )
                            .child(
                                div()
                                    .id("toggle-theme")
                                    .test_support()
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(border)
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(Self::toggle_theme),
                                    )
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

fn build_chart_style(dark: bool, red_up: bool) -> ChartStyle {
    let base = if dark {
        ChartStyle::dark()
    } else {
        ChartStyle::light()
    };
    let palette = match (dark, red_up) {
        (true, false) => TrendPalette::green_up_dark(),
        (true, true) => TrendPalette::red_up_dark(),
        (false, false) => TrendPalette::green_up_light(),
        (false, true) => TrendPalette::red_up_light(),
    };
    base.with_trend_palette(palette)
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

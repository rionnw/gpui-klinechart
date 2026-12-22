//! Pure host-side bar replay workbench demonstrating incremental playback with
//! `KLineChart::batch`, `try_append`, `try_set_bars`, `IndicatorOverlayController`,
//! and `LegendPrimitive` (no replay controller lives inside library crates).
//!
//! Run with:
//! `cargo run -p gpui-klinechart-overlays --example bar_replay`

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::core::Bar;
use gpui_klinechart::{ChartStyle, KLineChart, PaneId, TrendPalette};
use gpui_klinechart_indicators::{Boll, Ema, IndicatorOverlayController, Rsi, Volume};
use gpui_klinechart_overlays::LegendPrimitive;

const START_TS_MS: i64 = 1_764_518_400_000;
const STEP_5M_MS: i64 = 300_000;
const TOTAL_BARS: usize = 240;
const INITIAL_BARS: usize = 80;
const SPEEDS: &[(u32, &str)] = &[(4, "1x"), (2, "2x"), (1, "4x")];

struct BarReplayView {
    archive: Vec<Bar>,
    cursor: usize,
    playing: bool,
    speed_idx: usize,
    tick_count: u32,
    dark: bool,
    red_up: bool,
    chart: Entity<KLineChart>,
    indicators: IndicatorOverlayController,
    _task: Task<()>,
}

impl BarReplayView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut rng = 0x5eed_ba12_0000_0240_u64;
        let archive = build_bars(&mut rng, TOTAL_BARS);

        let main_legend = Rc::new(RefCell::new(LegendPrimitive::new()));
        main_legend
            .borrow_mut()
            .set_title(Some("ETHUSDT · 5m Replay".to_owned()));
        let vol_legend = Rc::new(RefCell::new(
            LegendPrimitive::try_new(PaneId::named("volume")).expect("valid volume pane"),
        ));
        let rsi_legend = Rc::new(RefCell::new(
            LegendPrimitive::try_new(PaneId::named("rsi")).expect("valid rsi pane"),
        ));

        let chart = cx.new(|_| KLineChart::new());
        let mut indicators = IndicatorOverlayController::new();
        chart.update(cx, |chart, cx| {
            chart
                .try_set_bars(&archive[..INITIAL_BARS], 0.08, cx)
                .expect("valid initial replay bars");

            indicators
                .try_add_indicator(
                    chart,
                    Box::new(Ema::new(20).expect("valid ema")),
                    PaneId::Main,
                    cx,
                )
                .expect("add ema");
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

            chart.try_add_primitive(Box::new(main_legend), cx).unwrap();
            chart.try_add_primitive(Box::new(vol_legend), cx).unwrap();
            chart.try_add_primitive(Box::new(rsi_legend), cx).unwrap();
            chart.fit_content(cx);
        });

        let _task = cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                if weak.update(cx, |this, cx| this.on_timer_tick(cx)).is_err() {
                    break;
                }
            }
        });

        Self {
            archive,
            cursor: INITIAL_BARS,
            playing: false,
            speed_idx: 0,
            tick_count: 0,
            dark: true,
            red_up: false,
            chart,
            indicators,
            _task,
        }
    }

    fn on_timer_tick(&mut self, cx: &mut Context<Self>) {
        if !self.playing {
            return;
        }
        self.tick_count = self.tick_count.saturating_add(1);
        let interval_ticks = SPEEDS[self.speed_idx].0;
        if self.tick_count < interval_ticks {
            return;
        }
        self.tick_count = 0;
        self.advance(1, cx);
        if self.cursor >= self.archive.len() {
            self.playing = false;
            cx.notify();
        }
    }

    fn advance(&mut self, count: usize, cx: &mut Context<Self>) {
        let next_cursor = self.cursor.saturating_add(count).min(self.archive.len());
        if next_cursor == self.cursor {
            return;
        }
        let slice = &self.archive[self.cursor..next_cursor];
        self.cursor = next_cursor;
        self.chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                for &bar in slice {
                    chart.try_append(bar, cx).expect("append replay bar");
                }
                self.indicators
                    .try_sync_into(chart, cx)
                    .expect("sync indicators after replay append");
            });
        });
        cx.notify();
    }

    fn toggle_play(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.cursor >= self.archive.len() {
            self.reset_inner(cx);
        }
        self.playing = !self.playing;
        self.tick_count = 0;
        cx.notify();
    }

    fn step_1(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.playing = false;
        self.advance(1, cx);
    }

    fn step_5(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.playing = false;
        self.advance(5, cx);
    }

    fn cycle_speed(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.speed_idx = (self.speed_idx + 1) % SPEEDS.len();
        self.tick_count = 0;
        cx.notify();
    }

    fn reset_inner(&mut self, cx: &mut Context<Self>) {
        self.playing = false;
        self.tick_count = 0;
        self.cursor = INITIAL_BARS;
        let initial = &self.archive[..INITIAL_BARS];
        self.chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                chart
                    .try_set_bars(initial, 0.08, cx)
                    .expect("reset replay bars");
                self.indicators
                    .try_sync_into(chart, cx)
                    .expect("sync indicators after reset");
                chart.fit_content(cx);
            });
        });
        cx.notify();
    }

    fn reset(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.reset_inner(cx);
    }

    fn toggle_trend(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.red_up = !self.red_up;
        let style = build_chart_style(self.dark, self.red_up);
        self.chart.update(cx, |chart, cx| {
            chart.try_set_style(style, cx).expect("valid chart style");
        });
        cx.notify();
    }

    fn toggle_theme(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        let style = build_chart_style(self.dark, self.red_up);
        self.chart.update(cx, |chart, cx| {
            chart.try_set_style(style, cx).expect("valid chart style");
        });
        cx.notify();
    }
}

fn button(
    id: &'static str,
    label: &'static str,
    border: Hsla,
    text: Hsla,
    handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .px(px(9.0))
        .py(px(4.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(border)
        .text_size(px(12.0))
        .text_color(text)
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, handler)
        .child(label)
}

impl Render for BarReplayView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.chart.read(cx).style().clone();
        let bg = rgba(style.background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());
        let muted = rgba(style.muted_text.to_rgba_u32());
        let play_label = if self.playing { "Pause" } else { "Play" };
        let speed_label = SPEEDS[self.speed_idx].1;
        let trend_label = if self.red_up {
            "Trend: Red↑"
        } else {
            "Trend: Green↑"
        };
        let theme_label = if self.dark { "Light" } else { "Dark" };
        let progress = format!("{} / {}", self.cursor, self.archive.len());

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
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child("gpui-klinechart · bar_replay")
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(border)
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(progress),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(button(
                                "replay-play",
                                play_label,
                                border.into(),
                                text.into(),
                                cx.listener(Self::toggle_play),
                            ))
                            .child(button(
                                "replay-step1",
                                "Step +1",
                                border.into(),
                                text.into(),
                                cx.listener(Self::step_1),
                            ))
                            .child(button(
                                "replay-step5",
                                "Step +5",
                                border.into(),
                                text.into(),
                                cx.listener(Self::step_5),
                            ))
                            .child(button(
                                "replay-speed",
                                speed_label,
                                border.into(),
                                text.into(),
                                cx.listener(Self::cycle_speed),
                            ))
                            .child(button(
                                "replay-reset",
                                "Reset",
                                border.into(),
                                text.into(),
                                cx.listener(Self::reset),
                            ))
                            .child(button(
                                "toggle-trend",
                                trend_label,
                                border.into(),
                                text.into(),
                                cx.listener(Self::toggle_trend),
                            ))
                            .child(button(
                                "toggle-theme",
                                theme_label,
                                border.into(),
                                text.into(),
                                cx.listener(Self::toggle_theme),
                            )),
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
    let mut price = 2_650.0_f64;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let wave = (i as f64 * 0.08).sin() * 4.0;
        let open = price;
        let close = (open + next_rand(rng) * 14.0 + wave).clamp(2_480.0, 2_890.0);
        let high = open.max(close) + next_rand(rng).abs() * 8.0 + 1.5;
        let low = (open.min(close) - next_rand(rng).abs() * 8.0 - 1.5).max(1.0);
        let volume = 400.0 + next_rand(rng).abs() * 1_600.0;
        out.push(
            Bar::new(
                START_TS_MS + i as i64 * STEP_5M_MS,
                open,
                high,
                low,
                close,
                volume,
            )
            .expect("valid replay bar"),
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
                title: Some("gpui-klinechart · bar_replay".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(BarReplayView::new))
            .detach_and_log_err(cx);
    });
}

//! Focused sub-second millisecond tick stream showcase.
//!
//! Demonstrates:
//! - Live simulated `500ms` / `100ms` bar streams driven by a `100ms` timer
//!   using `try_upsert_last` tail updates.
//! - Uniform `HH:MM:SS.mmm` time-axis ticks and crosshair timestamp labels.
//! - Live millisecond bar countdown via `KLineChart::set_last_price_subtitle`.
//! - [`LegendPrimitive`] tracking live OHLCV updates with play/pause and
//!   dark/light atomic theme switching.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-overlays --example subsecond_ticks`

use std::time::Duration;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::core::Bar;
use gpui_klinechart::{ChartStyle, KLineChart};
use gpui_klinechart_overlays::LegendPrimitive;

const START_TS_MS: i64 = 1_764_518_400_000; // 2025-11-30 16:00:00.000 UTC
const INITIAL_BARS: usize = 140;
const TICK_STEP_MS: i64 = 100;

struct SubsecondTicksView {
    chart: Entity<KLineChart>,
    bar_interval_ms: i64,
    ticks_per_bar: u32,
    tick_in_bar: u32,
    playing: bool,
    dark: bool,
    last_bar: Bar,
    rng: u64,
    _task: Task<()>,
}

impl SubsecondTicksView {
    fn new(cx: &mut Context<Self>) -> Self {
        let bar_interval_ms = 500_i64;
        let ticks_per_bar = 5_u32;
        let mut rng = 0x50b5_ec0d_cafe_2026_u64;
        let bars = build_bars(&mut rng, START_TS_MS, bar_interval_ms, INITIAL_BARS);
        let last_bar = *bars.last().expect("non-empty bars");

        let chart = cx.new(|_| KLineChart::new());
        cx.observe(&chart, |_, _, cx| cx.notify()).detach();
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.08, cx).expect("valid bars");
            chart.set_last_price_subtitle(Some(format_remaining(bar_interval_ms)), cx);
            let mut legend = LegendPrimitive::new();
            legend.set_title(Some("MICRO·TICK · 500ms".to_owned()));
            legend.set_show_volume(true);
            chart
                .try_add_primitive(Box::new(legend), cx)
                .expect("mount legend");
        });

        let _task = cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(TICK_STEP_MS as u64))
                    .await;
                if weak.update(cx, |this, cx| this.on_tick(cx)).is_err() {
                    break;
                }
            }
        });

        Self {
            chart,
            bar_interval_ms,
            ticks_per_bar,
            tick_in_bar: 0,
            playing: true,
            dark: true,
            last_bar,
            rng,
            _task,
        }
    }

    fn on_tick(&mut self, cx: &mut Context<Self>) {
        if !self.playing {
            return;
        }
        self.tick_in_bar += 1;
        let next_bar = if self.tick_in_bar >= self.ticks_per_bar {
            self.tick_in_bar = 0;
            let open = self.last_bar.close;
            let close = (open + next_rand(&mut self.rng) * 0.45).max(20.0);
            Bar::new(
                self.last_bar.timestamp + self.bar_interval_ms,
                open,
                open.max(close) + next_rand(&mut self.rng).abs() * 0.25,
                (open.min(close) - next_rand(&mut self.rng).abs() * 0.25).max(1.0),
                close,
                120.0 + next_rand(&mut self.rng).abs() * 200.0,
            )
            .expect("valid new bar")
        } else {
            let close = (self.last_bar.close + next_rand(&mut self.rng) * 0.30).max(20.0);
            Bar::new(
                self.last_bar.timestamp,
                self.last_bar.open,
                self.last_bar.high.max(close),
                self.last_bar.low.min(close).max(1.0),
                close,
                self.last_bar.volume + 60.0 + next_rand(&mut self.rng).abs() * 90.0,
            )
            .expect("valid forming bar")
        };
        self.last_bar = next_bar;
        let remaining_ms =
            (self.bar_interval_ms - i64::from(self.tick_in_bar) * TICK_STEP_MS).max(0);
        let subtitle = format_remaining(remaining_ms);

        self.chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                chart
                    .try_upsert_last(next_bar, cx)
                    .expect("upsert tick bar");
                chart.set_last_price_subtitle(Some(subtitle), cx);
            });
        });
    }

    fn switch_interval(&mut self, interval_ms: i64, ticks_per_bar: u32, cx: &mut Context<Self>) {
        if self.bar_interval_ms == interval_ms {
            return;
        }
        self.bar_interval_ms = interval_ms;
        self.ticks_per_bar = ticks_per_bar;
        self.tick_in_bar = 0;
        let bars = build_bars(&mut self.rng, START_TS_MS, interval_ms, INITIAL_BARS);
        self.last_bar = *bars.last().expect("non-empty bars");
        let subtitle = format_remaining(interval_ms);
        self.chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.08, cx).expect("valid bars");
                chart.set_last_price_subtitle(Some(subtitle), cx);
            });
        });
        cx.notify();
    }

    fn toggle_theme(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        let style = if self.dark {
            ChartStyle::dark()
        } else {
            ChartStyle::light()
        };
        self.chart.update(cx, |chart, cx| {
            chart.try_set_style(style, cx).expect("valid style");
        });
        cx.notify();
    }
}

impl Render for SubsecondTicksView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.chart.read(cx).style().clone();
        let bg = rgba(style.background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());
        let muted = rgba(style.muted_text.to_rgba_u32());
        let accent = rgba(style.line_style(0).color.with_alpha(52).to_rgba_u32());
        let accent_border = rgba(style.line_style(0).color.to_rgba_u32());

        let btn = |id: &'static str, label: &'static str, active: bool| {
            div()
                .id(id)
                .test_support()
                .px(px(9.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(if active { accent_border } else { border })
                .bg(if active { accent } else { bg })
                .text_size(px(11.5))
                .cursor_pointer()
                .child(label)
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
                    .gap(px(10.0))
                    .px(px(12.0))
                    .py(px(7.0))
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child("subsecond_ticks")
                            .child(div().text_size(px(11.5)).text_color(muted).child(format!(
                                "{}ms bars · 100ms tail upserts · HH:MM:SS.mmm axis",
                                self.bar_interval_ms
                            ))),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                btn(
                                    "play-pause",
                                    if self.playing { "Pause" } else { "Play" },
                                    self.playing,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.playing = !this.playing;
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                btn("tf-500ms", "500ms", self.bar_interval_ms == 500)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.switch_interval(500, 5, cx);
                                        }),
                                    ),
                            )
                            .child(
                                btn("tf-100ms", "100ms", self.bar_interval_ms == 100)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.switch_interval(100, 2, cx);
                                        }),
                                    ),
                            )
                            .child(
                                btn(
                                    "toggle-theme",
                                    if self.dark {
                                        "Theme: Dark"
                                    } else {
                                        "Theme: Light"
                                    },
                                    !self.dark,
                                )
                                .on_mouse_down(MouseButton::Left, cx.listener(Self::toggle_theme)),
                            ),
                    ),
            )
            .child(
                div()
                    .id("chart-host")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.chart.clone()),
            )
    }
}

fn format_remaining(ms: i64) -> String {
    format!("0.{:03}s", ms.clamp(0, 999))
}

fn build_bars(rng: &mut u64, start_ts_ms: i64, interval_ms: i64, count: usize) -> Vec<Bar> {
    let mut price = 100.0_f64;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let open = price;
        let close = (open + next_rand(rng) * 0.45).max(20.0);
        let high = open.max(close) + next_rand(rng).abs() * 0.25 + 0.03;
        let low = (open.min(close) - next_rand(rng).abs() * 0.25 - 0.03).max(1.0);
        let volume = 100.0 + next_rand(rng).abs() * 350.0;
        out.push(
            Bar::new(
                start_ts_ms + i as i64 * interval_ms,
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

        let bounds = Bounds::centered(None, size(px(1160.0), px(680.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart-overlays · subsecond_ticks".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(SubsecondTicksView::new))
            .detach_and_log_err(cx);
    });
}

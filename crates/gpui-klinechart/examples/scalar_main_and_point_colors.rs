//! Pure scalar main series, per-bar color overrides, dynamic per-point series
//! coloring, [`LineType::Step`], and main-series visibility toggle.
//!
//! Demonstrates:
//! - Switching between OHLC candlestick mode and pure scalar main series
//!   (`try_set_main_series`, `try_upsert_main_series_last`,
//!   `try_prepend_main_series_points`).
//! - Per-bar candle overrides via [`BarColorOverride`] (`try_set_bar_colors`,
//!   `try_set_bar_color_at`, `clear_bar_colors`) highlighting volume spikes.
//! - Per-point dynamic colors (`try_set_series_point_colors`,
//!   `try_set_series_point_color_at`) on overlay line and histogram series.
//! - [`LineType::Step`] stepped regime line on the main pane.
//! - `set_main_series_visible` to hide/show main candlesticks over overlays.
//!
//! Run with:
//! `cargo run -p gpui-klinechart --example scalar_main_and_point_colors`

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::core::{Bar, ValueSeries};
use gpui_klinechart::{
    BarColorOverride, ChartStyle, Color, HistogramStyle, KLineChart, LineStyleOverrides, LineType,
    PaneId, SeriesAppearance, SeriesId, SeriesStyle,
};

const BAR_STEP_MS: i64 = 300_000;
const START_TS_MS: i64 = 1_764_518_400_000; // 2025-11-30 16:00:00.000 UTC
const SPIKE_VOLUME: f64 = 1_800.0;

struct ScalarAndColorsView {
    chart: Entity<KLineChart>,
    bars: Vec<Bar>,
    older_bars: Vec<Bar>,
    regime_id: SeriesId,
    momentum_id: SeriesId,
    scalar_main: bool,
    scalar_prepended: bool,
    main_visible: bool,
    bar_colors_on: bool,
    step_line: bool,
    dark: bool,
    last_ts: i64,
    last_close: f64,
    rng: u64,
}

impl ScalarAndColorsView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut rng = 0x1234_abcd_5678_ef01_u64;
        let all_bars = build_bars(&mut rng, 180);
        let older_bars = all_bars[..40].to_vec();
        let bars = all_bars[40..].to_vec();
        let last = *bars.last().expect("non-empty bars");

        let (regime_series, regime_colors) = build_step_regime(&bars);
        let (mom_series, mom_colors) = build_momentum(&bars);

        let chart = cx.new(|_| KLineChart::new());
        cx.observe(&chart, |_, _, cx| cx.notify()).detach();

        let (regime_id, momentum_id) = chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.08, cx).expect("valid bars");
            chart
                .try_set_bar_colors(compute_bar_colors(&bars), cx)
                .expect("set breakout bar colors");

            let mut step_overrides = LineStyleOverrides::default();
            step_overrides.width = Some(2.0);
            step_overrides.line_type = Some(LineType::Step);
            let regime_id = chart
                .try_add_series(
                    regime_series,
                    PaneId::Main,
                    SeriesAppearance::ThemeLine {
                        palette_slot: 2,
                        overrides: step_overrides,
                    },
                    cx,
                )
                .expect("mount step regime series");
            chart
                .try_set_series_point_colors(regime_id, regime_colors, cx)
                .expect("set regime point colors");

            let momentum_id = chart
                .try_add_series(
                    mom_series,
                    PaneId::named("momentum"),
                    SeriesAppearance::Explicit(SeriesStyle::Histogram(HistogramStyle::default())),
                    cx,
                )
                .expect("mount momentum histogram");
            chart
                .try_set_series_point_colors(momentum_id, mom_colors, cx)
                .expect("set momentum point colors");

            (regime_id, momentum_id)
        });

        Self {
            chart,
            bars,
            older_bars,
            regime_id,
            momentum_id,
            scalar_main: false,
            scalar_prepended: false,
            main_visible: true,
            bar_colors_on: true,
            step_line: true,
            dark: true,
            last_ts: last.timestamp,
            last_close: last.close,
            rng,
        }
    }

    fn toggle_scalar_main(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.scalar_main = !self.scalar_main;
        self.scalar_prepended = false;
        let bars = self.bars.clone();
        let (regime_series, regime_colors) = build_step_regime(&bars);
        let (mom_series, mom_colors) = build_momentum(&bars);
        let scalar_main = self.scalar_main;
        let bar_colors_on = self.bar_colors_on;
        let regime_id = self.regime_id;
        let momentum_id = self.momentum_id;

        self.chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                if scalar_main {
                    let mut main_series = ValueSeries::new();
                    let pts: Vec<(i64, Option<f64>)> =
                        bars.iter().map(|b| (b.timestamp, Some(b.close))).collect();
                    main_series
                        .try_replace_all(&pts)
                        .expect("valid scalar main");
                    let area = chart.style().area_style();
                    chart
                        .try_set_main_series(main_series, SeriesStyle::Area(area), 0.08, cx)
                        .expect("switch to scalar area main series");
                } else {
                    chart.try_set_bars(&bars, 0.08, cx).expect("restore OHLC");
                    if bar_colors_on {
                        chart
                            .try_set_bar_colors(compute_bar_colors(&bars), cx)
                            .expect("restore bar colors");
                    }
                }
                chart
                    .try_replace_series_points(regime_id, &series_points(&regime_series), cx)
                    .expect("align regime series");
                chart
                    .try_set_series_point_colors(regime_id, regime_colors, cx)
                    .expect("restore regime colors");
                chart
                    .try_replace_series_points(momentum_id, &series_points(&mom_series), cx)
                    .expect("align momentum series");
                chart
                    .try_set_series_point_colors(momentum_id, mom_colors, cx)
                    .expect("restore momentum colors");
            });
        });
        cx.notify();
    }

    fn prepend_scalar(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.scalar_main || self.scalar_prepended {
            return;
        }
        self.scalar_prepended = true;
        let pts: Vec<(i64, Option<f64>)> = self
            .older_bars
            .iter()
            .map(|b| (b.timestamp, Some(b.close)))
            .collect();
        self.chart.update(cx, |chart, cx| {
            chart
                .try_prepend_main_series_points(&pts, cx)
                .expect("prepend scalar history");
        });
        cx.notify();
    }

    fn toggle_main_visible(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.main_visible = !self.main_visible;
        let visible = self.main_visible;
        self.chart.update(cx, |chart, cx| {
            chart.set_main_series_visible(visible, cx);
        });
        cx.notify();
    }

    fn toggle_bar_colors(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.bar_colors_on = !self.bar_colors_on;
        let on = self.bar_colors_on;
        let bars = self.bars.clone();
        self.chart.update(cx, |chart, cx| {
            if on && !chart.is_main_series_scalar() {
                chart
                    .try_set_bar_colors(compute_bar_colors(&bars), cx)
                    .expect("apply bar colors");
            } else {
                chart.clear_bar_colors(cx);
            }
        });
        cx.notify();
    }

    fn toggle_step_line(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.step_line = !self.step_line;
        let line_type = if self.step_line {
            LineType::Step
        } else {
            LineType::Simple
        };
        let regime_id = self.regime_id;
        self.chart.update(cx, |chart, cx| {
            let mut overrides = LineStyleOverrides::default();
            overrides.width = Some(2.0);
            overrides.line_type = Some(line_type);
            chart
                .try_set_series_style(
                    regime_id,
                    SeriesAppearance::ThemeLine {
                        palette_slot: 2,
                        overrides,
                    },
                    cx,
                )
                .expect("update line type");
        });
        cx.notify();
    }

    fn push_tick(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let prev_close = self.last_close;
        let open = prev_close;
        let close = (open + next_rand(&mut self.rng) * 1.5).clamp(84.0, 128.0);
        let high = open.max(close) + next_rand(&mut self.rng).abs() * 0.7 + 0.1;
        let low = open.min(close) - next_rand(&mut self.rng).abs() * 0.7 - 0.1;
        let volume = 1_200.0 + next_rand(&mut self.rng).abs() * 1_100.0;
        let ts = self.last_ts + BAR_STEP_MS;
        let bar = Bar::new(ts, open, high, low, close, volume).expect("valid bar");
        let delta = close - prev_close;
        let idx = self.bars.len();

        let mom_color = if delta >= 0.0 {
            Color::rgb(0x10, 0xb9, 0x81)
        } else {
            Color::rgb(0xef, 0x44, 0x44)
        };
        let regime_val = (close / 2.0).round() * 2.0;
        let regime_color = if close >= regime_val {
            Color::rgb(0x26, 0xa6, 0x9a)
        } else {
            Color::rgb(0xef, 0x53, 0x50)
        };

        self.bars.push(bar);
        self.last_ts = ts;
        self.last_close = close;

        let scalar_main = self.scalar_main;
        let bar_colors_on = self.bar_colors_on;
        let regime_id = self.regime_id;
        let momentum_id = self.momentum_id;
        self.chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                if scalar_main {
                    chart
                        .try_upsert_main_series_last(ts, Some(close), cx)
                        .expect("append scalar main");
                } else {
                    chart.try_append(bar, cx).expect("append bar");
                    if bar_colors_on && volume > SPIKE_VOLUME {
                        let color = if close >= open {
                            BarColorOverride::solid(Color::from_rgb_hex(0xf59e0b))
                        } else {
                            BarColorOverride::solid(Color::from_rgb_hex(0x06b6d4))
                        };
                        chart
                            .try_set_bar_color_at(idx, Some(color), cx)
                            .expect("override spike bar color");
                    }
                }
                chart
                    .try_upsert_series_last(regime_id, ts, Some(regime_val), cx)
                    .expect("append regime point");
                chart
                    .try_set_series_point_color_at(regime_id, idx, Some(regime_color), cx)
                    .expect("color regime tail");
                chart
                    .try_upsert_series_last(momentum_id, ts, Some(delta), cx)
                    .expect("append momentum point");
                chart
                    .try_set_series_point_color_at(momentum_id, idx, Some(mom_color), cx)
                    .expect("color momentum tail");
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

impl Render for ScalarAndColorsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.chart.read(cx).style().clone();
        let bg = rgba(style.background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());
        let muted = rgba(style.muted_text.to_rgba_u32());
        let accent_bg = rgba(style.line_style(0).color.with_alpha(52).to_rgba_u32());
        let accent_border = rgba(style.line_style(0).color.to_rgba_u32());

        let btn = |id: &'static str, label: &'static str, active: bool| {
            div()
                .id(id)
                .test_support()
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(if active { accent_border } else { border })
                .bg(if active { accent_bg } else { bg })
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
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .px(px(12.0))
                    .py(px(7.0))
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child("scalar_main_and_point_colors")
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child("Gold/cyan bars = volume spike overrides"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.0))
                            .child(
                                btn(
                                    "scalar-main",
                                    if self.scalar_main {
                                        "Main: Scalar Area"
                                    } else {
                                        "Main: OHLC"
                                    },
                                    self.scalar_main,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::toggle_scalar_main),
                                ),
                            )
                            .child(
                                btn(
                                    "prepend-scalar",
                                    if self.scalar_prepended {
                                        "Prepended"
                                    } else {
                                        "Prepend Scalar"
                                    },
                                    self.scalar_main && !self.scalar_prepended,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::prepend_scalar),
                                ),
                            )
                            .child(
                                btn("main-vis", "Main Visible", self.main_visible).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::toggle_main_visible),
                                ),
                            )
                            .child(
                                btn("bar-colors", "BarColors", self.bar_colors_on).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::toggle_bar_colors),
                                ),
                            )
                            .child(
                                btn(
                                    "step-line",
                                    if self.step_line {
                                        "LineType::Step"
                                    } else {
                                        "LineType::Simple"
                                    },
                                    self.step_line,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::toggle_step_line),
                                ),
                            )
                            .child(
                                btn("push-tick", "+1 Tick", false)
                                    .on_mouse_down(MouseButton::Left, cx.listener(Self::push_tick)),
                            )
                            .child(
                                btn(
                                    "theme",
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

fn series_points(series: &ValueSeries) -> Vec<(i64, Option<f64>)> {
    series
        .timestamps()
        .iter()
        .copied()
        .zip(series.values().iter().copied())
        .collect()
}

fn compute_bar_colors(bars: &[Bar]) -> Vec<Option<BarColorOverride>> {
    let gold = BarColorOverride::solid(Color::from_rgb_hex(0xf59e0b));
    let cyan = BarColorOverride::solid(Color::from_rgb_hex(0x06b6d4));
    bars.iter()
        .map(|b| {
            if b.volume > SPIKE_VOLUME {
                Some(if b.close >= b.open { gold } else { cyan })
            } else {
                None
            }
        })
        .collect()
}

fn build_step_regime(bars: &[Bar]) -> (ValueSeries, Vec<Option<Color>>) {
    let up = Color::rgb(0x26, 0xa6, 0x9a);
    let down = Color::rgb(0xef, 0x53, 0x50);
    let mut series = ValueSeries::new();
    let mut pts = Vec::with_capacity(bars.len());
    let mut colors = Vec::with_capacity(bars.len());
    for bar in bars {
        let level = (bar.close / 2.0).round() * 2.0;
        pts.push((bar.timestamp, Some(level)));
        colors.push(Some(if bar.close >= level { up } else { down }));
    }
    series.try_replace_all(&pts).expect("valid regime points");
    (series, colors)
}

fn build_momentum(bars: &[Bar]) -> (ValueSeries, Vec<Option<Color>>) {
    let up = Color::rgb(0x10, 0xb9, 0x81);
    let down = Color::rgb(0xef, 0x44, 0x44);
    let mut series = ValueSeries::new();
    let mut pts = Vec::with_capacity(bars.len());
    let mut colors = Vec::with_capacity(bars.len());
    for (i, bar) in bars.iter().enumerate() {
        let delta = if i == 0 {
            bar.close - bar.open
        } else {
            bar.close - bars[i - 1].close
        };
        pts.push((bar.timestamp, Some(delta)));
        colors.push(Some(if delta >= 0.0 { up } else { down }));
    }
    series.try_replace_all(&pts).expect("valid momentum points");
    (series, colors)
}

fn build_bars(rng: &mut u64, count: usize) -> Vec<Bar> {
    let mut price = 100.0_f64;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let open = price;
        let close = (open + next_rand(rng) * 1.4).clamp(84.0, 128.0);
        let high = open.max(close) + (next_rand(rng).abs() * 0.7 + 0.15);
        let low = open.min(close) - (next_rand(rng).abs() * 0.7 + 0.15);
        let volume = 500.0 + next_rand(rng).abs() * 1_800.0;
        out.push(
            Bar::new(
                START_TS_MS + i as i64 * BAR_STEP_MS,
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

        let bounds = Bounds::centered(None, size(px(1200.0), px(740.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart · scalar_main_and_point_colors".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(ScalarAndColorsView::new))
            .detach_and_log_err(cx);
    });
}

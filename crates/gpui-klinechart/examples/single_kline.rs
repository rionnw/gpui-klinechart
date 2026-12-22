//! GPUI example built on the reusable `KLineChart` component.
//!
//! Run with:
//! `cargo run -p gpui-klinechart --example single_kline`
//!
//! The demo simulates 90 trading days with day and night sessions. Its host
//! layer converts the selected sessions into generic view time ranges and
//! background regions, and configures a UTC+8 display offset through
//! `ChartStyleOverrides`, so the chart component stays unaware of trading
//! calendars, time zones, or night-session rules.

use std::time::Duration;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::{
    ChartStyleOverrides, Color, HistogramStyleOverrides, KLineChart, LineStyleOverrides, PaneId,
    PointShape, SeriesAppearance, SeriesId, ValueFormat,
};
use gpui_klinechart_core::{Bar, ValueSeries};

const UPDATE_INTERVAL_MS: u64 = 180;
const TICKS_PER_BAR: u32 = 16;

// Host-side session calendar used only by this example (Unix milliseconds).
const DAY_MS: i64 = 86_400_000;
const BAR_STEP_MS: i64 = 600_000;
const DEMO_DAYS: i64 = 90;
/// UTC+8 offset applied through `ChartStyleOverrides`.
const DEMO_TIME_ZONE_OFFSET_SECONDS: i64 = 8 * 3_600;
/// 2025-12-01 00:00:00.000 at UTC+8, used as the demo's day-0 start instant.
const DEMO_START_MS: i64 = 1_764_518_400_000;
const DAY_SESSION_START: i64 = (9 * 3600 + 30 * 60) * 1_000;
const DAY_SESSION_END: i64 = (15 * 3600 + 30 * 60) * 1_000;
const NIGHT_SESSION_START: i64 = 21 * 3600 * 1_000;
const NIGHT_SESSION_END: i64 = 23 * 3600 * 1_000;

struct DemoView {
    chart: Entity<KLineChart>,
    volume_series_id: SeriesId,
    ticks_in_bar: u32,
    rng: u64,
    include_night: bool,
    last_day_only: bool,
    _task: Task<()>,
}

fn sma_series(bars: &[Bar], period: usize) -> ValueSeries {
    let mut series = ValueSeries::new();
    let mut sum = 0.0;
    let mut points = Vec::with_capacity(bars.len());
    for (i, bar) in bars.iter().enumerate() {
        sum += bar.close;
        if i >= period {
            sum -= bars[i - period].close;
        }
        let val = (i + 1 >= period).then_some(sum / period as f64);
        points.push((bar.timestamp, val));
    }
    series
        .try_replace_all(&points)
        .expect("demo SMA points are sorted");
    series
}

impl DemoView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut rng = 0x5eed_cafe_1234_5678_u64;
        let bars = build_demo_bars(&mut rng);
        let include_night = true;
        let last_day_only = false;
        let days = selected_days(last_day_only);
        let view_ranges = build_view_ranges(&days, include_night);

        let mut volume_series_id = None;
        let chart = cx.new(|_| KLineChart::new());
        chart.update(cx, |chart, cx| {
            let mut style_overrides = ChartStyleOverrides::default();
            style_overrides.time_zone_offset_seconds = Some(DEMO_TIME_ZONE_OFFSET_SECONDS);
            chart
                .try_apply_style_overrides(&style_overrides, cx)
                .expect("demo style overrides are valid");
            chart
                .try_set_bars(&bars, 0.07, cx)
                .expect("demo bars are valid");
            for (slot, period) in [5usize, 10, 20].into_iter().enumerate() {
                let mut overrides = LineStyleOverrides::default();
                if slot == 0 {
                    overrides.show_points = Some(true);
                    overrides.point_radius = Some(2.0);
                    overrides.point_shape = Some(PointShape::Circle);
                }
                chart
                    .try_add_series(
                        sma_series(&bars, period),
                        PaneId::Main,
                        SeriesAppearance::ThemeLine {
                            palette_slot: slot,
                            overrides,
                        },
                        cx,
                    )
                    .expect("valid line series");
            }
            let mut vol = ValueSeries::non_negative();
            let vol_points: Vec<(i64, Option<f64>)> =
                bars.iter().map(|b| (b.timestamp, Some(b.volume))).collect();
            vol.try_replace_all(&vol_points)
                .expect("demo volume points are valid");
            let vol_pane = PaneId::named("volume");
            let sid = chart
                .try_add_series(
                    vol,
                    vol_pane.clone(),
                    SeriesAppearance::ThemeHistogram {
                        use_candle_colors: true,
                        overrides: HistogramStyleOverrides::default(),
                    },
                    cx,
                )
                .expect("valid volume histogram series");
            chart
                .try_set_pane_value_format(&vol_pane, Some(ValueFormat::volume()), cx)
                .expect("valid volume price format");
            volume_series_id = Some(sid);
            chart
                .try_set_view_time_ranges(&view_ranges, cx)
                .expect("demo session ranges are valid");
        });

        let _task = cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(UPDATE_INTERVAL_MS))
                    .await;
                let keep_running = weak.update(cx, |this, cx| this.tick(cx)).is_ok();
                if !keep_running {
                    break;
                }
            }
        });

        Self {
            chart,
            volume_series_id: volume_series_id.expect("volume series mounted"),
            ticks_in_bar: 0,
            rng,
            include_night,
            last_day_only,
            _task,
        }
    }

    fn selected_days(&self) -> Vec<i64> {
        selected_days(self.last_day_only)
    }

    fn apply_filters(&mut self, cx: &mut Context<Self>) {
        let days = self.selected_days();
        let ranges = build_view_ranges(&days, self.include_night);
        self.chart.update(cx, |chart, cx| {
            chart
                .try_set_view_time_ranges(&ranges, cx)
                .expect("demo session ranges are valid");
        });
        cx.notify();
    }

    fn toggle_night(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.include_night = !self.include_night;
        self.apply_filters(cx);
    }

    fn toggle_range(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.last_day_only = !self.last_day_only;
        self.apply_filters(cx);
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.ticks_in_bar += 1;
        let Some(last) = self.chart.read(cx).last_bar() else {
            return;
        };

        let bar = if self.ticks_in_bar >= TICKS_PER_BAR {
            self.ticks_in_bar = 0;
            let open = last.close;
            let close = (open + next_rand(&mut self.rng) * 0.6).clamp(86.0, 114.0);
            let high = open.max(close) + 0.25;
            let low = open.min(close) - 0.25;
            Bar::new(last.timestamp + BAR_STEP_MS, open, high, low, close, 120.0)
                .expect("new bar is valid")
        } else {
            let close = (last.close + next_rand(&mut self.rng) * 0.7).clamp(86.0, 114.0);
            let high = last.high.max(close);
            let low = last.low.min(close);
            let volume = last.volume + (next_rand(&mut self.rng) + 1.0) * 12.0;
            Bar::new(last.timestamp, last.open, high, low, close, volume)
                .expect("updated tail bar is valid")
        };

        let vol_id = self.volume_series_id;
        let update = self.chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                let update = chart
                    .try_upsert_last(bar, cx)
                    .expect("same or newer timestamp");
                let _ = chart.try_upsert_series_last(vol_id, bar.timestamp, Some(bar.volume), cx);
                chart
                    .try_autoscale_panes(0.07, cx)
                    .expect("demo prices produce a valid scale range");
                update
            })
        });
        if matches!(update, gpui_klinechart::core::LastUpdate::Appended(_)) {
            cx.notify();
        }
    }
}

fn selected_days(last_day_only: bool) -> Vec<i64> {
    if last_day_only {
        vec![DEMO_DAYS - 1]
    } else {
        (0..DEMO_DAYS).collect()
    }
}

fn demo_day_start(day: i64) -> i64 {
    DEMO_START_MS + day * DAY_MS
}

fn build_view_ranges(days: &[i64], include_night: bool) -> Vec<(i64, i64)> {
    let mut ranges = Vec::with_capacity(days.len() * 2);
    for (index, &day) in days.iter().enumerate() {
        let day_start = demo_day_start(day);
        ranges.push((day_start + DAY_SESSION_START, day_start + DAY_SESSION_END));
        if include_night {
            let night_end = if index + 1 == days.len() {
                i64::MAX
            } else {
                day_start + NIGHT_SESSION_END
            };
            ranges.push((day_start + NIGHT_SESSION_START, night_end));
        }
    }
    ranges
}

fn build_demo_bars(rng: &mut u64) -> Vec<Bar> {
    let mut blocks = Vec::with_capacity(DEMO_DAYS as usize * 2);
    for day in 0..DEMO_DAYS {
        let day_start = demo_day_start(day);
        blocks.push((
            day_start + DAY_SESSION_START,
            day_start + DAY_SESSION_END,
            false,
        ));
        blocks.push((
            day_start + NIGHT_SESSION_START,
            day_start + NIGHT_SESSION_END,
            true,
        ));
    }

    let mut price = 100.0_f64;
    let mut bars = Vec::new();
    for (start, end, is_night) in blocks {
        let mut timestamp = start;
        while timestamp < end {
            let drift = if is_night { -0.10 } else { 0.06 };
            let open = price;
            let close = (open + drift + next_rand(rng) * 1.1).clamp(86.0, 114.0);
            let high = open.max(close) + 0.2 + next_rand(rng).abs() * 0.9;
            let low = open.min(close) - 0.2 - next_rand(rng).abs() * 0.9;
            let volume = 400.0 + (next_rand(rng) + 1.0) * 450.0;
            bars.push(
                Bar::new(timestamp, open, high, low, close, volume).expect("demo bar is valid"),
            );
            price = close;
            timestamp += BAR_STEP_MS;
        }
    }
    bars
}

fn to_rgb(color: Color) -> Rgba {
    gpui_kit::rgb(color.to_rgba_u32() >> 8)
}

fn next_rand(state: &mut u64) -> f64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    let unit = (*state >> 11) as f64 / (1_u64 << 53) as f64;
    unit * 2.0 - 1.0
}

impl Render for DemoView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (style, view_bars, source_bars) = {
            let chart = self.chart.read(cx);
            (chart.style(), chart.view_bar_count(), chart.bar_count())
        };
        let range_label = if self.last_day_only {
            "范围: 最后 1 日".to_owned()
        } else {
            format!("范围: 全部 {DEMO_DAYS} 日")
        };
        let night_label = if self.include_night {
            "夜盘: 显示中"
        } else {
            "夜盘: 已隐藏"
        };
        let status = format!(
            "UTC+{} · 显示 {view_bars} / 原始 {source_bars} 根",
            DEMO_TIME_ZONE_OFFSET_SECONDS / 3_600
        );
        let accent = style
            .line_palette
            .first()
            .copied()
            .unwrap_or(style.up_candle);

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(to_rgb(style.background))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(to_rgb(style.border))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("toggle-range")
                                    .test_support()
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(to_rgb(style.border))
                                    .bg(if self.last_day_only {
                                        to_rgb(accent)
                                    } else {
                                        to_rgb(style.panel_background)
                                    })
                                    .text_color(to_rgb(style.text))
                                    .cursor_pointer()
                                    .child(range_label)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(Self::toggle_range),
                                    ),
                            )
                            .child(
                                div()
                                    .id("toggle-night")
                                    .test_support()
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_color(to_rgb(style.border))
                                    .bg(if self.include_night {
                                        to_rgb(accent)
                                    } else {
                                        to_rgb(style.panel_background)
                                    })
                                    .text_color(to_rgb(style.text))
                                    .cursor_pointer()
                                    .child(night_label)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(Self::toggle_night),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(to_rgb(style.muted_text))
                                    .child(status),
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

fn main() {
    gpui_kit::application().run(|cx: &mut App| {
        gpui_kit::init(cx);
        cx.activate(true);

        let bounds = Bounds::centered(None, size(px(1080.0), px(680.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart · single_kline".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(DemoView::new))
            .detach_and_log_err(cx);
    });
}

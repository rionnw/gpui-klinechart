//! Lazy history pagination (`try_prepend_bars`) and session/window filtering
//! (`try_set_view_time_ranges`) best-practice example.
//!
//! Pre-generates a 1,200-bar `5m` archive across multiple UTC days, starts with
//! the latest 180 bars, and lazily prepends older 120-bar pages when panning
//! near the left edge while syncing `Vwap`, `Ema`, `Macd`, and `Kdj` cleanly via
//! `KLineChart::batch`.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-overlays --example history_pagination`

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::core::Bar;
use gpui_klinechart::{ChartStyle, KLineChart, PaneId};
use gpui_klinechart_indicators::{Ema, IndicatorOverlayController, Kdj, Macd, Vwap};
use gpui_klinechart_overlays::LegendPrimitive;

const START_TS: i64 = 1_764_518_400_000; // exact UTC midnight-aligned boundary
const STEP_5M: i64 = 300_000;
const ARCHIVE_LEN: usize = 1_200; // 100 hours across multiple UTC days
const INITIAL_BARS: usize = 180;
const PAGE_SIZE: usize = 120;
const PREFETCH_LEFT_EDGE_BARS: f64 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ViewFilter {
    All,
    DayUtc08To16,
    Last12Hours,
}

impl ViewFilter {
    fn next(self) -> Self {
        match self {
            Self::All => Self::DayUtc08To16,
            Self::DayUtc08To16 => Self::Last12Hours,
            Self::Last12Hours => Self::All,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::All => "Filter: All",
            Self::DayUtc08To16 => "Filter: 08-16 UTC",
            Self::Last12Hours => "Filter: Last 12h",
        }
    }
}

struct HistoryPaginationView {
    archive: Vec<Bar>,
    loaded_start: usize,
    pages_loaded: usize,
    auto_load: bool,
    filter: ViewFilter,
    dark: bool,
    viewport_dirty: Rc<Cell<bool>>,
    loading: Rc<Cell<bool>>,
    chart: Entity<KLineChart>,
    indicators: IndicatorOverlayController,
}

impl HistoryPaginationView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut rng = 0xc0ff_ee12_3456_789a_u64;
        let archive = build_archive(&mut rng, ARCHIVE_LEN);
        let loaded_start = archive.len() - INITIAL_BARS;

        let chart = cx.new(|_| KLineChart::new());
        let mut indicators = IndicatorOverlayController::new();
        let viewport_dirty = Rc::new(Cell::new(false));
        let loading = Rc::new(Cell::new(false));

        let dirty_cb = viewport_dirty.clone();
        let loading_cb = loading.clone();
        chart.update(cx, |chart, cx| {
            chart
                .try_set_bars(&archive[loaded_start..], 0.08, cx)
                .expect("initial bars are valid");

            indicators
                .try_add_indicator(
                    chart,
                    Box::new(Vwap::try_with_reset_interval(86_400_000).expect("valid vwap")),
                    PaneId::Main,
                    cx,
                )
                .expect("add vwap");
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
                    Box::new(Macd::new(12, 26, 9).expect("valid macd")),
                    PaneId::named("macd"),
                    cx,
                )
                .expect("add macd");
            indicators
                .try_add_indicator(
                    chart,
                    Box::new(Kdj::new(9, 3, 3).expect("valid kdj")),
                    PaneId::named("kdj"),
                    cx,
                )
                .expect("add kdj");

            mount_legend(chart, PaneId::Main, Some("BTCUSDT · 5m"), true, cx);
            mount_legend(chart, PaneId::named("macd"), None, false, cx);
            mount_legend(chart, PaneId::named("kdj"), None, false, cx);

            chart.set_on_viewport_change(Some(Rc::new(move |_, _| {
                if !loading_cb.get() {
                    dirty_cb.set(true);
                }
            })));
        });

        cx.observe(&chart, |this, _, cx| {
            this.on_chart_notified(cx);
        })
        .detach();

        Self {
            archive,
            loaded_start,
            pages_loaded: 0,
            auto_load: true,
            filter: ViewFilter::All,
            dark: true,
            viewport_dirty,
            loading,
            chart,
            indicators,
        }
    }

    fn on_chart_notified(&mut self, cx: &mut Context<Self>) {
        if !self.viewport_dirty.replace(false) || !self.auto_load || self.loaded_start == 0 {
            return;
        }
        let near_left_edge = self
            .chart
            .read(cx)
            .visible_logical_range()
            .is_some_and(|(left, _)| left <= PREFETCH_LEFT_EDGE_BARS);
        if near_left_edge {
            self.prepend_older_page(cx);
        }
    }

    fn prepend_older_page(&mut self, cx: &mut Context<Self>) {
        if self.loaded_start == 0 || self.loading.get() {
            return;
        }
        let next_start = self.loaded_start.saturating_sub(PAGE_SIZE);
        let chunk = &self.archive[next_start..self.loaded_start];
        if chunk.is_empty() {
            return;
        }
        self.loading.set(true);
        self.chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                chart
                    .try_prepend_bars(chunk, cx)
                    .expect("older history chunk is strictly earlier");
                self.indicators
                    .try_sync_into(chart, cx)
                    .expect("rebuild indicators after prepend");
            });
        });
        self.loading.set(false);
        self.loaded_start = next_start;
        self.pages_loaded += 1;
        cx.notify();
    }

    fn apply_filter(&mut self, filter: ViewFilter, cx: &mut Context<Self>) {
        self.filter = filter;
        let ranges = build_filter_ranges(&self.archive, filter);
        self.loading.set(true);
        self.chart.update(cx, |chart, cx| match ranges {
            None => chart.clear_view_time_ranges(cx),
            Some(ref r) => chart
                .try_set_view_time_ranges(r, cx)
                .expect("valid view time ranges"),
        });
        self.loading.set(false);
        cx.notify();
    }

    fn reset(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.loaded_start = self.archive.len() - INITIAL_BARS;
        self.pages_loaded = 0;
        self.filter = ViewFilter::All;
        self.loading.set(true);
        self.chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                chart.clear_view_time_ranges(cx);
                chart
                    .try_set_bars(&self.archive[self.loaded_start..], 0.08, cx)
                    .expect("reset initial bars");
                self.indicators
                    .try_sync_into(chart, cx)
                    .expect("sync indicators after reset");
            });
        });
        self.loading.set(false);
        cx.notify();
    }

    fn toggle_auto_load(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.auto_load = !self.auto_load;
        cx.notify();
    }

    fn load_older_clicked(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.prepend_older_page(cx);
    }

    fn cycle_filter(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let next = self.filter.next();
        self.apply_filter(next, cx);
    }

    fn toggle_theme(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        let style = if self.dark {
            ChartStyle::dark()
        } else {
            ChartStyle::light()
        };
        self.chart.update(cx, |chart, cx| {
            chart.try_set_style(style, cx).expect("valid chart style");
        });
        cx.notify();
    }
}

impl Render for HistoryPaginationView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (style, bar_count, view_bar_count) = {
            let c = self.chart.read(cx);
            (c.style().clone(), c.bar_count(), c.view_bar_count())
        };
        let bg = rgba(style.background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());
        let muted = rgba(style.muted_text.to_rgba_u32());

        let btn = |id: &'static str, label: String| {
            div()
                .id(id)
                .test_support()
                .px(px(9.0))
                .py(px(4.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(border)
                .text_size(px(12.0))
                .cursor_pointer()
                .child(label)
        };

        let status = format!(
            "Loaded: {bar_count}/{} · View: {view_bar_count} · Pages: {}",
            self.archive.len(),
            self.pages_loaded
        );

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
                    .px(px(14.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child("History Pagination · Pan left to lazy-load older pages")
                            .child(div().text_size(px(12.0)).text_color(muted).child(status)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.0))
                            .child(
                                btn(
                                    "toggle-auto-load",
                                    if self.auto_load {
                                        "Auto-Load: On".to_owned()
                                    } else {
                                        "Auto-Load: Off".to_owned()
                                    },
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::toggle_auto_load),
                                ),
                            )
                            .child(
                                btn(
                                    "load-older",
                                    if self.loaded_start == 0 {
                                        "All Loaded".to_owned()
                                    } else {
                                        format!("Load Older (+{PAGE_SIZE})")
                                    },
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::load_older_clicked),
                                ),
                            )
                            .child(
                                btn("cycle-filter", self.filter.label().to_owned()).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::cycle_filter),
                                ),
                            )
                            .child(
                                btn("reset", "Reset".to_owned())
                                    .on_mouse_down(MouseButton::Left, cx.listener(Self::reset)),
                            )
                            .child(
                                btn(
                                    "toggle-theme",
                                    if self.dark {
                                        "Theme: Dark".to_owned()
                                    } else {
                                        "Theme: Light".to_owned()
                                    },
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
                    .min_h(px(0.0))
                    .w_full()
                    .child(self.chart.clone()),
            )
    }
}

fn mount_legend(
    chart: &mut KLineChart,
    pane: PaneId,
    title: Option<&str>,
    show_volume: bool,
    cx: &mut Context<KLineChart>,
) {
    let mut legend = LegendPrimitive::try_new(pane).expect("valid pane id");
    legend.set_title(title.map(ToOwned::to_owned));
    legend.set_show_volume(show_volume);
    chart
        .try_add_primitive(Box::new(legend), cx)
        .expect("mount legend");
}

fn build_filter_ranges(archive: &[Bar], filter: ViewFilter) -> Option<Vec<(i64, i64)>> {
    let first = archive.first()?.timestamp;
    let last = archive.last()?.timestamp;
    match filter {
        ViewFilter::All => None,
        ViewFilter::DayUtc08To16 => {
            let mut day = first.div_euclid(86_400_000) * 86_400_000;
            let last_day = last.div_euclid(86_400_000) * 86_400_000;
            let mut ranges = Vec::new();
            while day <= last_day {
                ranges.push((day + 8 * 3_600_000, day + 16 * 3_600_000));
                day += 86_400_000;
            }
            Some(ranges)
        }
        ViewFilter::Last12Hours => Some(vec![(last - 12 * 3_600_000, last + STEP_5M)]),
    }
}

fn build_archive(rng: &mut u64, count: usize) -> Vec<Bar> {
    let mut price = 104.0_f64;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let open = price;
        let close = (open + next_rand(rng) * 0.85).clamp(84.0, 136.0);
        let high = open.max(close) + (next_rand(rng).abs() * 0.55 + 0.12);
        let low = open.min(close) - (next_rand(rng).abs() * 0.55 + 0.12);
        let volume = 400.0 + next_rand(rng).abs() * 1_600.0;
        out.push(
            Bar::new(
                START_TS + i as i64 * STEP_5M,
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

        let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart · history_pagination".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| {
            cx.new(HistoryPaginationView::new)
        })
        .detach_and_log_err(cx);
    });
}

//! Multi-timeframe linked chart workspace example demonstrating bidirectional
//! crosshair + `LegendPrimitive` synchronization, toggleable `visible_time_range`
//! synchronization, host-side live multi-timeframe tick aggregation via
//! `KLineChart::batch`, crosshair mode sync, pane reordering, and dark/light
//! theme switching.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-overlays --example multi_chart_sync`

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::core::Bar;
use gpui_klinechart::{ChartStyle, CrosshairMode, KLineChart, PaneId};
use gpui_klinechart_indicators::{Boll, Ema, IndicatorOverlayController, Rsi, Sma, Volume};
use gpui_klinechart_overlays::LegendPrimitive;

const START_TS: i64 = 1_764_518_400_000; // exact 1-hour boundary
const STEP_5M: i64 = 300_000;
const STEP_15M: i64 = 900_000;
const STEP_1H: i64 = 3_600_000;
const INITIAL_5M_BARS: usize = 960; // 80 hours

struct SyncHub {
    syncing: bool,
    local_crosshair: [Option<i64>; 3],
    last_crosshair_source: Option<usize>,
    crosshair_dirty: bool,
    viewport_source: Option<usize>,
    last_pushed_range: [Option<(i64, i64)>; 3],
}

impl SyncHub {
    fn new() -> Self {
        Self {
            syncing: false,
            local_crosshair: [None; 3],
            last_crosshair_source: None,
            crosshair_dirty: false,
            viewport_source: None,
            last_pushed_range: [None; 3],
        }
    }

    fn active_crosshair(&self) -> Option<(usize, i64)> {
        self.last_crosshair_source
            .filter(|&i| self.local_crosshair[i].is_some())
            .or_else(|| (0..3).find(|&i| self.local_crosshair[i].is_some()))
            .and_then(|i| self.local_crosshair[i].map(|ts| (i, ts)))
    }
}

struct MultiChartSyncView {
    charts: [Entity<KLineChart>; 3],
    indicators: [IndicatorOverlayController; 3],
    hub: Rc<RefCell<SyncHub>>,
    dark: bool,
    crosshair_sync: bool,
    viewport_sync: bool,
    magnet: bool,
    volume_top: bool,
    paused: bool,
    rng: u64,
    ticks_in_5m: u32,
    _task: Task<()>,
}

impl MultiChartSyncView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut rng = 0x243f_6a88_85a3_08d3_u64;
        let bars_5m = build_5m_bars(&mut rng, INITIAL_5M_BARS);
        let bars_15m = aggregate_bars(&bars_5m, STEP_15M);
        let bars_1h = aggregate_bars(&bars_5m, STEP_1H);

        let chart_5m = cx.new(|_| KLineChart::new());
        let chart_15m = cx.new(|_| KLineChart::new());
        let chart_1h = cx.new(|_| KLineChart::new());
        let mut ind_5m = IndicatorOverlayController::new();
        let mut ind_15m = IndicatorOverlayController::new();
        let mut ind_1h = IndicatorOverlayController::new();

        // Chart 0: 5m (Main + Volume + RSI 0..100)
        chart_5m.update(cx, |chart, cx| {
            chart
                .try_set_bars(&bars_5m, 0.08, cx)
                .expect("5m bars are valid");
            ind_5m
                .try_add_indicator(chart, Box::new(Sma::new(10).unwrap()), PaneId::Main, cx)
                .expect("add 5m sma");
            ind_5m
                .try_add_indicator(chart, Box::new(Ema::new(20).unwrap()), PaneId::Main, cx)
                .expect("add 5m ema");
            ind_5m
                .try_add_indicator(chart, Box::new(Volume::new()), PaneId::named("volume"), cx)
                .expect("add 5m volume");
            ind_5m
                .try_add_indicator(
                    chart,
                    Box::new(Rsi::new(14).unwrap()),
                    PaneId::named("rsi"),
                    cx,
                )
                .expect("add 5m rsi");
            chart
                .try_set_pane_range(&PaneId::named("rsi"), 0.0, 100.0, cx)
                .expect("fix rsi range");

            mount_legend(chart, PaneId::Main, Some("BTCUSDT · 5m"), true, cx);
            mount_legend(chart, PaneId::named("volume"), None, false, cx);
            mount_legend(chart, PaneId::named("rsi"), None, false, cx);
        });

        // Chart 1: 15m (Main + BOLL + Volume)
        chart_15m.update(cx, |chart, cx| {
            chart
                .try_set_bars(&bars_15m, 0.08, cx)
                .expect("15m bars are valid");
            ind_15m
                .try_add_indicator(
                    chart,
                    Box::new(Boll::new(20, 2.0).unwrap()),
                    PaneId::Main,
                    cx,
                )
                .expect("add 15m boll");
            ind_15m
                .try_add_indicator(chart, Box::new(Volume::new()), PaneId::named("volume"), cx)
                .expect("add 15m volume");

            mount_legend(chart, PaneId::Main, Some("BTCUSDT · 15m"), true, cx);
            mount_legend(chart, PaneId::named("volume"), None, false, cx);
        });

        // Chart 2: 1h (Main + SMA + EMA + Volume)
        chart_1h.update(cx, |chart, cx| {
            chart
                .try_set_bars(&bars_1h, 0.08, cx)
                .expect("1h bars are valid");
            ind_1h
                .try_add_indicator(chart, Box::new(Sma::new(10).unwrap()), PaneId::Main, cx)
                .expect("add 1h sma");
            ind_1h
                .try_add_indicator(chart, Box::new(Ema::new(20).unwrap()), PaneId::Main, cx)
                .expect("add 1h ema");
            ind_1h
                .try_add_indicator(chart, Box::new(Volume::new()), PaneId::named("volume"), cx)
                .expect("add 1h volume");

            mount_legend(chart, PaneId::Main, Some("BTCUSDT · 1h"), true, cx);
            mount_legend(chart, PaneId::named("volume"), None, false, cx);
        });

        let charts = [chart_5m, chart_15m, chart_1h];
        let indicators = [ind_5m, ind_15m, ind_1h];
        let hub = Rc::new(RefCell::new(SyncHub::new()));

        for (idx, chart) in charts.iter().enumerate() {
            let hub_ch = hub.clone();
            let hub_vp = hub.clone();
            chart.update(cx, |c, _| {
                c.set_on_crosshair_change(Some(Rc::new(move |info| {
                    let mut st = hub_ch.borrow_mut();
                    let next_ts = info.map(|(_, ts, _)| ts);
                    if st.local_crosshair[idx] != next_ts {
                        st.local_crosshair[idx] = next_ts;
                        if next_ts.is_some() {
                            st.last_crosshair_source = Some(idx);
                        }
                        st.crosshair_dirty = true;
                    }
                })));
                c.set_on_viewport_change(Some(Rc::new(move |_, _| {
                    let mut st = hub_vp.borrow_mut();
                    if !st.syncing {
                        st.viewport_source = Some(idx);
                    }
                })));
            });
            cx.observe(chart, |this, _, cx| {
                this.on_chart_notified(cx);
            })
            .detach();
        }

        let _task = cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                if weak.update(cx, |this, cx| this.tick(cx)).is_err() {
                    break;
                }
            }
        });

        Self {
            charts,
            indicators,
            hub,
            dark: true,
            crosshair_sync: true,
            viewport_sync: true,
            magnet: false,
            volume_top: false,
            paused: false,
            rng,
            ticks_in_5m: 0,
            _task,
        }
    }

    fn on_chart_notified(&mut self, cx: &mut Context<Self>) {
        let (crosshair_action, viewport_src) = {
            let mut st = self.hub.borrow_mut();
            if st.syncing {
                return;
            }
            let ch = if st.crosshair_dirty {
                st.crosshair_dirty = false;
                self.crosshair_sync.then(|| st.active_crosshair())
            } else {
                None
            };
            let vp = st.viewport_source.take();
            (ch, vp)
        };

        if let Some(active) = crosshair_action {
            self.apply_crosshair_sync(active, cx);
        }

        if self.viewport_sync
            && let Some(src) = viewport_src
        {
            self.sync_viewports_from(src, cx);
        }
    }

    fn apply_crosshair_sync(&mut self, active: Option<(usize, i64)>, cx: &mut Context<Self>) {
        self.hub.borrow_mut().syncing = true;
        for (idx, chart) in self.charts.iter().enumerate() {
            let target = match active {
                Some((src, _)) if src == idx => None,
                Some((_, ts)) => Some(ts),
                None => None,
            };
            chart.update(cx, |c, cx| {
                c.set_external_crosshair(target, cx);
            });
        }
        self.hub.borrow_mut().syncing = false;
    }

    fn sync_viewports_from(&mut self, src: usize, cx: &mut Context<Self>) {
        let Some((from, to)) = self.charts[src].read(cx).visible_time_range() else {
            return;
        };
        let is_echo = {
            let mut st = self.hub.borrow_mut();
            if st.last_pushed_range[src] == Some((from, to)) {
                true
            } else {
                st.last_pushed_range[src] = None;
                st.syncing = true;
                false
            }
        };
        if is_echo {
            return;
        }
        for (idx, chart) in self.charts.iter().enumerate() {
            if idx == src {
                continue;
            }
            chart.update(cx, |c, cx| {
                let _ = c.try_set_visible_time_range(from, to, cx);
            });
            let settled = chart.read(cx).visible_time_range();
            self.hub.borrow_mut().last_pushed_range[idx] = settled;
        }
        self.hub.borrow_mut().syncing = false;
    }

    fn toggle_theme(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        let style = if self.dark {
            ChartStyle::dark()
        } else {
            ChartStyle::light()
        };
        self.hub.borrow_mut().syncing = true;
        for chart in &self.charts {
            chart.update(cx, |c, cx| {
                c.try_set_style(style.clone(), cx)
                    .expect("valid chart style");
            });
        }
        self.hub.borrow_mut().syncing = false;
        cx.notify();
    }

    fn toggle_crosshair_sync(
        &mut self,
        _: &MouseDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.crosshair_sync = !self.crosshair_sync;
        let target = if self.crosshair_sync {
            self.hub.borrow().active_crosshair()
        } else {
            None
        };
        self.apply_crosshair_sync(target, cx);
        cx.notify();
    }

    fn toggle_viewport_sync(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.viewport_sync = !self.viewport_sync;
        if self.viewport_sync {
            self.sync_viewports_from(0, cx);
        }
        cx.notify();
    }

    fn toggle_crosshair_mode(
        &mut self,
        _: &MouseDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.magnet = !self.magnet;
        let mode = if self.magnet {
            CrosshairMode::Magnet
        } else {
            CrosshairMode::Normal
        };
        self.hub.borrow_mut().syncing = true;
        for chart in &self.charts {
            chart.update(cx, |c, cx| {
                c.set_crosshair_mode(mode, cx);
            });
        }
        self.hub.borrow_mut().syncing = false;
        cx.notify();
    }

    fn toggle_volume_pane(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.volume_top = !self.volume_top;
        let target_index = if self.volume_top { 0 } else { 1 };
        self.hub.borrow_mut().syncing = true;
        self.charts[0].update(cx, |c, cx| {
            c.try_move_pane(&PaneId::named("volume"), target_index, cx)
                .expect("move 5m volume pane");
        });
        self.hub.borrow_mut().syncing = false;
        cx.notify();
    }

    fn scroll_realtime(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        {
            let mut st = self.hub.borrow_mut();
            st.syncing = true;
            st.last_pushed_range = [None; 3];
        }
        for chart in &self.charts {
            chart.update(cx, |c, cx| {
                c.scroll_to_realtime(cx);
            });
        }
        self.hub.borrow_mut().syncing = false;
        cx.notify();
    }

    fn toggle_live(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.paused = !self.paused;
        cx.notify();
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.paused {
            return;
        }
        let Some(last_5m) = self.charts[0].read(cx).last_bar() else {
            return;
        };
        let Some(last_15m) = self.charts[1].read(cx).last_bar() else {
            return;
        };
        let Some(last_1h) = self.charts[2].read(cx).last_bar() else {
            return;
        };

        self.ticks_in_5m += 1;
        let (bar_5m, open_if_new, vol_delta) = if self.ticks_in_5m >= 8 {
            self.ticks_in_5m = 0;
            let open = last_5m.close;
            let close = (open + next_rand(&mut self.rng) * 0.7).clamp(85.0, 140.0);
            let vol = 180.0 + next_rand(&mut self.rng).abs() * 420.0;
            let bar = Bar::new(
                last_5m.timestamp + STEP_5M,
                open,
                open.max(close) + 0.3,
                open.min(close) - 0.3,
                close,
                vol,
            )
            .expect("valid new 5m bar");
            (bar, open, vol)
        } else {
            let close = (last_5m.close + next_rand(&mut self.rng) * 0.45).clamp(85.0, 140.0);
            let vol_delta = 25.0 + next_rand(&mut self.rng).abs() * 45.0;
            let bar = Bar::new(
                last_5m.timestamp,
                last_5m.open,
                last_5m.high.max(close),
                last_5m.low.min(close),
                close,
                last_5m.volume + vol_delta,
            )
            .expect("valid tail 5m bar");
            (bar, last_5m.close, vol_delta)
        };

        let bar_15m = upsert_bucket_bar(
            last_15m,
            STEP_15M,
            bar_5m.timestamp,
            open_if_new,
            bar_5m.close,
            vol_delta,
        );
        let bar_1h = upsert_bucket_bar(
            last_1h,
            STEP_1H,
            bar_5m.timestamp,
            open_if_new,
            bar_5m.close,
            vol_delta,
        );
        let updates = [bar_5m, bar_15m, bar_1h];

        self.hub.borrow_mut().syncing = true;
        for (idx, bar) in updates.into_iter().enumerate() {
            let indicator_ctrl = &mut self.indicators[idx];
            self.charts[idx].update(cx, |chart, cx| {
                chart.batch(cx, |chart, cx| {
                    chart.try_upsert_last(bar, cx).expect("upsert bar");
                    indicator_ctrl
                        .try_sync_into(chart, cx)
                        .expect("two-phase indicator sync");
                });
            });
        }
        self.hub.borrow_mut().syncing = false;
    }
}

impl Render for MultiChartSyncView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.charts[0].read(cx).style().clone();
        let bg = rgba(style.background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());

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
                    .child("Multi-Chart Sync · Hover or pan any timeframe to link all 3 charts")
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.0))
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
                            )
                            .child(
                                btn(
                                    "toggle-crosshair-sync",
                                    if self.crosshair_sync {
                                        "Crosshair Sync: On".to_owned()
                                    } else {
                                        "Crosshair Sync: Off".to_owned()
                                    },
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::toggle_crosshair_sync),
                                ),
                            )
                            .child(
                                btn(
                                    "toggle-viewport-sync",
                                    if self.viewport_sync {
                                        "Viewport Sync: On".to_owned()
                                    } else {
                                        "Viewport Sync: Off".to_owned()
                                    },
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::toggle_viewport_sync),
                                ),
                            )
                            .child(
                                btn(
                                    "toggle-crosshair-mode",
                                    if self.magnet {
                                        "Mode: Magnet".to_owned()
                                    } else {
                                        "Mode: Normal".to_owned()
                                    },
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::toggle_crosshair_mode),
                                ),
                            )
                            .child(
                                btn(
                                    "toggle-volume-pane",
                                    if self.volume_top {
                                        "5m Volume: Top".to_owned()
                                    } else {
                                        "5m Volume: Middle".to_owned()
                                    },
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::toggle_volume_pane),
                                ),
                            )
                            .child(btn("scroll-realtime", "Realtime".to_owned()).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(Self::scroll_realtime),
                            ))
                            .child(
                                btn(
                                    "toggle-live",
                                    if self.paused {
                                        "Live: Paused".to_owned()
                                    } else {
                                        "Live: On".to_owned()
                                    },
                                )
                                .on_mouse_down(MouseButton::Left, cx.listener(Self::toggle_live)),
                            ),
                    ),
            )
            .child(
                div()
                    .id("chart-host")
                    .test_support()
                    .flex_1()
                    .min_h(px(0.0))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(0.0))
                            .w_full()
                            .border_b_1()
                            .border_color(border)
                            .child(self.charts[0].clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(0.0))
                            .w_full()
                            .flex()
                            .flex_row()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .h_full()
                                    .border_r_1()
                                    .border_color(border)
                                    .child(self.charts[1].clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .h_full()
                                    .child(self.charts[2].clone()),
                            ),
                    ),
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

fn build_5m_bars(rng: &mut u64, count: usize) -> Vec<Bar> {
    let mut price = 106.0_f64;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let open = price;
        let close = (open + next_rand(rng) * 0.95).clamp(86.0, 138.0);
        let high = open.max(close) + (next_rand(rng).abs() * 0.55 + 0.12);
        let low = open.min(close) - (next_rand(rng).abs() * 0.55 + 0.12);
        let volume = 450.0 + next_rand(rng).abs() * 1_600.0;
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

fn aggregate_bars(bars: &[Bar], bucket_ms: i64) -> Vec<Bar> {
    let mut out: Vec<Bar> = Vec::new();
    for bar in bars {
        let bucket_ts = bar.timestamp.div_euclid(bucket_ms) * bucket_ms;
        if let Some(last) = out.last_mut()
            && last.timestamp == bucket_ts
        {
            *last = Bar::new(
                last.timestamp,
                last.open,
                last.high.max(bar.high),
                last.low.min(bar.low),
                bar.close,
                last.volume + bar.volume,
            )
            .expect("valid aggregated bar");
        } else {
            out.push(
                Bar::new(
                    bucket_ts, bar.open, bar.high, bar.low, bar.close, bar.volume,
                )
                .expect("valid bucket bar"),
            );
        }
    }
    out
}

fn upsert_bucket_bar(
    last: Bar,
    bucket_ms: i64,
    ts_5m: i64,
    open_if_new: f64,
    price: f64,
    vol_delta: f64,
) -> Bar {
    let bucket_ts = ts_5m.div_euclid(bucket_ms) * bucket_ms;
    if last.timestamp == bucket_ts {
        Bar::new(
            last.timestamp,
            last.open,
            last.high.max(price),
            last.low.min(price),
            price,
            last.volume + vol_delta,
        )
        .expect("valid updated bucket bar")
    } else {
        Bar::new(
            bucket_ts,
            open_if_new,
            open_if_new.max(price),
            open_if_new.min(price),
            price,
            vol_delta,
        )
        .expect("valid new bucket bar")
    }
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

        let bounds = Bounds::centered(None, size(px(1360.0), px(860.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart · multi_chart_sync".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(MultiChartSyncView::new))
            .detach_and_log_err(cx);
    });
}

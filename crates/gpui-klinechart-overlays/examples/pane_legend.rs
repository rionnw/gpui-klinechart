//! Interactive multi-pane legend example demonstrating `LegendPrimitive` and
//! `LegendLayout` with live streaming updates, crosshair tracking, indicator
//! titles, custom series titles, scale modes, and pane reordering.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-overlays --example pane_legend`

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::*;
use gpui_klinechart::core::{Bar, ValueScaleMode, ValueSeries};
use gpui_klinechart::{
    ChartStyle, CrosshairMode, KLineChart, LinePattern, LineStyleOverrides, MainSeriesAppearance,
    PaneId, SeriesAppearance, SeriesId,
};
use gpui_klinechart_indicators::{Boll, Ema, IndicatorOverlayController, Rsi, Sma, Volume};
use gpui_klinechart_overlays::{LegendLayout, LegendPrimitive};

struct PaneLegendView {
    chart: Entity<KLineChart>,
    indicators: IndicatorOverlayController,
    legends: Vec<Rc<RefCell<LegendPrimitive>>>,
    rsi_midline_id: SeriesId,
    dark: bool,
    stacked: bool,
    area_main: bool,
    percentage: bool,
    magnet: bool,
    volume_top: bool,
    rng: u64,
    ticks_in_bar: u32,
    _task: Task<()>,
}

impl PaneLegendView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut rng = 0x51a7_c0de_f00d_cafe_u64;
        let bars = build_bars(&mut rng, 180);

        let main_legend = Rc::new(RefCell::new(LegendPrimitive::new()));
        {
            let mut l = main_legend.borrow_mut();
            l.set_title(Some("BTCUSDT · 5m".to_owned()));
            l.set_show_volume(true);
        }
        let vol_legend = Rc::new(RefCell::new(
            LegendPrimitive::try_new(PaneId::named("volume")).expect("valid volume pane"),
        ));
        let rsi_legend = Rc::new(RefCell::new(
            LegendPrimitive::try_new(PaneId::named("rsi")).expect("valid rsi pane"),
        ));
        let legends = vec![main_legend.clone(), vol_legend.clone(), rsi_legend.clone()];

        let mut indicators = IndicatorOverlayController::new();
        let chart = cx.new(|_| KLineChart::new());
        let mut rsi_midline_id = None;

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

            // Mount a custom external ValueSeries midline with an explicit title.
            let mut midline = ValueSeries::new();
            let mid_points: Vec<(i64, Option<f64>)> =
                bars.iter().map(|b| (b.timestamp, Some(50.0))).collect();
            midline
                .try_replace_all(&mid_points)
                .expect("valid midline points");
            let mut mid_override = LineStyleOverrides::default();
            mid_override.width = Some(1.0);
            mid_override.pattern = Some(LinePattern::Dashed {
                dash: 4.0,
                gap: 4.0,
            });
            let mid_id = chart
                .try_add_series(
                    midline,
                    PaneId::named("rsi"),
                    SeriesAppearance::ThemeLine {
                        palette_slot: 5,
                        overrides: mid_override,
                    },
                    cx,
                )
                .expect("add rsi midline");
            chart
                .try_set_series_title(mid_id, Some("Mid 50".to_owned()), cx)
                .expect("set midline title");
            rsi_midline_id = Some(mid_id);

            chart.try_add_primitive(Box::new(main_legend), cx).unwrap();
            chart.try_add_primitive(Box::new(vol_legend), cx).unwrap();
            chart.try_add_primitive(Box::new(rsi_legend), cx).unwrap();
        });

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
            chart,
            indicators,
            legends,
            rsi_midline_id: rsi_midline_id.expect("midline mounted"),
            dark: true,
            stacked: false,
            area_main: false,
            percentage: false,
            magnet: false,
            volume_top: false,
            rng,
            ticks_in_bar: 0,
            _task,
        }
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

    fn toggle_layout(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.stacked = !self.stacked;
        let layout = if self.stacked {
            LegendLayout::Stacked
        } else {
            LegendLayout::Inline
        };
        for legend in &self.legends {
            legend.borrow_mut().set_layout(layout);
        }
        self.chart.update(cx, |chart, cx| {
            let _ = chart.invalidate_primitives(cx);
        });
        cx.notify();
    }

    fn toggle_main_style(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.area_main = !self.area_main;
        let appearance = if self.area_main {
            MainSeriesAppearance::Scalar(SeriesAppearance::ThemeArea)
        } else {
            MainSeriesAppearance::Candlestick
        };
        self.chart.update(cx, |chart, cx| {
            chart
                .try_set_main_series_style(appearance, cx)
                .expect("valid main series style");
        });
        cx.notify();
    }

    fn toggle_scale_mode(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.percentage = !self.percentage;
        let mode = if self.percentage {
            ValueScaleMode::Percentage
        } else {
            ValueScaleMode::Linear
        };
        self.chart.update(cx, |chart, cx| {
            chart
                .try_set_pane_scale_mode(&PaneId::Main, mode, cx)
                .expect("valid scale mode");
        });
        cx.notify();
    }

    fn toggle_crosshair(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.magnet = !self.magnet;
        let mode = if self.magnet {
            CrosshairMode::Magnet
        } else {
            CrosshairMode::Normal
        };
        self.chart.update(cx, |chart, cx| {
            chart.set_crosshair_mode(mode, cx);
        });
        cx.notify();
    }

    fn toggle_volume_pane(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.volume_top = !self.volume_top;
        let target_index = if self.volume_top { 0 } else { 1 };
        self.chart.update(cx, |chart, cx| {
            chart
                .try_move_pane(&PaneId::named("volume"), target_index, cx)
                .expect("move volume pane");
        });
        cx.notify();
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.ticks_in_bar += 1;
        let Some(last) = self.chart.read(cx).last_bar() else {
            return;
        };
        let bar = if self.ticks_in_bar >= 10 {
            self.ticks_in_bar = 0;
            let open = last.close;
            let close = (open + next_rand(&mut self.rng) * 0.65).clamp(90.0, 125.0);
            Bar::new(
                last.timestamp + 300_000,
                open,
                open.max(close) + 0.3,
                open.min(close) - 0.3,
                close,
                160.0 + next_rand(&mut self.rng).abs() * 400.0,
            )
            .expect("valid new bar")
        } else {
            let close = (last.close + next_rand(&mut self.rng) * 0.45).clamp(90.0, 125.0);
            Bar::new(
                last.timestamp,
                last.open,
                last.high.max(close),
                last.low.min(close),
                close,
                last.volume + 22.0,
            )
            .expect("valid tail bar")
        };

        self.chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                chart.try_upsert_last(bar, cx).expect("upsert bar");
                chart
                    .try_upsert_series_last(self.rsi_midline_id, bar.timestamp, Some(50.0), cx)
                    .expect("upsert midline");
                self.indicators
                    .try_sync_into(chart, cx)
                    .expect("two-phase indicator sync");
            });
        });
    }
}

impl Render for PaneLegendView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.chart.read(cx).style().clone();
        let bg = rgba(style.background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());

        let btn = |id: &'static str, label: String| {
            div()
                .id(id)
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
                    .child(
                        "Pane Legend Demo · Hover bars to freeze readouts; leave plot for live tail",
                    )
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
                                    "toggle-layout",
                                    if self.stacked {
                                        "Layout: Stacked".to_owned()
                                    } else {
                                        "Layout: Inline".to_owned()
                                    },
                                )
                                .on_mouse_down(MouseButton::Left, cx.listener(Self::toggle_layout)),
                            )
                            .child(
                                btn(
                                    "toggle-main-style",
                                    if self.area_main {
                                        "Main: Area".to_owned()
                                    } else {
                                        "Main: Candles".to_owned()
                                    },
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::toggle_main_style),
                                ),
                            )
                            .child(
                                btn(
                                    "toggle-scale-mode",
                                    if self.percentage {
                                        "Scale: Percentage".to_owned()
                                    } else {
                                        "Scale: Linear".to_owned()
                                    },
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::toggle_scale_mode),
                                ),
                            )
                            .child(
                                btn(
                                    "toggle-crosshair",
                                    if self.magnet {
                                        "Crosshair: Magnet".to_owned()
                                    } else {
                                        "Crosshair: Normal".to_owned()
                                    },
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::toggle_crosshair),
                                ),
                            )
                            .child(
                                btn(
                                    "toggle-volume-pane",
                                    if self.volume_top {
                                        "Volume Pane: Top".to_owned()
                                    } else {
                                        "Volume Pane: Middle".to_owned()
                                    },
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::toggle_volume_pane),
                                ),
                            ),
                    ),
            )
            .child(div().flex_1().w_full().child(self.chart.clone()))
    }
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

        let bounds = Bounds::centered(None, size(px(1240.0), px(780.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart · pane_legend".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(PaneLegendView::new))
            .detach_and_log_err(cx);
    });
}

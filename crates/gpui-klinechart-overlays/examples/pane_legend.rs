//! Interactive multi-pane legend example demonstrating `LegendPrimitive`,
//! `LegendLayout`, `LegendAnchor`, `LegendStyle`, and interactive `LegendHit`
//! visibility toggling and removal with live streaming updates, crosshair
//! tracking, indicator titles, custom series titles, scale modes, and pane
//! reordering.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-overlays --example pane_legend`

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::*;
use gpui_klinechart::core::{Bar, ValueScaleMode, ValueSeries};
use gpui_klinechart::{
    ChartStyle, Color, CrosshairMode, KLineChart, LinePattern, LineStyleOverrides,
    MainSeriesAppearance, PaneId, PointerAction, PointerEventKind, SeriesAppearance, SeriesId,
};
use gpui_klinechart_indicators::{
    Boll, Ema, IndicatorId, IndicatorOverlayController, Rsi, Sma, Volume,
};
use gpui_klinechart_overlays::{
    LegendAnchor, LegendHit, LegendLayout, LegendPrimitive, LegendStyle,
};

struct PaneLegendView {
    chart: Entity<KLineChart>,
    indicators: IndicatorOverlayController,
    legends: Vec<Rc<RefCell<LegendPrimitive>>>,
    known_ids: Rc<RefCell<HashMap<u64, SeriesId>>>,
    pending_hit: Rc<RefCell<Option<LegendHit>>>,
    series_to_indicator: HashMap<SeriesId, IndicatorId>,
    rsi_midline_id: SeriesId,
    dark: bool,
    stacked: bool,
    anchor: LegendAnchor,
    custom_style: bool,
    interactive: bool,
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
            l.set_interactive(true);
        }
        let vol_legend = Rc::new(RefCell::new(
            LegendPrimitive::try_new(PaneId::named("volume")).expect("valid volume pane"),
        ));
        vol_legend.borrow_mut().set_interactive(true);
        let rsi_legend = Rc::new(RefCell::new(
            LegendPrimitive::try_new(PaneId::named("rsi")).expect("valid rsi pane"),
        ));
        rsi_legend.borrow_mut().set_interactive(true);
        let legends = vec![main_legend.clone(), vol_legend.clone(), rsi_legend.clone()];

        let mut indicators = IndicatorOverlayController::new();
        let chart = cx.new(|_| KLineChart::new());
        let mut rsi_midline_id = None;
        let mut series_to_indicator: HashMap<SeriesId, IndicatorId> = HashMap::new();
        let known_ids: Rc<RefCell<HashMap<u64, SeriesId>>> = Rc::new(RefCell::new(HashMap::new()));
        let pending_hit: Rc<RefCell<Option<LegendHit>>> = Rc::new(RefCell::new(None));

        chart.update(cx, |chart, cx| {
            chart
                .try_set_bars(&bars, 0.08, cx)
                .expect("demo bars are valid");

            let sma = indicators
                .try_add_indicator(
                    chart,
                    Box::new(Sma::new(10).expect("valid sma")),
                    PaneId::Main,
                    cx,
                )
                .expect("add sma");
            let ema = indicators
                .try_add_indicator(
                    chart,
                    Box::new(Ema::new(20).expect("valid ema")),
                    PaneId::Main,
                    cx,
                )
                .expect("add ema");
            let boll = indicators
                .try_add_indicator(
                    chart,
                    Box::new(Boll::new(20, 2.0).expect("valid boll")),
                    PaneId::Main,
                    cx,
                )
                .expect("add boll");
            let vol = indicators
                .try_add_indicator(chart, Box::new(Volume::new()), PaneId::named("volume"), cx)
                .expect("add volume");
            let rsi = indicators
                .try_add_indicator(
                    chart,
                    Box::new(Rsi::new(14).expect("valid rsi")),
                    PaneId::named("rsi"),
                    cx,
                )
                .expect("add rsi");
            for (ind_id, plots) in [
                (sma, &["sma"][..]),
                (ema, &["ema"][..]),
                (boll, &["upper", "middle", "lower"][..]),
                (vol, &["volume"][..]),
                (rsi, &["rsi"][..]),
            ] {
                for plot in plots {
                    if let Some(sid) = indicators.series_id(ind_id, plot) {
                        series_to_indicator.insert(sid, ind_id);
                    }
                }
            }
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

            for sid in chart.series_ids() {
                known_ids.borrow_mut().insert(sid.get(), sid);
            }

            chart
                .try_add_primitive(Box::new(main_legend.clone()), cx)
                .unwrap();
            chart
                .try_add_primitive(Box::new(vol_legend.clone()), cx)
                .unwrap();
            chart
                .try_add_primitive(Box::new(rsi_legend.clone()), cx)
                .unwrap();

            let ids_cb = known_ids.clone();
            let pending_cb = pending_hit.clone();
            chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                if ev.kind == PointerEventKind::Down
                    && ev.button == Some(MouseButton::Left)
                    && let Some((_, ref hit)) = ev.hit
                {
                    let parsed =
                        LegendHit::parse_with(hit, |raw| ids_cb.borrow().get(&raw).copied());
                    if let Some(parsed) = parsed {
                        *pending_cb.borrow_mut() = Some(parsed);
                        return PointerAction::Consume;
                    }
                }
                PointerAction::Propagate
            })));
        });

        cx.observe(&chart, |this, _, cx| {
            this.flush_legend_hit(cx);
        })
        .detach();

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
            known_ids,
            pending_hit,
            series_to_indicator,
            rsi_midline_id: rsi_midline_id.expect("midline mounted"),
            dark: true,
            stacked: false,
            anchor: LegendAnchor::TopLeft,
            custom_style: false,
            interactive: true,
            area_main: false,
            percentage: false,
            magnet: false,
            volume_top: false,
            rng,
            ticks_in_bar: 0,
            _task,
        }
    }

    fn flush_legend_hit(&mut self, cx: &mut Context<Self>) {
        let Some(hit) = self.pending_hit.borrow_mut().take() else {
            return;
        };
        self.chart.update(cx, |chart, cx| match hit {
            LegendHit::ToggleSeries(id) => {
                if let Some(vis) = chart.is_series_visible(id) {
                    let _ = chart.try_set_series_visible(id, !vis, cx);
                }
            }
            LegendHit::RemoveSeries(id) => {
                if let Some(ind_id) = self.series_to_indicator.remove(&id) {
                    let _ = self.indicators.try_remove_indicator(chart, ind_id, cx);
                    self.series_to_indicator.retain(|_, &mut v| v != ind_id);
                } else {
                    let _ = chart.try_remove_series(id, cx);
                }
                self.known_ids
                    .borrow_mut()
                    .retain(|_, sid| chart.has_series(*sid));
            }
            _ => {}
        });
        cx.notify();
    }

    fn apply_legend_style(&self, cx: &mut Context<Self>) {
        let style = if self.custom_style {
            LegendStyle::default()
                .with_anchor(self.anchor)
                .with_font_size(12.0)
                .with_background_color(Color::from_rgb_hex(0x162032).with_alpha(225))
                .with_border_color(Color::from_rgb_hex(0x38bdf8).with_alpha(180))
                .with_text_color(Color::from_rgb_hex(0xe2e8f0))
                .with_muted_text_color(Color::from_rgb_hex(0x94a3b8))
                .with_corner_radius(6.0)
                .with_padding_x(10.0)
                .with_padding_y(8.0)
        } else {
            LegendStyle::default().with_anchor(self.anchor)
        };
        for legend in &self.legends {
            legend
                .borrow_mut()
                .try_set_style(style.clone())
                .expect("valid legend style");
            legend.borrow_mut().set_interactive(self.interactive);
        }
        self.chart.update(cx, |chart, cx| {
            let _ = chart.invalidate_primitives(cx);
        });
        cx.notify();
    }

    fn cycle_anchor(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.anchor = match self.anchor {
            LegendAnchor::TopLeft => LegendAnchor::TopRight,
            LegendAnchor::TopRight => LegendAnchor::BottomRight,
            LegendAnchor::BottomRight => LegendAnchor::BottomLeft,
            _ => LegendAnchor::TopLeft,
        };
        self.apply_legend_style(cx);
    }

    fn toggle_custom_style(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.custom_style = !self.custom_style;
        self.apply_legend_style(cx);
    }

    fn toggle_interactive(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.interactive = !self.interactive;
        self.apply_legend_style(cx);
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
                if chart.has_series(self.rsi_midline_id) {
                    chart
                        .try_upsert_series_last(self.rsi_midline_id, bar.timestamp, Some(50.0), cx)
                        .expect("upsert midline");
                }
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
                                btn("cycle-anchor", format!("Anchor: {:?}", self.anchor))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(Self::cycle_anchor),
                                    ),
                            )
                            .child(
                                btn(
                                    "toggle-style",
                                    if self.custom_style {
                                        "Style: Custom".to_owned()
                                    } else {
                                        "Style: Default".to_owned()
                                    },
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::toggle_custom_style),
                                ),
                            )
                            .child(
                                btn(
                                    "toggle-interactive",
                                    if self.interactive {
                                        "Controls: On".to_owned()
                                    } else {
                                        "Controls: Off".to_owned()
                                    },
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::toggle_interactive),
                                ),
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

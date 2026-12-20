//! Interactive gallery of all 19 built-in indicators plus a derived
//! indicator-on-indicator series mounted via [`IndicatorOverlayController`]
//! (zero dependency on `gpui-klinechart-overlays`).
//!
//! Main-pane overlays (toggleable):
//! - `Sma(20)`, `Ema(12)`, `Boll(20, 2.0)`, `Vwap`, `SuperTrend(10, 3.0)`,
//!   `Ichimoku::standard()`, `Donchian(20)`, `ParabolicSar(0.02, 0.2)`,
//!   `KeltnerChannel(20, 10, 2.0)`
//!
//! Subpane oscillators (toggleable):
//! - `Volume`, `Rsi(14)` (pinned `0..100`), `Atr(14)`, `Macd(12, 26, 9)`,
//!   `Kdj(9, 3, 3)`, `Cci(20)`, `Obv`, `StochRsi(14, 14, 3, 3)` (pinned
//!   `0..100`), `Adx(14)`, `WilliamsR(14)` (pinned `-100..0`), and
//!   `DerivedIndicator` (`SMA(9) of RSI(14)`, pinned `0..100`)
//!
//! Includes live tick streaming (`chart.batch` + `try_upsert_last` +
//! `try_sync_into`) and dark/light atomic theme switching.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-indicators --features chart --example chart_indicators_gallery`

use std::time::Duration;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::core::Bar;
use gpui_klinechart::{
    ChartStyle, Color, KLineChart, LineStyleOverrides, PaneId, SeriesAppearance,
};
use gpui_klinechart_indicators::{
    Adx, Atr, Boll, Cci, DerivedIndicator, Donchian, Ema, Ichimoku, Indicator, IndicatorId,
    IndicatorOverlayController, Kdj, KeltnerChannel, Macd, Obv, ParabolicSar, Rsi, Sma,
    SmoothingMethod, StochRsi, SuperTrend, Volume, Vwap, WilliamsR,
};

const START_TS_MS: i64 = 1_764_518_400_000; // 2025-11-30 16:00:00.000 UTC
const BAR_STEP_MS: i64 = 300_000;
const TICKS_PER_BAR: u32 = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum IndicatorSlot {
    Sma,
    Ema,
    Boll,
    Vwap,
    SuperTrend,
    Ichimoku,
    Donchian,
    ParabolicSar,
    KeltnerChannel,
    Volume,
    Rsi,
    Atr,
    Macd,
    Kdj,
    Cci,
    Obv,
    StochRsi,
    Adx,
    WilliamsR,
    DerivedRsiSma,
}

impl IndicatorSlot {
    const COUNT: usize = 20;

    const MAIN: [Self; 9] = [
        Self::Sma,
        Self::Ema,
        Self::Boll,
        Self::Vwap,
        Self::SuperTrend,
        Self::Ichimoku,
        Self::Donchian,
        Self::ParabolicSar,
        Self::KeltnerChannel,
    ];

    const SUBPANES: [Self; 11] = [
        Self::Volume,
        Self::Rsi,
        Self::Atr,
        Self::Macd,
        Self::Kdj,
        Self::Cci,
        Self::Obv,
        Self::StochRsi,
        Self::Adx,
        Self::WilliamsR,
        Self::DerivedRsiSma,
    ];

    fn idx(self) -> usize {
        self as usize
    }

    fn label(self) -> &'static str {
        match self {
            Self::Sma => "SMA(20)",
            Self::Ema => "EMA(12)",
            Self::Boll => "BOLL(20,2)",
            Self::Vwap => "VWAP",
            Self::SuperTrend => "SuperTrend",
            Self::Ichimoku => "Ichimoku",
            Self::Donchian => "Donchian(20)",
            Self::ParabolicSar => "PSAR",
            Self::KeltnerChannel => "KC(20,10,2)",
            Self::Volume => "Volume",
            Self::Rsi => "RSI(14)",
            Self::Atr => "ATR(14)",
            Self::Macd => "MACD",
            Self::Kdj => "KDJ",
            Self::Cci => "CCI(20)",
            Self::Obv => "OBV",
            Self::StochRsi => "StochRSI",
            Self::Adx => "ADX(14)",
            Self::WilliamsR => "%R(14)",
            Self::DerivedRsiSma => "SMA(9) of RSI",
        }
    }

    fn pane(self) -> PaneId {
        match self {
            Self::Sma
            | Self::Ema
            | Self::Boll
            | Self::Vwap
            | Self::SuperTrend
            | Self::Ichimoku
            | Self::Donchian
            | Self::ParabolicSar
            | Self::KeltnerChannel => PaneId::Main,
            Self::Volume => PaneId::named("volume"),
            Self::Rsi | Self::DerivedRsiSma => PaneId::named("rsi"),
            Self::Atr => PaneId::named("atr"),
            Self::Macd => PaneId::named("macd"),
            Self::Kdj => PaneId::named("kdj"),
            Self::Cci => PaneId::named("cci"),
            Self::Obv => PaneId::named("obv"),
            Self::StochRsi => PaneId::named("stoch_rsi"),
            Self::Adx => PaneId::named("adx"),
            Self::WilliamsR => PaneId::named("williams_r"),
        }
    }

    fn build(self) -> Box<dyn Indicator> {
        match self {
            Self::Sma => Box::new(Sma::new(20).expect("valid sma")),
            Self::Ema => Box::new(Ema::new(12).expect("valid ema")),
            Self::Boll => Box::new(Boll::new(20, 2.0).expect("valid boll")),
            Self::Vwap => Box::new(Vwap::new()),
            Self::SuperTrend => Box::new(SuperTrend::new(10, 3.0).expect("valid supertrend")),
            Self::Ichimoku => Box::new(Ichimoku::standard()),
            Self::Donchian => Box::new(Donchian::new(20).expect("valid donchian")),
            Self::ParabolicSar => Box::new(ParabolicSar::try_new(0.02, 0.2).expect("valid psar")),
            Self::KeltnerChannel => {
                Box::new(KeltnerChannel::try_new(20, 10, 2.0).expect("valid keltner"))
            }
            Self::Volume => Box::new(Volume::new()),
            Self::Rsi => Box::new(Rsi::new(14).expect("valid rsi")),
            Self::Atr => Box::new(Atr::new(14).expect("valid atr")),
            Self::Macd => Box::new(Macd::new(12, 26, 9).expect("valid macd")),
            Self::Kdj => Box::new(Kdj::new(9, 3, 3).expect("valid kdj")),
            Self::Cci => Box::new(Cci::new(20).expect("valid cci")),
            Self::Obv => Box::new(Obv::new()),
            Self::StochRsi => Box::new(StochRsi::try_new(14, 14, 3, 3).expect("valid stoch rsi")),
            Self::Adx => Box::new(Adx::try_new(14).expect("valid adx")),
            Self::WilliamsR => Box::new(WilliamsR::try_new(14).expect("valid williams r")),
            Self::DerivedRsiSma => Box::new(
                DerivedIndicator::try_new(
                    Box::new(Rsi::new(14).expect("valid rsi")),
                    "rsi",
                    SmoothingMethod::Sma,
                    9,
                )
                .expect("valid derived indicator"),
            ),
        }
    }
}

struct IndicatorsGalleryView {
    chart: Entity<KLineChart>,
    controller: IndicatorOverlayController,
    mounted: [Option<IndicatorId>; IndicatorSlot::COUNT],
    playing: bool,
    dark: bool,
    last_bar: Bar,
    tick_in_bar: u32,
    rng: u64,
    _task: Task<()>,
}

impl IndicatorsGalleryView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut rng = 0x51a7_2026_beef_cafe_u64;
        let bars = build_bars(&mut rng, 180);
        let last_bar = *bars.last().expect("non-empty bars");
        let mut controller = IndicatorOverlayController::new();
        let mut mounted = [None; IndicatorSlot::COUNT];

        let chart = cx.new(|_| KLineChart::new());
        cx.observe(&chart, |_, _, cx| cx.notify()).detach();
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.08, cx).expect("valid bars");
            for slot in [
                IndicatorSlot::Sma,
                IndicatorSlot::Boll,
                IndicatorSlot::Volume,
                IndicatorSlot::Rsi,
            ] {
                mounted[slot.idx()] = Some(Self::mount_slot(&mut controller, chart, slot, cx));
            }
        });

        let _task = cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                if weak.update(cx, |this, cx| this.on_tick(cx)).is_err() {
                    break;
                }
            }
        });

        Self {
            chart,
            controller,
            mounted,
            playing: true,
            dark: true,
            last_bar,
            tick_in_bar: 0,
            rng,
            _task,
        }
    }

    fn mount_slot(
        controller: &mut IndicatorOverlayController,
        chart: &mut KLineChart,
        slot: IndicatorSlot,
        cx: &mut Context<KLineChart>,
    ) -> IndicatorId {
        let id = controller
            .try_add_indicator(chart, slot.build(), slot.pane(), cx)
            .expect("mount built-in indicator");
        if matches!(
            slot,
            IndicatorSlot::Rsi | IndicatorSlot::StochRsi | IndicatorSlot::DerivedRsiSma
        ) {
            let _ = chart.try_set_pane_range(&slot.pane(), 0.0, 100.0, cx);
        }
        if slot == IndicatorSlot::WilliamsR {
            let _ = chart.try_set_pane_range(&slot.pane(), -100.0, 0.0, cx);
        }
        if slot == IndicatorSlot::SuperTrend {
            if let Some(combined) = controller.series_id(id, "supertrend") {
                let _ = chart.try_set_series_visible(combined, false, cx);
            }
            let mut up = LineStyleOverrides::default();
            up.color = Some(Color::from_rgb_hex(0x26a69a));
            up.width = Some(2.0);
            let _ = controller.try_set_plot_appearance(
                chart,
                id,
                "up",
                SeriesAppearance::ThemeLine {
                    palette_slot: 0,
                    overrides: up,
                },
                cx,
            );
            let mut down = LineStyleOverrides::default();
            down.color = Some(Color::from_rgb_hex(0xef5350));
            down.width = Some(2.0);
            let _ = controller.try_set_plot_appearance(
                chart,
                id,
                "down",
                SeriesAppearance::ThemeLine {
                    palette_slot: 1,
                    overrides: down,
                },
                cx,
            );
        }
        id
    }

    fn toggle_slot(&mut self, slot: IndicatorSlot, cx: &mut Context<Self>) {
        let existing = self.mounted[slot.idx()];
        self.chart.update(cx, |chart, cx| {
            if let Some(id) = existing {
                self.controller
                    .try_remove_indicator(chart, id, cx)
                    .expect("remove indicator");
                self.mounted[slot.idx()] = None;
            } else {
                let id = Self::mount_slot(&mut self.controller, chart, slot, cx);
                self.mounted[slot.idx()] = Some(id);
            }
        });
        cx.notify();
    }

    fn on_tick(&mut self, cx: &mut Context<Self>) {
        if !self.playing {
            return;
        }
        self.tick_in_bar += 1;
        let next = if self.tick_in_bar >= TICKS_PER_BAR {
            self.tick_in_bar = 0;
            let open = self.last_bar.close;
            let close = (open + next_rand(&mut self.rng) * 0.9).clamp(80.0, 140.0);
            Bar::new(
                self.last_bar.timestamp + BAR_STEP_MS,
                open,
                open.max(close) + next_rand(&mut self.rng).abs() * 0.4 + 0.05,
                open.min(close) - next_rand(&mut self.rng).abs() * 0.4 - 0.05,
                close,
                500.0 + next_rand(&mut self.rng).abs() * 900.0,
            )
            .expect("valid new bar")
        } else {
            let close = (self.last_bar.close + next_rand(&mut self.rng) * 0.45).clamp(80.0, 140.0);
            Bar::new(
                self.last_bar.timestamp,
                self.last_bar.open,
                self.last_bar.high.max(close),
                self.last_bar.low.min(close),
                close,
                self.last_bar.volume + 45.0 + next_rand(&mut self.rng).abs() * 80.0,
            )
            .expect("valid forming bar")
        };
        self.last_bar = next;

        self.chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                chart.try_upsert_last(next, cx).expect("upsert tick bar");
                self.controller
                    .try_sync_into(chart, cx)
                    .expect("sync indicators");
            });
        });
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

impl Render for IndicatorsGalleryView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.chart.read(cx).style().clone();
        let bg = rgba(style.background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());
        let muted = rgba(style.muted_text.to_rgba_u32());
        let accent_bg = rgba(style.line_style(0).color.with_alpha(52).to_rgba_u32());
        let accent_border = rgba(style.line_style(0).color.to_rgba_u32());
        let active_count = self.mounted.iter().filter(|m| m.is_some()).count();

        let chip = |id: &'static str, label: &'static str, active: bool| {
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

        let mut main_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(5.0))
            .child(div().text_size(px(11.5)).text_color(muted).child("Main:"));
        for slot in IndicatorSlot::MAIN {
            let active = self.mounted[slot.idx()].is_some();
            main_row = main_row.child(chip(slot.label(), slot.label(), active).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.toggle_slot(slot, cx)),
            ));
        }

        let mut sub_row = div().flex().flex_wrap().items_center().gap(px(5.0)).child(
            div()
                .text_size(px(11.5))
                .text_color(muted)
                .child("Subpanes:"),
        );
        for slot in IndicatorSlot::SUBPANES {
            let active = self.mounted[slot.idx()].is_some();
            sub_row = sub_row.child(chip(slot.label(), slot.label(), active).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.toggle_slot(slot, cx)),
            ));
        }

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(bg)
            .text_color(text)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .px(px(12.0))
                    .py(px(7.0))
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child("chart_indicators_gallery")
                                    .child(div().text_size(px(11.5)).text_color(muted).child(
                                        format!("{active_count}/{} mounted", IndicatorSlot::COUNT),
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(px(6.0))
                                    .child(
                                        chip(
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
                                        chip(
                                            "toggle-theme",
                                            if self.dark {
                                                "Theme: Dark"
                                            } else {
                                                "Theme: Light"
                                            },
                                            !self.dark,
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(Self::toggle_theme),
                                        ),
                                    ),
                            ),
                    )
                    .child(main_row)
                    .child(sub_row),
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

fn build_bars(rng: &mut u64, count: usize) -> Vec<Bar> {
    let mut price = 104.0_f64;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let open = price;
        let drift = (i as f64 * 0.07).sin() * 0.3;
        let close = (open + drift + next_rand(rng) * 1.1).clamp(88.0, 130.0);
        let high = open.max(close) + (next_rand(rng).abs() * 0.65 + 0.15);
        let low = open.min(close) - (next_rand(rng).abs() * 0.65 + 0.15);
        let volume = 500.0 + next_rand(rng).abs() * 1_600.0;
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

        let bounds = Bounds::centered(None, size(px(1260.0), px(780.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart-indicators · chart_indicators_gallery".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| {
            cx.new(IndicatorsGalleryView::new)
        })
        .detach_and_log_err(cx);
    });
}

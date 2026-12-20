//! Demonstrates `ValueSeries`, `MainSeriesAppearance` switching, theme-bound
//! `SeriesAppearance`, multi-value scales (`Right`, `Left`, `Overlay`),
//! multi-series subpanes, pinned subpanes, and moving a series between panes
//! and scales at runtime.
//!
//! Run with:
//! `cargo run -p gpui-klinechart --example series_and_subpanes`

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::core::{Bar, ValueSeries};
use gpui_klinechart::{
    ChartStyle, Color, HistogramStyleOverrides, KLineChart, LineStyleOverrides,
    MainSeriesAppearance, PaneId, SeriesAppearance, SeriesId, ValueFormat, ValueScaleId,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum MainMode {
    Candlestick,
    OhlcBar,
    Line,
    Area,
    Baseline,
    Histogram,
}

impl MainMode {
    fn next(self) -> Self {
        match self {
            Self::Candlestick => Self::OhlcBar,
            Self::OhlcBar => Self::Line,
            Self::Line => Self::Area,
            Self::Area => Self::Baseline,
            Self::Baseline => Self::Histogram,
            Self::Histogram => Self::Candlestick,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Candlestick => "Candlestick",
            Self::OhlcBar => "OhlcBar",
            Self::Line => "Line",
            Self::Area => "Area",
            Self::Baseline => "Baseline",
            Self::Histogram => "Histogram",
        }
    }

    fn to_appearance(self, base_value: f64) -> MainSeriesAppearance {
        match self {
            Self::Candlestick => MainSeriesAppearance::Candlestick,
            Self::OhlcBar => MainSeriesAppearance::OhlcBar,
            Self::Line => MainSeriesAppearance::Scalar(SeriesAppearance::ThemeLine {
                palette_slot: 0,
                overrides: LineStyleOverrides::default(),
            }),
            Self::Area => MainSeriesAppearance::Scalar(SeriesAppearance::ThemeArea),
            Self::Baseline => {
                MainSeriesAppearance::Scalar(SeriesAppearance::ThemeBaseline { base_value })
            }
            Self::Histogram => MainSeriesAppearance::Scalar(SeriesAppearance::ThemeHistogram {
                use_candle_colors: true,
                overrides: HistogramStyleOverrides::default(),
            }),
        }
    }
}

struct SeriesSubpanesView {
    chart: Entity<KLineChart>,
    mode: MainMode,
    dark: bool,
    base_price: f64,
    sma_id: SeriesId,
    sma_in_main: bool,
    osc_bars: Vec<Bar>,
    osc_series_id: Option<SeriesId>,
    main_vol_id: SeriesId,
    main_vol_scale: ValueScaleId,
}

impl SeriesSubpanesView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut rng = 0x9e37_79b9_7f4a_7c15_u64;
        let bars = build_bars(&mut rng, 160);
        let base_price = bars[bars.len() / 2].close;

        let sma = build_sma(&bars, 10);
        let volume = build_volume(&bars);
        let main_vol = build_volume(&bars);
        let (dif, dea, macd_hist) = build_macd(&bars);
        let osc_line = build_osc(&bars, 14);

        let chart = cx.new(|_| KLineChart::new());
        let mut sma_id = None;
        let mut main_vol_id = None;
        let mut osc_series_id = None;

        chart.update(cx, |chart, cx| {
            chart
                .try_set_bars(&bars, 0.08, cx)
                .expect("demo bars are valid");

            // Main pane: SMA line series.
            sma_id = Some(
                chart
                    .try_add_series(
                        sma,
                        PaneId::Main,
                        SeriesAppearance::ThemeLine {
                            palette_slot: 1,
                            overrides: LineStyleOverrides::default(),
                        },
                        cx,
                    )
                    .expect("mount SMA on main pane"),
            );

            // Main pane: volume histogram mounted on an independent Left value scale.
            main_vol_id = Some(
                chart
                    .try_add_series_on_scale(
                        PaneId::Main,
                        ValueScaleId::Left,
                        main_vol,
                        SeriesAppearance::ThemeLine {
                            palette_slot: 4,
                            overrides: LineStyleOverrides::default(),
                        },
                        cx,
                    )
                    .expect("mount volume line on Left scale"),
            );
            chart
                .try_set_pane_value_format_for(
                    &PaneId::Main,
                    &ValueScaleId::Left,
                    Some(ValueFormat::volume()),
                    cx,
                )
                .expect("format Left scale");

            // Subpane "volume": non-negative histogram with volume formatting.
            let vol_pane = PaneId::named("volume");
            chart
                .try_add_series(
                    volume,
                    vol_pane.clone(),
                    SeriesAppearance::ThemeHistogram {
                        use_candle_colors: true,
                        overrides: HistogramStyleOverrides::default(),
                    },
                    cx,
                )
                .expect("mount volume histogram");
            chart
                .try_set_pane_value_format(&vol_pane, Some(ValueFormat::volume()), cx)
                .expect("set volume format");

            // Subpane "macd": 3 series (2 lines + 1 signed histogram) sharing one subpane.
            let macd_pane = PaneId::named("macd");
            chart
                .try_add_series(
                    dif,
                    macd_pane.clone(),
                    SeriesAppearance::ThemeLine {
                        palette_slot: 0,
                        overrides: LineStyleOverrides::default(),
                    },
                    cx,
                )
                .expect("mount DIF line");
            chart
                .try_add_series(
                    dea,
                    macd_pane.clone(),
                    SeriesAppearance::ThemeLine {
                        palette_slot: 2,
                        overrides: LineStyleOverrides::default(),
                    },
                    cx,
                )
                .expect("mount DEA line");
            chart
                .try_add_series(
                    macd_hist,
                    macd_pane,
                    SeriesAppearance::ThemeHistogram {
                        use_candle_colors: false,
                        overrides: HistogramStyleOverrides::default(),
                    },
                    cx,
                )
                .expect("mount MACD histogram");

            // Pinned subpane "osc": stays alive even when its series is removed.
            chart
                .try_ensure_pane(PaneId::named("osc"), 0.25, cx)
                .expect("pin osc subpane");
            chart
                .try_set_pane_range(&PaneId::named("osc"), 0.0, 100.0, cx)
                .expect("fix osc range 0..100");
            osc_series_id = Some(
                chart
                    .try_add_series(
                        osc_line,
                        PaneId::named("osc"),
                        SeriesAppearance::ThemeLine {
                            palette_slot: 3,
                            overrides: LineStyleOverrides::default(),
                        },
                        cx,
                    )
                    .expect("mount oscillator line"),
            );
        });

        Self {
            chart,
            mode: MainMode::Candlestick,
            dark: true,
            base_price,
            sma_id: sma_id.expect("sma mounted"),
            sma_in_main: true,
            osc_bars: bars,
            osc_series_id,
            main_vol_id: main_vol_id.expect("main left-scale series mounted"),
            main_vol_scale: ValueScaleId::Left,
        }
    }

    fn cycle_main_mode(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.mode = self.mode.next();
        let appearance = self.mode.to_appearance(self.base_price);
        self.chart.update(cx, |chart, cx| {
            chart
                .try_set_main_series_style(appearance, cx)
                .expect("switch main series appearance");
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
            chart.try_set_style(style, cx).expect("switch theme");
        });
        cx.notify();
    }

    fn toggle_osc_series(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.osc_series_id.take() {
            self.chart.update(cx, |chart, cx| {
                chart.try_remove_series(id, cx).expect("remove osc series");
            });
        } else {
            let osc = build_osc(&self.osc_bars, 14);
            let mut next_id = None;
            self.chart.update(cx, |chart, cx| {
                next_id = Some(
                    chart
                        .try_add_series(
                            osc,
                            PaneId::named("osc"),
                            SeriesAppearance::ThemeLine {
                                palette_slot: 3,
                                overrides: LineStyleOverrides::default(),
                            },
                            cx,
                        )
                        .expect("re-add osc series"),
                );
            });
            self.osc_series_id = next_id;
        }
        cx.notify();
    }

    fn move_sma_pane(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.sma_in_main = !self.sma_in_main;
        let target = if self.sma_in_main {
            PaneId::Main
        } else {
            PaneId::named("macd")
        };
        let sma_id = self.sma_id;
        self.chart.update(cx, |chart, cx| {
            chart
                .try_set_series_pane(sma_id, target, cx)
                .expect("move SMA series between panes");
        });
        cx.notify();
    }

    fn cycle_main_vol_scale(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.main_vol_scale = if self.main_vol_scale.is_left() {
            ValueScaleId::overlay("vol-ovr")
        } else {
            ValueScaleId::Left
        };
        let id = self.main_vol_id;
        let scale = self.main_vol_scale.clone();
        self.chart.update(cx, |chart, cx| {
            chart
                .try_set_series_scale(id, scale, cx)
                .expect("switch series scale");
        });
        cx.notify();
    }
}

fn toolbar_button(
    id: &'static str,
    label: String,
    border: Rgba,
    bg: Rgba,
    text: Rgba,
) -> impl StatefulInteractiveElement + ParentElement + Styled + IntoElement {
    div()
        .id(id)
        .test_support()
        .px(px(10.0))
        .py(px(4.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_color(text)
        .text_size(px(12.0))
        .cursor_pointer()
        .child(label)
}

fn to_rgba(c: Color) -> Rgba {
    rgba(c.to_rgba_u32())
}

impl Render for SeriesSubpanesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.chart.read(cx).style().clone();
        let bg = to_rgba(style.background);
        let panel = to_rgba(style.panel_background);
        let border = to_rgba(style.border);
        let text = to_rgba(style.text);

        let osc_label = if self.osc_series_id.is_some() {
            "Remove osc series (keeps pinned pane)"
        } else {
            "Re-add osc series"
        };
        let sma_label = if self.sma_in_main {
            "Move SMA → macd subpane"
        } else {
            "Move SMA → Main"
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
                    .gap(px(8.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(border)
                    .child(
                        toolbar_button(
                            "cycle-mode",
                            format!("Main: {} (cycle)", self.mode.label()),
                            border,
                            panel,
                            text,
                        )
                        .on_mouse_down(MouseButton::Left, cx.listener(Self::cycle_main_mode)),
                    )
                    .child(
                        toolbar_button("toggle-osc", osc_label.to_owned(), border, panel, text)
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::toggle_osc_series)),
                    )
                    .child(
                        toolbar_button("move-sma", sma_label.to_owned(), border, panel, text)
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::move_sma_pane)),
                    )
                    .child(
                        toolbar_button(
                            "cycle-scale",
                            format!("Main Vol Scale: {}", self.main_vol_scale),
                            border,
                            panel,
                            text,
                        )
                        .on_mouse_down(MouseButton::Left, cx.listener(Self::cycle_main_vol_scale)),
                    )
                    .child(
                        toolbar_button(
                            "toggle-theme",
                            if self.dark {
                                "Theme: Dark"
                            } else {
                                "Theme: Light"
                            }
                            .to_owned(),
                            border,
                            panel,
                            text,
                        )
                        .on_mouse_down(MouseButton::Left, cx.listener(Self::toggle_theme)),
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

fn build_sma(bars: &[Bar], period: usize) -> ValueSeries {
    let mut series = ValueSeries::new();
    let mut sum = 0.0;
    let pts: Vec<(i64, Option<f64>)> = bars
        .iter()
        .enumerate()
        .map(|(i, b)| {
            sum += b.close;
            if i >= period {
                sum -= bars[i - period].close;
            }
            let v = (i + 1 >= period).then_some(sum / period as f64);
            (b.timestamp, v)
        })
        .collect();
    series.try_replace_all(&pts).unwrap();
    series
}

fn build_volume(bars: &[Bar]) -> ValueSeries {
    let mut series = ValueSeries::non_negative();
    let pts: Vec<(i64, Option<f64>)> = bars.iter().map(|b| (b.timestamp, Some(b.volume))).collect();
    series.try_replace_all(&pts).unwrap();
    series
}

fn ema_values(closes: &[f64], period: usize) -> Vec<f64> {
    let k = 2.0 / (period as f64 + 1.0);
    let mut out = Vec::with_capacity(closes.len());
    let mut prev = closes[0];
    for &c in closes {
        prev = c * k + prev * (1.0 - k);
        out.push(prev);
    }
    out
}

fn build_macd(bars: &[Bar]) -> (ValueSeries, ValueSeries, ValueSeries) {
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let fast = ema_values(&closes, 12);
    let slow = ema_values(&closes, 26);
    let dif_vals: Vec<f64> = fast.iter().zip(&slow).map(|(f, s)| f - s).collect();
    let dea_vals = ema_values(&dif_vals, 9);

    let mut dif = ValueSeries::new();
    let mut dea = ValueSeries::new();
    let mut hist = ValueSeries::new();
    let dif_pts: Vec<(i64, Option<f64>)> = bars
        .iter()
        .zip(&dif_vals)
        .map(|(b, &v)| (b.timestamp, Some(v)))
        .collect();
    let dea_pts: Vec<(i64, Option<f64>)> = bars
        .iter()
        .zip(&dea_vals)
        .map(|(b, &v)| (b.timestamp, Some(v)))
        .collect();
    let hist_pts: Vec<(i64, Option<f64>)> = bars
        .iter()
        .zip(dif_vals.iter().zip(&dea_vals))
        .map(|(b, (&f, &s))| (b.timestamp, Some((f - s) * 2.0)))
        .collect();
    dif.try_replace_all(&dif_pts).unwrap();
    dea.try_replace_all(&dea_pts).unwrap();
    hist.try_replace_all(&hist_pts).unwrap();
    (dif, dea, hist)
}

fn build_osc(bars: &[Bar], period: usize) -> ValueSeries {
    let mut series = ValueSeries::new();
    let mut pts = Vec::with_capacity(bars.len());
    for (i, b) in bars.iter().enumerate() {
        let start = i.saturating_sub(period);
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for w in &bars[start..=i] {
            lo = lo.min(w.low);
            hi = hi.max(w.high);
        }
        let val = if (hi - lo) > 1e-9 {
            ((b.close - lo) / (hi - lo) * 100.0).clamp(0.0, 100.0)
        } else {
            50.0
        };
        pts.push((b.timestamp, Some(val)));
    }
    series.try_replace_all(&pts).unwrap();
    series
}

fn build_bars(rng: &mut u64, count: usize) -> Vec<Bar> {
    let start_ts = 1_764_518_400_000_i64;
    let mut price = 100.0_f64;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let open = price;
        let close = (open + next_rand(rng) * 1.4).clamp(82.0, 128.0);
        let high = open.max(close) + (next_rand(rng).abs() * 0.8 + 0.15);
        let low = open.min(close) - (next_rand(rng).abs() * 0.8 + 0.15);
        let volume = 400.0 + next_rand(rng).abs() * 2_200.0;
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

        let bounds = Bounds::centered(None, size(px(1160.0), px(760.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart · series_and_subpanes".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(SeriesSubpanesView::new))
            .detach_and_log_err(cx);
    });
}

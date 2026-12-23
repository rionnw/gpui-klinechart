//! Intraday time-sharing chart example demonstrating native mirrored dual-axis
//! scaling (`Right` = Price `Linear`, `Left` = `Chg %` `Percentage` anchored
//! at `PREV_CLOSE`, synchronized on zoom/pan/reset) alongside
//! `IndicatorOverlayController` (`Vwap` + `Volume`), `PriceLinePrimitive`,
//! and `LegendPrimitive`.
//!
//! Includes a toggle button to switch between mirrored dual-axis and
//! single-axis mode.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-overlays --example intraday_timesharing`

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::core::{Bar, ValueScaleMode, civil_time_parts};
use gpui_klinechart::{
    AreaStyle, ChartStyle, Color, KLineChart, LinePattern, LineStyle, MainSeriesStyle, PaneId,
    SeriesAppearance, SeriesStyle, TrendPalette, ValueScaleId,
};
use gpui_klinechart_indicators::{IndicatorId, IndicatorOverlayController, Volume, Vwap};
use gpui_klinechart_overlays::{
    LegendAnchor, LegendPrimitive, LegendStyle, PriceLineId, PriceLineLabelAlign,
    PriceLinePrimitive, PriceLineSpec,
};

const SYMBOL: &str = "600519.SH";
const PREV_CLOSE: f64 = 128.50;
/// `2026-03-02 09:30:00` in UTC+8 (`2026-03-02 01:30:00 UTC`), Unix milliseconds.
const SESSION_START_MS: i64 = 1_772_415_000_000;
const STEP_1M_MS: i64 = 60_000;
const MORNING_BARS: usize = 120;
const AFTERNOON_BARS: usize = 120;
const LUNCH_BREAK_MS: i64 = 90 * STEP_1M_MS;
const TZ_UTC8_SECONDS: i64 = 8 * 3_600;
const VOLUME_PANE: &str = "volume";
const VOLUME_PANE_WEIGHT: f64 = 0.28;

struct IntradayTimeSharingView {
    chart: Entity<KLineChart>,
    indicators: IndicatorOverlayController,
    vwap_id: IndicatorId,
    main_legend: Rc<RefCell<LegendPrimitive>>,
    volume_legend: Rc<RefCell<LegendPrimitive>>,
    price_lines: Rc<RefCell<PriceLinePrimitive>>,
    prev_close_line_id: PriceLineId,
    dark: bool,
    red_up: bool,
    dual_axis: bool,
    vwap_visible: bool,
    last_bar: Bar,
    last_vwap: Option<f64>,
    bar_count: usize,
    live_step: usize,
}

impl IntradayTimeSharingView {
    fn new(cx: &mut Context<Self>) -> Self {
        let bars = build_session_bars(MORNING_BARS + AFTERNOON_BARS);
        let initial_last = *bars.last().expect("session has bars");
        let bar_count = bars.len();
        let dark = true;
        let red_up = true;
        let volume_pane = PaneId::named(VOLUME_PANE);

        let main_legend = Rc::new(RefCell::new(LegendPrimitive::new()));
        {
            let mut legend = main_legend.borrow_mut();
            legend.set_title(Some(format!("{SYMBOL} · 1m")));
            legend.set_show_primary(true);
            legend.set_show_change(true);
            legend.set_show_volume(true);
            legend.set_show_series(true);
            legend
                .try_set_style(build_legend_style(dark))
                .expect("valid legend style");
        }
        let volume_legend = Rc::new(RefCell::new(
            LegendPrimitive::try_new(volume_pane.clone()).expect("valid volume pane"),
        ));
        {
            let mut legend = volume_legend.borrow_mut();
            legend.set_show_series(true);
            legend
                .try_set_style(build_legend_style(dark))
                .expect("valid volume legend style");
        }

        let price_lines = Rc::new(RefCell::new(
            PriceLinePrimitive::try_new(PaneId::Main).expect("valid main pane"),
        ));
        let prev_close_line_id = price_lines
            .borrow_mut()
            .try_add(build_prev_close_spec(dark))
            .expect("valid prev close line");

        let mut indicators = IndicatorOverlayController::new();
        let mut vwap_id = None;
        let chart = cx.new(|_| KLineChart::new());

        chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                chart
                    .try_set_style(build_chart_style(dark, red_up), cx)
                    .expect("valid chart style");
                chart
                    .try_set_bars(&bars, 0.08, cx)
                    .expect("valid intraday bars");
                chart
                    .try_set_main_series_style(
                        build_main_area_style(dark, red_up, initial_last.close),
                        cx,
                    )
                    .expect("valid area main series style");
                chart
                    .try_set_pane_scale_base(&PaneId::Main, Some(PREV_CLOSE), cx)
                    .expect("set prev close base");
                chart
                    .try_set_pane_scale_mode(&PaneId::Main, ValueScaleMode::Linear, cx)
                    .expect("set linear scale mode");
                configure_dual_axis(chart, true, cx);

                let added_vwap = indicators
                    .try_add_indicator(chart, Box::new(Vwap::new()), PaneId::Main, cx)
                    .expect("add vwap");
                indicators
                    .try_set_plot_appearance(
                        chart,
                        added_vwap,
                        "vwap",
                        build_vwap_appearance(dark),
                        cx,
                    )
                    .expect("style vwap");
                vwap_id = Some(added_vwap);

                indicators
                    .try_add_indicator(chart, Box::new(Volume::new()), volume_pane.clone(), cx)
                    .expect("add volume");
                chart
                    .try_set_pane_weight(&volume_pane, VOLUME_PANE_WEIGHT, cx)
                    .expect("set volume pane weight");

                chart
                    .try_add_primitive(Box::new(price_lines.clone()), cx)
                    .expect("add price lines");
                chart
                    .try_add_primitive(Box::new(main_legend.clone()), cx)
                    .expect("add main legend");
                chart
                    .try_add_primitive(Box::new(volume_legend.clone()), cx)
                    .expect("add volume legend");
                chart.fit_content(cx);
            });
        });

        let vwap_id = vwap_id.expect("vwap mounted");
        let last_vwap = latest_vwap_value(&indicators, vwap_id);

        Self {
            chart,
            indicators,
            vwap_id,
            main_legend,
            volume_legend,
            price_lines,
            prev_close_line_id,
            dark,
            red_up,
            dual_axis: true,
            vwap_visible: true,
            last_bar: initial_last,
            last_vwap,
            bar_count,
            live_step: 0,
        }
    }

    fn apply_visual_theme(&mut self, cx: &mut Context<Self>) {
        let style = build_chart_style(self.dark, self.red_up);
        let area_style = build_main_area_style(self.dark, self.red_up, self.last_bar.close);
        let vwap_appearance = build_vwap_appearance(self.dark);
        let legend_style = build_legend_style(self.dark);
        let prev_close_spec = build_prev_close_spec(self.dark);

        self.main_legend
            .borrow_mut()
            .try_set_style(legend_style.clone())
            .expect("valid legend style");
        self.volume_legend
            .borrow_mut()
            .try_set_style(legend_style)
            .expect("valid volume legend style");
        self.price_lines
            .borrow_mut()
            .try_update(self.prev_close_line_id, prev_close_spec)
            .expect("update prev close line");

        let vwap_id = self.vwap_id;
        self.chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                chart.try_set_style(style, cx).expect("valid chart style");
                chart
                    .try_set_main_series_style(area_style, cx)
                    .expect("valid area main series style");
                self.indicators
                    .try_set_plot_appearance(chart, vwap_id, "vwap", vwap_appearance, cx)
                    .expect("update vwap appearance");
                chart.invalidate_primitives(cx);
            });
        });
    }

    fn toggle_theme(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        self.apply_visual_theme(cx);
        cx.notify();
    }

    fn toggle_trend(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.red_up = !self.red_up;
        self.apply_visual_theme(cx);
        cx.notify();
    }

    fn toggle_scale(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dual_axis = !self.dual_axis;
        let dual_axis = self.dual_axis;
        self.chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                configure_dual_axis(chart, dual_axis, cx);
            });
        });
        cx.notify();
    }

    fn toggle_vwap(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.vwap_visible = !self.vwap_visible;
        let vwap_id = self.vwap_id;
        let visible = self.vwap_visible;
        self.chart.update(cx, |chart, cx| {
            self.indicators
                .try_set_indicator_visible(chart, vwap_id, visible, cx)
                .expect("toggle vwap visibility");
        });
        cx.notify();
    }

    fn step_live(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let next_bar = build_next_live_bar(self.last_bar, self.live_step);
        let prev_sign = (self.last_bar.close - PREV_CLOSE).total_cmp(&0.0);
        let next_sign = (next_bar.close - PREV_CLOSE).total_cmp(&0.0);

        let dark = self.dark;
        let red_up = self.red_up;
        self.chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                chart
                    .try_append(next_bar, cx)
                    .expect("append live tick bar");
                self.indicators
                    .try_sync_into(chart, cx)
                    .expect("sync indicators after live tick");
                if prev_sign != next_sign {
                    chart
                        .try_set_main_series_style(
                            build_main_area_style(dark, red_up, next_bar.close),
                            cx,
                        )
                        .expect("update area trend color");
                }
            });
        });
        self.live_step = self.live_step.saturating_add(1);
        self.last_bar = next_bar;
        self.bar_count = self.bar_count.saturating_add(1);
        self.last_vwap = latest_vwap_value(&self.indicators, self.vwap_id);
        cx.notify();
    }
}

fn button(
    id: &'static str,
    label: &'static str,
    active: bool,
    border: Hsla,
    active_bg: Hsla,
    text: Hsla,
    handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let mut el = div()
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
        .child(label);
    if active {
        el = el.bg(active_bg);
    }
    el
}

impl Render for IntradayTimeSharingView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.chart.read(cx).style();
        let bg = rgba(style.background.to_rgba_u32());
        let panel_bg = rgba(style.panel_background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());
        let muted = rgba(style.muted_text.to_rgba_u32());
        let trend = trend_palette(self.dark, self.red_up);
        let delta = self.last_bar.close - PREV_CLOSE;
        let pct = delta / PREV_CLOSE * 100.0;
        let delta_color = rgba(
            trend
                .for_values(self.last_bar.close, PREV_CLOSE)
                .to_rgba_u32(),
        );
        let vwap_color = rgba(vwap_amber(self.dark).to_rgba_u32());
        let active_bg = if self.dark {
            rgba(Color::from_rgb_hex(0x1e293b).to_rgba_u32())
        } else {
            rgba(Color::from_rgb_hex(0xe2e8f0).to_rgba_u32())
        };

        let last_price_text = format!("{:.2}", self.last_bar.close);
        let delta_text = format!("{delta:+.2}");
        let pct_text = format!("{pct:+.2}%");
        let prev_text = format!("{PREV_CLOSE:.2}");
        let vwap_text = self
            .last_vwap
            .filter(|v| v.is_finite())
            .map_or_else(|| "—".to_owned(), |v| format!("{v:.2}"));
        let session_meta = format!(
            "{} · {} bars",
            format_hhmm(self.last_bar.timestamp),
            self.bar_count
        );

        let scale_label = if self.dual_axis {
            "Axis: Dual"
        } else {
            "Axis: Single"
        };
        let vwap_label = if self.vwap_visible {
            "VWAP: On"
        } else {
            "VWAP: Off"
        };
        let trend_label = if self.red_up {
            "Trend: Red↑"
        } else {
            "Trend: Green↑"
        };
        let theme_label = if self.dark { "Light" } else { "Dark" };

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
                    .gap(px(12.0))
                    .px(px(14.0))
                    .py(px(8.0))
                    .bg(panel_bg)
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(14.0))
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_size(px(14.0))
                                            .child(SYMBOL),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child("Demo Equity · Intraday"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_size(px(15.0))
                                            .text_color(delta_color)
                                            .child(last_price_text),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(delta_color)
                                            .child(delta_text),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(delta_color)
                                            .child(pct_text),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(4.0))
                                    .text_size(px(12.0))
                                    .child(div().text_color(muted).child("VWAP"))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(vwap_color)
                                            .child(vwap_text),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(4.0))
                                    .text_size(px(12.0))
                                    .child(div().text_color(muted).child("Prev"))
                                    .child(div().text_color(text).child(prev_text)),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(session_meta),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(button(
                                "toggle-scale",
                                scale_label,
                                self.dual_axis,
                                border.into(),
                                active_bg.into(),
                                text.into(),
                                cx.listener(Self::toggle_scale),
                            ))
                            .child(button(
                                "toggle-vwap",
                                vwap_label,
                                self.vwap_visible,
                                border.into(),
                                active_bg.into(),
                                text.into(),
                                cx.listener(Self::toggle_vwap),
                            ))
                            .child(button(
                                "toggle-trend",
                                trend_label,
                                self.red_up,
                                border.into(),
                                active_bg.into(),
                                text.into(),
                                cx.listener(Self::toggle_trend),
                            ))
                            .child(button(
                                "toggle-theme",
                                theme_label,
                                false,
                                border.into(),
                                active_bg.into(),
                                text.into(),
                                cx.listener(Self::toggle_theme),
                            ))
                            .child(button(
                                "step-live",
                                "Step Live",
                                false,
                                border.into(),
                                active_bg.into(),
                                text.into(),
                                cx.listener(Self::step_live),
                            )),
                    ),
            )
            .child(
                div()
                    .id("chart-host")
                    .test_support()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .child(self.chart.clone()),
            )
    }
}

fn configure_dual_axis(chart: &mut KLineChart, enabled: bool, cx: &mut Context<KLineChart>) {
    if enabled {
        chart
            .try_ensure_pane_scale(&PaneId::Main, ValueScaleId::Left, cx)
            .expect("ensure left scale");
        chart
            .try_set_pane_scale_base_for(&PaneId::Main, &ValueScaleId::Left, Some(PREV_CLOSE), cx)
            .expect("set left prev close base");
        chart
            .try_set_pane_scale_mode_for(
                &PaneId::Main,
                &ValueScaleId::Left,
                ValueScaleMode::Percentage,
                cx,
            )
            .expect("set left percentage mode");
        chart
            .try_set_pane_left_scale_mirrored(&PaneId::Main, true, cx)
            .expect("mirror left scale to right");
    } else {
        chart
            .try_remove_pane_scale(&PaneId::Main, &ValueScaleId::Left, cx)
            .expect("remove left scale");
    }
}

fn trend_palette(dark: bool, red_up: bool) -> TrendPalette {
    match (dark, red_up) {
        (true, false) => TrendPalette::green_up_dark(),
        (true, true) => TrendPalette::red_up_dark(),
        (false, false) => TrendPalette::green_up_light(),
        (false, true) => TrendPalette::red_up_light(),
    }
}

fn vwap_amber(dark: bool) -> Color {
    if dark {
        Color::from_rgb_hex(0xf59e0b)
    } else {
        Color::from_rgb_hex(0xd97706)
    }
}

fn build_chart_style(dark: bool, red_up: bool) -> ChartStyle {
    let mut style = if dark {
        ChartStyle::dark()
    } else {
        ChartStyle::light()
    }
    .with_trend_palette(trend_palette(dark, red_up));
    style.time_zone_offset_seconds = TZ_UTC8_SECONDS;
    style.value_min_move = 0.01;
    style
}

fn build_main_area_style(dark: bool, red_up: bool, last_close: f64) -> MainSeriesStyle {
    let palette = trend_palette(dark, red_up);
    let accent = palette.for_values(last_close, PREV_CLOSE);
    let top_alpha = if dark { 72 } else { 52 };
    let mut area = if dark {
        AreaStyle::dark()
    } else {
        AreaStyle::light()
    };
    area.line.color = accent;
    area.line.width = 1.8;
    area.top_color = accent.with_alpha(top_alpha);
    area.bottom_color = accent.with_alpha(0);
    MainSeriesStyle::Scalar(SeriesStyle::Area(area))
}

fn build_vwap_appearance(dark: bool) -> SeriesAppearance {
    let mut line = LineStyle::default();
    line.color = vwap_amber(dark);
    line.width = 1.6;
    SeriesAppearance::Explicit(SeriesStyle::Line(line))
}

fn build_legend_style(dark: bool) -> LegendStyle {
    let (bg, border, text, muted) = if dark {
        (
            Color::from_rgb_hex(0x131722).with_alpha(205),
            Color::from_rgb_hex(0x2a2e39).with_alpha(180),
            Color::from_rgb_hex(0xd1d4dc),
            Color::from_rgb_hex(0x787b86),
        )
    } else {
        (
            Color::from_rgb_hex(0xffffff).with_alpha(215),
            Color::from_rgb_hex(0xe0e3eb).with_alpha(220),
            Color::from_rgb_hex(0x131722),
            Color::from_rgb_hex(0x6a6d78),
        )
    };
    LegendStyle::default()
        .with_anchor(LegendAnchor::TopLeft)
        .with_background_color(bg)
        .with_border_color(border)
        .with_text_color(text)
        .with_muted_text_color(muted)
}

fn build_prev_close_spec(dark: bool) -> PriceLineSpec {
    let color = if dark {
        Color::from_rgb_hex(0x94a3b8).with_alpha(210)
    } else {
        Color::from_rgb_hex(0x64748b).with_alpha(210)
    };
    PriceLineSpec::new(PREV_CLOSE)
        .with_color(color)
        .with_width(1.0)
        .with_pattern(LinePattern::Dashed {
            dash: 4.0,
            gap: 4.0,
        })
        .with_label("Prev Close")
        .with_label_align(PriceLineLabelAlign::Left)
        .with_show_axis_label(true)
        .with_include_in_autoscale(true)
}

fn latest_vwap_value(indicators: &IndicatorOverlayController, vwap_id: IndicatorId) -> Option<f64> {
    indicators
        .manager()
        .get_by_id(vwap_id)
        .and_then(|ind| ind.plots().first())
        .and_then(|plot| plot.values().last().copied().flatten())
}

fn format_hhmm(timestamp_ms: i64) -> String {
    let (_, _, _, hour, minute, _, _) = civil_time_parts(timestamp_ms, TZ_UTC8_SECONDS);
    format!("{hour:02}:{minute:02}")
}

fn session_timestamp(index: usize) -> i64 {
    let base = SESSION_START_MS + index as i64 * STEP_1M_MS;
    if index >= MORNING_BARS {
        base + LUNCH_BREAK_MS
    } else {
        base
    }
}

fn build_session_bars(count: usize) -> Vec<Bar> {
    let mut rng = 0x6005_1900_2026_0302_u64;
    let mut prev_close = PREV_CLOSE;
    let mut out = Vec::with_capacity(count);

    for i in 0..count {
        let t = i as f64 / count.max(1) as f64;
        // Morning opening spike, midday pullback below prev close, afternoon rally.
        let target = if t < 0.18 {
            PREV_CLOSE + (t / 0.18) * 2.15
        } else if t < 0.42 {
            PREV_CLOSE + 2.15 - ((t - 0.18) / 0.24) * 1.10
        } else if t < 0.65 {
            PREV_CLOSE + 1.05 - ((t - 0.42) / 0.23) * 2.15
        } else {
            PREV_CLOSE - 1.10 + ((t - 0.65) / 0.35) * 3.85
        };
        let wave = (i as f64 * 0.19).sin() * 0.22 + (i as f64 * 0.07).cos() * 0.14;
        let open = prev_close;
        let raw_close = target + wave + next_rand(&mut rng) * 0.18;
        let close = (raw_close * 100.0).round() / 100.0;
        let wick_up = 0.05 + next_rand(&mut rng).abs() * 0.24;
        let wick_dn = 0.05 + next_rand(&mut rng).abs() * 0.24;
        let high = ((open.max(close) + wick_up) * 100.0).round() / 100.0;
        let low = ((open.min(close) - wick_dn).max(0.01) * 100.0).round() / 100.0;
        // U-shaped intraday volume profile (heavier at open/close, calmer midday).
        let u_shape = (2.0 * t - 1.0).powi(2);
        let volume = (1_100.0 + u_shape * 4_600.0 + next_rand(&mut rng).abs() * 2_400.0).round();

        out.push(
            Bar::new(session_timestamp(i), open, high, low, close, volume)
                .expect("valid intraday bar"),
        );
        prev_close = close;
    }
    out
}

fn build_next_live_bar(last_bar: Bar, step: usize) -> Bar {
    const DELTAS: [f64; 10] = [
        0.24, -0.18, 0.36, -0.42, 0.51, -0.29, 0.15, -0.68, 0.44, 0.32,
    ];
    const VOLS: [f64; 10] = [
        4_800.0, 3_600.0, 6_200.0, 5_100.0, 7_400.0, 4_200.0, 3_900.0, 6_900.0, 5_700.0, 8_100.0,
    ];
    let idx = step % DELTAS.len();
    let open = last_bar.close;
    let close = ((open + DELTAS[idx]).max(0.01) * 100.0).round() / 100.0;
    let high = ((open.max(close) + 0.18) * 100.0).round() / 100.0;
    let low = ((open.min(close) - 0.16).max(0.01) * 100.0).round() / 100.0;
    let volume = VOLS[idx];
    Bar::new(
        last_bar.timestamp + STEP_1M_MS,
        open,
        high,
        low,
        close,
        volume,
    )
    .expect("valid live intraday bar")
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
                title: Some("gpui-klinechart · intraday_timesharing".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| {
            cx.new(IntradayTimeSharingView::new)
        })
        .detach_and_log_err(cx);
    });
}

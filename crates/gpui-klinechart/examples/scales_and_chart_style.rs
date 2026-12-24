//! Scale transforms, chart styling, chrome toggles, formatters, `ChartOptions`,
//! programmatic zoom, and host coordinate queries.
//!
//! Demonstrates:
//! - [`ValueScaleMode`] (`Linear`, `Logarithmic`, `Percentage`, `IndexedTo100`),
//!   explicit `try_set_pane_scale_base`, `try_set_pane_inverted`, and
//!   `try_set_pane_padding`.
//! - [`ChartStyle`] dark/light presets, `hollow_up_candles` with wick/border
//!   color overrides, dashed grid lines, flat-candle color, pane separator
//!   color/thickness, dashed/wide crosshair with rounded badge colors, custom
//!   last-price line color/width/pattern, and [`CrosshairMode`] (`Normal`,
//!   `Magnet`, `MagnetWeak`, `Hidden`).
//! - Built-in keyboard navigation (`Left`/`Right` pan, `Shift+Left`/`Right`
//!   1-bar pan, `+`/`=`/`-` zoom, `Home`/`End` scroll).
//! - Chrome visibility toggles (`show_horizontal_grid`, `show_vertical_grid`,
//!   `show_last_price_line`, `show_last_price_label`, `show_value_axis`,
//!   `show_time_axis`, `show_crosshair_horizontal`, `show_crosshair_vertical`)
//!   and `set_last_price_subtitle` countdown badge.
//! - Custom `value_formatter` and `time_formatter` callbacks.
//! - [`ChartOptions`] edge-locking & conflation flags, programmatic
//!   `try_zoom_by` / `restore_default_time_scale`, and render-time host queries
//!   (`time_to_x`, `value_to_y`, `pane_at_y`).
//!
//! Run with:
//! `cargo run -p gpui-klinechart --example scales_and_chart_style`

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::core::{Bar, ValueScaleMode, civil_time_parts};
use gpui_klinechart::{
    ChartOptions, ChartStyle, Color, CrosshairMode, KLineChart, LinePattern, PaneId, TimeFormatter,
    ValueFormatter,
};

const BAR_STEP_MS: i64 = 300_000;
const START_TS_MS: i64 = 1_764_518_400_000; // 2025-11-30 16:00:00.000 UTC

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScalePreset {
    Linear,
    Logarithmic,
    Percentage,
    IndexedTo100,
}

impl ScalePreset {
    fn next(self) -> Self {
        match self {
            Self::Linear => Self::Logarithmic,
            Self::Logarithmic => Self::Percentage,
            Self::Percentage => Self::IndexedTo100,
            Self::IndexedTo100 => Self::Linear,
        }
    }

    fn mode(self) -> ValueScaleMode {
        match self {
            Self::Linear => ValueScaleMode::Linear,
            Self::Logarithmic => ValueScaleMode::Logarithmic,
            Self::Percentage => ValueScaleMode::Percentage,
            Self::IndexedTo100 => ValueScaleMode::IndexedTo100,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::Logarithmic => "Log",
            Self::Percentage => "Percent",
            Self::IndexedTo100 => "Idx100",
        }
    }
}

fn next_crosshair_mode(mode: CrosshairMode) -> CrosshairMode {
    match mode {
        CrosshairMode::Normal => CrosshairMode::Magnet,
        CrosshairMode::Magnet => CrosshairMode::MagnetWeak,
        CrosshairMode::MagnetWeak => CrosshairMode::Hidden,
        _ => CrosshairMode::Normal,
    }
}

fn crosshair_label(mode: CrosshairMode) -> &'static str {
    match mode {
        CrosshairMode::Normal => "Normal",
        CrosshairMode::Magnet => "Magnet",
        CrosshairMode::MagnetWeak => "Weak",
        CrosshairMode::Hidden => "Hidden",
        _ => "Other",
    }
}

struct ScalesAndStyleView {
    chart: Entity<KLineChart>,
    hover_snapshot: Rc<RefCell<Option<(PaneId, i64, f64)>>>,
    anchor_base_price: f64,
    scale_preset: ScalePreset,
    explicit_base: bool,
    inverted: bool,
    wide_padding: bool,
    hollow_candles: bool,
    minimal_chrome: bool,
    show_crosshair_labels: bool,
    custom_formatters: bool,
    countdown_on: bool,
    locked_edges: bool,
    crosshair_mode: CrosshairMode,
    dark: bool,
}

impl ScalesAndStyleView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut rng = 0xcafe_babe_1234_5678_u64;
        let bars = build_bars(&mut rng, 180);
        let anchor_base_price = bars[bars.len() / 2].close;
        let hover_snapshot: Rc<RefCell<Option<(PaneId, i64, f64)>>> = Rc::new(RefCell::new(None));
        let hover_cb = hover_snapshot.clone();

        let chart = cx.new(|_| KLineChart::new());
        cx.observe(&chart, |_, _, cx| cx.notify()).detach();
        chart.update(cx, |chart, cx| {
            chart
                .try_set_bars(&bars, 0.08, cx)
                .expect("demo bars are valid");
            chart.set_last_price_subtitle(Some("02:45".to_owned()), cx);
            // Record hovered coordinates without re-borrowing `chart`.
            chart.set_on_crosshair_change(Some(Rc::new(move |info| {
                *hover_cb.borrow_mut() = info;
            })));
        });

        Self {
            chart,
            hover_snapshot,
            anchor_base_price,
            scale_preset: ScalePreset::Linear,
            explicit_base: false,
            inverted: false,
            wide_padding: false,
            hollow_candles: false,
            minimal_chrome: false,
            show_crosshair_labels: true,
            custom_formatters: false,
            countdown_on: true,
            locked_edges: false,
            crosshair_mode: CrosshairMode::Normal,
            dark: true,
        }
    }

    fn apply_style(&self, cx: &mut Context<Self>) {
        let style = build_style(
            self.dark,
            self.hollow_candles,
            self.minimal_chrome,
            self.show_crosshair_labels,
            self.custom_formatters,
        );
        self.chart.update(cx, |chart, cx| {
            chart.try_set_style(style, cx).expect("valid chart style");
        });
    }

    fn cycle_scale(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.scale_preset = self.scale_preset.next();
        let mode = self.scale_preset.mode();
        self.chart.update(cx, |chart, cx| {
            chart
                .try_set_pane_scale_mode(&PaneId::Main, mode, cx)
                .expect("switch value scale mode");
        });
        cx.notify();
    }

    fn toggle_base(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.explicit_base = !self.explicit_base;
        let base = self.explicit_base.then_some(self.anchor_base_price);
        self.chart.update(cx, |chart, cx| {
            chart
                .try_set_pane_scale_base(&PaneId::Main, base, cx)
                .expect("set explicit scale base");
        });
        cx.notify();
    }

    fn toggle_inverted(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.inverted = !self.inverted;
        let inverted = self.inverted;
        self.chart.update(cx, |chart, cx| {
            chart
                .try_set_pane_inverted(&PaneId::Main, inverted, cx)
                .expect("invert pane axis");
        });
        cx.notify();
    }

    fn toggle_padding(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.wide_padding = !self.wide_padding;
        let pad = if self.wide_padding { 0.22 } else { 0.08 };
        self.chart.update(cx, |chart, cx| {
            chart
                .try_set_pane_padding(&PaneId::Main, Some(pad), cx)
                .expect("set pane padding");
        });
        cx.notify();
    }

    fn toggle_hollow(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.hollow_candles = !self.hollow_candles;
        self.apply_style(cx);
        cx.notify();
    }

    fn toggle_chrome(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.minimal_chrome = !self.minimal_chrome;
        self.apply_style(cx);
        cx.notify();
    }

    fn toggle_crosshair_labels(
        &mut self,
        _: &MouseDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_crosshair_labels = !self.show_crosshair_labels;
        self.apply_style(cx);
        cx.notify();
    }

    fn toggle_formatters(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.custom_formatters = !self.custom_formatters;
        self.apply_style(cx);
        cx.notify();
    }

    fn toggle_countdown(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.countdown_on = !self.countdown_on;
        let subtitle = self.countdown_on.then(|| "02:45".to_owned());
        self.chart.update(cx, |chart, cx| {
            chart.set_last_price_subtitle(subtitle, cx);
        });
        cx.notify();
    }

    fn cycle_crosshair(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.crosshair_mode = next_crosshair_mode(self.crosshair_mode);
        let mode = self.crosshair_mode;
        self.chart.update(cx, |chart, cx| {
            chart.set_crosshair_mode(mode, cx);
        });
        cx.notify();
    }

    fn toggle_options(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.locked_edges = !self.locked_edges;
        let locked = self.locked_edges;
        self.chart.update(cx, |chart, cx| {
            let mut opts: ChartOptions = chart.options();
            opts.fix_left_edge = locked;
            opts.fix_right_edge = locked;
            opts.right_bar_stays_on_scroll = locked;
            opts.enable_conflation = !locked;
            chart
                .try_set_options(opts, cx)
                .expect("valid chart options");
        });
        cx.notify();
    }

    fn zoom_in(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.chart.update(cx, |chart, cx| {
            let _ = chart.try_zoom_by(1.25, None, cx).expect("zoom in");
        });
        cx.notify();
    }

    fn zoom_out(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.chart.update(cx, |chart, cx| {
            let _ = chart.try_zoom_by(0.8, None, cx).expect("zoom out");
        });
        cx.notify();
    }

    fn reset_zoom(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.chart.update(cx, |chart, cx| {
            chart.restore_default_time_scale(cx);
        });
        cx.notify();
    }

    fn toggle_theme(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        self.apply_style(cx);
        cx.notify();
    }
}

impl Render for ScalesAndStyleView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.chart.read(cx).style().clone();
        let bg = rgba(style.background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());
        let muted = rgba(style.muted_text.to_rgba_u32());
        let accent_bg = rgba(style.line_style(0).color.with_alpha(52).to_rgba_u32());
        let accent_border = rgba(style.line_style(0).color.to_rgba_u32());

        let hover = self.hover_snapshot.borrow().clone();
        let coord_readout = if let Some((pane, ts, val)) = hover {
            let chart_ref = self.chart.read(cx);
            let x = chart_ref.time_to_x(ts);
            let y = chart_ref.value_to_y(&pane, val);
            let pane_check = y.and_then(|py| chart_ref.pane_at_y(py));
            format!(
                "pane={pane} · val={val:.2} · x={} y={} · pane_at_y={}",
                x.map(|v| format!("{v:.0}"))
                    .unwrap_or_else(|| "—".to_owned()),
                y.map(|v| format!("{v:.0}"))
                    .unwrap_or_else(|| "—".to_owned()),
                pane_check
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| "—".to_owned()),
            )
        } else {
            let magnet_key = if cx.platform_info().is_mac() {
                "Cmd"
            } else {
                "Ctrl"
            };
            format!(
                "Move cursor over chart for time_to_x / value_to_y / pane_at_y (hold {magnet_key} for Magnet)"
            )
        };

        let btn = |id: &'static str, label: String, active: bool| {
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
                    .gap(px(6.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .border_b_1()
                    .border_color(border)
                    .child(
                        btn(
                            "scale-mode",
                            format!("Scale: {}", self.scale_preset.label()),
                            self.scale_preset != ScalePreset::Linear,
                        )
                        .on_mouse_down(MouseButton::Left, cx.listener(Self::cycle_scale)),
                    )
                    .child(
                        btn(
                            "scale-base",
                            if self.explicit_base {
                                format!("Base: {:.2}", self.anchor_base_price)
                            } else {
                                "Base: Auto".to_owned()
                            },
                            self.explicit_base,
                        )
                        .on_mouse_down(MouseButton::Left, cx.listener(Self::toggle_base)),
                    )
                    .child(
                        btn("invert", "Invert".to_owned(), self.inverted)
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::toggle_inverted)),
                    )
                    .child(
                        btn(
                            "padding",
                            if self.wide_padding {
                                "Pad: 22%"
                            } else {
                                "Pad: 8%"
                            }
                            .to_owned(),
                            self.wide_padding,
                        )
                        .on_mouse_down(MouseButton::Left, cx.listener(Self::toggle_padding)),
                    )
                    .child(
                        btn("hollow", "Hollow+Wick".to_owned(), self.hollow_candles)
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::toggle_hollow)),
                    )
                    .child(
                        btn("chrome", "Min Chrome".to_owned(), self.minimal_chrome)
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::toggle_chrome)),
                    )
                    .child(
                        btn(
                            "xhair-labels",
                            "Crosshair Lines".to_owned(),
                            self.show_crosshair_labels,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(Self::toggle_crosshair_labels),
                        ),
                    )
                    .child(
                        btn(
                            "formatters",
                            "Custom Fmt".to_owned(),
                            self.custom_formatters,
                        )
                        .on_mouse_down(MouseButton::Left, cx.listener(Self::toggle_formatters)),
                    )
                    .child(
                        btn("countdown", "Countdown".to_owned(), self.countdown_on)
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::toggle_countdown)),
                    )
                    .child(
                        btn(
                            "crosshair-mode",
                            format!("Crosshair: {}", crosshair_label(self.crosshair_mode)),
                            self.crosshair_mode != CrosshairMode::Normal,
                        )
                        .on_mouse_down(MouseButton::Left, cx.listener(Self::cycle_crosshair)),
                    )
                    .child(
                        btn(
                            "options",
                            if self.locked_edges {
                                "Opts: Locked"
                            } else {
                                "Opts: Free"
                            }
                            .to_owned(),
                            self.locked_edges,
                        )
                        .on_mouse_down(MouseButton::Left, cx.listener(Self::toggle_options)),
                    )
                    .child(
                        btn("zoom-in", "Zoom +".to_owned(), false)
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::zoom_in)),
                    )
                    .child(
                        btn("zoom-out", "Zoom -".to_owned(), false)
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::zoom_out)),
                    )
                    .child(
                        btn("reset-zoom", "Reset".to_owned(), false)
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::reset_zoom)),
                    )
                    .child(
                        btn(
                            "theme",
                            if self.dark {
                                "Theme: Dark"
                            } else {
                                "Theme: Light"
                            }
                            .to_owned(),
                            !self.dark,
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
            .child(
                div()
                    .h(px(24.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(10.0))
                    .border_t_1()
                    .border_color(border)
                    .text_size(px(11.0))
                    .text_color(muted)
                    .child("scales_and_chart_style · Keys: ←/→ pan (Shift=1 bar) · +/- zoom · Home/End")
                    .child(coord_readout),
            )
    }
}

fn build_style(
    dark: bool,
    hollow_candles: bool,
    minimal_chrome: bool,
    show_crosshair_labels: bool,
    custom_formatters: bool,
) -> ChartStyle {
    let mut style = if dark {
        ChartStyle::dark()
    } else {
        ChartStyle::light()
    };
    if hollow_candles {
        style.hollow_up_candles = true;
        style.up_wick = Some(Color::rgb(0x34, 0xd3, 0x99));
        style.down_wick = Some(Color::rgb(0xfb, 0x71, 0x85));
        style.up_border = Some(Color::rgb(0x10, 0xb9, 0x81));
        style.down_border = Some(Color::rgb(0xe1, 0x1d, 0x48));
        style.flat_candle = Some(Color::rgb(0x94, 0xa3, 0xb8));
        style.grid_line_pattern = LinePattern::Dashed {
            dash: 3.0,
            gap: 5.0,
        };
        style.pane_separator_color = Some(Color::rgb(0x38, 0xbd, 0xf8));
        style.pane_separator_thickness = 2.0;
        style.crosshair_width = 1.5;
        style.crosshair_pattern = LinePattern::Dashed {
            dash: 4.0,
            gap: 4.0,
        };
        style.crosshair_label_background = Some(Color::rgb(0x1e, 0x29, 0x3b));
        style.crosshair_label_text = Some(Color::rgb(0xf8, 0xfa, 0xfc));
        style.crosshair_label_corner_radius = 4.0;
        style.last_price_line_color = Some(Color::rgba(0x38, 0xbd, 0xf8, 0xc0));
        style.last_price_line_width = 1.5;
        style.last_price_line_pattern = LinePattern::Dashed {
            dash: 6.0,
            gap: 3.0,
        };
    }
    if minimal_chrome {
        style.show_horizontal_grid = false;
        style.show_vertical_grid = false;
        style.show_last_price_line = false;
        style.show_last_price_label = false;
        style.show_value_axis = false;
        style.show_time_axis = false;
    }
    style.show_crosshair_horizontal = show_crosshair_labels;
    style.show_crosshair_vertical = show_crosshair_labels;
    if custom_formatters {
        let value_fmt: ValueFormatter = Arc::new(|v| format!("${v:.2}"));
        let time_fmt: TimeFormatter = Arc::new(|ts| {
            let (_, m, d, hh, mm, _, _) = civil_time_parts(ts, 0);
            format!("{m:02}/{d:02} {hh:02}:{mm:02}")
        });
        style.value_formatter = Some(value_fmt);
        style.time_formatter = Some(time_fmt);
    }
    style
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
        gpui_klinechart::actions::bind_default_keybindings(cx);
        cx.activate(true);

        let bounds = Bounds::centered(None, size(px(1200.0), px(740.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart · scales_and_chart_style".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(ScalesAndStyleView::new))
            .detach_and_log_err(cx);
    });
}

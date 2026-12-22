//! Volume Profile (VPVR) overlay example built on [`VolumeProfilePrimitive`]
//! and [`LegendPrimitive`].
//!
//! Demonstrates:
//! - [`VolumeProfileScope`]: `VisibleRange` (VPVR), fixed timestamp `Range`,
//!   and multi-session `Sessions`.
//! - [`VolumeProfilePlacement`]: `Left` vs `Right` edge anchoring.
//! - [`VolumeProfileStyle`]: row count (`24` / `48`), Value Area percent
//!   (`70%` / `80%`), `show_poc_line`, and `show_poc_axis_tag`.
//! - Non-linear scale compatibility (`Linear` / `Logarithmic` + axis invert).
//! - Live tick streaming with automatic profile recomputation.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-overlays --example volume_profile`

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::core::{Bar, ValueScaleMode};
use gpui_klinechart::{ChartStyle, KLineChart, LinePattern, PaneId};
use gpui_klinechart_overlays::{
    LegendPrimitive, VolumeProfilePlacement, VolumeProfilePrimitive, VolumeProfileScope,
};

const START_TS_MS: i64 = 1_764_518_400_000; // 2025-11-30 16:00:00.000 UTC
const BAR_STEP_MS: i64 = 300_000;
const INITIAL_BARS: usize = 160;
const SESSION_LEN: usize = 40;
const TICKS_PER_BAR: u32 = 5;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScopePreset {
    VisibleRange,
    FixedRange,
    Sessions,
}

impl ScopePreset {
    fn next(self) -> Self {
        match self {
            Self::VisibleRange => Self::FixedRange,
            Self::FixedRange => Self::Sessions,
            Self::Sessions => Self::VisibleRange,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::VisibleRange => "Scope: Visible",
            Self::FixedRange => "Scope: Range",
            Self::Sessions => "Scope: Sessions",
        }
    }
}

struct VolumeProfileView {
    chart: Entity<KLineChart>,
    vp: Rc<RefCell<VolumeProfilePrimitive>>,
    scope_preset: ScopePreset,
    left_aligned: bool,
    fine_rows: bool,
    wide_va: bool,
    show_poc: bool,
    alt_line_styles: bool,
    log_scale: bool,
    inverted: bool,
    playing: bool,
    dark: bool,
    bar_count: usize,
    tick_in_bar: u32,
    last_bar: Bar,
    rng: u64,
    _task: Task<()>,
}

impl VolumeProfileView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut rng = 0x7050_2026_abcd_1234_u64;
        let bars = build_bars(&mut rng, INITIAL_BARS);
        let last_bar = *bars.last().expect("non-empty bars");

        let vp = Rc::new(RefCell::new(VolumeProfilePrimitive::new()));
        {
            let mut v = vp.borrow_mut();
            let mut style = v.style().clone();
            style.row_count = 24;
            style.width_ratio = 0.30;
            style.value_area_percent = 70.0;
            style.show_poc_line = true;
            style.show_poc_axis_tag = true;
            v.try_set_style(style).expect("valid volume profile style");
        }

        let chart = cx.new(|_| KLineChart::new());
        cx.observe(&chart, |_, _, cx| cx.notify()).detach();
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.08, cx).expect("valid bars");
            let mut legend = LegendPrimitive::new();
            legend.set_title(Some("BTCUSDT · 5m (VPVR)".to_owned()));
            legend.set_show_volume(true);
            chart
                .try_add_primitive(Box::new(vp.clone()), cx)
                .expect("mount volume profile");
            chart
                .try_add_primitive(Box::new(legend), cx)
                .expect("mount legend");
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
            vp,
            scope_preset: ScopePreset::VisibleRange,
            left_aligned: false,
            fine_rows: false,
            wide_va: false,
            show_poc: true,
            alt_line_styles: false,
            log_scale: false,
            inverted: false,
            playing: true,
            dark: true,
            bar_count: INITIAL_BARS,
            tick_in_bar: 0,
            last_bar,
            rng,
            _task,
        }
    }

    fn invalidate(&self, cx: &mut Context<Self>) {
        self.chart.update(cx, |chart, cx| {
            let _ = chart.invalidate_primitives(cx);
        });
        cx.notify();
    }

    fn apply_scope(&self) {
        let scope = match self.scope_preset {
            ScopePreset::VisibleRange => VolumeProfileScope::VisibleRange,
            ScopePreset::FixedRange => VolumeProfileScope::Range {
                start: START_TS_MS + 40 * BAR_STEP_MS,
                end: START_TS_MS + 110 * BAR_STEP_MS,
            },
            ScopePreset::Sessions => {
                let mut sessions = Vec::new();
                let mut start_idx = 0usize;
                while start_idx < self.bar_count {
                    let end_idx = (start_idx + SESSION_LEN).min(self.bar_count + 1);
                    sessions.push((
                        START_TS_MS + start_idx as i64 * BAR_STEP_MS,
                        START_TS_MS + end_idx as i64 * BAR_STEP_MS,
                    ));
                    start_idx += SESSION_LEN;
                }
                VolumeProfileScope::Sessions(sessions)
            }
        };
        self.vp
            .borrow_mut()
            .try_set_profile_scope(scope)
            .expect("valid profile scope");
    }

    fn on_tick(&mut self, cx: &mut Context<Self>) {
        if !self.playing {
            return;
        }
        self.tick_in_bar += 1;
        let next = if self.tick_in_bar >= TICKS_PER_BAR {
            self.tick_in_bar = 0;
            self.bar_count += 1;
            let open = self.last_bar.close;
            let close = (open + next_rand(&mut self.rng) * 0.9).clamp(86.0, 130.0);
            Bar::new(
                self.last_bar.timestamp + BAR_STEP_MS,
                open,
                open.max(close) + next_rand(&mut self.rng).abs() * 0.45 + 0.05,
                open.min(close) - next_rand(&mut self.rng).abs() * 0.45 - 0.05,
                close,
                400.0 + next_rand(&mut self.rng).abs() * 1_100.0,
            )
            .expect("valid new bar")
        } else {
            let close = (self.last_bar.close + next_rand(&mut self.rng) * 0.45).clamp(86.0, 130.0);
            Bar::new(
                self.last_bar.timestamp,
                self.last_bar.open,
                self.last_bar.high.max(close),
                self.last_bar.low.min(close),
                close,
                self.last_bar.volume + 65.0 + next_rand(&mut self.rng).abs() * 95.0,
            )
            .expect("valid forming bar")
        };
        self.last_bar = next;

        if self.scope_preset == ScopePreset::Sessions && self.tick_in_bar == 0 {
            self.apply_scope();
        }
        self.chart.update(cx, |chart, cx| {
            chart.try_upsert_last(next, cx).expect("upsert bar");
        });
    }

    fn toggle_style_field(
        &self,
        mutate: impl FnOnce(&mut gpui_klinechart_overlays::VolumeProfileStyle),
    ) {
        let mut style = self.vp.borrow().style().clone();
        mutate(&mut style);
        self.vp
            .borrow_mut()
            .try_set_style(style)
            .expect("valid volume profile style");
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

impl Render for VolumeProfileView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.chart.read(cx).style().clone();
        let bg = rgba(style.background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());
        let accent = rgba(style.line_style(0).color.with_alpha(52).to_rgba_u32());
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
                .bg(if active { accent } else { bg })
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
                    .child("volume_profile")
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(5.0))
                            .child(
                                btn(
                                    "scope",
                                    self.scope_preset.label(),
                                    self.scope_preset != ScopePreset::VisibleRange,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.scope_preset = this.scope_preset.next();
                                        this.apply_scope();
                                        this.invalidate(cx);
                                    }),
                                ),
                            )
                            .child(
                                btn(
                                    "side",
                                    if self.left_aligned {
                                        "Align: Left"
                                    } else {
                                        "Align: Right"
                                    },
                                    self.left_aligned,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.left_aligned = !this.left_aligned;
                                        this.vp.borrow_mut().set_placement(if this.left_aligned {
                                            VolumeProfilePlacement::Left
                                        } else {
                                            VolumeProfilePlacement::Right
                                        });
                                        this.invalidate(cx);
                                    }),
                                ),
                            )
                            .child(
                                btn(
                                    "rows",
                                    if self.fine_rows {
                                        "Rows: 48"
                                    } else {
                                        "Rows: 24"
                                    },
                                    self.fine_rows,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.fine_rows = !this.fine_rows;
                                        let rows = if this.fine_rows { 48 } else { 24 };
                                        this.toggle_style_field(|s| s.row_count = rows);
                                        this.invalidate(cx);
                                    }),
                                ),
                            )
                            .child(
                                btn(
                                    "va",
                                    if self.wide_va { "VA: 80%" } else { "VA: 70%" },
                                    self.wide_va,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.wide_va = !this.wide_va;
                                        let va = if this.wide_va { 80.0 } else { 70.0 };
                                        this.toggle_style_field(|s| s.value_area_percent = va);
                                        this.invalidate(cx);
                                    }),
                                ),
                            )
                            .child(btn("poc", "POC Line+Tag", self.show_poc).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.show_poc = !this.show_poc;
                                    let show = this.show_poc;
                                    this.toggle_style_field(|s| {
                                        s.show_poc_line = show;
                                        s.show_poc_axis_tag = show;
                                    });
                                    this.invalidate(cx);
                                }),
                            ))
                            .child(
                                btn(
                                    "line-styles",
                                    if self.alt_line_styles {
                                        "Lines: Dashed POC / Solid VA"
                                    } else {
                                        "Lines: Solid POC / Dashed VA"
                                    },
                                    self.alt_line_styles,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.alt_line_styles = !this.alt_line_styles;
                                        let alt = this.alt_line_styles;
                                        this.toggle_style_field(|s| {
                                            if alt {
                                                s.poc_line_width = 2.5;
                                                s.poc_line_pattern = LinePattern::Dashed {
                                                    dash: 6.0,
                                                    gap: 3.0,
                                                };
                                                s.value_area_line_width = 2.0;
                                                s.value_area_line_pattern = LinePattern::Solid;
                                            } else {
                                                s.poc_line_width = 1.5;
                                                s.poc_line_pattern = LinePattern::Solid;
                                                s.value_area_line_width = 1.0;
                                                s.value_area_line_pattern = LinePattern::Dashed {
                                                    dash: 4.0,
                                                    gap: 4.0,
                                                };
                                            }
                                        });
                                        this.invalidate(cx);
                                    }),
                                ),
                            )
                            .child(btn("log", "Log Scale", self.log_scale).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.log_scale = !this.log_scale;
                                    let mode = if this.log_scale {
                                        ValueScaleMode::Logarithmic
                                    } else {
                                        ValueScaleMode::Linear
                                    };
                                    this.chart.update(cx, |chart, cx| {
                                        let _ =
                                            chart.try_set_pane_scale_mode(&PaneId::Main, mode, cx);
                                    });
                                    cx.notify();
                                }),
                            ))
                            .child(btn("invert", "Invert", self.inverted).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.inverted = !this.inverted;
                                    let inv = this.inverted;
                                    this.chart.update(cx, |chart, cx| {
                                        let _ = chart.try_set_pane_inverted(&PaneId::Main, inv, cx);
                                    });
                                    cx.notify();
                                }),
                            ))
                            .child(
                                btn(
                                    "play",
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

fn build_bars(rng: &mut u64, count: usize) -> Vec<Bar> {
    let mut price = 104.0_f64;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let open = price;
        let drift = (i as f64 * 0.08).sin() * 0.35;
        let close = (open + drift + next_rand(rng) * 1.15).clamp(90.0, 126.0);
        let high = open.max(close) + (next_rand(rng).abs() * 0.65 + 0.15);
        let low = open.min(close) - (next_rand(rng).abs() * 0.65 + 0.15);
        let volume = 400.0 + next_rand(rng).abs() * 1_600.0;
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

        let bounds = Bounds::centered(None, size(px(1200.0), px(720.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart-overlays · volume_profile".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(VolumeProfileView::new))
            .detach_and_log_err(cx);
    });
}

//! End-to-end sub-second millisecond tick showcase combining:
//!
//! - Live simulated `500ms` / `100ms` candlestick stream with `100ms` tail upserts
//!   exercising `HH:MM:SS.mmm` time-axis & crosshair labels
//! - Live `IndicatorOverlayController` running `SuperTrend(10, 3.0)` (green up /
//!   red down), toggleable `Donchian(20)` / `Ichimoku::standard()` with
//!   `BandFillPrimitive` cloud fill, plus `Cci(20)` and `Obv` subpanes
//! - Live `VolumeProfilePrimitive` (VPVR) with `VisibleRange` / `Sessions` scope,
//!   `Left` / `Right` placement, and POC right-axis tag
//! - Reusable `ShapesInteractionHelper` driving `Select`, `TrendLine`, `Ray`,
//!   `ParallelChannel` (3-click), `FibRetracement`, `FibExtension` (3-click),
//!   `PriceDateRange` (ms duration), and `Stay Drawing` lock toggle
//! - Atomic Dark / Light theme switching
//!
//! Run with:
//! `cargo run -p gpui-klinechart-overlays --example subsecond_ticks`

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::*;
use gpui_klinechart::core::Bar;
use gpui_klinechart::{
    ChartStyle, Color, KLineChart, LineStyleOverrides, PaneId, SeriesAppearance,
};
use gpui_klinechart_indicators::{
    Cci, Donchian, Ichimoku, IndicatorId, IndicatorOverlayController, Obv, SuperTrend,
};
use gpui_klinechart_overlays::{
    BandFillId, BandFillPrimitive, BandFillSpec, DrawingTool, LegendPrimitive,
    ShapesInteractionHelper, ShapesPrimitive, VolumeProfilePlacement, VolumeProfilePrimitive,
    VolumeProfileScope,
};

const START_TS_MS: i64 = 1_764_518_400_000; // 2025-11-30 16:00:00.000 UTC
const INITIAL_BARS: usize = 160;
const SESSION_LEN_BARS: usize = 40;

struct SubsecondTicksView {
    chart: Entity<KLineChart>,
    indicators: IndicatorOverlayController,
    st_id: IndicatorId,
    ich_id: IndicatorId,
    dc_id: IndicatorId,
    band_fill: Rc<RefCell<BandFillPrimitive>>,
    cloud_band_id: BandFillId,
    vp: Rc<RefCell<VolumeProfilePrimitive>>,
    shapes: Rc<RefCell<ShapesPrimitive>>,
    helper: Rc<RefCell<ShapesInteractionHelper>>,
    status: Rc<RefCell<String>>,
    bar_interval_ms: i64,
    ticks_per_bar: u32,
    tick_in_bar: u32,
    bar_count_generated: usize,
    playing: bool,
    dark: bool,
    show_ichimoku: bool,
    show_donchian: bool,
    vp_sessions: bool,
    vp_left: bool,
    vp_poc_tag: bool,
    last_bar: Bar,
    rng: u64,
    _task: Task<()>,
}

impl SubsecondTicksView {
    fn new(cx: &mut Context<Self>) -> Self {
        let bar_interval_ms = 500_i64;
        let mut rng = 0x50b5_ec0d_cafe_2026_u64;
        let bars = build_bars(&mut rng, START_TS_MS, bar_interval_ms, INITIAL_BARS);
        let last_bar = *bars.last().expect("non-empty bars");

        let vp = Rc::new(RefCell::new(VolumeProfilePrimitive::new()));
        {
            let mut v = vp.borrow_mut();
            let mut style = v.style().clone();
            style.row_count = 28;
            style.width_ratio = 0.28;
            style.show_poc_axis_tag = true;
            v.try_set_style(style).expect("valid volume profile style");
        }

        let band_fill = Rc::new(RefCell::new(
            BandFillPrimitive::try_new(PaneId::Main).expect("valid main pane"),
        ));

        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).expect("valid main pane"),
        ));
        shapes.borrow_mut().set_show_axis_labels(true);

        let helper = Rc::new(RefCell::new(ShapesInteractionHelper::new()));
        let status = Rc::new(RefCell::new(
            "Live 500ms stream (100ms ticks) · Esc cancel/deselect · Del delete".to_owned(),
        ));

        let mut indicators = IndicatorOverlayController::new();
        let chart = cx.new(|_| KLineChart::new());
        cx.observe(&chart, |_, _, cx| cx.notify()).detach();

        let (st_id, ich_id, dc_id, cloud_band_id) = chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.08, cx).expect("valid bars");
            let mut main_legend = LegendPrimitive::new();
            main_legend.set_title(Some("MICRO·TICK".to_owned()));
            main_legend.set_show_volume(true);
            chart
                .try_add_primitive(Box::new(vp.clone()), cx)
                .expect("mount vpvr");
            chart
                .try_add_primitive(Box::new(band_fill.clone()), cx)
                .expect("mount cloud fill");
            chart
                .try_add_primitive(Box::new(shapes.clone()), cx)
                .expect("mount shapes");
            chart
                .try_add_primitive(Box::new(main_legend), cx)
                .expect("mount main legend");
            chart
                .try_add_primitive(
                    Box::new(LegendPrimitive::try_new(PaneId::named("cci")).unwrap()),
                    cx,
                )
                .expect("mount cci legend");
            chart
                .try_add_primitive(
                    Box::new(LegendPrimitive::try_new(PaneId::named("obv")).unwrap()),
                    cx,
                )
                .expect("mount obv legend");

            let st_id = indicators
                .try_add_indicator(
                    chart,
                    Box::new(SuperTrend::new(10, 3.0).expect("valid supertrend")),
                    PaneId::Main,
                    cx,
                )
                .expect("add supertrend");
            // Show only color-split green up / red down rails.
            let combined_sid = indicators.series_id(st_id, "supertrend").unwrap();
            chart
                .try_set_series_visible(combined_sid, false, cx)
                .expect("hide combined supertrend line");
            let mut up_overrides = LineStyleOverrides::default();
            up_overrides.color = Some(Color::from_rgb_hex(0x26a69a));
            up_overrides.width = Some(2.0);
            indicators
                .try_set_plot_appearance(
                    chart,
                    st_id,
                    "up",
                    SeriesAppearance::ThemeLine {
                        palette_slot: 0,
                        overrides: up_overrides,
                    },
                    cx,
                )
                .expect("style supertrend up");
            let mut down_overrides = LineStyleOverrides::default();
            down_overrides.color = Some(Color::from_rgb_hex(0xef5350));
            down_overrides.width = Some(2.0);
            indicators
                .try_set_plot_appearance(
                    chart,
                    st_id,
                    "down",
                    SeriesAppearance::ThemeLine {
                        palette_slot: 1,
                        overrides: down_overrides,
                    },
                    cx,
                )
                .expect("style supertrend down");

            let ich_id = indicators
                .try_add_indicator(chart, Box::new(Ichimoku::standard()), PaneId::Main, cx)
                .expect("add ichimoku");
            let senkou_a = indicators.series_id(ich_id, "senkou_a").unwrap();
            let senkou_b = indicators.series_id(ich_id, "senkou_b").unwrap();
            let cloud_band_id = band_fill
                .borrow_mut()
                .add(BandFillSpec::new(senkou_a, senkou_b));

            let dc_id = indicators
                .try_add_indicator(
                    chart,
                    Box::new(Donchian::new(20).expect("valid donchian")),
                    PaneId::Main,
                    cx,
                )
                .expect("add donchian");
            indicators
                .try_set_indicator_visible(chart, dc_id, false, cx)
                .expect("hide donchian initially");

            indicators
                .try_add_indicator(
                    chart,
                    Box::new(Cci::new(20).expect("valid cci")),
                    PaneId::named("cci"),
                    cx,
                )
                .expect("add cci");
            indicators
                .try_add_indicator(chart, Box::new(Obv::new()), PaneId::named("obv"), cx)
                .expect("add obv");

            let s_ptr = shapes.clone();
            let h_ptr = helper.clone();
            let st_ptr = status.clone();
            chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                let (was_placing, prev_tool) = {
                    let h = h_ptr.borrow();
                    (h.is_placing(), h.tool())
                };
                let action = {
                    let mut s = s_ptr.borrow_mut();
                    h_ptr.borrow_mut().handle_pointer_event(ev, &mut s)
                };
                let h = h_ptr.borrow();
                if h.is_placing() {
                    *st_ptr.borrow_mut() = format!(
                        "Placing {:?}: click next anchor (Esc/right-click cancels)",
                        h.tool()
                    );
                } else if action == gpui_klinechart::PointerAction::Consume
                    && was_placing
                    && matches!(ev.kind, gpui_klinechart::PointerEventKind::ContextMenu)
                {
                    *st_ptr.borrow_mut() = "Cancelled drawing".to_owned();
                } else if action == gpui_klinechart::PointerAction::Consume
                    && (was_placing || prev_tool != DrawingTool::Select)
                    && matches!(ev.kind, gpui_klinechart::PointerEventKind::Down)
                {
                    *st_ptr.borrow_mut() = if h.tool() == DrawingTool::Select {
                        format!("Committed {prev_tool:?} · returned to Select")
                    } else {
                        format!("Committed {prev_tool:?} · Stay Drawing active")
                    };
                }
                action
            })));

            let s_key = shapes.clone();
            let h_key = helper.clone();
            let st_key = status.clone();
            chart.set_on_key_down(Some(Rc::new(move |ev| {
                let handled = {
                    let mut s = s_key.borrow_mut();
                    h_key.borrow_mut().handle_key_down(ev, &mut s)
                };
                if handled {
                    *st_key.borrow_mut() = match ev.keystroke.key.as_str() {
                        "escape" => "Cancelled / deselected (Esc)".to_owned(),
                        _ => "Deleted selected shape".to_owned(),
                    };
                }
                handled
            })));

            (st_id, ich_id, dc_id, cloud_band_id)
        });

        let _task = cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                if weak.update(cx, |this, cx| this.on_tick(cx)).is_err() {
                    break;
                }
            }
        });

        Self {
            chart,
            indicators,
            st_id,
            ich_id,
            dc_id,
            band_fill,
            cloud_band_id,
            vp,
            shapes,
            helper,
            status,
            bar_interval_ms,
            ticks_per_bar: 5,
            tick_in_bar: 0,
            bar_count_generated: INITIAL_BARS,
            playing: true,
            dark: true,
            show_ichimoku: true,
            show_donchian: false,
            vp_sessions: false,
            vp_left: false,
            vp_poc_tag: true,
            last_bar,
            rng,
            _task,
        }
    }

    fn on_tick(&mut self, cx: &mut Context<Self>) {
        if !self.playing {
            return;
        }
        self.tick_in_bar += 1;
        let next_bar = if self.tick_in_bar >= self.ticks_per_bar {
            self.tick_in_bar = 0;
            self.bar_count_generated += 1;
            let open = self.last_bar.close;
            let drift = next_rand(&mut self.rng) * 0.45;
            let close = (open + drift).max(20.0);
            let high = open.max(close) + next_rand(&mut self.rng).abs() * 0.25;
            let low = (open.min(close) - next_rand(&mut self.rng).abs() * 0.25).max(1.0);
            Bar::new(
                self.last_bar.timestamp + self.bar_interval_ms,
                open,
                high,
                low,
                close,
                120.0 + next_rand(&mut self.rng).abs() * 200.0,
            )
            .expect("valid new tick bar")
        } else {
            let step = next_rand(&mut self.rng) * 0.30;
            let close = (self.last_bar.close + step).max(20.0);
            let high = self.last_bar.high.max(close);
            let low = self.last_bar.low.min(close).max(1.0);
            Bar::new(
                self.last_bar.timestamp,
                self.last_bar.open,
                high,
                low,
                close,
                self.last_bar.volume + 60.0 + next_rand(&mut self.rng).abs() * 90.0,
            )
            .expect("valid forming tick bar")
        };
        self.last_bar = next_bar;

        let update_sessions = self.vp_sessions && self.tick_in_bar == 0;
        let interval = self.bar_interval_ms;
        let count = self.bar_count_generated;
        if update_sessions {
            self.apply_vp_scope(count, interval);
        }

        self.chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                chart
                    .try_upsert_last(next_bar, cx)
                    .expect("upsert tick bar");
                self.indicators
                    .try_sync_into(chart, cx)
                    .expect("sync indicators");
            });
        });
    }

    fn apply_vp_scope(&self, bar_count: usize, interval_ms: i64) {
        let scope = if self.vp_sessions {
            let mut sessions = Vec::new();
            let mut start_idx = 0usize;
            while start_idx < bar_count {
                let end_idx = (start_idx + SESSION_LEN_BARS).min(bar_count + 1);
                sessions.push((
                    START_TS_MS + start_idx as i64 * interval_ms,
                    START_TS_MS + end_idx as i64 * interval_ms,
                ));
                start_idx += SESSION_LEN_BARS;
            }
            VolumeProfileScope::Sessions(sessions)
        } else {
            VolumeProfileScope::VisibleRange
        };
        self.vp
            .borrow_mut()
            .try_set_profile_scope(scope)
            .expect("valid volume profile scope");
    }

    fn switch_interval(&mut self, interval_ms: i64, ticks_per_bar: u32, cx: &mut Context<Self>) {
        if self.bar_interval_ms == interval_ms {
            return;
        }
        self.bar_interval_ms = interval_ms;
        self.ticks_per_bar = ticks_per_bar;
        self.tick_in_bar = 0;
        let bars = build_bars(&mut self.rng, START_TS_MS, interval_ms, INITIAL_BARS);
        self.bar_count_generated = INITIAL_BARS;
        self.last_bar = *bars.last().expect("non-empty bars");
        {
            let mut s = self.shapes.borrow_mut();
            s.clear();
            self.helper
                .borrow_mut()
                .set_tool(DrawingTool::Select, &mut s);
        }
        self.apply_vp_scope(self.bar_count_generated, interval_ms);
        self.chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.08, cx).expect("valid bars");
                self.indicators
                    .try_sync_into(chart, cx)
                    .expect("sync indicators");
            });
        });
        *self.status.borrow_mut() = format!("Switched to {interval_ms}ms bars");
        cx.notify();
    }

    fn set_tool(&mut self, tool: DrawingTool, cx: &mut Context<Self>) {
        {
            let mut s = self.shapes.borrow_mut();
            self.helper.borrow_mut().set_tool(tool, &mut s);
        }
        *self.status.borrow_mut() = match tool {
            DrawingTool::Select => "Select tool active".to_owned(),
            DrawingTool::ParallelChannel => {
                "ParallelChannel (3-click): base start -> base end -> offset".to_owned()
            }
            DrawingTool::FibExtension => {
                "FibExtension (3-click): start -> end -> retracement".to_owned()
            }
            other => format!("{other:?} tool active"),
        };
        self.chart.update(cx, |c, cx| {
            let _ = c.invalidate_primitives(cx);
        });
        cx.notify();
    }

    fn toggle_stay_drawing(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let mut h = self.helper.borrow_mut();
        let next = !h.stay_in_drawing_mode();
        h.set_stay_in_drawing_mode(next);
        *self.status.borrow_mut() = format!("Stay Drawing: {}", if next { "ON" } else { "OFF" });
        cx.notify();
    }

    fn toggle_ichimoku(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.show_ichimoku = !self.show_ichimoku;
        let show = self.show_ichimoku;
        let _ = self
            .band_fill
            .borrow_mut()
            .try_set_band_visible(self.cloud_band_id, show);
        self.chart.update(cx, |chart, cx| {
            self.indicators
                .try_set_indicator_visible(chart, self.ich_id, show, cx)
                .expect("toggle ichimoku");
        });
        cx.notify();
    }

    fn toggle_donchian(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.show_donchian = !self.show_donchian;
        let show = self.show_donchian;
        self.chart.update(cx, |chart, cx| {
            self.indicators
                .try_set_indicator_visible(chart, self.dc_id, show, cx)
                .expect("toggle donchian");
        });
        cx.notify();
    }

    fn toggle_supertrend(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let st_id = self.st_id;
        let up_sid = self.indicators.series_id(st_id, "up").unwrap();
        let dn_sid = self.indicators.series_id(st_id, "down").unwrap();
        self.chart.update(cx, |chart, cx| {
            let next = !chart.is_series_visible(up_sid).unwrap_or(true);
            chart
                .try_set_series_visible(up_sid, next, cx)
                .expect("toggle supertrend up");
            chart
                .try_set_series_visible(dn_sid, next, cx)
                .expect("toggle supertrend down");
        });
        cx.notify();
    }

    fn toggle_vp_scope(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.vp_sessions = !self.vp_sessions;
        self.apply_vp_scope(self.bar_count_generated, self.bar_interval_ms);
        self.chart.update(cx, |c, cx| {
            let _ = c.invalidate_primitives(cx);
        });
        cx.notify();
    }

    fn toggle_vp_placement(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.vp_left = !self.vp_left;
        let placement = if self.vp_left {
            VolumeProfilePlacement::Left
        } else {
            VolumeProfilePlacement::Right
        };
        self.vp.borrow_mut().set_placement(placement);
        self.chart.update(cx, |c, cx| {
            let _ = c.invalidate_primitives(cx);
        });
        cx.notify();
    }

    fn toggle_poc_tag(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.vp_poc_tag = !self.vp_poc_tag;
        let mut style = self.vp.borrow().style().clone();
        style.show_poc_axis_tag = self.vp_poc_tag;
        self.vp
            .borrow_mut()
            .try_set_style(style)
            .expect("valid vp style");
        self.chart.update(cx, |c, cx| {
            let _ = c.invalidate_primitives(cx);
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
            chart.try_set_style(style, cx).expect("valid chart style");
        });
        cx.notify();
    }
}

impl Render for SubsecondTicksView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.chart.read(cx).style().clone();
        let bg = rgba(style.background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());
        let muted = rgba(style.muted_text.to_rgba_u32());
        let accent = rgba(style.line_style(0).color.with_alpha(52).to_rgba_u32());
        let accent_border = rgba(style.line_style(0).color.to_rgba_u32());
        let active_tool = self.helper.borrow().tool();
        let stay_drawing = self.helper.borrow().stay_in_drawing_mode();
        let status_text = self.status.borrow().clone();
        let st_on = self
            .indicators
            .series_id(self.st_id, "up")
            .and_then(|sid| self.chart.read(cx).is_series_visible(sid))
            .unwrap_or(true);

        let btn = |id: &'static str, label: &'static str, active: bool| {
            div()
                .id(id)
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
                    .flex_col()
                    .gap(px(6.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child("subsecond_ticks")
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child(status_text),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(5.0))
                                    .child(
                                        btn(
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
                                        btn("tf-500ms", "500ms", self.bar_interval_ms == 500)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.switch_interval(500, 5, cx);
                                                }),
                                            ),
                                    )
                                    .child(
                                        btn("tf-100ms", "100ms", self.bar_interval_ms == 100)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.switch_interval(100, 2, cx);
                                                }),
                                            ),
                                    )
                                    .child(btn("toggle-st", "SuperTrend", st_on).on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(Self::toggle_supertrend),
                                    ))
                                    .child(
                                        btn("toggle-ich", "Ichimoku", self.show_ichimoku)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(Self::toggle_ichimoku),
                                            ),
                                    )
                                    .child(
                                        btn("toggle-dc", "Donchian", self.show_donchian)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(Self::toggle_donchian),
                                            ),
                                    )
                                    .child(
                                        btn(
                                            "toggle-vp-scope",
                                            if self.vp_sessions {
                                                "VP: Sessions"
                                            } else {
                                                "VP: Visible"
                                            },
                                            self.vp_sessions,
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(Self::toggle_vp_scope),
                                        ),
                                    )
                                    .child(
                                        btn(
                                            "toggle-vp-side",
                                            if self.vp_left {
                                                "VP: Left"
                                            } else {
                                                "VP: Right"
                                            },
                                            self.vp_left,
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(Self::toggle_vp_placement),
                                        ),
                                    )
                                    .child(
                                        btn("toggle-poc-tag", "POC Tag", self.vp_poc_tag)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(Self::toggle_poc_tag),
                                            ),
                                    )
                                    .child(
                                        btn(
                                            "toggle-theme",
                                            if self.dark {
                                                "Theme: Dark"
                                            } else {
                                                "Theme: Light"
                                            },
                                            false,
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(Self::toggle_theme),
                                        ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(5.0))
                            .child(
                                btn("tool-select", "Select", active_tool == DrawingTool::Select)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.set_tool(DrawingTool::Select, cx)
                                        }),
                                    ),
                            )
                            .child(
                                btn(
                                    "tool-trend",
                                    "TrendLine",
                                    active_tool == DrawingTool::TrendLine,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_tool(DrawingTool::TrendLine, cx)
                                    }),
                                ),
                            )
                            .child(
                                btn("tool-ray", "Ray", active_tool == DrawingTool::Ray)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.set_tool(DrawingTool::Ray, cx)
                                        }),
                                    ),
                            )
                            .child(
                                btn(
                                    "tool-channel",
                                    "ParallelChannel",
                                    active_tool == DrawingTool::ParallelChannel,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_tool(DrawingTool::ParallelChannel, cx)
                                    }),
                                ),
                            )
                            .child(
                                btn(
                                    "tool-fib-ret",
                                    "FibRetracement",
                                    active_tool == DrawingTool::FibRetracement,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_tool(DrawingTool::FibRetracement, cx)
                                    }),
                                ),
                            )
                            .child(
                                btn(
                                    "tool-fib-ext",
                                    "FibExtension",
                                    active_tool == DrawingTool::FibExtension,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_tool(DrawingTool::FibExtension, cx)
                                    }),
                                ),
                            )
                            .child(
                                btn(
                                    "tool-range",
                                    "PriceDateRange",
                                    active_tool == DrawingTool::PriceDateRange,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_tool(DrawingTool::PriceDateRange, cx)
                                    }),
                                ),
                            )
                            .child(
                                btn("toggle-stay", "Stay Drawing", stay_drawing).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::toggle_stay_drawing),
                                ),
                            ),
                    ),
            )
            .child(div().flex_1().min_h_0().w_full().child(self.chart.clone()))
    }
}

fn build_bars(rng: &mut u64, start_ts_ms: i64, interval_ms: i64, count: usize) -> Vec<Bar> {
    let mut price = 100.0_f64;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let open = price;
        let wave = (i as f64 * 0.14).sin() * 0.35;
        let close = (open + wave + next_rand(rng) * 0.6).max(20.0);
        let high = open.max(close) + next_rand(rng).abs() * 0.4 + 0.05;
        let low = (open.min(close) - next_rand(rng).abs() * 0.4 - 0.05).max(1.0);
        let volume = 250.0 + next_rand(rng).abs() * 900.0;
        out.push(
            Bar::new(
                start_ts_ms + i as i64 * interval_ms,
                open,
                high,
                low,
                close,
                volume,
            )
            .expect("valid synthetic bar"),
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

        let bounds = Bounds::centered(None, size(px(1280.0), px(780.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart-overlays · subsecond_ticks".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(SubsecondTicksView::new))
            .detach_and_log_err(cx);
    });
}

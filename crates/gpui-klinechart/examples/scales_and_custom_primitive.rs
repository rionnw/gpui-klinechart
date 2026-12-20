//! Kernel best-practice example covering scale transforms, styling switches,
//! custom formatters, pure scalar main series, per-point dynamic coloring,
//! `ChartOptions`, programmatic zoom, host coordinate queries, a custom
//! interactive [`Primitive`], and stateless [`paint_chart_frame`] rendering.
//!
//! Uses only `gpui-klinechart` and `gpui-kit` (zero dependency on
//! `gpui-klinechart-indicators` or `gpui-klinechart-overlays`).
//!
//! Run with:
//! `cargo run -p gpui-klinechart --example scales_and_custom_primitive`

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::*;
use gpui_klinechart::core::{
    Bar, ChartModel, ValueScale, ValueScaleMode, ValueSeries, civil_time_parts,
};
use gpui_klinechart::{
    ChartFrame, ChartOptions, ChartStyle, Color, HistogramStyle, KLineChart, LinePattern,
    MainSeriesStyle, PaneAxis, PaneId, PointerAction, PointerEventKind, Primitive, PrimitiveHit,
    PrimitiveHitPass, PrimitiveLayer, PrimitivePaintContext, PrimitiveScope, SeriesAppearance,
    SeriesId, SeriesStyle, TimeFormatter, ValueFormatter, paint_chart_frame,
};

const BAR_STEP_MS: i64 = 300_000;
const START_TS_MS: i64 = 1_764_518_400_000; // 2025-11-30 16:00:00.000 UTC
const ZONE_PART_ID: &str = "pivot_zone";

/// Custom interactive [`Primitive`] rendering a horizontal demand/pivot zone
/// behind series, contributing autoscale bounds + pixel margins, resolving a
/// right-axis tag via the shared overlap solver, and supporting both plot and
/// axis hit-testing.
struct PivotZonePrimitive {
    pane: PaneId,
    low: f64,
    high: f64,
    label: String,
    highlighted: bool,
}

impl PivotZonePrimitive {
    fn new(pane: PaneId, low: f64, high: f64, label: impl Into<String>) -> Self {
        Self {
            pane,
            low: low.min(high),
            high: low.max(high),
            label: label.into(),
            highlighted: false,
        }
    }

    fn mid(&self) -> f64 {
        (self.low + self.high) * 0.5
    }
}

impl Primitive for PivotZonePrimitive {
    fn scope(&self) -> PrimitiveScope {
        PrimitiveScope::Pane(self.pane.clone())
    }

    fn layer(&self) -> PrimitiveLayer {
        PrimitiveLayer::BehindSeries
    }

    fn autoscale_info(
        &self,
        _model: &ChartModel,
        visible_range: Range<usize>,
    ) -> Option<(f64, f64)> {
        (!visible_range.is_empty()).then_some((self.low, self.high))
    }

    fn autoscale_margins(
        &self,
        _model: &ChartModel,
        visible_range: Range<usize>,
        _style: &ChartStyle,
        _inverted: bool,
    ) -> (f64, f64) {
        if visible_range.is_empty() {
            (0.0, 0.0)
        } else {
            (12.0, 12.0)
        }
    }

    fn paint_plot(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        let (Some(y_hi), Some(y_lo)) = (ctx.value_to_y(self.high), ctx.value_to_y(self.low)) else {
            return;
        };
        let top = y_hi.min(y_lo);
        let bottom = y_hi.max(y_lo);
        let height = (bottom - top).max(1.0);
        let plot = ctx.plot_bounds();
        let plot_x = f32::from(plot.origin.x);
        let plot_w = f32::from(plot.size.width);

        let accent = if self.highlighted {
            Color::rgb(0xf5, 0x9e, 0x0b)
        } else {
            Color::rgb(0x38, 0xbd, 0xf8)
        };
        let fill_alpha = if self.highlighted { 62 } else { 32 };
        let fill_color = ctx.resolve_color(accent.with_alpha(fill_alpha));
        let border_color = ctx.resolve_color(accent.with_alpha(190));

        window.paint_quad(fill(
            Bounds::new(
                point(px(plot_x), px(top as f32)),
                size(px(plot_w), px(height as f32)),
            ),
            fill_color,
        ));
        let hairline = px(ctx.hairline() as f32);
        window.paint_quad(fill(
            Bounds::new(
                point(px(plot_x), px(ctx.snap(top) as f32)),
                size(px(plot_w), hairline),
            ),
            border_color,
        ));
        window.paint_quad(fill(
            Bounds::new(
                point(px(plot_x), px(ctx.snap(bottom) as f32)),
                size(px(plot_w), hairline),
            ),
            border_color,
        ));

        let label = if self.highlighted {
            format!("{} (selected — click to clear)", self.label)
        } else {
            format!("{} (click to highlight)", self.label)
        };
        let shaped = ctx.shape_text(window, &label, 11.0, ctx.palette().text, FontWeight::MEDIUM);
        let _ = shaped.paint(
            point(px(plot_x + 8.0), px((top + 4.0) as f32)),
            px(14.0),
            TextAlign::Left,
            None,
            window,
            cx,
        );
    }

    fn collect_value_axis_tags(&self, ctx: &PrimitivePaintContext<'_>, out: &mut Vec<f64>) {
        if let Some(y) = ctx.value_to_y(self.mid()) {
            out.push(y);
        }
    }

    fn paint_value_axis(&self, ctx: &PrimitivePaintContext<'_>, window: &mut Window, cx: &mut App) {
        let Some(tag_y) = ctx.resolved_value_axis_tag_y(0) else {
            return;
        };
        let bg = ctx.resolve_color(if self.highlighted {
            Color::rgb(0xf5, 0x9e, 0x0b)
        } else {
            Color::rgb(0x02, 0x84, 0xc7)
        });
        let text = ctx.resolve_color(Color::rgb(0xff, 0xff, 0xff));
        let label = format!("Z {}", ctx.format_value(self.mid()));
        let _ = ctx.paint_value_axis_tag(tag_y, &label, bg, text, window, cx);
    }

    fn hit_test(
        &self,
        pt: Point<Pixels>,
        pass: PrimitiveHitPass,
        ctx: &PrimitivePaintContext<'_>,
    ) -> Option<PrimitiveHit> {
        let px_x = f32::from(pt.x) as f64;
        let px_y = f32::from(pt.y) as f64;
        match pass {
            PrimitiveHitPass::Plot => {
                let (Some(y_hi), Some(y_lo)) =
                    (ctx.value_to_y(self.high), ctx.value_to_y(self.low))
                else {
                    return None;
                };
                let plot = ctx.plot_bounds();
                let left = f32::from(plot.origin.x) as f64;
                let right = left + f32::from(plot.size.width) as f64;
                let top = y_hi.min(y_lo);
                let bottom = y_hi.max(y_lo);
                if px_x >= left && px_x <= right && px_y >= top && px_y <= bottom {
                    return Some(PrimitiveHit::new(
                        ZONE_PART_ID,
                        Some(CursorStyle::PointingHand),
                    ));
                }
                None
            }
            PrimitiveHitPass::ValueAxis => {
                let tag_y = ctx.resolved_value_axis_tag_y(0)?;
                let b = ctx.value_axis_tag_bounds(tag_y);
                let left = f32::from(b.origin.x) as f64;
                let top = f32::from(b.origin.y) as f64;
                let right = left + f32::from(b.size.width) as f64;
                let bottom = top + f32::from(b.size.height) as f64;
                if px_x >= left && px_x <= right && px_y >= top && px_y <= bottom {
                    return Some(PrimitiveHit::new(
                        ZONE_PART_ID,
                        Some(CursorStyle::PointingHand),
                    ));
                }
                None
            }
            _ => None,
        }
    }
}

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

struct ScalesDemoView {
    chart: Entity<KLineChart>,
    overview_model: Rc<RefCell<ChartModel>>,
    overview_style: Rc<RefCell<ChartStyle>>,
    pivot_zone: Rc<RefCell<PivotZonePrimitive>>,
    hover_snapshot: Rc<RefCell<Option<(PaneId, i64, f64)>>>,
    zone_status: Rc<RefCell<String>>,
    bars: Vec<Bar>,
    older_bars: Vec<Bar>,
    momentum_id: SeriesId,
    anchor_base_price: f64,
    scale_preset: ScalePreset,
    explicit_base: bool,
    inverted: bool,
    wide_padding: bool,
    hollow_candles: bool,
    minimal_chrome: bool,
    custom_formatters: bool,
    scalar_main: bool,
    scalar_prepended: bool,
    locked_edges: bool,
    dark: bool,
    last_ts: i64,
    last_close: f64,
    rng: u64,
}

impl ScalesDemoView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut rng = 0xcafe_babe_1234_5678_u64;
        let all_bars = build_bars(&mut rng, 200);
        let older_bars = all_bars[..40].to_vec();
        let bars = all_bars[40..].to_vec();
        let last = *bars.last().expect("non-empty bars");
        let anchor_base_price = bars[bars.len() / 2].close;

        let zone_low = anchor_base_price - 2.2;
        let zone_high = anchor_base_price + 1.8;
        let pivot_zone = Rc::new(RefCell::new(PivotZonePrimitive::new(
            PaneId::Main,
            zone_low,
            zone_high,
            "Pivot Demand Zone",
        )));

        let hover_snapshot: Rc<RefCell<Option<(PaneId, i64, f64)>>> = Rc::new(RefCell::new(None));
        let zone_status = Rc::new(RefCell::new(
            "Click Pivot Zone (plot or axis tag) to toggle highlight".to_owned(),
        ));

        let (momentum_series, momentum_colors) = build_momentum(&bars);
        let chart = cx.new(|_| KLineChart::new());
        cx.observe(&chart, |_, _, cx| cx.notify()).detach();

        let mut momentum_id = None;
        let hover_cb = hover_snapshot.clone();
        let zone_cb = pivot_zone.clone();
        let status_cb = zone_status.clone();

        chart.update(cx, |chart, cx| {
            chart
                .try_set_bars(&bars, 0.08, cx)
                .expect("demo bars are valid");
            chart
                .try_add_primitive(Box::new(pivot_zone.clone()), cx)
                .expect("mount custom pivot zone");

            // External momentum histogram with per-point dynamic colors.
            let sid = chart
                .try_add_series(
                    momentum_series,
                    PaneId::named("momentum"),
                    SeriesAppearance::Explicit(SeriesStyle::Histogram(HistogramStyle::default())),
                    cx,
                )
                .expect("mount momentum series");
            chart
                .try_set_series_point_colors(sid, momentum_colors, cx)
                .expect("set initial momentum point colors");
            momentum_id = Some(sid);

            // Safe crosshair observation: record domain values without re-borrowing `chart`.
            chart.set_on_crosshair_change(Some(Rc::new(move |info| {
                *hover_cb.borrow_mut() = info;
            })));

            // Click interception on our custom `PivotZonePrimitive` triggers immediate repaint.
            chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                if ev.kind == PointerEventKind::Click {
                    let hit_zone = ev
                        .hit
                        .as_ref()
                        .is_some_and(|(_, hit)| hit.part_id.as_ref() == ZONE_PART_ID);
                    if hit_zone {
                        let mut z = zone_cb.borrow_mut();
                        z.highlighted = !z.highlighted;
                        *status_cb.borrow_mut() = if z.highlighted {
                            "Pivot Zone selected via hit_test (Plot or ValueAxis)".to_owned()
                        } else {
                            "Pivot Zone deselected".to_owned()
                        };
                        return PointerAction::Consume;
                    }
                }
                PointerAction::Propagate
            })));
        });

        let mut overview_model = ChartModel::default();
        overview_model
            .store_mut()
            .try_replace_all(&bars)
            .expect("init overview model");
        let overview_style = build_style(true, false, false, false);

        Self {
            chart,
            overview_model: Rc::new(RefCell::new(overview_model)),
            overview_style: Rc::new(RefCell::new(overview_style)),
            pivot_zone,
            hover_snapshot,
            zone_status,
            bars,
            older_bars,
            momentum_id: momentum_id.expect("momentum mounted"),
            anchor_base_price,
            scale_preset: ScalePreset::Linear,
            explicit_base: false,
            inverted: false,
            wide_padding: false,
            hollow_candles: false,
            minimal_chrome: false,
            custom_formatters: false,
            scalar_main: false,
            scalar_prepended: false,
            locked_edges: false,
            dark: true,
            last_ts: last.timestamp,
            last_close: last.close,
            rng,
        }
    }

    fn apply_style(&self, cx: &mut Context<Self>) {
        let style = build_style(
            self.dark,
            self.hollow_candles,
            self.minimal_chrome,
            self.custom_formatters,
        );
        *self.overview_style.borrow_mut() = style.clone();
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

    fn toggle_formatters(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.custom_formatters = !self.custom_formatters;
        self.apply_style(cx);
        cx.notify();
    }

    fn toggle_scalar_main(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.scalar_main = !self.scalar_main;
        self.scalar_prepended = false;
        let bars = self.bars.clone();
        let (mom_series, mom_colors) = build_momentum(&bars);
        let mom_id = self.momentum_id;
        let scalar_main = self.scalar_main;
        self.chart.update(cx, |chart, cx| {
            if scalar_main {
                let mut main_series = ValueSeries::new();
                let pts: Vec<(i64, Option<f64>)> =
                    bars.iter().map(|b| (b.timestamp, Some(b.close))).collect();
                main_series
                    .try_replace_all(&pts)
                    .expect("valid scalar main");
                let area = chart.style().area_style();
                chart
                    .try_set_main_series(main_series, SeriesStyle::Area(area), 0.08, cx)
                    .expect("switch to pure scalar main series");
            } else {
                chart
                    .try_set_bars(&bars, 0.08, cx)
                    .expect("restore OHLC bars");
            }
            chart
                .try_replace_series_points(mom_id, &mom_series_points(&mom_series), cx)
                .expect("align momentum series");
            chart
                .try_set_series_point_colors(mom_id, mom_colors, cx)
                .expect("restore momentum colors");
        });
        cx.notify();
    }

    fn prepend_scalar(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.scalar_main || self.scalar_prepended {
            return;
        }
        self.scalar_prepended = true;
        let pts: Vec<(i64, Option<f64>)> = self
            .older_bars
            .iter()
            .map(|b| (b.timestamp, Some(b.close)))
            .collect();
        self.chart.update(cx, |chart, cx| {
            chart
                .try_prepend_main_series_points(&pts, cx)
                .expect("prepend scalar history");
        });
        *self.zone_status.borrow_mut() = format!(
            "Prepended {} scalar points via try_prepend_main_series_points",
            pts.len()
        );
        cx.notify();
    }

    fn push_live_bar(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let prev_close = self.last_close;
        let open = prev_close;
        let close = (open + next_rand(&mut self.rng) * 1.6).clamp(80.0, 140.0);
        let high = open.max(close) + next_rand(&mut self.rng).abs() * 0.8 + 0.1;
        let low = open.min(close) - next_rand(&mut self.rng).abs() * 0.8 - 0.1;
        let ts = self.last_ts + BAR_STEP_MS;
        let bar = Bar::new(
            ts,
            open,
            high,
            low,
            close,
            900.0 + next_rand(&mut self.rng).abs() * 900.0,
        )
        .expect("valid tick bar");
        let delta = close - prev_close;
        let point_color = if delta >= 0.0 {
            Color::rgb(0x10, 0xb9, 0x81)
        } else {
            Color::rgb(0xef, 0x44, 0x44)
        };
        let mom_id = self.momentum_id;
        let scalar_main = self.scalar_main;
        let next_idx = self.bars.len();

        self.bars.push(bar);
        self.last_ts = ts;
        self.last_close = close;
        let _ = self.overview_model.borrow_mut().store_mut().try_append(bar);

        self.chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                if scalar_main {
                    chart
                        .try_upsert_main_series_last(ts, Some(close), cx)
                        .expect("append scalar main point");
                } else {
                    chart.try_append(bar, cx).expect("append OHLC bar");
                }
                chart
                    .try_upsert_series_last(mom_id, ts, Some(delta), cx)
                    .expect("append momentum point");
                chart
                    .try_set_series_point_color_at(mom_id, next_idx, Some(point_color), cx)
                    .expect("color appended momentum point");
            });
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

impl Render for ScalesDemoView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.chart.read(cx).style().clone();
        let bg = rgba(style.background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());
        let muted = rgba(style.muted_text.to_rgba_u32());
        let accent_bg = rgba(style.line_style(0).color.with_alpha(52).to_rgba_u32());
        let accent_border = rgba(style.line_style(0).color.to_rgba_u32());

        // Safe host coordinate queries performed in `render` (never inside callbacks).
        let hover = self.hover_snapshot.borrow().clone();
        let coord_readout = if let Some((pane, ts, val)) = hover {
            let chart_ref = self.chart.read(cx);
            let x = chart_ref.time_to_x(ts);
            let y = chart_ref.value_to_y(&pane, val);
            let pane_check = y.and_then(|py| chart_ref.pane_at_y(py));
            format!(
                "pane={} · val={val:.2} · x={} y={} · pane_at_y={}",
                pane,
                x.map(|v| format!("{v:.0}"))
                    .unwrap_or_else(|| "—".to_owned()),
                y.map(|v| format!("{v:.0}"))
                    .unwrap_or_else(|| "—".to_owned()),
                pane_check
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| "—".to_owned()),
            )
        } else {
            "Move cursor over chart for time_to_x / value_to_y / pane_at_y".to_owned()
        };
        let zone_highlighted = self.pivot_zone.borrow().highlighted;
        let zone_text = self.zone_status.borrow().clone();

        let btn = |id: &'static str, label: String, active: bool| {
            div()
                .id(id)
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

        let overview_model = self.overview_model.clone();
        let overview_style = self.overview_style.clone();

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
                            "formatters",
                            "Custom Fmt".to_owned(),
                            self.custom_formatters,
                        )
                        .on_mouse_down(MouseButton::Left, cx.listener(Self::toggle_formatters)),
                    )
                    .child(
                        btn(
                            "scalar-main",
                            if self.scalar_main {
                                "Main: Scalar Area"
                            } else {
                                "Main: OHLC"
                            }
                            .to_owned(),
                            self.scalar_main,
                        )
                        .on_mouse_down(MouseButton::Left, cx.listener(Self::toggle_scalar_main)),
                    )
                    .child(
                        btn(
                            "prepend-scalar",
                            if self.scalar_prepended {
                                "Prepended"
                            } else {
                                "Prepend Scalar"
                            }
                            .to_owned(),
                            self.scalar_main && !self.scalar_prepended,
                        )
                        .on_mouse_down(MouseButton::Left, cx.listener(Self::prepend_scalar)),
                    )
                    .child(
                        btn("append-bar", "+1 Tick".to_owned(), false)
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::push_live_bar)),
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
            .child(div().flex_1().min_h_0().w_full().child(self.chart.clone()))
            .child(
                div()
                    .h(px(22.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(10.0))
                    .border_t_1()
                    .border_color(border)
                    .text_size(px(11.0))
                    .text_color(if zone_highlighted { text } else { muted })
                    .child(zone_text)
                    .child(coord_readout),
            )
            // Stateless `ChartFrame` + `paint_chart_frame` mini-overview strip.
            .child(
                div()
                    .h(px(96.0))
                    .w_full()
                    .border_t_1()
                    .border_color(border)
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, (), window, cx| {
                                let mut model = overview_model.borrow().clone();
                                let style = overview_style.borrow().clone();
                                let len = model.view_len();
                                if len > 0 {
                                    let w = f32::from(bounds.size.width) as f64;
                                    let spacing = (w / len as f64).max(0.5);
                                    let _ = model.time_scale_mut().try_set_bar_spacing(spacing);
                                    let _ = model.time_scale_mut().try_set_right_offset(0.0);
                                }
                                let (lo, hi) = model
                                    .value_low_high_for_range(0..len)
                                    .unwrap_or((90.0, 110.0));
                                let span = (hi - lo).max(1.0);
                                let scale = ValueScale::new(
                                    ValueScaleMode::Linear,
                                    lo - span * 0.1,
                                    hi + span * 0.1,
                                )
                                .unwrap_or_else(|_| {
                                    ValueScale::new(ValueScaleMode::Linear, 0.0, 1.0)
                                        .expect("fallback scale")
                                });
                                let axis = PaneAxis::new(PaneId::Main, scale, 1.0);
                                let frame =
                                    ChartFrame::new(&model, std::slice::from_ref(&axis), &style)
                                        .with_main_series_style(MainSeriesStyle::Scalar(
                                            SeriesStyle::Area(style.area_style()),
                                        ))
                                        .with_conflation(true);
                                paint_chart_frame(frame, bounds, window, cx);
                            },
                        )
                        .size_full(),
                    ),
            )
    }
}

fn build_style(
    dark: bool,
    hollow_candles: bool,
    minimal_chrome: bool,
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
        style.crosshair_pattern = LinePattern::Dashed {
            dash: 4.0,
            gap: 4.0,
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
    if custom_formatters {
        let value_fmt: ValueFormatter = Rc::new(|v| format!("${v:.2}"));
        let time_fmt: TimeFormatter = Rc::new(|ts| {
            let (_, m, d, hh, mm, _, _) = civil_time_parts(ts, 0);
            format!("{m:02}/{d:02} {hh:02}:{mm:02}")
        });
        style.value_formatter = Some(value_fmt);
        style.time_formatter = Some(time_fmt);
    }
    style
}

fn mom_series_points(series: &ValueSeries) -> Vec<(i64, Option<f64>)> {
    series
        .timestamps()
        .iter()
        .copied()
        .zip(series.values().iter().copied())
        .collect()
}

fn build_momentum(bars: &[Bar]) -> (ValueSeries, Vec<Option<Color>>) {
    let up = Color::rgb(0x10, 0xb9, 0x81);
    let down = Color::rgb(0xef, 0x44, 0x44);
    let mut series = ValueSeries::new();
    let mut pts = Vec::with_capacity(bars.len());
    let mut colors = Vec::with_capacity(bars.len());
    for (i, bar) in bars.iter().enumerate() {
        let delta = if i == 0 {
            bar.close - bar.open
        } else {
            bar.close - bars[i - 1].close
        };
        pts.push((bar.timestamp, Some(delta)));
        colors.push(Some(if delta >= 0.0 { up } else { down }));
    }
    series.try_replace_all(&pts).expect("valid momentum points");
    (series, colors)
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
        cx.activate(true);

        let bounds = Bounds::centered(None, size(px(1200.0), px(800.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart · scales_and_custom_primitive".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(ScalesDemoView::new))
            .detach_and_log_err(cx);
    });
}

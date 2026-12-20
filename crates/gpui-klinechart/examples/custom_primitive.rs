//! Minimal canonical example of authoring a custom interactive [`Primitive`].
//!
//! Demonstrates `PivotZonePrimitive` implementing:
//! - [`Primitive::scope`] & [`Primitive::layer`] (`BehindSeries`).
//! - [`Primitive::autoscale_info`] & [`Primitive::autoscale_margins`].
//! - [`Primitive::paint_plot`] reading theme colors via `ctx.palette()` /
//!   `ctx.resolve_color(...)`.
//! - [`Primitive::collect_value_axis_tags`] & [`Primitive::paint_value_axis`]
//!   sharing the built-in right-axis tag overlap solver.
//! - [`Primitive::hit_test`] across both [`PrimitiveHitPass::Plot`] and
//!   [`PrimitiveHitPass::ValueAxis`].
//! - Click-to-toggle highlight via `set_on_pointer_event` +
//!   `invalidate_primitives`.
//!
//! Run with:
//! `cargo run -p gpui-klinechart --example custom_primitive`

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::core::{Bar, ChartModel};
use gpui_klinechart::{
    ChartStyle, Color, KLineChart, PaneId, PointerAction, PointerEventKind, Primitive,
    PrimitiveHit, PrimitiveHitPass, PrimitiveLayer, PrimitivePaintContext, PrimitiveScope,
};

const BAR_STEP_MS: i64 = 300_000;
const START_TS_MS: i64 = 1_764_518_400_000; // 2025-11-30 16:00:00.000 UTC
const ZONE_PART_ID: &str = "pivot_zone";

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
        let fill_color =
            ctx.resolve_color(accent.with_alpha(if self.highlighted { 64 } else { 32 }));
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
            format!("{} (click zone or axis tag)", self.label)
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
                let (top, bottom) = (y_hi.min(y_lo), y_hi.max(y_lo));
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

struct CustomPrimitiveView {
    chart: Entity<KLineChart>,
    pivot_zone: Rc<RefCell<PivotZonePrimitive>>,
    status: Rc<RefCell<String>>,
    dark: bool,
}

impl CustomPrimitiveView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut rng = 0x9e37_79b9_7f4a_7c15_u64;
        let bars = build_bars(&mut rng, 140);
        let anchor = bars[bars.len() / 2].close;
        let pivot_zone = Rc::new(RefCell::new(PivotZonePrimitive::new(
            PaneId::Main,
            anchor - 2.0,
            anchor + 1.8,
            "Pivot Demand Zone",
        )));
        let status = Rc::new(RefCell::new(
            "Click the shaded zone or its right-axis Z tag to toggle highlight".to_owned(),
        ));

        let chart = cx.new(|_| KLineChart::new());
        cx.observe(&chart, |_, _, cx| cx.notify()).detach();

        let zone_cb = pivot_zone.clone();
        let status_cb = status.clone();
        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.08, cx).expect("valid bars");
            chart
                .try_add_primitive(Box::new(pivot_zone.clone()), cx)
                .expect("mount custom pivot zone");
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
                            "Highlighted via hit_test (Plot or ValueAxis)".to_owned()
                        } else {
                            "Highlight cleared".to_owned()
                        };
                        return PointerAction::Consume;
                    }
                }
                PointerAction::Propagate
            })));
        });

        Self {
            chart,
            pivot_zone,
            status,
            dark: true,
        }
    }

    fn toggle_highlight(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let next = {
            let mut z = self.pivot_zone.borrow_mut();
            z.highlighted = !z.highlighted;
            z.highlighted
        };
        *self.status.borrow_mut() = if next {
            "Highlighted via toolbar + invalidate_primitives".to_owned()
        } else {
            "Highlight cleared via toolbar".to_owned()
        };
        self.chart.update(cx, |chart, cx| {
            let _ = chart.invalidate_primitives(cx);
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
            chart.try_set_style(style, cx).expect("valid style");
        });
        cx.notify();
    }
}

impl Render for CustomPrimitiveView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.chart.read(cx).style().clone();
        let bg = rgba(style.background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());
        let muted = rgba(style.muted_text.to_rgba_u32());
        let highlighted = self.pivot_zone.borrow().highlighted;
        let status_text = self.status.borrow().clone();

        let btn = |id: &'static str, label: &'static str, active: bool| {
            div()
                .id(id)
                .test_support()
                .px(px(9.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(if active { rgba(0xf59e_0bff) } else { border })
                .bg(if active { rgba(0xf59e_0b33) } else { bg })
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
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .px(px(12.0))
                    .py(px(7.0))
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child("custom_primitive")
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
                            .gap(px(6.0))
                            .child(btn("toggle-hl", "Toggle Zone", highlighted).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(Self::toggle_highlight),
                            ))
                            .child(
                                btn(
                                    "toggle-theme",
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
    let mut price = 100.0_f64;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let open = price;
        let close = (open + next_rand(rng) * 1.2).clamp(88.0, 118.0);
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

        let bounds = Bounds::centered(None, size(px(1160.0), px(700.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart · custom_primitive".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(CustomPrimitiveView::new))
            .detach_and_log_err(cx);
    });
}

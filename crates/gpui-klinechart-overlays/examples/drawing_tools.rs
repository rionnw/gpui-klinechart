//! Interactive drawing workbench built on [`ShapesPrimitive`] and
//! [`ShapesInteractionHelper`].
//!
//! Pre-seeds and supports interactive placement/editing of all shape kinds:
//! - `TrendLine`, `Ray` (`extend_right`), `ExtendedLine` (via tool),
//!   `HorizontalRay`, `HorizontalLine`, `VerticalLine`, `Rect`,
//!   `ParallelChannel`, `FibRetracement`, `FibExtension`, `TextCallout`, and
//!   `PriceDateRange` ruler.
//! - Toolbar toggles for `Stay Drawing`, right/bottom `Axis Tags`, live
//!   `Axis Tint` highlights while dragging/placing, `Clear All`, and
//!   dark/light atomic theme switching.
//! - Keyboard shortcuts: `Esc` cancels placement/drag or deselects;
//!   `Delete`/`Backspace` removes the selected shape.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-overlays --example drawing_tools`

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::*;
use gpui_klinechart::core::Bar;
use gpui_klinechart::{ChartStyle, Color, KLineChart, PaneId, PointerAction, PointerEventKind};
use gpui_klinechart_overlays::{
    DrawingTool, ShapeAnchor, ShapeEntity, ShapeHit, ShapeKind, ShapesInteractionHelper,
    ShapesPrimitive,
};

const START_TS_MS: i64 = 1_764_518_400_000; // 2025-11-30 16:00:00.000 UTC
const BAR_STEP_MS: i64 = 300_000;

struct DrawingToolsView {
    chart: Entity<KLineChart>,
    bars: Vec<Bar>,
    shapes: Rc<RefCell<ShapesPrimitive>>,
    helper: Rc<RefCell<ShapesInteractionHelper>>,
    status: Rc<RefCell<String>>,
    show_axis_tags: bool,
    show_axis_tint: bool,
    dark: bool,
}

impl DrawingToolsView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut rng = 0xd4a7_1001_cafe_babe_u64;
        let bars = build_bars(&mut rng, 150);

        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).expect("valid main pane"),
        ));
        seed_all_shapes(&mut shapes.borrow_mut(), &bars);

        let helper = Rc::new(RefCell::new(ShapesInteractionHelper::new()));
        let status = Rc::new(RefCell::new(
            "All 10 ShapeKinds (11 shapes) seeded · Select tool or draw · Esc cancels · Del deletes"
                .to_owned(),
        ));

        let chart = cx.new(|_| KLineChart::new());
        cx.observe(&chart, |_, _, cx| cx.notify()).detach();

        let s_ptr = shapes.clone();
        let h_ptr = helper.clone();
        let st_ptr = status.clone();
        let s_key = shapes.clone();
        let h_key = helper.clone();
        let st_key = status.clone();

        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.08, cx).expect("valid bars");
            chart
                .try_add_primitive(Box::new(shapes.clone()), cx)
                .expect("mount shapes primitive");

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
                        "Placing {:?}: click next anchor (Shift constrains, Esc cancels)",
                        h.tool()
                    );
                } else if action == PointerAction::Consume
                    && was_placing
                    && ev.kind == PointerEventKind::ContextMenu
                {
                    *st_ptr.borrow_mut() = "Cancelled placement".to_owned();
                } else if action == PointerAction::Consume
                    && (was_placing || prev_tool != DrawingTool::Select)
                    && ev.kind == PointerEventKind::Down
                {
                    *st_ptr.borrow_mut() = if h.tool() == DrawingTool::Select {
                        format!("Placed {prev_tool:?} · returned to Select")
                    } else {
                        format!("Placed {prev_tool:?} · Stay Drawing active")
                    };
                } else if ev.kind == PointerEventKind::Down {
                    let hit = ev.hit.as_ref().and_then(|(_, hit)| ShapeHit::parse(hit));
                    if let Some(sh) = hit {
                        *st_ptr.borrow_mut() = format!("Selected {sh:?}");
                    }
                }
                action
            })));

            chart.set_on_key_down(Some(Rc::new(move |ev| {
                let handled = {
                    let mut s = s_key.borrow_mut();
                    h_key.borrow_mut().handle_key_down(ev, &mut s)
                };
                if handled {
                    *st_key.borrow_mut() = match ev.keystroke.key.as_str() {
                        "escape" => "Cancelled / deselected via Esc".to_owned(),
                        _ => "Deleted selected shape".to_owned(),
                    };
                }
                handled
            })));
        });

        Self {
            chart,
            bars,
            shapes,
            helper,
            status,
            show_axis_tags: true,
            show_axis_tint: true,
            dark: true,
        }
    }

    fn invalidate(&self, cx: &mut Context<Self>) {
        self.chart.update(cx, |chart, cx| {
            let _ = chart.invalidate_primitives(cx);
        });
        cx.notify();
    }

    fn set_tool(&mut self, tool: DrawingTool, cx: &mut Context<Self>) {
        {
            let mut s = self.shapes.borrow_mut();
            self.helper.borrow_mut().set_tool(tool, &mut s);
        }
        *self.status.borrow_mut() = match tool {
            DrawingTool::Select => "Select: click shapes or drag handles/bodies".to_owned(),
            DrawingTool::ParallelChannel => {
                "ParallelChannel (3-click): base start -> base end -> offset".to_owned()
            }
            DrawingTool::FibExtension => {
                "FibExtension (3-click): impulse start -> impulse end -> retracement".to_owned()
            }
            other => format!("{other:?} tool active (Shift constrains, Esc cancels)"),
        };
        self.invalidate(cx);
    }

    fn toggle_stay_drawing(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let next = {
            let mut h = self.helper.borrow_mut();
            let next = !h.stay_in_drawing_mode();
            h.set_stay_in_drawing_mode(next);
            next
        };
        *self.status.borrow_mut() = format!("Stay Drawing: {}", if next { "ON" } else { "OFF" });
        cx.notify();
    }

    fn clear_all(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let mut s = self.shapes.borrow_mut();
        s.clear();
        self.helper
            .borrow_mut()
            .set_tool(DrawingTool::Select, &mut s);
        drop(s);
        *self.status.borrow_mut() = "Cleared all shapes".to_owned();
        self.invalidate(cx);
    }

    fn reseed_demo(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let mut s = self.shapes.borrow_mut();
        seed_all_shapes(&mut s, &self.bars);
        self.helper
            .borrow_mut()
            .set_tool(DrawingTool::Select, &mut s);
        drop(s);
        *self.status.borrow_mut() = "Restored all 11 pre-seeded shapes (10 ShapeKinds)".to_owned();
        self.invalidate(cx);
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

impl Render for DrawingToolsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.chart.read(cx).style().clone();
        let bg = rgba(style.background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());
        let muted = rgba(style.muted_text.to_rgba_u32());
        let accent = rgba(style.line_style(0).color.with_alpha(52).to_rgba_u32());
        let accent_border = rgba(style.line_style(0).color.to_rgba_u32());

        let (active_tool, stay_drawing) = {
            let h = self.helper.borrow();
            (h.tool(), h.stay_in_drawing_mode())
        };
        let shape_count = self.shapes.borrow().len();
        let status_text = self.status.borrow().clone();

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

        let tools = [
            ("t-sel", "Select", DrawingTool::Select),
            ("t-trend", "TrendLine", DrawingTool::TrendLine),
            ("t-ray", "Ray", DrawingTool::Ray),
            ("t-ext", "ExtendedLine", DrawingTool::ExtendedLine),
            ("t-hline", "H-Line", DrawingTool::HorizontalLine),
            ("t-hray", "H-Ray", DrawingTool::HorizontalRay),
            ("t-vline", "V-Line", DrawingTool::VerticalLine),
            ("t-rect", "Rect", DrawingTool::Rect),
            ("t-chan", "Channel", DrawingTool::ParallelChannel),
            ("t-fib-r", "FibRet", DrawingTool::FibRetracement),
            ("t-fib-e", "FibExt", DrawingTool::FibExtension),
            ("t-rng", "Range", DrawingTool::PriceDateRange),
        ];

        let mut tool_row = div().flex().flex_wrap().items_center().gap(px(5.0));
        for (id, label, tool) in tools {
            tool_row = tool_row.child(btn(id, label, active_tool == tool).on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| this.set_tool(tool, cx)),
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
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child("drawing_tools")
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(muted)
                                            .child(format!("{shape_count} shapes · {status_text}")),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(px(5.0))
                                    .child(btn("stay", "Stay Drawing", stay_drawing).on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(Self::toggle_stay_drawing),
                                    ))
                                    .child(
                                        btn("tags", "Axis Tags", self.show_axis_tags)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.show_axis_tags = !this.show_axis_tags;
                                                    this.shapes
                                                        .borrow_mut()
                                                        .set_show_axis_labels(this.show_axis_tags);
                                                    this.invalidate(cx);
                                                }),
                                            ),
                                    )
                                    .child(
                                        btn("tint", "Axis Tint", self.show_axis_tint)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| {
                                                    this.show_axis_tint = !this.show_axis_tint;
                                                    this.shapes
                                                        .borrow_mut()
                                                        .set_show_axis_highlights(
                                                            this.show_axis_tint,
                                                        );
                                                    this.invalidate(cx);
                                                }),
                                            ),
                                    )
                                    .child(btn("clear", "Clear All", false).on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(Self::clear_all),
                                    ))
                                    .child(btn("reseed", "Reset Demo", false).on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(Self::reseed_demo),
                                    ))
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
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(Self::toggle_theme),
                                        ),
                                    ),
                            ),
                    )
                    .child(tool_row),
            )
            .child(div().flex_1().min_h_0().w_full().child(self.chart.clone()))
    }
}

fn seed_all_shapes(s: &mut ShapesPrimitive, bars: &[Bar]) {
    s.clear();
    s.set_show_axis_labels(true);
    s.set_show_axis_highlights(true);

    // 1. TrendLine
    let trend = s
        .try_add(ShapeEntity::new(ShapeKind::TrendLine {
            start: ShapeAnchor::new(bars[55].timestamp, bars[55].low),
            end: ShapeAnchor::new(bars[92].timestamp, bars[92].high),
            extend_left: false,
            extend_right: false,
        }))
        .expect("trendline");
    // 2. Ray
    let mut ray = ShapeEntity::new(ShapeKind::ray(
        ShapeAnchor::new(bars[105].timestamp, bars[105].low),
        ShapeAnchor::new(bars[125].timestamp, bars[125].close),
    ));
    ray.style.color = Some(Color::from_rgb_hex(0x38bdf8));
    s.try_add(ray).expect("ray");
    // 3. HorizontalRay
    let mut hray = ShapeEntity::new(ShapeKind::HorizontalRay {
        anchor: ShapeAnchor::new(bars[90].timestamp, bars[90].low - 0.5),
    });
    hray.style.label = Some("H-Ray".to_owned());
    s.try_add(hray).expect("horizontal ray");
    // 4. HorizontalLine
    let mut hline = ShapeEntity::new(ShapeKind::HorizontalLine {
        price: bars[115].low - 1.2,
    });
    hline.style.color = Some(Color::from_rgb_hex(0xf59e0b));
    hline.style.label = Some("Support".to_owned());
    s.try_add(hline).expect("horizontal line");
    // 5. VerticalLine
    let mut vline = ShapeEntity::new(ShapeKind::VerticalLine {
        timestamp: bars[70].timestamp,
    });
    vline.style.label = Some("Session Open".to_owned());
    s.try_add(vline).expect("vertical line");
    // 6. Rect
    s.try_add(ShapeEntity::new(ShapeKind::Rect {
        start: ShapeAnchor::new(bars[78].timestamp, bars[78].low - 0.4),
        end: ShapeAnchor::new(bars[96].timestamp, bars[96].high + 0.4),
        fill_color: None,
        border_color: None,
        border_width: 1.5,
    }))
    .expect("rect");
    // 7. ParallelChannel
    let mut channel = ShapeEntity::new(ShapeKind::parallel_channel(
        ShapeAnchor::new(bars[18].timestamp, bars[18].low),
        ShapeAnchor::new(bars[46].timestamp, bars[46].low + 2.0),
        3.2,
    ));
    channel.style.color = Some(Color::from_rgb_hex(0xa78bfa));
    s.try_add(channel).expect("parallel channel");
    // 8. FibRetracement
    s.try_add(ShapeEntity::new(ShapeKind::fib_retracement(
        ShapeAnchor::new(bars[28].timestamp, bars[28].low),
        ShapeAnchor::new(bars[52].timestamp, bars[52].high),
    )))
    .expect("fib retracement");
    // 9. FibExtension
    s.try_add(ShapeEntity::new(ShapeKind::fib_extension(
        ShapeAnchor::new(bars[110].timestamp, bars[110].low),
        ShapeAnchor::new(bars[122].timestamp, bars[122].high),
        ShapeAnchor::new(bars[130].timestamp, bars[130].low + 0.5),
    )))
    .expect("fib extension");
    // 10. TextCallout
    s.try_add(ShapeEntity::new(ShapeKind::TextCallout {
        anchor: ShapeAnchor::new(bars[102].timestamp, bars[102].high + 1.0),
        text: "Breakout Callout".to_owned(),
        fill_color: None,
    }))
    .expect("text callout");
    // 11. PriceDateRange ruler
    s.try_add(ShapeEntity::new(ShapeKind::price_date_range(
        ShapeAnchor::new(bars[116].timestamp, bars[116].low),
        ShapeAnchor::new(bars[138].timestamp, bars[138].high),
    )))
    .expect("price date range");

    s.set_selected(Some(trend));
}

fn build_bars(rng: &mut u64, count: usize) -> Vec<Bar> {
    let mut price = 102.0_f64;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let open = price;
        let close = (open + next_rand(rng) * 1.25).clamp(90.0, 122.0);
        let high = open.max(close) + (next_rand(rng).abs() * 0.65 + 0.15);
        let low = open.min(close) - (next_rand(rng).abs() * 0.65 + 0.15);
        out.push(
            Bar::new(
                START_TS_MS + i as i64 * BAR_STEP_MS,
                open,
                high,
                low,
                close,
                500.0 + next_rand(rng).abs() * 1_600.0,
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

        let bounds = Bounds::centered(None, size(px(1260.0), px(760.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart-overlays · drawing_tools".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(DrawingToolsView::new))
            .detach_and_log_err(cx);
    });
}

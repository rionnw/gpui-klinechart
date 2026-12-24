//! Interactive drawing workbench built on [`ShapesPrimitive`] and
//! [`ShapesInteractionHelper`].
//!
//! Pre-seeds and supports interactive placement/editing of all shape kinds:
//! - `TrendLine` (optional inline stats), `Ray`, `ExtendedLine`,
//!   `HorizontalRay`, `HorizontalLine`, `VerticalLine`, `CrossLine`, `Rect`,
//!   `Ellipse`, `Triangle`, `ParallelChannel` (midline + extensions),
//!   `FibRetracement`, `FibExtension`, `TextCallout` (multiline + leader),
//!   `PriceDateRange`, `PriceRange`, `DateRange`, `RiskReward`, `Arrow`,
//!   `Polyline` (close-on-first-vertex, `Alt+Click` delete vertex, double-click
//!   insert vertex), `AnchoredVwap` (±σ bands), `Brush`, and `Highlighter`.
//! - `Shift+Click` quick measure ruler, `Cmd/Ctrl+Click/Drag` multi-select &
//!   marquee, `Alt+Drag` clone-on-drag, Z-order controls, `Stay Drawing`,
//!   `Magnet` (OHLC snap), `Undo`/`Redo`, custom style/handles, axis tags/tint,
//!   and dark/light theme switching.
//! - Keyboard shortcuts: `Esc` cancels placement/drag/measure or deselects;
//!   `Enter` commits a `Polyline`; `Cmd/Ctrl+Z` undoes; `Cmd/Ctrl+Shift+Z` or
//!   `Ctrl+Y` redoes; `Cmd/Ctrl+D` duplicates; `Arrow` keys nudge;
//!   `Delete`/`Backspace` removes selected unlocked shape(s).
//!
//! Run with:
//! `cargo run -p gpui-klinechart-overlays --example drawing_tools`

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::core::{Bar, BarStore};
use gpui_klinechart::{
    ChartStyle, Color, CrosshairMode, KLineChart, PaneId, PointerAction, PointerEventKind,
};
use gpui_klinechart_overlays::{
    DrawingTool, ShapeAnchor, ShapeEntity, ShapeHit, ShapeKind, ShapeStyle,
    ShapesInteractionHelper, ShapesPrimitive, VwapPriceSource,
};

const START_TS_MS: i64 = 1_764_518_400_000; // 2025-11-30 16:00:00.000 UTC
const BAR_STEP_MS: i64 = 300_000;
const MAGNET_KEY: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else {
    "Ctrl"
};

struct DrawingToolsView {
    chart: Entity<KLineChart>,
    bars: Vec<Bar>,
    shapes: Rc<RefCell<ShapesPrimitive>>,
    helper: Rc<RefCell<ShapesInteractionHelper>>,
    status: Rc<RefCell<String>>,
    show_axis_tags: bool,
    show_axis_tint: bool,
    custom_style: bool,
    dark: bool,
}

impl DrawingToolsView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut rng = 0xd4a7_1001_cafe_babe_u64;
        let bars = build_bars(&mut rng, 150);
        let mut bar_store = BarStore::new();
        bar_store.try_replace_all(&bars).expect("valid bar store");
        let bar_store = Rc::new(bar_store);

        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).expect("valid main pane"),
        ));
        seed_curated_shapes(&mut shapes.borrow_mut(), &bars);

        let status = Rc::new(RefCell::new(
            "Curated 5-shape analysis · Click 'All 16' to view every ShapeKind · Shift+Click Measure"
                .to_owned(),
        ));

        let chart = cx.new(|_| KLineChart::new());
        let helper = Rc::new(RefCell::new(ShapesInteractionHelper::new()));
        let h_obs = helper.clone();
        cx.observe(&chart, move |_, chart, cx| {
            let desired = h_obs.borrow().desired_cursor();
            chart.update(cx, |c, cx| c.set_cursor_override(desired, cx));
            cx.notify();
        })
        .detach();

        let s_ptr = shapes.clone();
        let h_ptr = helper.clone();
        let st_ptr = status.clone();
        let bs_ptr = bar_store.clone();
        let s_key = shapes.clone();
        let h_key = helper.clone();
        let st_key = status.clone();

        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.08, cx).expect("valid bars");
            let _ = chart.try_set_right_offset(8.0, cx);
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
                    h_ptr
                        .borrow_mut()
                        .handle_pointer_event_with_store(ev, &mut s, &bs_ptr)
                };
                let h = h_ptr.borrow();
                if h.is_placing() {
                    *st_ptr.borrow_mut() = if h.tool() == DrawingTool::Polyline {
                        "Placing Polyline: click vertices, double-click or Enter commits, Esc cancels"
                            .to_owned()
                    } else {
                        format!(
                            "Placing {:?}: click next anchor ({MAGNET_KEY} magnet, Shift line lock, Esc cancels)",
                            h.tool()
                        )
                    };
                } else if action == PointerAction::Consume
                    && was_placing
                    && ev.kind == PointerEventKind::ContextMenu
                {
                    *st_ptr.borrow_mut() = "Cancelled placement".to_owned();
                } else if action == PointerAction::Consume
                    && (was_placing || prev_tool != DrawingTool::Select)
                    && matches!(
                        ev.kind,
                        PointerEventKind::Down
                            | PointerEventKind::Up
                            | PointerEventKind::DoubleClick
                    )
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
                    let mods = ev.keystroke.modifiers;
                    let key = ev.keystroke.key.as_str();
                    *st_key.borrow_mut() = if (mods.platform || mods.control)
                        && ((mods.shift && key.eq_ignore_ascii_case("z"))
                            || key.eq_ignore_ascii_case("y"))
                    {
                        "Redid shape command".to_owned()
                    } else if (mods.platform || mods.control) && key.eq_ignore_ascii_case("z") {
                        "Undid shape command".to_owned()
                    } else if (mods.platform || mods.control) && key.eq_ignore_ascii_case("d") {
                        "Duplicated selected shape(s)".to_owned()
                    } else {
                        match key {
                            "escape" => "Cancelled / deselected via Esc".to_owned(),
                            "enter" => "Committed Polyline via Enter".to_owned(),
                            "left" | "arrowleft" | "right" | "arrowright" | "up" | "arrowup"
                            | "down" | "arrowdown" => "Nudged selected shape(s)".to_owned(),
                            _ => "Deleted selected shape(s)".to_owned(),
                        }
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
            custom_style: false,
            dark: true,
        }
    }

    fn invalidate(&self, cx: &mut Context<Self>) {
        let desired = self.helper.borrow().desired_cursor();
        self.chart.update(cx, |chart, cx| {
            chart.set_cursor_override(desired, cx);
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
            DrawingTool::LongPosition | DrawingTool::ShortPosition => {
                format!(
                    "{tool:?} (2-click): entry -> right timestamp & take-profit (1:2 default SL)"
                )
            }
            DrawingTool::Polyline => {
                "Polyline: click vertices, double-click or Enter commits, Esc cancels".to_owned()
            }
            other => {
                format!("{other:?} tool active ({MAGNET_KEY} magnet, Shift line lock, Esc cancels)")
            }
        };
        self.invalidate(cx);
    }

    fn toggle_magnet(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let next = {
            let mut h = self.helper.borrow_mut();
            let next = !h.is_magnet_enabled();
            h.set_magnet_enabled(next);
            next
        };
        self.chart.update(cx, |chart, cx| {
            let mode = if next {
                CrosshairMode::Magnet
            } else {
                CrosshairMode::Normal
            };
            chart.set_crosshair_mode(mode, cx);
        });
        *self.status.borrow_mut() = format!("OHLC Magnet: {}", if next { "ON" } else { "OFF" });
        cx.notify();
    }

    fn toggle_custom_style(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.custom_style = !self.custom_style;
        let style = if self.custom_style {
            ShapeStyle::default()
                .with_color(Color::from_rgb_hex(0x38bdf8))
                .with_width(2.0)
                .with_label_font_size(12.5)
                .with_label_color(Color::from_rgb_hex(0xf8fafc))
                .with_fill_alpha(72)
        } else {
            ShapeStyle::default()
        };
        self.helper
            .borrow_mut()
            .try_set_default_style(style)
            .expect("valid shape style");
        {
            let mut s = self.shapes.borrow_mut();
            if self.custom_style {
                s.try_set_handle_radius(6.0).expect("valid handle radius");
                s.set_handle_colors(
                    Some(Color::from_rgb_hex(0x0f172a)),
                    Some(Color::from_rgb_hex(0xf59e0b)),
                );
            } else {
                s.try_set_handle_radius(4.5).expect("valid handle radius");
                s.set_handle_colors(None, None);
            }
        }
        *self.status.borrow_mut() = format!(
            "Custom Style/Handles: {}",
            if self.custom_style { "ON" } else { "OFF" }
        );
        self.invalidate(cx);
    }

    fn undo_cmd(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let did = {
            let mut s = self.shapes.borrow_mut();
            self.helper.borrow_mut().undo(&mut s)
        };
        if did {
            *self.status.borrow_mut() = "Undid shape command".to_owned();
            self.invalidate(cx);
        }
    }

    fn redo_cmd(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let did = {
            let mut s = self.shapes.borrow_mut();
            self.helper.borrow_mut().redo(&mut s)
        };
        if did {
            *self.status.borrow_mut() = "Redid shape command".to_owned();
            self.invalidate(cx);
        }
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
        let mut h = self.helper.borrow_mut();
        h.clear_history();
        h.set_tool(DrawingTool::Select, &mut s);
        drop(h);
        drop(s);
        *self.status.borrow_mut() = "Cleared all shapes".to_owned();
        self.invalidate(cx);
    }

    fn bring_front(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let moved = {
            let mut s = self.shapes.borrow_mut();
            let sel = s.selected();
            sel.is_some_and(|id| {
                self.helper
                    .borrow_mut()
                    .bring_to_front_recorded(&mut s, id)
                    .is_some()
            })
        };
        if moved {
            *self.status.borrow_mut() = "Brought selected shape to front".to_owned();
            self.invalidate(cx);
        }
    }

    fn send_back(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let moved = {
            let mut s = self.shapes.borrow_mut();
            let sel = s.selected();
            sel.is_some_and(|id| {
                self.helper
                    .borrow_mut()
                    .send_to_back_recorded(&mut s, id)
                    .is_some()
            })
        };
        if moved {
            *self.status.borrow_mut() = "Sent selected shape to back".to_owned();
            self.invalidate(cx);
        }
    }

    fn reseed_demo(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let mut s = self.shapes.borrow_mut();
        seed_curated_shapes(&mut s, &self.bars);
        s.set_show_axis_labels(self.show_axis_tags);
        s.set_show_axis_highlights(self.show_axis_tint);
        let mut h = self.helper.borrow_mut();
        h.clear_history();
        h.set_tool(DrawingTool::Select, &mut s);
        drop(h);
        drop(s);
        *self.status.borrow_mut() = "Restored clean 5-shape analysis layout".to_owned();
        self.invalidate(cx);
    }

    fn seed_gallery(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let mut s = self.shapes.borrow_mut();
        seed_all_shapes(&mut s, &self.bars);
        s.set_show_axis_labels(self.show_axis_tags);
        s.set_show_axis_highlights(self.show_axis_tint);
        let mut h = self.helper.borrow_mut();
        h.clear_history();
        h.set_tool(DrawingTool::Select, &mut s);
        drop(h);
        drop(s);
        *self.status.borrow_mut() =
            "Loaded full 16-shape gallery (incl. Fib, AVWAP, Ellipse, Callout)".to_owned();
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
        let header_bg = if self.dark {
            rgba(Color::from_rgb_hex(0x131922).to_rgba_u32())
        } else {
            rgba(Color::from_rgb_hex(0xf8fafc).to_rgba_u32())
        };
        let btn_bg = if self.dark {
            rgba(Color::from_rgb_hex(0x1b2330).to_rgba_u32())
        } else {
            rgba(Color::from_rgb_hex(0xffffff).to_rgba_u32())
        };
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());
        let muted = rgba(style.muted_text.to_rgba_u32());
        let accent = rgba(style.line_style(0).color.with_alpha(44).to_rgba_u32());
        let accent_border = rgba(style.line_style(0).color.to_rgba_u32());

        let (active_tool, stay_drawing, magnet_on, can_undo, can_redo) = {
            let h = self.helper.borrow();
            (
                h.tool(),
                h.stay_in_drawing_mode(),
                h.is_magnet_enabled(),
                h.can_undo(),
                h.can_redo(),
            )
        };
        let shape_count = self.shapes.borrow().len();
        let status_text = self.status.borrow().clone();

        let btn = |id: &'static str, label: &'static str, active: bool| {
            div()
                .id(id)
                .test_support()
                .px(px(8.0))
                .py(px(3.5))
                .rounded(px(5.0))
                .border_1()
                .border_color(if active { accent_border } else { border })
                .bg(if active { accent } else { btn_bg })
                .text_size(px(11.5))
                .cursor_pointer()
                .child(label)
        };

        let tools = [
            ("t-sel", "Select", DrawingTool::Select),
            ("t-trend", "TrendLine", DrawingTool::TrendLine),
            ("t-ray", "Ray", DrawingTool::Ray),
            ("t-ext", "Extended", DrawingTool::ExtendedLine),
            ("t-hline", "H-Line", DrawingTool::HorizontalLine),
            ("t-hray", "H-Ray", DrawingTool::HorizontalRay),
            ("t-vline", "V-Line", DrawingTool::VerticalLine),
            ("t-cross", "Cross", DrawingTool::CrossLine),
            ("t-rect", "Rect", DrawingTool::Rect),
            ("t-ell", "Ellipse", DrawingTool::Ellipse),
            ("t-tri", "Triangle", DrawingTool::Triangle),
            ("t-chan", "Channel", DrawingTool::ParallelChannel),
            ("t-fib-r", "FibRet", DrawingTool::FibRetracement),
            ("t-fib-e", "FibExt", DrawingTool::FibExtension),
            ("t-rng", "P&D Range", DrawingTool::PriceDateRange),
            ("t-prng", "PriceRng", DrawingTool::PriceRange),
            ("t-drng", "DateRng", DrawingTool::DateRange),
            ("t-long", "Long R:R", DrawingTool::LongPosition),
            ("t-short", "Short R:R", DrawingTool::ShortPosition),
            ("t-arrow", "Arrow", DrawingTool::Arrow),
            ("t-poly", "Polyline", DrawingTool::Polyline),
            ("t-avwap", "AVWAP", DrawingTool::AnchoredVwap),
            ("t-brush", "Brush", DrawingTool::Brush),
            ("t-hi", "Highlight", DrawingTool::Highlighter),
            ("t-txt", "Callout", DrawingTool::TextCallout),
            ("t-erase", "Eraser", DrawingTool::Eraser),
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
                    .px(px(14.0))
                    .py(px(8.0))
                    .bg(header_bg)
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Drawing Workbench"),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(format!("{shape_count} shapes · {status_text}")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(5.0))
                            .child(btn("stay", "Stay Drawing", stay_drawing).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(Self::toggle_stay_drawing),
                            ))
                            .child(
                                btn("magnet", "Magnet", magnet_on).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::toggle_magnet),
                                ),
                            )
                            .child(
                                btn("undo", "Undo", can_undo)
                                    .on_mouse_down(MouseButton::Left, cx.listener(Self::undo_cmd)),
                            )
                            .child(
                                btn("redo", "Redo", can_redo)
                                    .on_mouse_down(MouseButton::Left, cx.listener(Self::redo_cmd)),
                            )
                            .child(btn("style", "Style", self.custom_style).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(Self::toggle_custom_style),
                            ))
                            .child(btn("tags", "Axis Tags", self.show_axis_tags).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.show_axis_tags = !this.show_axis_tags;
                                    this.shapes
                                        .borrow_mut()
                                        .set_show_axis_labels(this.show_axis_tags);
                                    this.invalidate(cx);
                                }),
                            ))
                            .child(btn("tint", "Axis Tint", self.show_axis_tint).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.show_axis_tint = !this.show_axis_tint;
                                    this.shapes
                                        .borrow_mut()
                                        .set_show_axis_highlights(this.show_axis_tint);
                                    this.invalidate(cx);
                                }),
                            ))
                            .child(
                                btn("front", "Front", false).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::bring_front),
                                ),
                            )
                            .child(
                                btn("back", "Back", false)
                                    .on_mouse_down(MouseButton::Left, cx.listener(Self::send_back)),
                            )
                            .child(
                                btn("clear", "Clear All", false)
                                    .on_mouse_down(MouseButton::Left, cx.listener(Self::clear_all)),
                            )
                            .child(
                                btn("reseed", "Clean Demo", false).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::reseed_demo),
                                ),
                            )
                            .child(
                                btn("seed-all", "All 16", false).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::seed_gallery),
                                ),
                            )
                            .child(
                                btn(
                                    "theme",
                                    if self.dark { "Light" } else { "Dark" },
                                    !self.dark,
                                )
                                .on_mouse_down(MouseButton::Left, cx.listener(Self::toggle_theme)),
                            ),
                    )
                    .child(tool_row),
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

/// Seeds a clean, non-overlapping 5-shape technical analysis scene so every
/// drawing and axis tag reads clearly at a glance.
fn seed_curated_shapes(s: &mut ShapesPrimitive, bars: &[Bar]) {
    s.clear();
    s.set_show_axis_labels(true);
    s.set_show_axis_highlights(true);

    // 1. Rising ParallelChannel framing the left-side leg.
    let ch_start = (12..26)
        .min_by(|&a, &b| bars[a].low.total_cmp(&bars[b].low))
        .unwrap_or(16);
    let ch_end = (38..52)
        .min_by(|&a, &b| bars[a].low.total_cmp(&bars[b].low))
        .unwrap_or(44);
    let mut channel = ShapeEntity::new(ShapeKind::parallel_channel(
        ShapeAnchor::new(bars[ch_start].timestamp, bars[ch_start].low),
        ShapeAnchor::new(bars[ch_end].timestamp, bars[ch_end].low),
        3.0,
    ));
    channel.style = ShapeStyle::default()
        .with_color(Color::from_rgb_hex(0xa78bfa))
        .with_fill_alpha(26);
    s.try_add(channel).expect("parallel channel");

    // 2. Selected TrendLine with live inline delta stats and axis tags/highlights.
    let tr_start = (52..68)
        .min_by(|&a, &b| bars[a].low.total_cmp(&bars[b].low))
        .unwrap_or(58);
    let tr_end = (74..92)
        .max_by(|&a, &b| bars[a].high.total_cmp(&bars[b].high))
        .unwrap_or(84);
    let mut trend = ShapeEntity::new(ShapeKind::TrendLine {
        start: ShapeAnchor::new(bars[tr_start].timestamp, bars[tr_start].low),
        end: ShapeAnchor::new(bars[tr_end].timestamp, bars[tr_end].high),
        extend_left: false,
        extend_right: false,
        show_stats: true,
    });
    trend.style = ShapeStyle::default()
        .with_color(Color::from_rgb_hex(0x38bdf8))
        .with_width(1.75);
    let trend_id = s.try_add(trend).expect("trendline");

    // 3. Clean HorizontalLine marking major swing support.
    let min_low = bars.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
    let mut support = ShapeEntity::new(ShapeKind::HorizontalLine {
        price: ((min_low + 0.6) * 100.0).round() / 100.0,
    });
    support.style = ShapeStyle::default()
        .with_color(Color::from_rgb_hex(0xf59e0b))
        .with_label("Key Support");
    s.try_add(support).expect("support line");

    // 4. Clean Long Position (Risk/Reward) box on the mid-right setup.
    let rr_idx = 96;
    let entry_p = bars[rr_idx].close;
    s.try_add(ShapeEntity::new(ShapeKind::long_position(
        ShapeAnchor::new(bars[rr_idx].timestamp, entry_p),
        ShapeAnchor::new(bars[rr_idx].timestamp, entry_p - 1.6),
        ShapeAnchor::new(bars[116].timestamp, entry_p + 3.2),
    )))
    .expect("long position");

    // 5. Anchored VWAP with subtle ±1σ envelope on the right breakout leg.
    let mut avwap = ShapeEntity::new(ShapeKind::AnchoredVwap {
        anchor_timestamp: bars[118].timestamp,
        source: VwapPriceSource::Hlc3,
        std_dev_bands: vec![1.0],
    });
    avwap.style = ShapeStyle::default()
        .with_color(Color::from_rgb_hex(0x2dd4bf))
        .with_width(1.5);
    s.try_add(avwap).expect("anchored vwap");

    s.set_selected(Some(trend_id));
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
            show_stats: true,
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
        ShapeAnchor::new(bars[104].timestamp, bars[104].low),
        ShapeAnchor::new(bars[114].timestamp, bars[114].high),
        ShapeAnchor::new(bars[120].timestamp, bars[120].low + 0.5),
    )))
    .expect("fib extension");
    // 10. TextCallout with leader line
    s.try_add(ShapeEntity::new(ShapeKind::TextCallout {
        anchor: ShapeAnchor::new(bars[102].timestamp, bars[102].high + 1.0),
        text: "Breakout\nCallout".to_owned(),
        fill_color: None,
        leader: Some(ShapeAnchor::new(bars[98].timestamp, bars[98].high)),
    }))
    .expect("text callout");
    // 11. PriceDateRange ruler
    s.try_add(ShapeEntity::new(ShapeKind::price_date_range(
        ShapeAnchor::new(bars[116].timestamp, bars[116].low),
        ShapeAnchor::new(bars[138].timestamp, bars[138].high),
    )))
    .expect("price date range");
    // 12. RiskReward (long position)
    let entry_p = bars[58].close;
    s.try_add(ShapeEntity::new(ShapeKind::long_position(
        ShapeAnchor::new(bars[58].timestamp, entry_p),
        ShapeAnchor::new(bars[58].timestamp, entry_p - 1.8),
        ShapeAnchor::new(bars[72].timestamp, entry_p + 3.6),
    )))
    .expect("long position");
    // 13. Arrow
    let mut arrow = ShapeEntity::new(ShapeKind::arrow(
        ShapeAnchor::new(bars[40].timestamp, bars[40].high + 2.2),
        ShapeAnchor::new(bars[52].timestamp, bars[52].high + 0.3),
    ));
    arrow.style = ShapeStyle::default()
        .with_color(Color::from_rgb_hex(0xf43f5e))
        .with_label("Push")
        .with_label_font_size(10.5);
    s.try_add(arrow).expect("arrow");
    // 14. Polyline
    let mut poly = ShapeEntity::new(ShapeKind::polyline(vec![
        ShapeAnchor::new(bars[6].timestamp, bars[6].low),
        ShapeAnchor::new(bars[12].timestamp, bars[12].high),
        ShapeAnchor::new(bars[18].timestamp, bars[18].low),
        ShapeAnchor::new(bars[24].timestamp, bars[24].high),
    ]));
    poly.style = ShapeStyle::default().with_color(Color::from_rgb_hex(0x10b981));
    s.try_add(poly).expect("polyline");
    // 15. Anchored VWAP with ±1σ band
    let mut avwap = ShapeEntity::new(ShapeKind::AnchoredVwap {
        anchor_timestamp: bars[48].timestamp,
        source: VwapPriceSource::Hlc3,
        std_dev_bands: vec![1.0],
    });
    avwap.style = ShapeStyle::default().with_color(Color::from_rgb_hex(0x38bdf8));
    s.try_add(avwap).expect("anchored vwap");
    // 16. Ellipse
    let mut ellipse = ShapeEntity::new(ShapeKind::ellipse(
        ShapeAnchor::new(bars[134].timestamp, bars[134].low - 0.8),
        ShapeAnchor::new(bars[146].timestamp, bars[146].high + 0.8),
    ));
    ellipse.style = ShapeStyle::default().with_color(Color::from_rgb_hex(0xe879f9));
    s.try_add(ellipse).expect("ellipse");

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

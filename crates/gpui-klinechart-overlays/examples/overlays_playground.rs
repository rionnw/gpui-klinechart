//! Focused interactive overlays & pointer/keyboard pipeline playground.
//!
//! Mounts all 6 official `Primitive` overlays (`BackgroundBandsPrimitive`,
//! `WatermarkPrimitive`, `PriceLinePrimitive`, `MarksPrimitive`,
//! `ShapesPrimitive` + `ShapesInteractionHelper`, and `TradingPrimitive`) plus
//! an `Atr(14)` subpane via `IndicatorOverlayController`. Demonstrates all 11
//! `ShapeKind` variants (including `HorizontalRay`, `VerticalLine`, and
//! `TextCallout`), 1/2/3-click drawing creation via `ShapesInteractionHelper`
//! (`TrendLine`, `Ray`, `Rect`, `ParallelChannel`, `FibRetracement`,
//! `FibExtension`, `PriceDateRange`), draggable order-line modification,
//! keyboard shortcuts (`Esc` to cancel / restore drag / deselect,
//! `Delete`/`Backspace` to delete selected shape), and live hit-test readouts.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-overlays --example overlays_playground`

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::*;
use gpui_klinechart::core::Bar;
use gpui_klinechart::{ChartStyle, Color, KLineChart, PaneId, PointerAction, PointerEventKind};
use gpui_klinechart_indicators::{Atr, IndicatorOverlayController};
use gpui_klinechart_overlays::{
    BackgroundBand, BackgroundBandsPrimitive, BarMark, DrawingTool, ExecutionMark, MarkHit,
    MarkPosition, MarkShape, MarksPrimitive, OrderLine, PositionLine, PriceLineHit,
    PriceLinePrimitive, PriceLineSpec, ShapeAnchor, ShapeEntity, ShapeHit, ShapeKind,
    ShapesInteractionHelper, ShapesPrimitive, TimescaleMark, TradeSide, TradingHit,
    TradingPrimitive, WatermarkLine, WatermarkPrimitive,
};

#[derive(Debug, Clone)]
struct OrderDrag {
    id: String,
    original_price: f64,
}

struct OverlaysPlaygroundView {
    chart: Entity<KLineChart>,
    _indicators: IndicatorOverlayController,
    shapes: Rc<RefCell<ShapesPrimitive>>,
    trading: Rc<RefCell<TradingPrimitive>>,
    helper: Rc<RefCell<ShapesInteractionHelper>>,
    status: Rc<RefCell<String>>,
    last_close: f64,
    next_order_seq: u32,
    dark: bool,
}

impl OverlaysPlaygroundView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut rng = 0xfeed_face_cafe_beef_u64;
        let bars = build_bars(&mut rng, 120);
        let last_close = bars.last().expect("non-empty bars").close;

        let bands = Rc::new(RefCell::new(BackgroundBandsPrimitive::new()));
        bands
            .borrow_mut()
            .try_set_bands(&[
                BackgroundBand::new(
                    bars[15].timestamp,
                    bars[40].timestamp,
                    Color::rgba(0x58, 0xa6, 0xff, 26),
                ),
                BackgroundBand::new(
                    bars[70].timestamp,
                    bars[95].timestamp,
                    Color::rgba(0x26, 0xa6, 0x9a, 22),
                ),
            ])
            .expect("valid background bands");

        let watermark = Rc::new(RefCell::new(WatermarkPrimitive::new()));
        watermark
            .borrow_mut()
            .try_set_lines(vec![
                WatermarkLine::new("OVER·PLAYGROUND", 30.0),
                WatermarkLine::new(
                    "Click-Move-Click shapes · Drag order line · Esc cancel · Del delete",
                    13.0,
                ),
            ])
            .expect("valid watermark lines");

        let price_lines = Rc::new(RefCell::new(
            PriceLinePrimitive::try_new(PaneId::Main).expect("valid pane"),
        ));
        let mut alert = PriceLineSpec::new(bars[80].close + 2.0);
        alert.label = Some("Alert".to_owned());
        price_lines
            .borrow_mut()
            .try_add(alert)
            .expect("valid price line");

        let marks = Rc::new(RefCell::new(
            MarksPrimitive::try_new(PaneId::Main).expect("valid pane"),
        ));
        marks
            .borrow_mut()
            .try_set_bar_marks(vec![
                BarMark {
                    id: "buy:1".to_owned(),
                    timestamp: bars[55].timestamp,
                    position: MarkPosition::BelowBar,
                    shape: MarkShape::ArrowUp,
                    color: None,
                    size: 10.0,
                    text: Some("B".to_owned()),
                    tooltip: Some("Entry signal".to_owned()),
                },
                BarMark {
                    id: "sell:1".to_owned(),
                    timestamp: bars[95].timestamp,
                    position: MarkPosition::AboveBar,
                    shape: MarkShape::ArrowDown,
                    color: None,
                    size: 10.0,
                    text: Some("S".to_owned()),
                    tooltip: Some("Exit signal".to_owned()),
                },
            ])
            .expect("valid bar marks");
        marks
            .borrow_mut()
            .try_set_timescale_marks(vec![
                TimescaleMark {
                    id: "evt:earnings".to_owned(),
                    timestamp: bars[60].timestamp,
                    label: "E".to_owned(),
                    color: None,
                    tooltip: Some("Earnings".to_owned()),
                    priority: 5,
                },
                TimescaleMark {
                    id: "evt:dividend".to_owned(),
                    timestamp: bars[100].timestamp,
                    label: "D".to_owned(),
                    color: None,
                    tooltip: Some("Dividend".to_owned()),
                    priority: 2,
                },
            ])
            .expect("valid timescale marks");

        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).expect("valid pane"),
        ));
        {
            let mut s = shapes.borrow_mut();
            s.set_show_axis_labels(true);
            let trend = s
                .try_add(ShapeEntity::new(ShapeKind::TrendLine {
                    start: ShapeAnchor::new(bars[45].timestamp, bars[45].low),
                    end: ShapeAnchor::new(bars[105].timestamp, bars[105].high),
                    extend_left: false,
                    extend_right: true,
                }))
                .expect("valid trendline");
            s.try_add(ShapeEntity::new(ShapeKind::Rect {
                start: ShapeAnchor::new(bars[72].timestamp, bars[72].low - 0.6),
                end: ShapeAnchor::new(bars[88].timestamp, bars[88].high + 0.6),
                fill_color: None,
                border_color: None,
                border_width: 1.0,
            }))
            .expect("valid rect");
            s.try_add(ShapeEntity::new(ShapeKind::FibRetracement {
                start: ShapeAnchor::new(bars[20].timestamp, bars[20].low),
                end: ShapeAnchor::new(bars[50].timestamp, bars[50].high),
                levels: vec![0.0, 0.382, 0.5, 0.618, 1.0],
                extend_right: false,
            }))
            .expect("valid fib retracement");
            let mut ray_entity = ShapeEntity::new(ShapeKind::HorizontalRay {
                anchor: ShapeAnchor::new(bars[82].timestamp, bars[82].low - 0.3),
            });
            ray_entity.style.label = Some("Support Ray".to_owned());
            s.try_add(ray_entity).expect("valid horizontal ray");
            let mut vline_entity = ShapeEntity::new(ShapeKind::VerticalLine {
                timestamp: bars[65].timestamp,
            });
            vline_entity.style.label = Some("Session Open".to_owned());
            s.try_add(vline_entity).expect("valid vertical line");
            s.try_add(ShapeEntity::new(ShapeKind::TextCallout {
                anchor: ShapeAnchor::new(bars[92].timestamp, bars[92].high + 0.8),
                text: "Breakout Callout".to_owned(),
                fill_color: None,
            }))
            .expect("valid text callout");
            s.set_selected(Some(trend));
        }

        let trading = Rc::new(RefCell::new(TradingPrimitive::new()));
        {
            let mut t = trading.borrow_mut();
            t.try_upsert_position(PositionLine {
                id: "ACC1:POS:BTC".to_owned(),
                side: TradeSide::Buy,
                entry_price: last_close - 1.5,
                quantity_text: "1.00".to_owned(),
                pnl_text: "+420.00".to_owned(),
                color: None,
                closable: true,
                reversible: true,
            })
            .expect("valid position");
            t.try_upsert_order(OrderLine {
                id: "ACC1:ORD:TP".to_owned(),
                side: TradeSide::Sell,
                price: last_close + 2.2,
                quantity_text: "1.00".to_owned(),
                label: "TP LMT".to_owned(),
                color: None,
                draggable: true,
                cancellable: true,
            })
            .expect("valid order");
            t.try_set_executions(vec![ExecutionMark {
                id: "ACC1:FILL:1".to_owned(),
                timestamp: bars[105].timestamp,
                side: TradeSide::Buy,
                price: last_close - 1.5,
                quantity_text: "1.00".to_owned(),
                color: None,
            }])
            .expect("valid execution");
        }

        let status = Rc::new(RefCell::new(
            "Select tool, drag shapes/orders, or press Esc / Delete".to_owned(),
        ));
        let helper = Rc::new(RefCell::new(ShapesInteractionHelper::new()));
        let order_drag: Rc<RefCell<Option<OrderDrag>>> = Rc::new(RefCell::new(None));
        let mut indicators = IndicatorOverlayController::new();
        let chart = cx.new(|_| KLineChart::new());

        cx.observe(&chart, |_, _, cx| cx.notify()).detach();

        let shapes_ptr = shapes.clone();
        let helper_ptr = helper.clone();
        let trading_ptr = trading.clone();
        let order_drag_ptr = order_drag.clone();
        let status_ptr = status.clone();

        let shapes_key = shapes.clone();
        let helper_key = helper.clone();
        let trading_key = trading.clone();
        let order_drag_key = order_drag;
        let status_key = status.clone();

        chart.update(cx, |chart, cx| {
            chart
                .try_set_bars(&bars, 0.08, cx)
                .expect("demo bars are valid");
            indicators
                .try_add_indicator(
                    chart,
                    Box::new(Atr::new(14).expect("valid atr")),
                    PaneId::named("atr"),
                    cx,
                )
                .expect("mount ATR(14) subpane");
            chart.try_add_primitive(Box::new(bands), cx).unwrap();
            chart.try_add_primitive(Box::new(watermark), cx).unwrap();
            chart.try_add_primitive(Box::new(price_lines), cx).unwrap();
            chart.try_add_primitive(Box::new(marks), cx).unwrap();
            chart
                .try_add_primitive(Box::new(shapes.clone()), cx)
                .unwrap();
            chart
                .try_add_primitive(Box::new(trading.clone()), cx)
                .unwrap();

            chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                // 1. Live order dragging takes priority while active.
                let active_order_drag = order_drag_ptr.borrow().clone();
                if let Some(drag) = active_order_drag {
                    match ev.kind {
                        PointerEventKind::Move => {
                            if let Some(price) = ev.value
                                && price.is_finite()
                            {
                                let mut t = trading_ptr.borrow_mut();
                                if let Some(mut order) =
                                    t.orders().iter().find(|o| o.id == drag.id).cloned()
                                {
                                    order.price = price;
                                    let _ = t.try_upsert_order(order);
                                    *status_ptr.borrow_mut() =
                                        format!("Dragging {} -> {:.2}", drag.id, price);
                                }
                            }
                            return PointerAction::Consume;
                        }
                        PointerEventKind::Up => {
                            let final_price = trading_ptr
                                .borrow()
                                .orders()
                                .iter()
                                .find(|o| o.id == drag.id)
                                .map(|o| o.price);
                            order_drag_ptr.borrow_mut().take();
                            if let Some(price) = final_price {
                                *status_ptr.borrow_mut() =
                                    format!("Moved {} to {:.2}", drag.id, price);
                            }
                            return PointerAction::Consume;
                        }
                        _ => {}
                    }
                }

                // 2. Active drawing tool / draft placement delegates directly to ShapesInteractionHelper.
                let drawing_active = {
                    let h = helper_ptr.borrow();
                    h.is_placing() || h.tool() != DrawingTool::Select
                };
                if drawing_active {
                    let action = {
                        let mut s = shapes_ptr.borrow_mut();
                        helper_ptr.borrow_mut().handle_pointer_event(ev, &mut s)
                    };
                    if ev.kind == PointerEventKind::Down || ev.kind == PointerEventKind::ContextMenu
                    {
                        let h = helper_ptr.borrow();
                        *status_ptr.borrow_mut() = if h.is_placing() {
                            format!(
                                "Placing {:?}: click next anchor (Esc/right-click cancels)",
                                h.tool()
                            )
                        } else if h.tool() == DrawingTool::Select {
                            "Shape updated · returned to Select".to_owned()
                        } else {
                            format!("{:?} active (Stay Drawing)", h.tool())
                        };
                    }
                    return action;
                }

                // 3. Hit readout for inspection.
                if let Some((_, ref hit)) = ev.hit {
                    let msg = if let Some(pl_id) = PriceLineHit::parse(hit) {
                        format!("{:?} -> PriceLineHit({})", ev.kind, pl_id)
                    } else if let Some(mh) = MarkHit::parse(hit) {
                        format!("{:?} -> MarkHit({mh:?})", ev.kind)
                    } else if let Some(sh) = ShapeHit::parse(hit) {
                        format!("{:?} -> ShapeHit({sh:?})", ev.kind)
                    } else if let Some(th) = TradingHit::parse(hit) {
                        format!("{:?} -> TradingHit({th:?})", ev.kind)
                    } else {
                        format!("{:?} -> {:?}", ev.kind, hit.part_id)
                    };
                    *status_ptr.borrow_mut() = msg;
                } else if ev.kind == PointerEventKind::Leave {
                    *status_ptr.borrow_mut() = "Pointer left chart".to_owned();
                }

                // 4. Trading order/position actions (including dragging draggable orders).
                if ev.kind == PointerEventKind::Down
                    && ev.button == Some(MouseButton::Left)
                    && let Some((_, ref hit)) = ev.hit
                    && let Some(th) = TradingHit::parse(hit)
                {
                    match th {
                        TradingHit::OrderCancel(id) => {
                            trading_ptr.borrow_mut().remove_order(id);
                            *status_ptr.borrow_mut() = format!("Cancelled order {id}");
                            return PointerAction::Consume;
                        }
                        TradingHit::OrderBody(id) => {
                            let draggable_price = trading_ptr
                                .borrow()
                                .orders()
                                .iter()
                                .find(|o| o.id == id && o.draggable)
                                .map(|o| o.price);
                            if let Some(original_price) = draggable_price {
                                *order_drag_ptr.borrow_mut() = Some(OrderDrag {
                                    id: id.to_owned(),
                                    original_price,
                                });
                                *status_ptr.borrow_mut() =
                                    format!("Dragging {id} (Esc restores {:.2})", original_price);
                                return PointerAction::Consume;
                            }
                        }
                        TradingHit::PositionClose(id) => {
                            trading_ptr.borrow_mut().remove_position(id);
                            *status_ptr.borrow_mut() = format!("Closed position {id}");
                            return PointerAction::Consume;
                        }
                        TradingHit::PositionReverse(id) => {
                            *status_ptr.borrow_mut() = format!("Reverse clicked on {id}");
                            return PointerAction::Consume;
                        }
                        _ => {}
                    }
                }

                // 5. Fallback to ShapesInteractionHelper for selection & handle/body drag.
                let mut s = shapes_ptr.borrow_mut();
                helper_ptr.borrow_mut().handle_pointer_event(ev, &mut s)
            })));

            chart.set_on_key_down(Some(Rc::new(move |ev| {
                if ev.keystroke.key.as_str() == "escape" {
                    let drag = order_drag_key.borrow_mut().take();
                    if let Some(d) = drag {
                        let mut t = trading_key.borrow_mut();
                        if let Some(mut order) = t.orders().iter().find(|o| o.id == d.id).cloned() {
                            order.price = d.original_price;
                            let _ = t.try_upsert_order(order);
                        }
                        *status_key.borrow_mut() =
                            format!("Restored {} to {:.2} (Esc)", d.id, d.original_price);
                        return true;
                    }
                }
                let handled = {
                    let mut s = shapes_key.borrow_mut();
                    helper_key.borrow_mut().handle_key_down(ev, &mut s)
                };
                if handled {
                    *status_key.borrow_mut() = match ev.keystroke.key.as_str() {
                        "escape" => "Cancelled/deselected via Esc".to_owned(),
                        _ => "Deleted selected shape".to_owned(),
                    };
                }
                handled
            })));
        });

        Self {
            chart,
            _indicators: indicators,
            shapes,
            trading,
            helper,
            status,
            last_close,
            next_order_seq: 1,
            dark: true,
        }
    }

    fn set_tool(&mut self, tool: DrawingTool, cx: &mut Context<Self>) {
        {
            let mut s = self.shapes.borrow_mut();
            self.helper.borrow_mut().set_tool(tool, &mut s);
        }
        *self.status.borrow_mut() = match tool {
            DrawingTool::Select => "Select tool active".to_owned(),
            DrawingTool::ParallelChannel => {
                "ParallelChannel (3-click): base start -> base end -> parallel rail".to_owned()
            }
            DrawingTool::FibExtension => {
                "FibExtension (3-click): impulse start -> impulse end -> retracement".to_owned()
            }
            other => format!("{other:?} tool active (Shift constrains, Esc cancels)"),
        };
        self.chart.update(cx, |chart, cx| {
            let _ = chart.invalidate_primitives(cx);
        });
        cx.notify();
    }

    fn add_order(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let id = "ACC1:ORD:TP".to_owned();
        let has_default = self.trading.borrow().orders().iter().any(|o| o.id == id);
        let (order_id, price, label) = if !has_default {
            (id, self.last_close + 2.2, "TP LMT".to_owned())
        } else {
            let seq = self.next_order_seq;
            self.next_order_seq += 1;
            let offset = (seq as f64) * 0.9;
            (
                format!("ACC1:ORD:LMT:{seq}"),
                self.last_close - 2.0 - offset,
                format!("BUY LMT #{seq}"),
            )
        };
        let side = if price >= self.last_close {
            TradeSide::Sell
        } else {
            TradeSide::Buy
        };
        self.trading
            .borrow_mut()
            .try_upsert_order(OrderLine {
                id: order_id.clone(),
                side,
                price,
                quantity_text: "1.00".to_owned(),
                label,
                color: None,
                draggable: true,
                cancellable: true,
            })
            .expect("valid order");
        *self.status.borrow_mut() = format!("Added draggable order {order_id} @ {price:.2}");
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
            chart.try_set_style(style, cx).expect("valid chart style");
        });
        cx.notify();
    }
}

impl Render for OverlaysPlaygroundView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.chart.read(cx).style().clone();
        let bg = rgba(style.background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());
        let muted = rgba(style.muted_text.to_rgba_u32());
        let accent = rgba(style.line_style(0).color.with_alpha(52).to_rgba_u32());
        let accent_border = rgba(style.line_style(0).color.to_rgba_u32());
        let active_tool = self.helper.borrow().tool();
        let status_text = self.status.borrow().clone();

        let btn = |id: &'static str, label: &'static str, active: bool| {
            div()
                .id(id)
                .px(px(9.0))
                .py(px(4.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(if active { accent_border } else { border })
                .bg(if active { accent } else { bg })
                .text_size(px(12.0))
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
                    .px(px(14.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child("overlays_playground")
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .child(status_text),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.0))
                            .child(
                                btn("tool-select", "Select", active_tool == DrawingTool::Select)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.set_tool(DrawingTool::Select, cx);
                                        }),
                                    ),
                            )
                            .child(
                                btn(
                                    "tool-trendline",
                                    "+ TrendLine",
                                    active_tool == DrawingTool::TrendLine,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_tool(DrawingTool::TrendLine, cx);
                                    }),
                                ),
                            )
                            .child(
                                btn("tool-ray", "+ Ray", active_tool == DrawingTool::Ray)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.set_tool(DrawingTool::Ray, cx);
                                        }),
                                    ),
                            )
                            .child(
                                btn("tool-rect", "+ Rect", active_tool == DrawingTool::Rect)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.set_tool(DrawingTool::Rect, cx);
                                        }),
                                    ),
                            )
                            .child(
                                btn(
                                    "tool-channel",
                                    "+ Channel",
                                    active_tool == DrawingTool::ParallelChannel,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_tool(DrawingTool::ParallelChannel, cx);
                                    }),
                                ),
                            )
                            .child(
                                btn(
                                    "tool-fib-ret",
                                    "+ FibRet",
                                    active_tool == DrawingTool::FibRetracement,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_tool(DrawingTool::FibRetracement, cx);
                                    }),
                                ),
                            )
                            .child(
                                btn(
                                    "tool-fib-ext",
                                    "+ FibExt",
                                    active_tool == DrawingTool::FibExtension,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_tool(DrawingTool::FibExtension, cx);
                                    }),
                                ),
                            )
                            .child(
                                btn(
                                    "tool-range",
                                    "+ Range",
                                    active_tool == DrawingTool::PriceDateRange,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_tool(DrawingTool::PriceDateRange, cx);
                                    }),
                                ),
                            )
                            .child(
                                btn("add-order", "+ Order", false)
                                    .on_mouse_down(MouseButton::Left, cx.listener(Self::add_order)),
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
                                .on_mouse_down(MouseButton::Left, cx.listener(Self::toggle_theme)),
                            ),
                    ),
            )
            .child(div().flex_1().min_h_0().w_full().child(self.chart.clone()))
    }
}

fn build_bars(rng: &mut u64, count: usize) -> Vec<Bar> {
    let start_ts = 1_764_518_400_000_i64;
    let mut price = 102.0_f64;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let open = price;
        let close = (open + next_rand(rng) * 1.2).clamp(90.0, 120.0);
        let high = open.max(close) + (next_rand(rng).abs() * 0.65 + 0.15);
        let low = open.min(close) - (next_rand(rng).abs() * 0.65 + 0.15);
        let volume = 500.0 + next_rand(rng).abs() * 1_600.0;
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

        let bounds = Bounds::centered(None, size(px(1200.0), px(740.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart-overlays · overlays_playground".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| {
            cx.new(OverlaysPlaygroundView::new)
        })
        .detach_and_log_err(cx);
    });
}

//! Interactive trading lines and static price-level overlay example.
//!
//! Demonstrates:
//! - [`TradingPrimitive`]: position lines with Close / Reverse hit targets,
//!   draggable Limit & Stop order lines with Cancel buttons (`Esc` restores the
//!   original price during a drag), execution fill markers, and independent
//!   category toggles (`Orders`, `Positions`, `Executions`).
//! - [`PriceLinePrimitive`]: Support, Resistance, and Alert levels with
//!   [`PriceLineSpec::visible`] toggling and shared right-axis pill collision
//!   avoidance alongside trading tags and the latest-price badge.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-overlays --example trading_orders`

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::core::Bar;
use gpui_klinechart::{ChartStyle, Color, KLineChart, PaneId, PointerAction, PointerEventKind};
use gpui_klinechart_overlays::{
    ExecutionMark, OrderLine, PositionLine, PriceLineHit, PriceLineId, PriceLinePrimitive,
    PriceLineSpec, TradeSide, TradingCardAlign, TradingCardStyle, TradingHit, TradingPrimitive,
};

const START_TS_MS: i64 = 1_764_518_400_000; // 2025-11-30 16:00:00.000 UTC
const BAR_STEP_MS: i64 = 300_000;

#[derive(Clone)]
struct OrderDrag {
    id: String,
    original_price: f64,
}

struct TradingOrdersView {
    chart: Entity<KLineChart>,
    bars: Vec<Bar>,
    last_close: f64,
    trading: Rc<RefCell<TradingPrimitive>>,
    price_lines: Rc<RefCell<PriceLinePrimitive>>,
    alert_id: PriceLineId,
    status: Rc<RefCell<String>>,
    order_drag: Rc<RefCell<Option<OrderDrag>>>,
    next_seq: u32,
    show_orders: bool,
    show_positions: bool,
    show_executions: bool,
    show_alert_line: bool,
    outlined_cards: bool,
    card_align: TradingCardAlign,
    custom_pnl_colors: bool,
    show_axis_tags: bool,
    dark: bool,
}

impl TradingOrdersView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut rng = 0x74ad_e001_beef_cafe_u64;
        let bars = build_bars(&mut rng, 120);
        let last_close = bars.last().expect("non-empty bars").close;

        let trading = Rc::new(RefCell::new(TradingPrimitive::new()));
        seed_trading(&mut trading.borrow_mut(), &bars, last_close);

        let price_lines = Rc::new(RefCell::new(
            PriceLinePrimitive::try_new(PaneId::Main).expect("valid main pane"),
        ));
        let alert_id = seed_price_lines(&mut price_lines.borrow_mut(), last_close);

        let status = Rc::new(RefCell::new(
            "Drag Limit/Stop orders vertically (Esc restores) · Click Close/Reverse/Cancel"
                .to_owned(),
        ));
        let order_drag: Rc<RefCell<Option<OrderDrag>>> = Rc::new(RefCell::new(None));

        let chart = cx.new(|_| KLineChart::new());
        cx.observe(&chart, |_, _, cx| cx.notify()).detach();

        let t_ptr = trading.clone();
        let drag_ptr = order_drag.clone();
        let st_ptr = status.clone();
        let t_key = trading.clone();
        let drag_key = order_drag.clone();
        let st_key = status.clone();

        chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.08, cx).expect("valid bars");
            chart
                .try_add_primitive(Box::new(price_lines.clone()), cx)
                .expect("mount price lines");
            chart
                .try_add_primitive(Box::new(trading.clone()), cx)
                .expect("mount trading primitive");

            chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                let active_drag = drag_ptr.borrow().clone();
                if let Some(drag) = active_drag {
                    match ev.kind {
                        PointerEventKind::Move => {
                            if ev.pane.as_ref() == Some(&PaneId::Main)
                                && let Some(price) = ev.value
                                && price.is_finite()
                            {
                                let mut t = t_ptr.borrow_mut();
                                if let Some(mut order) =
                                    t.orders().iter().find(|o| o.id == drag.id).cloned()
                                {
                                    order.price = price;
                                    let _ = t.try_upsert_order(order);
                                    *st_ptr.borrow_mut() = format!(
                                        "Dragging {} -> {price:.2} (Esc restores {:.2})",
                                        drag.id, drag.original_price
                                    );
                                }
                            }
                            return PointerAction::Consume;
                        }
                        PointerEventKind::Up => {
                            let final_price = t_ptr
                                .borrow()
                                .orders()
                                .iter()
                                .find(|o| o.id == drag.id)
                                .map(|o| o.price);
                            drag_ptr.borrow_mut().take();
                            if let Some(price) = final_price {
                                *st_ptr.borrow_mut() =
                                    format!("Order {} moved to {price:.2}", drag.id);
                            }
                            return PointerAction::Consume;
                        }
                        _ => return PointerAction::Consume,
                    }
                }

                if ev.kind == PointerEventKind::Down
                    && ev.button == Some(MouseButton::Left)
                    && let Some((_, ref hit)) = ev.hit
                {
                    if let Some(th) = TradingHit::parse(hit) {
                        match th {
                            TradingHit::OrderCancel(id) => {
                                t_ptr.borrow_mut().remove_order(id);
                                *st_ptr.borrow_mut() = format!("Cancelled order {id}");
                                return PointerAction::Consume;
                            }
                            TradingHit::OrderBody(id) => {
                                let original = t_ptr
                                    .borrow()
                                    .orders()
                                    .iter()
                                    .find(|o| o.id == id && o.draggable)
                                    .map(|o| o.price);
                                if let Some(original_price) = original {
                                    *drag_ptr.borrow_mut() = Some(OrderDrag {
                                        id: id.to_owned(),
                                        original_price,
                                    });
                                    *st_ptr.borrow_mut() =
                                        format!("Dragging {id} (Esc restores {original_price:.2})");
                                    return PointerAction::Consume;
                                }
                            }
                            TradingHit::PositionClose(id) => {
                                t_ptr.borrow_mut().remove_position(id);
                                *st_ptr.borrow_mut() = format!("Closed position {id}");
                                return PointerAction::Consume;
                            }
                            TradingHit::PositionReverse(id) => {
                                let mut t = t_ptr.borrow_mut();
                                if let Some(mut pos) =
                                    t.positions().iter().find(|p| p.id == id).cloned()
                                {
                                    pos.side = match pos.side {
                                        TradeSide::Buy => TradeSide::Sell,
                                        TradeSide::Sell => TradeSide::Buy,
                                    };
                                    let _ = t.try_upsert_position(pos);
                                    *st_ptr.borrow_mut() = format!("Reversed position {id}");
                                }
                                return PointerAction::Consume;
                            }
                            _ => {}
                        }
                    } else if let Some(pl_id) = PriceLineHit::parse(hit) {
                        *st_ptr.borrow_mut() = format!("Clicked PriceLine #{pl_id}");
                        return PointerAction::Consume;
                    }
                }
                PointerAction::Propagate
            })));

            chart.set_on_key_down(Some(Rc::new(move |ev| {
                if ev.keystroke.key.as_str() == "escape" {
                    let drag = drag_key.borrow_mut().take();
                    if let Some(d) = drag {
                        let mut t = t_key.borrow_mut();
                        if let Some(mut order) = t.orders().iter().find(|o| o.id == d.id).cloned() {
                            order.price = d.original_price;
                            let _ = t.try_upsert_order(order);
                        }
                        *st_key.borrow_mut() =
                            format!("Restored {} to {:.2} via Esc", d.id, d.original_price);
                        return true;
                    }
                }
                false
            })));
        });

        Self {
            chart,
            bars,
            last_close,
            trading,
            price_lines,
            alert_id,
            status,
            order_drag,
            next_seq: 1,
            show_orders: true,
            show_positions: true,
            show_executions: true,
            show_alert_line: true,
            outlined_cards: false,
            card_align: TradingCardAlign::Right,
            custom_pnl_colors: false,
            show_axis_tags: true,
            dark: true,
        }
    }

    fn apply_trading_style(&self) {
        let mut style = self.trading.borrow().style().clone();
        style.card_style = if self.outlined_cards {
            TradingCardStyle::Outlined
        } else {
            TradingCardStyle::Solid
        };
        style.card_align = self.card_align;
        style.show_axis_tags = self.show_axis_tags;
        if self.custom_pnl_colors {
            style.pnl_positive_color = Some(Color::from_rgb_hex(0x22c55e));
            style.pnl_negative_color = Some(Color::from_rgb_hex(0xf97316));
        } else {
            style.pnl_positive_color = None;
            style.pnl_negative_color = None;
        }
        self.trading
            .borrow_mut()
            .try_set_style(style)
            .expect("valid trading style");
    }

    fn invalidate(&self, cx: &mut Context<Self>) {
        self.chart.update(cx, |chart, cx| {
            let _ = chart.invalidate_primitives(cx);
        });
        cx.notify();
    }

    fn add_order(
        &mut self,
        side: TradeSide,
        label: &'static str,
        offset: f64,
        cx: &mut Context<Self>,
    ) {
        let seq = self.next_seq;
        self.next_seq += 1;
        let id = format!("ord:{label}:{seq}");
        let price = self.last_close + offset + (seq as f64 % 3.0) * 0.45;
        self.trading
            .borrow_mut()
            .try_upsert_order(
                OrderLine::new(id.clone(), side, price)
                    .with_quantity_text("0.50")
                    .with_label(format!("{label} #{seq}"))
                    .with_draggable(true)
                    .with_cancellable(true),
            )
            .expect("valid order");
        *self.status.borrow_mut() = format!("Added draggable {id} @ {price:.2}");
        self.invalidate(cx);
    }

    fn reset_demo(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.order_drag.borrow_mut().take();
        seed_trading(&mut self.trading.borrow_mut(), &self.bars, self.last_close);
        self.alert_id = seed_price_lines(&mut self.price_lines.borrow_mut(), self.last_close);
        self.show_alert_line = true;
        *self.status.borrow_mut() =
            "Reset demo orders, position, fills, and price lines".to_owned();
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

impl Render for TradingOrdersView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.chart.read(cx).style().clone();
        let bg = rgba(style.background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());
        let muted = rgba(style.muted_text.to_rgba_u32());
        let accent = rgba(style.line_style(0).color.with_alpha(52).to_rgba_u32());
        let accent_border = rgba(style.line_style(0).color.to_rgba_u32());
        let status_text = self.status.borrow().clone();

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
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child("trading_orders")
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
                            .child(btn("tog-ord", "Orders", self.show_orders).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.show_orders = !this.show_orders;
                                    this.trading.borrow_mut().set_show_orders(this.show_orders);
                                    this.invalidate(cx);
                                }),
                            ))
                            .child(
                                btn("tog-pos", "Positions", self.show_positions).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.show_positions = !this.show_positions;
                                        this.trading
                                            .borrow_mut()
                                            .set_show_positions(this.show_positions);
                                        this.invalidate(cx);
                                    }),
                                ),
                            )
                            .child(
                                btn("tog-exec", "Executions", self.show_executions).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.show_executions = !this.show_executions;
                                        this.trading
                                            .borrow_mut()
                                            .set_show_executions(this.show_executions);
                                        this.invalidate(cx);
                                    }),
                                ),
                            )
                            .child(
                                btn("tog-alert", "Alert Line", self.show_alert_line).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.show_alert_line = !this.show_alert_line;
                                        let _ = this
                                            .price_lines
                                            .borrow_mut()
                                            .try_set_visible(this.alert_id, this.show_alert_line);
                                        this.invalidate(cx);
                                    }),
                                ),
                            )
                            .child(
                                btn(
                                    "card-style",
                                    if self.outlined_cards {
                                        "Card: Outlined"
                                    } else {
                                        "Card: Solid"
                                    },
                                    self.outlined_cards,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.outlined_cards = !this.outlined_cards;
                                        this.apply_trading_style();
                                        this.invalidate(cx);
                                    }),
                                ),
                            )
                            .child(
                                btn(
                                    "card-align",
                                    match self.card_align {
                                        TradingCardAlign::Left => "Align: Left",
                                        TradingCardAlign::Center => "Align: Center",
                                        _ => "Align: Right",
                                    },
                                    self.card_align != TradingCardAlign::Right,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.card_align = match this.card_align {
                                            TradingCardAlign::Right => TradingCardAlign::Left,
                                            TradingCardAlign::Left => TradingCardAlign::Center,
                                            _ => TradingCardAlign::Right,
                                        };
                                        this.apply_trading_style();
                                        this.invalidate(cx);
                                    }),
                                ),
                            )
                            .child(
                                btn("pnl-colors", "PnL Colors", self.custom_pnl_colors)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.custom_pnl_colors = !this.custom_pnl_colors;
                                            this.apply_trading_style();
                                            this.invalidate(cx);
                                        }),
                                    ),
                            )
                            .child(
                                btn("axis-tags", "Axis Tags", self.show_axis_tags).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.show_axis_tags = !this.show_axis_tags;
                                        this.apply_trading_style();
                                        this.invalidate(cx);
                                    }),
                                ),
                            )
                            .child(btn("add-buy", "+ Buy Lmt", false).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.add_order(TradeSide::Buy, "LMT", -2.2, cx);
                                }),
                            ))
                            .child(btn("add-sell", "+ Sell Stp", false).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.add_order(TradeSide::Sell, "STP", 2.4, cx);
                                }),
                            ))
                            .child(
                                btn("reset", "Reset Demo", false).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(Self::reset_demo),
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

fn seed_trading(t: &mut TradingPrimitive, bars: &[Bar], last_close: f64) {
    t.clear();
    t.try_upsert_position(
        PositionLine::new("pos:btc", TradeSide::Buy, last_close - 1.1)
            .with_quantity_text("1.00")
            .with_pnl_text("+310.00")
            .with_closable(true)
            .with_reversible(true),
    )
    .expect("valid position");
    t.try_upsert_order(
        OrderLine::new("ord:tp", TradeSide::Sell, last_close + 2.5)
            .with_quantity_text("1.00")
            .with_label("TP LMT")
            .with_draggable(true)
            .with_cancellable(true),
    )
    .expect("valid tp order");
    t.try_upsert_order(
        OrderLine::new("ord:sl", TradeSide::Sell, last_close - 3.0)
            .with_quantity_text("1.00")
            .with_label("SL STP")
            .with_color(Color::from_rgb_hex(0xf59e0b))
            .with_draggable(true)
            .with_cancellable(true),
    )
    .expect("valid sl order");
    t.try_set_executions(vec![
        ExecutionMark::new(
            "exec:1",
            bars[86].timestamp,
            TradeSide::Buy,
            bars[86].low + 0.25,
        )
        .with_quantity_text("0.50"),
        ExecutionMark::new(
            "exec:2",
            bars[104].timestamp,
            TradeSide::Buy,
            bars[104].close,
        )
        .with_quantity_text("0.50"),
    ])
    .expect("valid executions");
}

fn seed_price_lines(pl: &mut PriceLinePrimitive, last_close: f64) -> PriceLineId {
    pl.clear();
    let mut resistance = PriceLineSpec::new(last_close + 4.2);
    resistance.label = Some("Resistance".to_owned());
    resistance.color = Some(Color::from_rgb_hex(0xef5350));
    resistance.include_in_autoscale = true;
    pl.try_add(resistance).expect("resistance");

    let mut support = PriceLineSpec::new(last_close - 4.4);
    support.label = Some("Support".to_owned());
    support.color = Some(Color::from_rgb_hex(0x26a69a));
    support.include_in_autoscale = true;
    pl.try_add(support).expect("support");

    let mut alert = PriceLineSpec::new(last_close + 0.8);
    alert.label = Some("Alert".to_owned());
    alert.color = Some(Color::from_rgb_hex(0x38bdf8));
    pl.try_add(alert).expect("alert")
}

fn build_bars(rng: &mut u64, count: usize) -> Vec<Bar> {
    let mut price = 104.0_f64;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let open = price;
        let close = (open + next_rand(rng) * 1.15).clamp(92.0, 118.0);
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

        let bounds = Bounds::centered(None, size(px(1200.0), px(720.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart-overlays · trading_orders".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(TradingOrdersView::new))
            .detach_and_log_err(cx);
    });
}

//! Comprehensive interactive showcase of all core and overlay features:
//!
//! - `KLineChart::set_main_series_visible` (main candle visibility toggle)
//! - `BarColorOverride` per-bar breakout highlighting
//! - `LineType::Step` vs `LineType::Simple` interpolation on VWAP
//! - `KLineChart::set_last_price_subtitle` live bar countdown badge
//! - `BandFillPrimitive` crossing-aware Bollinger cloud (semantic vs uniform blue)
//! - `ExtremesPrimitive` visible High / Low markers (main + RSI subpane)
//! - `MarksPrimitive` separate BarMarks / Events / multi-line hover Tooltips
//! - `ShapesPrimitive` `HorizontalLine`, `PriceDateRange` ruler, and right-axis tags
//! - `PriceLineSpec::visible` single-line toggle
//! - `TradingPrimitive` independent Orders / Positions / Executions toggles
//! - Dark / Light atomic theme switching
//!
//! Run with:
//! `cargo run -p gpui-klinechart-overlays --example pro_features_showcase`

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::*;
use gpui_klinechart::core::Bar;
use gpui_klinechart::{
    BarColorOverride, ChartStyle, Color, KLineChart, LineStyleOverrides, LineType, PaneId,
    PointerAction, PointerEventKind, SeriesAppearance,
};
use gpui_klinechart_indicators::{
    Boll, IndicatorId, IndicatorOverlayController, Rsi, Volume, Vwap,
};
use gpui_klinechart_overlays::{
    BackgroundBand, BackgroundBandsPrimitive, BandFillId, BandFillPrimitive, BandFillSpec, BarMark,
    ExecutionMark, ExtremesPrimitive, LegendPrimitive, MarkHit, MarkPosition, MarkShape,
    MarksPrimitive, OrderLine, PositionLine, PriceLineId, PriceLinePrimitive, PriceLineSpec,
    ShapeAnchor, ShapeEntity, ShapeId, ShapeKind, ShapesInteractionHelper, ShapesPrimitive,
    TimescaleMark, TradeSide, TradingHit, TradingPrimitive, WatermarkLine, WatermarkPrimitive,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum DrawTool {
    #[default]
    Select,
    HorizontalLine,
    PriceDateRange,
    TrendLine,
    Rect,
}

#[derive(Debug, Clone, Copy)]
struct ActiveDraft {
    shape_id: ShapeId,
    tool: DrawTool,
    start: ShapeAnchor,
}

#[derive(Debug, Clone)]
struct OrderDrag {
    id: String,
    original_price: f64,
}

#[derive(Default)]
struct InteractionState {
    tool: DrawTool,
    draft: Option<ActiveDraft>,
    order_drag: Option<OrderDrag>,
}

struct ProShowcaseView {
    chart: Entity<KLineChart>,
    indicators: IndicatorOverlayController,
    vwap_id: IndicatorId,
    boll_upper: gpui_klinechart::SeriesId,
    boll_lower: gpui_klinechart::SeriesId,
    band_fill: Rc<RefCell<BandFillPrimitive>>,
    band_id: BandFillId,
    extremes: Rc<RefCell<ExtremesPrimitive>>,
    marks: Rc<RefCell<MarksPrimitive>>,
    price_lines: Rc<RefCell<PriceLinePrimitive>>,
    pivot_line_id: PriceLineId,
    trading: Rc<RefCell<TradingPrimitive>>,
    shapes: Rc<RefCell<ShapesPrimitive>>,
    helper: Rc<RefCell<ShapesInteractionHelper>>,
    interaction: Rc<RefCell<InteractionState>>,
    status: Rc<RefCell<String>>,
    dark: bool,
    candles_visible: bool,
    bar_colors_enabled: bool,
    vwap_step_mode: bool,
    countdown_enabled: bool,
    cloud_visible: bool,
    cloud_semantic: bool,
    show_high: bool,
    show_low: bool,
    show_bar_marks: bool,
    show_events: bool,
    show_tooltips: bool,
    show_pivot: bool,
    show_orders: bool,
    show_positions: bool,
    show_executions: bool,
    show_shape_tags: bool,
    show_axis_highlights: bool,
    rng: u64,
    ticks_in_bar: u32,
    countdown_secs: u32,
    _task: Task<()>,
}

const TICKS_PER_BAR: u32 = 20;
const BAR_PERIOD_SECS: i64 = 300;

impl ProShowcaseView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut rng = 0x51a7_c0de_cafe_2026_u64;
        let bars = build_bars(&mut rng, 180);
        let last = *bars.last().expect("non-empty bars");

        let bg_bands = Rc::new(RefCell::new(BackgroundBandsPrimitive::new()));
        bg_bands
            .borrow_mut()
            .try_set_bands(&[
                BackgroundBand::new(
                    bars[25].timestamp,
                    bars[60].timestamp,
                    Color::rgba(0x58, 0xa6, 0xff, 20),
                ),
                BackgroundBand::new(
                    bars[110].timestamp,
                    bars[150].timestamp,
                    Color::rgba(0x26, 0xa6, 0x9a, 18),
                ),
            ])
            .expect("valid background bands");

        let watermark = Rc::new(RefCell::new(WatermarkPrimitive::new()));
        watermark
            .borrow_mut()
            .try_set_lines(vec![
                WatermarkLine::new("BTCUSDT · 5m", 34.0),
                WatermarkLine::new("Pro Features Showcase", 14.0),
            ])
            .expect("valid watermark lines");

        let band_fill = Rc::new(RefCell::new(
            BandFillPrimitive::try_new(PaneId::Main).expect("valid pane"),
        ));
        let extremes = Rc::new(RefCell::new(ExtremesPrimitive::new()));
        let rsi_extremes = Rc::new(RefCell::new(
            ExtremesPrimitive::try_new(PaneId::named("rsi")).expect("valid pane"),
        ));

        let marks = Rc::new(RefCell::new(
            MarksPrimitive::try_new(PaneId::Main).expect("valid pane"),
        ));
        marks
            .borrow_mut()
            .try_set_bar_marks(vec![
                BarMark {
                    id: "sig:buy-1".to_owned(),
                    timestamp: bars[95].timestamp,
                    position: MarkPosition::BelowBar,
                    shape: MarkShape::ArrowUp,
                    color: None,
                    size: 11.0,
                    text: Some("BUY".to_owned()),
                    tooltip: Some("Breakout Long\nVol: 2.1x avg\nRSI: 46.2".to_owned()),
                },
                BarMark {
                    id: "sig:sell-1".to_owned(),
                    timestamp: bars[145].timestamp,
                    position: MarkPosition::AboveBar,
                    shape: MarkShape::ArrowDown,
                    color: None,
                    size: 11.0,
                    text: Some("TP".to_owned()),
                    tooltip: Some(
                        "Take Profit Signal\nR/R: 2.4 : 1\nExit near upper band".to_owned(),
                    ),
                },
            ])
            .expect("valid bar marks");
        marks
            .borrow_mut()
            .try_set_timescale_marks(vec![
                TimescaleMark {
                    id: "evt:earnings".to_owned(),
                    timestamp: bars[105].timestamp,
                    label: "E".to_owned(),
                    color: None,
                    tooltip: Some("Earnings Release\nBeat estimate by +12%".to_owned()),
                    priority: 5,
                },
                TimescaleMark {
                    id: "evt:fomc".to_owned(),
                    timestamp: bars[158].timestamp,
                    label: "F".to_owned(),
                    color: None,
                    tooltip: Some("Macro Rate Decision\nExpected: Hold".to_owned()),
                    priority: 4,
                },
            ])
            .expect("valid timescale marks");

        let price_lines = Rc::new(RefCell::new(
            PriceLinePrimitive::try_new(PaneId::Main).expect("valid pane"),
        ));
        let mut pivot_spec = PriceLineSpec::new(bars[130].close + 1.8);
        pivot_spec.label = Some("Pivot".to_owned());
        pivot_spec.color = Some(Color::from_rgb_hex(0xf59e0b));
        let pivot_line_id = price_lines
            .borrow_mut()
            .try_add(pivot_spec)
            .expect("valid pivot price line");

        let rsi_lines = Rc::new(RefCell::new(
            PriceLinePrimitive::try_new(PaneId::named("rsi")).expect("valid pane"),
        ));
        {
            let mut rl = rsi_lines.borrow_mut();
            let mut ob = PriceLineSpec::new(70.0);
            ob.color = Some(Color::rgba(0xef, 0x53, 0x50, 180));
            rl.try_add(ob).expect("rsi 70 line");
            let mut os = PriceLineSpec::new(30.0);
            os.color = Some(Color::rgba(0x26, 0xa6, 0x9a, 180));
            rl.try_add(os).expect("rsi 30 line");
        }

        let trading = Rc::new(RefCell::new(TradingPrimitive::new()));
        {
            let mut t = trading.borrow_mut();
            t.try_upsert_order(OrderLine {
                id: "ord:buy-lmt".to_owned(),
                side: TradeSide::Buy,
                price: last.close - 2.6,
                quantity_text: "0.50".to_owned(),
                label: "LMT".to_owned(),
                color: None,
                draggable: true,
                cancellable: true,
            })
            .expect("valid buy order");
            t.try_upsert_order(OrderLine {
                id: "ord:sell-tp".to_owned(),
                side: TradeSide::Sell,
                price: last.close + 3.2,
                quantity_text: "0.50".to_owned(),
                label: "TP".to_owned(),
                color: None,
                draggable: true,
                cancellable: true,
            })
            .expect("valid sell order");
            t.try_upsert_position(PositionLine {
                id: "pos:btc".to_owned(),
                side: TradeSide::Buy,
                entry_price: last.close - 0.9,
                quantity_text: "1.00".to_owned(),
                pnl_text: "+240".to_owned(),
                color: None,
                closable: true,
                reversible: true,
            })
            .expect("valid position");
            t.try_set_executions(vec![
                ExecutionMark {
                    id: "exec:1".to_owned(),
                    timestamp: bars[118].timestamp,
                    side: TradeSide::Buy,
                    price: bars[118].low + 0.2,
                    quantity_text: "0.50".to_owned(),
                    color: None,
                },
                ExecutionMark {
                    id: "exec:2".to_owned(),
                    timestamp: bars[138].timestamp,
                    side: TradeSide::Buy,
                    price: bars[138].close,
                    quantity_text: "0.50".to_owned(),
                    color: None,
                },
            ])
            .expect("valid executions");
        }

        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).expect("valid pane"),
        ));
        {
            let mut s = shapes.borrow_mut();
            s.set_show_axis_labels(true);
            let mut hline = ShapeEntity::new(ShapeKind::HorizontalLine {
                price: bars[125].low - 0.4,
            });
            hline.style.color = Some(Color::from_rgb_hex(0x38bdf8));
            hline.style.label = Some("Support".to_owned());
            s.try_add(hline).expect("valid hline");

            s.try_add(ShapeEntity::new(ShapeKind::price_date_range(
                ShapeAnchor::new(bars[115].timestamp, bars[115].low),
                ShapeAnchor::new(bars[142].timestamp, bars[142].high),
            )))
            .expect("valid ruler");

            let mut trend = ShapeEntity::new(ShapeKind::TrendLine {
                start: ShapeAnchor::new(bars[135].timestamp, bars[135].low),
                end: ShapeAnchor::new(bars[168].timestamp, bars[168].close),
                extend_left: false,
                extend_right: true,
            });
            trend.style.color = Some(Color::from_rgb_hex(0xbc8cff));
            s.try_add(trend).expect("valid trendline");
        }

        let helper = Rc::new(RefCell::new(ShapesInteractionHelper::new()));
        let interaction = Rc::new(RefCell::new(InteractionState::default()));
        let status = Rc::new(RefCell::new(
            "Hover marks for tooltips · Toggle switches · Drag shapes or order lines".to_owned(),
        ));

        let main_legend = Rc::new(RefCell::new(LegendPrimitive::new()));
        main_legend
            .borrow_mut()
            .set_title(Some("BTCUSDT · 5m".to_owned()));
        main_legend.borrow_mut().set_show_volume(true);
        let vol_legend = Rc::new(RefCell::new(
            LegendPrimitive::try_new(PaneId::named("volume")).expect("valid pane"),
        ));
        let rsi_legend = Rc::new(RefCell::new(
            LegendPrimitive::try_new(PaneId::named("rsi")).expect("valid pane"),
        ));

        let mut indicators = IndicatorOverlayController::new();
        let chart = cx.new(|_| KLineChart::new());
        let (vwap_id, boll_upper, boll_lower, band_id) = chart.update(cx, |chart, cx| {
            chart.try_set_bars(&bars, 0.08, cx).expect("valid bars");
            let breakout_colors = compute_breakout_colors(&bars);
            chart
                .try_set_bar_colors(breakout_colors, cx)
                .expect("set bar colors");
            chart.set_last_price_subtitle(Some(format_countdown(299)), cx);

            let boll_id = indicators
                .try_add_indicator(
                    chart,
                    Box::new(Boll::new(20, 2.0).expect("valid boll")),
                    PaneId::Main,
                    cx,
                )
                .expect("add boll");
            let vwap_id = indicators
                .try_add_indicator(chart, Box::new(Vwap::new()), PaneId::Main, cx)
                .expect("add vwap");
            let mut vwap_override = LineStyleOverrides::default();
            vwap_override.width = Some(2.0);
            vwap_override.line_type = Some(LineType::Step);
            indicators
                .try_set_plot_appearance(
                    chart,
                    vwap_id,
                    "vwap",
                    SeriesAppearance::ThemeLine {
                        palette_slot: 2,
                        overrides: vwap_override,
                    },
                    cx,
                )
                .expect("set vwap step style");
            indicators
                .try_add_indicator(chart, Box::new(Volume::new()), PaneId::named("volume"), cx)
                .expect("add volume");
            indicators
                .try_add_indicator(
                    chart,
                    Box::new(Rsi::new(14).expect("valid rsi")),
                    PaneId::named("rsi"),
                    cx,
                )
                .expect("add rsi");
            chart
                .try_set_pane_range(&PaneId::named("rsi"), 0.0, 100.0, cx)
                .expect("fix rsi 0..100");

            let boll_upper = indicators
                .series_id(boll_id, "upper")
                .expect("boll upper id");
            let boll_lower = indicators
                .series_id(boll_id, "lower")
                .expect("boll lower id");
            let band_id = band_fill
                .borrow_mut()
                .add(BandFillSpec::new(boll_upper, boll_lower));

            chart.try_add_primitive(Box::new(bg_bands), cx).unwrap();
            chart.try_add_primitive(Box::new(watermark), cx).unwrap();
            chart
                .try_add_primitive(Box::new(band_fill.clone()), cx)
                .unwrap();
            chart
                .try_add_primitive(Box::new(extremes.clone()), cx)
                .unwrap();
            chart.try_add_primitive(Box::new(rsi_extremes), cx).unwrap();
            chart.try_add_primitive(Box::new(rsi_lines), cx).unwrap();
            chart
                .try_add_primitive(Box::new(price_lines.clone()), cx)
                .unwrap();
            chart
                .try_add_primitive(Box::new(marks.clone()), cx)
                .unwrap();
            chart
                .try_add_primitive(Box::new(shapes.clone()), cx)
                .unwrap();
            chart
                .try_add_primitive(Box::new(trading.clone()), cx)
                .unwrap();
            chart.try_add_primitive(Box::new(main_legend), cx).unwrap();
            chart.try_add_primitive(Box::new(vol_legend), cx).unwrap();
            chart.try_add_primitive(Box::new(rsi_legend), cx).unwrap();

            // Pointer pipeline: mark hover tooltip, Click-Move-Click drawing,
            // trading drags/actions, and ShapesInteractionHelper.
            let marks_ptr = marks.clone();
            let shapes_ptr = shapes.clone();
            let trading_ptr = trading.clone();
            let helper_ptr = helper.clone();
            let interaction_ptr = interaction.clone();
            let status_ptr = status.clone();

            chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                let mut hover_changed = false;
                if matches!(ev.kind, PointerEventKind::Move | PointerEventKind::Leave) {
                    let (new_bar, new_ts) = if ev.kind == PointerEventKind::Leave {
                        (None, None)
                    } else if let Some((_, ref hit)) = ev.hit {
                        match MarkHit::parse(hit) {
                            Some(MarkHit::Bar(id)) => (Some(id.to_owned()), None),
                            Some(MarkHit::Timescale(id)) => (None, Some(id.to_owned())),
                            None => (None, None),
                        }
                    } else {
                        (None, None)
                    };
                    let mut m = marks_ptr.borrow_mut();
                    if m.hovered_bar_mark() != new_bar.as_deref()
                        || m.hovered_timescale_mark() != new_ts.as_deref()
                    {
                        m.set_hovered_bar_mark(new_bar);
                        m.set_hovered_timescale_mark(new_ts);
                        hover_changed = true;
                    }
                }

                // Active order-line drag.
                let active_order = interaction_ptr.borrow().order_drag.clone();
                if let Some(drag) = active_order {
                    match ev.kind {
                        PointerEventKind::Move => {
                            if ev.pane.as_ref() == Some(&PaneId::Main)
                                && let Some(price) = ev.value
                                && price.is_finite()
                            {
                                let mut t = trading_ptr.borrow_mut();
                                if let Some(mut order) =
                                    t.orders().iter().find(|o| o.id == drag.id).cloned()
                                {
                                    order.price = price;
                                    let _ = t.try_upsert_order(order);
                                    *status_ptr.borrow_mut() =
                                        format!("Moving {} -> {:.2}", drag.id, price);
                                }
                            }
                            return PointerAction::Consume;
                        }
                        PointerEventKind::Up => {
                            interaction_ptr.borrow_mut().order_drag = None;
                            *status_ptr.borrow_mut() = format!("Order {} updated", drag.id);
                            return PointerAction::Consume;
                        }
                        _ => return PointerAction::Consume,
                    }
                }

                // Click-Move-Click drawing creation.
                let (tool, draft) = {
                    let st = interaction_ptr.borrow();
                    (st.tool, st.draft)
                };
                if tool != DrawTool::Select || draft.is_some() {
                    match ev.kind {
                        PointerEventKind::ContextMenu if draft.is_some() => {
                            let cancelled = interaction_ptr.borrow_mut().draft.take();
                            if let Some(d) = cancelled {
                                shapes_ptr.borrow_mut().remove(d.shape_id);
                            }
                            interaction_ptr.borrow_mut().tool = DrawTool::Select;
                            *status_ptr.borrow_mut() = "Cancelled drawing".to_owned();
                            return PointerAction::Consume;
                        }
                        PointerEventKind::Up if draft.is_some() => return PointerAction::Consume,
                        PointerEventKind::Down if ev.button == Some(MouseButton::Left) => {
                            if draft.is_some() {
                                let committed = interaction_ptr.borrow_mut().draft.take();
                                interaction_ptr.borrow_mut().tool = DrawTool::Select;
                                if let Some(d) = committed {
                                    *status_ptr.borrow_mut() =
                                        format!("Placed {:?} ({})", d.tool, d.shape_id);
                                }
                                return PointerAction::Consume;
                            }
                            if ev.pane.as_ref() == Some(&PaneId::Main)
                                && let (Some(ts), Some(price)) = (ev.timestamp, ev.value)
                                && price.is_finite()
                            {
                                if tool == DrawTool::HorizontalLine {
                                    let mut entity =
                                        ShapeEntity::new(ShapeKind::HorizontalLine { price });
                                    entity.style.color = Some(Color::from_rgb_hex(0x38bdf8));
                                    let added = shapes_ptr.borrow_mut().try_add_selected(entity);
                                    if added.is_ok() {
                                        *status_ptr.borrow_mut() =
                                            format!("Added HorizontalLine @ {price:.2}");
                                    }
                                    interaction_ptr.borrow_mut().tool = DrawTool::Select;
                                    return PointerAction::Consume;
                                }
                                let start = ShapeAnchor::new(ts, price);
                                let entity = make_draft_entity(tool, start, start);
                                let added = shapes_ptr.borrow_mut().try_add_selected(entity);
                                if let Ok(shape_id) = added {
                                    interaction_ptr.borrow_mut().draft = Some(ActiveDraft {
                                        shape_id,
                                        tool,
                                        start,
                                    });
                                    *status_ptr.borrow_mut() = format!(
                                        "Placing {tool:?}: move pointer, click to finish (Esc cancels)"
                                    );
                                    return PointerAction::Consume;
                                }
                            }
                            return PointerAction::Propagate;
                        }
                        PointerEventKind::Move => {
                            if let Some(d) = draft
                                && let (Some(ts), Some(mut price)) = (ev.timestamp, ev.value)
                                && price.is_finite()
                            {
                                if d.tool == DrawTool::TrendLine && ev.modifiers.shift {
                                    price = d.start.price;
                                }
                                let end = ShapeAnchor::new(ts, price);
                                let entity = make_draft_entity(d.tool, d.start, end);
                                let _ = shapes_ptr.borrow_mut().try_update(d.shape_id, entity);
                                return PointerAction::PropagateAndRepaint;
                            }
                        }
                        _ => {}
                    }
                }

                // Trading buttons & draggable order lines.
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
                            let original = trading_ptr
                                .borrow()
                                .orders()
                                .iter()
                                .find(|o| o.id == id && o.draggable)
                                .map(|o| o.price);
                            if let Some(original_price) = original {
                                interaction_ptr.borrow_mut().order_drag = Some(OrderDrag {
                                    id: id.to_owned(),
                                    original_price,
                                });
                                *status_ptr.borrow_mut() =
                                    format!("Dragging {id} (Esc restores {original_price:.2})");
                                return PointerAction::Consume;
                            }
                        }
                        TradingHit::PositionClose(id) => {
                            trading_ptr.borrow_mut().remove_position(id);
                            *status_ptr.borrow_mut() = format!("Closed position {id}");
                            return PointerAction::Consume;
                        }
                        TradingHit::PositionReverse(id) => {
                            *status_ptr.borrow_mut() = format!("Reverse requested for {id}");
                            return PointerAction::Consume;
                        }
                        _ => {}
                    }
                }

                let action = {
                    let mut s = shapes_ptr.borrow_mut();
                    helper_ptr.borrow_mut().handle_pointer_event(ev, &mut s)
                };
                if action == PointerAction::Propagate && hover_changed {
                    PointerAction::PropagateAndRepaint
                } else {
                    action
                }
            })));

            let shapes_key = shapes.clone();
            let trading_key = trading.clone();
            let helper_key = helper.clone();
            let interaction_key = interaction.clone();
            let status_key = status.clone();
            chart.set_on_key_down(Some(Rc::new(move |ev| match ev.keystroke.key.as_str() {
                "escape" => {
                    let draft = interaction_key.borrow_mut().draft.take();
                    if let Some(d) = draft {
                        shapes_key.borrow_mut().remove(d.shape_id);
                        interaction_key.borrow_mut().tool = DrawTool::Select;
                        *status_key.borrow_mut() = "Cancelled drawing (Esc)".to_owned();
                        return true;
                    }
                    let drag = interaction_key.borrow_mut().order_drag.take();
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
                    if helper_key.borrow().is_dragging() {
                        helper_key.borrow_mut().cancel();
                        *status_key.borrow_mut() = "Cancelled shape drag (Esc)".to_owned();
                        return true;
                    }
                    if shapes_key.borrow().selected().is_some() {
                        shapes_key.borrow_mut().set_selected(None);
                        *status_key.borrow_mut() = "Deselected shape (Esc)".to_owned();
                        return true;
                    }
                    if interaction_key.borrow().tool != DrawTool::Select {
                        interaction_key.borrow_mut().tool = DrawTool::Select;
                        *status_key.borrow_mut() = "Tool reset to Select (Esc)".to_owned();
                        return true;
                    }
                    false
                }
                "delete" | "backspace" => {
                    let selected = shapes_key.borrow().selected();
                    if let Some(id) = selected {
                        shapes_key.borrow_mut().remove(id);
                        *status_key.borrow_mut() = format!("Deleted shape {id}");
                        return true;
                    }
                    false
                }
                _ => false,
            })));

            (vwap_id, boll_upper, boll_lower, band_id)
        });

        let _task = cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                if weak.update(cx, |this, cx| this.tick(cx)).is_err() {
                    break;
                }
            }
        });

        Self {
            chart,
            indicators,
            vwap_id,
            boll_upper,
            boll_lower,
            band_fill,
            band_id,
            extremes,
            marks,
            price_lines,
            pivot_line_id,
            trading,
            shapes,
            helper,
            interaction,
            status,
            dark: true,
            candles_visible: true,
            bar_colors_enabled: true,
            vwap_step_mode: true,
            countdown_enabled: true,
            cloud_visible: true,
            cloud_semantic: true,
            show_high: true,
            show_low: true,
            show_bar_marks: true,
            show_events: true,
            show_tooltips: true,
            show_pivot: true,
            show_orders: true,
            show_positions: true,
            show_executions: true,
            show_shape_tags: true,
            show_axis_highlights: true,
            rng,
            ticks_in_bar: 0,
            countdown_secs: BAR_PERIOD_SECS as u32 - 1,
            _task,
        }
    }

    fn invalidate(&self, cx: &mut Context<Self>) {
        self.chart.update(cx, |chart, cx| {
            chart.invalidate_primitives(cx);
        });
        cx.notify();
    }

    fn set_tool(&mut self, tool: DrawTool, cx: &mut Context<Self>) {
        let cancelled = self.interaction.borrow_mut().draft.take();
        if let Some(d) = cancelled {
            self.shapes.borrow_mut().remove(d.shape_id);
        }
        self.helper.borrow_mut().cancel();
        self.interaction.borrow_mut().tool = tool;
        *self.status.borrow_mut() = match tool {
            DrawTool::Select => "Select tool: click or drag shapes & handles".to_owned(),
            DrawTool::HorizontalLine => {
                "HorizontalLine tool: click anywhere on main pane to place".to_owned()
            }
            DrawTool::PriceDateRange => {
                "PriceDateRange ruler: click start point, move, click end".to_owned()
            }
            DrawTool::TrendLine => {
                "TrendLine tool: click start point, move, click end (Shift horizontal)".to_owned()
            }
            DrawTool::Rect => {
                "Rect tool: click first corner, move, click second corner (live axis tint)"
                    .to_owned()
            }
        };
        self.invalidate(cx);
    }

    fn toggle_candles(&mut self, cx: &mut Context<Self>) {
        self.candles_visible = !self.candles_visible;
        let visible = self.candles_visible;
        self.chart.update(cx, |chart, cx| {
            chart.set_main_series_visible(visible, cx);
        });
        cx.notify();
    }

    fn toggle_bar_colors(&mut self, cx: &mut Context<Self>) {
        self.bar_colors_enabled = !self.bar_colors_enabled;
        let enabled = self.bar_colors_enabled;
        self.chart.update(cx, |chart, cx| {
            if enabled {
                let colors = chart.with_bar_store(compute_store_breakout_colors);
                let _ = chart.try_set_bar_colors(colors, cx);
            } else {
                chart.clear_bar_colors(cx);
            }
        });
        cx.notify();
    }

    fn toggle_vwap_step(&mut self, cx: &mut Context<Self>) {
        self.vwap_step_mode = !self.vwap_step_mode;
        let line_type = if self.vwap_step_mode {
            LineType::Step
        } else {
            LineType::Simple
        };
        let vwap_id = self.vwap_id;
        self.chart.update(cx, |chart, cx| {
            let mut vwap_override = LineStyleOverrides::default();
            vwap_override.width = Some(2.0);
            vwap_override.line_type = Some(line_type);
            let _ = self.indicators.try_set_plot_appearance(
                chart,
                vwap_id,
                "vwap",
                SeriesAppearance::ThemeLine {
                    palette_slot: 2,
                    overrides: vwap_override,
                },
                cx,
            );
        });
        cx.notify();
    }

    fn toggle_countdown(&mut self, cx: &mut Context<Self>) {
        self.countdown_enabled = !self.countdown_enabled;
        let sub = self
            .countdown_enabled
            .then(|| format_countdown(self.countdown_secs));
        self.chart.update(cx, |chart, cx| {
            chart.set_last_price_subtitle(sub, cx);
        });
        cx.notify();
    }

    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        let style = if self.dark {
            ChartStyle::dark()
        } else {
            ChartStyle::light()
        };
        self.chart.update(cx, |chart, cx| {
            let _ = chart.try_set_style(style, cx);
        });
        cx.notify();
    }

    fn toggle_cloud_visible(&mut self, cx: &mut Context<Self>) {
        self.cloud_visible = !self.cloud_visible;
        self.band_fill.borrow_mut().set_visible(self.cloud_visible);
        self.invalidate(cx);
    }

    fn toggle_cloud_style(&mut self, cx: &mut Context<Self>) {
        self.cloud_semantic = !self.cloud_semantic;
        let spec = if self.cloud_semantic {
            BandFillSpec::new(self.boll_upper, self.boll_lower)
        } else {
            BandFillSpec::uniform(
                self.boll_upper,
                self.boll_lower,
                Color::rgba(0x38, 0xbd, 0xf8, 42),
            )
        };
        let _ = self.band_fill.borrow_mut().try_update(self.band_id, spec);
        self.invalidate(cx);
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.ticks_in_bar += 1;
        if self.countdown_secs > 0 {
            self.countdown_secs -= 1;
        }
        let Some(last) = self.chart.read(cx).last_bar() else {
            return;
        };
        let bar = if self.ticks_in_bar >= TICKS_PER_BAR {
            self.ticks_in_bar = 0;
            self.countdown_secs = BAR_PERIOD_SECS as u32 - 1;
            let open = last.close;
            let close = (open + next_rand(&mut self.rng) * 0.7).clamp(90.0, 128.0);
            Bar::new(
                last.timestamp + BAR_PERIOD_SECS * 1_000,
                open,
                open.max(close) + 0.3,
                open.min(close) - 0.3,
                close,
                320.0 + next_rand(&mut self.rng).abs() * 1_400.0,
            )
            .expect("valid new bar")
        } else {
            let close = (last.close + next_rand(&mut self.rng) * 0.5).clamp(90.0, 128.0);
            Bar::new(
                last.timestamp,
                last.open,
                last.high.max(close),
                last.low.min(close),
                close,
                last.volume + 35.0,
            )
            .expect("valid tail bar")
        };

        let bar_colors_enabled = self.bar_colors_enabled;
        let countdown_sub = self
            .countdown_enabled
            .then(|| format_countdown(self.countdown_secs));
        self.chart.update(cx, |chart, cx| {
            chart.batch(cx, |chart, cx| {
                let _ = chart.try_upsert_last(bar, cx);
                let _ = self.indicators.try_sync_into(chart, cx);
                if bar_colors_enabled {
                    let colors = chart.with_bar_store(compute_store_breakout_colors);
                    let _ = chart.try_set_bar_colors(colors, cx);
                }
                chart.set_last_price_subtitle(countdown_sub, cx);
            });
        });
    }
}

impl Render for ProShowcaseView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.chart.read(cx).style().clone();
        let bg = rgba(style.background.to_rgba_u32());
        let panel_bg = rgba(style.panel_background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());
        let muted = rgba(style.muted_text.to_rgba_u32());
        let active_bg = rgba(Color::from_rgb_hex(0x2563eb).to_rgba_u32());
        let active_fg = rgba(Color::from_rgb_hex(0xffffff).to_rgba_u32());
        let active_tool = self.interaction.borrow().tool;
        let status_text = self.status.borrow().clone();

        let pill = |id: &'static str, label: &'static str, active: bool| {
            div()
                .id(id)
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .border_1()
                .border_color(if active { active_bg } else { border })
                .bg(if active { active_bg } else { panel_bg })
                .text_size(px(11.5))
                .text_color(if active { active_fg } else { text })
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
                    .gap(px(5.0))
                    .px(px(12.0))
                    .py(px(7.0))
                    .border_b_1()
                    .border_color(border)
                    // Row 1: Core chart switches & theme.
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .mr(px(4.0))
                                    .child("Core:"),
                            )
                            .child(
                                pill("tog-candles", "Candles", self.candles_visible).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| this.toggle_candles(cx)),
                                ),
                            )
                            .child(
                                pill("tog-bar-colors", "BarColors", self.bar_colors_enabled)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| this.toggle_bar_colors(cx)),
                                    ),
                            )
                            .child(
                                pill("tog-step", "StepLine", self.vwap_step_mode).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| this.toggle_vwap_step(cx)),
                                ),
                            )
                            .child(
                                pill("tog-countdown", "Countdown", self.countdown_enabled)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| this.toggle_countdown(cx)),
                                    ),
                            )
                            .child(
                                pill(
                                    "tog-theme",
                                    if self.dark {
                                        "Theme: Dark"
                                    } else {
                                        "Theme: Light"
                                    },
                                    false,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| this.toggle_theme(cx)),
                                ),
                            ),
                    )
                    // Row 2: Overlay primitives & granular category toggles.
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .mr(px(4.0))
                                    .child("Overlays:"),
                            )
                            .child(
                                pill("tog-cloud", "Cloud", self.cloud_visible).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| this.toggle_cloud_visible(cx)),
                                ),
                            )
                            .child(
                                pill(
                                    "tog-cloud-style",
                                    if self.cloud_semantic {
                                        "Cloud: Semantic"
                                    } else {
                                        "Cloud: Blue"
                                    },
                                    !self.cloud_semantic,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| this.toggle_cloud_style(cx)),
                                ),
                            )
                            .child(pill("tog-hi", "Hi", self.show_high).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.show_high = !this.show_high;
                                    this.extremes.borrow_mut().set_show_high(this.show_high);
                                    this.invalidate(cx);
                                }),
                            ))
                            .child(pill("tog-lo", "Lo", self.show_low).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.show_low = !this.show_low;
                                    this.extremes.borrow_mut().set_show_low(this.show_low);
                                    this.invalidate(cx);
                                }),
                            ))
                            .child(
                                pill("tog-bar-marks", "BarMarks", self.show_bar_marks)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.show_bar_marks = !this.show_bar_marks;
                                            this.marks
                                                .borrow_mut()
                                                .set_show_bar_marks(this.show_bar_marks);
                                            this.invalidate(cx);
                                        }),
                                    ),
                            )
                            .child(
                                pill("tog-events", "Events", self.show_events).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.show_events = !this.show_events;
                                        this.marks
                                            .borrow_mut()
                                            .set_show_timescale_marks(this.show_events);
                                        this.invalidate(cx);
                                    }),
                                ),
                            )
                            .child(
                                pill("tog-tooltips", "Tooltips", self.show_tooltips).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.show_tooltips = !this.show_tooltips;
                                        this.marks
                                            .borrow_mut()
                                            .set_show_tooltips(this.show_tooltips);
                                        this.invalidate(cx);
                                    }),
                                ),
                            )
                            .child(pill("tog-pivot", "Pivot", self.show_pivot).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.show_pivot = !this.show_pivot;
                                    let _ = this
                                        .price_lines
                                        .borrow_mut()
                                        .try_set_visible(this.pivot_line_id, this.show_pivot);
                                    this.invalidate(cx);
                                }),
                            ))
                            .child(
                                pill("tog-orders", "Orders", self.show_orders).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.show_orders = !this.show_orders;
                                        this.trading.borrow_mut().set_show_orders(this.show_orders);
                                        this.invalidate(cx);
                                    }),
                                ),
                            )
                            .child(pill("tog-pos", "Pos", self.show_positions).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.show_positions = !this.show_positions;
                                    this.trading
                                        .borrow_mut()
                                        .set_show_positions(this.show_positions);
                                    this.invalidate(cx);
                                }),
                            ))
                            .child(
                                pill("tog-execs", "Execs", self.show_executions).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.show_executions = !this.show_executions;
                                        this.trading
                                            .borrow_mut()
                                            .set_show_executions(this.show_executions);
                                        this.invalidate(cx);
                                    }),
                                ),
                            ),
                    )
                    // Row 3: Drawing tools, axis tags toggle, and live status.
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(muted)
                                    .mr(px(4.0))
                                    .child("Tools:"),
                            )
                            .child(
                                pill("tool-select", "Select", active_tool == DrawTool::Select)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.set_tool(DrawTool::Select, cx);
                                        }),
                                    ),
                            )
                            .child(
                                pill(
                                    "tool-hline",
                                    "+ H-Line",
                                    active_tool == DrawTool::HorizontalLine,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_tool(DrawTool::HorizontalLine, cx);
                                    }),
                                ),
                            )
                            .child(
                                pill(
                                    "tool-ruler",
                                    "+ Ruler",
                                    active_tool == DrawTool::PriceDateRange,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.set_tool(DrawTool::PriceDateRange, cx);
                                    }),
                                ),
                            )
                            .child(
                                pill("tool-trend", "+ Trend", active_tool == DrawTool::TrendLine)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.set_tool(DrawTool::TrendLine, cx);
                                        }),
                                    ),
                            )
                            .child(
                                pill("tool-rect", "+ Rect", active_tool == DrawTool::Rect)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.set_tool(DrawTool::Rect, cx);
                                        }),
                                    ),
                            )
                            .child(
                                pill("tog-shape-tags", "ShapeTags", self.show_shape_tags)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.show_shape_tags = !this.show_shape_tags;
                                            this.shapes
                                                .borrow_mut()
                                                .set_show_axis_labels(this.show_shape_tags);
                                            this.invalidate(cx);
                                        }),
                                    ),
                            )
                            .child(
                                pill("tog-axis-tint", "Axis Tint", self.show_axis_highlights)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.show_axis_highlights = !this.show_axis_highlights;
                                            this.shapes.borrow_mut().set_show_axis_highlights(
                                                this.show_axis_highlights,
                                            );
                                            this.invalidate(cx);
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .ml(px(10.0))
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child(status_text),
                            ),
                    ),
            )
            .child(div().flex_1().min_h_0().w_full().child(self.chart.clone()))
    }
}

fn make_draft_entity(tool: DrawTool, start: ShapeAnchor, end: ShapeAnchor) -> ShapeEntity {
    match tool {
        DrawTool::PriceDateRange => ShapeEntity::new(ShapeKind::price_date_range(start, end)),
        DrawTool::HorizontalLine => {
            ShapeEntity::new(ShapeKind::HorizontalLine { price: start.price })
        }
        DrawTool::Rect => {
            let mut entity = ShapeEntity::new(ShapeKind::Rect {
                start,
                end,
                fill_color: None,
                border_color: None,
                border_width: 2.0,
            });
            entity.style.color = Some(Color::from_rgb_hex(0x2962ff));
            entity
        }
        DrawTool::TrendLine | DrawTool::Select => {
            let mut entity = ShapeEntity::new(ShapeKind::TrendLine {
                start,
                end,
                extend_left: false,
                extend_right: false,
            });
            entity.style.color = Some(Color::from_rgb_hex(0xbc8cff));
            entity
        }
    }
}

fn format_countdown(secs: u32) -> String {
    let mins = secs / 60;
    let rem = secs % 60;
    format!("{mins:02}:{rem:02}")
}

fn compute_breakout_colors(bars: &[Bar]) -> Vec<Option<BarColorOverride>> {
    let gold = BarColorOverride::solid(Color::from_rgb_hex(0xf59e0b));
    let cyan = BarColorOverride::solid(Color::from_rgb_hex(0x06b6d4));
    bars.iter()
        .map(|b| {
            if b.volume > 1_850.0 {
                Some(if b.close >= b.open { gold } else { cyan })
            } else {
                None
            }
        })
        .collect()
}

fn compute_store_breakout_colors(
    store: &gpui_klinechart::core::BarStore,
) -> Vec<Option<BarColorOverride>> {
    let gold = BarColorOverride::solid(Color::from_rgb_hex(0xf59e0b));
    let cyan = BarColorOverride::solid(Color::from_rgb_hex(0x06b6d4));
    let opens = store.opens();
    let closes = store.closes();
    let volumes = store.volumes();
    (0..store.len())
        .map(|i| {
            if volumes[i] > 1_850.0 {
                Some(if closes[i] >= opens[i] { gold } else { cyan })
            } else {
                None
            }
        })
        .collect()
}

fn build_bars(rng: &mut u64, count: usize) -> Vec<Bar> {
    let start_ts = 1_764_518_400_000_i64;
    let mut price = 104.0_f64;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let open = price;
        let drift = (i as f64 * 0.08).sin() * 0.35;
        let close = (open + drift + next_rand(rng) * 1.1).clamp(92.0, 126.0);
        let high = open.max(close) + (next_rand(rng).abs() * 0.7 + 0.15);
        let low = open.min(close) - (next_rand(rng).abs() * 0.7 + 0.15);
        let volume = 500.0 + next_rand(rng).abs() * 1_650.0;
        out.push(
            Bar::new(
                start_ts + i as i64 * BAR_PERIOD_SECS * 1_000,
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

        let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart · pro_features_showcase".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(ProShowcaseView::new))
            .detach_and_log_err(cx);
    });
}

//! Chart annotations, extreme markers, and crossing-aware band fills.
//!
//! Demonstrates five overlay primitives together:
//! - [`BackgroundBandsPrimitive`]: timestamp-range session shading.
//! - [`WatermarkPrimitive`]: symbol/timeframe watermark with anchor cycling
//!   (`Center` / `TopLeft` / `BottomRight`).
//! - [`MarksPrimitive`]: [`BarMark`] arrows, [`TimescaleMark`] event bubbles,
//!   multi-line hover tooltips, and independent visibility toggles.
//! - [`ExtremesPrimitive`]: visible-range high/low slanted leaders with
//!   pixel-margin autoscale and independent `Hi` / `Lo` toggles.
//! - [`BandFillPrimitive`]: Bollinger channel + Ichimoku Kumo cloud fills with
//!   per-band `try_set_band_visible` and global `set_visible` toggles.
//!
//! Run with:
//! `cargo run -p gpui-klinechart-overlays --example annotations_and_bands`

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::core::Bar;
use gpui_klinechart::{
    ChartStyle, Color, KLineChart, PaneId, PointerAction, PointerEventKind, SeriesId,
};
use gpui_klinechart_indicators::{Boll, Ichimoku, IndicatorOverlayController};
use gpui_klinechart_overlays::{
    BackgroundBand, BackgroundBandsPrimitive, BandFillId, BandFillPrimitive, BandFillSpec, BarMark,
    ExtremesPrimitive, LegendPrimitive, MarkHit, MarkPosition, MarkShape, MarksPrimitive,
    PriceLineId, PriceLineLabelAlign, PriceLinePrimitive, PriceLineSpec, TimescaleMark,
    WatermarkAnchor, WatermarkLine, WatermarkPrimitive,
};

const START_TS_MS: i64 = 1_764_518_400_000; // 2025-11-30 16:00:00.000 UTC
const BAR_STEP_MS: i64 = 300_000;

fn next_anchor(anchor: WatermarkAnchor) -> WatermarkAnchor {
    match anchor {
        WatermarkAnchor::Center => WatermarkAnchor::TopLeft,
        WatermarkAnchor::TopLeft => WatermarkAnchor::BottomRight,
        WatermarkAnchor::BottomRight => WatermarkAnchor::Center,
    }
}

fn anchor_label(anchor: WatermarkAnchor) -> &'static str {
    match anchor {
        WatermarkAnchor::Center => "Center",
        WatermarkAnchor::TopLeft => "TopLeft",
        WatermarkAnchor::BottomRight => "BottomRight",
    }
}

struct AnnotationsAndBandsView {
    chart: Entity<KLineChart>,
    _indicators: IndicatorOverlayController,
    bands: Rc<RefCell<BackgroundBandsPrimitive>>,
    initial_bands: Vec<BackgroundBand>,
    watermark: Rc<RefCell<WatermarkPrimitive>>,
    marks: Rc<RefCell<MarksPrimitive>>,
    extremes: Rc<RefCell<ExtremesPrimitive>>,
    price_lines: Rc<RefCell<PriceLinePrimitive>>,
    ref_line_id: PriceLineId,
    ref_line_price: f64,
    band_fill: Rc<RefCell<BandFillPrimitive>>,
    boll_band_id: BandFillId,
    cloud_band_id: BandFillId,
    boll_series_ids: Vec<SeriesId>,
    kumo_series_ids: Vec<SeriesId>,
    show_bg: bool,
    wm_anchor: WatermarkAnchor,
    show_bar_marks: bool,
    show_events: bool,
    large_bubbles: bool,
    show_tooltips: bool,
    show_extremes: bool,
    thick_stems: bool,
    price_line_align: PriceLineLabelAlign,
    show_high: bool,
    show_low: bool,
    show_fills: bool,
    show_boll_fill: bool,
    show_kumo_fill: bool,
    dark: bool,
}

impl AnnotationsAndBandsView {
    fn new(cx: &mut Context<Self>) -> Self {
        let mut rng = 0xbaad_f00d_2026_1234_u64;
        let bars = build_bars(&mut rng, 180);

        let initial_bands = vec![
            BackgroundBand::new(
                bars[20].timestamp,
                bars[58].timestamp,
                Color::rgba(0x58, 0xa6, 0xff, 16),
            ),
            BackgroundBand::new(
                bars[105].timestamp,
                bars[145].timestamp,
                Color::rgba(0x26, 0xa6, 0x9a, 14),
            ),
        ];
        let bands = Rc::new(RefCell::new(BackgroundBandsPrimitive::new()));
        bands
            .borrow_mut()
            .try_set_bands(&initial_bands)
            .expect("valid background bands");

        let watermark = Rc::new(RefCell::new(WatermarkPrimitive::new()));
        watermark
            .borrow_mut()
            .try_set_lines(vec![
                WatermarkLine::new("BTCUSDT · 5m", 32.0),
                WatermarkLine::new("Annotations & Bands", 13.0),
            ])
            .expect("valid watermark");

        // Pin BUY/TP marks to actual local swing low/high bars so annotations read clearly.
        let buy_idx = (60..110)
            .min_by(|&a, &b| bars[a].low.total_cmp(&bars[b].low))
            .unwrap_or(95);
        let tp_idx = (115..160)
            .max_by(|&a, &b| bars[a].high.total_cmp(&bars[b].high))
            .unwrap_or(148);

        let marks = Rc::new(RefCell::new(
            MarksPrimitive::try_new(PaneId::Main).expect("valid main pane"),
        ));
        marks
            .borrow_mut()
            .try_set_bar_marks(vec![
                BarMark {
                    id: "sig:buy".to_owned(),
                    timestamp: bars[buy_idx].timestamp,
                    position: MarkPosition::BelowBar,
                    shape: MarkShape::ArrowUp,
                    color: None,
                    size: 11.0,
                    text: Some("BUY".to_owned()),
                    tooltip: Some("Breakout Long\nVol: 2.1x avg".to_owned()),
                },
                BarMark {
                    id: "sig:tp".to_owned(),
                    timestamp: bars[tp_idx].timestamp,
                    position: MarkPosition::AboveBar,
                    shape: MarkShape::ArrowDown,
                    color: None,
                    size: 11.0,
                    text: Some("TP".to_owned()),
                    tooltip: Some("Take Profit\nNear upper cloud edge".to_owned()),
                },
            ])
            .expect("valid bar marks");
        marks
            .borrow_mut()
            .try_set_timescale_marks(vec![
                TimescaleMark {
                    id: "evt:earnings".to_owned(),
                    timestamp: bars[108].timestamp,
                    label: "E".to_owned(),
                    color: None,
                    tooltip: Some("Earnings Release\nBeat +12%".to_owned()),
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

        let extremes = Rc::new(RefCell::new(ExtremesPrimitive::new()));
        // Place the Reference price line near mid-range so it stays clear of the high extreme & last-price tag.
        let min_low = bars.iter().map(|b| b.low).fold(f64::INFINITY, f64::min);
        let max_high = bars
            .iter()
            .map(|b| b.high)
            .fold(f64::NEG_INFINITY, f64::max);
        let ref_line_price = ((min_low + max_high) * 0.52 * 100.0).round() / 100.0;
        let price_lines = Rc::new(RefCell::new(
            PriceLinePrimitive::try_new(PaneId::Main).expect("valid main pane"),
        ));
        let ref_line_id = price_lines
            .borrow_mut()
            .try_add(
                PriceLineSpec::new(ref_line_price)
                    .with_label("Reference")
                    .with_color(Color::from_rgb_hex(0x38bdf8))
                    .with_label_align(PriceLineLabelAlign::Left),
            )
            .expect("valid reference price line");
        let band_fill = Rc::new(RefCell::new(
            BandFillPrimitive::try_new(PaneId::Main).expect("valid main pane"),
        ));
        let legend = Rc::new(RefCell::new(LegendPrimitive::new()));
        legend
            .borrow_mut()
            .set_title(Some("BTCUSDT · 5m".to_owned()));

        let mut indicators = IndicatorOverlayController::new();
        let chart = cx.new(|_| KLineChart::new());
        cx.observe(&chart, |_, _, cx| cx.notify()).detach();

        let (boll_band_id, cloud_band_id, boll_series_ids, kumo_series_ids) =
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.08, cx).expect("valid bars");
                let _ = chart.try_set_right_offset(6.0, cx);
                let boll_id = indicators
                    .try_add_indicator(
                        chart,
                        Box::new(Boll::new(20, 2.0).expect("valid boll")),
                        PaneId::Main,
                        cx,
                    )
                    .expect("add boll");
                let ich_id = indicators
                    .try_add_indicator(chart, Box::new(Ichimoku::standard()), PaneId::Main, cx)
                    .expect("add ichimoku");

                let boll_basis = indicators.series_id(boll_id, "basis").expect("boll basis");
                let boll_up = indicators.series_id(boll_id, "upper").expect("boll upper");
                let boll_lo = indicators.series_id(boll_id, "lower").expect("boll lower");
                let senkou_a = indicators.series_id(ich_id, "senkou_a").expect("senkou_a");
                let senkou_b = indicators.series_id(ich_id, "senkou_b").expect("senkou_b");

                // Hide Bollinger and Ichimoku signal lines (tenkan/kijun/chikou) on startup
                // so the crossing-aware Kumo cloud + annotations showcase cleanly without line clutter.
                let boll_series_ids = vec![boll_basis, boll_up, boll_lo];
                for &sid in &boll_series_ids {
                    let _ = chart.try_set_series_visible(sid, false, cx);
                }
                for plot_key in ["tenkan", "kijun", "chikou"] {
                    if let Some(sid) = indicators.series_id(ich_id, plot_key) {
                        let _ = chart.try_set_series_visible(sid, false, cx);
                    }
                }
                let kumo_series_ids = vec![senkou_a, senkou_b];

                let mut fills = band_fill.borrow_mut();
                let boll_band_id = fills.add(BandFillSpec::uniform(
                    boll_up,
                    boll_lo,
                    Color::rgba(0x38, 0xbd, 0xf8, 28),
                ));
                let _ = fills.try_set_band_visible(boll_band_id, false);
                let cloud_band_id = fills.add(BandFillSpec::new(senkou_a, senkou_b));
                drop(fills);

                chart
                    .try_add_primitive(Box::new(bands.clone()), cx)
                    .expect("mount background bands");
                chart
                    .try_add_primitive(Box::new(watermark.clone()), cx)
                    .expect("mount watermark");
                chart
                    .try_add_primitive(Box::new(band_fill.clone()), cx)
                    .expect("mount band fill");
                chart
                    .try_add_primitive(Box::new(extremes.clone()), cx)
                    .expect("mount extremes");
                chart
                    .try_add_primitive(Box::new(price_lines.clone()), cx)
                    .expect("mount price lines");
                chart
                    .try_add_primitive(Box::new(marks.clone()), cx)
                    .expect("mount marks");
                chart
                    .try_add_primitive(Box::new(legend), cx)
                    .expect("mount legend");

                let marks_ptr = marks.clone();
                chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                    if !matches!(ev.kind, PointerEventKind::Move | PointerEventKind::Leave) {
                        return PointerAction::Propagate;
                    }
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
                        return PointerAction::PropagateAndRepaint;
                    }
                    PointerAction::Propagate
                })));

                (
                    boll_band_id,
                    cloud_band_id,
                    boll_series_ids,
                    kumo_series_ids,
                )
            });

        Self {
            chart,
            _indicators: indicators,
            bands,
            initial_bands,
            watermark,
            marks,
            extremes,
            price_lines,
            ref_line_id,
            ref_line_price,
            band_fill,
            boll_band_id,
            cloud_band_id,
            boll_series_ids,
            kumo_series_ids,
            show_bg: true,
            wm_anchor: WatermarkAnchor::Center,
            show_bar_marks: true,
            show_events: true,
            large_bubbles: false,
            show_tooltips: true,
            show_extremes: true,
            thick_stems: false,
            price_line_align: PriceLineLabelAlign::Left,
            show_high: true,
            show_low: true,
            show_fills: true,
            show_boll_fill: false,
            show_kumo_fill: true,
            dark: true,
        }
    }

    fn invalidate(&self, cx: &mut Context<Self>) {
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

impl Render for AnnotationsAndBandsView {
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

        let btn = |id: &'static str, label: String, active: bool| {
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
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("Bands, Clouds & Annotations"),
                                    )
                                    .child(div().text_size(px(11.5)).text_color(muted).child(
                                        "Kumo cloud · Extremes · Marks · Hover events for tooltips",
                                    )),
                            )
                            .child(
                                btn(
                                    "theme",
                                    if self.dark { "Light" } else { "Dark" }.to_owned(),
                                    !self.dark,
                                )
                                .on_mouse_down(MouseButton::Left, cx.listener(Self::toggle_theme)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(5.0))
                            .child(btn("bg", "BgBands".to_owned(), self.show_bg).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.show_bg = !this.show_bg;
                                    if this.show_bg {
                                        this.bands
                                            .borrow_mut()
                                            .try_set_bands(&this.initial_bands)
                                            .expect("valid background bands");
                                    } else {
                                        this.bands.borrow_mut().clear();
                                    }
                                    this.invalidate(cx);
                                }),
                            ))
                            .child(
                                btn(
                                    "wm",
                                    format!("WM: {}", anchor_label(self.wm_anchor)),
                                    self.wm_anchor != WatermarkAnchor::Center,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.wm_anchor = next_anchor(this.wm_anchor);
                                        this.watermark.borrow_mut().set_anchor(this.wm_anchor);
                                        this.invalidate(cx);
                                    }),
                                ),
                            )
                            .child(
                                btn("bm", "BarMarks".to_owned(), self.show_bar_marks)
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
                                btn("ev", "Events".to_owned(), self.show_events).on_mouse_down(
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
                                btn(
                                    "bubble-r",
                                    if self.large_bubbles {
                                        "Bubble: 14px"
                                    } else {
                                        "Bubble: 9px"
                                    }
                                    .to_owned(),
                                    self.large_bubbles,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.large_bubbles = !this.large_bubbles;
                                        let r = if this.large_bubbles { 14.0 } else { 9.0 };
                                        this.marks
                                            .borrow_mut()
                                            .try_set_timescale_bubble_radius(r)
                                            .expect("valid bubble radius");
                                        this.invalidate(cx);
                                    }),
                                ),
                            )
                            .child(
                                btn(
                                    "stem-w",
                                    if self.thick_stems {
                                        "Stem: 2.5px"
                                    } else {
                                        "Stem: 1.25px"
                                    }
                                    .to_owned(),
                                    self.thick_stems,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.thick_stems = !this.thick_stems;
                                        let w = if this.thick_stems { 2.5 } else { 1.25 };
                                        this.extremes
                                            .borrow_mut()
                                            .try_set_stem_width(w)
                                            .expect("valid stem width");
                                        this.invalidate(cx);
                                    }),
                                ),
                            )
                            .child(
                                btn(
                                    "pl-align",
                                    match self.price_line_align {
                                        PriceLineLabelAlign::Center => "LineLbl: Center",
                                        PriceLineLabelAlign::Right => "LineLbl: Right",
                                        _ => "LineLbl: Left",
                                    }
                                    .to_owned(),
                                    self.price_line_align != PriceLineLabelAlign::Left,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.price_line_align = match this.price_line_align {
                                            PriceLineLabelAlign::Center => {
                                                PriceLineLabelAlign::Right
                                            }
                                            PriceLineLabelAlign::Right => PriceLineLabelAlign::Left,
                                            _ => PriceLineLabelAlign::Center,
                                        };
                                        this.price_lines
                                            .borrow_mut()
                                            .try_update(
                                                this.ref_line_id,
                                                PriceLineSpec::new(this.ref_line_price)
                                                    .with_label("Reference")
                                                    .with_color(Color::from_rgb_hex(0x38bdf8))
                                                    .with_label_align(this.price_line_align),
                                            )
                                            .expect("valid price line update");
                                        this.invalidate(cx);
                                    }),
                                ),
                            )
                            .child(
                                btn("tt", "Tooltips".to_owned(), self.show_tooltips).on_mouse_down(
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
                            .child(
                                btn("ext", "Extremes".to_owned(), self.show_extremes)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.show_extremes = !this.show_extremes;
                                            this.extremes
                                                .borrow_mut()
                                                .set_visible(this.show_extremes);
                                            this.invalidate(cx);
                                        }),
                                    ),
                            )
                            .child(btn("hi", "Hi".to_owned(), self.show_high).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.show_high = !this.show_high;
                                    this.extremes.borrow_mut().set_show_high(this.show_high);
                                    this.invalidate(cx);
                                }),
                            ))
                            .child(btn("lo", "Lo".to_owned(), self.show_low).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.show_low = !this.show_low;
                                    this.extremes.borrow_mut().set_show_low(this.show_low);
                                    this.invalidate(cx);
                                }),
                            ))
                            .child(
                                btn("fills", "All Fills".to_owned(), self.show_fills)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.show_fills = !this.show_fills;
                                            this.band_fill
                                                .borrow_mut()
                                                .set_visible(this.show_fills);
                                            this.invalidate(cx);
                                        }),
                                    ),
                            )
                            .child(
                                btn("boll", "BOLL".to_owned(), self.show_boll_fill).on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.show_boll_fill = !this.show_boll_fill;
                                        let vis = this.show_boll_fill;
                                        let _ = this
                                            .band_fill
                                            .borrow_mut()
                                            .try_set_band_visible(this.boll_band_id, vis);
                                        let sids = this.boll_series_ids.clone();
                                        this.chart.update(cx, |chart, cx| {
                                            for sid in sids {
                                                let _ = chart.try_set_series_visible(sid, vis, cx);
                                            }
                                        });
                                        this.invalidate(cx);
                                    }),
                                ),
                            )
                            .child(
                                btn("kumo", "Kumo Cloud".to_owned(), self.show_kumo_fill)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.show_kumo_fill = !this.show_kumo_fill;
                                            let vis = this.show_kumo_fill;
                                            let _ = this
                                                .band_fill
                                                .borrow_mut()
                                                .try_set_band_visible(this.cloud_band_id, vis);
                                            let sids = this.kumo_series_ids.clone();
                                            this.chart.update(cx, |chart, cx| {
                                                for sid in sids {
                                                    let _ =
                                                        chart.try_set_series_visible(sid, vis, cx);
                                                }
                                            });
                                            this.invalidate(cx);
                                        }),
                                    ),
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
        let close = (open + drift + next_rand(rng) * 1.1).clamp(90.0, 126.0);
        let high = open.max(close) + (next_rand(rng).abs() * 0.7 + 0.15);
        let low = open.min(close) - (next_rand(rng).abs() * 0.7 + 0.15);
        out.push(
            Bar::new(
                START_TS_MS + i as i64 * BAR_STEP_MS,
                open,
                high,
                low,
                close,
                500.0 + next_rand(rng).abs() * 1_650.0,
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

        let bounds = Bounds::centered(None, size(px(1240.0), px(740.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart-overlays · annotations_and_bands".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| {
            cx.new(AnnotationsAndBandsView::new)
        })
        .detach_and_log_err(cx);
    });
}

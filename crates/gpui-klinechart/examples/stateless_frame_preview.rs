//! Stateless read-only 2×2 watchlist thumbnail grid rendered directly with
//! [`ChartFrame`] and [`paint_chart_frame`] (no interactive `Entity<KLineChart>`).
//!
//! Demonstrates four chart presentations side-by-side:
//! - Candlestick (`MainSeriesStyle::Candlestick`)
//! - Hollow Candles (`MainSeriesStyle::HollowCandlestick`)
//! - Area (`SeriesStyle::Area(style.area_style())`)
//! - Baseline (`SeriesStyle::Baseline(style.try_baseline_style(base))`)
//!
//! Run with:
//! `cargo run -p gpui-klinechart --example stateless_frame_preview`

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::core::{Bar, ChartModel, ValueScale, ValueScaleMode};
use gpui_klinechart::{
    ChartFrame, ChartRenderCache, ChartStyle, MainSeriesStyle, PaneAxis, PaneId, SeriesStyle,
    paint_chart_frame,
};

const BAR_STEP_MS: i64 = 300_000;
const START_TS_MS: i64 = 1_764_518_400_000; // 2025-11-30 16:00:00.000 UTC

#[derive(Clone, Copy)]
enum TileKind {
    Candlestick,
    HollowCandles,
    Area,
    Baseline,
}

impl TileKind {
    fn title(self) -> &'static str {
        match self {
            Self::Candlestick => "BTCUSDT · Candlestick",
            Self::HollowCandles => "ETHUSDT · Hollow Candles",
            Self::Area => "SOLUSDT · Area",
            Self::Baseline => "AVAXUSDT · Baseline",
        }
    }
}

type PreviewTile = (TileKind, Rc<RefCell<ChartModel>>, f64, Rc<ChartRenderCache>);

struct StatelessPreviewView {
    tiles: Vec<PreviewTile>,
    dark: bool,
    style_revision: u64,
}

impl StatelessPreviewView {
    fn new(_cx: &mut Context<Self>) -> Self {
        let seeds = [
            (TileKind::Candlestick, 0x1111_u64, 100.0),
            (TileKind::HollowCandles, 0x2222_u64, 2_400.0),
            (TileKind::Area, 0x3333_u64, 145.0),
            (TileKind::Baseline, 0x4444_u64, 38.0),
        ];
        let tiles = seeds
            .into_iter()
            .map(|(kind, seed, start_price)| {
                let mut rng = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
                let bars = build_bars(&mut rng, 96, start_price);
                let base_price = bars[0].close;
                let mut model = ChartModel::default();
                model
                    .store_mut()
                    .try_replace_all(&bars)
                    .expect("valid tile bars");
                (
                    kind,
                    Rc::new(RefCell::new(model)),
                    base_price,
                    Rc::new(ChartRenderCache::new()),
                )
            })
            .collect();

        Self {
            tiles,
            dark: true,
            style_revision: 0,
        }
    }

    fn toggle_theme(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        self.style_revision = self.style_revision.wrapping_add(1);
        cx.notify();
    }

    fn tile_element(
        kind: TileKind,
        model_rc: Rc<RefCell<ChartModel>>,
        base_price: f64,
        cache: Rc<ChartRenderCache>,
        dark: bool,
        style_revision: u64,
    ) -> impl IntoElement {
        let base_style = if dark {
            ChartStyle::dark()
        } else {
            ChartStyle::light()
        };
        let bg = rgba(base_style.background.to_rgba_u32());
        let border = rgba(base_style.border.to_rgba_u32());
        let text = rgba(base_style.text.to_rgba_u32());

        let mut style = base_style;
        style.show_vertical_grid = false;
        let main_style = match kind {
            TileKind::Candlestick => MainSeriesStyle::Candlestick,
            TileKind::HollowCandles => MainSeriesStyle::HollowCandlestick,
            TileKind::Area => MainSeriesStyle::Scalar(SeriesStyle::Area(style.area_style())),
            TileKind::Baseline => MainSeriesStyle::Scalar(SeriesStyle::Baseline(
                style
                    .try_baseline_style(base_price)
                    .expect("finite baseline"),
            )),
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .rounded(px(6.0))
            .border_1()
            .border_color(border)
            .bg(bg)
            .overflow_hidden()
            .child(
                div()
                    .px(px(10.0))
                    .py(px(5.0))
                    .border_b_1()
                    .border_color(border)
                    .text_size(px(12.0))
                    .text_color(text)
                    .child(kind.title()),
            )
            .child(
                div().flex_1().min_h_0().w_full().child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, cx| {
                            let mut model = model_rc.borrow().clone();
                            let len = model.view_len();
                            if len > 0 {
                                let w = (f32::from(bounds.size.width) as f64 - 64.0).max(40.0);
                                let spacing = (w / len as f64).max(1.0);
                                let _ = model.time_scale_mut().try_set_bar_spacing(spacing);
                                let _ = model.time_scale_mut().try_set_right_offset(1.0);
                            }
                            let (lo, hi) =
                                model.value_low_high_for_range(0..len).unwrap_or((0.0, 1.0));
                            let span = (hi - lo).max(1e-3);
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
                                    .with_main_series_style(main_style)
                                    .with_cache(&cache, style_revision)
                                    .with_conflation(true);
                            paint_chart_frame(frame, bounds, window, cx);
                        },
                    )
                    .size_full(),
                ),
            )
    }
}

impl Render for StatelessPreviewView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = if self.dark {
            ChartStyle::dark()
        } else {
            ChartStyle::light()
        };
        let bg = rgba(style.panel_background.to_rgba_u32());
        let border = rgba(style.border.to_rgba_u32());
        let text = rgba(style.text.to_rgba_u32());
        let muted = rgba(style.muted_text.to_rgba_u32());

        let (t0, m0, b0, c0) = self.tiles[0].clone();
        let (t1, m1, b1, c1) = self.tiles[1].clone();
        let (t2, m2, b2, c2) = self.tiles[2].clone();
        let (t3, m3, b3, c3) = self.tiles[3].clone();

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
                    .px(px(12.0))
                    .py(px(7.0))
                    .border_b_1()
                    .border_color(border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child("stateless_frame_preview")
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(muted)
                                    .child("2×2 watchlist grid via ChartFrame + paint_chart_frame"),
                            ),
                    )
                    .child(
                        div()
                            .id("toggle-theme")
                            .test_support()
                            .px(px(9.0))
                            .py(px(3.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(border)
                            .text_size(px(11.5))
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, cx.listener(Self::toggle_theme))
                            .child(if self.dark {
                                "Theme: Dark"
                            } else {
                                "Theme: Light"
                            }),
                    ),
            )
            .child(
                div()
                    .id("chart-host")
                    .test_support()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap(px(10.0))
                    .p(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .gap(px(10.0))
                            .child(Self::tile_element(
                                t0,
                                m0,
                                b0,
                                c0,
                                self.dark,
                                self.style_revision,
                            ))
                            .child(Self::tile_element(
                                t1,
                                m1,
                                b1,
                                c1,
                                self.dark,
                                self.style_revision,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .gap(px(10.0))
                            .child(Self::tile_element(
                                t2,
                                m2,
                                b2,
                                c2,
                                self.dark,
                                self.style_revision,
                            ))
                            .child(Self::tile_element(
                                t3,
                                m3,
                                b3,
                                c3,
                                self.dark,
                                self.style_revision,
                            )),
                    ),
            )
    }
}

fn build_bars(rng: &mut u64, count: usize, start_price: f64) -> Vec<Bar> {
    let mut price = start_price;
    let step = start_price * 0.012;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let open = price;
        let close = (open + next_rand(rng) * step).max(start_price * 0.5);
        let wick = step * 0.55;
        let high = open.max(close) + next_rand(rng).abs() * wick + wick * 0.1;
        let low = (open.min(close) - next_rand(rng).abs() * wick - wick * 0.1).max(0.01);
        out.push(
            Bar::new(
                START_TS_MS + i as i64 * BAR_STEP_MS,
                open,
                high,
                low,
                close,
                500.0 + next_rand(rng).abs() * 1_200.0,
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

        let bounds = Bounds::centered(None, size(px(1160.0), px(720.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart · stateless_frame_preview".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(StatelessPreviewView::new))
            .detach_and_log_err(cx);
    });
}

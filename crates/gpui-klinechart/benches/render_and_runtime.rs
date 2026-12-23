//! Criterion benchmarks for `gpui-klinechart` model projections and headless entity frames.
#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Pixels, Point, Render,
    Styled as _, TestAppContext, Window, div, point, px, size,
};
use gpui_klinechart::core::{Bar, ChartModel, TimeScale, ValueScale, ValueScaleMode, ValueSeries};
use gpui_klinechart::{
    HistogramStyleOverrides, KLineChart, LineStyleOverrides, PaneId, Primitive, PrimitiveHit,
    PrimitiveHitPass, PrimitivePaintContext, SeriesAppearance,
};

const START_TS: i64 = 1_764_518_400_000;
const STEP_MS: i64 = 300_000;

fn sample_bars(count: usize) -> Vec<Bar> {
    (0..count)
        .map(|i| {
            let c = 100.0 + (i as f64 * 0.03).sin() * 12.0 + i as f64 * 0.002;
            Bar::new(
                START_TS + i as i64 * STEP_MS,
                c,
                c + 0.8,
                c - 0.8,
                c,
                500.0 + (i % 97) as f64 * 10.0,
            )
            .expect("valid benchmark bar")
        })
        .collect()
}

fn make_line_series(bars: &[Bar], offset: f64) -> ValueSeries {
    let mut series = ValueSeries::new();
    let pts: Vec<(i64, Option<f64>)> = bars
        .iter()
        .map(|b| (b.timestamp, Some(b.close + offset)))
        .collect();
    series.try_replace_all(&pts).expect("valid line series");
    series
}

fn make_volume_series(bars: &[Bar]) -> ValueSeries {
    let mut series = ValueSeries::non_negative();
    let pts: Vec<(i64, Option<f64>)> = bars.iter().map(|b| (b.timestamp, Some(b.volume))).collect();
    series.try_replace_all(&pts).expect("valid volume series");
    series
}

struct DummyPrim {
    hit_testable: bool,
}

impl Primitive for DummyPrim {
    fn is_hit_testable(&self) -> bool {
        self.hit_testable
    }

    fn paint_plot(&self, _ctx: &PrimitivePaintContext<'_>, _window: &mut Window, _cx: &mut App) {}

    fn hit_test(
        &self,
        _point: Point<Pixels>,
        _pass: PrimitiveHitPass,
        _ctx: &PrimitivePaintContext<'_>,
    ) -> Option<PrimitiveHit> {
        None
    }
}

struct Host {
    chart: Entity<KLineChart>,
}

impl Render for Host {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.chart.clone())
    }
}

fn bench_chart_model_100k(c: &mut Criterion) {
    let bars = sample_bars(100_000);
    let mut model = ChartModel::new(TimeScale::new(0.05).expect("valid spacing"));
    model
        .store_mut()
        .try_replace_all(&bars)
        .expect("valid bars");

    let mut group = c.benchmark_group("chart_model_100k");

    group.bench_function("time_and_value_projection_visible", |b| {
        let mut scale = ValueScale::new(ValueScaleMode::Linear, 50.0, 350.0).expect("valid scale");
        let range = model
            .time_projection(40.0, 1_200.0)
            .expect("valid time projection")
            .visible_range();
        model
            .try_autoscale_value_scale_range(&mut scale, 0.08, range)
            .expect("valid autoscale");
        let closes = model.store().closes();

        b.iter(|| {
            let tp = model
                .time_projection(black_box(40.0), black_box(1_200.0))
                .expect("time projection");
            let vp = scale
                .projection(black_box(10.0), black_box(600.0))
                .expect("value projection");
            let visible = tp.visible_range();
            let mut sum = 0.0_f64;
            for idx in visible {
                if let (Some(x), Some(y)) = (tp.bar_center_x(idx), vp.value_to_y(closes[idx])) {
                    sum += x + y;
                }
            }
            black_box(sum)
        });
    });

    group.bench_function("autoscale_visible_range", |b| {
        let mut scale = ValueScale::new(ValueScaleMode::Linear, 50.0, 350.0).expect("valid scale");
        let visible = model
            .time_projection(40.0, 1_200.0)
            .expect("valid time projection")
            .visible_range();
        b.iter(|| {
            model
                .try_autoscale_value_scale_range(&mut scale, 0.08, black_box(visible.clone()))
                .expect("autoscale succeeds");
            black_box((scale.min(), scale.max()))
        });
    });

    // 500 half-open session ranges across 100k bars (100 bars on, 100 bars off).
    let ranges: Vec<(i64, i64)> = (0..500)
        .map(|i| {
            let s = START_TS + i * 200 * STEP_MS;
            (s, s + 100 * STEP_MS)
        })
        .collect();
    let mut filtered_model = model.clone();
    filtered_model
        .try_set_view_time_ranges(&ranges)
        .expect("valid view ranges");

    group.bench_function("view_filter_visit_500_ranges", |b| {
        let view_len = filtered_model.view_len();
        b.iter(|| {
            let mut acc = 0usize;
            filtered_model.for_each_source_index_in_view(0..black_box(view_len), |v, s| {
                acc = acc.wrapping_add(v ^ s);
            });
            black_box(acc)
        });
    });

    group.finish();
}

fn bench_kline_chart_entity_10k_3pane(c: &mut Criterion) {
    let bars = sample_bars(10_000);
    let mut cx = TestAppContext::single();
    let chart = cx.update(|cx| {
        let chart = cx.new(|_| KLineChart::new());
        chart.update(cx, |ch, cx| {
            ch.try_set_bars(&bars, 0.08, cx).expect("valid bars");
            ch.try_add_series(
                make_line_series(&bars, 1.5),
                PaneId::Main,
                SeriesAppearance::ThemeLine {
                    palette_slot: 0,
                    overrides: LineStyleOverrides::default(),
                },
                cx,
            )
            .expect("line 0");
            ch.try_add_series(
                make_line_series(&bars, -1.5),
                PaneId::Main,
                SeriesAppearance::ThemeLine {
                    palette_slot: 1,
                    overrides: LineStyleOverrides::default(),
                },
                cx,
            )
            .expect("line 1");
            ch.try_add_series(
                make_volume_series(&bars),
                PaneId::named("volume"),
                SeriesAppearance::ThemeHistogram {
                    use_candle_colors: true,
                    overrides: HistogramStyleOverrides::default(),
                },
                cx,
            )
            .expect("volume pane");
            ch.try_add_series(
                make_line_series(&bars, 0.0),
                PaneId::named("osc"),
                SeriesAppearance::ThemeLine {
                    palette_slot: 2,
                    overrides: LineStyleOverrides::default(),
                },
                cx,
            )
            .expect("osc pane");
            for _ in 0..3 {
                ch.try_add_primitive(
                    Box::new(DummyPrim {
                        hit_testable: false,
                    }),
                    cx,
                )
                .expect("non-hit prim");
            }
            ch.try_add_primitive(Box::new(DummyPrim { hit_testable: true }), cx)
                .expect("hit prim");
        });
        chart
    });

    let w_chart = chart.clone();
    let handle = cx.open_window(size(px(1_200.0), px(760.0)), move |_, _| Host {
        chart: w_chart,
    });
    let win: gpui_kit::AnyWindowHandle = handle.into();
    win.update(&mut cx, |_, window, cx| {
        window.render_frame(cx);

        let mut group = c.benchmark_group("kline_chart_10k_3pane");
        group.sample_size(30);

        let mut hover_step = 0usize;
        group.bench_function("hover_crosshair_frame", |b| {
            b.iter(|| {
                hover_step = hover_step.wrapping_add(1);
                let x = 100.0 + ((hover_step * 9) % 900) as f32;
                window.pointer_move(point(px(x), px(250.0)), None, cx);
                window.render_frame(cx);
            });
        });

        let mut toggle = false;
        let last_ts = bars.last().expect("non-empty bars").timestamp;
        let win_short_start = bars[8_000].timestamp;
        let win_long_start = bars[5_000].timestamp;
        group.bench_function("refit_visible_range_and_frame", |b| {
            b.iter(|| {
                toggle = !toggle;
                let from = if toggle {
                    win_short_start
                } else {
                    win_long_start
                };
                chart.update(cx, |ch, cx| {
                    ch.try_set_visible_time_range(from, last_ts, cx)
                        .expect("valid visible range");
                });
                window.render_frame(cx);
            });
        });

        group.bench_function("coord_queries_1k", |b| {
            let ch = chart.read(cx);
            b.iter(|| {
                let mut acc = 0.0_f64;
                for i in 0..1_000 {
                    let x = 100.0 + ((i * 7) % 900) as f64;
                    let y = 100.0 + ((i * 5) % 400) as f64;
                    if let Some(t) = ch.x_to_time(x) {
                        acc += ch.time_to_x(t).unwrap_or(0.0);
                    }
                    if let Some(v) = ch.y_to_value(&PaneId::Main, y) {
                        acc += ch.value_to_y(&PaneId::Main, v).unwrap_or(0.0);
                    }
                }
                black_box(acc)
            });
        });

        group.finish();
    })
    .expect("window benchmark update");
}

criterion_group!(
    benches,
    bench_chart_model_100k,
    bench_kline_chart_entity_10k_3pane
);
criterion_main!(benches);

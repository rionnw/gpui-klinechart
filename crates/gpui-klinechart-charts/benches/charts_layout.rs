//! Criterion benchmarks for `gpui-klinechart-charts` pure layout and analytics APIs.
#![allow(missing_docs)]

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use gpui_klinechart_charts::{
    DailyReturnCell, DepthLevel, DepthValueMode, EquityPoint, TreemapNode, TreemapRect,
    TreemapStyle, compute_depth_curve, compute_period_metrics, compute_treemap_layout,
    cumulative_returns_from_nav, excess_returns, monthly_returns_from_daily, sample_monotone_cubic,
    underwater_drawdown,
};

const BASE_TS: i64 = 1_609_459_200_000; // 2021-01-01T00:00:00Z
const DAY_MS: i64 = 86_400_000;

fn bench_treemap(c: &mut Criterion) {
    // 12 sector groups x 20 leaves = 240 leaves (252 total nodes).
    let groups: Vec<TreemapNode> = (0..12)
        .map(|g| {
            let children: Vec<TreemapNode> = (0..20)
                .map(|i| {
                    let weight = 5.0 + ((g * 31 + i * 17) % 100) as f64;
                    let change = (((g * 13 + i * 7) % 11) as f64 - 5.0) * 0.8;
                    TreemapNode::leaf(
                        format!("S{g}_{i}"),
                        format!("T{g:02}{i:02}"),
                        weight,
                        change,
                    )
                })
                .collect();
            TreemapNode::group(format!("SEC{g}"), format!("Sector {g}"), children)
        })
        .collect();
    let bounds = TreemapRect::new(0.0, 0.0, 1_280.0, 720.0);
    let style = TreemapStyle::dark();
    let precomputed = compute_treemap_layout(&groups, bounds, &style);

    let mut group = c.benchmark_group("treemap_252_nodes");
    group.bench_function("compute_treemap_layout", |b| {
        b.iter(|| {
            black_box(compute_treemap_layout(
                black_box(&groups),
                black_box(bounds),
                black_box(&style),
            ))
        });
    });
    group.bench_function("hit_test_1k", |b| {
        b.iter(|| {
            let mut hits = 0usize;
            for i in 0..1_000 {
                let x = ((i * 73) % 1_280) as f32;
                let y = ((i * 41) % 720) as f32;
                if precomputed.hit_test(x, y).is_some() {
                    hits += 1;
                }
            }
            black_box(hits)
        });
    });
    group.finish();
}

fn bench_equity(c: &mut Criterion) {
    let nav: Vec<EquityPoint> = (0..10_000)
        .map(|i| {
            let ts = BASE_TS + i as i64 * DAY_MS;
            let value = 100.0 * (1.0 + i as f64 * 0.00015 + (i as f64 * 0.025).sin() * 0.08);
            EquityPoint::new(ts, value)
        })
        .collect();
    let strategy = cumulative_returns_from_nav(&nav);
    let benchmark: Vec<EquityPoint> = strategy
        .iter()
        .enumerate()
        .map(|(i, p)| {
            EquityPoint::new(p.timestamp, p.value * 0.72 + (i as f64 * 0.01).cos() * 0.01)
        })
        .collect();

    let mut group = c.benchmark_group("equity_10k_points");
    group.bench_function("cumulative_returns_from_nav", |b| {
        b.iter(|| black_box(cumulative_returns_from_nav(black_box(&nav))));
    });
    group.bench_function("underwater_drawdown", |b| {
        b.iter(|| black_box(underwater_drawdown(black_box(&strategy), true)));
    });
    group.bench_function("excess_returns", |b| {
        b.iter(|| black_box(excess_returns(black_box(&strategy), black_box(&benchmark))));
    });
    group.bench_function("compute_period_metrics", |b| {
        b.iter(|| {
            black_box(compute_period_metrics(
                black_box(&strategy),
                Some(black_box(&benchmark)),
                black_box(1_000),
                black_box(8_500),
                true,
            ))
        });
    });
    group.finish();
}

fn bench_depth(c: &mut Criterion) {
    // 1,000 bid levels + 1,000 ask levels = 2,000 total levels.
    let bids: Vec<DepthLevel> = (0..1_000)
        .map(|i| {
            let price = 100.0 - (i as f64) * 0.01;
            let qty = 5.0 + ((i * 19) % 40) as f64 * 0.75;
            DepthLevel::new(price, qty)
        })
        .collect();
    let asks: Vec<DepthLevel> = (0..1_000)
        .map(|i| {
            let price = 100.02 + (i as f64) * 0.01;
            let qty = 5.0 + ((i * 23) % 40) as f64 * 0.75;
            DepthLevel::new(price, qty)
        })
        .collect();

    let mut group = c.benchmark_group("depth_2k_levels");
    group.bench_function("quantity", |b| {
        b.iter(|| {
            black_box(compute_depth_curve(
                black_box(&bids),
                black_box(&asks),
                DepthValueMode::Quantity,
            ))
        });
    });
    group.bench_function("notional", |b| {
        b.iter(|| {
            black_box(compute_depth_curve(
                black_box(&bids),
                black_box(&asks),
                DepthValueMode::Notional,
            ))
        });
    });
    group.finish();
}

fn bench_term_structure(c: &mut Criterion) {
    let curves: Vec<(Vec<f64>, Vec<f64>)> = (0..5)
        .map(|curve| {
            let xs: Vec<f64> = (0..32).map(|i| 0.25 + i as f64 * 0.75).collect();
            let ys: Vec<f64> = xs
                .iter()
                .map(|x| 3.2 + (x * 0.22 + curve as f64 * 0.3).sin() * 0.9 + curve as f64 * 0.15)
                .collect();
            (xs, ys)
        })
        .collect();

    c.bench_function("term_structure_monotone_cubic_5x32_sub16", |b| {
        b.iter(|| {
            let mut total_pts = 0usize;
            for (xs, ys) in black_box(&curves) {
                total_pts += sample_monotone_cubic(xs, ys, 16).len();
            }
            black_box(total_pts)
        });
    });
}

fn bench_heatmap(c: &mut Criterion) {
    let daily: Vec<DailyReturnCell> = (0..1_825)
        .map(|i| {
            let r = ((i * 29) % 100) as f64 * 0.0004 - 0.019;
            DailyReturnCell::new(BASE_TS + i as i64 * DAY_MS, r)
        })
        .collect();

    c.bench_function("heatmap_monthly_returns_from_5y_daily", |b| {
        b.iter(|| black_box(monthly_returns_from_daily(black_box(&daily), 0)));
    });
}

criterion_group!(
    benches,
    bench_treemap,
    bench_equity,
    bench_depth,
    bench_term_structure,
    bench_heatmap
);
criterion_main!(benches);

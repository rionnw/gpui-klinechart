# gpui-klinechart

[![crates.io](https://img.shields.io/crates/v/gpui-klinechart.svg)](https://crates.io/crates/gpui-klinechart)
[![docs.rs](https://img.shields.io/docsrs/gpui-klinechart)](https://docs.rs/gpui-klinechart)
[![CI](https://github.com/rionnw/gpui-klinechart/actions/workflows/ci.yml/badge.svg)](https://github.com/rionnw/gpui-klinechart/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/rionnw/gpui-klinechart/blob/main/LICENSE)
[![MSRV: 1.88+ (core/indicators); stable (GPUI)](https://img.shields.io/badge/MSRV-1.88%2B%20core%2Findicators%20%7C%20stable%20GPUI-orange.svg)](#development--verification)

A standalone, embeddable **cross-platform GPUI K-line chart component library**
for Rust desktop applications. It is independent of any trading terminal,
broker integration, storage, or runtime.

> Early development (`0.2.0`): public APIs are not stable before `1.0.0`.

## GPUI & `gpui-kit` Compatibility

All UI crates depend on `gpui-kit = { version = "~1.0", default-features = false, features = ["gpui-pre"] }`,
which resolves directly to crates.io `gpui 0.3.0` (`gpui_platform 0.3.0`,
`gpui-base 1.0.0`) with **zero `gpui-component` dependency**. Existing native
`gpui = "0.3"` applications can embed `Entity<KLineChart>` directly inside any
GPUI view without adopting `gpui-kit` UI components.

All styling is injected explicitly via `ChartStyle` / `ChartStyleOverrides`;
the library never reads host or global theme state.

## Crates & Cargo Feature Flags

| Crate | Links | Purpose | Required deps | Cargo features |
| --- | --- | --- | --- | --- |
| `gpui-klinechart-core` | [crates.io](https://crates.io/crates/gpui-klinechart-core) · [docs.rs](https://docs.rs/gpui-klinechart-core) | Framework-agnostic K-line engine: columnar `BarStore`, scalar `ValueSeries`, time/value scales & projections, view-time filtering | `thiserror` | `serde` |
| `gpui-klinechart` | [crates.io](https://crates.io/crates/gpui-klinechart) · [docs.rs](https://docs.rs/gpui-klinechart) | GPUI component (`KLineChart`), multi-pane renderer, crosshair/magnet, `Primitive` extension slot, `ChartStyle`, `prelude` | `gpui-klinechart-core`, `gpui-kit` (no `component`), `thiserror` | `serde` (enables `gpui-klinechart-core/serde`) |
| `gpui-klinechart-indicators` | [crates.io](https://crates.io/crates/gpui-klinechart-indicators) · [docs.rs](https://docs.rs/gpui-klinechart-indicators) | Pure `Send` incremental indicators (`Sma`, `Ema`, `Rsi`, `Atr`, `Boll`, `Volume`, `Macd`, `Kdj`, `Vwap`, `SuperTrend`, `Ichimoku`, `Cci`, `Obv`, `Donchian`, `StochRsi`, `Adx`, `ParabolicSar`, `KeltnerChannel`, `WilliamsR`), `DerivedIndicator`, and `IndicatorManager` | `gpui-klinechart-core`, `thiserror` (zero GPUI) | `chart` (`IndicatorOverlayController`, enables `gpui-klinechart` + `gpui-kit`) |
| `gpui-klinechart-overlays` | [crates.io](https://crates.io/crates/gpui-klinechart-overlays) · [docs.rs](https://docs.rs/gpui-klinechart-overlays) | Official `Primitive` overlays built solely on `gpui-klinechart`'s public API | `gpui-klinechart`, `gpui-kit`, `thiserror` | `serde` (enables `gpui-klinechart/serde`); default-on overlay features: `background`, `watermark`, `legend`, `price-line`, `marks`, `shapes`, `trading`, `extremes`, `band-fill`, `volume-profile`, `crosshair-action` |

## Quick Start (5 minutes)

Add the chart crate and `gpui-kit` (engine only, no `component` feature) to
`Cargo.toml`:

```toml
[dependencies]
gpui-klinechart = "0.2"
gpui-kit = { version = "~1.0", default-features = false, features = ["gpui-pre"] }
```

Create a `KLineChart` entity, load Unix-millisecond `Bar`s, apply explicit
styling, and render it inside any GPUI view:

```rust
use gpui_kit::{
    App, AppContext, Bounds, Context, Entity, IntoElement, ParentElement, Render, Styled, TaskExt,
    TitlebarOptions, Window, WindowBounds, WindowOptions, div, px, size,
};
use gpui_klinechart::prelude::*;

struct ChartView {
    chart: Entity<KLineChart>,
}

impl ChartView {
    fn new(cx: &mut Context<Self>) -> Self {
        let bars = [
            Bar::new(1_767_225_600_000, 100.0, 104.0, 99.0, 103.0, 1_200.0)
                .expect("valid bar"),
            Bar::new(1_767_225_660_000, 103.0, 106.0, 102.0, 105.0, 1_500.0)
                .expect("valid bar"),
        ];

        let chart = cx.new(|_| KLineChart::new());
        chart.update(cx, |chart, cx| {
            chart
                .try_set_style(ChartStyle::dark(), cx)
                .expect("valid style");
            chart
                .try_set_bars(&bars, 0.07, cx)
                .expect("valid sorted bars");
        });

        Self { chart }
    }
}

impl Render for ChartView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.chart.clone())
    }
}

fn main() {
    gpui_kit::application().run(|cx: &mut App| {
        gpui_kit::init(cx);
        cx.activate(true);
        let bounds = Bounds::centered(None, size(px(1080.0), px(680.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |_window, cx| cx.new(ChartView::new))
            .detach_and_log_err(cx);
    });
}
```

## Examples

### `gpui-klinechart-core` (zero UI)

```bash
cargo run -p gpui-klinechart-core --example core_model_and_scales       # BarStore, ValueSeries, scales, projections, view filtering
```

### `gpui-klinechart` (kernel component)

```bash
cargo run -p gpui-klinechart --example single_kline                      # Minimal K-lines, series overlays, incremental updates
cargo run -p gpui-klinechart --example series_and_subpanes               # ValueSeries, main presentation modes, pinned subpanes
cargo run -p gpui-klinechart --example scales_and_chart_style            # Scales, base/invert/padding, chrome, formatters, CrosshairMode, options
cargo run -p gpui-klinechart --example scalar_main_and_point_colors      # Scalar main series, BarColorOverride, point colors, Step line
cargo run -p gpui-klinechart --example custom_primitive                  # Custom interactive Primitive with autoscale, axis tag, and hit-test
cargo run -p gpui-klinechart --example stateless_frame_preview           # Read-only 2×2 grid via ChartFrame + paint_chart_frame
```

### `gpui-klinechart-indicators`

```bash
cargo run -p gpui-klinechart-indicators --no-default-features --example headless_indicators         # Zero-UI thread with all 19 indicators + DerivedIndicator + custom Indicator
cargo run -p gpui-klinechart-indicators --features chart --example chart_indicators_gallery         # Interactive toggle gallery for all 19 built-in indicators + DerivedIndicator
```

### `gpui-klinechart-overlays`

```bash
cargo run -p gpui-klinechart-overlays --example full_kline               # Full 4-crate showcase with indicators and core overlays
cargo run -p gpui-klinechart-overlays --example pane_legend              # Multi-pane LegendPrimitive, crosshair tracking, pane reordering
cargo run -p gpui-klinechart-overlays --example multi_chart_sync         # Linked 5m/15m/1h charts via EventEmitter<ChartEvent> (crosshair, viewport, theme)
cargo run -p gpui-klinechart-overlays --example history_pagination       # Lazy left-edge try_prepend_bars and session time-range filtering
cargo run -p gpui-klinechart-overlays --example drawing_tools            # All 13 ShapeKind variants, ShapesInteractionHelper, Undo/Redo, Magnet, Stay Drawing, Esc/Delete
cargo run -p gpui-klinechart-overlays --example trading_orders           # TradingPrimitive + TradingInteractionHelper + PriceLinePrimitive + CrosshairActionPrimitive
cargo run -p gpui-klinechart-overlays --example annotations_and_bands    # BackgroundBands, Watermark, Marks, Extremes, and BandFill clouds
cargo run -p gpui-klinechart-overlays --example volume_profile           # VPVR (VisibleRange/Range/Sessions, Left/Right, POC tag, Log/invert)
cargo run -p gpui-klinechart-overlays --example subsecond_ticks          # 500ms/100ms live tick stream, HH:MM:SS.mmm axis, ms countdown
```

## Performance

Measured in `--release` on Apple M4 Pro (`Darwin arm64`, `rustc 1.100.1 (2026-11-25)`):

- `linear value projection: 1.27 ns/op (786.1 M ops/s)`
- `time projection bar_center_x: 0.63 ns/op (1580.0 M ops/s)`
- `indicator_tail_and_rebuild_hot_path_performance (14 indicators): 10k rebuild=2.72ms, 5k tail updates=2.18ms`
- `10k bars 3-pane hover render: 0.497 ms/frame; hit_test: 0.20 us/call`

Reproduce locally:

```bash
cargo test --release -p gpui-klinechart-core --lib value_projection_hot_path_performance -- --ignored --nocapture
cargo test --release -p gpui-klinechart-core --lib time_projection_hot_path_performance -- --ignored --nocapture
cargo test --release -p gpui-klinechart-indicators --lib indicator_tail_and_rebuild_hot_path_performance -- --ignored --nocapture
cargo test --release -p gpui-klinechart --lib entity_multi_pane_10k_bars_hover_and_hit_test_performance -- --ignored --nocapture
```

## Development & Verification

`gpui-klinechart-core` and `gpui-klinechart-indicators` declare
`rust-version = "1.88"` as the Rust 2024 `let`-chains language floor.
`gpui-klinechart` and `gpui-klinechart-overlays` omit `rust-version` because
upstream `gpui 0.3.0` tracks current stable Rust. CI currently validates on
`stable` (`rustc 1.100.1` locally). The commands below mirror
`.github/workflows/ci.yml`:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --all-features
cargo test -p gpui-klinechart-indicators --no-default-features
cargo check -p gpui-klinechart-indicators --no-default-features --example headless_indicators
RUSTDOCFLAGS="-D warnings" cargo doc -p gpui-klinechart-indicators --no-default-features --no-deps
cargo test -p gpui-klinechart-overlays --no-default-features
for feat in background watermark legend price-line marks shapes trading extremes band-fill volume-profile crosshair-action serde; do
  cargo check -p gpui-klinechart-overlays --no-default-features --features "$feat"
done
cargo test --workspace --doc --all-features
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features
python3 scripts/check-boundaries.py
```

## License

Apache-2.0 — see [`LICENSE`](https://github.com/rionnw/gpui-klinechart/blob/main/LICENSE).

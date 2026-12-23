# gpui-klinechart

[![crates.io](https://img.shields.io/crates/v/gpui-klinechart.svg)](https://crates.io/crates/gpui-klinechart)
[![docs.rs](https://img.shields.io/docsrs/gpui-klinechart)](https://docs.rs/gpui-klinechart)
[![CI](https://github.com/rionnw/gpui-klinechart/actions/workflows/ci.yml/badge.svg)](https://github.com/rionnw/gpui-klinechart/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](https://github.com/rionnw/gpui-klinechart/blob/main/LICENSE)
[![MSRV: 1.88+ (core/indicators); stable (GPUI)](https://img.shields.io/badge/MSRV-1.88%2B%20core%2Findicators%20%7C%20stable%20GPUI-orange.svg)](#development--verification)

A standalone, embeddable **cross-platform GPUI K-line & financial chart library**
for Rust desktop applications. Zero coupling to any trading terminal, broker
integration, storage layer, or `gpui-component`.

<p align="center">
  <img src="https://raw.githubusercontent.com/rionnw/gpui-klinechart/main/assets/readme/hero-showcase.gif" alt="gpui-klinechart live showcase — multi-pane K-line chart, crosshair legend, zoom, Red-Up/Green-Down TrendPalette, and light/dark themes" width="960" />
</p>

- **GPU-native & fast**: `1.27 ns/op` linear projection, `0.497 ms/frame` 10k-bar 3-pane hover render (`--release`), and high-density LOD conflation.
- **5-crate modular architecture**: zero-UI engine (`core`) and indicators (`indicators`), clean chart kernel (`gpui-klinechart`), feature-gated `Primitive` overlays (`overlays`), and standalone companion charts (`charts`).
- **19 incremental indicators**: `O(1)` tail updates with `generation`/`revision` tracking, `DerivedIndicator` smoothing, and `IndicatorOverlayController`.
- **11 official overlays**: interactive drawing tools (`20 ShapeKind`s / `26 DrawingTool`s + screen-space `Shift`, `Shift+Click` measure, multi-select, Z-order, Undo/Redo, `Cmd/Ctrl` magnet + indicator snapping), draggable orders/positions, VPVR, legends, clouds, marks, and crosshair `+` action.
- **Unified `TrendPalette`**: one-line switching between international green-up/red-down, Asian red-up/green-down, and custom palettes across candles, histograms, baselines, trading cards, VPVR, option payoffs, allocation, return distributions, and all 9 companion charts.
- **Standalone companion charts (`gpui-klinechart-charts`)**: 9 feature-gated financial charts outside `KLineChart` — watchlist `sparkline`, squarified `treemap`, `equity` curve + underwater drawdown, order-book `depth`, monthly/daily `heatmap`, `term-structure` / yield curve / IV smile, `payoff` (multi-leg option payoff & Greeks), `allocation` (donut & long/short exposure bar), and `distribution` (histogram + Normal/KDE + VaR/CVaR) — built on a shared `DivergingColorScale` and two-tier (pure math + `Entity<*Chart>`) architecture.
- **TradingView-grade drawing & kernel interaction (0.4.0)**: 20 `ShapeKind` variants and 26 `DrawingTool` modes with screen-space `Shift` constraints, `Shift+Click` quick measure ruler, `Cmd/Ctrl` magnet + indicator snapping, multi-select / marquee / `Alt+Drag` clone / `Cmd/Ctrl+D` duplicate / arrow-key nudge / transactional Z-order Undo, hover halos & semantic cursors, mirrored dual-axis, public `ChartRenderCache`, granular `HandleScrollOptions` / `HandleScaleOptions`, trackpad dominant-axis lock, drag deadzone, and Criterion benchmark suites.

> Early development (`0.3.0`): public APIs are not stable before `1.0.0`.

## Visual Showcase

### Interactive Workflows

<table>
  <tr>
    <td align="center" width="50%">
      <img src="https://raw.githubusercontent.com/rionnw/gpui-klinechart/main/assets/readme/drawing-tools.gif" alt="Interactive drawing tools with axis tags, live axis tinting, magnet snap, and undo/redo" width="100%" /><br />
      <strong>Drawing Tools (20 ShapeKinds · 26 Tool Modes)</strong><br />
      Screen-space Shift constraints, Shift+Click measure, multi-select, Z-order, Cmd/Ctrl magnet, Undo/Redo.<br />
      <code>cargo run -p gpui-klinechart-overlays --example drawing_tools</code>
    </td>
    <td align="center" width="50%">
      <img src="https://raw.githubusercontent.com/rionnw/gpui-klinechart/main/assets/readme/trading-orders.gif" alt="Interactive trading orders, outlined cards, crosshair plus button, and Escape drag restore" width="100%" /><br />
      <strong>Trading Orders &amp; Crosshair Action</strong><br />
      Draggable Limit/Stop orders, <code>Esc</code> restore, Solid/Outlined cards, <code>+</code> pin button.<br />
      <code>cargo run -p gpui-klinechart-overlays --example trading_orders</code>
    </td>
  </tr>
</table>

### Multi-Chart, Profiles, Companion Charts & Annotations

<table>
  <tr>
    <td align="center" width="50%">
      <img src="https://raw.githubusercontent.com/rionnw/gpui-klinechart/main/assets/readme/multi-chart-sync.png" alt="Synchronized 5m, 15m, and 1h charts with linked crosshair and legend" width="100%" /><br />
      <strong>Linked Multi-Timeframe Sync (5m / 15m / 1h)</strong><br />
      <code>EventEmitter&lt;ChartEvent&gt;</code> crosshair, viewport, and theme sync.<br />
      <code>cargo run -p gpui-klinechart-overlays --example multi_chart_sync</code>
    </td>
    <td align="center" width="50%">
      <img src="https://raw.githubusercontent.com/rionnw/gpui-klinechart/main/assets/readme/volume-profile.png" alt="Volume Profile VPVR with Value Area lines and POC price pill" width="100%" /><br />
      <strong>Volume Profile (VPVR)</strong><br />
      Visible range / fixed range / sessions, Value Area, POC line &amp; axis tag.<br />
      <code>cargo run -p gpui-klinechart-overlays --example volume_profile</code>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="https://raw.githubusercontent.com/rionnw/gpui-klinechart/main/assets/readme/watchlist-sparklines.png" alt="Watchlist sparklines with transparent alpha-0 gradient fills across zebra and highlighted rows" width="100%" /><br />
      <strong>Watchlist Sparklines (<code>gpui-klinechart-charts</code>)</strong><br />
      Alpha-0 transparent gradient blending, Red-Up <code>TrendPalette</code>, <code>NaN</code> gaps, intraday slots.<br />
      <code>cargo run -p gpui-klinechart-charts --example watchlist_sparklines</code>
    </td>
    <td align="center" width="50%">
      <img src="https://raw.githubusercontent.com/rionnw/gpui-klinechart/main/assets/readme/annotations-and-bands.png" alt="Ichimoku Kumo cloud, Bollinger fills, slanted extremes, background bands, marks, and watermark" width="100%" /><br />
      <strong>Bands, Clouds, Marks &amp; Slanted Extremes</strong><br />
      Ichimoku Kumo + BOLL fills, background bands, watermark, event marks.<br />
      <code>cargo run -p gpui-klinechart-overlays --example annotations_and_bands</code>
    </td>
  </tr>
</table>

### Companion Financial Charts (`gpui-klinechart-charts`)

<table>
  <tr>
    <td align="center" width="50%">
      <img src="https://raw.githubusercontent.com/rionnw/gpui-klinechart/main/assets/readme/market-treemap.png" alt="Squarified market-cap treemap heatmap with sector headers and diverging trend palette" width="100%" /><br />
      <strong>Market Treemap (<code>treemap</code>)</strong><br />
      Squarified layout, 4-level LOD labels, sector headers, click-to-drill-down.<br />
      <code>cargo run -p gpui-klinechart-charts --example market_treemap</code>
    </td>
    <td align="center" width="50%">
      <img src="https://raw.githubusercontent.com/rionnw/gpui-klinechart/main/assets/readme/equity-curve.png" alt="Equity curve comparing strategy vs benchmark and excess alpha with linked underwater drawdown" width="100%" /><br />
      <strong>Equity Curve &amp; Drawdown (<code>equity</code>)</strong><br />
      Zero-baseline split fill, benchmark &amp; alpha, max-DD band, drag-to-measure.<br />
      <code>cargo run -p gpui-klinechart-charts --example equity_curve</code>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="https://raw.githubusercontent.com/rionnw/gpui-klinechart/main/assets/readme/orderbook-depth.png" alt="Order-book market depth chart with stepped bid/ask curves, liquidity walls, and spread pill" width="100%" /><br />
      <strong>Order-Book Depth (<code>depth</code>)</strong><br />
      Qty/Notional stepped bid-ask curves, spread pill, mirror hover comparison.<br />
      <code>cargo run -p gpui-klinechart-charts --example orderbook_depth</code>
    </td>
    <td align="center" width="50%">
      <img src="https://raw.githubusercontent.com/rionnw/gpui-klinechart/main/assets/readme/returns-heatmap.png" alt="Monthly returns heatmap with compounded YTD column and diverging color bar" width="100%" /><br />
      <strong>Returns Heatmap (<code>heatmap</code>)</strong><br />
      Monthly grid with compounded YTD &amp; daily calendar modes, shared <code>DivergingColorScale</code>.<br />
      <code>cargo run -p gpui-klinechart-charts --example returns_heatmap</code>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="https://raw.githubusercontent.com/rionnw/gpui-klinechart/main/assets/readme/term-structure.png" alt="US Treasury yield curve snapshots with monotone cubic interpolation and crossing-split spread fill" width="100%" /><br />
      <strong>Term Structure / Yield Curve / IV Smile (<code>term-structure</code>)</strong><br />
      Fritsch–Carlson monotone cubic spline, spread fill, proportional/categorical X.<br />
      <code>cargo run -p gpui-klinechart-charts --example term_structure</code>
    </td>
    <td align="center" width="50%">
      <img src="https://raw.githubusercontent.com/rionnw/gpui-klinechart/main/assets/readme/watchlist-sparklines.png" alt="Watchlist sparklines with transparent alpha-0 gradient fills across zebra and highlighted rows" width="100%" /><br />
      <strong>Watchlist Sparklines (<code>sparkline</code>)</strong><br />
      Alpha-0 transparent gradient blending, LTTB/MinMax downsampling, intraday slots.<br />
      <code>cargo run -p gpui-klinechart-charts --example watchlist_sparklines</code>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="https://raw.githubusercontent.com/rionnw/gpui-klinechart/main/assets/readme/option-payoff.png" alt="Option payoff diagram with iron condor / bull call spread presets, zero-baseline split fills, BSM curve, custom curve, expected-move bands, and Greeks" width="100%" /><br />
      <strong>Option Payoff &amp; Greeks (<code>payoff</code>)</strong><br />
      Custom legs, strategy presets, zero-dep BSM + custom curves, breakevens, ±σ bands, hover Greeks.<br />
      <code>cargo run -p gpui-klinechart-charts --example option_payoff</code>
    </td>
    <td align="center" width="50%">
      <img src="https://raw.githubusercontent.com/rionnw/gpui-klinechart/main/assets/readme/portfolio-allocation.png" alt="Portfolio allocation donut chart with center KPI summary, legend, and long/short exposure bar mode" width="100%" /><br />
      <strong>Portfolio Allocation (<code>allocation</code>)</strong><br />
      Smooth donut with hover explode &amp; right/bottom legend, plus diverging Long/Short ExposureBar mode.<br />
      <code>cargo run -p gpui-klinechart-charts --example portfolio_allocation</code>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="https://raw.githubusercontent.com/rionnw/gpui-klinechart/main/assets/readme/return-distribution.png" alt="Return distribution histogram with positive/negative/tail colors, Normal PDF, Gaussian KDE, and VaR/CVaR markers" width="100%" /><br />
      <strong>Return Distribution &amp; VaR/CVaR (<code>distribution</code>)</strong><br />
      Freedman–Diaconis bins, Normal PDF + Silverman KDE, historical VaR/CVaR, skew/kurtosis header.<br />
      <code>cargo run -p gpui-klinechart-charts --example return_distribution</code>
    </td>
    <td align="center" width="50%">
      <img src="https://raw.githubusercontent.com/rionnw/gpui-klinechart/main/assets/readme/intraday-timesharing.png" alt="Intraday time-sharing chart with mirrored dual-axis price and change %" width="100%" /><br />
      <strong>Intraday Time-Sharing (Mirrored Dual-Axis)</strong><br />
      Native Left % / Right Price sync, VWAP, Volume, Prev Close line, Dual/Single axis toggle.<br />
      <code>cargo run -p gpui-klinechart-overlays --example intraday_timesharing</code>
    </td>
  </tr>
</table>

Reproduce all README media locally (uses `GPUI_KIT_DRIVER=stdin` + `ffmpeg`):

```bash
python3 scripts/capture-readme-media.py
```

## GPUI & `gpui-kit` Compatibility

All UI crates depend on `gpui-kit = { version = "~1.0", default-features = false, features = ["gpui-pre"] }`,
which resolves directly to crates.io `gpui 0.3.0` (`gpui_platform 0.3.0`,
`gpui-base 1.0.0`) with **zero `gpui-component` dependency**. Existing native
`gpui = "0.3"` applications can embed `Entity<KLineChart>` directly inside any
GPUI view without adopting `gpui-kit` UI components.

All styling is injected explicitly via `ChartStyle` / `ChartStyleOverrides` /
`TrendPalette`; the library never reads host or global theme state.

## Crates & Cargo Feature Flags

| Crate | Links | Purpose | Required deps | Cargo features |
| --- | --- | --- | --- | --- |
| `gpui-klinechart-core` | [crates.io](https://crates.io/crates/gpui-klinechart-core) · [docs.rs](https://docs.rs/gpui-klinechart-core) | Framework-agnostic K-line engine: columnar `BarStore`, scalar `ValueSeries`, time/value scales & projections, view-time filtering | `thiserror` | `serde` |
| `gpui-klinechart` | [crates.io](https://crates.io/crates/gpui-klinechart) · [docs.rs](https://docs.rs/gpui-klinechart) | GPUI component (`KLineChart`), multi-pane renderer, crosshair/magnet, `Primitive` extension slot, `ChartStyle`, `TrendPalette`, `prelude` | `gpui-klinechart-core`, `gpui-kit` (no `component`), `thiserror` | `serde` (enables `gpui-klinechart-core/serde`) |
| `gpui-klinechart-indicators` | [crates.io](https://crates.io/crates/gpui-klinechart-indicators) · [docs.rs](https://docs.rs/gpui-klinechart-indicators) | Pure `Send` incremental indicators (`Sma`, `Ema`, `Rsi`, `Atr`, `Boll`, `Volume`, `Macd`, `Kdj`, `Vwap`, `SuperTrend`, `Ichimoku`, `Cci`, `Obv`, `Donchian`, `StochRsi`, `Adx`, `ParabolicSar`, `KeltnerChannel`, `WilliamsR`), `DerivedIndicator`, and `IndicatorManager` | `gpui-klinechart-core`, `thiserror` (zero GPUI) | `chart` (`IndicatorOverlayController`, enables `gpui-klinechart` + `gpui-kit`) |
| `gpui-klinechart-overlays` | [crates.io](https://crates.io/crates/gpui-klinechart-overlays) · [docs.rs](https://docs.rs/gpui-klinechart-overlays) | Official `Primitive` overlays built solely on `gpui-klinechart`'s public API | `gpui-klinechart`, `gpui-kit`, `thiserror` | `serde` (enables `gpui-klinechart/serde`); default-on overlay features: `background`, `watermark`, `legend`, `price-line`, `marks`, `shapes`, `trading`, `extremes`, `band-fill`, `volume-profile`, `crosshair-action` |
| `gpui-klinechart-charts` | [crates.io](https://crates.io/crates/gpui-klinechart-charts) · [docs.rs](https://docs.rs/gpui-klinechart-charts) | Standalone companion financial charts outside `KLineChart` (9 charts + shared `DivergingColorScale`) | `gpui-klinechart`, `gpui-kit`, `thiserror` | `serde` (enables `gpui-klinechart/serde`); default-on chart features: `sparkline`, `treemap`, `equity`, `depth`, `heatmap`, `term-structure`, `payoff`, `allocation`, `distribution` |

## Quick Start (5 minutes)

Add the chart crate and `gpui-kit` (engine only, no `component` feature) to
`Cargo.toml`:

```toml
[dependencies]
gpui-klinechart = "0.3"
gpui-klinechart-charts = "0.3" # optional: standalone watchlist sparklines
gpui-kit = { version = "~1.0", default-features = false, features = ["gpui-pre"] }
```

Create a `KLineChart` entity, load Unix-millisecond `Bar`s, apply explicit
styling (with optional Asian red-up/green-down `TrendPalette`), and render it
inside any GPUI view:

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

        // Switch globally between green_up_dark() and red_up_dark() (or custom colors)
        let style = ChartStyle::dark().with_trend_palette(TrendPalette::green_up_dark());

        let chart = cx.new(|_| KLineChart::new());
        chart.update(cx, |chart, cx| {
            chart.try_set_style(style, cx).expect("valid style");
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

Share the same `TrendPalette` with a stateless watchlist sparkline (zero `Entity`, transparent alpha-0 gradient fill):

```rust
use std::sync::Arc;
use gpui_kit::{div, px, ParentElement, Styled};
use gpui_klinechart::TrendPalette;
use gpui_klinechart_charts::{SparklineStyle, sparkline};

let palette = TrendPalette::red_up_dark();
let prices: Arc<[f64]> = Arc::from([12.18, 12.60, 12.42, 13.00]);
let cell = div().w(px(108.0)).h(px(36.0)).child(sparkline(
    prices,
    SparklineStyle::area_for_change(0.82, palette),
));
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
cargo run -p gpui-klinechart-overlays --example full_kline               # Full showcase with indicators, core overlays, and TrendPalette toggle
cargo run -p gpui-klinechart-overlays --example pane_legend              # Multi-pane LegendPrimitive, crosshair tracking, pane reordering
cargo run -p gpui-klinechart-overlays --example multi_chart_sync         # Linked 5m/15m/1h charts via EventEmitter<ChartEvent> (crosshair, viewport, theme)
cargo run -p gpui-klinechart-overlays --example history_pagination       # Lazy left-edge try_prepend_bars and session time-range filtering
cargo run -p gpui-klinechart-overlays --example drawing_tools            # All 13 ShapeKind variants, ShapesInteractionHelper, Undo/Redo, Magnet, Stay Drawing, Esc/Delete
cargo run -p gpui-klinechart-overlays --example trading_orders           # TradingPrimitive + TradingInteractionHelper + PriceLinePrimitive + CrosshairActionPrimitive
cargo run -p gpui-klinechart-overlays --example annotations_and_bands    # BackgroundBands, Watermark, Marks, Extremes, and BandFill clouds
cargo run -p gpui-klinechart-overlays --example volume_profile           # VPVR (VisibleRange/Range/Sessions, Left/Right, POC tag, Log/invert)
cargo run -p gpui-klinechart-overlays --example subsecond_ticks          # 500ms/100ms live tick stream, HH:MM:SS.mmm axis, ms countdown
cargo run -p gpui-klinechart-overlays --example bar_replay               # Pure host-side bar replay (Play/Pause, Step +1/+5, 1x/2x/4x, Reset, TrendPalette)
cargo run -p gpui-klinechart-overlays --example intraday_timesharing     # Intraday 1m area time-sharing with VWAP, Volume, Prev Close line, and Price/Chg % toggle
```

### `gpui-klinechart-charts` (standalone companion charts)

```bash
cargo run -p gpui-klinechart-charts --example watchlist_sparklines       # Broker-style watchlist table with transparent sparklines, LTTB/MinMax, NaN gaps, intraday slots
cargo run -p gpui-klinechart-charts --example market_treemap             # Squarified market-cap heatmap with 4-level LOD labels, sector drill-down, TrendPalette
cargo run -p gpui-klinechart-charts --example equity_curve               # Strategy vs benchmark vs excess return, underwater drawdown, drag-to-measure
cargo run -p gpui-klinechart-charts --example orderbook_depth            # Stepped L2 bid/ask depth chart, Qty/Notional toggle, spread pill, mirror hover
cargo run -p gpui-klinechart-charts --example returns_heatmap            # Monthly compounded returns grid (+ YTD) and GitHub-style daily calendar heatmap
cargo run -p gpui-klinechart-charts --example term_structure             # Yield curve, futures term structure, and options IV smile (monotone cubic + spread fill)
cargo run -p gpui-klinechart-charts --example option_payoff              # Multi-leg option payoff diagram, presets, zero-dep BSM + custom curves, ±σ bands, Greeks
cargo run -p gpui-klinechart-charts --example portfolio_allocation       # Donut allocation with center KPI + diverging Long/Short ExposureBar mode
cargo run -p gpui-klinechart-charts --example return_distribution        # Return histogram with Normal PDF, Silverman KDE, historical VaR/CVaR & skew/kurtosis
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
`gpui-klinechart`, `gpui-klinechart-overlays`, and `gpui-klinechart-charts`
omit `rust-version` because upstream `gpui 0.3.0` tracks current stable Rust.
CI currently validates on `stable` (`rustc 1.100.1` locally). The commands
below mirror `.github/workflows/ci.yml`:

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
cargo test -p gpui-klinechart-charts --no-default-features
for feat in sparkline treemap equity depth heatmap term-structure payoff allocation distribution serde; do
  cargo check -p gpui-klinechart-charts --no-default-features --features "$feat"
done
cargo test --workspace --doc --all-features
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features
python3 scripts/check-boundaries.py
python3 scripts/verify-examples.py --suite all
```

## License

Apache-2.0 — see [`LICENSE`](https://github.com/rionnw/gpui-klinechart/blob/main/LICENSE).

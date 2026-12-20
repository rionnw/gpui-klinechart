# Changelog

All notable changes to `gpui-klinechart` will be documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and
this project adheres to Semantic Versioning (public APIs are not stable before
`1.0.0`).

## [0.1.0] - 2026-12-20

### Added

- **4-crate workspace architecture** with enforced dependency and internal
  layer boundaries (`scripts/check-boundaries.py`):
  - `gpui-klinechart-core`: columnar SoA `BarStore` (`revision`/`generation`
    counters and atomic `try_*` mutations), Unix-millisecond timestamps (`i64`),
    scalar `ValueSeries`, `ValueScale` / `TimeScale` projections (`Linear`,
    `Logarithmic`, `Percentage`, `IndexedTo100`), `TimeTickWeight` /
    `civil_time_parts`, and `ChartModel` view-time filtering.
  - `gpui-klinechart`: multi-pane `KLineChart` kernel component (no
    `gpui-component` dependency; uses `gpui-kit ~1.0` with
    `features = ["gpui-pre"]`), 6 base series renderers, high-density LOD
    conflation, crosshair & magnet snapping, `Primitive` extension slot,
    stateless `ChartFrame` / `paint_chart_frame`, and explicit `ChartStyle` /
    `ChartStyleOverrides` theming.
  - `gpui-klinechart-indicators`: 14 pure `Send` incremental indicators (`Sma`,
    `Ema`, `Rsi`, `Atr`, `Boll`, `Volume`, `Macd`, `Kdj`, `Vwap`, `SuperTrend`,
    `Ichimoku`, `Cci`, `Obv`, `Donchian`), `IndicatorManager`, and optional
    `chart`-gated `IndicatorOverlayController`.
  - `gpui-klinechart-overlays`: 10 feature-gated official `Primitive` overlays
    (`background`, `watermark`, `legend`, `price-line`, `marks`, `shapes` with
    10 `ShapeKind` variants / `DrawingTool` / `ShapesInteractionHelper`,
    `trading`, `extremes`, `band-fill`, and `volume-profile`).
- `Arc`-shared `Send + Sync` `TimeFormatter` and `ValueFormatter` callbacks so
  `ChartStyle` and `ChartStyleOverrides` implement `Clone + Send + Sync`.
- `gpui_klinechart::prelude` for common imports.
- Chainable `with_*` builder methods on `ChartOptions`, `ChartStyleOverrides`,
  `LineStyleOverrides`, `HistogramStyleOverrides`, `PriceLineSpec`,
  `ShapeStyle`, `ShapeEntity`, and `VolumeProfileStyle`.
- Optional default-off `serde` feature across `gpui-klinechart-core`,
  `gpui-klinechart`, and `gpui-klinechart-overlays` (validating OHLCV invariants
  on `Bar` deserialization and skipping formatter closures).
- 18 focused examples spanning all 4 crates, plus overlay integration tests
  under `crates/gpui-klinechart-overlays/tests/`.
- Release readiness: `rust-version = "1.88"` language floor on zero-UI crates
  (`gpui-klinechart-core`, `gpui-klinechart-indicators`; omitted on GPUI crates
  because `gpui 0.3.0` tracks current stable Rust; CI validated on `stable` /
  `rustc 1.100.1`), `missing_docs` lint, `[package.metadata.docs.rs]` with
  `cfg_attr(docsrs, feature(doc_cfg))`, compiling doctests, and expanded CI
  feature-matrix/docs checks.

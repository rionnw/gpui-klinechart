# gpui-klinechart

A standalone, embeddable **cross-platform GPUI K-line chart component library**
for Rust desktop applications. It is independent of any trading terminal,
broker integration, storage, or runtime.

> Early development (`0.2.0`): public APIs are not stable before `1.0.0`.

## Crates

- `gpui-klinechart-core`: framework-agnostic K-line engine — columnar bar
  storage, scalar `ValueSeries`, time/value projections, and view-time filtering.
  Only `thiserror` as a dependency; zero GPUI or UI framework imports.
- `gpui-klinechart`: cross-platform GPUI component, renderer, interaction,
  multi-pane `ValueSeries`, extensible `Primitive` overlays, and public
  `ChartStyle` / `ChartStyleOverrides` styling. Styling is injected explicitly
  by the host; no dependency on UI component libraries or host theme globals.
  Only `gpui-klinechart-core`, `gpui-kit` (without the `component` feature),
  and `thiserror` are allowed as normal dependencies.
- `gpui-klinechart-indicators`: pure `Send` incremental technical indicators
  (`Sma`, `Ema`, `Rsi`, `Atr`, `Boll`, `Volume`, `Macd`, `Kdj`, `Vwap`,
  `SuperTrend`, `Ichimoku`, `Cci`, `Obv`, `Donchian`) and `IndicatorManager`
  with zero UI dependencies by default, plus an optional `chart` feature
  providing `IndicatorOverlayController` for syncing indicators onto `KLineChart`.
- `gpui-klinechart-overlays`: official `Primitive` overlays (`BackgroundBandsPrimitive`,
  `WatermarkPrimitive`, `LegendPrimitive`, `PriceLinePrimitive`, `MarksPrimitive`,
  `ExtremesPrimitive`, `BandFillPrimitive`, `VolumeProfilePrimitive`, plus
  interactive drawing shapes with `FibExtension` / `DrawingTool` /
  `ShapesInteractionHelper` and trading lines), gated by granular Cargo
  features and built solely on `gpui-klinechart`'s public extension API.

## Examples

```bash
cargo run -p gpui-klinechart --example single_kline
cargo run -p gpui-klinechart --example series_and_subpanes
cargo run -p gpui-klinechart --example scales_and_custom_primitive
cargo run -p gpui-klinechart-indicators --no-default-features --example headless_indicators
cargo run -p gpui-klinechart-overlays --example full_kline
cargo run -p gpui-klinechart-overlays --example pane_legend
cargo run -p gpui-klinechart-overlays --example multi_chart_sync
cargo run -p gpui-klinechart-overlays --example history_pagination
cargo run -p gpui-klinechart-overlays --example overlays_playground
cargo run -p gpui-klinechart-overlays --example pro_features_showcase
cargo run -p gpui-klinechart-overlays --example subsecond_ticks
```

## Development

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --all-features
cargo test -p gpui-klinechart-indicators --no-default-features
cargo test --workspace --doc --all-features
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features
python3 scripts/check-boundaries.py
```

## License

Apache-2.0 — see [`LICENSE`](LICENSE).

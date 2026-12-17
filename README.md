# gpui-klinechart

A standalone, embeddable **cross-platform GPUI K-line chart component library**
for Rust desktop applications. It is independent of any trading terminal,
broker integration, storage, or runtime.

> Early development (`0.1.0-alpha.1`): public APIs are not stable before `1.0.0`.

## Crates

- `gpui-klinechart-core`: framework-agnostic K-line engine — bar storage,
  series, scales, studies, annotations, primitives, and style-agnostic tokens.
  Zero normal/build dependencies and no GPUI or UI framework imports.
- `gpui-klinechart`: cross-platform GPUI component, renderer, interaction, and
  public `ChartStyle` / `ChartStyleOverrides` styling. Styling is injected
  explicitly by the host; no dependency on UI component libraries or host theme
  globals. Only `gpui-klinechart-core` and `gpui-kit` (without the `component`
  feature) are allowed as normal dependencies.

## Development

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets --all-features
python3 scripts/check-boundaries.py
```

## License

Apache-2.0 — see [`LICENSE`](LICENSE).

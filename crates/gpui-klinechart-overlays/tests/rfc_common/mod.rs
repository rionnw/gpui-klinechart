//! Shared fixtures for split overlays RFC integration tests.

#[cfg(any(feature = "shapes", feature = "trading", feature = "crosshair-action"))]
pub(super) fn sample_bars() -> Vec<gpui_klinechart::core::Bar> {
    (0..60)
        .map(|i| {
            let base = 100.0 + i as f64 * 0.4;
            gpui_klinechart::core::Bar::new(
                1_700_000_000_000 + i * 60_000,
                base,
                base + 2.0,
                base - 2.0,
                base + 0.5,
                1_000.0 + i as f64 * 25.0,
            )
            .unwrap()
        })
        .collect()
}

#[cfg(any(feature = "shapes", feature = "trading", feature = "crosshair-action"))]
pub(super) struct Host {
    pub(super) chart: gpui_kit::Entity<gpui_klinechart::KLineChart>,
}

#[cfg(any(feature = "shapes", feature = "trading", feature = "crosshair-action"))]
impl gpui_kit::Render for Host {
    fn render(
        &mut self,
        _window: &mut gpui_kit::Window,
        _cx: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::test::TestSupportExt as _;
        use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _, div};
        div()
            .id("overlays-rfc-host")
            .test_support()
            .size_full()
            .child(self.chart.clone())
    }
}

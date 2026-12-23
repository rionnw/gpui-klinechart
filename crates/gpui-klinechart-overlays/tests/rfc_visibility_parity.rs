//! Integration tests verifying visibility parity across all 11 overlay primitives.

mod rfc_common;

#[cfg(all(
    feature = "background",
    feature = "watermark",
    feature = "legend",
    feature = "price-line",
    feature = "marks",
    feature = "shapes",
    feature = "trading",
    feature = "extremes",
    feature = "band-fill",
    feature = "volume-profile",
    feature = "crosshair-action"
))]
mod visibility_parity_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
    use gpui_kit::{AppContext as _, TestAppContext, point, px, size};
    use gpui_klinechart::core::ChartModel;
    use gpui_klinechart::{ChartStyle, Color, KLineChart, PaneId, Primitive, SeriesId};
    use gpui_klinechart_overlays::{
        BackgroundBand, BackgroundBandsPrimitive, BandFillPrimitive, BandFillSpec, BarMark,
        CrosshairActionPrimitive, ExtremesPrimitive, LegendPrimitive, MarkPosition, MarkShape,
        MarksPrimitive, OrderLine, PriceLinePrimitive, PriceLineSpec, ShapeEntity, ShapeKind,
        ShapesPrimitive, TimescaleMark, TradeSide, TradingPrimitive, VolumeProfilePrimitive,
        WatermarkLine, WatermarkPrimitive,
    };

    use super::rfc_common::{Host, sample_bars};

    #[gpui_kit::test]
    fn all_eleven_overlays_support_is_visible_and_set_visible_parity(cx: &mut TestAppContext) {
        let bars = sample_bars();
        let mut model = ChartModel::default();
        model.store_mut().try_replace_all(&bars).unwrap();
        let style = ChartStyle::dark();

        let bg = Rc::new(RefCell::new(BackgroundBandsPrimitive::new()));
        bg.borrow_mut()
            .try_set_bands(&[BackgroundBand::new(
                bars[5].timestamp,
                bars[15].timestamp,
                Color::rgba(80, 120, 200, 32),
            )])
            .unwrap();

        let wm = Rc::new(RefCell::new(WatermarkPrimitive::new()));
        wm.borrow_mut()
            .try_set_lines(vec![WatermarkLine::new("TEST", 28.0)])
            .unwrap();

        let legend = Rc::new(RefCell::new(
            LegendPrimitive::try_new(PaneId::Main).unwrap(),
        ));

        let pl = Rc::new(RefCell::new(
            PriceLinePrimitive::try_new(PaneId::Main).unwrap(),
        ));
        pl.borrow_mut()
            .try_add(
                PriceLineSpec::new(110.0)
                    .with_label("Level")
                    .with_include_in_autoscale(true),
            )
            .unwrap();

        let marks = Rc::new(RefCell::new(MarksPrimitive::try_new(PaneId::Main).unwrap()));
        marks
            .borrow_mut()
            .try_set_bar_marks(vec![BarMark {
                id: "b1".to_owned(),
                timestamp: bars[10].timestamp,
                position: MarkPosition::AboveBar,
                shape: MarkShape::Circle,
                color: None,
                size: 8.0,
                text: Some("A".to_owned()),
                tooltip: None,
            }])
            .unwrap();
        marks
            .borrow_mut()
            .try_set_timescale_marks(vec![TimescaleMark {
                id: "t1".to_owned(),
                timestamp: bars[12].timestamp,
                label: "E".to_owned(),
                color: None,
                tooltip: None,
                priority: 1,
            }])
            .unwrap();

        let shapes = Rc::new(RefCell::new(
            ShapesPrimitive::try_new(PaneId::Main).unwrap(),
        ));
        shapes.borrow_mut().set_show_axis_labels(true);
        shapes
            .borrow_mut()
            .try_add(
                ShapeEntity::new(ShapeKind::HorizontalLine { price: 112.0 })
                    .with_include_in_autoscale(true),
            )
            .unwrap();

        let trading = Rc::new(RefCell::new(TradingPrimitive::new()));
        trading.borrow_mut().set_include_in_autoscale(true);
        trading
            .borrow_mut()
            .try_upsert_order(
                OrderLine::new("o1", TradeSide::Buy, 108.0)
                    .with_label("LMT")
                    .with_quantity_text("1"),
            )
            .unwrap();

        let extremes = Rc::new(RefCell::new(ExtremesPrimitive::new()));

        let band_fill = Rc::new(RefCell::new(
            BandFillPrimitive::try_new(PaneId::Main).unwrap(),
        ));
        let dummy_a = SeriesId::from_raw(1_u64);
        let dummy_b = SeriesId::from_raw(2_u64);
        band_fill
            .borrow_mut()
            .add(BandFillSpec::new(dummy_a, dummy_b));

        let vp = Rc::new(RefCell::new(VolumeProfilePrimitive::new()));
        let mut vp_style = vp.borrow().style().clone();
        vp_style.show_poc_axis_tag = true;
        vp.borrow_mut().try_set_style(vp_style).unwrap();

        let xhair_action = Rc::new(RefCell::new(CrosshairActionPrimitive::new()));

        // All 11 default to visible == true.
        assert!(bg.borrow().is_visible());
        assert!(wm.borrow().is_visible());
        assert!(legend.borrow().is_visible());
        assert!(pl.borrow().is_visible());
        assert!(marks.borrow().is_visible());
        assert!(shapes.borrow().is_visible());
        assert!(trading.borrow().is_visible());
        assert!(extremes.borrow().is_visible());
        assert!(band_fill.borrow().is_visible());
        assert!(vp.borrow().is_visible());
        assert!(xhair_action.borrow().is_visible());

        // Autoscale contributions are non-empty when visible.
        assert!(pl.borrow().autoscale_info(&model, 0..30).is_some());
        assert_ne!(
            pl.borrow().autoscale_margins(&model, 0..30, &style, false),
            (0.0, 0.0)
        );
        assert_ne!(
            marks
                .borrow()
                .autoscale_margins(&model, 0..30, &style, false),
            (0.0, 0.0)
        );
        assert!(shapes.borrow().autoscale_info(&model, 0..30).is_some());
        assert_ne!(
            shapes
                .borrow()
                .autoscale_margins(&model, 0..30, &style, false),
            (0.0, 0.0)
        );
        assert!(trading.borrow().autoscale_info(&model, 0..30).is_some());
        assert_ne!(
            trading
                .borrow()
                .autoscale_margins(&model, 0..30, &style, false),
            (0.0, 0.0)
        );
        assert_ne!(
            extremes
                .borrow()
                .autoscale_margins(&model, 0..30, &style, false),
            (0.0, 0.0)
        );

        // Hide all 11 primitives.
        bg.borrow_mut().set_visible(false);
        wm.borrow_mut().set_visible(false);
        legend.borrow_mut().set_visible(false);
        pl.borrow_mut().set_visible(false);
        marks.borrow_mut().set_visible(false);
        shapes.borrow_mut().set_visible(false);
        trading.borrow_mut().set_visible(false);
        extremes.borrow_mut().set_visible(false);
        band_fill.borrow_mut().set_visible(false);
        vp.borrow_mut().set_visible(false);
        xhair_action.borrow_mut().set_visible(false);

        assert!(!bg.borrow().is_visible());
        assert!(!wm.borrow().is_visible());
        assert!(!legend.borrow().is_visible());
        assert!(!pl.borrow().is_visible());
        assert!(!marks.borrow().is_visible());
        assert!(!shapes.borrow().is_visible());
        assert!(!trading.borrow().is_visible());
        assert!(!extremes.borrow().is_visible());
        assert!(!band_fill.borrow().is_visible());
        assert!(!vp.borrow().is_visible());
        assert!(!xhair_action.borrow().is_visible());

        // Hidden primitives contribute nothing to autoscale.
        assert_eq!(pl.borrow().autoscale_info(&model, 0..30), None);
        assert_eq!(
            pl.borrow().autoscale_margins(&model, 0..30, &style, false),
            (0.0, 0.0)
        );
        assert_eq!(
            marks
                .borrow()
                .autoscale_margins(&model, 0..30, &style, false),
            (0.0, 0.0)
        );
        assert_eq!(shapes.borrow().autoscale_info(&model, 0..30), None);
        assert_eq!(
            shapes
                .borrow()
                .autoscale_margins(&model, 0..30, &style, false),
            (0.0, 0.0)
        );
        assert_eq!(trading.borrow().autoscale_info(&model, 0..30), None);
        assert_eq!(
            trading
                .borrow()
                .autoscale_margins(&model, 0..30, &style, false),
            (0.0, 0.0)
        );
        assert_eq!(
            extremes
                .borrow()
                .autoscale_margins(&model, 0..30, &style, false),
            (0.0, 0.0)
        );

        let saw_hit = Rc::new(RefCell::new(false));
        let saw_hit_cb = saw_hit.clone();
        let chart = cx.update(|cx| {
            let chart = cx.new(|_| KLineChart::new());
            chart.update(cx, |chart, cx| {
                chart.try_set_bars(&bars, 0.08, cx).unwrap();
                for p in [
                    Box::new(bg.clone()) as Box<dyn Primitive>,
                    Box::new(wm.clone()),
                    Box::new(legend.clone()),
                    Box::new(pl.clone()),
                    Box::new(marks.clone()),
                    Box::new(shapes.clone()),
                    Box::new(trading.clone()),
                    Box::new(extremes.clone()),
                    Box::new(band_fill.clone()),
                    Box::new(vp.clone()),
                    Box::new(xhair_action.clone()),
                ] {
                    chart.try_add_primitive(p, cx).unwrap();
                }
                chart.set_on_pointer_event(Some(Rc::new(move |ev| {
                    if ev.hit.is_some() {
                        *saw_hit_cb.borrow_mut() = true;
                    }
                    gpui_klinechart::PointerAction::Propagate
                })));
            });
            chart
        });

        let w_chart = chart.clone();
        let window = cx.open_window(size(px(900.0), px(540.0)), move |_, _| Host {
            chart: w_chart,
        });
        let win: gpui_kit::AnyWindowHandle = window.into();

        // While all 11 are hidden, sweeping across plot & right axis produces zero hits.
        win.update(cx, |_, window, cx| {
            window.render_frame(cx);
            for y in (40..500).step_by(20) {
                window.pointer_move(point(px(300.0), px(y as f32)), None, cx);
                window.pointer_move(point(px(860.0), px(y as f32)), None, cx);
            }
            window.render_frame(cx);
        })
        .unwrap();
        assert!(!*saw_hit.borrow(), "hidden primitives must emit zero hits");

        // Restore all 11 -> autoscale and hit-testing return cleanly.
        bg.borrow_mut().set_visible(true);
        wm.borrow_mut().set_visible(true);
        legend.borrow_mut().set_visible(true);
        pl.borrow_mut().set_visible(true);
        marks.borrow_mut().set_visible(true);
        shapes.borrow_mut().set_visible(true);
        trading.borrow_mut().set_visible(true);
        extremes.borrow_mut().set_visible(true);
        band_fill.borrow_mut().set_visible(true);
        vp.borrow_mut().set_visible(true);
        xhair_action.borrow_mut().set_visible(true);

        assert!(pl.borrow().autoscale_info(&model, 0..30).is_some());
        assert!(shapes.borrow().autoscale_info(&model, 0..30).is_some());
        assert!(trading.borrow().autoscale_info(&model, 0..30).is_some());

        win.update(cx, |_, window, cx| {
            window.render_frame(cx);
            let y_order = chart.read(cx).value_to_y(&PaneId::Main, 108.0).unwrap() as f32;
            window.pointer_move(point(px(300.0), px(y_order)), None, cx);
        })
        .unwrap();
        assert!(*saw_hit.borrow(), "visible primitives must be hit-testable");
    }
}

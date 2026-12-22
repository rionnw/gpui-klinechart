//! Quantitative strategy returns heatmap showcase featuring [`ReturnsHeatmapChart`],
//! [`ReturnsHeatmapData`], [`HeatmapStyle`], and [`monthly_returns_from_daily`]
//! over a 5-year daily return series (2022–2026).
//!
//! Run with:
//! `cargo run -p gpui-klinechart-charts --example returns_heatmap`

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::test::TestSupportExt as _;
use gpui_kit::*;
use gpui_klinechart::core::civil_time_parts;
use gpui_klinechart::{Color, TrendPalette};
use gpui_klinechart_charts::heatmap::{
    DailyReturnCell, HeatmapStyle, MonthlyReturnCell, ReturnsHeatmapChart, ReturnsHeatmapData,
    monthly_returns_from_daily,
};

const MS_PER_DAY: i64 = 86_400_000;

struct ReturnsHeatmapView {
    chart: Entity<ReturnsHeatmapChart>,
    daily: Vec<DailyReturnCell>,
    monthly: Vec<MonthlyReturnCell>,
    daily_mode: bool,
    show_ytd: bool,
    red_up: bool,
    dark: bool,
    summary_text: String,
    last_clicked: Rc<RefCell<Option<String>>>,
}

impl ReturnsHeatmapView {
    fn new(cx: &mut Context<Self>) -> Self {
        let daily = build_strategy_daily_returns();
        let monthly = monthly_returns_from_daily(&daily, 0);
        let summary_text = build_summary_text(&daily, &monthly);
        let last_clicked = Rc::new(RefCell::new(None));
        let click_slot = last_clicked.clone();

        let style = make_style(true, false, true, false);
        let data = ReturnsHeatmapData::Monthly {
            cells: monthly.clone(),
        };
        let chart = cx.new(|cx| {
            let mut chart = ReturnsHeatmapChart::new(data, style, cx);
            chart.on_click(move |hit| {
                let kind = if hit.is_summary { " (summary)" } else { "" };
                *click_slot.borrow_mut() = Some(format!(
                    "Pinned {}{kind}: {:+.2}%",
                    hit.label,
                    hit.value * 100.0
                ));
            });
            chart
        });
        cx.observe(&chart, |_, _, cx| cx.notify()).detach();

        Self {
            chart,
            daily,
            monthly,
            daily_mode: false,
            show_ytd: true,
            red_up: false,
            dark: true,
            summary_text,
            last_clicked,
        }
    }

    fn apply_style(&self, cx: &mut Context<Self>) {
        let style = make_style(self.dark, self.red_up, self.show_ytd, self.daily_mode);
        let _ = self
            .chart
            .update(cx, |chart, cx| chart.try_set_style(style, cx));
    }

    fn toggle_mode(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.daily_mode = !self.daily_mode;
        let data = if self.daily_mode {
            ReturnsHeatmapData::DailyCalendar {
                cells: self.daily.clone(),
            }
        } else {
            ReturnsHeatmapData::Monthly {
                cells: self.monthly.clone(),
            }
        };
        let style = make_style(self.dark, self.red_up, self.show_ytd, self.daily_mode);
        self.chart.update(cx, |chart, cx| {
            chart.set_data(data, cx);
            let _ = chart.try_set_style(style, cx);
        });
        *self.last_clicked.borrow_mut() = None;
        cx.notify();
    }

    fn toggle_ytd(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.daily_mode {
            return;
        }
        self.show_ytd = !self.show_ytd;
        self.apply_style(cx);
        cx.notify();
    }

    fn toggle_trend(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.red_up = !self.red_up;
        self.apply_style(cx);
        cx.notify();
    }

    fn toggle_theme(&mut self, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.dark = !self.dark;
        self.apply_style(cx);
        cx.notify();
    }
}

fn make_style(dark: bool, red_up: bool, show_ytd: bool, daily_mode: bool) -> HeatmapStyle {
    let palette = match (dark, red_up) {
        (true, false) => TrendPalette::green_up_dark(),
        (true, true) => TrendPalette::red_up_dark(),
        (false, false) => TrendPalette::green_up_light(),
        (false, true) => TrendPalette::red_up_light(),
    };
    let domain_limit = if daily_mode { 0.025 } else { 0.08 };
    let base = if dark {
        HeatmapStyle::dark()
    } else {
        HeatmapStyle::light()
    };
    base.with_trend_palette(palette)
        .with_color_domain(-domain_limit, 0.0, domain_limit)
        .with_show_ytd(show_ytd)
        .with_cell_gap(if daily_mode { 3.0 } else { 4.0 })
        .with_cell_corner_radius(if daily_mode { 2.5 } else { 4.0 })
}

fn c(color: Color) -> Hsla {
    rgba(color.to_rgba_u32()).into()
}

fn toolbar_button(
    id: &'static str,
    label: &'static str,
    border: Hsla,
    bg: Hsla,
    text: Hsla,
    disabled: bool,
    handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let btn = div()
        .id(id)
        .test_support()
        .px(px(10.0))
        .py(px(4.0))
        .rounded(px(5.0))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_size(px(12.0))
        .text_color(text)
        .child(label);
    if disabled {
        btn.opacity(0.45).cursor_default()
    } else {
        btn.cursor_pointer()
            .on_mouse_down(MouseButton::Left, handler)
    }
}

impl Render for ReturnsHeatmapView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (window_bg, header_bg, border, text, muted, btn_bg) = if self.dark {
            (
                c(Color::from_rgb_hex(0x0d1117)),
                c(Color::from_rgb_hex(0x131922)),
                c(Color::from_rgb_hex(0x232d3b)),
                c(Color::from_rgb_hex(0xe6edf3)),
                c(Color::from_rgb_hex(0x8b98ab)),
                c(Color::from_rgb_hex(0x18202c)),
            )
        } else {
            (
                c(Color::from_rgb_hex(0xf6f8fa)),
                c(Color::from_rgb_hex(0xffffff)),
                c(Color::from_rgb_hex(0xd8dee4)),
                c(Color::from_rgb_hex(0x1f2328)),
                c(Color::from_rgb_hex(0x656d76)),
                c(Color::from_rgb_hex(0xf6f8fa)),
            )
        };

        let mode_label = if self.daily_mode {
            "Monthly Grid"
        } else {
            "Daily Calendar"
        };
        let ytd_label = if self.daily_mode {
            "YTD (Monthly only)"
        } else if self.show_ytd {
            "YTD: On"
        } else {
            "YTD: Off"
        };
        let trend_label = if self.red_up { "Red Up" } else { "Green Up" };
        let theme_label = if self.dark { "Light" } else { "Dark" };

        let status_left = {
            let chart_ref = self.chart.read(cx);
            match chart_ref.hovered_cell() {
                Some(hit) => {
                    let sub = hit
                        .sub_label
                        .as_deref()
                        .map_or_else(String::new, |s| format!(" · {s}"));
                    let tag = if hit.is_summary { " [YTD]" } else { "" };
                    format!("{}{sub}{tag}  ·  {:+.2}%", hit.label, hit.value * 100.0)
                }
                None => self.last_clicked.borrow().clone().unwrap_or_else(|| {
                    if self.daily_mode {
                        "Hover any trading day for return details · Latest 53 weeks shown"
                            .to_owned()
                    } else {
                        "Hover any month or YTD cell for details · Click to pin".to_owned()
                    }
                }),
            }
        };

        let subtitle = if self.daily_mode {
            "5-year quant strategy report (2022–2026) · Daily calendar (scale ±2.5%)"
        } else {
            "5-year quant strategy report (2022–2026) · Compounded from daily returns (scale ±8.0%)"
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(window_bg)
            .text_color(text)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(16.0))
                    .h(px(54.0))
                    .border_b_1()
                    .border_color(border)
                    .bg(header_bg)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(1.0))
                            .child(
                                div()
                                    .text_size(px(14.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Alpha Momentum Strategy · Returns Heatmap"),
                            )
                            .child(div().text_size(px(11.0)).text_color(muted).child(subtitle)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(toolbar_button(
                                "toggle-mode",
                                mode_label,
                                border,
                                btn_bg,
                                text,
                                false,
                                cx.listener(Self::toggle_mode),
                            ))
                            .child(toolbar_button(
                                "toggle-ytd",
                                ytd_label,
                                border,
                                btn_bg,
                                text,
                                self.daily_mode,
                                cx.listener(Self::toggle_ytd),
                            ))
                            .child(toolbar_button(
                                "toggle-trend",
                                trend_label,
                                border,
                                btn_bg,
                                text,
                                false,
                                cx.listener(Self::toggle_trend),
                            ))
                            .child(toolbar_button(
                                "toggle-theme",
                                theme_label,
                                border,
                                btn_bg,
                                text,
                                false,
                                cx.listener(Self::toggle_theme),
                            )),
                    ),
            )
            .child(
                div()
                    .id("heatmap-chart-host")
                    .test_support()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .p(px(12.0))
                    .child(self.chart.clone()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(16.0))
                    .h(px(34.0))
                    .bg(header_bg)
                    .border_t_1()
                    .border_color(border)
                    .text_size(px(11.0))
                    .text_color(muted)
                    .child(status_left)
                    .child(self.summary_text.clone()),
            )
    }
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = i64::from(month);
    let mp = m + if m > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn build_strategy_daily_returns() -> Vec<DailyReturnCell> {
    let start_day = days_from_civil(2022, 1, 3);
    // Partial final year (2026 through Oct 30) so Nov/Dec show missing cells in monthly mode.
    let end_day = days_from_civil(2026, 10, 30);

    let mut state: u64 = 0x517c_c1b7_2722_0a95;
    let mut next_unit = || -> f64 {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((state >> 40) as f64) / ((1_u64 << 24) as f64) - 0.5
    };

    let mut out = Vec::new();
    for day in start_day..=end_day {
        let dow = (day + 3).rem_euclid(7);
        if dow >= 5 {
            continue; // Skip weekends.
        }
        let ts = day * MS_PER_DAY + 16 * 3_600_000;
        let (year, month, _, _, _, _, _) = civil_time_parts(ts, 0);
        // Regime drift & volatility by calendar year for a realistic quant tearsheet.
        let (drift, vol) = match (year, month) {
            (2022, 1..=6) => (-0.0009, 0.021),
            (2022, _) => (0.0001, 0.017),
            (2023, _) => (0.0010, 0.013),
            (2024, 4) | (2024, 8) => (-0.0012, 0.016),
            (2024, _) => (0.0014, 0.012),
            (2025, 3) | (2025, 9) => (-0.0010, 0.018),
            (2025, _) => (0.0008, 0.014),
            (2026, 2) => (-0.0011, 0.015),
            _ => (0.0011, 0.013),
        };
        let seasonal = ((day as f64) * 0.09).sin() * vol * 0.35;
        let noise = (next_unit() + next_unit()) * vol;
        let daily_ret = (drift + seasonal + noise).clamp(-0.045, 0.045);
        out.push(DailyReturnCell::new(ts, daily_ret));
    }
    out
}

fn build_summary_text(daily: &[DailyReturnCell], monthly: &[MonthlyReturnCell]) -> String {
    let total_growth = daily.iter().fold(1.0_f64, |acc, c| acc * (1.0 + c.value));
    let cum_ret = (total_growth - 1.0) * 100.0;
    let pos_days = daily.iter().filter(|c| c.value > 0.0).count();
    let win_rate = if daily.is_empty() {
        0.0
    } else {
        (pos_days as f64 / daily.len() as f64) * 100.0
    };
    format!(
        "5Y Cum: {cum_ret:+.1}%  ·  {} months  ·  {} days  ·  Win rate: {win_rate:.1}%",
        monthly.len(),
        daily.len()
    )
}

fn main() {
    gpui_kit::application().run(|cx: &mut App| {
        gpui_kit::init(cx);
        cx.activate(true);

        let bounds = Bounds::centered(None, size(px(1180.0), px(600.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("gpui-klinechart-charts · returns_heatmap".into()),
                ..Default::default()
            }),
            ..Default::default()
        };

        gpui_kit::open_window(options, cx, |_window, cx| cx.new(ReturnsHeatmapView::new))
            .detach_and_log_err(cx);
    });
}

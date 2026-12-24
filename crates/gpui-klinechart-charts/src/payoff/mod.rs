//! Option payoff and P&L curve chart with custom multi-leg strategies,
//! zero-baseline split fills, optional Black–Scholes–Merton theoretical curves,
//! custom injected valuation curves, Greeks, expected-move bands, and hover
//! inspection.
//!
//! Provides two rendering tiers:
//! - Tier A (stateless): [`compute_payoff_summary`], [`sample_payoff_curve`],
//!   [`paint_option_payoff`], and [`paint_option_payoff_with_cache`].
//! - Tier B (interactive entity): [`OptionPayoffChart`] with cached BSM/Greeks
//!   frames, cursor-anchored wheel zoom, drag pan, double-click reset, legend
//!   curve toggles, and hover tooltips.

mod math;
mod paint;

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use gpui_kit::{
    App, Bounds, Context, DispatchPhase, EventEmitter, HitboxBehavior, InteractiveElement as _,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _,
    Pixels, Render, ScrollDelta, ScrollEvent, StatefulInteractiveElement as _, Styled as _, Window,
    canvas, div, point, px,
};
use gpui_klinechart::{
    ChartRenderCache, Color, LinePattern, LineStyle, TrendPalette, ValueFormatter,
};

use crate::ChartsError;
use crate::render_util::opt_arc_eq;

use self::paint::{
    PayoffCacheRef, PayoffLayout, PayoffLegendHit, PayoffRenderCache, build_hover_info,
    ensure_payoff_frame, has_remaining_time, paint_option_payoff_cached,
    paint_option_payoff_from_cache, theoretical_curve_label, view_range_cache_key,
};

pub use math::{
    bear_put_spread, bsm_price_and_greeks, bull_call_spread, compute_payoff_summary, covered_call,
    default_price_range, evaluate_payoff_scenarios, expiration_pnl_at, iron_condor, long_butterfly,
    long_call, long_straddle, long_strangle, protective_put, sample_payoff_curve, short_put,
};

const DEFAULT_SAMPLE_COUNT: usize = 160;
const DEFAULT_FONT_FAMILY: &str = ".SystemUIFont";
const DEFAULT_FONT_SIZE: f32 = 12.0;
const DEFAULT_SMALL_FONT_SIZE: f32 = 10.5;
const WHEEL_ZOOM_PER_PIXEL: f64 = 0.0045;
const DRAG_THRESHOLD_PX: f32 = 3.0;

/// Right or put/call classification of an option leg.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum OptionRight {
    /// Call option (right to buy at `strike`).
    #[default]
    Call,
    /// Put option (right to sell at `strike`).
    Put,
}

/// Single option or underlying leg in a multi-leg payoff portfolio.
///
/// Signed `quantity` (`> 0.0` long, `< 0.0` short) combined with `multiplier`
/// (for example `100.0` for US equity options) expresses any custom position.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum PayoffLeg {
    /// Option leg evaluated with exact expiration intrinsic and optional BSM
    /// theoretical valuation when remaining time and IV are positive.
    Option {
        /// Call or put.
        right: OptionRight,
        /// Exercise strike price (`> 0.0`, finite).
        strike: f64,
        /// Opening premium per underlying unit (`>= 0.0`, finite).
        premium: f64,
        /// Signed contract quantity (`> 0` long, `< 0` short).
        quantity: f64,
        /// Contract multiplier (for example `100.0`).
        multiplier: f64,
        /// Optional per-leg implied volatility override (falls back to
        /// [`PayoffEvalParams::default_iv`]).
        iv: Option<f64>,
        /// Optional per-leg days to expiry override (falls back to
        /// [`PayoffEvalParams::default_days_to_expiry`]).
        days_to_expiry: Option<f64>,
    },
    /// Linear underlying (stock or futures) leg with cost basis `entry_price`.
    Underlying {
        /// Entry/cost price (`>= 0.0`, finite).
        entry_price: f64,
        /// Signed share/unit quantity (`> 0` long, `< 0` short).
        quantity: f64,
        /// Contract multiplier (for example `1.0` shares or `100.0` ).
        multiplier: f64,
    },
}

impl Default for PayoffLeg {
    fn default() -> Self {
        Self::Underlying {
            entry_price: 100.0,
            quantity: 1.0,
            multiplier: 1.0,
        }
    }
}

impl PayoffLeg {
    /// Creates a long/short call option leg with signed `quantity`.
    #[must_use]
    pub const fn call(strike: f64, premium: f64, quantity: f64, multiplier: f64) -> Self {
        Self::Option {
            right: OptionRight::Call,
            strike,
            premium,
            quantity,
            multiplier,
            iv: None,
            days_to_expiry: None,
        }
    }

    /// Creates a long/short put option leg with signed `quantity`.
    #[must_use]
    pub const fn put(strike: f64, premium: f64, quantity: f64, multiplier: f64) -> Self {
        Self::Option {
            right: OptionRight::Put,
            strike,
            premium,
            quantity,
            multiplier,
            iv: None,
            days_to_expiry: None,
        }
    }

    /// Creates a linear underlying (stock or futures) leg.
    #[must_use]
    pub const fn underlying(entry_price: f64, quantity: f64, multiplier: f64) -> Self {
        Self::Underlying {
            entry_price,
            quantity,
            multiplier,
        }
    }

    /// Sets an optional per-leg implied volatility override on an option leg
    /// (no-op on underlying legs).
    #[must_use]
    pub const fn with_iv(mut self, iv: f64) -> Self {
        if let Self::Option {
            iv: ref mut slot, ..
        } = self
        {
            *slot = Some(iv);
        }
        self
    }

    /// Sets an optional per-leg days-to-expiry override on an option leg
    /// (no-op on underlying legs).
    #[must_use]
    pub const fn with_days_to_expiry(mut self, days: f64) -> Self {
        if let Self::Option {
            days_to_expiry: ref mut slot,
            ..
        } = self
        {
            *slot = Some(days);
        }
        self
    }

    /// Validates finite values and numeric bounds for this leg.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] if any field is non-finite or out of range.
    pub fn validate(&self) -> Result<(), ChartsError> {
        match *self {
            Self::Option {
                strike,
                premium,
                quantity,
                multiplier,
                iv,
                days_to_expiry,
                ..
            } => {
                if !strike.is_finite() {
                    return Err(ChartsError::InvalidFiniteValue {
                        field: "leg.strike",
                        value: strike,
                    });
                }
                if strike <= 0.0 {
                    return Err(ChartsError::InvalidPositiveValue {
                        field: "leg.strike",
                        value: strike as f32,
                    });
                }
                if !premium.is_finite() {
                    return Err(ChartsError::InvalidFiniteValue {
                        field: "leg.premium",
                        value: premium,
                    });
                }
                if premium < 0.0 {
                    return Err(ChartsError::InvalidNonNegativeValue {
                        field: "leg.premium",
                        value: premium as f32,
                    });
                }
                if !quantity.is_finite() {
                    return Err(ChartsError::InvalidFiniteValue {
                        field: "leg.quantity",
                        value: quantity,
                    });
                }
                if !multiplier.is_finite() {
                    return Err(ChartsError::InvalidFiniteValue {
                        field: "leg.multiplier",
                        value: multiplier,
                    });
                }
                if multiplier <= 0.0 {
                    return Err(ChartsError::InvalidPositiveValue {
                        field: "leg.multiplier",
                        value: multiplier as f32,
                    });
                }
                if let Some(iv_val) = iv {
                    if !iv_val.is_finite() {
                        return Err(ChartsError::InvalidFiniteValue {
                            field: "leg.iv",
                            value: iv_val,
                        });
                    }
                    if iv_val <= 0.0 {
                        return Err(ChartsError::InvalidPositiveValue {
                            field: "leg.iv",
                            value: iv_val as f32,
                        });
                    }
                }
                if let Some(dte) = days_to_expiry {
                    if !dte.is_finite() {
                        return Err(ChartsError::InvalidFiniteValue {
                            field: "leg.days_to_expiry",
                            value: dte,
                        });
                    }
                    if dte < 0.0 {
                        return Err(ChartsError::InvalidNonNegativeValue {
                            field: "leg.days_to_expiry",
                            value: dte as f32,
                        });
                    }
                }
                Ok(())
            }
            Self::Underlying {
                entry_price,
                quantity,
                multiplier,
            } => {
                if !entry_price.is_finite() {
                    return Err(ChartsError::InvalidFiniteValue {
                        field: "leg.entry_price",
                        value: entry_price,
                    });
                }
                if entry_price < 0.0 {
                    return Err(ChartsError::InvalidNonNegativeValue {
                        field: "leg.entry_price",
                        value: entry_price as f32,
                    });
                }
                if !quantity.is_finite() {
                    return Err(ChartsError::InvalidFiniteValue {
                        field: "leg.quantity",
                        value: quantity,
                    });
                }
                if !multiplier.is_finite() {
                    return Err(ChartsError::InvalidFiniteValue {
                        field: "leg.multiplier",
                        value: multiplier,
                    });
                }
                if multiplier <= 0.0 {
                    return Err(ChartsError::InvalidPositiveValue {
                        field: "leg.multiplier",
                        value: multiplier as f32,
                    });
                }
                Ok(())
            }
        }
    }
}

/// Evaluation parameters for payoff summary, expiration/theoretical sampling,
/// expected-move bands, and interactive chart rendering.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct PayoffEvalParams {
    /// Current underlying spot price (`> 0.0`, finite).
    pub spot: f64,
    /// Continuously compounded risk-free rate (`r`).
    pub risk_free_rate: f64,
    /// Continuous dividend yield (`q`).
    pub dividend_yield: f64,
    /// Default implied volatility (`> 0.0`) used when a leg omits `iv`.
    pub default_iv: f64,
    /// Additive implied volatility shock applied uniformly to `default_iv` and
    /// every leg's optional per-leg `iv` override (for example `+0.05` for
    /// `+5` vol points; effective leg IV is clamped to `>= 0.0`).
    pub iv_shock: f64,
    /// Default calendar days to expiry (`> 0.0`) used when a leg omits `days_to_expiry`.
    pub default_days_to_expiry: f64,
    /// Calendar days already elapsed since entry (`>= 0.0`) for T+N simulation.
    pub eval_days_elapsed: f64,
    /// Optional fixed fee adjustment added directly to portfolio P&L (e.g. `-5.2`).
    pub fee_offset: f64,
    /// Optional explicit `(x_min, x_max)` underlying price domain.
    pub price_range: Option<(f64, f64)>,
    /// Number of samples used along the X price domain for theoretical curves (`>= 2`).
    pub sample_count: usize,
}

impl Default for PayoffEvalParams {
    fn default() -> Self {
        Self::new(100.0)
    }
}

impl PayoffEvalParams {
    /// Creates default evaluation parameters centered on `spot`.
    #[must_use]
    pub const fn new(spot: f64) -> Self {
        Self {
            spot,
            risk_free_rate: 0.04,
            dividend_yield: 0.0,
            default_iv: 0.25,
            iv_shock: 0.0,
            default_days_to_expiry: 30.0,
            eval_days_elapsed: 0.0,
            fee_offset: 0.0,
            price_range: None,
            sample_count: DEFAULT_SAMPLE_COUNT,
        }
    }

    /// Sets [`Self::risk_free_rate`].
    #[must_use]
    pub const fn with_risk_free_rate(mut self, rate: f64) -> Self {
        self.risk_free_rate = rate;
        self
    }

    /// Sets [`Self::dividend_yield`].
    #[must_use]
    pub const fn with_dividend_yield(mut self, yield_rate: f64) -> Self {
        self.dividend_yield = yield_rate;
        self
    }

    /// Sets [`Self::default_iv`].
    #[must_use]
    pub const fn with_default_iv(mut self, iv: f64) -> Self {
        self.default_iv = iv;
        self
    }

    /// Sets [`Self::iv_shock`].
    #[must_use]
    pub const fn with_iv_shock(mut self, iv_shock: f64) -> Self {
        self.iv_shock = iv_shock;
        self
    }

    /// Sets [`Self::default_days_to_expiry`].
    #[must_use]
    pub const fn with_default_days_to_expiry(mut self, days: f64) -> Self {
        self.default_days_to_expiry = days;
        self
    }

    /// Sets [`Self::eval_days_elapsed`].
    #[must_use]
    pub const fn with_eval_days_elapsed(mut self, days: f64) -> Self {
        self.eval_days_elapsed = days;
        self
    }

    /// Sets [`Self::fee_offset`].
    #[must_use]
    pub const fn with_fee_offset(mut self, fee: f64) -> Self {
        self.fee_offset = fee;
        self
    }

    /// Sets [`Self::price_range`].
    #[must_use]
    pub const fn with_price_range(mut self, range: Option<(f64, f64)>) -> Self {
        self.price_range = range;
        self
    }

    /// Sets [`Self::sample_count`].
    #[must_use]
    pub const fn with_sample_count(mut self, count: usize) -> Self {
        self.sample_count = count;
        self
    }

    /// Validates parameters and ranges.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] if any parameter is non-finite or out of range.
    pub fn validate(&self) -> Result<(), ChartsError> {
        if !self.spot.is_finite() {
            return Err(ChartsError::InvalidFiniteValue {
                field: "spot",
                value: self.spot,
            });
        }
        if self.spot <= 0.0 {
            return Err(ChartsError::InvalidPositiveValue {
                field: "spot",
                value: self.spot as f32,
            });
        }
        for (field, value) in [
            ("risk_free_rate", self.risk_free_rate),
            ("dividend_yield", self.dividend_yield),
            ("default_iv", self.default_iv),
            ("iv_shock", self.iv_shock),
            ("default_days_to_expiry", self.default_days_to_expiry),
            ("eval_days_elapsed", self.eval_days_elapsed),
            ("fee_offset", self.fee_offset),
        ] {
            if !value.is_finite() {
                return Err(ChartsError::InvalidFiniteValue { field, value });
            }
        }
        if self.default_iv <= 0.0 {
            return Err(ChartsError::InvalidPositiveValue {
                field: "default_iv",
                value: self.default_iv as f32,
            });
        }
        if self.default_days_to_expiry <= 0.0 {
            return Err(ChartsError::InvalidPositiveValue {
                field: "default_days_to_expiry",
                value: self.default_days_to_expiry as f32,
            });
        }
        if self.eval_days_elapsed < 0.0 {
            return Err(ChartsError::InvalidNonNegativeValue {
                field: "eval_days_elapsed",
                value: self.eval_days_elapsed as f32,
            });
        }
        if let Some((lo, hi)) = self.price_range
            && (!lo.is_finite() || !hi.is_finite() || lo < 0.0 || hi <= lo)
        {
            return Err(ChartsError::InvalidValueRange { min: lo, max: hi });
        }
        if self.sample_count < 2 {
            return Err(ChartsError::InvalidCount {
                field: "sample_count",
                min: 2,
                value: self.sample_count,
            });
        }
        Ok(())
    }
}

/// Sampled curve `(underlying_price, pnl)` with stroke and visibility.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct PayoffCurve {
    /// Legend label shown in the curve legend strip and tooltips.
    pub label: String,
    /// Sampled `(price, pnl)` points.
    pub points: Vec<(f64, f64)>,
    /// Line style for this curve.
    pub line: LineStyle,
    /// Whether this curve is visible and included in Y autoscale.
    pub visible: bool,
}

impl Default for PayoffCurve {
    fn default() -> Self {
        Self::new("Curve", Vec::new(), LineStyle::default())
    }
}

impl PayoffCurve {
    /// Creates a visible [`PayoffCurve`].
    #[must_use]
    pub fn new(label: impl Into<String>, points: Vec<(f64, f64)>, line: LineStyle) -> Self {
        Self {
            label: label.into(),
            points,
            line,
            visible: true,
        }
    }

    /// Sets [`Self::visible`] and returns `self`.
    #[must_use]
    pub const fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }
}

/// Vertical reference line at an arbitrary underlying price (e.g. target or
/// liquidation level).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct PayoffReferenceLine {
    /// Underlying price where the vertical line is drawn.
    pub price: f64,
    /// Optional label.
    pub label: String,
    /// Vertical line style.
    pub line: LineStyle,
}

impl Default for PayoffReferenceLine {
    fn default() -> Self {
        Self::new(100.0, "", LineStyle::default())
    }
}

impl PayoffReferenceLine {
    /// Creates a [`PayoffReferenceLine`].
    #[must_use]
    pub fn new(price: f64, label: impl Into<String>, line: LineStyle) -> Self {
        Self {
            price,
            label: label.into(),
            line,
        }
    }
}

/// Analytical maximum profit or maximum loss bound, which may be unbounded.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum PayoffLimit {
    /// Finite monetary P&L limit.
    Finite(f64),
    /// Unbounded (`+∞` for max profit, `-∞` for max loss).
    Unlimited,
}

/// Vertical metric plotted along the Y axis of [`OptionPayoffChart`] and
/// [`paint_option_payoff`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum PayoffPlotMetric {
    /// Expiration and theoretical P&L (default).
    #[default]
    Pnl,
    /// Aggregate portfolio delta (`dP&L / dS`) across underlying price.
    Delta,
    /// Aggregate portfolio gamma (`d²P&L / dS²`) across underlying price.
    Gamma,
    /// Aggregate portfolio vega (`dP&L / +1% IV`) across underlying price.
    Vega,
    /// Aggregate portfolio daily theta (`dP&L / day`) across underlying price.
    Theta,
    /// Aggregate portfolio rho (`dP&L / +1% rate`) across underlying price.
    Rho,
}

impl PayoffPlotMetric {
    /// Short display label used in legend chips and tooltips.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pnl => "P&L",
            Self::Delta => "Delta (Δ)",
            Self::Gamma => "Gamma (Γ)",
            Self::Vega => "Vega (ν)",
            Self::Theta => "Theta (Θ)",
            Self::Rho => "Rho (ρ)",
        }
    }

    /// Extracts the scalar Greek value for non-[`Self::Pnl`] metrics.
    #[must_use]
    pub const fn extract_greek(self, greeks: OptionGreeks) -> Option<f64> {
        match self {
            Self::Pnl => None,
            Self::Delta => Some(greeks.delta),
            Self::Gamma => Some(greeks.gamma),
            Self::Vega => Some(greeks.vega),
            Self::Theta => Some(greeks.theta),
            Self::Rho => Some(greeks.rho),
        }
    }
}

/// Aggregate option Greeks for a portfolio at one underlying price.
///
/// Units:
/// - `delta`: price change per `+1.0` underlying move
/// - `gamma`: delta change per `+1.0` underlying move
/// - `theta`: daily time decay per calendar day (`annual_theta / 365.0`)
/// - `vega`: price change per `+1%` (`+0.01`) implied volatility point
/// - `rho`: price change per `+1%` (`+0.01`) risk-free interest rate shift
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct OptionGreeks {
    /// Portfolio delta (`dP&L / dS`).
    pub delta: f64,
    /// Portfolio gamma (`d²P&L / dS²`).
    pub gamma: f64,
    /// Daily theta (`dP&L / day`).
    pub theta: f64,
    /// Vega per `+1%` vol point.
    pub vega: f64,
    /// Rho per `+1%` risk-free rate shift.
    pub rho: f64,
}

/// Single evaluated scenario row returned by [`evaluate_payoff_scenarios`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct PayoffScenarioPoint {
    /// Relative spot shock fraction (e.g. `-0.10` for `-10%`, `+0.05` for `+5%`).
    pub spot_shock_pct: f64,
    /// Shocked underlying price `(params.spot * (1.0 + spot_shock_pct)).max(0.0)`.
    pub underlying_price: f64,
    /// Exact expiration P&L at `underlying_price` (including `params.fee_offset`).
    pub expiration_pnl: f64,
    /// Theoretical BSM P&L at `underlying_price` under `params`.
    pub theoretical_pnl: f64,
    /// Aggregate portfolio Greeks at `underlying_price`.
    pub greeks: OptionGreeks,
}

/// Analytical summary of a multi-leg option payoff profile.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct PayoffSummary {
    /// Sorted distinct expiration breakeven underlying prices.
    pub breakevens: Vec<f64>,
    /// Maximum profit over `[0, +∞)` or [`PayoffLimit::Unlimited`].
    pub max_profit: PayoffLimit,
    /// Maximum loss over `[0, +∞)` or [`PayoffLimit::Unlimited`].
    pub max_loss: PayoffLimit,
    /// Analytical lognormal probability of profit at expiration (when horizon & IV positive).
    pub probability_of_profit: Option<f64>,
    /// Expiration P&L at current `spot`.
    pub spot_expiration_pnl: f64,
    /// Theoretical T+N P&L at current `spot`.
    pub spot_theoretical_pnl: Option<f64>,
    /// Aggregate Greeks at current `spot`.
    pub spot_greeks: Option<OptionGreeks>,
    /// Lognormal `±1σ` expected underlying price interval.
    pub expected_move_1sd: Option<(f64, f64)>,
    /// Lognormal `±2σ` expected underlying price interval.
    pub expected_move_2sd: Option<(f64, f64)>,
}

/// Hover readout payload at a given underlying price.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct PayoffHoverInfo {
    /// Hovered underlying price (`>= 0.0`).
    pub underlying_price: f64,
    /// Percentage offset relative to `params.spot` (`(price - spot) / spot`).
    pub pct_from_spot: f64,
    /// Expiration P&L at `underlying_price`.
    pub expiration_pnl: f64,
    /// Visible theoretical/custom curve P&Ls at `underlying_price`.
    pub curve_pnls: Vec<(String, f64)>,
    /// Interpolated portfolio Greeks at `underlying_price`, if computed.
    pub greeks: Option<OptionGreeks>,
}

/// Styling and layout configuration for [`OptionPayoffChart`] and
/// [`paint_option_payoff`].
#[derive(Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
#[non_exhaustive]
pub struct OptionPayoffStyle {
    /// Active vertical metric plotted along the Y axis (`Pnl` or any Greek).
    pub plot_metric: PayoffPlotMetric,
    /// Chart canvas background color.
    pub background: Color,
    /// Grid line color.
    pub grid: Color,
    /// Axis tick label color.
    pub axis_text: Color,
    /// Secondary muted text color.
    pub muted_text: Color,
    /// Primary text color.
    pub text: Color,
    /// Dashed zero-P&L baseline color.
    pub zero_line: Color,
    /// Expiration payoff stroke style.
    pub expiration_line: LineStyle,
    /// Built-in BSM theoretical T+N curve stroke style.
    pub theoretical_line: LineStyle,
    /// Spot vertical reference line style.
    pub spot_line: LineStyle,
    /// Breakeven marker and pill accent color.
    pub breakeven_color: Color,
    /// Profit region stroke/fill accent color.
    pub profit_color: Color,
    /// Loss region stroke/fill accent color.
    pub loss_color: Color,
    /// Gradient fill alpha for profit region (`0..=255`).
    pub profit_fill_alpha: u8,
    /// Gradient fill alpha for loss region (`0..=255`).
    pub loss_fill_alpha: u8,
    /// Fill color for `±1σ` expected-move band.
    pub sigma1_fill: Color,
    /// Fill color for `±2σ` expected-move band.
    pub sigma2_fill: Color,
    /// Tooltip and pill background color.
    pub tooltip_background: Color,
    /// Tooltip and pill border color.
    pub tooltip_border: Color,
    /// Tooltip primary text color.
    pub tooltip_text: Color,
    /// Tooltip muted text color.
    pub tooltip_muted_text: Color,
    /// Whether to draw grid lines.
    pub show_grid: bool,
    /// Whether to draw ±1σ / ±2σ expected-move vertical bands.
    pub show_expected_move: bool,
    /// Whether to draw breakeven dots and pills.
    pub show_breakevens: bool,
    /// Whether to draw strike vertical ticks and labels.
    pub show_strikes: bool,
    /// Whether to draw the interactive curve legend strip.
    pub show_legend: bool,
    /// Whether to draw the top KPI summary strip (Max Profit/Loss, BE, PoP, Greeks).
    pub show_summary_bar: bool,
    /// Vertical padding fraction (`[0.0, 0.5)`).
    pub padding_fraction: f64,
    /// Base font size in logical pixels.
    pub font_size: f32,
    /// Small font size in logical pixels for axis, pills, legend, and tooltips.
    pub small_font_size: f32,
    /// Font family name.
    pub font_family: String,
    /// Optional formatter for underlying price labels.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub price_formatter: Option<ValueFormatter>,
    /// Optional formatter for P&L values.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub pnl_formatter: Option<ValueFormatter>,
}

impl fmt::Debug for OptionPayoffStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OptionPayoffStyle")
            .field("plot_metric", &self.plot_metric)
            .field("background", &self.background)
            .field("grid", &self.grid)
            .field("axis_text", &self.axis_text)
            .field("muted_text", &self.muted_text)
            .field("text", &self.text)
            .field("zero_line", &self.zero_line)
            .field("expiration_line", &self.expiration_line)
            .field("theoretical_line", &self.theoretical_line)
            .field("spot_line", &self.spot_line)
            .field("breakeven_color", &self.breakeven_color)
            .field("profit_color", &self.profit_color)
            .field("loss_color", &self.loss_color)
            .field("profit_fill_alpha", &self.profit_fill_alpha)
            .field("loss_fill_alpha", &self.loss_fill_alpha)
            .field("sigma1_fill", &self.sigma1_fill)
            .field("sigma2_fill", &self.sigma2_fill)
            .field("tooltip_background", &self.tooltip_background)
            .field("tooltip_border", &self.tooltip_border)
            .field("tooltip_text", &self.tooltip_text)
            .field("tooltip_muted_text", &self.tooltip_muted_text)
            .field("show_grid", &self.show_grid)
            .field("show_expected_move", &self.show_expected_move)
            .field("show_breakevens", &self.show_breakevens)
            .field("show_strikes", &self.show_strikes)
            .field("show_legend", &self.show_legend)
            .field("show_summary_bar", &self.show_summary_bar)
            .field("padding_fraction", &self.padding_fraction)
            .field("font_size", &self.font_size)
            .field("small_font_size", &self.small_font_size)
            .field("font_family", &self.font_family)
            .field(
                "price_formatter",
                &self.price_formatter.as_ref().map(|_| "<fn>"),
            )
            .field(
                "pnl_formatter",
                &self.pnl_formatter.as_ref().map(|_| "<fn>"),
            )
            .finish()
    }
}

impl PartialEq for OptionPayoffStyle {
    fn eq(&self, other: &Self) -> bool {
        self.plot_metric == other.plot_metric
            && self.background == other.background
            && self.grid == other.grid
            && self.axis_text == other.axis_text
            && self.muted_text == other.muted_text
            && self.text == other.text
            && self.zero_line == other.zero_line
            && self.expiration_line == other.expiration_line
            && self.theoretical_line == other.theoretical_line
            && self.spot_line == other.spot_line
            && self.breakeven_color == other.breakeven_color
            && self.profit_color == other.profit_color
            && self.loss_color == other.loss_color
            && self.profit_fill_alpha == other.profit_fill_alpha
            && self.loss_fill_alpha == other.loss_fill_alpha
            && self.sigma1_fill == other.sigma1_fill
            && self.sigma2_fill == other.sigma2_fill
            && self.tooltip_background == other.tooltip_background
            && self.tooltip_border == other.tooltip_border
            && self.tooltip_text == other.tooltip_text
            && self.tooltip_muted_text == other.tooltip_muted_text
            && self.show_grid == other.show_grid
            && self.show_expected_move == other.show_expected_move
            && self.show_breakevens == other.show_breakevens
            && self.show_strikes == other.show_strikes
            && self.show_legend == other.show_legend
            && self.show_summary_bar == other.show_summary_bar
            && self.padding_fraction == other.padding_fraction
            && self.font_size == other.font_size
            && self.small_font_size == other.small_font_size
            && self.font_family == other.font_family
            && opt_arc_eq(&self.price_formatter, &other.price_formatter)
            && opt_arc_eq(&self.pnl_formatter, &other.pnl_formatter)
    }
}

impl Default for OptionPayoffStyle {
    fn default() -> Self {
        Self::dark()
    }
}

impl OptionPayoffStyle {
    /// Built-in dark theme.
    #[must_use]
    pub fn dark() -> Self {
        let mut expiration = LineStyle::default();
        expiration.color = Color::from_rgb_hex(0xe6edf3);
        expiration.width = 2.2;

        let mut theoretical = LineStyle::default();
        theoretical.color = Color::from_rgb_hex(0x58a6ff);
        theoretical.width = 1.7;
        theoretical.pattern = LinePattern::Dashed {
            dash: 5.0,
            gap: 3.0,
        };

        let mut spot = LineStyle::default();
        spot.color = Color::from_rgb_hex(0xd29922);
        spot.width = 1.2;
        spot.pattern = LinePattern::Dashed {
            dash: 3.0,
            gap: 3.0,
        };

        Self {
            plot_metric: PayoffPlotMetric::Pnl,
            background: Color::from_rgb_hex(0x0d1117),
            grid: Color::from_rgb_hex(0x1c2636),
            axis_text: Color::from_rgb_hex(0x8b98ab),
            muted_text: Color::from_rgb_hex(0x8b98ab),
            text: Color::from_rgb_hex(0xe6edf3),
            zero_line: Color::from_rgb_hex(0x6e7681),
            expiration_line: expiration,
            theoretical_line: theoretical,
            spot_line: spot,
            breakeven_color: Color::from_rgb_hex(0xd29922),
            profit_color: TrendPalette::green_up_dark().up,
            loss_color: TrendPalette::green_up_dark().down,
            profit_fill_alpha: 96,
            loss_fill_alpha: 96,
            sigma1_fill: Color::from_rgb_hex(0x1f6feb).with_alpha(22),
            sigma2_fill: Color::from_rgb_hex(0x1f6feb).with_alpha(11),
            tooltip_background: Color::from_rgb_hex(0x161b22),
            tooltip_border: Color::from_rgb_hex(0x30363d),
            tooltip_text: Color::from_rgb_hex(0xe6edf3),
            tooltip_muted_text: Color::from_rgb_hex(0x8b98ab),
            show_grid: true,
            show_expected_move: true,
            show_breakevens: true,
            show_strikes: true,
            show_legend: true,
            show_summary_bar: true,
            padding_fraction: 0.10,
            font_size: DEFAULT_FONT_SIZE,
            small_font_size: DEFAULT_SMALL_FONT_SIZE,
            font_family: DEFAULT_FONT_FAMILY.to_owned(),
            price_formatter: None,
            pnl_formatter: None,
        }
    }

    /// Built-in light theme.
    #[must_use]
    pub fn light() -> Self {
        let mut expiration = LineStyle::default();
        expiration.color = Color::from_rgb_hex(0x1f2328);
        expiration.width = 2.2;

        let mut theoretical = LineStyle::default();
        theoretical.color = Color::from_rgb_hex(0x0969da);
        theoretical.width = 1.7;
        theoretical.pattern = LinePattern::Dashed {
            dash: 5.0,
            gap: 3.0,
        };

        let mut spot = LineStyle::default();
        spot.color = Color::from_rgb_hex(0x9a6700);
        spot.width = 1.2;
        spot.pattern = LinePattern::Dashed {
            dash: 3.0,
            gap: 3.0,
        };

        Self {
            plot_metric: PayoffPlotMetric::Pnl,
            background: Color::from_rgb_hex(0xffffff),
            grid: Color::from_rgb_hex(0xeaeef2),
            axis_text: Color::from_rgb_hex(0x57606a),
            muted_text: Color::from_rgb_hex(0x57606a),
            text: Color::from_rgb_hex(0x1f2328),
            zero_line: Color::from_rgb_hex(0x8c959f),
            expiration_line: expiration,
            theoretical_line: theoretical,
            spot_line: spot,
            breakeven_color: Color::from_rgb_hex(0x9a6700),
            profit_color: TrendPalette::green_up_light().up,
            loss_color: TrendPalette::green_up_light().down,
            profit_fill_alpha: 84,
            loss_fill_alpha: 84,
            sigma1_fill: Color::from_rgb_hex(0x0969da).with_alpha(20),
            sigma2_fill: Color::from_rgb_hex(0x0969da).with_alpha(10),
            tooltip_background: Color::from_rgb_hex(0xf6f8fa),
            tooltip_border: Color::from_rgb_hex(0xd8dee4),
            tooltip_text: Color::from_rgb_hex(0x1f2328),
            tooltip_muted_text: Color::from_rgb_hex(0x57606a),
            show_grid: true,
            show_expected_move: true,
            show_breakevens: true,
            show_strikes: true,
            show_legend: true,
            show_summary_bar: true,
            padding_fraction: 0.10,
            font_size: DEFAULT_FONT_SIZE,
            small_font_size: DEFAULT_SMALL_FONT_SIZE,
            font_family: DEFAULT_FONT_FAMILY.to_owned(),
            price_formatter: None,
            pnl_formatter: None,
        }
    }

    /// Applies a [`TrendPalette`] to profit/loss region accents and fills.
    #[must_use]
    pub fn with_trend_palette(mut self, palette: TrendPalette) -> Self {
        self.profit_color = palette.up;
        self.loss_color = palette.down;
        self
    }

    /// Sets [`Self::plot_metric`] (`Pnl`, `Delta`, `Gamma`, `Vega`, `Theta`, or `Rho`).
    #[must_use]
    pub const fn with_plot_metric(mut self, metric: PayoffPlotMetric) -> Self {
        self.plot_metric = metric;
        self
    }

    /// Sets [`Self::padding_fraction`].
    #[must_use]
    pub const fn with_padding_fraction(mut self, padding_fraction: f64) -> Self {
        self.padding_fraction = padding_fraction;
        self
    }

    /// Sets [`Self::font_size`].
    #[must_use]
    pub const fn with_font_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    /// Sets [`Self::small_font_size`].
    #[must_use]
    pub const fn with_small_font_size(mut self, small_font_size: f32) -> Self {
        self.small_font_size = small_font_size;
        self
    }

    /// Sets [`Self::show_legend`].
    #[must_use]
    pub const fn with_show_legend(mut self, show: bool) -> Self {
        self.show_legend = show;
        self
    }

    /// Sets [`Self::show_summary_bar`].
    #[must_use]
    pub const fn with_show_summary_bar(mut self, show: bool) -> Self {
        self.show_summary_bar = show;
        self
    }

    /// Sets [`Self::show_grid`].
    #[must_use]
    pub const fn with_show_grid(mut self, show: bool) -> Self {
        self.show_grid = show;
        self
    }

    /// Sets [`Self::show_expected_move`].
    #[must_use]
    pub const fn with_show_expected_move(mut self, show: bool) -> Self {
        self.show_expected_move = show;
        self
    }

    /// Sets [`Self::font_family`].
    #[must_use]
    pub fn with_font_family(mut self, font_family: impl Into<String>) -> Self {
        self.font_family = font_family.into();
        self
    }

    /// Sets [`Self::show_breakevens`].
    #[must_use]
    pub const fn with_show_breakevens(mut self, show: bool) -> Self {
        self.show_breakevens = show;
        self
    }

    /// Sets [`Self::show_strikes`].
    #[must_use]
    pub const fn with_show_strikes(mut self, show: bool) -> Self {
        self.show_strikes = show;
        self
    }

    /// Sets [`Self::price_formatter`].
    #[must_use]
    pub fn with_price_formatter(mut self, formatter: Option<ValueFormatter>) -> Self {
        self.price_formatter = formatter;
        self
    }

    /// Sets [`Self::pnl_formatter`].
    #[must_use]
    pub fn with_pnl_formatter(mut self, formatter: Option<ValueFormatter>) -> Self {
        self.pnl_formatter = formatter;
        self
    }

    /// Validates padding, font sizes, and line styles.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] if any parameter or line style is invalid.
    pub fn validate(&self) -> Result<(), ChartsError> {
        if !self.padding_fraction.is_finite() || !(0.0..0.5).contains(&self.padding_fraction) {
            return Err(ChartsError::InvalidPaddingFraction {
                value: self.padding_fraction,
            });
        }
        if !self.font_size.is_finite() || self.font_size <= 0.0 {
            return Err(ChartsError::InvalidPositiveValue {
                field: "font_size",
                value: self.font_size,
            });
        }
        if !self.small_font_size.is_finite() || self.small_font_size <= 0.0 {
            return Err(ChartsError::InvalidPositiveValue {
                field: "small_font_size",
                value: self.small_font_size,
            });
        }
        self.expiration_line.validate()?;
        self.theoretical_line.validate()?;
        self.spot_line.validate()?;
        Ok(())
    }
}

/// Stateless read-only painter computing the payoff summary and BSM curves from
/// `legs` + `params` and rendering the option payoff chart.
///
/// Silently returns without painting any quads when `style`, `params`, or any
/// leg fails validation or when `bounds` is empty/non-finite.
#[allow(clippy::too_many_arguments)]
pub fn paint_option_payoff(
    legs: &[PayoffLeg],
    params: &PayoffEvalParams,
    custom_curves: &[PayoffCurve],
    reference_lines: &[PayoffReferenceLine],
    style: &OptionPayoffStyle,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    paint_option_payoff_with_cache(
        legs,
        params,
        custom_curves,
        reference_lines,
        style,
        None,
        bounds,
        window,
        cx,
    );
}

/// Stateless read-only painter accepting an optional shared [`ChartRenderCache`].
#[allow(clippy::too_many_arguments)]
pub fn paint_option_payoff_with_cache(
    legs: &[PayoffLeg],
    params: &PayoffEvalParams,
    custom_curves: &[PayoffCurve],
    reference_lines: &[PayoffReferenceLine],
    style: &OptionPayoffStyle,
    text_cache: Option<&ChartRenderCache>,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    if style.validate().is_err() || params.validate().is_err() {
        return;
    }
    if legs.iter().any(|leg| leg.validate().is_err()) {
        return;
    }
    let summary = compute_payoff_summary(legs, params).ok();
    paint_option_payoff_cached(
        legs,
        params,
        custom_curves,
        reference_lines,
        style,
        None,
        true,
        has_remaining_time(legs, params),
        None,
        summary.as_ref(),
        None,
        text_cache,
        #[cfg(test)]
        None,
        bounds,
        window,
        cx,
    );
}

type HoverCallback = Box<dyn Fn(Option<&PayoffHoverInfo>) + 'static>;

#[derive(Debug, Clone, Copy)]
struct DragState {
    start_abs_x: f32,
    last_abs_x: f32,
    start_range: (f64, f64),
}

/// Interactive GPUI entity rendering a multi-leg option payoff diagram with
/// zero-baseline split fills, cached BSM/Custom curves, expected-move bands,
/// cursor-anchored zoom, drag pan, double-click reset, legend toggles, and
/// hover Greeks inspection.
pub struct OptionPayoffChart {
    legs: Rc<[PayoffLeg]>,
    params: Rc<PayoffEvalParams>,
    custom_curves: Rc<[PayoffCurve]>,
    reference_lines: Rc<[PayoffReferenceLine]>,
    style: Rc<OptionPayoffStyle>,
    summary: Option<Rc<PayoffSummary>>,
    show_expiration: bool,
    show_theoretical: bool,
    view_range: Option<(f64, f64)>,
    data_revision: u64,
    style_revision: u64,
    hover: Option<PayoffHoverInfo>,
    on_hover: Option<HoverCallback>,
    drag: Option<DragState>,
    last_layout: Rc<Cell<Option<PayoffLayout>>>,
    legend_hits: Rc<RefCell<Vec<PayoffLegendHit>>>,
    render_cache: Rc<RefCell<Option<PayoffRenderCache>>>,
    text_cache: Rc<ChartRenderCache>,
    #[cfg(test)]
    render_rebuild_count: Rc<Cell<usize>>,
}

/// Native GPUI events emitted by [`OptionPayoffChart`] via
/// [`gpui_kit::EventEmitter`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum OptionPayoffEvent {
    /// The hovered underlying price readout changed (`None` when leaving the plot).
    HoverChanged(Option<PayoffHoverInfo>),
}

impl EventEmitter<OptionPayoffEvent> for OptionPayoffChart {}

impl OptionPayoffChart {
    /// Creates a new interactive [`OptionPayoffChart`] entity after validating
    /// `legs`, `params`, and `style`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] if any leg, evaluation parameter, or style
    /// field fails validation.
    pub fn try_new(
        legs: Vec<PayoffLeg>,
        params: PayoffEvalParams,
        style: OptionPayoffStyle,
        cx: &mut Context<Self>,
    ) -> Result<Self, ChartsError> {
        for leg in &legs {
            leg.validate()?;
        }
        params.validate()?;
        style.validate()?;
        Ok(Self::new(legs, params, style, cx))
    }

    /// Creates a new interactive [`OptionPayoffChart`] entity.
    ///
    /// Accepts `legs`, `params`, and `style` without failing; invalid
    /// parameters paint a silent no-op until updated via the `try_*` setters.
    pub fn new(
        legs: Vec<PayoffLeg>,
        params: PayoffEvalParams,
        style: OptionPayoffStyle,
        _cx: &mut Context<Self>,
    ) -> Self {
        let summary = compute_payoff_summary(&legs, &params).ok().map(Rc::new);
        Self {
            legs: Rc::from(legs),
            params: Rc::new(params),
            custom_curves: Rc::from(Vec::new()),
            reference_lines: Rc::from(Vec::new()),
            style: Rc::new(style),
            summary,
            show_expiration: true,
            show_theoretical: true,
            view_range: None,
            data_revision: 1,
            style_revision: 1,
            hover: None,
            on_hover: None,
            drag: None,
            last_layout: Rc::new(Cell::new(None)),
            legend_hits: Rc::new(RefCell::new(Vec::new())),
            render_cache: Rc::new(RefCell::new(None)),
            text_cache: Rc::new(ChartRenderCache::new()),
            #[cfg(test)]
            render_rebuild_count: Rc::new(Cell::new(0)),
        }
    }

    fn recompute_summary(&mut self) {
        self.summary = compute_payoff_summary(&self.legs, &self.params)
            .ok()
            .map(Rc::new);
        self.render_cache.borrow_mut().take();
        self.data_revision = self.data_revision.wrapping_add(1);
        if self.view_range.is_none() {
            self.reset_view_internal();
        }
    }

    fn reset_view_internal(&mut self) {
        self.render_cache.borrow_mut().take();
        self.view_range = None;
        self.data_revision = self.data_revision.wrapping_add(1);
    }

    fn clear_hover_without_notify(&mut self, cx: &mut Context<Self>) -> bool {
        if self.hover.take().is_some() {
            if let Some(cb) = &self.on_hover {
                cb(None);
            }
            cx.emit(OptionPayoffEvent::HoverChanged(None));
            true
        } else {
            false
        }
    }

    fn clear_hover(&mut self, cx: &mut Context<Self>) {
        if self.clear_hover_without_notify(cx) {
            cx.notify();
        }
    }

    /// Replaces the option/underlying legs and clears stale hover state.
    pub fn set_legs(&mut self, legs: Vec<PayoffLeg>, cx: &mut Context<Self>) {
        self.legs = Rc::from(legs);
        self.recompute_summary();
        self.clear_hover_without_notify(cx);
        cx.notify();
    }

    /// Returns the active legs.
    #[must_use]
    pub fn legs(&self) -> &[PayoffLeg] {
        &self.legs
    }

    /// Returns the active evaluation parameters.
    #[must_use]
    pub fn eval_params(&self) -> &PayoffEvalParams {
        &self.params
    }

    /// Validates and replaces evaluation parameters atomically.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] without mutating state if `params` is invalid.
    pub fn try_set_eval_params(
        &mut self,
        params: PayoffEvalParams,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartsError> {
        params.validate()?;
        if params.price_range != self.params.price_range {
            self.view_range = None;
        }
        self.params = Rc::new(params);
        self.recompute_summary();
        self.clear_hover_without_notify(cx);
        cx.notify();
        Ok(())
    }

    /// Replaces host-injected valuation curves (e.g. American PDE or dynamic
    /// volatility smile) and clears stale hover.
    pub fn set_custom_curves(&mut self, curves: Vec<PayoffCurve>, cx: &mut Context<Self>) {
        self.custom_curves = Rc::from(curves);
        self.render_cache.borrow_mut().take();
        self.data_revision = self.data_revision.wrapping_add(1);
        self.clear_hover_without_notify(cx);
        cx.notify();
    }

    /// Returns active host-injected custom curves.
    #[must_use]
    pub fn custom_curves(&self) -> &[PayoffCurve] {
        &self.custom_curves
    }

    /// Replaces vertical reference lines.
    pub fn set_reference_lines(
        &mut self,
        reference_lines: Vec<PayoffReferenceLine>,
        cx: &mut Context<Self>,
    ) {
        self.reference_lines = Rc::from(reference_lines);
        cx.notify();
    }

    /// Returns active vertical reference lines.
    #[must_use]
    pub fn reference_lines(&self) -> &[PayoffReferenceLine] {
        &self.reference_lines
    }

    /// Returns the active chart style.
    #[must_use]
    pub fn style(&self) -> &OptionPayoffStyle {
        &self.style
    }

    /// Validates and replaces the style atomically.
    ///
    /// # Errors
    ///
    /// Returns [`ChartsError`] without mutating state if `style` is invalid.
    pub fn try_set_style(
        &mut self,
        style: OptionPayoffStyle,
        cx: &mut Context<Self>,
    ) -> Result<(), ChartsError> {
        style.validate()?;
        let layout_changed = style.plot_metric != self.style.plot_metric
            || style.font_size != self.style.font_size
            || style.small_font_size != self.style.small_font_size
            || style.font_family != self.style.font_family
            || style.padding_fraction != self.style.padding_fraction
            || style.show_legend != self.style.show_legend
            || style.show_summary_bar != self.style.show_summary_bar
            || style.show_expected_move != self.style.show_expected_move
            || style.show_breakevens != self.style.show_breakevens
            || style.show_strikes != self.style.show_strikes
            || style.show_grid != self.style.show_grid
            || !opt_arc_eq(&style.price_formatter, &self.style.price_formatter)
            || !opt_arc_eq(&style.pnl_formatter, &self.style.pnl_formatter);
        self.style = Rc::new(style);
        self.style_revision = self.style_revision.wrapping_add(1);
        self.render_cache.borrow_mut().take();
        if layout_changed {
            self.clear_hover_without_notify(cx);
        }
        cx.notify();
        Ok(())
    }

    /// Returns the active plotted vertical metric (`Pnl` or a Greek).
    #[must_use]
    pub fn plot_metric(&self) -> PayoffPlotMetric {
        self.style.plot_metric
    }

    /// Switches the plotted vertical metric (`Pnl`, `Delta`, `Gamma`, `Vega`,
    /// `Theta`, or `Rho`), invalidating cached geometry and stale hover.
    pub fn set_plot_metric(&mut self, metric: PayoffPlotMetric, cx: &mut Context<Self>) {
        if self.style.plot_metric == metric {
            return;
        }
        let mut next = (*self.style).clone();
        next.plot_metric = metric;
        self.style = Rc::new(next);
        self.style_revision = self.style_revision.wrapping_add(1);
        self.render_cache.borrow_mut().take();
        self.clear_hover_without_notify(cx);
        cx.notify();
    }

    /// Returns the current analytical [`PayoffSummary`], if computable.
    #[must_use]
    pub fn summary(&self) -> Option<&PayoffSummary> {
        self.summary.as_deref()
    }

    /// Returns the current hover readout, if any.
    #[must_use]
    pub fn hover_info(&self) -> Option<&PayoffHoverInfo> {
        self.hover.as_ref()
    }

    /// Returns the active explicit X price domain, if zoomed/panned away from
    /// auto-fit.
    #[must_use]
    pub const fn view_range(&self) -> Option<(f64, f64)> {
        self.view_range
    }

    /// Registers a callback invoked when the hovered price readout changes.
    pub fn on_hover(&mut self, callback: impl Fn(Option<&PayoffHoverInfo>) + 'static) -> &mut Self {
        self.on_hover = Some(Box::new(callback));
        self
    }

    /// Resets the X price viewport to the automatic range focused around spot,
    /// strikes, breakevens, and `±1σ` expected move.
    pub fn reset_view(&mut self, cx: &mut Context<Self>) {
        self.reset_view_internal();
        self.clear_hover_without_notify(cx);
        cx.notify();
    }

    /// Toggles visibility for a named curve (`"Expiration"`, theoretical label,
    /// or a custom curve label), returning `true` if matched.
    pub fn toggle_curve_visible(&mut self, label: &str, cx: &mut Context<Self>) -> bool {
        if label == paint::EXPIRATION_LABEL {
            self.show_expiration = !self.show_expiration;
            self.render_cache.borrow_mut().take();
            self.data_revision = self.data_revision.wrapping_add(1);
            self.clear_hover_without_notify(cx);
            cx.notify();
            return true;
        }
        if let Some(theo_lbl) = self
            .summary
            .as_ref()
            .filter(|_| has_remaining_time(&self.legs, &self.params))
            .map(|_| theoretical_curve_label(&self.legs, &self.params))
            && label == theo_lbl
        {
            self.show_theoretical = !self.show_theoretical;
            self.render_cache.borrow_mut().take();
            self.data_revision = self.data_revision.wrapping_add(1);
            self.clear_hover_without_notify(cx);
            cx.notify();
            return true;
        }
        let mut curves = self.custom_curves.to_vec();
        if let Some(curve) = curves.iter_mut().find(|c| c.label == label) {
            curve.visible = !curve.visible;
            self.custom_curves = Rc::from(curves);
            self.render_cache.borrow_mut().take();
            self.data_revision = self.data_revision.wrapping_add(1);
            self.clear_hover_without_notify(cx);
            cx.notify();
            return true;
        }
        false
    }

    fn update_hover_at(&mut self, abs_x: f32, abs_y: f32, cx: &mut Context<Self>) {
        let Some(layout) = self.last_layout.get() else {
            return;
        };
        if !layout.contains_plot(abs_x, abs_y) {
            self.clear_hover(cx);
            return;
        }
        let price = layout.unmap_x(f64::from(abs_x));
        let next = self
            .render_cache
            .borrow()
            .as_ref()
            .map(|entry| {
                build_hover_info(
                    &self.legs,
                    &self.params,
                    &self.custom_curves,
                    &entry.frame,
                    self.show_expiration,
                    self.show_theoretical,
                    price,
                )
            })
            .or_else(|| {
                let spot = self.params.spot;
                let pct = if spot.is_finite() && spot > 0.0 {
                    (price - spot) / spot
                } else {
                    0.0
                };
                Some(PayoffHoverInfo {
                    underlying_price: price.max(0.0),
                    pct_from_spot: pct,
                    expiration_pnl: expiration_pnl_at(&self.legs, price, self.params.fee_offset),
                    curve_pnls: Vec::new(),
                    greeks: None,
                })
            });
        if self.hover != next {
            self.hover = next;
            if let Some(cb) = &self.on_hover {
                cb(self.hover.as_ref());
            }
            cx.emit(OptionPayoffEvent::HoverChanged(self.hover.clone()));
            cx.notify();
        }
    }

    fn pan_range(&mut self, start_range: (f64, f64), delta_px: f32, plot_w: f32) {
        if plot_w <= 1.0 || !delta_px.is_finite() {
            return;
        }
        let span = start_range.1 - start_range.0;
        if !span.is_finite() || span <= 0.0 {
            return;
        }
        let price_delta = -f64::from(delta_px) / f64::from(plot_w) * span;
        let lo = (start_range.0 + price_delta).max(0.0);
        let hi = lo + span;
        if lo.is_finite() && hi.is_finite() && hi > lo {
            self.view_range = Some((lo, hi));
            self.render_cache.borrow_mut().take();
            self.data_revision = self.data_revision.wrapping_add(1);
        }
    }

    fn zoom_at(&mut self, abs_x: f32, dy: f32) -> bool {
        let Some(layout) = self.last_layout.get() else {
            return false;
        };
        if !layout.contains_plot(abs_x, f32::from(layout.plot.origin.y)) || !dy.is_finite() {
            return false;
        }
        let cur = (layout.x_min, layout.x_max);
        let span = cur.1 - cur.0;
        if !span.is_finite() || span <= 0.0 {
            return false;
        }
        let clamped_dy = f64::from(dy).clamp(-100.0, 100.0);
        let factor = (clamped_dy * WHEEL_ZOOM_PER_PIXEL).exp();
        if !factor.is_finite() || factor <= 0.0 {
            return false;
        }
        let anchor = layout.unmap_x(f64::from(abs_x)).clamp(cur.0, cur.1);
        let frac = ((anchor - cur.0) / span).clamp(0.0, 1.0);
        let next_span = (span * factor).clamp(span.max(1.0) * 0.05, span.max(1.0) * 40.0);
        let next_lo = anchor - frac * next_span;
        let next_hi = next_lo + next_span;
        if !next_lo.is_finite() || !next_hi.is_finite() || next_hi <= next_lo {
            return false;
        }
        self.view_range = Some((next_lo.max(0.0), next_hi.max(next_lo.max(0.0) + 1e-6)));
        self.render_cache.borrow_mut().take();
        self.data_revision = self.data_revision.wrapping_add(1);
        true
    }

    fn handle_hover_change(
        &mut self,
        hovered: &bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !hovered && self.drag.is_none() {
            self.clear_hover(cx);
        }
    }

    fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let abs_x = f32::from(event.position.x);
        let abs_y = f32::from(event.position.y);
        if let Some(lbl) = self.hit_test_legend(abs_x, abs_y) {
            self.toggle_curve_visible(&lbl, cx);
            return;
        }
        let Some(layout) = self.last_layout.get() else {
            return;
        };
        if !layout.contains_plot(abs_x, abs_y) {
            return;
        }
        if event.click_count >= 2 {
            self.drag = None;
            self.reset_view(cx);
            return;
        }
        self.drag = Some(DragState {
            start_abs_x: abs_x,
            last_abs_x: abs_x,
            start_range: (layout.x_min, layout.x_max),
        });
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        hitbox_hovered: bool,
        cx: &mut Context<Self>,
    ) {
        let abs_x = f32::from(event.position.x);
        let abs_y = f32::from(event.position.y);
        if let (Some(mut drag), Some(layout)) = (self.drag, self.last_layout.get()) {
            if event.pressed_button == Some(MouseButton::Left) {
                if (abs_x - drag.start_abs_x).abs() > DRAG_THRESHOLD_PX {
                    let prev_range = self.view_range;
                    self.pan_range(
                        drag.start_range,
                        abs_x - drag.start_abs_x,
                        layout.plot_w() as f32,
                    );
                    drag.last_abs_x = abs_x;
                    self.drag = Some(drag);
                    if self.view_range != prev_range {
                        self.clear_hover_without_notify(cx);
                        cx.notify();
                    }
                }
                return;
            }
            // Left button is no longer held (e.g., missed mouse-up): release drag defensively.
            self.drag = None;
        }
        if !hitbox_hovered {
            self.clear_hover(cx);
            return;
        }
        self.update_hover_at(abs_x, abs_y, cx);
    }

    fn finish_drag(&mut self) {
        self.drag = None;
    }

    fn hit_test_legend(&self, abs_x: f32, abs_y: f32) -> Option<String> {
        let pt = point(px(abs_x), px(abs_y));
        for hit in self.legend_hits.borrow().iter() {
            if hit.bounds.contains(&pt) {
                return Some(hit.label.clone());
            }
        }
        None
    }
}

impl Render for OptionPayoffChart {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let legs_prepaint = Rc::clone(&self.legs);
        let params_prepaint = Rc::clone(&self.params);
        let params_paint = Rc::clone(&self.params);
        let custom_curves_prepaint = Rc::clone(&self.custom_curves);
        let custom_curves_paint = Rc::clone(&self.custom_curves);
        let reference_lines = Rc::clone(&self.reference_lines);
        let style_prepaint = Rc::clone(&self.style);
        let style_paint = Rc::clone(&self.style);
        let summary = self.summary.clone();
        let show_expiration = self.show_expiration;
        let show_theoretical = self.show_theoretical;
        let view_range = self.view_range;
        let data_revision = self.data_revision;
        let style_revision = self.style_revision;
        let hover = self.hover.clone();
        let last_layout = Rc::clone(&self.last_layout);
        let legend_hits = Rc::clone(&self.legend_hits);
        let render_cache_prepaint = Rc::clone(&self.render_cache);
        let render_cache_paint = Rc::clone(&self.render_cache);
        let text_cache_prepaint = Rc::clone(&self.text_cache);
        let text_cache_paint = Rc::clone(&self.text_cache);
        let weak_self = cx.entity().downgrade();
        let weak_for_sync = weak_self.clone();
        let visibility_key: Rc<[bool]> = Rc::from(
            std::iter::once(show_expiration)
                .chain(std::iter::once(show_theoretical))
                .chain(self.custom_curves.iter().map(|c| c.visible))
                .collect::<Vec<_>>(),
        );
        #[cfg(test)]
        let rebuild_counter = Rc::clone(&self.render_rebuild_count);

        div()
            .id(("option-payoff-chart", cx.entity_id()))
            .size_full()
            .overflow_hidden()
            .on_hover(cx.listener(Self::handle_hover_change))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, window, cx| {
                let dy = match event.delta {
                    ScrollDelta::Pixels(pixels) => f32::from(pixels.y),
                    ScrollDelta::Lines(lines) => {
                        let raw_lh = f32::from(window.line_height());
                        let line_px = if raw_lh.is_finite() {
                            raw_lh.clamp(16.0, 20.0)
                        } else {
                            18.0
                        };
                        (lines.y * line_px).clamp(-120.0, 120.0)
                    }
                };
                let abs_x = f32::from(event.position.x);
                if this.zoom_at(abs_x, dy) {
                    cx.stop_propagation();
                    this.clear_hover_without_notify(cx);
                    cx.notify();
                }
            }))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let prev = last_layout.get();
                        let cache_ref = PayoffCacheRef {
                            cache: render_cache_prepaint.as_ref(),
                            data_revision,
                            style_revision,
                            view_range_key: view_range_cache_key(view_range),
                            visibility_key,
                        };
                        let (layout, hits) = ensure_payoff_frame(
                            &legs_prepaint,
                            &params_prepaint,
                            &custom_curves_prepaint,
                            &style_prepaint,
                            view_range,
                            show_expiration,
                            show_theoretical,
                            summary.as_deref(),
                            cache_ref,
                            Some(text_cache_prepaint.as_ref()),
                            #[cfg(test)]
                            Some(&rebuild_counter),
                            bounds,
                            window,
                        );
                        last_layout.set(layout);
                        *legend_hits.borrow_mut() = hits;
                        let geom_changed = match (prev, layout) {
                            (Some(a), Some(b)) => a.plot != b.plot || a.x_axis != b.x_axis,
                            (Some(_), None) => true,
                            _ => false,
                        };
                        if geom_changed {
                            let weak = weak_for_sync.clone();
                            cx.defer(move |cx| {
                                let _ = weak.update(cx, |chart, cx| {
                                    if chart.drag.is_none() {
                                        chart.clear_hover(cx);
                                    }
                                });
                            });
                        }
                        window.insert_hitbox(bounds, HitboxBehavior::Normal)
                    },
                    move |bounds, hitbox, window, cx| {
                        let weak_for_move = weak_self.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Bubble {
                                let inside = hitbox.is_hovered_at(event.position, window);
                                let _ = weak_for_move.update(cx, |chart, cx| {
                                    chart.handle_mouse_move(event, inside, cx);
                                });
                            }
                        });
                        let weak_for_up = weak_self.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                                let _ = weak_for_up.update(cx, |chart, _| {
                                    chart.finish_drag();
                                });
                            }
                        });
                        paint_option_payoff_from_cache(
                            &params_paint,
                            &custom_curves_paint,
                            &reference_lines,
                            &style_paint,
                            show_expiration,
                            show_theoretical,
                            hover.as_ref(),
                            render_cache_paint.as_ref(),
                            Some(text_cache_paint.as_ref()),
                            bounds,
                            window,
                            cx,
                        );
                    },
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
    use gpui_kit::{AppContext as _, Entity, InputEvent as _, TestAppContext, point, size};

    fn sample_legs() -> Vec<PayoffLeg> {
        iron_condor(85.0, 0.55, 92.0, 1.85, 108.0, 1.75, 115.0, 0.50, 100.0)
    }

    #[test]
    fn bsm_put_call_parity_and_greeks_signs() {
        let (s, k, t, r, q, iv) = (100.0, 105.0, 0.25, 0.04, 0.01, 0.25);
        let (call_p, cg) = bsm_price_and_greeks(OptionRight::Call, s, k, t, r, q, iv);
        let (put_p, pg) = bsm_price_and_greeks(OptionRight::Put, s, k, t, r, q, iv);
        let parity = s * (-q * t).exp() - k * (-r * t).exp();
        assert!(
            ((call_p - put_p) - parity).abs() < 1e-10,
            "parity failed: C={call_p} P={put_p} parity={parity}"
        );
        assert!(call_p > 0.0 && put_p > 0.0);
        assert!((0.0..1.0).contains(&cg.delta));
        assert!(pg.delta < 0.0 && pg.delta > -1.0);
        assert!(cg.gamma > 0.0 && pg.gamma > 0.0);
        assert!((cg.gamma - pg.gamma).abs() < 1e-10);
        assert!(cg.vega > 0.0 && (cg.vega - pg.vega).abs() < 1e-10);
        assert!(cg.theta < 0.0 && pg.theta < 0.0);
        assert!(cg.rho > 0.0 && pg.rho < 0.0);

        // Analytical rho put-call parity: d(C - P)/dr = K * t * e^{-rt} (scaled by 0.01 per +1%).
        let rho_parity = k * t * (-r * t).exp() * 0.01;
        assert!(
            ((cg.rho - pg.rho) - rho_parity).abs() < 1e-10,
            "rho parity failed: C_rho={} P_rho={} expected_diff={rho_parity}",
            cg.rho,
            pg.rho
        );
        // Central finite-difference check on rho (within A&S 7.1.26 erf approximation tolerance).
        let dr = 1e-4;
        let (c_up, _) = bsm_price_and_greeks(OptionRight::Call, s, k, t, r + dr, q, iv);
        let (c_dn, _) = bsm_price_and_greeks(OptionRight::Call, s, k, t, r - dr, q, iv);
        let fd_rho = ((c_up - c_dn) / (2.0 * dr)) * 0.01;
        assert!(
            (cg.rho - fd_rho).abs() < 5e-6,
            "call rho finite diff mismatch: analytic={} fd={fd_rho}",
            cg.rho
        );

        // At expiry exact intrinsic limits (rho == 0).
        let (c_exp, cg_exp) =
            bsm_price_and_greeks(OptionRight::Call, 110.0, 100.0, 0.0, 0.04, 0.0, 0.25);
        let (p_exp, pg_exp) =
            bsm_price_and_greeks(OptionRight::Put, 90.0, 100.0, 0.0, 0.04, 0.0, 0.25);
        assert!((c_exp - 10.0).abs() < 1e-12);
        assert!((p_exp - 10.0).abs() < 1e-12);
        assert_eq!(cg_exp.rho, 0.0);
        assert_eq!(pg_exp.rho, 0.0);

        // Zero spot put rho limit.
        let (_, pg_zero) = bsm_price_and_greeks(OptionRight::Put, 0.0, k, t, r, q, iv);
        assert!((pg_zero.rho - (-k * t * (-r * t).exp() * 0.01)).abs() < 1e-10);
    }

    #[test]
    fn iv_shock_and_evaluate_payoff_scenarios_work_across_per_leg_overrides() {
        let legs = vec![
            PayoffLeg::call(100.0, 5.0, 1.0, 100.0).with_iv(0.30),
            PayoffLeg::put(95.0, 2.5, -1.0, 100.0),
        ];
        let base = PayoffEvalParams::new(100.0)
            .with_default_iv(0.25)
            .with_default_days_to_expiry(30.0);
        let shocked = base.clone().with_iv_shock(0.05);

        // Per-leg IV override (0.30 -> 0.35) AND default IV (0.25 -> 0.30) must both shift.
        let explicit_shifted_legs = vec![
            PayoffLeg::call(100.0, 5.0, 1.0, 100.0).with_iv(0.35),
            PayoffLeg::put(95.0, 2.5, -1.0, 100.0).with_iv(0.30),
        ];
        let s_shocked = compute_payoff_summary(&legs, &shocked).expect("shocked summary");
        let s_explicit =
            compute_payoff_summary(&explicit_shifted_legs, &base).expect("explicit summary");
        assert!(
            (s_shocked.spot_theoretical_pnl.unwrap() - s_explicit.spot_theoretical_pnl.unwrap())
                .abs()
                < 1e-9
        );
        assert!(
            (s_shocked.spot_greeks.unwrap().rho - s_explicit.spot_greeks.unwrap().rho).abs() < 1e-9
        );
        // Expected-move band widens with positive iv_shock.
        let s_base = compute_payoff_summary(&legs, &base).expect("base summary");
        let (b_lo, b_hi) = s_base.expected_move_1sd.unwrap();
        let (sh_lo, sh_hi) = s_shocked.expected_move_1sd.unwrap();
        assert!(sh_hi - sh_lo > b_hi - b_lo);

        // Large negative iv_shock clamps effective IV to 0.0 cleanly (no NaN/Inf).
        let crushed = base.clone().with_iv_shock(-1.0);
        let s_crushed = compute_payoff_summary(&legs, &crushed).expect("crushed ok");
        assert!(s_crushed.spot_theoretical_pnl.unwrap().is_finite());
        assert!(s_crushed.expected_move_1sd.is_none());

        // Non-finite iv_shock fails validation.
        assert!(base.clone().with_iv_shock(f64::NAN).validate().is_err());

        // Batch scenario stress evaluation.
        let shocks = [-0.10, -0.05, 0.0, 0.05, 0.10, -1.5];
        let scenarios = evaluate_payoff_scenarios(&legs, &shocked, &shocks).expect("scenarios");
        assert_eq!(scenarios.len(), shocks.len());
        assert!((scenarios[0].underlying_price - 90.0).abs() < 1e-12);
        assert!((scenarios[2].underlying_price - 100.0).abs() < 1e-12);
        assert!(
            (scenarios[2].theoretical_pnl - s_shocked.spot_theoretical_pnl.unwrap()).abs() < 1e-9
        );
        assert_eq!(scenarios[5].underlying_price, 0.0);
        assert!(scenarios[5].theoretical_pnl.is_finite());

        // Non-finite shock rejects atomically.
        assert!(evaluate_payoff_scenarios(&legs, &base, &[0.0, f64::INFINITY]).is_err());

        #[cfg(feature = "serde")]
        {
            // Legacy JSON without `rho` deserializes cleanly with `rho == 0.0`.
            let legacy = r#"{"delta":0.5,"gamma":0.02,"theta":-0.1,"vega":0.15}"#;
            let g: OptionGreeks = serde_json::from_str(legacy).expect("legacy greeks");
            assert_eq!(g.rho, 0.0);
            assert_eq!(g.delta, 0.5);
        }
    }

    #[test]
    fn payoff_summary_breakevens_limits_and_calendar_legs() {
        let params = PayoffEvalParams::new(100.0)
            .with_default_iv(0.28)
            .with_default_days_to_expiry(30.0)
            .with_fee_offset(-5.20);

        // Iron condor: 2 breakevens, finite max profit and finite max loss.
        let ic = iron_condor(85.0, 0.55, 92.0, 1.85, 108.0, 1.75, 115.0, 0.50, 100.0);
        let s = compute_payoff_summary(&ic, &params).expect("valid");
        assert_eq!(s.breakevens.len(), 2);
        assert!(matches!(s.max_profit, PayoffLimit::Finite(_)));
        assert!(matches!(s.max_loss, PayoffLimit::Finite(_)));

        // Long call: 1 breakeven, Unlimited max profit, finite max loss.
        let lc = long_call(100.0, 5.0, 100.0);
        let s_lc = compute_payoff_summary(&lc, &params).expect("valid");
        assert_eq!(s_lc.breakevens.len(), 1);
        assert!(matches!(s_lc.max_profit, PayoffLimit::Unlimited));
        assert!(matches!(s_lc.max_loss, PayoffLimit::Finite(_)));

        // Short call: Unlimited max loss.
        let sc = vec![PayoffLeg::call(100.0, 5.0, -1.0, 100.0)];
        let s_sc = compute_payoff_summary(&sc, &params).expect("valid");
        assert!(matches!(s_sc.max_loss, PayoffLimit::Unlimited));

        // Spread: default_price_range focuses tightly around spot, strikes, breakevens, and ±1σ.
        let bs = bull_call_spread(95.0, 7.60, 108.0, 1.90, 100.0);
        let s_bs = compute_payoff_summary(&bs, &params).expect("valid");
        assert_eq!(s_bs.breakevens.len(), 1);
        let expected_be = 95.0 + (7.60 - 1.90) + 5.20 / 100.0;
        assert!((s_bs.breakevens[0] - expected_be).abs() < 1e-9);
        let (r_lo, r_hi) = default_price_range(&bs, &params, &s_bs);
        assert!(
            r_lo > 88.0 && r_hi < 114.0,
            "spread default range should stay focused near strikes/BE/±1σ, got ({r_lo}, {r_hi})"
        );

        // Per-leg calendar DTE: theoretical curve uses nearest leg dte.
        let cal = vec![
            PayoffLeg::call(100.0, 4.5, 1.0, 100.0).with_days_to_expiry(10.0),
            PayoffLeg::call(105.0, 5.5, -1.0, 100.0).with_days_to_expiry(40.0),
        ];
        assert!(has_remaining_time(&cal, &params));
        let curve = sample_payoff_curve(&cal, &params, "T+5", 5.0, LineStyle::default())
            .expect("valid curve");
        assert_eq!(curve.points.len(), params.sample_count);
    }

    #[test]
    fn payoff_summary_handles_empty_flat_zero_and_invalid_inputs() {
        let params = PayoffEvalParams::new(100.0);
        let empty = compute_payoff_summary(&[], &params).expect("empty ok");
        assert!(empty.breakevens.is_empty());

        // Identical long+short call cancels to zero P&L: flat-zero segment skipped.
        let cancel = vec![
            PayoffLeg::call(100.0, 0.0, 1.0, 100.0),
            PayoffLeg::call(100.0, 0.0, -1.0, 100.0),
        ];
        let s_cancel = compute_payoff_summary(&cancel, &params).expect("cancel ok");
        assert_eq!(s_cancel.spot_expiration_pnl, 0.0);

        // Invalid params / leg fail atomically.
        assert!(PayoffEvalParams::new(0.0).validate().is_err());
        assert!(
            PayoffEvalParams::new(100.0)
                .with_sample_count(1)
                .validate()
                .is_err()
        );
        assert!(PayoffLeg::call(0.0, 1.0, 1.0, 100.0).validate().is_err());
        assert!(
            PayoffLeg::call(100.0, 1.0, 1.0, 100.0)
                .with_iv(f64::NAN)
                .validate()
                .is_err()
        );
        assert!(
            OptionPayoffStyle::dark()
                .with_padding_fraction(0.6)
                .validate()
                .is_err()
        );
    }

    #[gpui_kit::test]
    fn headless_payoff_hover_caches_renders_and_zoom_pan_reset(cx: &mut TestAppContext) {
        struct Host {
            chart: Entity<OptionPayoffChart>,
        }
        impl Render for Host {
            fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
                div().size_full().child(self.chart.clone())
            }
        }
        let legs = sample_legs();
        let params = PayoffEvalParams::new(100.0).with_sample_count(120);
        let chart_slot: Rc<RefCell<Option<Entity<OptionPayoffChart>>>> =
            Rc::new(RefCell::new(None));
        let slot_init = Rc::clone(&chart_slot);
        let win = cx.open_window(size(px(760.0), px(460.0)), |_w, cx| {
            let chart =
                cx.new(|cx| OptionPayoffChart::new(legs, params, OptionPayoffStyle::dark(), cx));
            *slot_init.borrow_mut() = Some(chart.clone());
            Host { chart }
        });
        let chart = chart_slot.borrow().clone().expect("chart");
        cx.update_window(win.into(), |_, window, cx| {
            window.render_frame(cx);
            let rebuilds_after_first = chart.read(cx).render_rebuild_count.get();
            assert_eq!(rebuilds_after_first, 1);

            // Multiple hover moves reuse cached prepared frame (no BSM/summary rebuild).
            for x in (200..640).step_by(40) {
                window.pointer_move(point(px(x as f32), px(220.0)), None, cx);
                window.render_frame(cx);
            }
            assert_eq!(
                chart.read(cx).render_rebuild_count.get(),
                rebuilds_after_first
            );
            assert!(chart.read(cx).hover_info().is_some());

            // Wheel zoom changes view range, invalidates cache once, and clears stale hover.
            window.dispatch_event(
                ScrollEvent {
                    position: point(px(420.0), px(220.0)),
                    delta: gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    modifiers: window.modifiers(),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            assert!(chart.read(cx).view_range().is_some());
            assert!(
                chart.read(cx).hover_info().is_none(),
                "zoom must clear stale hover"
            );
            assert_eq!(
                chart.read(cx).render_rebuild_count.get(),
                rebuilds_after_first + 1
            );

            // Explicit price_range update in try_set_eval_params overrides manual zoom.
            chart
                .update(cx, |c, cx| {
                    c.try_set_eval_params(
                        PayoffEvalParams::new(100.0)
                            .with_sample_count(120)
                            .with_price_range(Some((70.0, 130.0))),
                        cx,
                    )
                })
                .expect("valid params");
            assert!(chart.read(cx).view_range().is_none());

            // Zoom again, hover, then double-click resets view range and clears hover.
            window.render_frame(cx);
            window.dispatch_event(
                ScrollEvent {
                    position: point(px(420.0), px(220.0)),
                    delta: gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
                    modifiers: window.modifiers(),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            assert!(chart.read(cx).view_range().is_some());
            window.pointer_move(point(px(420.0), px(220.0)), None, cx);
            window.render_frame(cx);
            assert!(chart.read(cx).hover_info().is_some());

            let dbl_click = gpui_kit::MouseDownEvent {
                position: point(px(420.0), px(220.0)),
                button: MouseButton::Left,
                click_count: 2,
                ..Default::default()
            };
            window.dispatch_event(dbl_click.to_platform_input(), cx);
            window.render_frame(cx);
            assert!(chart.read(cx).view_range().is_none());
            assert!(
                chart.read(cx).hover_info().is_none(),
                "double-click reset must clear stale hover"
            );

            // Legend toggle flips expiration visibility and clears hover.
            window.pointer_move(point(px(420.0), px(220.0)), None, cx);
            window.render_frame(cx);
            assert!(chart.read(cx).hover_info().is_some());
            assert!(chart.update(cx, |c, cx| c.toggle_curve_visible("Expiration", cx)));
            assert!(
                chart.read(cx).hover_info().is_none(),
                "legend toggle must clear stale hover"
            );

            // Custom curve outside its X domain must not produce phantom hover entries.
            chart.update(cx, |c, cx| {
                c.set_custom_curves(
                    vec![PayoffCurve::new(
                        "Narrow",
                        vec![(98.0, 50.0), (102.0, 60.0)],
                        LineStyle::default(),
                    )],
                    cx,
                );
            });
            window.render_frame(cx);
            // Hover near the far left of the [70, 130] plot (well below 98.0).
            window.pointer_move(point(px(80.0), px(220.0)), None, cx);
            window.render_frame(cx);
            let h = chart.read(cx).hover_info().cloned().expect("hovered");
            assert!(
                !h.curve_pnls.iter().any(|(lbl, _)| lbl == "Narrow"),
                "custom curve must not clamp outside its X domain: {:?}",
                h.curve_pnls
            );

            // Switching through all 6 PayoffPlotMetric tabs renders and hovers cleanly.
            for metric in [
                PayoffPlotMetric::Delta,
                PayoffPlotMetric::Gamma,
                PayoffPlotMetric::Vega,
                PayoffPlotMetric::Theta,
                PayoffPlotMetric::Rho,
                PayoffPlotMetric::Pnl,
            ] {
                chart.update(cx, |c, cx| c.set_plot_metric(metric, cx));
                assert_eq!(chart.read(cx).plot_metric(), metric);
                assert!(chart.read(cx).hover_info().is_none());
                window.render_frame(cx);
                window.pointer_move(point(px(360.0), px(220.0)), None, cx);
                window.render_frame(cx);
                let h = chart.read(cx).hover_info().cloned().expect("hovered");
                assert!(h.greeks.is_some());
            }

            // Invalid style update rejects atomically.
            assert!(
                chart
                    .update(cx, |c, cx| {
                        c.try_set_style(OptionPayoffStyle::dark().with_font_size(-1.0), cx)
                    })
                    .is_err()
            );
        })
        .expect("headless payoff entity assertions");
    }

    #[gpui_kit::test]
    fn headless_payoff_invalid_params_or_legs_paint_zero_quads(cx: &mut TestAppContext) {
        let bad_params_win = cx.open_window(size(px(320.0), px(200.0)), |_w, cx| {
            OptionPayoffChart::new(
                sample_legs(),
                PayoffEvalParams::new(-10.0),
                OptionPayoffStyle::dark(),
                cx,
            )
        });
        cx.update_window(bad_params_win.into(), |_, window, cx| {
            let _ = window.draw(cx);
            assert!(window.painted_quads().is_empty());
        })
        .expect("invalid params zero quads");

        let bad_legs_win = cx.open_window(size(px(320.0), px(200.0)), |_w, cx| {
            OptionPayoffChart::new(
                vec![PayoffLeg::call(-50.0, 2.0, 1.0, 100.0)],
                PayoffEvalParams::new(100.0),
                OptionPayoffStyle::dark(),
                cx,
            )
        });
        cx.update_window(bad_legs_win.into(), |_, window, cx| {
            let _ = window.draw(cx);
            assert!(window.painted_quads().is_empty());
        })
        .expect("invalid legs zero quads");
    }

    #[gpui_kit::test]
    fn drag_outside_bounds_continues_panning_and_release_outside_clears_drag(
        cx: &mut TestAppContext,
    ) {
        let chart_slot: Rc<RefCell<Option<Entity<OptionPayoffChart>>>> =
            Rc::new(RefCell::new(None));
        let chart_slot_init = Rc::clone(&chart_slot);
        let window = cx.open_window(size(px(640.0), px(360.0)), move |_w, cx| {
            let chart = cx.new(|cx| {
                OptionPayoffChart::new(
                    sample_legs(),
                    PayoffEvalParams::new(100.0).with_default_days_to_expiry(30.0),
                    OptionPayoffStyle::dark(),
                    cx,
                )
            });
            *chart_slot_init.borrow_mut() = Some(chart.clone());
            struct PayoffHost {
                chart: Entity<OptionPayoffChart>,
            }
            impl Render for PayoffHost {
                fn render(
                    &mut self,
                    _window: &mut Window,
                    _cx: &mut Context<Self>,
                ) -> impl IntoElement {
                    div().size_full().child(self.chart.clone())
                }
            }
            PayoffHost { chart }
        });
        let chart = chart_slot.borrow().clone().expect("chart");

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(chart.read(cx).view_range().is_none());

            // Press inside plot, drag well past the right window boundary.
            let p_start = point(px(300.0), px(200.0));
            let p_outside = point(px(720.0), px(200.0));
            window.pointer_down(p_start, MouseButton::Left, cx);
            window.pointer_move(p_outside, Some(MouseButton::Left), cx);
            window.render_frame(cx);

            let panned = chart
                .read(cx)
                .view_range()
                .expect("dragging outside widget bounds must continue panning");

            // Release outside widget bounds -> drag must clear cleanly.
            window.pointer_up(p_outside, MouseButton::Left, cx);
            window.render_frame(cx);
            assert!(
                chart.read(cx).drag.is_none(),
                "releasing outside widget must clear drag state"
            );

            // Re-entering with left button held must NOT jump back to the stale drag origin.
            window.pointer_move(point(px(220.0), px(200.0)), Some(MouseButton::Left), cx);
            window.render_frame(cx);
            assert_eq!(
                chart.read(cx).view_range(),
                Some(panned),
                "stale drag state must not hijack subsequent mouse moves"
            );
        })
        .expect("drag outside bounds test");
    }
}

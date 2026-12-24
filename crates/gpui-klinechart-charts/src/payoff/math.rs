//! Pure mathematical pricing, Greeks, breakeven, expected-move, probability
//! of profit, and multi-leg strategy helpers for option payoff analysis.

use gpui_klinechart::LineStyle;

use super::{
    OptionGreeks, OptionRight, PayoffCurve, PayoffEvalParams, PayoffLeg, PayoffLimit,
    PayoffScenarioPoint, PayoffSummary,
};
use crate::ChartsError;

const INV_SQRT_2PI: f64 = 0.398_942_280_401_432_7;
const DAYS_PER_YEAR: f64 = 365.0;
const SLOPE_EPS: f64 = 1e-12;
const DEFAULT_FALLBACK_SPAN_FRAC: f64 = 0.24;
const AUTO_RANGE_PAD_FRAC: f64 = 0.08;

/// Abramowitz–Stegun 7.1.26 approximation for `erf(x)` (max error `<= 1.5e-7`).
#[inline]
fn erf(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x.is_infinite() {
        return x.signum();
    }
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let ax = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * ax);
    let poly = ((((1.061_405_429 * t - 1.453_152_027) * t) + 1.421_413_741) * t - 0.284_496_736)
        * t
        + 0.254_829_592;
    let y = 1.0 - poly * t * (-ax * ax).exp();
    sign * y
}

/// Standard normal cumulative distribution function `Φ(x)`.
#[inline]
pub(super) fn norm_cdf(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x <= -8.5 {
        return 0.0;
    }
    if x >= 8.5 {
        return 1.0;
    }
    (0.5 * (1.0 + erf(x * std::f64::consts::FRAC_1_SQRT_2))).clamp(0.0, 1.0)
}

/// Standard normal probability density function `φ(x)`.
#[inline]
fn norm_pdf(x: f64) -> f64 {
    if !x.is_finite() {
        return 0.0;
    }
    (-0.5 * x * x).exp() * INV_SQRT_2PI
}

#[inline]
fn finite_or_zero(value: f64) -> f64 {
    if value.is_finite() { value } else { 0.0 }
}

/// Computes exact expiration P&L for `legs` at underlying settlement `price`,
/// adding `fee_offset` directly to the sum (pass a negative value for fees).
///
/// Negative `price` inputs are clamped to `0.0`.
#[must_use]
pub fn expiration_pnl_at(legs: &[PayoffLeg], price: f64, fee_offset: f64) -> f64 {
    let p = if price.is_finite() {
        price.max(0.0)
    } else {
        0.0
    };
    let mut total = finite_or_zero(fee_offset);
    for leg in legs {
        let contrib = match *leg {
            PayoffLeg::Option {
                right,
                strike,
                premium,
                quantity,
                multiplier,
                ..
            } => {
                let intrinsic = match right {
                    OptionRight::Call => (p - strike).max(0.0),
                    OptionRight::Put => (strike - p).max(0.0),
                };
                (intrinsic - premium) * quantity * multiplier
            }
            PayoffLeg::Underlying {
                entry_price,
                quantity,
                multiplier,
            } => (p - entry_price) * quantity * multiplier,
        };
        if contrib.is_finite() {
            total += contrib;
        }
    }
    finite_or_zero(total)
}

/// Computes the Black–Scholes–Merton European option price and Greeks for one
/// unit of notional (`multiplier = 1.0`).
///
/// Units:
/// - `delta`: price change per `+1.0` underlying move
/// - `gamma`: delta change per `+1.0` underlying move
/// - `theta`: daily time decay per calendar day (`annual_theta / 365.0`)
/// - `vega`: price change per `+1%` (`+0.01`) implied volatility point
/// - `rho`: price change per `+1%` (`+0.01`) risk-free interest rate shift
///
/// Returns exact discounted intrinsic limits when `t_years <= 0.0` or
/// `iv <= 0.0`, and guards non-positive `spot`, non-positive `strike`, and
/// non-finite inputs without returning `NaN` or `Inf`.
#[must_use]
pub fn bsm_price_and_greeks(
    right: OptionRight,
    spot: f64,
    strike: f64,
    t_years: f64,
    r: f64,
    q: f64,
    iv: f64,
) -> (f64, OptionGreeks) {
    if !spot.is_finite()
        || !strike.is_finite()
        || !t_years.is_finite()
        || !r.is_finite()
        || !q.is_finite()
        || !iv.is_finite()
        || strike <= 0.0
    {
        return (0.0, OptionGreeks::default());
    }

    if t_years <= 0.0 {
        let s = spot.max(0.0);
        return match right {
            OptionRight::Call => {
                let price = (s - strike).max(0.0);
                let delta = if s > strike {
                    1.0
                } else if (s - strike).abs() <= 1e-12 * strike.max(1.0) {
                    0.5
                } else {
                    0.0
                };
                (
                    price,
                    OptionGreeks {
                        delta,
                        gamma: 0.0,
                        theta: 0.0,
                        vega: 0.0,
                        rho: 0.0,
                    },
                )
            }
            OptionRight::Put => {
                let price = (strike - s).max(0.0);
                let delta = if s < strike {
                    -1.0
                } else if (s - strike).abs() <= 1e-12 * strike.max(1.0) {
                    -0.5
                } else {
                    0.0
                };
                (
                    price,
                    OptionGreeks {
                        delta,
                        gamma: 0.0,
                        theta: 0.0,
                        vega: 0.0,
                        rho: 0.0,
                    },
                )
            }
        };
    }

    let disc_q = (-q * t_years).exp();
    let disc_r = (-r * t_years).exp();
    if !disc_q.is_finite() || !disc_r.is_finite() {
        return (0.0, OptionGreeks::default());
    }

    if spot <= 0.0 {
        return match right {
            OptionRight::Call => (0.0, OptionGreeks::default()),
            OptionRight::Put => (
                finite_or_zero(strike * disc_r),
                OptionGreeks {
                    delta: finite_or_zero(-disc_q),
                    gamma: 0.0,
                    theta: 0.0,
                    vega: 0.0,
                    rho: finite_or_zero(-strike * t_years * disc_r * 0.01),
                },
            ),
        };
    }

    let sqrt_t = t_years.sqrt();
    let sigma_sqrt_t = iv * sqrt_t;
    if iv <= 0.0 || !sigma_sqrt_t.is_finite() || sigma_sqrt_t <= 1e-12 {
        let s_disc = spot * disc_q;
        let k_disc = strike * disc_r;
        let diff = s_disc - k_disc;
        let tol = 1e-12 * k_disc.max(1.0);
        return match right {
            OptionRight::Call => {
                let price = diff.max(0.0);
                let (delta, rho) = if diff > tol {
                    (disc_q, strike * t_years * disc_r * 0.01)
                } else if diff.abs() <= tol {
                    (0.5 * disc_q, 0.5 * strike * t_years * disc_r * 0.01)
                } else {
                    (0.0, 0.0)
                };
                (
                    finite_or_zero(price),
                    OptionGreeks {
                        delta: finite_or_zero(delta),
                        gamma: 0.0,
                        theta: 0.0,
                        vega: 0.0,
                        rho: finite_or_zero(rho),
                    },
                )
            }
            OptionRight::Put => {
                let price = (-diff).max(0.0);
                let (delta, rho) = if diff < -tol {
                    (-disc_q, -strike * t_years * disc_r * 0.01)
                } else if diff.abs() <= tol {
                    (-0.5 * disc_q, -0.5 * strike * t_years * disc_r * 0.01)
                } else {
                    (0.0, 0.0)
                };
                (
                    finite_or_zero(price),
                    OptionGreeks {
                        delta: finite_or_zero(delta),
                        gamma: 0.0,
                        theta: 0.0,
                        vega: 0.0,
                        rho: finite_or_zero(rho),
                    },
                )
            }
        };
    }

    let d1 = ((spot / strike).ln() + (r - q + 0.5 * iv * iv) * t_years) / sigma_sqrt_t;
    let d2 = d1 - sigma_sqrt_t;
    let pdf_d1 = norm_pdf(d1);
    let nd1 = norm_cdf(d1);
    let nd2 = norm_cdf(d2);

    let (price, delta, theta_annual, rho) = match right {
        OptionRight::Call => {
            let p = (spot * disc_q * nd1 - strike * disc_r * nd2).max(0.0);
            let d = disc_q * nd1;
            let th = -(spot * disc_q * pdf_d1 * iv) / (2.0 * sqrt_t) - r * strike * disc_r * nd2
                + q * spot * disc_q * nd1;
            let rh = strike * t_years * disc_r * nd2 * 0.01;
            (p, d, th, rh)
        }
        OptionRight::Put => {
            let nmd1 = norm_cdf(-d1);
            let nmd2 = norm_cdf(-d2);
            let p = (strike * disc_r * nmd2 - spot * disc_q * nmd1).max(0.0);
            let d = -disc_q * nmd1;
            let th = -(spot * disc_q * pdf_d1 * iv) / (2.0 * sqrt_t) + r * strike * disc_r * nmd2
                - q * spot * disc_q * nmd1;
            let rh = -strike * t_years * disc_r * nmd2 * 0.01;
            (p, d, th, rh)
        }
    };

    let gamma = disc_q * pdf_d1 / (spot * sigma_sqrt_t);
    let theta = theta_annual / DAYS_PER_YEAR;
    let vega = spot * disc_q * pdf_d1 * sqrt_t * 0.01;

    (
        finite_or_zero(price),
        OptionGreeks {
            delta: finite_or_zero(delta),
            gamma: finite_or_zero(gamma),
            theta: finite_or_zero(theta),
            vega: finite_or_zero(vega),
            rho: finite_or_zero(rho),
        },
    )
}

/// Evaluates portfolio theoretical P&L and aggregate Greeks at `price` and
/// `eval_days_elapsed` elapsed calendar days.
pub(super) fn theoretical_pnl_and_greeks_at(
    legs: &[PayoffLeg],
    params: &PayoffEvalParams,
    price: f64,
    eval_days_elapsed: f64,
) -> (f64, OptionGreeks) {
    let mut pnl = finite_or_zero(params.fee_offset);
    let mut greeks = OptionGreeks::default();
    let p = if price.is_finite() {
        price.max(0.0)
    } else {
        0.0
    };
    let elapsed = if eval_days_elapsed.is_finite() {
        eval_days_elapsed.max(0.0)
    } else {
        0.0
    };

    for leg in legs {
        match *leg {
            PayoffLeg::Option {
                right,
                strike,
                premium,
                quantity,
                multiplier,
                iv,
                days_to_expiry,
            } => {
                let leg_iv = (iv.unwrap_or(params.default_iv) + params.iv_shock).max(0.0);
                let leg_dte = days_to_expiry.unwrap_or(params.default_days_to_expiry);
                let rem_t = (leg_dte - elapsed).max(0.0) / DAYS_PER_YEAR;
                let (theo, g) = bsm_price_and_greeks(
                    right,
                    p,
                    strike,
                    rem_t,
                    params.risk_free_rate,
                    params.dividend_yield,
                    leg_iv,
                );
                let scale = quantity * multiplier;
                if scale.is_finite() {
                    pnl += finite_or_zero((theo - premium) * scale);
                    greeks.delta += finite_or_zero(g.delta * scale);
                    greeks.gamma += finite_or_zero(g.gamma * scale);
                    greeks.theta += finite_or_zero(g.theta * scale);
                    greeks.vega += finite_or_zero(g.vega * scale);
                    greeks.rho += finite_or_zero(g.rho * scale);
                }
            }
            PayoffLeg::Underlying {
                entry_price,
                quantity,
                multiplier,
            } => {
                let scale = quantity * multiplier;
                if scale.is_finite() {
                    pnl += finite_or_zero((p - entry_price) * scale);
                    greeks.delta += finite_or_zero(scale);
                }
            }
        }
    }
    (finite_or_zero(pnl), greeks)
}

/// Returns sorted, deduplicated breakpoints starting with `0.0` and including
/// every positive finite option strike.
pub(super) fn collect_breakpoints(legs: &[PayoffLeg]) -> Vec<f64> {
    let mut pts = Vec::with_capacity(legs.len() + 1);
    pts.push(0.0);
    for leg in legs {
        if let PayoffLeg::Option { strike, .. } = *leg
            && strike.is_finite()
            && strike > 0.0
        {
            pts.push(strike);
        }
    }
    pts.sort_by(f64::total_cmp);
    let mut deduped: Vec<f64> = Vec::with_capacity(pts.len());
    for x in pts {
        if let Some(&prev) = deduped.last() {
            let tol = 1e-9 * prev.abs().max(x.abs()).max(1.0);
            if (x - prev).abs() <= tol {
                continue;
            }
        }
        deduped.push(x);
    }
    deduped
}

fn effective_horizon_years(legs: &[PayoffLeg], params: &PayoffEvalParams) -> f64 {
    let min_leg_dte = legs
        .iter()
        .filter_map(|leg| match *leg {
            PayoffLeg::Option { days_to_expiry, .. } => days_to_expiry,
            PayoffLeg::Underlying { .. } => None,
        })
        .fold(None::<f64>, |acc, d| match acc {
            Some(cur) => Some(cur.min(d)),
            None => Some(d),
        });
    let base_dte = min_leg_dte.unwrap_or(params.default_days_to_expiry);
    (base_dte - params.eval_days_elapsed).max(0.0) / DAYS_PER_YEAR
}

fn leg_scale_ref(legs: &[PayoffLeg]) -> f64 {
    let mut scale = 1.0_f64;
    for leg in legs {
        let s = match *leg {
            PayoffLeg::Option {
                strike,
                premium,
                quantity,
                multiplier,
                ..
            } => (strike + premium) * quantity.abs() * multiplier,
            PayoffLeg::Underlying {
                entry_price,
                quantity,
                multiplier,
            } => entry_price * quantity.abs() * multiplier,
        };
        if s.is_finite() {
            scale = scale.max(s);
        }
    }
    scale
}

/// Computes exact analytical breakevens, max profit/loss, lognormal expected
/// move bands, analytical probability of profit, and spot T+0 PnL/Greeks.
///
/// # Errors
///
/// Returns [`ChartsError`] if any leg or `params` fails validation.
pub fn compute_payoff_summary(
    legs: &[PayoffLeg],
    params: &PayoffEvalParams,
) -> Result<PayoffSummary, ChartsError> {
    params.validate()?;
    for leg in legs {
        leg.validate()?;
    }

    let spot_expiration_pnl = expiration_pnl_at(legs, params.spot, params.fee_offset);
    if legs.is_empty() {
        return Ok(PayoffSummary {
            breakevens: Vec::new(),
            max_profit: PayoffLimit::Finite(params.fee_offset),
            max_loss: PayoffLimit::Finite(params.fee_offset),
            probability_of_profit: None,
            spot_expiration_pnl,
            spot_theoretical_pnl: None,
            spot_greeks: None,
            expected_move_1sd: None,
            expected_move_2sd: None,
        });
    }

    let breakpoints = collect_breakpoints(legs);
    let y_tol = 1e-10 * leg_scale_ref(legs).max(1.0);

    // Right-tail slope as S -> +infinity.
    let mut slope_inf = 0.0_f64;
    for leg in legs {
        match *leg {
            PayoffLeg::Option {
                right: OptionRight::Call,
                quantity,
                multiplier,
                ..
            }
            | PayoffLeg::Underlying {
                quantity,
                multiplier,
                ..
            } => {
                slope_inf += quantity * multiplier;
            }
            PayoffLeg::Option {
                right: OptionRight::Put,
                ..
            } => {}
        }
    }

    let mut max_p = f64::NEG_INFINITY;
    let mut min_p = f64::INFINITY;
    let mut bp_values = Vec::with_capacity(breakpoints.len());
    for &x in &breakpoints {
        let y = expiration_pnl_at(legs, x, params.fee_offset);
        max_p = max_p.max(y);
        min_p = min_p.min(y);
        bp_values.push(y);
    }

    let mut raw_breakevens: Vec<f64> = Vec::new();
    for pair in breakpoints.windows(2).zip(bp_values.windows(2)) {
        let (a, b) = (pair.0[0], pair.0[1]);
        let (ya, yb) = (pair.1[0], pair.1[1]);
        let a_zero = ya.abs() <= y_tol;
        let b_zero = yb.abs() <= y_tol;

        if a_zero && b_zero {
            // Flat-zero segment: skip cleanly.
            continue;
        }
        if (ya < -y_tol && yb > y_tol) || (ya > y_tol && yb < -y_tol) {
            let root = a + (b - a) * (-ya / (yb - ya));
            if root.is_finite() {
                raw_breakevens.push(root);
            }
        } else if a_zero {
            raw_breakevens.push(a);
        } else if b_zero {
            raw_breakevens.push(b);
        }
    }

    let x_last = *breakpoints.last().unwrap_or(&0.0);
    let y_last = *bp_values.last().unwrap_or(&0.0);
    if slope_inf.abs() > SLOPE_EPS {
        if (y_last < -y_tol && slope_inf > 0.0) || (y_last > y_tol && slope_inf < 0.0) {
            let root = x_last - y_last / slope_inf;
            if root.is_finite() && root > x_last {
                raw_breakevens.push(root);
            }
        } else if y_last.abs() <= y_tol {
            raw_breakevens.push(x_last);
        }
    }

    raw_breakevens.sort_by(f64::total_cmp);
    let mut breakevens: Vec<f64> = Vec::with_capacity(raw_breakevens.len());
    for root in raw_breakevens {
        if let Some(&prev) = breakevens.last() {
            let tol = 1e-6 * root.abs().max(1.0);
            if (root - prev).abs() <= tol {
                continue;
            }
        }
        breakevens.push(if root.abs() <= 1e-12 { 0.0 } else { root });
    }

    let max_profit = if slope_inf > SLOPE_EPS {
        PayoffLimit::Unlimited
    } else {
        PayoffLimit::Finite(finite_or_zero(max_p))
    };
    let max_loss = if slope_inf < -SLOPE_EPS {
        PayoffLimit::Unlimited
    } else {
        PayoffLimit::Finite(finite_or_zero(min_p))
    };

    let t_eff = effective_horizon_years(legs, params);
    let iv = (params.default_iv + params.iv_shock).max(0.0);
    let (expected_move_1sd, expected_move_2sd, probability_of_profit) =
        if t_eff > 0.0 && iv > 0.0 && params.spot > 0.0 {
            let sigma = iv * t_eff.sqrt();
            let mu = (params.risk_free_rate - params.dividend_yield - 0.5 * iv * iv) * t_eff;
            let em1 = {
                let lo = params.spot * (mu - sigma).exp();
                let hi = params.spot * (mu + sigma).exp();
                (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
            };
            let em2 = {
                let lo = params.spot * (mu - 2.0 * sigma).exp();
                let hi = params.spot * (mu + 2.0 * sigma).exp();
                (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
            };

            let pop = if sigma.is_finite() && sigma > 1e-12 && mu.is_finite() {
                let cdf_price = |price: f64| -> f64 {
                    if price <= 0.0 {
                        0.0
                    } else if price.is_infinite() {
                        1.0
                    } else {
                        let z = ((price / params.spot).ln() - mu) / sigma;
                        norm_cdf(z)
                    }
                };
                let mut edges = Vec::with_capacity(breakevens.len() + 2);
                edges.push(0.0);
                for &be in &breakevens {
                    if be > 0.0 {
                        edges.push(be);
                    }
                }
                edges.push(f64::INFINITY);

                let mut prob = 0.0_f64;
                for pair in edges.windows(2) {
                    let lo = pair[0];
                    let hi = pair[1];
                    let test_price = if hi.is_finite() {
                        0.5 * (lo + hi)
                    } else {
                        lo.max(x_last).max(params.spot) * 1.5 + 1.0
                    };
                    if expiration_pnl_at(legs, test_price, params.fee_offset) > y_tol {
                        prob += (cdf_price(hi) - cdf_price(lo)).max(0.0);
                    }
                }
                Some(prob.clamp(0.0, 1.0))
            } else {
                None
            };
            (em1, em2, pop)
        } else {
            (None, None, None)
        };

    let (spot_theo, spot_greeks) =
        theoretical_pnl_and_greeks_at(legs, params, params.spot, params.eval_days_elapsed);

    Ok(PayoffSummary {
        breakevens,
        max_profit,
        max_loss,
        probability_of_profit,
        spot_expiration_pnl,
        spot_theoretical_pnl: Some(spot_theo),
        spot_greeks: Some(spot_greeks),
        expected_move_1sd,
        expected_move_2sd,
    })
}

/// Computes an automatic underlying price domain focused tightly around `spot`,
/// option strikes, breakevens, and `±1σ` expected-move bounds, guaranteed
/// non-negative and strictly ordered (`min < max`).
///
/// Outer tails (such as `±2σ` bands) remain accessible by zooming out or via
/// [`PayoffEvalParams::price_range`].
#[must_use]
pub fn default_price_range(
    legs: &[PayoffLeg],
    params: &PayoffEvalParams,
    summary: &PayoffSummary,
) -> (f64, f64) {
    let spot = if params.spot.is_finite() && params.spot > 0.0 {
        params.spot
    } else {
        100.0
    };
    let mut lo = spot;
    let mut hi = spot;
    let mut include = |x: f64| {
        if x.is_finite() && x >= 0.0 {
            lo = lo.min(x);
            hi = hi.max(x);
        }
    };

    for leg in legs {
        match *leg {
            PayoffLeg::Option { strike, .. } => include(strike),
            PayoffLeg::Underlying { entry_price, .. } => {
                if entry_price > 0.0 {
                    include(entry_price);
                }
            }
        }
    }
    for &be in &summary.breakevens {
        include(be);
    }
    if let Some((e_lo, e_hi)) = summary.expected_move_1sd {
        include(e_lo);
        include(e_hi);
    }

    let raw_span = hi - lo;
    if !raw_span.is_finite() || raw_span < spot * 0.08 {
        let center = if lo.is_finite() && hi.is_finite() && hi > lo {
            0.5 * (lo + hi)
        } else {
            spot
        };
        let half = (spot * DEFAULT_FALLBACK_SPAN_FRAC * 0.5).max(1.0);
        return ((center - half).max(0.0), center + half);
    }

    let pad = raw_span * AUTO_RANGE_PAD_FRAC;
    let out_lo = (lo - pad).max(0.0);
    let out_hi = hi + pad;
    if out_hi > out_lo && out_lo.is_finite() && out_hi.is_finite() {
        (out_lo, out_hi)
    } else {
        (0.0, spot * 2.0)
    }
}

/// Samples a Black–Scholes–Merton theoretical P&L curve at `eval_days_elapsed`
/// elapsed calendar days across the configured or automatic underlying price
/// range.
///
/// # Errors
///
/// Returns [`ChartsError`] if any leg, `params`, `line`, or `eval_days_elapsed`
/// fails validation.
pub fn sample_payoff_curve(
    legs: &[PayoffLeg],
    params: &PayoffEvalParams,
    label: impl Into<String>,
    eval_days_elapsed: f64,
    line: LineStyle,
) -> Result<PayoffCurve, ChartsError> {
    params.validate()?;
    line.validate()?;
    for leg in legs {
        leg.validate()?;
    }
    if !eval_days_elapsed.is_finite() || eval_days_elapsed < 0.0 {
        return Err(ChartsError::InvalidNonNegativeValue {
            field: "eval_days_elapsed",
            value: eval_days_elapsed as f32,
        });
    }

    let summary = compute_payoff_summary(legs, params)?;
    let (x_min, x_max) = params
        .price_range
        .unwrap_or_else(|| default_price_range(legs, params, &summary));
    let n = params.sample_count.max(2);
    let mut points = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f64 / (n - 1) as f64;
        let x = x_min + (x_max - x_min) * t;
        let (pnl, _) = theoretical_pnl_and_greeks_at(legs, params, x, eval_days_elapsed);
        points.push((x, pnl));
    }
    Ok(PayoffCurve::new(label, points, line))
}

/// Evaluates expiration P&L, BSM theoretical P&L, and portfolio Greeks across
/// a slice of relative underlying spot shocks (for example `[-0.10, -0.05, 0.0,
/// 0.05, 0.10]` for `-10%` to `+10%`), applying [`PayoffEvalParams::iv_shock`],
/// [`PayoffEvalParams::eval_days_elapsed`], and [`PayoffEvalParams::fee_offset`].
///
/// Shocked underlying prices are clamped to `>= 0.0`.
///
/// # Errors
///
/// Returns [`ChartsError`] if `params`, any leg, or any entry in
/// `spot_shocks_pct` fails validation.
pub fn evaluate_payoff_scenarios(
    legs: &[PayoffLeg],
    params: &PayoffEvalParams,
    spot_shocks_pct: &[f64],
) -> Result<Vec<PayoffScenarioPoint>, ChartsError> {
    params.validate()?;
    for leg in legs {
        leg.validate()?;
    }
    for &shock in spot_shocks_pct {
        if !shock.is_finite() {
            return Err(ChartsError::InvalidFiniteValue {
                field: "spot_shocks_pct",
                value: shock,
            });
        }
    }

    let mut out = Vec::with_capacity(spot_shocks_pct.len());
    for &shock in spot_shocks_pct {
        let raw_price = params.spot * (1.0 + shock);
        let underlying_price = if raw_price.is_finite() {
            raw_price.max(0.0)
        } else {
            0.0
        };
        let expiration_pnl = expiration_pnl_at(legs, underlying_price, params.fee_offset);
        let (theoretical_pnl, greeks) =
            theoretical_pnl_and_greeks_at(legs, params, underlying_price, params.eval_days_elapsed);
        out.push(PayoffScenarioPoint {
            spot_shock_pct: shock,
            underlying_price,
            expiration_pnl,
            theoretical_pnl,
            greeks,
        });
    }
    Ok(out)
}

/// Long single call leg.
#[must_use]
pub fn long_call(strike: f64, premium: f64, multiplier: f64) -> Vec<PayoffLeg> {
    vec![PayoffLeg::call(strike, premium, 1.0, multiplier)]
}

/// Short single put leg.
#[must_use]
pub fn short_put(strike: f64, premium: f64, multiplier: f64) -> Vec<PayoffLeg> {
    vec![PayoffLeg::put(strike, premium, -1.0, multiplier)]
}

/// Bull call debit spread (long lower call, short higher call).
#[must_use]
pub fn bull_call_spread(
    low_strike: f64,
    low_premium: f64,
    high_strike: f64,
    high_premium: f64,
    multiplier: f64,
) -> Vec<PayoffLeg> {
    vec![
        PayoffLeg::call(low_strike, low_premium, 1.0, multiplier),
        PayoffLeg::call(high_strike, high_premium, -1.0, multiplier),
    ]
}

/// Bear put debit spread (long higher put, short lower put).
#[must_use]
pub fn bear_put_spread(
    high_strike: f64,
    high_premium: f64,
    low_strike: f64,
    low_premium: f64,
    multiplier: f64,
) -> Vec<PayoffLeg> {
    vec![
        PayoffLeg::put(high_strike, high_premium, 1.0, multiplier),
        PayoffLeg::put(low_strike, low_premium, -1.0, multiplier),
    ]
}

/// Long straddle (long call and long put at the same strike).
#[must_use]
pub fn long_straddle(
    strike: f64,
    call_premium: f64,
    put_premium: f64,
    multiplier: f64,
) -> Vec<PayoffLeg> {
    vec![
        PayoffLeg::call(strike, call_premium, 1.0, multiplier),
        PayoffLeg::put(strike, put_premium, 1.0, multiplier),
    ]
}

/// Long strangle (long OTM put and long OTM call).
#[must_use]
pub fn long_strangle(
    put_strike: f64,
    put_premium: f64,
    call_strike: f64,
    call_premium: f64,
    multiplier: f64,
) -> Vec<PayoffLeg> {
    vec![
        PayoffLeg::put(put_strike, put_premium, 1.0, multiplier),
        PayoffLeg::call(call_strike, call_premium, 1.0, multiplier),
    ]
}

/// Short iron condor (long put wing, short put, short call, long call wing).
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn iron_condor(
    put_long_strike: f64,
    put_long_premium: f64,
    put_short_strike: f64,
    put_short_premium: f64,
    call_short_strike: f64,
    call_short_premium: f64,
    call_long_strike: f64,
    call_long_premium: f64,
    multiplier: f64,
) -> Vec<PayoffLeg> {
    vec![
        PayoffLeg::put(put_long_strike, put_long_premium, 1.0, multiplier),
        PayoffLeg::put(put_short_strike, put_short_premium, -1.0, multiplier),
        PayoffLeg::call(call_short_strike, call_short_premium, -1.0, multiplier),
        PayoffLeg::call(call_long_strike, call_long_premium, 1.0, multiplier),
    ]
}

/// Long call butterfly (long 1 low call, short 2 mid calls, long 1 high call).
#[must_use]
pub fn long_butterfly(
    low_strike: f64,
    low_premium: f64,
    mid_strike: f64,
    mid_premium: f64,
    high_strike: f64,
    high_premium: f64,
    multiplier: f64,
) -> Vec<PayoffLeg> {
    vec![
        PayoffLeg::call(low_strike, low_premium, 1.0, multiplier),
        PayoffLeg::call(mid_strike, mid_premium, -2.0, multiplier),
        PayoffLeg::call(high_strike, high_premium, 1.0, multiplier),
    ]
}

/// Covered call (long underlying, short call).
#[must_use]
pub fn covered_call(
    entry_price: f64,
    call_strike: f64,
    call_premium: f64,
    multiplier: f64,
) -> Vec<PayoffLeg> {
    vec![
        PayoffLeg::underlying(entry_price, 1.0, multiplier),
        PayoffLeg::call(call_strike, call_premium, -1.0, multiplier),
    ]
}

/// Protective put (long underlying, long put).
#[must_use]
pub fn protective_put(
    entry_price: f64,
    put_strike: f64,
    put_premium: f64,
    multiplier: f64,
) -> Vec<PayoffLeg> {
    vec![
        PayoffLeg::underlying(entry_price, 1.0, multiplier),
        PayoffLeg::put(put_strike, put_premium, 1.0, multiplier),
    ]
}

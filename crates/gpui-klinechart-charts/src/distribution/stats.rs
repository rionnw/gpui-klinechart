//! Pure statistical computations for return histograms, parametric Normal
//! fits, Silverman-bandwidth Gaussian KDE, and historical VaR/CVaR.

use std::f64::consts::PI;

use crate::ChartsError;

use super::{DistributionData, DistributionStats, HistogramBin, VarMetric};

const MIN_AUTO_BINS: usize = 5;
const MAX_AUTO_BINS: usize = 80;
const CURVE_SAMPLE_POINTS: usize = 120;
const KDE_TRUNCATION_SIGMAS: f64 = 6.0;
const CONFIDENCE_DEDUP_EPS: f64 = 1e-12;

/// Validates `bin_count` and every entry in `confidence_levels`.
pub(super) fn validate_params(
    bin_count: Option<usize>,
    confidence_levels: &[f64],
) -> Result<(), ChartsError> {
    if bin_count == Some(0) {
        return Err(ChartsError::InvalidCount {
            field: "bin_count",
            min: 1,
            value: 0,
        });
    }
    for &c in confidence_levels {
        if !c.is_finite() || c <= 0.0 || c >= 1.0 {
            return Err(ChartsError::InvalidProbability {
                field: "confidence_levels",
                value: c,
            });
        }
    }
    Ok(())
}

/// Computes sorted, deduplicated confidence levels in ascending order.
fn normalize_confidences(confidence_levels: &[f64]) -> Vec<f64> {
    let mut levels: Vec<f64> = confidence_levels.to_vec();
    levels.sort_by(f64::total_cmp);
    levels.dedup_by(|a, b| (*a - *b).abs() <= CONFIDENCE_DEDUP_EPS);
    levels
}

/// Linearly interpolated percentile on a non-empty sorted finite slice.
fn percentile_sorted(sorted: &[f64], q: f64) -> f64 {
    debug_assert!(!sorted.is_empty());
    if sorted.len() == 1 {
        return sorted[0];
    }
    let pos = (q.clamp(0.0, 1.0)) * (sorted.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil().min((sorted.len() - 1) as f64) as usize;
    let frac = pos - lo as f64;
    sorted[lo] * (1.0 - frac) + sorted[hi] * frac
}

/// Chooses bin count using Freedman–Diaconis clamped to `[5, 80]`, falling back
/// to Sturges' rule when `iqr <= 0` or the range cannot be divided safely.
fn optimal_bin_count(n: usize, min: f64, max: f64, iqr: f64) -> usize {
    if n <= 1 || min == max {
        return 1;
    }
    let span = max - min;
    if iqr.is_finite() && iqr > 0.0 && span.is_finite() && span > 0.0 {
        let h = 2.0 * iqr * (n as f64).cbrt().recip();
        if h.is_finite() && h > 0.0 {
            let raw = (span / h).ceil();
            if raw.is_finite() && raw >= 1.0 {
                return raw.clamp(MIN_AUTO_BINS as f64, MAX_AUTO_BINS as f64) as usize;
            }
        }
    }
    ((n as f64).log2() + 1.0)
        .ceil()
        .clamp(MIN_AUTO_BINS as f64, MAX_AUTO_BINS as f64) as usize
}

/// Evaluates a monotonically sorted `(x, y)` density curve via linear
/// interpolation at `x`. Returns `None` if `curve` is empty or `x` is out of
/// bounds / non-finite.
pub(super) fn interp_curve_density(curve: &[(f64, f64)], x: f64) -> Option<f64> {
    if curve.is_empty() || !x.is_finite() {
        return None;
    }
    if curve.len() == 1 {
        let (x0, y0) = curve[0];
        return ((x - x0).abs() <= 1e-12 * x0.abs().max(1.0) && y0.is_finite()).then_some(y0);
    }
    let first_x = curve[0].0;
    let last_x = curve[curve.len() - 1].0;
    if x <= first_x {
        return curve[0].1.is_finite().then_some(curve[0].1);
    }
    if x >= last_x {
        return curve[curve.len() - 1]
            .1
            .is_finite()
            .then_some(curve[curve.len() - 1].1);
    }
    let pos = curve.partition_point(|&(cx, _)| cx < x);
    let idx = pos.saturating_sub(1).min(curve.len() - 2);
    let (x0, y0) = curve[idx];
    let (x1, y1) = curve[idx + 1];
    let dx = x1 - x0;
    let y = if dx.is_finite() && dx > 0.0 {
        let t = ((x - x0) / dx).clamp(0.0, 1.0);
        y0 * (1.0 - t) + y1 * t
    } else {
        y0
    };
    y.is_finite().then_some(y)
}

/// Computes descriptive return statistics, historical left-tail VaR/CVaR,
/// optimal histogram bins, a parametric Gaussian PDF curve, and a
/// Silverman-bandwidth Gaussian KDE curve.
///
/// Non-finite entries (`NaN`, `±inf`) are ignored cleanly. Returns an empty
/// [`DistributionData`] when no finite samples exist.
///
/// # Errors
///
/// Returns [`ChartsError::InvalidCount`] when `bin_count` is `Some(0)`, or
/// [`ChartsError::InvalidProbability`] when any entry in `confidence_levels` is
/// non-finite or outside `(0.0, 1.0)`.
pub fn compute_distribution(
    returns: &[f64],
    bin_count: Option<usize>,
    confidence_levels: &[f64],
) -> Result<DistributionData, ChartsError> {
    validate_params(bin_count, confidence_levels)?;

    let confidences = normalize_confidences(confidence_levels);
    let mut sorted: Vec<f64> = returns.iter().copied().filter(|r| r.is_finite()).collect();
    if sorted.is_empty() {
        return Ok(DistributionData {
            stats: DistributionStats {
                count: 0,
                mean: 0.0,
                median: 0.0,
                std_dev: 0.0,
                skewness: 0.0,
                excess_kurtosis: 0.0,
                min: 0.0,
                max: 0.0,
                win_rate: 0.0,
                var_levels: Vec::new(),
            },
            bins: Vec::new(),
            normal_curve: Vec::new(),
            kde_curve: Vec::new(),
            x_min: 0.0,
            x_max: 0.0,
            max_density: 0.0,
        });
    }

    sorted.sort_by(f64::total_cmp);
    let n = sorted.len();
    let n_f = n as f64;
    let min = sorted[0];
    let max = sorted[n - 1];
    let median = percentile_sorted(&sorted, 0.5);
    let win_count = sorted.iter().filter(|&&r| r > 0.0).count();
    let win_rate = win_count as f64 / n_f;

    // Scale samples into [-1, 1] for overflow- and underflow-safe moment math.
    let scale = min.abs().max(max.abs());
    let (mean, std_dev, skewness, excess_kurtosis) = if scale == 0.0 {
        (0.0, 0.0, 0.0, 0.0)
    } else {
        let mut mean_u = 0.0_f64;
        for (i, &r) in sorted.iter().enumerate() {
            let k = (i + 1) as f64;
            mean_u += (r / scale - mean_u) / k;
        }
        let mean_raw = mean_u * scale;
        let mean = if mean_raw.is_finite() {
            mean_raw
        } else {
            median
        };

        if n < 2 || min == max {
            (mean, 0.0, 0.0, 0.0)
        } else {
            let mut s2 = 0.0_f64;
            let mut s3 = 0.0_f64;
            let mut s4 = 0.0_f64;
            for &r in &sorted {
                let d = r / scale - mean_u;
                let d2 = d * d;
                s2 += d2;
                s3 += d2 * d;
                s4 += d2 * d2;
            }
            let sample_var_u = s2 / (n - 1) as f64;
            let std_raw = sample_var_u.max(0.0).sqrt() * scale;
            let std_dev = if std_raw.is_finite() { std_raw } else { 0.0 };

            let m2 = s2 / n_f;
            let m3 = s3 / n_f;
            let m4 = s4 / n_f;
            let skewness = if n >= 3 && m2 > 0.0 {
                let g1 = m3 / (m2 * m2.sqrt());
                let adj = (n_f * (n_f - 1.0)).sqrt() / (n_f - 2.0) * g1;
                if adj.is_finite() { adj } else { 0.0 }
            } else {
                0.0
            };
            let excess_kurtosis = if n >= 4 && m2 > 0.0 {
                let g2 = m4 / (m2 * m2) - 3.0;
                let adj = ((n_f - 1.0) / ((n_f - 2.0) * (n_f - 3.0))) * ((n_f + 1.0) * g2 + 6.0);
                if adj.is_finite() { adj } else { 0.0 }
            } else {
                0.0
            };
            (mean, std_dev, skewness, excess_kurtosis)
        }
    };

    // Historical left-tail VaR and CVaR (Expected Shortfall).
    let mut var_levels = Vec::with_capacity(confidences.len());
    for c in confidences {
        let idx = ((1.0 - c) * n_f).floor().clamp(0.0, (n - 1) as f64) as usize;
        let var = sorted[idx];
        let mut tail_count = 0usize;
        let mut tail_mean_u = 0.0_f64;
        for &r in &sorted {
            if r > var {
                break;
            }
            tail_count += 1;
            if scale > 0.0 {
                tail_mean_u += (r / scale - tail_mean_u) / tail_count as f64;
            }
        }
        let raw_cvar = if tail_count == 0 || scale == 0.0 {
            var
        } else {
            let v = tail_mean_u * scale;
            if v.is_finite() { v } else { var }
        };
        // Guarantee cvar <= var strictly against 1-ULP rounding dust.
        let cvar = raw_cvar.min(var);
        var_levels.push(VarMetric {
            confidence: c,
            var,
            cvar,
        });
    }

    // Lowest confidence level (e.g. 95%) defines primary left-tail shading.
    let primary_var = var_levels.first().map(|m| m.var);
    let q25 = percentile_sorted(&sorted, 0.25);
    let q75 = percentile_sorted(&sorted, 0.75);
    let iqr = {
        let diff = q75 - q25;
        if diff.is_finite() && diff > 0.0 {
            diff
        } else {
            0.0
        }
    };

    let (bins, x_min, x_max) = if min == max {
        // Single or constant sample: one centered bin with safe finite width.
        let v = min;
        let half = {
            let candidate = (v.abs() * 0.05).max(0.005);
            if candidate.is_finite() && (v - candidate).is_finite() && (v + candidate).is_finite() {
                candidate
            } else {
                1.0
            }
        };
        let lo = if (v - half).is_finite() { v - half } else { v };
        let hi = if (v + half).is_finite() { v + half } else { v };
        let width = (hi - lo).max(f64::MIN_POSITIVE);
        let density = if width.is_finite() && width > 0.0 {
            (1.0 / width).min(1e150)
        } else {
            1.0
        };
        let is_tail_loss = primary_var.is_some_and(|pv| hi <= pv || v < pv);
        let bin = HistogramBin {
            start: lo,
            end: hi,
            count: n,
            frequency: 1.0,
            density,
            is_tail_loss,
        };
        (vec![bin], lo, hi)
    } else {
        let k = bin_count.unwrap_or_else(|| optimal_bin_count(n, min, max, iqr));
        let k_f = k as f64;
        // Use scaled domain when raw `max - min` overflows f64.
        let raw_span = max - min;
        let use_scaled = !raw_span.is_finite() || raw_span <= 0.0;
        let min_u = if scale > 0.0 { min / scale } else { 0.0 };
        let max_u = if scale > 0.0 { max / scale } else { 0.0 };
        let span_u = (max_u - min_u).max(f64::MIN_POSITIVE);

        let mut counts = vec![0usize; k];
        for &r in &sorted {
            let frac = if use_scaled {
                (r / scale - min_u) / span_u
            } else {
                (r - min) / raw_span
            };
            let idx = (frac * k_f).floor().clamp(0.0, (k - 1) as f64) as usize;
            counts[idx] += 1;
        }

        let bin_width = if use_scaled {
            let w = (span_u / k_f) * scale;
            if w.is_finite() && w > 0.0 { w } else { 1.0 }
        } else {
            raw_span / k_f
        };

        let mut bins = Vec::with_capacity(k);
        for (i, count) in counts.into_iter().enumerate() {
            let start = if use_scaled {
                (min_u + span_u * (i as f64 / k_f)) * scale
            } else {
                min + raw_span * (i as f64 / k_f)
            };
            let end = if i + 1 == k {
                max
            } else if use_scaled {
                (min_u + span_u * ((i + 1) as f64 / k_f)) * scale
            } else {
                min + raw_span * ((i + 1) as f64 / k_f)
            };
            let center = start * 0.5 + end * 0.5;
            let frequency = count as f64 / n_f;
            let density = if bin_width.is_finite() && bin_width > 0.0 {
                let d = frequency / bin_width;
                if d.is_finite() { d } else { 0.0 }
            } else {
                0.0
            };
            let is_tail_loss = primary_var.is_some_and(|pv| end <= pv || center < pv);
            bins.push(HistogramBin {
                start,
                end,
                count,
                frequency,
                density,
                is_tail_loss,
            });
        }

        let (mut x_min, mut x_max) = if use_scaled {
            let pad_u = span_u * 0.12;
            let lo = (min_u - pad_u) * scale;
            let hi = (max_u + pad_u) * scale;
            (
                if lo.is_finite() { lo } else { min },
                if hi.is_finite() { hi } else { max },
            )
        } else {
            let pad = raw_span * 0.12;
            let lo = min - pad;
            let hi = max + pad;
            (
                if lo.is_finite() { lo } else { min },
                if hi.is_finite() { hi } else { max },
            )
        };
        if std_dev.is_finite() && std_dev > 0.0 {
            let n_lo = mean - 2.8 * std_dev;
            let n_hi = mean + 2.8 * std_dev;
            if n_lo.is_finite() {
                x_min = x_min.min(n_lo);
            }
            if n_hi.is_finite() {
                x_max = x_max.max(n_hi);
            }
        }
        (bins, x_min, x_max)
    };

    let mut normal_curve = Vec::new();
    let mut kde_curve = Vec::new();
    let curve_span = x_max - x_min;
    if n >= 2 && std_dev.is_finite() && std_dev > 0.0 && curve_span.is_finite() && curve_span > 0.0
    {
        let inv_sqrt_2pi = (2.0 * PI).sqrt().recip();
        let norm_coeff = inv_sqrt_2pi / std_dev;

        let n_pow = n_f.powf(-0.2);
        let raw_bw = if iqr > 0.0 {
            0.9 * std_dev.min(iqr / 1.34) * n_pow
        } else {
            1.06 * std_dev * n_pow
        };
        let kde_bw = if raw_bw.is_finite() && raw_bw > 0.0 {
            raw_bw
        } else {
            1.06 * std_dev * n_pow
        };
        let kde_valid = kde_bw.is_finite() && kde_bw > 0.0;
        let kde_coeff = if kde_valid {
            inv_sqrt_2pi / (n_f * kde_bw)
        } else {
            0.0
        };
        let kde_cutoff = if kde_valid {
            KDE_TRUNCATION_SIGMAS * kde_bw
        } else {
            0.0
        };

        normal_curve.reserve(CURVE_SAMPLE_POINTS);
        if kde_valid {
            kde_curve.reserve(CURVE_SAMPLE_POINTS);
        }

        let denom = (CURVE_SAMPLE_POINTS - 1) as f64;
        for i in 0..CURVE_SAMPLE_POINTS {
            let x = if i + 1 == CURVE_SAMPLE_POINTS {
                x_max
            } else {
                x_min + curve_span * (i as f64 / denom)
            };
            let z = (x - mean) / std_dev;
            let norm_d = norm_coeff * (-0.5 * z * z).exp();
            if norm_d.is_finite() {
                normal_curve.push((x, norm_d));
            }
            if kde_valid {
                let win_lo = x - kde_cutoff;
                let win_hi = x + kde_cutoff;
                let lo = sorted.partition_point(|&r| r < win_lo);
                let hi = sorted.partition_point(|&r| r <= win_hi);
                let mut sum = 0.0_f64;
                for &r in &sorted[lo..hi] {
                    let u = (x - r) / kde_bw;
                    sum += (-0.5 * u * u).exp();
                }
                let kd = kde_coeff * sum;
                if kd.is_finite() {
                    kde_curve.push((x, kd));
                }
            }
        }
    }

    let mut max_density = 0.0_f64;
    for b in &bins {
        if b.density.is_finite() {
            max_density = max_density.max(b.density);
        }
    }
    for &(_, d) in &normal_curve {
        if d.is_finite() {
            max_density = max_density.max(d);
        }
    }
    for &(_, d) in &kde_curve {
        if d.is_finite() {
            max_density = max_density.max(d);
        }
    }

    Ok(DistributionData {
        stats: DistributionStats {
            count: n,
            mean,
            median,
            std_dev,
            skewness,
            excess_kurtosis,
            min,
            max,
            win_rate,
            var_levels,
        },
        bins,
        normal_curve,
        kde_curve,
        x_min,
        x_max,
        max_density,
    })
}

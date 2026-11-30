//! Statistics across seeds: mean, standard deviation and a 95% confidence
//! interval from Student's t distribution.

/// Two-sided 95% quantiles of Student's t, `t(0.975, df)`, for df 1–30,
/// 40, 60 and 120 (standard tables to four decimals).
const T975: [(f64, f64); 33] = [
    (1.0, 12.7062),
    (2.0, 4.3027),
    (3.0, 3.1824),
    (4.0, 2.7764),
    (5.0, 2.5706),
    (6.0, 2.4469),
    (7.0, 2.3646),
    (8.0, 2.3060),
    (9.0, 2.2622),
    (10.0, 2.2281),
    (11.0, 2.2010),
    (12.0, 2.1788),
    (13.0, 2.1604),
    (14.0, 2.1448),
    (15.0, 2.1314),
    (16.0, 2.1199),
    (17.0, 2.1098),
    (18.0, 2.1009),
    (19.0, 2.0930),
    (20.0, 2.0860),
    (21.0, 2.0796),
    (22.0, 2.0739),
    (23.0, 2.0687),
    (24.0, 2.0639),
    (25.0, 2.0595),
    (26.0, 2.0555),
    (27.0, 2.0518),
    (28.0, 2.0484),
    (29.0, 2.0452),
    (30.0, 2.0423),
    (40.0, 2.0211),
    (60.0, 2.0003),
    (120.0, 1.9799),
];

/// The normal quantile, `t` for infinite df.
const Z975: f64 = 1.9600;

/// `t(0.975, df)` for `df ≥ 1`, which need not be whole (Welch's test).
/// Between table rows it interpolates `ln t` linearly in `1 / df`: within
/// 0.02 of the exact value from df 2 on, and 0.004 from df 3.
#[must_use]
pub fn t975(df: f64) -> f64 {
    assert!(df >= 1.0, "t quantile needs df ≥ 1, got {df}");
    // (1/df, ln t) of the row above, starting at infinite df.
    let mut prev = (0.0, Z975.ln());
    for &(d, t) in T975.iter().rev() {
        let row = (1.0 / d, t.ln());
        if df >= d {
            let f = (1.0 / df - prev.0) / (row.0 - prev.0);
            return (prev.1 + f * (row.1 - prev.1)).exp();
        }
        prev = row;
    }
    unreachable!("df ≥ 1 meets the first row")
}

/// Mean, sample standard deviation, n and 95% confidence interval of the
/// mean. `sd` and `ci95` need two values, `mean` one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Summary {
    /// Values summarised.
    pub n: usize,
    /// Their mean.
    pub mean: Option<f64>,
    /// Sample standard deviation (n − 1).
    pub sd: Option<f64>,
    /// 95% confidence interval of the mean, `mean ± t · sd / √n`.
    pub ci95: Option<[f64; 2]>,
}

impl Summary {
    /// The summary of `xs`.
    #[must_use]
    #[allow(clippy::cast_precision_loss)] // seed counts stay far below 2^52
    pub fn of(xs: &[f64]) -> Self {
        let n = xs.len();
        let mean = (n > 0).then(|| xs.iter().sum::<f64>() / n as f64);
        let sd = mean.filter(|_| n > 1).map(|m| {
            let ss: f64 = xs.iter().map(|x| (x - m) * (x - m)).sum();
            (ss / (n - 1) as f64).sqrt()
        });
        let ci95 = mean.zip(sd).map(|(m, s)| {
            let half = t975((n - 1) as f64) * s / (n as f64).sqrt();
            [m - half, m + half]
        });
        Self { n, mean, sd, ci95 }
    }

    /// As JSON: `{ "n", "mean", "sd", "ci95": [lo, hi] }`, nulls where
    /// there are too few values.
    #[must_use]
    pub fn to_json(self) -> serde_json::Value {
        serde_json::json!({ "n": self.n, "mean": self.mean, "sd": self.sd, "ci95": self.ci95 })
    }
}

/// The difference of two samples' means, `b − a`, with its 95% confidence
/// interval: paired by index if `paired`, else by Welch's t test.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Diff {
    /// Mean of `b` minus mean of `a`.
    pub mean: f64,
    /// Its 95% confidence interval.
    pub ci95: [f64; 2],
}

impl Diff {
    /// Paired: the confidence interval of the mean of `b[i] − a[i]`; `None`
    /// below two pairs. `a` and `b` have the same length.
    #[must_use]
    pub fn paired(a: &[f64], b: &[f64]) -> Option<Self> {
        assert_eq!(a.len(), b.len(), "pairs");
        let d: Vec<f64> = a.iter().zip(b).map(|(a, b)| b - a).collect();
        let s = Summary::of(&d);
        Some(Self {
            mean: s.mean?,
            ci95: s.ci95?,
        })
    }

    /// Welch's t test: unequal variances, Welch–Satterthwaite degrees of
    /// freedom; `None` unless both have two values.
    #[must_use]
    #[allow(clippy::cast_precision_loss)] // seed counts stay far below 2^52
    pub fn welch(a: &[f64], b: &[f64]) -> Option<Self> {
        let (sa, sb) = (Summary::of(a), Summary::of(b));
        let va = sa.sd? * sa.sd? / a.len() as f64;
        let vb = sb.sd? * sb.sd? / b.len() as f64;
        let mean = sb.mean? - sa.mean?;
        let se2 = va + vb;
        if se2 == 0.0 {
            return Some(Self {
                mean,
                ci95: [mean, mean],
            });
        }
        let df = se2 * se2 / (va * va / (a.len() - 1) as f64 + vb * vb / (b.len() - 1) as f64);
        let half = t975(df) * se2.sqrt();
        Some(Self {
            mean,
            ci95: [mean - half, mean + half],
        })
    }

    /// Whether the interval excludes zero: a difference at the 5% level.
    #[must_use]
    pub fn significant(&self) -> bool {
        self.ci95[0] > 0.0 || self.ci95[1] < 0.0
    }
}

/// Hedges' g of `b` against `a`: the difference of the means over the
/// pooled standard deviation, corrected for small samples. `None` below
/// two values each, or when the pooled spread is below 0.1% of the larger
/// mean: such a quantity doesn't vary between seeds, and g would only
/// divide by rounding noise.
#[must_use]
#[allow(clippy::cast_precision_loss)] // seed counts stay far below 2^52
pub fn hedges_g(a: &[f64], b: &[f64]) -> Option<f64> {
    let (sa, sb) = (Summary::of(a), Summary::of(b));
    let (na, nb) = (a.len() as f64, b.len() as f64);
    let pooled =
        (((na - 1.0) * sa.sd?.powi(2) + (nb - 1.0) * sb.sd?.powi(2)) / (na + nb - 2.0)).sqrt();
    let j = 1.0 - 3.0 / (4.0 * (na + nb) - 9.0);
    let (ma, mb) = (sa.mean?, sb.mean?);
    (pooled > 1e-3 * ma.abs().max(mb.abs()) && pooled > 0.0).then(|| (mb - ma) / pooled * j)
}

/// Cohen's words for an effect size's magnitude.
#[must_use]
pub fn effect_label(g: f64) -> &'static str {
    match g.abs() {
        x if x < 0.2 => "negligible",
        x if x < 0.5 => "small",
        x if x < 0.8 => "medium",
        _ => "large",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn t_quantiles_match_the_table() {
        // Exact rows, and values between rows from a full table
        // (R's qt(0.975, df)).
        for (df, t) in [(1.0, 12.7062), (9.0, 2.2622), (30.0, 2.0423)] {
            assert!(close(t975(df), t, 1e-9), "df {df}: {}", t975(df));
        }
        for (df, t) in [
            (35.0, 2.0301),
            (50.0, 2.0086),
            (100.0, 1.9840),
            (1000.0, 1.9623),
        ] {
            assert!(close(t975(df), t, 1e-3), "df {df}: {}", t975(df));
        }
        assert!(close(t975(2.5), 3.5747, 0.02));
        assert!(close(t975(1e12), 1.96, 1e-9));
    }

    #[test]
    fn summary_of_a_known_sample() {
        // Mean 5, squared deviations sum to 32, so sd = √(32/7).
        let s = Summary::of(&[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]);
        assert_eq!((s.n, s.mean), (8, Some(5.0)));
        let sd = (32.0_f64 / 7.0).sqrt();
        assert!(close(s.sd.unwrap(), sd, 1e-12));
        let half = 2.3646 * sd / 8.0_f64.sqrt();
        let [lo, hi] = s.ci95.unwrap();
        assert!(close(lo, 5.0 - half, 1e-9) && close(hi, 5.0 + half, 1e-9));
    }

    #[test]
    fn too_few_values_give_nulls() {
        assert_eq!(
            Summary::of(&[3.0]),
            Summary {
                n: 1,
                mean: Some(3.0),
                sd: None,
                ci95: None
            }
        );
        assert_eq!(Summary::of(&[]).mean, None);
    }

    #[test]
    fn paired_and_welch_differences_of_known_samples() {
        // Reference values from scipy.stats.
        let a = [10.0, 12.0, 11.0, 13.0, 14.0];
        let b = [12.0, 15.0, 12.0, 15.0, 16.0];
        let paired = Diff::paired(&a, &b).unwrap();
        assert!(close(paired.mean, 2.0, 1e-12));
        let [lo, hi] = paired.ci95;
        assert!(close(lo, 1.1220, 1e-3) && close(hi, 2.8780, 1e-3));
        assert!(paired.significant());

        let b = [15.0, 13.0, 18.0, 16.0, 17.0, 19.0];
        let welch = Diff::welch(&a, &b).unwrap();
        assert!(close(welch.mean, 4.3333, 1e-4));
        let [lo, hi] = welch.ci95;
        assert!(close(lo, 1.7718, 0.01) && close(hi, 6.8949, 0.01));
        let g = hedges_g(&a, &b).unwrap();
        assert!(close(g, 2.0587, 1e-3), "{g}");
        assert_eq!(effect_label(g), "large");

        let same = Diff::paired(&a, &a).unwrap();
        assert_eq!((same.mean, same.significant()), (0.0, false));
        assert_eq!(hedges_g(&a, &a), Some(0.0));
        assert!(Diff::welch(&[1.0], &b).is_none());
    }

    #[test]
    fn no_effect_size_without_real_spread() {
        // A fixed quantity (vehicle-hours of a constant fleet): spread far
        // below the value is rounding noise, not variation between seeds.
        let a = [994.0, 994.000_1, 993.999_9, 994.0];
        let b = [993.0, 993.000_1, 992.999_9, 993.0];
        assert_eq!(hedges_g(&a, &b), None);
        assert_eq!(hedges_g(&[5.0, 5.0], &[6.0, 6.0]), None);
        // Small values with a real spread keep theirs.
        assert!(hedges_g(&[0.001, 0.003], &[0.002, 0.004]).is_some());
    }
}

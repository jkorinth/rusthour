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
}

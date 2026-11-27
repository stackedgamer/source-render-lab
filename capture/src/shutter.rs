//! The shutter's shape: how much each blended game frame counts in its video frame.

/// Each of `k` blended frames' weight, summing to 1. `fade` is the share of
/// the exposure over which the weights rise from and fall back to near zero
/// (a Tukey window): 0 keeps them all equal (a streak stops hard at both
/// ends), 1 makes a bell (it fades out at both ends).
pub(crate) fn weights(k: usize, fade: f64) -> Vec<f32> {
    let k = k.max(1);
    if fade <= 0.0 {
        // Exactly as before the option existed, so default renders don't change.
        return vec![1.0 / k as f32; k];
    }
    let raw: Vec<f64> = (0..k)
        .map(|i| {
            // The frame's place in the exposure, 0 to 1, measured to its middle.
            let t = (i as f64 + 0.5) / k as f64;
            let edge = t.min(1.0 - t);
            if edge >= fade / 2.0 { 1.0 } else { 0.5 - 0.5 * (std::f64::consts::TAU * edge / fade).cos() }
        })
        .collect();
    let sum: f64 = raw.iter().sum();
    raw.iter().map(|w| (w / sum) as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::weights;

    #[test]
    fn off_is_equal_and_on_is_a_bell() {
        assert_eq!(weights(16, 0.0), vec![1.0 / 16.0; 16]);
        for fade in [0.25, 0.5, 1.0] {
            let w = weights(16, fade);
            assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-6);
            assert!(w[0] < w[8] && (w[0] - w[15]).abs() < 1e-7, "symmetric, low at the ends");
        }
        let bell = weights(16, 1.0);
        assert!(bell.windows(2).take(7).all(|p| p[0] < p[1]), "rises to the middle");
        assert_eq!(weights(1, 1.0), vec![1.0]);
    }
}

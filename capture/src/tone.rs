//! The picture's colour (the runner's `colour`, the editor's maths): per channel curves, then saturation and vibrance
//! about each pixel's brightness, on the sRGB-encoded picture as the video gets it; applied by nv12.wgsl `grade`.

/// Points per channel's curve (the runner's `curve::LAYER_POINTS`).
pub(crate) const POINTS: usize = 256;
/// The shader's buffer: saturation, vibrance, two unused, then the three curves.
pub(crate) const FLOATS: usize = 4 + 3 * POINTS;

#[derive(Clone, PartialEq)]
pub(crate) struct Tone {
    /// As the shader reads them (`FLOATS`).
    pub values: Vec<f32>,
}

impl Tone {
    /// `SRL_CAPTURE_TONE`: saturation and vibrance as factors, then red's,
    /// green's and blue's curve at `POINTS` points, 0-1. None if malformed.
    pub(crate) fn parse(v: &str) -> Option<Tone> {
        let n: Vec<f32> =
            v.split_whitespace().map(|t| t.parse::<f32>().ok().filter(|f| f.is_finite())).collect::<Option<_>>()?;
        if n.len() != 2 + 3 * POINTS || !(0.0..=4.0).contains(&n[0]) || !(-2.0..=4.0).contains(&n[1]) {
            return None;
        }
        let mut values = vec![n[0], n[1], 0.0, 0.0];
        values.extend(n[2..].iter().map(|v| v.clamp(0.0, 1.0)));
        Some(Tone { values })
    }

    /// The buffer's bytes.
    pub(crate) fn bytes(&self) -> Vec<u8> {
        self.values.iter().flat_map(|v| v.to_ne_bytes()).collect()
    }

    /// For the log: how much it lifts the middle grey, and the saturation.
    pub(crate) fn describe(&self) -> String {
        let mid = |ch: usize| self.values[4 + ch * POINTS + POINTS / 2];
        format!(
            "colour: middle grey to {:.2} {:.2} {:.2}, saturation x{:.2}, vibrance {:.2}",
            mid(0),
            mid(1),
            mid(2),
            self.values[0],
            self.values[1]
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_whole_lists() {
        let curve: Vec<String> = (0..POINTS).map(|i| format!("{}", i as f32 / 255.0)).collect();
        let good = format!("1.1 0.4 {} {} {}", curve.join(" "), curve.join(" "), curve.join(" "));
        let t = Tone::parse(&good).unwrap();
        assert_eq!(t.values.len(), FLOATS);
        assert_eq!(t.bytes().len(), FLOATS * 4);
        assert!(Tone::parse("1 0 0.5").is_none());
        assert!(Tone::parse(&good.replace("1.1 ", "nan ")).is_none());
    }
}

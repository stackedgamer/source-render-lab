// What a colour (mod.rs) does to each value: per channel curves (exposure, temperature, contrast, brightness, shadows,
// highlights, the wheels), then saturation and vibrance about a pixel's brightness. On sRGB-encoded values, 0-1. The
// editor builds its tables from these; a render hands them to the capture layer (`layer_values`).

use super::{tint, Colour, Grade, Wheel};

/// A bump over 0-1 that is 0 at both ends and 1 at its top: at a third
/// (`low`, the dark parts) or two thirds (the bright parts).
fn bump(x: f64, low: bool) -> f64 {
    let x = x.clamp(0.0, 1.0);
    if low {
        6.75 * x * (1.0 - x) * (1.0 - x)
    } else {
        6.75 * x * x * (1.0 - x)
    }
}

fn to_linear(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(v: f64) -> f64 {
    if v <= 0.0031308 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// Per channel: what a value (0-1) becomes (0-1).
pub fn curves(c: &Colour) -> impl Fn(usize, f64) -> f64 {
    let f = |g: Grade| c.get(g) as f64 / 100.0;
    let (bright, contrast, temp) = (f(Grade::Brightness), f(Grade::Contrast), f(Grade::Temperature));
    let (shadows, highlights) = (f(Grade::Shadows), f(Grade::Highlights));
    // Exposure: the light itself times 2^(2 x exposure), clipped at white (two stops at 100).
    let gain = 2f64.powf(2.0 * f(Grade::Exposure));
    // Contrast: about the middle grey, flat at -100, twice as steep at 100 (three times at 200).
    let slope = 1.0 + contrast;
    // Temperature: red up and blue down (or the other way), up to 15 %.
    let gains = [1.0 + 0.15 * temp, 1.0, 1.0 - 0.15 * temp];
    // Shadows and highlights move their part by up to a quarter of the range
    // the way people mostly want (darks lighter, brights darker) and 14 % the
    // other way: as far as each goes and still keeps darker darker than lighter.
    let reach = |v: f64, strong_up: bool| v * if (v > 0.0) == strong_up { 0.25 } else { 0.14 };
    let (lo, hi) = (reach(shadows, true), reach(highlights, false));
    let [ts, tm, th] = Wheel::ALL.map(|w| tint(c.wheel(w)));
    move |ch, v| {
        let v = if gain == 1.0 { v } else { to_srgb((to_linear(v.clamp(0.0, 1.0)) * gain).min(1.0)) };
        let mut x = (v * gains[ch] - 0.5) * slope + 0.5 + bright * 0.25;
        x += lo * bump(x, true) + hi * bump(x, false);
        let mut x = x.clamp(0.0, 1.0);
        // Wheels: shadows tint the darks most (black too), highlights the
        // brights most, midtones bend the middle (a power, ends fixed).
        x += ts[ch] * 0.15 * (1.0 - x);
        x += th[ch] * 0.2 * x;
        x = x.clamp(0.0, 1.0).powf(2f64.powf(-tm[ch] * 0.6));
        x.clamp(0.0, 1.0)
    }
}

/// Saturation and vibrance in fixed point (256 = 1): saturation as a factor
/// (0 grey, 2 doubled); vibrance adds up to as much again on a grey pixel and
/// nothing on a fully saturated one.
pub fn sat_vib(c: &Colour) -> (i32, i32) {
    let sat = (256.0 * (1.0 + c.get(Grade::Saturation) as f32 / 100.0)).round() as i32;
    let vib = (256.0 * c.get(Grade::Vibrance) as f32 / 100.0).round() as i32;
    (sat, vib)
}

/// Points per channel in `layer_values`; the layer reads between them.
pub const LAYER_POINTS: usize = 256;

/// The capture layer's `SRL_CAPTURE_TONE`: saturation and vibrance as
/// factors, then each channel's curve at `LAYER_POINTS` points (red, green,
/// blue); None when it changes nothing. Sharpness isn't in it (the layer
/// doesn't sharpen).
pub fn layer_values(c: &Colour) -> Option<String> {
    let c = c.with(Grade::Sharpness, 0);
    if c.is_neutral() {
        return None;
    }
    let (sat, vib) = sat_vib(&c);
    let curve = curves(&c);
    let mut out = format!("{} {}", sat as f64 / 256.0, vib as f64 / 256.0);
    for ch in 0..3 {
        for i in 0..LAYER_POINTS {
            let v = curve(ch, i as f64 / (LAYER_POINTS - 1) as f64);
            out.push_str(&format!(" {}", (v * 100000.0).round() / 100000.0));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposure_brightens_and_keeps_the_ends() {
        let c = Colour::default().with(Grade::Exposure, 100);
        let curve = curves(&c);
        assert_eq!(curve(1, 0.0), 0.0);
        assert!((curve(1, 1.0) - 1.0).abs() < 1e-9);
        // Two stops: a linear 0.1 becomes 0.4.
        assert!((curve(1, to_srgb(0.1)) - to_srgb(0.4)).abs() < 1e-9);
        let down = curves(&Colour::default().with(Grade::Exposure, -100));
        assert!(down(0, 0.5) < 0.5);
    }

    #[test]
    fn layer_values_for_a_preset() {
        assert_eq!(layer_values(&Colour::default()), None);
        assert_eq!(layer_values(&Colour::default().with(Grade::Sharpness, 50)), None);
        let (_, vivid) = Colour::presets()[1];
        let v: Vec<f64> = layer_values(&vivid).unwrap().split(' ').map(|t| t.parse().unwrap()).collect();
        assert_eq!(v.len(), 2 + 3 * LAYER_POINTS);
        assert!(v[0] > 1.0 && v[1] > 0.0);
        // The curves rise from black to white.
        assert!(v[2..2 + LAYER_POINTS].windows(2).all(|w| w[1] >= w[0]));
    }
}

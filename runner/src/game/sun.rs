// The map's sun, for the light shafts: the light_environment entity in the BSP's entity lump (its direction and colour).

use crate::game::map_entities::{key, read, Entity};
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct Sun {
    /// Toward the sun in the map's coordinates (z up), unit length.
    pub toward: [f64; 3],
    /// Its colour as rrggbb (the brightness left out).
    pub colour: String,
}

/// The sun of the map in `bsp`, None if the map has none or can't be read.
pub fn map_sun(bsp: &Path) -> Option<Sun> {
    read(bsp)?.into_iter().find(|e| key(e, "classname") == Some("light_environment")).and_then(|e| sun_of(&e))
}

fn numbers(v: &str) -> Vec<f64> {
    v.split_whitespace().filter_map(|t| t.parse().ok()).collect()
}

/// As VRAD lights the map (SetupLightNormalFromProps): the yaw from "angle"
/// or "angles", the pitch from "pitch" or "angles" (negative: shining down);
/// the light travels that way, the sun is the other way.
fn sun_of(e: &Entity) -> Option<Sun> {
    let angles = key(e, "angles").map(numbers).unwrap_or_default();
    let nonzero = |v: Option<f64>| v.filter(|a| *a != 0.0);
    let yaw = nonzero(key(e, "angle").and_then(|v| v.trim().parse().ok())).or(angles.get(1).copied()).unwrap_or(0.0);
    let pitch = nonzero(key(e, "pitch").and_then(|v| v.trim().parse().ok())).or(angles.first().copied()).unwrap_or(0.0);
    let (p, y) = (pitch.to_radians(), yaw.to_radians());
    let travel = [p.cos() * y.cos(), p.cos() * y.sin(), p.sin()];
    let light = key(e, "_light").map(numbers).unwrap_or_default();
    let colour = match light[..] {
        [r, g, b, ..] if r.max(g).max(b) > 0.0 => {
            let m = r.max(g).max(b);
            [r, g, b].iter().map(|c| format!("{:02x}", (c / m * 255.0).round() as u8)).collect()
        }
        _ => "fff2dc".to_string(),
    };
    Some(Sun { toward: travel.map(|c| -c), colour })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::map_entities::entities;

    fn parse(text: &str) -> Option<Sun> {
        entities(text).into_iter().find(|e| key(e, "classname") == Some("light_environment")).and_then(|e| sun_of(&e))
    }

    #[test]
    fn reads_the_sun() {
        let text = r#"{ "classname" "worldspawn" }
{
"angles" "-35 90 0"
"pitch" "-45"
"_light" "255 230 200 400"
"classname" "light_environment"
}"#;
        let s = parse(text).unwrap();
        // Shining down at 45 degrees toward +y: the sun is up and toward -y.
        let half = std::f64::consts::FRAC_1_SQRT_2;
        assert!(s.toward[0].abs() < 1e-9 && (s.toward[1] + half).abs() < 1e-3 && (s.toward[2] - half).abs() < 1e-3);
        assert_eq!(s.colour, "ffe6c8");
        assert!(parse(r#"{ "classname" "light" }"#).is_none());
    }
}

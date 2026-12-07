//! The effects the capture layer works out from the game's depth, all off by
//! default: ambient occlusion, depth of field, distance haze, light shafts,
//! bounced light, weather (docs/weather.md); and the picture's colour, the editor's (docs/capture.md).

use crate::colour::{curve, Colour};
use crate::game::sun::Sun;
use crate::weather::settings::Weather;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// Ambient occlusion's strength, 0 = off; how far it looks for surfaces, in game units.
    pub ambient_occlusion: f64,
    pub ambient_occlusion_radius: f64,
    /// Depth of field's strength, 0 = off; the sharp distance in game units,
    /// None = auto: the followed player on a camera path, else what is at the screen centre.
    pub depth_of_field: f64,
    pub depth_of_field_focus: Option<f64>,
    /// Haze's density, 0 = off; where it starts, in game units; its colour as
    /// rrggbb, None = auto (the sky's, indoors the far walls'; with falling snow, `SNOW_HAZE`).
    pub haze: f64,
    pub haze_start: f64,
    pub haze_colour: Option<String>,
    /// How much of the sky overhead the haze covers, 0-1 (0: it clears above the horizon).
    pub haze_sky: f64,
    /// How far the 3D skybox's scenery reads in the haze, 0-1: 0 as near as
    /// its miniature, 1 its real distance (gone in any haze).
    pub haze_skybox: f64,
    /// Light shafts' strength, 0 = off; their length (a share of the way to
    /// the sun on screen); their colour as rrggbb, None = the map's sun's.
    pub light_shafts: f64,
    pub light_shafts_length: f64,
    pub light_shafts_colour: Option<String>,
    /// Bounced light's strength, 0 = off; how far it reaches, in game units.
    pub bounce_light: f64,
    pub bounce_light_radius: f64,
    /// Snow lying on open surfaces (docs/weather.md), none by default.
    pub weather: Weather,
    /// The picture's colour (exposure, contrast, saturation, the wheels…), as an editor clip's; neutral = as the game draws it.
    pub colour: Colour,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            ambient_occlusion: 0.0,
            ambient_occlusion_radius: 48.0,
            depth_of_field: 0.0,
            depth_of_field_focus: None,
            haze: 0.0,
            haze_start: 0.0,
            haze_colour: None,
            haze_sky: 0.0,
            haze_skybox: 0.25,
            light_shafts: 0.0,
            light_shafts_length: 0.5,
            light_shafts_colour: None,
            bounce_light: 0.0,
            bounce_light_radius: 128.0,
            weather: Weather::default(),
            colour: Colour::default(),
        }
    }
}

/// The settings' names and help lines, for `Settings`' list.
/// The haze's auto colour while snow falls: a cool light grey near the
/// flakes' own, so distant flakes melt into it (the sky's would tint a
/// snowstorm blue, a rock-walled map's brown).
pub const SNOW_HAZE: [u8; 3] = [0xc4, 0xc8, 0xcf];

pub const LOOK_SETTINGS: &[(&str, &str)] = &[
    ("ambient_occlusion", "soft shadows where surfaces meet, from the depth: strength 0-4, 0 = off (0)"),
    ("ambient_occlusion_radius", "how far ambient occlusion looks for surfaces, 8-256 game units (48)"),
    ("depth_of_field", "the background (and very near things) out of focus: strength 0-4, 0 = off (0)"),
    ("depth_of_field_focus", "the sharp distance in game units, 8-65536, or auto: the followed player with camera keys, else what is at the screen centre (auto)"),
    ("haze", "far parts of the map fade into a colour: density 0-16, 0 = off; 1 = half faded 1000 units on (0)"),
    ("haze_start", "where the haze starts, 0-65536 game units (0)"),
    ("haze_colour", "the haze's colour as rrggbb, or auto: the sky's near the horizon, indoors the far walls', a snowy grey while snow falls (auto)"),
    ("haze_sky", "how much of the sky overhead the haze covers, 0-1: 0 clears above the horizon (a hazy day), 1 hides the whole sky (a snowstorm) (0)"),
    ("haze_skybox", "how far the map's 3D skybox reads in the haze, 0-1: 0 as near as its miniature, 1 its real distance, gone in any haze (0.25)"),
    ("light_shafts", "beams of sunlight from the sky when the sun is on or near the screen: strength 0-4, 0 = off (0)"),
    ("light_shafts_length", "how far the light shafts reach, 0.1-1 of the way to the sun (0.5)"),
    ("light_shafts_colour", "the light shafts' colour as rrggbb, or auto: the map's sun's (auto)"),
    ("bounce_light", "lit surfaces tint nearby ones with their colour: strength 0-4, 0 = off (0)"),
    ("bounce_light_radius", "how far bounced light reaches, 16-1024 game units (128)"),
    ("weather", "snow and rain where the sky is open: {\"snow\": 0.8} lying, an amount 0-1, or [0.2, 0.9] building up over the clip; \"overcast\": 0-1 a grey sky; \"falling\": \"snow\" or \"rain\", with \"falling_amount\" 0.25-3 (1) and \"wind\": [x, y] units a second (none)"),
    ("colour", "the picture's colour as the editor's: {\"exposure\": 30, \"contrast\": 15, \"saturation\": 10, \"vibrance\": 40, \"wheels\": {\"shadows\": [x, y]}}, whole percents; also brightness, shadows, highlights, temperature, the midtones and highlights wheels (none)"),
];

fn range(key: &str, v: &Value, lo: f64, hi: f64, what: &str) -> Result<f64, String> {
    let n = v.as_f64().ok_or_else(|| format!("\"{key}\" must be a number"))?;
    if !(lo..=hi).contains(&n) {
        return Err(format!("\"{key}\" must be {what} (got {n})"));
    }
    Ok(n)
}

fn is_auto(v: &Value) -> bool {
    v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("auto"))
}

/// `rrggbb` with or without `#`, as written.
fn hex_colour(s: &str) -> Option<String> {
    let h = s.trim().trim_start_matches('#');
    (h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit())).then(|| h.to_ascii_lowercase())
}

impl Look {
    /// Sets `key` if it is one of these; None if it isn't.
    pub fn set(&mut self, key: &str, v: &Value) -> Option<Result<(), String>> {
        let r = match key {
            "ambient_occlusion" => range(key, v, 0.0, 4.0, "0 (off) to 4").map(|n| self.ambient_occlusion = n),
            "ambient_occlusion_radius" => {
                range(key, v, 8.0, 256.0, "8-256 game units").map(|n| self.ambient_occlusion_radius = n)
            }
            "depth_of_field" => range(key, v, 0.0, 4.0, "0 (off) to 4").map(|n| self.depth_of_field = n),
            "depth_of_field_focus" if is_auto(v) => {
                self.depth_of_field_focus = None;
                Ok(())
            }
            "depth_of_field_focus" => range(key, v, 8.0, 65536.0, "8-65536 game units or \"auto\"")
                .map(|n| self.depth_of_field_focus = Some(n)),
            "haze" => range(key, v, 0.0, 16.0, "0 (off) to 16").map(|n| self.haze = n),
            "haze_start" => range(key, v, 0.0, 65536.0, "0-65536 game units").map(|n| self.haze_start = n),
            "haze_sky" => range(key, v, 0.0, 1.0, "0-1").map(|n| self.haze_sky = n),
            "haze_skybox" => range(key, v, 0.0, 1.0, "0-1").map(|n| self.haze_skybox = n),
            "haze_colour" if is_auto(v) => {
                self.haze_colour = None;
                Ok(())
            }
            "haze_colour" => match v.as_str().and_then(hex_colour) {
                Some(c) => {
                    self.haze_colour = Some(c);
                    Ok(())
                }
                None => Err("\"haze_colour\" must be rrggbb (like \"b4c3d2\") or \"auto\"".into()),
            },
            "light_shafts" => range(key, v, 0.0, 4.0, "0 (off) to 4").map(|n| self.light_shafts = n),
            "light_shafts_length" => range(key, v, 0.1, 1.0, "0.1-1").map(|n| self.light_shafts_length = n),
            "light_shafts_colour" if is_auto(v) => {
                self.light_shafts_colour = None;
                Ok(())
            }
            "light_shafts_colour" => match v.as_str().and_then(hex_colour) {
                Some(c) => {
                    self.light_shafts_colour = Some(c);
                    Ok(())
                }
                None => Err("\"light_shafts_colour\" must be rrggbb (like \"ffe6c8\") or \"auto\"".into()),
            },
            "bounce_light" => range(key, v, 0.0, 4.0, "0 (off) to 4").map(|n| self.bounce_light = n),
            "bounce_light_radius" => {
                range(key, v, 16.0, 1024.0, "16-1024 game units").map(|n| self.bounce_light_radius = n)
            }
            "weather" => Weather::from_json(v).map(|w| self.weather = w).map_err(|e| format!("\"weather\": {e}")),
            "colour" => Colour::from_json(v).map(|c| self.colour = c).map_err(|e| format!("\"colour\": {e}")),
            _ => return None,
        };
        Some(r)
    }

    /// Whether any effect from the depth is on (the layer then reads it); not the colour.
    pub fn any(&self) -> bool {
        self.ambient_occlusion > 0.0
            || self.depth_of_field > 0.0
            || self.haze > 0.0
            || self.light_shafts > 0.0
            || self.bounce_light > 0.0
            || self.weather.any()
    }

    /// The capture layer's variables for what is on; and the clock's, which
    /// tells it each frame's field of view. The light shafts' sun comes from
    /// the map (`with_sun`).
    pub fn env(&self, mut set: impl FnMut(&str, String)) {
        let num = |v: f64| format!("{v}");
        if self.ambient_occlusion > 0.0 {
            set("SRL_CAPTURE_AO", num(self.ambient_occlusion));
            set("SRL_CAPTURE_AO_RADIUS", num(self.ambient_occlusion_radius));
        }
        if self.depth_of_field > 0.0 {
            set("SRL_CAPTURE_DOF", num(self.depth_of_field));
            set("SRL_CAPTURE_DOF_FOCUS", self.depth_of_field_focus.map_or("auto".into(), num));
        }
        if self.haze > 0.0 {
            set("SRL_CAPTURE_HAZE", num(self.haze));
            set("SRL_CAPTURE_HAZE_START", num(self.haze_start));
            set("SRL_CAPTURE_HAZE_SKY", num(self.haze_sky));
            set("SRL_CAPTURE_HAZE_SKYBOX", num(self.haze_skybox));
            let auto = match self.weather.falling {
                Some(crate::weather::settings::Falling::Snow) => SNOW_HAZE.map(|v| format!("{v:02x}")).concat(),
                _ => "auto".into(),
            };
            set("SRL_CAPTURE_HAZE_COLOUR", self.haze_colour.clone().unwrap_or(auto));
        }
        if self.light_shafts > 0.0 {
            set("SRL_CAPTURE_SHAFTS", num(self.light_shafts));
            set("SRL_CAPTURE_SHAFTS_LENGTH", num(self.light_shafts_length));
            set("SRL_CAPTURE_SHAFTS_COLOUR", self.light_shafts_colour.clone().unwrap_or_else(|| "auto".into()));
        }
        if self.bounce_light > 0.0 {
            set("SRL_CAPTURE_BOUNCE", num(self.bounce_light));
            set("SRL_CAPTURE_BOUNCE_RADIUS", num(self.bounce_light_radius));
        }
        self.weather.env(&mut set);
        if let Some(tone) = curve::layer_values(&self.colour) {
            set("SRL_CAPTURE_TONE", tone);
            set("SRL_CAPTURE_COLOUR", self.colour.to_json().to_string());
        }
        if self.any() {
            set("SRL_CLOCK_FOV", "1".into());
        }
    }

    /// The light shafts' sun, from the map (`game::sun`): its direction, and
    /// its colour unless one was chosen. None: the map has no sun, and the
    /// layer then draws no shafts. A line saying which, if they are on.
    pub fn with_sun(&self, sun: Option<&Sun>, mut set: impl FnMut(&str, String)) -> Option<String> {
        if self.light_shafts <= 0.0 {
            return None;
        }
        let Some(sun) = sun else {
            return Some("light shafts: the map has no sun (light_environment), so none".into());
        };
        let [x, y, z] = sun.toward;
        set("SRL_CAPTURE_SHAFTS_SUN", format!("{x:.5} {y:.5} {z:.5}"));
        if self.light_shafts_colour.is_none() {
            set("SRL_CAPTURE_SHAFTS_COLOUR", sun.colour.clone());
        }
        let up = z.clamp(-1.0, 1.0).asin().to_degrees();
        Some(format!("light shafts: the map's sun is {up:.0} degrees up, colour {}", sun.colour))
    }

    /// The same variables read back (`srl-render render`), as settings.
    pub fn from_env(&mut self, var: impl Fn(&str) -> Option<String>) -> Result<(), String> {
        if let Some(c) = var("SRL_CAPTURE_COLOUR") {
            let v: Value = serde_json::from_str(&c).map_err(|e| format!("SRL_CAPTURE_COLOUR: {e}"))?;
            self.colour = Colour::from_json(&v).map_err(|e| format!("SRL_CAPTURE_COLOUR: {e}"))?;
        }
        self.weather = Weather::from_env(&var)?;
        for (k, key) in [
            ("SRL_CAPTURE_AO", "ambient_occlusion"),
            ("SRL_CAPTURE_AO_RADIUS", "ambient_occlusion_radius"),
            ("SRL_CAPTURE_DOF", "depth_of_field"),
            ("SRL_CAPTURE_DOF_FOCUS", "depth_of_field_focus"),
            ("SRL_CAPTURE_HAZE", "haze"),
            ("SRL_CAPTURE_HAZE_START", "haze_start"),
            ("SRL_CAPTURE_HAZE_COLOUR", "haze_colour"),
            ("SRL_CAPTURE_HAZE_SKY", "haze_sky"),
            ("SRL_CAPTURE_HAZE_SKYBOX", "haze_skybox"),
            ("SRL_CAPTURE_SHAFTS", "light_shafts"),
            ("SRL_CAPTURE_SHAFTS_LENGTH", "light_shafts_length"),
            ("SRL_CAPTURE_SHAFTS_COLOUR", "light_shafts_colour"),
            ("SRL_CAPTURE_BOUNCE", "bounce_light"),
            ("SRL_CAPTURE_BOUNCE_RADIUS", "bounce_light_radius"),
        ] {
            let Some(v) = var(k) else { continue };
            // A colour stays text even when it is all digits.
            let number = v.trim().parse::<f64>().ok().filter(|_| !key.ends_with("_colour"));
            let value = number.map_or(Value::String(v.clone()), Value::from);
            self.set(key, &value).unwrap_or(Ok(())).map_err(|e| format!("{k}: {e}"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_and_checks() {
        let mut l = Look::default();
        assert!(l.set("ambient_occlusion", &json!(2)).unwrap().is_ok() && l.ambient_occlusion == 2.0);
        assert!(l.set("ambient_occlusion", &json!(5)).unwrap().is_err());
        assert!(l.set("ambient_occlusion_radius", &json!(4)).unwrap().is_err());
        assert!(l.set("depth_of_field_focus", &json!(400)).unwrap().is_ok());
        assert_eq!(l.depth_of_field_focus, Some(400.0));
        assert!(l.set("depth_of_field_focus", &json!("Auto")).unwrap().is_ok() && l.depth_of_field_focus.is_none());
        assert!(l.set("depth_of_field_focus", &json!("near")).unwrap().is_err());
        assert!(l.set("haze_colour", &json!("#B4C3D2")).unwrap().is_ok());
        assert_eq!(l.haze_colour.as_deref(), Some("b4c3d2"));
        assert!(l.set("haze_colour", &json!("blue")).unwrap().is_err());
        assert!(l.set("haze", &json!(17)).unwrap().is_err());
        assert!(l.set("bounce_light", &json!(5)).unwrap().is_err());
        assert!(l.set("bounce_light_radius", &json!(8)).unwrap().is_err());
        assert!(l.set("width", &json!(1)).is_none());
        assert!(l.set("colour", &json!({"exposure": 300})).unwrap().is_err());
        assert!(l.set("colour", &json!({"glow": 3})).unwrap().is_err());
        let mut env = Vec::new();
        l.env(|k, v| env.push(format!("{k}={v}")));
        assert!(env.contains(&"SRL_CLOCK_FOV=1".to_string()));
        let mut off = Vec::new();
        Look::default().env(|k, v| off.push(format!("{k}={v}")));
        assert!(off.is_empty(), "default renders get none of these: {off:?}");
    }

    #[test]
    fn the_sun_from_the_map() {
        let sun = Sun { toward: [0.0, 0.6, 0.8], colour: "ffe6c8".into() };
        let mut env = std::collections::BTreeMap::new();
        assert!(Look::default().with_sun(Some(&sun), |k, v| _ = env.insert(k.to_string(), v)).is_none());
        let mut l = Look::default();
        l.set("light_shafts", &json!(1)).unwrap().unwrap();
        assert!(l.with_sun(None, |k, v| _ = env.insert(k.to_string(), v)).is_some() && env.is_empty());
        l.with_sun(Some(&sun), |k, v| _ = env.insert(k.to_string(), v));
        assert_eq!(env["SRL_CAPTURE_SHAFTS_COLOUR"], "ffe6c8");
        assert!(l.set("light_shafts_length", &json!(2)).unwrap().is_err());
    }

    #[test]
    fn auto_haze_goes_grey_in_falling_snow() {
        let haze_colour = |l: &Look| {
            let mut c = String::new();
            l.env(|k, v| {
                if k == "SRL_CAPTURE_HAZE_COLOUR" {
                    c = v;
                }
            });
            c
        };
        let mut l = Look::default();
        l.set("haze", &json!(1.5)).unwrap().unwrap();
        assert_eq!(haze_colour(&l), "auto");
        l.set("weather", &json!({"falling": "rain"})).unwrap().unwrap();
        assert_eq!(haze_colour(&l), "auto");
        l.set("weather", &json!({"falling": "snow"})).unwrap().unwrap();
        assert_eq!(haze_colour(&l), "c4c8cf");
        l.set("haze_colour", &json!("102030")).unwrap().unwrap();
        assert_eq!(haze_colour(&l), "102030");
    }

    #[test]
    fn round_trips_through_env() {
        let mut l = Look::default();
        for (k, v) in [
            ("depth_of_field", json!(2)),
            ("haze", json!(0.5)),
            ("haze_colour", json!("102030")),
            ("haze_sky", json!(0.8)),
            ("haze_skybox", json!(0.6)),
            ("light_shafts", json!(1.5)),
            ("light_shafts_length", json!(0.7)),
            ("bounce_light", json!(1.5)),
            ("bounce_light_radius", json!(200)),
            ("weather", json!({"snow": [0.2, 0.9]})),
            ("colour", json!({"exposure": 30, "vibrance": 40, "wheels": {"shadows": [-8, -29]}})),
        ] {
            l.set(k, &v).unwrap().unwrap();
        }
        let mut env = std::collections::BTreeMap::new();
        l.env(|k, v| {
            env.insert(k.to_string(), v);
        });
        let mut back = Look::default();
        back.from_env(|k| env.get(k).cloned()).unwrap();
        assert_eq!(back, l);
    }
}

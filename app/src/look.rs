// Depth of field, distance haze, light shafts, bounced light and weather, the app's switches for the capture layer's effects beyond ambient occlusion, and the picture's colour: as job file settings, and the haze's and shafts' colours.

use crate::Settings;
use serde_json::Value;
use slint::Color;

/// A colour left to the game: the haze's the sky's, the shafts' the map's sun's.
pub(crate) const AUTO: Color = Color::from_argb_u8(0, 0, 0, 0);

/// The runner's names for them, as the saved file keeps them.
pub(crate) const KEYS: [&str; 13] = [
    "depth_of_field",
    "depth_of_field_focus",
    "haze",
    "haze_start",
    "haze_colour",
    "haze_sky",
    "haze_skybox",
    "light_shafts",
    "light_shafts_length",
    "light_shafts_colour",
    "bounce_light",
    "weather",
    "colour",
];

fn round(v: f32) -> f64 {
    (v as f64 * 1000.0).round() / 1000.0
}

fn focus(s: &Settings) -> Value {
    if s.dof_focus > 0.0 {
        round(s.dof_focus).into()
    } else {
        "auto".into()
    }
}

/// "rrggbb", or "auto" for AUTO (any colour with no alpha).
fn colour_value(c: Color) -> Value {
    if c.alpha() == 0 {
        "auto".into()
    } else {
        format!("{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue()).into()
    }
}

fn colour(s: &Settings) -> Value {
    colour_value(s.haze_colour)
}

fn shaft_colour(s: &Settings) -> Value {
    colour_value(s.shafts_colour)
}

/// A saved "rrggbb" (or "#rrggbb"), or "auto".
fn read_colour(v: &Value, auto: bool) -> Result<Color, String> {
    if auto {
        return Ok(AUTO);
    }
    let hex = v.as_str().map(|t| t.trim().trim_start_matches('#')).unwrap_or("");
    match u32::from_str_radix(hex, 16) {
        Ok(n) if hex.len() == 6 => Ok(Color::from_rgb_u8((n >> 16) as u8, (n >> 8) as u8, n as u8)),
        _ => Err("auto or a colour as rrggbb".into()),
    }
}

/// The runner's `weather`: none while off.
fn weather(s: &Settings) -> Value {
    let snow = if s.weather { round(s.snow) } else { 0.0 };
    let mut v = if s.weather && s.snow_build {
        serde_json::json!({"snow": [round(s.snow_from), snow]})
    } else {
        serde_json::json!({ "snow": snow })
    };
    if s.weather && s.overcast > 0.0 {
        v["overcast"] = round(s.overcast).into();
    }
    if s.weather && s.lights > 0.0 {
        v["lights"] = round(s.lights).into();
    }
    if s.weather && (1..=2).contains(&s.falling) {
        v["falling"] = (if s.falling == 2 { "rain" } else { "snow" }).into();
        v["falling_amount"] = round(s.falling_amount).into();
        if s.wind > 0.0 {
            let a = s.wind_dir.to_radians();
            v["wind"] = serde_json::json!([(s.wind * a.cos()).round(), (s.wind * a.sin()).round()]);
        }
    }
    v
}

/// The look for a game without weather (Momentum, `Item::takes_weather`): weather
/// off, and the haze falling snow brought with it (`haze-from-snow`, state.slint)
/// with it, so a snowstorm's default isn't a thick haze with no snow in it.
pub(crate) fn without_weather(s: &Settings) -> Settings {
    let mut s = s.clone();
    let amount = s.falling_amount;
    let density = if amount <= 1.0 { 1.5 * amount } else { 1.5 + 0.375 * (amount - 1.0) };
    let from_snow = s.weather
        && s.falling == 1
        && s.haze
        && (s.haze_density - density).abs() < 0.01
        && s.haze_start == 0.0
        && s.haze_colour == AUTO
        && (s.haze_sky - amount.min(1.0)).abs() < 0.01;
    s.haze &= !from_snow;
    s.weather = false;
    s
}

/// What a render's job gets: only the effects that are on.
pub(crate) fn job(s: &Settings) -> Vec<(&'static str, Value)> {
    let mut v = vec![];
    if s.dof {
        v.push(("depth_of_field", round(s.dof_strength).into()));
        v.push(("depth_of_field_focus", focus(s)));
    }
    if s.haze {
        v.push(("haze", round(s.haze_density).into()));
        v.push(("haze_start", round(s.haze_start).into()));
        v.push(("haze_colour", colour(s)));
        v.push(("haze_sky", round(s.haze_sky).into()));
        v.push(("haze_skybox", round(s.haze_skybox).into()));
    }
    if s.shafts {
        v.push(("light_shafts", round(s.shafts_strength).into()));
        v.push(("light_shafts_length", round(s.shafts_length).into()));
        v.push(("light_shafts_colour", shaft_colour(s)));
    }
    if s.bounce {
        v.push(("bounce_light", round(s.bounce_strength).into()));
    }
    if s.weather {
        v.push(("weather", weather(s)));
    }
    if !crate::colour_page::of(s).is_neutral() {
        v.push(("colour", crate::colour_page::of(s).to_json()));
    }
    v
}

/// The saved file's: those whose bit is in `mask` (settings.rs), a switch as its strength (0 = off).
pub(crate) fn saved(s: &Settings, mask: u64) -> Vec<(&'static str, Value)> {
    let has = |bit: u32| mask & (1 << bit) != 0;
    let mut v = vec![];
    if has(19) {
        v.push(("depth_of_field", (if s.dof { round(s.dof_strength) } else { 0.0 }).into()));
    }
    if has(20) {
        v.push(("depth_of_field_focus", focus(s)));
    }
    if has(21) {
        v.push(("haze", (if s.haze { round(s.haze_density) } else { 0.0 }).into()));
    }
    if has(22) {
        v.push(("haze_start", round(s.haze_start).into()));
    }
    if has(23) {
        v.push(("haze_colour", colour(s)));
    }
    if has(43) {
        v.push(("haze_sky", round(s.haze_sky).into()));
    }
    if has(44) {
        v.push(("haze_skybox", round(s.haze_skybox).into()));
    }
    if has(24) {
        v.push(("light_shafts", (if s.shafts { round(s.shafts_strength) } else { 0.0 }).into()));
    }
    if has(25) {
        v.push(("light_shafts_length", round(s.shafts_length).into()));
    }
    if has(26) {
        v.push(("light_shafts_colour", shaft_colour(s)));
    }
    if has(30) {
        v.push(("bounce_light", (if s.bounce { round(s.bounce_strength) } else { 0.0 }).into()));
    }
    if has(42) {
        v.push(("weather", weather(s)));
    }
    if has(40) {
        v.push(("colour", crate::colour_page::of(s).to_json()));
    }
    v
}

/// One of `KEYS` from the saved file; the field's bit, or what it should be.
pub(crate) fn read(s: &mut Settings, key: &str, v: &Value) -> Result<u32, String> {
    let auto = v.as_str().is_some_and(|t| t.eq_ignore_ascii_case("auto"));
    let num = |what: &str| v.as_f64().map(|n| n as f32).ok_or_else(|| what.to_string());
    Ok(match key {
        "depth_of_field" => {
            let n = num("a strength, 0 = off")?;
            s.dof = n > 0.0;
            if s.dof {
                s.dof_strength = n.clamp(0.5, 4.0);
            }
            19
        }
        "depth_of_field_focus" => {
            s.dof_focus = if auto { 0.0 } else { num("a distance in game units, or auto")?.clamp(8.0, 65536.0) };
            20
        }
        "haze" => {
            let n = num("a density, 0 = off")?;
            s.haze = n > 0.0;
            if s.haze {
                s.haze_density = n.clamp(0.05, 16.0);
            }
            21
        }
        "haze_start" => {
            s.haze_start = num("a distance in game units")?.clamp(0.0, 65536.0);
            22
        }
        "haze_sky" => {
            s.haze_sky = num("0 to 1 of the sky overhead")?.clamp(0.0, 1.0);
            43
        }
        "haze_skybox" => {
            s.haze_skybox = num("0 to 1, near to the skybox's real distance")?.clamp(0.0, 1.0);
            44
        }
        "light_shafts" => {
            let n = num("a strength, 0 = off")?;
            s.shafts = n > 0.0;
            if s.shafts {
                s.shafts_strength = n.clamp(0.25, 4.0);
            }
            24
        }
        "light_shafts_length" => {
            s.shafts_length = num("0.1 to 1 of the way to the sun")?.clamp(0.1, 1.0);
            25
        }
        "bounce_light" => {
            let n = num("a strength, 0 = off")?;
            s.bounce = n > 0.0;
            if s.bounce {
                s.bounce_strength = n.clamp(0.25, 4.0);
            }
            30
        }
        "light_shafts_colour" => {
            s.shafts_colour = read_colour(v, auto)?;
            26
        }
        "colour" => {
            crate::colour_page::set(s, srl_runner::colour::Colour::from_json(v)?);
            40
        }
        "weather" => {
            let w = srl_runner::weather::settings::Weather::from_json(v)?;
            s.weather = w.any();
            if s.weather {
                s.snow = (w.snow as f32).clamp(0.0, 1.0);
                s.snow_build = w.snow_from.is_some();
                s.snow_from = w.snow_from.unwrap_or(0.1) as f32;
                s.overcast = w.overcast as f32;
                s.lights = w.lights as f32;
                s.falling = match w.falling {
                    Some(srl_runner::weather::settings::Falling::Snow) => 1,
                    Some(srl_runner::weather::settings::Falling::Rain) => 2,
                    None => 0,
                };
                s.falling_amount = w.falling_amount as f32;
                s.wind = w.wind[0].hypot(w.wind[1]) as f32;
                s.wind_dir = (w.wind[1].atan2(w.wind[0]).to_degrees().rem_euclid(360.0) as f32).round();
            }
            42
        }
        _ => {
            s.haze_colour = read_colour(v, auto)?;
            23
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_weather_takes_the_snows_haze_but_not_a_hand_set_one() {
        let mut s = crate::settings::default_settings();
        (s.weather, s.falling, s.falling_amount) = (true, 1, 2.0);
        (s.haze, s.haze_density, s.haze_start, s.haze_colour, s.haze_sky) = (true, 1.875, 0.0, AUTO, 1.0);
        let w = without_weather(&s);
        assert!(!w.weather && !w.haze);
        s.haze_density = 3.0;
        let w = without_weather(&s);
        assert!(!w.weather && w.haze);
    }

    #[test]
    fn saved_settings_read_back() {
        let mut s = crate::settings::default_settings();
        s.dof = true;
        s.dof_strength = 3.0;
        s.dof_focus = 400.0;
        s.haze = true;
        s.haze_colour = Color::from_rgb_u8(0x12, 0x34, 0x56);
        s.shafts = true;
        s.shafts_strength = 1.5;
        s.shafts_length = 0.7;
        s.shafts_colour = Color::from_rgb_u8(0xff, 0xd8, 0x90);
        s.bounce = true;
        s.bounce_strength = 2.5;
        s.weather = true;
        s.snow = 0.8;
        s.snow_build = true;
        s.snow_from = 0.2;
        s.overcast = 0.7;
        s.falling = 2;
        s.falling_amount = 1.5;
        s.lights = 0.5;
        s.wind = 50.0;
        s.wind_dir = 90.0;
        crate::colour_page::set(&mut s, srl_runner::colour::Colour::presets()[1].1);
        let mut back = crate::settings::default_settings();
        for (k, v) in saved(&s, u64::MAX) {
            read(&mut back, k, &v).unwrap();
        }
        assert!(back.dof && back.dof_strength == 3.0 && back.dof_focus == 400.0);
        assert!(back.haze && back.haze_colour == s.haze_colour && back.haze_density == s.haze_density);
        assert!(
            back.shafts
                && back.shafts_strength == 1.5
                && back.shafts_length == 0.7
                && back.shafts_colour == s.shafts_colour
        );
        assert!(back.bounce && back.bounce_strength == 2.5);
        assert!(back.weather && back.snow == 0.8 && back.snow_build && back.snow_from == 0.2 && back.overcast == 0.7);
        assert!(back.falling == 2 && back.falling_amount == 1.5 && back.wind == 50.0 && back.wind_dir == 90.0);
        assert!(back.lights == 0.5);
        assert_eq!(crate::colour_page::of(&back), srl_runner::colour::Colour::presets()[1].1);
        assert!(job(&crate::settings::default_settings()).is_empty(), "off by default: nothing in the job");
        assert!(read(&mut back, "haze_colour", &Value::from("12345")).is_err());
        assert!(read(&mut back, "haze_colour", &Value::from("auto")).is_ok() && back.haze_colour == AUTO);
    }
}

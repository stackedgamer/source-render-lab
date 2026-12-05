// The weather's settings (docs/weather.md): the job file's "weather" block, and the capture layer's variables for it.

use serde_json::{json, Value};

#[derive(Clone, Debug, PartialEq)]
pub struct Weather {
    /// Snow lying on open surfaces facing up, 0 (none) to 1, at the clip's
    /// end; `snow_from` at its start, building up in between.
    pub snow: f64,
    pub snow_from: Option<f64>,
    /// The sky made overcast, 0 (the map's own light) to 1: the sun's light
    /// and shadows on open surfaces swapped for a grey sky's.
    pub overcast: f64,
    /// Snow or rain falling where the sky is open.
    pub falling: Option<Falling>,
    /// How many fall, 1 the usual, 0.25-3.
    pub falling_amount: f64,
    /// The wind blowing them, units a second across the map (x, y).
    pub wind: [f64; 2],
    /// Christmas lights strung under roofs' and ledges' edges and through
    /// trees' crowns, 0 (none) to 1 (every one).
    pub lights: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Falling {
    Snow,
    Rain,
}

impl Falling {
    pub fn name(self) -> &'static str {
        match self {
            Falling::Snow => "snow",
            Falling::Rain => "rain",
        }
    }

    fn parse(v: &str) -> Result<Option<Falling>, String> {
        match v {
            "snow" => Ok(Some(Falling::Snow)),
            "rain" => Ok(Some(Falling::Rain)),
            "none" => Ok(None),
            _ => Err(format!("\"falling\" is snow, rain or none, not {v}")),
        }
    }
}

impl Default for Weather {
    fn default() -> Weather {
        Weather {
            snow: 0.0,
            snow_from: None,
            overcast: 0.0,
            falling: None,
            falling_amount: 1.0,
            wind: [0.0; 2],
            lights: 0.0,
        }
    }
}

fn amount(v: &Value) -> Result<f64, String> {
    v.as_f64().filter(|a| (0.0..=1.0).contains(a)).ok_or_else(|| "an amount is 0 (none) to 1".to_string())
}

impl Weather {
    /// `{"snow": 0.8, "overcast": 1}`, or `{"snow": [0.2, 0.9]}` to build up
    /// over the clip, `"falling": "rain"` (or snow) with `"falling_amount"`
    /// and `"wind": [x, y]`, `"lights"`; `false` or `null`: none.
    pub fn from_json(v: &Value) -> Result<Weather, String> {
        if v.is_null() || v == &Value::Bool(false) {
            return Ok(Weather::default());
        }
        let map = v.as_object().ok_or("must be like {\"snow\": 0.8}")?;
        let mut w = Weather::default();
        for (k, v) in map {
            match k.as_str() {
                "snow" => match v.as_array().map(Vec::as_slice) {
                    Some([from, to]) => {
                        w.snow_from = Some(amount(from).map_err(|e| format!("\"snow\": {e}"))?);
                        w.snow = amount(to).map_err(|e| format!("\"snow\": {e}"))?;
                    }
                    Some(_) => return Err("\"snow\" must be an amount or [from, to]".into()),
                    None => w.snow = amount(v).map_err(|e| format!("\"snow\": {e}"))?,
                },
                "overcast" => w.overcast = amount(v).map_err(|e| format!("\"overcast\": {e}"))?,
                "lights" => w.lights = amount(v).map_err(|e| format!("\"lights\": {e}"))?,
                "falling" => w.falling = Falling::parse(v.as_str().ok_or("\"falling\" is snow, rain or none")?)?,
                "falling_amount" => {
                    w.falling_amount = v
                        .as_f64()
                        .filter(|a| (0.25..=3.0).contains(a))
                        .ok_or("\"falling_amount\" is 0.25 to 3 (1 the usual)")?
                }
                "wind" => {
                    w.wind = match v.as_array().map(|a| a.iter().map(Value::as_f64).collect::<Vec<_>>()).as_deref() {
                        Some([Some(x), Some(y)]) if x.abs() <= 400.0 && y.abs() <= 400.0 => [*x, *y],
                        _ => return Err("\"wind\" is [x, y] in units a second, each within 400".into()),
                    }
                }
                _ => {
                    return Err(format!(
                        "\"{k}\" isn't one of its settings (snow, overcast, falling, falling_amount, wind, lights)"
                    ));
                }
            }
        }
        Ok(w)
    }

    pub fn to_json(&self) -> Value {
        let mut v = match self.snow_from {
            Some(from) => json!({"snow": [from, self.snow]}),
            None => json!({"snow": self.snow}),
        };
        if self.overcast > 0.0 {
            v["overcast"] = json!(self.overcast);
        }
        if self.lights > 0.0 {
            v["lights"] = json!(self.lights);
        }
        if let Some(f) = self.falling {
            v["falling"] = json!(f.name());
            if self.falling_amount != 1.0 {
                v["falling_amount"] = json!(self.falling_amount);
            }
            if self.wind != [0.0; 2] {
                v["wind"] = json!(self.wind);
            }
        }
        v
    }

    /// Whether there is any (the layer then needs the map's open-sky grid).
    pub fn any(&self) -> bool {
        self.lit() || self.falling.is_some() || self.lights > 0.0
    }

    /// Whether it needs srl_tickrate's plain frame (snow lying, the overcast).
    pub fn lit(&self) -> bool {
        self.snow > 0.0 || self.snow_from.is_some_and(|a| a > 0.0) || self.overcast > 0.0
    }

    /// The capture layer's variables for it, and srl_tickrate's plain frame
    /// (each surface's own colour, which lights the snow and the overcast sky).
    pub fn env(&self, mut set: impl FnMut(&str, String)) {
        if !self.any() {
            return;
        }
        if self.lit() {
            set("SRL_PLAIN_FRAME", "1".into());
        }
        set("SRL_CAPTURE_WEATHER_SNOW", format!("{}", self.snow));
        if let Some(from) = self.snow_from {
            set("SRL_CAPTURE_WEATHER_SNOW_FROM", format!("{from}"));
        }
        if self.overcast > 0.0 {
            set("SRL_CAPTURE_WEATHER_OVERCAST", format!("{}", self.overcast));
        }
        if self.lights > 0.0 {
            set("SRL_CAPTURE_WEATHER_LIGHTS", format!("{}", self.lights));
        }
        if let Some(f) = self.falling {
            set("SRL_CAPTURE_WEATHER_FALLING", f.name().into());
            set("SRL_CAPTURE_WEATHER_FALLING_AMOUNT", format!("{}", self.falling_amount));
            set("SRL_CAPTURE_WEATHER_WIND", format!("{} {}", self.wind[0], self.wind[1]));
        }
    }

    /// Motion blur's game steps per video frame and exposure with a spare
    /// frame for the plain frame (motion blur's long one, never blended in,
    /// which srl_tickrate draws plain when it covers more than one step):
    /// with the shutter open all frame ("Very long") two more steps, the
    /// shutter 2/n shorter (64 samples: 66, 64 blended, a long frame over
    /// two); with motion blur off three, one shown unblurred, a long one plain.
    /// Either way one more frame drawn.
    pub fn blur_with_spare(samples: u32, exposure: f64) -> (u32, f64) {
        let blended = ((samples as f64 * exposure).round() as u32).clamp(1, samples.max(1));
        match samples {
            0 | 1 => (3, 1.0 / 3.0),
            n if blended + 1 >= n => (blended + 2, blended as f64 / (blended + 2) as f64),
            n => (n, exposure),
        }
    }

    /// The same variables read back (`srl-render render`).
    pub fn from_env(var: impl Fn(&str) -> Option<String>) -> Result<Weather, String> {
        let read = |k: &str| -> Result<Option<f64>, String> {
            let Some(v) = var(k) else { return Ok(None) };
            let n = v.trim().parse::<f64>().map_err(|_| format!("{k}: not a number"))?;
            amount(&json!(n)).map(Some).map_err(|e| format!("{k}: {e}"))
        };
        let mut w = Weather {
            snow: read("SRL_CAPTURE_WEATHER_SNOW")?.unwrap_or(0.0),
            snow_from: read("SRL_CAPTURE_WEATHER_SNOW_FROM")?,
            overcast: read("SRL_CAPTURE_WEATHER_OVERCAST")?.unwrap_or(0.0),
            lights: read("SRL_CAPTURE_WEATHER_LIGHTS")?.unwrap_or(0.0),
            ..Default::default()
        };
        if let Some(f) = var("SRL_CAPTURE_WEATHER_FALLING") {
            w.falling = Falling::parse(f.trim())?;
            if let Some(a) = var("SRL_CAPTURE_WEATHER_FALLING_AMOUNT") {
                w.falling_amount = a.trim().parse().map_err(|_| "SRL_CAPTURE_WEATHER_FALLING_AMOUNT: not a number")?;
            }
            if let Some(v) = var("SRL_CAPTURE_WEATHER_WIND") {
                let n: Vec<f64> = v.split_whitespace().filter_map(|t| t.parse().ok()).collect();
                if let [x, y] = n[..] {
                    w.wind = [x, y];
                }
            }
        }
        Ok(w)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_round_trips_and_checks() {
        assert_eq!(Weather::from_json(&json!({"snow": 0.8})).unwrap(), Weather { snow: 0.8, ..Default::default() });
        let build = Weather::from_json(&json!({"snow": [0.2, 0.9], "overcast": 0.7, "lights": 0.5})).unwrap();
        assert_eq!(
            build,
            Weather { snow: 0.9, snow_from: Some(0.2), overcast: 0.7, lights: 0.5, ..Default::default() }
        );
        let lights = Weather::from_json(&json!({"lights": 1})).unwrap();
        assert!(lights.any() && !lights.lit());
        let rain = Weather::from_json(&json!({"falling": "rain", "falling_amount": 1.5, "wind": [60, 20]})).unwrap();
        assert!(rain.any() && !rain.lit() && rain.falling == Some(Falling::Rain));
        assert_eq!(Weather::from_json(&rain.to_json()).unwrap(), rain);
        let mut env = std::collections::BTreeMap::new();
        rain.env(|k, v| _ = env.insert(k.to_string(), v));
        assert!(!env.contains_key("SRL_PLAIN_FRAME"));
        assert_eq!(Weather::from_env(|k| env.get(k).cloned()).unwrap(), rain);
        assert!(Weather::from_json(&json!({"falling": "hail"})).is_err());
        assert!(Weather::from_json(&json!({"wind": [1000, 0]})).is_err());
        assert!(Weather::from_json(&json!({"overcast": 1})).unwrap().any());
        assert_eq!(Weather::from_json(&build.to_json()).unwrap(), build);
        assert!(!Weather::from_json(&json!(false)).unwrap().any());
        assert!(Weather::from_json(&json!({"snow": 2})).is_err());
        assert!(Weather::from_json(&json!({"snow": [0.1]})).is_err());
        assert!(Weather::from_json(&json!({"rain": 1})).is_err());
        let mut env = std::collections::BTreeMap::new();
        build.env(|k, v| _ = env.insert(k.to_string(), v));
        assert_eq!(Weather::from_env(|k| env.get(k).cloned()).unwrap(), build);
        assert_eq!(Weather::blur_with_spare(64, 0.25), (64, 0.25));
        assert_eq!(Weather::blur_with_spare(64, 1.0), (66, 64.0 / 66.0));
        assert_eq!(Weather::blur_with_spare(1, 1.0), (3, 1.0 / 3.0));
        for (n, e) in
            [Weather::blur_with_spare(16, 1.0), Weather::blur_with_spare(1, 1.0), Weather::blur_with_spare(8, 0.95)]
        {
            let blended = (n as f64 * e).round() as u32;
            assert!(n - blended >= 2, "a long frame over two steps or more: {n} {e}");
        }
        let mut none = Vec::new();
        Weather::default().env(|k, _| none.push(k.to_string()));
        assert!(none.is_empty());
    }
}

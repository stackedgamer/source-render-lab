// Camera keys to and from a job file's "camera" list, checked once here.

use super::{round, Camera, CameraKey, Hold, Preset};
use serde_json::{Map, Value};

const FIELDS: [&str; 17] = [
    "t", "freeze", "preset", "distance", "height", "angle", "turns", "fov", "smooth", "hold", "yaw", "pitch", "roll",
    "x", "y", "z", "follow",
];

impl Camera {
    /// From a job file: `[{"t": 0, "preset": "chase"}, {"t": 2, "preset": "orbit", "turns": 0.25}, ...]`.
    pub fn from_json(v: &Value) -> Result<Camera, String> {
        let list =
            v.as_array().ok_or("\"camera\" should be a list of keys, e.g. [{\"t\": 0, \"preset\": \"chase\"}]")?;
        let mut keys: Vec<CameraKey> = vec![];
        for (i, k) in list.iter().enumerate() {
            let at = format!("camera key {}", i + 1);
            let o = k.as_object().ok_or_else(|| format!("{at} should be an object"))?;
            let preset = match o.get("preset").and_then(Value::as_str) {
                Some(p) if Preset::NAMES.contains(&p) => {
                    [Preset::Chase, Preset::Orbit, Preset::FirstPerson, Preset::Free]
                        [Preset::NAMES.iter().position(|n| *n == p).unwrap_or(0)]
                }
                p => return Err(format!("{at}: \"preset\" must be one of {} (got {p:?})", Preset::NAMES.join(", "))),
            };
            let d = CameraKey::new(0.0, preset);
            let num = |name: &str, default: f64, lo: f64, hi: f64| -> Result<f64, String> {
                match o.get(name) {
                    None => Ok(default),
                    Some(x) => {
                        let n = x.as_f64().ok_or_else(|| format!("{at}: \"{name}\" should be a number, not {x}"))?;
                        if !(lo..=hi).contains(&n) {
                            return Err(format!("{at}: \"{name}\" must be {lo}-{hi} (got {n})"));
                        }
                        Ok(n)
                    }
                }
            };
            let hold = match o.get("hold").and_then(Value::as_str) {
                None => Hold::Player,
                Some("player") => Hold::Player,
                Some("tripod") => Hold::Tripod,
                Some("still") => Hold::Still,
                Some(h) => return Err(format!("{at}: \"hold\" must be one of {} (got {h:?})", Hold::NAMES.join(", "))),
            };
            let t = num("t", f64::NAN, 0.0, 1e6)?;
            if t.is_nan() {
                return Err(format!("{at} needs \"t\" (seconds into the clip)"));
            }
            let place = 65536.0;
            // "follow": the runner's place in "replays", from 1.
            let follow = match o.get("follow") {
                None => None,
                Some(v) => match v.as_u64() {
                    Some(n) if (1..=crate::replay::race::MAX_RUNNERS as u64).contains(&n) => Some(n as usize - 1),
                    _ => {
                        return Err(format!(
                            "{at}: \"follow\" is a runner's place in \"replays\", 1-{} (got {v})",
                            crate::replay::race::MAX_RUNNERS
                        ))
                    }
                },
            };
            let key = CameraKey {
                t,
                freeze: num("freeze", 0.0, 0.0, super::speed::LONGEST_FREEZE)?,
                preset,
                distance: num("distance", d.distance, 0.0, 5000.0)?,
                height: num("height", d.height, -2000.0, 5000.0)?,
                angle: num("angle", 0.0, -3600.0, 3600.0)?,
                turns: num("turns", d.turns, -10.0, 10.0)?,
                fov: num("fov", 90.0, 10.0, 150.0)?,
                smooth: num("smooth", 0.5, 0.0, 10.0)?,
                hold,
                yaw: num("yaw", 0.0, -3600.0, 3600.0)?,
                pitch: num("pitch", 0.0, -180.0, 180.0)?,
                roll: num("roll", 0.0, -180.0, 180.0)?,
                pos: [num("x", 0.0, -place, place)?, num("y", 0.0, -place, place)?, num("z", 0.0, -place, place)?],
                follow,
            };
            for name in o.keys() {
                if !FIELDS.contains(&name.as_str()) && !name.starts_with('_') {
                    return Err(format!("{at}: unknown field \"{name}\" ({})", FIELDS.join(", ")));
                }
            }
            // Keys in a freeze share its t and rise in their seconds into it.
            if keys.last().is_some_and(|l| (key.t, key.freeze) <= (l.t, l.freeze)) {
                return Err(format!("{at}: \"t\" must come after the key before ({} s)", key.t));
            }
            keys.push(key);
        }
        Ok(Camera { keys })
    }

    /// As a job file has them: `t`, `preset` and the fields that differ from the preset's defaults.
    pub fn to_json(&self) -> Value {
        let keys = self.keys.iter().map(|k| {
            let mut o = Map::new();
            o.insert("t".into(), round(k.t, 1000.0).into());
            if k.freeze > 0.0 {
                o.insert("freeze".into(), round(k.freeze, 1000.0).into());
            }
            o.insert("preset".into(), k.preset.name().into());
            if let Some(f) = k.follow {
                o.insert("follow".into(), (f + 1).into());
            }
            let d = CameraKey::new(0.0, k.preset);
            let put = |o: &mut Map<String, Value>, name: &str, v: f64, default: f64| {
                // Rounded first, so a hair off the default (and -0) isn't written.
                let v = round(v, 1000.0) + 0.0;
                if (v - default).abs() > 1e-9 {
                    o.insert(name.into(), v.into());
                }
            };
            match k.preset {
                Preset::FirstPerson => {}
                Preset::Chase | Preset::Orbit => {
                    put(&mut o, "distance", k.distance, d.distance);
                    put(&mut o, "height", k.height, d.height);
                    put(&mut o, "angle", k.angle, 0.0);
                    put(&mut o, "turns", k.turns, d.turns);
                    put(&mut o, "fov", k.fov, 90.0);
                    put(&mut o, "smooth", k.smooth, 0.5);
                }
                Preset::Free => {
                    if k.hold == Hold::Player {
                        put(&mut o, "distance", k.distance, d.distance);
                        put(&mut o, "height", k.height, d.height);
                        put(&mut o, "angle", k.angle, 0.0);
                        put(&mut o, "smooth", k.smooth, 0.5);
                    } else {
                        for (name, v) in ["x", "y", "z"].iter().zip(k.pos) {
                            o.insert((*name).into(), round(v, 1000.0).into());
                        }
                    }
                    put(&mut o, "yaw", k.yaw, 0.0);
                    put(&mut o, "pitch", k.pitch, 0.0);
                    put(&mut o, "roll", k.roll, 0.0);
                    put(&mut o, "fov", k.fov, 90.0);
                    if k.hold != Hold::Player {
                        o.insert("hold".into(), k.hold.name().into());
                    }
                }
            }
            Value::Object(o)
        });
        Value::Array(keys.collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Speed;
    use serde_json::json;

    #[test]
    fn keys_with_defaults_and_checks() {
        let c = Camera::from_json(&json!([{"t": 0, "preset": "chase"}, {"t": 2, "preset": "orbit", "turns": -0.5}]))
            .unwrap();
        assert_eq!(c.keys.len(), 2);
        assert_eq!((c.keys[0].distance, c.keys[1].distance, c.keys[1].turns), (160.0, 220.0, -0.5));
        assert!(Camera::from_json(&json!([{"t": 1, "preset": "chase"}, {"t": 1, "preset": "chase"}])).is_err());
        assert!(Camera::from_json(&json!([{"preset": "chase"}])).unwrap_err().contains("needs \"t\""));
        assert!(Camera::from_json(&json!([{"t": 0, "preset": "fly"}])).unwrap_err().contains("chase, orbit"));
        let back =
            json!([{"t": 0.0, "preset": "first_person"}, {"t": 1.5, "preset": "orbit", "turns": -0.5, "fov": 80.0}]);
        assert_eq!(Camera::from_json(&back).unwrap().to_json(), back);
        let speed = json!([{"t": 0.0, "speed": 1.0}, {"t": 2.0, "speed": 0.25}]);
        assert_eq!(Speed::from_json(&speed).unwrap().to_json(), speed);
        assert!(Camera::from_json(&json!([{"t": 0, "preset": "chase", "fov": 200}])).is_err());
        assert!(Camera::from_json(&json!([{"t": 0, "preset": "chase", "zoom": 2}])).unwrap_err().contains("zoom"));
        let follows = json!([{"t": 0.0, "preset": "chase", "follow": 2}, {"t": 1.0, "preset": "chase"}]);
        let c = Camera::from_json(&follows).unwrap();
        assert_eq!((c.keys[0].follow, c.keys[1].runner(), c.follows_others()), (Some(1), 0, true));
        assert_eq!(c.to_json(), follows);
        assert!(Camera::from_json(&json!([{"t": 0, "preset": "chase", "follow": 0}])).unwrap_err().contains("1-63"));
    }

    #[test]
    fn free_keys_both_ways() {
        let back = json!([
            {"t": 0.0, "preset": "free", "distance": 200.0, "yaw": 12.5, "roll": -8.0, "fov": 60.0},
            {"t": 1.0, "preset": "free", "x": 100.0, "y": -2.5, "z": 0.0, "pitch": 4.0, "hold": "tripod"},
            {"t": 2.0, "preset": "free", "x": 0.0, "y": 0.0, "z": 64.0, "yaw": 180.0, "hold": "still"}
        ]);
        let c = Camera::from_json(&back).unwrap();
        assert_eq!((c.keys[1].hold, c.keys[1].pos), (Hold::Tripod, [100.0, -2.5, 0.0]));
        assert!(c.keys[2].in_world() && !c.keys[0].in_world());
        assert_eq!(c.to_json(), back);
        assert!(Camera::from_json(&json!([{"t": 0, "preset": "free", "hold": "crane"}]))
            .unwrap_err()
            .contains("player, tripod, still"));
    }
}

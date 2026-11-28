// Bullet time's camera: a freeze with an orbit (`{"t": 2, "freeze": 2.5, "orbit": 360}`, a job file's shorthand) turned into camera keys round the held player.

use super::{Camera, CameraKey, Preset, Speed};

/// How long before a freeze the camera settles behind the player, and how long after it eases back (game s).
const SETTLE: f64 = 0.2;
const BACK: f64 = 0.3;

impl Camera {
    /// The keys with each orbiting freeze's own: the camera as it was until
    /// just before, then round the held player by the freeze's degrees at the
    /// shot's distance and height, then back to the shot. A freeze with camera
    /// keys of its own (the app's shots in it) keeps them as they are, and so
    /// does one with no orbit (the shot's camera, held).
    pub fn with_freezes(&self, speed: &Speed) -> Camera {
        let mut keys = self.keys.clone();
        for f in &speed.freezes {
            let own = keys.iter().any(|k| (k.t - f.t).abs() < 1e-6);
            let Some(sweep) = f.orbit.filter(|o| *o != 0.0 && !own) else { continue };
            let prev = keys
                .iter()
                .rfind(|k| k.t < f.t - 1e-6)
                .cloned()
                .unwrap_or_else(|| CameraKey::new(0.0, Preset::FirstPerson));
            let next = keys.iter().find(|k| k.t > f.t + 1e-6).map(|k| k.t);
            let round = matches!(prev.preset, Preset::Chase | Preset::Orbit);
            let d = CameraKey::new(0.0, Preset::Chase);
            let orbit = |freeze: f64| CameraKey {
                freeze,
                distance: if round { prev.distance } else { d.distance },
                height: if round { prev.height } else { d.height },
                angle: if round { prev.angle } else { 0.0 },
                fov: prev.fov,
                turns: sweep / 360.0 / f.length,
                follow: prev.follow,
                ..CameraKey::new(f.t, Preset::Orbit)
            };
            // An orbit before keeps turning into the freeze; anything else holds until just before.
            if prev.preset != Preset::Orbit && f.t - SETTLE > prev.t + 1e-3 {
                keys.push(CameraKey { t: f.t - SETTLE, freeze: 0.0, ..prev.clone() });
            }
            keys.push(orbit(0.0));
            keys.push(orbit(f.length));
            if prev.preset != Preset::Orbit && next.is_none_or(|n| f.t + BACK < n - 1e-3) {
                keys.push(CameraKey { t: f.t + BACK, freeze: 0.0, ..prev.clone() });
            }
            keys.sort_by(|a, b| (a.t, a.freeze).partial_cmp(&(b.t, b.freeze)).unwrap_or(std::cmp::Ordering::Equal));
        }
        Camera { keys }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_orbiting_freeze_goes_round_and_back_to_the_shot() {
        let speed = Speed::from_json(&json!([{"t": 2, "freeze": 2, "orbit": 360}])).unwrap();
        let cam = Camera::from_json(&json!([{"t": 0, "preset": "chase", "distance": 120}])).unwrap();
        let k = cam.with_freezes(&speed).keys;
        let at: Vec<(f64, f64, Preset)> = k.iter().map(|k| (k.t, k.freeze, k.preset)).collect();
        assert_eq!(
            at,
            [
                (0.0, 0.0, Preset::Chase),
                (1.8, 0.0, Preset::Chase),
                (2.0, 0.0, Preset::Orbit),
                (2.0, 2.0, Preset::Orbit),
                (2.3, 0.0, Preset::Chase)
            ]
        );
        assert_eq!((k[2].distance, k[2].turns), (120.0, 0.5));
        // No camera at all: from the player's view, round, and back.
        assert_eq!(Camera::default().with_freezes(&speed).keys.len(), 4);
        // Keys of its own in the freeze replace the orbit and stay as they are; so does no orbit.
        let own = Camera::from_json(&json!([
            {"t": 0, "preset": "chase"}, {"t": 2, "freeze": 0.5, "preset": "free"}, {"t": 2, "freeze": 1.5, "preset": "free"}
        ]))
        .unwrap();
        assert_eq!(own.with_freezes(&speed), own);
        let held = Speed::from_json(&json!([{"t": 2, "freeze": 2, "orbit": 0}])).unwrap();
        assert_eq!(cam.with_freezes(&held), cam);
    }
}

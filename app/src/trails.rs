// Path trails in the app (docs/trails.md): the settings' Trails fields (ui/trails_settings.slint) to the runner's `trails` and back, for the job and the saved queue.

use crate::Settings;
use srl_runner::trails::{Colour, Trails};

/// The Behind and Ahead sliders' last steps, which stand for all of it (trails_settings.slint `TrailSteps`).
pub(crate) const ALL_BEHIND: f32 = 10.5;
pub(crate) const ALL_AHEAD: f32 = 5.5;

/// Puts these trails' look in the settings (None: the runner's defaults); the switch stays as it is.
pub(crate) fn write(s: &mut Settings, t: Option<&Trails>) {
    let d = Trails::default();
    let t = t.unwrap_or(&d);
    s.trails_speed = t.colour == Colour::Speed;
    s.trails_behind = t.behind.map_or(ALL_BEHIND, |b| b.min(ALL_BEHIND as f64 - 0.5) as f32);
    s.trails_ahead = t.ahead.map_or(ALL_AHEAD, |a| a.min(ALL_AHEAD as f64 - 0.5) as f32);
    s.trails_width = t.width as f32;
    s.trails_glow = t.glow as f32;
    s.trails_fade = t.fade;
    s.trails_jumps = t.jumps;
}

/// The trails these settings ask for, if on.
pub(crate) fn runner(s: &Settings) -> Option<Trails> {
    s.trails.then(|| Trails {
        colour: if s.trails_speed { Colour::Speed } else { Colour::Runner },
        behind: (s.trails_behind < ALL_BEHIND).then_some(s.trails_behind as f64),
        ahead: (s.trails_ahead < ALL_AHEAD).then_some(s.trails_ahead as f64),
        width: s.trails_width as f64,
        glow: (s.trails_glow as f64 * 100.0).round() / 100.0,
        fade: s.trails_fade,
        jumps: s.trails_jumps,
        ..Trails::default()
    })
}

/// The saved file's and job's word: false, or the trails as the runner reads them.
pub(crate) fn json(s: &Settings) -> serde_json::Value {
    runner(s).map_or(false.into(), |t| t.to_json())
}

/// Reads the saved word back into the settings.
pub(crate) fn read(s: &mut Settings, v: &serde_json::Value) -> Result<(), String> {
    let t = Trails::from_json(v)?;
    write(s, t.as_ref());
    s.trails = t.is_some();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_by_default_and_round_trips() {
        let mut s = crate::settings::default_settings();
        assert!(!s.trails);
        assert_eq!(runner(&s), None);
        assert_eq!(json(&s), serde_json::json!(false));
        s.trails = true;
        assert_eq!(runner(&s), Some(Trails::default()));
        assert_eq!(json(&s), serde_json::json!(true));
        s.trails_speed = true;
        s.trails_behind = ALL_BEHIND;
        s.trails_ahead = 1.5;
        s.trails_jumps = true;
        let v = json(&s);
        assert_eq!(v, serde_json::json!({"colour": "speed", "behind": "all", "ahead": 1.5, "jumps": true}));
        let mut back = crate::settings::default_settings();
        read(&mut back, &v).unwrap();
        assert_eq!(runner(&back), runner(&s));
        read(&mut back, &serde_json::json!(false)).unwrap();
        assert!(!back.trails);
        assert!(read(&mut back, &serde_json::json!({"wide": 1})).is_err());
    }
}

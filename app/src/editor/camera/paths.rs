// A queue item's camera paths (#1, #2, …): each its own shots and slow motion, rendered over only its own part of the run (from its first shot or slow motion to its last) into a video of its own.

use super::shots::{Kind, Shots};
use super::{from_job, lane};
use srl_runner::camera::speed::{Freeze, SpeedKey};
use srl_runner::camera::{Camera, CameraKey, Speed};
use std::path::PathBuf;

/// One camera path of a queue item.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct CameraPath {
    /// Its number on the item (#1, #2…), never given twice.
    pub(crate) no: u32,
    /// Its camera and speed keys on the item's run (`t` from the item's start).
    pub(crate) keys: Shots,
    /// Renders the item's whole part (a path made before paths rendered only their own part).
    pub(crate) whole: bool,
    /// Its video, when it was rendered.
    pub(crate) done: Option<PathBuf>,
    /// Its render going on (not saved).
    pub(crate) render: Rendering,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Rendering {
    #[default]
    No,
    /// Rendering, this far.
    At(f32),
    Failed(String),
}

/// With only a freeze, this much of the run either side of it renders (seconds).
const AROUND_FREEZE: f64 = 0.5;

impl CameraPath {
    pub(crate) fn new(no: u32) -> CameraPath {
        CameraPath { no, ..Default::default() }
    }

    pub(crate) fn is_empty(&self) -> bool {
        !self.keys.camera.is_on() && !self.keys.speed.is_on()
    }

    /// The part of the run (seconds from the item's start) it renders; None: nothing set up yet.
    pub(crate) fn part(&self, run: f64, stv: bool) -> Option<(f64, f64)> {
        if self.whole {
            return Some((0.0, run));
        }
        span(&self.keys, run, if stv { Kind::Chase } else { Kind::Player })
    }

    /// "#2 · 1:18–1:24".
    pub(crate) fn name(&self, run: f64, stv: bool) -> String {
        match self.part(run, stv) {
            Some((a, b)) => format!("#{} · {}–{}", self.no, super::show::secs(a), super::show::secs(b)),
            None => format!("#{} · nothing set up yet", self.no),
        }
    }

    /// Its keys on its own part (`t` from the part's start), as its render's job has them.
    pub(crate) fn job_keys(&self, part: (f64, f64)) -> Shots {
        if self.whole {
            return self.keys.clone();
        }
        cut(&self.keys, part)
    }

    /// The tag its video's name carries for these keys over this part: another set of keys gets another
    /// video (the one made before stays for the projects using it). A path made before paths rendered
    /// their own part keeps the name its videos had ("-camera-3fa9c1").
    pub(crate) fn tag(&self, part: (f64, f64)) -> String {
        let text = format!("{}{}{:.3}{:.3}", self.keys.camera.to_json(), self.keys.speed.to_json(), part.0, part.1);
        let text =
            if self.whole { format!("{}{}", self.keys.camera.to_json(), self.keys.speed.to_json()) } else { text };
        // FNV-1a: the same keys always give the same name.
        let hash = text.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
        format!("{:06x}", hash & 0xff_ffff)
    }

    /// Whether its video shows its keys as they are now.
    pub(crate) fn up_to_date(&self, run: f64, stv: bool) -> bool {
        let (Some(done), Some(part)) = (&self.done, self.part(run, stv)) else { return false };
        done.file_name().is_some_and(|n| n.to_string_lossy().contains(&self.tag(part)))
    }
}

/// A queue row's camera paths, and a line about them ("3 camera paths · 2 rendered"; "" none).
pub(crate) fn queue_rows(it: &crate::queue::Item) -> (Vec<crate::CamPathRow>, String) {
    let (run, stv) = (it.clip_secs(), it.kind == crate::queue::Kind::SourceTv);
    let rows: Vec<crate::CamPathRow> = it
        .paths
        .iter()
        .map(|p| {
            let (state, note) = match &p.render {
                Rendering::At(f) => (1, format!("rendering {:.0} %", f * 100.0)),
                Rendering::Failed(_) => (4, "failed".to_string()),
                Rendering::No if p.up_to_date(run, stv) => (2, "rendered".into()),
                Rendering::No if p.done.is_some() => (3, "changed since".into()),
                Rendering::No => (0, "not rendered".into()),
            };
            crate::CamPathRow { no: p.no as i32, name: p.name(run, stv).into(), note: note.into(), state }
        })
        .collect();
    let done = rows.iter().filter(|r| r.state == 2).count();
    let line = match rows.len() {
        0 => String::new(),
        1 if done == 1 => "1 camera path · rendered".into(),
        1 => "1 camera path".into(),
        n if done > 0 => format!("{n} camera paths · {done} rendered"),
        n => format!("{n} camera paths"),
    };
    (rows, line)
}

/// The next path's number on an item.
pub(crate) fn next_no(paths: &[CameraPath]) -> u32 {
    paths.iter().map(|p| p.no).max().unwrap_or(0) + 1
}

/// From the first shot or slow motion to the last, eases in and out included (run seconds). The shots
/// `around` fills the rest with (the player's view, or SourceTV's chase) at either end are the
/// background, not a shot of the path's.
fn span(keys: &Shots, run: f64, around: Kind) -> Option<(f64, f64)> {
    let (shots, sections) = from_job(keys);
    let len = lane::length(&sections, run);
    let to_run = |u: f64| lane::at(&sections, u).0;
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for (i, s) in shots.iter().enumerate() {
        if s.kind() == around && (s.from <= 1e-6 || s.to >= len - 1e-6) {
            continue;
        }
        // Its ease in starts where the shot before ends; its ease out ends where the next starts.
        let a = if i > 0 { shots[i - 1].to } else { s.from };
        let b = shots.get(i + 1).map_or(s.to, |n| n.from);
        lo = lo.min(to_run(a));
        hi = hi.max(to_run(b));
    }
    for x in &sections {
        lo = lo.min(x.from - x.ease_in);
        hi = hi.max(x.to + x.ease_out);
    }
    if hi < lo {
        return None;
    }
    // A freeze alone is a moment of the run: a little either side of it.
    if hi - lo < 0.05 {
        (lo, hi) = (lo - AROUND_FREEZE, hi + AROUND_FREEZE);
    }
    Some((lo.max(0.0), hi.min(run)))
}

/// The keys on the part `a..b` alone, `t` from `a`. The camera at `a` is what the key before it
/// holds (the part starts in the background, the camera held there).
fn cut(keys: &Shots, (a, b): (f64, f64)) -> Shots {
    const SAME: f64 = 1e-6;
    let inside = |t: f64| t >= a - SAME && t <= b + SAME;
    let k = &keys.camera.keys;
    let mut camera: Vec<CameraKey> =
        k.iter().filter(|c| inside(c.t)).map(|c| CameraKey { t: (c.t - a).max(0.0), ..c.clone() }).collect();
    if camera.first().is_none_or(|c| c.t > SAME) {
        if let Some(before) = k.iter().rev().find(|c| c.t < a - SAME) {
            camera.insert(0, CameraKey { t: 0.0, freeze: 0.0, ..before.clone() });
        }
    }
    let s = &keys.speed;
    let speed = Speed {
        keys: s.keys.iter().filter(|x| inside(x.t)).map(|x| SpeedKey { t: (x.t - a).max(0.0), ..x.clone() }).collect(),
        freezes: s.freezes.iter().filter(|f| inside(f.t)).map(|f| Freeze { t: f.t - a, ..f.clone() }).collect(),
    };
    Shots { camera: Camera { keys: camera }, speed }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn keys(camera: serde_json::Value, speed: serde_json::Value) -> Shots {
        Shots { camera: Camera::from_json(&camera).unwrap(), speed: Speed::from_json(&speed).unwrap() }
    }

    #[test]
    fn nothing_set_up_renders_nothing() {
        assert_eq!(CameraPath::new(1).part(30.0, false), None);
    }

    #[test]
    fn an_orbit_renders_from_its_ease_in_to_its_ease_out() {
        // The player's view to 9.3, eases into an orbit 10-12, back by 12.7.
        let k = keys(
            json!([{"t": 0, "preset": "first_person"}, {"t": 9.3, "preset": "first_person"},
                   {"t": 10, "preset": "orbit"}, {"t": 12, "preset": "orbit"},
                   {"t": 12.7, "preset": "first_person"}, {"t": 30, "preset": "first_person"}]),
            json!([]),
        );
        let p = CameraPath { keys: k, ..CameraPath::new(1) };
        let part = p.part(30.0, false).unwrap();
        assert!((part.0 - 9.3).abs() < 1e-9 && (part.1 - 12.7).abs() < 1e-9, "{part:?}");
        let cut = p.job_keys(part);
        let t: Vec<f64> = cut.camera.keys.iter().map(|k| (k.t * 100.0).round() / 100.0).collect();
        assert_eq!(t, [0.0, 0.7, 2.7, 3.4]);
    }

    #[test]
    fn slow_motion_widens_the_part() {
        let k = keys(
            json!([]),
            json!([{"t": 4, "speed": 1}, {"t": 5, "speed": 0.3}, {"t": 6, "speed": 0.3}, {"t": 7, "speed": 1}]),
        );
        let p = CameraPath { keys: k, ..CameraPath::new(2) };
        let part = p.part(30.0, false).unwrap();
        assert_eq!(part, (4.0, 7.0));
        let cut = p.job_keys(part);
        assert_eq!(cut.speed.keys.iter().map(|k| k.t).collect::<Vec<_>>(), [0.0, 1.0, 2.0, 3.0]);
    }

    #[test]
    fn a_path_from_before_renders_the_whole_part_under_its_old_name() {
        let k = keys(json!([{"t": 0, "preset": "first_person"}, {"t": 2, "preset": "orbit"}]), json!([]));
        let p = CameraPath { keys: k, whole: true, ..CameraPath::new(1) };
        assert_eq!(p.part(30.0, false), Some((0.0, 30.0)));
        let done = format!("1-edibles-camera-{}.mkv", p.tag((0.0, 30.0)));
        let p = CameraPath { done: Some(done.into()), ..p };
        assert!(p.up_to_date(30.0, false));
    }

    #[test]
    fn numbers_are_never_given_twice() {
        let paths = vec![CameraPath::new(1), CameraPath::new(3)];
        assert_eq!(next_no(&paths), 4);
        assert_eq!(next_no(&[]), 1);
    }
}

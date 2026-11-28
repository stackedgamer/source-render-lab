// The camera path the clock follows (clock/srl_clock_camera.h), worked out from the keys and the followed player's ticks.

use super::glide;
use super::place::{blend, world_place, Place, Pose};
use super::speed::{ease, Timeline};
use super::whom::whom;
use super::{round, Camera, CameraKey, Preset, LOOK_HEIGHT};
use crate::overlay::data::TELEPORT_SPEED;

/// A followed player's position each tick (feet or eye: only its movement
/// across the floor is used) and where the clip starts among them. A race
/// has one per runner, in the job's order.
pub struct Follow<'a> {
    pub pos: &'a [[f64; 3]],
    /// The tick of pos[0].
    pub first: i64,
    /// The tick the video starts on (a race's others: with its fraction, on the first runner's clock).
    pub clip_start: f64,
    pub tickrate: f64,
}

/// The path's lines are this far apart in video time (the clock goes straight between them).
pub(super) const EVERY: f64 = 0.01;

/// The heading of the player's movement each tick (degrees), its velocity
/// smoothed over `tau` seconds both ways in time (so it neither lags nor
/// leads), restarting at teleports; held while they stand still.
fn headings(pos: &[[f64; 3]], rate: f64, tau: f64) -> Vec<f64> {
    let n = pos.len();
    if n < 2 {
        return vec![0.0; n];
    }
    let mut vel: Vec<[f64; 2]> =
        (0..n - 1).map(|t| [(pos[t + 1][0] - pos[t][0]) * rate, (pos[t + 1][1] - pos[t][1]) * rate]).collect();
    vel.push(vel[n - 2]);
    // cut[t]: a teleport just before tick t, where the smoothing starts again.
    let mut cut = vec![false; n];
    for t in 0..n {
        if vel[t][0].hypot(vel[t][1]) > TELEPORT_SPEED {
            vel[t] = if t > 0 { vel[t - 1] } else { [0.0, 0.0] };
            if t + 1 < n {
                cut[t + 1] = true;
            }
        }
    }
    let a = if tau > 0.0 { 1.0 - (-1.0 / (rate * tau)).exp() } else { 1.0 };
    let mut fwd = vel.clone();
    for t in 1..n {
        if !cut[t] {
            fwd[t] = [0, 1].map(|i| fwd[t - 1][i] + a * (vel[t][i] - fwd[t - 1][i]));
        }
    }
    let mut both = fwd.clone();
    for t in (0..n - 1).rev() {
        if !cut[t + 1] {
            both[t] = [0, 1].map(|i| both[t + 1][i] + a * (fwd[t][i] - both[t + 1][i]));
        }
    }
    let mut out = vec![f64::NAN; n];
    for t in 0..n {
        if both[t][0].hypot(both[t][1]) > 1.0 {
            out[t] = both[t][1].atan2(both[t][0]).to_degrees();
        } else if t > 0 {
            out[t] = out[t - 1];
        }
    }
    let first_known = out.iter().copied().find(|h| !h.is_nan()).unwrap_or(0.0);
    out.iter().map(|h| if h.is_nan() { first_known } else { *h }).collect()
}

/// b - a the short way round, in degrees.
pub(super) fn turn(a: f64, b: f64) -> f64 {
    (b - a + 540.0).rem_euclid(360.0) - 180.0
}

struct Paths<'a> {
    follows: &'a [Follow<'a>],
    timeline: &'a Timeline,
    /// Headings per runner and smoothing time, worked out once each.
    headings: Vec<(usize, f64, Vec<f64>)>,
}

impl Paths<'_> {
    fn heading(&mut self, k: usize, game: f64, tau: f64) -> f64 {
        let Some(f) = self.follows.get(k).or(self.follows.first()) else { return 0.0 };
        if !self.headings.iter().any(|(r, t, _)| *r == k && *t == tau) {
            self.headings.push((k, tau, headings(f.pos, f.tickrate, tau)));
        }
        let h = &self.headings.iter().find(|(r, t, _)| *r == k && *t == tau).unwrap().2;
        if h.is_empty() {
            return 0.0;
        }
        let x = (f.clip_start - f.first as f64 + game * f.tickrate).clamp(0.0, (h.len() - 1) as f64);
        let i = x.floor() as usize;
        let j = (i + 1).min(h.len() - 1);
        h[i] + turn(h[i], h[j]) * (x - i as f64)
    }

    /// Key k's own pose at `video` (an orbit keeps turning at its own rate from its key).
    fn pose(&mut self, keys: &[Key], k: usize, video: f64) -> Pose {
        let key = keys[k].key;
        let around = match key.preset {
            Preset::Chase | Preset::FirstPerson | Preset::Free => {
                self.heading(key.runner(), self.timeline.game_at(video), key.smooth) + 180.0 - key.angle
            }
            Preset::Orbit => {
                let from = keys[keys[k].run].key;
                self.heading(from.runner(), from.t, from.smooth) + 180.0 - key.angle
                    + keys[k].spin
                    + 360.0 * key.turns * (video - keys[k].video)
            }
        };
        let own = if key.preset == Preset::FirstPerson { 1.0 } else { 0.0 };
        let free = key.preset == Preset::Free;
        let (look, roll) = if free { ([key.pitch, key.yaw], key.roll) } else { ([0.0; 2], 0.0) };
        Pose { around, distance: key.distance, height: key.height, fov: key.fov, own, look, roll }
    }

    /// A free key riding with the player, at `video`.
    fn free_pose(&mut self, key: &CameraKey, video: f64) -> Pose {
        let around = self.heading(key.runner(), self.timeline.game_at(video), key.smooth) + 180.0 - key.angle;
        Pose {
            around,
            distance: key.distance,
            height: key.height,
            fov: key.fov,
            own: 0.0,
            look: [key.pitch, key.yaw],
            roll: key.roll,
        }
    }

    /// Key k's own place at `video`.
    fn place(&mut self, keys: &[Key], k: usize, video: f64) -> Place {
        if keys[k].key.in_world() {
            world_place(keys[k].key)
        } else {
            self.pose(keys, k, video).place()
        }
    }

    fn at(&mut self, keys: &[Key], video: f64) -> Place {
        let i = keys.partition_point(|k| k.video <= video);
        if i == 0 || i == keys.len() {
            return self.place(keys, i.saturating_sub(1), video);
        }
        let (a, b) = (&keys[i - 1], &keys[i]);
        let u = ease((video - a.video) / (b.video - a.video));
        let (ka, kb) = (a.key, b.key);
        if glide::joins(ka, kb) {
            let k = glide::key_at(keys, i, video);
            return if k.in_world() { world_place(&k) } else { self.free_pose(&k, video).place() };
        }
        if ka.in_world() || kb.in_world() {
            // To or from a place in the map: mixed as places (into the player's view: the other's place).
            let (mut p, mut q) = (self.place(keys, i - 1, video), self.place(keys, i, video));
            if ka.preset == Preset::FirstPerson {
                p = Place { own: 1.0, ..q };
            }
            if kb.preset == Preset::FirstPerson {
                q = Place { own: 1.0, ..p };
            }
            return blend(&p, &q, u);
        }
        self.round_player(keys, i, video).place()
    }

    /// Between keys i - 1 and i, both round the player: eased round them, not through them.
    fn round_player(&mut self, keys: &[Key], i: usize, video: f64) -> Pose {
        let (a, b) = (&keys[i - 1], &keys[i]);
        let s = (video - a.video) / (b.video - a.video);
        let u = ease(s);
        let lerp = |x: f64, y: f64| x + (y - x) * u;
        let (ka, kb) = (a.key, b.key);
        if b.run == a.run {
            // One orbit going on: its turning rate eased, and turned through.
            let from = keys[a.run].key;
            let eased_turns = ka.turns * s + (kb.turns - ka.turns) * (s.powi(3) - s.powi(4) / 2.0);
            let spin = a.spin + 360.0 * (b.video - a.video) * eased_turns;
            return Pose {
                around: self.heading(from.runner(), from.t, from.smooth) + 180.0 - lerp(ka.angle, kb.angle) + spin,
                distance: lerp(ka.distance, kb.distance),
                height: lerp(ka.height, kb.height),
                fov: lerp(ka.fov, kb.fov),
                own: 0.0,
                look: [0.0; 2],
                roll: 0.0,
            };
        }
        let (mut p, mut q) = (self.pose(keys, i - 1, video), self.pose(keys, i, video));
        // Into or out of the player's view: the other shot's place, the view eased over to the player's.
        if ka.preset == Preset::FirstPerson {
            p = Pose { own: 1.0, ..q };
        }
        if kb.preset == Preset::FirstPerson {
            q = Pose { own: 1.0, ..p };
        }
        Pose {
            around: p.around + turn(p.around, q.around) * u,
            distance: lerp(p.distance, q.distance),
            height: lerp(p.height, q.height),
            fov: lerp(p.fov, q.fov),
            own: lerp(p.own, q.own),
            look: [lerp(p.look[0], q.look[0]), p.look[1] + turn(p.look[1], q.look[1]) * u],
            roll: lerp(p.roll, q.roll),
        }
    }
}

/// A key placed in video time. Orbit keys in a row are one orbit: `run` is
/// its first key (whose moment fixes "behind"), `spin` the degrees it has
/// turned by this key.
pub(super) struct Key<'a> {
    pub(super) key: &'a CameraKey,
    pub(super) video: f64,
    pub(super) run: usize,
    pub(super) spin: f64,
}

pub(super) fn place<'a>(keys: &'a [CameraKey], timeline: &Timeline) -> Vec<Key<'a>> {
    let mut out: Vec<Key> = vec![];
    for (i, key) in keys.iter().enumerate() {
        let video = timeline.video_at(key.t) + key.freeze;
        let (run, spin) = match out.last() {
            Some(a)
                if key.preset == Preset::Orbit && a.key.preset == Preset::Orbit && a.key.runner() == key.runner() =>
            {
                // The eased rate between the two keys turns through their average.
                (a.run, a.spin + 360.0 * (video - a.video) * (a.key.turns + key.turns) / 2.0)
            }
            _ => (i, 0.0),
        };
        out.push(Key { key, video, run, spin });
    }
    out
}

/// The clock's camera file: anchored to the followed player's entity, a line
/// every 10 ms of video (`t x y z pitch yaw roll fov`, and `own` when a key
/// shows the player's view: the share of the game's own view; with keys placed
/// in the map also `world aim look-pitch look-yaw`, `clock/srl_clock_camera.h`),
/// aiming at the player; the depth of field focuses on the point aimed at (`focus`).
/// A race whose keys follow other runners (`follows`: one per runner, the job's
/// order; runner k drawn as entity + k) names them all on the anchor line
/// (`runners e0 e1 ...`) and gives every line all 13 numbers and then whom it
/// follows: `a b m`, runner a's place mixed toward runner b's by m, with lines
/// at the keys where that changes, so a cut is one.
pub fn path_file(camera: &Camera, timeline: &Timeline, follows: &[Follow], entity: usize, video_len: f64) -> String {
    let mut out = format!("# Source Render Lab camera path (job file keys)\nentity {entity} focus {LOOK_HEIGHT}");
    let race = camera.follows_others();
    if race {
        out += " runners";
        for k in 0..follows.len() {
            out += &format!(" {}", entity + k);
        }
    }
    out += "\n";
    let mut paths = Paths { follows, timeline, headings: vec![] };
    let keys = place(&camera.keys, timeline);
    let n = ((video_len + 0.1) / EVERY).ceil() as usize;
    let world = race || camera.keys.iter().any(CameraKey::in_world);
    let own = race || camera.uses_own_view() || world;
    let mut times: Vec<f64> = (0..=n).map(|i| i as f64 * EVERY).collect();
    if race {
        // The keys either side of a change of runner, all on the file's 0.1 ms.
        times.iter_mut().for_each(|v| *v = round(*v, 10000.0));
        for w in keys.windows(2).filter(|w| w[0].key.runner() != w[1].key.runner()) {
            times.extend([w[0].video, w[1].video].map(|v| round(v, 10000.0)));
        }
        times.sort_by(f64::total_cmp);
        times.dedup_by(|a, b| (*a - *b).abs() < 5e-5);
    }
    for v in times {
        let p = paths.at(&keys, v);
        let [x, y, z] = p.off;
        out += &format!("{v:.4} {x:.3} {y:.3} {z:.3} {:.4} {:.4} {:.3} {:.3}", p.angles[0], p.angles[1], p.roll, p.fov);
        if own {
            out += &format!(" {:.4}", p.own);
        }
        if world {
            out += &format!(" {:.4} {:.4} {:.4} {:.4}", p.world, p.aim, p.look[0], p.look[1]);
        }
        if race {
            let w = whom(&keys, v);
            out += &format!(" {} {} {:.4}", w.a, w.b, w.m);
        }
        out += "\n";
    }
    out
}

/// The heading of the player's movement at the clip's game time `game`, smoothed over `tau` s.
pub(super) fn heading_at(follow: &Follow, game: f64, tau: f64) -> f64 {
    let speed = super::Speed::default();
    let timeline = speed.timeline(game.max(0.0) + 1.0);
    let mut paths = Paths { follows: std::slice::from_ref(follow), timeline: &timeline, headings: vec![] };
    paths.heading(0, game, tau)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::camera::Speed;
    use serde_json::json;

    pub(in crate::camera) fn line(text: &str, t: &str) -> Vec<f64> {
        let l = text.lines().find(|l| l.starts_with(t)).unwrap();
        l.split_whitespace().skip(1).map(|x| x.parse().unwrap()).collect()
    }

    #[test]
    fn chase_sits_behind_the_movement_and_orbit_turns() {
        // Moving along +y at 1000 u/s, 100 tick, with a teleport halfway.
        let pos: Vec<[f64; 3]> =
            (0..400).map(|t| [if t >= 200 { 9000.0 } else { 0.0 }, t as f64 * 10.0, 0.0]).collect();
        let follow = Follow { pos: &pos, first: 0, clip_start: 100.0, tickrate: 100.0 };
        let cam = Camera::from_json(&json!([
            {"t": 0, "preset": "chase", "distance": 100, "height": 40},
            {"t": 1, "preset": "chase", "distance": 100, "height": 40},
            {"t": 1.5, "preset": "orbit", "distance": 100, "height": 40, "angle": 90, "turns": 0.25},
            {"t": 3.5, "preset": "orbit", "distance": 100, "height": 40, "angle": 90, "turns": 0.25}
        ]))
        .unwrap();
        let tl = Speed::default().timeline(3.0);
        let f = path_file(&cam, &tl, std::slice::from_ref(&follow), 2, 2.5);
        assert!(f.starts_with("# Source Render Lab camera path (job file keys)\nentity 2 focus 40\n"));
        // Behind: -y, looking +y (yaw 90), level.
        let c = line(&f, "0.5000 ");
        assert!(c[0].abs() < 0.01 && (c[1] + 100.0).abs() < 0.01 && c[2] == 40.0, "{c:?}");
        assert!((c[4] - 90.0).abs() < 0.01 && c[3].abs() < 0.01, "{c:?}");
        // Orbit from the player's left (heading 90 + 90 = 180: -x), a quarter turn a second.
        let o = line(&f, "1.5000 ");
        assert!((o[0] + 100.0).abs() < 0.01 && o[1].abs() < 0.01, "{o:?}");
        let o = line(&f, "2.5000 ");
        assert!(o[0].abs() < 0.01 && (o[1] + 100.0).abs() < 0.01, "{o:?}");
    }

    #[test]
    fn the_players_view_eases_in_and_out() {
        let pos: Vec<[f64; 3]> = (0..400).map(|t| [0.0, t as f64 * 10.0, 0.0]).collect();
        let follow = Follow { pos: &pos, first: 0, clip_start: 0.0, tickrate: 100.0 };
        let cam = Camera::from_json(&json!([
            {"t": 0, "preset": "first_person"}, {"t": 1, "preset": "first_person"},
            {"t": 2, "preset": "chase", "distance": 100, "height": 40}, {"t": 3, "preset": "first_person"}
        ]))
        .unwrap();
        let f = path_file(&cam, &Speed::default().timeline(3.5), std::slice::from_ref(&follow), 2, 3.5);
        assert_eq!(line(&f, "0.5000 ")[7], 1.0);
        let mid = line(&f, "1.5000 ");
        assert!(
            (mid[7] - 0.5).abs() < 1e-3 && (mid[1] + 100.0).abs() < 0.01,
            "the chase's place, half the view: {mid:?}"
        );
        assert_eq!(line(&f, "2.0000 ")[7], 0.0);
        assert_eq!(line(&f, "3.2000 ")[7], 1.0);
        // Without a player's view key, the lines stay as before (8 numbers).
        let plain = Camera::from_json(&json!([{"t": 0, "preset": "chase"}])).unwrap();
        let f = path_file(&plain, &Speed::default().timeline(1.0), std::slice::from_ref(&follow), 2, 1.0);
        assert_eq!(line(&f, "0.5000 ").len(), 7);
    }

    #[test]
    fn a_race_says_whom_each_line_follows_and_cuts_at_once() {
        let a: Vec<[f64; 3]> = (0..400).map(|t| [0.0, t as f64 * 10.0, 0.0]).collect();
        let b: Vec<[f64; 3]> = (0..400).map(|t| [500.0, t as f64 * 10.0, 0.0]).collect();
        let follows = [
            Follow { pos: &a, first: 0, clip_start: 0.0, tickrate: 100.0 },
            Follow { pos: &b, first: 0, clip_start: 0.0, tickrate: 100.0 },
        ];
        let cam = Camera::from_json(&json!([
            {"t": 0, "preset": "chase"}, {"t": 1, "preset": "chase"},
            {"t": 2, "preset": "chase", "follow": 2}, {"t": 2.5, "preset": "chase", "follow": 2},
            {"t": 2.5005, "preset": "chase"}
        ]))
        .unwrap();
        let f = path_file(&cam, &Speed::default().timeline(3.5), &follows, 2, 3.5);
        assert!(f.contains("\nentity 2 focus 40 runners 2 3\n"), "{}", &f[..120]);
        let (start, mid, end) = (line(&f, "0.5000 "), line(&f, "1.5000 "), line(&f, "2.2000 "));
        assert_eq!(start.len(), 15);
        assert_eq!((start[12], start[13], start[14]), (0.0, 0.0, 0.0));
        assert_eq!((mid[12], mid[13], mid[14]), (0.0, 1.0, 0.5), "halfway from one to the other");
        assert_eq!((end[12], end[13], end[14]), (1.0, 1.0, 0.0));
        // The cut back: a line on each key, the first all on the second runner, the next all on the first.
        let (before, after) = (line(&f, "2.5000 "), line(&f, "2.5005 "));
        assert_eq!((before[12], before[14]), (1.0, 0.0), "{before:?}");
        assert_eq!((after[12], after[13], after[14]), (1.0, 0.0, 1.0));
        // Without keys on other runners, as before.
        let plain = Camera::from_json(&json!([{"t": 0, "preset": "chase", "follow": 1}])).unwrap();
        let f = path_file(&plain, &Speed::default().timeline(1.0), &follows, 2, 1.0);
        assert!(f.contains("\nentity 2 focus 40\n") && line(&f, "0.5000 ").len() == 7);
    }

    #[test]
    fn headings_restart_at_teleports_and_hold_when_still() {
        let mut pos: Vec<[f64; 3]> = (0..50).map(|t| [t as f64 * 10.0, 0.0, 0.0]).collect();
        pos.extend((0..50).map(|t| [5000.0, t as f64 * -10.0, 0.0]));
        pos.extend((0..20).map(|_| [5000.0, -490.0, 0.0]));
        let h = headings(&pos, 100.0, 0.5);
        assert!(h[10].abs() < 1.0 && (h[60] + 90.0).abs() < 1.0, "{} {}", h[10], h[60]);
        assert!((h[49]).abs() < 1.0, "the teleport left the heading before it alone: {}", h[49]);
        assert!((h[115] + 90.0).abs() < 1.0);
    }
}

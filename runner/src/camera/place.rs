// Where a key puts the camera (round the player, or in the map), mixing two of them, and a key from the live viewfinder's view.

use super::path::{heading_at, turn, Follow};
use super::{CameraKey, Hold, Preset, LOOK_HEIGHT};

/// Where a key puts the camera round the player: direction from them (degrees), distance, height, fov;
/// `own`: how much of the recording's own view is shown instead (1: all of it, a `first_person` key);
/// `look` (pitch, yaw) off aiming at the player and `roll` (free keys).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pose {
    pub(super) around: f64,
    pub(super) distance: f64,
    pub(super) height: f64,
    pub(super) fov: f64,
    pub(super) own: f64,
    pub(super) look: [f64; 2],
    pub(super) roll: f64,
}

/// One line of the clock's file: `off` from the player's drawn feet, or with `world` 1 a place in the map
/// (between, a mix); `angles` (pitch, yaw), or with `aim` 1 aiming at the player turned by `look`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    pub(super) off: [f64; 3],
    pub(super) world: f64,
    pub(super) angles: [f64; 2],
    pub(super) aim: f64,
    pub(super) look: [f64; 2],
    pub(super) roll: f64,
    pub(super) fov: f64,
    pub(super) own: f64,
}

/// Aiming from `off` (from the feet) at the point LOOK_HEIGHT above them: pitch (down positive), yaw.
pub(super) fn aim_from(off: [f64; 3]) -> [f64; 2] {
    let across = off[0].hypot(off[1]);
    [(off[2] - LOOK_HEIGHT).atan2(across).to_degrees(), (-off[1]).atan2(-off[0]).to_degrees()]
}

impl Pose {
    pub(super) fn place(&self) -> Place {
        let a = self.around.to_radians();
        let off = [self.distance * a.cos(), self.distance * a.sin(), self.height];
        let yaw = if self.distance > 1e-6 { aim_from(off)[1] } else { self.around + 180.0 };
        let pitch = (self.height - LOOK_HEIGHT).atan2(self.distance).to_degrees();
        Place {
            off,
            world: 0.0,
            angles: [pitch + self.look[0], yaw + self.look[1]],
            aim: 0.0,
            look: [0.0; 2],
            roll: self.roll,
            fov: self.fov,
            own: self.own,
        }
    }
}

/// A tripod's or still camera's place.
pub(super) fn world_place(k: &CameraKey) -> Place {
    let tripod = k.hold == Hold::Tripod;
    Place {
        off: k.pos,
        world: 1.0,
        angles: if tripod { [0.0; 2] } else { [k.pitch, k.yaw] },
        aim: if tripod { 1.0 } else { 0.0 },
        look: if tripod { [k.pitch, k.yaw] } else { [0.0; 2] },
        roll: k.roll,
        fov: k.fov,
        own: 0.0,
    }
}

/// From p to q by u: the place mixed between the player and the map; angles of their own kind mixed,
/// else taken from the side that has them.
pub(super) fn blend(p: &Place, q: &Place, u: f64) -> Place {
    let lerp = |x: f64, y: f64| x + (y - x) * u;
    let angle = |x: f64, y: f64| x + turn(x, y) * u;
    let pick = |pa: [f64; 2], qa: [f64; 2], p_has: bool, q_has: bool| match (p_has, q_has) {
        (true, false) => pa,
        (false, true) => qa,
        _ => [lerp(pa[0], qa[0]), angle(pa[1], qa[1])],
    };
    Place {
        off: [0, 1, 2].map(|i| lerp(p.off[i], q.off[i])),
        world: lerp(p.world, q.world),
        angles: pick(p.angles, q.angles, p.aim < 1.0, q.aim < 1.0),
        aim: lerp(p.aim, q.aim),
        look: pick(p.look, q.look, p.aim > 0.0, q.aim > 0.0),
        roll: lerp(p.roll, q.roll),
        fov: lerp(p.fov, q.fov),
        own: lerp(p.own, q.own),
    }
}

/// The free key that puts the camera where the live viewfinder has it, at the clip's game time `game`:
/// the camera at `cam` looking `angles` (pitch, yaw), `roll`, `fov`; the followed player's feet drawn at `feet`.
#[allow(clippy::too_many_arguments)]
pub fn key_from_view(
    follow: &Follow,
    game: f64,
    hold: Hold,
    cam: [f64; 3],
    angles: [f64; 2],
    roll: f64,
    fov: f64,
    feet: [f64; 3],
) -> CameraKey {
    let mut k = CameraKey::new(game, Preset::Free);
    (k.hold, k.roll, k.fov) = (hold, roll, fov.clamp(10.0, 150.0));
    let off = [0, 1, 2].map(|i| cam[i] - feet[i]);
    let aim = aim_from(off);
    match hold {
        Hold::Player => {
            let heading = heading_at(follow, game, k.smooth);
            k.distance = off[0].hypot(off[1]).min(5000.0);
            k.height = off[2].clamp(-2000.0, 5000.0);
            k.angle = turn(0.0, heading + 180.0 - off[1].atan2(off[0]).to_degrees());
            (k.pitch, k.yaw) = (angles[0] - aim[0], turn(aim[1], angles[1]));
        }
        Hold::Tripod => {
            k.pos = cam;
            (k.pitch, k.yaw) = (angles[0] - aim[0], turn(aim[1], angles[1]));
        }
        Hold::Still => {
            k.pos = cam;
            (k.pitch, k.yaw) = (angles[0], angles[1]);
        }
    }
    k
}

/// Where the followed player's feet are at the clip's game time `game`, from their recorded ticks.
fn feet_at(f: &Follow, game: f64) -> [f64; 3] {
    if f.pos.is_empty() {
        return [0.0; 3];
    }
    let x = (f.clip_start - f.first as f64 + game * f.tickrate).clamp(0.0, (f.pos.len() - 1) as f64);
    let (i, u) = (x.floor() as usize, x.fract());
    let j = (i + 1).min(f.pos.len() - 1);
    [0, 1, 2].map(|c| f.pos[i][c] + (f.pos[j][c] - f.pos[i][c]) * u)
}

/// Free key `k` as another kind (`hold`): the same picture at its moment, from there on riding with
/// the player, turning to watch them, or held still.
pub fn change_hold(follow: &Follow, k: &CameraKey, hold: Hold) -> CameraKey {
    let feet = feet_at(follow, k.t);
    let (cam, angles) = match k.hold {
        Hold::Player => {
            let heading = heading_at(follow, k.t, k.smooth);
            let dir = (heading + 180.0 - k.angle).to_radians();
            let off = [k.distance * dir.cos(), k.distance * dir.sin(), k.height];
            let aim = aim_from(off);
            ([0, 1, 2].map(|i| feet[i] + off[i]), [aim[0] + k.pitch, aim[1] + k.yaw])
        }
        Hold::Tripod => {
            let aim = aim_from([0, 1, 2].map(|i| k.pos[i] - feet[i]));
            (k.pos, [aim[0] + k.pitch, aim[1] + k.yaw])
        }
        Hold::Still => (k.pos, [k.pitch, k.yaw]),
    };
    let new = key_from_view(follow, k.t, hold, cam, angles, k.roll, k.fov, feet);
    // A key in a freeze keeps its seconds into it: without them the new kind landed at the freeze's start as a second key.
    CameraKey { smooth: k.smooth, freeze: k.freeze, ..new }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::path::path_file;
    use crate::camera::path::tests::line;
    use crate::camera::{Camera, Speed};

    /// Where the camera file puts the camera at 1.5 s for key `k` (the feet drawn at `feet`): place, angles, roll, fov.
    fn shown_at(follow: &Follow, k: &CameraKey, feet: [f64; 3]) -> ([f64; 3], [f64; 2], f64, f64) {
        let f = path_file(
            &Camera { keys: vec![k.clone()] },
            &Speed::default().timeline(3.0),
            std::slice::from_ref(follow),
            2,
            3.0,
        );
        let l = line(&f, "1.5000 ");
        // The offset plus the feet by the world share; a tripod aims at the player and turns by the look.
        let w = if k.hold == Hold::Player { 0.0 } else { l[8] };
        let at = [0, 1, 2].map(|i| l[i] + feet[i] * (1.0 - w));
        let shown = if k.hold == Hold::Tripod {
            let aim = aim_from([0, 1, 2].map(|i| at[i] - feet[i]));
            [aim[0] + l[10], aim[1] + l[11]]
        } else {
            [l[3], l[4]]
        };
        (at, shown, l[5], l[6])
    }

    fn assert_shows(follow: &Follow, k: &CameraKey, feet: [f64; 3], cam: [f64; 3], angles: [f64; 2]) {
        let (at, shown, roll, fov) = shown_at(follow, k, feet);
        assert!((0..3).all(|i| (at[i] - cam[i]).abs() < 0.01), "{k:?}: {at:?}");
        assert!((shown[0] - angles[0]).abs() < 0.01 && turn(shown[1], angles[1]).abs() < 0.01, "{k:?}: {shown:?}");
        assert_eq!((roll, fov), (8.0, 60.0));
    }

    #[test]
    fn a_key_from_the_viewfinder_shows_that_view() {
        // Moving along +y at 1000 u/s; at 1.5 s the feet are at y 1500.
        let pos: Vec<[f64; 3]> = (0..400).map(|t| [0.0, t as f64 * 10.0, 0.0]).collect();
        let follow = Follow { pos: &pos, first: 0, clip_start: 0.0, tickrate: 100.0 };
        let feet = [0.0, 1500.0, 0.0];
        let (cam, angles) = ([120.0, 1420.0, 70.0], [12.0, 160.0]);
        for hold in [Hold::Player, Hold::Tripod, Hold::Still] {
            let k = key_from_view(&follow, 1.5, hold, cam, angles, 8.0, 60.0, feet);
            assert_shows(&follow, &k, feet, cam, angles);
        }
    }

    #[test]
    fn a_key_changed_to_another_kind_shows_the_same_view() {
        let pos: Vec<[f64; 3]> = (0..400).map(|t| [t as f64 * 3.0, t as f64 * 10.0, 0.0]).collect();
        let follow = Follow { pos: &pos, first: 0, clip_start: 20.0, tickrate: 100.0 };
        // The clip's 1.5 s is tick 170.
        let feet = [510.0, 1700.0, 0.0];
        let (cam, angles) = ([620.0, 1610.0, 70.0], [12.0, 160.0]);
        let holds = [Hold::Player, Hold::Tripod, Hold::Still];
        for from in holds {
            let k = CameraKey { freeze: 0.75, ..key_from_view(&follow, 1.5, from, cam, angles, 8.0, 60.0, feet) };
            for to in holds {
                let c = change_hold(&follow, &k, to);
                assert_shows(&follow, &c, feet, cam, angles);
                let back = change_hold(&follow, &c, from);
                let close = |a: f64, b: f64| (a - b).abs() < 1e-6;
                assert_eq!(c.hold, to);
                assert!(
                    close(back.pitch, k.pitch)
                        && turn(back.yaw, k.yaw).abs() < 1e-6
                        && close(back.distance, k.distance)
                        && close(back.height, k.height)
                        && turn(back.angle, k.angle).abs() < 1e-6
                        && (0..3).all(|i| close(back.pos[i], k.pos[i])),
                    "{from:?} -> {to:?}: {k:?} vs {back:?}"
                );
                assert_eq!((c.roll, c.fov, c.t, c.freeze), (8.0, 60.0, 1.5, 0.75));
            }
        }
    }

    #[test]
    fn into_a_tripod_and_back_round_the_player() {
        let pos: Vec<[f64; 3]> = (0..400).map(|t| [0.0, t as f64 * 10.0, 0.0]).collect();
        let follow = Follow { pos: &pos, first: 0, clip_start: 0.0, tickrate: 100.0 };
        let mut tripod = CameraKey::new(1.0, Preset::Free);
        (tripod.hold, tripod.pos) = (Hold::Tripod, [500.0, 2000.0, 100.0]);
        let cam = Camera {
            keys: vec![
                CameraKey::new(0.0, Preset::Chase),
                tripod.clone(),
                CameraKey { t: 2.0, ..tripod },
                CameraKey::new(3.0, Preset::Chase),
            ],
        };
        let f = path_file(&cam, &Speed::default().timeline(3.5), std::slice::from_ref(&follow), 2, 3.5);
        let (chase, mid, held) = (line(&f, "0.0000 "), line(&f, "0.5000 "), line(&f, "1.5000 "));
        assert_eq!((chase[8], chase[9]), (0.0, 0.0), "round the player: {chase:?}");
        assert!((mid[8] - 0.5).abs() < 1e-3 && (mid[9] - 0.5).abs() < 1e-3, "halfway: {mid:?}");
        assert_eq!((held[0], held[1], held[2], held[8], held[9]), (500.0, 2000.0, 100.0, 1.0, 1.0));
        assert_eq!(line(&f, "3.2000 ")[8], 0.0);
    }
}

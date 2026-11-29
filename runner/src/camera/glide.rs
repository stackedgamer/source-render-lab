// Free keys in a row glide through the ones between instead of stopping at each: a monotone cubic per value.

use super::path::{turn, Key};
use super::{CameraKey, Preset};

/// Keys a glide runs through: free, held the same way (riding, tripod or still), on the same runner.
pub(super) fn joins(a: &CameraKey, b: &CameraKey) -> bool {
    a.preset == Preset::Free && b.preset == Preset::Free && a.hold == b.hold && a.runner() == b.runner()
}

/// The values that glide, angles (indexes 0 and 5) unwrapped by the caller.
fn values(k: &CameraKey) -> [f64; 7] {
    if k.in_world() {
        [k.yaw, k.pos[0], k.pos[1], k.pos[2], k.pitch, k.roll, k.fov]
    } else {
        [k.angle, k.distance, k.height, k.fov, k.pitch, k.yaw, k.roll]
    }
}

fn with_values(k: &CameraKey, v: [f64; 7]) -> CameraKey {
    let mut out = k.clone();
    if k.in_world() {
        (out.yaw, out.pos, out.pitch, out.roll, out.fov) = (v[0], [v[1], v[2], v[3]], v[4], v[5], v[6]);
    } else {
        (out.angle, out.distance, out.height, out.fov, out.pitch, out.yaw, out.roll) =
            (v[0], v[1], v[2], v[3], v[4], v[5], v[6]);
    }
    out
}

/// Key k's values, its angles the short way round from `from`'s (so a glide never spins the long way).
fn unwrapped(k: &CameraKey, from: &[f64; 7]) -> [f64; 7] {
    let mut v = values(k);
    for i in [0, 5] {
        v[i] = from[i] + turn(from[i], v[i]);
    }
    v
}

/// The slope at a key between slopes d0 (before) and d1 (after), over h0 and h1 seconds
/// (Fritsch-Carlson): none where the value turns back or stops, so it never overshoots a key.
fn slope(d0: f64, d1: f64, h0: f64, h1: f64) -> f64 {
    if d0 * d1 <= 0.0 || h0 <= 0.0 || h1 <= 0.0 {
        return 0.0;
    }
    let (w0, w1) = (2.0 * h1 + h0, h1 + 2.0 * h0);
    (w0 + w1) / (w0 / d0 + w1 / d1)
}

/// The key the camera is on at `video`, between keys i - 1 and i (which `joins`): moving through
/// the keys either side that join too, still only at the glide's first and last key.
pub(super) fn key_at(keys: &[Key], i: usize, video: f64) -> CameraKey {
    let (a, b) = (&keys[i - 1], &keys[i]);
    let pa = values(a.key);
    let pb = unwrapped(b.key, &pa);
    let before =
        (i >= 2 && joins(keys[i - 2].key, a.key)).then(|| (unwrapped(keys[i - 2].key, &pa), keys[i - 2].video));
    let after = keys.get(i + 1).filter(|n| joins(b.key, n.key)).map(|n| (unwrapped(n.key, &pb), n.video));
    let h = b.video - a.video;
    let s = if h > 0.0 { ((video - a.video) / h).clamp(0.0, 1.0) } else { 1.0 };
    // Hermite: at s the value from both ends and their slopes (per second, so times h).
    let (h00, h10, h01, h11) = (
        2.0 * s.powi(3) - 3.0 * s * s + 1.0,
        s.powi(3) - 2.0 * s * s + s,
        3.0 * s * s - 2.0 * s.powi(3),
        s.powi(3) - s * s,
    );
    let mut v = [0.0; 7];
    for c in 0..7 {
        let d = if h > 0.0 { (pb[c] - pa[c]) / h } else { 0.0 };
        let ma = before.map_or(0.0, |(p, t)| slope((pa[c] - p[c]) / (a.video - t).max(1e-9), d, a.video - t, h));
        let mb = after.map_or(0.0, |(n, t)| slope(d, (n[c] - pb[c]) / (t - b.video).max(1e-9), h, t - b.video));
        v[c] = h00 * pa[c] + h10 * h * ma + h01 * pb[c] + h11 * h * mb;
    }
    with_values(b.key, v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Hold;

    fn free(t: f64, angle: f64) -> CameraKey {
        CameraKey { angle, distance: 200.0, ..CameraKey::new(t, Preset::Free) }
    }

    fn placed(keys: &[CameraKey]) -> Vec<Key<'_>> {
        keys.iter().map(|k| Key { key: k, video: k.t, run: 0, spin: 0.0 }).collect()
    }

    fn angle(keys: &[Key], v: f64) -> f64 {
        let i = keys.partition_point(|k| k.video <= v);
        key_at(keys, i, v).angle
    }

    #[test]
    fn keeps_moving_through_a_key_between() {
        let k = [free(0.0, 0.0), free(1.0, 30.0), free(2.0, 60.0)];
        let keys = placed(&k);
        // Through the middle key at full speed (30°/s), not stopped there.
        let speed = (angle(&keys, 1.01) - angle(&keys, 0.99)) / 0.02;
        assert!((speed - 30.0).abs() < 1.0, "{speed}");
        assert!((angle(&keys, 1.0) - 30.0).abs() < 1e-9);
        // Still eased at the ends.
        assert!(angle(&keys, 0.01).abs() < 0.01 && (angle(&keys, 1.99) - 60.0).abs() < 0.01);
    }

    #[test]
    fn two_keys_ease_as_before_and_turning_back_stops() {
        let k = [free(0.0, 0.0), free(1.0, 40.0)];
        let keys = placed(&k);
        let eased = super::super::speed::ease(0.3) * 40.0;
        assert!((angle(&keys, 0.3) - eased).abs() < 1e-9);
        // Out and back: it stops at the turn, never past it.
        let k = [free(0.0, 0.0), free(1.0, 40.0), free(2.0, 0.0)];
        let keys = placed(&k);
        assert!((0..200).all(|i| angle(&keys, i as f64 * 0.01) <= 40.0 + 1e-9));
        // A held key (the same again) stops there too.
        let k = [free(0.0, 0.0), free(1.0, 40.0), free(3.0, 40.0)];
        let keys = placed(&k);
        assert!((0..300).all(|i| angle(&keys, i as f64 * 0.01) <= 40.0 + 1e-9));
    }

    #[test]
    fn the_short_way_round_and_only_with_its_own_kind() {
        let k = [free(0.0, 170.0), free(1.0, -170.0)];
        let keys = placed(&k);
        assert!((angle(&keys, 0.5) - 180.0).abs() < 1e-9, "{}", angle(&keys, 0.5));
        let still = CameraKey { hold: Hold::Still, ..free(0.0, 0.0) };
        assert!(!joins(&still, &free(1.0, 0.0)) && joins(&free(0.0, 0.0), &free(1.0, 9.0)));
    }
}

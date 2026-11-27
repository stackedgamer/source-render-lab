// The test scene the live preview runs through: an endless straight bhop
// corridor with pillars and blocks, real CS:S jumps, and a view that swings once
// per jump. Geometry and camera only; gpu.rs draws it.

/// The run speed the preview starts at, u/s.
pub const SPEED: f32 = 1043.0;
/// A real CS:S jump: take-off speed and gravity (0.755 s in the air).
pub(crate) const JUMP_VZ: f32 = 301.993;
pub(crate) const GRAVITY: f32 = 800.0;
pub(crate) const JUMP_S: f32 = 2.0 * JUMP_VZ / GRAVITY;
pub(crate) const EYE_Z: f32 = 64.0;
/// The view's swing to each side at Strafe 1 (one swing per jump).
pub const MAX_SWING_DEG: f32 = 110.0;
/// CS:S at fov 90 on a 16:9 screen (fov is defined for 4:3, "Hor+").
pub(crate) const HFOV_DEG: f32 = 106.26;
pub(crate) const PITCH_DEG: f32 = -6.0;
/// The corridor: half width, height, and the length of one stretch of
/// obstacles (each made from its own number, so it never repeats).
pub(crate) const CW: f32 = 320.0;
pub(crate) const CH: f32 = 448.0;
pub(crate) const SEG: f32 = 384.0;
/// Positions are kept relative to a multiple of this, so they stay exact
/// however long it runs (a multiple of every pattern on the floor).
pub(crate) const REBASE: f64 = SEG as f64 * 256.0;

/// The strip's moment, in jumps from the start: a jump start (the view turns
/// fastest there) with a pillar close ahead. The run's distance at that moment
/// stays the same at any speed, so the stills always show the same place.
pub(crate) const STILL_JUMPS: f64 = 2.0;

pub(crate) type Cam = ([f32; 3], [f32; 3], [f32; 3], [f32; 3]);

pub(crate) fn still_t() -> f64 {
    STILL_JUMPS * JUMP_S as f64
}

/// A unit cube: position and outward normal per vertex, 36 vertices.
pub(crate) fn cube() -> Vec<f32> {
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        ([1.0, 0.0, 0.0], [[1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [1.0, 1.0, 1.0], [1.0, 0.0, 1.0]]),
        ([-1.0, 0.0, 0.0], [[0.0, 1.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 1.0]]),
        ([0.0, 1.0, 0.0], [[1.0, 1.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.0, 1.0], [1.0, 1.0, 1.0]]),
        ([0.0, -1.0, 0.0], [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 0.0, 1.0]]),
        ([0.0, 0.0, 1.0], [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0]]),
        ([0.0, 0.0, -1.0], [[0.0, 1.0, 0.0], [1.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 0.0]]),
    ];
    let mut v = vec![];
    for (n, q) in faces {
        for i in [0, 1, 2, 0, 2, 3] {
            v.extend_from_slice(&q[i]);
            v.extend_from_slice(&n);
        }
    }
    v
}

pub(crate) fn srgb_to_lin(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
pub(crate) fn hex(h: u32) -> [f32; 3] {
    [
        srgb_to_lin(((h >> 16) & 255) as f32 / 255.0),
        srgb_to_lin(((h >> 8) & 255) as f32 / 255.0),
        srgb_to_lin((h & 255) as f32 / 255.0),
    ]
}

pub(crate) fn hash(k: i64) -> u64 {
    let mut z = (k as u64).wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Pillars and blocks of one stretch of corridor, all at least 100 units from
/// the middle (the camera's line): (min, max, colour, kind).
pub(crate) fn segment(k: i64, base: f64, out: &mut Vec<f32>) {
    let h = hash(k);
    let bits = |s: u32, n: u64| (h >> s) % n;
    let x0 = (k as f64 * SEG as f64 - base) as f32;
    let palette = [0xb9bcc1, 0x4fb3a9, 0xe08a3c, 0x8f6fd1, 0xd65f5f, 0x5f8fd6, 0xb9bcc1, 0x9aa0a8];
    let mut push = |min: [f32; 3], max: [f32; 3], col: u32, kind: f32| {
        out.extend_from_slice(&min);
        out.extend_from_slice(&max);
        out.extend_from_slice(&hex(col));
        out.push(kind);
    };
    // Pillars by the walls, one per side some of the time.
    for (side, bit) in [(1.0f32, 0u32), (-1.0, 1)] {
        if (h >> bit) & 1 == 1 {
            let x = x0 + bits(8, 280) as f32;
            let size = 64.0 + bits(16, 40) as f32;
            let y = side * (CW - 40.0 - size / 2.0 - bits(20, 60) as f32);
            push([x, y - size / 2.0, 0.0], [x + size, y + size / 2.0, CH], palette[bits(24, 8) as usize], 1.0);
        }
    }
    // A pillar close to the line, about every third stretch: near things smear most.
    if bits(28, 3) == 0 {
        let side = if (h >> 31) & 1 == 1 { 1.0 } else { -1.0 };
        let x = x0 + bits(32, 300) as f32;
        let y = side * (130.0 + bits(36, 40) as f32);
        push([x, y - 28.0, 0.0], [x + 56.0, y + 28.0, CH], 0xb9bcc1, 1.0);
    }
    // A low block to one side.
    if bits(40, 2) == 0 {
        let side = if (h >> 42) & 1 == 1 { 1.0 } else { -1.0 };
        let (len, wid, hgt) = (128.0 + bits(44, 128) as f32, 96.0 + bits(48, 64) as f32, 32.0 + bits(52, 64) as f32);
        let inner = 110.0 + bits(56, 40) as f32;
        let (y0, y1) = if side > 0.0 { (inner, inner + wid) } else { (-inner - wid, -inner) };
        let x = x0 + bits(60, 200) as f32;
        let col = if bits(4, 2) == 0 { 0xd8b23a } else { 0x9aa0a8 };
        push([x, y0, 0.0], [x + len, y1, hgt], col, 2.0);
    }
}

/// Most boxes the preview's ambient occlusion looks at.
pub(crate) const AO_BOXES: usize = 40;

/// The pillars and blocks near the camera, for ambient occlusion and bounced
/// light: mins, maxes, linear colours.
pub(crate) type NearBoxes = (Vec<f32>, Vec<f32>, Vec<f32>);

/// Of the pillars and blocks in `inst` (place's instances, 10 floats each),
/// those near the camera at `x`, where corner shadows and bounced light show.
pub(crate) fn near_boxes(inst: &[f32], x: f32) -> NearBoxes {
    let (mut mins, mut maxs, mut cols) = (vec![], vec![], vec![]);
    for b in inst.chunks(10).filter(|b| b[3] > x - 1500.0 && b[0] < x + 3000.0).take(AO_BOXES) {
        mins.extend_from_slice(&b[0..3]);
        maxs.extend_from_slice(&b[3..6]);
        cols.extend_from_slice(&b[6..9]);
    }
    (mins, maxs, cols)
}

/// The camera at `t` seconds and `x` along the corridor (relative to the
/// rebase point): (eye, forward, right, up).
pub(crate) fn camera(t: f64, x: f32, swing_deg: f32) -> ([f32; 3], [f32; 3], [f32; 3], [f32; 3]) {
    let tau = (t as f32).rem_euclid(JUMP_S);
    let z = EYE_Z + JUMP_VZ * tau - 0.5 * GRAVITY * tau * tau;
    // One swing per jump: left during one, right during the next.
    let phase = (t / JUMP_S as f64 * std::f64::consts::PI) as f32;
    let yaw = (swing_deg * phase.sin()).to_radians();
    let pitch = PITCH_DEG.to_radians();
    let fwd = [pitch.cos() * yaw.cos(), pitch.cos() * yaw.sin(), pitch.sin()];
    let right = [yaw.sin(), -yaw.cos(), 0.0];
    let up = [-pitch.sin() * yaw.cos(), -pitch.sin() * yaw.sin(), pitch.cos()];
    ([x, 0.0, z], fwd, right, up)
}

/// View and projection in one, column-major, with a sub-pixel jitter.
pub(crate) fn view_proj(
    cam: ([f32; 3], [f32; 3], [f32; 3], [f32; 3]),
    w: i32,
    h: i32,
    jitter: (f32, f32),
) -> [f32; 16] {
    let (o, f, r, u) = cam;
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let tan_h = (HFOV_DEG.to_radians() / 2.0).tan();
    let tan_v = tan_h * h as f32 / w as f32;
    let (near, far) = (4.0f32, 40000.0f32);
    let (jx, jy) = (2.0 * jitter.0 / w as f32, 2.0 * jitter.1 / h as f32);
    // Rows of the view matrix (camera looks down -z).
    let v = [
        [r[0], r[1], r[2], -dot(r, o)],
        [u[0], u[1], u[2], -dot(u, o)],
        [-f[0], -f[1], -f[2], dot(f, o)],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let p = [
        [1.0 / tan_h, 0.0, -jx, 0.0],
        [0.0, 1.0 / tan_v, -jy, 0.0],
        [0.0, 0.0, (far + near) / (near - far), 2.0 * far * near / (near - far)],
        [0.0, 0.0, -1.0, 0.0],
    ];
    let mut m = [0.0f32; 16];
    for i in 0..4 {
        for j in 0..4 {
            m[j * 4 + i] = (0..4).map(|k| p[i][k] * v[k][j]).sum();
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The obstacles never reach the camera's line (y = 0), whatever the stretch.
    #[test]
    fn path_is_clear() {
        let mut v = vec![];
        for k in -2000..2000 {
            segment(k, 0.0, &mut v);
        }
        for b in v.chunks(10) {
            let (y0, y1) = (b[1], b[4]);
            assert!(y0 >= 100.0 || y1 <= -100.0, "an obstacle at y {y0}..{y1}");
            assert!(y0 >= -CW && y1 <= CW);
        }
    }
}

// Motion blur's gap fill: how the camera moved between two game frames, for depth.wgsl to work out how far each point moved on screen.

use super::look::{View, tangents};

/// Source's AngleVectors: the camera's right, up and forward in the map's
/// coordinates (x, y, z up), from pitch (down positive), yaw and roll in degrees.
pub(crate) fn basis(v: &View) -> [[f64; 3]; 3] {
    let (sp, cp) = (v.pitch as f64).to_radians().sin_cos();
    let (sy, cy) = (v.yaw as f64).to_radians().sin_cos();
    let (sr, cr) = (v.roll as f64).to_radians().sin_cos();
    [
        [-sr * sp * cy + cr * sy, -sr * sp * sy - cr * cy, -sr * cp],
        [cr * sp * cy + sr * sy, cr * sp * sy - sr * cy, cr * cp],
        [cp * cy, cp * sy, -sp],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// What depth.wgsl `look_at` takes for the gap fill (4 vec4s): the rotation
/// and shift that carry a point from this frame's camera (x right, y up, z
/// ahead) into the frame before's, one row each with the shift in w, then the
/// frame before's tangents of half its field of view and 1 if it is known.
/// None before = no motion (the first frame, or a camera the clock can't tell),
/// and so is a cut: a teleport or a jump to another camera is not motion to smear.
pub(super) fn header(now: &View, before: Option<&View>, w: u32, h: u32) -> [f32; 16] {
    const STILL: [f32; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 0.0];
    let Some(before) = before.filter(|b| b.fov.is_some() && now.fov.is_some()) else {
        return STILL;
    };
    let (a, b) = (basis(now), basis(before));
    let moved = [0, 1, 2].map(|i| now.origin[i] as f64 - before.origin[i] as f64);
    if is_cut(&a, &b, moved) {
        return STILL;
    }
    let mut out = [0.0f32; 16];
    for r in 0..3 {
        for c in 0..3 {
            out[r * 4 + c] = dot(b[r], a[c]) as f32;
        }
        out[r * 4 + 3] = dot(b[r], moved) as f32;
    }
    let (tx, ty) = tangents(before, w, h);
    out[12..].copy_from_slice(&[tx, ty, 1.0, 0.0]);
    out
}

/// A jump no camera makes in one game step: farther than 64 units (a
/// bunnyhopper at 10000 u/s moves 10 units a step even at 16 blur samples) or
/// a turn past 30 degrees (a fast flick is a few degrees a step).
fn is_cut(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3], moved: [f64; 3]) -> bool {
    let turned = dot(a[2], b[2]).min(dot(a[1], b[1]));
    dot(moved, moved) > 64.0 * 64.0 || turned < 30f64.to_radians().cos()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(pitch: f32, yaw: f32, roll: f32, origin: [f32; 3]) -> View {
        View {
            fov: Some(106.0),
            pitch,
            yaw,
            roll,
            origin,
            focus: None,
            time: None,
            far: None,
            players: Default::default(),
        }
    }

    /// A point ahead of the camera, carried into the frame before's camera.
    fn carry(m: &[f32; 16], p: [f32; 3]) -> [f32; 3] {
        [0, 1, 2].map(|r| m[r * 4] * p[0] + m[r * 4 + 1] * p[1] + m[r * 4 + 2] * p[2] + m[r * 4 + 3])
    }

    #[test]
    fn still_camera_moves_nothing() {
        let v = view(10.0, 135.0, 3.0, [100.0, -2000.0, 64.0]);
        let m = header(&v, Some(&v), 1920, 1080);
        let p = carry(&m, [30.0, -12.0, 400.0]);
        for (a, b) in p.iter().zip([30.0, -12.0, 400.0]) {
            assert!((a - b).abs() < 1e-3, "{p:?}");
        }
        assert_eq!(m[14], 1.0);
        assert_eq!(header(&v, None, 1920, 1080)[14], 0.0);
    }

    #[test]
    fn turning_left_moves_the_picture_right() {
        // Yaw grows turning left: a point straight ahead now was left of the
        // view before (the camera had not turned yet), so the picture moved right.
        let now = view(0.0, 10.0, 0.0, [0.0; 3]);
        let before = view(0.0, 9.0, 0.0, [0.0; 3]);
        let p = carry(&header(&now, Some(&before), 1920, 1080), [0.0, 0.0, 100.0]);
        assert!(p[0] < -1.0 && p[1].abs() < 1e-3, "{p:?}");
        // Stepping forward: a point ahead was farther away before.
        let now = view(0.0, 0.0, 0.0, [10.0, 0.0, 0.0]);
        let before = view(0.0, 0.0, 0.0, [0.0; 3]);
        let p = carry(&header(&now, Some(&before), 1920, 1080), [0.0, 0.0, 100.0]);
        assert!((p[2] - 110.0).abs() < 1e-3, "{p:?}");
    }

    #[test]
    fn a_teleport_is_a_cut_not_motion() {
        let before = view(0.0, 179.0, 0.0, [0.0; 3]);
        // Across yaw's wrap is a small turn, not a cut.
        assert_eq!(header(&view(0.0, -179.0, 0.0, [0.0; 3]), Some(&before), 1920, 1080)[14], 1.0);
        assert_eq!(header(&view(0.0, 179.0, 0.0, [500.0, 0.0, 0.0]), Some(&before), 1920, 1080)[14], 0.0);
        assert_eq!(header(&view(0.0, 90.0, 0.0, [0.0; 3]), Some(&before), 1920, 1080)[14], 0.0);
    }
}

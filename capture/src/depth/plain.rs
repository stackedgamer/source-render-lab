// The plain frame's camera for overcast.wgsl, which carries that frame's colours to the frames after by their place in the map.

use super::gap::basis;
use super::look::{View, tangents};

/// What overcast.wgsl `plain_colour` takes (4 vec4s): the camera's right, up
/// and forward with its position's x, y, z in w, then the tangents of half its
/// field of view and 1 if the clock told the camera (else 0: not used).
pub(super) fn camera(v: &View, w: u32, h: u32) -> [f32; 16] {
    let mut out = [0.0f32; 16];
    if v.fov.is_none() {
        return out;
    }
    for (r, axis) in basis(v).iter().enumerate() {
        out[r * 4..r * 4 + 3].copy_from_slice(&axis.map(|a| a as f32));
        out[r * 4 + 3] = v.origin[r];
    }
    let (tx, ty) = tangents(v, w, h);
    out[12..].copy_from_slice(&[tx, ty, 1.0, 0.0]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_ahead_projects_to_the_centre() {
        let v = View {
            fov: Some(90.0),
            pitch: 0.0,
            yaw: 90.0,
            roll: 0.0,
            origin: [10.0, 20.0, 30.0],
            focus: None,
            time: None,
            far: None,
            players: Default::default(),
        };
        let c = camera(&v, 1920, 1080);
        // 100 units along +y (yaw 90) from the eye.
        let rel = [0.0f32, 100.0, 0.0];
        let along = |r: usize| rel[0] * c[r * 4] + rel[1] * c[r * 4 + 1] + rel[2] * c[r * 4 + 2];
        assert!((along(2) - 100.0).abs() < 1e-3 && along(0).abs() < 1e-3 && along(1).abs() < 1e-3);
        assert_eq!(&c[3..4], &[10.0]);
        assert_eq!(c[14], 1.0);
        assert_eq!(camera(&View::default(), 1920, 1080)[14], 0.0);
    }
}

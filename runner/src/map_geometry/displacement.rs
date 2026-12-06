// Displacements as the game builds them: a grid over a four-sided face, each point moved along its own direction.

use super::bsp::{apply, f32s, i32_at, Place};
use super::{dot, winding_normal, Part, Triangle};

/// One displacement on its face (its corners in the model, the way the face
/// faces in the world): (2^power + 1)² points over the face, each moved along
/// its own direction, as triangles facing the face's way.
pub(super) fn add(
    info: &[u8],
    dispverts: &[u8],
    poly: &[[f32; 3]],
    place: &Place,
    face_normal: [f32; 3],
    each: &mut dyn FnMut(Triangle),
) {
    let (Some(start), Some(first_vert), Some(power)) = (f32s::<3>(info, 0), i32_at(info, 12), i32_at(info, 20)) else {
        return;
    };
    let side = (1usize << power.clamp(1, 4)) + 1;
    let first_vert = first_vert.max(0) as usize;
    // The corner nearest startPosition comes first.
    let s0 = (0..4).min_by(|&a, &b| dist2(poly[a], start).total_cmp(&dist2(poly[b], start))).unwrap_or(0);
    let c: Vec<[f32; 3]> = (0..4).map(|i| poly[(s0 + i) % 4]).collect();
    let mut points = Vec::with_capacity(side * side);
    for y in 0..side {
        let ty = y as f32 / (side - 1) as f32;
        let (left, right) = (lerp(c[0], c[1], ty), lerp(c[3], c[2], ty));
        for x in 0..side {
            let flat = lerp(left, right, x as f32 / (side - 1) as f32);
            let dv = 20 * (first_vert + y * side + x);
            let (dir, d) = match (f32s::<3>(dispverts, dv), f32s::<1>(dispverts, dv + 12)) {
                (Some(dir), Some([d])) => (dir, d),
                _ => ([0.0; 3], 0.0),
            };
            points.push(apply(place, [flat[0] + dir[0] * d, flat[1] + dir[1] * d, flat[2] + dir[2] * d]));
        }
    }
    let at = |x: usize, y: usize| points[y * side + x];
    let mut tris = Vec::with_capacity(2 * (side - 1) * (side - 1));
    for y in 0..side - 1 {
        for x in 0..side - 1 {
            // Alternating diagonals, as the game splits them.
            if (x + y) % 2 == 0 {
                tris.push([at(x, y), at(x + 1, y), at(x + 1, y + 1)]);
                tris.push([at(x, y), at(x + 1, y + 1), at(x, y + 1)]);
            } else {
                tris.push([at(x, y), at(x + 1, y), at(x, y + 1)]);
                tris.push([at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)]);
            }
        }
    }
    // Their winding is the same over the grid; which way is the front, the face says.
    let normals: Vec<Option<[f32; 3]>> = tris.iter().map(winding_normal).collect();
    let agree: f32 = normals.iter().flatten().map(|n| dot(*n, face_normal)).sum();
    let flip = if agree < 0.0 { -1.0 } else { 1.0 };
    for (corners, n) in tris.into_iter().zip(normals) {
        if let Some(n) = n {
            each(Triangle { corners, normal: n.map(|v| v * flip), part: Part::Brush });
        }
    }
}

fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

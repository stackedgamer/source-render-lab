// The map's triangles seen from above, cell by cell: their height at each cell's centre, their highest point in each cell, and a top surface packed for the layer.

/// No top surface in the cell: the height half is i16::MIN, the slopes 0.
pub const NO_PLANE: u32 = 0x8000;
/// The steepest slope a top surface keeps (rise per unit, about 63 degrees):
/// steeper ones are walls, which take no settled snow anyway.
const MOST_SLOPE: f32 = 127.0 / 64.0;

/// Calls `keep` with each cell whose centre the triangle `t` covers seen from
/// above and its height there (`true`); a triangle too small to cover a
/// centre, with the cell under its own centre and its centre's height (`false`).
pub fn cells_under(t: &[[f32; 3]; 3], x0: f32, y0: f32, cell: f32, keep: &mut dyn FnMut(i64, i64, f32, bool)) {
    let [a, b, c] = *t;
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    if area.abs() < 1e-6 {
        return;
    }
    let cell_of = |v: f32, o: f32| ((v - o) / cell - 0.5).floor() as i64;
    let (i0, i1) = (cell_of(a[0].min(b[0]).min(c[0]), x0), cell_of(a[0].max(b[0]).max(c[0]), x0) + 1);
    let (j0, j1) = (cell_of(a[1].min(b[1]).min(c[1]), y0), cell_of(a[1].max(b[1]).max(c[1]), y0) + 1);
    let mut covered = false;
    for j in j0..=j1 {
        let y = y0 + (j as f32 + 0.5) * cell;
        for i in i0..=i1 {
            let x = x0 + (i as f32 + 0.5) * cell;
            // Barycentric weights of (x, y) in the triangle seen from above.
            let wb = ((x - a[0]) * (c[1] - a[1]) - (y - a[1]) * (c[0] - a[0])) / area;
            let wc = ((b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])) / area;
            let wa = 1.0 - wb - wc;
            if wa >= -1e-4 && wb >= -1e-4 && wc >= -1e-4 {
                keep(i, j, wa * a[2] + wb * b[2] + wc * c[2], true);
                covered = true;
            }
        }
    }
    if !covered {
        let m = [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0, (a[2] + b[2] + c[2]) / 3.0];
        keep(((m[0] - x0) / cell) as i64, ((m[1] - y0) / cell) as i64, m[2], false);
    }
}

/// Calls `keep` with each cell the triangle `t` (seen from above) touches and
/// its highest point there: of its corners in the cell and its height at the
/// cell's corners and centre where it covers them.
pub fn cells_touched(t: &[[f32; 3]; 3], x0: f32, y0: f32, cell: f32, keep: &mut dyn FnMut(i64, i64, f32)) {
    let [a, b, c] = *t;
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    let cell_of = |v: f32, o: f32| ((v - o) / cell).floor() as i64;
    let (i0, i1) = (cell_of(a[0].min(b[0]).min(c[0]), x0), cell_of(a[0].max(b[0]).max(c[0]), x0));
    let (j0, j1) = (cell_of(a[1].min(b[1]).min(c[1]), y0), cell_of(a[1].max(b[1]).max(c[1]), y0));
    let mut top = std::collections::HashMap::<(i64, i64), f32>::new();
    let mut put = |i: i64, j: i64, z: f32| {
        let e = top.entry((i, j)).or_insert(f32::MIN);
        *e = e.max(z);
    };
    for v in [a, b, c] {
        put(cell_of(v[0], x0), cell_of(v[1], y0), v[2]);
    }
    if area.abs() >= 1e-6 {
        for j in j0..=j1 {
            for i in i0..=i1 {
                for (u, w) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (0.5, 0.5)] {
                    let (x, y) = (x0 + (i as f32 + u) * cell, y0 + (j as f32 + w) * cell);
                    let wb = ((x - a[0]) * (c[1] - a[1]) - (y - a[1]) * (c[0] - a[0])) / area;
                    let wc = ((b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])) / area;
                    let wa = 1.0 - wb - wc;
                    if wa >= -1e-4 && wb >= -1e-4 && wc >= -1e-4 {
                        put(i, j, wa * a[2] + wb * b[2] + wc * c[2]);
                    }
                }
            }
        }
    }
    for ((i, j), z) in top {
        keep(i, j, z);
    }
}

/// The triangle's slope seen from above, as rise per unit along x and y;
/// None for an upright one.
pub fn slope(t: &[[f32; 3]; 3]) -> Option<[f32; 2]> {
    let [a, b, c] = *t;
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    if area.abs() < 1e-3 {
        return None;
    }
    let gx = ((b[2] - a[2]) * (c[1] - a[1]) - (c[2] - a[2]) * (b[1] - a[1])) / area;
    let gy = ((b[0] - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (b[2] - a[2])) / area;
    Some([gx, gy])
}

/// A top surface for the layer: its height at the cell's centre in half
/// units (i16) in the low half, its rise per unit along x then y times 64
/// (i8 each) in the high.
pub fn pack_plane(z: f32, g: [f32; 2]) -> u32 {
    let h = (z * 2.0).round().clamp(-32767.0, 32767.0) as i16 as u16 as u32;
    let s = |v: f32| (v.clamp(-MOST_SLOPE, MOST_SLOPE) * 64.0).round() as i8 as u8 as u32;
    h | s(g[0]) << 16 | s(g[1]) << 24
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slope_is_its_rise_per_unit_and_packs_back() {
        let ramp = [[0.0, 0.0, 10.0], [40.0, 0.0, 30.0], [0.0, 40.0, 0.0]];
        let g = slope(&ramp).unwrap();
        assert!((g[0] - 0.5).abs() < 1e-5 && (g[1] + 0.25).abs() < 1e-5);
        assert_eq!(slope(&[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 0.0, 30.0]]), None);
        let p = pack_plane(-100.25, g);
        assert_eq!(p & 0xffff, (-201i16) as u16 as u32);
        assert_eq!((p >> 16) as u8 as i8, 32);
        assert_eq!((p >> 24) as u8 as i8, -16);
        // A wall's slope is kept at the steepest.
        assert_eq!((pack_plane(0.0, [9.0, 0.0]) >> 16) as u8 as i8, 127);
    }
}

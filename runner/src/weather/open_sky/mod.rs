// Where the sky is open and where snow settles (docs/weather.md): per cell of the map seen from above, the height of the highest surface that shelters what is under it, of the highest surface at all and the top surface's plane; made once per map, cached in data/maps, read by the capture layer.

mod file;
mod raster;

use crate::game::profile::Profile;
use crate::map_geometry::{self, Part, Triangle};
use crate::session::Lab;
use raster::{cells_touched, cells_under, pack_plane, slope, NO_PLANE};
use std::path::PathBuf;
use std::time::Instant;

/// A cell's side in game units (a player is 32 wide).
const CELL: f32 = 4.0;
/// Past this many cells they grow, so a huge map's file stays tens of megabytes.
const MAX_CELLS: u64 = 16 << 20;
/// A cell nothing shelters.
pub const OPEN: i16 = i16::MIN;

#[derive(Debug, PartialEq)]
pub struct OpenSky {
    pub x0: f32,
    pub y0: f32,
    pub cell: f32,
    pub w: u32,
    pub h: u32,
    pub heights: Vec<i16>,
    /// Per two by two cells (rows of `band_size`), where leaves are the top
    /// of any of them: the lowest and highest of those leaves; OPEN both where
    /// none are. Snow settles through a tree's crown there.
    pub leaves: Vec<[i16; 2]>,
    /// Per cell the highest point anywhere in it of the map's own surfaces
    /// (sheltering or not, but trees: a player under one; OPEN where there are
    /// none): what stands higher in the air, a player, takes no settled snow.
    pub tops: Vec<i16>,
    /// Per cell the top surface over its centre (but trees'), packed
    /// (`raster::pack_plane`: its height there and its slope; NO_PLANE where
    /// none): settled snow lies on it, so the layer finds where by the map's
    /// shape, not by the view (a slope or a block's top far away read
    /// differently from the screen's depth as the camera neared).
    pub planes: Vec<u32>,
}

/// Whether a triangle keeps rain and snow off what is under it: a brush face
/// or displacement only by its underside (one seen from below only from
/// its back isn't drawn there, so it can't be a roof either); a prop's either
/// way, as its roofs and leaves are often single-sided.
fn shelters(t: &Triangle) -> bool {
    match t.part {
        Part::Brush => t.normal[2] < -0.02,
        Part::Prop | Part::Leaves | Part::Tree => t.normal[2].abs() > 0.02,
    }
}

/// A triangle of the map seen from above: whether it is a leaf, part of a
/// tree (leaves, trunk, branches) and whether it shelters.
pub struct Tri {
    pub corners: [[f32; 3]; 3],
    pub leaf: bool,
    pub tree: bool,
    pub shelters: bool,
}

/// The leaf band's columns and rows for a grid of `w` by `h` cells.
pub fn band_size(w: u32, h: u32) -> (u32, u32) {
    (w.div_ceil(2), h.div_ceil(2))
}

impl OpenSky {
    /// The highest point of the sheltering triangles over each cell's centre,
    /// the leaf band where leaves are the top, and the highest point of all
    /// but trees anywhere in each cell.
    pub fn from_triangles(tris: &[Tri]) -> OpenSky {
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in tris.iter().flat_map(|t| t.corners.iter()) {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        if tris.is_empty() {
            return OpenSky {
                x0: 0.0,
                y0: 0.0,
                cell: CELL,
                w: 0,
                h: 0,
                heights: vec![],
                leaves: vec![],
                tops: vec![],
                planes: vec![],
            };
        }
        let mut cell = CELL;
        let size = |cell: f32| (((hi[0] - lo[0]) / cell).ceil() as u64 + 1, ((hi[1] - lo[1]) / cell).ceil() as u64 + 1);
        while size(cell).0 * size(cell).1 > MAX_CELLS {
            cell *= 2.0;
        }
        let (w, h) = size(cell);
        let (x0, y0) = (lo[0], lo[1]);
        let cells = (w * h) as usize;
        let mut heights = vec![OPEN; cells];
        let mut tops = vec![OPEN; cells];
        let mut top_z = vec![f32::MIN; cells];
        let mut planes = vec![NO_PLANE; cells];
        // Per cell the highest and lowest leaf over its centre.
        let (mut leaf_top, mut leaf_low) = (vec![OPEN; cells], vec![i16::MAX; cells]);
        for t in tris {
            let g = if t.tree { None } else { slope(&t.corners) };
            cells_under(&t.corners, x0, y0, cell, &mut |i, j, z, centre| {
                if i >= 0 && j >= 0 && (i as u64) < w && (j as u64) < h {
                    let v = z.round().clamp(-32767.0, 32767.0) as i16;
                    let k = (j as u64 * w + i as u64) as usize;
                    // The highest surface over the centre is where snow lies (a
                    // single-sided roof's back as well as a floor's front).
                    if let Some(g) = g.filter(|_| centre && z > top_z[k]) {
                        top_z[k] = z;
                        planes[k] = pack_plane(z, g);
                    }
                    if !t.shelters {
                        return;
                    }
                    heights[k] = heights[k].max(v);
                    if t.leaf {
                        leaf_top[k] = leaf_top[k].max(v);
                        leaf_low[k] = leaf_low[k].min(v);
                    }
                }
            });
        }
        for t in tris.iter().filter(|t| !t.tree) {
            cells_touched(&t.corners, x0, y0, cell, &mut |i, j, z| {
                if i >= 0 && j >= 0 && (i as u64) < w && (j as u64) < h {
                    let k = (j as u64 * w + i as u64) as usize;
                    tops[k] = tops[k].max(z.round().clamp(-32767.0, 32767.0) as i16);
                }
            });
        }
        let (bw, bh) = band_size(w as u32, h as u32);
        let mut leaves = vec![[OPEN; 2]; (bw * bh) as usize];
        for k in 0..cells {
            // Leaves under a roof or a branch's solid top aren't a crown the weather reaches.
            if leaf_top[k] == OPEN || leaf_top[k] < heights[k].saturating_sub(1) {
                continue;
            }
            let (i, j) = (k as u64 % w, k as u64 / w);
            let band = &mut leaves[((j / 2) * bw as u64 + i / 2) as usize];
            band[0] = if band[0] == OPEN { leaf_low[k] } else { band[0].min(leaf_low[k]) };
            band[1] = band[1].max(leaf_top[k]);
        }
        OpenSky { x0, y0, cell, w: w as u32, h: h as u32, heights, leaves, tops, planes }
    }

    /// How high the shelter over (x, y) is, None where the sky is open.
    pub fn height(&self, x: f32, y: f32) -> Option<f32> {
        let (i, j) = (((x - self.x0) / self.cell).floor(), ((y - self.y0) / self.cell).floor());
        if i < 0.0 || j < 0.0 || i >= self.w as f32 || j >= self.h as f32 {
            return None;
        }
        let v = self.heights[(j as u32 * self.w + i as u32) as usize];
        (v != OPEN).then_some(v as f32)
    }
}

/// The open-sky file of `map` for the layer (`SRL_CAPTURE_OPEN_SKY`), made if
/// the cache has none for this map file; and a line saying how it went.
pub fn for_map(lab: &Lab, game: &'static Profile, map: &str) -> Result<(PathBuf, String), String> {
    let bsp = crate::game::install::map_file(lab, game, map).ok_or_else(|| format!("{map}.bsp isn't there"))?;
    let key = file::key(&bsp).ok_or_else(|| format!("{} can't be read", bsp.display()))?;
    let path = lab.root.join("data").join("maps").join(format!("{map}.open-sky"));
    if file::cached(&path, key) {
        return Ok((path, format!("open sky: {map}'s from the cache")));
    }
    let started = Instant::now();
    let mut tris = vec![];
    let summary = map_geometry::read(&bsp, game, lab, |t| {
        let tree = matches!(t.part, Part::Leaves | Part::Tree);
        tris.push(Tri { corners: t.corners, leaf: t.part == Part::Leaves, tree, shelters: shelters(&t) });
    })?;
    let sky = OpenSky::from_triangles(&tris);
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| format!("{}: {e}", path.display()))?;
    crate::session::write_atomic(&path, &sky.to_bytes(key)).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut line = format!(
        "open sky: made for {map} in {:.1} s, {}x{} cells of {} units from {} of {} triangles{}",
        started.elapsed().as_secs_f64(),
        sky.w,
        sky.h,
        sky.cell,
        tris.iter().filter(|t| t.shelters).count(),
        summary.triangles,
        if summary.skybox_left_out { ", the 3D skybox left out" } else { "" }
    );
    if !summary.missing_props.is_empty() {
        line.push_str(&format!("; models not found: {}", summary.missing_props.join(", ")));
    }
    Ok((path, line))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tri(corners: [[f32; 3]; 3], nz: f32, part: Part) -> Triangle {
        Triangle { corners, normal: [0.0, 0.0, nz], part }
    }

    fn shelter(corners: [[f32; 3]; 3], leaf: bool) -> Tri {
        Tri { corners, leaf, tree: leaf, shelters: true }
    }

    #[test]
    fn a_roof_shelters_what_is_under_it_and_nothing_beside() {
        let roof = [
            [[0.0, 0.0, 100.0], [64.0, 0.0, 100.0], [64.0, 64.0, 100.0]],
            [[0.0, 0.0, 100.0], [64.0, 64.0, 100.0], [0.0, 64.0, 100.0]],
        ];
        let mut tris: Vec<_> = roof.iter().map(|t| shelter(*t, false)).collect();
        tris.push(shelter([[200.0, 200.0, 0.0], [204.0, 200.0, 0.0], [200.0, 204.0, 0.0]], false));
        // A floor facing up under the roof shelters nothing but is the top there.
        tris.push(Tri {
            corners: [[0.0, 0.0, 0.0], [64.0, 0.0, 0.0], [0.0, 64.0, 0.0]],
            leaf: false,
            tree: false,
            shelters: false,
        });
        let sky = OpenSky::from_triangles(&tris);
        assert_eq!(sky.height(10.0, 50.0), Some(100.0));
        assert_eq!(sky.height(120.0, 120.0), None);
        assert_eq!(sky.height(-50.0, 10.0), None);
        let top = |x: f32, y: f32| {
            sky.tops[(((y - sky.y0) / sky.cell) as u32 * sky.w + ((x - sky.x0) / sky.cell) as u32) as usize]
        };
        assert_eq!(top(10.0, 10.0), 100);
        assert_eq!(top(120.0, 120.0), OPEN);
        // A triangle only grazing a cell (no centre covered) still sets its top.
        let edge = OpenSky::from_triangles(&[
            Tri {
                corners: [[0.0, 0.0, 0.0], [64.0, 0.0, 0.0], [0.0, 64.0, 0.0]],
                leaf: false,
                tree: false,
                shelters: false,
            },
            Tri {
                corners: [[0.0, 0.0, 50.0], [1.0, 0.0, 50.0], [0.0, 1.0, 50.0]],
                leaf: false,
                tree: false,
                shelters: false,
            },
        ]);
        assert_eq!(edge.tops[0], 50);
    }

    #[test]
    fn brushes_shelter_by_their_underside_props_either_way() {
        let c = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        assert!(shelters(&tri(c, -1.0, Part::Brush)));
        assert!(!shelters(&tri(c, 1.0, Part::Brush)));
        assert!(shelters(&tri(c, 1.0, Part::Prop)));
        assert!(!shelters(&tri(c, 0.0, Part::Prop)));
        assert!(shelters(&tri(c, -1.0, Part::Leaves)));
        assert!(shelters(&tri(c, 1.0, Part::Tree)));
    }

    #[test]
    fn leaves_on_top_make_a_band_leaves_under_a_roof_none() {
        let square = |x: f32, z: f32| {
            [[[x, 0.0, z], [x + 32.0, 0.0, z], [x + 32.0, 32.0, z]], [[x, 0.0, z], [x + 32.0, 32.0, z], [x, 32.0, z]]]
        };
        let mut tris = vec![];
        // A crown from 200 to 260 over (0-32), the same leaves under a roof at 300 over (64-96).
        for (x, z, leaf) in [(0.0, 200.0, true), (0.0, 260.0, true), (64.0, 200.0, true), (64.0, 300.0, false)] {
            tris.extend(square(x, z).map(|t| shelter(t, leaf)));
        }
        let sky = OpenSky::from_triangles(&tris);
        let band = |x: f32| {
            let i = ((x - sky.x0) / sky.cell) as u32 / 2;
            sky.leaves[(((16.0 - sky.y0) / sky.cell) as u32 / 2 * band_size(sky.w, sky.h).0 + i) as usize]
        };
        assert_eq!(band(16.0), [200, 260]);
        assert_eq!(band(80.0), [OPEN, OPEN]);
    }

    #[test]
    fn snow_lies_on_the_highest_surface_with_its_slope() {
        let flat = |x0: f32, x1: f32, z: f32| {
            [[[x0, 0.0, z], [x1, 0.0, z], [x1, 64.0, z]], [[x0, 0.0, z], [x1, 64.0, z], [x0, 64.0, z]]]
        };
        let part = |c: [[f32; 3]; 3], tree: bool| Tri { corners: c, leaf: false, tree, shelters: false };
        let mut tris: Vec<Tri> = vec![];
        // A floor at 0, a block's top at 40 over x 0-32, a ramp rising 1 in 2 along x from 64 to 128.
        tris.extend(flat(0.0, 128.0, 0.0).map(|c| part(c, false)));
        tris.extend(flat(0.0, 32.0, 40.0).map(|c| part(c, false)));
        tris.push(part([[64.0, 0.0, 0.0], [128.0, 0.0, 32.0], [128.0, 64.0, 32.0]], false));
        tris.push(part([[64.0, 0.0, 0.0], [128.0, 64.0, 32.0], [64.0, 64.0, 0.0]], false));
        // A tree's trunk top over the floor counts for nothing.
        tris.push(part([[40.0, 20.0, 90.0], [56.0, 20.0, 90.0], [40.0, 36.0, 90.0]], true));
        let sky = OpenSky::from_triangles(&tris);
        let plane = |x: f32, y: f32| {
            let p = sky.planes[(((y - sky.y0) / sky.cell) as u32 * sky.w + ((x - sky.x0) / sky.cell) as u32) as usize];
            ((p & 0xffff) as u16 as i16 as f32 / 2.0, (p >> 16) as u8 as i8, (p >> 24) as u8 as i8)
        };
        assert_eq!(plane(10.0, 30.0), (40.0, 0, 0));
        assert_eq!(plane(46.0, 26.0), (0.0, 0, 0));
        let (z, gx, gy) = plane(97.0, 30.0);
        assert!((z - 16.0).abs() <= 1.0 && gx == 32 && gy == 0, "{z} {gx} {gy}");
    }

    #[test]
    fn the_file_holds_the_map_and_refuses_another() {
        let sky = OpenSky::from_triangles(&[shelter([[0.0, 0.0, 7.0], [40.0, 0.0, 7.0], [0.0, 40.0, 9.0]], true)]);
        assert!(sky.leaves.iter().any(|b| b[0] != OPEN));
        // A tree's leaves aren't the map's top: a player under them is in the air.
        assert!(sky.tops.iter().all(|t| *t == OPEN));
        assert!(sky.planes.iter().all(|p| *p == NO_PLANE));
        let b = sky.to_bytes((5, 6));
        assert_eq!(OpenSky::from_bytes(&b, (5, 6)), Some(sky));
        assert_eq!(OpenSky::from_bytes(&b, (5, 7)), None);
        assert_eq!(OpenSky::from_bytes(&b[..b.len() - 1], (5, 6)), None);
    }
}

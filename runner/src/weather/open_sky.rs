// Where the sky is open (docs/weather.md): per cell of the map seen from above, the height of the highest surface that shelters what is under it; made once per map, cached in data/maps, read by the capture layer.

use crate::game::profile::Profile;
use crate::map_geometry::{self, Part, Triangle};
use crate::session::Lab;
use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

/// A cell's side in game units (a player is 32 wide).
const CELL: f32 = 4.0;
/// Past this many cells they grow, so a huge map's file stays tens of megabytes.
const MAX_CELLS: u64 = 16 << 20;
/// A cell nothing shelters.
pub const OPEN: i16 = i16::MIN;
const MAGIC: &[u8; 8] = b"SRLOPEN1";
/// The file: the magic, the map file's size and modified time (seconds), then
/// x and y of the first cell's corner, the cell's side (f32), columns and rows
/// (u32), then a height per cell (i16, rows of increasing y), all little-endian.
const HEADER: usize = 44;

#[derive(Debug, PartialEq)]
pub struct OpenSky {
    pub x0: f32,
    pub y0: f32,
    pub cell: f32,
    pub w: u32,
    pub h: u32,
    pub heights: Vec<i16>,
}

/// Whether a triangle keeps rain and snow off what is under it: a brush face
/// or displacement only by its underside (one seen from below only from
/// its back isn't drawn there, so it can't be a roof either); a prop's either
/// way, as its roofs and leaves are often single-sided.
fn shelters(t: &Triangle) -> bool {
    match t.part {
        Part::Brush => t.normal[2] < -0.02,
        Part::Prop => t.normal[2].abs() > 0.02,
    }
}

impl OpenSky {
    /// The highest point of the triangles over each cell's centre; a triangle
    /// too small to cover a centre marks the cell under its own centre.
    pub fn from_triangles(tris: &[[[f32; 3]; 3]]) -> OpenSky {
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for p in tris.iter().flatten() {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        if tris.is_empty() {
            return OpenSky { x0: 0.0, y0: 0.0, cell: CELL, w: 0, h: 0, heights: vec![] };
        }
        let mut cell = CELL;
        let size = |cell: f32| (((hi[0] - lo[0]) / cell).ceil() as u64 + 1, ((hi[1] - lo[1]) / cell).ceil() as u64 + 1);
        while size(cell).0 * size(cell).1 > MAX_CELLS {
            cell *= 2.0;
        }
        let (w, h) = size(cell);
        let (x0, y0) = (lo[0], lo[1]);
        let mut heights = vec![OPEN; (w * h) as usize];
        let mut keep = |i: i64, j: i64, z: f32| {
            if i >= 0 && j >= 0 && (i as u64) < w && (j as u64) < h {
                let v = z.round().clamp(-32767.0, 32767.0) as i16;
                let at = &mut heights[(j as u64 * w + i as u64) as usize];
                *at = (*at).max(v);
            }
        };
        for t in tris {
            let [a, b, c] = *t;
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            if area.abs() < 1e-6 {
                continue;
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
                        keep(i, j, wa * a[2] + wb * b[2] + wc * c[2]);
                        covered = true;
                    }
                }
            }
            if !covered {
                let m = [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0, (a[2] + b[2] + c[2]) / 3.0];
                keep(((m[0] - x0) / cell) as i64, ((m[1] - y0) / cell) as i64, m[2]);
            }
        }
        OpenSky { x0, y0, cell, w: w as u32, h: h as u32, heights }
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

    fn to_bytes(&self, key: (u64, u64)) -> Vec<u8> {
        let mut b = Vec::with_capacity(HEADER + 2 * self.heights.len());
        b.extend_from_slice(MAGIC);
        b.extend_from_slice(&key.0.to_le_bytes());
        b.extend_from_slice(&key.1.to_le_bytes());
        for f in [self.x0, self.y0, self.cell] {
            b.extend_from_slice(&f.to_le_bytes());
        }
        b.extend_from_slice(&self.w.to_le_bytes());
        b.extend_from_slice(&self.h.to_le_bytes());
        for v in &self.heights {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b
    }

    /// A file as made, whichever map file it was made from.
    pub fn read(path: &Path) -> Option<OpenSky> {
        let b = std::fs::read(path).ok()?;
        let long = |o: usize| b.get(o..o + 8).map(|x| u64::from_le_bytes(x.try_into().unwrap()));
        OpenSky::from_bytes(&b, (long(8)?, long(16)?))
    }

    /// The file's contents, if they are whole and made from this map file.
    fn from_bytes(b: &[u8], key: (u64, u64)) -> Option<OpenSky> {
        let word = |o: usize| b.get(o..o + 4).map(|x| <[u8; 4]>::try_from(x).unwrap());
        let long = |o: usize| b.get(o..o + 8).map(|x| u64::from_le_bytes(x.try_into().unwrap()));
        if b.get(0..8)? != MAGIC || (long(8)?, long(16)?) != key {
            return None;
        }
        let (w, h) = (u32::from_le_bytes(word(36)?), u32::from_le_bytes(word(40)?));
        let cells = w as usize * h as usize;
        let data = b.get(HEADER..HEADER + 2 * cells)?;
        Some(OpenSky {
            x0: f32::from_le_bytes(word(24)?),
            y0: f32::from_le_bytes(word(28)?),
            cell: f32::from_le_bytes(word(32)?),
            w,
            h,
            heights: data.as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c)).collect(),
        })
    }
}

/// The map file's size and modified time: a changed map is made again.
fn key(bsp: &Path) -> Option<(u64, u64)> {
    let m = std::fs::metadata(bsp).ok()?;
    Some((m.len(), m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs()))
}

/// Whether the file at `path` was made from this map file and is whole, by its
/// header and length (the viewfinder asks again at every change of the look).
fn cached(path: &Path, key: (u64, u64)) -> bool {
    use std::io::Read;
    let mut head = [0u8; HEADER];
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let len = f.metadata().map_or(0, |m| m.len());
    if f.read_exact(&mut head).is_err() {
        return false;
    }
    let long = |o: usize| u64::from_le_bytes(head[o..o + 8].try_into().unwrap());
    let word = |o: usize| u32::from_le_bytes(head[o..o + 4].try_into().unwrap()) as u64;
    &head[0..8] == MAGIC && (long(8), long(16)) == key && len == HEADER as u64 + 2 * word(36) * word(40)
}

/// The open-sky file of `map` for the layer (`SRL_CAPTURE_OPEN_SKY`), made if
/// the cache has none for this map file; and a line saying how it went.
pub fn for_map(lab: &Lab, game: &'static Profile, map: &str) -> Result<(PathBuf, String), String> {
    let bsp = crate::game::install::map_file(lab, game, map).ok_or_else(|| format!("{map}.bsp isn't there"))?;
    let key = key(&bsp).ok_or_else(|| format!("{} can't be read", bsp.display()))?;
    let path = lab.root.join("data").join("maps").join(format!("{map}.open-sky"));
    if cached(&path, key) {
        return Ok((path, format!("open sky: {map}'s from the cache")));
    }
    let started = Instant::now();
    let mut tris = vec![];
    let summary = map_geometry::read(&bsp, game, lab, |t| {
        if shelters(&t) {
            tris.push(t.corners);
        }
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
        tris.len(),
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

    #[test]
    fn a_roof_shelters_what_is_under_it_and_nothing_beside() {
        let roof = [
            [[0.0, 0.0, 100.0], [64.0, 0.0, 100.0], [64.0, 64.0, 100.0]],
            [[0.0, 0.0, 100.0], [64.0, 64.0, 100.0], [0.0, 64.0, 100.0]],
        ];
        let mut tris = roof.to_vec();
        tris.push([[200.0, 200.0, 0.0], [204.0, 200.0, 0.0], [200.0, 204.0, 0.0]]);
        let sky = OpenSky::from_triangles(&tris);
        assert_eq!(sky.height(10.0, 50.0), Some(100.0));
        assert_eq!(sky.height(120.0, 120.0), None);
        assert_eq!(sky.height(-50.0, 10.0), None);
    }

    #[test]
    fn brushes_shelter_by_their_underside_props_either_way() {
        let c = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        assert!(shelters(&tri(c, -1.0, Part::Brush)));
        assert!(!shelters(&tri(c, 1.0, Part::Brush)));
        assert!(shelters(&tri(c, 1.0, Part::Prop)));
        assert!(!shelters(&tri(c, 0.0, Part::Prop)));
    }

    #[test]
    fn the_file_holds_the_map_and_refuses_another() {
        let sky = OpenSky::from_triangles(&[[[0.0, 0.0, 7.0], [40.0, 0.0, 7.0], [0.0, 40.0, 9.0]]]);
        let b = sky.to_bytes((5, 6));
        assert_eq!(OpenSky::from_bytes(&b, (5, 6)), Some(sky));
        assert_eq!(OpenSky::from_bytes(&b, (5, 7)), None);
        assert_eq!(OpenSky::from_bytes(&b[..b.len() - 1], (5, 6)), None);
    }
}

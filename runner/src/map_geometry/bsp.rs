// The .bsp read for the map's shape: its lumps, the faces of the world and its drawn brush entities, and which area of the BSP tree a point is in (to leave out the 3D skybox).

use super::{displacement, dot, winding_normal, Part, Triangle};
use crate::game::map_entities::{self, key, Entity};

pub(super) fn i32_at(b: &[u8], o: usize) -> Option<i32> {
    Some(i32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
pub(super) fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
pub(super) fn i16_at(b: &[u8], o: usize) -> Option<i16> {
    Some(i16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
pub(super) fn f32s<const N: usize>(b: &[u8], o: usize) -> Option<[f32; N]> {
    let s = b.get(o..o + 4 * N)?;
    Some(std::array::from_fn(|i| f32::from_le_bytes(s[4 * i..4 * i + 4].try_into().unwrap())))
}

// Lumps (Valve's bspfile.h).
const PLANES: usize = 1;
const TEXDATA: usize = 2;
const VERTEXES: usize = 3;
const NODES: usize = 5;
const TEXINFO: usize = 6;
const FACES: usize = 7;
const LEAFS: usize = 10;
const EDGES: usize = 12;
const SURFEDGES: usize = 13;
const MODELS: usize = 14;
const DISPINFO: usize = 26;
const DISP_VERTS: usize = 33;
const GAME_LUMP: usize = 35;
const TEXDATA_STRING_DATA: usize = 43;
const TEXDATA_STRING_TABLE: usize = 44;
const FACES_HDR: usize = 58;

// Texinfo flags of faces the game never draws as a surface.
const SURF_SKY2D: i32 = 0x2;
const SURF_SKY: i32 = 0x4;
const SURF_TRIGGER: i32 = 0x40;
const SURF_NODRAW: i32 = 0x80;
const SURF_HINT: i32 = 0x100;
const SURF_SKIP: i32 = 0x200;

/// Brush entities that are volumes or effects, never drawn.
const UNDRAWN: [&str; 12] = [
    "func_buyzone",
    "func_bomb_target",
    "func_hostage_rescue",
    "func_precipitation",
    "func_dustmotes",
    "func_dustcloud",
    "func_smokevolume",
    "func_areaportalwindow",
    "func_occluder",
    "func_clip_vphysics",
    "func_ladder",
    "func_nobuild",
];

/// Where players start, to tell the play area's BSP area from the skybox's.
const SPAWNS: [&str; 5] = [
    "info_player_terrorist",
    "info_player_counterterrorist",
    "info_player_start",
    "info_player_teamspawn",
    "info_player_deathmatch",
];

pub(super) struct Bsp {
    data: Vec<u8>,
    entities: Vec<Entity>,
}

/// A placement: columns forward, left, up, then the origin.
pub(super) type Place = [[f32; 3]; 4];
const IDENTITY: Place = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, 0.0]];

impl Bsp {
    /// Source maps of version 19 to 21 (CS:S, TF2, DoD:S, HL2DM) with plain
    /// lumps. Momentum's maps pack every lump with LZMA (version 20 too), and
    /// Strata's version 25 widens them: read as plain, the packed bytes sent the
    /// face walk through billions of made-up faces.
    pub(super) fn open(data: Vec<u8>) -> Result<Bsp, String> {
        if data.get(0..4) != Some(b"VBSP") {
            return Err("not a Source map (VBSP)".into());
        }
        let version = i32_at(&data, 4).unwrap_or(0);
        if !(19..=21).contains(&version) {
            return Err(format!("maps of version {version} aren't read yet"));
        }
        let map = Bsp { entities: map_entities::from_bsp(&data).unwrap_or_default(), data };
        if [MODELS, FACES, FACES_HDR, VERTEXES].iter().any(|&l| map.lump(l).starts_with(b"LZMA")) {
            return Err("maps with packed lumps (Momentum Mod's) aren't read yet".into());
        }
        Ok(map)
    }

    pub(super) fn lump(&self, i: usize) -> &[u8] {
        let h = 8 + 16 * i;
        let (Some(o), Some(l)) = (i32_at(&self.data, h), i32_at(&self.data, h + 4)) else { return &[] };
        self.data.get(o.max(0) as usize..(o.max(0) as usize).saturating_add(l.max(0) as usize)).unwrap_or(&[])
    }

    fn lump_version(&self, i: usize) -> i32 {
        i32_at(&self.data, 8 + 16 * i + 8).unwrap_or(0)
    }

    /// The game lump with this id ('sprp' = static props) and its version.
    pub(super) fn game_lump(&self, id: &[u8; 4]) -> Option<(u16, &[u8])> {
        let g = self.lump(GAME_LUMP);
        let n = i32_at(g, 0)?.max(0) as usize;
        let want = i32::from_be_bytes(*id);
        let o = (0..n).map(|i| 4 + 16 * i).find(|&o| i32_at(g, o) == Some(want))?;
        let (ofs, len) = (i32_at(g, o + 8)? as usize, i32_at(g, o + 12)? as usize);
        // Offsets are from the file's start.
        Some((u16_at(g, o + 6)?, self.data.get(ofs..ofs.checked_add(len)?)?))
    }

    /// The BSP area of the 3D skybox (where `sky_camera` is), if it is not the
    /// players' own.
    pub(super) fn skybox_area(&self) -> Option<i32> {
        let origin = |e: &Entity| {
            let v: Vec<f32> = key(e, "origin")?.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            Some([*v.first()?, *v.get(1)?, *v.get(2)?])
        };
        let class = |e: &Entity| key(e, "classname").unwrap_or("").to_ascii_lowercase();
        let camera = self.entities.iter().find(|e| class(e) == "sky_camera").and_then(origin)?;
        let sky = self.area_at(camera)?;
        let spawn = self.entities.iter().filter(|e| SPAWNS.contains(&class(e).as_str())).find_map(origin);
        // No spawn to compare with, or the camera in the players' area: leave nothing out.
        (spawn.and_then(|s| self.area_at([s[0], s[1], s[2] + 16.0])).is_some_and(|a| a != sky)).then_some(sky)
    }

    /// The area of the leaf `p` is in (walking the tree from the world's root).
    pub(super) fn area_at(&self, p: [f32; 3]) -> Option<i32> {
        let (nodes, planes, leafs) = (self.lump(NODES), self.lump(PLANES), self.lump(LEAFS));
        let leaf_size = if self.lump_version(LEAFS) == 0 { 56 } else { 32 };
        let mut node = 0i32;
        for _ in 0..4096 {
            if node < 0 {
                let leaf = (-1 - node) as usize * leaf_size;
                return Some(i16_at(leafs, leaf + 6)? as i32 & 0x1ff);
            }
            let n = 32 * node as usize;
            let plane = 20 * i32_at(nodes, n)?.max(0) as usize;
            let normal = f32s::<3>(planes, plane)?;
            let side = dot(normal, p) - f32s::<1>(planes, plane + 12)?[0];
            node = i32_at(nodes, n + if side >= 0.0 { 4 } else { 8 })?;
        }
        None
    }

    fn texture_names(&self) -> Vec<String> {
        let (table, strings) = (self.lump(TEXDATA_STRING_TABLE), self.lump(TEXDATA_STRING_DATA));
        table
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| {
                let o = (i32::from_le_bytes(*c).max(0) as usize).min(strings.len());
                let end = strings[o..].iter().position(|&b| b == 0).map_or(strings.len(), |e| o + e);
                String::from_utf8_lossy(&strings[o..end]).to_ascii_lowercase().replace('\\', "/")
            })
            .collect()
    }

    /// The models drawn and where: the world (0) as is, brush entities at their
    /// origin and angles (not triggers, volumes, or ones rendered invisible).
    fn placed_models(&self) -> Vec<(usize, Place)> {
        let mut placed = vec![(0, IDENTITY)];
        for e in &self.entities {
            let class = key(e, "classname").unwrap_or("").to_ascii_lowercase();
            let Some(n) = key(e, "model").and_then(|m| m.strip_prefix('*')).and_then(|n| n.parse::<usize>().ok())
            else {
                continue;
            };
            if class.starts_with("trigger_") || UNDRAWN.contains(&class.as_str()) || key(e, "rendermode") == Some("10")
            {
                continue;
            }
            placed.push((n, placement(e)));
        }
        placed
    }

    /// Every drawn face of the world and its brush entities, as triangles; faces in
    /// the `skybox` area are left out.
    pub(super) fn brushes(&self, skybox: Option<i32>, each: &mut dyn FnMut(Triangle)) -> Result<(), String> {
        let names = self.texture_names();
        let (texdata, texinfo) = (self.lump(TEXDATA), self.lump(TEXINFO));
        let faces = if self.lump(FACES).is_empty() { self.lump(FACES_HDR) } else { self.lump(FACES) };
        if faces.is_empty() {
            return Err("the map has no faces".into());
        }
        let (verts, edges, surfedges) = (self.lump(VERTEXES), self.lump(EDGES), self.lump(SURFEDGES));
        let (dispinfo, dispverts) = (self.lump(DISPINFO), self.lump(DISP_VERTS));
        let models = self.lump(MODELS);
        for (model, place) in self.placed_models() {
            let m = 48 * model;
            let (Some(first), Some(count)) = (i32_at(models, m + 40), i32_at(models, m + 44)) else { continue };
            // A broken model's range never runs past the faces there are.
            let first = first.max(0) as usize;
            for f in first..first.saturating_add(count.max(0) as usize).min(faces.len() / 56) {
                let fo = 56 * f;
                let Some(ti) = i16_at(faces, fo + 10).filter(|t| *t >= 0) else { continue };
                let t = 72 * ti as usize;
                let Some(flags) = i32_at(texinfo, t + 64) else { continue };
                let hidden = SURF_NODRAW | SURF_HINT | SURF_SKIP | SURF_TRIGGER | SURF_SKY | SURF_SKY2D;
                if flags & hidden != 0 {
                    continue;
                }
                let td = 32 * i32_at(texinfo, t + 68).unwrap_or(0).max(0) as usize;
                let name = i32_at(texdata, td + 12).and_then(|n| names.get(n.max(0) as usize));
                if name.is_some_and(|n| n.starts_with("tools/") && n != "tools/toolsblack") {
                    continue;
                }
                let (Some(fe), Some(ne)) = (i32_at(faces, fo + 4), i16_at(faces, fo + 8)) else { continue };
                let poly: Option<Vec<[f32; 3]>> = (fe.max(0) as usize..(fe.max(0) as usize + ne.max(0) as usize))
                    .map(|i| {
                        let se = i32_at(surfedges, 4 * i)?;
                        let e = 4 * se.unsigned_abs() as usize;
                        let v = u16_at(edges, e + if se >= 0 { 0 } else { 2 })? as usize;
                        f32s::<3>(verts, 12 * v)
                    })
                    .collect();
                let Some(poly) = poly.filter(|p| p.len() >= 3) else { continue };
                // The way the face faces, from its winding (clockwise seen from the
                // front): its plane with the side flag points the wrong way on some faces.
                let newell = (0..poly.len()).fold([0.0f32; 3], |n, i| {
                    let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
                    [
                        n[0] + a[1] * b[2] - a[2] * b[1],
                        n[1] + a[2] * b[0] - a[0] * b[2],
                        n[2] + a[0] * b[1] - a[1] * b[0],
                    ]
                });
                let len = dot(newell, newell).sqrt();
                if len < 1e-6 {
                    continue;
                }
                let normal = rotate(&place, newell.map(|x| -x / len));
                let world: Vec<[f32; 3]> = poly.iter().map(|p| apply(&place, *p)).collect();
                if let Some(sky) = skybox {
                    let n = world.len() as f32;
                    let c = world.iter().fold([0.0; 3], |a, p| [a[0] + p[0] / n, a[1] + p[1] / n, a[2] + p[2] / n]);
                    if self.area_at([c[0] + normal[0], c[1] + normal[1], c[2] + normal[2]]) == Some(sky) {
                        continue;
                    }
                }
                let disp = i16_at(faces, fo + 12).unwrap_or(-1);
                if disp >= 0 && world.len() == 4 {
                    let info = dispinfo.get(176 * disp as usize..).unwrap_or(&[]);
                    displacement::add(info, dispverts, &poly, &place, normal, each);
                    continue;
                }
                for i in 1..world.len() - 1 {
                    let corners = [world[0], world[i], world[i + 1]];
                    if winding_normal(&corners).is_some() {
                        each(Triangle { corners, normal, part: Part::Brush });
                    }
                }
            }
        }
        Ok(())
    }
}

/// An entity's placement from its origin and angles.
fn placement(e: &Entity) -> Place {
    let v = |k: &str| -> [f32; 3] {
        let mut it: Vec<f32> =
            key(e, k).map(|s| s.split_whitespace().filter_map(|x| x.parse().ok()).collect()).unwrap_or_default();
        it.resize(3, 0.0);
        [it[0], it[1], it[2]]
    };
    let mut m = angle_matrix(v("angles"));
    m[3] = v("origin");
    m
}

/// Valve's AngleMatrix: pitch, yaw, roll in degrees to the columns forward, left, up.
pub(super) fn angle_matrix(a: [f32; 3]) -> Place {
    let (sp, cp) = a[0].to_radians().sin_cos();
    let (sy, cy) = a[1].to_radians().sin_cos();
    let (sr, cr) = a[2].to_radians().sin_cos();
    [
        [cp * cy, cp * sy, -sp],
        [sr * sp * cy - cr * sy, sr * sp * sy + cr * cy, sr * cp],
        [cr * sp * cy + sr * sy, cr * sp * sy - sr * cy, cr * cp],
        [0.0; 3],
    ]
}

pub(super) fn apply(m: &Place, p: [f32; 3]) -> [f32; 3] {
    let r = rotate(m, p);
    [r[0] + m[3][0], r[1] + m[3][1], r[2] + m[3][2]]
}

pub(super) fn rotate(m: &Place, p: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| m[0][i] * p[0] + m[1][i] * p[1] + m[2][i] * p[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A version 20 map holding only its header and `lump` as its models.
    fn map_with_models(lump: &[u8]) -> Vec<u8> {
        let mut b = b"VBSP".to_vec();
        b.extend_from_slice(&20i32.to_le_bytes());
        b.resize(8 + 64 * 16 + 4, 0);
        let (at, start) = (8 + 16 * MODELS, b.len() as i32);
        b[at..at + 4].copy_from_slice(&start.to_le_bytes());
        b[at + 4..at + 8].copy_from_slice(&(lump.len() as i32).to_le_bytes());
        b.extend_from_slice(lump);
        b
    }

    #[test]
    fn packed_lumps_are_refused_at_once() {
        let err = Bsp::open(map_with_models(b"LZMA\x10\0\0\0")).err().unwrap();
        assert!(err.contains("packed"), "{err}");
        assert!(Bsp::open(map_with_models(&[0; 48])).is_ok());
    }

    #[test]
    fn a_model_past_the_faces_reads_nothing() {
        // Model 0 claims a billion faces from 0; there are none.
        let mut model = [0u8; 48];
        model[44..48].copy_from_slice(&1_000_000_000i32.to_le_bytes());
        let mut map = Bsp::open(map_with_models(&model)).unwrap();
        map.data.extend_from_slice(&[0; 56]);
        let (faces_at, len) = (map.data.len() - 56, 56i32);
        let h = 8 + 16 * FACES;
        map.data[h..h + 4].copy_from_slice(&(faces_at as i32).to_le_bytes());
        map.data[h + 4..h + 8].copy_from_slice(&len.to_le_bytes());
        let started = std::time::Instant::now();
        let mut n = 0;
        map.brushes(None, &mut |_| n += 1).unwrap();
        assert_eq!(n, 0);
        assert!(started.elapsed().as_secs() < 1);
    }
}

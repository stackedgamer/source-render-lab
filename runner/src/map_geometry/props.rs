// Static props: the map's list of placed models (game lump 'sprp') and the models' shapes (.mdl, .vvd, .dx90.vtx: level of detail 0, body group 0).

use super::bsp::{angle_matrix, apply, f32s, i32_at, u16_at, Bsp};
use super::files::GameFiles;
use super::{winding_normal, Part, Triangle};
use std::collections::HashMap;

fn name_at(b: &[u8], o: usize) -> Option<String> {
    let s = b.get(o..)?;
    let e = s.iter().position(|&c| c == 0)?;
    Some(String::from_utf8_lossy(&s[..e]).to_ascii_lowercase().replace('\\', "/"))
}

/// Every static prop's triangles, placed; props in the `skybox` area left out.
/// Returns the models that couldn't be read.
pub(super) fn add(bsp: &Bsp, files: &GameFiles, skybox: Option<i32>, each: &mut dyn FnMut(Triangle)) -> Vec<String> {
    let Some((_version, l)) = bsp.game_lump(b"sprp") else { return vec![] };
    let Some((names, props)) = placed(l) else { return vec!["the static prop list".into()] };
    let mut models: HashMap<usize, Option<Vec<[[f32; 3]; 3]>>> = HashMap::new();
    let mut missing = vec![];
    for Placed { origin, angles, model: kind } in props {
        let Some(name) = names.get(kind) else { continue };
        if skybox.is_some() && bsp.area_at([origin[0], origin[1], origin[2] + 1.0]) == skybox {
            continue;
        }
        let model = models.entry(kind).or_insert_with(|| {
            let m = shape(files, name);
            if m.is_none() {
                missing.push(name.clone());
            }
            m
        });
        let Some(tris) = model else { continue };
        let mut place = angle_matrix(angles);
        place[3] = origin;
        for t in tris.iter() {
            let corners = t.map(|p| apply(&place, p));
            if let Some(normal) = winding_normal(&corners) {
                each(Triangle { corners, normal, part: Part::Prop });
            }
        }
    }
    missing
}

/// A placed prop: where, turned how, which of the lump's models.
struct Placed {
    origin: [f32; 3],
    angles: [f32; 3],
    model: usize,
}

/// The lump's model names and its placed props.
fn placed(l: &[u8]) -> Option<(Vec<String>, Vec<Placed>)> {
    let nd = i32_at(l, 0)?.max(0) as usize;
    let names: Vec<String> = (0..nd).map(|i| name_at(l, 4 + 128 * i)).collect::<Option<_>>()?;
    let mut o = 4 + 128 * nd;
    let nl = i32_at(l, o)?.max(0) as usize;
    o += 4 + 2 * nl;
    let np = i32_at(l, o)?.max(0) as usize;
    o += 4;
    // The entry's size differs by the lump's version: the rest of the lump over the count.
    let stride = (l.len().saturating_sub(o)).checked_div(np).unwrap_or(0);
    if np > 0 && stride < 28 {
        return None;
    }
    let props = (0..np)
        .map(|i| {
            let p = o + stride * i;
            Some(Placed { origin: f32s::<3>(l, p)?, angles: f32s::<3>(l, p + 12)?, model: u16_at(l, p + 24)? as usize })
        })
        .collect::<Option<_>>()?;
    Some((names, props))
}

/// A model's triangles in its own space.
fn shape(files: &GameFiles, path: &str) -> Option<Vec<[[f32; 3]; 3]>> {
    let mdl = files.read(path)?;
    let stem = path.strip_suffix(".mdl")?;
    let vvd = files.read(&format!("{stem}.vvd"))?;
    let vtx = files.read(&format!("{stem}.dx90.vtx"))?;
    if mdl.get(0..4)? != b"IDST" || vvd.get(0..4)? != b"IDSV" {
        return None;
    }
    // VVD: level-0 vertex positions, in order once the fixups are applied.
    let all = i32_at(&vvd, 16)?.max(0) as usize;
    let (nfix, fixi, datai) =
        (i32_at(&vvd, 48)?.max(0) as usize, i32_at(&vvd, 52)?.max(0) as usize, i32_at(&vvd, 56)?.max(0) as usize);
    let at = |i: usize| f32s::<3>(&vvd, datai + 48 * i + 16);
    let mut verts = vec![];
    if nfix == 0 {
        for i in 0..all {
            verts.push(at(i)?);
        }
    } else {
        for f in 0..nfix {
            let o = fixi + 12 * f;
            let (src, n) = (i32_at(&vvd, o + 4)?.max(0) as usize, i32_at(&vvd, o + 8)?.max(0) as usize);
            for i in src..src + n {
                verts.push(at(i)?);
            }
        }
    }
    // MDL body parts → models → meshes, walked alongside the VTX's (its level 0).
    let (nbody, bodyi) = (i32_at(&mdl, 232)?.max(0) as usize, i32_at(&mdl, 236)?.max(0) as usize);
    let (vt_nbody, vt_bodyi) = (i32_at(&vtx, 28)?.max(0) as usize, i32_at(&vtx, 32)?.max(0) as usize);
    let mut tris = vec![];
    for b in 0..nbody.min(vt_nbody) {
        let bp = bodyi + 16 * b;
        let model = bp + i32_at(&mdl, bp + 12)?.max(0) as usize; // the first model: body group 0
        let vbp = vt_bodyi + 8 * b;
        let vmodel = vbp + i32_at(&vtx, vbp + 4)?.max(0) as usize;
        let vlod = vmodel + i32_at(&vtx, vmodel + 4)?.max(0) as usize;
        let (nmesh, meshi) = (i32_at(&mdl, model + 72)?.max(0) as usize, i32_at(&mdl, model + 76)?.max(0) as usize);
        let model_first = i32_at(&mdl, model + 84)?.max(0) as usize / 48;
        let (vt_nmesh, vt_meshi) = (i32_at(&vtx, vlod)?.max(0) as usize, i32_at(&vtx, vlod + 4)?.max(0) as usize);
        for m in 0..nmesh.min(vt_nmesh) {
            let mesh = model + meshi + 116 * m;
            let vert_offset = i32_at(&mdl, mesh + 12)?.max(0) as usize;
            let vmesh = vlod + vt_meshi + 9 * m;
            let (ngroups, groupi) = (i32_at(&vtx, vmesh)?.max(0) as usize, i32_at(&vtx, vmesh + 4)?.max(0) as usize);
            for g in 0..ngroups {
                let sg = vmesh + groupi + 25 * g;
                let (nv, vo, ni, io) = (
                    i32_at(&vtx, sg)?.max(0) as usize,
                    i32_at(&vtx, sg + 4)?.max(0) as usize,
                    i32_at(&vtx, sg + 8)?.max(0) as usize,
                    i32_at(&vtx, sg + 12)?.max(0) as usize,
                );
                let group: Vec<[f32; 3]> = (0..nv)
                    .map(|v| {
                        verts.get(model_first + vert_offset + u16_at(&vtx, sg + vo + 9 * v + 4)? as usize).copied()
                    })
                    .collect::<Option<_>>()?;
                for t in 0..ni / 3 {
                    let ix = |k: usize| u16_at(&vtx, sg + io + 2 * (3 * t + k)).and_then(|i| group.get(i as usize));
                    tris.push([*ix(0)?, *ix(1)?, *ix(2)?]);
                }
            }
        }
    }
    Some(tris)
}

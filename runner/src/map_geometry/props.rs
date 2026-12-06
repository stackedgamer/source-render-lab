// Static props: the map's list of placed models (game lump 'sprp') and the models' shapes (.mdl, .vvd, .dx90.vtx: level of detail 0, body group 0, skin 0), each mesh's material see-through or not.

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
    let mut models: HashMap<usize, Option<Vec<Shaped>>> = HashMap::new();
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
        let tree = tris.iter().any(|(_, leaves)| *leaves);
        for (t, leaves) in tris.iter() {
            let corners = t.map(|p| apply(&place, p));
            if let Some(normal) = winding_normal(&corners) {
                let part = match (*leaves, tree) {
                    (true, _) => Part::Leaves,
                    (false, true) => Part::Tree,
                    (false, false) => Part::Prop,
                };
                each(Triangle { corners, normal, part });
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

/// A model's triangle in its own space, and whether its material is see-through.
type Shaped = ([[f32; 3]; 3], bool);

/// A model's triangles in its own space.
fn shape(files: &GameFiles, path: &str) -> Option<Vec<Shaped>> {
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
    let clear = see_through(files, &mdl);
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
            let leaves = i32_at(&mdl, mesh).and_then(|m| clear.get(usize::try_from(m).ok()?).copied()).unwrap_or(false);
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
                    tris.push(([*ix(0)?, *ix(1)?, *ix(2)?], leaves));
                }
            }
        }
    }
    Some(tris)
}

/// Per skin reference of the model's first skin, whether its material is
/// alpha-tested or translucent (`$alphatest`, `$translucent`): leaf cards
/// mostly, some fences. A material not found counts as solid.
fn see_through(files: &GameFiles, mdl: &[u8]) -> Vec<bool> {
    let n = |o: usize| i32_at(mdl, o).map_or(0, |v| v.max(0) as usize);
    let (ntex, texi, ndirs, dirsi, nref, skini) = (n(204), n(208), n(212), n(216), n(220), n(228));
    let dirs: Vec<String> = (0..ndirs).filter_map(|d| name_at(mdl, n(dirsi + 4 * d))).collect();
    let clear: Vec<bool> = (0..ntex)
        .map(|t| {
            let at = texi + 64 * t;
            let Some(name) = name_at(mdl, at + n(at)) else { return false };
            let vmt = dirs.iter().find_map(|d| files.read(&format!("materials/{d}{name}.vmt")));
            vmt.is_some_and(|v| clear_material(files, &v))
        })
        .collect();
    (0..nref)
        .map(|r| u16_at(mdl, skini + 2 * r).and_then(|t| clear.get(t as usize).copied()).unwrap_or(false))
        .collect()
}

/// Whether a .vmt says alpha-tested or translucent, or a patch's base material does.
fn clear_material(files: &GameFiles, vmt: &[u8]) -> bool {
    let text = String::from_utf8_lossy(vmt).to_ascii_lowercase();
    if says_clear(&text) {
        return true;
    }
    // A patch material: "include" "materials/....vmt".
    let Some(i) = text.find("include") else { return false };
    let path = text[i + 7..].split('"').map(str::trim).find(|s| s.ends_with(".vmt"));
    path.and_then(|p| files.read(p)).is_some_and(|b| says_clear(&String::from_utf8_lossy(&b).to_ascii_lowercase()))
}

/// Whether a material's text (lower case) sets `$alphatest` or `$translucent` to 1.
fn says_clear(text: &str) -> bool {
    ["$alphatest", "$translucent"].iter().any(|key| {
        text.match_indices(key)
            .any(|(i, _)| text[i + key.len()..].trim_start_matches(['"', ' ', '\t']).starts_with('1'))
    })
}

#[cfg(test)]
mod tests {
    use super::says_clear;

    #[test]
    fn a_material_is_see_through_by_alphatest_or_translucent_set_to_one() {
        assert!(says_clear("vertexlitgeneric { \"$basetexture\" \"x\" \"$alphatest\" \"1\" }"));
        assert!(says_clear("vertexlitgeneric { $translucent 1 }"));
        assert!(!says_clear("vertexlitgeneric { \"$alphatest\" \"0\" }"));
        assert!(!says_clear("vertexlitgeneric { \"$alphatestreference\" \".5\" }"));
    }
}

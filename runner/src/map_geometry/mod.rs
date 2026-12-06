// A map's shape as triangles in the world, read from its .bsp and models without the game: brush faces, displacements, static props (for the open-sky map, docs/weather.md).

mod bsp;
mod displacement;
mod files;
mod props;

use crate::game::profile::Profile;
use crate::session::Lab;
use std::path::Path;

/// Where a triangle comes from, which says whether its back can be seen.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Part {
    /// A brush face or a displacement: drawn from its front only (a displacement
    /// floating over a ditch, facing up, is invisible from below).
    Brush,
    /// A static prop's: models often have single-sided roofs and leaf cards.
    Prop,
    /// A static prop's with a see-through material (alpha-tested or
    /// translucent): leaf cards mostly, which snow settles among.
    Leaves,
    /// The rest of a static prop with leaves: a tree's trunk and branches.
    Tree,
}

#[derive(Clone, Copy, Debug)]
pub struct Triangle {
    pub corners: [[f32; 3]; 3],
    /// The way its front faces, unit length (z up).
    pub normal: [f32; 3],
    pub part: Part,
}

/// What reading the map left out.
#[derive(Debug, Default)]
pub struct Summary {
    pub triangles: u64,
    /// Models that couldn't be read, by name.
    pub missing_props: Vec<String>,
    /// Whether the 3D skybox's area was found and left out.
    pub skybox_left_out: bool,
}

/// Every triangle the game draws of the map in `bsp` (the world, its drawn brush
/// entities, displacements, static props; not sky, tool or trigger faces, nor the 3D
/// skybox's miniature), handed to `each` one at a time. Models are looked up as the
/// game finds them: the map's packed files, our game folder, the install's.
pub fn read(bsp: &Path, game: &'static Profile, lab: &Lab, mut each: impl FnMut(Triangle)) -> Result<Summary, String> {
    let data = std::fs::read(bsp).map_err(|e| format!("{}: {e}", bsp.display()))?;
    let map = bsp::Bsp::open(data)?;
    let mut summary = Summary::default();
    let skybox = map.skybox_area();
    summary.skybox_left_out = skybox.is_some();
    let mut count = |t: Triangle| {
        summary.triangles += 1;
        each(t);
    };
    map.brushes(skybox, &mut count)?;
    let install = crate::game::install::find_install(game).map_err(|e| e.to_string())?;
    let found = files::GameFiles::open(bsp, &install, &lab.game_dir(game), game.folder);
    let missing = props::add(&map, &found, skybox, &mut count);
    summary.missing_props = missing;
    Ok(summary)
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// The triangle's facing from its corners' order (counter-clockwise seen from the
/// front), None if it has no area.
fn winding_normal(c: &[[f32; 3]; 3]) -> Option<[f32; 3]> {
    let n = cross(sub(c[1], c[0]), sub(c[2], c[0]));
    let len = dot(n, n).sqrt();
    (len > 1e-6).then(|| n.map(|x| x / len))
}

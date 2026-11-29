// Path trails (docs/trails.md) and name tags (docs/name-tags.md): each runner's path drawn through the world in every blended game frame, and its name over its head, hidden by the game's depth; the runner's file of paths (`SRL_CAPTURE_TRAILS`) and what each frame draws of them. draw.rs holds the GPU side.

mod draw;
mod live;

use crate::depth::look::View;
pub(crate) use draw::Trails;

/// What the paths look like, the same for every runner (trail.wgsl `Params`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Style {
    /// Half the line's width, game units.
    pub radius: f32,
    pub glow: f32,
    /// Seconds shown behind each runner (a huge number: all of it) and ahead.
    pub behind: f32,
    pub ahead: f32,
    /// 1 fade behind, 2 colour by speed, 8 no lines (name tags only).
    pub flags: u32,
    pub slow: f32,
    pub fast: f32,
    /// Jump markers' radius, 0 none.
    pub ring: f32,
}

pub(crate) struct Runner {
    pub rate: f32,
    /// Its point index (with its fraction) when the video starts.
    pub head0: f64,
    /// Linear RGB.
    pub colour: [f32; 3],
    /// x, y, z at the trail's height, speed (negative: a teleport ends here).
    pub points: Vec<[f32; 4]>,
    /// Feet x, y, z, point index; speed.
    pub jumps: Vec<[f32; 5]>,
    pub tag: Option<Tag>,
}

/// A runner's name tag: `w` x `h` pixels, premultiplied linear RGBA, its bottom edge `dz` units over the points.
/// Coloured by place: the same in 1st, 2nd and 3rd's colours, and from which game second the runner holds which place.
pub(crate) struct Tag {
    pub w: u32,
    pub h: u32,
    pub dz: f32,
    pub texels: Vec<[f32; 4]>,
    pub by_place: Vec<Vec<[f32; 4]>>,
    pub places: Vec<(f64, u8)>,
}

impl Tag {
    /// Which picture shows at `game` seconds: 0 its own, n the nth place's.
    pub(crate) fn picture_at(&self, game: f64) -> usize {
        let p = self.places.iter().rev().find(|(g, _)| *g <= game).map_or(0, |&(_, p)| p as usize);
        if p <= self.by_place.len() { p } else { 0 }
    }
}

/// A `px` line's hex (premultiplied sRGB bytes) as premultiplied linear texels.
fn texels(hex: &str, n: usize) -> Result<Vec<[f32; 4]>, String> {
    let b = hex.as_bytes();
    if b.len() != n * 8 {
        return Err(format!("a tag's pixels: {} hex digits for {n} pixels", b.len()));
    }
    let byte = |i: usize| -> Result<f32, String> {
        let s = std::str::from_utf8(&b[2 * i..2 * i + 2]).map_err(|e| e.to_string())?;
        u8::from_str_radix(s, 16).map(f32::from).map_err(|_| format!("not hex: {s}"))
    };
    (0..n)
        .map(|k| {
            let a = byte(4 * k + 3)?;
            if a == 0.0 {
                return Ok([0.0; 4]);
            }
            let c = |i| -> Result<f32, String> { Ok(linear((byte(4 * k + i)? * 255.0 / a).min(255.0)) * a / 255.0) };
            Ok([c(0)?, c(1)?, c(2)?, a / 255.0])
        })
        .collect()
}

pub(crate) struct Paths {
    pub style: Style,
    /// Game seconds since the clip's start, every `step` seconds of video.
    pub step: f64,
    pub times: Vec<f64>,
    pub runners: Vec<Runner>,
}

/// `srgb` 0-255 to linear light.
fn linear(srgb: f32) -> f32 {
    let s = srgb / 255.0;
    if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
}

/// The runner's file (runner/src/trails.rs `file`): a `look` line, a `times`
/// line, then per runner a `runner` line, its points (`x y z speed`) and jumps
/// (`jump x y z point speed`).
pub(crate) fn parse(text: &str) -> Result<Paths, String> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let nums = |l: &str, skip: usize| -> Result<Vec<f64>, String> {
        l.split_whitespace().skip(skip).map(|v| v.parse::<f64>().map_err(|_| format!("not a number: {v}"))).collect()
    };
    if lines.next() != Some("srl trails 1") {
        return Err("not a trails file".into());
    }
    let look = lines.next().filter(|l| l.starts_with("look ")).ok_or("no look line")?;
    let v = nums(look, 1)?;
    if v.len() != 8 {
        return Err("the look line needs 8 numbers".into());
    }
    let style = Style {
        radius: v[0] as f32,
        glow: v[1] as f32,
        behind: v[2] as f32,
        ahead: v[3] as f32,
        flags: v[4] as u32,
        slow: v[5] as f32,
        fast: v[6] as f32,
        ring: v[7] as f32,
    };
    let times = lines.next().filter(|l| l.starts_with("times ")).ok_or("no times line")?;
    let v = nums(times, 1)?;
    let (step, times) = (v.first().copied().ok_or("no time step")?, v[1..].to_vec());
    if step <= 0.0 || times.is_empty() {
        return Err("no times".into());
    }
    let mut runners: Vec<Runner> = vec![];
    for l in lines {
        if l.starts_with("runner ") {
            let v = nums(l, 1)?;
            if v.len() != 5 || v[0] <= 0.0 {
                return Err(format!("bad runner line: {l}"));
            }
            let colour = [linear(v[2] as f32), linear(v[3] as f32), linear(v[4] as f32)];
            runners.push(Runner { rate: v[0] as f32, head0: v[1], colour, points: vec![], jumps: vec![], tag: None });
        } else if let Some(r) = runners.last_mut() {
            if l.starts_with("tag ") {
                let v = nums(l, 1)?;
                if v.len() != 3 || v[0] < 1.0 || v[1] < 1.0 || v[0] * v[1] > 4.0e6 {
                    return Err(format!("bad tag line: {l}"));
                }
                r.tag = Some(Tag {
                    w: v[0] as u32,
                    h: v[1] as u32,
                    dz: v[2] as f32,
                    texels: vec![],
                    by_place: vec![],
                    places: vec![],
                });
            } else if let Some(hex) = l.strip_prefix("px ") {
                let t = r.tag.as_mut().ok_or("a tag's pixels before its tag line")?;
                t.texels = texels(hex, (t.w * t.h) as usize)?;
            } else if let Some(hex) = l.strip_prefix("pxplace ") {
                let t = r.tag.as_mut().ok_or("a tag's pixels before its tag line")?;
                if t.by_place.len() < 3 {
                    t.by_place.push(texels(hex, (t.w * t.h) as usize)?);
                }
            } else if l.starts_with("places ") {
                let t = r.tag.as_mut().ok_or("places before the tag line")?;
                let v = nums(l, 1)?;
                if v.len() % 2 != 0 {
                    return Err(format!("bad places line: {l}"));
                }
                t.places = v.chunks(2).map(|c| (c[0], c[1].clamp(0.0, 255.0) as u8)).collect();
            } else if l.starts_with("jump ") {
                let v = nums(l, 1)?;
                if v.len() != 5 {
                    return Err(format!("bad jump line: {l}"));
                }
                r.jumps.push([v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32, v[4] as f32]);
            } else {
                let v = nums(l, 0)?;
                if v.len() != 4 {
                    return Err(format!("bad point line: {l}"));
                }
                r.points.push([v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32]);
            }
        } else {
            return Err(format!("a point before any runner: {l}"));
        }
    }
    if runners.is_empty() {
        return Err("no runners".into());
    }
    if runners.iter().any(|r| r.tag.as_ref().is_some_and(|t| t.texels.is_empty())) {
        return Err("a tag without its pixels".into());
    }
    Ok(Paths { style, step, times, runners })
}

impl Paths {
    /// Nothing to draw (the viewfinder before its first file).
    pub(crate) fn none() -> Paths {
        let style =
            Style { radius: 0.0, glow: 0.0, behind: 0.0, ahead: 0.0, flags: 8, slow: 0.0, fast: 1.0, ring: 0.0 };
        Paths { style, step: 1.0, times: vec![0.0], runners: vec![] }
    }

    /// Game seconds since the clip's start at `video` seconds of video.
    pub(crate) fn game_at(&self, video: f64) -> f64 {
        let x = (video / self.step).max(0.0);
        let i = (x.floor() as usize).min(self.times.len() - 1);
        let j = (i + 1).min(self.times.len() - 1);
        self.times[i] + (self.times[j] - self.times[i]) * (x - i as f64).min(1.0)
    }
}

/// One frame's camera for trail.wgsl: origin + tan x, right + tan y, up +
/// near, forward + width, then the height (in the colour's w).
pub(crate) fn camera(view: &View, w: u32, h: u32) -> [[f32; 4]; 4] {
    let (tx, ty) = crate::depth::look::tangents(view, w, h);
    let b = crate::depth::gap::basis(view);
    let v = |i: usize| [b[i][0] as f32, b[i][1] as f32, b[i][2] as f32];
    let [r, u, f] = [v(0), v(1), v(2)];
    [
        [view.origin[0], view.origin[1], view.origin[2], tx],
        [r[0], r[1], r[2], ty],
        [u[0], u[1], u[2], crate::depth::look::NEAR],
        [f[0], f[1], f[2], w as f32],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "srl trails 1\nlook 1.5 0.5 3 0 1 250 1000 16\ntimes 0.5 0 0.5 1.25\n\
        runner 100 12.5 255 0 0\n0 0 32 300\n10 0 32 300\njump 5 0 0 0.5 300\nrunner 66.67 3 0 255 0\n1 2 3 -4\n";

    #[test]
    fn reads_the_file() {
        let p = parse(FILE).unwrap();
        assert_eq!(p.style.ring, 16.0);
        assert_eq!(p.runners.len(), 2);
        assert_eq!(p.runners[0].points.len(), 2);
        assert_eq!(p.runners[0].jumps[0][3], 0.5);
        assert!((p.runners[0].colour[0] - 1.0).abs() < 1e-6 && p.runners[0].colour[1] == 0.0);
        assert_eq!(p.runners[1].points[0][3], -4.0);
        assert!(parse("srl trails 1\nlook 1\n").is_err());
        // A tag: 2x1, an opaque mid grey and a see-through pixel.
        let tagged = format!("{FILE}tag 2 1 60\npx 808080ff00000000\n");
        let mut p = parse(&tagged).unwrap();
        let t = p.runners[1].tag.take().unwrap();
        assert_eq!((t.w, t.h, t.dz), (2, 1, 60.0));
        assert!((t.texels[0][0] - 0.2158).abs() < 1e-3 && t.texels[0][3] == 1.0 && t.texels[1] == [0.0; 4]);
        assert!(parse(&format!("{FILE}tag 2 1 60\npx 80\n")).is_err());
        assert!(parse(&format!("{FILE}tag 2 1 60\n")).is_err());
        assert!(parse("nothing").is_err());
        // Coloured by place: its picture in 1st's colour, second from 1.5 s.
        let placed =
            format!("{FILE}tag 2 1 60\npx 808080ff00000000\npxplace ffc83cff00000000\nplaces 0 0 0.5 2 1.5 1\n");
        let p = parse(&placed).unwrap();
        let t = p.runners[1].tag.as_ref().unwrap();
        assert_eq!(t.by_place.len(), 1);
        assert_eq!([t.picture_at(0.2), t.picture_at(1.0), t.picture_at(2.0)], [0, 0, 1]);
    }

    #[test]
    fn game_time_between_steps() {
        let p = parse(FILE).unwrap();
        assert_eq!(p.game_at(0.0), 0.0);
        assert!((p.game_at(0.75) - 0.875).abs() < 1e-9);
        assert_eq!(p.game_at(9.0), 1.25);
    }
}

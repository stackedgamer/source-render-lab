// Name tags (docs/name-tags.md): each runner's name drawn once as a small picture in the overlays' look, which the
// capture layer puts over the runner's head every frame, hidden behind walls like the trails (trails.rs's file).

use crate::overlay::text;
use crate::overlay::Style;
use std::fmt::Write;

/// From the feet to the tag's bottom edge, game units: just over a standing player's head (72).
pub const ABOVE_FEET: f64 = 84.0;

/// A runner's tag: premultiplied sRGB, `w` x `h` pixels of the video.
#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// Each runner's tag for a `width` x `height` video: its name in the tags' look, the text in the runner's colour
/// with the "runner" style. None for a runner with no name.
pub fn draw(
    st: &Style,
    names: &[String],
    colours: &[[u8; 3]],
    width: u32,
    height: u32,
) -> Result<Vec<Option<Tag>>, String> {
    names
        .iter()
        .enumerate()
        .map(|(k, name)| {
            let mut st = Style { x: 0.5, y: 0.5, ..st.clone() };
            if st.style == 1 {
                st.color = colours.get(k).copied().unwrap_or(st.color);
            }
            let Some(d) = text::draw(name, &st, width, height)? else { return Ok(None) };
            // The whole overlay's opacity, into the picture.
            let rgba = if st.opacity < 1.0 {
                d.rgba.iter().map(|&c| (c as f32 * st.opacity).round() as u8).collect()
            } else {
                d.rgba
            };
            Ok(Some(Tag { w: d.area.w, h: d.area.h, rgba }))
        })
        .collect()
}

/// A tag's lines in the layer's file: `tag w h dz` (dz: from the runner's points up to the tag's bottom edge) and
/// `px` with its pixels in hex.
pub fn write(out: &mut String, tag: &Tag, dz: f64) {
    let _ = writeln!(out, "tag {} {} {dz:.2}", tag.w, tag.h);
    out.push_str("px ");
    for b in &tag.rgba {
        let _ = write!(out, "{b:02x}");
    }
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::Which;

    #[test]
    fn a_tag_per_named_runner_in_its_colour() {
        let st = Style { style: 1, ..Style::default_for(Which::Tags) };
        let tags = draw(&st, &["Run 2763".into(), " ".into()], &[[255, 70, 70], [0, 255, 0]], 1920, 1080).unwrap();
        let t = tags[0].as_ref().unwrap();
        assert_eq!(t.rgba.len(), (t.w * t.h * 4) as usize);
        assert!(t.w > t.h && t.h > 20 && t.h < 120, "{}x{}", t.w, t.h);
        // Some pixel in the runner's red (the text), none green.
        let px: Vec<&[u8]> = t.rgba.chunks(4).collect();
        assert!(px.iter().any(|p| p[3] == 255 && p[0] > 200 && p[1] < 120));
        assert!(tags[1].is_none());
        let mut s = String::new();
        write(&mut s, t, 60.0);
        assert!(s.starts_with(&format!("tag {} {} 60.00\npx ", t.w, t.h)));
        assert_eq!(s.lines().nth(1).unwrap().len(), 3 + t.rgba.len() * 2);
    }
}

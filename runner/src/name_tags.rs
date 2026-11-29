// Name tags (docs/name-tags.md): each runner's name drawn once as a small picture in the overlays' look, which the
// capture layer puts over the runner's head every frame, hidden behind walls like the trails (trails.rs's file).

use crate::overlay::text;
use crate::overlay::Style;
use std::fmt::Write;

/// From the feet to the tag's bottom edge, game units: just over a standing player's head (72).
pub const ABOVE_FEET: f64 = 84.0;

/// A runner's tag: premultiplied sRGB, `w` x `h` pixels of the video. Coloured by place: the same in each place's
/// colour, 1st to 3rd, and where the runner's place changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    pub by_place: Vec<Vec<u8>>,
    /// From game second g (since the clip's start) the runner is in place p (1 leads; 0 not started).
    pub places: Vec<(f64, u8)>,
}

/// Each runner's tag for a `width` x `height` video: its name in the tags' look, the text in the runner's colour
/// with the "runner" style, and in each place's colour too with "place". None for a runner with no name.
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
            // The whole overlay's opacity, into the picture.
            let picture = |st: &Style| -> Result<Option<(u32, u32, Vec<u8>)>, String> {
                let Some(d) = text::draw(name, st, width, height)? else { return Ok(None) };
                let rgba = if st.opacity < 1.0 {
                    d.rgba.iter().map(|&c| (c as f32 * st.opacity).round() as u8).collect()
                } else {
                    d.rgba
                };
                Ok(Some((d.area.w, d.area.h, rgba)))
            };
            let Some((w, h, rgba)) = picture(&st)? else { return Ok(None) };
            let mut by_place = vec![];
            if st.style == 2 {
                for c in st.places {
                    // The same text in another colour covers the same pixels.
                    let Some((pw, ph, p)) = picture(&Style { color: c, ..st.clone() })? else { continue };
                    if (pw, ph) == (w, h) {
                        by_place.push(p);
                    }
                }
            }
            Ok(Some(Tag { w, h, rgba, by_place, places: vec![] }))
        })
        .collect()
}

/// A tag's lines in the layer's file: `tag w h dz` (dz: from the runner's points up to the tag's bottom edge) and
/// `px` with its pixels in hex.
pub fn write(out: &mut String, tag: &Tag, dz: f64) {
    let _ = writeln!(out, "tag {} {} {dz:.2}", tag.w, tag.h);
    for (word, rgba) in std::iter::once(("px", &tag.rgba)).chain(tag.by_place.iter().map(|p| ("pxplace", p))) {
        out.push_str(word);
        out.push(' ');
        for b in rgba {
            let _ = write!(out, "{b:02x}");
        }
        out.push('\n');
    }
    if !tag.by_place.is_empty() && !tag.places.is_empty() {
        out.push_str("places");
        for (g, p) in &tag.places {
            let _ = write!(out, " {g:.3} {p}");
        }
        out.push('\n');
    }
}

/// A race's tags (none for one replay) for a `width` x `height` picture: coloured by place, with where each runner's
/// place changes over the clip (`game_len` seconds; `tracks` and `race` as lined up, the job's order).
pub fn for_race(
    st: Option<&Style>,
    race: &[crate::replay::race::Lined],
    tracks: &[(crate::overlay::data::Track, f64)],
    game_len: f64,
    width: u32,
    height: u32,
) -> Result<Vec<Option<Tag>>, String> {
    let Some(st) = st.filter(|_| race.len() > 1) else { return Ok(vec![]) };
    let names: Vec<String> = race.iter().map(|r| r.name.clone()).collect();
    let colours: Vec<[u8; 3]> = race.iter().map(|r| r.colour).collect();
    let mut tags = draw(st, &names, &colours, width, height)?;
    if st.style == 2 {
        for (tag, places) in tags.iter_mut().zip(crate::overlay::race::places(tracks, race, game_len)) {
            if let Some(t) = tag {
                t.places = places;
            }
        }
    }
    Ok(tags)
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

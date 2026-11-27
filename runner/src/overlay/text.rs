// Free text in the overlays' look (their fonts, outline and box), drawn once into a picture: the editor's titles.

use super::fonts::Font;
use super::paint::draw_prims;
use super::prims::{area_of, frame, grow, place_lines, with_alpha, Area, Line};
use super::Style;
use tiny_skia::Pixmap;

/// The text's height at size 1 on a 1280-wide video, in pixels (the timer's is 30).
const PX: f32 = 56.0;

/// Drawn text: premultiplied RGBA covering `area` of the video.
pub struct Drawn {
    pub area: Area,
    pub rgba: Vec<u8>,
}

/// `text` (its lines centred, bold) in `st`'s font, size, colour, outline, box
/// and place, for a width × height video. None when it has nothing to show.
pub fn draw(text: &str, st: &Style, width: u32, height: u32) -> Result<Option<Drawn>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let mut fonts = vec![Font::load(&st.font, true)?];
    let k = width as f32 / 1280.0;
    let px = PX * st.size * k;
    let stroke = st.outline.then_some(([0, 0, 0, 0xb8], 2.0 * k * st.size));
    let color = with_alpha(st.color, 1.0);
    let lines: Vec<Line> =
        text.lines().map(|t| Line { font: 0, px, text: t.into(), spacing: 0.0, color, stroke }).collect();
    let sizes: Vec<(f32, f32)> =
        lines.iter().map(|l| (fonts[0].width(&l.text, px, 0.0), fonts[0].line_height(px))).collect();
    let content_w = sizes.iter().map(|s| s.0).fold(0.0, f32::max);
    let content_h = sizes.iter().map(|s| s.1).sum();
    let mut prims = vec![];
    let (cx, cy) = frame(st, k, (width, height), (content_w, content_h), &mut prims);
    place_lines(lines, &sizes, cx, cy, content_w, &mut prims);
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    grow(&mut fonts, &prims, &mut b);
    let Some(area) = area_of(b, width, height) else { return Ok(None) };
    let mut canvas = Pixmap::new(area.w, area.h).ok_or("bad size")?;
    draw_prims(&mut fonts, prims, area, &mut canvas);
    Ok(Some(Drawn { area, rgba: canvas.take() }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::{Backdrop, Which};

    #[test]
    fn draws_lines_in_a_box_at_its_place() {
        let st = Style { backdrop: Backdrop::Box, y: 0.25, ..Style::default_for(Which::Speed) };
        let d = draw("Run of the week\nbhop_example", &st, 1920, 1080).unwrap().unwrap();
        let a = d.area;
        assert!(a.x.is_multiple_of(2) && a.w.is_multiple_of(2));
        // Centred across, around a quarter of the way down.
        assert!((a.x as i64 + a.w as i64 / 2 - 960).abs() <= 2, "{a:?}");
        assert!((a.y as i64 + a.h as i64 / 2 - 270).abs() <= 2, "{a:?}");
        assert!(a.h > 2 * 56 * 3 / 2, "two lines: {a:?}");
        let opaque = d.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] == 255).count();
        assert!(opaque > 10_000, "{opaque}");
        assert!(draw("  \n", &st, 1920, 1080).unwrap().is_none());
    }
}

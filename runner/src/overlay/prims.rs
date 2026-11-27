// The pieces overlays and titles are laid out from (boxes, centred lines of text, in video pixels) and the whole-pixel area they cover.

use super::fonts::Font;
use super::{Backdrop, Style};

pub(super) type Rgba = [u8; 4];

pub(super) fn with_alpha(c: [u8; 3], a: f32) -> Rgba {
    [c[0], c[1], c[2], (a * 255.0).round().clamp(0.0, 255.0) as u8]
}

/// The box around content cw × ch centred at the style's place (its backdrop
/// into `out`, if it has one): where the content's top-left goes.
pub(super) fn frame(st: &Style, k: f32, video: (u32, u32), (cw, ch): (f32, f32), out: &mut Vec<Prim>) -> (f32, f32) {
    let s = st.size;
    let none = st.backdrop == Backdrop::None;
    let pad_x = if none { 6.0 } else { 14.0 } * k * s;
    let pad_y = if none { 4.0 } else { 8.0 } * k * s;
    let (fw, fh) = (cw + 2.0 * pad_x, ch + 2.0 * pad_y);
    let (fx, fy) = (st.x * video.0 as f32 - fw / 2.0, st.y * video.1 as f32 - fh / 2.0);
    if !none {
        let r = if st.backdrop == Backdrop::Pill { fh / 2.0 } else { 6.0 * k };
        let fill = Some([0, 0, 0, (st.backdrop_opacity * 255.0).round() as u8]);
        out.push(Prim::Rect { x: fx, y: fy, w: fw, h: fh, r, fill, border: None });
    }
    (fx + pad_x, fy + pad_y)
}

/// Text lines one under the other from (cx, cy), each centred in `content_w`
/// (`sizes`: their widths and heights). Returns where the next thing goes.
pub(super) fn place_lines(
    lines: Vec<Line>,
    sizes: &[(f32, f32)],
    cx: f32,
    mut cy: f32,
    content_w: f32,
    out: &mut Vec<Prim>,
) -> f32 {
    for (l, (w, h)) in lines.into_iter().zip(sizes) {
        out.push(Prim::Text {
            font: l.font,
            px: l.px,
            x: cx + (content_w - w) / 2.0,
            top: cy,
            text: l.text,
            spacing: l.spacing,
            color: l.color,
            stroke: l.stroke,
        });
        cy += h;
    }
    cy
}

/// Widens `b` (x0, y0, x1, y1) to take in what `prims` draw, with room for outlines.
pub(super) fn grow(fonts: &mut [Font], prims: &[Prim], b: &mut [f32; 4]) {
    for p in prims {
        let (x, y, w, h, m) = match p {
            Prim::Rect { x, y, w, h, .. } => (*x, *y, *w, *h, 1.0),
            Prim::Text { font, px, x, top, text, spacing, stroke, .. } => {
                let f = &mut fonts[*font];
                let m = stroke.map_or(0.0, |s| s.1) + px * 0.25;
                (*x, *top, f.width(text, *px, *spacing), f.line_height(*px), m)
            }
        };
        *b = [b[0].min(x - m), b[1].min(y - m), b[2].max(x + w + m), b[3].max(y + h + m)];
    }
}

/// Bounds from `grow` as whole pixels of the video, even sizes and offsets (for 4:2:0 video).
pub(super) fn area_of([x0, y0, x1, y1]: [f32; 4], width: u32, height: u32) -> Option<Area> {
    if x0 > x1 {
        return None;
    }
    let even_down = |v: f32, max: u32| ((v.floor().max(0.0) as u32) & !1).min(max);
    let even_up = |v: f32, max: u32| ((v.ceil().max(0.0) as u32 + 1) & !1).min(max);
    let (ax, ay) = (even_down(x0, width), even_down(y0, height));
    let (bx, by) = (even_up(x1, width), even_up(y1, height));
    (bx > ax && by > ay).then_some(Area { x: ax, y: ay, w: bx - ax, h: by - ay })
}

/// One thing to draw, in video pixels.
pub(super) enum Prim {
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        fill: Option<Rgba>,
        border: Option<(Rgba, f32)>,
    },
    Text {
        font: usize,
        px: f32,
        x: f32,
        top: f32,
        text: String,
        spacing: f32,
        color: Rgba,
        stroke: Option<(Rgba, f32)>,
    },
}

/// A text line of an overlay (a Slint Text in a VerticalLayout, centred).
pub(super) struct Line {
    pub(super) font: usize,
    pub(super) px: f32,
    pub(super) text: String,
    pub(super) spacing: f32,
    pub(super) color: Rgba,
    /// Slint's stroke: its colour and width, drawn outside the glyphs.
    pub(super) stroke: Option<(Rgba, f32)>,
}

/// A whole-pixel rectangle of the video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

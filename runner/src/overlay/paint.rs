// Drawing the laid-out overlays into pixels: rounded boxes, text with Slint's outline, straight alpha for ffmpeg.

use crate::overlay::data::{Values, JUMP, LEFT};
use crate::overlay::draw::Painter;
use crate::overlay::fonts::Font;
use crate::overlay::prims::{Area, Prim, Rgba};
use crate::overlay::Overlays;
use tiny_skia::{Color, FillRule, LineJoin, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Stroke, Transform};

impl Painter {
    /// Draws one frame into `canvas` (premultiplied), which covers `area` of the video.
    pub fn draw(&mut self, v: &Values, area: Area, canvas: &mut Pixmap) {
        canvas.fill(Color::TRANSPARENT);
        for (opacity, prims) in self.layout(v) {
            if opacity >= 1.0 {
                draw_prims(&mut self.fonts, prims, area, canvas);
                continue;
            }
            // As Slint's opacity: the overlay drawn whole, then faded, so an
            // outline doesn't show through the text over it.
            let layer = match &mut self.layer {
                Some(l) if l.width() == canvas.width() && l.height() == canvas.height() => l,
                slot => slot.insert(Pixmap::new(canvas.width(), canvas.height()).expect("the canvas's size")),
            };
            layer.fill(Color::TRANSPARENT);
            draw_prims(&mut self.fonts, prims, area, layer);
            let paint = PixmapPaint { opacity, ..Default::default() };
            canvas.draw_pixmap(0, 0, layer.as_ref(), &paint, Transform::identity(), None);
        }
    }
}

/// Draws `prims` into `canvas` (premultiplied), which covers `area` of the video.
pub(super) fn draw_prims(fonts: &mut [Font], prims: Vec<Prim>, area: Area, canvas: &mut Pixmap) {
    let to_canvas = Transform::from_translate(-(area.x as f32), -(area.y as f32));
    for p in prims {
        match p {
            Prim::Rect { x, y, w, h, r, fill, border } => {
                if let (Some(c), Some(path)) = (fill, rounded(x, y, w, h, r)) {
                    canvas.fill_path(&path, &paint(c), FillRule::Winding, to_canvas, None);
                }
                if let Some((c, bw)) = border {
                    // Slint draws a border inside the rectangle.
                    let inset = rounded(x + bw / 2.0, y + bw / 2.0, w - bw, h - bw, (r - bw / 2.0).max(0.0));
                    if let Some(path) = inset {
                        let stroke = Stroke { width: bw, ..Default::default() };
                        canvas.stroke_path(&path, &paint(c), &stroke, to_canvas, None);
                    }
                }
            }
            Prim::Text { font, px, x, top, text, spacing, color, stroke } => {
                let glyphs = fonts[font].outlines(&text, px, x, top, spacing);
                // Slint's "outside" stroke: twice the width, centred, under the fill.
                if let Some((c, w)) = stroke {
                    let st = Stroke { width: 2.0 * w, line_join: LineJoin::Miter, ..Default::default() };
                    for g in &glyphs {
                        canvas.stroke_path(g, &paint(c), &st, to_canvas, None);
                    }
                }
                for g in &glyphs {
                    canvas.fill_path(g, &paint(color), FillRule::Winding, to_canvas, None);
                }
            }
        }
    }
}

/// The preview's sample moment (app/ui/stage.slint): 1043 u/s gaining 14, A
/// and jump held, 1:34.82 on the timer.
pub const SAMPLE: Values = Values { speed: 1043.0, gain: 14.0, buttons: LEFT | JUMP, time: 94.82, gap: Some(0.12) };

/// One whole frame of overlays, transparent around them, as a PNG (comparing with the app's preview).
pub fn still(o: &Overlays, width: u32, height: u32, v: &Values, png: &std::path::Path) -> Result<(), String> {
    let mut p = Painter::new(o, width, height, super::draw::Has::ALL)?;
    let all = Area { x: 0, y: 0, w: width, h: height };
    let mut canvas = Pixmap::new(width, height).ok_or("bad size")?;
    p.draw(v, all, &mut canvas);
    canvas.save_png(png).map_err(|e| e.to_string())
}

fn paint(c: Rgba) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c[0], c[1], c[2], c[3]);
    p.anti_alias = true;
    p
}

/// A rectangle with round corners (radius clamped as Slint does).
fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let c = r * (1.0 - 0.552_284_8);
    let mut b = PathBuilder::new();
    b.move_to(x + r, y);
    b.line_to(x + w - r, y);
    b.cubic_to(x + w - c, y, x + w, y + c, x + w, y + r);
    b.line_to(x + w, y + h - r);
    b.cubic_to(x + w, y + h - c, x + w - c, y + h, x + w - r, y + h);
    b.line_to(x + r, y + h);
    b.cubic_to(x + c, y + h, x, y + h - c, x, y + h - r);
    b.line_to(x, y + r);
    b.cubic_to(x, y + c, x + c, y, x + r, y);
    b.close();
    b.finish()
}

/// Premultiplied to straight RGBA, as ffmpeg reads it.
pub fn unpremultiply(px: &mut [u8]) {
    for p in px.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a != 0 && a != 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

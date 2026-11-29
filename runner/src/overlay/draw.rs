// Laying out the overlays as the app's preview does (app/ui/stage.slint), in units of a 1280-wide video.

use crate::overlay::data::{Values, BACK, BAR_FULL, DUCK, FORWARD, JUMP, LEFT, RIGHT};
use crate::overlay::fonts::Font;
use crate::overlay::prims::{area_of, frame, grow, place_lines, with_alpha, Area, Line, Prim};
use crate::overlay::{Overlays, Style, Which};

/// The app's Theme.ok and Theme.err: the gain style's colours.
const GAIN_UP: [u8; 4] = [0x5f, 0xc4, 0x8a, 0xff];
const GAIN_DOWN: [u8; 4] = [0xef, 0x6b, 0x5f, 0xff];

/// What a recording has to show: keys (recorded buttons), speed (a player to follow), a gap (a race).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Has {
    pub keys: bool,
    pub speed: bool,
    pub gap: bool,
}

impl Has {
    pub const ALL: Has = Has { keys: true, speed: true, gap: true };
}

pub struct Painter {
    width: u32,
    height: u32,
    /// Pixels per unit of a 1280-wide video.
    k: f32,
    overlays: Vec<(Which, Style, usize, usize)>,
    pub(super) fonts: Vec<Font>,
    /// Where an overlay that isn't fully opaque is drawn first (paint.rs).
    pub(super) layer: Option<tiny_skia::Pixmap>,
}

impl Painter {
    /// The overlays to draw on a width x height video; keys only if the
    /// recording has them, speed only if it has a player to follow, the gap only in a race.
    pub fn new(o: &Overlays, width: u32, height: u32, has: Has) -> Result<Painter, String> {
        let mut fonts: Vec<Font> = vec![];
        let mut loaded: Vec<(String, bool)> = vec![];
        let mut font = |name: &str, bold: bool| -> Result<usize, String> {
            if let Some(i) = loaded.iter().position(|(n, b)| n == name && *b == bold) {
                return Ok(i);
            }
            fonts.push(Font::load(name, bold)?);
            loaded.push((name.to_string(), bold));
            Ok(fonts.len() - 1)
        };
        let mut overlays = vec![];
        for w in Which::ALL.into_iter().filter(|w| w.flat()) {
            let Some(st) = o.get(w) else { continue };
            if (w == Which::Keys && !has.keys) || (w == Which::Speed && !has.speed) || (w == Which::Gap && !has.gap) {
                continue;
            }
            overlays.push((w, st.clone(), font(&st.font, false)?, font(&st.font, true)?));
        }
        Ok(Painter { width, height, k: width as f32 / 1280.0, overlays, fonts, layer: None })
    }

    pub fn is_empty(&self) -> bool {
        self.overlays.is_empty()
    }

    /// What one frame shows, laid out as stage.slint's OverlayFrame does:
    /// each overlay's pieces with its opacity (applied to them together).
    pub(super) fn layout(&mut self, v: &Values) -> Vec<(f32, Vec<Prim>)> {
        let k = self.k;
        let mut groups = vec![];
        let mut out = vec![];
        for i in 0..self.overlays.len() {
            let (which, st, regular, bold) = self.overlays[i].clone();
            // No gap to show (before the start): nothing drawn.
            if which == Which::Gap && v.gap.is_none() {
                continue;
            }
            let s = st.size;
            let outline = |a: f32, w: f32| st.outline.then_some(([0, 0, 0, (a * 255.0) as u8], w));
            // The content: text lines, then the speed bar or the keys.
            let mut lines: Vec<Line> = vec![];
            let mut bar = None;
            let mut keys = false;
            match which {
                Which::Speed => {
                    let gain_color = if v.gain < 0.0 { GAIN_DOWN } else { GAIN_UP };
                    lines.push(Line {
                        font: bold,
                        px: 44.0 * s * k,
                        text: format!("{}", v.speed.round() as i64),
                        spacing: 0.0,
                        color: if st.style == 2 { gain_color } else { with_alpha(st.color, 1.0) },
                        stroke: outline(0xb8 as f32 / 255.0, 2.0 * k * s),
                    });
                    if st.units {
                        lines.push(Line {
                            font: regular,
                            px: 14.0 * s * k,
                            text: "UNITS / S".into(),
                            spacing: 1.5 * k,
                            color: with_alpha(st.color, 0.8),
                            stroke: outline(0xa0 as f32 / 255.0, k),
                        });
                    }
                    if st.style == 2 {
                        let g = v.gain.round() as i64;
                        let text = if g < 0 { format!("{g}") } else { format!("+{g}") };
                        lines.push(Line {
                            font: regular,
                            px: 18.0 * s * k,
                            text,
                            spacing: 0.0,
                            color: gain_color,
                            stroke: None,
                        });
                    }
                    if st.style == 1 {
                        bar = Some((v.speed / BAR_FULL).clamp(0.0, 1.0) as f32);
                    }
                }
                Which::Keys => keys = true,
                Which::Timer => lines.push(Line {
                    font: bold,
                    px: 30.0 * s * k,
                    text: clock(v.time),
                    spacing: 0.0,
                    color: with_alpha(st.color, 1.0),
                    stroke: outline(0xb0 as f32 / 255.0, 1.5 * k * s),
                }),
                Which::Gap => {
                    let g = v.gap.unwrap_or(0.0);
                    let color = match (st.style, gap_text(g).starts_with('+')) {
                        (0, true) => GAIN_DOWN,
                        (0, false) => GAIN_UP,
                        _ => with_alpha(st.color, 1.0),
                    };
                    lines.push(Line {
                        font: bold,
                        px: 26.0 * s * k,
                        text: gap_text(g),
                        spacing: 0.0,
                        color,
                        stroke: outline(0xb0 as f32 / 255.0, 1.5 * k * s),
                    })
                }
                // Never among the flat ones (Painter::new).
                Which::Tags => continue,
            }
            let (u, g) = (38.0 * s * k, 5.0 * s * k);
            let mut content_w: f32 = 0.0;
            let mut content_h: f32 = 0.0;
            let mut sizes = vec![];
            for l in &lines {
                let f = &mut self.fonts[l.font];
                let (w, h) = (f.width(&l.text, l.px, l.spacing), f.line_height(l.px));
                content_w = content_w.max(w);
                content_h += h;
                sizes.push((w, h));
            }
            let bar_h = 14.0 * s * k;
            if bar.is_some() {
                content_h += bar_h;
            }
            if keys {
                content_w = content_w.max(u * 3.0 + g * 2.0);
                content_h += u * 4.0 + g * 3.0;
            }
            let (cx, cy) = frame(&st, k, (self.width, self.height), (content_w, content_h), &mut out);
            let cy = place_lines(lines, &sizes, cx, cy, content_w, &mut out);
            if let Some(fill) = bar {
                let (tw, th) = (210.0 * s * k, 7.0 * s * k);
                let (tx, ty) = (cx + (content_w - tw) / 2.0, cy + bar_h - th);
                out.push(Prim::Rect {
                    x: tx,
                    y: ty,
                    w: tw,
                    h: th,
                    r: th / 2.0,
                    fill: Some([0, 0, 0, 0x70]),
                    border: None,
                });
                if fill > 0.0 {
                    let c = Some(with_alpha(st.color, 1.0));
                    out.push(Prim::Rect { x: tx, y: ty, w: tw * fill, h: th, r: th / 2.0, fill: c, border: None });
                }
            }
            if keys {
                let x0 = cx + (content_w - (u * 3.0 + g * 2.0)) / 2.0;
                let minimal = st.style == 1;
                for (t, c, r, wide, bit) in [
                    ("W", 1, 0, 1, FORWARD),
                    ("A", 0, 1, 1, LEFT),
                    ("S", 1, 1, 1, BACK),
                    ("D", 2, 1, 1, RIGHT),
                    ("DUCK", 0, 2, 3, DUCK),
                    ("JUMP", 0, 3, 3, JUMP),
                ] {
                    let on = v.buttons & bit != 0;
                    let (x, y) = (x0 + c as f32 * (u + g), cy + r as f32 * (u + g));
                    let w = wide as f32 * u + (wide - 1) as f32 * g;
                    if !minimal {
                        let fill = if on { with_alpha(st.color, 0.9) } else { [0, 0, 0, 0x6b] };
                        let border = Some(([255, 255, 255, 0x1f], k));
                        out.push(Prim::Rect { x, y, w, h: u, r: 5.0 * k, fill: Some(fill), border });
                    }
                    let color = match (minimal, on) {
                        (true, true) => with_alpha(st.color, 1.0),
                        (true, false) => with_alpha(st.color, 0.4),
                        (false, true) => [0x11, 0x11, 0x11, 0xff],
                        (false, false) => [255, 255, 255, 0x80],
                    };
                    let px = 15.0 * s * k;
                    let f = &mut self.fonts[bold];
                    let (tw, th) = (f.width(t, px, 0.0), f.line_height(px));
                    out.push(Prim::Text {
                        font: bold,
                        px,
                        x: x + (w - tw) / 2.0,
                        top: y + (u - th) / 2.0,
                        text: t.into(),
                        spacing: 0.0,
                        color,
                        stroke: outline(0xb0 as f32 / 255.0, k),
                    });
                }
            }
            groups.push((st.opacity, std::mem::take(&mut out)));
        }
        groups
    }

    /// The part of the video any of these frames draws on (with room for
    /// outlines), whole pixels, even sizes and offsets (for 4:2:0 video).
    pub fn area(&mut self, frames: &[Values]) -> Option<Area> {
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let mut seen = std::collections::HashSet::new();
        for v in frames {
            // Frames with the same text lay out the same.
            let gap = v.gap.map(|g| gap_text(g).len() as i64 * 2 + g.is_sign_negative() as i64);
            let key =
                (v.speed.round() as i64, v.gain.round() as i64, v.buttons, (v.time * 100.0).floor() as i64 / 6000, gap);
            if !seen.insert(key) {
                continue;
            }
            for (_, prims) in self.layout(v) {
                grow(&mut self.fonts, &prims, &mut b);
            }
        }
        area_of(b, self.width, self.height)
    }
}

/// A gap in seconds: 0.123 -> "+0.12", -0.34 -> "−0.34" (a minus sign), 75.5 -> "+1:15.50"; cut, not rounded.
pub fn gap_text(seconds: f64) -> String {
    let cs = (seconds.abs() * 100.0 + 1e-6).floor() as u64;
    let sign = if seconds < 0.0 && cs > 0 { '\u{2212}' } else { '+' };
    if cs >= 6000 {
        format!("{sign}{}", clock(cs as f64 / 100.0))
    } else {
        format!("{sign}{}.{:02}", cs / 100, cs % 100)
    }
}

/// 94.826 -> "1:34.82", 3725.5 -> "1:02:05.50" (cut, not rounded, as timers do).
pub fn clock(seconds: f64) -> String {
    let cs = (seconds.max(0.0) * 100.0 + 1e-6).floor() as u64;
    let (h, m, s, c) = (cs / 360_000, cs / 6000 % 60, cs / 100 % 60, cs % 100);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}.{c:02}")
    } else {
        format!("{m}:{s:02}.{c:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::paint::SAMPLE;
    use tiny_skia::Pixmap;

    #[test]
    fn timer_text() {
        assert_eq!(clock(94.826), "1:34.82");
        assert_eq!(clock(0.0), "0:00.00");
        assert_eq!(clock(3725.5), "1:02:05.50");
        assert_eq!(
            (gap_text(0.129), gap_text(-0.34), gap_text(-0.004), gap_text(75.5)),
            ("+0.12".into(), "\u{2212}0.34".into(), "+0.00".into(), "+1:15.50".into())
        );
    }

    #[test]
    fn draws_inside_its_area() {
        let mut o = Overlays::default();
        for w in Which::ALL {
            *o.slot(w) = Some(Style::default_for(w));
        }
        let mut p = Painter::new(&o, 1920, 1080, Has::ALL).unwrap();
        let v = SAMPLE;
        let a = p.area(&[v]).unwrap();
        assert!(a.x.is_multiple_of(2) && a.w.is_multiple_of(2) && a.x + a.w <= 1920 && a.y + a.h <= 1080);
        let mut canvas = Pixmap::new(a.w, a.h).unwrap();
        p.draw(&v, a, &mut canvas);
        let opaque = canvas.data().as_chunks::<4>().0.iter().filter(|p| p[3] == 255).count();
        assert!(opaque > 1000, "{opaque}");
    }
}

// The overlays' fonts: Play built in, "Sans" and "Mono" as the app shows them, any other installed family by name; glyph outlines.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use tiny_skia::{Path, PathBuilder, Transform};

const PLAY_REGULAR: &[u8] = include_bytes!("../../fonts/Play-Regular.ttf");
const PLAY_BOLD: &[u8] = include_bytes!("../../fonts/Play-Bold.ttf");

/// The app's monospace font (Theme.mono in app/ui/widgets.slint).
const MONO: &str = "DejaVu Sans Mono";

/// A font file's bytes and the face's index in it.
#[derive(Clone)]
struct FontData {
    data: Arc<Vec<u8>>,
    index: u32,
}

fn system() -> &'static fontdb::Database {
    static DB: OnceLock<fontdb::Database> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        db
    })
}

/// The family the desktop uses for "sans-serif" (Slint's default text font):
/// fontconfig's choice on Linux.
fn default_sans() -> Vec<String> {
    let mut v = vec![];
    if cfg!(unix) {
        if let Ok(o) = std::process::Command::new("fc-match").args(["-f", "%{family[0]}", "sans-serif"]).output() {
            let f = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if !f.is_empty() {
                v.push(f);
            }
        }
    }
    v.extend(["Segoe UI", "Noto Sans", "DejaVu Sans", "Liberation Sans", "Arial"].map(String::from));
    v
}

/// The font for an overlay's `font` setting and weight. Err: the family isn't
/// installed (the name, for people).
fn find(family: &str, bold: bool) -> Result<FontData, String> {
    if family == "Play" {
        static PLAY: OnceLock<[Arc<Vec<u8>>; 2]> = OnceLock::new();
        let play = PLAY.get_or_init(|| [Arc::new(PLAY_REGULAR.to_vec()), Arc::new(PLAY_BOLD.to_vec())]);
        return Ok(FontData { data: play[bold as usize].clone(), index: 0 });
    }
    let names: Vec<String> = match family {
        "Sans" => default_sans(),
        "Mono" => vec![MONO.into(), "Noto Sans Mono".into(), "Consolas".into(), "Courier New".into()],
        f => vec![f.to_string()],
    };
    let db = system();
    let weight = if bold { fontdb::Weight::BOLD } else { fontdb::Weight::NORMAL };
    for name in &names {
        let q = fontdb::Query { families: &[fontdb::Family::Name(name)], weight, ..Default::default() };
        if let Some(id) = db.query(&q) {
            if let Some(f) = db.with_face_data(id, |d, i| FontData { data: Arc::new(d.to_vec()), index: i }) {
                return Ok(f);
            }
        }
    }
    Err(format!("the font \"{family}\" isn't installed on this computer"))
}

/// A font ready to draw: its metrics and the glyphs used so far.
pub struct Font {
    data: FontData,
    pub upem: f32,
    ascent: f32,
    descent: f32,
    gap: f32,
    /// Glyph outlines in font units (y up) and advances, by character.
    glyphs: HashMap<char, Option<(Option<Path>, f32)>>,
}

impl Font {
    /// The font for an overlay's `font` setting and weight (find).
    pub fn load(family: &str, bold: bool) -> Result<Font, String> {
        Font::new(find(family, bold)?)
    }

    fn new(data: FontData) -> Result<Font, String> {
        let f = ttf_parser::Face::parse(&data.data, data.index).map_err(|e| format!("unreadable font: {e}"))?;
        let (upem, ascent, descent, gap) =
            (f.units_per_em() as f32, f.ascender() as f32, f.descender() as f32, f.line_gap() as f32);
        Ok(Font { data, upem, ascent, descent, gap, glyphs: HashMap::new() })
    }

    fn glyph(&mut self, c: char) -> Option<&(Option<Path>, f32)> {
        if !self.glyphs.contains_key(&c) {
            let face = ttf_parser::Face::parse(&self.data.data, self.data.index).ok();
            let g = face.and_then(|f| {
                let id = f.glyph_index(c)?;
                let mut b = Outline(PathBuilder::new());
                f.outline_glyph(id, &mut b);
                Some((b.0.finish(), f.glyph_hor_advance(id).unwrap_or(0) as f32))
            });
            self.glyphs.insert(c, g);
        }
        self.glyphs[&c].as_ref()
    }

    /// Width in pixels at `px` pixels per em, with `spacing` after every glyph.
    pub fn width(&mut self, text: &str, px: f32, spacing: f32) -> f32 {
        let s = px / self.upem;
        text.chars().map(|c| self.glyph(c).map_or(0.0, |g| g.1 * s) + spacing).sum()
    }

    pub fn line_height(&self, px: f32) -> f32 {
        (self.ascent - self.descent + self.gap) * px / self.upem
    }

    /// The glyphs of a line whose box starts at (x, top), in pixels.
    pub fn outlines(&mut self, text: &str, px: f32, x: f32, top: f32, spacing: f32) -> Vec<Path> {
        let scale = px / self.upem;
        let baseline = top + (self.ascent + self.gap / 2.0) * scale;
        let mut pen = x;
        let mut out = vec![];
        for c in text.chars() {
            let Some((path, adv)) = self.glyph(c) else { continue };
            let at = Transform::from_row(scale, 0.0, 0.0, -scale, pen, baseline);
            if let Some(p) = path.clone().and_then(|p| p.transform(at)) {
                out.push(p);
            }
            pen += adv * scale + spacing;
        }
        out
    }
}

struct Outline(PathBuilder);

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

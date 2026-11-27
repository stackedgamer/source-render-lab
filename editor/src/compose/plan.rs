// What the picture at a moment is made of, before any pixel is drawn: each
// layer's pixels (a decoded frame or a drawn title), its colour and look, where
// it goes and how strongly, track by track from the back. The processor
// (mod.rs) and the app's graphics card draw the same plan, so they agree.

use super::draw::Rect;
use super::sample::Sample;
use super::{Frames, Picture};
use crate::project::{file, Colour, Look, Media, Place, Project, Title, TrackKind};
use crate::time::Time;
use srl_runner::overlay::text;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

/// One picture laid onto the canvas.
#[derive(Clone)]
pub struct Layer<S: Sample = u8> {
    pub pixels: Picture<S>,
    /// The part of `pixels` drawn, in pixels: x, y, w, h.
    pub part: [u32; 4],
    /// Where on the canvas.
    pub to: Rect,
    /// Opacity times fades and crossfades, 0-1.
    pub alpha: f32,
    /// Applied to `pixels` first (neutral for titles).
    pub colour: Colour,
    pub look: Look,
    /// The frame's timeline time in flicks (moves the grain).
    pub seed: u64,
}

impl<S: Sample> Layer<S> {
    pub fn has_effects(&self) -> bool {
        !self.colour.is_neutral() || !self.look.is_neutral()
    }
}

/// One track's part, from the back.
pub enum Step<S: Sample = u8> {
    /// The whole picture, solid and in place: it replaces the canvas.
    Whole(Layer<S>),
    /// In front of the canvas (black where nothing is yet).
    Over(Layer<S>),
    /// A crossfade: the layers added up by how much each shows, then in
    /// front of the canvas (or as the canvas, on black, when nothing is yet).
    Blend(Vec<Layer<S>>),
}

/// The picture at a moment, w × h, as steps from the back.
pub struct Plan<S: Sample = u8> {
    pub w: u32,
    pub h: u32,
    pub steps: Vec<Step<S>>,
}

/// A title drawn at one picture size: where it sits and its pixels.
pub(super) struct TitleDrawn<S: Sample> {
    pub(super) area: Rect,
    pixels: Picture<S>,
    /// As a whole picture's layer, clear outside it (for a video track; made when first needed).
    layer: OnceLock<Picture<S>>,
}

/// Titles drawn once per text, look and picture size (the runner's overlay
/// drawing, 8-bit; held in the pictures' own values).
pub struct Titles<S: Sample = u8> {
    drawn: HashMap<String, Option<Arc<TitleDrawn<S>>>>,
}

impl<S: Sample> Default for Titles<S> {
    fn default() -> Self {
        Titles { drawn: HashMap::new() }
    }
}

impl<S: Sample> Titles<S> {
    pub(super) fn get(&mut self, t: &Title, w: u32, h: u32) -> Option<Arc<TitleDrawn<S>>> {
        let key = format!("{w}x{h} {}", file::title_json(t));
        if self.drawn.len() > 64 {
            self.drawn.clear();
        }
        let made = || {
            let d = text::draw(&t.text, &t.style, w, h).ok().flatten()?;
            let a = d.area;
            Some(Arc::new(TitleDrawn {
                area: Rect { x0: a.x as f64, y0: a.y as f64, x1: (a.x + a.w) as f64, y1: (a.y + a.h) as f64 },
                pixels: Picture { w: a.w, h: a.h, rgba: Arc::new(d.rgba.into_iter().map(S::from8).collect()) },
                layer: OnceLock::new(),
            }))
        };
        self.drawn.entry(key).or_insert_with(made).clone()
    }
}

impl<S: Sample> TitleDrawn<S> {
    /// A layer of the title as drawn.
    fn layer_as_drawn(&self, to: Rect, alpha: f32) -> Layer<S> {
        let p = &self.pixels;
        Layer { pixels: p.clone(), part: [0, 0, p.w, p.h], to, alpha, ..plain() }
    }

    /// A layer of the title as a whole picture's layer (on a video track).
    fn layer_whole(&self, w: u32, h: u32, to: Rect, alpha: f32) -> Layer<S> {
        let pixels = self.layer.get_or_init(|| whole_layer(&self.pixels, self.area, w, h)).clone();
        let a = self.area;
        Layer {
            pixels,
            part: [a.x0 as u32, a.y0 as u32, (a.x1 - a.x0) as u32, (a.y1 - a.y0) as u32],
            to,
            alpha,
            ..plain()
        }
    }
}

/// A layer without effects (fill in the rest).
fn plain<S: Sample>() -> Layer<S> {
    Layer {
        pixels: Picture { w: 0, h: 0, rgba: Arc::default() },
        part: [0; 4],
        to: Rect { x0: 0.0, y0: 0.0, x1: 0.0, y1: 0.0 },
        alpha: 0.0,
        colour: Colour::default(),
        look: Look::default(),
        seed: 0,
    }
}

/// A title's pixels where it is drawn in a w × h picture, clear elsewhere.
fn whole_layer<S: Sample>(d: &Picture<S>, area: Rect, w: u32, h: u32) -> Picture<S> {
    let (x, y) = (area.x0 as u32, area.y0 as u32);
    let mut v = vec![S::default(); (w * h * 4) as usize];
    for row in 0..d.h.min(h.saturating_sub(y)) {
        let n = (d.w.min(w.saturating_sub(x)) * 4) as usize;
        let src = (row * d.w * 4) as usize;
        let dst = (((y + row) * w + x) * 4) as usize;
        v[dst..dst + n].copy_from_slice(&d.rgba[src..src + n]);
    }
    Picture { w, h, rgba: Arc::new(v) }
}

/// The plan of the picture at timeline time `t`, w × h: the video tracks from
/// the back (black where nothing is), each clip graded, its look applied,
/// placed, sized and faded, the ones in a crossfade blended; then the titles
/// in front. Asks `frames` for the decoded pictures.
pub fn plan<S: Sample>(
    p: &Project,
    t: Time,
    w: u32,
    h: u32,
    frames: &mut dyn Frames<S>,
    titles: &mut Titles<S>,
) -> Plan<S> {
    let mut steps = vec![];
    for k in 0..p.video_tracks() {
        steps.extend(track(p, k, t, w, h, frames, titles));
    }
    for k in (0..p.tracks.len()).filter(|&k| p.tracks[k].kind == TrackKind::Text) {
        for (c, weight) in p.showing(k, t) {
            let Some(title) = p.media(c.media).and_then(|m| m.title.as_ref()) else { continue };
            let place = c.placement.at(c.source(t));
            let alpha = weight * place.opacity as f32;
            let Some(d) = titles.get(title, w, h).filter(|_| alpha > 0.0) else { continue };
            steps.push(Step::Over(d.layer_as_drawn(placed(d.area, place, w, h), alpha)));
        }
    }
    Plan { w, h, steps }
}

/// One video track's clips at `t`; a title there is drawn in the track's
/// place, under the tracks above it.
fn track<S: Sample>(
    p: &Project,
    k: usize,
    t: Time,
    w: u32,
    h: u32,
    frames: &mut dyn Frames<S>,
    titles: &mut Titles<S>,
) -> Option<Step<S>> {
    let mut layers = vec![];
    let mut home = vec![];
    for (c, weight) in p.showing(k, t) {
        let Some(m) = p.media(c.media) else { continue };
        let place = c.placement.at(c.source(t));
        let alpha = weight * place.opacity as f32;
        if alpha <= 0.0 {
            continue;
        }
        if let Some(title) = &m.title {
            if let Some(d) = titles.get(title, w, h) {
                layers.push(d.layer_whole(w, h, placed(d.area, place, w, h), alpha));
                home.push(false);
            }
            continue;
        }
        if let Some(pic) = frames.frame(m, c.source(t), w, h) {
            let area = content(m, w, h);
            let part = [area.x0 as u32, area.y0 as u32, area.width(), area.height()];
            let to = placed(area, place, w, h);
            let whole = area == Rect { x0: 0.0, y0: 0.0, x1: w as f64, y1: h as f64 };
            home.push(whole && place.is_home());
            layers.push(Layer { pixels: pic, part, to, alpha, colour: c.colour, look: c.look, seed: t.0 as u64 });
        }
    }
    match layers.len() {
        0 => None,
        // The whole picture, solid: nothing below shows.
        1 if layers[0].alpha >= 1.0 && home[0] => Some(Step::Whole(layers.pop()?)),
        1 => Some(Step::Over(layers.pop()?)),
        _ => Some(Step::Blend(layers)),
    }
}

/// Where a layer goes: its usual rectangle sized about its middle and moved by
/// shares of the picture's width and height.
pub(super) fn placed(home: Rect, pl: Place, w: u32, h: u32) -> Rect {
    let (cx, cy) = ((home.x0 + home.x1) / 2.0 + pl.x * w as f64, (home.y0 + home.y1) / 2.0 + pl.y * h as f64);
    let (hw, hh) = ((home.x1 - home.x0) / 2.0 * pl.size, (home.y1 - home.y0) / 2.0 * pl.size);
    Rect { x0: cx - hw, y0: cy - hh, x1: cx + hw, y1: cy + hh }
}

/// The part of a w × h frame of `m` its picture fills (decoded letterboxed,
/// as ffmpeg's `force_original_aspect_ratio=decrease` and centred pad). A
/// file of another shape loses a pixel at its edges, so no bar shows.
pub(super) fn content(m: &Media, w: u32, h: u32) -> Rect {
    let (mw, mh) = (m.width.max(1) as u64, m.height.max(1) as u64);
    let (cw, ch) = if mw * h as u64 == mh * w as u64 {
        return Rect { x0: 0.0, y0: 0.0, x1: w as f64, y1: h as f64 };
    } else if mw * h as u64 > mh * w as u64 {
        (w, ((w as u64 * mh) as f64 / mw as f64).round() as u32)
    } else {
        (((h as u64 * mw) as f64 / mh as f64).round() as u32, h)
    };
    let (cw, ch) = (cw.min(w), ch.min(h));
    let (x, y) = ((w - cw) / 2, (h - ch) / 2);
    let inset = |a: u32, n: u32, whole: u32| if n < whole { (a + 1, n.saturating_sub(2).max(1)) } else { (a, n) };
    let ((x, cw), (y, ch)) = (inset(x, cw, w), inset(y, ch, h));
    Rect { x0: x as f64, y0: y as f64, x1: (x + cw) as f64, y1: (y + ch) as f64 }
}

impl Rect {
    fn width(&self) -> u32 {
        (self.x1 - self.x0) as u32
    }

    fn height(&self) -> u32 {
        (self.y1 - self.y0) as u32
    }
}

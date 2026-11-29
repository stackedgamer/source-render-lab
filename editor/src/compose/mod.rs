// The picture at any moment: one plan (plan.rs) for the preview (small) and
// the export (full size), so what you see is what you export. Drawn here on the
// processor (draw.rs; a clip's colour: grade.rs, its look: look/), or on the
// graphics card (gpu/) from the same plan and the same tables.

mod bands;
pub mod draw;
pub mod gpu;
pub mod grade;
pub mod look;
pub mod plan;
pub mod sample;

use crate::project::{ClipId, Media, Project, TrackKind};
use crate::time::Time;
use draw::{draw, Mode, Rect, Src};
use plan::{content, placed};
pub use plan::{Layer, Plan, Step, Titles};
use sample::Sample;
use std::sync::Arc;

/// RGBA pixels, w × h, of 8-bit values (or 16-bit: a 10-bit export).
#[derive(Clone)]
pub struct Picture<S: Sample = u8> {
    pub w: u32,
    pub h: u32,
    pub rgba: Arc<Vec<S>>,
}

impl<S: Sample> Picture<S> {
    pub fn black(w: u32, h: u32) -> Picture<S> {
        let mut v = vec![S::default(); (w * h * 4) as usize];
        v.iter_mut().skip(3).step_by(4).for_each(|a| *a = S::put(S::MAX));
        Picture { w, h, rgba: Arc::new(v) }
    }
}

/// Where pictures of media come from: the decoders, or the scrubbing copy.
pub trait Frames<S: Sample = u8> {
    /// Media `m` at its own time `t`, fitted into w × h.
    fn frame(&mut self, m: &Media, t: Time, w: u32, h: u32) -> Option<Picture<S>>;
}

/// The picture at timeline time `t`, w × h, drawn on the processor (`plan::plan`).
pub fn picture<S: Sample>(
    p: &Project,
    t: Time,
    w: u32,
    h: u32,
    frames: &mut dyn Frames<S>,
    titles: &mut Titles<S>,
) -> Picture<S> {
    draw_plan(&plan::plan(p, t, w, h, frames, titles))
}

/// Draws a plan on the processor.
pub fn draw_plan<S: Sample>(plan: &Plan<S>) -> Picture<S> {
    let (w, h) = (plan.w, plan.h);
    let mut canvas: Option<Picture<S>> = None;
    for step in &plan.steps {
        match step {
            Step::Whole(l) => canvas = Some(effected(l)),
            Step::Over(l) => {
                let dst = canvas.get_or_insert_with(|| Picture::black(w, h));
                draw_layer(Arc::make_mut(&mut dst.rgba).as_mut_slice(), w, h, l, Mode::Over);
            }
            Step::Blend(many) => match &mut canvas {
                None => {
                    let mut dst = Picture::black(w, h);
                    many.iter()
                        .for_each(|l| draw_layer(Arc::make_mut(&mut dst.rgba).as_mut_slice(), w, h, l, Mode::Add));
                    canvas = Some(dst);
                }
                Some(dst) => {
                    let mut layer = vec![S::default(); (w * h * 4) as usize];
                    many.iter().for_each(|l| draw_layer(&mut layer, w, h, l, Mode::Add));
                    draw::over_all(Arc::make_mut(&mut dst.rgba).as_mut_slice(), &layer);
                }
            },
        }
    }
    canvas.unwrap_or_else(|| Picture::black(w, h))
}

/// A layer's pixels with its colour and look applied.
fn effected<S: Sample>(l: &Layer<S>) -> Picture<S> {
    let mut pic = l.pixels.clone();
    if !l.colour.is_neutral() {
        grade::grade(Arc::make_mut(&mut pic.rgba).as_mut_slice(), pic.w, &l.colour);
    }
    if !l.look.is_neutral() {
        look::apply(Arc::make_mut(&mut pic.rgba).as_mut_slice(), pic.w, &l.look, l.seed);
    }
    pic
}

fn draw_layer<S: Sample>(dst: &mut [S], w: u32, h: u32, l: &Layer<S>, mode: Mode) {
    let pic = if l.has_effects() { effected(l) } else { l.pixels.clone() };
    let [x, y, pw, ph] = l.part;
    draw(dst, w, h, &Src { rgba: &pic.rgba, stride: pic.w, x, y, w: pw, h: ph }, l.to, l.alpha, mode);
}

/// Where each clip showing at `t` sits in a w × h picture, front first (the
/// titles, then the video tracks from the front): its id and box in shares of
/// the picture (x0, y0, x1, y1). For picking a clip in the viewer. The tracks
/// go video, sound, titles, so from the last track back is front first.
pub fn boxes<S: Sample>(p: &Project, t: Time, w: u32, h: u32, titles: &mut Titles<S>) -> Vec<(ClipId, [f64; 4])> {
    let share = |r: Rect| [r.x0 / w as f64, r.y0 / h as f64, r.x1 / w as f64, r.y1 / h as f64];
    let mut out = vec![];
    for k in (0..p.tracks.len()).rev() {
        let kind = p.tracks[k].kind;
        for (c, _) in p.showing(k, t) {
            let Some(m) = p.media(c.media) else { continue };
            let place = c.placement.at(c.source(t));
            let home = match (kind, &m.title) {
                (TrackKind::Audio, _) => continue,
                (_, Some(title)) => {
                    let Some(d) = titles.get(title, w, h) else { continue };
                    d.area
                }
                (_, None) => content(m, w, h),
            };
            out.push((c.id, share(placed(home, place, w, h))));
        }
    }
    out
}

/// The clips on the video tracks that start showing after `t` and no later
/// than `t + within`: their media and source time then, to open readers in advance.
pub fn upcoming(p: &Project, t: Time, within: Time) -> Vec<(&Media, Time)> {
    let clips = (0..p.video_tracks()).flat_map(|tr| (0..p.tracks[tr].clips.len()).map(move |k| p.presence(tr, k)));
    clips
        .filter_map(|pr| {
            let s = pr.span().0;
            (s > t && s <= t + within).then_some(())?;
            let m = p.media(pr.clip.media).filter(|m| m.video)?;
            Some((m, pr.clip.source(s)))
        })
        .collect()
}

/// The preview's size for a project: `w` wide, even, at the project's shape.
pub fn fit(p: &Project, w: u32) -> (u32, u32) {
    let h = (w as f64 * p.height as f64 / p.width as f64 / 2.0).round() as u32 * 2;
    (w, h.max(2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit;
    use crate::project::tests::media;
    use crate::project::Title;

    /// Pictures whose first byte says which media and which frame.
    struct Fake;
    impl Frames for Fake {
        fn frame(&mut self, m: &Media, t: Time, w: u32, h: u32) -> Option<Picture> {
            let mut v = vec![0u8; (w * h * 4) as usize];
            v[0] = m.id.0 as u8;
            v[1] = m.rate.index(t) as u8;
            Some(Picture { w, h, rgba: Arc::new(v) })
        }
    }

    #[test]
    fn picks_the_clip_and_its_frame() {
        let mut p = Project::new("t");
        let a = p.add_media(media("a", 2.0));
        let b = p.add_media(media("b", 2.0));
        edit::add(&mut p, a, None);
        let c = edit::add(&mut p, b, Some(Time::from_secs(3.0))).unwrap();
        edit::trim(&mut p, c, edit::Edge::Start, Time::from_secs(3.5));
        let at = |s: f64| {
            let pic = picture(&p, Time::from_secs(s), 4, 2, &mut Fake, &mut Titles::default());
            (pic.rgba[0], pic.rgba[1], pic.rgba[3])
        };
        assert_eq!(at(0.5), (a.0 as u8, 30, 0));
        assert_eq!(at(2.5), (0, 0, 255), "the gap is black");
        // b starts at 3.5 from its own 0.5 s: at 4.0 it shows its frame 60.
        assert_eq!(at(4.0), (b.0 as u8, 60, 0));
        let (m, from) = upcoming(&p, Time::from_secs(3.0), Time::from_secs(1.0))[0];
        assert_eq!((m.id, from), (b, Time::from_secs(0.5)));
        assert_eq!(fit(&p, 1280), (1280, 720));
    }

    /// Plain solid colours: media 1 white, media 2 grey 100.
    struct Flat;
    impl Frames for Flat {
        fn frame(&mut self, m: &Media, _: Time, w: u32, h: u32) -> Option<Picture> {
            let v = if m.id.0 == 1 { 255 } else { 100 };
            Some(Picture { w, h, rgba: Arc::new([v, v, v, 255].repeat((w * h) as usize)) })
        }
    }

    #[test]
    fn blends_crossfades_and_fades() {
        let mut p = Project::new("t");
        let a = p.add_media(media("a", 4.0));
        let b = p.add_media(media("b", 4.0));
        assert_eq!((a.0, b.0), (1, 2));
        edit::add(&mut p, a, None);
        let c = edit::add(&mut p, b, None).unwrap();
        edit::set_crossfade(&mut p, c, Time::from_secs(1.0));
        edit::set_fades(&mut p, c, Time::ZERO, Time::from_secs(1.0));
        let px = |s: f64| picture(&p, Time::from_secs(s), 16, 9, &mut Flat, &mut Titles::default()).rgba[0];
        assert_eq!(px(1.0), 255);
        // Halfway through the crossfade (the cut, 3.5 s): half of each.
        assert_eq!(px(3.5), 128 + 50);
        assert_eq!(px(5.0), 100);
        // Fading out to black over the last second.
        assert!(px(6.5) < 100 && px(6.5) > 0);
        let (m, from) = upcoming(&p, Time::from_secs(2.8), Time::from_secs(0.5))[0];
        assert_eq!((m.id, from), (b, Time::ZERO), "its reader opens before the crossfade, at the file's start");
    }

    #[test]
    fn a_track_in_front_placed_sized_and_faded() {
        use crate::project::Setting;
        let mut p = Project::new("t");
        let a = p.add_media(media("a", 4.0));
        let b = p.add_media(media("b", 4.0));
        edit::add(&mut p, a, None);
        let pip = edit::add(&mut p, b, None).unwrap();
        edit::move_to_track(&mut p, pip, 1, Time::ZERO);
        // Half the size, in the right half's middle; fading out from 2 s to 3 s.
        let s = Time::from_secs;
        edit::set_setting(&mut p, pip, Setting::Size, s(0.0), 0.5);
        edit::set_setting(&mut p, pip, Setting::X, s(0.0), 0.25);
        edit::toggle_key(&mut p, pip, Setting::Opacity, s(2.0));
        edit::set_setting(&mut p, pip, Setting::Opacity, s(3.0), 0.0);
        let (w, h) = (64, 36);
        let px = |t: f64, x: u32, y: u32| {
            let pic = picture(&p, s(t), w, h, &mut Flat, &mut Titles::default());
            pic.rgba[((y * w + x) * 4) as usize]
        };
        // The first track (white) everywhere but where the second (grey 100) is: x 32-64, y 9-27.
        assert_eq!((px(1.0, 10, 18), px(1.0, 48, 18), px(1.0, 48, 5), px(1.0, 31, 18)), (255, 100, 255, 255));
        assert_eq!(px(2.5, 48, 18), 178, "half faded: half of each");
        assert_eq!(px(3.5, 48, 18), 255, "faded out: the track behind");
        let (m, from) = upcoming(&p, s(-0.5), s(1.0))[1];
        assert_eq!((m.id, from), (b, Time::ZERO), "readers open ahead on every video track");
    }

    #[test]
    fn titles_over_the_video() {
        let mut p = Project::new("t");
        let a = p.add_media(media("a", 4.0));
        edit::add(&mut p, a, None);
        let mut title = Title::new("TITLE");
        title.style.color = [255, 0, 0];
        title.style.outline = false;
        edit::add_title(&mut p, title, Time::from_secs(1.0), Time::from_secs(2.0));
        let mut titles = Titles::default();
        let reds = |s: f64, titles: &mut Titles| {
            let pic = picture(&p, Time::from_secs(s), 640, 360, &mut Flat, titles);
            pic.rgba.as_chunks::<4>().0.iter().filter(|x| x[0] == 255 && x[1] == 0).count()
        };
        assert_eq!(reds(0.5, &mut titles), 0);
        let n = reds(2.0, &mut titles);
        assert!(n > 300, "red text on white in the middle: {n}");
        assert_eq!(reds(3.5, &mut titles), 0);
    }

    #[test]
    fn a_title_on_a_video_track_goes_under_the_one_above() {
        let mut p = Project::new("t");
        let a = p.add_media(media("a", 4.0));
        edit::add(&mut p, a, None);
        let b = p.add_media(media("b", 4.0));
        let front = edit::add(&mut p, b, None).unwrap();
        edit::move_to_track(&mut p, front, 1, Time::ZERO);
        let mut title = Title::new("TITLE");
        title.style.color = [255, 0, 0];
        title.style.outline = false;
        let id = edit::add_title(&mut p, title, Time::ZERO, Time::from_secs(2.0)).unwrap();
        let reds = |p: &Project| {
            let pic = picture(p, Time::from_secs(1.0), 640, 360, &mut Flat, &mut Titles::default());
            pic.rgba.as_chunks::<4>().0.iter().filter(|x| x[0] == 255 && x[1] == 0).count()
        };
        assert!(reds(&p) > 300, "on the titles track: over everything");
        // Onto the first video track: the second one, solid and whole, covers it.
        assert!(edit::move_to_track(&mut p, id, 0, Time::ZERO));
        p.check().unwrap();
        assert_eq!(reds(&p), 0);
        // Small and to the side in front: the title shows beside it.
        edit::set_setting(&mut p, front, crate::project::Setting::Size, Time::ZERO, 0.2);
        edit::set_setting(&mut p, front, crate::project::Setting::X, Time::ZERO, 0.4);
        assert!(reds(&p) > 300);
    }

    #[test]
    fn boxes_front_first_and_placed() {
        let mut p = Project::new("t");
        let a = p.add_media(media("a", 4.0));
        let id = edit::add(&mut p, a, None).unwrap();
        let t = Time::from_secs(1.0);
        edit::set_setting(&mut p, id, crate::project::Setting::Size, t, 0.5);
        edit::set_setting(&mut p, id, crate::project::Setting::X, t, 0.25);
        edit::add_title(&mut p, Title::new("TITLE"), Time::ZERO, Time::from_secs(2.0));
        let b = boxes(&p, t, 640, 360, &mut Titles::<u8>::default());
        assert_eq!(b.len(), 2);
        assert_ne!(b[0].0, id, "the title is in front");
        assert_eq!(b[1], (id, [0.5, 0.25, 1.0, 0.75]), "half size, a quarter to the right");
    }
}

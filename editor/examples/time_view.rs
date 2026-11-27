// TEMPORARY: time the viewer's composing on a real project; dump frames.
use srl_editor::compose::{self, Frames, Picture, Titles};
use srl_editor::media::decode::Decoders;
use srl_editor::project::{file, Media};
use srl_editor::time::Time;
use std::time::Instant;
struct Timed(Decoders, f64);
impl Frames for Timed {
    fn frame(&mut self, m: &Media, t: Time, w: u32, h: u32) -> Option<Picture> {
        let s = Instant::now();
        let r = self.0.frame(m, t, w, h);
        self.1 += s.elapsed().as_secs_f64();
        r
    }
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let p = file::load(std::path::Path::new(&a[1])).unwrap();
    if a[2] == "dump" {
        // dump <out dir> <w> <secs...>
        let w: u32 = a[4].parse().unwrap();
        let (w, h) = compose::fit(&p, w);
        for s in &a[5..] {
            let t = p.rate.snap(Time::from_secs(s.parse().unwrap()));
            let mut d = Decoders::new(w, h);
            let pic = compose::picture(&p, t, w, h, &mut d, &mut Titles::default());
            std::fs::write(format!("{}/{s}.rgba", a[3]), &*pic.rgba).unwrap();
        }
        return;
    }
    let p = if a.get(3).map(|s| s == "plain").unwrap_or(false) { p.without_effects() } else { p };
    let from: f64 = a[2].parse().unwrap();
    let (w, h) = compose::fit(&p, 1280);
    let mut d = Timed(Decoders::new(w, h), 0.0);
    let mut ti = Titles::default();
    let first = p.rate.index(Time::from_secs(from));
    compose::picture(&p, p.rate.at(first), w, h, &mut d, &mut ti);
    d.1 = 0.0;
    let s = Instant::now();
    let n = 180;
    for k in 1..=n {
        let t = p.rate.at(first + k);
        for (m, src) in compose::upcoming(&p, t, Time::from_secs(0.7)) {
            d.0.prepare(m, src);
        }
        compose::picture(&p, t, w, h, &mut d, &mut ti);
    }
    let all = s.elapsed().as_secs_f64() * 1000.0 / n as f64;
    eprintln!(
        "{w}x{h} per frame: {all:.2} ms, waiting for decode {:.2} ms, compose {:.2} ms",
        d.1 * 1000.0 / n as f64,
        all - d.1 * 1000.0 / n as f64
    );
}

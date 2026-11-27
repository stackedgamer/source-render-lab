// A layer's colour and look on the graphics card, pass by pass as compose's
// grade.rs and look/ do on the processor, with their own tables and numbers.

use super::{Drawer, Kind, Tex, U};
use srl_editor::compose::grade::{sharpen_k, Tone};
use srl_editor::compose::look::{linear, Params, CLARITY_EPS};
use srl_editor::compose::Layer;

impl Drawer {
    /// A layer's pixels with its colour and look applied (compose's `effected`).
    pub(super) unsafe fn effected(&mut self, l: &Layer) -> Result<Tex, String> {
        let mut cur = self.picture(&l.pixels)?;
        let (w, h) = (cur.w, cur.h);
        if let Some(t) = Tone::of(&l.colour) {
            let rows: Vec<Vec<f32>> = (0..3)
                .map(|c| t.tables[c].iter().map(|&v| v as f32).collect())
                .chain([t.factor.iter().map(|&v| v as f32).collect()])
                .collect();
            let tab = self.table(&rows.iter().map(|r| r.as_slice()).collect::<Vec<_>>())?;
            let out = self.take(w, h, Kind::Pixels)?;
            self.pass(
                "tone",
                &out,
                &[("u_src", U::T(&cur)), ("u_tab", U::T(&tab)), ("u_only", U::I(t.only_tables as i32))],
            );
            cur = out;
        }
        let k = sharpen_k(&l.colour);
        if k != 0 && w >= 3 && h >= 3 {
            let out = self.take(w, h, Kind::Pixels)?;
            self.pass("sharpen", &out, &[("u_src", U::T(&cur)), ("u_k", U::I(k))]);
            cur = out;
        }
        if l.look.is_neutral() || w < 2 || h < 2 {
            return Ok(cur);
        }
        let p = Params::of(&l.look, w as usize, h as usize, l.seed);
        if let Some(c) = &p.clarity {
            let (sw, sh) = (c.small.0 as i32, c.small.1 as i32);
            let none = self.table(&[&[0.0; 256]])?;
            let stats = self.take(sw, sh, Kind::Floats)?;
            self.pass(
                "shrink",
                &stats,
                &[("u_src", U::T(&cur)), ("u_tab", U::T(&none)), ("u_kind", U::I(0)), ("u_small", U::I2(sw, sh))],
            );
            let stats = self.blur(stats, c.r, 2)?;
            let fit = self.take(sw, sh, Kind::Floats)?;
            self.pass("fit", &fit, &[("u_src", U::T(&stats)), ("u_eps", U::F(CLARITY_EPS))]);
            let fit = self.blur(fit, c.r, 1)?;
            let out = self.take(w, h, Kind::Pixels)?;
            self.pass("clarity", &out, &[("u_src", U::T(&cur)), ("u_fit", U::T(&fit)), ("u_k", U::F(c.k))]);
            cur = out;
        }
        let glow = match &p.glow {
            Some(g) => {
                let (sw, sh) = (g.small.0 as i32, g.small.1 as i32);
                let tab = self.table(&[&g.part, &linear()])?;
                let small = self.take(sw, sh, Kind::Floats)?;
                self.pass(
                    "shrink",
                    &small,
                    &[("u_src", U::T(&cur)), ("u_tab", U::T(&tab)), ("u_kind", U::I(1)), ("u_small", U::I2(sw, sh))],
                );
                let narrow = self.blur(small, g.r, 3)?;
                let wide = self.blur(small, g.r * 3.0, 3)?;
                let mixed = self.take(sw, sh, Kind::Floats)?;
                self.pass(
                    "glow_mix",
                    &mixed,
                    &[("u_narrow", U::T(&narrow)), ("u_wide", U::T(&wide)), ("u_strength", U::F(g.strength))],
                );
                Some(mixed)
            }
            None => None,
        };
        let vig: Vec<f32> = p.vignette.as_ref().map_or(vec![256.0; 1024], |k| k.iter().map(|&v| v as f32).collect());
        let vig = self.table(&[&vig])?;
        let weight = self.table(&[&p.grain.as_ref().map_or([0.0; 256], |g| g.weight)])?;
        let grid = p.grain.as_ref().and_then(|g| g.grid).map_or((0, 0), |(gw, gh)| (gw as i32, gh as i32));
        let out = self.take(w, h, Kind::Pixels)?;
        let screen = self.screen;
        self.pass(
            "finish",
            &out,
            &[
                ("u_src", U::T(&cur)),
                ("u_glow", U::T(glow.as_ref().unwrap_or(&vig))),
                ("u_screen", U::T(&screen)),
                ("u_vig", U::T(&vig)),
                ("u_weight", U::T(&weight)),
                ("u_has_glow", U::I(glow.is_some() as i32)),
                ("u_has_vig", U::I(p.vignette.is_some() as i32)),
                ("u_has_grain", U::I(p.grain.is_some() as i32)),
                ("u_grid", U::I2(grid.0, grid.1)),
                ("u_seed", U::Bits(p.grain.as_ref().map_or(0, |g| g.seed))),
                ("u_bars", U::I(p.bars as i32)),
            ],
        );
        Ok(out)
    }

    /// `passes` box blurs of radius `r` across and then down (soft.rs `blur`).
    unsafe fn blur(&mut self, mut t: Tex, r: f32, passes: usize) -> Result<Tex, String> {
        for _ in 0..passes {
            for dir in [(1, 0), (0, 1)] {
                let out = self.take(t.w, t.h, Kind::Floats)?;
                self.pass("blur", &out, &[("u_src", U::T(&t)), ("u_dir", U::I2(dir.0, dir.1)), ("u_r", U::F(r))]);
                t = out;
            }
        }
        Ok(t)
    }
}

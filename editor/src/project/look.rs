// A video clip's look effects: glow, vignette, film grain, clarity and
// letterbox bars, each a whole percent; and the Looks, one-click presets that
// set them together with the colour (colour.rs). compose/look/ applies them.

use super::{Colour, Grade, Wheel};
use serde_json::{json, Value};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Effect {
    /// How much the bright parts glow (0: none).
    Glow,
    /// How bright a part must be to glow, in percent of white.
    GlowThreshold,
    /// How far the glow spreads.
    GlowSize,
    /// How much darker the corners get (0: none).
    Vignette,
    /// How far in from the corners it reaches.
    VignetteSize,
    /// How gradually it fades in.
    VignetteSoftness,
    /// How strong the film grain is (0: none).
    Grain,
    /// How coarse its specks are.
    GrainSize,
    /// Local contrast: detail stronger above 0 (edges kept, no halos), softer below.
    Clarity,
    /// Black bars top and bottom, in percent of the height (both together);
    /// a ratio (`Look::ratio`) overrides it.
    Bars,
}

impl Effect {
    pub const ALL: [Effect; 10] = [
        Effect::Glow,
        Effect::GlowThreshold,
        Effect::GlowSize,
        Effect::Vignette,
        Effect::VignetteSize,
        Effect::VignetteSoftness,
        Effect::Grain,
        Effect::GrainSize,
        Effect::Clarity,
        Effect::Bars,
    ];

    /// Its name in the project file.
    pub fn name(self) -> &'static str {
        match self {
            Effect::Glow => "glow",
            Effect::GlowThreshold => "glow_threshold",
            Effect::GlowSize => "glow_size",
            Effect::Vignette => "vignette",
            Effect::VignetteSize => "vignette_size",
            Effect::VignetteSoftness => "vignette_softness",
            Effect::Grain => "grain",
            Effect::GrainSize => "grain_size",
            Effect::Clarity => "clarity",
            Effect::Bars => "bars",
        }
    }

    /// The percent it takes (the sliders reach 100; the strengths go to 200 typed).
    pub fn range(self) -> (i32, i32) {
        match self {
            Effect::Glow | Effect::Vignette | Effect::Grain => (0, 200),
            Effect::Clarity => (-100, 200),
            Effect::Bars => (0, 80),
            _ => (0, 100),
        }
    }

    /// What it is with nothing set: the strengths 0, the rest where they look
    /// right once a strength is turned up.
    pub fn default_value(self) -> i32 {
        match self {
            Effect::GlowThreshold => 70,
            Effect::GlowSize | Effect::GrainSize => 40,
            Effect::VignetteSize | Effect::VignetteSoftness => 50,
            _ => 0,
        }
    }
}

/// The bar ratios offered (width to height, in hundredths): scope, 2:1, 1.85:1.
pub const RATIOS: [u16; 3] = [239, 200, 185];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Look {
    values: [i16; 10],
    /// Bars to make the picture this wide to its height, in hundredths (239:
    /// 2.39:1); 0: `Effect::Bars` says how thick.
    ratio: u16,
}

impl Default for Look {
    fn default() -> Look {
        Look { values: Effect::ALL.map(|e| e.default_value() as i16), ratio: 0 }
    }
}

impl Look {
    pub fn get(&self, e: Effect) -> i32 {
        self.values[e as usize] as i32
    }

    /// Sets one, held within its range; setting the bars' thickness drops the ratio.
    pub fn set(&mut self, e: Effect, percent: i32) {
        let (lo, hi) = e.range();
        self.values[e as usize] = percent.clamp(lo, hi) as i16;
        if e == Effect::Bars {
            self.ratio = 0;
        }
    }

    pub fn with(mut self, e: Effect, percent: i32) -> Look {
        self.set(e, percent);
        self
    }

    pub fn ratio(&self) -> u16 {
        self.ratio
    }

    /// Bars for a ratio in hundredths (100-400; 0: none, and no bars at all).
    pub fn with_ratio(mut self, hundredths: u16) -> Look {
        self.values[Effect::Bars as usize] = 0;
        self.ratio = if hundredths == 0 { 0 } else { hundredths.clamp(100, 400) };
        self
    }

    /// The share of a w × h picture's height the bars cover, both together.
    pub fn bars_share(&self, w: u32, h: u32) -> f64 {
        if self.ratio > 0 {
            (1.0 - w as f64 / h.max(1) as f64 * 100.0 / self.ratio as f64).max(0.0)
        } else {
            self.get(Effect::Bars) as f64 / 100.0
        }
    }

    pub fn is_neutral(&self) -> bool {
        [Effect::Glow, Effect::Vignette, Effect::Grain, Effect::Clarity, Effect::Bars].iter().all(|&e| self.get(e) == 0)
            && self.ratio == 0
    }

    /// The effects that do something, by their names on screen.
    pub fn summary(&self) -> String {
        let mut on: Vec<String> = [(Effect::Glow, "Glow"), (Effect::Vignette, "Vignette"), (Effect::Grain, "Grain")]
            .iter()
            .filter(|(e, _)| self.get(*e) != 0)
            .map(|(_, n)| n.to_string())
            .collect();
        match self.get(Effect::Clarity) {
            0 => {}
            c if c > 0 => on.push("Clarity".into()),
            _ => on.push("Soft".into()),
        }
        if self.ratio > 0 {
            on.push(format!("Bars {}:1", self.ratio as f64 / 100.0));
        } else if self.get(Effect::Bars) > 0 {
            on.push("Bars".into());
        }
        on.join(" · ")
    }

    /// As the project file has it: the settings not at their default by name,
    /// and `ratio` (2.39) when the bars go by one.
    pub fn to_json(&self) -> Value {
        let set = Effect::ALL.iter().filter(|&&e| self.get(e) != e.default_value());
        let mut v: serde_json::Map<String, Value> = set.map(|&e| (e.name().to_string(), json!(self.get(e)))).collect();
        if self.ratio > 0 {
            v.insert("ratio".into(), json!(self.ratio as f64 / 100.0));
        }
        Value::Object(v)
    }

    /// Absent (no look), or as `to_json` writes it.
    pub fn from_json(v: Option<&Value>) -> Result<Look, String> {
        let mut out = Look::default();
        let Some(v) = v else { return Ok(out) };
        for (name, v) in v.as_object().ok_or("look is not an object")? {
            if name == "ratio" {
                let r = v.as_f64().filter(|r| (1.0..=4.0).contains(r)).ok_or("ratio is not from 1 to 4")?;
                out = out.with_ratio((r * 100.0).round() as u16);
                continue;
            }
            let e = Effect::ALL.into_iter().find(|e| e.name() == name).ok_or(format!("unknown look setting {name}"))?;
            let (lo, hi) = e.range();
            let n = v.as_i64().filter(|n| (lo as i64..=hi as i64).contains(n));
            let ratio = out.ratio;
            out.set(e, n.ok_or(format!("{name} is not a whole number from {lo} to {hi}"))? as i32);
            out.ratio = ratio;
        }
        Ok(out)
    }

    /// The Looks: a name, the colour and the effects it gives (a starting
    /// point; every slider changes it from there). The first is none of it.
    pub fn looks() -> [(&'static str, Colour, Look); 5] {
        use Effect::*;
        let (c, l) = (Colour::default(), Look::default());
        let cinematic = Colour::presets()[4].1;
        [
            ("None", c, l),
            (
                "Cinematic",
                cinematic.with(Grade::Shadows, 12),
                l.with(Vignette, 25).with(Grain, 20).with(GlowThreshold, 80).with(Glow, 15).with_ratio(239),
            ),
            (
                "Dreamy",
                c.with(Grade::Temperature, 20)
                    .with(Grade::Contrast, -10)
                    .with(Grade::Shadows, 15)
                    .with(Grade::Vibrance, 15),
                l.with(Glow, 70).with(GlowThreshold, 55).with(GlowSize, 70).with(Clarity, -20).with(Vignette, 20),
            ),
            (
                "Crisp",
                c.with(Grade::Contrast, 12)
                    .with(Grade::Vibrance, 35)
                    .with(Grade::Saturation, 5)
                    .with(Grade::Sharpness, 20),
                l.with(Clarity, 55),
            ),
            (
                "Retro",
                // Faded, warm, lifted blacks, coarse grain.
                c.with(Grade::Temperature, 30)
                    .with(Grade::Saturation, -30)
                    .with(Grade::Contrast, -15)
                    .with(Grade::Brightness, 4)
                    .with_wheel(Wheel::Shadows, -30, 20)
                    .with_wheel(Wheel::Highlights, -40, 25),
                l.with(Grain, 55)
                    .with(GrainSize, 70)
                    .with(Vignette, 45)
                    .with(VignetteSoftness, 70)
                    .with(Glow, 20)
                    .with(GlowThreshold, 60),
            ),
        ]
    }
}

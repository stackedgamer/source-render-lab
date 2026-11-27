// A video clip's colour and detail: sliders (brightness, contrast, shadows,
// highlights, saturation, vibrance, temperature, sharpness), each a whole percent (the sliders reach ±100; typed, more: Grade::range),
// and three colour wheels (shadows, midtones, highlights), each a tint
// direction and strength; all 0 changes nothing. And the presets that set
// them. compose/grade.rs applies it to the pixels.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Grade {
    Brightness,
    Contrast,
    /// Only the dark parts lighter (or darker); black and the rest stay.
    Shadows,
    /// Only the bright parts lighter (or darker); white and the rest stay.
    Highlights,
    Saturation,
    /// Saturation that strengthens dull colours most and leaves strong ones be.
    Vibrance,
    /// Warmer (orange) above 0, cooler (blue) below.
    Temperature,
    /// Edges crisper above 0 (up to half again their contrast with their
    /// neighbours), softer below.
    Sharpness,
}

impl Grade {
    pub const ALL: [Grade; 8] = [
        Grade::Brightness,
        Grade::Contrast,
        Grade::Shadows,
        Grade::Highlights,
        Grade::Saturation,
        Grade::Vibrance,
        Grade::Temperature,
        Grade::Sharpness,
    ];

    /// Its name in the project file.
    pub fn name(self) -> &'static str {
        match self {
            Grade::Brightness => "brightness",
            Grade::Contrast => "contrast",
            Grade::Shadows => "shadows",
            Grade::Highlights => "highlights",
            Grade::Saturation => "saturation",
            Grade::Vibrance => "vibrance",
            Grade::Temperature => "temperature",
            Grade::Sharpness => "sharpness",
        }
    }

    /// The percent it takes. Past 100 by typing, where more still means
    /// something: not below -100 where that is already none (flat, grey,
    /// soft), and shadows and highlights stop at 100, past which darker parts
    /// would come out lighter than brighter ones.
    pub fn range(self) -> (i32, i32) {
        match self {
            Grade::Brightness | Grade::Temperature => (-200, 200),
            Grade::Contrast | Grade::Saturation | Grade::Vibrance | Grade::Sharpness => (-100, 200),
            Grade::Shadows | Grade::Highlights => (-100, 100),
        }
    }
}

/// The colour wheels: a tint for the dark, the middle and the bright parts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wheel {
    Shadows,
    Midtones,
    Highlights,
}

impl Wheel {
    pub const ALL: [Wheel; 3] = [Wheel::Shadows, Wheel::Midtones, Wheel::Highlights];

    pub fn name(self) -> &'static str {
        match self {
            Wheel::Shadows => "shadows",
            Wheel::Midtones => "midtones",
            Wheel::Highlights => "highlights",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Colour {
    grades: [i16; 8],
    /// Each wheel's point, x right and y up, in percent of its radius (inside
    /// the circle). Its direction is the tint: red at the top, then going
    /// left yellow, green (lower left), cyan (bottom), blue (lower right),
    /// magenta (upper right); `tint` turns it into each channel's share.
    wheels: [[i8; 2]; 3],
}

/// Where red, green and blue sit on a wheel, in degrees (counter-clockwise from the right).
pub const WHEEL_ANGLES: [f64; 3] = [90.0, 210.0, 330.0];

/// A wheel's point as an amount for each channel, -1 to 1, adding up to 0:
/// towards red is red up and green and blue down.
pub fn tint([x, y]: [i8; 2]) -> [f64; 3] {
    let (x, y) = (x as f64 / 100.0, y as f64 / 100.0);
    WHEEL_ANGLES.map(|a| {
        let a = a.to_radians();
        x * a.cos() + y * a.sin()
    })
}

impl Colour {
    /// A wheel's reach, in percent of its radius.
    pub const LIMIT: i8 = 100;

    pub fn get(&self, g: Grade) -> i32 {
        self.grades[g as usize] as i32
    }

    /// Sets one, held within its range.
    pub fn set(&mut self, g: Grade, percent: i32) {
        let (lo, hi) = g.range();
        self.grades[g as usize] = percent.clamp(lo, hi) as i16;
    }

    pub fn with(mut self, g: Grade, percent: i32) -> Colour {
        self.set(g, percent);
        self
    }

    pub fn wheel(&self, w: Wheel) -> [i8; 2] {
        self.wheels[w as usize]
    }

    /// Sets a wheel's point, brought inside the circle if outside.
    pub fn set_wheel(&mut self, w: Wheel, x: i32, y: i32) {
        let (x, y) = (x as f64, y as f64);
        let r = (x * x + y * y).sqrt();
        let k = if r > 100.0 { 100.0 / r } else { 1.0 };
        self.wheels[w as usize] = [(x * k).round() as i8, (y * k).round() as i8];
    }

    pub fn with_wheel(mut self, w: Wheel, x: i32, y: i32) -> Colour {
        self.set_wheel(w, x, y);
        self
    }

    pub fn is_neutral(&self) -> bool {
        *self == Colour::default()
    }

    /// The presets: a name and the settings it gives (a starting point; the
    /// sliders and wheels change it from there). The first is no change.
    pub fn presets() -> [(&'static str, Colour); 7] {
        use Grade::*;
        let n = Colour::default();
        [
            ("None", n),
            ("Vivid", n.with(Contrast, 15).with(Saturation, 10).with(Vibrance, 40)),
            ("Warm", n.with(Temperature, 35).with(Vibrance, 10)),
            ("Cool", n.with(Temperature, -35).with(Contrast, 5)),
            (
                "Cinematic",
                // Teal shadows, warm highlights.
                n.with(Contrast, 20).with(Saturation, -10).with_wheel(Wheel::Shadows, -8, -29).with_wheel(
                    Wheel::Highlights,
                    -13,
                    27,
                ),
            ),
            ("Sharp", n.with(Sharpness, 45).with(Contrast, 8)),
            ("Black & white", n.with(Saturation, -100).with(Contrast, 15)),
        ]
    }
}

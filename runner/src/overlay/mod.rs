// Overlays drawn over the video (speed, keys, timer, a race's gap): their settings, as job files and the app give them.

pub mod data;
pub mod draw;
pub mod feed;
mod fonts;
pub mod gap;
pub mod jumps;
pub mod paint;
mod prims;
pub mod race;
pub mod text;

use serde_json::{json, Map, Value};

/// Where the overlays go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    /// Drawn into the video.
    Video,
    /// Only as a separate transparent video (<out>.overlay.mov).
    File,
    Both,
}

impl Output {
    pub const NAMES: [&'static str; 3] = ["video", "file", "both"];

    pub fn parse(s: &str) -> Option<Output> {
        match s {
            "video" => Some(Output::Video),
            "file" => Some(Output::File),
            "both" => Some(Output::Both),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        Output::NAMES[self as usize]
    }

    pub fn in_video(self) -> bool {
        self != Output::File
    }

    pub fn in_file(self) -> bool {
        self != Output::Video
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Speed,
    Keys,
    Timer,
    /// A race: the followed runner's time behind the leader (or a chosen runner) at the same place.
    Gap,
    /// A race: each runner's name over their head, in the world (drawn by the capture layer with the trails,
    /// trails.rs; not a flat overlay).
    Tags,
}

impl Which {
    pub const ALL: [Which; 5] = [Which::Speed, Which::Keys, Which::Timer, Which::Gap, Which::Tags];

    pub fn name(self) -> &'static str {
        ["speed", "keys", "timer", "gap", "tags"][self as usize]
    }

    /// Drawn flat over the picture (the overlay feed); name tags are drawn in the world instead.
    pub fn flat(self) -> bool {
        self != Which::Tags
    }

    /// The looks each can take; the first is the default.
    pub fn styles(self) -> &'static [&'static str] {
        match self {
            Which::Speed => &["number", "bar", "gain"],
            Which::Keys => &["boxes", "minimal"],
            Which::Timer => &["number"],
            Which::Gap => &["coloured", "plain"],
            Which::Tags => &["white", "runner", "place"],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backdrop {
    None,
    Box,
    Pill,
}

impl Backdrop {
    /// In the order of their names (and of the app's choice).
    pub const ALL: [Backdrop; 3] = [Backdrop::None, Backdrop::Box, Backdrop::Pill];
}

const BACKDROPS: [&str; 3] = ["none", "box", "pill"];

/// One overlay's look and place, as on the app's overlay page.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    /// An index into Which::styles.
    pub style: usize,
    /// "Play" (built in), "Sans" (the system's), "Mono", or an installed family.
    pub font: String,
    /// 0.5-2.5, against the size at a 1280-wide video.
    pub size: f32,
    pub color: [u8; 3],
    pub backdrop: Backdrop,
    /// The backdrop's darkness, 0-1.
    pub backdrop_opacity: f32,
    pub outline: bool,
    /// The whole overlay's opacity, 0.1-1.
    pub opacity: f32,
    /// Speed: the "UNITS / S" line under the number.
    pub units: bool,
    /// The centre, as a share of the video's width and height.
    pub x: f32,
    pub y: f32,
    /// Gap: against whom, by place in the job's `replays` from 1; 0 the leader (the followed runner leading: the next).
    pub against: usize,
    /// Name tags with the "place" style: the colours of 1st, 2nd and 3rd at each moment (the rest: `color`).
    pub places: [[u8; 3]; 3],
}

/// Gold, silver and bronze.
pub const PLACES: [[u8; 3]; 3] = [[255, 200, 60], [210, 215, 224], [217, 140, 74]];

impl Style {
    /// The defaults (the app's too): the Play font, white, in their usual places.
    pub fn default_for(w: Which) -> Style {
        let base = Style {
            style: 0,
            font: "Play".into(),
            size: 1.0,
            color: [255, 255, 255],
            backdrop: Backdrop::None,
            backdrop_opacity: 0.45,
            outline: true,
            opacity: 1.0,
            units: true,
            x: 0.5,
            y: 0.62,
            against: 0,
            places: PLACES,
        };
        match w {
            Which::Speed => base,
            Which::Keys => Style { outline: false, x: 0.12, y: 0.8, ..base },
            Which::Timer => Style { backdrop: Backdrop::Box, outline: false, y: 0.1, ..base },
            Which::Gap => Style { backdrop: Backdrop::Box, outline: false, y: 0.17, ..base },
            Which::Tags => {
                Style { backdrop: Backdrop::Pill, outline: false, size: 0.5, backdrop_opacity: 0.55, ..base }
            }
        }
    }

    fn set(&mut self, w: Which, key: &str, v: &Value) -> Result<(), String> {
        let name = w.name();
        let bad = |what: &str| format!("\"overlays\": {name}'s \"{key}\" should be {what}, not {v}");
        let number = |lo: f64, hi: f64| -> Result<f32, String> {
            let n = v.as_f64().ok_or_else(|| bad("a number"))?;
            if !(lo..=hi).contains(&n) {
                return Err(format!("\"overlays\": {name}'s \"{key}\" must be {lo}-{hi} (got {n})"));
            }
            Ok(n as f32)
        };
        let one_of = |names: &[&str]| -> Result<usize, String> {
            v.as_str().and_then(|s| names.iter().position(|n| *n == s)).ok_or_else(|| bad(&names.join(", ")))
        };
        match key {
            "style" => self.style = one_of(w.styles())?,
            "font" => {
                let f = v.as_str().map(str::trim).filter(|f| !f.is_empty()).ok_or_else(|| bad("a font name"))?;
                self.font = f.to_string();
            }
            "size" => self.size = number(0.5, 2.5)?,
            "color" => self.color = v.as_str().and_then(parse_hex).ok_or_else(|| bad("a colour like \"#ffaa00\""))?,
            "background" => {
                self.backdrop = Backdrop::ALL[one_of(&BACKDROPS)?];
            }
            "darkness" => self.backdrop_opacity = number(0.0, 1.0)?,
            "outline" => self.outline = v.as_bool().ok_or_else(|| bad("true or false"))?,
            "opacity" => self.opacity = number(0.1, 1.0)?,
            "units" if w == Which::Speed => self.units = v.as_bool().ok_or_else(|| bad("true or false"))?,
            "against" if w == Which::Gap => {
                self.against = match v.as_str() {
                    Some("leader") => 0,
                    _ => match v.as_u64() {
                        Some(n) if (1..=crate::replay::race::MAX_RUNNERS as u64).contains(&n) => n as usize,
                        _ => {
                            return Err(bad(&format!(
                                "\"leader\" or a runner's place, 1-{}",
                                crate::replay::race::MAX_RUNNERS
                            )))
                        }
                    },
                }
            }
            "places" if w == Which::Tags => {
                let list = v.as_array().filter(|l| l.len() == 3).ok_or_else(|| bad("three colours, 1st to 3rd"))?;
                for (i, c) in list.iter().enumerate() {
                    self.places[i] = c.as_str().and_then(parse_hex).ok_or_else(|| bad("colours like \"#ffaa00\""))?;
                }
            }
            "x" => self.x = number(0.0, 1.0)?,
            "y" => self.y = number(0.0, 1.0)?,
            _ => return Err(format!("\"overlays\": {name} has no \"{key}\" (it has {})", STYLE_KEYS.join(", "))),
        }
        Ok(())
    }

    pub fn to_json(&self, w: Which) -> Value {
        let [r, g, b] = self.color;
        let round = |v: f32| (v as f64 * 10000.0).round() / 10000.0;
        let mut j = json!({
            "style": w.styles()[self.style.min(w.styles().len() - 1)],
            "font": self.font,
            "size": round(self.size),
            "color": format!("#{r:02x}{g:02x}{b:02x}"),
            "background": BACKDROPS[self.backdrop as usize],
            "darkness": round(self.backdrop_opacity),
            "outline": self.outline,
            "opacity": round(self.opacity),
            "x": round(self.x),
            "y": round(self.y),
        });
        if w == Which::Speed {
            j["units"] = json!(self.units);
        }
        if w == Which::Gap {
            j["against"] = if self.against == 0 { json!("leader") } else { json!(self.against) };
        }
        if w == Which::Tags {
            j["places"] = json!(self.places.map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}")));
        }
        j
    }
}

const STYLE_KEYS: [&str; 13] = [
    "style",
    "font",
    "size",
    "color",
    "background",
    "darkness",
    "outline",
    "opacity",
    "units",
    "x",
    "y",
    "against",
    "places",
];

/// "#RRGGBB", "RRGGBB" or "#RGB".
pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let h = s.trim().trim_start_matches('#');
    let h: String = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.to_string() };
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(&h, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

/// The overlays a render draws: those not None.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlays {
    pub speed: Option<Style>,
    pub keys: Option<Style>,
    pub timer: Option<Style>,
    pub gap: Option<Style>,
    pub tags: Option<Style>,
}

impl Overlays {
    pub fn get(&self, w: Which) -> Option<&Style> {
        match w {
            Which::Speed => self.speed.as_ref(),
            Which::Keys => self.keys.as_ref(),
            Which::Timer => self.timer.as_ref(),
            Which::Gap => self.gap.as_ref(),
            Which::Tags => self.tags.as_ref(),
        }
    }

    fn slot(&mut self, w: Which) -> &mut Option<Style> {
        match w {
            Which::Speed => &mut self.speed,
            Which::Keys => &mut self.keys,
            Which::Timer => &mut self.timer,
            Which::Gap => &mut self.gap,
            Which::Tags => &mut self.tags,
        }
    }

    /// Any flat overlay (name tags are drawn in the world, not by the overlay feed).
    pub fn any(&self) -> bool {
        Which::ALL.iter().any(|w| w.flat() && self.get(*w).is_some())
    }

    /// Whether the speed overlay shows the gain (which needs the jumps).
    pub fn shows_gain(&self) -> bool {
        self.speed.as_ref().is_some_and(|s| Which::Speed.styles().get(s.style) == Some(&"gain"))
    }

    /// Whether they can be drawn here (their fonts are installed).
    pub fn check(&self) -> Result<(), String> {
        if self.any() {
            draw::Painter::new(self, 1280, 720, draw::Has::ALL)?;
        }
        if let Some(t) = &self.tags {
            fonts::Font::load(&t.font, true)?;
        }
        Ok(())
    }

    /// From a job file: {"speed": {...}, "timer": true}; each overlay named is
    /// drawn, its missing fields at their defaults; false or absent: not drawn.
    pub fn from_json(v: &Value) -> Result<Overlays, String> {
        let o = v.as_object().ok_or("\"overlays\" should be an object such as {\"speed\": {}, \"timer\": {}}")?;
        let mut out = Overlays::default();
        for (k, x) in o {
            if k.starts_with('_') {
                continue;
            }
            let w = Which::ALL
                .into_iter()
                .find(|w| w.name() == k)
                .ok_or_else(|| format!("\"overlays\": no overlay \"{k}\" (speed, keys, timer, gap, tags)"))?;
            let fields: Map<String, Value> = match x {
                Value::Bool(false) => continue,
                Value::Bool(true) => Map::new(),
                Value::Object(m) => m.clone(),
                _ => return Err(format!("\"overlays\": \"{k}\" should be an object of its settings, or true")),
            };
            let mut st = Style::default_for(w);
            for (key, v) in &fields {
                st.set(w, key, v)?;
            }
            *out.slot(w) = Some(st);
        }
        Ok(out)
    }

    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        for w in Which::ALL {
            if let Some(st) = self.get(w) {
                m.insert(w.name().into(), st.to_json(w));
            }
        }
        Value::Object(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_file_overlays() {
        let o = Overlays::from_json(
            &json!({"speed": {"style": "gain", "color": "#f0a63a", "size": 1.5}, "timer": true, "keys": false}),
        )
        .unwrap();
        let sp = o.speed.as_ref().unwrap();
        assert_eq!((sp.style, sp.color, sp.size, sp.x), (2, [0xf0, 0xa6, 0x3a], 1.5, 0.5));
        assert_eq!(o.timer, Some(Style::default_for(Which::Timer)));
        assert!(o.keys.is_none());
        assert_eq!(Overlays::from_json(&o.to_json()).unwrap(), o);
        assert!(Overlays::from_json(&json!({"speed": {"style": "boxes"}})).unwrap_err().contains("number, bar, gain"));
        assert!(Overlays::from_json(&json!({"sped": {}})).is_err());
        assert!(Overlays::from_json(&json!({"timer": {"size": 9}})).unwrap_err().contains("0.5-2.5"));
        assert!(Overlays::from_json(&json!({"timer": {"colour": "#fff"}})).unwrap_err().contains("no \"colour\""));
        let faded = Overlays::from_json(&json!({"speed": {"units": false, "opacity": 0.5}})).unwrap();
        assert_eq!(Overlays::from_json(&faded.to_json()).unwrap(), faded);
        assert!(Overlays::from_json(&json!({"timer": {"units": false}})).is_err());
        assert!(Overlays::from_json(&json!({"keys": {"opacity": 0}})).unwrap_err().contains("0.1-1"));
        let gap = Overlays::from_json(&json!({"gap": {"against": 2, "style": "plain"}})).unwrap();
        assert_eq!(gap.gap.as_ref().map(|g| (g.against, g.style)), Some((2, 1)));
        assert_eq!(Overlays::from_json(&gap.to_json()).unwrap(), gap);
        assert_eq!(Overlays::from_json(&json!({"gap": true})).unwrap().gap.unwrap().against, 0);
        assert!(Overlays::from_json(&json!({"gap": {"against": 64}})).unwrap_err().contains("leader"));
        assert!(Overlays::from_json(&json!({"timer": {"against": 2}})).is_err());
        let tags =
            Overlays::from_json(&json!({"tags": {"style": "place", "places": ["#ff0000", "#00ff00", "#0000ff"]}}))
                .unwrap();
        let t = tags.tags.as_ref().unwrap();
        assert_eq!((t.style, t.places[1]), (2, [0, 255, 0]));
        assert_eq!(Overlays::from_json(&tags.to_json()).unwrap(), tags);
        assert_eq!(Overlays::from_json(&json!({"tags": true})).unwrap().tags.unwrap().places, PLACES);
        assert!(Overlays::from_json(&json!({"tags": {"places": ["#fff"]}})).unwrap_err().contains("three"));
        assert!(Overlays::from_json(&json!({"timer": {"places": []}})).is_err());
    }
}

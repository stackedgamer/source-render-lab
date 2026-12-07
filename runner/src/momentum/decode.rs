// One frame of a Momentum replay (.mtv): the entities it creates, changes and removes, and what it says about the player and the timer.
//
// The layout was read from the game's own reader (engine.so, CMomentumTV),
// the property sizes from server.so's SendProps and the replays themselves:
// docs/momentum-mtv.md.

use super::props::{Number, Width};
use super::stream::{count, ubv, Class, Stream};
use crate::demo::bits::Bits;
use std::collections::HashMap;

const PLAYER: u64 = 0;
const TIMER: &str = "CMomentumTimerInstance";

/// What one frame says about the player and the timer.
#[derive(Default)]
pub struct Frame {
    pub origin_xy: Option<u64>,
    pub origin_z: Option<u64>,
    pub buttons: Option<u64>,
    pub timer_state: Option<u64>,
    /// The player's m_vecVelocity[0] and [1].
    pub velocity: [Option<u64>; 2],
}

/// One tick's frame (byte-aligned). `entities`: entity -> class id, kept
/// up to date with the entities the frame creates and removes.
pub fn frame(s: &Stream, b: &mut Bits, entities: &mut HashMap<u64, u64>) -> Result<Frame, String> {
    let past = |b: &Bits| if b.pos > b.end { Err("past the end".to_string()) } else { Ok(()) };
    let mut f = Frame::default();
    b.bit(); // read and ignored by the game
    if b.bit() {
        for _ in 0..count(b)? {
            let (template, entity, _serial) = (b.varint32(), b.varint32(), b.varint32());
            entities.insert(entity, s.class_of(template)?);
        }
    }
    let changed: Vec<u64> = (0..count(b)?).map(|_| ubv(b)).collect();
    for e in changed {
        let id = *entities.get(&e).ok_or(format!("entity {e}, never created"))?;
        let class = s.classes.get(&id).ok_or(format!("class {id}"))?;
        entity(s, class, e, b, &mut f)?;
        past(b)?;
    }
    if b.bit() {
        for _ in 0..count(b)? {
            entities.remove(&ubv(b));
        }
    }
    // Temp entities, sounds (one message each), then two lists of messages:
    // each a type, a length and that many bytes.
    for k in 0..4 {
        if b.bit() {
            let n = if k < 2 { 1 } else { count(b)? };
            for _ in 0..n {
                b.varint32();
                let len = b.varint32();
                if len > 100_000 {
                    return Err(format!("a message of {len} bytes"));
                }
                b.pos += 8 * len as usize;
            }
        }
    }
    past(b)?;
    b.pos = b.pos.div_ceil(8) * 8;
    Ok(f)
}

/// One entity's data (`e`, of `class`): property indices (an element's
/// number follows its property's), then the values in that order.
fn entity(s: &Stream, class: &Class, e: u64, b: &mut Bits, f: &mut Frame) -> Result<(), String> {
    let mut fields = vec![];
    for (i, w, element) in field_list(s, class, b)? {
        let name = &class.props[i];
        fields.push((name.as_str(), w.ok_or(format!("{} {name}: size unknown", class.name))?, element));
    }
    for (name, w, element) in fields {
        let Some(v) = value(w, element, b) else { continue };
        match (e, name) {
            (PLAYER, "m_vecOrigin") => f.origin_xy = Some(v),
            (PLAYER, "m_vecOrigin[2]") => f.origin_z = Some(v),
            (PLAYER, "m_nPhysicalButtons") => f.buttons = Some(v),
            (PLAYER, "m_vecVelocity[0]") => f.velocity[0] = Some(v),
            (PLAYER, "m_vecVelocity[1]") => f.velocity[1] = Some(v),
            (_, "m_state") if class.name == TIMER => f.timer_state = Some(v),
            _ => {}
        }
    }
    Ok(())
}

/// An entity's property list: index, size, element number. An element's
/// number follows its property's index, so a property of unknown size is
/// taken as written whole.
type Field = (usize, Option<Width>, Option<u64>);

fn field_list(s: &Stream, class: &Class, b: &mut Bits) -> Result<Vec<Field>, String> {
    let mut out = vec![];
    for _ in 0..count(b)? {
        let i = b.bits(s.prop_bits) as usize;
        let w = *class.sizes.get(i).ok_or(format!("{} property {i}", class.name))?;
        let element = match w {
            Some(Width::Elements { number: Number::UBitVar, .. }) => Some(ubv(b)),
            Some(Width::Elements { number: Number::Bits(n), .. }) => Some(b.bits(n as u32)),
            _ => None,
        };
        out.push((i, w, element));
    }
    Ok(out)
}

/// Reads one value; `None` for values wider than 64 bits (skipped) and coordinates.
fn value(w: Width, element: Option<u64>, b: &mut Bits) -> Option<u64> {
    let bits = match (w, element) {
        (Width::Bits(n), _) => n as usize,
        (Width::Text, _) => 8 * b.bits(9) as usize,
        (Width::Coords, _) => {
            for _ in 0..3 {
                coord(b);
            }
            return None;
        }
        (Width::Elements { length, .. }, Some(0)) if length > 0 => length as usize,
        (Width::Elements { item, .. }, _) => item as usize,
    };
    if bits > 64 {
        b.pos += bits;
        return None;
    }
    Some(b.bits(bits as u32))
}

/// Sizes the table (`props.rs`) lacks, taken from the replay's templates:
/// each template stores its data's length, so in one whose only unknown
/// property occurs once, that property's size is what the rest leaves over.
/// Kept when every such template agrees. A new property in a map (an entity
/// the table hasn't met) then reads instead of costing ticks.
pub fn learn_sizes(s: &mut Stream) {
    loop {
        let mut found: HashMap<(u64, usize), Option<usize>> = HashMap::new();
        for t in s.templates.values() {
            let class = &s.classes[&t.class];
            let mut b = Bits::new(&s.data);
            b.pos = t.data.start;
            let Ok(fields) = field_list(s, class, &mut b) else { continue };
            let unknown: Vec<usize> = fields.iter().filter(|f| f.1.is_none()).map(|f| f.0).collect();
            let [i] = unknown[..] else { continue };
            // A text's length or a coordinate's flags after it would be read from the wrong place.
            let after = fields.iter().skip_while(|f| f.0 != i).skip(1);
            if after.clone().any(|f| matches!(f.1, Some(Width::Text | Width::Coords))) {
                continue;
            }
            for (_, w, element) in &fields {
                if let Some(w) = w {
                    value(*w, *element, &mut b);
                }
            }
            let left = t.data.end.checked_sub(b.pos).filter(|n| (1..=96).contains(n));
            let entry = found.entry((t.class, i)).or_insert(left);
            if *entry != left {
                *entry = None;
            }
        }
        let mut learned = false;
        for ((class, i), n) in found {
            if let Some(n) = n {
                s.classes.get_mut(&class).unwrap().sizes[i] = Some(Width::Bits(n as u8));
                learned = true;
            }
        }
        if !learned {
            return;
        }
    }
}

/// Skips one bit coordinate (`Width::Coords`).
fn coord(b: &mut Bits) {
    let (whole, fraction) = (b.bit(), b.bit());
    if whole || fraction {
        b.pos += 1 + if whole { 16 } else { 0 } + if fraction { 5 } else { 0 };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::momentum::stream::open;

    #[test]
    fn ubitvar_widths() {
        // Low 6 bits 0b01_0011 (3, four more bits follow), then 0b0101 (5).
        let d = [0b0101_0011u8, 0b0000_0001];
        let mut b = Bits::new(&d);
        assert_eq!(ubv(&mut b), 3 | (0b0101 << 4));
        assert_eq!(b.pos, 10);
    }

    /// Each size the templates hold, hidden from the table one at a time, is
    /// learned back from them as it is.
    #[test]
    fn learns_sizes_from_templates() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../data/momentum");
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let (mut tried, mut learned) = (0, 0);
        for e in entries.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "mtv")) {
            let mut s = open(&std::fs::read(e.path()).unwrap()).unwrap();
            let in_templates: std::collections::BTreeSet<(u64, usize)> = s
                .templates
                .values()
                .flat_map(|t| {
                    let mut b = Bits::new(&s.data);
                    b.pos = t.data.start;
                    field_list(&s, &s.classes[&t.class], &mut b).unwrap().into_iter().map(|f| (t.class, f.0))
                })
                .collect();
            for (class, i) in in_templates {
                let real = s.classes[&class].sizes[i];
                if !matches!(real, Some(Width::Bits(_))) {
                    continue;
                }
                s.classes.get_mut(&class).unwrap().sizes[i] = None;
                learn_sizes(&mut s);
                let got = s.classes[&class].sizes[i];
                assert!(
                    got.is_none() || got == real,
                    "{:?} {}: {got:?}, not {real:?}",
                    e.path(),
                    s.classes[&class].props[i]
                );
                tried += 1;
                learned += got.is_some() as usize;
                s.classes.get_mut(&class).unwrap().sizes[i] = real;
            }
        }
        eprintln!("learned {learned} of {tried}");
        assert!(tried == 0 || learned * 2 > tried, "learned only {learned} of {tried}");
    }

    /// Every template's data, the player's full data included, read with
    /// these sizes ends exactly at its stored bit length.
    #[test]
    fn every_template_fills_its_length() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../data/momentum");
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "mtv")) {
            let s = open(&std::fs::read(e.path()).unwrap()).unwrap();
            for (number, t) in &s.templates {
                let class = &s.classes[&t.class];
                let mut b = Bits::new(&s.data);
                b.pos = t.data.start;
                entity(&s, class, 1, &mut b, &mut Frame::default()).unwrap();
                assert_eq!(b.pos, t.data.end, "{:?} template {number} ({})", e.path(), class.name);
            }
        }
    }
}

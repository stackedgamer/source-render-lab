// The demo's data tables (send tables, server classes) and the networked values they describe.

use crate::demo::bits::{log2, Bits};
use std::collections::{HashMap, HashSet};

const DPT_INT: u64 = 0;
const DPT_FLOAT: u64 = 1;
const DPT_VECTOR: u64 = 2;
const DPT_VECTORXY: u64 = 3;
const DPT_STRING: u64 = 4;
const DPT_ARRAY: u64 = 5;
const DPT_DATATABLE: u64 = 6;
const SPROP_UNSIGNED: u64 = 1 << 0;
const SPROP_COORD: u64 = 1 << 1;
const SPROP_NOSCALE: u64 = 1 << 2;
const SPROP_NORMAL: u64 = 1 << 5;
/// On ints (SDK 2013) the same bit means a varint.
const SPROP_VARINT: u64 = SPROP_NORMAL;
const SPROP_EXCLUDE: u64 = 1 << 6;
const SPROP_INSIDEARRAY: u64 = 1 << 8;
const SPROP_CHANGES_OFTEN: u64 = 1 << 10;
const SPROP_COLLAPSIBLE: u64 = 1 << 12;
const SPROP_COORD_MP: u64 = 1 << 13;
const SPROP_COORD_MP_LOWPRECISION: u64 = 1 << 14;
const SPROP_COORD_MP_INTEGRAL: u64 = 1 << 15;

#[derive(Clone, Debug)]
pub struct Prop {
    kind: u64,
    pub name: String,
    flags: u64,
    /// A data table's (or an excluded prop's) table name.
    dt: String,
    nelem: u64,
    low: f32,
    high: f32,
    nbits: u32,
    /// An array's element template: the prop just before it.
    elem: Option<Box<Prop>>,
}

/// A networked value.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Int(i64),
    Float(f64),
    Vec3([f64; 3]),
    Vec2([f64; 2]),
    Str(Vec<u8>),
    Array(Vec<Val>),
}

impl Val {
    pub fn int(&self) -> i64 {
        match self {
            Val::Int(i) => *i,
            Val::Float(f) => *f as i64,
            _ => 0,
        }
    }

    pub fn float(&self) -> f64 {
        match self {
            Val::Int(i) => *i as f64,
            Val::Float(f) => *f,
            _ => 0.0,
        }
    }
}

pub struct Tables {
    pub tables: HashMap<String, Vec<Prop>>,
    /// (class id, class name, data table name)
    pub classes: Vec<(u64, String, String)>,
}

/// The demo's datatables command: send tables, then server classes.
pub fn parse_datatables(data: &[u8]) -> Tables {
    let mut r = Bits::new(data);
    let mut tables = HashMap::new();
    while r.bit() {
        r.bit(); // needs decoder
        let name = r.string();
        let n = r.bits(10);
        let mut props: Vec<Prop> = Vec::with_capacity(n as usize);
        for _ in 0..n {
            let kind = r.bits(5);
            let pname = r.string();
            let flags = r.bits(16);
            let mut p = Prop {
                kind,
                name: pname,
                flags,
                dt: String::new(),
                nelem: 0,
                low: 0.0,
                high: 0.0,
                nbits: 0,
                elem: None,
            };
            if kind == DPT_DATATABLE || flags & SPROP_EXCLUDE != 0 {
                p.dt = r.string();
            } else if kind == DPT_ARRAY {
                p.nelem = r.bits(10);
            } else {
                p.low = r.float();
                p.high = r.float();
                p.nbits = r.bits(7) as u32;
            }
            props.push(p);
        }
        for i in 1..props.len() {
            if props[i].kind == DPT_ARRAY {
                props[i].elem = Some(Box::new(props[i - 1].clone()));
            }
        }
        tables.insert(name, props);
    }
    let mut classes = vec![];
    for _ in 0..r.bits(16) {
        let cid = r.bits(16);
        let cname = r.string();
        let dtname = r.string();
        classes.push((cid, cname, dtname));
    }
    Tables { tables, classes }
}

/// A flat prop: its full name and how it's read.
#[derive(Clone, Debug)]
pub struct Flat {
    pub full: String,
    prop: Prop,
}

impl Tables {
    /// A server class's flat prop list, in the order the wire uses (OB rules).
    pub fn flatten(&self, dtname: &str) -> Vec<Flat> {
        let mut excludes = HashSet::new();
        self.gather(dtname, &mut excludes);
        let mut out = vec![];
        self.build(dtname, "", &excludes, &mut out);
        // Props that change often go first (swapped forward, as SendTable_SortByPriority does).
        let mut start = 0;
        for i in 0..out.len() {
            if out[i].prop.flags & SPROP_CHANGES_OFTEN != 0 {
                out.swap(i, start);
                start += 1;
            }
        }
        out
    }

    fn gather(&self, name: &str, ex: &mut HashSet<(String, String)>) {
        for p in self.tables.get(name).map(|v| v.as_slice()).unwrap_or(&[]) {
            if p.flags & SPROP_EXCLUDE != 0 {
                ex.insert((p.dt.clone(), p.name.clone()));
            } else if p.kind == DPT_DATATABLE {
                self.gather(&p.dt, ex);
            }
        }
    }

    fn iterate(
        &self,
        name: &str,
        prefix: &str,
        ex: &HashSet<(String, String)>,
        nondt: &mut Vec<Flat>,
        out: &mut Vec<Flat>,
    ) {
        for p in self.tables.get(name).map(|v| v.as_slice()).unwrap_or(&[]) {
            if p.flags & (SPROP_EXCLUDE | SPROP_INSIDEARRAY) != 0 || ex.contains(&(name.to_string(), p.name.clone())) {
                continue;
            }
            if p.kind == DPT_DATATABLE {
                if p.flags & SPROP_COLLAPSIBLE != 0 {
                    self.iterate(&p.dt, prefix, ex, nondt, out);
                } else {
                    self.build(&p.dt, &format!("{prefix}{}.", p.name), ex, out);
                }
            } else {
                nondt.push(Flat { full: format!("{prefix}{}", p.name), prop: p.clone() });
            }
        }
    }

    fn build(&self, name: &str, prefix: &str, ex: &HashSet<(String, String)>, out: &mut Vec<Flat>) {
        let mut nondt = vec![];
        self.iterate(name, prefix, ex, &mut nondt, out);
        out.extend(nondt);
    }
}

fn float_of(p: &Prop, r: &mut Bits) -> f64 {
    let f = p.flags;
    if f & SPROP_COORD != 0 {
        r.coord()
    } else if f & SPROP_COORD_MP != 0 {
        r.coord_mp(false, false)
    } else if f & SPROP_COORD_MP_LOWPRECISION != 0 {
        r.coord_mp(false, true)
    } else if f & SPROP_COORD_MP_INTEGRAL != 0 {
        r.coord_mp(true, false)
    } else if f & SPROP_NOSCALE != 0 {
        r.float() as f64
    } else if f & SPROP_NORMAL != 0 {
        r.normal()
    } else {
        let n = p.nbits;
        let (lo, hi) = (p.low as f64, p.high as f64);
        let scale = if n > 0 { (hi - lo) / ((1u64 << n) - 1) as f64 } else { 0.0 };
        lo + r.bits(n) as f64 * scale
    }
}

fn decode(p: &Prop, r: &mut Bits) -> Result<Val, String> {
    Ok(match p.kind {
        DPT_INT => {
            if p.flags & SPROP_VARINT != 0 {
                let v = r.varint32();
                if p.flags & SPROP_UNSIGNED != 0 {
                    Val::Int(v as i64)
                } else {
                    Val::Int(((v >> 1) as i64) ^ -((v & 1) as i64))
                }
            } else if p.flags & SPROP_UNSIGNED != 0 {
                Val::Int(r.bits(p.nbits) as i64)
            } else {
                Val::Int(r.sbits(p.nbits))
            }
        }
        DPT_FLOAT => Val::Float(float_of(p, r)),
        DPT_VECTOR => {
            if p.flags & SPROP_NORMAL != 0 {
                let x = float_of(p, r);
                let y = float_of(p, r);
                let s = r.bit();
                let z = (1.0 - x * x - y * y).max(0.0).sqrt();
                Val::Vec3([x, y, if s { -z } else { z }])
            } else {
                let x = float_of(p, r);
                let y = float_of(p, r);
                let z = float_of(p, r);
                Val::Vec3([x, y, z])
            }
        }
        DPT_VECTORXY => {
            let x = float_of(p, r);
            let y = float_of(p, r);
            Val::Vec2([x, y])
        }
        DPT_STRING => {
            let n = r.bits(9) as usize;
            Val::Str(r.bytes(n))
        }
        DPT_ARRAY => {
            let elem = p.elem.as_deref().ok_or_else(|| format!("array {} has no element type", p.name))?;
            let n = r.bits(log2(p.nelem) + 1);
            Val::Array((0..n).map(|_| decode(elem, r)).collect::<Result<_, _>>()?)
        }
        t => return Err(format!("can't decode prop type {t} ({})", p.name)),
    })
}

/// One entity's changed props (OB field index encoding) into state.
pub fn read_props(r: &mut Bits, flat: &[Flat], state: &mut [Option<Val>]) -> Result<(), String> {
    let mut i: i64 = -1;
    while r.bit() {
        i += 1 + r.ubitvar() as i64;
        let k = i as usize;
        let f = flat.get(k).ok_or_else(|| format!("prop index {k} past the class's {} props", flat.len()))?;
        state[k] = Some(decode(&f.prop, r)?);
    }
    Ok(())
}

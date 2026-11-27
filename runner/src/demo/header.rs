// A Source demo's header and its command stream (HL2DEMO, demo protocol 3; 4 for Strata), read without the game.

use std::collections::BTreeMap;

#[derive(Clone, Debug)]
pub struct Header {
    pub demo_protocol: i32,
    pub network_protocol: i32,
    pub server: String,
    /// Who recorded it ("SourceTV Demo" for SourceTV).
    pub client: String,
    pub map: String,
    pub game: String,
    pub seconds: f32,
    pub ticks: i32,
    pub frames: i32,
    pub signon_length: i32,
    /// ticks / seconds, rounded to 3 places.
    pub tickrate: f64,
}

/// A recorded view: origin and angles.
pub type View = ([f32; 3], [f32; 3]);

pub const HEADER_SIZE: usize = 1072;

fn i32_at(b: &[u8], o: usize) -> Option<i32> {
    b.get(o..o + 4).map(|x| i32::from_le_bytes(x.try_into().unwrap()))
}

fn f32_at(b: &[u8], o: usize) -> Option<f32> {
    b.get(o..o + 4).map(|x| f32::from_le_bytes(x.try_into().unwrap()))
}

pub fn read_header(b: &[u8]) -> Result<Header, String> {
    if !b.starts_with(b"HL2DEMO\0") || b.len() < HEADER_SIZE {
        return Err("not an HL2 demo".into());
    }
    let s = |o: usize| {
        let f = &b[o..o + 260];
        String::from_utf8_lossy(&f[..f.iter().position(|&c| c == 0).unwrap_or(260)]).into_owned()
    };
    let mut seconds = f32_at(b, 1056).unwrap();
    let mut ticks = i32_at(b, 1060).unwrap();
    let demo_protocol = i32_at(b, 8).unwrap();
    if ticks <= 0 || seconds <= 0.0 {
        // Left unfinished (the game crashed before stop; Momentum's said
        // -5389 ticks): the length from the last packet, at the rate the
        // header's own two numbers give, else 100 tick.
        let rate = if ticks != 0 && seconds != 0.0 { ticks as f32 / seconds } else { 100.0 };
        let last = commands(b, demo_protocol)?.iter().filter(|c| c.cmd == PACKET).map(|c| c.tick).max().unwrap_or(0);
        ticks = last;
        seconds = last as f32 / if rate > 0.0 { rate } else { 100.0 };
    }
    Ok(Header {
        demo_protocol,
        network_protocol: i32_at(b, 12).unwrap(),
        server: s(16),
        client: s(276),
        map: s(536),
        game: s(796),
        seconds,
        ticks,
        frames: i32_at(b, 1064).unwrap(),
        signon_length: i32_at(b, 1068).unwrap(),
        tickrate: if seconds != 0.0 {
            (ticks as f64 / seconds as f64 * 1000.0).round_ties_even() / 1000.0
        } else {
            0.0
        },
    })
}

pub const SIGNON: u8 = 1;
pub const PACKET: u8 = 2;
pub const SYNCTICK: u8 = 3;
pub const CONSOLECMD: u8 = 4;
pub const USERCMD: u8 = 5;
pub const DATATABLES: u8 = 6;
pub const STOP: u8 = 7;
/// stringtables in protocol 3 (customdata in 4).
pub const STRINGTABLES: u8 = 8;

/// One demo command.
pub struct Cmd<'a> {
    pub cmd: u8,
    pub tick: i32,
    /// Signon/packet: democmdinfo_t's first view (origin, angles).
    pub view: Option<View>,
    /// The command's payload: a packet's network data, a console command's
    /// text (with its trailing zeros), a data or string table dump.
    pub data: &'a [u8],
    /// The payload's byte offset in the file.
    pub at: usize,
}

/// The demo's commands in order, up to and including stop.
pub fn commands(b: &[u8], demo_protocol: i32) -> Result<Vec<Cmd<'_>>, String> {
    let mut out = vec![];
    let mut o = HEADER_SIZE;
    let n = b.len();
    let short = |o: usize| format!("the demo ends inside a command at byte {o}");
    while o + 5 <= n {
        let cmd = b[o];
        let tick = i32_at(b, o + 1).unwrap();
        let start = o;
        o += 5;
        if demo_protocol >= 4 {
            o += 1; // player slot (later engines)
        }
        let size_at = |at: usize| -> Result<usize, String> {
            let s = i32_at(b, at).ok_or_else(|| short(start))?;
            usize::try_from(s).map_err(|_| short(start))
        };
        let payload = |at: usize, len: usize| b.get(at..at + len).ok_or_else(|| short(start));
        let mut view = None;
        let (data, at): (&[u8], usize);
        match cmd {
            SIGNON | PACKET => {
                let f = |k: usize| f32_at(b, o + 4 + 4 * k).unwrap_or(0.0);
                view = Some(([f(0), f(1), f(2)], [f(3), f(4), f(5)]));
                // democmdinfo_t (76 bytes) per split-screen slot: protocol 4
                // (Strata, as CS:GO) keeps two; then two sequence numbers.
                let info = if demo_protocol >= 4 { 2 * 76 } else { 76 };
                let size = size_at(o + info + 8)?;
                (data, at) = (payload(o + info + 12, size)?, o + info + 12);
                o += info + 12 + size;
            }
            SYNCTICK => (data, at) = (&[], o),
            CONSOLECMD | DATATABLES => {
                let size = size_at(o)?;
                (data, at) = (payload(o + 4, size)?, o + 4);
                o += 4 + size;
            }
            STRINGTABLES if demo_protocol < 4 => {
                let size = size_at(o)?;
                (data, at) = (payload(o + 4, size)?, o + 4);
                o += 4 + size;
            }
            USERCMD | STRINGTABLES => {
                // usercmd: outgoing sequence; customdata (protocol 4): its type.
                let size = size_at(o + 4)?;
                (data, at) = (payload(o + 8, size)?, o + 8);
                o += 8 + size;
            }
            9 => {
                let size = size_at(o)?;
                (data, at) = (payload(o + 4, size)?, o + 4);
                o += 4 + size;
            }
            STOP => {
                out.push(Cmd { cmd, tick, view: None, data: &[], at: o });
                return Ok(out);
            }
            _ => return Err(format!("unknown demo command {cmd} at byte {start}")),
        }
        out.push(Cmd { cmd, tick, view, data, at });
    }
    Ok(out)
}

/// The recorded camera: tick -> (origin, angles); the last packet of a tick wins.
pub fn views(b: &[u8], h: &Header) -> Result<BTreeMap<i32, View>, String> {
    Ok(commands(b, h.demo_protocol)?
        .into_iter()
        .filter(|c| c.cmd == PACKET)
        .filter_map(|c| Some((c.tick, c.view?)))
        .collect())
}

/// The console commands the recorder typed or bound keys sent, which
/// playback runs again: (tick, text, byte offset of the text).
pub fn console_commands(b: &[u8], h: &Header) -> Result<Vec<(i32, String, usize)>, String> {
    Ok(commands(b, h.demo_protocol)?
        .into_iter()
        .filter(|c| c.cmd == CONSOLECMD)
        .map(|c| {
            let text = &c.data[..c.data.iter().position(|&x| x == 0).unwrap_or(c.data.len())];
            (c.tick, String::from_utf8_lossy(text).into_owned(), c.at)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file of one packet (view origin x = 7, 3 data bytes) and stop, with
    /// `slots` democmdinfo_t blocks.
    fn demo(protocol: i32, slots: usize) -> Vec<u8> {
        let mut b = vec![0u8; HEADER_SIZE];
        b[..8].copy_from_slice(b"HL2DEMO\0");
        b[8..12].copy_from_slice(&protocol.to_le_bytes());
        b.push(PACKET);
        b.extend(5i32.to_le_bytes());
        if protocol >= 4 {
            b.push(0);
        }
        let mut info = vec![0u8; 76 * slots + 8];
        info[4..8].copy_from_slice(&7f32.to_le_bytes());
        b.extend(info);
        b.extend(3i32.to_le_bytes());
        b.extend([1, 2, 3]);
        b.extend([STOP, 6, 0, 0, 0]);
        if protocol >= 4 {
            b.push(0);
        }
        b
    }

    #[test]
    fn unfinished_header_takes_the_last_packet() {
        let mut b = demo(4, 2);
        // As a crashed Momentum recording left it: -5389 ticks in -80.8 s.
        b[1056..1060].copy_from_slice(&(-80.835f32).to_le_bytes());
        b[1060..1064].copy_from_slice(&(-5389i32).to_le_bytes());
        let h = read_header(&b).unwrap();
        assert_eq!(h.ticks, 5);
        assert!((h.tickrate - 66.667).abs() < 0.01, "{}", h.tickrate);
    }

    #[test]
    fn packets_in_both_layouts() {
        // Protocol 3 (CS:S, TF2): one view; 4 (Strata, as CS:GO): two split-screen slots.
        for (protocol, slots) in [(3, 1), (4, 2)] {
            let b = demo(protocol, slots);
            let c = commands(&b, protocol).unwrap();
            assert_eq!(c.len(), 2, "protocol {protocol}");
            assert_eq!((c[0].cmd, c[0].tick, c[0].data), (PACKET, 5, &[1u8, 2, 3][..]));
            assert_eq!(c[0].view.unwrap().0[0], 7.0);
            assert_eq!(c[1].cmd, STOP);
        }
    }
}

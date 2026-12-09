// Older shavit replays (and btimes' and KSF's) brought to format 12, which everything here reads: in memory when the file names its map, else a copy beside it with the map given once.

use crate::overlay::data::DUCK;
use crate::overlay::jumps::from_arcs;
use crate::replay::file::REPLAY_MAGIC;
use crate::replay::formats::{parse, Cells, Format, Old};
use crate::replay::write::{replay_bytes, Header, CONVERTED_TRACK, FL_CLIENT, FL_DUCKING, FL_ONGROUND, MOVETYPE_WALK};
use std::borrow::Cow;
use std::fmt;
use std::path::{Path, PathBuf};

/// Tick rates servers run, as Source keeps them (1 / the tick's length).
pub(crate) const RATES: [f32; 8] = [100.0, 66.666_67, 128.0, 85.333_336, 102.4, 64.0, 33.333_332, 120.0];
/// How near a measured rate has to be to one of those to be it.
const NEAR: f64 = 0.015;
/// sv_gravity on bhop servers.
const GRAVITY: f64 = 800.0;
/// Fewest run ticks a time is trusted to give the rate over (2 s at 100 tick).
const TIMED_TICKS: u32 = 200;

#[derive(Debug, PartialEq)]
pub enum UpgradeError {
    /// It doesn't name its map (formats before 3, btimes, KSF): the person gives it, and a copy is made.
    NoMap(Format),
    Bad(String),
}

impl fmt::Display for UpgradeError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            UpgradeError::NoMap(format) => {
                write!(
                    f,
                    "it's {}, which doesn't say which map it's on: type the map to make a copy",
                    format.describe()
                )
            }
            UpgradeError::Bad(e) => f.write_str(e),
        }
    }
}

/// A replay brought to format 12.
pub struct Upgraded {
    pub bytes: Vec<u8>,
    /// What it was and what was worked out, for people.
    pub what: String,
}

/// A replay's bytes in format 12: as they are if they already are, else
/// upgraded (keeping its track; `what` says from what).
pub fn current(b: &[u8]) -> Result<(Cow<'_, [u8]>, Option<String>), UpgradeError> {
    if b.starts_with(REPLAY_MAGIC) {
        return Ok((Cow::Borrowed(b), None));
    }
    let u = upgrade(b, None)?;
    Ok((Cow::Owned(u.bytes), Some(u.what)))
}

/// `map`: given for a file that doesn't name its own; the result is then
/// marked as made here (track 255, as a demo made into a replay), so it can't
/// pass as a record.
pub fn upgrade(b: &[u8], map: Option<&str>) -> Result<Upgraded, UpgradeError> {
    let mut old = parse(b).map_err(UpgradeError::Bad)?;
    let (map, track) = match (old.map.take(), map) {
        (Some(m), _) => (m, old.track),
        (None, Some(m)) => (m.to_string(), CONVERTED_TRACK),
        (None, None) => return Err(UpgradeError::NoMap(old.format)),
    };
    let (tickrate, how) = tickrate(&old).map_err(UpgradeError::Bad)?;
    let mut what = old.format.describe();
    if let Some(how) = how {
        what += &format!("; {tickrate} tick, worked out {how}");
    }
    if !old.format.has_flags() {
        ground(&mut old.frames, tickrate);
        what += "; landings worked out from its path";
    }
    let header = Header {
        map: &map,
        style: old.style,
        track,
        pre: old.pre,
        run: old.run,
        time: old.time.unwrap_or(old.run as f32 / tickrate),
        account: old.account,
        post: old.post,
        tickrate,
        zone_offsets: old.zone_offsets,
        written: old.written,
    };
    Ok(Upgraded { bytes: replay_bytes(&header, &old.frames), what })
}

/// The file's own rate, or one worked out (and how): from its run time and
/// ticks where it has a time, else from how fast the player falls (800
/// gravity). A low-gravity style's fall would mislead, so the time comes first.
fn tickrate(old: &Old) -> Result<(f32, Option<&'static str>), String> {
    if let Some(r) = old.tickrate.filter(|r| r.is_finite() && *r >= 1.0) {
        return Ok((r, old.tickrate_from));
    }
    let timed = old.time.filter(|_| old.run >= TIMED_TICKS).map(|t| old.run as f64 / t as f64);
    let fall = by_gravity(&old.frames);
    let known = |r: Option<f64>| r.and_then(known_rate);
    match (known(timed), known(fall), timed, fall) {
        (Some(r), ..) => Ok((r, Some("from its run time"))),
        (None, Some(r), ..) => Ok((r, Some("from how fast the player falls"))),
        (None, None, Some(r), _) => {
            Ok(((r * 100.0).round() as f32 / 100.0, Some("from its run time (an unusual rate)")))
        }
        (None, None, None, Some(r)) => {
            Ok(((r * 100.0).round() as f32 / 100.0, Some("from how fast the player falls (an unusual rate)")))
        }
        _ => Err("its tickrate can't be worked out: too short a run, and no fall to measure".into()),
    }
}

/// The server rate a measured one is, if it's near one.
fn known_rate(r: f64) -> Option<f32> {
    RATES.into_iter().find(|&k| (r / k as f64 - 1.0).abs() < NEAR)
}

/// The rate from the fall: in the air the height changes by gravity x tick²
/// less each tick. The median over the ticks that look like a fall (jumps,
/// landings and crouches in the air are far off it).
fn by_gravity(frames: &[Cells]) -> Option<f64> {
    let z: Vec<f64> = frames.iter().map(|f| f32::from_bits(f[2]) as f64).collect();
    // Rates from 20 to 300 tick.
    let fall = -GRAVITY / 20.0f64.powi(2)..=-GRAVITY / 300.0f64.powi(2);
    let mut d2: Vec<f64> = z.windows(3).map(|w| w[2] - 2.0 * w[1] + w[0]).filter(|d| fall.contains(d)).collect();
    if d2.len() < 50 {
        return None;
    }
    d2.sort_by(f64::total_cmp);
    Some((GRAVITY / -d2[d2.len() / 2]).sqrt())
}

/// Ground flags for a format without them (srl_replay plays footsteps and
/// the jump from them): three ticks or more at one height (standing, running
/// on level ground), and the tick before each bhop the path shows
/// (`from_arcs`). Ducking as the duck key; move type walking.
fn ground(frames: &mut [Cells], tickrate: f32) {
    let pos: Vec<[f64; 3]> = frames.iter().map(|f| [0, 1, 2].map(|k| f32::from_bits(f[k]) as f64)).collect();
    let n = pos.len();
    // Whether the height is unchanged from the tick before. At the top of a
    // jump two such steps in a row can't happen: they differ by gravity x tick².
    let level: Vec<bool> = (0..n).map(|t| t > 0 && (pos[t][2] - pos[t - 1][2]).abs() < 0.01).collect();
    let mut on = vec![false; n];
    for t in 1..n.saturating_sub(1) {
        if level[t] && level[t + 1] {
            on[t - 1..=t + 1].fill(true);
        }
    }
    let ducking: Vec<bool> = frames.iter().map(|f| f[5] & DUCK != 0).collect();
    for (t, &jump) in from_arcs(&pos, &ducking, tickrate as f64).iter().enumerate().skip(1) {
        on[t - 1] |= jump;
    }
    for (f, &g) in frames.iter_mut().zip(&on) {
        let duck = if f[5] & DUCK != 0 { FL_DUCKING } else { 0 };
        f[6] = FL_CLIENT | duck | if g { FL_ONGROUND } else { 0 };
        f[7] = MOVETYPE_WALK;
    }
}

/// Whether a map name can name a file in maps/.
pub fn valid_map(map: &str) -> bool {
    !map.is_empty() && map.len() <= 64 && map.chars().all(|c| c.is_ascii_alphanumeric() || "_-.+()[]".contains(c))
}

/// Where the copy of a replay that doesn't name its map goes: beside it,
/// `<name>.<map>.replay`; in `elsewhere` if it's inside a game's install.
pub fn copy_path(old: &Path, map: &str, elsewhere: &Path) -> PathBuf {
    let stem = old.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let name = format!("{stem}.{map}.replay");
    match crate::demo::to_replay::in_a_game_install(old) {
        true => elsewhere.join(name),
        false => old.with_file_name(name),
    }
}

/// Writes the format 12 copy of a replay that doesn't name its map, and
/// beside it where it was made from (`<copy>.json`, as for a demo made into a
/// replay). Returns what it was and what was worked out.
pub fn save_copy(old: &Path, map: &str, out: &Path) -> Result<String, String> {
    if !valid_map(map) {
        return Err(format!("{map:?} isn't a map name"));
    }
    let b = std::fs::read(old).map_err(|e| format!("{}: {e}", old.display()))?;
    if b.starts_with(REPLAY_MAGIC) {
        return Err("it's already format 12".into());
    }
    if let Ok(o) = parse(&b) {
        if let Some(own) = o.map {
            return Err(format!("it names its own map ({own}) and opens as it is"));
        }
    }
    let u = upgrade(&b, Some(map)).map_err(|e| e.to_string())?;
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(out, &u.bytes).map_err(|e| format!("{}: {e}", out.display()))?;
    let info = crate::demo::to_replay::player_file(out);
    let text = serde_json::json!({ "made_from": old.file_name().map(|n| n.to_string_lossy()) });
    std::fs::write(&info, text.to_string()).map_err(|e| format!("{}: {e}", info.display()))?;
    Ok(u.what)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replay::file::read_replay;

    /// `hops` bhops at `rate` tick on level ground, after half a second standing: 6-cell frames, as {V2} holds them.
    fn v2_hops(rate: f64, hops: usize) -> Vec<u8> {
        let (mut z, mut vz, mut x) = (0.0f64, 0.0f64, 0.0f64);
        let mut frames = Vec::new();
        for _ in 0..(rate / 2.0) as usize {
            frames.push([x, 0.0, 0.0]);
        }
        for _ in 0..hops {
            vz = 290.0;
            loop {
                // Source's step: half the gravity before the move, half after.
                vz -= GRAVITY / rate / 2.0;
                z += vz / rate;
                vz -= GRAVITY / rate / 2.0;
                x += 3.0;
                if z <= 0.0 {
                    z = 0.0;
                    frames.push([x, 0.0, z]);
                    break;
                }
                frames.push([x, 0.0, z]);
            }
        }
        let _ = vz;
        let mut b = format!("{}:{{SHAVITREPLAYFORMAT}}{{V2}}\n", frames.len()).into_bytes();
        for p in frames {
            for c in [p[0] as f32, p[1] as f32, p[2] as f32, 0.0, 90.0] {
                b.extend_from_slice(&c.to_le_bytes());
            }
            b.extend_from_slice(&(crate::overlay::data::JUMP).to_le_bytes());
        }
        b
    }

    #[test]
    fn the_tickrate_from_the_fall() {
        for rate in [100.0, 66.666_67, 128.0] {
            let u = upgrade(&v2_hops(rate, 12), Some("bhop_a")).unwrap();
            assert!(u.what.contains(&format!("{rate} tick, worked out from how fast")), "{}", u.what);
        }
    }

    #[test]
    fn landings_from_the_path() {
        let b = v2_hops(100.0, 8);
        let mut old = parse(&b).unwrap();
        ground(&mut old.frames, 100.0);
        let on: Vec<bool> = old.frames.iter().map(|f| f[6] & FL_ONGROUND != 0).collect();
        // Standing at first; each landing (z 0 after the first jump) is one tick on the ground.
        assert!(on[..49].iter().all(|&g| g));
        let z0: Vec<usize> = (51..on.len()).filter(|&t| f32::from_bits(old.frames[t][2]) == 0.0).collect();
        let found: Vec<usize> = (51..on.len()).filter(|&t| on[t]).collect();
        // from_arcs needs 4 ticks after a landing, so the last one's isn't found.
        assert_eq!(found, z0[..z0.len() - 1]);
    }

    #[test]
    fn a_copy_without_a_map_reads_as_format_12() {
        let b = v2_hops(100.0, 6);
        assert_eq!(current(&b).unwrap_err(), UpgradeError::NoMap(Format::V2));
        let dir = std::env::temp_dir().join(format!("srl-upgrade-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let old = dir.join("0.replay");
        std::fs::write(&old, &b).unwrap();
        let out = copy_path(&old, "bhop_a", &dir);
        assert_eq!(out, dir.join("0.bhop_a.replay"));
        assert!(save_copy(&old, "../x", &out).is_err());
        save_copy(&old, "bhop_a", &out).unwrap();
        let h = read_replay(&out).unwrap();
        let made_from = std::fs::read_to_string(dir.join("0.bhop_a.json")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!((h.map.as_str(), h.tickrate, h.converted), ("bhop_a", 100.0, true));
        assert!(made_from.contains("0.replay"));
    }

    #[test]
    fn a_named_map_upgrades_in_memory_keeping_its_track() {
        let mut b = b"4:{SHAVITREPLAYFORMAT}{FINAL}\nbhop_b\0\x00\x02".to_vec();
        for w in [0i32, 1000] {
            b.extend_from_slice(&w.to_le_bytes());
        }
        b.extend_from_slice(&15.0f32.to_le_bytes()); // 1000 ticks in 15 s: 66.67 tick
        b.extend_from_slice(&5u32.to_le_bytes());
        for k in 0..1000 {
            for c in [k as f32, 0.0, 0.0, 0.0, 0.0] {
                b.extend_from_slice(&c.to_le_bytes());
            }
            for w in [0u32, FL_ONGROUND, MOVETYPE_WALK] {
                b.extend_from_slice(&w.to_le_bytes());
            }
        }
        let (bytes, what) = current(&b).unwrap();
        assert!(what
            .unwrap()
            .starts_with("format 4 (shavit 2.x, 2019-2021); 66.66667 tick, worked out from its run time"));
        let header = REPLAY_MAGIC.len() + "bhop_b".len() + 3 + 36;
        assert_eq!(bytes.len(), header + 1000 * 40);
        assert_eq!(bytes[REPLAY_MAGIC.len() + 8], 2); // the track
        let flags = &bytes[header + 24..header + 28];
        assert_eq!(u32::from_le_bytes(flags.try_into().unwrap()), FL_ONGROUND);
    }
}

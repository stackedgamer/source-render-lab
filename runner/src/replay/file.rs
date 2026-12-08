// What an input file is (replay or demo, by its first bytes), the replay's header (older formats read as 12, `upgrade.rs`), and the bot's stub navigation mesh.

use crate::error::{Kind, RenderError, Result};
use crate::events::InputKind;
use crate::game::profile::CSS;
use crate::replay::upgrade::UpgradeError;
use crate::session::Session;
use std::borrow::Cow;
use std::io::Read;
use std::path::Path;

pub const REPLAY_MAGIC: &[u8] = b"12:{SHAVITREPLAYFORMAT}{FINAL}\n";

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Replay or demo, from the file's first bytes (not its name). A Momentum
/// replay is a replay too (`is_momentum` tells them apart).
pub fn input_kind(path: &Path) -> Result<InputKind> {
    if !path.is_file() {
        return Err(RenderError::new(Kind::MissingInput, format!("no such file: {}", path.display())));
    }
    let mut head = Vec::with_capacity(64);
    std::fs::File::open(path)
        .and_then(|f| f.take(64).read_to_end(&mut head))
        .map_err(|e| RenderError::io(Kind::MissingInput, &path.display().to_string(), e))?;
    if head.starts_with(b"HL2DEMO\0") {
        return Ok(InputKind::Demo);
    }
    if head.starts_with(REPLAY_MAGIC) || head.starts_with(crate::momentum::file::MAGIC) {
        return Ok(InputKind::Replay);
    }
    let name = file_name(path);
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("dem")) {
        return Err(RenderError::new(Kind::NotADemo, format!("{name} is not a CS:S demo (no HL2DEMO header)")));
    }
    // An older shavit format by its first line; btimes', KSF's and the 2015
    // text format have none, so a .replay or .rec file is read whole to tell.
    let first_line = String::from_utf8_lossy(&head).lines().next().unwrap_or_default().to_string();
    let whole = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("replay") || e.eq_ignore_ascii_case("rec"));
    let bytes = whole.then(|| std::fs::read(path).ok()).flatten();
    if first_line.contains(":{SHAVITREPLAYFORMAT}")
        || bytes.as_ref().is_some_and(|b| crate::replay::formats::parse(b).is_ok())
    {
        return Ok(InputKind::Replay);
    }
    // A KSF file whose tickrate can't be told says so, not that it's no replay.
    if let Some(Err(e)) = bytes.as_deref().and_then(crate::replay::ksf::parse) {
        return Err(RenderError::new(Kind::ReplayRateUnknown, format!("{name}: {e}")));
    }
    Err(RenderError::new(Kind::NotAReplay, format!("{name} is neither a shavit, KSF or Momentum replay nor a demo")))
}

/// Whether a file's name says replay: shavit's .replay, Momentum's .mtv, KSF's .rec.
pub fn has_replay_extension(path: &Path) -> bool {
    path.extension().is_some_and(|e| ["replay", "mtv", "rec"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Whether a replay is Momentum's (.mtv) rather than shavit's.
pub fn is_momentum(path: &Path) -> bool {
    let mut head = Vec::with_capacity(4);
    std::fs::File::open(path).and_then(|f| f.take(4).read_to_end(&mut head)).is_ok()
        && head == crate::momentum::file::MAGIC
}

/// A replay's header: the map, its tickrate and how many ticks it holds.
pub struct ReplayHeader {
    pub map: String,
    /// As shavit stores it (a float): 100, or 66.66667 for a replay made from a 66-tick demo.
    pub tickrate: f32,
    pub ticks: u64,
    /// The frames before the run (shavit's; none in one made from a demo).
    pub pre: u64,
    /// The run's own frames, from the timer start to its stop (the last of them).
    pub run: u64,
    /// The run's time as shavit stored it, seconds.
    pub time: f32,
    /// The part of the tick before the first run frame the timer already ran
    /// (shavit's start zone offset): its timer started `pre - start_offset` ticks in.
    pub start_offset: f32,
    /// Made here (`replay/write.rs`) from a demo or a replay that didn't name its map, not recorded by shavit.
    pub converted: bool,
    /// An older format read as 12: what it was and what was worked out (`upgrade.rs`).
    pub upgraded: Option<String>,
}

impl ReplayHeader {
    /// Whether it knows where its timer started: shavit's own, or a converted
    /// file that kept the frames before it (an older format or KSF's, its map
    /// typed); one made from a demo has none.
    pub fn timed(&self) -> bool {
        !self.converted || self.pre > 0
    }
}

/// A replay's bytes in format 12 (older formats brought to it in memory).
pub fn replay_bytes(path: &Path) -> Result<(Vec<u8>, Option<String>)> {
    let b = std::fs::read(path).map_err(|e| RenderError::io(Kind::MissingInput, &path.display().to_string(), e))?;
    let (up, what) = match crate::replay::upgrade::current(&b) {
        Ok((Cow::Borrowed(_), what)) => (None, what),
        Ok((Cow::Owned(up), what)) => (Some(up), what),
        Err(e) => {
            let kind = match e {
                UpgradeError::NoMap(_) => Kind::ReplayWithoutMap,
                UpgradeError::Bad(_) => Kind::NotAReplay,
            };
            return Err(RenderError::new(kind, format!("{}: {e}", file_name(path))));
        }
    };
    Ok((up.unwrap_or(b), what))
}

pub fn read_replay(path: &Path) -> Result<ReplayHeader> {
    let (b, upgraded) = replay_bytes(path)?;
    let bad = || RenderError::new(Kind::NotAReplay, "not a shavit replay in format 12");
    if !b.starts_with(REPLAY_MAGIC) {
        return Err(bad());
    }
    let first = REPLAY_MAGIC.len();
    let end = first + b[first..].iter().position(|&c| c == 0).ok_or_else(bad)?;
    let track = b.get(end + 2).copied();
    let o = end + 3;
    let u32_at = |i: usize| b.get(i..i + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()));
    let f32_at = |i: usize| b.get(i..i + 4).map(|x| f32::from_le_bytes(x.try_into().unwrap()));
    let (Some(pre), Some(run), Some(time), Some(post), Some(tick), Some(start_offset)) =
        (u32_at(o), u32_at(o + 4), f32_at(o + 8), u32_at(o + 16), f32_at(o + 20), f32_at(o + 24))
    else {
        return Err(bad());
    };
    Ok(ReplayHeader {
        map: String::from_utf8_lossy(&b[first..end]).into_owned(),
        tickrate: tick,
        ticks: pre as u64 + run as u64 + post as u64,
        pre: pre as u64,
        run: run as u64,
        time,
        start_offset,
        converted: track == Some(crate::replay::write::CONVERTED_TRACK),
        upgraded,
    })
}

/// CS:S bots need a navigation mesh. Without one the game builds it when the
/// bot is added: slow (half a minute on the first render of a map, which then
/// misses the start tick), and on some maps (bhop_waterfall_ez) impossible, so
/// no bot ever joins. The bot only follows the replay, so a stub does:
/// runner/stub.nav (two areas, from edibles; built into the program) with the
/// map's file size in its header, so the game doesn't call it out of date.
const STUB_NAV: &[u8] = include_bytes!("../../stub.nav");

pub fn stub_nav(s: &mut Session, map: &str) -> Result<()> {
    let maps = s.lab.game_dir(&CSS).join("maps");
    let nav_path = maps.join(format!("{map}.nav"));
    if nav_path.exists() {
        return Ok(());
    }
    let io = |e| RenderError::io(Kind::Game, "writing the stub navigation mesh", e);
    let mut nav = STUB_NAV.to_vec();
    let size = std::fs::metadata(maps.join(format!("{map}.bsp"))).map_err(io)?.len() as u32;
    nav[12..16].copy_from_slice(&size.to_le_bytes());
    std::fs::write(&nav_path, nav).map_err(io)?;
    s.say(format!("wrote a stub navigation mesh for {map}"));
    Ok(())
}

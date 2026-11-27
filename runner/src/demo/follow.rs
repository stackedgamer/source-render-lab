// Whom a SourceTV render follows: a name, user id or Steam ID matched to a player who is alive and in the demo's data.

use crate::demo::net::Demo;
use crate::demo::players::{merge, Player, Players};
use crate::error::{Kind, RenderError, Result};
use crate::session::Session;
use std::path::Path;
use std::rc::Rc;

/// The account number in a Steam ID (STEAM_X:Y:Z, [U:1:N] or a 64-bit ID),
/// or None if text isn't one.
pub fn steam_account(text: &str) -> Option<u64> {
    let t = text.trim();
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if t.len() > 6 && t[..6].eq_ignore_ascii_case("STEAM_") {
        let parts: Vec<&str> = t[6..].split(':').collect();
        if parts.len() == 3
            && parts[0].len() == 1
            && digits(parts[0])
            && (parts[1] == "0" || parts[1] == "1")
            && digits(parts[2])
        {
            return Some(parts[2].parse::<u64>().ok()? * 2 + parts[1].parse::<u64>().ok()?);
        }
        return None;
    }
    let u = t.strip_prefix('[').unwrap_or(t);
    let u = u.strip_suffix(']').unwrap_or(u);
    if u.len() > 4 && u[..4].eq_ignore_ascii_case("U:1:") && digits(&u[4..]) {
        return u[4..].parse().ok();
    }
    if t.len() == 17 && t.starts_with("7656") && digits(t) {
        return t.parse::<u64>().ok()?.checked_sub(76561197960265728);
    }
    None
}

/// SourceTV stores a snapshot every few ticks: alive ranges are joined over
/// gaps this long, and a clip may reach this far past either end of one.
pub const ALIVE_GAP: i32 = 24;
pub const SLACK: i32 = 8;

/// Whether one of these alive ranges (joined with ALIVE_GAP) holds start..end.
pub fn covers(alive: &[(i32, i32)], start: i32, end: i32) -> bool {
    alive.iter().any(|&(s0, e0)| s0 <= start + SLACK && e0 >= end - SLACK)
}

/// The demo's players up to `end`, decoded once per file and end tick.
fn players(s: &mut Session, demo: &Path, end: i64) -> Result<Rc<Players>> {
    let modified = std::fs::metadata(demo).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
    let key = (demo.to_path_buf(), modified, end);
    if let Some(p) = s.players.get(&key) {
        return Ok(p.clone());
    }
    let bad = |e: String| RenderError::new(Kind::NotADemo, e);
    let d = Demo::open(demo).map_err(bad)?;
    let p = Rc::new(Players::read(&d, Some(end as i32 + 30), 100, None).map_err(bad)?);
    s.players.insert(key, p.clone());
    Ok(p)
}

/// Whose view a player's own demo shows from start to end (the recorder, or
/// whom they spectate): the player whose positions lie under the recorded
/// camera (`camera`: tick and position), within 48 units across the floor.
pub fn recorder_view(
    s: &mut Session,
    demo: &Path,
    camera: &std::collections::BTreeMap<i32, [f64; 3]>,
    start: i64,
    end: i64,
) -> Result<usize> {
    let all = players(s, demo, end)?;
    let mut best: Option<(f64, usize)> = None;
    for p in &all.list {
        let mut d: Vec<f64> = all
            .pos
            .iter()
            .filter(|(t, e, _)| *e == p.entity && (start - 100..=end).contains(&(*t as i64)))
            .filter_map(|(t, _, o)| camera.get(t).map(|c| (c[0] - o[0]).hypot(c[1] - o[1])))
            .collect();
        if d.is_empty() {
            continue;
        }
        d.sort_by(f64::total_cmp);
        let median = d[d.len() / 2];
        if best.is_none_or(|(m, _)| median < m) {
            best = Some((median, p.entity));
        }
    }
    match best {
        Some((m, e)) if m < 48.0 => Ok(e),
        _ => Err(RenderError::new(
            Kind::NoPlayer,
            "the camera keys follow the player the demo watches, but no player in its data is under its camera",
        )),
    }
}

/// Which player `who` is, and that they can be followed from start to end:
/// alive on a team and in the demo's data. Returns the player.
pub fn find_player(s: &mut Session, demo: &Path, who: &str, start: i64, end: i64) -> Result<Player> {
    let all = players(s, demo, end)?;
    let players = &all.list;
    let who = who.trim();
    let found: Vec<&Player> = if let Some(acct) = steam_account(who) {
        players
            .iter()
            .filter(|p| {
                steam_account(&p.steamid) == Some(acct) || p.steam3.as_deref().and_then(steam_account) == Some(acct)
            })
            .collect()
    } else if who.len() <= 5
        && who
            .parse::<i64>()
            .is_ok_and(|u| who.bytes().all(|b| b.is_ascii_digit()) && players.iter().any(|p| p.userid == u))
    {
        let u: i64 = who.parse().unwrap();
        players.iter().filter(|p| p.userid == u).collect()
    } else {
        let low = who.to_lowercase();
        let exact: Vec<&Player> = players.iter().filter(|p| p.names.iter().any(|n| n.to_lowercase() == low)).collect();
        if exact.is_empty() {
            players.iter().filter(|p| p.names.iter().any(|n| n.to_lowercase().contains(&low))).collect()
        } else {
            exact
        }
    };
    if found.is_empty() {
        let mut names: Vec<&str> = players.iter().map(|p| p.name.as_str()).collect();
        names.sort();
        names.dedup();
        let list = if names.is_empty() { "none".to_string() } else { names.join(", ") };
        return Err(RenderError::new(
            Kind::NoPlayer,
            format!(
                "no player matching \"{who}\" in the demo up to tick {end} (players: {list}; one who joins \
                 later isn't listed: srl-render demo-players lists the whole demo)"
            ),
        ));
    }
    let person =
        |p: &Player| if p.steamid.is_empty() || p.steamid == "BOT" { p.name.clone() } else { p.steamid.clone() };
    let mut people: Vec<String> = found.iter().map(|p| person(p)).collect();
    people.sort();
    people.dedup();
    if people.len() > 1 {
        let list: Vec<String> =
            found.iter().map(|p| format!("{} (user id {}, {})", p.name, p.userid, p.steamid)).collect();
        return Err(RenderError::new(
            Kind::NoPlayer,
            format!("\"{who}\" matches several players: {}; use a user id or Steam ID", list.join(", ")),
        ));
    }
    let (start, end) = (start as i32, end as i32);
    if let Some(p) = found.iter().find(|p| covers(&merge(&p.ranges[4], ALIVE_GAP), start, end)) {
        return Ok((*p).clone());
    }
    let p = found.last().unwrap();
    let mut all_active: Vec<(i32, i32)> = found.iter().flat_map(|q| q.ranges[4].iter().copied()).collect();
    all_active.sort();
    let act = merge(&all_active, ALIVE_GAP);
    if let Some(&(_, e0)) = act.iter().find(|(s0, e0)| *s0 <= start + SLACK && start + SLACK <= *e0) {
        return Err(RenderError::new(
            Kind::PlayerNotAlive,
            format!(
                "{} stops being alive on a team at tick {e0}, before the end ({end}); end the clip by {e0}",
                p.name
            ),
        ));
    }
    let near: Vec<&(i32, i32)> = act.iter().filter(|r| r.1 >= start - (60.0 * all.tick_rate) as i32).collect();
    let shown: Vec<&(i32, i32)> = if near.is_empty() { act.iter().collect() } else { near };
    let shown: Vec<String> = shown[shown.len().saturating_sub(5)..].iter().map(|(a, b)| format!("{a}-{b}")).collect();
    let where_ = if shown.is_empty() { "never, up to the end tick".to_string() } else { shown.join(", ") };
    Err(RenderError::new(
        Kind::PlayerNotAlive,
        format!(
            "{} isn't alive on a team at tick {start} (alive and followable: {where_}; \
             srl-render demo-players lists the whole demo)",
            p.name
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_ids() {
        assert_eq!(steam_account("STEAM_0:1:10"), Some(21));
        assert_eq!(steam_account("[U:1:21]"), Some(21));
        assert_eq!(steam_account("76561197960265749"), Some(21));
        assert_eq!(steam_account("Player^"), None);
        assert_eq!(steam_account("123"), None);
    }
}

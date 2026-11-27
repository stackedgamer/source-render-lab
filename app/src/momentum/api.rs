// Momentum Mod's public API (api.momentum-mod.org, read 2026-11-20): a map by name, its leaderboards and runs. Local only.
//
// No sign-in. It allows 20 requests a second and 200 a minute
// (x-ratelimit-* headers); the app makes one per click. Only public data is
// read and nothing about the user is sent (the generic User-Agent of maps/).
// A run's replay is the .mtv itself at cdn.momentum-mod.org/runs/<hash>, the
// hash its SHA-1; a map version's .bsp is at its downloadURL, bspHash its SHA-1.

use crate::maps::agent;
use serde_json::Value;

const API: &str = "https://api.momentum-mod.org/v1";
/// Rows per leaderboard page.
pub const PAGE: usize = 20;

/// The map's current version: where its .bsp is and the file's SHA-1.
#[derive(Clone, Debug)]
pub struct MapFile {
    pub url: String,
    pub sha1: String,
}

/// One leaderboard of a map's main track: a game mode and a style.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Board {
    pub gamemode: u64,
    pub style: u64,
}

#[derive(Clone, Debug)]
pub struct Map {
    pub id: u64,
    pub name: String,
    pub file: Option<MapFile>,
    /// The main track's ranked and unranked leaderboards (hidden ones left out).
    pub boards: Vec<Board>,
}

#[derive(Clone, Debug)]
pub struct Run {
    pub rank: u64,
    pub player: String,
    pub time: f64,
    pub hash: String,
}

/// "bhop_space", "https://dashboard.momentum-mod.org/maps/bhop_space" (any
/// trailing path or query) to the map's name.
pub fn parse_map(s: &str) -> Option<String> {
    let s = s.trim();
    let name = if s.contains('/') {
        let rest = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://")).unwrap_or(s);
        let (host, path) = rest.split_once('/')?;
        let host = host.to_ascii_lowercase();
        if !(host == "momentum-mod.org" || host.ends_with(".momentum-mod.org")) {
            return None;
        }
        path.strip_prefix("maps/")?.split(['/', '?', '#']).next()?
    } else {
        s
    };
    crate::maps::valid_name(name).then(|| name.to_string())
}

/// A GET's JSON: Ok(None) for 404, Err a message for the user.
fn get(url: &str) -> Result<Option<Value>, String> {
    let text = match agent().get(url).call() {
        Ok(mut r) => r.body_mut().with_config().limit(8 << 20).read_to_string().map_err(|e| e.to_string())?,
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(ureq::Error::StatusCode(429)) => {
            return Err("Momentum's site asks to slow down; try again in a minute".into())
        }
        Err(e) => return Err(format!("couldn't reach Momentum's site ({e})")),
    };
    serde_json::from_str(&text).map(Some).map_err(|_| "Momentum's answer looks wrong".into())
}

/// The map by name: Ok(None) when Momentum has no such map.
pub fn map(name: &str) -> Result<Option<Map>, String> {
    if !crate::maps::valid_name(name) {
        return Ok(None);
    }
    let Some(v) = get(&format!("{API}/maps/{name}?expand=currentVersion,leaderboards"))? else { return Ok(None) };
    let id = v["id"].as_u64().ok_or("Momentum's answer looks wrong")?;
    let cv = &v["currentVersion"];
    let file = match (cv["downloadURL"].as_str(), cv["bspHash"].as_str()) {
        (Some(u), Some(h)) if u.starts_with("https://cdn.momentum-mod.org/") && h.len() == 40 => {
            Some(MapFile { url: u.to_string(), sha1: h.to_ascii_lowercase() })
        }
        _ => None,
    };
    let mut boards = vec![];
    for lb in v["leaderboards"].as_array().into_iter().flatten() {
        let main = lb["trackType"].as_u64() == Some(0) && lb["trackNum"].as_u64() == Some(1);
        let shown = matches!(lb["type"].as_u64(), Some(0 | 1));
        if let (true, true, Some(gamemode), Some(style)) = (main, shown, lb["gamemode"].as_u64(), lb["style"].as_u64())
        {
            boards.push(Board { gamemode, style });
        }
    }
    boards.sort_by_key(|b| (b.gamemode, b.style));
    let name = v["name"].as_str().unwrap_or(name).to_string();
    Ok(Some(Map { id, name, file, boards }))
}

/// A page of a leaderboard, from rank skip+1; and how many runs it has.
pub fn leaderboard(map_id: u64, b: Board, skip: usize) -> Result<(Vec<Run>, usize), String> {
    let url = format!(
        "{API}/maps/{map_id}/leaderboard?gamemode={}&style={}&trackType=0&trackNum=1&take={PAGE}&skip={skip}",
        b.gamemode, b.style
    );
    let v = get(&url)?.ok_or("Momentum has no such leaderboard")?;
    let total = v["totalCount"].as_u64().unwrap_or(0) as usize;
    let runs = v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let hash = r["replayHash"].as_str()?.to_ascii_lowercase();
            (hash.len() == 40 && hash.chars().all(|c| c.is_ascii_hexdigit())).then_some(())?;
            Some(Run {
                rank: r["rank"].as_u64()?,
                player: r["user"]["alias"].as_str().unwrap_or("?").to_string(),
                time: r["time"].as_f64()?,
                hash,
            })
        })
        .collect();
    Ok((runs, total))
}

/// The replay of a run, by its hash.
pub fn run_url(hash: &str) -> String {
    format!("https://cdn.momentum-mod.org/runs/{hash}")
}

/// A game mode's name as Momentum's site shows it.
pub fn gamemode_name(g: u64) -> &'static str {
    match g {
        1 => "Surf",
        2 => "Bhop",
        3 => "Bhop (HL1)",
        4 => "Climb (Momentum)",
        5 => "Climb (KZT)",
        6 => "Climb (1.6)",
        7 => "Rocket Jump",
        8 => "Sticky Jump",
        9 => "Ahop",
        10 => "Conc",
        11 => "Defrag (CPM)",
        12 => "Defrag (VQ3)",
        13 => "Defrag (Vintage)",
        _ => "Unknown mode",
    }
}

pub fn style_name(s: u64) -> &'static str {
    match s {
        0 => "Normal",
        1 | 2 => "Half-Sideways",
        3 => "Sideways",
        4 => "W-Only",
        5 => "A/D-Only",
        6 => "S-Only",
        7 => "Backwards",
        8 => "Pro",
        9 => "Teleport",
        _ => "Unknown style",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_and_links() {
        assert_eq!(parse_map(" bhop_space ").as_deref(), Some("bhop_space"));
        assert_eq!(parse_map("https://dashboard.momentum-mod.org/maps/bhop_space").as_deref(), Some("bhop_space"));
        assert_eq!(parse_map("dashboard.momentum-mod.org/maps/surf_x/leaderboards?a=1").as_deref(), Some("surf_x"));
        assert_eq!(parse_map("https://evil.example/maps/bhop_space"), None);
        assert_eq!(parse_map("https://dashboard.momentum-mod.org/profile/9"), None);
        assert_eq!(parse_map("../x"), None);
    }

    /// Talks to Momentum's API, so only on request: cargo test -- --ignored
    #[test]
    #[ignore]
    fn bhop_space() {
        let m = map("bhop_space").unwrap().expect("bhop_space");
        assert!(m.file.is_some() && m.boards.contains(&Board { gamemode: 2, style: 0 }));
        let (runs, total) = leaderboard(m.id, Board { gamemode: 2, style: 0 }, 0).unwrap();
        assert!(total > 100 && runs[0].rank == 1);
        assert!(map("no_such_map_xyz").unwrap().is_none());
    }
}

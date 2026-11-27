// srl-render demo-players: who played when in a demo, as a report and as files.

use crate::tools::{fail, write};
use serde_json::json;
use srl_runner::demo::net::Demo;
use srl_runner::demo::players::{clock, merge, Players, KINDS};
use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;

/// A position rounded to 0.1, written as before (1093.0, -984.9).
fn f1(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{v:.1}")
    } else {
        format!("{v}")
    }
}

/// Who was playing, and when: a timeline per player, and with --out the
/// .players.json, .active.tsv, .moving.tsv and .pos.tsv files.
pub fn demo_players(args: &[String]) -> ExitCode {
    let usage =
        "usage: srl-render demo-players <demo.dem> [--out prefix] [--max-tick N] [--every N] [--views entity file]";
    let Some(path) = args.first() else { return fail(usage) };
    let (mut out, mut max_tick, mut every, mut views) = (None, None, 100, None);
    let mut i = 1;
    while i < args.len() {
        let next = |k: usize| args.get(i + k).cloned();
        match args[i].as_str() {
            "--views" => {
                let (Some(e), Some(f)) = (next(1).and_then(|e| e.parse::<usize>().ok()), next(2)) else {
                    return fail(usage);
                };
                views = Some((e, f));
                i += 3;
                continue;
            }
            "--out" => out = next(1),
            "--max-tick" => max_tick = next(1).and_then(|t| t.parse().ok()),
            "--every" => every = next(1).and_then(|t| t.parse().ok()).unwrap_or(100),
            a => return fail(format!("unknown argument {a}\n{usage}")),
        }
        i += 2;
    }
    let run = || -> Result<(), String> {
        let t0 = std::time::Instant::now();
        let d = Demo::open(Path::new(path))?;
        let tr = Players::read(&d, max_tick, every, views.as_ref().map(|v| v.0))?;
        let h = &d.header;
        let rate = if h.tickrate > 0.0 { h.tickrate } else { 100.0 };
        println!(
            "{} on {}: {} ticks at {rate} tick ({}), decoded to tick {} in {:.0} s",
            h.map,
            h.server,
            h.ticks,
            clock(h.ticks as f64, rate),
            tr.last_tick,
            t0.elapsed().as_secs_f64()
        );
        let mut players: Vec<_> = tr.list.iter().collect();
        players.sort_by_key(|p| (p.first_seen, p.entity));
        let r = rate as i32;
        let moving: Vec<Vec<(i32, i32)>> = players
            .iter()
            .map(|p| merge(&p.ranges[5], 2 * r).into_iter().filter(|m| m.1 - m.0 >= 5 * r).collect())
            .collect();
        println!("\nWho can be followed (on a team, alive, and in the demo's entity data), by demo tick:");
        for (p, mov) in players.iter().zip(&moving) {
            let act = &p.ranges[4];
            let tot: i32 = act.iter().map(|(s, e)| e - s + 6).sum();
            let alive: i32 = p.ranges[2].iter().map(|(s, e)| e - s + 6).sum();
            let conn: Vec<String> = merge(&p.ranges[0], 24).iter().map(|(s, e)| format!("{s}-{e}")).collect();
            let movs: i32 = mov.iter().map(|(s, e)| e - s).sum();
            println!(
                "\n  {}  {}{}  entity {}, user id {}",
                p.name,
                p.steamid,
                if p.bot { "  (bot)" } else { "" },
                p.entity,
                p.userid
            );
            println!("    connected {}", if conn.is_empty() { "-".into() } else { conn.join(", ") });
            println!(
                "    alive on a team {:.0} s; visible and alive {:.0} s in {} ranges; moving {:.0} s in {} stretches of 5 s or more",
                alive as f64 / rate,
                tot as f64 / rate,
                act.len(),
                movs as f64 / rate,
                mov.len()
            );
            let long: Vec<_> = p.active_detail.iter().filter(|d| (d.end - d.start) as f64 >= 10.0 * rate).collect();
            for d in long.iter().take(12) {
                let pos = d.positions.first().map(|p| p.1).unwrap_or_default();
                println!(
                    "      {}-{} ({:.0} s, {}, {}) from ({:.0}, {:.0}, {:.0})",
                    d.start,
                    d.end,
                    (d.end - d.start) as f64 / rate,
                    d.team,
                    clock(d.start as f64, rate),
                    pos[0],
                    pos[1],
                    pos[2]
                );
            }
            if long.len() > 12 {
                println!("      ... {} more ranges of 10 s or longer", long.len() - 12);
            }
            if !mov.is_empty() {
                let mut top = mov.clone();
                top.sort_by_key(|m| m.0 - m.1);
                top.truncate(5);
                top.sort();
                let t: Vec<String> =
                    top.iter().map(|(s, e)| format!("{s}-{e} ({:.0} s)", (e - s) as f64 / rate)).collect();
                println!("    longest moving stretches: {}", t.join(", "));
            }
        }
        if !tr.director.is_empty() {
            println!("\nSourceTV director events: {}", tr.director.len());
        }
        if let Some((ent, file)) = &views {
            let mut text = String::new();
            for (t, o, pitch, yaw) in &tr.views {
                let _ = writeln!(text, "{t}\t{:.3}\t{:.3}\t{:.3}\t{pitch:.4}\t{yaw:.4}\t0.0000", o[0], o[1], o[2]);
            }
            write(file, &text)?;
            println!("wrote {file} ({} snapshots of entity {ent})", tr.views.len());
        }
        if let Some(pre) = &out {
            let pj: Vec<_> = players
                .iter()
                .zip(&moving)
                .map(|(p, mov)| {
                    let mut ranges = serde_json::Map::new();
                    for (k, name) in KINDS.iter().enumerate() {
                        let list: Vec<serde_json::Value> = p.ranges[k]
                            .iter()
                            .enumerate()
                            .map(|(i, (s, e))| if k == 1 { json!([s, e, p.teams.get(i)]) } else { json!([s, e]) })
                            .collect();
                        ranges.insert(name.to_string(), json!(list));
                    }
                    let detail: Vec<_> = p
                        .active_detail
                        .iter()
                        .map(|d| {
                            let pos: Vec<_> = d.positions.iter().map(|(t, o)| json!([t, o[0], o[1], o[2]])).collect();
                            json!({ "start": d.start, "team": d.team, "positions": pos, "end": d.end })
                        })
                        .collect();
                    json!({
                        "entity": p.entity, "userid": p.userid, "name": p.name, "names": p.names,
                        "steamid": p.steamid, "steam3": p.steam3, "bot": p.bot, "ranges": ranges,
                        "active_detail": detail, "first_seen": p.first_seen, "moving": mov,
                    })
                })
                .collect();
            let director: Vec<_> = tr.director.iter().map(|(t, n, e)| json!([t, n, e])).collect();
            let doc = json!({
                "demo": path, "map": h.map, "server": h.server, "tickrate": rate, "ticks": h.ticks,
                "snapshot_interval": 6, "players": pj, "director": director,
            });
            write(&format!("{pre}.players.json"), &serde_json::to_string_pretty(&doc).unwrap_or_default())?;
            let mut active = String::from("entity\tname\tsteamid\tteam\tstart_tick\tend_tick\tseconds\tx\ty\tz\n");
            let mut mv = String::from("entity\tname\tsteamid\tstart_tick\tend_tick\tseconds\n");
            for (p, mov) in players.iter().zip(&moving) {
                for d in &p.active_detail {
                    let xyz = d
                        .positions
                        .first()
                        .map(|q| format!("{}\t{}\t{}", f1(q.1[0]), f1(q.1[1]), f1(q.1[2])))
                        .unwrap_or("\t\t".into());
                    let _ = writeln!(
                        active,
                        "{}\t{}\t{}\t{}\t{}\t{}\t{:.2}\t{xyz}",
                        p.entity,
                        p.name,
                        p.steamid,
                        d.team,
                        d.start,
                        d.end,
                        (d.end - d.start) as f64 / rate
                    );
                }
                for (s0, e0) in mov {
                    let _ = writeln!(
                        mv,
                        "{}\t{}\t{}\t{s0}\t{e0}\t{:.2}",
                        p.entity,
                        p.name,
                        p.steamid,
                        (e0 - s0) as f64 / rate
                    );
                }
            }
            let mut pos = String::from("tick\tentity\tx\ty\tz\n");
            for (t, e, o) in &tr.pos {
                let _ = writeln!(pos, "{t}\t{e}\t{}\t{}\t{}", f1(o[0]), f1(o[1]), f1(o[2]));
            }
            write(&format!("{pre}.active.tsv"), &active)?;
            write(&format!("{pre}.moving.tsv"), &mv)?;
            write(&format!("{pre}.pos.tsv"), &pos)?;
            println!("wrote {pre}.players.json, {pre}.active.tsv, {pre}.moving.tsv, {pre}.pos.tsv");
        }
        Ok(())
    };
    run().map_or_else(fail, |_| ExitCode::SUCCESS)
}

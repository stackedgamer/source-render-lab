// A race's gap, found by place: for each tick of one run, the tick another run was at the same point of the map.

/// Runs are compared this often (seconds) to find their way along each other, then each tick exactly.
const COARSE: f64 = 0.05;
/// How far apart in time two runners may be at the same place.
pub const BAND: f64 = 30.0;

/// A run's ticks from `from` to `to` (recorded ticks) at `rate` ticks a second; `zero`: its tick at the race's start.
pub struct Run<'a> {
    pub pos: &'a [[f64; 3]],
    pub from: usize,
    pub to: usize,
    pub rate: f64,
    pub zero: f64,
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// For each tick of `f` from `f.from` to `f.to`, the tick of `r` (with its fraction, within `r.from`-`r.to`)
/// nearest to the same point, moving along: a time warp between the two (dynamic time warping every
/// COARSE s, within BAND s of each other on the race's time, free where each end lands on `r`), then for
/// each tick the nearest point of `r`'s path round where the warp puts it, never going back.
pub fn by_place(f: &Run, r: &Run) -> Vec<f64> {
    let (sf, sr) = ((f.rate * COARSE).round().max(1.0) as usize, (r.rate * COARSE).round().max(1.0) as usize);
    let fs: Vec<[f64; 3]> = (f.from..=f.to).step_by(sf).map(|t| f.pos[t]).collect();
    let rs: Vec<[f64; 3]> = (r.from..=r.to).step_by(sr).map(|t| r.pos[t]).collect();
    let (n, m) = (fs.len(), rs.len());
    if n == 0 || m == 0 {
        return vec![r.from as f64; f.to + 1 - f.from];
    }
    // Row i (f at its race time) holds r's points within BAND s of it.
    let rows: Vec<(usize, usize)> = (0..n)
        .map(|i| {
            let t = ((f.from + i * sf) as f64 - f.zero) / f.rate;
            let j = |t: f64| ((t * r.rate + r.zero - r.from as f64) / sr as f64).clamp(0.0, (m - 1) as f64);
            let (lo, hi) = (j(t - BAND).ceil() as usize, j(t + BAND).floor() as usize);
            (lo.min(hi), hi)
        })
        .collect();
    let mut cost: Vec<Vec<f32>> = rows.iter().map(|&(lo, hi)| vec![f32::INFINITY; hi + 1 - lo]).collect();
    let get = |cost: &Vec<Vec<f32>>, i: usize, j: usize| -> f32 {
        let (lo, hi) = rows[i];
        if j < lo || j > hi {
            f32::INFINITY
        } else {
            cost[i][j - lo]
        }
    };
    for i in 0..n {
        let (lo, hi) = rows[i];
        for j in lo..=hi {
            let d = dist(fs[i], rs[j]) as f32;
            let best = if i == 0 {
                0.0
            } else {
                let left = if j > lo { cost[i][j - 1 - lo] } else { f32::INFINITY };
                get(&cost, i - 1, j).min(get(&cost, i - 1, j.wrapping_sub(1))).min(left)
            };
            cost[i][j - lo] = d + best;
        }
    }
    // Back from the cheapest end: each of f's points' place on r (the latest r point the path pairs it with).
    let (lo, _) = rows[n - 1];
    let end = cost[n - 1].iter().enumerate().min_by(|a, b| a.1.total_cmp(b.1)).map_or(lo, |(k, _)| lo + k);
    let mut on = vec![0usize; n];
    let (mut i, mut j) = (n - 1, end);
    on[i] = j;
    while i > 0 {
        let up = get(&cost, i - 1, j);
        let left = if j > 0 { get(&cost, i, j - 1) } else { f32::INFINITY };
        let diag = if j > 0 { get(&cost, i - 1, j - 1) } else { f32::INFINITY };
        if diag <= up && diag <= left {
            (i, j) = (i - 1, j - 1);
        } else if up <= left {
            i -= 1;
        } else {
            j -= 1;
        }
        on[i] = on[i].max(j);
    }
    // Each tick of f: the nearest point of r's path within a step either side of the warp's.
    let last = r.pos.len() - 1;
    let mut out = Vec::with_capacity(f.to + 1 - f.from);
    let mut floor = f64::MIN;
    for t in f.from..=f.to {
        let x = (t - f.from) as f64 / sf as f64;
        let (a, b) = ((x.floor() as usize).min(n - 1), (x.ceil() as usize).min(n - 1));
        let near = r.from as f64 + (on[a] as f64 + (on[b] as f64 - on[a] as f64) * x.fract()) * sr as f64;
        let lo = (near as usize).saturating_sub(2 * sr).max(r.from);
        let hi = (near as usize + 2 * sr).min(r.to).min(last.saturating_sub(1)).max(lo);
        let p = f.pos[t];
        let (mut best, mut at) = (f64::INFINITY, near);
        for k in lo..=hi {
            let (q0, q1) = (r.pos[k], r.pos[(k + 1).min(last)]);
            let d = [q1[0] - q0[0], q1[1] - q0[1], q1[2] - q0[2]];
            let len2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
            let u = if len2 > 1e-9 {
                (((p[0] - q0[0]) * d[0] + (p[1] - q0[1]) * d[1] + (p[2] - q0[2]) * d[2]) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let e = dist(p, [q0[0] + d[0] * u, q0[1] + d[1] * u, q0[2] + d[2] * u]);
            if e < best {
                (best, at) = (e, k as f64 + u);
            }
        }
        floor = floor.max(at);
        out.push(floor);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(pos: &[[f64; 3]]) -> Run<'_> {
        Run { pos, from: 0, to: pos.len() - 1, rate: 100.0, zero: 0.0 }
    }

    #[test]
    fn a_slower_run_is_behind_by_the_time_it_took_longer() {
        // f along x at 10 u a tick; r at 8 u a tick, 20 units to the side: at x the
        // tick r was there is x / 8, f's x / 10.
        let f: Vec<[f64; 3]> = (0..=500).map(|t| [t as f64 * 10.0, 0.0, 0.0]).collect();
        let r: Vec<[f64; 3]> = (0..=625).map(|t| [t as f64 * 8.0, 20.0, 0.0]).collect();
        let on = by_place(&run(&f), &run(&r));
        assert_eq!(on.len(), 501);
        for t in [10usize, 100, 250, 499] {
            let want = t as f64 * 10.0 / 8.0;
            assert!((on[t] - want).abs() < 0.01, "tick {t}: {} against {want}", on[t]);
        }
        // Only a stretch of f (a clip), r from the start: the same places.
        let part = Run { from: 200, to: 300, ..run(&f) };
        let on = by_place(&part, &run(&r));
        assert!((on[50] - 250.0 * 10.0 / 8.0).abs() < 0.01, "{}", on[50]);
    }

    #[test]
    fn a_loop_back_past_an_earlier_place_keeps_going_forward() {
        // Out along x, then back 30 units to the side: halfway back is near the way out.
        let mut path: Vec<[f64; 3]> = (0..=100).map(|t| [t as f64 * 10.0, 0.0, 0.0]).collect();
        path.extend((0..=100).map(|t| [1000.0 - t as f64 * 10.0, 30.0, 0.0]));
        let on = by_place(&run(&path), &run(&path));
        assert!(on.iter().enumerate().all(|(t, &j)| (j - t as f64).abs() < 0.01), "{:?}", &on[140..160]);
    }
}

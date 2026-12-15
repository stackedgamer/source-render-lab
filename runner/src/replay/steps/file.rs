// The plugin's steps file, and how long each step sounds before the same runner's next one cuts it.

use std::path::Path;

pub struct Step {
    /// The followed run's recorded tick (another runner's steps fall between them).
    pub frame: f64,
    pub sample: String,
    pub volume: f64,
    pub pitch: i32,
    /// 0 the followed runner, then the others in a race.
    pub runner: u32,
}

/// The plugin's steps file: "# ... tickrate T ... start_frame F" header lines,
/// then frame, sample, volume, pitch, level, runner (tab separated; files
/// from before the runner column are all the followed runner's): the
/// followed runner's, then in a race the others' (put in order here).
pub fn read_steps(path: &Path) -> Result<(f64, i64, Vec<Step>), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn parse(text: &str) -> Result<(f64, i64, Vec<Step>), String> {
    let (mut tickrate, mut start) = (None, None);
    let mut steps = vec![];
    for line in text.lines() {
        if line.starts_with('#') {
            let words: Vec<&str> = line.split_whitespace().collect();
            let after = |k: &str| words.iter().position(|w| *w == k).and_then(|i| words.get(i + 1));
            if let Some(t) = after("tickrate") {
                tickrate = t.parse::<f64>().ok();
            }
            if let Some(f) = after("start_frame") {
                start = f.parse::<i64>().ok();
            }
            continue;
        }
        if line.is_empty() {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        let bad = || format!("bad line \"{line}\"");
        if f.len() != 5 && f.len() != 6 {
            return Err(bad());
        }
        steps.push(Step {
            frame: f[0].parse().map_err(|_| bad())?,
            sample: f[1].to_string(),
            volume: f[2].parse().map_err(|_| bad())?,
            pitch: f[3].parse().map_err(|_| bad())?,
            runner: f.get(5).map_or(Ok(0), |r| r.parse()).map_err(|_| bad())?,
        });
    }
    steps.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    match (tickrate, start) {
        (Some(t), Some(s)) => Ok((t, s, steps)),
        _ => Err("no tickrate/start_frame header".into()),
    }
}

/// For each step (in order, starting at `at[i]`), where the same runner's
/// next step starts, if it has one. The game plays footsteps on the player's
/// body channel, where a new sound stops the one playing: a landing step
/// followed by a jump on the next tick is heard as the jump's alone, not two.
pub fn cut_offs(steps: &[Step], at: &[i64]) -> Vec<Option<i64>> {
    let mut next = std::collections::HashMap::new();
    let mut out = vec![None; steps.len()];
    for i in (0..steps.len()).rev() {
        out[i] = next.insert(steps[i].runner, at[i]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_formats_and_cuts_per_runner() {
        let text = "# srl_replay footsteps: tickrate 100.000 start_frame 10\n\
                    11\ta.wav\t0.850\t100\t75\t0\n\
                    12\tb.wav\t1.000\t100\t75\t0\n\
                    11.500\tc.wav\t0.500\t100\t75\t1\n\
                    40\td.wav\t1.000\t100\t75\n";
        let (rate, start, steps) = parse(text).unwrap();
        assert_eq!((rate, start), (100.0, 10));
        let order: Vec<(&str, u32)> = steps.iter().map(|s| (s.sample.as_str(), s.runner)).collect();
        assert_eq!(order, [("a.wav", 0), ("c.wav", 1), ("b.wav", 0), ("d.wav", 0)]);
        let at = [100, 150, 200, 3000];
        // a is cut by b, not by the other runner's c; c and d play out.
        assert_eq!(cut_offs(&steps, &at), [Some(200), None, Some(3000), None]);
    }
}

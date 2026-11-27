// What every project keeps true; a file breaking it is refused when read, and
// the edits' tests check it after each change.

use super::{Project, MAX_VOLUME, SPEED_RANGE};
use crate::time::Time;
use std::collections::{HashMap, HashSet};

impl Project {
    /// Video tracks first (at least one), then sound, then titles; clips
    /// sorted, on a track that fits their media, inside it, not overlapping, ids
    /// unique; crossfades with room; linked clips at least two, each on its own track.
    pub fn check(&self) -> Result<(), String> {
        if self.video_tracks() == 0 || self.tracks.windows(2).any(|w| w[0].kind > w[1].kind) {
            return Err("the tracks should be video, then sound, then titles".into());
        }
        if let Some((a, b)) = self.range {
            if a < Time::ZERO || b <= a {
                return Err("the range to export is empty or before the start".into());
            }
        }
        let mut ids = HashSet::new();
        let mut links: HashMap<u32, Vec<usize>> = HashMap::new();
        for (t, tr) in self.tracks.iter().enumerate() {
            for (k, c) in tr.clips.iter().enumerate() {
                let m =
                    self.media(c.media).ok_or(format!("clip {} uses media {} it doesn't have", c.id.0, c.media.0))?;
                let (lo, hi) = SPEED_RANGE;
                let ok = |v: f64| (lo..=hi).contains(&v);
                let sp = &c.speed;
                if !ok(sp.value) || !sp.keys.iter().all(|&(_, v)| ok(v)) || sp.keys.windows(2).any(|w| w[0].0 >= w[1].0)
                {
                    return Err(format!("clip {} has a speed out of range or keys out of order", c.id.0));
                }
                if c.len <= Time::ZERO || c.from < Time::ZERO || c.source_end() > m.duration || c.at < Time::ZERO {
                    return Err(format!("clip {} is outside its media or the timeline", c.id.0));
                }
                if c.volume > MAX_VOLUME
                    || c.fade_in < Time::ZERO
                    || c.fade_out < Time::ZERO
                    || c.fade_in + c.fade_out > c.len
                {
                    return Err(format!("clip {} has a volume or fades out of range", c.id.0));
                }
                c.placement.check().map_err(|e| format!("clip {}: {e}", c.id.0))?;
                if !Project::fits(tr.kind, m) {
                    return Err(format!("clip {} is on the wrong kind of track", c.id.0));
                }
                if c.crossfade != Time::ZERO {
                    let (lead, tail) = self.halves(c.crossfade);
                    let prev = (k > 0).then(|| &tr.clips[k - 1]).filter(|b| b.end() == c.at);
                    // Each shows its file past the cut: the clip after before its start, the one before after its end.
                    let room = prev.and_then(|b| {
                        let past_end = b.source(b.end() + tail) <= self.media(b.media)?.duration;
                        let (_, prev_tail) = self.halves(b.crossfade);
                        let before_start = c.source(c.at - lead) >= Time::ZERO;
                        Some(before_start && past_end && lead + prev_tail <= b.len && tail <= c.len)
                    });
                    if c.crossfade < Time::ZERO || room != Some(true) {
                        return Err(format!("clip {} has a crossfade without room for it", c.id.0));
                    }
                }
                if k > 0 && tr.clips[k - 1].end() > c.at {
                    return Err(format!("clip {} overlaps the one before it", c.id.0));
                }
                if !ids.insert(c.id) {
                    return Err(format!("clip id {} is used twice", c.id.0));
                }
                if let Some(g) = c.link {
                    links.entry(g).or_default().push(t);
                }
            }
        }
        for (g, tracks) in links {
            let distinct: HashSet<&usize> = tracks.iter().collect();
            if tracks.len() < 2 || distinct.len() != tracks.len() {
                return Err(format!("link {g} should tie two or more clips, each on its own track"));
            }
        }
        Ok(())
    }
}

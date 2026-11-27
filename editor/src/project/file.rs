// The project file: versioned JSON, times in whole flicks. Read once and checked
// here; the rest of the editor trusts a loaded project.

use super::{
    Clip, ClipId, Colour, Grade, Keyed, Look, Media, MediaId, Origin, Placement, Project, Setting, Title, Track,
    TrackKind, Wheel,
};
use crate::time::{Rate, Time};
use serde_json::{json, Value};
use srl_runner::overlay::{Overlays, Which};
use std::path::{Path, PathBuf};

/// 2: sound tracks, a clip's volume and fades, media without pictures.
/// 3: titles (media with a `title`, a "text" track), crossfades.
/// 4: more video tracks (the first at the back), a clip's x, y, size and
/// opacity: a number, or keys `[[time in its file, value], ...]`.
/// 5: a video file's sound is a clip of its own on a sound track, `link`ed to
/// its picture (clips with the same `link` number go together); any number of
/// sound tracks. Older files get their sound clips when read (upgrade.rs).
/// 6: a clip's `speed` in percent: a number, or keys as placement's (absent: 100).
/// 7: a video clip's `colour`: `{"brightness": 10, "shadows": 30, ..., "wheels":
/// {"shadows": [x, y], ...}}`, whole percents from -100 to 100, only those not
/// 0 (absent: no change).
/// 8: a title may sit on a video track; `range`: `[from, to]`, the part to
/// export (absent: all of it).
/// 9: keys move on smooth curves; a clip's `"straight": true` keeps straight
/// lines (older files' clips with keys get it, so they move as they did).
/// 10: a video clip's `look`: `{"glow": 40, "vignette": 30, ..., "ratio": 2.39}`,
/// whole percents, only those not at their default (absent: none; `look.rs`).
pub const VERSION: u64 = 10;

/// A title as JSON: its text and the overlays' style fields (font, size, colour, ...).
pub fn title_json(t: &Title) -> Value {
    let mut v = t.style.to_json(Which::Speed);
    let o = v.as_object_mut().expect("an object");
    o.remove("style");
    o.insert("text".into(), json!(t.text));
    v
}

/// A clip's colour: the sliders not at 0 by name, and `wheels` (those off
/// the centre, `[x, y]` in percent of the radius).
fn colour_json(c: &Colour) -> Value {
    let set = Grade::ALL.iter().filter(|&&g| c.get(g) != 0);
    let mut v: serde_json::Map<String, Value> = set.map(|&g| (g.name().to_string(), json!(c.get(g)))).collect();
    let wheels: serde_json::Map<String, Value> = Wheel::ALL
        .iter()
        .filter(|&&w| c.wheel(w) != [0, 0])
        .map(|&w| (w.name().to_string(), json!(c.wheel(w))))
        .collect();
    if !wheels.is_empty() {
        v.insert("wheels".into(), Value::Object(wheels));
    }
    Value::Object(v)
}

/// A clip's colour: absent, or as `colour_json` writes it.
fn colour_from(c: &Value) -> Result<Colour, String> {
    let mut out = Colour::default();
    let Some(v) = c.get("colour") else { return Ok(out) };
    let o = v.as_object().ok_or("colour is not an object")?;
    let percent = |name: &str, v: &Value| {
        v.as_i64()
            .filter(|n| n.abs() <= Colour::LIMIT as i64)
            .ok_or(format!("{name} is not a whole number from -100 to 100"))
    };
    for (name, v) in o {
        if name == "wheels" {
            for (wn, p) in v.as_object().ok_or("wheels is not an object")? {
                let w = Wheel::ALL.into_iter().find(|w| w.name() == wn).ok_or(format!("unknown colour wheel {wn}"))?;
                let [x, y] = p.as_array().map(|a| a.as_slice()).unwrap_or_default() else {
                    return Err(format!("the {wn} wheel is not [x, y]"));
                };
                out.set_wheel(w, percent(wn, x)? as i32, percent(wn, y)? as i32);
            }
            continue;
        }
        let g = Grade::ALL.into_iter().find(|g| g.name() == name).ok_or(format!("unknown colour setting {name}"))?;
        let (lo, hi) = g.range();
        let n = v.as_i64().filter(|n| (lo as i64..=hi as i64).contains(n));
        out.set(g, n.ok_or(format!("{name} is not a whole number from {lo} to {hi}"))? as i32);
    }
    Ok(out)
}

/// A setting that can have keys: absent (`default`), a number, or keys `[[time, value], ...]`.
fn keyed_from(c: &Value, name: &str, default: f64) -> Result<Keyed, String> {
    Ok(match c.get(name) {
        None => Keyed::fixed(default),
        Some(Value::Array(keys)) => {
            let key = |k: &Value| Some((Time(k.get(0)?.as_i64()?), k.get(1)?.as_f64()?));
            let keys: Option<Vec<_>> = keys.iter().map(key).collect();
            Keyed { value: default, keys: keys.ok_or(format!("{name} keys should be [time, value] pairs"))? }
        }
        Some(v) => Keyed::fixed(v.as_f64().ok_or(format!("{name} is not a number"))?),
    })
}

/// The other way: nothing when it is `default` without keys.
fn keyed_json(v: &mut Value, name: &str, k: &Keyed, default: f64) {
    if !k.keys.is_empty() {
        v[name] = json!(k.keys.iter().map(|&(t, x)| json!([t.0, x])).collect::<Vec<_>>());
    } else if k.value != default {
        v[name] = json!(k.value);
    }
}

/// A clip's x, y, size and opacity, and whether its keys move in straight lines.
fn placement_from(c: &Value, version: u64) -> Result<Placement, String> {
    let mut p = Placement::default();
    for s in Setting::ALL {
        *p.get_mut(s) = keyed_from(c, s.name(), s.default_value())?;
    }
    p.straight = match &c["straight"] {
        Value::Null => version < 9 && p.has_keys(),
        v => v.as_bool().ok_or("a clip's \"straight\" should be true or false")?,
    };
    Ok(p)
}

fn title_from(v: &Value) -> Result<Title, String> {
    let mut fields = v.as_object().ok_or("a title should be an object")?.clone();
    let text = fields.remove("text").and_then(|t| t.as_str().map(String::from)).ok_or("a title without its text")?;
    // The overlays' own reading, so a title takes exactly what an overlay does.
    let o = Overlays::from_json(&json!({ "speed": fields })).map_err(|e| format!("a title's look: {e}"))?;
    Ok(Title { text, style: o.speed.expect("asked for") })
}

pub fn to_json(p: &Project) -> Value {
    let media: Vec<Value> = p
        .media
        .iter()
        .map(|m| {
            let mut v = json!({
                "id": m.id.0, "path": m.path, "duration": m.duration.0, "rate": m.rate.label(),
                "width": m.width, "height": m.height, "video": m.video, "audio": m.audio,
            });
            if let Some(o) = &m.origin {
                v["origin"] = json!({ "recording": o.recording, "start": o.start, "end": o.end, "job": o.job });
            }
            if let Some(t) = &m.title {
                v["title"] = title_json(t);
            }
            v
        })
        .collect();
    let tracks: Vec<Value> = p
        .tracks
        .iter()
        .map(|t| {
            let clips: Vec<Value> = t
                .clips
                .iter()
                .map(|c| {
                    let mut v =
                        json!({ "id": c.id.0, "media": c.media.0, "from": c.from.0, "len": c.len.0, "at": c.at.0 });
                    if c.volume != 100 {
                        v["volume"] = json!(c.volume);
                    }
                    if c.fade_in > Time::ZERO {
                        v["fade_in"] = json!(c.fade_in.0);
                    }
                    if c.fade_out > Time::ZERO {
                        v["fade_out"] = json!(c.fade_out.0);
                    }
                    if c.crossfade > Time::ZERO {
                        v["crossfade"] = json!(c.crossfade.0);
                    }
                    if let Some(g) = c.link {
                        v["link"] = json!(g);
                    }
                    for s in Setting::ALL {
                        keyed_json(&mut v, s.name(), c.placement.get(s), s.default_value());
                    }
                    if c.placement.straight {
                        v["straight"] = json!(true);
                    }
                    keyed_json(&mut v, "speed", &c.speed, 100.0);
                    if !c.colour.is_neutral() {
                        v["colour"] = colour_json(&c.colour);
                    }
                    if !c.look.is_neutral() {
                        v["look"] = c.look.to_json();
                    }
                    v
                })
                .collect();
            let kind = match t.kind {
                TrackKind::Video => "video",
                TrackKind::Audio => "audio",
                TrackKind::Text => "text",
            };
            json!({ "kind": kind, "clips": clips })
        })
        .collect();
    let mut v = json!({
        "version": VERSION, "name": p.name, "rate": p.rate.label(), "width": p.width, "height": p.height,
        "next_id": p.next_id, "media": media, "tracks": tracks,
    });
    if let Some((a, b)) = p.range {
        v["range"] = json!([a.0, b.0]);
    }
    v
}

pub fn from_json(v: &Value) -> Result<Project, String> {
    let version = v["version"].as_u64().ok_or("not a project file (no version)")?;
    if version > VERSION {
        return Err(format!("made by a newer app (version {version})"));
    }
    let int = |v: &Value, k: &str| v[k].as_i64().ok_or(format!("{k} is missing or not a whole number"));
    let size = |v: &Value, k: &str| {
        v[k].as_u64().filter(|&n| n > 0 && n <= 16384).map(|n| n as u32).ok_or(format!("{k} is not a picture size"))
    };
    let opt_time = |v: &Value, k: &str| match v.get(k) {
        None => Ok(Time::ZERO),
        Some(x) => x.as_i64().map(Time).ok_or(format!("{k} is not a whole number")),
    };
    let rate = |v: &Value| v["rate"].as_str().and_then(Rate::parse).ok_or("rate is not a frame rate".to_string());
    let mut media = vec![];
    for m in v["media"].as_array().ok_or("no media list")? {
        let origin = match m.get("origin") {
            Some(o) => Some(Origin {
                recording: PathBuf::from(o["recording"].as_str().ok_or("origin without its recording")?),
                start: o["start"].as_f64().unwrap_or(0.0),
                end: o["end"].as_f64().unwrap_or(0.0),
                job: o["job"].clone(),
            }),
            None => None,
        };
        media.push(Media {
            id: MediaId(int(m, "id")? as u32),
            path: PathBuf::from(m["path"].as_str().ok_or("media without a path")?),
            duration: Time(int(m, "duration")?),
            rate: rate(m)?,
            video: m["video"].as_bool().unwrap_or(true),
            width: if m["video"].as_bool() == Some(false) { 0 } else { size(m, "width")? },
            height: if m["video"].as_bool() == Some(false) { 0 } else { size(m, "height")? },
            audio: m["audio"].as_bool().unwrap_or(false),
            origin,
            title: m.get("title").map(title_from).transpose()?,
        });
    }
    let mut tracks = vec![];
    for t in v["tracks"].as_array().ok_or("no track list")? {
        let kind = match t["kind"].as_str() {
            Some("video") => TrackKind::Video,
            Some("audio") => TrackKind::Audio,
            Some("text") => TrackKind::Text,
            _ => return Err(format!("unknown track kind {}", t["kind"])),
        };
        let mut clips = vec![];
        for c in t["clips"].as_array().ok_or("a track without clips")? {
            let volume = c.get("volume").map(|v| v.as_u64().ok_or("volume is not a whole number")).transpose()?;
            let link = c.get("link").map(|v| v.as_u64().ok_or("link is not a whole number")).transpose()?;
            clips.push(Clip {
                link: link.map(|g| g.min(u32::MAX as u64) as u32),
                volume: volume.unwrap_or(100).min(u16::MAX as u64) as u16,
                fade_in: opt_time(c, "fade_in")?,
                fade_out: opt_time(c, "fade_out")?,
                crossfade: opt_time(c, "crossfade")?,
                placement: placement_from(c, version)?,
                speed: keyed_from(c, "speed", 100.0)?,
                colour: colour_from(c)?,
                look: Look::from_json(c.get("look"))?,
                ..Clip::new(
                    ClipId(int(c, "id")? as u32),
                    MediaId(int(c, "media")? as u32),
                    Time(int(c, "from")?),
                    Time(int(c, "len")?),
                    Time(int(c, "at")?),
                )
            });
        }
        tracks.push(Track { kind, clips });
    }
    // Version 1 had only the video track.
    if tracks.first().is_none_or(|t| t.kind != TrackKind::Video) {
        tracks.insert(0, Track { kind: TrackKind::Video, clips: vec![] });
    }
    for kind in [TrackKind::Audio, TrackKind::Text] {
        if !tracks.iter().any(|t| t.kind == kind) {
            tracks.push(Track { kind, clips: vec![] });
        }
    }
    let used = media
        .iter()
        .map(|m| m.id.0)
        .chain(tracks.iter().flat_map(|t| t.clips.iter()).flat_map(|c| [Some(c.id.0), c.link]).flatten());
    let mut p = Project {
        name: v["name"].as_str().unwrap_or("Project").to_string(),
        rate: rate(v)?,
        width: size(v, "width")?,
        height: size(v, "height")?,
        next_id: (int(v, "next_id")? as u32).max(used.max().unwrap_or(0) + 1),
        media,
        tracks,
        range: match v.get("range") {
            None => None,
            Some(r) => match (r[0].as_i64(), r[1].as_i64()) {
                (Some(a), Some(b)) => Some((Time(a), Time(b))),
                _ => return Err("range is not [from, to]".into()),
            },
        },
    };
    if version < 5 {
        super::upgrade::sound_of_videos(&mut p);
    }
    p.check()?;
    Ok(p)
}

pub fn load(path: &Path) -> Result<Project, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("can't read {}: {e}", path.display()))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("{} isn't JSON: {e}", path.display()))?;
    from_json(&v).map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes through a temporary file and a rename: a crash leaves the old file or the new one.
pub fn save(p: &Project, path: &Path) -> std::io::Result<()> {
    srl_runner::session::write_atomic(path, serde_json::to_string_pretty(&to_json(p)).unwrap().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit;
    use crate::project::tests::media;

    #[test]
    fn round_trip() {
        let mut p = Project::new("Run edit");
        let mut m = media("a", 10.0);
        m.origin =
            Some(Origin { recording: "/r/x.replay".into(), start: 1.5, end: 9.0, job: json!({ "exposure": 0.5 }) });
        let a = p.add_media(m);
        edit::add(&mut p, a, None);
        edit::add(&mut p, a, None);
        edit::split(&mut p, Time::from_secs(4.0));
        let id = p.tracks[0].clips[1].id;
        edit::set_volume(&mut p, id, 150);
        edit::set_fades(&mut p, id, Time::from_secs(0.5), Time::from_secs(1.0));
        let song = p.add_media(crate::project::tests::music("song", 20.0));
        edit::add(&mut p, song, None);
        let last = p.tracks[0].clips[2].id;
        edit::set_crossfade(&mut p, last, Time::from_secs(0.5));
        let mut title = Title::new("Run of the week\nbhop_example");
        title.style.color = [0xf0, 0xa6, 0x3a];
        title.style.size = 1.5;
        let t = edit::add_title(&mut p, title, Time::from_secs(1.0), Time::from_secs(3.0)).unwrap();
        assert!(p.tracks[0].clips[2].crossfade > Time::ZERO);
        // A second video track with a clip half the size, sliding right and fading.
        let pip = p.tracks[0].clips[0].id;
        edit::move_to_track(&mut p, pip, 1, Time::from_secs(0.5));
        edit::set_setting(&mut p, pip, Setting::Size, Time::ZERO, 0.5);
        edit::toggle_key(&mut p, pip, Setting::X, Time::from_secs(1.0));
        edit::set_setting(&mut p, pip, Setting::X, Time::from_secs(2.0), 0.25);
        edit::toggle_key(&mut p, t, Setting::Opacity, Time::from_secs(2.0));
        // Music at 150 %, the picture in front ramping from 100 % to 50 %.
        let music = p.tracks.iter().flat_map(|t| &t.clips).find(|c| c.media == song).unwrap().id;
        edit::set_speed(&mut p, music, Time::ZERO, 150.0);
        edit::toggle_speed_key(&mut p, pip, Time::from_secs(0.5));
        edit::set_speed(&mut p, pip, Time::from_secs(1.0), 50.0);
        assert_eq!(p.clip(pip).unwrap().speed.keys.len(), 2);
        assert_eq!(p.video_tracks(), 2);
        edit::set_range(&mut p, Some((Time::from_secs(1.0), Time::from_secs(3.0))));
        let back = from_json(&to_json(&p)).unwrap();
        assert_eq!(back, p);
    }

    #[test]
    fn older_keys_stay_straight() {
        let mut p = Project::new("old");
        let a = p.add_media(media("a", 10.0));
        let b = p.add_media(media("b", 10.0));
        let (ka, kb) = (edit::add(&mut p, a, None).unwrap(), edit::add(&mut p, b, None).unwrap());
        edit::toggle_key(&mut p, ka, Setting::Size, Time::from_secs(1.0));
        let mut v = to_json(&p);
        assert!(v["tracks"][0]["clips"][0].get("straight").is_none(), "new keys are smooth");
        v["version"] = json!(8);
        let old = from_json(&v).unwrap();
        assert!(old.clip(ka).unwrap().placement.straight, "keys from before move as they did");
        assert!(!old.clip(kb).unwrap().placement.straight, "a clip without keys stays plain");
        assert!(edit::set_smooth(&mut p, ka, false));
        assert_eq!(from_json(&to_json(&p)).unwrap(), p);
    }

    #[test]
    fn reads_version_1() {
        let mut p = Project::new("old");
        let a = p.add_media(media("a", 10.0));
        let pic = edit::add(&mut p, a, None).unwrap();
        let mut v = to_json(&p);
        v["version"] = json!(1);
        v["tracks"].as_array_mut().unwrap().truncate(1);
        v["tracks"][0]["clips"][0].as_object_mut().unwrap().remove("link");
        v["media"][0].as_object_mut().unwrap().remove("video");
        let back = from_json(&v).unwrap();
        // Its sound became a linked clip on a sound track; no empty music track.
        let kinds: Vec<TrackKind> = back.tracks.iter().map(|t| t.kind).collect();
        assert_eq!(kinds, [TrackKind::Video, TrackKind::Audio, TrackKind::Text]);
        assert_eq!(back.group(pic).len(), 2);
        assert_eq!(back.tracks[1].clips[0].at, back.tracks[0].clips[0].at);
    }

    /// An E4 project: two video tracks, a clip with volume and fades, a crossfade, music.
    #[test]
    fn reads_version_4_and_gives_videos_their_sound() {
        let secs = |x: f64| Time::from_secs(x).0;
        let v = json!({
            "version": 4, "name": "e4", "rate": "60", "width": 1920, "height": 1080, "next_id": 10,
            "media": [
                { "id": 1, "path": "/v/a.mkv", "duration": secs(10.0), "rate": "60", "width": 1920, "height": 1080,
                  "video": true, "audio": true },
                { "id": 2, "path": "/v/silent.mkv", "duration": secs(10.0), "rate": "60", "width": 1920, "height": 1080,
                  "video": true, "audio": false },
                { "id": 3, "path": "/m/song.mp3", "duration": secs(30.0), "rate": "60", "width": 0, "height": 0,
                  "video": false, "audio": true },
            ],
            "tracks": [
                { "kind": "video", "clips": [
                    { "id": 4, "media": 1, "from": 0, "len": secs(4.0), "at": 0, "volume": 50, "fade_in": secs(1.0) },
                    { "id": 5, "media": 1, "from": secs(5.0), "len": secs(4.0), "at": secs(4.0), "crossfade": secs(1.0) },
                    { "id": 6, "media": 2, "from": 0, "len": secs(2.0), "at": secs(8.0) },
                ]},
                { "kind": "video", "clips": [
                    { "id": 7, "media": 1, "from": 0, "len": secs(2.0), "at": secs(1.0), "size": 0.5 },
                ]},
                { "kind": "audio", "clips": [ { "id": 8, "media": 3, "from": 0, "len": secs(30.0), "at": 0 } ] },
                { "kind": "text", "clips": [] },
            ],
        });
        let p = from_json(&v).unwrap();
        let kinds: Vec<TrackKind> = p.tracks.iter().map(|t| t.kind).collect();
        use TrackKind::{Audio, Text, Video};
        assert_eq!(kinds, [Video, Video, Audio, Audio, Audio, Text], "a sound track per video track, then the music");
        let (pics, sounds) = (&p.tracks[0].clips, &p.tracks[2].clips);
        assert_eq!(sounds.len(), 2, "the silent clip has no sound clip");
        for (pic, snd) in pics.iter().zip(sounds) {
            assert_eq!((snd.at, snd.from, snd.len, snd.media), (pic.at, pic.from, pic.len, pic.media));
            assert!(pic.link.is_some() && pic.link == snd.link);
        }
        // The volume moved to the sound; fades and the crossfade are on both.
        assert_eq!((pics[0].volume, sounds[0].volume), (100, 50));
        assert_eq!((pics[0].fade_in, sounds[0].fade_in), (Time::from_secs(1.0), Time::from_secs(1.0)));
        assert_eq!((pics[1].crossfade, sounds[1].crossfade), (Time::from_secs(1.0), Time::from_secs(1.0)));
        assert_eq!(p.tracks[3].clips[0].at, Time::from_secs(1.0), "the picture in front has its own sound track");
        assert_eq!(p.tracks[1].clips[0].placement.size.value, 0.5);
        assert_eq!(p.tracks[4].clips[0].media, MediaId(3));
        assert!(p.tracks.iter().flat_map(|t| &t.clips).all(|c| c.plain()), "older files play at 100 %");
        // And it is saved as the newest version and read back the same.
        assert_eq!(from_json(&to_json(&p)).unwrap(), p);
    }

    #[test]
    fn refuses_newer_and_broken() {
        let mut v = to_json(&Project::new("x"));
        v["version"] = json!(VERSION + 1);
        assert!(from_json(&v).unwrap_err().contains("newer"));
        let mut p = Project::new("x");
        let a = p.add_media(media("a", 10.0));
        edit::add(&mut p, a, None);
        let mut v = to_json(&p);
        v["tracks"][0]["clips"][0]["len"] = json!(Time::from_secs(11.0).0);
        assert!(from_json(&v).is_err(), "longer than its media");
        let mut v = to_json(&p);
        v["rate"] = json!("fast");
        assert!(from_json(&v).is_err());
        let mut v = to_json(&p);
        v["tracks"][0]["clips"][0]["crossfade"] = json!(Time::from_secs(1.0).0);
        assert!(from_json(&v).unwrap_err().contains("crossfade"), "the first clip has nothing before it");
    }
}

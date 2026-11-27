// A video clip's colour (project/colour.rs) and look (project/look.rs): each
// set as a whole, from the sliders or a preset.

use crate::project::{Clip, ClipId, Colour, Look, Project, TrackKind};

/// A video track's clip (only those have colour and a look), changed by `f`; true if it changed.
fn video_clip(p: &mut Project, id: ClipId, f: impl FnOnce(&mut Clip)) -> bool {
    let Some((t, k)) = p.find(id) else { return false };
    if p.tracks[t].kind != TrackKind::Video {
        return false;
    }
    let c = &mut p.tracks[t].clips[k];
    let before = c.clone();
    f(c);
    *c != before
}

/// Sets a clip's colour. True if it changed.
pub fn set_colour(p: &mut Project, id: ClipId, colour: Colour) -> bool {
    video_clip(p, id, |c| c.colour = colour)
}

/// Sets a clip's look effects. True if they changed.
pub fn set_look(p: &mut Project, id: ClipId, look: Look) -> bool {
    video_clip(p, id, |c| c.look = look)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{project, s};
    use super::super::*;
    use crate::project::{file, Colour, Grade};

    #[test]
    fn video_clips_only_kept_by_split_and_saved() {
        let (mut p, clips) = project(&[4.0]);
        let pic = clips[0];
        let sound = p.group(pic).into_iter().find(|&c| c != pic).expect("a video file's sound, linked");
        let warm = Colour::presets()[2].1.with_wheel(crate::project::Wheel::Midtones, 30, -40);
        assert!(set_colour(&mut p, pic, warm));
        assert!(!set_colour(&mut p, pic, warm), "the same again changes nothing");
        assert!(!set_colour(&mut p, sound, warm), "sound has no colour");
        assert!(p.clip(sound).unwrap().colour.is_neutral());
        let right = split(&mut p, s(2.0)).into_iter().find(|&c| p.find(c).unwrap().0 == 0).unwrap();
        assert_eq!(p.clip(right).unwrap().colour, warm, "both halves keep it");
        // Saved and read back the same; only the settings not 0 are written.
        let v = file::to_json(&p);
        let back = file::from_json(&v).unwrap();
        assert_eq!(back.clip(pic).unwrap().colour.get(Grade::Temperature), 35);
        assert_eq!(back, p);
        let written = &v["tracks"][0]["clips"][0]["colour"];
        assert_eq!(written.as_object().unwrap().len(), 3, "two sliders and the wheels: {written}");
        assert_eq!(written["wheels"]["midtones"], serde_json::json!([30, -40]));
        p.check().unwrap();
        // Without effects: no colour anywhere, everything else the same.
        let plain = p.without_effects();
        assert!(plain.tracks.iter().flat_map(|t| &t.clips).all(|c| c.colour.is_neutral()));
        let mut back = plain.clone();
        set_colour(&mut back, pic, warm);
        set_colour(&mut back, right, warm);
        assert_eq!(back, p);
    }

    #[test]
    fn a_look_kept_by_split_copy_undo_and_the_file() {
        use crate::project::{Effect, Look};
        let (mut p, clips) = project(&[4.0]);
        let pic = clips[0];
        let sound = p.group(pic).into_iter().find(|&c| c != pic).unwrap();
        let (_, colour, look) = Look::looks()[1];
        let before = p.clone();
        assert!(set_look(&mut p, pic, look) && set_colour(&mut p, pic, colour));
        assert!(!set_look(&mut p, sound, look), "sound has no look");
        assert_ne!(p, before);
        let right = split(&mut p, s(2.0)).into_iter().find(|&c| p.find(c).unwrap().0 == 0).unwrap();
        assert_eq!(p.clip(right).unwrap().look, look, "both halves keep it");
        // Saved and read back; only what differs from the default is written.
        let v = file::to_json(&p);
        assert_eq!(file::from_json(&v).unwrap(), p);
        let written = &v["tracks"][0]["clips"][0]["look"];
        assert_eq!(written["ratio"], serde_json::json!(2.39));
        assert!(written.get("glow_size").is_none(), "{written}");
        // Copied and pasted: the copy has it.
        let copied = copy(&p, &[pic]);
        let pasted = paste(&mut p, &copied, s(10.0));
        let pasted_pic = pasted.into_iter().find(|&c| p.find(c).unwrap().0 == 0).unwrap();
        assert_eq!(p.clip(pasted_pic).unwrap().look, look);
        // Without effects: none anywhere.
        assert!(p.without_effects().tracks.iter().flat_map(|t| &t.clips).all(|c| c.look.is_neutral()));
        // A thickness by hand drops the ratio; ratios and bars give their share.
        let l = look.with(Effect::Bars, 20);
        assert_eq!((l.ratio(), l.bars_share(1920, 1080)), (0, 0.2));
        assert!((look.bars_share(1920, 1080) - (1.0 - 1.7778 / 2.39)).abs() < 1e-3);
        assert_eq!(Look::default().with_ratio(150).bars_share(1920, 1080), 0.0, "taller than the picture: no bars");
        p.check().unwrap();
    }

    #[test]
    fn a_bad_look_is_refused() {
        let (p, _) = project(&[4.0]);
        let mut v = file::to_json(&p);
        for bad in [
            serde_json::json!({ "glow": -5 }),
            serde_json::json!({ "bars": 90 }),
            serde_json::json!({ "ratio": 9 }),
            serde_json::json!({ "sparkle": 1 }),
            serde_json::json!([1]),
        ] {
            v["tracks"][0]["clips"][0]["look"] = bad.clone();
            assert!(file::from_json(&v).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_bad_colour_is_refused() {
        let (p, _) = project(&[4.0]);
        let mut v = file::to_json(&p);
        v["tracks"][0]["clips"][0]["colour"] = serde_json::json!({ "brightness": 250 });
        assert!(file::from_json(&v).is_err());
        v["tracks"][0]["clips"][0]["colour"] = serde_json::json!({ "shadows": 150 });
        assert!(file::from_json(&v).is_err());
        v["tracks"][0]["clips"][0]["colour"] = serde_json::json!({ "glow": 10 });
        assert!(file::from_json(&v).is_err());
        v["tracks"][0]["clips"][0]["colour"] = serde_json::json!({ "wheels": { "midtones": [10] } });
        assert!(file::from_json(&v).is_err());
    }
}

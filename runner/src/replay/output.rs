// A replay render's files, put together from what the game wrote: the frame hashes or the video with the engine's wav and the mixed footsteps.

use crate::error::{Kind, RenderError, Result};
use crate::game::install::{find_any_case, find_install, tool};
use crate::game::mux::mux;
use crate::game::profile::CSS;
use crate::overlay::feed::Feeds;
use crate::replay::render::{stem, with_suffix, ReplayPlan};
use crate::replay::steps::{mix, Sounds, GAIN};
use crate::session::Session;
use crate::settings::Settings;
use crate::Rendered;
use std::path::Path;

/// Runs while the game quits: everything it wrote is complete by now (the
/// wav ends at endmovie, the steps file at the arm, the video when the layer's
/// encoder is done).
pub fn put_together(
    s: &mut Session,
    plan: &ReplayPlan,
    settings: &Settings,
    feeds: Feeds,
    encoder: Option<String>,
    steps_in_game: bool,
) -> Result<Rendered> {
    let out = &plan.out;
    let stem = stem(out);
    let game_dir = s.lab.game_dir(&CSS);
    let steps_file = game_dir.join("srlsteps.txt");
    let video = with_suffix(&stem, ".video.mkv");
    let wav = find_any_case(&game_dir, "srlmovie.wav")
        .ok_or_else(|| RenderError::new(Kind::Audio, "the engine wrote no wav"))?;
    let copy = |from: &Path, to: &Path| {
        std::fs::copy(from, to).map(|_| ()).map_err(|e| RenderError::io(Kind::Audio, "copying the audio", e))
    };
    let mut files;
    if settings.hash {
        let md5 = with_suffix(&stem, ".md5");
        std::fs::rename(&video, &md5)
            .or_else(|_| std::fs::copy(&video, &md5).and_then(|_| std::fs::remove_file(&video)))
            .map_err(|e| RenderError::io(Kind::Game, "the frame hashes", e))?;
        copy(&wav, &with_suffix(&stem, ".wav"))?;
        files = vec![md5, with_suffix(&stem, ".wav")];
        if steps_file.exists() {
            copy(&steps_file, &with_suffix(&stem, ".steps.txt"))?;
            files.push(with_suffix(&stem, ".steps.txt"));
        }
        if settings.lossless {
            files.push(with_suffix(&stem, ".ll.mkv"));
        }
        files.extend(feeds.finish(s)?);
        s.say(format!("wrote {0}.md5 and {0}.wav", stem.display()));
        return Ok(Rendered { files, frames: plan.frames, encoder });
    }
    // Audio: the engine's wav with the footsteps mixed in (or the footsteps
    // alone, without map_sound), cut to the video's length.
    copy(&wav, &with_suffix(&stem, ".engine.wav"))?;
    files = vec![out.clone(), with_suffix(&stem, ".wav"), with_suffix(&stem, ".engine.wav")];
    if !steps_in_game {
        let bsp = game_dir.join("maps").join(format!("{}.bsp", plan.map));
        let mut sounds = Sounds::new(&bsp, &game_dir, &find_install(&CSS)?, tool(&s.lab, "ffmpeg"));
        let mixed = mix(&steps_file, &wav, &with_suffix(&stem, ".wav"), &mut sounds, GAIN, 0.0, settings.map_sound);
        for m in std::mem::take(&mut sounds.missing) {
            s.say(format!("mix_steps: {m}"));
        }
        match mixed {
            Ok(msg) => s.say(msg),
            Err(e) => {
                s.say(format!("mix_steps: {e}"));
                return Err(RenderError::new(Kind::Audio, "mixing the footsteps failed"));
            }
        }
        copy(&steps_file, &with_suffix(&stem, ".steps.txt"))?;
        files.push(with_suffix(&stem, ".steps.txt"));
    } else {
        copy(&wav, &with_suffix(&stem, ".wav"))?;
    }
    crate::camera::stretch_sound(s, settings, &with_suffix(&stem, ".wav"), plan.frames, plan.seconds)?;
    mux(s, &video, &with_suffix(&stem, ".wav"), out, settings.audio_delay_ms)?;
    files.extend(feeds.finish(s)?);
    s.say(format!("wrote {}", out.display()));
    Ok(Rendered { files, frames: plan.frames, encoder })
}

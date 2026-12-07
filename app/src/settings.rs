// Settings: the defaults, and per video the fields it changed (one bit per field).

use crate::overlays::default_overlay;
use crate::queue::refresh;
use crate::queue::APP;
use crate::toast::toast;
use crate::AppWindow;
use crate::Settings;
use crate::StateOf;
use slint::ComponentHandle;
use srl_runner::overlay::Which;
macro_rules! for_fields {
    ($m:ident) => {
        // One bit per setting; an overlay's whole style shares one bit, an effect's switch and strength one too.
        $m!(blur_on 0, samples 1, exposure 2, hud 3, viewmodel 4, chat 5, width 6, height 6, fps 7, format 8,
            overlay_output 9, speed 10, keys 11, timer 12, detail 13, edges 14, custom 15, out_folder 16, hdr 17, ao 18,
            dof 19, dof_strength 19, dof_focus 20, haze 21, haze_density 21, haze_start 22, haze_colour 23,
            shafts 24, shafts_strength 24, shafts_length 25, shafts_colour 26, ten_bit 27, blur_aa 28, soft_shutter 29,
            bounce 30, bounce_strength 30, weapon 31, player_model 31, map_sound 32,
            fall_damage 33, ghost_alpha 34, ghost_sound 35, ghost_vanish 36, gap 37,
            trails 38, trails_speed 38, trails_behind 38, trails_ahead 38, trails_width 38, trails_glow 38,
            trails_fade 38, trails_jumps 38, tags 39, colour 40, weapon_fire 41,
            weather 42, snow 42, snow_build 42, snow_from 42, overcast 42, falling 42,
            falling_amount 42, wind 42, wind_dir 42, lights 42, haze_sky 43, haze_skybox 44)
    };
}

/// The weapons a CS:S replay's player can hold, as the runner's `weapon` names
/// them, in the order of the Weapon list (ui/settings.slint); "" the bot's knife.
pub(crate) const WEAPONS: [&str; 14] = [
    "",
    "knife",
    "usp",
    "glock",
    "deagle",
    "p228",
    "elite",
    "fiveseven",
    "m4a1",
    "ak47",
    "awp",
    "scout",
    "mp5navy",
    "p90",
];

pub(crate) fn default_settings() -> Settings {
    // The reference look: 64 samples at exposure 0.25, no HUD, no weapon.
    // Overlays in the Play font (SourceJump's).
    let mut s = Settings {
        blur_on: true,
        samples: 64,
        exposure: 0.25,
        hud: false,
        viewmodel: false,
        chat: false,
        // The game's most detailed picture for the render (the
        // best by default, since most people don't know which settings make a
        // video look good); Fast draws simple round shadows, about 6% quicker.
        detail: 0,
        // Smooth edges, the game's MSAA: 4x (8x is a choice).
        edges: 1,
        // Smoother edges from the blur (each blended frame shifted a fraction of
        // a pixel): off unless chosen.
        blur_aa: false,
        // Motion blur's streaks fading out at their ends: off unless chosen.
        soft_shutter: false,
        // The game's HDR lighting: a switch, on by default.
        hdr: true,
        // Ambient occlusion from the game's depth: off unless chosen (slower renders).
        ao: false,
        // Depth of field and distance haze, from the game's depth too: off unless chosen.
        dof: false,
        dof_strength: 2.0,
        dof_focus: 0.0,
        haze: false,
        haze_density: 0.3,
        haze_start: 0.0,
        haze_colour: crate::look::AUTO,
        // Clear above the horizon, as on a hazy day; falling snow sets it to all of the sky.
        haze_sky: 0.0,
        // The map's 3D skybox far off in the haze, still showing (the runner's default).
        haze_skybox: 0.25,
        // Light shafts, from the depth and the map's sun: off unless chosen.
        shafts: false,
        shafts_strength: 1.5,
        shafts_length: 0.5,
        shafts_colour: crate::look::AUTO,
        // Bounced light, from the depth: off unless chosen.
        bounce: false,
        bounce_strength: 1.0,
        // Weather, from the depth and the map's open-sky grid: off unless chosen.
        weather: false,
        snow: 0.6,
        snow_build: false,
        snow_from: 0.1,
        overcast: 1.0,
        falling: 0,
        falling_amount: 1.0,
        wind: 0.0,
        wind_dir: 0.0,
        lights: 0.0,
        // The bot's knife, never swung, as before the choice (srl_render.cfg's bot_knives_only).
        weapon: 0,
        // Held only: some replays hold attack the whole run, which would fire nonstop.
        weapon_fire: false,
        // The followed player's own model.
        player_model: Default::default(),
        // A replay's sound: the map's own (music, ambience) under the footsteps.
        map_sound: true,
        // On: hard landings sound as they would without godmode; a switch.
        fall_damage: true,
        // A race's others: see-through (the runner's default), silent, standing where they finished.
        ghost_alpha: srl_runner::replay::race::GHOST_ALPHA as i32,
        ghost_sound: false,
        ghost_vanish: false,
        width: 1920,
        height: 1080,
        fps: 60,
        format: 0,
        // 8 bits per colour unless chosen: 10 needs HEVC, which not every editor reads.
        ten_bit: false,
        overlay_output: 0,
        speed: default_overlay(Which::Speed),
        keys: default_overlay(Which::Keys),
        timer: default_overlay(Which::Timer),
        gap: default_overlay(Which::Gap),
        tags: default_overlay(Which::Tags),
        custom: Default::default(),
        colour: Default::default(),
        out_folder: Default::default(),
        // Path trails: off; when on, the runner's defaults.
        ..Default::default()
    };
    crate::trails::write(&mut s, None);
    s
}

pub(crate) fn effective(d: &Settings, o: &Settings, mask: u64) -> Settings {
    let mut e = d.clone();
    macro_rules! m {
        ($($f:ident $b:expr),*) => { $( if mask & (1 << $b) != 0 { e.$f = o.$f.clone(); } )* };
    }
    for_fields!(m);
    e
}

/// Applies what the UI changed (new against what it showed) to this video, or
/// to the defaults.
pub(crate) fn apply_edit(
    new: &Settings,
    shown: &Settings,
    d: &mut Settings,
    o: &mut Settings,
    mask: &mut u64,
    to_defaults: bool,
) {
    macro_rules! m {
        ($($f:ident $b:expr),*) => { $(
            if new.$f != shown.$f {
                if to_defaults {
                    d.$f = new.$f.clone();
                } else {
                    o.$f = new.$f.clone();
                    *mask |= 1 << $b;
                }
            }
        )* };
    }
    for_fields!(m);
}

/// Drops the bits of fields that equal the defaults again (a group of fields
/// shares a bit, e.g. an overlay's x and y).
pub(crate) fn tidy_mask(d: &Settings, o: &Settings, mask: &mut u64) {
    let mut differs: u64 = 0;
    macro_rules! m {
        ($($f:ident $b:expr),*) => { $( if o.$f != d.$f { differs |= 1 << $b; } )* };
    }
    for_fields!(m);
    *mask &= differs;
}

pub(crate) fn reset_bit(d: &Settings, o: &mut Settings, mask: &mut u64, bit: i32) {
    macro_rules! m {
        ($($f:ident $b:expr),*) => { $( if $b == bit { o.$f = d.$f.clone(); } )* };
    }
    for_fields!(m);
    *mask &= !(1u64 << bit);
}

/// Connects this part's callbacks in ui/state.slint.
pub(crate) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.state().on_edited({
        let weak = weak.clone();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            let new = ui.state().get_settings();
            APP.with(|a| {
                let mut a = a.borrow_mut();
                let a = &mut *a;
                match a.sel {
                    Some(i) if !a.scope_defaults => {
                        let it = &mut a.items[i];
                        let shown = effective(&a.defaults, &it.over, it.mask);
                        let mut d = a.defaults.clone();
                        apply_edit(&new, &shown, &mut d, &mut it.over, &mut it.mask, false);
                        tidy_mask(&a.defaults, &it.over, &mut it.mask);
                    }
                    _ => {
                        let shown = a.defaults.clone();
                        let (mut o, mut m) = (a.defaults.clone(), 0);
                        apply_edit(&new, &shown, &mut a.defaults, &mut o, &mut m, true);
                        let d = a.defaults.clone();
                        for it in a.items.iter_mut() {
                            tidy_mask(&d, &it.over, &mut it.mask);
                        }
                    }
                }
            });
            refresh(&ui);
        }
    });
    ui.state().on_reset_field({
        let weak = weak.clone();
        move |bit| {
            APP.with(|a| {
                let mut a = a.borrow_mut();
                let a = &mut *a;
                if let Some(i) = a.sel {
                    let it = &mut a.items[i];
                    reset_bit(&a.defaults, &mut it.over, &mut it.mask, bit);
                }
            });
            if let Some(ui) = weak.upgrade() {
                refresh(&ui);
            }
        }
    });
    ui.state().on_reset_all({
        let weak = weak.clone();
        move || {
            APP.with(|a| {
                let mut a = a.borrow_mut();
                let a = &mut *a;
                if let Some(i) = a.sel {
                    a.items[i].mask = 0;
                    a.items[i].over = a.defaults.clone();
                }
            });
            if let Some(ui) = weak.upgrade() {
                refresh(&ui);
            }
        }
    });
    ui.state().on_make_default({
        let weak = weak.clone();
        move || {
            APP.with(|a| {
                let mut a = a.borrow_mut();
                let a = &mut *a;
                if let Some(i) = a.sel {
                    let it = &mut a.items[i];
                    a.defaults = effective(&a.defaults, &it.over, it.mask);
                    it.mask = 0;
                    let d = a.defaults.clone();
                    for it in a.items.iter_mut() {
                        tidy_mask(&d, &it.over, &mut it.mask);
                    }
                }
            });
            if let Some(ui) = weak.upgrade() {
                refresh(&ui);
                toast(&ui, "Saved as your defaults");
            }
        }
    });
    ui.state().on_scope_changed({
        let weak = weak.clone();
        move || {
            let Some(ui) = weak.upgrade() else { return };
            APP.with(|a| a.borrow_mut().scope_defaults = ui.state().get_scope_defaults());
            refresh(&ui);
        }
    });
}

// The right column: the selected clip's place and source, a title's text and
// look, its position, size and opacity (and their keys), speed, fades,
// crossfade and volume. Its colour: colour.rs; the export below them: export.rs.

use super::{live_edit, show_playhead, EditorOf, ED};
use crate::AppWindow;
use slint::ComponentHandle;
use srl_editor::edit as ops;
use srl_editor::project::{ClipId, Keyed, Placement, Project, Setting, Title, TrackKind};
use srl_editor::time::Time;
use srl_runner::overlay::Backdrop;

pub(super) fn show(ui: &AppWindow) {
    let (name, place, source, clip, sound, title, can_xfade, link) = ED.with(|e| {
        let e = e.borrow();
        let p = &e.project;
        let Some(c) = e.selected.and_then(|id| p.clip(id)).cloned() else { return Default::default() };
        let m = p.media(c.media);
        let name = m.map(|m| m.name()).unwrap_or_default();
        let title = m.and_then(|m| m.title.clone());
        let secs = |t: Time| format!("{:.2} s", t.secs());
        let source = if title.is_some() {
            String::new()
        } else {
            format!("From the file {} – {}", c.from.label(), c.source_end().label())
        };
        let can_xfade = p.find(c.id).is_some_and(|(t, k)| k > 0 && p.tracks[t].clips[k - 1].end() == c.at);
        let kind = p.find(c.id).map_or(TrackKind::Video, |(t, _)| p.tracks[t].kind);
        (
            name,
            format!("On the timeline {} – {} ({})", c.at.label(), c.end().label(), secs(c.len)),
            source,
            Some(Selected { media_has_picture: kind != TrackKind::Audio, clip: c.clone() }),
            kind == TrackKind::Audio,
            title,
            can_xfade,
            link_note(p, &c, kind),
        )
    });
    let s = ui.editor();
    s.set_sel_name(name.into());
    s.set_sel_place(place.into());
    s.set_sel_source(source.into());
    s.set_sel_sound(sound);
    s.set_sel_link(link.into());
    s.set_sel_title(title.is_some());
    s.set_sel_can_xfade(can_xfade);
    s.set_sel_placed(clip.as_ref().is_some_and(|c| c.media_has_picture));
    s.set_sel_speedable(clip.is_some() && title.is_none());
    let colourable = clip.as_ref().is_some_and(|c| c.media_has_picture) && title.is_none();
    s.set_sel_colourable(colourable);
    super::camera::show_row(ui);
    // A page that belongs to another kind of clip: back to the column.
    let page = s.get_page();
    if ((page == 1 || page == 4) && !colourable) || (page == 2 && !s.get_sel_placed()) {
        s.set_page(0);
    }
    show_placement(ui);
    let volume = ED.with(|e| {
        let e = e.borrow();
        let id = e.selected?;
        e.project.clip(*sound_of(&e.project, id).first()?).map(|c| c.volume)
    });
    s.set_sel_has_sound(volume.is_some());
    s.set_sel_volume(volume.unwrap_or(100) as f32);
    if let Some(c) = clip.map(|c| c.clip) {
        s.set_sel_len(c.len.secs() as f32);
        s.set_sel_fade_in(c.fade_in.secs() as f32);
        s.set_sel_fade_out(c.fade_out.secs() as f32);
        s.set_sel_xfade(c.crossfade.secs() as f32);
        super::colour::show(ui, c.colour);
        super::look::show(ui, &c);
    }
    if let Some(t) = title {
        let st = &t.style;
        // Only when it differs: the text field is bound to it while typing.
        if s.get_sel_text() != t.text.as_str() {
            s.set_sel_text(t.text.as_str().into());
        }
        s.set_sel_font(st.font.as_str().into());
        s.set_sel_size(st.size);
        let [r, g, b] = st.color;
        s.set_sel_color(slint::Color::from_rgb_u8(r, g, b));
        s.set_sel_backdrop(st.backdrop as i32);
        s.set_sel_outline(st.outline);
        s.set_sel_x(st.x);
        s.set_sel_y(st.y);
    }
}

/// The sound clips whose volume the clip's Volume sets: itself if it is one,
/// else the sound clips linked to it (a video's own sound).
fn sound_of(p: &Project, id: ClipId) -> Vec<ClipId> {
    let is_sound = |id: ClipId| p.find(id).is_some_and(|(t, _)| p.tracks[t].kind == TrackKind::Audio);
    if is_sound(id) {
        return vec![id];
    }
    p.group(id).into_iter().filter(|&c| is_sound(c)).collect()
}

/// What the selected clip is linked to, in one line.
fn link_note(p: &Project, c: &srl_editor::project::Clip, kind: TrackKind) -> String {
    let others: Vec<TrackKind> = p
        .group(c.id)
        .into_iter()
        .filter(|&id| id != c.id)
        .filter_map(|id| p.find(id))
        .map(|(t, _)| p.tracks[t].kind)
        .collect();
    match (kind, others.as_slice()) {
        (_, []) => String::new(),
        (TrackKind::Video, [TrackKind::Audio]) => "Linked to its sound: they go together.".into(),
        (TrackKind::Audio, [TrackKind::Video]) => "Linked to its picture: they go together.".into(),
        (_, o) => format!("Linked to {} more clip{}: they go together.", o.len(), if o.len() > 1 { "s" } else { "" }),
    }
}

struct Selected {
    clip: srl_editor::project::Clip,
    media_has_picture: bool,
}

/// The settings as the column shows them: x, y, size and opacity in percent.
const SHOWN_AS: [Setting; 4] = [Setting::X, Setting::Y, Setting::Size, Setting::Opacity];

/// The selected clip's position, size and opacity at the playhead (held to the
/// clip), and its keys: after every change, and as the playhead moves.
pub(crate) fn show_placement(ui: &AppWindow) {
    super::viewer_pick::show_box(ui);
    let shown = ED.with(|e| {
        let e = e.borrow();
        let p = &e.project;
        let c = e.selected.and_then(|id| p.clip(id))?;
        let t = p.rate.snap(e.playhead).clamp(c.at, c.end() - p.rate.frame());
        // The part of the file this frame shows: a key in it is the key here.
        let (at, next) = (c.source(t), c.source(t + p.rate.frame()));
        let state = |k: &Keyed| if k.key_in(at, next).is_some() { 2 } else { !k.keys.is_empty() as i32 };
        let now = c.placement.at(at);
        let values: Vec<f32> = [now.x, now.y, now.size, now.opacity].iter().map(|v| (v * 100.0) as f32).collect();
        let keys: Vec<i32> = SHOWN_AS.iter().map(|&s| state(c.placement.get(s))).collect();
        let (before, after) = ops::neighbour_keys(p, c.id, t);
        let changed = c.placement != Placement::default();
        let smooth = (c.placement.has_keys(), !c.placement.straight);
        Some((
            values,
            keys,
            before.is_some(),
            after.is_some(),
            c.speed.at(at),
            state(&c.speed),
            changed,
            summary(&c.placement),
            smooth,
        ))
    });
    let Some((values, keys, before, after, speed, speed_key, changed, summary, (animated, smooth))) = shown else {
        return;
    };
    let s = ui.editor();
    s.set_place_animated(animated);
    s.set_place_smooth(smooth);
    s.set_place_changed(changed);
    s.set_place_summary(summary.into());
    s.set_sel_speed(speed as f32);
    s.set_speed_key(speed_key);
    use slint::{Model, ModelRc, VecModel};
    if s.get_place_values().iter().ne(values.iter().copied()) {
        s.set_place_values(ModelRc::new(VecModel::from(values)));
    }
    if s.get_place_keys().iter().ne(keys.iter().copied()) {
        s.set_place_keys(ModelRc::new(VecModel::from(keys)));
    }
    s.set_key_before(before);
    s.set_key_after(after);
}

/// What a placement sets, in a few words: "Moved · Size 50 %", "Animated".
fn summary(pl: &Placement) -> String {
    if SHOWN_AS.iter().any(|&s| !pl.get(s).keys.is_empty()) {
        return "Animated".into();
    }
    let mut parts = vec![];
    if pl.x.value != 0.0 || pl.y.value != 0.0 {
        parts.push("Moved".to_string());
    }
    if pl.size.value != 1.0 {
        parts.push(format!("Size {:.0} %", pl.size.value * 100.0));
    }
    if pl.opacity.value != 1.0 {
        parts.push(format!("Opacity {:.0} %", pl.opacity.value * 100.0));
    }
    parts.join(" · ")
}

/// A placement edit on the selected clip at the playhead.
pub(super) fn place_edit(
    ui: &AppWindow,
    done: bool,
    f: impl FnOnce(&mut Project, ClipId, srl_editor::time::Time) -> bool,
) {
    live_edit(ui, done, |e, before| {
        let mut p = before.clone();
        if let Some(id) = e.selected {
            f(&mut p, id, e.playhead);
        }
        p
    });
    show_playhead(ui, true);
}

/// Changes the selected clip's title (as it was when the drag or typing
/// started) and shows the picture with it.
fn title_edit(ui: &AppWindow, done: bool, change: impl FnOnce(&mut Title)) {
    live_edit(ui, done, |e, before| {
        let mut p = before.clone();
        let Some(id) = e.selected else { return p };
        if let Some(mut t) = title_of(before, id) {
            change(&mut t);
            ops::set_title(&mut p, id, t);
        }
        p
    });
    show_playhead(ui, true);
}

fn title_of(p: &Project, id: srl_editor::project::ClipId) -> Option<Title> {
    p.media(p.clip(id)?.media)?.title.clone()
}

pub(super) fn wire(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.editor().on_clip_set({
        let weak = weak.clone();
        move |which, v, done| {
            let Some(ui) = weak.upgrade() else { return };
            live_edit(&ui, done, |e, before| {
                let mut p = before.clone();
                let Some(c) = e.selected.and_then(|id| before.clip(id)).cloned() else { return p };
                let t = Time::from_secs(v as f64);
                match which {
                    0 => sound_of(before, c.id)
                        .into_iter()
                        .fold(false, |any, id| ops::set_volume(&mut p, id, v.round().max(0.0) as u16) | any),
                    1 => ops::set_fades(&mut p, c.id, t, c.fade_out),
                    2 => ops::set_fades(&mut p, c.id, c.fade_in, t),
                    _ => ops::set_crossfade(&mut p, c.id, t),
                };
                p
            });
            if which != 0 {
                show_playhead(&ui, true);
            }
        }
    });
    ui.editor().on_place_set({
        let weak = weak.clone();
        move |which, v, done| {
            let (Some(ui), Some(&s)) = (weak.upgrade(), SHOWN_AS.get(which as usize)) else { return };
            place_edit(&ui, done, |p, id, t| ops::set_setting(p, id, s, t, v as f64 / 100.0));
        }
    });
    ui.editor().on_place_key({
        let weak = weak.clone();
        move |which| {
            let (Some(ui), Some(&s)) = (weak.upgrade(), SHOWN_AS.get(which as usize)) else { return };
            place_edit(&ui, true, |p, id, t| ops::toggle_key(p, id, s, t));
        }
    });
    ui.editor().on_speed_set({
        let weak = weak.clone();
        move |v| {
            if let Some(ui) = weak.upgrade() {
                place_edit(&ui, true, |p, id, t| ops::set_speed(p, id, t, v as f64));
            }
        }
    });
    ui.editor().on_speed_key_toggle({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                place_edit(&ui, true, ops::toggle_speed_key);
            }
        }
    });
    ui.editor().on_set_smooth({
        let weak = weak.clone();
        move |on| {
            if let Some(ui) = weak.upgrade() {
                place_edit(&ui, true, |p, id, _| ops::set_smooth(p, id, on));
            }
        }
    });
    ui.editor().on_place_reset({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                place_edit(&ui, true, |p, id, _| ops::reset_placement(p, id));
            }
        }
    });
    ui.editor().on_key_jump({
        let weak = weak.clone();
        move |dir| {
            let Some(ui) = weak.upgrade() else { return };
            let id = ED.with(|e| e.borrow().selected);
            super::playback::seek(
                &ui,
                |p, t| {
                    let (before, after) = id.map_or((None, None), |id| ops::neighbour_keys(p, id, t));
                    if dir < 0 { before } else { after }.unwrap_or(t)
                },
                true,
            );
        }
    });
    ui.editor().on_title_text({
        let weak = weak.clone();
        move |text, done| {
            if let Some(ui) = weak.upgrade() {
                title_edit(&ui, done, |t| t.text = text.to_string());
            }
        }
    });
    ui.editor().on_title_set({
        let weak = weak.clone();
        move |key, v, done| {
            let Some(ui) = weak.upgrade() else { return };
            title_edit(&ui, done, |t| {
                let st = &mut t.style;
                match key.as_str() {
                    "size" => st.size = v.clamp(0.5, 2.5),
                    "x" => st.x = v.clamp(0.0, 1.0),
                    "y" => st.y = v.clamp(0.0, 1.0),
                    "backdrop" => st.backdrop = Backdrop::ALL[v.clamp(0.0, 2.0) as usize],
                    "outline" => st.outline = v > 0.5,
                    _ => {}
                }
            });
        }
    });
    ui.editor().on_title_font({
        let weak = weak.clone();
        move |font| {
            if let Some(ui) = weak.upgrade() {
                title_edit(&ui, true, |t| t.style.font = font.to_string());
            }
        }
    });
    ui.editor().on_title_color({
        let weak = weak.clone();
        move |c, done| {
            if let Some(ui) = weak.upgrade() {
                title_edit(&ui, done, |t| t.style.color = [c.red(), c.green(), c.blue()]);
            }
        }
    });
}

// The Camera page into CameraState: its shots, slow motion, the selected one's numbers, and the picture under the playhead.

use super::free;
use super::shots::{Kind, Shot};
use super::{render, CameraOf, Sel, PAGE};
use crate::editor::{show_playhead, ED};
use crate::queue::APP;
use crate::{AppWindow, CamSection, CamShot};

use slint::{Model, ModelRc, VecModel};
use srl_editor::time::Time;

/// How many freezes the timeline lays out at their length (camera_lanes.slint sums them term by term).
const LAID_OUT: usize = 8;

pub(super) fn secs(t: f64) -> String {
    Time::from_secs(t).label()
}

/// A moment of the timeline in words: the run's time, and in a freeze how far into it ("0:02.00, frozen 1.2 s").
fn lane_secs(sections: &[super::slow::Section], u: f64) -> String {
    match super::lane::at(sections, u) {
        (t, into) if into > 0.0 => format!("{}, frozen {into:.1} s", secs(t)),
        (t, _) => secs(t),
    }
}

/// Rows into the timeline's list where it already is one (a new list only the first time): a new list
/// makes the timeline make its blocks again, which ends a drag under the mouse.
fn in_place<T: Clone + PartialEq + 'static>(current: ModelRc<T>, rows: Vec<T>) -> Option<ModelRc<T>> {
    let Some(m) = current.as_any().downcast_ref::<VecModel<T>>() else {
        return Some(ModelRc::new(VecModel::from(rows)));
    };
    if m.row_count() != rows.len() {
        m.set_vec(rows);
        return None;
    }
    for (i, r) in rows.into_iter().enumerate() {
        if m.row_data(i).as_ref() != Some(&r) {
            m.set_row_data(i, r);
        }
    }
    None
}

/// The page into CameraState.
pub(super) fn push(ui: &AppWindow) {
    PAGE.with(|p| {
        let p = p.borrow();
        let Some(p) = p.as_ref() else { return };
        let s = ui.camera();
        // A race: each runner's colour (the list's order) and whom a shot follows without a pick of its own.
        let (colours, followed) = APP.with(|a| {
            let a = a.borrow();
            let it = a.items.iter().find(|it| it.id == p.item).filter(|it| it.is_race());
            let colours: Vec<slint::Color> = it
                .map(|it| {
                    it.race.iter().map(|r| slint::Color::from_rgb_u8(r.colour[0], r.colour[1], r.colour[2])).collect()
                })
                .unwrap_or_default();
            (colours, it.map_or(0, |it| it.followed))
        });
        let follows = |x: &Shot| x.a.follow.unwrap_or(followed);
        let (title, note, part) = APP.with(|a| {
            let a = a.borrow();
            let Some(it) = a.items.iter().find(|it| it.id == p.item) else { return Default::default() };
            let note = format!("{} · the run's {} – {}", it.map, secs(it.secs(it.start)), secs(it.secs(it.end)));
            // Whose view is a shot's choice: say where it is, since nothing shows it until a shot is selected.
            let note = if it.is_race() {
                format!("{note}\n\nWhose view: add a shot (At the playhead) and click it on the timeline; Follow picks the runner, Player shows their own view.")
            } else {
                note
            };
            let path = it.paths.iter().find(|x| x.no == p.no);
            let part = path.and_then(|x| x.part(it.clip_secs(), it.kind == crate::queue::Kind::SourceTv));
            (format!("Camera path #{} · {}", p.no, it.name), note, part)
        });
        s.set_title(title.into());
        // The part that renders, on the timeline's time.
        let lane = |t: f64, into: f64| super::lane::u_of(&p.sections, t, into) as f32;
        let (a, b) = part.unwrap_or_default();
        let end_into = p.sections.iter().find(|x| x.is_freeze() && (x.from - b).abs() < 1e-6).map_or(0.0, |x| x.freeze);
        s.set_has_part(part.is_some());
        s.set_part_from(lane(a, 0.0));
        s.set_part_to(lane(b, end_into));
        s.set_note(note.into());
        s.set_run(p.run as f32);
        s.set_playhead(p.head as f32);
        let rows: Vec<CamShot> = p
            .shots
            .iter()
            .enumerate()
            .map(|(i, x)| CamShot {
                from: x.from as f32,
                to: x.to as f32,
                kind: Kind::ALL.iter().position(|k| *k == x.kind()).unwrap_or(0) as i32,
                label: label(x).into(),
                selected: p.sel == Some(Sel::Shot(i)),
                // What fills the rest at either end (the player's view): the background, not rendered for itself.
                background: x.kind() == p.around && (x.from <= 1e-6 || x.to >= p.lane_len() - 1e-6),
                runner: colours.get(follows(x)).copied().unwrap_or(slint::Color::from_argb_u8(0, 0, 0, 0)),
                marks: ModelRc::new(VecModel::from(if x.kind() == Kind::Free {
                    free::times(x).iter().map(|t| *t as f32).collect::<Vec<_>>()
                } else {
                    vec![]
                })),
            })
            .collect();
        // Each row's ◆ times changed in their own model: a new one would rebuild the ◆ being dragged.
        let mut rows = rows;
        let old = s.get_shots();
        for (i, r) in rows.iter_mut().enumerate() {
            if let Some(o) = old.row_data(i).filter(|o| o.marks.row_count() == r.marks.row_count()) {
                let new: Vec<f32> = r.marks.iter().collect();
                if in_place(o.marks.clone(), new).is_none() {
                    r.marks = o.marks;
                }
            }
        }
        if let Some(m) = in_place(old, rows) {
            s.set_shots(m);
        }
        let rows: Vec<CamSection> = p
            .sections
            .iter()
            .enumerate()
            .map(|(i, x)| CamSection {
                from: x.from as f32,
                to: x.to as f32,
                speed: x.speed as f32,
                ease_in: x.ease_in as f32,
                ease_out: x.ease_out as f32,
                label: if x.is_freeze() {
                    format!("Freeze {:.1} s", x.freeze).into()
                } else {
                    format!("{:.0} %", x.speed * 100.0).into()
                },
                freeze: x.is_freeze(),
                length: x.freeze as f32,
                selected: p.sel == Some(Sel::Slow(i)),
            })
            .collect();
        if let Some(m) = in_place(s.get_sections(), rows) {
            s.set_sections(m);
        }
        // Freezes on the timeline, at their length (the first 8 by time).
        let mut frozen: Vec<(f64, f64)> =
            p.sections.iter().filter(|x| x.is_freeze()).map(|x| (x.from, x.freeze)).collect();
        frozen.sort_by(|a, b| a.0.total_cmp(&b.0));
        frozen.truncate(LAID_OUT);
        let mut before = 0.0;
        let starts: Vec<f32> = frozen
            .iter()
            .map(|f| {
                let u = f.0 + before;
                before += f.1;
                u as f32
            })
            .collect();
        let floats = |v: Vec<f32>| ModelRc::new(VecModel::from(v));
        s.set_freeze_at(floats(frozen.iter().map(|f| f.0 as f32).collect()));
        s.set_freeze_len(floats(frozen.iter().map(|f| f.1 as f32).collect()));
        s.set_freeze_u(floats(starts));
        s.set_lane_len(p.lane_len() as f32);
        super::runners::push(ui, p);
        s.set_can_undo(!p.undo.is_empty());
        s.set_can_redo(!p.redo.is_empty());
        let mut values = [160.0, 56.0, 0.0, 0.0, 90.0, 0.5, 50.0, 0.5, 0.5, 0.0, 2.5];
        if let Some(Sel::Shot(i)) = p.sel {
            if let Some(x) = p.shots.get(i) {
                s.set_sel_follow(follows(x) as i32);
            }
        }
        let (what, title) = match p.sel {
            Some(Sel::Shot(i)) if i < p.shots.len() && p.shots[i].kind() == Kind::Free => {
                // By hand: the key nearest the playhead.
                let x = &p.shots[i];
                let n = free::nearest(x, p.head);
                let times = free::times(x);
                let k = free::key(x, n);
                values[..6].copy_from_slice(&[k.distance, k.height, k.angle, k.turns, k.fov, k.smooth]);
                values[9] = k.roll;
                s.set_sel_kind(4);
                s.set_sel_hold(k.hold as i32);
                let at = times.get(n).copied().unwrap_or(x.from);
                (0, format!("By hand · key {} of {} · {}", n + 1, times.len(), lane_secs(&p.sections, at)))
            }
            Some(Sel::Shot(i)) if i < p.shots.len() => {
                let k = &p.shots[i].a;
                values[..6].copy_from_slice(&[k.distance, k.height, k.angle, k.turns, k.fov, k.smooth]);
                s.set_sel_kind(Kind::ALL.iter().position(|x| *x == p.shots[i].kind()).unwrap_or(0) as i32);
                (
                    0,
                    format!(
                        "Shot {} of {} · {} – {}",
                        i + 1,
                        p.shots.len(),
                        lane_secs(&p.sections, p.shots[i].from),
                        lane_secs(&p.sections, p.shots[i].to)
                    ),
                )
            }
            Some(Sel::Slow(i)) if i < p.sections.len() && p.sections[i].is_freeze() => {
                let x = &p.sections[i];
                values[10] = x.freeze;
                (2, format!("Freeze · at {}", secs(x.from)))
            }
            Some(Sel::Slow(i)) if i < p.sections.len() => {
                let x = &p.sections[i];
                values[6..9].copy_from_slice(&[x.speed * 100.0, x.ease_in, x.ease_out]);
                (1, format!("Slow motion · {} – {}", secs(x.from), secs(x.to)))
            }
            _ => (-1, String::new()),
        };
        s.set_sel_what(what);
        s.set_sel_title(title.into());
        s.set_values(ModelRc::new(VecModel::from(values.map(|v| v as f32).to_vec())));
        let speed = super::slow::speed(&p.sections);
        let video = speed.timeline(p.run).video_at(b) - speed.timeline(p.run).video_at(a);
        let longer = video - (b - a);
        s.set_video_note(match part {
            None => "Nothing renders yet".into(),
            Some(_) if longer > 0.05 => format!(
                "Renders {} – {}: a video of {} (slow motion adds {:.1} s)",
                secs(a),
                secs(b),
                secs(video),
                longer
            )
            .into(),
            Some(_) => format!("Renders {} – {}: a video of {}", secs(a), secs(b), secs(video)).into(),
        });
        let (button, can, rendering, note) = render::bar(p.item, p.no, video);
        s.set_render_button(button.into());
        s.set_can_render(can);
        s.set_rendering(rendering);
        s.set_render_note(note.into());
    });
}

/// A shot's words on the timeline.
fn label(s: &Shot) -> String {
    let k = &s.a;
    match s.kind() {
        Kind::Player => "Player's view".into(),
        Kind::Chase => format!("Chase · {:.0} back", k.distance),
        Kind::Side => format!("Side-on · {}", if k.angle < 0.0 { "right" } else { "left" }),
        Kind::Orbit => format!("Orbit · {:.2} turns/s", k.turns),
        Kind::Free => {
            let n = free::times(s).len();
            let how = ["rides along", "tripod", "still"][k.hold as usize];
            format!("By hand · {how} · {n} key{}", if n == 1 { "" } else { "s" })
        }
    }
}

/// The project's render at the playhead in the viewer (where that clip shows it).
pub(super) fn show_picture(ui: &AppWindow) {
    let Some((clip, video)) = PAGE.with(|p| {
        p.borrow().as_ref().and_then(|p| Some((p.clip?, p.shown.video_at((p.at().0 - p.shown_from).max(0.0)))))
    }) else {
        return;
    };
    let t = ED.with(|e| {
        let e = e.borrow();
        let c = e.project.clip(clip)?;
        let s = Time::from_secs(video).clamp(c.from, c.source_end());
        Some(c.timeline(s).min(c.end() - Time(1)))
    });
    if let Some(t) = t {
        ED.with(|e| e.borrow_mut().playhead = t);
        show_playhead(ui, false);
    }
}

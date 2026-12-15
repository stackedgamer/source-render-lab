// What the window shows of the queue and the selected file, after any change.

use super::{fmt_time, State, APP};
use crate::maps::map_row;
use crate::overview;
use crate::preview::PREVIEW;
use crate::settings::effective;
use crate::speed_estimate::eta;
use crate::{AppWindow, Clip, QueueRow, StateOf};
use slint::{ModelRc, VecModel};

pub(crate) fn refresh(ui: &AppWindow) {
    APP.with(|a| {
        let a = a.borrow();
        let rows: Vec<QueueRow> = a
            .items
            .iter()
            .enumerate()
            .map(|(i, it)| {
                let (map_note, map_button, map_progress) = if it.missing_game {
                    let (note, button) = crate::game_folders::row(it);
                    (note, button, -1.0)
                } else {
                    map_row(&a, it)
                };
                let (replay_button, replay_ready) = super::to_replay::row(it, a.sel == Some(i), a.render.is_some());
                let map_copy = super::upgrade::offered(it, a.sel == Some(i), a.render.is_some());
                let (paths, paths_line) = crate::editor::camera::queue_rows(it);
                let (group_head, group_button) = super::race_group::heading(&a.items, i);
                QueueRow {
                    paths: ModelRc::new(VecModel::from(paths)),
                    paths_line: paths_line.into(),
                    camera_ok: it.takes_camera(),
                    group_head: group_head.into(),
                    group_button: group_button.into(),
                    runners: ModelRc::new(VecModel::from(super::race::rows(it))),
                    replay_ready,
                    map_copy,
                    old_replay: super::upgrade::old(it),
                    rate_unknown: it.rate_unknown && it.state == State::Failed,
                    replay_button: replay_button.into(),
                    map_note: map_note.into(),
                    map_button: map_button.into(),
                    map_progress,
                    name: it.name.clone().into(),
                    // A file that couldn't be read whole (no map yet, or not read
                    // since the app started) has no length to show.
                    meta: if it.missing_map.is_some() || it.needs_map || it.rate_unknown || it.restored.is_some() {
                        format!("{} · {}", it.game.name, it.map)
                    } else {
                        format!("{} · {} · {}", it.game.name, it.map, fmt_time(it.clip_secs(), false))
                    }
                    .into(),
                    kind: it.kind.index(),
                    changed: it.mask != 0,
                    ticked: !it.skip,
                    state: match it.state {
                        State::Ready => 0,
                        State::Checking => 1,
                        State::Rendering => 2,
                        State::Done => 3,
                        State::Failed => 4,
                    },
                    progress: it.progress,
                    status: it.status.clone().into(),
                    status_detail: if it.state == State::Failed { it.status_detail.clone().into() } else { "".into() },
                }
            })
            .collect();
        ui.state().set_queue(ModelRc::new(VecModel::from(rows)));
        // Only what renders: the ticked rows.
        let ticked = || a.items.iter().filter(|i| !i.skip);
        let total: f64 = ticked().map(|i| i.clip_secs()).sum();
        let t: f64 = ticked().map(|i| eta(i, &effective(&a.defaults, &i.over, i.mask), &a.speed)).sum();
        ui.state().set_queue_total(format!("{} of video", fmt_time(total, false)).into());
        ui.state().set_queue_eta(if a.items.is_empty() {
            "".into()
        } else {
            format!("about {} min", (t / 60.0).ceil()).into()
        });
        ui.state().set_rendering(a.render.is_some());
        ui.state().set_selected(a.sel.map(|i| i as i32).unwrap_or(-1));
        ui.state().set_scope_defaults(a.scope_defaults);
        let (s, mask) = match a.sel {
            Some(i) => {
                let it = &a.items[i];
                ui.state().set_clip_info(Clip {
                    title: it.name.clone().into(),
                    subtitle: match it.race.get(it.followed).filter(|_| it.is_race()) {
                        Some(r) => format!("{} · {} runners · following {}", it.map, it.race.len(), r.name),
                        None => format!(
                            "{} · {} · {}",
                            it.map,
                            it.run_line.as_deref().unwrap_or(&it.recorder),
                            it.path.file_name().unwrap_or_default().to_string_lossy()
                        ),
                    }
                    .into(),
                    summary: format!(
                        "{} long{}",
                        fmt_time(it.clip_secs(), true),
                        if it.ticks {
                            format!(" · ticks {}–{}", it.start.round(), it.end.round())
                        } else {
                            String::new()
                        }
                    )
                    .into(),
                    kind: it.kind.index(),
                    length: it.length as f32,
                    start: it.start as f32,
                    end: it.end as f32,
                    view_start: it.view.0 as f32,
                    view_end: it.view.1 as f32,
                });
                (effective(&a.defaults, &it.over, it.mask), it.mask)
            }
            None => (a.defaults.clone(), 0),
        };
        let shown = if a.scope_defaults { a.defaults.clone() } else { s };
        overview::show(ui, a.sel.map(|i| &a.items[i]));
        ui.state().set_mask(mask as u32 as i32);
        ui.state().set_mask_hi((mask >> 32) as i32);
        ui.state().set_race_row(a.scope_defaults || a.sel.is_some_and(|i| a.items[i].is_race()));
        ui.state().set_weather_ok(a.scope_defaults || a.sel.is_none_or(|i| a.items[i].takes_weather()));
        let race_map = a
            .sel
            .filter(|_| !a.scope_defaults)
            .map(|i| &a.items[i])
            .filter(|it| it.is_race())
            .map(|it| it.map.as_str());
        ui.state().set_race_start(race_map.map(crate::race_start::describe).unwrap_or_default().into());
        ui.state().set_race_start_mine(
            race_map.and_then(crate::race_start::get).is_some_and(|(_, f)| f != crate::race_start::From::SourceJump),
        );
        // The gap's choice: the leader, then the selected race's runners.
        let names: Vec<slint::SharedString> = std::iter::once("The leader".into())
            .chain(a.sel.iter().flat_map(|&i| a.items[i].race.iter().map(|r| r.name.as_str().into())))
            .collect();
        ui.state().set_race_names(slint::ModelRc::new(slint::VecModel::from(names)));
        let tags = crate::overlays::tag_stand_ins(a.sel.filter(|_| !a.scope_defaults).map(|i| &a.items[i]));
        ui.state().set_tag_stand_ins(slint::ModelRc::new(slint::VecModel::from(tags)));
        ui.state().set_css_replay(a.scope_defaults || a.sel.is_none_or(|i| a.items[i].holds_weapon()));
        ui.state().set_model_label(crate::player_models::label_of(&shown.player_model).into());
        ui.state().set_model_ok(a.scope_defaults || a.sel.is_none_or(|i| a.items[i].wears_css_model()));
        let game = a.sel.map_or(&srl_runner::game::profile::CSS, |i| a.items[i].game);
        let (fps, _, note) = a.speed.estimate(game, &shown);
        let est = match a.sel {
            Some(i) => format!("~{:.0} fps · this clip {}", fps, fmt_time(eta(&a.items[i], &shown, &a.speed), false)),
            None => format!("~{:.0} fps", fps),
        };
        ui.state().set_speed_estimate(est.into());
        ui.state().set_speed_note(note.into());
        ui.state().set_defaults(a.defaults.clone());
        PREVIEW.with(|p| {
            if let Some(p) = p.borrow().as_ref() {
                p.request(&shown);
            }
        });
        crate::look_custom::show(ui, &shown);
        crate::colour_page::show(ui, &shown);
        crate::out_folder::show(ui, &shown);
        ui.state().set_settings(shown);
    });
    // The Camera page's open game wears a changed Player model or Weapon at once.
    crate::editor::camera::settings_changed(ui);
    crate::saved::save_soon(ui);
}

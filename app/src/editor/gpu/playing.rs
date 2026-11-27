// While playing, the viewer's thread makes pictures a little ahead of the sound
// clock and queues each with the second it is due; each redraw shows the newest
// one due. Every screen refresh then gets the frame of its moment, instead of
// whichever arrived last: the screen's clock and the sound's drift against each
// other, and handing over the latest lost about one frame in ten. The sound
// clock moves in steps of the card's buffer, so it is read through a timer
// that follows it (`Smooth`): read raw, a refresh in seven found nothing new.

use crate::editor::sound_out::Ring;
use srl_editor::compose::Plan;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// A picture drawn now reaches the screen at the next refresh, about half a
/// refresh later on average.
const LEAD: f64 = 0.008;
/// How much of the difference from the sound clock each reading takes in.
const FOLLOW: f64 = 0.02;
/// Further off than this (starting, or the sound stalled), jump to it.
const JUMP: f64 = 0.05;

struct Queue {
    clock: Arc<Ring>,
    /// Oldest first: (clock second due, plan).
    plans: VecDeque<(f64, Plan)>,
    /// The smoothed clock: its reading at an instant.
    smooth: Option<(Instant, f64)>,
}

impl Queue {
    /// The sound clock's seconds, moving smoothly between its steps.
    fn now(&mut self) -> f64 {
        let sound = self.clock.secs();
        let t = Instant::now();
        let v = match self.smooth {
            Some((t0, v0)) => {
                let e = v0 + t.duration_since(t0).as_secs_f64();
                if (e - sound).abs() > JUMP {
                    sound
                } else {
                    e + (sound - e) * FOLLOW
                }
            }
            None => sound,
        };
        self.smooth = Some((t, v));
        v
    }
}

static QUEUE: Mutex<Option<Queue>> = Mutex::new(None);

/// Playing has started on `clock` (seconds since the first frame).
pub(crate) fn start(clock: Arc<Ring>) {
    *QUEUE.lock().unwrap() = Some(Queue { clock, plans: VecDeque::new(), smooth: None });
}

/// Playing on `clock` has stopped (a newer start is left alone).
pub(crate) fn stop(clock: &Arc<Ring>) {
    let mut q = QUEUE.lock().unwrap();
    if q.as_ref().is_some_and(|q| Arc::ptr_eq(&q.clock, clock)) {
        *q = None;
    }
}

pub(crate) fn push(due: f64, plan: Plan) {
    if let Some(q) = QUEUE.lock().unwrap().as_mut() {
        q.plans.push_back((due, plan));
    }
}

/// Pictures queued and not yet due.
pub(crate) fn queued() -> usize {
    QUEUE.lock().unwrap().as_ref().map_or(0, |q| q.plans.len())
}

pub(super) fn active() -> bool {
    QUEUE.lock().unwrap().is_some()
}

/// The newest plan due now; older ones due are dropped (frames the window
/// couldn't keep up with).
pub(super) fn due() -> Option<Plan> {
    let mut g = QUEUE.lock().unwrap();
    let q = g.as_mut()?;
    let now = q.now() + LEAD;
    let mut plan = None;
    while q.plans.front().is_some_and(|(d, _)| *d <= now) {
        plan = q.plans.pop_front().map(|(_, p)| p);
    }
    plan
}

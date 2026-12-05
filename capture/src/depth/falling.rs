// Falling snow and rain's time and camera per blended game frame (docs/weather.md): rain is drawn over a quarter of the shutter, so each frame sees the drops as one nearer the shutter's middle would.

use super::look::View;
use std::time::Instant;

/// Rain's share of the shutter: its streaks stay thin and crisp (the world's
/// blur over the whole shutter smeared them into fog); snow takes all of it.
pub(super) const RAIN_SHUTTER: f64 = 0.25;

/// The particles' moment and camera (degrees) for falling.wgsl.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FallCamera {
    /// Seconds since the first frame drawn with them.
    pub time: f32,
    pub origin: [f32; 3],
    pub pitch: f32,
    pub yaw: f32,
    pub roll: f32,
}

/// What is kept from frame to frame: the first moment and whether it was
/// the clock's (times stay small for the card's 32-bit floats: rain falls 450
/// units a second, and its grid 4096 s on was 1.8 million units away, where a
/// float's step is wider than a drop), the last one-step frame time.
#[derive(Default)]
pub(super) struct FallClock {
    start: Option<(f64, bool)>,
    wall: Option<Instant>,
    step: f64,
}

impl FallClock {
    /// The particles' camera for `view` (a blended frame at `phase` of
    /// `blended` in the shutter; None: unknown, as in the viewfinder), the
    /// present before it `before`, drawn over `shutter` of the shutter: the
    /// camera's motion and the particles' fall pulled toward the shutter's
    /// middle by the rest, from the camera's speed over the last step. The
    /// time is the clock's game time (slow motion slows them too), else the
    /// layer's own (the live game).
    pub(super) fn camera(
        &mut self,
        view: &View,
        before: Option<&View>,
        phase: Option<u64>,
        blended: u64,
        shutter: f64,
    ) -> FallCamera {
        let now = view.time.unwrap_or_else(|| self.wall.get_or_insert_with(Instant::now).elapsed().as_secs_f64());
        // Started again once the clock answers (the layer's own time before it).
        let start = match self.start {
            Some(s) if s.1 || view.time.is_none() => s,
            _ => *self.start.insert((now, view.time.is_some())),
        }
        .0;
        let mut cam = FallCamera {
            time: (now - start) as f32,
            origin: view.origin,
            pitch: view.pitch,
            yaw: view.yaw,
            roll: view.roll,
        };
        let (Some(t), Some(b), Some(phase)) = (view.time, before, phase) else { return cam };
        let Some(dt) = b.time.map(|then| t - then).filter(|dt| *dt > 0.0) else { return cam };
        // A blended frame after the first is one game step on from the one
        // before; the first follows frame skipping's long frame.
        if phase >= 1 {
            self.step = dt;
        }
        if shutter >= 1.0 || self.step <= 0.0 {
            return cam;
        }
        let pull = (1.0 - shutter) * (phase as f64 - (blended.max(1) - 1) as f64 / 2.0) * self.step;
        cam.time = (now - start - pull) as f32;
        let speed: Vec<f64> = (0..3).map(|i| (view.origin[i] - b.origin[i]) as f64 / dt).collect();
        // A teleport or a respawn isn't motion.
        if speed.iter().map(|v| v * v).sum::<f64>().sqrt() < 4000.0 {
            for ((o, v), at) in cam.origin.iter_mut().zip(&speed).zip(view.origin) {
                *o = (at as f64 - v * pull) as f32;
            }
        }
        let turn = |a: f32, b: f32| {
            let rate = (a - b + 540.0).rem_euclid(360.0) as f64 / dt - 180.0 / dt;
            if rate.abs() < 3600.0 { (a as f64 - rate * pull) as f32 } else { a }
        };
        cam.pitch = turn(view.pitch, b.pitch);
        cam.yaw = turn(view.yaw, b.yaw);
        cam.roll = turn(view.roll, b.roll);
        cam
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(t: f64) -> View {
        View {
            fov: Some(90.0),
            pitch: 10.0,
            yaw: (179.0 + 100.0 * t) as f32,
            roll: 0.0,
            origin: [300.0 * t as f32, 0.0, 64.0],
            focus: None,
            time: Some(t),
            far: None,
            players: Default::default(),
        }
    }

    #[test]
    fn rain_sees_the_shutters_middle() {
        // 8 blended frames 1/480 s apart, the camera moving and turning steadily
        // (through yaw 180): with a quarter shutter each is pulled 3/4 of the way
        // to the middle.
        let mut clock = FallClock::default();
        let step = 1.0 / 480.0;
        let mut before = view(-step);
        let mut got = Vec::new();
        for k in 0..8 {
            let v = view(k as f64 * step);
            got.push(clock.camera(&v, Some(&before), Some(k), 8, 0.25));
            before = v;
        }
        let middle = view(3.5 * step);
        for (k, c) in got.iter().enumerate().skip(1) {
            let want = 3.5 * step + (k as f64 - 3.5) * step * 0.25;
            assert!((c.time as f64 - want).abs() < 1e-5, "{k}: {}", c.time);
            let x = middle.origin[0] + (k as f32 - 3.5) * 0.25 * 300.0 * step as f32;
            assert!((c.origin[0] - x).abs() < 1e-3, "{k}: {:?}", c.origin);
            let yaw = 179.0 + 100.0 * want as f32;
            assert!((c.yaw - yaw).abs() < 1e-3, "{k}: {}", c.yaw);
        }
        // Before the clock runs, the layer's own time; once it does, its game
        // time counted from then.
        let mut fresh = FallClock::default();
        fresh.camera(&View { time: None, ..view(0.0) }, None, None, 8, 1.0);
        assert!(fresh.camera(&view(4096.0), None, None, 8, 1.0).time.abs() < 1e-6);
        assert!((fresh.camera(&view(4096.5), None, None, 8, 1.0).time - 0.5).abs() < 1e-6);
        // Snow, and the viewfinder (no phase): the frame's own camera.
        let v = view(0.5);
        let c = clock.camera(&v, Some(&view(0.5 - step)), Some(7), 8, 1.0);
        assert_eq!((c.origin, c.yaw), (v.origin, v.yaw));
        let c = clock.camera(&v, Some(&view(0.5 - step)), None, 8, 0.25);
        assert_eq!((c.origin, c.yaw), (v.origin, v.yaw));
    }
}

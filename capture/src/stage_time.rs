// GPU timestamps between the steps of each video frame's work, for the log: where the card's time goes (the 2026-11-26 Windows viewfinder ran at 25 fps with depth of field).

use crate::DeviceData;
use crate::capture::SLOTS;
use ash::vk;

/// The marks per video frame: its start, after blending, after the effects,
/// after the picture, after the copy into the window (or toward the encoder).
pub(crate) const MARKS: u32 = 5;
const STEPS: [&str; 4] = ["blending", "effects", "the picture", "the copy out"];

pub(crate) struct StageTimes {
    pool: vk::QueryPool,
    /// Whether a slot's marks were written and not yet read.
    used: [bool; SLOTS],
    sums: [f64; 4],
    frames: u64,
    /// The previous frame's start and the sum of starts' gaps: the game's own card work shows there.
    last_start: Option<u64>,
    gaps: f64,
    gap_count: u64,
    period: f64,
}

impl StageTimes {
    pub(crate) unsafe fn create(dd: &DeviceData) -> Result<Self, String> {
        let pool =
            dd.d.create_query_pool(
                &vk::QueryPoolCreateInfo::default()
                    .query_type(vk::QueryType::TIMESTAMP)
                    .query_count(MARKS * SLOTS as u32),
                None,
            )
            .map_err(|e| e.to_string())?;
        Ok(Self {
            pool,
            used: [false; SLOTS],
            sums: [0.0; 4],
            frames: 0,
            last_start: None,
            gaps: 0.0,
            gap_count: 0,
            period: dd.timestamp_period as f64,
        })
    }

    /// At the start of slot `slot`'s command buffer: reads its last frame's
    /// marks (the slot only comes free once the card has finished it), then
    /// writes this frame's first.
    pub(crate) unsafe fn begin(&mut self, d: &ash::Device, cmd: vk::CommandBuffer, slot: usize) {
        let first = slot as u32 * MARKS;
        if self.used[slot] {
            let mut ts = [0u64; MARKS as usize];
            if d.get_query_pool_results(self.pool, first, &mut ts, vk::QueryResultFlags::TYPE_64).is_ok() {
                for (i, sum) in self.sums.iter_mut().enumerate() {
                    *sum += ts[i + 1].wrapping_sub(ts[i]) as f64 * self.period;
                }
                self.frames += 1;
                if let Some(last) = self.last_start {
                    self.gaps += ts[0].wrapping_sub(last) as f64 * self.period;
                    self.gap_count += 1;
                }
                self.last_start = Some(ts[0]);
            }
        }
        d.cmd_reset_query_pool(cmd, self.pool, first, MARKS);
        self.mark(d, cmd, slot, 0);
        self.used[slot] = true;
    }

    /// Mark `n` (1 to MARKS - 1): everything recorded before it has finished.
    pub(crate) unsafe fn mark(&self, d: &ash::Device, cmd: vk::CommandBuffer, slot: usize, n: u32) {
        d.cmd_write_timestamp(cmd, vk::PipelineStageFlags::BOTTOM_OF_PIPE, self.pool, slot as u32 * MARKS + n);
    }

    pub(crate) fn describe(&self) -> Option<String> {
        if self.frames == 0 {
            return None;
        }
        let ms = |ns: f64, n: u64| ns / n as f64 / 1e6;
        let steps: Vec<String> =
            STEPS.iter().zip(self.sums).map(|(name, ns)| format!("{name} {:.2} ms", ms(ns, self.frames))).collect();
        let gap = if self.gap_count > 0 {
            format!("; one frame's start to the next {:.2} ms", ms(self.gaps, self.gap_count))
        } else {
            String::new()
        };
        Some(format!("the card's time per video frame ({} frames): {}{gap}", self.frames, steps.join(", ")))
    }

    pub(crate) unsafe fn destroy(&self, d: &ash::Device) {
        d.destroy_query_pool(self.pool, None);
    }
}

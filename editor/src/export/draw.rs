// Who draws the export's 8-bit frames: the graphics card in a context of its
// own (compose/gpu/headless.rs), which keeps colour and looks near the
// encoder's pace, else the processor (no usable card, SRL_EDITOR_CPU set, or
// the card failing mid-export: the rest goes on the processor). A frame that
// is one file's picture as it is costs the processor nothing, so it stays
// there. (Reading frames back a frame late, while the next is drawn, was
// tried: no faster.)

use crate::compose::gpu::headless::Headless;
use crate::compose::{draw_plan, Plan, Step};
use std::sync::Arc;

pub(super) struct Drawing {
    gpu: Option<Headless>,
    /// What draws, for the export's report.
    pub(super) on: String,
}

impl Drawing {
    /// The card, or the processor when there's none (one line on stderr why).
    pub(super) fn new() -> Drawing {
        let gpu = match std::env::var_os("SRL_EDITOR_CPU") {
            Some(_) => Err("SRL_EDITOR_CPU is set".to_string()),
            None => Headless::new(),
        };
        match gpu {
            Ok(g) => Drawing { on: format!("graphics card ({})", g.renderer), gpu: Some(g) },
            Err(e) => {
                eprintln!("export: drawing on the processor ({e})");
                Drawing { gpu: None, on: "processor".into() }
            }
        }
    }

    /// `plan`'s pixels.
    pub(super) fn draw(&mut self, plan: &Plan) -> Arc<Vec<u8>> {
        if let [Step::Whole(l)] = plan.steps.as_slice() {
            if !l.has_effects() {
                return l.pixels.rgba.clone();
            }
        }
        if let Some(g) = &mut self.gpu {
            match g.draw(plan) {
                Ok(px) => return Arc::new(px),
                Err(e) => {
                    eprintln!("export: the graphics card failed ({e}); the rest on the processor");
                    self.gpu = None;
                    self.on = format!("{}, then the processor", self.on);
                }
            }
        }
        draw_plan(plan).rgba
    }
}

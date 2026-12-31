//! Offline console controls occupy command slots shared with the sidebar layout.
//! The fallback sits just inside the battlefield when that bar is closed or full.
use super::{CheatPanelData, CheatPanelState, HitTarget, PanelRect};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Dock {
    pub tools: PanelRect,
}

impl Dock {
    pub(super) fn hit(&self, state: &CheatPanelData, x: f32, y: f32) -> Option<HitTarget> {
        if state.cheats && self.tools.contains(x, y) {
            Some(HitTarget::Tools)
        } else {
            None
        }
    }

    fn new(bar: Option<PanelRect>, viewport: PanelRect, scale: f32, cheats: bool) -> Self {
        let tools = if cheats {
            bar.unwrap_or_else(|| {
                let h = 28.0 * scale;
                let w = h * 1.25;
                PanelRect::new(viewport.right() - w - 4., viewport.bottom() - h - 4., w, h)
            })
        } else {
            PanelRect::default()
        };
        Self { tools }
    }
}

impl CheatPanelState {
    pub fn cheats_enabled(&self) -> bool {
        self.data.admitted && self.data.cheats
    }

    pub fn enable_cheats(&mut self, enabled: bool) {
        if self.data.cheats == enabled {
            return;
        }
        self.data.cheats = enabled;
        if !enabled {
            self.data.set_open(false);
            self.data.cancel_gesture();
            self.data
                .pending_actions
                .retain(|a| matches!(a, super::CheatPanelAction::StreamSpawn(_)));
        }
        self.data.touch();
    }

    pub fn set_console_strip(&mut self, strip: Option<PanelRect>, viewport: PanelRect, scale: f32) {
        if !super::streamer::SUPPORTED {
            return;
        }
        let dock = Dock::new(strip, viewport, scale, self.cheats_enabled());
        if self.data.dock != Some(dock) {
            self.data.dock = Some(dock);
            self.data.touch();
        }
    }
}

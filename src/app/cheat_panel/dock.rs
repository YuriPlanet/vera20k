//! Offline console controls occupy command slots shared with the sidebar layout.
//! The fallback sits just inside the battlefield when that bar is closed or full.
use super::{CheatPanelData, CheatPanelState, CheatTab, HitTarget, PanelRect};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Dock {
    pub tools: PanelRect,
    pub gifts: PanelRect,
    pub pause: PanelRect,
}

impl Dock {
    pub(super) fn hit(&self, state: &CheatPanelData, x: f32, y: f32) -> Option<HitTarget> {
        if state.cheats && self.tools.contains(x, y) {
            Some(HitTarget::Tools)
        } else if state.streamer.available && self.gifts.contains(x, y) {
            Some(HitTarget::ViewerGifts)
        } else if state.streamer.connected && self.pause.contains(x, y) {
            Some(HitTarget::QuickPause(state.streamer.paused))
        } else {
            None
        }
    }

    fn new(
        bar: Option<PanelRect>,
        viewport: PanelRect,
        scale: f32,
        cheats: bool,
        gifts: bool,
    ) -> Self {
        let count = usize::from(cheats) + 2 * usize::from(gifts);
        let strip = bar.unwrap_or_else(|| {
            let h = 28.0 * scale;
            let w = h * 1.25 * count as f32;
            PanelRect::new(
                viewport.right() - w - 4.0,
                viewport.bottom() - h - 4.0,
                w,
                h,
            )
        });
        let w = strip.w / count.max(1) as f32;
        let tile = |i: usize| PanelRect::new(strip.x + w * i as f32, strip.y, w, strip.h);
        let i = usize::from(cheats);
        Self {
            tools: if cheats {
                tile(0)
            } else {
                PanelRect::default()
            },
            gifts: if gifts { tile(i) } else { PanelRect::default() },
            pause: if gifts {
                tile(i + 1)
            } else {
                PanelRect::default()
            },
        }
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
            if self.data.tab != CheatTab::Streamer {
                self.data.set_open(false);
                self.data.cancel_gesture();
            }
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
        let dock = Dock::new(
            strip,
            viewport,
            scale,
            self.cheats_enabled(),
            self.gifts_enabled(),
        );
        if self.data.dock != Some(dock) {
            self.data.dock = Some(dock);
            self.data.touch();
        }
    }
}

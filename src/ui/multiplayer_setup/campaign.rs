// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA Online's campaign room. These are shell coordinates. Convert to
//! screen pixels at the same boundary for the widgets and their captions.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CampaignLayout {
    pub players: RectPx,
    pub briefing: RectPx,
    pub settings: RectPx,
    pub chat: RectPx,
}

const FIRST_ROW: i32 = 34;
const ROW_HEIGHT: i32 = 29;

impl CampaignLayout {
    fn new(page: &MenuPageLayout, host: bool) -> Self {
        // At native 640 the scale still describes an unscaled 800x600 page.
        let window = page.scale.base_rect(page.screen);
        let compact = window.w < SHELL_BASE_W;
        let left = window.x + ROOM_FRAME_W + ROOM_EDGE_GAP;
        let right = window.x + window.w - ROOM_RIGHT_PANEL_W - ROOM_MARGIN + 2;
        let column = ((right - left - 19) / 2).min(389);
        let split = left + column + 14;
        // A guest has only the read-only difficulty rail below the players.
        let bottom = if compact { 432 } else { 552 };
        // Keep the full briefing height for longer objective lists, even at
        // 640. The compact host controls need more space than its chat log.
        let chat_top = 287;
        let settings_top = match (host, compact) {
            (false, _) => bottom - 128,
            (true, true) => 229,
            (true, false) => chat_top,
        };
        Self {
            players: RectPx::new(left, 35, column, settings_top - 38 - 35),
            briefing: RectPx::new(split, 35, right - split, chat_top - 38 - 35),
            settings: RectPx::new(left, settings_top, column, bottom - settings_top),
            chat: RectPx::new(split, chat_top, right - split, bottom - chat_top),
        }
    }

    pub(super) fn ground(self) -> RectPx {
        RectPx::new(
            self.players.x,
            12,
            self.chat.x + self.chat.w - self.players.x,
            self.chat.y + self.chat.h - 12,
        )
    }

    /// The campaign is one scrolling list with a fixed faction caption.
    /// Use the regular pager's stops with exactly the number of rows we paint.
    pub(super) fn roster_frame(self) -> RosterFrame {
        let count = (self.players.h - FIRST_ROW - 3) / ROW_HEIGHT;
        RosterFrame {
            bottom: ROSTER_TOP + count * ROSTER_ROW_H,
            pairs: false,
        }
    }

    pub(super) fn arrange_rows(self, layout: &mut MultiplayerSetupLayout, places: &[RosterPlace]) {
        let scale = layout.page.scale;
        let panel = self.players;
        let right = panel.x + panel.w - ROSTER_SCROLL_LANE_W;
        let player_x = panel.x + 31;
        let other_x = panel.x + panel.w * 2 / 3;
        for (index, _) in places.iter().enumerate().take(MODERN_SETUP_ROWS) {
            let y = panel.y + FIRST_ROW + index as i32 * ROW_HEIGHT;
            let cell = |x, w| scale.scale_rect(RectPx::new(x, y, w, ROSTER_FACE_H));
            layout.combos[index][SetupColumn::Player as usize] =
                cell(player_x, other_x - player_x - 9);
            layout.combos[index][SetupColumn::Country as usize] = cell(other_x, right - other_x);
            layout.row_status[index] = cell(panel.x + 8, ROW_ICON_W);
            layout.roster_rows[index] =
                scale.scale_rect(RectPx::new(panel.x + 3, y - 1, panel.w - 6, 26));
        }
    }
}

impl MultiplayerSetupLayout {
    /// Called for all projections of an active campaign, including chat
    /// wrapping and the input-method editor's caret.
    pub fn arrange_campaign(&mut self, dialog: SetupDialog) {
        if !dialog.modern || !dialog.wol() {
            return;
        }
        let scale = self.page.scale;
        let panels = CampaignLayout::new(&self.page, dialog.host);
        self.campaign = Some(panels);
        self.labels.clear();
        let players = panels.players;
        self.roster_area = scale.scale_rect(RectPx::new(
            players.x + 3,
            players.y + FIRST_ROW - 2,
            players.w - 6,
            players.h - FIRST_ROW - 3,
        ));
        self.roster_bottom = players.y + players.h;
        let chat = scale.scale_rect(panels.chat);
        let edit_y = panels.chat.y + panels.chat.h - 23;
        self.chat = scale.scale_rect(RectPx::new(
            panels.chat.x + 1,
            edit_y,
            panels.chat.w - 32,
            22,
        ));
        if let Some(emote) = &mut self.emote {
            emote.x = scale
                .scale_rect(RectPx::new(
                    panels.chat.x + panels.chat.w - 27,
                    edit_y,
                    1,
                    1,
                ))
                .x;
            emote.y = self.chat.y;
        }
        let gap = scale.scale_rect(RectPx::new(0, 0, 1, 4)).h;
        self.chat_log = RectPx::new(chat.x, chat.y, chat.w, self.chat.y - gap - chat.y);
        let settings = panels.settings;
        let compact = settings.w < 280;
        let at = |x, y, w, h| scale.scale_rect(RectPx::new(settings.x + x, settings.y + y, w, h));
        self.team_bar = Some(scale.scale_rect(settings));
        self.team_menu = None;
        self.auto_ready = dialog.host.then(|| {
            if compact {
                at(10, settings.h - 68, 123, 17)
            } else {
                at(14, settings.h - 55, 123, 17)
            }
        });
        self.seat_menu = dialog.host.then(|| {
            if compact {
                at(10, settings.h - 37, 132, 24)
            } else {
                at(settings.w - 146, settings.h - 58, 132, 24)
            }
        });
        let small = self.control_scale(ROOM_SIZE);
        let (w, h) = TEAM_BAR_TRACKBAR_WINDOW;
        let (inset, size_y) = if compact { (9, 104) } else { (14, 154) };
        let end = small.base_rect(at(settings.w - inset, size_y, 1, 1));
        self.room_size_label = at(inset, size_y - 3, settings.w - 2 * inset - 138, 20);
        for (id, rect) in &mut self.trackbars {
            match *id {
                DIFFICULTY => {
                    let (width, height) = if compact { (181, 22) } else { (266, 21) };
                    let y = if !dialog.host {
                        78
                    } else if compact {
                        60
                    } else {
                        89
                    };
                    *rect = at((settings.w - width) / 2, y, width, height);
                }
                ROOM_SIZE => *rect = small.scale_rect(RectPx::new(end.x - w, end.y, w, h)),
                _ => {}
            }
        }
    }
}

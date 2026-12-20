// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Campaign captions and the local mission briefing. The room's interactive
//! controls still paint and receive input through the setup page.

use super::*;
use crate::app::shell_network_setup::campaign_room::{RoomBriefing, room_briefing};

const WHITE: [f32; 3] = [1.0; 3];
const LINE: ShellAlign = ShellAlign::SINGLE_LINE;

struct PanelPaint<'a> {
    controls: &'a mut Vec<SpriteInstance>,
    texts: &'a mut Vec<shell_text::ShellTextDraw>,
    atlas: &'a SkirmishShellChromeAtlas,
    font: &'a BitFont,
    scale: ShellScale,
}

impl PanelPaint<'_> {
    fn text(&mut self, text: &str, rect: RectPx, rgb: [f32; 3], align: ShellAlign, size: f32) {
        self.texts.push(shell_text::draw_in_rect_scaled(
            self.font,
            text,
            shell_text::TextRect::of(self.scale.scale_rect(rect)),
            rgb,
            align,
            [0.0; 2],
            SHELL_CONTROL_TEXT_DEPTH,
            self.scale.factor() * size,
        ));
    }

    fn label(&mut self, label: &str, x: i32, y: i32, w: i32) {
        self.text(
            label,
            RectPx::new(x, y, w, 20),
            ROOM_TEXT_RGB,
            LINE | ShellAlign::V_CENTER,
            ROSTER_TEXT_SCALE,
        );
    }

    fn rule(&mut self, panel: RectPx, y: i32, inset: i32) {
        let mut rect =
            self.scale
                .scale_rect(RectPx::new(panel.x + inset, y, panel.w - 2 * inset, 1));
        rect.h = rect.h.max(1);
        push_solid_rect(
            self.controls,
            self.atlas,
            rect,
            [0.18, 0.06, 0.05],
            SHELL_CONTROL_DEPTH,
        );
    }

    fn briefing(&mut self, panel: RectPx, title: &str, info: &RoomBriefing<'_>) {
        let (x, y, w) = (panel.x + 14, panel.y + 12, panel.w - 28);
        let split = if info.chapter.is_empty() {
            w
        } else {
            w * 2 / 3
        };
        self.text(
            title,
            RectPx::new(x, y, split, 20),
            WHITE,
            LINE | ShellAlign::V_CENTER,
            1.0,
        );
        if !info.chapter.is_empty() {
            self.text(
                &info.chapter,
                RectPx::new(x + split + 4, y, w - split - 4, 20),
                WHITE,
                LINE | ShellAlign::H_RIGHT | ShellAlign::V_CENTER,
                1.0,
            );
        }
        let mut at = y + 31;
        let bottom = panel.y + panel.h - 10;
        if info.objectives.is_empty() {
            let fallback = crate::i18n::tr("VERA:CampaignNoBriefing");
            let text = if info.summary.is_empty() {
                &fallback
            } else {
                info.summary
            };
            self.text(
                text,
                RectPx::new(x, at, w, bottom - at),
                ROOM_TEXT_RGB,
                ShellAlign::NONE,
                1.0,
            );
            return;
        }

        // Measure the localized text before choosing its size. Keep every
        // objective ahead of an optional introduction in a long briefing.
        let height = |font: &BitFont, value: &str, width: i32, factor: f32| {
            let width = (width as f32 / factor).floor() as u32;
            (font.wrap_layout(value, width).height as f32 * factor).ceil() as i32 + 1
        };
        let measure = |font: &BitFont, factor: f32| {
            let tasks = info
                .objectives
                .iter()
                .map(|task| height(font, task, w - 25, factor) + 5)
                .sum::<i32>()
                - 5;
            let introduction = if info.summary.is_empty() {
                0
            } else {
                height(font, info.summary, w, factor) + 20
            };
            (tasks, introduction)
        };
        let available = bottom - at;
        let mut fit = None;
        for factor in [1.0, 0.94, 0.88, 0.82] {
            let (tasks, introduction) = measure(self.font, factor);
            if tasks + introduction <= available {
                fit = Some((factor, introduction));
                break;
            }
            if tasks <= available && fit.is_none() {
                fit = Some((factor, 0));
            }
        }
        let Some((size, introduction)) = fit else {
            // For unusually long translations let the shell fit all lines as
            // one block, reclaiming the gaps and the separate number column.
            let tasks = info
                .objectives
                .iter()
                .enumerate()
                .map(|(i, task)| format!("{:02}  {task}", i + 1))
                .collect::<Vec<_>>()
                .join("\n");
            self.text(
                &tasks,
                RectPx::new(x, at, w, available),
                ROOM_TEXT_RGB,
                ShellAlign::NONE,
                0.82,
            );
            return;
        };
        if introduction > 0 {
            self.text(
                info.summary,
                RectPx::new(x, at, w, introduction - 20),
                ROOM_TEXT_RGB,
                ShellAlign::NONE,
                size,
            );
            self.rule(panel, at + introduction - 11, 14);
            at += introduction;
        }
        for (i, task) in info.objectives.iter().enumerate() {
            let h = height(self.font, task, w - 25, size);
            self.text(
                &format!("{:02}", i + 1),
                RectPx::new(x, at, 22, h),
                WHITE,
                LINE,
                size,
            );
            self.text(
                task,
                RectPx::new(x + 25, at, w - 25, h),
                ROOM_TEXT_RGB,
                ShellAlign::NONE,
                size,
            );
            at += h + 5;
        }
    }
}

pub(super) fn paint(
    controls: &mut Vec<SpriteInstance>,
    texts: &mut Vec<shell_text::ShellTextDraw>,
    atlas: &SkirmishShellChromeAtlas,
    font: &BitFont,
    layout: &MultiplayerSetupLayout,
    panels: CampaignLayout,
    view: &SetupView,
    protocol: Option<&NetworkSetupProtocol>,
    session: &MatchSession,
    strings: &Strings,
) {
    let scale = layout.page.scale;
    let mut paint = PanelPaint {
        controls,
        texts,
        atlas,
        font,
        scale,
    };
    let CampaignLayout {
        players,
        settings,
        briefing,
        chat,
    } = panels;
    for panel in [players, briefing, settings] {
        push_ownerdraw_two_pixel_bevel_frame(
            paint.controls,
            atlas,
            scale.scale_rect(panel),
            SHELL_CONTROL_DEPTH,
        );
    }

    let info = room_briefing(protocol, session, strings);
    let count = session
        .campaign_launch_humans()
        .filter(|p| !p.is_observer() && p.raw_slot_index.is_some())
        .count();
    let column = players.w * 2 / 3;
    paint.label(
        &format!("{} ({count})", strings.label("GUI:Players", "Players")),
        players.x + 36,
        players.y - 23,
        column - 42,
    );
    let second = if info.faction.is_some() {
        strings.label("GUI:Status", "Status")
    } else {
        crate::i18n::tr("VERA:CampaignRole")
    };
    paint.label(
        &second,
        players.x + column,
        players.y - 23,
        players.w - column - 4,
    );
    paint.text(
        &crate::i18n::tr(info.faction.unwrap_or("VERA:CampaignRoles")),
        RectPx::new(players.x + 10, players.y + 5, players.w - 20, 20),
        WHITE,
        LINE | ShellAlign::V_CENTER,
        ROSTER_TEXT_SCALE,
    );
    paint.rule(players, players.y + 28, 7);
    for (panel, key) in [
        (briefing, "VERA:CampaignBriefing"),
        (settings, "VERA:CampaignSettings"),
        (chat, "VERA:LobbyChat"),
    ] {
        paint.label(
            &crate::i18n::tr(key),
            panel.x + 4,
            panel.y - 23,
            panel.w - 8,
        );
    }
    paint.briefing(briefing, &view.map_label, &info);

    if let Some(track) = layout.control_rect(DIFFICULTY) {
        let rail = scale.base_rect(track);
        let level = view
            .trackbars
            .iter()
            .find(|bar| bar.id == DIFFICULTY)
            .map(|bar| bar.value);
        paint.label(
            &strings.label("GUI:Difficulty", "Difficulty"),
            rail.x + 3,
            rail.y - 55,
            rail.w - 6,
        );
        for (index, (key, align)) in [
            ("TXT_Easy", ShellAlign::NONE),
            ("TXT_Normal", ShellAlign::H_CENTER),
            ("TXT_Hard", ShellAlign::H_RIGHT),
        ]
        .into_iter()
        .enumerate()
        {
            let rgb = if level == Some(index as i32) {
                WHITE
            } else {
                ROOM_TEXT_RGB
            };
            let width = rail.w / 3;
            let rect = RectPx::new(
                rail.x + width * index as i32 + 3,
                rail.y - 28,
                width - 6,
                20,
            );
            paint.text(
                &strings.text(key),
                rect,
                rgb,
                LINE | align | ShellAlign::V_CENTER,
                ROSTER_TEXT_SCALE,
            );
        }
        if view.trackbar_shows(ROOM_SIZE) {
            paint.rule(
                settings,
                rail.y + if settings.w < 280 { 32 } else { 41 },
                14,
            );
        }
    }
}

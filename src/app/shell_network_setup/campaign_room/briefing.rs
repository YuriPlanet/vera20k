// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Mission text comes from the same local catalog as the chooser. Keep the
//! keys at discovery time so a language change can refresh the open room.

use super::{MatchSession, NetworkSetupProtocol, Strings, fixed_role, selected_series};

#[derive(Clone, Default)]
pub(super) struct MissionKeys {
    pub title: String,
    pub briefing: String,
    pub objectives: String,
}

#[derive(Default)]
pub struct RoomBriefing<'a> {
    pub faction: Option<&'static str>,
    pub chapter: String,
    pub summary: &'a str,
    pub objectives: Vec<&'a str>,
}

pub fn room_briefing<'a>(
    protocol: Option<&'a NetworkSetupProtocol>,
    session: &MatchSession,
    strings: &'a Strings,
) -> RoomBriefing<'a> {
    let mut result = RoomBriefing::default();
    let Some(room) = session.campaign_room() else {
        return result;
    };
    let Some(series) = protocol.and_then(|p| selected_series(&p.campaign_catalog, room)) else {
        return result;
    };
    let Some(index) = series.manifest.stage_index(room.stage()) else {
        return result;
    };
    result.faction = fixed_role(&series.manifest.stages[index]);
    let (Some(keys), Some(table)) = (series.mission_keys.get(index), strings.table()) else {
        return result;
    };
    result.chapter = table
        .get(&format!("{}Sav", keys.title))
        .and_then(|s| s.split_once(" - "))
        .map_or("", |(chapter, _)| chapter.trim())
        .to_owned();
    let text = |key: &'a str| table.get(key).unwrap_or("").trim();
    result.set_text(text(&keys.briefing), text(&keys.objectives));
    result
}

impl<'a> RoomBriefing<'a> {
    fn set_text(&mut self, briefing: &'a str, objectives: &'a str) {
        // The longer briefing repeats the loading screen's numbered tasks
        // and sometimes adds a hint. Keep the introduction and the tasks once.
        self.summary = "";
        self.objectives.clear();
        let mut after_gap = false;
        for line in objectives.trim().lines().map(str::trim) {
            if line.is_empty() {
                after_gap = true;
                continue;
            }
            let numbered = line.split_once([':', '：']).filter(|(prefix, body)| {
                prefix.trim_end().ends_with(char::is_numeric) && !body.trim().is_empty()
            });
            // A translation may space out the numbered tasks. The separate
            // hint paragraph that follows them has no objective number.
            if after_gap && numbered.is_none() {
                break;
            }
            self.objectives
                .push(numbered.map_or(line, |(_, body)| body.trim_start()));
            after_gap = false;
        }
        let first = briefing.lines().next().unwrap_or("").trim();
        if first.is_empty() || objectives.starts_with(first) {
            return;
        }
        self.summary = first
            .split_inclusive(['.', '!', '?', '。', '！', '？'])
            .next()
            .unwrap_or(first);
    }
}

#[cfg(all(test, tests_app_online))]
mod tests {
    use super::RoomBriefing;

    #[test]
    fn blank_lines_between_translated_objectives_do_not_start_the_hint() {
        let mut view = RoomBriefing::default();
        view.set_text(
            "",
            "目标１：保护电厂\r\n \r\n目标２：守住大桥\r\n\r\n提示：请小心。",
        );
        assert_eq!(view.objectives, ["保护电厂", "守住大桥"]);
    }

    #[test]
    fn briefing_retains_the_localized_intro_and_numbered_tasks_once() {
        let mut view = RoomBriefing::default();
        view.set_text(
            "Reach the coast. Take a boat.\n\nTask 1: Find a ship",
            "Task 1: Find a ship\r\nTask 2: Hold the port\r\n\r\nHint: Leave at dawn",
        );
        assert_eq!(view.summary, "Reach the coast.");
        assert_eq!(view.objectives, ["Find a ship", "Hold the port"]);
        let mut view = RoomBriefing::default();
        view.set_text("保卫基地。后援即将抵达。", "目标１：保护电厂\n守住大桥");
        assert_eq!(view.summary, "保卫基地。");
        assert_eq!(view.objectives, ["保护电厂", "守住大桥"]);
        let mut view = RoomBriefing::default();
        view.set_text("Task 1: Hold", "Task 1: Hold");
        assert!(view.summary.is_empty());
        assert_eq!(view.objectives, ["Hold"]);
    }
}

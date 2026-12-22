//! The host approves a specific loss of seats. The room stays live while
//! the question is open, so compare the final proposal with that answer.

use super::super::{RandomMapSetupModalState, SkirmishShellState};
use super::{ChooseMapModalState, ChooseMapPrompt, ChooseMapPromptKind, ChooseMapSelection};
use crate::skirmish_launch::SkirmishLaunchSession;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Changes {
    mode: i32,
    file: Option<String>,
    removed: Vec<String>,
    watching: Vec<String>,
    computers: Vec<u8>,
}

impl Changes {
    fn between(before: &SkirmishLaunchSession, after: &SkirmishLaunchSession) -> Option<Self> {
        let mut removed = Vec::new();
        let mut watching = Vec::new();
        // Changing maps never compacts the participant list. A kick only
        // clears the row until the network service reports the departure.
        for (old, new) in before.humans.iter().zip(&after.humans) {
            if old.raw_slot_index.is_none() {
                continue;
            }
            if new.raw_slot_index.is_none() {
                removed.push(old.name.clone());
            } else if !old.is_observer() && new.is_observer() {
                watching.push(old.name.clone());
            }
        }
        let computers = if before.mode.class.uses_cooperative_setup() {
            // Mission opponents are part of the co-op launch only.
            Vec::new()
        } else {
            before
                .opponents
                .iter()
                .map(|ai| ai.raw_slot_index)
                .filter(|&row| !after.opponents.iter().any(|ai| ai.raw_slot_index == row))
                .collect()
        };
        if removed.is_empty() && watching.is_empty() && computers.is_empty() {
            return None;
        }
        Some(Self {
            mode: after.mode.id,
            file: after.selected_map_file.clone(),
            removed,
            watching,
            computers,
        })
    }

    fn prompt(&self) -> ChooseMapPromptKind {
        if self.removed.is_empty() && self.watching.is_empty() {
            ChooseMapPromptKind::EjectAi
        } else {
            ChooseMapPromptKind::EjectPlayers
        }
    }

    fn notice(&self) -> String {
        use crate::i18n::{tr, tr_fill};
        let mut lines = Vec::new();
        for (label, names) in [
            ("VERA:Kick", &self.removed),
            ("VERA:MoveToSpectators", &self.watching),
        ] {
            if !names.is_empty() {
                lines.push(format!("{} · {}", tr(label), brief_names(names)));
            }
        }
        if !self.computers.is_empty() {
            let count = tr_fill("VERA:LobbyAiCount", &[("count", &self.computers.len())]);
            lines.push(format!("{} · {count}", tr("VERA:RemoveSlot")));
        }
        lines.join("\n")
    }
}

// Keep a full room inside the confirmation box. Compare the complete
// roster above, even when only the first names fit on screen.
fn brief_names(names: &[String]) -> String {
    let mut shown = Vec::new();
    for name in names.iter().take(2) {
        let mut chars = name.chars().filter(|c| !c.is_control());
        let mut short = chars.by_ref().take(14).collect::<String>();
        if chars.next().is_some() {
            short.push('…');
        }
        shown.push(short);
    }
    let mut text = shown.join(", ");
    if names.len() > shown.len() {
        text.push_str(&format!(" (+{})", names.len() - shown.len()));
    }
    text
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    Pending,
    Accepted,
    GuestLeft,
}

#[derive(Debug, Clone)]
pub(super) struct SeatChange {
    changes: Changes,
    decision: Decision,
    // While replacing the active seed, the editor has already slid out.
    // Keep its proposed preview here until the host answers.
    editor: Option<Box<RandomMapSetupModalState>>,
}

impl ChooseMapModalState {
    /// Preview only. A second Use Map starts a new decision.
    pub fn prompt_seat_changes(
        &mut self,
        selection: ChooseMapSelection,
        before: &SkirmishLaunchSession,
        after: &SkirmishLaunchSession,
    ) -> bool {
        self.seat_change = None;
        !self.accepts_seat_changes(selection, before, after)
    }

    /// Recheck the actual candidate after the slide and before publishing a
    /// generated map. A proposal that changed needs a fresh answer.
    fn accepts_seat_changes(
        &mut self,
        selection: ChooseMapSelection,
        before: &SkirmishLaunchSession,
        after: &SkirmishLaunchSession,
    ) -> bool {
        let Some(changes) = Changes::between(before, after) else {
            self.seat_change = None;
            return true;
        };
        if self.seat_change.as_ref().is_some_and(|answer| {
            answer.decision == Decision::Accepted && answer.changes == changes
        }) {
            return true;
        }
        self.message_box = Some(ChooseMapPrompt {
            selection,
            kind: changes.prompt(),
        });
        self.seat_change = Some(SeatChange {
            changes,
            decision: Decision::Pending,
            editor: None,
        });
        false
    }

    /// A replacement guest can use the same name after a departure.
    pub fn guest_left(&mut self, name: &str) {
        if let Some(question) = self.seat_change.as_mut()
            && question
                .changes
                .removed
                .iter()
                .chain(&question.changes.watching)
                .any(|n| n == name)
        {
            question.decision = Decision::GuestLeft;
        }
    }

    pub fn seat_change_notice(&self) -> Option<String> {
        self.seat_change
            .as_ref()
            .map(|question| question.changes.notice())
    }

    pub fn accept_map_prompt(&mut self) {
        if let Some(ChooseMapPrompt {
            kind: ChooseMapPromptKind::EjectAi | ChooseMapPromptKind::EjectPlayers,
            ..
        }) = self.message_box.take()
            && let Some(question) = self.seat_change.as_mut()
            && question.decision == Decision::Pending
        {
            question.decision = Decision::Accepted;
        }
    }
}

impl SkirmishShellState {
    /// The seed and preview files of an active room are shared with its
    /// guests. Wait for consent before overwriting either of them.
    pub fn approve_or_defer_generator(
        &mut self,
        selection: ChooseMapSelection,
        before: &SkirmishLaunchSession,
        after: &SkirmishLaunchSession,
    ) -> bool {
        let Some(chooser) = self.choose_map_modal.as_mut() else {
            return false;
        };
        if chooser.accepts_seat_changes(selection, before, after) {
            return true;
        }
        if let Some(question) = chooser.seat_change.as_mut() {
            question.editor = self.random_map_setup_modal.take().map(Box::new);
        }
        false
    }

    /// Put the suspended editor back for its normal acceptance or teardown.
    pub fn answer_deferred_generator(&mut self, accept: bool) -> bool {
        let Some(chooser) = self.choose_map_modal_mut() else {
            return false;
        };
        let Some(editor) = chooser
            .seat_change
            .as_mut()
            .and_then(|question| question.editor.take())
        else {
            return false;
        };
        if accept {
            chooser.accept_map_prompt();
        } else {
            chooser.close_prompt();
        }
        self.set_random_map_setup_modal(Some(*editor));
        true
    }

    pub fn accepts_map_seat_changes(
        &mut self,
        selection: ChooseMapSelection,
        before: &SkirmishLaunchSession,
        after: &SkirmishLaunchSession,
    ) -> bool {
        if let Some(modal) = self.choose_map_modal_mut() {
            if !modal.accepts_seat_changes(selection, before, after) {
                return false;
            }
            modal.seat_change = None;
            return true;
        }
        // A scripted setup can choose a map without opening the dialog.
        // It may adjust its computers but has no approval to displace people.
        Changes::between(before, after)
            .is_none_or(|changes| changes.prompt() == ChooseMapPromptKind::EjectAi)
    }
}

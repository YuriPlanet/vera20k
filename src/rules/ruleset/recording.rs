//! What a match played from a CnCNet recording does differently, one named
//! behaviour each. Code outside this file asks for the behaviour, never for
//! the recording or its client.

use super::RuleSet;
use crate::rules::cncnet_client::CncnetClient;
use crate::rules::recording_rules::RecordingRules;

impl RuleSet {
    /// `None` in every match but one played from a CnCNet recording.
    pub fn recording(&self) -> Option<RecordingRules> {
        self.recording
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_recording_for_test(&mut self, recording: Option<RecordingRules>) {
        self.recording = recording;
    }

    /// Whether Phobos plays as VERA follows it. The CnCNet clients ship
    /// Phobos 0.4.0.2, which lacks its later changes, so a recording made
    /// with one plays without them.
    pub(super) fn newer_phobos(&self) -> bool {
        self.phobos && self.recording.is_none()
    }

    fn recorded_with(&self, client: CncnetClient) -> bool {
        self.recording
            .is_some_and(|recording| recording.client() == client)
    }

    /// Whether a crashing aircraft outside the playable area (`LocalSize=`)
    /// meets its impact at once, as the 9.5.4 client's hook at `0x004CD797`
    /// makes it. [`Self::lands_off_map_fly_wreck`] is the wider `Size=` test.
    pub fn lands_fly_wreck_outside_playfield(&self) -> bool {
        self.recorded_with(CncnetClient::V9_5_4)
    }

    /// `Some` when the client's start of a match spends object IDs the
    /// original's own start does not: as many as one more pass of houses and
    /// cells takes before the map's own rules are read, this many more, and a
    /// second set of animations for each building on the map. Measured on both
    /// clients' recordings of two players; what the last few belong to is not
    /// known.
    pub fn client_opening_ids(&self) -> Option<u32> {
        self.recording.map(|_| if self.ra2() { 8 } else { 11 })
    }

    /// Whether a new production line takes an object ID before the object it
    /// builds, as the original's `FactoryClass` does. VERA's takes none.
    pub fn factories_take_object_ids(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether the end of a match flags only this computer's own player, as
    /// the original does (`0x004FC680`). VERA flags every player, which would
    /// refuse a recorded self-destruct of the opponent afterwards.
    pub fn flags_only_own_result(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether each planned waypoint leg is a recorded order. The match must
    /// not send its own as well.
    pub fn plan_legs_are_recorded(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether the frame checksum is the original's own: its terms alone, over
    /// its display order, so that it can be compared with a recorded one. The
    /// match keeps that order next to its own, which it does not change.
    pub fn folds_original_checksum(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a chat message's record draws its random numbers.
    pub fn draws_for_recorded_chat(&self) -> bool {
        self.recording.is_some()
    }
}

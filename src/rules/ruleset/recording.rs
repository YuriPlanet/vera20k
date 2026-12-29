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
}

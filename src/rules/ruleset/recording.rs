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

    /// Whether a player's finished soldier, vehicle, ship or aircraft leaves
    /// the factory in the frame it is done, as the CnCNet client's hook at
    /// `0x0055B68D` makes it. Its recordings hold no order for that.
    pub fn finished_units_leave_by_themselves(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a finished unit that cannot leave stays in its factory and
    /// tries again. The original refunds it (`0x004FB595`).
    pub fn keeps_units_that_cannot_leave(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether an order for one more of the unit that waits, finished, in its
    /// factory joins the queue. The original drops it (`0x004FA5A8`).
    pub fn queues_behind_a_finished_unit(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether production checks a type's prerequisites again before it
    /// starts one, a queued one included (`0x004FA35D`).
    pub fn checks_prerequisites_at_start(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a queue goes on with its next entry when the first is refused,
    /// as the 9.5.4 client's hook at `0x004CA5A0` makes it. In the original
    /// the rest of the queue then waits for ever.
    pub fn skips_refused_queue_entries(&self) -> bool {
        self.recorded_with(CncnetClient::V9_5_4)
    }

    /// Whether an enemy's unit in front of a war factory leaves its door
    /// free, as the client's hook at `0x0044DE27` has it. The original waits
    /// for any unit.
    pub fn enemies_do_not_hold_the_door(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a unit told to enter something while it leaves its war factory
    /// lets go of the factory outside it (`0x0073A7E0`). The original keeps
    /// the two tied, and the factory shut. The 9.5.4 client waits while the
    /// unit has `more_stops` to make.
    pub fn entering_unit_frees_its_factory(&self, more_stops: bool) -> bool {
        self.recorded_with(CncnetClient::V9_5_3)
            || (self.recorded_with(CncnetClient::V9_5_4) && !more_stops)
    }

    /// Whether a building's free unit is also tried around the foundation
    /// before it is refunded (`0x00446E71`).
    pub fn places_free_units_around_the_building(&self) -> bool {
        self.recording.is_some()
    }

    /// How many cells farther away than the nearest refinery a free one may be
    /// for a full Chrono Miner to go there, `[General]
    /// ChronoHarvDetourDistance=`. Only the clients read the key (hooks at
    /// `0x0073EB4F`, `0x0073EB84` and `0x0073ECD0`); `None` is no limit.
    pub fn chrono_miner_detour(&self) -> Option<i32> {
        let cells = self.general.chrono_harv_detour_distance;
        (self.recording.is_some() && cells >= 0).then_some(cells)
    }

    /// Whether a miner that finds no ore goes on looking, as the 9.5.4
    /// client's hook at `0x0073EEA6` makes it. The original sends it to Guard.
    pub fn miners_keep_looking_for_ore(&self) -> bool {
        self.recorded_with(CncnetClient::V9_5_4)
    }

    /// Whether any player's miner on Guard beside its own refinery goes back
    /// to work, as the 9.5.4 client's jump at `0x00740943` has it. The
    /// original does that for Chrono Miners only.
    pub fn every_miner_resumes_beside_its_refinery(&self) -> bool {
        self.recorded_with(CncnetClient::V9_5_4)
    }

    /// Whether an `Inviso=yes` shot's impact is moved a little before the
    /// original chooses its animation (`0x00469AC1`), which draws a random
    /// number each time. The newer Phobos skips that and moves each animation.
    pub fn scatters_invisible_impacts(&self) -> bool {
        !self.newer_phobos()
    }

    /// Whether the fires that a `Scorch=` or `Flamer=` animation lights draw
    /// all their random numbers from the match, as in the clients' Phobos.
    /// The newer one takes most of them from a copy.
    pub fn fire_anims_draw_from_the_match(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a death weapon's bullet goes off like any other: where the
    /// object died, once per `Cluster=`, drawing the next place after each.
    /// The clients' Phobos has it so (hook at `0x0070D77F`).
    pub fn explodes_death_weapon_bullets(&self) -> bool {
        self.phobos && self.recording.is_some()
    }

    /// Whether a death weapon's bullet takes an object ID, as in the original
    /// (`0x0046B050`). Without it every later object has a lower one than in
    /// the recording.
    pub fn numbers_death_weapon_bullets(&self) -> bool {
        self.recording.is_some()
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

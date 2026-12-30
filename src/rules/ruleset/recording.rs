//! What a match played from a CnCNet recording does differently, one named
//! behaviour each. Code outside this file asks for the behaviour, never for
//! the recording or its client.

use super::RuleSet;
use crate::rules::cncnet_client::CncnetClient;
use crate::rules::recording_rules::RecordingRules;
use crate::util::native_x87::NativeF64Bits;

impl RuleSet {
    /// `None` in every match but one played from a CnCNet recording.
    pub fn recording(&self) -> Option<RecordingRules> {
        self.recording
    }

    /// The one writer of [`Self::recording`].
    pub(in crate::rules) fn apply_recording(&mut self, recording: Option<RecordingRules>) {
        self.recording = recording;
        self.terrain_rules.follow_recording(recording);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_recording_for_test(&mut self, recording: Option<RecordingRules>) {
        self.apply_recording(recording);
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

    /// Whether a blast that has asked for airborne units leaves out those still
    /// in a cell's list, so that a unit just taking off is hurt once. Phobos
    /// has it (hook at `0x00489710`) since after 0.4.0.2.
    pub fn blasts_hurt_low_flyers_once(&self) -> bool {
        self.newer_phobos()
    }

    /// Whether Stop makes an aircraft forget the area it guards, as it does
    /// other units. Phobos has it since after 0.4.0.2.
    pub fn stopped_aircraft_forget_their_post(&self) -> bool {
        self.newer_phobos()
    }

    /// Whether a vehicle that is Deactivated (a Robot Tank without its Control
    /// Center) or under EMP gives its turret no new direction, as the clients'
    /// Phobos has it (hook at `0x00736990`). Later Phobos asks for EMP alone.
    pub fn powerless_turrets_hold(&self) -> bool {
        self.phobos && self.recording.is_some()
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

    /// Whether a war factory with nothing to deliver looks for a vehicle stuck
    /// in it every 15 frames, as the clients' Phobos does (hook at
    /// `0x00450248`), and lets it go or opens its door for it. Later Phobos has
    /// no such timer.
    pub fn frees_stuck_vehicles_on_a_timer(&self) -> bool {
        self.phobos && self.recording.is_some()
    }

    /// Whether a unit told to enter something while it leaves its war factory
    /// lets go of the factory outside it (`0x0073A7E0`). The original keeps
    /// the two tied, and the factory shut. The 9.5.4 client waits while the
    /// unit has `more_stops` to make.
    pub fn entering_unit_frees_its_factory(&self, more_stops: bool) -> bool {
        self.recorded_with(CncnetClient::V9_5_3)
            || (self.recorded_with(CncnetClient::V9_5_4) && !more_stops)
    }

    /// Whether a vehicle whose shot is refused because it does not face the
    /// target yet starts to turn as Phobos has it (hook at `0x00736F78`): by
    /// Phobos's own direction and from its own place in an unfinished turn.
    /// Either is at most a fraction of a degree off the original's.
    pub fn refused_shots_turn_as_phobos(&self) -> bool {
        self.phobos && self.recording.is_some()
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

    /// Whether a type's weapon range on guard is its current turret's. The
    /// original (`0x00707ED0`) and the clients' Phobos take the wider of its
    /// two weapons.
    pub fn guards_with_the_turrets_weapon(&self) -> bool {
        self.newer_phobos()
    }

    /// Whether the time to the next target scan has its own values for an
    /// attack-move and a type. The original (`0x0070983A`) and the clients'
    /// Phobos go by the mission alone.
    pub fn scan_delay_heeds_attack_move(&self) -> bool {
        self.newer_phobos()
    }

    /// Whether a unit that has warped shows `WarpIn=`. The clients' Phobos
    /// changes that for a unit's own warp (hook at `0x00719742`) and not for
    /// the Chronosphere's, which stays `WarpOut=` (`0x00719B7C`).
    pub fn arrival_plays_warp_in(&self, chronosphere: bool) -> bool {
        self.phobos && (self.newer_phobos() || !chronosphere)
    }

    /// Whether spy and airstrike planes enter facing north and turn in
    /// flight, as in the original (`0x0065E9CE`). The clients' Phobos turns
    /// only one with `SpawnDistanceFromTarget=`, once it is placed.
    pub fn reinforcements_enter_facing_north(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether paradrop planes enter as without Phobos: with Ares facing away
    /// from their edge, and whatever `SpawnDistanceFromTarget=` and
    /// `SpawnHeight=` say. The clients' Phobos places only spy and airstrike
    /// planes (`0x0065E997`, `0x0065EB8D`).
    pub fn recorded_phobos_leaves_paradrops(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a landing aircraft turns as Phobos 0.4.0.2 has it (hook at
    /// `0x004CF31C`): to north, then to its landing direction once over the
    /// destination, even while the original would hold its facing. `PoseDir=`
    /// is a direction in 256 steps there.
    pub fn lands_as_older_phobos(&self) -> bool {
        self.phobos && self.recording.is_some()
    }

    /// Whether `Sinkable=` decides if a destroyed vehicle sinks. Without it a
    /// ship of exactly `ShipSinkingWeight=` sinks (`0x00737DE2`).
    pub fn reads_sinkable(&self) -> bool {
        self.newer_phobos()
    }

    /// Whether a ship destroyed on a bridge does not sink, as in the clients'
    /// Phobos (hook at `0x00737E2A`).
    pub fn wrecks_stay_on_bridges(&self) -> bool {
        self.phobos && self.recording.is_some()
    }

    /// Whether a destroyed object throws its debris as Phobos 0.4.0.2 has it
    /// (hook at `0x00702299`), which draws its own count of random numbers.
    pub fn throws_debris_as_older_phobos(&self) -> bool {
        self.phobos && self.recording.is_some()
    }

    /// Whether a destroyed, sold or packed building takes its animations
    /// along at once, as in the clients' Phobos (hook at `0x00445D87`). The
    /// original keeps them until it deletes the building, a frame later.
    pub fn removed_buildings_take_their_anims(&self) -> bool {
        self.phobos && self.recording.is_some()
    }

    /// Whether the price of one step of a building's repair is multiplied in
    /// Phobos's own arithmetic (hook at `0x007120DD`). The clients' Phobos
    /// lacks that hook.
    pub fn shares_repair_cost_in_binary64(&self) -> bool {
        self.newer_phobos()
    }

    /// `RepairPercent=`, or a service depot's own `authored` one. The
    /// clients' Phobos reads every such value itself (hook at `0x005283D0`)
    /// and takes a percentage times 0.01 in single precision: 15% becomes a
    /// little less than .15, so that a step of 40 credits costs 5, not 6.
    pub fn repair_percent(&self, authored: Option<f64>) -> f64 {
        self.percent_as_read(authored.unwrap_or(self.general.repair_percent))
    }

    /// `[General] HoverDampen=`, read as [`Self::repair_percent`] is.
    pub fn hover_dampen(&self) -> NativeF64Bits {
        let authored = f64::from_bits(self.general.hover_dampen.bits());
        NativeF64Bits::from_bits(self.percent_as_read(authored).to_bits())
    }

    fn percent_as_read(&self, percent: f64) -> f64 {
        // A value without a percent sign is a widened f32 in both readers.
        if self.recording.is_none() || !self.phobos || f64::from(percent as f32) == percent {
            return percent;
        }
        f64::from((percent / 0.01) as f32 * 0.01_f32)
    }

    /// Whether a fall that ends as a bomb, as when a bridge collapses, takes
    /// `FallingDownDamage=`. The original (`0x005F402B`) and the clients'
    /// Phobos take the object's whole health, and its crew does not escape.
    pub fn reads_falling_down_damage(&self) -> bool {
        self.newer_phobos()
    }

    /// Whether a second blast on a radiation field adds to every cell's old
    /// level, up to `RadLevelMax=`, until the field's next decay. The clients'
    /// Phobos means to take the old level away first, but reads the number of
    /// decay steps from the low half of a double, which is 0 (hook at
    /// `0x0065BC6E`, `0x0065BBB9`).
    pub fn merged_radiation_keeps_old_levels(&self) -> bool {
        self.phobos && self.recording.is_some()
    }

    /// Whether a random crate's cell is drawn as the clients' Phobos does it
    /// (hook at `0x0056BD8B`): each attempt takes two numbers, and one outside
    /// the playable area is spent. VERA draws again within the attempt.
    pub fn draws_crate_cells_as_older_phobos(&self) -> bool {
        self.phobos && self.recording.is_some()
    }

    /// Whether a base-healing crate spares units at full health the scatter
    /// that damage of 0 gives them (`0x00482C61`). The clients' Phobos has no
    /// `HealBaseNoScatter=`.
    pub fn healing_crate_spares_healthy_units(&self) -> bool {
        self.newer_phobos() && self.crate_rules.heal_base_no_scatter.unwrap_or(true)
    }

    /// Whether an aircraft asleep with a destination other than its dock wakes
    /// at once. In the original (`0x005B2E10`) and the clients' Phobos every
    /// one sleeps its 450 frames.
    pub fn sleeping_aircraft_mind_destination(&self) -> bool {
        self.newer_phobos()
    }

    /// Whether the shot of a vehicle, soldier or aircraft without a turret
    /// leaves from its hull. Older Phobos keeps the original's way
    /// (`0x006F3C52`), where `TurretOffset=` moves it even then.
    pub fn turretless_shots_leave_the_hull(&self) -> bool {
        self.newer_phobos()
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

    /// Whether the match was played in the client's Red Alert 2 mode. It runs
    /// in gamemd.exe, so [`Self::ra2`] says no; the behaviours below are the
    /// ones the client itself takes from Red Alert 2.
    fn client_ra2_mode(&self) -> bool {
        self.recording.is_some_and(RecordingRules::ra2_mode)
    }

    /// Whether infantry go prone without `Crawls=`, as in game.exe. The
    /// client's Red Alert 2 mode skips gamemd's test (`0x0051D77A`).
    pub fn prone_needs_no_crawls(&self) -> bool {
        self.ra2() || self.client_ra2_mode()
    }

    /// Whether a mind controller holds one victim whatever its weapon's
    /// `Damage=`, as in game.exe. The client's Red Alert 2 mode writes the same
    /// limit into gamemd (`0x004717DC`).
    pub fn mind_controllers_hold_one(&self) -> bool {
        self.ra2() || self.client_ra2_mode()
    }

    /// Whether an Ore Purifier adds nothing to a harvester's unload while its
    /// owner is short of power, as the client's Red Alert 2 mode has it (hook
    /// at `0x0073E3DB`).
    pub fn purifiers_need_full_power(&self) -> bool {
        self.client_ra2_mode()
    }

    /// Whether an active Psychic Sensor also shows disguised units in its
    /// circle, as the client's Red Alert 2 mode has it (`0x0045591E`,
    /// `0x004557B7`). The separate disguise circle of a building
    /// (`0x00455980`, `0x00455A80`) is then unused.
    pub fn sensor_arrays_reveal_disguises(&self) -> bool {
        self.client_ra2_mode()
    }

    /// `Some` when the client's start of a match spends object IDs the
    /// original's own start does not: as many as one more pass of houses and
    /// cells takes before the map's own rules are read, this many more, and a
    /// second set of animations for each building on the map. Measured on both
    /// clients' recordings of two players; what the last few belong to is not
    /// known.
    pub fn client_opening_ids(&self) -> Option<u32> {
        self.recording
            .map(|recording| if recording.ra2_mode() { 8 } else { 11 })
    }

    /// Whether a unit a Magnetron drops outside the playable area crushes what
    /// stands below, or finds its landing cell, while it is still high up, as
    /// the 9.5.4 client's hook at `0x0054CC16` makes it. Its own impact stays
    /// on the ground (`0x0054D01E`), so a wreck falls as in the original.
    pub fn drops_meet_ground_outside_playfield(&self) -> bool {
        self.recorded_with(CncnetClient::V9_5_4)
    }

    /// Whether passengers of a cloaked open-topped vehicle may fire, as both
    /// clients' hook at `0x006FCA26` has it. Ares refuses them.
    pub fn riders_fire_from_cloaked_transport(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a parasite takes its victim's new place only while it is in
    /// limbo, as the 9.5.4 client's hook at `0x004DB874` has it. Ares
    /// ([`Self::parasite_follows_set_location`]) also moves one on the map.
    pub fn parasite_follows_only_in_limbo(&self) -> bool {
        self.recorded_with(CncnetClient::V9_5_4)
    }

    /// Whether each ship and hover unit leaves its wake in its own turn, as the
    /// original's locomotors do. VERA leaves them all after the last turn,
    /// which gives a wake a later ID than what the other turns made.
    pub fn wakes_follow_each_mover(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a building enters the Display and Logic lists as soon as it is
    /// marked on its cells, as the original's `ObjectClass::Unlimbo` has it
    /// (`0x005F4FE2`, `0x005F5040`). VERA enters it after the rest of its
    /// Unlimbo, behind the animations that a building of the map opens with
    /// (`0x00440D61`, `0x00440E76`). One that replaces them in its own turn
    /// then makes the next objects miss theirs.
    pub fn buildings_take_turns_before_their_first_anims(&self) -> bool {
        self.recording.is_some()
    }

    /// The same for infantry, vehicles and aircraft. A Chrono Legionnaire that
    /// leaves the Barracks for a rally point where others stand makes them warp
    /// away; the original has him in the lists before their animations.
    pub fn units_take_turns_before_what_they_add(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a map's own triggers draw their random timers (event 51) after
    /// the starting units, the free crates and the secret labs, as the
    /// original's `Fill_In_Data` does (`0x00684D47..0x00684EC1`). VERA draws
    /// them once the map's objects stand.
    pub fn map_timers_draw_after_the_starting_units(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether the passengers of an aircraft that retreats off the map are
    /// gone at once, as in the original (`0x004CD5AE`), and no longer in the
    /// checksum of that frame. VERA removes them at the frame's end.
    pub fn retreating_passengers_go_at_once(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether an animation built at the zero coordinate, such as the explosion
    /// of a unit that dies inside its factory, stays off the map and out of the
    /// turn order for good, as in the original (`0x005F4EEF`). VERA plays it in
    /// the corner of the map, where nobody sees it, and it ends.
    pub fn leaves_anims_at_zero_unplaced(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether the passengers of an open-topped vehicle hidden behind a
    /// building show no marker (`[General] Behind=`) of their own beside the
    /// vehicle's, as Ares has it (hook at `0x006FA2C7`).
    pub fn open_topped_riders_show_no_marker(&self) -> bool {
        self.ares && self.recording.is_some()
    }

    /// Whether the slaves of a Slave Miner whose production is lost or cancelled
    /// are deleted at the end of the frame, as in the original
    /// (`0x006B0B81..0x006B0B90`). VERA deletes them with the miner. Nobody
    /// sees them either way.
    pub fn deletes_an_abandoned_miners_slaves_late(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a vehicle that boards a closed transport still updates its gun
    /// and turret on that frame. After its Foot AI the original asks only
    /// whether it is alive (`0x007365BB`). Nobody sees the last degree of a
    /// turret that has just gone inside.
    pub fn boarding_units_finish_their_turn(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether the passengers of an open-topped vehicle limit its range by the
    /// weapons they fire from inside, as with Phobos (hook at `0x007012C2`).
    /// The original and VERA count each passenger's current weapon.
    pub fn transports_range_by_the_weapons_fired_inside(&self) -> bool {
        self.phobos && self.recording.is_some()
    }

    /// Whether a harvester linked to a refinery unloads only into that one, and
    /// only on its `DockUnloadCell=`. The original pays the building west of the
    /// harvester (`0x0073E2BF`), whichever it is linked to. In recordings a
    /// Chrono Miner sent to another refinery while it unloads stops at once.
    pub fn miners_unload_only_at_their_own_refinery(&self) -> bool {
        self.ares && self.recording.is_some()
    }

    /// Whether a repair IFV takes the first damaged friendly vehicle its search
    /// meets, in range or not. Ares sends a healing vehicle past the original's
    /// test of its ally (`0x006F7FC5..0x006F7FDD`) to the end of the function
    /// (`0x006F7FDF`), with the score still at zero. VERA's IFVs take the ally
    /// with the highest score within range.
    pub fn repair_ifvs_take_the_first_friend(&self) -> bool {
        self.ares && self.recording.is_some()
    }

    /// Whether a mind-controlled unit that goes into a Grinder keeps its place
    /// with its controller until it is deleted at the end of the frame, so that
    /// a full controller looks for its next victim a frame later. With Ares
    /// (`0x005F6612`) and Phobos (`0x005F530B`) such a unit is announced as gone
    /// only by its destructor. The original and VERA free the place at once.
    pub fn captives_leave_their_controller_when_deleted(&self) -> bool {
        self.ares && self.phobos && self.recording.is_some()
    }

    /// Whether a harvester called away while it unloads leaves the refinery's
    /// unload animation running, once it has broken contact with the refinery.
    /// The original ends the animation of the building west of the harvester
    /// without asking for a contact (`0x00741BDB..0x00741C23`), but Ares has a
    /// hook on that lookup, and in a recording of the 9.5.3 client the
    /// animation goes on.
    pub fn undocked_miners_leave_the_unload_anim(&self) -> bool {
        self.ares && self.recording.is_some()
    }

    /// Whether a mode that a building under sale has queued starts at its own
    /// frame rate, as it does in recordings of clients with Ares: the building's
    /// turn starts it (`0x0043FFB4..0x00440042`) past the place (`0x00447A63`)
    /// where Ares puts the sale's rate. In other matches with Ares it starts at
    /// the sale's rate, which can move the end of a sale by a frame.
    pub fn queued_building_modes_keep_their_rate(&self) -> bool {
        self.ares && self.recording.is_some()
    }

    /// Whether a damaged building picks its smoke from
    /// `DamageParticleSystems=` as written. The original gathers the list from
    /// its end (`0x007028A0..0x00702932`), but Ares has a hook just before
    /// (`0x00702894`), and recordings give buildings the smoke that the
    /// written order gives.
    pub fn buildings_list_damage_smoke_first_to_last(&self) -> bool {
        self.ares && self.recording.is_some()
    }

    /// Whether a parasite follows every step of a victim on foot
    /// (`SetLocation` at `0x0075C20F`), not only those into another cell. The
    /// checksum holds a parasite's coordinate even in limbo.
    pub fn parasite_follows_inside_a_cell(&self) -> bool {
        self.recording.is_some() && self.parasite_follows_set_location()
    }

    /// Whether a Chronosphere passenger whose landing cell is taken looks for
    /// a free one in the zone it lands in, and stays where it is when there is
    /// none, as the 9.5.4 client's hooks at `0x007184CE` and `0x007185DA` have
    /// it. The original looks in the zone it leaves, and then lands on (0, 0).
    pub fn warp_without_room_stays(&self) -> bool {
        self.recorded_with(CncnetClient::V9_5_4)
    }

    /// Whether a soldier leaving a cell resets its infantry owner when only
    /// trees still hold sub-cells there, as the 9.5.4 client's hook at
    /// `0x005218C2` does.
    /// [`Self::counts_cell_infantry_for_owner_reset`] counts heads instead.
    pub fn trees_hold_no_cell_owner(&self) -> bool {
        self.recorded_with(CncnetClient::V9_5_4)
    }

    /// Whether a new production line takes an object ID before the object it
    /// builds, as the original's `FactoryClass` does. VERA's takes none.
    pub fn factories_take_object_ids(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a production line that a lost factory leaves empty stays, so
    /// that the next order after a new factory takes no object ID for it. The
    /// original deletes it (`0x0050928C..0x005092A0`). Ares has a hook on the
    /// first of these addresses, and in recordings the line outlives the last
    /// factory. A cancelled build or a delivered last unit still ends it.
    pub fn keeps_empty_production_lines(&self) -> bool {
        self.ares && self.recording.is_some()
    }

    /// Whether a bridge cell that is damaged or loses its deck gets its
    /// passability and zones at once, as both clients' hooks after these
    /// writes do (`0x0056EFF2`..`0x005778BB`). The original leaves them until
    /// something else recalculates the cell.
    pub fn bridge_damage_updates_zones(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a cell gets its own terrain back with the removal of its crate,
    /// as both clients' hooks at `0x004A1BEF` and `0x0056C1DA` have it. The
    /// original keeps the land type of the crate's overlay.
    pub fn crate_removal_updates_cell(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a unit driving onto a bridge looks for a firing cell from the
    /// zone of the deck, as both clients' hooks at `0x004D63D0` and
    /// `0x004D669E` have it. The original takes the ground's below the deck
    /// and drops the target.
    pub fn approach_searches_from_deck_ahead(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a unit that changes owner inside a tunnel stays off the map, as
    /// the 9.5.4 client's hooks at `0x00701664` and `0x00701681` keep it. The
    /// original marks it on the cell above.
    pub fn owner_change_keeps_tunnel_units_off_map(&self) -> bool {
        self.recorded_with(CncnetClient::V9_5_4)
    }

    /// Whether whoever aims at a wall lets go of it whenever it is removed, as
    /// the 9.5.4 client's hooks at `0x00480EF6` and `0x004808A9`..`0x00480952`
    /// have it. [`Self::detaches_destroyed_wall_targets`] covers a wall lost to
    /// damage; this also covers one that falls when its neighbour is sold,
    /// built over or, for a tower or gate, destroyed. Without it only a cell
    /// that a blast empties or that is sold itself is let go.
    pub fn releases_targets_with_each_wall(&self) -> bool {
        self.recorded_with(CncnetClient::V9_5_4)
    }

    /// Whether a blast that leaves a cell without its overlay, a wall or ore,
    /// makes everyone aiming at the cell let go (`0x004896B2`). The 9.5.4
    /// client jumps over that, as its walls do it themselves: who fires at a
    /// cell keeps firing when only its ore is gone.
    pub fn blast_releases_emptied_cells(&self) -> bool {
        !self.recorded_with(CncnetClient::V9_5_4)
    }

    /// Whether the end of a match flags only this computer's own player, as
    /// the original does (`0x004FC680`). VERA flags every player, which would
    /// refuse a recorded self-destruct of the opponent afterwards.
    pub fn flags_only_own_result(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a group move finds a place for every soldier, vehicle and
    /// aircraft it names, as the original does (`0x0064CE72`): one that changed
    /// hands since the click and a slave still move the group's centre and take
    /// a cell, whether or not they may carry the order out. Elsewhere VERA
    /// leaves them out, so that a modified client cannot shift a group.
    pub fn group_moves_place_every_foot(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether each planned waypoint leg is a recorded order. The match must
    /// not send its own as well.
    pub fn plan_legs_are_recorded(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a planned order that is refused because its target or its
    /// destination is gone ends its unit's wait for it, as the client's hook at
    /// `0x004C7225` has it. In the original the unit waits for ever.
    pub fn refused_plan_legs_end_the_wait(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether an order to a berserk object, to a slave or to a `Spawned=yes`
    /// type is refused, as the 9.5.4 client's hooks in `EventClass::Execute`
    /// have it (`0x004C6CF0`, `0x004C6D4D`, `0x004C6F12`, `0x004C71CA`,
    /// `0x004C74CB`, `0x004C76BC` and `0x004C7859`).
    pub fn refuses_orders_to_uncontrolled_objects(&self) -> bool {
        self.recorded_with(CncnetClient::V9_5_4)
    }

    /// Whether an order to an enslaved object is refused. VERA does that in
    /// every match of its own; the original carries such an order out, and
    /// with 9.5.4 [`Self::refuses_orders_to_uncontrolled_objects`] decides.
    pub fn slaves_refuse_orders(&self) -> bool {
        self.recording.is_none()
    }

    /// The recorded client's part of [`Self::credits_freed_slaves`].
    pub(super) fn recorded_client_credits_freed_slaves(&self) -> bool {
        self.recorded_with(CncnetClient::V9_5_4)
    }

    /// Whether an order to sell a vehicle or an aircraft asks it again whether
    /// it can be sold, as the 9.5.4 client's hook at `0x004C6F55` makes it.
    pub fn sell_orders_ask_the_unit_again(&self) -> bool {
        self.recorded_with(CncnetClient::V9_5_4)
    }

    /// Whether an order to sell a vehicle or an aircraft asks only for a
    /// building in its cell, as in the original (`0x004C6F5A..0x004C6F96`),
    /// which the 9.5.3 client leaves as it is. VERA also asks the types.
    pub fn sell_orders_ask_for_any_building(&self) -> bool {
        self.recorded_with(CncnetClient::V9_5_3)
    }

    /// Whether one Engineer captures a building in any condition. With Multi
    /// Engineer off the client sets `EngineerCaptureLevel=` to 1, because Ares
    /// does not read that option in a network match.
    pub fn one_engineer_captures(&self, multi_engineer: bool) -> bool {
        self.recording.is_some() && !multi_engineer
    }

    /// Whether Ares decides who leaves a destroyed vehicle or aircraft. The
    /// clients put the original's code back (`0x00737F97`, `0x0041668B`).
    pub fn ares_releases_survivors(&self) -> bool {
        self.ares() && self.recording.is_none()
    }

    /// Whether a vehicle may cross the open edge of an enemy's `Bib=yes`
    /// building, as in the original. Ares lets only allies, and the clients
    /// put the original's code back (`0x0073F7DD`).
    pub fn enemy_bibs_are_open(&self) -> bool {
        !self.ares() || self.recording.is_some()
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

    // The rest is where VERA plays differently from the original on purpose.
    // The ground itself is `TerrainRules::original_ground`.

    /// Whether Slave Miners and their slaves tell ore and deploy cells beyond
    /// a cliff from those on their own level. The original looks at distance
    /// alone (`0x006AF73B`, `0x006AFEC0`, `0x006B0062`, `0x006B01A3`,
    /// `0x006B03CF`).
    pub fn slave_miners_mind_cliffs(&self) -> bool {
        self.recording.is_none()
    }

    /// Whether a tank running down a soldier turns to where the soldier is
    /// once it reaches the cell it predicted. The original keeps the
    /// prediction.
    pub fn crushers_follow_their_victim(&self) -> bool {
        self.recording.is_none()
    }

    /// Whether a player's unit on attack-move fires back at a neutral
    /// attacker. The original answers only on Guard, Area Guard and Patrol
    /// (`0x007089E8..0x00708A26`).
    pub fn attack_move_answers_neutrals(&self) -> bool {
        self.recording.is_none()
    }

    /// Whether a tank's uphill and downhill speed on a bridge goes by the
    /// deck. The original compares the ground below (`0x004B3CEC`,
    /// `0x004B3D1A`).
    pub fn bridge_deck_sets_grade(&self) -> bool {
        self.recording.is_none()
    }

    /// Whether the Chronosphere moves a landing cell outside the playable
    /// area inside. The original and Ares land it there.
    pub fn chronosphere_keeps_to_playfield(&self) -> bool {
        self.recording.is_none()
    }

    /// Whether the stock path search holds the newest of the nodes an
    /// expansion makes, not the cheapest (`0x0042A05C`). It changes
    /// the order of nodes whose estimates are equal.
    pub fn path_search_holds_newest(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a received deploy order stops a vehicle that has nothing to
    /// deploy or unload, and drops its target. The original refuses only an
    /// aircraft by class (`0x004C777E`).
    pub fn deploy_order_stops_any_vehicle(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether the shared cell off the map has the speed row of its land for
    /// a unit already outside, as `0x0073FA9E..0x0073FAD0` and
    /// `0x0051C7AB..0x0051C7D3` read it. Otherwise nothing can stand there.
    pub fn off_map_cell_has_land_speed(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a hovercraft still sinking onto a Service Depot counts as
    /// powered when it is ordered away, and so gets no power back
    /// (`0x00742F65` asks Hover's `0x00516C70`).
    pub fn sinking_hover_counts_as_powered(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a building that a chrono weapon erases takes its animations along
    /// at once, as a destroyed one does. The recordings show it, without a
    /// known cause: the original keeps them until it deletes the building.
    pub fn erased_buildings_take_their_anims(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a vehicle launches both its missiles from the same place, as
    /// with Phobos 0.4.0.2, whose own launch point for vehicles (vtable
    /// `0x007F5D20`) forgets the art's `SecondSpawnOffset=`. The original and
    /// current Phobos move the second missile by it.
    pub fn vehicles_ignore_second_spawn_offset(&self) -> bool {
        self.phobos && self.recording.is_some()
    }

    /// Whether a tank that can disguise itself still checks its disguise in the
    /// turn in which it dies or goes into a building, and so draws for a new
    /// tree. The original does (`0x00736480..0x0073649C`). It shows on nothing
    /// but the order of the random numbers.
    pub fn removed_tanks_still_check_disguise(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a soldier in an open-topped transport that was destroyed earlier
    /// in the frame still looks for a target in his own turn, if his scan is
    /// due. The original tests whether he is alive only after the scan
    /// (`0x004DA539`, `0x006FA6AE..0x006FA735`). He is deleted at the end of the
    /// frame, so only the random numbers show it.
    pub fn removed_riders_still_scan(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a soldier inside a building who is told to scatter turns toward
    /// the cell he would walk to. `InfantryClass::Scatter` runs his locomotor
    /// without asking whether he is on the map (`0x0051D478`).
    pub fn soldiers_inside_turn_to_scatter(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether the turret of a vehicle that the Chronosphere takes away turns
    /// one step more in the frame in which it goes. The original tests for the
    /// warp before the vehicle's movement starts it (`0x00736317`,
    /// `0x007197D0`), and turns the turret after (`0x007365E8`).
    pub fn warping_turret_turns_once_more(&self) -> bool {
        self.recording.is_some()
    }

    /// Whether a vehicle that has deployed into a building drops its target and
    /// orders before it is deleted, as `0x007399E8` has it. Otherwise it still
    /// counts as aiming when its target dies in the same frame, which draws a
    /// random number more.
    pub fn deployed_vehicles_drop_their_target(&self) -> bool {
        self.recording.is_some()
    }
}

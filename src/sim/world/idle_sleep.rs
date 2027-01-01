//! An idle actor can count its mission visit without running its full turn.
//!
//! gamemd visits every Logic member every frame (`LogicClass::AI @
//! 0x0055AFB0`). Between its timers, an idle object's visit changes only its
//! per-visit counters: `TechnoClass::AI_Update`'s `+0xC4` increment
//! (`0x006FA646`) and, for a building, UpdateAnimation's relight sample
//! (`0x00450A47`). It draws nothing and nothing else reads those counters
//! until its own next turn. So the pass may skip such a visit when
//! - the object was marked asleep at the end of a full turn
//!   ([`sleep_after_turn`]), which names the first frame a timer
//!   of its own comes due;
//! - nothing has been handed it for writing since (`EntityStore` wakes it on
//!   every mutable hand-out);
//! - nothing it reads outside itself has changed: the client's pending voice
//!   set and its cell's hidden state (building changes wake affected actors, and
//!   an infantryman never sleeps on a cell that could hide him, where the
//!   Behind indicator reads how the screen shows him; a building stays
//!   awake where its next visit may act on the indicator: constructing it
//!   failed, and each try takes a native unique ID); a
//!   building's owner's power (the note compared at each visit); a ground
//!   building in an infantryman's cell, and radiation there on the frames it
//!   applies (both read at each visit); and nothing it writes outside itself
//!   has been undone: its team's leaving-map byte, which an infantryman in
//!   the playfield sets every visit. The one writer that clears it is the
//!   team's new mission target on the playfield, and a counted visit sets
//!   it again as the turn would, so the sleeper sleeps on
//!   (`Simulation::visit_sleeper`).
//!
//! The sleeper keeps its Logic slot, so the pass's cursor and its
//! removal-closes-the-gap rule are unchanged, and the world work each turn
//! ends with (the sound prefix, pending overlay Recalcs) still runs at its
//! slot. Sleeping and active actors share the same mission clock.
//!
//! The phased pass (`world::parallel_ai`) counts a sleeper's visit in its
//! first phase, at the sleeper's own place in Logic order, where its visit
//! would run. A building's visit is its whole turn there, so its count runs
//! the world work the turn ends with at that place too. An infantryman's
//! turn goes on in the movement and post-movement phases, so his count
//! stands for his first visit alone: it wakes him and hands him on to them
//! (`parallel_ai::counted_infantry_candidate`), and an order that reaches
//! him later in the frame is commenced on the same frame as when nothing
//! sleeps. The count stands for a resting turn, so a post-movement turn that
//! leaves him fit puts him back to sleep on the same frame.
//!
//! It marks plain buildings (no weapon, factory, super weapon or sound of
//! their own, empty, at full health, on Guard) and standing infantry (on
//! Guard or Area Guard, at full health, standing ready with no target,
//! order or fear). Everything else stays awake, and so does every object an
//! extension's per-visit step can act on ([`extension_ai_acts`]). A campaign
//! marks nothing (`TechnoClass` vt+0x4A0's shroud prelude runs every visit
//! there).
//!
//! [`Simulation::check_idle_sleep`] runs every turn the pass would skip and
//! panics if it changed anything but the visit counters: the object, the
//! state hash, or the Scenario or Main stream.

use super::{FrameEffects, Simulation};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::module_motion_active;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::radiation::RadiationState;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gap_generator::building_operational_state;
use crate::sim::world::gated::ReceiverFixture;
use crate::sim::world::object_turn::ground_building_in_cell;

/// The longest a sleeper goes without a full turn, whatever its timers say.
const SLEEP_CAP_FRAMES: u32 = 64;

/// The setting and its counters. Never saved or hashed.
#[derive(Debug, Default, Clone)]
pub(crate) struct IdleSleep {
    on: bool,
    pub(super) check: bool,
    /// Visits counted instead of run (or, when checking, run and compared).
    pub(super) counted: u64,
    /// Steady objects' AI visits counted instead of run (or, when checking,
    /// run and compared; `world::steady_ai`).
    pub(super) steady: u64,
    /// Steady objects' due Move handlers run with their planned visit
    /// instead of a serial one (`world::parallel_ai`).
    pub(super) steady_move_handlers: u64,
    /// Steady objects' due passive scans that found nothing, made with
    /// their planned visit instead of a serial one (`world::parallel_ai`).
    pub(super) steady_scans: u64,
    /// Steady objects' counted visits that recovered the estimated health
    /// (`world::steady_ai`, `world::parallel_ai`).
    pub(super) steady_recovers: u64,
    /// Steady objects' counted visits on a sixteenth frame with a target:
    /// the illegal drop, asked first, keeps it (`world::steady_ai`,
    /// `world::parallel_ai`). Check mode runs those visits and counts none.
    pub(super) steady_target_checks: u64,
    /// Quiet ground locomotor visits that took the resting fast path.
    pub(super) locomotor: u64,
    /// When checking: the frame after the last whose steady visit had the
    /// state hash compared too (`world::steady_ai`).
    pub(super) steady_hashed: u32,
}

/// What the pass does with a Logic slot before its turn.
pub(super) enum SleepVisit {
    /// Run the turn.
    Awake,
    /// The visit was counted; no turn.
    Counted,
    /// Run the turn and compare ([`finish_sleep_check`]).
    Check(Box<SleepCheck>),
}

/// An object's state before a checked turn or visit
/// ([`Simulation::sleep_check`]).
pub(super) struct SleepCheck {
    /// Whose check it is, for its panic: idle sleep's or a steady visit's.
    what: &'static str,
    /// The object the turn must leave.
    expected: GameEntity,
    /// The object's hot SoA components the turn must leave.
    expected_hot: crate::sim::entity_store::HotRow,
    /// The object's cloak column state the turn must leave.
    expected_cloak: Option<crate::sim::cloak_disguise::CloakRuntime>,
    /// The object's damage-fire column value the turn must leave.
    expected_damage_fires: vera20k_sim_world::sim::anim_class::damage_fire_state::DamageFires,
    /// The object's voxel-recoil column value the turn must leave.
    expected_voxel_recoil: Option<Box<crate::sim::game_entity::voxel_recoil_state::VoxelRecoil>>,
    /// The object's rocking column value the turn must leave.
    expected_rocking: Option<crate::sim::rocking::RockingState>,
    /// An inactive effect can still have a nonzero timer.
    expected_berserk: vera20k_sim_world::sim::combat::BerserkState,
    /// The object's low-bridge tube column value the turn must leave.
    expected_low_bridge_tube_state:
        Option<vera20k_sim_world::sim::movement::state::LowBridgeTubeMovementState>,
    /// The object's kratos aircraft-attitude column value the turn must leave.
    expected_kratos_aircraft_attitude:
        Option<vera20k_sim_world::sim::aircraft::kratos_attitude_state::KratosAircraftAttitude>,
    /// The object's parasite column value the turn must leave.
    expected_parasite: vera20k_sim_world::sim::combat::parasite_state::FootParasite,
    /// The object's production start price column value the turn must leave.
    expected_production_start_price: i32,
    /// The object's nominal-survivor column value the turn must leave.
    expected_nominal_survivor: bool,
    /// The object's building-entry column value the turn must leave.
    expected_building_entry: vera20k_sim_world::sim::building_entry_state::BuildingEntryLatches,
    /// The object's foot-air column value the turn must leave.
    expected_foot_air:
        Option<vera20k_sim_world::sim::game_entity::foot_air_state::FootAirState>,
    /// The object's gattling column value the turn must leave.
    expected_gattling: vera20k_sim_world::sim::combat::gattling_state::GattlingState,
    /// The object's rare-links column value the turn must leave.
    expected_rare_links: vera20k_sim_world::sim::game_entity_state::RareEntityLinks,
    /// The object's invulnerability column value the turn must leave.
    expected_invulnerability:
        Option<vera20k_sim_world::sim::superweapon::invulnerability_state::InvulnerabilityState>,
    /// The state hash's parts with the visit counted, if asked.
    hash: Option<super::world_hash::StateHashOwners>,
    scenario_rng: u64,
    main_rng: u64,
    logic_len: usize,
    entities: usize,
}

impl SleepCheck {
    /// Whether the check compares the state hash's parts: its world caller
    /// folds them after the turn for [`finish_sleep_check`].
    pub(super) fn hashes(&self) -> bool {
        self.hash.is_some()
    }
}

impl IdleSleep {
    /// Whether idle objects sleep, and units go quiet (`world::quiet_units`).
    pub(super) fn is_on(&self) -> bool {
        self.on
    }
}

impl Simulation {
    /// Let idle objects sleep from now on, or wake them all and stop: units
    /// go quiet (`world::quiet_units`) under the same switch. Real
    /// matches, replays and sim-bench turn it on; no result depends on it.
    pub fn sleep_idle_objects(&mut self, on: bool) {
        sleep_idle_objects(&mut self.substrate.entities, &mut self.idle_sleep, on)
    }
}

/// Let idle objects sleep from now on, or wake them all and stop: units
/// go quiet (`world::quiet_units`) under the same switch. Real
/// matches, replays and sim-bench turn it on; no result depends on it.
pub fn sleep_idle_objects(
    entities: &mut EntityStore,
    idle_sleep: &mut crate::sim::world::idle_sleep::IdleSleep,
    on: bool,
) {
    idle_sleep.on = on;
    if !on {
        entities.wake_all();
    }
}

impl Simulation {
    /// [`Self::sleep_idle_objects`] as a match starts, unless the
    /// environment variable `VERA20K_IDLE_SLEEP` is `0`: the switch for
    /// ruling sleeping out of a fault report.
    pub fn sleep_idle_objects_in_match(&mut self) {
        sleep_idle_objects_in_match(&mut self.substrate.entities, &mut self.idle_sleep)
    }
}

/// [`Self::sleep_idle_objects`] as a match starts, unless the
/// environment variable `VERA20K_IDLE_SLEEP` is `0`: the switch for
/// ruling sleeping out of a fault report.
pub fn sleep_idle_objects_in_match(
    entities: &mut EntityStore,
    idle_sleep: &mut crate::sim::world::idle_sleep::IdleSleep,
) {
    let off = std::env::var_os("VERA20K_IDLE_SLEEP").is_some_and(|value| value == "0");
    sleep_idle_objects(entities, idle_sleep, !off);
}

impl Simulation {
    /// Run every turn sleeping would skip and panic if it changed anything
    /// but the visit counters: the object, the state hash's parts, the
    /// Scenario or Main stream, or the Logic list.
    pub fn check_idle_sleep(&mut self, on: bool) {
        check_idle_sleep(&mut self.idle_sleep, on)
    }
}

/// Run every turn sleeping would skip and panic if it changed anything
/// but the visit counters: the object, the state hash's parts, the
/// Scenario or Main stream, or the Logic list.
pub fn check_idle_sleep(idle_sleep: &mut crate::sim::world::idle_sleep::IdleSleep, on: bool) {
    idle_sleep.check = on;
}

impl Simulation {
    /// How many objects are asleep now, and how many visits were counted
    /// instead of run so far.
    pub fn idle_sleep_counts(&self) -> (usize, u64) {
        idle_sleep_counts(&self.substrate.entities, &self.idle_sleep)
    }
}

/// How many objects are asleep now, and how many visits were counted
/// instead of run so far.
pub fn idle_sleep_counts(
    entities: &EntityStore,
    idle_sleep: &crate::sim::world::idle_sleep::IdleSleep,
) -> (usize, u64) {
    (entities.sleeping_count(), idle_sleep.counted)
}

impl Simulation {
    /// How many steady objects' AI visits were counted instead of run so far
    /// (`world::steady_ai`).
    pub fn steady_ai_visits(&self) -> u64 {
        steady_ai_visits(&self.idle_sleep)
    }

    /// How many Gattling units' firing-update tails Phase 3 of the object
    /// pass planned side by side so far (`combat::parallel_fire`), and how
    /// many of them charged the stage.
    pub fn gattling_tails_planned(&self) -> (u64, u64) {
        self.fire_answers.gattling_tails()
    }

    /// How many fire decisions Phase 3 of the object pass offered to its
    /// serial visits so far, and how many the visits took
    /// (`combat::parallel_fire::FireAnswers`).
    pub fn fire_answer_counts(&self) -> (u64, u64) {
        self.fire_answers.counts()
    }

    /// How many infantrymen whose action's loop was over Phase 3 of the
    /// object pass planned side by side so far, the sequencer's default arm
    /// refused (`combat::parallel_fire`).
    pub fn finished_loops_planned(&self) -> u64 {
        self.fire_answers.finished_loops()
    }

    /// How many infantrymen with a NavCom and their failed-path byte set
    /// Phase 3 of the object pass planned side by side so far
    /// (`combat::parallel_fire`).
    pub fn blocked_men_planned(&self) -> u64 {
        self.fire_answers.blocked_men()
    }

    /// How many `CanDisguise=` Units (Mirage Tanks) Phase 3 of the object
    /// pass planned side by side so far, their disguise update writing
    /// nothing (`combat::parallel_fire`).
    pub fn disguisers_planned(&self) -> u64 {
        self.fire_answers.disguisers()
    }

    /// How many infantrymen whose turn set their team's leaving-map byte
    /// Phase 3 of the object pass planned side by side so far, instead of
    /// leaving the turn to the serial walk (`combat::parallel_fire`).
    pub fn team_latches_planned(&self) -> u64 {
        self.fire_answers.team_latches()
    }
}

/// How many steady objects' AI visits were counted instead of run so far
/// (`world::steady_ai`).
pub fn steady_ai_visits(idle_sleep: &crate::sim::world::idle_sleep::IdleSleep) -> u64 {
    idle_sleep.steady
}

impl Simulation {
    /// How many steady objects' due Move handlers ran with their planned
    /// visit instead of a serial one so far (`world::parallel_ai`).
    pub fn steady_move_handlers(&self) -> u64 {
        self.idle_sleep.steady_move_handlers
    }

    /// How many steady objects' due passive scans found nothing and were
    /// made with their planned visit instead of a serial one so far
    /// (`world::parallel_ai`).
    pub fn steady_scans(&self) -> u64 {
        self.idle_sleep.steady_scans
    }

    /// How many steady objects' counted visits recovered the estimated
    /// health so far (`world::steady_ai`).
    pub fn steady_recovers(&self) -> u64 {
        self.idle_sleep.steady_recovers
    }

    /// How many steady objects' counted visits on a sixteenth frame held a
    /// target the illegal drop keeps so far (`world::steady_ai`,
    /// `world::parallel_ai`).
    pub fn steady_target_checks(&self) -> u64 {
        self.idle_sleep.steady_target_checks
    }
}

impl Simulation {
    /// How many quiet ground locomotor visits took the resting fast path.
    pub fn locomotor_rest_visits(&self) -> u64 {
        locomotor_rest_visits(&self.idle_sleep)
    }
}

/// How many quiet ground locomotor visits took the resting fast path.
pub fn locomotor_rest_visits(idle_sleep: &crate::sim::world::idle_sleep::IdleSleep) -> u64 {
    idle_sleep.locomotor
}

impl Simulation {
    /// The pass reached `id`'s slot: count its visit if it sleeps on.
    pub(super) fn visit_sleeper(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> SleepVisit {
        if !self.idle_sleep.on {
            return SleepVisit::Awake;
        }
        self.substrate.entities.focus(id);
        let Some((wake_at, note)) = self.substrate.entities.sleeps_until(id) else {
            return SleepVisit::Awake;
        };
        let frame = self.session.binary_frame();
        let category = self.substrate.entities.category_of(id);
        let sleeps_on = frame < wake_at
            && !self.bombs.has_bomb(id)
            && !self.unit_voice_visit_interest.contains(&id)
            && match category {
                Some(EntityCategory::Structure) => {
                    self.substrate.entities.owner_of(id).is_some_and(|owner| {
                        power_note(&self.power_states, self.session.binary_frame(), owner) == note
                    }) && !crate::sim::combat::world_receiver::radiation_reaches_building(
                        &self.substrate.entities,
                        &self.interner,
                        &self.receiver_fixture,
                        &self.radiation,
                        frame,
                        rules,
                        id,
                    )
                }
                Some(EntityCategory::Infantry) => !infantry_disturbed(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.receiver_fixture,
                    self.map.resolved_terrain.as_ref(),
                    &self.radiation,
                    &self.ares_firestorm,
                    self.session.binary_frame(),
                    id,
                    rules,
                ),
                _ => false,
            };
        if !sleeps_on {
            self.substrate.entities.wake(id);
            return SleepVisit::Awake;
        }
        // The one write a resting infantryman's turn makes outside himself:
        // in the playfield, his team's leaving-map byte, which a new mission
        // target on the playfield clears. The visit stands for that turn, so
        // it sets the byte, before a checked turn's state is taken.
        if category.is_some_and(|c| c.is_infantry())
            && self.substrate.entities.in_playfield(id)
            && self.team_script_vm.member_team_leaving_map(id) == Some(false)
        {
            self.team_script_vm.mark_member_team_leaving_map(id);
        }
        self.idle_sleep.counted += 1;
        if self.idle_sleep.check {
            self.substrate.entities.wake(id);
            // The checked turn stands for a counted one: still resting.
            self.substrate.entities.resume_sleep_check(id, frame);
            let expected = self
                .substrate
                .entities
                .get(id)
                .expect("a sleeper is stored")
                .clone();
            let mut expected_hot = self
                .substrate
                .entities
                .hot_of(id)
                .expect("a sleeper is stored");
            expected_hot.mission_mut().count_ai_visit();
            return SleepVisit::Check(Box::new(self.sleep_check(
                "idle sleep",
                id,
                expected,
                expected_hot,
                true,
            )));
        }
        self.substrate.entities.count_mission_ai_visit(id);
        // What every turn ends with for the world, at this slot as before:
        // the sound prefix (`FootClass::AI`'s edge sounds) and the commit
        // that publishes pending overlay Recalcs and smudge dirt.
        effects.flush_sound(|| self.client_world(), rules);
        if let Some(pending) =
            super::damage_consequences::DamageConsequences::no_fire(&self.map)
        {
            pending.commit(self, rules, effects);
        }
        SleepVisit::Counted
    }

    /// Compare the full turn against the actor and world after precisely
    /// one visit. Undo the probe before executing the turn.
    pub(super) fn sleep_check(
        &mut self,
        what: &'static str,
        id: u64,
        expected: GameEntity,
        expected_hot: crate::sim::entity_store::HotRow,
        hash: bool,
    ) -> SleepCheck {
        let expected_damage_fires = *self.substrate.entities.damage_fires(id);
        let expected_voxel_recoil = self
            .substrate
            .entities
            .get_in_hot_slot(id)
            .and_then(|(slot, _)| self.substrate.entities.voxel_recoil_slot_at(slot).clone());
        let expected_rocking = self.substrate.entities.rocking(id).copied();
        let expected_gattling = *self.substrate.entities.gattling(id);
        let hash = hash.then(|| {
            self.substrate.entities.count_mission_ai_visit(id);
            let hash = self.state_hash_owners();
            self.substrate.entities.undo_probe_visit(id);
            hash
        });
        let expected_cloak = self.substrate.entities.cloak(id).copied();
        SleepCheck {
            what,
            expected,
            expected_hot,
            expected_cloak,
            expected_damage_fires,
            expected_voxel_recoil,
            expected_rocking,
            expected_berserk: self.substrate.entities.berserk(id),
            expected_low_bridge_tube_state: self
                .substrate
                .entities
                .low_bridge_tube_state(id),
            expected_kratos_aircraft_attitude: self
                .substrate
                .entities
                .kratos_aircraft_attitude(id),
            expected_parasite: self.substrate.entities.parasite(id).clone(),
            expected_production_start_price: self
                .substrate
                .entities
                .production_start_price(id),
            expected_nominal_survivor: self.substrate.entities.nominal_survivor(id),
            expected_building_entry: self.substrate.entities.building_entry(id),
            expected_foot_air: self.substrate.entities.foot_air(id).copied(),
            expected_gattling,
            expected_rare_links: *self.substrate.entities.rare_links(id),
            expected_invulnerability: self.substrate.entities.invulnerability(id),
            hash,
            scenario_rng: self.scenario_rng.state(),
            main_rng: self.main_rng.state(),
            logic_len: self.substrate.logic.len(),
            entities: self.substrate.entities.len(),
        }
    }
}

/// `id`'s checked turn or visit is over: it must have been the one
/// counting would have stood for. `hash_after`: the state hash's parts
/// now, which the world caller folds when the check [`SleepCheck::hashes`].
#[allow(clippy::too_many_arguments)]
pub(super) fn finish_sleep_check(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    scenario_rng: &SimRng,
    main_rng: &SimRng,
    id: u64,
    check: SleepCheck,
    hash_after: Option<super::world_hash::StateHashOwners>,
) {
    let what = check.what;
    let name = substrate
        .entities
        .get(id)
        .map(|entity| interner.resolve(entity.type_ref()).to_string());
    let frame = session.binary_frame();
    assert_eq!(
        scenario_rng.state(),
        check.scenario_rng,
        "{what}: {name:?} {id} drew from the Scenario stream on frame {frame}"
    );
    assert_eq!(
        main_rng.state(),
        check.main_rng,
        "{what}: {name:?} {id} drew from the Main stream on frame {frame}"
    );
    assert_eq!(
        (substrate.logic.len(), substrate.entities.len()),
        (check.logic_len, check.entities),
        "{what}: {name:?} {id} changed the object lists on frame {frame}"
    );
    let store = &substrate.entities;
    let Some((slot, entity)) = store.get_in_hot_slot(id) else {
        panic!("{what}: {name:?} {id} disappeared on frame {frame}");
    };
    let before_fires = crate::util::sparse::Sparse::from_value(check.expected_damage_fires);
    let before_gattling = crate::util::sparse::Sparse::from_value(check.expected_gattling);
    let before_rare_links =
        crate::util::sparse::Sparse::from_value(check.expected_rare_links);
    let before = crate::sim::game_entity::GameEntityWireRef::from_parts(
        &check.expected,
        check.expected_hot,
        check.expected_cloak.as_ref(),
        &before_fires,
        check.expected_voxel_recoil.as_deref(),
        check.expected_rocking.as_ref(),
        check.expected_berserk,
        check.expected_low_bridge_tube_state.as_ref(),
        &before_gattling,
        check.expected_kratos_aircraft_attitude.as_ref(),
        &before_rare_links,
        check.expected_invulnerability.as_ref(),
        check.expected_foot_air.as_ref(),
        &check.expected_parasite,
        check.expected_production_start_price,
        check.expected_nominal_survivor,
        check.expected_building_entry,
    );
    let after_fires = crate::util::sparse::Sparse::from_value(*store.damage_fires_at(slot));
    let after_gattling = crate::util::sparse::Sparse::from_value(*store.gattling_at(slot));
    let after_rare_links =
        crate::util::sparse::Sparse::from_value(*store.rare_links_at(slot));
    let after = crate::sim::game_entity::GameEntityWireRef::from_parts(
        entity,
        store.hot_at(slot),
        store.cloak(id),
        &after_fires,
        store.voxel_recoil_slot_at(slot).as_deref(),
        store.rocking_at(slot),
        store.berserk_at(slot),
        store.low_bridge_tube_slot_at(slot).as_deref(),
        &after_gattling,
        store.kratos_aircraft_attitude_slot_at(slot).as_deref(),
        &after_rare_links,
        store.invulnerability_slot_at(slot).as_ref(),
        store.foot_air_slot_at(slot).as_deref(),
        store.parasite_at(slot),
        store.production_start_price_at(slot),
        store.nominal_survivor_at(slot),
        store.building_entry_at(slot),
    );
    // A map can serialize in a different order. Compare values if the bytes differ.
    if serde_json::to_vec(&before).expect("an entity serializes")
        != serde_json::to_vec(&after).expect("an entity serializes")
    {
        let before = serde_json::to_value(&before).expect("an entity serializes");
        let after = serde_json::to_value(&after).expect("an entity serializes");
        if before != after {
            let differing: Vec<String> = before
                .as_object()
                .expect("an entity serializes as an object")
                .iter()
                .filter(|(key, value)| after.get(*key) != Some(value))
                .map(|(key, value)| format!("{key}: {value} -> {:?}", after.get(key)))
                .collect();
            panic!("{what}: {name:?} {id} changed on frame {frame}: {differing:#?}");
        }
    }
    if let Some(before) = &check.hash {
        let hash = hash_after.expect("the world caller folds the hash a check compares");
        let changed: Vec<&str> = hash
            .iter()
            .zip(before)
            .filter(|(after, before)| after != before)
            .map(|((owner, _), _)| *owner)
            .collect();
        assert!(
            changed.is_empty(),
            "{what}: {name:?} {id} changed the state hash's {changed:?} on frame {frame}"
        );
    }
}

/// Both the live walk and post-movement plans use the same end-of-turn
/// decision. A building also remembers the power state of its owner.
pub(super) fn sleep_after_turn(
    view: &super::ActorView<'_>,
    slot: crate::sim::entity_store::EntitySlot,
    id: u64,
) -> Option<(u32, u8)> {
    let entities = view.world.entities;
    match entities.category_at(slot) {
        EntityCategory::Structure => building_sleep(view, slot, id),
        EntityCategory::Infantry => {
            // A team may release this guard without moving him. Keep the
            // edge check live until he returns or leaves the world.
            if crate::sim::movement::infantry_action::guard_outside_map(
                entities.get_slot(slot)?,
                entities.mission_at(slot),
                view.world.playfield_bounds,
                view.world.playfield_size_height,
                view.world.terrain,
            ) {
                return None;
            }
            infantry_sleep_at_slot(view, slot, id, entities.move_sound_at(slot).is_active())
        }
        _ => None,
    }
}

/// What a sleeping building reads of its owner every visit
/// (`BuildingClass::IsPowerOnline @ 0x004555D0`, through
/// [`Simulation::building_operational_state`]): full power, a blackout
/// still running at this frame, a drained power source.
pub(super) fn power_note(power_states: &PowerStates, binary_frame: u32, owner: InternedId) -> u8 {
    power_states.get(&owner).map_or(0x80, |state| {
        u8::from(state.has_full_power())
            | u8::from(state.blackout_remaining(binary_frame) > 0) << 1
            | u8::from(state.has_drained_power_source()) << 2
    })
}

/// Whether an Ares, Phobos, or Kratos per-visit AI step can act on `entity`
/// (`object`) in this game, so this single object must not skip its full AI
/// visit (never gating a whole phase on a rules flag).
pub(super) fn extension_ai_acts(
    entity: &GameEntity,
    health: crate::sim::combat::Health,
    object: &ObjectType,
    rules: &RuleSet,
) -> bool {
    // Phobos `TechnoExt::OnEarlyUpdate` per-visit hooks (`techno_ai.rs`):
    // shield tick, passenger deletion, auto-death, Phobos attach effects, and
    // (when enabled) mind-control range limit.
    if entity.shield().is_some()
        || object.phobos_passenger_deletion().is_some()
        || object.phobos_auto_death().behavior.is_some()
        || !entity.phobos_attach_effects().is_empty()
    {
        return true;
    }
    #[cfg(feature = "phobos")]
    if entity.seldom.mind_control.controller.is_some() {
        return true;
    }
    if entity.seldom.ares.bounty_display.has_pending() {
        return true;
    }
    // Kratos `AttachEffect::OnUpdate` counts its object's visits: an effect
    // that runs, or one its type still has to give it.
    if rules.kratos()
        && (object.kratos_freeze().frozen()
            || !object.kratos_attach_effect().is_empty()
            || !entity.kratos_attach_effects().is_empty())
    {
        return true;
    }
    if rules.phobos()
        && entity.category().is_structure()
        && !object.alpha_image.is_empty()
        && object
            .no_alpha_image_on_buildup()
            .unwrap_or(rules.general.no_alpha_image_on_buildup)
    {
        return true;
    }
    if !rules.ares() {
        return false;
    }
    !object.alpha_image.is_empty()
        || object.surface_conversion(true).is_some()
        || object.surface_conversion(false).is_some()
        || object.techno_combat().movement().passenger_turret()
        || !object.cloak_power().powered_by().is_empty()
        || !entity.seldom.ares.attach_effects_idle(object)
        || entity.ares_drop_pod().is_some()
        || (entity.category().is_structure()
            && (object.building_type_ext().firestorm_wall || object.sensor_array))
        || (entity.category().is_foot()
            && !matches!(
                object.driver_rules().operator(),
                crate::rules::ares_driver::OperatorRequirement::None
            ))
        || entity.emp_remaining() > 0
        || object.cloak_power().radar_jam_radius() != 0
        || entity.seldom.ares.radar_jam.has_active_jammer()
        || entity.driver_killed()
        || entity.veterancy.rank_cache() != entity.veterancy.level()
        || (entity.category().is_foot()
            && rules.ares_tiberium_globals().heal_enabled()
            && health.current() < object.strength
            && Simulation::tiberium_heals(entity, object))
}

/// The frame plain idle building `id` may sleep until and its owner
/// note, or `None` to stay awake.
fn building_sleep(
    view: &super::ActorView<'_>,
    slot: crate::sim::entity_store::EntitySlot,
    id: u64,
) -> Option<(u32, u8)> {
    let world = &view.world;
    let entities = world.entities;
    let session = world.session;
    let rules = view.rules;
    if session.uses_local_player_shroud() || !session.rule_policy().allows_idle_object_sleep() {
        return None;
    }
    let entity = entities.get_slot(slot)?;
    let object = world.interner.object_type(entity.type_ref(), rules)?;
    // The type: every step its visit runs returns on the building's own
    // state or on the owner's power.
    let plain = object.has_stupid_guard_mode
        && !object.has_factory()
        && object.super_weapon.is_none()
        && object.super_weapon2.is_none()
        && !object.is_gattling
        && !object.has_turret
        // A garrisonable building may sleep while it stands empty (the
        // state test below): an occupant's admission and ejection write
        // it, which wakes it. City maps are mostly such world.houses.
        && object.ambient_sound.is_none()
        && object.working_sound.is_none()
        && object.not_working_sound.is_none()
        && !object.unit_repair
        && !object.unit_reload
        && !object.refinery
        && !object.infantry_absorb
        && !object.overpowerable
        && !object.gap_generator
        && !object.cloak_generator
        && !object.gate
        && !object.cloakable
        && object.powers_unit.is_none()
        && object.produce_cash_amount == 0;
    if !plain {
        return None;
    }
    // The state: nothing in progress.
    let status = entities.status_at(slot);
    let airstrike_tint = entities.airstrike_tint_at(slot);
    let health_val = entities.health_at(slot);
    let health = health_val.current();
    let mission = entities.mission_at(slot);
    let idle = status.is_object_alive()
        && !status.in_limbo()
        && !status.is_dying()
        && health == object.strength
        && entities.estimated_health_at(slot)
            == crate::sim::estimated_health::EstimatedHealth::from_raw(health)
        && mission.current().known() == Some(MissionType::Guard)
        && mission.queued() == MissionId::NONE
        && entities.attack_target_at(slot).target().is_none()
        // UpdateAnimation sets `+0x6DD` every visit until a Commence
        // clears it (`0x0043FE4D`): set is its resting value.
        && entity.building_ready_latch() == 1
        && entities.flashing_at(slot).frames() == 0
        // Each per-visit sampler holds what a fresh sample would give:
        // the power health sample (`0x00440042`), the damage fire
        // cache (`0x0043FC92`) and the relight sample (`0x00450A47`).
        && entity.building_power_health_sample() == Some(health)
        && !entities.damage_fires_at(slot).is_active()
        && entities.damage_fires_at(slot).anim_ids().iter().all(Option::is_none)
        && airstrike_tint == Default::default()
        // Its building's airstrike flag reads `airstrike_link`, empty
        // below.
        && entity.building_art.tint_sample_is_current(
            entities.flashing_at(slot).flashed(),
            entities.invulnerability_at(slot).as_ref(),
            &airstrike_tint,
            false,
        )
        && entities.stage_at(slot).rate() == 0
        && !entities.stage_at(slot).changed()
        && entities.invulnerability_at(slot).is_none()
        && entity.airstrike_link().is_none()
        && entity.emp_remaining() == 0
        && !entity.needs_warp_ai(status)
        && !entity.temporal().is_warping_someone()
        && !world.bombs.has_bomb(id)
        && !mission.is_constructing_or_selling()
        && entity.building.pending_c4_detonation.pending().is_none()
        && entity.building.pending_building_fire.pending().is_none()
        && entity.capture_manager().is_none()
        && world.spawn_managers.get(id).is_none()
        && view.slave_managers.get(id).is_none()
        && entities.cloak(id).is_none()
        && entities.rocking_at(slot).is_none()
        && entity.passenger_role().occupants().is_empty()
        && entity.passenger_role().passenger_count() == 0
        && !entities.berserk_is_active_at(slot)
        && !status.is_offline()
        && entity.building.tesla_charge.chargers().is_empty()
        && entity.drain.draining_me().is_none()
        && entity.drain.target().is_none()
        && !entity.building.repairing.is_on()
        && entities.parasite_at(slot).eater().is_none()
        && entity.pending_entry().is_none()
        && !view.object_custom_sounds.contains_key(&id)
        && !crate::sim::combat::combat_weapon::is_armed(
            entity,
            object,
            entities,
            rules,
            world.interner,
        )
        && !extension_ai_acts(entity, health_val, object, rules)
        && (!rules.ares()
            || (!entity.seldom.ares.radar_jam.is_jammed()
                && (object.ammo == -1
                    || entity.ammo().is_none_or(|a| a.current() >= object.ammo))))
        && building_operational_state(entities, world.interner, world.power_states, session.binary_frame(), id, rules)
            == Some(entity.building.building_last_operational.is_operational())
        // Keep retrying a failed Behind indicator. A custom foundation can
        // also change whether this cell hides the building without waking it.
        && !super::techno_ai::behind_indicator_may_act(
            view.hidden_occupation,
            world.occupancy,
            entities,
            world.terrain_objects,
            world.terrain,
            world.interner,
            session,
            view.fog,
            world.alliances,
            id,
            entity,
            object,
            rules,
        );
    if !idle {
        return None;
    }
    // `MissionClass::AI @ 0x005B3060`'s dispatch timer: the Guard handler
    // (`BuildingClass::Mission_Guard @ 0x004496B0`) runs when it is out.
    let now = session.binary_frame();
    let remaining = mission.dispatch_timer().remaining_if_pending(now)?;
    let frames = u32::try_from(remaining).ok()?.min(SLEEP_CAP_FRAMES);
    let wake_at = now.checked_add(frames)?;
    // The turn at `now` has run; sleeping starts with the next frame.
    (wake_at > now.saturating_add(1)).then_some((
        wake_at,
        power_note(world.power_states, session.binary_frame(), entity.owner()),
    ))
}

/// Something outside sleeping infantryman `id` that its next turn would
/// act on: a ground building in its cell, which InfantryClass::AI
/// scatters it out of (`0x0051BCB2..0x0051BDCF`), radiation there on a
/// frame FootClass::AI applies it (`0x004DA554..0x004DA629`), or an active
/// Ares Firestorm wall in its cell.
#[allow(clippy::too_many_arguments)]
pub(super) fn infantry_disturbed(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    receiver_fixture: &ReceiverFixture,
    terrain: Option<&ResolvedTerrainGrid>,
    radiation_state: &RadiationState,
    ares_firestorm: &crate::sim::ares_firestorm::FirestormHouses,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let radiation = crate::sim::combat::world_receiver::radiation_reaches_foot(
        entities,
        voxel_anims,
        terrain_objects,
        receiver_fixture,
        terrain,
        radiation_state,
        binary_frame,
        rules,
        id,
    );
    let firestorm = rules.ares()
        && crate::sim::ares_firestorm::ares_foot_firestorm_could_apply(
            occupancy,
            entities,
            interner,
            terrain,
            ares_firestorm,
            id,
            rules,
        );
    radiation
        || firestorm
        || entities
            .get(id)
            .is_none_or(|entity| ground_building_in_cell(occupancy, terrain, entity).is_some())
}

/// Only infantry on Guard or Area Guard can sleep. The live walk and
/// the planned turn supply the sound state after their movement.
pub(crate) fn infantry_sleep_at_slot(
    view: &super::ActorView<'_>,
    slot: crate::sim::entity_store::EntitySlot,
    id: u64,
    move_sound_active: bool,
) -> Option<(u32, u8)> {
    let world = &view.world;
    let entities = world.entities;
    let session = world.session;
    let rules = view.rules;
    use crate::sim::movement::infantry_action::{DO_GUARD, DO_READY};
    // A Wasm module's push or `MoveFrame` (`view.ext_modules::motion`) acts at
    // the locomotor Process of a standing infantryman too.
    let mission = entities.mission_at(slot);
    if !matches!(
        mission.current().known(),
        Some(MissionType::Guard | MissionType::AreaGuard)
    ) || mission.queued() != MissionId::NONE
        || move_sound_active
        || module_motion_active(view.triggers, view.ext_modules)
        || session.uses_local_player_shroud()
        || !session.rule_policy().allows_idle_object_sleep()
    {
        return None;
    }
    let entity = entities.get_slot(slot)?;
    let infantry = entity.infantry.as_ref()?;
    let leaf = entity.mission_leaf.as_infantry()?;
    let object = world.interner.object_type(entity.type_ref(), rules)?;
    let now = session.binary_frame();
    let health_val = entities.health_at(slot);
    let health = health_val.current();
    let idle = infantry_rests(
        entity,
        entities,
        view.slave_managers,
        world.spawn_managers,
        slot,
        object,
        world.bombs.has_bomb(id),
    )
        && entities.estimated_health_at(slot)
            == crate::sim::estimated_health::EstimatedHealth::from_raw(health)
        // Standing ready, not lying down, firing, fidgeting or afraid
        // (InfantryClass::AI's fear and sequencer, `0x0051BF0B`,
        // `0x0051BF6A`).
        && matches!(leaf.doing(), DO_READY | DO_GUARD)
        && leaf.firing_sequence_latch() == 0
        && infantry.fear_level() == 0
        && !infantry.is_prone()
        && !infantry.is_psycho()
        && entity.seldom.slave.owner().is_none()
        && !entity.seldom.mega_mission.is_attack_move()
        && !crate::sim::movement::motion_query::is_moving_now(
            entity,
            entities.body_facing_at(slot),
            crate::sim::movement::SpeedRules::new(rules, world.interner, world.houses),
            now,
        )
        && entities.ion_blast_lift_pixels_at(slot) == 0
        && entities.flashing_at(slot).frames() == 0
        && entity.emp_remaining() == 0
        && !entity.temporal().is_warping_someone()
        && !entities.berserk_is_active_at(slot)
        && !entities.status_at(slot).is_offline()
        && entity.airstrike_link().is_none()
        && entities.invulnerability_at(slot).is_none()
        && !view.object_custom_sounds.contains_key(&id)
        && !extension_ai_acts(entity, health_val, object, rules)
        && (!rules.ares()
            || object.ammo == -1
            || entity.ammo().is_none_or(|a| a.current() >= object.ammo))
        && ground_building_in_cell(world.occupancy, world.terrain, entity).is_none()
        // The Behind indicator (`0x006FA24A`): no Cell of his that could
        // hide him. On one, UpdateBehindIndicator (`0x0070F1D0`) acts once
        // GetVisualState answers 0, and the answer can change with no
        // hand-out to him; a building that comes up mid-frame wakes him, but
        // he would fall asleep again before his next visit asks it.
        && super::techno_ai::behind_indicator_coord(
            view.hidden_occupation,
            entities,
            world.terrain_objects,
            world.terrain,
            id,
            entity,
            object,
        )
        .and_then(super::techno_ai::behind_indicator_cell)
        .is_none_or(|(rx, ry)| view.hidden_occupation.count(rx, ry) == 0);
    if !idle {
        return None;
    }
    // `MissionClass::AI @ 0x005B3060`'s dispatch timer: the Guard and
    // Area Guard handlers run when it is out, the idle fidget
    // (`InfantryClass::UpdateIdleAction @ 0x0051CDB0`) inside them.
    let mut frames = u32::try_from(mission.dispatch_timer().remaining_if_pending(now)?).ok()?;
    // The passive block of `TechnoClass::AI_Update` (`0x006FA65A`) scans
    // when its targeting timer runs out, if it would act at all.
    if super::techno_ai::passive_block_acts(view, slot, entity) {
        let timer = entities.passive_scan_at(slot).timer();
        if timer.due(now) {
            return None;
        }
        frames = frames.min(timer.remaining(now));
    }
    // FootClass::AI's idle Scatter (`0x004DADF5`) on frames with the low
    // six bits set, and radiation on its application frames, read the
    // world.terrain and the cell: the first runs, the second is read at each
    // visit ([`crate::sim::world::Simulation::infantry_disturbed`]).
    let scatter = (now | 0x3F).wrapping_add(if now & 0x3F == 0x3F { 64 } else { 0 });
    let wake_at = now.checked_add(frames.min(SLEEP_CAP_FRAMES))?.min(scatter);
    // The turn at `now` has run; sleeping starts with the next frame.
    (wake_at > now.saturating_add(1)).then_some((wake_at, 0))
}

/// What a sleeping infantryman's turn finds off in its own state and type,
/// as [`super::quiet_units::rests`] does for a Unit: no target or order, no
/// idle frames, at Strength, nothing attached, no clock running.
fn infantry_rests(
    entity: &crate::sim::game_entity::GameEntity,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    slot: crate::sim::entity_store::EntitySlot,
    object: &ObjectType,
    bombed: bool,
) -> bool {
    let core = entities.core_at(slot);
    let status = core.status();
    object.idle_rate == 0
        && core.attack_target().target().is_none()
        && entity.navigation.nav_com().is_none()
        && !entity.navigation.destination_setter_owed()
        && core.health().current() == object.strength
        && status.is_object_alive()
        && !status.in_limbo()
        && !status.is_dying()
        && !entity.needs_warp_ai(status)
        // The tube tests return before the AI counter.
        && entities.active_tube_at(slot).is_none()
        && entity.drain.is_idle()
        && !entity.veterancy.rank_changed()
        && !entities.rocking_updates_at(slot)
        && entities.rare_links_at(slot).behind_anim.is_none()
        && !entity.is_falling_down()
        && !entity.falling_edge_pending()
        && !bombed
        && slave_managers.get(entity.stable_id()).is_none()
        && entity.capture_manager().is_none()
        && spawn_managers.get(entity.stable_id()).is_none()
        && entities.cloak(entity.stable_id()).is_none()
        && entities.stage_at(slot).rests()
        && entity.mission_leaf.foot_idle_entry_latch() == 0
        && entity.pending_entry().is_none()
        && entities.parasite_at(slot).eater().is_none()
}

//! `AircraftClass::AI`'s removal of an aircraft past the map's edge
//! (`0x00414F47..0x00414FDE`) and the predicate it asks, vtable `+0x4DC`
//! (`0x0041B890`).
//!
//! `FlyLocomotionClass`'s own edge check (`0x004CD510`) removes the aircraft
//! there too, on its own condition (a Retreat mission), which is what Phobos
//! `ParadropEndDelay=` below zero reaches: [`paradrop_flies_off_map`]. VERA
//! runs both from this one removal point, so that plane's UnInit lands with
//! the `AircraftClass::AI` removal instead of the locomotion step before it.
//!
//! Evidence: `tools/superweapon_oracle.py` section `aircraft_leave_map` runs
//! the block and the predicate natively; `leave_map_tests.rs` replays it.
//!
//! The surviving aircraft then drops a NavCom or Target that names the
//! shared dummy cell (`0x00414FDF..0x00415046`), before Ready/Commence.
//! A Spy Plane's next Overfly visit can then choose another exit cell.
//!
//! The preceding Trailer/SpawnDelay step (`0x00414ED0..0x00414F42`) is
//! owned by [`Simulation::emit_aircraft_trailer`]. No retail aircraft image
//! supplies Trailer, but authored fixed-ART values reach that producer.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::map_cell_in_bounds;
use crate::sim::world::map_size_diamond;
use crate::sim::world::{CallFollowUp, FrameEffects, Simulation, Teardown};

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn cleanup_aircraft_dummy_cells_for_test(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        self.cleanup_aircraft_dummy_cells(id, rules, effects)
    }

    /// Aircraft AI414FDF..415046: compare NavCom, then the live Target, with
    /// DummyCell00ABDC50. Each match calls Assign_Destination(NULL, true),
    /// Assign_Target(NULL), Enter_Idle_Mode(false, true), in that order.
    ///
    /// These are pointer comparisons, not map lookups: reuse the retained
    /// cell identity owner without stamping Dummy.coord. Read Target after
    /// the first Idle, which can restore a suspended mission and Target.
    /// The block itself draws no RNG or writes timers; the existing class
    /// setters and Idle own those effects and any mission/dock changes.
    pub(crate) fn cleanup_aircraft_dummy_cells(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if !self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.category().is_aircraft())
        {
            return;
        }
        for nav_com in [true, false] {
            let pointer = if nav_com {
                self.substrate.entities.get(id).and_then(|entity| {
                    entity
                        .navigation
                        .nav_com()
                        .map(crate::sim::combat::TargetKind::from)
                })
            } else {
                self.substrate.entities.attack_target_of(id)
            };
            let dummy = pointer
                .zip(self.map.resolved_terrain.as_ref())
                .and_then(|(pointer, terrain)| pointer.cell_identity(terrain))
                == Some(crate::map::cell_index::NativeCellIdentity::Dummy);
            if dummy {
                self.assign_aircraft_destination(id, None, rules, effects);
                self.assign_target_represented(id, None, rules, effects)
                    .expect("live aircraft clears its dummy-cell target");
                super::enter_idle_mode_for(self, id, rules, effects);
            }
        }
    }
}

/// The removal block, after the class AI's sinking and trailer steps.
/// The aircraft's cell (vt+0x1B8 = `0x0041BEA0`, its Location over 256
/// toward zero) is tested against the playfield
/// (`MapClass::IsCellInPlayfield @ 0x00578460`, mode 1) unless its type
/// is `FlyBy=` or `FlyBack=` (AircraftType `+0xE0B`, `+0xE0C`), then
/// against the map's `Size=` diamond (`MapClass::In_Bounds @ 0x00568300`).
/// Outside either, an aircraft [`aircraft_may_leave_map`] admits is
/// UnInit (vt+0xF8, `0x00414F93`, `0x00414FD1`): silently, with no
/// Death_Announcement, and its AI ends there. Native asks the predicate
/// after each failed test; it reads only state, so asking once is the
/// same. [`paradrop_flies_off_map`] admits one the predicate refuses.
/// Returns whether it was removed. The UnInit is left for the world
/// caller ([`Teardown::UnInit`](crate::sim::world::Teardown::UnInit)),
/// which applies it before anything else reads the aircraft.
pub(crate) fn remove_aircraft_off_map(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some((entity, hot)) = entities.get_with_hot(id) else {
        return false;
    };
    let status = hot.status();
    if !entity.category().is_aircraft() {
        return false;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    // No MapClass authority (headless fixtures): no map to leave.
    if map_size_diamond(playfield_bounds, playfield_size_height).is_none() {
        return false;
    }
    let terrain = resolved_terrain;
    let location =
        crate::sim::movement::ground_pose::object_location(entity, status.on_bridge(), terrain);
    let cell = ((location.x / 256) as i16, (location.y / 256) as i16);
    let passes_playfield = object.fly_by
        || object.fly_back
        || crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            (i32::from(cell.0), i32::from(cell.1)),
            playfield_bounds,
            terrain,
        );
    if (passes_playfield && map_cell_in_bounds(playfield_bounds, playfield_size_height, cell))
        || (!paradrop_flies_off_map(entities, entity, hot.mission().current(), Some(object), rules)
            && !aircraft_may_leave_map(
                playfield_bounds,
                entities,
                terrain_objects,
                session,
                teams,
                resolved_terrain,
                id,
            ))
    {
        return false;
    }
    call_follow_ups.push(CallFollowUp::Teardown(Teardown::UnInit {
        id,
        effects: true,
    }));
    true
}

/// The `Continue` arm of `FlyLocomotionClass @ 0x004CD510` that Phobos
/// reaches for a paradrop plane with a negative end delay. Native runs this
/// edge check once the plane's Location leaves the playfield
/// (`MapClass::IsCoordInPlayfield @ 0x005785F0`): an aircraft whose
/// `Get_Mission` (vt+0x184) is 4 (`Mission::Retreat`) ejects what it still
/// carries and is UnInit there. Phobos `AircraftClass__Mission_ParadropOverfly`
/// lets the same arm take a plane still on Paradrop Overfly once its cargo
/// is empty and `ParadropEndDelay=` is negative, so it flies straight off the
/// map instead of coming round again.
///
/// This is the only route that removes such a plane: the `AircraftClass::AI`
/// predicate (`0x0041B890`, [`aircraft_may_leave_map`]) still refuses both
/// paradrop missions, and Phobos leaves it alone.
fn paradrop_flies_off_map(
    entities: &crate::sim::entity_store::EntityStore,
    entity: &crate::sim::game_entity::GameEntity,
    mission: MissionId,
    object: Option<&crate::rules::object_type::ObjectType>,
    rules: &RuleSet,
) -> bool {
    if !rules.phobos() {
        return false;
    }
    if mission != MissionId::from_known(MissionType::ParadropOverfly) {
        return false;
    }
    rules.paradrop_end_delay_for(object) < 0
        && !entities
            .passenger_role(entity.stable_id())
            .cargo()
            .is_some_and(|cargo| cargo.count() > 0)
}

/// `AircraftClass @ 0x0041B890` (vtable `+0x4DC`): whether an aircraft
/// outside the map may go. Its Target (`+0x2B4`) must be NULL or its
/// current mission (`+0xAC`) Spyplane Overfly; it must have been in the
/// playfield (`+0x3D5`); its mission (`Get_Mission`, vt+0x184) must not
/// be either paradrop mission; then a team member (`+0x5D4`) asks its
/// team (`0x006EC300`), any other the mission-only latch (`+0x3D4`).
///
/// The shared Team6EC300 owner reads the Scenario waypoint and its
/// mode1 height-aware playfield gate, including the early cursor exits.
pub(crate) fn aircraft_may_leave_map(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    teams: &dyn TeamRoster,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> bool {
    let Some((entity, hot)) = entities.get_with_hot(id) else {
        return false;
    };
    let status = hot.status();
    let entity_mission = hot.mission();
    let target = crate::sim::combat::target_present(
        entities.attack_target_of(id),
        entities,
        terrain_objects,
    );
    if target && entity_mission.current() != MissionId::from_known(MissionType::SpyplaneOverfly) {
        return false;
    }
    let mission = entity_mission.effective();
    if !status.in_playfield()
        || mission == MissionId::from_known(MissionType::ParadropApproach)
        || mission == MissionId::from_known(MissionType::ParadropOverfly)
    {
        return false;
    }
    match teams.team_of(id) {
        Some(_) => {
            teams.member_team_is_moving_outside_playfield(playfield_bounds, session, terrain, id)
        }
        None => entity.is_mission_only(),
    }
}

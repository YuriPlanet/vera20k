//! `TechnoClass::Scatter` (vtable `+0x174`): the one dispatcher over the
//! class receivers ([`Simulation::scatter`]), the Unit receiver, and three
//! callers' gates: the cell dispatcher `CellClass::Scatter_Objects @
//! 0x00481670`, `TechnoClass::ReceiveDamage`'s scatter tail
//! (`0x00702B47..0x00702D0B`) and `FootClass::AI`'s idle scatter
//! (`0x004DADF5..0x004DAE59`).
//!
//! Receivers:
//! - Unit `0x00743A50`: [`unit_scatter_null`] and [`unit_scatter_from`].
//! - Infantry `0x0051D0D0`: `infantry_scatter`.
//! - Aircraft `0x0041A590`: when the current mission's MissionControl
//!   `Scatter=` (`+0x9`) is set, `Enter_Idle_Mode(0, 1)` (`0x004176F0`,
//!   `aircraft::enter_idle_mode_for`); it reads neither the coordinate nor
//!   the flags.
//! - Every other class inherits ObjectClass `0x005F43A0` (`RET 0xC`).
//!
//! A null coordinate is the all-zero CoordStruct many callers pass
//! (`0x008B3DA8`, `0x00B1CFE8`, `0x00B0EA90`); the receivers compare against
//! their own zero globals (`0x00B1CFE8`, `0x00A8F200`). Any other coordinate
//! is a source to scatter away from.

use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::veterancy::RANK_ELITE_U16;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::world::CallFollowUp;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

use super::locomotor::MovementLayer;
use super::scatter_cell::OctantJitter;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::movement::foot_coordinate::foot_navigation_coordinate;
use crate::sim::movement::scatter_cell::foot_scatter_neighbor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::owner_is_human;

pub use vera20k_sim_world::sim::movement::state::ScatterFlags;

/// The current mission's MissionControl `Scatter=` (`0x005B3A00`, `+9`). No
/// mission (-1) reads it set.
pub(super) fn mission_permits_scatter(
    mission: crate::sim::mission::MissionCom,
    rules: &RuleSet,
) -> bool {
    crate::sim::mission::control::current_control(rules, &mission)
        .is_none_or(|entry| entry.scatter)
}

/// `UnitClass::Scatter` refusals before the coordinate
/// (`0x00743A5C..0x00743BAA`), in native order:
/// - `+0x28C` (`0x006F3280`): effective Sleep, Sticky or Unload, or
///   a train (TechnoClass::CanScatter, 0x006F32B7);
/// - an active Teleport locomotor (the active class, not the installed slot:
///   a Chrono Miner's temporary Drive is eligible);
/// - the mission's `Scatter=` unless forced;
/// - a rotating body (`+0x388`);
/// - a NavCom unless no-kidding;
/// - the deploy bytes `+0x6E0..+0x6E2` (MissionLeaf);
/// - an unpowered locomotor (`ILocomotion+0x60`).
///
/// None draws RNG or writes state. Evidence for the flag-free prefix:
/// tools/spatial_oracle/unit_scatter_state.{py,json,meta.json}.
pub(super) fn unit_scatter_admitted(
    interner: &StringInterner,
    unit: &GameEntity,
    mission: crate::sim::mission::MissionCom,
    body_facing: super::FacingClass,
    flags: ScatterFlags,
    rules: &RuleSet,
    binary_frame: u32,
) -> bool {
    // Techno CanScatter6F3283 -> Ares10049F90/6F32C5: no driver, no scatter.
    if rules.ares_form() && unit.driver_killed() {
        return false;
    }
    if matches!(mission.effective().raw(), 0 | 6 | 16)
        || interner
            .object_type_in_category(
                unit.type_ref(),
                crate::rules::object_type::ObjectCategory::Vehicle,
                rules,
            )
            .is_some_and(|ty| ty.is_train)
    {
        return false;
    }
    let Some(locomotor) = unit.locomotor.as_ref() else {
        return false;
    };
    locomotor.active_kind() != LocomotorKind::Teleport
        && (flags.forced || mission_permits_scatter(mission, rules))
        && !body_facing.is_rotating(binary_frame)
        && (flags.no_kidding || unit.navigation.nav_com().is_none())
        && !unit.is_deployed()
        && locomotor.is_powered()
}

/// How `CellClass::Scatter_Objects` asks a cell's occupants to move.
#[derive(Clone, Copy, Debug)]
pub(crate) enum CellScatter {
    /// `no_kidding`: every one goes.
    Insist,
    /// Each goes only where [`scatter_dispatch_allowed`] lets it. The policy
    /// tells a human's house from a computer's.
    Ask(RulePolicy),
}

/// Live Techno inputs at one `Scatter_Objects` dispatch
/// (`0x00481771..0x004817C1`). A non-Techno has none and passes only on a
/// cell-wide term.
#[derive(Clone, Copy, Debug)]
pub(super) struct ScatterTechno {
    pub(super) has_scatter_ability: bool,
    /// The owner's IsControlledByHuman (`0x0050B730`).
    pub(super) human_house: bool,
    pub(super) house_iq: i32,
}

impl ScatterTechno {
    pub(super) fn from_entity(
        entity: &GameEntity,
        rules: &RuleSet,
        houses: &crate::sim::houses::Houses,
        policy: RulePolicy,
        interner: &StringInterner,
    ) -> Self {
        use crate::sim::combat::veterancy::has_weapon_ability;
        let house = houses.get(&entity.owner());
        Self {
            has_scatter_ability: interner.object_type(entity.type_ref(), rules).is_some_and(
                |object| {
                    has_weapon_ability(
                        entity.veterancy.rank_kind(),
                        object,
                        crate::rules::object_type::Ability::Scatter,
                    )
                },
            ),
            human_house: house.is_some_and(|house| house.is_controlled_by_human(policy)),
            // A component fixture may omit its House. Runtime houses
            // own CurrentIQ; zero is their constructor default, not a human/AI
            // inference. The value is already saved/restored by HouseState.
            house_iq: house.map_or(0, |house| house.current_iq()),
        }
    }
}

/// Rules inputs of the `Scatter_Objects` dispatch gate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ScatterEligibility {
    /// Phobos asks each occupant by itself (hook `0x00481778`).
    pub(super) phobos: bool,
    /// `[CombatDamage] PlayerScatter` — stock `no`.
    pub(super) player_scatter: bool,
    /// `[IQ] Scatter` — stock `2`, constructor default `3`.
    pub(super) iq_scatter: i32,
}

impl ScatterEligibility {
    pub(super) fn from_rules(rules: &RuleSet) -> Self {
        Self {
            phobos: rules.phobos(),
            player_scatter: rules.general.player_scatter,
            iq_scatter: rules.general.iq_scatter,
        }
    }
}

/// Whether `Scatter_Objects` dispatches to one occupant:
/// `eliteFound || no_kidding || PlayerScatter || HasWeaponAbility(SCATTER) ||
/// IQ.Scatter <= occupantHouse.IQ`. `eliteFound` is the per-cell pre-scan;
/// the ability and IQ terms are per occupant. Draws no RNG.
/// Evidence: tools/spatial_oracle/cell_scatter.{py,json,meta.json} executes the
/// original dispatcher and ability reader.
///
/// With Phobos (`CellClass_ScatterContent_Scatter`, `0x00481778`) an elite
/// releases nobody, not even itself without the ability, and the occupant's
/// house decides the rest: `PlayerScatter` a human's, its IQ a computer's.
pub(super) fn scatter_dispatch_allowed(
    eligibility: ScatterEligibility,
    no_kidding: bool,
    elite_in_cell: bool,
    techno: Option<ScatterTechno>,
) -> bool {
    if eligibility.phobos {
        return no_kidding
            || techno.is_some_and(|facts| {
                facts.has_scatter_ability
                    || if facts.human_house {
                        eligibility.player_scatter
                    } else {
                        facts.house_iq >= eligibility.iq_scatter
                    }
            });
    }
    elite_in_cell
        || no_kidding
        || eligibility.player_scatter
        || techno.is_some_and(|facts| {
            facts.has_scatter_ability || facts.house_iq >= eligibility.iq_scatter
        })
}

/// `CellClass::Scatter_Objects`' dispatch walk (`0x00481670`): the objects of
/// one cell list, in list order, its gate hands `Scatter(coord, forced,
/// no_kidding)`. Without no-kidding the list is first pre-scanned for an
/// elite, which releases every occupant except with Phobos
/// ([`scatter_dispatch_allowed`]). `occupants` keeps the admitted.
pub(super) fn retain_scatter_admitted(
    occupants: &mut Vec<u64>,
    call: CellScatter,
    rules: &RuleSet,
    entities: &EntityStore,
    houses: &crate::sim::houses::Houses,
    interner: &StringInterner,
) {
    let CellScatter::Ask(policy) = call else {
        occupants.retain(|&id| entities.get(id).is_some());
        return;
    };
    let eligibility = ScatterEligibility::from_rules(rules);
    let elite_in_cell = occupants.iter().any(|&id| {
        entities
            .get(id)
            // `Scatter_Objects`' elite pre-scan: each occupant's `IsElite`.
            .is_some_and(|entity| entity.veterancy.rank() >= RANK_ELITE_U16)
    });
    occupants.retain(|&id| {
        entities.get(id).is_some_and(|occupant| {
            scatter_dispatch_allowed(
                eligibility,
                false,
                elite_in_cell,
                Some(ScatterTechno::from_entity(
                    occupant, rules, houses, policy, interner,
                )),
            )
        })
    });
}

/// The flags of `TechnoClass::ReceiveDamage`'s Scatter call: forced, no
/// no-kidding (`0x00702D00..0x00702D04` push `0, 1`).
const RECEIVE_DAMAGE_SCATTER_FLAGS: ScatterFlags = ScatterFlags::new(true, false);

/// The side of `TechnoClass::ShouldRetaliate @ 0x007087C0` (called at
/// `0x00702A43`) a damage receiver took. A null source refuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DamageRetaliation {
    Accepted,
    Refused,
}

/// `TechnoClass::ReceiveDamage`'s scatter gates (`0x00702B47..0x00702CFC`),
/// in native order. Both arms need a Foot (`+0x14` bit 2) with no Target
/// (`+0x2B4`) and no NavCom (`+0x5A4`). The refused arm (`0x00702BFE`)
/// first needs the current mission's `Scatter=` (`0x005B3A00` `+9`), no
/// tether (`+0x418`) and a locomotor that is not moving (`ILocomotion+0x10`;
/// a null one raises `E_POINTER` at `0x00702C3F`), then refuses an Aircraft
/// (WhatAmI 2) and admits an owner not controlled by a human. Either arm then
/// admits `[CombatDamage] PlayerScatter=` (`Rules+0x17ED`) or the current
/// rank's SCATTER ability (`+0x29F` veteran, `+0x2B1` elite). Nothing here
/// draws RNG or writes state.
fn receive_damage_scatter_admitted(
    entity: &GameEntity,
    mission: crate::sim::mission::MissionCom,
    has_target: bool,
    retaliation: DamageRetaliation,
    human: bool,
    rules: &RuleSet,
    interner: &StringInterner,
    blocks_landing: bool,
) -> Result<bool, String> {
    if !matches!(
        entity.category(),
        EntityCategory::Infantry | EntityCategory::Unit | EntityCategory::Aircraft
    ) {
        return Ok(false);
    }
    let refused = retaliation == DamageRetaliation::Refused;
    if refused
        && (!mission_permits_scatter(mission, rules)
            || entity.seldom.tether.partner().is_some()
            || super::motion_query::is_moving(entity, blocks_landing)
                .ok_or("damage Scatter requires an active locomotor Is_Moving")?)
    {
        return Ok(false);
    }
    if has_target || entity.navigation.nav_com().is_some() {
        return Ok(false);
    }
    if refused {
        if entity.category().is_aircraft() {
            return Ok(false);
        }
        if !human {
            return Ok(true);
        }
    }
    if rules.general.player_scatter {
        return Ok(true);
    }
    let object = interner
        .object_type(entity.type_ref(), rules)
        .ok_or("damage Scatter requires a Techno type")?;
    Ok(crate::sim::combat::veterancy::has_weapon_ability(
        entity.veterancy.rank_kind(),
        object,
        crate::rules::object_type::Ability::Scatter,
    ))
}

/// `TechnoClass::ReceiveDamage`'s scatter tail
/// (`0x00702B47..0x00702D0B`), after the retaliation decision and any
/// `Override_Mission`: when [`receive_damage_scatter_admitted`] passes,
/// `Scatter(null, RECEIVE_DAMAGE_SCATTER_FLAGS)`, the tail's last act: left
/// for the world caller ([`crate::sim::world::CallFollowUp::Scatter`]),
/// which makes it when its call returns.
///
/// Evidence: tools/spatial_oracle/receive_damage_scatter.{py,json,meta.json}
/// executes the original gates on both arms and records the call's
/// arguments; the null-coordinate Scatter bodies have their own corpora.
pub(crate) fn receive_damage_scatter(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &crate::sim::houses::Houses,
    id: u64,
    retaliation: DamageRetaliation,
    rules: &RuleSet,
) -> Result<(), String> {
    let blocks_landing = entities.flight_attitude(id).blocks_landing();
    let Some((entity, hot)) = entities.get_with_hot(id) else {
        return Ok(());
    };
    // A Foot whose type the rules do not resolve owns no locomotor;
    // native always has one, whose answers would decide the gates and the
    // Scatter body. Such a Foot never takes this Scatter.
    if entity.locomotor.is_none() {
        return Ok(());
    }
    let human = owner_is_human(session, houses, entity.owner());
    let has_target = hot.attack_target().target().is_some();
    if !receive_damage_scatter_admitted(
        entity,
        hot.mission(),
        has_target,
        retaliation,
        human,
        rules,
        interner,
        blocks_landing,
    )? {
        return Ok(());
    }
    call_follow_ups.scatter(id, None, RECEIVE_DAMAGE_SCATTER_FLAGS);
    Ok(())
}

/// `FootClass::AI`'s idle scatter (`0x004DADF5..0x004DAE59`), after the
/// move sound and before the piggyback end: on every frame whose low six
/// bits are all set, a Foot with no NavCom (`+0x5A4`), off a bridge
/// (`+0x8C`), on a flat cell (GetCell `0x005F6960`, slope `+0x11C`),
/// whose terrain projection names another cell (vt+0x2B0 `0x0070C620`)
/// and with GetHeight (`0x005F5F40`) zero takes `Scatter(null, true,
/// false)`. A unit left at the foot of a cliff, drawn over the higher
/// cell, moves off. The Scatter ends the check: left for the world caller
/// ([`crate::sim::world::CallFollowUp::Scatter`]).
pub(crate) fn foot_idle_scatter(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
) {
    if binary_frame & 0x3F != 0x3F {
        return;
    }
    let (Some((entity, status)), Some(terrain)) =
        (entities.get_with_status(id), resolved_terrain)
    else {
        return;
    };
    if !entity.category().is_foot() || entity.navigation.nav_com().is_some() || status.on_bridge() {
        return;
    }
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let location = super::ground_pose::position_world_coord(&entity.position);
    let cell = super::ground_pose::query_object_cell(&cells, location);
    if cells.ground_fields(cell).1 != 0
        || !super::ground_pose::terrain_projection_differs(&cells, [location.x, location.y])
        || super::air_movement::current_fly_height(entity, status.on_bridge(), Some(terrain)) != 0
    {
        return;
    }
    call_follow_ups.scatter(id, None, ScatterFlags::new(true, false));
}

impl Simulation {
    /// `TechnoClass::Scatter(coord, forced, no_kidding)` (vtable `+0x174`):
    /// `source` is the coordinate to scatter away from; `None`, like the
    /// all-zero coordinate the receivers test for, takes the null arms.
    /// Answers whether an Infantry receiver's immediate Process changed bridge
    /// state. Missing map state leaves the receiver where it stands; malformed
    /// live class state is an error.
    pub fn scatter(
        &mut self,
        id: u64,
        source: Option<DriveCoord>,
        flags: ScatterFlags,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let Some((entity, hot)) = self.substrate.entities.get_with_hot(id) else {
            return Ok(false);
        };
        let mission = hot.mission();
        let source = source.filter(|coord| *coord != super::foot_coordinate::NULL_COORD);
        match (entity.category(), source) {
            (EntityCategory::Unit, None) => {
                unit_scatter_null(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.terrain_objects,
                    self.map.zone_grid.as_ref(),
                    self.map.path_grid.as_deref(),
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    id,
                    flags,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                Ok(false)
            }
            (EntityCategory::Unit, Some(source)) => {
                let scattered = unit_scatter_from(
                    self.playfield_bounds(),
                    self.object_placement_scope_depth(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &mut self.substrate.entities,
                    &self.substrate.miners,
                    &mut self.substrate.slave_managers,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &mut self.scenario_rng,
                    &self.fog,
                    &self.house_alliances,
                    &*self.team_script_vm,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    &self.ares_firestorm,
                    id,
                    source,
                    flags,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                scattered?;
                Ok(false)
            }
            (EntityCategory::Infantry, None) => {
                self.infantry_scatter_null(id, flags, true, rules, registry, frame_effects)
            }
            (EntityCategory::Infantry, Some(source)) => {
                self.infantry_scatter_from(
                    id,
                    (source.x, source.y),
                    flags,
                    rules,
                    registry,
                    frame_effects,
                )?;
                Ok(false)
            }
            (EntityCategory::Aircraft, _) => {
                if mission_permits_scatter(mission, rules) {
                    crate::sim::aircraft::enter_idle_mode_for(self, id, rules, frame_effects);
                }
                Ok(false)
            }
            _ => Ok(false),
        }
    }
}

/// `UnitClass::Scatter @ 0x00743A50` with a null coordinate
/// (`0x00743BE0..0x00743C9B`): after [`unit_scatter_admitted`], the
/// nearby passable cell and `SetDestination(cell, 1)` (`0x00744063..
/// 0x00744070`), whose answer native does not read. This arm draws no
/// RNG, queues no mission and runs no Process. The setter
/// ([`Simulation::set_unit_destination`]) reaches the Move_To of
/// every retail Unit locomotor.
fn unit_scatter_null(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    flags: ScatterFlags,
    rules: &RuleSet,
) {
    let Some((unit, hot)) = entities.get_with_hot(id) else {
        return;
    };
    if !unit_scatter_admitted(
        interner,
        unit,
        hot.mission(),
        hot.body_facing(),
        flags,
        rules,
        binary_frame,
    ) {
        return;
    }
    if let Some(cell) = scatter_nearby_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        interner,
        terrain_objects,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        binary_frame,
        id,
        rules,
    ) {
        // The setter is this scatter's last act: left for the world
        // caller ([`CallFollowUp::UnitDestination`]), which makes it when its
        // call returns.
        call_follow_ups.push(CallFollowUp::UnitDestination {
            id,
            target: NavTargetRef::cell(cell.0, cell.1),
            clear_queue: true,
        });
    }
}

/// `UnitClass::Scatter @ 0x00743A50` with a real coordinate
/// (`0x00743CA0..0x00744070`), after [`unit_scatter_admitted`]. In native
/// order it refuses:
/// - the current mission's MissionControl `Paralyzed=` (`+7`,
///   `0x00743CA7`; no mission reads it clear);
/// - a harvester docked for unload (`miner.unload_active`,
///   `0x00743CD7`);
/// - a NavCom (`+0x5A4`) with the turret rotation latch (`+0x6AF`,
///   `0x00743CFD`); a NavCom without no-kidding was refused before;
/// - unless forced, a Target (`+0x2B4`, [`crate::sim::combat::target_present`])
///   three times in four: one Scenario `RandomRanged(1, 4)` must answer 1
///   (`0x00743D2B`).
///
/// Then the away heading's octant with one Scenario `RandomRanged(0, 2)`
/// less one ([`OctantJitter::Unit`]), the shared Foot walk
/// ([`Self::foot_scatter_neighbor`]) and, for a found cell,
/// `Queue_Mission(Move, 0)` and `SetDestination(cell, 1)`
/// (`0x0074404A..0x00744070`, whose answer native does not read). No
/// Process runs. Native execution: tools/spatial_oracle/unit_source_scatter.
pub(super) fn unit_scatter_from(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &crate::sim::houses::Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    source: DriveCoord,
    flags: ScatterFlags,
    rules: &RuleSet,
) -> Result<(), String> {
    let Some((unit_slot, unit)) = entities.get_in_hot_slot(id) else {
        return Ok(());
    };
    let turret_latched = entities.turret_rotation_latch_at(unit_slot).is_set();
    let unit_mission = entities.mission_at(unit_slot);
    if !unit_scatter_admitted(
        interner,
        unit,
        unit_mission,
        entities.body_facing_at(unit_slot),
        flags,
        rules,
        session.binary_frame(),
    ) || crate::sim::mission::control::current_control(rules, &unit_mission)
        .is_some_and(|entry| entry.paralyzed)
        || miners.get(id).is_some_and(|miner| miner.unload_active())
        || (unit.navigation.nav_com().is_some() && turret_latched)
    {
        return Ok(());
    }
    if crate::sim::combat::target_present(
        entities.attack_target_at(unit_slot).target(),
        &*entities,
        terrain_objects,
    ) && !flags.forced
        && rng.next_range_u32_inclusive(1, 4) != 1
    {
        return Ok(());
    }
    let current = super::foot_coordinate::current_coordinate(unit);
    let start = super::scatter_cell::source_start_direction(
        (current.x, current.y),
        (source.x, source.y),
        OctantJitter::Unit,
        &mut *rng,
    );
    let Some(cell) = foot_scatter_neighbor(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        &*entities,
        slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        terrain,
        overlays,
        ares_firestorm,
        id,
        start,
        rules,
    )?
    else {
        return Ok(());
    };
    if let Some((unit, mut hot)) = entities.hot_slot_mut(id) {
        crate::sim::mission::authority::queue_entity_mission_deferred(
            unit,
            hot.mission_mut(),
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Move),
        );
    }
    call_follow_ups.push(CallFollowUp::UnitDestination {
        id,
        target: NavTargetRef::cell(cell.0, cell.1),
        clear_queue: true,
    });
    Ok(())
}

/// `FootClass::Find_Nearby_Passable_Cell` as both null-coordinate Scatter
/// arms call it (Unit `0x00743C6B`, Infantry `0x0051D41D`, identical
/// arguments): from the navigation cell (`vt+0x4C`, `0x004DBDF0`), with the
/// type's SpeedType, zone -1, Normal, the Foot's bridge byte (`+0x8C`), a
/// 1x1 rectangle, flags (0,1,0,1) and a zeroed target cell. `None` when
/// the search finds nothing or the map has no native Size.
pub(super) fn scatter_nearby_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> Option<(u16, u16)> {
    let (entity, status) = entities.get_with_status(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let on_bridge = status.on_bridge();
    let seed = foot_navigation_coordinate(entities, terrain, id).ok()?;
    let seed = (
        i32::from((seed.x / 256) as i16),
        i32::from((seed.y / 256) as i16),
    );
    nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        binary_frame,
        seed,
        NearbyArgs {
            check_height: true,
            ..NearbyArgs::plain(
                PassabilityArgs {
                    speed_type: object.speed_type,
                    required_zone_id: None,
                    movement_zone: MovementZone::Normal,
                    bridge_aware_zone: on_bridge,
                },
                NearbyFootprint::SINGLE,
            )
        },
    )
}

/// `CellClass::Scatter_Objects @ 0x00481670` on `layer`'s list (`+0xE4`
/// ground, `+0xE8` deck): the list is snapshotted, then each occupant
/// [`retain_scatter_admitted`] selects takes `Scatter(source, flags)`
/// (`vt+0x174`, [`Self::scatter`]) in list order. The gate reads nothing
/// a receiver writes, so selecting first dispatches the same objects, and
/// the walk reads nothing after it: each Scatter is left for the world
/// caller in list order ([`crate::sim::world::CallFollowUp::Scatter`]).
pub(crate) fn scatter_cell_objects(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &crate::sim::houses::Houses,
    cell: (u16, u16),
    layer: MovementLayer,
    source: Option<DriveCoord>,
    call: CellScatter,
    rules: &RuleSet,
) {
    let flags = ScatterFlags::new(true, matches!(call, CellScatter::Insist));
    let mut admitted = occupancy
        .get(cell.0, cell.1)
        .map_or_else(Vec::new, |occ| occ.snapshot_layer(layer));
    retain_scatter_admitted(&mut admitted, call, rules, entities, houses, interner);
    for id in admitted {
        call_follow_ups.scatter(id, source, flags);
    }
}

/// `Scatter_Objects(&Location, 1, 0, 0)` on the ground list of the
/// Target's cell (`Map[Target vt+0x48]`, `0x00565730`), even for a Target
/// on a bridge: its objects scatter away from `firer`'s Location (+0x9C).
/// `AircraftClass::Mission_Attack` asks it after each strike (`0x004184BD`
/// and the later shots), `InfantryClass::Fire_At_Target`'s tail after a
/// slow weapon's fire frame (`0x00520A85..0x00520AC7`). Each Scatter is
/// left for the world caller ([`Self::scatter_cell_objects`]).
pub(crate) fn scatter_target_cell_from(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    houses: &crate::sim::houses::Houses,
    policy: RulePolicy,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    firer: u64,
    target: crate::sim::combat::TargetKind,
    rules: &RuleSet,
) {
    let Some((actor, status)) = entities.get_with_status(firer) else {
        return;
    };
    let source = super::ground_pose::object_location(
        actor,
        status.on_bridge(),
        resolved_terrain.as_ref(),
    );
    let cells = resolved_terrain
        .as_ref()
        .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    let Some(cell) = super::ground_pose::target_get_coords(
        target,
        entities,
        voxel_anims,
        terrain_objects,
        cells.as_ref(),
    )
    .and_then(|coord| Simulation::map_coord_cell(resolved_terrain, coord.x, coord.y)) else {
        return;
    };
    scatter_cell_objects(
        occupancy,
        entities,
        call_follow_ups,
        interner,
        houses,
        cell,
        MovementLayer::Ground,
        Some(source),
        CellScatter::Ask(policy),
        rules,
    );
}

#[cfg(all(test, tests_sim_movement))]
#[path = "scatter_tests.rs"]
mod tests;

//! Building43FB20 operational edges publish gaps at the object's Logic turn.
//! House power assessment changes inputs; it does not call gap add/remove.
//! Evidence: PHASE3_GAP_OPERATIONAL_PUBLICATION_NATIVE_REPORT.md.
use super::Simulation;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::building_art::update_building_anim_power;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::power_system::PowerStates;
use crate::sim::powered_unit::powered_center_edge;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::sensor_lifecycle::update_ares_sensor_array;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::WorldMap;
use crate::sim::world::building_working_sound::building_working_sound_edge;
use crate::sim::world::building_working_sound::update_building_working_sound;
use crate::sim::world::shroud_refresh::fog_viewers;
use crate::sim::{intern::InternedId, power_system, vision};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Retained Building gap admission, separate from per-viewer cell receipts.
///
/// `TechnoClass::TechnoClass @ 0x006F2B40` clears `+0x269`/`+0x26C` and
/// `BuildingClass::BuildingClass @ 0x0043B740` clears `+0x6C8`; the original
/// Building save/load preserves all three fields. See the Phase3 gap report.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GapGeneratorRuntime {
    /// `+0x269`/`+0x26C` belong to each represented native local player's
    /// client. A single viewer's SpySat bracket can change them before
    /// `BuildingClass+0x6C8`.
    viewers: BTreeMap<InternedId, GapDeposit>,
    /// The super-charge: `TechnoClass+0x268` (GetSensorRange `0x004566D5`
    /// picks `SuperGapRadiusInCells=`; What_Action reads it at `0x004472AA`)
    /// together with `BuildingClass+0x669` (GetPowerDrain `0x0044E89F` adds
    /// the type's extra drain). The constructors clear them (`0x006F2DA2`,
    /// `0x0043B8AB`); every other writer stores both together: the
    /// Mission_Unload toggle (`0x0044E300`/`0x0044E306`,
    /// `0x0044E342`/`0x0044E349`) and the operational-off reset
    /// (`0x00454BBF`/`0x00454BC6`). Unlike `+0x269`, the toggle's inputs are
    /// simulation state, so one flag serves every client.
    #[serde(default)]
    supercharged: bool,
}

impl std::hash::Hash for GapGeneratorRuntime {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.viewers.hash(state);
        // An uncharged generator keeps its established stream.
        if self.supercharged {
            b"gap-supercharged-v1".hash(state);
        }
    }
}

impl GapGeneratorRuntime {
    /// Each viewer's deposit.
    pub(crate) fn viewers(&self) -> &BTreeMap<InternedId, GapDeposit> {
        &self.viewers
    }

    /// `TechnoClass+0x268` / `BuildingClass+0x669`.
    pub(crate) fn supercharged(&self) -> bool {
        self.supercharged
    }

    /// Drop `viewer`'s deposit, as in a world without its map.
    #[cfg(test)]
    pub(crate) fn forget_viewer_for_test(&mut self, viewer: InternedId) {
        self.viewers.remove(&viewer);
    }
}

impl crate::sim::game_entity::GameEntity {
    /// The gap super-charge (`TechnoClass+0x268`), the flag GetSensorRange
    /// (`0x004566B0`) passes to [`ObjectType::building_sensor_range`].
    ///
    /// [`ObjectType::building_sensor_range`]: crate::rules::object_type::ObjectType::building_sensor_range
    pub fn gap_supercharged(&self) -> bool {
        self.building.gap_generator.supercharged
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct GapDeposit {
    /// `TechnoClass+0x269`: deposit admission, even when no hostile viewer is
    /// present.
    active: bool,
    /// `TechnoClass+0x26C`: lazily copied signed `Type+0xCD2`, retained after
    /// removal.
    radius: i32,
}

impl GapDeposit {
    /// `TechnoClass+0x269`.
    pub(crate) fn active(&self) -> bool {
        self.active
    }

    /// `TechnoClass+0x26C`.
    pub(crate) fn radius(&self) -> i32 {
        self.radius
    }
}

/// The building's last operational sample, `BuildingClass+0x6C8`: the
/// `0x004555D0` result `BuildingClass::Update @ 0x0043FB20` takes for every
/// building and stores after its edge dispatcher returns (`0x0043FBEF`). A
/// change of sample runs the operational edges.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct LastOperational {
    operational: bool,
}

impl LastOperational {
    /// The last sample was operational.
    pub(crate) const fn is_operational(self) -> bool {
        self.operational
    }

    /// Install a fixture's sample.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, operational: bool) {
        self.operational = operational;
    }
}

/// The client maps a gap writes. Gap add `0x006FB170` and remove
/// `0x006FB470` test PlayerPtr (`0x00A83D4C`) and write only the running
/// client's Map (`0x0087F7E8`), so a computer house has none.
fn gap_viewers(
    session: &ScenarioSession,
    fog: &FogState,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
) -> Vec<InternedId> {
    fog_viewers(session, houses, reveal_viewers)
        .iter()
        .chain(fog.by_owner().keys())
        .copied()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

impl Simulation {
    /// The live hostile gap on a computer house's map, which has no client
    /// fog plane. Use the same operating state, centre and radius as a
    /// player's map callback.
    pub(crate) fn hostile_gap_for_viewer(
        &self,
        entity: &crate::sim::game_entity::GameEntity,
        viewer: InternedId,
        rules: &RuleSet,
    ) -> Option<vision::GapGeneratorSource> {
        hostile_gap_for_viewer(
            &self.substrate.entities,
            &self.interner,
            &self.house_alliances,
            &self.power_states,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            entity,
            viewer,
            rules,
        )
    }

    /// Shared4555D0 inputs represented by Building and House owners. Native
    /// The warp's HasPower latch and Tesla charger list retain separate owners.
    pub fn building_operational_state(&self, id: u64, rules: &RuleSet) -> Option<bool> {
        building_operational_state(
            &self.substrate.entities,
            &self.interner,
            &self.power_states,
            self.session.binary_frame(),
            id,
            rules,
        )
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "narrow owner inputs so object-pass callers do not pass the full Simulation"
)]
pub(crate) fn hostile_gap_for_viewer(
    entities: &EntityStore,
    interner: &StringInterner,
    house_alliances: &HouseAlliances,
    power_states: &PowerStates,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    entity: &crate::sim::game_entity::GameEntity,
    viewer: InternedId,
    rules: &RuleSet,
) -> Option<vision::GapGeneratorSource> {
    let ty = interner.object_type(entity.type_ref(), rules)?;
    if !ty.gap_generator
        || house_alliances.is_allied(interner, entity.owner(), viewer)
        || building_operational_state(
            entities,
            interner,
            power_states,
            binary_frame,
            entity.stable_id(),
            rules,
        ) != Some(true)
    {
        return None;
    }
    Some(building_gap_source(
        entity,
        entities.on_bridge(entity.stable_id()),
        ty.gap_radius_in_cells,
        resolved_terrain,
    ))
}

/// Shared4555D0 inputs represented by Building and House owners. Native
/// The warp's HasPower latch and Tesla charger list retain separate owners.
pub fn building_operational_state(
    entities: &EntityStore,
    interner: &StringInterner,
    power_states: &PowerStates,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> Option<bool> {
    building_operational_state_for_mission(
        entities,
        interner,
        power_states,
        binary_frame,
        id,
        rules,
        None,
    )
}

/// [`building_operational_state`] with an overriding effective mission.
/// NPATCH (#2972) asks it with a non-Construction mission so a player-built
/// sensor array stamps at its opening.
pub(crate) fn building_operational_state_ignoring_construction(
    entities: &EntityStore,
    interner: &StringInterner,
    power_states: &PowerStates,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> Option<bool> {
    building_operational_state_for_mission(
        entities,
        interner,
        power_states,
        binary_frame,
        id,
        rules,
        Some(0),
    )
}

fn building_operational_state_for_mission(
    entities: &EntityStore,
    interner: &StringInterner,
    power_states: &PowerStates,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    mission: Option<i32>,
) -> Option<bool> {
    let (entity, hot) = entities.get_with_hot(id)?;
    operational_state_of(
        entities,
        interner,
        power_states,
        binary_frame,
        entity,
        hot.health(),
        hot.mission(),
        rules,
        mission,
    )
}

/// [`building_operational_state_for_mission`] of an object already read.
fn operational_state_of(
    entities: &EntityStore,
    interner: &StringInterner,
    power_states: &PowerStates,
    binary_frame: u32,
    entity: &crate::sim::game_entity::GameEntity,
    health: crate::sim::combat::Health,
    entity_mission: crate::sim::mission::MissionCom,
    rules: &RuleSet,
    mission: Option<i32>,
) -> Option<bool> {
    if entity.category() != EntityCategory::Structure {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    let keeps_online = rules.ares()
        && power_states
            .get(&entity.owner())
            .is_some_and(|state| state.keeps_online(&object.id));
    let facts = power_system::OperationalFacts {
        // `0x004555DA`: an offline building (independent latch) is not
        // operational unless enough retained Tesla charge bypasses it.
        online: entity.building_online(),
        tesla_chargers: entity
            .building
            .tesla_charge
            .operational_charge_levels(entities, interner, rules),
        charger_bypass: if keeps_online {
            0
        } else if rules.phobos() {
            object.overpower_keep_online
        } else {
            2
        },
        charger_bypass_ignores_charge: keeps_online,
        emp_remaining: entity.emp_remaining(),
        health: health.current(),
        powered: object.powered,
        power_drain: object.power_drain(),
        powered_special: object.powered_special,
        owner_outage: power_outage_of(power_states, binary_frame, entity),
        needs_engineer: object.needs_engineer,
        has_engineer: entity.building.building_has_engineer.is_set(),
        effective_mission: mission.unwrap_or_else(|| entity_mission.effective().raw()),
    };
    Some(power_system::is_operational_for_output(&facts, || {
        power_states
            .get(&entity.owner())
            .is_some_and(|state| !state.has_full_power())
    }))
}

/// Same operational gates as [`building_operational_state`], except when
/// `check_power` is `false` (Phobos `Cloning.Powered=false`) power drain,
/// low-power, and owner blackout checks are skipped while online, EMP, health,
/// engineer, and Construction/Selling mission checks still hold.
pub(crate) fn building_operational_state_with_power(
    entities: &EntityStore,
    interner: &StringInterner,
    power_states: &PowerStates,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    check_power: bool,
) -> Option<bool> {
    if check_power {
        return building_operational_state(
            entities,
            interner,
            power_states,
            binary_frame,
            id,
            rules,
        );
    }
    let (entity, core, entity_mission) = entities.get_with_core_and_mission(id)?;
    let health = core.health();
    if entity.category() != EntityCategory::Structure {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    let keeps_online = rules.ares()
        && power_states
            .get(&entity.owner())
            .is_some_and(|state| state.keeps_online(&object.id));
    let facts = power_system::OperationalFacts {
        online: entity.building_online(),
        tesla_chargers: entity
            .building
            .tesla_charge
            .operational_charge_levels(entities, interner, rules),
        charger_bypass: if keeps_online {
            0
        } else if rules.phobos() {
            object.overpower_keep_online
        } else {
            2
        },
        charger_bypass_ignores_charge: keeps_online,
        emp_remaining: entity.emp_remaining(),
        health: health.current(),
        powered: false,
        power_drain: 0,
        powered_special: false,
        owner_outage: false,
        needs_engineer: object.needs_engineer,
        has_engineer: entity.building.building_has_engineer.is_set(),
        effective_mission: entity_mission.effective().raw(),
    };
    Some(power_system::is_operational_for_output(&facts, || false))
}

pub(crate) fn building_power_outage(
    entities: &EntityStore,
    power_states: &PowerStates,
    binary_frame: u32,
    id: u64,
) -> bool {
    entities
        .get(id)
        .is_some_and(|entity| power_outage_of(power_states, binary_frame, entity))
}

/// [`building_power_outage`] of an object already read.
fn power_outage_of(
    power_states: &PowerStates,
    binary_frame: u32,
    entity: &crate::sim::game_entity::GameEntity,
) -> bool {
    power_states.get(&entity.owner()).is_some_and(|state| {
        state.blackout_remaining(binary_frame) > 0 || state.has_drained_power_source()
    })
}

/// The gap add `0x006FB170`'s inputs: the operational recheck (vt+0x350,
/// `0x004555D0`) and the type's signed radius (`+0xCD2`) it caches in `+0x26C`.
pub(super) fn gap_operational_state(
    entities: &EntityStore,
    interner: &StringInterner,
    power_states: &PowerStates,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> Option<(bool, i32)> {
    let (entity, status) = entities.get_with_status(id)?;
    if !status.is_object_alive() || status.in_limbo() {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    object
        .gap_generator
        .then(|| {
            (
                building_operational_state(
                    entities,
                    interner,
                    power_states,
                    binary_frame,
                    id,
                    rules,
                ),
                object.gap_radius_in_cells,
            )
        })
        .and_then(|(state, radius)| state.map(|state| (state, radius)))
}

/// `0x0043FBEF`: Building43FB20 stores the sample an edge of
/// [`visit_building_operational`] answered in `+0x6C8`
/// ([`LastOperational`]) after the dispatcher returns, independently of the
/// dispatcher's fresh vt350 read. Action36 also calls4549B0 but does not
/// store6C8.
pub(super) fn store_last_operational(entities: &mut EntityStore, id: u64, operational: bool) {
    if let Some(entity) = entities.get_mut(id) {
        entity.building.building_last_operational.operational = operational;
    }
}

///43FB20 visits all Buildings, not just gap generators. On an operational
/// edge it plays the working sound and answers the new sample; its caller
/// then runs the4549B0 dispatcher ([`Simulation::dispatch_building_operational`]),
/// which publishes gap changes before slot power changes, and then43FBEF
/// stores6C8 ([`store_last_operational`]). No edge answers `None`.
#[must_use = "an edge owes dispatch_building_operational, then store_last_operational"]
pub(crate) fn visit_building_operational(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    map: &WorldMap,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    id: u64,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) -> Option<bool> {
    let (entity, hot) = entities
        .get_with_hot(id)
        .filter(|(_, hot)| hot.status().is_object_alive() && !hot.status().in_limbo())?;
    let operational = operational_state_of(
        entities,
        interner,
        power_states,
        session.binary_frame(),
        entity,
        hot.health(),
        hot.mission(),
        rules,
        None,
    )?;
    if entity.building.building_last_operational.is_operational() == operational {
        update_building_working_sound(
            entities,
            interner,
            session,
            fog,
            alliances,
            sounds,
            houses,
            map.resolved_terrain.as_ref(),
            super_weapons,
            id,
            rules,
            frame_effects,
        );
        return None;
    }
    // `0x0043FB6D..0x0043FBE3`: the working sound precedes the dispatcher.
    building_working_sound_edge(
        entities,
        interner,
        session,
        fog,
        alliances,
        sounds,
        houses,
        map.resolved_terrain.as_ref(),
        super_weapons,
        id,
        operational,
        rules,
        frame_effects,
    );
    Some(operational)
}

impl Simulation {
    /// For a test: [`visit_building_operational`] and, on an edge, the
    /// dispatcher and the `0x0043FBEF` store, as its Logic caller
    /// (`object_ai_visit_one_with_effects`) runs them.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn visit_building_operational_for_test(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if let Some(operational) = visit_building_operational(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.sound_events,
            &self.houses,
            &self.map,
            &self.power_states,
            &self.super_weapons,
            id,
            rules,
            frame_effects,
        ) {
            self.dispatch_building_operational(id, rules, registry, frame_effects);
            store_last_operational(&mut self.substrate.entities, id, operational);
        }
    }

    /// Original4549B0: a direct caller dispatches even without a43FB20 edge.
    /// The first virtual350 read is the shared4555D0 operational predicate.
    pub(crate) fn dispatch_building_operational(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(operational) = building_operational_state(
            &self.substrate.entities,
            &self.interner,
            &self.power_states,
            self.session.binary_frame(),
            id,
            rules,
        ) else {
            return;
        };
        // The dispatcher opens with its `PowersUnit=` arms
        // (`sim::powered_unit`).
        powered_center_edge(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &*self.team_script_vm,
            &mut self.houses,
            &self.map,
            &self.ares_firestorm,
            &self.ares_tunnels,
            &self.trigger_runtime,
            id,
            operational,
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        // Ares hook4549F8 (10016E30) updates a sensor array on the on edge
        // right after that arm.
        if rules.ares() && operational {
            update_ares_sensor_array(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &mut self.fog,
                &mut self.lifecycle_outputs,
                &self.houses,
                &self.power_states,
                id,
                rules,
                registry,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
        // The `0x004549B0` off edge frees a Psychic Tower's captives
        // (`0x00454B3D`) before its gap and power slots.
        if !operational {
            // Ares BuildingClass_UpdatePowered_PrismForward (10016950, hook
            // 0x454B3D) takes the building out of its Prism network first.
            if rules.ares() {
                self.substrate.ares_prism_remove_from_network(id, true);
            }
            self.free_all_captures(id, rules, registry, frame_effects);
            // Ares hook454B5F (10016E30) on the off edge.
            if rules.ares() {
                update_ares_sensor_array(
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &mut self.lifecycle_outputs,
                    &self.houses,
                    &self.power_states,
                    id,
                    rules,
                    registry,
                );
                self.apply_call_follow_ups(rules, frame_effects);
            }
        }
        if let Some((_, radius)) = gap_operational_state(
            &self.substrate.entities,
            &self.interner,
            &self.power_states,
            self.session.binary_frame(),
            id,
            rules,
        ) {
            // `0x00454B91..0x00454BEB`: the off edge's removal (`+0x269` set)
            // also drops a super-charge.
            let deciding_client = gap_supercharge_deciding_client(&self.session);
            let deposited = self.substrate.entities.get(id).is_some_and(|entity| {
                let viewers = &entity.building.gap_generator.viewers;
                match deciding_client {
                    Some(house) => viewers.get(&house).is_some_and(|deposit| deposit.active),
                    None => viewers.values().any(|deposit| deposit.active),
                }
            });
            let viewers = gap_viewers(&self.session, &self.fog, &self.houses, &self.reveal_viewers);
            for viewer in viewers {
                Self::set_building_gap_for_viewer(
                    &self.interner,
                    &mut self.fog,
                    &self.house_alliances,
                    &mut self.substrate,
                    &self.houses,
                    &self.map.resolved_terrain,
                    id,
                    viewer,
                    operational,
                    radius,
                );
            }
            if !operational && deposited {
                drop_gap_supercharge(
                    &mut self.substrate.entities,
                    &self.session,
                    &self.fog,
                    &self.houses,
                    &self.reveal_viewers,
                    &mut self.power_states,
                    id,
                    radius,
                );
            }
        }
        update_building_anim_power(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.building_upgrade_art_names,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.fog,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.expiry_listeners,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &self.power_states,
            &mut self.alpha_shapes,
            id,
            operational,
            rules,
        );
    }
}

/// Whose `+0x269` gates the off edge's removal and super-charge reset
/// (`0x00454B9B`): native reads the running client's own copy, written by
/// gap add `0x006FB170` (`0x006FB1CD`) and remove `0x006FB470`
/// (`0x006FB4BB`). Their PlayerPtr (`0x00A83D4C`) test passes on every
/// client in play, so the copies differ only through the reveal and
/// alliance brackets below. In a single-client game the running client is
/// the current House, so its viewer's deposit decides. `None` asks
/// whether any viewer holds a deposit.
///
/// Residual: `None` for a network game, where the current House is
/// client-local (absent from the peer hash) and must not decide the
/// shared super-charge and its 9000 drain, and for a session without a
/// current House (headless, a bare fixture). Native multiplayer desyncs
/// whenever the clients' copies disagree, so it gives no single answer;
/// `any` is VERA's deterministic stand-in. The copies diverge in two ways
/// (case 1 runs in `gap_supercharge_tests` for the skirmish answer):
/// 1. Trigger: Make_Ally under `[AudioVisual] AllyReveal=yes` (retail) while
///    the generator is operational. The remove bracket (`0x004F9B9A`,
///    before the ally bit) takes the gap arm on the new ally's client and
///    the re-add bracket (`0x004F9F4F`) takes the allied-Building arm, so
///    that client keeps 0 until a later add on it: the generator's next on
///    edge, the Mission_Unload toggle's re-add (`0x0044E29D..0x0044E36B`),
///    a Make_Enemy re-add bracket (`0x004FA1E3`) or an owner change's
///    remove/re-add (`0x00448260`).
/// 2. Trigger: a one-client map transition (Reveal or Reset_Shroud for
///    PlayerPtr: SpySat gain or loss, a reveal crate, a trigger) after the
///    generator stops being operational and before its Update edge; the
///    re-add rechecks the lost operational state and leaves 0.
///
/// Effect in a network game: a client holding 0 keeps the charge and the
/// extra drain where VERA drops both; downstream, the kept drain can hold
/// the owner in low power on that client. Frequency: rare. Case 1 needs
/// an alliance with a charged generator's owner followed by its power
/// loss with none of those re-adds in between (an owner toggling the
/// charge already re-adds); case 2 needs a same-frame coincidence.
fn gap_supercharge_deciding_client(session: &ScenarioSession) -> Option<InternedId> {
    if session.execution_topology().is_lockstep() {
        return None;
    }
    session.current_house()
}

/// The off edge's super-charge reset (`0x00454BAF..0x00454BEB`): clear
/// `+0x268`/`+0x669`, dirty House+5778 and restore `+0x26C` to
/// `GapRadiusInCells=` (`Type+0xCD2`). Its closing add (vt+0x414,
/// `0x006FB170`) rechecks the operational state the edge just lost, so it
/// deposits nothing. It runs only inside the removal that
/// [`gap_supercharge_deciding_client`]'s deposit admits.
fn drop_gap_supercharge(
    entities: &mut EntityStore,
    session: &ScenarioSession,
    fog: &FogState,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
    power_states: &mut PowerStates,
    id: u64,
    radius: i32,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    if !entity.building.gap_generator.supercharged {
        return;
    }
    let owner = entity.owner();
    let viewers = gap_viewers(session, fog, houses, reveal_viewers);
    let entity = entities.get_mut(id).unwrap();
    entity.building.gap_generator.supercharged = false;
    for viewer in viewers {
        entity
            .building
            .gap_generator
            .viewers
            .entry(viewer)
            .or_default()
            .radius = radius;
    }
    crate::sim::world::Simulation::invalidate_house_power(houses, &mut *power_states, owner, false);
}

impl Simulation {
    /// Building What_Action's gap rung (`BuildingClass::What_Action @
    /// 0x00447210`, `0x00447286..0x004472E7`) once Techno What_Action
    /// answered the self action for the current player's lone selected
    /// object: `None` for a non-`GapGenerator=` type (`Type+0xCD1`), which
    /// takes the other self rungs. A gap generator owned by the current
    /// player (`0x004472A0`) keeps the self action while super-charged
    /// (`+0x268`), or while its House's retained output less drain (IHouse
    /// Power_Output vt+0x20 `0x004F6A00` minus Power_Drain vt+0x24
    /// `0x004F6A10`, a wrapping SUB) exceeds the type's extra drain
    /// (`Type+0xEEC`, signed `JLE`); otherwise it answers 0 (`0x004473B9`).
    /// The self click then queues Mission Unload
    /// (`BuildingClass::ClickedAction @ 0x00443410`, `0x004434FF..0x00443514`),
    /// which runs [`toggle_gap_supercharge`].
    pub fn gap_generator_self_action(&self, id: u64, rules: &RuleSet) -> Option<bool> {
        gap_generator_self_action(
            &self.substrate.entities,
            &self.interner,
            &self.power_states,
            id,
            rules,
        )
    }
}

/// Building What_Action's gap rung (`BuildingClass::What_Action @
/// 0x00447210`, `0x00447286..0x004472E7`) once Techno What_Action
/// answered the self action for the current player's lone selected
/// object: `None` for a non-`GapGenerator=` type (`Type+0xCD1`), which
/// takes the other self rungs. A gap generator owned by the current
/// player (`0x004472A0`) keeps the self action while super-charged
/// (`+0x268`), or while its House's retained output less drain (IHouse
/// Power_Output vt+0x20 `0x004F6A00` minus Power_Drain vt+0x24
/// `0x004F6A10`, a wrapping SUB) exceeds the type's extra drain
/// (`Type+0xEEC`, signed `JLE`); otherwise it answers 0 (`0x004473B9`).
/// The self click then queues Mission Unload
/// (`BuildingClass::ClickedAction @ 0x00443410`, `0x004434FF..0x00443514`),
/// which runs [`toggle_gap_supercharge`].
pub fn gap_generator_self_action(
    entities: &EntityStore,
    interner: &StringInterner,
    power_states: &PowerStates,
    id: u64,
    rules: &RuleSet,
) -> Option<bool> {
    let entity = entities.get(id)?;
    if entity.category() != EntityCategory::Structure {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    if !object.gap_generator {
        return None;
    }
    if entity.building.gap_generator.supercharged {
        return Some(true);
    }
    let (output, drain) = power_states
        .get(&entity.owner())
        .map_or((0, 0), power_system::PowerState::effective_totals);
    Some(output.wrapping_sub(drain) > object.extra_power.drain())
}

/// Mission_Unload's gap arm (`BuildingClass::Mission_Unload @ 0x0044D880`,
/// `0x0044E29D..0x0044E36B`) for a `GapGenerator=` type with a nonzero
/// `SuperGapRadiusInCells=` (`Type+0xCD1`, `Type+0xCD3`). On every client
/// it removes the gap (vt+0x418, `0x006FB470`), then:
/// - uncharged and operational (vt+0x350, `0x004555D0`): caches the
///   super radius in `+0x26C`, re-adds the gap (vt+0x414, `0x006FB170`)
///   and sets `+0x268`/`+0x669`;
/// - uncharged and not operational: restores `GapRadiusInCells=` to
///   `+0x26C` and its add deposits nothing; no flag or House write;
/// - charged: clears `+0x268`/`+0x669`, restores `GapRadiusInCells=` and
///   re-adds the gap.
///
/// A charge or discharge dirties House+5778 (`0x0044E365`), so the next
/// House update reassesses power with GetPowerDrain's extra drain.
pub(crate) fn toggle_gap_supercharge(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    power_states: &mut PowerStates,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if !object.gap_generator || object.super_gap_radius_in_cells == 0 {
        return;
    }
    let owner = entity.owner();
    let charged = entity.building.gap_generator.supercharged;
    let normal = object.gap_radius_in_cells;
    let super_radius = object.super_gap_radius_in_cells;
    let operational = building_operational_state(
        &substrate.entities,
        interner,
        &*power_states,
        session.binary_frame(),
        id,
        rules,
    ) == Some(true);
    let charge = !charged && operational;
    let radius = if charge { super_radius } else { normal };
    for viewer in gap_viewers(session, &*fog, houses, reveal_viewers) {
        crate::sim::world::Simulation::set_building_gap_for_viewer(
            interner,
            &mut *fog,
            alliances,
            &mut *substrate,
            houses,
            resolved_terrain,
            id,
            viewer,
            false,
            radius,
        );
        let entity = substrate.entities.get_mut(id).unwrap();
        entity
            .building
            .gap_generator
            .viewers
            .entry(viewer)
            .or_default()
            .radius = radius;
        if operational {
            crate::sim::world::Simulation::set_building_gap_for_viewer(
                interner,
                &mut *fog,
                alliances,
                &mut *substrate,
                houses,
                resolved_terrain,
                id,
                viewer,
                true,
                radius,
            );
        }
    }
    if charged || charge {
        substrate
            .entities
            .get_mut(id)
            .unwrap()
            .building
            .gap_generator
            .supercharged = charge;
        crate::sim::world::Simulation::invalidate_house_power(
            houses,
            &mut *power_states,
            owner,
            false,
        );
    }
}

impl Simulation {
    /// One viewer's gap add `0x006FB170` or removal `0x006FB470` (latch `+0x269`,
    /// radius `+0x26C`) around the cell of the building's Location.
    fn set_building_gap_for_viewer(
        interner: &StringInterner,
        fog: &mut FogState,
        house_alliances: &HouseAlliances,
        substrate: &mut ObjectSubstrate,
        houses: &Houses,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        viewer: InternedId,
        active: bool,
        radius: i32,
    ) {
        let Some((entity, status)) = substrate.entities.get_mut_with_status(id) else {
            return;
        };
        // CreateGap/DestroyGap (0x006FB170/0x006FB470) branch on PlayerPtr+0x1F5;
        // MPlayer_Defeated (0x004FC0B0) sets it. Each retained viewer maps to its House.
        let viewer_defeated = houses.get(&viewer).is_some_and(|house| house.is_defeated());
        let before = entity.building.gap_generator.viewers.get(&viewer);
        fog.note_gap_deposit(
            id,
            viewer,
            before.map(|deposit| (deposit.active, deposit.radius)),
        );
        let deposit = entity
            .building
            .gap_generator
            .viewers
            .entry(viewer)
            .or_default();
        if deposit.active == active {
            return;
        }
        if deposit.radius == 0 {
            deposit.radius = radius;
        }
        deposit.active = active;
        let radius = deposit.radius;
        let source = building_gap_source(
            entity,
            status.on_bridge(),
            radius,
            resolved_terrain.as_ref(),
        );
        fog.ensure_viewer(viewer);
        let spy_sat_active = houses
            .iter()
            .filter_map(|(&owner, house)| house.spy_sat_active().then_some(owner))
            .collect();
        vision::publish_gap_generator_event(
            fog,
            house_alliances,
            viewer,
            source,
            active,
            viewer_defeated,
            interner,
            &spy_sat_active,
        );
    }

    /// Techno6F6AC0 calls6FB470 before Object Conceal; DisableStuff4524E9
    /// invokes the same removal immediately, independently of operational6C8.
    /// Removal has no operational check and leaves cached26C/Building6C8 alone.
    pub(crate) fn remove_building_gap(
        interner: &StringInterner,
        fog: &mut FogState,
        house_alliances: &HouseAlliances,
        substrate: &mut ObjectSubstrate,
        houses: &Houses,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        let viewers: Vec<_> = entity
            .building
            .gap_generator
            .viewers
            .iter()
            .filter_map(|(&viewer, deposit)| deposit.active.then_some((viewer, deposit.radius)))
            .collect();
        for (viewer, radius) in viewers {
            Self::set_building_gap_for_viewer(
                interner,
                fog,
                house_alliances,
                substrate,
                houses,
                resolved_terrain,
                id,
                viewer,
                false,
                radius,
            );
        }
    }
}

/// Building448260 removes before owner transfer and rechecks4555D0 after
/// it, independently of6C8. Production ownership supplies the RuleSet.
pub(super) fn reapply_building_gap_after_owner_change(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    power_states: &PowerStates,
    id: u64,
    rules: &RuleSet,
) {
    let Some((operational, radius)) = gap_operational_state(
        &substrate.entities,
        interner,
        power_states,
        session.binary_frame(),
        id,
        rules,
    ) else {
        return;
    };
    let viewers = gap_viewers(session, &*fog, houses, reveal_viewers);
    for viewer in viewers {
        crate::sim::world::Simulation::set_building_gap_for_viewer(
            interner,
            &mut *fog,
            alliances,
            &mut *substrate,
            houses,
            resolved_terrain,
            id,
            viewer,
            operational,
            radius,
        );
    }
}

/// Map4ADEE0/4ADCD0's virtual418/414 calls, on one logical player's map.
/// Removal6FB470 reads269 without an operational gate; admission6FB170
/// rechecks4555D0. Both reuse the ordinary gap event owner and leave the
/// Building43FB20 sample6C8 alone.
pub(super) fn refresh_map_callback_gap(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &Houses,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    power_states: &PowerStates,
    binary_frame: u32,
    id: u64,
    viewer: InternedId,
    admit: bool,
    rules: &RuleSet,
) {
    let Some(radius) = map_callback_gap_radius(&substrate.entities, interner, id, rules) else {
        return;
    };
    if admit
        && building_operational_state(
            &substrate.entities,
            interner,
            power_states,
            binary_frame,
            id,
            rules,
        ) != Some(true)
    {
        return;
    }
    crate::sim::world::Simulation::set_building_gap_for_viewer(
        interner,
        &mut *fog,
        alliances,
        &mut *substrate,
        houses,
        resolved_terrain,
        id,
        viewer,
        admit,
        radius,
    );
}

/// [`refresh_map_callback_gap`] for each of `viewers` in order. A
/// callback for an object that is no gap generator changes nothing, so
/// one read settles the whole run; a gap generator takes each callback
/// with its own reread, as before.
pub(super) fn refresh_map_callback_gaps(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &Houses,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    power_states: &PowerStates,
    binary_frame: u32,
    id: u64,
    viewers: &[InternedId],
    admit: bool,
    rules: &RuleSet,
) {
    if viewers.is_empty()
        || map_callback_gap_radius(&substrate.entities, interner, id, rules).is_none()
    {
        return;
    }
    for &viewer in viewers {
        refresh_map_callback_gap(
            substrate,
            interner,
            fog,
            alliances,
            houses,
            resolved_terrain,
            power_states,
            binary_frame,
            id,
            viewer,
            admit,
            rules,
        );
    }
}

/// The gap radius the map callbacks act on: `None` unless the object
/// exists and its type is a `GapGenerator=`.
fn map_callback_gap_radius(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> Option<i32> {
    let entity = entities.get(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    object.gap_generator.then(|| object.gap_radius_in_cells)
}

/// The gap source of `entity` with `radius`: CreateGap and DestroyGap
/// centre the circle on its Location (`+0x9C`) shifted for its height
/// ([`vision::conceal_area_centre`]).
pub(super) fn building_gap_source(
    entity: &crate::sim::game_entity::GameEntity,
    on_bridge: bool,
    radius: i32,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> vision::GapGeneratorSource {
    let location = crate::sim::movement::ground_pose::object_location(entity, on_bridge, terrain);
    let (rx, ry) = vision::conceal_area_centre([location.x, location.y, location.z]);
    vision::GapGeneratorSource {
        stable_id: entity.stable_id(),
        owner: entity.owner(),
        rx: rx as u16,
        ry: ry as u16,
        radius,
    }
}

//! The Foot navigation list (`Foot+0x5AC`, count `+0x5BC`, loop flag
//! `+0x6B1`): posts a Foot visits one at a time. Its state belongs to
//! [`NavigationState`](super::navcom::NavigationState); these are the list's
//! queue and send operations.
//!
//! - Producers: ExitObject's Infantry post (`0x00444DAC`,
//!   `production_queue::infantry_exit_tail`) and the Unit setter's
//!   WeaponsFactory arm (`0x00742E28`, `crate::sim::movement::track_path::unit_factory_exit_arm`):
//!   an order to a vehicle still leaving its war factory.
//! - Consumers: Handle_Navigation_List from Infantry (`0x0051CC21`) and Unit
//!   (`0x00738A2F`) Enter_Idle_Mode, Mission_Area_Guard's head for a
//!   computer Foot ([`Simulation::area_guard_navigation_head`]), and Unit
//!   Per_Cell_Process's building Scatter tail, which reads the count
//!   (`0x0073ABAE`, `Simulation::unit_per_cell_building_scatter`).
//! - Clears: the MEGAMISSION event (`0x004C7453`, `crate::sim::mission::retask::queue_megamission`),
//!   the IDLE event (`0x004C758B`, `0x004C759C`), the Unit setter's
//!   WeaponsFactory arm (`0x00742DFF`) and Unit Receive_Radio's message 7
//!   (`0x00737546`, an arm with no represented sender). PointerExpired
//!   removes every entry naming the expiring object
//!   (`0x004D9B43..0x004D9B95`).
//!
//! RESIDUALS: two setters insert their destination at the list's front, and
//! neither is ported. Both are dormant on retail data.
//! - Unit Assign_Destination (`0x00741E8E..0x00741F97`), for a moving Unit
//!   whose type's `MovementZone=` is `Subterannean` (TechnoType `+0xD2C`,
//!   set at `0x0071608A`) and whose active locomotor is Drive (CLSID
//!   `0x007E9A30`). No retail rules, mode or map file names that zone.
//! - Infantry Assign_Destination (`0x0051AD17..0x0051AE23`), for a walking
//!   `JumpJet=` infantryman (see `assign_infantry_destination`). Retail sets
//!   `HoverAttack=` on each such type.
//!
//! Trigger: a map or mode layer that sets the key. Effect: the order replaces
//! the current post instead of preceding it.

use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::production::production_spawn::is_weapons_factory;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::WorldMap;

/// `FootClass::Queue_Navigation_List @ 0x004DA0E0`: the list takes
/// `target` ([`NavigationState::queue_nav_list`]). Then a Foot with no
/// NavCom whose mission (Get_Mission, vt+0x184) is Guard enters idle
/// mode (vt+0x484(0, 1), `0x004DA1A6`), unless radio contact 0 is a
/// `WeaponsFactory=` building (`0x0065AD30`, BuildingType `+0x16BD`).
/// The native null-target return (`0x004DA0EB`) has no caller here. The
/// idle entry ends the call: left for the world caller
/// ([`crate::sim::world::CallFollowUp::Idle`]), which makes it when its
/// call returns.
///
/// [`NavigationState::queue_nav_list`]: super::navcom::NavigationState::queue_nav_list
pub(crate) fn queue_navigation_list(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    id: u64,
    target: NavTargetRef,
    rules: &RuleSet,
) {
    let Some((entity, hot)) = entities.hot_slot_mut(id) else {
        return;
    };
    let mission = hot.mission();
    let names_self = TargetKind::from(target) == TargetKind::Entity(id);
    let note = entity.note_names();
    entity.navigation.queue_nav_list(target, names_self, note);
    if entity.navigation.nav_com().is_some()
        || mission.effective().known() != Some(MissionType::Guard)
    {
        return;
    }
    let factory_contact = entity
        .seldom
        .radio_contacts
        .slot(0)
        .is_some_and(|contact| is_weapons_factory(&*entities, interner, contact, rules));
    if !factory_contact {
        call_follow_ups.idle(id);
    }
}

/// `FootClass::Handle_Navigation_List @ 0x004DA030`: a Foot without a
/// NavCom whose list has a head is sent there
/// ([`Self::send_to_navigation_head`]).
pub(crate) fn handle_navigation_list(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    if entity.navigation.nav_com().is_some() {
        return;
    }
    let Some(&head) = entity.navigation.nav_list().first() else {
        return;
    };
    send_to_navigation_head(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map,
        id,
        head,
        rules,
    );
}

/// `FootClass::Mission_Area_Guard`'s list head (`0x004D6B23..0x004D6B8D`),
/// after the tank bunker and building-entry heads: a Foot whose owner is
/// not controlled by a human (`0x0050B730`), with no NavCom, whose list
/// head is its ArchiveTarget (`+0x218`), is sent there
/// ([`Self::send_to_navigation_head`]). The mission body follows either
/// way. A missing House sends nothing.
pub(crate) fn area_guard_navigation_head(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    let computer = houses
        .get(&entity.owner())
        .is_some_and(|house| !house.is_controlled_by_human(session.rule_policy()));
    if !computer || entity.navigation.nav_com().is_some() {
        return;
    }
    let Some(&head) = entity.navigation.nav_list().first() else {
        return;
    };
    if entity.archive_target() != Some(TargetKind::from(head)) {
        return;
    }
    send_to_navigation_head(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map,
        id,
        head,
        rules,
    );
}

/// The send both consumers make: vt+0x480(head, 1) (`0x004DA062`,
/// `0x004D6B65`), then the list rotates
/// ([`NavigationState::rotate_nav_list`]), both left for the world
/// caller in that order.
///
/// [`NavigationState::rotate_nav_list`]: super::navcom::NavigationState::rotate_nav_list
fn send_to_navigation_head(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    id: u64,
    head: NavTargetRef,
    rules: &RuleSet,
) {
    if let Err(cause) = crate::sim::mission::authority::leave_destination_represented(
        entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        id,
        Some(head),
        rules,
        false,
    ) {
        log::debug!("Foot {id} navigation list head: {cause}");
    }
    call_follow_ups.push(crate::sim::world::CallFollowUp::NavListRotate { id, head });
}

#[cfg(all(test, tests_sim_movement))]
#[path = "nav_list_tests.rs"]
mod tests;

//! Building docking system — repair depot (`UnitRepair=yes`) admission,
//! waiting, service and release.
//!
//! Native shape (gamemd.exe, all read this task):
//!
//! - **Admission is contact-slot capacity, no stored queue.** The depot's
//!   `RadioClass` contact array is sized once at construction:
//!   `BuildingClass::Constructor` 0x0043BCBD reads `Type+0x1780`
//!   (`NumberOfDocks=`), clamps `< 1 ⇒ 1` and calls `Set_Contact_Count`
//!   (0x0043BCD0). Nothing in the binary keeps a waiting list.
//! - **The order admits one unit; the rest pend.** The player's Enter order
//!   runs `UnitClass::Set_Destination` 0x00741970 with the depot
//!   ([`Simulation::set_unit_destination`]): a free depot is sent DOCKING and HELLOs the unit
//!   into its slot, and the unit drives for the pad; a depot holding a contact
//!   becomes a damaged unit's pending entry (`Unit+0x500`, 0x00741D9F) with no
//!   destination. A pending unit's Enter dispatch parks it beside the depot
//!   (`0x0070D8F0`), and its `FootClass::AI` asks HELLO then CAN_LOAD every
//!   frame (`0x0070D7E0`, [`try_pending_entry`]): whichever pending unit's AI
//!   runs first after the slot frees takes it and drives for the pad. No
//!   unit without the slot is sent to the pad.
//! - **A contact re-probes on its Enter cadence.** `FootClass::Mission_Enter`
//!   0x004D9290 sends `0x0E` to `Contacts[0]` (or to the archive target
//!   `+0x218`, 0x004D929F) on every dispatch, then re-arms
//!   `ftol([current mission] Rate * 900) + RandomRanged(0, 2)` (0x004D946C..0x004D9497,
//!   Scenario stream).
//! - **`BuildingClass::Receive_Radio(0x0E)` 0x0043C2D0 for a UnitRepair
//!   building** (0x0043C7E9..): `+0x660` power flag off ⇒ 10; already linked
//!   AND `Transmit(0x22)` == 10 (0x0043C824..C842) ⇒ 10; the Hospital/Armory
//!   branch (`Type+0x16C1/+0x16C2`, 0x0043CB0C) is NOT taken, so a depot never
//!   evicts a repaired occupant on a probe; not linked and
//!   `Has_Free_Or_Own_Contact_Slot` 0x0065ADF0 ⇒ the building HELLOs the sender
//!   (0x0043C8B0..C8C3); then `0x13` and return 1 (0x0043C9F5..CA37). There
//!   is no `0x12` move assignment for depots — the unit's own NavCom (the
//!   depot, whose `+0x4C` is the pad) drives it.
//! - **`ObjectClass::Receive_Radio(0x22)` 0x005F5320**: health ratio ≥
//!   `Rules+0x16F8` ⇒ 10 else 1. `Rules+0x16F8` is not an INI key:
//!   `RulesClass::ReadAudioVisual` 0x0066B323/0x0066B32D stores the double 1.0
//!   unconditionally. Completion tests ordered ratio >= 1, including signed
//!   Strength and masked division by zero; unordered does not complete.
//! - **Reply 10 to the waiter**: `Mission_Enter` 0x004D92D0 sends BREAK and
//!   calls `Enter_Idle_Mode` (+0x484 = 0x00738970). BREAK preserves NavCom,
//!   so an installed destination selects Move before the harvester arm.
//!   Without NavCom, plain units select Guard; Harvester=yes units select
//!   Harvest unless a human owner stands off ore.
//! - **Release of a repaired occupant** is the building's repair mission
//!   (`BuildingClass::MissionRepairAndProduce` 0x0044B780, 0x0044C2AE..C4B0 and
//!   0x0044BD5E..). A first paid step, even one reaching full health, starts
//!   the independent service progress. Its next repair request releases on
//!   replies other than Roger or InsufficientFunds. The occupant gets
//!   `Queue_Mission(Move)`, `Set_Destination(exit cell)` and BREAK, and its
//!   pending entry is cleared. State1 clears ArchiveTarget after a valid
//!   release; state2 clears it only when returning an AI unit to its archive.
//!   The exit cell is the depot's own rally point (its
//!   ArchiveTarget, 0x0044C40D..C454) when set, else
//!   `BuildingClass::GetDockCellForObject` 0x0044EFB0: the foundation exit list
//!   (`Type+0xED4`, initializer 0x0045C300) walked in order until the unit can
//!   enter the cell. Scatter (`FootClass::Receive_Radio 0x17`) is only reached
//!   from the Hospital/Armory loop and is not part of the depot flow.
//! - **AI sale of a useless contact** follows a successful status-1
//!   `RepairTick` when the contact is damaged or has `ManualReload=` set.
//!   `BuildingClass::MissionRepairAndProduce` 0x0044C2FE..C312 gates the
//!   `0x0044C4BC` contact check on that predicate and a Roger/RepairComplete
//!   reply. It then reads Techno+3D0 and the current owner's
//!   `IsControlledByHuman` (0x0050B730). An AI-owned useless Foot reaches
//!   `FootClass::On_Sold` (0x004D9F70); a human-owned contact remains.
//!
//! Repair payment/heal is the canonical Techno radio receiver6F4AB0.
//! The Building mission44B780 owns status and its independent+620 progress.
//! Evidence and coverage: tools/spatial_oracle/building_repair.depot_service.md.
//! Marked waiter/near-stop controls: building_repair.depot_waiters.{json,md}.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on rules/, sim/radio, sim/movement, sim/mission.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::cell_rect::cell_passability_map;
use crate::sim::combat::TargetKind;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::techno_nearby_location;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::assign_null_destination;
use crate::sim::movement::locomotion::power::locomotor_power_off;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::radio::{self, RadioMessage, RadioPayload, RadioResponse};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
#[cfg(all(test, tests_sim_c_g))]
use crate::sim::world::StableIdCursor;
use crate::sim::world::WorldMap;
use crate::sim::world::cell_objects;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::map_cell_in_bounds;
use crate::sim::world::{SimSoundEvent, Simulation};

///Type+ED4: original45C300 startup's22 terminated rows at89D368+id*78.
///The row order is native data, including refinery/special foundations that
///are not rectangular rings. Both depot exit scanning and factory Unload use
///this owner. Native execution: anytown_damage/unit_unlimbo foundation rows.
///The list is read in place: a custom foundation's outline, or its row.
pub fn foundation_exit_list(
    foundation: &crate::rules::foundation::Foundation,
) -> impl Iterator<Item = (i32, i32)> + '_ {
    let (outline, row): (&[(i16, i16)], &[(i32, i32)]) = match foundation.custom_outline() {
        Some(outline) => (outline, &[]),
        None => (
            &[],
            &FOUNDATION_EXIT_ROWS[usize::from(foundation.selector())],
        ),
    };
    outline
        .iter()
        .map(|&(x, y)| (i32::from(x), i32::from(y)))
        .chain(row.iter().copied())
        .take_while(|&pair| pair != (0x7FFF, 0x7FFF))
}

/// Building459CA0: any in-Size exit-list cell with no ground-list object
/// and admitted by Cell4834A0(Foot,0,0,-1,Normal,-1,1). This is the
/// reinforcement receiver's preflight, not the mover-specific dock query.
pub(crate) fn building_has_clear_foundation_exit(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    building_id: u64,
    rules: &RuleSet,
) -> bool {
    use crate::rules::locomotor_type::{MovementZone, SpeedType};
    use crate::sim::cell_rect::{
        CellPassabilityArgs, CellPassabilityMap, check_cell_passability, native_cell_ref,
    };
    use crate::sim::movement::locomotor::MovementLayer;
    use crate::util::lepton::lepton_to_cell_packed;

    let Some(building) = entities.get(building_id) else {
        return false;
    };
    let Some(object) = entity_object_type(interner, building, rules) else {
        return false;
    };
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    // Virtual+1B8 samples Location, not the building's approach coordinate.
    let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&building.position);
    let origin = (lepton_to_cell_packed(x), lepton_to_cell_packed(y));
    let cells = NativeCellQuery::canonical(terrain);
    let map = CellPassabilityMap {
        native_cells: Some(&cells),
        ..cell_passability_map(raw_occupation, zone_grid, resolved_terrain, overlays)
    };
    foundation_exit_list(&object.foundation).any(|(dx, dy)| {
        let at = (
            origin.0.wrapping_add(dx as i16),
            origin.1.wrapping_add(dy as i16),
        );
        if !map_cell_in_bounds(playfield_bounds, playfield_size_height, at) {
            return false;
        }
        let cell = cells.lookup(at);
        let at_cell = cells.coord(cell);
        if cell_objects(
            occupancy,
            terrain_objects,
            (at_cell.0 as u16, at_cell.1 as u16),
            MovementLayer::Ground,
        )
        .next()
        .is_some()
        {
            return false;
        }
        //459D4D repeats the lookup before the passability receiver.
        check_cell_passability(
            &native_cell_ref(&cells, cells.lookup(at)),
            CellPassabilityArgs {
                speed_type: SpeedType::Foot,
                ignore_infantry: false,
                ignore_vehicles: false,
                zone: None,
                movement_zone: MovementZone::Normal,
                level: None,
                is_bridge: true,
            },
            &map,
        )
        .admits()
    })
}

///Read an actual retained pair, including sentinel/padding. Factory Unload
///reads element10 directly rather than walking the terminated exit list.
pub fn foundation_exit_pair(
    foundation: &crate::rules::foundation::Foundation,
    index: usize,
) -> Option<(i32, i32)> {
    if let Some(outline) = foundation.custom_outline() {
        return outline
            .get(index)
            .map(|&(x, y)| (i32::from(x), i32::from(y)));
    }
    FOUNDATION_EXIT_ROWS[usize::from(foundation.selector())]
        .get(index)
        .copied()
}

static FOUNDATION_EXIT_ROWS: [[(i32, i32); 30]; 22] = [
    [
        (0, 1),
        (-1, 1),
        (1, 1),
        (-1, 0),
        (1, 0),
        (0, -1),
        (-1, -1),
        (1, -1),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //0: 0x89d368
    [
        (0, 1),
        (1, 1),
        (-1, 1),
        (2, 1),
        (-1, 0),
        (2, 0),
        (0, -1),
        (1, -1),
        (-1, -1),
        (2, -1),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //1: 0x89d3e0
    [
        (0, 2),
        (1, 2),
        (-1, 2),
        (-1, 1),
        (1, 1),
        (-1, 0),
        (1, 0),
        (0, -1),
        (-1, -1),
        (1, -1),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //2: 0x89d458
    [
        (0, 2),
        (1, 2),
        (-1, 2),
        (2, 2),
        (-1, 1),
        (2, 1),
        (-1, 0),
        (2, 0),
        (0, -1),
        (1, -1),
        (-1, -1),
        (2, -1),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //3: 0x89d4d0
    [
        (0, 3),
        (1, 3),
        (-1, 3),
        (2, 3),
        (-1, 2),
        (2, 2),
        (-1, 1),
        (2, 1),
        (-1, 0),
        (2, 0),
        (0, -1),
        (1, -1),
        (-1, -1),
        (2, -1),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //4: 0x89d548
    [
        (0, 2),
        (1, 2),
        (2, 2),
        (-1, 2),
        (3, 2),
        (-1, 1),
        (3, 1),
        (-1, 0),
        (3, 0),
        (0, -1),
        (1, -1),
        (2, -1),
        (-1, -1),
        (3, -1),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //5: 0x89d5c0
    [
        (0, 3),
        (1, 3),
        (2, 3),
        (-1, 3),
        (3, 3),
        (-1, 2),
        (3, 2),
        (-1, 1),
        (3, 1),
        (-1, 0),
        (3, 0),
        (0, -1),
        (1, -1),
        (2, -1),
        (-1, -1),
        (3, -1),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //6: 0x89d638
    [
        (-1, -1),
        (0, -1),
        (1, -1),
        (2, -1),
        (3, -1),
        (-1, 0),
        (3, 0),
        (-1, 1),
        (3, 1),
        (-1, 2),
        (3, 2),
        (-1, 3),
        (3, 3),
        (-1, 4),
        (3, 4),
        (-1, 5),
        (0, 5),
        (1, 5),
        (2, 5),
        (3, 5),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //7: 0x89d6b0
    [
        (0, 2),
        (1, 2),
        (2, 2),
        (3, 2),
        (-1, 2),
        (4, 2),
        (-1, 1),
        (4, 1),
        (-1, 0),
        (4, 0),
        (0, -1),
        (1, -1),
        (2, -1),
        (3, -1),
        (-1, -1),
        (4, -1),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //8: 0x89d728
    [
        (0, 0),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //9: 0x89d7a0
    [
        (-1, -1),
        (0, -1),
        (1, -1),
        (-1, 0),
        (1, 0),
        (-1, 1),
        (1, 1),
        (-1, 2),
        (1, 2),
        (-1, 3),
        (0, 3),
        (1, 3),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //10: 0x89d818
    [
        (-1, -1),
        (0, -1),
        (1, -1),
        (2, -1),
        (3, -1),
        (-1, 0),
        (3, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
        (2, 1),
        (3, 1),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //11: 0x89d890
    [
        (0, 3),
        (1, 3),
        (2, 3),
        (-1, 3),
        (3, 3),
        (-1, 2),
        (3, 2),
        (-1, 1),
        (3, 1),
        (-1, 0),
        (3, 0),
        (0, -1),
        (1, -1),
        (2, -1),
        (-1, -1),
        (3, -1),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //12: 0x89d908
    [
        (-1, -1),
        (0, -1),
        (1, -1),
        (-1, 0),
        (1, 0),
        (-1, 1),
        (1, 1),
        (-1, 2),
        (1, 2),
        (-1, 3),
        (1, 3),
        (-1, 4),
        (0, 4),
        (1, 4),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //13: 0x89d980
    [
        (-1, -1),
        (0, -1),
        (1, -1),
        (-1, 0),
        (1, 0),
        (-1, 1),
        (1, 1),
        (-1, 2),
        (1, 2),
        (-1, 3),
        (1, 3),
        (-1, 4),
        (1, 4),
        (-1, 5),
        (0, 5),
        (1, 5),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //14: 0x89d9f8
    [
        (-1, -1),
        (0, -1),
        (1, -1),
        (2, -1),
        (-1, 0),
        (2, 0),
        (-1, 1),
        (2, 1),
        (-1, 2),
        (2, 2),
        (-1, 3),
        (2, 3),
        (-1, 5),
        (2, 5),
        (-1, 6),
        (0, 6),
        (1, 6),
        (2, 6),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //15: 0x89da70
    [
        (-1, -1),
        (0, -1),
        (1, -1),
        (2, -1),
        (-1, 0),
        (2, 0),
        (-1, 1),
        (2, 1),
        (-1, 2),
        (2, 2),
        (-1, 3),
        (2, 3),
        (-1, 5),
        (0, 5),
        (1, 5),
        (2, 5),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //16: 0x89dae8
    [
        (-1, -1),
        (0, -1),
        (1, -1),
        (2, -1),
        (3, -1),
        (4, -1),
        (5, -1),
        (-1, 0),
        (5, 0),
        (-1, 1),
        (5, 1),
        (-1, 2),
        (5, 2),
        (-1, 3),
        (0, 3),
        (1, 3),
        (2, 3),
        (3, 3),
        (4, 3),
        (5, 3),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //17: 0x89db60
    [
        (-1, -1),
        (0, -1),
        (1, -1),
        (2, -1),
        (3, -1),
        (4, -1),
        (-1, 4),
        (0, 4),
        (1, 4),
        (2, 4),
        (3, 4),
        (4, 4),
        (-1, 0),
        (-1, 1),
        (-1, 2),
        (-1, 3),
        (-1, 4),
        (4, 0),
        (4, 1),
        (4, 2),
        (4, 3),
        (4, 4),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //18: 0x89dbd8
    [
        (0, 4),
        (1, 4),
        (2, 4),
        (-1, 4),
        (3, 4),
        (-1, 2),
        (3, 2),
        (-1, 1),
        (3, 1),
        (-1, 0),
        (3, 0),
        (0, -1),
        (1, -1),
        (2, -1),
        (-1, -1),
        (3, -1),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //19: 0x89dc50
    [
        (2, -1),
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //20: 0x89dcc8
    [
        (32767, 32767),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
        (0, 0),
    ], //21: 0x89dd40
];

/// `BuildingClass::GetDockCellForObject @ 0x0044EFB0`: preferred flag cells,
/// naval dock cells, offered cell, then the saved foundation row or Hospital
/// scan. The actual producer and mover supply class facts; exact-zero class
/// CanEnter and native map bounds admit a result, including an owned footprint.
/// Native execution: basic-factory-exit-geometry-research, manifest
/// eb5727a3be64ab2a0b002e2516180432c1ef783b6fc1061a7c0101d3e81fe59f.
/// Parsed types have a saved row; native pre-ReadINI null-table objects have
/// no registered counterpart here. Hospital uses the original generic scan.
pub(crate) fn building_dock_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    producer_id: u64,
    mover_id: u64,
    offered: (i16, i16),
    rules: &RuleSet,
) -> Option<(u16, u16)> {
    use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};
    let (producer, producer_status) = entities.get_with_status(producer_id)?;
    let object = entity_object_type(interner, producer, rules)?;
    let location = crate::sim::movement::ground_pose::object_location(
        producer,
        producer_status.on_bridge(),
        terrain,
    );
    let nw = (
        crate::util::lepton::lepton_to_cell_packed(location.x),
        crate::util::lepton::lepton_to_cell_packed(location.y),
    );
    let relative = |dx: i16, dy: i16| (nw.0.wrapping_add(dx), nw.1.wrapping_add(dy));
    let admits = |cell, mode| {
        map_cell_in_bounds(playfield_bounds, playfield_size_height, cell)
            && crate::sim::world::entry_reads(
                playfield_bounds,
                object_placement_scope_depth,
                occupancy,
                raw_occupation,
                entities,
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
                rules,
            )
            .mover_can_enter(mover_id, cell, InfantryEntryArgs::REPAIR, mode)
            .is_ok_and(|code| code == 0)
    };
    let published = |cell: (i16, i16)| (cell.0 as u16, cell.1 as u16);

    //44EFD8/44F051/44F0CA: flags alone choose the preferred cell; there is
    //no Infantry RTTI condition. A refused preferred cell tries the next flag.
    // Phobos `BuildingClass_FindExitCell_BarracksExitCell` hooks 44EFD8: with
    // `BarracksExitCell` set it tries only GetMapCoords + (short)offset and,
    // on refusal, jumps to 44F13B rather than trying the stock flag cells.
    if rules.phobos()
        && let Some([offset_x, offset_y]) = object.phobos_barracks_exit_cell
    {
        let cell = relative(offset_x as i16, offset_y as i16);
        if admits(cell, EntryQueryMode::CheckLocomotor) {
            return Some(published(cell));
        }
    } else {
        for (flag, dx, dy) in [
            (object.gdi_barracks(), 1, 2),
            (object.nod_barracks(), 2, 2),
            (object.yuri_barracks(), 2, 1),
        ] {
            let cell = relative(dx, dy);
            if flag && admits(cell, EntryQueryMode::CheckLocomotor) {
                return Some(published(cell));
            }
        }
    }
    //44F141..44F29F calls the existing Building447B20 coordinate owner.
    if object.naval
        && object.weapons_factory
        && let Some((x, y)) = crate::sim::movement::building_dock_cell(
            entities,
            producer_id,
            Some(mover_id),
            terrain,
            rules,
            interner,
        )
    {
        let (x, y) = (x as i16, y as i16);
        for cell in [
            (x.wrapping_add(1), y.wrapping_add(1)),
            (x.wrapping_add(1), y),
            (x, y.wrapping_add(1)),
        ] {
            if admits(cell, EntryQueryMode::SkipLocomotor) {
                return Some(published(cell));
            }
        }
    }
    if offered != (0, 0) && admits(offered, EntryQueryMode::SkipLocomotor) {
        return Some(published(offered));
    }
    if !object.hospital {
        return foundation_exit_list(&object.foundation)
            .map(|(x, y)| relative(x as i16, y as i16))
            .find(|&cell| admits(cell, EntryQueryMode::SkipLocomotor))
            .map(published);
    }
    //44F3B7..44F599: south/north pairs left-to-right, then east/west
    //pairs top-to-bottom, including the corners. Both use fifthmode1.
    let (width, height) = object.foundation.dimensions();
    let (width, height) = (width as i16, height as i16);
    for x in -1..=width {
        for cell in [relative(x, height), relative(x, -1)] {
            if admits(cell, EntryQueryMode::CheckLocomotor) {
                return Some(published(cell));
            }
        }
    }
    for y in -1..=height {
        for cell in [relative(width, y), relative(-1, y)] {
            if admits(cell, EntryQueryMode::CheckLocomotor) {
                return Some(published(cell));
            }
        }
    }
    None
}

/// The cell of the depot's ArchiveTarget, its rally point (read at
/// `0x0044C40D`: the target's vt+0x48 coordinate, `>> 8` toward zero). A
/// rally click archives a cell ([`GameEntity::rally_cell`]).
///
/// [`GameEntity::rally_cell`]: crate::sim::game_entity::GameEntity::rally_cell
fn depot_rally_cell(
    entities: &EntityStore,
    depot: &crate::sim::game_entity::GameEntity,
) -> Option<(u16, u16)> {
    match depot.archive_target()? {
        TargetKind::Cell(x, y) => Some((x, y)),
        TargetKind::Entity(id) => {
            let [x, y] = crate::sim::movement::ground_pose::object_center_xy(entities.get(id)?);
            Some((u16::try_from(x / 256).ok()?, u16::try_from(y / 256).ok()?))
        }
    }
}

/// BREAK the unit↔depot link over the bus (both slots cleared). No-op when the
/// unit holds no contact with the depot. This is the refusal BREAK of
/// `FootClass::TryEnterTransport` (`0x0070D7E0`, `0x0070D85E..0x0070D889`).
fn break_depot_contact(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    binary_frame: u32,
    unit_id: u64,
    depot_id: u64,
    rules: &RuleSet,
) {
    let linked = substrate
        .entities
        .get(unit_id)
        .is_some_and(|unit| unit.seldom.radio_contacts.contains(depot_id));
    if linked {
        let _ = crate::sim::radio::transmit_object_message(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            &mut *lifecycle_test_events,
            unit_id,
            depot_id,
            RadioMessage::Break,
            RadioPayload::default(),
            rules,
        );
    }
}

/// A fixture's pending entry.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn set_pending_entry(entities: &mut EntityStore, id: u64, depot: Option<u64>) {
    if let Some(unit) = entities.get_mut(id) {
        unit.set_pending_entry(depot);
    }
}

/// `FootClass::TryEnterTransport @ 0x0070D7E0` (the name is a lead; it serves
/// every `Unit+0x500` pending entry), called from
/// `FootClass::AI` (0x004DAEDC) whenever vt+0x1D8 (the warp-in) is clear:
/// - the depot no longer alive (`+0x90`, 0x0070D7F2) drops the entry;
/// - HELLO (0x0070D815): NEGATORY while the depot's slot is held, and the
///   entry waits for the next frame (the Aircraft/Helipad re-probe arm
///   0x0070D894..D8CD is not a depot's);
/// - CAN_LOAD (0x0F, 0x0070D825): ROGER ⇒ `Queue_Mission(Enter, 1)`,
///   `Set_Destination(depot, 1)` and the entry cleared (0x0070D836..D84F):
///   the linked unit drives onto the pad; any other answer ⇒
///   `Queue_Mission(NONE)`, `Set_Destination(NULL, 1)`, the entry cleared and
///   BREAK to the depot (0x0070D85E..D889).
///
/// So whichever pending unit's `FootClass::AI` runs first after the slot
/// frees takes it, in live-object order.
pub(crate) fn try_pending_entry(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut crate::sim::rng::SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    id: u64,
) {
    let Some(depot) = substrate
        .entities
        .get(id)
        .and_then(|unit| unit.pending_entry())
    else {
        return;
    };
    if !substrate.entities.is_object_alive(depot) {
        if let Some(unit) = substrate.entities.get_mut(id) {
            unit.clear_pending_entry();
        }
        return;
    }
    //70D846 passes the actual Techno target, a depot or a mobile Unit,
    //tagged as the MEGAMISSION arm tags an Enter destination.
    let destination = crate::sim::components::NavTargetRef::object(depot);
    if crate::sim::radio::transmit_object_message(
        &mut *substrate,
        &*interner,
        alliances,
        houses,
        ares_tunnels,
        terrain_objects,
        map.resolved_terrain.as_ref(),
        session.binary_frame(),
        &mut *lifecycle_test_events,
        id,
        depot,
        RadioMessage::Hello,
        RadioPayload::default(),
        rules,
    ) != RadioResponse::Roger
    {
        return;
    }
    let reply = crate::sim::radio::transmit_object_message(
        &mut *substrate,
        &*interner,
        alliances,
        houses,
        ares_tunnels,
        terrain_objects,
        map.resolved_terrain.as_ref(),
        session.binary_frame(),
        &mut *lifecycle_test_events,
        id,
        depot,
        RadioMessage::CanEnter,
        RadioPayload::default(),
        rules,
    );
    if reply == RadioResponse::Roger {
        // Foot70D83C calls Queue(Enter,1) before its class setter. Queued
        // Enter bypasses motion in Unit Ready, but its contact still needs
        // the live type/world inputs (Unit Ready744270).
        let _ = mission_queue_exact(
            &substrate.occupancy,
            &mut substrate.entities,
            &mut substrate.miners,
            &*interner,
            houses,
            map.resolved_terrain.as_ref(),
            session.binary_frame(),
            id,
            MissionId::from_known(MissionType::Enter),
            1,
            session.binary_frame(),
            &LiveReadyInputProvider { rules },
        );
        // vt+0x480 of whichever Foot waits: an aircraft's pending entry is
        // its own (`AircraftClass::Assign_Destination` sets it).
        let _ = crate::sim::mission::authority::leave_destination_represented(
            &substrate.entities,
            &mut substrate.call_follow_ups,
            &substrate.voxel_anims,
            &*interner,
            terrain_objects,
            session,
            alliances,
            houses,
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            id,
            Some(destination),
            rules,
            false,
        );
        if let Some(unit) = substrate.entities.get_mut(id) {
            unit.clear_pending_entry();
        }
    } else {
        let _ = mission_queue_exact(
            &substrate.occupancy,
            &mut substrate.entities,
            &mut substrate.miners,
            &*interner,
            houses,
            map.resolved_terrain.as_ref(),
            session.binary_frame(),
            id,
            MissionId::NONE,
            0,
            session.binary_frame(),
            &LiveReadyInputProvider { rules },
        );
        assign_null_destination(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope.depth(),
            &mut *substrate,
            &mut *interner,
            terrain_objects,
            session,
            debug_tools,
            &mut *rng,
            fog,
            alliances,
            &mut *lifecycle_test_events,
            &mut *sounds,
            teams,
            houses,
            map.zone_grid.as_ref(),
            &map.path_grid,
            &map.resolved_terrain,
            &map.shared_cell_dummy,
            map.overlay_grid.as_ref(),
            ares_firestorm,
            ares_tunnels,
            triggers,
            id,
            rules,
        );
        // Sim-scale deviation (notes wait for the world caller): the null
        // setter's stop and tail apply after the entry clear and the BREAK to
        // the depot, where gamemd makes them first (0x0070D85E..0x0070D889).
        if let Some(unit) = substrate.entities.get_mut(id) {
            unit.clear_pending_entry();
        }
        break_depot_contact(
            &mut *substrate,
            &*interner,
            terrain_objects,
            alliances,
            &mut *lifecycle_test_events,
            houses,
            map.resolved_terrain.as_ref(),
            ares_tunnels,
            session.binary_frame(),
            id,
            depot,
            rules,
        );
    }
}

/// Whether the unit's Enter dispatch is the depot's: its first contact is a
/// depot, or it holds a pending entry with no contact. `Mission_Enter` probes
/// `Contacts[0]` first (0x004D9294), so a harvester that keeps a pending
/// depot while it docks at its refinery enters the refinery.
pub(crate) fn depot_owns_enter(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) -> bool {
    let Some(unit) = entities.get(id) else {
        return false;
    };
    if let Some(contact) = unit.seldom.radio_contacts.slot(0) {
        return {
            entities
                .get(contact)
                .and_then(|building| interner.object_type(building.type_ref(), rules))
        }
        .is_some_and(|object| object.unit_repair);
    }
    unit.pending_entry().is_some()
}

/// `FootClass::TryEnterTransport` parking tail (`0x0070D8F0`), used by the
/// shared Enter mission when it has neither a contact nor an archive, and by
/// the aircraft's (`0x00419D86`, `0x00419E1B`). The Foot's native
/// pending-entry pointer owns the pending depot; a valid nearby cell becomes
/// the destination through the class setter (vt+0x480) and Move is queued,
/// keeping that entry; both are left for the world caller, in that order,
/// which applies them before it commences.
pub(crate) fn park_pending_entry(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    id: u64,
) -> bool {
    let Some(depot) = entities.get(id).and_then(|unit| unit.pending_entry()) else {
        return false;
    };
    if !entities.is_object_alive(depot) {
        if let Some(unit) = entities.get_mut(id) {
            unit.clear_pending_entry();
        }
        return false;
    }
    let Some((x, y)) = techno_nearby_location(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        &*entities,
        interner,
        terrain_objects,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        session.binary_frame(),
        id,
        Some(depot),
        rules,
    )
    .and_then(|(x, y)| Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?))) else {
        return false;
    };
    let cell = crate::sim::components::NavTargetRef::cell(x, y);
    let _ = crate::sim::mission::authority::leave_destination_represented(
        &*entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        Some(cell),
        rules,
        false,
    );
    call_follow_ups.push(crate::sim::world::CallFollowUp::QueueMission {
        id,
        mission: MissionType::Move,
        commence: false,
    });
    true
}

/// Building vt+4D8, original447E00: distance from the contact GetCoords(+48)
/// to GetDockCoord(+A8). The shared coordinate and native-distance owners
/// retain retail pad offsets and rounding; Guard uses the separate raw center.
fn distance_to_pad(
    entities: &EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    depot: u64,
    unit: u64,
) -> Option<i32> {
    use crate::sim::movement::ground_pose;
    entities.get(depot)?;
    let (contact, contact_status) = entities.get_with_status(unit)?;
    let terrain = resolved_terrain;
    let coord = ground_pose::object_get_coords(contact, contact_status.on_bridge(), terrain);
    let pad = crate::sim::movement::building_dock_coordinate(
        entities,
        depot,
        Some(unit),
        terrain,
        rules,
        interner,
    )?;
    Some(crate::util::native_x87::distance_3d_leptons(
        [pad.x, pad.z, pad.y],
        [coord.x, coord.z, coord.y],
    ))
}

pub(crate) fn waiting_for_repair(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    unit: u64,
) -> bool {
    let Some((actor, hot)) = entities.get_with_hot(unit) else {
        return false;
    };
    let sleep = MissionId::from_known(MissionType::Sleep);
    (hot.mission().queued() == sleep || hot.mission().current() == sleep)
        && actor
            .seldom
            .radio_contacts
            .slot(0)
            .and_then(|id| entities.get(id))
            .is_some_and(|bay| {
                bay.seldom.radio_contacts.contains(unit)
                    && interner
                        .object_type(bay.type_ref(), rules)
                        .is_some_and(|t| t.unit_repair)
            })
}

fn within_repair_radius(distance: i32, hover_or_ship: bool) -> bool {
    distance < if hover_or_ship { 200 } else { 100 }
}

/// Whether a contact is close enough to the assigned pad for service.
/// The commander uses this same check before clearing an idle radio link.
pub fn on_repair_pad(
    entities: &EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    depot: u64,
    unit: u64,
) -> bool {
    // `0x0044C75E..0x0044C78F`: the 200-lepton radius is for the Hover
    // (CLSID literal at 0x7E9A40) and Ship (0x7E9AB0) locomotors.
    let hover_or_ship = entities
        .get(unit)
        .and_then(|e| e.locomotor.as_ref())
        .is_some_and(|l| {
            matches!(
                l.active_kind(),
                crate::rules::locomotor_type::LocomotorKind::Hover
                    | crate::rules::locomotor_type::LocomotorKind::Ship
            )
        });
    distance_to_pad(entities, interner, resolved_terrain, rules, depot, unit)
        .is_some_and(|d| within_repair_radius(d, hover_or_ship))
}

///44BC01/44BDCA/44BFEF: restore SpecialAnimThree and ActiveAnim through the
/// existing slot owner. These calls may construct animations and draw RNG.
fn idle_service_art(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    depot: u64,
    clear_first: bool,
) {
    let damaged = substrate
        .entities
        .get_with_core(depot)
        .and_then(|(e, core)| {
            interner.object_type(e.type_ref(), rules).map(|o| {
                core.health()
                    .compare_ratio(o.strength, rules.general.condition_yellow)
            })
        })
        != Some(crate::util::native_x87::MaskedX87Ordering::Greater);
    if clear_first {
        clear_building_anim_slot(
            &mut *substrate,
            &mut *terrain_objects,
            &mut *fog,
            &mut *sounds,
            &mut *projectiles,
            &mut *expiry_listeners,
            &mut *alpha_shapes,
            depot,
            8,
        );
        clear_building_anim_slot(
            &mut *substrate,
            &mut *terrain_objects,
            &mut *fog,
            &mut *sounds,
            &mut *projectiles,
            &mut *expiry_listeners,
            &mut *alpha_shapes,
            depot,
            11,
        );
    }
    set_building_anim_slot(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        alpha_shapes,
        depot,
        12,
        damaged,
        false,
        0,
        rules,
    );
    set_building_anim_slot(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        alpha_shapes,
        depot,
        3,
        damaged,
        false,
        0,
        rules,
    );
    if !clear_first {
        clear_building_anim_slot(
            &mut *substrate,
            &mut *terrain_objects,
            &mut *fog,
            &mut *sounds,
            &mut *projectiles,
            &mut *expiry_listeners,
            &mut *alpha_shapes,
            depot,
            8,
        );
        clear_building_anim_slot(
            &mut *substrate,
            &mut *terrain_objects,
            &mut *fog,
            &mut *sounds,
            &mut *projectiles,
            &mut *expiry_listeners,
            &mut *alpha_shapes,
            depot,
            11,
        );
    }
}

///44C397/44BE97: release through the contact's class setter (vt+0x480) and
/// the Radio contact owners.
/// State1 clears ArchiveTarget unconditionally after a successful release;
/// state2 clears it only in the AI archive arm. An unavailable exit holds the
/// contact for a later dispatch. Foundation waiting #937 remains separate.
fn release_contact(
    sim: &mut Simulation,
    rules: &RuleSet,
    depot: u64,
    unit: u64,
    state1: bool,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some(contact) = sim.substrate.entities.get(unit) else {
        return;
    };
    let archive = contact.archive_target();
    let ai_archive = archive.filter(|_| {
        sim.houses
            .get(&contact.owner())
            .is_some_and(|h| !h.is_controlled_by_human(sim.session.rule_policy()))
    });
    if state1
        && let Some(contact) = sim.substrate.entities.get_mut(unit)
        && let Some(locomotor) = contact.locomotor.as_mut()
    {
        locomotor.power_on();
    }
    let destination = if let Some(archive) = ai_archive {
        Some(archive.into())
    } else {
        let Some(building) = sim.substrate.entities.get(depot) else {
            return;
        };
        // Original runs the exit search before a rally overrides its answer.
        // One GetDockCell44EFB0 port supplies depot and factory callers.
        let exit = building_dock_cell(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.substrate.slave_managers,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.fog,
            &sim.house_alliances,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            depot,
            unit,
            (0, 0),
            rules,
        );
        depot_rally_cell(&sim.substrate.entities, building)
            .or(exit)
            .map(|(x, y)| crate::sim::components::NavTargetRef::cell(x, y))
    };
    let Some(destination) = destination else {
        return;
    };
    let _ = sim.mission_queue_exact(
        unit,
        MissionId::from_known(MissionType::Move),
        0,
        sim.session.binary_frame(),
        &LiveReadyInputProvider { rules },
    );
    let _ = sim.assign_destination_represented(unit, Some(destination), rules, frame_effects);
    if (state1 || ai_archive.is_some())
        && let Some(contact) = sim.substrate.entities.get_mut(unit)
    {
        contact.set_archive_target(None);
    }
    // State1's AI archive branch clears +500 before BREAK44C3D6;
    // the other release branches clear it after the radio return.
    if state1
        && ai_archive.is_some()
        && let Some(contact) = sim.substrate.entities.get_mut(unit)
    {
        contact.clear_pending_entry();
    }
    sim.transmit_object_message_to_contact(depot, RadioMessage::Break, rules);
    if !(state1 && ai_archive.is_some())
        && let Some(contact) = sim.substrate.entities.get_mut(unit)
    {
        contact.clear_pending_entry();
    }
}

/// Mission_Repair's return for a type with none of its ConstructionYard,
/// Hospital, Armory, UnitRepair and UnitReload families (`0x0044C971`), such
/// as a plain `Bunker=` type.
const PLAIN_REPAIR_DELAY_FRAMES: i32 = 0xF;

/// BuildingClass::MissionRepairAndProduce's ConstructionYard arm
/// (`0x0044B7BC..0x0044B86F`), entered through Receive_Radio's 0xB message
/// (`0x0043CC39`). Status 0 begins the Active body (Begin_Mode(2),
/// `0x0044B806`), starts slot 7, PreProduction, in its damaged variant at or
/// below ConditionYellow (`0x0044B80D..0x0044B854`) and moves to status 2.
/// Status 2 waits while the yard is in radio contact (`0x0065AE30`), then
/// queues Guard without commencing and clears slot 7
/// (`0x0044B7DE..0x0044B7F0`). Every visit returns 1.
fn construction_yard_repair(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    yard: u64,
) -> i32 {
    let now = session.binary_frame();
    let Some((building, hot)) = substrate.entities.get_with_hot(yard) else {
        return 1;
    };
    match hot.mission().handler_state() {
        0 => {
            let damaged = interner
                .object_type(building.type_ref(), rules)
                .is_some_and(|object| {
                    crate::sim::building_art::requested_damage_state(
                        hot.health(),
                        object.strength,
                        rules.general.condition_yellow,
                    )
                });
            substrate.entities.begin_building_body(
                yard,
                crate::sim::building_construction::BuildingBodyMode::Active,
                now as i32,
            );
            set_building_anim_slot(
                object_placement_scope_depth,
                substrate,
                interner,
                building_upgrade_art_names,
                terrain_objects,
                ore_growth_config,
                ore_growth_state,
                session,
                rng,
                native_unique_ids_slot,
                fog,
                lifecycle_test_events,
                sounds,
                projectiles,
                waves,
                expiry_listeners,
                resolved_terrain,
                shared_cell_dummy,
                overlay_grid,
                smudge_grid_slot,
                dirty_cells,
                power_states,
                alpha_shapes,
                yard,
                7,
                damaged,
                false,
                0,
                rules,
            );
            if let Some(mission) = substrate.entities.mission_mut(yard) {
                mission.set_handler_state(2);
            }
        }
        2 if building.seldom.radio_contacts.is_empty() => {
            let _ = mission_queue_exact(
                &substrate.occupancy,
                &mut substrate.entities,
                &mut substrate.miners,
                &*interner,
                houses,
                resolved_terrain.as_ref(),
                session.binary_frame(),
                yard,
                MissionId::from_known(MissionType::Guard),
                0,
                now,
                &LiveReadyInputProvider { rules },
            );
            clear_building_anim_slot(
                &mut *substrate,
                &mut *terrain_objects,
                &mut *fog,
                &mut *sounds,
                &mut *projectiles,
                &mut *expiry_listeners,
                &mut *alpha_shapes,
                yard,
                7,
            );
        }
        _ => {}
    }
    1
}

/// ILocomotion+60 as the depot asks it at `0x0044C1FD`, `0x0044C26A`,
/// `0x0044C350` and `0x0044C5E7`. Hover's `0x00516C70` stays true after
/// Power_Off until the unit has landed; the other locomotors answer with the
/// powered byte (`0x0055A930`).
fn contact_is_powered(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    unit: u64,
) -> Option<bool> {
    let (contact, status) = entities.get_with_status(unit)?;
    let cells = terrain.map(NativeCellQuery::canonical);
    crate::sim::movement::motion_query::is_powered(contact, status.on_bridge(), cells.as_ref())
}

/// BuildingClass::MissionRepairAndProduce44B780's UnitRepair arm. MissionCom
/// owns status/dispatch; BuildingMissionLeaf owns the independent+620 progress;
/// Techno RepairTick owns heal/payment. Original corpus: building_repair.depot_service.
/// No unit service phase, wallet mutation, grace timeout or late sweep remains.
/// Other families of this shared native handler keep their existing owners.
pub(crate) fn mission_repair(
    sim: &mut Simulation,
    rules: &RuleSet,
    depot: u64,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> Option<i32> {
    use crate::util::native_x87::{
        MaskedX87Chop53 as X87, MaskedX87Ordering as Ordering, NativeF64Bits,
    };
    let building = sim.substrate.entities.get(depot)?;
    let object = sim.object_type(building.type_ref(), rules)?;
    // Phobos 0x44BD38/0x44B8F1/0x44BAFA replace the stock Rules loads for
    // UnitRepair, Hospital and Armory. Keep the value before mutable visits
    // begin, because the type table lives behind the simulation borrow.
    let unit_repair_service_rate = if rules.phobos() {
        object
            .phobos_units_repair_rate
            .unwrap_or(rules.general.unit_repair_rate)
    } else {
        rules.general.unit_repair_rate
    };
    // 0x0044B791..0x0044B7A3: a Bunker= type steps its install first.
    if object.bunker {
        super::bunker_install::update_bunker(sim, rules, registry, depot, frame_effects);
    }
    // 0x0044B7A8: the ConstructionYard arm comes before every other family.
    if object.construction_yard {
        return Some(construction_yard_repair(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &mut sim.expiry_listeners,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            rules,
            depot,
        ));
    }
    let building = sim.substrate.entities.get(depot)?;
    if object.hospital {
        return Some(super::hospital::mission_repair(
            sim,
            rules,
            depot,
            registry,
            frame_effects,
        ));
    }
    // The Armory shares MissionRepairAndProduce's dispatch with Hospital and
    // the depots, but promotes its trainee instead of healing or refuelling.
    if object.armory() {
        let armory_repair_rate = if rules.phobos() {
            object
                .phobos_units_repair_rate
                .unwrap_or(rules.general.infantry_repair_rate)
        } else {
            rules.general.infantry_repair_rate
        };
        let delay = super::armory::mission_repair(
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            sim.session.binary_frame(),
            depot,
            armory_repair_rate,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
        return Some(delay);
    }
    if !object.unit_repair {
        // The ConstructionYard, Hospital and Armory arms come first.
        if object.unit_reload && !object.hospital && !object.armory() {
            return Some(super::airfield_reload::mission_reload(
                sim,
                rules,
                depot,
                frame_effects,
            ));
        }
        // 0x0044C836 -> 0x0044C970: a type in none of the five families.
        let plain = !(object.unit_reload || object.hospital || object.armory());
        // Phobos 0x44C976 replaces the plain 15 with the bunker's update delay
        // while its install state is past Idle and before Bunkered.
        let bunker_delay = if object.bunker && rules.phobos() {
            building
                .building
                .bunker_runtime
                .map(|runtime| runtime.state())
                .filter(|state| {
                    !matches!(
                        *state,
                        crate::sim::docking::bunker_install::BunkerState::Idle
                            | crate::sim::docking::bunker_install::BunkerState::Occupied
                    )
                })
                .map(|_| {
                    object
                        .bunker_state_update_delay
                        .unwrap_or(rules.general.bunker_state_update_delay)
                })
        } else {
            None
        };
        return plain.then_some(bunker_delay.unwrap_or(PLAIN_REPAIR_DELAY_FRAMES));
    }
    let naval_bay = object.naval;
    let depot_mission = sim.substrate.entities.mission(depot)?;
    let status = depot_mission.handler_state();
    let current = depot_mission
        .current()
        .known()
        .unwrap_or(MissionType::Repair);
    let rate = rules.mission_control.rate_frames(current);
    let contact = building.seldom.radio_contacts.slot(0);
    let now = sim.session.binary_frame();
    let Some(unit) = contact else {
        // State1's no-contact arm44C0BD retains the current idle animations
        // when neither service slot exists. Recreating them would reset their
        // stages and consume additional constructor RNG on every dispatch.
        if status != 1
            || building.building_art.anim_slots()[8].is_some()
            || building.building_art.anim_slots()[11].is_some()
        {
            idle_service_art(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.building_upgrade_art_names,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.expiry_listeners,
                &mut sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.smudge_grid,
                &mut sim.dirty_cells,
                &sim.power_states,
                &mut sim.alpha_shapes,
                rules,
                depot,
                status != 1,
            );
        }
        let (building, mission) = sim.substrate.entities.get_mut_with_mission(depot)?;
        if status == 2 {
            mission.set_handler_state(1);
        }
        // `0x0044C17D`: state1 waits for SpecialAnimThree (slot 12, +0x58C),
        // the one-shot anim raising the arm, to end before asking for Guard.
        if status == 0 || (status == 1 && building.building_art.anim_slots()[12].is_none()) {
            // State0 Queue44C6EA preserves +6DD; only state1's no-contact
            // arm44C18E sets ready before asking Queue to commence Guard.
            if status == 1 {
                building.mission_leaf.set_building_ready_latch(1);
            }
            let _ = mission_queue_exact(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.miners,
                &sim.interner,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                depot,
                MissionId::from_known(MissionType::Guard),
                1,
                now,
                &LiveReadyInputProvider { rules },
            );
        }
        return Some(1);
    };
    // A new contact can inherit the previous unit's active service phase.
    // Keep its approach order, but require admission before any paid work.
    if rules.general.fix_original_bugs
        && matches!(status, 1 | 2)
        && !on_repair_pad(
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            rules,
            depot,
            unit,
        )
    {
        sim.substrate
            .entities
            .mission_mut(depot)?
            .set_handler_state(0);
        return Some(1);
    }
    if status == 0 {
        sim.substrate
            .entities
            .get_mut(depot)?
            .mission_leaf
            .set_building_ready_latch(0);
        if radio::transmit_to_contact(sim, depot, RadioMessage::NeedToMove, rules, frame_effects)
            == RadioResponse::Roger
            && on_repair_pad(
                &sim.substrate.entities,
                &sim.interner,
                sim.map.resolved_terrain.as_ref(),
                rules,
                depot,
                unit,
            )
        {
            sim.substrate
                .entities
                .mission_mut(depot)?
                .set_handler_state(1);
            return Some(3);
        }
        // A ship sent to a waiting cell while the pad was occupied can
        // keep its link after stopping one cell short. Retry the actual pad.
        if rules.general.fix_original_bugs
            && naval_bay
            && let Some((ship, hot)) = sim.substrate.entities.get_with_hot(unit)
            && ship.category().is_unit()
            && hot.mission().effective().known() == Some(MissionType::Enter)
            && (hot.mission().queued() == MissionId::NONE
                || matches!(
                    hot.mission().queued().known(),
                    Some(MissionType::Enter | MissionType::Guard | MissionType::AreaGuard)
                ))
            && ship.navigation.nav_com().is_none()
            && ship.seldom.radio_contacts.slot(0) == Some(depot)
            && distance_to_pad(
                &sim.substrate.entities,
                &sim.interner,
                sim.map.resolved_terrain.as_ref(),
                rules,
                depot,
                unit,
            )
            .is_some_and(|distance| (200..=768).contains(&distance))
            && let Some((x, y)) = crate::sim::movement::building_dock_cell(
                &sim.substrate.entities,
                depot,
                Some(unit),
                sim.map.resolved_terrain.as_ref(),
                rules,
                &sim.interner,
            )
        {
            let _ = sim.assign_destination_represented(
                unit,
                Some(crate::sim::components::NavTargetRef::cell(x, y)),
                rules,
                frame_effects,
            );
        }
        // Original44C7E5..44C808: active YR House53A130 returns false,
        // then ILoco+58 restores power while admission is still pending.
        if let Some(l) = sim
            .substrate
            .entities
            .get_mut(unit)
            .and_then(|e| e.locomotor.as_mut())
        {
            l.power_on();
        }
        return Some(rate);
    }
    if status == 1 {
        // The ProductionAnim must finish before the first paid step.
        if sim.substrate.entities.get(depot)?.building_art.anim_slots()[8].is_some() {
            return Some(1);
        }
        if distance_to_pad(
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            rules,
            depot,
            unit,
        )
        .is_some_and(|d| d < 200)
        {
            if contact_is_powered(
                &sim.substrate.entities,
                sim.map.resolved_terrain.as_ref(),
                unit,
            ) == Some(true)
            {
                let contact = sim.substrate.entities.get(unit)?;
                // `0x0044C243`: ILoco+0x5C, Hover's override included.
                if crate::sim::movement::motion_query::is_moving(contact) == Some(false) {
                    locomotor_power_off(
                        sim.playfield_bounds(),
                        sim.playfield_size_height(),
                        sim.object_placement_scope_depth(),
                        &mut sim.substrate,
                        &sim.interner,
                        &sim.terrain_objects,
                        &sim.session,
                        &mut sim.scenario_rng,
                        &mut sim.lifecycle_test_events,
                        &*sim.team_script_vm,
                        &sim.houses,
                        sim.map.zone_grid.as_ref(),
                        sim.map.path_grid.as_deref(),
                        &sim.map.resolved_terrain,
                        sim.map.overlay_grid.as_ref(),
                        unit,
                        rules,
                    );
                    sim.apply_call_follow_ups(rules, frame_effects);
                }
                return Some(1);
            }
            if let Some(contact) = sim.substrate.entities.get_mut(unit)
                && contact.navigation.nav_com().is_some()
            {
                contact.navigation.stop_moving();
            }
        }
        let need_to_move =
            radio::transmit_to_contact(sim, depot, RadioMessage::NeedToMove, rules, frame_effects);
        if need_to_move != RadioResponse::Roger {
            // Original44C5AB..44C61B takes the same constant-false House
            // gate, queries ILoco+60 and powers on an unpowered contact.
            if contact_is_powered(
                &sim.substrate.entities,
                sim.map.resolved_terrain.as_ref(),
                unit,
            ) == Some(false)
                && let Some(l) = sim
                    .substrate
                    .entities
                    .get_mut(unit)
                    .and_then(|e| e.locomotor.as_mut())
            {
                l.power_on();
            }
            return Some(rate);
        }
        let (contact, contact_core) = sim.substrate.entities.get_with_core(unit)?;
        let typ = sim.object_type(contact.type_ref(), rules)?;
        let damaged = !contact_core.health().is_full(typ.strength);
        let manual_reload = typ.manual_reload;
        let reply =
            radio::transmit_to_contact(sim, depot, RadioMessage::RepairTick, rules, frame_effects);
        if (damaged || manual_reload)
            && matches!(reply, RadioResponse::Roger | RadioResponse::RepairComplete)
        {
            // Native branches `0x0044C2FE -> 0x0044C308 -> 0x0044C30A/312`
            // reach the sale block only for a damaged or ManualReload contact
            // with Roger/RepairComplete. The depot performs that dispatch
            // gate; the shared sale owner checks the Techno latch and current
            // AI owner. On_Sold runs Stun, Limbo and UnInit, so return before
            // reading this contact again in the current mission visit.
            if crate::sim::production::sells_useless_repair_contact(
                &sim.substrate.entities,
                &sim.session,
                &sim.houses,
                unit,
            ) && crate::sim::production::foot_on_sold(
                sim,
                rules,
                unit,
                crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
            ) {
                // `0x0044C4E1..C4EE`: reset the depot's handler cursor and
                // mark its BuildingReady latch after On_Sold has removed the
                // admitted contact, before returning through the common tail.
                let (building, mission) = sim.substrate.entities.get_mut_with_mission(depot)?;
                mission.set_handler_state(0);
                building.mission_leaf.set_building_ready_latch(1);
                return Some(rate);
            }
            // Local+41A is resolved by the app, as for ToggleRepair4470B7.
            // Original44C507 announces before the service animation writes.
            // This arm names the depot that started the service; the unit
            // being serviced is not a fact at this emit site.
            let (owner, type_id) = sim
                .substrate
                .entities
                .get(depot)
                .map(|building| (building.owner(), building.type_ref()))?;
            sim.sound_events
                .emit(SimSoundEvent::Repairing { owner, type_id });
            sim.substrate
                .entities
                .mission_mut(depot)?
                .set_handler_state(2);
            let damaged = sim
                .substrate
                .entities
                .get_with_core(depot)
                .and_then(|(e, core)| {
                    sim.object_type(e.type_ref(), rules).map(|o| {
                        core.health()
                            .compare_ratio(o.strength, rules.general.condition_yellow)
                    })
                })
                != Some(Ordering::Greater);
            sim.set_building_anim_slot(depot, 10, damaged, false, 0, rules);
            sim.clear_building_anim_slot(depot, 3);
            sim.clear_building_anim_slot(depot, 18);
            let building = sim.substrate.entities.get_mut(depot)?;
            building.mission_leaf.set_building_ready_latch(0);
            building
                .mission_leaf
                .start_building_repair_progress(now as i32);
        } else {
            let (contact, contact_core) = sim.substrate.entities.get_with_core(unit)?;
            let typ = sim.object_type(contact.type_ref(), rules)?;
            if matches!(
                contact_core.health().compare_ratio(typ.strength, 1.0),
                Ordering::Equal | Ordering::Unordered
            ) && contact_is_powered(
                &sim.substrate.entities,
                sim.map.resolved_terrain.as_ref(),
                unit,
            ) == Some(false)
            {
                release_contact(sim, rules, depot, unit, true, frame_effects);
            }
        }
        return Some(rate);
    }
    if status == 2 {
        let progress = sim
            .substrate
            .entities
            .get_mut(depot)?
            .mission_leaf
            .advance_building_repair_progress(now as i32);
        let threshold = X87::mul(
            X87::load_f64(NativeF64Bits::from_bits(unit_repair_service_rate.to_bits())),
            X87::load_i32(900),
        );
        // FC0/C2/C3 test includes unordered, as the original FCOMPP.
        if matches!(
            X87::compare(threshold, X87::load_i32(progress)),
            Ordering::Greater
        ) {
            return Some(1);
        }
        if radio::transmit_to_contact(sim, depot, RadioMessage::NeedToMove, rules, frame_effects)
            != RadioResponse::Roger
        {
            return Some(1);
        }
        let building = sim.substrate.entities.get_mut(depot)?;
        building.mission_leaf.set_building_ready_latch(0);
        building.mission_leaf.reset_building_repair_progress();
        match radio::transmit_to_contact(sim, depot, RadioMessage::RepairTick, rules, frame_effects)
        {
            RadioResponse::Roger => {}
            RadioResponse::InsufficientFunds => {
                // Original44BFD9 only announces an exactly empty wallet;
                // a nonzero shortfall remains silent. Client filters +41A.
                let owner = sim.substrate.entities.get(depot)?.owner();
                if crate::sim::credit_income::available_money(&sim.houses, owner) == 0 {
                    sim.sound_events.emit(SimSoundEvent::HouseEva {
                        owner,
                        event: "EVA_InsufficientFunds",
                    });
                }
                idle_service_art(
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &sim.building_upgrade_art_names,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.fog,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &mut sim.expiry_listeners,
                    &mut sim.map.resolved_terrain,
                    &sim.map.shared_cell_dummy,
                    &mut sim.map.overlay_grid,
                    &mut sim.map.smudge_grid,
                    &mut sim.dirty_cells,
                    &sim.power_states,
                    &mut sim.alpha_shapes,
                    rules,
                    depot,
                    true,
                );
                sim.substrate
                    .entities
                    .mission_mut(depot)?
                    .set_handler_state(1);
            }
            _ => {
                // Original44BDB2 gates the completion voice on the existing
                // client's type8 radar admission; simulation publishes the
                // request and the app resolves local ownership and admission.
                let building = sim.substrate.entities.get(depot)?;
                sim.sound_events.emit(SimSoundEvent::UnitRepaired {
                    owner: building.owner(),
                    owner_admitted: false,
                    radar: crate::sim::radar::RadarEventRequest::new(
                        crate::sim::radar::RadarEventType::UnitRepaired,
                        building.position.rx(),
                        building.position.ry(),
                    ),
                });
                idle_service_art(
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &sim.building_upgrade_art_names,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.fog,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &mut sim.expiry_listeners,
                    &mut sim.map.resolved_terrain,
                    &sim.map.shared_cell_dummy,
                    &mut sim.map.overlay_grid,
                    &mut sim.map.smudge_grid,
                    &mut sim.dirty_cells,
                    &sim.power_states,
                    &mut sim.alpha_shapes,
                    rules,
                    depot,
                    true,
                );
                sim.substrate
                    .entities
                    .mission_mut(depot)?
                    .set_handler_state(1);
                release_contact(sim, rules, depot, unit, false, frame_effects);
            }
        }
        return Some(1);
    }
    Some(rate)
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "building_dock_frame_tests.rs"]
mod frame_tests;

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    use crate::map::entities::EntityCategory;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::combat::Health;
    use crate::sim::components::NavTargetRef;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::MovementLayer;
    use crate::sim::occupancy::CellListInsertion;

    #[test]
    fn p29_repair_radius_is_exclusive() {
        for (hover_or_ship, limit) in [(false, 100), (true, 200)] {
            assert!(within_repair_radius(limit - 1, hover_or_ship));
            assert!(!within_repair_radius(limit, hover_or_ship));
        }
    }

    /// Every initialized45C300 row comes from saved original execution,
    /// including omitted/repeated entries and the empty0x0 row.
    #[test]
    fn foundation_exit_lists_match_native_rows() {
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "src/sim/docking/fixtures/building_exit_tables_native.json",
        ))
        .unwrap();
        let rows = native["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 22);
        for (foundation, row) in crate::rules::foundation::FOUNDATION_TABLE.iter().zip(rows) {
            assert_eq!(
                row["foundation_id"].as_u64(),
                Some(u64::from(foundation.id))
            );
            let expected: Vec<(i32, i32)> = row["cells"]
                .as_array()
                .unwrap()
                .iter()
                .map(|cell| {
                    (
                        cell[0].as_i64().unwrap() as i32,
                        cell[1].as_i64().unwrap() as i32,
                    )
                })
                .collect();
            assert_eq!(
                foundation_exit_list(&foundation.name.into()).collect::<Vec<_>>(),
                expected,
                "{}",
                foundation.name
            );
        }
    }

    /// Foot4D900E replies10 while NavCom is nonnull, before any wallet/heal.
    #[test]
    fn moving_repair_request_stops_at_the_foot_navcom_interceptor() {
        let (mut sim, rules) = setup(1);
        let owner = sim.substrate.entities.get(1).unwrap().owner();
        assert!(sim.set_unit_destination(
            1,
            NavTargetRef::cell(15, 11),
            &rules,
            true,
            &mut crate::sim::world::FrameEffects::default()
        ));
        assert_eq!(repair_request(&mut sim, &rules, 1), RadioResponse::Negatory);
        assert_eq!(sim.substrate.entities.health(1).unwrap().current(), 100);
        assert_eq!(sim.houses[&owner].economy().credits(), 10_000);
        assert_eq!(sim.houses[&owner].economy().spent_credits(), 0);
    }

    // --- Admission / waiting / release through the production order path ---

    const DEPOT: u64 = 500;
    const DEPOT_RX: u16 = 10;
    const DEPOT_RY: u16 = 10;

    fn depot_rules() -> RuleSet {
        depot_rules_with_strength(300)
    }

    fn depot_rules_with_strength(strength: i32) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[General]\n\
             RepairPercent=15%\n\
             RepairStep=8\n\
             URepairRate=.016\n\
             [Enter]\n\
             Rate=.016\n\
             [InfantryTypes]\n\
             [VehicleTypes]\n\
             0=MTNK\n\
             1=HARV\n\
             2=DEST\n\
             3=ROBO\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             0=GADEPT\n\
             [MTNK]\n\
             Name=Grizzly\n\
             Cost=700\n\
             Strength={strength}\n\
             Speed=6\n\
             Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n\
             [HARV]\n\
             Name=War Miner\n\
             Cost=1400\n\
             Strength=600\n\
             Speed=4\n\
             Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n\
             Harvester=yes\n\
             [DEST]\n\
             Name=Destroyer\n\
             Strength=600\n\
             Speed=6\n\
             Locomotor={{2BEA74E1-7CCA-11d3-BE14-00104B62A16C}}\n\
             [ROBO]\n\
             Name=Robot Tank\n\
             Cost=700\n\
             Strength=300\n\
             Speed=6\n\
             Locomotor={{4A582742-9839-11d1-B709-00A024DDAFD1}}\n\
             [GADEPT]\n\
             Name=Depot\n\
             UnitRepair=yes\n\
             NumberImpassableRows=1\n\
             Strength=1000\n",
        ));
        RuleSet::from_ini_with_fixed_art_for_test(
            &ini,
            &IniFile::from_str("[GADEPT]\nFoundation=3x3\n"),
        )
        .expect("depot rules")
    }

    fn spawn_entity(
        next_stable_object_id: &mut StableIdCursor,
        occupancy: &mut OccupancyGrid,
        entities: &mut EntityStore,
        interner: &mut StringInterner,
        sid: u64,
        type_id: &str,
        category: EntityCategory,
        rx: u16,
        ry: u16,
        hp: i32,
    ) {
        let owner_id = interner.intern("Americans");
        let type_name = type_id;
        let type_id = interner.intern(type_id);
        let (mut ge, ge_hot) = GameEntity::new_at_frame_zero_for_test(
            sid,
            rx,
            ry,
            0,
            0,
            owner_id,
            Health::new(hp),
            type_id,
            category,
            0,
            5,
            category.is_unit(),
        );
        if category.is_unit() {
            // A live Drive mover: the depot's class setter and the Process
            // corridor need its locomotor.
            ge.locomotor = Some(
                crate::sim::movement::locomotor::LocomotorState::from_object_type(
                    depot_rules().object(type_name).expect("fixture unit type"),
                    0,
                ),
            );
            occupancy.add(
                rx,
                ry,
                sid,
                MovementLayer::Ground,
                None,
                CellListInsertion::PrependNonBuilding,
            );
        }
        entities.insert_with_hot_for_test(ge, ge_hot);
        entities
            .status_mut_for_test(sid)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        if next_stable_object_id.peek() <= sid {
            crate::sim::world::set_next_stable_object_id_for_test(next_stable_object_id, sid + 1);
        }
    }

    fn spawn_depot(
        next_stable_object_id: &mut StableIdCursor,
        occupancy: &mut OccupancyGrid,
        entities: &mut EntityStore,
        interner: &mut StringInterner,
    ) {
        spawn_entity(
            next_stable_object_id,
            occupancy,
            entities,
            interner,
            DEPOT,
            "GADEPT",
            EntityCategory::Structure,
            DEPOT_RX,
            DEPOT_RY,
            1000,
        );
        entities
            .get_mut(DEPOT)
            .unwrap()
            .seldom
            .type_facts
            .set_foundation_for_test("3x3".to_string().into());
        for y in DEPOT_RY..DEPOT_RY + 3 {
            for x in DEPOT_RX..DEPOT_RX + 3 {
                occupancy.add(
                    x,
                    y,
                    DEPOT,
                    MovementLayer::Ground,
                    None,
                    CellListInsertion::AppendBuilding,
                );
            }
        }
    }

    fn spawn_tank(
        next_stable_object_id: &mut StableIdCursor,
        occupancy: &mut OccupancyGrid,
        entities: &mut EntityStore,
        interner: &mut StringInterner,
        sid: u64,
        rx: u16,
        ry: u16,
    ) {
        spawn_entity(
            next_stable_object_id,
            occupancy,
            entities,
            interner,
            sid,
            "MTNK",
            EntityCategory::Unit,
            rx,
            ry,
            100,
        );
    }

    fn setup(tank_count: u64) -> (Simulation, RuleSet) {
        let rules = depot_rules();
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        {
            use crate::sim::house_state::HouseState;
            let owner_id = sim.interner.intern("Americans");
            let mut house = HouseState::new(owner_id, 0, None, false, 0, 10);
            house.economy_mut().set_credits_for_test(10_000);
            sim.houses.register(house);
        }
        spawn_depot(
            &mut sim.substrate.next_stable_object_id,
            &mut sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.interner,
        );
        for i in 0..tank_count {
            spawn_tank(
                &mut sim.substrate.next_stable_object_id,
                &mut sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.interner,
                1 + i,
                14 + i as u16,
                11,
            );
        }
        (sim, rules)
    }

    /// Original Unit737430 -> Foot4D8FB0 -> Techno6F4CD7 repair request:
    /// the paid mutation uses House4F9790, including its spending statistic.
    /// Native inputs/results are retained in building_repair.depot_service.
    #[test]
    fn repair_request_uses_the_shared_house_spending_owner() {
        let (mut sim, rules) = setup(1);
        let owner = sim.substrate.entities.get(1).unwrap().owner();
        sim.substrate
            .entities
            .estimated_health_mut_for_test(1)
            .unwrap()
            .reset(100);
        let rng = sim.scenario_rng.state();

        let response = radio::transmit(
            &mut sim,
            DEPOT,
            1,
            RadioMessage::RepairTick,
            RadioPayload::default(),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );

        assert_eq!(response, RadioResponse::Roger);
        assert_eq!(sim.substrate.entities.health(1).unwrap().current(), 108);
        let house = sim.houses.get(&owner).unwrap();
        assert_eq!(house.economy().credits(), 9_998);
        assert_eq!(house.economy().spent_credits(), 2);
        assert_eq!(sim.scenario_rng.state(), rng);
    }

    /// Unit+0x500 survives an admitted visit and only its native clear writers
    /// remove it; service timers belong to the admitted depot, not the pointer.
    #[test]
    fn pending_entry_and_admitted_service_have_independent_lifecycles() {
        let (mut sim, rules) = setup(1);
        let pending = DEPOT + 1;
        link_for_service(&mut sim.substrate.entities, 1);
        set_pending_entry(&mut sim.substrate.entities, 1, Some(pending));
        sim.substrate
            .mission_assign_exact(DEPOT, MissionId::from_known(MissionType::Repair), 0)
            .unwrap();
        let (building, mission) = sim.substrate.entities.get_mut_with_mission(DEPOT).unwrap();
        mission.set_handler_state(2);
        building.mission_leaf.start_building_repair_progress(0);
        assert_eq!(
            mission_repair(
                &mut sim,
                &rules,
                DEPOT,
                None,
                &mut crate::sim::world::FrameEffects::default()
            ),
            Some(1)
        );
        let before = *sim
            .substrate
            .entities
            .get(DEPOT)
            .unwrap()
            .mission_leaf
            .as_building()
            .unwrap()
            .repair_progress();

        set_pending_entry(&mut sim.substrate.entities, 1, Some(pending + 1));
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().pending_entry(),
            Some(pending + 1)
        );
        assert!(linked(&sim.substrate.entities, 1));
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .clear_pending_entry();
        assert_eq!(sim.substrate.entities.get(1).unwrap().pending_entry(), None);
        assert!(linked(&sim.substrate.entities, 1));
        assert_eq!(
            sim.substrate
                .entities
                .mission(DEPOT)
                .unwrap()
                .handler_state(),
            2
        );
        assert_eq!(
            *sim.substrate
                .entities
                .get(DEPOT)
                .unwrap()
                .mission_leaf
                .as_building()
                .unwrap()
                .repair_progress(),
            before
        );
    }

    fn repair_request(sim: &mut Simulation, rules: &RuleSet, unit: u64) -> RadioResponse {
        radio::transmit(
            sim,
            DEPOT,
            unit,
            RadioMessage::RepairTick,
            RadioPayload::default(),
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
    }

    fn link_for_service(entities: &mut EntityStore, unit: u64) {
        entities
            .get_mut(unit)
            .unwrap()
            .mark_live_contact_with(DEPOT);
        entities
            .get_mut(DEPOT)
            .unwrap()
            .mark_live_contact_with(unit);
    }

    fn linked(entities: &EntityStore, tank: u64) -> bool {
        entities
            .get(tank)
            .is_some_and(|e| e.seldom.radio_contacts.contains(DEPOT))
            && entities
                .get(DEPOT)
                .is_some_and(|d| d.seldom.radio_contacts.contains(tank))
    }

    /// `0x0044C1FD` asks ILocomotion+60, which Hover (`0x00516C70`) answers
    /// true above the ground whatever its powered byte says.
    #[test]
    fn service_waits_for_a_powered_off_hover_to_land() {
        for (type_id, height, waits) in [
            ("ROBO", 40, true),
            ("ROBO", 1, true),
            ("ROBO", 0, false),
            ("MTNK", 40, false),
        ] {
            let (mut sim, rules) = powered_off_contact(type_id, 11, height, 100);
            let rng = sim.scenario_rng.state();
            let delay = mission_repair(
                &mut sim,
                &rules,
                DEPOT,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            );
            let entities = &sim.substrate.entities;
            let unit = entities.get(1).unwrap();
            let case = format!("{type_id} at height {height}");
            assert_eq!(
                entities.mission(DEPOT).unwrap().handler_state(),
                if waits { 1 } else { 2 },
                "{case}"
            );
            assert_eq!(
                entities.health(1).unwrap().current(),
                if waits { 100 } else { 108 },
                "{case}"
            );
            assert_eq!(unit.navigation.nav_com().is_some(), waits, "{case}");
            assert!(!unit.locomotor.as_ref().unwrap().is_powered(), "{case}");
            let economy = sim.houses[&unit.owner()].economy();
            assert_eq!(economy.spent_credits() == 0, waits, "{case}");
            if waits {
                assert_eq!(delay, Some(1), "{case}");
                assert_eq!(sim.scenario_rng.state(), rng, "{case}");
            }
        }
    }

    /// `0x0044C5E7`: a contact still driving away from the pad gets its power
    /// back only when ILocomotion+60 is false, so a descending Hover lands
    /// first.
    #[test]
    fn a_hover_moving_off_the_pad_is_powered_on_after_landing() {
        for (type_id, height, powered) in
            [("ROBO", 40, false), ("ROBO", 0, true), ("MTNK", 40, true)]
        {
            let (mut sim, rules) = powered_off_contact(type_id, 14, height, 100);
            assert!(sim.set_unit_destination(
                1,
                NavTargetRef::cell(18, 11),
                &rules,
                true,
                &mut crate::sim::world::FrameEffects::default()
            ));
            let unit = sim.substrate.entities.get_mut(1).unwrap();
            unit.locomotor.as_mut().unwrap().power_off();
            mission_repair(
                &mut sim,
                &rules,
                DEPOT,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            );
            let unit = sim.substrate.entities.get(1).unwrap();
            assert_eq!(
                unit.locomotor.as_ref().unwrap().is_powered(),
                powered,
                "{type_id} at height {height}"
            );
            assert_eq!(sim.substrate.entities.health(1).unwrap().current(), 100);
        }
    }

    /// `0x0044C350`: an undamaged contact is released only when ILocomotion+60
    /// is false. Away from the pad, so the check at `0x0044C1FD` is skipped.
    #[test]
    fn an_undamaged_hover_is_released_after_landing() {
        for (type_id, height, released) in
            [("ROBO", 40, false), ("ROBO", 0, true), ("MTNK", 40, true)]
        {
            let (mut sim, rules) = powered_off_contact(type_id, 14, height, 300);
            mission_repair(
                &mut sim,
                &rules,
                DEPOT,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            );
            let entities = &sim.substrate.entities;
            let unit = entities.get(1).unwrap();
            let case = format!("{type_id} at height {height}");
            assert_eq!(!linked(entities, 1), released, "{case}");
            assert_eq!(
                unit.locomotor.as_ref().unwrap().is_powered(),
                released,
                "{case}"
            );
        }
    }

    /// A linked contact on Enter, of 300 full health, whose depot waits in state1.
    fn powered_off_contact(type_id: &str, rx: u16, height: i32, hp: i32) -> (Simulation, RuleSet) {
        let (mut sim, rules) = setup(0);
        spawn_entity(
            &mut sim.substrate.next_stable_object_id,
            &mut sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            type_id,
            EntityCategory::Unit,
            rx,
            11,
            hp,
        );
        link_for_service(&mut sim.substrate.entities, 1);
        for (id, mission) in [(DEPOT, MissionType::Repair), (1, MissionType::Enter)] {
            sim.substrate
                .mission_assign_exact(id, MissionId::from_known(mission), 0)
                .unwrap();
        }
        let entities = &mut sim.substrate.entities;
        entities
            .mission_mut_for_test(DEPOT)
            .unwrap()
            .set_handler_state(1);
        entities.estimated_health_mut_for_test(1).unwrap().reset(hp);
        let unit = entities.get_mut(1).unwrap();
        unit.locomotor.as_mut().unwrap().power_off();
        unit.position.set_exact_z_leptons_for_test(Some(height));
        unit.navigation
            .set_nav_com_for_test(Some(NavTargetRef::Object { id: DEPOT }));
        (sim, rules)
    }

    // --- A harvester at the depot ---
    //
    // Native dispatches a miner on Enter(7) through `FootClass::Mission_Enter
    // @ 0x004D9290` like any Foot object (`UnitClass` vtable `0x007F5C70 +
    // 0x240` = `0x007F5EB0` holds `0x004D9290`; the Harvest handler is only
    // reached on selector 10). The Unit Enter arm therefore runs for a miner
    // linked to a depot, and the Harvest handler declines it.

    /// Original Foot Enter4D9425..4D9497: no contact/archive/pending entry
    /// enters Unit idle, commences Guard, then samples Guard's Rate.
    /// Executed control: refinery_dock.json shared_enter_idle_plain.
    #[test]
    fn enter_without_a_contact_commences_idle_before_its_rate_draw() {
        let (mut sim, mut rules) = setup(1);
        rules.mission_control = crate::sim::mission::MissionControl::from_ini(&IniFile::from_str(
            "[Enter]\nRate=.1\n[Guard]\nRate=.03\n",
        ));
        sim.scenario_rng = crate::sim::rng::SimRng::new(1);
        sim.substrate
            .mission_assign_exact(1, MissionId::from_known(MissionType::Enter), 0)
            .unwrap();

        let delay = crate::sim::mission::enter::mission_enter(
            &mut sim,
            &rules,
            None,
            1,
            &mut crate::sim::world::FrameEffects::default(),
        );

        let unit_mission = sim.substrate.entities.mission(1).unwrap();
        assert_eq!(
            unit_mission.current(),
            MissionId::from_known(MissionType::Guard)
        );
        assert_eq!(unit_mission.queued(), MissionId::NONE);
        assert_eq!(delay, 27, "native Guard base26 plus seed1 draw1");
    }

    /// `0x0044C17D`: with no contact, state1 asks for Guard only once
    /// SpecialAnimThree (slot 12, the one-shot arm-raising anim) has ended.
    /// The IdleAnim slot 18 stays empty meanwhile: service cleared it and
    /// only slot 12's completion restores it (`0x00451CD2`).
    #[test]
    fn state1_waits_for_the_arm_to_rise_before_guard() {
        use crate::rules::art_data::ArtRegistry;
        let (mut sim, _) = setup(0);
        let art_ini = IniFile::from_str(
            "[GADEPT]\nFoundation=3x3\nSpecialAnimThree=LOWER\n[LOWER]\nEnd=10\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[BuildingTypes]\n0=GADEPT\n[GADEPT]\nStrength=1000\nUnitRepair=yes\n\
                 [Animations]\n0=LOWER\n",
            ),
            &art_ini,
        )
        .unwrap();
        let mut art = ArtRegistry::from_ini(&art_ini);
        art.bind_anim_frame_count_for_test("LOWER", 10);
        rules.install_art_data(art);
        sim.substrate
            .mission_assign_exact(DEPOT, MissionId::from_known(MissionType::Repair), 0)
            .unwrap();
        sim.substrate
            .entities
            .mission_mut_for_test(DEPOT)
            .unwrap()
            .set_handler_state(1);
        sim.set_building_anim_slot(DEPOT, 12, false, false, 0, &rules)
            .unwrap();
        let guard = MissionId::from_known(MissionType::Guard);
        let asked_for_guard = |sim: &Simulation| {
            let mission = sim.substrate.entities.mission(DEPOT).unwrap();
            mission.queued() == guard || mission.current() == guard
        };
        let visit = |sim: &mut Simulation| {
            mission_repair(
                sim,
                &rules,
                DEPOT,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            )
        };
        assert_eq!(visit(&mut sim), Some(1));
        assert!(!asked_for_guard(&sim), "the arm is still rising");
        sim.clear_building_anim_slot(DEPOT, 12);
        assert_eq!(visit(&mut sim), Some(1));
        assert!(asked_for_guard(&sim));
    }

    /// Original44C0BD skips reconstruction when state1 has neither service
    /// animation. Exercise real Anim constructors with RandomRate so both
    /// animation identity and the shared Scenario stream expose regressions.
    #[test]
    fn no_contact_repair_preserves_idle_animation_identity() {
        use crate::rules::art_data::ArtRegistry;
        let (mut sim, _) = setup(0);
        let art_ini = IniFile::from_str(
            "[GADEPT]\nFoundation=3x3\nActiveAnim=ACTIVE\nSpecialAnimThree=IDLE\n\
             [ACTIVE]\nLoopCount=-1\nRandomRate=150,450\n\
             [IDLE]\nLoopCount=-1\nRandomRate=150,450\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[BuildingTypes]\n0=GADEPT\n[GADEPT]\nStrength=1000\nUnitRepair=yes\n\
                 [Animations]\n0=ACTIVE\n1=IDLE\n",
            ),
            &art_ini,
        )
        .unwrap();
        let mut art = ArtRegistry::from_ini(&art_ini);
        for name in ["ACTIVE", "IDLE"] {
            art.bind_anim_frame_count_for_test(name, 40);
        }
        rules.install_art_data(art);
        let active = sim
            .set_building_anim_slot(DEPOT, 3, false, false, 0, &rules)
            .unwrap();
        let idle = sim
            .set_building_anim_slot(DEPOT, 12, false, false, 0, &rules)
            .unwrap();
        sim.substrate
            .entities
            .mission_mut_for_test(DEPOT)
            .unwrap()
            .set_handler_state(1);
        let rng = sim.scenario_rng.state();
        assert_eq!(
            mission_repair(
                &mut sim,
                &rules,
                DEPOT,
                None,
                &mut crate::sim::world::FrameEffects::default()
            ),
            Some(1)
        );
        let slots = &sim
            .substrate
            .entities
            .get(DEPOT)
            .unwrap()
            .building_art
            .anim_slots();
        assert_eq!((slots[3], slots[12]), (Some(active), Some(idle)));
        assert_eq!(sim.scenario_rng.state(), rng);
    }
}

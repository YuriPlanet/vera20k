//! `BuildingClass::SellBuilding @ 0x00457DE0`: a garrison's occupant ejection.
//!
//! One exit cell is chosen before the occupant loop, then the occupants are
//! Unlimbo'd in LIFO order at that cell and each Scatters from the building.
//! Callers: the sale's stage 1 (`production::production_sell`), a destroyed
//! garrison (`Simulation`'s fatal lifecycle), the red-health ejection
//! (`reconcile_civilian_garrison_owner_for_building`) and a building's Unload
//! mission (`techno_ai::building_missions`).
//! AllToHunt501400 uses the same owner with SellBuilding(1,0).
//! Steam gamemd controls: trigger_action_values --all-to-hunt;
//! Unlimbo/Team/UnInit remain declared dependencies in that corpus.

#[cfg(test)]
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_garrison::ares_eval_raid_status;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_threat::refresh_spatial_threat;
use crate::sim::houses::Houses;
#[cfg(all(test, tests_sim_p_s))]
use crate::sim::intern::StringInterner;
use crate::sim::movement::infantry_entry::{InfantryEntryArgs, InfantryEntryClass};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::temporal::occupant_port_coord;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::unlimbo_class_entry;
use crate::sim::world::{
    CallFollowUp, FrameEffects, PlacementEvidence, RevealOutcome, RevealRequest, Simulation,
    Teardown, UninitContext,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GarrisonEjectMode {
    /// SellBuilding(0,1): an interior fallback is allowed.
    PlayerSell,
    /// The host remains available if the no-exit fix refuses a release.
    Release,
    /// A lethal hit must retire anyone who cannot get out.
    Destroyed,
    /// SellBuilding(1,0): Scatter, leave the team and queue Hunt.
    Hunt,
}

fn push_nonnegative_cell(cells: &mut Vec<(u16, u16)>, x: i32, y: i32) {
    if x >= 0 && y >= 0 && x <= i32::from(u16::MAX) && y <= i32::from(u16::MAX) {
        cells.push((x as u16, y as u16));
    }
}

fn garrison_sellbuilding_exit_cells(rx: u16, ry: u16, width: u16, height: u16) -> Vec<(u16, u16)> {
    let mut cells = Vec::new();
    if width == 0 || height == 0 {
        return cells;
    }

    let ox = i32::from(rx);
    let oy = i32::from(ry);
    let east = ox + i32::from(width);
    let west = ox - 1;
    let south = oy + i32::from(height);
    let north = oy - 1;

    for y in (north..=south).rev() {
        push_nonnegative_cell(&mut cells, east, y);
    }
    // Steam gamemd, SellBuilding457DE0: second edge starts at east-1.
    // The first edge already tested the southeast corner.
    for x in (west..east).rev() {
        push_nonnegative_cell(&mut cells, x, south);
    }
    for x in ox..=east {
        push_nonnegative_cell(&mut cells, x, north);
    }
    for y in oy..=south {
        push_nonnegative_cell(&mut cells, west, y);
    }

    cells
}

/// `SellBuilding @ 0x00457DE0` picks one exit cell before its occupant loop:
/// the first ring cell where Occupants[0]'s own `Can_Enter_Cell(cell, -1,
/// -1, NULL, 1)` (vt+0x1AC, pushed at `0x00457E79..0x00457EB9` and its four
/// ring twins) answers zero. Infantry `0x0051BF90` never reads the fifth
/// argument. It asks the building-side list and never reads the occupant's
/// own Transporter link, which a killing hit's Destroy broadcast has already
/// cleared (`0x007078C0..0x007078D5`: the transport has Health 0).
fn choose_garrison_exit_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &crate::sim::intern::StringInterner,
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
    rules: &RuleSet,
    rx: u16,
    ry: u16,
    width: u16,
    height: u16,
    first_occupant_id: u64,
) -> Option<(u16, u16)> {
    let cells = NativeCellQuery::canonical(terrain?);
    garrison_sellbuilding_exit_cells(rx, ry, width, height)
        .into_iter()
        .find(|&(cx, cy)| {
            matches!(
                crate::sim::world::entry_reads(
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
                    rules
                )
                .infantry_can_enter(
                    first_occupant_id,
                    cells.lookup((cx as i16, cy as i16)),
                    InfantryEntryArgs::REPAIR
                ),
                Ok(InfantryEntryClass::Clear)
            )
        })
}

fn garrison_inside_foundation_fallback(rx: u16, ry: u16, width: u16, height: u16) -> (u16, u16) {
    (
        rx.saturating_add(width.saturating_sub(1)),
        ry.saturating_add(height.saturating_sub(1)),
    )
}

/// An occupant with no exit cell: `SellBuilding`'s closing
/// `KillOccupants(NULL)` (`0x00458184`) UnInits each remaining occupant
/// (vtable `+0xF8`, `0x004585F3`), last first, with no RecordKill and no
/// Health store. The UnInit is left for the world caller
/// ([`Teardown::UnInit`](crate::sim::world::Teardown::UnInit)), which
/// applies it before the next occupant.
pub(crate) fn uninit_garrison_passenger_without_exit(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    passenger_id: u64,
) {
    if let Some((_, role)) = entities.get_mut_with_passenger_role(passenger_id) {
        role.clear_carrier_relation();
    }
    call_follow_ups.push(CallFollowUp::Teardown(Teardown::UnInit {
        id: passenger_id,
        effects: true,
    }));
}

/// `SellBuilding @ 0x00457DE0` hands each ejected occupant to its own
/// `Scatter(building->GetCoords(), 1, 1)` (vt+0x174 at `0x0045810A`, the
/// coordinate from the building's vt+0x48 at `0x00458104`). The building
/// GetCoords (`0x00447AC0`) is its foundation centre.
fn sellbuilding_direct_scatter_handoff(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    passenger_id: u64,
    building_id: u64,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some((pax, core)) = sim.substrate.entities.get_with_core(passenger_id) else {
        return;
    };
    if !pax.category().is_infantry()
        || !core.is_alive()
        || core.status().is_dying()
        || sim
            .substrate
            .entities
            .passenger_role(passenger_id)
            .is_inside_transport()
        || pax.locomotor.is_none()
    {
        return;
    }
    // Read live for each occupant, as native does; the building is still
    // stored while SellBuilding runs, sold or dying.
    let [x, y] = crate::sim::movement::ground_pose::object_center_xy(
        sim.substrate
            .entities
            .get(building_id)
            .expect("SellBuilding's building is stored"),
    );
    if let Err(cause) = sim.infantry_scatter_from(
        passenger_id,
        (x, y),
        crate::sim::movement::ScatterFlags::new(true, true),
        rules,
        registry,
        frame_effects,
    ) {
        log::debug!("ejected occupant {passenger_id} did not scatter: {cause}");
    }
}

fn place_garrison_passenger_at_cell(
    sim: &mut Simulation,
    rules: &RuleSet,
    passenger_id: u64,
    exit: crate::sim::components::DriveCoord,
    building_id: u64,
    mode: GarrisonEjectMode,
    context: UninitContext<'_>,
) -> bool {
    let Some(requested) = sim
        .substrate
        .entities
        .get(passenger_id)
        .map(|pax| pax.position.at_location_with_level(exit))
    else {
        return false;
    };
    if let Some((_, role)) = sim
        .substrate
        .entities
        .get_mut_with_passenger_role(passenger_id)
    {
        role.clear_carrier_relation();
    }
    // SellBuilding4580xx's virtual FootUnlimbo reaches the full Techno6F6CA0
    // publication and Foot4D72F4 coefficient copy. Keep the enclosing borrowed
    // MapClass/overlay context and supply the RuleSet this receiver already has.
    // 4580AF..4580BD passes direction0; successful alive Techno6F6DAA snaps it.
    let mut context = context.with_unlimbo_facing(Some(0));
    // InfantryClass::Unlimbo places the man in the exit Cell (`0x0051DFF0`
    // -> `0x00481180`, the priority arm inside the `0x00A8E7AC` bracket),
    // which also skips Object's class query. No spot leaves him in limbo.
    let Some((position, placement)) = unlimbo_class_entry(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &mut sim.substrate.entities, &mut sim.substrate.slave_managers,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &mut sim.scenario_rng,
        &sim.fog,
        &sim.house_alliances,
        &*sim.team_script_vm,
        &sim.houses,
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        passenger_id,
        requested,
        PlacementEvidence::EvaluateMark,
        rules,
    ) else {
        return false;
    };
    let reveal = sim.try_reveal_entity_with_context(
        passenger_id,
        RevealRequest {
            position,
            placement,
            logic_eligible: true,
        },
        context.reborrow(),
    );
    if !matches!(reveal, RevealOutcome::Revealed { .. }) {
        return false;
    }
    // `0x004580CB..0x004580E2`: a human house's occupant drops its garrison
    // seeks (`+0x691`, `+0x690`).
    if let Some(pax) = sim.substrate.entities.get_mut(passenger_id)
        && sim
            .houses
            .get(&pax.owner())
            .is_some_and(|house| house.is_human())
    {
        pax.seldom.building_entry.clear_occupy_seeks();
    }
    // 4580EF is Infantry51B1F0(NULL), not a carrier-pointer clear.
    // Use its existing target/path owner. Native51B25D..51B26D also clears a
    // reciprocal +2A8 pair; Rust has no corresponding state. That native-only
    // observation does not establish the pair's identity or retail use here.
    sim.assign_target_represented(passenger_id, None, rules, context.effects())
        .expect("a revealed garrison occupant has a represented target setter");
    sellbuilding_direct_scatter_handoff(
        sim,
        rules,
        context.registry(),
        passenger_id,
        building_id,
        context.effects(),
    );

    if mode == GarrisonEjectMode::Hunt {
        // 45811B..45813E: Scatter completes first, then Remove(-1,0)
        // and QueueMission(Hunt,0). Do not replace Scatter with Hunt.
        let placement_scope_depth = sim.object_placement_scope_depth();
        crate::sim::teams::leave_team(
            placement_scope_depth,
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.session,
            &mut *sim.team_script_vm,
            &sim.houses,
            &mut sim.trigger_runtime,
            passenger_id,
            false,
        );
        sim.apply_call_follow_ups(rules, context.effects());
        sim.mission_queue_exact(
            passenger_id,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Hunt),
            0,
            sim.session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        )
        .expect("a revealed garrison occupant can queue Hunt");
    }

    true
}

/// SellBuilding4580A9 and KillOccupants4585E8 re-read each live vector
/// slot after earlier callbacks. The enclosing callback retains the building;
/// native out-of-count stale reads are outside represented safe references.
fn live_occupant_at(entities: &EntityStore, building_id: u64, index: usize) -> Option<u64> {
    entities
        .passenger_role(building_id)
        .occupants()
        .ids()
        .get(index)
        .copied()
}

/// SellBuilding's exit probe and ejection loop. `None` when no exit cell
/// was found and the occupants went through KillOccupants instead.
fn eject_garrison_passengers_at_edges(
    sim: &mut Simulation,
    rules: &RuleSet,
    building_id: u64,
    rx: u16,
    ry: u16,
    width: u16,
    height: u16,
    mode: GarrisonEjectMode,
    mut uninit_context: UninitContext<'_>,
) -> Option<usize> {
    if (width == 0 || height == 0) && mode != GarrisonEjectMode::Destroyed {
        return Some(0);
    }
    let Some(building) = sim.substrate.entities.get(building_id) else {
        return Some(0);
    };
    let occupants = sim.substrate.entities.passenger_role(building_id).occupants();
    let Some(&first_occupant_id) = occupants.ids().first() else {
        return Some(0);
    };
    let initial_count = occupants.ids().len();

    let exit_cell = choose_garrison_exit_cell(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities, &sim.substrate.slave_managers,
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
        rules,
        rx,
        ry,
        width,
        height,
        first_occupant_id,
    )
    .or_else(|| match mode {
        GarrisonEjectMode::PlayerSell => {
            Some(garrison_inside_foundation_fallback(rx, ry, width, height))
        }
        GarrisonEjectMode::Release | GarrisonEjectMode::Destroyed | GarrisonEjectMode::Hunt => None,
    });
    let mut ejected: usize = 0;
    // The occupants that left, LIFO, with how many stayed inside after each
    // (Wasm module exit events, raised after the bracket).
    let mut left: Vec<(u64, i32)> = Vec::new();

    let Some((exit_rx, exit_ry)) = exit_cell else {
        // NPatch (NPExt item 52, #2967): a manual Release order with no
        // ring exit leaves the garrison inside instead of silently
        // UnIniting every occupant without a kill record.
        if rules.keeps_garrison_without_exit() && matches!(mode, GarrisonEjectMode::Release) {
            return Some(0);
        }
        // 458180..458190: no exit and not interior -> KillOccupants(NULL),
        // then return without the placement bracket or the 4581D6 refresh.
        kill_building_occupants(sim, building_id, None, uninit_context);
        return None;
    };

    // `0x0045806A..0x00458078`: the exit Cell's GetCoords, every occupant's
    // Unlimbo coordinate, read before the bracket.
    let exit = {
        let cells = sim
            .map
            .resolved_terrain
            .as_ref()
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        crate::sim::movement::target_cell_coord(exit_rx, exit_ry, cells.as_ref())
    };
    // 458092..4581B2 brackets the entire LIFO loop, including Scatter and
    // its live cell callbacks; no-exit removal above does not enter it.
    let bracket = sim.object_placement_scope.open();
    {
        for index in (0..initial_count).rev() {
            let Some(pax_id) = live_occupant_at(&sim.substrate.entities, building_id, index) else {
                continue;
            };
            if place_garrison_passenger_at_cell(
                sim,
                rules,
                pax_id,
                exit,
                building_id,
                mode,
                uninit_context.reborrow(),
            ) {
                ejected += 1;
                left.push((pax_id, index as i32));
            } else {
                for event in ModuleEvent::garrison_left(building_id, pax_id, index as i32) {
                    sim.raise_module_event(rules, uninit_context.effects(), event);
                }
                //458193..458197: failed Unlimbo is followed by UnInit.
                uninit_garrison_passenger_without_exit(
                    &mut sim.substrate.entities,
                    &mut sim.substrate.call_follow_ups,
                    pax_id,
                );
                sim.apply_call_follow_ups(rules, uninit_context.effects());
            }
        }
    }
    sim.object_placement_scope.close(bracket);
    // Wasm module `TransportExited` and `PassengerRemoved` (garrison form)
    // for each placed occupant, outside the placement bracket.
    for (pax_id, inside) in left {
        for event in ModuleEvent::garrison_left(building_id, pax_id, inside) {
            sim.raise_module_event(rules, uninit_context.effects(), event);
        }
    }

    Some(ejected)
}

/// `BuildingClass::KillOccupants @ 0x004585C0`: reset +69C, UnInit the live
/// vector last first, then clear it and refresh threat. This is separate
/// from Cargo KillPassengers707CB0 (which books kills and walks the Cargo
/// head).
///
/// With an `assaulter` (AddGarrisonOccupant's `Assaulter=` arm, `0x00522A18`),
/// each occupant first gets the `AssaultAnim=` of the assaulter's weapon 0
/// (vt+0x3F8(0), WeaponType `+0x114`) at its firing port
/// ([`Simulation::occupant_port_coord`]; `AnimClass(type, coord, 0, 1, 0x600,
/// 0, 0)`, then ZAdjust -200; `0x00458613..0x004586C0`), then the assaulter's
/// Record_The_Kill (vt+0xE0) with the occupant as the killer
/// (`0x004586CA..0x004586D9`). gamemd swaps the two there: the assaulter is
/// booked as lost to each occupant he kills, and the occupant earns the
/// experience. Ares fixes the swap (`1005C510`, hook `0x004586D6`), and so
/// does Fix Original Gameplay Bugs.
pub(crate) fn kill_building_occupants(
    sim: &mut Simulation,
    building_id: u64,
    assaulter: Option<u64>,
    mut context: UninitContext<'_>,
) {
    let ares = context.rules().ares_form();
    let books_assaulter = context.rules().books_assault_kills_to_assaulter();
    let Some((_, role)) = sim
        .substrate
        .entities
        .get_mut_with_passenger_role(building_id)
    else {
        return;
    };
    let occupants = role.occupants_mut();
    occupants.reset_fire_index();
    let initial_count = occupants.ids().len();
    for index in (0..initial_count).rev() {
        let Some(id) = live_occupant_at(&sim.substrate.entities, building_id, index) else {
            continue;
        };
        if let Some(assaulter) = assaulter {
            let anim = crate::sim::world::weapon_at_index(
                &sim.substrate.entities,
                &sim.interner,
                context.rules(),
                assaulter,
                0,
            )
            .and_then(|weapon| weapon.assault_anim.clone());
            if let Some(anim) = anim
                && let Some(coord) = occupant_port_coord(
                    &sim.substrate.entities,
                    &sim.interner,
                    building_id,
                    index,
                    context.rules(),
                )
            {
                sim.spawn_once_anim(
                    &anim,
                    coord,
                    Some(crate::sim::temporal::PORT_ANIM_Z_ADJUST),
                    context.rules(),
                );
            }
            if ares {
                // Ares 3.0 100136C0 (hook 0x4586CA): evalRaidStatus; the
                // vector still holds every occupant here, so it returns
                // nothing yet.
                ares_eval_raid_status(
                    &sim.substrate.entities,
                    &mut sim.substrate.call_follow_ups,
                    &sim.houses,
                    building_id,
                );
                sim.apply_call_follow_ups(context.rules(), context.effects());
            }
            if books_assaulter {
                // Ares 3.0 1005C510 (hook 0x4586D6) books the occupant as
                // killed by the assaulter, as it is UnInit next.
                sim.record_the_kill(
                    id,
                    crate::sim::combat::KillSource::Techno(Some(assaulter)),
                    crate::sim::combat::KillCallback::Terminal,
                    context.reborrow(),
                );
            } else {
                // The assaulter lives on: a callback that leaves its victim
                // alive.
                sim.record_the_kill(
                    assaulter,
                    crate::sim::combat::KillSource::Techno(Some(id)),
                    crate::sim::combat::KillCallback::OwnerChange,
                    context.reborrow(),
                );
            }
        }
        // Wasm module exit events (garrison form) while the occupant is
        // still there to read.
        for event in ModuleEvent::garrison_left(building_id, id, index as i32) {
            sim.raise_module_event(context.rules(), context.effects(), event);
        }
        uninit_garrison_passenger_without_exit(
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            id,
        );
        sim.apply_call_follow_ups(context.rules(), context.effects());
    }
    if let Some((_, role)) = sim
        .substrate
        .entities
        .get_mut_with_passenger_role(building_id)
    {
        role.occupants_mut().clear();
    }
    // Ares 3.0 100136C0 (hook 0x458729): an emptied raided building goes back.
    if ares {
        ares_eval_raid_status(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.houses,
            building_id,
        );
        sim.apply_call_follow_ups(context.rules(), context.effects());
    }
    refresh_spatial_threat(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.houses,
        sim.map.resolved_terrain.as_ref(),
        building_id,
        context.rules(),
    );
}

/// The one SellBuilding457DE0 owner: sale (0,1), red-health/Unload/Action111
/// (0,0), AllToHunt (1,0), and a destroyed `CanBeOccupied` building's
/// Building44263B (0,0), after Techno's death weapon and before
/// DestructionEffects. Only a sale allows an interior exit. The optional
/// no-exit fix can keep occupants inside a building that will survive.
/// Empty-garrison ownership reconciliation stays with its callers.
pub(crate) fn sell_building_occupants(
    sim: &mut Simulation,
    rules: &RuleSet,
    building_id: u64,
    mode: GarrisonEjectMode,
    frame_effects: &mut FrameEffects<'_>,
) -> usize {
    let (rx, ry, width, height) = {
        let Some(entity) = sim.substrate.entities.get(building_id) else {
            return 0;
        };
        let Some(obj) = sim.object_type(entity.type_ref(), rules) else {
            return 0;
        };
        let (fw, fh) = obj.foundation.dimensions();
        (entity.position.rx(), entity.position.ry(), fw, fh)
    };

    // SellBuilding457DEB clears CurrentFireIdx before testing Occupants.Count,
    // including CheckAutoSellOrCivilian's red-health call on an empty building.
    if let Some((_, role)) = sim
        .substrate
        .entities
        .get_mut_with_passenger_role(building_id)
    {
        role.occupants_mut().reset_fire_index();
        if role.occupants().is_empty() {
            return 0;
        }
    }
    let Some(ejected) = eject_garrison_passengers_at_edges(
        sim,
        rules,
        building_id,
        rx,
        ry,
        width,
        height,
        mode,
        UninitContext::new(rules).with_effects(frame_effects),
    ) else {
        return 0;
    };
    // NPatch (NPExt item 52, #2967): the Release arm's no-exit path is a
    // no-op, so the wrapper must not clear the occupant vector.
    if rules.keeps_garrison_without_exit()
        && matches!(mode, GarrisonEjectMode::Release)
        && ejected == 0
    {
        return 0;
    }
    if let Some((_, role)) = sim
        .substrate
        .entities
        .get_mut_with_passenger_role(building_id)
    {
        role.occupants_mut().clear();
    }
    // Ares 3.0 100136C0 (hook 0x4581CD): an emptied raided building goes back.
    if rules.ares_form() {
        ares_eval_raid_status(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.houses,
            building_id,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
    }

    //SellBuilding4581D6 refreshes after its complete occupant ejection.
    refresh_spatial_threat(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.houses,
        sim.map.resolved_terrain.as_ref(),
        building_id,
        rules,
    );

    ejected
}

#[cfg(all(test, tests_sim_p_s))]
pub(crate) mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::util::lepton;

    /// A clear map with its playfield: `SellBuilding`'s exit probe and the
    /// occupants' Scatter read the live cells.
    pub(crate) fn garrison_map(rules: &RuleSet) -> Simulation {
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::flat_ground(&mut sim, rules);
        sim
    }

    fn garrison_edge_rules() -> RuleSet {
        garrison_edge_rules_with_strength(400)
    }

    fn garrison_edge_rules_with_strength(strength: i32) -> RuleSet {
        garrison_rules("CAGAS01", strength)
    }

    pub(crate) fn garrison_rules(type_id: &str, strength: i32) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[InfantryTypes]\n\
             0=E1\n\
             [VehicleTypes]\n\
             0=BLOCKER\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             0={type_id}\n\
             [E1]\n\
             Name=GI\n\
             Cost=200\n\
             Strength=100\n\
             Armor=flak\n\
             Speed=4\n\
             Sight=5\n\
             TechLevel=1\n\
             Owner=Americans,Neutral\n\
             Occupier=yes\n\
             Size=1\n\
             [BLOCKER]\n\
             Strength=100\n\
             Armor=heavy\n\
             Speed=4\n\
             Owner=Neutral\n\
             [{type_id}]\n\
             Cost=400\n\
             Strength={strength}\n\
             Armor=wood\n\
             Foundation=2x2\n\
             CanBeOccupied=yes\n\
             CanOccupyFire=yes\n\
             MaxNumberOccupants=5\n",
        ));
        let art = IniFile::from_str(&format!("[{type_id}]\nFoundation=2x2\n"));
        RuleSet::from_ini_with_fixed_art_for_test(&ini, &art)
            .expect("garrison edge rules and ART should parse")
    }

    /// An unrevealed 2x2 building at (10, 10): the GetCoords SellBuilding
    /// scatters its occupants from.
    fn insert_garrison_building(
        entities: &mut EntityStore,
        interner: &mut StringInterner,
        building_id: u64,
    ) {
        let mut building = GameEntity::test_default_of_category(
            building_id,
            "CAGAS01",
            "Neutral",
            10,
            10,
            EntityCategory::Structure,
        );
        building
            .seldom
            .type_facts
            .set_foundation_for_test("2x2".to_string().into());
        building.set_type_ref_for_test(interner.intern("CAGAS01"));
        entities.insert(building);
    }

    fn insert_hidden_passenger_with_subcell(
        entities: &mut EntityStore,
        interner: &mut StringInterner,
        stable_id: u64,
        transport_id: u64,
        owner: &str,
        sub_cell: Option<u8>,
    ) -> u64 {
        let mut pax = GameEntity::test_default_of_category(
            stable_id,
            "E1",
            owner,
            0,
            0,
            EntityCategory::Infantry,
        );
        pax.set_sub_cell_for_test(sub_cell);
        pax.set_owner_for_test(interner.intern(owner));
        pax.set_type_ref_for_test(interner.intern("E1"));
        let mut pax_role = crate::sim::passenger_state::PassengerRole::default();
        pax_role.set_inside_transport(transport_id, false);
        entities.insert_with_passenger_role_for_test(pax, pax_role);
        if !entities
            .passenger_role(transport_id)
            .occupants()
            .ids()
            .contains(&stable_id)
        {
            entities
                .passenger_role_mut_for_test(transport_id)
                .unwrap()
                .occupants_mut()
                .add_for_test(stable_id);
        }
        stable_id
    }

    fn insert_hidden_passenger(
        entities: &mut EntityStore,
        interner: &mut StringInterner,
        stable_id: u64,
        transport_id: u64,
        owner: &str,
    ) -> u64 {
        insert_hidden_passenger_with_subcell(
            entities,
            interner,
            stable_id,
            transport_id,
            owner,
            Some(2),
        )
    }

    fn insert_live_blocker(sim: &mut Simulation, rules: &RuleSet, rx: u16, ry: u16) {
        sim.spawn_object("BLOCKER", "Neutral", rx, ry, 0, rules)
            .expect("blocker vehicle spawns");
    }

    fn insert_map_infantry(sim: &mut Simulation, rules: &RuleSet, rx: u16, ry: u16) {
        sim.spawn_object("E1", "Neutral", rx, ry, 0, rules)
            .expect("map infantry spawns");
    }

    fn give_walk_locomotor(entities: &mut EntityStore, stable_id: u64) {
        entities
            .get_mut(stable_id)
            .expect("test entity should exist")
            .locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
    }

    fn block_all_garrison_exit_cells(
        sim: &mut Simulation,
        rules: &RuleSet,
        rx: u16,
        ry: u16,
        w: u16,
        h: u16,
    ) {
        let mut cells = garrison_sellbuilding_exit_cells(rx, ry, w, h);
        cells.sort_unstable();
        cells.dedup();
        for (block_rx, block_ry) in cells {
            insert_live_blocker(sim, rules, block_rx, block_ry);
        }
    }

    fn insert_captured_player_owned_garrison(
        sim: &mut Simulation,
        rules: &RuleSet,
        building_id: u64,
        passenger_id: u64,
    ) {
        insert_player_owned_garrison(sim, rules, "CAGAS01", building_id, passenger_id);
    }

    pub(crate) fn insert_player_owned_garrison(
        sim: &mut Simulation,
        rules: &RuleSet,
        type_id: &str,
        building_id: u64,
        passenger_id: u64,
    ) {
        let americans = sim.interner.intern("Americans");
        // The refund (`0x0070ADA0`) reads the owner house.
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                americans, 0, None, true, 0, 10,
            ));

        let mut building = GameEntity::test_default_of_category(
            building_id,
            type_id,
            "Americans",
            10,
            10,
            EntityCategory::Structure,
        );
        building
            .seldom
            .type_facts
            .set_foundation_for_test("2x2".to_string().into());
        building.set_owner_for_test(americans);
        building.set_type_ref_for_test(sim.interner.intern(type_id));
        let mut building_role = crate::sim::passenger_state::PassengerRole::default();
        building_role.occupants_mut().add_for_test(passenger_id);
        sim.substrate.entities.insert_with_passenger_role_for_test(
            building,
            building_role,
        );
        assert!(matches!(
            sim.reveal_entity_with_rules(building_id, rules),
            RevealOutcome::Revealed { .. }
        ));
        if sim.map.resolved_terrain.is_some() {
            assert!(
                sim.substrate
                    .entities
                    .cached_spatial_threat(building_id)
                    .is_some()
            );
        }
        sim.add_entity_occupancy(building_id);

        insert_hidden_passenger(
            &mut sim.substrate.entities,
            &mut sim.interner,
            passenger_id,
            building_id,
            "Americans",
        );
    }

    #[test]
    fn garrison_sellbuilding_scan_order_matches_gamemd_edges_2x2() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/trigger_all_to_hunt.json",
        ))
        .unwrap();
        let row = corpus["garrison"]["controls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["name"] == "actual_blocked_terrain_entry")
            .unwrap();
        let expected: Vec<_> = row["calls"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|call| call["call"] == "can_enter_native")
            .map(|call| {
                (
                    call["cell"][0].as_u64().unwrap() as u16,
                    call["cell"][1].as_u64().unwrap() as u16,
                )
            })
            .collect();
        assert_eq!(garrison_sellbuilding_exit_cells(10, 10, 2, 2), expected);
        assert_eq!(expected.len(), 13);
    }

    #[test]
    fn garrison_scatter_handoff_matches_original_destinations_and_three_rng_states() {
        use crate::sim::components::NavTargetRef;
        use crate::sim::rng::SimRng;
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/trigger_all_to_hunt.json",
        ))
        .unwrap();
        let row = corpus["garrison"]["controls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["name"] == "actual_scatter_move_then_hunt")
            .unwrap();
        let rules = garrison_edge_rules();
        let mut sim = garrison_map(&rules);
        let ids = [11, 12];
        // Import exactly the oracle's supplied successful-Unlimbo boundary.
        // This checks Scatter, not constructors, Unlimbo or full Team removal.
        for id in ids {
            let mut pax = GameEntity::test_default_of_category(
                id,
                "E1",
                "Neutral",
                12,
                12,
                EntityCategory::Infantry,
            );
            pax.set_type_ref_for_test(sim.interner.intern("E1"));
            pax.set_owner_for_test(sim.interner.intern("Neutral"));
            pax.set_sub_cell_for_test(Some(0));
            pax.position = crate::sim::components::Position::new(
                12,
                12,
                0,
                None,
                lepton::CELL_CENTER_LEPTON,
                lepton::CELL_CENTER_LEPTON,
            );
            sim.substrate.entities.insert(pax);
            let pax_status = sim.substrate.entities.status_mut_for_test(id).unwrap();
            pax_status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
            pax_status
                .lifecycle_mut_for_test()
                .set_cell_marked_for_test(true);
            give_walk_locomotor(&mut sim.substrate.entities, id);
        }
        let building_id = 9;
        insert_garrison_building(&mut sim.substrate.entities, &mut sim.interner, building_id);
        let before = &row["rng_full_before"];
        sim.scenario_rng =
            SimRng::from_native_state_hex_for_test(before["scenario"].as_str().unwrap());
        sim.main_rng = SimRng::from_native_state_hex_for_test(before["main"].as_str().unwrap());
        sim.mapgen_rng = SimRng::from_native_state_hex_for_test(before["mapgen"].as_str().unwrap());
        let (_, draws) = crate::sim::rng::trace_draws(|| {
            sim.with_object_placement_scope(|sim| {
                for &id in ids.iter().rev() {
                    sellbuilding_direct_scatter_handoff(
                        sim,
                        &rules,
                        None,
                        id,
                        building_id,
                        &mut FrameEffects::default(),
                    );
                }
            });
        });
        assert_eq!(draws.len(), row["raw_draws"].as_array().unwrap().len());
        for call in row["calls"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|call| call["call"] == "destination_recorded")
        {
            let id = ids[call["actor"].as_u64().unwrap() as usize];
            assert_eq!(
                sim.substrate.entities.get(id).unwrap().navigation.nav_com(),
                Some(NavTargetRef::cell(
                    call["cell"][0].as_u64().unwrap() as u16,
                    call["cell"][1].as_u64().unwrap() as u16
                ))
            );
        }
        let after = &row["rng_full_after"];
        assert_eq!(
            sim.scenario_rng.native_state_hex(),
            after["scenario"].as_str().unwrap()
        );
        assert_eq!(
            sim.main_rng.native_state_hex(),
            after["main"].as_str().unwrap()
        );
        assert_eq!(
            sim.mapgen_rng.native_state_hex(),
            after["mapgen"].as_str().unwrap()
        );
    }

    #[test]
    fn garrison_release_supplies_native_zero_facing_to_shared_unlimbo() {
        use crate::sim::movement::FacingClass;
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/trigger_all_to_hunt.json",
        ))
        .unwrap();
        let expected = (corpus["garrison"]["controls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["name"] == "outside_first_hunt")
            .unwrap()["calls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|call| call["call"] == "unlimbo_supplied")
            .unwrap()["facing"]
            .as_u64()
            .unwrap() as u16)
            << 8;
        for mode in [
            GarrisonEjectMode::PlayerSell,
            GarrisonEjectMode::Release,
            GarrisonEjectMode::Destroyed,
            GarrisonEjectMode::Hunt,
        ] {
            let rules = garrison_edge_rules();
            let mut sim = garrison_map(&rules);
            insert_captured_player_owned_garrison(&mut sim, &rules, 20, 21);
            // No Walk locomotor: isolate successful Unlimbo from Scatter's
            // later movement, using the existing placement/facing owner.
            *sim.substrate.entities.body_facing_mut_for_test(21).unwrap() =
                FacingClass::new(0x4000, 0);
            assert_eq!(
                sell_building_occupants(&mut sim, &rules, 20, mode, &mut FrameEffects::default()),
                1
            );
            assert_eq!(
                sim.substrate.entities.body_facing_current(21, 0).unwrap(),
                expected,
                "{mode:?}: successful Unlimbo must use the caller's direction"
            );
        }
    }

    #[test]
    fn blocked_unload_red_health_and_sale_keep_their_own_exit_policies() {
        for (fix, npatch) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut rules = garrison_edge_rules();
            rules.general.fix_original_bugs = fix;
            rules.set_npatch_fixes_for_test(npatch);
            rules.general.condition_red = 0.25;
            rules.object_mut_for_test("CAGAS01").unwrap().tech_level = -1;
            let blocked = || {
                let mut sim = garrison_map(&rules);
                insert_captured_player_owned_garrison(&mut sim, &rules, 20, 21);
                block_all_garrison_exit_cells(&mut sim, &rules, 10, 10, 2, 2);
                sim
            };
            for red in [false, true] {
                let mut sim = blocked();
                let mut effects = FrameEffects::default();
                if red {
                    sim.substrate
                        .entities
                        .health_mut_for_test(20)
                        .unwrap()
                        .set_for_test(1);
                    crate::sim::passenger::reconcile_civilian_garrison_owner_for_building(
                        &mut sim,
                        &rules,
                        None,
                        20,
                        &mut effects,
                    );
                } else {
                    assert_eq!(
                        sell_building_occupants(
                            &mut sim,
                            &rules,
                            20,
                            GarrisonEjectMode::Release,
                            &mut effects,
                        ),
                        0
                    );
                }
                sim.flush_pending_delete();
                let entities = &sim.substrate.entities;
                let occupants = entities.passenger_role(20).occupants();
                if fix || npatch {
                    assert_eq!(occupants.ids(), [21]);
                    assert_eq!(
                        entities.passenger_role(21).inside_transport_id(),
                        Some(20)
                    );
                    assert!(entities.is_object_alive(21));
                } else {
                    assert!(occupants.is_empty());
                    assert!(entities.get(21).is_none());
                }
            }
            // A sale alone may use the interior of a surrounded foundation.
            let mut sim = blocked();
            assert_eq!(
                sell_building_occupants(
                    &mut sim,
                    &rules,
                    20,
                    GarrisonEjectMode::PlayerSell,
                    &mut FrameEffects::default(),
                ),
                1
            );
            let (_, status) = sim.substrate.entities.get_with_status(21).unwrap();
            assert!(status.is_object_alive() && !status.in_limbo());
            assert!(!sim
                .substrate
                .entities
                .passenger_role(21)
                .is_inside_transport());
            let gi = sim.substrate.entities.get(21).unwrap();
            assert_eq!((gi.position.rx(), gi.position.ry()), (11, 11));
        }
    }

    #[test]
    fn fatal_stage_cannot_leave_a_blocked_garrison_inside() {
        for foundation in ["2x2", "0x0"] {
            let mut rules = garrison_edge_rules();
            rules.general.fix_original_bugs = true;
            rules.object_mut_for_test("CAGAS01").unwrap().foundation = foundation.into();
            let mut sim = garrison_map(&rules);
            insert_captured_player_owned_garrison(&mut sim, &rules, 20, 21);
            if foundation == "2x2" {
                block_all_garrison_exit_cells(&mut sim, &rules, 10, 10, 2, 2);
            }
            sim.apply_fatal_lifecycle_stage(
                &rules,
                crate::sim::combat::FatalLifecycleStage::BeforeBuildingDestruction,
                20,
                EntityCategory::Structure,
                UninitContext::new(&rules).with_effects(&mut FrameEffects::default()),
            );
            assert!(sim
                .substrate
                .entities
                .passenger_role(20)
                .occupants()
                .is_empty());
            assert!(sim.substrate.pending_delete.contains_object(&21));
            sim.flush_pending_delete();
            assert!(!sim.substrate.entities.contains(21));
        }
    }

    #[test]
    fn destroying_a_bunker_frees_every_trapped_occupants_build_slot() {
        use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
        use crate::sim::production::{CanBuild, can_build};

        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let mut rules = retail.rules.with_fresh_serial();
        // Give the two stock GIs a positive limit to observe the replacement check.
        rules.object_mut_for_test("E1").unwrap().build_limit = 2;
        let bunker = rules.object("CABUNK01").unwrap();
        assert_eq!(bunker.foundation.dimensions(), (2, 2));
        let strength = bunker.strength;
        for (fix, npatch) in [(false, false), (true, false), (false, true), (true, true)] {
            rules.general.fix_original_bugs = fix;
            rules.set_npatch_fixes_for_test(npatch);
            for blocked in [false, true] {
                let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 65);
                let owner = sim.interner.get("Americans").unwrap();
                let host = sim
                    .spawn_object("CABUNK01", "Americans", 10, 10, 0, &rules)
                    .unwrap();
                let soldiers = [10, 11].map(|y| {
                    let id = sim
                        .spawn_object("E1", "Americans", 7, y, 0, &rules)
                        .unwrap();
                    assert!(
                        crate::sim::passenger::add_garrison_occupant(
                            &mut sim,
                            &rules,
                            id,
                            host,
                            None,
                            &mut FrameEffects::default(),
                        )
                        .unwrap()
                    );
                    id
                });
                if blocked {
                    for x in 9..=12 {
                        for y in 9..=12 {
                            if x == 9 || x == 12 || y == 9 || y == 12 {
                                sim.spawn_object("HTNK", "Russians", x, y, 0, &rules)
                                    .unwrap();
                            }
                        }
                    }
                }
                let replacement = |sim: &Simulation| {
                    can_build(
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.type_tech_levels,
                        &sim.production,
                        &sim.session,
                        &sim.debug_tools,
                        &sim.houses,
                        &sim.trigger_runtime,
                        &sim.ext_modules,
                        &rules,
                        owner,
                        rules.object("E1").unwrap(),
                        true,
                        false,
                    )
                };
                assert_eq!(replacement(&sim), CanBuild::AtLimit);
                let hit = EntityDamageEvent::direct_receiver(
                    host,
                    strength,
                    0,
                    RAD_NO_ATTACKER,
                    None,
                    sim.interner.intern(&rules.bridge_warheads.c4_name),
                    ReceiverCallFlags {
                        ignore_defenses: true,
                        arg6: false,
                    },
                );
                sim.commit_direct_damage_receiver(&rules, None, hit, &mut FrameEffects::default());
                for id in soldiers {
                    assert_eq!(sim.substrate.pending_delete.contains_object(&id), blocked);
                }
                sim.flush_pending_delete();
                assert!(sim.substrate.entities.get(host).is_none());
                for id in soldiers {
                    if blocked {
                        assert!(sim.substrate.entities.get(id).is_none());
                    } else {
                        let (_, status) = sim.substrate.entities.get_with_status(id).unwrap();
                        assert!(status.is_object_alive() && !status.in_limbo());
                        assert!(!sim
                            .substrate
                            .entities
                            .passenger_role(id)
                            .is_inside_transport());
                    }
                }
                let tracking = sim.houses[&owner].tracking();
                let gi = sim.interner.get("E1").unwrap();
                let expected = if blocked { 0 } else { 2 };
                assert_eq!(
                    tracking.owned_count_for_test(EntityCategory::Infantry, gi),
                    expected
                );
                assert_eq!(
                    tracking.active_count(EntityCategory::Infantry, gi),
                    expected
                );
                assert_eq!(
                    replacement(&sim),
                    if blocked {
                        CanBuild::Yes
                    } else {
                        CanBuild::AtLimit
                    }
                );
            }
        }
    }

    #[test]
    fn all_to_hunt_garrison_without_exit_uninits_instead_of_using_sale_fallback() {
        let rules = garrison_edge_rules();
        let mut sim = garrison_map(&rules);
        insert_captured_player_owned_garrison(&mut sim, &rules, 20, 21);
        block_all_garrison_exit_cells(&mut sim, &rules, 10, 10, 2, 2);
        let owner = sim.interner.get("Americans").unwrap();
        crate::sim::house_strategy::all_to_hunt(
            &mut sim,
            &rules,
            owner,
            None,
            &mut FrameEffects::default(),
        );
        let (_, pax_status) = sim.substrate.entities.get_with_status(21).unwrap();
        assert!(!pax_status.is_object_alive());
        assert!(sim.substrate.entities.passenger_role(21).is_none());
        assert!(sim.substrate.pending_delete.contains_object(&21));
        assert!(sim
            .substrate
            .entities
            .passenger_role(20)
            .occupants()
            .is_empty());
        sim.flush_pending_delete();
        assert!(sim.substrate.entities.get(21).is_none());
    }

    #[test]
    fn garrison_exit_probe_uses_first_occupant_only() {
        let rules = garrison_edge_rules();
        let mut sim = garrison_map(&rules);
        insert_hidden_passenger(
            &mut sim.substrate.entities,
            &mut sim.interner,
            12,
            10,
            "Neutral",
        );

        assert_eq!(
            choose_garrison_exit_cell(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities, &sim.substrate.slave_managers,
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
                &rules,
                10,
                10,
                2,
                2,
                11
            ),
            None,
            "slot 0 drives the scan; a later valid passenger must not be probed"
        );

        insert_hidden_passenger(
            &mut sim.substrate.entities,
            &mut sim.interner,
            11,
            10,
            "Neutral",
        );
        assert_eq!(
            choose_garrison_exit_cell(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities, &sim.substrate.slave_managers,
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
                &rules,
                10,
                10,
                2,
                2,
                11
            ),
            Some((12, 12))
        );
    }

    #[test]
    fn garrison_exit_probe_uses_infantry_subcell_entry_predicate() {
        let rules = garrison_edge_rules();
        let mut sim = garrison_map(&rules);
        insert_hidden_passenger(
            &mut sim.substrate.entities,
            &mut sim.interner,
            11,
            10,
            "Neutral",
        );
        insert_map_infantry(&mut sim, &rules, 12, 12);

        assert_eq!(
            choose_garrison_exit_cell(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities, &sim.substrate.slave_managers,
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
                &rules,
                10,
                10,
                2,
                2,
                11
            ),
            Some((12, 12)),
            "one exterior infantry leaves a free sub-cell, so slot-0 Can_Enter_Cell accepts"
        );

        insert_map_infantry(&mut sim, &rules, 12, 12);
        insert_map_infantry(&mut sim, &rules, 12, 12);

        assert_eq!(
            choose_garrison_exit_cell(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities, &sim.substrate.slave_managers,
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
                &rules,
                10,
                10,
                2,
                2,
                11
            ),
            Some((12, 11)),
            "full exterior infantry sub-cells reject the selected cell and continue the scan"
        );
    }

    /// Every occupant's Unlimbo gets the exit Cell's GetCoords
    /// (`0x0045806A..0x00458078`; the native corpus records (3200, 3200, 0)
    /// for Cell (12, 12)). Inside the `0x00A8E7AC` bracket InfantryClass::
    /// Unlimbo's PlaceInfantryInCell takes the priority arm, which keeps the
    /// spot of that coordinate, whatever sub-cell each man held inside.
    #[test]
    fn garrison_occupants_unlimbo_at_the_exit_cells_coords() {
        let rules = garrison_edge_rules();
        let mut sim = garrison_map(&rules);
        let building_id = 10;
        insert_garrison_building(&mut sim.substrate.entities, &mut sim.interner, building_id);
        assert!(matches!(
            sim.reveal_entity_with_rules(building_id, &rules),
            RevealOutcome::Revealed { .. }
        ));
        let ids: Vec<u64> = (11..)
            .zip([4, 3, 2])
            .map(|(id, sub)| {
                insert_hidden_passenger_with_subcell(
                    &mut sim.substrate.entities,
                    &mut sim.interner,
                    id,
                    building_id,
                    "Neutral",
                    Some(sub),
                )
            })
            .collect();
        assert_eq!(
            sell_building_occupants(
                &mut sim,
                &rules,
                building_id,
                GarrisonEjectMode::Release,
                &mut FrameEffects::default(),
            ),
            3
        );
        for id in ids {
            let position = sim.substrate.entities.get(id).unwrap().position;
            assert_eq!(
                crate::sim::movement::ground_pose::position_world_coord(&position),
                crate::sim::components::DriveCoord {
                    x: 3200,
                    y: 3200,
                    z: 0
                },
                "occupant {id}"
            );
        }
    }

    /// Native442230 ->701900 ->457DE0 ->51D0D0, stopped before4415F0.
    /// The production receiver continues through destruction/UnInit; only
    /// the two native RNG phases and surviving occupant state are compared.
    #[test]
    fn retail_fatal_debris_precedes_garrison_scatter() {
        use crate::sim::components::NavTargetRef;
        use crate::sim::rng::SimRng;
        use serde_json::json;

        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = retail.rules;
        let corpus = crate::test_fixture::json("tools/spatial_oracle/building_garrison_fatal.json");
        let input = &corpus["input"];
        let type_name = input["building_type"].as_str().unwrap();
        assert_eq!(type_name, "CAHSE01");
        let building_type = rules.object(type_name).unwrap();
        assert!(building_type.can_be_occupied && !building_type.explodes);
        assert!(building_type.debris_types.is_empty() && building_type.debris_anims.is_empty());
        assert_eq!(json!(building_type.strength), input["strength"]);
        assert_eq!(json!(building_type.min_debris), input["min_debris"]);
        assert_eq!(json!(building_type.max_debris), input["max_debris"]);
        assert_eq!(
            json!(rules.general.metallic_debris),
            input["metallic_debris"]
        );
        assert_eq!(json!(rules.bridge_warheads.c4_name), input["warhead"]);
        let seed = input["seed"].as_u64().unwrap();
        let x = input["origin_cell"][0].as_u64().unwrap() as u16;
        let y = input["origin_cell"][1].as_u64().unwrap() as u16;
        let rows = corpus["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        for (count, row) in rows.iter().enumerate() {
            assert_eq!(row["occupants"], json!(count));
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, seed);
            sim.session
                .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
            sim.session.set_binary_frame_for_test(0);
            let owner = sim.interner.get("Americans").unwrap();
            sim.session.set_current_house_for_test(Some(owner));
            let building = sim
                .spawn_object(type_name, "Americans", x, y, 0, &rules)
                .expect("stock civilian house on clear ground");
            let mut occupants = Vec::new();
            for _ in 0..count {
                let id = sim
                    .spawn_object("E1", "Americans", x - 2, y - 1, 0, &rules)
                    .expect("stock GI beside the house");
                assert!(
                    crate::sim::passenger::add_garrison_occupant(
                        &mut sim,
                        &rules,
                        id,
                        building,
                        None,
                        &mut FrameEffects::default(),
                    )
                    .unwrap()
                );
                occupants.push(id);
            }
            sim.scenario_rng = SimRng::new(seed);
            sim.main_rng = SimRng::new(seed);
            sim.mapgen_rng = SimRng::new(seed);
            let warhead = sim.interner.intern(&rules.bridge_warheads.c4_name);
            // Building Update440345's lethal C4 receiver bypasses the health
            // threshold which would eject occupants on an earlier nonfatal hit.
            let hit = crate::sim::combat::EntityDamageEvent::direct_receiver(
                building,
                building_type.strength,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                warhead,
                crate::sim::combat::ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6: false,
                },
            );
            let (_, draws) = crate::sim::rng::trace_draws(|| {
                sim.commit_direct_damage_receiver(&rules, None, hit, &mut FrameEffects::default());
            });
            let phase = |caller: &str| {
                draws
                    .iter()
                    .enumerate()
                    .filter(|(_, draw)| draw["callers"].as_str().unwrap().contains(caller))
                    .map(|(index, draw)| (index, draw["value"].clone()))
                    .collect::<Vec<_>>()
            };
            let debris = phase("throw_debris_for_death");
            let garrison = phase("sell_building_occupants");
            assert_eq!(
                json!(debris.iter().map(|(_, value)| value).collect::<Vec<_>>()),
                row["debris_raw_words"],
                "{count} occupants: native Techno debris draws"
            );
            assert_eq!(
                json!(garrison.iter().map(|(_, value)| value).collect::<Vec<_>>()),
                row["garrison_raw_words"],
                "{count} occupants: native garrison draws"
            );
            if count > 0 {
                assert!(
                    debris.last().unwrap().0 < garrison.first().unwrap().0,
                    "garrison draws follow every Techno death debris draw"
                );
            }
            let released: Vec<_> = occupants
                .iter()
                .map(|&id| {
                    let (survivor, survivor_core) =
                        sim.substrate.entities.get_with_core(id).unwrap();
                    let survivor_status = survivor_core.status();
                    assert!(
                        survivor_core.is_alive(),
                        "the ejected GI survives carrier UnInit"
                    );
                    let nav_com = survivor.navigation.nav_com().map(|target| match target {
                        NavTargetRef::Cell { rx, ry } => [rx, ry],
                        NavTargetRef::Object { .. } => panic!("ejected GI scatters to a cell"),
                    });
                    json!({
                        "nav_com": nav_com,
                        "limbo": survivor_status.in_limbo(),
                        "alive": survivor_status.is_object_alive(),
                    })
                })
                .collect();
            assert_eq!(json!(released), row["released"], "{count} occupants");
        }
    }
}

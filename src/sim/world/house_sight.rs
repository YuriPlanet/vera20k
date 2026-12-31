//! Sight that follows the Houses: the alliance brackets around a diplomacy write
//! (`MapClass::ParanoidRevealAll @ 0x004ADEE0`, `MapClass::ParanoidUnrevealAll @
//! 0x004ADCD0`), the scenario's first sight before the first Logic frame, and a
//! source's reveal to and take-back from the current House (`UpdateReveal` and
//! `ReReveal` with `PlayerPtr`).

use super::*;

/// Whether the ally brackets' allied-Building arm takes `entity` on
/// `viewer`'s map (`0x004ADEE0` at `0x004ADF7D..0x004ADFB9`, `0x004ADCD0`
/// at `0x004ADDA6..0x004ADE1C`). The Human arm comes first and takes
/// every object of a House `HouseClass::IsHumanPlayer @ 0x0050B6F0`
/// admits (`0x004ADF34`, `0x004ADD27`; in a nonzero game mode, the map's
/// player alone). The live walk uses that current-House predicate and41B;
/// The
/// allied-Building arm then takes a Building of
/// another House when `AllyReveal=` is set (`Rules+0x17E7`) and that House
/// counts the map's player an ally (`HouseClass::IsAlliedWith @
/// 0x004F9A50`, its own mask): the house gate of `MapClass::RevealArea`
/// ([`vision::reveal_admits`]).
fn takes_allied_building_arm(
    interner: &StringInterner,
    alliances: &HouseAlliances,
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    viewer: crate::sim::intern::InternedId,
    config: &vision::VisionConfig,
) -> bool {
    crate::sim::world::Simulation::in_ally_bracket_walk(status)
        && entity.category().is_structure()
        && entity.owner() != viewer
        && vision::reveal_admits(alliances, entity.owner(), viewer, config, interner)
}

/// Map4ADEE0 before a live diplomacy write. The matching4ADCD0 walk
/// must run even if MakeEnemy finds no ally bit to clear.
pub(crate) fn release_alliance_sight(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    context: UninitContext<'_>,
) {
    walk_map_sight(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        dirty_cells,
        power_states,
        triggers,
        context,
        true,
        None,
        false,
    );
}

/// Map4ADCD0 after diplomacy, including the Human41B arm's ordinary
/// Sight admission and cached-radius border. No source state lives here:
/// Techno sight and gap event owners retain their own caches/latches.
pub(crate) fn admit_alliance_sight(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    context: UninitContext<'_>,
) {
    walk_map_sight(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        dirty_cells,
        power_states,
        triggers,
        context,
        false,
        None,
        false,
    );
}

/// A live diplomacy write's Map4ADEE0, before the write: as
/// [`release_alliance_sight`], or within a Paranoid call
/// (`paranoid`) only on the maps that may change ([`ParanoidMaps`]).
/// `edge_maps` are the maps whose alliance reads the write changes;
/// `quiet` says nothing the bracket runs between its walks writes what
/// they read, but the alliance graph. [`close_alliance_walks`]
/// runs the matching Map4ADCD0.
pub(crate) fn open_alliance_walks(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    paranoid: Option<&mut ParanoidMaps>,
    edge_maps: std::collections::BTreeSet<InternedId>,
    quiet: bool,
    context: UninitContext<'_>,
) -> AllianceWalks {
    let mut walks = AllianceWalks {
        maps: None,
        journaled: false,
        edge_maps,
    };
    #[cfg(test)]
    let paranoid = paranoid.filter(|_| !WALK_EVERY_MAP.get());
    // A bracket inside a journaled one (a notification's trigger) walks
    // every map into the outer journal.
    if let Some(paranoid) = paranoid.filter(|_| !fog.journaling()) {
        let walked = |house: &InternedId| {
            paranoid
                .unsettled
                .as_ref()
                .is_some_and(|unsettled| unsettled.contains(house))
                || walks.edge_maps.contains(house)
        };
        // A map that hears cell notifications hands them to receivers
        // beyond the maps: walk every map with it. A Wasm module seat's map
        // hears none, so it walks alone.
        if quiet
            && paranoid.unsettled.is_some()
            && !any_notified_fog_client(session, &*houses, reveal_viewers, walked)
        {
            let maps: Vec<_> = houses.order().iter().copied().filter(walked).collect();
            walks.journaled = !maps.is_empty();
            walks.maps = Some(maps);
            paranoid.restrict();
        } else {
            walks.journaled = paranoid.walk_every_map(quiet);
        }
    }
    if walks.journaled {
        fog.journal();
    }
    if !walks.skipped() {
        walk_map_sight(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            alliances,
            houses,
            reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            dirty_cells,
            power_states,
            triggers,
            context,
            true,
            walks.maps.as_deref(),
            false,
        );
    }
    walks
}

/// The Map4ADCD0 after a live diplomacy write, on the maps
/// [`open_alliance_walks`] chose; within a Paranoid call it then
/// records which maps may still change.
pub(crate) fn close_alliance_walks(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    projectiles: &ProjectileStore,
    teams: &dyn TeamRoster,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    walks: AllianceWalks,
    paranoid: Option<&mut ParanoidMaps>,
    context: UninitContext<'_>,
) {
    if walks.skipped() {
        debug_assert!(walks.edge_maps.is_empty(), "an edge's map is walked");
        return;
    }
    walk_map_sight(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        dirty_cells,
        power_states,
        triggers,
        context,
        false,
        walks.maps.as_deref(),
        false,
    );
    let outcome = walks.journaled.then(|| {
        let entities = &substrate.entities;
        let outcome = fog.end_journal(|id, viewer| {
            let deposit = entities
                .get(id)?
                .building
                .gap_generator
                .viewers()
                .get(&viewer)?;
            Some((deposit.active(), deposit.radius()))
        });
        if let Some(maps) = &walks.maps {
            debug_assert!(
                outcome.written.iter().all(|viewer| maps.contains(viewer)),
                "walks on some maps wrote another"
            );
        }
        outcome
    });
    let Some(paranoid) = paranoid else {
        return;
    };
    paranoid.unsettled = None;
    // A live tail or a write beyond the maps may change what retains
    // the Dummy.
    let Some(outcome) = outcome.filter(|outcome| !outcome.shared) else {
        paranoid.dummy_retained = None;
        return;
    };
    if !*paranoid.dummy_retained.get_or_insert_with(|| {
        shared_cell_dummy_retained(
            &substrate.entities,
            projectiles,
            teams,
            resolved_terrain.as_ref(),
            shared_cell_dummy,
        )
    }) {
        // The next bracket changes these maps' walks: their edges changed.
        paranoid.unsettled = Some(outcome.changed.into_iter().chain(walks.edge_maps).collect());
    }
}

/// Fill_In_Data684F89 -> Map4ADCD0(1,0), before the first Logic frame.
/// The native process stores its current player's map. VERA stores every
/// House's map, so LAN/WOL runs this same owner for each human viewpoint
/// in House order; the actual client's presentation identity stays local.
/// Buildings are skipped at this caller. Source: original gamemd.exe.
pub fn initialize_scenario_sight(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    mut context: UninitContext<'_>,
) {
    let mut viewers = represented_player_maps(session, &*houses);
    // VERA-only: the Wasm module seats' maps take the same first walk.
    add_module_seats(&mut viewers, &*houses);
    for viewer in viewers {
        walk_map_sight(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            alliances,
            houses,
            reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            dirty_cells,
            power_states,
            triggers,
            context.reborrow(),
            false,
            Some(&[viewer]),
            true,
        );
    }
}

/// House4F9338..4F935F: only PlayerPtr consumes +24B, before entering
/// Map4ADCD0(0,0). Keep the clear synchronous with the shared callbacks.
/// Native constructor/caller controls: tools/spatial_oracle/house_initial_sight.
pub(in crate::sim::world) fn update_initial_house_sight(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner: InternedId,
    context: UninitContext<'_>,
) {
    let represented_view = if session.execution_topology().is_lockstep() {
        houses
            .get(&owner)
            .is_some_and(|house| house.is_player_seat())
    } else {
        session.current_house() == Some(owner)
    };
    if represented_view
        && houses
            .get_mut(&owner)
            .is_some_and(|house| house.take_initial_sight_refresh())
    {
        walk_map_sight(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            alliances,
            houses,
            reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            dirty_cells,
            power_states,
            triggers,
            context,
            false,
            Some(&[owner]),
            false,
        );
    }
}

/// Original4ADEE0..4ADFEC /4ADCD0..4ADED5, arguments(0,0) from
/// MakeAlly4F9B9A/4F9F4F and MakeEnemy4F9FD8/4FA1E3. Both visit in
/// Techno registration order; each source is re-read after callbacks.
/// House50B6F0 and41B select the actual current player's Human arm,
/// including campaign controlled Houses. In LAN/WOL each represented
/// human's own map takes the Human arm, independently of which client is
/// local. An AI's own mobile never gains this human-only admission.
///
/// Each logical client's native UpdateReveal/ReReveal state is tracked at
/// `0x0070AF50`/`0x0070B1D0`; the House gate at `0x00567AB0..0x00567B12`
/// independently decides whether that client's map receives the walk.
/// Whole-map reveal/reshroud and live diplomacy share this visitor.
///
/// It visits every client map in House order, or `only_viewers`' client
/// maps in their order. Each map's callbacks read and write only that map
/// ([`ParanoidMaps`]), so leaving maps out changes nothing on the rest.
pub(super) fn walk_map_sight(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    mut context: UninitContext<'_>,
    release: bool,
    only_viewers: Option<&[InternedId]>,
    skip_buildings: bool,
) {
    let count = substrate.entities.techno_registry_len();
    let clients = fog_clients_current_first(session, &*houses, reveal_viewers);
    // Map4ADEE0/4ADCD0 walk only Map0087F7E8, PlayerPtr's: a computer
    // house is no client and has no map to walk.
    let viewers: Vec<_> = only_viewers
        .unwrap_or(houses.order())
        .iter()
        .copied()
        .filter(|viewer| clients.contains(viewer))
        .collect();
    let config = sight_reveal_config(
        playfield_bounds,
        playfield_size_height,
        &*houses,
        context.rules(),
    );
    let network = session.execution_topology().is_lockstep();
    // Map4ADEE0/4ADCD0 retain registration and viewer order. Scratch is
    // local to this invocation: callbacks may reenter the same walk.
    // Followups name viewers by their index in `viewers`.
    enum Followup {
        SightAndGap(usize),
        AlliedSight(usize),
        RevealToAll(usize),
        /// Consecutive viewers that take only the gap callbacks.
        Gaps(std::ops::Range<usize>),
    }
    let mut callback_viewers = Vec::with_capacity(viewers.len());
    let mut followups: Vec<Followup> = Vec::with_capacity(viewers.len());
    for ordinal in 0..count {
        let Some(id) = substrate.entities.techno_registry_at(ordinal) else {
            break;
        };
        let current = session.current_house();
        // Keep the branch chosen for THIS receiver across its callbacks
        // (4ADD4C..4ADDA1,4ADDE4..4ADE21). Reload the next receiver at
        // the next ordinal, not this object's eligibility mid-branch.
        // Nothing writes while the branches are chosen, so the receiver
        // is read once for all viewers.
        callback_viewers.clear();
        followups.clear();
        let Some((entity, status)) = substrate.entities.get_with_status(id) else {
            continue;
        };
        let structure = entity.category().is_structure();
        if !crate::sim::world::Simulation::in_ally_bracket_walk(status)
            || (skip_buildings && structure)
        {
            continue;
        }
        // House50B6F0 and41B give the Human arm to one map at most: in
        // LAN/WOL the owner's own when it is human, else the current
        // player's when it counts the owner a human player.
        let owner = entity.owner();
        let human_viewer = if network {
            Some(owner).filter(|owner| {
                houses
                    .get(owner)
                    .is_some_and(|house| house.is_player_seat())
            })
        } else {
            current.filter(|_| house_is_human_player(session, &*houses, owner))
        }
        .and_then(|human| viewers.iter().position(|&viewer| viewer == human));
        // An undiscovered receiver takes nothing on the Human map.
        let human_viewer = human_viewer.map(|index| {
            (
                index,
                techno_discovered_by_viewer(
                    &substrate.entities,
                    session,
                    &*houses,
                    id,
                    viewers[index],
                ),
            )
        });
        // VERA-only: a Wasm module seat is the player of its own map
        // (`fog_viewers`), so its own object takes the Human arm there; a
        // house knows its own objects.
        let human_viewer = human_viewer.or_else(|| {
            houses
                .is_module_seat(owner)
                .then(|| viewers.iter().position(|&viewer| viewer == owner))
                .flatten()
                .map(|index| (index, true))
        });
        if structure {
            let mut reveal_to_all = None;
            for (index, &viewer) in viewers.iter().enumerate() {
                let human = human_viewer.is_some_and(|(human, _)| human == index);
                if human_viewer == Some((index, false)) {
                    continue;
                }
                let allied = !human
                    && takes_allied_building_arm(
                        interner, alliances, entity, status, viewer, &config,
                    );
                let followup = if human || allied {
                    callback_viewers.push(viewer);
                    if allied {
                        Followup::AlliedSight(index)
                    } else {
                        Followup::SightAndGap(index)
                    }
                } else if !release
                    && clients.contains(&viewer)
                    && *reveal_to_all.get_or_insert_with(|| {
                        interner
                            .object_type(entity.type_ref(), context.rules())
                            .is_some_and(|object| object.reveal_to_all)
                    })
                {
                    Followup::RevealToAll(index)
                } else {
                    match followups.last_mut() {
                        Some(Followup::Gaps(gaps)) if gaps.end == index => {
                            gaps.end += 1;
                            continue;
                        }
                        _ => Followup::Gaps(index..index + 1),
                    }
                };
                followups.push(followup);
            }
        } else {
            // Only a Building takes the allied-Building arm or4ADE68's
            // RevealToAll, so every other map takes the gap callbacks.
            match human_viewer {
                Some((index, discovered)) => {
                    followups.push(Followup::Gaps(0..index));
                    if discovered {
                        callback_viewers.push(viewers[index]);
                        followups.push(Followup::SightAndGap(index));
                    }
                    followups.push(Followup::Gaps(index + 1..viewers.len()));
                }
                None => followups.push(Followup::Gaps(0..viewers.len())),
            }
        }
        // One UpdateReveal per native receiver, with each logical client's
        // source state installed before any RevealArea can reenter.
        if !callback_viewers.is_empty() {
            if release {
                release_object_sight_event(
                    object_placement_scope_depth,
                    &substrate.occupancy,
                    &mut substrate.entities,
                    &mut substrate.discovery_follow_ups,
                    interner,
                    session,
                    fog,
                    alliances,
                    houses,
                    path_grid_slot,
                    resolved_terrain.as_ref(),
                    dirty_cells,
                    power_states,
                    triggers,
                    id,
                    &callback_viewers,
                    &config,
                    context.reborrow(),
                    current,
                );
            } else {
                let heights =
                    sight_height_grid(&*fog, path_grid_slot, resolved_terrain.as_ref(), &config);
                update_object_sight_for_viewers(
                    object_placement_scope_depth,
                    &substrate.occupancy,
                    &mut substrate.entities,
                    &mut substrate.discovery_follow_ups,
                    interner,
                    session,
                    fog,
                    alliances,
                    houses,
                    resolved_terrain.as_ref(),
                    dirty_cells,
                    power_states,
                    triggers,
                    id,
                    0,
                    &callback_viewers,
                    &config,
                    Some(&heights),
                    context.reborrow(),
                );
            }
        }
        for followup in followups.drain(..) {
            match followup {
                Followup::SightAndGap(index) | Followup::AlliedSight(index) => {
                    let viewer = viewers[index];
                    if !release {
                        refresh_object_sight_border_on(
                            &substrate.entities,
                            session,
                            &mut *fog,
                            &*houses,
                            reveal_viewers,
                            resolved_terrain,
                            id,
                            Some(viewer),
                            None,
                            context.reborrow(),
                        );
                    }
                    //4ADFBF/4ADE21 skip the gap callbacks after allied sight.
                    if matches!(followup, Followup::SightAndGap(_)) {
                        refresh_map_callback_gap(
                            &mut *substrate,
                            interner,
                            &mut *fog,
                            alliances,
                            &*houses,
                            resolved_terrain,
                            &*power_states,
                            session.binary_frame(),
                            id,
                            viewer,
                            !release,
                            context.rules(),
                        );
                    }
                }
                Followup::RevealToAll(index) => {
                    //4ADE68 has no matching pre-release; each call counts
                    //again on this logical client's PlayerPtr map.
                    let viewer = viewers[index];
                    reveal_sight_for_house(
                        playfield_bounds,
                        playfield_size_height,
                        object_placement_scope_depth,
                        &substrate.occupancy,
                        &mut substrate.entities,
                        &mut substrate.discovery_follow_ups,
                        interner,
                        session,
                        fog,
                        houses,
                        path_grid_slot,
                        resolved_terrain.as_ref(),
                        dirty_cells,
                        power_states,
                        triggers,
                        id,
                        viewer,
                        context.reborrow(),
                    );
                    refresh_object_sight_border_on(
                        &substrate.entities,
                        session,
                        &mut *fog,
                        &*houses,
                        reveal_viewers,
                        resolved_terrain,
                        id,
                        Some(viewer),
                        None,
                        context.reborrow(),
                    );
                }
                // Native rereads the TYPE after sight/border callbacks
                // before virtual418/414; shared gap ownership retains that
                // decision.
                Followup::Gaps(gaps) => refresh_map_callback_gaps(
                    &mut *substrate,
                    interner,
                    &mut *fog,
                    alliances,
                    &*houses,
                    resolved_terrain,
                    &*power_states,
                    session.binary_frame(),
                    id,
                    &viewers[gaps],
                    !release,
                    context.rules(),
                ),
            }
        }
    }
}

impl Simulation {
    /// [`admit_module_seat_sight`] on the world's owners.
    pub fn admit_module_seat_sight(&mut self, seat: InternedId, rules: &RuleSet) {
        admit_module_seat_sight(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.reveal_viewers,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &mut self.map.native_allocated_cell_cursor,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            seat,
            rules,
        )
    }

    /// The end of a load: each Wasm module seat whose map the save does not
    /// hold takes it, as a house claimed during the match does
    /// ([`admit_module_seat_sight`]). A save written before seat sight
    /// (RFC 0001 0.4.1) holds a claim but no map for its house; a later save
    /// holds a map for every seat whose sight ever reached one.
    pub(crate) fn admit_unmapped_module_seats(&mut self, rules: &RuleSet) {
        let unmapped: Vec<_> = self
            .houses
            .module_seats()
            .iter()
            .copied()
            .filter(|seat| !self.fog.by_owner().contains_key(seat))
            .collect();
        for seat in unmapped {
            self.admit_module_seat_sight(seat, rules);
        }
    }
}

/// A House that just became a Wasm module seat (RFC 0001 6i,
/// `ext_modules::claims`) takes on its new map what a player's map holds:
/// the same `Map4ADCD0` walk a whole-map transition runs ([`walk_map_sight`]
/// on that map alone), so its own objects, allies' buildings under
/// `AllyReveal=`, `RevealToAll=` buildings and hostile gaps reach it, and the
/// whole map when the house's map is clear. Sources the map already holds
/// take no part. Its cell changes notify nothing ([`reveal_notifies_viewer`]).
///
/// [`reveal_notifies_viewer`]: crate::sim::world::reveal_notifies_viewer
pub(crate) fn admit_module_seat_sight(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<
        crate::map::resolved_terrain::NativeAllocatedCellCursor,
    >,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    seat: InternedId,
    rules: &RuleSet,
) {
    if fog.width() == 0 || fog.height() == 0 {
        // No map yet: the objects placed later reveal as they unlimbo.
        return;
    }
    walk_map_sight(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        dirty_cells,
        power_states,
        triggers,
        UninitContext::new(rules),
        false,
        Some(&[seat]),
        false,
    );
    // A house whose map is clear (a Spy Satellite online, a Reveal crate)
    // takes the whole map as its seat map, as `MapClass::Reveal` gave a
    // player's.
    if houses.get(&seat).is_some_and(|house| house.map_is_clear()) {
        house_maps(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            alliances,
            houses,
            reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            native_allocated_cell_cursor_slot,
            dirty_cells,
            power_states,
            triggers,
        )
        .set_explored(seat, true, rules);
    }
}

/// The ground levels a reveal under `config` tests its cells' line of
/// sight against (`Cell+0x11B`, read at `0x00567CB5`): none unless
/// `RevealByHeight=`. A handle on the current path grid, which keeps the
/// levels; taking it copies no cells.
///
/// The map read places its objects, and their Unlimbo reveals
/// (`0x006F6D27`), before `ScenarioClass::Post_Map_Init` publishes the
/// path grid (`Simulation::finalize_scenario_post_map`). Native cells
/// carry their levels from the map read on, so until then the walk reads
/// each cell's level off the terrain, the levels the grid will publish
/// ([`vision::CellLevels::Terrain`]). Reading none there (#1886) stored
/// footprints that ignored the heights, which the first release after
/// publication then walked with them, leaving the cells only the reveal
/// reached counted and published in sight.
pub fn sight_height_grid(
    fog: &FogState,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    config: &vision::VisionConfig,
) -> SightHeights {
    if !config.reveal_by_height() {
        return SightHeights(SightLevels::Flat);
    }
    if let Some(grid) = path_grid_snapshot(path_grid_slot) {
        return SightHeights(SightLevels::Published(grid));
    }
    // The terrain of the fog's own map; a fixture's may differ.
    match resolved_terrain {
        Some(terrain) if (terrain.width(), terrain.height()) == (fog.width(), fog.height()) => {
            SightHeights(SightLevels::Terrain)
        }
        _ => SightHeights(SightLevels::Flat),
    }
}

impl Simulation {
    /// The gates `TechnoClass::UpdateReveal @ 0x0070AF50` and `ReReveal @
    /// 0x0070B1D0` share for an alternate house: the stored playfield byte
    /// `+0x3D5`, and an owner that is not `MultiplayPassive=`.
    pub(super) fn passes_alternate_reveal_gates(
        entity: &crate::sim::game_entity::GameEntity,
        in_playfield: bool,
        config: &vision::VisionConfig,
    ) -> bool {
        in_playfield && !config.passive_owner(entity.owner())
    }
}

/// The footprint `UpdateReveal(0, 0, 1, PlayerPtr, radius)` reveals for
/// `current` past those gates: the source's sight as it stands, or the radius
/// Phobos passes (`RevealToAll.Radius=`). A fresh zero effective radius still
/// writes250/254/260, then walks no cells.
fn current_house_sight_footprint(
    interner: &StringInterner,
    fog: &FogState,
    terrain: Option<&ResolvedTerrainGrid>,
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    current: crate::sim::intern::InternedId,
    config: &vision::VisionConfig,
    height_grid: Option<&SightHeights>,
    rules: &RuleSet,
) -> Option<vision::SightAdmission> {
    if !crate::sim::world::Simulation::passes_alternate_reveal_gates(
        entity,
        status.in_playfield(),
        config,
    ) {
        return None;
    }
    let ability = config.sight_ability(entity, interner, rules);
    vision::entity_sight_admission(
        fog,
        entity,
        status.on_bridge(),
        current,
        config,
        height_grid.and_then(|heights| heights.cell_levels(terrain)),
        terrain,
        ability,
        reveal_to_all_radius_override(interner, entity, rules),
    )
}

/// Phobos `RevealToAll.Radius=`: `BuildingTypeExt::RevealToAll_Radius.Get(pType->Sight)`
/// is the radius `UpdateSight` receives at `0x446816` (`BuildingClass::Place`)
/// and `0x4ADE55` (`sub_4ADCD0`), replacing the elevation- and veteran-scaled
/// sight. Native treats a zero radius as "compute it" (`0x0070B0A6`), so a
/// zero answer keeps the computed sight; a negative one reveals no cells.
/// None outside Phobos or without `RevealToAll=`.
fn reveal_to_all_radius_override(
    interner: &StringInterner,
    entity: &crate::sim::game_entity::GameEntity,
    rules: &RuleSet,
) -> Option<i32> {
    if !rules.phobos() {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    if !object.reveal_to_all {
        return None;
    }
    let radius = object
        .reveal_to_all_radius()
        .unwrap_or_else(|| entity.sight_range());
    (radius != 0).then_some(radius)
}

/// `TechnoClass::UpdateReveal(0, 0, 1, PlayerPtr, 0)` (`0x0070AF50`) for
/// a source, as a computer house's
/// `RevealToAll=` building opens (`0x00446816..0x00446829`). Phobos fills the
/// radius argument from `RevealToAll.Radius=` instead of 0
/// ([`reveal_to_all_radius_override`]). One logical
/// client callback writes only that `PlayerPtr` map through
/// `MapClass::RevealArea @ 0x005678E0` (`0x0070B17E..0x0070B1C2`), counted
/// as that client's alternate source. Each call counts again;
/// [`rereveal_sight_to_current_house`] takes it back.
///
/// RESIDUALS:
/// - VERA represents the active human/current logical clients and their
///   own map planes; other client lifecycle is outside that active set.
pub(crate) fn reveal_sight_to_current_house(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    stable_id: u64,
    mut context: UninitContext<'_>,
    only_viewer: Option<InternedId>,
) {
    let viewers = only_viewer.map_or_else(
        || fog_clients_current_first(session, &*houses, reveal_viewers),
        |viewer| vec![viewer],
    );
    for viewer in viewers {
        if session.execution_topology().is_lockstep()
            && entities
                .get(stable_id)
                .is_some_and(|entity| entity.owner() == viewer)
        {
            continue;
        }
        let _seat = seat_map_walk(session, &*houses, terrain, viewer);
        reveal_sight_for_house(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            houses,
            path_grid_slot,
            terrain,
            dirty_cells,
            power_states,
            triggers,
            stable_id,
            viewer,
            context.reborrow(),
        );
    }
}

fn reveal_sight_for_house(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    stable_id: u64,
    current: crate::sim::intern::InternedId,
    context: UninitContext<'_>,
) {
    let rules = context.rules();
    let Some((entity, status)) = entities.get_with_status(stable_id) else {
        return;
    };
    let source_owner = entity.owner();
    let config = sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);
    let height_grid = sight_height_grid(&*fog, path_grid_slot, terrain, &config);
    let Some(footprint) = current_house_sight_footprint(
        interner,
        &*fog,
        terrain,
        entity,
        status,
        current,
        &config,
        Some(&height_grid),
        rules,
    ) else {
        return;
    };
    // UpdateReveal70B0B1..70B0E3: a clear250 installs the ordinary
    // cache BEFORE choosing explicit alternate House at70B0EC..70B12C.
    // MakeEnemy's allied pre-release can produce this state for a live
    // RevealToAll building. Metadata does not reveal the owner's map.
    fog.retain_source_sight(stable_id, current, source_owner, &footprint);
    if footprint.radius == 0 {
        return;
    }
    if !fog.holds_alternate_sight(stable_id, current) {
        fog.retain_sight_admission(stable_id, current, footprint.clone(), true);
    }
    walk_source_sight(
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        houses,
        terrain,
        dirty_cells,
        power_states,
        triggers,
        current,
        &footprint,
        false,
        &config,
        Some(&height_grid),
        context,
        Some(current),
    );
}

/// `TechnoClass::ReReveal(0, 0, 1, PlayerPtr)` (`0x0070B1D0`), as
/// DestructionEffects (`0x0044172F`) and Limbo's `RevealToAll=` branch
/// (`0x006F6B06`) call it. Past its gates (the stored playfield byte
/// `+0x3D5`, a `MultiplayPassive=` owner) it clears the source's latch
/// (`0x0070B202`), so its ordinary sight stays counted
/// ([`vision::FogState::clear_sight_latch`]), and releases the stored
/// footprint for the current house whether the latch was set
/// (`0x0070B20D..0x0070B21B`) or not (`0x0070B234..0x0070B24C`), both at
/// `0x0070B24E..0x0070B26C` (the shared source event owner).
///
/// So a computer house's building that dies leaves the current house's
/// map twice, death and Limbo, and the sight an `AllyReveal=` ally's sold
/// building shared stays counted there. With the latch already clear the
/// footprint is the source's sight as it stands: native keeps the stored
/// coordinate and radius (`+0x254`, `+0x260`), and a building has not
/// moved.
pub(crate) fn rereveal_sight_to_current_house(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    stable_id: u64,
    rules: &RuleSet,
    skip_owner: bool,
) {
    // Each active logical client has its own native PlayerPtr and
    // Techno +0x250/+0x254/+0x260 cache. Network clients retain stable
    // House order; offline preserves the session client first. Run the
    // same RevealToAll body for every maintained logical plane.
    let mut clients = fog_clients_current_first(session, &*houses, reveal_viewers);
    for viewer in fog.alternate_sight_viewers(stable_id) {
        if !clients.contains(&viewer) {
            clients.push(viewer);
        }
    }
    for &client in &clients {
        if session.execution_topology().is_lockstep()
            && skip_owner
            && entities
                .get(stable_id)
                .is_some_and(|entity| entity.owner() == client)
        {
            continue;
        }
        let _seat = seat_map_walk(session, &*houses, terrain, client);
        rereveal_sight_for_house(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            houses,
            path_grid_slot,
            terrain,
            dirty_cells,
            power_states,
            triggers,
            stable_id,
            client,
            rules,
        );
    }

    // Non-client source planes (notably a computer owner's own map) do
    // not acquire PlayerPtr's RevealToAll arm. Retire any such remaining
    // native source cache through the ordinary ReReveal owner and its
    // existing per-viewer House gate.
    let remaining: Vec<_> = fog
        .source_sight_viewers(stable_id)
        .filter(|viewer| !clients.contains(viewer))
        .collect();
    if !remaining.is_empty() {
        let config = sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);
        release_object_sight_event(
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            alliances,
            houses,
            path_grid_slot,
            terrain,
            dirty_cells,
            power_states,
            triggers,
            stable_id,
            &remaining,
            &config,
            UninitContext::new(rules),
            session.current_house(),
        );
    }
}

fn rereveal_sight_for_house(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    stable_id: u64,
    current: crate::sim::intern::InternedId,
    rules: &RuleSet,
) {
    let config = sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);
    if !entities
        .get_with_status(stable_id)
        .is_some_and(|(entity, status)| {
            crate::sim::world::Simulation::passes_alternate_reveal_gates(
                entity,
                status.in_playfield(),
                &config,
            )
        })
    {
        return;
    }
    let footprint = match fog.clear_sight_latch(stable_id, current) {
        Some(footprint) => Some(footprint),
        None => {
            let height_grid = sight_height_grid(&*fog, path_grid_slot, terrain, &config);
            let (entity, status) = entities.get_with_status(stable_id).unwrap();
            current_house_sight_footprint(
                interner,
                &*fog,
                terrain,
                entity,
                status,
                current,
                &config,
                Some(&height_grid),
                rules,
            )
        }
    };
    let Some(footprint) = footprint.filter(|footprint| footprint.radius != 0) else {
        return;
    };
    fog.take_sight_admission(stable_id, current, true);
    let heights = sight_height_grid(&*fog, path_grid_slot, terrain, &config);
    walk_source_sight(
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        houses,
        terrain,
        dirty_cells,
        power_states,
        triggers,
        current,
        &footprint,
        true,
        &config,
        Some(&heights),
        UninitContext::new(rules),
        Some(current),
    );
}

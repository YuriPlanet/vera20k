//! One sight source's footprint: its ordinary admission (`TechnoClass::UpdateReveal
//! @ 0x0070AF50`) and release (`TechnoClass::ReReveal @ 0x0070B1D0`), its walks of
//! the maps (`MapClass::RevealArea @ 0x005678E0`), its sight at Unlimbo and its
//! border, an object's See (vslot 120), and the frame's sight projection pass.

use super::*;

/// Borrowed or owned viewer slice, avoiding `Arc` refcount churn during the
/// object pass when `RevealViewers::pass_clients_slice` is active.
enum ViewersSlice<'a> {
    Borrowed(&'a [InternedId]),
    Vec(Vec<InternedId>),
}

impl ViewersSlice<'_> {
    #[inline]
    fn as_slice(&self) -> &[InternedId] {
        match self {
            Self::Borrowed(slice) => slice,
            Self::Vec(vec) => vec,
        }
    }
}

#[inline]
fn fog_viewers_slice<'a>(
    session: &ScenarioSession,
    houses: &Houses,
    reveal_viewers: &'a RevealViewers,
) -> ViewersSlice<'a> {
    if let Some(clients) = reveal_viewers.pass_clients_slice() {
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || clients == &*fog_viewers(session, houses, reveal_viewers),
            "cached pass clients diverged"
        );
        ViewersSlice::Borrowed(clients)
    } else {
        // No pass clients: `fog_viewers` would only convert this fresh list to
        // a new `Arc<[InternedId]>`, so build the `Vec` directly.
        ViewersSlice::Vec(crate::sim::world::shroud_refresh::read_fog_viewers(
            session, houses,
        ))
    }
}

/// Precomputed or lazy height grid for [`update_object_sight_for_viewers_impl`].
/// Keeping `Lazy` avoids cloning `Arc<PathGrid>` when no requested viewer admits
/// the source (29/30 computer houses in a 30-house skirmish).
enum SightHeightsSource<'a> {
    Prebuilt(Option<&'a SightHeights>),
    Lazy(&'a Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>),
}

/// Techno70AF50 ordinary source admission. Metadata250/254/260 and
/// every derived viewer index exist before the first Map5678E0 receiver;
/// Cell4A9CA0 is the only counter/cache writer. There is no post-callback
/// reinsertion, so a nested Limbo cannot resurrect the outer latch.
pub(crate) fn update_object_sight_with_context(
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
    id: u64,
    radius: i32,
    only_viewer: Option<crate::sim::intern::InternedId>,
    precomputed_clients: Option<&[InternedId]>,
    context: UninitContext<'_>,
) {
    let owned_config;
    let config = if let Some(cached) = reveal_viewers.pass_config(houses.len()) {
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || *cached
                    == read_sight_reveal_config(
                        playfield_bounds,
                        playfield_size_height,
                        &*houses,
                        context.rules(),
                    ),
            "cached pass VisionConfig diverged"
        );
        cached
    } else {
        owned_config = sight_reveal_config(
            playfield_bounds,
            playfield_size_height,
            &*houses,
            context.rules(),
        );
        &owned_config
    };
    update_object_sight_in_view_source(
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        terrain,
        dirty_cells,
        power_states,
        triggers,
        id,
        radius,
        only_viewer,
        precomputed_clients,
        config,
        SightHeightsSource::Lazy(path_grid_slot),
        context,
    );
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn update_object_sight_in_view(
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
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    radius: i32,
    only_viewer: Option<crate::sim::intern::InternedId>,
    config: &vision::VisionConfig,
    heights: Option<&SightHeights>,
    context: UninitContext<'_>,
) {
    update_object_sight_in_view_source(
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        terrain,
        dirty_cells,
        power_states,
        triggers,
        id,
        radius,
        only_viewer,
        None,
        config,
        SightHeightsSource::Prebuilt(heights),
        context,
    );
}

#[allow(clippy::too_many_arguments)]
fn update_object_sight_in_view_source(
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
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    radius: i32,
    only_viewer: Option<crate::sim::intern::InternedId>,
    precomputed_clients: Option<&[InternedId]>,
    config: &vision::VisionConfig,
    heights: SightHeightsSource<'_>,
    context: UninitContext<'_>,
) {
    // Every logical client executes the event; the owner's direct maps
    // ([`vision::direct_reveal_viewers`]) are among them.
    let clients;
    let requested = match &only_viewer {
        Some(viewer) => std::slice::from_ref(viewer),
        None => match precomputed_clients {
            Some(clients) => clients,
            None => {
                clients = fog_viewers_slice(session, &*houses, reveal_viewers);
                clients.as_slice()
            }
        },
    };
    update_object_sight_for_viewers_source(
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        alliances,
        houses,
        terrain,
        dirty_cells,
        power_states,
        triggers,
        id,
        radius,
        requested,
        config,
        heights,
        context,
    );
}

/// The logical clients that execute a release: every client
/// ([`Self::fog_viewers`]) and any other map that retained the source,
/// in House order, then any unregistered one, ascending, then the Wasm
/// module seats' maps ([`computer_seat_map`]) in the clients' order,
/// whatever their House index. The owner's direct maps
/// ([`vision::direct_reveal_viewers`]) are among the clients. Registration
/// order is shared with the House owner, not reconstructed from
/// interned-name or contribution-map ordering. A seat's place changes
/// nothing: its walks notify nothing and leave the shared Dummy alone
/// ([`seat_map_walk`]).
fn release_viewers<'a>(
    session: &ScenarioSession,
    fog: &FogState,
    houses: &Houses,
    reveal_viewers: &'a RevealViewers,
    id: u64,
) -> ViewersSlice<'a> {
    let clients = fog_viewers_slice(session, houses, reveal_viewers);
    let client_slice = clients.as_slice();
    let mut others = fog
        .source_sight_viewers(id)
        .filter(|viewer| !client_slice.contains(viewer))
        .peekable();
    if others.peek().is_none() {
        // The clients already stand in that order: the players' maps
        // follow the House order, an unregistered current House comes
        // after them and the seats last.
        return clients;
    }
    ViewersSlice::Vec(order_release_viewers(client_slice, others, houses.order(), |viewer| {
        computer_seat_map(session, houses, viewer)
    }))
}

/// [`release_viewers`]' order of `clients` and `others`: the maps that are
/// not seats (`seat`) in `order`, then the unregistered ones ascending,
/// then the seats in `clients`' order.
pub(super) fn order_release_viewers(
    clients: &[InternedId],
    others: impl Iterator<Item = InternedId>,
    order: &[InternedId],
    seat: impl Fn(InternedId) -> bool,
) -> Vec<InternedId> {
    let mut selected: std::collections::BTreeSet<_> = clients
        .iter()
        .copied()
        .chain(others)
        .filter(|&viewer| !seat(viewer))
        .collect();
    let mut ordered = Vec::with_capacity(clients.len() + selected.len());
    for &house in order {
        if selected.remove(&house) {
            ordered.push(house);
        }
    }
    ordered.extend(selected);
    ordered.extend(clients.iter().copied().filter(|&viewer| seat(viewer)));
    ordered
}

/// Each active logical client executes its native UpdateReveal state
/// before the separate RevealArea house gate decides whether that client's
/// map receives a cell contribution.
pub(super) fn update_object_sight_for_viewers(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog_state: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    radius: i32,
    requested_viewers: &[InternedId],
    config: &vision::VisionConfig,
    heights: Option<&SightHeights>,
    context: UninitContext<'_>,
) {
    update_object_sight_for_viewers_source(
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog_state,
        alliances,
        houses,
        resolved_terrain,
        dirty_cells,
        power_states,
        triggers,
        id,
        radius,
        requested_viewers,
        config,
        SightHeightsSource::Prebuilt(heights),
        context,
    );
}

#[allow(clippy::too_many_arguments)]
fn update_object_sight_for_viewers_source(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog_state: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    radius: i32,
    requested_viewers: &[InternedId],
    config: &vision::VisionConfig,
    heights_source: SightHeightsSource<'_>,
    mut context: UninitContext<'_>,
) {
    let notification_viewer = session.current_house();
    let Some((entity, status)) = entities.get_with_status(id) else {
        return;
    };
    let owner = entity.owner();
    if (config.require_playfield_membership() && !status.in_playfield())
        || config.passive_owner(owner)
    {
        return;
    }
    //70AF87 tests exact raw Type+5E8 zero before the latch. Effective
    //radius zero from a nonzero raw Sight is admitted and retains250.
    if entity.seldom.sight.is_zero() && radius == 0 {
        return;
    }
    let override_radius = (radius != 0).then_some(radius);
    // An unallocated map admits nothing ([`vision::sight_admission`]).
    if fog_state.width() == 0 || fog_state.height() == 0 {
        return;
    }
    let terrain = context.terrain().or(resolved_terrain);
    let geometry = vision::entity_sight_geometry(
        entity,
        status.on_bridge(),
        owner,
        config,
        terrain,
        config.sight_ability(entity, interner, context.rules()),
        override_radius,
    );
    // Each logical PlayerPtr has its own native Techno +250/+254/+260.
    // Publish all source state before any RevealArea receiver can reenter;
    // a client whose +250 is already set takes no part.
    let mut admitted = fog_state.take_admitted_viewers();
    admitted.extend(
        requested_viewers
            .iter()
            .copied()
            .filter(|&viewer| fog_state.retain_source_sight(id, viewer, owner, geometry))
            // A house that limpeted the source sees through it too
            // (`sim::limpet`, Firestorm 2.0 Look `0x0063829A`).
            .filter(|&viewer| {
                vision::reveal_admits(alliances, owner, viewer, config, interner)
                    || crate::sim::limpet::seen_through_by(entity, viewer)
            }),
    );
    // The footprint indexes an admitting map's source counts. A source no
    // requested map admits has published its geometry and needs none
    // (VERA-only: a computer house's unit on a human's client).
    let lazy_heights;
    let heights = if admitted.is_empty() {
        None
    } else {
        match heights_source {
            SightHeightsSource::Prebuilt(heights) => heights,
            SightHeightsSource::Lazy(path_grid_slot) => {
                lazy_heights = sight_height_grid(&*fog_state, path_grid_slot, resolved_terrain, config);
                Some(&lazy_heights)
            }
        }
    };
    let admission = if admitted.is_empty() {
        None
    } else {
        #[cfg(any(test, feature = "test-support"))]
        REVEAL_CALLS.with_borrow_mut(|trace| {
            if let Some(trace) = trace {
                trace.footprints += 1;
            }
        });
        let cells = fog_state.take_footprint();
        vision::sight_admission(
            &*fog_state,
            geometry,
            config,
            heights.and_then(|heights| heights.cell_levels(resolved_terrain)),
            terrain,
            cells,
        )
    };
    if let Some(admission) = admission
        && let Some((&last, rest)) = admitted.split_last()
    {
        let (origin, radius) = (admission.origin, admission.radius);
        // Register each accepted map contribution before walking any
        // cells. A newly latched source may follow a rejected release
        // while its old knowledge counts remain; retire that stale index
        // without changing the remembered map counts. Each map keeps its
        // own footprint; the last takes this one.
        let fog = &mut *fog_state;
        let mut register = |viewer, footprint| {
            if fog.sight_is_latched(id, viewer)
                && let Some(stale) = fog.abandon_sight_admission(id, viewer)
            {
                fog.recycle_footprint(stale.cells);
            }
            fog.retain_sight_admission(id, viewer, footprint, false);
        };
        for &viewer in rest {
            register(viewer, admission.clone());
        }
        register(last, admission);
        for &viewer in &admitted {
            walk_source_sight_at(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog_state,
                houses,
                resolved_terrain,
                dirty_cells,
                power_states,
                triggers,
                viewer,
                origin,
                radius,
                false,
                config,
                heights,
                context.reborrow(),
                notification_viewer,
            );
        }
    }
    fog_state.restore_admitted_viewers(admitted);
}

impl Simulation {
    /// ReReveal70B1D0 clears its retained latch before its final1 walk. The
    /// cached XYZ/radius are transported; LOS and map geometry are re-read
    /// now, rather than replaying the derived admission's old cell vector.
    pub fn release_object_sight_with_context(
        &mut self,
        id: u64,
        context: UninitContext<'_>,
    ) {
        release_object_sight_with_context(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.reveal_viewers,
            &self.map.path_grid,
            self.map.resolved_terrain.as_ref(),
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            context,
        )
    }
}

/// ReReveal70B1D0 clears its retained latch before its final1 walk. The
/// cached XYZ/radius are transported; LOS and map geometry are re-read
/// now, rather than replaying the derived admission's old cell vector.
pub fn release_object_sight_with_context(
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
    id: u64,
    context: UninitContext<'_>,
) {
    let owned_config;
    let config = if let Some(cached) = reveal_viewers.pass_config(houses.len()) {
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || *cached
                    == read_sight_reveal_config(
                        playfield_bounds,
                        playfield_size_height,
                        &*houses,
                        context.rules(),
                    ),
            "cached pass VisionConfig diverged"
        );
        cached
    } else {
        owned_config = sight_reveal_config(
            playfield_bounds,
            playfield_size_height,
            &*houses,
            context.rules(),
        );
        &owned_config
    };
    release_object_sight_in_view(
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        terrain,
        dirty_cells,
        power_states,
        triggers,
        id,
        config,
        context,
    );
}

/// [`Self::release_object_sight_with_context`] under settings the caller
/// has read.
fn release_object_sight_in_view(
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
    id: u64,
    config: &vision::VisionConfig,
    context: UninitContext<'_>,
) {
    let viewers = if entities.contains(id) {
        release_viewers(session, &*fog, &*houses, reveal_viewers, id)
    } else {
        // Some existing release callers drop their entity-index entry
        // before clearing retained sight. In that case only visit the
        // clients already cached for this source; each release reads its
        // own canonical owner and geometry below.
        ViewersSlice::Vec(fog.source_sight_viewers(id).collect())
    };
    if viewers.as_slice().is_empty() {
        return;
    }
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
        id,
        viewers.as_slice(),
        config,
        context,
        session.current_house(),
    );
}

/// ReReveal each logical client source before the House gate. A refused
/// release retires that viewer's contribution index but leaves its map
/// knowledge counts untouched.
pub(super) fn release_object_sight_event(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    viewers: &[crate::sim::intern::InternedId],
    config: &vision::VisionConfig,
    mut context: UninitContext<'_>,
    notification_viewer: Option<crate::sim::intern::InternedId>,
) {
    if entities.get_with_status(id).is_some_and(|(entity, status)| {
        (config.require_playfield_membership() && !status.in_playfield())
            || config.passive_owner(entity.owner())
    }) {
        return;
    }
    let mut heights: Option<SightHeights> = None;
    for &viewer in viewers {
        // ReReveal's already-clear client arm must not decrement another
        // source's map counts; only a set native latch owns this release.
        let Some(source) = fog.clear_source_sight_latch(id, viewer) else {
            continue;
        };
        if !vision::reveal_admits(alliances, source.owner, viewer, config, interner)
            && !entities
                .get(id)
                // The reveal's limpet arm (`sim::limpet`); its mask changes
                // only between a release and a reveal.
                .is_some_and(|entity| crate::sim::limpet::seen_through_by(entity, viewer))
        {
            // Native RevealArea's House gate refuses this release. Retire
            // only the derived index; the old map counts stay remembered.
            fog.abandon_sight_admission(id, viewer);
            continue;
        }
        if let Some(released) = fog.take_sight_admission(id, viewer, false) {
            fog.recycle_footprint(released.cells);
        }
        let heights_ref = heights
            .get_or_insert_with(|| sight_height_grid(&*fog, path_grid_slot, terrain, config));
        walk_source_sight_at(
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
            viewer,
            source.origin,
            source.radius,
            true,
            config,
            Some(heights_ref),
            context.reborrow(),
            notification_viewer,
        );
    }
}

/// One viewer's `MapClass::RevealArea @ 0x005678E0` walk of `source`
/// under `heights` ([`Self::sight_height_grid`]).
pub(super) fn walk_source_sight(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    viewer: crate::sim::intern::InternedId,
    source: &vision::SightAdmission,
    final_pass: bool,
    config: &vision::VisionConfig,
    heights: Option<&SightHeights>,
    context: UninitContext<'_>,
    notification_viewer: Option<crate::sim::intern::InternedId>,
) {
    walk_source_sight_at(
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
        viewer,
        source.origin,
        source.radius,
        final_pass,
        config,
        heights,
        context,
        notification_viewer,
    );
}

/// One `MapClass::RevealArea @ 0x005678E0` walk using the calling logical
/// client's native cached geometry, independent of its derived contribution.
fn walk_source_sight_at(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    viewer: crate::sim::intern::InternedId,
    origin: (u16, u16, i32),
    radius: i32,
    final_pass: bool,
    config: &vision::VisionConfig,
    heights: Option<&SightHeights>,
    context: UninitContext<'_>,
    notification_viewer: Option<crate::sim::intern::InternedId>,
) {
    // Non-retail negative radii retain their raw cache but walk no cells.
    // Native567A63 instead indexes before its count table; that out-of-table
    // traversal is not reproduced. The selected game limits the walk.
    let _ = reveal_area(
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
        &[viewer],
        (origin.0, origin.1),
        origin.2,
        config.walk_radius(radius),
        heights,
        final_pass,
        config,
        context,
        crate::sim::vision::MapRevealProjection::Source,
        notification_viewer,
    );
}

/// Ordinary Unlimbo6F6D27 sight precedes border6F6D61 and HouseAdded.
/// The parent rereads current XYZ and cached260 after synchronous
/// callbacks, even if they removed the source's retained admission.
pub(crate) fn reveal_object_sight_on_unlimbo(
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
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    mut context: UninitContext<'_>,
) {
    let clients = fog_viewers_slice(session, houses, reveal_viewers);
    update_object_sight_with_context(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain.as_ref(),
        dirty_cells,
        power_states,
        triggers,
        id,
        0,
        None,
        Some(clients.as_slice()),
        context.reborrow(),
    );
    refresh_object_sight_border_on(
        &*entities,
        session,
        &mut *fog,
        &*houses,
        reveal_viewers,
        resolved_terrain,
        id,
        None,
        Some(clients.as_slice()),
        context,
    );
}

/// Map567DA0's current-source border after Unlimbo6F6D61, Unit
/// PerCell2 73AC7A..73ACAE or Spy camera4156D1/415854. These parents
/// reread XYZ and cached260 after the sight callbacks. The shared
/// release/update pair does not imply this suffix for its other callers.
pub(crate) fn refresh_object_sight_border(
    entities: &EntityStore,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
    context: UninitContext<'_>,
) {
    refresh_object_sight_border_on(
        entities,
        session,
        fog,
        houses,
        reveal_viewers,
        resolved_terrain,
        id,
        None,
        None,
        context,
    );
}

/// [`Self::refresh_object_sight_border`] on `only_viewer`'s map, or else
/// on each executing logical client's map: around its current XYZ, out
/// to that map's cached radius (`+0x260`) + 3.
pub(super) fn refresh_object_sight_border_on(
    entities: &EntityStore,
    session: &ScenarioSession,
    fog: &mut FogState,
    houses: &Houses,
    reveal_viewers: &RevealViewers,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
    only_viewer: Option<crate::sim::intern::InternedId>,
    precomputed_clients: Option<&[InternedId]>,
    mut context: UninitContext<'_>,
) {
    let Some((entity, status)) = entities.get_with_status(id) else {
        return;
    };
    let origin = (
        entity.position.rx(),
        entity.position.ry(),
        crate::sim::movement::ground_pose::object_world_z_leptons(
            entity,
            status.on_bridge(),
            context.terrain().or(resolved_terrain.as_ref()),
        ),
    );
    //567DA0 has no RevealArea house gate: an enemy's source still
    //refreshes the active client's existing ground edges.
    let clients;
    let viewers = match &only_viewer {
        Some(viewer) => std::slice::from_ref(viewer),
        None => match precomputed_clients {
            Some(clients) => clients,
            None => {
                clients = fog_viewers_slice(session, houses, reveal_viewers);
                clients.as_slice()
            }
        },
    };
    for &viewer in viewers {
        let _seat = seat_map_walk(
            session,
            houses,
            context.terrain().or(resolved_terrain.as_ref()),
            viewer,
        );
        //The border reads this client's native +0x260, not a
        //viewer-local contribution. An alternate RevealToAll walk leaves
        //that ordinary cache intact; constructor `0x006F2D96` starts it
        //at0 and ReReveal `0x0070B202` retains it on release.
        let radius = fog
            .source_sight(id, viewer)
            .map(|source| source.radius)
            .unwrap_or(0);
        crate::sim::world::Simulation::refresh_sight_border(
            &mut *fog,
            resolved_terrain,
            viewer,
            origin,
            vision::moving_sight_border(radius, context.rules().ares()).0,
            context.reborrow(),
        );
    }
}

impl Simulation {
    /// Map567DA0: ground-frame storage only, with no discovery callback.
    /// Shared by arrival, uncached reveal and both FireAt routes. Renderer
    /// view generations replace6DA7D0's dirty queue, not retained Cell120.
    pub fn refresh_sight_border(
        fog: &mut FogState,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        viewer: crate::sim::intern::InternedId,
        origin: (u16, u16, i32),
        radius: i32,
        context: UninitContext<'_>,
    ) {
        Self::refresh_sight_border_range(fog, resolved_terrain, viewer, origin, radius, 0, context);
    }

    /// Map567DA0's independent inner ring; Foot4DA77B uses this after its
    /// periodic sight pair, while the other callers use the full disc above.
    pub(super) fn refresh_sight_border_range(
        fog: &mut FogState,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        viewer: InternedId,
        origin: (u16, u16, i32),
        radius: i32,
        inner: i32,
        context: UninitContext<'_>,
    ) {
        #[cfg(any(test, feature = "test-support"))]
        REVEAL_CALLS.with_borrow_mut(|trace| {
            if let Some(trace) = trace {
                trace.border_scans.push((origin, radius));
            }
        });
        let cells = context
            .terrain()
            .or(resolved_terrain.as_ref())
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        fog.refresh_sight_border(
            viewer,
            origin,
            radius,
            inner,
            context.rules().ares(),
            cells.as_ref(),
        );
        // Each refresh writes only its own cell's frame, so every frame
        // read after the whole border is the one its refresh stored.
        #[cfg(any(test, feature = "test-support"))]
        REVEAL_CALLS.with_borrow_mut(|trace| {
            if let Some(trace) = trace {
                for &cell in fog.last_border_cells() {
                    trace.border_receivers.push(cell);
                    if cell.0 < fog.width() && cell.1 < fog.height() {
                        trace.border_ground_after.push(
                            fog.by_owner()
                                .get(&viewer)
                                .expect("the refresh made a plane")
                                .map_cell_edge_cache_for_test(cell)
                                .0[0],
                        );
                    }
                }
            }
        });
    }
}

/// Object See vslot120, called by Map567230 and Display4ADFF0.
/// Aircraft41ADF0 uses a Map5678E0 pair; Techno70ADC0 uses conditional
/// Map5673A0 plus its border. Neither replaces250/254/260 source state.
/// Active slots: Aircraft7E23C4=41ADF0, Unit7F5D90=70ADC0.
pub fn reveal_uncached_object_sight(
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
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    incremental: bool,
    skip_reveal: bool,
    only_viewer: Option<crate::sim::intern::InternedId>,
    mut context: UninitContext<'_>,
) {
    let Some((entity, status)) = entities.get_with_status(id) else {
        return;
    };
    if entity.category() == EntityCategory::Aircraft {
        //41AE00 reads raw Type Sight before GetHeight;41AE10 forces1
        //on the ground. Aircraft See has no Techno playfield/passive,
        //elevation or veterancy gate, and no567DA0 border.
        let mut radius = entity.seldom.sight.range();
        if crate::sim::movement::air_movement::current_fly_height(
            entity,
            status.on_bridge(),
            context.terrain().or(resolved_terrain.as_ref()),
        ) == 0
        {
            radius = 1;
        }
        if radius == 0 {
            //41AEA4..41AEAF returns with stock skirmish FogOfWar clear:
            //6AD88F forces g_FOW=0,686BDE/687C16 installs it. Optional
            //enabled-fog unreveal/fogged-object handling is not ported.
            return;
        }
        // Ares aircraft always run their paired passes for positive sight.
        let protect_only = skip_reveal && !context.rules().ares();
        for final_pass in [false, true] {
            //41AE63..41AE95 recopies live Location/Owner after final0;
            //a synchronous Cell notification may have changed either.
            //The radius stays in EBX across both calls.
            let Some((entity, status)) = entities.get_with_status(id) else {
                return;
            };
            let owner = entity.owner();
            let location = crate::sim::movement::ground_pose::object_location(
                entity,
                status.on_bridge(),
                context.terrain().or(resolved_terrain.as_ref()),
            );
            let cell = ((location.x / 256) as u16, (location.y / 256) as u16);
            let config = sight_reveal_config(
                playfield_bounds,
                playfield_size_height,
                &*houses,
                context.rules(),
            )
            .with_outline(incremental);
            let clients = fog_viewers(session, &*houses, &*reveal_viewers);
            let viewers =
                reveal_viewers.direct(alliances.as_map(), owner, &config, interner, &clients);
            let viewers: Vec<_> = crate::sim::limpet::sight_viewers(entity, &clients, viewers)
                .iter()
                .copied()
                .filter(|viewer| only_viewer.is_none_or(|only| *viewer == only))
                .collect();
            let heights =
                sight_height_grid(&*fog, path_grid_slot, resolved_terrain.as_ref(), &config);
            let _ = reveal_area(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                resolved_terrain.as_ref(),
                dirty_cells,
                power_states,
                triggers,
                &viewers,
                cell,
                location.z,
                config.walk_radius(radius),
                Some(&heights),
                final_pass,
                &config,
                context.reborrow(),
                if protect_only {
                    vision::MapRevealProjection::FogProtect
                } else {
                    vision::MapRevealProjection::Transient
                },
                session.current_house(),
            );
        }
        return;
    }
    let notification_viewer = session.current_house();
    let config = sight_reveal_config(
        playfield_bounds,
        playfield_size_height,
        &*houses,
        context.rules(),
    )
    .with_outline(incremental);
    if (config.require_playfield_membership() && !status.in_playfield())
        // TechnoClass::See 0x0070ADDE..0x0070ADEF gates this direct
        // sight admission for a MultiplayPassive House.
        || (!session.rule_policy().uses_campaign_discovery()
            && config.passive_owner(entity.owner()))
    {
        return;
    }
    let geometry = vision::entity_sight_geometry(
        entity,
        status.on_bridge(),
        entity.owner(),
        &config,
        context.terrain().or(resolved_terrain.as_ref()),
        config.sight_ability(entity, interner, context.rules()),
        None,
    );
    //70AEFD exits on zero effective radius before calling5673A0.
    if geometry.radius == 0 {
        return;
    }
    let clients = fog_viewers(session, &*houses, &*reveal_viewers);
    let projected = reveal_viewers.direct(
        alliances.as_map(),
        entity.owner(),
        &config,
        interner,
        &clients,
    );
    let projected = crate::sim::limpet::sight_viewers(entity, &clients, projected);
    let viewers: Vec<_> = projected
        .iter()
        .copied()
        .filter(|viewer| only_viewer.is_none_or(|only| *viewer == only))
        .collect();
    if projected.is_empty() {
        // `0x005678E0`'s house gate (`0x00567AB0..0x00567B12`) still
        // receives the call and returns at `0x00567D88`; every client
        // map runs its own instance, so each is called once.
        let radius = config.walk_radius(geometry.radius);
        for _client in clients.iter() {
            let _ = reveal_area(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                resolved_terrain.as_ref(),
                dirty_cells,
                power_states,
                triggers,
                &[],
                (geometry.origin.0, geometry.origin.1),
                geometry.origin.2,
                radius,
                None,
                false,
                &config,
                context.reborrow(),
                vision::MapRevealProjection::Rejected,
                None,
            );
        }
    }
    let heights = sight_height_grid(&*fog, path_grid_slot, resolved_terrain.as_ref(), &config);
    for &viewer in viewers.iter() {
        let _seat = seat_map_walk(
            session,
            &*houses,
            context.terrain().or(resolved_terrain.as_ref()),
            viewer,
        );
        let border_origin = reveal_area(
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            houses,
            resolved_terrain.as_ref(),
            dirty_cells,
            power_states,
            triggers,
            &[viewer],
            (geometry.origin.0, geometry.origin.1),
            geometry.origin.2,
            config.walk_radius(geometry.radius),
            Some(&heights),
            false,
            &config,
            context.reborrow(),
            if skip_reveal {
                vision::MapRevealProjection::FogProtect
            } else {
                vision::MapRevealProjection::UncachedConditional
            },
            notification_viewer,
        );
        let border_origin = border_origin.or_else(|| {
            only_viewer.and_then(|_| {
                config.area_origin(
                    (geometry.origin.0, geometry.origin.1),
                    config.walk_radius(geometry.radius),
                    geometry.origin.2,
                )
            })
        });
        let Some(border_origin) = border_origin else {
            continue;
        };
        //5673F8/56742A store translated XY in the Map local XYZ;
        //5678C0/C7 passes that local to567DA0, which applies its own
        //height translation. Z is unchanged, not doubled.
        crate::sim::world::Simulation::refresh_sight_border(
            &mut *fog,
            resolved_terrain,
            viewer,
            border_origin,
            config.area_border_radius(geometry.radius),
            context.reborrow(),
        );
    }
}

/// The frame's sight projection pass (`crate::sim::world::sim_frame_upkeep::refresh_fog`): it
/// ends last frame's derived sight and marks the retained footprints
/// again ([`vision::FogState::mark_untracked_sight`],
/// [`vision::FogState::mark_cleared_cells`]). It reveals and releases
/// nothing: a source's footprint opens and closes only at its native
/// events, each through this owner (listed in [`crate::sim::vision`]).
///
/// The one exception is VERA-only and fixture-only: a simulation built
/// without a map descriptor sizes its fog on its first frame
/// ([`vision::FogState::begin_sight_frame`]), after its objects' Unlimbo
/// found no map to reveal on, and each placed source that holds sight
/// then takes the admission its Unlimbo (`0x006F6D27`) would have made
/// (`admit_sight_on_sized_fog`). A launched scenario sizes its fog
/// at construction and never gets there, so only test builds keep it.
pub fn refresh_sight_sources(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    config: &vision::VisionConfig,
    rules: &RuleSet,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = triggers;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = terrain;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = session;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = reveal_viewers;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = power_states;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = occupancy;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = object_placement_scope_depth;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = interner;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = houses;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = discovery_follow_ups;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = dirty_cells;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = alliances;
    let frame = fog.begin_sight_frame(&*entities, path_grid_slot.as_deref());
    #[cfg(any(test, feature = "test-support"))]
    if frame.sized {
        admit_sight_on_sized_fog(
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            alliances,
            houses,
            reveal_viewers,
            path_grid_slot,
            terrain,
            dirty_cells,
            power_states,
            triggers,
            config,
            UninitContext::new(rules),
        );
    }
    // Only that fixture admission reads the reveal settings here.
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = (config, rules);
    fog.mark_untracked_sight(&frame.untracked);
    fog.mark_cleared_cells();
    #[cfg(any(test, feature = "test-support"))]
    {
        let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::isolated);
        fog.assert_sight_projection_consistent(cells.as_ref());
    }
}

/// [`refresh_sight_sources`]'s stand-in for the Unlimbo admissions a
/// fog sized on the first frame missed. Fixtures alone build a simulation
/// without a map descriptor (the parity-digest tool's synthetic run too,
/// whose passive houses hold no sight); sizing their fog when they are
/// built would need the bounds their objects give it.
#[cfg(any(test, feature = "test-support"))]
fn admit_sight_on_sized_fog(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    config: &vision::VisionConfig,
    mut context: UninitContext<'_>,
) {
    // Each owner's viewers are asked once (`vision::RevealViewers`).
    let clients = fog_viewers(session, &*houses, &*reveal_viewers);
    reveal_viewers.begin(clients);
    //IDs alone cross callbacks. Requery the live object at every turn.
    for id in entities.keys_sorted() {
        if entities
            .get_with_status(id)
            .is_some_and(|(entity, status)| vision::holds_sight(entity, status, config))
        {
            let heights = sight_height_grid(&*fog, path_grid_slot, terrain, config);
            update_object_sight_in_view(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                alliances,
                houses,
                &*reveal_viewers,
                terrain,
                dirty_cells,
                power_states,
                triggers,
                id,
                0,
                None,
                config,
                Some(&heights),
                context.reborrow(),
            );
        }
    }
    reveal_viewers.end();
}

/// The settings every reveal reads (`TechnoClass::UpdateReveal @
/// 0x0070AF50` and its callers, the Psychic Reveal): with a live map the
/// stored playfield byte gates a Techno's, as a `MultiplayPassive=`
/// house does, the map's `Size=` diamond bounds them, and the rules'
/// sight keys and `AllyReveal=` shape them.
pub fn sight_reveal_config(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    houses: &Houses,
    rules: &RuleSet,
) -> vision::VisionConfig {
    #[cfg(any(test, feature = "test-support"))]
    REVEAL_CALLS.with_borrow_mut(|trace| {
        if let Some(trace) = trace {
            trace.settings_reads += 1;
        }
    });
    read_sight_reveal_config(playfield_bounds, playfield_size_height, houses, rules)
}

/// [`Self::sight_reveal_config`]'s read of the settings as they stand.
pub(crate) fn read_sight_reveal_config(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    houses: &Houses,
    rules: &RuleSet,
) -> vision::VisionConfig {
    let passive_owners = houses
        .iter()
        .filter(|(_, house)| house.multiplay_passive())
        .map(|(&owner, _)| owner);
    vision::VisionConfig::new(
        rules,
        map_size_diamond(playfield_bounds, playfield_size_height),
        playfield_bounds.is_some(),
        passive_owners,
    )
}

impl Simulation {
    /// `TechnoClass::ReReveal(0, 0, 0, 0)` (`0x0070B1D0`) then
    /// `UpdateReveal(0, 0, 0, 0, radius)` (`0x0070AF50`): the object's sight
    /// leaves the footprint its last reveal stored (`+0x254`, `+0x260`) and
    /// opens where it stands (a
    /// nonzero `radius` replaces its sight), for an object that holds sight
    /// ([`vision::holds_sight`]). Callers: the Unit and Infantry cell
    /// arrivals (`0x0073AC5F`/`0x0073AC74`, `0x0051A8D7`/`0x0051A8EB`), the
    /// Jumpjet descent (`0x0054C93C`/`0x0054C95B`), Fly's landing transition
    /// (`0x004CD43F`/`0x004CD454`) and the Spy Plane's snapshots
    /// (`0x00415672`/`0x00415697`, `0x004157F7`/`0x0041581C`).
    ///
    /// Carryall_Pickup's pair (`0x00416C6D`/`0x00416C81`) is dormant, as the
    /// pickup is: it needs an AircraftType with `Carryall=`, which no retail
    /// type sets (`retail_aircraft_types_are_not_carryalls`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn refresh_object_sight(
        &mut self,
        stable_id: u64,
        rules: &RuleSet,
        radius: i32,
        effects: &mut FrameEffects<'_>,
    ) {
        refresh_object_sight(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &mut self.substrate.discovery_follow_ups,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.reveal_viewers,
            &self.map.path_grid,
            self.map.resolved_terrain.as_ref(),
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            stable_id,
            rules,
            radius,
            effects,
        )
    }
}

/// `TechnoClass::ReReveal(0, 0, 0, 0)` (`0x0070B1D0`) then
/// `UpdateReveal(0, 0, 0, 0, radius)` (`0x0070AF50`): the object's sight
/// leaves the footprint its last reveal stored (`+0x254`, `+0x260`) and
/// opens where it stands (a
/// nonzero `radius` replaces its sight), for an object that holds sight
/// ([`vision::holds_sight`]). Callers: the Unit and Infantry cell
/// arrivals (`0x0073AC5F`/`0x0073AC74`, `0x0051A8D7`/`0x0051A8EB`), the
/// Jumpjet descent (`0x0054C93C`/`0x0054C95B`), Fly's landing transition
/// (`0x004CD43F`/`0x004CD454`) and the Spy Plane's snapshots
/// (`0x00415672`/`0x00415697`, `0x004157F7`/`0x0041581C`).
///
/// Carryall_Pickup's pair (`0x00416C6D`/`0x00416C81`) is dormant, as the
/// pickup is: it needs an AircraftType with `Carryall=`, which no retail
/// type sets (`retail_aircraft_types_are_not_carryalls`).
pub(crate) fn refresh_object_sight(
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
    radius: i32,
    effects: &mut FrameEffects<'_>,
) {
    let owned_config;
    let config = if let Some(cached) = reveal_viewers.pass_config(houses.len()) {
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || *cached
                    == read_sight_reveal_config(
                        playfield_bounds,
                        playfield_size_height,
                        &*houses,
                        rules,
                    ),
            "cached pass VisionConfig diverged"
        );
        cached
    } else {
        owned_config = sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);
        &owned_config
    };
    let Some((entity, status)) = entities.get_with_status(stable_id) else {
        return;
    };
    if !vision::holds_sight(entity, status, config) {
        return;
    }
    // Fast path for a moving source admitted by no active client map (for
    // example computer-house units in a skirmish): releasing and re-admitting
    // walks no cells and touches no admissions, updating only the per-client
    // cached source geometry.
    let owner = entity.owner();
    if fog.width() > 0 && fog.height() > 0 && !(entity.seldom.sight.is_zero() && radius == 0) {
        let clients = fog_viewers_slice(session, &*houses, reveal_viewers);
        let client_slice = clients.as_slice();
        if client_slice.iter().all(|&viewer| {
            !vision::reveal_admits(alliances, owner, viewer, config, interner)
                && !crate::sim::limpet::seen_through_by(entity, viewer)
        }) && fog.refresh_unadmitted_sight(stable_id, client_slice, owner, || {
            vision::entity_sight_geometry(
                entity,
                status.on_bridge(),
                owner,
                config,
                terrain,
                config.sight_ability(entity, interner, rules),
                (radius != 0).then_some(radius),
            )
        }) {
            return;
        }
    }
    let mut context = UninitContext::new(rules).with_effects(effects);
    //The two functions each re-read their receiver after callbacks.
    release_object_sight_in_view(
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        path_grid_slot,
        terrain,
        dirty_cells,
        power_states,
        triggers,
        stable_id,
        config,
        context.reborrow(),
    );
    // The pair shares one read of the settings: the rules, the map's
    // size and playfield and each House's construction make them, and
    // no release callback writes those (VERA-only; debug builds check).
    debug_assert!(
        !crate::sim::touch_log::live_read_check_enabled()
            || *config
                == read_sight_reveal_config(
                    playfield_bounds,
                    playfield_size_height,
                    &*houses,
                    rules
                ),
        "a release changed the reveal settings"
    );
    update_object_sight_in_view_source(
        object_placement_scope_depth,
        occupancy,
        entities,
        discovery_follow_ups,
        interner,
        session,
        fog,
        alliances,
        houses,
        reveal_viewers,
        terrain,
        dirty_cells,
        power_states,
        triggers,
        stable_id,
        radius,
        None,
        None,
        config,
        SightHeightsSource::Lazy(path_grid_slot),
        context,
    );
}

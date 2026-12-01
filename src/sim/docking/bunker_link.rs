//! Tank-bunker reciprocal link helpers (install / break / release trio).
//!
//! Owns both sides of the bunker link ([`BunkerLinks`]: the unit's link and the
//! building's occupant) plus the three distinct teardown helpers, the admission
//! predicate. Radio contacts own the pre-install approach.
//!
//! sim/ only — never render/ui/audio/net.
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::docking::bunker_install::BunkerRuntime;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::force_track;
use crate::sim::movement::ground_pose::object_get_coords;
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
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
#[cfg(test)]
use crate::sim::world::gated::BunkerWallEvents;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::object_deselect;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};
use crate::util::fixed_math::SIM_ONE;

/// The installed unit side of the tank-bunker reciprocal link. Distinct from
/// `PassengerRole` cargo: a bunker is a single reciprocal link, never cargo.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum BunkerLink {
    /// Not installed in a bunker; an approach is held by radio contacts.
    #[default]
    None,
    /// Installed inside bunker `id` (reciprocal of the building's occupant).
    Installed(u64),
}

impl BunkerLink {
    /// The bunker this unit is installed in, if any.
    pub fn installed_in(self) -> Option<u64> {
        match self {
            BunkerLink::Installed(id) => Some(id),
            _ => None,
        }
    }
}

/// Both ends of the tank-bunker reciprocal link:
/// - `occupant`: the unit installed in a `Bunker=yes` building. It mirrors
///   the live `BuildingClass+0x2E4` role for tank bunkers: an empty bunker
///   can be skipped by the NumberImpassableRows helper, while an occupied
///   bunker remains a normal building blocker.
/// - `link`: the installed unit side ([`BunkerLink`]).
///
/// This module's install, break and release helpers write both.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BunkerLinks {
    #[serde(default)]
    occupant: Option<u64>,
    #[serde(default)]
    link: BunkerLink,
}

impl BunkerLinks {
    /// The unit installed in this bunker.
    pub const fn occupant(self) -> Option<u64> {
        self.occupant
    }

    /// This unit's link to a bunker.
    pub const fn link(self) -> BunkerLink {
        self.link
    }

    /// Install a fixture's occupant.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_bunker_occupant_for_test(&mut self, occupant: Option<u64>) {
        self.occupant = occupant;
    }

    /// Install a fixture's link.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_bunker_link_for_test(&mut self, link: BunkerLink) {
        self.link = link;
    }
}

/// The tank bunker admission at `0x0070FB50`: the object's type is
/// `Bunkerable=` (`+0xD2E`) and has a `Turret=` (`+0xCA1`), its current
/// weapon (vt+0x3F4, `GetCurrentWeapon @ 0x0070E1A0`) has a type, its
/// `SpeedType=` (`+0x67C`) is not Hover (3), and a Foot is not being eaten by
/// a parasite (`+0x694`, `0x0070FBAF..0x0070FBC3`). For a Foot the weapon
/// test is [`crate::sim::combat::combat_weapon::is_armed`]'s.
///
/// Native callers: the bunker's radio receiver (`0x0043C512`, CAN_LOAD's
/// Bunker arm in [`crate::sim::radio::receive::can_load`]; `0x0043C86A`)
/// and `FootClass::EnterTankBunker` (`0x004DFF4F`,
/// [`Simulation::foot_enter_tank_bunker`]). The app's cursor and click
/// admission query the same receiver; the MEGAMISSION event runs its setters.
pub fn can_auto_deploy_here(
    entities: &EntityStore,
    interner: &StringInterner,
    unit_id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(unit) = entities.get(unit_id) else {
        return false;
    };
    let Some(obj) = interner.object_type(unit.type_ref(), rules) else {
        return false;
    };
    obj.bunkerable
        && obj.has_turret
        && crate::sim::combat::combat_weapon::is_armed(unit, obj, entities, rules, interner)
        && obj.speed_type != crate::rules::locomotor_type::SpeedType::Hover
        && unit.parasite.eater().is_none()
}

impl Simulation {
    /// [`install_bunker_link`] for client tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_bunker_link_for_test(
        &mut self,
        building_id: u64,
        unit_id: u64,
        rules: &RuleSet,
    ) {
        install_bunker_link_for_test(
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_outputs,
            &mut self.sound_events,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            building_id,
            unit_id,
            rules,
        )
    }
}

/// [`install_bunker_link`] for client tests.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn install_bunker_link_for_test(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
    building_id: u64,
    unit_id: u64,
    rules: &RuleSet,
) {
    install_bunker_link(
        substrate,
        interner,
        lifecycle_outputs,
        sounds,
        houses,
        terrain,
        binary_frame,
        building_id,
        unit_id,
        rules,
    );
}

/// Bunker install state 5 (459301..459337): reciprocal links, deselection,
/// state 6, then Guard5/1. Unit virtual+150 is Object deselect5F44A0, not
/// Limbo: preserve coordinates, track, radio contacts and Logic membership.
/// gamemd.exe UpdateBunker458E50/459315 clears the one retained Techno+214
/// Group before deselection; input derives membership from that same field.
pub(crate) fn install_bunker_link(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
    building_id: u64,
    unit_id: u64,
    rules: &RuleSet,
) {
    if !substrate
        .entities
        .get(unit_id)
        .is_some_and(|unit| unit.category() == EntityCategory::Unit)
        || substrate.entities.get(building_id).is_none()
    {
        return;
    }
    if let Some(b) = substrate.entities.get_mut(building_id) {
        b.bunker.occupant = Some(unit_id);
    }
    if let Some(u) = substrate.entities.get_mut(unit_id) {
        u.bunker.link = BunkerLink::Installed(building_id);
        u.assign_object_group(-1);
    }
    object_deselect(&mut substrate.entities, &mut *lifecycle_outputs, unit_id);
    if let Some(rt) = substrate
        .entities
        .get_mut(building_id)
        .and_then(|b| b.building.bunker_runtime.as_mut())
    {
        rt.occupy();
    }
    let now = binary_frame;
    let _ = mission_queue_exact(
        &substrate.occupancy,
        &mut substrate.entities,
        interner,
        houses,
        terrain,
        binary_frame,
        unit_id,
        MissionId::from_known(MissionType::Guard),
        1,
        now,
        &LiveReadyInputProvider { rules },
    );
    emit_bunker_wall_sound(&*substrate, terrain, &mut *sounds, building_id, true);
}

/// Clear BOTH sides of the link and send the radio BREAK. Returns the unit id
/// that was installed (for callers that re-place it). Does NOT reveal/place/anim.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn break_bunker_link(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    binary_frame: u32,
    building_id: u64,
) -> Option<u64> {
    let unit_id = substrate.entities.get(building_id)?.bunker.occupant()?;
    // BREAK over the bus (clears any bus-level radio contact both ways).
    crate::sim::radio::transmit_object_message(
        &mut *substrate,
        interner,
        alliances,
        houses,
        ares_tunnels,
        terrain_objects,
        terrain,
        binary_frame,
        &mut *lifecycle_test_events,
        building_id,
        unit_id,
        crate::sim::radio::RadioMessage::Break,
        crate::sim::radio::RadioPayload::default(),
        crate::rules::ruleset::RuleSet::empty_for_test(),
    );
    if let Some(u) = substrate.entities.get_mut(unit_id) {
        u.bunker.link = BunkerLink::None;
    }
    if let Some(b) = substrate.entities.get_mut(building_id) {
        b.bunker.occupant = None;
    }
    Some(unit_id)
}

/// Emit the positional wall sound event (`up` = walls rising on install,
/// `false` = walls falling on a teardown). The app layer resolves the actual
/// sound id and skips it when the rules key is empty.
/// Played by `BuildingClass::UpdateBunker` (`0x00458E50`) state 5 (`0x0045936F`), and on
/// teardown by `EmptyBunker` (`0x004595C0`) and `ClearBunker` (`0x00459470`).
/// Every site plays at the bunker building's Location (`0x0045934A..0x0045936F`,
/// `0x004594A2..0x004594C8`, `0x004595E7..0x0045960D`).
pub(crate) fn emit_bunker_wall_sound(
    substrate: &ObjectSubstrate,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    building_id: u64,
    up: bool,
) {
    let Some(b) = substrate.entities.get(building_id) else {
        return;
    };
    let world = crate::sim::movement::ground_pose::object_location(b, terrain).into();
    sound_events.emit(if up {
        SimSoundEvent::BunkerWallsUp { world }
    } else {
        SimSoundEvent::BunkerWallsDown { world }
    });
}

/// The head of `UnitClass::Mission_Unload @ 0x0073D630`
/// (`0x0073D63B..0x0073D66D`): a Unit linked into a tank bunker (`+0x2E4`)
/// empties the building on its own cell (GetOccupiedCell vt+0x1BC,
/// `Look_up_building_in_cell @ 0x0047C520`) through
/// `BuildingClass::EmptyBunker @ 0x004595C0` ([`release_normal`]). Returns
/// whether the unit was linked: its Unload then resumes at `0x0073D672`,
/// past the deploy-fire and transport arms.
pub(crate) fn unit_unload_empties_bunker(
    sim: &mut Simulation,
    unit_id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let Some(unit) = sim
        .substrate
        .entities
        .get(unit_id)
        .filter(|unit| unit.bunker.link().installed_in().is_some())
    else {
        return false;
    };
    if let Some(building) = sim.substrate.occupancy.first_building_on_layer(
        unit.position.rx(),
        unit.position.ry(),
        crate::sim::movement::locomotor::MovementLayer::Ground,
    ) {
        release_normal(sim, building, rules, effects);
    }
    true
}

/// Normal release4595C0, reached by linked Unit Mission_Unload73D66D
/// ([`unit_unload_empties_bunker`]), its one native caller. The VERA-only
/// bunker-eject record also reaches this owner, through that same Unload
/// mission rather than at command time (#3675).
/// Unlike sell/death, it clears the unit link before Power_On/Force, then
/// assigns a nearby destination ([`bunker_exit_cell`]) and queues Move before
/// clearing the building. The wall-animation projection remains a bounded
/// adapter; it is not a native execution comparison.
pub(crate) fn release_normal(
    sim: &mut Simulation,
    building_id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    emit_bunker_wall_anim(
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
        &mut sim.bunker_wall_events,
        &mut sim.expiry_listeners,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        false,
        rules,
    );
    emit_bunker_wall_sound(
        &sim.substrate,
        sim.map.resolved_terrain.as_ref(),
        &mut sim.sound_events,
        building_id,
        false,
    );
    let Some(unit_id) = sim
        .substrate
        .entities
        .get(building_id)
        .and_then(|building| building.bunker.occupant())
    else {
        reset_bunker_idle(&mut sim.substrate, building_id);
        queue_guard(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            building_id,
            rules,
        );
        return;
    };
    if !is_release_unit(&sim.substrate.entities, unit_id) {
        return;
    }
    //4596E6 precedes Power_On; the building link survives until459814.
    if let Some(unit) = sim.substrate.entities.get_mut(unit_id) {
        unit.bunker.link = BunkerLink::None;
    }
    #[cfg(test)]
    release_tests::record(&sim.substrate.entities, building_id, unit_id, "unit-link");
    power_and_force_release(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        sim.map.overlay_grid.as_ref(),
        building_id,
        unit_id,
        rules,
    );
    sim.apply_call_follow_ups(rules, effects);
    //4597FA: the class setter (vt+0x480) with its queue flag set, so the Foot
    //setter's tail runs too.
    if let Some(cell) = bunker_exit_cell(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.map.zone_grid.as_ref(),
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        building_id,
        unit_id,
        rules,
    ) {
        sim.set_unit_destination(
            unit_id,
            crate::sim::components::NavTargetRef::cell(cell.0, cell.1),
            rules,
            true,
            effects,
        );
    }
    #[cfg(test)]
    release_tests::record(&sim.substrate.entities, building_id, unit_id, "destination");
    let now = sim.session.binary_frame();
    let _ = mission_queue_exact(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        unit_id,
        MissionId::from_known(MissionType::Move),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
    #[cfg(test)]
    release_tests::record(&sim.substrate.entities, building_id, unit_id, "move");
    if let Some(building) = sim.substrate.entities.get_mut(building_id) {
        building.bunker.occupant = None;
    }
    reset_bunker_idle(&mut sim.substrate, building_id);
    queue_guard(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        building_id,
        rules,
    );
    #[cfg(test)]
    release_tests::record(
        &sim.substrate.entities,
        building_id,
        unit_id,
        "building-link",
    );
    break_first_contact(
        &mut sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.house_alliances,
        &mut sim.lifecycle_test_events,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        &sim.ares_tunnels,
        sim.session.binary_frame(),
        building_id,
        rules,
    );
    #[cfg(test)]
    release_tests::record(&sim.substrate.entities, building_id, unit_id, "break");
}

/// Sell/death/Temporal release4593A0. The caller's reciprocal bunker link
/// gates Power_On, building-center(-128,+128,Z) Force_Track71, owner speed1,
/// unit-link clear, building-link clear, then BREAK to radio slot0, in that
/// order. It does not change coordinates/facing, queue Move, or reveal a unit.
/// Evidence: `.local/track-release-native.md` and bunker-release-native.txt.
pub(crate) fn release_sell_destroy(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_tunnels: &AresTunnels,
    binary_frame: u32,
    building_id: u64,
    rules: &RuleSet,
) {
    let Some(unit_id) = substrate
        .entities
        .get(building_id)
        .and_then(|building| building.bunker.occupant())
    else {
        return;
    };
    if !is_release_unit(&substrate.entities, unit_id) {
        return;
    }
    power_and_force_release(
        playfield_bounds,
        playfield_size_height,
        substrate,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        building_id,
        unit_id,
        rules,
    );
    if let Some(u) = substrate.entities.get_mut(unit_id) {
        u.bunker.link = BunkerLink::None;
    }
    #[cfg(test)]
    release_tests::record(&substrate.entities, building_id, unit_id, "unit-link");
    if let Some(b) = substrate.entities.get_mut(building_id) {
        b.bunker.occupant = None;
    }
    #[cfg(test)]
    release_tests::record(&substrate.entities, building_id, unit_id, "building-link");
    break_first_contact(
        &mut *substrate,
        interner,
        terrain_objects,
        alliances,
        &mut *lifecycle_test_events,
        houses,
        resolved_terrain.as_ref(),
        ares_tunnels,
        binary_frame,
        building_id,
        rules,
    );
    #[cfg(test)]
    release_tests::record(&substrate.entities, building_id, unit_id, "break");
}

fn is_release_unit(entities: &EntityStore, unit_id: u64) -> bool {
    entities
        .get(unit_id)
        .is_some_and(|unit| unit.category() == EntityCategory::Unit)
}

/// The forced head commits to the bunker's exit cell; `Force_Track`'s crate
/// pickup (0x4B0D1B) is left for the world with the rules' OverlayType table
/// ([`crate::sim::movement::track_host::leave_crate_pickup`]). Sim-scale
/// deviation: gamemd picks up inside `Force_Track`, before the sell release
/// clears both links and breaks the contact; here the pickup follows them.
fn power_and_force_release(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    building_id: u64,
    unit_id: u64,
    rules: &RuleSet,
) {
    let Some(unit) = substrate.entities.get_mut(unit_id) else {
        return;
    };
    //4593CF/4596F4 signal E_POINTER for a Unit without its ILoco interface.
    unit.locomotor
        .as_mut()
        .expect("bunker release Unit requires a locomotor")
        .power_on();
    #[cfg(test)]
    release_tests::record(&substrate.entities, building_id, unit_id, "power");
    let Some(building) = substrate.entities.get(building_id) else {
        return;
    };
    //4593F0..459407: the building's GetCoords, X - 128 and Y + 128, Z kept.
    let mut head = object_get_coords(building, resolved_terrain.as_ref());
    head.x = head.x.wrapping_sub(128);
    head.y = head.y.wrapping_add(128);
    // No entity borrow spans Force's synchronous world receiver. Its bool
    // describes retained-track admission, not whether the caller continues.
    let _ = force_track(
        playfield_bounds,
        playfield_size_height,
        substrate,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        unit_id,
        0x47,
        head,
        rules,
        Some(rules.overlay_registry()),
    );
    #[cfg(test)]
    release_tests::record(&substrate.entities, building_id, unit_id, "force");
    //45944A/45976F write this even after Force's null/limbo early return.
    // Re-resolve after its callback; never resurrect a removed receiver.
    if let Some(unit) = substrate.entities.get_mut(unit_id) {
        unit.foot_speed.set_speed_fraction(SIM_ONE);
    }
    #[cfg(test)]
    release_tests::record(&substrate.entities, building_id, unit_id, "speed");
}

/// Radio65ACB0 reads slot0, including an empty slot0 before later live slots.
/// It neither searches for a live contact nor substitutes the bunker occupant.
fn break_first_contact(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    binary_frame: u32,
    building_id: u64,
    rules: &RuleSet,
) {
    let contact = substrate
        .entities
        .get(building_id)
        .and_then(|building| building.seldom.radio_contacts.slot(0));
    if let Some(contact) = contact {
        crate::sim::radio::transmit_object_message(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            &mut *lifecycle_test_events,
            building_id,
            contact,
            crate::sim::radio::RadioMessage::Break,
            crate::sim::radio::RadioPayload::default(),
            rules,
        );
    }
}

/// `Queue_Mission(Guard, 0)` (vt+0x1E8) on the bunker, which leaves its
/// Repair mission at the next commence.
pub(super) fn queue_guard(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
    building_id: u64,
    rules: &RuleSet,
) {
    let now = binary_frame;
    let _ = mission_queue_exact(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        building_id,
        MissionId::from_known(MissionType::Guard),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
}

/// `BuildingClass::ClearBunker @ 0x00459470`, for an occupant that left
/// without the release (the Chrono Warp, `0x006CC955`): anim slots 10 and 11
/// are cleared; with an occupant, `BunkerWallsDownSound=`, the wall-down slots
/// 12 and 13 (their damaged variants at or below ConditionYellow), BREAK to
/// radio slot 0 (vt+0x274(3), `0x0065ACB0`), both links cleared, the bunker
/// state reset and Guard queued. The occupant is not moved.
pub(crate) fn clear_bunker(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    bunker_wall_events: &mut crate::sim::world::gated::BunkerWallEvents,
    houses: &Houses,
    expiry_listeners: &mut ExpiryListeners,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    ares_tunnels: &AresTunnels,
    alpha_shapes: &mut AlphaShapes,
    building_id: u64,
    rules: &RuleSet,
) {
    let occupant = substrate
        .entities
        .get(building_id)
        .and_then(|b| b.bunker.occupant());
    let Some(unit_id) = occupant else {
        clear_building_anim_slot(
            &mut *substrate,
            &mut *terrain_objects,
            &mut *fog,
            &mut *sounds,
            &mut *projectiles,
            &mut *waves,
            &mut *expiry_listeners,
            map.smudge_grid.as_ref(),
            &mut *alpha_shapes,
            building_id,
            10,
        );
        clear_building_anim_slot(
            &mut *substrate,
            &mut *terrain_objects,
            &mut *fog,
            &mut *sounds,
            &mut *projectiles,
            &mut *waves,
            &mut *expiry_listeners,
            map.smudge_grid.as_ref(),
            &mut *alpha_shapes,
            building_id,
            11,
        );
        return;
    };
    emit_bunker_wall_anim(
        object_placement_scope_depth,
        &mut *substrate,
        &mut *interner,
        building_upgrade_art_names,
        &mut *terrain_objects,
        ore_growth_config,
        &mut *ore_growth_state,
        session,
        &mut *rng,
        &mut *native_unique_ids_slot,
        &mut *fog,
        &mut *lifecycle_test_events,
        &mut *sounds,
        &mut *projectiles,
        &mut *waves,
        &mut *bunker_wall_events,
        &mut *expiry_listeners,
        &mut map.resolved_terrain,
        &map.shared_cell_dummy,
        &mut map.overlay_grid,
        &mut map.smudge_grid,
        &mut *dirty_cells,
        power_states,
        &mut *alpha_shapes,
        building_id,
        false,
        rules,
    );
    emit_bunker_wall_sound(
        &*substrate,
        map.resolved_terrain.as_ref(),
        &mut *sounds,
        building_id,
        false,
    );
    break_first_contact(
        &mut *substrate,
        &*interner,
        &*terrain_objects,
        alliances,
        &mut *lifecycle_test_events,
        houses,
        map.resolved_terrain.as_ref(),
        ares_tunnels,
        session.binary_frame(),
        building_id,
        rules,
    );
    if let Some(u) = substrate.entities.get_mut(unit_id) {
        u.bunker.link = BunkerLink::None;
    }
    if let Some(b) = substrate.entities.get_mut(building_id) {
        b.bunker.occupant = None;
    }
    reset_bunker_idle(&mut *substrate, building_id);
    queue_guard(
        &substrate.occupancy,
        &mut substrate.entities,
        &*interner,
        houses,
        map.resolved_terrain.as_ref(),
        session.binary_frame(),
        building_id,
        rules,
    );
}

/// Clear the installed reciprocal link when either object expires.
/// Techno PointerExpired707849 clears +2E4; the shared radio owner
/// separately expires the contact that owns an approach (Radio65AAC0).
pub fn break_links_on_despawn(substrate: &mut ObjectSubstrate, id: u64) {
    let Some(e) = substrate.entities.get(id) else {
        return;
    };
    let occupant = e.bunker.occupant();
    let host = e.bunker.link().installed_in();
    if let Some(unit_id) = occupant
        && let Some(u) = substrate.entities.get_mut(unit_id)
    {
        u.bunker.link = BunkerLink::None;
    }
    if let Some(building_id) = host
        && let Some(b) = substrate.entities.get_mut(building_id)
    {
        b.bunker.occupant = None;
        if let Some(rt) = b.building.bunker_runtime.as_mut() {
            *rt = BunkerRuntime::idle();
        }
    }
}

/// Reset the bunker runtime to empty/idle. Native zeroes the state (`+0x718`)
/// in `BuildingClass::EmptyBunker` (`0x004596C2`, `0x0045981A`), `ClearBunker`
/// (`0x0045959C`) and UpdateBunker's no-object arm (`0x00458E85`).
pub(super) fn reset_bunker_idle(substrate: &mut ObjectSubstrate, building_id: u64) {
    if let Some(b) = substrate.entities.get_mut(building_id)
        && let Some(rt) = b.building.bunker_runtime.as_mut()
    {
        *rt = BunkerRuntime::idle();
    }
}

/// The normal release's exit cell, `BuildingClass::EmptyBunker @ 0x004595C0`:
/// FNPC on g_Map (`0x004597E3`) seeded one cell west and one south of the
/// building's cell (`0x0045977E..0x00459794`). The pushes at
/// `0x0045979D..0x004597DD` are the plain shape: the occupant's `Type+0x67C`
/// SpeedType, zone -1, MovementZone Normal, 1x1, bridges allowed and a
/// zeroed target. A failed search is the zero cell, which the caller still
/// takes as the destination (`0x004597E8..0x004597FA`).
fn bunker_exit_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    building_id: u64,
    unit_id: u64,
    rules: &RuleSet,
) -> Option<(u16, u16)> {
    use crate::rules::locomotor_type::MovementZone;
    use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
    let building = entities.get(building_id)?;
    let unit = entities.get(unit_id)?;
    let speed_type = interner.object_type(unit.type_ref(), rules)?.speed_type;
    let seed = (
        i32::from((building.position.rx() as i16).wrapping_sub(1)),
        i32::from((building.position.ry() as i16).wrapping_add(1)),
    );
    Some(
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
            NearbyArgs::plain(
                PassabilityArgs {
                    speed_type,
                    required_zone_id: None,
                    movement_zone: MovementZone::Normal,
                    bridge_aware_zone: false,
                },
                NearbyFootprint::SINGLE,
            ),
        )
        .unwrap_or((0, 0)),
    )
}

/// Execute native wall-slot changes and record an observation. `up` raises the walls
/// (install), `false` drops them (teardown). The `damaged` flag picks the
/// `…Damaged` SpecialAnim variant when the building is at/below ConditionYellow
/// (`459254/4592A2/4594CF/459520/459614/459665` compare Rules+1700).
/// TEST AH,0x41 also selects the damaged variant for an unordered ratio.
pub(crate) fn emit_bunker_wall_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    bunker_wall_events: &mut crate::sim::world::gated::BunkerWallEvents,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    building_id: u64,
    up: bool,
    rules: &RuleSet,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = bunker_wall_events;
    let Some(b) = substrate.entities.get(building_id) else {
        return;
    };
    let Some(object) = interner.object_type(b.type_ref(), rules) else {
        return;
    };
    let damaged = at_or_below_condition_yellow(
        b.health.current(),
        object.strength,
        rules.general.condition_yellow,
    );
    crate::sim::world::building_anim::set_bunker_wall_slots(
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
        rules,
        building_id,
        up,
        damaged,
    );
    #[cfg(any(test, feature = "test-support"))]
    bunker_wall_events.push(crate::sim::components::BunkerWallAnimEvent {
        building_id,
        up,
        damaged,
    });
}

/// Native masked PC53/chop ratio comparison, including unordered.
fn at_or_below_condition_yellow(current: i32, strength: i32, condition_yellow: f64) -> bool {
    use crate::util::native_x87::MaskedX87Ordering::{Equal, Less, Unordered};
    matches!(
        crate::sim::combat::Health::new(current).compare_ratio(strength, condition_yellow),
        Less | Equal | Unordered
    )
}

#[cfg(test)] // shared by test groups
mod tests {
    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::combat::Health;
    use crate::sim::docking::bunker_install::BunkerRuntime;
    use crate::sim::docking::bunker_install::BunkerState;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::mission::MissionId;
    use crate::sim::world::RevealOutcome;

    pub(super) fn rules() -> RuleSet {
        rules_with("")
    }

    fn rules_with(extra: &str) -> RuleSet {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[VehicleTypes]\n0=TANK\n1=NOGUN\n2=NOTURRET\n3=HOVER\n4=NOBUNKER\n\n\
             [InfantryTypes]\n0=GI\n\n[AircraftTypes]\n\n\
             [BuildingTypes]\n0=NATBNK\n\n\
             [TANK]\nStrength=400\nArmor=heavy\nSpeed=6\nTurret=yes\nPrimary=120mm\n\n\
             [NOGUN]\nStrength=400\nArmor=heavy\nSpeed=6\nTurret=yes\n\n\
             [NOTURRET]\nStrength=400\nArmor=heavy\nSpeed=6\nPrimary=120mm\n\n\
             [HOVER]\nStrength=400\nArmor=heavy\nSpeed=6\nTurret=yes\nPrimary=120mm\n\
             SpeedType=Hover\n\n\
             [NOBUNKER]\nStrength=400\nArmor=heavy\nSpeed=6\nTurret=yes\nPrimary=120mm\n\
             Bunkerable=no\n\n\
             [GI]\nStrength=125\nSpeed=4\nTurret=yes\nPrimary=120mm\n\n\
             [NATBNK]\nStrength=1000\nArmor=heavy\nBunker=yes\n{extra}",
        )))
        .expect("rules parse")
    }

    fn spawn_bunker(
        entities: &mut EntityStore,
        interner: &mut StringInterner,
        sid: u64,
        owner: &str,
    ) {
        let owner_id = interner.intern(owner);
        let type_id = interner.intern("NATBNK");
        let mut ge = GameEntity::new_at_frame_zero_for_test(
            sid,
            10,
            10,
            0,
            0,
            owner_id,
            Health::new(1000),
            type_id,
            EntityCategory::Structure,
            0,
            5,
            false,
        );
        ge.building.bunker_runtime = Some(BunkerRuntime::idle());
        entities.insert(ge);
    }

    #[test]
    fn original_health_ratio_corpus_drives_bunker_wall_events() {
        for row in crate::sim::health_ratio_fixture::rows() {
            let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
                "[BuildingTypes]\n0=NATBNK\n[NATBNK]\nStrength={}\nBunker=yes\n",
                row.input.strength
            )))
            .unwrap();
            rules.general.condition_yellow = row.input.yellow();
            let mut sim = Simulation::new();
            spawn_bunker(&mut sim.substrate.entities, &mut sim.interner, 1, "A");
            sim.substrate
                .entities
                .get_mut(1)
                .unwrap()
                .health
                .set_for_test(row.input.current);
            for up in [false, true] {
                emit_bunker_wall_anim(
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
                    &mut sim.bunker_wall_events,
                    &mut sim.expiry_listeners,
                    &mut sim.map.resolved_terrain,
                    &sim.map.shared_cell_dummy,
                    &mut sim.map.overlay_grid,
                    &mut sim.map.smudge_grid,
                    &mut sim.dirty_cells,
                    &sim.power_states,
                    &mut sim.alpha_shapes,
                    1,
                    up,
                    &rules,
                );
                let event = sim.bunker_wall_events.last().unwrap();
                assert_eq!(event.building_id, 1);
                assert_eq!(event.up, up);
                assert_eq!(event.damaged, row.output.bunker_wall_damaged, "{row:?}");
            }
            assert_eq!(sim.bunker_wall_events.len(), 2);
        }
    }

    fn spawn_tank(
        entities: &mut EntityStore,
        interner: &mut StringInterner,
        sid: u64,
        owner: &str,
        type_name: &str,
    ) {
        spawn_tank_at(entities, interner, sid, owner, type_name, (12, 12));
    }

    fn spawn_tank_at(
        entities: &mut EntityStore,
        interner: &mut StringInterner,
        sid: u64,
        owner: &str,
        type_name: &str,
        (rx, ry): (u16, u16),
    ) {
        let owner_id = interner.intern(owner);
        let type_id = interner.intern(type_name);
        let mut ge = GameEntity::new_at_frame_zero_for_test(
            sid,
            rx,
            ry,
            0,
            0,
            owner_id,
            Health::new(400),
            type_id,
            EntityCategory::Unit,
            0,
            5,
            true,
        );
        ge.locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::for_test_kind(
                crate::rules::locomotor_type::LocomotorKind::Drive,
            ),
        );
        ge.locomotor
            .as_mut()
            .unwrap()
            .ensure_installed_track_state();
        entities.insert(ge);
    }

    /// The install's +214 clear (`0x00459315`) also drops a network game's
    /// local group slot, as it overwrites the key's value natively.
    #[test]
    fn install_clears_a_network_group_slot() {
        let mut sim = Simulation::new();
        let rules = rules();
        spawn_bunker(
            &mut sim.substrate.entities,
            &mut sim.interner,
            2,
            "Americans",
        );
        spawn_tank(
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            "Americans",
            "TANK",
        );
        sim.session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
        let owner = sim.interner.get("Americans");
        sim.session.set_current_house_for_test(owner);
        let assign = crate::sim::command::Command::AssignControlGroup {
            group: 4,
            entity_ids: vec![1],
        };
        assert!(sim.apply_command("Americans", &assign, Some(&rules)));
        assert_eq!(sim.projected_control_groups()[5], [1]);

        install_bunker_link(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.lifecycle_outputs,
            &mut sim.sound_events,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            2,
            1,
            &rules,
        );
        assert!(sim.projected_control_groups()[5].is_empty());
        assert_eq!(sim.substrate.entities.get(1).unwrap().control_group(), -1);
    }

    /// Native `0x0070FB50` (`tools/team_recruit_oracle.py`'s `tank_bunker`
    /// rows, under Unicorn): `Bunkerable=` (a vehicle's default), `Turret=`,
    /// a current weapon, a SpeedType other than Hover and no parasite, each
    /// refusing alone. An infantryman is not `Bunkerable=` by default.
    #[test]
    fn can_auto_deploy_here_admits_as_native() {
        let oracle: serde_json::Value =
            serde_json::from_str(crate::test_fixture::text("tools/team_recruit_oracle.json"))
                .unwrap();
        let mut cases = Vec::new();
        for row in oracle["tank_bunker"].as_array().unwrap() {
            let case = (row["admission"].clone(), row["admitted"] == 1);
            if !cases.contains(&case) {
                cases.push(case);
            }
        }
        assert_eq!(cases.len(), 6);
        let mut sim = Simulation::new();
        let rules = rules();
        for (id, (admission, admitted)) in (1..).zip(&cases) {
            // The fixture type with the row's one refusing input.
            let type_name = if admission["bunkerable"] == false {
                "NOBUNKER"
            } else if admission["turret"] == false {
                "NOTURRET"
            } else if admission["weapon"] == false {
                "NOGUN"
            } else if admission["speed_type"] == 3 {
                "HOVER"
            } else {
                "TANK"
            };
            spawn_tank(
                &mut sim.substrate.entities,
                &mut sim.interner,
                id,
                "Americans",
                type_name,
            );
            if admission["parasite"] == true {
                sim.substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .parasite
                    .set_eater_for_test(Some(99));
            }
            assert_eq!(
                can_auto_deploy_here(&sim.substrate.entities, &sim.interner, id, &rules),
                *admitted,
                "{admission}"
            );
        }
        spawn_tank(
            &mut sim.substrate.entities,
            &mut sim.interner,
            7,
            "Americans",
            "GI",
        );
        assert!(!can_auto_deploy_here(
            &sim.substrate.entities,
            &sim.interner,
            7,
            &rules
        ));
    }

    #[test]
    fn install_writes_both_sides_deselects_without_limbo_and_emits_up_sound() {
        let mut sim = Simulation::new();
        let rules = rules();
        spawn_bunker(
            &mut sim.substrate.entities,
            &mut sim.interner,
            2,
            "Americans",
        );
        // On level-2 ground: the cue keeps the bunker's height.
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .position
            .set_z_for_test(2);
        spawn_tank(
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            "Americans",
            "TANK",
        );
        // Native deselection preserves this live membership.
        assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));

        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .seldom
            .selection
            .set_selected_for_test(true);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .assign_object_group(4);
        install_bunker_link(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.lifecycle_outputs,
            &mut sim.sound_events,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            2,
            1,
            &rules,
        );

        let bunker = sim.substrate.entities.get(2).unwrap();
        assert_eq!(bunker.bunker.occupant(), Some(1));
        assert_eq!(
            bunker.building.bunker_runtime.unwrap().state(),
            BunkerState::Occupied
        );

        let unit = sim.substrate.entities.get(1).unwrap();
        assert_eq!(unit.bunker.link(), BunkerLink::Installed(2));
        assert!(
            unit.seldom.in_logic_vector.is_member(),
            "install leaves the unit active"
        );
        assert!(unit.lifecycle.object_alive());
        assert!(!unit.lifecycle.in_limbo());
        assert!(unit.lifecycle.cell_marked());
        assert!(!unit.seldom.selection.is_selected());
        assert_eq!(unit.object_group(), -1);
        let follow: Vec<_> = sim
            .take_lifecycle_outputs_for_test()
            .into_iter()
            .filter(|output| {
                matches!(
                    output,
                    crate::sim::world::LifecycleOutput::FollowReleased { .. }
                )
            })
            .collect();
        assert_eq!(
            follow,
            [crate::sim::world::LifecycleOutput::FollowReleased { stable_id: 1 }],
            "UpdateBunker clears membership before Deselect releases Follow"
        );
        let unit = sim.substrate.entities.get(1).unwrap();
        assert_eq!(
            unit.mission.current(),
            MissionId::from_known(MissionType::Guard)
        );

        let up: Vec<_> = sim
            .sound_events
            .iter()
            .filter_map(|e| match e {
                SimSoundEvent::BunkerWallsUp { world } => Some(*world),
                _ => None,
            })
            .collect();
        // UpdateBunker state 5 plays it at the bunker's Location
        // (`0x0045934A..0x0045936F`).
        assert_eq!(
            up,
            [crate::sim::anim_class::AnimWorldCoord {
                x: 10 * 256 + 128,
                y: 10 * 256 + 128,
                z: 208,
            }],
            "exactly one walls-up sound on install, at the bunker's Location"
        );
    }

    #[test]
    fn break_clears_both_sides_and_returns_unit() {
        let mut sim = Simulation::new();
        let rules = rules();
        spawn_bunker(
            &mut sim.substrate.entities,
            &mut sim.interner,
            2,
            "Americans",
        );
        spawn_tank(
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            "Americans",
            "TANK",
        );
        assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));
        install_bunker_link(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.lifecycle_outputs,
            &mut sim.sound_events,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            2,
            1,
            &rules,
        );

        let released = break_bunker_link(
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &sim.ares_tunnels,
            sim.session.binary_frame(),
            2,
        );
        assert_eq!(released, Some(1));
        assert_eq!(
            sim.substrate.entities.get(2).unwrap().bunker.occupant(),
            None
        );
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().bunker.link(),
            BunkerLink::None
        );
    }

    pub(super) fn installed_sim() -> Simulation {
        let mut sim = Simulation::new();
        // Clear ground with its Size, playfield and zones: the release's exit
        // search runs on the map.
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        let rules = rules();
        spawn_bunker(
            &mut sim.substrate.entities,
            &mut sim.interner,
            2,
            "Americans",
        );
        spawn_tank(
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            "Americans",
            "TANK",
        );
        assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));
        install_bunker_link(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.lifecycle_outputs,
            &mut sim.sound_events,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            2,
            1,
            &rules,
        );
        sim.sound_events.clear_for_test(); // drop the install up-sound; assert on down events
        sim
    }

    /// `BuildingClass::ReceiveDamage` NowDead (`0x004424A2..0x004424EA`):
    /// the dying bunker drops its tank from the saved contacts and releases
    /// it (`0x004593A0`) before the C4 loop at `0x00442511`. The tank sits
    /// on the bunker, so it would otherwise take Strength*10 C4 and die.
    #[test]
    fn a_destroyed_bunker_releases_its_tank_before_the_contact_c4() {
        use crate::sim::combat::{
            EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags, world_receiver,
        };
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        let rules = rules_with(
            "[CombatDamage]\nC4Warhead=C4\n[Warheads]\n0=C4\n\
             [C4]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        spawn_bunker(
            &mut sim.substrate.entities,
            &mut sim.interner,
            2,
            "Americans",
        );
        spawn_tank_at(
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            "Americans",
            "TANK",
            (10, 10),
        );
        assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));
        install_bunker_link(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.lifecycle_outputs,
            &mut sim.sound_events,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            2,
            1,
            &rules,
        );
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .seldom
            .radio_contacts
            .insert(1);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .seldom
            .radio_contacts
            .insert(2);
        let event = EntityDamageEvent::direct_receiver(
            2,
            2000,
            0,
            RAD_NO_ATTACKER,
            None,
            sim.interner.intern("C4"),
            ReceiverCallFlags {
                ignore_defenses: true,
                arg6: true,
            },
        );
        world_receiver::commit_entities(
            &mut sim,
            &mut world_receiver::ReceiverRun::default(),
            &[event],
            None,
            &rules,
            Some(crate::sim::tiberium::test_support::overlay_registry()),
            &mut Vec::new(),
        );
        assert!(
            !sim.substrate
                .entities
                .get(2)
                .unwrap()
                .lifecycle
                .object_alive()
        );
        let tank = sim.substrate.entities.get(1).unwrap();
        assert!(tank.lifecycle.object_alive(), "the bunkered tank survives");
        assert_eq!(tank.health.current(), 400);
        assert_eq!(tank.bunker.link(), BunkerLink::None);
    }

    /// Issue #3687. `Apply_area_damage` (`0x00489280`) collects the impact
    /// cell's residents in `CellClass::AddContent` (`0x0047E8A0`) list order —
    /// buildings are appended, so the installed tank precedes the bunker — and
    /// dispatches in that order (`0x00489ABC` per record). The tank's receiver
    /// therefore runs first, and `TechnoClass::ReceiveDamage` (`0x00701900`)
    /// takes the installed non-Building arm (`0x00701BB6..0x00701BF3`): a
    /// warhead without `PenetratesBunker` (retail V3HE, GrandCannonWH) is
    /// nullified. The bunker's record then kills the building, whose NowDead
    /// releases the tank (`0x004424A2..0x004424EA` → `0x004593A0`) before its
    /// C4 loop.
    #[test]
    fn a_splash_killing_the_bunker_leaves_the_installed_tank_alive() {
        use crate::sim::combat::{combat_aoe, world_receiver};
        use crate::sim::projectile::ProjectileCoord;

        let rules = rules_with(
            "[CombatDamage]\nC4Warhead=C4\n[Warheads]\n0=C4\n1=SPLASH\n\
             [C4]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [SPLASH]\nCellSpread=.9\nPercentAtMax=1\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        spawn_bunker(
            &mut sim.substrate.entities,
            &mut sim.interner,
            2,
            "Americans",
        );
        // On the bunker's cell, like the C4 release test: the splash must
        // collect both residents of that cell.
        spawn_tank_at(
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            "Americans",
            "TANK",
            (10, 10),
        );
        assert!(matches!(sim.reveal(2), RevealOutcome::Revealed { .. }));
        assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));
        install_bunker_link(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.lifecycle_outputs,
            &mut sim.sound_events,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            2,
            1,
            &rules,
        );

        let warhead = rules.warhead("SPLASH").unwrap();
        let warhead_ref = sim.interner.intern("SPLASH");
        // A ballistic V3 impact lands on the target cell's centre.
        let impact = ProjectileCoord::new(10 * 256 + 128, 10 * 256 + 128, 0);
        let (rx, ry, sub_x, sub_y, z_leptons) =
            crate::sim::combat::detonation_anim::projectile_impact_cell(impact);
        let area = world_receiver::collect_area(
            &mut sim,
            &rules,
            None,
            (rx, ry),
            2000,
            warhead,
            true,
            (0, None, warhead_ref),
            Some(combat_aoe::AoEAirImpact {
                sub_x,
                sub_y,
                z_leptons,
            }),
            z_leptons.div_euclid(crate::util::lepton::LEPTONS_PER_LEVEL as i32),
            &mut crate::sim::world::FrameEffects::default(),
        );
        // Native cell-list order: the prepended tank's record precedes the
        // bunker's, so the live receiver gate sees an intact link.
        assert!(
            matches!(
                area.receivers.first(),
                Some(combat_aoe::AreaDamageReceiver::Entity(event)) if event.target_id == 1
            ),
            "the tank's record dispatches first: {:?}",
            area.receivers
        );
        let mut run = world_receiver::ReceiverRun::default();
        let _ = world_receiver::commit_area_with_dispatch(
            &mut sim,
            &mut run,
            &area.receivers,
            &rules,
            None,
            &mut Vec::new(),
        );

        assert!(
            !sim.substrate
                .entities
                .get(2)
                .unwrap()
                .lifecycle
                .object_alive(),
            "the bunker dies to the splash"
        );
        let tank = sim.substrate.entities.get(1).unwrap();
        assert!(tank.lifecycle.object_alive(), "the installed tank survives");
        assert_eq!(
            tank.health.current(),
            400,
            "the gate nullified, not reduced"
        );
        assert_eq!(tank.bunker.link(), BunkerLink::None, "ejected alive");
    }

    /// Issue #3687 against the retail flow. Retail NATBNK is `Foundation=2x2`
    /// and its target coordinate is the foundation centre (`GetCoords`
    /// `0x00447AC0`) — the installed tank's own cell — so the native sweep
    /// (`OFFSET_TABLE`, offset (0,0) first, `0x00489592..0x004895A9`) collects
    /// the tank's prepended record before any bunker-only foundation cell
    /// record. The live gate (`0x00701BB6..0x00701BF3`) nullifies the V3-class splash;
    /// the bunker's records then kill the building, whose NowDead releases
    /// the tank (`0x004424A2..0x004424EA` → `0x004593A0`) before its C4 loop.
    #[test]
    fn retail_bunker_splash_at_the_target_coord_leaves_the_installed_tank_alive() {
        use crate::sim::combat::{combat_aoe, world_receiver};
        use crate::sim::command::{Command, CommandEnvelope};
        use crate::sim::movement::ground_pose::object_center_xy;
        use crate::sim::projectile::ProjectileCoord;

        let Some(mut rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
        else {
            return;
        };
        let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
        let wall_names = ["NATBNK_A", "NATBNK_B", "NATBNK_AD", "NATBNK_BD"].map(str::to_owned);
        assert_eq!(
            rules.bind_anim_class_assets(&wall_names, &assets, "TEM", "TEMPERATE"),
            0
        );
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4594_70);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        sim.set_input_delay_ticks(0);
        sim.session.set_binary_frame_for_test(1);
        let bunker = sim
            .spawn_object("NATBNK", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let tank = sim
            .spawn_object("LTNK", "Americans", 6, 10, 0, &rules)
            .unwrap();
        let owner = sim.interner.intern("Americans");
        sim.queue_command(CommandEnvelope::new(
            owner,
            sim.session.tick() + 1,
            Command::clicked_mission(
                tank,
                crate::sim::mission::MissionType::Enter,
                crate::sim::combat::TargetKind::Entity(bunker),
            ),
        ));
        for _ in 0..600 {
            let commands = sim.take_due_commands();
            let grid = crate::sim::world::path_grid_snapshot(&sim.map.path_grid);
            sim.advance_tick(&commands, Some(&rules), grid.as_deref(), None, 33);
            if sim
                .substrate
                .entities
                .get(bunker)
                .unwrap()
                .building
                .bunker_runtime
                .as_ref()
                .unwrap()
                .state()
                == crate::sim::docking::bunker_install::BunkerState::Occupied
            {
                break;
            }
        }
        assert_eq!(
            sim.substrate
                .entities
                .get(bunker)
                .unwrap()
                .building
                .bunker_runtime
                .as_ref()
                .unwrap()
                .state(),
            crate::sim::docking::bunker_install::BunkerState::Occupied,
            "install completed"
        );
        assert_eq!(
            sim.substrate.entities.get(tank).unwrap().bunker.link(),
            BunkerLink::Installed(bunker)
        );
        // The rival-arena drive can leave fixture damage; only the splash's
        // own delta is asserted.
        let tank_hp_before = sim.substrate.entities.get(tank).unwrap().health.current();

        // The shot's impact: the bunker's target coordinate.
        let impact = {
            let bunker_entity = sim.substrate.entities.get(bunker).unwrap().clone();
            let center = object_center_xy(&bunker_entity);
            ProjectileCoord::new(center[0], center[1], 0)
        };
        let warhead = rules.warhead("V3WH").unwrap();
        let warhead_ref = sim.interner.intern("V3WH");
        let (rx, ry, sub_x, sub_y, z_leptons) =
            crate::sim::combat::detonation_anim::projectile_impact_cell(impact);
        let area = world_receiver::collect_area(
            &mut sim,
            &rules,
            None,
            (rx, ry),
            2000,
            warhead,
            true,
            (0, None, warhead_ref),
            Some(combat_aoe::AoEAirImpact {
                sub_x,
                sub_y,
                z_leptons,
            }),
            z_leptons.div_euclid(crate::util::lepton::LEPTONS_PER_LEVEL as i32),
            &mut crate::sim::world::FrameEffects::default(),
        );
        // The impact cell is the tank's own foundation-centre cell, so its
        // prepended record precedes every bunker record of the transaction.
        assert!(
            matches!(
                area.receivers.first(),
                Some(combat_aoe::AreaDamageReceiver::Entity(event)) if event.target_id == tank
            ),
            "the tank's record dispatches first: {:?}",
            area.receivers
        );
        let mut run = world_receiver::ReceiverRun::default();
        let _ = world_receiver::commit_area_with_dispatch(
            &mut sim,
            &mut run,
            &area.receivers,
            &rules,
            None,
            &mut Vec::new(),
        );

        assert!(
            !sim.substrate
                .entities
                .get(bunker)
                .unwrap()
                .lifecycle
                .object_alive(),
            "the bunker dies to the splash"
        );
        let tank_after = sim.substrate.entities.get(tank).unwrap();
        assert!(
            tank_after.lifecycle.object_alive(),
            "the installed tank survives the splash"
        );
        assert_eq!(
            tank_after.health.current(),
            tank_hp_before,
            "the gate nullified the tank's record"
        );
        assert_eq!(
            tank_after.bunker.link(),
            BunkerLink::None,
            "ejected when the bunker died"
        );
    }

    /// The gate's inverse arm through the same splash: a warhead with
    /// `PenetratesBunker=yes` (retail `[Super]`, the Issue #2231 killer)
    /// skips the installed non-Building arm to `0x00701BF6` and kills the
    /// tank. The tank's own record dispatches first, so its kill instant
    /// (`0x00737D97` → `ClearBunker @ 0x00459470`) empties the building's
    /// occupant before the bunker's record reads it live (`0x00701900`): an
    /// empty bunker is an ordinary receiver and takes the same splash.
    #[test]
    fn a_penetrating_splash_kills_the_installed_tank_then_the_bunker() {
        use crate::sim::combat::{combat_aoe, world_receiver};
        use crate::sim::projectile::ProjectileCoord;

        let rules = rules_with(
            "[CombatDamage]\nC4Warhead=C4\n[Warheads]\n0=C4\n1=PENETRATOR\n\
             [C4]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [PENETRATOR]\nCellSpread=.9\nPercentAtMax=1\nPenetratesBunker=yes\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        spawn_bunker(
            &mut sim.substrate.entities,
            &mut sim.interner,
            2,
            "Americans",
        );
        spawn_tank_at(
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            "Americans",
            "TANK",
            (10, 10),
        );
        assert!(matches!(sim.reveal(2), RevealOutcome::Revealed { .. }));
        assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));
        install_bunker_link(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.lifecycle_outputs,
            &mut sim.sound_events,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            2,
            1,
            &rules,
        );

        let warhead = rules.warhead("PENETRATOR").unwrap();
        let warhead_ref = sim.interner.intern("PENETRATOR");
        let impact = ProjectileCoord::new(10 * 256 + 128, 10 * 256 + 128, 0);
        let (rx, ry, sub_x, sub_y, z_leptons) =
            crate::sim::combat::detonation_anim::projectile_impact_cell(impact);
        let area = world_receiver::collect_area(
            &mut sim,
            &rules,
            None,
            (rx, ry),
            2000,
            warhead,
            true,
            (0, None, warhead_ref),
            Some(combat_aoe::AoEAirImpact {
                sub_x,
                sub_y,
                z_leptons,
            }),
            z_leptons.div_euclid(crate::util::lepton::LEPTONS_PER_LEVEL as i32),
            &mut crate::sim::world::FrameEffects::default(),
        );
        let mut run = world_receiver::ReceiverRun::default();
        let _ = world_receiver::commit_area_with_dispatch(
            &mut sim,
            &mut run,
            &area.receivers,
            &rules,
            None,
            &mut Vec::new(),
        );

        let tank = sim.substrate.entities.get(1).unwrap();
        assert!(
            !tank.lifecycle.object_alive(),
            "the penetrating splash kills the installed tank"
        );
        assert_eq!(
            tank.bunker.link(),
            BunkerLink::None,
            "the kill instant cleared the tank's link"
        );
        let bunker = sim.substrate.entities.get(2).unwrap();
        assert!(
            !bunker.lifecycle.object_alive(),
            "the bunker's record read the emptied occupant and took the splash"
        );
        assert_eq!(
            bunker.bunker.occupant(),
            None,
            "occupant cleared at the kill"
        );
    }

    /// Techno Assign_Target's bunker redirect (`0x006FCE4B..0x006FCEB5`): a
    /// bunkered tank becomes its bunker for an airstrike owner or an
    /// IsLocomotor weapon 0, not for an ordinary gun; the receiver itself
    /// becomes the Cell under it (`0x006FCEB8`).
    #[test]
    fn assign_target_redirects_a_bunkered_tank_to_its_bunker() {
        use crate::sim::combat::TargetKind;
        use crate::sim::mission::concrete_effects::assign_target_stored;
        let mut sim = installed_sim();
        let rules = rules();
        spawn_tank(
            &mut sim.substrate.entities,
            &mut sim.interner,
            3,
            "Russians",
            "TANK",
        );
        spawn_tank(
            &mut sim.substrate.entities,
            &mut sim.interner,
            4,
            "Russians",
            "MAGNET",
        );
        let magnet_rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=MAGNET\n\n[InfantryTypes]\n\n[AircraftTypes]\n\n\
             [BuildingTypes]\n\n[MAGNET]\nStrength=400\nPrimary=MagBeam\n\n\
             [WeaponTypes]\n0=MagBeam\n\n[MagBeam]\nDamage=1\nRange=5\nWarhead=Mag\n\n\
             [Warheads]\n0=Mag\n\n[Mag]\nIsLocomotor=yes\n",
        ))
        .unwrap();
        let tank = Some(TargetKind::Entity(1));
        let stored = |sim: &Simulation, receiver, rules| {
            assign_target_stored(
                &sim.substrate.entities,
                sim.terrain_objects.objects(),
                receiver,
                tank,
                Some((rules, &sim.interner)),
            )
        };
        assert_eq!(stored(&sim, 3, &rules), tank);
        assert_eq!(stored(&sim, 4, &magnet_rules), Some(TargetKind::Entity(2)));
        sim.substrate
            .entities
            .get_mut(3)
            .unwrap()
            .seldom
            .airstrike
            .set_test_link(Some(3));
        assert_eq!(stored(&sim, 3, &rules), Some(TargetKind::Entity(2)));
        let own = assign_target_stored(
            &sim.substrate.entities,
            sim.terrain_objects.objects(),
            3,
            Some(TargetKind::Entity(3)),
            None,
        );
        assert_eq!(own, Some(TargetKind::Cell(12, 12)));
        // The same-target test compares the request, so asking for the tank
        // again while the bunker is held stores the bunker again.
        for _ in 0..2 {
            let held = stored(&sim, 3, &rules);
            let receiver = sim.substrate.entities.get_mut(3).unwrap();
            crate::sim::mission::concrete_effects::represented_assign_target_admitted(
                receiver,
                tank,
                held,
                rules.ares_form(),
                rules.npatch_fixes(),
            );
            assert_eq!(receiver.attack_target.target(), Some(TargetKind::Entity(2)));
        }
        // An object only approaching its bunker (no +0x2E4) is not redirected.
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .bunker
            .set_bunker_link_for_test(BunkerLink::None);
        assert_eq!(stored(&sim, 3, &rules), tank);
    }

    fn down_sounds(sounds: &FrameChannel<SimSoundEvent>) -> usize {
        sounds
            .iter()
            .filter(|e| matches!(e, SimSoundEvent::BunkerWallsDown { .. }))
            .count()
    }

    #[test]
    fn release_normal_forces_without_teleporting_queues_move_and_plays_down_sound() {
        let mut sim = installed_sim();
        release_normal(
            &mut sim,
            2,
            &rules(),
            &mut crate::sim::world::FrameEffects::default(),
        );
        let unit = sim.substrate.entities.get(1).unwrap();
        assert_eq!(unit.bunker.link(), BunkerLink::None);
        assert!(unit.seldom.in_logic_vector.is_member(), "unit revealed");
        assert!(unit.lifecycle.object_alive());
        assert!(!unit.lifecycle.in_limbo());
        assert!(unit.lifecycle.cell_marked());
        assert_eq!((unit.position.rx(), unit.position.ry()), (12, 12));
        // FNPC's seed, one cell west and south of the bunker, is clear and
        // supplies NavCom; Force moves later.
        assert_eq!(
            unit.navigation.nav_com(),
            Some(crate::sim::components::NavTargetRef::cell(9, 11))
        );
        assert_eq!(
            unit.locomotor
                .as_ref()
                .and_then(|loco| loco.selected_drive_runtime())
                .and_then(|runtime| runtime.retained())
                .unwrap()
                .track()
                .turn_index(),
            0x47
        );
        // Release queues Move (the host's Ready→Commence promotes it next pass).
        assert_eq!(
            unit.mission.queued(),
            MissionId::from_known(MissionType::Move)
        );
        assert_eq!(
            sim.substrate.entities.get(2).unwrap().bunker.occupant(),
            None
        );
        assert_eq!(
            down_sounds(&sim.sound_events),
            1,
            "one walls-down on normal eject"
        );
    }

    /// `EmptyBunker`'s exit search is FNPC (`0x004597E3`): CellRect passability
    /// reads the live raw occupation byte with both ignore flags clear
    /// (`0x0056E854`, `0x0056E856`), so a raw bit no object list shows still
    /// blocks a cell. With the seed and seven of its eight first-ring cells
    /// marked, the one clear ring cell is the exit.
    #[test]
    fn release_normal_exit_skips_raw_occupied_cells_around_the_seed() {
        let mut sim = installed_sim();
        let seed = (9u16, 11u16);
        let exit = (10u16, 12u16);
        for dx in -1i32..=1 {
            for dy in -1i32..=1 {
                let cell = (
                    (i32::from(seed.0) + dx) as u16,
                    (i32::from(seed.1) + dy) as u16,
                );
                if cell != exit {
                    sim.substrate
                        .raw_cell_occupation
                        .mark_ground(cell.0, cell.1, 0x01);
                }
            }
        }
        release_normal(
            &mut sim,
            2,
            &rules(),
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().navigation.nav_com(),
            Some(crate::sim::components::NavTargetRef::cell(exit.0, exit.1))
        );
    }

    #[test]
    fn release_sell_destroy_forces_without_reposition_no_move_no_sound() {
        let mut sim = installed_sim();
        release_sell_destroy(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &sim.houses,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            sim.map.overlay_grid.as_ref(),
            &sim.ares_tunnels,
            sim.session.binary_frame(),
            2,
            &rules(),
        );
        let unit = sim.substrate.entities.get(1).unwrap();
        assert_eq!(unit.bunker.link(), BunkerLink::None);
        assert!(
            unit.seldom.in_logic_vector.is_member(),
            "unit remains active"
        );
        assert!(unit.lifecycle.object_alive());
        assert!(!unit.lifecycle.in_limbo());
        assert!(unit.lifecycle.cell_marked());
        assert_eq!((unit.position.rx(), unit.position.ry()), (12, 12));
        assert_eq!(unit.body_facing.destination(), 0);
        assert_eq!(
            unit.locomotor
                .as_ref()
                .and_then(|loco| loco.selected_drive_runtime())
                .and_then(|runtime| runtime.retained())
                .unwrap()
                .track()
                .turn_index(),
            0x47
        );
        assert_eq!(
            unit.mission.current(),
            MissionId::from_known(MissionType::Guard),
            "no Move order"
        );
        assert_eq!(down_sounds(&sim.sound_events), 0, "sell teardown is silent");
    }

    #[test]
    fn clear_bunker_plays_down_sound_but_does_not_reposition() {
        let mut sim = installed_sim();
        clear_bunker(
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
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.bunker_wall_events,
            &sim.houses,
            &mut sim.expiry_listeners,
            &mut sim.map,
            &mut sim.dirty_cells,
            &sim.power_states,
            &sim.ares_tunnels,
            &mut sim.alpha_shapes,
            2,
            &rules(),
        );
        let unit = sim.substrate.entities.get(1).unwrap();
        assert_eq!(unit.bunker.link(), BunkerLink::None);
        assert!(
            unit.seldom.in_logic_vector.is_member(),
            "clear preserves live membership"
        );
        assert!(unit.lifecycle.object_alive());
        assert!(!unit.lifecycle.in_limbo());
        assert!(unit.lifecycle.cell_marked());
        assert_eq!(
            (unit.position.rx(), unit.position.ry()),
            (12, 12),
            "not repositioned"
        );
        assert_eq!(down_sounds(&sim.sound_events), 1, "one walls-down on clear");
        assert_eq!(
            sim.substrate.entities.get(2).unwrap().bunker.occupant(),
            None
        );
    }

    #[test]
    fn despawn_safety_net_clears_surviving_side() {
        // Building despawns → the occupant unit's link is cleared.
        let mut sim = installed_sim();
        break_links_on_despawn(&mut sim.substrate, 2);
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().bunker.link(),
            BunkerLink::None
        );

        // Unit despawns → the surviving building's back-pointer is cleared.
        let mut sim = installed_sim();
        break_links_on_despawn(&mut sim.substrate, 1);
        assert_eq!(
            sim.substrate.entities.get(2).unwrap().bunker.occupant(),
            None
        );
    }

    #[test]
    fn uninit_bunker_clears_occupant_back_link() {
        // The despawn safety net runs inside uninit.
        let mut sim = installed_sim();
        sim.uninit(2);
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().bunker.link(),
            BunkerLink::None
        );
    }

    fn down_anim_events(bunker_wall_events: &BunkerWallEvents) -> usize {
        bunker_wall_events.iter().filter(|e| !e.up).count()
    }

    #[test]
    fn release_normal_emits_one_walls_down_anim_event() {
        let mut sim = installed_sim();
        sim.bunker_wall_events.clear();
        release_normal(
            &mut sim,
            2,
            &rules(),
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            down_anim_events(&sim.bunker_wall_events),
            1,
            "one walls-down anim on normal eject"
        );
        let ev = sim.bunker_wall_events.iter().find(|e| !e.up).unwrap();
        assert_eq!(ev.building_id, 2);
        assert!(
            !ev.damaged,
            "full-health bunker uses the non-damaged variant"
        );
    }

    #[test]
    fn clear_bunker_emits_one_walls_down_anim_event() {
        let mut sim = installed_sim();
        sim.bunker_wall_events.clear();
        clear_bunker(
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
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.bunker_wall_events,
            &sim.houses,
            &mut sim.expiry_listeners,
            &mut sim.map,
            &mut sim.dirty_cells,
            &sim.power_states,
            &sim.ares_tunnels,
            &mut sim.alpha_shapes,
            2,
            &rules(),
        );
        assert_eq!(
            down_anim_events(&sim.bunker_wall_events),
            1,
            "one walls-down anim on clear"
        );
    }

    #[test]
    fn release_sell_destroy_emits_no_anim_event() {
        let mut sim = installed_sim();
        sim.bunker_wall_events.clear();
        release_sell_destroy(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &sim.houses,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            sim.map.overlay_grid.as_ref(),
            &sim.ares_tunnels,
            sim.session.binary_frame(),
            2,
            &rules(),
        );
        assert!(
            sim.bunker_wall_events.is_empty(),
            "sell/destroy teardown emits no wall anim (UndockUnit)"
        );
    }

    #[test]
    fn walls_down_damaged_flag_set_below_condition_yellow() {
        let mut sim = installed_sim();
        sim.bunker_wall_events.clear();
        // Between native ConditionRed25% and ConditionYellow50%: walls use yellow.
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .health
            .set_for_test(400);
        release_normal(
            &mut sim,
            2,
            &rules(),
            &mut crate::sim::world::FrameEffects::default(),
        );
        let ev = sim.bunker_wall_events.iter().find(|e| !e.up).unwrap();
        assert!(
            ev.damaged,
            "below-ConditionYellow bunker selects the damaged variant"
        );
    }

    #[test]
    fn sell_occupied_bunker_starts_release_track_without_teleport() {
        let mut rules = rules();
        rules.set_buildup_control_for_test("NATBNK", [0, 25, 2]);
        let mut sim = installed_sim();
        assert!(crate::sim::production::sell_building_now_for_test(
            &mut sim, &rules, 2
        ));
        let unit = sim.substrate.entities.get(1).unwrap();
        assert_eq!(unit.bunker.link(), BunkerLink::None);
        assert!(
            unit.seldom.in_logic_vector.is_member(),
            "occupant remains active after sell"
        );
        assert_eq!((unit.position.rx(), unit.position.ry()), (12, 12));
        assert_eq!(
            unit.locomotor
                .as_ref()
                .and_then(|loco| loco.selected_drive_runtime())
                .and_then(|runtime| runtime.retained())
                .unwrap()
                .track()
                .turn_index(),
            0x47
        );
        assert_eq!(
            down_sounds(&sim.sound_events),
            0,
            "sell is silent (UndockUnit)"
        );
    }
}

#[cfg(test)] // shared by test groups
#[path = "bunker_release_tests.rs"]
mod release_tests;

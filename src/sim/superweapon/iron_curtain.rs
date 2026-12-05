//! The Iron Curtain's launch: `SuperClass::Launch @ 0x006CC390` case 1
//! (`0x006CCE64..0x006CD06F`).
//!
//! A charged Super (`+0x6F`) builds `[General] IronCurtainInvokeAnim=` 5
//! leptons over the cell's deck coordinate (`0x006CCE76..0x006CCF09`), plays
//! `EVA_IronCurtainActivated` (`0x006CCF21`) and raises a type-13 radar event
//! at the cell (`0x006CCF2F`). It then walks the 3x3 block around the cell in
//! the offset table's order ([`native_cells_3x3`]). Each cell gives its bridge
//! list (`+0xE8`) when it carries the bridge flag (`+0x140 & 0x100`), else its
//! ground list (`+0xE4`). Every object on it gets its IronCurtain (vt+0x154)
//! with `[CombatDamage] IronCurtainDuration=` (`Rules+0xFE8`), the Super's
//! house and 0, except a Foot under the Chronosphere's warp latch (`+0x27C`,
//! `0x006CCFF8..0x006CD006`). The next object is read after the call (`+0x30`,
//! `0x006CD025`).
//!
//! The overrides:
//! - InfantryClass's (`0x00522600`) deals the type's Strength as damage.
//! - FootClass's (`0x004DEAE0`, Units and Aircraft) does the same for an
//!   Organic type. For any other, it forces a parasite off, clears the
//!   paralysis timer and curtains.
//! - BuildingClass's (`0x00457C90`) defuses a planted C4, then curtains.
//! - The curtain itself is TechnoClass's (`0x0070E2B0`, [`techno_iron_curtain`]).
//! - Terrain objects take ObjectClass's no-op (`0x00426460`, `RET 0xC`). VERA's
//!   object lists hold no terrain.
//!
//! The local player's tail (`0x006CD03B..0x006CD060`) clears the selected
//! Super and drops the queued `EVA_IronCurtainReady` line; the app does both
//! from the launch event.
//!
//! Evidence: `tools/superweapon_oracle.py` sections `iron_curtain_launch` and
//! `curtain_overrides` (Unicorn on gamemd.exe: case 1 and the Infantry and
//! Foot overrides), replayed in `iron_curtain_tests.rs`. BuildingClass's
//! override is read from its instructions, not executed: with a C4 planted
//! (`+0x6DF`) it clears that byte and `+0x540` and restarts the C4 timer
//! (`+0x528`) at the frame with no time; Rust:
//! `world_orders_c4_tests::c4_iron_curtain_application_cancels_pending_detonation`.
//!
//! RESIDUALS:
//! - A null `IronCurtainInvokeAnim=` hands AnimClass a null type natively;
//!   VERA constructs nothing. Retail sets `IRONBLST`.
//! TAction109 (`0x006E36E0`) shares the receiver overrides below, but its
//! ground-only cell-spread walk, null house and unraised invoke animation
//! differ from SuperClass::Launch; see [`trigger_iron_curtain_at_waypoint`].
//!
//! Ledger:
//! - Scenario draws: the invoke anim constructor's own, and those of the
//!   receiver for each infantry or Organic hit.
//! - Timer writes: each curtain (`TechnoClass+0x18C`), a Foot's paralysis
//!   timer (`+0x6A0`), an eaten Foot's parasite suppression
//!   (`ParasiteClass+0x2C`) and a planted building's C4 timer (`+0x528`).
//! - Detach calls: ExitUnit (`0x0062A4A0`) of the parasite eating a Foot.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on rules/, sim/superweapon/{invulnerability,cell_grid},
//!   sim/combat, sim/radar, sim/game_entity, sim/world.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

#[cfg(all(test, tests_sim_superweapon))]
#[path = "iron_curtain_tests.rs"]
mod tests;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::combat::EntityDamageEvent;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::projectile::ProjectileStore;
use crate::sim::radar::{RadarEventRequest, RadarEventType};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::cell_grid::{live_successor, native_cells_3x3, selected_cell_list};
use crate::sim::superweapon::invulnerability::{InvulnKind, techno_iron_curtain};
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUp;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::{SimSoundEvent, Simulation};

/// What [`launch`] called, in the oracle's terms (observation only).
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Observed {
    /// An object's IronCurtain (vt+0x154), from the list of the cell the walk
    /// asked for.
    Curtain((i16, i16), u64),
    /// An override's ReceiveDamage (vt+0x16C).
    ReceiveDamage(EntityDamageEvent),
    /// FootClass's forced release of the parasite this eater holds.
    ExitUnit(u64),
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Observation only: what [`launch`] called on this thread while a test
    /// holds `Some`.
    static OBSERVED: std::cell::RefCell<Option<Vec<Observed>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
fn observe(call: Observed) {
    OBSERVED.with(|log| {
        if let Some(log) = log.borrow_mut().as_mut() {
            log.push(call);
        }
    });
}

/// Cursor for `SuperClass::Launch` case 1's 3x3 cell walk
/// ([`begin_launch`], [`step_launch`], [`finish_launch`]).
#[must_use = "drive with step_launch + apply_call_follow_ups, then finish_launch"]
pub(super) struct IronCurtainWalk {
    owner: InternedId,
    target_rx: u16,
    target_ry: u16,
    cells: Vec<(i16, i16)>,
    cell_index: usize,
    /// `(raw_xy, selected_cell, layer, entity_id, advance_from_id)`.
    active: Option<((i16, i16), (u16, u16), MovementLayer, u64, bool)>,
    curtained: usize,
}

/// Test composite for [`begin_launch`] + [`step_launch`] + [`finish_launch`]
/// (production DRAIN: `superweapon::fire::launch`).
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn launch(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    target_rx: u16,
    target_ry: u16,
    sw_type: InternedId,
    frame_effects: &mut crate::sim::world::FrameEffects<'_>,
) -> bool {
    let Some(mut walk) = begin_launch(
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &sim.object_placement_scope,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.map,
        &mut sim.dirty_cells,
        &sim.super_weapons,
        &mut sim.alpha_shapes,
        rules,
        owner,
        target_rx,
        target_ry,
        sw_type,
    ) else {
        return false;
    };
    while step_launch(
        &mut sim.substrate,
        &mut sim.interner,
        &sim.map,
        sim.session.binary_frame(),
        &mut walk,
        rules,
    ) {
        sim.apply_call_follow_ups(rules, frame_effects);
    }
    finish_launch(&sim.interner, walk);
    true
}

/// Launch case 1's opening for `owner`'s Super of type `sw_type` at
/// `(target_rx, target_ry)`: checks charge, spawns the invoke anim, emits the
/// launch/radar cues, and returns the 3x3 walk cursor for [`step_launch`].
pub(super) fn begin_launch(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    super_weapons: &SuperWeapons,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    owner: InternedId,
    target_rx: u16,
    target_ry: u16,
    sw_type: InternedId,
) -> Option<IronCurtainWalk> {
    if !super::is_charged(super_weapons, owner, sw_type) {
        return None;
    }
    super::spawn_cell_anim(
        object_placement_scope.depth(),
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        &mut map.resolved_terrain,
        &map.shared_cell_dummy,
        &mut map.overlay_grid,
        &mut map.smudge_grid,
        dirty_cells,
        alpha_shapes,
        rules,
        &rules.general.iron_curtain_invoke_anim,
        target_rx,
        target_ry,
    );
    // This case plays no positional cue: the target cell's centre, with no
    // Map lookup (a lookup off the map would stamp the shared Dummy).
    let world = crate::sim::components::DriveCoord::cell(target_rx, target_ry, 0).into();
    sounds.emit(SimSoundEvent::SuperWeaponLaunched {
        owner,
        sw_type,
        world,
    });
    sounds.emit(SimSoundEvent::RadarEvent {
        radar: RadarEventRequest::new(RadarEventType::ImpactSilent, target_rx, target_ry),
    });
    Some(IronCurtainWalk {
        owner,
        target_rx,
        target_ry,
        cells: native_cells_3x3(target_rx, target_ry).collect(),
        cell_index: 0,
        active: None,
        curtained: 0,
    })
}

/// Advance `walk` to the next unlatched Techno, run [`curtain_object`], and
/// return `true` so the caller drains follow-ups before [`live_successor`]
/// reads the next occupant. Returns `false` once all 9 cells finish.
pub(super) fn step_launch(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    map: &WorldMap,
    binary_frame: u32,
    walk: &mut IronCurtainWalk,
    rules: &RuleSet,
) -> bool {
    loop {
        if let Some((xy, cell, layer, id, advance)) = walk.active {
            if advance {
                walk.active =
                    live_successor(&substrate.occupancy, &substrate.entities, id, cell, layer)
                        .map(|next| (xy, cell, layer, next, false));
                continue;
            }
            if let Some(category) = substrate
                .entities
                .get(id)
                .filter(|entity| !entity.chrono_warp_latch())
                .map(|entity| entity.category())
            {
                #[cfg(any(test, feature = "test-support"))]
                observe(Observed::Curtain(xy, id));
                curtain_object(
                    substrate,
                    interner,
                    binary_frame,
                    rules,
                    id,
                    category,
                    Some(walk.owner),
                    rules.general.iron_curtain_duration,
                );
                walk.curtained += 1;
                walk.active = Some((xy, cell, layer, id, true));
                return true;
            }
            walk.active =
                live_successor(&substrate.occupancy, &substrate.entities, id, cell, layer)
                    .map(|next| (xy, cell, layer, next, false));
            continue;
        }
        let Some(&(x, y)) = walk.cells.get(walk.cell_index) else {
            return false;
        };
        walk.cell_index += 1;
        let Some(((rx, ry), layer)) =
            selected_cell_list(map.resolved_terrain.as_ref(), &map.shared_cell_dummy, x, y)
        else {
            continue;
        };
        walk.active = substrate
            .occupancy
            .get(rx, ry)
            .and_then(|cell| cell.first_on_layer(layer))
            .map(|first| ((x, y), (rx, ry), layer, first, false));
    }
}

/// Log completion of an [`IronCurtainWalk`].
pub(super) fn finish_launch(interner: &StringInterner, walk: IronCurtainWalk) {
    log::info!(
        "IronCurtain launched at ({}, {}) by '{}', {} objects called",
        walk.target_rx,
        walk.target_ry,
        interner.resolve(walk.owner),
        walk.curtained
    );
}

impl Simulation {
    /// TAction109's call of [`trigger_iron_curtain_at_waypoint`] (case 109 of
    /// `execute_live_trigger_action`), out of line: its owners would widen
    /// the action executor's frame, which the 2 MB Tag chain test bounds in
    /// unoptimized builds.
    #[inline(never)]
    pub(crate) fn trigger_iron_curtain_at_waypoint(
        &mut self,
        rules: &RuleSet,
        waypoint: i32,
    ) -> bool {
        trigger_iron_curtain_at_waypoint(
            &mut self.substrate,
            &mut self.interner,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.map,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            rules,
            waypoint,
        )
    }
}

/// Execute109 -> IronCurtainAtWP6E36E0..6E37E4 (Steam gamemd).
/// GetWaypoint68BCC0, Cell486840 GetCoords +5, then the first nine entries
/// of CellSpread ABD490 (count7ED3D4), walked by [`curtain_walk_at_waypoint`].
/// Unlike the Super, it reads only +E4, passes (duration, NULL, 0), and does
/// not test a Foot's +27C warp latch. Each +30 successor and Rules+FE8
/// duration is read after prior callbacks. No Super admission/charge/EVA/radar
/// event and no action-value/House use. RNG, timers and detach calls remain in
/// the shared anim/receiver owners. The walk can leave notes, which the caller
/// applies right after the call; the answer (`0x006E37DE`) is true either way.
pub(crate) fn trigger_iron_curtain_at_waypoint(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    waypoint: i32,
) -> bool {
    let Some(cell) = session.waypoint_cell(waypoint) else {
        return false;
    };
    if map.resolved_terrain.is_none() {
        return false;
    }
    let coord = crate::sim::cell_rect::get_cellclass_fallback(
        map.resolved_terrain.as_ref(),
        i32::from(cell.0),
        i32::from(cell.1),
    )
    // A slope byte past the table (a saved map) reads Z 0, as every cell
    // looked up by coordinate does, rather than stopping the game.
    .get_coords();
    super::spawn_super_anim(
        object_placement_scope.depth(),
        &mut *substrate,
        &mut *interner,
        &mut *terrain_objects,
        ore_growth_config,
        &mut *ore_growth_state,
        session,
        &mut *rng,
        &mut *native_unique_ids_slot,
        &mut *lifecycle_test_events,
        &mut *sounds,
        &mut *projectiles,
        &mut *waves,
        &mut map.resolved_terrain,
        &map.shared_cell_dummy,
        &mut map.overlay_grid,
        &mut map.smudge_grid,
        &mut *dirty_cells,
        &mut *alpha_shapes,
        rules,
        &rules.general.iron_curtain_invoke_anim,
        [coord.x, coord.y, coord.z.wrapping_add(5)],
    );
    curtain_walk_at_waypoint(
        &mut *substrate,
        &mut *interner,
        map.resolved_terrain.as_ref(),
        session.binary_frame(),
        rules,
        cell,
        0,
        None,
    );
    true
}

/// TAction109's walk (`0x006E3769..0x006E37DA`) of the cell-spread sweep
/// around `center` from entry `spread`: each cell's ground list (`+0xE4`),
/// every object's IronCurtain (vt+0x154, `0x006E37C9`) with
/// `IronCurtainDuration=`, a null house and 0, then its successor (`+0x30`,
/// `0x006E37CF`), read after the call. `after` resumes entry `spread`'s cell
/// at that object's live successor.
///
/// When an IronCurtain leaves notes, which gamemd makes inside the call, the
/// rest of the walk waits behind them as [`CallFollowUp::CurtainWalk`], so
/// the successor read and every later object still come after them. The
/// common path stays inline.
pub(crate) fn curtain_walk_at_waypoint(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    center: (i16, i16),
    spread: u8,
    mut after: Option<u64>,
) {
    let sweep = crate::sim::combat::cell_spread::sweep(1);
    for (index, &(dx, dy)) in sweep.iter().enumerate().skip(usize::from(spread)) {
        let resume = after.take();
        let (x, y) = (center.0.wrapping_add(dx), center.1.wrapping_add(dy));
        let crate::sim::cell_rect::CellRef::Real(real) =
            crate::sim::cell_rect::get_cellclass_fallback(terrain, i32::from(x), i32::from(y))
        else {
            continue;
        };
        let cell = (real.rx, real.ry);
        let layer = MovementLayer::Ground;
        let mut next = match resume {
            Some(after) => live_successor(
                &substrate.occupancy,
                &substrate.entities,
                after,
                cell,
                layer,
            ),
            None => substrate
                .occupancy
                .get(cell.0, cell.1)
                .and_then(|cell| cell.first_on_layer(layer)),
        };
        while let Some(id) = next {
            if let Some(category) = substrate.entities.get(id).map(|entity| entity.category()) {
                #[cfg(any(test, feature = "test-support"))]
                observe(Observed::Curtain((x, y), id));
                let left = substrate.call_follow_ups.len();
                curtain_object(
                    substrate,
                    interner,
                    binary_frame,
                    rules,
                    id,
                    category,
                    None,
                    rules.general.iron_curtain_duration,
                );
                if substrate.call_follow_ups.len() > left {
                    // The sweep holds nine entries (count `0x007ED3D4`).
                    let spread = u8::try_from(index).unwrap_or(u8::MAX);
                    substrate.call_follow_ups.push(CallFollowUp::CurtainWalk {
                        center,
                        spread,
                        after: id,
                    });
                    return;
                }
            }
            next = live_successor(&substrate.occupancy, &substrate.entities, id, cell, layer);
        }
    }
}

impl Simulation {
    /// The rest of TAction109's walk after `after`'s IronCurtain
    /// ([`CallFollowUp::CurtainWalk`]), called out of line: its owners would
    /// widen the applier's frame, which the 2 MB Tag chain test bounds in
    /// unoptimized builds.
    #[inline(never)]
    pub(crate) fn curtain_walk_at_waypoint(
        &mut self,
        rules: &RuleSet,
        center: (i16, i16),
        spread: u8,
        after: u64,
    ) {
        curtain_walk_at_waypoint(
            &mut self.substrate,
            &mut self.interner,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            rules,
            center,
            spread,
            Some(after),
        )
    }
}

/// One dispatch of ObjectClass vt+154 with its duration argument, the Iron
/// Curtain's (force byte 0). Super6CCFF8 and Action6E37C9 pass
/// `IronCurtainDuration=`; Ares SW_Protect::Activate10074750 its own and
/// WarheadTypeExt::applyIronCurtain10052890 its capped one. All enter the
/// same Infantry522600 / Foot4DEAE0 / Building457C90 overrides.
pub(crate) fn curtain_object(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    binary_frame: u32,
    rules: &RuleSet,
    id: u64,
    category: EntityCategory,
    house: Option<InternedId>,
    duration: i32,
) {
    match category {
        EntityCategory::Infantry => {
            // Phobos redirects `InfantryClass::IronCurtain` to the Foot path
            // and lets `IronCurtain.Effect` decide: kill, curtain or nothing.
            #[cfg(feature = "phobos")]
            {
                let Some(object) = substrate
                    .entities
                    .get(id)
                    .and_then(|entity| interner.object_type(entity.type_ref(), rules))
                else {
                    return;
                };
                match organic_curtain_outcome(rules, object, InvulnKind::IronCurtain) {
                    (crate::rules::invulnerability_rules::IronCurtainEffect::Ignore, _) => {}
                    (crate::rules::invulnerability_rules::IronCurtainEffect::Invulnerable, _) => {
                        let frame = binary_frame;
                        if let Some(entity) = substrate.entities.get_mut(id) {
                            let object = interner.object_type(entity.type_ref(), rules);
                            techno_iron_curtain(
                                entity,
                                object,
                                frame,
                                duration,
                                InvulnKind::IronCurtain,
                                rules.ares(),
                            );
                        }
                    }
                    (crate::rules::invulnerability_rules::IronCurtainEffect::Kill, warhead) => {
                        receive_strength_as_c4(
                            &mut *substrate,
                            &mut *interner,
                            rules,
                            id,
                            warhead.as_deref(),
                            house,
                            true,
                        )
                    }
                }
            }
            #[cfg(not(feature = "phobos"))]
            receive_strength_as_c4(
                &mut *substrate,
                &mut *interner,
                rules,
                id,
                None,
                house,
                true,
            )
        }
        EntityCategory::Unit | EntityCategory::Aircraft => {
            foot_iron_curtain(substrate, interner, binary_frame, rules, id, duration)
        }
        _ => {
            let frame = binary_frame;
            if let Some(entity) = substrate.entities.get_mut(id) {
                let object = interner.object_type(entity.type_ref(), rules);
                techno_iron_curtain(
                    entity,
                    object,
                    frame,
                    duration,
                    InvulnKind::IronCurtain,
                    rules.ares(),
                );
            }
        }
    }
}

/// FootClass::IronCurtain `0x004DEAE0`, the Unit and Aircraft override
/// (`vtable__UnitClass`/`vtable__AircraftClass` +0x154). An Organic type
/// (`+0xD97`, `0x004DEAEE`; retail DLPH and SQD) receives its Strength
/// instead of the curtain, before the parasite test. Otherwise a parasite
/// eating the Foot (`+0x694`) is forced off (`0x004DEB38..0x004DEB6E`): its
/// suppression timer runs 50 frames, then ExitUnit `0x0062A4A0` deletes a
/// drone or releases a squid. Then the paralysis timer (`+0x6A0`) restarts
/// at the frame with no time (`0x004DEB73..0x004DEB8D`), and
/// TechnoClass::IronCurtain `0x0070E2B0` applies (`0x004DEB9D`).
fn foot_iron_curtain(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    binary_frame: u32,
    rules: &RuleSet,
    id: u64,
    duration: i32,
) {
    let Some(organic) = substrate
        .entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map(|object| object.organic)
    else {
        return;
    };
    if organic {
        #[cfg(feature = "phobos")]
        {
            let Some(object) = substrate
                .entities
                .get(id)
                .and_then(|entity| interner.object_type(entity.type_ref(), rules))
            else {
                return;
            };
            match organic_curtain_outcome(rules, object, InvulnKind::IronCurtain) {
                (crate::rules::invulnerability_rules::IronCurtainEffect::Ignore, _) => return,
                (crate::rules::invulnerability_rules::IronCurtainEffect::Kill, warhead) => {
                    receive_strength_as_c4(
                        &mut *substrate,
                        &mut *interner,
                        rules,
                        id,
                        warhead.as_deref(),
                        None,
                        false,
                    );
                    return;
                }
                // Invulnerable falls through to the parasite/paralysis/curtain
                // block below, as the hook's MakeInvulnerable arm does.
                (crate::rules::invulnerability_rules::IronCurtainEffect::Invulnerable, _) => {}
            }
        }
        #[cfg(not(feature = "phobos"))]
        {
            receive_strength_as_c4(
                &mut *substrate,
                &mut *interner,
                rules,
                id,
                None,
                None,
                false,
            );
            return;
        }
    }
    if let Some(eater) = substrate
        .entities
        .get(id)
        .and_then(|entity| entity.parasite.eater())
    {
        #[cfg(any(test, feature = "test-support"))]
        observe(Observed::ExitUnit(eater));
        crate::sim::combat::parasite::parasite_force_release(
            &mut substrate.entities,
            &mut substrate.call_follow_ups,
            binary_frame,
            eater,
            crate::sim::combat::parasite::FORCED_RELEASE_SUPPRESSION_FRAMES,
        );
    }
    // Sim-scale deviation (notes wait for the world caller): the parasite's
    // ExitUnit (`0x0062A4A0`, from `0x004DEB6E`) applies after the paralysis
    // restart and the curtain (`0x004DEB73..0x004DEB9D`).
    let frame = binary_frame;
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.parasite.end_paralysis(frame);
        let object = interner.object_type(entity.type_ref(), rules);
        techno_iron_curtain(
            entity,
            object,
            frame,
            duration,
            InvulnKind::IronCurtain,
            rules.ares(),
        );
    }
}

/// Phobos `FootClass_IronCurtain_Organics` (`0x4DEAEE`): the TechnoType's
/// `IronCurtain.Effect`/`ForceShield.Effect` override, else the
/// `[CombatDamage]` default, and the kill warhead the type/global pair
/// supplies (else `C4Warhead=`).
#[cfg(feature = "phobos")]
fn organic_curtain_outcome(
    rules: &RuleSet,
    object: &crate::rules::object_type::ObjectType,
    kind: InvulnKind,
) -> (
    crate::rules::invulnerability_rules::IronCurtainEffect,
    Option<String>,
) {
    let globals = rules.invulnerability_globals();
    let (options, curtain) = match kind {
        InvulnKind::IronCurtain => (
            &object.phobos_invulnerability.iron_curtain,
            &globals.iron_curtain,
        ),
        InvulnKind::ForceShield => (
            &object.phobos_invulnerability.force_shield,
            &globals.force_shield,
        ),
    };
    (
        options
            .effect_on_organics
            .unwrap_or(curtain.effect_on_organics),
        options
            .kill_warhead
            .clone()
            .or_else(|| curtain.kill_organics_warhead.clone()),
    )
}

/// The overrides' ReceiveDamage (vt+0x16C): the type's Strength as
/// `[CombatDamage] C4Warhead=` (`Rules+0xFA8`)
/// ([`super::strength_receiver_event`]). InfantryClass::IronCurtain
/// (`0x00522600..0x00522632`) ignores defenses and names the launching house;
/// FootClass's Organic arm (`0x004DEAF8..0x004DEB2B`) does neither. The
/// shared receiver owns the death, its attribution and its announcement.
///
/// Left for the world caller ([`crate::sim::world::DamageNote`]): it is the
/// last act of [`curtain_object`], whose callers commit it on its return.
fn receive_strength_as_c4(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    rules: &RuleSet,
    id: u64,
    warhead: Option<&str>,
    house: Option<InternedId>,
    ignore_defenses: bool,
) {
    let warhead = warhead.unwrap_or(&rules.bridge_warheads.c4_name);
    let Some(event) = super::strength_receiver_event(
        &mut *interner,
        &*substrate,
        rules,
        id,
        warhead,
        house,
        ignore_defenses,
    ) else {
        return;
    };
    #[cfg(any(test, feature = "test-support"))]
    observe(Observed::ReceiveDamage(event));
    substrate
        .call_follow_ups
        .damage(crate::sim::world::DamageNote::Object(event));
}

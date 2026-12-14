//! The Chronosphere and the Chrono Warp: `SuperClass::Launch @ 0x006CC390`
//! cases 3 (`0x006CC3B9`) and 4 (`0x006CC4B2`), and the ChronoPlacement anim
//! the Super holds between them (`SuperClass+0x68`).
//!
//! The player clicks the Chronosphere on a source cell: case 3 stores the
//! cell (`+0x62`) and loops `[General] ChronoPlacement=` over it. ClickFire
//! then clears the charge without restarting the recharge (the type is
//! `PreClick=`), so the next Super AI finds the timer run out and readies it
//! again. The click on the destination fires the `[SuperWeaponTypes]` entry
//! at index 4 (`0x006CC46E`), retail ChronoWarpSpecial: `PostClick=` with
//! `PreDependent=ChronoSphere`, so Fire_SW copies the source cell from the
//! Chronosphere's Super, launches case 4 without a charge, then clears the
//! Chronosphere's charge and restarts its recharge (`StopPreclickAnim`).
//! Case 4 hands every Foot in the source's 3x3 block a Teleport locomotor
//! for the warp (`movement::teleport_chrono`, the Teleport's Chronosphere
//! states) and kills the Organic ones that cannot teleport. A Drive or Ship
//! Unit's own locomotor first takes `Force_Track(-1, destination)`; the warp
//! hands it back with head and destination in its own cell, and its next
//! Process asks Find_Path for that cell, which AStar refuses
//! (`0x00429BF3..0x00429C0A`): the destination clears, the head stays and
//! the Unit stays where it landed.
//!
//! Evidence: instruction reading (`0x006CC3B9..0x006CCD3E`, `0x006CB3A0`,
//! `0x006CB830`, `0x004FAE50`); the post-warp Process executed in
//! `tools/spatial_oracle/track_path_continuation`'s post_warp rows.
//!
//! Scenario draws: case 4's C4 kills draw through their damage receivers and
//! the destination setter may draw an Infantry sub-cell through its own;
//! Fire_SW's computer-house alert (`fire.rs`) draws after both clicks. Timer
//! writes: the Teleport's (`movement::teleport_chrono`), a Naval eater's
//! 500-frame suppression, the Chronosphere's recharge (StopPreclickAnim) and
//! the post-warp refusal's PathDelay (Foot+640, `0x004D4016..0x004D4041`).
//! Detach calls: the radio OVER_OUT to every contact, ClearBunker, the
//! eater's ExitUnit and the placement anim's release.
//!
//! RESIDUALS:
//! - An off-map cell of either block reads the shared dummy cell's
//!   coordinates natively; VERA reads the requested cell's.
//! - VERA deviation from gamemd (#5751): case 4 never tests the playfield,
//!   so natively a Foot whose destination lies outside the height-aware
//!   playfield lands in the map's margin, where the Teleport's arrival
//!   (`0x00719A99`) clears IsInPlayfield: no selection, auto-targeting or
//!   sight until it drives back in. VERA moves the destination block (the
//!   Ares area too, buildings and all) inward by the nearest shift that
//!   keeps every warped Foot inside (`shift_target_into_playfield`), and
//!   when no shift fits moves single Foots inward, onto cells no other Foot
//!   lands on (`clamp_unit_cell_into_playfield`). The shift tests the
//!   playfield only, not what stands on or covers the new cells.
//!
//! The other warp-latch writers, Foot4DF7F0 and Infantry522FE0, share the
//! same Teleport state through `Simulation::foot_chrono_warp_to`; House
//! Action128 uses that owner without running the Super's area/eater path.

use std::collections::BTreeSet;

use crate::map::entities::EntityCategory;
use crate::map::playfield::PlayfieldBounds;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid, SharedCellDummy};
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimId;
use crate::sim::anim_class::AnimStore;
use crate::sim::combat::TargetKind;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::force_track;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::locomotor_owner::locomotor_mark_all_occupation_bits;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::production::unit_in_contact_war_factory;
use crate::sim::projectile::ProjectileStore;
use crate::sim::radar::{RadarEventRequest, RadarEventType};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::cell_grid::{live_successor, native_cells_3x3, selected_cell_list};
use crate::sim::superweapon::deck_coords;
use crate::sim::superweapon::targeting::ares_house_relation;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::ares_kill_cargo;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::lifecycle::lose_projectile_targets;
use crate::sim::world::{SimSoundEvent, Simulation};

/// Leptons case 3, CreateChronoAnim and case 4 each raise their anims
/// (`CoordStruct(0, 0, 5)` at `0x006CC423`, `LEA EBP,[ECX+5]` at
/// `0x006CB43B`, `ebp + 5` at `0x006CC5DA`): the ChronoPlacement loop sits
/// twice this above the cell, the blasts once.
const CHRONO_ANIM_Z_LIFT: i32 = 5;

/// The `[SuperWeaponTypes]` index the Chronosphere's player click selects
/// for the next click (the display's selected Super `0x008809A0` = 4 at
/// `0x006CC46E`), a literal: retail ChronoWarpSpecial.
pub const CHRONO_WARP_SELECTION_INDEX: usize = 4;

impl Simulation {
    /// Every Super's held ChronoPlacement anim with its owner.
    pub fn super_placement_anims(&self) -> Vec<(InternedId, AnimId)> {
        super_placement_anims(&self.substrate.anims, &self.super_weapons)
    }
}

/// Every Super's held ChronoPlacement anim with its owner.
pub fn super_placement_anims(
    anims: &AnimStore,
    super_weapons: &SuperWeapons,
) -> Vec<(InternedId, AnimId)> {
    super_weapons
        .iter()
        .flat_map(|(owner, weapons)| {
            weapons
                .values()
                .filter_map(|instance| instance.placement_anim().map(|anim| (*owner, anim)))
        })
        .filter(|(_, anim)| anims.get(*anim).is_some())
        .collect()
}

impl Simulation {
    /// The Super's anim release, as `CreateChronoAnim`
    /// (`0x006CB3A6..0x006CB410`), `StopPreclickAnim` (`0x006CB839..`),
    /// ClickFire (`0x006CBBF6..`) and case 4 (`0x006CC56B..`) each inline
    /// it: the anim's remaining-loops byte (`+0x195`) drops to 0, so it plays
    /// out to its last frame and leaves, and the Super forgets it. The notify
    /// list `0x00B0F5B8` and its `+0x6C` byte only track the pointer; VERA's
    /// anim ids are never reused, so a dead anim's id finds nothing.
    pub(crate) fn release_super_anim(
        substrate: &mut ObjectSubstrate,
        super_weapons: &mut SuperWeapons,
        owner: InternedId,
        sw_type: InternedId,
    ) {
        let Some(anim) = super_weapons
            .instance_mut(&owner, &sw_type)
            .and_then(|instance| instance.placement_anim.take())
        else {
            return;
        };
        if let Some(anim) = substrate.anims.get_mut(anim) {
            anim.end_loops();
        }
    }
}

/// `SuperClass::CreateChronoAnim @ 0x006CB3A0`: release the held anim, then
/// construct `[General] ChronoPlacement=` at `coords` raised by
/// [`CHRONO_ANIM_Z_LIFT`] (`0x006CB43B`) with the row `(delay 0, loopCount 1,
/// drawFlags 0x600, zAdjust 0, reverse 0)` (`0x006CB431..0x006CB467`) and
/// hold it.
fn create_chrono_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    super_weapons: &mut SuperWeapons,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    [x, y, z]: [i32; 3],
) {
    Simulation::release_super_anim(&mut *substrate, &mut *super_weapons, owner, sw_type);
    let coords = [x, y, z.wrapping_add(CHRONO_ANIM_Z_LIFT)];
    let anim = super::spawn_super_anim(
        object_placement_scope_depth,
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
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        &rules.general.chrono_placement_anim,
        coords,
    );
    if let Some(instance) = super_weapons.instance_mut(&owner, &sw_type) {
        instance.placement_anim = anim;
    }
}

/// Case 3 (`0x006CC3B9..0x006CC4B1`): a charged Chronosphere (`+0x6F`)
/// stores the clicked cell (`+0x62`) and loops ChronoPlacement over it, 5
/// leptons above [`deck_coords`] before CreateChronoAnim adds its own 5. The
/// rest is presentation: the local player's
/// click selects the Chrono Warp for the next click (`0x006CC46E`), and
/// anyone else's anim is hidden with its sound stopped (`0x006CC485..`);
/// the app does both from the launch event.
pub(super) fn launch_source(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    super_weapons: &mut SuperWeapons,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    cell: (u16, u16),
) {
    let Some(instance) = super_weapons.instance_mut(&owner, &sw_type) else {
        return;
    };
    if !instance.is_ready {
        return;
    }
    instance.chrono_cell = cell;
    let mut coords = deck_coords(resolved_terrain.as_ref(), cell);
    coords[2] = coords[2].wrapping_add(CHRONO_ANIM_Z_LIFT);
    create_chrono_anim(
        object_placement_scope_depth,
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
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        super_weapons,
        alpha_shapes,
        rules,
        owner,
        sw_type,
        coords,
    );
    // This case plays no positional cue: the target cell's centre, with no
    // Map lookup (a lookup off the map would stamp the shared Dummy).
    let world = crate::sim::components::DriveCoord::cell(cell.0, cell.1, 0).into();
    sounds.emit(SimSoundEvent::SuperWeaponLaunched {
        owner,
        sw_type,
        world,
    });
}

/// Case 4 (`0x006CC4B2..0x006CCD3E`), the Chrono Warp from the source cell
/// Fire_SW copied into this Super (`+0x62`) to `target`:
/// 1. `CreateRadarEvent(13)` at the source, then at the target
///    (`0x006CC4BE`, `0x006CC4D2`), on every client;
/// 2. this Super's own anim is released (`0x006CC56B`; none in retail, case
///    3 held the Chronosphere's), then `[General] ChronoBlastDest=` at the
///    target and `ChronoBlast=` at the source, each 5 leptons above its
///    [`deck_coords`] (`0x006CC5C5..0x006CC674`);
/// 3. every object of the source's 3x3 block ([`native_cells_3x3`], the bridge
///    list where the cell has one) goes through [`warp_object`], reading its
///    successor after (`0x006CCCCA`);
/// 4. the launch event: the app plays `EVA_ChronosphereActivated`
///    (`0x006CCD03`) and, for the local player, drops the selection and the
///    queued `EVA_ChronosphereReady` (`0x006CCD17..0x006CCD2D`).
pub(super) fn launch_warp(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    target: (u16, u16),
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some(source) = sim
        .super_weapons
        .get(&owner)
        .and_then(|weapons| weapons.get(&sw_type))
        .map(super::SuperWeaponInstance::chrono_cell)
    else {
        return;
    };
    let (target, mut claimed) = stock_warp_target_in_playfield(
        &sim.substrate.entities,
        &sim.substrate.occupancy,
        &sim.interner,
        sim.map.resolved_terrain.as_ref(),
        sim.playfield_bounds(),
        sim.session.binary_frame(),
        rules,
        source,
        target,
    );
    for (rx, ry) in [source, target] {
        sim.sound_events.emit(SimSoundEvent::RadarEvent {
            radar: RadarEventRequest::new(RadarEventType::ImpactSilent, rx, ry),
        });
    }
    let [dx, dy, dz] = deck_coords(sim.map.resolved_terrain.as_ref(), target);
    let [sx, sy, sz] = deck_coords(sim.map.resolved_terrain.as_ref(), source);
    Simulation::release_super_anim(&mut sim.substrate, &mut sim.super_weapons, owner, sw_type);
    super::spawn_super_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        rules,
        &rules.general.chrono_blast_dest_anim,
        [dx, dy, dz.wrapping_add(CHRONO_ANIM_Z_LIFT)],
    );
    super::spawn_super_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        rules,
        &rules.general.chrono_blast_anim,
        [sx, sy, sz.wrapping_add(CHRONO_ANIM_Z_LIFT)],
    );
    let blocks = native_cells_3x3(source.0, source.1).zip(native_cells_3x3(target.0, target.1));
    for ((x, y), destination_cell) in blocks {
        let Some(((rx, ry), layer)) = selected_cell_list(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            x,
            y,
        ) else {
            continue;
        };
        let mut next = sim
            .substrate
            .occupancy
            .get(rx, ry)
            .and_then(|cell| cell.first_on_layer(layer));
        while let Some(id) = next {
            let warp = ChronoWarpLaunch {
                owner,
                source,
                target,
                destination_cell,
            };
            warp_object(
                sim,
                rules,
                &warp,
                id,
                overlay_registry,
                frame_effects,
                &mut claimed,
            );
            next = live_successor(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                id,
                (rx, ry),
                layer,
            );
        }
    }
    // This case plays no positional cue: the target cell's centre, with no
    // Map lookup (a lookup off the map would stamp the shared Dummy).
    let world = crate::sim::components::DriveCoord::cell(target.0, target.1, 0).into();
    sim.sound_events.emit(SimSoundEvent::SuperWeaponLaunched {
        owner,
        sw_type,
        world,
    });
}

/// What case 4 hands each object of the source block.
struct ChronoWarpLaunch {
    /// The Super's owner (`+0x2C`): the damage source house and Techno
    /// `+0x42C`.
    owner: InternedId,
    /// The source cell (`+0x62`).
    source: (u16, u16),
    /// The clicked target cell.
    target: (u16, u16),
    /// The target cell plus this source cell's offset.
    destination_cell: (i16, i16),
}

/// One object of case 4's walk (`0x006CC742..0x006CCCC7`):
/// - only a Foot (AbstractFlags `0x4`) that is not in the air (vt+0x54);
/// - a Naval eater holding it (retail SQD) lets go: suppression 500, then
///   ExitUnit (`0x006CC763..0x006CC7B7`);
/// - an `Organic=` type that is no `Teleporter=` takes its authored Strength
///   as `C4Warhead=` damage, no attacker, ignoreDefenses, credited to the
///   Super's owner (`0x006CC85A..0x006CC8C6`);
/// - otherwise one not under the Iron Curtain (vt+0x160), not latched
///   (`+0x27C`), not warping out or in (vt+0x1D4/+0x1D8) and not a Unit still
///   standing in the war factory its radio contact names
///   ([`Simulation::unit_in_contact_war_factory`]) is armed
///   ([`arm_chrono_warp`]).
fn warp_object(
    sim: &mut Simulation,
    rules: &RuleSet,
    warp: &ChronoWarpLaunch,
    id: u64,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
    claimed: &mut BTreeSet<(i32, i32)>,
) {
    let in_air = |sim: &Simulation, id: u64| {
        sim.substrate
            .entities
            .get_with_status(id)
            .is_some_and(|(entity, status)| {
                crate::sim::movement::air_movement::is_high_flying(
                    entity,
                    status,
                    sim.map.resolved_terrain.as_ref(),
                    Some((rules, &sim.interner)),
                )
            })
    };
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    let category = entity.category();
    if !matches!(
        category,
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
    ) || in_air(sim, id)
    {
        return;
    }
    if let Some(eater) = entity.parasite.eater()
        && sim.substrate.entities.get(eater).is_some_and(|eater| {
            eater.parasite.class().is_some()
                && sim
                    .object_type(eater.type_ref(), rules)
                    .is_some_and(|object| object.naval)
        })
    {
        crate::sim::combat::parasite::parasite_force_release(
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            sim.session.binary_frame(),
            eater,
            crate::sim::combat::parasite::CHRONO_WARP_SUPPRESSION_FRAMES,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
    }
    let on_factory = category == EntityCategory::Unit
        && unit_in_contact_war_factory(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            id,
            rules,
        );
    let Some(object) = sim
        .substrate
        .entities
        .get(id)
        .and_then(|entity| sim.object_type(entity.type_ref(), rules))
    else {
        return;
    };
    let (organic, teleporter, strength) = (object.organic, object.teleporter, object.strength);
    if organic && !teleporter && !in_air(sim, id) {
        let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
            id,
            strength,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            Some(warp.owner),
            sim.interner.intern(&rules.bridge_warheads.c4_name),
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        );
        sim.commit_direct_damage_receiver(rules, overlay_registry, event, frame_effects);
        return;
    }
    let frame = sim.session.binary_frame();
    let Some((entity, status)) = sim.substrate.entities.get_with_status(id) else {
        return;
    };
    if crate::sim::superweapon::invulnerability::is_invulnerable(
        entity.invulnerability.as_ref(),
        frame,
    ) || entity.chrono_warp_latch()
        || status.is_warped_out()
        || entity.is_warping_in()
        || on_factory
    {
        return;
    }
    arm_chrono_warp(
        sim,
        rules,
        warp,
        id,
        overlay_registry,
        frame_effects,
        claimed,
    );
}

/// Case 4's arming of one Foot (`0x006CC91D..0x006CCCA8`):
/// 1. a Unit in a Tank Bunker leaves it (`BuildingClass::ClearBunker`);
/// 2. the destination: the cell at the target plus this cell's offset, its
///    [`deck_coords`] (`0x006CC9AF..0x006CCA48`);
/// 3. a Unit first releases its locomotor's occupation (`+0x9C(0)`), forces
///    its track to the destination (`Force_Track(-1, ..)`), clears its raw
///    occupation there (vt+0xF4) and raises Foot `+0x6B6`
///    (`0x006CCA4C..0x006CCAB4`);
/// 4. a fresh Teleport links the Foot and piggybacks its locomotor
///    (`0x006CC989`, `0x006CCAD5`, `0x006CCB4A..0x006CCB59`);
/// 5. any other Foot lands at the target cell's coordinates plus its own
///    offset from the source cell's, on the deck where that cell has a bridge
///    (`0x006CCB6A..0x006CCC29`);
/// 6. the latch, the destination (`+0x288`) and the owner (`+0x42C`), around
///    the radio OVER_OUT to every contact (vt+0x280(3)), then the class
///    setter's destination at that cell (vt+0x480(cell, 1)).
fn arm_chrono_warp(
    sim: &mut Simulation,
    rules: &RuleSet,
    warp: &ChronoWarpLaunch,
    id: u64,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
    claimed: &mut BTreeSet<(i32, i32)>,
) {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    if entity.locomotor.is_none() {
        return;
    }
    let category = entity.category();
    if let Some(bunker) = entity.bunker.link().installed_in()
        && sim
            .substrate
            .entities
            .get(bunker)
            .is_some_and(|building| building.category() == EntityCategory::Structure)
    {
        crate::sim::docking::bunker_link::clear_bunker(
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
            bunker,
            rules,
        );
    }
    let (mut cx, mut cy) = warp.destination_cell;
    if category == EntityCategory::Unit
        && let Some(clamped) = clamp_unit_cell_into_playfield(
            sim.playfield_bounds(),
            sim.map.resolved_terrain.as_ref(),
            (i32::from(cx), i32::from(cy)),
            claimed,
        )
    {
        (cx, cy) = clamped;
    }
    let [x, y, z] = deck_coords(sim.map.resolved_terrain.as_ref(), (cx as u16, cy as u16));
    let mut destination = DriveCoord { x, y, z };
    if category == EntityCategory::Unit {
        locomotor_mark_all_occupation_bits(
            &mut sim.substrate,
            &mut sim.lifecycle_test_events,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            id,
            false,
            rules.ares_form(),
        );
        let _ = force_track(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            sim.map.overlay_grid.as_ref(),
            id,
            -1,
            destination,
            rules,
            overlay_registry,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
        Simulation::object_raw_receiver_at(
            &mut sim.substrate,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            id,
            destination,
            false,
            rules.ares_form(),
        );
        sim.substrate.entities.resume_foot_occupation(id);
    }
    let frame = sim.session.binary_frame();
    let Some(locomotor) = sim
        .substrate
        .entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
    else {
        return;
    };
    // Whatever is active goes into the fresh Teleport's slot, a driving
    // Chrono Miner's Drive with the miner's Teleport inside it; the result
    // goes unread (`0x006CCB4A`).
    locomotor.begin_piggyback(LocomotorKind::Teleport, frame);
    if category != EntityCategory::Unit {
        let Some((entity, status)) = sim.substrate.entities.get_with_status(id) else {
            return;
        };
        // The object's GetCoords (vt+0x48, `0x006CCB99`).
        let here = crate::sim::movement::ground_pose::object_get_coords(
            entity,
            status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        );
        // Both cells' GetCoords (vt+0x48, `0x00486840`).
        let terrain = sim.map.resolved_terrain.as_ref();
        let source =
            crate::sim::projectile::cell_ground_coord(terrain, warp.source.0, warp.source.1);
        let target =
            crate::sim::projectile::cell_ground_coord(terrain, warp.target.0, warp.target.1);
        destination = DriveCoord {
            x: target.x.wrapping_add(here.x.wrapping_sub(source.x)),
            y: target.y.wrapping_add(here.y.wrapping_sub(source.y)),
            z: target.z.wrapping_add(here.z.wrapping_sub(source.z)),
        };
        // `MapClass::GetCellAt(CoordStruct) @ 0x00565730` truncates toward
        // zero (`cdq; and edx, 0xFF; add; sar 8`).
        let mut dest_cell = ((destination.x / 256) as i16, (destination.y / 256) as i16);
        // The clamp moves the coordinate by whole cells into the playfield,
        // where it is positive, so it measures from the floor cell: a
        // negative coordinate truncates one cell high.
        let floor_cell = (destination.x.div_euclid(256), destination.y.div_euclid(256));
        if let Some(clamped) = clamp_unit_cell_into_playfield(
            sim.playfield_bounds(),
            sim.map.resolved_terrain.as_ref(),
            floor_cell,
            claimed,
        ) {
            let shift_x = i32::from(clamped.0).wrapping_sub(floor_cell.0);
            let shift_y = i32::from(clamped.1).wrapping_sub(floor_cell.1);
            destination.x = destination.x.wrapping_add(shift_x.wrapping_mul(256));
            destination.y = destination.y.wrapping_add(shift_y.wrapping_mul(256));
            let clamped_ground = crate::sim::projectile::cell_ground_coord(
                terrain,
                clamped.0 as u16,
                clamped.1 as u16,
            );
            destination.z = clamped_ground.z.wrapping_add(here.z.wrapping_sub(source.z));
            dest_cell = clamped;
            (cx, cy) = clamped;
        }
        destination.z = super::cell_grid::bridge_adjusted_z(
            sim.map.resolved_terrain.as_ref(),
            dest_cell.0,
            dest_cell.1,
            destination.z,
        );
    }
    claimed.insert((i32::from(cx), i32::from(cy)));
    let Some(runtime) = sim
        .substrate
        .entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
        .and_then(|locomotor| locomotor.teleport_runtime_mut())
    else {
        return;
    };
    runtime.arm_chrono(crate::sim::movement::teleport_movement::ChronoWarp::new(
        destination,
        frame,
    ));
    crate::sim::radio::broadcast_object_message(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &sim.houses,
        &sim.ares_tunnels,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &mut sim.lifecycle_test_events,
        id,
        crate::sim::radio::RadioMessage::Break,
        rules,
    );
    // `0x006CCC67`: the Super's owner, credited if the warp sinks the object.
    if let Some(entity) = sim.substrate.entities.get_mut(id) {
        entity.seldom.drop_credit.credit_warp(warp.owner);
    }
    if let Err(error) = sim.assign_destination_represented(
        id,
        Some(NavTargetRef::cell(cx as u16, cy as u16)),
        rules,
        frame_effects,
    ) {
        log::debug!("chrono warp {id} destination: {error:?}");
    }
}

/// SW_ChronoSphere::Activate (Ares 3.0 `1006ED30`, hook 6CC390): a charged
/// Super stores the cell (`+0x62`) and, with an anim from GetAnim
/// (`1006EE80`: `SW.Animation`, else `[General] ChronoPlacement=`), holds it
/// over the cell's deck coordinates raised by `SW.AnimationHeight`
/// (Initialize 5) through CreateChronoAnim (`10032470`): the held anim is
/// released, the new one built with `(0, 1, 0x600, 0, 0)` and hidden from
/// the Houses `SW.AnimationVisibility` (Initialize: the owner's team)
/// excludes. The player's click selects [`ares_chrono_warp_for`] for the next
/// click (the client, from the launch event). It reports activation even when
/// uncharged.
pub(super) fn ares_launch_source(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    super_weapons: &mut SuperWeapons,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    sw: &crate::rules::superweapon_type::SuperWeaponType,
    cell: (u16, u16),
) {
    if !super::is_charged(&*super_weapons, owner, sw_type) {
        return;
    }
    if let Some(instance) = super_weapons.instance_mut(&owner, &sw_type) {
        instance.chrono_cell = cell;
    }
    let presentation = &sw.presentation;
    let animation = match &presentation.animation {
        Some(animation) => animation.clone(),
        None => Some(rules.general.chrono_placement_anim.clone()),
    };
    let Some(animation) = animation else {
        return;
    };
    let [x, y, z] = deck_coords(resolved_terrain.as_ref(), cell);
    let coords = [x, y, z.wrapping_add(presentation.height)];
    Simulation::release_super_anim(&mut *substrate, &mut *super_weapons, owner, sw_type);
    let anim = super::spawn_super_anim(
        object_placement_scope_depth,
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
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        &animation,
        coords,
    );
    if let Some(anim) = anim {
        super::ares_presentation::hide_from_unaffected_viewers(
            &mut *substrate,
            &*interner,
            alliances,
            &mut *houses,
            anim,
            owner,
            presentation.visibility,
        );
    }
    if let Some(instance) = super_weapons.instance_mut(&owner, &sw_type) {
        instance.placement_anim = anim;
    }
}

/// The ChronoWarp type a ChronoSphere's player click selects (Ares
/// `1006ED30`): the `[SuperWeaponTypes]` entry `SW.PostDependent` names when
/// its `Type=` is ChronoWarp, else the first ChronoWarp in list order.
pub fn ares_chrono_warp_for<'r>(
    rules: &'r RuleSet,
    sphere: &crate::rules::superweapon_type::SuperWeaponType,
) -> Option<&'r str> {
    use crate::rules::superweapon_type::SuperWeaponKind;
    let warp = |name: &&String| {
        rules
            .super_weapon(name)
            .is_some_and(|sw| sw.kind == SuperWeaponKind::ChronoWarp)
    };
    let named = rules
        .super_weapon_metadata(&sphere.id)
        .map(|metadata| metadata.launch().post_dependent())
        .filter(|name| !name.is_empty())
        .and_then(|name| rules.super_weapon_index(name))
        .and_then(|index| rules.super_weapon_order.get(index))
        .filter(warp);
    named
        .or_else(|| rules.super_weapon_order.iter().find(warp))
        .map(String::as_str)
}

/// SW_ChronoWarp::Activate (Ares 3.0 `1006FB60`, hook 6CC390) for `owner`'s
/// warp Super `sw_type` at `target`. Its source is the owner's Super at
/// HouseExt SWLastIndex; anything but a ChronoSphere there refuses the
/// activation (false), and Launch then runs the stock case. With the
/// source's SWTypeExt:
/// 1. two type-13 radar events, at the source cell, then at the target, while
///    its `SW.CreateRadarEvent` holds;
/// 2. this Super's own anim is released, then `Chronosphere.BlastSrc` (else
///    `[General] ChronoBlast=`) at the source and `Chronosphere.BlastDest`
///    (else `ChronoBlastDest=`) at the target, each over the cell's deck
///    coordinates raised by `SW.AnimationHeight`;
/// 3. every Techno on its GetRange (`1006EEB0`: `SW.Range`, else a 3x3
///    rectangle) around the source, once and in UniqueID order, goes through
///    [`ares_chronoport`].
pub(super) fn ares_launch_warp(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    target: (u16, u16),
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    use crate::rules::superweapon_type::SuperWeaponKind;
    let Some((source_name, source_sw)) = super::ares_post_click_source(&sim.houses, rules, owner)
    else {
        return false;
    };
    if source_sw.kind != SuperWeaponKind::ChronoSphere {
        return false;
    }
    let Some(source_type) = sim.interner.get(source_name) else {
        return false;
    };
    let Some(source) = sim
        .super_weapons
        .get(&owner)
        .and_then(|weapons| weapons.get(&source_type))
        .map(super::SuperWeaponInstance::chrono_cell)
    else {
        return false;
    };
    let Some(metadata) = rules.super_weapon_metadata(&source_sw.id) else {
        return false;
    };
    let launch = metadata.launch();
    let targeting = metadata.targeting();
    let chrono = launch.chronosphere();
    let range = match launch.range() {
        (width, height) if width < 0.0 && height < 0 => (3.0, 3),
        range => range,
    };
    let technos = super::protect::area_technos(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        range,
        source,
    );
    let (target, mut claimed) = ares_warp_target_in_playfield(
        &sim.substrate.entities,
        &sim.substrate.occupancy,
        &sim.interner,
        &sim.house_alliances,
        sim.map.resolved_terrain.as_ref(),
        sim.playfield_bounds(),
        sim.session.binary_frame(),
        rules,
        owner,
        source,
        target,
        chrono,
        targeting,
        &technos,
    );
    if launch.radar_event() {
        for (rx, ry) in [source, target] {
            sim.sound_events.emit(SimSoundEvent::RadarEvent {
                radar: RadarEventRequest::new(RadarEventType::ImpactSilent, rx, ry),
            });
        }
    }
    Simulation::release_super_anim(&mut sim.substrate, &mut sim.super_weapons, owner, sw_type);
    let height = source_sw.presentation.height;
    let blasts = [
        (
            chrono.blast_src.as_ref(),
            &rules.general.chrono_blast_anim,
            source,
        ),
        (
            chrono.blast_dest.as_ref(),
            &rules.general.chrono_blast_dest_anim,
            target,
        ),
    ];
    for (custom, fallback, cell) in blasts {
        let Some(animation) = custom.map_or(Some(fallback.as_str()), Option::as_deref) else {
            continue;
        };
        let [x, y, z] = deck_coords(sim.map.resolved_terrain.as_ref(), cell);
        super::spawn_super_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            rules,
            animation,
            [x, y, z.wrapping_add(height)],
        );
    }
    let warp = AresChronoWarp {
        owner,
        source,
        target,
    };
    let mut buildings = Vec::new();
    for id in technos {
        ares_chronoport(
            sim,
            rules,
            &warp,
            chrono,
            targeting,
            id,
            overlay_registry,
            frame_effects,
            &mut buildings,
            &mut claimed,
        );
    }
    // `newStateMachine(ChronoDelay + 1, Coords, pSource, ...)`: the machine
    // reads the source Super's owner and type.
    if !buildings.is_empty() {
        sim.ares_chrono_warps.machines.push(AresChronoWarpMachine {
            start_frame: sim.session.binary_frame(),
            duration: rules.general.chrono_delay.wrapping_add(1),
            owner,
            sw_type: source_type,
            buildings,
        });
    }
    true
}

/// What SW_ChronoWarp::Activate's lambda reads of its launch: the Super's
/// owner, the source's cell (`+0x62`) and the clicked target.
struct AresChronoWarp {
    owner: InternedId,
    source: (u16, u16),
    target: (u16, u16),
}

/// SW_ChronoWarp::Activate's lambda (Ares 3.0 `1006F4D0`) for one Techno:
/// - skipped when the source's `SW.AffectsHouse`/`SW.AffectsTarget` exclude
///   it, or its TechnoTypeExt `Chronoshift.Allow` is off;
/// - a Building: a `BridgeRepairHut=` one is skipped, and so is one that
///   neither counts as a vehicle (`Chronoshift.IsVehicle` with
///   `Chronosphere.ReconsiderBuildings`, or an `UndeploysInto=` one with
///   `Chronosphere.AffectsUndeployable`) nor is allowed by
///   `Chronosphere.AffectsBuildings`, or a vehicle one without the Units bit;
/// - skipped while immobilized (the warp latch), in the air, warping out or
///   in, `Warpable=no` without `Chronosphere.AffectsUnwarpable`, curtained
///   without `Chronosphere.AffectsIronCurtain`, or a Unit in a war factory
///   that is not Naval (TechnoExt::GetWarFactoryOf 10045580, excludeNaval);
/// - an `Organic=` one with `Chronosphere.KillOrganic`, unless a
///   `Teleporter=` without `Chronosphere.KillTeleporters`, takes its Strength
///   as `C4Warhead=` damage, ignoring defenses, from the owner;
/// - otherwise a `Naval=` Foot's eater lets go (suppression 500, ExitUnit), a
///   Foot in a Tank Bunker leaves it (ClearBunker), `Chronosphere.KillCargo`
///   kills its passengers (TechnoExt::KillCargo 100455E0, no killer), and the
///   Foot is armed for the warp ([`ares_arm_chrono_warp`]);
/// - a Building instead empties its Tank Bunker (UnloadBunker `0x004593A0`,
///   EmptyBunker `0x004595C0`), sends OVER_OUT to each contact, has its
///   passengers killed under `KillCargo` and starts its chronoshift
///   ([`ares_begin_building_chronoshift`]), joining `buildings`.
fn ares_chronoport(
    sim: &mut Simulation,
    rules: &RuleSet,
    warp: &AresChronoWarp,
    chrono: &crate::rules::superweapon_type::AresChronosphereRules,
    targeting: crate::rules::superweapon_targeting::AresSuperWeaponTargetingState,
    id: u64,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
    buildings: &mut Vec<AresChronoWarpBuilding>,
    claimed: &mut BTreeSet<(i32, i32)>,
) {
    use crate::rules::superweapon_targeting::TargetMask;
    let Some((entity, status)) = sim.substrate.entities.get_with_status(id) else {
        return;
    };
    let relation = ares_house_relation(
        &sim.interner,
        &sim.house_alliances,
        warp.owner,
        entity.owner(),
    );
    if !targeting.affects_house().intersects(relation)
        || !super::protect::techno_affected(
            sim.map.resolved_terrain.as_ref(),
            entity,
            status.on_bridge(),
            targeting.affects_target(),
        )
    {
        return;
    }
    let Some(object) = sim.object_type(entity.type_ref(), rules) else {
        return;
    };
    let chronoshift = object.ares_chronoshift();
    if !chronoshift.allow {
        return;
    }
    let category = entity.category();
    let mut is_vehicle = false;
    if category == EntityCategory::Structure {
        if object.bridge_repair_hut {
            return;
        }
        let undeployer = chrono.affect_undeployable && object.undeploys_into.is_some();
        is_vehicle = undeployer || (chrono.reconsider_buildings && chronoshift.is_vehicle);
        if !undeployer
            && (!is_vehicle && !targeting.chrono_affect_buildings()
                || is_vehicle && !targeting.affects_target().intersects(TargetMask::UNIT))
        {
            return;
        }
    }
    let (organic, teleporter, strength, warpable, naval) = (
        object.organic,
        object.teleporter,
        object.strength,
        // A module's `ImmunityFlags` bit 4 replaces `Warpable=`.
        !entity.module_immune(
            crate::sim::ext_modules::modifiers::Immunity::Chrono,
            !object.warpable,
        ),
        object.naval,
    );
    let frame = sim.session.binary_frame();
    let in_air = crate::sim::movement::air_movement::is_high_flying(
        entity,
        status,
        sim.map.resolved_terrain.as_ref(),
        Some((rules, &sim.interner)),
    );
    if entity.chrono_warp_latch()
        || in_air
        || status.is_warped_out()
        || entity.is_warping_in()
        || !warpable && !chrono.affect_unwarpable
        || crate::sim::superweapon::invulnerability::is_invulnerable(
            entity.invulnerability.as_ref(),
            frame,
        ) && !chrono.affect_iron_curtain
    {
        return;
    }
    let naval_factory = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(id)
            .and_then(|unit| unit.seldom.radio_contacts.slot(0))
            .and_then(|contact| sim.substrate.entities.get(contact))
            .and_then(|building| sim.object_type(building.type_ref(), rules))
            .is_some_and(|building| building.naval)
    };
    if category == EntityCategory::Unit
        && unit_in_contact_war_factory(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            id,
            rules,
        )
        && !naval_factory(sim)
    {
        return;
    }
    if organic && chrono.kill_organic && (!teleporter || chrono.kill_teleporters) {
        let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
            id,
            strength,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            Some(warp.owner),
            sim.interner.intern(&rules.bridge_warheads.c4_name),
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        );
        sim.commit_direct_damage_receiver(rules, overlay_registry, event, frame_effects);
        return;
    }
    if naval
        && let Some(eater) = sim
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.parasite.eater())
        && sim
            .substrate
            .entities
            .get(eater)
            .is_some_and(|eater| eater.parasite.class().is_some())
    {
        crate::sim::combat::parasite::parasite_force_release(
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            sim.session.binary_frame(),
            eater,
            crate::sim::combat::parasite::CHRONO_WARP_SUPPRESSION_FRAMES,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
    }
    if let Some(bunker) = sim
        .substrate
        .entities
        .get(id)
        .and_then(|entity| entity.bunker.link().installed_in())
        && sim
            .substrate
            .entities
            .get(bunker)
            .is_some_and(|building| building.category() == EntityCategory::Structure)
    {
        crate::sim::docking::bunker_link::clear_bunker(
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
            bunker,
            rules,
        );
    } else if category == EntityCategory::Structure
        && sim
            .substrate
            .entities
            .get(id)
            .is_some_and(|building| building.bunker.occupant().is_some())
    {
        // `pBunker->UnloadBunker(); pBunker->EmptyBunker();`
        crate::sim::docking::bunker_link::release_sell_destroy(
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
            sim.map.zone_grid.as_ref(),
            &sim.ares_tunnels,
            sim.session.binary_frame(),
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
        crate::sim::docking::bunker_link::release_normal(sim, id, rules, frame_effects);
    }
    if category == EntityCategory::Structure {
        // SendToEachLink(RequestRedraw) only redraws; SendToEachLink
        // (NotifyUnlink) is the OVER_OUT to every contact.
        crate::sim::radio::broadcast_object_message(
            &mut sim.substrate,
            &sim.interner,
            &sim.house_alliances,
            &sim.houses,
            &sim.ares_tunnels,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &mut sim.lifecycle_test_events,
            id,
            crate::sim::radio::RadioMessage::Break,
            rules,
        );
    }
    if chrono.kill_cargo {
        let context = crate::sim::world::UninitContext::new(rules).with_effects(frame_effects);
        ares_kill_cargo(&mut sim.substrate.call_follow_ups, id, context);
        sim.apply_call_follow_ups(rules, frame_effects);
    }
    if category == EntityCategory::Structure {
        sim.stop_all_targeting_target(TargetKind::Entity(id), rules, frame_effects);
        if let Some(building) = ares_begin_building_chronoshift(
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.object_placement_scope,
            &mut sim.projectiles,
            &mut sim.houses,
            &sim.map,
            &mut sim.power_states,
            rules,
            warp,
            id,
            is_vehicle,
        ) {
            buildings.push(building);
        }
        return;
    }
    ares_arm_chrono_warp(
        sim,
        rules,
        warp,
        id,
        overlay_registry,
        frame_effects,
        claimed,
    );
}

/// One building a ChronoWarpStateMachine moves (Ares
/// `ChronoWarpContainer`): the building, its target cell (its cell moved by
/// the target's offset from the source), its Location when the warp began
/// and whether it places like a vehicle.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresChronoWarpBuilding {
    building: u64,
    target: (i16, i16),
    origin: [i32; 3],
    is_vehicle: bool,
}

/// An Ares `ChronoWarpStateMachine`: its clock (SWStateMachine `Clock`,
/// started at the launch for `ChronoDelay + 1` frames), the source Super's
/// owner and type, and its buildings.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresChronoWarpMachine {
    start_frame: u32,
    duration: i32,
    owner: InternedId,
    sw_type: InternedId,
    buildings: Vec<AresChronoWarpBuilding>,
}

/// The running ChronoWarpStateMachines (Ares `SWStateMachine::Array`'s
/// ChronoWarp entries), in registration order. Saved and hashed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct AresChronoWarps {
    machines: Vec<AresChronoWarpMachine>,
}

impl AresChronoWarps {
    /// BuildingExt `AboutToChronoshift` (+0xD): set when the lambda
    /// registers a building (1006F4D0) and cleared when its machine brings it
    /// back (10070230), which also empties the machine's list.
    pub(crate) fn about_to_chronoshift(&self, building: u64) -> bool {
        self.machines.iter().any(|machine| {
            machine
                .buildings
                .iter()
                .any(|entry| entry.building == building)
        })
    }

    pub(crate) fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if !self.machines.is_empty() {
            b"ares-chrono-warp-machines-v1".hash(hasher);
            self.machines.hash(hasher);
        }
    }
}

/// The lambda's Building arm (Ares 3.0 `1006F4D0`) after the caller made the
/// building untargetable (the detach sweep `0x0070D4A0`,
/// [`Simulation::stop_all_targeting_target`]): every Bullet aimed at it
/// loses its target (`0x00468430`), it counts as warped out (`+0x270`, with
/// BuildingExt `AboutToChronoshift`), its owner rechecks tech tree and
/// power, and its temporal goes offline (`0x004521C0`: the online latch
/// and slot anims). The redraw (`UpdatePlacement(Redraw)`) is presentation.
/// Its target is its cell moved by the target's offset from the source.
fn ares_begin_building_chronoshift(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    object_placement_scope: &ObjectPlacementScope,
    projectiles: &mut ProjectileStore,
    houses: &mut Houses,
    map: &WorldMap,
    power_states: &mut PowerStates,
    rules: &RuleSet,
    warp: &AresChronoWarp,
    id: u64,
    is_vehicle: bool,
) -> Option<AresChronoWarpBuilding> {
    lose_projectile_targets(
        &substrate.entities,
        &substrate.spotlights,
        &substrate.particle_systems,
        interner,
        terrain_objects,
        object_placement_scope.depth(),
        projectiles,
        map.resolved_terrain.as_ref(),
        map.smudge_grid.as_ref(),
        id,
        rules,
    );
    let (owner, rx, ry) = {
        let entity = substrate.entities.get(id)?;
        (
            entity.owner(),
            entity.position.rx() as i16,
            entity.position.ry() as i16,
        )
    };
    substrate.entities.begin_ares_chronoshift(id);
    houses.request_house_tech_tree_recheck(owner);
    Simulation::invalidate_house_power(houses, power_states, owner, false);
    substrate.set_building_online_for_temporal(id, false, rules.ares_form());
    let (entity, status) = substrate.entities.get_with_status(id)?;
    let origin = crate::sim::movement::ground_pose::object_location(
        entity,
        status.on_bridge(),
        map.resolved_terrain.as_ref(),
    );
    let target = (
        rx.wrapping_sub(warp.source.0 as i16)
            .wrapping_add(warp.target.0 as i16),
        ry.wrapping_sub(warp.source.1 as i16)
            .wrapping_add(warp.target.1 as i16),
    );
    Some(AresChronoWarpBuilding {
        building: id,
        target,
        origin: [origin.x, origin.y, origin.z],
        is_vehicle,
    })
}

/// SWStateMachine::UpdateAll's ChronoWarp entries (inlined in the
/// LogicClass::Update hook 0x55AFB3, Ares 3.0 `1006E140`): each machine runs
/// [`ares_chrono_warp_update`], then leaves once its clock has run out.
pub(super) fn ares_tick_chrono_warps(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    let machines = std::mem::take(&mut sim.ares_chrono_warps.machines);
    let mut kept = Vec::with_capacity(machines.len());
    for mut machine in machines {
        ares_chrono_warp_update(sim, rules, &mut machine, overlay_registry, frame_effects);
        let passed = sim.session.binary_frame().wrapping_sub(machine.start_frame) as i32;
        if passed < machine.duration {
            kept.push(machine);
        }
    }
    kept.append(&mut sim.ares_chrono_warps.machines);
    sim.ares_chrono_warps.machines = kept;
}

/// ChronoWarpStateMachine::Update (Ares 3.0 `10070230`), by the frames
/// since its launch:
/// - 1: every building redraws (presentation);
/// - its duration less one: every building leaves the map (Remove, and
///   `ActuallyPlacedOnMap` +0x6E4 drops), then each one not under a
///   Temporal erase comes back facing its current facing rounded to eight
///   bits: on the first cell of the CellSpread (radius 10 for a vehicle,
///   else 0) around its target where `CanPlaceAt` (`0x00464AC0`) admits it
///   and Put (Unlimbo) succeeds, at the cell's coordinates with the bridge
///   height; else, inside the `0xA8E7AC` bracket, back at its origin with
///   Place(false) (Grand_Opening). It is no longer warped out, its owner
///   rechecks power and tech tree and its temporal comes back online
///   (`0x00452210`). An unplaced vehicle, or any unplaced building under
///   the source's `Chronosphere.BlowUnplaceable`, takes its Strength as
///   `C4Warhead=` damage, ignoring defenses, credited to the Super's owner;
/// - its duration: the owner rechecks power, radar and tech tree.
fn ares_chrono_warp_update(
    sim: &mut Simulation,
    rules: &RuleSet,
    machine: &mut AresChronoWarpMachine,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    let passed = sim.session.binary_frame().wrapping_sub(machine.start_frame) as i32;
    if passed == 1 {
        return;
    }
    if passed == machine.duration {
        sim.houses.request_house_tech_tree_recheck(machine.owner);
        Simulation::invalidate_house_power(&sim.houses, &mut sim.power_states, machine.owner, true);
        return;
    }
    if passed != machine.duration.wrapping_sub(1) {
        return;
    }
    // InvalidatePointer drops a building that leaves the game.
    let buildings: Vec<_> = std::mem::take(&mut machine.buildings)
        .into_iter()
        .filter(|item| sim.substrate.entities.is_object_alive(item.building))
        .collect();
    let mut context = crate::sim::world::UninitContext::new(rules).with_effects(frame_effects);
    for item in &buildings {
        sim.techno_limbo_with_context(item.building, context.reborrow());
        if let Some(entity) = sim.substrate.entities.get_mut(item.building) {
            entity.building_art.clear_actually_placed();
        }
    }
    let blow_unplaceable = rules
        .super_weapon(sim.interner.resolve(machine.sw_type))
        .and_then(|sw| rules.super_weapon_metadata(&sw.id))
        .is_some_and(|metadata| metadata.launch().chronosphere().blow_unplaceable);
    for item in &buildings {
        ares_chrono_warp_put_back(
            sim,
            rules,
            machine.owner,
            item,
            blow_unplaceable,
            overlay_registry,
            frame_effects,
        );
    }
}

/// One building's return in [`ares_chrono_warp_update`].
fn ares_chrono_warp_put_back(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    item: &AresChronoWarpBuilding,
    blow_unplaceable: bool,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    use crate::sim::world::PlacementEvidence;
    let id = item.building;
    let frame = sim.session.binary_frame();
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    // `pBld->TemporalTargetingMe` (+0x278) skips the return.
    if entity.temporal.is_warped() {
        return;
    }
    let Some(dir) = sim.substrate.entities.body_facing_dir(id, frame) else {
        return;
    };
    let Some(object) = sim.object_type(entity.type_ref(), rules) else {
        return;
    };
    let mut success = false;
    let spread = if item.is_vehicle { 10 } else { 0 };
    for (dx, dy) in crate::sim::cell_rect::cell_spread_offsets(spread) {
        let cell = (
            item.target.0.wrapping_add(dx),
            item.target.1.wrapping_add(dy),
        );
        if cell.0 < 0
            || cell.1 < 0
            || !crate::sim::build_site::can_place_building_at(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                rules,
                overlay_registry,
                object,
                cell,
                None,
                None,
                None,
            )
        {
            continue;
        }
        let [x, y, z] = deck_coords(
            sim.map.resolved_terrain.as_ref(),
            (cell.0 as u16, cell.1 as u16),
        );
        if sim
            .reveal_constructed_object_at_coord_with_overlay_context(
                id,
                DriveCoord { x, y, z },
                dir,
                PlacementEvidence::EvaluateMark,
                rules,
                overlay_registry,
                frame_effects,
            )
            .is_some()
        {
            success = true;
            break;
        }
    }
    if !success {
        let [x, y, z] = item.origin;
        let bracket = sim.object_placement_scope.open();
        {
            let _ = sim.reveal_constructed_object_at_coord_with_overlay_context(
                id,
                DriveCoord { x, y, z },
                dir,
                PlacementEvidence::EvaluateMark,
                rules,
                overlay_registry,
                frame_effects,
            );
            let scenario_initialization = sim.object_placement_scope_active();
            sim.grand_opening(
                id,
                false,
                scenario_initialization,
                rules,
                overlay_registry,
                frame_effects,
            );
        }
        sim.object_placement_scope.close(bracket);
    }
    let Some(building_owner) = sim.substrate.entities.owner_of(id) else {
        return;
    };
    sim.substrate.entities.end_ares_chronoshift(id);
    Simulation::invalidate_house_power(&sim.houses, &mut sim.power_states, building_owner, false);
    sim.houses.request_house_tech_tree_recheck(building_owner);
    sim.substrate
        .set_building_online_for_temporal(id, true, rules.ares_form());
    if !success && (item.is_vehicle || blow_unplaceable) {
        let Some(strength) = sim
            .substrate
            .entities
            .get(id)
            .and_then(|entity| sim.object_type(entity.type_ref(), rules))
            .map(|object| object.strength)
        else {
            return;
        };
        let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
            id,
            strength,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            Some(owner),
            sim.interner.intern(&rules.bridge_warheads.c4_name),
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: true,
            },
        );
        sim.commit_direct_damage_receiver(rules, overlay_registry, event, frame_effects);
    }
}

/// The lambda's Foot arm (Ares 3.0 `1006F4D0`): from the Foot's GetCoords
/// (vt+0x48) and its cell, the destination cell is that cell moved by the
/// target's offset from the source, the destination its coordinates moved
/// by that offset in leptons, raised by the bridge height where that cell
/// has a bridge (CellClass::FixHeight `10070010`). Every Foot's locomotor
/// releases its occupation (`+0x9C(0)`) and forces its track to the Foot's
/// own coordinates (`Force_Track(-1, ..)`), the Foot clears its raw occupation
/// there (vt+0xF4) and raises `+0x6B6`; a fresh Teleport piggybacks the
/// locomotor, then the latch, the destination (`+0x288`), the radio OVER_OUT
/// to every contact, the warping House (`+0x42C`) and the destination setter
/// at the destination cell (vt+0x480(cell, 1)).
///
/// Unlike case 4's, this Force_Track leaves a Drive or Ship holding its
/// source until Teleport's END (`0x00719EE0`) restores it: Force_Track
/// (`0x004B0C40`, `0x006A2E50`) stores the coordinates as both HeadTo
/// (`+0x40`, `0x004B0CFE`) and Destination (`+0x34`, `0x004B0D43`), so on
/// its next Process (`0x004B0500` -> `0x004B2630`) `Find_Path` (`0x004D3920`
/// -> `Run_AStar` `0x004CBBA0`) starts at `vt+0x4C` (`0x004DBDF0` ->
/// `Head_To_Coord` `0x004AFCC0`) with `start == goal` (`AStar`
/// `0x00429BF3..0x00429C0A` -> `NULL`), and `Find_Path`'s failure arm
/// (`0x004D4044`) calls `Stop_Driver` (`0x004D55C0` -> `Stop_Moving`
/// `0x004AFE00`), clearing Destination so the Unit stays at its landing.
fn ares_arm_chrono_warp(
    sim: &mut Simulation,
    rules: &RuleSet,
    warp: &AresChronoWarp,
    id: u64,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
    claimed: &mut BTreeSet<(i32, i32)>,
) {
    let Some((entity, status)) = sim.substrate.entities.get_with_status(id) else {
        return;
    };
    if entity.locomotor.is_none() {
        return;
    }
    let here = crate::sim::movement::ground_pose::object_get_coords(
        entity,
        status.on_bridge(),
        sim.map.resolved_terrain.as_ref(),
    );
    let (dx, dy) = (
        i32::from(warp.target.0 as i16) - i32::from(warp.source.0 as i16),
        i32::from(warp.target.1 as i16) - i32::from(warp.source.1 as i16),
    );
    let (mut cx, mut cy) = (
        (i32::from(entity.position.rx() as i16) + dx) as i16,
        (i32::from(entity.position.ry() as i16) + dy) as i16,
    );
    let mut destination = DriveCoord {
        x: here.x.wrapping_add(dx.wrapping_mul(256)),
        y: here.y.wrapping_add(dy.wrapping_mul(256)),
        z: here.z,
    };
    if let Some(clamped) = clamp_unit_cell_into_playfield(
        sim.playfield_bounds(),
        sim.map.resolved_terrain.as_ref(),
        (i32::from(cx), i32::from(cy)),
        claimed,
    ) {
        let shift_x = i32::from(clamped.0).wrapping_sub(i32::from(cx));
        let shift_y = i32::from(clamped.1).wrapping_sub(i32::from(cy));
        destination.x = destination.x.wrapping_add(shift_x.wrapping_mul(256));
        destination.y = destination.y.wrapping_add(shift_y.wrapping_mul(256));
        (cx, cy) = clamped;
    }
    claimed.insert((i32::from(cx), i32::from(cy)));
    destination.z = super::cell_grid::bridge_adjusted_z(
        sim.map.resolved_terrain.as_ref(),
        cx,
        cy,
        destination.z,
    );
    locomotor_mark_all_occupation_bits(
        &mut sim.substrate,
        &mut sim.lifecycle_test_events,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        id,
        false,
        rules.ares_form(),
    );
    let _ = force_track(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        sim.map.overlay_grid.as_ref(),
        id,
        -1,
        here,
        rules,
        overlay_registry,
    );
    sim.apply_call_follow_ups(rules, frame_effects);
    Simulation::object_raw_receiver_at(
        &mut sim.substrate,
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        id,
        here,
        false,
        rules.ares_form(),
    );
    sim.substrate.entities.resume_foot_occupation(id);
    let frame = sim.session.binary_frame();
    let Some(locomotor) = sim
        .substrate
        .entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
    else {
        return;
    };
    locomotor.begin_piggyback(LocomotorKind::Teleport, frame);
    let Some(runtime) = sim
        .substrate
        .entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
        .and_then(|locomotor| locomotor.teleport_runtime_mut())
    else {
        return;
    };
    runtime.arm_chrono(crate::sim::movement::teleport_movement::ChronoWarp::new(
        destination,
        frame,
    ));
    crate::sim::radio::broadcast_object_message(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &sim.houses,
        &sim.ares_tunnels,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &mut sim.lifecycle_test_events,
        id,
        crate::sim::radio::RadioMessage::Break,
        rules,
    );
    if let Some(entity) = sim.substrate.entities.get_mut(id) {
        entity.seldom.drop_credit.credit_warp(warp.owner);
    }
    if let Err(error) = sim.assign_destination_represented(
        id,
        Some(NavTargetRef::cell(cx as u16, cy as u16)),
        rules,
        frame_effects,
    ) {
        log::debug!("ares chrono warp {id} destination: {error:?}");
    }
}

/// Read-only real-cell lookup for pre-scanning a Chronosphere source block
/// without stamping the shared fallback Dummy cell.
fn selected_cell_list_isolated(
    terrain: Option<&ResolvedTerrainGrid>,
    query: Option<&NativeCellQuery<'_>>,
    x: i16,
    y: i16,
) -> Option<((u16, u16), MovementLayer)> {
    let terrain = terrain?;
    let query = query?;
    match query.lookup((x, y)) {
        crate::map::cell_index::NativeCellIdentity::Real(index) => {
            let cell = &terrain.cells()[index];
            let layer = if cell.bridge_facts.raw_flags
                & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
                != 0
            {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            };
            Some(((cell.rx, cell.ry), layer))
        }
        crate::map::cell_index::NativeCellIdentity::Dummy => None,
    }
}

/// The walk's high-flight test for a pre-scan, through an isolated query: the
/// pre-scan is VERA's own read, so its height lookups must not stamp the
/// shared fallback Dummy cell (`object_flight_predicate`).
fn is_high_flying_isolated(
    entity: &crate::sim::game_entity::GameEntity,
    status: crate::sim::entity_store::HotStatus,
    query: Option<&NativeCellQuery<'_>>,
    rules_context: Option<(&RuleSet, &StringInterner)>,
) -> bool {
    match query {
        Some(cells) => crate::sim::movement::air_movement::is_high_flying_in_query(
            entity,
            status,
            cells,
            rules_context,
        ),
        None => {
            crate::sim::movement::air_movement::is_high_flying(entity, status, None, rules_context)
        }
    }
}

fn cell_in_playfield_isolated(
    bounds: PlayfieldBounds,
    terrain: Option<&ResolvedTerrainGrid>,
    query: Option<&NativeCellQuery<'_>>,
    x: i32,
    y: i32,
) -> bool {
    x >= 0
        && y >= 0
        && u16::try_from(x).is_ok()
        && u16::try_from(y).is_ok()
        && crate::sim::cell_rect::cell_is_in_playfield_height_aware_in_query(
            (x, y),
            Some(bounds),
            terrain,
            query,
        )
}

/// Estimate the minimal `(sx, sy)` shift needed to pull every cell in `cells`
/// inside `bounds`'s isometric playfield diamond before checking real terrain
/// heights around that shifted neighborhood.
fn initial_playfield_shift(
    bounds: PlayfieldBounds,
    terrain: Option<&ResolvedTerrainGrid>,
    query: Option<&NativeCellQuery<'_>>,
    cells: &[(i32, i32)],
) -> (i32, i32) {
    let right = bounds
        .off_104
        .wrapping_add(bounds.off_fc)
        .wrapping_mul(2)
        .wrapping_sub(bounds.base);
    let left = bounds.base.wrapping_sub(bounds.off_fc.wrapping_mul(2));

    let mut min_delta_sum = i32::MIN;
    let mut max_delta_sum = i32::MAX;
    let mut min_delta_diff = i32::MIN;
    let mut max_delta_diff = i32::MAX;

    for &(x, y) in cells {
        let sum = x.wrapping_add(y);
        let diff = x.wrapping_sub(y);
        let (level, slope) =
            match crate::sim::cell_rect::get_cellclass_in_query(terrain, x, y, query) {
                crate::sim::cell_rect::CellRef::Real(cell) => (cell.level as i8, cell.slope_type),
                crate::sim::cell_rect::CellRef::Dummy { cell } => {
                    let snapshot = cell.snapshot();
                    (snapshot.level, snapshot.slope_type)
                }
            };
        let height = bounds.slope_adjusted_height(sum, level, slope);
        let low = bounds
            .base
            .wrapping_add(bounds.off_100.wrapping_mul(2))
            .wrapping_add(height);
        let high = bounds
            .base
            .wrapping_add(2)
            .wrapping_add(bounds.off_108.wrapping_add(bounds.off_100).wrapping_mul(2))
            .wrapping_add(height);
        min_delta_sum = min_delta_sum.max(low.saturating_add(1).saturating_sub(sum));
        max_delta_sum = max_delta_sum.min(high.saturating_sub(sum));
        min_delta_diff = min_delta_diff.max(1_i32.saturating_sub(left).saturating_sub(diff));
        max_delta_diff = max_delta_diff.min(right.saturating_sub(1).saturating_sub(diff));
    }

    let delta_sum = if min_delta_sum > 0 {
        min_delta_sum
    } else if max_delta_sum < 0 {
        max_delta_sum
    } else {
        0
    };
    let delta_diff = if min_delta_diff > 0 {
        min_delta_diff
    } else if max_delta_diff < 0 {
        max_delta_diff
    } else {
        0
    };
    let base_sx = delta_sum.saturating_add(delta_diff) / 2;
    let base_sy = delta_sum.saturating_sub(base_sx);
    (base_sx, base_sy)
}

/// Shift a ChronoWarp `target` minimally inward when any warped Foot would
/// otherwise land outside `PlayfieldBounds` (which clears `in_playfield` on
/// arrival and leaves the unit unselectable and stuck at the map edge).
///
/// Leaves `target` unchanged whenever every destination cell is already inside
/// the playfield, preserving native behavior everywhere else.
fn shift_target_into_playfield(
    playfield_bounds: Option<PlayfieldBounds>,
    terrain: Option<&ResolvedTerrainGrid>,
    target: (u16, u16),
    dest_cells: &[(i32, i32)],
) -> (u16, u16) {
    let Some(bounds) = playfield_bounds else {
        return target;
    };
    if dest_cells.is_empty() || bounds.off_104 <= 0 || bounds.off_108 <= 0 {
        return target;
    }
    let query = terrain.map(NativeCellQuery::isolated);
    if dest_cells
        .iter()
        .all(|&(x, y)| cell_in_playfield_isolated(bounds, terrain, query.as_ref(), x, y))
    {
        return target;
    }

    let (base_sx, base_sy) = initial_playfield_shift(bounds, terrain, query.as_ref(), dest_cells);
    let candidate_target = |sx: i32, sy: i32| -> Option<(u16, u16)> {
        let tx = u16::try_from(i32::from(target.0).checked_add(sx)?).ok()?;
        let ty = u16::try_from(i32::from(target.1).checked_add(sy)?).ok()?;
        dest_cells
            .iter()
            .all(|&(x, y)| {
                let (Some(nx), Some(ny)) = (x.checked_add(sx), y.checked_add(sy)) else {
                    return false;
                };
                cell_in_playfield_isolated(bounds, terrain, query.as_ref(), nx, ny)
            })
            .then_some((tx, ty))
    };

    // The estimate reads each destination's height before the shift, so it
    // overshoots where the margin stands higher than the cells inside. Try
    // every shift out to just past it, nearest the clicked target first.
    if let Some(shifted) = nearest_shifts(shift_reach(base_sx, base_sy))
        .into_iter()
        .find_map(|(sx, sy)| candidate_target(sx, sy))
    {
        return shifted;
    }

    // Steep elevation steps near the top/bottom edge can shift the height-aware
    // boundary by several cells; spiral outward from the analytic estimate.
    for (ox, oy) in crate::sim::cell_rect::cell_spread_offsets(16) {
        let sx = base_sx.saturating_add(i32::from(ox));
        let sy = base_sy.saturating_add(i32::from(oy));
        if let Some(shifted) = candidate_target(sx, sy) {
            return shifted;
        }
    }
    target
}

/// How far [`nearest_shifts`] looks: just past the analytic estimate, and no
/// farther than the spiral that follows it.
fn shift_reach(base_sx: i32, base_sy: i32) -> i32 {
    base_sx
        .unsigned_abs()
        .max(base_sy.unsigned_abs())
        .saturating_add(3)
        .min(16) as i32
}

/// Every shift with both steps within `reach`, nearest no shift first: by
/// squared distance, then by steps, then by `sx` and `sy`, so a tie falls the
/// same way on every peer.
fn nearest_shifts(reach: i32) -> Vec<(i32, i32)> {
    let mut shifts: Vec<(i32, i32)> = (-reach..=reach)
        .flat_map(|sy| (-reach..=reach).map(move |sx| (sx, sy)))
        .collect();
    shifts.sort_unstable_by_key(|&(sx, sy)| {
        (
            i64::from(sx) * i64::from(sx) + i64::from(sy) * i64::from(sy),
            sx.abs() + sy.abs(),
            sx,
            sy,
        )
    });
    shifts
}

/// The cells the pre-scanned Foots land on inside the playfield once `target`
/// has moved to `shifted`. The walk starts its `claimed` set from them, so a
/// Foot the clamp moves inward never takes the cell of a Foot that lands where
/// it was sent, whichever of the two the walk reaches first.
pub(super) fn destinations_in_playfield(
    playfield_bounds: Option<PlayfieldBounds>,
    terrain: Option<&ResolvedTerrainGrid>,
    target: (u16, u16),
    shifted: (u16, u16),
    dest_cells: &[(i32, i32)],
) -> BTreeSet<(i32, i32)> {
    let Some(bounds) = playfield_bounds else {
        return BTreeSet::new();
    };
    let query = terrain.map(NativeCellQuery::isolated);
    let sx = i32::from(shifted.0) - i32::from(target.0);
    let sy = i32::from(shifted.1) - i32::from(target.1);
    dest_cells
        .iter()
        .filter_map(|&(x, y)| {
            let (nx, ny) = (x.checked_add(sx)?, y.checked_add(sy)?);
            cell_in_playfield_isolated(bounds, terrain, query.as_ref(), nx, ny).then_some((nx, ny))
        })
        .collect()
}

/// Per-unit fallback when a single rigid shift could not fit every warped Foot
/// simultaneously (for example, an oversized Ares `SW.Range` larger than the
/// playfield). Returns `None` when `cell` is already inside `PlayfieldBounds`;
/// otherwise the nearest cell inside that is not `claimed`.
pub(super) fn clamp_unit_cell_into_playfield(
    playfield_bounds: Option<PlayfieldBounds>,
    terrain: Option<&ResolvedTerrainGrid>,
    cell: (i32, i32),
    claimed: &BTreeSet<(i32, i32)>,
) -> Option<(i16, i16)> {
    let bounds = playfield_bounds?;
    if bounds.off_104 <= 0 || bounds.off_108 <= 0 {
        return None;
    }
    let query = terrain.map(NativeCellQuery::isolated);
    if cell_in_playfield_isolated(bounds, terrain, query.as_ref(), cell.0, cell.1) {
        return None;
    }
    let free = |nx: i32, ny: i32| {
        !claimed.contains(&(nx, ny))
            && cell_in_playfield_isolated(bounds, terrain, query.as_ref(), nx, ny)
    };
    let (base_sx, base_sy) = initial_playfield_shift(bounds, terrain, query.as_ref(), &[cell]);
    for (sx, sy) in nearest_shifts(shift_reach(base_sx, base_sy)) {
        let (nx, ny) = (cell.0.saturating_add(sx), cell.1.saturating_add(sy));
        if free(nx, ny) {
            return Some((nx as i16, ny as i16));
        }
    }
    let anchor_x = cell.0.saturating_add(base_sx);
    let anchor_y = cell.1.saturating_add(base_sy);
    for (ox, oy) in crate::sim::cell_rect::cell_spread_offsets(16) {
        let nx = anchor_x.saturating_add(i32::from(ox));
        let ny = anchor_y.saturating_add(i32::from(oy));
        if free(nx, ny) {
            return Some((nx as i16, ny as i16));
        }
    }
    None
}

/// Pre-scan the stock Chronosphere 3x3 source block and shift `target` inward
/// if any Foot that will be warped would otherwise land outside the playfield.
/// Also answers the walk's first `claimed` cells
/// ([`destinations_in_playfield`]).
fn stock_warp_target_in_playfield(
    entities: &EntityStore,
    occupancy: &OccupancyGrid,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    playfield_bounds: Option<PlayfieldBounds>,
    frame: u32,
    rules: &RuleSet,
    source: (u16, u16),
    target: (u16, u16),
) -> ((u16, u16), BTreeSet<(i32, i32)>) {
    if playfield_bounds.is_none() {
        return (target, BTreeSet::new());
    }
    let query = terrain.map(NativeCellQuery::isolated);
    let source_origin_x = i32::from(source.0 as i16)
        .wrapping_mul(256)
        .wrapping_add(128);
    let source_origin_y = i32::from(source.1 as i16)
        .wrapping_mul(256)
        .wrapping_add(128);
    let target_origin_x = i32::from(target.0 as i16)
        .wrapping_mul(256)
        .wrapping_add(128);
    let target_origin_y = i32::from(target.1 as i16)
        .wrapping_mul(256)
        .wrapping_add(128);

    let mut dest_cells = Vec::new();
    for ((x, y), destination_cell) in
        native_cells_3x3(source.0, source.1).zip(native_cells_3x3(target.0, target.1))
    {
        let Some(((rx, ry), layer)) = selected_cell_list_isolated(terrain, query.as_ref(), x, y)
        else {
            continue;
        };
        let Some(cell_occupancy) = occupancy.get(rx, ry) else {
            continue;
        };
        for member in cell_occupancy.iter_layer(layer) {
            let id = member.entity_id;
            let Some((entity, status)) = entities.get_with_status(id) else {
                continue;
            };
            let category = entity.category();
            if !matches!(
                category,
                EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
            ) || entity.locomotor.is_none()
                || is_high_flying_isolated(entity, status, query.as_ref(), Some((rules, interner)))
            {
                continue;
            }
            let Some(object) = interner.object_type(entity.type_ref(), rules) else {
                continue;
            };
            if object.organic && !object.teleporter {
                continue;
            }
            let on_factory = category == EntityCategory::Unit
                && unit_in_contact_war_factory(occupancy, entities, interner, id, rules);
            if crate::sim::superweapon::invulnerability::is_invulnerable(
                entity.invulnerability.as_ref(),
                frame,
            ) || entity.chrono_warp_latch()
                || status.is_warped_out()
                || entity.is_warping_in()
                || on_factory
            {
                continue;
            }
            let dest = if category == EntityCategory::Unit {
                (i32::from(destination_cell.0), i32::from(destination_cell.1))
            } else {
                let here = crate::sim::movement::ground_pose::object_get_coords(
                    entity,
                    status.on_bridge(),
                    terrain,
                );
                let dest_x = target_origin_x.wrapping_add(here.x.wrapping_sub(source_origin_x));
                let dest_y = target_origin_y.wrapping_add(here.y.wrapping_sub(source_origin_y));
                // A shift moves this coordinate by whole cells into the
                // playfield, where it is positive and the walk's truncating
                // `GetCellAt` floors, so predict with the floor cell: a
                // negative coordinate truncates one cell high.
                (dest_x.div_euclid(256), dest_y.div_euclid(256))
            };
            dest_cells.push(dest);
        }
    }
    let shifted = shift_target_into_playfield(playfield_bounds, terrain, target, &dest_cells);
    let claimed =
        destinations_in_playfield(playfield_bounds, terrain, target, shifted, &dest_cells);
    (shifted, claimed)
}

/// Pre-scan the Ares Chronosphere source selection and shift `target` inward if
/// any Foot that will be warped would otherwise land outside the playfield.
/// Also answers the walk's first `claimed` cells
/// ([`destinations_in_playfield`]).
fn ares_warp_target_in_playfield(
    entities: &EntityStore,
    occupancy: &OccupancyGrid,
    interner: &StringInterner,
    house_alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    playfield_bounds: Option<PlayfieldBounds>,
    frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    source: (u16, u16),
    target: (u16, u16),
    chrono: &crate::rules::superweapon_type::AresChronosphereRules,
    targeting: crate::rules::superweapon_targeting::AresSuperWeaponTargetingState,
    technos: &[u64],
) -> ((u16, u16), BTreeSet<(i32, i32)>) {
    if playfield_bounds.is_none() {
        return (target, BTreeSet::new());
    }
    let query = terrain.map(NativeCellQuery::isolated);
    let (dx, dy) = (
        i32::from(target.0 as i16) - i32::from(source.0 as i16),
        i32::from(target.1 as i16) - i32::from(source.1 as i16),
    );
    let mut dest_cells = Vec::new();
    for &id in technos {
        let Some((entity, status)) = entities.get_with_status(id) else {
            continue;
        };
        let category = entity.category();
        if category == EntityCategory::Structure || entity.locomotor.is_none() {
            continue;
        }
        let relation = ares_house_relation(interner, house_alliances, owner, entity.owner());
        if !targeting.affects_house().intersects(relation)
            || !super::protect::techno_affected(
                terrain,
                entity,
                status.on_bridge(),
                targeting.affects_target(),
            )
        {
            continue;
        }
        let Some(object) = interner.object_type(entity.type_ref(), rules) else {
            continue;
        };
        if !object.ares_chronoshift().allow {
            continue;
        }
        let warpable = !entity.module_immune(
            crate::sim::ext_modules::modifiers::Immunity::Chrono,
            !object.warpable,
        );
        let in_air =
            is_high_flying_isolated(entity, status, query.as_ref(), Some((rules, interner)));
        if entity.chrono_warp_latch()
            || in_air
            || status.is_warped_out()
            || entity.is_warping_in()
            || (!warpable && !chrono.affect_unwarpable)
            || (crate::sim::superweapon::invulnerability::is_invulnerable(
                entity.invulnerability.as_ref(),
                frame,
            ) && !chrono.affect_iron_curtain)
        {
            continue;
        }
        let naval_factory = entity
            .seldom
            .radio_contacts
            .slot(0)
            .and_then(|contact| entities.get(contact))
            .and_then(|building| interner.object_type(building.type_ref(), rules))
            .is_some_and(|building| building.naval);
        if category == EntityCategory::Unit
            && unit_in_contact_war_factory(occupancy, entities, interner, id, rules)
            && !naval_factory
        {
            continue;
        }
        if object.organic && chrono.kill_organic && (!object.teleporter || chrono.kill_teleporters)
        {
            continue;
        }
        dest_cells.push((
            i32::from(entity.position.rx() as i16) + dx,
            i32::from(entity.position.ry() as i16) + dy,
        ));
    }
    let shifted = shift_target_into_playfield(playfield_bounds, terrain, target, &dest_cells);
    let claimed =
        destinations_in_playfield(playfield_bounds, terrain, target, shifted, &dest_cells);
    (shifted, claimed)
}

/// Supply a charged Super and an already-consumed House tech-tree tail.
#[cfg(any(test, feature = "test-support"))]
pub fn charge_super_for_test(
    sim: &mut crate::sim::world::Simulation,
    owner: crate::sim::intern::InternedId,
    name: &str,
) -> crate::sim::intern::InternedId {
    sim.houses.get_or_register_for_test(owner, || {
        crate::sim::house_state::HouseState::new(owner, 0, None, true, 0, 10)
    });
    sim.houses
        .get_mut(&owner)
        .expect("supplied launcher's House")
        .take_tech_recheck();
    let sw_type = sim.interner.intern(name);
    let mut instance = super::SuperWeaponInstance::new(sw_type, owner, 0);
    instance.is_active = true;
    instance.charge_start_tick = sim.session.binary_frame() as i32;
    instance.charge_duration = 6300;
    instance.charge_start_tick -= 6300;
    instance.is_ready = true;
    sim.super_weapons
        .map_mut_for_test()
        .entry(owner)
        .or_default()
        .insert(sw_type, instance);
    sw_type
}

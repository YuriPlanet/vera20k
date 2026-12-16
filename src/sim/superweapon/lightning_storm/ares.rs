//! The Ares 3.0 Lightning Storm: SW_LightningStorm's Activate and AbortFire
//! (`10072B00`, `10072AB0`) and the hooks that rewrite the stock storm while
//! an Ares storm is current (`SW_LightningStorm::CurrentLightningStorm`,
//! `100C1C8C`): Start (`10036B00`, hook `0x539EB0`), Process (`10037330`,
//! hook `0x53A6CF`), CreateCloudBolt (`10036D60`, hook `0x53A140`),
//! GroundStrike (`10036F50`, hook `0x53A300`) and SelectAnim's bolt
//! explosion (`100377E0`, hook `0x48A59A`). The parent's stock ports
//! dispatch here; Process's list work is Ares's for every storm, a
//! trigger's included. Ares sources: `src/Misc/SWTypes/LightningStorm.cpp`
//! and `src/Ext/SWType/Hooks.Legacy.cpp`; the DLL bodies are the authority.
//!
//! Scenario draws, in order (all `RandomRanged`): Start's empty-cell redraws
//! (X over MapRect's width, then Y over its height, until the cell exists);
//! each cloud's type (`0..count-1`); each scatter try's X and Y offsets
//! (`-w/2..w/2`, `-h/2..h/2`); each strike's bolt type and cue, then its
//! explosion's and area damage's own draws, then the debris count
//! (`DebrisMin..DebrisMax`) and each piece's type. Every anim constructor's
//! own draws follow its type's draw. Timer writes: each affected House's
//! radar outage. Detach calls: none.
//!
//! RESIDUALS:
//! - A null storm House (a trigger's Start while an Ares storm is current
//!   and counts down) reads null in GetRelation natively; VERA counts every
//!   House an enemy of it.
//! - An empty `Lightning.Clouds` (or `WeatherConClouds=`) list reads past
//!   its end natively after its draw; VERA draws and constructs nothing.
//! - A null `SW.Warhead` (or `LightningWarhead=`) with nonzero damage
//!   crashes natively; VERA skips the flash, damage and explosion.
//! - Start with the empty cell on a map without terrain loops forever
//!   natively; VERA keeps the empty cell.
//! - The stock residuals of the parent module (stale cloud anims, missing
//!   SHPs) apply here too.

use super::{APPROACHING_INTERVAL, DEBRIS_LANDS, EMPTY_CELL, StormCell, StrikeCell, cloud};
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimStore;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::cell_rect::{CellRef, get_cellclass_fallback, get_cellclass_fallback_leptons};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::intern::{InternKey, InternedId};
use crate::sim::light_sources::LightingSources;
use crate::sim::light_sources::update_lighting;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::projectile::ProjectileStore;
use crate::sim::radar::{RadarEventRequest, RadarEventType};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::superweapon::psychic_dominator::PsychicDominatorState;
use crate::sim::superweapon::targeting::ares_house_relation;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::map_rect;
use crate::sim::world::{SimSoundEvent, Simulation};

/// CurrentLightningStorm's owner, type and SWTypeExt launch fields.
pub(super) type AresStorm<'r> = (
    InternedId,
    InternedId,
    &'r crate::rules::superweapon_type::AresSuperWeaponLaunch,
);

/// The Ares Super of the instance at `slot`, while it is current.
pub(super) fn storm_at<'r>(
    interner: &StringInterner,
    lightning_storm: &LightningStorm,
    rules: &'r RuleSet,
    slot: usize,
) -> Option<AresStorm<'r>> {
    let (owner, sw_type) = lightning_storm.instance(slot).ares_super?;
    let metadata = rules.super_weapon_metadata(interner.resolve(sw_type))?;
    Some((owner, sw_type, metadata.launch()))
}

/// The first instance whose Ares Super is current, retail globals first
/// (VERA `LightningStormMaxConcurrent=`; natively the one storm).
pub(super) fn current_instance<'r>(
    interner: &StringInterner,
    lightning_storm: &LightningStorm,
    rules: &'r RuleSet,
) -> Option<(usize, AresStorm<'r>)> {
    (0..lightning_storm.instance_count()).find_map(|slot| {
        storm_at(interner, lightning_storm, rules, slot).map(|storm| (slot, storm))
    })
}

pub(super) fn current<'r>(
    interner: &StringInterner,
    lightning_storm: &LightningStorm,
    rules: &'r RuleSet,
) -> Option<AresStorm<'r>> {
    current_instance(interner, lightning_storm, rules).map(|(_, storm)| storm)
}

/// `MapClass::CellExists` (Ares 3.0 `100363D0`), as the storm hooks look a
/// cell up (`Y * 512 + X` within the cell array, a non-null CellClass): a
/// real cell, not the shared dummy. Never without terrain.
fn cell_exists(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    (x, y): (i16, i16),
) -> bool {
    terrain.is_some()
        && matches!(
            get_cellclass_fallback(terrain, i32::from(x), i32::from(y)),
            CellRef::Real(_)
        )
}

/// CellClass::GetCoordsWithBridge, inlined by the Ares hooks: the cell's
/// GetCoords (vt+0x48, `0x00486840`) plus the bridge height when the cell
/// carries one (`+0x140 & 0x100`).
fn coords_with_bridge(
    cell: &CellRef<'_>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> [i32; 3] {
    let at = cell.get_coords();
    [at.x, at.y, StormCell::of(cell).surface_z(terrain, at.z)]
}

/// Whether the object `id` is a building whose type has `LightningRod=`.
fn lightning_rod(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) -> Option<crate::util::native_x87::NativeF64Bits> {
    let entity = entities.get(id)?;
    if entity.category() != crate::map::entities::EntityCategory::Structure {
        return None;
    }
    let ext = interner
        .object_type(entity.type_ref(), rules)?
        .building_type_ext();
    ext.lightning_rod.then_some(ext.lightning_rod_modifier)
}

/// SW_LightningStorm::Activate (Ares 3.0 `10072B00`), the redirected Launch
/// case: a charged Super becomes CurrentLightningStorm and Start runs with
/// its `Lightning.Duration` (else `LightningStormDuration=`) and
/// `SW.Deferment` (else `LightningDeferment=`). The common Launch plays its
/// EVA and cleanup (the Flags skip the message and radar event).
pub(in crate::sim::superweapon) fn ares_launch(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    interner: &StringInterner,
    session: &mut ScenarioSession,
    rng: &mut SimRng,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    houses: &mut Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    power_states: &mut PowerStates,
    super_weapons: &SuperWeapons,
    lightning_storm: &mut LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    sw: &crate::rules::superweapon_type::SuperWeaponType,
    (rx, ry): (u16, u16),
) -> bool {
    if !crate::sim::superweapon::is_charged(super_weapons, owner, sw_type) {
        return false;
    }
    let Some(launch) = rules
        .super_weapon_metadata(&sw.id)
        .map(|metadata| metadata.launch())
    else {
        return false;
    };
    let cap = rules.general.lightning_storm_max_concurrent;
    let slot = if cap <= 1 {
        0
    } else {
        // The new storm's own instance; a full set refuses it before any write.
        let Some(slot) = lightning_storm.reserve_slot(cap) else {
            return false;
        };
        slot
    };
    let storm = lightning_storm.instance_mut(slot);
    storm.ares_super = Some((owner, sw_type));
    storm.ares_light = Some(launch.lighting());
    let general = &rules.general;
    let duration = launch
        .lightning()
        .duration
        .unwrap_or(general.lightning_storm_duration);
    let deferment = launch.deferment().unwrap_or(general.lightning_deferment);
    super::start_on(
        playfield_bounds,
        playfield_size_height,
        interner,
        &mut *session,
        &mut *rng,
        alliances,
        &mut *sounds,
        &mut *lighting_sources,
        &mut *houses,
        terrain,
        &mut *power_states,
        &mut *lightning_storm,
        psychic_dominator,
        rules,
        slot,
        duration,
        deferment,
        (rx as i16, ry as i16),
        Some(owner),
    );
    true
}

/// SW_LightningStorm::AbortFire (Ares 3.0 `10072AB0`), from ClickFire
/// (10035130): a storm that rages or counts down (`0x0053A0E0`) refuses
/// the launch; the owner's client prints `Message.Abort`. With VERA's
/// `LightningStormMaxConcurrent=` (`cap`), once that many do.
pub(in crate::sim::superweapon) fn ares_abort_fire(
    sounds: &mut FrameChannel<SimSoundEvent>,
    lightning_storm: &LightningStorm,
    owner: InternedId,
    sw_type: InternedId,
    cap: i32,
) -> bool {
    if lightning_storm.count_occupied() < cap {
        return false;
    }
    sounds.emit(SimSoundEvent::AresSuperWeaponAborted { owner, sw_type });
    true
}

/// Ares 3.0 `10036B00` (hook `0x539EB0`), Start's rewrite while an Ares
/// storm is current:
/// 1. the empty cell is drawn again (X over MapRect's width, then Y over its
///    height, `RandomRanged`) until the cell exists;
/// 2. the cell and house are stored, and a raging storm takes nothing more;
/// 3. the duration is stored; a deferred start lowers a running countdown
///    to `deferment` (or sets an idle one) and returns;
/// 4. otherwise the storm starts: the start frame, every House
///    `Lightning.RadarOutageAffects` names (relation to the storm's house)
///    and not defeated under a radar outage of `Lightning.RadarOutage`
///    (else `LightningStormDuration=`) frames when positive, the player's
///    radar recheck, UpdateLighting, under `Lightning.PrintText` (else
///    `LightningPrintText=`) every client's `Message.Activate`
///    ([`SimSoundEvent::AresSuperWeaponActivated`]), `SW.ActivationSound`
///    (else `StormSound=`) centred, and under `SW.CreateRadarEvent` a
///    type-13 radar event at the cell.
pub(super) fn start(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    interner: &StringInterner,
    session: &mut ScenarioSession,
    rng: &mut SimRng,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    houses: &mut Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    power_states: &mut PowerStates,
    lightning_storm: &mut LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    rules: &RuleSet,
    slot: usize,
    (super_owner, sw_type, launch): AresStorm<'_>,
    duration: i32,
    deferment: i32,
    mut cell: (i16, i16),
    owner: Option<InternedId>,
) {
    if cell == EMPTY_CELL
        && terrain.is_some()
        && let Some([_, _, right, bottom]) = map_rect(playfield_bounds, playfield_size_height)
    {
        while !cell_exists(terrain, cell) {
            let x = rng.next_range_i32_inclusive(0, right);
            let y = rng.next_range_i32_inclusive(0, bottom);
            cell = (x as i16, y as i16);
        }
    }
    let storm = lightning_storm.instance_mut(slot);
    storm.cell = cell;
    storm.owner = owner;
    if storm.active {
        return;
    }
    storm.duration = duration;
    if deferment != 0 {
        if storm.deferment == 0 || deferment <= storm.deferment {
            storm.deferment = deferment;
        }
        return;
    }
    let frame = session.binary_frame();
    let storm = lightning_storm.instance_mut(slot);
    storm.start_frame = frame as i32;
    storm.active = true;

    let lightning = launch.lightning();
    let general = &rules.general;
    let outage = lightning
        .radar_outage
        .unwrap_or(general.lightning_storm_duration);
    if outage > 0 {
        for index in 0..houses.order().len() {
            let house = houses.order()[index];
            // HasRelation over HouseExt::GetRelation (10021440); a null
            // storm house reads null natively (module residual).
            let relation = owner.map_or(
                crate::rules::superweapon_targeting::HouseMask::ENEMIES,
                |owner| ares_house_relation(interner, alliances, owner, house),
            );
            if !lightning.radar_outage_affects.intersects(relation)
                || houses.get(&house).is_none_or(|state| state.is_defeated())
            {
                continue;
            }
            power_states
                .house_mut(house)
                .start_radar_outage(frame, outage);
        }
    }
    super::recheck_viewer_radar(&*session, &mut *houses, &mut *power_states);
    update_lighting(
        session,
        lighting_sources,
        &*lightning_storm,
        psychic_dominator,
    );
    if lightning.print_text.unwrap_or(general.lightning_print_text) {
        sounds.emit(SimSoundEvent::AresSuperWeaponActivated {
            owner: super_owner,
            sw_type,
        });
    }
    let sound = rules
        .super_weapon(interner.resolve(sw_type))
        .and_then(|sw| sw.presentation.activation_sound.as_ref())
        .map_or(general.storm_sound.as_deref(), Option::as_deref);
    if let Some(sound_id) = sound {
        sounds.emit(SimSoundEvent::VocCentered {
            sound_id: rules.sound_name(sound_id),
        });
    }
    if launch.radar_event() {
        sounds.emit(SimSoundEvent::RadarEvent {
            radar: RadarEventRequest::new(
                RadarEventType::ImpactSilent,
                cell.0 as u16,
                cell.1 as u16,
            ),
        });
    }
    // RedrawSidebar is presentation.
}

/// Ares 3.0 `10037330` (hook `0x53A6CF`), the list work of Process's
/// rewrite, for every storm: the lists are compacted front to back
/// (`std::remove_if`), so the clouds strike in list order; a manifesting
/// cloud at or past half its frames strikes and leaves, a present one at
/// its last frame leaves. With none present an ended duration stops the
/// storm as stock does and also clears CurrentLightningStorm. A cloud the
/// strikes list meanwhile is dropped with the compaction's count, as
/// natively.
pub(super) fn process_lists(
    sim: &mut Simulation,
    rules: &RuleSet,
    slot: usize,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let mut bridge_changed = false;
    let manifesting =
        std::mem::take(&mut sim.lightning_storm.instance_mut(slot).clouds_manifesting);
    let mut kept = Vec::with_capacity(manifesting.len());
    for anim in manifesting {
        match cloud(
            &sim.substrate.entities,
            &sim.substrate.anims,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            rules,
            anim,
        ) {
            Some((stage, frames, coords)) if stage >= frames / 2 => {
                bridge_changed |=
                    super::ground_strike(sim, rules, slot, overlay_registry, coords, frame_effects);
            }
            Some(_) => kept.push(anim),
            None => {}
        }
    }
    sim.lightning_storm.instance_mut(slot).clouds_manifesting = kept;

    if sim.lightning_storm.instance(slot).clouds_present.is_empty() {
        let storm = sim.lightning_storm.instance_mut(slot);
        if storm.time_to_end {
            if storm.active {
                storm.active = false;
                storm.owner = None;
                storm.cell = EMPTY_CELL;
                storm.ares_super = None;
                storm.ares_light = None;
                update_lighting(
                    &mut sim.session,
                    &mut sim.lighting_sources,
                    &sim.lightning_storm,
                    &sim.psychic_dominator,
                );
            }
            sim.lightning_storm.instance_mut(slot).time_to_end = false;
        }
    } else {
        let present = std::mem::take(&mut sim.lightning_storm.instance_mut(slot).clouds_present);
        let present = present
            .into_iter()
            .filter(|&anim| {
                cloud(
                    &sim.substrate.entities,
                    &sim.substrate.anims,
                    &sim.interner,
                    sim.map.resolved_terrain.as_ref(),
                    rules,
                    anim,
                )
                .is_some_and(|(stage, frames, _)| stage < frames.wrapping_sub(1))
            })
            .collect();
        sim.lightning_storm.instance_mut(slot).clouds_present = present;
    }
    bridge_changed
}

/// The rest of Ares 3.0 `10037330` while a storm is current, with its
/// SWTypeExt:
/// - not raging (or ending): a running countdown steps; at zero Start runs
///   with the stored duration, cell and house; whenever 225 divides the
///   frames left, under `Lightning.PrintText` (else `LightningPrintText=`),
///   every client prints `Message.Launch`
///   ([`SimSoundEvent::AresLightningStormApproaching`]);
/// - raging past `start + duration`: the end is requested;
/// - otherwise a cloud gathers over the cell when a positive
///   `Lightning.HitDelay` (else `LightningHitDelay=`) divides the frame, and
///   a scattered one ([`scatter`]) when a positive
///   `Lightning.ScatterDelay` (else `LightningScatterDelay=`) does.
pub(super) fn process(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &mut ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    lightning_storm: &mut LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    slot: usize,
    storm: AresStorm<'_>,
) {
    let (super_owner, sw_type, launch) = storm;
    let lightning = launch.lightning();
    let general = &rules.general;
    let cell = lightning_storm.instance(slot).cell;
    let frame = session.binary_frame() as i32;
    let state = lightning_storm.instance_mut(slot);
    if !state.active || state.time_to_end {
        if state.deferment > 0 {
            state.deferment -= 1;
            if state.deferment == 0 {
                let (duration, owner) = (state.duration, state.owner);
                // A countdown resumes on its own instance.
                super::start_on(
                    playfield_bounds,
                    playfield_size_height,
                    &*interner,
                    &mut *session,
                    &mut *rng,
                    alliances,
                    &mut *sounds,
                    &mut *lighting_sources,
                    &mut *houses,
                    map.resolved_terrain.as_ref(),
                    &mut *power_states,
                    &mut *lightning_storm,
                    psychic_dominator,
                    rules,
                    slot,
                    duration,
                    0,
                    cell,
                    owner,
                );
            } else if state.deferment % APPROACHING_INTERVAL == 0
                && lightning.print_text.unwrap_or(general.lightning_print_text)
            {
                sounds.emit(SimSoundEvent::AresLightningStormApproaching {
                    owner: super_owner,
                    sw_type,
                });
            }
        }
        return;
    }
    if state.duration != -1 && state.start_frame.wrapping_add(state.duration) < frame {
        state.time_to_end = true;
        return;
    }
    let hit_delay = lightning.hit_delay.unwrap_or(general.lightning_hit_delay);
    if hit_delay > 0 && frame % hit_delay == 0 {
        super::create_cloud_bolt_on(
            object_placement_scope_depth,
            &mut *substrate,
            &mut *interner,
            &mut *terrain_objects,
            ore_growth_config,
            &mut *ore_growth_state,
            &*session,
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
            &mut *lightning_storm,
            &mut *alpha_shapes,
            rules,
            slot,
            cell,
        );
    }
    let scatter_delay = lightning
        .scatter_delay
        .unwrap_or(general.lightning_scatter_delay);
    if scatter_delay > 0 && frame % scatter_delay == 0 {
        scatter(
            object_placement_scope_depth,
            &mut *substrate,
            &mut *interner,
            &mut *terrain_objects,
            ore_growth_config,
            &mut *ore_growth_state,
            &*session,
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
            &mut *lightning_storm,
            &mut *alpha_shapes,
            rules,
            slot,
            launch,
            cell,
        );
    }
}

/// The scattered cloud of Ares 3.0 `10037330`: GetRange (SW_LightningStorm
/// `10072BB0`: `SW.Range`, else `LightningCellSpread=` with height -1)
/// gives the width (its WidthOrRange truncated) and, for a height below 1,
/// a square, else that height and a radius test. With both positive, an
/// existing storm cell and a positive `Lightning.ScatterCount`, up to that
/// many tries ([`random_cell`]); the first that is not the empty cell
/// gathers a cloud there.
fn scatter(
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
    resolved_terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    lightning_storm: &mut LightningStorm,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    slot: usize,
    launch: &crate::rules::superweapon_type::AresSuperWeaponLaunch,
    centre: (i16, i16),
) {
    let (range, height) = match launch.range() {
        (range, height) if range < 0.0 && height < 0 => {
            (rules.general.lightning_cell_spread as f32, -1)
        }
        range => range,
    };
    let width = range as i32;
    let circle = height >= 1;
    let height = if circle { height } else { width };
    let tries = launch.lightning().scatter_count;
    if height <= 0 || width <= 0 || !cell_exists(resolved_terrain.as_ref(), centre) || tries <= 0 {
        return;
    }
    for _ in 0..tries {
        let cell = random_cell(
            &substrate.occupancy,
            &substrate.entities,
            &substrate.anims,
            &*interner,
            &mut *rng,
            resolved_terrain.as_ref(),
            lightning_storm.instance(slot),
            rules,
            launch.lightning(),
            centre,
            (width, height),
            circle.then_some(range),
        );
        if cell != EMPTY_CELL {
            super::create_cloud_bolt_on(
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
                lightning_storm,
                alpha_shapes,
                rules,
                slot,
                cell,
            );
            return;
        }
    }
}

/// `LightningStorm_Update::<lambda_GetRandomCoords>` (Ares 3.0 `100361B0`):
/// the storm cell offset by `RandomRanged(-width/2, width/2)` on X, then
/// `RandomRanged(-height/2, height/2)` on Y (word sums). The empty cell when
/// that cell does not exist or, with a `radius`, lies farther from the
/// storm cell (CellStruct::DistanceFrom); unless
/// `Lightning.IgnoreLightningRod`, the cell itself when its first building
/// is a `LightningRod=` type, else the cell of the cell's nearest object
/// (other than that building) when it is a rod building; otherwise the
/// empty cell when a present cloud's cell lies within `Lightning.Separation`
/// (else `LightningSeparation=`) cells (Manhattan), else the cell.
fn random_cell(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    anims: &AnimStore,
    interner: &StringInterner,
    rng: &mut SimRng,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    lightning_storm: &LightningStorm,
    rules: &RuleSet,
    lightning: &crate::rules::superweapon_type::AresLightningRules,
    centre: (i16, i16),
    (width, height): (i32, i32),
    radius: Option<f32>,
) -> (i16, i16) {
    let dx = rng.next_range_i32_inclusive(-(width / 2), width / 2);
    let dy = rng.next_range_i32_inclusive(-(height / 2), height / 2);
    let cell = (
        centre.0.wrapping_add(dx as i16),
        centre.1.wrapping_add(dy as i16),
    );
    if !cell_exists(terrain, cell) {
        return EMPTY_CELL;
    }
    if let Some(radius) = radius {
        let dx = f64::from(centre.0.wrapping_sub(cell.0));
        let dy = f64::from(centre.1.wrapping_sub(cell.1));
        if f64::from(radius) < (dx * dx + dy * dy).sqrt() {
            return EMPTY_CELL;
        }
    }
    if !lightning.ignore_lightning_rod {
        let at = (cell.0 as u16, cell.1 as u16);
        let building = occupancy.first_building_on_layer(at.0, at.1, MovementLayer::Ground);
        if building.is_some_and(|id| lightning_rod(entities, interner, rules, id).is_some()) {
            return cell;
        }
        if let Some(nearest) =
            nearest_cell_object(occupancy, entities, at, MovementLayer::Ground, building)
            && lightning_rod(entities, interner, rules, nearest).is_some()
            && let Some(rod) = entities.get(nearest)
        {
            // BuildingClass vt+0x1B8: its Location's cell.
            return (rod.position.rx() as i16, rod.position.ry() as i16);
        }
    }
    let separation = lightning
        .separation
        .unwrap_or(rules.general.lightning_separation);
    if separation > 0 {
        let too_close = lightning_storm
            .clouds_present
            .iter()
            .filter_map(|&anim| cloud(entities, anims, interner, terrain, rules, anim))
            .any(|(_, _, [x, y, _])| {
                let distance = (i32::from((y / 256) as i16) - i32::from(cell.1)).abs()
                    + (i32::from((x / 256) as i16) - i32::from(cell.0)).abs();
                distance < separation
            });
        if too_close {
            return EMPTY_CELL;
        }
    }
    cell
}

/// Ares 3.0 `10036D60` (hook `0x53A140`), CreateCloudBolt's rewrite while a
/// storm is current: the cloud stands at the cell's GetCoordsWithBridge
/// (skipped when that is the zero coordinate) raised by
/// `Lightning.CloudHeight`, or for a negative one by the first
/// `Lightning.Bolts` (else `WeatherConBolts=`) image's half height as
/// leptons (`Game::F2I(((h / 2) - 0.5) * CloudHeightFactor)`,
/// [`crate::util::lepton::native_pixel_height_leptons`]); a Scenario draw
/// `RandomRanged(0, count - 1)` picks its `Lightning.Clouds` (else
/// `WeatherConClouds=`) type, constructed with the row `(0, 1, 0x600, 0, 0)`
/// and listed as manifesting and present.
pub(super) fn create_cloud_bolt(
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
    resolved_terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    lightning_storm: &mut LightningStorm,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    slot: usize,
    (_, _, launch): AresStorm<'_>,
    cell: (i16, i16),
) {
    let lightning = launch.lightning();
    let general = &rules.general;
    let terrain = resolved_terrain.as_ref();
    let cell_ref = get_cellclass_fallback(terrain, i32::from(cell.0), i32::from(cell.1));
    let mut coords = coords_with_bridge(&cell_ref, terrain);
    if coords == [0, 0, 0] {
        return;
    }
    let clouds = lightning
        .clouds
        .as_deref()
        .unwrap_or(&general.weather_con_clouds);
    let pick = rng.next_range_i32_inclusive(0, clouds.len() as i32 - 1);
    let mut height = lightning.cloud_height;
    if height < 0
        && let Some(bolt) = lightning
            .bolts
            .as_deref()
            .unwrap_or(&general.weather_con_bolts)
            .first()
    {
        let image_height = rules
            .art()
            .anim_runtime_config(bolt)
            .and_then(|config| config.raw_shp_height)
            .unwrap_or(0);
        height = crate::util::lepton::native_pixel_height_leptons(image_height / 2);
    }
    coords[2] = coords[2].wrapping_add(height);
    let Some(name) = usize::try_from(pick).ok().and_then(|pick| clouds.get(pick)) else {
        return;
    };
    if let Some(anim) = crate::sim::superweapon::spawn_super_anim(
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
        name,
        coords,
    ) {
        let storm = lightning_storm.instance_mut(slot);
        storm.clouds_manifesting.push(anim);
        storm.clouds_present.push(anim);
    }
}

/// Ares 3.0 `10036F50` (hook `0x53A300`), GroundStrike's rewrite while a
/// storm is current, at the cell holding the cloud's coordinate and that
/// cell's GetCoordsWithBridge (nothing when that is the zero coordinate);
/// every draw is `RandomRanged(0, count - 1)`:
/// 1. a nonempty `Lightning.Bolts` (else `WeatherConBolts=`) draws a bolt,
///    constructed there with the row `(0, 1, 0x600, 0, 0)`;
/// 2. a nonempty `Lightning.Sounds` (else `LightningSounds=`) draws a cue
///    played there;
/// 3. debris is due when the cell holds no building and no nearest object
///    and its land is Road, Rock, Wall or Weeds;
/// 4. GetDamage (`SW.Damage`, else `LightningDamage=`), times the nearest
///    object's `LightningRod.Modifier` when it is a `LightningRod=` building
///    and the type does not `Lightning.IgnoreLightningRod` (truncated, at
///    least 0); a nonzero damage flashes GetWarhead (`SW.Warhead`, else
///    `LightningWarhead=`), damages the area from the Super's House, then
///    SelectAnim over the cell's land picks an explosion, constructed with
///    the row `(0, 1, 0x600, 0, 0)`;
/// 5. debris is also due when the cell's nearest object changed;
/// 6. with a nonempty `Lightning.Debris` (else `MetallicDebris=`), debris
///    due and no infantryman nearest before, `RandomRanged(DebrisMin,
///    DebrisMax)` pieces, each a drawn type.
///
/// Returns whether the area damage changed a bridge.
pub(super) fn ground_strike(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    (super_owner, _, launch): AresStorm<'_>,
    [x, y]: [i32; 2],
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let lightning = launch.lightning();
    let general = &rules.general;
    let (target, strike) = {
        let cell = get_cellclass_fallback_leptons(sim.map.resolved_terrain.as_ref(), x, y);
        (
            StormCell::of(&cell),
            coords_with_bridge(&cell, sim.map.resolved_terrain.as_ref()),
        )
    };
    if strike == [0, 0, 0] {
        return false;
    }
    let bolts = lightning
        .bolts
        .as_deref()
        .unwrap_or(&general.weather_con_bolts);
    if !bolts.is_empty() {
        let pick = sim
            .superweapon_rng()
            .next_range_i32_inclusive(0, bolts.len() as i32 - 1);
        let _ = crate::sim::superweapon::spawn_super_anim(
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
            &bolts[pick as usize],
            strike,
        );
    }
    let sounds = lightning
        .sounds
        .as_deref()
        .unwrap_or(&general.lightning_sounds);
    if !sounds.is_empty() {
        let pick = sim
            .superweapon_rng()
            .next_range_i32_inclusive(0, sounds.len() as i32 - 1);
        let (rx, ry, sub_x, sub_y, _) = AnimWorldCoord {
            x: strike[0],
            y: strike[1],
            z: strike[2],
        }
        .to_cell_sub_z();
        sim.sound_events.emit(SimSoundEvent::VocAt {
            sound_id: rules.sound_name(&sounds[pick as usize]),
            audible_to: None,
            rx,
            ry,
            sub_x,
            sub_y,
            world_z_leptons: strike[2],
        });
    }

    let coordinate = ProjectileCoord::new(strike[0], strike[1], strike[2]);
    let before = StrikeCell::read(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        &target,
        coordinate,
    );
    let mut debris = before.building.is_none()
        && before.nearest.is_none()
        && DEBRIS_LANDS.contains(&before.land);
    let mut damage = launch.damage().unwrap_or(general.lightning_damage);
    if !lightning.ignore_lightning_rod
        && let Some(modifier) = before.nearest.and_then(|nearest| {
            lightning_rod(&sim.substrate.entities, &sim.interner, rules, nearest)
        })
    {
        use crate::util::native_x87::X87Chop53;
        damage = X87Chop53::load_f64(modifier)
            .map_or(0, |modifier| {
                X87Chop53::ftol_i32_low_masked(X87Chop53::mul(
                    X87Chop53::load_i32(damage),
                    modifier,
                ))
            })
            .max(0);
    }
    let mut bridge_changed = false;
    if damage != 0 {
        let warhead_name = match launch.warhead() {
            Some(warhead) => warhead,
            None => Some(general.lightning_warhead.as_str()),
        };
        if let Some(name) = warhead_name
            && let Some(warhead) = rules.warhead(name)
        {
            let warhead_ref = sim.interner.intern(name);
            if crate::sim::combat::CombatLightRequest::phobos_flash_chance_passes(
                rules.phobos(),
                Some(warhead),
                &mut sim.main_rng,
            ) {
                sim.combat_light_requests
                    .emit(crate::sim::combat::CombatLightRequest::Impact {
                        target_id: None,
                        damage,
                        warhead_ref,
                        coord: coordinate,
                        force_create: false,
                        flags: 0,
                    });
            }
            bridge_changed = crate::sim::combat::world_receiver::apply_area_damage(
                sim,
                rules,
                overlay_registry,
                coordinate,
                damage,
                warhead,
                true,
                (
                    crate::sim::combat::RAD_NO_ATTACKER,
                    Some(super_owner),
                    warhead_ref,
                ),
                frame_effects,
            )
            .bridge_state_changed;
            let land = crate::sim::combat::detonation_anim::land_at(
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
                coordinate,
            );
            if let Some(anim) = crate::sim::combat::detonation_anim::select(
                &mut sim.interner,
                &mut sim.scenario_rng,
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
                &sim.lightning_storm,
                rules,
                warhead,
                damage,
                land,
                coordinate,
                false,
            ) {
                let _ = crate::sim::superweapon::spawn_super_anim(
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
                    anim,
                    strike,
                );
            }
        } else {
            log::warn!("Ares Lightning Storm warhead {warhead_name:?} not found in rules");
        }
    }
    let after = {
        let cell = get_cellclass_fallback_leptons(sim.map.resolved_terrain.as_ref(), x, y);
        StrikeCell::read(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            &StormCell::of(&cell),
            coordinate,
        )
    };
    debris |= after.nearest != before.nearest;
    // The storm's own debris names, else [General] MetallicDebris as the
    // world interned it.
    let pieces = lightning
        .debris
        .as_ref()
        .map_or(sim.metallic_debris().len(), Vec::len);
    if pieces == 0 || before.nearest_is_infantry || !debris {
        return bridge_changed;
    }
    let count = sim
        .superweapon_rng()
        .next_range_i32_inclusive(lightning.debris_min, lightning.debris_max);
    for _ in 0..count.max(0) {
        let pick = sim
            .superweapon_rng()
            .next_range_i32_inclusive(0, pieces as i32 - 1) as usize;
        let piece = match &lightning.debris {
            Some(names) => names.get(pick).map(InternKey::from),
            None => sim
                .metallic_debris()
                .get(pick)
                .copied()
                .map(InternKey::from),
        };
        if let Some(piece) = piece {
            let _ = crate::sim::superweapon::spawn_super_anim(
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
                piece,
                strike,
            );
        }
    }
    bridge_changed
}

/// Ares 3.0 `100377E0` (hook `0x48A59A` in SelectAnim `0x0048A4F0`): while
/// a storm is current, a selection for its GetWarhead (`SW.Warhead`, else
/// `LightningWarhead=`) takes `Lightning.BoltExplosion` (else
/// `WeatherConBoltExplosion=`) when that is set; otherwise the stock
/// LightningWarhead test follows.
pub(crate) fn ares_bolt_explosion<'r>(
    interner: &StringInterner,
    lightning_storm: &LightningStorm,
    rules: &'r RuleSet,
    warhead: &crate::rules::warhead_type::WarheadType,
) -> Option<&'r str> {
    let (_, _, launch) = current(interner, lightning_storm, rules)?;
    let storm_warhead = match launch.warhead() {
        Some(warhead) => warhead?,
        None => rules.general.lightning_warhead.as_str(),
    };
    if !storm_warhead.eq_ignore_ascii_case(&warhead.id) {
        return None;
    }
    match &launch.lightning().bolt_explosion {
        Some(explosion) => explosion.as_deref(),
        None => Some(rules.general.weather_con_bolt_explosion.as_str()),
    }
    .filter(|name| !name.is_empty())
}
